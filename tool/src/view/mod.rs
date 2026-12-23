use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ratatui::{
    DefaultTerminal, Frame, Terminal,
    backend::Backend,
    crossterm::event::{self, Event as TermEvent, KeyCode, KeyEventKind},
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

mod draw;
mod history;
mod modal;
#[cfg(test)]
mod tests;

use draw::*;
use history::*;
use modal::*;
use spare_dongle_host::progress::{REDRAW, Timeline, on_thread};

use crate::board::RESTART_WAIT;
use crate::device::{Device, Lost, Transport};
use crate::format::{
    DEVICE_PAIRING, LinkHealth, TITLE_SEPARATOR, Tone, closes_in, device_at, heard_lines, not_back,
    pairing_how, pairing_picked, passkey_prompt, runs_another, sentence, slot_health,
    sole_pairs_in,
};
use crate::protocol::{
    Action, DeviceKind, HeardDevice, NoiseChannel, PairingWindow, PasskeyEntry, Protocol,
    ProtocolInfo as _, Running, Status, Step, StoredDevice, Watch, ZephyrBoard, step_channel,
};
use crate::seen::{self, Opening, Row, Seen};
use crate::style::tone_style;
use crate::{board, convert, dongle, flashing, images};

const POLL_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone)]
enum Key {
    Ask(Prompt),
    Noise,
    Moves,
    Devices,
    Info,
}

pub(super) const TAB_HINT: (&str, &str) = ("tab", "board");

/// The key that steps each kind's panel, in the panels' order from left to right.
const PANEL_KEYS: [(char, DeviceKind); 2] = [('k', DeviceKind::Keyboard), ('m', DeviceKind::Mouse)];

/// Shown before the protocol in the dongle box's title.
const PROTOCOL_KEY: char = 'p';
/// Shown on the dongle box's pairing row while pairing is closed or its box is hidden.
const PAIR_KEY: char = 'a';
/// Shown before and after the channels.
const CHANNEL_DOWN_KEY: char = '[';
const CHANNEL_UP_KEY: char = ']';
/// Shown in the chart's legend, or in the bottom row where a card has no room for them there.
const HISTORY_KEYS: &str = "←/→";

/// The keys the bottom row shows.
fn action_keys(protocol: Protocol) -> Vec<(char, &'static str, Key)> {
    const NOISE: (char, &str, Key) = ('n', "noise", Key::Noise);
    const MOVES: (char, &str, Key) = ('c', "channels", Key::Moves);
    const REBOOT: (char, &str, Key) = ('r', "reboot", Key::Ask(Prompt::Action(Action::Reboot)));
    const BOOTLOADER: (char, &str, Key) = (
        'b',
        "bootloader",
        Key::Ask(Prompt::Action(Action::Bootloader)),
    );
    const CLEAR: (char, &str, Key) = ('x', "clear", Key::Ask(Prompt::Action(Action::Clear)));
    const DEVICES: (char, &str, Key) = ('d', "devices", Key::Devices);
    const INFO: (char, &str, Key) = ('i', "info", Key::Info);
    let channels = protocol.has_esb();
    [
        channels.then_some(NOISE),
        channels.then_some(MOVES),
        Some(DEVICES),
        Some(REBOOT),
        Some(BOOTLOADER),
        Some(CLEAR),
        Some(INFO),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Holds every cause, since the outermost context alone often omits why it failed.
fn error_text(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

fn failed(e: &anyhow::Error) -> Failure {
    Failure::Error(sentence(&error_text(e)))
}

struct Session<T: Transport> {
    device: Device<T>,
    /// Read once per connect, since it does not change while the dongle runs.
    running: Running,
    history: History,
    /// The slot each kind's key stepped its panel to; a kind missing here follows the one used
    /// last.
    stepped: Vec<(DeviceKind, u8)>,
    /// The kind whose panel shows while only one fits.
    one_kind: DeviceKind,
    /// The last refresh's error, while the dongle answers but its reply failed.
    refresh_error: Option<String>,
    pane: Pane,
    overlay: Option<Overlay>,
    message: String,
    /// Set by esc while the pairing box shows, until the window closes.
    pairing_hidden: bool,
    /// The new devices heard while a Bluetooth pairing window is open, for a number to pick.
    heard: Vec<HeardDevice>,
}

enum Shown {
    Overlay,
    ReplyFailed,
    Pairing,
}

/// A box that takes the next key.
enum Overlay {
    ChoosingProtocol,
    /// The protocol a board just set up receives, picked by number from every protocol.
    FirstProtocol,
    Confirming(Prompt),
    /// Closed by any key.
    Notice(Modal),
    /// Closed by any key but tab, which keeps it open on the next board.
    Info,
}

enum Pane {
    History,
    Noise(Vec<NoiseChannel>),
    /// Reread on every poll.
    Moves(Watch),
    /// Reread on every poll.
    Devices(Vec<StoredDevice>),
}

#[expect(
    clippy::large_enum_variant,
    reason = "one Connection lives for the whole run"
)]
enum Connection<T: Transport> {
    /// None while the view waits for no dongle.
    Disconnected(Option<Absence>),
    Connected(Session<T>),
}

enum Absence {
    Lost(String),
    Restarting(Waiting),
}

impl Absence {
    fn modal(&self) -> Modal {
        let why = match self {
            Absence::Restarting(waiting) if waiting.in_time() => return waiting.restart.modal(),
            Absence::Restarting(waiting) => waiting
                .trouble
                .clone()
                .unwrap_or_else(|| not_back(RESTART_WAIT)),
            Absence::Lost(why) => why.clone(),
        };
        Modal::trouble("Disconnected", &why, None)
    }
}

/// A dongle that confirmed a restart is absent without an error until `RESTART_WAIT` passes.
struct Waiting {
    restart: Restart,
    asked: Instant,
    /// The serials plugged in when it was asked for.
    before: Vec<String>,
    /// Why it last failed to open.
    trouble: Option<String>,
}

#[derive(Clone, Copy)]
enum Restart {
    Reboot,
    Bootloader,
    Switch(Protocol),
}

impl Restart {
    fn modal(self) -> Modal {
        let title = match self {
            Restart::Reboot => "Restarting the dongle".to_string(),
            Restart::Bootloader => "Restarting into the bootloader".to_string(),
            Restart::Switch(to) => format!("Switching to {}", to.name()),
        };
        Modal::note(
            &title,
            "The dongle restarts and comes back in a few seconds.",
        )
    }
}

impl Waiting {
    fn in_time(&self) -> bool {
        self.asked.elapsed() < RESTART_WAIT
    }

    /// A dongle that confirmed a restart may still answer before it restarts.
    fn precedes(&self, status: &Status) -> bool {
        Duration::from_millis(status.uptime_ms) >= self.asked.elapsed()
    }
}

/// The boards the view can reach, so a test can hand it fakes.
trait Boards<T: Transport> {
    fn find(&self) -> Result<Vec<board::Found>>;
    fn read(&self, found: &board::Found) -> Seen;
    fn open(&self, serial: &str) -> Result<(Device<T>, Status, Running)>;
    /// The files this tool carries for `named`, with its bootloader update if `bootloader`.
    fn files(&self, named: &ZephyrBoard, bootloader: bool) -> Result<flashing::Files>;
    fn flash(
        &self,
        plan: flashing::Plan,
        report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<flashing::Reached>;
    fn installer(&self) -> Result<convert::Installer>;
    fn convert(
        &self,
        conversion: convert::Conversion,
        report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<convert::Converted>;
}

struct Usb;

impl Boards<dongle::HidTransport> for Usb {
    fn find(&self) -> Result<Vec<board::Found>> {
        board::find()
    }

    fn read(&self, found: &board::Found) -> Seen {
        seen::read(found)
    }

    fn open(&self, serial: &str) -> Result<(Device<dongle::HidTransport>, Status, Running)> {
        let (mut device, status) = dongle::open(Some(serial))?;
        let running = device.board()?.running()?;
        Ok((device, status, running))
    }

    fn files(&self, named: &ZephyrBoard, bootloader: bool) -> Result<flashing::Files> {
        flashing::carried(carried_images()?, named, bootloader)
    }

    fn flash(
        &self,
        plan: flashing::Plan,
        report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<flashing::Reached> {
        on_thread(|report| flashing::run(plan, report), report)
    }

    fn installer(&self) -> Result<convert::Installer> {
        convert::carried_installer(carried_images()?)
    }

    fn convert(
        &self,
        conversion: convert::Conversion,
        report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<convert::Converted> {
        on_thread(|report| convert::run(conversion, report), report)
    }
}

fn carried_images() -> Result<&'static images::Images> {
    images::embedded()?.context("this build of spare-dongle carries no images")
}

/// The box's sections with any empty one left out, set apart by blank lines.
fn sections<const N: usize>(parts: [Vec<Vec<Line<'static>>>; N]) -> Vec<Vec<Line<'static>>> {
    let shown: Vec<_> = parts
        .into_iter()
        .filter(|section| !section.is_empty())
        .collect();
    shown.join(&vec![Line::default()])
}

/// The board `tab` steps to: the one after `shown` among `found`, or the first while `shown` is
/// not found; `None` while no other board is found.
fn next_board<'a>(found: &'a [String], shown: Option<&str>) -> Option<&'a String> {
    let at = found.iter().position(|s| Some(s.as_str()) == shown);
    let next = found.get(at.map_or(0, |i| (i + 1) % found.len()))?;
    (Some(next.as_str()) != shown).then_some(next)
}

struct App<T: Transport = dongle::HidTransport> {
    boards: Box<dyn Boards<T>>,
    /// The serial of the board followed, also while it is gone; `None` shows the list.
    shown: Option<String>,
    rows: Vec<Row>,
    /// Why the boards could not be listed on the last poll; the rows are those listed before.
    find_error: Option<String>,
    /// The list's cursor.
    at: usize,
    /// Set until the first poll, which opens the only board found without showing the list.
    first_poll: bool,
    carried: Option<seen::Carried>,
    connection: Connection<T>,
    drawn: Drawn,
    /// Whether the info box was open when tab left the previous board.
    info_on_connect: bool,
    /// The question the board screen asks while a setup or an update waits on the user.
    asking: Option<Asking>,
    /// Why the last flash, or the plan for it, failed; shown on the board's screen until it is
    /// left or flashed again, or in a box when its live view opens.
    failure: Option<Failure>,
    /// The board flashed last, until its live view opens.
    flashed: Option<Flashed>,
}

struct ProgressBox {
    title: String,
    changes: Vec<String>,
    timeline: Timeline,
}

struct Flashed {
    serial: String,
    /// The firmware version the board was to come back with; one that comes back with it reached
    /// the end of the flash, whatever the runner reported in the meantime.
    version: Option<[u8; 3]>,
    setup: bool,
}

/// A board screen's question before a flash.
enum Asking {
    /// The boards a family bootloader may be, which only the user can tell apart.
    Which(Vec<ZephyrBoard>),
    Confirm(Box<flashing::Plan>),
    Update(seen::Behind),
    Convert(Box<convert::Conversion>),
}

/// The footer of a board's screen, with the key `enter` names first when it does something.
fn board_hints(enter: Option<&'static str>, tab: bool, width: usize) -> Vec<Line<'static>> {
    let hints = [
        enter.map(|does| ("enter", does)),
        tab.then_some(TAB_HINT),
        Some(("esc", "back")),
        Some(("q", "quit")),
    ]
    .into_iter()
    .flatten();
    key_hints(hints, width)
}

/// What a board's screen or live view offers to flash.
enum Offer {
    SetUp,
    Update(seen::Behind),
    /// Linux grants no access to the board's nodes until the udev rule is installed.
    Udev,
    Convert,
}

const UPDATE_KEY: char = 'u';

const BOARDS_PAGE: &str = "https://github.com/valeronm/spare-dongle/blob/main/docs/boards.md";

/// The update question's keys: both parts, and the firmware alone when both are behind.
fn update_keys(behind: seen::Behind) -> Vec<(String, String)> {
    std::iter::once(("y".to_string(), "update".to_string()))
        .chain(
            matches!(behind, seen::Behind::Both(_))
                .then(|| ("f".to_string(), "firmware alone".to_string())),
        )
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    List,
    /// A box over the list, for a followed dongle whose firmware this tool cannot work with.
    Misfit,
    /// The followed board's live view, or the wait for its dongle while it is gone.
    Live,
    Board,
}

enum Outcome {
    Quit,
    /// Answered after a redraw, since a noise survey blocks for seconds.
    Answer(Prompt),
    /// Reads the status before the next draw.
    Poll,
    /// Runs after a redraw, drawing its progress; keys pressed meanwhile are dropped.
    Flash(Box<flashing::Plan>),
    /// Runs after a redraw, as a flash does.
    Convert(Box<convert::Conversion>),
    InstallUdev,
}

#[derive(Clone, Copy, Default)]
struct Drawn {
    event_rows: usize,
    /// `None` while the history chart is not on screen.
    plot_width: Option<usize>,
    /// Whether a keyboard's or a mouse's panel was left out for want of width.
    one_panel: bool,
}

pub fn run(serial: Option<String>) -> Result<()> {
    use ratatui::crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
    let mut terminal = ratatui::init();
    // A paste arrives as one paste event, which the loop skips, so pasted text presses no keys.
    let pasting = ratatui::crossterm::execute!(std::io::stdout(), EnableBracketedPaste);
    let mut app: App = App::new(serial, Box::new(Usb));
    let result = pasting
        .map_err(anyhow::Error::from)
        .and_then(|()| app.run(&mut terminal));
    let _ = ratatui::crossterm::execute!(std::io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    result
}

impl<T: Transport> App<T> {
    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        let mut last_poll: Option<Instant> = None;
        let mut last_tick: Option<Instant> = None;
        let mut title = String::new();
        loop {
            if last_poll.is_none_or(|t| t.elapsed() >= POLL_EVERY) {
                self.poll();
                last_poll = Some(Instant::now());
                last_tick = last_poll;
            } else if last_tick.is_none_or(|t| t.elapsed() >= self.poll_every()) {
                self.tick_window();
                last_tick = Some(Instant::now());
            }
            let now = match self.screen() {
                Screen::Live => terminal_title(self.connection.status()),
                Screen::List | Screen::Misfit | Screen::Board => crate::PRODUCT.to_string(),
            };
            if now != title {
                ratatui::crossterm::execute!(
                    std::io::stdout(),
                    ratatui::crossterm::terminal::SetTitle(&now)
                )?;
                title = now;
            }
            terminal.draw(|f| self.draw(f))?;
            if !event::poll(Duration::from_millis(100))? {
                continue;
            }
            let TermEvent::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match self.handle(key.code) {
                Some(Outcome::Quit) => return Ok(()),
                Some(Outcome::Poll) => last_poll = None,
                Some(Outcome::InstallUdev) => {
                    ratatui::restore();
                    // restore() leaves both on: a password pasted at sudo's prompt would
                    // arrive wrapped in paste markers, and the prompt would have no cursor.
                    ratatui::crossterm::execute!(
                        std::io::stdout(),
                        ratatui::crossterm::event::DisableBracketedPaste,
                        ratatui::crossterm::cursor::Show
                    )?;
                    let installed = crate::platform::install_udev_rule();
                    if let Err(e) = &installed {
                        println!("{e:#}");
                    }
                    println!("Press enter to return to {}.", crate::TOOL);
                    let _ = std::io::stdin().read_line(&mut String::new());
                    *terminal = ratatui::init();
                    ratatui::crossterm::execute!(
                        std::io::stdout(),
                        ratatui::crossterm::event::EnableBracketedPaste
                    )?;
                    self.failure = installed.err().map(|e| failed(&e));
                    last_poll = None;
                }
                Some(Outcome::Flash(plan)) => {
                    let progress = self.flash_box(&plan);
                    self.with_progress(terminal, progress, |app, report| app.flash(*plan, report))?;
                    last_poll = None;
                }
                Some(Outcome::Convert(conversion)) => {
                    let progress = self.convert_box(&conversion);
                    self.with_progress(terminal, progress, |app, report| {
                        app.convert(*conversion, report);
                    })?;
                    last_poll = None;
                }
                Some(Outcome::Answer(prompt)) => {
                    terminal.draw(|f| self.draw(f))?;
                    self.answer_prompt(prompt);
                }
                None => {}
            }
        }
    }

    fn with_progress(
        &mut self,
        terminal: &mut DefaultTerminal,
        progress: ProgressBox,
        work: impl FnOnce(&mut Self, &mut dyn FnMut(Option<flashing::Step>)),
    ) -> Result<()> {
        self.in_box(terminal, progress, work)?;
        // Keys pressed while it ran are queued; none of them was meant for what the screen shows
        // now.
        while event::poll(Duration::ZERO)? {
            event::read()?;
        }
        Ok(())
    }

    fn in_box<B: Backend<Error: std::error::Error + Send + Sync + 'static>>(
        &mut self,
        terminal: &mut Terminal<B>,
        mut progress: ProgressBox,
        work: impl FnOnce(&mut Self, &mut dyn FnMut(Option<flashing::Step>)),
    ) -> Result<()> {
        let behind = terminal.draw(|f| self.draw_behind(f))?.buffer.clone();
        let started = Instant::now();
        let mut drawn: Option<Duration> = None;
        let mut draw = |step: Option<flashing::Step>| {
            let now = started.elapsed();
            if let Some(step) = step {
                progress.timeline.step(&step, now);
            }
            if drawn.is_some_and(|at| now - at < REDRAW) {
                return Ok(());
            }
            drawn = Some(now);
            let shown = progress.timeline.at(now);
            terminal
                .draw(|f| draw_progress(f, &behind, &progress.title, &progress.changes, &shown))
                .map(drop)
        };
        draw(None)?;
        work(self, &mut |step| {
            let _ = draw(step);
        });
        Ok(())
    }

    fn flash_box(&self, plan: &flashing::Plan) -> ProgressBox {
        let flashing = plan.files().flashing();
        let to = flashing.release.as_ref().map(|r| r.version);
        let (doing, changes) = match (plan.runs(), to, &self.carried) {
            (board::Runs::SpareDongle { identity, .. }, Some(to), Some(carried)) => {
                let behind = match identity {
                    _ if flashing.bootloader.is_none() => seen::Behind::Firmware(to),
                    Some(i) if i.firmware_version == to => seen::Behind::Bootloader,
                    _ => seen::Behind::Both(to),
                };
                let parts = update_part_list(identity.as_ref(), behind, carried);
                ("Updating", parts)
            }
            _ => {
                let bootloader = flashing.bootloader.map(|tag| format!("bootloader {tag}"));
                let firmware = to.map(|v| format!("firmware {}", crate::format::version(v)));
                let parts = bootloader.into_iter().chain(firmware).collect();
                ("Setting up", parts)
            }
        };
        let name = match &flashing.release {
            Some(release) => board::display_name(&release.board).to_string(),
            None => self.name_of(plan.board()),
        };
        ProgressBox {
            title: format!("{doing} {name}"),
            changes: changes.iter().map(|part| sentence(part)).collect(),
            timeline: Timeline::new(&plan.work()),
        }
    }

    fn convert_box(&self, conversion: &convert::Conversion) -> ProgressBox {
        ProgressBox {
            title: format!("Converting {}", self.name_of(conversion.board())),
            changes: Vec::new(),
            timeline: Timeline::new(&conversion.work()),
        }
    }

    fn name_of(&self, board: &board::Board) -> String {
        self.row(&board.serial)
            .map_or(crate::PRODUCT.to_string(), Row::name)
    }

    fn waiting_mut(&mut self) -> Option<&mut Waiting> {
        match &mut self.connection {
            Connection::Disconnected(Some(Absence::Restarting(waiting))) => Some(waiting),
            Connection::Disconnected(_) | Connection::Connected(_) => None,
        }
    }

    fn waiting(&self) -> Option<&Waiting> {
        match &self.connection {
            Connection::Disconnected(Some(Absence::Restarting(waiting))) => Some(waiting),
            Connection::Disconnected(_) | Connection::Connected(_) => None,
        }
    }

    fn answer_prompt(&mut self, prompt: Prompt) {
        // The new run must be younger than the wait, so this is read before the request.
        let asked = Instant::now();
        if let Some(restart) = self.session_mut().and_then(|s| s.answer(prompt)) {
            self.connection = Connection::Disconnected(Some(Absence::Restarting(Waiting {
                restart,
                asked,
                before: convert::serials(self.rows.iter().map(|r| &r.found)),
                trouble: None,
            })));
        }
    }

    /// Skips the reads only a full poll needs.
    fn tick_window(&mut self) {
        if let Some(session) = self.session_mut()
            && let Err(e) = session.refresh_window()
        {
            self.disconnect(&e);
        }
    }

    /// The board restarts while no poll runs, so its row would keep the old read.
    fn before_restart(&mut self, serial: &str) {
        self.connection = Connection::Disconnected(None);
        self.rows
            .retain(|r| r.found.serial.as_deref() != Some(serial));
    }

    fn flash(&mut self, plan: flashing::Plan, report: &mut dyn FnMut(Option<flashing::Step>)) {
        let serial = plan.board().serial.clone();
        self.before_restart(&serial);
        self.flashed = Some(Flashed {
            serial,
            version: plan.files().flashing().release.map(|r| r.version),
            setup: matches!(plan.runs(), board::Runs::Loader { .. }),
        });
        self.failure = match self.boards.flash(plan, report) {
            Ok(Ok(_)) => None,
            Ok(Err(mismatch)) => Some(Failure::Error(sentence(&mismatch.to_string()))),
            Err(e) => Some(failed(&e)),
        };
    }

    fn convert(
        &mut self,
        conversion: convert::Conversion,
        report: &mut dyn FnMut(Option<flashing::Step>),
    ) {
        let serial = conversion.board().serial.clone();
        self.before_restart(&serial);
        self.failure = match self.boards.convert(conversion, report) {
            Ok(convert::Converted::Back(_)) => {
                self.back_to_list();
                None
            }
            Ok(convert::Converted::Refused(nordic)) => {
                // A restarted dongle's Nordic bootloader shows another serial than the dongle.
                self.shown = Some(nordic);
                Some(Failure::ConversionRefused)
            }
            Ok(convert::Converted::NotBack) => {
                Some(Failure::Error(format!("{}.", sentence(convert::NOT_BACK))))
            }
            Err(e) => Some(failed(&e)),
        };
    }

    /// What the followed board's screen or live view offers to flash, with its row.
    fn offer(&self) -> Option<(&Row, Offer)> {
        let row = self.shown_row()?;
        let offer = match (
            self.screen(),
            seen::standing(&row.seen, self.carried.as_ref()),
        ) {
            (Screen::Board, seen::Standing::SetUp) => Offer::SetUp,
            (Screen::Board, seen::Standing::CantReach) => Offer::Udev,
            (Screen::Board | Screen::Live, seen::Standing::Convert) if self.carried.is_some() => {
                Offer::Convert
            }
            (Screen::Misfit, seen::Standing::TooOld(to)) => {
                Offer::Update(seen::Behind::Firmware(to))
            }
            (Screen::Misfit | Screen::Live, seen::Standing::Behind(behind)) => {
                Offer::Update(behind)
            }
            _ => return None,
        };
        Some((row, offer))
    }

    /// Takes the key while a setup or an update waits on the user; any key it does not name
    /// cancels.
    fn answer(&mut self, asking: Asking, key: KeyCode) -> Option<Outcome> {
        match asking {
            Asking::Which(boards) => {
                let picked = match key {
                    KeyCode::Char(c) => c
                        .to_digit(10)
                        .and_then(|n| crate::format::device_at(&boards, n as usize)),
                    _ => None,
                };
                if let Some(named) = picked.cloned() {
                    self.ask_to_confirm(&named);
                }
                None
            }
            Asking::Confirm(plan) => (key == KeyCode::Char('y')).then_some(Outcome::Flash(plan)),
            Asking::Convert(conversion) => {
                (key == KeyCode::Char('y')).then_some(Outcome::Convert(conversion))
            }
            Asking::Update(behind) => {
                let bootloader = match (key, behind) {
                    (KeyCode::Char('y'), seen::Behind::Firmware(_)) => false,
                    (KeyCode::Char('y'), _) => true,
                    (KeyCode::Char('f'), seen::Behind::Both(_)) => false,
                    _ => return None,
                };
                match self.planned(None, bootloader) {
                    Ok(plan) => Some(Outcome::Flash(Box::new(plan))),
                    Err(e) => {
                        self.plan_failed("Update", &e);
                        None
                    }
                }
            }
        }
    }

    /// Starts what the followed board offers: on its screen with enter, in its live view with u.
    /// `None` when the key starts nothing.
    fn start_offer(&mut self, key: KeyCode) -> Option<Option<Outcome>> {
        let (row, offer) = self.offer()?;
        let wanted = match self.screen() {
            Screen::Board => KeyCode::Enter,
            _ => KeyCode::Char(UPDATE_KEY),
        };
        if key != wanted {
            return None;
        }
        match offer {
            Offer::Udev => return Some(Some(Outcome::InstallUdev)),
            Offer::Convert => {
                let planned = self.followed_board().and_then(|(board, runs)| {
                    convert::conversion(self.boards.installer()?, board, runs)
                });
                match planned {
                    Ok(conversion) => self.asking = Some(Asking::Convert(Box::new(conversion))),
                    Err(e) => self.plan_failed("Convert", &e),
                }
            }
            Offer::Update(behind) => self.asking = Some(Asking::Update(behind)),
            Offer::SetUp => {
                let runs = row.seen.runs()?;
                match flashing::board_choice(&runs.which(), None) {
                    Ok(flashing::BoardChoice::Use(named)) => self.ask_to_confirm(&named),
                    Ok(flashing::BoardChoice::Ask(boards)) => {
                        self.asking = Some(Asking::Which(boards));
                    }
                    Err(e) => self.plan_failed("Update", &e),
                }
            }
        }
        Some(None)
    }

    /// The plan for flashing the followed board as `named`, or as the board its firmware names.
    fn planned(&self, named: Option<&ZephyrBoard>, bootloader: bool) -> Result<flashing::Plan> {
        let (board, runs) = self.followed_board()?;
        let flashing::BoardChoice::Use(named) = flashing::board_choice(&runs.which(), named)?
        else {
            anyhow::bail!("the tool cannot tell which board it is");
        };
        let files = self.boards.files(&named, bootloader)?;
        flashing::plan(files, board, runs)
    }

    /// The followed board and what it runs, as its offer was read.
    fn followed_board(&self) -> Result<(board::Board, board::Runs)> {
        let (row, _) = self.offer().context("the board is gone")?;
        let Some(runs) = row.seen.runs() else {
            anyhow::bail!("the board's state is unknown");
        };
        let board = board::Board {
            serial: row
                .found
                .serial
                .clone()
                .context("the board has no serial")?,
            kind: row.found.kind.clone(),
        };
        Ok((board, runs))
    }

    /// Asks to confirm setting up the followed board as `named`, with the bootloader update.
    fn ask_to_confirm(&mut self, named: &ZephyrBoard) {
        match self.planned(Some(named), true) {
            Ok(plan) => self.asking = Some(Asking::Confirm(Box::new(plan))),
            Err(e) => self.plan_failed("Update", &e),
        }
    }

    /// Shows why a flash could not be planned: in the live view's box, or on the board screen.
    fn plan_failed(&mut self, title: &'static str, e: &anyhow::Error) {
        let text = sentence(&error_text(e));
        match self.session_mut() {
            Some(session) => {
                session.overlay = Some(Overlay::Notice(Modal::trouble(title, &text, None)));
            }
            None => self.failure = Some(Failure::Error(text)),
        }
    }

    fn update_question(&self, behind: seen::Behind) -> Option<String> {
        let (row, _) = self.offer()?;
        let identity = match &row.seen {
            Seen::Dongle { identity, .. } => identity.as_ref(),
            _ => None,
        };
        let parts = update_part_list(identity, behind, self.carried.as_ref()?);
        Some(format!("Update {}?", parts.join(", ")))
    }

    /// What the board screen asks, as `draw_board` shows it.
    fn asks(&self) -> Vec<Said> {
        match &self.asking {
            // An update is asked about over the live view.
            None | Some(Asking::Update(_)) => Vec::new(),
            Some(Asking::Which(boards)) => [
                Said::Prose("Which board is it? The boards page shows each one:".into()),
                Said::Command(format!("  {BOARDS_PAGE}")),
            ]
            .into_iter()
            .chain(
                boards
                    .iter()
                    .enumerate()
                    .map(|(i, b)| Said::Pick(i + 1, board::pick_name(b))),
            )
            .collect(),
            Some(Asking::Confirm(plan)) => {
                let flashing = plan.files().flashing();
                let firmware = flashing.release.map_or(flashing.file.to_string(), |r| {
                    format!(
                        "SpareDongle {} for the {}",
                        crate::format::version(r.version),
                        board::display_name(&r.board)
                    )
                });
                let what = match flashing.bootloader {
                    Some(tag) => format!("Set up installs bootloader {tag}, then {firmware}."),
                    None => format!("Set up installs {firmware}."),
                };
                vec![Said::Prose(what)]
            }
            Some(Asking::Convert(conversion)) => {
                convert::question(&conversion.board().serial, conversion.runs())
                    .into_iter()
                    .map(Said::Prose)
                    .collect()
            }
        }
    }

    /// Why the followed dongle's firmware does not open, with its update's question or what else
    /// helps; or why its update failed.
    fn misfit_modal(&self) -> Option<Modal> {
        if let Some(failure) = &self.failure {
            return Some(Modal::trouble(
                "Update",
                &failure.text(),
                Some("any key closes"),
            ));
        }
        let Opening::Misfit { identity, mismatch } = self.shown_row()?.seen.opening() else {
            return None;
        };
        let (then, keys, note) = match self.offer() {
            Some((_, Offer::Update(behind))) => (
                self.update_question(behind)?,
                update_keys(behind),
                "any other key cancels",
            ),
            _ if mismatch.tool_behind() => (
                "Update spare-dongle to use it.".into(),
                Vec::new(),
                "any key closes",
            ),
            _ => (NO_FIRMWARE.into(), Vec::new(), "any key closes"),
        };
        Some(Modal {
            title: "Update".into(),
            body: vec![
                paragraph(&misfit(identity.as_ref(), mismatch)),
                vec![Line::default()],
                paragraph(&then),
            ],
            keys,
            note: Some(note),
            color: HINT_COLOR,
        })
    }

    /// Takes the key while the box over the list is open; any key but an update's closes it.
    fn answer_misfit(&mut self, key: KeyCode) -> Option<Outcome> {
        if self.failure.is_none()
            && let Some((_, Offer::Update(behind))) = self.offer()
        {
            let outcome = self.answer(Asking::Update(behind), key);
            // A plan that failed left its error, which the box shows next.
            if outcome.is_some() || self.failure.is_some() {
                return outcome;
            }
        }
        self.back_to_list();
        None
    }

    /// The update's or the conversion's question over the live view.
    fn asking_modal(&self) -> Option<Modal> {
        match &self.asking {
            Some(Asking::Update(behind)) => Some(Modal::question(
                "Update",
                paragraph(&self.update_question(*behind)?),
                update_keys(*behind),
            )),
            Some(Asking::Convert(conversion)) => Some(Modal::question(
                "Convert",
                paragraph(
                    &convert::question(&conversion.board().serial, conversion.runs()).join(" "),
                ),
                vec![("y".into(), "convert".into())],
            )),
            _ => None,
        }
    }

    fn poll(&mut self) {
        let boxed = self.screen() == Screen::Misfit;
        let picked = self.rows.get(self.at).map(|r| r.found.clone());
        match self.boards.find() {
            Ok(found) => {
                let boards = &self.boards;
                self.rows =
                    seen::refreshed(std::mem::take(&mut self.rows), found, |f| boards.read(f));
                self.find_error = None;
            }
            Err(e) => self.find_error = Some(error_text(&e)),
        }
        self.at = picked
            .and_then(|picked| self.rows.iter().position(|r| r.found.same_board(&picked)))
            .unwrap_or(self.at)
            .min(self.rows.len().saturating_sub(1));
        if boxed && self.shown_row().is_none() {
            self.back_to_list();
        }
        let still_offered = match (&self.asking, self.offer()) {
            (Some(Asking::Which(_) | Asking::Confirm(_)), Some((_, Offer::SetUp))) => true,
            (Some(Asking::Update(asked)), Some((_, Offer::Update(now)))) => *asked == now,
            (Some(Asking::Convert(_)), Some((_, Offer::Convert))) => true,
            _ => false,
        };
        if !still_offered {
            self.asking = None;
        }
        if std::mem::take(&mut self.first_poll)
            && self.shown.is_none()
            && let [only] = self.rows.as_slice()
        {
            self.shown = only.found.serial.clone();
        }
        if self.shown_row().is_none()
            && let Some(waiting) = self.waiting()
            && matches!(waiting.restart, Restart::Bootloader)
            && let Some(nordic) =
                convert::appeared_nordic(&waiting.before, self.rows.iter().map(|r| &r.found))
        {
            self.follow(nordic.serial);
        }
        let kind = self.shown_row().map(|r| r.found.kind.clone());
        if let Some(waiting) = self.waiting_mut() {
            match kind {
                Some(board::Kind::Dongle) => {}
                Some(_) => self.connection = Connection::Disconnected(None),
                None => waiting.trouble = None,
            }
        }
        let status = match self.session_mut() {
            Some(session) => session.device.status(),
            None => {
                let Some(serial) = self
                    .shown
                    .as_deref()
                    .filter(|s| self.row(s).is_some_and(Row::opens))
                else {
                    return;
                };
                match self.boards.open(serial) {
                    Ok((_, status, _))
                        if self
                            .waiting()
                            .is_some_and(|w| w.in_time() && w.precedes(&status)) =>
                    {
                        return;
                    }
                    Ok((device, status, running)) => {
                        let reached = self
                            .flashed
                            .take_if(|f| f.serial == serial)
                            .filter(|f| f.version == Some(running.identity.firmware_version));
                        let mut session = Session::new(device, status.clone(), running);
                        if std::mem::take(&mut self.info_on_connect) {
                            session.overlay = Some(Overlay::Info);
                        }
                        if let Some(reached) = reached {
                            self.failure = None;
                            if reached.setup {
                                session.overlay = Some(Overlay::FirstProtocol);
                            }
                        }
                        if let Some(failure) = self.failure.take() {
                            session.overlay = Some(Overlay::Notice(Modal::trouble(
                                "Flash",
                                &failure.text(),
                                None,
                            )));
                        }
                        if let Some(Restart::Switch(to)) = self.waiting().map(|w| w.restart)
                            && status.protocol() != to
                        {
                            session.fail(&anyhow::anyhow!(runs_another(status.protocol(), to)));
                        }
                        self.connection = Connection::Connected(session);
                        Ok(status)
                    }
                    Err(e) => {
                        match self.waiting_mut() {
                            Some(waiting) => waiting.trouble = Some(error_text(&e)),
                            None => self.disconnect(&e),
                        }
                        return;
                    }
                }
            }
        };
        self.refresh(status);
    }
}

/// One kind's panel: the key that steps it, the slot it shows and, while its kind has more than
/// one device, its place among them counted from 1 and their count.
#[derive(Clone, Copy)]
struct Panel<'a> {
    key: char,
    history: &'a SlotHistory,
    place: Option<(usize, usize)>,
}

impl<T: Transport> Session<T> {
    /// The shown slots holding a `kind`, in the order its key steps through them: the one used
    /// last, then the other connected ones, then those not connected.
    fn of_kind(&self, kind: DeviceKind) -> Vec<&SlotHistory> {
        let status = &self.history.status;
        let mut slots: Vec<(&SlotHistory, (bool, LinkHealth))> = self
            .history
            .slots
            .iter()
            .filter_map(|h| {
                let slot = status.slot(h.device.slot)?;
                (slot.kind == kind).then(|| (h, (slot.used_last, slot_health(status, slot))))
            })
            .collect();
        slots.sort_by_key(|(_, rank)| std::cmp::Reverse(*rank));
        slots.into_iter().map(|(h, _)| h).collect()
    }

    /// `of_kind`, and the place in it of the slot `kind`'s panel shows: the one its key stepped to
    /// while that is still shown, and otherwise the first.
    fn place(&self, kind: DeviceKind) -> (Vec<&SlotHistory>, usize) {
        let slots = self.of_kind(kind);
        let stepped = self
            .stepped
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, slot)| *slot);
        let at = slots
            .iter()
            .position(|h| Some(h.device.slot) == stepped)
            .unwrap_or(0);
        (slots, at)
    }

    /// The panels the view draws at `width`, left to right, and the one it leaves out where only one
    /// fits.
    fn panels(&self, width: u16) -> (Vec<Panel<'_>>, Option<Panel<'_>>) {
        let mut panels: Vec<(DeviceKind, Panel)> = PANEL_KEYS
            .iter()
            .filter_map(|&(key, kind)| {
                let (slots, at) = self.place(kind);
                let panel = Panel {
                    key,
                    history: slots.get(at)?,
                    place: (slots.len() > 1).then_some((at + 1, slots.len())),
                };
                Some((kind, panel))
            })
            .collect();
        let hidden = (panels.len() > panels_fitting(width))
            .then(|| panels.iter().position(|(kind, _)| *kind != self.one_kind))
            .flatten()
            .map(|at| panels.remove(at).1);
        (panels.into_iter().map(|(_, panel)| panel).collect(), hidden)
    }

    /// Brings `kind`'s panel into view while only one panel fits, and otherwise steps it to the
    /// next of `of_kind`, following the one used last again once it wraps.
    fn step_panel(&mut self, kind: DeviceKind, one_panel: bool) {
        if one_panel && self.one_kind != kind {
            self.one_kind = kind;
            return;
        }
        let (slots, at) = self.place(kind);
        let next = slots.get(at + 1).map(|h| h.device.slot);
        self.stepped.retain(|(k, _)| *k != kind);
        self.stepped.extend(next.map(|slot| (kind, slot)));
    }

    fn new(device: Device<T>, status: Status, running: Running) -> Self {
        Session {
            device,
            running,
            history: History::new(status),
            stepped: Vec::new(),
            one_kind: DeviceKind::Keyboard,
            refresh_error: None,
            pane: Pane::History,
            overlay: None,
            message: String::new(),
            pairing_hidden: false,
            heard: Vec::new(),
        }
    }

    fn protocol(&self) -> Protocol {
        self.history.status.protocol()
    }

    fn handle(&mut self, key: KeyCode, drawn: Drawn) -> Option<Outcome> {
        self.message.clear();
        match self.overlay.take() {
            Some(Overlay::ChoosingProtocol) => {
                self.overlay =
                    chosen(self.protocol(), key).map(|to| Overlay::Confirming(Prompt::Switch(to)));
                return None;
            }
            Some(Overlay::FirstProtocol) => {
                return first_protocol(key).map(|to| {
                    self.message = "working…".into();
                    Outcome::Answer(Prompt::Switch(to))
                });
            }
            Some(Overlay::Confirming(prompt)) => {
                return (key == KeyCode::Char('y')).then(|| {
                    self.message = "working…".into();
                    Outcome::Answer(prompt)
                });
            }
            Some(Overlay::Notice(_) | Overlay::Info) => return None,
            None => {}
        }
        if key == KeyCode::Esc && matches!(self.shown(), Some(Shown::Pairing)) {
            self.pairing_hidden = true;
            return None;
        }
        if matches!(self.shown(), Some(Shown::Pairing))
            && let KeyCode::Char(c) = key
            && let Some(place) = c.to_digit(10)
            && let Some(device) = device_at(&self.heard, place as usize).cloned()
        {
            return self.pick(device);
        }
        let rows = drawn.event_rows;
        let history = &mut self.history;
        match key {
            KeyCode::Char('q') => return Some(Outcome::Quit),
            KeyCode::Char(CHANNEL_DOWN_KEY) => self.step(Step::Down),
            KeyCode::Char(CHANNEL_UP_KEY) => self.step(Step::Up),
            KeyCode::Char(c) if let Some((_, kind)) = PANEL_KEYS.iter().find(|p| p.0 == c) => {
                self.step_panel(*kind, drawn.one_panel);
            }
            KeyCode::Char(PAIR_KEY) => return self.pair(),
            KeyCode::Char(PROTOCOL_KEY) => self.overlay = Some(Overlay::ChoosingProtocol),
            KeyCode::Char(c)
                if let Pane::Devices(devices) = &self.pane
                    && let Some(place) = c.to_digit(10)
                    && let Some(device) = device_at(devices, place as usize) =>
            {
                self.overlay = Some(Overlay::Confirming(Prompt::Forget(device.clone())));
            }
            KeyCode::Char(c) => match self.key(c) {
                Some(Key::Ask(prompt)) => self.overlay = Some(Overlay::Confirming(prompt)),
                Some(Key::Noise) => self.measure_noise(),
                Some(Key::Moves) => self.show_moves(),
                Some(Key::Devices) => self.show_devices(),
                Some(Key::Info) => self.overlay = Some(Overlay::Info),
                None => {}
            },
            KeyCode::Esc => self.pane = Pane::History,
            KeyCode::Left if let Some(width) = drawn.plot_width => history.scroll_older(width),
            KeyCode::Right if let Some(width) = drawn.plot_width => history.scroll_newer(width),
            KeyCode::Up => history.scroll_events(EventsMove::Newer(1), rows),
            KeyCode::Down => history.scroll_events(EventsMove::Older(1), rows),
            KeyCode::PageUp => history.scroll_events(EventsMove::Newer(rows), rows),
            KeyCode::PageDown => history.scroll_events(EventsMove::Older(rows), rows),
            KeyCode::Home => history.scroll_events(EventsMove::Newest, rows),
            KeyCode::End => history.scroll_events(EventsMove::Oldest, rows),
            _ => {}
        }
        None
    }

    fn key(&self, c: char) -> Option<Key> {
        action_keys(self.protocol())
            .into_iter()
            .find(|(k, _, _)| *k == c)
            .map(|(_, _, key)| key)
    }

    fn show_devices(&mut self) {
        let protocol = self.protocol();
        match self.device.devices(protocol) {
            Ok(devices) => self.pane = Pane::Devices(devices),
            Err(e) => self.fail(&e),
        }
    }

    fn show_moves(&mut self) {
        match self.device.watch() {
            Ok(w) => self.pane = Pane::Moves(w),
            Err(e) => self.fail(&e),
        }
    }

    fn pair(&mut self) -> Option<Outcome> {
        if self.pairing_hidden {
            self.pairing_hidden = false;
            return None;
        }
        match self.device.pair() {
            Ok(()) => Some(Outcome::Poll),
            Err(e) => {
                self.fail(&e);
                None
            }
        }
    }

    fn step(&mut self, step: Step) {
        let status = &mut self.history.status;
        let Some(to) = step_channel(&status.keyboard_channels(), status.channel, step) else {
            return;
        };
        match crate::cli::move_link(&mut self.device, status, to) {
            Ok(line) => {
                status.channel = to;
                self.message = line;
            }
            Err(e) => self.fail(&e),
        }
    }

    fn fail(&mut self, e: &anyhow::Error) {
        self.message.clear();
        self.overlay = Some(Overlay::Notice(Modal::trouble(
            "Failed",
            &error_text(e),
            Some("any key closes"),
        )));
    }

    /// Returns the error that lost the dongle.
    fn refresh(&mut self, status: Result<Status>) -> Result<()> {
        let refreshed = status
            .and_then(|s| self.history.refresh(&mut self.device, s))
            .and_then(|()| self.reread_pane())
            .and_then(|()| self.reread_heard());
        self.settle(refreshed)
    }

    /// A restart shows in the uptime, which only a full refresh compares.
    fn refresh_window(&mut self) -> Result<()> {
        let read = self
            .device
            .status()
            .map(|s| self.history.status.pairing_window = s.pairing_window)
            .and_then(|()| self.reread_heard());
        self.settle(read)
    }

    fn settle(&mut self, refreshed: Result<()>) -> Result<()> {
        match refreshed {
            Ok(()) => self.refresh_error = None,
            Err(e) if e.is::<Lost>() => return Err(e),
            Err(e) => self.refresh_error = Some(error_text(&e)),
        }
        if !self.history.status.pairing_window.is_open() {
            self.pairing_hidden = false;
        }
        Ok(())
    }

    fn reread_heard(&mut self) -> Result<()> {
        self.heard = if matches!(
            self.history.status.pairing_window,
            PairingWindow::Picking { .. }
        ) {
            self.device.heard()?
        } else {
            Vec::new()
        };
        Ok(())
    }

    fn pick(&mut self, device: HeardDevice) -> Option<Outcome> {
        match self.device.pair_with(&device) {
            Ok(()) => {
                self.heard.clear();
                Some(Outcome::Poll)
            }
            Err(e) => {
                self.fail(&e);
                None
            }
        }
    }

    fn reread_pane(&mut self) -> Result<()> {
        let protocol = self.protocol();
        match &mut self.pane {
            Pane::Moves(w) => *w = self.device.watch()?,
            Pane::Devices(devices) => *devices = self.device.devices(protocol)?,
            Pane::History | Pane::Noise(_) => {}
        }
        Ok(())
    }

    fn measure_noise(&mut self) {
        match self.device.noise() {
            Ok(n) => {
                self.pane = Pane::Noise(n);
                self.message = "done".to_string();
            }
            Err(e) => self.fail(&e),
        }
    }

    fn answer(&mut self, prompt: Prompt) -> Option<Restart> {
        let restart = match prompt {
            Prompt::Action(c) => self.device.action(c).map(|()| match c {
                Action::Reboot | Action::Reset => Some(Restart::Reboot),
                Action::Bootloader => Some(Restart::Bootloader),
                Action::Clear => {
                    self.message = "done".to_string();
                    None
                }
            }),
            Prompt::Forget(stored) => self.device.forget(&stored).map(|()| {
                self.message = "forgotten".to_string();
                None
            }),
            Prompt::Switch(to) => self.device.protocol(Some(to)).map(|(_, rebooting)| {
                if rebooting {
                    return Some(Restart::Switch(to));
                }
                self.message = format!("the dongle already runs {}", to.name());
                None
            }),
        };
        restart.unwrap_or_else(|e| {
            self.fail(&e);
            None
        })
    }

    /// Whether esc has nothing to close: no box, pane or pairing box.
    fn at_rest(&self) -> bool {
        matches!(self.pane, Pane::History)
            && !matches!(self.shown(), Some(Shown::Overlay | Shown::Pairing))
    }

    /// An overlay covers a failed reply, which covers the pairing box; the overlay takes keys first.
    fn shown(&self) -> Option<Shown> {
        if self.overlay.is_some() {
            Some(Shown::Overlay)
        } else if self.refresh_error.is_some() {
            Some(Shown::ReplyFailed)
        } else if self.history.status.pairing_window.is_open() && !self.pairing_hidden {
            Some(Shown::Pairing)
        } else {
            None
        }
    }

    fn modal(&self, tab: bool) -> Option<Modal> {
        match self.shown()? {
            Shown::Overlay => self.overlay_modal(tab),
            Shown::ReplyFailed => self
                .refresh_error
                .as_ref()
                .map(|e| Modal::trouble("Reply failed", e, None)),
            Shown::Pairing => self.pairing_modal(),
        }
    }

    fn pairing_modal(&self) -> Option<Modal> {
        let mut keys = Vec::new();
        let window = &self.history.status.pairing_window;
        let closing = |left: Duration| vec![paragraph(&sentence(&closes_in(left)))];
        let (title, body) = match window {
            PairingWindow::Closed => return None,
            PairingWindow::Pairing => ("Pairing", vec![paragraph(&sentence(DEVICE_PAIRING))]),
            PairingWindow::Open { closes_in: left }
            | PairingWindow::Picking {
                closes_in: left, ..
            } => {
                let how = paragraph(&sentence(pairing_how(self.protocol())));
                let list: Vec<_> = heard_lines(&self.heard)
                    .into_iter()
                    .map(|line| vec![toned_line(line)])
                    .collect();
                let numbers = match self.heard.len() {
                    0 => None,
                    1 => Some("1".to_string()),
                    n => Some(format!("1-{n}")),
                };
                keys.extend(numbers.map(|n| (n, "pick".to_string())));
                let countdown = match window {
                    PairingWindow::Picking { sole: Some(c), .. } => vec![paragraph(&sentence(
                        &sole_pairs_in(c.name.as_deref(), c.left),
                    ))],
                    _ => Vec::new(),
                };
                (
                    "Pairing open",
                    sections([vec![how], list, countdown, closing(*left)]),
                )
            }
            PairingWindow::Picked {
                name,
                closes_in: left,
            } => {
                let picked = vec![paragraph(&sentence(&pairing_picked(name.as_deref())))];
                ("Pairing open", sections([picked, closing(*left)]))
            }
            PairingWindow::PasskeyAwaited(a) => {
                let prompt = passkey_prompt(a);
                let next = tone_style(Tone::Passkey).add_modifier(Modifier::REVERSED);
                let style = |i: usize| match a.entry {
                    PasskeyEntry::Clicked { entered } if i < usize::from(entered) => {
                        Style::new().add_modifier(Modifier::DIM)
                    }
                    PasskeyEntry::Clicked { entered } if i == usize::from(entered) => next,
                    _ => tone_style(Tone::Passkey),
                };
                let close = prompt.close.map(|c| {
                    if a.clicks_done() {
                        Span::styled(c, next)
                    } else {
                        Span::raw(c)
                    }
                });
                let body = words(&sentence(prompt.verb))
                    .into_iter()
                    .chain(
                        prompt
                            .entries
                            .into_iter()
                            .enumerate()
                            .map(|(i, e)| Span::styled(e, style(i))),
                    )
                    .chain(words(&prompt.after))
                    .chain(close)
                    .map(Line::from)
                    .collect();
                ("Passkey", vec![body])
            }
        };
        keys.push(("esc".into(), "hides".into()));
        Some(Modal {
            title: title.into(),
            body,
            keys,
            note: None,
            color: Color::Yellow,
        })
    }

    fn overlay_modal(&self, tab: bool) -> Option<Modal> {
        Some(match self.overlay.as_ref()? {
            Overlay::ChoosingProtocol => protocol_choice(self.protocol()),
            Overlay::FirstProtocol => first_protocol_choice(&self.running),
            Overlay::Confirming(p) => Modal::question(
                "Confirm",
                toned_paragraph(p.question()),
                vec![("y".into(), "yes".into())],
            ),
            Overlay::Notice(m) => m.clone(),
            Overlay::Info => info_modal(&self.history.status, &self.running, tab),
        })
    }

    /// Whether every card's legend has room for the chart's keys in a view `width` wide.
    fn legend_holds_keys(&self, width: u16) -> bool {
        let cards = u16::try_from(self.panels(width).0.len().max(1)).unwrap_or(u16::MAX);
        history_keys_fit(width / cards)
    }

    fn help(&self, width: usize, tab: bool) -> Vec<Line<'static>> {
        if !self.message.is_empty() {
            return flow(words(&self.message), " ", width);
        }
        let mut hints: Vec<(String, &'static str)> = action_keys(self.protocol())
            .into_iter()
            .map(|(key, label, _)| (key.to_string(), label))
            .collect();
        if tab {
            hints.push((TAB_HINT.0.into(), TAB_HINT.1));
        }
        if matches!(self.pane, Pane::History)
            && !self.legend_holds_keys(u16::try_from(width).unwrap_or(u16::MAX))
        {
            hints.push((HISTORY_KEYS.into(), "history"));
        }
        hints.extend([("esc", "back"), ("q", "quit")].map(|(key, does)| (key.to_string(), does)));
        key_hints(hints, width)
    }
}

impl<T: Transport> App<T> {
    fn new(shown: Option<String>, boards: Box<dyn Boards<T>>) -> Self {
        App {
            boards,
            shown,
            rows: Vec::new(),
            find_error: None,
            at: 0,
            first_poll: true,
            carried: seen::carried(),
            connection: Connection::Disconnected(None),
            drawn: Drawn::default(),
            info_on_connect: false,
            asking: None,
            failure: None,
            flashed: None,
        }
    }

    /// The list and tab keep the boards of the last listing, so a listing error shows on every
    /// screen.
    fn view(&self, width: usize) -> (Option<&Session<T>>, Vec<Line<'static>>) {
        let hints = |hints: Vec<(String, &'static str)>| key_hints(hints, width);
        let (session, help) = match (self.screen(), &self.asking) {
            (Screen::List | Screen::Misfit, _) => (
                None,
                hints(vec![
                    ("↑/↓".into(), "pick"),
                    ("enter".into(), "open"),
                    ("q".into(), "quit"),
                ]),
            ),
            (Screen::Board, Some(Asking::Which(boards))) => (
                None,
                hints(vec![
                    (format!("1-{}", boards.len()), "board"),
                    ("esc".into(), "cancel"),
                ]),
            ),
            (Screen::Board, Some(Asking::Confirm(_))) => (
                None,
                hints(vec![("y".into(), "set up"), ("esc".into(), "cancel")]),
            ),
            (Screen::Board, Some(Asking::Convert(_))) => (
                None,
                hints(vec![("y".into(), "convert"), ("esc".into(), "cancel")]),
            ),
            (Screen::Board, None) if let Some((_, offer)) = self.offer() => {
                let does = match offer {
                    Offer::SetUp => "set up",
                    Offer::Update(_) => "update",
                    Offer::Udev => "install with sudo",
                    Offer::Convert => "convert",
                };
                (None, board_hints(Some(does), self.can_tab(), width))
            }
            _ => self.connection.view(width, self.can_tab()),
        };
        let error = self
            .find_error
            .iter()
            .flat_map(|e| flow(words(e), " ", width));
        (session, error.chain(help).collect())
    }

    /// The serials `tab` steps through: those of the dongles the live view opens.
    fn live_serials(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| r.opens())
            .filter_map(|r| r.found.serial.clone())
            .collect()
    }

    fn can_tab(&self) -> bool {
        next_board(&self.live_serials(), self.shown.as_deref()).is_some()
    }

    /// `None` while the only dongle is gone.
    fn board_shown(&self) -> Option<String> {
        let serial = self.shown.as_deref()?;
        let name = match &self.connection {
            Connection::Connected(session) => {
                let board = &session.running.board;
                let name = board::display_name(board);
                if self.another_on(board, serial) {
                    format!("{name} {serial}")
                } else {
                    name.to_string()
                }
            }
            Connection::Disconnected(_) if self.can_tab() => serial.to_string(),
            Connection::Disconnected(_) => return None,
        };
        let found = self.live_serials();
        Some(match found.iter().position(|s| s == serial) {
            Some(i) if found.len() > 1 => {
                format!("board {} of {}{TITLE_SEPARATOR}{name}", i + 1, found.len())
            }
            _ => name,
        })
    }

    /// Whether `tab` steps to a dongle on `named` other than the one with `serial`.
    fn another_on(&self, named: &ZephyrBoard, serial: &str) -> bool {
        self.rows.iter().any(|r| {
            r.opens()
                && r.found.serial.as_deref() != Some(serial)
                && matches!(&r.seen, Seen::Dongle { board, .. } if board == named)
        })
    }

    fn poll_every(&self) -> Duration {
        let Connection::Connected(session) = &self.connection else {
            return POLL_EVERY;
        };
        match session.history.status.pairing_window {
            PairingWindow::PasskeyAwaited(_)
            | PairingWindow::Open { .. }
            | PairingWindow::Picking { .. }
            | PairingWindow::Picked { .. } => crate::cli::PAIRING_POLL,
            PairingWindow::Closed | PairingWindow::Pairing => POLL_EVERY,
        }
    }

    fn session_mut(&mut self) -> Option<&mut Session<T>> {
        match &mut self.connection {
            Connection::Connected(session) => Some(session),
            Connection::Disconnected(_) => None,
        }
    }

    fn handle(&mut self, key: KeyCode) -> Option<Outcome> {
        if let Some(asking) = self.asking.take() {
            return self.answer(asking, key);
        }
        if self.screen() == Screen::Misfit {
            return self.answer_misfit(key);
        }
        if self.screen() != Screen::List
            && self.session_mut().is_none_or(|s| s.at_rest())
            && let Some(outcome) = self.start_offer(key)
        {
            return outcome;
        }
        if key == KeyCode::Char('q') && self.session_mut().is_none() {
            return Some(Outcome::Quit);
        }
        if self.screen() == Screen::List {
            return self.handle_list(key);
        }
        if key == KeyCode::Tab
            && let Some(next) = next_board(&self.live_serials(), self.shown.as_deref())
        {
            if let Connection::Connected(session) = &self.connection {
                self.info_on_connect = matches!(session.overlay, Some(Overlay::Info));
            }
            self.follow(next.clone());
            return Some(Outcome::Poll);
        }
        if self.screen() == Screen::Board && key == KeyCode::Esc {
            self.back_to_list();
            return None;
        }
        let drawn = self.drawn;
        match self.session_mut() {
            Some(session) if !(key == KeyCode::Esc && session.at_rest()) => {
                session.handle(key, drawn)
            }
            _ if key == KeyCode::Esc => {
                self.back_to_list();
                None
            }
            _ => None,
        }
    }

    fn handle_list(&mut self, key: KeyCode) -> Option<Outcome> {
        match key {
            KeyCode::Up => self.at = self.at.saturating_sub(1),
            KeyCode::Down => self.at = (self.at + 1).min(self.rows.len().saturating_sub(1)),
            KeyCode::Enter => {
                let serial = self.rows.get(self.at)?.found.serial.clone()?;
                self.follow(serial);
                return Some(Outcome::Poll);
            }
            _ => {}
        }
        None
    }

    fn follow(&mut self, serial: String) {
        self.shown = Some(serial);
        self.connection = Connection::Disconnected(None);
        self.asking = None;
        self.failure = None;
    }

    /// Closes the followed board's session, with the cursor on its row.
    fn back_to_list(&mut self) {
        self.at = self.cursor();
        self.shown = None;
        self.connection = Connection::Disconnected(None);
        self.info_on_connect = false;
        self.asking = None;
        self.failure = None;
    }

    /// The followed board's row in the list, or the one last picked.
    fn cursor(&self) -> usize {
        self.rows
            .iter()
            .position(|r| r.found.serial.is_some() && r.found.serial == self.shown)
            .unwrap_or(self.at)
    }

    fn shown_row(&self) -> Option<&Row> {
        self.row(self.shown.as_deref()?)
    }

    fn row(&self, serial: &str) -> Option<&Row> {
        self.rows
            .iter()
            .find(|r| r.found.serial.as_deref() == Some(serial))
    }

    /// The screen follows the board's row: a board gone from the list keeps the live view only
    /// while the view waits for its dongle after losing it.
    fn screen(&self) -> Screen {
        if let Connection::Connected(_) = self.connection {
            return Screen::Live;
        }
        let Some(serial) = &self.shown else {
            return Screen::List;
        };
        match self.row(serial).map(|r| r.seen.opening()) {
            Some(Opening::Live) => Screen::Live,
            Some(Opening::Misfit { .. }) => Screen::Misfit,
            None if matches!(self.connection, Connection::Disconnected(Some(_))) => Screen::Live,
            // Linux grants access to a dongle a moment after it is back.
            Some(Opening::Board) if self.waiting().is_some_and(Waiting::in_time) => Screen::Live,
            Some(Opening::Board) | None => Screen::Board,
        }
    }

    fn refresh(&mut self, status: Result<Status>) {
        if let Some(session) = self.session_mut()
            && let Err(e) = session.refresh(status)
        {
            self.disconnect(&e);
        }
    }

    fn disconnect(&mut self, reason: &anyhow::Error) {
        self.connection = Connection::Disconnected(Some(Absence::Lost(error_text(reason))));
    }

    fn draw(&mut self, f: &mut Frame) {
        self.draw_behind(f);
        if self.screen() == Screen::Misfit
            && let Some(modal) = self.misfit_modal()
        {
            draw_modal(f, modal);
        }
    }

    fn draw_behind(&mut self, f: &mut Frame) {
        match self.screen() {
            Screen::Live => self.draw_live(f),
            screen => {
                let (_, help) = self.view(usize::from(f.area().width));
                let [body, footer] =
                    Layout::vertical([Constraint::Min(0), Constraint::Length(help.len() as u16)])
                        .areas(f.area());
                if matches!(screen, Screen::List | Screen::Misfit) {
                    let (at, carried) = (self.cursor(), self.carried.as_ref());
                    draw_list(f, body, &self.rows, at, carried, self.list_note());
                } else {
                    let row = self.shown_row();
                    draw_board(
                        f,
                        body,
                        row,
                        self.carried.as_ref(),
                        matches!(self.offer(), Some((_, Offer::Convert))),
                        self.failure.as_ref(),
                        self.asks(),
                    );
                }
                f.render_widget(Paragraph::new(help), footer);
            }
        }
    }

    fn list_note(&self) -> Option<&'static str> {
        (self.rows.is_empty() && self.find_error.is_none()).then_some(
            "Plug in a board. A Pro Micro the tool does not find enters its bootloader when RST \
             is shorted to GND twice quickly.",
        )
    }

    fn draw_live(&mut self, f: &mut Frame) {
        let width = f.area().width;
        let (session, help) = self.view(usize::from(width));
        let history = session.map(|s| &s.history);
        let status = self.connection.status();
        let protocol = status.map(Status::protocol);
        let offer = self.offer().map(|(_, offer)| offer);
        let dongle_box = dongle_columns(
            status,
            session.is_some_and(|s| s.pairing_hidden),
            width.saturating_sub(2),
        );
        let dongle_rows = dongle_box.iter().map(Vec::len).max().unwrap_or(0);
        // Only the history pane continues a card below its rows; any other pane closes it.
        let card_borders = match session.map(|s| &s.pane) {
            Some(Pane::History) | None => Borders::ALL.difference(Borders::BOTTOM),
            Some(Pane::Noise(_) | Pane::Moves(_) | Pane::Devices(_)) => Borders::ALL,
        };
        let card_bottom = u16::from(card_borders.contains(Borders::BOTTOM));
        let [dongle, top, middle, bottom, footer] = Layout::vertical([
            Constraint::Length(dongle_rows as u16 + 2),
            Constraint::Length(1 + device_rows(protocol) + card_bottom),
            Constraint::Min(history_min_rows(protocol)),
            Constraint::Max(EVENT_ROWS as u16 + 2),
            Constraint::Length(help.len() as u16),
        ])
        .areas(f.area());
        let (shown, hidden) = session.map_or((Vec::new(), None), |s| s.panels(width));
        let mut panels: Vec<Option<Panel>> = shown.into_iter().map(Some).collect();
        if panels.is_empty() {
            panels.push(None);
        }
        let block = Block::bordered().title(padded(dongle_title(
            session.map(|s| (&s.history.status, &s.running)),
            offer.as_ref(),
            self.board_shown().as_deref(),
        )));
        draw_dongle_columns(f, block.inner(dongle), dongle_box);
        f.render_widget(block, dongle);
        let columns = Layout::horizontal(vec![Constraint::Fill(1); panels.len()]);
        for (area, panel) in columns.split(top).iter().zip(&panels) {
            let device = panel.map(|p| &p.history.device);
            let mut block = Block::new().borders(card_borders);
            if let Some((s, p)) = status.zip(*panel) {
                let mut title = device_title(s, &p.history.device, p.place);
                if p.place.is_some() {
                    title = keyed(p.key, title);
                }
                let title = padded(title);
                // The two corners, and a column of border between the titles.
                let room = usize::from(area.width).saturating_sub(title.width() + 3);
                block = block.title(title);
                if let Some(p) = &hidden {
                    let hidden = hidden_title(s, &p.history.device, p.place, p.key, room);
                    block = block.title(hidden.right_aligned());
                }
            }
            f.render_widget(
                Paragraph::new(slot_lines(status, device)).block(block),
                *area,
            );
        }
        let plot_width = match session.map(|s| (&s.pane, &s.history)) {
            Some((Pane::Noise(noise), history)) => {
                draw_noise(f, middle, noise, &history.status);
                None
            }
            Some((Pane::Moves(watch), history)) => {
                draw_moves(f, middle, watch, &history.status);
                None
            }
            Some((Pane::Devices(devices), history)) => {
                draw_devices(f, middle, devices, &history.status);
                None
            }
            Some((Pane::History, _)) | None => {
                let keys = session.is_some_and(|s| s.legend_holds_keys(width));
                columns
                    .split(middle)
                    .iter()
                    .zip(&panels)
                    .map(|(area, panel)| {
                        draw_history(f, *area, history, panel.map(|p| p.history), keys)
                    })
                    .min()
            }
        };
        let event_rows = draw_events(f, bottom, history);
        f.render_widget(Paragraph::new(help), footer);
        if let Some(modal) = self
            .asking_modal()
            .or_else(|| self.connection.modal(self.can_tab()))
        {
            draw_modal(f, modal);
        }
        self.drawn = Drawn {
            event_rows,
            plot_width,
            one_panel: hidden.is_some(),
        };
    }
}

impl<T: Transport> Connection<T> {
    fn status(&self) -> Option<&Status> {
        match self {
            Connection::Connected(session) => Some(&session.history.status),
            Connection::Disconnected(_) => None,
        }
    }

    fn view(&self, width: usize, tab: bool) -> (Option<&Session<T>>, Vec<Line<'static>>) {
        match self {
            Connection::Connected(session) => (Some(session), session.help(width, tab)),
            Connection::Disconnected(_) => (None, board_hints(None, tab, width)),
        }
    }

    fn modal(&self, tab: bool) -> Option<Modal> {
        match self {
            Connection::Connected(session) => session.modal(tab),
            Connection::Disconnected(absence) => absence.as_ref().map(Absence::modal),
        }
    }
}
