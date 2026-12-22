//! What the pages are made of.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib, pango};

use crate::model::{Action, Screen};

pub(super) type Act = Rc<dyn Fn(Action)>;

/// Whether the focus is where the app put it, so moving it on takes nothing from the user.
pub(super) type Placed = Rc<Cell<bool>>;

pub(super) struct Page {
    /// The window's title while it shows.
    pub(super) title: &'static str,
    pub(super) widget: gtk::Widget,
    /// The first of these that can takes the focus.
    pub(super) first: Vec<gtk::Widget>,
    /// It has a button of its own that leads back, so the header bar shows none.
    pub(super) own_back: bool,
    /// The header bar shows the button that adds a device.
    pub(super) adds: bool,
    body: gtk::Box,
    /// The heading, and what holds the focus for it.
    heading: Option<(gtk::Label, gtk::Overlay)>,
    /// The heading and what stands under it to be read.
    texts: Vec<gtk::Widget>,
    /// The widgets that something else than the page's texts describes.
    told: Vec<(gtk::Widget, Vec<gtk::Label>)>,
    update: Box<dyn Fn(&Screen) -> bool>,
}

impl Page {
    pub(super) fn new(title: &'static str, heading: &str) -> Page {
        let label = self::heading(heading);
        let read = read_out(&label);
        read.set_focusable(false);
        read.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        let mut page = Page::bare(title).add(&read);
        page.texts.push(label.clone().upcast());
        page.heading = Some((label, read));
        page
    }

    pub(super) fn bare(title: &'static str) -> Page {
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
        Page {
            title,
            widget: widget.upcast(),
            first: Vec::new(),
            own_back: false,
            adds: false,
            body,
            heading: None,
            texts: Vec::new(),
            told: Vec::new(),
            update: Box::new(|_| false),
        }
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

    pub(super) fn adds(mut self) -> Page {
        self.adds = true;
        self
    }

    pub(super) fn add(self, widget: &impl IsA<gtk::Widget>) -> Page {
        self.body.append(widget);
        self
    }

    /// A picture or an icon, which stands above the heading.
    pub(super) fn above(self, widget: &impl IsA<gtk::Widget>) -> Page {
        self.body.prepend(widget);
        self
    }

    pub(super) fn text(self, text: &str) -> Page {
        self.said(dim(text))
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
    pub(super) fn steps<'a>(self, steps: impl IntoIterator<Item = &'a str>) -> Page {
        let (list, steps) = numbered(steps);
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

    pub(super) fn own_back(mut self) -> Page {
        self.own_back = true;
        self
    }

    /// `update` shows another screen in place, or returns false if that takes another page.
    pub(super) fn updated(mut self, update: impl Fn(&Screen) -> bool + 'static) -> Page {
        self.update = Box::new(update);
        self
    }

    pub(super) fn update(&self, screen: &Screen) -> bool {
        (self.update)(screen)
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

pub(super) fn button(label: &str, act: &Act, action: Action) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let act = act.clone();
    button.connect_clicked(move |_| act(action.clone()));
    button
}

pub(super) fn main_button(label: &str, act: &Act, action: Action) -> gtk::Button {
    let button = button(label, act, action);
    button.add_css_class("suggested-action");
    button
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

pub(super) fn link(text: &str, act: &Act, action: Action) -> gtk::Button {
    let (button, _) = link_button(text);
    let act = act.clone();
    button.connect_clicked(move |_| act(action.clone()));
    button
}

/// The photo cropped to a height, and to the width it is given.
pub(super) fn photo(jpeg: &'static [u8], what: &str, height: i32) -> gtk::Overlay {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .alternative_text(what)
        .build();
    let texture = gdk::Texture::from_bytes(&glib::Bytes::from_static(jpeg));
    picture.set_paintable(texture.ok().as_ref());
    // An overlay's size is its child's, so the photo's own does not count.
    let space = gtk::Box::builder().height_request(height).build();
    let photo = gtk::Overlay::builder().child(&space).build();
    photo.add_overlay(&picture);
    photo
}

pub(super) fn warning_icon() -> gtk::Image {
    gtk::Image::builder()
        .icon_name("dialog-warning-symbolic")
        .pixel_size(72)
        .css_classes(["warning"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

pub(super) fn numbered<'a>(
    steps: impl IntoIterator<Item = &'a str>,
) -> (gtk::Box, Vec<gtk::Label>) {
    let mut texts = Vec::new();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for (number, step) in (1..).zip(steps) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let number = gtk::Label::builder()
            .label(format!("{number}."))
            .valign(gtk::Align::Start)
            .css_classes(["heading", "numeric"])
            .build();
        let step = gtk::Label::builder()
            .label(step)
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .build();
        row.append(&number);
        row.append(&step);
        list.append(&row);
        texts.push(step);
    }
    (list, texts)
}

pub(super) fn waiting(text: &str) -> gtk::Box {
    waiting_for(text).0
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
fn copy_box(text: &str, copy: &'static str) -> CopyBox {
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
    let button = gtk::Button::builder()
        .label(copy)
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let text = label.clone();
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&text.label());
        button.set_label(COPIED);
        let button = button.downgrade();
        glib::timeout_add_local_once(Duration::from_secs(2), move || {
            if let Some(button) = button.upgrade() {
                button.set_label(copy);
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
    let shown = copy_box(command, "Copy");
    (shown.widget, shown.copy)
}

const COPIED: &str = "Copied";

/// An error's own text behind "Show details".
pub(super) struct Details {
    pub(super) widget: gtk::Box,
    pub(super) button: gtk::Button,
    text: gtk::Label,
}

impl Details {
    /// Hidden while there are none.
    pub(super) fn new(text: Option<&str>) -> Details {
        let shown = copy_box("", "Copy Details");
        let (widget, button) = folded("Show details", "Hide details", &shown.widget);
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

/// Back and Try Again under a failure, which can be tried again only while its board is listed.
pub(super) struct Retry {
    pub(super) widget: gtk::Box,
    pub(super) back: gtk::Button,
    pub(super) try_again: gtk::Button,
    placed: Placed,
}

impl Retry {
    pub(super) fn new(act: &Act, placed: &Placed, present: bool) -> Retry {
        let try_again = main_button(TRY_AGAIN, act, Action::TryAgain);
        try_again.set_sensitive(present);
        let back = button("Back", act, Action::Back);
        let widget = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .spacing(12)
            .build();
        widget.append(&back);
        widget.append(&try_again);
        Retry {
            widget,
            back,
            try_again,
            placed: placed.clone(),
        }
    }

    /// An insensitive button would lose the focus.
    pub(super) fn show(&self, present: bool) {
        if !present && self.try_again.is_focus() {
            self.back.grab_focus();
            self.placed.set(true);
        }
        self.try_again.set_sensitive(present);
        if present && self.back.is_focus() && self.placed.get() {
            self.try_again.grab_focus();
            self.placed.set(true);
        }
    }
}

pub(super) const TRY_AGAIN: &str = "Try Again";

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
