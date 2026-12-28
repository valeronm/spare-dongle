use std::num::NonZeroU8;
use std::time::Duration;

use diagclient::protocol::testing::{held, running, status_of, unpaired};
use diagclient::protocol::{
    Battery, Bootloader, DeviceAddr, DeviceKind, Identity, PRO_MICRO, PairingWindow, Protocol,
    SUPER52840, Slot, SlotDevice, SlotStatus, StoredDevice,
};
use spare_dongle_host::board::{Found, Kind, Shown};
use spare_dongle_host::seen::testing::{carried, loader, spare_dongle};
use spare_dongle_host::seen::{Row, Seen, Speaks, refreshed};

use super::*;

pub(crate) const T0: Duration = Duration::ZERO;
pub(crate) const OURS: Speaks = Speaks::Ours(Protocol::Bluetooth);
pub(crate) const PINNED: Bootloader = Bootloader::SpareDongle {
    version: [0, 11, 0],
    revision: NonZeroU8::new(1).unwrap(),
};

pub(crate) fn model() -> Model {
    Model::new(Some(carried()))
}

pub(crate) fn row(serial: Option<&str>, kind: Kind, seen: Seen) -> Row {
    let found = Found {
        serial: serial.map(str::to_string),
        kind,
    };
    refreshed(vec![], vec![found], |_| seen.clone()).remove(0)
}

pub(crate) fn stock(serial: &str) -> Row {
    waiting(serial, Shown::Stock)
}

pub(crate) fn identity(firmware_version: [u8; 3], bootloader: Bootloader) -> Identity {
    Identity {
        firmware_version,
        bootloader,
        image_start: 0x26000,
        ..running().identity
    }
}

pub(crate) fn dongle(serial: &str, identity: Option<Identity>, speaks: Speaks) -> Row {
    let seen = spare_dongle(&PRO_MICRO, identity, speaks);
    row(Some(serial), Kind::Dongle, seen)
}

pub(crate) fn current(serial: &str) -> Row {
    dongle(serial, Some(identity([0, 15, 0], PINNED)), OURS)
}

pub(crate) fn behind(serial: &str) -> Row {
    dongle(serial, Some(identity([0, 14, 0], PINNED)), OURS)
}

pub(crate) fn waiting(serial: &str, shown: Shown) -> Row {
    let kind = Kind::Bootloader(shown.clone(), format!("/dev/{serial}"));
    row(Some(serial), kind, loader(shown, false))
}

/// The boards found, then the reading of the one followed, as each poll brings them.
pub(crate) fn list(m: &mut Model, rows: impl Into<Vec<Row>>) {
    boards(m, rows, T0);
    read_followed(m, T0);
}

pub(crate) fn boards(m: &mut Model, rows: impl Into<Vec<Row>>, now: Duration) {
    assert_eq!(m.apply(Event::Boards(rows.into()), now), []);
}

pub(crate) fn read_followed(m: &mut Model, now: Duration) {
    if let Some(serial) = m.followed().map(str::to_string) {
        let reading = reading(Protocol::Bluetooth, PairingWindow::Closed, &[]);
        assert_eq!(m.apply(Event::Read { serial, reading }, now), []);
    }
}

pub(crate) fn showing(rows: impl Into<Vec<Row>>) -> Model {
    let mut m = model();
    list(&mut m, rows);
    m
}

pub(crate) fn pick(m: &mut Model, serial: &str) {
    assert_eq!(m.act(Action::Pick(Some(serial.into())), T0), []);
    read_followed(m, T0);
}

pub(crate) fn end(m: &mut Model, serial: &str, outcome: Wrote) {
    let serial = serial.into();
    assert_eq!(m.apply(Event::Wrote { serial, outcome }, T0), []);
}

pub(crate) const HOME: Screen = home(None);

pub(crate) const fn home(update: Option<bool>) -> Screen {
    Screen::Home(HomeScreen {
        rows: Vec::new(),
        connection: Protocol::Bluetooth,
        update,
        dialog: None,
        radio_failed: false,
    })
}

pub(crate) fn first_connection(running: Protocol) -> Screen {
    Screen::Connection(ConnectionScreen {
        running,
        chosen: Protocol::Bluetooth,
        stops: Vec::new(),
        paired: counts(0, 0),
        elsewhere: Vec::new(),
        first: true,
    })
}

pub(crate) fn counts(keyboards: usize, mice: usize) -> KindCounts {
    KindCounts { keyboards, mice }
}

pub(crate) const CLOSED: PairingWindow = PairingWindow::Closed;

pub(crate) fn open(closes_in: u64) -> PairingWindow {
    PairingWindow::Open {
        closes_in: Duration::from_secs(closes_in),
    }
}

pub(crate) fn picking(closes_in: u64) -> PairingWindow {
    PairingWindow::Picking {
        closes_in: Duration::from_secs(closes_in),
        sole: None,
    }
}

pub(crate) fn stored(
    protocol: Protocol,
    n: u8,
    kind: DeviceKind,
    name: Option<&str>,
) -> StoredDevice {
    StoredDevice {
        addr: DeviceAddr::read(protocol, [n; 7]),
        kind,
        name: name.map(str::to_string),
        slot: None,
        pairing: None,
    }
}

pub(crate) fn keys() -> StoredDevice {
    stored(
        Protocol::Bluetooth,
        1,
        DeviceKind::Keyboard,
        Some("MX Keys"),
    )
}

pub(crate) fn master() -> StoredDevice {
    let name = Some("MX Master 3S");
    stored(Protocol::Bluetooth, 2, DeviceKind::Mouse, name)
}

pub(crate) fn air75(n: u8) -> StoredDevice {
    stored(Protocol::Nuphy, n, DeviceKind::Keyboard, Some("Air75 V2"))
}

pub(crate) fn slot_device(protocol: Protocol) -> SlotDevice {
    SlotDevice {
        signal: Some(-50),
        battery: Some(Battery::Level(80, None)),
        ..held(&mut status_of(protocol).device).clone()
    }
}

/// As the firmware does, only Unifying gives a device that is not connected its slot.
pub(crate) fn reading(
    protocol: Protocol,
    window: PairingWindow,
    devices: &[(StoredDevice, bool)],
) -> Reading {
    let mut status = unpaired(protocol);
    status.pairing_window = window;
    if !devices.is_empty() {
        status.slots = devices
            .iter()
            .map(|(d, connected)| Slot {
                kind: d.kind,
                stored: true,
                connected: *connected,
                used_last: *connected,
            })
            .collect();
    }
    Reading {
        status,
        shown: (0..)
            .zip(devices)
            .map(|(slot, _)| SlotStatus {
                slot,
                held: Some(slot_device(protocol)),
            })
            .collect(),
        stored: (0..)
            .zip(devices)
            .map(|(slot, (d, connected))| StoredDevice {
                slot: (*connected || protocol == Protocol::Unifying).then_some(slot),
                ..d.clone()
            })
            .collect(),
        elsewhere: Vec::new(),
        heard: Vec::new(),
        paired: false,
    }
}

pub(crate) fn read(m: &mut Model, reading: Reading) -> Vec<Request> {
    read_at(m, reading, 0)
}

pub(crate) fn read_at(m: &mut Model, reading: Reading, ms: u64) -> Vec<Request> {
    let serial = "A".into();
    m.apply(Event::Read { serial, reading }, Duration::from_millis(ms))
}

pub(crate) fn read_failed(m: &mut Model) {
    let serial = "A".into();
    assert_eq!(m.apply(Event::ReadFailed { serial }, T0), []);
}

pub(crate) fn at_home(reading: Reading) -> Model {
    let mut m = model();
    boards(&mut m, [current("A")], T0);
    assert_eq!(read(&mut m, reading), []);
    m
}

pub(crate) fn just_set_up() -> Model {
    let mut m = showing([stock("A")]);
    m.act(Action::ChooseBoard(SUPER52840.clone()), T0);
    assert_eq!(m.act(Action::SetUp, T0).len(), 1);
    end(&mut m, "A", Wrote::Done);
    boards(&mut m, [current("A")], T0);
    m
}

pub(crate) fn pair() -> Request {
    Request::Pair { serial: "A".into() }
}

pub(crate) fn switch(to: Protocol) -> Request {
    let serial = "A".into();
    Request::Switch { serial, to }
}

pub(crate) fn answer(m: &mut Model, event: Event) {
    assert_eq!(m.apply(event, T0), []);
}

pub(crate) fn paired(name: &str, kind: DeviceKind, another: bool) -> Screen {
    Screen::TryIt {
        name: Some(name.into()),
        kind,
        another,
    }
}

pub(crate) fn stage(m: &Model) -> PairStage {
    match m.screen(T0) {
        Screen::Pair(screen) => screen.stage,
        other => panic!("not pairing: {other:?}"),
    }
}

pub(crate) fn ask_forget(m: &mut Model, at: usize) {
    let addr = match m.screen(T0) {
        Screen::Home(HomeScreen { rows, .. }) => rows[at].addr.clone(),
        other => panic!("not Home: {other:?}"),
    };
    assert_eq!(m.act(Action::AskForget(addr), T0), []);
}

pub(crate) fn paired_event(reading: Reading) -> Reading {
    Reading {
        paired: true,
        ..reading
    }
}

/// Whether Back changes the screen, and whether the model says so beforehand.
pub(crate) fn back(m: &mut Model, now: Duration) -> (bool, bool) {
    let told = m.goes_back(now);
    let before = m.screen(now);
    assert_eq!(m.act(Action::Back, now), []);
    (m.screen(now) != before, told)
}
