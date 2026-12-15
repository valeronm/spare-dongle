use std::borrow::Cow;
use std::fmt;
use std::num::NonZeroU8;
use std::time::Duration;

use anyhow::{Result, bail};
pub use diagwire::{
    ADDR_LEN, AskedParams, BUCKETS as NOISE_BUCKETS, BUSY_DBM, CHUNK, Command, CrashReason, Detail,
    DeviceKind, Divert, EVENT_ADDR_LEN, Entry, ErrorCode, Forgotten, Loader, Moved, NoiseChannel,
    NoiseRecord as Noise, Part, Phy, Protocol, REPORT_LEN, Reader, Rssi, STRONG_DBM, Up, Wheel,
    bucket_floor, channels_arg, parse_part, request,
};
use diagwire::{
    Charging, HEARD_BOLT, NAME_MAX, NO_BATTERY, NO_RSSI, NO_SLOT, NUPHY_FIXED_CHANNELS,
    PAIRING_BOLT, PAIRING_KNOWN, PAIRING_PASSKEY, PAIRING_SECURE, SLOTS, UNIFYING_CHANNELS,
    VERSION, WatchChannel, Window, decode_board,
};

/// A status reply in a diagnostic protocol other than [`VERSION`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionMismatch {
    pub dongle: u8,
}

impl VersionMismatch {
    pub fn tool_behind(&self) -> bool {
        self.dongle > VERSION
    }
}

impl std::fmt::Display for VersionMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(if self.tool_behind() {
            concat!(
                "the dongle's firmware is too new for this tool; update ",
                tool_name!(),
                " to use it"
            )
        } else {
            concat!(
                "the dongle's firmware is too old for this tool; update it with `",
                tool_name!(),
                " flash`"
            )
        })
    }
}

impl std::error::Error for VersionMismatch {}

pub trait ErrorText {
    fn name(self) -> &'static str;
}

impl ErrorText for ErrorCode {
    fn name(self) -> &'static str {
        match self {
            Self::UnknownCommand => "unknown command",
            Self::Radio => "the radio failed",
            Self::BadChannels => "channels not allowed",
            Self::Store => "saving to flash failed",
            Self::WrongProtocol => "not available in the protocol the dongle runs",
            Self::NotMovable => {
                "it moves the link only with a device paired, pairing closed and the host awake"
            }
            Self::KeyHeld => {
                "a key or button stayed down for a second, and a move then would lose its release: release every key and button and move again"
            }
            Self::ListFull => {
                concat!(
                    "the dongle already stores as many devices as it can hold: see them with `",
                    tool_name!(),
                    " devices` and remove one with `",
                    tool_name!(),
                    " forget`"
                )
            }
            Self::NoSuchDevice => "the dongle has no such device",
        }
    }
}

pub trait ProtocolInfo: Sized {
    fn counts(self, counter: Counter) -> bool;
    fn counted<T>(self, counter: Counter, value: T) -> Option<T>;
    fn name(self) -> &'static str;
    /// The counters this protocol's firmware counts, in the order status lists them.
    fn counters(self) -> &'static [Counter];
}

impl ProtocolInfo for Protocol {
    fn counts(self, counter: Counter) -> bool {
        self.counters().contains(&counter)
    }

    fn counted<T>(self, counter: Counter, value: T) -> Option<T> {
        self.counts(counter).then_some(value)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Nuphy => "NuPhy",
            Self::Unifying => "Unifying",
            Self::Bluetooth => "Bluetooth",
        }
    }

    fn counters(self) -> &'static [Counter] {
        use Counter::*;
        match self {
            Self::Nuphy => &[
                Packets, Invalid, Dropped, LinkLosses, Gaps, UsbRetries, Merges, Surveys,
            ],
            Self::Unifying => &[Packets, Invalid, Dropped, UsbRetries, Merges],
            Self::Bluetooth => &[Packets, Dropped, UsbRetries, Merges],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "kebab-case")
)]
pub enum Counter {
    Packets,
    Invalid,
    Dropped,
    LinkLosses,
    Gaps,
    UsbRetries,
    Merges,
    Surveys,
}

impl Counter {
    pub fn name(self) -> &'static str {
        match self {
            Self::Packets => "packets",
            Self::Invalid => "invalid",
            Self::Dropped => "dropped",
            Self::LinkLosses => "losses",
            Self::Gaps => "gaps",
            Self::UsbRetries => "usb-retries",
            Self::Merges => "merges",
            Self::Surveys => "surveys",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Reboot,
    Bootloader,
    Clear,
    Reset,
}

impl Action {
    /// Its command and the command's arg.
    pub fn request(self) -> (Command, u32) {
        match self {
            Action::Reboot => (Command::Reboot, 0),
            Action::Bootloader => (Command::Bootloader, Entry::Drive as u32),
            Action::Clear => (Command::Clear, 0),
            Action::Reset => (Command::Reset, 0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardReply {
    pub name: ZephyrBoard,
    /// `None` from firmware that replies with the name alone.
    pub identity: Option<Identity>,
}

/// The Board reply of firmware that speaks diagnostic protocol [`VERSION`], which always holds the
/// identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub board: ZephyrBoard,
    pub identity: Identity,
}

impl BoardReply {
    pub fn running(self) -> Result<Running> {
        let Some(identity) = self.identity else {
            bail!("the dongle names its board but not the firmware it runs");
        };
        Ok(Running {
            board: self.name,
            identity,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub firmware_version: [u8; 3],
    /// `None` for a build made outside a git checkout.
    pub commit: Option<Commit>,
    pub build_id: [u8; diagwire::BUILD_ID_LEN],
    pub image_start: u32,
    pub bootloader: Bootloader,
    pub softdevice: SoftDevice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: [u8; diagwire::COMMIT_LEN],
    /// Its tracked files differed from the commit.
    pub dirty: bool,
}

pub(crate) fn read_board(payload: &[u8]) -> Result<BoardReply> {
    let diagwire::Board { name, identity } = decode_board(payload)?;
    let Some(name) = zephyr_board(name) else {
        bail!(
            "the dongle reports a board name Zephyr would not give: {}",
            name.escape_ascii()
        );
    };
    Ok(BoardReply {
        name,
        identity: identity.map(read_identity).transpose()?,
    })
}

/// Only lowercase letters, digits and underscores, because the release puts the name in its files'
/// names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZephyrBoard(Cow<'static, str>);

pub static PRO_MICRO: ZephyrBoard = ZephyrBoard::from_static("promicro_nrf52840");
pub static SUPER52840: ZephyrBoard = ZephyrBoard::from_static("super52840");
pub static HOLYIOT: ZephyrBoard = ZephyrBoard::from_static("holyiot_nrf52840_usb");

impl ZephyrBoard {
    const fn from_static(name: &'static str) -> Self {
        assert!(is_zephyr_board(name.as_bytes()));
        Self(Cow::Borrowed(name))
    }
}

impl ZephyrBoard {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ZephyrBoard {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What firmware up to 0.16.0 reports on a Super52840, and what that firmware's release files and
/// the 0.11.0-spare.1 bootloader update are named after. No other board may take it, since boards in
/// use still report it.
const SUPER52840_UNTIL_0_16: &[u8] = b"supermini_nrf52840";

pub fn zephyr_board(name: &[u8]) -> Option<ZephyrBoard> {
    if name == SUPER52840_UNTIL_0_16 {
        return Some(SUPER52840.clone());
    }
    is_zephyr_board(name)
        .then(|| ZephyrBoard(Cow::Owned(name.iter().map(|&b| char::from(b)).collect())))
}

const fn is_zephyr_board(name: &[u8]) -> bool {
    let mut i = 0;
    while i < name.len() {
        let b = name[i];
        if !(b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
            return false;
        }
        i += 1;
    }
    !name.is_empty()
}

fn read_identity(w: diagwire::Identity) -> Result<Identity> {
    Ok(Identity {
        firmware_version: w.firmware_version,
        commit: w.commit_known.then_some(Commit {
            hash: w.commit,
            dirty: w.dirty,
        }),
        build_id: w.build_id,
        image_start: w.image_start,
        bootloader: bootloader(&w.boot)?,
        softdevice: softdevice(&w.boot),
    })
}

fn bootloader(boot: &diagwire::Bootinfo) -> Result<Bootloader> {
    Ok(
        match Loader::from_code(boot.loader).ok_or_else(|| unknown("bootloader"))? {
            Loader::Adafruit => match NonZeroU8::new(boot.bootloader_revision) {
                Some(revision) => Bootloader::SpareDongle {
                    version: boot.bootloader,
                    revision,
                },
                None => Bootloader::Adafruit(Some(boot.bootloader).filter(|v| *v != [0; 3])),
            },
            Loader::Nordic => Bootloader::Nordic,
        },
    )
}

pub(crate) fn read_protocol(code: u8) -> Result<Protocol> {
    Protocol::from_code(code).ok_or_else(|| unknown("protocol"))
}

pub(crate) fn is_reply_to(part: &Part, command: Command, seq: u8) -> bool {
    let (c, s) = match *part {
        Part::Data { command, seq, .. } | Part::Error { command, seq, .. } => (command, seq),
    };
    c == command as u8 && s == seq
}

/// The link-wide counter totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub invalid: Option<u32>,
    pub dropped: u32,
    pub usb_retries: u32,
    pub merges: u32,
    pub surveys: Option<u32>,
}

impl Counters {
    /// `None` for a counter the dongle's protocol does not count or counts per slot.
    pub fn get(&self, counter: Counter) -> Option<u32> {
        match counter {
            Counter::Invalid => self.invalid,
            Counter::Dropped => Some(self.dropped),
            Counter::UsbRetries => Some(self.usb_retries),
            Counter::Merges => Some(self.merges),
            Counter::Surveys => self.surveys,
            Counter::Packets | Counter::LinkLosses | Counter::Gaps => None,
        }
    }
}

fn read_kind(code: u8) -> Result<DeviceKind> {
    DeviceKind::from_code(code).ok_or_else(|| unknown("device kind"))
}

/// A numbered place for one device, as the status's slot table lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub kind: DeviceKind,
    /// Whether a device is paired for it.
    pub stored: bool,
    /// Whether its device is connected and ready.
    pub connected: bool,
    /// Whether its device is the connected one of its kind used last.
    pub used_last: bool,
}

impl Slot {
    pub fn holds_device(&self) -> bool {
        self.stored || self.connected
    }
}

/// The slots to show, in slot order: those stored or connected, or slot 0, the one pairing fills
/// first, when there are none.
pub fn shown_slots(slots: &[Slot]) -> Vec<u8> {
    let shown: Vec<u8> = (0..)
        .zip(slots)
        .filter(|(_, slot)| slot.holds_device())
        .map(|(n, _)| n)
        .collect();
    if shown.is_empty() { vec![0] } else { shown }
}

/// The status of the slot a status request asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotStatus {
    pub slot: u8,
    /// `None` for a slot neither stored nor connected.
    pub held: Option<SlotDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotDevice {
    /// Printable ASCII only.
    pub name: Option<String>,
    pub signal: Option<i8>,
    pub last_packet_ms: Option<u32>,
    pub packets: u32,
    pub gaps: Option<u32>,
    pub link_losses: Option<u32>,
    /// `None` before a report from the slot reached the PC since the last clear.
    pub latency: Option<Latency>,
    /// `None` until the slot's connection is encrypted, and under NuPhy and Unifying.
    pub pairing: Option<Pairing>,
    /// `None` until the device reports its battery.
    pub battery: Option<Battery>,
    /// `None` for a slot without a Bluetooth link.
    pub link: Option<DeviceLink>,
    /// `None` outside Unifying.
    pub unifying: Option<UnifyingLink>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceLink {
    pub params: LinkParams,
    /// `None` when the device asked for nothing on this connection.
    pub asked: Option<AskedParams>,
}

/// Intervals in units of 1.25 ms and timeouts in 10 ms, as Bluetooth counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkParams {
    pub interval: u16,
    pub latency: u16,
    pub timeout: u16,
    pub tx_phy: Phy,
    pub rx_phy: Phy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Battery {
    /// Percent, with the charging state when the device reports it.
    Level(u8, Option<ChargeState>),
    /// The charging state of a device whose level is unknown.
    Charge(ChargeState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "kebab-case")
)]
pub enum ChargeState {
    Discharging,
    Charging,
    /// On power with the battery full.
    Charged,
    Fault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pairing {
    /// LE Secure Connections, not legacy pairing.
    pub secure: bool,
    pub passkey: bool,
    /// Paired after the dongle put it in Logi Bolt mode.
    pub bolt: bool,
}

/// The delay from a report's arrival at the dongle to the PC fetching it over USB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    pub average_us: u32,
    pub max_us: u32,
}

impl SlotDevice {
    /// `None` for a counter the dongle's protocol does not count or counts link-wide.
    pub fn get(&self, counter: Counter) -> Option<u32> {
        match counter {
            Counter::Packets => Some(self.packets),
            Counter::Gaps => self.gaps,
            Counter::LinkLosses => self.link_losses,
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NuphyLink {
    /// The channels the keyboard got at pairing.
    pub own: Option<[u8; 3]>,
    /// The channels every pairing offers; `None` while pairing surveys.
    pub forced: Option<[u8; 3]>,
    /// Set only from a pairing request since the dongle booted.
    pub keyboard_id: Option<[u8; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifyingLink {
    pub wpid: [u8; 2],
    pub serial: [u8; 4],
    pub kind: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Nuphy(NuphyLink),
    Unifying,
    Bluetooth,
}

impl Link {
    pub fn protocol(&self) -> Protocol {
        match self {
            Self::Nuphy(_) => Protocol::Nuphy,
            Self::Unifying => Protocol::Unifying,
            Self::Bluetooth => Protocol::Bluetooth,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bootloader {
    /// `None` when it left no version for the firmware.
    Adafruit(Option<[u8; 3]>),
    /// SpareDongle's fork of the Adafruit bootloader.
    SpareDongle {
        version: [u8; 3],
        revision: NonZeroU8,
    },
    /// It leaves no version behind.
    Nordic,
}

/// The SoftDevice the bootloader keeps in flash below the firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftDevice {
    Absent,
    /// Its information structure is too short to hold the ID.
    Unnamed {
        fwid: u16,
    },
    /// `id` is the number in its name, 140 for S140.
    Named {
        id: u32,
        version: Option<[u32; 3]>,
    },
}

fn softdevice(boot: &diagwire::Bootinfo) -> SoftDevice {
    let version = boot.softdevice_version;
    match (boot.softdevice_fwid, boot.softdevice_id) {
        (0, _) => SoftDevice::Absent,
        (fwid, 0) => SoftDevice::Unnamed { fwid },
        (_, id) => SoftDevice::Named {
            id,
            // Nordic packs a SoftDevice version as major * 1000000 + minor * 1000 + bugfix.
            version: (version != 0).then_some([
                version / 1_000_000,
                version / 1000 % 1000,
                version % 1000,
            ]),
        },
    }
}

/// Declares the enum and its `ALL` from one list.
macro_rules! reset_causes {
    ($($variant:ident),+ $(,)?) => {
        /// The RESET_* bits of Zephyr's hwinfo, each variant's value its bit's position.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[cfg_attr(
            feature = "serde",
            derive(serde::Serialize),
            serde(rename_all = "kebab-case")
        )]
        pub enum ResetCause {
            $($variant),+
        }

        impl ResetCause {
            const ALL: [Self; [$(stringify!($variant)),+].len()] = [$(Self::$variant),+];
        }
    };
}

reset_causes!(
    Pin,
    Software,
    Brownout,
    PowerOn,
    Watchdog,
    Debug,
    Security,
    LowPowerWake,
    CpuLockup,
    Parity,
    Pll,
    Clock,
    Hardware,
    User,
    Temperature,
    Bootloader,
    Flash,
);

impl ResetCause {
    pub fn from_bits(bits: u32) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|&cause| bits & 1 << cause as u32 != 0)
            .collect()
    }
}

/// One status reply: the link-wide fields, the slot table and the asked slot's status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub uptime_ms: u64,
    pub reset_cause: u32,
    pub channel: u8,
    pub usb_live: bool,
    pub usb_suspended: bool,
    pub radio_failed: bool,
    pub counters: Counters,
    pub minute_next: u32,
    pub minute_oldest: u32,
    pub events_total: u32,
    pub events_oldest: u32,
    pub pairing_window: PairingWindow,
    pub link: Link,
    pub slots: Vec<Slot>,
    pub device: SlotStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairingWindow {
    Closed,
    Open {
        closes_in: Duration,
    },
    /// Waiting for the user to pick a device the dongle heard.
    Picking {
        closes_in: Duration,
        sole: Option<SoleCountdown>,
    },
    /// Waiting for the picked device to pair or ask for a passkey.
    Picked {
        name: Option<String>,
        closes_in: Duration,
    },
    PasskeyAwaited(AwaitedPasskey),
    /// A keyboard is pairing, which may go on after the window's time has run out.
    Pairing,
}

/// The only device heard while picking, which the dongle picks once `left` runs out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoleCountdown {
    pub name: Option<String>,
    pub left: Duration,
}

/// A device waiting for its passkey to be entered on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwaitedPasskey {
    pub passkey: u32,
    /// The name it advertised.
    pub name: Option<String>,
    pub entry: PasskeyEntry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasskeyEntry {
    Typed,
    /// One click per bit.
    Clicked {
        /// The clicks the device reports made, at most `CLICK_PASSKEY_BITS`.
        entered: u8,
    },
}

impl AwaitedPasskey {
    /// The passkey as clicks, the first one first: true for the right button.
    pub fn right_clicks(&self) -> impl Iterator<Item = bool> {
        let passkey = self.passkey;
        (0..diagwire::CLICK_PASSKEY_BITS)
            .rev()
            .map(move |bit| passkey >> bit & 1 == 1)
    }

    /// Every click is in, and the device waits for both buttons.
    pub fn clicks_done(&self) -> bool {
        matches!(self.entry, PasskeyEntry::Clicked { entered }
            if u32::from(entered) == diagwire::CLICK_PASSKEY_BITS)
    }
}

impl PairingWindow {
    fn from_wire(
        window: u8,
        passkey: u32,
        name: Option<String>,
        entered: u8,
        sole_left_s: u16,
        pairing_left_s: u16,
    ) -> Result<Self> {
        let closes_in = Duration::from_secs(pairing_left_s.into());
        let awaited = |entry, name| {
            Self::PasskeyAwaited(AwaitedPasskey {
                passkey,
                name,
                entry,
            })
        };
        match Window::from_code(window) {
            Some(Window::Closed) => Ok(Self::Closed),
            Some(Window::Open) => Ok(Self::Open { closes_in }),
            Some(Window::PasskeyAwaited) => Ok(awaited(PasskeyEntry::Typed, name)),
            Some(Window::PasskeyClicked) => Ok(awaited(
                PasskeyEntry::Clicked {
                    entered: entered.min(diagwire::CLICK_PASSKEY_BITS as u8),
                },
                name,
            )),
            Some(Window::Picking) => Ok(Self::Picking {
                closes_in,
                sole: (sole_left_s > 0).then(|| SoleCountdown {
                    name,
                    left: Duration::from_secs(sole_left_s.into()),
                }),
            }),
            Some(Window::Picked) => Ok(Self::Picked { name, closes_in }),
            Some(Window::Pairing) => Ok(Self::Pairing),
            None => Err(unknown("pairing window")),
        }
    }

    /// The time before a window that runs on the clock closes; `None` for one closed or held.
    pub fn closes_in(&self) -> Option<Duration> {
        match self {
            Self::Open { closes_in }
            | Self::Picking { closes_in, .. }
            | Self::Picked { closes_in, .. } => Some(*closes_in),
            Self::Closed | Self::PasskeyAwaited(_) | Self::Pairing => None,
        }
    }

    pub fn is_open(&self) -> bool {
        *self != Self::Closed
    }
}

impl Status {
    pub fn protocol(&self) -> Protocol {
        self.link.protocol()
    }

    pub fn signal_shown(&self, device: &SlotDevice) -> bool {
        self.protocol().has_esb() || device.signal.is_some()
    }

    /// A reading kept from before the device disconnected no longer describes the link.
    pub fn live_signal(&self, device: &SlotStatus) -> Option<i8> {
        device
            .held
            .as_ref()?
            .signal
            .filter(|_| self.connected(device.slot))
    }

    pub fn minutes_held(&self) -> u32 {
        self.minute_next.saturating_sub(self.minute_oldest)
    }

    pub fn events_held(&self) -> u32 {
        self.events_total.saturating_sub(self.events_oldest)
    }

    pub fn slot(&self, slot: u8) -> Option<&Slot> {
        self.slots.get(usize::from(slot))
    }

    /// None for an empty Unifying slot, which takes any kind, and for a slot the status does not list.
    pub fn kind(&self, slot: u8) -> Option<DeviceKind> {
        self.slot(slot)
            .filter(|s| s.holds_device() || self.protocol() != Protocol::Unifying)
            .map(|s| s.kind)
    }

    pub fn kind_name(&self, slot: u8) -> &'static str {
        self.kind(slot).map_or("device", DeviceKind::name)
    }

    pub fn connected(&self, slot: u8) -> bool {
        self.slot(slot).is_some_and(|s| s.connected)
    }

    /// The channels a move can send the link to, ascending.
    pub fn keyboard_channels(&self) -> Vec<u8> {
        let mut channels: Vec<u8> = match &self.link {
            Link::Unifying => UNIFYING_CHANNELS.to_vec(),
            Link::Bluetooth => Vec::new(),
            Link::Nuphy(nuphy) => NUPHY_FIXED_CHANNELS
                .into_iter()
                .chain(nuphy.own.into_iter().flatten())
                .collect(),
        };
        channels.sort_unstable();
        channels.dedup();
        channels
    }
}

#[derive(Clone, Copy)]
pub enum Step {
    Up,
    Down,
}

/// The nearest of `channels` (ascending) above or below `from`, wrapping around at either end.
pub fn step_channel(channels: &[u8], from: u8, step: Step) -> Option<u8> {
    match step {
        Step::Up => channels
            .iter()
            .find(|&&c| c > from)
            .or(channels.first())
            .copied(),
        Step::Down => channels
            .iter()
            .rev()
            .find(|&&c| c < from)
            .or(channels.last())
            .copied(),
    }
}

/// Fails on a reply too short for its layout or carrying an unknown [`Protocol`] code; a reply in
/// another diagnostic [`VERSION`] is the inner `Err`.
pub fn read_status(payload: &[u8]) -> Result<Result<Status, VersionMismatch>> {
    if let Some(&dongle) = payload.first()
        && dongle != VERSION
    {
        return Ok(Err(VersionMismatch { dongle }));
    }
    let w = diagwire::Status::decode(payload)?;
    let protocol = read_protocol(w.protocol)?;
    let slots: Vec<Slot> = w.slots[..usize::from(w.slot_count).min(SLOTS)]
        .iter()
        .map(|s| {
            Ok(Slot {
                kind: read_kind(s.kind)?,
                stored: s.stored,
                connected: s.ready,
                used_last: s.used_last,
            })
        })
        .collect::<Result<_>>()?;
    let battery = read_battery(w.battery)?;
    let params = read_link_params(w.params)?;
    let held = slots
        .get(usize::from(w.slot))
        .is_some_and(Slot::holds_device)
        .then(|| SlotDevice {
            name: read_name(&w.name),
            signal: (w.last_rssi != NO_RSSI).then_some(w.last_rssi),
            last_packet_ms: (w.last_rx_age_ms != u32::MAX).then_some(w.last_rx_age_ms),
            packets: w.packets,
            gaps: protocol.counted(Counter::Gaps, w.gaps),
            link_losses: protocol.counted(Counter::LinkLosses, w.link_losses),
            latency: (w.latency_average_us != u32::MAX).then_some(Latency {
                average_us: w.latency_average_us,
                max_us: w.latency_max_us,
            }),
            pairing: read_pairing(w.pairing),
            battery,
            link: params.map(|params| DeviceLink {
                params,
                asked: (w.asked.interval_min != 0).then_some(w.asked),
            }),
            unifying: (protocol == Protocol::Unifying).then(|| UnifyingLink {
                wpid: [w.keyboard_id[0], w.keyboard_id[1]],
                serial: w.keyboard_serial,
                kind: w.keyboard_type,
            }),
        });
    Ok(Ok(Status {
        uptime_ms: w.uptime_ms,
        reset_cause: w.reset_cause,
        channel: w.channel,
        usb_live: w.usb_live,
        usb_suspended: w.usb_suspended,
        radio_failed: w.radio_failed,
        counters: Counters {
            invalid: protocol.counted(Counter::Invalid, w.invalid),
            dropped: w.dropped,
            usb_retries: w.usb_retries,
            merges: w.merges,
            surveys: protocol.counted(Counter::Surveys, w.surveys),
        },
        minute_next: w.minute_next,
        minute_oldest: w.minute_oldest,
        events_total: w.events_total,
        events_oldest: w.events_oldest,
        pairing_window: PairingWindow::from_wire(
            w.pairing_window,
            w.passkey,
            read_name(&w.pairing_name),
            w.passkey_entered,
            w.sole_left_s,
            w.pairing_left_s,
        )?,
        link: read_link(&w, protocol),
        slots,
        device: SlotStatus { slot: w.slot, held },
    }))
}

fn read_link_params(p: diagwire::LinkParams) -> Result<Option<LinkParams>> {
    if p.interval == 0 {
        return Ok(None);
    }
    let phy = |code| Phy::from_code(code).ok_or_else(|| unknown("PHY"));
    Ok(Some(LinkParams {
        interval: p.interval,
        latency: p.latency,
        timeout: p.timeout,
        tx_phy: phy(p.tx_phy)?,
        rx_phy: phy(p.rx_phy)?,
    }))
}

fn read_battery(b: diagwire::Battery) -> Result<Option<Battery>> {
    let charge = match Charging::from_code(b.charging) {
        Some(Charging::Discharging) => Some(ChargeState::Discharging),
        Some(Charging::Charging) => Some(ChargeState::Charging),
        Some(Charging::Charged) => Some(ChargeState::Charged),
        Some(Charging::BatteryFault) => Some(ChargeState::Fault),
        Some(Charging::Unknown) => None,
        None => return Err(unknown("battery state")),
    };
    Ok(match ((b.level != NO_BATTERY).then_some(b.level), charge) {
        (Some(level), charge) => Some(Battery::Level(level, charge)),
        (None, Some(charge)) => Some(Battery::Charge(charge)),
        (None, None) => None,
    })
}

fn read_pairing(flags: u8) -> Option<Pairing> {
    (flags & PAIRING_KNOWN != 0).then_some(Pairing {
        secure: flags & PAIRING_SECURE != 0,
        passkey: flags & PAIRING_PASSKEY != 0,
        bolt: flags & PAIRING_BOLT != 0,
    })
}

fn unknown(what: &str) -> anyhow::Error {
    anyhow::anyhow!("the dongle reports a {what} this tool does not know")
}

/// Printable ASCII only; `None` for an empty name.
fn read_name(bytes: &[u8; NAME_MAX]) -> Option<String> {
    let name: String = bytes
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '?'
            }
        })
        .collect();
    (!name.is_empty()).then_some(name)
}

/// A stored device's address as the dongle lists it, read for its protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceAddr {
    /// The dongle matches a forget against all of these bytes, the unused ones included.
    wire: [u8; ADDR_LEN],
    parts: AddrParts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrParts {
    /// Least significant byte first.
    Bluetooth {
        addr: [u8; EVENT_ADDR_LEN],
    },
    Nuphy {
        id: [u8; 4],
    },
    Unifying {
        wpid: [u8; 2],
        serial: [u8; 4],
        octet: u8,
    },
}

impl DeviceAddr {
    pub fn read(protocol: Protocol, wire: [u8; ADDR_LEN]) -> Self {
        let [b0, b1, b2, b3, b4, b5, b6] = wire;
        let parts = match protocol {
            Protocol::Bluetooth => AddrParts::Bluetooth {
                addr: [b1, b2, b3, b4, b5, b6],
            },
            Protocol::Nuphy => AddrParts::Nuphy {
                id: [b0, b1, b2, b3],
            },
            Protocol::Unifying => AddrParts::Unifying {
                wpid: [b0, b1],
                serial: [b2, b3, b4, b5],
                octet: b6,
            },
        };
        Self { wire, parts }
    }

    pub fn parts(&self) -> AddrParts {
        self.parts
    }

    pub fn wire_bytes(&self) -> &[u8; ADDR_LEN] {
        &self.wire
    }

    /// An event carries the stored address without its first byte, in every protocol.
    pub fn event_addr(&self) -> [u8; EVENT_ADDR_LEN] {
        let [_, rest @ ..] = self.wire;
        rest
    }
}

/// A device the dongle stores: under Bluetooth a bond, under NuPhy and Unifying the paired
/// keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredDevice {
    pub addr: DeviceAddr,
    pub kind: DeviceKind,
    pub name: Option<String>,
    /// The slot it holds; whether it is connected is in the slot table.
    pub slot: Option<u8>,
    /// `None` under NuPhy and Unifying.
    pub pairing: Option<Pairing>,
}

/// A new device heard while pairing is open, for the user to pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeardDevice {
    /// The address type, then the address bytes, least significant first.
    pub addr: [u8; ADDR_LEN],
    pub kind: DeviceKind,
    /// Lists Logitech's service, as a Logi Bolt device does.
    pub bolt: bool,
    pub signal: i8,
    pub name: Option<String>,
}

/// The new devices heard, in the order the dongle first heard them.
pub fn read_heard(payload: &[u8]) -> Result<Vec<HeardDevice>> {
    diagwire::decode_heard(payload)?
        .map(|h| {
            let h = h?;
            Ok(HeardDevice {
                addr: h.addr,
                kind: read_kind(h.kind)?,
                bolt: h.flags & HEARD_BOLT != 0,
                signal: h.rssi,
                name: read_name(&h.name),
            })
        })
        .collect()
}

/// The stored devices; under Bluetooth the most recently connected first.
pub fn read_devices(payload: &[u8], protocol: Protocol) -> Result<Vec<StoredDevice>> {
    diagwire::decode_devices(payload)?
        .map(|d| {
            let d = d?;
            Ok(StoredDevice {
                addr: DeviceAddr::read(protocol, d.addr),
                kind: read_kind(d.kind)?,
                name: read_name(&d.name),
                slot: (d.slot != NO_SLOT).then_some(d.slot),
                pairing: read_pairing(d.pairing),
            })
        })
        .collect()
}

fn read_link(w: &diagwire::Status, protocol: Protocol) -> Link {
    match protocol {
        Protocol::Bluetooth => Link::Bluetooth,
        Protocol::Unifying => Link::Unifying,
        Protocol::Nuphy => Link::Nuphy(NuphyLink {
            own: present(w.own),
            forced: present(w.forced),
            keyboard_id: present(w.keyboard_id),
        }),
    }
}

/// A minute's link-wide counters and the asked slot's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Minute {
    pub invalid: Option<u8>,
    pub dropped: u8,
    pub usb_retries: u8,
    pub noise: Option<Noise>,
    pub device: SlotMinute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotMinute {
    pub packets: u16,
    pub gaps: Option<u8>,
    pub link_losses: Option<u8>,
    pub rssi: Option<Rssi>,
    /// The longest a report waited in the dongle, in 0.1 ms; `None` when none was delivered.
    pub latency_max: Option<u16>,
}

impl Minute {
    /// `None` for a counter the dongle keeps only as a total, counts per slot or its protocol
    /// does not count.
    pub fn get(&self, counter: Counter) -> Option<u16> {
        match counter {
            Counter::Invalid => self.invalid.map(Into::into),
            Counter::Dropped => Some(self.dropped.into()),
            Counter::UsbRetries => Some(self.usb_retries.into()),
            _ => None,
        }
    }
}

impl SlotMinute {
    /// `None` for a counter the dongle counts link-wide or its protocol does not count.
    pub fn get(&self, counter: Counter) -> Option<u16> {
        match counter {
            Counter::Packets => Some(self.packets),
            Counter::LinkLosses => self.link_losses.map(Into::into),
            Counter::Gaps => self.gaps.map(Into::into),
            _ => None,
        }
    }
}

/// A reading the dongle had nothing for arrives as all zero bytes.
fn present<T: Default + PartialEq>(v: T) -> Option<T> {
    (v != T::default()).then_some(v)
}

pub fn decode_minutes(payload: &[u8], protocol: Protocol) -> Result<(u32, Vec<Minute>)> {
    let (first, items) = diagwire::decode_minutes(payload)?;
    let minutes = items
        .map(|m| {
            let m = m?;
            Ok(Minute {
                invalid: protocol.counted(Counter::Invalid, m.invalid),
                dropped: m.dropped,
                usb_retries: m.usb_retries,
                noise: present(m.noise),
                device: SlotMinute {
                    packets: m.packets,
                    gaps: protocol.counted(Counter::Gaps, m.gaps),
                    link_losses: protocol.counted(Counter::LinkLosses, m.link_losses),
                    rssi: present(m.rssi),
                    latency_max: present(m.latency_max),
                },
            })
        })
        .collect::<Result<_>>()?;
    Ok((first, minutes))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub time_ms: u64,
    /// `Err` with the type byte of an event `Detail` does not list.
    pub detail: Result<Detail, u8>,
    /// The slot of the device it is about.
    pub slot: Option<u8>,
    /// The kind of the device it is about.
    pub kind: Option<DeviceKind>,
    pub noise: Option<Noise>,
}

pub fn decode_noise(payload: &[u8]) -> Result<Vec<NoiseChannel>> {
    Ok(diagwire::decode_noise(payload)?.collect::<Result<_, _>>()?)
}

/// The noise the dongle decides its moves from, read between keyboard packets on the home
/// channel and in short scans on the others, fading over minutes.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    pub home: Option<u8>,
    /// The quietest bucket counted against a channel at the keyboard's current signal; `None`
    /// without a keyboard packet in the current or previous minute.
    pub threshold: Option<u8>,
    /// Whether the dongle holds the link where it is whatever the noise.
    pub paused: bool,
    pub hold_left_ms: u32,
    pub channels: Vec<WatchChannel>,
}

impl Watch {
    pub fn counted(&self, c: &WatchChannel) -> Option<u16> {
        (self.threshold.is_some() && c.readings() > 0).then_some(c.counted)
    }

    /// Home is never moved to.
    pub fn too_few(&self, c: &WatchChannel) -> bool {
        !c.enough && Some(c.channel) != self.home
    }
}

pub fn decode_watch(payload: &[u8]) -> Result<Watch> {
    let (head, channels) = diagwire::decode_watch(payload)?;
    let mut channels = channels.collect::<Result<Vec<WatchChannel>, _>>()?;
    channels.sort_unstable_by_key(|c| c.channel);
    Ok(Watch {
        home: present(head.home),
        threshold: present(head.threshold),
        paused: head.paused,
        hold_left_ms: head.hold_left_ms,
        channels,
    })
}

pub fn decode_events(payload: &[u8]) -> Result<(u32, Vec<Event>)> {
    let (first, items) = diagwire::decode_events(payload)?;
    let events = items
        .map(|e| {
            let e = e?;
            Ok(Event {
                time_ms: e.time_ms,
                detail: Detail::of(&e),
                slot: Some(e.slot).filter(|&slot| slot != NO_SLOT),
                kind: DeviceKind::from_code(e.kind),
                noise: present(e.noise),
            })
        })
        .collect::<Result<_>>()?;
    Ok((first, events))
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;

    fn fixture_text(name: &str) -> String {
        let path = format!("{}/../tool/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(path).unwrap()
    }

    fn parse_hex(text: &str) -> Vec<u8> {
        text.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    pub fn running() -> Running {
        read_board(&fixture("frozen/board-2.hex"))
            .unwrap()
            .running()
            .unwrap()
    }

    pub fn fixture(name: &str) -> Vec<u8> {
        parse_hex(&fixture_text(name))
    }

    pub fn one_heard() -> Vec<u8> {
        let mut heard = fixture("heard.hex");
        heard[0] = 1;
        heard.truncate(1 + diagwire::HEARD_LEN);
        heard
    }

    fn passkey_window(passkey: u32, name: Option<&str>, entry: PasskeyEntry) -> PairingWindow {
        PairingWindow::PasskeyAwaited(AwaitedPasskey {
            passkey,
            name: name.map(str::to_string),
            entry,
        })
    }

    pub fn awaited(passkey: u32, name: Option<&str>) -> PairingWindow {
        passkey_window(passkey, name, PasskeyEntry::Typed)
    }

    pub fn clicked(passkey: u32, name: Option<&str>) -> PairingWindow {
        clicked_entered(passkey, name, 0)
    }

    pub fn clicked_entered(passkey: u32, name: Option<&str>, entered: u8) -> PairingWindow {
        passkey_window(passkey, name, PasskeyEntry::Clicked { entered })
    }

    /// `payload`, a status reply, with `edit` applied to its fields.
    pub fn edit(payload: &[u8], edit: impl FnOnce(&mut diagwire::Status)) -> Vec<u8> {
        let mut s = diagwire::Status::decode(payload).unwrap();
        edit(&mut s);
        let mut out = [0; diagwire::PAYLOAD_MAX];
        let n = s.encode(&mut out);
        out[..n].to_vec()
    }

    pub fn edited(name: &str, f: impl FnOnce(&mut diagwire::Status)) -> Vec<u8> {
        edit(&fixture(name), f)
    }

    /// A minutes reply from `first` holding `n` minutes with `packets` from the asked slot.
    pub fn minutes_page(first: u32, n: usize, packets: u16) -> Vec<u8> {
        let minute = diagwire::Minute {
            packets: [packets; diagwire::SLOTS],
            ..Default::default()
        };
        let mut out = [0; diagwire::PAYLOAD_MAX];
        let len = diagwire::encode_minutes(&mut out, first, &vec![minute; n], 0);
        out[..len].to_vec()
    }

    pub fn events_page(first: u32, events: &[diagwire::Event]) -> Vec<u8> {
        let mut out = [0; diagwire::PAYLOAD_MAX];
        let len = diagwire::encode_events(&mut out, first, events);
        out[..len].to_vec()
    }

    pub fn devices_edited(edit: impl FnOnce(&mut [diagwire::Device])) -> Vec<u8> {
        let mut devices: Vec<diagwire::Device> = diagwire::decode_devices(&fixture("devices.hex"))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        edit(&mut devices);
        let mut out = [0; diagwire::DEVICES_MAX];
        let len = diagwire::encode_devices(&mut out, &devices);
        out[..len].to_vec()
    }

    /// The link status.hex and status-slot1.hex carry.
    pub const FIXTURE_LINK: DeviceLink = DeviceLink {
        params: LinkParams {
            interval: 6,
            latency: 44,
            timeout: 216,
            tx_phy: Phy::Le1M,
            rx_phy: Phy::Le1M,
        },
        asked: Some(AskedParams {
            interval_min: 6,
            interval_max: 9,
            latency: 44,
            timeout: 216,
        }),
    };

    fn run(s: &mut diagwire::Status, code: u8) {
        s.protocol = code;
        if code == Protocol::Unifying as u8 {
            s.channel = 62;
            s.own = [0; 3];
            s.forced = [0; 3];
        }
        if code == Protocol::Bluetooth as u8 {
            s.slots[0].ready = false;
        }
        s.params = Default::default();
        s.asked = Default::default();
    }

    /// A status reply from a dongle running `protocol`, with its pairing window and event count.
    pub fn status_with_window(
        protocol: Protocol,
        window: PairingWindow,
        events_total: u32,
    ) -> Vec<u8> {
        edited("status.hex", |s| {
            run(s, protocol as u8);
            s.pairing_left_s = window.closes_in().map_or(0, |left| left.as_secs() as u16);
            let (code, passkey, name, entered) = match window {
                PairingWindow::Closed => (Window::Closed, 0, None, 0),
                PairingWindow::Open { .. } => (Window::Open, 0, None, 0),
                PairingWindow::Picking { sole, .. } => {
                    s.sole_left_s = sole.as_ref().map_or(0, |c| c.left.as_secs() as u16);
                    (Window::Picking, 0, sole.and_then(|c| c.name), 0)
                }
                PairingWindow::Picked { name, .. } => (Window::Picked, 0, name, 0),
                PairingWindow::Pairing => (Window::Pairing, 0, None, 0),
                PairingWindow::PasskeyAwaited(a) => {
                    let (code, entered) = match a.entry {
                        PasskeyEntry::Typed => (Window::PasskeyAwaited, 0),
                        PasskeyEntry::Clicked { entered } => (Window::PasskeyClicked, entered),
                    };
                    (code, a.passkey, a.name, entered)
                }
            };
            s.passkey_entered = entered;
            s.pairing_window = code as u8;
            s.passkey = passkey;
            s.pairing_name = [0; NAME_MAX];
            if let Some(name) = name {
                s.pairing_name[..name.len()].copy_from_slice(name.as_bytes());
            }
            s.events_total = events_total;
        })
    }

    pub fn status_running(code: u8) -> Vec<u8> {
        edited("status.hex", |s| run(s, code))
    }

    /// Pairing is closed; `opened` reopens it.
    pub fn status_of(protocol: Protocol) -> Status {
        let mut s = read_status(&status_running(protocol as u8))
            .unwrap()
            .unwrap();
        s.pairing_window = PairingWindow::Closed;
        s
    }

    /// A Unifying dongle with six keyboard slots, the keyboards in slots 0 and 4 heard and slot 4's
    /// used last.
    pub fn six_unifying_keyboards() -> Status {
        let payload = edit(&status_running(Protocol::Unifying as u8), |s| {
            s.slot_count = 6;
            s.slots = [diagwire::Slot {
                kind: DeviceKind::Keyboard as u8,
                stored: true,
                ready: false,
                used_last: false,
            }; 6];
            s.slots[0].ready = true;
            s.slots[4].ready = true;
            s.slots[4].used_last = true;
        });
        let mut s = read_status(&payload).unwrap().unwrap();
        s.pairing_window = PairingWindow::Closed;
        s
    }

    pub fn counting_down(left_s: u64) -> PairingWindow {
        PairingWindow::Picking {
            closes_in: Duration::from_secs(42),
            sole: Some(SoleCountdown {
                name: Some("MX Master 3S".into()),
                left: Duration::from_secs(left_s),
            }),
        }
    }

    pub fn opened(mut s: Status) -> Status {
        s.pairing_window = PairingWindow::Open {
            closes_in: Duration::from_secs(30),
        };
        s
    }

    /// A Bluetooth dongle with a keyboard stored and a mouse connected, answering for the mouse,
    /// with pairing closed.
    pub fn mouse_status() -> Status {
        let mut s = read_status(&fixture("status-slot1.hex")).unwrap().unwrap();
        s.pairing_window = PairingWindow::Closed;
        s
    }

    pub fn nuphy(s: &mut Status) -> &mut NuphyLink {
        match &mut s.link {
            Link::Nuphy(nuphy) => nuphy,
            _ => panic!("not a NuPhy status"),
        }
    }

    pub fn unifying(s: &mut Status) -> &mut UnifyingLink {
        held(&mut s.device)
            .unifying
            .as_mut()
            .expect("not a Unifying status")
    }

    pub fn keyboard_slot() -> SlotStatus {
        SlotStatus {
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
        }
    }

    pub fn held(d: &mut SlotStatus) -> &mut SlotDevice {
        d.held.as_mut().expect("the slot holds no device")
    }

    pub fn unpaired(protocol: Protocol) -> Status {
        let mut s = status_of(protocol);
        for slot in &mut s.slots {
            slot.stored = false;
            slot.connected = false;
        }
        s.device.held = None;
        if let Link::Nuphy(nuphy) = &mut s.link {
            nuphy.own = None;
            nuphy.keyboard_id = None;
        }
        s
    }

    pub fn status_in_protocol(version: u8) -> Vec<u8> {
        let mut payload = fixture("status.hex");
        payload[0] = version;
        payload
    }

    pub fn fixture_lines(name: &str) -> Vec<Vec<u8>> {
        fixture_text(name).lines().map(parse_hex).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn a_board_name_holds_only_the_characters_zephyr_names_boards_with() {
        let reply = |name: &[u8]| {
            let mut out = [0; diagwire::PAYLOAD_MAX];
            let n = diagwire::encode_board(&mut out, name, &diagwire::Identity::default());
            out[..n].to_vec()
        };
        assert_eq!(
            read_board(&reply(b"holyiot_nrf52840_usb")).unwrap().name,
            HOLYIOT
        );
        for name in [&b"../x"[..], b"Pro", b"a b", b"a\n", b"", b"\xff"] {
            assert!(read_board(&reply(name)).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_board_reply_gives_what_the_board_runs_from_format_2_on() {
        assert_eq!(
            read_board(&fixture("frozen/board-2.hex")).unwrap(),
            BoardReply {
                name: PRO_MICRO.clone(),
                identity: Some(Identity {
                    firmware_version: [0, 12, 0],
                    commit: Some(Commit {
                        hash: [0x56, 0xea, 0x0a, 0x1f, 0x0c, 0xc1, 0x97, 0x42],
                        dirty: true,
                    }),
                    build_id: [0x3b, 0x0b, 0xdc, 0xb9, 0x8d, 0x22, 0xe0, 0x21],
                    image_start: 0x26000,
                    bootloader: Bootloader::Adafruit(Some([0, 6, 0])),
                    softdevice: SoftDevice::Named {
                        id: 140,
                        version: Some([6, 1, 1]),
                    },
                }),
            }
        );
        let mut outside_git = fixture("frozen/board-2.hex");
        outside_git[2 + 17 + 3] = 0;
        let identity = read_board(&outside_git).unwrap().identity.unwrap();
        assert_eq!(identity.commit, None);
        assert_eq!(
            read_board(&fixture("frozen/board.hex")).unwrap().identity,
            None
        );
    }

    fn decoded(payload: &[u8]) -> Option<Status> {
        read_status(payload).ok()?.ok()
    }

    #[test]
    fn heard_devices_match_fixture() {
        assert_eq!(
            read_heard(&fixture("heard.hex")).ok(),
            Some(vec![
                HeardDevice {
                    addr: [1, 0x5a, 0x3c, 0x11, 0xe0, 0xf2, 0xc8],
                    kind: DeviceKind::Mouse,
                    bolt: true,
                    signal: -60,
                    name: Some("MX Master 3S".into()),
                },
                HeardDevice {
                    addr: [1, 0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb],
                    kind: DeviceKind::Keyboard,
                    bolt: false,
                    signal: -80,
                    name: Some("MX Keys".into()),
                },
            ])
        );
    }

    #[test]
    fn stored_devices_match_fixture() {
        assert_eq!(
            read_devices(&fixture("devices.hex"), Protocol::Bluetooth).ok(),
            Some(vec![
                StoredDevice {
                    addr: DeviceAddr::read(
                        Protocol::Bluetooth,
                        [1, 0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb]
                    ),
                    kind: DeviceKind::Keyboard,
                    name: Some("MX Keys".into()),
                    slot: Some(0),
                    pairing: Some(Pairing {
                        secure: false,
                        passkey: true,
                        bolt: false,
                    }),
                },
                StoredDevice {
                    addr: DeviceAddr::read(
                        Protocol::Bluetooth,
                        [1, 0x5a, 0x3c, 0x11, 0xe0, 0xf2, 0xc8]
                    ),
                    kind: DeviceKind::Mouse,
                    name: Some("MX Master 3S".into()),
                    slot: Some(1),
                    pairing: Some(Pairing {
                        secure: true,
                        passkey: true,
                        bolt: true,
                    }),
                },
            ])
        );
    }

    #[test]
    fn a_stored_device_in_no_slot_reads_as_not_connected() {
        let payload = devices_edited(|d| d[0].slot = diagwire::NO_SLOT);
        let devices = read_devices(&payload, Protocol::Bluetooth).unwrap();
        assert_eq!(devices.first().map(|d| d.slot), Some(None));
    }

    #[test]
    fn a_device_list_cut_short_or_of_an_unknown_kind_is_refused() {
        let payload = devices_edited(|d| d[0].kind = 5);
        assert!(read_devices(&payload, Protocol::Bluetooth).is_err());
        let mut payload = fixture("devices.hex");
        payload.truncate(20);
        assert!(read_devices(&payload, Protocol::Bluetooth).is_err());
        assert_eq!(read_devices(&[0], Protocol::Bluetooth).unwrap(), []);
    }

    #[test]
    fn a_status_reads_a_radio_that_failed_to_start_in_any_protocol() {
        for protocol in Protocol::ALL {
            let running = status_running(protocol as u8);
            assert_eq!(decoded(&running).map(|s| s.radio_failed), Some(false));
            let failed = edit(&running, |s| s.radio_failed = true);
            assert_eq!(decoded(&failed).map(|s| s.radio_failed), Some(true));
        }
    }

    #[test]
    fn a_status_reads_a_keyboard_pairing() {
        let payload = edit(&status_running(Protocol::Nuphy as u8), |s| {
            s.pairing_window = Window::Pairing as u8
        });
        assert_eq!(
            decoded(&payload).map(|s| s.pairing_window),
            Some(PairingWindow::Pairing)
        );
    }

    #[test]
    fn a_bluetooth_status_reads_as_bluetooth_with_no_channels() {
        let s = status_of(Protocol::Bluetooth);
        assert_eq!(s.protocol(), Protocol::Bluetooth);
        assert!(s.keyboard_channels().is_empty());
        assert_eq!(Protocol::from_code(3), Some(Protocol::Bluetooth));
        assert_eq!(Protocol::Bluetooth.name(), "Bluetooth");
    }

    #[test]
    fn a_bluetooth_dongle_counts_no_channel_or_link_events() {
        use Counter::*;
        assert_eq!(
            Protocol::Bluetooth.counters(),
            [Packets, Dropped, UsbRetries, Merges]
        );
    }

    #[test]
    fn a_keyboard_listens_on_its_protocols_channels() {
        let mut s = status_of(Protocol::Nuphy);
        nuphy(&mut s).own = Some([30, 26, 44]);
        assert_eq!(s.keyboard_channels(), [16, 22, 26, 30, 44, 48, 58, 72, 78]);
        nuphy(&mut s).own = None;
        assert_eq!(s.keyboard_channels(), NUPHY_FIXED_CHANNELS);
        assert_eq!(
            status_of(Protocol::Unifying).keyboard_channels(),
            UNIFYING_CHANNELS
        );
    }

    #[test]
    fn stepping_wraps_around_the_channels() {
        let channels = [5, 8, 11];
        assert_eq!(step_channel(&channels, 5, Step::Up), Some(8));
        assert_eq!(step_channel(&channels, 11, Step::Up), Some(5));
        assert_eq!(step_channel(&channels, 5, Step::Down), Some(11));
        assert_eq!(step_channel(&channels, 9, Step::Down), Some(8));
        assert_eq!(step_channel(&channels, 9, Step::Up), Some(11));
        assert_eq!(step_channel(&[], 9, Step::Up), None);
    }

    #[test]
    fn an_all_zero_keyboard_id_reads_as_none() {
        let payload = edited("status.hex", |s| s.keyboard_id = [0; 4]);
        let mut s = read_status(&payload).unwrap().unwrap();
        assert_eq!(nuphy(&mut s).keyboard_id, None);
    }

    #[test]
    fn the_reserved_signal_and_age_values_read_as_no_reading() {
        let payload = edited("status.hex", |s| {
            s.last_rssi = diagwire::NO_RSSI;
            s.last_rx_age_ms = u32::MAX;
        });
        let device = decoded(&payload).and_then(|s| s.device.held);
        assert_eq!(
            device.map(|d| (d.signal, d.last_packet_ms)),
            Some((None, None))
        );
    }

    #[test]
    fn status_fixture_decodes() {
        assert_eq!(
            decoded(&fixture("status.hex")),
            Some(Status {
                uptime_ms: 0x01_0203_0405,
                reset_cause: 1,
                channel: 26,
                usb_live: true,
                usb_suspended: false,
                radio_failed: false,
                counters: Counters {
                    invalid: Some(1),
                    dropped: 2,
                    usb_retries: 5,
                    merges: 6,
                    surveys: Some(7),
                },
                minute_next: 1500,
                minute_oldest: 60,
                events_total: 600,
                events_oldest: 88,
                pairing_window: PairingWindow::Open {
                    closes_in: Duration::ZERO,
                },
                link: Link::Nuphy(NuphyLink {
                    own: Some([26, 30, 34]),
                    forced: Some([62, 52, 44]),
                    keyboard_id: Some([0x70, 0x15, 0xa3, 0x29]),
                }),
                slots: vec![Slot {
                    kind: DeviceKind::Keyboard,
                    stored: true,
                    connected: true,
                    used_last: false,
                }],
                device: SlotStatus {
                    slot: 0,
                    held: Some(SlotDevice {
                        name: Some("MX Keys".into()),
                        signal: Some(-71),
                        last_packet_ms: Some(12),
                        packets: 1000,
                        gaps: Some(8),
                        link_losses: Some(4),
                        latency: Some(Latency {
                            average_us: 850,
                            max_us: 4200,
                        }),
                        pairing: None,
                        battery: Some(Battery::Level(85, Some(ChargeState::Charging))),
                        link: Some(FIXTURE_LINK),
                        unifying: None,
                    }),
                },
            })
        );
        assert_eq!(
            decoded(&status_running(Protocol::Unifying as u8))
                .and_then(|s| s.device.held)
                .map(|d| d.unifying),
            Some(Some(UnifyingLink {
                wpid: [0x70, 0x15],
                serial: [0xb8, 0xbc, 0xd5, 0xb3],
                kind: 1,
            }))
        );
    }

    #[test]
    fn each_charge_code_decodes_to_its_state() {
        for (code, charge) in [
            (0, ChargeState::Discharging),
            (1, ChargeState::Charging),
            (2, ChargeState::Charged),
            (3, ChargeState::Fault),
        ] {
            let payload = edited("status.hex", |s| {
                s.battery = diagwire::Battery {
                    level: 0x40,
                    charging: code,
                }
            });
            assert_eq!(
                decoded(&payload)
                    .and_then(|s| s.device.held)
                    .and_then(|d| d.battery),
                Some(Battery::Level(0x40, Some(charge)))
            );
        }
    }

    #[test]
    fn a_battery_charging_with_no_level_decodes_with_its_level_unknown() {
        let payload = edited("status.hex", |s| {
            s.battery = diagwire::Battery {
                level: diagwire::NO_BATTERY,
                charging: Charging::Charging as u8,
            }
        });
        assert_eq!(
            decoded(&payload)
                .and_then(|s| s.device.held)
                .and_then(|d| d.battery),
            Some(Battery::Charge(ChargeState::Charging))
        );
    }

    fn board_edited(f: impl FnOnce(&mut diagwire::Identity)) -> Vec<u8> {
        let payload = fixture("frozen/board-2.hex");
        let board = decode_board(&payload).unwrap();
        let mut identity = board.identity.unwrap();
        f(&mut identity);
        let mut out = [0; diagwire::PAYLOAD_MAX];
        let n = diagwire::encode_board(&mut out, board.name, &identity);
        out[..n].to_vec()
    }

    #[test]
    fn a_board_reply_in_format_3_names_the_forks_revision() {
        let identity = read_board(&fixture("frozen/board-3.hex"))
            .unwrap()
            .identity
            .unwrap();
        assert_eq!(
            identity.bootloader,
            Bootloader::SpareDongle {
                version: [0, 6, 0],
                revision: NonZeroU8::MIN,
            }
        );
        let stock = board_edited(|i| i.boot.bootloader_revision = 0);
        assert_eq!(
            read_board(&stock).unwrap().identity.unwrap().bootloader,
            Bootloader::Adafruit(Some([0, 6, 0]))
        );
    }

    #[test]
    fn a_board_reply_with_an_unknown_bootloader_is_refused() {
        assert!(read_board(&board_edited(|i| i.boot.loader = 9)).is_err());
    }

    #[test]
    fn bytes_in_a_nordic_bootloader_version_are_not_read_as_one() {
        let payload = board_edited(|i| {
            i.boot.loader = Loader::Nordic as u8;
            i.boot.bootloader = [1, 2, 3];
        });
        let identity = read_board(&payload).unwrap().identity.unwrap();
        assert_eq!(identity.bootloader, Bootloader::Nordic);
    }

    #[test]
    fn a_mouse_slot_status_decodes_with_the_slot_table() {
        assert_eq!(
            decoded(&fixture("status-slot1.hex")),
            Some(Status {
                uptime_ms: 0x01_0203_0405,
                reset_cause: 1,
                channel: 0,
                usb_live: true,
                usb_suspended: false,
                radio_failed: false,
                counters: Counters {
                    invalid: None,
                    dropped: 2,
                    usb_retries: 5,
                    merges: 6,
                    surveys: None,
                },
                minute_next: 1500,
                minute_oldest: 60,
                events_total: 600,
                events_oldest: 88,
                pairing_window: awaited(123_456, Some("MX Keys")),
                link: Link::Bluetooth,
                slots: vec![
                    Slot {
                        kind: DeviceKind::Keyboard,
                        stored: true,
                        connected: false,
                        used_last: false,
                    },
                    Slot {
                        kind: DeviceKind::Mouse,
                        stored: true,
                        connected: true,
                        used_last: false,
                    },
                ],
                device: SlotStatus {
                    slot: 1,
                    held: Some(SlotDevice {
                        name: Some("MX Master 3S".into()),
                        signal: Some(-60),
                        last_packet_ms: Some(250),
                        packets: 2000,
                        gaps: None,
                        link_losses: None,
                        latency: None,
                        pairing: Some(Pairing {
                            secure: true,
                            passkey: false,
                            bolt: false,
                        }),
                        battery: None,
                        link: Some(FIXTURE_LINK),
                        unifying: None,
                    }),
                },
            })
        );
    }

    fn softdevice_with(id: u32, version: u32) -> Option<SoftDevice> {
        let payload = board_edited(|i| {
            i.boot.softdevice_id = id;
            i.boot.softdevice_version = version;
        });
        Some(read_board(&payload).ok()?.identity?.softdevice)
    }

    #[test]
    fn a_softdevice_without_an_id_is_known_by_its_firmware_id() {
        assert_eq!(
            softdevice_with(0, 0),
            Some(SoftDevice::Unnamed { fwid: 0x00b6 })
        );
    }

    #[test]
    fn a_softdevice_without_a_version_keeps_its_id() {
        assert_eq!(
            softdevice_with(140, 0),
            Some(SoftDevice::Named {
                id: 140,
                version: None
            })
        );
    }

    #[test]
    fn a_softdevice_version_splits_into_major_minor_and_bugfix() {
        assert_eq!(
            softdevice_with(132, 7_003_012),
            Some(SoftDevice::Named {
                id: 132,
                version: Some([7, 3, 12])
            })
        );
    }

    fn slot(kind: DeviceKind, stored: bool, connected: bool) -> Slot {
        Slot {
            kind,
            stored,
            connected,
            used_last: false,
        }
    }

    use DeviceKind::{Keyboard, Mouse};

    #[test]
    fn a_keyboard_alone_shows_only_its_slot() {
        let slots = [slot(Keyboard, true, false), slot(Mouse, false, false)];
        assert_eq!(shown_slots(&slots), [0]);
    }

    #[test]
    fn a_mouse_alone_shows_only_its_slot() {
        let slots = [slot(Keyboard, false, false), slot(Mouse, true, true)];
        assert_eq!(shown_slots(&slots), [1]);
    }

    #[test]
    fn slots_stored_or_connected_show_in_slot_order() {
        let slots = [slot(Keyboard, false, true), slot(Mouse, true, false)];
        assert_eq!(shown_slots(&slots), [0, 1]);
    }

    #[test]
    fn with_nothing_stored_or_connected_slot_0_shows() {
        let slots = [slot(Keyboard, false, false), slot(Mouse, false, false)];
        assert_eq!(shown_slots(&slots), [0]);
        assert_eq!(shown_slots(&[]), [0]);
    }

    #[test]
    fn a_slot_of_an_unknown_kind_is_refused() {
        let payload = edited("status.hex", |s| s.slots[0].kind = 7);
        assert!(read_status(&payload).is_err());
    }

    #[test]
    fn a_link_on_an_unknown_phy_is_refused() {
        let payload = edited("status.hex", |s| s.params.rx_phy = 3);
        assert!(read_status(&payload).is_err());
    }

    #[test]
    fn a_zero_pairing_byte_reads_as_closed() {
        let payload = edited("status.hex", |s| s.pairing_window = Window::Closed as u8);
        assert_eq!(
            read_status(&payload).unwrap().unwrap().pairing_window,
            PairingWindow::Closed
        );
    }

    #[test]
    fn an_unknown_pairing_window_is_refused() {
        let payload = edited("status.hex", |s| s.pairing_window = Window::ALL.len() as u8);
        assert!(read_status(&payload).is_err());
    }

    #[test]
    fn a_clicked_passkey_window_reads_as_a_passkey_entered_by_clicks() {
        let payload = status_with_window(Protocol::Bluetooth, clicked(623, Some("MX Master")), 0);
        assert_eq!(
            read_status(&payload).unwrap().unwrap().pairing_window,
            clicked(623, Some("MX Master"))
        );
    }

    fn window_with_entered(window: Window, entered: u8) -> PairingWindow {
        let payload = edit(&fixture("status-slot1.hex"), |s| {
            s.pairing_window = window as u8;
            s.passkey_entered = entered;
        });
        read_status(&payload).unwrap().unwrap().pairing_window
    }

    #[test]
    fn a_window_waiting_for_a_pick_reads_as_picking() {
        let picking = PairingWindow::Picking {
            closes_in: Duration::from_secs(42),
            sole: None,
        };
        let payload = status_with_window(Protocol::Bluetooth, picking.clone(), 0);
        assert_eq!(
            read_status(&payload).unwrap().unwrap().pairing_window,
            picking
        );
    }

    #[test]
    fn a_picking_window_carries_the_count_down_to_its_only_device() {
        let picking = PairingWindow::Picking {
            closes_in: Duration::from_secs(42),
            sole: Some(SoleCountdown {
                name: Some("MX Keys".into()),
                left: Duration::from_secs(4),
            }),
        };
        let payload = status_with_window(Protocol::Bluetooth, picking.clone(), 0);
        assert_eq!(
            read_status(&payload).unwrap().unwrap().pairing_window,
            picking
        );
    }

    #[test]
    fn an_open_window_carries_its_time_left() {
        let open = PairingWindow::Open {
            closes_in: Duration::from_secs(27),
        };
        let payload = status_with_window(Protocol::Nuphy, open.clone(), 0);
        assert_eq!(read_status(&payload).unwrap().unwrap().pairing_window, open);
    }

    #[test]
    fn a_picked_window_carries_the_device_name() {
        let payload = edit(&fixture("status-slot1.hex"), |s| {
            s.pairing_window = Window::Picked as u8;
        });
        assert_eq!(
            read_status(&payload).unwrap().unwrap().pairing_window,
            PairingWindow::Picked {
                name: Some("MX Keys".into()),
                closes_in: Duration::ZERO,
            }
        );
    }

    #[test]
    fn a_clicked_passkey_window_carries_the_clicks_made() {
        assert_eq!(
            window_with_entered(Window::PasskeyClicked, 3),
            clicked_entered(123_456, Some("MX Keys"), 3)
        );
    }

    #[test]
    fn a_click_count_past_the_passkey_reads_as_every_click() {
        let PairingWindow::PasskeyAwaited(a) = window_with_entered(Window::PasskeyClicked, 12)
        else {
            panic!("no passkey awaited");
        };
        assert_eq!(a.entry, PasskeyEntry::Clicked { entered: 10 });
        assert!(a.clicks_done());
    }

    #[test]
    fn a_typed_passkey_window_carries_no_count() {
        assert_eq!(
            window_with_entered(Window::PasskeyAwaited, 3),
            awaited(123_456, Some("MX Keys"))
        );
    }

    fn device_named(protocol: Protocol, name: &[u8]) -> Option<String> {
        let payload = edit(&status_running(protocol as u8), |s| {
            s.name = [0; NAME_MAX];
            s.name[..name.len()].copy_from_slice(name);
        });
        read_status(&payload)
            .unwrap()
            .unwrap()
            .device
            .held
            .and_then(|d| d.name)
    }

    #[test]
    fn a_device_name_keeps_only_printable_ascii() {
        let name = device_named(Protocol::Unifying, b"MX\x1b[2J\xffKeys");
        assert_eq!(name.as_deref(), Some("MX?[2J?Keys"));
    }

    #[test]
    fn a_device_name_can_fill_its_field() {
        let name = device_named(Protocol::Nuphy, b"Twenty-four letters long");
        assert_eq!(name.as_deref(), Some("Twenty-four letters long"));
    }

    #[test]
    fn a_device_without_a_name_has_none() {
        assert_eq!(device_named(Protocol::Unifying, b""), None);
    }

    #[test]
    fn noise_fixture_decodes() {
        let n = decode_noise(&fixture("noise.hex")).unwrap();
        assert_eq!(n.len(), 79);
        assert_eq!(
            n[0],
            NoiseChannel {
                channel: 2,
                loudest: -100,
                average: -100
            }
        );
        assert_eq!(
            n[1],
            NoiseChannel {
                channel: 3,
                loudest: -50,
                average: -88
            }
        );
        assert_eq!(
            n[78],
            NoiseChannel {
                channel: 80,
                loudest: -30,
                average: -30
            }
        );
    }

    #[test]
    fn watch_fixture_decodes() {
        let w = decode_watch(&fixture("watch.hex")).unwrap();
        assert_eq!(w.home, Some(41));
        assert_eq!(w.threshold, Some(2));
        assert!(!w.paused);
        assert_eq!(w.hold_left_ms, 30_000);
        assert_eq!(
            w.channels,
            [
                WatchChannel {
                    channel: 2,
                    enough: true,
                    counted: 0,
                    buckets: [60, 0, 0, 0, 0, 0]
                },
                WatchChannel {
                    channel: 41,
                    enough: true,
                    counted: 291,
                    buckets: [1000, 200, 30, 5, 0, 1]
                },
                WatchChannel {
                    channel: 62,
                    enough: false,
                    counted: 0,
                    buckets: [10, 20, 0, 0, 0, 0]
                },
            ]
        );
    }

    #[test]
    fn a_watch_lists_its_channels_by_number() {
        let mut payload = vec![78, 2, 0, 0, 0, 0, 0, 3];
        for channel in [16, 78, 42] {
            payload.extend([channel, 1, 0, 0]);
            payload.extend([0; 4 * NOISE_BUCKETS]);
        }
        let w = decode_watch(&payload).unwrap();
        let listed: Vec<u8> = w.channels.iter().map(|c| c.channel).collect();
        assert_eq!(listed, [16, 42, 78]);
    }

    #[test]
    fn a_paused_watch_without_home_or_threshold_decodes_as_none() {
        let w = decode_watch(&[0, 0, 1, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!((w.home, w.threshold, w.paused), (None, None, true));
        assert!(w.channels.is_empty());
    }

    #[test]
    fn a_channel_without_readings_counts_nothing() {
        let mut payload = vec![41, 2, 0, 0, 0, 0, 0, 1, 41, 0, 0, 0];
        payload.extend([0; 4 * NOISE_BUCKETS]);
        let w = decode_watch(&payload).unwrap();
        assert_eq!(w.counted(&w.channels[0]), None);
    }

    fn refusal(version: u8) -> String {
        read_status(&status_in_protocol(version))
            .unwrap()
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn an_older_dongle_is_told_to_update_its_firmware() {
        assert_eq!(
            refusal(VERSION - 1),
            "the dongle's firmware is too old for this tool; update it with `spare-dongle flash`"
        );
    }

    #[test]
    fn a_newer_dongle_is_told_to_update_the_tool() {
        assert_eq!(
            refusal(VERSION + 1),
            "the dongle's firmware is too new for this tool; update spare-dongle to use it"
        );
    }

    #[test]
    fn short_payload_is_refused() {
        assert!(read_status(&fixture("status.hex")[..40]).is_err());
    }

    #[test]
    fn an_unknown_protocol_in_status_is_refused() {
        assert!(read_status(&status_running(7)).is_err());
    }

    #[test]
    fn minutes_fixture_decodes_into_link_wide_and_slot_parts() {
        assert_eq!(
            decode_minutes(&fixture("minutes.hex"), Protocol::Nuphy).ok(),
            Some((
                1440,
                vec![
                    Minute {
                        invalid: Some(0),
                        dropped: 0,
                        usb_retries: 1,
                        noise: Some(Noise {
                            peak: -41,
                            busy: 102,
                            strong: 5
                        }),
                        device: SlotMinute {
                            packets: 300,
                            gaps: Some(3),
                            link_losses: Some(0),
                            rssi: Some(Rssi {
                                min: -80,
                                avg: -70,
                                max: -60
                            }),
                            latency_max: Some(4087),
                        },
                    },
                    Minute {
                        invalid: Some(0),
                        dropped: 0,
                        usb_retries: 0,
                        noise: None,
                        device: SlotMinute {
                            packets: 0,
                            gaps: Some(0),
                            link_losses: Some(1),
                            rssi: None,
                            latency_max: None,
                        },
                    },
                ]
            ))
        );
    }

    #[test]
    fn bluetooth_does_not_count_invalid() {
        let s = read_status(&status_running(Protocol::Bluetooth as u8))
            .unwrap()
            .unwrap();
        assert_eq!(s.counters.get(Counter::Invalid), None);
        let (_, minutes) = decode_minutes(&fixture("minutes.hex"), Protocol::Bluetooth).unwrap();
        assert_eq!(minutes[0].get(Counter::Invalid), None);
    }

    #[test]
    fn events_fixture_decodes_with_each_events_slot() {
        assert_eq!(
            decode_events(&fixture("events.hex")).ok(),
            Some((
                88,
                vec![
                    Event {
                        time_ms: 5000,
                        detail: Ok(Detail::LinkLost {
                            rssi: -71,
                            since_input_s: 0,
                            gap_ms: 1200,
                        }),
                        slot: Some(0),
                        kind: Some(DeviceKind::Keyboard),
                        noise: Some(Noise {
                            peak: -50,
                            busy: 2500,
                            strong: 300
                        })
                    },
                    Event {
                        time_ms: 7000,
                        detail: Ok(Detail::Survey {
                            picked: [26, 30, 34],
                        }),
                        slot: None,
                        kind: None,
                        noise: None
                    },
                ]
            ))
        );
    }

    #[test]
    fn a_unifying_dongle_has_none_of_the_counters_only_nuphy_counts() {
        let s = status_of(Protocol::Unifying);
        assert_eq!(s.counters.surveys, None);
        let d = s.device.held.as_ref().unwrap();
        assert_eq!((d.link_losses, d.gaps), (None, None));
        assert_eq!(s.counters.get(Counter::Merges), Some(6));
        let (_, m) = decode_minutes(&fixture("minutes.hex"), Protocol::Unifying).unwrap();
        assert_eq!(
            m.first().map(|m| (m.device.link_losses, m.device.gaps)),
            Some((None, None))
        );
        assert_eq!(m.first().and_then(|m| m.get(Counter::UsbRetries)), Some(1));
    }

    #[test]
    fn padding_after_the_count_is_ignored() {
        let mut payload = fixture("minutes.hex");
        payload.resize(CHUNK, 0);
        assert_eq!(
            decode_minutes(&payload, Protocol::Nuphy).unwrap().1.len(),
            2
        );
    }

    #[test]
    fn a_minute_of_other_devices_packets_has_no_signal() {
        let payload = minutes_page(0, 1, 5);
        let (_, m) = decode_minutes(&payload, Protocol::Nuphy).unwrap();
        assert_eq!(
            m.first()
                .map(|m| (m.device.packets, m.device.rssi, m.noise)),
            Some((5, None, None))
        );
    }
}
