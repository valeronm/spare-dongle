use adw::prelude::*;
use diagclient::protocol::Protocol;
use spare_dongle_desktop::model::{Action, ConnectionScreen, Screen, Trouble};
use spare_dongle_desktop::text;

use super::parts::{
    Act, Details, Page, Placed, Retry, boxed_list, dim, main_button, set_class, waiting,
    warning_icon,
};

const CONNECTION: &str = "Connection";

/// In the order they are offered.
const OFFERED: [Protocol; 3] = [Protocol::Bluetooth, Protocol::Unifying, Protocol::Nuphy];

fn suits(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Bluetooth => "Keyboards and mice from any maker, up to four connected at once",
        Protocol::Unifying => "Logitech devices with the orange Unifying logo, up to six",
        Protocol::Nuphy => "One NuPhy keyboard with QMK, such as the Air75 V2",
    }
}

pub(super) fn first_choice(act: &Act, chosen: Protocol) -> Page {
    let radios = Radios::new(act, chosen);
    let go_on = main_button("Continue", act, Action::Continue);
    radios.list.set_margin_bottom(6);
    Page::new("Set Up", "How will your devices connect?")
        .text("The dongle uses one connection at a time. You can change it later.")
        .add(&radios.list)
        .add(&go_on)
        .first(radios.row(chosen))
        .updated(move |screen| match screen {
            Screen::Connection(screen) if screen.first => {
                radios.choose(screen.chosen);
                true
            }
            _ => false,
        })
}

pub(super) fn choice(act: &Act, screen: &ConnectionScreen) -> Page {
    let radios = Radios::new(act, screen.chosen);
    let stops = dim("");
    let switch = main_button("", act, Action::ConfirmSwitch);
    let page = Page::bare(CONNECTION)
        .at_top()
        .add(&radios.list)
        .add(&stops)
        .add(&switch)
        .told(&switch, &[&stops])
        .first(radios.row(screen.chosen));
    let show = move |screen: &ConnectionScreen| {
        for (protocol, row, _) in &radios.rows {
            let runs = *protocol == screen.running;
            set_class(row, "connected", runs);
            if runs {
                row.set_subtitle(&text::in_use(screen.paired));
            } else {
                row.set_subtitle(suits(*protocol));
            }
        }
        radios.choose(screen.chosen);
        let stopping = text::stops(&screen.stops, screen.running);
        stops.set_visible(stopping.is_some());
        stops.set_label(&stopping.unwrap_or_default());
        let to = text::connection_word(screen.chosen);
        switch.set_label(&if screen.chosen == screen.running {
            format!("Keep {to}")
        } else {
            format!("Switch to {to}")
        });
    };
    show(screen);
    page.updated(move |screen| match screen {
        Screen::Connection(screen) if !screen.first => {
            show(screen);
            true
        }
        _ => false,
    })
}

struct Radios {
    list: gtk::ListBox,
    rows: Vec<(Protocol, adw::ActionRow, gtk::CheckButton)>,
}

impl Radios {
    fn new(act: &Act, chosen: Protocol) -> Radios {
        let list = boxed_list();
        let group = gtk::CheckButton::new();
        let rows = OFFERED
            .map(|protocol| {
                let radio = gtk::CheckButton::builder()
                    .valign(gtk::Align::Center)
                    .group(&group)
                    .can_focus(false)
                    .can_target(false)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                // The row takes the focus and tells whether it is chosen, since a list passes over
                // a radio that is not.
                let row = adw::ActionRow::builder()
                    .use_markup(false)
                    .activatable(true)
                    .accessible_role(gtk::AccessibleRole::Radio)
                    .title(text::connection_name(protocol))
                    .subtitle(suits(protocol))
                    .build();
                row.add_suffix(&radio);
                let act = act.clone();
                row.connect_activated(move |_| act(Action::ChooseConnection(protocol)));
                list.append(&row);
                (protocol, row, radio)
            })
            .into();
        let radios = Radios { list, rows };
        radios.choose(chosen);
        radios
    }

    fn row(&self, protocol: Protocol) -> &adw::ActionRow {
        let at = self.rows.iter().find(|(p, ..)| *p == protocol);
        &at.unwrap_or(&self.rows[0]).1
    }

    fn choose(&self, chosen: Protocol) {
        for (protocol, row, radio) in &self.rows {
            let is_chosen = *protocol == chosen;
            radio.set_active(is_chosen);
            let checked = gtk::accessible::State::Checked(if is_chosen {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            });
            row.upcast_ref::<gtk::Widget>().update_state(&[checked]);
        }
    }
}

pub(super) fn switching(to: Protocol) -> Page {
    let to = text::connection_word(to);
    Page::new(CONNECTION, "Changing the connection")
        .text(&format!(
            "The dongle restarts to use {to}. Leave it plugged in."
        ))
        .add(&waiting("Waiting for the dongle"))
}

pub(super) fn switch_failed(
    act: &Act,
    placed: &Placed,
    to: Protocol,
    trouble: Option<&Trouble>,
    present: bool,
) -> Page {
    let refused = |trouble: Option<&Trouble>| trouble.is_some_and(Trouble::refused);
    let (heading, todo) = text::switch_failed(to, refused(trouble), present);
    let todo = dim(&todo);
    let retry = Retry::new(act, placed, present);
    let details = Details::new(trouble.and_then(Trouble::details));
    let page = Page::new(CONNECTION, heading);
    let title = page.heading();
    page.above(&warning_icon())
        .said(todo.clone())
        .add(&retry.widget)
        .add(&details.widget)
        .first(&retry.try_again)
        .first(&retry.back)
        .own_back()
        .updated(move |screen| match screen {
            Screen::SwitchFailed {
                to: t,
                trouble,
                present,
            } if *t == to => {
                let trouble = trouble.as_ref();
                let (heading, text) = text::switch_failed(to, refused(trouble), *present);
                title.set_label(heading);
                todo.set_label(&text);
                retry.show(*present);
                details.show(trouble.and_then(Trouble::details));
                true
            }
            _ => false,
        })
}
