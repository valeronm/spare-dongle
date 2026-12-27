//! Where the focus goes on a page, and what is announced as it changes in place. A window library
//! that can only ask for the focus is refused until the page's controls are laid out.

use std::fmt::Debug;
use std::time::Duration;

use crate::model::{PairScreen, PairStage, Screen};
use crate::page::{self, Back, Page};
use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Heading,
    /// The control to start at in what only this page has.
    Own,
    Link,
    Main,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    At(Place),
    Other,
}

impl From<Option<Place>> for Control {
    fn from(place: Option<Place>) -> Control {
        place.map_or(Control::Other, Control::At)
    }
}

/// What gave a control the focus, as far as the window knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    App,
    Keyboard,
    Unknown,
}

struct Holder {
    id: String,
    control: Control,
    ring: bool,
    /// Whether the app put the focus here, so moving it on takes nothing from the user.
    placed: bool,
    /// Another window or a question has the focus until this control gets it back.
    away: bool,
}

const TRIES: u8 = 20;

struct Wish {
    place: Place,
    tries: u8,
}

impl Wish {
    /// Behind another window, a control reports the focus it took only once the user is back.
    fn waits(&self) -> bool {
        self.tries == TRIES
    }
}

#[derive(Default)]
pub struct Focus {
    at: Option<Holder>,
    wish: Option<Wish>,
    asked: u64,
    /// A control the window follows got the focus, and `anything_got` has not run since.
    followed: bool,
    held: bool,
    /// A question closed, and what had the focus before it may still get it back.
    returning: bool,
}

impl Focus {
    pub fn open(&mut self, first: Place) {
        (self.at, self.wish) = (None, None);
        self.wish(first);
    }

    fn wish(&mut self, place: Place) {
        if self.wish.as_ref().is_some_and(|wish| wish.place == place) {
            return;
        }
        self.wish = Some(Wish { place, tries: 0 });
        self.asked += 1;
    }

    /// What to ask to take the focus, and a number that changes with each time to ask.
    pub fn wanted(&self) -> (Option<Place>, u64) {
        let wish = self.wish.as_ref().filter(|_| !self.held);
        (wish.map(|wish| wish.place), self.asked)
    }

    /// How long to wait before `look`, once a control was asked and did or did not take the focus.
    pub fn answered(taken: bool) -> Duration {
        // A question that closes gives the focus back to what had it, after the page took it.
        Duration::from_millis(if taken { 300 } else { 50 })
    }

    pub fn look(&mut self) {
        if self.held {
            return;
        }
        let Some(wish) = &mut self.wish else { return };
        let at = self.at.as_ref().filter(|at| !at.away);
        if at.is_some_and(|at| at.control == Control::At(wish.place)) {
            (self.wish, self.returning) = (None, false);
        } else if !wish.waits() {
            wish.tries += 1;
            self.asked += 1;
        }
    }

    /// Takes whether a question is open, which keeps the focus until it closes.
    pub fn hold(&mut self, held: bool) {
        let closed = std::mem::replace(&mut self.held, held) && !held;
        if closed {
            self.returning = true;
            if let Some(wish) = &mut self.wish {
                wish.tries = 0;
                self.asked += 1;
            }
        }
    }

    /// `after_key` is whether the user's last input was a key and not the pointer.
    pub fn got(&mut self, id: &str, control: Control, by: By, after_key: bool) {
        let wished = self.wish.as_ref().map(|wish| Control::At(wish.place));
        let stays = self.at.as_ref().is_some_and(|at| at.placed && at.id == id);
        // Only a closing question takes the focus back from the control that was asked.
        let settled = !self.held && !self.returning && wished == Some(control);
        self.wish.take_if(|wish| settled || wish.waits());
        self.followed = true;
        self.at = Some(Holder {
            id: id.to_string(),
            control,
            ring: by == By::Keyboard || by == By::App && after_key,
            placed: stays || by == By::App || wished == Some(control),
            away: false,
        });
    }

    /// Call after `got`, and alone where the control that got it is none the window follows.
    pub fn anything_got(&mut self) {
        if !std::mem::take(&mut self.followed) {
            self.at = None;
            self.wish.take_if(|wish| wish.waits());
        }
        if self.wish.is_none() && !self.held {
            self.returning = false;
        }
    }

    pub fn lost(&mut self, id: &str) {
        if let Some(at) = self.at.as_mut().filter(|at| at.id == id) {
            at.away = true;
        }
    }

    pub fn ring(&self, id: &str) -> bool {
        let at = self.at.as_ref();
        at.is_some_and(|at| at.id == id && at.ring && !at.away)
    }

    /// Call once the page changes in place.
    pub fn changed(&mut self, before: &Screen, now: &Screen, words: &Page) {
        if self.gone(before, now, words) {
            self.at = None;
            self.wish(first(now, words));
        } else if let Some(place) = self.moved(words) {
            self.wish(place);
        }
    }

    /// The library would pick another control when the one with the focus leaves the page.
    fn gone(&self, before: &Screen, now: &Screen, words: &Page) -> bool {
        let Some(at) = self.at.as_ref().filter(|_| self.wish.is_none()) else {
            return false;
        };
        match at.control {
            Control::At(Place::Link) => words.link.is_none(),
            _ => row_ids(before).contains(&at.id) && !row_ids(now).contains(&at.id),
        }
    }

    fn moved(&self, words: &Page) -> Option<Place> {
        let stopped = words.stopped.is_some();
        let (control, placed) = match (&self.wish, &self.at) {
            (Some(wish), _) => (Control::At(wish.place), true),
            (None, Some(at)) => (at.control, at.placed),
            (None, None) => return None,
        };
        let Control::At(place) = control else {
            return None;
        };
        let enabled = words.main.as_ref().map(|main| main.enabled);
        match (place, enabled) {
            (Place::Main, None) => Some(Place::Heading),
            (Place::Main, Some(false)) if words.back == Back::BesideMain => Some(Place::Back),
            (Place::Back, Some(true)) if placed => Some(Place::Main),
            (Place::Heading, Some(true)) if placed && stopped => Some(Place::Main),
            _ => None,
        }
    }
}

/// The id of the row on Home that offers an update.
pub const UPDATE_ROW: &str = "update";

/// The id of a board's row, from its serial, or a device's, from its address.
pub fn row_id(of: &impl Debug) -> String {
    format!("{of:?}")
}

/// The ids of the rows that can leave their page while it stays.
fn row_ids(screen: &Screen) -> Vec<String> {
    match screen {
        Screen::Boards(boards) => boards.iter().map(|board| row_id(&board.serial)).collect(),
        Screen::Home(home) => {
            let update = home.update.map(|_| UPDATE_ROW.to_string());
            let devices = home.rows.iter().map(|device| row_id(&device.addr));
            devices.chain(update).collect()
        }
        Screen::Pair(PairScreen {
            stage: PairStage::Looking { heard, .. },
            ..
        }) => heard.iter().map(|device| row_id(&device.addr)).collect(),
        _ => vec![],
    }
}

/// What takes the focus on a new page.
pub fn first(screen: &Screen, words: &Page) -> Place {
    let own = match screen {
        Screen::PlugIn => return Place::Link,
        Screen::Connection(_) => true,
        Screen::Boards(rows) => !rows.is_empty(),
        Screen::SetUp { boards, .. } => !page::board_choices(boards).is_empty(),
        Screen::TryIt { .. } => words.field.is_some(),
        Screen::Home(home) => !home.rows.is_empty(),
        Screen::Pair(pair) => {
            matches!(pair.stage, PairStage::Type { .. } | PairStage::Click { .. })
        }
        _ => false,
    };
    if own {
        Place::Own
    } else if words.main.as_ref().is_some_and(|main| main.enabled) {
        Place::Main
    } else if words.back == Back::BesideMain {
        Place::Back
    } else {
        Place::Heading
    }
}

/// What to announce, and from where, once `now` is shown after `before`. `words` are those of `now`.
pub fn news(before: &Screen, now: &Screen, words: &Page) -> Option<(Place, String)> {
    let (Screen::Pair(was), Screen::Pair(is)) = (before, now) else {
        return None;
    };
    // A page that opens is read out by the control that takes the focus.
    if was.stage == is.stage || page::identity(before) != page::identity(now) {
        return None;
    }
    match &is.stage {
        PairStage::Stopped { .. } if !matches!(was.stage, PairStage::Stopped { .. }) => {
            Some((Place::Main, page::aloud(words)))
        }
        PairStage::Click { right, done } => Some((Place::Own, text::click_aloud(right, *done))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use diagclient::protocol::Protocol;

    use super::*;
    use crate::model::{HomeScreen, Stopped};
    use crate::page::{System, page};
    use crate::testing::{drawing_named, drawings};

    fn screen(name: &str) -> Screen {
        drawing_named(name).unwrap().screens.pop().unwrap()
    }

    fn change(focus: &mut Focus, before: &Screen, now: &Screen) {
        assert_eq!(page::identity(before), page::identity(now));
        focus.changed(before, now, &page(now, System::Windows));
    }

    fn changed(focus: &mut Focus, name: &str) {
        change(focus, &screen(name), &screen(name));
    }

    fn got(focus: &mut Focus, place: Place) {
        focus.got("it", Control::At(place), By::Unknown, false);
        focus.anything_got();
    }

    fn user_goes_to(focus: &mut Focus, id: &str, control: Control) {
        focus.got(id, control, By::Unknown, true);
        focus.anything_got();
    }

    fn opened(place: Place) -> Focus {
        let mut focus = Focus::default();
        focus.open(place);
        got(&mut focus, place);
        focus.look();
        assert_eq!(focus.wanted().0, None);
        focus
    }

    fn moves_to(mut focus: Focus, name: &str) -> Option<Place> {
        changed(&mut focus, name);
        focus.wanted().0
    }

    fn other_window_and_back(focus: &mut Focus, place: Place) {
        focus.lost("it");
        got(focus, place);
    }

    #[test]
    fn a_new_page_gives_the_focus_to_what_the_user_does_first() {
        let own = |name: &str| {
            let starts = ["connection-", "pair-code", "pair-clicks", "boards"];
            let homes = name.starts_with("home-") && !name.starts_with("home-empty");
            let asks = ["update", "update-convert", "set-up-which", "set-up-chosen"];
            starts.iter().any(|start| name.starts_with(start))
                || homes
                || asks.contains(&name)
                || name.starts_with("try-") && !name.starts_with("try-mouse")
        };
        let heading = |name: &str| {
            let starts = [
                "starting",
                "not-found",
                "writing-",
                "switching-",
                "pair-opening-",
                "pair-looking-",
                "pair-found",
                "pair-connecting-",
                "cant-list",
            ];
            starts.iter().any(|start| name.starts_with(start))
        };
        let back = [
            "failed-update-unplugged",
            "failed-setup-not-back",
            "switch-failed-missing",
            "switch-unanswered-missing",
            "switch-refused-missing",
        ];
        for mut drawing in drawings() {
            let name = drawing.name.as_str();
            let expected = if name == "plug-in" {
                Place::Link
            } else if own(name) {
                Place::Own
            } else if heading(name) {
                Place::Heading
            } else if back.contains(&name) {
                Place::Back
            } else {
                Place::Main
            };
            let screen = drawing.screens.pop().unwrap();
            let words = page(&screen, System::Windows);
            assert_eq!(first(&screen, &words), expected, "{name}");
        }
    }

    #[test]
    fn a_control_is_asked_again_until_it_has_the_focus() {
        let mut focus = Focus::default();
        focus.open(Place::Main);
        let (_, asked) = focus.wanted();
        focus.look();
        assert_eq!(focus.wanted(), (Some(Place::Main), asked + 1));
        got(&mut focus, Place::Main);
        focus.look();
        assert_eq!(focus.wanted(), (None, asked + 1));
    }

    #[test]
    fn a_control_the_user_leaves_at_once_is_not_asked_again() {
        let mut focus = Focus::default();
        focus.open(Place::Main);
        got(&mut focus, Place::Main);
        user_goes_to(&mut focus, "other", Control::Other);
        focus.look();
        assert_eq!(focus.wanted().0, None);

        let mut focus = opened(Place::Own);
        focus.hold(true);
        focus.lost("it");
        focus.hold(false);
        got(&mut focus, Place::Own);
        focus.open(Place::Main);
        got(&mut focus, Place::Main);
        user_goes_to(&mut focus, "other", Control::Other);
        focus.look();
        assert_eq!(focus.wanted().0, None);
    }

    #[test]
    fn a_control_that_never_takes_the_focus_is_not_asked_for_ever() {
        let mut focus = Focus::default();
        focus.open(Place::Main);
        for _ in 0..100 {
            focus.look();
        }
        let (_, asked) = focus.wanted();
        focus.look();
        assert_eq!(focus.wanted().1, asked);
    }

    #[test]
    fn a_control_that_loses_the_focus_to_a_closing_question_is_asked_again() {
        let mut focus = Focus::default();
        focus.hold(true);
        focus.open(Place::Heading);
        focus.hold(false);
        let (_, asked) = focus.wanted();
        got(&mut focus, Place::Heading);
        focus.lost("it");
        focus.look();
        assert_eq!(focus.wanted(), (Some(Place::Heading), asked + 1));
    }

    #[test]
    fn back_takes_the_focus_while_try_again_is_off_and_returns_it() {
        let mut focus = opened(Place::Main);
        changed(&mut focus, "failed-update-unplugged");
        assert_eq!(focus.wanted().0, Some(Place::Back));
        got(&mut focus, Place::Back);
        focus.look();
        assert_eq!(
            moves_to(focus, "failed-update-broke-off"),
            Some(Place::Main)
        );
    }

    #[test]
    fn a_back_button_the_user_went_to_keeps_the_focus() {
        let mut focus = opened(Place::Main);
        user_goes_to(&mut focus, "back", Control::At(Place::Back));
        assert_eq!(moves_to(focus, "failed-update-broke-off"), None);
    }

    #[test]
    fn a_stop_moves_the_focus_to_the_button_that_goes_on() {
        let stopped = "pair-failed-bluetooth";
        assert_eq!(moves_to(opened(Place::Heading), stopped), Some(Place::Main));
        let mut focus = opened(Place::Heading);
        user_goes_to(&mut focus, "link", Control::Other);
        assert_eq!(moves_to(focus, stopped), None);
        let listens = "pair-looking-bluetooth";
        assert_eq!(moves_to(opened(Place::Heading), listens), None);
        assert_eq!(moves_to(opened(Place::Main), listens), Some(Place::Heading));
    }

    fn home(name: &str) -> HomeScreen {
        match screen(name) {
            Screen::Home(home) => home,
            _ => panic!("{name} is not Home"),
        }
    }

    fn focus_from(id: &str, control: Control, before: &Screen, now: &Screen) -> Option<Place> {
        let mut focus = opened(Place::Heading);
        user_goes_to(&mut focus, id, control);
        change(&mut focus, before, now);
        focus.wanted().0
    }

    #[test]
    fn a_forgotten_device_gives_the_focus_to_the_page_s_first_control() {
        let before = home("home-three");
        let without = |at: usize| {
            let mut now = before.clone();
            now.rows.remove(at);
            Screen::Home(now)
        };
        let shown = Screen::Home(before.clone());
        for (at, control) in [(0, Control::At(Place::Own)), (1, Control::Other)] {
            let id = row_id(&before.rows[at].addr);
            assert_eq!(
                focus_from(&id, control, &shown, &without(at)),
                Some(Place::Own),
                "{at}"
            );
            assert_eq!(focus_from(&id, control, &shown, &without(2)), None, "{at}");
        }
    }

    #[test]
    fn a_device_forgotten_behind_another_window_moves_the_focus_too() {
        let before = home("home-three");
        let mut now = before.clone();
        let gone = row_id(&now.rows.remove(1).addr);
        let mut focus = opened(Place::Own);
        user_goes_to(&mut focus, &gone, Control::Other);
        focus.lost(&gone);
        change(&mut focus, &Screen::Home(before), &Screen::Home(now));
        assert_eq!(focus.wanted().0, Some(Place::Own));
    }

    #[test]
    fn an_update_no_longer_offered_gives_up_the_focus() {
        let before = home("home-update");
        let now = HomeScreen {
            update: None,
            ..before.clone()
        };
        let (before, now) = (Screen::Home(before), Screen::Home(now));
        let update = |now| focus_from(UPDATE_ROW, Control::Other, &before, now);
        assert_eq!(update(&now), Some(Place::Own));
        assert_eq!(update(&before), None);
    }

    #[test]
    fn a_board_unplugged_from_the_list_gives_up_the_focus() {
        let Screen::Boards(before) = screen("boards-many") else {
            panic!("no boards");
        };
        let mut now = before.clone();
        let id = row_id(&now.remove(1).serial);
        let (before, now) = (Screen::Boards(before), Screen::Boards(now));
        assert_eq!(
            focus_from(&id, Control::Other, &before, &now),
            Some(Place::Own)
        );
    }

    #[test]
    fn a_device_no_longer_heard_gives_up_the_focus() {
        let found = screen("pair-found");
        let Screen::Pair(PairScreen {
            stage: PairStage::Looking { heard, .. },
            ..
        }) = &found
        else {
            panic!("no device heard");
        };
        let goes = |now: &Screen| focus_from(&row_id(&heard[0].addr), Control::Other, &found, now);
        assert_eq!(goes(&screen("pair-ran-out-bluetooth")), Some(Place::Main));
        assert_eq!(
            goes(&screen("pair-looking-bluetooth")),
            Some(Place::Heading)
        );
        assert_eq!(goes(&found), None);
    }

    #[test]
    fn a_link_that_goes_gives_up_the_focus() {
        let (looking, full) = (
            screen("pair-looking-bluetooth"),
            screen("pair-full-bluetooth"),
        );
        let link = Control::At(Place::Link);
        assert_eq!(focus_from("link", link, &looking, &full), Some(Place::Main));
        assert_eq!(focus_from("link", link, &looking, &looking), None);
    }

    #[test]
    fn another_window_takes_the_focus_only_for_a_while() {
        let stopped = "pair-failed-bluetooth";
        let mut focus = opened(Place::Heading);
        focus.lost("it");
        assert_eq!(moves_to(focus, stopped), Some(Place::Main));

        let mut focus = opened(Place::Heading);
        other_window_and_back(&mut focus, Place::Heading);
        assert_eq!(moves_to(focus, stopped), Some(Place::Main));

        let mut focus = opened(Place::Back);
        other_window_and_back(&mut focus, Place::Back);
        assert_eq!(
            moves_to(focus, "failed-update-broke-off"),
            Some(Place::Main)
        );
    }

    #[test]
    fn a_control_asked_behind_another_window_is_still_where_the_app_put_the_focus() {
        let mut focus = opened(Place::Main);
        focus.lost("it");
        changed(&mut focus, "failed-update-unplugged");
        for _ in 0..100 {
            focus.look();
        }
        got(&mut focus, Place::Back);
        assert_eq!(
            moves_to(focus, "failed-update-broke-off"),
            Some(Place::Main)
        );
    }

    #[test]
    fn a_page_opened_behind_another_window_moves_the_focus_as_one_in_front() {
        let behind = |place| {
            let mut focus = Focus::default();
            focus.open(place);
            for _ in 0..100 {
                focus.look();
            }
            focus
        };
        assert_eq!(
            moves_to(behind(Place::Heading), "pair-failed-bluetooth"),
            Some(Place::Main)
        );
        let mut focus = behind(Place::Main);
        changed(&mut focus, "failed-update-unplugged");
        assert_eq!(focus.wanted().0, Some(Place::Back));
        got(&mut focus, Place::Back);
        assert_eq!(
            moves_to(focus, "failed-update-broke-off"),
            Some(Place::Main)
        );
    }

    #[test]
    fn a_change_taken_back_behind_another_window_moves_nothing() {
        let mut focus = opened(Place::Main);
        focus.lost("it");
        changed(&mut focus, "failed-update-unplugged");
        assert_eq!(
            moves_to(focus, "failed-update-broke-off"),
            Some(Place::Main)
        );
    }

    #[test]
    fn a_question_keeps_the_focus_until_it_closes() {
        let mut focus = Focus::default();
        focus.open(Place::Own);
        focus.hold(true);
        let (_, asked) = focus.wanted();
        focus.look();
        assert_eq!(focus.wanted(), (None, asked));
        focus.hold(false);
        assert_eq!(focus.wanted(), (Some(Place::Own), asked + 1));

        let mut focus = opened(Place::Own);
        focus.hold(true);
        focus.hold(false);
        assert_eq!(focus.wanted().0, None);
    }

    #[test]
    fn a_control_the_window_does_not_follow_takes_the_focus_for_good() {
        let mut focus = opened(Place::Heading);
        focus.lost("it");
        focus.anything_got();
        assert_eq!(moves_to(focus, "pair-failed-bluetooth"), None);
    }

    fn pair(stage: PairStage) -> Screen {
        Screen::Pair(PairScreen {
            protocol: Protocol::Bluetooth,
            stage,
        })
    }

    fn looking(left: u64) -> Screen {
        pair(PairStage::Looking {
            left: Duration::from_secs(left),
            whole: Duration::from_secs(60),
            heard: vec![],
            sole: None,
        })
    }

    fn stopped(why: Stopped) -> Screen {
        pair(PairStage::Stopped { why })
    }

    fn announced<const N: usize>(screens: [Screen; N]) -> Vec<(Place, String)> {
        let news = |pair: &[Screen]| {
            let words = page(&pair[1], System::Windows);
            news(&pair[0], &pair[1], &words)
        };
        screens.windows(2).filter_map(news).collect()
    }

    #[test]
    fn each_stop_of_a_pairing_is_announced_once_and_no_countdown_is() {
        let ran_out = "The time ran out Try again and follow the steps.";
        let failed = "That didn’t work Keep the device close to the dongle and try again.";
        let screens = [
            looking(2),
            looking(1),
            stopped(Stopped::TimeRanOut),
            stopped(Stopped::TimeRanOut),
            stopped(Stopped::ListFull),
            pair(PairStage::Opening),
            looking(60),
            stopped(Stopped::Failed),
        ];
        assert_eq!(
            announced(screens),
            [(Place::Main, ran_out.into()), (Place::Main, failed.into())]
        );
    }

    #[test]
    fn each_right_and_each_wrong_click_is_announced() {
        let click = |done| {
            let right = vec![true, false, false];
            pair(PairStage::Click { right, done })
        };
        assert_eq!(
            announced([click(0), click(1), click(1), click(2), click(0)]),
            [
                "Now the left button. 2 clicks left, then both buttons together.",
                "Now the left button. 1 click left, then both buttons together.",
                "Now the right button. 3 clicks left, then both buttons together.",
            ]
            .map(|said| (Place::Own, said.to_string()))
        );
    }

    #[test]
    fn a_page_that_just_opened_announces_nothing() {
        let connecting = pair(PairStage::Connecting {
            name: None,
            start_again: false,
        });
        let click = |right| {
            let right = vec![right];
            pair(PairStage::Click { right, done: 0 })
        };
        let screens = [
            connecting,
            stopped(Stopped::Failed),
            click(true),
            click(false),
        ];
        assert_eq!(announced(screens), []);
    }

    #[test]
    fn the_ring_shows_where_the_user_works_with_keys() {
        let ring = |by, after_key| {
            let mut focus = Focus::default();
            focus.got("code", Control::At(Place::Own), by, after_key);
            focus.anything_got();
            assert!(!focus.ring("heading"));
            focus.ring("code")
        };
        assert!(ring(By::Keyboard, true));
        assert!(ring(By::App, true));
        assert!(!ring(By::App, false));
        assert!(!ring(By::Unknown, true));
        let mut focus = Focus::default();
        focus.got("code", Control::At(Place::Own), By::Keyboard, true);
        focus.lost("code");
        assert!(!focus.ring("code"));
    }
}
