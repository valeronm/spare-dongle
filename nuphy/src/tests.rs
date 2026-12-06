#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::panic
)]

extern crate std;

use std::vec::Vec;

use super::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

const TYPES: [u8; 14] = [
    TYPE_HELLO,
    TYPE_NAME,
    TYPE_KEEPALIVE,
    TYPE_MOUSE,
    TYPE_KEYBOARD,
    TYPE_NKRO,
    TYPE_CONSUMER,
    TYPE_SYSTEM,
    TYPE_PAIR_REQUEST,
    TYPE_PAIR_CONFIRM,
    TYPE_STATUS,
    0x00,
    0xff,
    0x65,
];

fn long_frame(rng: &mut Rng) -> Vec<u8> {
    let mut f: Vec<u8> = (0..FRAME_LONG).map(|_| rng.byte()).collect();
    f[1] = TYPES[rng.next() as usize % TYPES.len()];
    f[FRAME_LONG - 2] = MARKER;
    f[FRAME_LONG - 1] = sum8(&f[..FRAME_LONG - 1]);
    f
}

fn expected(f: &[u8]) -> NuphyMsg {
    let d = &f[2..];
    let u16_at = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
    let ids = || NuphyIds {
        keyboard: d[..4].try_into().unwrap(),
        dongle: d[4..8].try_into().unwrap(),
    };
    match f[1] {
        TYPE_KEYBOARD => NuphyMsg::Keyboard(d[..8].try_into().unwrap()),
        TYPE_NKRO => NuphyMsg::Nkro(NuphyNkro {
            modifiers: d[0],
            keys: d[1..15].try_into().unwrap(),
        }),
        TYPE_MOUSE => NuphyMsg::Mouse(ReportMouse {
            buttons: d[0].into(),
            x: (d[1] as i8).into(),
            y: (d[2] as i8).into(),
            wheel: d[3] as i8,
            pan: d[4] as i8,
        }),
        TYPE_CONSUMER => NuphyMsg::Consumer(u16_at(0)),
        TYPE_SYSTEM => NuphyMsg::System(u16_at(0)),
        TYPE_PAIR_REQUEST => NuphyMsg::PairRequest(ids()),
        TYPE_PAIR_CONFIRM => NuphyMsg::PairConfirm(ids()),
        TYPE_HELLO => NuphyMsg::Hello,
        TYPE_NAME => NuphyMsg::Name(d[..20].try_into().unwrap()),
        _ => NuphyMsg::Ignored,
    }
}

#[test]
fn a_long_frame_with_its_marker_and_checksum_carries_what_its_type_names() {
    let mut rng = Rng(0x5eed_00f1_a2e5_0001);

    for _ in 0..100_000 {
        let f = long_frame(&mut rng);
        assert_eq!(parse(&f), expected(&f), "{f:02x?}");
    }
}

#[test]
fn a_long_frame_with_a_byte_changed_is_invalid() {
    let mut rng = Rng(0x5eed_00f1_a2e5_0002);

    for _ in 0..100_000 {
        let mut f = long_frame(&mut rng);
        let at = rng.next() as usize % f.len();
        f[at] ^= 1 + rng.byte() % 0xff;
        assert_eq!(parse(&f), NuphyMsg::Invalid, "{f:02x?}");
    }
}

#[test]
fn a_frame_of_any_other_length_is_invalid() {
    let mut rng = Rng(0x5eed_00f1_a2e5_0003);

    for len in (0..64).filter(|&l| l != FRAME_SHORT && l != FRAME_LONG) {
        for _ in 0..1_000 {
            let mut f: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
            if let Some(n) = f.len().checked_sub(1) {
                f[n] = sum8(&f[..n]);
            }
            assert_eq!(parse(&f), NuphyMsg::Invalid, "{f:02x?}");
        }
    }
}

#[test]
fn a_short_frame_is_a_keepalive_only_with_its_type_marker_and_checksum() {
    let mut rng = Rng(0x5eed_00f1_a2e5_0004);

    for _ in 0..100_000 {
        let mut f: Vec<u8> = (0..FRAME_SHORT).map(|_| rng.byte()).collect();
        if rng.next().is_multiple_of(2) {
            f[1] = TYPE_KEEPALIVE;
            f[2] = MARKER;
            f[3] = sum8(&f[..3]);
        }
        let keepalive = f[1] == TYPE_KEEPALIVE && f[2] == MARKER && f[3] == sum8(&f[..3]);
        let want = if keepalive {
            NuphyMsg::Keepalive
        } else {
            NuphyMsg::Invalid
        };
        assert_eq!(parse(&f), want, "{f:02x?}");
    }
}

fn built(out: &[u8; NUPHY_FRAME_MAX], len: usize, kind: u8, seq: u8) -> &[u8] {
    let f = &out[..len];
    assert_eq!(&f[..2], &[seq, kind]);
    assert_eq!(f[len - 2], MARKER);
    assert_eq!(f[len - 1], sum8(&f[..len - 1]));
    &f[2..len - 2]
}

#[test]
fn each_reply_frame_carries_its_data_whole() {
    let mut rng = Rng(0x5eed_00f1_a2e5_0005);
    let mut out = [0; NUPHY_FRAME_MAX];

    for _ in 0..10_000 {
        let seq = rng.byte();
        let dongle: [u8; 4] = core::array::from_fn(|_| rng.byte());
        let keyboard: [u8; 4] = core::array::from_fn(|_| rng.byte());
        let channels: [u8; 3] = core::array::from_fn(|_| rng.byte());
        let leds = rng.byte();

        let len = pair_reply(&mut out, seq, &dongle, &keyboard, &channels);
        let want: Vec<u8> = [&dongle[..], &keyboard, &channels].concat();
        assert_eq!(built(&out, len, TYPE_PAIR_REPLY, seq), want);

        let len = status(&mut out, seq, &dongle, leds);
        let want: Vec<u8> = [&dongle[..], &[leds & 0x07, 0, 0, 0]].concat();
        assert_eq!(built(&out, len, TYPE_STATUS, seq), want);

        let len = suspend(&mut out, seq);
        assert_eq!(built(&out, len, TYPE_SUSPEND, seq), [0; 4]);
    }
}

#[test]
fn the_sequence_never_lands_on_zero() {
    for seq in 0..=u8::MAX {
        assert_ne!(next_seq(seq), 0);
    }
    assert_eq!(next_seq(0xfe), 0xff);
}
