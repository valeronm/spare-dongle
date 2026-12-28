//! The one thread that talks to boards: it runs the model's requests, reads the followed dongle and
//! sends what it finds as events.

use std::collections::HashMap;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use diagclient::device::{Device, Lost, Transport};
use diagclient::protocol::{Detail, PairingWindow, Protocol, Status};
use spare_dongle_host::board::{Board, Found, Kind, Runs, Shown, Unnamed};
use spare_dongle_host::dongle::HidTransport;
use spare_dongle_host::flashing::{Step, Work};
use spare_dongle_host::progress::{Timeline, on_thread};
use spare_dongle_host::seen::{Carried, Row, Seen, Standing, refreshed, standing};
use spare_dongle_host::{access, board, convert, dongle, flashing, images, seen};

use crate::model::{
    AccessFailure, Event, KindCounts, Pace, Reading, Request, Trouble, Write, WriteFailure, Wrote,
};

/// The boards a worker can reach, so a test can hand it fakes.
pub trait Boards<T: Transport> {
    fn find(&self) -> Result<Vec<Found>>;
    fn read(&self, found: &Found) -> Seen;
    fn open(&self, serial: &str) -> Result<Device<T>>;
    fn write(&self, write: &Write, report: &mut dyn FnMut(WriteStep)) -> Result<Wrote>;
    fn install_access(&self) -> Result<(), AccessFailure>;
    /// What this build writes to a board.
    fn carried(&self) -> Option<Carried>;
    /// Waits before a board that is not ready is looked at again.
    fn pause(&self);
}

pub enum WriteStep {
    /// As `Step::Found`.
    Found,
    Percent(u8),
    /// As `Event::Renamed`.
    Renamed {
        from: String,
        to: String,
        converted: bool,
    },
}

const LISTED_EVERY: Duration = Duration::from_secs(1);

pub struct Worker<T: Transport, B: Boards<T>> {
    boards: B,
    events: Box<dyn FnMut(Instant, Event)>,
    rows: Vec<Row>,
    /// `None` when a listing is due at once.
    listed: Option<Instant>,
    open: Option<(String, Device<T>)>,
    /// By serial, as of each dongle's last reading.
    logged: HashMap<String, Logged>,
}

impl<T: Transport, B: Boards<T>> Worker<T, B> {
    /// `events` also takes the time each event is about, which for a reading is when its status was
    /// read.
    pub fn new(boards: B, events: impl FnMut(Instant, Event) + 'static) -> Self {
        Worker {
            boards,
            events: Box::new(events),
            rows: Vec::new(),
            listed: None,
            open: None,
            logged: HashMap::new(),
        }
    }

    /// Reads the dongle with the serial `follow`, after listing the boards where that is due.
    pub fn poll(&mut self, follow: Option<&str>, now: Instant) {
        let due = |at| now.saturating_duration_since(at) >= LISTED_EVERY;
        if self.listed.is_none_or(due) {
            self.list(now);
        }
        let Some(serial) = follow else {
            self.open = None;
            return;
        };
        let opens = |r: &Row| r.opens() && r.found.serial.as_deref() == Some(serial);
        let read = if self.rows.iter().any(opens) {
            let read = self.reading(serial).ok();
            if read.is_none() {
                // The listing is sent before `ReadFailed`, which does not count against a board that is gone.
                self.list(now);
            }
            read
        } else {
            self.open = None;
            None
        };
        let serial = serial.to_string();
        match read {
            Some((at, reading)) => {
                self.logged
                    .insert(serial.clone(), Logged::of(&reading.status, at));
                (self.events)(at, Event::Read { serial, reading });
            }
            None => self.send(Event::ReadFailed { serial }),
        }
    }

    fn list(&mut self, now: Instant) {
        self.listed = Some(now);
        match self.boards.find() {
            Ok(found) => {
                let boards = &self.boards;
                self.rows = refreshed(std::mem::take(&mut self.rows), found, |f| boards.read(f));
                self.send(Event::Boards(self.rows.clone()));
            }
            Err(e) => self.send(Event::ListFailed(format!("{e:#}"))),
        }
    }

    /// Sends the request's one answer before it returns.
    pub fn run(&mut self, request: Request) {
        let event = match request {
            Request::InstallAccess => Event::AccessInstalled(self.boards.install_access()),
            Request::Write(write) => {
                let outcome = self.write(&write);
                let serial = write.serial;
                Event::Wrote { serial, outcome }
            }
            Request::Pair { serial } => Event::PairAnswered(self.ask(&serial, Device::pair)),
            Request::PairWith { serial, device } => {
                Event::PairAnswered(self.ask(&serial, |d| d.pair_with(&device)))
            }
            Request::Switch { serial, to } => {
                let answer = self.ask(&serial, |d| d.protocol(Some(to)).map(drop));
                // The dongle restarts to apply it.
                self.open = None;
                Event::SwitchAnswered(answer)
            }
            Request::Forget { serial, device } => {
                Event::ForgetAnswered(self.ask(&serial, |d| d.forget(&device)))
            }
        };
        self.listed = None;
        self.send(event);
    }

    fn send(&mut self, event: Event) {
        (self.events)(Instant::now(), event);
    }

    fn ask(
        &mut self,
        serial: &str,
        request: impl FnOnce(&mut Device<T>) -> Result<()>,
    ) -> Result<(), Trouble> {
        self.call(serial, request).map_err(|e| Trouble::of(&e))
    }

    fn call<R>(
        &mut self,
        serial: &str,
        call: impl FnOnce(&mut Device<T>) -> Result<R>,
    ) -> Result<R> {
        let result = self.device(serial).and_then(call);
        if result.as_ref().is_err_and(|e| e.is::<Lost>()) {
            self.open = None;
        }
        result
    }

    fn device(&mut self, serial: &str) -> Result<&mut Device<T>> {
        let device = match self.open.take() {
            Some((open, device)) if open == serial => device,
            _ => self.boards.open(serial)?,
        };
        Ok(&mut self.open.insert((serial.to_string(), device)).1)
    }

    /// The reading, and when its status was read.
    fn reading(&mut self, serial: &str) -> Result<(Instant, Reading)> {
        let logged = self.logged.get(serial).copied();
        self.call(serial, |device| {
            let asked = Instant::now();
            let status = device.status()?;
            let at = Instant::now();
            let protocol = status.protocol();
            let shown = device.shown(&status)?;
            let stored = device.devices(protocol)?;
            let elsewhere = device
                .devices_elsewhere(protocol)?
                .into_iter()
                .map(|(p, devices)| (p, KindCounts::of(&devices)))
                .collect();
            let heard = match status.pairing_window {
                PairingWindow::Picking { .. } => device.heard()?,
                _ => Vec::new(),
            };
            let paired = match logged {
                Some(logged) if protocol == Protocol::Nuphy => paired_since(
                    device,
                    logged.first_new(&status, asked),
                    status.events_total,
                )?,
                _ => false,
            };
            let reading = Reading {
                status,
                shown,
                stored,
                elsewhere,
                heard,
                paired,
            };
            Ok((at, reading))
        })
    }

    fn write(&mut self, write: &Write) -> Wrote {
        self.open = None;
        let Worker {
            boards,
            events,
            rows,
            ..
        } = self;
        let before = rows
            .iter()
            .find(|r| r.found.serial.as_ref() == Some(&write.serial))
            .and_then(|r| r.seen.runs());
        // A board keeps its serial through an update, so its row would keep what was read before.
        let mut forget = |serial: &str| rows.retain(|r| r.found.serial.as_deref() != Some(serial));
        forget(&write.serial);
        let mut serial = write.serial.clone();
        let mut shown = 0;
        let mut begun = false;
        let result = boards.write(write, &mut |step| {
            let event = match step {
                WriteStep::Found => {
                    begun = true;
                    return;
                }
                WriteStep::Percent(percent) if percent <= shown => return,
                WriteStep::Percent(percent) => {
                    shown = percent;
                    Event::Progress(percent)
                }
                WriteStep::Renamed {
                    from,
                    to,
                    converted,
                } => {
                    forget(&to);
                    serial = to.clone();
                    Event::Renamed {
                        from,
                        to,
                        converted,
                    }
                }
            };
            events(Instant::now(), event);
        });
        result.unwrap_or_else(|e| {
            let mut listed = false;
            let look = || -> Result<Option<Seen>> {
                let found = boards.find()?;
                listed = true;
                let board = found.iter().find(|f| f.serial.as_ref() == Some(&serial));
                Ok(board.map(|f| boards.read(f)))
            };
            let known = |look: &Result<Option<Seen>>| {
                matches!(
                    look,
                    Ok(Some(Seen::Dongle { .. } | Seen::Runs(Runs::Loader { .. })))
                )
            };
            let looked = retried(look, known, || boards.pause());
            let mut details = format!("{e:#}");
            let now = looked.unwrap_or_else(|unlisted| {
                if !listed {
                    details = format!("{details}; {unlisted:#}");
                }
                None
            });
            let carried = boards.carried();
            let (before, now) = (before.as_ref(), now.as_ref());
            after_failure(begun, before, now, carried.as_ref(), details)
        })
    }
}

/// How many times a board that is not ready is looked at, a pause apart.
const LOOKS: usize = 5;

/// Looks until `ready` or for the last time, and returns what that look gave.
fn retried<R>(
    mut look: impl FnMut() -> R,
    ready: impl Fn(&R) -> bool,
    mut pause: impl FnMut(),
) -> R {
    let mut looked = look();
    for _ in 1..LOOKS {
        if ready(&looked) {
            break;
        }
        pause();
        looked = look();
    }
    looked
}

/// How far a dongle's log was read, and when.
#[derive(Clone, Copy)]
struct Logged {
    total: u32,
    uptime: Duration,
    at: Instant,
}

impl Logged {
    fn of(status: &Status, at: Instant) -> Logged {
        Logged {
            total: status.events_total,
            uptime: Duration::from_millis(status.uptime_ms),
            at,
        }
    }

    /// The first event a later `status`, asked for at `asked`, counts and this one did not. A restart
    /// begins the log anew.
    fn first_new(&self, status: &Status, asked: Instant) -> u32 {
        // The dongle answers at any time between a request and its reply's arrival, so this is the
        // least time between the two statuses.
        let apart = asked.saturating_duration_since(self.at);
        // The computer's and the dongle's clocks run apart by up to a thousandth.
        let clocks_differ = Duration::from_millis(100) + apart / 1000;
        let uptime = Duration::from_millis(status.uptime_ms);
        let restarted =
            status.events_total < self.total || uptime + clocks_differ < self.uptime + apart;
        if restarted { 0 } else { self.total }
    }
}

/// Whether the dongle logged a pairing from event `from` on, among its first `total`.
fn paired_since<T: Transport>(device: &mut Device<T>, from: u32, total: u32) -> Result<bool> {
    if from == total {
        return Ok(false);
    }
    // The last page can hold events logged since `total` was read, which the next reading counts.
    Ok(device
        .events_between(from, total)?
        .iter()
        .any(|(i, e)| *i < total && matches!(e.detail, Ok(Detail::Paired { .. }))))
}

/// A write can fail after its last step.
fn after_failure(
    begun: bool,
    before: Option<&Runs>,
    now: Option<&Seen>,
    carried: Option<&Carried>,
    details: String,
) -> Wrote {
    let dongle = now.filter(|seen| matches!(seen, Seen::Dongle { .. }));
    if dongle.is_some_and(|d| standing(d, carried) == Standing::Current) {
        Wrote::Done
    } else if !begun {
        Wrote::NotBegun { details }
    } else if dongle.is_some_and(|d| d.runs().as_ref() == before) {
        Wrote::Failed(WriteFailure::Unchanged { details })
    } else {
        Wrote::Failed(WriteFailure::BrokeOff { details })
    }
}

/// A write's percent from that of its conversion, or with `second` of the flash after it.
fn whole_percent(convert: bool, second: bool, percent: u8) -> u8 {
    match (convert, second) {
        (false, _) => percent,
        (true, false) => percent / 2,
        (true, true) => 50 + percent / 2,
    }
}

pub struct Usb;

impl Boards<HidTransport> for Usb {
    fn find(&self) -> Result<Vec<Found>> {
        board::find()
    }

    fn read(&self, found: &Found) -> Seen {
        seen::read(found)
    }

    fn open(&self, serial: &str) -> Result<Device<HidTransport>> {
        dongle::open(Some(serial)).map(|(device, _)| device)
    }

    fn write(&self, write: &Write, report: &mut dyn FnMut(WriteStep)) -> Result<Wrote> {
        let images = images::embedded()?.context("this build of the app carries no firmware")?;
        let files = flashing::carried(images, &write.board, write.bootloader)?;
        let convert = write.convert;
        let mut serial = write.serial.clone();
        if convert {
            let installer = convert::carried_installer(images)?;
            let board = board::pick(board::find()?, Some(&serial))?;
            let runs = board::runs_before_flash(&board)?;
            let conversion = convert::conversion(installer, board, runs)?;
            let work = conversion.work();
            let converted = stepped(
                &work,
                &mut serial,
                |percent| whole_percent(convert, false, percent),
                |step| convert::run(conversion, step),
                report,
            )?;
            let (to, converted) = match converted {
                convert::Converted::Back(to) => (to, true),
                convert::Converted::Refused(to) => (to, false),
                convert::Converted::NotBack => return Ok(Wrote::Failed(WriteFailure::NotBack)),
            };
            report(renamed(&mut serial, to, converted));
            if !converted {
                return Ok(Wrote::Failed(WriteFailure::Unchanged {
                    details: convert::REFUSED.into(),
                }));
            }
        }
        let board = if convert {
            named_board(&serial, board::find, || self.pause())?
        } else {
            board::pick(board::find()?, Some(&serial))?
        };
        let runs = board::runs_before_flash(&board)?;
        let plan = flashing::plan(files, board, runs)?;
        let work = plan.work();
        stepped(
            &work,
            &mut serial,
            |percent| whole_percent(convert, true, percent),
            |step| flashing::run(plan, step),
            report,
        )??;
        Ok(Wrote::Done)
    }

    fn install_access(&self) -> Result<(), AccessFailure> {
        let install = access::udev_install_script();
        // Its own agent would ask in the terminal the app was started from.
        let mut child = Command::new("pkexec")
            .arg("--disable-internal-agent")
            .args(&install.argv)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => AccessFailure::NoPkexec,
                _ => access_failed(e),
            })?;
        let input = install.input.unwrap_or_default().as_bytes();
        let fed = child
            .stdin
            .take()
            .map_or(Ok(()), |mut stdin| stdin.write_all(input));
        let output = child.wait_with_output().map_err(access_failed)?;
        access_outcome(output.status.code(), &output.stderr)?;
        fed.map_err(access_failed)
    }

    fn carried(&self) -> Option<Carried> {
        seen::carried()
    }

    fn pause(&self) {
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn access_failed(error: std::io::Error) -> AccessFailure {
    AccessFailure::Failed {
        details: error.to_string(),
    }
}

/// `code` is `None` when a signal stopped `pkexec`.
fn access_outcome(code: Option<i32>, stderr: &[u8]) -> Result<(), AccessFailure> {
    let details = match (code, String::from_utf8_lossy(stderr).trim()) {
        (Some(0), _) => return Ok(()),
        (Some(126 | 127), _) => return Err(AccessFailure::Refused),
        (Some(code), "") => format!("the commands ended with exit code {code}"),
        (None, "") => "the commands were stopped".into(),
        (_, stderr) => stderr.to_string(),
    };
    Err(AccessFailure::Failed { details })
}

/// The board with `serial` once its bootloader's USB name reads, which can take a moment after it
/// appears.
fn named_board(
    serial: &str,
    mut find: impl FnMut() -> Result<Vec<Found>>,
    pause: impl FnMut(),
) -> Result<Board> {
    let unread = Shown::Unnamed(Unnamed::Unread);
    retried(
        || board::pick(find()?, Some(serial)),
        |board| {
            board
                .as_ref()
                .is_ok_and(|b| !matches!(&b.kind, Kind::Bootloader(shown, _) if *shown == unread))
        },
        pause,
    )
}

/// Runs `run`, which does `work` on the board with `serial`, reporting the percent as time passes
/// and following the board to another serial.
fn stepped<R: Send>(
    work: &Work,
    serial: &mut String,
    whole: impl Fn(u8) -> u8,
    run: impl FnOnce(&mut dyn FnMut(Step)) -> R + Send,
    report: &mut dyn FnMut(WriteStep),
) -> R {
    let started = Instant::now();
    let mut timeline = Timeline::new(work);
    on_thread(run, &mut |step| {
        let now = started.elapsed();
        if let Some(step) = step {
            timeline.step(&step, now);
            match step {
                Step::Found => report(WriteStep::Found),
                Step::RestartedAs { serial: to } => report(renamed(serial, to, false)),
                _ => {}
            }
        }
        report(WriteStep::Percent(whole(timeline.at(now).percent)));
    })
}

fn renamed(serial: &mut String, to: String, converted: bool) -> WriteStep {
    WriteStep::Renamed {
        from: std::mem::replace(serial, to.clone()),
        to,
        converted,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Run(Request),
    /// The dongle to read on every poll, and how often.
    Follow(Option<String>, Pace),
}

/// When to poll, and whom to read.
struct Turns {
    follow: Option<String>,
    pace: Pace,
    /// `None` when a poll is due at once.
    polled: Option<Instant>,
}

impl Turns {
    fn new() -> Turns {
        Turns {
            follow: None,
            pace: Pace::Calm,
            polled: None,
        }
    }

    fn follow(&mut self, serial: Option<String>, pace: Pace) {
        if serial != self.follow {
            self.polled = None;
        }
        self.follow = serial;
        self.pace = pace;
    }

    fn wait(&self, now: Instant) -> Duration {
        let every = match self.pace {
            Pace::Calm => Duration::from_secs(1),
            Pace::Pairing => Duration::from_millis(250),
        };
        self.polled.map_or(Duration::ZERO, |at| {
            (at + every).saturating_duration_since(now)
        })
    }
}

/// Runs a worker on a thread of its own. Each event comes with the time it is about. The thread
/// ends once the returned sender or receiver is dropped, after a write under way, and closes the
/// events as it ends.
pub fn start() -> (Sender<Order>, async_channel::Receiver<(Instant, Event)>) {
    let (orders, queue) = channel();
    let (events, sent) = async_channel::unbounded();
    std::thread::spawn(move || {
        let window = events.clone();
        let worker = Worker::new(Usb, move |at, event| {
            let _ = events.send_blocking((at, event));
        });
        serve(
            worker,
            |wait| queue.recv_timeout(wait),
            || window.is_closed(),
        );
    });
    (orders, sent)
}

/// Runs orders as they come and polls in between, until `gone` or no more can come. `next` waits
/// for an order as long as it is told.
fn serve<T: Transport, B: Boards<T>>(
    mut worker: Worker<T, B>,
    mut next: impl FnMut(Duration) -> Result<Order, RecvTimeoutError>,
    gone: impl Fn() -> bool,
) {
    let mut turns = Turns::new();
    loop {
        let order = next(turns.wait(Instant::now()));
        if gone() {
            return;
        }
        match order {
            Ok(Order::Run(request)) => {
                worker.run(request);
                turns.polled = None;
            }
            // One follows every event and action, so only a change may poll at once.
            Ok(Order::Follow(serial, pace)) => turns.follow(serial, pace),
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                turns.polled = Some(now);
                worker.poll(turns.follow.as_deref(), now);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::mpsc::{Receiver, TryRecvError};

    use anyhow::{anyhow, bail};
    use diagclient::device::testing::{Fake, error_part, parts};
    use diagclient::protocol::testing::{
        edit, events_page, fixture, status_of, status_with_window,
    };
    use diagclient::protocol::{
        Bootloader, Command, DeviceAddr, DeviceKind, ErrorCode, HOLYIOT, HeardDevice, Identity,
        PRO_MICRO, REPORT_LEN, StoredDevice, read_heard,
    };
    use spare_dongle_host::board::State;
    use spare_dongle_host::seen::Speaks;
    use spare_dongle_host::seen::testing::{carried, loader, spare_dongle, unread};

    use super::*;
    use crate::model::testing::{PINNED, counts, identity};
    use crate::model::{Model, Screen};
    use Protocol::{Bluetooth, Nuphy, Unifying};

    type Outcome = (Vec<WriteStep>, Result<Wrote>);

    /// What is plugged in, what each dongle answers, and all that was asked of them.
    struct Desk {
        found: Vec<Found>,
        protocol: Protocol,
        window: PairingWindow,
        log: Vec<Detail>,
        /// Logged right after the next status is read.
        late: Vec<Detail>,
        refused: Option<(Command, ErrorCode)>,
        cut: bool,
        /// The dongle does not answer once it was written, until `silent` is cleared.
        silent_after_write: bool,
        silent: bool,
        identity: Option<Identity>,
        /// How long ago the dongle started, when the test began.
        up: Duration,
        began: Instant,
        /// Why the boards cannot be listed.
        unlisted: Option<&'static str>,
        /// What each pause changes, in order.
        changes: VecDeque<fn(&mut Desk)>,
        write: Option<Outcome>,
        asked: Vec<String>,
        devices_asked: Option<Instant>,
        /// A protocol not running that has devices, and their list.
        elsewhere: Option<(Protocol, Vec<u8>)>,
        polled: Instant,
        sent: Vec<(Instant, Event)>,
    }

    #[derive(Clone)]
    struct Shared(Rc<RefCell<Desk>>);

    struct Cable {
        fake: Fake,
        desk: Shared,
    }

    impl Transport for Cable {
        fn write(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Lost> {
            if self.desk.0.borrow().cut {
                return Err(Lost {
                    doing: "writing to the dongle",
                    cause: "unplugged".into(),
                });
            }
            self.fake.write(report)
        }

        fn read(&mut self, buf: &mut [u8; REPORT_LEN], timeout: Duration) -> Result<bool, Lost> {
            self.fake.read(buf, timeout)
        }

        fn reopen(&mut self) -> Result<(), Lost> {
            self.fake.reopen()
        }
    }

    impl Desk {
        fn answer(&mut self, serial: &str, request: &[u8; REPORT_LEN]) -> Vec<[u8; REPORT_LEN]> {
            let command = Command::from_code(request[0]).unwrap();
            self.asked.push(format!("{serial} {command:?}"));
            if let Some((_, code)) = self.refused.filter(|(c, _)| *c == command) {
                return vec![error_part(request[0], request[1], code as u8)];
            }
            let payload = match command {
                Command::Status => {
                    let total = self.log.len() as u32;
                    self.log.append(&mut self.late);
                    let status = status_with_window(self.protocol, self.window.clone(), total);
                    let uptime = self.up + self.began.elapsed();
                    edit(&status, |s| s.uptime_ms = uptime.as_millis() as u64)
                }
                Command::Devices => {
                    self.devices_asked = Some(Instant::now());
                    let of = Protocol::from_code(request[2]);
                    match &self.elsewhere {
                        _ if of == Some(self.protocol) => fixture("devices.hex"),
                        Some((protocol, list)) if of == Some(*protocol) => list.clone(),
                        _ => vec![0],
                    }
                }
                Command::Heard => fixture("heard.hex"),
                Command::Events => {
                    let from = u32::from_le_bytes(request[2..6].try_into().unwrap());
                    let events: Vec<_> = self.log[from as usize..]
                        .iter()
                        .map(|d| d.event(0, DeviceKind::Keyboard as u8))
                        .collect();
                    events_page(from, &events)
                }
                Command::Protocol => vec![self.protocol as u8, 1],
                _ => Vec::new(),
            };
            parts(request[0], request[1], &payload)
        }
    }

    impl Boards<Cable> for Shared {
        fn find(&self) -> Result<Vec<Found>> {
            let desk = self.0.borrow();
            match desk.unlisted {
                Some(why) => bail!(why),
                None => Ok(desk.found.clone()),
            }
        }

        fn read(&self, found: &Found) -> Seen {
            let mut desk = self.0.borrow_mut();
            let serial = found.serial.as_deref().unwrap();
            desk.asked.push(format!("{serial} read"));
            match &found.kind {
                Kind::Dongle if desk.silent => unread(),
                Kind::Dongle => {
                    spare_dongle(&PRO_MICRO, desk.identity, Speaks::Ours(desk.protocol))
                }
                Kind::Bootloader(shown, _) => loader(shown.clone(), false),
                Kind::Factory(_) => loader(Shown::Stock, true),
            }
        }

        fn open(&self, serial: &str) -> Result<Device<Cable>> {
            let mut desk = self.0.borrow_mut();
            desk.asked.push(format!("{serial} open"));
            if !desk.found.contains(&dongle(serial)) {
                bail!("no dongle found");
            }
            let (answers, serial) = (self.clone(), serial.to_string());
            let fake = Fake::new(move |request| answers.0.borrow_mut().answer(&serial, request));
            let desk = self.clone();
            Ok(Device::numbered_from(Cable { fake, desk }, 0))
        }

        fn write(&self, write: &Write, report: &mut dyn FnMut(WriteStep)) -> Result<Wrote> {
            let (steps, outcome) = {
                let mut desk = self.0.borrow_mut();
                desk.asked.push(format!("{} write", write.serial));
                desk.silent = desk.silent_after_write;
                desk.write.take().unwrap()
            };
            for step in steps {
                report(step);
            }
            self.0
                .borrow_mut()
                .asked
                .push(format!("{} write ended", write.serial));
            outcome
        }

        fn install_access(&self) -> Result<(), AccessFailure> {
            self.0.borrow_mut().asked.push("install access".into());
            Err(AccessFailure::NoPkexec)
        }

        fn carried(&self) -> Option<Carried> {
            Some(carried())
        }

        fn pause(&self) {
            let mut desk = self.0.borrow_mut();
            desk.asked.push("pause".into());
            if let Some(change) = desk.changes.pop_front() {
                change(&mut desk);
            }
        }
    }

    impl Shared {
        fn set(&self, change: impl FnOnce(&mut Desk)) {
            change(&mut self.0.borrow_mut());
        }

        fn worker(&self) -> Worker<Cable, Shared> {
            let sent = self.clone();
            Worker::new(self.clone(), move |at, event| {
                sent.0.borrow_mut().sent.push((at, event));
            })
        }

        /// A time for the next poll at which the boards are due to be listed.
        fn a_second_later(&self) -> Instant {
            let mut desk = self.0.borrow_mut();
            desk.polled += Duration::from_secs(1);
            desk.polled
        }

        /// What was asked since the last call.
        fn asked(&self) -> Vec<String> {
            std::mem::take(&mut self.0.borrow_mut().asked)
        }

        /// The events sent since the last call.
        fn sent(&self) -> Vec<Event> {
            std::mem::take(&mut self.0.borrow_mut().sent)
                .into_iter()
                .map(|(_, event)| event)
                .collect()
        }

        /// The events since the last call but for the boards listed.
        fn told(&self) -> Vec<Event> {
            let mut sent = self.sent();
            sent.retain(|e| !matches!(e, Event::Boards(_)));
            sent
        }

        /// The reading of `serial`, the only event since the last call but for the boards listed.
        fn reading(&self, serial: &str) -> Reading {
            match <[Event; 1]>::try_from(self.told()) {
                Ok(
                    [
                        Event::Read {
                            serial: of,
                            reading,
                        },
                    ],
                ) if of == serial => reading,
                other => panic!("not one reading of {serial}: {other:?}"),
            }
        }
    }

    fn found(serial: &str, kind: Kind) -> Found {
        Found {
            serial: Some(serial.into()),
            kind,
        }
    }

    fn dongle(serial: &str) -> Found {
        found(serial, Kind::Dongle)
    }

    fn bootloader(serial: &str) -> Found {
        found(
            serial,
            Kind::Bootloader(Shown::Stock, format!("/dev/{serial}")),
        )
    }

    const BOOT: Detail = Detail::Boot { reset_cause: 0 };
    const PAIRED: Detail = Detail::Paired {
        own: [1, 2, 3],
        store_err: 0,
    };

    fn desk(protocol: Protocol, found: impl Into<Vec<Found>>) -> Shared {
        Shared(Rc::new(RefCell::new(Desk {
            found: found.into(),
            protocol,
            window: PairingWindow::Closed,
            log: vec![BOOT],
            late: Vec::new(),
            refused: None,
            cut: false,
            silent_after_write: false,
            silent: false,
            identity: None,
            up: Duration::from_secs(3600),
            began: Instant::now(),
            unlisted: None,
            changes: VecDeque::new(),
            write: None,
            asked: Vec::new(),
            devices_asked: None,
            elsewhere: None,
            polled: Instant::now(),
            sent: Vec::new(),
        })))
    }

    fn read_failed(serial: &str) -> Event {
        Event::ReadFailed {
            serial: serial.into(),
        }
    }

    fn pair(serial: &str) -> Request {
        Request::Pair {
            serial: serial.into(),
        }
    }

    fn heard_device() -> HeardDevice {
        read_heard(&fixture("heard.hex")).unwrap().remove(0)
    }

    fn stored_device() -> StoredDevice {
        StoredDevice {
            addr: DeviceAddr::read(Bluetooth, [1; 7]),
            kind: DeviceKind::Mouse,
            name: None,
            slot: None,
            pairing: None,
        }
    }

    fn write(serial: &str) -> Write {
        Write {
            serial: serial.into(),
            board: PRO_MICRO.clone(),
            bootloader: true,
            convert: false,
        }
    }

    fn converted_to(from: &str, to: &str) -> WriteStep {
        WriteStep::Renamed {
            from: from.into(),
            to: to.into(),
            converted: true,
        }
    }

    fn wrote(serial: &str, outcome: Wrote) -> Event {
        Event::Wrote {
            serial: serial.into(),
            outcome,
        }
    }

    fn unchanged(details: &str) -> Wrote {
        Wrote::Failed(WriteFailure::Unchanged {
            details: details.into(),
        })
    }

    fn not_begun(details: &str) -> Wrote {
        Wrote::NotBegun {
            details: details.into(),
        }
    }

    fn broke_off(details: &str) -> Wrote {
        Wrote::Failed(WriteFailure::BrokeOff {
            details: details.into(),
        })
    }

    #[test]
    fn a_poll_reads_the_followed_dongle_only() {
        let desk = desk(Bluetooth, [dongle("A"), dongle("B"), bootloader("C")]);
        let mut w = desk.worker();
        w.poll(None, desk.a_second_later());
        assert_eq!(desk.asked(), ["A read", "B read", "C read"]);
        match desk.sent().as_slice() {
            [Event::Boards(rows)] => assert_eq!(rows.len(), 3),
            other => panic!("not the boards alone: {other:?}"),
        }
        w.poll(Some("B"), desk.a_second_later());
        let sent = desk.sent();
        assert!(
            matches!(
                sent.as_slice(),
                [Event::Boards(_), Event::Read { serial, reading }]
                    if serial == "B" && reading.stored.len() == 2
            ),
            "{sent:?}"
        );
        let asked = desk.asked();
        assert_eq!(asked[..2], ["B open", "B Status"]);
        assert!(asked.iter().all(|a| a.starts_with("B ")), "{asked:?}");
    }

    #[test]
    fn the_device_is_opened_once_across_polls() {
        let desk = desk(Bluetooth, [dongle("A"), dongle("B")]);
        let mut w = desk.worker();
        let opened = |asked: Vec<String>| asked.iter().filter(|a| a.ends_with("open")).count();
        w.poll(Some("A"), desk.a_second_later());
        w.poll(Some("A"), desk.a_second_later());
        w.run(pair("A"));
        assert_eq!(opened(desk.asked()), 1);
        w.poll(Some("B"), desk.a_second_later());
        assert!(desk.asked().contains(&"B open".to_string()));
    }

    #[test]
    fn a_reading_carries_the_time_its_status_was_read() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        let before = Instant::now();
        w.poll(Some("A"), desk.a_second_later());
        let desk = desk.0.borrow();
        let (at, event) = desk.sent.last().expect("nothing was sent");
        assert!(matches!(event, Event::Read { .. }), "{event:?}");
        assert!(before <= *at && *at <= desk.devices_asked.unwrap());
    }

    #[test]
    fn a_reading_counts_the_devices_of_the_protocols_not_running() {
        let desk = desk(Bluetooth, [dongle("A")]);
        desk.set(|d| d.elsewhere = Some((Unifying, fixture("devices.hex"))));
        desk.worker().poll(Some("A"), desk.a_second_later());
        assert_eq!(
            desk.reading("A").elsewhere,
            [(Nuphy, counts(0, 0)), (Unifying, counts(1, 1))]
        );
    }

    #[test]
    fn a_lost_dongle_is_opened_again() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        desk.reading("A");
        desk.set(|d| d.cut = true);
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.told(), [read_failed("A")]);
        desk.set(|d| d.cut = false);
        desk.asked();
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.asked()[0], "A open");
        desk.reading("A");
    }

    #[test]
    fn a_dongle_pulled_out_between_polls_is_opened_again_once_it_returns() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        desk.set(|d| d.found.clear());
        desk.sent();
        desk.asked();
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.sent(), [Event::Boards(vec![]), read_failed("A")]);
        assert_eq!(desk.asked(), [""; 0]);
        desk.set(|d| d.found.push(dongle("A")));
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.asked()[..2], ["A read", "A open"]);
        desk.reading("A");
    }

    #[test]
    fn a_dongle_not_followed_is_not_kept_open() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        w.poll(None, desk.a_second_later());
        desk.asked();
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.asked()[0], "A open");
    }

    #[test]
    fn a_reply_that_fails_keeps_the_device_open() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        desk.set(|d| d.refused = Some((Command::Devices, ErrorCode::Store)));
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.told(), [read_failed("A")]);
        desk.set(|d| d.refused = None);
        desk.asked();
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.asked()[0], "A Status");
        desk.reading("A");
    }

    #[test]
    fn heard_is_read_only_while_picking() {
        let left = Duration::from_secs(20);
        let picking = PairingWindow::Picking {
            closes_in: left,
            sole: None,
        };
        for (window, heard) in [
            (PairingWindow::Closed, 0),
            (PairingWindow::Open { closes_in: left }, 0),
            (PairingWindow::Pairing, 0),
            (picking, 2),
        ] {
            let desk = desk(Bluetooth, [dongle("A")]);
            desk.set(|d| d.window = window.clone());
            desk.worker().poll(Some("A"), desk.a_second_later());
            assert_eq!(desk.reading("A").heard.len(), heard, "{window:?}");
            let asked = desk.asked().contains(&"A Heard".to_string());
            assert_eq!(asked, heard > 0, "{window:?}");
        }
    }

    #[test]
    fn a_switch_closes_the_device() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        desk.asked();
        desk.sent();
        w.run(Request::Switch {
            serial: "A".into(),
            to: Unifying,
        });
        assert_eq!(desk.asked(), ["A Protocol"]);
        assert_eq!(desk.sent(), [Event::SwitchAnswered(Ok(()))]);
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.asked()[0], "A open");
    }

    #[test]
    fn a_refusal_becomes_its_trouble() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        desk.set(|d| d.refused = Some((Command::Pair, ErrorCode::ListFull)));
        w.run(pair("A"));
        assert_eq!(desk.sent(), [Event::PairAnswered(Err(Trouble::ListFull))]);
        desk.set(|d| d.refused = Some((Command::Forget, ErrorCode::Store)));
        w.run(Request::Forget {
            serial: "A".into(),
            device: stored_device(),
        });
        match desk.sent().as_slice() {
            [Event::ForgetAnswered(Err(Trouble::Refused(text)))] => {
                assert!(text.contains("refused Forget"), "{text}");
            }
            other => panic!("not one refusal: {other:?}"),
        }
    }

    #[test]
    fn every_request_is_answered_with_the_board_gone() {
        let desk = desk(Bluetooth, []);
        let mut w = desk.worker();
        let serial = || "A".to_string();
        desk.set(|d| d.write = Some((vec![], Err(anyhow!("no board found")))));
        for request in [
            Request::InstallAccess,
            pair("A"),
            Request::PairWith {
                serial: serial(),
                device: heard_device(),
            },
            Request::Switch {
                serial: serial(),
                to: Nuphy,
            },
            Request::Forget {
                serial: serial(),
                device: stored_device(),
            },
            Request::Write(write("A")),
        ] {
            w.run(request);
        }
        let gone = || Err(Trouble::Unanswered("no dongle found".into()));
        assert_eq!(
            desk.sent(),
            [
                Event::AccessInstalled(Err(AccessFailure::NoPkexec)),
                Event::PairAnswered(gone()),
                Event::PairAnswered(gone()),
                Event::SwitchAnswered(gone()),
                Event::ForgetAnswered(gone()),
                wrote("A", not_begun("no board found")),
            ]
        );
    }

    #[test]
    fn a_request_to_a_dongle_pulled_out_a_moment_ago_is_answered() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        desk.sent();
        desk.set(|d| d.cut = true);
        w.run(pair("A"));
        assert_eq!(
            desk.sent(),
            [Event::PairAnswered(Err(Trouble::Unanswered(
                "writing to the dongle: unplugged".into()
            )))]
        );
    }

    #[test]
    fn a_request_goes_to_its_own_dongle_and_not_to_the_followed_one() {
        let desk = desk(Bluetooth, [dongle("A"), dongle("B")]);
        let mut w = desk.worker();
        w.poll(Some("B"), desk.a_second_later());
        desk.asked();
        w.run(pair("A"));
        w.run(Request::PairWith {
            serial: "A".into(),
            device: heard_device(),
        });
        assert_eq!(desk.asked(), ["A open", "A Pair", "A PairWith"]);
    }

    /// Whether each poll reported a pairing, with the log changed before it.
    fn pairings(desk: &Shared, w: &mut Worker<Cable, Shared>, logs: &[&[Detail]]) -> Vec<bool> {
        logs.iter()
            .map(|log| {
                desk.set(|d| d.log.extend_from_slice(log));
                w.poll(Some("A"), desk.a_second_later());
                desk.reading("A").paired
            })
            .collect()
    }

    #[test]
    fn a_nuphy_pairing_between_two_polls_is_reported_once() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        let logs: [&[Detail]; 5] = [&[], &[Detail::PairingOpened], &[PAIRED, BOOT], &[], &[BOOT]];
        assert_eq!(
            pairings(&desk, &mut w, &logs),
            [false, false, true, false, false]
        );
    }

    #[test]
    fn the_events_are_read_only_once_more_were_logged() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        let mut read = |log: &[Detail]| {
            pairings(&desk, &mut w, &[log]);
            desk.asked().contains(&"A Events".to_string())
        };
        assert_eq!([read(&[]), read(&[]), read(&[BOOT])], [false, false, true]);
    }

    #[test]
    fn a_pairing_logged_during_a_reading_is_reported_once() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        pairings(&desk, &mut w, &[&[]]);
        desk.set(|d| d.late = vec![PAIRED]);
        assert_eq!(
            pairings(&desk, &mut w, &[&[Detail::PairingOpened], &[], &[]]),
            [false, true, false]
        );
    }

    #[test]
    fn no_pairing_is_reported_under_unifying_or_bluetooth() {
        for protocol in [Unifying, Bluetooth] {
            let desk = desk(protocol, [dongle("A")]);
            let mut w = desk.worker();
            assert_eq!(pairings(&desk, &mut w, &[&[], &[PAIRED]]), [false, false]);
            assert!(!desk.asked().contains(&"A Events".to_string()));
        }
    }

    #[test]
    fn a_pairing_from_before_the_first_poll_is_not_reported() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        assert_eq!(pairings(&desk, &mut w, &[&[PAIRED], &[BOOT]]), [false; 2]);
    }

    #[test]
    fn a_pairing_is_still_reported_after_a_failed_poll() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        pairings(&desk, &mut w, &[&[]]);
        desk.set(|d| {
            d.log.push(PAIRED);
            d.refused = Some((Command::Events, ErrorCode::Store));
        });
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.told(), [read_failed("A")]);
        desk.set(|d| {
            d.refused = None;
            d.cut = true;
        });
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(desk.told(), [read_failed("A")]);
        desk.set(|d| d.cut = false);
        assert_eq!(pairings(&desk, &mut w, &[&[], &[]]), [true, false]);
    }

    #[test]
    fn a_pairing_after_a_restart_is_reported() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        pairings(&desk, &mut w, &[&[BOOT, BOOT, BOOT]]);
        desk.set(|d| {
            d.log = vec![BOOT, PAIRED];
            d.up = Duration::ZERO;
        });
        assert_eq!(pairings(&desk, &mut w, &[&[], &[]]), [true, false]);
    }

    #[test]
    fn a_pairing_after_a_restart_is_reported_though_more_was_logged_since() {
        let desk = desk(Nuphy, [dongle("A")]);
        let mut w = desk.worker();
        pairings(&desk, &mut w, &[&[BOOT]]);
        desk.set(|d| {
            d.log = vec![BOOT, PAIRED, BOOT];
            d.up = Duration::ZERO;
        });
        assert_eq!(pairings(&desk, &mut w, &[&[], &[]]), [true, false]);
    }

    #[test]
    fn a_dongle_up_for_less_than_it_would_be_without_a_restart_restarted() {
        let secs = Duration::from_secs;
        let ms = Duration::from_millis;
        let at = Instant::now();
        let logged = Logged {
            total: 5,
            uptime: secs(100),
            at,
        };
        let mut status = status_of(Nuphy);
        status.events_total = 9;
        for (asked, uptime, first) in [
            (secs(10), secs(110), 5),
            (secs(10), secs(110) + ms(5000), 5),
            (secs(10), secs(110) - ms(50), 5),
            (secs(10), secs(105), 0),
            (secs(10), secs(8), 0),
            (secs(36_000), secs(36_100) - secs(30), 5),
            (secs(36_000), secs(35_990), 0),
        ] {
            status.uptime_ms = uptime.as_millis() as u64;
            let first_new = logged.first_new(&status, at + asked);
            assert_eq!(first_new, first, "asked {asked:?}, up {uptime:?}");
        }
        status.events_total = 4;
        status.uptime_ms = 110_000;
        assert_eq!(logged.first_new(&status, at + secs(10)), 0);
    }

    #[test]
    fn each_dongle_keeps_its_own_place_in_its_log() {
        let desk = desk(Nuphy, [dongle("A"), dongle("B")]);
        let mut w = desk.worker();
        pairings(&desk, &mut w, &[&[]]);
        desk.set(|d| d.log.push(PAIRED));
        w.poll(Some("B"), desk.a_second_later());
        assert!(!desk.reading("B").paired);
        assert_eq!(pairings(&desk, &mut w, &[&[]]), [true]);
    }

    #[test]
    fn a_written_board_is_read_anew() {
        let desk = desk(Bluetooth, [dongle("A"), dongle("B")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        desk.sent();
        desk.asked();
        let steps = [0, 40, 40, 30, 41].map(WriteStep::Percent).into();
        desk.set(|d| d.write = Some((steps, Ok(Wrote::Done))));
        w.run(Request::Write(write("A")));
        assert_eq!(
            desk.sent(),
            [
                Event::Progress(40),
                Event::Progress(41),
                wrote("A", Wrote::Done)
            ]
        );
        w.poll(Some("A"), desk.a_second_later());
        assert_eq!(
            desk.asked()[..5],
            ["A write", "A write ended", "A read", "A open", "A Status"]
        );
    }

    const OTHER: Bootloader = Bootloader::Adafruit(None);

    fn before() -> Identity {
        identity([0, 14, 0], OTHER)
    }

    fn written() -> Identity {
        identity([0, 15, 0], PINNED)
    }

    fn answering(identity: Identity) -> Seen {
        spare_dongle(&PRO_MICRO, Some(identity), Speaks::Ours(Bluetooth))
    }

    /// The outcome of a write that failed on the dongle A, which ran `before()`, and what was
    /// asked from the write's end on.
    fn failed_write(desk: &Shared) -> (Wrote, Vec<String>) {
        desk.set(|d| d.write = Some((vec![WriteStep::Found], Err(anyhow!("late")))));
        let mut w = desk.worker();
        let (found, unlisted) = {
            let mut d = desk.0.borrow_mut();
            d.identity.get_or_insert(before());
            let found = std::mem::replace(&mut d.found, vec![dongle("A")]);
            (found, d.unlisted.take())
        };
        let after = desk.0.borrow_mut().identity.replace(before());
        w.poll(None, desk.a_second_later());
        desk.set(|d| {
            d.found = found;
            d.unlisted = unlisted;
            d.identity = after;
        });
        desk.sent();
        desk.asked();
        w.run(Request::Write(write("A")));
        match <[Event; 1]>::try_from(desk.sent()) {
            Ok([Event::Wrote { outcome, .. }]) => (outcome, desk.asked().split_off(2)),
            other => panic!("not one outcome: {other:?}"),
        }
    }

    #[test]
    fn a_failed_write_on_a_dongle_that_answers_changed_nothing() {
        let desk = desk(Bluetooth, [dongle("A"), bootloader("B")]);
        assert_eq!(
            failed_write(&desk),
            (unchanged("late"), vec!["A read".into()])
        );
    }

    #[test]
    fn a_write_that_failed_on_a_dongle_now_up_to_date_is_done() {
        let desk = desk(Bluetooth, [dongle("A")]);
        desk.set(|d| d.identity = Some(written()));
        assert_eq!(failed_write(&desk).0, Wrote::Done);
    }

    #[test]
    fn only_a_dongle_that_runs_what_it_ran_is_unchanged() {
        let runs = answering(before()).runs();
        let why = || "why".to_string();
        let ended = |now: Identity| {
            let now = answering(now);
            after_failure(true, runs.as_ref(), Some(&now), Some(&carried()), why())
        };
        assert_eq!(ended(before()), unchanged("why"));
        assert_eq!(ended(written()), Wrote::Done);
        for partly in [identity([0, 15, 0], OTHER), identity([0, 14, 0], PINNED)] {
            assert_eq!(ended(partly), broke_off("why"));
        }
        let bootloader_behind = answering(identity([0, 15, 0], OTHER));
        assert_eq!(
            after_failure(
                true,
                bootloader_behind.runs().as_ref(),
                Some(&bootloader_behind),
                Some(&carried()),
                why()
            ),
            unchanged("why")
        );
    }

    #[test]
    fn a_write_that_failed_before_its_board_was_found_never_began() {
        let returns: fn(&mut Desk) = |d| d.found.push(dongle("A"));
        for (found, change, runs, outcome) in [
            (vec![], None, before(), not_begun("gone")),
            (vec![], Some(returns), before(), not_begun("gone")),
            (vec![bootloader("A")], None, before(), not_begun("gone")),
            (vec![dongle("A")], None, before(), not_begun("gone")),
            (vec![dongle("A")], None, written(), Wrote::Done),
        ] {
            let desk = desk(Bluetooth, found);
            desk.set(|d| {
                d.write = Some((vec![WriteStep::Percent(1)], Err(anyhow!("gone"))));
                d.changes = change.into_iter().collect();
                d.identity = Some(runs);
            });
            desk.worker().run(Request::Write(write("A")));
            assert_eq!(desk.sent().last(), Some(&wrote("A", outcome)));
        }
    }

    #[test]
    fn a_write_is_told_to_begin_once_its_board_is_found() {
        let work = Work::Convert {
            from: State::Dongle,
            installer: 1000,
        };
        let found = |steps: Vec<Step>| {
            let mut found = 0;
            stepped(
                &work,
                &mut "A".to_string(),
                |percent| percent,
                |report| steps.into_iter().for_each(report),
                &mut |step| found += usize::from(matches!(step, WriteStep::Found)),
            );
            found
        };
        assert_eq!(found(vec![]), 0);
        assert_eq!(found(vec![Step::Found, Step::Converting]), 1);
    }

    #[test]
    fn a_failed_write_on_a_board_in_its_bootloader_broke_off() {
        let desk = desk(Bluetooth, [bootloader("A"), dongle("B")]);
        assert_eq!(
            failed_write(&desk),
            (broke_off("late"), vec!["A read".into()])
        );
    }

    #[test]
    fn a_dongle_that_does_not_answer_yet_is_asked_again() {
        let answers: fn(&mut Desk) = |d| d.silent = false;
        let returns: fn(&mut Desk) = |d| {
            d.found.push(dongle("A"));
            d.silent = false;
        };
        let nothing: fn(&mut Desk) = |_| ();
        for (found, change) in [(vec![dongle("A")], answers), (vec![], returns)] {
            let desk = desk(Bluetooth, found);
            desk.set(|d| {
                d.silent_after_write = true;
                d.changes = [nothing, change].into();
            });
            assert_eq!(failed_write(&desk).0, unchanged("late"));
        }
        let desk = desk(Bluetooth, []);
        let (outcome, asked) = failed_write(&desk);
        assert_eq!(outcome, broke_off("late"));
        assert!(asked.len() >= 3 && asked.iter().all(|a| a == "pause"));
    }

    #[test]
    fn a_listing_that_fails_after_a_failed_write_is_tried_again() {
        let lists: fn(&mut Desk) = |d| d.unlisted = None;
        let desk = desk(Bluetooth, [dongle("A")]);
        desk.set(|d| {
            d.unlisted = Some("no udev");
            d.changes = [lists].into();
        });
        assert_eq!(failed_write(&desk).0, unchanged("late"));
        desk.set(|d| d.unlisted = Some("no udev"));
        assert_eq!(failed_write(&desk).0, broke_off("late; no udev"));

        let gone: fn(&mut Desk) = |d| d.unlisted = Some("no udev");
        desk.set(|d| {
            d.unlisted = None;
            d.found.clear();
            d.changes = [gone].into();
        });
        assert_eq!(failed_write(&desk).0, broke_off("late"));
    }

    #[test]
    fn a_board_that_returned_under_another_serial_is_looked_for_under_it() {
        for (now, outcome) in [
            (dongle("NEW"), Wrote::Done),
            (bootloader("NEW"), broke_off("late")),
        ] {
            let desk = desk(Bluetooth, [now, dongle("OTHER")]);
            desk.set(|d| d.identity = Some(written()));
            let mut w = desk.worker();
            w.poll(None, desk.a_second_later());
            desk.sent();
            desk.asked();
            desk.set(|d| {
                let steps = vec![WriteStep::Found, converted_to("OLD", "NEW")];
                d.write = Some((steps, Err(anyhow!("late"))));
            });
            w.run(Request::Write(write("OLD")));
            assert_eq!(
                desk.sent(),
                [
                    Event::Renamed {
                        from: "OLD".into(),
                        to: "NEW".into(),
                        converted: true
                    },
                    wrote("OLD", outcome)
                ]
            );
            w.poll(None, desk.a_second_later());
            assert_eq!(
                desk.asked(),
                ["OLD write", "OLD write ended", "NEW read", "NEW read"]
            );
        }
    }

    #[test]
    fn a_dongle_restarted_for_its_conversion_is_renamed_before_it_is_converted() {
        let work = Work::Convert {
            from: State::Dongle,
            installer: 1000,
        };
        let mut serial = "RUNNING".to_string();
        let mut renames = Vec::new();
        let mut percents = Vec::new();
        let result: Result<()> = stepped(
            &work,
            &mut serial,
            |percent| percent / 2,
            |report| {
                report(Step::RestartedAs {
                    serial: "NORDIC".into(),
                });
                report(Step::Uploading { done: 1, total: 2 });
                bail!("the upload broke off")
            },
            &mut |step| match step {
                WriteStep::Percent(percent) => percents.push(percent),
                WriteStep::Renamed {
                    from,
                    to,
                    converted,
                } => renames.push((from, to, converted)),
                WriteStep::Found => panic!("nothing was found"),
            },
        );
        assert!(result.is_err());
        assert_eq!(renames, [("RUNNING".into(), "NORDIC".into(), false)]);
        assert_eq!(serial, "NORDIC");
        assert!(percents.is_sorted() && percents.len() >= 2, "{percents:?}");
    }

    #[test]
    fn a_converted_board_is_awaited_until_its_name_reads() {
        let as_shown = |shown: Shown| found("NEW", Kind::Bootloader(shown, "/dev/NEW".into()));
        let unread = || as_shown(Shown::Unnamed(Unnamed::Unread));
        let named = as_shown(Shown::Fork(HOLYIOT.clone()));
        let mut listings = VecDeque::from([
            Ok(vec![unread(), dongle("B")]),
            Err(anyhow!("no udev")),
            Ok(vec![dongle("B")]),
            Ok(vec![named.clone()]),
        ]);
        let board = named_board("NEW", || listings.pop_front().unwrap(), || ());
        assert_eq!(board.unwrap().kind, named.kind);

        let mut pauses = 0;
        let board = named_board("NEW", || Ok(vec![unread()]), || pauses += 1);
        assert_eq!(board.unwrap().kind, unread().kind);
        assert!(pauses >= 3);

        let known = || Ok(vec![dongle("A")]);
        named_board("A", known, || panic!("waited")).unwrap();
    }

    #[test]
    fn access_commands_that_fail_after_the_password_say_why() {
        assert_eq!(access_outcome(Some(0), b""), Ok(()));
        for code in [126, 127] {
            assert_eq!(
                access_outcome(Some(code), b"Not authorized\n"),
                Err(AccessFailure::Refused)
            );
        }
        let failed = |details: &str| {
            Err(AccessFailure::Failed {
                details: details.into(),
            })
        };
        assert_eq!(
            access_outcome(Some(1), b"tee: read-only file system\n"),
            failed("tee: read-only file system")
        );
        assert_eq!(
            access_outcome(Some(2), b""),
            failed("the commands ended with exit code 2")
        );
        assert_eq!(
            access_outcome(None, b" \n"),
            failed("the commands were stopped")
        );
    }

    #[test]
    fn a_listing_that_fails_is_told_and_the_followed_dongle_is_still_read() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        w.poll(Some("A"), desk.a_second_later());
        desk.sent();
        desk.set(|d| d.unlisted = Some("no udev"));
        w.poll(Some("A"), desk.a_second_later());
        let sent = desk.sent();
        assert!(
            matches!(
                sent.as_slice(),
                [Event::ListFailed(why), Event::Read { .. }] if why == "no udev"
            ),
            "{sent:?}"
        );
    }

    #[test]
    fn the_percent_never_goes_down_across_a_conversion() {
        let whole: Vec<u8> = [false, true]
            .into_iter()
            .flat_map(|second| (0..=100).map(move |p| whole_percent(true, second, p)))
            .collect();
        assert!(whole.is_sorted(), "{whole:?}");
        assert_eq!((whole[0], whole[100], whole[201]), (0, 50, 100));
        assert_eq!(whole_percent(false, false, 70), 70);
    }

    /// The kinds of the events since the last call, in order.
    fn kinds(desk: &Shared) -> Vec<&'static str> {
        let kind = |event| match event {
            Event::Boards(_) => "boards",
            Event::ListFailed(_) => "list failed",
            Event::Read { .. } => "read",
            Event::ReadFailed { .. } => "read failed",
            other => panic!("not from a poll: {other:?}"),
        };
        desk.sent().into_iter().map(kind).collect()
    }

    fn after(began: Instant, ms: u64) -> Instant {
        began + Duration::from_millis(ms)
    }

    #[test]
    fn the_boards_are_listed_once_a_second_and_the_dongle_is_read_each_time() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        let began = Instant::now();
        let polls = [0, 250, 500, 750, 1000, 1250, 1999, 2000].map(|ms| {
            w.poll(Some("A"), after(began, ms));
            kinds(&desk)
        });
        let (listed, read) = (vec!["boards", "read"], vec!["read"]);
        assert_eq!(
            polls,
            [
                listed.clone(),
                read.clone(),
                read.clone(),
                read.clone(),
                listed.clone(),
                read.clone(),
                read,
                listed
            ]
        );
    }

    #[test]
    fn a_listing_that_fails_is_tried_again_a_second_later() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        let began = Instant::now();
        w.poll(Some("A"), began);
        kinds(&desk);
        desk.set(|d| d.unlisted = Some("no udev"));
        let polls = [1000, 1250, 2000].map(|ms| {
            w.poll(Some("A"), after(began, ms));
            kinds(&desk)
        });
        let failed = ["list failed", "read"];
        assert_eq!(polls, [&failed[..], &["read"], &failed]);
    }

    #[test]
    fn a_failed_read_lists_the_boards_at_once_and_is_told_after_them() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        let began = Instant::now();
        w.poll(Some("A"), began);
        desk.sent();
        desk.set(|d| d.cut = true);
        w.poll(Some("A"), after(began, 250));
        assert_eq!(kinds(&desk), ["boards", "read failed"]);
        w.poll(Some("A"), after(began, 1250));
        assert_eq!(kinds(&desk), ["boards", "boards", "read failed"]);
        desk.set(|d| d.found.clear());
        w.poll(Some("A"), after(began, 1500));
        assert_eq!(desk.sent(), [Event::Boards(vec![]), read_failed("A")]);
        w.poll(Some("A"), after(began, 1750));
        assert_eq!(kinds(&desk), ["read failed"]);
        w.poll(Some("A"), after(began, 2500));
        assert_eq!(kinds(&desk), ["boards", "read failed"]);
    }

    #[test]
    fn each_request_has_the_boards_listed_at_the_next_poll() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        let began = Instant::now();
        w.poll(Some("A"), began);
        desk.set(|d| d.write = Some((vec![], Ok(Wrote::Done))));
        for request in [
            pair("A"),
            Request::InstallAccess,
            Request::Write(write("A")),
        ] {
            w.run(request.clone());
            desk.sent();
            w.poll(Some("A"), after(began, 10));
            assert_eq!(kinds(&desk), ["boards", "read"], "{request:?}");
        }
    }

    #[test]
    fn a_dongle_pulled_out_after_failed_reads_is_never_one_that_does_not_answer() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let mut w = desk.worker();
        let mut model = Model::new(Some(carried()));
        let began = Instant::now();
        let mut screens = |ms: u64| -> Vec<Screen> {
            w.poll(Some("A"), after(began, ms));
            let now = Duration::from_millis(ms);
            let sent = desk.sent().into_iter();
            sent.map(|event| {
                model.apply(event, now);
                model.screen(now)
            })
            .collect()
        };
        let working = |s: &Screen| matches!(s, Screen::Home(_));
        assert!(working(screens(0).last().unwrap()));
        desk.set(|d| d.cut = true);
        for ms in [250, 500] {
            assert!(screens(ms).iter().all(working));
        }
        desk.set(|d| d.found.clear());
        for ms in [750, 1000, 1250, 1500] {
            let shown = screens(ms);
            assert!(shown.iter().all(|s| *s == Screen::PlugIn), "{shown:?}");
        }
    }

    #[test]
    fn a_poll_is_due_each_second_and_four_times_a_second_while_pairing() {
        let now = Instant::now();
        let mut turns = Turns::new();
        assert_eq!(turns.wait(now), Duration::ZERO);
        turns.polled = Some(now);
        assert_eq!(turns.wait(now), Duration::from_secs(1));
        turns.follow(None, Pace::Pairing);
        assert_eq!(turns.wait(now), Duration::from_millis(250));
        let later = now + Duration::from_millis(300);
        assert_eq!(turns.wait(later), Duration::ZERO);
    }

    #[test]
    fn only_another_dongle_to_follow_is_read_at_once() {
        let now = Instant::now();
        let mut turns = Turns::new();
        turns.follow(Some("A".into()), Pace::Calm);
        turns.polled = Some(now);
        turns.follow(Some("A".into()), Pace::Calm);
        assert_eq!(turns.wait(now), Duration::from_secs(1));
        turns.follow(Some("B".into()), Pace::Calm);
        assert_eq!(turns.wait(now), Duration::ZERO);
        assert_eq!(turns.follow.as_deref(), Some("B"));
    }

    /// The next order sent, or as if the wait for one had passed.
    fn waiting(queue: &Receiver<Order>) -> Result<Order, RecvTimeoutError> {
        queue.try_recv().map_err(|e| match e {
            TryRecvError::Empty => RecvTimeoutError::Timeout,
            TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
        })
    }

    #[test]
    fn requests_waiting_are_answered_in_order_before_the_next_reading() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let (orders, queue) = channel();
        orders
            .send(Order::Follow(Some("A".into()), Pace::Pairing))
            .unwrap();
        orders.send(Order::Run(pair("A"))).unwrap();
        orders
            .send(Order::Run(Request::Forget {
                serial: "A".into(),
                device: stored_device(),
            }))
            .unwrap();
        let sent = desk.clone();
        serve(
            desk.worker(),
            |_| waiting(&queue),
            || {
                let sent = &sent.0.borrow().sent;
                sent.iter().any(|(_, e)| matches!(e, Event::Read { .. }))
            },
        );
        let sent = desk.sent();
        assert!(
            matches!(
                sent.as_slice(),
                [
                    Event::PairAnswered(Ok(())),
                    Event::ForgetAnswered(Ok(())),
                    Event::Boards(_),
                    Event::Read { .. }
                ]
            ),
            "{sent:?}"
        );
    }

    #[test]
    fn a_request_wakes_the_thread_and_a_reading_follows_at_once() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let (orders, queue) = channel();
        orders
            .send(Order::Follow(Some("A".into()), Pace::Calm))
            .unwrap();
        let sent = desk.clone();
        let mut asked = false;
        let worker = Worker::new(desk.clone(), move |at, event| {
            if matches!(event, Event::Read { .. }) && !std::mem::replace(&mut asked, true) {
                orders.send(Order::Run(pair("A"))).unwrap();
            }
            sent.0.borrow_mut().sent.push((at, event));
        });
        let mut waits = Vec::new();
        let next = |wait| {
            waits.push(wait);
            waiting(&queue)
        };
        let sent = desk.clone();
        serve(worker, next, || {
            let sent = &sent.0.borrow().sent;
            let reads = sent.iter().filter(|(_, e)| matches!(e, Event::Read { .. }));
            reads.count() == 2
        });
        let told = desk.told();
        assert!(
            matches!(
                told.as_slice(),
                [
                    Event::Read { .. },
                    Event::PairAnswered(Ok(())),
                    Event::Read { .. }
                ]
            ),
            "{told:?}"
        );
        assert_eq!(waits.len(), 5);
        assert_eq!(waits[3], Duration::ZERO);
    }

    #[test]
    fn a_write_the_window_left_is_finished_and_nothing_starts_after_it() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let steps = vec![WriteStep::Percent(10), WriteStep::Percent(20)];
        desk.set(|d| d.write = Some((steps, Ok(Wrote::Done))));
        let (orders, queue) = channel();
        orders.send(Order::Run(Request::Write(write("A")))).unwrap();
        orders.send(Order::Run(pair("A"))).unwrap();
        let writing = desk.clone();
        serve(
            desk.worker(),
            |_| waiting(&queue),
            || !writing.0.borrow().asked.is_empty(),
        );
        assert_eq!(desk.asked(), ["A write", "A write ended"]);
    }

    #[test]
    fn the_thread_ends_once_no_more_orders_can_come() {
        let desk = desk(Bluetooth, [dongle("A")]);
        let (orders, queue) = channel();
        orders.send(Order::Run(pair("A"))).unwrap();
        drop(orders);
        serve(desk.worker(), |_| waiting(&queue), || false);
        assert_eq!(desk.sent(), [Event::PairAnswered(Ok(()))]);
    }
}
