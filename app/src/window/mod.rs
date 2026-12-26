//! The one window: it draws the model's screens and hands on what the user does.

mod connection;
mod help;
mod home;
mod pair;
mod parts;
mod setup;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, glib};
use spare_dongle_desktop::model::{Action, Dialog, HomeScreen, Screen};

use parts::{Act, Details, Page, Placed};

pub struct Window(Rc<Inner>);

struct Inner {
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    back: gtk::Button,
    add: gtk::Button,
    holder: adw::Bin,
    act: Act,
    placed: Placed,
    shown: RefCell<Option<Shown>>,
    question: RefCell<Option<adw::AlertDialog>>,
    goes_back: Cell<bool>,
    writing: Cell<bool>,
}

struct Shown {
    screen: Screen,
    page: Page,
}

const CSS: &str = "
    .board:checked { box-shadow: 0 0 0 3px @accent_color; }
    row.connected label.subtitle { color: @success_color; opacity: 1; }
    .paired {
        color: @success_fg_color;
        background: @success_bg_color;
        border-radius: 99px;
        padding: 18px;
    }
";

impl Window {
    /// `act` is called from inside GTK's signals, so it must not call `show`.
    pub fn new(app: &adw::Application, act: impl Fn(Action) + 'static) -> Window {
        let act: Act = Rc::new(act);
        let title = adw::WindowTitle::new("SpareDongle", "");
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Back")
            .visible(false)
            .build();
        let to_back = act.clone();
        back.connect_clicked(move |_| to_back(Action::Back));
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&back);
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Add Device")
            .visible(false)
            .build();
        let to_add = act.clone();
        add.connect_clicked(move |_| to_add(Action::AddDevice));
        header.pack_start(&add);
        let holder = adw::Bin::new();
        let content = adw::ToolbarView::builder().content(&holder).build();
        content.add_top_bar(&header);
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("SpareDongle")
            .default_width(460)
            .default_height(620)
            .width_request(360)
            .height_request(360)
            .content(&content)
            .build();
        style(&window);
        let inner = Rc::new(Inner {
            window,
            title,
            back,
            add,
            holder,
            act,
            placed: Placed::default(),
            shown: RefCell::new(None),
            question: RefCell::new(None),
            goes_back: Cell::new(false),
            writing: Cell::new(false),
        });
        let placed = inner.placed.clone();
        inner
            .window
            .connect_focus_widget_notify(move |_| placed.set(false));
        inner.window.add_controller(escape(Rc::downgrade(&inner)));
        let writes = Rc::downgrade(&inner);
        inner.window.connect_close_request(move |_| {
            match writes.upgrade().is_some_and(|inner| inner.writing.get()) {
                true => glib::Propagation::Stop,
                false => glib::Propagation::Proceed,
            }
        });
        Window(inner)
    }

    pub fn present(&self) {
        self.0.window.present();
        if let Some(Shown { page, .. }) = &*self.0.shown.borrow() {
            self.0.focus(page);
        }
    }

    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.window
    }

    /// A page whose data alone changed stays, with its focus and its scrolling.
    pub fn show(&self, screen: &Screen, goes_back: bool) {
        let inner = &self.0;
        let writing = matches!(screen, Screen::Writing { .. });
        inner.writing.set(writing);
        inner.window.set_deletable(!writing);
        inner.goes_back.set(goes_back);
        let mut shown = inner.shown.borrow_mut();
        if shown.as_ref().is_none_or(|s| s.screen != *screen) {
            let question = Question::of(screen);
            let asks = shown.as_ref().and_then(|s| Question::of(&s.screen)) != question;
            if asks && let Some(answered) = inner.question.take() {
                answered.force_close();
            }
            match shown.as_mut() {
                Some(at) if at.page.update(screen) => at.screen = screen.clone(),
                _ => {
                    let mut page = inner.page(screen);
                    inner.open(&mut page);
                    *shown = Some(Shown {
                        screen: screen.clone(),
                        page,
                    });
                }
            }
            if asks && let Some(question) = question {
                inner.ask(question);
            }
        }
        if let Some(Shown { page, .. }) = &*shown {
            inner.back.set_visible(goes_back && !page.own_back);
            // GTK leaves the focus on a widget that was just hidden.
            let lost = || GtkWindowExt::focus(&inner.window).is_none_or(|at| !at.is_visible());
            // Before the window is there, nothing in it can take the focus.
            if inner.window.is_visible() && inner.question.borrow().is_none() && lost() {
                inner.focus(page);
            }
        }
    }
}

impl Inner {
    fn page(&self, screen: &Screen) -> Page {
        let (act, placed) = (&self.act, &self.placed);
        match screen {
            Screen::PlugIn => setup::plug_in(act),
            Screen::NotFoundHelp => help::not_found(),
            Screen::Boards(rows) => setup::boards(act, rows),
            Screen::Access { installing, failed } => {
                setup::access(act, *installing, failed.as_ref())
            }
            Screen::SetUp {
                boards,
                chosen,
                convert,
            } => setup::set_up(act, boards, chosen.as_ref(), *convert),
            Screen::AskUpdate { convert } => setup::update_needed(act, *convert),
            Screen::Writing {
                setup,
                percent,
                convert,
            } => setup::writing(*setup, *percent, *convert),
            Screen::Ended { writing } => help::ended(*writing, &self.close_button()),
            Screen::WriteFailed {
                setup,
                failure,
                present,
            } => setup::write_failed(act, placed, *setup, failure, *present),
            Screen::UpdateApp => help::update_app(),
            Screen::CantUse { details } => help::cant_use(details),
            Screen::CantList { details } => help::cant_list(details),
            Screen::Starting => setup::starting(),
            Screen::Connection(screen) if screen.first => {
                connection::first_choice(act, screen.chosen)
            }
            Screen::Connection(screen) => connection::choice(act, screen),
            Screen::Switching { to } => connection::switching(*to),
            Screen::SwitchFailed {
                to,
                trouble,
                present,
            } => connection::switch_failed(act, placed, *to, trouble.as_ref(), *present),
            Screen::Pair(screen) => pair::pair(act, placed, screen),
            Screen::PairHelp(protocol) => pair::pair_help(act, *protocol),
            Screen::TryIt {
                name,
                kind,
                another,
            } => pair::try_it(act, name.as_deref(), *kind, *another),
            Screen::Home(screen) => home::home(act, screen),
        }
    }

    fn open(&self, page: &mut Page) {
        self.title.set_title(page.title);
        self.add.set_visible(page.adds);
        self.holder.set_child(Some(&page.widget));
        page.describe();
        GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
    }

    fn focus(&self, page: &Page) {
        // One that is hidden would take the focus all the same.
        let takes = |first: &gtk::Widget| first.is_visible() && first.grab_focus();
        if !page.first.iter().any(takes) {
            page.widget.child_focus(gtk::DirectionType::TabForward);
        }
        self.placed.set(true);
    }

    fn close_button(&self) -> gtk::Button {
        let close = gtk::Button::builder()
            .label("Close")
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        let window = self.window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
        close
    }

    fn ask(self: &Rc<Self>, question: Question) {
        const CANCEL: &str = "cancel";
        const CONFIRM: &str = "confirm";
        let dialog = adw::AlertDialog::new(Some(&question.heading), Some(&question.body));
        dialog.add_responses(&[(CANCEL, "Cancel"), (CONFIRM, question.confirm)]);
        dialog.set_response_appearance(CONFIRM, question.appearance);
        dialog.set_default_response(Some(match question.appearance {
            adw::ResponseAppearance::Destructive => CANCEL,
            _ => CONFIRM,
        }));
        dialog.set_close_response(CANCEL);
        if let Some(details) = &question.details {
            dialog.set_extra_child(Some(&Details::new(Some(details)).widget));
        }
        let inner = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            let Some(inner) = inner.upgrade() else { return };
            // Closed by `show`, the question is no longer the user's to answer.
            if inner.question.take().is_some() {
                (inner.act)(match response {
                    CONFIRM => question.action.clone(),
                    _ => Action::Cancel,
                });
            }
        });
        dialog.present(Some(&self.window));
        self.question.replace(Some(dialog));
    }
}

/// Asked over Home.
#[derive(PartialEq)]
struct Question {
    heading: String,
    body: String,
    confirm: &'static str,
    appearance: adw::ResponseAppearance,
    action: Action,
    details: Option<String>,
}

impl Question {
    fn of(screen: &Screen) -> Option<Question> {
        let Screen::Home(HomeScreen {
            dialog: Some(dialog),
            ..
        }) = screen
        else {
            return None;
        };
        Some(match dialog {
            Dialog::Update { convert } => Question {
                heading: setup::ASK_UPDATE.into(),
                body: setup::update_warning(*convert),
                confirm: "Update",
                appearance: adw::ResponseAppearance::Suggested,
                action: Action::Update,
                details: None,
            },
            Dialog::Forget { name, trouble } => home::forget(name, trouble.as_ref()),
        })
    }
}

fn escape(inner: Weak<Inner>) -> gtk::ShortcutController {
    let back = gtk::CallbackAction::new(move |_, _| match inner.upgrade() {
        Some(inner) if inner.goes_back.get() => {
            (inner.act)(Action::Back);
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    let controller = gtk::ShortcutController::new();
    controller.add_shortcut(gtk::Shortcut::new(
        Some(gtk::KeyvalTrigger::new(
            gdk::Key::Escape,
            gdk::ModifierType::empty(),
        )),
        Some(back),
    ));
    controller
}

fn style(window: &adw::ApplicationWindow) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(
        &WidgetExt::display(window),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
