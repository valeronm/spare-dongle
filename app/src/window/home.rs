use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use diagclient::protocol::DeviceAddr;
use gtk::{cairo, gio};
use spare_dongle_desktop::model::{Action, HomeRow, HomeScreen, Screen, Trouble};
use spare_dongle_desktop::text;

use super::Question;
use super::parts::{
    Act, Page, Rows, TRY_AGAIN, boxed_list, leads_on, link, main_button, plain_row, set_class,
};

const HOME: &str = "SpareDongle";

/// Brings what a page shows up to date.
type Show = Box<dyn Fn(&HomeScreen)>;

pub(super) fn home(act: &Act, screen: &HomeScreen) -> Page {
    let banner = adw::Banner::builder()
        .title("The dongle’s radio didn’t start. Unplug it and plug it back in.")
        .build();
    let empty = screen.rows.is_empty();
    let (page, show): (Page, Show) = if empty {
        nothing_paired(act)
    } else {
        devices(act)
    };
    let page = page.banner(&banner);
    let show = move |screen: &HomeScreen| {
        banner.set_revealed(screen.radio_failed);
        show(screen);
    };
    show(screen);
    page.adds().updated(move |screen| match screen {
        Screen::Home(screen) if screen.rows.is_empty() == empty => {
            show(screen);
            true
        }
        _ => false,
    })
}

fn nothing_paired(act: &Act) -> (Page, Show) {
    let add = main_button("Add Device", act, Action::AddDevice);
    let connection = link("", act, Action::ChangeConnection);
    let update = UpdateRow::new(act);
    let list = boxed_list();
    list.append(&update.row);
    let page = Page::new(HOME, "No devices yet")
        .text("Pair a keyboard or a mouse to use it with this dongle.")
        .add(&add)
        .add(&connection)
        .add(&list)
        .first(&add);
    let label = connection.child().and_downcast::<gtk::Label>();
    let show = move |screen: &HomeScreen| {
        if let Some(label) = &label {
            label.set_label(&format!(
                "Connection: {}",
                text::connection_name(screen.connection)
            ));
        }
        list.set_visible(screen.update.is_some());
        update.show(screen.update);
    };
    (page, Box::new(show))
}

fn devices(act: &Act) -> (Page, Show) {
    let shown = Rows::new();
    let connection = plain_row();
    connection.set_title("Connection");
    connection.set_activatable(true);
    connection.add_suffix(&leads_on());
    let change = act.clone();
    connection.connect_activated(move |_| change(Action::ChangeConnection));
    let update = UpdateRow::new(act);
    let dongle = boxed_list();
    dongle.append(&connection);
    dongle.append(&update.row);
    let page = Page::bare(HOME)
        .at_top()
        .add(&group("Devices"))
        .add(&shown.list)
        .add(&group("Dongle"))
        .add(&dongle);
    let act = act.clone();
    let show = move |screen: &HomeScreen| {
        shown.show(
            &screen.rows,
            |row| row.addr.clone(),
            |addr| DeviceRow::new(&act, addr),
            DeviceRow::show,
        );
        connection.set_subtitle(text::connection_name(screen.connection));
        update.show(screen.update);
    };
    (page, Box::new(show))
}

pub(super) fn forget(name: &str, trouble: Option<&Trouble>) -> Question {
    let action = Action::Forget;
    let Some(trouble) = trouble else {
        return Question {
            heading: format!("Forget {name}?"),
            body: "It stops working through the dongle until you pair it again.".into(),
            confirm: "Forget",
            appearance: adw::ResponseAppearance::Destructive,
            action,
            details: None,
        };
    };
    let (heading, body) = text::forget_failed(name, trouble.refused());
    Question {
        heading,
        body,
        confirm: TRY_AGAIN,
        appearance: adw::ResponseAppearance::Suggested,
        action,
        details: trouble.details().map(str::to_string),
    }
}

fn group(name: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .margin_top(6)
        .css_classes(["heading"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build()
}

struct UpdateRow {
    row: adw::ActionRow,
}

impl UpdateRow {
    fn new(act: &Act) -> UpdateRow {
        let update = gtk::Button::builder()
            .label("Update")
            .valign(gtk::Align::Center)
            .build();
        let act = act.clone();
        update.connect_clicked(move |_| act(Action::AskUpdate));
        let row = plain_row();
        row.set_title("Update available");
        row.add_suffix(&update);
        row.set_activatable_widget(Some(&update));
        row.set_focusable(false);
        UpdateRow { row }
    }

    /// `update` is whether it converts the board, which may cost the pairings.
    fn show(&self, update: Option<bool>) {
        self.row.set_visible(update.is_some());
        self.row.set_subtitle(if update == Some(true) {
            "You may have to pair your devices again"
        } else {
            "Keeps your paired devices"
        });
    }
}

struct DeviceRow {
    row: adw::ActionRow,
    signal: Gauge<u8>,
    battery: gtk::Box,
    percent: gtk::Label,
    charge: Gauge<u8>,
    menu: gtk::MenuButton,
}

impl AsRef<gtk::Widget> for DeviceRow {
    fn as_ref(&self) -> &gtk::Widget {
        self.row.upcast_ref()
    }
}

impl DeviceRow {
    fn new(act: &Act, addr: &DeviceAddr) -> DeviceRow {
        let signal = Gauge::new((22, 15), bars);
        let charge = Gauge::new((24, 11), cell);
        let percent = gtk::Label::builder()
            .xalign(1.0)
            .width_chars(4)
            .css_classes(["numeric"])
            .build();
        let battery = gtk::Box::builder().spacing(5).build();
        battery.append(&percent);
        battery.append(&charge.area);

        let forget = gio::SimpleAction::new("forget", None);
        let (act, asked) = (act.clone(), Action::AskForget(addr.clone()));
        forget.connect_activate(move |_, _| act(asked.clone()));
        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&forget);
        let items = gio::Menu::new();
        items.append(Some("Forget…"), Some("device.forget"));
        let menu = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&items)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();

        let row = plain_row();
        // GTK labels the row by its title and subtitle, which take precedence over the label and
        // description `show` sets.
        for relation in [
            gtk::AccessibleRelation::LabelledBy,
            gtk::AccessibleRelation::DescribedBy,
        ] {
            row.upcast_ref::<gtk::Widget>().reset_relation(relation);
        }
        row.insert_action_group("device", Some(&actions));
        row.add_suffix(&signal.area);
        row.add_suffix(&battery);
        row.add_suffix(&menu);
        DeviceRow {
            row,
            signal,
            battery,
            percent,
            charge,
            menu,
        }
    }

    fn show(&self, device: &HomeRow) {
        self.row.set_title(&device.name);
        self.row.set_subtitle(text::device_state(device));
        set_class(
            &self.row,
            "connected",
            device.connected && !device.forgetting,
        );
        // The levels change often, and a screen reader says a changed label again.
        self.row.upcast_ref::<gtk::Widget>().update_property(&[
            gtk::accessible::Property::Label(&text::device_aloud(device)),
            gtk::accessible::Property::Description(&text::device_levels(device)),
        ]);
        self.signal.show(device.bars, "warning");
        self.battery.set_visible(device.battery.is_some());
        self.charge.show(device.battery, "error");
        if let Some((percent, low)) = device.battery {
            self.percent.set_label(&format!("{percent}%"));
            set_class(&self.percent, "error", low);
        }
        let more = format!("Menu of {}", device.name);
        self.menu
            .update_property(&[gtk::accessible::Property::Label(&more)]);
    }
}

/// A small drawing of a value, in the text's color or in the one that warns.
struct Gauge<T> {
    area: gtk::DrawingArea,
    value: Rc<Cell<T>>,
}

type Draw<T> = fn(&cairo::Context, &dyn Fn(f32), T);

impl<T: Copy + Default + 'static> Gauge<T> {
    fn new((width, height): (i32, i32), draw: Draw<T>) -> Gauge<T> {
        let area = gtk::DrawingArea::builder()
            .content_width(width)
            .content_height(height)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let value = Rc::new(Cell::new(T::default()));
        let shown = value.clone();
        area.set_draw_func(move |area, context, _, _| {
            let color = area.color();
            let paint = |alpha| context.set_source_color(&color.with_alpha(alpha));
            draw(context, &paint, shown.get());
        });
        Gauge { area, value }
    }

    /// The value and whether it warns, or nothing at all.
    fn show(&self, value: Option<(T, bool)>, warning: &str) {
        self.area.set_visible(value.is_some());
        let Some((value, warns)) = value else { return };
        self.value.set(value);
        set_class(&self.area, warning, warns);
        self.area.queue_draw();
    }
}

fn bars(context: &cairo::Context, paint: &dyn Fn(f32), strong: u8) {
    for (at, height) in (0u8..).zip([5.0, 8.0, 11.0, 15.0]) {
        paint(if at < strong { 0.9 } else { 0.2 });
        context.rectangle(f64::from(at) * 6.0, 15.0 - height, 4.0, height);
        let _ = context.fill();
    }
}

fn cell(context: &cairo::Context, paint: &dyn Fn(f32), percent: u8) {
    paint(0.9);
    context.set_line_width(1.5);
    context.rectangle(0.75, 0.75, 19.5, 9.5);
    let _ = context.stroke();
    context.rectangle(21.5, 3.5, 2.0, 4.0);
    let _ = context.fill();
    let full = f64::from(percent.min(100)) / 100.0;
    context.rectangle(2.5, 2.5, 16.0 * full, 6.0);
    let _ = context.fill();
}
