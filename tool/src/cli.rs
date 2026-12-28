use std::io::Write;

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::Local;
use diagwire::{ADDR_LEN, CHANNEL_FIRST, CHANNEL_LAST, NUPHY_PAIRING_CHANNEL};

use crate::board::{self, RESTART_WAIT};
use crate::device::{Device, Refused, Transport};
use crate::flashing::{BoardChoice, board_choice};
use crate::format::{
    LinkHealth, Tone, action_question, battery, board_and_firmware, channel_description,
    describe_listed_event, flash_question, flashed, hex, joined, last_packet, latency, link_health,
    name_parts, noise_level, not_back, paired, pairing, pairing_offer, protocol_security, reset_by,
    runs_another, state_name, status_label, unifying_kind, uptime, usb_state, wall_clock,
};
use crate::protocol::ProtocolInfo as _;
use crate::protocol::{
    Action, Counter, Detail, ErrorCode, Link, Minute, NOISE_BUCKETS, NoiseChannel, PairingWindow,
    Protocol, Running, Slot, SlotMinute, SlotStatus, SoleCountdown, Status, StoredDevice, Watch,
    ZephyrBoard, shown_slots,
};
use crate::{convert, dongle, flashing};
use crate::{format, images, style, uf2};
use ratatui::style::Style;

/// Prints `s`'s link-wide lines and a section per shown slot, asking the dongle for the slots
/// past `s`'s own.
pub fn status<T: Transport>(dev: &mut Device<T>, s: &Status) -> Result<()> {
    let running = dev.board()?.running()?;
    for line in status_lines(s, &running, &dev.shown(s)?) {
        println!("{line}");
    }
    Ok(())
}

fn status_lines(s: &Status, running: &Running, devices: &[SlotStatus]) -> Vec<String> {
    let (link, offer) = match &s.link {
        Link::Nuphy(nuphy) => (
            nuphy
                .own
                .map_or(String::new(), |own| format!(" ({})", paired(own))),
            format!(", {}", pairing_offer(nuphy.forced)),
        ),
        _ => (String::new(), String::new()),
    };
    let counters: Vec<String> = s
        .protocol()
        .counters()
        .iter()
        .filter_map(|&counter| Some(format!("{} {}", counter.name(), s.counters.get(counter)?)))
        .collect();
    let link = if s.protocol().has_esb() && link_health(s) > LinkHealth::NotPaired {
        format!("{} on channel {}{link}", state_name(s), s.channel)
    } else {
        state_name(s).to_string()
    };
    let [board, firmware] = board_and_firmware(running);
    let mut rows = vec![
        ("board", board),
        ("firmware", firmware),
        ("protocol", s.protocol().name().to_string()),
    ];
    if let Some(rating) = protocol_security(s.protocol()) {
        rows.push(("security", rating.into()));
    }
    rows.extend([
        ("link", link),
        (
            "pairing",
            format!("{}{offer}", window_state(&s.pairing_window)),
        ),
        ("usb", usb_state(s.usb_live, s.usb_suspended).to_string()),
        (
            "uptime",
            format!("{}, {}", uptime(s.uptime_ms), reset_by(s.reset_cause)),
        ),
        ("counters", counters.join(" ")),
        (
            "history",
            format!(
                "{} minutes, {} events held",
                s.minute_next.saturating_sub(s.minute_oldest),
                s.events_total.saturating_sub(s.events_oldest)
            ),
        ),
    ]);
    let mut lines = labeled(rows);
    for d in devices {
        if let Some(slot) = s.slot(d.slot) {
            lines.push(String::new());
            lines.extend(labeled(slot_rows(s, slot, d)));
        }
    }
    lines
}

fn labeled(rows: Vec<(&str, String)>) -> Vec<String> {
    rows.into_iter()
        .map(|(label, value)| status_label(label) + &value)
        .collect()
}

fn slot_rows(s: &Status, slot: &Slot, d: &SlotStatus) -> Vec<(&'static str, String)> {
    let Some(dev) = &d.held else {
        return vec![(s.kind_name(d.slot), "not paired".into())];
    };
    let (label, details) = match (&s.link, &dev.unifying) {
        (_, Some(k)) => {
            let (label, kind) = match unifying_kind(k.kind) {
                Some(kind) => (kind, String::new()),
                None => ("device", format!(", type {:#04x}", k.kind)),
            };
            let details = format!(", serial {}, WPID {}{kind}", hex(&k.serial), hex(&k.wpid));
            (label, details)
        }
        (Link::Nuphy(nuphy), _) => (
            slot.kind.name(),
            nuphy
                .keyboard_id
                .map_or(String::new(), |id| format!(", ID {}", hex(&id))),
        ),
        _ => (slot.kind.name(), String::new()),
    };
    let state = format::slot_connection(slot);
    let name = joined(&name_parts(
        format::shown_name(dev.name.as_deref()),
        dev.pairing.is_some_and(|p| p.bolt),
    ));
    let mut rows = vec![(label, format!("{name}{details}, {state}"))];
    if s.signal_shown(dev) {
        let level = dev
            .signal
            .map_or(String::new(), |dbm| format!("{dbm} dBm, "));
        rows.push((
            "signal",
            format!("{level}{}", last_packet(dev.last_packet_ms)),
        ));
    }
    if let Some(b) = dev.battery {
        rows.push(("battery", battery(b)));
    }
    if let Some(p) = dev.pairing {
        rows.push(("security", pairing(p)));
    }
    if let Some(link) = dev.link {
        rows.push(("params", format::params_text(&link.params)));
        rows.push(("asked", format::asked_text(link.asked.as_ref())));
    }
    let counters: Vec<String> = s
        .protocol()
        .counters()
        .iter()
        .filter_map(|&counter| Some(format!("{} {}", counter.name(), dev.get(counter)?)))
        .collect();
    rows.push(("counters", counters.join(" ")));
    if s.connected(d.slot) {
        rows.push(("latency", latency(dev.latency)));
    }
    rows
}

pub fn require_nuphy(s: &Status, what: &str) -> Result<()> {
    match s.protocol() {
        Protocol::Nuphy => Ok(()),
        other => bail!(
            "only NuPhy mode has {what}; the dongle runs {} ({} protocol nuphy switches it)",
            other.name(),
            crate::TOOL
        ),
    }
}

/// Opens the dongle for a command that only the NuPhy protocol has, such as forced channels.
pub fn open_nuphy(
    serial: Option<&str>,
    what: &str,
) -> Result<(Device<dongle::HidTransport>, Status)> {
    let (dev, s) = dongle::open(serial)?;
    require_nuphy(&s, what)?;
    Ok((dev, s))
}

fn window_state(window: &PairingWindow) -> String {
    let detail = match window {
        PairingWindow::Closed => return "closed".into(),
        PairingWindow::Pairing => return format::DEVICE_PAIRING.into(),
        PairingWindow::Open { .. } => None,
        PairingWindow::Picking { sole: None, .. } => {
            Some("waiting for a device to be picked".into())
        }
        PairingWindow::Picking { sole: Some(c), .. } => {
            Some(format::sole_pairs_in(c.name.as_deref(), c.left))
        }
        PairingWindow::Picked { name, .. } => Some(format::pairing_picked(name.as_deref())),
        PairingWindow::PasskeyAwaited(a) => Some(format!(
            "{}: {}",
            format::waits_for_passkey(format::waiting_device(a)),
            format::passkey_entry(a)
        )),
    };
    std::iter::once("open".to_string())
        .chain(window.closes_in().map(format::closes_in))
        .chain(detail)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Often enough to follow each click of a passkey and the devices heard while pairing.
pub const PAIRING_POLL: Duration = Duration::from_millis(250);

/// The lines typed on standard input, read by a thread of their own so the pairing poll goes on.
pub fn typed_lines() -> std::sync::mpsc::Receiver<String> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    receive
}

/// A line rewritten in place on a terminal and ended before anything else is written; elsewhere
/// each new line is written whole.
struct Progress {
    line: Option<String>,
    terminal: bool,
}

impl Progress {
    fn show(&mut self, out: &mut impl Write, line: String) -> std::io::Result<()> {
        if self.line.as_ref() == Some(&line) {
            return Ok(());
        }
        if self.terminal {
            write!(out, "\r{line}\x1b[K")?;
            out.flush()?;
        } else {
            writeln!(out, "{line}")?;
        }
        self.line = Some(line);
        Ok(())
    }

    fn end(&mut self, out: &mut impl Write) -> std::io::Result<()> {
        if self.line.take().is_some() && self.terminal {
            writeln!(out)?;
        }
        Ok(())
    }
}

/// Lists the devices heard whenever they change and pairs the one a typed number names, showing
/// the dongle's count down to picking the only one heard; returns whether a number picked one.
fn pick_heard<T: Transport>(
    dev: &mut Device<T>,
    picks: &std::sync::mpsc::Receiver<String>,
    listed: &mut Vec<[u8; ADDR_LEN]>,
    sole: Option<&SoleCountdown>,
    progress: &mut Progress,
    out: &mut impl Write,
) -> Result<bool> {
    let heard = dev.heard()?;
    let addrs: Vec<[u8; ADDR_LEN]> = heard.iter().map(|h| h.addr).collect();
    if !heard.is_empty() && addrs != *listed {
        progress.end(out)?;
        writeln!(out, "devices in pairing mode, type a number to pick one:")?;
        for line in format::heard_lines(&heard) {
            writeln!(out, "{}", format::joined(&line))?;
        }
        *listed = addrs;
    }
    let mut picked = None;
    while let Ok(line) = picks.try_recv() {
        picked = line
            .trim()
            .parse()
            .ok()
            .and_then(|place| format::device_at(&heard, place));
        if picked.is_some() {
            break;
        }
        progress.end(out)?;
        writeln!(out, "type a number from the list")?;
    }
    match picked {
        Some(d) => {
            dev.pair_with(d)?;
            progress.end(out)?;
            writeln!(out, "{}", format::pairing_picked(d.name.as_deref()))?;
        }
        None => {
            if let Some(c) = sole {
                progress.show(out, format::sole_pairs_in(c.name.as_deref(), c.left))?;
            }
        }
    }
    Ok(picked.is_some())
}

/// Follows the pairing window until it closes, writing the passkey once a keyboard waits for it,
/// then the pairings and refusals among the events from `from_event` on.
pub fn follow_pairing<T: Transport>(
    dev: &mut Device<T>,
    from_event: u32,
    poll: Duration,
    out: &mut impl Write,
    terminal: bool,
    color: bool,
    picks: &std::sync::mpsc::Receiver<String>,
) -> Result<()> {
    let mut shown = None;
    let mut progress = Progress {
        line: None,
        terminal,
    };
    let mut listed: Vec<[u8; ADDR_LEN]> = Vec::new();
    let mut picked = false;
    let s = loop {
        let s = dev.status()?;
        let closed = match &s.pairing_window {
            PairingWindow::Picking { sole, .. } => {
                picked |= pick_heard(dev, picks, &mut listed, sole.as_ref(), &mut progress, out)?;
                false
            }
            PairingWindow::Picked { name, .. } if !picked => {
                progress.end(out)?;
                writeln!(out, "{}", format::pairing_picked(name.as_deref()))?;
                picked = true;
                false
            }
            PairingWindow::PasskeyAwaited(a) => {
                if shown != Some(a.passkey) {
                    progress.end(out)?;
                    let prompt = format::passkey_prompt(a).parts();
                    writeln!(out, "{}", style::styled(&prompt, Style::new(), color))?;
                    shown = Some(a.passkey);
                }
                if let Some(line) = format::passkey_progress(a).filter(|_| terminal) {
                    progress.show(out, line)?;
                }
                false
            }
            window => {
                progress.end(out)?;
                *window == PairingWindow::Closed
            }
        };
        if closed {
            break s;
        }
        std::thread::sleep(poll);
    };
    let events = dev.events_between(from_event, s.events_total)?;
    let outcomes: Vec<usize> = (0..events.len())
        .filter(|&i| {
            matches!(
                events[i].1.detail,
                Ok(Detail::BtPaired { .. } | Detail::BtRefused { .. })
            )
        })
        .collect();
    if outcomes.is_empty() {
        writeln!(out, "{}", format::PAIRING_CLOSED_UNPAIRED)?;
        return Ok(());
    }
    let stored = stored_devices(dev, s.protocol())?;
    for i in outcomes {
        writeln!(out, "{}", describe_listed_event(&events, i, &s, &stored))?;
    }
    Ok(())
}

pub fn devices<T: Transport>(dev: &mut Device<T>, s: &Status) -> Result<()> {
    let running = s.protocol();
    let list = dev.devices(running)?;
    let elsewhere = dev.devices_elsewhere(running)?;
    for line in format::grouped_device_lines(running, &list, &s.slots, &elsewhere) {
        println!("{line}");
    }
    Ok(())
}

/// Empty where no event names a stored device by its address.
pub fn stored_devices<T: Transport>(
    dev: &mut Device<T>,
    protocol: Protocol,
) -> Result<Vec<StoredDevice>> {
    if format::events_name_devices(protocol) {
        dev.devices(protocol)
    } else {
        Ok(Vec::new())
    }
}

/// The device `devices` numbers `place`, from 1.
fn stored_at<T: Transport>(
    dev: &mut Device<T>,
    protocol: Protocol,
    place: usize,
) -> Result<StoredDevice> {
    let list = dev.devices(protocol)?;
    format::device_at(&list, place).cloned().with_context(|| {
        format!(
            "there is no device {place}; `{} devices` numbers those stored in {}",
            crate::TOOL,
            protocol.name()
        )
    })
}

/// `place` is the device's number in the list `devices` prints, from 1.
pub fn forget<T: Transport>(
    dev: &mut Device<T>,
    protocol: Protocol,
    place: usize,
    yes: bool,
) -> Result<()> {
    let device = stored_at(dev, protocol, place)?;
    if confirm(&format::forget_question(&device), yes)? {
        dev.forget(&device)?;
        println!("forgotten");
    }
    Ok(())
}

/// Moves the link and returns the line that reports it, with the dongle's refusals explained.
pub fn move_link<T: Transport>(dev: &mut Device<T>, s: &Status, channel: u8) -> Result<String> {
    let from = dev.move_to(channel).map_err(|err| {
        match err.downcast_ref::<Refused>().map(|r| r.code) {
            Some(Ok(ErrorCode::BadChannels)) => anyhow!(format::move_refused(s)),
            _ => err,
        }
    })?;
    Ok(format::moved(from, channel))
}

pub fn board(serial: Option<&str>) -> Result<()> {
    let which = board::which(&board::pick(board::find()?, serial)?)?;
    println!("{}", which.listed());
    Ok(())
}

pub fn boards() -> Result<()> {
    let named = board::pickable(board::find()?)
        .into_iter()
        .map(|b| board_line(&b, reachable(&b), board::described))
        .collect::<Result<Vec<_>>>()?;
    for line in named {
        println!("{line}");
    }
    Ok(())
}

/// A board in its bootloader is named from its USB strings alone, so only a dongle can lack access.
fn reachable(b: &board::Board) -> bool {
    match b.kind {
        board::Kind::Dongle => crate::seen::dongle_accessible(&b.serial),
        _ => true,
    }
}

/// Only opening a dongle names it.
fn board_line(
    b: &board::Board,
    reachable: bool,
    describe: impl FnOnce(&board::Board) -> Result<(board::Which, String)>,
) -> Result<String> {
    let (which, running) = if reachable {
        describe(b)?
    } else {
        (board::Which::Unknown, "no-access".into())
    };
    Ok(format!("{} {} {running}", b.serial, which.listed()))
}

pub fn protocol(serial: Option<&str>, set: Option<Protocol>) -> Result<()> {
    let (mut dev, before) = dongle::open(serial)?;
    let Some(want) = set else {
        println!("the dongle runs {}", before.protocol().name());
        return Ok(());
    };
    let (running, rebooting) = dev.protocol(Some(want))?;
    if !rebooting {
        println!("the dongle already runs {}", running.name());
        return Ok(());
    }
    drop(dev);
    let deadline = std::time::Instant::now() + RESTART_WAIT;
    let (mut dev, s) = loop {
        let seen = if let Ok(mut d) = dongle::open_unchecked(serial)
            && let Ok(Ok(s)) = d.read_status()
        {
            if s.protocol() == want {
                break (d, s);
            }
            Some(s.protocol())
        } else {
            None
        };
        if std::time::Instant::now() > deadline {
            match seen {
                Some(seen) => bail!(runs_another(seen, want)),
                None => bail!(not_back(RESTART_WAIT)),
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    status(&mut dev, &s)
}

fn counter_columns(protocol: Protocol, get: impl Fn(Counter) -> Option<u16>) -> Vec<String> {
    protocol
        .counters()
        .iter()
        .filter_map(|&counter| {
            let width = if counter == Counter::Packets { 5 } else { 3 };
            get(counter).map(|n| format!("{} {n:width$}", counter.name()))
        })
        .collect()
}

/// The noise, of variable width, goes last.
fn minute_line(protocol: Protocol, m: &Minute, device: Option<&str>) -> String {
    counter_columns(protocol, |counter| m.get(counter))
        .into_iter()
        .chain(device.map(|kind| format!("{kind}: {}", device_line(protocol, &m.device))))
        .chain([format::noise(m.noise)])
        .collect::<Vec<_>>()
        .join("  ")
}

fn device_line(protocol: Protocol, d: &SlotMinute) -> String {
    let signal = d
        .rssi
        .map_or("-".into(), |r| format!("{}/{}/{}", r.min, r.avg, r.max));
    format!(
        "{}  signal {signal}  latency {}",
        counter_columns(protocol, |counter| d.get(counter)).join("  "),
        format::minute_latency(d.latency_max)
    )
}

/// `place` is a device's number in the list `devices` prints, from 1, for that device's minutes
/// under its title; without it the minutes hold what the devices share.
pub fn history<T: Transport>(
    dev: &mut Device<T>,
    s: &Status,
    place: Option<usize>,
    minutes: u32,
) -> Result<()> {
    let rows = match place {
        Some(place) => {
            let (title, slot) = history_slot(dev, s.protocol(), place)?;
            println!("{title}");
            device_rows(dev, s, slot, minutes)?
        }
        None => shared_rows(dev, s, minutes)?,
    };
    let now = Local::now();
    for (index, line) in rows {
        let at = wall_clock(now, s.uptime_ms, u64::from(index) * 60_000);
        println!("{}  {line}", at.format("%Y-%m-%d %H:%M:%S"));
    }
    Ok(())
}

/// The slot holding the one device of a protocol that carries only one, its keyboard.
fn only_slot(protocol: Protocol) -> Option<u8> {
    match protocol {
        Protocol::Nuphy => Some(0),
        Protocol::Unifying | Protocol::Bluetooth => None,
    }
}

/// The title of the device `devices` numbers `place` and the slot that holds its minutes.
fn history_slot<T: Transport>(
    dev: &mut Device<T>,
    protocol: Protocol,
    place: usize,
) -> Result<(String, u8)> {
    let device = stored_at(dev, protocol, place)?;
    let name = format::device_title(&device);
    let Some(slot) = only_slot(protocol).or(device.slot) else {
        bail!("{name} is not connected, and the dongle holds a history only for a device that is");
    };
    Ok((format!("{}  {name}", device.kind.name()), slot))
}

fn minute_rows<T: Transport>(
    dev: &mut Device<T>,
    s: &Status,
    slot: u8,
    minutes: u32,
    line: impl Fn(&Minute) -> String,
) -> Result<Vec<(u32, String)>> {
    let from = s.minute_next.saturating_sub(minutes);
    Ok(dev
        .minutes_between(from, s.minute_next, slot, s.protocol())?
        .iter()
        .map(|(index, m)| (*index, line(m)))
        .collect())
}

fn shared_rows<T: Transport>(
    dev: &mut Device<T>,
    s: &Status,
    minutes: u32,
) -> Result<Vec<(u32, String)>> {
    let protocol = s.protocol();
    // Every slot's reply carries the link-wide fields.
    let slot = shown_slots(&s.slots)[0];
    let device = (protocol != Protocol::Bluetooth).then(|| s.kind_name(slot));
    minute_rows(dev, s, slot, minutes, |m| minute_line(protocol, m, device))
}

fn device_rows<T: Transport>(
    dev: &mut Device<T>,
    s: &Status,
    slot: u8,
    minutes: u32,
) -> Result<Vec<(u32, String)>> {
    let protocol = s.protocol();
    minute_rows(dev, s, slot, minutes, |m| device_line(protocol, &m.device))
}

pub fn events<T: Transport>(dev: &mut Device<T>, s: &Status, count: u32) -> Result<()> {
    let now = Local::now();
    let from = s.events_total.saturating_sub(count);
    let stored = stored_devices(dev, s.protocol())?;
    let listed = dev.events_between(from, s.events_total)?;
    for (i, (_, e)) in listed.iter().enumerate() {
        let at = wall_clock(now, s.uptime_ms, e.time_ms);
        println!(
            "{}  {}",
            at.format("%Y-%m-%d %H:%M:%S%.3f"),
            describe_listed_event(&listed, i, s, &stored)
        );
    }
    Ok(())
}

pub fn channels_help() -> String {
    format!(
        "Three channels from {CHANNEL_FIRST} to {CHANNEL_LAST} other than pairing channel \
         {NUPHY_PAIRING_CHANNEL}, for example 62 52 44, or auto"
    )
}

/// Reads `auto` as `None` and three channel numbers as `Some`.
pub fn parse_channels(values: &[String]) -> Result<Option<[u8; 3]>> {
    if let [only] = values
        && only == "auto"
    {
        return Ok(None);
    }
    let channels: Vec<u8> = values
        .iter()
        .map(|v| v.parse::<u8>())
        .collect::<Result<_, _>>()
        .with_context(|| format!("channels are numbers from {CHANNEL_FIRST} to {CHANNEL_LAST}"))?;
    let channels: [u8; 3] = channels
        .try_into()
        .map_err(|_| anyhow!("give three channels, or auto"))?;
    Ok(Some(channels))
}

pub fn channels<T: Transport>(dev: &mut Device<T>, channels: Option<[u8; 3]>) -> Result<()> {
    dev.force_channels(channels).map_err(|err| {
        match err.downcast_ref::<Refused>().map(|r| r.code) {
            Some(Ok(ErrorCode::BadChannels)) => anyhow!(
                "the dongle refused the channels: give three different channels from \
                 {CHANNEL_FIRST} to {CHANNEL_LAST} other than pairing channel {NUPHY_PAIRING_CHANNEL}"
            ),
            Some(Ok(ErrorCode::Store)) => {
                anyhow!("the dongle could not save the channels; nothing changed")
            }
            _ => err,
        }
    })?;
    match channels {
        Some([a, b, c]) => println!(
            "every pairing now offers channels {a} {b} {c}; hold Fn+4 on the keyboard to pair onto them"
        ),
        None => println!("pairing picks its channels by survey again"),
    }
    Ok(())
}

/// Returns true when `yes` is set or the user answers y.
pub fn confirm(question: &[(String, Tone)], yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    print!(
        "{} [y/N] ",
        style::styled(question, style::BOLD, style::color_on_stdout())
    );
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes"))
}

pub fn noise<T: Transport>(dev: &mut Device<T>, s: &Status) -> Result<()> {
    for line in noise_lines(&dev.noise()?, s) {
        println!("{line}");
    }
    Ok(())
}

fn noise_lines(noise: &[NoiseChannel], s: &Status) -> Vec<String> {
    let reachable = s.keyboard_channels();
    let rows: Vec<_> = noise
        .iter()
        .map(|c| {
            let mut description = channel_description(c.channel, s);
            if reachable.contains(&c.channel) {
                if !description.is_empty() {
                    description.push_str(", ");
                }
                description.push_str("move target");
            }
            (description, c)
        })
        .collect();
    let width = rows
        .iter()
        .map(|(d, _)| d.chars().count())
        .max()
        .unwrap_or(0);
    rows.into_iter()
        .map(|(description, c)| {
            let bar = "#".repeat(usize::from(noise_level(c.loudest)) / 2);
            format!(
                "{:3}  {description:<width$}  {:4} dBm  avg {:4}  {bar}",
                c.channel, c.loudest, c.average
            )
        })
        .collect()
}

pub fn moves<T: Transport>(dev: &mut Device<T>, s: &Status) -> Result<()> {
    for line in moves_lines(&dev.watch()?, s) {
        println!("{line}");
    }
    Ok(())
}

fn moves_lines(w: &Watch, s: &Status) -> Vec<String> {
    let rows: Vec<_> = w
        .channels
        .iter()
        .map(|c| {
            (
                format::described(c.channel, format::watch_role(c.channel, w, s)),
                c,
            )
        })
        .collect();
    let width = rows
        .iter()
        .map(|(d, _)| d.chars().count())
        .max()
        .unwrap_or(0);
    let labels = (0..NOISE_BUCKETS as u8).map(|b| format!("{:>6}", format::bucket_label(b)));
    let header = format!(
        "{:3}  {:width$}  {:>8}  {:>7}  {}",
        "",
        "",
        "readings",
        "counted",
        labels.collect::<Vec<_>>().join(" ")
    );
    let lines = rows.into_iter().map(|(description, c)| {
        let counted = format::counted_share(w.counted(c));
        let readings = c.readings();
        let spread: Vec<_> = c
            .buckets
            .iter()
            .map(|&b| format!("{:>6}", tenths(b, readings)))
            .collect();
        let line = format!(
            "{:3}  {description:<width$}  {readings:>8}  {counted:>7}  {}",
            c.channel,
            spread.join(" ")
        );
        if w.too_few(c) {
            format!("{line}  too few readings to move to")
        } else {
            line
        }
    });
    [format::watch_summary(w), header]
        .into_iter()
        .chain(lines)
        .collect()
}

fn tenths(part: u32, whole: u64) -> String {
    let t = (u64::from(part) * 2000 + whole) / (2 * whole.max(1));
    format!("{}.{}%", t / 10, t % 10)
}

pub fn action<T: Transport>(dev: &mut Device<T>, action: Action, yes: bool) -> Result<()> {
    if confirm(&action_question(action), yes)? {
        dev.action(action)?;
        let done = match action {
            Action::Reboot => "rebooting; its devices reconnect by themselves",
            Action::Bootloader => "in the bootloader; flash it or replug it",
            Action::Clear => "cleared",
            Action::Reset => "erased; the dongle reboots as new",
        };
        println!("{done}");
    }
    Ok(())
}

/// Checks the files, or that this build carries images, before any board is touched, then
/// restarts the board into its bootloader if needed, installs the bootloader update if asked,
/// uploads, and waits for the firmware to report back. Without `file`, the firmware is the one
/// this tool carries for the board.
pub fn flash(
    file: Option<&Path>,
    bootloader: bool,
    asked: Option<ZephyrBoard>,
    serial: Option<&str>,
    yes: bool,
) -> Result<()> {
    flash_from(images::embedded, file, bootloader, asked, serial, yes)
}

fn flash_from(
    embedded: impl Fn() -> Result<Option<&'static images::Images>>,
    file: Option<&Path>,
    bootloader: bool,
    asked: Option<ZephyrBoard>,
    serial: Option<&str>,
    yes: bool,
) -> Result<()> {
    let carried = move || {
        embedded()?.context(
            "this build of spare-dongle carries no images: give a firmware file without \
             --bootloader, or use a release build of the tool",
        )
    };
    let from_file = file
        .map(|f| files_from(f, bootloader, &carried))
        .transpose()?;
    match &from_file {
        Some(Writing::Installer(_)) => installer_alone(bootloader, asked.as_ref())?,
        Some(Writing::Firmware(_)) => {}
        None => {
            carried()?;
        }
    }
    let board = board::pick(board::find()?, serial)?;
    let runs = board::runs_before_flash(&board)?;
    let files = match from_file {
        Some(Writing::Installer(installer)) => return convert_board(installer, board, runs, yes),
        Some(Writing::Firmware(files)) => files,
        None if convert::convertible(&runs) => {
            installer_alone(bootloader, asked.as_ref())?;
            let installer = convert::carried_installer(carried()?)?;
            return convert_board(installer, board, runs, yes);
        }
        None => carried_files(carried()?, &board, &runs, asked.as_ref(), bootloader, yes)?,
    };
    let plan = flashing::plan(files, board, runs)?;
    if !confirm(
        &flash_question(&plan.board().serial, plan.runs(), &plan.files().flashing()),
        yes,
    )? {
        return Ok(());
    }
    let mut printer = Printer::new(std::io::stdout());
    let reached = flashing::run(plan, &mut |step| {
        let _ = printer.step(step);
    })?;
    println!("{}", flashed(reached));
    Ok(())
}

/// The installer writes its own bootloader and fits only the HOLYIOT.
fn installer_alone(bootloader: bool, asked: Option<&ZephyrBoard>) -> Result<()> {
    ensure!(
        !bootloader,
        "converting installs SpareDongle's bootloader itself; run it without --bootloader"
    );
    ensure!(
        asked.is_none(),
        "converting is for the HOLYIOT; run it without --board"
    );
    Ok(())
}

fn convert_board(
    installer: convert::Installer,
    board: board::Board,
    runs: board::Runs,
    yes: bool,
) -> Result<()> {
    let conversion = convert::conversion(installer, board, runs)?;
    let question = convert::question(&conversion.board().serial, conversion.runs()).join(" ");
    if !confirm(&[(question, Tone::Plain)], yes)? {
        return Ok(());
    }
    let mut printer = Printer::new(std::io::stdout());
    let converted = convert::run(conversion, &mut |step| {
        let _ = printer.step(step);
    })?;
    match converted {
        convert::Converted::Back(serial) => {
            println!(
                "converted; the board is back as {serial} in SpareDongle's bootloader, ready to \
                 set up"
            );
            Ok(())
        }
        convert::Converted::Refused(_) => bail!("{}; run flash again", convert::REFUSED),
        convert::Converted::NotBack => bail!("{}", convert::NOT_BACK),
    }
}

enum Writing {
    Firmware(flashing::Files),
    Installer(convert::Installer),
}

fn files_from(
    file: &Path,
    bootloader: bool,
    carried: impl Fn() -> Result<&'static images::Images>,
) -> Result<Writing> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let image =
        uf2::image(&bytes).with_context(|| format!("{} is not usable firmware", file.display()))?;
    let name = file.file_name().map_or_else(
        || file.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let image = match convert::Installer::from_image(image, &name) {
        Ok(installer) => return Ok(Writing::Installer(installer)),
        Err(image) => image,
    };
    let update = if bootloader {
        let release = flashing::named_for_bootloader(image.release(&name))?;
        Some(flashing::carried_update(carried()?, &release.board)?)
    } else {
        None
    };
    flashing::Files::new(image, update, name).map(Writing::Firmware)
}

fn carried_files(
    images: &images::Images,
    board: &board::Board,
    runs: &board::Runs,
    asked: Option<&ZephyrBoard>,
    bootloader: bool,
    yes: bool,
) -> Result<flashing::Files> {
    let named = match board_choice(&runs.which(), asked)? {
        BoardChoice::Use(named) => named,
        BoardChoice::Ask(boards) => ask_board(&board.serial, &boards, yes)?,
    };
    flashing::carried(images, &named, bootloader)
}

fn ask_board(serial: &str, boards: &[ZephyrBoard], yes: bool) -> Result<ZephyrBoard> {
    use std::io::IsTerminal;
    if yes || !std::io::stdin().is_terminal() {
        let names: Vec<_> = boards
            .iter()
            .map(|b| match board::also_sold_as(b) {
                Some(other) => format!("{b} (also sold as {other})"),
                None => b.to_string(),
            })
            .collect();
        bail!(
            "the board may be {}; say which with --board",
            names.join(" or ")
        );
    }
    println!("Which board is {serial}?");
    for (i, board) in boards.iter().enumerate() {
        println!("  {}  {}", i + 1, board::pick_name(board));
    }
    print!("Board [1-{}]: ", boards.len());
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    line.trim()
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| boards.get(i))
        .cloned()
        .context("no board picked")
}

struct Printer<W: Write> {
    out: W,
    shown_percent: Option<usize>,
}

impl<W: Write> Printer<W> {
    fn new(out: W) -> Self {
        Printer {
            out,
            shown_percent: None,
        }
    }

    fn step(&mut self, step: flashing::Step) -> std::io::Result<()> {
        use flashing::Step;
        if !matches!(step, Step::Uploading { .. }) {
            self.shown_percent = None;
        }
        match step {
            Step::Found | Step::DriveSettling | Step::Erasing | Step::RestartedAs { .. } => Ok(()),
            Step::Uploading { done, total } => {
                let percent = format::upload_percent(done, total);
                if self.shown_percent == Some(percent) {
                    return Ok(());
                }
                self.shown_percent = Some(percent);
                write!(self.out, "\ruploading {percent:3}%")?;
                self.out.flush()
            }
            Step::UploadDone => writeln!(self.out),
            Step::InstallingBootloader { tag } => writeln!(self.out, "installing bootloader {tag}"),
            Step::BootloaderInstalled { tag } => {
                writeln!(
                    self.out,
                    "bootloader {tag} installed; flashing the firmware"
                )
            }
            Step::UploadingAgain => writeln!(
                self.out,
                "the bootloader restarted while it erased; uploading again"
            ),
            Step::Converting => writeln!(self.out, "converting; keep the board plugged in"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flashing::Step;

    use crate::device::testing::{Fake, error_part, parts};
    use crate::protocol::testing::{
        awaited, clicked, clicked_entered, held, mouse_status, nuphy, opened, running, status_of,
        status_with_window, unifying, unpaired,
    };
    use crate::protocol::{
        Command, DeviceKind, HOLYIOT, PRO_MICRO, Pairing, Protocol, SUPER52840, SlotDevice,
    };

    #[test]
    fn boards_lists_a_dongle_it_cannot_open_and_does_not_open_it() {
        let dongle = board::Board {
            serial: "AA".into(),
            kind: board::Kind::Dongle,
        };
        let line = board_line(&dongle, false, |_| {
            anyhow::bail!("no access to /dev/hidraw1")
        });
        assert_eq!(line.unwrap(), "AA  no-access");
    }

    fn adafruit_family() -> board::Which {
        board::Which::Family(crate::protocol::Loader::Adafruit)
    }

    #[test]
    fn a_named_board_is_used() {
        let choice = board_choice(&board::Which::Named(HOLYIOT.clone()), None).unwrap();
        assert!(matches!(choice, BoardChoice::Use(b) if b == HOLYIOT));
    }

    #[test]
    fn board_names_what_the_running_firmware_takes() {
        let choice = board_choice(&board::Which::Named(HOLYIOT.clone()), Some(&PRO_MICRO)).unwrap();
        let BoardChoice::Use(chosen) = choice else {
            unreachable!()
        };
        let files = flashing::Files::new(
            flashing::testing::image(),
            None,
            flashing::testing::named(&chosen),
        )
        .unwrap();
        assert_eq!(
            flashing::plan(
                files,
                flashing::testing::a_board(),
                flashing::testing::running(&HOLYIOT)
            )
            .err()
            .unwrap()
            .to_string(),
            "this firmware is built for promicro_nrf52840; the board is holyiot_nrf52840_usb"
        );
    }

    #[test]
    fn a_family_of_one_board_is_used_without_asking() {
        let nordic = board::Which::Family(crate::protocol::Loader::Nordic);
        let choice = board_choice(&nordic, None).unwrap();
        assert!(matches!(&choice, BoardChoice::Use(b) if *b == HOLYIOT));
    }

    #[test]
    fn a_family_without_board_is_asked_or_refused() {
        let choice = board_choice(&adafruit_family(), None).unwrap();
        assert!(
            matches!(&choice, BoardChoice::Ask(boards) if *boards == [PRO_MICRO.clone(), SUPER52840.clone()])
        );
        let choice = board_choice(&adafruit_family(), Some(&SUPER52840)).unwrap();
        assert!(matches!(&choice, BoardChoice::Use(b) if *b == SUPER52840));
        let err = board_choice(&adafruit_family(), Some(&HOLYIOT))
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("promicro_nrf52840") && err.contains("super52840"),
            "{err}"
        );
    }

    #[test]
    fn a_board_not_asked_about_is_refused_with_the_name_shops_use() {
        let err = ask_board("AA", &[PRO_MICRO.clone(), SUPER52840.clone()], true)
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "the board may be promicro_nrf52840 (also sold as SuperMini) or super52840; say which \
             with --board"
        );
    }

    #[test]
    fn an_unknown_board_needs_board() {
        let err = board_choice(&board::Which::Unknown, None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("--board"), "{err}");
        let choice = board_choice(&board::Which::Unknown, Some(&HOLYIOT)).unwrap();
        assert!(matches!(&choice, BoardChoice::Use(b) if *b == HOLYIOT));
    }

    #[test]
    fn an_installer_with_bootloader_or_board_is_refused() {
        let file =
            std::env::temp_dir().join(format!("spare-dongle-installer-{}.uf2", std::process::id()));
        std::fs::write(
            &file,
            crate::uf2::testing::block(0x1000, &[1; 256], crate::uf2::NRF52840_FAMILY),
        )
        .unwrap();
        let no_images = || -> Result<Option<&'static images::Images>> {
            panic!("an installer needs no carried images")
        };
        let bootloader = flash_from(
            no_images,
            Some(&file),
            true,
            None,
            Some("no-such-board"),
            true,
        )
        .unwrap_err()
        .to_string();
        let board = flash_from(
            no_images,
            Some(&file),
            false,
            Some(HOLYIOT.clone()),
            Some("no-such-board"),
            true,
        )
        .unwrap_err()
        .to_string();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            bootloader,
            "converting installs SpareDongle's bootloader itself; run it without --bootloader"
        );
        assert_eq!(
            board,
            "converting is for the HOLYIOT; run it without --board"
        );
    }

    #[test]
    fn a_build_without_images_says_so_before_looking_for_a_board() {
        let err = flash_from(|| Ok(None), None, false, None, Some("no-such-board"), true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("carries no images"), "{err}");
    }

    #[test]
    fn the_printer_writes_each_step_as_its_line() {
        let tag = "0.11.0-spare.1";
        let mut printer = Printer::new(Vec::new());
        for step in [
            Step::Found,
            Step::InstallingBootloader { tag: tag.into() },
            Step::Erasing,
            Step::Uploading {
                done: 0,
                total: 100,
            },
            Step::Uploading {
                done: 1,
                total: 100,
            },
            Step::Uploading {
                done: 1,
                total: 100,
            },
            Step::Uploading {
                done: 100,
                total: 100,
            },
            Step::UploadDone,
            Step::BootloaderInstalled { tag: tag.into() },
            Step::Erasing,
            Step::Uploading {
                done: 50,
                total: 100,
            },
            Step::UploadingAgain,
            Step::DriveSettling,
            Step::Erasing,
            Step::Uploading {
                done: 100,
                total: 100,
            },
            Step::UploadDone,
            Step::Converting,
        ] {
            printer.step(step).unwrap();
        }
        assert_eq!(
            String::from_utf8(printer.out).unwrap(),
            "installing bootloader 0.11.0-spare.1\n\
             \ruploading   0%\ruploading   1%\ruploading 100%\n\
             bootloader 0.11.0-spare.1 installed; flashing the firmware\n\
             \ruploading  50%the bootloader restarted while it erased; uploading again\n\
             \ruploading 100%\n\
             converting; keep the board plugged in\n"
        );
    }

    #[test]
    fn the_pairing_row_names_the_picked_device() {
        assert_eq!(
            window_state(&PairingWindow::Picked {
                name: Some("MX Keys".into()),
                closes_in: Duration::from_secs(42),
            }),
            "open, closes in 42 s, pairing MX Keys"
        );
    }

    #[test]
    fn the_pairing_row_puts_the_seconds_left_before_the_device_heard_alone() {
        assert_eq!(
            window_state(&counting_down(3)),
            "open, closes in 42 s, MX Master 3S pairs in 3 s unless another device is heard"
        );
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    /// The lines `status` prints for a dongle whose shown slots are all `s`'s own.
    fn lines(s: &Status) -> Vec<String> {
        status_lines(s, &running(), std::slice::from_ref(&s.device))
    }

    #[test]
    fn a_bluetooth_status_shows_no_channel_or_signal() {
        let mut s = status_of(Protocol::Bluetooth);
        held(&mut s.device).signal = None;
        let lines = lines(&s);
        let link = lines.iter().find(|l| l.starts_with("link")).unwrap();
        assert!(link.ends_with("not connected"), "{link}");
        assert!(!lines.iter().any(|l| l.starts_with("signal")));
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("protocol") && l.ends_with("Bluetooth"))
        );
    }

    #[test]
    fn a_connected_bluetooth_keyboard_shows_its_signal_and_last_packet() {
        let mut s = status_of(Protocol::Bluetooth);
        s.slots[0].connected = true;
        held(&mut s.device).signal = Some(-58);
        held(&mut s.device).last_packet_ms = Some(400);
        let lines = lines(&s);
        let signal = lines.iter().find(|l| l.starts_with("signal")).unwrap();
        assert!(
            signal.ends_with(" -58 dBm, last packet 400 ms ago"),
            "{signal}"
        );
        let link = lines.iter().find(|l| l.starts_with("link")).unwrap();
        assert!(!link.contains("channel"), "{link}");
    }

    #[test]
    fn a_nuphy_status_with_no_reading_shows_no_signal_level() {
        let mut s = status_of(Protocol::Nuphy);
        held(&mut s.device).signal = None;
        held(&mut s.device).last_packet_ms = None;
        let lines = lines(&s);
        let signal = lines.iter().find(|l| l.starts_with("signal")).unwrap();
        assert!(signal.ends_with(" no packet since boot"), "{signal}");
        assert!(!signal.contains("dBm"), "{signal}");
    }

    #[test]
    fn a_radio_that_failed_to_start_is_reported_in_any_protocol() {
        for protocol in Protocol::ALL {
            let mut s = status_of(protocol);
            s.radio_failed = true;
            let lines = lines(&s);
            let link = lines.iter().find(|l| l.starts_with("link")).unwrap();
            assert_eq!(link, "link      the radio failed to start", "{protocol:?}");
        }
    }

    #[test]
    fn a_device_not_connected_shows_no_latency() {
        let s = status_of(Protocol::Bluetooth);
        assert!(s.device.held.as_ref().is_some_and(|d| d.latency.is_some()));
        let lines = lines(&s);
        assert!(
            lines.iter().any(|l| l.contains("not connected")),
            "{lines:#?}"
        );
        assert!(
            !lines.iter().any(|l| l.starts_with("latency")),
            "{lines:#?}"
        );
    }

    #[test]
    fn a_device_that_asked_nothing_says_so() {
        let mut s = mouse_status();
        if let Some(link) = &mut held(&mut s.device).link {
            link.asked = None;
        }
        let lines = status_lines(&s, &running(), std::slice::from_ref(&s.device));
        assert!(
            lines.contains(&"asked     nothing".to_string()),
            "{lines:#?}"
        );
    }

    #[test]
    fn a_bolt_device_is_marked_after_its_name() {
        let mut s = mouse_status();
        held(&mut s.device).pairing = Some(Pairing {
            secure: Some(true),
            passkey: true,
            bolt: true,
        });
        let lines = status_lines(&s, &running(), std::slice::from_ref(&s.device));
        assert!(
            lines.contains(&"mouse     MX Master 3S · Bolt, connected".to_string()),
            "{lines:#?}"
        );
    }

    /// A Unifying dongle with an MX Keys in slot 0 and a K780 in slot 4, answering each slot's
    /// status as the slot asked.
    fn two_unifying_keyboards() -> Device<Fake> {
        Device::numbered_from(
            Fake::new(|req| {
                assert_eq!(req[0], Command::Status as u8);
                let slot = req[6];
                let reply = crate::protocol::testing::edit(
                    &crate::protocol::testing::status_running(Protocol::Unifying as u8),
                    |w| {
                        w.slot_count = 6;
                        w.slots = [diagwire::Slot {
                            kind: DeviceKind::Keyboard as u8,
                            stored: false,
                            ready: false,
                            used_last: false,
                        }; 6];
                        for n in [0, 4] {
                            w.slots[n].stored = true;
                            w.slots[n].ready = true;
                        }
                        w.slot = slot;
                        if slot == 4 {
                            w.keyboard_id[..2].copy_from_slice(&[0x40, 0x1b]);
                            w.keyboard_serial = [0x11, 0x22, 0x33, 0x44];
                            w.name = [0; diagwire::NAME_MAX];
                            w.name[..4].copy_from_slice(b"K780");
                        }
                    },
                );
                parts(req[0], req[1], &reply)
            }),
            0,
        )
    }

    #[test]
    fn each_unifying_keyboard_shows_its_own_serial_and_wpid() {
        let mut dev = two_unifying_keyboards();
        let s = dev.status().unwrap();
        let lines = status_lines(&s, &running(), &dev.shown(&s).unwrap());
        let keyboards: Vec<_> = lines.iter().filter(|l| l.starts_with("keyboard")).collect();
        assert_eq!(
            keyboards,
            [
                "keyboard  MX Keys, serial b8bcd5b3, WPID 7015, connected",
                "keyboard  K780, serial 11223344, WPID 401b, connected",
            ]
        );
    }

    #[test]
    fn a_bluetooth_status_has_a_section_for_each_shown_slot() {
        let s = mouse_status();
        let keyboard = SlotStatus {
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
        };
        assert_eq!(
            status_lines(&s, &running(), &[keyboard, s.device.clone()]),
            [
                "board     promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1",
                "firmware  0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021",
                "protocol  Bluetooth",
                "link      connected",
                "pairing   closed",
                "usb       live",
                "uptime    50d 02:25:19, reset by pin",
                "counters  dropped 2 usb-retries 5 merges 6",
                "history   1440 minutes, 512 events held",
                "",
                "keyboard  MX Keys, not connected",
                "counters  packets 10",
                "",
                "mouse     MX Master 3S, connected",
                "signal    -60 dBm, last packet 250 ms ago",
                "security  secure, no passkey",
                "params    7.5 ms, latency 44, timeout 2.16 s, 1M",
                "asked     7.5–11.25 ms, latency 44, timeout 2.16 s",
                "counters  packets 2000",
                "latency   no report yet",
            ]
        );
    }

    #[test]
    fn a_slot_with_nothing_paired_says_so() {
        let mut s = status_of(Protocol::Bluetooth);
        s.slots[0].stored = false;
        s.device.held = None;
        let lines = lines(&s);
        assert!(
            lines.contains(&"keyboard  not paired".to_string()),
            "{lines:#?}"
        );
    }

    #[test]
    fn a_slot_holding_no_device_shows_nothing_of_one() {
        let payload = crate::protocol::testing::edited("status-slot1.hex", |w| {
            w.slots[1].stored = false;
            w.slots[1].ready = false;
            w.battery.level = 80;
        });
        let s = crate::protocol::read_status(&payload).unwrap().unwrap();
        let lines = lines(&s);
        let section = lines.split(String::is_empty).next_back().unwrap();
        assert_eq!(section, ["mouse     not paired"]);
    }

    #[test]
    fn reads_auto_or_three_channels() {
        assert_eq!(parse_channels(&strings(&["auto"])).unwrap(), None);
        assert_eq!(
            parse_channels(&strings(&["62", "52", "44"])).unwrap(),
            Some([62, 52, 44])
        );
        assert!(parse_channels(&strings(&["62", "52"])).is_err());
        assert!(parse_channels(&strings(&["62", "52", "x"])).is_err());
        assert!(parse_channels(&strings(&["62", "52", "300"])).is_err());
        assert!(parse_channels(&strings(&["auto", "52", "44"])).is_err());
    }

    #[test]
    fn noise_labels_the_channels_a_move_can_reach() {
        let s = status_of(Protocol::Nuphy);
        let noise = [16, 17].map(|channel| NoiseChannel {
            channel,
            loudest: -100,
            average: -100,
        });
        assert_eq!(
            noise_lines(&noise, &s),
            [
                " 16  wifi 1, move target  -100 dBm  avg -100  ",
                " 17  wifi 1               -100 dBm  avg -100  ",
            ]
        );
    }

    #[test]
    fn moves_list_each_channel_with_its_counted_share_and_spread() {
        let mut s = status_of(Protocol::Nuphy);
        s.channel = 41;
        let w =
            crate::protocol::decode_watch(&crate::protocol::testing::fixture("watch.hex")).unwrap();
        assert_eq!(
            moves_lines(&w, &s),
            [
                "noise at -75 dBm or louder counts; next move in 30 s at the earliest",
                "                      readings  counted    <-85    -85    -75    -65    -55    -45",
                "  2  wifi 1, ble adv        60    0.00%  100.0%   0.0%   0.0%   0.0%   0.0%   0.0%",
                " 41  wifi 6, current      1236    2.91%   80.9%  16.2%   2.4%   0.4%   0.0%   0.1%",
                " 62  wifi 11                30    0.00%   33.3%  66.7%   0.0%   0.0%   0.0%   0.0%  too few readings to move to",
            ]
        );
    }

    #[test]
    fn moves_mark_the_home_they_report_as_current() {
        let mut s = status_of(Protocol::Nuphy);
        s.channel = 2;
        let w =
            crate::protocol::decode_watch(&crate::protocol::testing::fixture("watch.hex")).unwrap();
        let lines = moves_lines(&w, &s);
        assert!(lines[2].starts_with("  2  wifi 1, ble adv "), "{lines:?}");
        assert!(lines[3].starts_with(" 41  wifi 6, current "), "{lines:?}");
    }

    #[test]
    fn moves_without_a_keyboard_packet_count_nothing() {
        let s = status_of(Protocol::Nuphy);
        let w = Watch {
            home: None,
            threshold: None,
            paused: false,
            hold_left_ms: 0,
            channels: Vec::new(),
        };
        assert_eq!(
            moves_lines(&w, &s)[0],
            "no device link, so the dongle makes no moves"
        );
        let w = Watch {
            home: Some(41),
            ..w
        };
        assert_eq!(
            moves_lines(&w, &s)[0],
            "no recent packet, so no noise counts"
        );
    }

    fn dongle_refusing_with(command: Command, code: u8) -> Device<Fake> {
        Device::numbered_from(
            Fake::new(move |req| {
                assert_eq!(req[0], command as u8);
                vec![error_part(req[0], req[1], code)]
            }),
            0,
        )
    }

    #[test]
    fn forgetting_a_place_outside_the_list_sends_nothing() {
        let mut dev = devices_dev(crate::protocol::testing::fixture("devices.hex"));
        for place in [0, 3] {
            let err = forget(&mut dev, Protocol::Bluetooth, place, true)
                .unwrap_err()
                .to_string();
            assert_eq!(
                err,
                format!(
                    "there is no device {place}; `spare-dongle devices` numbers those stored in Bluetooth"
                )
            );
        }
    }

    #[test]
    fn forgetting_sends_the_address_of_the_keyboard_at_that_place() {
        let list = crate::protocol::testing::fixture("devices.hex");
        let sent = std::rc::Rc::new(std::cell::Cell::new(None));
        let seen = sent.clone();
        let mut dev = Device::numbered_from(
            Fake::new(move |req| {
                if req[0] == Command::Devices as u8 {
                    return parts(req[0], req[1], &list);
                }
                seen.set(Some((req[0], <[u8; 7]>::try_from(&req[6..13]).unwrap())));
                parts(req[0], req[1], &[])
            }),
            0,
        );
        forget(&mut dev, Protocol::Bluetooth, 2, true).unwrap();
        assert_eq!(
            sent.get(),
            Some((
                Command::Forget as u8,
                [1, 0x5a, 0x3c, 0x11, 0xe0, 0xf2, 0xc8]
            ))
        );
    }

    #[test]
    fn a_status_shows_the_passkey_a_keyboard_waits_for() {
        let mut s = status_of(Protocol::Bluetooth);
        s.pairing_window = awaited(42, Some("MX Keys"));
        assert!(
            lines(&s)
                .contains(&"pairing   open, MX Keys waits for the passkey: 000042".to_string()),
            "{:#?}",
            lines(&s)
        );
    }

    #[test]
    fn a_status_shows_the_clicks_a_mouse_waits_for() {
        let mut s = status_of(Protocol::Bluetooth);
        s.pairing_window = clicked(623, Some("MX Master"));
        let want = "pairing   open, MX Master waits for the passkey: \
                    right, left, left, right, right, left, right, right, right, right";
        assert!(lines(&s).contains(&want.to_string()), "{:#?}", lines(&s));
    }

    fn event_record(kind: diagwire::EventType, c: u8) -> diagwire::Event {
        diagwire::Event {
            r#type: kind as u8,
            c,
            ..Default::default()
        }
    }

    const PICKING: PairingWindow = PairingWindow::Picking {
        closes_in: Duration::from_secs(42),
        sole: None,
    };

    const OPEN: PairingWindow = PairingWindow::Open {
        closes_in: Duration::from_secs(30),
    };

    fn counting_down(left_s: u64) -> PairingWindow {
        PairingWindow::Picking {
            closes_in: Duration::from_secs(42),
            sole: Some(SoleCountdown {
                name: Some("MX Master 3S".into()),
                left: Duration::from_secs(left_s),
            }),
        }
    }

    fn no_picks() -> std::sync::mpsc::Receiver<String> {
        std::sync::mpsc::channel().1
    }

    /// A Bluetooth dongle answering status with each window in turn, keeping the last, and
    /// holding `events` from index 600 on.
    fn pairing_dongle(
        windows: Vec<(PairingWindow, u32)>,
        events: Vec<diagwire::Event>,
    ) -> Device<Fake> {
        pairing_dongle_hearing(
            windows,
            events,
            crate::protocol::testing::fixture("heard.hex"),
        )
    }

    fn pairing_dongle_hearing(
        windows: Vec<(PairingWindow, u32)>,
        events: Vec<diagwire::Event>,
        heard: Vec<u8>,
    ) -> Device<Fake> {
        let mut windows = std::collections::VecDeque::from(windows);
        Device::numbered_from(
            Fake::new(move |req| {
                let payload = match req[0] {
                    c if c == Command::Status as u8 => {
                        let (window, total) = if windows.len() > 1 {
                            windows.pop_front().unwrap()
                        } else {
                            windows[0].clone()
                        };
                        status_with_window(Protocol::Bluetooth, window, total)
                    }
                    c if c == Command::Events as u8 => {
                        crate::protocol::testing::events_page(600, &events)
                    }
                    c if c == Command::Heard as u8 => heard.clone(),
                    _ => vec![0],
                };
                parts(req[0], req[1], &payload)
            }),
            0,
        )
    }

    #[test]
    fn following_pairing_shows_the_passkey_once_then_the_pairing() {
        let mut dev = pairing_dongle(
            vec![
                (OPEN, 600),
                (awaited(42, None), 601),
                (awaited(42, None), 601),
                (PairingWindow::Closed, 602),
            ],
            vec![
                event_record(diagwire::EventType::BtPasskeyAwaited, 0),
                event_record(diagwire::EventType::BtPaired, 1),
            ],
        );
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            false,
            false,
            &no_picks(),
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{out}");
        assert_eq!(lines[0], "type 000042 on the keyboard and press enter");
        assert!(lines[1].starts_with("paired keyboard"), "{out}");
        assert!(lines[1].ends_with("with a passkey"), "{out}");
    }

    #[test]
    fn a_typed_number_picks_a_device_from_the_list() {
        let mut dev = pairing_dongle(
            vec![(PICKING, 600), (PICKING, 600), (PairingWindow::Closed, 600)],
            Vec::new(),
        );
        let (typed, picks) = std::sync::mpsc::channel();
        typed.send("1".to_string()).unwrap();
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            false,
            false,
            &picks,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines[..4],
            [
                "devices in pairing mode, type a number to pick one:",
                "1  mouse     MX Master 3S · Bolt  -60 dBm",
                "2  keyboard  MX Keys              -80 dBm",
                "pairing MX Master 3S",
            ],
            "{out}"
        );
        assert_eq!(out.matches("1  mouse").count(), 1, "{out}");
    }

    #[test]
    fn the_dongles_count_down_shows_under_the_only_device_until_it_picks() {
        let mut dev = pairing_dongle_hearing(
            vec![
                (counting_down(4), 600),
                (counting_down(3), 600),
                (
                    PairingWindow::Picked {
                        name: Some("MX Master 3S".into()),
                        closes_in: Duration::from_secs(40),
                    },
                    600,
                ),
                (PairingWindow::Closed, 600),
            ],
            Vec::new(),
            crate::protocol::testing::one_heard(),
        );
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            false,
            false,
            &no_picks(),
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines,
            [
                "devices in pairing mode, type a number to pick one:",
                "1  mouse  MX Master 3S · Bolt  -60 dBm",
                "MX Master 3S pairs in 4 s unless another device is heard",
                "MX Master 3S pairs in 3 s unless another device is heard",
                "pairing MX Master 3S",
                "pairing closed with no device paired",
            ],
            "{out}"
        );
    }

    #[test]
    fn following_pairing_says_when_it_closes_with_nothing_paired() {
        let mut dev = pairing_dongle(vec![(OPEN, 600), (PairingWindow::Closed, 600)], Vec::new());
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            false,
            false,
            &no_picks(),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "pairing closed with no device paired\n"
        );
    }

    #[test]
    fn a_highlighted_clicked_passkey_counts_the_clicks_in_place() {
        let at = |entered| (clicked_entered(623, None, entered), 600);
        let mut dev = pairing_dongle(
            vec![at(0), at(3), at(3), at(10), (PairingWindow::Closed, 600)],
            Vec::new(),
        );
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            true,
            true,
            &no_picks(),
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert_eq!(out.matches("\r3 of 10 clicks").count(), 1, "{out:?}");
        assert!(
            out.contains("\r10 of 10 clicks, now both buttons together\x1b[K\n"),
            "{out:?}"
        );
        assert!(
            out.ends_with("pairing closed with no device paired\n"),
            "{out:?}"
        );
    }

    #[test]
    fn a_plain_clicked_passkey_leaves_out_the_count() {
        let mut dev = pairing_dongle(
            vec![(clicked(623, None), 600), (PairingWindow::Closed, 600)],
            Vec::new(),
        );
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            false,
            false,
            &no_picks(),
        )
        .unwrap();
        assert!(!String::from_utf8(out).unwrap().contains("clicks"));
    }

    #[test]
    fn a_highlighted_passkey_keeps_its_digits_and_the_words_around_it() {
        let mut dev = pairing_dongle(
            vec![(awaited(123_456, None), 600), (PairingWindow::Closed, 600)],
            Vec::new(),
        );
        let mut out = Vec::new();
        follow_pairing(
            &mut dev,
            600,
            Duration::ZERO,
            &mut out,
            true,
            true,
            &no_picks(),
        )
        .unwrap();
        let first = String::from_utf8(out)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .to_string();
        assert!(first.starts_with("type \x1b["), "{first:?}");
        assert!(first.contains("123456"), "{first:?}");
        assert!(
            first.ends_with(" on the keyboard and press enter"),
            "{first:?}"
        );
    }

    #[test]
    fn forcing_sends_the_channels_to_the_dongle() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = sent.clone();
        let mut dev = Device::numbered_from(
            Fake::new(move |req| {
                log.borrow_mut().push(req[..6].to_vec());
                parts(req[0], req[1], &[])
            }),
            0,
        );
        channels(&mut dev, Some([62, 52, 44])).unwrap();
        assert_eq!(
            *sent.borrow(),
            [vec![Command::ForceChannels as u8, 1, 62, 52, 44, 0]]
        );
    }

    #[test]
    fn refused_channels_name_the_rule() {
        let err = channels(
            &mut dongle_refusing_with(Command::ForceChannels, 3),
            Some([62, 50, 44]),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("pairing channel"), "{err}");
    }

    #[test]
    fn a_failed_save_says_nothing_changed() {
        let err = channels(&mut dongle_refusing_with(Command::ForceChannels, 4), None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("nothing changed"), "{err}");
    }

    #[test]
    fn a_move_sends_the_channel_and_reads_where_the_link_was() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = sent.clone();
        let mut dev = Device::numbered_from(
            Fake::new(move |req| {
                log.borrow_mut().push(req[..6].to_vec());
                parts(req[0], req[1], &[62])
            }),
            0,
        );
        assert_eq!(dev.move_to(5).unwrap(), 62);
        assert_eq!(*sent.borrow(), [vec![Command::Move as u8, 1, 5, 0, 0, 0]]);
    }

    #[test]
    fn a_refused_channel_names_the_keyboards_channels() {
        let unifying = status_of(Protocol::Unifying);
        let err = move_link(&mut dongle_refusing_with(Command::Move, 3), &unifying, 6)
            .unwrap_err()
            .to_string();
        assert!(
            err.ends_with(
                "the dongle does not move to that channel: give one of 5 8 17 35 41 44 62 65 71 74"
            ),
            "{err}"
        );
        let nuphy = status_of(Protocol::Nuphy);
        let err = move_link(&mut dongle_refusing_with(Command::Move, 3), &nuphy, 6)
            .unwrap_err()
            .to_string();
        assert!(
            err.ends_with("give one of 16 22 26 30 34 44 48 58 72 78"),
            "{err}"
        );
    }

    #[test]
    fn a_refused_move_says_what_it_needs() {
        let err = move_link(
            &mut dongle_refusing_with(Command::Move, 6),
            &status_of(Protocol::Unifying),
            5,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("pairing closed"), "{err}");
    }

    #[test]
    fn a_move_refused_for_a_held_key_says_so() {
        let err = move_link(
            &mut dongle_refusing_with(Command::Move, 7),
            &status_of(Protocol::Nuphy),
            44,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("release every key and button"), "{err}");
    }

    #[test]
    fn a_bad_file_stops_before_any_board_is_looked_for() {
        let path =
            std::env::temp_dir().join(format!("spare-dongle-not-uf2-{}.bin", std::process::id()));
        std::fs::write(&path, [0u8; 100]).unwrap();
        let err = flash(Some(&path), false, None, Some("no-such-board"), true).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(format!("{err:#}").contains("UF2"), "{err:#}");
    }

    #[test]
    fn nuphy_only_commands_name_the_running_protocol() {
        assert!(require_nuphy(&status_of(Protocol::Nuphy), "forced channels").is_ok());
        let err = require_nuphy(&status_of(Protocol::Unifying), "forced channels")
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "only NuPhy mode has forced channels; the dongle runs Unifying (spare-dongle protocol nuphy switches it)"
        );
    }

    #[test]
    fn prints_an_unpaired_nuphy_link_without_a_channel() {
        let mut s = unpaired(Protocol::Nuphy);
        s.channel = 2;
        assert_eq!(lines(&s)[4], "link      not paired");
    }

    #[test]
    fn prints_the_signal_of_a_device_not_connected_as_of_a_connected_one() {
        let mut s = status_of(Protocol::Nuphy);
        s.slots[0].connected = false;
        held(&mut s.device).signal = Some(-85);
        held(&mut s.device).last_packet_ms = Some(45_000);
        let lines = lines(&s);
        assert!(
            lines.contains(&"signal    -85 dBm, last packet 45 s ago".to_string()),
            "{lines:#?}"
        );
    }

    #[test]
    fn prints_no_signal_or_counters_for_a_slot_with_nothing_paired() {
        let lines = lines(&unpaired(Protocol::Nuphy));
        assert!(!lines.iter().any(|l| l.starts_with("signal")), "{lines:#?}");
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("counters")).count(),
            1,
            "{lines:#?}"
        );
    }

    #[test]
    fn prints_a_keyboard_pairing_on_the_pairing_row() {
        let mut s = status_of(Protocol::Nuphy);
        s.pairing_window = PairingWindow::Pairing;
        assert_eq!(
            lines(&s)[5],
            "pairing   a device is pairing, offers channels 62 52 44, set by hand"
        );
    }

    #[test]
    fn prints_a_nuphy_status() {
        let s = opened(status_of(Protocol::Nuphy));
        assert_eq!(
            lines(&s),
            [
                "board     promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1",
                "firmware  0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021",
                "protocol  NuPhy",
                "security  no protection",
                "link      connected on channel 26 (paired 26 30 34)",
                "pairing   open, closes in 30 s, offers channels 62 52 44, set by hand",
                "usb       live",
                "uptime    50d 02:25:19, reset by pin",
                "counters  invalid 1 dropped 2 usb-retries 5 merges 6 surveys 7",
                "history   1440 minutes, 512 events held",
                "",
                "keyboard  MX Keys, ID 7015a329, connected",
                "signal    -71 dBm, last packet 12 ms ago",
                "battery   85%, charging",
                "counters  packets 1000 losses 4 gaps 8",
                "latency   0.9 ms average, 4.2 ms max",
            ]
        );
    }

    #[test]
    fn prints_closed_pairing_in_a_nuphy_status() {
        let mut s = status_of(Protocol::Nuphy);
        s.pairing_window = PairingWindow::Closed;
        assert!(
            lines(&s)
                .contains(&"pairing   closed, offers channels 62 52 44, set by hand".to_string())
        );
    }

    #[test]
    fn prints_a_unifying_status() {
        let s = opened(status_of(Protocol::Unifying));
        assert_eq!(
            lines(&s),
            [
                "board     promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1",
                "firmware  0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021",
                "protocol  Unifying",
                "security  weak at any time",
                "link      connected on channel 62",
                "pairing   open, closes in 30 s",
                "usb       live",
                "uptime    50d 02:25:19, reset by pin",
                "counters  invalid 1 dropped 2 usb-retries 5 merges 6",
                "history   1440 minutes, 512 events held",
                "",
                "keyboard  MX Keys, serial b8bcd5b3, WPID 7015, connected",
                "signal    -71 dBm, last packet 12 ms ago",
                "battery   85%, charging",
                "counters  packets 1000",
                "latency   0.9 ms average, 4.2 ms max",
            ]
        );
    }

    #[test]
    fn a_unifying_status_with_nothing_paired_says_no_device_is_paired() {
        let lines = lines(&unpaired(Protocol::Unifying));
        assert!(
            lines.contains(&"device    not paired".to_string()),
            "{lines:#?}"
        );
        assert_eq!(lines[4], "link      not paired");
    }

    #[test]
    fn a_nuphy_keyboard_line_holds_what_is_known_of_the_keyboard() {
        let id = [0x70, 0x15, 0xa3, 0x29];
        for (id, name, line) in [
            (Some(id), None, "keyboard  unnamed, ID 7015a329, connected"),
            (
                None,
                Some("NuPhy Air75 V2"),
                "keyboard  NuPhy Air75 V2, connected",
            ),
            (None, None, "keyboard  unnamed, connected"),
        ] {
            let mut s = status_of(Protocol::Nuphy);
            nuphy(&mut s).keyboard_id = id;
            held(&mut s.device).name = name.map(String::from);
            let lines = lines(&s);
            assert!(lines.contains(&line.to_string()), "{lines:#?}");
        }
    }

    #[test]
    fn a_unifying_device_line_is_labeled_with_its_type() {
        for (kind, line) in [
            (
                2,
                "mouse     MX Keys, serial b8bcd5b3, WPID 7015, connected",
            ),
            (
                4,
                "presenter MX Keys, serial b8bcd5b3, WPID 7015, connected",
            ),
            (
                0x7f,
                "device    MX Keys, serial b8bcd5b3, WPID 7015, type 0x7f, connected",
            ),
        ] {
            let mut s = status_of(Protocol::Unifying);
            unifying(&mut s).kind = kind;
            let lines = lines(&s);
            assert!(lines.contains(&line.to_string()), "{lines:#?}");
        }
    }

    #[test]
    fn a_keyboard_without_a_name_prints_as_unnamed() {
        let mut s = status_of(Protocol::Unifying);
        held(&mut s.device).name = None;
        assert!(
            lines(&s)
                .contains(&"keyboard  unnamed, serial b8bcd5b3, WPID 7015, connected".to_string())
        );
    }

    fn minute() -> Minute {
        Minute {
            invalid: Some(1),
            dropped: 0,
            usb_retries: 5,
            noise: None,
            device: SlotMinute {
                packets: 120,
                gaps: Some(4),
                link_losses: Some(3),
                rssi: None,
                latency_max: None,
            },
        }
    }

    fn mouse_minute() -> SlotMinute {
        SlotMinute {
            packets: 30,
            gaps: None,
            link_losses: None,
            rssi: Some(crate::protocol::Rssi {
                min: -60,
                avg: -55,
                max: -50,
            }),
            latency_max: Some(4087),
        }
    }

    #[test]
    fn a_history_line_lists_the_link_wide_counters_then_the_one_keyboards() {
        let keyboard = Some("keyboard");
        assert_eq!(
            minute_line(Protocol::Nuphy, &minute(), keyboard),
            "invalid   1  dropped   0  usb-retries   5  keyboard: packets   120  losses   3  gaps   4  signal -  latency -  noise -"
        );
        assert_eq!(
            minute_line(Protocol::Unifying, &minute(), keyboard),
            "invalid   1  dropped   0  usb-retries   5  keyboard: packets   120  signal -  latency -  noise -"
        );
    }

    #[test]
    fn a_history_line_with_no_device_holds_what_the_devices_share() {
        assert_eq!(
            minute_line(Protocol::Bluetooth, &minute(), None),
            "dropped   0  usb-retries   5  noise -"
        );
    }

    #[test]
    fn a_devices_history_line_holds_only_its_own_figures() {
        assert_eq!(
            device_line(Protocol::Bluetooth, &mouse_minute()),
            "packets    30  signal -60/-55/-50  latency 408.7 ms"
        );
        assert_eq!(
            device_line(Protocol::Nuphy, &minute().device),
            "packets   120  losses   3  gaps   4  signal -  latency -"
        );
    }

    /// Answers a history request with two minutes, the asked slot's number as each one's packets.
    fn history_dev() -> Device<Fake> {
        Device::numbered_from(
            Fake::new(|req| {
                assert_eq!(req[0], Command::History as u8);
                let from = u32::from_le_bytes(req[2..6].try_into().unwrap());
                let page = crate::protocol::testing::minutes_page(
                    from,
                    (1442 - from) as usize,
                    u16::from(req[6]),
                );
                parts(req[0], req[1], &page)
            }),
            0,
        )
    }

    fn devices_dev(list: Vec<u8>) -> Device<Fake> {
        Device::numbered_from(
            Fake::new(move |req| {
                assert_eq!(req[0], Command::Devices as u8);
                parts(req[0], req[1], &list)
            }),
            0,
        )
    }

    fn history_status() -> Status {
        let mut s = mouse_status();
        s.device.slot = 0;
        s.minute_next = 1442;
        s.minute_oldest = 0;
        s
    }

    #[test]
    fn a_bluetooth_history_with_no_device_asked_shows_no_devices() {
        let row = "dropped   0  usb-retries   0  noise -";
        assert_eq!(
            shared_rows(&mut history_dev(), &history_status(), 2).unwrap(),
            [(1440, row.to_string()), (1441, row.to_string())]
        );
    }

    #[test]
    fn an_empty_unifying_dongles_history_names_no_keyboard() {
        let s = Status {
            minute_next: history_status().minute_next,
            ..unpaired(Protocol::Unifying)
        };
        let rows = shared_rows(&mut history_dev(), &s, 1).unwrap();
        assert!(rows[0].1.contains("  device: packets "), "{rows:?}");
    }

    #[test]
    fn a_devices_history_reads_its_slots_minutes() {
        let row = "packets     1  signal -  latency -";
        assert_eq!(
            device_rows(&mut history_dev(), &history_status(), 1, 2).unwrap(),
            [(1440, row.to_string()), (1441, row.to_string())]
        );
    }

    #[test]
    fn a_devices_history_is_titled_with_it_and_found_in_its_slot() {
        let mut dev = devices_dev(crate::protocol::testing::fixture("devices.hex"));
        assert_eq!(
            history_slot(&mut dev, Protocol::Bluetooth, 2).unwrap(),
            ("mouse  MX Master 3S · Bolt".to_string(), 1)
        );
    }

    #[test]
    fn the_history_of_a_place_outside_the_list_is_refused() {
        let mut dev = devices_dev(crate::protocol::testing::fixture("devices.hex"));
        assert_eq!(
            history_slot(&mut dev, Protocol::Bluetooth, 3)
                .unwrap_err()
                .to_string(),
            "there is no device 3; `spare-dongle devices` numbers those stored in Bluetooth"
        );
    }

    #[test]
    fn the_history_of_a_bluetooth_device_not_connected_is_refused() {
        let list = crate::protocol::testing::devices_edited(|d| d[1].slot = diagwire::NO_SLOT);
        assert_eq!(
            history_slot(&mut devices_dev(list), Protocol::Bluetooth, 2)
                .unwrap_err()
                .to_string(),
            "MX Master 3S · Bolt is not connected, and the dongle holds a history only for a device that is"
        );
    }

    fn unifying_keyboards(slots: [u8; 2]) -> Vec<u8> {
        crate::protocol::testing::devices_edited(|d| {
            for (device, (slot, name)) in
                d.iter_mut().zip(slots.into_iter().zip(["MX Keys", "K780"]))
            {
                device.kind = DeviceKind::Keyboard as u8;
                device.pairing = 0;
                device.slot = slot;
                device.name = [0; diagwire::NAME_MAX];
                device.name[..name.len()].copy_from_slice(name.as_bytes());
            }
        })
    }

    #[test]
    fn a_unifying_keyboards_history_is_in_its_own_slot() {
        let mut dev = devices_dev(unifying_keyboards([0, 4]));
        assert_eq!(
            history_slot(&mut dev, Protocol::Unifying, 2).unwrap(),
            ("keyboard  K780".to_string(), 4)
        );
    }

    #[test]
    fn a_sleeping_unifying_keyboards_history_reads_its_own_slot() {
        let mut s = crate::protocol::testing::six_unifying_keyboards();
        s.minute_next = 1442;
        s.minute_oldest = 0;
        s.slots[4].connected = false;
        let (title, slot) = history_slot(
            &mut devices_dev(unifying_keyboards([0, 4])),
            Protocol::Unifying,
            2,
        )
        .unwrap();
        assert_eq!(title, "keyboard  K780");
        let row = "packets     4  signal -  latency -";
        assert_eq!(
            device_rows(&mut history_dev(), &s, slot, 2).unwrap(),
            [(1440, row.to_string()), (1441, row.to_string())]
        );
    }

    #[test]
    fn a_unifying_history_with_no_device_asked_shows_the_first_stored_keyboard() {
        let mut s = crate::protocol::testing::six_unifying_keyboards();
        s.minute_next = 1442;
        s.minute_oldest = 0;
        s.slots[0].stored = false;
        s.slots[0].connected = false;
        let row = "invalid   0  dropped   0  usb-retries   0  keyboard: packets     1  signal -  latency -  noise -";
        assert_eq!(
            shared_rows(&mut history_dev(), &s, 2).unwrap(),
            [(1440, row.to_string()), (1441, row.to_string())]
        );
    }

    #[test]
    fn a_nuphy_keyboards_history_is_in_the_first_slot_though_it_reports_none() {
        let list = crate::protocol::testing::devices_edited(|d| d[0].slot = diagwire::NO_SLOT);
        assert_eq!(
            history_slot(&mut devices_dev(list), Protocol::Nuphy, 1).unwrap(),
            ("keyboard  MX Keys".to_string(), 0)
        );
    }
}
