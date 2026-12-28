use std::time::Duration;

use diagclient::protocol::ZephyrBoard;
use spare_dongle_host::board::{self, Runs, Shown, Which};
use spare_dongle_host::convert::convertible;
use spare_dongle_host::flashing::{BoardChoice, board_choice};
use spare_dongle_host::seen::{Carried, Row, Seen, Standing, bootloader_behind, standing};

use super::{BoardRow, BoardState, Write};

const NO_FIRMWARE: &str = "this build carries no firmware";
const NO_SERIAL: &str =
    "the board reports no USB serial number, so it can't be followed through a restart";
const UNREAD: &str = "the dongle's reply does not read";

/// What a board needs before it can be used, or to be up to date.
pub(super) enum Need {
    /// To be read again, or let in by udev.
    Time,
    Access,
    SetUp {
        /// Several where only the user can tell which one it is.
        boards: Vec<ZephyrBoard>,
        convert: bool,
    },
    Update {
        board: ZephyrBoard,
        bootloader: bool,
        convert: bool,
        /// The app can talk to the dongle without it.
        optional: bool,
    },
    NewerApp,
    /// Nothing the app can do helps.
    CantUse {
        details: String,
    },
    Nothing,
}

impl Need {
    pub(super) fn of(listed: &Listed, carried: Option<&Carried>, now: Duration) -> Need {
        let row = &listed.row;
        if !row.settled() {
            return Need::Time;
        }
        let standing = standing(&row.seen, carried);
        match standing {
            Standing::CantReach if !listed.access_overdue(now) => Need::Time,
            Standing::CantReach => Need::Access,
            Standing::NoSerial => cant_use(NO_SERIAL),
            Standing::ToolBehind => Need::NewerApp,
            Standing::CantTell => cant_use(match &row.seen {
                Seen::Runs(Runs::Loader {
                    shown: Shown::Unnamed(why),
                    ..
                }) => why.reason(),
                _ => UNREAD,
            }),
            Standing::Current | Standing::Ahead => Need::Nothing,
            Standing::SetUp
            | Standing::Convert
            | Standing::Behind(_)
            | Standing::TooOld(_)
            | Standing::Unknown => match carried {
                Some(carried) => firmware(row, carried, standing == Standing::Convert),
                None => no_update(row, NO_FIRMWARE),
            },
        }
    }

    fn state(&self) -> BoardState {
        match self {
            Need::Time => BoardState::Starting,
            Need::Nothing => BoardState::Working,
            Need::Access => BoardState::NeedsAccess,
            Need::SetUp { .. } => BoardState::NeedsSetup,
            Need::Update { .. } => BoardState::UpdateAvailable,
            Need::NewerApp | Need::CantUse { .. } => BoardState::CantUse,
        }
    }
}

fn cant_use(details: impl Into<String>) -> Need {
    Need::CantUse {
        details: details.into(),
    }
}

/// For a board this build has nothing for: a dongle the app can talk to works without.
fn no_update(row: &Row, details: impl Into<String>) -> Need {
    if row.opens() {
        Need::Nothing
    } else {
        cant_use(details)
    }
}

fn firmware(row: &Row, carried: &Carried, convert: bool) -> Need {
    if let Seen::Dongle {
        board, identity, ..
    } = &row.seen
    {
        if board::name(board).is_none() {
            return no_update(row, format!("{NO_FIRMWARE} for {board}"));
        }
        return Need::Update {
            board: board.clone(),
            bootloader: convert || bootloader_behind(identity.as_ref(), carried),
            convert,
            optional: row.opens(),
        };
    }
    let which = row.seen.runs().map_or(Which::Unknown, |r| r.which());
    match board_choice(&which, None) {
        Ok(BoardChoice::Use(board)) => Need::SetUp {
            boards: vec![board],
            convert,
        },
        Ok(BoardChoice::Ask(boards)) => Need::SetUp { boards, convert },
        Err(e) => cant_use(e.to_string()),
    }
}

/// `write` for another try on the board `row` shows, which an attempt that failed late may have
/// left converted.
pub(super) fn again(write: Write, row: &Row) -> Write {
    let converted = match row.seen.runs() {
        None | Some(Runs::Unread) => false,
        Some(runs) => !convertible(&runs),
    };
    Write {
        convert: write.convert && !converted,
        ..write
    }
}

/// How long udev may take to grant access to a node that just appeared.
const ACCESS_WAIT: Duration = Duration::from_secs(2);

pub(super) struct Listed {
    pub(super) row: Row,
    no_access_since: Option<Duration>,
}

impl Listed {
    fn access_overdue(&self, now: Duration) -> bool {
        self.no_access_since
            .is_some_and(|since| now.saturating_sub(since) >= ACCESS_WAIT)
    }
}

/// A board found on another node waits for access anew.
pub(super) fn relisted(before: Vec<Listed>, rows: Vec<Row>, now: Duration) -> Vec<Listed> {
    rows.into_iter()
        .map(|row| {
            let since = before
                .iter()
                .find(|l| l.row.found == row.found)
                .and_then(|l| l.no_access_since);
            Listed {
                no_access_since: (row.seen == Seen::NoAccess).then(|| since.unwrap_or(now)),
                row,
            }
        })
        .collect()
}

pub(super) fn board_rows(
    rows: &[Listed],
    carried: Option<&Carried>,
    now: Duration,
) -> Vec<BoardRow> {
    let names: Vec<_> = rows.iter().map(|l| l.row.names()).collect();
    rows.iter()
        .zip(&names)
        .map(|(listed, named)| {
            let shared = names.iter().filter(|n| *n == named).count() > 1;
            let serial = listed.row.found.serial.clone();
            BoardRow {
                serial_end: serial.as_deref().filter(|_| shared).map(end_of),
                serial,
                names: named.clone(),
                state: Need::of(listed, carried, now).state(),
            }
        })
        .collect()
}

fn end_of(serial: &str) -> String {
    let skipped = serial.chars().count().saturating_sub(4);
    serial.chars().skip(skipped).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use diagclient::protocol::{
        Bootloader, HOLYIOT, PRO_MICRO, Protocol, SUPER52840, ZephyrBoard, zephyr_board,
    };
    use spare_dongle_host::board::{Found, Kind, Shown, Unnamed};
    use spare_dongle_host::seen::testing::{NEWER, OLDER, spare_dongle, unread};
    use spare_dongle_host::seen::{Row, Seen, Speaks, refreshed};

    use super::super::testing::*;
    use super::super::*;

    const OLD_BOOTLOADER: Bootloader = Bootloader::Adafruit(Some([0, 9, 2]));

    fn fork(serial: &str, board: &ZephyrBoard) -> Row {
        waiting(serial, Shown::Fork(board.clone()))
    }

    fn no_access(serial: &str) -> Row {
        row(Some(serial), Kind::Dongle, Seen::NoAccess)
    }

    fn old_layout_holyiot(serial: &str, speaks: Speaks) -> Row {
        let mut identity = identity([0, 14, 0], Bootloader::Nordic);
        identity.image_start = 0x1000;
        let seen = spare_dongle(&HOLYIOT, Some(identity), speaks);
        row(Some(serial), Kind::Dongle, seen)
    }

    fn written(requests: Vec<Request>) -> Write {
        match <[Request; 1]>::try_from(requests) {
            Ok([Request::Write(write)]) => write,
            other => panic!("not one write: {other:?}"),
        }
    }

    fn fail(m: &mut Model, serial: &str, failure: WriteFailure) {
        end(m, serial, Wrote::Failed(failure));
    }

    fn failed(failure: WriteFailure, setup: bool, present: bool) -> Screen {
        Screen::WriteFailed {
            setup,
            failure,
            present,
        }
    }

    fn renamed(m: &mut Model, from: &str, to: &str, converted: bool) {
        let (from, to) = (from.into(), to.into());
        let event = Event::Renamed {
            from,
            to,
            converted,
        };
        assert_eq!(m.apply(event, T0), []);
    }

    fn broke_off() -> WriteFailure {
        WriteFailure::BrokeOff {
            details: "the upload broke off".into(),
        }
    }

    fn unchanged() -> WriteFailure {
        WriteFailure::Unchanged {
            details: "refused".into(),
        }
    }

    fn listed(m: &Model) -> Vec<BoardRow> {
        match m.screen(T0) {
            Screen::Boards(rows) => rows,
            other => panic!("not the list: {other:?}"),
        }
    }

    fn details(m: &Model) -> String {
        match m.screen(T0) {
            Screen::CantUse { details } => details,
            other => panic!("not refused: {other:?}"),
        }
    }

    fn needs_update(convert: bool) -> Screen {
        Screen::AskUpdate { convert }
    }

    fn asks_update(convert: bool) -> Screen {
        match home(Some(convert)) {
            Screen::Home(screen) => Screen::Home(HomeScreen {
                dialog: Some(Dialog::Update { convert }),
                ..screen
            }),
            other => other,
        }
    }

    fn which_board() -> Screen {
        Screen::SetUp {
            boards: vec![PRO_MICRO.clone(), SUPER52840.clone()],
            chosen: None,
            convert: false,
        }
    }

    fn set_up_as(board: &ZephyrBoard, convert: bool) -> Screen {
        Screen::SetUp {
            boards: vec![board.clone()],
            chosen: Some(board.clone()),
            convert,
        }
    }

    fn setting_up(serial: &str) -> (Model, Write) {
        let mut m = showing([stock(serial)]);
        m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
        let write = written(m.act(Action::SetUp, T0));
        (m, write)
    }

    #[test]
    fn no_board_asks_to_plug_one_in() {
        assert_eq!(showing([]).screen(T0), Screen::PlugIn);
    }

    #[test]
    fn nothing_is_asked_before_the_boards_are_known() {
        assert_eq!(model().screen(T0), Screen::Starting);
    }

    #[test]
    fn the_help_page_leaves_by_itself_once_a_board_is_found() {
        let mut m = showing([]);
        m.act(Action::OpenHelp, T0);
        list(&mut m, []);
        assert_eq!(m.screen(T0), Screen::NotFoundHelp);
        m.act(Action::Back, T0);
        assert_eq!(m.screen(T0), Screen::PlugIn);
        m.act(Action::OpenHelp, T0);
        list(&mut m, [current("A")]);
        assert_eq!(m.screen(T0), HOME);
        list(&mut m, []);
        assert_eq!(m.screen(T0), Screen::PlugIn);
    }

    #[test]
    fn one_board_is_opened_by_itself() {
        let m = showing([current("A")]);
        assert_eq!(m.screen(T0), HOME);
        assert_eq!(m.followed(), Some("A"));
    }

    #[test]
    fn two_boards_are_listed_until_one_is_picked() {
        let mut m = showing([current("A"), stock("B")]);
        assert_eq!(
            listed(&m),
            [
                BoardRow {
                    serial: Some("A".into()),
                    names: vec!["Pro Micro"],
                    state: BoardState::Working,
                    serial_end: None,
                },
                BoardRow {
                    serial: Some("B".into()),
                    names: vec!["Pro Micro", "Super52840"],
                    state: BoardState::NeedsSetup,
                    serial_end: None,
                },
            ]
        );
        assert_eq!(m.followed(), None);
        pick(&mut m, "C");
        assert_eq!(listed(&m).len(), 2);
        pick(&mut m, "B");
        assert_eq!(m.screen(T0), which_board());
        m.act(Action::Back, T0);
        assert_eq!(listed(&m).len(), 2);
        pick(&mut m, "A");
        assert_eq!(m.screen(T0), HOME);
    }

    #[test]
    fn the_list_shows_what_each_board_needs() {
        let kind = || Kind::Dongle;
        let m = showing([
            current("A"),
            behind("B"),
            stock("C"),
            row(None, kind(), Seen::NoSerial),
            dongle("F", None, OLDER),
            old_layout_holyiot("G", OURS),
            waiting("H", Shown::Nordic),
            dongle("I", None, NEWER),
            row(Some("J"), kind(), unread()),
        ]);
        let states: Vec<_> = listed(&m).into_iter().map(|r| r.state).collect();
        assert_eq!(
            states,
            [
                BoardState::Working,
                BoardState::UpdateAvailable,
                BoardState::NeedsSetup,
                BoardState::CantUse,
                BoardState::UpdateAvailable,
                BoardState::UpdateAvailable,
                BoardState::NeedsSetup,
                BoardState::CantUse,
                BoardState::Starting,
            ]
        );
    }

    #[test]
    fn a_second_board_does_not_move_the_picked_one() {
        let mut m = model();
        m.apply(Event::Boards(vec![stock("A")]), T0);
        m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
        m.apply(Event::Boards(vec![stock("B"), stock("A")]), T0);
        let w = written(m.act(Action::SetUp, T0));
        assert_eq!((w.serial.as_str(), &w.board), ("A", &SUPER52840));
        m.apply(Event::Boards(vec![stock("B")]), T0);
        assert!(matches!(m.screen(T0), Screen::Writing { setup: true, .. }));
    }

    #[test]
    fn the_board_chosen_for_one_is_not_kept_for_another() {
        let mut m = showing([stock("A"), stock("B")]);
        pick(&mut m, "A");
        m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
        m.act(Action::Back, T0);
        pick(&mut m, "B");
        assert_eq!(m.screen(T0), which_board());
        assert_eq!(m.act(Action::SetUp, T0), []);
    }

    #[test]
    fn a_board_pulled_out_leads_to_plug_in_and_back() {
        for (row, screen) in [
            (current("A"), HOME),
            (stock("A"), which_board()),
            (no_access("A"), Screen::Starting),
            (dongle("A", None, NEWER), Screen::UpdateApp),
            (dongle("A", None, OLDER), needs_update(false)),
        ] {
            let mut m = showing([row.clone()]);
            m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
            list(&mut m, []);
            assert_eq!(m.screen(T0), Screen::PlugIn);
            assert_eq!(m.followed(), None);
            for action in [Action::SetUp, Action::Update, Action::TryAgain] {
                assert_eq!(m.act(action, T0), []);
            }
            list(&mut m, [row]);
            assert_eq!(m.screen(T0), screen);
        }
    }

    #[test]
    fn boards_of_one_model_show_the_end_of_their_serials() {
        let m = showing([
            current("E6614C311B7A8F21"),
            current("E6614C311B7A9C04"),
            fork("E6614C311B7AFFFF", &HOLYIOT),
        ]);
        let ends: Vec<_> = listed(&m).into_iter().map(|r| r.serial_end).collect();
        assert_eq!(ends, [Some("8F21".into()), Some("9C04".into()), None]);
    }

    #[test]
    fn a_stock_bootloader_asks_which_board() {
        let mut m = showing([stock("A")]);
        assert_eq!(m.screen(T0), which_board());
        assert_eq!(m.act(Action::SetUp, T0), []);
        m.act(Action::ChooseBoard(HOLYIOT.clone()), T0);
        assert_eq!(m.screen(T0), which_board());
        m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
        m.act(Action::ChooseBoard(PRO_MICRO.clone()), T0);
        assert_eq!(written(m.act(Action::SetUp, T0)).board, PRO_MICRO);
    }

    #[test]
    fn a_named_bootloader_skips_the_question_but_waits_for_set_up() {
        let mut m = showing([fork("A", &SUPER52840)]);
        assert_eq!(m.screen(T0), set_up_as(&SUPER52840, false));
        m.act(Action::ChooseBoard(PRO_MICRO.clone()), T0);
        assert_eq!(written(m.act(Action::SetUp, T0)).board, SUPER52840);
    }

    #[test]
    fn a_board_that_turns_out_to_be_named_is_not_written_as_the_one_chosen() {
        let mut m = showing([stock("A")]);
        m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
        list(&mut m, [fork("A", &PRO_MICRO)]);
        assert_eq!(written(m.act(Action::SetUp, T0)).board, PRO_MICRO);
    }

    #[test]
    fn a_board_is_written_only_after_set_up() {
        let mut m = showing([stock("A")]);
        for action in [
            Action::ChooseBoard(SUPER52840.clone()),
            Action::AskUpdate,
            Action::Update,
            Action::TryAgain,
            Action::AllowAccess,
            Action::Pick(Some("A".into())),
        ] {
            assert_eq!(m.act(action, T0), []);
        }
        assert_eq!(
            m.act(Action::SetUp, T0),
            [Request::Write(Write {
                serial: "A".into(),
                board: SUPER52840.clone(),
                bootloader: true,
                convert: false,
            })]
        );
    }

    #[test]
    fn set_up_pressed_twice_writes_once() {
        let (mut m, _) = setting_up("A");
        for action in [
            Action::SetUp,
            Action::Update,
            Action::Back,
            Action::Cancel,
            Action::TryAgain,
            Action::Pick(Some("A".into())),
        ] {
            assert_eq!(m.act(action, T0), []);
        }
        m.apply(Event::Progress(40), T0);
        let writing = Screen::Writing {
            setup: true,
            percent: 40,
            convert: false,
        };
        assert_eq!(m.screen(T0), writing);
    }

    #[test]
    fn set_up_pressed_again_as_the_write_ends_writes_nothing() {
        let (mut m, _) = setting_up("A");
        end(&mut m, "A", Wrote::Done);
        assert_eq!(m.screen(T0), Screen::Starting);
        assert_eq!(m.act(Action::SetUp, T0), []);
        list(&mut m, [current("B"), current("A")]);
        assert_eq!(m.screen(T0), first_connection(Protocol::Bluetooth));
        assert_eq!(m.followed(), Some("A"));
    }

    #[test]
    fn a_new_holyiot_is_converted_by_set_up() {
        let mut m = showing([waiting("A", Shown::Nordic)]);
        assert_eq!(m.screen(T0), set_up_as(&HOLYIOT, true));
        assert_eq!(
            written(m.act(Action::SetUp, T0)),
            Write {
                serial: "A".into(),
                board: HOLYIOT.clone(),
                bootloader: true,
                convert: true,
            }
        );
    }

    #[test]
    fn a_conversion_is_told_until_the_firmware_after_it_is_written() {
        let converting = |percent, convert| Screen::Writing {
            setup: true,
            percent,
            convert,
        };
        let mut m = showing([waiting("NORDIC", Shown::Nordic)]);
        m.act(Action::SetUp, T0);
        assert_eq!(m.screen(T0), converting(0, true));
        renamed(&mut m, "NORDIC", "NEW", true);
        m.apply(Event::Progress(60), T0);
        assert_eq!(m.screen(T0), converting(60, true));

        fail(&mut m, "NORDIC", broke_off());
        list(&mut m, [fork("NEW", &HOLYIOT)]);
        m.act(Action::TryAgain, T0);
        assert_eq!(m.screen(T0), converting(0, false));
    }

    #[test]
    fn a_running_old_layout_holyiot_is_converted_by_update() {
        let write = Write {
            serial: "A".into(),
            board: HOLYIOT.clone(),
            bootloader: true,
            convert: true,
        };
        let mut m = showing([old_layout_holyiot("A", OURS)]);
        assert_eq!(m.screen(T0), home(Some(true)));
        assert_eq!(m.act(Action::Update, T0), []);
        m.act(Action::AskUpdate, T0);
        assert_eq!(m.screen(T0), asks_update(true));
        assert_eq!(written(m.act(Action::Update, T0)), write);

        let mut m = showing([old_layout_holyiot("A", OLDER)]);
        assert_eq!(m.screen(T0), needs_update(true));
        assert_eq!(written(m.act(Action::Update, T0)), write);
    }

    #[test]
    fn an_update_from_home_asks_first_and_can_be_canceled() {
        let mut m = showing([behind("A")]);
        let home = home(Some(false));
        assert_eq!(m.screen(T0), home);
        for leave in [Action::Cancel, Action::Back] {
            m.act(Action::AskUpdate, T0);
            assert_eq!(m.screen(T0), asks_update(false));
            m.act(leave, T0);
            assert_eq!(m.screen(T0), home);
        }
        m.act(Action::AskUpdate, T0);
        let write = written(m.act(Action::Update, T0));
        assert_eq!(
            write,
            Write {
                serial: "A".into(),
                board: PRO_MICRO.clone(),
                bootloader: false,
                convert: false,
            }
        );
        let writing = Screen::Writing {
            setup: false,
            percent: 0,
            convert: false,
        };
        assert_eq!(m.screen(T0), writing);
        end(&mut m, "A", Wrote::Done);
        list(&mut m, [current("A")]);
        assert_eq!(m.screen(T0), HOME);
    }

    #[test]
    fn nothing_behind_the_update_question_can_be_pressed() {
        let mut m = showing([behind("A")]);
        m.act(Action::AskUpdate, T0);
        for action in [
            Action::AddDevice,
            Action::ChangeConnection,
            Action::Forget,
            Action::AskUpdate,
        ] {
            assert_eq!(m.act(action, T0), []);
            assert_eq!(m.screen(T0), asks_update(false));
        }
    }

    #[test]
    fn home_goes_on_behind_the_update_question() {
        let mut m = showing([behind("A")]);
        m.act(Action::AskUpdate, T0);
        let connected = [(keys(), true)];
        read(&mut m, reading(Protocol::Bluetooth, CLOSED, &connected));
        assert!(matches!(
            m.screen(T0),
            Screen::Home(HomeScreen { rows, dialog: Some(Dialog::Update { .. }), .. }) if rows.len() == 1
        ));
    }

    #[test]
    fn firmware_too_old_to_talk_to_asks_to_update() {
        for firmware in [[0, 12, 0], [0, 15, 0]] {
            let old = dongle("A", Some(identity(firmware, PINNED)), OLDER);
            let mut m = showing([old]);
            assert_eq!(m.screen(T0), needs_update(false));
            assert_eq!(m.followed(), None);
            assert!(!written(m.act(Action::Update, T0)).bootloader);
        }
    }

    #[test]
    fn its_bootloader_is_written_too_when_behind() {
        for (known, speaks) in [
            (Some(identity([0, 12, 0], OLD_BOOTLOADER)), OLDER),
            (Some(identity([0, 15, 0], OLD_BOOTLOADER)), OLDER),
            (None, OLDER),
            (Some(identity([0, 14, 0], OLD_BOOTLOADER)), OURS),
            (Some(identity([0, 15, 0], OLD_BOOTLOADER)), OURS),
        ] {
            let mut m = showing([dongle("A", known, speaks)]);
            m.act(Action::AskUpdate, T0);
            assert!(written(m.act(Action::Update, T0)).bootloader, "{known:?}");
        }
    }

    #[test]
    fn newer_firmware_it_can_talk_to_changes_nothing() {
        let newer = dongle("A", Some(identity([0, 16, 0], OLD_BOOTLOADER)), OURS);
        let mut m = showing([newer]);
        assert_eq!(m.screen(T0), HOME);
        m.act(Action::AskUpdate, T0);
        assert_eq!(m.act(Action::Update, T0), []);
        assert_eq!(m.screen(T0), HOME);
    }

    #[test]
    fn newer_firmware_it_cannot_talk_to_asks_to_update_the_app() {
        let newer = dongle("A", Some(identity([0, 16, 0], PINNED)), NEWER);
        for row in [newer, waiting("A", Shown::Unnamed(Unnamed::NewerFork))] {
            let mut m = showing([row]);
            assert_eq!(m.screen(T0), Screen::UpdateApp);
            assert_eq!(m.followed(), None);
            assert_eq!(m.act(Action::Update, T0), []);
            assert_eq!(m.act(Action::SetUp, T0), []);
        }
    }

    #[test]
    fn an_unread_dongle_is_starting_before_it_cannot_be_used() {
        let found = Found {
            serial: Some("A".into()),
            kind: Kind::Dongle,
        };
        let mut m = model();
        let mut rows = vec![];
        for _ in 0..3 {
            rows = refreshed(rows, vec![found.clone()], |_| unread());
            list(&mut m, rows.clone());
            assert_eq!(m.screen(T0), Screen::Starting);
        }
        rows = refreshed(rows, vec![found], |_| unread());
        list(&mut m, rows);
        assert!(!details(&m).is_empty());
        assert_eq!(m.act(Action::Update, T0), []);
        assert_eq!(m.act(Action::SetUp, T0), []);
    }

    #[test]
    fn a_board_it_cannot_tell_or_follow_says_why() {
        let unnamed = waiting("A", Shown::Unnamed(Unnamed::Unread));
        assert_eq!(details(&showing([unnamed])), Unnamed::Unread.reason());

        let mut m = showing([row(None, Kind::Dongle, Seen::NoSerial), current("B")]);
        assert_eq!(m.act(Action::Pick(None), T0), []);
        assert!(details(&m).contains("serial"));
        assert_eq!(m.followed(), None);
        m.act(Action::Back, T0);
        assert_eq!(listed(&m).len(), 2);
    }

    #[test]
    fn a_renamed_board_stays_picked() {
        let mut m = showing([waiting("OLD", Shown::Nordic)]);
        m.act(Action::SetUp, T0);
        renamed(&mut m, "OTHER", "WRONG", true);
        renamed(&mut m, "OLD", "NEW", true);
        end(&mut m, "OLD", Wrote::Done);
        list(&mut m, [current("B"), current("NEW"), current("WRONG")]);
        assert_eq!(m.screen(T0), first_connection(Protocol::Bluetooth));
        assert_eq!(m.followed(), Some("NEW"));
    }

    /// The running HOLYIOT "RAN", restarted as "NORDIC" for its conversion, which then ended in
    /// `failure`.
    fn conversion_failed(failure: WriteFailure) -> (Model, Write) {
        let mut m = showing([old_layout_holyiot("RAN", OURS)]);
        m.act(Action::AskUpdate, T0);
        let write = written(m.act(Action::Update, T0));
        renamed(&mut m, "RAN", "NORDIC", false);
        fail(&mut m, "RAN", failure);
        (m, write)
    }

    #[test]
    fn a_board_found_converted_after_all_is_not_converted_again() {
        let (mut m, write) = conversion_failed(WriteFailure::NotBack);
        list(&mut m, [fork("RAN", &HOLYIOT)]);
        assert_eq!(m.screen(T0), failed(WriteFailure::NotBack, false, true));
        let again = Write {
            convert: false,
            ..write
        };
        assert_eq!(written(m.act(Action::TryAgain, T0)), again);
        end(&mut m, "RAN", Wrote::Done);
        list(&mut m, [current("B"), current("RAN")]);
        assert_eq!(m.screen(T0), HOME);
        assert_eq!(m.followed(), Some("RAN"));
    }

    #[test]
    fn a_board_not_back_that_waits_in_nordics_bootloader_is_converted_again() {
        let (mut m, write) = conversion_failed(WriteFailure::NotBack);
        list(&mut m, [waiting("NORDIC", Shown::Nordic)]);
        assert_eq!(m.screen(T0), failed(WriteFailure::NotBack, false, true));
        let again = Write {
            serial: "NORDIC".into(),
            ..write
        };
        assert_eq!(written(m.act(Action::TryAgain, T0)), again);
        renamed(&mut m, "NORDIC", "RAN", true);
        end(&mut m, "NORDIC", Wrote::Done);
        list(&mut m, [current("B"), current("RAN")]);
        assert_eq!(m.screen(T0), HOME);
        assert_eq!(m.followed(), Some("RAN"));
    }

    #[test]
    fn the_picked_serial_is_tried_again_before_the_others_of_its_board() {
        let nordic = || waiting("NORDIC", Shown::Nordic);
        let picked = Write {
            serial: "RAN".into(),
            board: HOLYIOT.clone(),
            bootloader: true,
            convert: false,
        };
        let (mut m, _) = conversion_failed(WriteFailure::NotBack);
        list(&mut m, [nordic(), fork("RAN", &HOLYIOT)]);
        assert_eq!(written(m.act(Action::TryAgain, T0)), picked);

        for (rows, serial) in [
            (vec![nordic(), waiting("LATER", Shown::Nordic)], "LATER"),
            (
                vec![
                    nordic(),
                    waiting("LATER", Shown::Nordic),
                    fork("RAN", &HOLYIOT),
                ],
                "RAN",
            ),
        ] {
            let (mut m, _) = conversion_failed(WriteFailure::NotBack);
            list(&mut m, [nordic()]);
            assert_eq!(written(m.act(Action::TryAgain, T0)).serial, "NORDIC");
            renamed(&mut m, "NORDIC", "LATER", false);
            fail(&mut m, "NORDIC", WriteFailure::NotBack);
            list(&mut m, rows);
            assert_eq!(written(m.act(Action::TryAgain, T0)).serial, serial);
        }
    }

    #[test]
    fn a_board_not_back_under_any_of_its_serials_is_not_written() {
        let (mut m, _) = conversion_failed(WriteFailure::NotBack);
        for rows in [vec![], vec![fork("OTHER", &HOLYIOT)]] {
            list(&mut m, rows);
            assert_eq!(m.screen(T0), failed(WriteFailure::NotBack, false, false));
            assert_eq!(m.act(Action::TryAgain, T0), []);
        }
    }

    #[test]
    fn a_board_not_back_from_a_second_try_is_still_found_as_it_ran() {
        let (mut m, write) = conversion_failed(broke_off());
        list(&mut m, [waiting("NORDIC", Shown::Nordic)]);
        assert_eq!(written(m.act(Action::TryAgain, T0)).serial, "NORDIC");
        fail(&mut m, "NORDIC", WriteFailure::NotBack);
        list(&mut m, [fork("RAN", &HOLYIOT)]);
        let again = Write {
            convert: false,
            ..write
        };
        assert_eq!(written(m.act(Action::TryAgain, T0)), again);
    }

    #[test]
    fn a_failure_is_left_for_the_board_under_the_serial_it_has_now() {
        let (mut m, _) = conversion_failed(WriteFailure::NotBack);
        list(&mut m, [fork("RAN", &HOLYIOT), current("B")]);
        m.act(Action::Back, T0);
        assert_eq!(m.screen(T0), set_up_as(&HOLYIOT, false));
    }

    #[test]
    fn a_board_missing_while_written_stays_on_progress() {
        let (mut m, _) = setting_up("A");
        list(&mut m, []);
        m.apply(Event::Progress(70), T0);
        end(&mut m, "B", Wrote::Done);
        let writing = Screen::Writing {
            setup: true,
            percent: 70,
            convert: false,
        };
        assert_eq!(m.screen(T0), writing);
        assert_eq!(m.followed(), None);
    }

    #[test]
    fn a_broken_off_write_is_tried_again_with_the_same_request() {
        let (mut m, write) = setting_up("A");
        m.apply(Event::Progress(70), T0);
        fail(&mut m, "A", broke_off());
        assert_eq!(m.screen(T0), failed(broke_off(), true, true));
        assert_eq!(written(m.act(Action::TryAgain, T0)), write);
        let writing = Screen::Writing {
            setup: true,
            percent: 0,
            convert: false,
        };
        assert_eq!(m.screen(T0), writing);
        assert_eq!(m.act(Action::TryAgain, T0), []);

        fail(&mut m, "A", broke_off());
        for (rows, present) in [
            (vec![], false),
            (vec![stock("B")], false),
            (vec![stock("B"), stock("A")], true),
        ] {
            assert_eq!(m.act(Action::Pick(Some("B".into())), T0), []);
            list(&mut m, rows);
            assert_eq!(m.screen(T0), failed(broke_off(), true, present));
            if !present {
                assert_eq!(m.act(Action::TryAgain, T0), []);
                assert_eq!(m.screen(T0), failed(broke_off(), true, present));
            }
        }
        assert_eq!(written(m.act(Action::TryAgain, T0)), write);
    }

    fn never_begun(m: &mut Model, serial: &str) {
        let details = "no board found".into();
        end(m, serial, Wrote::NotBegun { details });
    }

    #[test]
    fn a_write_that_never_began_changed_nothing() {
        let nothing = WriteFailure::Unchanged {
            details: "no board found".into(),
        };
        let (mut m, write) = setting_up("A");
        never_begun(&mut m, "A");
        list(&mut m, []);
        assert_eq!(m.screen(T0), failed(nothing.clone(), true, false));
        list(&mut m, [stock("A")]);
        assert_eq!(m.screen(T0), failed(nothing.clone(), true, true));
        assert_eq!(written(m.act(Action::TryAgain, T0)), write);
        never_begun(&mut m, "A");
        assert_eq!(m.screen(T0), failed(nothing.clone(), true, true));

        for dongle in [behind("A"), old_layout_holyiot("A", OURS)] {
            let mut m = showing([dongle.clone()]);
            m.act(Action::AskUpdate, T0);
            let write = written(m.act(Action::Update, T0));
            never_begun(&mut m, "A");
            list(&mut m, [dongle]);
            assert_eq!(m.screen(T0), failed(nothing.clone(), false, true));
            assert_eq!(written(m.act(Action::TryAgain, T0)), write);
        }
    }

    #[test]
    fn a_board_an_earlier_try_left_unusable_still_is_after_one_that_never_began() {
        let why = || "no board found".to_string();
        for (listed, failure) in [
            (
                fork("A", &PRO_MICRO),
                WriteFailure::BrokeOff { details: why() },
            ),
            (behind("A"), WriteFailure::Unchanged { details: why() }),
        ] {
            let mut m = showing([behind("A")]);
            m.act(Action::AskUpdate, T0);
            m.act(Action::Update, T0);
            fail(&mut m, "A", broke_off());
            for _ in 0..2 {
                list(&mut m, [listed.clone()]);
                assert_eq!(m.act(Action::TryAgain, T0).len(), 1);
                never_begun(&mut m, "A");
                assert_eq!(m.screen(T0), failed(failure.clone(), false, true));
            }
        }
    }

    #[test]
    fn a_failed_update_is_tried_again_as_it_was() {
        let mut m = showing([behind("A")]);
        m.act(Action::AskUpdate, T0);
        let write = written(m.act(Action::Update, T0));
        fail(&mut m, "A", broke_off());
        list(&mut m, [fork("A", &PRO_MICRO)]);
        assert_eq!(written(m.act(Action::TryAgain, T0)), write);
    }

    #[test]
    fn a_failure_can_be_left_for_what_the_board_runs() {
        let mut m = showing([behind("A"), current("B")]);
        pick(&mut m, "A");
        m.act(Action::AskUpdate, T0);
        m.act(Action::Update, T0);
        fail(&mut m, "A", unchanged());
        list(&mut m, [behind("A"), current("B")]);
        m.act(Action::Back, T0);
        read_followed(&mut m, T0);
        let home = home(Some(false));
        assert_eq!(m.screen(T0), home);
        assert_eq!(m.followed(), Some("A"));
    }

    #[test]
    fn a_build_without_firmware_writes_nothing() {
        for (row, screen) in [
            (stock("A"), None),
            (waiting("A", Shown::Nordic), None),
            (dongle("A", None, OLDER), None),
            (old_layout_holyiot("A", OLDER), None),
            (old_layout_holyiot("A", OURS), Some(HOME)),
            (behind("A"), Some(HOME)),
            (dongle("A", None, NEWER), Some(Screen::UpdateApp)),
        ] {
            let mut m = Model::new(None);
            list(&mut m, [row]);
            let refused = || Screen::CantUse {
                details: "this build carries no firmware".into(),
            };
            assert_eq!(m.screen(T0), screen.unwrap_or_else(refused));
            for action in [Action::SetUp, Action::AskUpdate, Action::Update] {
                assert_eq!(m.act(action, T0), []);
            }
        }
    }

    fn list_at(m: &mut Model, rows: impl Into<Vec<Row>>, ms: u64) -> Screen {
        let now = Duration::from_millis(ms);
        boards(m, rows, now);
        read_followed(m, now);
        m.screen(now)
    }

    /// The picked board has had no access for long enough to ask.
    const LATER: Duration = Duration::from_secs(2);

    fn access(failed: Option<AccessFailure>) -> Screen {
        Screen::Access {
            installing: false,
            failed,
        }
    }

    const INSTALLING: Screen = Screen::Access {
        installing: true,
        failed: None,
    };

    #[test]
    fn access_is_asked_for_only_after_two_seconds_without_it() {
        let mut m = model();
        let blocked = || [no_access("A")];
        assert_eq!(list_at(&mut m, blocked(), 500), Screen::Starting);
        assert_eq!(m.act(Action::AllowAccess, Duration::from_millis(500)), []);
        assert_eq!(list_at(&mut m, blocked(), 2499), Screen::Starting);
        assert_eq!(list_at(&mut m, blocked(), 2500), access(None));

        assert_eq!(list_at(&mut m, [current("A")], 3000), HOME);
        assert_eq!(list_at(&mut m, blocked(), 4000), Screen::Starting);
        assert_eq!(list_at(&mut m, blocked(), 6000), access(None));

        assert_eq!(list_at(&mut m, [], 7000), Screen::PlugIn);
        assert_eq!(list_at(&mut m, blocked(), 8000), Screen::Starting);
        assert_eq!(list_at(&mut m, blocked(), 10_000), access(None));

        let kind = Kind::Bootloader(Shown::Stock, "/dev/ttyACM0".into());
        let restarted = row(Some("A"), kind, Seen::NoAccess);
        assert_eq!(list_at(&mut m, [restarted], 11_000), Screen::Starting);
    }

    #[test]
    fn a_board_listed_without_access_for_long_asks_as_soon_as_it_is_picked() {
        let mut m = showing([no_access("A"), current("B")]);
        for (ms, state) in [
            (0, BoardState::Starting),
            (1999, BoardState::Starting),
            (2000, BoardState::NeedsAccess),
        ] {
            match list_at(&mut m, [no_access("A"), current("B")], ms) {
                Screen::Boards(rows) => assert_eq!(rows[0].state, state, "{ms}"),
                other => panic!("not the list: {other:?}"),
            }
        }
        m.act(Action::Pick(Some("A".into())), LATER);
        assert_eq!(m.screen(LATER), access(None));
    }

    #[test]
    fn no_access_asks_for_it_and_a_refusal_is_shown() {
        let mut m = showing([no_access("A")]);
        assert_eq!(m.screen(LATER), access(None));
        assert_eq!(m.followed(), None);
        assert_eq!(m.act(Action::AllowAccess, LATER), [Request::InstallAccess]);
        assert_eq!(m.screen(LATER), INSTALLING);
        assert_eq!(m.act(Action::AllowAccess, LATER), []);
        let failed = AccessFailure::Failed {
            details: "read-only file system".into(),
        };
        for failure in [AccessFailure::Refused, AccessFailure::NoPkexec, failed] {
            m.apply(Event::AccessInstalled(Err(failure.clone())), LATER);
            list_at(&mut m, [no_access("A")], 2000);
            assert_eq!(m.screen(LATER), access(Some(failure)));
            assert_eq!(m.act(Action::TryAgain, LATER), [Request::InstallAccess]);
            assert_eq!(m.screen(LATER), INSTALLING);
        }
        m.apply(Event::AccessInstalled(Ok(())), LATER);
        list(&mut m, [current("A")]);
        assert_eq!(m.screen(T0), HOME);
    }

    #[test]
    fn access_granted_is_waited_for_while_the_board_still_has_none() {
        let no_effect = || access(Some(AccessFailure::NoEffect));
        let granted = || {
            let mut m = showing([no_access("A")]);
            m.act(Action::AllowAccess, LATER);
            m.apply(Event::AccessInstalled(Ok(())), LATER);
            assert_eq!(m.screen(LATER), Screen::Starting);
            m
        };
        let mut m = granted();
        assert_eq!(list_at(&mut m, [current("A")], 2500), HOME);

        let mut m = granted();
        for ms in [2100, 4500, 6999] {
            assert_eq!(
                list_at(&mut m, [no_access("A")], ms),
                Screen::Starting,
                "{ms}"
            );
            assert_eq!(m.act(Action::AllowAccess, Duration::from_millis(ms)), []);
        }
        let over = Duration::from_secs(7);
        assert_eq!(m.screen(over), no_effect());
        assert_eq!(m.act(Action::TryAgain, over), [Request::InstallAccess]);
        assert_eq!(m.screen(over), INSTALLING);
        m.apply(Event::AccessInstalled(Ok(())), over);
        assert_eq!(list_at(&mut m, [no_access("A")], 11_999), Screen::Starting);
        assert_eq!(list_at(&mut m, [no_access("A")], 12_000), no_effect());
        assert_eq!(list_at(&mut m, [current("A")], 13_000), HOME);

        let mut m = granted();
        m.apply(Event::ListFailed("no udev".into()), LATER);
        assert_eq!(m.screen(LATER), Screen::Starting);
    }

    #[test]
    fn a_refused_access_holds_for_every_board() {
        let both = || [no_access("A"), no_access("B")];
        let mut m = showing(both());
        m.act(Action::Pick(Some("A".into())), LATER);
        assert_eq!(m.act(Action::AllowAccess, LATER), [Request::InstallAccess]);
        m.act(Action::Back, LATER);
        m.act(Action::Pick(Some("B".into())), LATER);
        assert_eq!(m.act(Action::AllowAccess, LATER), []);
        m.act(Action::Back, LATER);
        let refused = AccessFailure::Refused;
        m.apply(Event::AccessInstalled(Err(refused.clone())), LATER);
        for serial in ["A", "B"] {
            m.act(Action::Pick(Some(serial.into())), LATER);
            assert_eq!(m.screen(LATER), access(Some(refused.clone())));
            m.act(Action::Back, LATER);
        }
    }

    fn list_fails(m: &mut Model, times: usize) {
        for _ in 0..times {
            assert_eq!(m.apply(Event::ListFailed("no udev".into()), T0), []);
        }
    }

    fn cant_list() -> Screen {
        Screen::CantList {
            details: "no udev".into(),
        }
    }

    #[test]
    fn three_failed_listings_in_a_row_are_told_until_the_boards_are_listed_again() {
        let failed = || {
            let mut m = showing([stock("A")]);
            m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
            m.act(Action::SetUp, T0);
            let details = "late".into();
            end(
                &mut m,
                "A",
                Wrote::Failed(WriteFailure::BrokeOff { details }),
            );
            boards(&mut m, [stock("A")], T0);
            m
        };
        let chosen = || {
            let mut m = showing([stock("A")]);
            m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
            m
        };
        let asked_to_forget = || {
            let mut m = at_home(reading(Protocol::Bluetooth, CLOSED, &[(keys(), true)]));
            ask_forget(&mut m, 0);
            m
        };
        let picked = || {
            let mut m = showing([current("A"), stock("B")]);
            pick(&mut m, "A");
            m
        };
        for (mut m, rows) in [
            (showing([]), vec![]),
            (picked(), vec![current("A"), stock("B")]),
            (chosen(), vec![stock("A")]),
            (failed(), vec![stock("A")]),
            (asked_to_forget(), vec![current("A")]),
            (
                showing([current("A"), stock("B")]),
                vec![current("A"), stock("B")],
            ),
        ] {
            let before = m.screen(T0);
            list_fails(&mut m, 2);
            assert_eq!(m.screen(T0), before);
            list_fails(&mut m, 1);
            assert_eq!(m.screen(T0), cant_list());
            for action in [Action::Back, Action::TryAgain, Action::Cancel] {
                assert_eq!(m.act(action, T0), []);
            }
            boards(&mut m, rows, T0);
            assert_eq!(m.screen(T0), before);
            list_fails(&mut m, 2);
            assert_eq!(m.screen(T0), before);
        }
    }

    #[test]
    fn boards_never_listed_are_told_from_the_start() {
        let mut m = model();
        list_fails(&mut m, 2);
        assert_eq!(m.screen(T0), Screen::Starting);
        list_fails(&mut m, 1);
        assert_eq!(m.screen(T0), cant_list());
    }

    #[test]
    fn failed_listings_do_not_cover_a_write_or_a_switch() {
        let mut m = showing([behind("A")]);
        m.act(Action::AskUpdate, T0);
        assert_eq!(m.act(Action::Update, T0).len(), 1);
        list_fails(&mut m, 3);
        assert!(matches!(m.screen(T0), Screen::Writing { .. }));

        let mut m = at_home(reading(Protocol::Bluetooth, CLOSED, &[]));
        m.act(Action::ChangeConnection, T0);
        m.act(Action::ChooseConnection(Protocol::Unifying), T0);
        assert_eq!(m.act(Action::ConfirmSwitch, T0).len(), 1);
        list_fails(&mut m, 3);
        assert!(matches!(m.screen(T0), Screen::Switching { .. }));
        let late = Duration::from_secs(20);
        assert_eq!(m.screen(late), cant_list());
    }

    #[test]
    fn the_picked_board_is_returned_to_whatever_was_plugged_in_meanwhile() {
        let mut m = showing([current("A"), stock("B")]);
        pick(&mut m, "A");
        list(&mut m, []);
        assert_eq!(m.screen(T0), Screen::PlugIn);
        for _ in 0..2 {
            list(&mut m, [stock("B")]);
            assert_eq!(listed(&m).len(), 1);
            assert_eq!(m.followed(), None);
            for action in [Action::SetUp, Action::Back, Action::Update] {
                assert_eq!(m.act(action, T0), []);
            }
            assert_eq!(listed(&m).len(), 1);
        }
        list(&mut m, [stock("B"), current("A")]);
        assert_eq!(m.screen(T0), HOME);
        assert_eq!(m.followed(), Some("A"));
    }

    #[test]
    fn a_board_that_opened_by_itself_is_returned_to_as_well() {
        let mut m = showing([current("A")]);
        list(&mut m, [stock("B")]);
        assert_eq!(listed(&m).len(), 1);
        list(&mut m, [stock("B"), stock("C")]);
        assert_eq!(listed(&m).len(), 2);
        list(&mut m, [stock("B"), stock("C"), current("A")]);
        assert_eq!(m.followed(), Some("A"));
    }

    #[test]
    fn another_board_is_picked_in_place_of_a_missing_one() {
        let mut m = showing([current("A")]);
        list(&mut m, [fork("B", &HOLYIOT)]);
        pick(&mut m, "B");
        assert_eq!(m.screen(T0), set_up_as(&HOLYIOT, false));
        list(&mut m, [current("A"), fork("B", &HOLYIOT)]);
        assert_eq!(written(m.act(Action::SetUp, T0)).serial, "B");
    }

    #[test]
    fn a_board_left_alone_in_the_list_waits_to_be_picked() {
        for picked_before in [false, true] {
            let mut m = showing([current("A"), stock("B")]);
            if picked_before {
                pick(&mut m, "A");
                m.act(Action::Back, T0);
            }
            list(&mut m, [stock("B")]);
            assert_eq!(listed(&m).len(), 1);
            list(&mut m, [stock("B")]);
            assert_eq!(listed(&m).len(), 1);
            pick(&mut m, "B");
            assert_eq!(m.screen(T0), which_board());
        }
    }

    #[test]
    fn a_lone_board_opens_by_itself_again_after_nothing_was_listed() {
        let mut m = showing([current("A"), stock("B")]);
        list(&mut m, []);
        assert_eq!(m.screen(T0), Screen::PlugIn);
        list(&mut m, [stock("B")]);
        assert_eq!(m.screen(T0), which_board());
    }

    #[test]
    fn a_dongle_that_returns_in_its_bootloader_is_set_up() {
        for gone in [false, true] {
            let mut m = showing([behind("A")]);
            m.act(Action::AskUpdate, T0);
            if gone {
                list(&mut m, []);
            }
            list(&mut m, [fork("A", &PRO_MICRO), current("B")]);
            assert_eq!(m.screen(T0), set_up_as(&PRO_MICRO, false));
            assert_eq!(m.act(Action::Update, T0), []);
            list(&mut m, [behind("A"), current("B")]);
            let home = home(Some(false));
            assert_eq!(m.screen(T0), home);
        }
    }

    #[test]
    fn an_update_asked_about_is_asked_again_after_a_replug() {
        let mut m = showing([behind("A")]);
        m.act(Action::AskUpdate, T0);
        list(&mut m, []);
        list(&mut m, [behind("A")]);
        assert_eq!(m.act(Action::Update, T0), []);
        assert!(matches!(m.screen(T0), Screen::Home(_)));
    }

    #[test]
    fn another_board_changes_no_screen_of_the_picked_one() {
        for picked in [
            current("A"),
            behind("A"),
            stock("A"),
            fork("A", &HOLYIOT),
            waiting("A", Shown::Nordic),
            waiting("A", Shown::Unnamed(Unnamed::Unread)),
            no_access("A"),
            dongle("A", None, OLDER),
            dongle("A", None, NEWER),
            row(Some("A"), Kind::Dongle, unread()),
        ] {
            let mut m = showing([picked.clone()]);
            m.act(Action::AskUpdate, T0);
            m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
            let before = (m.screen(T0), m.screen(LATER));
            list(&mut m, [stock("B"), picked]);
            assert_eq!((m.screen(T0), m.screen(LATER)), before);
        }
    }

    #[test]
    fn a_failed_write_is_left_for_the_list_when_its_board_is_missing() {
        for leave in [Action::Back, Action::Cancel] {
            let (mut m, _) = setting_up("A");
            fail(&mut m, "A", broke_off());
            list(&mut m, [stock("B")]);
            m.act(leave, T0);
            assert_eq!(listed(&m).len(), 1);
            list(&mut m, [stock("B"), stock("A")]);
            assert_eq!(m.screen(T0), which_board());
            m.act(Action::ChooseBoard(PRO_MICRO.clone()), T0);
            assert_eq!(written(m.act(Action::SetUp, T0)).serial, "A");
        }
    }

    #[test]
    fn a_board_not_back_is_asked_for_until_it_is_plugged_in() {
        let mut m = showing([waiting("A", Shown::Nordic)]);
        let write = written(m.act(Action::SetUp, T0));
        fail(&mut m, "A", WriteFailure::NotBack);
        let screen = |present| failed(WriteFailure::NotBack, true, present);
        assert_eq!(m.screen(T0), screen(false));
        assert_eq!(m.act(Action::TryAgain, T0), []);
        list(&mut m, [waiting("A", Shown::Nordic)]);
        assert_eq!(m.screen(T0), screen(true));
        assert_eq!(written(m.act(Action::TryAgain, T0)), write);
    }

    #[test]
    fn a_renamed_board_is_converted_again_only_if_it_was_refused() {
        let nordic = |serial| waiting(serial, Shown::Nordic);
        let restarted = ("A", "NORDIC", false);
        for (board, renames, now, convert) in [
            (
                old_layout_holyiot("A", OURS),
                vec![restarted, ("NORDIC", "A", true)],
                fork("A", &HOLYIOT),
                false,
            ),
            (
                old_layout_holyiot("A", OURS),
                vec![restarted, ("NORDIC", "NORDIC", false)],
                nordic("NORDIC"),
                true,
            ),
            (
                nordic("A"),
                vec![("A", "NEW", true)],
                fork("NEW", &HOLYIOT),
                false,
            ),
            (nordic("A"), vec![("A", "A", false)], nordic("A"), true),
        ] {
            for known in [false, true] {
                let mut m = showing([board.clone()]);
                m.act(Action::AskUpdate, T0);
                let asked = [Action::Update, Action::SetUp]
                    .map(|a| m.act(a, T0))
                    .concat();
                let write = written(asked);
                for (from, to, converted) in &renames {
                    renamed(&mut m, from, to, *converted);
                }
                let failure = if convert { unchanged() } else { broke_off() };
                fail(&mut m, "A", failure.clone());
                if known {
                    list(&mut m, [now.clone()]);
                }
                assert!(matches!(
                    m.screen(T0),
                    Screen::WriteFailed { failure: f, present: true, .. } if f == failure
                ));
                let again = Write {
                    serial: now.found.serial.clone().unwrap(),
                    convert,
                    ..write
                };
                assert_eq!(written(m.act(Action::TryAgain, T0)), again);
            }
        }
    }

    #[test]
    fn a_dongle_for_a_board_it_does_not_know_is_offered_no_update() {
        let other = zephyr_board(b"other_board").unwrap();
        let mut old_layout = identity([0, 14, 0], Bootloader::Nordic);
        old_layout.image_start = 0x1000;
        for (identity, speaks) in [
            (None, OURS),
            (Some(old_layout), OURS),
            (None, OLDER),
            (Some(old_layout), OLDER),
        ] {
            let seen = spare_dongle(&other, identity, speaks);
            let mut m = showing([row(Some("A"), Kind::Dongle, seen)]);
            if speaks == OURS {
                assert_eq!(m.screen(T0), HOME);
            } else {
                assert!(details(&m).contains("other_board"));
            }
            for action in [Action::AskUpdate, Action::Update] {
                assert_eq!(m.act(action, T0), []);
            }
        }
    }

    #[test]
    fn back_is_offered_where_it_leads_somewhere() {
        let too_old = |serial| dongle(serial, Some(identity([0, 12, 0], PINNED)), OLDER);
        let help = || {
            let mut m = showing([]);
            m.act(Action::OpenHelp, T0);
            m
        };
        let left = |failure| {
            let (mut m, _) = setting_up("A");
            fail(&mut m, "A", failure);
            list(&mut m, [stock("A")]);
            m
        };
        let asked = || {
            let mut m = showing([behind("A")]);
            m.act(Action::AskUpdate, T0);
            m
        };
        let not_listed = || {
            let mut m = help();
            list_fails(&mut m, 3);
            m
        };
        for (at, mut m, goes) in [
            ("nothing listed yet", model(), false),
            ("plug in", showing([]), false),
            ("not found", help(), true),
            ("cannot list", not_listed(), false),
            ("list", showing([stock("A"), stock("B")]), false),
            ("the only board", showing([stock("A")]), false),
            ("the only dongle", showing([current("A")]), false),
            ("needed update", showing([too_old("A")]), false),
            ("asked update", asked(), true),
            ("writing", setting_up("A").0, false),
            ("failed", left(broke_off()), true),
        ] {
            assert_eq!(back(&mut m, T0), (goes, goes), "{at}");
        }
        for (row, now) in [
            (stock("A"), T0),
            (current("A"), T0),
            (too_old("A"), T0),
            (dongle("A", None, NEWER), T0),
            (no_access("A"), T0),
            (no_access("A"), LATER),
        ] {
            let what = format!("{row:?}");
            let mut m = showing([row, stock("B")]);
            m.act(Action::Pick(Some("A".into())), now);
            assert_eq!(back(&mut m, now), (true, true), "{what}");
        }
    }
}
