use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use crate::board::{self, RETURN_WAIT, State};
use crate::protocol::{Loader, Running, Status, VersionMismatch, ZephyrBoard};
use crate::{bootloader, dfu, dongle, images, sdfu, uf2};

/// The Adafruit bootloader stops answering if its drive is read during an upload, and the host
/// scans the drive 1-2 s after the bootloader starts; a bootloader entered by hand, from older
/// firmware or with no firmware shows its drive.
pub const DRIVE_SETTLE: Duration = Duration::from_secs(3);

pub struct Flashing<'a> {
    pub file: &'a str,
    pub bootloader: Option<&'a str>,
    pub release: Option<uf2::Release>,
    pub build_id: Option<[u8; diagwire::BUILD_ID_LEN]>,
}

/// The files to write, checked against each other before any board is looked for.
pub struct Files {
    image: uf2::Image,
    update: Option<bootloader::Update>,
    name: String,
    release: Option<uf2::Release>,
}

impl Files {
    pub fn new(
        image: uf2::Image,
        update: Option<bootloader::Update>,
        name: String,
    ) -> Result<Files> {
        let release = image.release(&name);
        if let Some(update) = &update {
            check_update(update, release.as_ref(), image.loader)?;
        }
        Ok(Files {
            image,
            update,
            name,
            release,
        })
    }

    pub fn flashing(&self) -> Flashing<'_> {
        Flashing {
            file: &self.name,
            bootloader: self.update.as_ref().map(|u| u.tag.as_str()),
            release: self.release.clone(),
            build_id: self.image.build_id,
        }
    }
}

/// `files`, checked against what `board` runs before it restarts; the runner flashes only that
/// board, and only while it still runs what it ran when checked.
pub struct Plan {
    files: Files,
    board: board::Board,
    runs: board::Runs,
}

impl Plan {
    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn board(&self) -> &board::Board {
        &self.board
    }

    pub fn runs(&self) -> &board::Runs {
        &self.runs
    }

    pub fn work(&self) -> Work {
        Work::Flash {
            from: self.board.kind.state(),
            loader: self.files.image.loader,
            firmware: self.files.image.bytes.len(),
            bootloader: self.files.update.as_ref().map(|u| u.image.len()),
        }
    }
}

/// What a run has to do, as far as its time depends on it; sizes in bytes.
pub enum Work {
    Flash {
        from: State,
        loader: Loader,
        firmware: usize,
        bootloader: Option<usize>,
    },
    Convert {
        from: State,
        installer: usize,
    },
}

pub fn plan(files: Files, board: board::Board, runs: board::Runs) -> Result<Plan> {
    check_board(&runs, files.release.as_ref())?;
    if let Some(start) = runs.image_start() {
        check_fits(start, files.image.loader)?;
    }
    Ok(Plan { files, board, runs })
}

/// Finds `board` again by its serial, checks it still runs what it was checked against and reports
/// it found.
pub(crate) fn refind(
    board: &board::Board,
    runs: &board::Runs,
    report: &mut dyn FnMut(Step),
) -> Result<board::Board> {
    let now = board::pick(board::find()?, Some(&board.serial))?;
    unchanged(runs, &board::runs_before_flash(&now)?)?;
    report(Step::Found);
    Ok(now)
}

/// The board's port is left out, since a bootloader that enumerates again may take another.
fn unchanged(planned: &board::Runs, now: &board::Runs) -> Result<()> {
    if planned == now {
        return Ok(());
    }
    let (ran, runs) = (planned.word(), now.word());
    if ran == runs {
        bail!("the board changed since it was checked; nothing was written");
    }
    bail!(
        "the board changed since it was checked: it ran {ran}, it runs {runs}; nothing was written"
    )
}

/// The firmware this build carries for `named`, with its bootloader update if `bootloader`.
pub fn carried(images: &images::Images, named: &ZephyrBoard, bootloader: bool) -> Result<Files> {
    let (name, bytes) = images
        .firmware(named)
        .with_context(|| format!("this spare-dongle carries no firmware for {named}"))?;
    let image = uf2::image(bytes)
        .with_context(|| format!("{name} in this spare-dongle is not usable firmware"))?;
    let update = bootloader
        .then(|| carried_update(images, named))
        .transpose()?;
    Files::new(image, update, name.to_string())
}

pub fn carried_update(images: &images::Images, board: &ZephyrBoard) -> Result<bootloader::Update> {
    let bytes = images
        .bootloader_update(board)
        .with_context(|| format!("this spare-dongle carries no bootloader update for {board}"))?;
    bootloader::update(bytes)
}

/// Reported in the order the runner takes them.
pub enum Step {
    /// The board still runs what it was checked against. The run restarts and writes it only after
    /// this step.
    Found,
    InstallingBootloader {
        tag: String,
    },
    DriveSettling,
    /// The Adafruit bootloader erases before it takes the first bytes of an image.
    Erasing,
    /// Bytes sent of the image being uploaded.
    Uploading {
        done: usize,
        total: usize,
    },
    UploadDone,
    BootloaderInstalled {
        tag: String,
    },
    /// The firmware's watchdog restarted the bootloader while it erased.
    UploadingAgain,
    /// A dongle restarted for its conversion waits in Nordic's bootloader, under another serial.
    RestartedAs {
        serial: String,
    },
    /// The installer runs, and the board has yet to come back as a new one.
    Converting,
}

/// What the board runs once it is back: its status and identity, or why its status did not read.
pub type Reached = std::result::Result<(Status, Running), VersionMismatch>;

/// Finds the plan's board again and checks it still runs what the plan was checked against, then
/// restarts it into its bootloader if needed, checks the image fits the bootloader reached,
/// installs the bootloader update if planned, uploads, waits for the board by serial and reads it.
pub fn run(plan: Plan, report: &mut dyn FnMut(Step)) -> Result<Reached> {
    let Plan {
        files: Files { image, update, .. },
        board,
        runs,
    } = plan;
    let board = &refind(&board, &runs, report)?;
    let (loader, port) = board::into_bootloader(board)?;
    check_fits(board::app_start(loader), image.loader)
        .context("the board stays in its bootloader until firmware built for it is flashed")?;
    let image = image.bytes;
    let port = match &update {
        Some(update) => install_bootloader(&board.serial, &port, update, report)?,
        None => port,
    };
    match loader {
        Loader::Adafruit => upload_adafruit(&board.serial, &port, &image, report).context(
            "the upload broke off; the board stays in its bootloader until it is unplugged and \
             plugged back in, then run flash again",
        ),
        Loader::Nordic => sdfu::upload(&mut open_bootloader(&port)?, &image, &mut |done, total| {
            report(Step::Uploading { done, total })
        })
        .context(
            "the upload broke off; the board stays in its bootloader, even across a replug, \
             until flash runs again",
        ),
    }?;
    report(Step::UploadDone);
    board::wait_for(&board.serial, State::Dongle, RETURN_WAIT).context(
        "the board did not come back after flashing; if a replug doesn't bring it back, this \
         firmware can't run on it",
    )?;
    let mut dongle = dongle::open_unchecked(Some(&board.serial))?;
    Ok(match dongle.read_status()? {
        Ok(status) => Ok((status, dongle.board()?.running()?)),
        Err(mismatch) => Err(mismatch),
    })
}

pub(crate) fn open_bootloader(port: &str) -> Result<Box<dyn serialport::SerialPort>> {
    let mut bootloader = board::open_port(port, 115_200)?;
    bootloader
        .write_data_terminal_ready(true)
        .context("raising DTR")?;
    Ok(bootloader)
}

/// Returns the port of the new bootloader, which waits for firmware since the update overwrote
/// the old.
fn install_bootloader(
    serial: &str,
    port: &str,
    update: &bootloader::Update,
    report: &mut dyn FnMut(Step),
) -> Result<String> {
    report(Step::InstallingBootloader {
        tag: update.tag.clone(),
    });
    upload(serial, port, dfu::Target::Bootloader, &update.image, report).context(
        "the bootloader update broke off; the board keeps its old bootloader and waits in it, \
         so run flash again",
    )?;
    report(Step::UploadDone);
    let port = board::back_in_bootloader(serial).context(
        "the board did not come back after its bootloader update; if it waits in its old \
         bootloader the update did not take, so run flash again",
    )?;
    report(Step::BootloaderInstalled {
        tag: update.tag.clone(),
    });
    Ok(port)
}

fn upload_adafruit(
    serial: &str,
    port: &str,
    image: &[u8],
    report: &mut dyn FnMut(Step),
) -> Result<()> {
    match upload(serial, port, dfu::Target::Application, image, report) {
        // A dongle's watchdog cannot be stopped and keeps counting in the bootloader, which does
        // not feed it while it erases; after that restart no watchdog runs.
        Err(e) if e.is::<dfu::LostWhileErasing>() => {
            report(Step::UploadingAgain);
            upload(
                serial,
                &board::back_in_bootloader(serial)?,
                dfu::Target::Application,
                image,
                report,
            )
        }
        other => other,
    }
}

fn upload(
    serial: &str,
    port: &str,
    target: dfu::Target,
    image: &[u8],
    report: &mut dyn FnMut(Step),
) -> Result<()> {
    if board::may_show_drive(serial) {
        report(Step::DriveSettling);
        std::thread::sleep(DRIVE_SETTLE);
    }
    let mut bootloader = open_bootloader(port)?;
    report(Step::Erasing);
    dfu::upload(
        &mut bootloader,
        target,
        image,
        &mut std::thread::sleep,
        &mut |done, total| report(Step::Uploading { done, total }),
    )
}

/// An image that does not name its board passes.
fn check_board(runs: &board::Runs, release: Option<&uf2::Release>) -> Result<()> {
    if let Some(release) = release {
        let which = runs.which();
        ensure!(
            which.takes(&release.board),
            "this firmware is built for {}; the board is {}",
            release.board,
            which.prose()
        );
    }
    Ok(())
}

pub fn named_for_bootloader<R>(release: Option<R>) -> Result<R> {
    release.context("--bootloader needs firmware that names its board; this firmware does not")
}

fn check_update(
    update: &bootloader::Update,
    release: Option<&uf2::Release>,
    image: Loader,
) -> Result<()> {
    ensure!(
        image == Loader::Adafruit,
        "--bootloader installs over an Adafruit bootloader, and this firmware is for {}; to \
         convert a HOLYIOT under it, run spare-dongle flash with no file",
        board::loader_name(image)
    );
    let release = named_for_bootloader(release)?;
    ensure!(
        update.board == release.board,
        "the bootloader update is for {}; the firmware is for {}",
        update.board,
        release.board
    );
    Ok(())
}

fn check_fits(carried: u32, image: Loader) -> Result<()> {
    let loader = board::loader_at(carried);
    let under = loader.map_or(String::new(), |l| {
        format!(" under {}", board::loader_name(l))
    });
    let convert = if loader == Some(Loader::Nordic) {
        ". To convert a HOLYIOT under it, run spare-dongle flash with no file"
    } else {
        ""
    };
    ensure!(
        carried == board::app_start(image),
        "this firmware is built for {} and starts at {:#x}; the board puts firmware at \
         {carried:#x}{under}{convert}",
        board::loader_name(image),
        board::app_start(image),
    );
    Ok(())
}

/// The board to flash as: the one asked for, or the one the board's firmware or bootloader names.
pub enum BoardChoice {
    Use(ZephyrBoard),
    /// The boards its bootloader may be, which only the user can tell apart.
    Ask(Vec<ZephyrBoard>),
}

pub fn board_choice(which: &board::Which, asked: Option<&ZephyrBoard>) -> Result<BoardChoice> {
    match which {
        board::Which::Named(named) => Ok(BoardChoice::Use(asked.unwrap_or(named).clone())),
        board::Which::Family(_) => {
            let boards: Vec<ZephyrBoard> = which.boards().into_iter().cloned().collect();
            match asked {
                None => match boards.as_slice() {
                    [only] => Ok(BoardChoice::Use(only.clone())),
                    _ => Ok(BoardChoice::Ask(boards)),
                },
                Some(asked) if boards.contains(asked) => Ok(BoardChoice::Use(asked.clone())),
                Some(asked) => bail!(
                    "{asked} is not one of the boards it may be: {}",
                    which.prose()
                ),
            }
        }
        board::Which::Unknown => match asked {
            Some(asked) => Ok(BoardChoice::Use(asked.clone())),
            None => bail!("the tool cannot tell which board it is; say which with --board"),
        },
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;

    pub fn image() -> uf2::Image {
        uf2::image(&uf2::testing::block(
            0x26000,
            &[0xee; 256],
            uf2::NRF52840_FAMILY,
        ))
        .unwrap()
    }

    pub fn named(board: &ZephyrBoard) -> String {
        format!("spare-dongle-0.15.0-{board}.uf2")
    }

    pub fn a_board() -> board::Board {
        board::Board {
            serial: "AA".into(),
            kind: board::Kind::Dongle,
        }
    }

    pub fn running(board: &ZephyrBoard) -> board::Runs {
        board::Runs::SpareDongle {
            board: board.clone(),
            identity: None,
        }
    }

    pub fn update_for(board: &ZephyrBoard) -> bootloader::Update {
        bootloader::Update {
            board: board.clone(),
            tag: "0.11.0-spare.1".into(),
            image: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::protocol::{HOLYIOT, PRO_MICRO, SUPERMINI, ZephyrBoard, zephyr_board};

    #[test]
    fn a_plan_refuses_a_board_that_changed_since_it_was_checked() {
        let planned = running(&PRO_MICRO);
        let now = board::Runs::Loader {
            shown: board::Shown::Stock,
            factory: false,
        };
        let err = unchanged(&planned, &now).err().unwrap().to_string();
        assert!(err.contains("changed since it was checked"), "{err}");
        assert!(err.contains("nothing was written"), "{err}");
        assert!(unchanged(&planned, &planned).is_ok());
    }

    #[test]
    fn a_change_the_boards_word_cannot_show_is_not_named_twice() {
        let loader = |shown| board::Runs::Loader {
            shown,
            factory: false,
        };
        let err = unchanged(
            &loader(board::Shown::Stock),
            &loader(board::Shown::Fork(PRO_MICRO.clone())),
        )
        .err()
        .unwrap()
        .to_string();
        assert_eq!(
            err,
            "the board changed since it was checked; nothing was written"
        );
    }

    #[test]
    fn the_files_are_checked_before_a_board_is_needed() {
        let err = Files::new(image(), Some(update_for(&PRO_MICRO)), named(&SUPERMINI))
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("promicro_nrf52840") && err.contains("supermini_nrf52840"),
            "{err}"
        );
    }

    #[test]
    fn a_plan_refuses_firmware_for_another_board() {
        let files = Files::new(image(), None, named(&HOLYIOT)).unwrap();
        assert_eq!(
            plan(files, a_board(), running(&PRO_MICRO))
                .err()
                .unwrap()
                .to_string(),
            "this firmware is built for holyiot_nrf52840_usb; the board is promicro_nrf52840"
        );
    }

    #[test]
    fn a_plan_refuses_firmware_the_board_does_not_fit() {
        let files = Files::new(image(), None, "zephyr.uf2".into()).unwrap();
        let nordic = board::Runs::Loader {
            shown: board::Shown::Nordic,
            factory: false,
        };
        assert_eq!(
            plan(files, a_board(), nordic).err().unwrap().to_string(),
            "this firmware is built for the Adafruit UF2 bootloader and starts at 0x26000; the \
             board puts firmware at 0x1000 under Nordic's USB DFU bootloader. To convert a HOLYIOT \
             under it, run spare-dongle flash with no file"
        );
    }

    #[test]
    fn a_plan_keeps_the_files() {
        let files = Files::new(image(), Some(update_for(&SUPERMINI)), named(&SUPERMINI)).unwrap();
        let planned = plan(files, a_board(), running(&SUPERMINI)).unwrap();
        assert_eq!(
            planned.files().flashing().bootloader,
            Some("0.11.0-spare.1")
        );
    }

    fn release_for(board: &ZephyrBoard) -> uf2::Release {
        uf2::Release {
            version: [0, 15, 0],
            board: board.clone(),
        }
    }

    #[test]
    fn an_update_for_the_images_board_passes() {
        assert!(
            check_update(
                &update_for(&SUPERMINI),
                Some(&release_for(&SUPERMINI)),
                Loader::Adafruit
            )
            .is_ok()
        );
    }

    #[test]
    fn an_update_for_another_board_is_refused() {
        let err = check_update(
            &update_for(&PRO_MICRO),
            Some(&release_for(&SUPERMINI)),
            Loader::Adafruit,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("promicro_nrf52840") && err.contains("supermini_nrf52840"),
            "{err}"
        );
    }

    #[test]
    fn an_update_beside_firmware_for_nordics_bootloader_is_refused() {
        let err = check_update(
            &update_for(&HOLYIOT),
            Some(&release_for(&HOLYIOT)),
            Loader::Nordic,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.ends_with("; to convert a HOLYIOT under it, run spare-dongle flash with no file"),
            "{err}"
        );
    }

    #[test]
    fn an_update_beside_an_image_that_names_no_board_is_refused() {
        assert!(check_update(&update_for(&SUPERMINI), None, Loader::Adafruit).is_err());
    }

    #[test]
    fn firmware_starting_elsewhere_than_the_boards_is_refused() {
        assert_eq!(
            check_fits(0x26000, Loader::Nordic).unwrap_err().to_string(),
            "this firmware is built for Nordic's USB DFU bootloader and starts at 0x1000; the \
             board puts firmware at 0x26000 under the Adafruit UF2 bootloader"
        );
        assert_eq!(
            check_fits(0x27000, Loader::Adafruit)
                .unwrap_err()
                .to_string(),
            "this firmware is built for the Adafruit UF2 bootloader and starts at 0x26000; the \
             board puts firmware at 0x27000"
        );
        assert_eq!(
            check_fits(0x1000, Loader::Adafruit)
                .unwrap_err()
                .to_string(),
            "this firmware is built for the Adafruit UF2 bootloader and starts at 0x26000; the \
             board puts firmware at 0x1000 under Nordic's USB DFU bootloader. To convert a HOLYIOT \
             under it, run spare-dongle flash with no file"
        );
        assert!(check_fits(0x1000, Loader::Nordic).is_ok());
        assert!(check_fits(0x26000, Loader::Adafruit).is_ok());
    }

    fn in_fork(board: &ZephyrBoard) -> board::Runs {
        board::Runs::Loader {
            shown: board::Shown::Fork(board.clone()),
            factory: false,
        }
    }

    #[test]
    fn a_holyiot_takes_only_its_own_image_in_the_fork_and_running() {
        let promicro = uf2::Release {
            version: [0, 15, 0],
            board: PRO_MICRO.clone(),
        };
        let holyiot = uf2::Release {
            version: [0, 15, 0],
            board: HOLYIOT.clone(),
        };
        let running = board::Runs::SpareDongle {
            board: HOLYIOT.clone(),
            identity: None,
        };
        for runs in [in_fork(&HOLYIOT), running] {
            assert_eq!(
                check_board(&runs, Some(&promicro)).unwrap_err().to_string(),
                "this firmware is built for promicro_nrf52840; the board is holyiot_nrf52840_usb"
            );
            assert!(check_board(&runs, Some(&holyiot)).is_ok());
        }
    }

    #[test]
    fn the_pro_micro_and_supermini_take_each_others_images_in_the_fork() {
        let supermini = uf2::Release {
            version: [0, 15, 0],
            board: SUPERMINI.clone(),
        };
        assert!(check_board(&in_fork(&PRO_MICRO), Some(&supermini)).is_ok());
    }

    #[test]
    fn firmware_for_another_board_is_refused_before_the_board_restarts() {
        let holyiot = uf2::Release {
            version: [0, 13, 0],
            board: HOLYIOT.clone(),
        };
        let promicro_dongle = board::Runs::SpareDongle {
            board: PRO_MICRO.clone(),
            identity: None,
        };
        assert_eq!(
            check_board(&promicro_dongle, Some(&holyiot))
                .unwrap_err()
                .to_string(),
            "this firmware is built for holyiot_nrf52840_usb; the board is promicro_nrf52840"
        );
        let nordic = board::Runs::Loader {
            shown: board::Shown::Nordic,
            factory: false,
        };
        assert!(check_board(&nordic, Some(&holyiot)).is_ok());
        assert!(check_board(&board::Runs::Unread, Some(&holyiot)).is_ok());
        assert!(check_board(&promicro_dongle, None).is_ok());
        let other_dongle = board::Runs::SpareDongle {
            board: zephyr_board(b"other_board").unwrap(),
            identity: None,
        };
        let promicro = uf2::Release {
            version: [0, 13, 0],
            board: PRO_MICRO.clone(),
        };
        assert!(check_board(&other_dongle, Some(&promicro)).is_err());
    }

    #[test]
    fn firmware_for_a_board_on_the_same_bootloader_is_flashed_and_another_bootloaders_is_not() {
        let supermini = uf2::Release {
            version: [0, 15, 0],
            board: SUPERMINI.clone(),
        };
        let dongle = |board: &ZephyrBoard| board::Runs::SpareDongle {
            board: board.clone(),
            identity: None,
        };
        let adafruit = board::Runs::Loader {
            shown: board::Shown::Stock,
            factory: false,
        };
        assert!(check_board(&dongle(&PRO_MICRO), Some(&supermini)).is_ok());
        assert!(check_board(&adafruit, Some(&supermini)).is_ok());
        assert_eq!(
            check_board(&dongle(&HOLYIOT), Some(&supermini))
                .unwrap_err()
                .to_string(),
            "this firmware is built for supermini_nrf52840; the board is holyiot_nrf52840_usb"
        );
        let holyiot = uf2::Release {
            version: [0, 15, 0],
            board: HOLYIOT.clone(),
        };
        assert_eq!(
            check_board(&adafruit, Some(&holyiot))
                .unwrap_err()
                .to_string(),
            "this firmware is built for holyiot_nrf52840_usb; the board is promicro_nrf52840 or \
             supermini_nrf52840"
        );
    }
}
