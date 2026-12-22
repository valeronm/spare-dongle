use chrono::{DateTime, Duration, Local};

use crate::board::Runs;
use crate::flashing::Flashing;
use crate::protocol::ProtocolInfo as _;
use crate::protocol::{
    Action, AddrParts, AskedParams, AwaitedPasskey, BUSY_DBM, Battery, Bootloader, ChargeState,
    CrashReason, Detail, DeviceKind, Divert, EVENT_ADDR_LEN, Event, Forgotten, HeardDevice,
    Latency, Link, LinkParams, Moved, Noise, Pairing, PairingWindow, PasskeyEntry, Phy, Protocol,
    Running, STRONG_DBM, Slot, SoftDevice, Status, StoredDevice, Up, Watch, Wheel, bucket_floor,
};

fn plain(text: impl Into<String>) -> (String, Tone) {
    (text.into(), Tone::Plain)
}

pub fn action_question(action: Action) -> Vec<(String, Tone)> {
    vec![plain(match action {
        Action::Reboot => "Reboot the dongle?",
        Action::Bootloader => "Reboot the dongle into its bootloader?",
        Action::Clear => "Clear the counters, history and events?",
        Action::Reset => {
            "Erase every device, bond and setting the dongle stores? The dongle reboots as new."
        }
    })]
}

fn address(most_significant_first: impl Iterator<Item = u8>) -> String {
    let bytes: Vec<String> = most_significant_first.map(|b| format!("{b:02X}")).collect();
    bytes.join(":")
}

fn device_address(d: &StoredDevice) -> Vec<(String, Tone)> {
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

fn device_name(d: &StoredDevice) -> &str {
    shown_name(d.name.as_deref())
}

/// A stored device's name with its Bolt mark.
pub fn device_title(d: &StoredDevice) -> String {
    joined(&name_parts(
        device_name(d),
        d.pairing.is_some_and(|p| p.bolt),
    ))
}

/// A device that advertised no name shows as unnamed.
pub fn shown_name(name: Option<&str>) -> &str {
    name.unwrap_or(UNNAMED)
}

/// The item a numbered list numbers `place`, counting from 1.
pub fn device_at<T>(list: &[T], place: usize) -> Option<&T> {
    list.get(place.checked_sub(1)?)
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
    /// A device's number in a list, which picks the device.
    Number,
}

#[derive(Debug)]
pub struct DeviceLine {
    columns: Vec<(String, Tone)>,
    /// Whether the device is the one of its kind used last, or `None` while it is not connected.
    used_last: Option<bool>,
    pairing: Option<Pairing>,
}

impl DeviceLine {
    pub fn parts(&self) -> Vec<(String, Tone)> {
        let mut parts = self.columns.clone();
        match self.used_last {
            Some(true) => parts.push(("  used last".into(), Tone::Plain)),
            Some(false) => parts.push(("  connected".into(), Tone::Plain)),
            None => {}
        }
        if let Some(p) = self.pairing {
            let separator = if self.used_last.is_some() { ", " } else { "  " };
            parts.extend([
                (separator.into(), Tone::Plain),
                (pairing(p), Tone::Pairing(p)),
            ]);
        }
        parts
    }
}

impl std::fmt::Display for DeviceLine {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.parts()
            .iter()
            .try_for_each(|(text, _)| f.write_str(text))
    }
}

/// Numbered lines of a kind, a name with its Bolt mark and a last column, the names padded so the
/// last columns line up.
fn numbered_lines<'a>(
    rows: impl Iterator<Item = (DeviceKind, &'a str, bool, Vec<(String, Tone)>)>,
) -> Vec<Vec<(String, Tone)>> {
    let width = |text: &str| text.chars().count();
    let rows: Vec<_> = rows
        .map(|(kind, name, bolt, last)| {
            let name = name_parts(name, bolt);
            let w = name.iter().map(|(text, _)| width(text)).sum::<usize>();
            (kind, name, w, last)
        })
        .collect();
    let kinds = rows.iter().map(|r| width(r.0.name())).max().unwrap_or(0);
    let widest = rows.iter().map(|r| r.2).max().unwrap_or(0);
    rows.into_iter()
        .enumerate()
        .map(|(i, (kind, name, w, last))| {
            let mut line = vec![
                ((i + 1).to_string(), Tone::Number),
                (format!("  {:kinds$}  ", kind.name()), Tone::Plain),
            ];
            line.extend(name);
            line.push((format!("{:pad$}  ", "", pad = widest - w), Tone::Plain));
            line.extend(last);
            line
        })
        .collect()
}

/// One numbered line per stored device, in the order `forget` counts them, each connected one marked
/// from its slot in `slots`.
pub fn device_lines(list: &[StoredDevice], slots: &[Slot]) -> Vec<DeviceLine> {
    if list.is_empty() {
        return vec![DeviceLine {
            columns: vec![("no device is stored".into(), Tone::Plain)],
            used_last: None,
            pairing: None,
        }];
    }
    let rows = list.iter().map(|d| {
        let bolt = d.pairing.is_some_and(|p| p.bolt);
        (d.kind, device_name(d), bolt, device_address(d))
    });
    numbered_lines(rows)
        .into_iter()
        .zip(list)
        .map(|(columns, d)| DeviceLine {
            columns,
            used_last: d
                .slot
                .and_then(|n| slots.get(usize::from(n)))
                .filter(|slot| slot.connected)
                .map(|slot| slot.used_last),
            pairing: d.pairing,
        })
        .collect()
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

/// One numbered line per device heard in pairing mode, in the order a number picks them.
pub fn heard_lines(heard: &[HeardDevice]) -> Vec<Vec<(String, Tone)>> {
    numbered_lines(heard.iter().map(|h| {
        (
            h.kind,
            shown_name(h.name.as_deref()),
            h.bolt,
            vec![plain(format!("{} dBm", h.signal))],
        )
    }))
}

pub fn forget_question(d: &StoredDevice) -> Vec<(String, Tone)> {
    let mut parts = vec![
        plain("Forget "),
        (device_name(d).to_string(), Tone::Device),
        plain(" ("),
    ];
    parts.extend(device_address(d));
    parts.push(plain(")? It has to be paired again to be used."));
    parts
}

pub fn switch_question(to: Protocol) -> Vec<(String, Tone)> {
    vec![
        plain("Switch to "),
        (to.name().to_string(), Tone::Protocol(to)),
        plain("? The dongle reboots and history starts over."),
    ]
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

pub fn upload_percent(done: usize, total: usize) -> usize {
    done * 100 / total.max(1)
}

/// What a flash is doing at `step`, for the command line and the progress screen alike.
pub fn flash_step(step: &crate::flashing::Step) -> String {
    use crate::flashing::Step;
    match step {
        Step::InstallingBootloader { tag } => format!("installing bootloader {tag}"),
        Step::Uploading { done, total } => {
            format!("uploading {:3}%", upload_percent(*done, *total))
        }
        Step::UploadDone => "waiting for the board to start".into(),
        Step::BootloaderInstalled { tag } => {
            format!("bootloader {tag} installed; flashing the firmware")
        }
        Step::UploadingAgain => "the bootloader restarted while it erased; uploading again".into(),
        Step::Converting => "converting; keep the board plugged in".into(),
    }
}

pub fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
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

pub fn moved(from: u8, to: u8) -> String {
    if from == to {
        format!("the link is already on channel {to}")
    } else {
        format!("moved from channel {from} to channel {to}; the device follows on its next send")
    }
}

pub fn move_refused(s: &Status) -> String {
    let channels: Vec<String> = s.keyboard_channels().iter().map(u8::to_string).collect();
    format!(
        "the dongle does not move to that channel: give one of {}",
        channels.join(" ")
    )
}

/// The first release whose dongles report their version.
const FIRST_REPORTING: [u8; 3] = [0, 12, 0];

/// A dongle that reports no version runs firmware from before the first release that does.
pub fn firmware_version(identity: Option<&crate::protocol::Identity>) -> String {
    identity.map_or_else(
        || format!("before {}", version(FIRST_REPORTING)),
        |i| version(i.firmware_version),
    )
}

const FLASH_DROPS: &str = " Its keyboard and mouse drop until it is back.";

pub fn flash_question(serial: &str, runs: &Runs, image: &Flashing) -> Vec<(String, Tone)> {
    let serial = || (serial.to_string(), Tone::Serial);
    let file = || (image.file.to_string(), Tone::File);
    let ver = |v: [u8; 3]| (version(v), Tone::Version);
    let build = |id: [u8; diagwire::BUILD_ID_LEN]| plain(format!(" (build {})", hex(&id)));
    let new = image.release.as_ref().map(|r| r.version);
    let named = || new.map_or_else(file, ver);
    let mut q = match (runs, new) {
        (Runs::Loader { .. }, _) => {
            let product = new.map_or(String::new(), |_| format!("{} ", crate::PRODUCT));
            vec![
                plain(format!("Install {product}")),
                named(),
                plain(" on board "),
                serial(),
                plain("?"),
            ]
        }
        (
            Runs::SpareDongle {
                identity: Some(i), ..
            },
            _,
        ) if image.build_id == Some(i.build_id) => {
            vec![
                plain("Board "),
                serial(),
                plain(" already runs this build of "),
                ver(i.firmware_version),
                plain(". Flash it again?"),
            ]
        }
        (
            Runs::SpareDongle {
                identity: Some(i), ..
            },
            None,
        ) => vec![
            plain("Flash "),
            file(),
            plain(" onto board "),
            serial(),
            plain(", which runs "),
            ver(i.firmware_version),
            plain("?"),
        ],
        (
            Runs::SpareDongle {
                identity: Some(i), ..
            },
            Some(new),
        ) if new == i.firmware_version => {
            let mut q = vec![
                plain("Replace "),
                ver(i.firmware_version),
                build(i.build_id),
                plain(" with "),
            ];
            match image.build_id {
                Some(id) => q.extend([ver(new), build(id)]),
                None => q.extend([plain("another build of "), ver(new)]),
            }
            q.extend([plain(" on board "), serial(), plain("?")]);
            q
        }
        (
            Runs::SpareDongle {
                identity: Some(i), ..
            },
            Some(new),
        ) => {
            let verb = if new > i.firmware_version {
                "Update"
            } else {
                "Downgrade"
            };
            vec![
                plain(format!("{verb} board ")),
                serial(),
                plain(" from "),
                ver(i.firmware_version),
                plain(" to "),
                ver(new),
                plain("?"),
            ]
        }
        (Runs::SpareDongle { identity: None, .. }, Some(new)) if new >= FIRST_REPORTING => vec![
            plain("Update board "),
            serial(),
            plain(", whose version is unknown, to "),
            ver(new),
            plain("?"),
        ],
        (Runs::SpareDongle { identity: None, .. } | Runs::Unread, _) => vec![
            plain("Flash "),
            named(),
            plain(" onto board "),
            serial(),
            plain(", whose version is unknown?"),
        ],
    };
    if let Some(release) = &image.release {
        match runs {
            Runs::Loader { .. } if runs.which().several() => {
                q.push(plain(format!(" This image is for {}.", release.board)));
            }
            Runs::SpareDongle { board, .. } if *board != release.board => {
                q.push(plain(format!(
                    " It runs the {board} image and this one is for {}.",
                    release.board
                )));
            }
            _ => {}
        }
    }
    if let Some(tag) = image.bootloader {
        q.push(plain(format!(
            " Its bootloader is replaced with {tag} first."
        )));
    }
    if !matches!(runs, Runs::Loader { .. }) {
        q.push(plain(FLASH_DROPS));
    }
    q
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelRole {
    Current,
    Paired,
    Other,
}

impl ChannelRole {
    pub fn label(self) -> Option<&'static str> {
        match self {
            ChannelRole::Current => Some("current"),
            ChannelRole::Paired => Some("paired"),
            ChannelRole::Other => None,
        }
    }
}

pub fn channel_role(channel: u8, s: &Status) -> ChannelRole {
    if channel == s.channel {
        ChannelRole::Current
    } else if matches!(&s.link, Link::Nuphy(n) if n.own.is_some_and(|o| o.contains(&channel))) {
        ChannelRole::Paired
    } else {
        ChannelRole::Other
    }
}

// Radio channel n is 2400 + n MHz; Wi-Fi channel k spans 2407 + 5k ± 10 MHz.
const WIFI_SPANS: [(u8, u8, u8); 3] = [(1, 2, 22), (6, 27, 47), (11, 52, 72)];
// BLE advertises on 2402, 2426 and 2480 MHz.
const BLE_ADVERTISING: [u8; 3] = [2, 26, 80];

fn wifi_channel(channel: u8) -> Option<u8> {
    WIFI_SPANS
        .iter()
        .find(|(_, from, to)| (*from..=*to).contains(&channel))
        .map(|(number, _, _)| *number)
}

fn is_ble_advertising(channel: u8) -> bool {
    BLE_ADVERTISING.contains(&channel)
}

/// The status's channel leaves home during a pairing sweep.
pub fn watch_role(channel: u8, w: &Watch, s: &Status) -> ChannelRole {
    match channel_role(channel, s) {
        _ if Some(channel) == w.home => ChannelRole::Current,
        ChannelRole::Current => ChannelRole::Other,
        role => role,
    }
}

pub fn channel_description(channel: u8, s: &Status) -> String {
    described(channel, channel_role(channel, s))
}

pub fn described(channel: u8, role: ChannelRole) -> String {
    let wifi = wifi_channel(channel).map(|k| format!("wifi {k}"));
    let ble = is_ble_advertising(channel).then(|| "ble adv".to_string());
    let role = role.label().map(str::to_string);
    wifi.into_iter()
        .chain(ble)
        .chain(role)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn noise_ruler(first: u8, count: u8) -> String {
    let mut cells = vec![' '; usize::from(count)];
    let mut put = |channel: u8, glyph: char| {
        if let Some(cell) = channel
            .checked_sub(first)
            .and_then(|i| cells.get_mut(usize::from(i)))
        {
            *cell = glyph;
        }
    };
    for (number, from, to) in WIFI_SPANS {
        for channel in from..=to {
            put(channel, '─');
        }
        put(from, '├');
        put(to, '┤');
        let label = number.to_string();
        let start = from + (to - from + 1 - label.len() as u8) / 2;
        for (i, digit) in label.chars().enumerate() {
            put(start + i as u8, digit);
        }
    }
    for channel in BLE_ADVERTISING {
        put(channel, '▲');
    }
    cells.into_iter().collect()
}

/// dBm above the -100 dBm floor, clamped at 0.
pub fn noise_level(loudest: i8) -> u8 {
    u8::try_from(i16::from(loudest) + 100).unwrap_or(0)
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

pub const DEVICE_PAIRING: &str = "a device is pairing";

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

fn tenths_ms(t: u64) -> String {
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

/// A minute's longest report delay, given in 0.1 ms.
pub fn minute_latency(tenths: Option<u16>) -> String {
    match tenths {
        None => "-".into(),
        Some(u16::MAX) => "over 6.5 s".into(),
        Some(t) => tenths_ms(t.into()),
    }
}

/// A 0.1 ms delay formatted to at most 7 characters.
pub fn minute_latency_scale(tenths: u16) -> String {
    match tenths {
        u16::MAX => ">6.5 s".into(),
        ..1_000 => tenths_ms(tenths.into()),
        1_000..9_995 => format!("{} ms", (u32::from(tenths) + 5) / 10),
        _ => {
            let t = ((u32::from(tenths) + 500) / 1_000).min(65);
            format!("{}.{} s", t / 10, t % 10)
        }
    }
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

fn crash_reason(code: u8) -> &'static str {
    match CrashReason::from_code(code) {
        Some(CrashReason::MemoryFault) => "memory fault",
        Some(CrashReason::BusFault) => "bus fault",
        Some(CrashReason::UsageFault) => "usage fault",
        Some(CrashReason::StackOverflow) => "stack overflow",
        Some(CrashReason::UnhandledInterrupt) => "unhandled interrupt",
        Some(CrashReason::Oops) => "kernel oops",
        Some(CrashReason::Panic) => "kernel panic",
        Some(CrashReason::Other) | None => "unknown error",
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

pub fn uptime(ms: u64) -> String {
    let s = ms / 1000;
    let (days, h, m, s) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    if days > 0 {
        format!("{days}d {h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

/// Converts a dongle uptime into the local clock time it happened at.
pub fn wall_clock(now: DateTime<Local>, uptime_now_ms: u64, at_ms: u64) -> DateTime<Local> {
    now - Duration::milliseconds(uptime_now_ms.saturating_sub(at_ms) as i64)
}

/// Firmware in a protocol this tool cannot read still counts as flashed.
pub fn flashed(reached: crate::flashing::Reached) -> String {
    match reached {
        Ok((s, running)) => format!(
            "flashed; {} {} running, up {}",
            crate::PRODUCT,
            version(running.identity.firmware_version),
            uptime(s.uptime_ms)
        ),
        Err(m) => format!("flashed; {m}"),
    }
}

pub fn bucket_label(bucket: u8) -> String {
    bucket_floor(bucket).map_or(format!("<{BUSY_DBM}"), |dbm| dbm.to_string())
}

pub fn watch_summary(w: &Watch) -> String {
    let counted = match (w.home, w.threshold) {
        (None, _) => return "no device link, so the dongle makes no moves".into(),
        (Some(_), None) => "no recent packet, so no noise counts".into(),
        (Some(_), Some(t)) => format!("noise at {} dBm or louder counts", bucket_label(t)),
    };
    if w.paused {
        format!("moves paused; {counted}")
    } else if w.hold_left_ms == 0 {
        counted
    } else {
        format!(
            "{counted}; next move in {} at the earliest",
            duration(w.hold_left_ms)
        )
    }
}

pub fn counted_share(hundredths: Option<u16>) -> String {
    hundredths.map_or("-".into(), share)
}

pub fn share(hundredths: u16) -> String {
    format!("{}.{:02}%", hundredths / 100, hundredths % 100)
}

pub fn noise(n: Option<Noise>) -> String {
    n.map_or("noise -".into(), |n| {
        format!(
            "noise {} dBm, {} at {BUSY_DBM}, {} at {STRONG_DBM}",
            n.peak,
            share(n.busy),
            share(n.strong)
        )
    })
}

fn since_input(time_ms: u64, seconds: u16, input: &str) -> String {
    match seconds {
        // The firmware reports u16::MAX both for no input since boot and for a last input that
        // many seconds or more ago.
        u16::MAX if time_ms < u64::from(u16::MAX) * 1000 => format!("no {input} since boot"),
        u16::MAX => format!("no {input} for over 18 h"),
        s => format!("{} after the last {input}", duration(u32::from(s) * 1000)),
    }
}

fn input_word(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Keyboard => "key",
        DeviceKind::Mouse => "input",
    }
}

fn saving(err: i32) -> String {
    match err {
        0 => String::new(),
        err => format!(", saving failed: {err}"),
    }
}

fn event_address(addr: &[u8; EVENT_ADDR_LEN]) -> String {
    address(addr.iter().rev().copied())
}

fn stored_name(addr: &[u8; EVENT_ADDR_LEN], stored: &[StoredDevice]) -> Option<String> {
    stored
        .iter()
        .find(|d| d.addr.event_addr() == *addr)
        .and_then(|d| d.name.clone())
}

/// A NuPhy event's address lacks the first byte of the keyboard's ID.
pub fn events_name_devices(protocol: Protocol) -> bool {
    protocol != Protocol::Nuphy
}

/// An event names a device only by its address. One Unifying device can hold several places
/// under one name and serial, which differ in the last byte of the address.
fn event_device(
    addr: &[u8; EVENT_ADDR_LEN],
    stored: &[StoredDevice],
    protocol: Protocol,
) -> String {
    let name = stored_name(addr, stored);
    if protocol != Protocol::Unifying {
        return name.unwrap_or_else(|| event_address(addr));
    }
    let [_, serial @ .., last] = addr;
    let device = name.unwrap_or_else(|| format!("serial {}", hex(serial)));
    format!("{device}, address {last:02x}")
}

/// A Unifying event carries no address, only its slot, which is fixed to the device's place.
fn events_named_by_slot(protocol: Protocol) -> bool {
    protocol == Protocol::Unifying
}

fn forgotten_why(cause: u8, kind: Option<DeviceKind>) -> String {
    match (Forgotten::from_code(cause), kind) {
        (Some(Forgotten::OnRequest), _) => String::new(),
        (Some(Forgotten::PairedAgain), _) => ": it paired again".into(),
        (Some(Forgotten::UnusableMap), Some(DeviceKind::Mouse)) => {
            ": its report map has no pointer".into()
        }
        (Some(Forgotten::UnusableMap), Some(DeviceKind::Keyboard)) => {
            ": its report map has no keys".into()
        }
        (Some(Forgotten::UnusableMap), None) => ": its report map is unusable".into(),
        (None, _) => format!(", cause {cause}"),
    }
}

/// An event before its place's last pairing may be about the device that pairing replaced.
fn before_last_pairing(events: &[(u32, Event)], at: usize) -> bool {
    let e = &events[at].1;
    // The dongle logs a new device's link up just before its pairing.
    let own = matches!(e.detail, Ok(Detail::LinkUp { .. }));
    events
        .iter()
        .skip(at + 1 + usize::from(own))
        .any(|(_, p)| p.slot == e.slot && matches!(p.detail, Ok(Detail::UnifyingPaired { .. })))
}

/// The event at `at` of `events`, which run up to the newest, oldest first; `stored` is as of then.
pub fn describe_listed_event(
    events: &[(u32, Event)],
    at: usize,
    s: &Status,
    stored: &[StoredDevice],
) -> String {
    let e = events[at].1;
    let slot = e.slot.filter(|_| !before_last_pairing(events, at));
    describe_event(&Event { slot, ..e }, s, stored)
}

fn describe_event(e: &Event, s: &Status, stored: &[StoredDevice]) -> String {
    let protocol = s.protocol();
    let kind = e.kind.map_or("device", DeviceKind::name);
    let device = |addr: &[u8; EVENT_ADDR_LEN]| event_device(addr, stored, protocol);
    let in_slot = stored
        .iter()
        .find(|d| events_named_by_slot(protocol) && d.slot.is_some() && d.slot == e.slot);
    let named = in_slot.and_then(|d| d.name.as_deref());
    let input = e.kind.map_or("input", input_word);
    let subject = named.map_or(kind.into(), |name| format!("{kind} {name}"));
    let link = named.map_or("link".into(), |name| format!("link to {kind} {name}"));
    match e.detail {
        Ok(Detail::Boot { reset_cause }) => {
            format!("booted, {}", reset_by(reset_cause))
        }
        Ok(Detail::Crash { reason, pc }) => {
            format!(
                "crashed before this boot: {} at {pc:#010x}",
                crash_reason(reason)
            )
        }
        Ok(Detail::Paired {
            own: [a, b, c],
            store_err,
        }) => format!("paired on channels {a} {b} {c}{}", saving(store_err)),
        Ok(Detail::LinkLost {
            rssi,
            since_input_s,
            gap_ms,
        }) => format!(
            "{} after {}, last signal {rssi} dBm, {}, {}",
            match protocol {
                Protocol::Nuphy => "link lost".into(),
                Protocol::Unifying => format!("{subject} silent"),
                Protocol::Bluetooth => "keyboard disconnected".into(),
            },
            duration(gap_ms),
            since_input(e.time_ms, since_input_s, input),
            noise(e.noise)
        ),
        Ok(Detail::Survey { picked: [a, b, c] }) => format!("pairing survey picked {a} {b} {c}"),
        Ok(Detail::Noise) => "noise map".into(),
        Ok(Detail::UsbSuspend) => "usb suspended".into(),
        Ok(Detail::UsbResume) => "usb resumed".into(),
        Ok(Detail::Clear) => "history cleared".into(),
        Ok(Detail::LinkUp {
            channel,
            rssi,
            up,
            down_ms,
        }) => match Up::from_code(up) {
            Some(Up::Woke) => format!(
                "{subject} woke after {} on channel {channel}, signal {rssi} dBm",
                duration(down_ms)
            ),
            Some(Up::Again) => format!(
                "{link} restored after {} on channel {channel}, signal {rssi} dBm",
                duration(down_ms)
            ),
            _ => match named {
                Some(_) => {
                    format!("{subject} connected on channel {channel}, signal {rssi} dBm")
                }
                None => format!("link up on channel {channel}, signal {rssi} dBm"),
            },
        },
        Ok(Detail::LinkMoved {
            from,
            to,
            reason,
            home_share,
            to_share,
        }) => match Moved::from_code(reason) {
            Some(Moved::ForNoise) => format!(
                "moved from channel {from} to channel {to} for less noise: {} on {from}, {} on {to}",
                share(home_share),
                share(to_share)
            ),
            Some(Moved::OnRequest) => {
                format!("moved from channel {from} to channel {to} on request")
            }
            _ => format!("moved from channel {from} to channel {to}"),
        },
        Ok(Detail::LinkGap {
            channel,
            rssi_before,
            rssi_after,
            gap_ms,
        }) => format!(
            "gap of {} on channel {channel}, signal {rssi_before} dBm before, {rssi_after} dBm after, {}",
            duration(gap_ms),
            noise(e.noise)
        ),
        Ok(Detail::UnifyingPaired {
            wpid,
            kind: device_type,
            store_err,
        }) => {
            let name = in_slot
                .filter(
                    |d| matches!(d.addr.parts(), AddrParts::Unifying { wpid: w, .. } if w == wpid),
                )
                .and_then(|d| d.name.as_deref());
            let kind = unifying_kind(device_type).unwrap_or("device");
            let device = name.map_or(kind.to_string(), |name| format!("{kind} {name}"));
            format!("paired {device}, WPID {}{}", hex(&wpid), saving(store_err))
        }
        Ok(Detail::PairingOpened) => "pairing opened".into(),
        Ok(Detail::PairingClosed) => "pairing closed without a pairing".into(),
        Ok(Detail::PairingTimeout { step }) => match protocol {
            Protocol::Nuphy => {
                "pairing attempt timed out waiting for the keyboard's confirm".into()
            }
            Protocol::Unifying => format!("pairing attempt timed out at request {}", step + 1),
            Protocol::Bluetooth => "pairing attempt timed out".into(),
        },
        Ok(Detail::Reconnect { release_all: true }) => format!(
            "{subject} reconnected, held {} released",
            match e.kind {
                Some(DeviceKind::Keyboard) => "keys",
                _ => "input",
            }
        ),
        Ok(Detail::Reconnect { release_all: false }) => format!("{subject} reconnected"),
        Ok(Detail::Attack) => match named {
            Some(_) => {
                format!("{subject} in attack mode for 5 s after a forged keystroke")
            }
            None => "forged keystroke, attack mode for 5 s".into(),
        },
        Ok(Detail::KeyboardForgotten { addr, cause }) if events_name_devices(protocol) => {
            format!(
                "{kind} forgotten, {}{}",
                device(&addr),
                forgotten_why(cause, e.kind)
            )
        }
        Ok(Detail::KeyboardForgotten { .. }) => format!("{kind} forgotten"),
        Ok(Detail::BtConnected { addr }) => format!("{kind} {} connected", device(&addr)),
        Ok(Detail::BtDisconnected {
            reason,
            since_input_s,
        }) => format!(
            "{kind} disconnected: {}, {}",
            match reason {
                0x08 => "it went silent".into(),
                0x13 => "it closed the link".into(),
                0x16 => "the dongle closed the link".into(),
                reason => format!("reason {reason:#04x}"),
            },
            since_input(e.time_ms, since_input_s, input)
        ),
        Ok(Detail::BtPaired { addr, passkey }) => format!(
            "paired {kind} {} {} a passkey",
            device(&addr),
            if passkey { "with" } else { "without" }
        ),
        Ok(Detail::BtRefused { .. }) => format!("pairing refused by the {kind}"),
        Ok(Detail::BtPasskeyAwaited { addr }) => {
            waits_for_passkey(&format!("{kind} {}", device(&addr)))
        }
        Ok(Detail::BtBondLost { addr }) => format!(
            "{kind} {} lost its pairing; forget it and pair again",
            device(&addr)
        ),
        Ok(Detail::BtNotForgotten { addr }) => format!(
            "could not forget {kind} {}: deleting its pairing failed",
            device(&addr)
        ),
        Ok(Detail::BtForgotten { addr, cause }) => {
            format!(
                "forgot {kind} {}{}",
                device(&addr),
                forgotten_why(cause, e.kind)
            )
        }
        Ok(Detail::KeysDiverted {
            outcome,
            diverted,
            refused,
            control,
        }) => match (Divert::from_code(outcome), control) {
            (Some(Divert::NoFeature), _) => format!("{subject} has no keys to divert over HID++"),
            (Some(Divert::Unanswered), 0) => {
                format!("{subject} did not answer the HID++ feature lookup")
            }
            (Some(Divert::Unanswered), cid) => {
                format!("{subject} did not answer the HID++ divert of control {cid:#06x}")
            }
            _ => format!(
                "{}{diverted} of {} keys diverted over HID++",
                named.map_or(String::new(), |_| format!("{subject} has ")),
                u16::from(diverted) + u16::from(refused),
            ),
        },
        Ok(Detail::WheelSet { outcome, steps }) => {
            let wheel = named.map_or("mouse wheel".into(), |_| format!("{subject} has its wheel"));
            match Wheel::from_code(outcome) {
                Some(Wheel::Hires) => {
                    format!("{wheel} in high resolution, {steps} steps per notch")
                }
                Some(Wheel::Notches) => format!("{wheel} in notches"),
                Some(Wheel::NoFeature) => {
                    format!("{wheel} left in notches: no high-resolution feature")
                }
                Some(Wheel::Unanswered) => {
                    format!("{wheel} left in notches: HID++ request unanswered")
                }
                Some(Wheel::Refused) => format!("{wheel} left in notches: HID++ request refused"),
                Some(Wheel::ByOther) if steps > 0 => format!(
                    "{wheel} in high resolution, {steps} steps per notch, set by another program"
                ),
                Some(Wheel::ByOther) => format!("{wheel} in notches, set by another program"),
                None => format!("mouse wheel setting ended with outcome {outcome}"),
            }
        }
        Err(t) => format!("unknown event {t}"),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use super::*;
    use crate::uf2::Release;

    #[test]
    fn flash_step_words_the_conversion_wait() {
        assert_eq!(
            flash_step(&crate::flashing::Step::Converting),
            "converting; keep the board plugged in"
        );
    }

    #[test]
    fn a_minutes_delay_at_the_most_its_field_holds_reads_as_over_it() {
        assert_eq!(minute_latency(Some(25)), "2.5 ms");
        assert_eq!(minute_latency(Some(u16::MAX - 1)), "6553.4 ms");
        assert_eq!(minute_latency(Some(u16::MAX)), "over 6.5 s");
        assert_eq!(minute_latency(None), "-");
    }

    #[test]
    fn the_compact_latency_scale_stays_within_seven_characters() {
        assert_eq!(minute_latency_scale(1), "0.1 ms");
        assert_eq!(minute_latency_scale(999), "99.9 ms");
        assert_eq!(minute_latency_scale(1_000), "100 ms");
        assert_eq!(minute_latency_scale(4_087), "409 ms");
        assert_eq!(minute_latency_scale(9_994), "999 ms");
        assert_eq!(minute_latency_scale(9_995), "1.0 s");
        assert_eq!(minute_latency_scale(12_500), "1.3 s");
        assert_eq!(minute_latency_scale(u16::MAX - 1), "6.5 s");
        assert_eq!(minute_latency_scale(u16::MAX), ">6.5 s");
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
    use crate::protocol::{
        Commit, DeviceAddr, DeviceKind, read_status,
        tests::{fixture, running, status_in_protocol, status_of, unpaired},
    };
    use chrono::TimeZone;
    use diagwire::EventType;

    fn nuphy() -> Status {
        status_of(Protocol::Nuphy)
    }

    fn unpaired_unifying() -> Status {
        unpaired(Protocol::Unifying)
    }

    const DROP: &str = " Its keyboard and mouse drop until it is back.";

    fn release(version: [u8; 3]) -> Option<Release> {
        Some(Release {
            version,
            board: crate::protocol::PRO_MICRO.clone(),
        })
    }

    fn flashing(release: Option<Release>, build_id: Option<[u8; 8]>) -> Flashing<'static> {
        Flashing {
            file: "zephyr.uf2",
            bootloader: None,
            release,
            build_id,
        }
    }

    fn spare_dongle() -> Runs {
        let r = running();
        Runs::SpareDongle {
            board: r.board,
            identity: Some(r.identity),
        }
    }

    fn older_dongle() -> Runs {
        Runs::SpareDongle {
            board: crate::protocol::PRO_MICRO.clone(),
            identity: None,
        }
    }

    fn bootloader() -> Runs {
        Runs::Loader {
            shown: crate::board::Shown::Stock,
            factory: false,
        }
    }

    fn asked(runs: &Runs, image: &Flashing) -> String {
        joined(&flash_question("S", runs, image))
    }

    #[test]
    fn the_question_names_a_bootloader_installed_first() {
        let mut image = flashing(release([0, 13, 0]), Some(OTHER_BUILD));
        image.bootloader = Some("0.11.0-spare.1");
        assert!(
            asked(&spare_dongle(), &image)
                .contains(" Its bootloader is replaced with 0.11.0-spare.1 first."),
            "{}",
            asked(&spare_dongle(), &image)
        );
        assert!(asked(&bootloader(), &image).contains("0.11.0-spare.1"));
    }

    const OTHER_BUILD: [u8; 8] = [0xe9, 0x99, 0x56, 0x55, 0xd6, 0x64, 0xbe, 0x9c];

    #[test]
    fn flashing_a_newer_or_older_release_asks_to_update_or_downgrade() {
        let dongle = spare_dongle();
        assert_eq!(
            asked(&dongle, &flashing(release([0, 13, 0]), Some(OTHER_BUILD))),
            format!("Update board S from 0.12.0 to 0.13.0?{DROP}")
        );
        assert_eq!(
            asked(&dongle, &flashing(release([0, 11, 0]), Some(OTHER_BUILD))),
            format!("Downgrade board S from 0.12.0 to 0.11.0?{DROP}")
        );
    }

    #[test]
    fn flashing_the_same_version_names_both_builds() {
        let dongle = spare_dongle();
        assert_eq!(
            asked(&dongle, &flashing(release([0, 12, 0]), Some(OTHER_BUILD))),
            format!(
                "Replace 0.12.0 (build 3b0bdcb98d22e021) with 0.12.0 (build e9995655d664be9c) \
                 on board S?{DROP}"
            )
        );
        assert_eq!(
            asked(&dongle, &flashing(release([0, 12, 0]), None)),
            format!(
                "Replace 0.12.0 (build 3b0bdcb98d22e021) with another build of 0.12.0 on board S?{DROP}"
            )
        );
    }

    #[test]
    fn flashing_the_build_a_board_runs_asks_to_flash_it_again() {
        assert_eq!(
            asked(
                &spare_dongle(),
                &flashing(release([0, 12, 0]), Some(running().identity.build_id))
            ),
            format!("Board S already runs this build of 0.12.0. Flash it again?{DROP}")
        );
    }

    #[test]
    fn an_image_of_unknown_version_with_the_running_build_asks_to_flash_it_again() {
        assert_eq!(
            asked(
                &spare_dongle(),
                &flashing(None, Some(running().identity.build_id))
            ),
            format!("Board S already runs this build of 0.12.0. Flash it again?{DROP}")
        );
    }

    #[test]
    fn a_dongle_from_before_0_12_0_is_updated_to_0_12_0_or_later_from_an_unknown_version() {
        assert_eq!(
            asked(
                &older_dongle(),
                &flashing(release([0, 12, 0]), Some(OTHER_BUILD))
            ),
            format!("Update board S, whose version is unknown, to 0.12.0?{DROP}")
        );
    }

    #[test]
    fn flashing_a_dongle_of_unknown_version_says_neither_update_nor_downgrade_where_either_could_be()
     {
        assert_eq!(
            asked(&older_dongle(), &flashing(release([0, 11, 0]), None)),
            format!("Flash 0.11.0 onto board S, whose version is unknown?{DROP}")
        );
        assert_eq!(
            asked(
                &Runs::Unread,
                &flashing(release([0, 13, 0]), Some(OTHER_BUILD))
            ),
            format!("Flash 0.13.0 onto board S, whose version is unknown?{DROP}")
        );
    }

    #[test]
    fn a_board_not_running_spare_dongle_is_asked_to_install_it() {
        assert_eq!(
            asked(
                &bootloader(),
                &flashing(release([0, 13, 0]), Some(OTHER_BUILD))
            ),
            "Install SpareDongle 0.13.0 on board S? This image is for promicro_nrf52840."
        );
        let factory = Runs::Loader {
            shown: crate::board::Shown::Stock,
            factory: true,
        };
        assert_eq!(
            asked(&factory, &flashing(release([0, 13, 0]), None)),
            "Install SpareDongle 0.13.0 on board S? This image is for promicro_nrf52840."
        );
    }

    #[test]
    fn a_board_in_a_bootloader_of_one_board_is_not_told_the_images_board() {
        let nordic = Runs::Loader {
            shown: crate::board::Shown::Nordic,
            factory: false,
        };
        let holyiot = Some(Release {
            version: [0, 13, 0],
            board: crate::protocol::HOLYIOT.clone(),
        });
        assert_eq!(
            asked(&nordic, &flashing(holyiot, None)),
            "Install SpareDongle 0.13.0 on board S?"
        );
    }

    #[test]
    fn an_image_of_unknown_version_is_named_by_its_file() {
        let image = flashing(None, Some(OTHER_BUILD));
        assert_eq!(
            asked(&spare_dongle(), &image),
            format!("Flash zephyr.uf2 onto board S, which runs 0.12.0?{DROP}")
        );
        assert_eq!(
            asked(&older_dongle(), &image),
            format!("Flash zephyr.uf2 onto board S, whose version is unknown?{DROP}")
        );
        assert_eq!(
            asked(&bootloader(), &image),
            "Install zephyr.uf2 on board S?"
        );
    }

    #[test]
    fn flashing_another_boards_image_says_which_board_each_is_for() {
        let supermini = Some(Release {
            version: [0, 13, 0],
            board: crate::protocol::SUPERMINI.clone(),
        });
        assert_eq!(
            asked(&spare_dongle(), &flashing(supermini, Some(OTHER_BUILD))),
            format!(
                "Update board S from 0.12.0 to 0.13.0? It runs the promicro_nrf52840 image and \
                 this one is for supermini_nrf52840.{DROP}"
            )
        );
    }

    #[test]
    fn the_flash_question_marks_the_board_the_versions_and_the_file() {
        let update = flash_question(
            "S",
            &spare_dongle(),
            &flashing(release([0, 13, 0]), Some(OTHER_BUILD)),
        );
        assert_eq!(toned(update.clone(), Tone::Version), ["0.12.0", "0.13.0"]);
        assert_eq!(toned(update, Tone::Serial), ["S"]);
        let named = flash_question("S", &bootloader(), &flashing(None, None));
        assert_eq!(toned(named, Tone::File), ["zephyr.uf2"]);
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
    fn a_flash_ends_on_the_running_version() {
        let status = read_status(&fixture("status.hex")).unwrap().unwrap();
        let line = flashed(Ok((status, running())));
        assert!(line.starts_with("flashed; SpareDongle 0.12.0 running, up "));
    }

    #[test]
    fn a_flash_of_firmware_in_a_newer_protocol_says_to_update_the_tool() {
        assert_eq!(
            flashed(Err(read_status(&status_in_protocol(diagwire::VERSION + 1))
                .unwrap()
                .unwrap_err())),
            "flashed; the dongle's firmware is too new for this tool; update spare-dongle to use it"
        );
    }

    #[test]
    fn names_the_forced_channels_or_the_survey() {
        assert_eq!(
            pairing_offer(Some([62, 52, 44])),
            "offers channels 62 52 44, set by hand"
        );
        assert_eq!(pairing_offer(None), "picks channels by survey");
    }

    #[test]
    fn reads_an_event_address_as_the_firmware_packs_it() {
        let f = fixture("event-address.hex");
        let (addr, packed) = f.split_at(7);
        let value = u32::from_le_bytes(packed[2..6].try_into().unwrap());
        let e = event(EventType::BtConnected, packed[0], packed[1], 0, value);
        let Ok(Detail::BtConnected { addr: got }) = e.detail else {
            panic!("{:?}", e.detail);
        };
        assert_eq!(
            event_address(&got),
            address(addr[1..].iter().rev().copied())
        );
    }

    #[test]
    fn tells_a_crash_with_its_reason_and_address() {
        let s = status_of(Protocol::Bluetooth);
        let crash =
            |reason| describe_event(&event(EventType::Crash, reason, 0, 0, 0x0003_a1c4), &s, &[]);
        assert_eq!(
            crash(CrashReason::MemoryFault as u8),
            "crashed before this boot: memory fault at 0x0003a1c4"
        );
        assert_eq!(
            crash(200),
            "crashed before this boot: unknown error at 0x0003a1c4"
        );
    }

    #[test]
    fn describes_bluetooth_keyboards_by_address() {
        let bt = status_of(Protocol::Bluetooth);
        let at = |kind, c| event(kind, 0xeb, 0xbb, c, 0x49a6_9ad9);
        assert_eq!(
            describe_event(&at(EventType::BtConnected, 0), &bt, &[]),
            "keyboard EB:BB:49:A6:9A:D9 connected"
        );
        assert_eq!(
            describe_event(&at(EventType::BtPaired, 1), &bt, &[]),
            "paired keyboard EB:BB:49:A6:9A:D9 with a passkey"
        );
        assert_eq!(
            describe_event(&at(EventType::BtPaired, 0), &bt, &[]),
            "paired keyboard EB:BB:49:A6:9A:D9 without a passkey"
        );
        assert_eq!(
            describe_event(&at(EventType::BtBondLost, 0), &bt, &[]),
            "keyboard EB:BB:49:A6:9A:D9 lost its pairing; forget it and pair again"
        );
        assert_eq!(
            describe_event(&at(EventType::BtForgotten, 0), &bt, &[]),
            "forgot keyboard EB:BB:49:A6:9A:D9"
        );
        assert_eq!(
            describe_event(&at(EventType::BtForgotten, 1), &bt, &[]),
            "forgot keyboard EB:BB:49:A6:9A:D9: its report map has no keys"
        );
        assert_eq!(
            describe_event(&at(EventType::BtNotForgotten, 0), &bt, &[]),
            "could not forget keyboard EB:BB:49:A6:9A:D9: deleting its pairing failed"
        );
        assert_eq!(
            describe_event(&at(EventType::BtForgotten, 2), &bt, &[]),
            "forgot keyboard EB:BB:49:A6:9A:D9: it paired again"
        );
        assert_eq!(
            describe_event(&at(EventType::BtForgotten, 7), &bt, &[]),
            "forgot keyboard EB:BB:49:A6:9A:D9, cause 7"
        );
    }

    #[test]
    fn names_a_stored_bluetooth_keyboard() {
        let bt = status_of(Protocol::Bluetooth);
        let stored =
            crate::protocol::read_devices(&fixture("devices.hex"), Protocol::Bluetooth).unwrap();
        let at = |kind| event(kind, 0xeb, 0xbb, 1, 0x49a6_9ad9);
        assert_eq!(
            describe_event(&at(EventType::BtConnected), &bt, &stored),
            "keyboard MX Keys connected"
        );
        assert_eq!(
            describe_event(&at(EventType::BtPaired), &bt, &stored),
            "paired keyboard MX Keys with a passkey"
        );
        assert_eq!(
            describe_event(&at(EventType::BtBondLost), &bt, &stored),
            "keyboard MX Keys lost its pairing; forget it and pair again"
        );
    }

    #[test]
    fn the_time_since_the_last_input_reads_as_a_duration() {
        let bt = status_of(Protocol::Bluetooth);
        let gone =
            |b, c| describe_event(&event(EventType::BtDisconnected, 0x08, b, c, 0), &bt, &[]);
        assert_eq!(
            gone(42, 0),
            "keyboard disconnected: it went silent, 42 s after the last key"
        );
        assert_eq!(
            gone(192, 0),
            "keyboard disconnected: it went silent, 3 min 12 s after the last key"
        );
        assert_eq!(
            gone(0x08, 0x47),
            "keyboard disconnected: it went silent, 5 h 3 min after the last key"
        );
    }

    #[test]
    fn describes_a_bluetooth_disconnect_by_its_reason() {
        let bt = status_of(Protocol::Bluetooth);
        let gone =
            |reason| describe_event(&event(EventType::BtDisconnected, reason, 3, 0, 0), &bt, &[]);
        assert_eq!(
            gone(0x08),
            "keyboard disconnected: it went silent, 3 s after the last key"
        );
        assert_eq!(
            gone(0x13),
            "keyboard disconnected: it closed the link, 3 s after the last key"
        );
        assert_eq!(
            gone(0x16),
            "keyboard disconnected: the dongle closed the link, 3 s after the last key"
        );
        assert_eq!(
            gone(0x3d),
            "keyboard disconnected: reason 0x3d, 3 s after the last key"
        );
    }

    #[test]
    fn describes_a_bluetooth_pairing_the_device_refused() {
        let bt = status_of(Protocol::Bluetooth);
        assert_eq!(
            describe_event(&event(EventType::BtRefused, 0, 0, 0, 0), &bt, &[]),
            "pairing refused by the keyboard"
        );
    }

    #[test]
    fn describes_a_keyboard_waiting_for_the_passkey_by_its_name_or_address() {
        let bt = status_of(Protocol::Bluetooth);
        let stored =
            crate::protocol::read_devices(&fixture("devices.hex"), Protocol::Bluetooth).unwrap();
        let waiting = event(EventType::BtPasskeyAwaited, 0xeb, 0xbb, 1, 0x49a6_9ad9);
        assert_eq!(
            describe_event(&waiting, &bt, &stored),
            "keyboard MX Keys waits for the passkey"
        );
        assert_eq!(
            describe_event(&waiting, &bt, &[]),
            "keyboard EB:BB:49:A6:9A:D9 waits for the passkey"
        );
    }

    #[test]
    fn describes_the_link_coming_back() {
        let back = event(EventType::LinkUp, 33, 0xc1, 1, 4200);
        assert_eq!(
            describe_event(&back, &nuphy(), &[]),
            "link restored after 4 s on channel 33, signal -63 dBm"
        );
        let first = event(EventType::LinkUp, 33, 0xc1, 0, 900);
        assert_eq!(
            describe_event(&first, &nuphy(), &[]),
            "link up on channel 33, signal -63 dBm"
        );
    }

    #[test]
    fn describes_the_move_back_to_the_own_channel() {
        let moved = event(EventType::LinkMoved, 2, 70, 0, 0);
        assert_eq!(
            describe_event(&moved, &nuphy(), &[]),
            "moved from channel 2 to channel 70"
        );
    }

    #[test]
    fn a_move_prints_why_it_moved() {
        let requested = event(EventType::LinkMoved, 41, 5, 2, 0);
        assert_eq!(
            describe_event(&requested, &unpaired_unifying(), &[]),
            "moved from channel 41 to channel 5 on request"
        );
        let moved = event(EventType::LinkMoved, 5, 41, 1, 4600 << 16 | 210);
        assert_eq!(
            describe_event(&moved, &unpaired_unifying(), &[]),
            "moved from channel 5 to channel 41 for less noise: 46.00% on 5, 2.10% on 41"
        );
    }

    #[test]
    fn noise_prints_its_peak_and_shares() {
        let n = Some(Noise {
            peak: -27,
            busy: 102,
            strong: 5,
        });
        assert_eq!(noise(n), "noise -27 dBm, 1.02% at -85, 0.05% at -60");
        assert_eq!(noise(None), "noise -");
    }

    #[test]
    fn describes_a_gap_with_the_signal_on_both_sides() {
        let gap = event(EventType::LinkGap, 38, 0xae, 0xb1, 340);
        assert_eq!(
            describe_event(&gap, &nuphy(), &[]),
            "gap of 340 ms on channel 38, signal -82 dBm before, -79 dBm after, noise -"
        );
        let noisy = Event {
            noise: Some(Noise {
                peak: -50,
                busy: 2500,
                strong: 300,
            }),
            ..gap
        };
        assert_eq!(
            describe_event(&noisy, &nuphy(), &[]),
            "gap of 340 ms on channel 38, signal -82 dBm before, -79 dBm after, \
             noise -50 dBm, 25.00% at -85, 3.00% at -60"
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
    fn heard_devices_are_numbered_with_their_kinds_and_signal() {
        let heard = crate::protocol::read_heard(&fixture("heard.hex")).unwrap();
        let lines: Vec<String> = heard_lines(&heard).iter().map(|l| joined(l)).collect();
        assert_eq!(
            lines,
            [
                "1  mouse     MX Master 3S · Bolt  -60 dBm",
                "2  keyboard  MX Keys              -80 dBm",
            ]
        );
    }

    fn connected_slot(kind: DeviceKind, used_last: bool) -> Slot {
        Slot {
            kind,
            stored: true,
            connected: true,
            used_last,
        }
    }

    fn both_used_last() -> [Slot; 2] {
        [
            connected_slot(DeviceKind::Keyboard, true),
            connected_slot(DeviceKind::Mouse, true),
        ]
    }

    #[test]
    fn stored_devices_are_numbered_with_their_kinds_and_which_was_used_last() {
        let list =
            crate::protocol::read_devices(&fixture("devices.hex"), Protocol::Bluetooth).unwrap();
        assert_eq!(
            texts(device_lines(&list, &both_used_last())),
            [
                "1  keyboard  MX Keys              EB:BB:49:A6:9A:D9  used last, legacy, passkey",
                "2  mouse     MX Master 3S · Bolt  C8:F2:E0:11:3C:5A  used last, secure, passkey",
            ]
        );
        assert_eq!(
            device_lines(&list, &both_used_last())[1].pairing,
            Some(Pairing {
                secure: true,
                passkey: true,
                bolt: true,
            })
        );
        let stored = StoredDevice {
            slot: None,
            ..list[1].clone()
        };
        assert_eq!(
            texts(device_lines(&[stored], &both_used_last())),
            ["1  mouse  MX Master 3S · Bolt  C8:F2:E0:11:3C:5A  secure, passkey"]
        );
        let unnamed = StoredDevice {
            addr: DeviceAddr::read(Protocol::Bluetooth, [1, 0x24, 0xa8, 0x4b, 0x3c, 0x7d, 0xd6]),
            kind: DeviceKind::Keyboard,
            name: None,
            slot: None,
            pairing: Some(Pairing {
                secure: false,
                passkey: true,
                bolt: false,
            }),
        };
        assert_eq!(
            texts(device_lines(&[unnamed], &[])),
            ["1  keyboard  unnamed  D6:7D:3C:4B:A8:24  legacy, passkey"]
        );
        assert_eq!(texts(device_lines(&[], &[])), ["no device is stored"]);
    }

    fn texts(lines: Vec<DeviceLine>) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    fn toned(parts: Vec<(String, Tone)>, tone: Tone) -> Vec<String> {
        parts
            .into_iter()
            .filter(|(_, t)| *t == tone)
            .map(|(text, _)| text)
            .collect()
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
    fn a_device_connected_but_not_used_last_reads_as_connected() {
        let list =
            crate::protocol::read_devices(&fixture("devices.hex"), Protocol::Bluetooth).unwrap();
        let slots = [
            connected_slot(DeviceKind::Keyboard, false),
            connected_slot(DeviceKind::Mouse, true),
        ];
        let lines = device_lines(&list, &slots);
        assert_eq!(
            texts(lines),
            [
                "1  keyboard  MX Keys              EB:BB:49:A6:9A:D9  connected, legacy, passkey",
                "2  mouse     MX Master 3S · Bolt  C8:F2:E0:11:3C:5A  used last, secure, passkey",
            ]
        );
    }

    #[test]
    fn an_esb_keyboard_is_listed_by_the_ids_its_status_shows() {
        let keyboard = |addr| StoredDevice {
            addr,
            kind: DeviceKind::Keyboard,
            name: Some("MX Keys".into()),
            slot: Some(0),
            pairing: None,
        };
        assert_eq!(
            texts(device_lines(
                &[keyboard(DeviceAddr::read(
                    Protocol::Nuphy,
                    [0x70, 0x15, 0xa3, 0x29, 0, 0, 0]
                ))],
                &[connected_slot(DeviceKind::Keyboard, true)]
            )),
            ["1  keyboard  MX Keys  ID 7015a329  used last"]
        );
        assert_eq!(
            texts(device_lines(
                &[keyboard(DeviceAddr::read(
                    Protocol::Unifying,
                    [0x70, 0x15, 0xb8, 0xbc, 0xd5, 0xb3, 0x07]
                ))],
                &[connected_slot(DeviceKind::Keyboard, true)]
            )),
            ["1  keyboard  MX Keys  serial b8bcd5b3, WPID 7015, address 07  used last"]
        );
    }

    #[test]
    fn six_unifying_slots_mark_each_heard_keyboard() {
        let s = crate::protocol::tests::six_unifying_keyboards();
        let keyboard = |slot, octet| StoredDevice {
            addr: DeviceAddr::read(
                Protocol::Unifying,
                [0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3, octet],
            ),
            kind: DeviceKind::Keyboard,
            name: Some("MX Keys".into()),
            slot: Some(slot),
            pairing: None,
        };
        assert_eq!(
            texts(device_lines(
                &[keyboard(0, 0x07), keyboard(4, 0x0b)],
                &s.slots
            )),
            [
                "1  keyboard  MX Keys  serial b8bcd5b3, WPID 408a, address 07  connected",
                "2  keyboard  MX Keys  serial b8bcd5b3, WPID 408a, address 0b  used last",
            ]
        );
    }

    #[test]
    fn devices_lists_a_unifying_mouse_beside_the_keyboard_each_used_last_of_its_kind() {
        assert_eq!(
            texts(device_lines(
                &[mx_keys_in_slot_0(), m720_in_slot_1()],
                &both_used_last()
            )),
            [
                "1  keyboard  MX Keys  serial b8bcd5b3, WPID 7015, address 07  used last",
                "2  mouse     M720     serial 3b34ee10, WPID 405e, address 08  used last",
            ]
        );
    }

    #[test]
    fn a_unifying_address_colors_only_its_values() {
        let lines = device_lines(&[m720_in_slot_1()], &[]);
        assert_eq!(
            toned(lines[0].parts(), Tone::Address),
            ["3b34ee10", "405e", "08"]
        );
    }

    #[test]
    fn devices_shows_a_sleeping_unifying_keyboard_as_not_connected() {
        let mut s = crate::protocol::tests::six_unifying_keyboards();
        s.slots[4].connected = false;
        let keyboard = |slot, octet| StoredDevice {
            addr: DeviceAddr::read(
                Protocol::Unifying,
                [0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3, octet],
            ),
            kind: DeviceKind::Keyboard,
            name: Some("MX Keys".into()),
            slot: Some(slot),
            pairing: None,
        };
        assert_eq!(
            texts(device_lines(
                &[keyboard(0, 0x07), keyboard(4, 0x0b)],
                &s.slots
            )),
            [
                "1  keyboard  MX Keys  serial b8bcd5b3, WPID 408a, address 07  connected",
                "2  keyboard  MX Keys  serial b8bcd5b3, WPID 408a, address 0b",
            ]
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
    fn bluetooth_events_name_their_device() {
        let s = crate::protocol::tests::mouse_status();
        let stored =
            crate::protocol::read_devices(&fixture("devices.hex"), Protocol::Bluetooth).unwrap();
        let mouse = |kind, a, c| Event {
            slot: Some(1),
            kind: Some(DeviceKind::Mouse),
            ..event(kind, a, 0xf2, c, 0xe011_3c5a)
        };
        let d = |e: Event| describe_event(&e, &s, &stored);
        assert_eq!(
            d(mouse(EventType::BtConnected, 0xc8, 0)),
            "mouse MX Master 3S connected"
        );
        assert_eq!(
            d(mouse(EventType::BtPaired, 0xc8, 0)),
            "paired mouse MX Master 3S without a passkey"
        );
        assert_eq!(
            d(mouse(EventType::BtBondLost, 0xc8, 0)),
            "mouse MX Master 3S lost its pairing; forget it and pair again"
        );
        assert_eq!(
            d(mouse(EventType::BtForgotten, 0xc8, 1)),
            "forgot mouse MX Master 3S: its report map has no pointer"
        );
        let gone = Event {
            slot: Some(1),
            kind: Some(DeviceKind::Mouse),
            ..event(EventType::BtDisconnected, 0x08, 3, 0, 0)
        };
        assert_eq!(
            d(gone),
            "mouse disconnected: it went silent, 3 s after the last input"
        );
        let refused = Event {
            slot: Some(1),
            kind: Some(DeviceKind::Mouse),
            ..event(EventType::BtRefused, 0, 0, 0, 0)
        };
        assert_eq!(d(refused), "pairing refused by the mouse");
        let keyboard = event(EventType::BtConnected, 0xeb, 0xbb, 0, 0x49a6_9ad9);
        assert_eq!(d(keyboard), "keyboard MX Keys connected");
    }

    #[test]
    fn an_event_names_the_kind_it_carries_not_its_slots() {
        let s = crate::protocol::tests::mouse_status();
        let forgot = Event {
            slot: Some(1),
            kind: Some(DeviceKind::Keyboard),
            ..event(EventType::BtForgotten, 0xd6, 0x7d, 0, 0x3c4b_735e)
        };
        assert_eq!(
            describe_event(&forgot, &s, &[]),
            "forgot keyboard D6:7D:3C:4B:73:5E"
        );
    }

    #[test]
    fn forgetting_asks_about_the_keyboard_by_name_and_address() {
        let k = StoredDevice {
            addr: DeviceAddr::read(Protocol::Bluetooth, [1, 0xd9, 0x9a, 0xa6, 0x49, 0xbb, 0xeb]),
            kind: DeviceKind::Keyboard,
            name: Some("MX Keys".into()),
            slot: None,
            pairing: None,
        };
        assert_eq!(
            joined(&forget_question(&k)),
            "Forget MX Keys (EB:BB:49:A6:9A:D9)? It has to be paired again to be used."
        );
        let k = StoredDevice {
            addr: DeviceAddr::read(
                Protocol::Unifying,
                [0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3, 0x07],
            ),
            ..k
        };
        assert_eq!(
            joined(&forget_question(&k)),
            "Forget MX Keys (serial b8bcd5b3, WPID 408a, address 07)? It has to be paired again to be used."
        );
        let k = StoredDevice {
            addr: DeviceAddr::read(Protocol::Nuphy, [0x70, 0x15, 0xa3, 0x29, 0, 0, 0]),
            name: Some("NuPhy Air75 V2".into()),
            ..k
        };
        assert_eq!(
            joined(&forget_question(&k)),
            "Forget NuPhy Air75 V2 (ID 7015a329)? It has to be paired again to be used."
        );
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
    fn describes_a_link_loss_and_a_pairing() {
        let lost = event(EventType::LinkLost, 0xb9, 3, 0, 1200);
        assert_eq!(
            describe_event(&lost, &nuphy(), &[]),
            "link lost after 1 s, last signal -71 dBm, 3 s after the last key, noise -"
        );
        let noisy = Event {
            noise: Some(Noise {
                peak: -50,
                busy: 2500,
                strong: 300,
            }),
            ..lost
        };
        assert_eq!(
            describe_event(&noisy, &nuphy(), &[]),
            "link lost after 1 s, last signal -71 dBm, 3 s after the last key, noise -50 dBm, 25.00% at -85, 3.00% at -60"
        );
        let paired = event(EventType::Paired, 26, 30, 34, 0);
        assert_eq!(
            describe_event(&paired, &nuphy(), &[]),
            "paired on channels 26 30 34"
        );
        let failed = event(EventType::Paired, 26, 30, 34, (-5i32) as u32);
        assert_eq!(
            describe_event(&failed, &nuphy(), &[]),
            "paired on channels 26 30 34, saving failed: -5"
        );
    }

    fn event(kind: EventType, a: u8, b: u8, c: u8, value: u32) -> Event {
        let raw = diagwire::Event {
            r#type: kind as u8,
            a,
            b,
            c,
            value,
            ..Default::default()
        };
        Event {
            time_ms: 0,
            detail: Detail::of(&raw),
            slot: Some(0),
            kind: Some(DeviceKind::Keyboard),
            noise: None,
        }
    }

    #[test]
    fn a_unifying_silence_is_not_called_a_loss() {
        let silent = event(EventType::LinkLost, 0xc4, 0xff, 0xff, 2300);
        assert_eq!(
            describe_event(&silent, &unpaired_unifying(), &[]),
            "keyboard silent after 2 s, last signal -60 dBm, no key since boot, noise -"
        );
        let later = Event {
            time_ms: 20 * 3_600_000,
            ..silent
        };
        assert_eq!(
            describe_event(&later, &unpaired_unifying(), &[]),
            "keyboard silent after 2 s, last signal -60 dBm, no key for over 18 h, noise -"
        );
    }

    #[test]
    fn a_link_up_after_a_wake_says_the_keyboard_woke() {
        let woke = event(EventType::LinkUp, 2, 0xc4, 2, 1_920_000);
        assert_eq!(
            describe_event(&woke, &unpaired_unifying(), &[]),
            "keyboard woke after 32 min 0 s on channel 2, signal -60 dBm"
        );
    }

    #[test]
    fn a_pairing_event_names_the_device_when_it_is_the_one_paired_now() {
        let mx_keys = status_of(Protocol::Unifying);
        let stored = [mx_keys_in_slot_0()];
        assert_eq!(
            describe_event(
                &event(EventType::UnifyingPaired, 0x70, 0x15, 1, 0),
                &mx_keys,
                &stored
            ),
            "paired keyboard MX Keys, WPID 7015"
        );
        assert_eq!(
            describe_event(
                &event(EventType::UnifyingPaired, 0x40, 0x82, 2, 0),
                &mx_keys,
                &stored
            ),
            "paired mouse, WPID 4082"
        );
    }

    fn stored_keyboard(slot: u8, addr: [u8; 7], name: &str) -> StoredDevice {
        StoredDevice {
            addr: DeviceAddr::read(Protocol::Unifying, addr),
            kind: DeviceKind::Keyboard,
            name: Some(name.into()),
            slot: Some(slot),
            pairing: None,
        }
    }

    fn mx_keys_in_slot_0() -> StoredDevice {
        stored_keyboard(0, [0x70, 0x15, 0xb8, 0xbc, 0xd5, 0xb3, 0x07], "MX Keys")
    }

    fn k780_in_slot_4() -> StoredDevice {
        stored_keyboard(4, [0x40, 0x1b, 0x11, 0x22, 0x33, 0x44, 0x0b], "K780")
    }

    fn m720_in_slot_1() -> StoredDevice {
        StoredDevice {
            kind: DeviceKind::Mouse,
            ..stored_keyboard(1, [0x40, 0x5e, 0x3b, 0x34, 0xee, 0x10, 0x08], "M720")
        }
    }

    fn listed(events: &[Event], stored: &[StoredDevice]) -> Vec<String> {
        let s = crate::protocol::tests::six_unifying_keyboards();
        let events: Vec<_> = (0..).zip(events.iter().copied()).collect();
        (0..events.len())
            .map(|at| describe_listed_event(&events, at, &s, stored))
            .collect()
    }

    #[test]
    fn events_before_a_places_last_pairing_do_not_take_the_new_devices_name() {
        let mouse = Event {
            kind: Some(DeviceKind::Mouse),
            ..event(EventType::Reconnect, 0, 0, 0, 0)
        };
        let keyboard = event(EventType::Reconnect, 0, 0, 0, 0);
        let k780 = Event {
            slot: Some(4),
            ..keyboard
        };
        assert_eq!(
            listed(
                &[
                    mouse,
                    keyboard,
                    k780,
                    event(EventType::UnifyingPaired, 0x70, 0x15, 1, 0),
                    keyboard,
                ],
                &[mx_keys_in_slot_0(), k780_in_slot_4()]
            ),
            [
                "mouse reconnected",
                "keyboard reconnected",
                "keyboard K780 reconnected",
                "paired keyboard MX Keys, WPID 7015",
                "keyboard MX Keys reconnected",
            ]
        );
    }

    #[test]
    fn the_link_up_logged_just_before_a_pairing_names_the_paired_device() {
        let up = event(EventType::LinkUp, 5, 0xc4, 0, 0);
        let paired = event(EventType::UnifyingPaired, 0x70, 0x15, 1, 0);
        let texts = listed(&[up, paired, up, paired], &[mx_keys_in_slot_0()]);
        assert_eq!(texts[0], "link up on channel 5, signal -60 dBm");
        assert_eq!(texts[1], "paired keyboard, WPID 7015");
        assert_eq!(
            texts[2],
            "keyboard MX Keys connected on channel 5, signal -60 dBm"
        );
        assert_eq!(texts[3], "paired keyboard MX Keys, WPID 7015");
    }

    #[test]
    fn a_pairing_event_names_the_device_paired_in_its_own_slot() {
        let s = crate::protocol::tests::six_unifying_keyboards();
        let mut paired = event(EventType::UnifyingPaired, 0x40, 0x1b, 1, 0);
        paired.slot = Some(4);
        assert_eq!(
            describe_event(&paired, &s, &[mx_keys_in_slot_0(), k780_in_slot_4()]),
            "paired keyboard K780, WPID 401b"
        );
    }

    #[test]
    fn a_pairing_event_names_the_keyboard_stored_in_its_slot() {
        let s = crate::protocol::tests::six_unifying_keyboards();
        let stored = [k780_in_slot_4()];
        let paired = |a, b| Event {
            slot: Some(4),
            ..event(EventType::UnifyingPaired, a, b, 1, 0)
        };
        assert_eq!(
            describe_event(&paired(0x40, 0x1b), &s, &stored),
            "paired keyboard K780, WPID 401b"
        );
        assert_eq!(
            describe_event(&paired(0x40, 0x8a), &s, &stored),
            "paired keyboard, WPID 408a"
        );
    }

    #[test]
    fn unifying_events_name_the_keyboard_in_their_slot() {
        let mut s = crate::protocol::tests::six_unifying_keyboards();
        s.slots[4].connected = false;
        let stored = [mx_keys_in_slot_0(), k780_in_slot_4()];
        let in_slot = |slot, e: Event| describe_event(&Event { slot, ..e }, &s, &stored);
        let on_4 = |e| in_slot(Some(4), e);
        assert_eq!(
            on_4(event(EventType::LinkLost, 0xc4, 0xff, 0xff, 2300)),
            "keyboard K780 silent after 2 s, last signal -60 dBm, no key since boot, noise -"
        );
        assert_eq!(
            on_4(event(EventType::LinkUp, 2, 0xc4, 2, 1_920_000)),
            "keyboard K780 woke after 32 min 0 s on channel 2, signal -60 dBm"
        );
        assert_eq!(
            on_4(event(EventType::LinkUp, 2, 0xc4, 1, 2000)),
            "link to keyboard K780 restored after 2 s on channel 2, signal -60 dBm"
        );
        assert_eq!(
            on_4(event(EventType::LinkUp, 2, 0xc4, 0, 0)),
            "keyboard K780 connected on channel 2, signal -60 dBm"
        );
        assert_eq!(
            on_4(event(EventType::Reconnect, 1, 0, 0, 0)),
            "keyboard K780 reconnected, held keys released"
        );
        assert_eq!(
            on_4(event(EventType::Attack, 0, 0, 0, 0)),
            "keyboard K780 in attack mode for 5 s after a forged keystroke"
        );
        assert_eq!(
            on_4(event(EventType::KeysDiverted, 0, 2, 1, 0)),
            "keyboard K780 has 2 of 3 keys diverted over HID++"
        );
        assert_eq!(
            on_4(event(EventType::KeysDiverted, 1, 0, 0, 0)),
            "keyboard K780 has no keys to divert over HID++"
        );
        assert_eq!(
            in_slot(Some(2), event(EventType::Reconnect, 0, 0, 0, 0)),
            "keyboard reconnected"
        );
        assert_eq!(
            in_slot(None, event(EventType::Attack, 0, 0, 0, 0)),
            "forged keystroke, attack mode for 5 s"
        );
    }

    #[test]
    fn unifying_events_about_a_mouse_call_it_a_mouse() {
        let s = crate::protocol::tests::six_unifying_keyboards();
        let stored = [mx_keys_in_slot_0(), m720_in_slot_1()];
        let from_mouse = |slot, e: Event| {
            let e = Event {
                slot,
                kind: Some(DeviceKind::Mouse),
                ..e
            };
            describe_event(&e, &s, &stored)
        };
        let on_1 = |e| from_mouse(Some(1), e);
        assert_eq!(
            on_1(event(EventType::LinkUp, 2, 0xc4, 0, 0)),
            "mouse M720 connected on channel 2, signal -60 dBm"
        );
        assert_eq!(
            on_1(event(EventType::LinkUp, 2, 0xc4, 2, 1_920_000)),
            "mouse M720 woke after 32 min 0 s on channel 2, signal -60 dBm"
        );
        assert_eq!(
            on_1(event(EventType::LinkUp, 2, 0xc4, 1, 2000)),
            "link to mouse M720 restored after 2 s on channel 2, signal -60 dBm"
        );
        assert_eq!(
            on_1(event(EventType::LinkLost, 0xc4, 0xff, 0xff, 2300)),
            "mouse M720 silent after 2 s, last signal -60 dBm, no input since boot, noise -"
        );
        assert_eq!(
            on_1(event(EventType::Reconnect, 0, 0, 0, 0)),
            "mouse M720 reconnected"
        );
        assert_eq!(
            on_1(event(EventType::Reconnect, 1, 0, 0, 0)),
            "mouse M720 reconnected, held input released"
        );
        assert_eq!(
            on_1(event(EventType::Attack, 0, 0, 0, 0)),
            "mouse M720 in attack mode for 5 s after a forged keystroke"
        );
        assert_eq!(
            from_mouse(Some(2), event(EventType::LinkUp, 2, 0xc4, 2, 1_920_000)),
            "mouse woke after 32 min 0 s on channel 2, signal -60 dBm"
        );
        assert_eq!(
            from_mouse(
                Some(0),
                event(EventType::KeyboardForgotten, 0x08, 0x10, 0, 0xee34_3b5e)
            ),
            "mouse forgotten, M720, address 08"
        );
        assert_eq!(
            from_mouse(
                Some(0),
                event(EventType::KeyboardForgotten, 0x08, 0x10, 2, 0xee34_3b5e)
            ),
            "mouse forgotten, M720, address 08: it paired again"
        );
        assert_eq!(
            on_1(event(EventType::WheelSet, 0, 8, 0, 0)),
            "mouse M720 has its wheel in high resolution, 8 steps per notch"
        );
        assert_eq!(
            on_1(event(EventType::WheelSet, 1, 0, 0, 0)),
            "mouse M720 has its wheel in notches"
        );
        assert_eq!(
            on_1(event(EventType::WheelSet, 2, 0, 0, 0)),
            "mouse M720 has its wheel left in notches: no high-resolution feature"
        );
        assert_eq!(
            on_1(event(EventType::WheelSet, 5, 0, 0, 0)),
            "mouse M720 has its wheel in notches, set by another program"
        );
    }

    #[test]
    fn unifying_events_name_a_keyboard_and_the_last_byte_of_its_address() {
        let s = status_of(Protocol::Unifying);
        let stored = [StoredDevice {
            addr: DeviceAddr::read(
                Protocol::Unifying,
                [0x40, 0x8a, 0xb8, 0xbc, 0xd5, 0xb3, 0x0a],
            ),
            kind: DeviceKind::Keyboard,
            name: Some("MX Keys".into()),
            slot: Some(0),
            pairing: None,
        }];
        let at = |kind| event(kind, 0x0a, 0xb3, 0, 0xd5bc_b88a);
        assert_eq!(
            describe_event(&at(EventType::KeyboardForgotten), &s, &stored),
            "keyboard forgotten, MX Keys, address 0a"
        );
        assert_eq!(
            describe_event(&at(EventType::KeyboardForgotten), &s, &[]),
            "keyboard forgotten, serial b8bcd5b3, address 0a"
        );
    }

    #[test]
    fn describes_the_unifying_events() {
        let d = |e: Event| describe_event(&e, &unpaired_unifying(), &[]);
        assert_eq!(
            d(event(EventType::UnifyingPaired, 0x40, 0x8a, 2, 0)),
            "paired mouse, WPID 408a"
        );
        assert_eq!(
            d(event(EventType::UnifyingPaired, 0x40, 0x8a, 0, 0)),
            "paired device, WPID 408a"
        );
        assert_eq!(
            d(event(
                EventType::UnifyingPaired,
                0x40,
                0x8a,
                1,
                (-5i32) as u32
            )),
            "paired keyboard, WPID 408a, saving failed: -5"
        );
        assert_eq!(
            d(event(EventType::PairingOpened, 0, 0, 0, 0)),
            "pairing opened"
        );
        assert_eq!(
            d(event(EventType::PairingClosed, 0, 0, 0, 0)),
            "pairing closed without a pairing"
        );
        assert_eq!(
            d(event(EventType::PairingTimeout, 1, 0, 0, 0)),
            "pairing attempt timed out at request 2"
        );
        assert_eq!(
            describe_event(&event(EventType::PairingTimeout, 0, 0, 0, 0), &nuphy(), &[]),
            "pairing attempt timed out waiting for the keyboard's confirm"
        );
        assert_eq!(
            d(event(EventType::Reconnect, 1, 0, 0, 0)),
            "keyboard reconnected, held keys released"
        );
        assert_eq!(
            d(event(EventType::Reconnect, 0, 0, 0, 0)),
            "keyboard reconnected"
        );
        assert_eq!(
            d(event(EventType::Attack, 0, 0, 0, 0)),
            "forged keystroke, attack mode for 5 s"
        );
        assert_eq!(
            describe_event(
                &event(EventType::KeyboardForgotten, 0x29, 0xa3, 0, 0x15),
                &nuphy(),
                &[]
            ),
            "keyboard forgotten"
        );
        assert_eq!(
            d(event(EventType::KeysDiverted, 0, 2, 0, 0)),
            "2 of 2 keys diverted over HID++"
        );
        assert_eq!(
            d(event(EventType::KeysDiverted, 0, 1, 1, 0)),
            "1 of 2 keys diverted over HID++"
        );
        assert_eq!(
            d(event(EventType::KeysDiverted, 1, 0, 0, 0)),
            "keyboard has no keys to divert over HID++"
        );
        assert_eq!(
            d(event(EventType::KeysDiverted, 2, 0, 0, 0)),
            "keyboard did not answer the HID++ feature lookup"
        );
        assert_eq!(
            d(event(EventType::KeysDiverted, 2, 1, 0, 0xc8)),
            "keyboard did not answer the HID++ divert of control 0x00c8"
        );
    }

    #[test]
    fn a_wheel_event_names_the_mode_or_why_it_stayed_in_notches() {
        let s = read_status(&fixture("status.hex")).unwrap().unwrap();
        let d = |e: Event| describe_event(&e, &s, &[]);
        assert_eq!(
            d(event(EventType::WheelSet, 0, 8, 0, 0)),
            "mouse wheel in high resolution, 8 steps per notch"
        );
        assert_eq!(
            d(event(EventType::WheelSet, 1, 0, 0, 0)),
            "mouse wheel in notches"
        );
        assert_eq!(
            d(event(EventType::WheelSet, 2, 0, 0, 0)),
            "mouse wheel left in notches: no high-resolution feature"
        );
        assert_eq!(
            d(event(EventType::WheelSet, 3, 0, 0, 0)),
            "mouse wheel left in notches: HID++ request unanswered"
        );
        assert_eq!(
            d(event(EventType::WheelSet, 4, 0, 0, 0)),
            "mouse wheel left in notches: HID++ request refused"
        );
        assert_eq!(
            d(event(EventType::WheelSet, 5, 8, 0, 0)),
            "mouse wheel in high resolution, 8 steps per notch, set by another program"
        );
        assert_eq!(
            d(event(EventType::WheelSet, 5, 0, 0, 0)),
            "mouse wheel in notches, set by another program"
        );
    }

    #[test]
    fn channel_description_names_band_and_role() {
        let s = read_status(&fixture("status.hex")).unwrap().unwrap();
        assert_eq!(channel_description(2, &s), "wifi 1, ble adv");
        assert_eq!(channel_description(26, &s), "ble adv, current");
        assert_eq!(channel_description(30, &s), "wifi 6, paired");
        assert_eq!(channel_description(24, &s), "");
    }

    #[test]
    fn noise_level_counts_up_from_the_floor() {
        assert_eq!(noise_level(-100), 0);
        assert_eq!(noise_level(-110), 0);
        assert_eq!(noise_level(-50), 50);
    }

    #[test]
    fn a_paused_watch_says_so_instead_of_the_next_move() {
        let w = Watch {
            home: Some(41),
            threshold: Some(5),
            paused: true,
            hold_left_ms: 30_000,
            channels: Vec::new(),
        };
        assert_eq!(
            watch_summary(&w),
            "moves paused; noise at -45 dBm or louder counts"
        );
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
    fn wall_clock_counts_back_from_now() {
        let now = Local.with_ymd_and_hms(2026, 11, 10, 14, 0, 0).unwrap();
        assert_eq!(wall_clock(now, 70_000, 10_000), now - Duration::seconds(60));
    }

    #[test]
    fn wifi_channels_span_twenty_megahertz_around_their_centers() {
        let got: Vec<_> = [2, 22, 23, 27, 47, 52, 72, 73].map(wifi_channel).to_vec();
        assert_eq!(
            got,
            [
                Some(1),
                Some(1),
                None,
                Some(6),
                Some(6),
                Some(11),
                Some(11),
                None
            ]
        );
    }

    #[test]
    fn ble_advertising_sits_on_three_channels() {
        assert_eq!(
            [2, 26, 80, 3].map(is_ble_advertising),
            [true, true, true, false]
        );
    }

    #[test]
    fn a_ruler_from_a_later_channel_starts_its_spans_there() {
        let ruler: Vec<char> = noise_ruler(20, 10).chars().collect();
        assert_eq!(ruler.len(), 10);
        let at = |channel: usize| ruler[channel - 20];
        assert_eq!([at(22), at(26), at(27)], ['┤', '▲', '├']);
        assert_eq!([at(20), at(29)], ['─', '─']);
    }

    #[test]
    fn the_ruler_marks_wifi_spans_and_ble_channels() {
        let ruler: Vec<char> = noise_ruler(2, 79).chars().collect();
        assert_eq!(ruler.len(), 79);
        let at = |channel: usize| ruler[channel - 2];
        assert_eq!([at(2), at(26), at(80)], ['▲', '▲', '▲']);
        assert_eq!([at(22), at(47)], ['┤', '┤']);
        assert_eq!(at(27), '├');
        let span = |from: usize, to: usize| ruler[from - 2..=to - 2].iter().collect::<String>();
        assert!(span(27, 47).contains('6'));
        assert!(span(52, 72).contains("11"));
    }

    #[test]
    fn an_idle_nuphy_link_is_not_connected_or_not_paired() {
        let mut s = nuphy();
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
    fn the_switch_question_names_the_reboot_and_the_history() {
        assert_eq!(
            joined(&switch_question(Protocol::Unifying)),
            "Switch to Unifying? The dongle reboots and history starts over."
        );
    }
}
