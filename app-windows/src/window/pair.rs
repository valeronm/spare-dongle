use std::time::Duration;

use diagclient::protocol::HeardDevice;
use spare_dongle_desktop::focus::{Control, Place};
use spare_dongle_desktop::model::{Action, PairStage};
use spare_dongle_desktop::page::{self, Does, Press};
use spare_dongle_desktop::text;
use windows_reactor::*;

use super::parts::{Draw, key, list, offers, strong, two_lines};

pub(super) fn stage(draw: &Draw, stage: &PairStage) -> Option<View> {
    match stage {
        PairStage::Looking { heard, sole, .. } if !heard.is_empty() => {
            Some(self::heard(draw, heard, *sole))
        }
        PairStage::Type { name, digits } => Some(code(draw, name.as_deref(), digits)),
        PairStage::Click { right, done } => Some(clicks(draw, right, *done)),
        _ => None,
    }
}

fn heard(draw: &Draw, devices: &[HeardDevice], sole: Option<Duration>) -> View {
    let rows = devices.iter().map(|device| {
        let name = text::device_name(device.name.as_deref(), device.kind);
        let pair = Press {
            label: page::PAIR.into(),
            does: Does::Act(Action::PickHeard(device.addr)),
            enabled: true,
            highlighted: true,
        };
        let button = draw
            .button(&pair)
            .automation_name(page::heard_aloud(device));
        let told = two_lines(&name, draw.small(&page::heard_subtitle(device, sole)));
        let id = format!("{:?}", device.addr);
        let button = draw.tracked(&id, Control::Heard, button);
        (id, offers(told, button))
    });
    list(rows).into()
}

fn code(draw: &Draw, name: Option<&str>, digits: &str) -> View {
    let shown = TextBlock::new()
        .text(digits)
        .font_size(40.0)
        .font_weight(FontWeight::BOLD)
        .character_spacing(80);
    let (own, aloud) = (Some(Place::Own), text::code_aloud(digits, name));
    let shown = draw.reads("code", own, &aloud, &draw.told(own, ""), shown);
    let then = StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(8.0)
        .children((
            TextBlock::new()
                .text(page::THEN_PRESS)
                .vertical_alignment(VerticalAlignment::Center),
            key(page::ENTER),
        ));
    StackPanel::new()
        .spacing(12.0)
        .children((shown, then))
        .into()
}

fn clicks(draw: &Draw, right: &[bool], done: u8) -> View {
    let marks: Vec<View> = (0u8..)
        .zip(right)
        .map(|(at, right)| mark(*right, at, done))
        .collect();
    let marks = StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(6.0)
        .margin(Thickness::xy(0.0, 6.0))
        .children(marks);
    let (own, aloud) = (Some(Place::Own), text::clicks_aloud(right, done));
    StackPanel::new()
        .spacing(4.0)
        .children((
            draw.reads("clicks", own, &aloud, &draw.told(own, ""), marks),
            strong(text::next_click(right, done)),
            draw.small(&text::clicks_done(right, done)),
        ))
        .into()
}

/// One click, as a mouse with the button to press filled in.
fn mark(right: bool, at: u8, done: u8) -> View {
    let (color, outlined, filled) = if at == done {
        (ThemeBrush::AccentText, 1.0, 1.0)
    } else {
        (ThemeBrush::PrimaryText, 0.35, 0.6)
    };
    let (side, corner) = if right {
        (
            HorizontalAlignment::Right,
            CornerRadius::new(0.0, 9.0, 0.0, 0.0),
        )
    } else {
        (
            HorizontalAlignment::Left,
            CornerRadius::new(9.0, 0.0, 0.0, 0.0),
        )
    };
    let outline = Border::new()
        .border_brush(color)
        .border_thickness(2.0)
        .corner_radius(11.0)
        .opacity(outlined);
    let button = Border::new()
        .background(color)
        .corner_radius(corner)
        .width(9.0)
        .height(19.0)
        .margin(2.0)
        .horizontal_alignment(side)
        .vertical_alignment(VerticalAlignment::Top)
        .opacity(filled);
    Grid::new()
        .width(22.0)
        .height(44.0)
        .opacity(if at < done { 0.35 } else { 1.0 })
        .children((outline, button))
        .into()
}
