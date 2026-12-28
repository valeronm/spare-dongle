use std::time::Duration;

use diagclient::protocol::{AwaitedPasskey, DeviceKind, Protocol};
use diagclient::words::passkey_entry;
use spare_dongle_host::access::udev_install_script;

use crate::model::{HomeRow, KindCounts};

pub const NO_ANSWER: &str = "the dongle is plugged in but does not answer";

/// The name a device gave, or a word for its kind where it gave none.
pub fn device_name(name: Option<&str>, kind: DeviceKind) -> String {
    name.unwrap_or(kind_word(kind)).to_string()
}

pub fn kind_word(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Keyboard => "Keyboard",
        DeviceKind::Mouse => "Mouse",
    }
}

pub fn board_name(names: &[&str]) -> String {
    match names {
        [] => "Unknown board".into(),
        names => names.join(" or "),
    }
}

/// The command that allows access to the dongle, for a user to paste into a terminal.
pub fn access_command() -> String {
    let install = udev_install_script();
    let rule: Vec<&str> = install
        .input
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let [shell @ .., script] = install.argv.as_slice() else {
        return String::new();
    };
    let (rule, shell) = (rule.join("\n"), shell.join(" "));
    format!("echo '{rule}' | sudo {shell} '{script}'")
}

pub const UPDATE_APP_COMMAND: &str = "curl -fsSL \
     https://raw.githubusercontent.com/valeronm/spare-dongle/main/tools/get.sh | sh -s app";

pub const BOARDS_PAGE: &str = "https://github.com/valeronm/spare-dongle/blob/main/docs/boards.md";

/// The code to type, in two groups of three.
pub fn code(awaited: &AwaitedPasskey) -> String {
    let mut digits = passkey_entry(awaited);
    digits.insert(3, ' ');
    digits
}

/// The connection as the user picks it.
pub fn connection_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Bluetooth => "Bluetooth",
        Protocol::Unifying => "Logitech Unifying",
        Protocol::Nuphy => "NuPhy 2.4G",
    }
}

/// The connection's name inside a sentence.
pub fn connection_word(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Unifying => "Unifying",
        Protocol::Bluetooth | Protocol::Nuphy => connection_name(protocol),
    }
}

pub fn in_use(paired: KindCounts) -> String {
    let paired = counted(paired).unwrap_or_else(|| "nothing".into());
    format!("In use now, {paired} paired")
}

pub fn paired(counts: KindCounts) -> String {
    let paired = counted(counts).unwrap_or_else(|| "Nothing".into());
    format!("{paired} paired")
}

fn counted(counts: KindCounts) -> Option<String> {
    let count = |n, one, many| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let keyboards = count(counts.keyboards, "keyboard", "keyboards");
    let mice = count(counts.mice, "mouse", "mice");
    match (keyboards, mice) {
        (Some(keyboards), Some(mice)) => Some(format!("{keyboards} and {mice}")),
        (keyboards, mice) => keyboards.or(mice),
    }
}

/// What a switch away from `running` does to its devices, `None` where it has none.
pub fn stops(devices: &[String], running: Protocol) -> Option<String> {
    let back = connection_word(running);
    let (names, stop, stay) = match devices {
        [] => return None,
        [only] => (only.clone(), "stops", "It stays"),
        [most @ .., last] => (
            format!("{} and {last}", most.join(", ")),
            "stop",
            "They stay",
        ),
    };
    Some(format!(
        "{names} {stop} working through the dongle until you switch back to {back}. {stay} paired."
    ))
}

pub fn seconds(time: Duration) -> String {
    match time.as_secs() {
        1 => "1 second".into(),
        n => format!("{n} seconds"),
    }
}

/// The instruction and the code for a screen reader, which would read the digits as one number.
pub fn code_aloud(digits: &str, name: Option<&str>) -> String {
    let digits: Vec<String> = digits
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(String::from)
        .collect();
    let digits = digits.join(", ");
    let on = name.unwrap_or("the keyboard you are pairing");
    format!("Type {digits} on {on}, then press enter")
}

pub fn next_click(right: &[bool], done: u8) -> &'static str {
    match right.get(usize::from(done)) {
        Some(true) => "Now the right button",
        Some(false) => "Now the left button",
        None => "Now both buttons together",
    }
}

pub fn clicks_done(right: &[bool], done: u8) -> String {
    let all = right.len();
    if usize::from(done) < all {
        format!("{done} of {all} clicks. At the end, press both buttons together.")
    } else {
        format!("{done} of {all} clicks.")
    }
}

/// The whole pattern for a screen reader, and how far it is done.
pub fn clicks_aloud(right: &[bool], done: u8) -> String {
    let order: Vec<&str> = right
        .iter()
        .map(|right| if *right { "right" } else { "left" })
        .collect();
    let (order, all, next) = (order.join(", "), right.len(), next_click(right, done));
    format!(
        "Click {order} on the mouse, then press both buttons together. {done} of {all} clicks \
         done. {next}."
    )
}

/// What is next after a click, for a screen reader that has read the pattern.
pub fn click_aloud(right: &[bool], done: u8) -> String {
    let next = next_click(right, done);
    match right.len().saturating_sub(usize::from(done)) {
        0 => format!("{next}."),
        1 => format!("{next}. 1 click left, then both buttons together."),
        left => format!("{next}. {left} clicks left, then both buttons together."),
    }
}

pub const TRY_THEN_REPLUG: &str =
    "Try again. If it keeps failing, unplug the dongle and plug it back in.";

pub fn try_then_replug(it: &str) -> String {
    TRY_THEN_REPLUG.replace("dongle", it)
}

/// What to do about a board that is not listed, which does not tell whether it is plugged in.
pub fn replug(it: &str) -> String {
    format!("If the {it} is plugged in, unplug it. Then plug it back in and try again.")
}

/// The heading and the text once a dongle did not come back on another connection.
pub fn switch_failed(to: Protocol, refused: bool, present: bool) -> (&'static str, String) {
    let to = connection_word(to);
    let todo = if present {
        TRY_THEN_REPLUG.into()
    } else {
        replug("dongle")
    };
    if refused {
        (
            "The connection didn’t change",
            format!("The dongle can’t change to {to} now. {todo}"),
        )
    } else {
        (
            "The dongle didn’t answer",
            format!("It may still be changing to {to}. {todo}"),
        )
    }
}

/// The heading and the text once a device is still listed.
pub fn forget_failed(name: &str, refused: bool) -> (String, String) {
    if refused {
        (format!("{name} was not forgotten"), TRY_THEN_REPLUG.into())
    } else {
        (
            "The dongle didn’t answer".into(),
            format!("It did not confirm that {name} is forgotten. {TRY_THEN_REPLUG}"),
        )
    }
}

/// Under the device's name on Home.
pub fn device_state(row: &HomeRow) -> &'static str {
    match (row.forgetting, row.connected, row.charging) {
        (true, ..) => "Forgetting…",
        (_, true, true) => "Connected, charging",
        (_, true, false) => "Connected",
        (_, false, _) => "Not connected",
    }
}

/// Whether the device's row stands out as one in use.
pub fn shows_connected(row: &HomeRow) -> bool {
    row.connected && !row.forgetting
}

pub fn device_aloud(row: &HomeRow) -> String {
    format!("{}. {}.", row.name, device_state(row))
}

pub fn battery_level(percent: u8) -> String {
    format!("{percent}%")
}

/// The row's signal and battery, for a screen reader.
pub fn device_levels(row: &HomeRow) -> String {
    let signal = row.bars.map(|(bars, weak)| {
        let signal = if weak { "Weak signal," } else { "Signal" };
        format!("{signal} {bars} of 4.")
    });
    let battery = row.battery.map(|(percent, low)| {
        let battery = if low { "Low battery," } else { "Battery" };
        format!("{battery} {percent} percent.")
    });
    let told: Vec<String> = signal.into_iter().chain(battery).collect();
    told.join(" ")
}

#[cfg(test)]
mod tests {
    use diagclient::protocol::DeviceAddr;

    use super::*;
    use crate::model::testing::counts;

    #[test]
    fn the_devices_that_stop_are_named_as_in_a_sentence() {
        let stops = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            stops(&names, Protocol::Unifying)
        };
        assert_eq!(stops(&[]), None);
        assert_eq!(
            stops(&["MX Keys"]).unwrap(),
            "MX Keys stops working through the dongle until you switch back to Unifying. It stays \
             paired."
        );
        assert_eq!(
            stops(&["MX Keys", "M720"]).unwrap(),
            "MX Keys and M720 stop working through the dongle until you switch back to Unifying. \
             They stay paired."
        );
        let three = stops(&["MX Keys", "M720", "Mouse"]).unwrap();
        assert!(
            three.starts_with("MX Keys, M720 and Mouse stop "),
            "{three}"
        );
    }

    #[test]
    fn paired_devices_are_counted_by_kind_with_the_absent_kind_left_out() {
        for (keyboards, mice, told) in [
            (0, 0, "Nothing paired"),
            (1, 0, "1 keyboard paired"),
            (2, 0, "2 keyboards paired"),
            (0, 1, "1 mouse paired"),
            (0, 2, "2 mice paired"),
            (1, 2, "1 keyboard and 2 mice paired"),
        ] {
            assert_eq!(paired(counts(keyboards, mice)), told);
        }
        assert_eq!(in_use(counts(0, 0)), "In use now, nothing paired");
        assert_eq!(
            in_use(counts(1, 1)),
            "In use now, 1 keyboard and 1 mouse paired"
        );
    }

    #[test]
    fn counts_of_one_are_singular() {
        let left = |ms| seconds(Duration::from_millis(ms));
        assert_eq!(left(1000), "1 second");
        assert_eq!(left(0), "0 seconds");
        assert_eq!(left(52_900), "52 seconds");
    }

    #[test]
    fn the_code_is_said_digit_by_digit() {
        assert_eq!(
            code_aloud("482 913", Some("MX Keys")),
            "Type 4, 8, 2, 9, 1, 3 on MX Keys, then press enter"
        );
        assert_eq!(
            code_aloud("000 007", None),
            "Type 0, 0, 0, 0, 0, 7 on the keyboard you are pairing, then press enter"
        );
    }

    #[test]
    fn the_clicks_are_told_one_by_one_and_end_with_both_buttons() {
        let right = [true, false, false];
        let told = |done| {
            (
                next_click(&right, done),
                clicks_done(&right, done),
                click_aloud(&right, done),
            )
        };
        let end = "At the end, press both buttons together.";
        assert_eq!(
            told(0),
            (
                "Now the right button",
                format!("0 of 3 clicks. {end}"),
                "Now the right button. 3 clicks left, then both buttons together.".into(),
            )
        );
        assert_eq!(
            told(1),
            (
                "Now the left button",
                format!("1 of 3 clicks. {end}"),
                "Now the left button. 2 clicks left, then both buttons together.".into(),
            )
        );
        assert_eq!(
            told(3),
            (
                "Now both buttons together",
                "3 of 3 clicks.".into(),
                "Now both buttons together.".into(),
            )
        );
        assert_eq!(
            click_aloud(&right, 2),
            "Now the left button. 1 click left, then both buttons together."
        );
        let order = "Click right, left, left on the mouse, then press both buttons together.";
        assert_eq!(
            clicks_aloud(&right, 1),
            format!("{order} 1 of 3 clicks done. Now the left button.")
        );
    }

    #[test]
    fn a_connection_did_not_change_only_where_the_dongle_refused() {
        let again = "Try again. If it keeps failing, unplug the dongle and plug it back in.";
        let replug = "If the dongle is plugged in, unplug it. Then plug it back in and try again.";
        for (present, todo) in [(true, again), (false, replug)] {
            assert_eq!(
                switch_failed(Protocol::Unifying, false, present),
                (
                    "The dongle didn’t answer",
                    format!("It may still be changing to Unifying. {todo}")
                )
            );
            assert_eq!(
                switch_failed(Protocol::Nuphy, true, present),
                (
                    "The connection didn’t change",
                    format!("The dongle can’t change to NuPhy 2.4G now. {todo}")
                )
            );
        }
    }

    #[test]
    fn a_device_was_not_forgotten_only_where_the_dongle_refused() {
        let again = "Try again. If it keeps failing, unplug the dongle and plug it back in.";
        assert_eq!(
            forget_failed("MX Keys", true),
            ("MX Keys was not forgotten".into(), again.into())
        );
        assert_eq!(
            forget_failed("MX Keys", false),
            (
                "The dongle didn’t answer".into(),
                format!("It did not confirm that MX Keys is forgotten. {again}")
            )
        );
    }

    #[test]
    fn a_device_is_told_with_what_is_known_of_it() {
        let row = HomeRow {
            addr: DeviceAddr::read(Protocol::Bluetooth, [1; 7]),
            name: "MX Keys".into(),
            kind: DeviceKind::Keyboard,
            connected: true,
            bars: Some((1, true)),
            battery: Some((12, true)),
            charging: true,
            forgetting: false,
        };
        let told = |row: &HomeRow| (device_aloud(row), device_levels(row));
        assert_eq!(
            told(&row),
            (
                "MX Keys. Connected, charging.".into(),
                "Weak signal, 1 of 4. Low battery, 12 percent.".into()
            )
        );
        let good = HomeRow {
            bars: Some((4, false)),
            battery: Some((80, false)),
            charging: false,
            ..row.clone()
        };
        assert_eq!(
            told(&good),
            (
                "MX Keys. Connected.".into(),
                "Signal 4 of 4. Battery 80 percent.".into()
            )
        );
        let away = HomeRow {
            connected: false,
            bars: None,
            battery: None,
            charging: false,
            ..row
        };
        assert_eq!(
            told(&away),
            ("MX Keys. Not connected.".into(), String::new())
        );
        let forgetting = HomeRow {
            forgetting: true,
            ..away
        };
        assert_eq!(device_state(&forgetting), "Forgetting…");
    }

    #[test]
    fn a_battery_is_shown_in_percent() {
        assert_eq!(battery_level(5), "5%");
        assert_eq!(battery_level(100), "100%");
    }

    #[test]
    fn a_device_being_forgotten_no_longer_shows_as_connected() {
        let shows = |connected, forgetting| {
            shows_connected(&HomeRow {
                addr: DeviceAddr::read(Protocol::Bluetooth, [1; 7]),
                name: "MX Keys".into(),
                kind: DeviceKind::Keyboard,
                connected,
                bars: None,
                battery: None,
                charging: false,
                forgetting,
            })
        };
        assert!(shows(true, false));
        assert!(!shows(true, true));
        assert!(!shows(false, false));
    }

    #[test]
    fn the_access_command_quotes_the_rule_and_the_script_whole() {
        let install = udev_install_script();
        let command = access_command();
        let parts: Vec<&str> = command.split('\'').collect();
        let [echo, rule, sudo, script, ""] = parts.as_slice() else {
            panic!("a part holds a quote: {command}");
        };
        assert_eq!((*echo, *sudo), ("echo ", " | sudo sh -c "));
        assert_eq!(*script, install.argv[2]);
        assert!(!rule.contains('#') && !rule.is_empty());
        let input = install.input.unwrap();
        let rules: Vec<&str> = input.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(rule.lines().collect::<Vec<_>>(), rules);
    }

    #[test]
    fn a_board_is_named_as_in_a_sentence() {
        assert_eq!(
            board_name(&["Pro Micro", "Super52840"]),
            "Pro Micro or Super52840"
        );
        assert_eq!(board_name(&[]), "Unknown board");
        assert_eq!(board_name(&["HOLYIOT"]), "HOLYIOT");
    }
}
