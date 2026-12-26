//! Shows one of the app's screens without a dongle, or lists their names in a file:
//! `screens <name> <light|dark> [--writing-ends <seconds>]` or `screens --names <file>`.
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
    use spare_dongle_desktop::model::Screen;
    use spare_dongle_desktop::testing::{Drawing, drawings};
    use windows_reactor::*;

    pub fn run() {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let (name, look, writes) = match arguments.as_slice() {
            ["--names", file] => {
                let names: Vec<String> = drawings().into_iter().map(|d| d.name).collect();
                return std::fs::write(file, names.join("\n")).unwrap();
            }
            [name, look] => (name, *look, None),
            [name, look, "--writing-ends", seconds] => match seconds.parse() {
                Ok(seconds) => (name, *look, Some(Duration::from_secs(seconds))),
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
        };
        App::run_component_with_policy::<Program>(asked, window::policy()).unwrap();
    }

    #[derive(Clone, PartialEq)]
    struct Asked {
        name: String,
        theme: WindowTheme,
        /// How long it writes before Home shows.
        writes: Option<Duration>,
    }

    #[derive(Clone)]
    enum Message {
        Attached,
        Next,
    }

    struct Program {
        shown: Shown,
        details: bool,
        next: VecDeque<Screen>,
        each: Duration,
        _clock: Option<ComponentTimer>,
    }

    impl Program {
        fn wait(&mut self, context: &ComponentContext<Self>) {
            self._clock =
                (!self.next.is_empty()).then(|| context.set_timeout(self.each, Message::Next));
        }
    }

    fn drawing(name: &str) -> Drawing {
        let named = drawings().into_iter().find(|drawing| drawing.name == name);
        named.unwrap_or_else(|| std::process::exit(2))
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
                    goes_back: drawing.goes_back,
                },
                details: drawing.details,
                next,
                each,
                _clock: None,
            }
        }

        fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
            if let Message::Next = message
                && let Some(screen) = self.next.pop_front()
            {
                self.shown.screen = screen;
            }
            self.wait(context);
            self.shown.hold_open();
        }

        fn view(&self, asked: &Asked, context: &mut ViewContext<Self>) -> View {
            context.window_visuals(window::visuals().theme(asked.theme));
            let content = window::view(&self.shown, |_| Callback::new(|()| {}));
            if self.details {
                window::opened(content)
            } else {
                content
            }
        }
    }
}
