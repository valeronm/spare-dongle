use std::time::Duration;

use diagclient::protocol::{
    ADDR_LEN, DeviceAddr, PairingWindow, PasskeyEntry, Protocol, StoredDevice,
};
use diagwire::{PAIR_WINDOW_MS, PICK_WINDOW_MS};

use super::dongle::Ask;
use super::{PairStage, Reading, Stopped, Trouble};
use crate::text;

/// A window that had at most this much left when it was seen closed ended by its own clock.
const RAN_OUT: Duration = Duration::from_secs(2);

pub(super) enum Paired {
    Listed(StoredDevice),
    /// A NuPhy keyboard the dongle uses but could not save.
    Unlisted,
}

impl Paired {
    /// NuPhy holds one keyboard.
    fn keyboard(now: &Reading) -> Paired {
        let keyboard = now.stored.first().cloned();
        keyboard.map_or(Paired::Unlisted, Paired::Listed)
    }

    /// As `now` lists it, `None` once a listed device is gone.
    pub(super) fn reread(&self, now: &Reading) -> Option<Paired> {
        match self {
            Paired::Listed(device) => {
                let listed = now.stored.iter().find(|d| d.addr == device.addr);
                listed.cloned().map(Paired::Listed)
            }
            // Nothing was listed when it paired, so a keyboard listed since is this one.
            Paired::Unlisted => Some(Paired::keyboard(now)),
        }
    }
}

pub(super) struct Pairing {
    /// The devices stored since before pairing.
    known: Vec<DeviceAddr>,
    stage: PairStage,
    /// The dongle has not answered the last request, so what it reads as is from before it.
    waiting: bool,
    help: bool,
}

impl Pairing {
    /// Uses a window already open as it is.
    pub(super) fn reached(reading: &Reading) -> (Pairing, Option<Ask>) {
        match open_stage(reading) {
            Some(stage) => (Pairing::at(reading, stage), None),
            None => {
                let (pairing, ask) = Pairing::opened(reading);
                (pairing, Some(ask))
            }
        }
    }

    pub(super) fn opened(reading: &Reading) -> (Pairing, Ask) {
        let mut pairing = Pairing::at(reading, PairStage::Opening);
        let ask = pairing.open();
        (pairing, ask)
    }

    pub(super) fn failed(reading: &Reading) -> Pairing {
        let why = Stopped::Failed;
        Pairing::at(reading, PairStage::Stopped { why })
    }

    fn at(reading: &Reading, stage: PairStage) -> Pairing {
        Pairing {
            known: reading.stored.iter().map(|d| d.addr.clone()).collect(),
            stage,
            waiting: false,
            help: false,
        }
    }

    pub(super) fn stage(&self) -> &PairStage {
        &self.stage
    }

    pub(super) fn help(&self) -> bool {
        self.help
    }

    /// The window may be open.
    pub(super) fn runs(&self) -> bool {
        !matches!(self.stage, PairStage::Stopped { .. })
    }

    /// Moves on to what `now` shows, `elapsed` after `window` was read, and returns what
    /// paired.
    pub(super) fn read(
        &mut self,
        window: &PairingWindow,
        elapsed: Duration,
        now: &Reading,
    ) -> Option<Paired> {
        self.known
            .retain(|addr| now.stored.iter().any(|d| d.addr == *addr));
        if let Some(new) = now.stored.iter().find(|d| !self.known.contains(&d.addr)) {
            return Some(Paired::Listed(new.clone()));
        }
        if self.waiting {
            return None;
        }
        // NuPhy's one keyboard keeps its address when it is paired again.
        if now.paired {
            return Some(Paired::keyboard(now));
        }
        if let Some(stage) = open_stage(now) {
            self.help &= matches!(stage, PairStage::Looking { .. });
            self.stage = stage;
            return None;
        }
        if !self.runs() {
            return None;
        }
        let ran_out = |left: Duration| left.saturating_sub(elapsed) <= RAN_OUT;
        let why = if window.closes_in().is_some_and(ran_out) {
            Stopped::TimeRanOut
        } else {
            Stopped::Failed
        };
        self.stage = PairStage::Stopped { why };
        None
    }

    pub(super) fn answered(&mut self, answer: Result<(), Trouble>) {
        self.waiting = false;
        // A pick refused leaves the window open, which the next reading shows.
        if let (Err(trouble), PairStage::Opening) = (answer, &self.stage) {
            let why = match trouble {
                Trouble::ListFull => Stopped::ListFull,
                Trouble::Refused(text) | Trouble::Unanswered(text) => Stopped::Other(text),
            };
            self.stage = PairStage::Stopped { why };
        }
    }

    pub(super) fn open_help(&mut self) {
        self.help |= matches!(
            self.stage,
            PairStage::Opening | PairStage::Looking { .. } | PairStage::Stopped { .. }
        );
    }

    pub(super) fn close_help(&mut self) {
        self.help = false;
    }

    pub(super) fn try_again(&mut self) -> Option<Ask> {
        self.close_help();
        (!self.runs()).then(|| self.open())
    }

    pub(super) fn start_again(&mut self) -> Option<Ask> {
        matches!(
            self.stage,
            PairStage::Type { .. }
                | PairStage::Click { .. }
                | PairStage::Connecting {
                    start_again: true,
                    ..
                }
        )
        .then(|| self.open())
    }

    pub(super) fn pick(&mut self, addr: [u8; ADDR_LEN]) -> Option<Ask> {
        let PairStage::Looking { heard, .. } = &self.stage else {
            return None;
        };
        let device = heard.iter().find(|d| d.addr == addr)?.clone();
        self.stage = PairStage::Connecting {
            name: device.name.clone(),
            start_again: false,
        };
        self.waiting = true;
        Some(Ask::PairWith(device))
    }

    fn open(&mut self) -> Ask {
        self.stage = PairStage::Opening;
        self.waiting = true;
        Ask::Pair
    }
}

fn open_stage(reading: &Reading) -> Option<PairStage> {
    let protocol = reading.status.protocol();
    let looking = |left: &Duration, sole| PairStage::Looking {
        left: *left,
        whole: whole(protocol),
        heard: reading.heard.clone(),
        sole,
    };
    Some(match &reading.status.pairing_window {
        PairingWindow::Closed => return None,
        PairingWindow::Open { closes_in } => looking(closes_in, None),
        PairingWindow::Picking { closes_in, sole } => {
            looking(closes_in, sole.as_ref().map(|s| s.left))
        }
        PairingWindow::Picked { name, .. } => PairStage::Connecting {
            name: name.clone(),
            start_again: true,
        },
        PairingWindow::Pairing => PairStage::Connecting {
            name: None,
            start_again: false,
        },
        PairingWindow::PasskeyAwaited(awaited) => match awaited.entry {
            PasskeyEntry::Typed => PairStage::Type {
                name: awaited.name.clone(),
                digits: text::code(awaited),
            },
            PasskeyEntry::Clicked { entered } => PairStage::Click {
                right: awaited.right_clicks().collect(),
                done: entered,
            },
        },
    })
}

fn whole(protocol: Protocol) -> Duration {
    Duration::from_millis(u64::from(match protocol {
        Protocol::Bluetooth => PICK_WINDOW_MS,
        Protocol::Unifying | Protocol::Nuphy => PAIR_WINDOW_MS,
    }))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use diagclient::protocol::testing::{awaited, clicked_entered};
    use diagclient::protocol::{
        DeviceKind, HeardDevice, PairingWindow, Protocol, SoleCountdown, StoredDevice,
    };

    use super::super::testing::*;
    use super::super::*;
    use Protocol::{Bluetooth, Nuphy, Unifying};

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn listening(protocol: Protocol, left: u64) -> PairingWindow {
        match protocol {
            Bluetooth => picking(left),
            Unifying | Nuphy => open(left),
        }
    }

    fn looking(protocol: Protocol, left: u64) -> PairStage {
        PairStage::Looking {
            left: secs(left),
            whole: secs(if protocol == Bluetooth { 60 } else { 30 }),
            heard: vec![],
            sole: None,
        }
    }

    fn connecting(name: Option<&str>) -> PairStage {
        let name = name.map(str::to_string);
        PairStage::Connecting {
            name,
            start_again: false,
        }
    }

    /// Bluetooth's wait for a picked device, which the user can end.
    fn waiting_for(name: Option<&str>) -> PairStage {
        let name = name.map(str::to_string);
        PairStage::Connecting {
            name,
            start_again: true,
        }
    }

    fn picked(name: Option<&str>, left: u64) -> PairingWindow {
        PairingWindow::Picked {
            name: name.map(str::to_string),
            closes_in: secs(left),
        }
    }

    fn stopped(why: Stopped) -> PairStage {
        PairStage::Stopped { why }
    }

    fn heard(n: u8, name: Option<&str>) -> HeardDevice {
        HeardDevice {
            addr: [n; 7],
            kind: DeviceKind::Mouse,
            bolt: false,
            signal: -60,
            name: name.map(str::to_string),
        }
    }

    fn hearing(left: u64, devices: &[HeardDevice]) -> Reading {
        Reading {
            heard: devices.to_vec(),
            ..reading(Bluetooth, picking(left), &[])
        }
    }

    fn pairing(protocol: Protocol) -> Model {
        pairing_beside(protocol, &[])
    }

    fn pairing_beside(protocol: Protocol, devices: &[(StoredDevice, bool)]) -> Model {
        let mut m = at_home(reading(protocol, CLOSED, devices));
        assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
        answer(&mut m, Event::PairAnswered(Ok(())));
        read(&mut m, reading(protocol, listening(protocol, 25), devices));
        assert_eq!(stage(&m), looking(protocol, 25));
        m
    }

    fn replacing(connected: bool) -> Model {
        let keyboard = [(air75(1), connected)];
        let mut m = at_home(reading(Nuphy, CLOSED, &keyboard));
        assert_eq!(m.act(Action::AddDevice, T0), []);
        assert_eq!(m.act(Action::Continue, T0), [pair()]);
        answer(&mut m, Event::PairAnswered(Ok(())));
        read(&mut m, reading(Nuphy, open(29), &keyboard));
        m
    }

    fn then(m: &mut Model, protocol: Protocol, window: PairingWindow) {
        assert_eq!(read(m, reading(protocol, window, &[])), []);
    }

    fn unifying(n: u8) -> StoredDevice {
        stored(Unifying, n, DeviceKind::Mouse, Some("M720"))
    }

    #[test]
    fn pairing_is_opened_and_counts_down() {
        for protocol in [Bluetooth, Unifying, Nuphy] {
            let mut m = at_home(reading(protocol, CLOSED, &[]));
            assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
            let opening = PairScreen {
                protocol,
                stage: PairStage::Opening,
            };
            assert_eq!(m.screen(T0), Screen::Pair(opening.clone()));
            then(&mut m, protocol, CLOSED);
            assert_eq!(m.screen(T0), Screen::Pair(opening));
            answer(&mut m, Event::PairAnswered(Ok(())));
            then(&mut m, protocol, listening(protocol, 25));
            assert_eq!(stage(&m), looking(protocol, 25));
            then(&mut m, protocol, listening(protocol, 24));
            assert_eq!(stage(&m), looking(protocol, 24));
        }
    }

    #[test]
    fn an_open_window_is_not_opened_again() {
        for (protocol, window, expected) in [
            (Unifying, open(12), looking(Unifying, 12)),
            (Nuphy, PairingWindow::Pairing, connecting(None)),
            (Bluetooth, picking(40), looking(Bluetooth, 40)),
        ] {
            let mut m = at_home(reading(protocol, window, &[]));
            assert_eq!(m.act(Action::AddDevice, T0), []);
            assert_eq!(stage(&m), expected);
        }
        let mut m = just_set_up();
        then(&mut m, Unifying, open(12));
        m.act(Action::ChooseConnection(Unifying), T0);
        assert_eq!(m.act(Action::Continue, T0), []);
        assert_eq!(stage(&m), looking(Unifying, 12));
    }

    #[test]
    fn pair_pressed_twice_opens_once() {
        let mut m = at_home(reading(Bluetooth, CLOSED, &[]));
        assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
        for action in [
            Action::AddDevice,
            Action::Continue,
            Action::TryAgain,
            Action::StartAgain,
        ] {
            assert_eq!(m.act(action, T0), []);
        }
        answer(&mut m, Event::PairAnswered(Ok(())));
        then(&mut m, Bluetooth, picking(60));
        assert_eq!(m.act(Action::TryAgain, T0), []);
    }

    #[test]
    fn a_heard_device_is_paired_when_picked() {
        let devices = [heard(1, Some("Air75 V2")), heard(2, None)];
        let mut m = pairing(Bluetooth);
        read(&mut m, hearing(41, &devices));
        assert!(matches!(stage(&m), PairStage::Looking { heard, .. } if heard == devices));
        assert_eq!(m.act(Action::PickHeard([3; 7]), T0), []);
        assert_eq!(
            m.act(Action::PickHeard([2; 7]), T0),
            [Request::PairWith {
                serial: "A".into(),
                device: devices[1].clone(),
            }]
        );
        assert_eq!(stage(&m), connecting(None));
        assert_eq!(m.act(Action::PickHeard([1; 7]), T0), []);
        read(&mut m, hearing(40, &devices));
        assert_eq!(stage(&m), connecting(None));
        answer(&mut m, Event::PairAnswered(Ok(())));
        then(&mut m, Bluetooth, picked(Some("MX Master 3S"), 39));
        assert_eq!(stage(&m), waiting_for(Some("MX Master 3S")));
        let devices = [(keys(), false), (master(), false)];
        read(&mut m, reading(Bluetooth, CLOSED, &devices[1..]));
        assert_eq!(
            m.screen(T0),
            paired("MX Master 3S", DeviceKind::Mouse, true)
        );
    }

    #[test]
    fn a_device_no_longer_heard_when_picked_leaves_the_list_open() {
        let mut m = pairing(Bluetooth);
        read(&mut m, hearing(41, &[heard(1, Some("Air75 V2"))]));
        m.act(Action::PickHeard([1; 7]), T0);
        let gone = Trouble::Refused("the dongle has no such device".into());
        answer(&mut m, Event::PairAnswered(Err(gone)));
        read(&mut m, hearing(40, &[]));
        assert_eq!(stage(&m), looking(Bluetooth, 40));
    }

    #[test]
    fn the_only_device_heard_counts_down_to_its_pick() {
        let mut m = pairing(Bluetooth);
        let window = PairingWindow::Picking {
            closes_in: secs(50),
            sole: Some(SoleCountdown {
                name: None,
                left: secs(4),
            }),
        };
        then(&mut m, Bluetooth, window);
        assert!(matches!(stage(&m), PairStage::Looking { sole, .. } if sole == Some(secs(4))));
    }

    #[test]
    fn the_code_is_shown_in_two_groups() {
        for (passkey, digits) in [(482_913, "482 913"), (7, "000 007")] {
            let mut m = pairing(Bluetooth);
            then(&mut m, Bluetooth, awaited(passkey, Some("MX Keys")));
            assert_eq!(
                stage(&m),
                PairStage::Type {
                    name: Some("MX Keys".into()),
                    digits: digits.into(),
                }
            );
        }
    }

    #[test]
    fn the_click_pattern_marks_the_clicks_done() {
        let mut m = pairing(Bluetooth);
        for done in [0, 3, 2, 10] {
            then(
                &mut m,
                Bluetooth,
                clicked_entered(0b10_0110_0001, None, done),
            );
            let right = [1, 0, 0, 1, 1, 0, 0, 0, 0, 1].map(|b| b == 1).to_vec();
            assert_eq!(stage(&m), PairStage::Click { right, done });
        }
    }

    #[test]
    fn a_mistake_starts_again_without_showing_the_old_code() {
        for window in [awaited(1, None), clicked_entered(1, None, 4)] {
            let mut m = pairing(Bluetooth);
            then(&mut m, Bluetooth, window.clone());
            assert_eq!(m.act(Action::StartAgain, T0), [pair()]);
            assert_eq!(m.act(Action::StartAgain, T0), []);
            then(&mut m, Bluetooth, window);
            assert_eq!(stage(&m), PairStage::Opening);
            answer(&mut m, Event::PairAnswered(Ok(())));
            then(&mut m, Bluetooth, picking(60));
            assert_eq!(stage(&m), looking(Bluetooth, 60));
        }
    }

    #[test]
    fn a_window_that_ran_out_says_so() {
        for protocol in [Bluetooth, Unifying, Nuphy] {
            let mut m = pairing(protocol);
            then(&mut m, protocol, listening(protocol, 2));
            for _ in 0..2 {
                then(&mut m, protocol, CLOSED);
                assert_eq!(stage(&m), stopped(Stopped::TimeRanOut));
            }
        }
        let mut m = pairing(Bluetooth);
        then(&mut m, Bluetooth, picked(None, 1));
        then(&mut m, Bluetooth, CLOSED);
        assert_eq!(stage(&m), stopped(Stopped::TimeRanOut));
    }

    #[test]
    fn one_that_closed_early_failed() {
        for (protocol, last) in [
            (Unifying, open(3)),
            (Unifying, PairingWindow::Pairing),
            (Nuphy, PairingWindow::Pairing),
            (Bluetooth, picked(None, 30)),
            (Bluetooth, awaited(1, None)),
        ] {
            let mut m = pairing(protocol);
            then(&mut m, protocol, listening(protocol, 1));
            then(&mut m, protocol, last);
            then(&mut m, protocol, CLOSED);
            assert_eq!(stage(&m), stopped(Stopped::Failed));
        }
    }

    #[test]
    fn a_failed_read_changes_no_stage() {
        let mut m = pairing(Bluetooth);
        then(&mut m, Bluetooth, awaited(482_913, None));
        let before = stage(&m);
        read_failed(&mut m);
        assert_eq!(stage(&m), before);
    }

    #[test]
    fn try_again_opens_pairing_again() {
        for end in [1, 20] {
            let mut m = pairing(Unifying);
            then(&mut m, Unifying, open(end));
            then(&mut m, Unifying, CLOSED);
            assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
            assert_eq!(stage(&m), PairStage::Opening);
            assert_eq!(m.act(Action::TryAgain, T0), []);
            then(&mut m, Unifying, CLOSED);
            assert_eq!(stage(&m), PairStage::Opening);
            answer(&mut m, Event::PairAnswered(Ok(())));
            then(&mut m, Unifying, open(30));
            assert_eq!(stage(&m), looking(Unifying, 30));
        }
    }

    #[test]
    fn a_window_another_program_opens_after_the_end_is_used() {
        let mut m = pairing(Unifying);
        then(&mut m, Unifying, CLOSED);
        then(&mut m, Unifying, open(30));
        assert_eq!(stage(&m), looking(Unifying, 30));
        then(&mut m, Unifying, CLOSED);
        assert_eq!(stage(&m), stopped(Stopped::Failed));
    }

    #[test]
    fn a_full_list_asks_to_forget_first() {
        for protocol in [Bluetooth, Unifying] {
            let devices: Vec<_> = (1..=6)
                .map(|n| (stored(protocol, n, DeviceKind::Mouse, None), false))
                .collect();
            let full = || reading(protocol, CLOSED, &devices);
            let mut m = at_home(full());
            m.act(Action::AddDevice, T0);
            answer(&mut m, Event::PairAnswered(Err(Trouble::ListFull)));
            read(&mut m, full());
            assert_eq!(stage(&m), stopped(Stopped::ListFull));
            m.act(Action::Back, T0);
            assert!(
                matches!(m.screen(T0), Screen::Home(HomeScreen { rows, .. }) if rows.len() == 6)
            );
        }
    }

    #[test]
    fn any_other_refusal_is_told() {
        let mut m = at_home(reading(Unifying, CLOSED, &[]));
        m.act(Action::AddDevice, T0);
        let why = "the radio failed";
        answer(
            &mut m,
            Event::PairAnswered(Err(Trouble::Refused(why.into()))),
        );
        assert_eq!(stage(&m), stopped(Stopped::Other(why.into())));
        assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
    }

    #[test]
    fn a_second_nuphy_keyboard_warns_that_it_replaces_the_first() {
        for (name, keyboard) in [(Some("Air75 V2"), "Air75 V2"), (None, "Keyboard")] {
            let old = stored(Nuphy, 1, DeviceKind::Keyboard, name);
            let mut m = at_home(reading(Nuphy, CLOSED, &[(old.clone(), false)]));
            assert_eq!(m.act(Action::AddDevice, T0), []);
            let keyboard = keyboard.into();
            assert_eq!(stage(&m), PairStage::Replaces { keyboard });
            assert_eq!(m.act(Action::Continue, T0), [pair()]);
            assert_eq!(m.act(Action::Continue, T0), []);
            assert_eq!(stage(&m), PairStage::Opening);
            m.act(Action::Back, T0);
            m.act(Action::AddDevice, T0);
            m.act(Action::Back, T0);
            assert!(matches!(m.screen(T0), Screen::Home(_)));

            m.act(Action::AddDevice, T0);
            read(&mut m, reading(Nuphy, open(30), &[(old, false)]));
            assert!(matches!(stage(&m), PairStage::Replaces { .. }));
            assert_eq!(m.act(Action::Continue, T0), []);
            assert_eq!(stage(&m), looking(Nuphy, 30));
        }
    }

    #[test]
    fn a_new_nuphy_keyboard_replaces_the_paired_one_and_is_the_only_one() {
        let mut m = replacing(true);
        read(&mut m, reading(Nuphy, CLOSED, &[(air75(2), true)]));
        assert_eq!(
            m.screen(T0),
            paired("Air75 V2", DeviceKind::Keyboard, false)
        );
        assert_eq!(m.act(Action::AddDevice, T0), []);
        assert!(matches!(m.screen(T0), Screen::TryIt { .. }));
        m.act(Action::Done, T0);
        assert!(matches!(m.screen(T0), Screen::Home(HomeScreen { rows, .. }) if rows.len() == 1));
    }

    #[test]
    fn a_device_paired_again_is_recognized() {
        for connected_at_first in [false, true] {
            for (window, connected) in [
                (PairingWindow::Pairing, false),
                (CLOSED, false),
                (CLOSED, true),
            ] {
                let mut m = replacing(connected_at_first);
                let again = reading(Nuphy, window, &[(air75(1), connected)]);
                read(&mut m, paired_event(again));
                assert_eq!(
                    m.screen(T0),
                    paired("Air75 V2", DeviceKind::Keyboard, false)
                );
            }
        }

        let mut m = pairing_beside(Unifying, &[(unifying(7), true)]);
        let devices = [(unifying(7), false), (unifying(8), true)];
        read(&mut m, reading(Unifying, CLOSED, &devices));
        assert_eq!(m.screen(T0), paired("M720", DeviceKind::Mouse, true));
    }

    #[test]
    fn a_paired_device_that_wakes_up_is_not_taken_for_a_new_one() {
        for (protocol, device) in [(Unifying, unifying(7)), (Bluetooth, keys())] {
            for (left, why) in [(1, Stopped::TimeRanOut), (20, Stopped::Failed)] {
                let mut m = pairing_beside(protocol, &[(device.clone(), false)]);
                let awake = [(device.clone(), true)];
                read(&mut m, reading(protocol, listening(protocol, left), &awake));
                read(&mut m, reading(protocol, CLOSED, &awake));
                assert_eq!(stage(&m), stopped(why));
            }
        }
        let mut m = replacing(false);
        read(&mut m, reading(Nuphy, open(1), &[(air75(1), true)]));
        read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), true)]));
        assert_eq!(stage(&m), stopped(Stopped::TimeRanOut));
    }

    #[test]
    fn a_nuphy_keyboard_switched_on_after_the_end_is_not_taken_for_a_paired_one() {
        let mut m = replacing(false);
        for connected in [false, true] {
            read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), connected)]));
            assert_eq!(stage(&m), stopped(Stopped::Failed));
        }
    }

    #[test]
    fn a_device_forgotten_meanwhile_and_paired_again_is_recognized() {
        let mut m = pairing_beside(Bluetooth, &[(keys(), false)]);
        then(&mut m, Bluetooth, picking(20));
        read(&mut m, reading(Bluetooth, CLOSED, &[(keys(), false)]));
        assert_eq!(m.screen(T0), paired("MX Keys", DeviceKind::Keyboard, true));
    }

    #[test]
    fn another_device_can_be_paired_after_the_first() {
        let mut m = pairing(Bluetooth);
        read(&mut m, reading(Bluetooth, CLOSED, &[(keys(), true)]));
        assert_eq!(m.screen(T0), paired("MX Keys", DeviceKind::Keyboard, true));
        assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
        answer(&mut m, Event::PairAnswered(Ok(())));
        let picking = reading(Bluetooth, picking(59), &[(keys(), true)]);
        read(&mut m, picking);
        assert_eq!(stage(&m), looking(Bluetooth, 59));
        let two = [(master(), false), (keys(), true)];
        read(&mut m, reading(Bluetooth, CLOSED, &two));
        assert_eq!(
            m.screen(T0),
            paired("MX Master 3S", DeviceKind::Mouse, true)
        );
        m.act(Action::Back, T0);
        assert!(matches!(m.screen(T0), Screen::Home(HomeScreen { rows, .. }) if rows.len() == 2));
    }

    #[test]
    fn the_paired_device_takes_the_name_it_gives_later() {
        let mut m = pairing(Nuphy);
        let unnamed = stored(Nuphy, 1, DeviceKind::Keyboard, None);
        read(&mut m, reading(Nuphy, CLOSED, &[(unnamed, true)]));
        assert_eq!(
            m.screen(T0),
            Screen::TryIt {
                name: None,
                kind: DeviceKind::Keyboard,
                another: false,
            }
        );
        read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), true)]));
        assert_eq!(
            m.screen(T0),
            paired("Air75 V2", DeviceKind::Keyboard, false)
        );
    }

    #[test]
    fn a_device_the_dongle_drops_right_after_pairing_failed() {
        let mut m = pairing(Bluetooth);
        read(&mut m, reading(Bluetooth, CLOSED, &[(keys(), false)]));
        then(&mut m, Bluetooth, CLOSED);
        assert_eq!(stage(&m), stopped(Stopped::Failed));
        assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
    }

    #[test]
    fn pulling_the_dongle_out_drops_the_code() {
        for others in [vec![], vec![stock("B")]] {
            let mut m = pairing(Bluetooth);
            then(&mut m, Bluetooth, awaited(482_913, Some("MX Keys")));
            let alone = others.is_empty();
            boards(&mut m, others, T0);
            assert_eq!(m.screen(T0) == Screen::PlugIn, alone);
            assert_eq!(matches!(m.screen(T0), Screen::Boards(_)), !alone);
            assert_eq!(m.worker_pace(), Pace::Calm);
        }
    }

    #[test]
    fn leaving_goes_home_and_a_device_that_pairs_meanwhile_shows_there() {
        for window in [picking(40), awaited(1, None), PairingWindow::Pairing] {
            let mut m = pairing(Bluetooth);
            then(&mut m, Bluetooth, window.clone());
            assert_eq!(m.act(Action::Back, T0), []);
            assert_eq!(m.screen(T0), HOME);
            assert_eq!(m.act(Action::AddDevice, T0), []);
            m.act(Action::Back, T0);
            read(&mut m, reading(Bluetooth, CLOSED, &[(keys(), true)]));
            assert!(
                matches!(m.screen(T0), Screen::Home(HomeScreen { rows, .. }) if rows.len() == 1)
            );
        }
    }

    #[test]
    fn an_answer_to_an_attempt_that_was_left_does_not_end_the_next() {
        let mut m = at_home(reading(Bluetooth, CLOSED, &[]));
        m.act(Action::AddDevice, T0);
        m.act(Action::Back, T0);
        assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
        let late = Trouble::Unanswered("no answer in time".into());
        answer(&mut m, Event::PairAnswered(Err(late)));
        assert_eq!(stage(&m), PairStage::Opening);
        answer(&mut m, Event::PairAnswered(Ok(())));
        then(&mut m, Bluetooth, picking(60));
        assert_eq!(stage(&m), looking(Bluetooth, 60));
    }

    #[test]
    fn help_leaves_pairing_as_it_is() {
        for protocol in [Bluetooth, Unifying, Nuphy] {
            let mut m = pairing(protocol);
            for leave in [Action::Back, Action::TryAgain] {
                m.act(Action::OpenHelp, T0);
                then(&mut m, protocol, listening(protocol, 20));
                assert_eq!(m.screen(T0), Screen::PairHelp(protocol));
                assert_eq!(m.act(leave, T0), []);
                assert_eq!(stage(&m), looking(protocol, 20));
            }

            m.act(Action::OpenHelp, T0);
            then(&mut m, protocol, CLOSED);
            assert_eq!(m.screen(T0), Screen::PairHelp(protocol));
            m.act(Action::Back, T0);
            assert_eq!(stage(&m), stopped(Stopped::Failed));
            m.act(Action::OpenHelp, T0);
            assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
            assert_eq!(stage(&m), PairStage::Opening);
        }
    }

    #[test]
    fn help_gives_way_to_a_code_and_to_a_paired_device() {
        let mut m = pairing(Bluetooth);
        m.act(Action::OpenHelp, T0);
        then(&mut m, Bluetooth, awaited(1, None));
        assert!(matches!(stage(&m), PairStage::Type { .. }));
        assert_eq!(m.act(Action::OpenHelp, T0), []);
        assert!(matches!(stage(&m), PairStage::Type { .. }));

        let mut m = pairing(Unifying);
        m.act(Action::OpenHelp, T0);
        read(&mut m, reading(Unifying, CLOSED, &[(unifying(7), true)]));
        assert_eq!(m.screen(T0), paired("M720", DeviceKind::Mouse, true));
    }

    #[test]
    fn bluetooth_instead_switches_at_once_when_nothing_stops() {
        let mut m = pairing(Unifying);
        assert_eq!(m.act(Action::UseBluetooth, T0), []);
        m.act(Action::OpenHelp, T0);
        assert_eq!(m.act(Action::UseBluetooth, T0), [switch(Bluetooth)]);
        assert_eq!(m.screen(T0), Screen::Switching { to: Bluetooth });
        assert_eq!(read(&mut m, reading(Bluetooth, CLOSED, &[])), [pair()]);
    }

    #[test]
    fn bluetooth_instead_first_lists_the_devices_that_stop() {
        let mut m = pairing_beside(Unifying, &[(unifying(7), true)]);
        m.act(Action::OpenHelp, T0);
        assert_eq!(m.act(Action::UseBluetooth, T0), []);
        assert_eq!(
            m.screen(T0),
            Screen::Connection(ConnectionScreen {
                running: Unifying,
                chosen: Bluetooth,
                stops: vec!["M720".into()],
                paired: counts(0, 1),
                elsewhere: vec![],
                first: false,
            })
        );
        assert_eq!(m.act(Action::ConfirmSwitch, T0), [switch(Bluetooth)]);
    }

    #[test]
    fn a_picked_device_that_does_not_answer_can_be_given_up() {
        for back in [false, true] {
            let mut m = pairing(Bluetooth);
            for left in [50, 40] {
                then(&mut m, Bluetooth, picked(Some("K380"), left));
                assert_eq!(stage(&m), waiting_for(Some("K380")));
                assert_eq!(m.act(Action::TryAgain, T0), []);
            }
            if back {
                m.act(Action::Back, T0);
                assert_eq!(m.act(Action::AddDevice, T0), []);
                assert_eq!(stage(&m), waiting_for(Some("K380")));
            }
            assert_eq!(m.act(Action::StartAgain, T0), [pair()]);
            assert_eq!(stage(&m), PairStage::Opening);
            assert_eq!(m.act(Action::StartAgain, T0), []);
            then(&mut m, Bluetooth, picked(Some("K380"), 39));
            assert_eq!(stage(&m), PairStage::Opening);
            answer(&mut m, Event::PairAnswered(Ok(())));
            then(&mut m, Bluetooth, picking(60));
            assert_eq!(stage(&m), looking(Bluetooth, 60));
        }
    }

    #[test]
    fn a_pick_cannot_be_given_up_before_it_is_answered() {
        let mut m = pairing(Bluetooth);
        read(&mut m, hearing(41, &[heard(1, None)]));
        m.act(Action::PickHeard([1; 7]), T0);
        assert_eq!(stage(&m), connecting(None));
        assert_eq!(m.act(Action::StartAgain, T0), []);
        assert_eq!(stage(&m), connecting(None));
    }

    #[test]
    fn a_list_that_changed_before_the_click_pairs_no_other_device() {
        let (first, second) = (heard(1, Some("K380")), heard(2, Some("K380")));
        let mut m = pairing(Bluetooth);
        read(&mut m, hearing(41, &[first, second.clone()]));
        read(&mut m, hearing(40, std::slice::from_ref(&second)));
        assert_eq!(m.act(Action::PickHeard([1; 7]), T0), []);
        assert!(matches!(stage(&m), PairStage::Looking { .. }));
        assert_eq!(
            m.act(Action::PickHeard([2; 7]), T0),
            [Request::PairWith {
                serial: "A".into(),
                device: second,
            }]
        );
    }

    #[test]
    fn pairing_right_after_a_device_paired_opens_a_new_window() {
        for protocol in [Bluetooth, Unifying] {
            for by_home in [false, true] {
                let new = stored(protocol, 7, DeviceKind::Mouse, None);
                let mut m = pairing(protocol);
                let window = listening(protocol, 20);
                read(&mut m, reading(protocol, window, &[(new.clone(), false)]));
                assert!(matches!(m.screen(T0), Screen::TryIt { .. }));
                if by_home {
                    m.act(Action::Done, T0);
                }
                assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
                assert_eq!(stage(&m), PairStage::Opening);
            }
        }
        let mut m = pairing(Bluetooth);
        let new = [(keys(), true)];
        read(&mut m, reading(Bluetooth, CLOSED, &new));
        read(&mut m, reading(Bluetooth, picking(50), &new));
        assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
    }

    #[test]
    fn a_window_opened_again_after_a_device_paired_is_used_from_home() {
        let mut m = pairing(Bluetooth);
        let new = [(keys(), true)];
        read(&mut m, reading(Bluetooth, CLOSED, &new));
        read(&mut m, reading(Bluetooth, picking(50), &new));
        m.act(Action::Done, T0);
        assert_eq!(m.act(Action::AddDevice, T0), []);
        assert_eq!(stage(&m), looking(Bluetooth, 50));
    }

    #[test]
    fn a_window_that_ran_out_between_failed_reads_says_so() {
        for (gap_ms, why) in [
            (7_999, Stopped::Failed),
            (8_000, Stopped::TimeRanOut),
            (60_000, Stopped::TimeRanOut),
        ] {
            for protocol in [Bluetooth, Unifying, Nuphy] {
                let mut m = pairing(protocol);
                let listening = reading(protocol, listening(protocol, 10), &[]);
                read_at(&mut m, listening, 1_000);
                read_failed(&mut m);
                read_at(&mut m, reading(protocol, CLOSED, &[]), 1_000 + gap_ms);
                assert_eq!(stage(&m), stopped(why.clone()), "{gap_ms}");
            }
        }
    }

    #[test]
    fn an_old_nuphy_keyboard_back_as_the_window_ends_is_not_taken_for_a_paired_one() {
        for (window, gap_ms, why) in [
            (open(20), 250, Stopped::Failed),
            (open(20), 20_000, Stopped::TimeRanOut),
            (open(1), 250, Stopped::TimeRanOut),
            (PairingWindow::Pairing, 250, Stopped::Failed),
        ] {
            let mut m = replacing(false);
            read(&mut m, reading(Nuphy, window, &[(air75(1), false)]));
            read_failed(&mut m);
            let back = reading(Nuphy, CLOSED, &[(air75(1), true)]);
            read_at(&mut m, back, gap_ms);
            assert_eq!(stage(&m), stopped(why));
        }
    }

    #[test]
    fn an_attempt_the_dongle_ends_by_itself_is_waited_out() {
        for protocol in [Unifying, Nuphy] {
            let mut m = pairing(protocol);
            then(&mut m, protocol, PairingWindow::Pairing);
            assert_eq!(m.act(Action::StartAgain, T0), []);
            assert_eq!(stage(&m), connecting(None));
            then(&mut m, protocol, CLOSED);
            assert_eq!(stage(&m), stopped(Stopped::Failed));
            assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
        }
    }

    #[test]
    fn a_unifying_device_in_use_is_not_taken_for_the_one_that_failed_to_pair() {
        let used = [(stored(Unifying, 1, DeviceKind::Mouse, None), true)];
        let mut m = at_home(reading(Unifying, CLOSED, &used));
        m.act(Action::AddDevice, T0);
        answer(&mut m, Event::PairAnswered(Ok(())));
        read(&mut m, reading(Unifying, PairingWindow::Pairing, &used));
        read(&mut m, reading(Unifying, CLOSED, &used));
        assert_eq!(stage(&m), stopped(Stopped::Failed));
    }

    #[test]
    fn a_pairing_logged_before_the_request_is_answered_does_not_count() {
        let mut m = replacing(false);
        let keyboard = [(air75(1), true)];
        read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), false)]));
        assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
        read(&mut m, paired_event(reading(Nuphy, CLOSED, &keyboard)));
        assert_eq!(stage(&m), PairStage::Opening);
        answer(&mut m, Event::PairAnswered(Ok(())));
        read(&mut m, reading(Nuphy, open(30), &keyboard));
        assert_eq!(stage(&m), looking(Nuphy, 30));
        read(&mut m, paired_event(reading(Nuphy, CLOSED, &keyboard)));
        assert!(matches!(m.screen(T0), Screen::TryIt { .. }));
    }

    #[test]
    fn a_pairing_logged_after_the_end_still_counts() {
        let mut m = replacing(false);
        let keyboard = [(air75(1), false)];
        read(&mut m, reading(Nuphy, CLOSED, &keyboard));
        assert_eq!(stage(&m), stopped(Stopped::Failed));
        read(&mut m, paired_event(reading(Nuphy, CLOSED, &keyboard)));
        assert!(matches!(m.screen(T0), Screen::TryIt { .. }));
    }

    fn unsaved() -> Screen {
        Screen::TryIt {
            name: None,
            kind: DeviceKind::Keyboard,
            another: false,
        }
    }

    #[test]
    fn a_keyboard_paired_but_not_saved_can_be_tried() {
        let mut beside = replacing(false);
        let pairs = PairingWindow::Pairing;
        read(&mut beside, reading(Nuphy, pairs, &[(air75(1), false)]));
        for mut m in [pairing(Nuphy), beside] {
            read(&mut m, paired_event(reading(Nuphy, CLOSED, &[])));
            assert_eq!(m.screen(T0), unsaved());
            then(&mut m, Nuphy, CLOSED);
            assert_eq!(m.screen(T0), unsaved());
            assert_eq!(m.act(Action::Done, T0), []);
            assert!(
                matches!(m.screen(T0), Screen::Home(HomeScreen { rows, .. }) if rows.is_empty())
            );
            then(&mut m, Nuphy, CLOSED);
            assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
        }
    }

    #[test]
    fn a_keyboard_listed_after_it_was_paired_starts_nothing_over() {
        for by_home in [false, true] {
            let mut m = pairing(Nuphy);
            read(&mut m, paired_event(reading(Nuphy, CLOSED, &[])));
            if by_home {
                m.act(Action::Done, T0);
            }
            let listed = reading(Nuphy, CLOSED, &[(air75(1), true)]);
            assert_eq!(read(&mut m, listed), []);
            if by_home {
                assert!(
                    matches!(m.screen(T0), Screen::Home(HomeScreen { rows, .. }) if rows.len() == 1)
                );
            } else {
                assert_eq!(
                    m.screen(T0),
                    paired("Air75 V2", DeviceKind::Keyboard, false)
                );
            }
        }
    }

    #[test]
    fn an_attempt_before_trying_again_does_not_count_for_the_next() {
        let mut m = replacing(false);
        read(
            &mut m,
            reading(Nuphy, PairingWindow::Pairing, &[(air75(1), false)]),
        );
        read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), false)]));
        assert_eq!(m.act(Action::TryAgain, T0), [pair()]);
        answer(&mut m, Event::PairAnswered(Ok(())));
        read(&mut m, reading(Nuphy, open(20), &[(air75(1), false)]));
        read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), true)]));
        assert_eq!(stage(&m), stopped(Stopped::Failed));
    }

    #[test]
    fn a_full_list_pairs_again_once_a_device_is_forgotten() {
        for protocol in [Bluetooth, Unifying] {
            let device = stored(protocol, 1, DeviceKind::Mouse, None);
            let mut m = at_home(reading(protocol, CLOSED, &[(device, false)]));
            m.act(Action::AddDevice, T0);
            answer(&mut m, Event::PairAnswered(Err(Trouble::ListFull)));
            m.act(Action::Back, T0);
            ask_forget(&mut m, 0);
            m.act(Action::Forget, T0);
            answer(&mut m, Event::ForgetAnswered(Ok(())));
            assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
            answer(&mut m, Event::PairAnswered(Ok(())));
            then(&mut m, protocol, listening(protocol, 30));
            assert_eq!(stage(&m), looking(protocol, 30));
        }
    }

    #[test]
    fn pairing_polls_faster() {
        let mut m = at_home(reading(Unifying, CLOSED, &[]));
        assert_eq!(m.worker_pace(), Pace::Calm);
        m.act(Action::AddDevice, T0);
        assert_eq!(m.worker_pace(), Pace::Pairing);
        answer(&mut m, Event::PairAnswered(Ok(())));
        then(&mut m, Unifying, open(30));
        m.act(Action::OpenHelp, T0);
        assert_eq!(m.worker_pace(), Pace::Pairing);
        then(&mut m, Unifying, CLOSED);
        assert_eq!(m.worker_pace(), Pace::Calm);
        m.act(Action::TryAgain, T0);
        assert_eq!(m.worker_pace(), Pace::Pairing);
        m.act(Action::Back, T0);
        assert_eq!(m.worker_pace(), Pace::Calm);
    }
}
