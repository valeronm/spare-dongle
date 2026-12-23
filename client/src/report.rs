use crate::protocol::ProtocolInfo as _;
use crate::protocol::{Link, PairingWindow, Running, Slot, SlotStatus, Status};
use crate::words::*;

pub fn status_lines(s: &Status, running: &Running, devices: &[SlotStatus]) -> Vec<String> {
    let (link, offer) = match &s.link {
        Link::Nuphy(nuphy) => (
            nuphy
                .own
                .map_or(String::new(), |own| format!(" ({})", paired(own))),
            format!(", {}", pairing_offer(nuphy.forced)),
        ),
        _ => (String::new(), String::new()),
    };
    let counters: Vec<String> = s
        .protocol()
        .counters()
        .iter()
        .filter_map(|&counter| Some(format!("{} {}", counter.name(), s.counters.get(counter)?)))
        .collect();
    let link = if s.protocol().has_esb() && link_health(s) > LinkHealth::NotPaired {
        format!("{} on channel {}{link}", state_name(s), s.channel)
    } else {
        state_name(s).to_string()
    };
    let [board, firmware] = board_and_firmware(running);
    let mut rows = vec![
        ("board", board),
        ("firmware", firmware),
        ("protocol", s.protocol().name().to_string()),
    ];
    if let Some(rating) = protocol_security(s.protocol()) {
        rows.push(("security", rating.into()));
    }
    rows.extend([
        ("link", link),
        (
            "pairing",
            format!("{}{offer}", window_state(&s.pairing_window)),
        ),
        ("usb", usb_state(s.usb_live, s.usb_suspended).to_string()),
        (
            "uptime",
            format!("{}, {}", uptime(s.uptime_ms), reset_by(s.reset_cause)),
        ),
        ("counters", counters.join(" ")),
        (
            "history",
            format!(
                "{} minutes, {} events held",
                s.minute_next.saturating_sub(s.minute_oldest),
                s.events_total.saturating_sub(s.events_oldest)
            ),
        ),
    ]);
    let mut lines = labeled(rows);
    for d in devices {
        if let Some(slot) = s.slot(d.slot) {
            lines.push(String::new());
            lines.extend(labeled(slot_rows(s, slot, d)));
        }
    }
    lines
}

fn labeled(rows: Vec<(&str, String)>) -> Vec<String> {
    rows.into_iter()
        .map(|(label, value)| status_label(label) + &value)
        .collect()
}

fn slot_rows(s: &Status, slot: &Slot, d: &SlotStatus) -> Vec<(&'static str, String)> {
    let Some(dev) = &d.held else {
        return vec![(s.kind_name(d.slot), "not paired".into())];
    };
    let (label, details) = match (&s.link, &dev.unifying) {
        (_, Some(k)) => {
            let (label, kind) = match unifying_kind(k.kind) {
                Some(kind) => (kind, String::new()),
                None => ("device", format!(", type {:#04x}", k.kind)),
            };
            let details = format!(", serial {}, WPID {}{kind}", hex(&k.serial), hex(&k.wpid));
            (label, details)
        }
        (Link::Nuphy(nuphy), _) => (
            slot.kind.name(),
            nuphy
                .keyboard_id
                .map_or(String::new(), |id| format!(", ID {}", hex(&id))),
        ),
        _ => (slot.kind.name(), String::new()),
    };
    let state = slot_connection(slot);
    let name = joined(&name_parts(
        shown_name(dev.name.as_deref()),
        dev.pairing.is_some_and(|p| p.bolt),
    ));
    let mut rows = vec![(label, format!("{name}{details}, {state}"))];
    if s.signal_shown(dev) {
        let level = dev
            .signal
            .map_or(String::new(), |dbm| format!("{dbm} dBm, "));
        rows.push((
            "signal",
            format!("{level}{}", last_packet(dev.last_packet_ms)),
        ));
    }
    if let Some(b) = dev.battery {
        rows.push(("battery", battery(b)));
    }
    if let Some(p) = dev.pairing {
        rows.push(("security", pairing(p)));
    }
    if let Some(link) = dev.link {
        rows.push(("params", params_text(&link.params)));
        rows.push(("asked", asked_text(link.asked.as_ref())));
    }
    let counters: Vec<String> = s
        .protocol()
        .counters()
        .iter()
        .filter_map(|&counter| Some(format!("{} {}", counter.name(), dev.get(counter)?)))
        .collect();
    rows.push(("counters", counters.join(" ")));
    if s.connected(d.slot) {
        rows.push(("latency", latency(dev.latency)));
    }
    rows
}

fn window_state(window: &PairingWindow) -> String {
    let detail = match window {
        PairingWindow::Closed => return "closed".into(),
        PairingWindow::Pairing => return DEVICE_PAIRING.into(),
        PairingWindow::Open { .. } => None,
        PairingWindow::Picking { sole: None, .. } => {
            Some("waiting for a device to be picked".into())
        }
        PairingWindow::Picking { sole: Some(c), .. } => {
            Some(sole_pairs_in(c.name.as_deref(), c.left))
        }
        PairingWindow::Picked { name, .. } => Some(pairing_picked(name.as_deref())),
        PairingWindow::PasskeyAwaited(a) => Some(format!(
            "{}: {}",
            waits_for_passkey(waiting_device(a)),
            passkey_entry(a)
        )),
    };
    std::iter::once("open".to_string())
        .chain(window.closes_in().map(closes_in))
        .chain(detail)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Device;
    use crate::device::testing::{Fake, parts};
    use crate::protocol::testing::{
        awaited, clicked, counting_down, held, mouse_status, nuphy, opened, running, status_of,
        unifying, unpaired,
    };
    use crate::protocol::{Command, DeviceKind, Pairing, Protocol, SlotDevice};
    use std::time::Duration;

    #[test]
    fn the_pairing_row_names_the_picked_device() {
        assert_eq!(
            window_state(&PairingWindow::Picked {
                name: Some("MX Keys".into()),
                closes_in: Duration::from_secs(42),
            }),
            "open, closes in 42 s, pairing MX Keys"
        );
    }

    #[test]
    fn the_pairing_row_puts_the_seconds_left_before_the_device_heard_alone() {
        assert_eq!(
            window_state(&counting_down(3)),
            "open, closes in 42 s, MX Master 3S pairs in 3 s unless another device is heard"
        );
    }

    fn lines(s: &Status) -> Vec<String> {
        status_lines(s, &running(), std::slice::from_ref(&s.device))
    }

    #[test]
    fn a_bluetooth_status_shows_no_channel_or_signal() {
        let mut s = status_of(Protocol::Bluetooth);
        held(&mut s.device).signal = None;
        let lines = lines(&s);
        let link = lines.iter().find(|l| l.starts_with("link")).unwrap();
        assert!(link.ends_with("not connected"), "{link}");
        assert!(!lines.iter().any(|l| l.starts_with("signal")));
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("protocol") && l.ends_with("Bluetooth"))
        );
    }

    #[test]
    fn a_connected_bluetooth_keyboard_shows_its_signal_and_last_packet() {
        let mut s = status_of(Protocol::Bluetooth);
        s.slots[0].connected = true;
        held(&mut s.device).signal = Some(-58);
        held(&mut s.device).last_packet_ms = Some(400);
        let lines = lines(&s);
        let signal = lines.iter().find(|l| l.starts_with("signal")).unwrap();
        assert!(
            signal.ends_with(" -58 dBm, last packet 400 ms ago"),
            "{signal}"
        );
        let link = lines.iter().find(|l| l.starts_with("link")).unwrap();
        assert!(!link.contains("channel"), "{link}");
    }

    #[test]
    fn a_nuphy_status_with_no_reading_shows_no_signal_level() {
        let mut s = status_of(Protocol::Nuphy);
        held(&mut s.device).signal = None;
        held(&mut s.device).last_packet_ms = None;
        let lines = lines(&s);
        let signal = lines.iter().find(|l| l.starts_with("signal")).unwrap();
        assert!(signal.ends_with(" no packet since boot"), "{signal}");
        assert!(!signal.contains("dBm"), "{signal}");
    }

    #[test]
    fn a_radio_that_failed_to_start_is_reported_in_any_protocol() {
        for protocol in Protocol::ALL {
            let mut s = status_of(protocol);
            s.radio_failed = true;
            let lines = lines(&s);
            let link = lines.iter().find(|l| l.starts_with("link")).unwrap();
            assert_eq!(link, "link      the radio failed to start", "{protocol:?}");
        }
    }

    #[test]
    fn a_device_not_connected_shows_no_latency() {
        let s = status_of(Protocol::Bluetooth);
        assert!(s.device.held.as_ref().is_some_and(|d| d.latency.is_some()));
        let lines = lines(&s);
        assert!(
            lines.iter().any(|l| l.contains("not connected")),
            "{lines:#?}"
        );
        assert!(
            !lines.iter().any(|l| l.starts_with("latency")),
            "{lines:#?}"
        );
    }

    #[test]
    fn a_device_that_asked_nothing_says_so() {
        let mut s = mouse_status();
        if let Some(link) = &mut held(&mut s.device).link {
            link.asked = None;
        }
        let lines = status_lines(&s, &running(), std::slice::from_ref(&s.device));
        assert!(
            lines.contains(&"asked     nothing".to_string()),
            "{lines:#?}"
        );
    }

    #[test]
    fn a_bolt_device_is_marked_after_its_name() {
        let mut s = mouse_status();
        held(&mut s.device).pairing = Some(Pairing {
            secure: true,
            passkey: true,
            bolt: true,
        });
        let lines = status_lines(&s, &running(), std::slice::from_ref(&s.device));
        assert!(
            lines.contains(&"mouse     MX Master 3S · Bolt, connected".to_string()),
            "{lines:#?}"
        );
    }

    /// A Unifying dongle with an MX Keys in slot 0 and a K780 in slot 4, answering each slot's
    /// status as the slot asked.
    fn two_unifying_keyboards() -> Device<Fake> {
        Device::numbered_from(
            Fake::new(|req| {
                assert_eq!(req[0], Command::Status as u8);
                let slot = req[6];
                let reply = crate::protocol::testing::edit(
                    &crate::protocol::testing::status_running(Protocol::Unifying as u8),
                    |w| {
                        w.slot_count = 6;
                        w.slots = [diagwire::Slot {
                            kind: DeviceKind::Keyboard as u8,
                            stored: false,
                            ready: false,
                            used_last: false,
                        }; 6];
                        for n in [0, 4] {
                            w.slots[n].stored = true;
                            w.slots[n].ready = true;
                        }
                        w.slot = slot;
                        if slot == 4 {
                            w.keyboard_id[..2].copy_from_slice(&[0x40, 0x1b]);
                            w.keyboard_serial = [0x11, 0x22, 0x33, 0x44];
                            w.name = [0; diagwire::NAME_MAX];
                            w.name[..4].copy_from_slice(b"K780");
                        }
                    },
                );
                parts(req[0], req[1], &reply)
            }),
            0,
        )
    }

    #[test]
    fn each_unifying_keyboard_shows_its_own_serial_and_wpid() {
        let mut dev = two_unifying_keyboards();
        let s = dev.status().unwrap();
        let lines = status_lines(&s, &running(), &dev.shown(&s).unwrap());
        let keyboards: Vec<_> = lines.iter().filter(|l| l.starts_with("keyboard")).collect();
        assert_eq!(
            keyboards,
            [
                "keyboard  MX Keys, serial b8bcd5b3, WPID 7015, connected",
                "keyboard  K780, serial 11223344, WPID 401b, connected",
            ]
        );
    }

    #[test]
    fn a_bluetooth_status_has_a_section_for_each_shown_slot() {
        let s = mouse_status();
        let keyboard = SlotStatus {
            slot: 0,
            held: Some(SlotDevice {
                name: Some("MX Keys".into()),
                signal: None,
                last_packet_ms: None,
                packets: 10,
                gaps: None,
                link_losses: None,
                latency: None,
                pairing: None,
                battery: None,
                link: None,
                unifying: None,
            }),
        };
        assert_eq!(
            status_lines(&s, &running(), &[keyboard, s.device.clone()]),
            [
                "board     promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1",
                "firmware  0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021",
                "protocol  Bluetooth",
                "link      connected",
                "pairing   closed",
                "usb       live",
                "uptime    50d 02:25:19, reset by pin",
                "counters  dropped 2 usb-retries 5 merges 6",
                "history   1440 minutes, 512 events held",
                "",
                "keyboard  MX Keys, not connected",
                "counters  packets 10",
                "",
                "mouse     MX Master 3S, connected",
                "signal    -60 dBm, last packet 250 ms ago",
                "security  secure, no passkey",
                "params    7.5 ms, latency 44, timeout 2.16 s, 1M",
                "asked     7.5–11.25 ms, latency 44, timeout 2.16 s",
                "counters  packets 2000",
                "latency   no report yet",
            ]
        );
    }

    #[test]
    fn a_slot_with_nothing_paired_says_so() {
        let mut s = status_of(Protocol::Bluetooth);
        s.slots[0].stored = false;
        s.device.held = None;
        let lines = lines(&s);
        assert!(
            lines.contains(&"keyboard  not paired".to_string()),
            "{lines:#?}"
        );
    }

    #[test]
    fn a_slot_holding_no_device_shows_nothing_of_one() {
        let payload = crate::protocol::testing::edited("status-slot1.hex", |w| {
            w.slots[1].stored = false;
            w.slots[1].ready = false;
            w.battery.level = 80;
        });
        let s = crate::protocol::read_status(&payload).unwrap().unwrap();
        let lines = lines(&s);
        let section = lines.split(String::is_empty).next_back().unwrap();
        assert_eq!(section, ["mouse     not paired"]);
    }

    #[test]
    fn a_status_shows_the_passkey_a_keyboard_waits_for() {
        let mut s = status_of(Protocol::Bluetooth);
        s.pairing_window = awaited(42, Some("MX Keys"));
        assert!(
            lines(&s)
                .contains(&"pairing   open, MX Keys waits for the passkey: 000042".to_string()),
            "{:#?}",
            lines(&s)
        );
    }

    #[test]
    fn a_status_shows_the_clicks_a_mouse_waits_for() {
        let mut s = status_of(Protocol::Bluetooth);
        s.pairing_window = clicked(623, Some("MX Master"));
        let want = "pairing   open, MX Master waits for the passkey: \
                    right, left, left, right, right, left, right, right, right, right";
        assert!(lines(&s).contains(&want.to_string()), "{:#?}", lines(&s));
    }

    #[test]
    fn prints_an_unpaired_nuphy_link_without_a_channel() {
        let mut s = unpaired(Protocol::Nuphy);
        s.channel = 2;
        assert_eq!(lines(&s)[4], "link      not paired");
    }

    #[test]
    fn prints_the_signal_of_a_device_not_connected_as_of_a_connected_one() {
        let mut s = status_of(Protocol::Nuphy);
        s.slots[0].connected = false;
        held(&mut s.device).signal = Some(-85);
        held(&mut s.device).last_packet_ms = Some(45_000);
        let lines = lines(&s);
        assert!(
            lines.contains(&"signal    -85 dBm, last packet 45 s ago".to_string()),
            "{lines:#?}"
        );
    }

    #[test]
    fn prints_no_signal_or_counters_for_a_slot_with_nothing_paired() {
        let lines = lines(&unpaired(Protocol::Nuphy));
        assert!(!lines.iter().any(|l| l.starts_with("signal")), "{lines:#?}");
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("counters")).count(),
            1,
            "{lines:#?}"
        );
    }

    #[test]
    fn prints_a_keyboard_pairing_on_the_pairing_row() {
        let mut s = status_of(Protocol::Nuphy);
        s.pairing_window = PairingWindow::Pairing;
        assert_eq!(
            lines(&s)[5],
            "pairing   a device is pairing, offers channels 62 52 44, set by hand"
        );
    }

    #[test]
    fn prints_a_nuphy_status() {
        let s = opened(status_of(Protocol::Nuphy));
        assert_eq!(
            lines(&s),
            [
                "board     promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1",
                "firmware  0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021",
                "protocol  NuPhy",
                "security  no protection",
                "link      connected on channel 26 (paired 26 30 34)",
                "pairing   open, closes in 30 s, offers channels 62 52 44, set by hand",
                "usb       live",
                "uptime    50d 02:25:19, reset by pin",
                "counters  invalid 1 dropped 2 usb-retries 5 merges 6 surveys 7",
                "history   1440 minutes, 512 events held",
                "",
                "keyboard  MX Keys, ID 7015a329, connected",
                "signal    -71 dBm, last packet 12 ms ago",
                "battery   85%, charging",
                "counters  packets 1000 losses 4 gaps 8",
                "latency   0.9 ms average, 4.2 ms max",
            ]
        );
    }

    #[test]
    fn prints_closed_pairing_in_a_nuphy_status() {
        let mut s = status_of(Protocol::Nuphy);
        s.pairing_window = PairingWindow::Closed;
        assert!(
            lines(&s)
                .contains(&"pairing   closed, offers channels 62 52 44, set by hand".to_string())
        );
    }

    #[test]
    fn prints_a_unifying_status() {
        let s = opened(status_of(Protocol::Unifying));
        assert_eq!(
            lines(&s),
            [
                "board     promicro_nrf52840, bootloader Adafruit 0.6.0, SoftDevice S140 6.1.1",
                "firmware  0.12.0, commit 56ea0a1f0cc19742 (dirty), build ID 3b0bdcb98d22e021",
                "protocol  Unifying",
                "security  weak at any time",
                "link      connected on channel 62",
                "pairing   open, closes in 30 s",
                "usb       live",
                "uptime    50d 02:25:19, reset by pin",
                "counters  invalid 1 dropped 2 usb-retries 5 merges 6",
                "history   1440 minutes, 512 events held",
                "",
                "keyboard  MX Keys, serial b8bcd5b3, WPID 7015, connected",
                "signal    -71 dBm, last packet 12 ms ago",
                "battery   85%, charging",
                "counters  packets 1000",
                "latency   0.9 ms average, 4.2 ms max",
            ]
        );
    }

    #[test]
    fn a_unifying_status_with_nothing_paired_says_no_device_is_paired() {
        let lines = lines(&unpaired(Protocol::Unifying));
        assert!(
            lines.contains(&"device    not paired".to_string()),
            "{lines:#?}"
        );
        assert_eq!(lines[4], "link      not paired");
    }

    #[test]
    fn a_nuphy_keyboard_line_holds_what_is_known_of_the_keyboard() {
        let id = [0x70, 0x15, 0xa3, 0x29];
        for (id, name, line) in [
            (Some(id), None, "keyboard  unnamed, ID 7015a329, connected"),
            (
                None,
                Some("NuPhy Air75 V2"),
                "keyboard  NuPhy Air75 V2, connected",
            ),
            (None, None, "keyboard  unnamed, connected"),
        ] {
            let mut s = status_of(Protocol::Nuphy);
            nuphy(&mut s).keyboard_id = id;
            held(&mut s.device).name = name.map(String::from);
            let lines = lines(&s);
            assert!(lines.contains(&line.to_string()), "{lines:#?}");
        }
    }

    #[test]
    fn a_unifying_device_line_is_labeled_with_its_type() {
        for (kind, line) in [
            (
                2,
                "mouse     MX Keys, serial b8bcd5b3, WPID 7015, connected",
            ),
            (
                4,
                "presenter MX Keys, serial b8bcd5b3, WPID 7015, connected",
            ),
            (
                0x7f,
                "device    MX Keys, serial b8bcd5b3, WPID 7015, type 0x7f, connected",
            ),
        ] {
            let mut s = status_of(Protocol::Unifying);
            unifying(&mut s).kind = kind;
            let lines = lines(&s);
            assert!(lines.contains(&line.to_string()), "{lines:#?}");
        }
    }

    #[test]
    fn a_keyboard_without_a_name_prints_as_unnamed() {
        let mut s = status_of(Protocol::Unifying);
        held(&mut s.device).name = None;
        assert!(
            lines(&s)
                .contains(&"keyboard  unnamed, serial b8bcd5b3, WPID 7015, connected".to_string())
        );
    }
}
