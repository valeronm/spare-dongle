//! What the pages are made of.

use std::collections::HashSet;

use diagclient::protocol::ZephyrBoard;
use spare_dongle_desktop::focus::{By, Control, Focus, Place};
use spare_dongle_desktop::page::{self, Back, Does, Page, Picture, Press, Step, Waiting};
use spare_dongle_desktop::photos;
use windows_reactor::*;

use super::{Colors, Frame, Message, Targets};
use crate::native;

/// The window's width at first, and the most a page fills of a wider one.
pub(super) const WIDTH: f64 = 460.0;

thread_local! {
    pub(super) static OPENED: Context<bool> = Context::new(false);
}

pub(super) fn top(draw: &Draw, back: Option<Callback<()>>) -> View {
    const BACK: &str = "\u{E72B}";
    const ADD: &str = "\u{E710}";
    let words = draw.words;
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
        let add = draw.act(press.does.clone());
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

/// What only one page has, by where it stands.
#[derive(Default)]
pub(super) struct Own {
    pub(super) top: Option<View>,
    /// Between the texts and the buttons.
    pub(super) middle: Option<View>,
    pub(super) end: Option<View>,
}

pub(super) struct Row<'a> {
    pub(super) id: &'a str,
    pub(super) place: Option<Place>,
    pub(super) title: &'a str,
    pub(super) subtitle: &'a str,
    pub(super) does: Does,
}

pub(super) struct Draw<'a> {
    pub(super) words: &'a Page,
    pub(super) first: Place,
    pub(super) focus: &'a Focus,
    pub(super) targets: &'a Targets,
    pub(super) colors: Colors,
    pub(super) context: &'a ViewContext<Frame>,
}

impl Draw<'_> {
    pub(super) fn act(&self, does: Does) -> Callback<()> {
        self.context.message(Message::Does(does))
    }

    /// What a screen reader adds to the name of the control at `place`: the page's texts where it
    /// takes the focus first or they are about it, then `own`.
    pub(super) fn told(&self, place: Option<Place>, own: &str) -> String {
        // A page without a heading has texts about its main button.
        let about_main = place == Some(Place::Main) && self.words.heading.is_none();
        let mut told = if place == Some(self.first) || about_main {
            page::aloud(self.words)
        } else {
            String::new()
        };
        if !told.is_empty() && !own.is_empty() {
            told.push(' ');
        }
        told + own
    }

    /// Reports when `view` gets and loses the focus.
    pub(super) fn tracked(
        &self,
        id: &str,
        control: impl Into<Control>,
        view: impl Into<View>,
    ) -> Border {
        let control = control.into();
        let (id, left) = (id.to_string(), id.to_string());
        Border::new()
            .on_got_focus(self.context.callback(move |info: FocusEventInfo| {
                // From a control inside it, the state is not that control's.
                let by = match info.state {
                    ElementFocusState::Programmatic if info.is_direct => By::App,
                    ElementFocusState::Keyboard if info.is_direct => By::Keyboard,
                    _ => By::Unknown,
                };
                Message::Focused(id.clone(), control, by)
            }))
            .on_lost_focus(
                self.context
                    .callback(move |_: FocusEventInfo| Message::Left(left.clone())),
            )
            .content(view)
    }

    /// Holds the focus for `content` that has nothing to press, so that it is read out.
    pub(super) fn reads(
        &self,
        id: &str,
        place: Option<Place>,
        name: &str,
        description: &str,
        content: impl Into<View>,
    ) -> Border {
        let ring: Brush = if self.focus.ring(id) {
            ThemeBrush::PrimaryText.into()
        } else {
            Color::transparent().into()
        };
        let reads = self
            .tracked(id, place, content)
            .is_tab_stop(true)
            .automation_name(name)
            .automation_full_description(description)
            .border_brush(ring)
            .border_thickness(2.0)
            .corner_radius(4.0);
        match place {
            Some(place) => reads.element_ref(self.targets.at(place)),
            None => reads,
        }
    }

    pub(super) fn small(&self, text: &str) -> TextBlock {
        self::text(text).font_size(12.0).opacity(self.colors.dim)
    }

    pub(super) fn state(&self, text: &str, in_use: bool) -> TextBlock {
        if in_use {
            self::text(text)
                .font_size(12.0)
                .foreground(self.colors.success)
        } else {
            self.small(text)
        }
    }

    pub(super) fn button(&self, press: &Press) -> Button {
        let button = Button::new()
            .is_enabled(press.enabled)
            .on_click(self.act(press.does.clone()))
            .content(&*press.label);
        if press.highlighted {
            button.style(ButtonStyle::Accent)
        } else {
            button
        }
    }

    /// `view`, which can be asked to take the focus where it has a place.
    pub(super) fn held<T: Into<View>>(
        &self,
        id: &str,
        place: Option<Place>,
        view: T,
        refer: fn(T, &ElementRef) -> T,
    ) -> Border {
        let view = match place {
            Some(place) => refer(view, self.targets.at(place)),
            None => view,
        };
        self.tracked(id, place, view)
    }

    fn placed(&self, id: &str, place: Place, press: &Press) -> View {
        let place = Some(place);
        let button = self
            .button(press)
            .automation_full_description(self.told(place, ""));
        self.held(id, place, button, Button::element_ref).into()
    }

    /// A whole row to press, which opens another page.
    pub(super) fn leads_on(&self, row: Row) -> View {
        const NEXT: &str = "\u{E76C}";
        let content = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                two_lines(row.title, self.small(row.subtitle)),
                FontIcon::new().glyph(NEXT).font_size(12.0).grid_column(1),
            ));
        let button = Button::new()
            .style(ButtonStyle::Subtle)
            .automation_name(row.title)
            .automation_full_description(self.told(row.place, row.subtitle))
            .on_click(self.act(row.does))
            .padding(Thickness::xy(14.0, 10.0))
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .horizontal_content_alignment(HorizontalAlignment::Stretch)
            .content(content);
        self.held(row.id, row.place, button, Button::element_ref)
            .into()
    }

    fn heading(&self, heading: &str) -> View {
        let shown = text(heading)
            .font_size(28.0)
            .font_weight(FontWeight::SEMI_BOLD)
            .automation_heading_level(AutomationHeadingLevel::Level1);
        // The focus may still be on the heading when the page stops.
        let holds = self.first == Place::Heading || self.words.stopped.is_some();
        let (name, description) = if holds {
            (heading, page::aloud_under_heading(self.words))
        } else {
            ("", String::new())
        };
        self.reads("heading", Some(Place::Heading), name, &description, shown)
            .is_tab_stop(holds)
            // Its text lines up with the page's.
            .margin(Thickness::new(-2.0, 0.0, 0.0, 0.0))
            .into()
    }

    fn link(&self, press: &Press) -> View {
        // The button pads its text in from the page's.
        const INSET: f64 = 12.0;
        let place = Some(Place::Link);
        let link = HyperlinkButton::new()
            .is_enabled(press.enabled)
            .on_click(self.act(press.does.clone()))
            .margin(Thickness::new(-INSET, 0.0, 0.0, 0.0))
            .automation_full_description(self.told(place, ""))
            .content(&*press.label);
        self.held("link", place, link, HyperlinkButton::element_ref)
            .into()
    }

    fn field(&self, label: &str) -> View {
        let own = Some(Place::Own);
        // The app never sets the text, so what the user typed stays.
        let field = TextBox::new()
            .automation_name(label)
            .automation_full_description(self.told(own, ""))
            .header(label);
        self.held("field", own, field, TextBox::element_ref).into()
    }
}

pub(super) fn body(draw: &Draw, own: Own) -> View {
    // Without `..`, so that a new field doesn't compile until it is drawn or ignored here.
    let Page {
        // `top` draws these.
        title: _,
        add: _,
        // `Frame` draws it above the page.
        banner: _,
        // `view` hands it to `native`.
        stays_open: _,
        // Only Linux has these.
        command: _,
        folded: _,
        picture,
        heading,
        texts,
        steps,
        facts,
        field,
        stopped,
        waiting,
        main,
        back,
        note,
        link,
        details,
    } = draw.words;
    let mut said = Vec::new();
    if let Some(picture) = picture.and_then(drawn) {
        said.push(keyed("picture", picture));
    }
    if let Some(heading) = heading {
        said.push(keyed("heading", draw.heading(heading)));
    }
    said.extend(own.top.map(|view| keyed("top", view)));
    for (at, line) in texts.iter().enumerate() {
        said.push(keyed(format!("text {at}"), text(line)));
    }
    for (at, step) in steps.iter().enumerate() {
        said.push(keyed(format!("step {at}"), numbered(at + 1, step)));
    }
    if !facts.is_empty() {
        said.push(keyed("facts", self::facts(draw, facts)));
    }
    said.extend(own.middle.map(|view| keyed("middle", view)));
    said.extend(field.map(|label| keyed("field", draw.field(label))));
    if let Some([what, todo]) = stopped {
        let both = StackPanel::new().spacing(4.0).margin(above(8.0));
        said.push(keyed("stopped", both.children((strong(what), text(todo)))));
    }
    if let Some(waiting) = waiting {
        let heading = heading.as_deref().unwrap_or_default();
        said.push(keyed("waiting", waiting_for(waiting, heading)));
    }
    let main = main.iter().map(|press| ("main", Place::Main, press));
    let back = (*back == Back::BesideMain).then_some(("back", Place::Back, &page::GO_BACK));
    let buttons: Vec<KeyedView> = main
        .chain(back)
        .map(|(id, place, press)| keyed(id, draw.placed(id, place, press)))
        .collect();
    if !buttons.is_empty() {
        let row = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .margin(above(8.0));
        said.push(keyed("buttons", row.keyed_children(buttons)));
    }
    if let Some(note) = note {
        said.push(keyed("note", draw.small(note)));
    }
    if let Some(press) = link {
        said.push(keyed("link", draw.link(press)));
    }
    said.extend(details.as_deref().map(self::details));
    said.extend(own.end.map(|view| keyed("end", view)));
    Border::new()
        .max_width(WIDTH)
        .padding(Thickness::new(24.0, 8.0, 24.0, 24.0))
        .content(StackPanel::new().spacing(12.0).keyed_children(said))
        .into()
}

pub(super) fn photo(board: &ZephyrBoard, width: f64, height: f64) -> Option<Image> {
    let png = photos::of(board)?;
    let photo = Image::new().source_data(EncodedImage::from_static(png));
    Some(photo.width(width).height(height))
}

pub(super) fn strong(text: &str) -> TextBlock {
    self::text(text)
        .font_size(16.0)
        .font_weight(FontWeight::SEMI_BOLD)
}

pub(super) fn group(name: &str) -> TextBlock {
    text(name)
        .font_weight(FontWeight::SEMI_BOLD)
        .automation_heading_level(AutomationHeadingLevel::Level2)
}

pub(super) fn two_lines(first: &str, second: TextBlock) -> StackPanel {
    StackPanel::new()
        .spacing(2.0)
        .vertical_alignment(VerticalAlignment::Center)
        .children((text(first), second))
}

/// A row with a button at its end.
pub(super) fn offers(text: StackPanel, button: impl Into<View>) -> View {
    Grid::new()
        .columns([GridLength::STAR, GridLength::Auto])
        .column_spacing(12.0)
        .margin(Thickness::xy(14.0, 10.0))
        .children((
            text,
            Border::new()
                .vertical_alignment(VerticalAlignment::Center)
                .grid_column(1)
                .content(button),
        ))
        .into()
}

/// A card of rows, each with its key and parted by lines.
pub(super) fn list(rows: impl IntoIterator<Item = (String, View)>) -> Border {
    let mut seen = HashSet::new();
    let rows = rows.into_iter().enumerate().map(|(at, (mut key, row))| {
        // The library ends the program on a repeated key, and boards without a serial share one.
        while !seen.insert(key.clone()) {
            key.push('+');
        }
        let line = (at > 0).then(|| {
            let line = Border::new().height(1.0);
            keyed("line", line.background(ThemeBrush::CardStroke))
        });
        let row = line.into_iter().chain([keyed("row", row)]);
        keyed(key, StackPanel::new().keyed_children(row))
    });
    card().content(StackPanel::new().keyed_children(rows))
}

pub(super) fn above(space: f64) -> Thickness {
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
        Picture::Dongle(board) => photo(board, 100.0, 132.0)
            .map(|photo| photo.horizontal_alignment(HorizontalAlignment::Left).into()),
        Picture::Warning => Some(icon(WARNING, ThemeBrush::SystemCritical)),
        Picture::Paired => Some(icon(COMPLETED, ThemeBrush::AccentText)),
    }
}

pub(super) fn text(text: &str) -> TextBlock {
    TextBlock::new()
        .text(text)
        .text_wrapping(TextWrapping::Wrap)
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

pub(super) fn key(name: &str) -> Border {
    card()
        .min_width(48.0)
        .padding(Thickness::xy(12.0, 8.0))
        .content(
            text(name)
                .font_weight(FontWeight::SEMI_BOLD)
                .horizontal_alignment(HorizontalAlignment::Center),
        )
}

pub(super) fn card() -> Border {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(4.0)
}

fn facts(draw: &Draw, facts: &[(&str, &str)]) -> Border {
    let rows: Vec<View> = facts
        .iter()
        .map(|(what, why)| {
            let what = text(what).font_weight(FontWeight::SEMI_BOLD);
            let row = StackPanel::new().spacing(2.0);
            row.children((what, draw.small(why))).into()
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

pub(super) fn details(text: &str) -> KeyedView {
    keyed("details", View::component::<Fold>(text.to_string()))
}

struct Fold {
    /// `None` until the user opens or closes it.
    open: Option<bool>,
    /// What the copy button says while the timer runs.
    said: Option<(&'static str, ComponentTimer)>,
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
            said: None,
        }
    }

    fn update(&mut self, message: FoldMessage, context: &ComponentContext<Self>) {
        match message {
            FoldMessage::Open(open) => self.open = Some(open),
            FoldMessage::Copy => {
                let said = if native::copy(context.input()) {
                    page::COPIED
                } else {
                    page::NOT_COPIED
                };
                let timer = context.set_timeout(page::COPIED_FOR, FoldMessage::CopiedLongAgo);
                self.said = Some((said, timer));
            }
            FoldMessage::CopiedLongAgo => self.said = None,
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
            .content(match &self.said {
                Some((said, _)) => said,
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
