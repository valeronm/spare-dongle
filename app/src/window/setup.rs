use adw::prelude::*;
use diagclient::protocol::{PRO_MICRO, SUPER52840, ZephyrBoard};
use spare_dongle_desktop::model::{Action, BoardRow, Screen, WriteFailure};
use spare_dongle_desktop::page::{self, Does};
use spare_dongle_desktop::{photos, text};
use spare_dongle_host::board::display_name;

use super::parts::{
    Act, Details, Page, Placed, Retry, Rows, Words, command, dim, folded, leads_on, link,
    main_button, note, photo, plain_row, text_of, words_of,
};

pub(super) fn plug_in(words: &Words, act: &Act) -> Page {
    let mut page = Page::new(words).texts(words);
    for press in &words.links {
        let help = link(press, act);
        page = page.add(&help).first(&help);
    }
    page
}

pub(super) fn starting(words: &Words) -> Page {
    Page::new(words).texts(words).waiting(words)
}

pub(super) fn boards(words: &Words, act: &Act, rows: &[BoardRow]) -> Page {
    let shown = Rows::new();
    let act = act.clone();
    let row = move |serial: &Option<String>| {
        let row = plain_row();
        row.set_activatable(true);
        row.add_suffix(&leads_on());
        let (act, pick) = (act.clone(), Action::Pick(serial.clone()));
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
    page.updated(move |screen| match screen {
        Screen::Boards(rows) => {
            show(&shown, rows);
            true
        }
        _ => false,
    })
}

pub(super) fn access(words: &Words, act: &Act, details: Option<&str>) -> Page {
    let mut page = Page::new(words)
        .texts(words)
        .main(words, act)
        .note(words)
        .waiting(words);
    if let Some(terminal) = &words.folded
        && let Does::Copy(text) = &terminal.copy.does
    {
        let by_hand = gtk::Box::new(gtk::Orientation::Vertical, 6);
        by_hand.append(&dim(terminal.text));
        let allow = gtk::Box::new(gtk::Orientation::Vertical, 12);
        allow.append(&command(text, &terminal.copy.label).0);
        allow.append(&note(terminal.note));
        by_hand.append(&allow);
        page = page.add(&folded(terminal.show, terminal.hide, &by_hand).0);
    }
    page.add(&Details::new(details).widget)
}

pub(super) fn set_up(
    words: &Words,
    act: &Act,
    boards: &[ZephyrBoard],
    chosen: Option<&ZephyrBoard>,
    convert: bool,
) -> Page {
    let page = Page::new(words).texts(words);
    if boards.len() == 1 {
        return page.main(words, act);
    }
    let set_up = main_button(words, act);
    let cards = cards(act, boards);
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
    let mut page = page.add(&row);
    if let Some((_, card)) = cards.first() {
        page = page.first(card);
    }
    let boards = boards.to_vec();
    page.add(&set_up).updated(move |screen| match screen {
        Screen::SetUp {
            boards: b,
            chosen,
            convert: c,
        } if (b, *c) == (&boards, convert) => {
            choose(&cards, chosen.as_ref());
            let main = words_of(screen).main;
            set_up.set_sensitive(main.is_some_and(|main| main.enabled));
            true
        }
        _ => false,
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
            let (act, choose) = (act.clone(), Action::ChooseBoard(board.clone()));
            card.connect_clicked(move |_| act(choose.clone()));
            (board.clone(), card)
        })
        .collect()
}

fn card(board: &ZephyrBoard) -> gtk::ToggleButton {
    let png = if *board == PRO_MICRO {
        Some(photos::PRO_MICRO)
    } else if *board == SUPER52840 {
        Some(photos::SUPER52840)
    } else {
        None
    };
    let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
    if let Some(png) = png {
        content.append(&photo(png, 44, 85));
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

/// Asks where no other screen could show without the update.
pub(super) fn update_needed(words: &Words, act: &Act) -> Page {
    Page::new(words).texts(words).main(words, act)
}

pub(super) fn writing(words: &Words, setup: bool, percent: u8, convert: bool) -> Page {
    let bar = gtk::ProgressBar::builder()
        .halign(gtk::Align::Center)
        .width_request(240)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    let heading = words.heading.as_deref().unwrap_or_default();
    bar.update_property(&[gtk::accessible::Property::Label(heading)]);
    let fill = |bar: &gtk::ProgressBar, percent| bar.set_fraction(f64::from(percent) / 100.0);
    fill(&bar, percent);
    Page::new(words)
        .add(&bar)
        .texts(words)
        .updated(move |screen| match screen {
            Screen::Writing {
                setup: s,
                percent,
                convert: c,
            } if (*s, *c) == (setup, convert) => {
                fill(&bar, *percent);
                true
            }
            _ => false,
        })
}

pub(super) fn write_failed(
    words: &Words,
    act: &Act,
    placed: &Placed,
    details: Option<&str>,
    (setup, failure): (bool, &WriteFailure),
) -> Page {
    let what_to_do = dim(text_of(words));
    let retry = Retry::new(words, act, placed);
    let mut page = Page::new(words)
        .said(what_to_do.clone())
        .add(&retry.widget)
        .first(&retry.try_again)
        .first(&retry.back)
        .add(&Details::new(details).widget);
    for more in words.links.iter().filter(|press| !press.leads_back()) {
        page = page.add(&link(more, act));
    }
    let failure = failure.clone();
    page.updated(move |screen| match screen {
        Screen::WriteFailed {
            setup: s,
            failure: f,
            ..
        } if (*s, f) == (setup, &failure) => {
            let words = words_of(screen);
            what_to_do.set_label(text_of(&words));
            retry.show(&words);
            true
        }
        _ => false,
    })
}
