use diagclient::protocol::{ProtocolInfo as _, Running, SlotStatus, Status};
use diagclient::words::{battery, shown_name, signal, slot_state, state_name, usb_state, version};

pub fn status_rows(
    s: &Status,
    running: &Running,
    slots: &[SlotStatus],
) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("firmware", version(running.identity.firmware_version)),
        ("protocol", s.protocol().name().to_string()),
        ("link", state_name(s).to_string()),
        ("usb", usb_state(s.usb_live, s.usb_suspended).to_string()),
    ];
    for d in slots {
        let Some(slot) = s.slot(d.slot) else { continue };
        let state = slot_state(s, slot);
        let Some(dev) = &d.held else {
            rows.push((slot.kind.name(), state.to_string()));
            continue;
        };
        rows.push((
            slot.kind.name(),
            format!("{}, {state}", shown_name(dev.name.as_deref())),
        ));
        if s.signal_shown(dev) {
            rows.push(("signal", signal(dev)));
        }
        if let Some(b) = dev.battery {
            rows.push(("battery", battery(b)));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use diagclient::protocol::SlotDevice;
    use diagclient::protocol::testing::{held, mouse_status, running};

    #[test]
    fn a_bluetooth_keyboard_and_mouse_show_a_row_each() {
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
        let rows: Vec<(&str, String)> = status_rows(&s, &running(), &[keyboard, s.device.clone()]);
        let expected: Vec<(&str, String)> = [
            ("firmware", "0.12.0"),
            ("protocol", "Bluetooth"),
            ("link", "connected"),
            ("usb", "live"),
            ("keyboard", "MX Keys, not connected"),
            ("mouse", "MX Master 3S, connected"),
            ("signal", "-60 dBm, last packet 250 ms ago"),
        ]
        .map(|(l, v)| (l, v.to_string()))
        .into();
        assert_eq!(rows, expected);
    }

    #[test]
    fn a_reported_battery_follows_its_device() {
        let mut s = mouse_status();
        held(&mut s.device).battery = Some(diagclient::protocol::Battery::Level(80, None));
        let rows = status_rows(&s, &running(), std::slice::from_ref(&s.device));
        let at = rows.iter().position(|(l, _)| *l == "mouse").unwrap();
        assert_eq!(rows[at + 2], ("battery", "80%".to_string()));
    }

    #[test]
    fn an_empty_slot_reports_a_failed_radio() {
        let mut s =
            diagclient::protocol::testing::status_of(diagclient::protocol::Protocol::Bluetooth);
        s.slots[0].stored = false;
        s.slots[0].connected = false;
        s.device.held = None;
        s.radio_failed = true;
        let rows = status_rows(&s, &running(), std::slice::from_ref(&s.device));
        assert!(
            rows.contains(&("keyboard", "the radio failed to start".to_string())),
            "{rows:#?}"
        );
    }

    #[test]
    fn an_empty_slot_says_not_paired() {
        let mut s =
            diagclient::protocol::testing::status_of(diagclient::protocol::Protocol::Bluetooth);
        s.slots[0].stored = false;
        s.slots[0].connected = false;
        s.device.held = None;
        let rows = status_rows(&s, &running(), std::slice::from_ref(&s.device));
        assert!(
            rows.contains(&("keyboard", "not paired".to_string())),
            "{rows:#?}"
        );
    }
}
