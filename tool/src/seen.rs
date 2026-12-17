use std::num::NonZeroU8;

use anyhow::Result;

use crate::board::{self, Found, Kind, Runs, Shown, Unnamed, app_start};
use crate::device;
use crate::format::version;
use crate::platform::accessible;
use crate::protocol::{Bootloader, Identity, Loader, Protocol, ProtocolInfo as _, VersionMismatch};

/// What the board list knows of a board: read once, when the board appears or changes state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// It cannot be followed through a restart.
    NoSerial,
    /// Linux grants no access to its device node.
    NoAccess,
    Runs {
        runs: Runs,
        /// The diagnostic protocol of a `Runs::SpareDongle`; `None` for anything else.
        speaks: Option<Speaks>,
    },
}

impl Seen {
    /// The protocol it runs, while it is a dongle speaking this tool's diagnostic protocol.
    pub fn protocol(&self) -> Option<Protocol> {
        match self {
            Seen::Runs {
                speaks: Some(Speaks::Ours(p)),
                ..
            } => Some(*p),
            _ => None,
        }
    }
}

/// The dongle's diagnostic protocol: the tool's, carrying the protocol the dongle runs, or another
/// version, which answers only the frozen Board reply.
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

/// `None` for a build that carries no images, or one whose images do not read. Its firmware is the
/// tool's own version, since the bundle check refuses firmware of any other.
pub fn carried() -> Option<Carried> {
    crate::images::embedded().ok()??;
    Some(Carried {
        firmware: crate::format::read_version(env!("CARGO_PKG_VERSION"))?,
        bootloader: crate::bootloader::pinned_release().ok()?,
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
    /// Its firmware is newer than the tool's.
    Ahead,
    /// It needs a newer spare-dongle.
    ToolBehind,
    CantTell,
    SetUp,
    NotSupported,
    NotSupportedForUpdates,
    CantReach,
    NoSerial,
    /// The build carries nothing to compare with.
    Unknown,
}

impl Standing {
    pub fn words(&self) -> String {
        match self {
            Standing::Current => "up to date".into(),
            Standing::Behind(Behind::Firmware(to)) => format!("update to {}", version(*to)),
            Standing::Behind(Behind::Bootloader) => "bootloader update available".into(),
            Standing::Behind(Behind::Both(to)) => {
                format!("update to {}, bootloader update", version(*to))
            }
            Standing::Ahead | Standing::Unknown => String::new(),
            Standing::ToolBehind => "update spare-dongle".into(),
            Standing::CantTell => "can't tell which board".into(),
            Standing::SetUp => "set up".into(),
            Standing::NotSupported => "not supported yet".into(),
            Standing::NotSupportedForUpdates => "not supported yet for updates".into(),
            Standing::CantReach => "can't reach".into(),
            Standing::NoSerial => "no USB serial".into(),
        }
    }
}

pub fn standing(seen: &Seen, carried: Option<&Carried>) -> Standing {
    match seen {
        Seen::NoSerial => Standing::NoSerial,
        Seen::NoAccess => Standing::CantReach,
        Seen::Runs { runs, speaks } => match runs {
            Runs::Unread => Standing::CantTell,
            Runs::Loader { shown, .. } => match shown {
                Shown::Nordic => Standing::NotSupported,
                Shown::Unnamed(Unnamed::Unread) => Standing::CantTell,
                Shown::Unnamed(Unnamed::NewerFork) => Standing::ToolBehind,
                Shown::Stock | Shown::Fork(_) => Standing::SetUp,
            },
            Runs::SpareDongle { identity, .. } => {
                if identity.is_some_and(|i| i.image_start == app_start(Loader::Nordic)) {
                    return Standing::NotSupportedForUpdates;
                }
                if let Some(Speaks::Other(mismatch)) = speaks
                    && mismatch.tool_behind()
                {
                    return Standing::ToolBehind;
                }
                let Some(carried) = carried else {
                    return Standing::Unknown;
                };
                if let Some(Speaks::Other(_)) = speaks {
                    return Standing::Behind(Behind::Firmware(carried.firmware));
                }
                behind(identity.as_ref(), carried)
            }
        },
    }
}

/// Firmware older than the build's, and a bootloader other than its pinned release, are behind;
/// firmware that names neither is behind in both.
fn behind(identity: Option<&Identity>, carried: &Carried) -> Standing {
    let firmware = identity.map(|i| i.firmware_version);
    if firmware.is_some_and(|f| f > carried.firmware) {
        return Standing::Ahead;
    }
    let (version, revision) = carried.bootloader;
    let firmware_behind = firmware.is_none_or(|f| f < carried.firmware);
    let bootloader_behind =
        identity.is_none_or(|i| i.bootloader != Bootloader::SpareDongle { version, revision });
    match (firmware_behind, bootloader_behind) {
        (false, false) => Standing::Current,
        (true, false) => Standing::Behind(Behind::Firmware(carried.firmware)),
        (false, true) => Standing::Behind(Behind::Bootloader),
        (true, true) => Standing::Behind(Behind::Both(carried.firmware)),
    }
}

/// Reads what the list shows of a board found, without waiting: a dongle is opened and asked its
/// board and its status, and any other board is known by how it was found.
pub fn read(found: &Found) -> Seen {
    let Some(serial) = &found.serial else {
        return Seen::NoSerial;
    };
    match &found.kind {
        Kind::Bootloader(_, port) | Kind::Factory(port) if !accessible(port) => Seen::NoAccess,
        Kind::Bootloader(..) | Kind::Factory(_) => Seen::Runs {
            runs: board::loader_runs(&found.kind).unwrap_or(Runs::Unread),
            speaks: None,
        },
        Kind::Dongle if !dongle_accessible(serial) => Seen::NoAccess,
        Kind::Dongle => read_dongle(serial).unwrap_or(Seen::Runs {
            runs: Runs::Unread,
            speaks: None,
        }),
    }
}

/// A dongle with no known device path counts as accessible.
pub fn dongle_accessible(serial: &str) -> bool {
    device::path_of(serial)
        .ok()
        .flatten()
        .is_none_or(|path| accessible(&path))
}

fn read_dongle(serial: &str) -> Result<Seen> {
    let mut device = device::open_unchecked(Some(serial))?;
    let runs = board::reported(device.board())?;
    let speaks = match device.read_status()? {
        Ok(status) => Speaks::Ours(status.protocol()),
        Err(mismatch) => Speaks::Other(mismatch),
    };
    Ok(Seen::Runs {
        runs,
        speaks: Some(speaks),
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
        match &self.seen {
            Seen::NoAccess => true,
            Seen::Runs {
                runs: Runs::Unread, ..
            } => self.unread < UNREAD_READS,
            _ => false,
        }
    }

    /// The name a buyer knows the board by, or each name it may have where its bootloader cannot
    /// tell.
    pub fn name(&self) -> String {
        let named = self.known_runs().map(|r| r.which().named());
        match named {
            Some(named) if !named.is_empty() => named,
            _ => "unknown board".into(),
        }
    }

    /// Its firmware's version, or in one word what it runs instead, short enough for a row.
    pub fn runs(&self) -> String {
        self.known_runs().map(|r| r.word()).unwrap_or_default()
    }

    /// What it runs as read, or for a board that was not read, as far as how it was found shows.
    fn known_runs(&self) -> Option<Runs> {
        match &self.seen {
            Seen::Runs { runs, .. } => Some(runs.clone()),
            Seen::NoSerial | Seen::NoAccess => board::loader_runs(&self.found.kind),
        }
    }

    /// Empty unless it speaks this tool's diagnostic protocol.
    pub fn protocol(&self) -> &'static str {
        self.seen.protocol().map_or("", |p| p.name())
    }
}

/// The rows for `found`, sorted by serial with boards that have none last; a board equal to one of
/// `rows` keeps its read unless its row is to be read again, and any other is read.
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
                        Seen::Runs {
                            runs: Runs::Unread, ..
                        } => before.map_or(0, |r| r.unread) + 1,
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
    fresh.sort_by_key(|r| (r.found.serial.is_none(), r.found.serial.clone()));
    fresh
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::protocol::{HOLYIOT, PRO_MICRO, ZephyrBoard, tests::running};

    const OLDER: Speaks = Speaks::Other(VersionMismatch {
        dongle: diagwire::VERSION - 1,
    });
    const NEWER: Speaks = Speaks::Other(VersionMismatch {
        dongle: diagwire::VERSION + 1,
    });

    pub(crate) fn carried() -> Carried {
        Carried {
            firmware: [0, 15, 0],
            bootloader: ([0, 11, 0], NonZeroU8::new(1).unwrap()),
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

    fn spare_dongle(board: &ZephyrBoard, identity: Option<Identity>, speaks: Speaks) -> Seen {
        Seen::Runs {
            runs: Runs::SpareDongle {
                board: board.clone(),
                identity,
            },
            speaks: Some(speaks),
        }
    }

    pub(crate) fn unread() -> Seen {
        Seen::Runs {
            runs: Runs::Unread,
            speaks: None,
        }
    }

    fn ours(firmware: [u8; 3], bootloader: Bootloader) -> Seen {
        dongle(firmware, bootloader, Speaks::Ours(Protocol::Nuphy))
    }

    fn says(seen: &Seen) -> String {
        standing(seen, Some(&carried())).words()
    }

    pub(crate) fn loader(shown: Shown, factory: bool) -> Seen {
        Seen::Runs {
            runs: Runs::Loader { shown, factory },
            speaks: None,
        }
    }

    #[test]
    fn the_pin_names_its_bootloader_release() {
        assert_eq!(
            crate::bootloader::pinned_release().unwrap(),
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
    fn a_dongle_on_another_protocol_is_behind_or_ahead_of_the_tool() {
        assert_eq!(
            says(&dongle([0, 12, 0], fork(1), OLDER)),
            "update to 0.15.0"
        );
        assert_eq!(
            says(&dongle([0, 16, 0], fork(1), NEWER)),
            "update spare-dongle"
        );
    }

    #[test]
    fn a_holyiot_built_for_nordics_bootloader_is_not_offered_updates() {
        let mut identity = running().identity;
        identity.image_start = 0x1000;
        identity.bootloader = Bootloader::Nordic;
        let seen = spare_dongle(&HOLYIOT, Some(identity), Speaks::Ours(Protocol::Bluetooth));
        assert_eq!(says(&seen), "not supported yet for updates");
    }

    #[test]
    fn a_board_off_its_firmware_needs_setup_or_says_why_not() {
        for (seen, words) in [
            (loader(Shown::Stock, false), "set up"),
            (loader(Shown::Fork(HOLYIOT.clone()), false), "set up"),
            (loader(Shown::Stock, true), "set up"),
            (loader(Shown::Nordic, false), "not supported yet"),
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

    #[test]
    fn a_board_is_named_as_its_buyer_knows_it() {
        assert_eq!(crate::board::name(&HOLYIOT), Some("HOLYIOT"));
        assert_eq!(
            crate::board::Which::Family(Loader::Adafruit).named(),
            "Pro Micro/SuperMini"
        );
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
