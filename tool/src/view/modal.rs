use ratatui::{
    Frame,
    crossterm::event::KeyCode,
    layout::Constraint,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Padding, Paragraph},
};

use super::draw::{BOLD, padded, toned};
use super::{TAB_HINT, sections};
use crate::format::{
    Tone, action_question, board_facts, firmware_facts, forget_question, reset_causes,
    switch_question, version,
};
use crate::protocol::{Action, Protocol, ProtocolInfo as _, Running, Status, StoredDevice};
use spare_dongle_host::progress::{Shown, left_text};

#[derive(Clone)]
pub(super) enum Prompt {
    Action(Action),
    Switch(Protocol),
    Forget(StoredDevice),
}

impl Prompt {
    pub(super) fn question(&self) -> Vec<(String, Tone)> {
        match self {
            Prompt::Action(action) => action_question(*action),
            Prompt::Switch(to) => switch_question(*to),
            Prompt::Forget(device) => forget_question(device),
        }
    }
}

pub(super) fn other_protocols(running: Protocol) -> impl Iterator<Item = Protocol> {
    Protocol::ALL.into_iter().filter(move |p| *p != running)
}

pub(super) fn protocol_key(protocol: Protocol) -> char {
    match protocol {
        Protocol::Nuphy => 'n',
        Protocol::Unifying => 'u',
        Protocol::Bluetooth => 'b',
    }
}

pub(super) fn chosen(running: Protocol, key: KeyCode) -> Option<Protocol> {
    let KeyCode::Char(c) = key else { return None };
    other_protocols(running).find(|p| protocol_key(*p) == c)
}

/// What a user knows each protocol by, before any keyboard or mouse is paired.
fn known_by(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Nuphy => "NuPhy (Air75 V2 and others)",
        Protocol::Unifying => "Logitech Unifying",
        Protocol::Bluetooth => "Bluetooth (also Logi Bolt devices)",
    }
}

pub(super) fn first_protocol(key: KeyCode) -> Option<Protocol> {
    let KeyCode::Char(c) = key else { return None };
    crate::format::device_at(&Protocol::ALL, c.to_digit(10)? as usize).copied()
}

pub(super) fn first_protocol_choice(running: &Running) -> Modal {
    Modal::question(
        "Choose protocol",
        paragraph(&format!(
            "SpareDongle {} installed on {}. Which keyboard or mouse will it receive?",
            version(running.identity.firmware_version),
            crate::board::display_name(&running.board)
        )),
        Protocol::ALL
            .into_iter()
            .enumerate()
            .map(|(i, p)| ((i + 1).to_string(), known_by(p).to_string()))
            .collect(),
    )
}

pub(super) fn protocol_choice(running: Protocol) -> Modal {
    Modal::question(
        "Switch protocol",
        paragraph("Switch to which protocol?"),
        other_protocols(running)
            .map(|p| (protocol_key(p).to_string(), p.name().to_string()))
            .collect(),
    )
}

#[derive(Clone)]
pub(super) struct Modal {
    pub(super) title: String,
    /// Paragraphs of pieces; a line breaks only between pieces.
    pub(super) body: Vec<Vec<Line<'static>>>,
    /// Each key with what it does.
    pub(super) keys: Vec<(String, String)>,
    pub(super) note: Option<&'static str>,
    pub(super) color: Color,
}

impl Modal {
    pub(super) fn trouble(title: &str, text: &str, note: Option<&'static str>) -> Self {
        Modal {
            title: title.into(),
            body: vec![paragraph(text)],
            keys: Vec::new(),
            note,
            color: Color::Red,
        }
    }

    pub(super) fn note(title: &str, text: &str) -> Self {
        Modal {
            title: title.into(),
            body: vec![paragraph(text)],
            keys: Vec::new(),
            note: None,
            color: HINT_COLOR,
        }
    }

    pub(super) fn question(
        title: &str,
        body: Vec<Line<'static>>,
        keys: Vec<(String, String)>,
    ) -> Self {
        Modal {
            title: title.into(),
            body: vec![body],
            keys,
            note: Some("any other key cancels"),
            color: HINT_COLOR,
        }
    }
}

/// As wide as a box gets on a terminal `width` wide.
pub(super) fn progress_modal(
    title: &str,
    changes: &[String],
    shown: &Shown,
    width: usize,
) -> Modal {
    let inner = text_width(width);
    let percent = format!("  {:>2}%", shown.percent);
    let cells = inner.saturating_sub(percent.len());
    let full = cells * usize::from(shown.percent) / 100;
    let bar = Line::from(vec![
        Span::styled("█".repeat(full), Style::new().fg(HINT_COLOR)),
        Span::raw("░".repeat(cells - full)),
        Span::raw(percent),
    ]);
    let left = left_text(shown.left);
    let gap = inner.saturating_sub(shown.doing.len() + left.len());
    let doing = if gap > 0 {
        vec![Line::from(format!("{}{:gap$}{left}", shown.doing, ""))]
    } else {
        vec![Line::from(shown.doing), Line::from(left)]
    };
    let body = sections([
        changes.iter().map(|part| paragraph(part)).collect(),
        vec![vec![bar], doing],
        vec![paragraph("Leave the board plugged in until this finishes.")],
    ]);
    Modal {
        title: title.into(),
        body,
        keys: Vec::new(),
        note: None,
        color: HINT_COLOR,
    }
}

/// The columns a box's borders and padding take.
const FRAME: usize = 4;

fn text_width(width: usize) -> usize {
    MODAL_WIDTH.min(width).saturating_sub(FRAME)
}

pub(super) const MODAL_WIDTH: usize = 64;

pub(super) const HINT_COLOR: Color = Color::Cyan;

pub(super) fn key_span(key: impl Into<String>) -> Span<'static> {
    Span::styled(key.into(), BOLD.fg(HINT_COLOR))
}

pub(super) fn key_hint(key: impl Into<String>, does: &str) -> Line<'static> {
    Line::from(vec![key_span(key), Span::raw(format!(" {does}"))])
}

/// Each key with what it does, on lines at most `width` wide.
pub(super) fn key_hints<K: Into<String>>(
    hints: impl IntoIterator<Item = (K, &'static str)>,
    width: usize,
) -> Vec<Line<'static>> {
    let hints = hints.into_iter().map(|(key, does)| key_hint(key, does));
    flow(hints, "  ", width)
}

pub(super) fn draw_modal(f: &mut Frame, m: Modal) {
    let keys: Vec<Line<'static>> = m
        .keys
        .into_iter()
        .map(|(key, does)| key_hint(key, &does))
        .chain(
            m.note
                .map(|n| Line::from(Span::styled(n, Style::new().add_modifier(Modifier::DIM)))),
        )
        .collect();
    let unwrapped = |pieces: &[Line], separator: &str| {
        pieces.iter().map(Line::width).sum::<usize>()
            + separator.chars().count() * pieces.len().saturating_sub(1)
    };
    let content = m
        .body
        .iter()
        .map(|paragraph| unwrapped(paragraph, " "))
        .chain([unwrapped(&keys, "  ")])
        .max()
        .unwrap_or(0);
    let terminal = usize::from(f.area().width);
    let inner = content.min(text_width(terminal)).max(1);
    let width = (inner + FRAME).min(terminal);
    let mut lines: Vec<Line<'static>> = m
        .body
        .into_iter()
        .flat_map(|paragraph| flow(paragraph, " ", inner))
        .collect();
    if !keys.is_empty() {
        lines.push(Line::default());
        lines.extend(flow(keys, "  ", inner));
    }
    let as_length = |n: usize| Constraint::Length(u16::try_from(n).unwrap_or(u16::MAX));
    let area = f
        .area()
        .centered(as_length(width), as_length(lines.len() + 2));
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .border_type(BorderType::Thick)
                .border_style(Style::new().fg(m.color))
                .title(padded(m.title))
                .padding(Padding::horizontal(1)),
        ),
        area,
    );
}

/// Packs pieces greedily into lines of at most `width` columns, so a line breaks only between pieces.
pub(super) fn flow(
    pieces: impl IntoIterator<Item = impl Into<Line<'static>>>,
    separator: &'static str,
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    for piece in pieces {
        let piece = piece.into();
        match lines.last_mut() {
            Some(line)
                if line
                    .width()
                    .saturating_add(separator.chars().count() + piece.width())
                    <= width =>
            {
                line.push_span(Span::raw(separator));
                line.spans.extend(piece.spans);
            }
            _ => lines.push(piece),
        }
    }
    lines
}

/// A modal paragraph of plain text, wrapped at its words.
pub(super) fn paragraph(text: &str) -> Vec<Line<'static>> {
    toned_paragraph(vec![(text.to_string(), Tone::Plain)])
}

pub(super) fn words(text: &str) -> Vec<Span<'static>> {
    text.split(' ').map(|w| Span::raw(w.to_string())).collect()
}

pub(super) fn toned_paragraph(parts: Vec<(String, Tone)>) -> Vec<Line<'static>> {
    let mut pieces = vec![Line::default()];
    for (text, tone) in parts {
        for (i, word) in text.split(' ').enumerate() {
            if i > 0 {
                pieces.push(Line::default());
            }
            if !word.is_empty()
                && let Some(piece) = pieces.last_mut()
            {
                piece.push_span(toned(word.to_string(), tone));
            }
        }
    }
    pieces
}

pub(super) fn info_modal(s: &Status, running: &Running, tab: bool) -> Modal {
    let grouped = |[(head, value), facts @ ..]: [(&'static str, String); 3]| {
        std::iter::once((head.to_string(), value))
            .chain(facts.map(|(label, value)| (format!("  {label}"), value)))
    };
    let rows: Vec<(String, String)> = grouped(board_facts(running))
        .chain(grouped(firmware_facts(running)))
        .chain([
            ("reset by".into(), reset_causes(s.reset_cause)),
            ("tool".into(), env!("CARGO_PKG_VERSION").to_string()),
        ])
        .collect();
    let width = rows.iter().map(|(label, _)| label.len()).max().unwrap_or(0) + 2;
    let body = rows
        .into_iter()
        .map(|(label, value)| {
            vec![Line::from(vec![
                Span::styled(
                    format!("{label:width$}"),
                    Style::new().add_modifier(Modifier::DIM),
                ),
                Span::raw(value),
            ])]
        })
        .collect();
    let (keys, note) = if tab {
        (
            vec![(TAB_HINT.0.into(), TAB_HINT.1.into())],
            "any other key closes",
        )
    } else {
        (Vec::new(), "any key closes")
    };
    Modal {
        title: "Info".into(),
        body,
        keys,
        note: Some(note),
        color: HINT_COLOR,
    }
}
