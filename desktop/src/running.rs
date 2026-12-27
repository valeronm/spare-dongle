//! A session and the worker that carries out its orders.

use std::sync::mpsc::Sender;
use std::time::Instant;

use spare_dongle_host::seen;

use crate::model::{Action, Event, Screen};
use crate::page::Unopened;
use crate::session::Session;
use crate::worker::{self, Order};

pub struct Running {
    session: Session,
    orders: Sender<Order>,
    unopened: Unopened,
}

impl Running {
    /// Call `end` once the events end.
    pub fn start() -> (Running, async_channel::Receiver<(Instant, Event)>) {
        let (orders, events) = worker::start();
        let session = Session::new(seen::carried(), Instant::now());
        let running = Running {
            session,
            orders,
            unopened: Unopened::default(),
        };
        (running, events)
    }

    pub fn event(&mut self, at: Instant, event: Event) {
        let orders = self.session.event(at, event);
        self.send(orders);
    }

    pub fn action(&mut self, action: Action) {
        self.unopened.pressed();
        let orders = self.session.action(action, Instant::now());
        self.send(orders);
    }

    /// Call as a page on the web is about to open, and `opened` with the result.
    pub fn opens(&mut self, address: &'static str) {
        self.unopened.opens(address);
    }

    pub fn opened(&mut self, address: &str, failed: bool) {
        self.unopened.ended(address, failed);
    }

    pub fn end(&mut self) {
        self.session.end(Instant::now());
    }

    /// The screen to show now, whether it goes back, and the address of a page that failed to open.
    pub fn screen(&mut self) -> (Screen, bool, Option<&'static str>) {
        let now = Instant::now();
        let screen = self.session.screen(now);
        let unopened = self.unopened.on(&screen);
        (screen, self.session.goes_back(now), unopened)
    }

    fn send(&self, orders: Vec<Order>) {
        for order in orders {
            // A send fails only once the worker is gone, which the user is shown when its events end.
            let _ = self.orders.send(order);
        }
    }
}
