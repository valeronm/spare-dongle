use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use spare_dongle_app::window::Window;
use spare_dongle_desktop::page;
use spare_dongle_desktop::session::Session;
use spare_dongle_desktop::worker::{self, Order};
use spare_dongle_host::seen;

const APP_ID: &str = "io.github.valeronm.SpareDongle";

fn main() -> glib::ExitCode {
    glib::set_application_name(page::APP);
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.set_version(env!("CARGO_PKG_VERSION"));
    app.connect_activate(|app| match app.windows().first() {
        Some(window) => window.present(),
        None => open(app),
    });
    app.run()
}

struct Program {
    session: RefCell<Session>,
    orders: Sender<Order>,
    window: Window,
}

impl Program {
    fn send(&self, orders: Vec<Order>) {
        for order in orders {
            // A send fails only once the worker is gone, which the user is shown when its events end.
            let _ = self.orders.send(order);
        }
        self.show();
    }

    fn show(&self) {
        let (session, now) = (self.session.borrow(), Instant::now());
        self.window
            .show(&session.screen(now), session.goes_back(now));
    }
}

fn open(app: &adw::Application) {
    let (orders, events) = worker::start();
    let (act, actions) = async_channel::unbounded();
    let program = Rc::new(Program {
        session: RefCell::new(Session::new(seen::carried(), Instant::now())),
        orders,
        window: Window::new(app, move |action| {
            let _ = act.send_blocking(action);
        }),
    });
    program.show();
    program.window.present();

    let acting = program.clone();
    glib::spawn_future_local(async move {
        while let Ok(action) = actions.recv().await {
            let orders = acting.session.borrow_mut().action(action, Instant::now());
            acting.send(orders);
        }
    });
    let clock = program.clone();
    glib::timeout_add_local(Duration::from_secs(1), move || {
        clock.show();
        glib::ControlFlow::Continue
    });
    glib::spawn_future_local(async move {
        while let Ok((at, event)) = events.recv().await {
            let orders = program.session.borrow_mut().event(at, event);
            program.send(orders);
        }
        program.session.borrow_mut().end(Instant::now());
        program.show();
    });
}
