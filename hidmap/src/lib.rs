//! Reads a Bluetooth device's HID report map into the fields the dongle translates its reports by.

#![no_std]

use diagwire::DeviceKind;

pub const HIDMAP_FIELDS_MAX: usize = 16;
pub const HIDPP_PARAMS_MAX: u32 = 16;
/// The bytes after the report ID: device, feature and function, then the parameters.
pub const HIDPP_HEADER_LEN: u32 = 3;
/// Logitech's long HID++ report, which a device that speaks HID++ declares as an output.
pub const HIDPP_LONG_REPORT_ID: u8 = 0x11;
pub const HIDPP_LONG_LEN: u32 = HIDPP_HEADER_LEN + HIDPP_PARAMS_MAX;
const HIDPP_LONG_BITS: u32 = HIDPP_LONG_LEN * 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HidmapTarget {
    #[default]
    Keyboard,
    Consumer,
    System,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HidmapShape {
    /// count one-bit flags; flag i is usage usage_min + i.
    #[default]
    Bits,
    /// count values of size bits; a value v is usage usage_min + v - logical_min.
    Array,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HidmapField {
    pub report_id: u8,
    pub target: HidmapTarget,
    pub shape: HidmapShape,
    /// Counted from the first byte after the report ID.
    pub bit_offset: u16,
    pub size: u8,
    pub count: u8,
    pub usage_min: u16,
    pub logical_min: u16,
    pub logical_max: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HidmapValue {
    /// Counted from the first byte after the report ID.
    pub bit_offset: u16,
    /// 0 when the map has no such value.
    pub size: u8,
    pub is_signed: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HidmapPointer {
    pub report_id: u8,
    /// One bit per button, button 1 first.
    pub buttons: HidmapValue,
    pub x: HidmapValue,
    pub y: HidmapValue,
    pub wheel: HidmapValue,
    pub pan: HidmapValue,
}

impl HidmapPointer {
    fn is_found(&self) -> bool {
        self.x.size != 0 && self.y.size != 0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hidmap {
    pub fields: [HidmapField; HIDMAP_FIELDS_MAX],
    pub count: u8,
    pub has_leds: bool,
    pub led_report_id: u8,
    pub pointer: HidmapPointer,
    pub has_hidpp: bool,
}

const NO_VALUE: HidmapValue = HidmapValue {
    bit_offset: 0,
    size: 0,
    is_signed: false,
};

const NO_POINTER: HidmapPointer = HidmapPointer {
    report_id: 0,
    buttons: NO_VALUE,
    x: NO_VALUE,
    y: NO_VALUE,
    wheel: NO_VALUE,
    pan: NO_VALUE,
};

const NO_FIELD: HidmapField = HidmapField {
    report_id: 0,
    target: HidmapTarget::Keyboard,
    shape: HidmapShape::Bits,
    bit_offset: 0,
    size: 0,
    count: 0,
    usage_min: 0,
    logical_min: 0,
    logical_max: 0,
};

const NO_MAP: Hidmap = Hidmap {
    fields: [NO_FIELD; HIDMAP_FIELDS_MAX],
    count: 0,
    has_leds: false,
    led_report_id: 0,
    pointer: NO_POINTER,
    has_hidpp: false,
};

/// A derived `Default` compiles to a store per field, where a constant clears the map at once.
impl Default for Hidmap {
    fn default() -> Self {
        NO_MAP
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    TooLarge,
    NoKeyboard,
    NoPointer,
}

const STACK_DEPTH: usize = 4;
const REPORT_IDS_MAX: usize = 16;
const USAGES_MAX: usize = 8;
const POINTER_BUTTONS_MAX: u32 = 16;
const POINTER_VALUE_BITS_MAX: u32 = 16;

const TYPE_MAIN: u8 = 0;
const TYPE_GLOBAL: u8 = 1;
const TYPE_LOCAL: u8 = 2;

const MAIN_INPUT: u8 = 0x8;
const MAIN_OUTPUT: u8 = 0x9;
const MAIN_COLLECTION: u8 = 0xa;
const MAIN_END_COLLECTION: u8 = 0xc;

const GLOBAL_USAGE_PAGE: u8 = 0x0;
const GLOBAL_LOGICAL_MIN: u8 = 0x1;
const GLOBAL_LOGICAL_MAX: u8 = 0x2;
const GLOBAL_REPORT_SIZE: u8 = 0x7;
const GLOBAL_REPORT_ID: u8 = 0x8;
const GLOBAL_REPORT_COUNT: u8 = 0x9;
const GLOBAL_PUSH: u8 = 0xa;
const GLOBAL_POP: u8 = 0xb;

const LOCAL_USAGE: u8 = 0x0;
const LOCAL_USAGE_MIN: u8 = 0x1;
const LOCAL_USAGE_MAX: u8 = 0x2;

const LONG_ITEM: u8 = 0xfe;
const COLLECTION_APPLICATION: u32 = 0x01;
const FLAG_CONSTANT: u32 = 0x01;
const FLAG_VARIABLE: u32 = 0x02;
const FLAG_RELATIVE: u32 = 0x04;

const PAGE_GENERIC_DESKTOP: u16 = 0x01;
const PAGE_KEYBOARD: u16 = 0x07;
const PAGE_LED: u16 = 0x08;
/// Logitech's long HID++ report sits on this vendor page.
const PAGE_HIDPP: u16 = 0xff43;
const PAGE_BUTTON: u16 = 0x09;
const PAGE_CONSUMER: u16 = 0x0c;
const USAGE_KEYBOARD: u32 = 0x06;
const USAGE_SYSTEM_CONTROL: u32 = 0x80;
const USAGE_CONSUMER_CONTROL: u32 = 0x01;
const USAGE_MOUSE: u32 = 0x02;

const fn paged(page: u16, id: u32) -> u32 {
    (page as u32) << 16 | id
}

const USAGE_X: u32 = paged(PAGE_GENERIC_DESKTOP, 0x30);
const USAGE_Y: u32 = paged(PAGE_GENERIC_DESKTOP, 0x31);
const USAGE_WHEEL: u32 = paged(PAGE_GENERIC_DESKTOP, 0x38);
const USAGE_AC_PAN: u32 = paged(PAGE_CONSUMER, 0x238);

/// The application collection that holds a target's fields, and the usage page of those fields.
struct Collection {
    page: u16,
    usage: u32,
    field_page: u16,
}

const TARGETS: [HidmapTarget; 3] = [
    HidmapTarget::Keyboard,
    HidmapTarget::Consumer,
    HidmapTarget::System,
];

const fn collection(target: HidmapTarget) -> Collection {
    match target {
        HidmapTarget::Keyboard => Collection {
            page: PAGE_GENERIC_DESKTOP,
            usage: USAGE_KEYBOARD,
            field_page: PAGE_KEYBOARD,
        },
        HidmapTarget::Consumer => Collection {
            page: PAGE_CONSUMER,
            usage: USAGE_CONSUMER_CONTROL,
            field_page: PAGE_CONSUMER,
        },
        HidmapTarget::System => Collection {
            page: PAGE_GENERIC_DESKTOP,
            usage: USAGE_SYSTEM_CONTROL,
            field_page: PAGE_GENERIC_DESKTOP,
        },
    }
}

fn unsigned_value(data: &[u8]) -> u32 {
    let mut bytes = [0; 4];
    for (to, from) in bytes.iter_mut().zip(data) {
        *to = *from;
    }
    u32::from_le_bytes(bytes)
}

fn signed_value(data: &[u8]) -> i32 {
    let v = unsigned_value(data);
    match data.len() {
        1 => i32::from(v as u8 as i8),
        2 => i32::from(v as u16 as i16),
        _ => v as i32,
    }
}

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u16,
    logical_min: i32,
    logical_max: i32,
    size: u32,
    count: u32,
    report_id: u8,
}

#[derive(Default)]
struct Locals {
    usage: u32,
    usage_min: u32,
    has_usage: bool,
    has_min: bool,
    has_max: bool,
    /// A usage below 0x10000 takes the usage page in force at the main item.
    usages: [u32; USAGES_MAX],
    usage_count: usize,
}

#[derive(Default)]
struct Parser {
    g: Globals,
    stack: [Globals; STACK_DEPTH],
    stacked: usize,
    l: Locals,
    depth: u8,
    target: Option<HidmapTarget>,
    in_mouse: bool,
    pointer_id: Option<u8>,
    pointer: HidmapPointer,
    inputs: [(u8, u32); REPORT_IDS_MAX],
    input_ids: usize,
}

impl Parser {
    fn enter_application(&mut self) {
        self.in_mouse = self.g.page == PAGE_GENERIC_DESKTOP && self.l.usage == USAGE_MOUSE;
        self.pointer = NO_POINTER;
        self.pointer_id = None;
        if let Some(&t) = TARGETS.iter().find(|&&t| {
            let c = collection(t);
            c.page == self.g.page && c.usage == self.l.usage
        }) {
            self.target = Some(t);
        }
    }

    /// The bits the report with the current ID has so far, or None when too many IDs are in use.
    fn input_bits(&mut self) -> Option<&mut u32> {
        let id = self.g.report_id;
        let known = self
            .inputs
            .iter()
            .take(self.input_ids)
            .position(|e| e.0 == id);
        let at = match known {
            Some(at) => at,
            None => {
                let at = self.input_ids;
                *self.inputs.get_mut(at)? = (id, 0);
                self.input_ids = at.checked_add(1)?;
                at
            }
        };
        self.inputs.get_mut(at).map(|e| &mut e.1)
    }

    fn is_field(&self, flags: u32) -> Option<HidmapTarget> {
        let g = &self.g;
        let l = &self.l;
        let target = self.target?;

        if flags & FLAG_CONSTANT != 0 || g.count == 0 || g.count > u32::from(u8::MAX) {
            return None;
        }
        if !l.has_min || !l.has_max || l.has_usage {
            return None;
        }
        if g.page != collection(target).field_page {
            return None;
        }
        if g.logical_min < 0 || g.logical_max > i32::from(u16::MAX) || g.logical_max < g.logical_min
        {
            return None;
        }
        let fits = if flags & FLAG_VARIABLE != 0 {
            g.size == 1
        } else {
            g.size == 8 || g.size == 16
        };
        fits.then_some(target)
    }

    fn usage_of(&self, i: u32) -> u32 {
        let last = self.l.usage_count.saturating_sub(1);
        let at = usize::try_from(i).map_or(last, |i| i.min(last));
        let usage = self.l.usages.get(at).copied().unwrap_or(0);

        if usage > u32::from(u16::MAX) {
            usage
        } else {
            paged(self.g.page, usage)
        }
    }

    fn pointer_input(&mut self, flags: u32, offset: u32) {
        let g = self.g;
        let id = g.report_id;

        if flags & FLAG_CONSTANT != 0 || flags & FLAG_VARIABLE == 0 || g.count == 0 {
            return;
        }
        if g.page == PAGE_BUTTON && self.l.has_min && self.l.usage_min == 1 && g.size == 1 {
            if in_pointer_report(&mut self.pointer_id, id) && self.pointer.buttons.size == 0 {
                self.pointer.buttons = HidmapValue {
                    bit_offset: offset as u16,
                    size: g.count.min(POINTER_BUTTONS_MAX) as u8,
                    is_signed: false,
                };
            }
            return;
        }
        if flags & FLAG_RELATIVE == 0
            || self.l.usage_count == 0
            || g.size == 0
            || g.size > POINTER_VALUE_BITS_MAX
        {
            return;
        }
        for i in 0..g.count {
            let usage = self.usage_of(i);

            if let Some(v) = pointer_value(&mut self.pointer, usage)
                && v.size == 0
                && in_pointer_report(&mut self.pointer_id, id)
            {
                *v = HidmapValue {
                    bit_offset: offset.wrapping_add(i.wrapping_mul(g.size)) as u16,
                    size: g.size as u8,
                    is_signed: g.logical_min < 0,
                };
            }
        }
    }

    fn on_input(&mut self, flags: u32, out: &mut Hidmap) -> Result<(), Error> {
        let width = u64::from(self.g.size).saturating_mul(u64::from(self.g.count));
        let slot = self.input_bits().ok_or(Error::TooLarge)?;
        let bits = *slot;
        let end = u64::from(bits).saturating_add(width);

        if end > u64::from(u16::MAX) {
            return Err(Error::Malformed);
        }
        *slot = end as u32;
        if self.in_mouse {
            self.pointer_input(flags, bits);
        }
        if let Some(target) = self.is_field(flags) {
            let slot = out
                .fields
                .get_mut(usize::from(out.count))
                .ok_or(Error::TooLarge)?;
            *slot = HidmapField {
                report_id: self.g.report_id,
                target,
                shape: if flags & FLAG_VARIABLE != 0 {
                    HidmapShape::Bits
                } else {
                    HidmapShape::Array
                },
                bit_offset: bits as u16,
                size: self.g.size as u8,
                count: self.g.count as u8,
                usage_min: self.l.usage_min as u16,
                logical_min: self.g.logical_min as u16,
                logical_max: self.g.logical_max as u16,
            };
            out.count = out.count.checked_add(1).ok_or(Error::TooLarge)?;
        }
        Ok(())
    }

    fn on_main(&mut self, tag: u8, value: u32, out: &mut Hidmap) -> Result<(), Error> {
        let result = match tag {
            MAIN_INPUT => self.on_input(value, out),
            MAIN_OUTPUT => {
                if self.target == Some(HidmapTarget::Keyboard)
                    && self.g.page == PAGE_LED
                    && !out.has_leds
                {
                    out.has_leds = true;
                    out.led_report_id = self.g.report_id;
                }
                if self.g.page == PAGE_HIDPP
                    && self.g.report_id == HIDPP_LONG_REPORT_ID
                    && self.g.size.wrapping_mul(self.g.count) == HIDPP_LONG_BITS
                {
                    out.has_hidpp = true;
                }
                Ok(())
            }
            MAIN_COLLECTION => {
                if self.depth == 0 && value == COLLECTION_APPLICATION {
                    self.enter_application();
                }
                self.depth = self.depth.checked_add(1).ok_or(Error::Malformed)?;
                Ok(())
            }
            MAIN_END_COLLECTION => {
                self.depth = self.depth.checked_sub(1).ok_or(Error::Malformed)?;
                if self.depth == 0 {
                    self.target = None;
                    if self.in_mouse && !out.pointer.is_found() && self.pointer.is_found() {
                        out.pointer = HidmapPointer {
                            report_id: self.pointer_id.unwrap_or(0),
                            ..self.pointer
                        };
                    }
                    self.in_mouse = false;
                }
                Ok(())
            }
            _ => Ok(()),
        };
        self.l = Locals::default();
        result
    }

    fn on_global(&mut self, tag: u8, data: &[u8]) -> Result<(), Error> {
        match tag {
            GLOBAL_USAGE_PAGE => self.g.page = unsigned_value(data) as u16,
            GLOBAL_LOGICAL_MIN => self.g.logical_min = signed_value(data),
            GLOBAL_LOGICAL_MAX => self.g.logical_max = signed_value(data),
            GLOBAL_REPORT_SIZE => self.g.size = unsigned_value(data),
            GLOBAL_REPORT_ID => self.g.report_id = unsigned_value(data) as u8,
            GLOBAL_REPORT_COUNT => self.g.count = unsigned_value(data),
            GLOBAL_PUSH => {
                *self.stack.get_mut(self.stacked).ok_or(Error::Malformed)? = self.g;
                self.stacked = self.stacked.checked_add(1).ok_or(Error::Malformed)?;
            }
            GLOBAL_POP => {
                self.stacked = self.stacked.checked_sub(1).ok_or(Error::Malformed)?;
                self.g = *self.stack.get(self.stacked).ok_or(Error::Malformed)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn on_local(&mut self, tag: u8, data: &[u8]) {
        let value = unsigned_value(data);

        match tag {
            LOCAL_USAGE => {
                self.l.usage = value & u32::from(u16::MAX);
                self.l.has_usage = true;
                if let Some(slot) = self.l.usages.get_mut(self.l.usage_count) {
                    *slot = value;
                    self.l.usage_count = self.l.usage_count.saturating_add(1);
                }
            }
            LOCAL_USAGE_MIN => {
                self.l.usage_min = value & u32::from(u16::MAX);
                self.l.has_min = true;
            }
            LOCAL_USAGE_MAX => self.l.has_max = true,
            _ => {}
        }
    }
}

/// Only the report that carries the collection's first pointer input counts.
fn in_pointer_report(pointer_id: &mut Option<u8>, id: u8) -> bool {
    *pointer_id.get_or_insert(id) == id
}

fn pointer_value(pointer: &mut HidmapPointer, usage: u32) -> Option<&mut HidmapValue> {
    match usage {
        USAGE_X => Some(&mut pointer.x),
        USAGE_Y => Some(&mut pointer.y),
        USAGE_WHEEL => Some(&mut pointer.wheel),
        USAGE_AC_PAN => Some(&mut pointer.pan),
        _ => None,
    }
}

/// Keeps the keyboard, consumer and system input fields that give their usages as a range; a
/// field that lists its usages one by one is skipped. Also keeps the pointer of the first mouse
/// collection with a relative X and Y. A keyboard needs a keyboard field and a mouse needs that
/// pointer. `out` is written in place, since the dongle's stack has no room for a second map; it
/// holds what was read before an error.
pub fn parse(map: &[u8], kind: DeviceKind, out: &mut Hidmap) -> Result<(), Error> {
    let mut p = Parser::default();
    let mut rest = map;

    *out = Hidmap::default();
    while let Some((&prefix, after)) = rest.split_first() {
        if prefix == LONG_ITEM {
            return Err(Error::Malformed);
        }
        let size = match prefix & 3 {
            3 => 4,
            s => usize::from(s),
        };
        let (data, after) = after.split_at_checked(size).ok_or(Error::Malformed)?;
        let tag = prefix >> 4;

        rest = after;
        match (prefix >> 2) & 3 {
            TYPE_MAIN => p.on_main(tag, unsigned_value(data), out)?,
            TYPE_GLOBAL => p.on_global(tag, data)?,
            TYPE_LOCAL => p.on_local(tag, data),
            _ => {}
        }
    }
    if p.depth != 0 {
        return Err(Error::Malformed);
    }
    match kind {
        DeviceKind::Mouse if out.pointer.is_found() => Ok(()),
        DeviceKind::Mouse => Err(Error::NoPointer),
        DeviceKind::Keyboard => {
            let mut fields = out.fields.iter().take(usize::from(out.count));
            if fields.any(|f| f.target == HidmapTarget::Keyboard) {
                Ok(())
            } else {
                Err(Error::NoKeyboard)
            }
        }
    }
}

#[cfg(test)]
mod tests;
