//! The diagnostic protocol between the dongle and the tool: its numbers, the records the firmware
//! fills, and the byte layout of each reply, encoded by the firmware and decoded by the tool.
//!
//! Records filled by C hold their enumerated fields as raw bytes, since C can store any value in
//! them.

#![no_std]

mod codec;
mod enums;
mod event;
mod frame;
mod image;

pub use codec::{
    AskedParams, BOARD_NAME_MAX, Battery, Board, Bootinfo, Device, Heard, Identity, LinkParams,
    Minute, NoiseChannel, NoiseRecord, ReplyMinute, Rssi, Slot, Status, WatchChannel, WatchHead,
    decode_board, decode_devices, decode_events, decode_heard, decode_minutes, decode_noise,
    decode_watch, encode_board, encode_devices, encode_events, encode_heard, encode_minutes,
    encode_noise, encode_watch,
};
pub use enums::{
    Charging, Command, CrashReason, DeviceKind, Divert, Entry, ErrorCode, EventType, Forgotten,
    Loader, Moved, Phy, Protocol, Refused, UnifyingRefused, Up, Wheel, Window,
};
pub use event::{Detail, EVENT_ADDR_LEN, Event, since_input_s};
pub use frame::{
    Items, Part, Reader, Request, Short, error_report, parse_part, parse_request, part, part_count,
    request,
};
pub use image::{
    BUILD_ID_LEN, BUILD_ID_NOTE_HEADER_LEN, COMMIT_LEN, IMAGE_BOARD_MAX, IMAGE_IDENT_FORMAT,
    IMAGE_IDENT_MAGIC, ImageIdent, find_build_id, find_image_ident,
};

/// Bumped only when a layout that a release has shipped, or what a value in it means, changes.
///
/// What a tool needs to reach a board of any release never changes, and the fixtures in
/// `tool/fixtures/frozen` hold it: the request, data part and error part headers, the numbers of
/// `Status`, `Bootloader` and `Board`, the code of `UnknownCommand`, this version as a status's
/// first byte, `Board`'s format 1, 2 and 3 replies, and the first format of an image's
/// `ImageIdent`.
pub const VERSION: u8 = 12;
pub const REPORT_LEN: usize = 64;
pub const HEADER_LEN: usize = 4;
pub const CHUNK: usize = REPORT_LEN - HEADER_LEN;
pub const REQUEST_LEN: usize = 6;
pub const REQUEST_DATA_LEN: usize = 7;
pub const ERROR_FLAG: u8 = 0x80;
pub const PAYLOAD_MAX: usize = 720;
pub const MINUTES_PER_PAGE: usize = 40;
pub const EVENTS_PER_PAGE: usize = 31;
pub const NAME_MAX: usize = 24;
/// The most slots any protocol has; a slot is a numbered place for one device.
pub const SLOTS: usize = 6;
pub const NO_SLOT: u8 = u8::MAX;
/// The kind of an event about no device, or a device of neither kind.
pub const NO_KIND: u8 = 2;
/// Marks a signal as absent: no receiver reports a signal this low.
pub const NO_RSSI: i8 = i8::MIN;
pub const NO_BATTERY: u8 = u8::MAX;
pub const SLOT_STORED: u8 = 0x01;
pub const SLOT_READY: u8 = 0x02;
pub const SLOT_USED_LAST: u8 = 0x04;
/// The other pairing bits are unset without it.
pub const PAIRING_KNOWN: u8 = 0x01;
/// LE Secure Connections, not legacy pairing.
pub const PAIRING_SECURE: u8 = 0x02;
pub const PAIRING_PASSKEY: u8 = 0x04;
/// The device paired after the dongle put it in Logi Bolt mode.
pub const PAIRING_BOLT: u8 = 0x08;
/// The dongle has not stored whether the device paired with LE Secure Connections.
pub const PAIRING_SECURITY_UNKNOWN: u8 = 0x10;
/// A NuPhy or Unifying pairing window stays open this long.
pub const PAIR_WINDOW_MS: u32 = 30_000;
/// A Bluetooth pairing window stays open this long, to read the devices heard and pick one, unless a
/// device holds it for its passkey.
pub const PICK_WINDOW_MS: u32 = 60_000;
/// A device that stays the only one heard this long while picking is picked without being asked.
pub const SOLE_PICK_MS: u16 = 5_000;
/// A passkey under `Window::PasskeyClicked` has this many bits, one click each.
pub const CLICK_PASSKEY_BITS: u32 = 10;
pub const ADDR_LEN: usize = 7;
/// The most devices a device list carries.
pub const STORED_MAX: usize = 8;
pub const DEVICE_LEN: usize = ADDR_LEN + 3 + NAME_MAX;
pub const DEVICES_MAX: usize = 1 + STORED_MAX * DEVICE_LEN;
/// The most devices a heard list carries.
pub const HEARD_MAX: usize = 8;
pub const HEARD_LEN: usize = ADDR_LEN + 3 + NAME_MAX;
pub const HEARDS_MAX: usize = 1 + HEARD_MAX * HEARD_LEN;
/// A heard device lists Logitech's service, which a Logi Bolt device advertises.
pub const HEARD_BOLT: u8 = 0x01;
/// Readings below it count as quiet.
pub const BUSY_DBM: i8 = -85;
pub const STRONG_DBM: i8 = -60;
/// Bucket 0 holds readings below `BUSY_DBM`; each later bucket starts `BUCKET_DB` above the one
/// before, and the last has no upper edge.
pub const BUCKETS: usize = 6;
pub const BUCKET_DB: i8 = 10;
/// The radio channels the dongle tunes; channel n is 2400 + n MHz.
pub const CHANNEL_FIRST: u8 = 2;
pub const CHANNEL_LAST: u8 = 80;
/// The NuPhy keyboard pairs on it, and only rarely visits its other pairing channels, 50 and 80.
pub const NUPHY_PAIRING_CHANNEL: u8 = 2;
pub const NUPHY_FIXED_COUNT: usize = 7;
/// The keyboard firmware fixes these channels besides the three it gets at pairing.
pub const NUPHY_FIXED_CHANNELS: [u8; NUPHY_FIXED_COUNT] = [16, 22, 44, 48, 58, 72, 78];
pub const UNIFYING_CHANNEL_COUNT: usize = 10;
/// A paired MX Keys searches only these and channel 32 after an unacknowledged packet; they are its
/// pairing channels too. Channel 32 is left out because an M720 sends each frame three to six times
/// there, though the dongle measures the channel as quiet.
pub const UNIFYING_CHANNELS: [u8; UNIFYING_CHANNEL_COUNT] = [5, 8, 17, 35, 41, 44, 62, 65, 71, 74];

pub fn bucket(dbm: i8) -> u8 {
    if dbm < BUSY_DBM {
        return 0;
    }
    let above = i16::from(dbm)
        .saturating_sub(i16::from(BUSY_DBM))
        .checked_div(i16::from(BUCKET_DB))
        .unwrap_or(0);
    above
        .saturating_add(1)
        .min((BUCKETS as i16).saturating_sub(1)) as u8
}

/// The quietest reading `bucket` holds, or `None` for the bucket below `BUSY_DBM`.
pub fn bucket_floor(bucket: u8) -> Option<i8> {
    let above = i8::try_from(bucket.checked_sub(1)?).ok()?;
    BUSY_DBM.checked_add(above.checked_mul(BUCKET_DB)?)
}

pub fn pairing_flags(secure: Option<bool>, passkey: bool, bolt: bool) -> u8 {
    PAIRING_KNOWN
        | match secure {
            Some(true) => PAIRING_SECURE,
            Some(false) => 0,
            None => PAIRING_SECURITY_UNKNOWN,
        }
        | if passkey { PAIRING_PASSKEY } else { 0 }
        | if bolt { PAIRING_BOLT } else { 0 }
}

/// Zero clears the forced channels.
pub fn channels_arg(channels: Option<[u8; 3]>) -> u32 {
    channels.map_or(0, |[a, b, c]| u32::from_le_bytes([a, b, c, 0]))
}

pub fn channels_from_arg(arg: u32) -> Option<[u8; 3]> {
    let [a, b, c, _] = arg.to_le_bytes();
    (arg != 0).then_some([a, b, c])
}
