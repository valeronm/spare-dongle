//! What the window shows, drawn from a screen and the words of its page.

mod home;
mod pair;
mod parts;
mod setup;

use std::cell::Cell;
use std::rc::Rc;

use spare_dongle_desktop::focus::{self, By, Control, Focus, Place};
use spare_dongle_desktop::model::{Action, PairStage, Screen};
use spare_dongle_desktop::page::{self, Does, Page, Question, System};
use spare_dongle_desktop::text;
use windows_reactor::*;

use crate::native;
use parts::{Draw, Own};

#[derive(Clone, PartialEq)]
pub struct Shown {
    pub screen: Screen,
    pub goes_back: bool,
}

impl Shown {
    fn words(&self) -> Page {
        page::page(&self.screen, System::Windows)
    }

    /// Call after each change of the screen, and once the window is attached.
    pub fn hold_open(&self) {
        native::hold_open(self.words().stays_open);
    }
}

pub fn policy() -> WindowPolicy {
    WindowPolicy::new().title(page::APP)
}

pub fn visuals() -> WindowVisuals {
    WindowVisuals::new()
        .backdrop(SystemBackdrop::Mica)
        .client_size(parts::WIDTH, 620.0)
        .constraints(WindowConstraints {
            min_width: Some(360.0),
            min_height: Some(420.0),
            ..WindowConstraints::default()
        })
}

/// `attached` is sent once the window is there and `native` has it.
pub fn attach<C: Component>(context: &ComponentContext<C>, attached: C::Message) {
    let queued = context.run_window(move |window| {
        native::attach(&window);
        attached
    });
    assert!(queued, "the window takes no work");
}

/// `content` with its details shown from the start.
pub fn opened(content: View) -> View {
    parts::OPENED.with(|opened| provide(opened, true, content))
}

/// `ThemeBrush` has no green or yellow.
#[derive(Clone, Copy)]
struct Colors {
    success: Brush,
    caution: Brush,
    /// The opacity of text that matters less.
    dim: f64,
}

impl Colors {
    fn new(scheme: Option<ColorScheme>, high_contrast: bool) -> Colors {
        let solid = |r, g, b| Brush::from(Color::rgb(r, g, b));
        let (success, caution) = match scheme {
            Some(ColorScheme::Light) if !high_contrast => {
                (solid(0x0F, 0x7B, 0x0F), solid(0x9D, 0x5D, 0x00))
            }
            Some(ColorScheme::Dark) if !high_contrast => {
                (solid(0x6C, 0xCB, 0x5F), solid(0xFC, 0xE1, 0x00))
            }
            _ => {
                let text = Brush::from(ThemeBrush::PrimaryText);
                (text, text)
            }
        };
        Colors {
            success,
            caution,
            dim: if high_contrast { 1.0 } else { 0.7 },
        }
    }
}

/// Call each second, since nothing else notices that the user turned high contrast on or off.
pub fn view(shown: &Shown, act: Callback<Does>) -> View {
    View::component::<Frame>(Input {
        shown: shown.clone(),
        act,
        high_contrast: native::high_contrast(),
    })
}

#[derive(Clone, PartialEq)]
struct Input {
    shown: Shown,
    act: Callback<Does>,
    high_contrast: bool,
}

#[derive(Clone)]
enum Message {
    Does(Does),
    /// The question, and whether the user confirmed it.
    Answered(Box<Question>, bool),
    Scheme(ColorScheme),
    Focused(String, Control, By),
    AnythingFocused,
    Left(String),
    /// Whether a control took the focus it was asked to.
    Asked(bool),
    Look,
}

#[derive(Default)]
struct Targets {
    heading: ElementRef,
    own: ElementRef,
    link: ElementRef,
    main: ElementRef,
    back: ElementRef,
}

impl Targets {
    fn at(&self, place: Place) -> &ElementRef {
        match place {
            Place::Heading => &self.heading,
            Place::Own => &self.own,
            Place::Link => &self.link,
            Place::Main => &self.main,
            Place::Back => &self.back,
        }
    }
}

struct Frame {
    identity: String,
    stage: Option<PairStage>,
    stopped: bool,
    focus: Focus,
    targets: Targets,
    /// The page doesn't change with it, so no message carries it.
    after_key: Rc<Cell<bool>>,
    /// An open question keeps the focus from a new page until it closes.
    owes_focus: bool,
    scheme: Option<ColorScheme>,
    /// What to announce and from where, and a number that changes with each announcement.
    said: (Option<(Place, String)>, u64),
    // Dropping it cancels its message.
    _look: Option<ComponentTimer>,
}

impl Frame {
    fn show(&mut self, shown: &Shown) {
        let words = shown.words();
        let identity = page::identity(&shown.screen);
        let stage = match &shown.screen {
            Screen::Pair(pair) => Some(pair.stage.clone()),
            _ => None,
        };
        if identity != self.identity {
            self.owes_focus = true;
        } else {
            self.focus.changed(&words);
            if words.stopped.is_some() && !self.stopped {
                self.say(Place::Main, page::aloud(&words));
            }
            if let Some(PairStage::Click { right, done }) = &stage
                && stage != self.stage
            {
                self.say(Place::Own, text::click_aloud(right, *done));
            }
        }
        if self.owes_focus && page::question(&shown.screen).is_none() {
            self.owes_focus = false;
            self.focus.open(focus::first(&shown.screen, &words));
        }
        self.stopped = words.stopped.is_some();
        (self.identity, self.stage) = (identity, stage);
    }

    fn say(&mut self, from: Place, text: String) {
        self.said = (Some((from, text)), self.said.1 + 1);
    }

    fn announce(&self, context: &mut ViewContext<Self>) {
        let (said, count) = &self.said;
        let said = said
            .as_ref()
            .map(|(from, text)| (self.targets.at(*from).clone(), text.clone()));
        context.use_effect("announce", *count, move || {
            if let Some((from, text)) = said {
                let latest = AutomationNotificationProcessing::ImportantMostRecent;
                let notification = AutomationNotification::new(text)
                    .kind(AutomationNotificationKind::Other)
                    .processing(latest);
                // The page shows it all the same.
                let _ = from.request_notification(notification);
            }
            None
        });
    }

    fn ask_focus(&self, context: &mut ViewContext<Self>) {
        let (place, count) = self.focus.wanted();
        let target = place.map(|place| self.targets.at(place).clone());
        let asked = context.callback(Message::Asked);
        context.use_effect("focus", count, move || {
            if let Some(target) = target {
                let answered = asked.clone();
                let took = move |took: Result<bool, _>| answered.call(took.unwrap_or(false));
                if !target.request_focus_result(took) {
                    asked.call(false);
                }
            }
            None
        });
    }
}

impl Component for Frame {
    type Input = Input;
    type Message = Message;

    fn create(input: &Input, _: &ComponentContext<Self>) -> Self {
        let mut frame = Frame {
            identity: String::new(),
            stage: None,
            stopped: false,
            focus: Focus::default(),
            targets: Targets::default(),
            after_key: Rc::default(),
            owes_focus: false,
            scheme: None,
            said: (None, 0),
            _look: None,
        };
        frame.show(&input.shown);
        frame
    }

    fn input_changed(&mut self, input: &Input, _: &ComponentContext<Self>) {
        self.show(&input.shown);
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        let input = context.input();
        match message {
            Message::Does(does) => input.act.call(does),
            Message::Answered(question, confirmed) => {
                // A question that closed because the screen changed is no longer the user's to
                // answer.
                if page::question(&input.shown.screen).as_ref() == Some(&*question) {
                    let action = if confirmed {
                        question.action
                    } else {
                        Action::Cancel
                    };
                    input.act.call(Does::Act(action));
                }
            }
            Message::Scheme(scheme) => self.scheme = Some(scheme),
            Message::Focused(id, control, by) => {
                self.focus.got(&id, control, by, self.after_key.get());
            }
            Message::AnythingFocused => self.focus.anything_got(),
            Message::Left(id) => self.focus.lost(&id),
            Message::Asked(taken) => {
                let wait = Focus::answered(taken);
                self._look = Some(context.set_timeout(wait, Message::Look));
            }
            Message::Look => self.focus.look(),
        }
    }

    fn view(&self, input: &Input, context: &mut ViewContext<Self>) -> View {
        context.on_color_scheme(context.callback(Message::Scheme));
        self.ask_focus(context);
        self.announce(context);
        let screen = &input.shown.screen;
        let words = input.shown.words();
        let draw = Draw {
            words: &words,
            first: focus::first(screen, &words),
            focus: &self.focus,
            targets: &self.targets,
            colors: Colors::new(self.scheme, input.high_contrast),
            context,
        };
        let question = page::question(screen);
        let back = input
            .shown
            .goes_back
            .then(|| draw.act(Does::Act(Action::Back)));
        let mut rows = vec![keyed("top", parts::top(&draw, back.clone()))];
        if let Some(failure) = words.banner {
            rows.push(keyed("banner", parts::banner(failure).grid_row(1)));
        }
        rows.push(keyed(
            self.identity.as_str(),
            ScrollView::new()
                .grid_row(2)
                .content(parts::body(&draw, own(&draw, screen))),
        ));
        // A button keeps a press from reaching the page, but not the pointer's entering and moving.
        let pointer = || {
            let after_key = self.after_key.clone();
            RoutedCallback::new(move |_: PointerEventInfo| {
                after_key.set(false);
                false
            })
        };
        let back = back.filter(|_| question.is_none());
        let content = Border::new()
            .on_got_focus(context.callback(|_: FocusEventInfo| Message::AnythingFocused))
            .on_pointer_entered(pointer())
            .on_pointer_moved(pointer())
            .on_preview_key_down(pressed(self.after_key.clone(), back))
            .content(
                Grid::new()
                    .rows([GridLength::Auto, GridLength::Auto, GridLength::STAR])
                    .keyed_children(rows),
            );
        match question {
            Some(question) => content.content_dialog(ask(question, context)),
            None => content.into(),
        }
    }
}

fn own(draw: &Draw, screen: &Screen) -> Own {
    let middle = |view| Own {
        middle: view,
        ..Own::default()
    };
    match screen {
        Screen::Boards(boards) => middle(Some(setup::boards(draw, boards))),
        Screen::SetUp { boards, chosen, .. } => {
            middle(setup::choices(draw, boards, chosen.as_ref()))
        }
        Screen::Connection(screen) if screen.first => {
            middle(Some(setup::connections(draw, screen)))
        }
        Screen::Connection(screen) => Own {
            top: Some(setup::connections(draw, screen)),
            ..Own::default()
        },
        Screen::Pair(pair) => middle(pair::stage(draw, &pair.stage)),
        Screen::Home(home) if home.rows.is_empty() => Own {
            end: home::update_alone(draw, home),
            ..Own::default()
        },
        Screen::Home(home) => middle(Some(home::devices(draw, home))),
        _ => Own::default(),
    }
}

fn pressed(after_key: Rc<Cell<bool>>, back: Option<Callback<()>>) -> RoutedCallback<KeyEventInfo> {
    RoutedCallback::new(move |pressed: KeyEventInfo| {
        after_key.set(true);
        // The library's accelerators have no Escape.
        match &back {
            Some(back) if pressed.key == VirtualKey::ESCAPE => {
                back.call(());
                true
            }
            _ => false,
        }
    })
}

fn ask(question: Question, context: &ViewContext<Frame>) -> ContentDialog {
    let default = if question.cancel_is_default() {
        ContentDialogButton::Close
    } else {
        ContentDialogButton::Primary
    };
    let mut said = vec![keyed("body", parts::text(&question.body))];
    said.extend(question.details.as_deref().map(parts::details));
    let asked = Box::new(question.clone());
    ContentDialog::new()
        .title(question.heading)
        .content(StackPanel::new().spacing(12.0).keyed_children(said))
        .primary_button_text(question.confirm)
        .close_button_text(page::CANCEL)
        .default_button(default)
        .on_closed(context.callback(move |result: ContentDialogResult| {
            Message::Answered(asked.clone(), result == ContentDialogResult::Primary)
        }))
        .is_open(true)
}
