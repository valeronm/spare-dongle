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
use gtk::{gdk, gio, glib};
use spare_dongle_desktop::model::{Action, Screen};
use spare_dongle_desktop::page::{self, Back, Does, Question, System};

use parts::{Act, Details, Live, Page, Placed, Words, plain};

pub struct Window(Rc<Inner>);

struct Inner {
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    back: gtk::Button,
    add: Live,
    unopened: adw::Banner,
    holder: adw::Bin,
    act: Act,
    placed: Placed,
    shown: RefCell<Option<Shown>>,
    question: RefCell<Option<adw::AlertDialog>>,
    goes_back: Cell<bool>,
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
    pub fn new(app: &adw::Application, act: impl Fn(Does) + 'static) -> Window {
        let act: Act = Rc::new(act);
        let title = adw::WindowTitle::new(page::APP, "");
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text(page::BACK)
            .visible(false)
            .build();
        let to_back = act.clone();
        back.connect_clicked(move |_| to_back(Does::Act(Action::Back)));
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&back);
        let add = Live::icon("list-add-symbolic", &act);
        header.pack_start(&add.button);
        let holder = adw::Bin::new();
        let content = adw::ToolbarView::builder().content(&holder).build();
        content.add_top_bar(&header);
        let unopened = adw::Banner::builder().use_markup(false).build();
        content.add_top_bar(&unopened);
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(page::APP)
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
            unopened,
            holder,
            act,
            placed: Placed::default(),
            shown: RefCell::new(None),
            question: RefCell::new(None),
            goes_back: Cell::new(false),
        });
        let placed = inner.placed.clone();
        inner
            .window
            .connect_focus_widget_notify(move |_| placed.set(false));
        inner.window.add_controller(escape(Rc::downgrade(&inner)));
        inner
            .window
            .connect_close_request(|window| match window.is_deletable() {
                true => glib::Propagation::Proceed,
                false => glib::Propagation::Stop,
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

    /// Opens a page on the web, and tells `ended` whether that failed.
    pub fn launch(&self, page: &str, ended: impl FnOnce(bool) + 'static) {
        let window = Some(&self.0.window);
        gtk::UriLauncher::new(page).launch(window, gio::Cancellable::NONE, move |result| {
            // The user can close the system's own question which browser to use.
            let failed = |error: glib::Error| {
                !error.matches(gtk::DialogError::Dismissed)
                    && !error.matches(gtk::DialogError::Cancelled)
            };
            ended(result.is_err_and(failed));
        });
    }

    /// Shows the address of a page that failed to open, until called with `None`.
    pub fn show_unopened(&self, address: Option<&str>) {
        let banner = &self.0.unopened;
        if let Some(address) = address {
            banner.set_title(&page::cant_open(address));
        }
        banner.set_revealed(address.is_some());
    }

    /// A page whose data alone changed stays, with its focus and its scrolling.
    pub fn show(&self, screen: &Screen, goes_back: bool) {
        let inner = &self.0;
        inner.goes_back.set(goes_back);
        let words = page::page(screen, System::Linux);
        let mut shown = inner.shown.borrow_mut();
        if shown.as_ref().is_none_or(|s| s.screen != *screen) {
            let question = page::question(screen);
            let asks = shown.as_ref().and_then(|s| page::question(&s.screen)) != question;
            if asks && let Some(answered) = inner.question.take() {
                answered.force_close();
            }
            match shown.as_mut() {
                Some(Shown {
                    screen: at,
                    page:
                        Page {
                            update: Some(update),
                            ..
                        },
                }) if page::identity(at) == page::identity(screen) => {
                    update(&words, screen);
                    *at = screen.clone();
                }
                _ => {
                    let mut page = inner.page(&words, screen);
                    inner.open(&words, &mut page);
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
            inner.back.set_visible(goes_back && words.back == Back::Top);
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
    fn page(&self, words: &Words, screen: &Screen) -> Page {
        let (act, placed) = (&self.act, &self.placed);
        match screen {
            Screen::AskUpdate { .. }
            | Screen::Ended { .. }
            | Screen::UpdateApp
            | Screen::Starting
            | Screen::Switching { .. } => plain(words, act),
            Screen::PlugIn => setup::plug_in(words, act),
            Screen::NotFoundHelp => help::not_found(words),
            Screen::Boards(rows) => setup::boards(words, act, rows),
            Screen::Access { .. } => setup::access(words, act),
            Screen::SetUp { boards, chosen, .. } => {
                setup::set_up(words, act, boards, chosen.as_ref())
            }
            Screen::Writing { .. } => setup::writing(words),
            Screen::WriteFailed { .. } | Screen::SwitchFailed { .. } => {
                setup::failed(words, act, placed)
            }
            Screen::CantUse { .. } => help::cant_use(words, act),
            Screen::CantList { .. } => help::cant_list(words, act),
            Screen::Connection(screen) if screen.first => {
                connection::first_choice(words, act, screen)
            }
            Screen::Connection(screen) => connection::choice(words, act, screen),
            Screen::Pair(screen) => pair::pair(words, act, placed, screen),
            Screen::PairHelp(_) => pair::pair_help(words, act),
            Screen::TryIt { .. } => pair::try_it(words, act),
            Screen::Home(screen) => home::home(words, act, screen),
        }
    }

    fn open(&self, words: &Words, page: &mut Page) {
        self.title.set_title(words.title);
        self.add.show(words.add.as_ref());
        self.window.set_deletable(!words.stays_open);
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

    fn ask(self: &Rc<Self>, question: Question) {
        const CANCEL: &str = "cancel";
        const CONFIRM: &str = "confirm";
        let dialog = adw::AlertDialog::new(Some(&question.heading), Some(&question.body));
        dialog.add_responses(&[(CANCEL, page::CANCEL), (CONFIRM, question.confirm)]);
        dialog.set_response_appearance(
            CONFIRM,
            if question.destructive {
                adw::ResponseAppearance::Destructive
            } else {
                adw::ResponseAppearance::Suggested
            },
        );
        dialog.set_default_response(Some(if question.cancel_is_default() {
            CANCEL
        } else {
            CONFIRM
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
                let action = match response {
                    CONFIRM => question.action.clone(),
                    _ => Action::Cancel,
                };
                (inner.act)(Does::Act(action));
            }
        });
        dialog.present(Some(&self.window));
        self.question.replace(Some(dialog));
    }
}

fn escape(inner: Weak<Inner>) -> gtk::ShortcutController {
    let back = gtk::CallbackAction::new(move |_, _| match inner.upgrade() {
        Some(inner) if inner.goes_back.get() => {
            (inner.act)(Does::Act(Action::Back));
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
