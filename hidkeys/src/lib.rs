//! Translates a Bluetooth device's input reports into the dongle's reports by its report map.

#![no_std]

use hidmap::{Hidmap, HidmapField, HidmapPointer, HidmapShape, HidmapTarget, HidmapValue};
use report::{REPORT_KEY_FIRST, REPORT_KEYS_LEN, Report, ReportMouse};

pub const HIDKEYS_SOURCES: usize = 4;
/// One each of keyboard, consumer and system.
pub const HIDKEYS_REPORTS_MAX: usize = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HidkeysSource {
    report_id: u8,
    down: [u8; REPORT_KEYS_LEN],
}

/// The keys each keyboard report ID holds down, one bit per usage.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hidkeys {
    sources: [HidkeysSource; HIDKEYS_SOURCES],
    count: u8,
}

/// Whether `width` bits from `offset` lie within a report of `len` bytes.
fn ends_within(offset: u16, width: u32, len: usize) -> bool {
    let bits = u64::try_from(len).map_or(u64::MAX, |len| len.saturating_mul(8));
    u64::from(offset).saturating_add(u64::from(width)) <= bits
}

fn fits(f: &HidmapField, len: usize) -> bool {
    ends_within(
        f.bit_offset,
        u32::from(f.size).saturating_mul(u32::from(f.count)),
        len,
    )
}

/// Bits past the 32nd are dropped.
fn bits_at(data: &[u8], offset: u32, size: u8) -> u32 {
    let mut v = 0u32;
    for i in 0..u32::from(size) {
        let bit = offset.saturating_add(i);
        let byte = usize::try_from(bit / 8).ok().and_then(|at| data.get(at));
        if byte.is_some_and(|b| b & (1u8 << (bit % 8)) != 0) {
            v |= 1u32.checked_shl(i).unwrap_or(0);
        }
    }
    v
}

/// The usage the field's value `i` reports as down.
fn usage_at(f: &HidmapField, data: &[u8], i: u8) -> Option<u32> {
    let offset =
        u32::from(f.bit_offset).saturating_add(u32::from(i).saturating_mul(u32::from(f.size)));
    let v = bits_at(data, offset, f.size);
    match f.shape {
        HidmapShape::Bits => (v != 0).then(|| u32::from(f.usage_min).saturating_add(u32::from(i))),
        HidmapShape::Array => {
            if v < u32::from(f.logical_min) || v > u32::from(f.logical_max) {
                return None;
            }
            v.checked_sub(u32::from(f.logical_min))?
                .checked_add(u32::from(f.usage_min))
        }
    }
}

fn keys_down(f: &HidmapField, data: &[u8], down: &mut [u8; REPORT_KEYS_LEN]) {
    for i in 0..f.count {
        let Some(usage) = usage_at(f, data, i).and_then(|u| u8::try_from(u).ok()) else {
            continue;
        };
        if usage >= REPORT_KEY_FIRST
            && let Some(byte) = down.get_mut(usize::from(usage / 8))
        {
            *byte |= 1 << (usage % 8);
        }
    }
}

/// The first usage the field reports that the USB report descriptors declare for `report`'s kind,
/// or 0.
fn first_usage(f: &HidmapField, data: &[u8], report: fn(u16) -> Report) -> u16 {
    (0..f.count)
        .filter_map(|i| usage_at(f, data, i).and_then(|u| u16::try_from(u).ok()))
        .find(|&u| report(u).usage_declared())
        .unwrap_or(0)
}

impl Hidkeys {
    fn source_for(&mut self, report_id: u8) -> Option<&mut [u8; REPORT_KEYS_LEN]> {
        let count = usize::from(self.count);
        let held = self
            .sources
            .iter()
            .take(count)
            .position(|s| s.report_id == report_id);
        let at = match held {
            Some(at) => at,
            None => {
                let s = self.sources.get_mut(count)?;
                s.report_id = report_id;
                self.count = self.count.saturating_add(1);
                count
            }
        };
        self.sources.get_mut(at).map(|s| &mut s.down)
    }

    fn held(&self) -> [u8; REPORT_KEYS_LEN] {
        let mut keys = [0; REPORT_KEYS_LEN];
        for s in self.sources.iter().take(usize::from(self.count)) {
            for (k, d) in keys.iter_mut().zip(s.down) {
                *k |= d;
            }
        }
        keys
    }

    /// Passes `emit` one report for each kind this input report carries; `data` excludes the
    /// report ID. A report too short for a field it carries gives none, and keyboard reports past
    /// `HIDKEYS_SOURCES` report IDs are ignored.
    pub fn translate(
        &mut self,
        map: &Hidmap,
        report_id: u8,
        data: &[u8],
        mut emit: impl FnMut(Report),
    ) {
        let fields = || {
            map.fields
                .iter()
                .take(usize::from(map.count))
                .filter(move |f| f.report_id == report_id)
        };
        if fields().any(|f| !fits(f, data.len())) {
            return;
        }
        let mut down: Option<&mut [u8; REPORT_KEYS_LEN]> = None;
        let mut consumer = None;
        let mut system = None;
        for f in fields() {
            match f.target {
                HidmapTarget::Keyboard => {
                    let d = match down.take() {
                        Some(d) => d,
                        None => {
                            let Some(d) = self.source_for(report_id) else {
                                return;
                            };
                            *d = [0; REPORT_KEYS_LEN];
                            d
                        }
                    };
                    keys_down(f, data, d);
                    down = Some(d);
                }
                HidmapTarget::Consumer => {
                    let usage = consumer.get_or_insert(0);
                    if *usage == 0 {
                        *usage = first_usage(f, data, Report::Consumer);
                    }
                }
                HidmapTarget::System => {
                    let usage = system.get_or_insert(0);
                    if *usage == 0 {
                        *usage = first_usage(f, data, Report::System);
                    }
                }
            }
        }
        if down.is_some() {
            emit(Report::Keyboard(self.held()));
        }
        if let Some(usage) = consumer {
            emit(Report::Consumer(usage));
        }
        if let Some(usage) = system {
            emit(Report::System(usage));
        }
    }
}

#[inline(never)]
fn value_at(v: &HidmapValue, data: &[u8]) -> i32 {
    let raw = bits_at(data, u32::from(v.bit_offset), v.size);
    let unused = 32u32.saturating_sub(u32::from(v.size));
    if v.is_signed {
        (raw.wrapping_shl(unused) as i32).wrapping_shr(unused)
    } else {
        raw as i32
    }
}

fn clamp_xy(v: i32) -> i16 {
    v.clamp(i32::from(-i16::MAX), i32::from(i16::MAX)) as i16
}

fn clamp_wheel(v: i32) -> i8 {
    v.clamp(i32::from(-i8::MAX), i32::from(i8::MAX)) as i8
}

/// The mouse report a pointer input report carries; none for another report ID or a report too
/// short for the pointer's values. `data` excludes the report ID.
pub fn pointer(p: &HidmapPointer, report_id: u8, data: &[u8]) -> Option<Report> {
    let values = [p.buttons, p.x, p.y, p.wheel, p.pan];
    if report_id != p.report_id
        || !values
            .iter()
            .all(|v| ends_within(v.bit_offset, u32::from(v.size), data.len()))
    {
        return None;
    }
    Some(Report::Mouse(ReportMouse {
        buttons: value_at(&p.buttons, data) as u16,
        x: clamp_xy(value_at(&p.x, data)),
        y: clamp_xy(value_at(&p.y, data)),
        wheel: clamp_wheel(value_at(&p.wheel, data)),
        pan: clamp_wheel(value_at(&p.pan, data)),
    }))
}

#[cfg(test)]
mod tests;
