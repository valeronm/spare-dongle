use diagclient::protocol::ZephyrBoard;
use spare_dongle_desktop::focus::Place;
use spare_dongle_desktop::model::{Action, BoardRow, ConnectionScreen};
use spare_dongle_desktop::page::{self, Does};
use spare_dongle_desktop::text;
use spare_dongle_host::board::display_name;
use windows_reactor::*;

use super::parts::{Draw, Row, card, list, photo, two_lines};

pub(super) fn boards(draw: &Draw, boards: &[BoardRow]) -> View {
    let rows = boards.iter().enumerate().map(|(at, board)| {
        let id = format!("{:?}", board.serial);
        let row = draw.leads_on(Row {
            id: &id,
            place: (at == 0).then_some(Place::Own),
            title: &text::board_name(&board.names),
            subtitle: &page::board_subtitle(board),
            does: Does::Act(Action::Pick(board.serial.clone())),
        });
        (id, row)
    });
    list(rows).into()
}

/// `None` where there is nothing to choose.
pub(super) fn choices(
    draw: &Draw,
    boards: &[ZephyrBoard],
    chosen: Option<&ZephyrBoard>,
) -> Option<View> {
    let choices = page::board_choices(boards);
    if choices.is_empty() {
        return None;
    }
    let cards = (0i32..).zip(choices).map(|(at, board)| {
        let place = (at == 0).then_some(Place::Own);
        let card = choice(draw, board, place, chosen == Some(board));
        keyed(board.as_str(), card.grid_column(at))
    });
    let grid = Grid::new()
        .columns(choices.iter().map(|_| GridLength::STAR))
        .column_spacing(12.0)
        .keyed_children(cards);
    Some(grid.into())
}

fn choice(draw: &Draw, board: &ZephyrBoard, place: Option<Place>, chosen: bool) -> Border {
    let photo = photo(board, 44.0, 85.0).map(|photo| {
        let centered = HorizontalAlignment::Center;
        keyed("photo", photo.horizontal_alignment(centered))
    });
    let name = TextBlock::new()
        .text(display_name(board))
        .font_weight(FontWeight::SEMI_BOLD)
        .horizontal_alignment(HorizontalAlignment::Center);
    let tells = draw
        .small(&page::board_tells(board))
        .text_alignment(TextAlignment::Center);
    let content = StackPanel::new()
        .spacing(4.0)
        .margin(12.0)
        .vertical_alignment(VerticalAlignment::Center)
        .keyed_children(
            photo
                .into_iter()
                .chain([keyed("name", name), keyed("tells", tells)]),
        );
    let choose = draw.act(Does::Act(Action::ChooseBoard(board.clone())));
    let toggle = ToggleButton::new()
        .is_checked(chosen)
        .on_is_checked_changed(move |_: Option<bool>| choose.call(()))
        .automation_name(page::board_aloud(board))
        .automation_full_description(draw.told(place, ""))
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .vertical_alignment(VerticalAlignment::Stretch);
    let toggle = match place {
        Some(place) => toggle.element_ref(draw.targets.at(place)),
        None => toggle,
    };
    // A chosen board is marked by an outline, and the library can't change the accent fill of a
    // checked `ToggleButton`.
    let fill: Brush = if chosen {
        ThemeBrush::SolidBackground.into()
    } else {
        Color::transparent().into()
    };
    let cover = Border::new()
        .background(fill)
        .corner_radius(2.0)
        .margin(2.0)
        .is_hit_test_visible(false)
        .content(content);
    draw.tracked(board.as_str(), place, Grid::new().children((toggle, cover)))
}

pub(super) fn connections(draw: &Draw, screen: &ConnectionScreen) -> View {
    let rows = page::connections(screen).map(|offered| {
        let place = offered.chosen.then_some(Place::Own);
        let under = draw.state(&offered.subtitle, offered.in_use);
        let choose = draw.act(Does::Act(Action::ChooseConnection(offered.protocol)));
        let radio = RadioButton::new()
            .group_name("connection")
            .is_checked(offered.chosen)
            .on_checked(move |_: Option<bool>| choose.call(()))
            .automation_name(offered.title)
            .automation_full_description(draw.told(place, &offered.subtitle))
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .content(two_lines(offered.title, under));
        let radio = match place {
            Some(place) => radio.element_ref(draw.targets.at(place)),
            None => radio,
        };
        let shown = draw.tracked(offered.title, place, radio);
        keyed(offered.title, shown)
    });
    card()
        .padding(Thickness::xy(16.0, 8.0))
        .content(StackPanel::new().spacing(8.0).keyed_children(rows))
        .into()
}
