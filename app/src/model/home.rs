use diagclient::protocol::{Battery, ChargeState, StoredDevice};
use diagclient::words::{battery_low, signal_bars, signal_weak};

use super::dongle::{Ask, name};
use super::{Dialog, HomeRow, Reading, Trouble};

pub(super) fn rows(reading: &Reading, asked: Option<&Forgetting>) -> Vec<HomeRow> {
    let forgetting = |d| asked.is_some_and(|f| f.waits() && f.is_of(d));
    reading
        .stored
        .iter()
        .map(|d| HomeRow {
            forgetting: forgetting(d),
            ..row(reading, d)
        })
        .collect()
}

fn row(reading: &Reading, device: &StoredDevice) -> HomeRow {
    let connected = reading.connected(device);
    let held = reading
        .shown
        .iter()
        .find(|s| connected && Some(s.slot) == device.slot)
        .and_then(|s| s.held.as_ref());
    let battery = held.and_then(|h| h.battery);
    let (level, charge) = match battery {
        Some(Battery::Level(level, charge)) => (Some(level), charge),
        Some(Battery::Charge(charge)) => (None, Some(charge)),
        None => (None, None),
    };
    HomeRow {
        addr: device.addr.clone(),
        name: name(device),
        kind: device.kind,
        connected,
        bars: held
            .and_then(|h| h.signal)
            .map(|dbm| (signal_bars(dbm), signal_weak(dbm))),
        battery: level.map(|percent| (percent, battery_low(percent))),
        charging: charge == Some(ChargeState::Charging),
        forgetting: false,
    }
}

/// The question whether to forget a device, which keeps to it while the rows move.
pub(super) struct Forgetting {
    device: StoredDevice,
    state: State,
}

enum State {
    Asking,
    Waiting,
    Refused(Trouble),
}

impl Forgetting {
    pub(super) fn new(device: StoredDevice) -> Forgetting {
        Forgetting {
            device,
            state: State::Asking,
        }
    }

    pub(super) fn confirm(&mut self) -> Option<Ask> {
        if matches!(self.state, State::Waiting) {
            return None;
        }
        self.state = State::Waiting;
        Some(Ask::Forget(self.device.clone()))
    }

    pub(super) fn refused(&mut self, trouble: Trouble) {
        self.state = State::Refused(trouble);
    }

    pub(super) fn is_of(&self, device: &StoredDevice) -> bool {
        self.device.addr == device.addr
    }

    /// The dongle was asked and has not answered.
    pub(super) fn waits(&self) -> bool {
        matches!(self.state, State::Waiting)
    }

    /// `None` once it is answered with yes or its device is gone.
    pub(super) fn dialog(&self, reading: &Reading) -> Option<Dialog> {
        let device = reading.stored.iter().find(|d| self.is_of(d))?;
        let trouble = match &self.state {
            State::Refused(trouble) => Some(trouble.clone()),
            State::Asking => None,
            State::Waiting => return None,
        };
        Some(Dialog::Forget {
            name: name(device),
            trouble,
        })
    }
}

#[cfg(test)]
mod tests {
    use diagclient::protocol::{Battery, ChargeState, DeviceKind, Protocol, SlotDevice};

    use super::super::testing::*;
    use super::super::*;
    use Protocol::{Bluetooth, Nuphy, Unifying};

    fn rows(m: &Model) -> Vec<HomeRow> {
        match m.screen(T0) {
            Screen::Home(HomeScreen { rows, .. }) => rows,
            other => panic!("not Home: {other:?}"),
        }
    }

    fn names(m: &Model) -> Vec<String> {
        rows(m).into_iter().map(|r| r.name).collect()
    }

    fn dialog(m: &Model) -> Option<Dialog> {
        match m.screen(T0) {
            Screen::Home(HomeScreen { dialog, .. }) => dialog,
            other => panic!("not Home: {other:?}"),
        }
    }

    fn asking(name: &str, trouble: Option<Trouble>) -> Option<Dialog> {
        let name = name.into();
        Some(Dialog::Forget { name, trouble })
    }

    fn forgetting(m: &Model) -> Vec<bool> {
        rows(m).into_iter().map(|r| r.forgetting).collect()
    }

    fn both() -> Reading {
        reading(Bluetooth, CLOSED, &[(keys(), true), (master(), false)])
    }

    fn turned_round() -> Reading {
        reading(Bluetooth, CLOSED, &[(master(), true), (keys(), true)])
    }

    fn forget(reading: &Reading, at: usize) -> Request {
        Request::Forget {
            serial: "A".into(),
            device: reading.stored[at].clone(),
        }
    }

    #[test]
    fn signal_and_battery_show_only_while_connected() {
        for protocol in [Bluetooth, Unifying] {
            let devices = [
                (stored(protocol, 1, DeviceKind::Mouse, Some("M720")), false),
                (
                    stored(protocol, 2, DeviceKind::Keyboard, Some("K400")),
                    true,
                ),
            ];
            let m = at_home(reading(protocol, CLOSED, &devices));
            assert_eq!(
                rows(&m),
                [
                    HomeRow {
                        addr: devices[0].0.addr.clone(),
                        name: "M720".into(),
                        kind: DeviceKind::Mouse,
                        connected: false,
                        bars: None,
                        battery: None,
                        charging: false,
                        forgetting: false,
                    },
                    HomeRow {
                        addr: devices[1].0.addr.clone(),
                        name: "K400".into(),
                        kind: DeviceKind::Keyboard,
                        connected: true,
                        bars: Some((4, false)),
                        battery: Some((80, false)),
                        charging: false,
                        forgetting: false,
                    },
                ]
            );
        }
    }

    #[test]
    fn a_weak_signal_and_a_low_battery_are_marked() {
        for (signal, battery, bars, percent, charging) in [
            (
                Some(-90),
                Some(Battery::Level(12, Some(ChargeState::Discharging))),
                Some((1, true)),
                Some((12, true)),
                false,
            ),
            (
                Some(-65),
                Some(Battery::Level(16, Some(ChargeState::Charging))),
                Some((3, false)),
                Some((16, false)),
                true,
            ),
            (
                None,
                Some(Battery::Charge(ChargeState::Charging)),
                None,
                None,
                true,
            ),
            (None, None, None, None, false),
        ] {
            let mut reading = reading(Bluetooth, CLOSED, &[(keys(), true)]);
            reading.shown[0].held = Some(SlotDevice {
                signal,
                battery,
                ..slot_device(Bluetooth)
            });
            let row = rows(&at_home(reading)).remove(0);
            assert_eq!(
                (row.bars, row.battery, row.charging),
                (bars, percent, charging)
            );
        }
    }

    #[test]
    fn each_row_shows_the_slot_its_device_holds() {
        let mut reading = turned_round();
        reading.shown.reverse();
        reading.shown[0].held = Some(SlotDevice {
            signal: Some(-90),
            ..slot_device(Bluetooth)
        });
        let bars: Vec<_> = rows(&at_home(reading)).iter().map(|r| r.bars).collect();
        assert_eq!(bars, [Some((4, false)), Some((1, true))]);
    }

    #[test]
    fn a_device_without_a_name_is_called_by_its_kind() {
        let long = "Ergonomic Keyboard K860X";
        let devices = [
            (stored(Bluetooth, 1, DeviceKind::Keyboard, None), true),
            (stored(Bluetooth, 2, DeviceKind::Mouse, None), false),
            (stored(Bluetooth, 3, DeviceKind::Keyboard, Some(long)), true),
        ];
        let m = at_home(reading(Bluetooth, CLOSED, &devices));
        assert_eq!(names(&m), ["Keyboard", "Mouse", long]);
    }

    #[test]
    fn home_shows_the_connection_and_a_radio_that_did_not_start() {
        let mut dead = reading(Nuphy, CLOSED, &[]);
        dead.status.radio_failed = true;
        assert_eq!(
            at_home(dead).screen(T0),
            Screen::Home(HomeScreen {
                rows: vec![],
                connection: Nuphy,
                update: None,
                dialog: None,
                radio_failed: true,
            })
        );
    }

    #[test]
    fn forget_asks_first_and_shows_a_refusal() {
        let mut m = at_home(both());
        assert_eq!(m.act(Action::Forget, T0), []);
        ask_forget(&mut m, 1);
        assert_eq!(dialog(&m), asking("MX Master 3S", None));
        assert_eq!(m.act(Action::Forget, T0), [forget(&both(), 1)]);
        assert_eq!((dialog(&m), forgetting(&m)), (None, vec![false, true]));

        let refused = Trouble::Refused("saving to flash failed".into());
        answer(&mut m, Event::ForgetAnswered(Err(refused.clone())));
        read(&mut m, both());
        assert_eq!(dialog(&m), asking("MX Master 3S", Some(refused)));
        assert_eq!(forgetting(&m), [false, false]);
        assert_eq!(m.act(Action::Forget, T0), [forget(&both(), 1)]);
        assert_eq!((dialog(&m), forgetting(&m)), (None, vec![false, true]));
        answer(&mut m, Event::ForgetAnswered(Ok(())));
        assert_eq!(dialog(&m), None);
        assert_eq!(names(&m), ["MX Keys"]);
    }

    #[test]
    fn forget_pressed_twice_forgets_once() {
        let mut m = at_home(both());
        ask_forget(&mut m, 0);
        assert_eq!(m.act(Action::Forget, T0).len(), 1);
        assert_eq!(m.act(Action::Forget, T0), []);
        let other = both().stored[1].addr.clone();
        assert_eq!(m.act(Action::AskForget(other), T0), []);
        assert_eq!((dialog(&m), forgetting(&m)), (None, vec![true, false]));
    }

    #[test]
    fn the_device_asked_about_is_the_one_forgotten_when_the_rows_move() {
        let mut m = at_home(both());
        ask_forget(&mut m, 0);
        read(&mut m, turned_round());
        assert_eq!(dialog(&m), asking("MX Keys", None));
        assert_eq!(names(&m)[1], "MX Keys");
        assert_eq!(
            m.act(Action::Forget, T0),
            [Request::Forget {
                serial: "A".into(),
                device: both().stored[0].clone(),
            }]
        );
    }

    #[test]
    fn a_row_that_moved_or_went_before_the_click_forgets_no_other_device() {
        let seen = both().stored[0].addr.clone();
        let mut m = at_home(both());
        read(&mut m, turned_round());
        m.act(Action::AskForget(seen.clone()), T0);
        assert_eq!(dialog(&m), asking("MX Keys", None));

        let mut m = at_home(both());
        read(&mut m, reading(Bluetooth, CLOSED, &[(master(), true)]));
        m.act(Action::AskForget(seen), T0);
        assert_eq!(dialog(&m), None);
    }

    #[test]
    fn the_question_goes_when_it_is_canceled_or_its_device_is_gone() {
        for leave in [Action::Cancel, Action::Back] {
            let mut m = at_home(both());
            ask_forget(&mut m, 0);
            m.act(leave, T0);
            assert_eq!(dialog(&m), None);
            assert_eq!(names(&m).len(), 2);
        }
        let mut m = at_home(both());
        ask_forget(&mut m, 0);
        read(&mut m, reading(Bluetooth, CLOSED, &[(master(), true)]));
        assert_eq!(dialog(&m), None);
        read(&mut m, both());
        assert_eq!(dialog(&m), None);
    }

    #[test]
    fn an_answer_after_the_user_left_leaves_the_next_question_alone() {
        let refused = || Trouble::Refused("saving to flash failed".into());
        for early in [Ok(()), Err(refused())] {
            for confirmed in [false, true] {
                let mut m = at_home(both());
                ask_forget(&mut m, 0);
                m.act(Action::Forget, T0);
                m.act(Action::ChangeConnection, T0);
                assert!(matches!(m.screen(T0), Screen::Connection(_)));
                m.act(Action::Back, T0);
                ask_forget(&mut m, 1);
                if confirmed {
                    m.act(Action::Forget, T0);
                }
                let before = m.screen(T0);
                answer(&mut m, Event::ForgetAnswered(early.clone()));
                assert_eq!(m.screen(T0), before);
                if confirmed {
                    answer(&mut m, Event::ForgetAnswered(Err(refused())));
                    assert_eq!(dialog(&m), asking("MX Master 3S", Some(refused())));
                }
            }
        }
    }

    #[test]
    fn home_goes_on_while_a_device_is_forgotten() {
        let forgets = || {
            let mut m = at_home(both());
            ask_forget(&mut m, 0);
            m.act(Action::Forget, T0);
            m
        };
        let mut m = forgets();
        assert!(!m.goes_back(T0));
        for action in [Action::Cancel, Action::Back] {
            assert_eq!(m.act(action, T0), []);
            assert_eq!(forgetting(&m), [true, false]);
        }
        assert_eq!(m.act(Action::AddDevice, T0), [pair()]);
        let mut m = forgets();
        m.act(Action::ChangeConnection, T0);
        assert!(matches!(m.screen(T0), Screen::Connection(_)));
    }

    #[test]
    fn nothing_behind_the_question_can_be_pressed() {
        let mut m = model();
        boards(&mut m, [behind("A")], T0);
        read(&mut m, both());
        ask_forget(&mut m, 0);
        for action in [
            Action::AddDevice,
            Action::ChangeConnection,
            Action::AskUpdate,
        ] {
            assert_eq!(m.act(action, T0), []);
            assert_eq!(dialog(&m), asking("MX Keys", None));
        }
    }

    #[test]
    fn home_leads_back_to_the_list_of_several_boards() {
        let mut m = at_home(both());
        boards(&mut m, [current("A"), current("B")], T0);
        ask_forget(&mut m, 0);
        m.act(Action::Back, T0);
        assert_eq!(names(&m).len(), 2);
        m.act(Action::Back, T0);
        assert!(matches!(m.screen(T0), Screen::Boards(_)));
        pick(&mut m, "A");
        assert_eq!(m.screen(T0), HOME);
    }
}
