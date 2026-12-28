use std::time::Duration;

use diagclient::protocol::{DeviceKind, HeardDevice, PairingWindow, Protocol, StoredDevice};
use spare_dongle_host::board::RESTART_WAIT;

use super::home::{Forgetting, rows};
use super::pairing::{Paired, Pairing};
use super::{
    Action, ConnectionScreen, HomeScreen, KindCounts, PairScreen, PairStage, Reading, Screen,
    Trouble,
};
use crate::text;

/// The picked board while it runs SpareDongle, and where the user is with it.
pub(super) enum Dongle {
    Unread {
        /// It was set up a moment ago, so its connection may be yet to be chosen.
        setup: bool,
    },
    /// It restarts, so both its absence and a failed read are expected.
    Switching(Switch),
    Live(Box<Live>),
}

pub(super) struct Switch {
    to: Protocol,
    then_pair: bool,
    state: SwitchState,
}

enum SwitchState {
    Asked {
        since: Duration,
    },
    /// It was refused or its answer was lost, so the dongle's next reading tells how it ended.
    Troubled {
        since: Duration,
        trouble: Trouble,
    },
    Failed(Trouble),
}

pub(super) struct Live {
    reading: Reading,
    read_at: Duration,
    place: Place,
}

enum Place {
    Home(Option<Forgetting>),
    Connection { chosen: Protocol, first: bool },
    Replaces { keyboard: String },
    Pair(Pairing),
    TryIt(Paired),
}

pub(super) enum Ask {
    Pair,
    PairWith(HeardDevice),
    Switch(Protocol),
    Forget(StoredDevice),
}

enum Next {
    Ask(Ask),
    Switch { to: Protocol, then_pair: bool },
}

impl Switch {
    fn failed(&self, now: Duration) -> bool {
        match self.state {
            SwitchState::Asked { since } | SwitchState::Troubled { since, .. } => {
                now.saturating_sub(since) >= RESTART_WAIT
            }
            SwitchState::Failed(_) => true,
        }
    }

    fn screen(&self, present: bool, now: Duration) -> Screen {
        let to = self.to;
        if !self.failed(now) {
            return Screen::Switching { to };
        }
        let trouble = match &self.state {
            SwitchState::Asked { .. } => None,
            SwitchState::Troubled { trouble, .. } | SwitchState::Failed(trouble) => {
                Some(trouble.clone())
            }
        };
        Screen::SwitchFailed {
            to,
            trouble,
            present,
        }
    }
}

impl Dongle {
    pub(super) fn read(&mut self, reading: Reading, now: Duration) -> Option<Ask> {
        match self {
            Dongle::Unread { setup } => {
                let place = if *setup && reading.stored.is_empty() {
                    Place::Connection {
                        chosen: Protocol::Bluetooth,
                        first: true,
                    }
                } else {
                    Place::Home(None)
                };
                *self = Dongle::Live(Box::new(Live {
                    reading,
                    read_at: now,
                    place,
                }));
                None
            }
            Dongle::Switching(switch) if reading.status.protocol() == switch.to => {
                let then_pair = switch.then_pair;
                let mut live = Live {
                    reading,
                    read_at: now,
                    place: Place::Home(None),
                };
                let ask = if then_pair { live.pair() } else { None };
                *self = Dongle::Live(Box::new(live));
                ask
            }
            Dongle::Switching(switch) => {
                if let SwitchState::Troubled { trouble, .. } = &switch.state {
                    switch.state = SwitchState::Failed(trouble.clone());
                }
                None
            }
            Dongle::Live(live) => {
                live.read(reading, now);
                None
            }
        }
    }

    /// The board is gone, or no longer a dongle the app can talk to.
    pub(super) fn lost(&mut self) {
        if let Dongle::Live(_) = self {
            *self = Dongle::Unread { setup: false };
        }
    }

    pub(super) fn act(&mut self, action: Action, now: Duration) -> Option<Ask> {
        match self {
            Dongle::Unread { .. } => None,
            Dongle::Switching(switch) if switch.failed(now) => match action {
                Action::TryAgain => {
                    switch.state = SwitchState::Asked { since: now };
                    Some(Ask::Switch(switch.to))
                }
                Action::Back => {
                    *self = Dongle::Unread { setup: false };
                    None
                }
                _ => None,
            },
            Dongle::Switching(_) => None,
            Dongle::Live(live) => match live.act(action)? {
                Next::Ask(ask) => Some(ask),
                Next::Switch { to, then_pair } => {
                    *self = Dongle::Switching(Switch {
                        to,
                        then_pair,
                        state: SwitchState::Asked { since: now },
                    });
                    Some(Ask::Switch(to))
                }
            },
        }
    }

    pub(super) fn pair_answered(&mut self, answer: Result<(), Trouble>) {
        if let Dongle::Live(live) = self
            && let Place::Pair(pairing) = &mut live.place
        {
            pairing.answered(answer);
        }
    }

    pub(super) fn switch_answered(&mut self, answer: Result<(), Trouble>) {
        if let Dongle::Switching(switch) = self
            && let SwitchState::Asked { since } = switch.state
            && let Err(trouble) = answer
        {
            switch.state = SwitchState::Troubled { since, trouble };
        }
    }

    pub(super) fn forget_answered(&mut self, answer: Result<(), Trouble>) {
        if let Dongle::Live(live) = self
            && let Place::Home(Some(forgetting)) = &mut live.place
            && forgetting.waits()
        {
            match answer {
                Ok(()) => {
                    live.reading.stored.retain(|d| !forgetting.is_of(d));
                    live.place = Place::Home(None);
                }
                Err(trouble) => forgetting.refused(trouble),
            }
        }
    }

    pub(super) fn switches(&self) -> bool {
        matches!(self, Dongle::Switching(_))
    }

    pub(super) fn pairs(&self) -> bool {
        matches!(self, Dongle::Live(live) if matches!(&live.place, Place::Pair(p) if p.runs()))
    }

    pub(super) fn screen(&self, update: Option<bool>, present: bool, now: Duration) -> Screen {
        match self {
            Dongle::Unread { .. } => Screen::Starting,
            Dongle::Switching(switch) => switch.screen(present, now),
            Dongle::Live(live) => live.screen(update),
        }
    }
}

impl Live {
    fn read(&mut self, reading: Reading, at: Duration) {
        let elapsed = at.saturating_sub(self.read_at);
        self.read_at = at;
        let before = std::mem::replace(&mut self.reading, reading);
        let now = &self.reading;
        if before.status.protocol() != now.status.protocol() {
            self.place = Place::Home(None);
            return;
        }
        let next = match &mut self.place {
            Place::Pair(pairing) => pairing
                .read(&before.status.pairing_window, elapsed, now)
                .map(Place::TryIt),
            // The dongle forgets a device right after pairing when it cannot use it.
            Place::TryIt(paired) => match paired.reread(now) {
                Some(reread) => {
                    *paired = reread;
                    None
                }
                None => Some(Place::Pair(Pairing::failed(now))),
            },
            Place::Home(Some(forgetting)) if !now.stored.iter().any(|d| forgetting.is_of(d)) => {
                Some(Place::Home(None))
            }
            Place::Home(_) | Place::Connection { .. } | Place::Replaces { .. } => None,
        };
        if let Some(place) = next {
            // A pairing closes the window, and its status may have been read just before.
            if let Place::TryIt(_) = place {
                self.reading.status.pairing_window = PairingWindow::Closed;
            }
            self.place = place;
        }
    }

    fn act(&mut self, action: Action) -> Option<Next> {
        let running = self.reading.status.protocol();
        let ask = match (action, &mut self.place) {
            (Action::AddDevice, Place::Home(asked)) if !asks(asked) => self.pair(),
            (Action::AddDevice, Place::TryIt(_)) if another(running) => {
                let (pairing, ask) = Pairing::opened(&self.reading);
                self.place = Place::Pair(pairing);
                Some(ask)
            }
            (Action::ChangeConnection, Place::Home(asked)) if !asks(asked) => {
                self.place = Place::Connection {
                    chosen: running,
                    first: false,
                };
                None
            }
            (Action::AskForget(addr), Place::Home(forgetting @ None)) => {
                *forgetting = self
                    .reading
                    .stored
                    .iter()
                    .find(|d| d.addr == addr)
                    .cloned()
                    .map(Forgetting::new);
                None
            }
            (Action::Forget, Place::Home(Some(forgetting))) => forgetting.confirm(),
            (Action::Cancel, Place::Home(forgetting)) if asks(forgetting) => {
                *forgetting = None;
                None
            }
            (Action::ChooseConnection(protocol), Place::Connection { chosen, .. }) => {
                *chosen = protocol;
                None
            }
            (
                Action::Continue,
                Place::Connection {
                    chosen,
                    first: true,
                },
            ) => {
                let to = *chosen;
                if to != running {
                    let then_pair = true;
                    return Some(Next::Switch { to, then_pair });
                }
                self.pair()
            }
            (
                Action::ConfirmSwitch,
                Place::Connection {
                    chosen,
                    first: false,
                },
            ) => {
                let to = *chosen;
                if to != running {
                    let then_pair = false;
                    return Some(Next::Switch { to, then_pair });
                }
                self.place = Place::Home(None);
                None
            }
            (Action::Continue, Place::Replaces { .. }) => self.open_pairing(),
            (Action::OpenHelp, Place::Pair(pairing)) => {
                pairing.open_help();
                None
            }
            (Action::Back, Place::Pair(pairing)) if pairing.help() => {
                pairing.close_help();
                None
            }
            (Action::UseBluetooth, Place::Pair(pairing))
                if pairing.help() && running != Protocol::Bluetooth =>
            {
                let to = Protocol::Bluetooth;
                if self.reading.stored.is_empty() {
                    let then_pair = true;
                    return Some(Next::Switch { to, then_pair });
                }
                self.place = Place::Connection {
                    chosen: to,
                    first: false,
                };
                None
            }
            (Action::TryAgain, Place::Pair(pairing)) => pairing.try_again(),
            (Action::StartAgain, Place::Pair(pairing)) => pairing.start_again(),
            (Action::PickHeard(addr), Place::Pair(pairing)) => pairing.pick(addr),
            (Action::Back, _) | (Action::Done, Place::TryIt(_)) => {
                self.place = Place::Home(None);
                None
            }
            _ => None,
        };
        ask.map(Next::Ask)
    }

    /// NuPhy holds one keyboard, so a second is paired only after a warning.
    fn pair(&mut self) -> Option<Ask> {
        match self.reading.stored.first() {
            Some(keyboard) if !another(self.reading.status.protocol()) => {
                self.place = Place::Replaces {
                    keyboard: name(keyboard),
                };
                None
            }
            _ => self.open_pairing(),
        }
    }

    fn open_pairing(&mut self) -> Option<Ask> {
        let (pairing, ask) = Pairing::reached(&self.reading);
        self.place = Place::Pair(pairing);
        ask
    }

    fn screen(&self, update: Option<bool>) -> Screen {
        let protocol = self.reading.status.protocol();
        let pair = |stage| Screen::Pair(PairScreen { protocol, stage });
        match &self.place {
            Place::Home(forgetting) => Screen::Home(HomeScreen {
                rows: rows(&self.reading, forgetting.as_ref()),
                connection: protocol,
                update,
                dialog: forgetting.as_ref().and_then(|f| f.dialog(&self.reading)),
                radio_failed: self.reading.status.radio_failed,
            }),
            Place::Connection { chosen, first } => Screen::Connection(ConnectionScreen {
                running: protocol,
                chosen: *chosen,
                stops: if *chosen == protocol {
                    Vec::new()
                } else {
                    self.reading.stored.iter().map(name).collect()
                },
                paired: KindCounts::of(&self.reading.stored),
                elsewhere: self.reading.elsewhere.clone(),
                first: *first,
            }),
            Place::Replaces { keyboard } => pair(PairStage::Replaces {
                keyboard: keyboard.clone(),
            }),
            Place::Pair(pairing) if pairing.help() => Screen::PairHelp(protocol),
            Place::Pair(pairing) => pair(pairing.stage().clone()),
            Place::TryIt(paired) => {
                let (name, kind) = match paired {
                    Paired::Listed(device) => (device.name.clone(), device.kind),
                    Paired::Unlisted => (None, DeviceKind::Keyboard),
                };
                Screen::TryIt {
                    name,
                    kind,
                    another: another(protocol),
                }
            }
        }
    }
}

/// Whether a question covers Home.
fn asks(forgetting: &Option<Forgetting>) -> bool {
    forgetting.as_ref().is_some_and(|f| !f.waits())
}

/// Whether a dongle on `protocol` can hold more than one device.
fn another(protocol: Protocol) -> bool {
    protocol != Protocol::Nuphy
}

pub(super) fn name(device: &StoredDevice) -> String {
    text::device_name(device.name.as_deref(), device.kind)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use anyhow::anyhow;
    use diagclient::device::Refused;
    use diagclient::protocol::{Command, DeviceKind, ErrorCode, PairingWindow, Protocol};
    use spare_dongle_host::board::{Kind, RESTART_WAIT};
    use spare_dongle_host::seen::testing::unread;
    use spare_dongle_host::seen::{Row, Seen};

    use super::super::testing::*;
    use super::super::*;
    use crate::page::connections;
    use Protocol::{Bluetooth, Nuphy, Unifying};

    const LIMIT: Duration = RESTART_WAIT;
    const JUST_BEFORE: Duration = LIMIT.saturating_sub(Duration::from_millis(1));

    fn switched(m: &mut Model, protocol: Protocol) -> Vec<Request> {
        read(m, reading(protocol, CLOSED, &[]))
    }

    fn switching(to: Protocol) -> Screen {
        Screen::Switching { to }
    }

    fn switch_failed(trouble: Option<Trouble>, present: bool) -> Screen {
        Screen::SwitchFailed {
            to: Unifying,
            trouble,
            present,
        }
    }

    fn opening(protocol: Protocol) -> Screen {
        let stage = PairStage::Opening;
        Screen::Pair(PairScreen { protocol, stage })
    }

    fn connection(chosen: Protocol, stops: &[&str]) -> Screen {
        Screen::Connection(ConnectionScreen {
            running: Bluetooth,
            paired: counts(1, 1),
            chosen,
            stops: stops.iter().map(|s| s.to_string()).collect(),
            elsewhere: vec![],
            first: false,
        })
    }

    fn both() -> Reading {
        reading(Bluetooth, CLOSED, &[(keys(), true), (master(), false)])
    }

    fn start_switch(m: &mut Model, to: Protocol) {
        m.act(Action::ChangeConnection, T0);
        m.act(Action::ChooseConnection(to), T0);
        assert_eq!(m.act(Action::ConfirmSwitch, T0), [switch(to)]);
    }

    fn rows_of(m: &Model) -> usize {
        match m.screen(T0) {
            Screen::Home(HomeScreen { rows, .. }) => rows.len(),
            other => panic!("not Home: {other:?}"),
        }
    }

    #[test]
    fn a_dongle_is_starting_until_it_is_first_read() {
        let mut m = model();
        boards(&mut m, [current("A")], T0);
        assert_eq!(m.screen(T0), Screen::Starting);
        assert_eq!(m.act(Action::AddDevice, T0), []);
        let elsewhere = Event::Read {
            serial: "B".into(),
            reading: both(),
        };
        answer(&mut m, elsewhere);
        assert_eq!(m.screen(T0), Screen::Starting);
        read(&mut m, both());
        assert_eq!(rows_of(&m), 2);
    }

    #[test]
    fn a_new_board_goes_to_the_connection_with_bluetooth_selected() {
        for running in [Bluetooth, Unifying] {
            let mut m = just_set_up();
            assert_eq!(m.screen(T0), Screen::Starting);
            assert_eq!(switched(&mut m, running), []);
            assert_eq!(m.screen(T0), first_connection(running));
        }
    }

    #[test]
    fn a_new_board_pulled_out_before_it_is_read_still_goes_to_the_connection() {
        let mut m = just_set_up();
        boards(&mut m, [], T0);
        assert_eq!(m.screen(T0), Screen::PlugIn);
        boards(&mut m, [current("A")], T0);
        switched(&mut m, Bluetooth);
        assert_eq!(m.screen(T0), first_connection(Bluetooth));
    }

    #[test]
    fn a_board_that_kept_its_devices_goes_home_after_setup() {
        let mut m = just_set_up();
        read(&mut m, both());
        assert_eq!(rows_of(&m), 2);
    }

    #[test]
    fn the_first_connection_can_be_left_for_home() {
        let mut m = just_set_up();
        switched(&mut m, Bluetooth);
        m.act(Action::Back, T0);
        assert_eq!(m.screen(T0), HOME);
    }

    #[test]
    fn continue_on_the_running_connection_opens_pairing_without_a_switch() {
        for running in [Bluetooth, Unifying, Nuphy] {
            let mut m = just_set_up();
            switched(&mut m, running);
            m.act(Action::ChooseConnection(running), T0);
            assert_eq!(m.act(Action::ConfirmSwitch, T0), []);
            assert_eq!(m.act(Action::Continue, T0), [pair()]);
            assert_eq!(m.screen(T0), opening(running));
        }
    }

    #[test]
    fn continue_on_another_switches_then_opens_pairing() {
        let mut m = just_set_up();
        switched(&mut m, Bluetooth);
        m.act(Action::ChooseConnection(Unifying), T0);
        assert_eq!(m.act(Action::Continue, T0), [switch(Unifying)]);
        assert_eq!(m.act(Action::Continue, T0), []);
        assert_eq!(m.screen(T0), switching(Unifying));
        answer(&mut m, Event::SwitchAnswered(Ok(())));
        assert_eq!(switched(&mut m, Bluetooth), []);
        assert_eq!(m.screen(T0), switching(Unifying));
        boards(&mut m, [], T0);
        boards(&mut m, [current("A")], T0);
        assert_eq!(m.followed(), Some("A"));
        assert_eq!(switched(&mut m, Unifying), [pair()]);
        assert_eq!(m.screen(T0), opening(Unifying));
        assert_eq!(switched(&mut m, Unifying), []);
    }

    #[test]
    fn a_window_the_restarted_dongle_opened_is_used_after_a_switch() {
        let mut m = just_set_up();
        switched(&mut m, Bluetooth);
        m.act(Action::ChooseConnection(Nuphy), T0);
        m.act(Action::Continue, T0);
        assert_eq!(read(&mut m, reading(Nuphy, open(29), &[])), []);
        assert!(matches!(stage(&m), PairStage::Looking { .. }));
    }

    #[test]
    fn a_first_switch_to_a_dongle_with_a_nuphy_keyboard_warns_before_it_is_replaced() {
        let mut m = just_set_up();
        switched(&mut m, Bluetooth);
        m.act(Action::ChooseConnection(Nuphy), T0);
        m.act(Action::Continue, T0);
        assert_eq!(
            read(&mut m, reading(Nuphy, CLOSED, &[(air75(1), false)])),
            []
        );
        let keyboard = "Air75 V2".into();
        assert_eq!(stage(&m), PairStage::Replaces { keyboard });
    }

    #[test]
    fn a_restarting_dongle_shows_switching_and_not_plug_in() {
        let mut m = at_home(both());
        start_switch(&mut m, Unifying);
        let dongle = |seen: Seen| -> Row { row(Some("A"), Kind::Dongle, seen) };
        for rows in [
            vec![],
            vec![stock("B")],
            vec![dongle(Seen::NoAccess)],
            vec![dongle(unread())],
            vec![current("A")],
        ] {
            boards(&mut m, rows, T0);
            for _ in 0..3 {
                read_failed(&mut m);
            }
            for action in [Action::Back, Action::TryAgain, Action::ConfirmSwitch] {
                assert_eq!(m.act(action, JUST_BEFORE), []);
            }
            assert_eq!(m.screen(JUST_BEFORE), switching(Unifying));
        }
        assert_eq!(switched(&mut m, Unifying), []);
        assert!(
            matches!(m.screen(T0), Screen::Home(HomeScreen { connection, .. }) if connection == Unifying)
        );
    }

    #[test]
    fn a_switch_that_outlasts_the_wait_failed() {
        for back_on_the_old in [false, true] {
            let mut m = at_home(both());
            start_switch(&mut m, Unifying);
            answer(&mut m, Event::SwitchAnswered(Ok(())));
            boards(&mut m, [], T0);
            if back_on_the_old {
                boards(&mut m, [current("A")], T0);
                read(&mut m, both());
            }
            assert_eq!(m.screen(JUST_BEFORE), switching(Unifying));
            assert_eq!(m.screen(LIMIT), switch_failed(None, back_on_the_old));
            if !back_on_the_old {
                assert_eq!(m.act(Action::TryAgain, LIMIT), []);
                assert_eq!(m.screen(LIMIT), switch_failed(None, false));
                boards(&mut m, [current("A")], LIMIT);
                assert_eq!(m.screen(LIMIT), switch_failed(None, true));
            }

            assert_eq!(m.act(Action::TryAgain, LIMIT), [switch(Unifying)]);
            assert_eq!(m.act(Action::TryAgain, LIMIT), []);
            assert_eq!(m.screen(LIMIT + JUST_BEFORE), switching(Unifying));
            assert_eq!(m.screen(LIMIT * 2), switch_failed(None, true));
        }
    }

    #[test]
    fn a_failed_switch_is_left_for_what_the_dongle_runs() {
        let mut m = at_home(both());
        start_switch(&mut m, Unifying);
        boards(&mut m, [], T0);
        m.act(Action::Back, LIMIT);
        assert_eq!(m.screen(LIMIT), Screen::PlugIn);
        boards(&mut m, [current("A")], LIMIT);
        assert_eq!(m.screen(LIMIT), Screen::Starting);
        read(&mut m, both());
        assert_eq!(rows_of(&m), 2);
    }

    #[test]
    fn a_dongle_that_switches_late_is_followed_after_all() {
        let mut m = just_set_up();
        switched(&mut m, Bluetooth);
        m.act(Action::ChooseConnection(Unifying), T0);
        m.act(Action::Continue, T0);
        assert_eq!(m.screen(LIMIT), switch_failed(None, true));
        assert_eq!(switched(&mut m, Unifying), [pair()]);
        assert_eq!(m.screen(LIMIT), opening(Unifying));
    }

    #[test]
    fn a_refused_switch_fails_once_the_dongle_answers_as_before() {
        let mut m = at_home(both());
        start_switch(&mut m, Unifying);
        let refused = Trouble::Refused("saving to flash failed".into());
        answer(&mut m, Event::SwitchAnswered(Err(refused.clone())));
        assert_eq!(m.screen(T0), switching(Unifying));
        read(&mut m, both());
        assert_eq!(m.screen(T0), switch_failed(Some(refused), true));
        assert_eq!(m.act(Action::TryAgain, T0), [switch(Unifying)]);
        read(&mut m, both());
        assert_eq!(m.screen(T0), switching(Unifying));
        assert_eq!(m.screen(LIMIT), switch_failed(None, true));

        let mut m = at_home(both());
        start_switch(&mut m, Unifying);
        let lost = || Trouble::Unanswered("writing to the dongle failed".into());
        answer(&mut m, Event::SwitchAnswered(Err(lost())));
        boards(&mut m, [], T0);
        assert_eq!(m.screen(JUST_BEFORE), switching(Unifying));
        assert_eq!(m.screen(LIMIT), switch_failed(Some(lost()), false));

        let mut m = at_home(both());
        start_switch(&mut m, Unifying);
        answer(&mut m, Event::SwitchAnswered(Err(lost())));
        read(&mut m, both());
        assert_eq!(m.screen(T0), switch_failed(Some(lost()), true));
    }

    #[test]
    fn changing_the_connection_lists_what_stops() {
        let nameless = stored(Bluetooth, 3, DeviceKind::Mouse, None);
        let devices = [(keys(), true), (nameless, false)];
        let mut m = at_home(reading(Bluetooth, CLOSED, &devices));
        m.act(Action::ChangeConnection, T0);
        assert_eq!(m.screen(T0), connection(Bluetooth, &[]));
        m.act(Action::ChooseConnection(Unifying), T0);
        assert_eq!(m.screen(T0), connection(Unifying, &["MX Keys", "Mouse"]));
        assert_eq!(m.act(Action::Continue, T0), []);
        assert_eq!(m.act(Action::ConfirmSwitch, T0), [switch(Unifying)]);
        assert_eq!(switched(&mut m, Unifying), []);
        assert_eq!(rows_of(&m), 0);
    }

    #[test]
    fn the_connections_carry_the_devices_of_the_others() {
        let mut m = at_home(Reading {
            elsewhere: vec![(Nuphy, counts(1, 0)), (Unifying, counts(0, 0))],
            ..both()
        });
        m.act(Action::ChangeConnection, T0);
        let Screen::Connection(screen) = m.screen(T0) else {
            panic!("not the connections");
        };
        let told = connections(&screen).map(|row| row.subtitle);
        assert_eq!(told[0], "In use now, 1 keyboard and 1 mouse paired");
        for other in ["1 keyboard paired", "Nothing paired"] {
            assert!(told.iter().any(|t| t == other), "{told:?}");
        }
    }

    #[test]
    fn the_connection_in_use_is_kept_without_a_switch() {
        for (leave, chosen) in [
            (Action::ConfirmSwitch, Bluetooth),
            (Action::Back, Bluetooth),
            (Action::Back, Nuphy),
        ] {
            let mut m = at_home(both());
            m.act(Action::ChangeConnection, T0);
            m.act(Action::ChooseConnection(chosen), T0);
            assert_eq!(m.act(leave, T0), []);
            assert_eq!(rows_of(&m), 2);
        }
    }

    #[test]
    fn one_failed_read_changes_nothing() {
        let mut m = at_home(both());
        let before = m.screen(T0);
        for _ in 0..2 {
            read_failed(&mut m);
            read_failed(&mut m);
            assert_eq!(m.screen(T0), before);
            read(&mut m, both());
        }
    }

    #[test]
    fn a_listed_dongle_that_fails_three_reads_cannot_be_used_until_it_answers() {
        for before in [None, Some(both())] {
            let mut m = model();
            boards(&mut m, [current("A")], T0);
            if let Some(reading) = before {
                read(&mut m, reading);
            }
            for _ in 0..3 {
                boards(&mut m, [current("A")], T0);
                read_failed(&mut m);
            }
            assert!(matches!(m.screen(T0), Screen::CantUse { details } if !details.is_empty()));
            assert_eq!(m.act(Action::AddDevice, T0), []);
            assert_eq!(m.followed(), Some("A"));
            read(&mut m, both());
            assert_eq!(rows_of(&m), 2);
        }
    }

    #[test]
    fn failed_reads_before_an_unplug_do_not_count_after_it() {
        let mut m = at_home(both());
        read_failed(&mut m);
        read_failed(&mut m);
        boards(&mut m, [], T0);
        boards(&mut m, [current("A")], T0);
        read_failed(&mut m);
        assert_eq!(m.screen(T0), Screen::Starting);
    }

    fn pairing_in(window: PairingWindow) -> Model {
        let mut m = at_home(both());
        m.act(Action::AddDevice, T0);
        answer(&mut m, Event::PairAnswered(Ok(())));
        read(&mut m, reading(Bluetooth, window, &[]));
        m
    }

    #[test]
    fn it_returns_home_when_plugged_in_again() {
        let connection = || {
            let mut m = at_home(both());
            m.act(Action::ChangeConnection, T0);
            m
        };
        let first = || {
            let mut m = just_set_up();
            switched(&mut m, Bluetooth);
            m
        };
        let forgetting = || {
            let mut m = at_home(both());
            ask_forget(&mut m, 0);
            m
        };
        let opening = || {
            let mut m = at_home(both());
            m.act(Action::AddDevice, T0);
            m
        };
        let try_it = || {
            let mut m = at_home(reading(Bluetooth, picking(40), &[]));
            m.act(Action::AddDevice, T0);
            read(&mut m, both());
            m
        };
        let replaces = || {
            let mut m = at_home(reading(Nuphy, CLOSED, &[(air75(1), true)]));
            m.act(Action::AddDevice, T0);
            m
        };
        for mut m in [
            at_home(both()),
            connection(),
            first(),
            forgetting(),
            opening(),
            try_it(),
            replaces(),
            pairing_in(picking(40)),
            pairing_in(PairingWindow::Pairing),
            pairing_in(CLOSED),
        ] {
            boards(&mut m, [], T0);
            assert_eq!(m.screen(T0), Screen::PlugIn);
            for action in [Action::TryAgain, Action::Continue, Action::Forget] {
                assert_eq!(m.act(action, T0), []);
            }
            boards(&mut m, [current("A")], T0);
            assert_eq!(m.screen(T0), Screen::Starting);
            read(&mut m, both());
            assert!(matches!(
                m.screen(T0),
                Screen::Home(HomeScreen { dialog: None, .. })
            ));
        }
    }

    #[test]
    fn a_connection_changed_by_another_program_leads_home() {
        let mut m = pairing_in(picking(40));
        read(&mut m, reading(Nuphy, open(30), &[(air75(1), false)]));
        assert_eq!(rows_of(&m), 1);
    }

    #[test]
    fn a_refusal_the_app_has_words_for_is_told_apart() {
        let refused = |code| {
            let running = None;
            let command = Command::Pair;
            anyhow::Error::from(Refused {
                command,
                code,
                running,
            })
        };
        let list_full = refused(Ok(ErrorCode::ListFull));
        assert_eq!(Trouble::of(&list_full), Trouble::ListFull);
        assert_eq!(
            Trouble::of(&list_full.context("pairing")),
            Trouble::ListFull
        );
        for (code, text) in [
            (
                Ok(ErrorCode::Store),
                "the dongle refused Pair: saving to flash failed",
            ),
            (Err(99), "the dongle refused Pair: error 99"),
        ] {
            assert_eq!(Trouble::of(&refused(code)), Trouble::Refused(text.into()));
        }
        let lost = anyhow!("device gone").context("reading failed");
        assert_eq!(
            Trouble::of(&lost),
            Trouble::Unanswered("reading failed: device gone".into())
        );
    }

    #[test]
    fn back_leaves_every_place_but_home_and_a_switch() {
        let goes = (true, true);
        let mut m = just_set_up();
        switched(&mut m, Bluetooth);
        assert_eq!(back(&mut m, T0), goes);
        assert_eq!(back(&mut m, T0), (false, false));

        let mut m = at_home(both());
        ask_forget(&mut m, 0);
        assert_eq!(back(&mut m, T0), goes);
        m.act(Action::ChangeConnection, T0);
        assert_eq!(back(&mut m, T0), goes);
        m.act(Action::AddDevice, T0);
        read(&mut m, reading(Bluetooth, picking(60), &[]));
        m.act(Action::OpenHelp, T0);
        assert!(matches!(m.screen(T0), Screen::PairHelp(_)));
        assert_eq!(back(&mut m, T0), goes);
        assert_eq!(back(&mut m, T0), goes);

        start_switch(&mut m, Unifying);
        assert_eq!(back(&mut m, T0), (false, false));
        assert_eq!(back(&mut m, LIMIT), goes);
    }
}
