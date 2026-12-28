use crate::frame::Writer;
use crate::{
    ADDR_LEN, BUCKETS, BUILD_ID_LEN, COMMIT_LEN, Charging, Event, Items, NAME_MAX, Reader,
    SLOT_READY, SLOT_STORED, SLOT_USED_LAST, SLOTS, Short, VERSION,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Bootinfo {
    /// All zero when no bootloader left its version.
    pub bootloader: [u8; 3],
    /// A `Loader`.
    pub loader: u8,
    /// SpareDongle's revision of the Adafruit bootloader, 0 for Adafruit's own build or a board
    /// reply in format 2.
    pub bootloader_revision: u8,
    /// 0 when no SoftDevice is in flash.
    pub softdevice_fwid: u16,
    /// 0 when the SoftDevice's information structure is too short to hold it.
    pub softdevice_id: u32,
    /// major * 1000000 + minor * 1000 + bugfix, or 0 like softdevice_id.
    pub softdevice_version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Battery {
    /// Percent, or `NO_BATTERY` while unknown.
    pub level: u8,
    /// A `Charging`.
    pub charging: u8,
}

/// The parameters a link runs with; all zero for a slot without a link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct LinkParams {
    /// In units of 1.25 ms.
    pub interval: u16,
    pub latency: u16,
    /// In units of 10 ms.
    pub timeout: u16,
    /// A `Phy`.
    pub tx_phy: u8,
    /// A `Phy`.
    pub rx_phy: u8,
}

/// The device's last connection parameter request on this connection; all zero for none, since a
/// request's minimum interval is at least 6.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct AskedParams {
    /// In units of 1.25 ms.
    pub interval_min: u16,
    pub interval_max: u16,
    pub latency: u16,
    /// In units of 10 ms.
    pub timeout: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Slot {
    /// A `DeviceKind`.
    pub kind: u8,
    pub stored: bool,
    /// The device's link is up now.
    pub ready: bool,
    /// Its device is the connected one of its kind pressed last, or with none pressed the one
    /// connected last.
    pub used_last: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Status {
    /// The RESET_* bits of Zephyr's hwinfo.
    pub reset_cause: u32,
    pub uptime_ms: u64,
    pub radio_failed: bool,
    pub channel: u8,
    pub own: [u8; 3],
    /// All zero while pairing surveys.
    pub forced: [u8; 3],
    pub keyboard_id: [u8; 4],
    pub usb_live: bool,
    pub usb_suspended: bool,
    pub invalid: u32,
    pub dropped: u32,
    pub usb_retries: u32,
    pub merges: u32,
    pub surveys: u32,
    pub minute_next: u32,
    pub minute_oldest: u32,
    pub events_total: u32,
    pub events_oldest: u32,
    /// A `Protocol`.
    pub protocol: u8,
    /// A `Window`.
    pub pairing_window: u8,
    /// The passkey a device waits for; zero outside `Window::PasskeyAwaited` and
    /// `Window::PasskeyClicked`.
    pub passkey: u32,
    /// The name of the device that waits for the passkey, was picked, or is counted down to under
    /// `Window::Picking`, padded with zeros.
    pub pairing_name: [u8; NAME_MAX],
    /// The clicks the device reports made of a passkey under `Window::PasskeyClicked`; zero
    /// otherwise.
    pub passkey_entered: u8,
    /// Under `Window::Picking`, the whole seconds before the only device heard is picked,
    /// rounded up and at least 1 while there is one, and zero while none or several are heard.
    pub sole_left_s: u16,
    /// The whole seconds before the pairing window closes, rounded up, and zero while it is
    /// closed or held open by a device pairing.
    pub pairing_left_s: u16,
    pub keyboard_serial: [u8; 4],
    pub keyboard_type: u8,
    pub slot_count: u8,
    pub slots: [Slot; SLOTS],
    /// The rest is the asked slot's.
    pub slot: u8,
    pub last_rssi: i8,
    pub last_rx_age_ms: u32,
    pub packets: u32,
    pub gaps: u32,
    pub link_losses: u32,
    /// `u32::MAX` before a report from the slot reached the host since the last clear; the
    /// maximum is 0 then.
    pub latency_average_us: u32,
    pub latency_max_us: u32,
    pub pairing: u8,
    /// Padded with zeros.
    pub name: [u8; NAME_MAX],
    pub battery: Battery,
    pub params: LinkParams,
    pub asked: AskedParams,
}

/// `busy` and `strong` are shares of the readings in hundredths of a percent; all 0 without
/// readings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NoiseRecord {
    /// Meaningful only with readings.
    pub peak: i8,
    pub busy: u16,
    pub strong: u16,
}

/// All 0 for a minute without a reading from the slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Rssi {
    pub min: i8,
    pub avg: i8,
    pub max: i8,
}

/// Counts saturate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Minute {
    pub invalid: u8,
    pub dropped: u8,
    pub usb_retries: u8,
    pub noise: NoiseRecord,
    pub packets: [u16; SLOTS],
    pub gaps: [u8; SLOTS],
    pub link_losses: [u8; SLOTS],
    pub rssi: [Rssi; SLOTS],
    /// The longest a report waited in the dongle, in 0.1 ms, saturating; 0 when none was delivered.
    /// Rounded up, where the status's latency rounds to the nearest, so that no delivered report
    /// reads as 0.
    pub latency_max: [u16; SLOTS],
}

/// A minute as one slot's reply carries it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplyMinute {
    pub invalid: u8,
    pub dropped: u8,
    pub usb_retries: u8,
    pub noise: NoiseRecord,
    pub packets: u16,
    pub gaps: u8,
    pub link_losses: u8,
    pub rssi: Rssi,
    pub latency_max: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct WatchChannel {
    pub channel: u8,
    /// Whether the channel has heard enough to be moved to.
    pub enough: bool,
    /// The share of readings in the threshold bucket and louder, in hundredths of a percent.
    pub counted: u16,
    pub buckets: [u32; BUCKETS],
}

impl WatchChannel {
    pub fn readings(&self) -> u64 {
        self.buckets
            .iter()
            .fold(0u64, |acc, &b| acc.saturating_add(u64::from(b)))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Device {
    pub addr: [u8; ADDR_LEN],
    /// A `DeviceKind`.
    pub kind: u8,
    /// `PAIRING_*` bits.
    pub pairing: u8,
    /// The slot it holds, or `NO_SLOT`: a device of a protocol not running holds none, a Bluetooth
    /// device or NuPhy keyboard holds one only while connected, and a Unifying keyboard of the
    /// running protocol always holds its place's. Whether it is connected is in the slot table.
    pub slot: u8,
    /// Padded with zeros.
    pub name: [u8; NAME_MAX],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Heard {
    pub addr: [u8; ADDR_LEN],
    /// A `DeviceKind`.
    pub kind: u8,
    /// `HEARD_*` bits.
    pub flags: u8,
    pub rssi: i8,
    /// Padded with zeros.
    pub name: [u8; NAME_MAX],
}

impl Status {
    pub fn encode(&self, out: &mut [u8]) -> usize {
        let mut w = Writer::new(out);
        w.u8(VERSION);
        w.u64(self.uptime_ms);
        w.u32(self.reset_cause);
        w.u8(self.radio_failed.into());
        w.u8(self.channel);
        w.bytes(&self.own);
        w.bytes(&self.forced);
        w.bytes(&self.keyboard_id);
        w.u8(u8::from(self.usb_live) | u8::from(self.usb_suspended) << 1);
        w.u32(self.invalid);
        w.u32(self.dropped);
        w.u32(self.usb_retries);
        w.u32(self.merges);
        w.u32(self.surveys);
        w.u32(self.minute_next);
        w.u32(self.minute_oldest);
        w.u32(self.events_total);
        w.u32(self.events_oldest);
        w.u8(self.protocol);
        w.u8(self.pairing_window);
        w.u32(self.passkey);
        w.bytes(&self.pairing_name);
        w.u8(self.passkey_entered);
        w.u16(self.sole_left_s);
        w.u16(self.pairing_left_s);
        w.bytes(&self.keyboard_serial);
        w.u8(self.keyboard_type);
        w.u8(self.slot_count);
        for s in self.slots.iter().take(self.slot_count.into()) {
            w.u8(s.kind);
            w.u8(if s.stored { SLOT_STORED } else { 0 }
                | if s.ready { SLOT_READY } else { 0 }
                | if s.used_last { SLOT_USED_LAST } else { 0 });
        }
        w.u8(self.slot);
        w.u8(self.last_rssi as u8);
        w.u32(self.last_rx_age_ms);
        w.u32(self.packets);
        w.u32(self.gaps);
        w.u32(self.link_losses);
        w.u32(self.latency_average_us);
        w.u32(self.latency_max_us);
        w.u8(self.pairing);
        w.bytes(&self.name);
        w.u8(self.battery.level);
        let charging = Charging::from_code(self.battery.charging).unwrap_or(Charging::Unknown);
        w.u8(charging as u8);
        w.u16(self.params.interval);
        w.u16(self.params.latency);
        w.u16(self.params.timeout);
        w.u8(self.params.tx_phy);
        w.u8(self.params.rx_phy);
        w.u16(self.asked.interval_min);
        w.u16(self.asked.interval_max);
        w.u16(self.asked.latency);
        w.u16(self.asked.timeout);
        w.finish()
    }

    /// Reads past the version byte, which the caller checks; the slot table keeps at most
    /// `SLOTS` entries.
    pub fn decode(payload: &[u8]) -> Result<Self, Short> {
        let mut r = Reader::new(payload);
        r.u8()?;
        let uptime_ms = r.u64()?;
        let reset_cause = r.u32()?;
        let (radio_failed, channel) = (r.u8()? != 0, r.u8()?);
        let (own, forced, keyboard_id) = (r.bytes()?, r.bytes()?, r.bytes()?);
        let usb = r.u8()?;
        let [invalid, dropped, usb_retries, merges, surveys] =
            [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let [minute_next, minute_oldest, events_total, events_oldest] =
            [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let (protocol, pairing_window, passkey) = (r.u8()?, r.u8()?, r.u32()?);
        let pairing_name = r.bytes()?;
        let passkey_entered = r.u8()?;
        let sole_left_s = r.u16()?;
        let pairing_left_s = r.u16()?;
        let keyboard_serial = r.bytes()?;
        let (keyboard_type, slot_count) = (r.u8()?, r.u8()?);
        let mut slots = [Slot::default(); SLOTS];
        for i in 0..usize::from(slot_count) {
            let (kind, flags) = (r.u8()?, r.u8()?);
            if let Some(s) = slots.get_mut(i) {
                *s = Slot {
                    kind,
                    stored: flags & SLOT_STORED != 0,
                    ready: flags & SLOT_READY != 0,
                    used_last: flags & SLOT_USED_LAST != 0,
                };
            }
        }
        let (slot, last_rssi, last_rx_age_ms) = (r.u8()?, r.i8()?, r.u32()?);
        let [packets, gaps, link_losses] = [r.u32()?, r.u32()?, r.u32()?];
        let [latency_average_us, latency_max_us] = [r.u32()?, r.u32()?];
        let (pairing, name) = (r.u8()?, r.bytes()?);
        let battery = Battery {
            level: r.u8()?,
            charging: r.u8()?,
        };
        let params = LinkParams {
            interval: r.u16()?,
            latency: r.u16()?,
            timeout: r.u16()?,
            tx_phy: r.u8()?,
            rx_phy: r.u8()?,
        };
        let asked = AskedParams {
            interval_min: r.u16()?,
            interval_max: r.u16()?,
            latency: r.u16()?,
            timeout: r.u16()?,
        };
        Ok(Self {
            reset_cause,
            uptime_ms,
            radio_failed,
            channel,
            own,
            forced,
            keyboard_id,
            usb_live: usb & 1 != 0,
            usb_suspended: usb & 2 != 0,
            invalid,
            dropped,
            usb_retries,
            merges,
            surveys,
            minute_next,
            minute_oldest,
            events_total,
            events_oldest,
            protocol,
            pairing_window,
            passkey,
            pairing_name,
            passkey_entered,
            sole_left_s,
            pairing_left_s,
            keyboard_serial,
            keyboard_type,
            slot_count,
            slots,
            slot,
            last_rssi,
            last_rx_age_ms,
            packets,
            gaps,
            link_losses,
            latency_average_us,
            latency_max_us,
            pairing,
            name,
            battery,
            params,
            asked,
        })
    }
}

pub fn encode_minutes(out: &mut [u8], first: u32, minutes: &[Minute], slot: usize) -> usize {
    if slot >= SLOTS {
        return 0;
    }
    let mut w = Writer::new(out);
    w.u32(first);
    w.u8(minutes.len() as u8);
    for m in minutes {
        let (Some(&packets), Some(&gaps), Some(&link_losses), Some(rssi), Some(&latency_max)) = (
            m.packets.get(slot),
            m.gaps.get(slot),
            m.link_losses.get(slot),
            m.rssi.get(slot),
            m.latency_max.get(slot),
        ) else {
            return 0;
        };
        w.u8(m.invalid);
        w.u8(m.dropped);
        w.u8(m.usb_retries);
        w.noise(&m.noise);
        w.u16(packets);
        w.u8(gaps);
        w.u8(link_losses);
        w.rssi(rssi);
        w.u16(latency_max);
    }
    w.finish()
}

pub fn decode_minutes(payload: &[u8]) -> Result<(u32, Items<'_, ReplyMinute>), Short> {
    let mut r = Reader::new(payload);
    let first = r.u32()?;
    let items = Items::new(r, |r| {
        Ok(ReplyMinute {
            invalid: r.u8()?,
            dropped: r.u8()?,
            usb_retries: r.u8()?,
            noise: r.noise()?,
            packets: r.u16()?,
            gaps: r.u8()?,
            link_losses: r.u8()?,
            rssi: r.rssi()?,
            latency_max: r.u16()?,
        })
    })?;
    Ok((first, items))
}

pub fn encode_events(out: &mut [u8], first: u32, events: &[Event]) -> usize {
    let mut w = Writer::new(out);
    w.u32(first);
    w.u8(events.len() as u8);
    for e in events {
        w.u64(e.time_ms);
        w.bytes(&[e.r#type, e.slot, e.kind, e.a, e.b, e.c]);
        w.u32(e.value);
        w.noise(&e.noise);
    }
    w.finish()
}

pub fn decode_events(payload: &[u8]) -> Result<(u32, Items<'_, Event>), Short> {
    let mut r = Reader::new(payload);
    let first = r.u32()?;
    let items = Items::new(r, |r| {
        Ok(Event {
            time_ms: r.u64()?,
            r#type: r.u8()?,
            slot: r.u8()?,
            kind: r.u8()?,
            a: r.u8()?,
            b: r.u8()?,
            c: r.u8()?,
            value: r.u32()?,
            noise: r.noise()?,
        })
    })?;
    Ok((first, items))
}

/// `dbm` holds each channel's samples in turn, from channel `first` up.
pub fn encode_noise(out: &mut [u8], first: u8, samples: usize, dbm: &[i8]) -> usize {
    let mut w = Writer::new(out);
    let Ok(divisor) = i32::try_from(samples) else {
        return 0;
    };
    if divisor == 0 {
        w.u8(first);
        w.u8(0);
        return w.finish();
    }
    let channels = dbm.chunks_exact(samples);
    w.u8(first);
    w.u8(channels.len() as u8);
    for c in channels {
        let loudest = c.iter().copied().max().unwrap_or(0);
        let sum: i32 = c
            .iter()
            .fold(0i32, |acc, &d| acc.saturating_add(i32::from(d)));
        let avg = sum.checked_div(divisor).unwrap_or(0);
        w.u8(loudest as u8);
        w.u8(avg as u8);
    }
    w.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoiseChannel {
    pub channel: u8,
    pub loudest: i8,
    pub average: i8,
}

pub fn decode_noise(
    payload: &[u8],
) -> Result<impl Iterator<Item = Result<NoiseChannel, Short>>, Short> {
    let mut r = Reader::new(payload);
    let first = r.u8()?;
    let mut channel = first;
    Ok(Items::new(r, |r| Ok((r.i8()?, r.i8()?)))?.map(move |n| {
        let (loudest, average) = n?;
        let c = NoiseChannel {
            channel,
            loudest,
            average,
        };
        channel = channel.wrapping_add(1);
        Ok(c)
    }))
}

/// The watch reply's fields before its channels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct WatchHead {
    /// 0 without a home channel.
    pub home: u8,
    /// 0 without a threshold.
    pub threshold: u8,
    pub paused: bool,
    pub hold_left_ms: u32,
}

pub fn encode_watch(out: &mut [u8], head: &WatchHead, channels: &[WatchChannel]) -> usize {
    let mut w = Writer::new(out);
    w.u8(head.home);
    w.u8(head.threshold);
    w.u8(head.paused.into());
    w.u32(head.hold_left_ms);
    w.u8(channels.len() as u8);
    for c in channels {
        w.u8(c.channel);
        w.u8(c.enough.into());
        w.u16(c.counted);
        for &b in &c.buckets {
            w.u32(b);
        }
    }
    w.finish()
}

pub fn decode_watch(payload: &[u8]) -> Result<(WatchHead, Items<'_, WatchChannel>), Short> {
    let mut r = Reader::new(payload);
    let head = WatchHead {
        home: r.u8()?,
        threshold: r.u8()?,
        paused: r.u8()? != 0,
        hold_left_ms: r.u32()?,
    };
    let items = Items::new(r, |r| {
        let (channel, enough, counted) = (r.u8()?, r.u8()? != 0, r.u16()?);
        let mut buckets = [0; BUCKETS];
        for b in &mut buckets {
            *b = r.u32()?;
        }
        Ok(WatchChannel {
            channel,
            enough,
            counted,
            buckets,
        })
    })?;
    Ok((head, items))
}

pub fn encode_devices(out: &mut [u8], devices: &[Device]) -> usize {
    let mut w = Writer::new(out);
    w.u8(devices.len() as u8);
    for d in devices {
        w.bytes(&d.addr);
        w.bytes(&[d.kind, d.pairing, d.slot]);
        w.bytes(&d.name);
    }
    w.finish()
}

pub fn decode_devices(payload: &[u8]) -> Result<Items<'_, Device>, Short> {
    Items::new(Reader::new(payload), |r| {
        Ok(Device {
            addr: r.bytes()?,
            kind: r.u8()?,
            pairing: r.u8()?,
            slot: r.u8()?,
            name: r.bytes()?,
        })
    })
}

const BOARD_FORMAT: u8 = 3;
const COMMIT_KNOWN: u8 = 1;
const COMMIT_DIRTY: u8 = 2;
/// The longest name the length byte holds.
pub const BOARD_NAME_MAX: usize = u8::MAX as usize;

/// What the board runs, as the firmware was built and as it found the board at boot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Identity {
    pub firmware_version: [u8; 3],
    /// False for a build made outside a git checkout, whose commit is all zero.
    pub commit_known: bool,
    pub dirty: bool,
    /// The first bytes of the commit's hash.
    pub commit: [u8; COMMIT_LEN],
    /// The first bytes of the linker's build ID, a hash of the whole ELF.
    pub build_id: [u8; BUILD_ID_LEN],
    /// The address the firmware is linked at.
    pub image_start: u32,
    pub boot: Bootinfo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Board<'a> {
    pub name: &'a [u8],
    /// None from firmware that replies in format 1.
    pub identity: Option<Identity>,
}

/// A later format only appends fields, so any tool reads the name from any firmware.
pub fn encode_board(out: &mut [u8], name: &[u8], identity: &Identity) -> usize {
    let mut w = Writer::new(out);
    w.u8(BOARD_FORMAT);
    w.u8(name.len() as u8);
    w.bytes(name);
    w.bytes(&identity.firmware_version);
    w.u8(if identity.commit_known {
        COMMIT_KNOWN
    } else {
        0
    } | if identity.dirty { COMMIT_DIRTY } else { 0 });
    w.bytes(&identity.commit);
    w.bytes(&identity.build_id);
    w.u32(identity.image_start);
    w.u8(identity.boot.loader);
    w.bytes(&identity.boot.bootloader);
    w.u16(identity.boot.softdevice_fwid);
    w.u32(identity.boot.softdevice_id);
    w.u32(identity.boot.softdevice_version);
    w.u8(identity.boot.bootloader_revision);
    w.finish()
}

pub fn decode_board(payload: &[u8]) -> Result<Board<'_>, Short> {
    let mut r = Reader::new(payload);
    let format = r.u8()?;
    let len = r.u8()?;
    let name = r.take(len.into())?;
    let identity = if format >= 2 {
        let firmware_version = r.bytes()?;
        let flags = r.u8()?;
        let (commit, build_id, image_start) = (r.bytes()?, r.bytes()?, r.u32()?);
        let (loader, bootloader) = (r.u8()?, r.bytes()?);
        let (softdevice_fwid, softdevice_id, softdevice_version) = (r.u16()?, r.u32()?, r.u32()?);
        Some(Identity {
            firmware_version,
            commit_known: flags & COMMIT_KNOWN != 0,
            dirty: flags & COMMIT_DIRTY != 0,
            commit,
            build_id,
            image_start,
            boot: Bootinfo {
                bootloader,
                loader,
                bootloader_revision: if format >= 3 { r.u8()? } else { 0 },
                softdevice_fwid,
                softdevice_id,
                softdevice_version,
            },
        })
    } else {
        None
    };
    Ok(Board { name, identity })
}

pub fn encode_heard(out: &mut [u8], heard: &[Heard]) -> usize {
    let mut w = Writer::new(out);
    w.u8(heard.len() as u8);
    for h in heard {
        w.bytes(&h.addr);
        w.bytes(&[h.kind, h.flags, h.rssi as u8]);
        w.bytes(&h.name);
    }
    w.finish()
}

pub fn decode_heard(payload: &[u8]) -> Result<Items<'_, Heard>, Short> {
    Items::new(Reader::new(payload), |r| {
        Ok(Heard {
            addr: r.bytes()?,
            kind: r.u8()?,
            flags: r.u8()?,
            rssi: r.i8()?,
            name: r.bytes()?,
        })
    })
}
