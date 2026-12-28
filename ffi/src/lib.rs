//! The C interface to the diagnostic protocol, the Bluetooth report translators and the NuPhy
//! frames: each diagnostic `buf` comes with its `cap`, and a reply that would not fit returns 0
//! rather than writing past it.

#![no_std]

use core::slice;

use hidkeys::{HIDKEYS_REPORTS_MAX, Hidkeys};
use nuphy::{NUPHY_FRAME_MAX, NUPHY_ID_LEN, NUPHY_NAME_CHUNK, NuphyMsg, NuphyName};
use report::Report;

use diagwire::{
    Command, Device, DeviceKind, Event, Heard, Minute, Protocol, Request, Status, WatchChannel,
    WatchHead,
};

/// # Safety
/// `ptr` is valid for `len` items, or `len` is 0.
unsafe fn items<'a, T>(ptr: *const T, len: usize) -> &'a [T] {
    if len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len) }
    }
}

/// # Safety
/// `ptr` is valid for writes of `len` bytes.
unsafe fn out<'a>(ptr: *mut u8, len: usize) -> &'a mut [u8] {
    unsafe { slice::from_raw_parts_mut(ptr, len) }
}

/// Returns false for a report shorter than `DIAG_REQUEST_LEN`.
///
/// # Safety
/// `buf` is valid for `len` bytes and `req` for a write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_parse_request(buf: *const u8, len: usize, req: *mut Request) -> bool {
    match diagwire::parse_request(unsafe { items(buf, len) }) {
        Some(r) => {
            unsafe { req.write(r) };
            true
        }
        None => false,
    }
}

/// Returns false for an arg of zero, which clears the forced channels.
///
/// # Safety
/// `channels` is valid for writes of 3 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_channels_arg(arg: u32, channels: *mut u8) -> bool {
    match diagwire::channels_from_arg(arg) {
        Some(c) => {
            unsafe { out(channels, c.len()).copy_from_slice(&c) };
            true
        }
        None => false,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn diag_part_count(payload_len: usize) -> usize {
    diagwire::part_count(payload_len)
}

/// # Safety
/// `report` is valid for writes of `DIAG_REPORT_LEN` bytes, `req` for a read, and `payload` for
/// `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_part(
    report: *mut u8,
    req: *const Request,
    payload: *const u8,
    len: usize,
    index: usize,
) {
    let report = unsafe { &mut *report.cast::<[u8; diagwire::REPORT_LEN]>() };
    unsafe { diagwire::part(report, &*req, items(payload, len), index) }
}

/// `detail` is the active protocol for `DIAG_ERROR_WRONG_PROTOCOL` and 0 otherwise.
///
/// # Safety
/// `report` is valid for writes of `DIAG_REPORT_LEN` bytes and `req` for a read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_error_report(
    report: *mut u8,
    req: *const Request,
    code: u8,
    detail: u8,
) {
    let report = unsafe { &mut *report.cast::<[u8; diagwire::REPORT_LEN]>() };
    unsafe { diagwire::error_report(report, &*req, code, detail) }
}

/// True for a command this firmware does not know, so the caller answers it as unknown.
#[unsafe(no_mangle)]
pub extern "C" fn diag_command_answered(command: u8, protocol: u8) -> bool {
    match (Command::from_code(command), Protocol::from_code(protocol)) {
        (Some(c), Some(p)) => c.answered(p),
        _ => true,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn diag_protocol_has_esb(protocol: u8) -> bool {
    Protocol::from_code(protocol).is_some_and(Protocol::has_esb)
}

#[unsafe(no_mangle)]
pub extern "C" fn diag_protocol_known(value: u32) -> bool {
    u8::try_from(value).is_ok_and(|v| Protocol::from_code(v).is_some())
}

/// The event `detail` records about `slot` and a device of `kind`, with no time or noise.
///
/// # Safety
/// `detail` is valid for a read and its tag is one of `diag_detail_Tag`'s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_event(
    slot: u8,
    kind: u8,
    detail: *const diagwire::Detail,
) -> diagwire::Event {
    unsafe { (*detail).event(slot, kind) }
}

#[unsafe(no_mangle)]
pub extern "C" fn diag_since_input_s(elapsed_ms: i64) -> u16 {
    diagwire::since_input_s(elapsed_ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn diag_noise_bucket(dbm: i8) -> u8 {
    diagwire::bucket(dbm)
}

#[unsafe(no_mangle)]
pub extern "C" fn diag_pairing(secure_known: bool, secure: bool, passkey: bool, bolt: bool) -> u8 {
    diagwire::pairing_flags(secure_known.then_some(secure), passkey, bolt)
}

/// # Safety
/// `buf` is valid for writes of `cap` bytes and `status` for a read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_status(
    buf: *mut u8,
    cap: usize,
    status: *const Status,
) -> usize {
    unsafe { (*status).encode(out(buf, cap)) }
}

/// Each minute carries the link-wide counters and the slot's own.
///
/// # Safety
/// `buf` is valid for writes of `cap` bytes and `minutes` for `n` reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_minutes(
    buf: *mut u8,
    cap: usize,
    first: u32,
    minutes: *const Minute,
    n: usize,
    slot: u8,
) -> usize {
    unsafe { diagwire::encode_minutes(out(buf, cap), first, items(minutes, n), slot.into()) }
}

/// # Safety
/// `buf` is valid for writes of `cap` bytes and `events` for `n` reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_events(
    buf: *mut u8,
    cap: usize,
    first: u32,
    events: *const Event,
    n: usize,
) -> usize {
    unsafe { diagwire::encode_events(out(buf, cap), first, items(events, n)) }
}

/// `dbm` holds `samples` readings for each channel in turn, from channel `first` up.
///
/// # Safety
/// `buf` is valid for writes of `cap` bytes and `dbm` for `len` reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_noise(
    buf: *mut u8,
    cap: usize,
    first: u8,
    samples: usize,
    dbm: *const i8,
    len: usize,
) -> usize {
    unsafe { diagwire::encode_noise(out(buf, cap), first, samples, items(dbm, len)) }
}

/// # Safety
/// `buf` is valid for writes of `cap` bytes, `head` for a read and `channels` for `n` reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_watch(
    buf: *mut u8,
    cap: usize,
    head: *const WatchHead,
    channels: *const WatchChannel,
    n: usize,
) -> usize {
    unsafe { diagwire::encode_watch(out(buf, cap), &*head, items(channels, n)) }
}

/// # Safety
/// `buf` is valid for writes of `cap` bytes and `devices` for `n` reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_devices(
    buf: *mut u8,
    cap: usize,
    devices: *const Device,
    n: usize,
) -> usize {
    unsafe { diagwire::encode_devices(out(buf, cap), items(devices, n)) }
}

/// # Safety
/// `buf` is valid for writes of `cap` bytes, `name` for `len` reads and `identity` for one read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_board(
    buf: *mut u8,
    cap: usize,
    name: *const u8,
    len: usize,
    identity: *const diagwire::Identity,
) -> usize {
    unsafe { diagwire::encode_board(out(buf, cap), items(name, len), &*identity) }
}

/// # Safety
/// `buf` is valid for writes of `cap` bytes and `heard` for `n` reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn diag_encode_heard(
    buf: *mut u8,
    cap: usize,
    heard: *const Heard,
    n: usize,
) -> usize {
    unsafe { diagwire::encode_heard(out(buf, cap), items(heard, n)) }
}

#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static diag_nuphy_fixed_channels: [u8; diagwire::NUPHY_FIXED_COUNT] =
    diagwire::NUPHY_FIXED_CHANNELS;

#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static diag_unifying_channels: [u8; diagwire::UNIFYING_CHANNEL_COUNT] =
    diagwire::UNIFYING_CHANNELS;

/// What `hidmap_parse` made of a report map.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HidmapResult {
    Ok,
    Malformed,
    TooLarge,
    NoKeyboard,
    NoPointer,
}

/// Reads a report map as `hidmap::parse` does; `kind` is an enum device_kind, and any kind but a
/// mouse is read as a keyboard.
///
/// # Safety
/// `map` is valid for `len` bytes, or `len` is 0, and `out` for a write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hidmap_parse(
    map: *const u8,
    len: usize,
    kind: u8,
    out: *mut hidmap::Hidmap,
) -> HidmapResult {
    let kind = DeviceKind::from_code(kind).unwrap_or(DeviceKind::Keyboard);
    // The C caller's map may not be initialized, and a reference needs a valid one.
    unsafe { out.write(hidmap::Hidmap::default()) };
    match hidmap::parse(unsafe { items(map, len) }, kind, unsafe { &mut *out }) {
        Ok(()) => HidmapResult::Ok,
        Err(hidmap::Error::Malformed) => HidmapResult::Malformed,
        Err(hidmap::Error::TooLarge) => HidmapResult::TooLarge,
        Err(hidmap::Error::NoKeyboard) => HidmapResult::NoKeyboard,
        Err(hidmap::Error::NoPointer) => HidmapResult::NoPointer,
    }
}

/// # Safety
/// `k` is valid for a write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hidkeys_reset(k: *mut Hidkeys) {
    unsafe { k.write(Hidkeys::default()) };
}

/// Writes one report for each kind this input report carries and returns how many, as
/// `Hidkeys::translate` does.
///
/// # Safety
/// `k` and `m` are valid, `data` is valid for `len` bytes, or `len` is 0, and `out` for writes of
/// `HIDKEYS_REPORTS_MAX` reports.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hidkeys_translate(
    k: *mut Hidkeys,
    m: *const hidmap::Hidmap,
    report_id: u8,
    data: *const u8,
    len: usize,
    out: *mut Report,
) -> usize {
    let mut n = 0;
    let data = unsafe { items(data, len) };
    unsafe { &mut *k }.translate(unsafe { &*m }, report_id, data, |r| {
        if n < HIDKEYS_REPORTS_MAX {
            unsafe { out.add(n).write(r) };
            n += 1;
        }
    });
    n
}

/// Writes the mouse report a pointer input report carries, as `hidkeys::pointer` does; false
/// leaves `out` as it was.
///
/// # Safety
/// `p` is valid, `data` is valid for `len` bytes, or `len` is 0, and `out` for a write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hidkeys_pointer(
    p: *const hidmap::HidmapPointer,
    report_id: u8,
    data: *const u8,
    len: usize,
    out: *mut Report,
) -> bool {
    match hidkeys::pointer(unsafe { &*p }, report_id, unsafe { items(data, len) }) {
        Some(r) => {
            unsafe { out.write(r) };
            true
        }
        None => false,
    }
}

/// # Safety
/// `r` is valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn report_usage_declared(r: *const Report) -> bool {
    unsafe { &*r }.usage_declared()
}

/// # Safety
/// `buf` is valid for `len` bytes, or `len` is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nuphy_parse(buf: *const u8, len: usize) -> NuphyMsg {
    nuphy::parse(unsafe { items(buf, len) })
}

#[unsafe(no_mangle)]
pub extern "C" fn nuphy_next_seq(seq: u8) -> u8 {
    nuphy::next_seq(seq)
}

/// # Safety
/// `ptr` is valid for `N` bytes.
unsafe fn array<'a, const N: usize>(ptr: *const u8) -> &'a [u8; N] {
    unsafe { &*ptr.cast() }
}

/// # Safety
/// `out` is valid for writes of `NUPHY_FRAME_MAX` bytes.
unsafe fn frame<'a>(out: *mut u8) -> &'a mut [u8; NUPHY_FRAME_MAX] {
    unsafe { &mut *out.cast() }
}

/// Each builder writes one ACK-payload frame to `out` and returns its length.
///
/// # Safety
/// `out` is valid for writes of `NUPHY_FRAME_MAX` bytes, each ID for `NUPHY_ID_LEN` bytes and
/// `channels` for 3.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nuphy_pair_reply(
    out: *mut u8,
    seq: u8,
    dongle_id: *const u8,
    keyboard_id: *const u8,
    channels: *const u8,
) -> usize {
    unsafe {
        nuphy::pair_reply(
            frame(out),
            seq,
            array::<NUPHY_ID_LEN>(dongle_id),
            array::<NUPHY_ID_LEN>(keyboard_id),
            array::<3>(channels),
        )
    }
}

/// # Safety
/// `out` is valid for writes of `NUPHY_FRAME_MAX` bytes and `dongle_id` for `NUPHY_ID_LEN` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nuphy_status(
    out: *mut u8,
    seq: u8,
    dongle_id: *const u8,
    host_leds: u8,
) -> usize {
    unsafe { nuphy::status(frame(out), seq, array::<NUPHY_ID_LEN>(dongle_id), host_leds) }
}

/// # Safety
/// `out` is valid for writes of `NUPHY_FRAME_MAX` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nuphy_suspend(out: *mut u8, seq: u8) -> usize {
    nuphy::suspend(unsafe { frame(out) }, seq)
}

/// True when a whole name arrived that differs from the one held, as `NuphyName::add` returns.
///
/// # Safety
/// `n` is valid and `chunk` is valid for `NUPHY_NAME_CHUNK` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nuphy_name_add(n: *mut NuphyName, chunk: *const u8) -> bool {
    unsafe { (*n).add(array::<NUPHY_NAME_CHUNK>(chunk)) }
}

unsafe extern "C" {
    fn abort() -> !;
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { abort() }
}
