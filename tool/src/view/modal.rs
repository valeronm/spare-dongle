use ratatui::{
    Frame,
    crossterm::event::KeyCode,
    layout::Constraint,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Padding, Paragraph},
};

use super::draw::{BOLD, padded};
use crate::format::{
    NOISE_QUESTION, action_question, bootloader_and_softdevice, forget_question, reset_by,
    switch_question, version,
};
use crate::protocol::{Action, Protocol, ProtocolInfo as _, Status, StoredDevice};

#[derive(Clone)]
pub(super) enum Prompt {
    Noise,
    Action(Action),
    Switch(Protocol),
    Forget(StoredDevice),
}

impl Prompt {
    pub(super) fn question(&self, running: Protocol) -> String {
        match self {
            Prompt::Noise => NOISE_QUESTION.to_string(),
            Prompt::Action(action) => action_question(*action).to_string(),
            Prompt::Switch(to) => switch_question(*to),
            Prompt::Forget(device) => forget_question(device, running),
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

pub(super) fn protocol_choice(running: Protocol) -> Modal {
    Modal::question(
        "Switch protocol",
        "Switch to which protocol?",
        other_protocols(running)
            .map(|p| (protocol_key(p).to_string(), p.name().to_string()))
            .collect(),
    )
}

#[derive(Clone)]
pub(super) struct Modal {
    pub(super) title: &'static str,
    /// Paragraphs of pieces; a line breaks only between pieces.
    pub(super) body: Vec<Vec<Line<'static>>>,
    /// Each key with what it does.
    pub(super) keys: Vec<(String, String)>,
    pub(super) note: Option<&'static str>,
    pub(super) color: Color,
}

impl Modal {
    pub(super) fn trouble(title: &'static str, text: &str, note: Option<&'static str>) -> Self {
        Modal {
            title,
            body: vec![paragraph(text)],
            keys: Vec::new(),
            note,
            color: Color::Red,
        }
    }

    pub(super) fn question(title: &'static str, body: &str, keys: Vec<(String, String)>) -> Self {
        Modal {
            title,
            body: vec![paragraph(body)],
            keys,
            note: Some("any other key cancels"),
            color: HINT_COLOR,
        }
    }
}

pub(super) const MODAL_WIDTH: usize = 64;

pub(super) const HINT_COLOR: Color = Color::Cyan;

pub(super) fn key_hint(key: String, does: &str, color: Color) -> Line<'static> {
    Line::from(vec![
        Span::styled(key, BOLD.fg(color)),
        Span::raw(format!(" {does}")),
    ])
}

pub(super) fn draw_modal(f: &mut Frame, m: Modal) {
    const FRAME: usize = 4;
    let keys: Vec<Line<'static>> = m
        .keys
        .into_iter()
        .map(|(key, does)| key_hint(key, &does, m.color))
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
    let width = (content + FRAME)
        .min(MODAL_WIDTH)
        .min(usize::from(f.area().width));
    let inner = width.saturating_sub(FRAME).max(1);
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
    words(text).into_iter().map(Line::from).collect()
}

pub(super) fn words(text: &str) -> Vec<Span<'static>> {
    text.split(' ').map(|w| Span::raw(w.to_string())).collect()
}

pub(super) fn info_modal(s: &Status) -> Modal {
    let [bootloader, softdevice] = bootloader_and_softdevice(s);
    let rows = [
        format!("firmware {}", version(s.firmware_version)),
        bootloader,
        softdevice,
        reset_by(s.reset_cause),
        concat!("tool ", env!("CARGO_PKG_VERSION")).to_string(),
    ];
    Modal {
        title: "Info",
        body: rows.iter().map(|row| paragraph(row)).collect(),
        keys: Vec::new(),
        note: Some("any key closes"),
        color: HINT_COLOR,
    }
}
