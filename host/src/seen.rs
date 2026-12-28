use std::cmp::Ordering;
use std::num::NonZeroU8;

use anyhow::Result;

use crate::access::accessible;
use crate::board::{self, Found, Kind, Runs, Shown, Unnamed};
use crate::dongle;
use crate::protocol::{
    Bootloader, Identity, Protocol, ProtocolInfo as _, VersionMismatch, ZephyrBoard,
};
use crate::words::version;

/// What the board list knows of a board: read once, when the board appears or changes state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// It cannot be followed through a restart.
    NoSerial,
    /// Linux grants no access to its device node.
    NoAccess,
    /// A dongle that answered: its Board reply and its diagnostic protocol.
    Dongle {
        board: ZephyrBoard,
        identity: Option<Identity>,
        speaks: Speaks,
    },
    /// A bootloader, the factory program, or a dongle whose Board reply did not read.
    Runs(Runs),
}

impl Seen {
    /// The protocol it runs, while it is a dongle speaking this version's diagnostic protocol.
    pub fn protocol(&self) -> Option<Protocol> {
        match self {
            Seen::Dongle {
                speaks: Speaks::Ours(p),
                ..
            } => Some(*p),
            _ => None,
        }
    }

    pub fn opening(&self) -> Opening {
        match self {
            Seen::Dongle {
                speaks: Speaks::Ours(_),
                ..
            } => Opening::Live,
            Seen::Dongle {
                identity,
                speaks: Speaks::Other(mismatch),
                ..
            } if !self.convertible() => Opening::Misfit {
                identity: *identity,
                mismatch: *mismatch,
            },
            _ => Opening::Board,
        }
    }

    fn convertible(&self) -> bool {
        self.runs().is_some_and(|r| crate::convert::convertible(&r))
    }

    pub fn runs(&self) -> Option<Runs> {
        match self {
            Seen::Dongle {
                board, identity, ..
            } => Some(Runs::SpareDongle {
                board: board.clone(),
                identity: *identity,
            }),
            Seen::Runs(runs) => Some(runs.clone()),
            Seen::NoSerial | Seen::NoAccess => None,
        }
    }
}

/// What opening a board shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// The live view: it is a dongle speaking this version's diagnostic protocol.
    Live,
    /// A box over the board list: its firmware is one this version cannot work with.
    Misfit {
        identity: Option<Identity>,
        mismatch: VersionMismatch,
    },
    /// A screen saying what the board needs.
    Board,
}

/// The dongle's diagnostic protocol: this version's, carrying the protocol the dongle runs, or
/// another, which answers only the frozen Board reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaks {
    Ours(Protocol),
    Other(VersionMismatch),
}

/// The firmware and bootloader a build carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carried {
    pub firmware: [u8; 3],
    pub bootloader: ([u8; 3], NonZeroU8),
}

/// `None` for a build that carries no images, or one whose images do not read.
pub fn carried() -> Option<Carried> {
    crate::images::embedded().ok()??;
    pinned()
}

/// The bundle check refuses images that hold any other firmware or bootloader.
fn pinned() -> Option<Carried> {
    Some(Carried {
        firmware: crate::words::read_version(crate::images::FIRMWARE_VERSION)?,
        bootloader: crate::bootloader::pinned_release(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    Firmware([u8; 3]),
    Bootloader,
    Both([u8; 3]),
}

/// What a board's row offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Current,
    Behind(Behind),
    /// Its diagnostic protocol is older though its firmware has the version the build carries,
    /// since a development build keeps the released version number.
    TooOld([u8; 3]),
    /// Its firmware is newer than the build carries.
    Ahead,
    /// It needs a newer spare-dongle.
    ToolBehind,
    CantTell,
    SetUp,
    /// A HOLYIOT on Nordic's bootloader, or on firmware built for it.
    Convert,
    CantReach,
    NoSerial,
    /// The build carries nothing to compare with.
    Unknown,
}

impl Standing {
    /// The words in parts, which a narrow column wraps between.
    pub fn parts(&self) -> Vec<String> {
        let one = |words: &str| vec![words.to_string()];
        match self {
            Standing::Current => one("up to date"),
            Standing::Behind(Behind::Firmware(to)) => vec![format!("update to {}", version(*to))],
            Standing::TooOld(_) => vec!["firmware too old".into(), "update it".into()],
            Standing::Behind(Behind::Bootloader) => one("bootloader update available"),
            Standing::Behind(Behind::Both(to)) => vec![
                format!("update to {}", version(*to)),
                "bootloader update".into(),
            ],
            Standing::Ahead | Standing::Unknown => Vec::new(),
            Standing::ToolBehind => one("update spare-dongle"),
            Standing::CantTell => one("can't tell which board"),
            Standing::SetUp => one("set up"),
            Standing::Convert => one("convert bootloader"),
            Standing::CantReach => one("can't reach"),
            Standing::NoSerial => one("no USB serial"),
        }
    }
}

pub fn standing(seen: &Seen, carried: Option<&Carried>) -> Standing {
    match seen {
        Seen::NoSerial => Standing::NoSerial,
        Seen::NoAccess => Standing::CantReach,
        // A dongle that gave no reply may run any protocol.
        Seen::Runs(Runs::Unread | Runs::SpareDongle { .. }) => Standing::CantTell,
        _ if seen.convertible() => Standing::Convert,
        Seen::Dongle {
            identity, speaks, ..
        } => match (speaks, carried) {
            (Speaks::Other(mismatch), _) if mismatch.tool_behind() => Standing::ToolBehind,
            (_, None) => Standing::Unknown,
            (Speaks::Other(_), Some(carried))
                if version_against(identity.as_ref(), carried).is_eq() =>
            {
                Standing::TooOld(carried.firmware)
            }
            (Speaks::Other(_), Some(carried)) => {
                Standing::Behind(Behind::Firmware(carried.firmware))
            }
            (Speaks::Ours(_), Some(carried)) => behind(identity.as_ref(), carried),
        },
        Seen::Runs(Runs::Loader { shown, .. }) => match shown {
            Shown::Unnamed(Unnamed::Unread) => Standing::CantTell,
            Shown::Unnamed(Unnamed::NewerFork) => Standing::ToolBehind,
            // `convertible` answers for Nordic's bootloader first.
            Shown::Stock | Shown::Fork(_) | Shown::Nordic => Standing::SetUp,
        },
    }
}

/// Firmware that names neither its version nor its bootloader is behind in both.
fn behind(identity: Option<&Identity>, carried: &Carried) -> Standing {
    let firmware = version_against(identity, carried);
    if firmware.is_gt() {
        return Standing::Ahead;
    }
    match (firmware.is_lt(), bootloader_behind(identity, carried)) {
        (false, false) => Standing::Current,
        (true, false) => Standing::Behind(Behind::Firmware(carried.firmware)),
        (false, true) => Standing::Behind(Behind::Bootloader),
        (true, true) => Standing::Behind(Behind::Both(carried.firmware)),
    }
}

/// Whether a dongle's bootloader is another than the build's; one it does not report is.
pub fn bootloader_behind(identity: Option<&Identity>, carried: &Carried) -> bool {
    let (version, revision) = carried.bootloader;
    identity.is_none_or(|i| i.bootloader != Bootloader::SpareDongle { version, revision })
}

/// A dongle's firmware against the build's, by their diagnostic protocols where those differ, since
/// a development build changes its protocol before its version.
pub fn firmware_against(
    identity: Option<&Identity>,
    speaks: &Speaks,
    carried: &Carried,
) -> Ordering {
    match speaks {
        Speaks::Other(mismatch) if mismatch.tool_behind() => Ordering::Greater,
        Speaks::Other(_) => Ordering::Less,
        Speaks::Ours(_) => version_against(identity, carried),
    }
}

/// Firmware that gives no version is older.
fn version_against(identity: Option<&Identity>, carried: &Carried) -> Ordering {
    identity.map_or(Ordering::Less, |i| {
        i.firmware_version.cmp(&carried.firmware)
    })
}

/// Reads what the list shows of a board found, without waiting: a dongle is opened and asked its
/// board and its status, and any other board is known by how it was found.
pub fn read(found: &Found) -> Seen {
    let Some(serial) = &found.serial else {
        return Seen::NoSerial;
    };
    match &found.kind {
        Kind::Bootloader(_, port) | Kind::Factory(port) if !accessible(port) => Seen::NoAccess,
        Kind::Bootloader(..) | Kind::Factory(_) => {
            Seen::Runs(board::loader_runs(&found.kind).unwrap_or(Runs::Unread))
        }
        Kind::Dongle if !dongle_accessible(serial) => Seen::NoAccess,
        Kind::Dongle => read_dongle(serial).unwrap_or(Seen::Runs(Runs::Unread)),
    }
}

/// A dongle with no known device path counts as accessible.
pub fn dongle_accessible(serial: &str) -> bool {
    dongle::path_of(serial)
        .ok()
        .flatten()
        .is_none_or(|path| accessible(&path))
}

fn read_dongle(serial: &str) -> Result<Seen> {
    let mut device = dongle::open_unchecked(Some(serial))?;
    let runs = board::reported(device.board())?;
    let Runs::SpareDongle { board, identity } = runs else {
        return Ok(Seen::Runs(runs));
    };
    let speaks = match device.read_status()? {
        Ok(status) => Speaks::Ours(status.protocol()),
        Err(mismatch) => Speaks::Other(mismatch),
    };
    Ok(Seen::Dongle {
        board,
        identity,
        speaks,
    })
}

/// A board found, with what the list knows of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub found: Found,
    pub seen: Seen,
    unread: u8,
}

/// A dongle that just enumerated may not answer yet.
const UNREAD_READS: u8 = 4;

impl Row {
    /// Linux grants access a moment after a node appears, and again when the udev rule is
    /// installed with the board plugged in.
    fn read_again(&self) -> bool {
        self.seen == Seen::NoAccess || !self.settled()
    }

    /// False while a dongle whose reply did not read is still to be tried again.
    pub fn settled(&self) -> bool {
        self.seen != Seen::Runs(Runs::Unread) || self.unread >= UNREAD_READS
    }

    /// The name a buyer knows the board by, or each name it may have where its bootloader cannot
    /// tell. Empty for an unknown board.
    pub fn names(&self) -> Vec<&'static str> {
        self.known_runs()
            .map(|r| r.which().named())
            .unwrap_or_default()
    }

    /// Its names in one text, short enough for a row.
    pub fn name(&self) -> String {
        match self.names().as_slice() {
            [] => "unknown board".into(),
            names => names.join("/"),
        }
    }

    /// Its firmware's version, or in one word what it runs instead, short enough for a row.
    pub fn runs(&self) -> String {
        self.known_runs().map(|r| r.word()).unwrap_or_default()
    }

    /// What it runs as read, or for a board that was not read, as far as how it was found shows.
    fn known_runs(&self) -> Option<Runs> {
        self.seen
            .runs()
            .or_else(|| board::loader_runs(&self.found.kind))
    }

    pub fn opens(&self) -> bool {
        self.seen.opening() == Opening::Live
    }

    /// Empty unless it speaks this version's diagnostic protocol.
    pub fn protocol(&self) -> &'static str {
        self.seen.protocol().map_or("", |p| p.name())
    }
}

/// The rows for `found`, those that open first, each group sorted by serial with boards that have
/// none last; a board equal to one of `rows` keeps its read unless its row is to be read again, and
/// any other is read.
pub fn refreshed(
    mut rows: Vec<Row>,
    found: Vec<Found>,
    mut read: impl FnMut(&Found) -> Seen,
) -> Vec<Row> {
    let mut fresh: Vec<Row> = found
        .into_iter()
        .map(|found| {
            let before = rows
                .iter()
                .position(|r| r.found == found)
                .map(|at| rows.swap_remove(at));
            match before {
                Some(row) if !row.read_again() => row,
                before => {
                    let seen = read(&found);
                    let unread = match seen {
                        Seen::Runs(Runs::Unread) => before.map_or(0, |r| r.unread) + 1,
                        _ => 0,
                    };
                    Row {
                        seen,
                        found,
                        unread,
                    }
                }
            }
        })
        .collect();
    fresh.sort_by_key(|r| (!r.opens(), r.found.serial.is_none(), r.found.serial.clone()));
    fresh
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;

    pub const OLDER: Speaks = Speaks::Other(VersionMismatch {
        dongle: diagwire::VERSION - 1,
    });
    pub const NEWER: Speaks = Speaks::Other(VersionMismatch {
        dongle: diagwire::VERSION + 1,
    });

    pub fn carried() -> Carried {
        Carried {
            firmware: [0, 15, 0],
            bootloader: ([0, 11, 0], NonZeroU8::new(1).unwrap()),
        }
    }

    pub fn spare_dongle(board: &ZephyrBoard, identity: Option<Identity>, speaks: Speaks) -> Seen {
        Seen::Dongle {
            board: board.clone(),
            identity,
            speaks,
        }
    }

    pub fn unread() -> Seen {
        Seen::Runs(Runs::Unread)
    }

    pub fn loader(shown: Shown, factory: bool) -> Seen {
        Seen::Runs(Runs::Loader { shown, factory })
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{NEWER, OLDER, carried, loader, spare_dongle, unread};
    use super::*;
    use crate::protocol::{HOLYIOT, PRO_MICRO, testing::running};

    impl Standing {
        pub(crate) fn words(&self) -> String {
            self.parts().join(", ")
        }
    }

    fn fork(revision: u8) -> Bootloader {
        Bootloader::SpareDongle {
            version: [0, 11, 0],
            revision: NonZeroU8::new(revision).unwrap(),
        }
    }

    fn dongle(firmware: [u8; 3], bootloader: Bootloader, speaks: Speaks) -> Seen {
        let mut identity = running().identity;
        identity.firmware_version = firmware;
        identity.bootloader = bootloader;
        identity.image_start = 0x26000;
        spare_dongle(&PRO_MICRO, Some(identity), speaks)
    }

    fn ours(firmware: [u8; 3], bootloader: Bootloader) -> Seen {
        dongle(firmware, bootloader, Speaks::Ours(Protocol::Nuphy))
    }

    fn says(seen: &Seen) -> String {
        standing(seen, Some(&carried())).words()
    }

    #[test]
    fn the_pin_names_its_bootloader_release() {
        assert_eq!(
            crate::bootloader::pinned_release(),
            ([0, 11, 0], NonZeroU8::new(1).unwrap())
        );
    }

    #[test]
    fn a_running_dongle_is_behind_by_what_it_runs() {
        assert_eq!(says(&ours([0, 15, 0], fork(1))), "up to date");
        assert_eq!(says(&ours([0, 14, 0], fork(1))), "update to 0.15.0");
        assert_eq!(
            says(&ours([0, 15, 0], Bootloader::Adafruit(Some([0, 9, 2])))),
            "bootloader update available"
        );
        assert_eq!(
            says(&ours([0, 15, 0], fork(2))),
            "bootloader update available"
        );
        assert_eq!(
            says(&ours([0, 14, 0], Bootloader::Adafruit(None))),
            "update to 0.15.0, bootloader update"
        );
        assert_eq!(says(&ours([0, 16, 0], fork(1))), "");
        let no_identity = spare_dongle(&PRO_MICRO, None, Speaks::Ours(Protocol::Nuphy));
        assert_eq!(says(&no_identity), "update to 0.15.0, bootloader update");
    }

    #[test]
    fn a_dongle_is_offered_the_firmware_version_and_not_the_tools() {
        let shipped = crate::images::FIRMWARE_VERSION;
        let [major, minor, patch] = crate::words::read_version(shipped).unwrap();
        let offers = |firmware| standing(&ours(firmware, fork(1)), pinned().as_ref()).words();
        assert_eq!(offers([major, minor, patch]), "up to date");
        assert_eq!(offers([0, 14, 0]), format!("update to {shipped}"));
        assert_eq!(offers([major, minor + 1, 0]), "");
    }

    #[test]
    fn a_dongle_on_another_protocol_is_behind_or_ahead_of_the_tool() {
        assert_eq!(
            says(&dongle([0, 12, 0], fork(1), OLDER)),
            "update to 0.15.0"
        );
        assert_eq!(
            says(&dongle([0, 15, 0], fork(1), OLDER)),
            "firmware too old, update it"
        );
        assert_eq!(
            says(&dongle([0, 16, 0], fork(1), NEWER)),
            "update spare-dongle"
        );
    }

    #[test]
    fn a_holyiot_built_for_nordics_bootloader_is_offered_the_conversion() {
        let mut identity = running().identity;
        identity.image_start = 0x1000;
        identity.bootloader = Bootloader::Nordic;
        let seen = spare_dongle(&HOLYIOT, Some(identity), Speaks::Ours(Protocol::Bluetooth));
        assert_eq!(says(&seen), "convert bootloader");
    }

    #[test]
    fn a_board_off_its_firmware_needs_setup_or_says_why_not() {
        for (seen, words) in [
            (loader(Shown::Stock, false), "set up"),
            (loader(Shown::Fork(HOLYIOT.clone()), false), "set up"),
            (loader(Shown::Stock, true), "set up"),
            (loader(Shown::Nordic, false), "convert bootloader"),
            (
                loader(Shown::Unnamed(Unnamed::Unread), false),
                "can't tell which board",
            ),
            (
                loader(Shown::Unnamed(Unnamed::NewerFork), false),
                "update spare-dongle",
            ),
            (unread(), "can't tell which board"),
            (Seen::NoAccess, "can't reach"),
            (Seen::NoSerial, "no USB serial"),
        ] {
            assert_eq!(says(&seen), words, "{seen:?}");
        }
    }

    #[test]
    fn a_build_without_images_offers_nothing_to_a_running_dongle() {
        let without = |seen: &Seen| standing(seen, None).words();
        assert_eq!(without(&ours([0, 14, 0], fork(1))), "");
        assert_eq!(without(&dongle([0, 12, 0], fork(1), OLDER)), "");
        assert_eq!(without(&loader(Shown::Stock, false)), "set up");
    }

    fn found(serial: Option<&str>, kind: Kind) -> Found {
        Found {
            serial: serial.map(str::to_string),
            kind,
        }
    }

    fn stock(port: &str) -> Kind {
        Kind::Bootloader(Shown::Stock, port.into())
    }

    fn refresh(rows: Vec<Row>, found: &[Found], reads: &mut usize) -> Vec<Row> {
        refreshed(rows, found.to_vec(), |_| {
            *reads += 1;
            loader(Shown::Stock, false)
        })
    }

    #[test]
    fn a_board_is_read_once_while_it_stays() {
        let boards = [
            found(Some("AA"), Kind::Dongle),
            found(Some("BB"), stock("/dev/ttyACM0")),
        ];
        let mut reads = 0;
        let rows = refresh(Vec::new(), &boards, &mut reads);
        assert_eq!(reads, 2);
        let rows = refresh(rows, &boards, &mut reads);
        assert_eq!(reads, 2);
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn a_board_whose_kind_changes_is_read_again() {
        let mut reads = 0;
        let rows = refresh(Vec::new(), &[found(Some("AA"), Kind::Dongle)], &mut reads);
        let rows = refreshed(rows, vec![found(Some("AA"), stock("/dev/ttyACM0"))], |_| {
            loader(Shown::Stock, false)
        });
        assert_eq!(
            rows,
            [Row {
                found: found(Some("AA"), stock("/dev/ttyACM0")),
                seen: loader(Shown::Stock, false),
                unread: 0,
            }]
        );
    }

    #[test]
    fn a_gone_board_leaves_the_list_and_is_read_again_on_return() {
        let board = [found(Some("AA"), Kind::Dongle)];
        let mut reads = 0;
        let rows = refresh(Vec::new(), &board, &mut reads);
        let rows = refresh(rows, &[], &mut reads);
        assert!(rows.is_empty());
        let rows = refresh(rows, &board, &mut reads);
        assert_eq!(rows.len(), 1);
        assert_eq!(reads, 2);
    }

    fn reads_over(polls: usize, found: &[Found], seen: Seen) -> usize {
        let mut reads = 0;
        let mut rows = Vec::new();
        for _ in 0..polls {
            rows = refreshed(rows, found.to_vec(), |_| {
                reads += 1;
                seen.clone()
            });
        }
        reads
    }

    #[test]
    fn a_board_without_access_is_read_again_on_every_poll() {
        let board = [found(Some("AA"), stock("/dev/ttyACM0"))];
        assert_eq!(reads_over(5, &board, Seen::NoAccess), 5);
    }

    #[test]
    fn a_dongle_whose_reply_does_not_read_is_tried_three_more_times() {
        let board = [found(Some("AA"), Kind::Dongle)];
        assert_eq!(reads_over(8, &board, unread()), 4);
    }

    #[test]
    fn a_dongle_that_gains_access_then_does_not_answer_gets_its_tries() {
        let board = [found(Some("AA"), Kind::Dongle)];
        let mut reads = 0;
        let mut rows = Vec::new();
        for poll in 0..400 {
            rows = refreshed(rows, board.to_vec(), |_| {
                reads += 1;
                if poll < 300 { Seen::NoAccess } else { unread() }
            });
        }
        assert_eq!(reads, 300 + 4);
    }

    #[test]
    fn a_board_read_well_is_not_read_again() {
        let board = [found(Some("AA"), stock("/dev/ttyACM0"))];
        assert_eq!(reads_over(5, &board, loader(Shown::Stock, false)), 1);
    }

    #[test]
    fn rows_are_sorted_by_serial_with_unserialed_boards_last() {
        let mut reads = 0;
        let rows = refresh(
            Vec::new(),
            &[
                found(None, stock("/dev/ttyACM1")),
                found(Some("BB"), Kind::Dongle),
                found(Some("AA"), stock("/dev/ttyACM0")),
            ],
            &mut reads,
        );
        let serials: Vec<_> = rows.iter().map(|r| r.found.serial.as_deref()).collect();
        assert_eq!(serials, [Some("AA"), Some("BB"), None]);
    }
}
