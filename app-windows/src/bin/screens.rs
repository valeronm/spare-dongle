//! Shows one of the app's screens without a dongle, or lists their names in a file:
//! `screens <name> <light|dark> [--writing-ends <seconds> | --live]` or `screens --names <file>`.
//! With `--live`, the levels on Home change each second.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    shown::run();
}

#[cfg(windows)]
mod shown {
    use std::collections::VecDeque;
    use std::time::Duration;

    use spare_dongle_app_windows::window::{self, Shown};
    use spare_dongle_desktop::model::{Action, Dialog, Screen};
    use spare_dongle_desktop::page::Does;
    use spare_dongle_desktop::testing::{Drawing, drawing_named, drawings};
    use windows_reactor::*;

    pub fn run() {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let (name, look, writes, live) = match arguments.as_slice() {
            ["--names", file] => {
                let names: Vec<String> = drawings().into_iter().map(|d| d.name).collect();
                return std::fs::write(file, names.join("\n")).unwrap();
            }
            [name, look] => (name, *look, None, false),
            [name, look, "--live"] => (name, *look, None, true),
            [name, look, "--writing-ends", seconds] => match seconds.parse() {
                Ok(seconds) => (name, *look, Some(Duration::from_secs(seconds)), false),
                Err(_) => std::process::exit(2),
            },
            _ => std::process::exit(2),
        };
        let theme = match look {
            "light" => WindowTheme::Light,
            "dark" => WindowTheme::Dark,
            _ => std::process::exit(2),
        };
        let asked = Asked {
            name: name.to_string(),
            theme,
            writes,
            live,
        };
        App::run_component_with_policy::<Program>(asked, window::policy()).unwrap();
    }

    #[derive(Clone, PartialEq)]
    struct Asked {
        name: String,
        theme: WindowTheme,
        /// How long it writes before Home shows.
        writes: Option<Duration>,
        live: bool,
    }

    #[derive(Clone)]
    enum Message {
        Attached,
        Next,
        Second,
        Does(Does),
    }

    struct Program {
        shown: Shown,
        details: bool,
        next: VecDeque<Screen>,
        each: Duration,
        _clock: Option<ComponentTimer>,
        _second: Option<ComponentTimer>,
    }

    /// Answers some actions as the app would with a dongle that answers at once.
    fn act(shown: &mut Shown, action: Action) {
        let opens = match action {
            Action::Back => Some("home-one"),
            Action::AddDevice => Some("pair-looking-bluetooth"),
            _ => None,
        };
        if let Some(name) = opens {
            let Drawing {
                mut screens,
                goes_back,
                unopened,
                ..
            } = drawing(name);
            *shown = Shown {
                screen: screens.remove(0),
                goes_back,
                unopened,
            };
            return;
        }
        let Screen::Home(home) = &mut shown.screen else {
            return;
        };
        match action {
            Action::AskForget(addr) => {
                home.dialog =
                    home.rows
                        .iter()
                        .find(|row| row.addr == addr)
                        .map(|row| Dialog::Forget {
                            name: row.name.clone(),
                            trouble: None,
                        });
            }
            Action::Forget => {
                if let Some(Dialog::Forget { name, .. }) = home.dialog.take() {
                    home.rows.retain(|row| row.name != name);
                }
            }
            Action::Cancel => home.dialog = None,
            _ => {}
        }
    }

    fn change_levels(screen: &mut Screen) {
        if let Screen::Home(home) = screen {
            for row in &mut home.rows {
                row.bars = row.bars.map(|(bars, weak)| (bars % 4 + 1, weak));
                row.battery = row.battery.map(|(percent, low)| ((percent + 1) % 100, low));
            }
        }
    }

    fn second(context: &ComponentContext<Program>) -> ComponentTimer {
        context.set_timeout(Duration::from_secs(1), Message::Second)
    }

    impl Program {
        fn wait(&mut self, context: &ComponentContext<Self>) {
            self._clock =
                (!self.next.is_empty()).then(|| context.set_timeout(self.each, Message::Next));
        }
    }

    fn drawing(name: &str) -> Drawing {
        drawing_named(name).unwrap_or_else(|| std::process::exit(2))
    }

    impl Component for Program {
        type Input = Asked;
        type Message = Message;

        fn create(asked: &Asked, context: &ComponentContext<Self>) -> Self {
            window::attach(context, Message::Attached);
            let drawing = drawing(&asked.name);
            let mut next = VecDeque::from(drawing.screens);
            let mut each = Duration::from_millis(200);
            if let Some(writes) = asked.writes {
                next.drain(..next.len() - 1);
                next.extend(self::drawing("home-one").screens);
                each = writes;
            }
            Program {
                shown: Shown {
                    screen: next.pop_front().expect("a drawing has a screen"),
                    // Lets an Escape that reaches the page show, as `Back` opens another drawing.
                    goes_back: drawing.goes_back || asked.live,
                    unopened: drawing.unopened,
                },
                details: drawing.details,
                next,
                each,
                _clock: None,
                _second: asked.live.then(|| second(context)),
            }
        }

        fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
            match message {
                Message::Attached => self.wait(context),
                Message::Next => {
                    if let Some(screen) = self.next.pop_front() {
                        self.shown.screen = screen;
                    }
                    self.wait(context);
                }
                Message::Second => {
                    change_levels(&mut self.shown.screen);
                    self._second = Some(second(context));
                }
                Message::Does(Does::Act(action)) => act(&mut self.shown, action),
                Message::Does(_) => {}
            }
        }

        fn view(&self, asked: &Asked, context: &mut ViewContext<Self>) -> View {
            context.window_visuals(window::visuals().theme(asked.theme));
            let content = window::view(&self.shown, context.callback(Message::Does));
            if self.details {
                window::opened(content)
            } else {
                content
            }
        }
    }
}
