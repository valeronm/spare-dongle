use spare_dongle_desktop::model::Screen;
use spare_dongle_desktop::text;

use super::parts::{Details, Page, command, note, waiting, warning_icon};

pub(super) fn not_found() -> Page {
    Page::new("Not Found", "Try these in order")
        .steps([
            "Use another cable. Some only charge.",
            "Plug it straight into the computer, not through a hub.",
            "On a Super52840, press the reset button twice quickly. On a Pro Micro, also sold as \
             SuperMini, connect the RST and GND pins twice quickly. A HOLYIOT has neither, so skip this step.",
        ])
        .add(&waiting("Looking for the board"))
}

pub(super) fn update_app() -> Page {
    let (command, copy) = command(text::UPDATE_APP_COMMAND);
    Page::new("SpareDongle", "Update the app")
        .text(
            "This dongle runs a newer SpareDongle than this app can use. Paste this command into \
             a terminal and press Enter.",
        )
        .add(&command)
        .add(&note("Then close this window and open SpareDongle again."))
        .first(&copy)
}

pub(super) fn cant_use(why: &str) -> Page {
    let (command, copy) = command(text::UPDATE_APP_COMMAND);
    let details = Details::new(Some(why));
    Page::new("SpareDongle", "Can’t use this board")
        .text(
            "Unplug it and plug it back in. If that doesn’t help, update the app: paste this \
             command into a terminal and press Enter, then close this window and open SpareDongle \
             again.",
        )
        .add(&command)
        .add(&details.widget)
        .first(&copy)
        .updated(move |screen| match screen {
            Screen::CantUse { details: why } => {
                details.show(Some(why));
                true
            }
            _ => false,
        })
}

pub(super) fn cant_list(why: &str) -> Page {
    let details = Details::new(Some(why));
    Page::new("SpareDongle", "Can’t look for boards")
        .above(&warning_icon())
        .text(
            "Your computer doesn’t let the app see what is plugged in. The app keeps trying and \
             goes on by itself. If this page stays, restart the computer.",
        )
        .add(&details.widget)
        .first(&details.button)
        .updated(move |screen| match screen {
            Screen::CantList { details: why } => {
                details.show(Some(why));
                true
            }
            _ => false,
        })
}

pub(super) fn ended(writing: bool, close: &gtk::Button) -> Page {
    Page::new("SpareDongle", "The app stopped working")
        .above(&warning_icon())
        .text(if writing {
            "The board may not be finished. Leave it plugged in, close this window and open \
             SpareDongle again to finish it."
        } else {
            "Close this window and open SpareDongle again."
        })
        .add(close)
        .first(close)
}
