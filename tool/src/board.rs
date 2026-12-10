use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::device::{self, Refused, dongles};
use crate::format::version;
use crate::platform::{usable_port, wait_for_access};
use crate::protocol::{Action, BoardReply, ErrorCode, Loader};

const ADAFRUIT: u16 = 0x239a;
const BOOTLOADER: u16 = 0x00b3;
const NORDIC: u16 = 0x1915;
const NORDIC_BOOTLOADER: u16 = 0x521f;
const FACTORY_PROGRAM: u16 = 0x8029;
const POLL: Duration = Duration::from_millis(200);
const BOOTLOADER_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Dongle,
    Bootloader,
    Factory,
}

/// Right after S140 6.x for Adafruit's, right after the MBR for Nordic's.
pub fn app_start(loader: Loader) -> u32 {
    match loader {
        Loader::Adafruit => 0x26000,
        Loader::Nordic => 0x1000,
    }
}

pub fn loader_at(start: u32) -> Option<Loader> {
    Loader::ALL.into_iter().find(|&l| app_start(l) == start)
}

pub fn loader_name(loader: Loader) -> &'static str {
    match loader {
        Loader::Adafruit => "the Adafruit UF2 bootloader",
        Loader::Nordic => "Nordic's USB DFU bootloader",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Dongle,
    Bootloader(Loader, String),
    Factory(String),
}

impl Kind {
    /// The bootloader the board's USB identity shows.
    fn loader(&self) -> Option<Loader> {
        match self {
            Kind::Dongle => None,
            Kind::Bootloader(loader, _) => Some(*loader),
            Kind::Factory(_) => Some(Loader::Adafruit),
        }
    }

    pub fn state(&self) -> State {
        match self {
            Kind::Dongle => State::Dongle,
            Kind::Bootloader(..) => State::Bootloader,
            Kind::Factory(_) => State::Factory,
        }
    }
}

/// A board as listed: its USB serial may be missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub serial: Option<String>,
    pub kind: Kind,
}

/// A board the tool can act on, followed across restarts by its USB serial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub serial: String,
    pub kind: Kind,
}

fn port_kind(vid: u16, pid: u16, port: String) -> Option<Kind> {
    match (vid, pid) {
        (ADAFRUIT, BOOTLOADER) => Some(Kind::Bootloader(Loader::Adafruit, port)),
        (NORDIC, NORDIC_BOOTLOADER) => Some(Kind::Bootloader(Loader::Nordic, port)),
        (ADAFRUIT, FACTORY_PROGRAM) => Some(Kind::Factory(port)),
        _ => None,
    }
}

/// Every board this tool acts on: the running dongle through its diagnostic interface, boards
/// in their bootloader or factory program through their serial ports.
pub fn find() -> Result<Vec<Found>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    let mut found: Vec<Found> = dongles(&api)
        .map(|d| Found {
            serial: d.serial_number().map(str::to_string),
            kind: Kind::Dongle,
        })
        .collect();
    for p in serialport::available_ports().context("listing serial ports")? {
        let serialport::SerialPortType::UsbPort(usb) = p.port_type else {
            continue;
        };
        if !usable_port(&p.port_name) {
            continue;
        }
        let Some(kind) = port_kind(usb.vid, usb.pid, p.port_name) else {
            continue;
        };
        found.push(Found {
            serial: usb.serial_number,
            kind,
        });
    }
    Ok(found)
}

pub fn pick(found: Vec<Found>, serial: Option<&str>) -> Result<Board> {
    let mut found: Vec<_> = found
        .into_iter()
        .filter(|f| serial.is_none_or(|s| f.serial.as_deref() == Some(s)))
        .collect();
    match found.len() {
        0 => bail!(
            "no board found: plug in a {}, a board in its bootloader, or a new board \
             running its factory program; any other board enters its bootloader when RST is \
             shorted to GND twice quickly",
            crate::PRODUCT
        ),
        1 => {
            let Found { serial, kind } = found.remove(0);
            match serial {
                Some(serial) => Ok(Board { serial, kind }),
                None => bail!(
                    "the board at {} reports no USB serial number, so it can't be followed \
                     through its restart",
                    location(&kind)
                ),
            }
        }
        n => {
            let names: Vec<_> = found
                .iter()
                .map(|f| match &f.serial {
                    Some(s) => s.clone(),
                    None => format!("(no serial, {})", location(&f.kind)),
                })
                .collect();
            bail!(
                "{n} boards found; pick one with --serial: {}",
                names.join(", ")
            )
        }
    }
}

/// A line of `boards` is the serial, the name and what the board runs, split by spaces.
pub fn listing(serial: &str, name: &str, running: &str) -> String {
    format!("{serial} {name} {running}")
}

/// The boards `--serial` can pick: one without a serial can't be followed through a restart.
pub fn pickable(found: Vec<Found>) -> Vec<Board> {
    found
        .into_iter()
        .filter_map(|Found { serial, kind }| {
            Some(Board {
                serial: serial?,
                kind,
            })
        })
        .collect()
}

fn location(kind: &Kind) -> &str {
    match kind {
        Kind::Dongle => "the diagnostic interface",
        Kind::Bootloader(_, port) | Kind::Factory(port) => port,
    }
}

pub fn wait_for(serial: &str, state: State, timeout: Duration) -> Result<Board> {
    let deadline = Instant::now() + timeout;
    loop {
        let hit = find()?
            .into_iter()
            .find(|f| f.serial.as_deref() == Some(serial) && f.kind.state() == state);
        if let Some(f) = hit {
            return Ok(Board {
                serial: serial.to_string(),
                kind: f.kind,
            });
        }
        if Instant::now() > deadline {
            bail!("the board {serial} did not appear {state:?} within {timeout:?}");
        }
        std::thread::sleep(POLL);
    }
}

/// Restarts `board` into its bootloader if it is not there yet, and returns the bootloader and
/// its serial port.
pub fn into_bootloader(board: &Board) -> Result<(Loader, String)> {
    let (loader, port) = match &board.kind {
        Kind::Bootloader(loader, port) => (*loader, port.clone()),
        Kind::Dongle => {
            device::open_unchecked(Some(&board.serial))?.action(Action::Bootloader)?;
            bootloader_port(
                &board.serial,
                "the dongle did not restart into its bootloader",
            )?
        }
        Kind::Factory(port) => {
            // The Arduino core restarts into the bootloader when its port is opened at 1200 baud.
            drop(open_port(port, 1200)?);
            bootloader_port(
                &board.serial,
                "the board did not restart into its bootloader; short RST to GND twice and run flash again",
            )?
        }
    };
    Ok((loader, port))
}

/// Waits for a board whose bootloader restarted on its own, and returns the bootloader's
/// serial port.
pub fn back_in_bootloader(serial: &str) -> Result<String> {
    let (_, port) = bootloader_port(serial, "the board did not come back in its bootloader")?;
    Ok(port)
}

fn bootloader_port(serial: &str, failure: &'static str) -> Result<(Loader, String)> {
    match wait_for(serial, State::Bootloader, BOOTLOADER_WAIT)
        .context(failure)?
        .kind
    {
        Kind::Bootloader(loader, port) => Ok((loader, port)),
        other => bail!(
            "the board {serial} appeared as {:?}, not in its bootloader",
            other.state()
        ),
    }
}

/// A running dongle that does not report where its firmware starts, as before 0.12.0, gives `None`
/// and is checked only once it is in its bootloader: `flash` is the way out of any firmware.
pub fn carried_start(board: &Board) -> Result<Option<u32>> {
    match &board.kind {
        Kind::Dongle => Ok(reported_start(
            device::open_unchecked(Some(&board.serial))?.board(),
        )),
        Kind::Bootloader(_, port) | Kind::Factory(port) => {
            wait_for_access(port)?;
            Ok(board.kind.loader().map(app_start))
        }
    }
}

fn reported_start(reply: Result<BoardReply>) -> Option<u32> {
    Some(reply.ok()?.identity?.image_start)
}

const PRO_MICRO: &str = "promicro_nrf52840";

/// Each bootloader comes on one board.
fn loader_board(loader: Loader) -> &'static str {
    match loader {
        Loader::Adafruit => PRO_MICRO,
        Loader::Nordic => "holyiot_nrf52840_usb",
    }
}

/// The board the release names a firmware image for.
pub fn name(board: &Board) -> Result<String> {
    Ok(described(board)?.0)
}

/// The board the release names a firmware image for, and in one word what it runs.
pub fn described(board: &Board) -> Result<(String, String)> {
    match board.kind.loader() {
        Some(loader) => {
            let running = match board.kind {
                Kind::Factory(_) => "factory",
                _ => "bootloader",
            };
            Ok((loader_board(loader).to_string(), running.into()))
        }
        None => reported(device::open_unchecked(Some(&board.serial))?.board()),
    }
}

/// Firmware from before the command ran only on the Pro Micro.
fn reported(reply: Result<BoardReply>) -> Result<(String, String)> {
    match reply {
        Ok(BoardReply { name, identity }) => {
            let running = identity.map_or("older".into(), |i| version(i.firmware_version));
            Ok((name, running))
        }
        Err(e)
            if e.downcast_ref::<Refused>()
                .is_some_and(|r| r.code == Ok(ErrorCode::UnknownCommand)) =>
        {
            Ok((PRO_MICRO.to_string(), "older".into()))
        }
        Err(e) => Err(e),
    }
}

pub fn open_port(path: &str, baud: u32) -> Result<Box<dyn serialport::SerialPort>> {
    wait_for_access(path)?;
    serialport::new(path, baud)
        .timeout(Duration::from_millis(100))
        .open()
        .with_context(|| format!("opening {path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::tests::{dongle_answering, dongle_refusing};
    use crate::protocol::tests::fixture;

    const RELEASE: &str = include_str!("../../.github/workflows/release.yml");
    const INSTALLER: &str = include_str!("../../tools/get.sh");

    fn found(kind: Kind, serial: Option<&str>) -> Found {
        Found {
            serial: serial.map(str::to_string),
            kind,
        }
    }

    #[test]
    fn only_the_bootloaders_and_the_factory_program_are_taken_from_serial_ports() {
        let port = || "/dev/ttyACM0".to_string();
        assert_eq!(
            port_kind(0x239a, 0x00b3, port()),
            Some(Kind::Bootloader(Loader::Adafruit, port()))
        );
        assert_eq!(
            port_kind(0x1915, 0x521f, port()),
            Some(Kind::Bootloader(Loader::Nordic, port()))
        );
        assert_eq!(
            port_kind(0x239a, 0x8029, port()),
            Some(Kind::Factory(port()))
        );
        assert_eq!(port_kind(0x239a, 0x0029, port()), None);
        assert_eq!(port_kind(0x2fe3, 0x4e44, port()), None);
    }

    fn answering(reply: &str) -> (String, String) {
        reported(dongle_answering(fixture(reply)).board()).unwrap()
    }

    fn refusing(code: ErrorCode) -> Result<(String, String)> {
        reported(dongle_refusing(code).board())
    }

    fn pair(name: &str, running: &str) -> (String, String) {
        (name.into(), running.into())
    }

    #[test]
    fn a_dongle_refusing_the_command_for_another_reason_is_an_error() {
        assert!(refusing(ErrorCode::Store).is_err());
    }

    #[test]
    fn a_running_dongle_reports_its_version() {
        assert_eq!(
            answering("frozen/board-2.hex"),
            pair("promicro_nrf52840", "0.12.0")
        );
    }

    #[test]
    fn a_dongle_without_a_version_runs_older_firmware_and_one_without_the_command_is_a_pro_micro() {
        assert_eq!(
            answering("frozen/board.hex"),
            pair("holyiot_nrf52840_usb", "older")
        );
        assert_eq!(
            refusing(ErrorCode::UnknownCommand).unwrap(),
            pair("promicro_nrf52840", "older")
        );
    }

    #[test]
    fn each_bootloaders_board_is_released_and_named_as_its_build_names_it() {
        let released = RELEASE
            .lines()
            .find_map(|l| l.trim().strip_prefix("BOARDS: "))
            .unwrap();
        let mut released: Vec<_> = released
            .split_whitespace()
            .map(|b| b.split('/').next().unwrap())
            .collect();
        let mut named = Loader::ALL.map(loader_board);
        released.sort();
        named.sort();
        assert_eq!(released, named);
        let holyiot = include_str!("../../boards/holyiot/holyiot_nrf52840_usb/board.yml");
        assert_eq!(
            holyiot.lines().find_map(|l| l.strip_prefix("  name: ")),
            Some(loader_board(Loader::Nordic))
        );
    }

    #[test]
    fn the_installer_downloads_the_files_the_release_names() {
        let release = RELEASE;
        let installer = INSTALLER;
        let assigned = |key: &str| {
            installer
                .lines()
                .find_map(|l| l.trim_start().strip_prefix(key))
                .unwrap()
                .trim_matches('"')
                .replace("$name", "spare-dongle")
                .replace("$version", "1.2.3")
        };

        let image = release.lines().find(|l| l.contains("zephyr.uf2")).unwrap();
        let image = image.rsplit('"').nth(1).unwrap();
        assert_eq!(
            assigned("firmware=").replace("$board", "holyiot_nrf52840_usb"),
            image
                .replace("$VERSION", "1.2.3")
                .replace("$name", "holyiot_nrf52840_usb")
        );

        let mut dir = None;
        let archives: Vec<String> = release
            .lines()
            .filter_map(|l| {
                let l = l.trim();
                if let Some(d) = l.strip_prefix("DIR: ") {
                    dir = Some(d.replace("${{ needs.check.outputs.version }}", "1.2.3"));
                    return None;
                }
                let archive = l.strip_prefix("tar czf \"")?.split('"').next()?;
                Some(archive.replace("$DIR", dir.as_deref()?))
            })
            .collect();
        let platforms: Vec<_> = installer
            .lines()
            .filter_map(|l| l.split_once("platform=\"")?.1.split('"').next())
            .collect();
        assert!(!platforms.is_empty());
        for platform in platforms {
            let archive = assigned("archive=")
                .replace("$dir", &assigned("dir="))
                .replace("$platform", platform);
            assert!(archives.contains(&archive), "{archive} in {archives:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_installer_reads_a_boards_line_as_the_tool_writes_it() {
        let split = INSTALLER
            .lines()
            .find(|l| l.starts_with("split_board()"))
            .unwrap();
        let script = format!(
            "{split}\nsplit_board \"$1\"\nprintf '%s|%s|%s' \"$serial\" \"$board\" \"$running\""
        );
        let read = |line: &str| {
            let out = std::process::Command::new("sh")
                .args(["-c", &script, "sh", line])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(
            read(&listing("BDE2639D26E13345", "promicro_nrf52840", "0.12.0")),
            "BDE2639D26E13345|promicro_nrf52840|0.12.0"
        );
    }

    #[test]
    fn a_board_without_its_firmware_running_is_named_by_its_bootloader_and_says_so() {
        let named = |kind| {
            described(&Board {
                serial: "S".into(),
                kind,
            })
            .unwrap()
        };
        let port = || "/dev/ttyACM0".to_string();
        assert_eq!(
            named(Kind::Bootloader(Loader::Nordic, port())),
            pair("holyiot_nrf52840_usb", "bootloader")
        );
        assert_eq!(
            named(Kind::Bootloader(Loader::Adafruit, port())),
            pair("promicro_nrf52840", "bootloader")
        );
        assert_eq!(
            named(Kind::Factory(port())),
            pair("promicro_nrf52840", "factory")
        );
    }

    #[test]
    fn a_running_dongle_reports_where_its_firmware_starts_from_board_format_2_on() {
        let read = |reply| reported_start(dongle_answering(reply).board());
        assert_eq!(read(fixture("frozen/board-2.hex")), Some(0x26000));
        assert_eq!(read(fixture("frozen/board.hex")), None);
        assert_eq!(
            reported_start(dongle_refusing(ErrorCode::UnknownCommand).board()),
            None
        );
    }

    #[test]
    fn a_board_in_a_bootloader_or_its_factory_program_names_its_bootloader() {
        let port = || "/dev/ttyACM0".to_string();
        assert_eq!(Kind::Dongle.loader(), None);
        assert_eq!(
            Kind::Bootloader(Loader::Nordic, port()).loader(),
            Some(Loader::Nordic)
        );
        assert_eq!(Kind::Factory(port()).loader(), Some(Loader::Adafruit));
    }

    #[test]
    fn kind_reports_its_state() {
        assert_eq!(Kind::Dongle.state(), State::Dongle);
        assert_eq!(
            Kind::Bootloader(Loader::Adafruit, "/dev/ttyACM0".into()).state(),
            State::Bootloader
        );
        assert_eq!(Kind::Factory("/dev/ttyACM0".into()).state(), State::Factory);
    }

    #[test]
    fn one_board_is_picked() {
        let f = found(
            Kind::Bootloader(Loader::Adafruit, "/dev/ttyACM0".into()),
            Some("AB"),
        );
        let b = pick(vec![f.clone()], None).unwrap();
        assert_eq!(b.serial, "AB");
        assert_eq!(b.kind, f.kind);
    }

    #[test]
    fn no_board_names_the_double_reset() {
        let err = pick(vec![], None).unwrap_err();
        assert!(err.to_string().contains("RST"), "{err}");
    }

    #[test]
    fn a_serial_that_matches_nothing_finds_no_board() {
        let err = pick(vec![found(Kind::Dongle, Some("AA"))], Some("ZZ")).unwrap_err();
        assert!(err.to_string().contains("no board found"), "{err}");
    }

    #[test]
    fn a_board_without_a_serial_is_refused() {
        let err = pick(
            vec![found(Kind::Factory("/dev/ttyACM0".into()), None)],
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("serial number"), "{err}");
        assert!(err.to_string().contains("/dev/ttyACM0"), "{err}");
    }

    #[test]
    fn boards_lists_each_board_a_serial_can_pick_in_the_order_found() {
        let port = |n| format!("/dev/ttyACM{n}");
        let list = vec![
            found(Kind::Dongle, Some("AA")),
            found(Kind::Bootloader(Loader::Adafruit, port(1)), None),
            found(Kind::Bootloader(Loader::Nordic, port(2)), Some("BB")),
        ];
        assert_eq!(
            pickable(list),
            vec![
                Board {
                    serial: "AA".into(),
                    kind: Kind::Dongle
                },
                Board {
                    serial: "BB".into(),
                    kind: Kind::Bootloader(Loader::Nordic, port(2))
                },
            ]
        );
    }

    #[test]
    fn several_boards_need_a_serial() {
        let list = vec![
            found(Kind::Dongle, Some("AA")),
            found(Kind::Factory("/dev/ttyACM1".into()), Some("BB")),
            found(
                Kind::Bootloader(Loader::Adafruit, "/dev/ttyACM2".into()),
                None,
            ),
        ];
        let err = pick(list.clone(), None).unwrap_err();
        assert!(
            err.to_string()
                .contains("AA, BB, (no serial, /dev/ttyACM2)"),
            "{err}"
        );
        assert_eq!(pick(list, Some("BB")).unwrap().kind.state(), State::Factory);
    }
}
