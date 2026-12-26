//! What the pages are made of.

use diagclient::protocol::HOLYIOT;
use spare_dongle_desktop::page::{self, Back, Does, Page, Picture, Press, Step, Waiting};
use spare_dongle_desktop::photos;
use windows_reactor::*;

use crate::native;

/// The window's width at first, and the most a page fills of a wider one.
pub(super) const WIDTH: f64 = 460.0;

const DIM: f64 = 0.7;

thread_local! {
    pub(super) static OPENED: Context<bool> = Context::new(false);
}

pub(super) fn top(
    words: &Page,
    back: Option<Callback<()>>,
    act: &impl Fn(Does) -> Callback<()>,
) -> View {
    const BACK: &str = "\u{E72B}";
    const ADD: &str = "\u{E710}";
    let mut row = vec![keyed(
        "title",
        TextBlock::new()
            .text(words.title)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .vertical_alignment(VerticalAlignment::Center)
            .margin(Thickness::xy(8.0, 0.0))
            .grid_column(1),
    )];
    if let Some(back) = back.filter(|_| words.back == Back::Top) {
        row.push(keyed("back", icon_button(0, BACK, page::BACK, back)));
    }
    if let Some(press) = &words.add {
        let add = act(press.does.clone());
        row.push(keyed("add", icon_button(2, ADD, &press.label, add)));
    }
    Grid::new()
        .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
        .min_height(36.0)
        .margin(Thickness::xy(8.0, 6.0))
        .keyed_children(row)
        .into()
}

fn icon_button(column: i32, glyph: &str, name: &str, on_click: Callback<()>) -> View {
    Button::new()
        .style(ButtonStyle::Subtle)
        .automation_name(name)
        .on_click(on_click)
        .content(FontIcon::new().glyph(glyph).font_size(16.0))
        .grid_column(column)
        .tooltip(name)
}

pub(super) fn banner(failure: &str) -> InfoBar {
    InfoBar::new()
        .severity(InfoBarSeverity::Warning)
        .message(failure)
        .is_closable(false)
        .is_open(true)
}

pub(super) fn body(words: &Page, act: &impl Fn(Does) -> Callback<()>) -> View {
    let mut said = Vec::new();
    if let Some(picture) = words.picture.and_then(drawn) {
        said.push(keyed("picture", picture));
    }
    if let Some(heading) = &words.heading {
        said.push(keyed("heading", self::heading(heading)));
    }
    for (at, line) in words.texts.iter().enumerate() {
        said.push(keyed(format!("text {at}"), text(line)));
    }
    for (at, step) in words.steps.iter().enumerate() {
        said.push(keyed(format!("step {at}"), numbered(at + 1, step)));
    }
    if !words.facts.is_empty() {
        said.push(keyed("facts", facts(&words.facts)));
    }
    if let Some([what, todo]) = words.stopped {
        let what = text(what)
            .font_size(16.0)
            .font_weight(FontWeight::SEMI_BOLD);
        let both = StackPanel::new().spacing(4.0).margin(above(8.0));
        said.push(keyed("stopped", both.children((what, text(todo)))));
    }
    if let Some(waiting) = &words.waiting {
        let heading = words.heading.as_deref().unwrap_or_default();
        said.push(keyed("waiting", waiting_for(waiting, heading)));
    }
    let back = (words.back == Back::BesideMain).then_some(&page::GO_BACK);
    let buttons: Vec<View> = words
        .main
        .iter()
        .chain(back)
        .map(|press| button(press, act).into())
        .collect();
    if !buttons.is_empty() {
        let row = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .margin(above(8.0));
        said.push(keyed("buttons", row.children(buttons)));
    }
    if let Some(note) = words.note {
        said.push(keyed("note", small(note)));
    }
    for (at, press) in words.links.iter().enumerate() {
        said.push(keyed(format!("link {at}"), link(press, act)));
    }
    said.extend(words.details.as_deref().map(details));
    Border::new()
        .max_width(WIDTH)
        .padding(Thickness::new(24.0, 8.0, 24.0, 24.0))
        .content(StackPanel::new().spacing(12.0).keyed_children(said))
        .into()
}

fn above(space: f64) -> Thickness {
    Thickness::new(0.0, space, 0.0, 0.0)
}

fn drawn(picture: Picture) -> Option<View> {
    const WARNING: &str = "\u{E7BA}";
    const COMPLETED: &str = "\u{E930}";
    let icon = |glyph, color: ThemeBrush| {
        FontIcon::new()
            .glyph(glyph)
            .font_size(48.0)
            .foreground(color)
            .horizontal_alignment(HorizontalAlignment::Left)
            .into()
    };
    match picture {
        Picture::Dongle => photos::of(&HOLYIOT).map(|png| {
            Image::new()
                .source_data(EncodedImage::from_static(png))
                .width(100.0)
                .height(132.0)
                .horizontal_alignment(HorizontalAlignment::Left)
                .into()
        }),
        Picture::Warning => Some(icon(WARNING, ThemeBrush::SystemCritical)),
        Picture::Paired => Some(icon(COMPLETED, ThemeBrush::AccentText)),
    }
}

fn heading(text: &str) -> TextBlock {
    self::text(text)
        .font_size(28.0)
        .font_weight(FontWeight::SEMI_BOLD)
        .automation_heading_level(AutomationHeadingLevel::Level1)
}

pub(super) fn text(text: &str) -> TextBlock {
    TextBlock::new()
        .text(text)
        .text_wrapping(TextWrapping::Wrap)
}

fn small(text: &str) -> TextBlock {
    self::text(text).font_size(12.0).opacity(DIM)
}

/// `text` wraps beside `first`, which it would not do in a horizontal panel.
fn beside(first: impl Into<View>, text: TextBlock) -> Grid {
    Grid::new()
        .columns([GridLength::Auto, GridLength::STAR])
        .column_spacing(12.0)
        .children((first, text.grid_column(1)))
}

fn numbered(number: usize, step: &Step) -> View {
    let number = TextBlock::new()
        .text(format!("{number}."))
        .font_weight(FontWeight::SEMI_BOLD);
    let told = beside(number, text(step.text).automation_name(step.aloud()));
    let Some([first, second]) = step.keys else {
        return told.into();
    };
    let plus = text("+").vertical_alignment(VerticalAlignment::Center);
    let keys = StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(8.0)
        .children((key(first), plus, key(second)));
    let both = StackPanel::new().spacing(12.0);
    both.children((told, keys)).into()
}

fn key(name: &str) -> Border {
    card()
        .min_width(48.0)
        .padding(Thickness::xy(12.0, 8.0))
        .content(
            text(name)
                .font_weight(FontWeight::SEMI_BOLD)
                .horizontal_alignment(HorizontalAlignment::Center),
        )
}

fn card() -> Border {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(4.0)
}

fn facts(facts: &[(&str, &str)]) -> Border {
    let rows: Vec<View> = facts
        .iter()
        .map(|(what, why)| {
            let what = text(what).font_weight(FontWeight::SEMI_BOLD);
            let row = StackPanel::new().spacing(2.0);
            row.children((what, small(why))).into()
        })
        .collect();
    card()
        .padding(16.0)
        .content(StackPanel::new().spacing(16.0).children(rows))
}

fn waiting_for(waiting: &Waiting, heading: &str) -> View {
    let what = waiting.text.as_deref().map(text);
    if let Some(part) = waiting.part {
        // Named by the heading, since the text would be said again as the time left changes.
        let bar = ProgressBar::new()
            .maximum(1.0)
            .value(part)
            .automation_name(heading);
        let rows: Vec<View> = [bar.into()]
            .into_iter()
            .chain(what.map(View::from))
            .collect();
        let both = StackPanel::new().spacing(8.0).margin(above(8.0));
        return both.children(rows).into();
    }
    let ring = ProgressRing::new().is_active(true).width(20.0).height(20.0);
    let what = what.unwrap_or_default();
    beside(ring, what.vertical_alignment(VerticalAlignment::Center))
        .margin(above(8.0))
        .into()
}

fn button(press: &Press, act: &impl Fn(Does) -> Callback<()>) -> Button {
    let button = Button::new()
        .is_enabled(press.enabled)
        .on_click(act(press.does.clone()))
        .content(&*press.label);
    if press.highlighted {
        button.style(ButtonStyle::Accent)
    } else {
        button
    }
}

fn link(press: &Press, act: &impl Fn(Does) -> Callback<()>) -> HyperlinkButton {
    // The button pads its text in from the page's.
    const INSET: f64 = 12.0;
    HyperlinkButton::new()
        .is_enabled(press.enabled)
        .on_click(act(press.does.clone()))
        .margin(Thickness::new(-INSET, 0.0, 0.0, 0.0))
        .content(&*press.label)
}

pub(super) fn details(text: &str) -> KeyedView {
    keyed("details", View::component::<Fold>(text.to_string()))
}

struct Fold {
    /// `None` until the user opens or closes it.
    open: Option<bool>,
    /// While it runs, the button says that the text was copied.
    copied: Option<ComponentTimer>,
}

#[derive(Clone)]
enum FoldMessage {
    Open(bool),
    Copy,
    CopiedLongAgo,
}

impl Component for Fold {
    type Input = String;
    type Message = FoldMessage;

    fn create(_: &String, _: &ComponentContext<Self>) -> Self {
        Fold {
            open: None,
            copied: None,
        }
    }

    fn update(&mut self, message: FoldMessage, context: &ComponentContext<Self>) {
        match message {
            FoldMessage::Open(open) => self.open = Some(open),
            FoldMessage::Copy => {
                self.copied = native::copy(context.input())
                    .then(|| context.set_timeout(page::COPIED_FOR, FoldMessage::CopiedLongAgo));
            }
            FoldMessage::CopiedLongAgo => self.copied = None,
        }
    }

    fn view(&self, details: &String, context: &mut ViewContext<Self>) -> View {
        let at_first = OPENED.with(|opened| context.use_context(opened));
        let open = self.open.unwrap_or(at_first);
        let shown = text(details)
            .font_family("Consolas")
            .is_text_selection_enabled(true);
        let copy = Button::new()
            .on_click(context.message(FoldMessage::Copy))
            .content(match self.copied {
                Some(_) => page::COPIED,
                None => page::COPY_DETAILS,
            });
        Expander::new()
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .horizontal_content_alignment(HorizontalAlignment::Stretch)
            .is_expanded(open)
            .on_is_expanded_changed(context.callback(FoldMessage::Open))
            .header(if open {
                page::HIDE_DETAILS
            } else {
                page::SHOW_DETAILS
            })
            .content(StackPanel::new().spacing(12.0).children((shown, copy)))
            .into()
    }
}
