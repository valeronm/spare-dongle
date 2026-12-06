//! The frames a NuPhy keyboard and its dongle exchange over ESB.

#![no_std]

use report::ReportMouse;

pub const NUPHY_ID_LEN: usize = 4;
pub const NUPHY_KEYBOARD_LEN: usize = 8;
pub const NUPHY_NKRO_LEN: usize = 14;
pub const NUPHY_FRAME_MAX: usize = 16;
pub const NUPHY_NAME_CHUNK: usize = 20;

const FRAME_LONG: usize = 24;
const FRAME_SHORT: usize = 8;
const MARKER: u8 = 0x5a;

const TYPE_STATUS: u8 = 0x30;
const TYPE_PAIR_REPLY: u8 = 0x32;
const TYPE_SUSPEND: u8 = 0x34;
const TYPE_HELLO: u8 = 0x35;
const TYPE_NAME: u8 = 0x56;
const TYPE_KEEPALIVE: u8 = 0x57;
const TYPE_MOUSE: u8 = 0x60;
const TYPE_KEYBOARD: u8 = 0x61;
const TYPE_NKRO: u8 = 0x62;
const TYPE_CONSUMER: u8 = 0x63;
const TYPE_SYSTEM: u8 = 0x64;
const TYPE_PAIR_REQUEST: u8 = 0x80;
const TYPE_PAIR_CONFIRM: u8 = 0x81;

/// Keys past the six in the keyboard's 0x61 report, usages 0x00-0x6f.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NuphyNkro {
    pub modifiers: u8,
    pub keys: [u8; NUPHY_NKRO_LEN],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NuphyIds {
    pub keyboard: [u8; NUPHY_ID_LEN],
    pub dongle: [u8; NUPHY_ID_LEN],
}

#[repr(C, u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NuphyMsg {
    /// The length, marker or checksum is wrong.
    Invalid,
    Keepalive,
    Keyboard([u8; NUPHY_KEYBOARD_LEN]),
    Mouse(ReportMouse),
    Nkro(NuphyNkro),
    Consumer(u16),
    System(u16),
    PairRequest(NuphyIds),
    PairConfirm(NuphyIds),
    Hello,
    Name([u8; NUPHY_NAME_CHUNK]),
    /// A valid frame the firmware does not act on.
    Ignored,
}

fn sum8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |s, b| s.wrapping_add(*b))
}

/// Parses one ESB payload from the keyboard.
pub fn parse(buf: &[u8]) -> NuphyMsg {
    frame_message(buf).unwrap_or(NuphyMsg::Invalid)
}

fn frame_message(buf: &[u8]) -> Option<NuphyMsg> {
    match buf.len() {
        FRAME_SHORT => {
            let [seq, kind, marker, sum] = *buf.first_chunk()?;
            (kind == TYPE_KEEPALIVE && marker == MARKER && sum8(&[seq, kind, marker]) == sum)
                .then_some(NuphyMsg::Keepalive)
        }
        FRAME_LONG => {
            let (sum, covered) = buf.split_last()?;
            if covered.last() != Some(&MARKER) || sum8(covered) != *sum {
                return None;
            }
            let [_seq, kind, data @ ..] = covered else {
                return None;
            };
            message(*kind, data)
        }
        _ => None,
    }
}

fn message(kind: u8, data: &[u8]) -> Option<NuphyMsg> {
    Some(match kind {
        TYPE_KEYBOARD => NuphyMsg::Keyboard(*data.first_chunk()?),
        TYPE_NKRO => {
            let (&modifiers, keys) = data.split_first()?;
            NuphyMsg::Nkro(NuphyNkro {
                modifiers,
                keys: *keys.first_chunk()?,
            })
        }
        TYPE_MOUSE => {
            let [buttons, x, y, wheel, pan] = *data.first_chunk()?;
            NuphyMsg::Mouse(ReportMouse {
                buttons: buttons.into(),
                x: i8::from_le_bytes([x]).into(),
                y: i8::from_le_bytes([y]).into(),
                wheel: i8::from_le_bytes([wheel]),
                pan: i8::from_le_bytes([pan]),
            })
        }
        TYPE_CONSUMER => NuphyMsg::Consumer(u16::from_le_bytes(*data.first_chunk()?)),
        TYPE_SYSTEM => NuphyMsg::System(u16::from_le_bytes(*data.first_chunk()?)),
        TYPE_PAIR_REQUEST => NuphyMsg::PairRequest(ids(data)?),
        TYPE_PAIR_CONFIRM => NuphyMsg::PairConfirm(ids(data)?),
        TYPE_HELLO => NuphyMsg::Hello,
        TYPE_NAME => NuphyMsg::Name(*data.first_chunk()?),
        _ => NuphyMsg::Ignored,
    })
}

fn ids(data: &[u8]) -> Option<NuphyIds> {
    let (keyboard, rest) = data.split_first_chunk()?;
    Some(NuphyIds {
        keyboard: *keyboard,
        dongle: *rest.first_chunk()?,
    })
}

/// The keyboard drops an ACK payload whose sequence byte is 0.
pub const fn next_seq(seq: u8) -> u8 {
    match seq.wrapping_add(1) {
        0 => 1,
        next => next,
    }
}

fn frame<const N: usize>(
    out: &mut [u8; NUPHY_FRAME_MAX],
    seq: u8,
    kind: u8,
    data: [u8; N],
) -> usize {
    const { assert!(N + 4 <= NUPHY_FRAME_MAX) };
    let sum = sum8(&data).wrapping_add(sum8(&[seq, kind, MARKER]));
    let Some((head, rest)) = out.split_first_chunk_mut() else {
        return 0;
    };
    let Some((body, rest)) = rest.split_first_chunk_mut() else {
        return 0;
    };
    let Some((tail, rest)) = rest.split_first_chunk_mut() else {
        return 0;
    };
    *head = [seq, kind];
    *body = data;
    *tail = [MARKER, sum];
    NUPHY_FRAME_MAX.saturating_sub(rest.len())
}

pub fn pair_reply(
    out: &mut [u8; NUPHY_FRAME_MAX],
    seq: u8,
    dongle_id: &[u8; NUPHY_ID_LEN],
    keyboard_id: &[u8; NUPHY_ID_LEN],
    channels: &[u8; 3],
) -> usize {
    let [d0, d1, d2, d3] = *dongle_id;
    let [k0, k1, k2, k3] = *keyboard_id;
    let [c0, c1, c2] = *channels;
    let data = [d0, d1, d2, d3, k0, k1, k2, k3, c0, c1, c2];
    frame(out, seq, TYPE_PAIR_REPLY, data)
}

pub fn status(
    out: &mut [u8; NUPHY_FRAME_MAX],
    seq: u8,
    dongle_id: &[u8; NUPHY_ID_LEN],
    host_leds: u8,
) -> usize {
    let [d0, d1, d2, d3] = *dongle_id;
    // The keyboard ignores the LED byte when any bit above Scroll Lock is set.
    let data = [d0, d1, d2, d3, host_leds & 0x07, 0, 0, 0];
    frame(out, seq, TYPE_STATUS, data)
}

pub fn suspend(out: &mut [u8; NUPHY_FRAME_MAX], seq: u8) -> usize {
    frame(out, seq, TYPE_SUSPEND, [0; 4])
}

#[cfg(test)]
mod tests;
