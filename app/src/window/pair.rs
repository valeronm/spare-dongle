use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use diagclient::protocol::{ADDR_LEN, DeviceKind, HeardDevice, Protocol};
use gtk::pango;
use spare_dongle_desktop::model::{Action, PairScreen, PairStage, Screen, Stopped};
use spare_dongle_desktop::text;

use super::parts::{
    Act, Details, Page, Placed, Rows, TRY_AGAIN, boxed_list, button, centered, dim, link,
    main_button, numbered, plain_row, read_out, set_class, subtitle, waiting_for,
};

const PAIR: &str = "Pair";

/// The stages that `listening` shows, as a pattern.
macro_rules! listened {
    () => {
        PairStage::Opening | PairStage::Looking { .. } | PairStage::Stopped { .. }
    };
}

pub(super) fn pair(act: &Act, placed: &Placed, screen: &PairScreen) -> Page {
    let protocol = screen.protocol;
    match &screen.stage {
        PairStage::Replaces { keyboard } => replaces(act, keyboard),
        PairStage::Connecting { name, start_again } => {
            connecting(act, protocol, name.as_deref(), *start_again)
        }
        PairStage::Type { name, digits } => code(act, name.as_deref(), digits),
        PairStage::Click { right, done } => clicks(act, right, *done),
        stage @ listened!() => listening(act, placed, protocol, stage),
    }
}

fn replaces(act: &Act, keyboard: &str) -> Page {
    let go_on = main_button("Continue", act, Action::Continue);
    Page::new(PAIR, &format!("Replace {keyboard}?"))
        .text(&format!(
            "The dongle holds one NuPhy keyboard, so the one you pair now takes its place. Switch \
             {keyboard} off first, unless you are pairing it again."
        ))
        .add(&go_on)
        .first(&go_on)
}

/// Waits for a device, and stays when that ends without one.
fn listening(act: &Act, placed: &Placed, protocol: Protocol, stage: &PairStage) -> Page {
    let (heading, help) = match protocol {
        Protocol::Bluetooth => ("Pair your device", "My device isn’t listed"),
        Protocol::Unifying => ("Pair your Logitech device", "It doesn’t pair"),
        Protocol::Nuphy => ("Pair your NuPhy keyboard", "It doesn’t pair"),
    };
    let steps: &[&str] = match protocol {
        Protocol::Bluetooth => &[
            "If it can remember several computers, choose a free place on it.",
            "Put it in pairing mode. Its manual says how.",
        ],
        Protocol::Unifying => &[
            "If it has Easy-Switch buttons, hold one until its light blinks fast.",
            "Switch the device off, then on again.",
        ],
        Protocol::Nuphy => &[
            "Bring it close to the dongle.",
            "Switch it to 2.4G.",
            "Hold these keys for 3 seconds:",
        ],
    };
    let (how, steps) = numbered(steps.iter().copied());
    if protocol == Protocol::Nuphy {
        how.append(&held_keys(["Fn", "4"]));
        if let Some(hold) = steps.last() {
            hold.update_property(&[gtk::accessible::Property::Label(
                "Hold Fn and 4 for 3 seconds.",
            )]);
        }
    }
    let heard = Heard::new(act);
    let progress = Progress::new(protocol);
    let stopped = StoppedText::new(act);
    let help = link(help, act, Action::OpenHelp);
    let page = Page::new(PAIR, heading)
        .says(steps.into_iter().map(Cast::upcast))
        .add(&how)
        .add(&heard.rows.list)
        .add(&progress.widget)
        .add(&stopped.widget)
        .add(&help)
        .told(&stopped.try_again, &[&stopped.what, &stopped.todo])
        .told(&stopped.back, &[&stopped.what, &stopped.todo])
        .first(&stopped.try_again)
        .first(&stopped.back)
        .first_heading();
    let placed = placed.clone();
    let show = move |stage: &PairStage| {
        let why = match stage {
            PairStage::Stopped { why } => Some(why),
            _ => None,
        };
        heard.show(stage);
        progress.show(stage);
        let full = why == Some(&Stopped::ListFull);
        how.set_visible(!full);
        help.set_visible(!full);
        let appears = why.is_some() && !stopped.widget.is_visible();
        stopped.show(why);
        if appears && placed.get() {
            stopped.button().grab_focus();
            placed.set(true);
        }
    };
    show(stage);
    page.updated(move |screen| match screen {
        Screen::Pair(PairScreen {
            protocol: p,
            stage: stage @ listened!(),
        }) if *p == protocol => {
            show(stage);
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

/// Keys to be held together.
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
            .label(PAIR)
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
        let kind = match (&device.name, device.kind) {
            (None, _) => "Gives no name",
            (_, DeviceKind::Keyboard) => "Keyboard",
            (_, DeviceKind::Mouse) => "Mouse",
        };
        self.row.set_title(&name);
        self.row.set_subtitle(&match sole {
            Some(left) => format!("{kind}, pairs by itself in {}", text::seconds(left)),
            None => kind.into(),
        });
        // Without the countdown, which would be read out as it changes.
        self.pair
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "{PAIR} {name}, {kind}"
            ))]);
        self.pair
            .reset_relation(gtk::AccessibleRelation::LabelledBy);
        self.pair
            .reset_relation(gtk::AccessibleRelation::DescribedBy);
    }
}

/// How long the dongle still listens. A screen reader is not told, since it would never stop.
struct Progress {
    widget: gtk::Box,
    waiting: gtk::Label,
    spinner: gtk::Box,
    bar: gtk::ProgressBar,
    left: gtk::Label,
    protocol: Protocol,
}

impl Progress {
    fn new(protocol: Protocol) -> Progress {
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
            protocol,
        }
    }

    fn show(&self, stage: &PairStage) {
        self.widget
            .set_visible(!matches!(stage, PairStage::Stopped { .. }));
        let listens = self.protocol == Protocol::Bluetooth;
        let looking = match stage {
            PairStage::Looking { left, whole, .. } => Some((*left, *whole)),
            _ => None,
        };
        let bar = looking.is_some() && !listens;
        self.bar.set_visible(bar);
        self.left.set_visible(bar);
        self.spinner.set_visible(!bar);
        let Some((left, whole)) = looking else {
            self.waiting.set_label("Getting the dongle ready");
            return;
        };
        let what = match self.protocol {
            Protocol::Bluetooth => "Listening",
            Protocol::Unifying => "Looking for it",
            Protocol::Nuphy => "Looking for the keyboard",
        };
        let told = format!("{what}, {} left", text::seconds(left));
        self.waiting.set_label(&told);
        self.left.set_label(&told);
        let part = left.as_secs_f64() / whole.as_secs_f64().max(1.0);
        self.bar.set_fraction(part.min(1.0));
    }
}

/// Why it stopped, in place of the time left.
struct StoppedText {
    widget: gtk::Box,
    what: gtk::Label,
    todo: gtk::Label,
    try_again: gtk::Button,
    back: gtk::Button,
    details: Details,
}

impl StoppedText {
    fn new(act: &Act) -> StoppedText {
        let what = centered("");
        what.add_css_class("title-3");
        what.set_margin_top(12);
        let todo = dim("");
        let try_again = main_button(TRY_AGAIN, act, Action::TryAgain);
        let back = button("Back", act, Action::Back);
        let details = Details::new(None);
        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .visible(false)
            .build();
        widget.append(&what);
        widget.append(&todo);
        widget.append(&try_again);
        widget.append(&back);
        widget.append(&details.widget);
        StoppedText {
            widget,
            what,
            todo,
            try_again,
            back,
            details,
        }
    }

    /// The one that leads on, as last shown.
    fn button(&self) -> &gtk::Button {
        if self.back.get_visible() {
            &self.back
        } else {
            &self.try_again
        }
    }

    fn show(&self, why: Option<&Stopped>) {
        self.widget.set_visible(why.is_some());
        let Some(why) = why else { return };
        let (what, todo) = match why {
            Stopped::TimeRanOut => ("The time ran out", "Try again and follow the steps."),
            Stopped::Failed => (
                "That didn’t work",
                "Keep the device close to the dongle and try again.",
            ),
            Stopped::ListFull => (
                "The dongle is full",
                "Go back and forget a device first, then add this one.",
            ),
            Stopped::Other(_) => ("The dongle can’t pair now", text::TRY_THEN_REPLUG),
        };
        self.what.set_label(what);
        self.todo.set_label(todo);
        let full = *why == Stopped::ListFull;
        self.try_again.set_visible(!full);
        self.back.set_visible(full);
        self.details.show(match why {
            Stopped::Other(details) => Some(details),
            _ => None,
        });
    }
}

fn connecting(act: &Act, protocol: Protocol, name: Option<&str>, start_again: bool) -> Page {
    let heading = move |name: Option<&str>| match (name, protocol) {
        (Some(name), _) => format!("Connecting to {name}"),
        (None, Protocol::Nuphy) => "Connecting to the keyboard".into(),
        (None, _) => "Connecting to the device".into(),
    };
    let again = link("Start again", act, Action::StartAgain);
    let (waiting, says) = waiting_for("");
    let show = {
        let again = again.clone();
        move |start_again: bool| {
            again.set_visible(start_again);
            says.set_label(if start_again {
                "If it doesn’t answer, you can start again"
            } else {
                "This takes a few seconds"
            });
        }
    };
    show(start_again);
    let page = Page::new(PAIR, &heading(name))
        .text("Keep it close to the dongle.")
        .add(&waiting)
        .add(&again);
    let title = page.heading();
    page.updated(move |screen| match screen {
        Screen::Pair(PairScreen {
            protocol: p,
            stage: PairStage::Connecting { name, start_again },
        }) if *p == protocol => {
            title.set_label(&heading(name.as_deref()));
            show(*start_again);
            true
        }
        _ => false,
    })
}

const MISTAKE: &str = "I made a mistake, start again";

fn code(act: &Act, name: Option<&str>, digits: &str) -> Page {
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
            .label("Then press")
            .css_classes(["dim-label"])
            .build(),
    );
    then.append(&key("enter"));
    Page::new(
        PAIR,
        &format!("Type this on {}", name.unwrap_or("the keyboard")),
    )
    .text("Use the keyboard you are pairing.")
    .add(&shown)
    .add(&then)
    .add(&link(MISTAKE, act, Action::StartAgain))
    .first(&shown)
}

fn clicks(act: &Act, right: &[bool], done: u8) -> Page {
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
    let page = Page::new(PAIR, "Click this pattern on the mouse")
        .text("It proves that this is your mouse.")
        .add(&shown)
        .add(&next)
        .add(&count)
        .add(&link(MISTAKE, act, Action::StartAgain))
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

pub(super) fn pair_help(act: &Act, protocol: Protocol) -> Page {
    let (title, heading, again) = match protocol {
        Protocol::Bluetooth => ("Not Listed", "Why it may be missing", "Listen Again"),
        Protocol::Unifying | Protocol::Nuphy => ("Doesn’t Pair", "Check these", TRY_AGAIN),
    };
    let facts = match protocol {
        Protocol::Bluetooth => [
            (
                "It is still connected elsewhere",
                "Turn off Bluetooth on the computer or phone it was used with.",
            ),
            (
                "Its pairing mode has ended",
                "Start it again on the device.",
            ),
            (
                "It uses the older kind of Bluetooth",
                "The dongle needs Bluetooth Low Energy, listed as BLE or Bluetooth 4.0 and later.",
            ),
        ],
        Protocol::Unifying => [
            (
                "It has the Unifying logo",
                "Or its manual lists Unifying. Devices with the Bolt logo pair over Bluetooth.",
            ),
            ("It has power", "Charge it or change its battery."),
            (
                "Its own receiver is unplugged",
                "Otherwise it may connect to that one.",
            ),
        ],
        Protocol::Nuphy => [
            ("The switch is on 2.4G", "Not on Bluetooth or on the cable."),
            (
                "It is right next to the dongle",
                "It pairs only from close by.",
            ),
            (
                "You held Fn and 4 for 3 seconds",
                "Press both and keep holding.",
            ),
        ],
    };
    let list = boxed_list();
    list.set_margin_top(6);
    list.set_margin_bottom(6);
    let mut said = Vec::new();
    for (title, explained) in facts {
        let row = plain_row();
        row.set_title(title);
        row.set_subtitle(explained);
        list.append(&row);
        said.push(row.clone().upcast());
        said.extend(subtitle(row.upcast_ref()));
    }
    let again = main_button(again, act, Action::TryAgain);
    let page = Page::new(title, heading)
        .says(said)
        .add(&list)
        .add(&again)
        .first(&again);
    if protocol == Protocol::Bluetooth {
        return page;
    }
    page.add(&link("Use Bluetooth instead", act, Action::UseBluetooth))
}

pub(super) fn try_it(act: &Act, name: Option<&str>, kind: DeviceKind, another: bool) -> Page {
    let done = main_button("Done", act, Action::Done);
    let check = gtk::Image::builder()
        .icon_name("object-select-symbolic")
        .pixel_size(40)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .css_classes(["paired"])
        .build();
    let heading = match kind {
        DeviceKind::Keyboard => "Keyboard paired",
        DeviceKind::Mouse => "Mouse paired",
    };
    let todo = dim(&try_text(name, kind));
    let mut page = Page::new(PAIR, heading).above(&check).said(todo.clone());
    if kind == DeviceKind::Keyboard {
        let entry = gtk::Entry::builder().margin_bottom(12).build();
        entry.update_property(&[gtk::accessible::Property::Label("Type here")]);
        page = page.add(&entry).first(&entry);
    }
    page = page.add(&done).first(&done);
    page = page.own_back();
    if another {
        page = page.add(&link("Add another device", act, Action::AddDevice));
    }
    page.updated(move |screen| match screen {
        // The text typed so far stays when the device gives its name.
        Screen::TryIt {
            name,
            kind: k,
            another: a,
        } if (*k, *a) == (kind, another) => {
            todo.set_label(&try_text(name.as_deref(), kind));
            true
        }
        _ => false,
    })
}

fn try_text(name: Option<&str>, kind: DeviceKind) -> String {
    let it = name.unwrap_or("it");
    match kind {
        DeviceKind::Keyboard => format!("Type something on {it} to check."),
        DeviceKind::Mouse => format!("Move {it} and click Done with it to check."),
    }
}
