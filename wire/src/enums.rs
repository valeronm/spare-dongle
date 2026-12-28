use crate::NO_KIND;

// cbindgen reads enum definitions without expanding macros.
macro_rules! codes {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        const _: fn($name) = |v| match v {
            $($name::$variant => {},)+
        };

        impl $name {
            pub const ALL: [Self; [$(stringify!($variant)),+].len()] = [$(Self::$variant),+];

            pub fn from_code(code: u8) -> Option<Self> {
                $(if code == Self::$variant as u8 {
                    return Some(Self::$variant);
                })+
                None
            }
        }

        impl From<$name> for u8 {
            fn from(v: $name) -> u8 {
                v as u8
            }
        }
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    /// This and `History` take the slot asked about as data's first byte.
    Status = 1,
    History,
    Events,
    Noise,
    Reboot,
    /// arg is an `Entry`; firmware of 0.15.0 and earlier takes any as `Drive`.
    Bootloader,
    Clear,
    ForceChannels,
    Pair,
    /// arg 0 reads; a protocol's value sets. The reply is the running protocol, then 1 if the
    /// dongle reboots to apply a changed protocol.
    Protocol,
    /// arg is the channel; the reply is the channel the link was on.
    Move,
    Watch,
    /// arg is the protocol whose stored devices are asked for, whichever one runs; under Bluetooth
    /// the most recently connected come first.
    Devices,
    /// data is the device's address as `Devices` gives it.
    Forget,
    /// The new devices heard while pairing is open, in the order the dongle first heard them.
    Heard,
    /// data is the device's address as `Heard` gives it; pairs that device only.
    PairWith,
    /// Erases every stored record once the reply is sent, then reboots.
    Reset,
    /// The board the firmware was built for, in the reply `encode_board` writes.
    Board,
}

codes!(Command {
    Status,
    History,
    Events,
    Noise,
    Reboot,
    Bootloader,
    Clear,
    ForceChannels,
    Pair,
    Protocol,
    Move,
    Watch,
    Devices,
    Forget,
    Heard,
    PairWith,
    Reset,
    Board,
});

/// What the bootloader shows the computer when the firmware restarts into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Entry {
    /// Its UF2 drive and its serial port.
    Drive = 0,
    /// Its serial port alone.
    Serial,
}

codes!(Entry { Drive, Serial });

impl Command {
    pub fn answered(self, protocol: Protocol) -> bool {
        match self {
            Self::ForceChannels => protocol == Protocol::Nuphy,
            Self::Noise | Self::Move | Self::Watch => protocol.has_esb(),
            Self::Heard | Self::PairWith => protocol == Protocol::Bluetooth,
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ErrorCode {
    UnknownCommand = 1,
    Radio,
    BadChannels,
    Store,
    WrongProtocol,
    NotMovable,
    KeyHeld,
    ListFull,
    NoSuchDevice,
}

codes!(ErrorCode {
    UnknownCommand,
    Radio,
    BadChannels,
    Store,
    WrongProtocol,
    NotMovable,
    KeyHeld,
    ListFull,
    NoSuchDevice,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Protocol {
    Nuphy = 1,
    Unifying = 2,
    Bluetooth = 3,
}

codes!(Protocol {
    Nuphy,
    Unifying,
    Bluetooth
});

impl Protocol {
    pub fn has_esb(self) -> bool {
        self != Self::Bluetooth
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DeviceKind {
    Keyboard,
    Mouse,
}

codes!(DeviceKind { Keyboard, Mouse });

const _: () = assert!(NO_KIND == (DeviceKind::Mouse as u8).saturating_add(1));

impl DeviceKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Keyboard => "keyboard",
            Self::Mouse => "mouse",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Window {
    Closed,
    Open,
    PasskeyAwaited,
    /// The passkey is entered by clicks.
    PasskeyClicked,
    /// Waiting for the user to pick a device from `Heard`.
    Picking,
    /// A device was picked, and the window waits for it to pair or ask for a passkey.
    Picked,
    /// A keyboard is pairing, which may go on after the window's time has run out.
    Pairing,
}

codes!(Window {
    Closed,
    Open,
    PasskeyAwaited,
    PasskeyClicked,
    Picking,
    Picked,
    Pairing
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Charging {
    Discharging,
    Charging,
    /// On power with the battery full.
    Charged,
    BatteryFault,
    Unknown = u8::MAX,
}

codes!(Charging {
    Discharging,
    Charging,
    Charged,
    BatteryFault,
    Unknown
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EventType {
    Boot = 1,
    Paired,
    LinkLost,
    Survey,
    Noise,
    UsbSuspend,
    UsbResume,
    Clear,
    LinkUp,
    LinkMoved,
    LinkGap,
    UnifyingPaired,
    PairingOpened,
    PairingClosed,
    PairingTimeout,
    Reconnect,
    Attack,
    BtConnected,
    BtDisconnected,
    BtPaired,
    BtRefused,
    BtBondLost,
    BtForgotten,
    KeysDiverted,
    WheelSet,
    BtPasskeyAwaited,
    KeyboardForgotten,
    /// 0x1c is unassigned.
    BtNotForgotten = 0x1d,
    Crash,
    UnifyingRefused,
}

codes!(EventType {
    Boot,
    Paired,
    LinkLost,
    Survey,
    Noise,
    UsbSuspend,
    UsbResume,
    Clear,
    LinkUp,
    LinkMoved,
    LinkGap,
    UnifyingPaired,
    PairingOpened,
    PairingClosed,
    PairingTimeout,
    Reconnect,
    Attack,
    BtConnected,
    BtDisconnected,
    BtPaired,
    BtRefused,
    BtBondLost,
    BtForgotten,
    KeysDiverted,
    WheelSet,
    BtPasskeyAwaited,
    KeyboardForgotten,
    BtNotForgotten,
    Crash,
    UnifyingRefused,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Divert {
    Finished,
    NoFeature,
    Unanswered,
}

codes!(Divert {
    Finished,
    NoFeature,
    Unanswered
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Wheel {
    Hires,
    Notches,
    NoFeature,
    Unanswered,
    Refused,
    /// Another program changed the resolution; the steps tell high resolution from notches.
    ByOther,
}

codes!(Wheel {
    Hires,
    Notches,
    NoFeature,
    Unanswered,
    Refused,
    ByOther
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Refused {
    ByKeyboard,
}

codes!(Refused { ByKeyboard });

/// Why the dongle refused a device's Unifying pairing request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UnifyingRefused {
    /// Its capabilities lack the Unifying bit.
    NotUnifying,
    DeviceType,
}

codes!(UnifyingRefused {
    NotUnifying,
    DeviceType
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CrashReason {
    Other,
    MemoryFault,
    BusFault,
    UsageFault,
    StackOverflow,
    UnhandledInterrupt,
    Oops,
    Panic,
}

codes!(CrashReason {
    Other,
    MemoryFault,
    BusFault,
    UsageFault,
    StackOverflow,
    UnhandledInterrupt,
    Oops,
    Panic,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Forgotten {
    OnRequest,
    /// Its report map declares no keyboard, or no pointer for a mouse.
    UnusableMap,
    /// The device paired again under another address.
    PairedAgain,
}

codes!(Forgotten {
    OnRequest,
    UnusableMap,
    PairedAgain
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Up {
    First,
    Again,
    Woke,
}

codes!(Up { First, Again, Woke });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Moved {
    ToHome,
    ForNoise,
    OnRequest,
}

codes!(Moved {
    ToHome,
    ForNoise,
    OnRequest
});

/// The bootloader the firmware was built to run under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Loader {
    /// Adafruit's UF2 bootloader, over S140 6.x.
    Adafruit,
    /// The USB DFU bootloader of Nordic's nRF5 SDK, with no SoftDevice.
    Nordic,
}

codes!(Loader { Adafruit, Nordic });

/// A Bluetooth LE PHY, numbered as the Core spec's PHY bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phy {
    Le1M = 1,
    Le2M = 2,
    Coded = 4,
}
codes!(Phy { Le1M, Le2M, Coded });
