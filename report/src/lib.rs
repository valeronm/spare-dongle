//! The reports the dongle's translators write for the host, one kind per USB report it sends.

#![no_std]

/// One bit per keyboard-page usage, bit u % 8 of byte u / 8.
pub const REPORT_KEYS_LEN: usize = 32;
/// Keyboard-page usages below this are no key and the error codes.
pub const REPORT_KEY_FIRST: u8 = 0x04;
/// The usages the USB report descriptors declare.
pub const REPORT_CONSUMER_MAX: u16 = 0x2a0;
pub const REPORT_SYSTEM_MIN: u16 = 0x81;
pub const REPORT_SYSTEM_MAX: u16 = 0x83;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReportMouse {
    pub buttons: u16,
    pub x: i16,
    pub y: i16,
    pub wheel: i8,
    pub pan: i8,
}

/// C keeps tables of `REPORT_KINDS` entries indexed by the tag, so the count follows the variants.
///
/// cbindgen:enum-trailing-values=[Kinds]
#[repr(C, u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// The held keys, modifiers included as 0xe0-0xe7.
    Keyboard([u8; REPORT_KEYS_LEN]),
    Consumer(u16),
    System(u16),
    Mouse(ReportMouse),
}

impl Report {
    /// Whether the USB report descriptors declare the usage a consumer or system report holds.
    pub const fn usage_declared(&self) -> bool {
        match *self {
            Report::Consumer(usage) => usage >= 1 && usage <= REPORT_CONSUMER_MAX,
            Report::System(usage) => usage >= REPORT_SYSTEM_MIN && usage <= REPORT_SYSTEM_MAX,
            Report::Keyboard(_) | Report::Mouse(_) => false,
        }
    }
}
