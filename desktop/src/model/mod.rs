mod board;
mod dongle;
mod home;
mod pairing;
#[cfg(test)]
pub(crate) mod testing;

use std::time::Duration;

use diagclient::device::Refused;
use diagclient::protocol::{
    ADDR_LEN, DeviceAddr, DeviceKind, ErrorCode, HeardDevice, Protocol, SlotStatus, Status,
    StoredDevice, ZephyrBoard,
};
use spare_dongle_host::board::Kind;
use spare_dongle_host::seen::{Carried, Row};

use crate::text;
use board::{Listed, Need, again, board_rows, relisted};
use dongle::{Ask, Dongle};

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an event is applied as it comes, so none are stored"
)]
pub enum Event {
    Boards(Vec<Row>),
    /// The error's own text.
    ListFailed(String),
    AccessInstalled(Result<(), AccessFailure>),
    Progress(u8),
    /// The board being written answers under another serial.
    Renamed {
        from: String,
        to: String,
        /// Its conversion is done; a refused one leaves it to be converted yet.
        converted: bool,
    },
    Wrote {
        serial: String,
        outcome: Wrote,
    },
    Read {
        serial: String,
        reading: Reading,
    },
    ReadFailed {
        serial: String,
    },
    /// To `Pair` and to `PairWith`.
    PairAnswered(Result<(), Trouble>),
    SwitchAnswered(Result<(), Trouble>),
    ForgetAnswered(Result<(), Trouble>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindCounts {
    pub keyboards: usize,
    pub mice: usize,
}

impl KindCounts {
    pub fn of(devices: &[StoredDevice]) -> KindCounts {
        let count = |kind| devices.iter().filter(|d| d.kind == kind).count();
        KindCounts {
            keyboards: count(DeviceKind::Keyboard),
            mice: count(DeviceKind::Mouse),
        }
    }
}

/// One poll of the running dongle, the status read before the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub status: Status,
    pub shown: Vec<SlotStatus>,
    pub stored: Vec<StoredDevice>,
    /// How many devices are stored under each protocol the dongle does not run.
    pub elsewhere: Vec<(Protocol, KindCounts)>,
    pub heard: Vec<HeardDevice>,
    /// Under NuPhy, the dongle logged a keyboard as paired since the previous reading. False under
    /// the other protocols, where a paired device takes a new address.
    pub paired: bool,
}

/// Why the dongle did not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    ListFull,
    /// The error's own text, for "Show details".
    Refused(String),
    /// No answer came, so it may have been done all the same. Holds the error's own text too.
    Unanswered(String),
}

impl Trouble {
    pub fn of(error: &anyhow::Error) -> Trouble {
        let text = || format!("{error:#}");
        match error.downcast_ref::<Refused>().map(|r| r.code) {
            Some(Ok(ErrorCode::ListFull)) => Trouble::ListFull,
            Some(_) => Trouble::Refused(text()),
            None => Trouble::Unanswered(text()),
        }
    }

    pub fn refused(&self) -> bool {
        !matches!(self, Trouble::Unanswered(_))
    }

    pub fn details(&self) -> Option<&str> {
        match self {
            Trouble::ListFull => None,
            Trouble::Refused(text) | Trouble::Unanswered(text) => Some(text),
        }
    }
}

impl Reading {
    fn connected(&self, device: &StoredDevice) -> bool {
        device.slot.is_some_and(|slot| self.status.connected(slot))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccessFailure {
    /// No password was given, or not the right one.
    Refused,
    NoPkexec,
    /// The commands ran and failed.
    Failed {
        details: String,
    },
    /// It was allowed, and the board still can't be opened.
    NoEffect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrote {
    Done,
    /// It failed before it did anything to its board.
    NotBegun {
        details: String,
    },
    Failed(WriteFailure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteFailure {
    /// The board still runs what it ran.
    Unchanged {
        details: String,
    },
    BrokeOff {
        details: String,
    },
    /// A conversion after which the board did not come back.
    NotBack,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// By its serial, `None` for a board without one.
    Pick(Option<String>),
    Back,
    AllowAccess,
    ChooseBoard(ZephyrBoard),
    SetUp,
    AskUpdate,
    Update,
    Cancel,
    TryAgain,
    OpenHelp,
    ChooseConnection(Protocol),
    Continue,
    ConfirmSwitch,
    AddDevice,
    /// By its address: the list may have changed since the user saw it.
    PickHeard([u8; ADDR_LEN]),
    StartAgain,
    Done,
    /// By its address: the rows may have moved since the user saw them.
    AskForget(DeviceAddr),
    Forget,
    UseBluetooth,
    ChangeConnection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    InstallAccess,
    Write(Write),
    Pair {
        serial: String,
    },
    PairWith {
        serial: String,
        device: HeardDevice,
    },
    Switch {
        serial: String,
        to: Protocol,
    },
    Forget {
        serial: String,
        device: StoredDevice,
    },
}

/// How often the dongle is to be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Calm,
    Pairing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub serial: String,
    pub board: ZephyrBoard,
    pub bootloader: bool,
    pub convert: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    PlugIn,
    NotFoundHelp,
    Boards(Vec<BoardRow>),
    Access {
        /// The computer asks for the password, or installs what it allowed.
        installing: bool,
        failed: Option<AccessFailure>,
    },
    SetUp {
        boards: Vec<ZephyrBoard>,
        chosen: Option<ZephyrBoard>,
        convert: bool,
    },
    /// The app cannot use the dongle without the update.
    AskUpdate {
        convert: bool,
    },
    Writing {
        setup: bool,
        percent: u8,
        /// It began with a conversion of the board.
        convert: bool,
    },
    /// The thread that talks to boards ended, so nothing more can be done.
    Ended {
        /// It ended during a write.
        writing: bool,
    },
    WriteFailed {
        setup: bool,
        failure: WriteFailure,
        /// The board is plugged in, so trying again can reach it.
        present: bool,
    },
    UpdateApp,
    CantUse {
        details: String,
    },
    /// The boards cannot be listed; the app goes on trying.
    CantList {
        details: String,
    },
    Starting,
    Connection(ConnectionScreen),
    Switching {
        to: Protocol,
    },
    SwitchFailed {
        to: Protocol,
        /// `None` where the dongle took the request and did not come back.
        trouble: Option<Trouble>,
        /// The board is plugged in, so trying again can reach it.
        present: bool,
    },
    Pair(PairScreen),
    PairHelp(Protocol),
    TryIt {
        /// As the device gave it.
        name: Option<String>,
        kind: DeviceKind,
        another: bool,
    },
    Home(HomeScreen),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionScreen {
    pub running: Protocol,
    pub chosen: Protocol,
    /// The devices that stop working with the chosen connection.
    pub stops: Vec<String>,
    /// How many devices the running connection has.
    pub paired: KindCounts,
    /// How many devices each other connection has.
    pub elsewhere: Vec<(Protocol, KindCounts)>,
    pub first: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeScreen {
    pub rows: Vec<HomeRow>,
    pub connection: Protocol,
    /// The update on offer, and whether it converts the board.
    pub update: Option<bool>,
    pub dialog: Option<Dialog>,
    pub radio_failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairScreen {
    pub protocol: Protocol,
    pub stage: PairStage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairStage {
    Replaces {
        keyboard: String,
    },
    Opening,
    Looking {
        left: Duration,
        whole: Duration,
        heard: Vec<HeardDevice>,
        /// The time until the only device heard is picked by itself.
        sole: Option<Duration>,
    },
    Connecting {
        name: Option<String>,
        /// The user can start again: the dongle may wait for this device alone until its window
        /// ends.
        start_again: bool,
    },
    Type {
        name: Option<String>,
        digits: String,
    },
    Click {
        /// One per click, true for the right button.
        right: Vec<bool>,
        done: u8,
    },
    Stopped {
        why: Stopped,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stopped {
    TimeRanOut,
    Failed,
    ListFull,
    /// The error's own text, for "Show details".
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeRow {
    pub addr: DeviceAddr,
    pub name: String,
    pub kind: DeviceKind,
    pub connected: bool,
    /// The count, and whether the signal is weak.
    pub bars: Option<(u8, bool)>,
    /// The percent, and whether it is low.
    pub battery: Option<(u8, bool)>,
    pub charging: bool,
    /// The dongle was asked to forget it and has not answered.
    pub forgetting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    Update {
        convert: bool,
    },
    Forget {
        /// The device's.
        name: String,
        trouble: Option<Trouble>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardRow {
    pub serial: Option<String>,
    /// Each name the board may have, none for an unknown board.
    pub names: Vec<&'static str>,
    pub state: BoardState,
    /// Tells boards of one name apart.
    pub serial_end: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardState {
    Starting,
    Working,
    UpdateAvailable,
    NeedsSetup,
    NeedsAccess,
    CantUse,
}

/// Decides what the user sees and what goes to the boards.
pub struct Model {
    carried: Option<Carried>,
    /// `None` until the boards are first listed, and again after a write, which changes what its
    /// board runs.
    rows: Option<Vec<Listed>>,
    unlisted: Unlisted,
    at: At,
    not_found_help: bool,
    /// One rule opens every board on this computer.
    access: Access,
    pairs: Unanswered,
    switches: Unanswered,
    forgets: Unanswered,
}

/// The listings that failed since the boards were last listed.
#[derive(Default)]
struct Unlisted {
    times: u8,
    details: String,
}

/// This many failed listings in a row are told.
const FAILED_LISTS: u8 = 3;

/// How many requests of one kind are to be answered yet. The answers come in the requests' order,
/// so only the last is about what the user sees.
#[derive(Default)]
struct Unanswered(u32);

impl Unanswered {
    fn add(&mut self) {
        self.0 += 1;
    }

    fn last_answered(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 == 0
    }
}

/// How long a board may take to become accessible once access is installed.
const GRANT_LIMIT: Duration = Duration::from_secs(5);

enum Access {
    Unasked,
    Installing,
    /// The system applies it a moment later, so a board may still be listed without access.
    Installed {
        since: Duration,
    },
    Failed(AccessFailure),
}

impl Access {
    /// Whether it was granted so lately that a board may still lack it.
    fn settles(&self, now: Duration) -> bool {
        matches!(self, Access::Installed { since } if now.saturating_sub(*since) < GRANT_LIMIT)
    }
}

enum At {
    /// Nothing is picked: a single board is opened by itself.
    Open,
    /// The boards are listed for the user to pick one, also once a single one is left.
    List,
    Board(Picked),
    Writing(Writing),
    Failed(Writing, WriteFailure),
}

/// Kept while its board is missing, so no other board takes its place under the user's hands.
struct Picked {
    serial: Option<String>,
    answer: Option<Answer>,
    dongle: Dongle,
    /// In a row, up to now.
    failed_reads: u8,
}

/// The user's answer to what the picked board needs, dropped once it needs something else.
enum Answer {
    Board(ZephyrBoard),
    AskUpdate,
}

impl Picked {
    fn new(serial: Option<String>) -> Picked {
        Picked {
            serial,
            answer: None,
            dongle: Dongle::Unread { setup: false },
            failed_reads: 0,
        }
    }

    fn written(writing: Writing) -> Picked {
        Picked {
            dongle: Dongle::Unread {
                setup: writing.setup,
            },
            ..Picked::new(Some(writing.write.serial))
        }
    }

    /// The screen while the app can talk to the dongle.
    fn running(&self, update: Option<bool>, now: Duration) -> Screen {
        if self.failed_reads >= FAILED_READS {
            return Screen::CantUse {
                details: text::NO_ANSWER.into(),
            };
        }
        self.dongle.screen(update, true, now)
    }
}

/// A dongle that failed this many reads in a row does not answer.
const FAILED_READS: u8 = 3;

#[derive(Clone)]
struct Writing {
    write: Write,
    setup: bool,
    percent: u8,
    /// This try began with a conversion, which `write` no longer asks for once it is done.
    converts: bool,
    /// An earlier try left the board unusable, and it still was when this one began.
    broken: bool,
    /// The serial the user picked, which is theirs even if another of these serials is not.
    picked: String,
    /// The serials its board had before this one, over every try, the latest last. A HOLYIOT that ran
    /// SpareDongle is converted under another serial and can come back under the one it ran with.
    earlier: Vec<String>,
}

impl Writing {
    fn is_of(&self, serial: &str) -> bool {
        self.serials().any(|s| s == serial)
    }

    /// The picked one, then the others from the latest on.
    fn serials(&self) -> impl Iterator<Item = &String> {
        [&self.picked, &self.write.serial]
            .into_iter()
            .chain(self.earlier.iter().rev())
    }

    fn rename(&mut self, to: String) {
        let from = std::mem::replace(&mut self.write.serial, to);
        self.earlier.push(from);
        self.earlier.retain(|s| *s != self.write.serial);
    }
}

impl Model {
    pub fn new(carried: Option<Carried>) -> Model {
        Model {
            carried,
            rows: None,
            unlisted: Unlisted::default(),
            at: At::Open,
            not_found_help: false,
            access: Access::Unasked,
            pairs: Unanswered::default(),
            switches: Unanswered::default(),
            forgets: Unanswered::default(),
        }
    }

    pub fn apply(&mut self, event: Event, now: Duration) -> Vec<Request> {
        match event {
            Event::Boards(rows) => {
                self.unlisted = Unlisted::default();
                let before = self.rows.take().unwrap_or_default();
                self.rows = Some(relisted(before, rows, now));
                self.follow_rows(now);
            }
            Event::ListFailed(details) => {
                self.unlisted.times = self.unlisted.times.saturating_add(1);
                self.unlisted.details = details;
            }
            Event::AccessInstalled(result) => {
                self.access = match result {
                    Ok(()) => Access::Installed { since: now },
                    Err(failure) => Access::Failed(failure),
                };
            }
            Event::Progress(percent) => {
                if let At::Writing(writing) = &mut self.at {
                    writing.percent = percent;
                }
            }
            Event::Renamed {
                from,
                to,
                converted,
            } => {
                if let At::Writing(writing) | At::Failed(writing, _) = &mut self.at
                    && writing.write.serial == from
                {
                    writing.rename(to);
                    writing.write.convert &= !converted;
                }
            }
            Event::Wrote { serial, outcome } => self.wrote(&serial, outcome),
            Event::Read { serial, reading } => {
                if let Some(picked) = self.picked_as(&serial) {
                    picked.failed_reads = 0;
                    let ask = picked.dongle.read(reading, now);
                    return self.ask(ask);
                }
            }
            Event::ReadFailed { serial } => {
                if let Some(picked) = self.picked_as(&serial) {
                    picked.failed_reads = picked.failed_reads.saturating_add(1);
                }
            }
            Event::PairAnswered(answer) => {
                if self.pairs.last_answered()
                    && let At::Board(picked) = &mut self.at
                {
                    picked.dongle.pair_answered(answer);
                }
            }
            Event::SwitchAnswered(answer) => {
                if self.switches.last_answered()
                    && let At::Board(picked) = &mut self.at
                {
                    picked.dongle.switch_answered(answer);
                }
            }
            Event::ForgetAnswered(answer) => {
                if self.forgets.last_answered()
                    && let At::Board(picked) = &mut self.at
                {
                    picked.dongle.forget_answered(answer);
                }
            }
        }
        Vec::new()
    }

    pub fn act(&mut self, action: Action, now: Duration) -> Vec<Request> {
        match (action, self.screen(now)) {
            (Action::OpenHelp, Screen::PlugIn) => self.not_found_help = true,
            (Action::Back, Screen::NotFoundHelp) => self.not_found_help = false,
            (Action::Pick(serial), Screen::Boards(rows)) => {
                if rows.iter().any(|r| r.serial == serial) {
                    self.at = At::Board(Picked::new(serial));
                }
            }
            (Action::AllowAccess | Action::TryAgain, Screen::Access { .. }) => {
                return self.install_access();
            }
            (Action::ChooseBoard(board), Screen::SetUp { boards, .. })
                if boards.contains(&board) =>
            {
                self.answer(Some(Answer::Board(board)));
            }
            (
                Action::SetUp,
                Screen::SetUp {
                    chosen: Some(board),
                    convert,
                    ..
                },
            ) => return self.write(true, board, true, convert),
            (
                Action::AskUpdate,
                Screen::Home(HomeScreen {
                    update: Some(_),
                    dialog: None,
                    ..
                }),
            ) => self.answer(Some(Answer::AskUpdate)),
            (Action::Back, Screen::Home(HomeScreen { dialog: None, .. })) => self.back_to_list(),
            (
                Action::Update,
                Screen::AskUpdate { .. }
                | Screen::Home(HomeScreen {
                    dialog: Some(Dialog::Update { .. }),
                    ..
                }),
            ) => {
                if let Some(Need::Update {
                    board,
                    bootloader,
                    convert,
                    ..
                }) = self.need(now)
                {
                    return self.write(false, board, bootloader, convert);
                }
            }
            (
                Action::Back | Action::Cancel,
                Screen::Home(HomeScreen {
                    dialog: Some(Dialog::Update { .. }),
                    ..
                }),
            ) => self.answer(None),
            (
                _,
                Screen::Home(HomeScreen {
                    dialog: Some(Dialog::Update { .. }),
                    ..
                }),
            ) => {}
            (Action::TryAgain, Screen::SwitchFailed { present: false, .. }) => {}
            (
                action,
                Screen::Connection(_)
                | Screen::Switching { .. }
                | Screen::SwitchFailed { .. }
                | Screen::Pair(_)
                | Screen::PairHelp(_)
                | Screen::TryIt { .. }
                | Screen::Home(_),
            ) => {
                if let At::Board(picked) = &mut self.at {
                    let ask = picked.dongle.act(action, now);
                    return self.ask(ask);
                }
            }
            (Action::TryAgain, Screen::WriteFailed { .. }) => return self.write_again(),
            (Action::Back | Action::Cancel, Screen::WriteFailed { .. }) => self.leave_failure(),
            // The list is what Back leads to, also while the picked board is missing from it.
            (Action::Back, Screen::Boards(_)) => {}
            (_, Screen::CantList { .. }) => {}
            (Action::Back, _) => self.back_to_list(),
            _ => {}
        }
        Vec::new()
    }

    pub fn screen(&self, now: Duration) -> Screen {
        match self.screen_as_listed(now) {
            screen @ (Screen::Writing { .. } | Screen::Switching { .. }) => screen,
            _ if self.unlisted.times >= FAILED_LISTS => Screen::CantList {
                details: self.unlisted.details.clone(),
            },
            screen => screen,
        }
    }

    /// The screen by the boards last listed.
    fn screen_as_listed(&self, now: Duration) -> Screen {
        let picked = match &self.at {
            At::Writing(writing) => {
                return Screen::Writing {
                    setup: writing.setup,
                    percent: writing.percent,
                    convert: writing.converts,
                };
            }
            At::Failed(writing, failure) => {
                return Screen::WriteFailed {
                    setup: writing.setup,
                    failure: failure.clone(),
                    present: self.reachable(writing, failure),
                };
            }
            At::Open | At::List => return self.unopened(now),
            At::Board(picked) => picked,
        };
        if picked.dongle.switches() {
            let present = self.row(picked.serial.as_deref()).is_some();
            return picked.dongle.screen(None, present, now);
        }
        let Some(listed) = self.row(picked.serial.as_deref()) else {
            return self.unopened(now);
        };
        match Need::of(listed, self.carried.as_ref(), now) {
            Need::Time => Screen::Starting,
            Need::Access if self.access.settles(now) => Screen::Starting,
            Need::Access => Screen::Access {
                installing: matches!(self.access, Access::Installing),
                failed: match &self.access {
                    Access::Failed(failure) => Some(failure.clone()),
                    Access::Installed { .. } => Some(AccessFailure::NoEffect),
                    Access::Unasked | Access::Installing => None,
                },
            },
            Need::SetUp { boards, convert } => Screen::SetUp {
                chosen: match boards.as_slice() {
                    [only] => Some(only.clone()),
                    _ => match &picked.answer {
                        Some(Answer::Board(board)) => Some(board.clone()),
                        _ => None,
                    },
                },
                boards,
                convert,
            },
            Need::Update {
                convert,
                optional: false,
                ..
            } => Screen::AskUpdate { convert },
            Need::Update { convert, .. } => {
                let mut screen = picked.running(Some(convert), now);
                if let Screen::Home(HomeScreen { dialog, .. }) = &mut screen
                    && self.asking_update()
                {
                    *dialog = Some(Dialog::Update { convert });
                }
                screen
            }
            Need::NewerApp => Screen::UpdateApp,
            Need::CantUse { details } => Screen::CantUse { details },
            Need::Nothing => picked.running(None, now),
        }
    }

    /// The dongle to read on every poll: the picked one, while the app can talk to it.
    pub fn followed(&self) -> Option<&str> {
        self.picked_row()
            .map(|listed| &listed.row)
            .filter(|row| row.opens())
            .and_then(|row| row.found.serial.as_deref())
    }

    /// Whether Back leads to another screen.
    pub fn goes_back(&self, now: Duration) -> bool {
        match self.screen(now) {
            Screen::PlugIn
            | Screen::Boards(_)
            | Screen::Writing { .. }
            | Screen::Ended { .. }
            | Screen::CantList { .. }
            | Screen::Switching { .. } => false,
            Screen::NotFoundHelp
            | Screen::WriteFailed { .. }
            | Screen::Connection(_)
            | Screen::SwitchFailed { .. }
            | Screen::Pair(_)
            | Screen::PairHelp(_)
            | Screen::TryIt { .. }
            | Screen::Home(HomeScreen {
                dialog: Some(_), ..
            }) => true,
            Screen::Access { .. }
            | Screen::SetUp { .. }
            | Screen::AskUpdate { .. }
            | Screen::UpdateApp
            | Screen::CantUse { .. }
            | Screen::Starting
            | Screen::Home(HomeScreen { dialog: None, .. }) => self.has_list(),
        }
    }

    pub fn worker_pace(&self) -> Pace {
        match &self.at {
            At::Board(picked) if picked.dongle.pairs() => Pace::Pairing,
            _ => Pace::Calm,
        }
    }

    /// The screen while no picked board is there to show.
    fn unopened(&self, now: Duration) -> Screen {
        match self.rows.as_deref() {
            None => Screen::Starting,
            Some([]) if self.not_found_help => Screen::NotFoundHelp,
            Some([]) => Screen::PlugIn,
            Some(rows) => Screen::Boards(board_rows(rows, self.carried.as_ref(), now)),
        }
    }

    fn row(&self, serial: Option<&str>) -> Option<&Listed> {
        let rows = self.rows.as_ref()?;
        rows.iter()
            .find(|l| l.row.found.serial.as_deref() == serial)
    }

    fn picked_row(&self) -> Option<&Listed> {
        match &self.at {
            At::Board(picked) => self.row(picked.serial.as_deref()),
            _ => None,
        }
    }

    /// The picked board, if it is the one read under `serial`.
    fn picked_as(&mut self, serial: &str) -> Option<&mut Picked> {
        if self.followed() != Some(serial) {
            return None;
        }
        match &mut self.at {
            At::Board(picked) => Some(picked),
            _ => None,
        }
    }

    fn ask(&mut self, ask: Option<Ask>) -> Vec<Request> {
        let (
            Some(ask),
            At::Board(Picked {
                serial: Some(serial),
                ..
            }),
        ) = (ask, &self.at)
        else {
            return Vec::new();
        };
        let serial = serial.clone();
        let request = match ask {
            Ask::Pair => {
                self.pairs.add();
                Request::Pair { serial }
            }
            Ask::PairWith(device) => {
                self.pairs.add();
                Request::PairWith { serial, device }
            }
            Ask::Switch(to) => {
                self.switches.add();
                Request::Switch { serial, to }
            }
            Ask::Forget(device) => {
                self.forgets.add();
                Request::Forget { serial, device }
            }
        };
        vec![request]
    }

    fn need(&self, now: Duration) -> Option<Need> {
        self.picked_row()
            .map(|listed| Need::of(listed, self.carried.as_ref(), now))
    }

    /// The row of the board written, under the first of its serials that is listed.
    fn row_of(&self, writing: &Writing) -> Option<&Listed> {
        writing.serials().find_map(|s| self.row(Some(s)))
    }

    /// Before the boards are listed again after a write, its board counts as there unless it did
    /// not come back.
    fn reachable(&self, writing: &Writing, failure: &WriteFailure) -> bool {
        match self.rows {
            None => *failure != WriteFailure::NotBack,
            Some(_) => self.row_of(writing).is_some(),
        }
    }

    fn follow_rows(&mut self, now: Duration) {
        let Some(rows) = &self.rows else { return };
        if !rows.is_empty() {
            self.not_found_help = false;
        }
        match (&self.at, rows.as_slice()) {
            (At::Open, [only]) => {
                self.at = At::Board(Picked::new(only.row.found.serial.clone()));
            }
            (At::Open, [_, _, ..]) => self.at = At::List,
            (At::List, []) => self.at = At::Open,
            _ => {}
        }
        let need = self.need(now);
        let runs = self.followed().is_some();
        if let At::Board(picked) = &mut self.at {
            if !runs {
                picked.dongle.lost();
                picked.failed_reads = 0;
            }
            let answers = match (&picked.answer, need) {
                (Some(Answer::Board(board)), Some(Need::SetUp { boards, .. })) => {
                    boards.contains(board)
                }
                (Some(Answer::AskUpdate), Some(Need::Update { optional, .. })) => optional,
                _ => false,
            };
            if !answers {
                picked.answer = None;
            }
        }
    }

    fn has_list(&self) -> bool {
        matches!(self.at, At::Board(_)) && self.rows.as_ref().is_some_and(|r| r.len() > 1)
    }

    fn back_to_list(&mut self) {
        if self.has_list() {
            self.at = At::List;
        }
    }

    fn install_access(&mut self) -> Vec<Request> {
        if let Access::Installing = self.access {
            return Vec::new();
        }
        self.access = Access::Installing;
        vec![Request::InstallAccess]
    }

    fn asking_update(&self) -> bool {
        matches!(&self.at, At::Board(picked) if matches!(picked.answer, Some(Answer::AskUpdate)))
    }

    fn answer(&mut self, answer: Option<Answer>) {
        if let At::Board(picked) = &mut self.at {
            picked.answer = answer;
        }
    }

    fn write(
        &mut self,
        setup: bool,
        board: ZephyrBoard,
        bootloader: bool,
        convert: bool,
    ) -> Vec<Request> {
        let At::Board(Picked {
            serial: Some(serial),
            ..
        }) = &self.at
        else {
            return Vec::new();
        };
        let write = Write {
            serial: serial.clone(),
            board,
            bootloader,
            convert,
        };
        self.start(Writing {
            picked: serial.clone(),
            converts: write.convert,
            write,
            setup,
            percent: 0,
            broken: false,
            earlier: Vec::new(),
        })
    }

    fn start(&mut self, mut writing: Writing) -> Vec<Request> {
        writing.percent = 0;
        writing.converts = writing.write.convert;
        let request = Request::Write(writing.write.clone());
        self.at = At::Writing(writing);
        vec![request]
    }

    fn wrote(&mut self, serial: &str, outcome: Wrote) {
        self.at = match std::mem::replace(&mut self.at, At::Open) {
            At::Writing(writing) if writing.is_of(serial) => {
                self.rows = None;
                match outcome {
                    Wrote::Done => At::Board(Picked::written(writing)),
                    Wrote::NotBegun { details } => {
                        let failure = if writing.broken {
                            WriteFailure::BrokeOff { details }
                        } else {
                            WriteFailure::Unchanged { details }
                        };
                        At::Failed(writing, failure)
                    }
                    Wrote::Failed(failure) => At::Failed(writing, failure),
                }
            }
            other => other,
        };
    }

    fn write_again(&mut self) -> Vec<Request> {
        let At::Failed(writing, failure) = &self.at else {
            return Vec::new();
        };
        if !self.reachable(writing, failure) {
            return Vec::new();
        }
        let mut tried = writing.clone();
        tried.broken = !matches!(failure, WriteFailure::Unchanged { .. });
        if let Some(Listed { row, .. }) = self.row_of(writing) {
            tried.broken &= row.found.kind != Kind::Dongle;
            if let Some(serial) = &row.found.serial {
                tried.rename(serial.clone());
            }
            tried.write = again(tried.write, row);
        }
        self.start(tried)
    }

    fn leave_failure(&mut self) {
        if let At::Failed(writing, _) = &self.at {
            let listed = self.row_of(writing);
            let serial = listed.and_then(|l| l.row.found.serial.clone());
            let serial = serial.unwrap_or_else(|| writing.write.serial.clone());
            self.at = At::Board(Picked::new(Some(serial)));
        }
    }
}
