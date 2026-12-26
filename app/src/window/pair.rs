use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use diagclient::protocol::{ADDR_LEN, DeviceKind, HeardDevice, Protocol};
use gtk::pango;
use spare_dongle_desktop::model::{Action, PairScreen, PairStage, Screen};
use spare_dongle_desktop::page::{self, Press};
use spare_dongle_desktop::text;

use super::parts::{
    Act, Details, Live, Page, Placed, Rows, Words, boxed_list, centered, dim, numbered, plain_row,
    read_out, set_class, subtitle, text_of, waiting_for, words_of,
};

/// The stages that `listening` shows, as a pattern.
macro_rules! listened {
    () => {
        PairStage::Opening | PairStage::Looking { .. } | PairStage::Stopped { .. }
    };
}

pub(super) fn pair(
    words: &Words,
    act: &Act,
    placed: &Placed,
    details: Option<&str>,
    screen: &PairScreen,
) -> Page {
    match &screen.stage {
        PairStage::Replaces { .. } => Page::new(words).texts(words).main(words, act),
        PairStage::Connecting { .. } => connecting(words, act, screen.protocol),
        PairStage::Type { name, digits } => code(words, act, name.as_deref(), digits),
        PairStage::Click { right, done } => clicks(words, act, right, *done),
        listened!() => listening(words, act, placed, details, screen),
    }
}

/// Waits for a device, and stays when that ends without one.
fn listening(
    words: &Words,
    act: &Act,
    placed: &Placed,
    details: Option<&str>,
    screen: &PairScreen,
) -> Page {
    let protocol = screen.protocol;
    // A full dongle hides the steps, which stay in the page for when it listens again.
    let told = page::pairing_steps(protocol);
    let (how, steps) = numbered(told.iter().copied());
    for (label, step) in steps.iter().zip(&told) {
        let aloud = page::step_aloud(step);
        if aloud != *step {
            label.update_property(&[gtk::accessible::Property::Label(aloud)]);
        }
    }
    if let Some(keys) = page::held_keys(protocol) {
        how.append(&held_keys(keys));
    }
    let heard = Heard::new(act);
    let progress = Progress::new();
    let stopped = StoppedText::new(act);
    let help = Live::link(act);
    let page = Page::new(words)
        .says(steps.into_iter().map(Cast::upcast))
        .add(&how)
        .add(&heard.rows.list)
        .add(&progress.widget)
        .add(&stopped.widget)
        .add(&help.button)
        .told(&stopped.go_on.button, &[&stopped.what, &stopped.todo])
        .first(&stopped.go_on.button)
        .first_heading();
    let placed = placed.clone();
    let show = move |words: &Words, details: Option<&str>, screen: &PairScreen| {
        heard.show(&screen.stage);
        progress.show(words, screen);
        how.set_visible(!words.steps.is_empty());
        help.show(words.links.first());
        let appears = words.stopped.is_some() && !stopped.widget.is_visible();
        stopped.show(words, details);
        if appears && placed.get() {
            stopped.go_on.button.grab_focus();
            placed.set(true);
        }
    };
    show(words, details, screen);
    page.updated(move |screen| match screen {
        Screen::Pair(
            pairing @ PairScreen {
                protocol: p,
                stage: listened!(),
            },
        ) if *p == protocol => {
            show(&words_of(screen), page::details(screen), pairing);
            true
        }
        _ => false,
    })
}

fn key(name: &str) -> gtk::Box {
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

struct Heard {
    rows: Rows<[u8; ADDR_LEN], HeardRow>,
    act: Act,
}

struct HeardRow {
    row: adw::ActionRow,
    pair: gtk::Button,
}

impl AsRef<gtk::Widget> for HeardRow {
    fn as_ref(&self) -> &gtk::Widget {
        self.row.upcast_ref()
    }
}

impl Heard {
    fn new(act: &Act) -> Heard {
        let rows = Rows::new();
        rows.list.set_margin_top(6);
        Heard {
            rows,
            act: act.clone(),
        }
    }

    fn show(&self, stage: &PairStage) {
        let (heard, sole) = match stage {
            PairStage::Looking { heard, sole, .. } => (heard.as_slice(), *sole),
            _ => (&[][..], None),
        };
        self.rows.show(
            heard,
            |device| device.addr,
            |addr| self.row(*addr),
            |row, device| row.show(device, sole),
        );
        self.rows.list.set_visible(!heard.is_empty());
    }

    fn row(&self, addr: [u8; ADDR_LEN]) -> HeardRow {
        let pair = gtk::Button::builder()
            .label(page::PAIR)
            .valign(gtk::Align::Center)
            .css_classes(["suggested-action"])
            .build();
        let act = self.act.clone();
        pair.connect_clicked(move |_| act(Action::PickHeard(addr)));
        let row = plain_row();
        row.add_suffix(&pair);
        row.set_activatable_widget(Some(&pair));
        row.set_focusable(false);
        HeardRow { row, pair }
    }
}

impl HeardRow {
    fn show(&self, device: &HeardDevice, sole: Option<Duration>) {
        let name = text::device_name(device.name.as_deref(), device.kind);
        self.row.set_title(&name);
        self.row.set_subtitle(&page::heard_subtitle(device, sole));
        self.pair
            .update_property(&[gtk::accessible::Property::Label(&page::heard_aloud(device))]);
        self.pair
            .reset_relation(gtk::AccessibleRelation::LabelledBy);
        self.pair
            .reset_relation(gtk::AccessibleRelation::DescribedBy);
    }
}

/// A screen reader is not told the time left, since it would never stop saying it.
struct Progress {
    widget: gtk::Box,
    waiting: gtk::Label,
    spinner: gtk::Box,
    bar: gtk::ProgressBar,
    left: gtk::Label,
}

impl Progress {
    fn new() -> Progress {
        let (spinner, waiting) = waiting_for("");
        let bar = gtk::ProgressBar::builder()
            .halign(gtk::Align::Center)
            .width_request(240)
            .margin_top(12)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let left = dim("");
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        widget.append(&spinner);
        widget.append(&bar);
        widget.append(&left);
        Progress {
            widget,
            waiting,
            spinner,
            bar,
            left,
        }
    }

    fn show(&self, words: &Words, screen: &PairScreen) {
        self.widget.set_visible(words.waiting.is_some());
        let Some(told) = &words.waiting else { return };
        let listened = page::listening_bar(screen);
        self.bar.set_visible(listened.is_some());
        self.left.set_visible(listened.is_some());
        self.spinner.set_visible(listened.is_none());
        self.waiting.set_label(told);
        self.left.set_label(told);
        if let Some(left) = listened {
            self.bar.set_fraction(left);
        }
    }
}

struct StoppedText {
    widget: gtk::Box,
    what: gtk::Label,
    todo: gtk::Label,
    go_on: Live,
    details: Details,
}

impl StoppedText {
    fn new(act: &Act) -> StoppedText {
        let what = centered("");
        what.add_css_class("title-3");
        what.set_margin_top(12);
        let todo = dim("");
        let go_on = Live::pill(act);
        let details = Details::new(None);
        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .visible(false)
            .build();
        widget.append(&what);
        widget.append(&todo);
        widget.append(&go_on.button);
        widget.append(&details.widget);
        StoppedText {
            widget,
            what,
            todo,
            go_on,
            details,
        }
    }

    fn show(&self, words: &Words, details: Option<&str>) {
        self.widget.set_visible(words.stopped.is_some());
        let Some([what, todo]) = &words.stopped else {
            return;
        };
        self.what.set_label(what);
        self.todo.set_label(todo);
        self.go_on.show(words.main.as_ref());
        let suggested = !words.main.as_ref().is_some_and(Press::leads_back);
        set_class(&self.go_on.button, "suggested-action", suggested);
        self.details.show(details);
    }
}

fn connecting(words: &Words, act: &Act, protocol: Protocol) -> Page {
    let again = Live::link(act);
    let (waiting, says) = waiting_for("");
    let page = Page::new(words)
        .texts(words)
        .add(&waiting)
        .add(&again.button);
    let title = page.heading();
    let show = move |words: &Words| {
        title.set_label(words.heading.as_deref().unwrap_or_default());
        says.set_label(words.waiting.as_deref().unwrap_or_default());
        again.show(words.links.first());
    };
    show(words);
    page.updated(move |screen| match screen {
        Screen::Pair(PairScreen {
            protocol: p,
            stage: PairStage::Connecting { .. },
        }) if *p == protocol => {
            show(&words_of(screen));
            true
        }
        _ => false,
    })
}

fn code(words: &Words, act: &Act, name: Option<&str>, digits: &str) -> Page {
    let shown = gtk::Label::new(Some(digits));
    let large = pango::AttrList::new();
    large.insert(pango::AttrFloat::new_scale(3.0));
    large.insert(pango::AttrInt::new_weight(pango::Weight::Heavy));
    large.insert(pango::AttrInt::new_letter_spacing(4 * pango::SCALE));
    large.insert(pango::AttrFontFeatures::new("tnum=1"));
    shown.set_attributes(Some(&large));
    let shown = read_out(&shown);
    shown.update_property(&[gtk::accessible::Property::Label(&text::code_aloud(
        digits, name,
    ))]);
    let then = gtk::Box::builder()
        .spacing(8)
        .halign(gtk::Align::Center)
        .build();
    then.append(
        &gtk::Label::builder()
            .label(page::THEN_PRESS)
            .css_classes(["dim-label"])
            .build(),
    );
    then.append(&key(page::ENTER));
    Page::new(words)
        .texts(words)
        .add(&shown)
        .add(&then)
        .links(words, act)
        .first(&shown)
}

fn clicks(words: &Words, act: &Act, right: &[bool], done: u8) -> Page {
    let shown = gtk::Box::builder()
        .spacing(6)
        .homogeneous(true)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    let marks: Vec<_> = right.iter().map(|right| Mark::new(*right)).collect();
    for mark in &marks {
        shown.append(&mark.area);
    }
    let fitted = adw::Clamp::builder()
        .maximum_size(364)
        .child(&shown)
        .build();
    let shown = read_out(&fitted);
    let next = centered("");
    next.add_css_class("title-3");
    let count = dim("");
    let page = Page::new(words)
        .texts(words)
        .add(&shown)
        .add(&next)
        .add(&count)
        .links(words, act)
        .first(&shown);
    let right = right.to_vec();
    let pattern = right.clone();
    let show = move |done: u8, aloud: String| {
        for (at, mark) in marks.iter().enumerate() {
            mark.show(at, usize::from(done));
        }
        next.set_label(text::next_click(&right, done));
        count.set_label(&text::clicks_done(&right, done));
        shown.update_property(&[gtk::accessible::Property::Label(&aloud)]);
    };
    show(done, text::clicks_aloud(&pattern, done));
    page.updated(move |screen| match screen {
        Screen::Pair(PairScreen {
            stage: PairStage::Click { right, done },
            ..
        }) if *right == pattern => {
            show(*done, text::click_aloud(right, *done));
            true
        }
        _ => false,
    })
}

/// One click, as a mouse with the button to press filled in.
struct Mark {
    area: gtk::DrawingArea,
    next: Rc<Cell<bool>>,
}

impl Mark {
    fn new(right: bool) -> Mark {
        let area = gtk::DrawingArea::builder()
            .content_width(22)
            .content_height(44)
            .build();
        let next = Rc::new(Cell::new(false));
        let is_next = next.clone();
        area.set_draw_func(move |area, context, width, height| {
            use std::f64::consts::{FRAC_PI_2, PI, TAU};
            let color = area.color();
            let paint = |alpha| context.set_source_color(&color.with_alpha(alpha));
            let (width, height) = (f64::from(width), f64::from(height));
            let (inset, radius) = (1.0, width / 2.0 - 1.0);
            let outline = || {
                context.new_path();
                context.arc(width / 2.0, inset + radius, radius, PI, TAU);
                context.arc(width / 2.0, height - inset - radius, radius, 0.0, PI);
                context.close_path();
            };
            let (outlined, filled) = if is_next.get() {
                (1.0, 1.0)
            } else {
                (0.25, 0.6)
            };
            let middle = width / 2.0;
            context.new_path();
            context.move_to(middle, inset + radius);
            if right {
                context.arc(middle, inset + radius, radius, -FRAC_PI_2, 0.0);
                context.line_to(width - inset, height * 0.48);
            } else {
                context.arc_negative(middle, inset + radius, radius, -FRAC_PI_2, PI);
                context.line_to(inset, height * 0.48);
            }
            context.line_to(middle, height * 0.48);
            context.close_path();
            paint(filled);
            let _ = context.fill();
            outline();
            paint(outlined);
            context.set_line_width(2.0);
            let _ = context.stroke();
        });
        Mark { area, next }
    }

    fn show(&self, at: usize, done: usize) {
        self.next.set(at == done);
        set_class(&self.area, "accent", at == done);
        self.area.set_opacity(if at < done { 0.35 } else { 1.0 });
        self.area.queue_draw();
    }
}

pub(super) fn pair_help(words: &Words, act: &Act) -> Page {
    let list = boxed_list();
    list.set_margin_top(6);
    list.set_margin_bottom(6);
    let mut said = Vec::new();
    for (title, explained) in &words.facts {
        let row = plain_row();
        row.set_title(title);
        row.set_subtitle(explained);
        list.append(&row);
        said.push(row.clone().upcast());
        said.extend(subtitle(row.upcast_ref()));
    }
    Page::new(words)
        .says(said)
        .add(&list)
        .main(words, act)
        .links(words, act)
}

pub(super) fn try_it(words: &Words, act: &Act, kind: DeviceKind, another: bool) -> Page {
    let todo = dim(text_of(words));
    let mut page = Page::new(words).said(todo.clone());
    if kind == DeviceKind::Keyboard {
        let entry = gtk::Entry::builder().margin_bottom(12).build();
        entry.update_property(&[gtk::accessible::Property::Label(page::TYPE_HERE)]);
        page = page.add(&entry).first(&entry);
    }
    page.main(words, act)
        .links(words, act)
        .updated(move |screen| match screen {
            // The text typed so far stays when the device gives its name.
            Screen::TryIt {
                kind: k,
                another: a,
                ..
            } if (*k, *a) == (kind, another) => {
                todo.set_label(text_of(&words_of(screen)));
                true
            }
            _ => false,
        })
}
