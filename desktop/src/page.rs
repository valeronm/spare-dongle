//! What each screen says and what can be pressed on it, free of any toolkit.

use std::borrow::Cow;
use std::mem::discriminant;
use std::time::Duration;

use diagclient::protocol::{DeviceKind, HeardDevice, PRO_MICRO, Protocol, SUPER52840, ZephyrBoard};
use spare_dongle_host::board::{also_sold_as, display_name};

use crate::model::{
    AccessFailure, Action, BoardRow, BoardState, ConnectionScreen, Dialog, HomeScreen, PairScreen,
    PairStage, Screen, Stopped, Trouble, WriteFailure,
};
use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Linux,
    Windows,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The window's title while it shows.
    pub title: &'static str,
    /// Above the heading.
    pub picture: Option<Picture>,
    pub heading: Option<String>,
    /// In reading order.
    pub texts: Vec<String>,
    pub steps: Vec<&'static str>,
    /// Each with what explains it.
    pub facts: Vec<(&'static str, &'static str)>,
    pub main: Option<Press>,
    pub links: Vec<Press>,
    /// Smaller text under the main button.
    pub note: Option<&'static str>,
    pub folded: Option<Folded>,
    /// Stays at the top while the page scrolls.
    pub banner: Option<&'static str>,
    pub waiting: Option<String>,
    /// Once a pairing stopped, what happened and what to do, in place of the time left.
    pub stopped: Option<[&'static str; 2]>,
    /// Its own buttons lead away from it, so the window shows no Back at the top.
    pub own_back: bool,
    /// It offers to add a device at the top.
    pub adds: bool,
    /// The error's own text, for "Show details".
    pub details: Option<String>,
    /// The window can be closed while it shows.
    pub closes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    Dongle,
    Warning,
    Paired,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    pub label: Cow<'static, str>,
    pub does: Does,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    Act(Action),
    Close,
    /// A page on the web.
    Open(&'static str),
    Copy(String),
}

/// A command under a link that shows and hides it.
#[derive(Clone, Debug, PartialEq)]
pub struct Folded {
    pub show: &'static str,
    pub hide: &'static str,
    pub text: &'static str,
    pub command: String,
    pub note: &'static str,
}

/// Asked over Home.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub heading: String,
    pub body: String,
    pub confirm: &'static str,
    pub action: Action,
    pub destructive: bool,
    /// The error's own text, for "Show details".
    pub details: Option<String>,
}

impl Question {
    pub fn cancel_is_default(&self) -> bool {
        self.destructive
    }
}

/// The title of the pages that have none of their own.
pub const APP: &str = "SpareDongle";

pub const BACK: &str = "Back";
pub const ADD_DEVICE: &str = "Add Device";
pub const CANCEL: &str = "Cancel";
pub const PAIR: &str = "Pair";
pub const COPY: &str = "Copy";
pub const COPIED: &str = "Copied";
pub const COPY_DETAILS: &str = "Copy Details";
pub const SHOW_DETAILS: &str = "Show details";
pub const HIDE_DETAILS: &str = "Hide details";
/// The label of the field a paired keyboard is tried in.
pub const TYPE_HERE: &str = "Type here";
/// Before the key that ends a code.
pub const THEN_PRESS: &str = "Then press";
pub const ENTER: &str = "enter";
pub const DEVICES: &str = "Devices";
pub const DONGLE: &str = "Dongle";
pub const CONNECTION: &str = "Connection";
pub const FORGET_ITEM: &str = "Forget…";

pub const UPDATE_AVAILABLE: &str = "Update available";
pub const OFFER_UPDATE: Press = Press {
    label: Cow::Borrowed(UPDATE),
    does: Does::Act(Action::AskUpdate),
    enabled: true,
};

const SET_UP: &str = "Set Up";
const UPDATE: &str = "Update";
const TRY_AGAIN: &str = "Try Again";
const ASK_UPDATE: &str = "Update the dongle?";
const KEEP_PLUGGED_IN: &str = "Keep it plugged in until this is done. Unplugging it earlier can \
     leave it unusable.";
const ALLOWED_GOES_ON: &str = "The app goes on by itself once it is allowed.";
const HOLD_KEYS: &str = "Hold these keys for 3 seconds:";
const GETTING_DONGLE_READY: &str = "Getting the dongle ready";
const MISTAKE: &str = "I made a mistake, start again";
const RELEASES: &str = "https://github.com/valeronm/spare-dongle/releases/latest";

/// In the order they are offered.
pub const OFFERED: [Protocol; 3] = [Protocol::Bluetooth, Protocol::Unifying, Protocol::Nuphy];

pub fn suits(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Bluetooth => "Keyboards and mice from any maker, up to four connected at once",
        Protocol::Unifying => "Logitech devices with the orange Unifying logo, up to six",
        Protocol::Nuphy => "One NuPhy keyboard with QMK, such as the Air75 V2",
    }
}

impl Press {
    fn new(label: impl Into<Cow<'static, str>>, does: Does) -> Press {
        Press {
            label: label.into(),
            does,
            enabled: true,
        }
    }

    fn act(label: impl Into<Cow<'static, str>>, action: Action) -> Press {
        Press::new(label, Does::Act(action))
    }

    pub fn leads_back(&self) -> bool {
        self.does == Does::Act(Action::Back)
    }
}

impl Page {
    fn bare(title: &'static str) -> Page {
        Page {
            title,
            picture: None,
            heading: None,
            texts: Vec::new(),
            steps: Vec::new(),
            facts: Vec::new(),
            main: None,
            links: Vec::new(),
            note: None,
            folded: None,
            banner: None,
            waiting: None,
            stopped: None,
            own_back: false,
            adds: false,
            details: None,
            closes: true,
        }
    }

    fn new(title: &'static str, heading: impl Into<String>) -> Page {
        Page {
            heading: Some(heading.into()),
            ..Page::bare(title)
        }
    }

    fn text(mut self, text: impl Into<String>) -> Page {
        self.texts.push(text.into());
        self
    }

    fn main(mut self, press: Press) -> Page {
        self.main = Some(press);
        self
    }

    fn link(mut self, label: impl Into<Cow<'static, str>>, action: Action) -> Page {
        self.links.push(Press::act(label, action));
        self
    }

    fn waiting(mut self, waiting: impl Into<String>) -> Page {
        self.waiting = Some(waiting.into());
        self
    }

    fn picture(mut self, picture: Picture) -> Page {
        self.picture = Some(picture);
        self
    }

    fn details(mut self, details: Option<&str>) -> Page {
        self.details = details.map(str::to_string);
        self
    }

    fn retry(mut self, present: bool) -> Page {
        self.picture = Some(Picture::Warning);
        self.own_back = true;
        let try_again = Press {
            enabled: present,
            ..Press::act(TRY_AGAIN, Action::TryAgain)
        };
        self.main(try_again).link(BACK, Action::Back)
    }
}

pub fn page(screen: &Screen, system: System) -> Page {
    match screen {
        Screen::PlugIn => Page::new(APP, "Plug in your dongle")
            .picture(Picture::Dongle)
            .text("A new board or one that already runs SpareDongle.")
            .link("My board is plugged in but not found", Action::OpenHelp),
        Screen::NotFoundHelp => Page {
            steps: vec![
                "Use another cable. Some only charge.",
                "Plug it straight into the computer, not through a hub.",
                "On a Super52840, press the reset button twice quickly. On a Pro Micro, also sold \
                 as SuperMini, connect the RST and GND pins twice quickly. A HOLYIOT has neither, \
                 so skip this step.",
            ],
            ..Page::new("Not Found", "Try these in order").waiting("Looking for the board")
        },
        Screen::Boards(_) => {
            Page::new(APP, "Choose a board").text("Pick the one you want to use or set up.")
        }
        Screen::Access { installing, failed } => match system {
            System::Linux => access(*installing, failed.as_ref()),
            // Windows allows access by itself, so it never shows this.
            System::Windows => cant_use(system, None),
        },
        Screen::SetUp {
            boards,
            chosen,
            convert,
        } => set_up(boards, chosen.is_some(), *convert),
        Screen::AskUpdate { convert } => Page::new(UPDATE, ASK_UPDATE)
            .text("It runs a SpareDongle that is too old for this app.")
            .text(update_warning(*convert))
            .main(Press::act(UPDATE, Action::Update)),
        Screen::Writing { setup, convert, .. } => {
            let (title, heading) = if *setup {
                (SET_UP, "Setting up the board")
            } else {
                (UPDATE, "Updating the dongle")
            };
            let page = Page::new(title, heading).text(if *convert {
                "Leave it plugged in, and don’t plug in another board until this is done."
            } else {
                "Leave it plugged in."
            });
            Page {
                closes: false,
                ..page
            }
        }
        Screen::Ended { writing } => Page::new(APP, "The app stopped working")
            .picture(Picture::Warning)
            .text(if *writing {
                "The board may not be finished. Leave it plugged in, close this window and open \
                 SpareDongle again to finish it."
            } else {
                "Close this window and open SpareDongle again."
            })
            .main(Press::new("Close", Does::Close)),
        Screen::WriteFailed {
            setup,
            failure,
            present,
        } => write_failed(*setup, failure, *present),
        Screen::UpdateApp => update_app(system),
        Screen::CantUse { details } => cant_use(system, Some(details)),
        Screen::CantList { details } => Page::new(APP, "Can’t look for boards")
            .picture(Picture::Warning)
            .text(
                "Your computer doesn’t let the app see what is plugged in. The app keeps trying \
                 and goes on by itself. If this page stays, restart the computer.",
            )
            .details(Some(details)),
        Screen::Starting => Page::new(APP, "Getting ready")
            .text("This takes a few seconds.")
            .waiting("Looking for the dongle"),
        Screen::Connection(screen) => connection(screen),
        Screen::Switching { to } => Page::new(CONNECTION, "Changing the connection")
            .text(format!(
                "The dongle restarts to use {}. Leave it plugged in.",
                text::connection_word(*to)
            ))
            .waiting("Waiting for the dongle"),
        Screen::SwitchFailed {
            to,
            trouble,
            present,
        } => {
            let refused = trouble.as_ref().is_some_and(Trouble::refused);
            let (heading, todo) = text::switch_failed(*to, refused, *present);
            Page::new(CONNECTION, heading)
                .text(todo)
                .retry(*present)
                .details(trouble.as_ref().and_then(Trouble::details))
        }
        Screen::Pair(screen) => pair(screen),
        Screen::PairHelp(protocol) => pair_help(*protocol),
        Screen::TryIt {
            name,
            kind,
            another,
        } => try_it(name.as_deref(), *kind, *another),
        Screen::Home(screen) => home(screen),
    }
}

/// Equal for two screens that are one page with other data in it, which keeps its focus and its
/// scrolling.
pub fn identity(screen: &Screen) -> String {
    let another = match screen {
        Screen::PlugIn
        | Screen::NotFoundHelp
        | Screen::Boards(_)
        | Screen::UpdateApp
        | Screen::CantUse { .. }
        | Screen::CantList { .. }
        | Screen::Starting => String::new(),
        Screen::Access { installing, failed } => {
            format!("{installing} {:?}", failed.as_ref().map(discriminant))
        }
        Screen::SetUp {
            boards, convert, ..
        } => format!("{boards:?} {convert}"),
        Screen::AskUpdate { convert } => convert.to_string(),
        Screen::Writing { setup, convert, .. } => format!("{setup} {convert}"),
        Screen::Ended { writing } => writing.to_string(),
        Screen::WriteFailed { setup, failure, .. } => {
            format!("{setup} {:?}", discriminant(failure))
        }
        Screen::Connection(screen) => screen.first.to_string(),
        Screen::Switching { to } | Screen::SwitchFailed { to, .. } => format!("{to:?}"),
        Screen::Pair(PairScreen { protocol, stage }) => {
            let stage = match stage {
                PairStage::Opening | PairStage::Looking { .. } | PairStage::Stopped { .. } => {
                    "listening".into()
                }
                PairStage::Replaces { keyboard } => format!("replaces {keyboard}"),
                PairStage::Connecting { .. } => "connecting".into(),
                PairStage::Type { digits, .. } => format!("type {digits}"),
                PairStage::Click { right, .. } => format!("click {right:?}"),
            };
            format!("{protocol:?} {stage}")
        }
        Screen::PairHelp(protocol) => format!("{protocol:?}"),
        Screen::TryIt { kind, another, .. } => format!("{kind:?} {another}"),
        Screen::Home(screen) => screen.rows.is_empty().to_string(),
    };
    format!("{:?} {another}", discriminant(screen))
}

fn access(installing: bool, failed: Option<&AccessFailure>) -> Page {
    const ALLOW: &str = "Allow access to the dongle";
    let page = |heading| Page::new(APP, heading);
    if installing {
        return page("Enter your password")
            .text(
                "Your computer asks for it in a window of its own. If you don’t see that window, \
                 look behind this one.",
            )
            .waiting("Waiting for the password window");
    }
    let try_again = || Press::act(TRY_AGAIN, Action::TryAgain);
    match failed {
        None => Page {
            note: Some("You will be asked for your password."),
            ..page(ALLOW)
                .text(
                    "Your computer blocks apps from using new USB devices. Allow it once and \
                     SpareDongle can set up and update the dongle.",
                )
                .main(Press::act("Allow…", Action::AllowAccess))
        },
        Some(AccessFailure::Refused) => Page {
            folded: Some(Folded {
                show: "Use a terminal instead",
                hide: "Hide the command",
                text: "Paste this command into a terminal and press Enter. It asks for your \
                       password.",
                command: text::access_command(),
                note: ALLOWED_GOES_ON,
            }),
            ..page("Access was not allowed")
                .text(
                    "The app can’t reach the dongle without it. If you don’t know the password, \
                     ask the person who manages this computer.",
                )
                .main(try_again())
        },
        Some(AccessFailure::NoPkexec) => Page {
            note: Some(ALLOWED_GOES_ON),
            ..page(ALLOW)
                .text(
                    "Your computer blocks apps from using new USB devices. To allow it once, \
                     paste this command into a terminal and press Enter. It asks for your \
                     password.",
                )
                .main(Press::new(COPY, Does::Copy(text::access_command())))
        },
        Some(AccessFailure::Failed { details }) => page("Access could not be allowed")
            .picture(Picture::Warning)
            .text(
                "Something went wrong on your computer. Try again, and if it keeps failing, ask \
                 the person who manages this computer.",
            )
            .main(try_again())
            .details(Some(details)),
    }
}

fn download() -> Press {
    Press::new("Download", Does::Open(RELEASES))
}

fn copy_update() -> Press {
    Press::new(COPY, Does::Copy(text::UPDATE_APP_COMMAND.into()))
}

fn update_app(system: System) -> Page {
    let page = Page::new(APP, "Update the app");
    match system {
        System::Linux => Page {
            note: Some("Then close this window and open SpareDongle again."),
            ..page
                .text(
                    "This dongle runs a newer SpareDongle than this app can use. Paste this \
                     command into a terminal and press Enter.",
                )
                .main(copy_update())
        },
        System::Windows => page
            .text(
                "This dongle runs a newer SpareDongle than this app can use. Download the new \
                 version, close this window and open the new one.",
            )
            .main(download()),
    }
}

fn cant_use(system: System, details: Option<&str>) -> Page {
    let page = Page::new(APP, "Can’t use this board").details(details);
    match system {
        System::Linux => page
            .text(
                "Unplug it and plug it back in. If that doesn’t help, update the app: paste this \
                 command into a terminal and press Enter, then close this window and open \
                 SpareDongle again.",
            )
            .main(copy_update()),
        System::Windows => page
            .text(
                "Unplug it and plug it back in. If that doesn’t help, update the app: download \
                 the new version, close this window and open the new one.",
            )
            .main(download()),
    }
}

fn set_up(boards: &[ZephyrBoard], chosen: bool, convert: bool) -> Page {
    let mut page = match boards {
        [only] => Page::new(SET_UP, format!("Set up your {}", display_name(only)))
            .text("This puts SpareDongle on it, so your keyboard and mouse can use it."),
        _ => Page::new(SET_UP, "Which board is it?").text("Compare yours with the photos."),
    };
    if convert {
        page = page.text(KEEP_PLUGGED_IN);
    }
    page.main(Press {
        enabled: chosen,
        ..Press::act(SET_UP, Action::SetUp)
    })
}

fn update_warning(convert: bool) -> String {
    const STOPS: &str = "Your keyboard and mouse stop working while it updates";
    if convert {
        format!("{STOPS}, and you may have to pair them again. {KEEP_PLUGGED_IN}")
    } else {
        format!("{STOPS}, then reconnect by themselves. Leave the dongle plugged in.")
    }
}

fn write_failed(setup: bool, failure: &WriteFailure, present: bool) -> Page {
    let (title, heading) = match (setup, failure) {
        (true, WriteFailure::BrokeOff { .. }) => (SET_UP, "The setup didn’t finish"),
        (false, WriteFailure::BrokeOff { .. }) => (UPDATE, "The update didn’t finish"),
        (true, WriteFailure::Unchanged { .. }) => (SET_UP, "The setup didn’t work"),
        (false, WriteFailure::Unchanged { .. }) => (UPDATE, "The update didn’t work"),
        (true, WriteFailure::NotBack) => (SET_UP, "The board didn’t come back"),
        (false, WriteFailure::NotBack) => (UPDATE, "The dongle didn’t come back"),
    };
    let details = match failure {
        WriteFailure::Unchanged { details } | WriteFailure::BrokeOff { details } => Some(details),
        WriteFailure::NotBack => None,
    };
    let mut page = Page::new(title, heading)
        .text(failed_text(setup, failure, present))
        .retry(present)
        .details(details.map(String::as_str));
    if *failure == WriteFailure::NotBack {
        let about = Press::new("About the boards", Does::Open(text::BOARDS_PAGE));
        page.links.push(about);
    }
    page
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

fn connection(screen: &ConnectionScreen) -> Page {
    if screen.first {
        return Page::new(SET_UP, "How will your devices connect?")
            .text("The dongle uses one connection at a time. You can change it later.")
            .main(Press::act("Continue", Action::Continue));
    }
    let keeps = screen.chosen == screen.running;
    let verb = if keeps { "Keep" } else { "Switch to" };
    let label = format!("{verb} {}", text::connection_word(screen.chosen));
    let mut page = Page::bare(CONNECTION).main(Press::act(label, Action::ConfirmSwitch));
    page.texts
        .extend(text::stops(&screen.stops, screen.running));
    page
}

fn pair(screen: &PairScreen) -> Page {
    let protocol = screen.protocol;
    match &screen.stage {
        PairStage::Replaces { keyboard } => Page::new(PAIR, format!("Replace {keyboard}?"))
            .text(format!(
                "The dongle holds one NuPhy keyboard, so the one you pair now takes its place. \
                 Switch {keyboard} off first, unless you are pairing it again."
            ))
            .main(Press::act("Continue", Action::Continue)),
        PairStage::Opening => listening(protocol).waiting(GETTING_DONGLE_READY),
        PairStage::Looking { left, .. } => {
            let what = match protocol {
                Protocol::Bluetooth => "Listening",
                Protocol::Unifying => "Looking for it",
                Protocol::Nuphy => "Looking for the keyboard",
            };
            listening(protocol).waiting(format!("{what}, {} left", text::seconds(*left)))
        }
        PairStage::Stopped { why } => stopped(protocol, why),
        PairStage::Connecting { name, start_again } => {
            let heading = match (name, protocol) {
                (Some(name), _) => format!("Connecting to {name}"),
                (None, Protocol::Nuphy) => "Connecting to the keyboard".into(),
                (None, _) => "Connecting to the device".into(),
            };
            let page = Page::new(PAIR, heading).text("Keep it close to the dongle.");
            if *start_again {
                page.waiting("If it doesn’t answer, you can start again")
                    .link("Start again", Action::StartAgain)
            } else {
                page.waiting("This takes a few seconds")
            }
        }
        PairStage::Type { name, .. } => {
            let on = name.as_deref().unwrap_or("the keyboard");
            Page::new(PAIR, format!("Type this on {on}"))
                .text("Use the keyboard you are pairing.")
                .link(MISTAKE, Action::StartAgain)
        }
        PairStage::Click { .. } => Page::new(PAIR, "Click this pattern on the mouse")
            .text("It proves that this is your mouse.")
            .link(MISTAKE, Action::StartAgain),
    }
}

/// How to make a device ready to pair.
pub fn pairing_steps(protocol: Protocol) -> Vec<&'static str> {
    match protocol {
        Protocol::Bluetooth => vec![
            "If it can remember several computers, choose a free place on it.",
            "Put it in pairing mode. Its manual says how.",
        ],
        Protocol::Unifying => vec![
            "If it has Easy-Switch buttons, hold one until its light blinks fast.",
            "Switch the device off, then on again.",
        ],
        Protocol::Nuphy => vec![
            "Bring it close to the dongle.",
            "Switch it to 2.4G.",
            HOLD_KEYS,
        ],
    }
}

fn listening(protocol: Protocol) -> Page {
    let (heading, help) = match protocol {
        Protocol::Bluetooth => ("Pair your device", "My device isn’t listed"),
        Protocol::Unifying => ("Pair your Logitech device", "It doesn’t pair"),
        Protocol::Nuphy => ("Pair your NuPhy keyboard", "It doesn’t pair"),
    };
    Page {
        steps: pairing_steps(protocol),
        ..Page::new(PAIR, heading).link(help, Action::OpenHelp)
    }
}

fn stopped(protocol: Protocol, why: &Stopped) -> Page {
    let (what, todo) = match why {
        Stopped::TimeRanOut => ("The time ran out", "Try again and follow the steps."),
        Stopped::Failed => (
            "That didn’t work",
            "Keep the device close to the dongle and try again.",
        ),
        Stopped::ListFull => (
            "The dongle is full",
            "Go back and forget a device first, then add this one.",
        ),
        Stopped::Other(_) => ("The dongle can’t pair now", text::TRY_THEN_REPLUG),
    };
    let mut page = Page {
        stopped: Some([what, todo]),
        ..listening(protocol)
    };
    if let Stopped::Other(details) = why {
        page = page.details(Some(details));
    }
    if *why == Stopped::ListFull {
        page.steps.clear();
        page.links.clear();
        page.main(Press::act(BACK, Action::Back))
    } else {
        page.main(Press::act(TRY_AGAIN, Action::TryAgain))
    }
}

fn pair_help(protocol: Protocol) -> Page {
    let (title, heading, again) = match protocol {
        Protocol::Bluetooth => ("Not Listed", "Why it may be missing", "Listen Again"),
        Protocol::Unifying | Protocol::Nuphy => ("Doesn’t Pair", "Check these", TRY_AGAIN),
    };
    let facts = match protocol {
        Protocol::Bluetooth => vec![
            (
                "It is still connected elsewhere",
                "Turn off Bluetooth on the computer or phone it was used with.",
            ),
            (
                "Its pairing mode has ended",
                "Start it again on the device.",
            ),
            (
                "It uses the older kind of Bluetooth",
                "The dongle needs Bluetooth Low Energy, listed as BLE or Bluetooth 4.0 and later.",
            ),
        ],
        Protocol::Unifying => vec![
            (
                "It has the Unifying logo",
                "Or its manual lists Unifying. Devices with the Bolt logo pair over Bluetooth.",
            ),
            ("It has power", "Charge it or change its battery."),
            (
                "Its own receiver is unplugged",
                "Otherwise it may connect to that one.",
            ),
        ],
        Protocol::Nuphy => vec![
            ("The switch is on 2.4G", "Not on Bluetooth or on the cable."),
            (
                "It is right next to the dongle",
                "It pairs only from close by.",
            ),
            (
                "You held Fn and 4 for 3 seconds",
                "Press both and keep holding.",
            ),
        ],
    };
    let page = Page {
        facts,
        ..Page::new(title, heading).main(Press::act(again, Action::TryAgain))
    };
    if protocol == Protocol::Bluetooth {
        return page;
    }
    page.link("Use Bluetooth instead", Action::UseBluetooth)
}

fn try_it(name: Option<&str>, kind: DeviceKind, another: bool) -> Page {
    let it = name.unwrap_or("it");
    let (heading, todo) = match kind {
        DeviceKind::Keyboard => (
            "Keyboard paired",
            format!("Type something on {it} to check."),
        ),
        DeviceKind::Mouse => (
            "Mouse paired",
            format!("Move {it} and click Done with it to check."),
        ),
    };
    let mut page = Page::new(PAIR, heading)
        .picture(Picture::Paired)
        .text(todo)
        .main(Press::act("Done", Action::Done));
    page.own_back = true;
    if another {
        page = page.link("Add another device", Action::AddDevice);
    }
    page
}

fn home(screen: &HomeScreen) -> Page {
    let mut page = Page {
        adds: true,
        banner: screen
            .radio_failed
            .then_some("The dongle’s radio didn’t start. Unplug it and plug it back in."),
        ..Page::bare(APP)
    };
    if !screen.rows.is_empty() {
        return page;
    }
    let connection = format!("{CONNECTION}: {}", text::connection_name(screen.connection));
    page.heading = Some("No devices yet".into());
    page.text("Pair a keyboard or a mouse to use it with this dongle.")
        .main(Press::act(ADD_DEVICE, Action::AddDevice))
        .link(connection, Action::ChangeConnection)
}

pub fn question(screen: &Screen) -> Option<Question> {
    let Screen::Home(HomeScreen {
        dialog: Some(dialog),
        ..
    }) = screen
    else {
        return None;
    };
    Some(match dialog {
        Dialog::Update { convert } => Question {
            heading: ASK_UPDATE.into(),
            body: update_warning(*convert),
            confirm: UPDATE,
            action: Action::Update,
            destructive: false,
            details: None,
        },
        Dialog::Forget { name, trouble } => forget(name, trouble.as_ref()),
    })
}

fn forget(name: &str, trouble: Option<&Trouble>) -> Question {
    let action = Action::Forget;
    let Some(trouble) = trouble else {
        return Question {
            heading: format!("Forget {name}?"),
            body: "It stops working through the dongle until you pair it again.".into(),
            confirm: "Forget",
            action,
            destructive: true,
            details: None,
        };
    };
    let (heading, body) = text::forget_failed(name, trouble.refused());
    Question {
        heading,
        body,
        confirm: TRY_AGAIN,
        action,
        destructive: false,
        details: trouble.details().map(str::to_string),
    }
}

/// What a screen reader is told of the control that takes the focus.
pub fn aloud(page: &Page) -> String {
    if let Some(stopped) = &page.stopped {
        return stopped.join(" ");
    }
    let texts = page.texts.iter().map(String::as_str);
    let steps = page.steps.iter().map(|step| step_aloud(step));
    let facts = page.facts.iter().flat_map(|(what, why)| [*what, *why]);
    let said: Vec<&str> = page
        .heading
        .as_deref()
        .into_iter()
        .chain(texts)
        .chain(steps)
        .chain(facts)
        .collect();
    said.join(" ")
}

/// Under a board's name in the list of boards.
pub fn board_subtitle(board: &BoardRow) -> String {
    let state = match board.state {
        BoardState::Starting => "Getting ready",
        BoardState::Working => "Ready to use",
        BoardState::UpdateAvailable => UPDATE_AVAILABLE,
        BoardState::NeedsSetup => "Not set up yet",
        BoardState::NeedsAccess => "Needs your permission",
        BoardState::CantUse => "Can’t be used",
    };
    match &board.serial_end {
        Some(end) => format!("{state}, serial number ends in {end}"),
        None => state.into(),
    }
}

/// What tells a board apart, under its photo.
pub fn board_tells(board: &ZephyrBoard) -> String {
    let tell = if *board == PRO_MICRO {
        "No buttons."
    } else if *board == SUPER52840 {
        "Has a reset button."
    } else {
        ""
    };
    match also_sold_as(board) {
        Some(other) => format!("{tell} Also sold as {other}."),
        None => tell.to_string(),
    }
}

pub fn board_aloud(board: &ZephyrBoard) -> String {
    format!("{}. {}", display_name(board), board_tells(board))
}

/// Under a connection's name where one is chosen after setup.
pub fn connection_subtitle(screen: &ConnectionScreen, protocol: Protocol) -> String {
    if protocol == screen.running {
        text::in_use(screen.paired)
    } else {
        suits(protocol).into()
    }
}

/// How much of the dongle's listening is left, where that shows as a bar.
pub fn listening_bar(screen: &PairScreen) -> Option<f64> {
    match &screen.stage {
        PairStage::Looking { left, whole, .. } if screen.protocol != Protocol::Bluetooth => {
            let part = left.as_secs_f64() / whole.as_secs_f64().max(1.0);
            Some(part.min(1.0))
        }
        _ => None,
    }
}

/// Keys drawn under the last step, to be held together.
pub fn held_keys(protocol: Protocol) -> Option<[&'static str; 2]> {
    (protocol == Protocol::Nuphy).then_some(["Fn", "4"])
}

/// A step as it is read, which for the one with keys under it names them.
pub fn step_aloud(step: &'static str) -> &'static str {
    if step == HOLD_KEYS {
        "Hold Fn and 4 for 3 seconds."
    } else {
        step
    }
}

fn heard_kind(device: &HeardDevice) -> &'static str {
    match (&device.name, device.kind) {
        (None, _) => "Gives no name",
        (_, DeviceKind::Keyboard) => "Keyboard",
        (_, DeviceKind::Mouse) => "Mouse",
    }
}

/// `sole` is the time until the only device heard is picked by itself.
pub fn heard_subtitle(device: &HeardDevice, sole: Option<Duration>) -> String {
    let kind = heard_kind(device);
    match sole {
        Some(left) => format!("{kind}, pairs by itself in {}", text::seconds(left)),
        None => kind.into(),
    }
}

/// The button beside a heard device, for a screen reader. Without the countdown, which would be
/// read out as it changes.
pub fn heard_aloud(device: &HeardDevice) -> String {
    let name = text::device_name(device.name.as_deref(), device.kind);
    format!("{PAIR} {name}, {}", heard_kind(device))
}

pub fn device_menu(name: &str) -> String {
    format!("Menu of {name}")
}

/// The text of the row that offers an update.
pub fn update_row(convert: bool) -> &'static str {
    if convert {
        "You may have to pair your devices again"
    } else {
        "Keeps your paired devices"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::drawings;

    fn screens() -> impl Iterator<Item = (String, Screen)> {
        drawings().into_iter().flat_map(|drawing| {
            let name = drawing.name;
            drawing.screens.into_iter().map(move |s| (name.clone(), s))
        })
    }

    fn presses(page: &Page) -> impl Iterator<Item = &Press> {
        page.main.iter().chain(&page.links)
    }

    fn labels(page: &Page) -> (Option<&str>, Vec<&str>) {
        let main = page.main.as_ref().map(|press| &*press.label);
        (main, page.links.iter().map(|press| &*press.label).collect())
    }

    fn linux(screen: Screen) -> Page {
        page(&screen, System::Linux)
    }

    #[test]
    fn no_page_on_windows_needs_a_terminal() {
        for (name, screen) in screens() {
            let page = page(&screen, System::Windows);
            let more = [page.note, page.banner, page.waiting.as_deref()];
            let labels = presses(&page).map(|press| &*press.label);
            let said = more
                .into_iter()
                .flatten()
                .chain(labels)
                .fold(aloud(&page), |said, text| said + " " + text)
                .to_lowercase();
            for word in ["terminal", "sudo", "password", "command"] {
                assert!(!said.contains(word), "{name}: {said}");
            }
            assert!(page.folded.is_none(), "{name}");
            assert!(
                !presses(&page).any(|p| matches!(p.does, Does::Copy(_))),
                "{name}"
            );
        }
    }

    #[test]
    fn only_the_update_and_access_pages_differ_between_the_systems() {
        for (name, screen) in screens() {
            let differs = page(&screen, System::Linux) != page(&screen, System::Windows);
            let may = matches!(
                screen,
                Screen::UpdateApp | Screen::CantUse { .. } | Screen::Access { .. }
            );
            assert_eq!(differs, may, "{name}");
        }
    }

    #[test]
    fn windows_sends_the_user_to_download_the_new_app() {
        let download = Press {
            label: "Download".into(),
            does: Does::Open("https://github.com/valeronm/spare-dongle/releases/latest"),
            enabled: true,
        };
        let cant_use = Screen::CantUse {
            details: "no answer".into(),
        };
        let cant_use_text = "Unplug it and plug it back in. If that doesn’t help, update the app: \
                             download the new version, close this window and open the new one.";
        let cases = [
            (
                Screen::UpdateApp,
                "Update the app",
                "This dongle runs a newer SpareDongle than this app can use. Download the new \
                 version, close this window and open the new one.",
            ),
            (cant_use, "Can’t use this board", cant_use_text),
            (
                Screen::Access {
                    installing: true,
                    failed: None,
                },
                "Can’t use this board",
                cant_use_text,
            ),
        ];
        for (screen, heading, text) in cases {
            let page = page(&screen, System::Windows);
            assert_eq!(page.heading.as_deref(), Some(heading));
            assert_eq!(page.texts, [text]);
            assert_eq!(page.main, Some(download.clone()));
        }
    }

    #[test]
    fn linux_gives_a_command_to_copy() {
        let page = linux(Screen::UpdateApp);
        let main = page.main.unwrap();
        assert_eq!(main.label, "Copy");
        assert_eq!(main.does, Does::Copy(text::UPDATE_APP_COMMAND.into()));
        assert_eq!(
            page.note,
            Some("Then close this window and open SpareDongle again.")
        );
        let refused = linux(Screen::Access {
            installing: false,
            failed: Some(AccessFailure::Refused),
        });
        assert_eq!(labels(&refused), (Some("Try Again"), vec![]));
        let folded = refused.folded.unwrap();
        assert_eq!(folded.show, "Use a terminal instead");
        assert_eq!(folded.command, text::access_command());
    }

    fn home(dialog: Dialog) -> Screen {
        Screen::Home(HomeScreen {
            rows: vec![],
            connection: Protocol::Bluetooth,
            update: None,
            dialog: Some(dialog),
            radio_failed: false,
        })
    }

    #[test]
    fn forgetting_defaults_to_cancel_and_updating_to_update() {
        let asked = |dialog| {
            let question = question(&home(dialog)).unwrap();
            let cancels = question.cancel_is_default();
            (question.confirm, question.destructive, cancels, question)
        };
        let forget = |trouble| Dialog::Forget {
            name: "MX Keys".into(),
            trouble,
        };
        let (confirm, destructive, cancels, question) = asked(forget(None));
        assert_eq!((confirm, destructive, cancels), ("Forget", true, true));
        assert_eq!(question.heading, "Forget MX Keys?");
        assert_eq!(question.action, Action::Forget);
        assert_eq!(question.details, None);
        let trouble = Trouble::Refused("saving to flash failed".into());
        let (confirm, destructive, cancels, question) = asked(forget(Some(trouble)));
        assert_eq!((confirm, destructive, cancels), ("Try Again", false, false));
        assert_eq!(question.heading, "MX Keys was not forgotten");
        assert_eq!(question.details.as_deref(), Some("saving to flash failed"));
        let (confirm, destructive, cancels, question) = asked(Dialog::Update { convert: false });
        assert_eq!((confirm, destructive, cancels), ("Update", false, false));
        assert_eq!(question.heading, "Update the dongle?");
        assert_eq!(question.action, Action::Update);
    }

    #[test]
    fn a_page_with_its_own_back_shows_none_at_the_top() {
        for (name, screen) in screens() {
            let own = matches!(
                screen,
                Screen::WriteFailed { .. } | Screen::SwitchFailed { .. } | Screen::TryIt { .. }
            );
            assert_eq!(page(&screen, System::Linux).own_back, own, "{name}");
        }
    }

    #[test]
    fn only_home_offers_to_add_a_device() {
        for (name, screen) in screens() {
            let adds = matches!(screen, Screen::Home(_));
            assert_eq!(page(&screen, System::Linux).adds, adds, "{name}");
        }
    }

    #[test]
    fn the_window_stays_open_only_while_a_board_is_written() {
        for (name, screen) in screens() {
            let writes = matches!(screen, Screen::Writing { .. });
            assert_eq!(page(&screen, System::Windows).closes, !writes, "{name}");
        }
    }

    #[test]
    fn a_page_that_tells_of_an_error_keeps_its_own_text() {
        let told = |name: &str| {
            let mut drawing = drawings().into_iter().find(|d| d.name == name).unwrap();
            linux(drawing.screens.pop().unwrap()).details
        };
        for (name, part) in [
            ("access-failed", "Read-only file system"),
            ("cant-use", "does not answer"),
            ("cant-list", "udev is not running"),
            ("failed-update-broke-off", "the upload broke off"),
            ("failed-setup-unchanged", "the upload broke off"),
            ("switch-refused-details", "refused Protocol"),
            ("switch-unanswered-missing", "unplugged"),
            ("pair-refused-bluetooth", "the radio failed"),
        ] {
            let details = told(name);
            assert!(details.is_some_and(|d| d.contains(part)), "{name}");
        }
        for name in [
            "access-refused",
            "access-installing",
            "failed-setup-not-back",
            "switch-failed",
            "pair-failed-bluetooth",
            "home-forget-refused",
        ] {
            assert_eq!(told(name), None, "{name}");
        }
    }

    #[test]
    fn a_page_stays_while_only_its_data_changes() {
        for drawing in drawings() {
            for pair in drawing.screens.windows(2) {
                assert_eq!(identity(&pair[0]), identity(&pair[1]), "{}", drawing.name);
            }
        }
    }

    #[test]
    fn a_page_with_another_heading_or_other_controls_is_another_page() {
        let pages = [
            "plug-in",
            "starting",
            "access",
            "access-failed",
            "set-up-which",
            "set-up-one",
            "writing-setup",
            "writing-update",
            "failed-setup-broke-off",
            "failed-setup-unchanged",
            "connection-first-bluetooth",
            "connection-in-use-bluetooth",
            "switching-bluetooth",
            "switching-unifying",
            "pair-replaces",
            "pair-looking-bluetooth",
            "pair-looking-unifying",
            "pair-connecting-bluetooth",
            "pair-code",
            "pair-clicks",
            "pair-help-unifying",
            "pair-help-nuphy",
            "try-keyboard",
            "try-mouse",
            "home-empty",
            "home-one",
        ];
        let identities: Vec<String> = pages
            .iter()
            .map(|page| {
                let drawing = drawings().into_iter().find(|d| d.name == *page).unwrap();
                identity(drawing.screens.last().unwrap())
            })
            .collect();
        for (at, identity) in identities.iter().enumerate() {
            let first = identities.iter().position(|i| i == identity).unwrap();
            assert_eq!(pages[first], pages[at]);
        }
    }

    #[test]
    fn an_update_that_converts_warns_that_devices_may_have_to_pair_again() {
        assert_eq!(update_row(false), "Keeps your paired devices");
        assert_eq!(update_row(true), "You may have to pair your devices again");
    }

    #[test]
    fn a_failure_is_tried_again_only_while_its_board_is_listed() {
        for present in [true, false] {
            let page = linux(Screen::WriteFailed {
                setup: false,
                failure: WriteFailure::NotBack,
                present,
            });
            assert_eq!(
                labels(&page),
                (Some("Try Again"), vec!["Back", "About the boards"])
            );
            assert_eq!(page.main.unwrap().enabled, present);
            let page = linux(Screen::SwitchFailed {
                to: Protocol::Unifying,
                trouble: None,
                present,
            });
            assert_eq!(labels(&page), (Some("Try Again"), vec!["Back"]));
            assert_eq!(page.main.unwrap().enabled, present);
        }
    }

    #[test]
    fn a_board_is_set_up_only_once_one_is_chosen() {
        for chosen in [None, Some(PRO_MICRO.clone())] {
            let page = linux(Screen::SetUp {
                boards: vec![PRO_MICRO.clone(), SUPER52840.clone()],
                chosen: chosen.clone(),
                convert: false,
            });
            let main = page.main.unwrap();
            assert_eq!((&*main.label, main.enabled), ("Set Up", chosen.is_some()));
        }
    }

    #[test]
    fn a_full_list_hides_the_steps_and_the_help() {
        let stopped = |why| {
            linux(Screen::Pair(PairScreen {
                protocol: Protocol::Bluetooth,
                stage: PairStage::Stopped { why },
            }))
        };
        let full = stopped(Stopped::ListFull);
        assert_eq!(full.steps, Vec::<&str>::new());
        assert_eq!(labels(&full), (Some("Back"), vec![]));
        let ran_out = stopped(Stopped::TimeRanOut);
        assert_eq!(ran_out.steps.len(), 2);
        assert_eq!(
            labels(&ran_out),
            (Some("Try Again"), vec!["My device isn’t listed"])
        );
    }

    #[test]
    fn a_stopped_pairing_reads_only_what_happened_and_what_to_do() {
        let ran_out = drawings()
            .into_iter()
            .filter(|drawing| drawing.name.starts_with("pair-ran-out-"));
        let mut seen = 0;
        for mut drawing in ran_out {
            let (name, page) = (drawing.name, linux(drawing.screens.pop().unwrap()));
            let said = "The time ran out Try again and follow the steps.";
            assert_eq!(aloud(&page), said, "{name}");
            assert!(page.texts.is_empty(), "{name}");
            assert!(!page.steps.is_empty(), "{name}");
            seen += 1;
        }
        assert_eq!(seen, OFFERED.len());
    }

    #[test]
    fn a_failure_warns_and_only_the_first_and_the_last_page_have_a_photo_or_a_check_mark() {
        for (name, screen) in screens() {
            let warns = ["access-failed", "cant-list", "ended", "failed-", "switch-"];
            let picture = if name == "plug-in" {
                Some(Picture::Dongle)
            } else if name.starts_with("try-") {
                Some(Picture::Paired)
            } else if warns.iter().any(|start| name.starts_with(start)) {
                Some(Picture::Warning)
            } else {
                None
            };
            assert_eq!(linux(screen).picture, picture, "{name}");
        }
    }

    #[test]
    fn the_main_button_of_a_connection_keeps_or_switches() {
        for running in OFFERED {
            for chosen in OFFERED {
                let page = linux(Screen::Connection(ConnectionScreen {
                    running,
                    chosen,
                    stops: vec![],
                    paired: 0,
                    first: false,
                }));
                let verb = if running == chosen {
                    "Keep"
                } else {
                    "Switch to"
                };
                let label = format!("{verb} {}", text::connection_word(chosen));
                assert_eq!(page.main.unwrap().label, label);
            }
        }
    }

    #[test]
    fn an_empty_home_tells_its_connection() {
        for connection in OFFERED {
            let page = linux(Screen::Home(HomeScreen {
                rows: vec![],
                connection,
                update: None,
                dialog: None,
                radio_failed: false,
            }));
            let label = format!("Connection: {}", text::connection_name(connection));
            assert_eq!(labels(&page).1, [label]);
        }
    }

    #[test]
    fn a_page_is_read_from_its_heading_to_its_last_step() {
        let page = linux(Screen::Pair(PairScreen {
            protocol: Protocol::Nuphy,
            stage: PairStage::Opening,
        }));
        assert_eq!(
            aloud(&page),
            "Pair your NuPhy keyboard Bring it close to the dongle. Switch it to 2.4G. Hold Fn \
             and 4 for 3 seconds."
        );
        assert_eq!(held_keys(Protocol::Nuphy), Some(["Fn", "4"]));
        assert_eq!(held_keys(Protocol::Unifying), None);
        let help = linux(Screen::PairHelp(Protocol::Unifying));
        assert!(aloud(&help).starts_with("Check these It has the Unifying logo Or its manual"));
    }

    #[test]
    fn the_time_left_is_a_bar_only_where_the_dongle_does_not_listen_for_many() {
        let looking = |protocol| PairScreen {
            protocol,
            stage: PairStage::Looking {
                left: Duration::from_secs(15),
                whole: Duration::from_secs(60),
                heard: vec![],
                sole: None,
            },
        };
        assert_eq!(listening_bar(&looking(Protocol::Bluetooth)), None);
        assert_eq!(listening_bar(&looking(Protocol::Unifying)), Some(0.25));
        let waiting = |protocol| linux(Screen::Pair(looking(protocol))).waiting.unwrap();
        assert_eq!(waiting(Protocol::Bluetooth), "Listening, 15 seconds left");
        assert_eq!(
            waiting(Protocol::Unifying),
            "Looking for it, 15 seconds left"
        );
        assert_eq!(
            waiting(Protocol::Nuphy),
            "Looking for the keyboard, 15 seconds left"
        );
    }

    #[test]
    fn a_heard_device_is_told_with_its_kind_and_its_countdown() {
        let device = |name: Option<&str>| HeardDevice {
            addr: [0; 7],
            kind: DeviceKind::Mouse,
            bolt: false,
            signal: -60,
            name: name.map(str::to_string),
        };
        let sole = Some(Duration::from_secs(3));
        let named = device(Some("M720"));
        assert_eq!(heard_subtitle(&named, None), "Mouse");
        assert_eq!(
            heard_subtitle(&named, sole),
            "Mouse, pairs by itself in 3 seconds"
        );
        assert_eq!(heard_aloud(&named), "Pair M720, Mouse");
        assert_eq!(heard_subtitle(&device(None), None), "Gives no name");
        assert_eq!(heard_aloud(&device(None)), "Pair Mouse, Gives no name");
    }

    #[test]
    fn a_board_is_listed_with_its_state_and_told_apart_by_its_serial() {
        let mut board = BoardRow {
            serial: None,
            names: vec!["Pro Micro"],
            state: BoardState::NeedsSetup,
            serial_end: None,
        };
        assert_eq!(board_subtitle(&board), "Not set up yet");
        board.serial_end = Some("7F3A".into());
        assert_eq!(
            board_subtitle(&board),
            "Not set up yet, serial number ends in 7F3A"
        );
        assert!(board_aloud(&SUPER52840).ends_with(&board_tells(&SUPER52840)));
        assert!(board_tells(&SUPER52840).starts_with("Has a reset button."));
    }

    #[test]
    fn the_connection_in_use_tells_how_many_devices_it_has() {
        let screen = ConnectionScreen {
            running: Protocol::Unifying,
            chosen: Protocol::Nuphy,
            stops: vec![],
            paired: 2,
            first: false,
        };
        let subtitle = |protocol| connection_subtitle(&screen, protocol);
        assert_eq!(subtitle(Protocol::Unifying), "In use now, 2 devices paired");
        assert_eq!(subtitle(Protocol::Nuphy), suits(Protocol::Nuphy));
    }
}
