use spare_dongle_desktop::model::Screen;
use spare_dongle_desktop::page;

use super::parts::{Act, Details, Page, Words};

pub(super) fn not_found(words: &Words) -> Page {
    Page::new(words)
        .steps(words.steps.iter().copied())
        .waiting(words)
}

pub(super) fn update_app(words: &Words, act: &Act) -> Page {
    Page::new(words).texts(words).main(words, act).note(words)
}

pub(super) fn cant_use(words: &Words, why: Option<&str>, act: &Act) -> Page {
    let details = Details::new(why);
    Page::new(words)
        .texts(words)
        .main(words, act)
        .add(&details.widget)
        .updated(move |screen| {
            let same = matches!(screen, Screen::CantUse { .. });
            if same {
                details.show(page::details(screen));
            }
            same
        })
}

pub(super) fn cant_list(words: &Words, why: Option<&str>) -> Page {
    let details = Details::new(why);
    Page::new(words)
        .texts(words)
        .add(&details.widget)
        .first(&details.button)
        .updated(move |screen| {
            let same = matches!(screen, Screen::CantList { .. });
            if same {
                details.show(page::details(screen));
            }
            same
        })
}

pub(super) fn ended(words: &Words, act: &Act) -> Page {
    Page::new(words).texts(words).main(words, act)
}
