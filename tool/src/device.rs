use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::protocol::{
    Action, BoardReply, CHUNK, Command, Entry, ErrorCode, Event, HeardDevice, Minute, NoiseChannel,
    Part, Protocol, REPORT_LEN, Reader, SlotStatus, Status, StoredDevice, VersionMismatch, Watch,
    channels_arg, decode_events, decode_minutes, decode_noise, decode_watch, is_reply_to,
    parse_part, read_board, read_devices, read_heard, read_protocol, read_status, request,
    shown_slots,
};
use crate::protocol::{ErrorText as _, ProtocolInfo as _};

pub const VID: u16 = 0x2fe3;
pub const PID: u16 = 0x4e44;
pub const USAGE_PAGE: u16 = 0xff00;
/// Longer than the dongle's longest main-loop block.
pub const TIMEOUT: Duration = Duration::from_millis(2500);
/// The dongle reads a noise map in pieces between a device's packets, each let through at most
/// 50 ms after it was wanted.
pub const NOISE_TIMEOUT: Duration = Duration::from_secs(10);
/// A Bluetooth dongle replies once the bond's delete is in flash, which can wait behind a link's
/// radio events.
pub const FORGET_TIMEOUT: Duration = Duration::from_secs(10);

/// A reply that carried an error code in place of a payload.
#[derive(Debug)]
pub struct Refused {
    pub command: Command,
    /// The raw byte when this tool does not know the code.
    pub code: Result<ErrorCode, u8>,
    /// The protocol the dongle runs, carried only by `ErrorCode::WrongProtocol`.
    pub running: Option<Protocol>,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the dongle refused {:?}: ", self.command)?;
        match self.code {
            Ok(ErrorCode::WrongProtocol) => write!(
                f,
                "not available while the dongle runs {}",
                self.running.map_or("another protocol", Protocol::name)
            ),
            Ok(code) => f.write_str(code.name()),
            Err(code) => write!(f, "error {code}"),
        }
    }
}

impl std::error::Error for Refused {}

/// The HID device failed, which is how an unplugged dongle shows.
#[derive(Debug)]
pub struct Lost {
    pub doing: &'static str,
    pub cause: hidapi::HidError,
}

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.doing)
    }
}

impl std::error::Error for Lost {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

pub trait Transport {
    fn write(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Lost>;
    /// Returns false when nothing arrived, which can be before the timeout has passed.
    fn read(&mut self, buf: &mut [u8; REPORT_LEN], timeout: Duration) -> Result<bool, Lost>;
    fn reopen(&mut self) -> Result<(), Lost>;
}

pub struct Device<T: Transport> {
    transport: T,
    seq: u8,
}

impl<T: Transport> Device<T> {
    pub fn new(transport: T, seq: u8) -> Self {
        Self { transport, seq }
    }

    /// Sends one request and returns the joined payload of its reply, padding included.
    pub fn call(&mut self, command: Command, arg: u32, timeout: Duration) -> Result<Vec<u8>> {
        self.call_with(command, arg, &[], timeout)
    }

    fn call_with(
        &mut self,
        command: Command,
        arg: u32,
        data: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        self.transport.write(&request(command, seq, arg, data))?;
        let deadline = Instant::now() + timeout;
        let mut payload = Vec::new();
        let mut received: Vec<bool> = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // The request is not sent again, since it may have acted with only the reply lost.
                self.transport.reopen()?;
                bail!("the dongle did not answer {command:?} in time");
            }
            let mut buf = [0u8; REPORT_LEN];
            if !self.transport.read(&mut buf, left)? {
                continue;
            }
            let Some(part) = parse_part(&buf).filter(|p| is_reply_to(p, command, seq)) else {
                continue;
            };
            let (index, count, chunk) = match part {
                Part::Error { code, detail, .. } => {
                    let code = ErrorCode::from_code(code).ok_or(code);
                    let running = (code == Ok(ErrorCode::WrongProtocol))
                        .then(|| Protocol::from_code(detail))
                        .flatten();
                    return Err(Refused {
                        command,
                        code,
                        running,
                    }
                    .into());
                }
                Part::Data {
                    index,
                    count,
                    chunk,
                    ..
                } if index < count => (index as usize, count as usize, chunk),
                Part::Data { .. } => continue,
            };
            if received.is_empty() {
                received = vec![false; count];
                payload = vec![0; count * CHUNK];
            }
            if received.len() != count {
                bail!("the dongle changed the part count of one reply");
            }
            payload[index * CHUNK..(index + 1) * CHUNK].copy_from_slice(chunk);
            received[index] = true;
            if received.iter().all(|&r| r) {
                return Ok(payload);
            }
        }
    }

    pub fn action(&mut self, action: Action) -> Result<()> {
        let (command, arg) = action.request();
        self.call(command, arg, TIMEOUT).map(drop)
    }

    /// Restarts the dongle into its bootloader for an upload, with no drive where its firmware can
    /// leave it out.
    pub fn restart_to_flash(&mut self) -> Result<()> {
        self.call(Command::Bootloader, Entry::Serial as u32, TIMEOUT)
            .map(drop)
    }

    /// Slot 0's status, which carries the link-wide fields and the slot table.
    pub fn status(&mut self) -> Result<Status> {
        Ok(self.read_status()??)
    }

    pub fn read_status(&mut self) -> Result<Result<Status, VersionMismatch>> {
        read_status(&self.call(Command::Status, 0, TIMEOUT)?)
    }

    pub fn slot_status(&mut self, slot: u8) -> Result<SlotStatus> {
        let reply = self.call_with(Command::Status, 0, &[slot], TIMEOUT)?;
        Ok(read_status(&reply)??.device)
    }

    /// The status of each slot `shown_slots` picks from `s`'s slot table, reusing `s`'s own.
    pub fn shown(&mut self, s: &Status) -> Result<Vec<SlotStatus>> {
        shown_slots(&s.slots)
            .into_iter()
            .map(|slot| {
                if slot == s.device.slot {
                    Ok(s.device.clone())
                } else {
                    self.slot_status(slot)
                }
            })
            .collect()
    }

    /// Refuses a dongle that speaks a diagnostic protocol other than this tool's.
    pub fn checked(mut self) -> Result<(Self, Status)> {
        let status = self.status()?;
        Ok((self, status))
    }

    pub fn minutes(
        &mut self,
        from: u32,
        slot: u8,
        protocol: Protocol,
    ) -> Result<(u32, Vec<Minute>)> {
        decode_minutes(
            &self.call_with(Command::History, from, &[slot], TIMEOUT)?,
            protocol,
        )
    }

    pub fn events(&mut self, from: u32) -> Result<(u32, Vec<Event>)> {
        decode_events(&self.call(Command::Events, from, TIMEOUT)?)
    }

    /// `None` returns pairing to the survey.
    pub fn force_channels(&mut self, channels: Option<[u8; 3]>) -> Result<()> {
        self.call(Command::ForceChannels, channels_arg(channels), TIMEOUT)
            .map(drop)
    }

    /// Returns the channel the link was on.
    pub fn move_to(&mut self, channel: u8) -> Result<u8> {
        let reply = self.call(Command::Move, channel.into(), TIMEOUT)?;
        Ok(Reader::new(&reply).u8()?)
    }

    /// Under Bluetooth the status then waits for a device to be picked from `heard`, and carries
    /// the passkey once the picked device waits for it.
    pub fn pair(&mut self) -> Result<()> {
        self.call(Command::Pair, 0, TIMEOUT).map(drop)
    }

    pub fn heard(&mut self) -> Result<Vec<HeardDevice>> {
        read_heard(&self.call(Command::Heard, 0, TIMEOUT)?)
    }

    pub fn pair_with(&mut self, device: &HeardDevice) -> Result<()> {
        self.call_with(Command::PairWith, 0, &device.addr, TIMEOUT)
            .map(drop)
    }

    /// Returns the protocol running when the dongle answered, and whether it now reboots.
    pub fn protocol(&mut self, set: Option<Protocol>) -> Result<(Protocol, bool)> {
        let reply = self.call(Command::Protocol, set.map_or(0, |p| p as u32), TIMEOUT)?;
        let mut r = Reader::new(&reply);
        let running = read_protocol(r.u8()?)?;
        Ok((running, r.u8()? != 0))
    }

    pub fn board(&mut self) -> Result<BoardReply> {
        read_board(&self.call(Command::Board, 0, TIMEOUT)?)
    }

    pub fn devices(&mut self, protocol: Protocol) -> Result<Vec<StoredDevice>> {
        read_devices(&self.call(Command::Devices, 0, TIMEOUT)?, protocol)
    }

    pub fn forget(&mut self, device: &StoredDevice) -> Result<()> {
        self.call_with(Command::Forget, 0, device.addr.wire_bytes(), FORGET_TIMEOUT)
            .map(drop)
    }

    pub fn noise(&mut self) -> Result<Vec<NoiseChannel>> {
        decode_noise(&self.call(Command::Noise, 0, NOISE_TIMEOUT)?)
    }

    pub fn watch(&mut self) -> Result<Watch> {
        decode_watch(&self.call(Command::Watch, 0, TIMEOUT)?)
    }

    /// Returns the slot's held minutes with their indexes, from `from` (or the oldest held) up to
    /// `end`.
    pub fn minutes_between(
        &mut self,
        from: u32,
        end: u32,
        slot: u8,
        protocol: Protocol,
    ) -> Result<Vec<(u32, Minute)>> {
        collect_pages(from, end, |f| self.minutes(f, slot, protocol))
    }

    /// Returns the held events with their indexes, from `from` (or the oldest held) up to `end`.
    pub fn events_between(&mut self, from: u32, end: u32) -> Result<Vec<(u32, Event)>> {
        collect_pages(from, end, |f| self.events(f))
    }
}

fn collect_pages<T>(
    mut from: u32,
    end: u32,
    mut fetch: impl FnMut(u32) -> Result<(u32, Vec<T>)>,
) -> Result<Vec<(u32, T)>> {
    let mut out = Vec::new();
    while from < end {
        let (first, page) = fetch(from)?;
        let next = first.saturating_add(page.len() as u32);
        if next <= from {
            break;
        }
        out.extend((first..).zip(page));
        from = next;
    }
    Ok(out)
}

pub struct HidTransport {
    api: hidapi::HidApi,
    path: std::ffi::CString,
    /// `None` only after a reopen failed.
    device: Option<hidapi::HidDevice>,
}

/// hidapi on Linux fails a read that a signal interrupts, and resizing the terminal sends many.
fn unless_interrupted(read: hidapi::HidResult<usize>) -> hidapi::HidResult<usize> {
    match read {
        Err(hidapi::HidError::IoError { error })
            if error.kind() == std::io::ErrorKind::Interrupted =>
        {
            Ok(0)
        }
        other => other,
    }
}

impl HidTransport {
    fn device(&self, doing: &'static str) -> Result<&hidapi::HidDevice, Lost> {
        self.device.as_ref().ok_or_else(|| Lost {
            doing,
            cause: hidapi::HidError::HidApiError {
                message: "the dongle's handle is closed".into(),
            },
        })
    }
}

impl Transport for HidTransport {
    fn write(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Lost> {
        let doing = "writing to the dongle";
        let mut out = [0u8; REPORT_LEN + 1];
        out[1..].copy_from_slice(report);
        self.device(doing)?
            .write(&out)
            .map_err(|cause| Lost { doing, cause })?;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8; REPORT_LEN], timeout: Duration) -> Result<bool, Lost> {
        let doing = "reading from the dongle";
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let n = unless_interrupted(self.device(doing)?.read_timeout(buf, ms))
            .map_err(|cause| Lost { doing, cause })?;
        Ok(n == REPORT_LEN)
    }

    fn reopen(&mut self) -> Result<(), Lost> {
        let doing = "reopening the dongle";
        // Closed first: Linux polls a HID interface only while it is open, and restarts the poll
        // only when the count of openers goes from zero to one.
        self.device = None;
        self.device = Some(
            self.api
                .open_path(&self.path)
                .map_err(|cause| Lost { doing, cause })?,
        );
        Ok(())
    }
}

pub fn dongles(api: &hidapi::HidApi) -> impl Iterator<Item = &hidapi::DeviceInfo> {
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID && d.usage_page() == USAGE_PAGE)
}

/// The node the dongle with `serial` is opened through, while it is found.
pub fn path_of(serial: &str) -> Result<Option<String>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    Ok(dongles(&api)
        .find(|d| d.serial_number() == Some(serial))
        .map(|d| d.path().to_string_lossy().into_owned()))
}

pub fn none_found() -> anyhow::Error {
    anyhow::anyhow!("no {} with a diagnostic interface found", crate::PRODUCT)
}

pub fn open(serial: Option<&str>) -> Result<(Device<HidTransport>, Status)> {
    open_unchecked(serial)?.checked()
}

/// Skips the protocol check, for the commands every protocol version keeps.
pub fn open_unchecked(serial: Option<&str>) -> Result<Device<HidTransport>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    let found: Vec<_> = dongles(&api)
        .filter(|d| serial.is_none_or(|s| d.serial_number() == Some(s)))
        .collect();
    let info = match found.as_slice() {
        [] => return Err(none_found()),
        [one] => *one,
        many => {
            let serials: Vec<_> = many.iter().filter_map(|d| d.serial_number()).collect();
            bail!(
                "{} dongles found; pick one with --serial: {}",
                many.len(),
                serials.join(", ")
            );
        }
    };
    if let Ok(path) = info.path().to_str() {
        crate::platform::wait_for_access(path)?;
    }
    let device = info.open_device(&api).context("opening the dongle")?;
    // A reply left over from an earlier run must not match this run's first sequence number.
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as u8);
    let path = info.path().to_owned();
    let transport = HidTransport {
        api,
        path,
        device: Some(device),
    };
    Ok(Device::new(transport, seq))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::protocol::tests::minutes_page;
    use crate::protocol::tests::{fixture, status_in_protocol};
    use std::collections::VecDeque;

    type Responder = Box<dyn FnMut(&[u8; REPORT_LEN]) -> Vec<[u8; REPORT_LEN]>>;

    /// Answers each request through `respond`, which returns the reports to queue for reading.
    pub(crate) struct Fake {
        pub(crate) respond: Responder,
        pending: VecDeque<[u8; REPORT_LEN]>,
        /// Drops every reply until reopened.
        stalled: bool,
    }

    impl Fake {
        pub(crate) fn new(
            respond: impl FnMut(&[u8; REPORT_LEN]) -> Vec<[u8; REPORT_LEN]> + 'static,
        ) -> Self {
            Self {
                respond: Box::new(respond),
                pending: VecDeque::new(),
                stalled: false,
            }
        }
    }

    impl Transport for Fake {
        fn write(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Lost> {
            let replies = (self.respond)(report);
            if !self.stalled {
                self.pending.extend(replies);
            }
            Ok(())
        }

        fn reopen(&mut self) -> Result<(), Lost> {
            self.stalled = false;
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8; REPORT_LEN], _timeout: Duration) -> Result<bool, Lost> {
            match self.pending.pop_front() {
                Some(report) => {
                    *buf = report;
                    Ok(true)
                }
                None => Ok(false),
            }
        }
    }

    fn request_of(command: u8, seq: u8) -> diagwire::Request {
        diagwire::Request {
            command,
            seq,
            ..Default::default()
        }
    }

    pub(crate) fn parts(command: u8, seq: u8, payload: &[u8]) -> Vec<[u8; REPORT_LEN]> {
        (0..diagwire::part_count(payload.len()))
            .map(|i| {
                let mut r = [0; REPORT_LEN];
                diagwire::part(&mut r, &request_of(command, seq), payload, i);
                r
            })
            .collect()
    }

    pub(crate) fn error_part(command: u8, seq: u8, code: u8) -> [u8; REPORT_LEN] {
        let mut r = [0; REPORT_LEN];
        diagwire::error_report(&mut r, &request_of(command, seq), code, 0);
        r
    }

    #[test]
    fn a_signal_during_a_read_reads_nothing_and_any_other_failure_stays() {
        let failed = |kind: std::io::ErrorKind| {
            unless_interrupted(Err(hidapi::HidError::IoError { error: kind.into() }))
        };
        assert_eq!(failed(std::io::ErrorKind::Interrupted).unwrap(), 0);
        assert!(failed(std::io::ErrorKind::NotConnected).is_err());
        assert_eq!(unless_interrupted(Ok(REPORT_LEN)).unwrap(), REPORT_LEN);
    }

    #[test]
    fn an_action_succeeds_on_an_empty_reply() {
        let mut dev = Device::new(Fake::new(|req| parts(req[0], req[1], &[])), 0);
        dev.action(Action::Clear).unwrap();
    }

    #[test]
    fn only_a_restart_to_flash_asks_for_the_serial_port_alone() {
        let entry_asked = |restart: fn(&mut Device<Fake>) -> Result<()>| {
            let asked = std::rc::Rc::new(std::cell::Cell::new(None));
            let seen = asked.clone();
            let fake = Fake::new(move |req| {
                let request = diagwire::parse_request(req).unwrap();
                seen.set(Some((request.command, request.arg)));
                parts(req[0], req[1], &[])
            });
            restart(&mut Device::new(fake, 0)).unwrap();
            asked.get().unwrap()
        };
        let bootloader = Command::Bootloader as u8;
        assert_eq!(
            entry_asked(Device::restart_to_flash),
            (bootloader, Entry::Serial as u32)
        );
        assert_eq!(
            entry_asked(|dev| dev.action(Action::Bootloader)),
            (bootloader, Entry::Drive as u32)
        );
    }

    pub(crate) fn dongle_answering(status: Vec<u8>) -> Device<Fake> {
        Device::new(Fake::new(move |req| parts(req[0], req[1], &status)), 0)
    }

    pub(crate) fn dongle_refusing(code: ErrorCode) -> Device<Fake> {
        Device::new(
            Fake::new(move |req| vec![error_part(req[0], req[1], code as u8)]),
            0,
        )
    }

    fn dongle_in_protocol(version: u8) -> Device<Fake> {
        dongle_answering(status_in_protocol(version))
    }

    #[test]
    fn a_dongle_in_this_protocol_connects_with_its_status() {
        let (_, status) = dongle_in_protocol(diagwire::VERSION).checked().unwrap();
        assert_eq!(status.channel, 26);
    }

    #[test]
    fn a_dongle_in_another_protocol_is_refused_on_connect() {
        let err = dongle_in_protocol(diagwire::VERSION - 1)
            .checked()
            .err()
            .unwrap()
            .to_string();
        assert!(err.starts_with("the dongle's firmware is too old for this tool;"));
    }

    #[test]
    fn joins_a_two_part_status() {
        let mut dev = Device::new(
            Fake::new(|req| parts(req[0], req[1], &fixture("status.hex"))),
            0,
        );
        assert_eq!(dev.status().unwrap().channel, 26);
    }

    #[test]
    fn minutes_between_pages_until_the_end() {
        let mut dev = Device::new(
            Fake::new(|req| {
                let from = u32::from_le_bytes(req[2..6].try_into().unwrap());
                let n = 130u32.saturating_sub(from).min(40) as u8;
                parts(req[0], req[1], &minutes_page(from, n.into(), 1))
            }),
            0,
        );
        let m = dev.minutes_between(0, 130, 0, Protocol::Nuphy).unwrap();
        assert_eq!(m.len(), 130);
        assert_eq!((m[0].0, m[129].0), (0, 129));
    }

    #[test]
    fn asks_for_minutes_from_the_given_index() {
        let mut dev = Device::new(
            Fake::new(|req| {
                assert_eq!(req[0], Command::History as u8);
                assert_eq!(u32::from_le_bytes(req[2..6].try_into().unwrap()), 1440);
                parts(req[0], req[1], &fixture("minutes.hex"))
            }),
            0,
        );
        let (first, m) = dev.minutes(1440, 0, Protocol::Nuphy).unwrap();
        assert_eq!((first, m.len()), (1440, 2));
    }

    #[test]
    fn asks_for_a_slots_minutes_as_the_request_fixture_has_it() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = sent.clone();
        let mut dev = Device::new(
            Fake::new(move |req| {
                *seen.borrow_mut() = req.to_vec();
                parts(req[0], req[1], &fixture("minutes.hex"))
            }),
            8,
        );
        dev.minutes(1440, 1, Protocol::Bluetooth).unwrap();
        let expected = fixture("request.hex");
        let sent = sent.borrow();
        assert_eq!(&sent[..expected.len()], expected);
        assert!(sent[expected.len()..].iter().all(|&b| b == 0));
    }

    #[test]
    fn asks_for_a_slots_status_by_its_number() {
        let mut dev = Device::new(
            Fake::new(|req| {
                let reply = if req[6] == 1 {
                    "status-slot1.hex"
                } else {
                    "status.hex"
                };
                parts(req[0], req[1], &fixture(reply))
            }),
            0,
        );
        let device = dev.slot_status(1).unwrap();
        assert_eq!(
            (device.slot, device.held.and_then(|d| d.name).as_deref()),
            (1, Some("MX Master 3S"))
        );
    }

    /// Answers status requests from status-slot1.hex as the slot asked, recording each slot asked.
    fn bluetooth_dongle(asked: std::rc::Rc<std::cell::RefCell<Vec<u8>>>) -> Device<Fake> {
        Device::new(
            Fake::new(move |req| {
                assert_eq!(req[0], Command::Status as u8);
                asked.borrow_mut().push(req[6]);
                let reply = crate::protocol::tests::edited("status-slot1.hex", |s| s.slot = req[6]);
                parts(req[0], req[1], &reply)
            }),
            0,
        )
    }

    /// Slot 0's status from a dongle whose slot table is `stored` and `connected` per slot.
    fn slot_0_status(stored: [bool; 2], connected: [bool; 2]) -> Status {
        let mut s = crate::protocol::tests::mouse_status();
        s.device.slot = 0;
        for (i, slot) in s.slots.iter_mut().enumerate() {
            slot.stored = stored[i];
            slot.connected = connected[i];
        }
        s
    }

    fn shown_from(s: &Status) -> (Vec<u8>, Vec<u8>) {
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut dev = bluetooth_dongle(asked.clone());
        let shown = dev.shown(s).unwrap();
        let slots = shown.iter().map(|d| d.slot).collect();
        (slots, asked.take())
    }

    #[test]
    fn the_shown_slots_past_the_first_reply_are_asked_for() {
        let both = slot_0_status([true, true], [false, true]);
        assert_eq!(shown_from(&both), (vec![0, 1], vec![1]));
        let keyboard = slot_0_status([true, false], [true, false]);
        assert_eq!(shown_from(&keyboard), (vec![0], vec![]));
        let mouse = slot_0_status([false, true], [false, true]);
        assert_eq!(shown_from(&mouse), (vec![1], vec![1]));
    }

    #[test]
    fn parts_out_of_order_still_join() {
        let mut dev = Device::new(
            Fake::new(|req| {
                let mut p = parts(req[0], req[1], &fixture("status.hex"));
                p.reverse();
                p
            }),
            0,
        );
        assert_eq!(dev.status().unwrap().counters.surveys, Some(7));
    }

    #[test]
    fn skips_a_stale_reply_to_an_earlier_request() {
        let mut dev = Device::new(
            Fake::new(|req| {
                let mut p = parts(req[0], req[1].wrapping_sub(1), &[0xee; 10]);
                p.extend(parts(req[0], req[1], &fixture("status.hex")));
                p
            }),
            0,
        );
        assert_eq!(dev.status().unwrap().channel, 26);
    }

    #[test]
    fn reports_a_dongle_error() {
        let mut dev = Device::new(Fake::new(|req| vec![error_part(req[0], req[1], 1)]), 0);
        let err = dev.status().unwrap_err().to_string();
        assert_eq!(err, "the dongle refused Status: unknown command");
    }

    #[test]
    fn an_unknown_error_code_is_reported_as_a_number() {
        let mut dev = Device::new(Fake::new(|req| vec![error_part(req[0], req[1], 99)]), 0);
        let err = dev.status().unwrap_err().to_string();
        assert_eq!(err, "the dongle refused Status: error 99");
    }

    #[test]
    fn times_out_when_nothing_answers() {
        let mut dev = Device::new(Fake::new(|_| Vec::new()), 0);
        let err = dev
            .call(Command::Status, 0, Duration::from_millis(20))
            .unwrap_err()
            .to_string();
        assert!(err.contains("did not answer"), "{err}");
    }

    fn stalled_dongle(sent: std::rc::Rc<std::cell::Cell<u32>>) -> Device<Fake> {
        let mut fake = Fake::new(move |req| {
            sent.set(sent.get() + 1);
            parts(req[0], req[1], &[])
        });
        fake.stalled = true;
        Device::new(fake, 0)
    }

    #[test]
    fn a_timeout_reopens_the_channel_so_the_next_request_is_answered() {
        let mut dev = stalled_dongle(Default::default());
        let wait = Duration::from_millis(20);
        assert!(dev.call(Command::Status, 0, wait).is_err());
        dev.call(Command::Status, 0, wait).unwrap();
    }

    #[test]
    fn a_timed_out_request_is_not_sent_again() {
        let sent = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut dev = stalled_dongle(sent.clone());
        let err = dev
            .call(Command::Status, 0, Duration::from_millis(20))
            .unwrap_err()
            .to_string();
        assert!(err.contains("did not answer"), "{err}");
        assert_eq!(sent.get(), 1);
    }

    #[test]
    fn setting_a_protocol_sends_its_number_and_reads_the_reboot_flag() {
        let mut dev = Device::new(
            Fake::new(|req| {
                assert_eq!(req[0], Command::Protocol as u8);
                assert_eq!(req[2], 2);
                parts(req[0], req[1], &[1, 1])
            }),
            0,
        );
        assert_eq!(
            dev.protocol(Some(Protocol::Unifying)).unwrap(),
            (Protocol::Nuphy, true)
        );
    }

    #[test]
    fn a_pick_sends_the_heard_devices_address() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = sent.clone();
        let mut dev = Device::new(
            Fake::new(move |req| {
                seen.borrow_mut().push((req[0], req[6..13].to_vec()));
                parts(req[0], req[1], &[])
            }),
            0,
        );
        let heard =
            crate::protocol::read_heard(&crate::protocol::tests::fixture("heard.hex")).unwrap();
        dev.pair_with(&heard[0]).unwrap();
        assert_eq!(
            sent.borrow()[0],
            (Command::PairWith as u8, heard[0].addr.to_vec())
        );
    }

    #[test]
    fn a_wrong_protocol_refusal_names_the_running_one() {
        let mut dev = Device::new(
            Fake::new(|req| {
                let mut e = error_part(req[0], req[1], 5);
                e[5] = 2;
                vec![e]
            }),
            0,
        );
        let err = dev.pair().unwrap_err().to_string();
        assert!(
            err.contains("not available while the dongle runs Unifying"),
            "{err}"
        );
    }
}
