use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::access::wait_for_access;
use crate::device::Refused;
use crate::dongle::{self, dongles};
use crate::protocol::{
    BoardReply, ErrorCode, HOLYIOT, Identity, Loader, PRO_MICRO, SUPER52840, ZephyrBoard,
};
use crate::words::version;

struct Known {
    board: &'static ZephyrBoard,
    name: &'static str,
    ships_with: Loader,
    /// Another name shops sell it under, which could be taken for one of the other boards.
    also_sold_as: Option<&'static str>,
    /// Must hold the `UF2_PRODUCT_NAME` in the SpareDongle bootloader fork's board.h for this board,
    /// and every one a release of the fork gave it.
    fork_products: &'static [&'static str],
}

/// In a stock bootloader, boards that ship with the same one look alike and run each other's
/// images.
static KNOWN: [Known; 3] = [
    Known {
        board: &PRO_MICRO,
        name: "Pro Micro",
        ships_with: Loader::Adafruit,
        also_sold_as: Some("SuperMini"),
        fork_products: &["Pro Micro nRF52840"],
    },
    Known {
        board: &SUPER52840,
        name: "Super52840",
        ships_with: Loader::Adafruit,
        also_sold_as: None,
        fork_products: &["Super52840", "SuperMini nRF52840"],
    },
    Known {
        board: &HOLYIOT,
        name: "HOLYIOT",
        ships_with: Loader::Nordic,
        also_sold_as: None,
        fork_products: &["HOLYIOT nRF52840 USB"],
    },
];

fn entry(board: &ZephyrBoard) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.board == board)
}

/// The name a buyer knows the board by; `None` for a board this version does not know.
pub fn name(board: &ZephyrBoard) -> Option<&'static str> {
    entry(board).map(|k| k.name)
}

/// The name a buyer knows `board` by, or its Zephyr name for a board this version does not know.
pub fn display_name(board: &ZephyrBoard) -> &str {
    name(board).unwrap_or(board.as_str())
}

/// The name in a question that asks which board one is.
pub fn pick_name(board: &ZephyrBoard) -> String {
    let name = display_name(board);
    match also_sold_as(board) {
        Some(other) => format!("{name}, also sold as {other}"),
        None => name.to_string(),
    }
}

pub fn also_sold_as(board: &ZephyrBoard) -> Option<&'static str> {
    entry(board).and_then(|k| k.also_sold_as)
}

pub fn known() -> impl Iterator<Item = &'static ZephyrBoard> {
    KNOWN.iter().map(|k| k.board)
}

const FORK_MANUFACTURER: &str = "SpareDongle";

fn loader_of(board: &ZephyrBoard) -> Option<Loader> {
    entry(board).map(|k| k.ships_with)
}

/// Which board a board is, as far as can be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    /// The board its firmware names.
    Named(ZephyrBoard),
    /// Any board that comes with this bootloader.
    Family(Loader),
    /// Its firmware's reply did not read, or its bootloader names no board this version knows.
    Unknown,
}

impl Which {
    /// Whether it runs an image built for `image`: a board runs every image for a board on its
    /// bootloader, and an unknown board is not refused any.
    pub fn takes(&self, image: &ZephyrBoard) -> bool {
        match self {
            Which::Named(board) => {
                board == image || loader_of(board).is_some_and(|l| Which::Family(l).takes(image))
            }
            Which::Family(loader) => loader_of(image) == Some(*loader),
            Which::Unknown => true,
        }
    }

    pub fn boards(&self) -> Vec<&ZephyrBoard> {
        match self {
            Which::Named(board) => vec![board],
            Which::Family(loader) => KNOWN
                .iter()
                .filter(|k| k.ships_with == *loader)
                .map(|k| k.board)
                .collect(),
            Which::Unknown => vec![],
        }
    }

    fn names(&self) -> Vec<&str> {
        self.boards().into_iter().map(ZephyrBoard::as_str).collect()
    }

    /// Whether it may be any of several boards, which look alike in their bootloader.
    pub fn several(&self) -> bool {
        self.names().len() > 1
    }

    pub fn listed(&self) -> String {
        self.names().join(",")
    }

    pub fn named(&self) -> Vec<&'static str> {
        self.boards().into_iter().filter_map(name).collect()
    }

    pub fn prose(&self) -> String {
        self.names().join(" or ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unnamed {
    /// Its USB product string could not be read.
    Unread,
    /// The SpareDongle fork, built for a board this version does not know.
    NewerFork,
}

impl Unnamed {
    pub fn reason(self) -> &'static str {
        match self {
            Unnamed::Unread => {
                "the board's bootloader gave no USB product name, so the tool cannot tell which \
                 board it is"
            }
            Unnamed::NewerFork => {
                "the board's SpareDongle bootloader is for a board this version of spare-dongle \
                 does not know; update spare-dongle"
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Nordic,
    /// An Adafruit bootloader that names no board.
    Stock,
    Fork(ZephyrBoard),
    Unnamed(Unnamed),
}

impl Shown {
    fn loader(&self) -> Loader {
        match self {
            Shown::Nordic => Loader::Nordic,
            Shown::Stock | Shown::Fork(_) | Shown::Unnamed(_) => Loader::Adafruit,
        }
    }

    pub fn which(&self) -> Which {
        match self {
            Shown::Nordic => Which::Family(Loader::Nordic),
            Shown::Stock => Which::Family(Loader::Adafruit),
            Shown::Fork(board) => Which::Named(board.clone()),
            Shown::Unnamed(_) => Which::Unknown,
        }
    }
}

/// The strings a USB device gives without being opened.
#[derive(Clone)]
struct UsbStrings {
    manufacturer: Option<String>,
    product: Option<String>,
}

struct UsbDevice {
    vid: u16,
    pid: u16,
    serial: Option<String>,
    strings: UsbStrings,
    interface_classes: Vec<u8>,
}

const MASS_STORAGE: u8 = 0x08;

/// The OS lists a board's interfaces one by one, the port's before the drive's.
const INTERFACES_LISTED: Duration = Duration::from_millis(200);

/// Whether a board whose port just appeared shows its bootloader's drive, or the OS does not list
/// enough to tell.
pub(crate) fn may_show_drive(serial: &str) -> bool {
    std::thread::sleep(INTERFACES_LISTED);
    usb_devices().map_or(true, |usb| drive_in(&usb, serial))
}

fn drive_in(usb: &[UsbDevice], serial: &str) -> bool {
    usb.iter()
        .find(|d| d.serial.as_deref() == Some(serial))
        .is_none_or(|d| {
            d.interface_classes.is_empty() || d.interface_classes.contains(&MASS_STORAGE)
        })
}

fn strings_for<'a>(
    usb: &'a [UsbDevice],
    vid: u16,
    pid: u16,
    serial: Option<&str>,
) -> Option<&'a UsbStrings> {
    let serial = serial?;
    usb.iter()
        .find(|d| d.vid == vid && d.pid == pid && d.serial.as_deref() == Some(serial))
        .map(|d| &d.strings)
}

/// The strings are the OS's cache from enumeration, so no device is opened; on Windows the
/// manufacturer is not among them.
fn usb_devices() -> Result<Vec<UsbDevice>> {
    use nusb::MaybeFuture;
    Ok(nusb::list_devices()
        .wait()
        .context("listing USB devices")?
        .map(|d| UsbDevice {
            vid: d.vendor_id(),
            pid: d.product_id(),
            serial: d.serial_number().map(str::to_string),
            strings: UsbStrings {
                manufacturer: d.manufacturer_string().map(str::to_string),
                product: d.product_string().map(str::to_string),
            },
            interface_classes: d.interfaces().map(nusb::InterfaceInfo::class).collect(),
        })
        .collect())
}

fn listed_once(listed: &mut Option<Vec<UsbDevice>>) -> Result<&[UsbDevice]> {
    if listed.is_none() {
        *listed = Some(usb_devices()?);
    }
    Ok(listed.as_deref().unwrap_or_default())
}

fn shown(usb: Option<&UsbStrings>) -> Shown {
    let Some(product) = usb.and_then(|u| u.product.as_deref()) else {
        return Shown::Unnamed(Unnamed::Unread);
    };
    if let Some(k) = KNOWN.iter().find(|k| k.fork_products.contains(&product)) {
        return Shown::Fork(k.board.clone());
    }
    if usb.and_then(|u| u.manufacturer.as_deref()) == Some(FORK_MANUFACTURER) {
        return Shown::Unnamed(Unnamed::NewerFork);
    }
    Shown::Stock
}

const ADAFRUIT: u16 = 0x239a;
const BOOTLOADER: u16 = 0x00b3;
const NORDIC: u16 = 0x1915;
const NORDIC_BOOTLOADER: u16 = 0x521f;
const FACTORY_PROGRAM: u16 = 0x8029;
pub(crate) const POLL: Duration = Duration::from_millis(200);
pub(crate) const BOOTLOADER_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Dongle,
    Bootloader,
    Factory,
}

/// Right after S140 6.x for Adafruit's, right after the MBR for Nordic's.
pub(crate) fn app_start(loader: Loader) -> u32 {
    match loader {
        Loader::Adafruit => 0x26000,
        Loader::Nordic => 0x1000,
    }
}

pub(crate) fn loader_at(start: u32) -> Option<Loader> {
    Loader::ALL.into_iter().find(|&l| app_start(l) == start)
}

pub(crate) fn loader_name(loader: Loader) -> &'static str {
    match loader {
        Loader::Adafruit => "the Adafruit UF2 bootloader",
        Loader::Nordic => "Nordic's USB DFU bootloader",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Dongle,
    Bootloader(Shown, String),
    Factory(String),
}

impl Kind {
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

impl Found {
    /// Whether `other` is this board, known by its serial where it has one.
    pub fn same_board(&self, other: &Found) -> bool {
        match (&self.serial, &other.serial) {
            (Some(a), Some(b)) => a == b,
            _ => self == other,
        }
    }
}

/// A board that can be acted on, followed across restarts by its USB serial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub serial: String,
    pub kind: Kind,
}

fn port_kind(
    vid: u16,
    pid: u16,
    port: String,
    strings: impl FnOnce() -> Result<Option<UsbStrings>>,
) -> Result<Option<Kind>> {
    Ok(match (vid, pid) {
        (ADAFRUIT, BOOTLOADER) => Some(Kind::Bootloader(shown(strings()?.as_ref()), port)),
        (NORDIC, NORDIC_BOOTLOADER) => Some(Kind::Bootloader(Shown::Nordic, port)),
        (ADAFRUIT, FACTORY_PROGRAM) => Some(Kind::Factory(port)),
        _ => None,
    })
}

/// macOS lists each USB port twice; the `tty.` side blocks on open until carrier detect.
fn usable_port(name: &str) -> bool {
    !name.starts_with("/dev/tty.")
}

/// Every board that can be acted on: the running dongle through its diagnostic interface, boards
/// in their bootloader or factory program through their serial ports.
pub fn find() -> Result<Vec<Found>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    let mut found: Vec<Found> = dongles(&api)
        .map(|d| Found {
            serial: d.serial_number().map(str::to_string),
            kind: Kind::Dongle,
        })
        .collect();
    let mut listed: Option<Vec<UsbDevice>> = None;
    for p in serialport::available_ports().context("listing serial ports")? {
        let serialport::SerialPortType::UsbPort(usb) = p.port_type else {
            continue;
        };
        if !usable_port(&p.port_name) {
            continue;
        }
        let serial = usb.serial_number.as_deref();
        let strings =
            || Ok(strings_for(listed_once(&mut listed)?, usb.vid, usb.pid, serial).cloned());
        let Some(kind) = port_kind(usb.vid, usb.pid, p.port_name, strings)? else {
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

pub const RETURN_WAIT: Duration = Duration::from_secs(10);

/// A dongle comes back from a restart it was asked for in about 2 s.
pub const RESTART_WAIT: Duration = Duration::from_secs(5);

/// Lists the boards every `POLL` until `pick` takes one from the listing, or `timeout` passes.
pub(crate) fn poll_found<T>(
    timeout: Duration,
    mut pick: impl FnMut(Vec<Found>) -> Option<T>,
) -> Result<Option<T>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(hit) = pick(find()?) {
            return Ok(Some(hit));
        }
        if Instant::now() > deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL);
    }
}

pub(crate) fn wait_for(serial: &str, state: State, timeout: Duration) -> Result<Board> {
    let hit = poll_found(timeout, |found| {
        found
            .into_iter()
            .find(|f| f.serial.as_deref() == Some(serial) && f.kind.state() == state)
    })?;
    let Some(f) = hit else {
        bail!("the board {serial} did not appear {state:?} within {timeout:?}");
    };
    Ok(Board {
        serial: serial.to_string(),
        kind: f.kind,
    })
}

/// Restarts `board` into its bootloader if it is not there yet, and returns the bootloader and
/// its serial port.
pub(crate) fn into_bootloader(board: &Board) -> Result<(Loader, String)> {
    let (loader, port) = match &board.kind {
        Kind::Bootloader(shown, port) => (shown.loader(), port.clone()),
        Kind::Dongle => {
            dongle::open_unchecked(Some(&board.serial))?.restart_to_flash()?;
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
pub(crate) fn back_in_bootloader(serial: &str) -> Result<String> {
    let (_, port) = bootloader_port(serial, "the board did not come back in its bootloader")?;
    Ok(port)
}

fn bootloader_port(serial: &str, failure: &'static str) -> Result<(Loader, String)> {
    match wait_for(serial, State::Bootloader, BOOTLOADER_WAIT)
        .context(failure)?
        .kind
    {
        Kind::Bootloader(shown, port) => Ok((shown.loader(), port)),
        other => bail!(
            "the board {serial} appeared as {:?}, not in its bootloader",
            other.state()
        ),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Runs {
    /// `identity` is `None` from firmware before 0.12.0.
    SpareDongle {
        board: ZephyrBoard,
        identity: Option<Identity>,
    },
    /// A dongle whose Board reply did not read; `flash` is the way out of any firmware.
    Unread,
    /// A bootloader or the factory program, which only take firmware.
    Loader { shown: Shown, factory: bool },
}

impl Runs {
    pub fn which(&self) -> Which {
        match self {
            Runs::SpareDongle { board, .. } => Which::Named(board.clone()),
            Runs::Unread => Which::Unknown,
            Runs::Loader { shown, .. } => shown.which(),
        }
    }

    pub fn image_start(&self) -> Option<u32> {
        match self {
            Runs::SpareDongle { identity, .. } => identity.map(|i| i.image_start),
            Runs::Unread => None,
            Runs::Loader { shown, .. } => Some(app_start(shown.loader())),
        }
    }

    pub fn word(&self) -> String {
        match self {
            Runs::SpareDongle { identity, .. } => {
                identity.map_or("older".into(), |i| version(i.firmware_version))
            }
            Runs::Unread => "unread".into(),
            Runs::Loader { factory: true, .. } => "factory".into(),
            Runs::Loader { factory: false, .. } => "bootloader".into(),
        }
    }
}

pub(crate) fn loader_runs(kind: &Kind) -> Option<Runs> {
    match kind {
        Kind::Dongle => None,
        Kind::Bootloader(shown, _) => Some(Runs::Loader {
            shown: shown.clone(),
            factory: false,
        }),
        Kind::Factory(_) => Some(Runs::Loader {
            shown: Shown::Stock,
            factory: true,
        }),
    }
}

pub fn runs_before_flash(board: &Board) -> Result<Runs> {
    flashable(match &board.kind {
        Kind::Dongle => {
            reported(dongle::open_unchecked(Some(&board.serial))?.board()).unwrap_or(Runs::Unread)
        }
        Kind::Bootloader(_, port) | Kind::Factory(port) => {
            wait_for_access(port)?;
            runs(board)?
        }
    })
}

/// A dongle whose reply did not read can still be flashed, since flash is the way out of any
/// firmware, but a bootloader that names no known board may be a board no image here is safe on.
fn flashable(runs: Runs) -> Result<Runs> {
    if let Runs::Loader {
        shown: Shown::Unnamed(why),
        ..
    } = runs
    {
        bail!("{}", why.reason());
    }
    Ok(runs)
}

pub fn which(board: &Board) -> Result<Which> {
    Ok(described(board)?.0)
}

/// Which board it is, and in one word what it runs.
pub fn described(board: &Board) -> Result<(Which, String)> {
    Ok(listed(&runs(board)?))
}

fn runs(board: &Board) -> Result<Runs> {
    match loader_runs(&board.kind) {
        Some(runs) => Ok(runs),
        None => reported(dongle::open_unchecked(Some(&board.serial))?.board()),
    }
}

fn listed(runs: &Runs) -> (Which, String) {
    (runs.which(), runs.word())
}

/// Firmware from before the command ran only on the Pro Micro.
pub(crate) fn reported(reply: Result<BoardReply>) -> Result<Runs> {
    match reply {
        Ok(BoardReply { name, identity }) => Ok(Runs::SpareDongle {
            board: name,
            identity,
        }),
        Err(e)
            if e.downcast_ref::<Refused>()
                .is_some_and(|r| r.code == Ok(ErrorCode::UnknownCommand)) =>
        {
            Ok(Runs::SpareDongle {
                board: PRO_MICRO.clone(),
                identity: None,
            })
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn open_port(path: &str, baud: u32) -> Result<Box<dyn serialport::SerialPort>> {
    wait_for_access(path)?;
    serialport::new(path, baud)
        .timeout(Duration::from_millis(100))
        .open()
        .with_context(|| format!("opening {path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::testing::{dongle_answering, dongle_refusing};
    use crate::protocol::testing::fixture;

    const RELEASE: &str = include_str!("../../.github/workflows/release.yml");
    const INSTALLER: &str = include_str!("../../tools/get.sh");

    fn found(kind: Kind, serial: Option<&str>) -> Found {
        Found {
            serial: serial.map(str::to_string),
            kind,
        }
    }

    fn strings(manufacturer: Option<&str>, product: Option<&str>) -> UsbStrings {
        UsbStrings {
            manufacturer: manufacturer.map(str::to_string),
            product: product.map(str::to_string),
        }
    }

    fn in_adafruit(usb: Option<UsbStrings>) -> Option<Kind> {
        port_kind(0x239a, 0x00b3, "/dev/ttyACM0".into(), || Ok(usb)).unwrap()
    }

    fn bootloader(shown: Shown) -> Option<Kind> {
        Some(Kind::Bootloader(shown, "/dev/ttyACM0".into()))
    }

    #[test]
    fn a_board_is_named_as_its_buyer_knows_it() {
        assert_eq!(name(&HOLYIOT), Some("HOLYIOT"));
        assert_eq!(
            Which::Family(Loader::Adafruit).named(),
            ["Pro Micro", "Super52840"]
        );
    }

    #[test]
    fn the_fork_names_its_board_in_its_product_string() {
        for (product, board) in [
            ("Pro Micro nRF52840", &PRO_MICRO),
            ("Super52840", &SUPER52840),
            ("HOLYIOT nRF52840 USB", &HOLYIOT),
        ] {
            assert_eq!(
                in_adafruit(Some(strings(Some("SpareDongle"), Some(product)))),
                bootloader(Shown::Fork(board.clone()))
            );
        }
    }

    #[test]
    fn a_super52840_in_a_bootloader_from_before_its_name_is_told() {
        assert_eq!(
            in_adafruit(Some(strings(
                Some("SpareDongle"),
                Some("SuperMini nRF52840")
            ))),
            bootloader(Shown::Fork(SUPER52840.clone()))
        );
    }

    #[test]
    fn no_board_takes_a_name_that_boards_in_use_report_for_another() {
        assert!(known().all(|b| b.as_str() != "supermini_nrf52840"));
        assert_eq!(
            crate::protocol::zephyr_board(b"supermini_nrf52840"),
            Some(SUPER52840.clone())
        );
    }

    #[test]
    fn a_pick_tells_a_pro_micro_sold_as_a_supermini() {
        assert_eq!(pick_name(&PRO_MICRO), "Pro Micro, also sold as SuperMini");
        assert_eq!(pick_name(&SUPER52840), "Super52840");
    }

    #[test]
    fn the_fork_is_named_where_the_manufacturer_is_not_read() {
        assert_eq!(
            in_adafruit(Some(strings(None, Some("HOLYIOT nRF52840 USB")))),
            bootloader(Shown::Fork(HOLYIOT.clone()))
        );
    }

    #[test]
    fn an_adafruit_bootloader_naming_another_product_is_stock() {
        assert_eq!(
            in_adafruit(Some(strings(Some("Nice Keyboards"), Some("nice!nano")))),
            bootloader(Shown::Stock)
        );
        assert_eq!(
            in_adafruit(Some(strings(None, Some("nice!nano")))),
            bootloader(Shown::Stock)
        );
    }

    #[test]
    fn a_spare_dongle_bootloader_for_a_board_the_tool_does_not_know_is_unnamed() {
        assert_eq!(
            in_adafruit(Some(strings(Some("SpareDongle"), Some("Other nRF52840")))),
            bootloader(Shown::Unnamed(Unnamed::NewerFork))
        );
    }

    #[test]
    fn an_adafruit_bootloader_without_a_product_string_is_unread() {
        assert_eq!(
            in_adafruit(None),
            bootloader(Shown::Unnamed(Unnamed::Unread))
        );
        assert_eq!(
            in_adafruit(Some(strings(Some("SpareDongle"), None))),
            bootloader(Shown::Unnamed(Unnamed::Unread))
        );
    }

    #[test]
    fn the_nordic_bootloader_and_the_factory_program_need_no_strings() {
        let port = || "/dev/ttyACM0".to_string();
        let port_kind = |vid, pid, port| {
            super::port_kind(vid, pid, port, || panic!("USB devices listed")).unwrap()
        };
        assert_eq!(
            port_kind(0x1915, 0x521f, port()),
            Some(Kind::Bootloader(Shown::Nordic, port()))
        );
        assert_eq!(
            port_kind(0x239a, 0x8029, port()),
            Some(Kind::Factory(port()))
        );
        assert_eq!(port_kind(0x239a, 0x0029, port()), None);
        assert_eq!(port_kind(0x2fe3, 0x4e44, port()), None);
    }

    #[test]
    fn a_bootloader_naming_no_known_board_is_refused_before_flashing() {
        for why in [Unnamed::Unread, Unnamed::NewerFork] {
            let runs = Runs::Loader {
                shown: Shown::Unnamed(why),
                factory: false,
            };
            assert_eq!(flashable(runs).unwrap_err().to_string(), why.reason());
        }
        for runs in [
            Runs::Loader {
                shown: Shown::Fork(HOLYIOT.clone()),
                factory: false,
            },
            Runs::Unread,
        ] {
            assert_eq!(flashable(runs.clone()).unwrap(), runs);
        }
    }

    #[test]
    fn a_ports_strings_come_from_the_usb_device_with_its_ids_and_serial() {
        let device = |vid, pid, serial: &str, product: &str| UsbDevice {
            vid,
            pid,
            serial: Some(serial.into()),
            strings: strings(None, Some(product)),
            interface_classes: Vec::new(),
        };
        let usb = [
            device(0x1915, 0x521f, "BB", "Open DFU Bootloader"),
            device(0x239a, 0x00b3, "AA", "HOLYIOT nRF52840 USB"),
            device(0x239a, 0x00b3, "BB", "Pro Micro nRF52840"),
        ];
        let product =
            |serial| strings_for(&usb, 0x239a, 0x00b3, serial).and_then(|s| s.product.clone());
        assert_eq!(product(Some("BB")).as_deref(), Some("Pro Micro nRF52840"));
        assert_eq!(product(Some("AA")).as_deref(), Some("HOLYIOT nRF52840 USB"));
        assert_eq!(product(Some("CC")), None);
        assert_eq!(product(None), None);
    }

    #[test]
    fn only_a_board_listed_with_its_interfaces_and_no_drive_among_them_shows_none() {
        let device = |serial: &str, interfaces: &[u8]| UsbDevice {
            vid: 0x239a,
            pid: 0x00b3,
            serial: Some(serial.into()),
            strings: strings(None, None),
            interface_classes: interfaces.to_vec(),
        };
        let usb = [
            device("SERIAL", &[0x02, 0x0a]),
            device("DRIVE", &[0x02, 0x0a, MASS_STORAGE]),
            device("UNLISTED", &[]),
        ];
        assert!(!drive_in(&usb, "SERIAL"));
        for serial in ["DRIVE", "UNLISTED", "ABSENT"] {
            assert!(drive_in(&usb, serial), "{serial}");
        }
    }

    fn printed((which, running): (Which, String)) -> (String, String) {
        (which.listed(), running)
    }

    fn answering(reply: &str) -> (String, String) {
        printed(listed(
            &reported(dongle_answering(fixture(reply)).board()).unwrap(),
        ))
    }

    fn refusing(code: ErrorCode) -> Result<(String, String)> {
        reported(dongle_refusing(code).board()).map(|r| printed(listed(&r)))
    }

    fn pair(names: &str, running: &str) -> (String, String) {
        (names.into(), running.into())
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
    fn each_known_board_is_released_and_named_as_its_build_names_it() {
        let released = include_str!("../../mise.toml")
            .lines()
            .find_map(|l| l.strip_prefix("RELEASE_BOARDS = \""))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap();
        let mut released: Vec<_> = released
            .split_whitespace()
            .map(|b| b.split('/').next().unwrap())
            .collect();
        let mut named: Vec<_> = KNOWN.iter().map(|k| k.board.as_str()).collect();
        released.sort();
        named.sort();
        assert_eq!(released, named);
        let boards = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../boards");
        let mut built = 0;
        for vendor in std::fs::read_dir(boards).unwrap() {
            for board in std::fs::read_dir(vendor.unwrap().path()).unwrap() {
                let yml = std::fs::read_to_string(board.unwrap().path().join("board.yml")).unwrap();
                let name = yml
                    .lines()
                    .find_map(|l| l.strip_prefix("  name: "))
                    .unwrap();
                assert!(KNOWN.iter().any(|k| k.board.as_str() == name), "{name}");
                built += 1;
            }
        }
        assert!(built > 0);
    }

    #[test]
    fn the_installer_downloads_the_archive_the_release_names() {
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

    #[test]
    fn a_board_without_its_firmware_running_is_named_by_its_bootloader_and_says_so() {
        let named = |kind| {
            printed(
                described(&Board {
                    serial: "S".into(),
                    kind,
                })
                .unwrap(),
            )
        };
        let port = || "/dev/ttyACM0".to_string();
        assert_eq!(
            named(Kind::Bootloader(Shown::Nordic, port())),
            pair("holyiot_nrf52840_usb", "bootloader")
        );
        assert_eq!(
            named(Kind::Bootloader(Shown::Stock, port())),
            pair("promicro_nrf52840,super52840", "bootloader")
        );
        assert_eq!(
            named(Kind::Factory(port())),
            pair("promicro_nrf52840,super52840", "factory")
        );
        assert_eq!(
            named(Kind::Bootloader(Shown::Fork(HOLYIOT.clone()), port())),
            pair("holyiot_nrf52840_usb", "bootloader")
        );
        assert_eq!(
            named(Kind::Bootloader(Shown::Unnamed(Unnamed::Unread), port())),
            pair("", "bootloader")
        );
    }

    #[test]
    fn a_running_dongle_reports_where_its_firmware_starts_from_board_format_2_on() {
        let start = |reply: Result<BoardReply>| reported(reply).unwrap().image_start();
        assert_eq!(
            start(dongle_answering(fixture("frozen/board-2.hex")).board()),
            Some(0x26000)
        );
        assert_eq!(
            start(dongle_answering(fixture("frozen/board.hex")).board()),
            None
        );
        assert_eq!(
            start(dongle_refusing(ErrorCode::UnknownCommand).board()),
            None
        );
    }

    #[test]
    fn kind_reports_its_state() {
        assert_eq!(Kind::Dongle.state(), State::Dongle);
        assert_eq!(
            Kind::Bootloader(Shown::Stock, "/dev/ttyACM0".into()).state(),
            State::Bootloader
        );
        assert_eq!(Kind::Factory("/dev/ttyACM0".into()).state(), State::Factory);
    }

    #[test]
    fn one_board_is_picked() {
        let f = found(
            Kind::Bootloader(Shown::Stock, "/dev/ttyACM0".into()),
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
            found(Kind::Bootloader(Shown::Stock, port(1)), None),
            found(Kind::Bootloader(Shown::Nordic, port(2)), Some("BB")),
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
                    kind: Kind::Bootloader(Shown::Nordic, port(2))
                },
            ]
        );
    }

    #[test]
    fn several_boards_need_a_serial() {
        let list = vec![
            found(Kind::Dongle, Some("AA")),
            found(Kind::Factory("/dev/ttyACM1".into()), Some("BB")),
            found(Kind::Bootloader(Shown::Stock, "/dev/ttyACM2".into()), None),
        ];
        let err = pick(list.clone(), None).unwrap_err();
        assert!(
            err.to_string()
                .contains("AA, BB, (no serial, /dev/ttyACM2)"),
            "{err}"
        );
        assert_eq!(pick(list, Some("BB")).unwrap().kind.state(), State::Factory);
    }

    #[test]
    fn mac_dial_in_ports_are_skipped() {
        assert!(usable_port("/dev/ttyACM0"));
        assert!(usable_port("/dev/cu.usbmodem1101"));
        assert!(!usable_port("/dev/tty.usbmodem1101"));
    }
}
