use std::ops::Range;

use anyhow::Result;
use chrono::{DateTime, Local};

use crate::device::{Device, Transport};
use crate::format::wall_clock;
use crate::protocol::{Event, Minute, SlotStatus, Status, StoredDevice, shown_slots};

pub(super) const EVENTS_KEPT: usize = 200;

/// One shown slot's status and minutes as last fetched.
pub(crate) struct SlotHistory {
    pub(crate) device: SlotStatus,
    pub(crate) minutes: Vec<(u32, Minute)>,
}

/// The dongle's status and history as last fetched, and the view's place in them, kept in step
/// with its indexes.
pub(crate) struct History {
    /// Slot 0's status, which carries the link-wide fields and the slot table.
    pub(crate) status: Status,
    pub(crate) boot: DateTime<Local>,
    /// The shown slots, in slot order.
    pub(crate) slots: Vec<SlotHistory>,
    pub(crate) events: Vec<(u32, Event)>,
    /// The number of the event shown at the top of the events list, or `None` to follow the newest.
    pub(crate) events_top: Option<u32>,
    /// The minutes the chart's right edge sits before the newest one.
    pub(crate) minutes_back: usize,
    /// Refetched only with new events, since under Bluetooth and Unifying every change to a stored
    /// device is logged as an event.
    pub(crate) devices: Vec<StoredDevice>,
}

pub(super) fn boot_time(s: &Status) -> DateTime<Local> {
    wall_clock(Local::now(), s.uptime_ms, 0)
}

impl History {
    pub(crate) fn new(status: Status) -> Self {
        let slots = shown_slots(&status.slots)
            .contains(&status.device.slot)
            .then(|| SlotHistory {
                device: status.device.clone(),
                minutes: Vec::new(),
            });
        History {
            boot: boot_time(&status),
            slots: slots.into_iter().collect(),
            status,
            events: Vec::new(),
            events_top: None,
            minutes_back: 0,
            devices: Vec::new(),
        }
    }

    /// `minutes_back` clamped so the chart stays full.
    pub(super) fn scrolled(&self, width: usize) -> usize {
        let held = self.slots.first().map_or(0, |slot| slot.minutes.len());
        self.minutes_back.min(held.saturating_sub(width))
    }

    pub(super) fn scroll_older(&mut self, width: usize) {
        self.minutes_back = self.scrolled(width) + HISTORY_STEP_MINUTES;
        self.minutes_back = self.scrolled(width);
    }

    pub(super) fn scroll_newer(&mut self, width: usize) {
        self.minutes_back = self.scrolled(width).saturating_sub(HISTORY_STEP_MINUTES);
    }

    pub(super) fn scroll_events(&mut self, step: EventsMove, rows: usize) {
        self.events_top = scrolled_top(&self.events, self.events_top, rows, step);
    }

    /// Keeps `s` even when a fetch fails.
    pub(crate) fn refresh<T: Transport>(&mut self, dev: &mut Device<T>, s: Status) -> Result<()> {
        if s.uptime_ms < self.status.uptime_ms {
            *self = History::new(s);
        } else {
            self.status = s;
        }
        let shown = shown_slots(&self.status.slots);
        self.slots.retain(|h| shown.contains(&h.device.slot));
        for slot in shown {
            let s = &self.status;
            let device = if slot == s.device.slot {
                s.device.clone()
            } else {
                dev.slot_status(slot)?
            };
            let at = self.slots.partition_point(|h| h.device.slot < slot);
            if self.slots.get(at).is_none_or(|h| h.device.slot != slot) {
                let minutes = Vec::new();
                self.slots.insert(at, SlotHistory { device, minutes });
            } else {
                self.slots[at].device = device;
            }
            let minutes = &mut self.slots[at].minutes;
            minutes.retain(|(i, _)| *i >= s.minute_oldest && *i < s.minute_next);
            let from = minutes.last().map_or(s.minute_oldest, |(i, _)| i + 1);
            minutes.extend(dev.minutes_between(from, s.minute_next, slot, s.protocol())?);
        }
        let s = &self.status;
        self.events
            .retain(|(i, _)| *i >= s.events_oldest && *i < s.events_total);
        let from = self.events.last().map_or(
            s.events_total.saturating_sub(EVENTS_KEPT as u32),
            |(i, _)| i + 1,
        );
        let new = dev.events_between(from, s.events_total)?;
        if !new.is_empty() {
            self.devices = crate::cli::stored_devices(dev, s.protocol())?;
        }
        self.events.extend(new);
        let excess = self.events.len().saturating_sub(EVENTS_KEPT);
        self.events.drain(..excess);
        Ok(())
    }
}

pub(super) const HISTORY_STEP_MINUTES: usize = 10;

#[derive(Clone, Copy)]
pub(super) enum EventsMove {
    Older(usize),
    Newer(usize),
    Newest,
    Oldest,
}

/// The held events to show, oldest first, ending at the one numbered `top` or, without one, at the
/// newest.
pub(super) fn events_window(
    events: &[(u32, Event)],
    top: Option<u32>,
    rows: usize,
) -> Range<usize> {
    let end = top.map_or(events.len(), |top| {
        events.partition_point(|(i, _)| *i <= top)
    });
    let end = at_least_a_page(end, events.len(), rows);
    end.saturating_sub(rows)..end
}

pub(super) fn at_least_a_page(end: usize, len: usize, rows: usize) -> usize {
    end.max(rows.min(len))
}

pub(super) fn scrolled_top(
    events: &[(u32, Event)],
    top: Option<u32>,
    rows: usize,
    step: EventsMove,
) -> Option<u32> {
    let end = events_window(events, top, rows).end;
    let end = match step {
        EventsMove::Older(n) => end.saturating_sub(n),
        EventsMove::Newer(n) => end + n,
        EventsMove::Newest => events.len(),
        EventsMove::Oldest => 0,
    };
    let end = at_least_a_page(end, events.len(), rows);
    (end < events.len()).then(|| events[end - 1].0)
}
