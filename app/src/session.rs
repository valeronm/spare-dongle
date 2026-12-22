//! What the window's program does with each event and each action, apart from GTK and USB.

use std::time::{Duration, Instant};

use spare_dongle_host::seen::Carried;

use crate::model::{Action, Event, Model, Request, Screen};
use crate::worker::Order;

pub struct Session {
    model: Model,
    /// The model's times count from here.
    began: Instant,
    /// The worker's thread ended, and whether it did so during a write.
    ended: Option<bool>,
}

impl Session {
    pub fn new(carried: Option<Carried>, began: Instant) -> Session {
        Session {
            model: Model::new(carried),
            began,
            ended: None,
        }
    }

    /// `at` is the time the event is about, which may be some time ago.
    pub fn event(&mut self, at: Instant, event: Event) -> Vec<Order> {
        let requests = self.model.apply(event, self.time(at));
        self.orders(requests)
    }

    pub fn action(&mut self, action: Action, now: Instant) -> Vec<Order> {
        if self.ended.is_some() {
            return Vec::new();
        }
        let requests = self.model.act(action, self.time(now));
        self.orders(requests)
    }

    /// No more events can come.
    pub fn end(&mut self, now: Instant) {
        self.ended = Some(matches!(self.screen(now), Screen::Writing { .. }));
    }

    pub fn screen(&self, now: Instant) -> Screen {
        match self.ended {
            Some(writing) => Screen::Ended { writing },
            None => self.model.screen(self.time(now)),
        }
    }

    pub fn goes_back(&self, now: Instant) -> bool {
        self.ended.is_none() && self.model.goes_back(self.time(now))
    }

    fn orders(&self, requests: Vec<Request>) -> Vec<Order> {
        let follow = self.model.followed().map(str::to_string);
        requests
            .into_iter()
            .map(Order::Run)
            .chain([Order::Follow(follow, self.model.worker_pace())])
            .collect()
    }

    fn time(&self, at: Instant) -> Duration {
        at.saturating_duration_since(self.began)
    }
}

#[cfg(test)]
mod tests {
    use diagclient::protocol::{PairingWindow, Protocol};
    use spare_dongle_host::board::Kind;
    use spare_dongle_host::seen::Seen;
    use spare_dongle_host::seen::testing::carried;

    use super::*;
    use crate::model::Pace;
    use crate::model::testing::{HOME, behind, current, reading, row};

    fn session() -> (Session, Instant) {
        let began = Instant::now();
        (Session::new(Some(carried()), began), began)
    }

    fn read(serial: &str) -> Event {
        Event::Read {
            serial: serial.into(),
            reading: reading(Protocol::Bluetooth, PairingWindow::Closed, &[]),
        }
    }

    fn follow(serial: Option<&str>, pace: Pace) -> Order {
        Order::Follow(serial.map(str::to_string), pace)
    }

    fn updating() -> (Session, Instant) {
        let (mut s, began) = session();
        s.event(began, Event::Boards(vec![behind("A")]));
        s.event(began, read("A"));
        s.action(Action::AskUpdate, began);
        let orders = s.action(Action::Update, began);
        assert!(matches!(
            orders.as_slice(),
            [Order::Run(Request::Write(write)), Order::Follow(None, Pace::Calm)]
                if write.serial == "A"
        ));
        (s, began)
    }

    #[test]
    fn the_dongle_to_read_follows_each_event_and_each_request() {
        let (mut s, began) = session();
        assert_eq!(
            s.event(began, Event::Boards(vec![current("A")])),
            [follow(Some("A"), Pace::Calm)]
        );
        assert_eq!(s.event(began, read("A")), [follow(Some("A"), Pace::Calm)]);
        assert_eq!(
            s.action(Action::AddDevice, began),
            [
                Order::Run(Request::Pair { serial: "A".into() }),
                follow(Some("A"), Pace::Pairing)
            ]
        );
        assert_eq!(
            s.event(began, Event::Boards(vec![])),
            [follow(None, Pace::Calm)]
        );
    }

    #[test]
    fn an_event_counts_from_its_own_time_and_the_screen_from_now() {
        let no_access = || {
            let row = row(Some("A"), Kind::Dongle, Seen::NoAccess);
            Event::Boards(vec![row])
        };
        let (mut s, began) = session();
        let after = |secs| began + Duration::from_secs(secs);
        s.event(after(10), no_access());
        assert_eq!(s.screen(after(11)), Screen::Starting);
        assert!(matches!(s.screen(after(12)), Screen::Access { .. }));
        assert_eq!(s.action(Action::AllowAccess, after(11)).len(), 1);
        assert_eq!(s.action(Action::AllowAccess, after(12)).len(), 2);
    }

    #[test]
    fn a_dead_worker_is_told_and_takes_no_more_orders() {
        let (mut s, began) = session();
        s.event(began, Event::Boards(vec![current("A")]));
        s.event(began, read("A"));
        assert_eq!(s.screen(began), HOME);
        s.action(Action::AddDevice, began);
        assert!(s.goes_back(began));
        s.end(began);
        assert_eq!(s.screen(began), Screen::Ended { writing: false });
        assert_eq!(s.action(Action::Back, began), []);
        assert!(!s.goes_back(began));
    }

    #[test]
    fn a_worker_that_dies_during_a_write_ends_the_writing_screen() {
        let (mut s, began) = updating();
        assert!(matches!(s.screen(began), Screen::Writing { .. }));
        s.end(began);
        assert_eq!(s.screen(began), Screen::Ended { writing: true });
    }
}
