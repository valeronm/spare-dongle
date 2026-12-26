//! Draws every screen, or those named after the folder, in light and dark into PNG files, without
//! opening any USB device.

use std::path::PathBuf;
use std::time::Duration;

use adw::prelude::*;
use diagclient::protocol::{
    DeviceAddr, DeviceKind, HOLYIOT, HeardDevice, PRO_MICRO, Protocol, SUPER52840,
};
use gtk::glib;
use spare_dongle_app::window::Window;
use spare_dongle_desktop::model::{
    AccessFailure, BoardRow, BoardState, ConnectionScreen, Dialog, HomeRow, HomeScreen, PairScreen,
    PairStage, Screen, Stopped, Trouble, WriteFailure,
};

/// The window's size at first, and the smallest it can have.
const SIZES: [(&str, i32, i32); 2] = [("", 460, 620), ("-small", 360, 360)];

struct Drawing {
    name: String,
    /// The last is drawn; the ones before it are what the user came from.
    screens: Vec<Screen>,
    goes_back: bool,
    details: bool,
    /// The command behind "Use a terminal instead" is opened.
    command: bool,
}

fn main() -> glib::ExitCode {
    // GLib would go on without the drawing that failed.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        std::process::exit(1);
    }));
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        return glib::ExitCode::FAILURE;
    };
    let only: Vec<String> = std::env::args().skip(2).collect();
    let app = adw::Application::builder()
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let (app, folder, only) = (app.clone(), folder.clone(), only.clone());
        let held = app.hold();
        glib::spawn_future_local(async move {
            std::fs::create_dir_all(&folder).unwrap();
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_enable_animations(false);
            }
            for (color, scheme) in [
                ("light", adw::ColorScheme::ForceLight),
                ("dark", adw::ColorScheme::ForceDark),
            ] {
                adw::StyleManager::default().set_color_scheme(scheme);
                let wanted = |d: &Drawing| only.is_empty() || only.contains(&d.name);
                for drawing in drawings().into_iter().filter(wanted) {
                    for (size, width, height) in SIZES {
                        let file = format!("{}{size}-{color}.png", drawing.name);
                        draw(&app, &drawing, (width, height), folder.join(file)).await;
                    }
                }
            }
            drop(held);
        });
    });
    app.run_with_args::<&str>(&[])
}

async fn draw(app: &adw::Application, drawing: &Drawing, size: (i32, i32), file: PathBuf) {
    let window = Window::new(app, |_| {});
    let widget = window.widget();
    widget.set_default_size(size.0, size.1);
    window.present();
    for screen in &drawing.screens {
        window.show(screen, drawing.goes_back);
        drawn(widget).await;
    }
    for (opened, label) in [
        (drawing.details, "Show details"),
        (drawing.command, "Use a terminal instead"),
    ] {
        if opened {
            let button = button(widget.upcast_ref(), label).expect("nothing to open");
            button.emit_clicked();
            drawn(widget).await;
        }
    }
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let (width, height) = (paintable.intrinsic_width(), paintable.intrinsic_height());
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, width.into(), height.into());
    let node = snapshot.to_node().expect("the window drew nothing");
    let renderer = widget.renderer().expect("the window is not shown");
    let texture = renderer.render_texture(node, None);
    texture.save_to_png(file).unwrap();
    // The writing page refuses to be closed.
    widget.destroy();
}

/// Waits for two whole frames, since a page's size settles in the first.
async fn drawn(widget: &adw::ApplicationWindow) {
    let clock = widget.frame_clock().expect("the window is not shown");
    let until = clock.frame_counter() + 2;
    for _ in 0..500 {
        if clock.frame_counter() >= until {
            return;
        }
        widget.queue_draw();
        glib::timeout_future(Duration::from_millis(10)).await;
    }
    panic!("the window is not drawn");
}

fn button(widget: &gtk::Widget, label: &str) -> Option<gtk::Button> {
    let shown = widget.downcast_ref::<gtk::Label>();
    if shown.is_some_and(|l| l.label() == label) {
        return widget.ancestor(gtk::Button::static_type())?.downcast().ok();
    }
    let mut child = widget.first_child();
    while let Some(at) = child {
        if let Some(found) = button(&at, label) {
            return Some(found);
        }
        child = at.next_sibling();
    }
    None
}

fn drawings() -> Vec<Drawing> {
    let one = |name: &str, screen| Drawing {
        goes_back: false,
        ..drawing(name, [screen])
    };
    let back = |drawing| Drawing {
        goes_back: true,
        ..drawing
    };
    let opened = |drawing| Drawing {
        details: true,
        ..drawing
    };
    let access = |installing, failed| Screen::Access { installing, failed };
    let which = |chosen| Screen::SetUp {
        boards: vec![PRO_MICRO.clone(), SUPER52840.clone()],
        chosen,
        convert: false,
    };
    let known = |board: &diagclient::protocol::ZephyrBoard, convert| Screen::SetUp {
        boards: vec![board.clone()],
        chosen: Some(board.clone()),
        convert,
    };
    let writing = |setup, percent, convert| Screen::Writing {
        setup,
        percent,
        convert,
    };
    let failed = |setup, failure, present| Screen::WriteFailed {
        setup,
        failure,
        present,
    };
    let error = || {
        "the upload broke off: the board stopped answering on /dev/ttyACM0 after 212 of 348 KiB \
         (Input/output error, os error 5); unplug it, plug it back in and run spare-dongle flash \
         again"
            .to_string()
    };
    let broke_off = || WriteFailure::BrokeOff { details: error() };
    let unchanged = || WriteFailure::Unchanged { details: error() };
    let ask = |convert| Screen::AskUpdate { convert };
    let row =
        |names: &[&'static str], serial: Option<&str>, state, serial_end: Option<&str>| BoardRow {
            serial: serial.map(str::to_string),
            names: names.to_vec(),
            state,
            serial_end: serial_end.map(str::to_string),
        };
    let few = vec![
        row(&["Pro Micro"], Some("A"), BoardState::Working, None),
        row(
            &["Pro Micro", "Super52840"],
            Some("B"),
            BoardState::NeedsSetup,
            None,
        ),
    ];
    let many = vec![
        row(
            &["Pro Micro"],
            Some("A"),
            BoardState::UpdateAvailable,
            Some("7F3A"),
        ),
        row(&["Pro Micro"], Some("B"), BoardState::Working, Some("91C0")),
        row(
            &["Pro Micro", "Super52840"],
            Some("C"),
            BoardState::NeedsSetup,
            Some("0D4E"),
        ),
        row(
            &["Pro Micro", "Super52840"],
            Some("D"),
            BoardState::Starting,
            Some("55B2"),
        ),
        row(&["HOLYIOT"], Some("E"), BoardState::NeedsAccess, None),
        row(&[], None, BoardState::CantUse, None),
    ];
    let mut drawings = vec![
        one("plug-in", Screen::PlugIn),
        back(one("not-found", Screen::NotFoundHelp)),
        one("starting", Screen::Starting),
        one("boards", Screen::Boards(few)),
        one("boards-many", Screen::Boards(many)),
        one("access", access(false, None)),
        back(one("access-installing", access(true, None))),
        one(
            "access-refused",
            access(false, Some(AccessFailure::Refused)),
        ),
        one(
            "access-command",
            access(false, Some(AccessFailure::NoPkexec)),
        ),
        opened(one(
            "access-failed",
            access(
                false,
                Some(AccessFailure::Failed {
                    details: "tee: /etc/udev/rules.d/70-spare-dongle.rules: Read-only file system"
                        .into(),
                }),
            ),
        )),
        one("set-up-which", which(None)),
        Drawing {
            screens: vec![which(None), which(Some(PRO_MICRO.clone()))],
            ..back(one("set-up-chosen", which(None)))
        },
        one("set-up-one", known(&PRO_MICRO, false)),
        back(one("set-up-convert", known(&HOLYIOT, true))),
        one("update-needed", ask(false)),
        back(one("update-needed-convert", ask(true))),
        one("writing-setup", writing(true, 12, false)),
        Drawing {
            screens: vec![writing(false, 10, false), writing(false, 46, false)],
            ..one("writing-update", Screen::Starting)
        },
        one("writing-convert", writing(true, 46, true)),
        one("failed-update-broke-off", failed(false, broke_off(), true)),
        opened(one(
            "failed-update-details",
            failed(false, broke_off(), true),
        )),
        Drawing {
            screens: vec![
                failed(false, broke_off(), true),
                failed(false, broke_off(), false),
            ],
            ..one("failed-update-unplugged", Screen::Starting)
        },
        one("failed-setup-broke-off", failed(true, broke_off(), true)),
        one("failed-update-unchanged", failed(false, unchanged(), true)),
        one("failed-setup-unchanged", failed(true, unchanged(), true)),
        one(
            "failed-setup-not-back",
            failed(true, WriteFailure::NotBack, false),
        ),
        one(
            "failed-update-not-back",
            failed(false, WriteFailure::NotBack, true),
        ),
        one("update-app", Screen::UpdateApp),
        one(
            "cant-use",
            Screen::CantUse {
                details: "the dongle is plugged in but does not answer".into(),
            },
        ),
        opened(back(one(
            "cant-use-details",
            Screen::CantUse {
                details: "the board's bootloader gave no USB product name, so the tool cannot \
                          tell which board it is"
                    .into(),
            },
        ))),
        one(
            "cant-list",
            Screen::CantList {
                details: "udev is not running".into(),
            },
        ),
        one("ended", Screen::Ended { writing: false }),
        one("ended-writing", Screen::Ended { writing: true }),
        Drawing {
            command: true,
            ..one(
                "access-refused-terminal",
                access(false, Some(AccessFailure::Refused)),
            )
        },
    ];
    drawings.extend(connections());
    drawings.extend(pairings());
    drawings.extend(homes());
    drawings
}

fn drawing(name: impl Into<String>, screens: impl Into<Vec<Screen>>) -> Drawing {
    Drawing {
        name: name.into(),
        screens: screens.into(),
        goes_back: true,
        details: false,
        command: false,
    }
}

const PROTOCOLS: [(&str, Protocol); 3] = [
    ("bluetooth", Protocol::Bluetooth),
    ("unifying", Protocol::Unifying),
    ("nuphy", Protocol::Nuphy),
];

const LONG: &str = "Ergonomic Keyboard K860X";

fn connections() -> Vec<Drawing> {
    let connection = |running, chosen, stops: &[&str], paired, first| {
        Screen::Connection(ConnectionScreen {
            running,
            chosen,
            stops: stops.iter().map(|s| s.to_string()).collect(),
            paired,
            first,
        })
    };
    let mut drawings = Vec::new();
    for (name, chosen) in PROTOCOLS {
        let running = Protocol::Bluetooth;
        drawings.push(drawing(
            format!("connection-first-{name}"),
            [
                connection(running, running, &[], 0, true),
                connection(running, chosen, &[], 0, true),
            ],
        ));
        let (other, stops): (_, &[&str]) = match chosen {
            Protocol::Bluetooth => (Protocol::Nuphy, &["Air75 V2"]),
            _ => (Protocol::Bluetooth, &["MX Keys", "MX Master 3S"]),
        };
        for (stopping, stops) in [("-stops", stops), ("", &[])] {
            drawings.push(drawing(
                format!("connection-to-{name}{stopping}"),
                [
                    connection(other, other, &[], stops.len(), false),
                    connection(other, chosen, stops, stops.len(), false),
                ],
            ));
        }
        drawings.push(drawing(
            format!("connection-in-use-{name}"),
            [connection(chosen, chosen, &[], 1, false)],
        ));
        drawings.push(Drawing {
            goes_back: false,
            ..drawing(
                format!("switching-{name}"),
                [Screen::Switching { to: chosen }],
            )
        });
    }
    let six = [
        LONG,
        "MX Master 3S",
        "Keyboard",
        "Mouse",
        "M720 Triathlon",
        "K380",
    ];
    drawings.push(drawing(
        "connection-stops-six",
        [connection(
            Protocol::Unifying,
            Protocol::Bluetooth,
            &six,
            6,
            false,
        )],
    ));
    let failed = |trouble: Option<&Trouble>, present| Screen::SwitchFailed {
        to: Protocol::Unifying,
        trouble: trouble.cloned(),
        present,
    };
    let refused = Trouble::Refused("the dongle refused Protocol: saving to flash failed".into());
    let unanswered = Trouble::Unanswered("writing to the dongle: unplugged".into());
    drawings.push(drawing("switch-failed", [failed(None, true)]));
    drawings.push(drawing(
        "switch-failed-missing",
        [failed(None, true), failed(None, false)],
    ));
    drawings.push(drawing(
        "switch-unanswered-missing",
        [
            failed(Some(&unanswered), true),
            failed(Some(&unanswered), false),
        ],
    ));
    drawings.push(Drawing {
        details: true,
        ..drawing(
            "switch-unanswered-details",
            [failed(Some(&unanswered), true)],
        )
    });
    drawings.push(Drawing {
        details: true,
        ..drawing("switch-refused-details", [failed(Some(&refused), true)])
    });
    drawings.push(drawing(
        "switch-refused-missing",
        [failed(Some(&refused), true), failed(Some(&refused), false)],
    ));
    drawings
}

fn pairings() -> Vec<Drawing> {
    let pair = |protocol, stage| Screen::Pair(PairScreen { protocol, stage });
    let heard = |names: &[(Option<&str>, DeviceKind)]| -> Vec<HeardDevice> {
        (0..)
            .zip(names)
            .map(|(n, (name, kind))| HeardDevice {
                addr: [n; 7],
                kind: *kind,
                bolt: false,
                signal: -60,
                name: name.map(str::to_string),
            })
            .collect()
    };
    let looking = |protocol, left, heard, sole: Option<u64>| {
        let whole = match protocol {
            Protocol::Bluetooth => 60,
            _ => 30,
        };
        pair(
            protocol,
            PairStage::Looking {
                left: Duration::from_secs(left),
                whole: Duration::from_secs(whole),
                heard,
                sole: sole.map(Duration::from_secs),
            },
        )
    };
    use DeviceKind::{Keyboard, Mouse};
    let two = [(Some("MX Master 3S"), Mouse), (Some("Air75 V2"), Keyboard)];
    let eight = [
        (Some("MX Master 3S"), Mouse),
        (Some("Air75 V2"), Keyboard),
        (None, Mouse),
        (Some(LONG), Keyboard),
        (Some("<b>K380</b> & more"), Keyboard),
        (Some("M720 Triathlon"), Mouse),
        (None, Keyboard),
        (Some("Pebble M350s"), Mouse),
    ];
    let connecting = |protocol, name: Option<&str>, start_again| {
        let name = name.map(str::to_string);
        pair(protocol, PairStage::Connecting { name, start_again })
    };
    let typed = |name: Option<&str>| {
        let (name, digits) = (name.map(str::to_string), "482 913".to_string());
        pair(Protocol::Bluetooth, PairStage::Type { name, digits })
    };
    let clicks = |done| {
        let right = "rllrrlrrrr".chars().map(|c| c == 'r').collect();
        pair(Protocol::Bluetooth, PairStage::Click { right, done })
    };
    let bluetooth = Protocol::Bluetooth;
    let mut drawings = vec![
        drawing(
            "pair-found",
            [
                looking(bluetooth, 52, vec![], None),
                looking(bluetooth, 41, heard(&two), None),
            ],
        ),
        drawing(
            "pair-found-one",
            [looking(bluetooth, 55, heard(&two[..1]), Some(3))],
        ),
        drawing(
            "pair-found-eight",
            [looking(bluetooth, 41, heard(&eight), None)],
        ),
        drawing(
            "pair-connecting-named",
            [connecting(bluetooth, Some("MX Master 3S"), false)],
        ),
        drawing(
            "pair-connecting-start-again",
            [
                connecting(bluetooth, Some(LONG), false),
                connecting(bluetooth, Some(LONG), true),
            ],
        ),
        drawing("pair-code", [typed(Some("MX Keys"))]),
        drawing("pair-code-long", [typed(Some(LONG))]),
        drawing("pair-code-no-name", [typed(None)]),
        drawing("pair-clicks", [clicks(0)]),
        drawing("pair-clicks-half", [clicks(0), clicks(3)]),
        drawing("pair-clicks-done", [clicks(0), clicks(10)]),
        drawing(
            "pair-replaces",
            [pair(
                Protocol::Nuphy,
                PairStage::Replaces {
                    keyboard: "Air75 V2".into(),
                },
            )],
        ),
        drawing(
            "pair-replaces-long",
            [pair(
                Protocol::Nuphy,
                PairStage::Replaces {
                    keyboard: LONG.into(),
                },
            )],
        ),
    ];
    for (name, protocol) in PROTOCOLS {
        let left = if protocol == bluetooth { 52 } else { 22 };
        let stopped = |why| pair(protocol, PairStage::Stopped { why });
        let refused = "the dongle refused Pair: the radio failed".to_string();
        drawings.extend([
            drawing(
                format!("pair-opening-{name}"),
                [pair(protocol, PairStage::Opening)],
            ),
            drawing(
                format!("pair-looking-{name}"),
                [
                    pair(protocol, PairStage::Opening),
                    looking(protocol, left, vec![], None),
                ],
            ),
            drawing(
                format!("pair-connecting-{name}"),
                [connecting(protocol, None, false)],
            ),
            drawing(
                format!("pair-ran-out-{name}"),
                [
                    looking(protocol, 1, vec![], None),
                    stopped(Stopped::TimeRanOut),
                ],
            ),
            drawing(
                format!("pair-failed-{name}"),
                [looking(protocol, 9, vec![], None), stopped(Stopped::Failed)],
            ),
            Drawing {
                details: true,
                ..drawing(
                    format!("pair-refused-{name}"),
                    [stopped(Stopped::Other(refused))],
                )
            },
            drawing(format!("pair-help-{name}"), [Screen::PairHelp(protocol)]),
        ]);
        if protocol != Protocol::Nuphy {
            drawings.push(drawing(
                format!("pair-full-{name}"),
                [
                    pair(protocol, PairStage::Opening),
                    stopped(Stopped::ListFull),
                ],
            ));
        }
    }
    let try_it = |name: Option<&str>, kind, another| Screen::TryIt {
        name: name.map(str::to_string),
        kind,
        another,
    };
    drawings.extend([
        drawing("try-keyboard", [try_it(Some("MX Keys"), Keyboard, true)]),
        drawing("try-mouse", [try_it(Some("MX Master 3S"), Mouse, true)]),
        drawing("try-mouse-no-name", [try_it(None, Mouse, true)]),
        drawing("try-keyboard-no-name", [try_it(None, Keyboard, true)]),
        drawing("try-nuphy", [try_it(Some("Air75 V2"), Keyboard, false)]),
        drawing("try-keyboard-long", [try_it(Some(LONG), Keyboard, true)]),
    ]);
    drawings
}

fn homes() -> Vec<Drawing> {
    use DeviceKind::{Keyboard, Mouse};
    use Protocol::{Bluetooth, Nuphy, Unifying};
    let row = |n: u8, name: &str, kind, bars, battery| HomeRow {
        addr: DeviceAddr::read(Bluetooth, [n; 7]),
        name: name.into(),
        kind,
        connected: true,
        bars,
        battery,
        charging: false,
        forgetting: false,
    };
    let away = |row| HomeRow {
        connected: false,
        bars: None,
        battery: None,
        ..row
    };
    let keys = || row(1, "MX Keys", Keyboard, Some((4, false)), Some((80, false)));
    let weak = || row(2, "MX Master 3S", Mouse, Some((1, true)), Some((12, true)));
    let air = || away(row(3, "Air75 V2", Keyboard, None, None));
    let nameless = || row(4, "Mouse", Mouse, Some((3, false)), None);
    let long = || HomeRow {
        charging: true,
        ..row(5, LONG, Keyboard, Some((2, false)), Some((100, false)))
    };
    let tagged = || row(6, "<b>K380</b> & more", Keyboard, None, Some((55, false)));
    let home = |rows, connection, update, dialog, radio_failed| {
        Screen::Home(HomeScreen {
            rows,
            connection,
            update,
            dialog,
            radio_failed,
        })
    };
    let plain = |rows| home(rows, Bluetooth, None, None, false);
    let forget = |row: HomeRow, trouble| {
        let name = row.name;
        Some(Dialog::Forget { name, trouble })
    };
    let update = |convert| {
        let dialog = Some(Dialog::Update { convert });
        home(
            vec![keys(), weak()],
            Bluetooth,
            Some(convert),
            dialog,
            false,
        )
    };
    let refused = || Trouble::Refused("the dongle refused Forget: saving to flash failed".into());
    let unanswered = || Trouble::Unanswered("writing to the dongle: unplugged".into());
    let mut drawings = vec![
        drawing("home-empty", [plain(vec![])]),
        drawing(
            "home-empty-update",
            [home(vec![], Unifying, Some(false), None, false)],
        ),
        drawing(
            "home-empty-radio",
            [home(vec![], Unifying, None, None, true)],
        ),
        drawing("home-one", [home(vec![keys()], Nuphy, None, None, false)]),
        drawing("home-three", [plain(vec![keys(), weak(), air()])]),
        drawing(
            "home-six",
            [plain(vec![
                keys(),
                weak(),
                air(),
                nameless(),
                long(),
                tagged(),
            ])],
        ),
        drawing("home-no-name", [plain(vec![nameless()])]),
        drawing("home-long-name", [plain(vec![long()])]),
        drawing(
            "home-update",
            [home(
                vec![keys(), weak()],
                Bluetooth,
                Some(false),
                None,
                false,
            )],
        ),
        drawing(
            "home-update-convert",
            [home(
                vec![keys(), weak()],
                Bluetooth,
                Some(true),
                None,
                false,
            )],
        ),
        drawing(
            "home-radio",
            [home(vec![away(keys()), air()], Bluetooth, None, None, true)],
        ),
        drawing(
            "home-forgetting",
            [plain(vec![
                HomeRow {
                    forgetting: true,
                    ..keys()
                },
                weak(),
            ])],
        ),
        drawing(
            "home-forget",
            [
                plain(vec![keys(), long()]),
                home(
                    vec![keys(), long()],
                    Bluetooth,
                    None,
                    forget(long(), None),
                    false,
                ),
            ],
        ),
        Drawing {
            details: true,
            ..drawing(
                "home-forget-refused",
                [home(
                    vec![keys(), weak()],
                    Bluetooth,
                    None,
                    forget(keys(), Some(refused())),
                    false,
                )],
            )
        },
        Drawing {
            details: true,
            ..drawing(
                "home-forget-unanswered",
                [home(
                    vec![keys(), weak()],
                    Bluetooth,
                    None,
                    forget(keys(), Some(unanswered())),
                    false,
                )],
            )
        },
        drawing("update", [update(false)]),
        drawing("update-convert", [update(true)]),
    ];
    for drawing in &mut drawings {
        drawing.goes_back = false;
    }
    drawings
}
