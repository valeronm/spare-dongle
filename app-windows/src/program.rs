use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use spare_dongle_app_windows::native;
use spare_dongle_app_windows::window::{self, Shown};
use spare_dongle_desktop::model::Event;
use spare_dongle_desktop::page::{self, Does};
use spare_dongle_desktop::session::Session;
use spare_dongle_desktop::worker::{self, Order};
use spare_dongle_host::seen;
use windows_reactor::*;

type Events = async_channel::Receiver<(Instant, Event)>;

pub fn run() {
    let Some(only_copy) = native::only_copy() else {
        return;
    };
    if let Err(error) = App::run_component_with_policy::<Program>((), window::policy()) {
        // The user can start the unzipped copy while the box is still open.
        drop(only_copy);
        native::show_error(page::APP, &page::cant_start(&error.to_string()));
    }
}

#[derive(Clone)]
enum Message {
    Attached,
    Event(Box<(Instant, Event)>),
    Ended,
    Tick,
    Does(Does),
}

struct Program {
    session: Session,
    shown: Shown,
    orders: Sender<Order>,
    events: Events,
    // Dropping it cancels its message.
    _clock: ComponentTimer,
}

fn listen(events: &Events, context: &ComponentContext<Program>) {
    let events = events.clone();
    context.spawn_background(move |_| match events.recv_blocking() {
        Ok(event) => Message::Event(Box::new(event)),
        Err(_) => Message::Ended,
    });
}

fn tick(context: &ComponentContext<Program>) -> ComponentTimer {
    context.set_timeout(Duration::from_secs(1), Message::Tick)
}

fn shown(session: &Session) -> Shown {
    let now = Instant::now();
    Shown {
        screen: session.screen(now),
        goes_back: session.goes_back(now),
    }
}

impl Component for Program {
    type Input = ();
    type Message = Message;

    fn create(_: &(), context: &ComponentContext<Self>) -> Self {
        window::attach(context, Message::Attached);
        let (orders, events) = worker::start();
        listen(&events, context);
        let session = Session::new(seen::carried(), Instant::now());
        Program {
            shown: shown(&session),
            session,
            orders,
            events,
            _clock: tick(context),
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        let mut orders = Vec::new();
        match message {
            Message::Attached => {}
            Message::Event(event) => {
                listen(&self.events, context);
                let (at, event) = *event;
                orders = self.session.event(at, event);
            }
            Message::Ended => self.session.end(Instant::now()),
            Message::Tick => self._clock = tick(context),
            Message::Does(Does::Act(action)) => {
                orders = self.session.action(action, Instant::now());
            }
            Message::Does(Does::Close) => {
                // False when the app is shutting down or the library's queue of window work is full,
                // where the user can press again.
                let _ = context.close_window();
            }
            Message::Does(Does::Open(page)) => native::open_page(page),
        }
        for order in orders {
            // A send fails only once the worker is gone, which the user is shown when its events end.
            let _ = self.orders.send(order);
        }
        self.shown = shown(&self.session);
        self.shown.hold_open();
    }

    fn view(&self, _: &(), context: &mut ViewContext<Self>) -> View {
        context.window_visuals(window::visuals());
        window::view(&self.shown, context.callback(Message::Does))
    }
}
