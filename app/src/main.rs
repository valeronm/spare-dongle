use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use spare_dongle_app::window::Window;
use spare_dongle_desktop::page::{self, Does};
use spare_dongle_desktop::running::Running;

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
    running: RefCell<Running>,
    window: Window,
}

impl Program {
    fn show(&self) {
        let (screen, goes_back, unopened) = self.running.borrow_mut().screen();
        self.window.show(&screen, goes_back);
        self.window.show_unopened(unopened);
    }

    fn does(self: &Rc<Self>, does: Does) {
        match does {
            Does::Act(action) => self.running.borrow_mut().action(action),
            Does::Close => self.window.widget().close(),
            Does::Open(page) => {
                self.running.borrow_mut().opens(page);
                let program = self.clone();
                self.window.launch(page, move |failed| {
                    program.running.borrow_mut().opened(page, failed);
                    program.show();
                });
            }
        }
        self.show();
    }
}

fn open(app: &adw::Application) {
    let (running, events) = Running::start();
    let (act, presses) = async_channel::unbounded();
    let program = Rc::new(Program {
        running: RefCell::new(running),
        window: Window::new(app, move |does| {
            let _ = act.send_blocking(does);
        }),
    });
    program.show();
    program.window.present();

    let acting = program.clone();
    glib::spawn_future_local(async move {
        while let Ok(does) = presses.recv().await {
            acting.does(does);
        }
    });
    let clock = program.clone();
    glib::timeout_add_local(Duration::from_secs(1), move || {
        clock.show();
        glib::ControlFlow::Continue
    });
    glib::spawn_future_local(async move {
        while let Ok((at, event)) = events.recv().await {
            program.running.borrow_mut().event(at, event);
            program.show();
        }
        program.running.borrow_mut().end();
        program.show();
    });
}
