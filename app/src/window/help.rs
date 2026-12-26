use super::parts::{Act, Details, Page, Words, plain};

pub(super) fn not_found(words: &Words) -> Page {
    Page::new(words).steps(words).waiting(words)
}

pub(super) fn cant_use(words: &Words, act: &Act) -> Page {
    let details = Details::new(words.details.as_deref());
    plain(words, act)
        .add(&details.widget)
        .updated(move |words, _| details.show(words.details.as_deref()))
}

pub(super) fn cant_list(words: &Words, act: &Act) -> Page {
    let details = Details::new(words.details.as_deref());
    plain(words, act)
        .add(&details.widget)
        .first(&details.button)
        .updated(move |words, _| details.show(words.details.as_deref()))
}
