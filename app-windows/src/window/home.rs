use diagclient::protocol::DeviceKind;
use spare_dongle_desktop::focus::{Control, Place, UPDATE_ROW, row_id};
use spare_dongle_desktop::model::{Action, HomeRow, HomeScreen};
use spare_dongle_desktop::page::{self, Does};
use spare_dongle_desktop::text;
use windows_reactor::*;

use super::parts::{Draw, Row, above, group, list, offers, two_lines};

pub(super) fn devices(draw: &Draw, home: &HomeScreen) -> View {
    let rows = home.rows.iter().enumerate().map(|(at, row)| {
        let key = row_id(&row.addr);
        let place = (at == 0).then_some(Place::Own);
        let shown = device(draw, &key, place, row);
        (key, shown)
    });
    let connection = draw.leads_on(Row {
        id: "connection",
        place: None,
        title: page::CONNECTION,
        subtitle: text::connection_name(home.connection),
        does: Does::Act(Action::ChangeConnection),
    });
    let dongle = [("connection".to_string(), connection)]
        .into_iter()
        .chain(update(draw, home).map(|row| (UPDATE_ROW.to_string(), row)));
    StackPanel::new()
        .spacing(8.0)
        .children((
            group(page::DEVICES),
            list(rows),
            group(page::DONGLE).margin(above(12.0)),
            list(dongle),
        ))
        .into()
}

pub(super) fn update_alone(draw: &Draw, home: &HomeScreen) -> Option<View> {
    let row = update(draw, home)?;
    Some(list([(UPDATE_ROW.to_string(), row)]).into())
}

fn update(draw: &Draw, home: &HomeScreen) -> Option<View> {
    let under = draw.small(page::update_row_text(home.update?));
    let button = draw.button(&page::OFFER_UPDATE);
    let button = draw.tracked(UPDATE_ROW, Control::Other, button);
    Some(offers(two_lines(page::UPDATE_AVAILABLE, under), button))
}

fn device(draw: &Draw, id: &str, place: Option<Place>, row: &HomeRow) -> View {
    const KEYBOARD: &str = "\u{E765}";
    const MOUSE: &str = "\u{E962}";
    let glyph = match row.kind {
        DeviceKind::Keyboard => KEYBOARD,
        DeviceKind::Mouse => MOUSE,
    };
    let state = draw.state(text::device_state(row), text::shows_connected(row));
    let mut levels = Vec::new();
    if let Some((strong, weak)) = row.bars {
        levels.push(keyed("signal", signal(draw, strong, weak)));
    }
    if let Some((percent, low)) = row.battery {
        levels.push(keyed("battery", battery(percent, low, row.charging)));
    }
    levels.push(keyed("menu", menu(draw, row)));
    let content = Grid::new()
        .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
        .column_spacing(12.0)
        .children((
            FontIcon::new().glyph(glyph).font_size(20.0),
            two_lines(&row.name, state).grid_column(1),
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(12.0)
                .grid_column(2)
                .keyed_children(levels),
        ));
    let (name, levels) = (text::device_aloud(row), text::device_levels(row));
    draw.reads(id, place, &name, &levels, content)
        .padding(Thickness::new(12.0, 8.0, 4.0, 8.0))
        .into()
}

fn menu(draw: &Draw, row: &HomeRow) -> View {
    const MORE: &str = "\u{E712}";
    let forget = Does::Act(Action::AskForget(row.addr.clone()));
    let forget = draw.act(forget);
    Button::new()
        .style(ButtonStyle::Subtle)
        .automation_name(page::device_menu(&row.name))
        .vertical_alignment(VerticalAlignment::Center)
        .content(FontIcon::new().glyph(MORE).font_size(16.0))
        .menu(Menu::new(
            [MenuItem::item("forget", page::FORGET_ITEM)],
            move |_: Key| forget.call(()),
        ))
}

fn signal(draw: &Draw, strong: u8, weak: bool) -> View {
    let color = if weak {
        draw.colors.caution
    } else {
        ThemeBrush::PrimaryText.into()
    };
    let bars: Vec<View> = (0u8..)
        .zip([5.0, 8.0, 11.0, 15.0])
        .map(|(at, height)| {
            Rectangle::new()
                .width(4.0)
                .height(height)
                .radius_x(1.0)
                .radius_y(1.0)
                .fill(color)
                .opacity(if at < strong { 1.0 } else { 0.25 })
                .vertical_alignment(VerticalAlignment::Bottom)
                .into()
        })
        .collect();
    StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(2.0)
        .vertical_alignment(VerticalAlignment::Center)
        .children(bars)
        .into()
}

fn battery(percent: u8, low: bool, charging: bool) -> View {
    // From empty to full.
    const LEVELS: [&str; 11] = [
        "\u{E850}", "\u{E851}", "\u{E852}", "\u{E853}", "\u{E854}", "\u{E855}", "\u{E856}",
        "\u{E857}", "\u{E858}", "\u{E859}", "\u{E83F}",
    ];
    const CHARGING: [&str; 11] = [
        "\u{E85A}", "\u{E85B}", "\u{E85C}", "\u{E85D}", "\u{E85E}", "\u{E85F}", "\u{E860}",
        "\u{E861}", "\u{E862}", "\u{E83E}", "\u{EA93}",
    ];
    let glyphs = if charging { CHARGING } else { LEVELS };
    let glyph = glyphs[usize::from(percent.min(100) / 10)];
    let color = if low {
        ThemeBrush::SystemCritical
    } else {
        ThemeBrush::PrimaryText
    };
    StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(4.0)
        .vertical_alignment(VerticalAlignment::Center)
        .children((
            TextBlock::new()
                .text(text::battery_level(percent))
                .min_width(36.0)
                .text_alignment(TextAlignment::Right)
                .foreground(color),
            FontIcon::new()
                .glyph(glyph)
                .font_size(20.0)
                .foreground(color),
        ))
        .into()
}
