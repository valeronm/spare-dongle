use std::io::Write;

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::Local;
use diagwire::{ADDR_LEN, CHANNEL_FIRST, CHANNEL_LAST, NUPHY_PAIRING_CHANNEL};

use crate::board::{self, State};
use crate::device::{self, Device, Refused, Transport};
use crate::format::{
    Flashing, Tone, action_question, channel_description, describe_event, flash_question, flashed,
    noise_level, wall_clock,
};
use crate::protocol::ProtocolInfo as _;
use crate::protocol::{
    Action, Counter, Detail, DeviceKind, ErrorCode, Loader, Minute, NOISE_BUCKETS, NoiseChannel,
    PairingWindow, Protocol, SlotMinute, SoleCountdown, Status, StoredDevice, Watch, ZephyrBoard,
    shown_slots,
};
use crate::{dfu, format, sdfu, style, uf2};
use diagclient::report::status_lines;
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
) -> Result<(Device<device::HidTransport>, Status)> {
    let (dev, s) = device::open(serial)?;
    require_nuphy(&s, what)?;
    Ok((dev, s))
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
    let outcomes: Vec<_> = dev
        .events_between(from_event, s.events_total)?
        .into_iter()
        .filter(|(_, e)| {
            matches!(
                e.detail,
                Ok(Detail::BtPaired { .. } | Detail::BtRefused { .. })
            )
        })
        .collect();
    if outcomes.is_empty() {
        writeln!(out, "{}", format::PAIRING_CLOSED_UNPAIRED)?;
        return Ok(());
    }
    let stored = stored_devices(dev, s.protocol())?;
    for (_, e) in outcomes {
        writeln!(out, "{}", describe_event(&e, &s, &stored))?;
    }
    Ok(())
}

pub fn devices<T: Transport>(dev: &mut Device<T>, s: &Status) -> Result<()> {
    for line in format::device_lines(&dev.devices(s.protocol())?, &s.slots) {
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
fn stored_at(list: &[StoredDevice], place: usize) -> Result<&StoredDevice> {
    format::device_at(list, place).with_context(|| {
        format!(
            "there is no device {place}; `{} devices` lists the {} stored",
            crate::TOOL,
            list.len()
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
    let list = dev.devices(protocol)?;
    let device = stored_at(&list, place)?;
    if confirm(&format::forget_question(device), yes)? {
        dev.forget(device)?;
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
    let name = board::name(&board::pick(board::find()?, serial)?)?;
    println!("{}", name.as_ref().map_or("", ZephyrBoard::as_str));
    Ok(())
}

pub fn boards() -> Result<()> {
    let named = board::pickable(board::find()?)
        .into_iter()
        .map(|b| {
            let (name, running) = board::described(&b)?;
            Ok(board::listing(&b.serial, name.as_ref(), &running))
        })
        .collect::<Result<Vec<_>>>()?;
    for line in named {
        println!("{line}");
    }
    Ok(())
}

pub fn protocol(serial: Option<&str>, set: Option<Protocol>) -> Result<()> {
    let (mut dev, before) = device::open(serial)?;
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
    let deadline = std::time::Instant::now() + RETURN_WAIT;
    let (mut dev, s) = loop {
        let seen = if let Ok(mut d) = device::open_unchecked(serial)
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
                Some(seen) => bail!("the dongle runs {}, not {}", seen.name(), want.name()),
                None => bail!("the dongle did not come back within {RETURN_WAIT:?}; replug it"),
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
fn minute_line(protocol: Protocol, m: &Minute, device: Option<DeviceKind>) -> String {
    counter_columns(protocol, |counter| m.get(counter))
        .into_iter()
        .chain(device.map(|kind| format!("{}: {}", kind.name(), device_line(protocol, &m.device))))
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
    let list = dev.devices(protocol)?;
    let device = stored_at(&list, place)?;
    let name = format::device_title(device);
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
    let device = s
        .slot(slot)
        .map(|slot| slot.kind)
        .filter(|_| protocol != Protocol::Bluetooth);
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
    for (_, e) in dev.events_between(from, s.events_total)? {
        let at = wall_clock(now, s.uptime_ms, e.time_ms);
        println!(
            "{}  {}",
            at.format("%Y-%m-%d %H:%M:%S%.3f"),
            describe_event(&e, s, &stored)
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
            Action::Reboot => "rebooting; the keyboard reconnects by itself",
            Action::Bootloader => "in the bootloader; flash it or replug it",
            Action::Clear => "cleared",
            Action::Reset => "erased; the dongle reboots as new",
        };
        println!("{done}");
    }
    Ok(())
}

const RETURN_WAIT: Duration = Duration::from_secs(10);
/// The Adafruit bootloader stops answering if its drive is read during an upload, and the host
/// scans the drive 1-2 s after the bootloader starts.
const BOOTLOADER_SETTLE: Duration = Duration::from_secs(3);

/// An image or a board that does not name its board passes.
fn check_board(runs: &board::Runs, release: Option<&uf2::Release>) -> Result<()> {
    if let (Some(board), Some(release)) = (runs.board(), release) {
        ensure!(
            *board == release.board,
            "this firmware is built for {}; the board is {board}",
            release.board
        );
    }
    Ok(())
}

fn check_fits(carried: u32, image: Loader) -> Result<()> {
    let under = board::loader_at(carried).map_or(String::new(), |l| {
        format!(" under {}", board::loader_name(l))
    });
    ensure!(
        carried == board::app_start(image),
        "this firmware is built for {} and starts at {:#x}; the board puts firmware at \
         {carried:#x}{under}",
        board::loader_name(image),
        board::app_start(image),
    );
    Ok(())
}

/// Checks `file` before any board is touched, then restarts the board into its bootloader if
/// needed, uploads, and waits for the firmware to report back.
pub fn flash(file: &Path, serial: Option<&str>, yes: bool) -> Result<()> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let image =
        uf2::image(&bytes).with_context(|| format!("{} is not usable firmware", file.display()))?;
    let board = board::pick(board::find()?, serial)?;
    let name = file.file_name().map_or_else(
        || file.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let flashing = Flashing {
        release: image.release(&name),
        build_id: image.build_id,
        file: &name,
    };
    let runs = board::runs_before_flash(&board)?;
    check_board(&runs, flashing.release.as_ref())?;
    if let Some(start) = runs.image_start() {
        check_fits(start, image.loader)?;
    }
    if !confirm(&flash_question(&board.serial, &runs, &flashing), yes)? {
        return Ok(());
    }
    let (loader, port) = board::into_bootloader(&board)?;
    check_fits(board::app_start(loader), image.loader)
        .context("the board stays in its bootloader until firmware built for it is flashed")?;
    let image = image.bytes;
    match loader {
        Loader::Adafruit => upload_adafruit(&board.serial, &port, &image).context(
            "the upload broke off; the board stays in its bootloader until it is unplugged and \
             plugged back in, then run flash again",
        ),
        Loader::Nordic => sdfu::upload(&mut open_bootloader(&port)?, &image, &mut show_progress())
            .context(
                "the upload broke off; the board stays in its bootloader, even across a replug, \
             until flash runs again",
            ),
    }?;
    println!();
    board::wait_for(&board.serial, State::Dongle, RETURN_WAIT).context(
        "the board did not come back after flashing; if a replug doesn't bring it back, this \
         firmware can't run on it",
    )?;
    let mut dongle = device::open_unchecked(Some(&board.serial))?;
    let reached = match dongle.read_status()? {
        Ok(status) => Ok((status, dongle.board()?.running()?)),
        Err(mismatch) => Err(mismatch),
    };
    println!("{}", flashed(reached));
    Ok(())
}

fn open_bootloader(port: &str) -> Result<Box<dyn serialport::SerialPort>> {
    let mut bootloader = board::open_port(port, 115_200)?;
    bootloader
        .write_data_terminal_ready(true)
        .context("raising DTR")?;
    Ok(bootloader)
}

fn show_progress() -> impl FnMut(usize, usize) {
    let mut shown = None;
    move |done, total| {
        let percent = done * 100 / total;
        if shown != Some(percent) {
            shown = Some(percent);
            print!("\ruploading {percent:3}%");
            let _ = std::io::stdout().flush();
        }
    }
}

fn upload_adafruit(serial: &str, port: &str, image: &[u8]) -> Result<()> {
    match upload(port, image) {
        // A dongle's watchdog cannot be stopped and keeps counting in the bootloader, which does
        // not feed it while it erases; after that restart no watchdog runs.
        Err(e) if e.is::<dfu::LostWhileErasing>() => {
            println!(
                "the firmware's watchdog restarted the bootloader while it erased; uploading again"
            );
            upload(&board::back_in_bootloader(serial)?, image)
        }
        other => other,
    }
}

fn upload(port: &str, image: &[u8]) -> Result<()> {
    std::thread::sleep(BOOTLOADER_SETTLE);
    dfu::upload(
        &mut open_bootloader(port)?,
        image,
        &mut std::thread::sleep,
        &mut show_progress(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::tests::{Fake, error_part, parts};
    use crate::protocol::tests::{
        awaited, clicked, clicked_entered, counting_down, mouse_status, status_of,
        status_with_window,
    };
    use crate::protocol::{Command, DeviceKind, Protocol};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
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
            crate::protocol::decode_watch(&crate::protocol::tests::fixture("watch.hex")).unwrap();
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
            crate::protocol::decode_watch(&crate::protocol::tests::fixture("watch.hex")).unwrap();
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
            "no keyboard link, so the dongle makes no moves"
        );
        let w = Watch {
            home: Some(41),
            ..w
        };
        assert_eq!(
            moves_lines(&w, &s)[0],
            "no recent keyboard packet, so no noise counts"
        );
    }

    fn dongle_refusing_with(command: Command, code: u8) -> Device<Fake> {
        Device::new(
            Fake::new(move |req| {
                assert_eq!(req[0], command as u8);
                vec![error_part(req[0], req[1], code)]
            }),
            0,
        )
    }

    #[test]
    fn forgetting_a_place_outside_the_list_sends_nothing() {
        let mut dev = devices_dev(crate::protocol::tests::fixture("devices.hex"));
        for place in [0, 3] {
            let err = forget(&mut dev, Protocol::Bluetooth, place, true)
                .unwrap_err()
                .to_string();
            assert_eq!(
                err,
                format!("there is no device {place}; `spare-dongle devices` lists the 2 stored")
            );
        }
    }

    #[test]
    fn forgetting_sends_the_address_of_the_keyboard_at_that_place() {
        let list = crate::protocol::tests::fixture("devices.hex");
        let sent = std::rc::Rc::new(std::cell::Cell::new(None));
        let seen = sent.clone();
        let mut dev = Device::new(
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
            crate::protocol::tests::fixture("heard.hex"),
        )
    }

    fn pairing_dongle_hearing(
        windows: Vec<(PairingWindow, u32)>,
        events: Vec<diagwire::Event>,
        heard: Vec<u8>,
    ) -> Device<Fake> {
        let mut windows = std::collections::VecDeque::from(windows);
        Device::new(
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
                        crate::protocol::tests::events_page(600, &events)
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
        assert_eq!(lines[0], "type 000042 on the keyboard and press Enter");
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
            crate::protocol::tests::one_heard(),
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
            first.ends_with(" on the keyboard and press Enter"),
            "{first:?}"
        );
    }

    #[test]
    fn forcing_sends_the_channels_to_the_dongle() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = sent.clone();
        let mut dev = Device::new(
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
        let mut dev = Device::new(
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
            err.ends_with("give one of 5 8 17 32 35 41 44 62 65 71 74"),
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
        assert!(err.contains("release every key"), "{err}");
    }

    #[test]
    fn a_bad_file_stops_before_any_board_is_looked_for() {
        let path =
            std::env::temp_dir().join(format!("spare-dongle-not-uf2-{}.bin", std::process::id()));
        std::fs::write(&path, [0u8; 100]).unwrap();
        let err = flash(&path, Some("no-such-board"), true).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(format!("{err:#}").contains("UF2"), "{err:#}");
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
        assert!(check_fits(0x1000, Loader::Nordic).is_ok());
        assert!(check_fits(0x26000, Loader::Adafruit).is_ok());
    }

    #[test]
    fn firmware_for_another_board_is_refused_before_the_board_restarts() {
        let holyiot = uf2::Release {
            version: [0, 13, 0],
            board: crate::protocol::HOLYIOT.clone(),
        };
        let promicro_dongle = board::Runs::SpareDongle {
            board: crate::protocol::PRO_MICRO.clone(),
            identity: None,
        };
        assert_eq!(
            check_board(&promicro_dongle, Some(&holyiot))
                .unwrap_err()
                .to_string(),
            "this firmware is built for holyiot_nrf52840_usb; the board is promicro_nrf52840"
        );
        let adafruit = board::Runs::Loader {
            loader: Loader::Adafruit,
            factory: true,
        };
        assert!(check_board(&adafruit, Some(&holyiot)).is_err());
        let nordic = board::Runs::Loader {
            loader: Loader::Nordic,
            factory: false,
        };
        assert!(check_board(&nordic, Some(&holyiot)).is_ok());
        assert!(check_board(&board::Runs::Unread, Some(&holyiot)).is_ok());
        assert!(check_board(&promicro_dongle, None).is_ok());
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
        let keyboard = Some(DeviceKind::Keyboard);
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
        Device::new(
            Fake::new(|req| {
                assert_eq!(req[0], Command::History as u8);
                let from = u32::from_le_bytes(req[2..6].try_into().unwrap());
                let page = crate::protocol::tests::minutes_page(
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
        Device::new(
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
    fn a_devices_history_reads_its_slots_minutes() {
        let row = "packets     1  signal -  latency -";
        assert_eq!(
            device_rows(&mut history_dev(), &history_status(), 1, 2).unwrap(),
            [(1440, row.to_string()), (1441, row.to_string())]
        );
    }

    #[test]
    fn a_devices_history_is_titled_with_it_and_found_in_its_slot() {
        let mut dev = devices_dev(crate::protocol::tests::fixture("devices.hex"));
        assert_eq!(
            history_slot(&mut dev, Protocol::Bluetooth, 2).unwrap(),
            ("mouse  MX Master 3S · Bolt".to_string(), 1)
        );
    }

    #[test]
    fn the_history_of_a_place_outside_the_list_is_refused() {
        let mut dev = devices_dev(crate::protocol::tests::fixture("devices.hex"));
        assert_eq!(
            history_slot(&mut dev, Protocol::Bluetooth, 3)
                .unwrap_err()
                .to_string(),
            "there is no device 3; `spare-dongle devices` lists the 2 stored"
        );
    }

    #[test]
    fn the_history_of_a_bluetooth_device_not_connected_is_refused() {
        let list = crate::protocol::tests::devices_edited(|d| d[1].slot = diagwire::NO_SLOT);
        assert_eq!(
            history_slot(&mut devices_dev(list), Protocol::Bluetooth, 2)
                .unwrap_err()
                .to_string(),
            "MX Master 3S · Bolt is not connected, and the dongle holds a history only for a device that is"
        );
    }

    fn unifying_keyboards(slots: [u8; 2]) -> Vec<u8> {
        crate::protocol::tests::devices_edited(|d| {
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
        let mut s = crate::protocol::tests::six_unifying_keyboards();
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
        let mut s = crate::protocol::tests::six_unifying_keyboards();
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
        let list = crate::protocol::tests::devices_edited(|d| d[0].slot = diagwire::NO_SLOT);
        assert_eq!(
            history_slot(&mut devices_dev(list), Protocol::Nuphy, 1).unwrap(),
            ("keyboard  MX Keys".to_string(), 0)
        );
    }
}
