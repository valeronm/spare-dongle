use adw::prelude::*;
use spare_dongle_desktop::model::{Action, ConnectionScreen, Screen};
use spare_dongle_desktop::page;

use super::parts::{
    Act, Details, Live, Page, Placed, Retry, Words, boxed_list, dim, set_class, text_of,
};

pub(super) fn first_choice(words: &Words, act: &Act, screen: &ConnectionScreen) -> Page {
    let radios = Radios::new(act, screen);
    radios.list.set_margin_bottom(6);
    Page::new(words)
        .texts(words)
        .add(&radios.list)
        .add(&Live::main(words, act).button)
        .first(radios.chosen(screen))
        .updated(move |_, screen| {
            if let Screen::Connection(screen) = screen {
                radios.show(screen);
            }
        })
}

pub(super) fn choice(words: &Words, act: &Act, screen: &ConnectionScreen) -> Page {
    let radios = Radios::new(act, screen);
    let stops = dim("");
    let switch = Live::main(words, act);
    let page = Page::new(words)
        .at_top()
        .add(&radios.list)
        .add(&stops)
        .add(&switch.button)
        .told(&switch.button, &[&stops])
        .first(radios.chosen(screen));
    let show = move |words: &Words| {
        stops.set_visible(!words.texts.is_empty());
        stops.set_label(text_of(words));
        switch.show(words.main.as_ref());
    };
    show(words);
    page.updated(move |words, screen| {
        if let Screen::Connection(screen) = screen {
            radios.show(screen);
        }
        show(words);
    })
}

struct Radios {
    list: gtk::ListBox,
    rows: [(adw::ActionRow, gtk::CheckButton); 3],
}

impl Radios {
    fn new(act: &Act, screen: &ConnectionScreen) -> Radios {
        let list = boxed_list();
        let group = gtk::CheckButton::new();
        let rows = page::connections(screen).map(|offered| {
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
                .title(offered.title)
                .build();
            row.add_suffix(&radio);
            let (act, protocol) = (act.clone(), offered.protocol);
            row.connect_activated(move |_| act(Action::ChooseConnection(protocol)));
            list.append(&row);
            (row, radio)
        });
        let radios = Radios { list, rows };
        radios.show(screen);
        radios
    }

    fn chosen(&self, screen: &ConnectionScreen) -> &adw::ActionRow {
        let at = page::connections(screen).iter().position(|row| row.chosen);
        &self.rows[at.unwrap_or(0)].0
    }

    fn show(&self, screen: &ConnectionScreen) {
        for (told, (row, radio)) in page::connections(screen).iter().zip(&self.rows) {
            row.set_subtitle(&told.subtitle);
            set_class(row, "connected", told.in_use);
            radio.set_active(told.chosen);
            let checked = gtk::accessible::State::Checked(if told.chosen {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            });
            row.upcast_ref::<gtk::Widget>().update_state(&[checked]);
        }
    }
}

pub(super) fn switch_failed(words: &Words, act: &Act, placed: &Placed) -> Page {
    let todo = dim(text_of(words));
    let retry = Retry::new(words, act, placed);
    let details = Details::new(words.details.as_deref());
    let page = Page::new(words);
    let title = page.heading();
    page.said(todo.clone())
        .add(&retry.widget)
        .add(&details.widget)
        .first(&retry.try_again.button)
        .first(&retry.back.button)
        .updated(move |words, _| {
            title.set_label(words.heading.as_deref().unwrap_or_default());
            todo.set_label(text_of(words));
            retry.show(words);
            details.show(words.details.as_deref());
        })
}
