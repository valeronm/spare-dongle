use std::cmp::Ordering;

use chrono::{DateTime, Duration as TimeDelta, Local};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    symbols,
    text::{Line, Span},
    widgets::{
        Axis, Bar, BarChart, BarGroup, Block, Borders, Chart, Dataset, GraphType, List, ListItem,
        Paragraph,
        canvas::{Context, Painter},
    },
};

use super::history::{History, SlotHistory, events_window};
use super::modal::{flow, key_hint, key_span, words};
use super::{
    CHANNEL_DOWN_KEY, CHANNEL_UP_KEY, HISTORY_KEYS, Offer, PAIR_KEY, PROTOCOL_KEY, UPDATE_KEY,
};
use crate::board::{Runs, Shown};
use crate::flashing;
use crate::format::{
    ChannelRole, LinkHealth, TITLE_SEPARATOR, Tone, battery, bucket_label, channel_role,
    counted_share, describe_listed_event, device_lines, firmware_version, latency, link_health,
    minute_latency_scale, name_parts, noise_level, noise_ruler, pairing, protocol_security,
    sentence, share, shown_name, slot_health, slot_state, state_name, status_label, uptime,
    usb_state, version, waiting_device, waits_for_passkey, watch_role, watch_summary,
};
use crate::platform::udev_command;
use crate::protocol::{
    BUSY_DBM, Counter, DeviceKind, Identity, Minute, NOISE_BUCKETS, NoiseChannel, PairingWindow,
    Protocol, ProtocolInfo as _, Running, SlotStatus, Status, StoredDevice, VersionMismatch, Watch,
};
use crate::seen::{self, Carried, Row, Seen, Standing, standing};
use crate::style::{protocol_color, tone_style};

pub(super) const EVENT_ROWS: usize = 8;
pub(super) const CHART_MIN_ROWS: u16 = 3;
pub(super) const DIVIDER_ROWS: u16 = 1;
pub(super) const TIME_AXIS_ROWS: u16 = 1;
/// The narrowest a slot's status box and chart draw uncut.
pub(super) const PANEL_MIN_WIDTH: u16 = 49;
/// The longest dongle row over a live USB link, up for less than 100 days.
const DONGLE_COLUMN: u16 = 36;
/// The longest channels row while the link is on one of the device's own channels.
const PROTOCOL_COLUMN: u16 = 41;
const COLUMN_GAP: u16 = 1;
pub(super) const SEPARATOR: &str = "   ";
/// A link that averaged -70 dBm had no gaps, and gaps followed packets at -78 dBm or weaker.
pub(super) const SIGNAL_GOOD_DBM: i8 = -70;
pub(super) const SIGNAL_WEAK_DBM: i8 = -78;
pub(super) const CLOCK: &str = "%H:%M:%S";

/// Wide enough for `latency` beside its widest scale (`99.9 ms`).
pub(super) const GUTTER: u16 = 15;
pub(super) const DBM_FLOOR: i8 = -100;
pub(super) const DBM_CEILING: i8 = -20;
pub(super) const DBM_BOUNDS: [f64; 2] = [DBM_FLOOR as f64, DBM_CEILING as f64];
pub(super) const DBM_LABELS: [i8; 3] = [DBM_FLOOR, -60, DBM_CEILING];
pub(super) const DBM_MARKER: symbols::Marker = symbols::Marker::Braille;

pub(super) type MinuteDbm = fn(&Minute) -> Option<i8>;

pub(super) type SignalLine = (&'static str, Color, MinuteDbm);

/// Each line lies over the ones before it.
pub(super) const SIGNAL_LINES: [SignalLine; 4] = [
    ("noise peak", Color::Gray, |m| m.noise.map(|n| n.peak)),
    ("min", Color::Red, |m| m.device.rssi.map(|r| r.min)),
    ("avg", Color::Yellow, |m| m.device.rssi.map(|r| r.avg)),
    ("max", Color::Green, |m| m.device.rssi.map(|r| r.max)),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Rf,
    Delivery,
}

#[derive(Clone, Copy)]
pub(super) enum Source {
    Counter(Counter),
    Latency,
    Busy,
}

pub(super) struct Strip {
    pub(super) name: &'static str,
    pub(super) group: Group,
    pub(super) source: Source,
}

impl Strip {
    pub(super) fn value(&self, m: &Minute) -> u16 {
        match self.source {
            Source::Counter(counter) => m.get(counter).or(m.device.get(counter)).unwrap_or(0),
            Source::Latency => m.device.latency_max.unwrap_or(0),
            Source::Busy => m.noise.map_or(0, |n| n.busy),
        }
    }

    pub(super) fn scale(&self, top: u16) -> String {
        match self.source {
            Source::Counter(_) => top.to_string(),
            Source::Latency => minute_latency_scale(top),
            Source::Busy => share(top),
        }
    }
}

pub(super) const STRIPS: [Strip; 5] = [
    Strip {
        name: "busy",
        group: Group::Rf,
        source: Source::Busy,
    },
    Strip {
        name: "losses",
        group: Group::Rf,
        source: Source::Counter(Counter::LinkLosses),
    },
    Strip {
        name: "gaps",
        group: Group::Rf,
        source: Source::Counter(Counter::Gaps),
    },
    Strip {
        name: "dropped",
        group: Group::Delivery,
        source: Source::Counter(Counter::Dropped),
    },
    Strip {
        name: "latency",
        group: Group::Delivery,
        source: Source::Latency,
    },
];

pub(super) fn strips(
    protocol: Option<Protocol>,
    group: Group,
) -> impl Iterator<Item = &'static Strip> {
    STRIPS.iter().filter(move |strip| {
        if strip.group != group {
            return false;
        }
        let Source::Counter(counter) = strip.source else {
            return true;
        };
        match protocol {
            Some(p) => p.counts(counter),
            None => Protocol::ALL.iter().all(|p| p.counts(counter)),
        }
    })
}

pub(super) fn panel_rows(rf: usize, delivery: usize) -> [Constraint; 5] {
    [
        Constraint::Min(CHART_MIN_ROWS),
        Constraint::Length(rf as u16),
        Constraint::Length(DIVIDER_ROWS),
        Constraint::Length(delivery as u16),
        Constraint::Length(TIME_AXIS_ROWS),
    ]
}

pub(super) fn history_min_rows(protocol: Option<Protocol>) -> u16 {
    let rows: u16 = panel_rows(
        strips(protocol, Group::Rf).count(),
        strips(protocol, Group::Delivery).count(),
    )
    .iter()
    .map(|row| match row {
        Constraint::Min(n) | Constraint::Length(n) => *n,
        _ => panic!("a panel row needs a fixed minimum"),
    })
    .sum();
    // The legend's divider and the bottom border.
    DIVIDER_ROWS + 1 + rows
}

/// A frame's title or caption, spaced off the border on both sides.
pub(super) fn padded<'a>(title: impl Into<Line<'a>>) -> Line<'a> {
    let mut line = title.into();
    line.spans.insert(0, Span::raw(" "));
    line.spans.push(Span::raw(" "));
    line
}

pub(super) fn status_row(
    label: &str,
    spans: impl IntoIterator<Item = Span<'static>>,
) -> Line<'static> {
    Line::from_iter(std::iter::once(Span::raw(status_label(label))).chain(spans))
}

pub(super) fn link_color(health: LinkHealth) -> Color {
    match health {
        LinkHealth::Connected => Color::Green,
        LinkHealth::Waiting => Color::Yellow,
        LinkHealth::NotPaired | LinkHealth::RadioFailed => Color::Red,
    }
}

pub(super) fn link_icon(health: LinkHealth) -> char {
    match health {
        LinkHealth::Connected => '●',
        LinkHealth::Waiting => '○',
        LinkHealth::NotPaired => '·',
        LinkHealth::RadioFailed => '⚠',
    }
}

/// No mouse symbol renders at one cell in every terminal font.
pub(super) fn kind_icon(kind: DeviceKind) -> Option<char> {
    match kind {
        DeviceKind::Keyboard => Some('⌨'),
        DeviceKind::Mouse => None,
    }
}

pub(super) fn signal_color(dbm: i8) -> Color {
    match dbm {
        SIGNAL_GOOD_DBM.. => Color::Green,
        SIGNAL_WEAK_DBM.. => Color::Yellow,
        _ => Color::Red,
    }
}

pub(super) fn role_style(role: ChannelRole) -> Style {
    match role {
        ChannelRole::Current => Style::new().add_modifier(Modifier::REVERSED),
        ChannelRole::Paired => BOLD,
        ChannelRole::Other => Style::new(),
    }
}

pub(super) fn channel_spans(s: &Status) -> Vec<Span<'static>> {
    let mut channels = s.keyboard_channels();
    if let Err(at) = channels.binary_search(&s.channel) {
        channels.insert(at, s.channel);
    }
    let mut spans = Vec::new();
    for channel in channels {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            channel.to_string(),
            role_style(channel_role(channel, s)),
        ));
    }
    spans
}

/// A chart line joins neighboring points, so each minute without a reading ends a run.
pub(super) fn dbm_runs(shown: &[(u32, Minute)], pick: MinuteDbm) -> Vec<Vec<(f64, f64)>> {
    let points: Vec<Option<(f64, f64)>> = shown
        .iter()
        .enumerate()
        .map(|(x, (_, minute))| {
            pick(minute).map(|dbm| (x as f64, f64::from(dbm.clamp(DBM_FLOOR, DBM_CEILING))))
        })
        .collect();
    points
        .split(Option::is_none)
        .filter(|run| !run.is_empty())
        .map(|run| run.iter().flatten().copied().collect())
        .collect()
}

/// The row the chart's canvas plots a reading on.
pub(super) fn dbm_row(dbm: i8, rows: u16) -> Option<usize> {
    let mut canvas = Context::new(1, rows, [0.0, 1.0], DBM_BOUNDS, DBM_MARKER);
    let (_, dot) = Painter::from(&mut canvas).get_point(0.0, f64::from(dbm))?;
    Some(dot / 4)
}

/// Rounds each bar up, so a nonzero value never draws blank beside a much larger one.
pub(super) fn bar_strip(values: &[u16]) -> (u16, String) {
    use symbols::bar::*;
    const BARS: [&str; 8] = [
        ONE_EIGHTH,
        ONE_QUARTER,
        THREE_EIGHTHS,
        HALF,
        FIVE_EIGHTHS,
        THREE_QUARTERS,
        SEVEN_EIGHTHS,
        FULL,
    ];
    let top = values.iter().copied().max().unwrap_or(0);
    let strip = values
        .iter()
        .map(|&v| match v {
            0 => " ",
            _ => BARS[(u32::from(v) * 8).div_ceil(u32::from(top)) as usize - 1],
        })
        .collect();
    (top, strip)
}

pub(super) const MINUTE_TICK: char = '╵';

pub(super) fn time_axis(boot: DateTime<Local>, shown: &[(u32, Minute)]) -> String {
    let at = |column: usize| {
        (boot + TimeDelta::minutes(i64::from(shown[column].0)))
            .format(CLOCK)
            .to_string()
    };
    let Some(last) = shown.len().checked_sub(1) else {
        return String::new();
    };
    let first = at(0);
    let span = 1 + first.len();
    let apart = |left: usize, right: usize| left + span + 2 <= right;
    let last_start = shown
        .len()
        .checked_sub(span)
        .filter(|start| apart(0, *start));
    let middle = shown.len() / 2;
    let show_middle = apart(0, middle) && last_start.is_none_or(|l| apart(middle, l));
    let labels = [
        Some((0, format!("{MINUTE_TICK}{first}"))),
        show_middle.then(|| (middle, format!("{MINUTE_TICK}{}", at(middle)))),
        last_start.map(|start| (start, format!("{}{MINUTE_TICK}", at(last)))),
    ];
    labels
        .into_iter()
        .flatten()
        .fold(String::new(), |line, (start, label)| {
            format!("{line:start$}{label}")
        })
}

pub(super) fn legend<N: Into<std::borrow::Cow<'static, str>>>(
    title: &'static str,
    glyph: &'static str,
    keys: impl IntoIterator<Item = (N, Color)>,
) -> Line<'static> {
    Line::from_iter(
        [Span::raw(title)]
            .into_iter()
            .chain(keys.into_iter().flat_map(|(name, color)| {
                [
                    Span::raw("  "),
                    Span::styled(glyph, Style::default().fg(color)),
                    Span::raw(name),
                ]
            })),
    )
}

pub(super) fn role_color(role: ChannelRole) -> Color {
    match role {
        ChannelRole::Current => Color::Green,
        ChannelRole::Paired => Color::Yellow,
        ChannelRole::Other => Color::Gray,
    }
}

pub(super) use crate::style::BOLD;

pub(super) fn terminal_title(status: Option<&Status>) -> String {
    match status {
        Some(s) => [crate::PRODUCT, s.protocol().name(), state_name(s)].join(TITLE_SEPARATOR),
        None => [crate::PRODUCT, "disconnected"].join(TITLE_SEPARATOR),
    }
}

fn offer_spans(offer: &Offer) -> Vec<Span<'static>> {
    let (joint, installs) = match offer {
        Offer::Update(seen::Behind::Firmware(to) | seen::Behind::Both(to)) => (" → ", version(*to)),
        Offer::Update(seen::Behind::Bootloader) | Offer::Convert => {
            (", ", "new bootloader".to_string())
        }
        Offer::SetUp | Offer::Udev => return Vec::new(),
    };
    let mut spans = vec![Span::raw(joint)];
    spans.extend(key_hint(UPDATE_KEY, &installs).spans);
    spans
}

pub(super) fn dongle_title(
    shown: Option<(&Status, &Running)>,
    offer: Option<&Offer>,
    board: Option<&str>,
) -> Line<'static> {
    let mut title = Line::from(crate::PRODUCT);
    if let Some((s, running)) = shown {
        title.push_span(Span::raw(format!(
            " {}",
            version(running.identity.firmware_version)
        )));
        title
            .spans
            .extend(offer.map(offer_spans).unwrap_or_default());
        title.push_span(Span::raw(TITLE_SEPARATOR));
        let protocol = Span::styled(s.protocol().name(), BOLD.fg(protocol_color(s.protocol())));
        title
            .spans
            .extend(keyed(PROTOCOL_KEY, protocol.into()).spans);
    }
    if let Some(board) = board {
        title.push_span(Span::raw(format!("{TITLE_SEPARATOR}{board}")));
    }
    title
}

pub(super) fn toned_line(parts: Vec<(String, Tone)>) -> Line<'static> {
    Line::from_iter(parts.into_iter().map(|(text, tone)| toned(text, tone)))
}

pub(super) fn toned(text: String, tone: Tone) -> Span<'static> {
    match tone {
        Tone::Number => key_span(text),
        _ => Span::styled(text, tone_style(tone)),
    }
}

/// `place` is the panel's place among the devices of its kind and their count.
pub(super) fn device_title(
    s: &Status,
    d: &SlotStatus,
    place: Option<(usize, usize)>,
) -> Line<'static> {
    let mut title = device_name(s, d, place);
    if let Some(b) = d.held.as_ref().and_then(|dev| dev.battery) {
        title.push_span(Span::raw(format!("{TITLE_SEPARATOR}{}", battery(b))));
    }
    title
}

pub(super) fn keyed(key: impl std::fmt::Display, mut title: Line<'static>) -> Line<'static> {
    title.spans.insert(0, key_span(format!("{key} ")));
    title
}

fn device_name(s: &Status, d: &SlotStatus, place: Option<(usize, usize)>) -> Line<'static> {
    let kind = s.kind_name(d.slot);
    let mut kind = match s.kind(d.slot).and_then(kind_icon) {
        Some(icon) => format!("{icon} {kind}"),
        None => kind.to_string(),
    };
    if let Some((at, of)) = place {
        kind.push_str(&format!(" {at} of {of}"));
    }
    let mut parts = vec![(kind, Tone::Plain)];
    if let Some(dev) = &d.held
        && let Some(name) = &dev.name
    {
        parts.push((TITLE_SEPARATOR.into(), Tone::Plain));
        parts.extend(name_parts(name, dev.pairing.is_some_and(|p| p.bolt)));
    }
    toned_line(parts)
}

/// The device a lone card hides, after the `key` that shows it: its kind alone where the whole
/// title takes more than `room` columns.
pub(super) fn hidden_title(
    s: &Status,
    d: &SlotStatus,
    place: Option<(usize, usize)>,
    key: char,
    room: usize,
) -> Line<'static> {
    let health = s
        .slot(d.slot)
        .map_or(LinkHealth::NotPaired, |slot| slot_health(s, slot));
    let title = |name: Line<'static>| {
        let mut title = keyed(key, name);
        title.push_span(Span::styled(
            format!(" {}", link_icon(health)),
            Style::new().fg(link_color(health)),
        ));
        padded(title)
    };
    let whole = title(device_name(s, d, place));
    if whole.width() <= room {
        whole
    } else {
        title(s.kind_name(d.slot).into())
    }
}

pub(super) fn panels_fitting(width: u16) -> usize {
    usize::from(width / PANEL_MIN_WIDTH).max(1)
}

/// The rows about the dongle itself, the same in every protocol. `pairing_hidden` is set while the
/// pairing box is hidden, which the pairing key brings back.
fn dongle_lines(s: &Status, pairing_hidden: bool) -> Vec<Line<'static>> {
    let dongle = format!(
        "usb {}{SEPARATOR}up {}",
        usb_state(s.usb_live, s.usb_suspended),
        uptime(s.uptime_ms)
    );
    let open = match &s.pairing_window {
        PairingWindow::Closed => None,
        PairingWindow::Open { .. } | PairingWindow::Picking { .. } => Some("open".to_string()),
        PairingWindow::Pairing => Some("device pairing".to_string()),
        PairingWindow::Picked { name, .. } => Some(shown_name(name.as_deref()).to_string()),
        PairingWindow::PasskeyAwaited(a) => Some(waits_for_passkey(waiting_device(a))),
    }
    .map(|label| match s.pairing_window.closes_in() {
        Some(left) => format!("◉ {label}, {} s left", left.as_secs()),
        None => format!("◉ {label}"),
    });
    let (state, key_does) = match open {
        None => (Span::raw("closed"), Some("open pairing")),
        Some(open) => (
            Span::styled(open, Style::new().fg(Color::Cyan)),
            pairing_hidden.then_some("show"),
        ),
    };
    let mut pairing = vec![state];
    if let Some(does) = key_does {
        pairing.push(Span::raw(" ("));
        pairing.extend(key_hint(PAIR_KEY, does).spans);
        pairing.push(Span::raw(")"));
    }
    vec![
        status_row("dongle", [Span::raw(dongle)]),
        status_row("pairing", pairing),
    ]
}

/// The rows the protocol sets alike for every device, none in Bluetooth mode.
fn protocol_lines(s: &Status) -> Vec<Line<'static>> {
    let mut rows = Vec::new();
    if s.protocol().has_esb() {
        let mut channels = channel_spans(s);
        channels.insert(0, key_span(CHANNEL_DOWN_KEY));
        channels.push(key_span(CHANNEL_UP_KEY));
        rows.push(status_row("channels", channels));
    }
    if let Some(rating) = protocol_security(s.protocol()) {
        rows.push(status_row("security", [toned(rating.into(), Tone::Weak)]));
    }
    rows
}

/// The dongle box's columns in a box `width` wide inside its borders: the protocol's rows beside
/// the dongle's where both fit, under them elsewhere.
pub(super) fn dongle_columns(
    status: Option<&Status>,
    pairing_hidden: bool,
    width: u16,
) -> [Vec<Line<'static>>; 2] {
    let Some(s) = status else {
        return [vec![Line::from("disconnected")], Vec::new()];
    };
    let mut dongle = dongle_lines(s, pairing_hidden);
    let protocol = protocol_lines(s);
    if width >= DONGLE_COLUMN + COLUMN_GAP + PROTOCOL_COLUMN {
        return [dongle, protocol];
    }
    dongle.extend(protocol);
    [dongle, Vec::new()]
}

/// Draws `dongle_columns`, the second whole, and in line with the second panel where that leaves it
/// room.
pub(super) fn draw_dongle_columns(
    f: &mut Frame,
    area: Rect,
    [dongle, protocol]: [Vec<Line<'static>>; 2],
) {
    let Some(longest) = protocol.iter().map(Line::width).max() else {
        f.render_widget(Paragraph::new(dongle), area);
        return;
    };
    let longest = u16::try_from(longest).unwrap_or(u16::MAX);
    // Two borders stand between the texts of adjacent panels.
    let panel = area.width.saturating_sub(2) / 2;
    let second = Constraint::Length(panel.max(PROTOCOL_COLUMN).max(longest));
    let [left, right] = Layout::horizontal([Constraint::Fill(1), second])
        .spacing(COLUMN_GAP)
        .areas(area);
    f.render_widget(Paragraph::new(dongle), left);
    f.render_widget(Paragraph::new(protocol), right);
}

pub(super) fn device_rows(protocol: Option<Protocol>) -> u16 {
    2 + u16::from(protocol.is_some_and(|p| protocol_security(p).is_none()))
}

pub(super) fn slot_lines(
    status: Option<&Status>,
    device: Option<&SlotStatus>,
) -> Vec<Line<'static>> {
    let Some(s) = status else {
        return Vec::new();
    };
    let slot = device.and_then(|d| s.slot(d.slot));
    let (state, health) = match slot {
        Some(slot) => (slot_state(s, slot), slot_health(s, slot)),
        None => (state_name(s), link_health(s)),
    };
    let mut link = vec![Span::styled(
        format!("{} {state}", link_icon(health)),
        Style::new().fg(link_color(health)),
    )];
    let held = device.and_then(|d| d.held.as_ref());
    let connected = slot.is_some_and(|slot| slot.connected);
    if let Some(dbm) = held.and_then(|dev| dev.signal).filter(|_| connected) {
        link.extend([
            Span::raw(SEPARATOR),
            Span::styled(format!("{dbm} dBm"), Style::new().fg(signal_color(dbm))),
        ]);
    }
    if let Some(l) = held.and_then(|dev| dev.link) {
        link.extend([
            Span::raw(SEPARATOR),
            Span::raw(crate::format::params_short(&l.params)),
        ]);
    }
    let mut rows = vec![status_row("link", link)];
    if let Some(p) = held.and_then(|dev| dev.pairing) {
        rows.push(status_row(
            "security",
            [toned(pairing(p), Tone::Pairing(p))],
        ));
    }
    if connected && let Some(dev) = held {
        rows.push(status_row("latency", vec![Span::raw(latency(dev.latency))]));
    }
    rows
}

fn draw_strips(
    f: &mut Frame,
    labels: Rect,
    bars_area: Rect,
    strips: &[&Strip],
    shown: &[(u32, Minute)],
) {
    let mut names = Vec::new();
    let mut scales = Vec::new();
    let mut bars = Vec::new();
    for strip in strips {
        let values: Vec<u16> = shown.iter().map(|(_, m)| strip.value(m)).collect();
        let (top, bar) = bar_strip(&values);
        names.push(Line::from(strip.name));
        scales.push(match top {
            0 => Line::default(),
            _ => Line::from(strip.scale(top)),
        });
        bars.push(Line::from(bar));
    }
    f.render_widget(Paragraph::new(names), labels);
    f.render_widget(Paragraph::new(scales).right_aligned(), labels);
    f.render_widget(Paragraph::new(bars), bars_area);
}

/// A rule across a card, with `caption` where a border holds a title.
fn divider(caption: Line<'static>, width: u16) -> Line<'static> {
    let dim = |text: String| Span::styled(text, Style::new().add_modifier(Modifier::DIM));
    let mut line = padded(caption);
    let rest = usize::from(width).saturating_sub(1 + line.width());
    line.spans.insert(0, dim("─".into()));
    line.push_span(dim("─".repeat(rest)));
    line
}

/// The chart's legend, after the keys that scroll it where `keys` is set.
pub(super) fn signal_legend(keys: bool) -> Line<'static> {
    let line = legend(
        "signal dBm",
        "━ ",
        SIGNAL_LINES
            .iter()
            .rev()
            .map(|&(name, color, _)| (name, color)),
    );
    if keys {
        keyed(HISTORY_KEYS, line)
    } else {
        line
    }
}

/// Whether a card `width` wide has room for the chart's keys beside its whole legend.
pub(super) fn history_keys_fit(width: u16) -> bool {
    // The borders, and the rule and the blank before the legend.
    signal_legend(true).width() + 4 <= usize::from(width)
}

/// Draws the part of a device's card under its rows, whose borders the rows' box continues, with
/// the keys that scroll it where `keys` is set.
pub(super) fn draw_history(
    f: &mut Frame,
    area: Rect,
    history: Option<&History>,
    slot: Option<&SlotHistory>,
    keys: bool,
) -> usize {
    let protocol = history.map(|h| h.status.protocol());
    let rf: Vec<&Strip> = strips(protocol, Group::Rf).collect();
    let delivery: Vec<&Strip> = strips(protocol, Group::Delivery).collect();
    let block = Block::new().borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM);
    let [legend_row, inner] =
        Layout::vertical([Constraint::Length(DIVIDER_ROWS), Constraint::Fill(1)])
            .areas(block.inner(area));
    f.render_widget(block, area);
    f.render_widget(divider(signal_legend(keys), legend_row.width), legend_row);
    let [gutter, axis_line, plot] = Layout::horizontal([
        Constraint::Length(GUTTER),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(inner);
    let rows = Layout::vertical(panel_rows(rf.len(), delivery.len()));
    let [dbm_labels, rf_labels, _, delivery_labels, _] = rows.areas(gutter);
    let [chart_axis, _, _, _, _] = rows.areas(axis_line);
    let [chart, rf_bars, _, delivery_bars, axis] = rows.areas(plot);
    let [_, _, busy_row, _, _] = rows.areas(inner);

    let width = usize::from(plot.width);
    let (shown, boot): (&[(u32, Minute)], _) = match (history, slot) {
        (Some(history), Some(slot)) => {
            let minutes = &slot.minutes;
            let end = minutes.len().saturating_sub(history.scrolled(width));
            (&minutes[end.saturating_sub(width)..end], Some(history.boot))
        }
        _ => (&[], None),
    };

    let runs: Vec<_> = SIGNAL_LINES
        .iter()
        .map(|(_, color, pick)| (*color, dbm_runs(shown, *pick)))
        .collect();
    let datasets: Vec<Dataset> = runs
        .iter()
        .flat_map(|(color, runs)| {
            runs.iter().map(|run| {
                Dataset::default()
                    .marker(DBM_MARKER)
                    .graph_type(GraphType::Line)
                    .style(Style::default().fg(*color))
                    .data(run)
            })
        })
        .collect();
    f.render_widget(
        Chart::new(datasets)
            .x_axis(Axis::default().bounds([0.0, width.saturating_sub(1).max(1) as f64]))
            .y_axis(Axis::default().bounds(DBM_BOUNDS)),
        chart,
    );
    f.render_widget(Block::new().borders(Borders::LEFT), chart_axis);
    let mut label_rows = vec![Line::default(); usize::from(dbm_labels.height)];
    for dbm in DBM_LABELS {
        if let Some(row) = dbm_row(dbm, dbm_labels.height).and_then(|r| label_rows.get_mut(r)) {
            *row = Line::from(dbm.to_string());
        }
    }
    f.render_widget(Paragraph::new(label_rows).right_aligned(), dbm_labels);

    draw_strips(f, rf_labels, rf_bars, &rf, shown);
    let caption = Span::styled(
        format!("busy: readings at {BUSY_DBM} dBm or louder"),
        Style::new().add_modifier(Modifier::DIM),
    );
    f.render_widget(divider(caption.into(), busy_row.width), busy_row);
    draw_strips(f, delivery_labels, delivery_bars, &delivery, shown);

    if let Some(boot) = boot {
        f.render_widget(Paragraph::new(time_axis(boot, shown)), axis);
    }
    width
}

pub(super) fn draw_noise(f: &mut Frame, area: Rect, noise: &[NoiseChannel], s: &Status) {
    let reachable = s.keyboard_channels();
    let bars: Vec<Bar> = noise
        .iter()
        .map(|c| {
            let mut style = Style::new().fg(role_color(channel_role(c.channel, s)));
            if !reachable.contains(&c.channel) {
                style = style.add_modifier(Modifier::DIM);
            }
            Bar::default()
                .value(u64::from(noise_level(c.loudest)))
                .style(style)
                .text_value(String::new())
        })
        .collect();
    let [chart, ruler] = Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(area);
    let block = Block::bordered()
        .title(padded(legend(
            "loudest per channel",
            "━ ",
            [ChannelRole::Current, ChannelRole::Paired]
                .into_iter()
                .filter_map(|role| role.label().map(|name| (name, role_color(role)))),
        )))
        .title_bottom(padded(Line::from_iter([
            Span::raw("▲ BLE advertising  ├─┤ Wi-Fi 1/6/11  "),
            Span::styled(
                "dim: no move reaches",
                Style::new().add_modifier(Modifier::DIM),
            ),
        ])));
    let bars_area = block.inner(chart);
    f.render_widget(
        BarChart::default()
            .block(block)
            .bar_width(1)
            .bar_gap(0)
            .data(BarGroup::default().bars(&bars)),
        chart,
    );
    let first = noise.first().map_or(0, |c| c.channel);
    let count = u8::try_from(noise.len()).unwrap_or(u8::MAX);
    let under_bars = Rect::new(bars_area.x, ruler.y, bars_area.width, 1);
    f.render_widget(Paragraph::new(noise_ruler(first, count)), under_bars);
}

/// Splits `room` cells among the buckets by their share of the readings, giving each non-empty
/// bucket at least one cell; a row too narrow for that keeps the loudest.
pub(super) fn band_cells(buckets: &[u32; NOISE_BUCKETS], room: usize) -> [usize; NOISE_BUCKETS] {
    let mut cells = [0; NOISE_BUCKETS];
    let present: Vec<usize> = (0..NOISE_BUCKETS).filter(|&b| buckets[b] > 0).collect();
    if room <= present.len() {
        for &b in present.iter().rev().take(room) {
            cells[b] = 1;
        }
        return cells;
    }
    let spare = (room - present.len()) as u64;
    let total: u64 = buckets.iter().map(|&b| u64::from(b)).sum();
    let mut remainders = Vec::new();
    for &b in &present {
        let scaled = spare * u64::from(buckets[b]);
        cells[b] = 1 + (scaled / total) as usize;
        remainders.push((scaled % total, b));
    }
    remainders.sort_by_key(|x| std::cmp::Reverse(x.0));
    let left = room - cells.iter().sum::<usize>();
    for &(_, b) in remainders.iter().take(left) {
        cells[b] += 1;
    }
    cells
}

pub(super) const BAND_COLORS: [Color; NOISE_BUCKETS] = [
    Color::DarkGray,
    Color::Blue,
    Color::Green,
    Color::Yellow,
    Color::Indexed(208),
    Color::Red,
];

pub(super) fn band_legend() -> Line<'static> {
    let mut line = legend(
        "noise by level",
        "█ ",
        (0..).map(bucket_label).zip(BAND_COLORS),
    );
    line.push_span(Span::styled(
        "  gray: few readings",
        Style::default().fg(Color::DarkGray),
    ));
    line
}

pub(super) fn draw_moves(f: &mut Frame, area: Rect, w: &Watch, s: &Status) {
    let block = Block::bordered()
        .title(padded(band_legend()))
        .title_bottom(padded(watch_summary(w)));
    let width = usize::from(block.inner(area).width);
    let lines: Vec<Line> = w
        .channels
        .iter()
        .map(|c| {
            let color = if w.too_few(c) {
                Color::DarkGray
            } else {
                role_color(watch_role(c.channel, w, s))
            };
            let label = Span::styled(
                format!("{:>3}  {:>7}  ", c.channel, counted_share(w.counted(c))),
                Style::default().fg(color),
            );
            let room = width.saturating_sub(label.width());
            let bands = band_cells(&c.buckets, room)
                .into_iter()
                .zip(BAND_COLORS)
                .map(|(cells, color)| Span::styled("█".repeat(cells), Style::default().fg(color)));
            Line::from_iter([label].into_iter().chain(bands))
        })
        .collect();
    f.render_widget(Paragraph::new(lines).block(block), area);
}

pub(super) fn draw_devices(f: &mut Frame, area: Rect, devices: &[StoredDevice], status: &Status) {
    let block = Block::bordered().title(padded("stored devices; a device's number forgets it"));
    let lines: Vec<Line> = device_lines(devices, &status.slots)
        .into_iter()
        .map(|l| toned_line(l.parts()))
        .collect();
    f.render_widget(Paragraph::new(lines).block(block), area);
}

pub(super) fn draw_events(f: &mut Frame, area: Rect, history: Option<&History>) -> usize {
    let rows = usize::from(area.height.saturating_sub(2));
    let Some(history) = history else {
        f.render_widget(Block::bordered().title(padded("events")), area);
        return rows;
    };
    let events = &history.events;
    let shown = events_window(events, history.events_top, rows);
    let mut title = Line::from("events");
    if !shown.is_empty() && shown.len() < events.len() {
        title = keyed("↑/↓", title);
    }
    if shown.end != events.len() {
        title.push_span(Span::raw(format!(
            ", {}–{} of {} (",
            events.len() - shown.end + 1,
            events.len() - shown.start,
            events.len()
        )));
        title.push_span(key_span("home"));
        title.push_span(Span::raw(" for newest)"));
    }
    let items: Vec<ListItem> = shown
        .rev()
        .map(|i| {
            let at = history.boot + TimeDelta::milliseconds(events[i].1.time_ms as i64);
            ListItem::new(format!(
                "{}  {}",
                at.format(CLOCK),
                describe_listed_event(events, i, &history.status, &history.devices)
            ))
        })
        .collect();
    f.render_widget(
        List::new(items).block(Block::bordered().title(padded(title))),
        area,
    );
    rows
}

/// Green for a dongle's firmware as the build carries it, yellow for older.
fn version_style(seen: &Seen, carried: Option<&Carried>) -> Style {
    let (
        Seen::Dongle {
            identity, speaks, ..
        },
        Some(carried),
    ) = (seen, carried)
    else {
        return Style::new();
    };
    match seen::firmware_against(identity.as_ref(), speaks, carried) {
        Ordering::Less => Style::new().fg(Color::Yellow),
        Ordering::Equal => Style::new().fg(Color::Green),
        Ordering::Greater => Style::new(),
    }
}

fn protocol_style(seen: &Seen) -> Style {
    seen.protocol()
        .map_or(Style::new(), |p| tone_style(Tone::Protocol(p)))
}

/// Where some boards open and others do not, each group stands under a heading. `rows` must list
/// those that open first.
///
/// An offer wider than what its row leaves at `width` continues on lines of its own, under its
/// column, breaking only between its parts.
pub(super) fn list_lines(
    rows: &[Row],
    at: usize,
    carried: Option<&Carried>,
    width: usize,
) -> Vec<Line<'static>> {
    let cells: Vec<([String; 4], Vec<String>)> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            (
                [
                    (i + 1).to_string(),
                    row.name(),
                    row.runs(),
                    row.protocol().to_string(),
                ],
                standing(&row.seen, carried).parts(),
            )
        })
        .collect();
    let widest = |column: usize| {
        cells
            .iter()
            .map(|(c, _)| c[column].chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths = [widest(0), widest(1), widest(2), widest(3)];
    let opening = rows.partition_point(Row::opens);
    let grouped = opening > 0 && opening < rows.len();
    let heading = |text| Line::styled(text, Style::new().add_modifier(Modifier::DIM));
    cells
        .iter()
        .enumerate()
        .flat_map(|(i, ([n, name, runs, protocol], offer))| {
            let row = &rows[i];
            let marker = if i == at { '▸' } else { ' ' };
            let lead = format!(
                " {marker} {n:>w0$}  {name:<w1$}  ",
                w0 = widths[0],
                w1 = widths[1],
            );
            let runs = format!("{runs:<w2$}", w2 = widths[2]);
            let protocol = format!("{protocol:<w3$}", w3 = widths[3]);
            let gap = "  ";
            let indent = [&lead, &runs, gap, &protocol, gap]
                .map(|t| t.chars().count())
                .iter()
                .sum();
            let mut parts = flow(with_commas(offer), " ", width.saturating_sub(indent))
                .into_iter()
                .map(|l| l.to_string());
            let first = parts.next().unwrap_or_default();
            let style = if i == at { BOLD } else { Style::new() };
            let row_line = Line::from(vec![
                Span::raw(lead),
                Span::styled(runs, version_style(&row.seen, carried)),
                Span::raw(gap),
                Span::styled(protocol, protocol_style(&row.seen)),
                Span::raw(gap),
                Span::raw(first),
            ]);
            let above = match i {
                0 if grouped => vec![heading(" Ready to open")],
                _ if grouped && i == opening => vec![
                    Line::default(),
                    heading(" Cannot be opened by the tool as is"),
                ],
                _ => Vec::new(),
            };
            let board = [row_line]
                .into_iter()
                .chain(parts.map(|p| Line::from(format!("{:indent$}{p}", ""))))
                .map(|line| line.style(style));
            above.into_iter().chain(board).collect::<Vec<_>>()
        })
        .collect()
}

pub(super) fn draw_list(
    f: &mut Frame,
    area: Rect,
    rows: &[Row],
    at: usize,
    carried: Option<&Carried>,
    note: Option<&str>,
) {
    let lines = match note {
        Some(note) => flow(words(note), " ", usize::from(area.width.saturating_sub(4)))
            .into_iter()
            .map(indented)
            .collect(),
        None => list_lines(rows, at, carried, usize::from(area.width.saturating_sub(2))),
    };
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(padded("Boards"))),
        area,
    );
}

/// A part of a board screen: prose wraps, a command keeps its line.
pub(super) enum Said {
    Prose(String),
    /// Prose ending in what the enter key does, after `before`.
    Enter {
        before: Option<String>,
        does: &'static str,
    },
    Command(String),
    /// One of the things to pick, with the number that picks it.
    Pick(usize, String),
}

/// Why the last thing done to the board failed.
pub(super) enum Failure {
    Error(String),
    /// The installer refused the conversion, which can be tried again.
    ConversionRefused,
}

impl Failure {
    pub(super) fn text(&self) -> String {
        match self {
            Failure::Error(text) => text.clone(),
            Failure::ConversionRefused => format!("{}.", sentence(crate::convert::REFUSED)),
        }
    }

    fn said(&self) -> Said {
        match self {
            Failure::Error(text) => Said::Prose(text.clone()),
            Failure::ConversionRefused => Said::Enter {
                before: Some(format!("{};", sentence(crate::convert::REFUSED))),
                does: "tries again.",
            },
        }
    }
}

/// That this tool cannot work with the firmware a dongle runs.
pub(super) fn misfit(identity: Option<&Identity>, mismatch: VersionMismatch) -> String {
    let age = if mismatch.tool_behind() { "new" } else { "old" };
    let version = firmware_version(identity);
    let runs = match identity {
        Some(_) => format!("{version} is"),
        None => format!("is from {version},"),
    };
    format!("The dongle's firmware {runs} too {age} for this tool to work with.")
}

pub(super) const NO_FIRMWARE: &str =
    "This build of spare-dongle carries no firmware; spare-dongle flash <file> writes one.";

/// What a board that does not run SpareDongle speaking this tool's diagnostic protocol needs.
fn board_says(row: &Row, carried: Option<&Carried>, converts: bool) -> Vec<Said> {
    let prose = |text: &str| Said::Prose(text.to_string());
    let enter = |does| Said::Enter { before: None, does };
    let runs = row.seen.runs();
    let runs = runs.as_ref();
    match standing(&row.seen, carried) {
        Standing::CantReach => vec![
            prose("Linux needs a udev rule for this board:"),
            Said::Command(udev_command()),
        ],
        Standing::CantTell | Standing::ToolBehind
            if let Some(Runs::Loader {
                shown: Shown::Unnamed(why),
                ..
            }) = runs =>
        {
            vec![Said::Prose(sentence(why.reason()))]
        }
        // A board without a serial is never followed, and a dongle opens its live view or a box
        // over the list.
        Standing::NoSerial
        | Standing::Current
        | Standing::Ahead
        | Standing::Behind(_)
        | Standing::TooOld(_)
        | Standing::ToolBehind
        | Standing::Unknown => Vec::new(),
        Standing::CantTell => vec![prose(
            "The dongle's reply does not read, so the tool cannot tell which board it is; \
             spare-dongle flash --board <board> rewrites its firmware.",
        )],
        Standing::SetUp => {
            let waits = if let Some(Runs::Loader { factory: true, .. }) = runs {
                "The board runs its factory program."
            } else {
                "The board waits in its bootloader."
            };
            let how = if carried.is_some() {
                enter("sets it up.")
            } else {
                prose(NO_FIRMWARE)
            };
            vec![prose(waits), how]
        }
        Standing::Convert => {
            let firmware = match &row.seen {
                Seen::Dongle { identity, .. } => Some(Said::Prose(format!(
                    "Firmware {}.",
                    firmware_version(identity.as_ref())
                ))),
                _ => None,
            };
            let stops = runs.and_then(crate::convert::stops).map(prose);
            let how = if converts {
                enter("converts it.")
            } else {
                prose(
                    "This build of spare-dongle carries no installer; spare-dongle flash \
                     <installer> converts it.",
                )
            };
            firmware
                .into_iter()
                .chain([prose(
                    "SpareDongle runs under its own bootloader. Converting installs it, takes \
                     about 20 seconds, and the board comes back as a new board.",
                )])
                .chain(stops)
                .chain([prose("Keep the board plugged in until it is back."), how])
                .collect()
        }
    }
}

/// Each part but the last with the comma that ends it, so text wrapped between them reads as one.
fn with_commas(parts: &[String]) -> impl Iterator<Item = String> + '_ {
    let last = parts.len().saturating_sub(1);
    parts.iter().enumerate().map(move |(i, part)| {
        if i < last {
            format!("{part},")
        } else {
            part.clone()
        }
    })
}

/// Each part of an update, with the version it changes from where the firmware reports it.
pub(super) fn update_part_list(
    identity: Option<&crate::protocol::Identity>,
    behind: seen::Behind,
    carried: &Carried,
) -> Vec<String> {
    let (to_version, revision) = carried.bootloader;
    let to_loader = crate::format::bootloader_name(&crate::protocol::Bootloader::SpareDongle {
        version: to_version,
        revision,
    });
    let bootloader = match identity {
        Some(i) => format!(
            "bootloader {} → {to_loader}",
            crate::format::bootloader_name(&i.bootloader)
        ),
        None => format!("bootloader {to_loader}"),
    };
    let firmware =
        |to: [u8; 3]| format!("firmware {} → {}", firmware_version(identity), version(to));
    match behind {
        seen::Behind::Firmware(to) => vec![firmware(to)],
        // The bootloader update overwrites the firmware, so the firmware goes on again after it.
        seen::Behind::Bootloader => vec![
            bootloader,
            format!("firmware {} written again", version(carried.firmware)),
        ],
        seen::Behind::Both(to) => vec![bootloader, firmware(to)],
    }
}

/// What the runner does first with a board of `kind`, before it reports a step.
pub(super) fn progress_start(kind: &crate::board::Kind) -> String {
    match kind {
        crate::board::Kind::Bootloader(..) => "Checking the board",
        crate::board::Kind::Dongle | crate::board::Kind::Factory(_) => {
            "Restarting into the bootloader"
        }
    }
    .into()
}

/// What the runner is doing, as the progress screen shows it.
pub(super) fn progress(step: &flashing::Step) -> String {
    crate::format::sentence(&crate::format::flash_step(step))
}

/// The whole screen while a flash runs, which takes no keys.
pub(super) fn draw_progress(f: &mut Frame, name: &str, doing: &str) {
    f.render_widget(
        Paragraph::new(vec![
            indented(Line::from(doing.to_string())),
            Line::default(),
            indented(Line::from(
                "Leave the board plugged in until this finishes.",
            )),
        ])
        .block(Block::bordered().title(padded(name.to_string()))),
        f.area(),
    );
}

/// `failure`, then what the board needs, then what the screen asks.
pub(super) fn draw_board(
    f: &mut Frame,
    area: Rect,
    row: Option<&Row>,
    carried: Option<&Carried>,
    converts: bool,
    failure: Option<&Failure>,
    asks: Vec<Said>,
) {
    let (title, said) = match row {
        Some(row) => (row.name(), board_says(row, carried, converts)),
        None => (
            crate::PRODUCT.to_string(),
            vec![Said::Prose("The board is not plugged in.".into())],
        ),
    };
    let width = usize::from(area.width.saturating_sub(4));
    let mut lines: Vec<Line<'static>> = Vec::new();
    for part in failure
        .map(Failure::said)
        .into_iter()
        .chain(said)
        .chain(asks)
    {
        let pieces = match part {
            Said::Prose(text) => words(&text),
            Said::Enter { before, does } => {
                let mut pieces = before.as_deref().map(words).unwrap_or_default();
                pieces.push(key_span("enter"));
                pieces.extend(words(does));
                pieces
            }
            Said::Command(command) => {
                lines.push(indented(Line::from(command)));
                continue;
            }
            Said::Pick(number, what) => {
                lines.push(indented(Line::from(vec![
                    Span::raw("  "),
                    key_span(number.to_string()),
                    Span::raw(format!("  {what}")),
                ])));
                continue;
            }
        };
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(flow(pieces, " ", width).into_iter().map(indented));
    }
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(padded(title))),
        area,
    );
}

fn indented(line: Line<'static>) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    spans.extend(line.spans);
    Line::from(spans)
}
