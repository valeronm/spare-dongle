#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used
)]

extern crate std;

use std::{fs, vec::Vec};

use super::*;

const FIXTURES: [(&str, DeviceKind); 3] = [
    ("air75-v2-report-map.hex", DeviceKind::Keyboard),
    ("mx-keys-report-map.hex", DeviceKind::Keyboard),
    ("mx-master-3s-report-map.hex", DeviceKind::Mouse),
];

fn fixture(name: &str) -> Vec<u8> {
    let path = std::format!("{}/../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(path).unwrap();
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// xorshift64: the corruptions repeat on every run, so a failure reproduces.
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
}

/// Prefixes with their size bits clear, so an item's size can be ORed in.
const ITEMS: [u8; 15] = [
    0x80, 0x90, 0xa0, 0xc0, 0x04, 0x14, 0x24, 0x74, 0x84, 0x94, 0xa4, 0xb4, 0x08, 0x18, 0x28,
];

const SIZES: [usize; 4] = [0, 1, 2, 4];

fn item_starts(map: &[u8]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < map.len() {
        starts.push(at);
        at += 1 + SIZES[usize::from(map[at] & 3)];
    }
    starts.push(map.len());
    starts
}

/// Half the values come from those the parser branches on, which random bytes seldom hit.
fn value(rng: &mut Rng, size: usize) -> Vec<u8> {
    const LIKELY: [u32; 12] = [
        0,
        1,
        2,
        6,
        7,
        8,
        0x0c,
        0x10,
        0x30,
        0xff,
        0xffff,
        0xffff_ffff,
    ];
    let v = if rng.below(2) == 0 {
        LIKELY[rng.below(LIKELY.len())]
    } else {
        rng.next() as u32
    };
    v.to_le_bytes()[..SIZES[size]].to_vec()
}

fn item(rng: &mut Rng) -> Vec<u8> {
    let size = rng.below(4);
    let mut item = std::vec![ITEMS[rng.below(ITEMS.len())] | size as u8];
    item.extend(value(rng, size));
    item
}

fn insert_item(map: &mut Vec<u8>, rng: &mut Rng) {
    let starts = item_starts(map);
    let at = starts[rng.below(starts.len())];
    map.splice(at..at, item(rng));
}

/// A run of one item fills the parser's lists of usages, pushed globals, report IDs and nested
/// collections.
fn random_map(rng: &mut Rng) -> Vec<u8> {
    let mut map = Vec::new();
    for _ in 0..rng.below(40) {
        let item = item(rng);
        let times = if rng.below(4) == 0 {
            1 + rng.below(20)
        } else {
            1
        };
        for _ in 0..times {
            map.extend(&item);
        }
    }
    map
}

fn corrupt(map: &mut Vec<u8>, rng: &mut Rng) {
    for _ in 0..=rng.below(4) {
        if map.is_empty() {
            map.push(rng.next() as u8);
            continue;
        }
        let at = rng.below(map.len());
        match rng.below(6) {
            0 => map[at] = rng.next() as u8,
            1 => map[at] ^= 1 << rng.below(8),
            2 => {
                map.remove(at);
            }
            3 => map.insert(at, rng.next() as u8),
            4 => insert_item(map, rng),
            _ => map.truncate(at),
        }
    }
}

fn ends_in_range(offset: u16, width: u32) {
    assert!(u32::from(offset) + width <= u32::from(u16::MAX));
}

fn check_offsets(m: &Hidmap) {
    assert!(usize::from(m.count) <= HIDMAP_FIELDS_MAX);
    for f in &m.fields[..usize::from(m.count)] {
        ends_in_range(f.bit_offset, u32::from(f.size) * u32::from(f.count));
    }
    let p = &m.pointer;
    for v in [p.buttons, p.x, p.y, p.wheel, p.pan] {
        ends_in_range(v.bit_offset, u32::from(v.size));
    }
}

#[test]
fn every_fixture_parses() {
    for (name, kind) in FIXTURES {
        let mut m = Hidmap::default();
        assert_eq!(parse(&fixture(name), kind, &mut m), Ok(()), "{name}");
    }
}

#[test]
fn a_corrupted_map_is_refused_or_read_within_its_reports() {
    let mut rng = Rng(0x5eed_d0d6_1e00_0001);
    let mut m = Hidmap::default();

    for (name, kind) in FIXTURES {
        let original = fixture(name);
        for _ in 0..100_000 {
            let mut map = original.clone();
            corrupt(&mut map, &mut rng);
            if parse(&map, kind, &mut m).is_ok() {
                check_offsets(&m);
            }
        }
    }
}

#[test]
fn a_random_map_is_refused_or_read_within_its_reports() {
    let mut rng = Rng(0x5eed_d0d6_1e00_0002);
    let mut m = Hidmap::default();

    for i in 0..300_000 {
        let kind = if i % 2 == 0 {
            DeviceKind::Keyboard
        } else {
            DeviceKind::Mouse
        };
        if parse(&random_map(&mut rng), kind, &mut m).is_ok() {
            check_offsets(&m);
        }
    }
}
