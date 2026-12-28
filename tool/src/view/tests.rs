use std::ops::Range;

use super::*;
use crate::device::testing::{Fake, error_part, parts};
use crate::format::{ChannelRole, pairing_how, uptime};
use crate::protocol::REPORT_LEN;
use crate::protocol::testing::{
    FIXTURE_LINK, awaited, clicked, clicked_entered, fixture, held, mouse_status, nuphy, opened,
    running, six_unifying_keyboards, status_of, status_running, unpaired,
};
use crate::protocol::{
    BUSY_DBM, Command, Detail, ErrorCode, Event, Minute, NOISE_BUCKETS, Noise, PRO_MICRO, Pairing,
    Protocol, Rssi, Running, Slot, SlotDevice, SlotMinute, SlotStatus,
};
use crate::seen::Speaks;
use crate::style::BOLT_COLOR;
use chrono::{DateTime, Local, TimeZone};
use ratatui::{Terminal, backend::TestBackend};
use spare_dongle_host::progress;

fn update_parts(
    identity: Option<&crate::protocol::Identity>,
    behind: seen::Behind,
    carried: &crate::seen::Carried,
) -> String {
    update_part_list(identity, behind, carried).join(", ")
}

fn events(indexes: Range<u32>) -> Vec<(u32, Event)> {
    let event = Event {
        time_ms: 0,
        detail: Ok(Detail::LinkLost {
            rssi: 0,
            since_input_s: 0,
            gap_ms: 0,
        }),
        slot: Some(0),
        kind: Some(DeviceKind::Keyboard),
        noise: None,
    };
    indexes.map(|i| (i, event)).collect()
}

#[test]
fn the_events_list_follows_the_newest() {
    let held = events(10..30);
    assert_eq!(events_window(&held, None, 8), 12..20);
    assert_eq!(events_window(&held[..5], None, 8), 0..5);
    assert_eq!(events_window(&[], None, 8), 0..0);
    assert_eq!(
        scrolled_top(&held[..5], None, 8, EventsMove::Older(1)),
        None
    );
}

#[test]
fn scrolling_holds_the_shown_events_as_new_ones_arrive() {
    let held = events(10..30);
    let top = scrolled_top(&held, None, 8, EventsMove::Older(3));
    assert_eq!(top, Some(26));
    assert_eq!(events_window(&held, top, 8), 9..17);
    let more = events(10..35);
    assert_eq!(events_window(&more, top, 8), 9..17);
}

#[test]
fn scrolling_stops_at_the_oldest_page() {
    let held = events(10..30);
    let top = scrolled_top(&held, None, 8, EventsMove::Older(100));
    assert_eq!(top, Some(17));
    assert_eq!(scrolled_top(&held, top, 8, EventsMove::Older(1)), Some(17));
    assert_eq!(scrolled_top(&held, None, 8, EventsMove::Oldest), Some(17));
}

#[test]
fn scrolling_back_to_the_newest_follows_it_again() {
    let held = events(10..30);
    let top = scrolled_top(&held, None, 8, EventsMove::Older(3));
    assert_eq!(scrolled_top(&held, top, 8, EventsMove::Newer(2)), Some(28));
    assert_eq!(scrolled_top(&held, top, 8, EventsMove::Newer(3)), None);
    assert_eq!(scrolled_top(&held, top, 8, EventsMove::Newer(50)), None);
    assert_eq!(scrolled_top(&held, top, 8, EventsMove::Newest), None);
}

#[test]
fn a_dropped_top_event_shows_the_oldest_page() {
    let held = events(10..30);
    assert_eq!(events_window(&held, Some(4), 8), 0..8);
}

#[test]
fn a_bar_strip_scales_to_its_largest_value_and_shows_every_nonzero_one() {
    assert_eq!(bar_strip(&[0, 1, 12, 6, 0]), (12, " ▁█▄ ".to_string()));
    assert_eq!(bar_strip(&[0, 0]), (0, "  ".to_string()));
    assert_eq!(bar_strip(&[]), (0, String::new()));
}

fn quiet() -> Minute {
    Minute {
        invalid: Some(0),
        dropped: 0,
        usb_retries: 0,
        noise: None,
        device: SlotMinute {
            packets: 1,
            gaps: Some(0),
            link_losses: Some(0),
            rssi: None,
            latency_max: None,
        },
    }
}

fn with_signal(dbm: i8) -> Minute {
    let mut m = quiet();
    m.device.rssi = Some(Rssi {
        min: dbm,
        avg: dbm,
        max: dbm,
    });
    m
}

fn boot() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 11, 12, 10, 0, 5).unwrap()
}

#[test]
fn the_time_axis_labels_the_first_middle_and_last_minute() {
    let shown: Vec<_> = (0..40).map(|i| (i, quiet())).collect();
    assert_eq!(
        time_axis(boot(), &shown),
        "╵10:00:05           ╵10:20:05  10:39:05╵"
    );
}

#[test]
fn the_time_axis_leaves_out_labels_that_would_touch() {
    let shown: Vec<_> = (0..20).map(|i| (i, quiet())).collect();
    assert_eq!(time_axis(boot(), &shown), "╵10:00:05  10:19:05╵");
    assert_eq!(time_axis(boot(), &shown[..3]), "╵10:00:05");
    assert_eq!(time_axis(boot(), &[]), "");
}

#[test]
fn every_counter_strip_plots_a_counter_a_minute_holds() {
    for strip in &STRIPS {
        if let Source::Counter(counter) = strip.source {
            let m = quiet();
            assert!(
                m.get(counter).or(m.device.get(counter)).is_some(),
                "{}",
                strip.name
            );
        }
    }
}

fn panel_with(marked: Minute, height: u16) -> Vec<String> {
    panel_in(Some(Protocol::Nuphy), marked, height)
}

fn silent() -> Device<Fake> {
    Device::numbered_from(Fake::new(|req| parts(req[0], req[1], &[])), 0)
}

struct NoDongles;

impl<T: Transport> Boards<T> for NoDongles {
    fn files(&self, _named: &ZephyrBoard, _bootloader: bool) -> Result<flashing::Files> {
        anyhow::bail!("no images")
    }

    fn installer(&self) -> Result<crate::convert::Installer> {
        anyhow::bail!("no images")
    }

    fn convert(
        &self,
        _conversion: crate::convert::Conversion,
        _report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<crate::convert::Converted> {
        anyhow::bail!("no board")
    }

    fn flash(
        &self,
        _plan: flashing::Plan,
        _report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<flashing::Reached> {
        anyhow::bail!("no board")
    }

    fn find(&self) -> Result<Vec<board::Found>> {
        Ok(Vec::new())
    }

    fn read(&self, _found: &board::Found) -> Seen {
        seen::testing::unread()
    }

    fn open(&self, _serial: &str) -> Result<(Device<T>, Status, Running)> {
        Err(dongle::none_found())
    }
}

type Plugged = std::rc::Rc<std::cell::RefCell<Vec<(String, Option<Status>)>>>;

/// Boards other than dongles, each found as it is and read as given.
type Others = std::rc::Rc<std::cell::RefCell<Vec<(board::Found, Seen)>>>;

/// What the fake flashed: the board's serial, the firmware's name and the bootloader tag; and the
/// error the next flash fails with, if any.
#[derive(Default)]
struct FlashLog {
    flashed: Vec<(String, String, Option<String>)>,
    /// The serials converted, and what the next conversion ends in; `Back("NEW")` when unset.
    converted: Vec<String>,
    conversion: Option<crate::convert::Converted>,
    no_installer: bool,
    fails_with: Option<String>,
    /// The error the next flash reports after the board took the files, as when it comes back
    /// too late for the runner.
    fails_after_writing: Option<String>,
    /// What a dongle runs where it differs from `running()`, as set by a test or a flash.
    running: std::collections::HashMap<String, Running>,
}

impl FlashLog {
    fn running(&self, serial: &str) -> Running {
        self.running.get(serial).cloned().unwrap_or_else(running)
    }
}

type Flashes = std::rc::Rc<std::cell::RefCell<FlashLog>>;

/// A dongle without a status fails to open. A flash that succeeds leaves the board running
/// SpareDongle on NuPhy.
struct FakeDongles(Plugged, Others, Flashes);

impl Boards<Fake> for FakeDongles {
    fn find(&self) -> Result<Vec<board::Found>> {
        Ok(self
            .0
            .borrow()
            .iter()
            .map(|(serial, _)| board::Found {
                serial: Some(serial.clone()),
                kind: board::Kind::Dongle,
            })
            .chain(self.1.borrow().iter().map(|(found, _)| found.clone()))
            .collect())
    }

    /// A dongle without a status reads as one whose reply did not.
    fn read(&self, found: &board::Found) -> Seen {
        if let Some((_, seen)) = self.1.borrow().iter().find(|(f, _)| f == found) {
            return seen.clone();
        }
        let plugged = self.0.borrow();
        let status = plugged
            .iter()
            .find(|(s, _)| Some(s) == found.serial.as_ref())
            .and_then(|(_, status)| status.as_ref());
        match status {
            Some(status) => {
                let running = self
                    .2
                    .borrow()
                    .running(found.serial.as_deref().unwrap_or(""));
                seen::testing::spare_dongle(
                    &running.board,
                    Some(running.identity),
                    Speaks::Ours(status.protocol()),
                )
            }
            None => seen::testing::unread(),
        }
    }

    fn installer(&self) -> Result<crate::convert::Installer> {
        if self.2.borrow().no_installer {
            anyhow::bail!("this spare-dongle carries no holyiot-installer.uf2");
        }
        Ok(crate::convert::testing::installer())
    }

    /// The board leaves; it comes back as `NEW` in the fork's bootloader, or as itself in
    /// Nordic's after a refusal.
    fn convert(
        &self,
        conversion: crate::convert::Conversion,
        _report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<crate::convert::Converted> {
        use crate::convert::Converted;
        let serial = conversion.board().serial.clone();
        self.2.borrow_mut().converted.push(serial.clone());
        let result = self
            .2
            .borrow_mut()
            .conversion
            .take()
            .unwrap_or(Converted::Back("NEW".into()));
        self.0.borrow_mut().retain(|(s, _)| *s != serial);
        let mut others = self.1.borrow_mut();
        others.retain(|(f, _)| f.serial.as_deref() != Some(serial.as_str()));
        let back = |serial: &str, shown: board::Shown| {
            (
                board::Found {
                    serial: Some(serial.into()),
                    kind: board::Kind::Bootloader(shown.clone(), "/dev/ttyACM1".into()),
                },
                seen::testing::loader(shown, false),
            )
        };
        match &result {
            Converted::Back(new) => others.push(back(
                new,
                board::Shown::Fork(crate::protocol::HOLYIOT.clone()),
            )),
            Converted::Refused(nordic) => others.push(back(nordic, board::Shown::Nordic)),
            Converted::NotBack => {}
        }
        Ok(result)
    }

    fn files(&self, named: &ZephyrBoard, bootloader: bool) -> Result<flashing::Files> {
        flashing::Files::new(
            flashing::testing::image(),
            bootloader.then(|| flashing::testing::update_for(named)),
            flashing::testing::named(named),
        )
    }

    fn flash(
        &self,
        plan: flashing::Plan,
        _report: &mut dyn FnMut(Option<flashing::Step>),
    ) -> Result<flashing::Reached> {
        let serial = plan.board().serial.clone();
        let flashing = plan.files().flashing();
        self.2.borrow_mut().flashed.push((
            serial.clone(),
            flashing.file.to_string(),
            flashing.bootloader.map(str::to_string),
        ));
        if let Some(e) = self.2.borrow_mut().fails_with.take() {
            anyhow::bail!("{e}");
        }
        let mut now = self.2.borrow().running(&serial);
        now.identity.firmware_version = [0, 15, 0];
        if flashing.bootloader.is_some() {
            now.identity.bootloader = crate::protocol::Bootloader::SpareDongle {
                version: [0, 11, 0],
                revision: std::num::NonZeroU8::new(1).unwrap(),
            };
        }
        if let Some(release) = flashing.release {
            now.board = release.board;
        }
        self.2
            .borrow_mut()
            .running
            .insert(serial.clone(), now.clone());
        self.1
            .borrow_mut()
            .retain(|(f, _)| f.serial.as_deref() != Some(serial.as_str()));
        let mut plugged = self.0.borrow_mut();
        plugged.retain(|(s, _)| *s != serial);
        plugged.push((serial, Some(status_of(Protocol::Nuphy))));
        if let Some(e) = self.2.borrow_mut().fails_after_writing.take() {
            anyhow::bail!("{e}");
        }
        Ok(Ok((status_of(Protocol::Nuphy), now)))
    }

    fn open(&self, serial: &str) -> Result<(Device<Fake>, Status, Running)> {
        let plugged = self.0.borrow();
        let (_, status) = plugged
            .iter()
            .find(|(s, _)| s == serial)
            .ok_or_else(dongle::none_found)?;
        let status = status
            .clone()
            .ok_or_else(|| anyhow::anyhow!("opening the dongle"))?;
        Ok((silent(), status, self.2.borrow().running(serial)))
    }
}

fn plugged_in(shown: Option<&str>, dongles: &[(&str, Protocol)]) -> (App<Fake>, Plugged) {
    let (app, plugged, _) = boards_in(shown, dongles, Vec::new());
    (app, plugged)
}

fn boards_in(
    shown: Option<&str>,
    dongles: &[(&str, Protocol)],
    others: Vec<(board::Found, Seen)>,
) -> (App<Fake>, Plugged, Others) {
    let plugged: Plugged = std::rc::Rc::new(std::cell::RefCell::new(
        dongles
            .iter()
            .map(|(s, p)| (s.to_string(), Some(status_of(*p))))
            .collect(),
    ));
    let others: Others = std::rc::Rc::new(std::cell::RefCell::new(others));
    let (app, plugged, others, _) = boards_flashing(shown, plugged, others);
    (app, plugged, others)
}

fn boards_flashing(
    shown: Option<&str>,
    plugged: Plugged,
    others: Others,
) -> (App<Fake>, Plugged, Others, Flashes) {
    let flashes = Flashes::default();
    let app = App::new(
        shown.map(str::to_string),
        Box::new(FakeDongles(
            plugged.clone(),
            others.clone(),
            flashes.clone(),
        )),
    );
    (app, plugged, others, flashes)
}

fn in_stock_bootloader(serial: &str) -> (board::Found, Seen) {
    (
        board::Found {
            serial: Some(serial.into()),
            kind: board::Kind::Bootloader(board::Shown::Stock, "/dev/ttyACM0".into()),
        },
        seen::testing::loader(board::Shown::Stock, false),
    )
}

fn dongle_shown(app: &mut App<Fake>) -> (String, String) {
    let title = screen(&drawn(app))[0].trim_end().to_string();
    (title, footer(app))
}

fn app_with(status: Status) -> App<Fake> {
    app_on(silent(), status)
}

fn app_on<T: Transport>(device: Device<T>, status: Status) -> App<T> {
    let mut session = Session::new(device, status, running());
    session.history.boot = boot();
    let mut app = App::new(Some("AA".into()), Box::new(NoDongles));
    app.connection = Connection::Connected(session);
    app
}

fn session<T: Transport>(app: &mut App<T>) -> &mut Session<T> {
    app.session_mut().expect("a connected app")
}

fn press<T: Transport>(app: &mut App<T>, c: char) {
    app.handle(KeyCode::Char(c));
}

fn history<T: Transport>(app: &mut App<T>) -> &mut History {
    &mut session(app).history
}

fn panel_in(protocol: Option<Protocol>, marked: Minute, height: u16) -> Vec<String> {
    let mut app = match protocol {
        Some(protocol) => {
            let mut app = app_with(status_of(protocol));
            let h = history(&mut app);
            h.slots[0].minutes = (0..10).map(|i| (i, quiet())).collect();
            h.slots[0].minutes[4].1 = marked;
            app
        }
        None => App::new(None, Box::new(NoDongles)),
    };
    let mut terminal = Terminal::new(TestBackend::new(60, height)).unwrap();
    terminal
        .draw(|f| {
            let history = app.session_mut().map(|s| &s.history);
            draw_history(
                f,
                f.area(),
                history,
                history.and_then(|h| h.slots.first()),
                false,
            );
        })
        .unwrap();
    screen(&terminal)
}

fn screen(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        })
        .collect()
}

fn drawn<T: Transport>(app: &mut App<T>) -> Terminal<TestBackend> {
    drawn_on(app, 80, 24)
}

fn drawn_on<T: Transport>(app: &mut App<T>, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    terminal
}

fn row_of(terminal: &Terminal<TestBackend>, text: &str) -> u16 {
    let rows = screen(terminal);
    let row = rows.iter().position(|r| r.contains(text));
    row.unwrap_or_else(|| panic!("{text} not in {rows:#?}")) as u16
}

fn channel_fg(terminal: &Terminal<TestBackend>, channel: u8, x: u16) -> Color {
    let rows = screen(terminal);
    let y = rows
        .iter()
        .position(|r| r.starts_with(&format!("│{channel:>3}  ")))
        .unwrap();
    terminal.backend().buffer()[(x, y as u16)].fg
}

fn texts(lines: &[Line]) -> Vec<String> {
    lines.iter().map(Line::to_string).collect()
}

fn boxed<T: Transport>(app: &mut App<T>) -> Vec<String> {
    let rows: Vec<Vec<char>> = screen(&drawn(app))
        .iter()
        .map(|r| r.chars().collect())
        .collect();
    let Some((top, left)) = rows
        .iter()
        .enumerate()
        .find_map(|(y, r)| r.iter().position(|&c| c == '┏').map(|x| (y, x)))
    else {
        return Vec::new();
    };
    let right = rows[top].iter().position(|&c| c == '┓').unwrap();
    rows[top..]
        .iter()
        .take_while(|r| r[left] != '┗')
        .map(|r| {
            r[left + 1..right]
                .iter()
                .collect::<String>()
                .trim_matches(['━', ' '])
                .to_string()
        })
        .collect()
}

fn footer<T: Transport>(app: &mut App<T>) -> String {
    let rows = screen(&drawn(app));
    rows[rows.len() - app.view(80).1.len()..]
        .iter()
        .map(|row| row.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

const UNIFYING_HINTS: [&str; 11] = [
    "n noise",
    "c channels",
    "a pair",
    "p protocol",
    "r reboot",
    "b bootloader",
    "x clear",
    "←/→ history",
    "↑/↓ events",
    "esc back",
    "q quit",
];

#[test]
fn hints_break_only_between_hints() {
    let lines = texts(&flow(UNIFYING_HINTS.map(Span::raw), "  ", 80));
    assert_eq!(
        lines,
        [
            "n noise  c channels  a pair  p protocol  r reboot  b bootloader  x clear",
            "←/→ history  ↑/↓ events  esc back  q quit",
        ]
    );
    assert!(lines.iter().all(|l| l.chars().count() <= 80));
}

#[test]
fn text_that_fits_stays_on_one_line() {
    let nuphy = [
        "n noise",
        "p protocol",
        "r reboot",
        "b bootloader",
        "x clear",
        "←/→ history",
        "↑/↓ events",
        "esc back",
        "q quit",
    ];
    assert_eq!(
        texts(&flow(nuphy.map(Span::raw), "  ", 100)),
        [nuphy.join("  ")]
    );
}

#[test]
fn a_message_breaks_between_words() {
    let message = pairing_how(Protocol::Unifying);
    let lines = texts(&flow(words(message), " ", 80));
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|l| l.chars().count() <= 80), "{lines:?}");
    assert_eq!(lines.join(" "), message);
}

#[test]
fn a_piece_wider_than_the_line_gets_a_line_of_its_own() {
    assert_eq!(
        texts(&flow(["a", "bbbbbb", "c"].map(Span::raw), " ", 4)),
        ["a", "bbbbbb", "c"]
    );
}

#[test]
fn the_unifying_footer_flows_onto_the_last_rows_of_an_80_column_screen() {
    let mut app = app_with(status_of(Protocol::Unifying));
    let rows = screen(&drawn(&mut app));
    assert_eq!(
        rows[22].trim_end(),
        "n noise  c channels  d devices  r reboot  b bootloader  x clear  i info"
    );
    assert_eq!(rows[23].trim_end(), "esc back  q quit");
    let text = rows.join("\n");
    for part in ["SpareDongle", "signal dBm", "events"] {
        assert!(text.contains(part), "{part} missing from {text}");
    }
}

#[test]
fn the_dongle_box_title_shows_the_protocol_in_its_color() {
    for (protocol, color) in [
        (Protocol::Nuphy, Color::Indexed(43)),
        (Protocol::Unifying, Color::Indexed(208)),
        (Protocol::Bluetooth, Color::Blue),
    ] {
        let mut app = app_with(status_of(protocol));
        let terminal = drawn(&mut app);
        let name = cell_at(&terminal, 0, protocol.name());
        assert_eq!(name.fg, color, "{protocol:?}");
        assert!(name.modifier.contains(Modifier::BOLD), "{protocol:?}");
        let product = cell_at(&terminal, 0, "SpareDongle");
        assert_eq!(product.fg, Color::Reset, "{protocol:?}");
    }
}

#[test]
fn the_dongle_box_rates_an_esb_protocols_security_in_red_whether_or_not_a_device_is_paired() {
    for (protocol, label) in [
        (Protocol::Nuphy, "no protection"),
        (Protocol::Unifying, "weak at any time"),
    ] {
        for s in [status_of(protocol), unpaired(protocol)] {
            let terminal = status_box(&s);
            let rows = screen(&terminal);
            assert_eq!(dongle_halves(&rows[2]).1, format!("security  {label}"));
            assert_eq!(cell_at(&terminal, 2, label).fg, Color::Red, "{protocol:?}");
            assert_eq!(
                rows.iter().filter(|r| r.contains("security")).count(),
                1,
                "{rows:#?}"
            );
        }
    }
}

#[test]
fn the_footer_highlights_each_key() {
    let mut app = app_with(status_of(Protocol::Unifying));
    let terminal = drawn(&mut app);
    for (row, key, label) in [(22, "n noise", "noise"), (23, "esc back", "back")] {
        assert_key(&terminal, row, key);
        assert!(
            !cell_at(&terminal, row, label)
                .modifier
                .contains(Modifier::BOLD),
            "{label}"
        );
    }
}

#[test]
fn an_error_reply_keeps_the_dongle_and_its_history() {
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(|req| vec![error_part(req[0], req[1], ErrorCode::Radio as u8)]),
            0,
        ),
        status_of(Protocol::Nuphy),
    );
    history(&mut app).slots[0].minutes = vec![(0, quiet())];
    let status = session(&mut app).device.status();
    app.refresh(status);
    assert_eq!(
        boxed(&mut app),
        [
            "Reply failed",
            "the dongle refused Status: the radio failed"
        ]
    );
    assert!(app.session_mut().is_some());
    assert_eq!(history(&mut app).slots[0].minutes.len(), 1);
}

#[test]
fn a_unifying_dongle_fetches_its_history() {
    let h = fetched(dongle_in(Protocol::Unifying, 1, 200 * 60_000, 130, 0));
    assert_eq!(h.status.protocol(), Protocol::Unifying);
    assert_eq!(h.slots[0].minutes.len(), 130);
}

#[test]
fn a_unifying_dongle_draws_the_full_layout_and_its_keys() {
    let mut app = app_with(status_of(Protocol::Unifying));
    let terminal = drawn_on(&mut app, 100, 24);
    let rows = screen(&terminal);
    let text = rows.join("\n");
    assert!(text.contains("events"), "{text}");
    assert!(
        !text.contains("history is kept only in NuPhy mode"),
        "{text}"
    );
    assert_eq!(
        rows[23].trim_end(),
        "n noise  c channels  d devices  r reboot  b bootloader  x clear  i info  esc back  q quit"
    );
}

#[test]
fn a_terminal_too_short_for_the_unifying_layout_still_draws() {
    let mut app = app_with(status_of(Protocol::Unifying));
    let terminal = drawn_on(&mut app, 80, 10);
    assert_eq!(screen(&terminal).len(), 10);
}

#[test]
fn the_nuphy_footer_is_one_line_of_hints() {
    let mut app = app_with(status_of(Protocol::Nuphy));
    assert_eq!(session(&mut app).protocol(), Protocol::Nuphy);
    let hints = [
        "n noise",
        "c channels",
        "d devices",
        "r reboot",
        "b bootloader",
        "x clear",
        "i info",
        "esc back",
        "q quit",
    ];
    let line = hints.join("  ");
    assert_eq!(texts(&app.view(line.chars().count()).1), [line]);
}

#[test]
fn the_bluetooth_footer_offers_only_what_the_dongle_answers() {
    let mut app = app_with(status_of(Protocol::Bluetooth));
    let hints = [
        "d devices",
        "r reboot",
        "b bootloader",
        "x clear",
        "i info",
        "esc back",
        "q quit",
    ];
    assert_eq!(texts(&app.view(200).1), [hints.join("  ")]);
    for c in ['n', 'm'] {
        press(&mut app, c);
        assert!(session(&mut app).overlay.is_none(), "{c}");
        assert!(matches!(session(&mut app).pane, Pane::History), "{c}");
    }
}

fn dongle_listing_devices(protocol: Protocol, on_request: impl Fn(&[u8]) + 'static) -> App<Fake> {
    let list = crate::protocol::testing::fixture("devices.hex");
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                on_request(req);
                let payload = if req[0] == Command::Devices as u8 {
                    list.clone()
                } else if req[0] == Command::Events as u8 {
                    let from = u32::from_le_bytes(req[2..6].try_into().unwrap());
                    let closed =
                        diagwire::Detail::PairingClosed.event(diagwire::NO_SLOT, diagwire::NO_KIND);
                    crate::protocol::testing::events_page(from, &[closed])
                } else {
                    Vec::new()
                };
                parts(req[0], req[1], &payload)
            }),
            0,
        ),
        status_of(protocol),
    );
    refreshed_with_pairing(&mut app, protocol, false);
    app
}

fn bluetooth_dongle_forgetting_into(
    sent: std::rc::Rc<std::cell::Cell<Option<[u8; 7]>>>,
) -> App<Fake> {
    dongle_listing_devices(Protocol::Bluetooth, move |req| {
        if req[0] == Command::Forget as u8 {
            sent.set(Some(req[6..13].try_into().unwrap()));
        }
    })
}

#[test]
fn the_devices_pane_lists_each_kind_and_forgets_the_device_at_the_pressed_number() {
    let sent = std::rc::Rc::new(std::cell::Cell::new(None));
    let mut app = bluetooth_dongle_forgetting_into(sent.clone());
    press(&mut app, 'k');
    assert!(matches!(session(&mut app).pane, Pane::History));
    press(&mut app, 'd');
    let terminal = drawn(&mut app);
    let text = screen(&terminal).join("\n");
    assert!(text.contains("1  keyboard  MX Keys"), "{text}");
    assert!(text.contains("2  mouse     MX Master 3S · Bolt"), "{text}");
    let mouse_row = screen(&terminal)
        .iter()
        .position(|r| r.contains("2  mouse"))
        .unwrap() as u16;
    assert_eq!(
        cell_at(&terminal, mouse_row, "secure, passkey").fg,
        Color::Green
    );
    assert_eq!(cell_at(&terminal, mouse_row, "Bolt").fg, BOLT_COLOR);
    assert_key(&terminal, mouse_row, "2  mouse");
    assert_eq!(cell_at(&terminal, mouse_row, "mouse").fg, Color::Reset);
    assert_eq!(cell_at(&terminal, mouse_row, "C8:F2").fg, Color::Magenta);
    press(&mut app, '2');
    assert_eq!(
        boxed(&mut app),
        [
            "Confirm",
            "Forget MX Master 3S (C8:F2:E0:11:3C:5A)? It has to be paired",
            "again to be used.",
            "",
            "y yes  any other key cancels"
        ]
    );
    let Some(Outcome::Answer(prompt)) = app.handle(KeyCode::Char('y')) else {
        panic!("y should answer the forget question");
    };
    session(&mut app).answer(prompt);
    assert_eq!(sent.get(), Some([1, 0x5a, 0x3c, 0x11, 0xe0, 0xf2, 0xc8]));
    assert_eq!(footer(&mut app), "forgotten");
}

#[test]
fn the_forget_question_shows_the_device_in_bold_and_its_address_in_color() {
    let mut app = bluetooth_dongle_forgetting_into(Default::default());
    press(&mut app, 'd');
    press(&mut app, '2');
    let terminal = drawn(&mut app);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("Forget MX Master 3S"))
        .unwrap() as u16;
    assert_eq!(
        cell_at(&terminal, row, "Forget").modifier,
        Modifier::empty()
    );
    assert_eq!(cell_at(&terminal, row, "Master").modifier, Modifier::BOLD);
    assert_eq!(cell_at(&terminal, row, "C8:F2").fg, Color::Magenta);
    assert_eq!(cell_at(&terminal, row, "(C8").fg, Color::Reset);
}

#[test]
fn an_esb_dongle_reads_its_devices_only_while_the_pane_is_open() {
    let reads = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = reads.clone();
    let mut app = dongle_listing_devices(Protocol::Nuphy, move |req| {
        if req[0] == Command::Devices as u8 {
            counted.set(counted.get() + 1);
        }
    });
    assert_eq!(reads.get(), 0);
    press(&mut app, 'd');
    assert_eq!(reads.get(), 1);
    let text = screen(&drawn(&mut app)).join("\n");
    assert!(
        text.contains("1  keyboard  MX Keys              ID 01d99aa6"),
        "{text}"
    );
    refreshed_with_pairing(&mut app, Protocol::Nuphy, false);
    assert_eq!(reads.get(), 2);
    press(&mut app, '1');
    assert!(boxed(&mut app)[1].starts_with("Forget MX Keys (ID 01d99aa6)?"));
    app.handle(KeyCode::Esc);
    app.handle(KeyCode::Esc);
    refreshed_with_pairing(&mut app, Protocol::Nuphy, false);
    assert_eq!(reads.get(), 2);
}

fn drawn_at<T: Transport>(app: &mut App<T>, width: u16, height: u16) -> Vec<String> {
    screen(&drawn_on(app, width, height))
}

fn footer_at<T: Transport>(app: &App<T>, width: u16) -> String {
    texts(&app.view(usize::from(width)).1).join("\n")
}

/// A Bluetooth dongle with the MX Keys stored and the MX Master 3S connected.
fn keyboard_and_mouse() -> App<Fake> {
    let mouse = mouse_status();
    let mut s = mouse.clone();
    s.device = SlotStatus {
        slot: 0,
        held: Some(SlotDevice {
            name: Some("MX Keys".into()),
            signal: None,
            last_packet_ms: None,
            packets: 10,
            gaps: None,
            link_losses: None,
            latency: None,
            pairing: None,
            battery: None,
            link: None,
            unifying: None,
        }),
    };
    let mut app = app_with(s);
    history(&mut app).slots.push(SlotHistory {
        device: mouse.device,
        minutes: Vec::new(),
    });
    app
}

const KEYBOARD_TITLE: &str = "┌ ⌨ keyboard · MX Keys ─";
const MOUSE_TITLE: &str = "┌ mouse · MX Master 3S ─";
/// Under the dongle box's dongle and pairing rows.
const DEVICE_TITLE_ROW: usize = 4;
const LINK_ROW: usize = DEVICE_TITLE_ROW + 1;
/// The divider under a Bluetooth device's rows.
const CHART_ROW: usize = DEVICE_TITLE_ROW + 4;

/// The narrowest view that draws its one slot's device box, the chart titles and the dongle
/// box uncut.
fn narrowest_whole(mut app: App<Fake>) -> u16 {
    let h = history(&mut app);
    let device = &h.slots[0].device;
    let dongle = texts(&dongle_columns(Some(&h.status), false, PANEL_MIN_WIDTH)[0]);
    let device_top = dongle.len() + 2;
    let boxes = [
        (
            dongle_title(Some((&h.status, &running())), None, None).to_string(),
            dongle,
        ),
        (
            device_title(&h.status, device, None).to_string(),
            texts(&slot_lines(Some(&h.status), Some(device))),
        ),
    ];
    let chart_row = device_top + usize::from(device_rows(Some(h.status.protocol()))) + 1;
    let chart_legend = signal_legend(false).to_string();
    (20..=200)
        .find(|&width| {
            let rows = drawn_at(&mut app, width, 25);
            boxes
                .iter()
                .zip([0, device_top])
                .all(|((title, lines), top)| {
                    rows[top].contains(title.as_str())
                        && lines
                            .iter()
                            .enumerate()
                            .all(|(i, line)| inside_box(&rows[top + 1 + i]) == line)
                })
                && rows[chart_row].contains(&chart_legend)
        })
        .unwrap()
}

#[test]
fn a_slot_panel_is_as_wide_as_the_view_needs_for_one_slot() {
    let mouse = app_with(mouse_status());
    let mut failed = status_of(Protocol::Nuphy);
    failed.radio_failed = true;
    let mut slow = status_of(Protocol::Nuphy);
    held(&mut slow.device).latency = Some(crate::protocol::Latency {
        average_us: 999_900,
        max_us: 999_900,
    });
    let needed = [
        app_with(failed),
        app_with(slow),
        app_with(status_of(Protocol::Nuphy)),
        app_with(status_of(Protocol::Unifying)),
        app_with(status_of(Protocol::Bluetooth)),
        mouse,
    ]
    .into_iter()
    .map(narrowest_whole)
    .max();
    assert_eq!(Some(PANEL_MIN_WIDTH), needed);
}

#[test]
fn the_keyboard_and_the_mouse_sit_side_by_side_when_the_width_fits_them() {
    let mut app = keyboard_and_mouse();
    let width = 2 * PANEL_MIN_WIDTH;
    let rows = drawn_at(&mut app, width, 30);
    assert!(
        rows[0].starts_with("┌ SpareDongle 0.12.0 · p Bluetooth · Pro Micro ─"),
        "{rows:#?}"
    );
    assert_eq!(rows.iter().filter(|r| r.contains("│dongle ")).count(), 1);
    let keyboard = rows[DEVICE_TITLE_ROW].find(KEYBOARD_TITLE);
    let mouse = rows[DEVICE_TITLE_ROW].find(MOUSE_TITLE);
    assert!(keyboard.zip(mouse).is_some_and(|(k, m)| k < m), "{rows:#?}");
    assert_eq!(
        rows[CHART_ROW].matches("│─ signal dBm").count(),
        2,
        "{rows:#?}"
    );
    assert_eq!(rows.iter().filter(|r| r.contains("┌ events")).count(), 1);
}

#[test]
fn each_slot_panel_shows_its_own_device_state_and_signal() {
    let mut app = keyboard_and_mouse();
    let rows = drawn_at(&mut app, 2 * PANEL_MIN_WIDTH, 30);
    let link = &rows[DEVICE_TITLE_ROW + 1];
    let (keyboard, mouse) = link.split_at(link.find("││").unwrap() + 3);
    assert_eq!(inside_box(keyboard), "link      ○ not connected");
    assert_eq!(
        inside_box(mouse),
        "link      ● connected   -60 dBm   7.5 ms · 1M"
    );
    let security = &rows[DEVICE_TITLE_ROW + 2];
    let (keyboard, mouse) = security.split_at(security.find("││").unwrap() + 3);
    assert_eq!(inside_box(keyboard), "");
    assert_eq!(inside_box(mouse), "security  secure, no passkey");
}

#[test]
fn the_pairing_is_colored_by_how_well_it_protects_the_link() {
    let colored = |secure, passkey| {
        let mut s = mouse_status();
        let p = Pairing {
            secure,
            passkey,
            bolt: false,
        };
        held(&mut s.device).pairing = Some(p);
        let words = crate::format::pairing(p);
        cell_at(&status_box(&s), DEVICE_TITLE_ROW as u16 + 2, &words).fg
    };
    assert_eq!(colored(Some(true), true), Color::Green);
    assert_eq!(colored(Some(true), false), Color::Yellow);
    assert_eq!(colored(Some(false), true), Color::Red);
    assert_eq!(colored(Some(false), false), Color::Red);
}

/// `keyboard_and_mouse` with the MX Master 3S used last, the Air75 V2 connected and used last in
/// slot 2 and the Mi Silent Mouse connected in slot 3.
fn two_of_each() -> App<Fake> {
    let mut app = keyboard_and_mouse();
    let h = history(&mut app);
    h.status.slots.truncate(2);
    h.status.slots[1].used_last = true;
    for (kind, used_last) in [(DeviceKind::Keyboard, true), (DeviceKind::Mouse, false)] {
        h.status.slots.push(Slot {
            kind,
            stored: true,
            connected: true,
            used_last,
        });
    }
    for (slot, name) in [(2, "Air75 V2"), (3, "Mi Silent Mouse")] {
        let mut device = h.slots[1].device.clone();
        device.slot = slot;
        held(&mut device).name = Some(name.into());
        h.slots.push(SlotHistory {
            device,
            minutes: Vec::new(),
        });
    }
    app
}

/// Titles matched by name alone, since with two of a kind they carry a position.
const AIR75_TITLE: &str = " · Air75 V2 ─";
const MI_TITLE: &str = " · Mi Silent Mouse ─";
const MX_KEYS_TITLE: &str = " · MX Keys ─";
const MX_MASTER_TITLE: &str = " · MX Master 3S ─";

fn titles(app: &mut App<Fake>, width: u16) -> String {
    drawn_at(app, width, 30)[DEVICE_TITLE_ROW].clone()
}

fn wide(app: &mut App<Fake>) -> String {
    titles(app, 4 * PANEL_MIN_WIDTH)
}

#[test]
fn the_panels_show_the_keyboard_and_the_mouse_used_last() {
    let mut app = two_of_each();
    let row = wide(&mut app);
    let keyboard = row.find(AIR75_TITLE);
    let mouse = row.find(MX_MASTER_TITLE);
    assert!(keyboard.zip(mouse).is_some_and(|(k, m)| k < m), "{row}");
    assert!(
        !row.contains(MX_KEYS_TITLE) && !row.contains(MI_TITLE),
        "{row}"
    );
}

fn with_unifying_slot_4(kind: DeviceKind, name: &str) -> App<Fake> {
    let mut s = six_unifying_keyboards();
    s.slots[4].kind = kind;
    let mut app = app_with(s);
    let h = history(&mut app);
    let mut device = h.slots[0].device.clone();
    device.slot = 4;
    held(&mut device).name = Some(name.into());
    h.slots.push(SlotHistory {
        device,
        minutes: Vec::new(),
    });
    app
}

fn titles_with_unifying_slot_4(kind: DeviceKind, name: &str) -> String {
    wide(&mut with_unifying_slot_4(kind, name))
}

#[test]
fn the_keyboard_panel_opens_on_the_unifying_keyboard_used_last_in_slot_4() {
    let row = titles_with_unifying_slot_4(DeviceKind::Keyboard, "K780");
    assert!(row.contains("keyboard 1 of 2 · K780 "), "{row}");
}

#[test]
fn a_unifying_mouse_gets_its_own_panel_beside_the_keyboard() {
    let row = titles_with_unifying_slot_4(DeviceKind::Mouse, "M720 Triathlon");
    let keyboard = row.find("⌨ keyboard · MX Keys ");
    let mouse = row.find("mouse · M720 Triathlon ");
    assert!(keyboard.zip(mouse).is_some_and(|(k, m)| k < m), "{row}");
}

#[test]
fn the_keyboard_panel_sits_left_whatever_its_slot() {
    let mut app = keyboard_and_mouse();
    let h = history(&mut app);
    h.status.slots.swap(0, 1);
    h.status.slots[1].connected = true;
    let [first, second] = &mut h.slots[..] else {
        panic!("two slots")
    };
    std::mem::swap(
        &mut held(&mut first.device).name,
        &mut held(&mut second.device).name,
    );
    let row = wide(&mut app);
    let keyboard = row.find(KEYBOARD_TITLE);
    let mouse = row.find(MOUSE_TITLE);
    assert!(keyboard.zip(mouse).is_some_and(|(k, m)| k < m), "{row}");
}

#[test]
fn k_and_m_step_their_own_panel_and_wrap_back_to_the_device_used_last() {
    let mut app = two_of_each();
    press(&mut app, 'k');
    let row = wide(&mut app);
    assert!(
        row.contains(MX_KEYS_TITLE) && row.contains(MX_MASTER_TITLE),
        "{row}"
    );
    press(&mut app, 'm');
    let row = wide(&mut app);
    assert!(
        row.contains(MX_KEYS_TITLE) && row.contains(MI_TITLE),
        "{row}"
    );
    press(&mut app, 'k');
    press(&mut app, 'm');
    let row = wide(&mut app);
    assert!(
        row.contains(AIR75_TITLE) && row.contains(MX_MASTER_TITLE),
        "{row}"
    );
}

#[test]
fn an_unstepped_panel_follows_the_device_used_last_and_a_stepped_one_stays() {
    let mut app = two_of_each();
    press(&mut app, 'm');
    let h = history(&mut app);
    h.status.slots[0].connected = true;
    h.status.slots[0].used_last = true;
    h.status.slots[2].used_last = false;
    h.status.slots[1].used_last = false;
    h.status.slots[3].used_last = true;
    let row = wide(&mut app);
    assert!(
        row.contains(MX_KEYS_TITLE) && row.contains(MI_TITLE),
        "{row}"
    );
    history(&mut app).status.slots[1].used_last = true;
    history(&mut app).status.slots[3].used_last = false;
    let row = wide(&mut app);
    assert!(row.contains(MI_TITLE), "{row}");
}

#[test]
fn a_view_too_narrow_for_both_shows_one_panel_and_k_and_m_pick_and_step_it() {
    let mut app = two_of_each();
    let width = 2 * PANEL_MIN_WIDTH - 1;
    let row = titles(&mut app, width);
    assert!(
        row.contains(AIR75_TITLE) && !row.contains(MX_MASTER_TITLE),
        "{row}"
    );
    press(&mut app, 'm');
    let row = titles(&mut app, width);
    assert!(
        row.contains(MX_MASTER_TITLE) && !row.contains(AIR75_TITLE),
        "{row}"
    );
    press(&mut app, 'm');
    assert!(titles(&mut app, width).contains(MI_TITLE));
    press(&mut app, 'k');
    assert!(titles(&mut app, width).contains(AIR75_TITLE));
}

#[test]
fn k_and_m_do_nothing_and_show_nowhere_with_no_other_device_to_show() {
    let width = 4 * PANEL_MIN_WIDTH;
    let mut app = keyboard_and_mouse();
    let rows = drawn_at(&mut app, width, 30);
    assert!(rows[DEVICE_TITLE_ROW].contains(KEYBOARD_TITLE), "{rows:#?}");
    assert!(rows[DEVICE_TITLE_ROW].contains(MOUSE_TITLE), "{rows:#?}");
    press(&mut app, 'k');
    press(&mut app, 'm');
    assert_eq!(drawn_at(&mut app, width, 30), rows);
}

#[test]
fn the_protocols_key_stands_before_it_in_the_dongle_box_title() {
    for protocol in Protocol::ALL {
        let terminal = drawn(&mut app_with(status_of(protocol)));
        let shown = format!("p {}", protocol.name());
        assert_key(&terminal, 0, &shown);
    }
}

#[test]
fn the_footer_leaves_the_panel_keys_to_the_titles() {
    for width in [80, 4 * PANEL_MIN_WIDTH] {
        let footer = footer_at(&two_of_each(), width);
        assert!(
            !footer.contains("keyboard") && !footer.contains("mouse"),
            "{footer}"
        );
    }
}

#[test]
fn a_lone_card_shows_the_hidden_kinds_device_and_key_at_the_end_of_its_title() {
    let mut app = keyboard_and_mouse();
    let terminal = drawn(&mut app);
    let row = &screen(&terminal)[DEVICE_TITLE_ROW];
    assert!(row.starts_with(KEYBOARD_TITLE), "{row}");
    assert!(row.ends_with("─ m mouse · MX Master 3S ● ┐"), "{row}");
    let at = DEVICE_TITLE_ROW as u16;
    assert_key(&terminal, at, "m mouse");
    assert_eq!(cell_at(&terminal, at, "●").fg, Color::Green);
    press(&mut app, 'm');
    let row = titles(&mut app, 80);
    assert!(row.starts_with(MOUSE_TITLE), "{row}");
    assert!(row.ends_with("─ k ⌨ keyboard · MX Keys ○ ┐"), "{row}");
}

#[test]
fn a_hidden_kinds_title_counts_its_devices() {
    let row = titles(&mut two_of_each(), 80);
    assert!(
        row.starts_with("┌ k ⌨ keyboard 1 of 2 · Air75 V2 ─"),
        "{row}"
    );
    assert!(
        row.ends_with("─ m mouse 1 of 2 · MX Master 3S ● ┐"),
        "{row}"
    );
}

#[test]
fn a_hidden_kinds_title_drops_its_name_and_then_cuts_the_cards_own_where_it_does_not_fit() {
    let mut app = keyboard_and_mouse();
    let row = titles(&mut app, PANEL_MIN_WIDTH);
    assert!(row.starts_with(KEYBOARD_TITLE), "{row}");
    assert!(row.ends_with("─ m mouse ● ┐"), "{row}");
    let name = "A keyboard with quite a long name";
    held(&mut history(&mut app).slots[0].device).name = Some(name.into());
    let row = titles(&mut app, PANEL_MIN_WIDTH);
    assert!(row.contains("· A keyboard with qu"), "{row}");
    assert!(row.ends_with(" m mouse ● ┐"), "{row}");
    assert_eq!(row.chars().count(), usize::from(PANEL_MIN_WIDTH));
}

#[test]
fn no_card_shows_another_kinds_title_while_every_kind_has_its_card() {
    let row = titles(&mut keyboard_and_mouse(), 2 * PANEL_MIN_WIDTH);
    assert!(!row.contains("m mouse"), "{row}");
    let row = titles(&mut app_with(status_of(Protocol::Unifying)), 80);
    assert!(!row.contains("mouse"), "{row}");
}

#[test]
fn a_panel_title_counts_its_place_among_devices_of_its_kind_after_the_key_that_steps_it() {
    let mut app = two_of_each();
    let row = wide(&mut app);
    assert!(row.contains("┌ k ⌨ keyboard 1 of 2 · Air75 V2 ─"), "{row}");
    assert!(row.contains("┌ m mouse 1 of 2 · MX Master 3S ─"), "{row}");
    press(&mut app, 'k');
    let row = wide(&mut app);
    assert!(row.contains("┌ k ⌨ keyboard 2 of 2 · MX Keys ─"), "{row}");
    let row = wide(&mut keyboard_and_mouse());
    assert!(
        row.contains(KEYBOARD_TITLE) && row.contains(MOUSE_TITLE),
        "{row}"
    );
}

/// A Bluetooth dongle answering for whichever slot is asked, with `stored` its slot table and
/// each slot's minutes holding `7 + 2 * slot` packets.
fn bluetooth_dongle(stored: [bool; 2]) -> Device<Fake> {
    Device::numbered_from(
        Fake::new(move |req| {
            let payload = match req[0] {
                1 => crate::protocol::testing::edited("status-slot1.hex", |s| {
                    s.slot = req[6];
                    for (slot, stored) in s.slots.iter_mut().zip(stored) {
                        slot.stored = stored;
                        slot.ready = false;
                    }
                }),
                2 => {
                    let from = u32::from_le_bytes(req[2..6].try_into().unwrap()).max(60);
                    let n = 1500u32.saturating_sub(from).min(40) as u8;
                    crate::protocol::testing::minutes_page(from, n.into(), (7 + 2 * req[6]).into())
                }
                13 => vec![0],
                _ => vec![0, 0, 0, 0, 0],
            };
            parts(req[0], req[1], &payload)
        }),
        0,
    )
}

fn slots_fetched(stored: [bool; 2]) -> Vec<(u8, Option<u16>)> {
    fetched(bluetooth_dongle(stored))
        .slots
        .iter()
        .map(|h| {
            let packets = h.minutes.first().map(|(_, m)| m.device.packets);
            (h.device.slot, packets)
        })
        .collect()
}

#[test]
fn a_refresh_fetches_each_shown_slots_status_and_minutes() {
    assert_eq!(slots_fetched([true, true]), [(0, Some(7)), (1, Some(9))]);
    assert_eq!(slots_fetched([false, true]), [(1, Some(9))]);
    assert_eq!(slots_fetched([true, false]), [(0, Some(7))]);
}

#[test]
fn the_events_list_names_a_stored_bluetooth_keyboard() {
    let mut app = bluetooth_dongle_forgetting_into(Default::default());
    refreshed_with_events(&mut app, Protocol::Bluetooth, 1);
    let connected = Event {
        time_ms: 0,
        detail: Ok(Detail::BtConnected {
            addr: [0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb],
        }),
        slot: Some(0),
        kind: Some(DeviceKind::Keyboard),
        noise: None,
    };
    history(&mut app).events = vec![(0, connected)];
    let text = screen(&drawn(&mut app)).join("\n");
    assert!(text.contains("keyboard MX Keys connected"), "{text}");
}

#[test]
fn the_devices_the_events_name_are_fetched_only_with_new_events() {
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = asked.clone();
    let mut app = dongle_listing_devices(Protocol::Bluetooth, move |req| {
        if req[0] == Command::Devices as u8 {
            counter.set(counter.get() + 1);
        }
    });
    refreshed_with_events(&mut app, Protocol::Bluetooth, 1);
    let fetched = asked.get();
    refreshed_with_events(&mut app, Protocol::Bluetooth, 1);
    assert_eq!(asked.get(), fetched);
    refreshed_with_events(&mut app, Protocol::Bluetooth, 2);
    assert_eq!(asked.get(), fetched + 1);
    press(&mut app, 'd');
    assert_eq!(asked.get(), fetched + 2);
    refreshed_with_events(&mut app, Protocol::Bluetooth, 2);
    assert_eq!(asked.get(), fetched + 3);
    session(&mut app).handle(KeyCode::Esc, Drawn::default());
    refreshed_with_events(&mut app, Protocol::Bluetooth, 2);
    assert_eq!(asked.get(), fetched + 3);
}

#[test]
fn the_events_list_leaves_events_before_a_places_pairing_unnamed() {
    let mut app = dongle_listing_devices(Protocol::Unifying, |_| {});
    refreshed_with_events(&mut app, Protocol::Unifying, 1);
    let slot = history(&mut app).devices[0].slot;
    assert!(slot.is_some());
    let about = |detail, kind| Event {
        time_ms: 0,
        detail: Ok(detail),
        slot,
        kind: Some(kind),
        noise: None,
    };
    let reconnect = Detail::Reconnect { release_all: false };
    let paired = Detail::UnifyingPaired {
        wpid: [0, 0],
        kind: 1,
        store_err: 0,
    };
    history(&mut app).events = vec![
        (0, about(reconnect, DeviceKind::Mouse)),
        (1, about(paired, DeviceKind::Keyboard)),
        (2, about(reconnect, DeviceKind::Keyboard)),
    ];
    let text = drawn_at(&mut app, 80, 30).join("\n");
    assert!(text.contains("mouse reconnected"), "{text}");
    assert!(text.contains("keyboard MX Keys reconnected"), "{text}");
}

#[test]
fn the_events_list_names_a_stored_unifying_keyboard() {
    let mut app = dongle_listing_devices(Protocol::Unifying, |_| {});
    refreshed_with_events(&mut app, Protocol::Unifying, 1);
    let forgotten = Event {
        time_ms: 0,
        detail: Ok(Detail::KeyboardForgotten {
            addr: [0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb],
            cause: 0,
        }),
        slot: Some(0),
        kind: Some(DeviceKind::Keyboard),
        noise: None,
    };
    history(&mut app).events = vec![(0, forgotten)];
    let text = drawn_at(&mut app, 80, 30).join("\n");
    assert!(
        text.contains("keyboard forgotten, MX Keys, address eb"),
        "{text}"
    );
}

#[test]
fn the_protocol_key_asks_which_of_the_other_two() {
    let mut app = app_with(status_of(Protocol::Unifying));
    let s = session(&mut app);
    s.handle(KeyCode::Char('p'), Drawn::default());
    assert_eq!(
        boxed(&mut app),
        [
            "Switch protocol",
            "Switch to which protocol?",
            "",
            "n NuPhy  b Bluetooth  any other key cancels"
        ]
    );
    assert!(
        footer(&mut app).starts_with("n noise"),
        "{}",
        footer(&mut app)
    );
    let s = session(&mut app);
    assert!(s.handle(KeyCode::Char('b'), Drawn::default()).is_none());
    assert!(matches!(
        s.overlay,
        Some(Overlay::Confirming(Prompt::Switch(Protocol::Bluetooth)))
    ));
    let outcome = s.handle(KeyCode::Char('y'), Drawn::default());
    assert!(matches!(
        outcome,
        Some(Outcome::Answer(Prompt::Switch(Protocol::Bluetooth)))
    ));
}

#[test]
fn a_box_highlights_its_keys() {
    let mut app = app_with(status_of(Protocol::Unifying));
    press(&mut app, 'p');
    let terminal = drawn(&mut app);
    let row = row_of(&terminal, "n NuPhy");
    assert_key(&terminal, row, "n NuPhy");
    let label = cell_at(&terminal, row, "NuPhy");
    assert!(!label.modifier.contains(Modifier::BOLD));
    assert!(
        cell_at(&terminal, row, "any other key")
            .modifier
            .contains(Modifier::DIM)
    );
}

#[test]
fn any_other_key_cancels_the_protocol_choice() {
    let mut app = app_with(status_of(Protocol::Nuphy));
    let s = session(&mut app);
    s.handle(KeyCode::Char('p'), Drawn::default());
    assert!(s.handle(KeyCode::Char('n'), Drawn::default()).is_none());
    assert!(s.overlay.is_none());
}

#[test]
fn a_unifying_dongle_offers_noise() {
    let mut app = app_with(status_of(Protocol::Unifying));
    assert!(matches!(session(&mut app).key('n'), Some(Key::Noise)));
}

#[test]
fn the_noise_key_measures_without_asking() {
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(|req| parts(req[0], req[1], &fixture("noise.hex"))),
            0,
        ),
        status_of(Protocol::Unifying),
    );
    press(&mut app, 'n');
    assert!(session(&mut app).overlay.is_none());
    assert!(matches!(session(&mut app).pane, Pane::Noise(_)));
}

#[test]
fn switching_asks_the_dongle_for_the_other_protocol() {
    let sent = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = sent.clone();
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                seen.set(Some((
                    req[0],
                    u32::from_le_bytes(req[2..6].try_into().unwrap()),
                )));
                parts(req[0], req[1], &[2, 1])
            }),
            0,
        ),
        status_of(Protocol::Nuphy),
    );
    app.answer_prompt(Prompt::Switch(Protocol::Unifying));
    assert_eq!(sent.get(), Some((Command::Protocol as u8, 2)));
}

#[test]
fn the_pair_key_opens_pairing_without_asking() {
    let sent = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = sent.clone();
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                seen.set(Some(req[0]));
                parts(req[0], req[1], &[])
            }),
            0,
        ),
        status_of(Protocol::Unifying),
    );
    assert!(matches!(
        app.handle(KeyCode::Char('a')),
        Some(Outcome::Poll)
    ));
    assert_eq!(sent.get(), Some(Command::Pair as u8));
    assert!(session(&mut app).overlay.is_none());
    assert!(boxed(&mut app).is_empty());
    refreshed_with_pairing(&mut app, Protocol::Unifying, true);
    assert_eq!(
        boxed(&mut app),
        [
            "Pairing open",
            "Switch the device off and on, after holding its Easy-Switch",
            "key until it blinks fast if it has one",
            "",
            "Closes in 42 s",
            "",
            "esc hides"
        ]
    );
}

fn app_moving_from(status: Status) -> (App<Fake>, std::rc::Rc<std::cell::Cell<Option<u32>>>) {
    let sent = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = sent.clone();
    let from = status.channel;
    let app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                assert_eq!(req[0], Command::Move as u8);
                seen.set(Some(u32::from_le_bytes(req[2..6].try_into().unwrap())));
                parts(req[0], req[1], &[from])
            }),
            0,
        ),
        status,
    );
    (app, sent)
}

#[test]
fn the_bracket_keys_move_to_the_neighbouring_channel() {
    let (mut app, sent) = app_moving_from(status_of(Protocol::Unifying));
    press(&mut app, ']');
    assert_eq!(sent.get(), Some(65));
    assert_eq!(
        footer(&mut app),
        "moved from channel 62 to channel 65; the device follows on its next send"
    );
    assert_eq!(history(&mut app).status.channel, 65);
    let mut status = status_of(Protocol::Nuphy);
    status.channel = 16;
    let (mut app, sent) = app_moving_from(status);
    press(&mut app, '[');
    assert_eq!(sent.get(), Some(78));
}

#[test]
fn a_refused_move_shows_why() {
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(|req| vec![error_part(req[0], req[1], ErrorCode::NotMovable as u8)]),
            0,
        ),
        status_of(Protocol::Unifying),
    );
    press(&mut app, ']');
    let shown = boxed(&mut app);
    assert_eq!(shown[0], "Failed");
    assert!(
        shown[1..3]
            .join(" ")
            .starts_with("the dongle refused Move: it moves the link only with a device paired"),
        "{shown:?}"
    );
}

#[test]
fn the_dongle_box_title_holds_the_firmware_version() {
    assert_eq!(
        dongle_title(Some((&status_of(Protocol::Nuphy), &running())), None, None).to_string(),
        format!("SpareDongle 0.12.0 · p {}", Protocol::Nuphy.name())
    );
}

#[test]
fn i_shows_the_board_the_firmware_and_the_reset_cause_until_any_key() {
    let mut app = app_with(status_of(Protocol::Bluetooth));
    press(&mut app, 'i');
    let terminal = drawn(&mut app);
    let rows = screen(&terminal);
    let (top, left) = rows
        .iter()
        .enumerate()
        .find_map(|(y, r)| r.find("┃ board").map(|x| (y, r[..x].chars().count() + 2)))
        .unwrap();
    let shown: Vec<String> = rows[top..top + 8]
        .iter()
        .map(|r| {
            let row: String = r.chars().skip(left).take_while(|&c| c != '┃').collect();
            row.trim_end().to_string()
        })
        .collect();
    assert_eq!(
        shown,
        [
            "board         promicro_nrf52840",
            "  bootloader  Adafruit 0.6.0",
            "  SoftDevice  S140 6.1.1",
            "firmware      0.12.0",
            "  commit      56ea0a1f0cc19742 (dirty)",
            "  build ID    3b0bdcb98d22e021",
            "reset by      pin",
            concat!("tool          ", env!("CARGO_PKG_VERSION")),
        ]
    );
    for (row, label, value) in [
        (0, "board", "promicro_nrf52840"),
        (1, "bootloader", "Adafruit 0.6.0"),
        (5, "build ID", "3b0bdcb98d22e021"),
        (6, "reset by", "pin"),
    ] {
        let row = (top + row) as u16;
        assert!(
            cell_at(&terminal, row, label)
                .modifier
                .contains(Modifier::DIM)
        );
        assert!(
            !cell_at(&terminal, row, value)
                .modifier
                .contains(Modifier::DIM)
        );
    }
    assert_eq!(boxed(&mut app).last().unwrap(), "any key closes");
    press(&mut app, 'x');
    assert!(boxed(&mut app).is_empty());
}

fn pairing_row(s: &Status) -> String {
    dongle_halves(&screen(&status_box(s))[2]).0
}

#[test]
fn the_dongle_box_shows_the_pairing_window_open_or_closed_in_every_protocol() {
    for protocol in Protocol::ALL {
        let mut s = opened(status_of(protocol));
        assert_eq!(pairing_row(&s), "pairing   ◉ open, 30 s left");
        s.pairing_window = PairingWindow::Closed;
        assert_eq!(pairing_row(&s), "pairing   closed (a open pairing)");
    }
}

#[test]
fn the_pairing_row_shows_the_picked_device() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = PairingWindow::Picked {
        name: Some("MX Keys".into()),
        closes_in: Duration::from_secs(12),
    };
    assert_eq!(pairing_row(&s), "pairing   ◉ MX Keys, 12 s left");
}

#[test]
fn a_keyboard_pairing_shows_in_the_pairing_row_and_a_box() {
    let mut s = status_of(Protocol::Nuphy);
    s.pairing_window = PairingWindow::Pairing;
    assert_eq!(pairing_row(&s), "pairing   ◉ device pairing");
    let mut app = app_with(s);
    assert_eq!(boxed(&mut app)[..2], ["Pairing", "A device is pairing"]);
    app.handle(KeyCode::Esc);
    assert_eq!(
        dongle_halves(&drawn_at(&mut app, 80, 24)[2]).0,
        "pairing   ◉ device pairing (a show)"
    );
}

#[test]
fn the_pair_key_brings_a_hidden_pairing_box_back_and_leaves_the_window_as_it_is() {
    let sent = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = sent.clone();
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                seen.set(Some(req[0]));
                parts(req[0], req[1], &[])
            }),
            0,
        ),
        opened(status_of(Protocol::Bluetooth)),
    );
    app.handle(KeyCode::Esc);
    assert!(boxed(&mut app).is_empty());
    press(&mut app, 'a');
    assert_eq!(boxed(&mut app)[0], "Pairing open");
    assert_eq!(sent.get(), None);
}

#[test]
fn the_status_shows_a_keyboard_waiting_for_the_passkey() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = awaited(42, None);
    assert_eq!(
        pairing_row(&s),
        "pairing   ◉ keyboard waits for the passkey"
    );
    s.pairing_window = awaited(42, Some("MX Keys"));
    assert_eq!(pairing_row(&s), "pairing   ◉ MX Keys waits for the passkey");
}

#[test]
fn the_pairing_box_asks_for_the_passkey_with_its_digits_highlighted() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = awaited(42, None);
    let mut app = app_with(s);
    assert_eq!(
        boxed(&mut app),
        [
            "Passkey",
            "Type 000042 on the keyboard and press enter",
            "",
            "esc hides"
        ]
    );
    let terminal = drawn(&mut app);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("Type 000042"))
        .unwrap() as u16;
    assert!(
        cell_at(&terminal, row, "000042")
            .modifier
            .contains(Modifier::BOLD)
    );
    assert!(
        !cell_at(&terminal, row, "Type")
            .modifier
            .contains(Modifier::BOLD)
    );
}

#[test]
fn the_pairing_box_wraps_every_click_of_a_clicked_passkey() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = clicked(623, Some("MX Master"));
    let mut app = app_with(s);
    let text = boxed(&mut app).join(" ");
    assert!(
        text.contains(
            "Click right, left, left, right, right, left, right, right, right, right on the \
             MX Master, then both buttons together"
        ),
        "{text}"
    );
    let terminal = drawn(&mut app);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("Click right,"))
        .unwrap() as u16;
    assert!(
        cell_at(&terminal, row, "right,")
            .modifier
            .contains(Modifier::BOLD)
    );
}

#[test]
fn the_pairing_box_dims_the_clicks_made_and_marks_the_next() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = clicked_entered(623, Some("MX Master"), 3);
    let mut app = app_with(s);
    let terminal = drawn(&mut app);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("Click right,"))
        .unwrap() as u16;
    let modifier = |text| cell_at(&terminal, row, text).modifier;
    assert!(modifier("right, left, left,").contains(Modifier::DIM));
    assert!(modifier("right, right, left,").contains(Modifier::REVERSED));
    assert!(!modifier("right, left, right,").contains(Modifier::DIM));
}

#[test]
fn the_pairing_box_marks_both_buttons_once_every_click_is_made() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = clicked_entered(623, Some("MX Master"), 10);
    let mut app = app_with(s);
    let terminal = drawn(&mut app);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("both"))
        .unwrap() as u16;
    let modifier = |text| cell_at(&terminal, row, text).modifier;
    assert!(modifier("both").contains(Modifier::REVERSED));
    assert!(modifier(" buttons").contains(Modifier::REVERSED));
    assert!(modifier("together").contains(Modifier::REVERSED));
    assert!(!modifier("then").contains(Modifier::REVERSED));
}

#[test]
fn the_status_is_polled_faster_while_a_passkey_is_entered() {
    let mut s = status_of(Protocol::Bluetooth);
    let mut app = app_with(s.clone());
    assert_eq!(app.poll_every(), POLL_EVERY);
    s.pairing_window = clicked(623, None);
    app = app_with(s);
    assert_eq!(app.poll_every(), crate::cli::PAIRING_POLL);
}

#[test]
fn the_pair_key_in_nuphy_mode_says_to_hold_fn_4() {
    let mut app = app_with(status_of(Protocol::Nuphy));
    press(&mut app, 'a');
    refreshed_with_pairing(&mut app, Protocol::Nuphy, true);
    assert_eq!(
        boxed(&mut app),
        [
            "Pairing open",
            "Hold Fn+4 on the keyboard for 3 s",
            "",
            "Closes in 42 s",
            "",
            "esc hides"
        ]
    );
}

#[test]
fn the_pairing_box_shows_while_the_status_reads_pairing_open_and_goes_after() {
    for protocol in Protocol::ALL {
        let mut app = app_with(status_of(protocol));
        assert!(boxed(&mut app).is_empty(), "{protocol:?}");
        refreshed_with_pairing(&mut app, protocol, true);
        assert_eq!(boxed(&mut app)[0], "Pairing open", "{protocol:?}");
        refreshed_with_pairing(&mut app, protocol, false);
        assert!(boxed(&mut app).is_empty(), "{protocol:?}");
    }
}

#[test]
fn esc_hides_the_pairing_box_until_the_next_window() {
    let mut app = app_with(opened(status_of(Protocol::Nuphy)));
    session(&mut app).pane = Pane::Devices(Vec::new());
    let covered = &screen(&drawn(&mut app))[2];
    assert!(covered.starts_with("│pairing   ◉ open"), "{covered}");
    app.handle(KeyCode::Esc);
    assert!(boxed(&mut app).is_empty());
    let terminal = drawn(&mut app);
    assert_eq!(
        dongle_halves(&screen(&terminal)[2]).0,
        "pairing   ◉ open, 30 s left (a show)"
    );
    assert_key(&terminal, 2, "a show");
    assert!(matches!(session(&mut app).pane, Pane::Devices(_)));
    refreshed_with_pairing(&mut app, Protocol::Nuphy, true);
    assert!(boxed(&mut app).is_empty());
    refreshed_with_pairing(&mut app, Protocol::Nuphy, false);
    refreshed_with_pairing(&mut app, Protocol::Nuphy, true);
    assert_eq!(boxed(&mut app)[0], "Pairing open");
}

#[test]
fn keys_act_as_usual_under_the_pairing_box_and_a_question_covers_it() {
    let mut app = app_with(opened(status_of(Protocol::Nuphy)));
    press(&mut app, 'x');
    assert_eq!(boxed(&mut app)[0], "Confirm");
    press(&mut app, 'z');
    assert_eq!(boxed(&mut app)[0], "Pairing open");
}

fn refreshed_with_pairing(app: &mut App<Fake>, protocol: Protocol, open: bool) {
    let mut s = status_of(protocol);
    s.pairing_window = if open && protocol == Protocol::Bluetooth {
        PairingWindow::Picking {
            closes_in: Duration::from_secs(42),
            sole: None,
        }
    } else if open {
        PairingWindow::Open {
            closes_in: Duration::from_secs(42),
        }
    } else {
        PairingWindow::Closed
    };
    s.minute_next = s.minute_oldest;
    s.events_total = s.events_oldest;
    app.refresh(Ok(s));
}

type Sent = std::rc::Rc<std::cell::RefCell<Vec<(u8, Vec<u8>)>>>;

fn app_hearing(heard: Vec<u8>) -> (App<Fake>, Sent) {
    let sent = Sent::default();
    let seen = sent.clone();
    let app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                seen.borrow_mut().push((req[0], req[6..13].to_vec()));
                let payload = if req[0] == Command::Heard as u8 {
                    heard.clone()
                } else {
                    vec![0]
                };
                parts(req[0], req[1], &payload)
            }),
            0,
        ),
        status_of(Protocol::Bluetooth),
    );
    (app, sent)
}

#[test]
fn the_bluetooth_pairing_box_lists_the_devices_heard_and_a_number_picks_one() {
    let (mut app, sent) = app_hearing(crate::protocol::testing::fixture("heard.hex"));
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = PairingWindow::Picking {
        closes_in: Duration::from_secs(42),
        sole: None,
    };
    s.minute_next = s.minute_oldest;
    s.events_total = s.events_oldest;
    app.refresh(Ok(s));
    assert_eq!(
        boxed(&mut app),
        [
            "Pairing open",
            "Put the keyboard or mouse in Bluetooth pairing mode, then",
            "pick it, or wait if it is the only one listed",
            "",
            "1  mouse     MX Master 3S · Bolt  -60 dBm",
            "2  keyboard  MX Keys              -80 dBm",
            "",
            "Closes in 42 s",
            "",
            "1-2 pick  esc hides"
        ]
    );
    let terminal = drawn(&mut app);
    for key in ["1  mouse", "2  keyboard", "1-2 pick", "esc hides"] {
        assert_key(&terminal, row_of(&terminal, key), key);
    }
    press(&mut app, '1');
    let mouse = [1, 0x5a, 0x3c, 0x11, 0xe0, 0xf2, 0xc8].to_vec();
    assert!(
        sent.borrow().contains(&(Command::PairWith as u8, mouse)),
        "{:?}",
        sent.borrow()
    );
    assert!(
        !footer(&mut app).contains("MX Master"),
        "{}",
        footer(&mut app)
    );
}

#[test]
fn the_bluetooth_pairing_box_counts_down_to_pairing_the_only_device() {
    let (mut app, sent) = app_hearing(crate::protocol::testing::one_heard());
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = PairingWindow::Picking {
        closes_in: Duration::from_secs(42),
        sole: Some(crate::protocol::SoleCountdown {
            name: Some("MX Master 3S".into()),
            left: Duration::from_secs(5),
        }),
    };
    s.minute_next = s.minute_oldest;
    s.events_total = s.events_oldest;
    app.refresh(Ok(s));
    assert_eq!(
        boxed(&mut app),
        [
            "Pairing open",
            "Put the keyboard or mouse in Bluetooth pairing mode, then",
            "pick it, or wait if it is the only one listed",
            "",
            "1  mouse  MX Master 3S · Bolt  -60 dBm",
            "",
            "MX Master 3S pairs in 5 s unless another device is heard",
            "",
            "Closes in 42 s",
            "",
            "1 pick  esc hides"
        ]
    );
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|(c, _)| *c == Command::PairWith as u8)
    );
}

#[test]
fn the_bluetooth_pairing_box_names_the_picked_device() {
    let mut s = status_of(Protocol::Bluetooth);
    s.pairing_window = PairingWindow::Picked {
        name: Some("MX Master 3S".into()),
        closes_in: Duration::from_secs(42),
    };
    let mut app = app_with(s);
    assert_eq!(
        boxed(&mut app),
        [
            "Pairing open",
            "Pairing MX Master 3S",
            "",
            "Closes in 42 s",
            "",
            "esc hides"
        ]
    );
}

#[test]
fn a_tick_while_pairing_is_open_reads_only_the_status_for_its_window() {
    let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = sent.clone();
    let closing = crate::protocol::testing::status_with_window(
        Protocol::Nuphy,
        PairingWindow::Open {
            closes_in: Duration::from_secs(29),
        },
        0,
    );
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                seen.borrow_mut().push(req[0]);
                let payload = if req[0] == Command::Status as u8 {
                    closing.clone()
                } else {
                    vec![0, 0, 0, 0, 0]
                };
                parts(req[0], req[1], &payload)
            }),
            0,
        ),
        opened(status_of(Protocol::Nuphy)),
    );
    app.tick_window();
    assert_eq!(*sent.borrow(), [Command::Status as u8]);
    let row = pairing_row(app.connection.status().unwrap());
    assert_eq!(row, "pairing   ◉ open, 29 s left");
}

#[test]
fn the_status_is_polled_faster_while_pairing_is_open() {
    let mut s = status_of(Protocol::Bluetooth);
    let closes_in = Duration::from_secs(42);
    s.pairing_window = PairingWindow::Open { closes_in };
    assert_eq!(app_with(s.clone()).poll_every(), crate::cli::PAIRING_POLL);
    s.pairing_window = PairingWindow::Picking {
        closes_in,
        sole: None,
    };
    assert_eq!(app_with(s.clone()).poll_every(), crate::cli::PAIRING_POLL);
    s.pairing_window = PairingWindow::Picked {
        name: None,
        closes_in,
    };
    assert_eq!(app_with(s.clone()).poll_every(), crate::cli::PAIRING_POLL);
    s.pairing_window = PairingWindow::Closed;
    assert_eq!(app_with(s).poll_every(), POLL_EVERY);
}

fn refreshed_with_events(app: &mut App<Fake>, protocol: Protocol, new: u32) {
    let mut s = status_of(protocol);
    s.minute_next = s.minute_oldest;
    s.events_total += new;
    app.refresh(Ok(s));
}

fn app_showing(message: &str) -> App<Fake> {
    let mut app = app_with(status_of(Protocol::Nuphy));
    session(&mut app).message = message.into();
    app
}

#[test]
fn another_message_stays_when_the_status_no_longer_reads_pairing() {
    let mut app = app_showing("done");
    refreshed_with_pairing(&mut app, Protocol::Unifying, false);
    assert_eq!(session(&mut app).message, "done");
}

struct Unplugged;

fn unplugged(doing: &'static str) -> Lost {
    Lost {
        doing,
        cause: "hidapi error: device disconnected".into(),
    }
}

impl Transport for Unplugged {
    fn write(&mut self, _: &[u8; REPORT_LEN]) -> Result<(), Lost> {
        Err(unplugged("writing to the dongle"))
    }

    fn read(&mut self, _: &mut [u8; REPORT_LEN], _: Duration) -> Result<bool, Lost> {
        Ok(false)
    }

    fn reopen(&mut self) -> Result<(), Lost> {
        Err(unplugged("reopening the dongle"))
    }
}

#[test]
fn a_lost_dongle_disconnects() {
    let mut app = app_on(
        Device::numbered_from(Unplugged, 0),
        status_of(Protocol::Nuphy),
    );
    let status = session(&mut app).device.status();
    app.refresh(status);
    assert_eq!(
        boxed(&mut app),
        [
            "Disconnected",
            "writing to the dongle: hidapi error: device disconnected"
        ]
    );
    assert_eq!(footer(&mut app), "esc back  q quit");
    assert!(app.session_mut().is_none());
}

fn confirming() -> (App<Fake>, Plugged, Others) {
    let (mut app, plugged, others) = boards_in(None, &[("AA", Protocol::Nuphy)], Vec::new());
    comes_up(&plugged, Protocol::Nuphy, 60_000);
    app.poll();
    session(&mut app).device = Device::numbered_from(
        Fake::new(|req| parts(req[0], req[1], &[Protocol::Nuphy as u8, 1])),
        0,
    );
    (app, plugged, others)
}

fn comes_up(plugged: &Plugged, protocol: Protocol, up_ms: u64) {
    let mut status = status_of(protocol);
    status.uptime_ms = up_ms;
    *plugged.borrow_mut() = vec![("AA".into(), Some(status))];
}

fn outwait(app: &mut App<Fake>) {
    let waiting = app.waiting_mut().expect("a wait for a restart");
    waiting.asked = waiting.asked.checked_sub(RESTART_WAIT).unwrap();
}

#[test]
fn a_switch_waits_for_the_dongle_without_an_error() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Switch(Protocol::Unifying));
    let waiting = [
        "Switching to Unifying",
        "The dongle restarts and comes back in a few seconds.",
    ];
    assert_eq!(boxed(&mut app), waiting);
    plugged.borrow_mut().clear();
    app.poll();
    assert_eq!(boxed(&mut app), waiting);
    assert_eq!(footer(&mut app), "esc back  q quit");
    comes_up(&plugged, Protocol::Unifying, 0);
    app.poll();
    assert!(boxed(&mut app).is_empty());
    assert_eq!(session(&mut app).protocol(), Protocol::Unifying);
}

#[test]
fn a_reboot_waits_past_the_run_it_ends() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    app.poll();
    assert_eq!(boxed(&mut app)[0], "Restarting the dongle");
    comes_up(&plugged, Protocol::Nuphy, 0);
    app.poll();
    assert!(boxed(&mut app).is_empty());
    assert!(app.session_mut().is_some());
}

#[test]
fn a_dongle_that_fails_to_open_while_it_restarts_is_still_waited_for() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    plugged.borrow_mut()[0].1 = None;
    app.poll();
    assert_eq!(boxed(&mut app)[0], "Restarting the dongle");
}

#[test]
fn a_dongle_not_back_after_the_wait_is_disconnected() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    plugged.borrow_mut().clear();
    outwait(&mut app);
    app.poll();
    assert_eq!(
        boxed(&mut app),
        [
            "Disconnected",
            "the dongle did not come back within 5s; replug it"
        ]
    );
    comes_up(&plugged, Protocol::Nuphy, 0);
    app.poll();
    assert!(app.session_mut().is_some());
}

#[test]
fn a_switch_that_comes_back_in_the_old_protocol_says_so() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Switch(Protocol::Unifying));
    comes_up(&plugged, Protocol::Nuphy, 0);
    app.poll();
    assert_eq!(
        boxed(&mut app)[..2],
        ["Failed", "the dongle runs NuPhy, not Unifying"]
    );
}

#[test]
fn a_restart_into_the_bootloader_ends_on_the_boards_screen() {
    let (mut app, plugged, others) = confirming();
    app.answer_prompt(Prompt::Action(Action::Bootloader));
    plugged.borrow_mut().clear();
    app.poll();
    assert_eq!(boxed(&mut app)[0], "Restarting into the bootloader");
    others.borrow_mut().push(in_stock_bootloader("AA"));
    app.poll();
    let text = drawn_text(&mut app);
    assert!(
        text.contains("The board waits in its bootloader."),
        "{text}"
    );
    assert!(boxed(&mut app).is_empty());
}

#[test]
fn a_switch_that_comes_back_late_in_the_old_protocol_says_so() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Switch(Protocol::Unifying));
    plugged.borrow_mut().clear();
    outwait(&mut app);
    app.poll();
    comes_up(&plugged, Protocol::Nuphy, 0);
    app.poll();
    assert_eq!(
        boxed(&mut app)[..2],
        ["Failed", "the dongle runs NuPhy, not Unifying"]
    );
}

#[test]
fn a_dongle_that_still_fails_to_open_after_the_wait_shows_why() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    plugged.borrow_mut()[0].1 = None;
    outwait(&mut app);
    app.poll();
    assert_eq!(boxed(&mut app), ["Disconnected", "opening the dongle"]);
}

#[test]
fn a_dongle_gone_after_it_failed_to_open_did_not_come_back() {
    let (mut app, plugged, _) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    plugged.borrow_mut()[0].1 = None;
    app.poll();
    plugged.borrow_mut().clear();
    outwait(&mut app);
    app.poll();
    assert_eq!(
        boxed(&mut app)[1],
        "the dongle did not come back within 5s; replug it"
    );
}

#[test]
fn a_dongle_back_before_linux_grants_access_is_still_waited_for() {
    let (mut app, plugged, others) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    plugged.borrow_mut().clear();
    app.poll();
    let found = board::Found {
        serial: Some("AA".into()),
        kind: board::Kind::Dongle,
    };
    others.borrow_mut().push((found, Seen::NoAccess));
    app.poll();
    assert_eq!(boxed(&mut app)[0], "Restarting the dongle");
}

fn nordic_bootloader(serial: &str) -> (board::Found, Seen) {
    let (mut found, seen) = bootloader_showing(board::Shown::Nordic);
    found.serial = Some(serial.into());
    (found, seen)
}

#[test]
fn a_restart_into_nordics_bootloader_shows_the_board_under_its_new_serial() {
    let (mut app, plugged, others) = confirming();
    others.borrow_mut().push(nordic_bootloader("OTHER"));
    app.poll();
    app.answer_prompt(Prompt::Action(Action::Bootloader));
    plugged.borrow_mut().clear();
    app.poll();
    assert_eq!(boxed(&mut app)[0], "Restarting into the bootloader");
    others.borrow_mut().push(nordic_bootloader("NEW"));
    app.poll();
    assert_eq!(app.shown.as_deref(), Some("NEW"));
    let text = drawn_text(&mut app);
    assert!(
        text.contains("SpareDongle runs under its own bootloader."),
        "{text}"
    );
    assert!(boxed(&mut app).is_empty());
}

#[test]
fn a_reboot_does_not_follow_a_nordic_bootloader_plugged_in_meanwhile() {
    let (mut app, plugged, others) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    plugged.borrow_mut().clear();
    others.borrow_mut().push(nordic_bootloader("OTHER"));
    app.poll();
    assert_eq!(boxed(&mut app)[0], "Restarting the dongle");
}

#[test]
fn a_board_replugged_out_of_its_bootloader_is_not_a_failed_restart() {
    let (mut app, plugged, others) = confirming();
    app.answer_prompt(Prompt::Action(Action::Bootloader));
    plugged.borrow_mut().clear();
    others.borrow_mut().push(in_stock_bootloader("AA"));
    app.poll();
    assert!(app.waiting_mut().is_none());
    others.borrow_mut().clear();
    app.poll();
    assert!(boxed(&mut app).is_empty());
}

#[test]
fn esc_leaves_the_wait_for_a_restart() {
    let (mut app, _, _) = confirming();
    app.answer_prompt(Prompt::Action(Action::Reboot));
    app.handle(KeyCode::Esc);
    assert!(drawn_text(&mut app).contains("Boards"));
}

#[test]
fn a_failed_action_shows_its_cause() {
    let mut app = app_on(
        Device::numbered_from(Unplugged, 0),
        status_of(Protocol::Nuphy),
    );
    session(&mut app).answer(Prompt::Action(Action::Reboot));
    assert_eq!(
        boxed(&mut app),
        [
            "Failed",
            "writing to the dongle: hidapi error: device disconnected",
            "",
            "any key closes"
        ]
    );
    assert!(
        footer(&mut app).starts_with("n noise"),
        "{}",
        footer(&mut app)
    );
}

#[test]
fn a_failure_box_takes_the_next_key_and_nothing_else() {
    let mut app = app_on(
        Device::numbered_from(Unplugged, 0),
        status_of(Protocol::Nuphy),
    );
    session(&mut app).answer(Prompt::Action(Action::Reboot));
    press(&mut app, 'r');
    assert!(session(&mut app).overlay.is_none());
    assert!(boxed(&mut app).is_empty());
}

#[test]
fn a_failed_reply_shows_in_a_box_until_a_refresh_succeeds() {
    let mut app = app_with(status_of(Protocol::Nuphy));
    app.refresh(Err(anyhow::anyhow!(
        "the dongle did not answer Status in time"
    )));
    assert_eq!(
        boxed(&mut app),
        ["Reply failed", "the dongle did not answer Status in time"]
    );
    app.refresh(Ok(status_of(Protocol::Nuphy)));
    assert!(boxed(&mut app).is_empty());
}

const NOISE_FIRST: u8 = 2;
const NOISE_ROWS: u16 = 12;

fn noise_map() -> Terminal<TestBackend> {
    let status = status_of(Protocol::Nuphy);
    let noise: Vec<NoiseChannel> = (NOISE_FIRST..=80)
        .map(|channel| NoiseChannel {
            channel,
            loudest: -40,
            average: -60,
        })
        .collect();
    let mut terminal = Terminal::new(TestBackend::new(80, NOISE_ROWS)).unwrap();
    terminal
        .draw(|f| draw_noise(f, f.area(), &noise, &status))
        .unwrap();
    terminal
}

#[test]
fn the_noise_legend_fits_an_80_column_terminal() {
    let terminal = noise_map();
    let rows = screen(&terminal);
    let text = format!("{}{}", rows[0], rows[10]);
    for key in [
        "loudest per channel",
        "━ current",
        "━ paired",
        "▲ BLE advertising",
        "├─┤ Wi-Fi 1/6/11",
        "dim: no move reaches",
    ] {
        assert!(text.contains(key), "{key} missing from {text}");
    }
}

#[test]
fn the_noise_map_dims_the_channels_no_move_can_reach() {
    let terminal = noise_map();
    let bottom_bar_row = NOISE_ROWS - 3;
    let dimmed = |channel: u8| {
        terminal.backend().buffer()[(1 + u16::from(channel - NOISE_FIRST), bottom_bar_row)]
            .modifier
            .contains(Modifier::DIM)
    };
    assert!(dimmed(17));
    assert!(!dimmed(16));
}

fn plotted(rows: &[String]) -> Vec<(usize, usize)> {
    rows.iter()
        .enumerate()
        .flat_map(|(y, r)| {
            r.chars()
                .enumerate()
                .filter(|(_, c)| ('\u{2801}'..='\u{28ff}').contains(c))
                .map(move |(x, _)| (x, y))
        })
        .collect()
}

#[test]
fn a_minute_sits_in_one_column_across_the_chart_and_the_strips() {
    let mut marked = with_signal(-60);
    marked.device.gaps = Some(3);
    let rows = panel_with(marked, history_min_rows(Some(Protocol::Nuphy)));
    let gaps = rows
        .iter()
        .find(|r| r.starts_with("│gaps"))
        .expect("a gaps strip");
    let column = gaps.chars().position(|c| ('▁'..='█').contains(&c)).unwrap();
    let plotted = plotted(&rows);
    assert!(!plotted.is_empty());
    assert!(plotted.iter().all(|(x, _)| *x == column), "{rows:#?}");
}

#[test]
fn a_reading_sits_on_its_labeled_row_or_on_the_edge_past_the_chart() {
    for (dbm, label) in [(-60, "-60"), (-15, "-20"), (-110, "-100")] {
        for height in
            history_min_rows(Some(Protocol::Nuphy))..history_min_rows(Some(Protocol::Nuphy)) + 6
        {
            let rows = panel_with(with_signal(dbm), height);
            let labeled = rows.iter().position(|r| r.contains(label)).unwrap();
            let plotted = plotted(&rows);
            assert!(!plotted.is_empty(), "{rows:#?}");
            assert!(plotted.iter().all(|(_, y)| *y == labeled), "{rows:#?}");
        }
    }
}

#[test]
fn a_full_busy_share_keeps_apart_from_its_name() {
    let marked = Minute {
        noise: Some(Noise {
            peak: -40,
            busy: 10_000,
            strong: 10_000,
        }),
        ..quiet()
    };
    let rows = panel_with(marked, history_min_rows(Some(Protocol::Nuphy)));
    assert!(
        rows.iter().any(|r| r.starts_with("│busy    100.00%")),
        "{rows:#?}"
    );
}

#[test]
fn the_latency_strip_shows_each_minutes_delay_and_keeps_its_scale_apart_from_its_name() {
    let mut marked = with_signal(-60);
    marked.device.latency_max = Some(999);
    let rows = panel_in(
        Some(Protocol::Bluetooth),
        marked,
        history_min_rows(Some(Protocol::Bluetooth)),
    );
    let busy_row = rows
        .iter()
        .position(|r| r.starts_with("│busy"))
        .expect("a busy strip");
    let divider_row = busy_row + 1;
    assert!(
        rows[divider_row].starts_with("│─ busy: readings at "),
        "expected divider with busy caption between RF and delivery strips: {rows:#?}"
    );
    let dropped_row = rows
        .iter()
        .position(|r| r.starts_with("│dropped"))
        .expect("a dropped strip");
    let latency_row = rows
        .iter()
        .position(|r| r.starts_with("│latency 99.9 ms "))
        .unwrap_or_else(|| panic!("missing latency strip: {rows:#?}"));
    assert_eq!(dropped_row, divider_row + 1, "{rows:#?}");
    assert_eq!(latency_row, dropped_row + 1, "{rows:#?}");
    let column = rows[latency_row]
        .chars()
        .position(|c| ('▁'..='█').contains(&c))
        .unwrap();
    let plotted = plotted(&rows);
    assert!(!plotted.is_empty());
    assert!(plotted.iter().all(|(x, _)| *x == column), "{rows:#?}");

    let nuphy = panel_in(
        Some(Protocol::Nuphy),
        quiet(),
        history_min_rows(Some(Protocol::Nuphy)),
    );
    let nuphy_busy = nuphy.iter().position(|r| r.starts_with("│busy")).unwrap();
    assert!(nuphy[nuphy_busy + 1].starts_with("│losses"), "{nuphy:#?}");
    assert!(nuphy[nuphy_busy + 2].starts_with("│gaps"), "{nuphy:#?}");
    assert!(
        nuphy[nuphy_busy + 3].starts_with("│─ busy: readings at "),
        "{nuphy:#?}"
    );
    assert!(nuphy[nuphy_busy + 4].starts_with("│dropped"), "{nuphy:#?}");
    assert!(nuphy[nuphy_busy + 5].starts_with("│latency"), "{nuphy:#?}");
}

#[test]
fn minutes_without_packets_split_the_signal_into_runs() {
    let mut without = quiet();
    without.device.packets = 0;
    let shown = [
        (10, with_signal(-60)),
        (11, with_signal(-61)),
        (12, without),
        (13, with_signal(-70)),
    ];
    assert_eq!(
        dbm_runs(&shown, |m| m.device.rssi.map(|r| r.avg)),
        vec![vec![(0.0, -60.0), (1.0, -61.0)], vec![(3.0, -70.0)]]
    );
}

fn status_payload(
    protocol: Protocol,
    uptime_ms: u64,
    minute_next: u32,
    minute_oldest: u32,
) -> Vec<u8> {
    crate::protocol::testing::edit(&status_running(protocol as u8), |s| {
        s.uptime_ms = uptime_ms;
        s.minute_next = minute_next;
        s.minute_oldest = minute_oldest;
        s.events_total = 0;
        s.events_oldest = 0;
    })
}

fn dongle(boot: u8, uptime_ms: u64, next: u32, oldest: u32) -> Device<Fake> {
    dongle_in(Protocol::Nuphy, boot, uptime_ms, next, oldest)
}

fn dongle_in(protocol: Protocol, boot: u8, uptime_ms: u64, next: u32, oldest: u32) -> Device<Fake> {
    Device::numbered_from(
        Fake::new(move |req| {
            let payload = match req[0] {
                1 => status_payload(protocol, uptime_ms, next, oldest),
                2 => {
                    let from = u32::from_le_bytes(req[2..6].try_into().unwrap()).max(oldest);
                    let n = next.saturating_sub(from).min(40) as u8;
                    crate::protocol::testing::minutes_page(from, n.into(), boot.into())
                }
                _ => vec![0, 0, 0, 0, 0],
            };
            parts(req[0], req[1], &payload)
        }),
        0,
    )
}

fn fetched(mut dev: Device<Fake>) -> History {
    let s = dev.status().unwrap();
    let mut h = History::new(s.clone());
    h.refresh(&mut dev, s).unwrap();
    h
}

fn catch_up(h: &mut History, mut dev: Device<Fake>) -> Result<()> {
    let s = dev.status()?;
    h.refresh(&mut dev, s)
}

fn dongle_with_events(total: u32) -> Device<Fake> {
    let status = crate::protocol::testing::edit(&status_running(Protocol::Nuphy as u8), |s| {
        s.minute_next = s.minute_oldest;
        s.events_oldest = 0;
        s.events_total = total;
    });
    Device::numbered_from(
        Fake::new(move |req| {
            let payload = if req[0] == Command::Status as u8 {
                status.clone()
            } else if req[0] == Command::Events as u8 {
                let from = u32::from_le_bytes(req[2..6].try_into().unwrap());
                let n = (total - from).min(diagwire::EVENTS_PER_PAGE as u32) as usize;
                let closed =
                    diagwire::Detail::PairingClosed.event(diagwire::NO_SLOT, diagwire::NO_KIND);
                crate::protocol::testing::events_page(from, &vec![closed; n])
            } else {
                Vec::new()
            };
            parts(req[0], req[1], &payload)
        }),
        0,
    )
}

fn events_title(app: &mut App<Fake>) -> (Terminal<TestBackend>, u16) {
    let terminal = drawn_on(app, 80, 40);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("events") && r.starts_with('┌'))
        .unwrap();
    (terminal, row as u16)
}

#[test]
fn the_events_title_shows_the_scroll_keys_while_some_events_do_not_fit() {
    let mut app = app_with(status_of(Protocol::Unifying));
    history(&mut app).events = events(0..EVENT_ROWS as u32);
    let (terminal, row) = events_title(&mut app);
    let title = &screen(&terminal)[usize::from(row)];
    assert!(title.starts_with("┌ events ─"), "{title}");
    history(&mut app).events = events(0..EVENT_ROWS as u32 + 3);
    let (terminal, row) = events_title(&mut app);
    let title = &screen(&terminal)[usize::from(row)];
    assert!(title.starts_with("┌ ↑/↓ events ─"), "{title}");
    assert_key(&terminal, row, "↑/↓");
}

#[test]
fn a_scrolled_events_title_highlights_the_key_back_to_the_newest() {
    let mut app = app_with(status_of(Protocol::Unifying));
    history(&mut app).events = events(0..EVENT_ROWS as u32 + 3);
    events_title(&mut app);
    app.handle(KeyCode::Down);
    let (terminal, row) = events_title(&mut app);
    let title = &screen(&terminal)[usize::from(row)];
    assert!(
        title.starts_with("┌ ↑/↓ events, 2–9 of 11 (home for newest) ─"),
        "{title}"
    );
    assert_key(&terminal, row, "home");
    assert_eq!(cell_at(&terminal, row, "for newest").fg, Color::Reset);
}

#[test]
fn the_view_holds_the_newest_200_events() {
    let mut h = fetched(dongle_with_events(500));
    let held: Vec<u32> = h.events.iter().map(|(i, _)| *i).collect();
    assert_eq!(held, (300..500).collect::<Vec<_>>());
    catch_up(&mut h, dongle_with_events(510)).unwrap();
    let held: Vec<u32> = h.events.iter().map(|(i, _)| *i).collect();
    assert_eq!(held, (310..510).collect::<Vec<_>>());
}

#[test]
fn a_failed_fetch_keeps_the_status_it_followed() {
    let mut h = fetched(dongle(1, 200 * 60_000, 130, 0));
    let later = status_payload(Protocol::Nuphy, 201 * 60_000, 131, 0);
    let mut dev = Device::numbered_from(
        Fake::new(move |req| match req[0] {
            1 => parts(req[0], req[1], &later),
            _ => vec![error_part(req[0], req[1], ErrorCode::Radio as u8)],
        }),
        0,
    );
    let s = dev.status().unwrap();
    assert!(h.refresh(&mut dev, s).is_err());
    assert_eq!(h.status.uptime_ms, 201 * 60_000);
    assert_eq!(h.slots[0].minutes.len(), 130);
}

fn app_watching(watch: Vec<u8>) -> (App<Fake>, std::rc::Rc<std::cell::Cell<usize>>) {
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = asked.clone();
    let mut status = status_of(Protocol::Nuphy);
    status.channel = 41;
    let app = app_on(
        Device::numbered_from(
            Fake::new(move |req| {
                if req[0] == Command::Watch as u8 {
                    count.set(count.get() + 1);
                    parts(req[0], req[1], &watch)
                } else {
                    parts(req[0], req[1], &[0, 0, 0, 0, 0])
                }
            }),
            0,
        ),
        status,
    );
    (app, asked)
}

fn drawn_text<T: Transport>(app: &mut App<T>) -> String {
    screen(&drawn(app)).join("\n")
}

#[test]
fn the_moves_key_shows_the_noise_the_dongle_moves_by() {
    let (mut app, asked) = app_watching(crate::protocol::testing::fixture("watch.hex"));
    press(&mut app, 'c');
    assert_eq!(asked.get(), 1);
    let text = drawn_text(&mut app);
    assert!(text.contains("noise at -75 dBm or louder counts"), "{text}");
    assert!(text.contains("2.91%"), "{text}");
    assert_eq!(app.drawn.plot_width, None);
}

#[test]
fn bands_split_the_row_by_share() {
    assert_eq!(band_cells(&[50, 50, 0, 0, 0, 0], 10), [5, 5, 0, 0, 0, 0]);
    assert_eq!(band_cells(&[60, 0, 0, 0, 0, 0], 10), [10, 0, 0, 0, 0, 0]);
    assert_eq!(band_cells(&[0; NOISE_BUCKETS], 10), [0; NOISE_BUCKETS]);
}

#[test]
fn a_tiny_band_keeps_one_cell_and_the_row_stays_full() {
    let cells = band_cells(&[1000, 200, 30, 5, 0, 1], 60);
    assert_eq!(cells.iter().sum::<usize>(), 60);
    assert_eq!(cells[4], 0);
    assert!(cells[5] >= 1 && cells[3] >= 1, "{cells:?}");
    assert!(cells[0] > cells[1] && cells[1] > cells[2], "{cells:?}");
}

#[test]
fn a_row_too_narrow_for_every_band_keeps_the_loudest() {
    assert_eq!(band_cells(&[10, 10, 10, 10, 10, 10], 4), [0, 0, 1, 1, 1, 1]);
}

#[test]
fn each_channel_ends_in_the_color_of_its_loudest_band() {
    let (mut app, _) = app_watching(crate::protocol::testing::fixture("watch.hex"));
    press(&mut app, 'c');
    let terminal = drawn(&mut app);
    assert_eq!(channel_fg(&terminal, 2, 78), Color::DarkGray);
    assert_eq!(channel_fg(&terminal, 41, 78), Color::Red);
}

#[test]
fn the_moves_pane_marks_the_home_it_reports_as_current() {
    let (mut app, _) = app_watching(crate::protocol::testing::fixture("watch.hex"));
    session(&mut app).history.status.channel = 2;
    press(&mut app, 'c');
    let terminal = drawn(&mut app);
    assert_eq!(
        channel_fg(&terminal, 41, 3),
        role_color(ChannelRole::Current)
    );
    assert_eq!(channel_fg(&terminal, 2, 3), role_color(ChannelRole::Other));
}

#[test]
fn a_poll_rereads_the_moves_while_they_are_shown() {
    let (mut app, asked) = app_watching(crate::protocol::testing::fixture("watch.hex"));
    let status = session(&mut app).history.status.clone();
    app.refresh(Ok(status.clone()));
    assert_eq!(asked.get(), 0);
    press(&mut app, 'c');
    app.refresh(Ok(status));
    assert_eq!(asked.get(), 2);
}

#[test]
fn esc_brings_back_the_history_from_the_moves() {
    let (mut app, _) = app_watching(crate::protocol::testing::fixture("watch.hex"));
    press(&mut app, 'c');
    app.handle(KeyCode::Esc);
    drawn_text(&mut app);
    assert!(app.drawn.plot_width.is_some());
}

#[test]
fn a_dongle_without_moves_keeps_the_history_and_says_why() {
    let mut app = app_on(
        Device::numbered_from(
            Fake::new(|req| vec![error_part(req[0], req[1], ErrorCode::UnknownCommand as u8)]),
            0,
        ),
        status_of(Protocol::Nuphy),
    );
    press(&mut app, 'c');
    assert!(matches!(session(&mut app).pane, Pane::History));
    assert_eq!(boxed(&mut app)[0], "Failed");
}

#[test]
fn the_chart_width_is_kept_only_while_the_chart_is_drawn() {
    let mut app = app_with(status_of(Protocol::Nuphy));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    assert!(app.drawn.plot_width.is_some());
    session(&mut app).pane = Pane::Noise(Vec::new());
    terminal.draw(|f| app.draw(f)).unwrap();
    assert_eq!(app.drawn.plot_width, None);
}

#[test]
fn a_prompt_is_answered_after_a_redraw_only_on_y() {
    let drawn = Drawn::default();
    let mut app = app_with(status_of(Protocol::Nuphy));
    let s = session(&mut app);
    s.handle(KeyCode::Char('r'), Drawn::default());
    assert!(s.handle(KeyCode::Char('n'), drawn).is_none());
    assert!(s.overlay.is_none() && s.message.is_empty());
    s.handle(KeyCode::Char('r'), Drawn::default());
    let outcome = s.handle(KeyCode::Char('y'), drawn);
    assert!(matches!(
        outcome,
        Some(Outcome::Answer(Prompt::Action(Action::Reboot)))
    ));
    assert_eq!(s.message, "working…");
}

#[test]
fn the_arrows_scroll_the_chart_only_while_it_is_drawn() {
    let mut app = app_with(status_of(Protocol::Nuphy));
    let s = session(&mut app);
    s.history.slots[0].minutes = (0..130).map(|i| (i, quiet())).collect();
    let hidden = Drawn::default();
    s.handle(KeyCode::Left, hidden);
    assert_eq!(s.history.minutes_back, 0);
    let shown = Drawn {
        plot_width: Some(50),
        ..hidden
    };
    s.handle(KeyCode::Left, shown);
    assert_eq!(s.history.minutes_back, HISTORY_STEP_MINUTES);
}

#[test]
fn the_charts_keys_stand_in_its_legend_where_every_card_has_room_and_in_the_footer_elsewhere() {
    const ROOM: u16 = PANEL_MIN_WIDTH + 4;
    let whole = format!("─ ←/→ {}", signal_legend(false));
    for (mut app, cards) in [
        (app_with(status_of(Protocol::Bluetooth)), 1),
        (keyboard_and_mouse(), 2),
    ] {
        let width = usize::from(cards * ROOM);
        let terminal = drawn_on(&mut app, cards * ROOM, 30);
        let rows = screen(&terminal);
        let row = rows.iter().position(|r| r.contains("signal dBm")).unwrap();
        assert_eq!(
            rows[row].matches(&whole).count(),
            usize::from(cards),
            "{rows:#?}"
        );
        assert_key(&terminal, row as u16, "←/→");
        assert!(!texts(&app.view(width).1).join("  ").contains("history"));

        let rows = drawn_at(&mut app, cards * ROOM - 1, 30);
        assert!(!rows[row].contains("←/→"), "{rows:#?}");
        let footer = footer_at(&app, cards * ROOM - 1);
        assert!(footer.contains("←/→ history"), "{footer}");
    }
}

#[test]
fn the_charts_keys_show_nowhere_while_another_pane_covers_it() {
    let mut app = app_with(status_of(Protocol::Bluetooth));
    session(&mut app).pane = Pane::Devices(Vec::new());
    for width in [PANEL_MIN_WIDTH, 80] {
        let text = drawn_at(&mut app, width, 30).join("\n");
        assert!(!text.contains("←/→"), "{text}");
    }
}

#[test]
fn a_disconnected_view_reads_only_q() {
    let mut app: App<Fake> = App::new(None, Box::new(NoDongles));
    assert!(app.handle(KeyCode::Char('n')).is_none());
    assert!(matches!(
        app.handle(KeyCode::Char('q')),
        Some(Outcome::Quit)
    ));
}

#[test]
fn the_history_scroll_stops_where_the_chart_is_still_full() {
    let mut h = History::new(status_of(Protocol::Nuphy));
    h.slots[0].minutes = (0..130).map(|i| (i, quiet())).collect();
    for _ in 0..20 {
        h.scroll_older(50);
    }
    assert_eq!(h.minutes_back, 80);
    h.scroll_newer(50);
    assert_eq!(h.minutes_back, 70);
    h.slots[0].minutes.truncate(60);
    h.scroll_newer(50);
    assert_eq!(h.minutes_back, 0);
}

#[test]
fn fetches_all_held_minutes_page_by_page() {
    let h = fetched(dongle(1, 200 * 60_000, 130, 0));
    assert_eq!(h.slots[0].minutes.len(), 130);
    assert_eq!(h.slots[0].minutes.first().map(|m| m.0), Some(0));
    assert_eq!(h.slots[0].minutes.last().map(|m| m.0), Some(129));
}

#[test]
fn a_clear_drops_minutes_before_the_new_oldest() {
    let mut h = fetched(dongle(1, 200 * 60_000, 130, 0));
    catch_up(&mut h, dongle(1, 201 * 60_000, 131, 130)).unwrap();
    assert_eq!(
        h.slots[0].minutes.iter().map(|m| m.0).collect::<Vec<_>>(),
        vec![130]
    );
}

#[test]
fn the_boot_time_holds_across_refreshes() {
    let mut h = fetched(dongle(1, 200 * 60_000, 130, 0));
    let boot = h.boot;
    catch_up(&mut h, dongle(1, 200 * 60_000 + 5_000, 130, 0)).unwrap();
    assert_eq!(h.boot, boot);
}

#[test]
fn a_reboot_replaces_the_boot_time() {
    let mut h = fetched(dongle(1, 200 * 60_000, 130, 0));
    let boot = h.boot;
    catch_up(&mut h, dongle(2, 3 * 60_000, 2, 0)).unwrap();
    assert_ne!(h.boot, boot);
}

#[test]
fn a_reboot_starts_the_history_over() {
    let mut h = fetched(dongle(1, 200 * 60_000, 130, 0));
    h.events_top = Some(0);
    h.minutes_back = 30;
    catch_up(&mut h, dongle(2, 3 * 60_000, 2, 0)).unwrap();
    assert_eq!(h.events_top, None);
    assert_eq!(h.minutes_back, 0);
    assert_eq!(
        h.slots[0]
            .minutes
            .iter()
            .map(|m| (m.0, m.1.device.packets))
            .collect::<Vec<_>>(),
        vec![(0, 2), (1, 2)]
    );
}

fn inside_box(row: &str) -> &str {
    row.trim_end().trim_matches('│').trim_end()
}

fn status_box(status: &Status) -> Terminal<TestBackend> {
    drawn(&mut app_with(status.clone()))
}

fn dongle_halves(row: &str) -> (String, String) {
    let row = inside_box(row);
    let at = ["channels", "security"].iter().find_map(|l| row.find(l));
    let (left, right) = row.split_at(at.unwrap_or(row.len()));
    (left.trim_end().into(), right.into())
}

#[test]
fn a_view_of_80_columns_puts_the_protocols_rows_beside_the_dongles() {
    let s = opened(status_of(Protocol::Nuphy));
    let rows = screen(&status_box(&s));
    assert!(
        rows[0].starts_with("┌ SpareDongle 0.12.0 · p NuPhy · Pro Micro ─"),
        "{}",
        rows[0]
    );
    assert_eq!(
        dongle_halves(&rows[1]),
        (
            format!("dongle    usb live   up {}", uptime(s.uptime_ms)),
            "channels  [16 22 26 30 34 44 48 58 72 78]".into()
        )
    );
    assert_eq!(
        dongle_halves(&rows[2]),
        (
            "pairing   ◉ open, 30 s left".into(),
            "security  no protection".into()
        )
    );
    assert!(rows[3].starts_with('└'), "{}", rows[3]);
    assert!(
        rows[4].starts_with("┌ ⌨ keyboard · MX Keys · 85%, charging ─"),
        "{}",
        rows[4]
    );
    assert_eq!(inside_box(&rows[5]), "link      ● connected   -71 dBm");
    assert_eq!(inside_box(&rows[6]), "latency   0.9 ms average, 4.2 ms max");
    assert!(rows[7].starts_with("│─ ←/→ signal dBm "), "{}", rows[7]);
}

#[test]
fn the_longest_channel_list_shows_whole_over_the_end_of_a_long_uptime() {
    let mut s = status_of(Protocol::Nuphy);
    s.channel = 2;
    let (dongle, protocol) = dongle_halves(&screen(&status_box(&s))[1]);
    assert_eq!(protocol, "channels  [2 16 22 26 30 34 44 48 58 72 78]");
    let whole = format!("dongle    usb live   up {}", uptime(s.uptime_ms));
    assert_eq!(dongle, whole[..whole.len() - 2]);
}

#[test]
fn a_closed_pairing_row_highlights_the_key_that_opens_it() {
    let mut s = status_of(Protocol::Unifying);
    s.pairing_window = PairingWindow::Closed;
    let terminal = status_box(&s);
    assert_key(&terminal, 2, "a open pairing");
    for plain in ["closed", "(", "open pairing"] {
        assert_eq!(cell_at(&terminal, 2, plain).fg, Color::Reset, "{plain}");
    }
}

#[test]
fn the_channels_stand_between_the_keys_that_step_them() {
    let terminal = status_box(&status_of(Protocol::Unifying));
    for key in ["[", "]"] {
        assert_key(&terminal, 1, key);
    }
    assert_eq!(cell_at(&terminal, 1, "5 8").fg, Color::Reset);
}

#[test]
fn a_view_under_80_columns_stacks_the_protocols_rows_under_the_dongles() {
    let s = status_of(Protocol::Nuphy);
    let rows = drawn_at(&mut app_with(s.clone()), 79, 24);
    let stacked: Vec<&str> = rows[1..5].iter().map(|r| inside_box(r)).collect();
    assert_eq!(
        stacked,
        [
            format!("dongle    usb live   up {}", uptime(s.uptime_ms)).as_str(),
            "pairing   closed (a open pairing)",
            "channels  [16 22 26 30 34 44 48 58 72 78]",
            "security  no protection",
        ]
    );
    assert!(rows[5].starts_with('└'), "{}", rows[5]);
}

#[test]
fn a_device_shares_one_card_with_its_chart_and_none_with_a_pane_over_every_device() {
    let mut app = keyboard_and_mouse();
    let rows = drawn_at(&mut app, 2 * PANEL_MIN_WIDTH, 30);
    let bottoms = rows.iter().filter(|r| r.contains("┘└")).count();
    assert_eq!(bottoms, 1, "{rows:#?}");
    assert!(!rows[CHART_ROW].contains('└'), "{rows:#?}");
    app.session_mut().unwrap().pane = Pane::Noise(Vec::new());
    let rows = drawn_at(&mut app, 2 * PANEL_MIN_WIDTH, 30);
    assert!(rows[CHART_ROW].contains("┘└"), "{rows:#?}");
    assert!(
        rows[CHART_ROW + 1].starts_with("┌ loudest per channel"),
        "{rows:#?}"
    );
}

#[test]
fn the_protocols_rows_line_up_with_the_second_card() {
    let mut app = with_unifying_slot_4(DeviceKind::Mouse, "M720 Triathlon");
    for width in 2 * PANEL_MIN_WIDTH..2 * PANEL_MIN_WIDTH + 4 {
        let rows = drawn_at(&mut app, width, 30);
        let column = |row: &str, at: usize| row[..at].chars().count();
        let protocol = column(&rows[1], rows[1].find("channels").unwrap());
        let card = column(&rows[LINK_ROW], rows[LINK_ROW].rfind("link").unwrap());
        assert_eq!(protocol, card, "{width}: {rows:#?}");
    }
}

#[test]
fn a_connected_device_with_no_report_yet_says_so_on_the_latency_row() {
    let mut s = status_of(Protocol::Unifying);
    held(&mut s.device).latency = None;
    let rows = screen(&status_box(&s));
    assert!(
        rows.iter()
            .any(|r| inside_box(r) == "latency   no report yet"),
        "{rows:#?}"
    );
}

#[test]
fn a_bluetooth_status_box_shows_no_signal_or_channels() {
    let mut s = status_of(Protocol::Bluetooth);
    held(&mut s.device).signal = None;
    let rows = screen(&status_box(&s));
    let rows = &rows[..CHART_ROW];
    assert!(rows.iter().any(|r| r.contains("not connected")));
    assert!(s.device.held.as_ref().is_some_and(|d| d.latency.is_some()));
    for hidden in ["dBm", "channels", "latency"] {
        assert!(
            !rows.iter().any(|r| r.contains(hidden)),
            "{hidden} in {rows:#?}"
        );
    }
}

#[test]
fn a_connected_bluetooth_status_box_shows_the_signal_interval_and_phy() {
    let mut s = status_of(Protocol::Bluetooth);
    s.slots[0].connected = true;
    held(&mut s.device).signal = Some(-58);
    held(&mut s.device).link = Some(FIXTURE_LINK);
    let rows = screen(&status_box(&s));
    assert!(rows[1].starts_with("│dongle"), "{}", rows[1]);
    assert_eq!(
        inside_box(&rows[DEVICE_TITLE_ROW + 1]),
        "link      ● connected   -58 dBm   7.5 ms · 1M"
    );
}

#[test]
fn a_connected_device_is_drawn_alike_whether_used_last_or_not() {
    for used_last in [false, true] {
        let mut s = status_of(Protocol::Bluetooth);
        s.slots[0].connected = true;
        s.slots[0].used_last = used_last;
        held(&mut s.device).signal = None;
        let terminal = status_box(&s);
        let link = cell_at(&terminal, DEVICE_TITLE_ROW as u16 + 1, "● connected");
        assert_eq!(link.fg, Color::Green);
        assert!(!link.modifier.contains(Modifier::DIM));
    }
}

#[test]
fn a_device_not_connected_shows_no_signal() {
    let mut s = status_of(Protocol::Nuphy);
    s.slots[0].connected = false;
    held(&mut s.device).signal = Some(-85);
    let rows = screen(&status_box(&s));
    assert_eq!(inside_box(&rows[LINK_ROW]), "link      ○ not connected");
}

#[test]
fn a_slot_with_nothing_paired_shows_no_signal() {
    let payload = crate::protocol::testing::edit(&status_running(Protocol::Nuphy as u8), |w| {
        w.slots[0].stored = false;
        w.slots[0].ready = false;
        w.last_rssi = -73;
    });
    let s = crate::protocol::read_status(&payload).unwrap().unwrap();
    let rows = screen(&status_box(&s));
    assert_eq!(inside_box(&rows[LINK_ROW]), "link      · not paired");
}

#[test]
fn a_status_box_with_no_reading_shows_only_the_state() {
    let mut s = status_of(Protocol::Nuphy);
    held(&mut s.device).signal = None;
    let rows = screen(&status_box(&s));
    assert_eq!(inside_box(&rows[LINK_ROW]), "link      ● connected");
}

#[test]
fn a_unifying_device_box_names_the_keyboard_in_its_title() {
    let terminal = status_box(&status_of(Protocol::Unifying));
    let rows = screen(&terminal);
    assert!(
        rows[0].starts_with("┌ SpareDongle 0.12.0 · p Unifying · Pro Micro ─"),
        "{}",
        rows[0]
    );
    assert_eq!(
        dongle_halves(&rows[1]).1,
        "channels  [5 8 17 35 41 44 62 65 71 74]"
    );
    let title = &rows[DEVICE_TITLE_ROW];
    assert!(
        title.starts_with("┌ ⌨ keyboard · MX Keys · 85%, charging ─"),
        "{title}"
    );
}

#[test]
fn the_device_title_marks_a_bolt_device_after_its_name() {
    let mut s = mouse_status();
    held(&mut s.device).pairing = Some(Pairing {
        secure: Some(true),
        passkey: true,
        bolt: true,
    });
    let terminal = status_box(&s);
    let title = &screen(&terminal)[DEVICE_TITLE_ROW];
    assert!(title.contains(" mouse · MX Master 3S · Bolt "), "{title}");
    assert_eq!(
        cell_at(&terminal, DEVICE_TITLE_ROW as u16, "Bolt").fg,
        BOLT_COLOR
    );
}

#[test]
fn the_device_title_ends_at_the_kind_before_the_keyboard_sent_its_name() {
    let mut unnamed = status_of(Protocol::Nuphy);
    held(&mut unnamed.device).name = None;
    held(&mut unnamed.device).battery = None;
    let rows = screen(&status_box(&unnamed));
    let title = &rows[DEVICE_TITLE_ROW];
    assert!(title.starts_with("┌ ⌨ keyboard ─"), "{title}");
}

#[test]
fn an_empty_unifying_dongles_box_is_titled_for_any_device() {
    let s = unpaired(Protocol::Unifying);
    assert_eq!(device_title(&s, &s.device, None).to_string(), "device");
    let s = unpaired(Protocol::Nuphy);
    assert_eq!(device_title(&s, &s.device, None).to_string(), "⌨ keyboard");
}

#[test]
fn an_unpaired_nuphy_dongle_lists_the_pairing_channel_it_waits_on_and_the_fixed_ones() {
    let mut s = status_of(Protocol::Nuphy);
    nuphy(&mut s).own = None;
    s.channel = 2;
    let terminal = status_box(&s);
    assert_eq!(
        dongle_halves(&screen(&terminal)[1]).1,
        "channels  [2 16 22 44 48 58 72 78]"
    );
    assert_eq!(cell_at(&terminal, 1, "2 1").modifier, Modifier::REVERSED);
}

#[test]
fn the_channels_row_holds_a_current_channel_the_keyboard_does_not_listen_on() {
    let mut s = status_of(Protocol::Nuphy);
    s.channel = 2;
    let terminal = status_box(&s);
    assert_eq!(
        dongle_halves(&screen(&terminal)[1]).1,
        "channels  [2 16 22 26 30 34 44 48 58 72 78]"
    );
    assert_eq!(cell_at(&terminal, 1, "2 1").modifier, Modifier::REVERSED);
}

fn cell_at(terminal: &Terminal<TestBackend>, row: u16, text: &str) -> ratatui::buffer::Cell {
    let line = &screen(terminal)[usize::from(row)];
    let at = line
        .find(text)
        .unwrap_or_else(|| panic!("{text} not in {line}"));
    let col = line[..at].chars().count() as u16;
    terminal.backend().buffer()[(col, row)].clone()
}

/// Asserts that the key `text` starts with looks as every key does.
fn assert_key(terminal: &Terminal<TestBackend>, row: u16, text: &str) {
    let cell = cell_at(terminal, row, text);
    assert_eq!(
        (cell.fg, cell.modifier),
        (HINT_COLOR, Modifier::BOLD),
        "{text}"
    );
}

#[test]
fn the_channels_row_marks_the_current_channel_and_the_paired_ones() {
    let terminal = status_box(&status_of(Protocol::Nuphy));
    assert_eq!(cell_at(&terminal, 1, "26").modifier, Modifier::REVERSED);
    assert_eq!(cell_at(&terminal, 1, "30").modifier, Modifier::BOLD);
    assert_eq!(cell_at(&terminal, 1, "16").modifier, Modifier::empty());
}

#[test]
fn the_terminal_title_names_the_protocol_and_the_link_state() {
    assert_eq!(
        terminal_title(Some(&status_of(Protocol::Nuphy))),
        "SpareDongle · NuPhy · connected"
    );
    assert_eq!(
        terminal_title(Some(&unpaired(Protocol::Bluetooth))),
        "SpareDongle · Bluetooth · not paired"
    );
    assert_eq!(terminal_title(None), "SpareDongle · disconnected");
}

#[test]
fn the_link_state_and_signal_are_colored_by_how_good_they_are() {
    const LINK: u16 = LINK_ROW as u16;
    let terminal = status_box(&opened(status_of(Protocol::Nuphy)));
    assert_eq!(cell_at(&terminal, LINK, "● connected").fg, Color::Green);
    assert_eq!(cell_at(&terminal, LINK, "-71 dBm").fg, Color::Yellow);
    let mut weak = status_of(Protocol::Nuphy);
    held(&mut weak.device).signal = Some(-80);
    assert_eq!(cell_at(&status_box(&weak), LINK, "-80 dBm").fg, Color::Red);
    assert_eq!(cell_at(&terminal, 2, "◉ open, 30 s left").fg, Color::Cyan);
    let terminal = status_box(&unpaired(Protocol::Unifying));
    assert_eq!(cell_at(&terminal, LINK, "· not paired").fg, Color::Red);
}

fn strip_names(protocol: Option<Protocol>) -> String {
    panel_in(protocol, quiet(), history_min_rows(protocol)).join("\n")
}

fn every_panel() -> impl Iterator<Item = Option<Protocol>> {
    [None].into_iter().chain(Protocol::ALL.map(Some))
}

#[test]
fn a_panel_leaves_out_the_strips_its_firmware_never_counts() {
    let nuphy = strip_names(Some(Protocol::Nuphy));
    for name in ["losses", "gaps", "dropped", "latency", "busy"] {
        assert!(nuphy.contains(name), "{name} missing from {nuphy}");
    }
    let unifying = strip_names(Some(Protocol::Unifying));
    for name in ["dropped", "latency", "busy"] {
        assert!(unifying.contains(name), "{name} missing from {unifying}");
    }
    for name in ["losses", "gaps"] {
        assert!(!unifying.contains(name), "{name} shown in {unifying}");
    }
    for shared in [strip_names(Some(Protocol::Bluetooth)), strip_names(None)] {
        for name in ["dropped", "latency", "busy"] {
            assert!(shared.contains(name), "{name} missing from {shared}");
        }
        for name in ["losses", "gaps"] {
            assert!(!shared.contains(name), "{name} shown in {shared}");
        }
    }
}

#[test]
fn no_panel_charts_channel_changes() {
    for protocol in every_panel() {
        let panel = strip_names(protocol);
        assert!(!panel.contains("channel"), "channel shown in {panel}");
    }
}

#[test]
fn every_protocol_charts_the_noise_line() {
    for protocol in every_panel() {
        let panel = strip_names(protocol);
        assert!(panel.contains("━ noise peak"), "{panel}");
    }
}

#[test]
fn every_protocol_shows_the_busy_caption_beside_the_busy_strip() {
    let caption = format!("│─ busy: readings at {BUSY_DBM} dBm");
    for protocol in every_panel() {
        let panel = strip_names(protocol);
        assert!(panel.contains(&caption), "{panel}");
    }
}

#[test]
fn tab_steps_to_the_dongle_after_the_shown_one_and_wraps() {
    let found = ["AA", "BB", "CC"].map(String::from);
    assert_eq!(next_board(&found, Some("AA")), Some(&found[1]));
    assert_eq!(next_board(&found, Some("CC")), Some(&found[0]));
    assert_eq!(next_board(&found, Some("ZZ")), Some(&found[0]));
    assert_eq!(next_board(&found, None), Some(&found[0]));
    assert_eq!(next_board(&found[..1], Some("AA")), None);
    assert_eq!(next_board(&[], Some("AA")), None);
}

fn first_board_opened(app: &mut App<Fake>) {
    app.poll();
    assert!(matches!(app.handle(KeyCode::Enter), Some(Outcome::Poll)));
    app.poll();
}

#[test]
fn the_list_opens_the_first_board_by_serial_and_tab_steps_through_them() {
    let (mut app, _) = plugged_in(
        None,
        &[("BB", Protocol::Bluetooth), ("AA", Protocol::Nuphy)],
    );
    first_board_opened(&mut app);
    let (title, footer) = dongle_shown(&mut app);
    assert!(
        title.contains("NuPhy · board 1 of 2 · Pro Micro AA"),
        "{title}"
    );
    assert!(footer.contains("tab board"), "{footer}");
    assert!(matches!(app.handle(KeyCode::Tab), Some(Outcome::Poll)));
    app.poll();
    let (title, _) = dongle_shown(&mut app);
    assert!(
        title.contains("Bluetooth · board 2 of 2 · Pro Micro BB"),
        "{title}"
    );
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 1 of 2 · Pro Micro AA")
    );
}

#[test]
fn the_info_box_stays_open_while_tab_steps_through_the_dongles() {
    let (mut app, _) = plugged_in(
        None,
        &[("BB", Protocol::Bluetooth), ("AA", Protocol::Nuphy)],
    );
    first_board_opened(&mut app);
    press(&mut app, 'i');
    assert_eq!(
        boxed(&mut app).last().unwrap(),
        "tab board  any other key closes"
    );
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 2 of 2 · Pro Micro BB")
    );
    assert_eq!(boxed(&mut app).first().unwrap(), "Info");
    press(&mut app, 'x');
    assert!(boxed(&mut app).is_empty());
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(boxed(&mut app).is_empty());
}

#[test]
fn an_info_box_open_at_tab_opens_once_the_next_dongle_does() {
    let (mut app, plugged) = plugged_in(
        None,
        &[("AA", Protocol::Nuphy), ("BB", Protocol::Bluetooth)],
    );
    first_board_opened(&mut app);
    press(&mut app, 'i');
    let opened = std::mem::take(&mut plugged.borrow_mut()[1].1);
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(app.session_mut().is_none());
    plugged.borrow_mut()[1].1 = opened;
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 2 of 2 · Pro Micro BB")
    );
    assert_eq!(boxed(&mut app).first().unwrap(), "Info");
}

#[test]
fn the_view_starts_on_the_dongle_its_serial_names() {
    let (mut app, _) = plugged_in(
        Some("BB"),
        &[("AA", Protocol::Nuphy), ("BB", Protocol::Bluetooth)],
    );
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 2 of 2 · Pro Micro BB")
    );
}

#[test]
fn the_title_shows_the_serial_only_beside_another_dongle_on_the_same_board() {
    let plugged: Plugged = std::rc::Rc::new(std::cell::RefCell::new(
        ["AA", "BB", "CC"]
            .map(|serial| (serial.to_string(), Some(status_of(Protocol::Nuphy))))
            .into(),
    ));
    let (mut app, plugged, _, flashes) = boards_flashing(Some("BB"), plugged, Others::default());
    let mut super52840 = running();
    super52840.board = crate::protocol::SUPER52840.clone();
    flashes.borrow_mut().running.insert("BB".into(), super52840);
    app.poll();
    let (title, _) = dongle_shown(&mut app);
    assert!(
        title.contains("NuPhy · board 2 of 3 · Super52840 ─"),
        "{title}"
    );
    app.handle(KeyCode::Tab);
    app.poll();
    let (title, _) = dongle_shown(&mut app);
    assert!(
        title.contains("NuPhy · board 3 of 3 · Pro Micro CC ─"),
        "{title}"
    );
    plugged.borrow_mut().remove(0);
    app.poll();
    let (title, _) = dongle_shown(&mut app);
    assert!(
        title.contains("NuPhy · board 2 of 2 · Pro Micro ─"),
        "{title}"
    );
}

#[test]
fn one_dongle_shows_no_place_and_takes_no_tab() {
    let (mut app, _) = plugged_in(None, &[("AA", Protocol::Nuphy)]);
    app.poll();
    let (title, footer) = dongle_shown(&mut app);
    assert!(
        title.contains("SpareDongle 0.12.0 · p NuPhy · Pro Micro ─"),
        "{title}"
    );
    assert!(!footer.contains("tab"), "{footer}");
    assert!(app.handle(KeyCode::Tab).is_none());
}

#[test]
fn a_gone_dongle_is_waited_for_until_tab_steps_to_another() {
    let (mut app, plugged) = plugged_in(
        None,
        &[("AA", Protocol::Nuphy), ("BB", Protocol::Bluetooth)],
    );
    first_board_opened(&mut app);
    plugged.borrow_mut().remove(0);
    app.disconnect(&anyhow::anyhow!("reading from the dongle"));
    app.poll();
    assert!(app.session_mut().is_none());
    let (title, footer) = dongle_shown(&mut app);
    assert!(title.contains("SpareDongle · AA"), "{title}");
    assert!(footer.contains("tab board"), "{footer}");
    app.handle(KeyCode::Tab);
    app.poll();
    let (title, footer) = dongle_shown(&mut app);
    assert!(
        title.contains("SpareDongle 0.12.0 · p Bluetooth · Pro Micro ─"),
        "{title}"
    );
    assert!(!footer.contains("tab"), "{footer}");
    plugged.borrow_mut().clear();
    app.disconnect(&anyhow::anyhow!("reading from the dongle"));
    app.poll();
    let (title, _) = dongle_shown(&mut app);
    assert!(title.starts_with("┌ SpareDongle ─"), "{title}");
}

#[test]
fn a_dongle_whose_reply_does_not_read_shows_its_board_screen() {
    let (mut app, plugged) = plugged_in(None, &[("BB", Protocol::Nuphy)]);
    plugged.borrow_mut()[0].1 = None;
    app.poll();
    assert!(app.session_mut().is_none());
    assert!(drawn_text(&mut app).contains("reply does not read"));
    assert!(!footer(&mut app).contains("tab"));
    plugged
        .borrow_mut()
        .push(("AA".into(), Some(status_of(Protocol::Bluetooth))));
    app.poll();
    assert!(app.session_mut().is_none());
    assert!(footer(&mut app).contains("tab board"));
}

#[test]
fn the_list_shows_the_dongles_it_opens_above_the_other_boards_under_headings() {
    let (mut app, _, _) = boards_in(
        None,
        &[("CC", Protocol::Bluetooth), ("DD", Protocol::Nuphy)],
        vec![in_stock_bootloader("AA"), older_dongle("BB")],
    );
    app.poll();
    let listed = |app: &mut App<Fake>| -> Vec<String> {
        screen(&drawn(app))[1..=8]
            .iter()
            .map(|r| r.trim_matches(['│', ' ']).to_string())
            .collect()
    };
    let rows = listed(&mut app);
    assert_eq!(rows[0], "Ready to open", "{rows:?}");
    assert!(
        rows[1].starts_with("▸ 1 ") && rows[1].contains("Bluetooth"),
        "{rows:?}"
    );
    assert!(
        rows[2].starts_with("2 ") && rows[2].contains("NuPhy"),
        "{rows:?}"
    );
    assert_eq!(rows[3], "", "{rows:?}");
    assert_eq!(rows[4], "Cannot be opened by the tool as is", "{rows:?}");
    assert!(
        rows[5].starts_with("3 ") && rows[5].contains("bootloader"),
        "{rows:?}"
    );
    assert!(
        rows[6].starts_with("4 ") && rows[6].contains("older"),
        "{rows:?}"
    );
    assert_eq!(rows[7], "", "{rows:?}");
    app.handle(KeyCode::Down);
    app.handle(KeyCode::Down);
    assert!(listed(&mut app)[5].starts_with("▸ 3 "));
    app.handle(KeyCode::Up);
    assert!(listed(&mut app)[2].starts_with("▸ 2 "));
}

#[test]
fn a_list_of_one_group_has_no_headings() {
    for (dongles, others) in [
        (
            vec![("AA", Protocol::Nuphy), ("BB", Protocol::Nuphy)],
            vec![],
        ),
        (
            vec![],
            vec![in_stock_bootloader("AA"), in_stock_bootloader("BB")],
        ),
    ] {
        let (mut app, _, _) = boards_in(None, &dongles, others);
        app.poll();
        let rows = screen(&drawn(&mut app));
        assert!(rows[1].contains(" 1  Pro Micro"), "{rows:?}");
        assert!(rows[2].contains(" 2  Pro Micro"), "{rows:?}");
    }
}

#[test]
fn two_boards_show_the_list_with_what_each_needs() {
    let (mut app, _, _) = boards_in(
        None,
        &[("AA", Protocol::Nuphy)],
        vec![in_stock_bootloader("BB")],
    );
    app.poll();
    assert!(app.session_mut().is_none());
    let text = drawn_text(&mut app);
    assert!(text.contains("Boards"), "{text}");
    let rows: Vec<&str> = text.lines().collect();
    let first = rows.iter().find(|r| r.contains("1  Pro Micro ")).unwrap();
    assert!(first.contains('▸'), "{first}");
    assert!(first.contains("  0.12.0  "), "{first}");
    assert!(first.contains("NuPhy"), "{first}");
    let second = rows
        .iter()
        .find(|r| r.contains("2  Pro Micro/Super52840"))
        .unwrap();
    assert!(!second.contains('▸'), "{second}");
    assert!(second.contains("  bootloader  "), "{second}");
    assert!(second.contains("set up"), "{second}");
    assert_eq!(footer(&mut app), "↑/↓ pick  enter open  q quit");
}

#[test]
fn the_list_shows_each_dongles_offer_against_what_the_build_carries() {
    let (mut app, _, _) = boards_in(
        None,
        &[("AA", Protocol::Nuphy)],
        vec![in_stock_bootloader("BB")],
    );
    app.carried = Some(seen::testing::carried());
    app.poll();
    let text = drawn_text(&mut app);
    assert!(text.contains("update to 0.15.0"), "{text}");
}

#[test]
fn the_cursor_moves_with_the_arrows_and_enter_opens_its_board() {
    let (mut app, _, _) = boards_in(
        None,
        &[("AA", Protocol::Nuphy)],
        vec![in_stock_bootloader("BB")],
    );
    app.poll();
    app.handle(KeyCode::Down);
    app.handle(KeyCode::Down);
    let text = drawn_text(&mut app);
    let second = text
        .lines()
        .find(|r| r.contains("2  Pro Micro/Super52840"))
        .unwrap();
    assert!(second.contains('▸'), "{second}");
    app.handle(KeyCode::Up);
    app.handle(KeyCode::Down);
    app.handle(KeyCode::Enter);
    app.poll();
    assert!(app.session_mut().is_none());
    let text = drawn_text(&mut app);
    assert!(!text.contains("Boards"), "{text}");
    assert!(
        text.contains("The board waits in its bootloader."),
        "{text}"
    );
}

#[test]
fn enter_opens_the_live_view_of_a_dongle_and_esc_returns_to_the_list() {
    let (mut app, _) = plugged_in(
        None,
        &[("AA", Protocol::Nuphy), ("BB", Protocol::Bluetooth)],
    );
    first_board_opened(&mut app);
    assert!(app.session_mut().is_some());
    app.handle(KeyCode::Esc);
    assert!(app.session_mut().is_none());
    assert!(drawn_text(&mut app).contains("Boards"));
    app.poll();
    assert!(app.session_mut().is_none());
}

#[test]
fn esc_closes_a_pane_before_it_leaves_the_live_view() {
    let (mut app, _) = plugged_in(None, &[("AA", Protocol::Nuphy)]);
    app.poll();
    session(&mut app).pane = Pane::Devices(Vec::new());
    app.handle(KeyCode::Esc);
    assert!(matches!(session(&mut app).pane, Pane::History));
    press(&mut app, 'i');
    app.handle(KeyCode::Esc);
    assert!(app.session_mut().is_some());
    app.handle(KeyCode::Esc);
    assert!(app.session_mut().is_none());
    assert!(drawn_text(&mut app).contains("Boards"));
}

#[test]
fn the_view_starts_on_the_board_its_serial_names() {
    let (mut app, _, _) = boards_in(
        Some("BB"),
        &[("AA", Protocol::Nuphy)],
        vec![in_stock_bootloader("BB")],
    );
    app.poll();
    assert!(app.session_mut().is_none());
    let text = drawn_text(&mut app);
    assert!(!text.contains("Boards"), "{text}");
    assert!(text.contains("Pro Micro/Super52840"), "{text}");
    assert!(
        text.contains("The board waits in its bootloader."),
        "{text}"
    );
}

#[test]
fn a_followed_dongle_that_restarts_into_its_bootloader_shows_its_board_screen() {
    let (mut app, plugged, others) = boards_in(None, &[("AA", Protocol::Nuphy)], Vec::new());
    app.poll();
    assert!(app.session_mut().is_some());
    plugged.borrow_mut().clear();
    others.borrow_mut().push(in_stock_bootloader("AA"));
    app.disconnect(&anyhow::anyhow!("reading from the dongle"));
    app.poll();
    let text = drawn_text(&mut app);
    assert!(!text.contains("Disconnected"), "{text}");
    assert!(
        text.contains("The board waits in its bootloader."),
        "{text}"
    );
}

#[test]
fn a_followed_board_that_starts_its_firmware_opens_its_live_view() {
    let (mut app, plugged, others) = boards_in(None, &[], vec![in_stock_bootloader("AA")]);
    app.poll();
    assert!(app.session_mut().is_none());
    others.borrow_mut().clear();
    plugged
        .borrow_mut()
        .push(("AA".into(), Some(status_of(Protocol::Nuphy))));
    app.poll();
    assert!(app.session_mut().is_some());
}

#[test]
fn nothing_plugged_in_asks_for_a_board() {
    let mut app: App<Fake> = App::new(None, Box::new(NoDongles));
    app.poll();
    let text = drawn_text(&mut app);
    assert!(text.contains("Plug in a board."), "{text}");
    assert!(text.contains("RST is shorted to GND twice"), "{text}");
}

#[test]
fn tab_steps_only_through_the_dongles_the_live_view_opens() {
    let (mut app, plugged, _) = boards_in(
        Some("AA"),
        &[("AA", Protocol::Nuphy), ("CC", Protocol::Bluetooth)],
        vec![in_stock_bootloader("BB"), older_dongle("DD")],
    );
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 1 of 2 · Pro Micro AA")
    );
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 2 of 2 · Pro Micro CC")
    );
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(
        dongle_shown(&mut app)
            .0
            .contains("board 1 of 2 · Pro Micro AA")
    );
    plugged.borrow_mut().pop();
    app.poll();
    let (title, footer) = dongle_shown(&mut app);
    assert!(!title.contains("board 1"), "{title}");
    assert!(!footer.contains("tab"), "{footer}");
    assert!(app.handle(KeyCode::Tab).is_none());
}

#[test]
fn tab_on_a_board_screen_opens_a_dongles_live_view() {
    let (mut app, _, _) = boards_in(
        Some("BB"),
        &[("AA", Protocol::Nuphy)],
        vec![in_stock_bootloader("BB")],
    );
    app.poll();
    assert!(app.session_mut().is_none());
    assert!(footer(&mut app).contains("tab board"));
    app.handle(KeyCode::Tab);
    app.poll();
    assert!(app.session_mut().is_some());
}

#[test]
fn a_board_without_a_serial_is_listed_and_not_opened() {
    let (mut app, _, _) = boards_in(
        None,
        &[("AA", Protocol::Nuphy)],
        vec![(
            board::Found {
                serial: None,
                kind: board::Kind::Factory("/dev/ttyACM1".into()),
            },
            Seen::NoSerial,
        )],
    );
    app.poll();
    app.handle(KeyCode::Down);
    assert!(app.handle(KeyCode::Enter).is_none());
    let text = drawn_text(&mut app);
    assert!(text.contains("no USB serial"), "{text}");
    assert!(text.contains("Boards"), "{text}");
}

fn board_screen_of(found: board::Found, seen: Seen, carried: bool) -> String {
    let serial = found.serial.clone().unwrap();
    let (mut app, _, _) = boards_in(Some(&serial), &[], vec![(found, seen)]);
    app.carried = carried.then(seen::testing::carried);
    app.poll();
    assert!(app.session_mut().is_none());
    board_text(&mut app)
}

fn in_port(kind: board::Kind) -> board::Found {
    board::Found {
        serial: Some("AA".into()),
        kind,
    }
}

fn bootloader_showing(shown: board::Shown) -> (board::Found, Seen) {
    (
        in_port(board::Kind::Bootloader(
            shown.clone(),
            "/dev/ttyACM0".into(),
        )),
        seen::testing::loader(shown, false),
    )
}

#[test]
fn a_board_in_its_bootloader_says_flash_sets_it_up() {
    let (found, seen) = bootloader_showing(board::Shown::Stock);
    let text = board_screen_of(found.clone(), seen.clone(), true);
    assert!(
        text.contains("The board waits in its bootloader."),
        "{text}"
    );
    assert!(text.contains("enter sets it up."), "{text}");
    let text = board_screen_of(found, seen, false);
    assert!(
        text.contains(
            "This build of spare-dongle carries no firmware; spare-dongle flash <file> writes one."
        ),
        "{text}"
    );
}

#[test]
fn a_board_running_its_factory_program_says_so() {
    let text = board_screen_of(
        in_port(board::Kind::Factory("/dev/ttyACM0".into())),
        seen::testing::loader(board::Shown::Stock, true),
        true,
    );
    assert!(
        text.contains("The board runs its factory program."),
        "{text}"
    );
}

#[test]
fn a_holyiot_in_nordics_bootloader_offers_the_conversion() {
    let (found, seen) = bootloader_showing(board::Shown::Nordic);
    let text = board_screen_of(found.clone(), seen.clone(), true);
    for said in [
        "SpareDongle runs under its own bootloader. Converting installs it, takes about 20 seconds, and the board comes back as a new board.",
        "Keep the board plugged in until it is back.",
        "enter converts it.",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    let (mut app, _, _) = setting_up(found, seen);
    assert!(
        footer(&mut app).contains("enter convert"),
        "{}",
        footer(&mut app)
    );
}

#[test]
fn a_bootloader_naming_no_known_board_gives_its_reason() {
    for why in [board::Unnamed::Unread, board::Unnamed::NewerFork] {
        let (found, seen) = bootloader_showing(board::Shown::Unnamed(why));
        let text = board_screen_of(found, seen, true);
        assert!(
            text.contains(&crate::format::sentence(why.reason())),
            "{text}"
        );
    }
}

#[test]
fn a_dongle_whose_reply_does_not_read_points_to_flash_with_board() {
    let text = board_screen_of(in_port(board::Kind::Dongle), seen::testing::unread(), true);
    assert!(
        text.contains("The dongle's reply does not read, so the tool cannot tell which board it is; spare-dongle flash --board <board> rewrites its firmware."),
        "{text}"
    );
}

#[test]
fn a_board_linux_grants_no_access_shows_the_udev_command() {
    let text = board_screen_of(
        in_port(board::Kind::Bootloader(
            board::Shown::Stock,
            "/dev/ttyACM0".into(),
        )),
        Seen::NoAccess,
        true,
    );
    assert!(
        text.contains("Linux needs a udev rule for this board:"),
        "{text}"
    );
    assert!(text.contains("spare-dongle udev"), "{text}");
    assert!(text.contains("enter install with sudo"), "{text}");
}

#[test]
fn a_followed_board_that_left_is_not_plugged_in() {
    let (mut app, _, _) = boards_in(Some("ZZ"), &[], Vec::new());
    app.poll();
    assert!(drawn_text(&mut app).contains("The board is not plugged in."));
}

fn on_other_protocol(image_start: u32) -> Seen {
    let mut identity = running().identity;
    identity.image_start = image_start;
    seen::testing::spare_dongle(&running().board, Some(identity), seen::testing::OLDER)
}

#[test]
fn a_holyiot_on_nordics_layout_offers_the_conversion() {
    let text = board_screen_of(
        in_port(board::Kind::Dongle),
        on_other_protocol(0x1000),
        true,
    );
    for said in [
        "Firmware 0.12.0.",
        "SpareDongle runs under its own bootloader. Converting installs it, takes about 20 seconds, and the board comes back as a new board.",
        "The dongle stops carrying its keyboards and mice until the new board is set up.",
        "Keep the board plugged in until it is back.",
        "enter converts it.",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    let (mut app, _, _) = setting_up(in_port(board::Kind::Dongle), on_other_protocol(0x1000));
    assert!(
        footer(&mut app).contains("enter convert"),
        "{}",
        footer(&mut app)
    );
}

#[test]
fn an_offer_too_wide_for_its_row_continues_under_its_column() {
    let (mut app, _, _) = boards_in(
        None,
        &[("AA", Protocol::Bluetooth)],
        vec![in_stock_bootloader("BB")],
    );
    app.carried = Some(seen::testing::carried());
    app.poll();
    let rows: Vec<Vec<char>> = screen(&drawn(&mut app))
        .iter()
        .map(|r| r.chars().collect())
        .collect();
    let text = |r: &[char]| r.iter().collect::<String>();
    let at = rows
        .iter()
        .position(|r| text(r).contains("update to 0.15.0,"))
        .expect("the dongle's offer");
    let column = text(&rows[at]).find("update to").unwrap();
    let column = text(&rows[at])[..column].chars().count();
    let next = text(&rows[at + 1][column..]);
    assert!(next.starts_with("bootloader update"), "{next:?}");
    let below = text(&rows[at + 1][..column]);
    assert!(below.trim_matches(['│', ' ']).is_empty(), "{below:?}");
    assert!(text(&rows[at + 4]).contains("2  Pro Micro/Super52840"));
}

/// The boards of `dongles`, whose listing fails while the returned flag is set.
fn boards_failing_to_list(
    dongles: &[(&str, Protocol)],
) -> (App<Fake>, std::rc::Rc<std::cell::Cell<bool>>) {
    struct FindFails(std::rc::Rc<std::cell::Cell<bool>>, FakeDongles);
    impl Boards<Fake> for FindFails {
        fn find(&self) -> Result<Vec<board::Found>> {
            if self.0.get() {
                anyhow::bail!("listing the USB devices failed");
            }
            self.1.find()
        }
        fn read(&self, found: &board::Found) -> Seen {
            self.1.read(found)
        }
        fn open(&self, serial: &str) -> Result<(Device<Fake>, Status, Running)> {
            self.1.open(serial)
        }
        fn files(&self, named: &ZephyrBoard, bootloader: bool) -> Result<flashing::Files> {
            self.1.files(named, bootloader)
        }
        fn flash(
            &self,
            plan: flashing::Plan,
            report: &mut dyn FnMut(Option<flashing::Step>),
        ) -> Result<flashing::Reached> {
            self.1.flash(plan, report)
        }
        fn installer(&self) -> Result<crate::convert::Installer> {
            self.1.installer()
        }
        fn convert(
            &self,
            conversion: crate::convert::Conversion,
            report: &mut dyn FnMut(Option<flashing::Step>),
        ) -> Result<crate::convert::Converted> {
            self.1.convert(conversion, report)
        }
    }
    let (_, plugged, others) = boards_in(None, dongles, Vec::new());
    let fails = std::rc::Rc::new(std::cell::Cell::new(false));
    let app = App::new(
        None,
        Box::new(FindFails(
            fails.clone(),
            FakeDongles(plugged, others, Flashes::default()),
        )),
    );
    (app, fails)
}

#[test]
fn the_cursor_stays_on_its_board_when_one_appears_above_it() {
    let (mut app, plugged, _) = boards_in(
        None,
        &[("BB", Protocol::Nuphy)],
        vec![in_stock_bootloader("CC")],
    );
    app.poll();
    app.handle(KeyCode::Down);
    plugged
        .borrow_mut()
        .push(("AA".into(), Some(status_of(Protocol::Nuphy))));
    app.poll();
    app.handle(KeyCode::Enter);
    app.poll();
    assert!(drawn_text(&mut app).contains("The board waits in its bootloader."));
}

#[test]
fn a_failed_listing_shows_beside_the_rows_on_the_list() {
    let (mut app, fails) =
        boards_failing_to_list(&[("AA", Protocol::Nuphy), ("BB", Protocol::Nuphy)]);
    app.poll();
    app.back_to_list();
    fails.set(true);
    app.poll();
    let text = drawn_text(&mut app);
    assert!(text.contains("listing the USB devices failed"), "{text}");
    assert!(text.contains("2  Pro Micro"), "{text}");
}

#[test]
fn a_failed_listing_shows_on_a_dongles_live_view() {
    let (mut app, fails) = boards_failing_to_list(&[("AA", Protocol::Nuphy)]);
    app.poll();
    assert!(app.session_mut().is_some());
    fails.set(true);
    app.poll();
    let text = drawn_text(&mut app);
    assert!(text.contains("listing the USB devices failed"), "{text}");
}

/// The board screen of AA, followed alone, as `seen`, in a build carrying images.
fn setting_up(found: board::Found, seen: Seen) -> (App<Fake>, Others, Flashes) {
    let others: Others = std::rc::Rc::new(std::cell::RefCell::new(vec![(found, seen)]));
    let (mut app, _, others, flashes) = boards_flashing(None, Plugged::default(), others);
    app.carried = Some(seen::testing::carried());
    app.poll();
    (app, others, flashes)
}

fn stock_bootloader() -> (board::Found, Seen) {
    in_stock_bootloader("AA")
}

#[test]
fn a_board_in_its_bootloader_offers_setup_on_enter() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, _) = setting_up(found, seen);
    assert!(footer(&mut app).contains("enter"), "{}", footer(&mut app));
    let (mut unread, _, _) = setting_up(in_port(board::Kind::Dongle), seen::testing::unread());
    assert!(!footer(&mut unread).contains("enter"));
}

#[test]
fn setting_up_a_family_board_asks_which_board_first() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, flashes) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    let text = drawn_text(&mut app);
    assert!(text.contains("1  Pro Micro"), "{text}");
    assert!(text.contains("2  Super52840"), "{text}");
    let terminal = drawn(&mut app);
    for board in ["1  Pro Micro", "2  Super52840"] {
        assert_key(&terminal, row_of(&terminal, board), board);
    }
    assert!(
        text.contains("https://github.com/valeronm/spare-dongle/blob/main/docs/boards.md"),
        "{text}"
    );
    app.handle(KeyCode::Char('1'));
    let text = drawn_text(&mut app);
    assert!(text.contains("0.11.0-spare.1"), "{text}");
    assert!(text.contains("0.15.0"), "{text}");
    assert!(flashes.borrow().flashed.is_empty());
}

#[test]
fn the_setup_confirmation_names_the_board_picked() {
    for (key, name) in [('1', "Pro Micro"), ('2', "Super52840")] {
        let (found, seen) = stock_bootloader();
        let (mut app, _, _) = setting_up(found, seen);
        app.handle(KeyCode::Enter);
        app.handle(KeyCode::Char(key));
        let text = board_text(&mut app);
        assert!(text.contains(&format!("for the {name}.")), "{text}");
    }
}

#[test]
fn a_fork_bootloader_goes_straight_to_the_confirmation() {
    let (found, seen) = bootloader_showing(board::Shown::Fork(PRO_MICRO.clone()));
    let (mut app, _, _) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    let text = drawn_text(&mut app);
    assert!(!text.contains("2  Super52840"), "{text}");
    assert!(text.contains("0.11.0-spare.1"), "{text}");
}

#[test]
fn confirming_setup_flashes_the_bootloader_and_the_firmware() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, flashes) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    app.handle(KeyCode::Char('2'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    assert_eq!(
        flashes.borrow().flashed,
        [(
            "AA".to_string(),
            "spare-dongle-0.15.0-super52840.uf2".to_string(),
            Some("0.11.0-spare.1".to_string())
        )]
    );
}

#[test]
fn any_other_key_cancels_the_setup() {
    for key in [KeyCode::Esc, KeyCode::Char('x')] {
        let (found, seen) = stock_bootloader();
        let (mut app, _, flashes) = setting_up(found, seen);
        app.handle(KeyCode::Enter);
        app.handle(KeyCode::Char('1'));
        assert!(app.handle(key).is_none());
        assert!(app.handle(KeyCode::Char('y')).is_none());
        assert!(flashes.borrow().flashed.is_empty());
        assert!(!drawn_text(&mut app).contains("0.11.0-spare.1"));
    }
}

#[test]
fn a_failed_setup_shows_the_runners_error_on_the_board_screen() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, flashes) = setting_up(found, seen);
    flashes.borrow_mut().fails_with =
        Some("the upload broke off; the board stays in its bootloader".into());
    app.handle(KeyCode::Enter);
    app.handle(KeyCode::Char('1'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    app.poll();
    let text = drawn_text(&mut app);
    assert!(text.contains("The upload broke off"), "{text}");
    assert!(
        text.contains("The board waits in its bootloader."),
        "{text}"
    );
}

/// A stock bootloader set up as a Pro Micro, then polled back as a running dongle.
fn just_set_up() -> App<Fake> {
    let (found, seen) = stock_bootloader();
    let (mut app, _, _) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    app.handle(KeyCode::Char('1'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    app.poll();
    assert!(app.session_mut().is_some());
    app
}

#[test]
fn a_set_up_board_opens_its_live_view_on_the_protocol_choice() {
    let mut app = just_set_up();
    let text = drawn_text(&mut app);
    assert!(text.contains("installed on Pro Micro"), "{text}");
    assert!(text.contains("NuPhy (Air75 V2 and others)"), "{text}");
    assert!(text.contains("Logitech Unifying"), "{text}");
    assert!(
        text.contains("Bluetooth (also Logi Bolt devices)"),
        "{text}"
    );
}

#[test]
fn picking_a_protocol_switches_the_dongle_to_it() {
    let mut app = just_set_up();
    assert!(matches!(
        app.handle(KeyCode::Char('2')),
        Some(Outcome::Answer(Prompt::Switch(Protocol::Unifying)))
    ));
    assert!(!drawn_text(&mut app).contains("Logitech Unifying"));
}

/// AA's live view, its dongle running 0.12.0 over the Adafruit bootloader, in a build carrying
/// 0.15.0 and the fork's bootloader 0.11.0 r1.
fn live_dongle(runs: Option<Running>) -> (App<Fake>, Flashes) {
    let plugged: Plugged = std::rc::Rc::new(std::cell::RefCell::new(vec![(
        "AA".into(),
        Some(status_of(Protocol::Nuphy)),
    )]));
    let (mut app, _, _, flashes) = boards_flashing(None, plugged, Others::default());
    if let Some(runs) = runs {
        flashes.borrow_mut().running.insert("AA".into(), runs);
    }
    app.carried = Some(seen::testing::carried());
    app.poll();
    assert!(app.session_mut().is_some());
    (app, flashes)
}

const BOTH: &str = "bootloader Adafruit 0.6.0 → SpareDongle 0.11.0 r1, firmware 0.12.0 → 0.15.0";

#[test]
fn a_dongle_behind_shows_its_update_in_the_dongle_box_title() {
    let (mut app, _) = live_dongle(None);
    let text = drawn_text(&mut app);
    assert!(
        text.contains("┌ SpareDongle 0.12.0 → u 0.15.0 · p NuPhy · Pro Micro ─"),
        "{text}"
    );
    app.carried = None;
    let text = drawn_text(&mut app);
    assert!(!text.contains("0.15.0"), "{text}");
}

#[test]
fn each_part_behind_is_named_with_its_change() {
    let identity = running().identity;
    let carried = seen::testing::carried();
    assert_eq!(
        update_parts(
            Some(&identity),
            seen::Behind::Firmware([0, 15, 0]),
            &carried,
        ),
        "firmware 0.12.0 → 0.15.0"
    );
    assert_eq!(
        update_parts(Some(&identity), seen::Behind::Bootloader, &carried),
        "bootloader Adafruit 0.6.0 → SpareDongle 0.11.0 r1, firmware 0.15.0 written again"
    );
    assert_eq!(
        update_parts(None, seen::Behind::Both([0, 15, 0]), &carried),
        "bootloader SpareDongle 0.11.0 r1, firmware before 0.12.0 → 0.15.0"
    );
}

#[test]
fn the_update_confirmation_lists_every_part() {
    let (mut app, flashes) = live_dongle(None);
    assert!(app.handle(KeyCode::Char('u')).is_none());
    let text = drawn_text(&mut app);
    for part in BOTH.split_inclusive(", ") {
        assert!(text.contains(part.trim_end()), "{part} in {text}");
    }
    assert!(text.contains("f firmware alone"), "{text}");
    assert!(app.handle(KeyCode::Esc).is_none());
    assert!(flashes.borrow().flashed.is_empty());
    assert!(app.session_mut().is_some());
}

#[test]
fn firmware_alone_flashes_without_the_bootloader() {
    let (mut app, flashes) = live_dongle(None);
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('f')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    assert_eq!(flashes.borrow().flashed[0].2, None);
    app.poll();
    let text = drawn_text(&mut app);
    assert!(
        text.contains("┌ SpareDongle 0.15.0, u new bootloader · p NuPhy · Pro Micro ─"),
        "{text}"
    );
}

#[test]
fn an_update_ends_without_a_protocol_choice() {
    let (mut app, flashes) = live_dongle(None);
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    assert!(flashes.borrow().flashed[0].2.is_some());
    app.poll();
    assert!(app.session_mut().is_some());
    let text = drawn_text(&mut app);
    assert!(!text.contains("Which keyboard or mouse"), "{text}");
    assert!(!text.contains("0.12.0 →"), "{text}");
}

#[test]
fn an_update_trusts_the_board_the_firmware_names() {
    let mut super52840 = running();
    super52840.board = crate::protocol::SUPER52840.clone();
    let (mut app, flashes) = live_dongle(Some(super52840));
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    assert_eq!(
        flashes.borrow().flashed[0].1,
        "spare-dongle-0.15.0-super52840.uf2"
    );
}

/// A dongle whose firmware gives no version, on an older diagnostic protocol.
fn before_versions() -> Seen {
    seen::testing::spare_dongle(&running().board, None, seen::testing::OLDER)
}

fn older_dongle(serial: &str) -> (board::Found, Seen) {
    let found = board::Found {
        serial: Some(serial.into()),
        kind: board::Kind::Dongle,
    };
    (found, before_versions())
}

#[test]
fn a_dongle_the_tool_cannot_work_with_opens_a_box_over_the_list() {
    let mut identity = running().identity;
    identity.firmware_version = [0, 15, 0];
    identity.image_start = 0x26000;
    let same_version =
        seen::testing::spare_dongle(&running().board, Some(identity), seen::testing::OLDER);
    let too_new = seen::testing::spare_dongle(
        &running().board,
        Some(running().identity),
        seen::testing::NEWER,
    );
    for (seen, carried, said) in [
        (
            before_versions(),
            true,
            "Update The dongle's firmware is from before 0.12.0, too old for this tool to work \
             with.  Update firmware before 0.12.0 → 0.15.0?  y update  any other key cancels",
        ),
        (
            on_other_protocol(0x26000),
            true,
            "Update The dongle's firmware 0.12.0 is too old for this tool to work with.  \
             Update firmware 0.12.0 → 0.15.0?  y update  any other key cancels",
        ),
        (
            same_version,
            true,
            "Update The dongle's firmware 0.15.0 is too old for this tool to work with.  \
             Update firmware 0.15.0 → 0.15.0?  y update  any other key cancels",
        ),
        (
            on_other_protocol(0x26000),
            false,
            "Update The dongle's firmware 0.12.0 is too old for this tool to work with.  \
             This build of spare-dongle carries no firmware; spare-dongle flash <file> writes \
             one.  any key closes",
        ),
        (
            too_new,
            true,
            "Update The dongle's firmware 0.12.0 is too new for this tool to work with.  \
             Update spare-dongle to use it.  any key closes",
        ),
    ] {
        let (mut app, _, _) = boards_in(None, &[], vec![(in_port(board::Kind::Dongle), seen)]);
        app.carried = carried.then(seen::testing::carried);
        app.poll();
        assert_eq!(boxed(&mut app).join(" "), said);
        assert!(drawn_text(&mut app).contains("┌ Boards "));
        if !said.contains("y update") {
            assert!(app.handle(KeyCode::Char('y')).is_none());
            assert!(boxed(&mut app).is_empty());
        }
    }
}

#[test]
fn opening_an_older_dongle_asks_over_the_list_and_a_cancel_stays_on_its_row() {
    let (mut app, _, _) = boards_in(
        Some("BB"),
        &[("AA", Protocol::Nuphy)],
        vec![older_dongle("BB")],
    );
    app.carried = Some(seen::testing::carried());
    app.poll();
    assert!(!boxed(&mut app).is_empty());
    assert!(app.handle(KeyCode::Esc).is_none());
    app.poll();
    assert!(boxed(&mut app).is_empty());
    let text = drawn_text(&mut app);
    assert!(text.contains("▸ 2  Pro Micro"), "{text}");
    assert!(matches!(app.handle(KeyCode::Enter), Some(Outcome::Poll)));
    assert!(!boxed(&mut app).is_empty());
}

#[test]
fn a_failed_update_of_an_older_dongle_shows_its_error_over_the_list() {
    let (mut app, _, flashes) = setting_up(in_port(board::Kind::Dongle), before_versions());
    flashes.borrow_mut().fails_with = Some("the dongle did not restart".into());
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    app.poll();
    assert_eq!(
        boxed(&mut app).join(" "),
        "Update The dongle did not restart  any key closes"
    );
    assert!(app.handle(KeyCode::Char('y')).is_none());
    assert!(boxed(&mut app).is_empty());
    assert!(drawn_text(&mut app).contains("┌ Boards "));
}

#[test]
fn an_update_of_an_older_dongle_opens_its_live_view() {
    let (mut app, others, flashes) = setting_up(in_port(board::Kind::Dongle), before_versions());
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    app.flash(*plan, &mut |_| {});
    assert_eq!(flashes.borrow().flashed[0].2, None);
    others.borrow_mut().clear();
    app.poll();
    assert!(app.session_mut().is_some());
    assert!(boxed(&mut app).is_empty());
}

#[test]
fn unplugging_an_older_dongle_closes_its_box() {
    let (mut app, others, _) = setting_up(in_port(board::Kind::Dongle), before_versions());
    others.borrow_mut().clear();
    app.poll();
    assert!(boxed(&mut app).is_empty());
    assert!(drawn_text(&mut app).contains("Plug in a board."));
}

#[test]
fn the_list_colors_the_version_by_whether_it_is_up_to_date() {
    let color_of = |firmware: Option<[u8; 3]>, speaks: Speaks, carried: bool| {
        let identity = firmware.map(|firmware_version| crate::protocol::Identity {
            firmware_version,
            ..running().identity
        });
        let seen = seen::testing::spare_dongle(&running().board, identity, speaks);
        let (mut app, _, _) = boards_in(None, &[], vec![(in_port(board::Kind::Dongle), seen)]);
        app.carried = carried.then(seen::testing::carried);
        app.poll();
        app.back_to_list();
        let terminal = drawn(&mut app);
        let word = firmware.map_or("older".to_string(), crate::format::version);
        cell_at(&terminal, 1, &word).fg
    };
    let version_color =
        |firmware, carried| color_of(firmware, Speaks::Ours(Protocol::Nuphy), carried);
    assert_eq!(version_color(Some([0, 15, 0]), true), Color::Green);
    assert_eq!(version_color(Some([0, 14, 0]), true), Color::Yellow);
    assert_eq!(version_color(None, true), Color::Yellow);
    assert_eq!(version_color(Some([0, 16, 0]), true), Color::Reset);
    assert_eq!(version_color(Some([0, 14, 0]), false), Color::Reset);
    let same = Some([0, 15, 0]);
    assert_eq!(color_of(same, seen::testing::OLDER, true), Color::Yellow);
    assert_eq!(color_of(same, seen::testing::NEWER, true), Color::Reset);
}

#[test]
fn the_list_shows_each_protocol_in_its_color_and_only_the_cursors_row_in_bold() {
    let protocols = [Protocol::Nuphy, Protocol::Unifying, Protocol::Bluetooth];
    let (mut app, _) = plugged_in(
        None,
        &[
            ("AA", protocols[0]),
            ("BB", protocols[1]),
            ("CC", protocols[2]),
        ],
    );
    app.poll();
    let terminal = drawn(&mut app);
    for (row, protocol) in (1..).zip(protocols) {
        let cell = cell_at(&terminal, row, protocol.name());
        assert_eq!(
            cell.fg,
            crate::style::protocol_color(protocol),
            "{protocol:?}"
        );
        assert_eq!(cell.modifier.contains(Modifier::BOLD), row == 1, "{row}");
    }
}

#[test]
fn enter_on_a_board_without_access_installs_the_rule() {
    let (mut app, _, _) = setting_up(in_port(board::Kind::Dongle), Seen::NoAccess);
    assert!(footer(&mut app).contains("enter"), "{}", footer(&mut app));
    assert!(matches!(
        app.handle(KeyCode::Enter),
        Some(Outcome::InstallUdev)
    ));
}

#[test]
fn a_question_ends_when_the_board_leaves_the_state_it_was_asked_in() {
    let (found, seen) = stock_bootloader();
    let others: Others = std::rc::Rc::new(std::cell::RefCell::new(vec![(found, seen)]));
    let (mut app, plugged, others, _) = boards_flashing(None, Plugged::default(), others);
    app.carried = Some(seen::testing::carried());
    app.poll();
    app.handle(KeyCode::Enter);
    others.borrow_mut().clear();
    plugged
        .borrow_mut()
        .push(("AA".into(), Some(status_of(Protocol::Nuphy))));
    app.poll();
    assert!(app.session_mut().is_some());
    app.handle(KeyCode::Char('p'));
    let text = drawn_text(&mut app);
    assert!(text.contains("Switch protocol"), "{text}");
}

#[test]
fn a_set_up_board_that_returns_late_still_asks_for_its_protocol() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, flashes) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    app.handle(KeyCode::Char('1'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    flashes.borrow_mut().fails_after_writing = Some("the board did not come back".into());
    app.flash(*plan, &mut |_| {});
    app.poll();
    assert!(app.session_mut().is_some());
    let text = drawn_text(&mut app);
    assert!(text.contains("Choose protocol"), "{text}");
    assert!(!text.contains("did not come back"), "{text}");
}

#[test]
fn a_failed_update_shows_the_runners_error_in_the_live_view() {
    let (mut app, flashes) = live_dongle(None);
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    flashes.borrow_mut().fails_with = Some("the upload broke off".into());
    app.flash(*plan, &mut |_| {});
    app.poll();
    assert!(app.session_mut().is_some());
    let text = drawn_text(&mut app);
    assert!(text.contains("The upload broke off"), "{text}");
}

fn progress_over(
    app: &mut App<Fake>,
    progress: &ProgressBox,
    percent: u8,
    (width, height): (u16, u16),
) -> Vec<String> {
    let mut before = Terminal::new(TestBackend::new(80, 24)).unwrap();
    before.draw(|f| app.draw_behind(f)).unwrap();
    let behind = before.backend().buffer().clone();
    let shown = progress::Shown {
        percent,
        doing: "Restarting into the bootloader",
        left: Duration::from_secs(10),
    };
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|f| draw_progress(f, &behind, &progress.title, &progress.changes, &shown))
        .unwrap();
    screen(&terminal)
}

fn update_box() -> (App<Fake>, ProgressBox) {
    let (mut app, _) = live_dongle(None);
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    let progress = app.flash_box(&plan);
    (app, progress)
}

#[test]
fn an_update_shows_its_bar_and_time_over_the_live_view() {
    let (mut app, progress) = update_box();
    let rows = progress_over(&mut app, &progress, 48, (80, 24));
    let text = rows.join("\n");
    for said in [
        "┏ Updating Pro Micro ━",
        "┃ Bootloader Adafruit 0.6.0 → SpareDongle 0.11.0 r1 ",
        "┃ Firmware 0.12.0 → 0.15.0 ",
        " 48%",
        "about 10 s left ┃",
        "┃ Restarting into the bootloader ",
        "Leave the board plugged in until this finishes.",
        "┌ SpareDongle 0.12.0",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    assert!(!text.contains("y update"), "{text}");
}

#[test]
fn the_box_follows_the_runners_steps() {
    use flashing::Step;
    let (mut app, progress) = update_box();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    app.in_box(&mut terminal, progress, |_, report| {
        report(Some(Step::UploadDone));
        std::thread::sleep(REDRAW);
        report(None);
    })
    .unwrap();
    let text = screen(&terminal).join("\n");
    assert!(text.contains("Waiting for the board to start"), "{text}");
    assert!(text.contains("about 2 s left"), "{text}");
}

#[test]
fn a_burst_of_upload_steps_is_not_drawn_step_by_step() {
    let step = |done| Some(flashing::Step::Uploading { done, total: 500 });
    let (mut app, progress) = update_box();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    app.in_box(&mut terminal, progress, |_, report| {
        (0..500).map(step).for_each(report);
    })
    .unwrap();
    let frames = terminal.draw(|_| ()).unwrap().count;
    assert!(frames < 100, "{frames}");
}

#[test]
fn an_update_of_the_firmware_alone_names_no_bootloader() {
    let (mut app, _) = live_dongle(None);
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('f')) else {
        panic!("no flash");
    };
    assert_eq!(app.flash_box(&plan).changes, ["Firmware 0.12.0 → 0.15.0"]);
}

#[test]
fn the_bar_fills_by_its_percent() {
    let (mut app, progress) = update_box();
    let mut cells = |percent| {
        let text = progress_over(&mut app, &progress, percent, (80, 24)).concat();
        let count = |c| text.chars().filter(|&t| t == c).count();
        (count('█'), count('░'))
    };
    let (_, whole) = cells(0);
    assert!(whole > 40, "{whole}");
    assert_eq!(cells(0).0, 0);
    assert_eq!(cells(50), (whole / 2, whole - whole / 2));
    assert!(cells(99).1 > 0);
}

#[test]
fn the_progress_box_fits_a_narrow_terminal() {
    let (mut app, progress) = update_box();
    let text = progress_over(&mut app, &progress, 48, (36, 20)).join("\n");
    for said in [
        " 48% ┃",
        "Restarting into the bootloader",
        "about 10 s left",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
}

#[test]
fn a_terminal_resized_during_a_flash_cuts_the_screen_behind() {
    let (mut app, progress) = update_box();
    for size in [(60, 12), (120, 40), (10, 3)] {
        let text = progress_over(&mut app, &progress, 48, size).join("\n");
        assert!(text.contains("━") || text.contains("┃"), "{text}");
        assert_eq!(text.starts_with("┌ Spa"), size.1 > 3, "{text}");
    }
}

#[test]
fn a_misfit_dongles_update_runs_over_the_list_without_its_question() {
    let (mut app, _, _) = setting_up(in_port(board::Kind::Dongle), before_versions());
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    let progress = app.flash_box(&plan);
    let text = progress_over(&mut app, &progress, 1, (80, 24)).join("\n");
    assert!(text.contains("┌ Boards "), "{text}");
    assert!(text.contains("┏ Updating "), "{text}");
    assert!(text.contains("irmware before 0.12.0 → 0.15.0"), "{text}");
    assert!(!text.contains("too old"), "{text}");
}

#[test]
fn a_setup_and_a_conversion_name_themselves() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, _) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    app.handle(KeyCode::Char('2'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    let progress = app.flash_box(&plan);
    assert_eq!(progress.title, "Setting up Super52840");
    assert_eq!(
        progress.changes,
        ["Bootloader 0.11.0-spare.1", "Firmware 0.15.0"]
    );

    let (mut app, _) = nordic_screen();
    app.handle(KeyCode::Enter);
    let Some(Outcome::Convert(conversion)) = app.handle(KeyCode::Char('y')) else {
        panic!("no conversion");
    };
    let progress = app.convert_box(&conversion);
    assert_eq!(progress.title, "Converting HOLYIOT");
    assert!(progress.changes.is_empty());
}

/// The board screen's rows as one line, so wrapped prose reads whole.
fn board_text<T: Transport>(app: &mut App<T>) -> String {
    screen(&drawn(app))
        .iter()
        .map(|r| r.trim_matches(['│', ' ']))
        .collect::<Vec<_>>()
        .join(" ")
}

fn nordic_screen() -> (App<Fake>, Flashes) {
    let (found, seen) = bootloader_showing(board::Shown::Nordic);
    let (app, _, flashes) = setting_up(found, seen);
    (app, flashes)
}

const CONVERT_QUESTION: &str = "Convert board AA to SpareDongle's bootloader? It restarts and comes back as a new board; keep it plugged in until it is back.";

#[test]
fn enter_then_y_converts_and_returns_to_the_list() {
    let (mut app, flashes) = nordic_screen();
    app.handle(KeyCode::Enter);
    let text = board_text(&mut app);
    assert!(text.contains(CONVERT_QUESTION), "{text}");
    assert!(
        footer(&mut app).contains("y convert"),
        "{}",
        footer(&mut app)
    );
    let Some(Outcome::Convert(conversion)) = app.handle(KeyCode::Char('y')) else {
        panic!("no conversion");
    };
    app.convert(*conversion, &mut |_| {});
    assert_eq!(flashes.borrow().converted, ["AA"]);
    app.poll();
    assert_eq!(app.screen(), Screen::List);
    let [row] = app.rows.as_slice() else {
        panic!("{:?}", app.rows);
    };
    assert_eq!(row.found.serial.as_deref(), Some("NEW"));
    let text = drawn_text(&mut app);
    assert!(text.contains("set up"), "{text}");
    assert!(!text.contains("convert bootloader"), "{text}");
}

#[test]
fn any_other_key_cancels_the_conversion() {
    let (mut app, flashes) = nordic_screen();
    app.handle(KeyCode::Enter);
    assert!(app.handle(KeyCode::Char('n')).is_none());
    assert!(flashes.borrow().converted.is_empty());
    assert!(!board_text(&mut app).contains(CONVERT_QUESTION));
}

#[test]
fn the_old_layout_question_says_the_dongle_stops_carrying_devices() {
    let (mut app, _, _) = setting_up(in_port(board::Kind::Dongle), on_other_protocol(0x1000));
    app.handle(KeyCode::Enter);
    let text = board_text(&mut app);
    assert!(text.contains(CONVERT_QUESTION), "{text}");
    assert!(
        text.contains(
            "The dongle stops carrying its keyboards and mice until the new board is set up."
        ),
        "{text}"
    );
}

fn converted_to(result: crate::convert::Converted) -> App<Fake> {
    let (mut app, flashes) = nordic_screen();
    flashes.borrow_mut().conversion = Some(result);
    app.handle(KeyCode::Enter);
    let Some(Outcome::Convert(conversion)) = app.handle(KeyCode::Char('y')) else {
        panic!("no conversion");
    };
    app.convert(*conversion, &mut |_| {});
    app.poll();
    app
}

#[test]
fn a_board_screen_highlights_enter_as_a_key() {
    let (found, seen) = stock_bootloader();
    let (set_up, _, _) = setting_up(found, seen);
    let (convert, _) = nordic_screen();
    let refused = converted_to(crate::convert::Converted::Refused("AA".into()));
    for (mut app, said) in [
        (set_up, "enter sets"),
        (convert, "enter converts"),
        (refused, "enter tries"),
    ] {
        let terminal = drawn(&mut app);
        let row = row_of(&terminal, said);
        assert!(
            !screen(&terminal)[row as usize].contains("  enter"),
            "{said}"
        );
        assert_key(&terminal, row, said);
        let does = cell_at(&terminal, row, said.strip_prefix("enter ").unwrap());
        assert_eq!(does.fg, Color::Reset, "{said}");
        assert!(!does.modifier.contains(Modifier::BOLD), "{said}");
    }
}

#[test]
fn the_word_enter_in_an_error_is_not_highlighted_as_a_key() {
    let (found, seen) = stock_bootloader();
    let (mut app, _, flashes) = setting_up(found, seen);
    app.handle(KeyCode::Enter);
    app.handle(KeyCode::Char('1'));
    let Some(Outcome::Flash(plan)) = app.handle(KeyCode::Char('y')) else {
        panic!("no flash");
    };
    flashes.borrow_mut().fails_with = Some("the port refused enter twice".into());
    app.flash(*plan, &mut |_| {});
    app.poll();
    let terminal = drawn(&mut app);
    let row = screen(&terminal)
        .iter()
        .position(|r| r.contains("enter twice"))
        .expect("the error") as u16;
    assert_eq!(cell_at(&terminal, row, "enter twice").fg, Color::Reset);
}

#[test]
fn a_refused_conversion_stays_on_the_board_with_its_reason() {
    let mut app = converted_to(crate::convert::Converted::Refused("AA".into()));
    assert_eq!(app.screen(), Screen::Board);
    let text = board_text(&mut app);
    assert!(
        text.contains(
            "The installer refused the conversion, and the board waits in Nordic's bootloader; enter tries again."
        ),
        "{text}"
    );
}

#[test]
fn a_board_that_does_not_come_back_says_so() {
    let mut app = converted_to(crate::convert::Converted::NotBack);
    let text = board_text(&mut app);
    assert!(
        text.contains(
            "The board did not come back; if its LED blinks three times over and over, the conversion stopped and the board needs SWD, otherwise replug it."
        ),
        "{text}"
    );
    app.handle(KeyCode::Esc);
    assert_eq!(app.screen(), Screen::List);
}

fn old_layout_live() -> (App<Fake>, Flashes) {
    let mut holyiot = running();
    holyiot.board = crate::protocol::HOLYIOT.clone();
    holyiot.identity.image_start = 0x1000;
    live_dongle(Some(holyiot))
}

#[test]
fn a_live_holyiot_on_nordics_layout_converts_on_u() {
    let (mut app, flashes) = old_layout_live();
    let text = drawn_text(&mut app);
    assert!(
        text.contains("┌ SpareDongle 0.12.0, u new bootloader · p NuPhy · HOLYIOT ─"),
        "{text}"
    );
    assert!(app.handle(KeyCode::Char('u')).is_none());
    let text = board_text(&mut app);
    assert!(text.contains("Convert board AA to SpareDongle's"), "{text}");
    assert!(text.contains("keep it plugged in"), "{text}");
    assert!(text.contains("The dongle stops carrying"), "{text}");
    let Some(Outcome::Convert(conversion)) = app.handle(KeyCode::Char('y')) else {
        panic!("no conversion");
    };
    app.convert(*conversion, &mut |_| {});
    assert_eq!(flashes.borrow().converted, ["AA"]);
    app.poll();
    assert_eq!(app.screen(), Screen::List);
}

#[test]
fn a_refused_conversion_follows_the_board_into_nordics_bootloader() {
    let (mut app, flashes) = old_layout_live();
    flashes.borrow_mut().conversion = Some(crate::convert::Converted::Refused("NORDIC".into()));
    app.handle(KeyCode::Char('u'));
    let Some(Outcome::Convert(conversion)) = app.handle(KeyCode::Char('y')) else {
        panic!("no conversion");
    };
    app.convert(*conversion, &mut |_| {});
    app.poll();
    assert_eq!(app.screen(), Screen::Board);
    let text = board_text(&mut app);
    assert!(
        text.contains("The installer refused the conversion"),
        "{text}"
    );
    assert!(text.contains("enter converts it."), "{text}");
    assert!(!text.contains("not plugged in"), "{text}");
}

#[test]
fn a_conversion_that_cannot_be_planned_says_so_in_a_convert_box() {
    let (mut app, flashes) = old_layout_live();
    flashes.borrow_mut().no_installer = true;
    assert!(app.handle(KeyCode::Char('u')).is_none());
    let text = drawn_text(&mut app);
    assert!(text.contains("carries no holyiot-installer.uf2"), "{text}");
    assert!(text.contains("Convert"), "{text}");
    assert!(!text.contains("Update"), "{text}");
}
