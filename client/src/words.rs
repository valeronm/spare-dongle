use crate::protocol::ProtocolInfo as _;
use crate::protocol::{
    AddrParts, AskedParams, AwaitedPasskey, Battery, Bootloader, ChargeState, Counter,
    EVENT_ADDR_LEN, Latency, LinkParams, Pairing, PairingWindow, PasskeyEntry, Phy, Protocol,
    ResetCause, Running, Slot, SlotDevice, SoftDevice, Status, StoredDevice,
};

pub fn plain(text: impl Into<String>) -> (String, Tone) {
    (text.into(), Tone::Plain)
}

/// A device that advertised no name shows as unnamed.
pub fn shown_name(name: Option<&str>) -> &str {
    name.unwrap_or(UNNAMED)
}

/// Follows the name of a device that paired in Logi Bolt mode.
const BOLT: &str = "Bolt";
/// Between the parts of a device title, and before a name's Bolt mark.
pub const TITLE_SEPARATOR: &str = " · ";
const UNNAMED: &str = "unnamed";

/// The name with its Bolt mark, split where the mark starts.
pub fn name_parts(name: &str, bolt: bool) -> Vec<(String, Tone)> {
    let mut parts = vec![(name.to_string(), Tone::Plain)];
    if bolt {
        parts.extend([
            (TITLE_SEPARATOR.into(), Tone::Plain),
            (BOLT.into(), Tone::Bolt),
        ]);
    }
    parts
}

pub fn device_name(d: &StoredDevice) -> &str {
    shown_name(d.name.as_deref())
}

/// A stored device's name with its Bolt mark.
pub fn device_title(d: &StoredDevice) -> String {
    joined(&name_parts(
        device_name(d),
        d.pairing.is_some_and(|p| p.bolt),
    ))
}

pub fn joined(parts: &[(String, Tone)]) -> String {
    parts.iter().map(|(text, _)| text.as_str()).collect()
}

/// What a piece of a line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Pairing(Pairing),
    Weak,
    Bolt,
    File,
    Version,
    Serial,
    Device,
    Address,
    Protocol(Protocol),
    Passkey,
    /// A device's number in a list, which picks the device.
    Number,
}

/// What the dongle does once a device is picked.
pub fn pairing_picked(name: Option<&str>) -> String {
    format!("pairing {}", shown_name(name))
}

pub fn sole_pairs_in(name: Option<&str>, left: std::time::Duration) -> String {
    format!(
        "{} pairs in {} s unless another device is heard",
        shown_name(name),
        left.as_secs()
    )
}

pub fn closes_in(left: std::time::Duration) -> String {
    format!("closes in {} s", left.as_secs())
}

fn address(most_significant_first: impl Iterator<Item = u8>) -> String {
    let bytes: Vec<String> = most_significant_first.map(|b| format!("{b:02X}")).collect();
    bytes.join(":")
}

pub fn device_address(d: &StoredDevice) -> Vec<(String, Tone)> {
    let value = |text: String| (text, Tone::Address);
    match d.addr.parts() {
        AddrParts::Bluetooth { addr } => vec![value(event_address(&addr))],
        AddrParts::Nuphy { id } => vec![plain("ID "), value(hex(&id))],
        AddrParts::Unifying {
            wpid,
            serial,
            octet,
        } => vec![
            plain("serial "),
            value(hex(&serial)),
            plain(", WPID "),
            value(hex(&wpid)),
            plain(", address "),
            value(hex(&[octet])),
        ],
    }
}

pub fn event_address(addr: &[u8; EVENT_ADDR_LEN]) -> String {
    address(addr.iter().rev().copied())
}

pub fn pairing_open(protocol: Protocol, window: &PairingWindow) -> String {
    let how = pairing_how(protocol);
    match window.closes_in() {
        Some(left) => format!("within {} s, {how}", left.as_secs()),
        None => how.to_string(),
    }
}

pub fn pairing_how(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Nuphy => "hold Fn+4 on the keyboard for 3 s",
        Protocol::Unifying => {
            "switch the device off and on, after holding its Easy-Switch key until it blinks fast if it has one"
        }
        Protocol::Bluetooth => {
            "put the keyboard or mouse in Bluetooth pairing mode, then pick it, or wait if it is the only one listed"
        }
    }
}

/// The passkey as entered: six digits, or one click per bit, the most significant first.
pub fn passkey_entry(a: &AwaitedPasskey) -> String {
    passkey_entries(a).join(" ")
}

/// The six digits as one entry, or one entry per click, each but the last with its comma.
fn passkey_entries(a: &AwaitedPasskey) -> Vec<String> {
    if a.entry == PasskeyEntry::Typed {
        return vec![format!("{:06}", a.passkey)];
    }
    a.right_clicks()
        .zip((0..diagwire::CLICK_PASSKEY_BITS).rev())
        .map(|(right, more)| {
            let side = if right { "right" } else { "left" };
            if more == 0 {
                side.to_string()
            } else {
                format!("{side},")
            }
        })
        .collect()
}

/// The device's advertised name, or a word for it where it gave none.
pub fn waiting_device(a: &AwaitedPasskey) -> &str {
    a.name.as_deref().unwrap_or(match a.entry {
        PasskeyEntry::Typed => "keyboard",
        PasskeyEntry::Clicked { .. } => "device",
    })
}

/// The words asking for the passkey a device waits for.
pub struct PasskeyPrompt {
    pub verb: &'static str,
    /// The digits as one entry, or one entry per click.
    pub entries: Vec<String>,
    pub after: String,
    /// The step that ends a passkey entered by clicks.
    pub close: Option<&'static str>,
}

impl PasskeyPrompt {
    /// The prompt as one line.
    pub fn parts(&self) -> Vec<(String, Tone)> {
        let close = self.close.map(|c| format!(" {c}")).unwrap_or_default();
        vec![
            plain(format!("{} ", self.verb)),
            (self.entries.join(" "), Tone::Passkey),
            plain(format!(" {}{close}", self.after)),
        ]
    }
}

const BOTH_BUTTONS: &str = "both buttons together";

pub fn passkey_prompt(a: &AwaitedPasskey) -> PasskeyPrompt {
    let device = waiting_device(a);
    let (verb, after, close) = match a.entry {
        PasskeyEntry::Typed => ("type", format!("on the {device} and press enter"), None),
        PasskeyEntry::Clicked { .. } => (
            "click",
            format!("on the {device}, then"),
            Some(BOTH_BUTTONS),
        ),
    };
    PasskeyPrompt {
        verb,
        entries: passkey_entries(a),
        after,
        close,
    }
}

/// How far the device got through a passkey entered by clicks.
pub fn passkey_progress(a: &AwaitedPasskey) -> Option<String> {
    let PasskeyEntry::Clicked { entered } = a.entry else {
        return None;
    };
    let clicks = format!("{entered} of {} clicks", diagwire::CLICK_PASSKEY_BITS);
    Some(if a.clicks_done() {
        format!("{clicks}, now {BOTH_BUTTONS}")
    } else {
        clicks
    })
}

pub fn waits_for_passkey(who: &str) -> String {
    format!("{who} waits for the passkey")
}

pub const PAIRING_CLOSED_UNPAIRED: &str = "pairing closed with no device paired";

/// The first release whose dongles report their version.
pub const FIRST_REPORTING: [u8; 3] = [0, 12, 0];

/// A dongle that reports no version runs firmware from before the first release that does.
pub fn firmware_version(identity: Option<&crate::protocol::Identity>) -> String {
    identity.map_or_else(
        || format!("before {}", version(FIRST_REPORTING)),
        |i| version(i.firmware_version),
    )
}

crate::with_all! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[cfg_attr(
        feature = "serde",
        derive(serde::Serialize),
        serde(rename_all = "kebab-case")
    )]
    pub enum Usb {
        Live,
        Suspended,
        NotConfigured,
    }
}

/// A suspended bus keeps its configuration.
pub fn usb(live: bool, suspended: bool) -> Usb {
    match (live, suspended) {
        (_, true) => Usb::Suspended,
        (true, false) => Usb::Live,
        (false, false) => Usb::NotConfigured,
    }
}

pub fn usb_state(live: bool, suspended: bool) -> &'static str {
    match usb(live, suspended) {
        Usb::Suspended => "suspended",
        Usb::Live => "live",
        Usb::NotConfigured => "not configured",
    }
}

pub fn pairing_offer(forced: Option<[u8; 3]>) -> String {
    forced.map_or("picks channels by survey".into(), |f| {
        format!("offers channels {} {} {}, set by hand", f[0], f[1], f[2])
    })
}

pub fn paired(own: [u8; 3]) -> String {
    format!("paired {} {} {}", own[0], own[1], own[2])
}

const STATUS_LABEL_WIDTH: usize = 10;

pub fn status_label(label: &str) -> String {
    format!("{:<STATUS_LABEL_WIDTH$}", format!("{label} "))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn state_name(s: &Status) -> &'static str {
    health_name(link_health(s))
}

pub fn slot_state(s: &Status, slot: &Slot) -> &'static str {
    health_name(slot_health(s, slot))
}

pub fn slot_connection(slot: &Slot) -> &'static str {
    health_name(connection_health(slot))
}

/// A radio that failed to start overrides every slot's own state.
pub fn slot_health(s: &Status, slot: &Slot) -> LinkHealth {
    if s.radio_failed {
        LinkHealth::RadioFailed
    } else {
        connection_health(slot)
    }
}

fn connection_health(slot: &Slot) -> LinkHealth {
    match (slot.connected, slot.stored) {
        (true, _) => LinkHealth::Connected,
        (false, true) => LinkHealth::Waiting,
        (false, false) => LinkHealth::NotPaired,
    }
}

/// A link is connected while any of its slots is.
pub fn link_health(s: &Status) -> LinkHealth {
    s.slots
        .iter()
        .map(|slot| slot_health(s, slot))
        .max()
        .unwrap_or(LinkHealth::NotPaired)
}

pub const DEVICE_PAIRING: &str = "a device is pairing";

fn health_name(health: LinkHealth) -> &'static str {
    match health {
        LinkHealth::RadioFailed => "the radio failed to start",
        LinkHealth::NotPaired => "not paired",
        LinkHealth::Waiting => "not connected",
        LinkHealth::Connected => "connected",
    }
}

crate::with_all! {
    /// Ordered from worst to best.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    #[cfg_attr(
        feature = "serde",
        derive(serde::Serialize),
        serde(rename_all = "kebab-case")
    )]
    pub enum LinkHealth {
        RadioFailed,
        NotPaired,
        Waiting,
        Connected,
    }
}

pub fn unifying_kind(kind: u8) -> Option<&'static str> {
    Some(match kind {
        0x01 => "keyboard",
        0x02 => "mouse",
        0x03 => "numpad",
        0x04 => "presenter",
        0x07 => "remote",
        0x08 => "trackball",
        0x09 => "touchpad",
        0x0a => "tablet",
        0x0b => "gamepad",
        0x0c => "joystick",
        _ => return None,
    })
}

pub fn duration(ms: u32) -> String {
    let s = ms / 1000;
    match ms {
        0..1_000 => format!("{ms} ms"),
        1_000..60_000 => format!("{s} s"),
        60_000..3_600_000 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s / 60 % 60),
    }
}

pub fn last_packet(age_ms: Option<u32>) -> String {
    age_ms.map_or("no packet since boot".into(), |ms| {
        format!("last packet {} ago", duration(ms))
    })
}

pub fn signal(d: &SlotDevice) -> String {
    let level = d.signal.map_or(String::new(), |dbm| format!("{dbm} dBm, "));
    format!("{level}{}", last_packet(d.last_packet_ms))
}

/// `None` where it depends on how each device paired.
pub fn protocol_security(protocol: Protocol) -> Option<&'static str> {
    match protocol {
        Protocol::Nuphy => Some("no protection"),
        Protocol::Unifying => Some("weak at any time"),
        Protocol::Bluetooth => None,
    }
}

pub fn pairing(p: Pairing) -> String {
    let method = if p.secure { "secure" } else { "legacy" };
    let passkey = if p.passkey { "passkey" } else { "no passkey" };
    format!("{method}, {passkey}")
}

/// A link that averaged -70 dBm had no gaps, and gaps followed packets at -78 dBm or weaker.
const SIGNAL_GOOD_DBM: i8 = -70;
const SIGNAL_WEAK_DBM: i8 = -78;
/// Unmeasured: a link at `SIGNAL_GOOD_DBM` already had no gaps.
const SIGNAL_STRONG_DBM: i8 = -60;

/// One to four.
pub fn signal_bars(dbm: i8) -> u8 {
    match dbm {
        SIGNAL_STRONG_DBM.. => 4,
        SIGNAL_GOOD_DBM.. => 3,
        SIGNAL_WEAK_DBM.. => 2,
        _ => 1,
    }
}

crate::with_all! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[cfg_attr(
        feature = "serde",
        derive(serde::Serialize),
        serde(rename_all = "kebab-case")
    )]
    pub enum SignalQuality {
        Good,
        Fair,
        Weak,
    }
}

pub fn signal_quality(dbm: i8) -> SignalQuality {
    match signal_bars(dbm) {
        3.. => SignalQuality::Good,
        2 => SignalQuality::Fair,
        _ => SignalQuality::Weak,
    }
}

pub fn signal_weak(dbm: i8) -> bool {
    signal_quality(dbm) == SignalQuality::Weak
}

const BATTERY_LOW_PERCENT: u8 = 15;

pub fn battery_low(percent: u8) -> bool {
    percent <= BATTERY_LOW_PERCENT
}

pub fn battery(b: Battery) -> String {
    let name = |c| match c {
        ChargeState::Discharging => "discharging",
        ChargeState::Charging => "charging",
        ChargeState::Charged => "charged",
        ChargeState::Fault => "battery fault",
    };
    match b {
        Battery::Level(level, c) => match level_charge(c) {
            None => format!("{level}%"),
            Some(c) => format!("{level}%, {}", name(c)),
        },
        Battery::Charge(c) => name(c).into(),
    }
}

/// The charge state worth showing beside a known level, which alone implies discharging.
pub fn level_charge(c: Option<ChargeState>) -> Option<ChargeState> {
    c.filter(|c| *c != ChargeState::Discharging)
}

fn decimal(whole: u32, thousandths: u32) -> String {
    let rest = format!("{thousandths:03}");
    match rest.trim_end_matches('0') {
        "" => whole.to_string(),
        r => format!("{whole}.{r}"),
    }
}

fn interval_ms(units: u16) -> String {
    let us = u32::from(units) * 1250;
    decimal(us / 1000, us % 1000)
}

fn timeout_text(units: u16) -> String {
    let ms = u32::from(units) * 10;
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{} s", decimal(ms / 1000, ms % 1000))
    }
}

fn phy_name(phy: Phy) -> &'static str {
    match phy {
        Phy::Le1M => "1M",
        Phy::Le2M => "2M",
        Phy::Coded => "Coded",
    }
}

fn timing(interval: String, latency: u16, timeout: u16) -> String {
    format!(
        "{interval} ms, latency {latency}, timeout {}",
        timeout_text(timeout)
    )
}

fn phy_text(p: &LinkParams) -> String {
    if p.tx_phy == p.rx_phy {
        phy_name(p.tx_phy).to_string()
    } else {
        format!("{}/{}", phy_name(p.tx_phy), phy_name(p.rx_phy))
    }
}

pub fn params_text(p: &LinkParams) -> String {
    format!(
        "{}, {}",
        timing(interval_ms(p.interval), p.latency, p.timeout),
        phy_text(p)
    )
}

pub fn params_short(p: &LinkParams) -> String {
    format!("{} ms · {}", interval_ms(p.interval), phy_text(p))
}

pub fn asked_text(a: Option<&AskedParams>) -> String {
    let Some(a) = a else {
        return "nothing".into();
    };
    let interval = if a.interval_min == a.interval_max {
        interval_ms(a.interval_min)
    } else {
        format!(
            "{}–{}",
            interval_ms(a.interval_min),
            interval_ms(a.interval_max)
        )
    };
    timing(interval, a.latency, a.timeout)
}

pub fn tenths_ms(t: u64) -> String {
    format!("{}.{} ms", t / 10, t % 10)
}

/// In milliseconds to a tenth, rounded half up.
pub fn latency(l: Option<Latency>) -> String {
    let Some(l) = l else {
        return "no report yet".into();
    };
    let tenths = |us: u32| tenths_ms((u64::from(us) + 50) / 100);
    format!("{} average, {} max", tenths(l.average_us), tenths(l.max_us))
}

fn reset_cause(cause: ResetCause) -> &'static str {
    match cause {
        ResetCause::Pin => "pin",
        ResetCause::Software => "software",
        ResetCause::Brownout => "brownout",
        ResetCause::PowerOn => "power-on",
        ResetCause::Watchdog => "watchdog",
        ResetCause::Debug => "debug",
        ResetCause::Security => "security",
        ResetCause::LowPowerWake => "low-power wake",
        ResetCause::CpuLockup => "cpu lockup",
        ResetCause::Parity => "parity",
        ResetCause::Pll => "pll",
        ResetCause::Clock => "clock",
        ResetCause::Hardware => "hardware",
        ResetCause::User => "user",
        ResetCause::Temperature => "temperature",
        ResetCause::Bootloader => "bootloader",
        ResetCause::Flash => "flash",
    }
}

pub fn reset_causes(bits: u32) -> String {
    let names: Vec<_> = ResetCause::from_bits(bits)
        .into_iter()
        .map(reset_cause)
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

pub fn reset_by(bits: u32) -> String {
    format!("reset by {}", reset_causes(bits))
}

pub fn version<T: std::fmt::Display>([major, minor, patch]: [T; 3]) -> String {
    format!("{major}.{minor}.{patch}")
}

/// Reads what `version` writes.
pub fn read_version(text: &str) -> Option<[u8; 3]> {
    let parts: Vec<u8> = text
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    <[u8; 3]>::try_from(parts).ok()
}

pub fn board_and_firmware(r: &Running) -> [String; 2] {
    let [(_, board), (_, bootloader), (_, softdevice)] = board_facts(r);
    let softdevice = match r.identity.softdevice {
        SoftDevice::Absent => "no SoftDevice".into(),
        _ => format!("SoftDevice {softdevice}"),
    };
    let [(_, firmware), (_, commit), (_, build_id)] = firmware_facts(r);
    [
        format!("{board}, bootloader {bootloader}, {softdevice}"),
        format!("{firmware}, commit {commit}, build ID {build_id}"),
    ]
}

pub fn bootloader_name(bootloader: &Bootloader) -> String {
    match *bootloader {
        Bootloader::Adafruit(Some(v)) => format!("Adafruit {}", version(v)),
        Bootloader::Adafruit(None) => "Adafruit".into(),
        Bootloader::SpareDongle {
            version: v,
            revision,
        } => format!("SpareDongle {} r{revision}", version(v)),
        Bootloader::Nordic => "Nordic USB DFU".into(),
    }
}

pub fn board_facts(r: &Running) -> [(&'static str, String); 3] {
    let i = &r.identity;
    let bootloader = bootloader_name(&i.bootloader);
    let softdevice = match i.softdevice {
        SoftDevice::Absent => "none".into(),
        SoftDevice::Unnamed { fwid } => format!("FWID {fwid:#06x}"),
        SoftDevice::Named { id, version } => {
            let version = version.map_or(String::new(), |v| format!(" {}", self::version(v)));
            format!("S{id}{version}")
        }
    };
    [
        ("board", r.board.to_string()),
        ("bootloader", bootloader),
        ("SoftDevice", softdevice),
    ]
}

pub fn firmware_facts(r: &Running) -> [(&'static str, String); 3] {
    let i = &r.identity;
    let commit = match i.commit {
        Some(c) => format!("{}{}", hex(&c.hash), if c.dirty { " (dirty)" } else { "" }),
        None => "unknown".into(),
    };
    [
        ("firmware", version(i.firmware_version)),
        ("commit", commit),
        ("build ID", hex(&i.build_id)),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Uptime {
    /// None in the first day.
    pub days: Option<u64>,
    pub hours: u64,
    pub minutes: u64,
    pub seconds: u64,
}

pub fn uptime_parts(ms: u64) -> Uptime {
    let s = ms / 1000;
    Uptime {
        days: Some(s / 86400).filter(|&days| days > 0),
        hours: s / 3600 % 24,
        minutes: s / 60 % 60,
        seconds: s % 60,
    }
}

pub fn uptime(ms: u64) -> String {
    let Uptime {
        days,
        hours: h,
        minutes: m,
        seconds: s,
    } = uptime_parts(ms);
    match days {
        Some(days) => format!("{days}d {h:02}:{m:02}:{s:02}"),
        None => format!("{h:02}:{m:02}:{s:02}"),
    }
}

/// The link-wide counters `s`'s protocol counts, in the order status lists them.
pub fn counters(s: &Status) -> Vec<(Counter, u32)> {
    s.protocol()
        .counters()
        .iter()
        .filter_map(|&counter| Some((counter, s.counters.get(counter)?)))
        .collect()
}

pub fn counters_line(s: &Status) -> String {
    let counters: Vec<String> = counters(s)
        .into_iter()
        .map(|(counter, value)| format!("{} {value}", counter.name()))
        .collect();
    counters.join(" ")
}

pub fn history_line(s: &Status) -> String {
    format!(
        "{} minutes, {} events held",
        s.minutes_held(),
        s.events_held()
    )
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use super::*;
    use crate::protocol::{
        Commit, DeviceAddr, DeviceKind,
        testing::{running, status_of, unpaired},
    };

    #[test]
    fn bars_drop_at_each_limit_and_one_bar_is_weak() {
        let bars = [-60, -61, -70, -71, -78, -79].map(signal_bars);
        assert_eq!(bars, [4, 3, 3, 2, 2, 1]);
        assert!(signal_weak(-79) && !signal_weak(-78));
        assert!(battery_low(15) && !battery_low(16));
    }

    #[test]
    fn link_params_read_in_milliseconds_and_seconds() {
        let p = LinkParams {
            interval: 6,
            latency: 44,
            timeout: 216,
            tx_phy: Phy::Le1M,
            rx_phy: Phy::Le1M,
        };
        assert_eq!(params_text(&p), "7.5 ms, latency 44, timeout 2.16 s, 1M");
        let p = LinkParams {
            interval: 12,
            latency: 6,
            timeout: 43,
            tx_phy: Phy::Le2M,
            rx_phy: Phy::Le1M,
        };
        assert_eq!(params_text(&p), "15 ms, latency 6, timeout 430 ms, 2M/1M");
        let p = LinkParams {
            interval: 9,
            latency: 0,
            timeout: 400,
            tx_phy: Phy::Coded,
            rx_phy: Phy::Coded,
        };
        assert_eq!(params_text(&p), "11.25 ms, latency 0, timeout 4 s, Coded");
    }

    #[test]
    fn short_link_params_hold_the_interval_and_phy() {
        let p = LinkParams {
            interval: 6,
            latency: 44,
            timeout: 216,
            tx_phy: Phy::Le1M,
            rx_phy: Phy::Le1M,
        };
        assert_eq!(params_short(&p), "7.5 ms · 1M");
    }

    #[test]
    fn a_request_reads_as_a_range_or_one_interval() {
        let a = AskedParams {
            interval_min: 6,
            interval_max: 9,
            latency: 44,
            timeout: 216,
        };
        assert_eq!(
            asked_text(Some(&a)),
            "7.5–11.25 ms, latency 44, timeout 2.16 s"
        );
        let a = AskedParams {
            interval_max: 6,
            ..a
        };
        assert_eq!(asked_text(Some(&a)), "7.5 ms, latency 44, timeout 2.16 s");
        assert_eq!(asked_text(None), "nothing");
    }

    #[test]
    fn a_battery_reads_as_its_level_and_charging() {
        let level = |level, charge| battery(Battery::Level(level, charge));
        assert_eq!(level(85, Some(ChargeState::Discharging)), "85%");
        assert_eq!(level(85, Some(ChargeState::Charging)), "85%, charging");
        assert_eq!(level(100, Some(ChargeState::Charged)), "100%, charged");
        assert_eq!(level(40, None), "40%");
        assert_eq!(battery(Battery::Charge(ChargeState::Charging)), "charging");
        assert_eq!(level(64, Some(ChargeState::Fault)), "64%, battery fault");
        assert_eq!(
            battery(Battery::Charge(ChargeState::Fault)),
            "battery fault"
        );
        assert_eq!(
            battery(Battery::Charge(ChargeState::Discharging)),
            "discharging"
        );
    }

    #[test]
    fn the_sole_countdown_calls_a_device_without_a_name_unnamed() {
        assert_eq!(
            sole_pairs_in(None, std::time::Duration::from_secs(2)),
            "unnamed pairs in 2 s unless another device is heard"
        );
    }

    #[test]
    fn a_pairing_reads_as_its_method_and_whether_a_passkey_was_typed() {
        let words = |secure, passkey| {
            pairing(Pairing {
                secure,
                passkey,
                bolt: false,
            })
        };
        assert_eq!(words(true, true), "secure, passkey");
        assert_eq!(words(true, false), "secure, no passkey");
        assert_eq!(words(false, true), "legacy, passkey");
        assert_eq!(words(false, false), "legacy, no passkey");
    }

    #[test]
    fn durations_switch_units_past_each_threshold() {
        assert_eq!(duration(840), "840 ms");
        assert_eq!(duration(12_400), "12 s");
        assert_eq!(duration(269_817), "4 min 29 s");
        assert_eq!(duration(3_900_000), "1 h 5 min");
    }

    #[test]
    fn last_packet_reads_in_the_largest_fitting_units() {
        assert_eq!(last_packet(Some(269_817)), "last packet 4 min 29 s ago");
        assert_eq!(last_packet(None), "no packet since boot");
    }

    #[test]
    fn names_each_reset_cause_bit() {
        assert_eq!(reset_causes(0x11), "pin, watchdog");
        assert_eq!(reset_causes(0), "none");
    }

    #[test]
    fn the_board_row_names_the_board_its_bootloader_and_softdevice() {
        let mut r = running();
        assert_eq!(
            board_and_firmware(&r)[0],
            "promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1"
        );
        r.board = crate::protocol::HOLYIOT.clone();
        r.identity.bootloader = Bootloader::Nordic;
        r.identity.softdevice = SoftDevice::Absent;
        assert_eq!(
            board_and_firmware(&r)[0],
            "holyiot_nrf52840_usb, bootloader Nordic USB DFU, no SoftDevice"
        );
        r.identity.bootloader = Bootloader::SpareDongle {
            version: [0, 11, 0],
            revision: NonZeroU8::MIN,
        };
        assert!(board_and_firmware(&r)[0].contains(", bootloader SpareDongle 0.11.0 r1, "));
    }

    #[test]
    fn a_missing_version_or_softdevice_is_named_as_such() {
        let mut r = running();
        r.identity.bootloader = Bootloader::Adafruit(None);
        r.identity.softdevice = SoftDevice::Unnamed { fwid: 0x00b6 };
        assert_eq!(
            board_and_firmware(&r)[0],
            "promicro_nrf52840, bootloader Adafruit, SoftDevice FWID 0x00b6"
        );
        r.identity.softdevice = SoftDevice::Named {
            id: 140,
            version: None,
        };
        assert!(board_and_firmware(&r)[0].ends_with(", SoftDevice S140"));
    }

    #[test]
    fn the_firmware_row_gives_the_version_commit_and_build_id() {
        let mut r = running();
        assert_eq!(
            board_and_firmware(&r)[1],
            "0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021"
        );
        r.identity.commit = r.identity.commit.map(|c| Commit { dirty: false, ..c });
        assert_eq!(
            board_and_firmware(&r)[1],
            "0.12.0, commit 56ea0a1f0cc19742, build ID 3b0bdcb98d22e021"
        );
        r.identity.commit = None;
        assert_eq!(
            board_and_firmware(&r)[1],
            "0.12.0, commit unknown, build ID 3b0bdcb98d22e021"
        );
    }

    #[test]
    fn a_version_prints_dotted() {
        assert_eq!(version([0, 12, 3]), "0.12.3");
    }

    #[test]
    fn uptime_shows_days_only_when_there_are_some() {
        assert_eq!(uptime(3_723_000), "01:02:03");
        assert_eq!(uptime(90_061_000), "1d 01:01:01");
    }

    #[test]
    fn an_idle_nuphy_link_is_not_connected_or_not_paired() {
        let mut s = status_of(Protocol::Nuphy);
        s.slots[0].connected = false;
        assert_eq!(state_name(&s), "not connected");
        assert!(matches!(link_health(&s), LinkHealth::Waiting));
        let s = unpaired(Protocol::Nuphy);
        assert_eq!(state_name(&s), "not paired");
        assert!(matches!(link_health(&s), LinkHealth::NotPaired));
    }

    #[test]
    fn a_bluetooth_link_with_nothing_connected_is_not_connected_or_not_paired() {
        let mut s = status_of(Protocol::Bluetooth);
        s.slots[0].stored = true;
        assert_eq!(state_name(&s), "not connected");
        assert!(matches!(link_health(&s), LinkHealth::Waiting));
        for slot in &mut s.slots {
            slot.stored = false;
        }
        assert_eq!(state_name(&s), "not paired");
        assert!(matches!(link_health(&s), LinkHealth::NotPaired));
    }

    #[test]
    fn unifying_states_have_names() {
        let mut s = status_of(Protocol::Unifying);
        assert_eq!(state_name(&s), "connected");
        s.slots[0].connected = false;
        assert_eq!(state_name(&s), "not connected");
        assert_eq!(state_name(&unpaired(Protocol::Unifying)), "not paired");
    }

    #[test]
    fn a_unifying_device_type_has_a_name_when_the_tool_knows_it() {
        assert_eq!(unifying_kind(1), Some("keyboard"));
        assert_eq!(unifying_kind(2), Some("mouse"));
        assert_eq!(unifying_kind(0x7f), None);
    }

    #[test]
    fn the_passkey_prompt_keeps_the_leading_zeros() {
        let a = AwaitedPasskey {
            passkey: 1234,
            name: None,
            entry: PasskeyEntry::Typed,
        };
        assert_eq!(
            joined(&passkey_prompt(&a).parts()),
            "type 001234 on the keyboard and press enter"
        );
        assert_eq!(passkey_entry(&a), "001234");
    }

    #[test]
    fn the_passkey_prompt_names_the_keyboard_by_its_advertised_name() {
        let a = AwaitedPasskey {
            passkey: 1234,
            name: Some("MX Keys".into()),
            entry: PasskeyEntry::Typed,
        };
        assert_eq!(
            joined(&passkey_prompt(&a).parts()),
            "type 001234 on the MX Keys and press enter"
        );
    }

    #[test]
    fn a_clicked_passkey_reads_as_ten_clicks_then_both_buttons() {
        let a = AwaitedPasskey {
            passkey: 623,
            name: Some("MX Master".into()),
            entry: PasskeyEntry::Clicked { entered: 0 },
        };
        assert_eq!(
            joined(&passkey_prompt(&a).parts()),
            "click right, left, left, right, right, left, right, right, right, right \
             on the MX Master, then both buttons together"
        );
        assert_eq!(
            passkey_entry(&a),
            "right, left, left, right, right, left, right, right, right, right"
        );
    }

    #[test]
    fn a_clicked_passkey_counts_the_clicks_made() {
        let a = AwaitedPasskey {
            passkey: 623,
            name: None,
            entry: PasskeyEntry::Clicked { entered: 3 },
        };
        assert_eq!(passkey_progress(&a).as_deref(), Some("3 of 10 clicks"));
        let clicked = AwaitedPasskey {
            entry: PasskeyEntry::Clicked { entered: 10 },
            ..a.clone()
        };
        assert_eq!(
            passkey_progress(&clicked).as_deref(),
            Some("10 of 10 clicks, now both buttons together")
        );
        let typed = AwaitedPasskey {
            entry: PasskeyEntry::Typed,
            ..a
        };
        assert_eq!(passkey_progress(&typed), None);
    }

    #[test]
    fn a_bluetooth_pairing_opens_for_a_pick() {
        let picking = PairingWindow::Picking {
            closes_in: std::time::Duration::from_secs(59),
            sole: None,
        };
        assert_eq!(
            pairing_open(Protocol::Bluetooth, &picking),
            "within 59 s, put the keyboard or mouse in Bluetooth pairing mode, then pick it, or wait if it is the only one listed"
        );
        let open = PairingWindow::Open {
            closes_in: std::time::Duration::from_secs(30),
        };
        assert_eq!(
            pairing_open(Protocol::Nuphy, &open),
            "within 30 s, hold Fn+4 on the keyboard for 3 s"
        );
        assert_eq!(
            pairing_open(Protocol::Nuphy, &PairingWindow::Pairing),
            "hold Fn+4 on the keyboard for 3 s"
        );
    }

    #[test]
    fn two_places_holding_one_unifying_keyboard_read_differently() {
        let mut keyboard = StoredDevice {
            addr: DeviceAddr::read(
                Protocol::Unifying,
                [0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3, 0x07],
            ),
            kind: DeviceKind::Keyboard,
            name: Some("MX Keys".into()),
            slot: Some(0),
            pairing: None,
        };
        let a = joined(&device_address(&keyboard));
        keyboard.addr = DeviceAddr::read(
            Protocol::Unifying,
            [0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3, 0x08],
        );
        let b = joined(&device_address(&keyboard));
        assert_eq!(a, "serial b8bcd5b3, WPID 408a, address 07");
        assert_eq!(b, "serial b8bcd5b3, WPID 408a, address 08");
    }

    #[test]
    fn names_the_forced_channels_or_the_survey() {
        assert_eq!(
            pairing_offer(Some([62, 52, 44])),
            "offers channels 62 52 44, set by hand"
        );
        assert_eq!(pairing_offer(None), "picks channels by survey");
    }
}
