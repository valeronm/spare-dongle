use crate::protocol::{
    AskedParams, AwaitedPasskey, Battery, Bootloader, ChargeState, Latency, LinkParams, Pairing,
    PasskeyEntry, Phy, Protocol, Running, Slot, SoftDevice, Status,
};

/// A device that advertised no name shows as unnamed.
pub fn shown_name(name: Option<&str>) -> &str {
    name.unwrap_or(UNNAMED)
}

/// Follows the name of a device that paired in Logi Bolt mode.
const BOLT: &str = "Bolt";

/// Between the parts of a device title, and before a name's Bolt mark.
pub const TITLE_SEPARATOR: &str = " · ";

/// Stands in for a device that has not sent its name.
pub const UNNAMED: &str = "unnamed";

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

/// The passkey as entered: six digits, or one click per bit, the most significant first.
pub fn passkey_entry(a: &AwaitedPasskey) -> String {
    passkey_entries(a).join(" ")
}

/// The six digits as one entry, or one entry per click, each but the last with its comma.
pub fn passkey_entries(a: &AwaitedPasskey) -> Vec<String> {
    if a.entry == PasskeyEntry::Typed {
        return vec![format!("{:06}", a.passkey)];
    }
    (0..diagwire::CLICK_PASSKEY_BITS)
        .rev()
        .map(|bit| {
            let side = if a.passkey >> bit & 1 == 1 {
                "right"
            } else {
                "left"
            };
            if bit == 0 {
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

pub fn waits_for_passkey(who: &str) -> String {
    format!("{who} waits for the passkey")
}

pub fn usb_state(live: bool, suspended: bool) -> &'static str {
    match (live, suspended) {
        (_, true) => "suspended",
        (true, false) => "live",
        (false, false) => "not configured",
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

pub const KEYBOARD_PAIRING: &str = "a keyboard is pairing";

fn health_name(health: LinkHealth) -> &'static str {
    match health {
        LinkHealth::RadioFailed => "the radio failed to start",
        LinkHealth::NotPaired => "not paired",
        LinkHealth::Waiting => "not connected",
        LinkHealth::Connected => "connected",
    }
}

/// Ordered from worst to best.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkHealth {
    RadioFailed,
    NotPaired,
    Waiting,
    Connected,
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

fn protocol_security(protocol: Protocol) -> Option<&'static str> {
    match protocol {
        Protocol::Nuphy => Some("no protection"),
        Protocol::Unifying => Some("weak at any time"),
        Protocol::Bluetooth => None,
    }
}

pub fn device_security(
    protocol: Protocol,
    pairing_method: Option<Pairing>,
) -> Option<(String, Tone)> {
    match pairing_method {
        Some(p) => Some((pairing(p), Tone::Pairing(p))),
        None => protocol_security(protocol).map(|rating| (rating.into(), Tone::Weak)),
    }
}

pub fn pairing(p: Pairing) -> String {
    let method = if p.secure { "secure" } else { "legacy" };
    let passkey = if p.passkey { "passkey" } else { "no passkey" };
    format!("{method}, {passkey}")
}

pub fn battery(b: Battery) -> String {
    let name = |c| match c {
        ChargeState::Discharging => "discharging",
        ChargeState::Charging => "charging",
        ChargeState::Charged => "charged",
        ChargeState::Fault => "battery fault",
    };
    match b {
        Battery::Level(level, None | Some(ChargeState::Discharging)) => format!("{level}%"),
        Battery::Level(level, Some(c)) => format!("{level}%, {}", name(c)),
        Battery::Charge(c) => name(c).into(),
    }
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

const RESET_CAUSES: [&str; 17] = [
    "pin",
    "software",
    "brownout",
    "power-on",
    "watchdog",
    "debug",
    "security",
    "low-power wake",
    "cpu lockup",
    "parity",
    "pll",
    "clock",
    "hardware",
    "user",
    "temperature",
    "bootloader",
    "flash",
];

pub fn reset_causes(bits: u32) -> String {
    let names: Vec<_> = RESET_CAUSES
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0)
        .map(|(_, name)| *name)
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

pub fn board_facts(r: &Running) -> [(&'static str, String); 3] {
    let i = &r.identity;
    let bootloader = match i.bootloader {
        Bootloader::Adafruit(Some(v)) => format!("Adafruit {}", version(v)),
        Bootloader::Adafruit(None) => "Adafruit".into(),
        Bootloader::Nordic => "Nordic USB DFU".into(),
    };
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

pub fn uptime(ms: u64) -> String {
    let s = ms / 1000;
    let (days, h, m, s) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    if days > 0 {
        format!("{days}d {h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}
