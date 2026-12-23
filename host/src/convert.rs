//! Moving a HOLYIOT from Nordic's USB DFU bootloader to SpareDongle's, with the bootloader
//! fork's installer. The board comes back with another serial.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::board::{self, Found, Kind, Shown};
use crate::flashing::{self, Step};
use crate::protocol::{Action, Loader};
use crate::{dongle, images, sdfu, uf2};

pub const INSTALLER: &str = "holyiot-installer.uf2";

pub const REFUSED: &str =
    "the installer refused the conversion, and the board waits in Nordic's bootloader";

pub const NOT_BACK: &str = "the board did not come back; if its LED blinks three times over and \
                            over, the conversion stopped and the board needs SWD, otherwise \
                            replug it";

pub fn question(serial: &str, runs: &board::Runs) -> Vec<String> {
    let asked = format!(
        "Convert board {serial} to SpareDongle's bootloader? It restarts and comes back as a new \
         board; keep it plugged in until it is back."
    );
    std::iter::once(asked)
        .chain(stops(runs).map(String::from))
        .collect()
}

pub fn stops(runs: &board::Runs) -> Option<&'static str> {
    matches!(runs, board::Runs::SpareDongle { .. }).then_some(
        "The dongle stops carrying its keyboards and mice until the new board is set up.",
    )
}

/// The release installer takes about 20 s and the stepping build up to about 100 s, and `flash`
/// takes either.
const CONVERT_WAIT: Duration = Duration::from_secs(150);

/// An image for Nordic's layout that names no board; SpareDongle's own images name theirs.
#[derive(Debug)]
pub struct Installer {
    image: uf2::Image,
}

impl Installer {
    pub fn from_image(image: uf2::Image, name: &str) -> Result<Installer, uf2::Image> {
        if image.loader == Loader::Nordic && image.release(name).is_none() {
            Ok(Installer { image })
        } else {
            Err(image)
        }
    }
}

pub fn convertible(runs: &board::Runs) -> bool {
    match runs {
        board::Runs::Loader { shown, .. } => *shown == Shown::Nordic,
        board::Runs::SpareDongle {
            identity: Some(identity),
            ..
        } => identity.image_start == board::app_start(Loader::Nordic),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Converted {
    Back(String),
    /// The installer refused before the handover, and Nordic's bootloader waits for an upload.
    /// The Nordic bootloader's serial, which differs from a running dongle's.
    Refused(String),
    NotBack,
}

pub struct Watch {
    before: Vec<String>,
    old: String,
    left: bool,
}

impl Watch {
    pub fn new(before: Vec<String>, old: String) -> Watch {
        Watch {
            before,
            old,
            left: false,
        }
    }

    /// The old board is still listed right after the upload, so it counts as back in Nordic's
    /// bootloader only once a poll saw it gone.
    pub fn poll(&mut self, now: &[Found]) -> Option<Converted> {
        if let Some(serial) = now.iter().find_map(|f| self.new_fork(f)) {
            return Some(Converted::Back(serial));
        }
        if !self.old_waits(now) {
            self.left = true;
            return None;
        }
        self.left.then(|| Converted::Refused(self.old.clone()))
    }

    pub fn end(&self, now: &[Found]) -> Converted {
        if self.old_waits(now) {
            Converted::Refused(self.old.clone())
        } else {
            Converted::NotBack
        }
    }

    /// Any new board in a 239a:00b3 bootloader, named or not: a name can be missing right after
    /// enumeration, and on Windows some USB strings never read.
    fn new_fork(&self, f: &Found) -> Option<String> {
        let serial = f.serial.as_ref()?;
        let fork = matches!(&f.kind, Kind::Bootloader(shown, _) if *shown != Shown::Nordic);
        (fork && !self.before.contains(serial)).then(|| serial.clone())
    }

    fn old_waits(&self, now: &[Found]) -> bool {
        now.iter().any(|f| {
            f.serial.as_ref() == Some(&self.old)
                && matches!(f.kind, Kind::Bootloader(Shown::Nordic, _))
        })
    }
}

/// The installer, checked against the board it converts before the board restarts.
pub struct Conversion {
    installer: Installer,
    board: board::Board,
    runs: board::Runs,
}

impl Conversion {
    pub fn board(&self) -> &board::Board {
        &self.board
    }

    pub fn runs(&self) -> &board::Runs {
        &self.runs
    }

    pub fn work(&self) -> flashing::Work {
        flashing::Work::Convert {
            from: self.board.kind.state(),
            installer: self.installer.image.bytes.len(),
        }
    }
}

pub fn conversion(
    installer: Installer,
    board: board::Board,
    runs: board::Runs,
) -> Result<Conversion> {
    ensure!(
        convertible(&runs),
        "the installer converts a HOLYIOT on Nordic's bootloader or on firmware built for it; this \
         board is not one"
    );
    Ok(Conversion {
        installer,
        board,
        runs,
    })
}

pub fn carried_installer(images: &images::Images) -> Result<Installer> {
    let (name, bytes) = images
        .file(INSTALLER)
        .with_context(|| format!("this spare-dongle carries no {INSTALLER}"))?;
    let image = uf2::image(bytes)
        .with_context(|| format!("{INSTALLER} in this spare-dongle does not read"))?;
    Installer::from_image(image, name)
        .ok()
        .with_context(|| format!("{INSTALLER} in this spare-dongle is not an installer"))
}

/// Finds the board again and checks it still runs what it was checked against, restarts a
/// running dongle into Nordic's bootloader, uploads the installer and waits for the board.
pub fn run(conversion: Conversion, report: &mut dyn FnMut(Step)) -> Result<Converted> {
    let Conversion {
        installer,
        board,
        runs,
    } = conversion;
    let board = flashing::refind(&board, &runs, report)?;
    let first_serial = board.serial.clone();
    let nordic = match board.kind {
        Kind::Dongle => {
            let nordic = into_nordic(&board.serial)?;
            report(Step::RestartedAs {
                serial: nordic.serial.clone(),
            });
            nordic
        }
        _ => board,
    };
    let Kind::Bootloader(Shown::Nordic, port) = &nordic.kind else {
        bail!("the board is not in Nordic's bootloader");
    };
    let before = before_upload(&board::find()?, &first_serial);
    sdfu::upload(
        &mut flashing::open_bootloader(port)?,
        &installer.image.bytes,
        &mut |done, total| report(Step::Uploading { done, total }),
    )
    .context(
        "the upload broke off; the board stays in Nordic's bootloader, even across a replug, \
         until the conversion runs again",
    )?;
    report(Step::UploadDone);
    report(Step::Converting);
    let mut watch = Watch::new(before, nordic.serial);
    let deadline = Instant::now() + CONVERT_WAIT;
    let mut last = Vec::new();
    loop {
        // A listing that fails mid-wait says nothing about the board, and the installer may
        // still be running.
        if let Ok(now) = board::find() {
            if let Some(converted) = watch.poll(&now) {
                return Ok(converted);
            }
            last = now;
        }
        if Instant::now() > deadline {
            return Ok(watch.end(&last));
        }
        std::thread::sleep(board::POLL);
    }
}

fn into_nordic(serial: &str) -> Result<board::Board> {
    let before = serials(&board::find()?);
    dongle::open_unchecked(Some(serial))?.action(Action::Bootloader)?;
    board::poll_found(board::BOOTLOADER_WAIT, |found| {
        appeared_nordic(&before, &found)
    })?
    .context("the dongle did not restart into Nordic's bootloader")
}

/// A dongle on firmware built for Nordic's layout comes back in the fork's bootloader under the
/// serial it ran with.
fn before_upload(found: &[Found], dongle: &str) -> Vec<String> {
    serials(found).into_iter().filter(|s| s != dongle).collect()
}

pub fn serials<'a>(found: impl IntoIterator<Item = &'a Found>) -> Vec<String> {
    found.into_iter().filter_map(|f| f.serial.clone()).collect()
}

/// A restarted dongle's Nordic bootloader shows another serial than the dongle.
pub fn appeared_nordic<'a>(
    before: &[String],
    now: impl IntoIterator<Item = &'a Found>,
) -> Option<board::Board> {
    now.into_iter().find_map(|f| match (&f.serial, &f.kind) {
        (Some(serial), Kind::Bootloader(Shown::Nordic, _)) if !before.contains(serial) => {
            Some(board::Board {
                serial: serial.clone(),
                kind: f.kind.clone(),
            })
        }
        _ => None,
    })
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;
    use crate::uf2::{NRF52840_FAMILY, testing::block};

    pub(super) fn image_at(addr: u32) -> uf2::Image {
        uf2::image(&block(addr, &[1; 256], NRF52840_FAMILY)).unwrap()
    }

    pub fn installer() -> Installer {
        Installer::from_image(image_at(0x1000), INSTALLER).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::image_at;
    use super::*;
    use crate::board::{Runs, Unnamed};
    use crate::protocol::HOLYIOT;
    use crate::protocol::testing::running;

    fn found(serial: &str, kind: Kind) -> Found {
        Found {
            serial: Some(serial.into()),
            kind,
        }
    }

    fn nordic(serial: &str) -> Found {
        found(
            serial,
            Kind::Bootloader(Shown::Nordic, format!("/dev/{serial}")),
        )
    }

    fn fork(serial: &str) -> Found {
        found(
            serial,
            Kind::Bootloader(Shown::Fork(HOLYIOT.clone()), format!("/dev/{serial}")),
        )
    }

    fn unnamed(serial: &str) -> Found {
        found(
            serial,
            Kind::Bootloader(Shown::Unnamed(Unnamed::Unread), format!("/dev/{serial}")),
        )
    }

    fn dongle(serial: &str) -> Found {
        found(serial, Kind::Dongle)
    }

    fn watch(before: &[&str]) -> Watch {
        Watch::new(before.iter().map(|s| s.to_string()).collect(), "OLD".into())
    }

    #[test]
    fn a_new_fork_bootloader_is_the_converted_board() {
        let mut w = watch(&["OLD"]);
        assert_eq!(w.poll(&[nordic("OLD")]), None);
        assert_eq!(w.poll(&[fork("NEW")]), Some(Converted::Back("NEW".into())));
    }

    #[test]
    fn a_new_bootloader_counts_before_its_name_reads() {
        let mut w = watch(&["OLD"]);
        assert_eq!(
            w.poll(&[unnamed("NEW")]),
            Some(Converted::Back("NEW".into()))
        );
    }

    #[test]
    fn a_board_plugged_in_before_is_not_the_converted_one() {
        let mut w = watch(&["OLD", "SM"]);
        assert_eq!(w.poll(&[fork("SM")]), None);
    }

    #[test]
    fn the_old_board_counts_as_refused_only_after_it_left() {
        let mut w = watch(&["OLD"]);
        assert_eq!(w.poll(&[nordic("OLD")]), None);
        assert_eq!(w.poll(&[]), None);
        assert_eq!(
            w.poll(&[nordic("OLD")]),
            Some(Converted::Refused("OLD".into()))
        );
    }

    #[test]
    fn a_dongle_back_under_its_running_serial_counts_as_new() {
        let before = before_upload(&[dongle("DONGLE"), nordic("OLD"), fork("SM")], "DONGLE");
        assert_eq!(before, ["OLD", "SM"]);
        let mut w = Watch::new(before, "OLD".into());
        assert_eq!(
            w.poll(&[fork("DONGLE")]),
            Some(Converted::Back("DONGLE".into()))
        );
    }

    #[test]
    fn the_end_of_the_wait_reads_what_is_plugged_in() {
        let w = watch(&["OLD"]);
        assert_eq!(w.end(&[nordic("OLD")]), Converted::Refused("OLD".into()));
        assert_eq!(w.end(&[]), Converted::NotBack);
        assert_eq!(w.end(&[dongle("OTHER")]), Converted::NotBack);
    }

    #[test]
    fn the_installer_is_an_image_for_nordics_layout_naming_no_board() {
        assert!(Installer::from_image(image_at(0x1000), INSTALLER).is_ok());
        assert!(
            Installer::from_image(
                image_at(0x1000),
                "spare-dongle-0.14.0-holyiot_nrf52840_usb.uf2"
            )
            .is_err()
        );
        assert!(Installer::from_image(image_at(0x26000), INSTALLER).is_err());
    }

    #[test]
    fn a_holyiot_on_nordics_bootloader_or_layout_is_convertible() {
        let at = |start| {
            let mut identity = running().identity;
            identity.image_start = start;
            Runs::SpareDongle {
                board: HOLYIOT.clone(),
                identity: Some(identity),
            }
        };
        assert!(convertible(&Runs::Loader {
            shown: Shown::Nordic,
            factory: false
        }));
        assert!(convertible(&at(0x1000)));
        assert!(!convertible(&at(0x26000)));
        assert!(!convertible(&Runs::SpareDongle {
            board: HOLYIOT.clone(),
            identity: None
        }));
        assert!(!convertible(&Runs::Loader {
            shown: Shown::Stock,
            factory: false
        }));
    }

    #[test]
    fn the_restarted_dongle_is_found_as_a_new_nordic_bootloader() {
        let before = ["DONGLE".to_string()];
        let board = appeared_nordic(&before, &[nordic("ABC")]).unwrap();
        assert_eq!(board.serial, "ABC");
        assert_eq!(
            appeared_nordic(&["DONGLE".into(), "ABC".into()], &[nordic("ABC")]),
            None
        );
    }
}
