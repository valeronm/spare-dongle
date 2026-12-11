#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::panic
)]

extern crate std;

use std::vec::Vec;

use super::*;
use hidmap::HIDMAP_FIELDS_MAX;
use report::REPORT_CONSUMER_MAX;

/// xorshift64: the inputs repeat on every run, so a failure reproduces.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// Half the time one of the values the translator branches on, which random numbers seldom
    /// hit.
    fn pick(&mut self, likely: &[u64], max: u64) -> u64 {
        if self.below(2) == 0 {
            likely[self.below(likely.len())].min(max)
        } else {
            self.next() % (max + 1)
        }
    }
}

const REPORT_IDS: [u8; 6] = [0, 1, 2, 3, 4, 5];

fn report_id(rng: &mut Rng) -> u8 {
    REPORT_IDS[rng.below(REPORT_IDS.len())]
}

fn field(rng: &mut Rng) -> HidmapField {
    HidmapField {
        report_id: report_id(rng),
        target: [
            HidmapTarget::Keyboard,
            HidmapTarget::Consumer,
            HidmapTarget::System,
        ][rng.below(3)],
        shape: [HidmapShape::Bits, HidmapShape::Array][rng.below(2)],
        bit_offset: rng.pick(&[0, 8, 16, 0xfff8], 0xffff) as u16,
        size: rng.pick(&[1, 8, 16, 32, 33], 0xff) as u8,
        count: rng.pick(&[1, 6, 8, 0xff], 0xff) as u8,
        usage_min: rng.pick(
            &[0, 1, 0xe0, 0x81, REPORT_CONSUMER_MAX.into(), 0xffff],
            0xffff,
        ) as u16,
        logical_min: rng.pick(&[0, 1, 0xffff], 0xffff) as u16,
        logical_max: rng.pick(&[0, 0xff, REPORT_CONSUMER_MAX.into(), 0xffff], 0xffff) as u16,
    }
}

fn value(rng: &mut Rng) -> HidmapValue {
    HidmapValue {
        bit_offset: rng.pick(&[0, 8, 16, 0xfff8], 0xffff) as u16,
        size: rng.pick(&[0, 1, 8, 16, 31, 32, 33], 0xff) as u8,
        is_signed: rng.below(2) == 0,
    }
}

fn map(rng: &mut Rng) -> Hidmap {
    let count = rng.below(HIDMAP_FIELDS_MAX + 1);
    let mut fields = Hidmap::default().fields;
    for f in &mut fields[..count] {
        *f = field(rng);
    }
    Hidmap {
        fields,
        count: count as u8,
        pointer: HidmapPointer {
            report_id: report_id(rng),
            buttons: value(rng),
            x: value(rng),
            y: value(rng),
            wheel: value(rng),
            pan: value(rng),
        },
        ..Hidmap::default()
    }
}

fn data(rng: &mut Rng) -> Vec<u8> {
    let len = rng.pick(&[0, 1, 7, 8, 64], 64) as usize;
    (0..len)
        .map(|_| rng.pick(&[0, 0xff, 0x04, 0x80], 0xff) as u8)
        .collect()
}

fn fields_fit(m: &Hidmap, id: u8, len: usize) -> bool {
    m.fields[..usize::from(m.count)]
        .iter()
        .filter(|f| f.report_id == id)
        .all(|f| {
            (u64::from(f.bit_offset) + u64::from(f.size) * u64::from(f.count)) <= len as u64 * 8
        })
}

fn check_reports(reports: &[Report], m: &Hidmap, id: u8, len: usize) {
    assert!(reports.len() <= HIDKEYS_REPORTS_MAX);
    if !fields_fit(m, id, len) {
        assert!(reports.is_empty());
    }
    let mut last = None;
    for r in reports {
        let place = match *r {
            Report::Keyboard(keys) => {
                assert_eq!(keys[0] & ((1 << REPORT_KEY_FIRST) - 1), 0);
                0
            }
            Report::Consumer(usage) => {
                assert!(usage == 0 || r.usage_declared(), "{r:?}");
                1
            }
            Report::System(usage) => {
                assert!(usage == 0 || r.usage_declared(), "{r:?}");
                2
            }
            Report::Mouse(_) => panic!("a translated report is never a mouse's"),
        };
        assert!(last.is_none_or(|l| l < place), "{reports:?}");
        last = Some(place);
    }
}

fn check_pointer(r: Option<Report>, p: &HidmapPointer, id: u8, len: usize) {
    let fits = [p.buttons, p.x, p.y, p.wheel, p.pan]
        .iter()
        .all(|v| u64::from(v.bit_offset) + u64::from(v.size) <= len as u64 * 8);
    match r {
        None => assert!(id != p.report_id || !fits),
        Some(Report::Mouse(m)) => {
            assert!(id == p.report_id && fits);
            assert!(m.x != i16::MIN && m.y != i16::MIN);
            assert!(m.wheel != i8::MIN && m.pan != i8::MIN);
        }
        Some(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_random_report_translates_to_what_the_host_accepts() {
    let mut rng = Rng(0x5eed_d0d6_1e00_0003);

    for _ in 0..20_000 {
        let m = map(&mut rng);
        let mut keys = Hidkeys::default();
        for _ in 0..20 {
            let id = report_id(&mut rng);
            let data = data(&mut rng);
            let mut reports = Vec::new();
            keys.translate(&m, id, &data, |r| reports.push(r));
            check_reports(&reports, &m, id, data.len());
            check_pointer(pointer(&m.pointer, id, &data), &m.pointer, id, data.len());
        }
    }
}
