use adw::prelude::*;
use diagclient::protocol::ZephyrBoard;
use spare_dongle_desktop::model::{Action, BoardRow, Screen};
use spare_dongle_desktop::page::{self, Does};
use spare_dongle_desktop::{photos, text};
use spare_dongle_host::board::display_name;

use super::parts::{
    Act, Details, Live, Page, Placed, Retry, Rows, Words, command, dim, folded, leads_on, link,
    note, photo, plain, plain_row, text_of,
};

pub(super) fn plug_in(words: &Words, act: &Act) -> Page {
    let mut page = Page::new(words).texts(words);
    if let Some(press) = &words.link {
        let help = link(press, act);
        page = page.add(&help).first(&help);
    }
    page
}

pub(super) fn boards(words: &Words, act: &Act, rows: &[BoardRow]) -> Page {
    let shown = Rows::new();
    let act = act.clone();
    let row = move |serial: &Option<String>| {
        let row = plain_row();
        row.set_activatable(true);
        row.add_suffix(&leads_on());
        let (act, pick) = (act.clone(), Does::Act(Action::Pick(serial.clone())));
        row.connect_activated(move |_| act(pick.clone()));
        row
    };
    let show = move |shown: &Rows<Option<String>, adw::ActionRow>, boards: &[BoardRow]| {
        shown.show(
            boards,
            |board| board.serial.clone(),
            &row,
            |row, board| {
                row.set_title(&text::board_name(&board.names));
                row.set_subtitle(&page::board_subtitle(board));
            },
        );
    };
    show(&shown, rows);
    let mut page = Page::new(words).texts(words).add(&shown.list);
    if let Some(row) = shown.first() {
        page = page.first(&row);
    }
    page.updated(move |_, screen| {
        if let Screen::Boards(rows) = screen {
            show(&shown, rows);
        }
    })
}

pub(super) fn access(words: &Words, act: &Act) -> Page {
    let mut page = plain(words, act);
    if let Some(terminal) = &words.folded {
        let by_hand = gtk::Box::new(gtk::Orientation::Vertical, 6);
        by_hand.append(&dim(terminal.text));
        let allow = gtk::Box::new(gtk::Orientation::Vertical, 12);
        allow.append(&command(&terminal.command).0);
        allow.append(&note(terminal.note));
        by_hand.append(&allow);
        page = page.add(&folded(terminal.show, terminal.hide, &by_hand).0);
    }
    page.add(&Details::new(words.details.as_deref()).widget)
}

pub(super) fn set_up(
    words: &Words,
    act: &Act,
    boards: &[ZephyrBoard],
    chosen: Option<&ZephyrBoard>,
) -> Page {
    let choices = page::board_choices(boards);
    if choices.is_empty() {
        return plain(words, act);
    }
    let set_up = Live::main(words, act);
    let cards = cards(act, choices);
    let choose = |cards: &[(ZephyrBoard, gtk::ToggleButton)], chosen: Option<&ZephyrBoard>| {
        for (board, card) in cards {
            card.set_active(chosen == Some(board));
        }
    };
    choose(&cards, chosen);
    let row = gtk::Box::builder()
        .homogeneous(true)
        .spacing(12)
        .margin_bottom(12)
        .build();
    for (_, card) in &cards {
        row.append(card);
    }
    let mut page = Page::new(words).texts(words).add(&row);
    if let Some((_, card)) = cards.first() {
        page = page.first(card);
    }
    page.add(&set_up.button).updated(move |words, screen| {
        if let Screen::SetUp { chosen, .. } = screen {
            choose(&cards, chosen.as_ref());
        }
        set_up.show(words.main.as_ref());
    })
}

fn cards(act: &Act, boards: &[ZephyrBoard]) -> Vec<(ZephyrBoard, gtk::ToggleButton)> {
    let mut group: Option<gtk::ToggleButton> = None;
    boards
        .iter()
        .map(|board| {
            let card = card(board);
            card.set_group(group.as_ref());
            group.get_or_insert_with(|| card.clone());
            let (act, choose) = (act.clone(), Does::Act(Action::ChooseBoard(board.clone())));
            card.connect_clicked(move |_| act(choose.clone()));
            (board.clone(), card)
        })
        .collect()
}

fn card(board: &ZephyrBoard) -> gtk::ToggleButton {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
    if photos::of(board).is_some() {
        content.append(&photo(board, 44, 85));
    }
    content.append(
        &gtk::Label::builder()
            .label(display_name(board))
            .margin_top(10)
            .css_classes(["heading"])
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label(page::board_tells(board))
            .wrap(true)
            .justify(gtk::Justification::Center)
            .margin_bottom(10)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    let card = gtk::ToggleButton::builder()
        .child(&content)
        .css_classes(["card", "board"])
        .build();
    card.update_property(&[gtk::accessible::Property::Label(&page::board_aloud(board))]);
    card
}

pub(super) fn writing(words: &Words) -> Page {
    let bar = gtk::ProgressBar::builder()
        .halign(gtk::Align::Center)
        .width_request(240)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    let heading = words.heading.as_deref().unwrap_or_default();
    bar.update_property(&[gtk::accessible::Property::Label(heading)]);
    let page = Page::new(words).add(&bar).texts(words);
    let fill = move |words: &Words| {
        let part = words.waiting.as_ref().and_then(|waiting| waiting.part);
        bar.set_fraction(part.unwrap_or_default());
    };
    fill(words);
    page.updated(move |words, _| fill(words))
}

/// A write or a switch of the connection that failed.
pub(super) fn failed(words: &Words, act: &Act, placed: &Placed) -> Page {
    let todo = dim(text_of(words));
    let retry = Retry::new(words, act, placed);
    let details = Details::new(words.details.as_deref());
    let page = Page::new(words);
    let title = page.heading();
    page.said(todo.clone())
        .add(&retry.widget)
        .first(&retry.try_again.button)
        .first(&retry.back.button)
        .add(&details.widget)
        .link(words, act)
        .updated(move |words, _| {
            title.set_label(words.heading.as_deref().unwrap_or_default());
            todo.set_label(text_of(words));
            retry.show(words);
            details.show(words.details.as_deref());
        })
}
