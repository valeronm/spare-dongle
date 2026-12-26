use adw::prelude::*;
use diagclient::protocol::Protocol;
use spare_dongle_desktop::model::{Action, ConnectionScreen, Screen};
use spare_dongle_desktop::{page, text};

use super::parts::{
    Act, Details, Page, Placed, Retry, Words, boxed_list, dim, main_button, set_class, text_of,
    words_of,
};

pub(super) fn first_choice(words: &Words, act: &Act, chosen: Protocol) -> Page {
    let radios = Radios::new(act, chosen);
    radios.list.set_margin_bottom(6);
    Page::new(words)
        .texts(words)
        .add(&radios.list)
        .add(&main_button(words, act))
        .first(radios.row(chosen))
        .updated(move |screen| match screen {
            Screen::Connection(screen) if screen.first => {
                radios.choose(screen.chosen);
                true
            }
            _ => false,
        })
}

pub(super) fn choice(words: &Words, act: &Act, screen: &ConnectionScreen) -> Page {
    let radios = Radios::new(act, screen.chosen);
    let stops = dim("");
    let switch = main_button(words, act);
    let page = Page::new(words)
        .at_top()
        .add(&radios.list)
        .add(&stops)
        .add(&switch)
        .told(&switch, &[&stops])
        .first(radios.row(screen.chosen));
    let show = move |words: &Words, screen: &ConnectionScreen| {
        for (protocol, row, _) in &radios.rows {
            set_class(row, "connected", *protocol == screen.running);
            row.set_subtitle(&page::connection_subtitle(screen, *protocol));
        }
        radios.choose(screen.chosen);
        stops.set_visible(!words.texts.is_empty());
        stops.set_label(text_of(words));
        if let Some(main) = &words.main {
            switch.set_label(&main.label);
        }
    };
    show(words, screen);
    page.updated(move |screen| match screen {
        Screen::Connection(connection) if !connection.first => {
            show(&words_of(screen), connection);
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
        let rows = page::OFFERED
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
                    .subtitle(page::suits(protocol))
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

pub(super) fn switching(words: &Words) -> Page {
    Page::new(words).texts(words).waiting(words)
}

pub(super) fn switch_failed(
    words: &Words,
    act: &Act,
    placed: &Placed,
    details: Option<&str>,
    to: Protocol,
) -> Page {
    let todo = dim(text_of(words));
    let retry = Retry::new(words, act, placed);
    let details = Details::new(details);
    let page = Page::new(words);
    let title = page.heading();
    page.said(todo.clone())
        .add(&retry.widget)
        .add(&details.widget)
        .first(&retry.try_again)
        .first(&retry.back)
        .updated(move |screen| match screen {
            Screen::SwitchFailed { to: t, .. } if *t == to => {
                let words = words_of(screen);
                title.set_label(words.heading.as_deref().unwrap_or_default());
                todo.set_label(text_of(&words));
                retry.show(&words);
                details.show(page::details(screen));
                true
            }
            _ => false,
        })
}
