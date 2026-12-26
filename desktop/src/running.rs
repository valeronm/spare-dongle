//! A session and the worker that carries out its orders.

use std::sync::mpsc::Sender;
use std::time::Instant;

use spare_dongle_host::seen;

use crate::model::{Action, Event, Screen};
use crate::session::Session;
use crate::worker::{self, Order};

pub struct Running {
    session: Session,
    orders: Sender<Order>,
}

impl Running {
    /// Call `end` once the events end.
    pub fn start() -> (Running, async_channel::Receiver<(Instant, Event)>) {
        let (orders, events) = worker::start();
        let session = Session::new(seen::carried(), Instant::now());
        (Running { session, orders }, events)
    }

    pub fn event(&mut self, at: Instant, event: Event) {
        let orders = self.session.event(at, event);
        self.send(orders);
    }

    pub fn action(&mut self, action: Action) {
        let orders = self.session.action(action, Instant::now());
        self.send(orders);
    }

    pub fn end(&mut self) {
        self.session.end(Instant::now());
    }

    /// The screen, and whether it goes back.
    pub fn screen(&self) -> (Screen, bool) {
        let now = Instant::now();
        (self.session.screen(now), self.session.goes_back(now))
    }

    fn send(&self, orders: Vec<Order>) {
        for order in orders {
            // A send fails only once the worker is gone, which the user is shown when its events end.
            let _ = self.orders.send(order);
        }
    }
}
