//! What the pages are made of.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use diagclient::protocol::ZephyrBoard;
use gtk::{gdk, gio, glib, pango};
use spare_dongle_desktop::model::{Action, Screen};
use spare_dongle_desktop::page::{self, Does, Picture, Press, Step};
use spare_dongle_desktop::photos;

pub(super) use spare_dongle_desktop::page::Page as Words;

pub(super) type Act = Rc<dyn Fn(Action)>;

/// Whether the focus is where the app put it, so moving it on takes nothing from the user.
pub(super) type Placed = Rc<Cell<bool>>;

type Update = Box<dyn Fn(&Words, &Screen)>;

/// Only for a page with no more than one text.
pub(super) fn text_of(words: &Words) -> &str {
    debug_assert!(words.texts.len() <= 1, "{:?}", words.texts);
    words.texts.first().map_or("", String::as_str)
}

pub(super) struct Page {
    pub(super) widget: gtk::Widget,
    /// The first of these that can takes the focus.
    pub(super) first: Vec<gtk::Widget>,
    body: gtk::Box,
    /// The heading, and what holds the focus for it.
    heading: Option<(gtk::Label, gtk::Overlay)>,
    /// The heading and what stands under it to be read.
    texts: Vec<gtk::Widget>,
    /// The widgets that something else than the page's texts describes.
    told: Vec<(gtk::Widget, Vec<gtk::Label>)>,
    /// Shows in place another screen of the same `page::identity`, on a page that can.
    pub(super) update: Option<Update>,
}

/// A page with only what most pages have.
pub(super) fn plain(words: &Words, act: &Act) -> Page {
    Page::new(words)
        .texts(words)
        .main(words, act)
        .note(words)
        .waiting(words)
}

impl Page {
    /// Adds only the picture and heading; the caller places the rest.
    pub(super) fn new(words: &Words) -> Page {
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .valign(gtk::Align::Center)
            .margin_start(24)
            .margin_end(24)
            .margin_top(12)
            .margin_bottom(24)
            .build();
        let clamp = adw::Clamp::builder().maximum_size(460).child(&body).build();
        // A command would otherwise shrink to a line or two before the page scrolls.
        let whole = gtk::Viewport::builder()
            .vscroll_policy(gtk::ScrollablePolicy::Natural)
            .child(&clamp)
            .build();
        let widget = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&whole)
            .build();
        let mut page = Page {
            widget: widget.upcast(),
            first: Vec::new(),
            body,
            heading: None,
            texts: Vec::new(),
            told: Vec::new(),
            update: None,
        };
        if let Some(picture) = words.picture {
            page = page.add(&drawn(picture));
        }
        if let Some(heading) = &words.heading {
            let label = self::heading(heading);
            let read = read_out(&label);
            read.set_focusable(false);
            read.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
            page = page.add(&read);
            page.texts.push(label.clone().upcast());
            page.heading = Some((label, read));
        }
        page
    }

    /// Fills the page from the top instead of its middle.
    pub(super) fn at_top(self) -> Page {
        self.body.set_valign(gtk::Align::Start);
        self
    }

    /// Stays at the top while the page scrolls.
    pub(super) fn banner(mut self, banner: &adw::Banner) -> Page {
        let under = gtk::Box::new(gtk::Orientation::Vertical, 0);
        self.widget.set_vexpand(true);
        under.append(banner);
        under.append(&self.widget);
        self.widget = under.upcast();
        self
    }

    pub(super) fn add(self, widget: &impl IsA<gtk::Widget>) -> Page {
        self.body.append(widget);
        self
    }

    pub(super) fn texts(self, words: &Words) -> Page {
        words
            .texts
            .iter()
            .fold(self, |page, text| page.said(dim(text)))
    }

    /// The main button, or the command that stands in its place.
    pub(super) fn main(self, words: &Words, act: &Act) -> Page {
        if let Some(text) = &words.command {
            let (shown, copy) = command(text);
            return self.add(&shown).first(&copy);
        }
        if words.main.is_none() {
            return self;
        }
        let main = Live::main(words, act);
        self.add(&main.button).first(&main.button)
    }

    pub(super) fn link(self, words: &Words, act: &Act) -> Page {
        match &words.link {
            Some(press) => self.add(&link(press, act)),
            None => self,
        }
    }

    pub(super) fn note(self, words: &Words) -> Page {
        match words.note {
            Some(text) => self.add(&note(text)),
            None => self,
        }
    }

    pub(super) fn waiting(self, words: &Words) -> Page {
        let waiting = words.waiting.as_ref();
        match waiting.and_then(|waiting| waiting.text.as_deref()) {
            Some(text) => self.add(&waiting_for(text).0),
            None => self,
        }
    }

    /// Text a screen reader says when the page opens.
    pub(super) fn said(self, label: gtk::Label) -> Page {
        self.says([label.clone().upcast()]).add(&label)
    }

    /// Texts inside the page's other parts, which are said as well.
    pub(super) fn says(mut self, texts: impl IntoIterator<Item = gtk::Widget>) -> Page {
        self.texts.extend(texts);
        self
    }

    /// What is said of `widget` in place of the page's texts.
    pub(super) fn told(mut self, widget: &impl IsA<gtk::Widget>, texts: &[&gtk::Label]) -> Page {
        let texts = texts.iter().map(|text| (*text).clone()).collect();
        self.told.push((widget.clone().upcast(), texts));
        self
    }

    /// Steps to follow, which are said too.
    pub(super) fn steps(self, words: &Words) -> Page {
        let (list, steps) = numbered(&words.steps);
        self.says(steps.into_iter().map(Cast::upcast)).add(&list)
    }

    /// A screen reader reads only what has the focus, so that is described by the page's text.
    pub(super) fn describe(&mut self) {
        if self.first.is_empty()
            && let Some((_, read)) = self.heading.clone()
        {
            read.set_focusable(true);
            self.first.push(read.upcast());
        }
        let describe = |widget: &gtk::Widget, texts: &[&gtk::Accessible]| {
            if !texts.is_empty() {
                widget.update_relation(&[gtk::accessible::Relation::DescribedBy(texts)]);
            }
        };
        for (widget, texts) in &self.told {
            let texts: Vec<&gtk::Accessible> = texts.iter().map(|t| t.upcast_ref()).collect();
            describe(widget, &texts);
        }
        for first in &self.first {
            if self.texts.is_empty() || self.told.iter().any(|(widget, _)| widget == first) {
                continue;
            }
            let own = subtitle(first);
            let texts: Vec<&gtk::Accessible> = self
                .texts
                .iter()
                .filter(|text| text.parent().as_ref() != Some(first))
                .chain(&own)
                .map(|text| text.upcast_ref())
                .collect();
            describe(first, &texts);
        }
    }

    pub(super) fn first(mut self, widget: &impl IsA<gtk::Widget>) -> Page {
        self.first.push(widget.clone().upcast());
        self
    }

    /// For a page whose heading changes in place.
    pub(super) fn heading(&self) -> gtk::Label {
        self.heading
            .as_ref()
            .map(|(label, _)| label.clone())
            .unwrap_or_default()
    }

    /// The heading takes the focus where nothing before it can.
    pub(super) fn first_heading(self) -> Page {
        let Some((_, read)) = self.heading.clone() else {
            return self;
        };
        read.set_focusable(true);
        self.first(&read)
    }

    pub(super) fn updated(mut self, update: impl Fn(&Words, &Screen) + 'static) -> Page {
        self.update = Some(Box::new(update));
        self
    }
}

pub(super) fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

/// Holds the focus for `content` that has nothing to press, since a label never takes it.
pub(super) fn read_out(content: &impl IsA<gtk::Widget>) -> gtk::Overlay {
    gtk::Overlay::builder()
        .child(content)
        .focusable(true)
        .accessible_role(gtk::AccessibleRole::Group)
        .build()
}

fn heading(text: &str) -> gtk::Label {
    let label = centered(text);
    label.add_css_class("title-1");
    label.set_accessible_role(gtk::AccessibleRole::Heading);
    label
}

pub(super) fn centered(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build()
}

pub(super) fn dim(text: &str) -> gtk::Label {
    let label = centered(text);
    label.set_max_width_chars(42);
    label.set_margin_bottom(6);
    label.add_css_class("dim-label");
    label
}

/// Smaller than the rest of the page's text.
pub(super) fn note(text: &str) -> gtk::Label {
    let label = dim(text);
    label.add_css_class("caption");
    label
}

fn press(button: &gtk::Button, does: &Does, act: &Act) {
    let window = || button.root().and_downcast::<gtk::Window>();
    match does {
        Does::Act(action) => act(action.clone()),
        Does::Close => {
            if let Some(window) = window() {
                window.close();
            }
        }
        Does::Open(page) => {
            gtk::UriLauncher::new(page).launch(window().as_ref(), gio::Cancellable::NONE, |_| {});
        }
    }
}

fn on_press(button: &gtk::Button, does: &Does, act: &Act) {
    let (does, act) = (does.clone(), act.clone());
    button.connect_clicked(move |button| press(button, &does, &act));
}

fn pill(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build()
}

fn link_button(text: &str) -> (gtk::Button, gtk::Label) {
    let underlined = pango::AttrList::new();
    underlined.insert(pango::AttrInt::new_underline(pango::Underline::Single));
    underlined.insert(pango::AttrInt::new_weight(pango::Weight::Normal));
    let label = centered(text);
    label.set_attributes(Some(&underlined));
    label.add_css_class("dim-label");
    let button = gtk::Button::builder()
        .child(&label)
        .halign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    (button, label)
}

pub(super) fn link(press: &Press, act: &Act) -> gtk::Button {
    let button = if let Does::Open(page) = press.does {
        gtk::LinkButton::with_label(page, &press.label).upcast()
    } else {
        let (button, _) = link_button(&press.label);
        on_press(&button, &press.does, act);
        button
    };
    button.set_sensitive(press.enabled);
    button
}

/// A button that comes, goes or changes with the words shown, hidden until `show` gets a press.
pub(super) struct Live {
    pub(super) button: gtk::Button,
    /// None on a button with an icon.
    label: Option<gtk::Label>,
    does: Rc<RefCell<Option<Does>>>,
}

impl Live {
    pub(super) fn link(act: &Act) -> Live {
        Live::new(link_button("").0, act)
    }

    pub(super) fn pill(act: &Act) -> Live {
        Live::new(pill(""), act)
    }

    pub(super) fn main(words: &Words, act: &Act) -> Live {
        let main = Live::pill(act);
        main.show(words.main.as_ref());
        main
    }

    pub(super) fn suffix(act: &Act) -> Live {
        let button = gtk::Button::builder()
            .label("")
            .valign(gtk::Align::Center)
            .build();
        Live::new(button, act)
    }

    pub(super) fn icon(name: &str, act: &Act) -> Live {
        Live::new(gtk::Button::from_icon_name(name), act)
    }

    fn new(button: gtk::Button, act: &Act) -> Live {
        let label = button.child().and_downcast();
        button.set_visible(false);
        let does = Rc::new(RefCell::new(None));
        let (shown, act) = (does.clone(), act.clone());
        button.connect_clicked(move |button| {
            let does = shown.borrow().clone();
            if let Some(does) = does {
                press(button, &does, &act);
            }
        });
        Live {
            button,
            label,
            does,
        }
    }

    pub(super) fn show(&self, press: Option<&Press>) {
        self.button.set_visible(press.is_some());
        if let Some(press) = press {
            match &self.label {
                Some(label) => label.set_label(&press.label),
                None => self.button.set_tooltip_text(Some(&press.label)),
            }
            self.button.set_sensitive(press.enabled);
            set_class(&self.button, "suggested-action", press.highlighted);
            self.does.replace(Some(press.does.clone()));
        }
    }
}

fn drawn(picture: Picture) -> gtk::Widget {
    match picture {
        Picture::Dongle(board) => photo(board, 100, 132).upcast(),
        Picture::Warning => gtk::Image::builder()
            .icon_name("dialog-warning-symbolic")
            .pixel_size(72)
            .css_classes(["warning"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build()
            .upcast(),
        Picture::Paired => gtk::Image::builder()
            .icon_name("object-select-symbolic")
            .pixel_size(40)
            .halign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["paired"])
            .build()
            .upcast(),
    }
}

pub(super) fn photo(board: &ZephyrBoard, width: i32, height: i32) -> gtk::Overlay {
    // A picture grows to its paintable's size, while an overlay keeps its child's.
    let space = gtk::Box::builder()
        .width_request(width)
        .height_request(height)
        .build();
    let photo = gtk::Overlay::builder()
        .child(&space)
        .halign(gtk::Align::Center)
        .margin_top(12)
        .build();
    let texture = photos::of(board)
        .and_then(|png| gdk::Texture::from_bytes(&glib::Bytes::from_static(png)).ok());
    let picture = gtk::Picture::builder()
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    picture.set_paintable(texture.as_ref());
    photo.add_overlay(&picture);
    photo
}

pub(super) fn numbered(steps: &[Step]) -> (gtk::Box, Vec<gtk::Label>) {
    let mut texts = Vec::new();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for (number, step) in (1..).zip(steps) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let number = gtk::Label::builder()
            .label(format!("{number}."))
            .valign(gtk::Align::Start)
            .css_classes(["heading", "numeric"])
            .build();
        let text = gtk::Label::builder()
            .label(step.text)
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .build();
        if step.aloud() != step.text {
            text.update_property(&[gtk::accessible::Property::Label(step.aloud())]);
        }
        row.append(&number);
        row.append(&text);
        list.append(&row);
        if let Some(keys) = step.keys {
            list.append(&held_keys(keys));
        }
        texts.push(text);
    }
    (list, texts)
}

pub(super) fn key(name: &str) -> gtk::Box {
    let label = gtk::Label::builder()
        .label(name)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .hexpand(true)
        .css_classes(["heading"])
        .build();
    let cap = gtk::Box::builder()
        .css_classes(["card"])
        .valign(gtk::Align::Center)
        .build();
    cap.append(&label);
    cap
}

fn held_keys(keys: [&str; 2]) -> gtk::Box {
    let row = gtk::Box::builder()
        .spacing(10)
        .halign(gtk::Align::Center)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    for (at, name) in keys.into_iter().enumerate() {
        if at > 0 {
            row.append(&gtk::Label::new(Some("+")));
        }
        let key = key(name);
        key.set_width_request(58);
        row.append(&key);
    }
    row
}

/// The row that says the app waits, and its text.
pub(super) fn waiting_for(text: &str) -> (gtk::Box, gtk::Label) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::Center);
    row.set_margin_top(12);
    let label = centered(text);
    label.add_css_class("dim-label");
    row.append(&gtk::Spinner::builder().spinning(true).build());
    row.append(&label);
    (row, label)
}

/// Text to be taken elsewhere, with the button that copies it.
fn copy_box(text: &str, copy: &str) -> CopyBox {
    let label = gtk::Label::builder()
        .label(text)
        .selectable(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .xalign(0.0)
        .margin_start(12)
        .margin_end(12)
        .margin_top(12)
        .margin_bottom(12)
        .css_classes(["monospace"])
        .build();
    let shown = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(150)
        .child(&label)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["card", "undershoot-top", "undershoot-bottom"])
        .build();
    let button = pill(copy);
    let (text, copy) = (label.clone(), copy.to_string());
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&text.label());
        button.set_label(page::COPIED);
        let (button, copy) = (button.downgrade(), copy.clone());
        glib::timeout_add_local_once(page::COPIED_FOR, move || {
            if let Some(button) = button.upgrade() {
                button.set_label(&copy);
            }
        });
    });
    let both = gtk::Box::new(gtk::Orientation::Vertical, 12);
    both.append(&shown);
    both.append(&button);
    CopyBox {
        widget: both,
        text: label,
        copy: button,
    }
}

struct CopyBox {
    widget: gtk::Box,
    text: gtk::Label,
    copy: gtk::Button,
}

/// A command to paste into a terminal.
pub(super) fn command(command: &str) -> (gtk::Box, gtk::Button) {
    let shown = copy_box(command, page::COPY);
    (shown.widget, shown.copy)
}

/// An error's own text behind a link.
pub(super) struct Details {
    pub(super) widget: gtk::Box,
    pub(super) button: gtk::Button,
    text: gtk::Label,
}

impl Details {
    /// Hidden while there are none.
    pub(super) fn new(text: Option<&str>) -> Details {
        let shown = copy_box("", page::COPY_DETAILS);
        let (widget, button) = folded(page::SHOW_DETAILS, page::HIDE_DETAILS, &shown.widget);
        let details = Details {
            widget,
            button,
            text: shown.text,
        };
        details.show(text);
        details
    }

    /// Keeps them open or closed as they are.
    pub(super) fn show(&self, text: Option<&str>) {
        self.widget.set_visible(text.is_some());
        // Setting the same text again would drop what the user selected in it.
        if let Some(text) = text
            && self.text.label() != text
        {
            self.text.set_label(text);
        }
    }
}

/// `content` under a link that shows and hides it.
pub(super) fn folded(
    show: &'static str,
    hide: &'static str,
    content: &impl IsA<gtk::Widget>,
) -> (gtk::Box, gtk::Button) {
    let revealer = gtk::Revealer::builder().child(content).build();
    let (button, label) = link_button(show);
    button.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
    let revealed = revealer.clone();
    button.connect_clicked(move |button| {
        let open = !revealed.reveals_child();
        revealed.set_reveal_child(open);
        label.set_label(if open { hide } else { show });
        button.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    });
    let both = gtk::Box::new(gtk::Orientation::Vertical, 6);
    both.append(&button);
    both.append(&revealer);
    (both, button)
}

pub(super) struct Retry {
    pub(super) widget: gtk::Box,
    pub(super) back: Live,
    pub(super) try_again: Live,
    placed: Placed,
}

impl Retry {
    pub(super) fn new(words: &Words, act: &Act, placed: &Placed) -> Retry {
        let try_again = Live::main(words, act);
        let back = Live::pill(act);
        back.show((words.back == page::Back::BesideMain).then_some(&page::GO_BACK));
        let widget = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .spacing(12)
            .build();
        widget.append(&back.button);
        widget.append(&try_again.button);
        Retry {
            widget,
            back,
            try_again,
            placed: placed.clone(),
        }
    }

    /// An insensitive button would lose the focus.
    pub(super) fn show(&self, words: &Words) {
        let enabled = words.main.as_ref().is_some_and(|main| main.enabled);
        if !enabled && self.try_again.button.is_focus() {
            self.back.button.grab_focus();
            self.placed.set(true);
        }
        self.try_again.show(words.main.as_ref());
        if enabled && self.back.button.is_focus() && self.placed.get() {
            self.try_again.button.grab_focus();
            self.placed.set(true);
        }
    }
}

pub(super) fn boxed_list() -> gtk::ListBox {
    gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build()
}

/// A row that shows names from devices, which are never markup.
pub(super) fn plain_row() -> adw::ActionRow {
    adw::ActionRow::builder().use_markup(false).build()
}

/// The label under a row's title, which libadwaita does not hand out. By itself it describes the
/// row, until the row is described by something else.
pub(super) fn subtitle(widget: &gtk::Widget) -> Option<gtk::Widget> {
    fn find(widget: &gtk::Widget) -> Option<gtk::Widget> {
        if widget.is::<gtk::Label>() && widget.has_css_class("subtitle") {
            return Some(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(at) = child {
            if let Some(found) = find(&at) {
                return Some(found);
            }
            child = at.next_sibling();
        }
        None
    }
    widget.downcast_ref::<adw::ActionRow>()?;
    find(widget)
}

pub(super) fn leads_on() -> gtk::Image {
    gtk::Image::builder()
        .icon_name("go-next-symbolic")
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// A list whose rows stay with what they show, with their focus and their open menus, also when
/// they change places.
pub(super) struct Rows<K, R> {
    pub(super) list: gtk::ListBox,
    rows: RefCell<Vec<(K, R)>>,
    /// The rows as they are to be placed.
    order: Rc<RefCell<Vec<gtk::Widget>>>,
}

impl<K: PartialEq, R: AsRef<gtk::Widget>> Rows<K, R> {
    pub(super) fn new() -> Rows<K, R> {
        let list = boxed_list();
        let order: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
        let places = order.clone();
        // Taking a row out to put it elsewhere would drop its focus and its menu.
        list.set_sort_func(move |a, b| {
            let places = places.borrow();
            let place = |row: &gtk::ListBoxRow| places.iter().position(|w| w == row);
            place(a).cmp(&place(b)).into()
        });
        Rows {
            list,
            rows: RefCell::default(),
            order,
        }
    }

    pub(super) fn show<T>(
        &self,
        items: &[T],
        key: impl Fn(&T) -> K,
        make: impl Fn(&K) -> R,
        update: impl Fn(&R, &T),
    ) {
        let mut before = self.rows.take();
        let mut now = Vec::with_capacity(items.len());
        for item in items {
            let key = key(item);
            let row = match before.iter().position(|(k, _)| *k == key) {
                Some(at) => before.remove(at).1,
                None => make(&key),
            };
            update(&row, item);
            now.push((key, row));
        }
        for (_, gone) in before {
            self.list.remove(gone.as_ref());
        }
        let order = now.iter().map(|(_, row)| row.as_ref().clone()).collect();
        self.order.replace(order);
        for (_, row) in &now {
            if row.as_ref().parent().is_none() {
                self.list.append(row.as_ref());
            }
        }
        self.list.invalidate_sort();
        self.rows.replace(now);
    }

    pub(super) fn first(&self) -> Option<gtk::Widget> {
        self.order.borrow().first().cloned()
    }
}
