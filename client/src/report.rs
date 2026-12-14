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
    let rows = vec![
        ("board", board),
        ("firmware", firmware),
        ("protocol", s.protocol().name().to_string()),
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
    ];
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
        return vec![(slot.kind.name(), "not paired".into())];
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
    if let Some((text, _)) = device_security(s.protocol(), dev.pairing) {
        rows.push(("security", text));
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

pub fn window_state(window: &PairingWindow) -> String {
    let detail = match window {
        PairingWindow::Closed => return "closed".into(),
        PairingWindow::Pairing => return KEYBOARD_PAIRING.into(),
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
