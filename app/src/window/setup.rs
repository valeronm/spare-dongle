use adw::prelude::*;
use diagclient::protocol::{PRO_MICRO, SUPER52840, ZephyrBoard};
use spare_dongle_host::board::{also_sold_as, display_name};

use super::parts::{
    Act, Details, Page, Placed, Retry, Rows, TRY_AGAIN, command, dim, folded, leads_on, link,
    main_button, note, photo, plain_row, waiting, warning_icon,
};
use crate::model::{AccessFailure, Action, BoardRow, BoardState, Screen, WriteFailure};
use crate::text;

const PRO_MICRO_PHOTO: &[u8] = include_bytes!("../../data/pro-micro.jpg");
const HOLYIOT_PHOTO: &[u8] = include_bytes!("../../data/holyiot.jpg");

const SET_UP: &str = "Set Up";
const UPDATE: &str = "Update";

pub(super) fn plug_in(act: &Act) -> Page {
    let photo = photo(
        HOLYIOT_PHOTO,
        "A dongle that plugs straight into a USB port",
        148,
    );
    photo.set_width_request(190);
    photo.set_halign(gtk::Align::Center);
    photo.set_overflow(gtk::Overflow::Hidden);
    photo.add_css_class("card");
    let help = link(
        "My board is plugged in but not found",
        act,
        Action::OpenHelp,
    );
    Page::new("SpareDongle", "Plug in your dongle")
        .above(&photo)
        .text("A new board or one that already runs SpareDongle.")
        .add(&help)
        .first(&help)
}

pub(super) fn starting() -> Page {
    Page::new("SpareDongle", "Getting ready")
        .text("This takes a few seconds.")
        .add(&waiting("Looking for the dongle"))
}

pub(super) fn boards(act: &Act, rows: &[BoardRow]) -> Page {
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
                row.set_subtitle(&subtitle(board));
            },
        );
    };
    show(&shown, rows);
    let mut page = Page::new("SpareDongle", "Choose a board")
        .text("Pick the one you want to use or set up.")
        .add(&shown.list);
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

fn subtitle(board: &BoardRow) -> String {
    let state = match board.state {
        BoardState::Starting => "Getting ready",
        BoardState::Working => "Ready to use",
        BoardState::UpdateAvailable => "Update available",
        BoardState::NeedsSetup => "Not set up yet",
        BoardState::NeedsAccess => "Needs your permission",
        BoardState::CantUse => "Can’t be used",
    };
    match &board.serial_end {
        Some(end) => format!("{state}, serial number ends in {end}"),
        None => state.into(),
    }
}

pub(super) fn access(act: &Act, installing: bool, failed: Option<&AccessFailure>) -> Page {
    const ALLOW: &str = "Allow access to the dongle";
    let page = |heading| Page::new("SpareDongle", heading);
    let try_again = || main_button(TRY_AGAIN, act, Action::TryAgain);
    if installing {
        return page("Enter your password")
            .text(
                "Your computer asks for it in a window of its own. If you don’t see that window, \
                 look behind this one.",
            )
            .add(&waiting("Waiting for the password window"));
    }
    match failed {
        None => {
            let allow = main_button("Allow…", act, Action::AllowAccess);
            page(ALLOW)
                .text(
                    "Your computer blocks apps from using new USB devices. Allow it once and \
                     SpareDongle can set up and update the dongle.",
                )
                .add(&allow)
                .add(&note("You will be asked for your password."))
                .first(&allow)
        }
        Some(AccessFailure::Refused) => {
            const TERMINAL: &str = "Use a terminal instead";
            let try_again = try_again();
            let by_hand = gtk::Box::new(gtk::Orientation::Vertical, 6);
            by_hand.append(&dim(
                "Paste this command into a terminal and press Enter. It asks for your password.",
            ));
            by_hand.append(&allow_by_hand().0);
            page("Access was not allowed")
                .text(
                    "The app can’t reach the dongle without it. If you don’t know the password, \
                     ask the person who manages this computer.",
                )
                .add(&try_again)
                .add(&folded(TERMINAL, "Hide the command", &by_hand).0)
                .first(&try_again)
        }
        Some(AccessFailure::NoPkexec) => {
            let (by_hand, copy) = allow_by_hand();
            page(ALLOW)
                .text(
                    "Your computer blocks apps from using new USB devices. To allow it once, paste \
                     this command into a terminal and press Enter. It asks for your password.",
                )
                .add(&by_hand)
                .first(&copy)
        }
        Some(AccessFailure::Failed { details: why }) => {
            let try_again = try_again();
            page("Access could not be allowed")
                .above(&warning_icon())
                .text(
                    "Something went wrong on your computer. Try again, and if it keeps failing, \
                     ask the person who manages this computer.",
                )
                .add(&try_again)
                .add(&Details::new(Some(why)).widget)
                .first(&try_again)
        }
    }
}

/// The command that allows access, and the button that copies it.
fn allow_by_hand() -> (gtk::Box, gtk::Button) {
    let (command, copy) = command(&text::access_command());
    let by_hand = gtk::Box::new(gtk::Orientation::Vertical, 12);
    by_hand.append(&command);
    by_hand.append(&note("The app goes on by itself once it is allowed."));
    (by_hand, copy)
}

const KEEP_PLUGGED_IN: &str = "Keep it plugged in until this is done. Unplugging it earlier can \
     leave it unusable.";

pub(super) fn set_up(
    act: &Act,
    boards: &[ZephyrBoard],
    chosen: Option<&ZephyrBoard>,
    convert: bool,
) -> Page {
    let set_up = main_button(SET_UP, act, Action::SetUp);
    set_up.set_sensitive(chosen.is_some());
    let mut page = match boards {
        [only] => {
            let heading = format!("Set up your {}", display_name(only));
            Page::new(SET_UP, &heading)
                .text("This puts SpareDongle on it, so your keyboard and mouse can use it.")
                .first(&set_up)
        }
        _ => Page::new(SET_UP, "Which board is it?").text("Compare yours with the photos."),
    };
    if convert {
        page = page.text(KEEP_PLUGGED_IN);
    }
    if boards.len() == 1 {
        return page.add(&set_up);
    }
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
    if let Some((_, card)) = cards.first() {
        page = page.first(card);
    }
    let boards = boards.to_vec();
    page.add(&row)
        .add(&set_up)
        .updated(move |screen| match screen {
            Screen::SetUp {
                boards: b,
                chosen,
                convert: c,
            } if (b, *c) == (&boards, convert) => {
                choose(&cards, chosen.as_ref());
                set_up.set_sensitive(chosen.is_some());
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
    let name = display_name(board);
    const HEIGHT: i32 = 170;
    let (picture, tell) = if *board == PRO_MICRO {
        (photo(PRO_MICRO_PHOTO, "A Pro Micro", HEIGHT), "No buttons.")
    } else if *board == SUPER52840 {
        (no_photo(HEIGHT), "Has a reset button.")
    } else {
        (no_photo(HEIGHT), "")
    };
    let tell = match also_sold_as(board) {
        Some(other) => format!("{tell} Also sold as {other}."),
        None => tell.to_string(),
    };
    let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
    content.append(&picture);
    content.append(
        &gtk::Label::builder()
            .label(name)
            .margin_top(8)
            .css_classes(["heading"])
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label(&tell)
            .wrap(true)
            .margin_bottom(10)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    let card = gtk::ToggleButton::builder()
        .child(&content)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["card", "board"])
        .build();
    card.update_property(&[gtk::accessible::Property::Label(&format!("{name}. {tell}"))]);
    card
}

fn no_photo(height: i32) -> gtk::Overlay {
    let hatching = gtk::DrawingArea::builder().content_height(height).build();
    hatching.set_draw_func(|area, context, width, height| {
        context.set_source_color(&area.color().with_alpha(0.08));
        context.set_line_width(8.0);
        let (width, height) = (f64::from(width), f64::from(height));
        let mut x = -height;
        while x < width + 8.0 {
            context.move_to(x, height + 8.0);
            context.line_to(x + height + 16.0, -8.0);
            x += 22.0;
        }
        let _ = context.stroke();
    });
    let label = gtk::Label::builder()
        .label("No photo yet")
        .css_classes(["caption", "dim-label"])
        .build();
    let overlay = gtk::Overlay::builder().child(&hatching).build();
    overlay.add_overlay(&label);
    overlay
}

pub(super) const ASK_UPDATE: &str = "Update the dongle?";

pub(super) fn update_warning(convert: bool) -> String {
    const STOPS: &str = "Your keyboard and mouse stop working while it updates";
    if convert {
        format!("{STOPS}, and you may have to pair them again. {KEEP_PLUGGED_IN}")
    } else {
        format!("{STOPS}, then reconnect by themselves. Leave the dongle plugged in.")
    }
}

/// Asks where no other screen could show without the update.
pub(super) fn update_needed(act: &Act, convert: bool) -> Page {
    let update = main_button(UPDATE, act, Action::Update);
    Page::new(UPDATE, ASK_UPDATE)
        .text("It runs a SpareDongle that is too old for this app.")
        .text(&update_warning(convert))
        .add(&update)
        .first(&update)
}

pub(super) fn writing(setup: bool, percent: u8, convert: bool) -> Page {
    let (title, heading) = if setup {
        (SET_UP, "Setting up the board")
    } else {
        (UPDATE, "Updating the dongle")
    };
    let bar = gtk::ProgressBar::builder()
        .halign(gtk::Align::Center)
        .width_request(240)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    bar.update_property(&[gtk::accessible::Property::Label(heading)]);
    let fill = |bar: &gtk::ProgressBar, percent| bar.set_fraction(f64::from(percent) / 100.0);
    fill(&bar, percent);
    Page::new(title, heading)
        .add(&bar)
        .text(if convert {
            "Leave it plugged in, and don’t plug in another board until this is done."
        } else {
            "Leave it plugged in."
        })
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
    act: &Act,
    placed: &Placed,
    setup: bool,
    failure: &WriteFailure,
    present: bool,
) -> Page {
    let (title, heading) = match (setup, failure) {
        (true, WriteFailure::BrokeOff { .. }) => (SET_UP, "The setup didn’t finish"),
        (false, WriteFailure::BrokeOff { .. }) => (UPDATE, "The update didn’t finish"),
        (true, WriteFailure::Unchanged { .. }) => (SET_UP, "The setup didn’t work"),
        (false, WriteFailure::Unchanged { .. }) => (UPDATE, "The update didn’t work"),
        (true, WriteFailure::NotBack) => (SET_UP, "The board didn’t come back"),
        (false, WriteFailure::NotBack) => (UPDATE, "The dongle didn’t come back"),
    };
    let what_to_do = dim(&failed_text(setup, failure, present));
    let retry = Retry::new(act, placed, present);
    let mut page = Page::new(title, heading)
        .above(&warning_icon())
        .said(what_to_do.clone())
        .add(&retry.widget)
        .first(&retry.try_again)
        .first(&retry.back)
        .own_back();
    page = match failure {
        WriteFailure::Unchanged { details: why } | WriteFailure::BrokeOff { details: why } => {
            page.add(&Details::new(Some(why)).widget)
        }
        WriteFailure::NotBack => page.add(&gtk::LinkButton::with_label(
            text::BOARDS_PAGE,
            "About the boards",
        )),
    };
    let failure = failure.clone();
    page.updated(move |screen| match screen {
        Screen::WriteFailed {
            setup: s,
            failure: f,
            present,
        } if (*s, f) == (setup, &failure) => {
            what_to_do.set_label(&failed_text(setup, &failure, *present));
            retry.show(*present);
            true
        }
        _ => false,
    })
}

fn failed_text(setup: bool, failure: &WriteFailure, present: bool) -> String {
    let it = if setup { "board" } else { "dongle" };
    let state = match failure {
        WriteFailure::BrokeOff { .. } if setup => "The board can’t be used until it does. ",
        WriteFailure::BrokeOff { .. } => {
            "Your keyboard and mouse can’t use the dongle until it does. "
        }
        WriteFailure::Unchanged { .. } => "Nothing on it has changed. ",
        WriteFailure::NotBack => "",
    };
    let todo = match (failure, present) {
        (WriteFailure::NotBack, false) => format!(
            "{} If Try Again stays off, press Back and choose the {it}.",
            text::replug(it)
        ),
        (_, false) => text::replug(it),
        (WriteFailure::Unchanged { .. }, true) => {
            format!("Try again. If it keeps failing, unplug the {it} and plug it back in.")
        }
        (_, true) => format!("Unplug the {it}, plug it back in, then try again."),
    };
    let blinks = match failure {
        WriteFailure::NotBack => {
            " If its light blinks three times over and over, it can only be repaired with a \
             hardware programmer."
        }
        _ => "",
    };
    format!("{state}{todo}{blinks}")
}
