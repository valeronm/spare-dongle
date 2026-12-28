use crate::{ADDR_LEN, EventType, NoiseRecord};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Event {
    pub time_ms: u64,
    pub value: u32,
    /// An `EventType`.
    pub r#type: u8,
    /// `NO_SLOT` for an event about no slot.
    pub slot: u8,
    /// A `DeviceKind`, or `NO_KIND`.
    pub kind: u8,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub noise: NoiseRecord,
}

/// A device's address as `Devices` gives it, without its first byte: under Bluetooth the address
/// without its type, least significant byte first.
pub const EVENT_ADDR_LEN: usize = ADDR_LEN - 1;

/// What an event records, laid out in an `Event`'s `a`, `b`, `c` and `value` by
/// [`Detail::event`]. Fields C fills with enumerated values hold them as raw bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, u8)]
pub enum Detail {
    Boot {
        /// The RESET_* bits of Zephyr's hwinfo.
        reset_cause: u32,
    },
    Paired {
        own: [u8; 3],
        store_err: i32,
    },
    LinkLost {
        rssi: i8,
        /// `u16::MAX` for no input since boot or one that long ago or longer.
        since_input_s: u16,
        gap_ms: u32,
    },
    Survey {
        picked: [u8; 3],
    },
    Noise,
    UsbSuspend,
    UsbResume,
    Clear,
    LinkUp {
        channel: u8,
        rssi: i8,
        /// An `Up`.
        up: u8,
        down_ms: u32,
    },
    LinkMoved {
        from: u8,
        to: u8,
        /// A `Moved`.
        reason: u8,
        /// In hundredths of a percent, for a move for less noise.
        home_share: u16,
        to_share: u16,
    },
    LinkGap {
        channel: u8,
        rssi_before: i8,
        rssi_after: i8,
        gap_ms: u32,
    },
    UnifyingPaired {
        wpid: [u8; 2],
        kind: u8,
        store_err: i32,
    },
    PairingOpened,
    PairingClosed,
    PairingTimeout {
        /// The Unifying pairing request that went unanswered, from 0.
        step: u8,
    },
    Reconnect {
        release_all: bool,
    },
    Attack,
    BtConnected {
        addr: [u8; EVENT_ADDR_LEN],
    },
    BtDisconnected {
        reason: u8,
        since_input_s: u16,
    },
    BtPaired {
        addr: [u8; EVENT_ADDR_LEN],
        passkey: bool,
    },
    BtRefused {
        /// A `Refused`.
        refused: u8,
    },
    BtBondLost {
        addr: [u8; EVENT_ADDR_LEN],
    },
    BtForgotten {
        addr: [u8; EVENT_ADDR_LEN],
        /// A `Forgotten`.
        cause: u8,
    },
    KeysDiverted {
        /// A `Divert`.
        outcome: u8,
        diverted: u8,
        refused: u8,
        /// An unanswered control, or 0 for an unanswered feature lookup.
        control: u16,
    },
    WheelSet {
        /// A `Wheel`.
        outcome: u8,
        /// The steps per notch in high resolution; 0 for notches after `ByOther`.
        steps: u8,
    },
    BtPasskeyAwaited {
        addr: [u8; EVENT_ADDR_LEN],
    },
    /// A NuPhy or Unifying device was forgotten.
    KeyboardForgotten {
        addr: [u8; EVENT_ADDR_LEN],
        /// A `Forgotten`.
        cause: u8,
    },
    /// Deleting a Bluetooth device's pairing failed.
    BtNotForgotten {
        addr: [u8; EVENT_ADDR_LEN],
    },
    /// The crash that led to the restart before this boot.
    Crash {
        /// A `CrashReason`.
        reason: u8,
        /// 0 when the crash left no exception frame.
        pc: u32,
    },
    UnifyingRefused {
        wpid: [u8; 2],
        kind: u8,
        /// A `UnifyingRefused`.
        why: u8,
    },
}

/// A negative `elapsed_ms` means no input since boot; it and values past `u16::MAX` seconds return
/// `u16::MAX`.
pub fn since_input_s(elapsed_ms: i64) -> u16 {
    if elapsed_ms < 0 {
        return u16::MAX;
    }
    elapsed_ms
        .checked_div(1000)
        .and_then(|s| u16::try_from(s).ok())
        .unwrap_or(u16::MAX)
}

fn pack_addr(&[a0, a1, a2, a3, a4, a5]: &[u8; EVENT_ADDR_LEN]) -> (u8, u8, u32) {
    (a5, a4, u32::from_le_bytes([a0, a1, a2, a3]))
}

fn unpack_addr(e: &Event) -> [u8; EVENT_ADDR_LEN] {
    let [v0, v1, v2, v3] = e.value.to_le_bytes();
    [v0, v1, v2, v3, e.b, e.a]
}

impl Detail {
    pub fn event_type(&self) -> EventType {
        use Detail as D;
        use EventType as T;
        match self {
            D::Boot { .. } => T::Boot,
            D::Paired { .. } => T::Paired,
            D::LinkLost { .. } => T::LinkLost,
            D::Survey { .. } => T::Survey,
            D::Noise => T::Noise,
            D::UsbSuspend => T::UsbSuspend,
            D::UsbResume => T::UsbResume,
            D::Clear => T::Clear,
            D::LinkUp { .. } => T::LinkUp,
            D::LinkMoved { .. } => T::LinkMoved,
            D::LinkGap { .. } => T::LinkGap,
            D::UnifyingPaired { .. } => T::UnifyingPaired,
            D::PairingOpened => T::PairingOpened,
            D::PairingClosed => T::PairingClosed,
            D::PairingTimeout { .. } => T::PairingTimeout,
            D::Reconnect { .. } => T::Reconnect,
            D::Attack => T::Attack,
            D::BtConnected { .. } => T::BtConnected,
            D::BtDisconnected { .. } => T::BtDisconnected,
            D::BtPaired { .. } => T::BtPaired,
            D::BtRefused { .. } => T::BtRefused,
            D::BtBondLost { .. } => T::BtBondLost,
            D::BtForgotten { .. } => T::BtForgotten,
            D::KeysDiverted { .. } => T::KeysDiverted,
            D::WheelSet { .. } => T::WheelSet,
            D::BtPasskeyAwaited { .. } => T::BtPasskeyAwaited,
            D::KeyboardForgotten { .. } => T::KeyboardForgotten,
            D::BtNotForgotten { .. } => T::BtNotForgotten,
            D::Crash { .. } => T::Crash,
            D::UnifyingRefused { .. } => T::UnifyingRefused,
        }
    }

    /// The event about `slot` and a device of `kind`, with no time or noise.
    pub fn event(&self, slot: u8, kind: u8) -> Event {
        use Detail as D;
        let (a, b, c, value) = match *self {
            D::Boot { reset_cause } => (0, 0, 0, reset_cause),
            D::Paired {
                own: [o0, o1, o2],
                store_err,
            } => (o0, o1, o2, store_err as u32),
            D::LinkLost {
                rssi,
                since_input_s,
                gap_ms,
            } => {
                let [low, high] = since_input_s.to_le_bytes();
                (rssi as u8, low, high, gap_ms)
            }
            D::Survey {
                picked: [p0, p1, p2],
            } => (p0, p1, p2, 0),
            D::Noise
            | D::UsbSuspend
            | D::UsbResume
            | D::Clear
            | D::PairingOpened
            | D::PairingClosed
            | D::Attack => (0, 0, 0, 0),
            D::LinkUp {
                channel,
                rssi,
                up,
                down_ms,
            } => (channel, rssi as u8, up, down_ms),
            D::LinkMoved {
                from,
                to,
                reason,
                home_share,
                to_share,
            } => (
                from,
                to,
                reason,
                u32::from(home_share) << 16 | u32::from(to_share),
            ),
            D::LinkGap {
                channel,
                rssi_before,
                rssi_after,
                gap_ms,
            } => (channel, rssi_before as u8, rssi_after as u8, gap_ms),
            D::UnifyingPaired {
                wpid: [w0, w1],
                kind,
                store_err,
            } => (w0, w1, kind, store_err as u32),
            D::PairingTimeout { step } => (step, 0, 0, 0),
            D::Reconnect { release_all } => (release_all.into(), 0, 0, 0),
            D::BtConnected { addr }
            | D::BtBondLost { addr }
            | D::BtPasskeyAwaited { addr }
            | D::BtNotForgotten { addr } => {
                let (a, b, value) = pack_addr(&addr);
                (a, b, 0, value)
            }
            D::BtPaired { addr, passkey } => {
                let (a, b, value) = pack_addr(&addr);
                (a, b, passkey.into(), value)
            }
            D::BtForgotten { addr, cause } | D::KeyboardForgotten { addr, cause } => {
                let (a, b, value) = pack_addr(&addr);
                (a, b, cause, value)
            }
            D::BtDisconnected {
                reason,
                since_input_s,
            } => {
                let [low, high] = since_input_s.to_le_bytes();
                (reason, low, high, 0)
            }
            D::BtRefused { refused } => (refused, 0, 0, 0),
            D::KeysDiverted {
                outcome,
                diverted,
                refused,
                control,
            } => (outcome, diverted, refused, control.into()),
            D::WheelSet { outcome, steps } => (outcome, steps, 0, 0),
            D::Crash { reason, pc } => (reason, 0, 0, pc),
            D::UnifyingRefused {
                wpid: [w0, w1],
                kind,
                why,
            } => (w0, w1, kind, why.into()),
        };
        Event {
            r#type: self.event_type() as u8,
            slot,
            kind,
            a,
            b,
            c,
            value,
            ..Event::default()
        }
    }

    /// `Err` with the type byte of an event this crate does not know.
    pub fn of(e: &Event) -> Result<Self, u8> {
        use Detail as D;
        use EventType as T;
        let since_input_s = u16::from_le_bytes([e.b, e.c]);
        Ok(match EventType::from_code(e.r#type).ok_or(e.r#type)? {
            T::Boot => D::Boot {
                reset_cause: e.value,
            },
            T::Paired => D::Paired {
                own: [e.a, e.b, e.c],
                store_err: e.value as i32,
            },
            T::LinkLost => D::LinkLost {
                rssi: e.a as i8,
                since_input_s,
                gap_ms: e.value,
            },
            T::Survey => D::Survey {
                picked: [e.a, e.b, e.c],
            },
            T::Noise => D::Noise,
            T::UsbSuspend => D::UsbSuspend,
            T::UsbResume => D::UsbResume,
            T::Clear => D::Clear,
            T::LinkUp => D::LinkUp {
                channel: e.a,
                rssi: e.b as i8,
                up: e.c,
                down_ms: e.value,
            },
            T::LinkMoved => D::LinkMoved {
                from: e.a,
                to: e.b,
                reason: e.c,
                home_share: (e.value >> 16) as u16,
                to_share: e.value as u16,
            },
            T::LinkGap => D::LinkGap {
                channel: e.a,
                rssi_before: e.b as i8,
                rssi_after: e.c as i8,
                gap_ms: e.value,
            },
            T::UnifyingPaired => D::UnifyingPaired {
                wpid: [e.a, e.b],
                kind: e.c,
                store_err: e.value as i32,
            },
            T::PairingOpened => D::PairingOpened,
            T::PairingClosed => D::PairingClosed,
            T::PairingTimeout => D::PairingTimeout { step: e.a },
            T::Reconnect => D::Reconnect {
                release_all: e.a != 0,
            },
            T::Attack => D::Attack,
            T::BtConnected => D::BtConnected {
                addr: unpack_addr(e),
            },
            T::BtDisconnected => D::BtDisconnected {
                reason: e.a,
                since_input_s,
            },
            T::BtPaired => D::BtPaired {
                addr: unpack_addr(e),
                passkey: e.c != 0,
            },
            T::BtRefused => D::BtRefused { refused: e.a },
            T::BtBondLost => D::BtBondLost {
                addr: unpack_addr(e),
            },
            T::BtForgotten => D::BtForgotten {
                addr: unpack_addr(e),
                cause: e.c,
            },
            T::KeysDiverted => D::KeysDiverted {
                outcome: e.a,
                diverted: e.b,
                refused: e.c,
                control: e.value as u16,
            },
            T::WheelSet => D::WheelSet {
                outcome: e.a,
                steps: e.b,
            },
            T::BtPasskeyAwaited => D::BtPasskeyAwaited {
                addr: unpack_addr(e),
            },
            T::KeyboardForgotten => D::KeyboardForgotten {
                addr: unpack_addr(e),
                cause: e.c,
            },
            T::BtNotForgotten => D::BtNotForgotten {
                addr: unpack_addr(e),
            },
            T::Crash => D::Crash {
                reason: e.a,
                pc: e.value,
            },
            T::UnifyingRefused => D::UnifyingRefused {
                wpid: [e.a, e.b],
                kind: e.c,
                why: e.value as u8,
            },
        })
    }
}
