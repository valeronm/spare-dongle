//! What the window shows, drawn from the words of a page.

mod parts;

use spare_dongle_desktop::model::{Action, Screen};
use spare_dongle_desktop::page::{self, Does, Page, Question, System};
use windows_reactor::*;

use crate::native;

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

pub fn view(shown: &Shown, act: impl Fn(Does) -> Callback<()>) -> View {
    let words = shown.words();
    let question = page::question(&shown.screen);
    let back = shown.goes_back.then(|| act(Does::Act(Action::Back)));
    let mut rows = vec![keyed("top", parts::top(&words, back.clone(), &act))];
    if let Some(failure) = words.banner {
        rows.push(keyed("banner", parts::banner(failure).grid_row(1)));
    }
    rows.push(keyed(
        page::identity(&shown.screen),
        ScrollView::new()
            .grid_row(2)
            .content(parts::body(&words, &act)),
    ));
    let content = Border::new()
        .on_preview_key_down(escape(back.filter(|_| question.is_none())))
        .content(
            Grid::new()
                .rows([GridLength::Auto, GridLength::Auto, GridLength::STAR])
                .keyed_children(rows),
        );
    match question {
        Some(question) => content.content_dialog(ask(question, &act)),
        None => content.into(),
    }
}

/// The library's accelerators have no Escape.
fn escape(back: Option<Callback<()>>) -> RoutedCallback<KeyEventInfo> {
    RoutedCallback::new(move |pressed: KeyEventInfo| match &back {
        Some(back) if pressed.key == VirtualKey::ESCAPE => {
            back.call(());
            true
        }
        _ => false,
    })
}

fn ask(question: Question, act: &impl Fn(Does) -> Callback<()>) -> ContentDialog {
    let default = if question.cancel_is_default() {
        ContentDialogButton::Close
    } else {
        ContentDialogButton::Primary
    };
    let mut said = vec![keyed("body", parts::text(&question.body))];
    said.extend(question.details.as_deref().map(parts::details));
    let confirm = act(Does::Act(question.action));
    let cancel = act(Does::Act(Action::Cancel));
    ContentDialog::new()
        .title(question.heading)
        .content(StackPanel::new().spacing(12.0).keyed_children(said))
        .primary_button_text(question.confirm)
        .close_button_text(page::CANCEL)
        .default_button(default)
        .on_closed(move |result: ContentDialogResult| match result {
            ContentDialogResult::Primary => confirm.call(()),
            _ => cancel.call(()),
        })
        .is_open(true)
}
