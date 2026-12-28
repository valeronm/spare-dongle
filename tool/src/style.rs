//! How each kind of value looks, on the command line and in the live view alike.

use ratatui::backend::IntoCrossterm as _;
use ratatui::crossterm::style::ContentStyle;
use ratatui::style::{Color, Modifier, Style};

use crate::format::Tone;
use crate::protocol::{Pairing, Protocol};

pub const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);

/// Logi Bolt's yellowish green.
pub const BOLT_COLOR: Color = Color::Indexed(148);

pub fn protocol_color(protocol: Protocol) -> Color {
    match protocol {
        Protocol::Nuphy => Color::Indexed(43),
        Protocol::Unifying => Color::Indexed(208),
        Protocol::Bluetooth => Color::Blue,
    }
}

pub fn pairing_color(p: Pairing) -> Color {
    match (p.secure, p.passkey) {
        (Some(true), true) => Color::Green,
        (Some(true), false) => Color::Yellow,
        (Some(false), _) => Color::Red,
        (None, _) => Color::Reset,
    }
}

pub fn tone_style(tone: Tone) -> Style {
    let fg = |color| Style::new().fg(color);
    match tone {
        Tone::Plain | Tone::Number => Style::new(),
        Tone::Pairing(p) => fg(pairing_color(p)),
        Tone::Weak => fg(Color::Red),
        Tone::Bolt => fg(BOLT_COLOR),
        Tone::File | Tone::Version => fg(Color::Green),
        Tone::Serial | Tone::Address => fg(Color::Magenta),
        Tone::Protocol(p) => fg(protocol_color(p)),
        Tone::Device | Tone::Passkey => BOLD,
    }
}

/// The parts in `base` with each tone's style laid over it, or plain where `color` is off.
pub fn styled(parts: &[(String, Tone)], base: Style, color: bool) -> String {
    if !color {
        return crate::format::joined(parts);
    }
    parts
        .iter()
        .map(|(text, tone)| {
            let style: ContentStyle = base.patch(tone_style(*tone)).into_crossterm();
            style.apply(text).to_string()
        })
        .collect()
}

/// Whether output to a terminal is colored: not under `NO_COLOR` (no-color.org) or `TERM=dumb`.
pub fn color_wanted(terminal: bool, no_color: Option<&str>, term: Option<&str>) -> bool {
    terminal && no_color.is_none_or(str::is_empty) && term != Some("dumb")
}

/// `color_wanted` for standard output, as this process runs.
pub fn color_on_stdout() -> bool {
    color_wanted(
        std::io::IsTerminal::is_terminal(&std::io::stdout()),
        std::env::var("NO_COLOR").ok().as_deref(),
        std::env::var("TERM").ok().as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> Vec<(String, Tone)> {
        let plain = |text: &str| (text.to_string(), Tone::Plain);
        vec![
            plain("Flash "),
            ("a.uf2".into(), Tone::File),
            plain(" onto board "),
            ("DE29F0FCD32C".into(), Tone::Serial),
            plain(", running SpareDongle?"),
        ]
    }

    #[test]
    fn a_question_on_a_terminal_is_bold_with_each_fact_in_its_color() {
        let q = question();
        assert_eq!(
            styled(&q, BOLD, true),
            "\x1b[1mFlash \x1b[0m\
             \x1b[38;5;2m\x1b[1ma.uf2\x1b[0m\
             \x1b[1m onto board \x1b[0m\
             \x1b[38;5;5m\x1b[1mDE29F0FCD32C\x1b[0m\
             \x1b[1m, running SpareDongle?\x1b[0m"
        );
    }

    #[test]
    fn a_question_without_color_reads_as_plain_text() {
        let q = question();
        assert_eq!(
            styled(&q, BOLD, false),
            "Flash a.uf2 onto board DE29F0FCD32C, running SpareDongle?"
        );
    }

    #[test]
    fn color_is_left_off_where_asked_or_where_it_cannot_show() {
        assert!(color_wanted(true, None, Some("xterm-256color")));
        assert!(color_wanted(true, Some(""), None));
        assert!(!color_wanted(true, Some("1"), Some("xterm-256color")));
        assert!(!color_wanted(true, None, Some("dumb")));
        assert!(!color_wanted(false, None, Some("xterm-256color")));
    }
}
