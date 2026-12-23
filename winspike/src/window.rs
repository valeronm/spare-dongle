use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use diagclient::protocol::{DeviceAddr, DeviceKind, Protocol};
use spare_dongle_host::seen;
use windows_reactor::*;

use crate::model::{Action, Dialog, Event, HomeRow, HomeScreen, Screen};
use crate::session::Session;
use crate::text;
use crate::worker::{self, Order};

type Events = async_channel::Receiver<(Instant, Event)>;

pub fn run() {
    let policy = WindowPolicy::new()
        .title("SpareDongle")
        .client_size(460.0, 620.0)
        .minimum_client_size(360.0, 420.0);
    App::run_component_with_policy::<Spike>((), policy).unwrap();
}

#[derive(Clone)]
enum Message {
    Event(Box<(Instant, Event)>),
    Ended,
    Tick,
    Act(Action),
}

struct Spike {
    session: Session,
    orders: Sender<Order>,
    events: Events,
    own_title_bar: bool,
    /// A made-up Home in place of the board's screen, and whether its question is open.
    demo: Option<bool>,
    _task: ComponentTask,
    _clock: ComponentTimer,
}

fn has(argument: &str) -> bool {
    std::env::args().any(|a| a == argument)
}

fn made_up(question: bool) -> Screen {
    let row = |last: u8, name: &str, kind, connected: bool, bars, battery| HomeRow {
        addr: DeviceAddr::read(Protocol::Bluetooth, [last; 7]),
        name: name.into(),
        kind,
        connected,
        bars,
        battery,
        charging: false,
        forgetting: false,
    };
    Screen::Home(HomeScreen {
        rows: vec![
            row(
                1,
                "NuPhy Air75 V2",
                DeviceKind::Keyboard,
                true,
                Some((3, false)),
                Some((100, false)),
            ),
            row(
                2,
                "MX Master 3S",
                DeviceKind::Mouse,
                true,
                Some((1, true)),
                Some((65, false)),
            ),
            row(3, "M720 Triathlon", DeviceKind::Mouse, false, None, None),
        ],
        connection: Protocol::Bluetooth,
        update: Some(false),
        dialog: question.then(|| Dialog::Forget {
            name: "MX Master 3S".into(),
            trouble: None,
        }),
        radio_failed: false,
    })
}

fn listen(events: &Events, context: &ComponentContext<Spike>) -> ComponentTask {
    let events = events.clone();
    context.spawn_background(move |_| match events.recv_blocking() {
        Ok(event) => Message::Event(Box::new(event)),
        Err(_) => Message::Ended,
    })
}

fn tick(context: &ComponentContext<Spike>) -> ComponentTimer {
    context.set_timeout(Duration::from_secs(1), Message::Tick)
}

impl Component for Spike {
    type Input = ();
    type Message = Message;

    fn create(_: &(), context: &ComponentContext<Self>) -> Self {
        let (orders, events) = worker::start();
        Spike {
            session: Session::new(seen::carried(), Instant::now()),
            orders,
            own_title_bar: !has("--system-title-bar"),
            demo: has("--demo-question")
                .then_some(true)
                .or(has("--demo").then_some(false)),
            _task: listen(&events, context),
            _clock: tick(context),
            events,
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        let orders = match message {
            Message::Event(event) => {
                self._task = listen(&self.events, context);
                self.session.event(event.0, event.1)
            }
            Message::Ended => {
                self.session.end(Instant::now());
                Vec::new()
            }
            Message::Tick => {
                self._clock = tick(context);
                Vec::new()
            }
            Message::Act(action) if self.demo.is_some() => {
                self.demo = Some(matches!(action, Action::AskForget(_)));
                Vec::new()
            }
            Message::Act(action) => self.session.action(action, Instant::now()),
        };
        for order in orders {
            // Every request changes a dongle or the computer; following one only reads it.
            if matches!(order, Order::Follow(..)) {
                let _ = self.orders.send(order);
            }
        }
    }

    fn view(&self, _: &(), context: &mut ViewContext<Self>) -> View {
        let now = Instant::now();
        let screen = match self.demo {
            Some(question) => made_up(question),
            None => self.session.screen(now),
        };
        context.window_visuals(WindowVisuals::new().backdrop(SystemBackdrop::Mica));

        let body: View = match &screen {
            Screen::Home(home) => devices(home, context),
            Screen::Boards(rows) => {
                let picks: Vec<View> = rows
                    .iter()
                    .map(|row| {
                        let end = row.serial_end.clone().unwrap_or_default();
                        let name =
                            format!("{} {end}  ({:?})", text::board_name(&row.names), row.state);
                        Button::new()
                            .horizontal_alignment(HorizontalAlignment::Stretch)
                            .on_click(
                                context.message(Message::Act(Action::Pick(row.serial.clone()))),
                            )
                            .content(name)
                            .into()
                    })
                    .collect();
                column("Which dongle?", picks)
            }
            Screen::PlugIn => column(
                "Plug in your dongle",
                vec![ProgressRing::new().is_active(true).into()],
            ),
            other => column(
                "Not drawn in this test",
                vec![
                    TextBlock::new()
                        .text(format!("{other:?}"))
                        .text_wrapping(TextWrapping::Wrap)
                        .into(),
                ],
            ),
        };

        let mut children: Vec<View> = Vec::new();
        if self.own_title_bar {
            children.push(
                TitleBar::new()
                    .title("SpareDongle")
                    .is_back_button_visible(self.session.goes_back(now))
                    .on_back_requested(context.message(Message::Act(Action::Back)))
                    .into(),
            );
        }
        children.push(
            ScrollView::new()
                .grid_row(1)
                .content(Border::new().padding(20.0).content(body))
                .into(),
        );
        let page = Grid::new()
            .rows([GridLength::Auto, GridLength::STAR])
            .children(children);

        let question = match &screen {
            Screen::Home(HomeScreen {
                dialog: Some(Dialog::Forget { name, .. }),
                ..
            }) => Some(name.clone()),
            _ => None,
        };
        let open = question.is_some();
        page.content_dialog(
            ContentDialog::new()
                .title(format!("Forget {}?", question.unwrap_or_default()))
                .content("This test never forgets it: both buttons only close the question.")
                .primary_button_text("Forget")
                .close_button_text("Cancel")
                .default_button(ContentDialogButton::Close)
                .on_closed(context.callback(|_: ContentDialogResult| Message::Act(Action::Cancel)))
                .is_open(open),
        )
    }
}

fn column(heading: &str, rest: Vec<View>) -> View {
    let mut children: Vec<View> = vec![
        TextBlock::new()
            .text(heading)
            .font_size(28.0)
            .font_weight(FontWeight::SEMI_BOLD)
            .automation_heading_level(AutomationHeadingLevel::Level1)
            .into(),
    ];
    children.extend(rest);
    StackPanel::new().spacing(12.0).children(children).into()
}

fn devices(home: &HomeScreen, context: &mut ViewContext<Spike>) -> View {
    let rows: Vec<View> = home.rows.iter().map(|row| device(row, context)).collect();
    let connection = card(
        "\u{E701}",
        "Connection",
        text::connection_name(home.connection),
        Vec::new(),
    );
    column(
        "Devices",
        rows.into_iter()
            .chain([
                InfoBar::new()
                    .title("Update available")
                    .message("Keeps your paired devices")
                    .is_closable(false)
                    .is_open(home.update.is_some())
                    .into(),
                connection,
            ])
            .collect(),
    )
}

fn device(row: &HomeRow, context: &mut ViewContext<Spike>) -> View {
    let glyph = match row.kind {
        DeviceKind::Mouse => "\u{E962}",
        _ => "\u{E765}",
    };
    let mut end: Vec<View> = Vec::new();
    if let Some((count, weak)) = row.bars {
        end.push(bars(count, weak));
    }
    if let Some((percent, _)) = row.battery {
        end.push(
            TextBlock::new()
                .text(format!("{percent}%"))
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
        );
    }
    end.push(
        Button::new()
            .style(ButtonStyle::Subtle)
            .automation_name(format!("Forget {}", row.name))
            .on_click(context.message(Message::Act(Action::AskForget(row.addr.clone()))))
            .content(FontIcon::new().glyph("\u{E74D}").font_size(16.0))
            .into(),
    );
    card(glyph, &row.name, text::device_state(row), end)
}

fn card(glyph: &str, title: &str, state: &str, end: Vec<View>) -> View {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(4.0)
        .padding(Thickness::xy(16.0, 14.0))
        .content(
            Grid::new()
                .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
                .column_spacing(16.0)
                .children((
                    FontIcon::new()
                        .glyph(glyph)
                        .font_size(20.0)
                        .vertical_alignment(VerticalAlignment::Center),
                    StackPanel::new().grid_column(1).children((
                        TextBlock::new().text(title),
                        TextBlock::new().text(state).font_size(12.0).opacity(0.7),
                    )),
                    StackPanel::new()
                        .grid_column(2)
                        .orientation(Orientation::Horizontal)
                        .spacing(12.0)
                        .children(end),
                )),
        )
        .into()
}

fn bars(count: u8, weak: bool) -> View {
    let all: Vec<View> = (0u8..)
        .zip([5.0, 8.0, 11.0, 15.0])
        .map(|(at, height)| {
            let color = if weak {
                ThemeBrush::SystemCritical
            } else {
                ThemeBrush::PrimaryText
            };
            Rectangle::new()
                .width(4.0)
                .height(height)
                .fill(color)
                .opacity(if at < count { 0.9 } else { 0.2 })
                .vertical_alignment(VerticalAlignment::Bottom)
                .into()
        })
        .collect();
    StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(2.0)
        .vertical_alignment(VerticalAlignment::Center)
        .children(all)
        .into()
}
