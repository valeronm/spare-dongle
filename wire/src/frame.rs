use crate::{
    CHUNK, Command, ERROR_FLAG, HEADER_LEN, NoiseRecord, REPORT_LEN, REQUEST_DATA_LEN, REQUEST_LEN,
    Rssi,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Request {
    pub command: u8,
    pub seq: u8,
    pub arg: u32,
    /// The bytes after arg; zeros where the report ends before them.
    pub data: [u8; REQUEST_DATA_LEN],
}

/// A reply payload ended before its layout did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Short;

impl core::fmt::Display for Short {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str("reply payload is shorter than its layout")
    }
}

impl core::error::Error for Short {}

pub fn request(command: Command, seq: u8, arg: u32, data: &[u8]) -> [u8; REPORT_LEN] {
    let mut r = [0; REPORT_LEN];
    let mut w = Writer::new(&mut r);
    w.u8(command as u8);
    w.u8(seq);
    w.u32(arg);
    w.bytes(data);
    r
}

/// `None` for a report shorter than `REQUEST_LEN`.
pub fn parse_request(buf: &[u8]) -> Option<Request> {
    let (&[command, seq, a0, a1, a2, a3], rest) = buf.split_first_chunk::<REQUEST_LEN>()?;
    let mut data = [0; REQUEST_DATA_LEN];
    let n = rest.len().min(REQUEST_DATA_LEN);
    if let (Some(dst), Some(src)) = (data.get_mut(..n), rest.get(..n)) {
        dst.copy_from_slice(src);
    }
    Some(Request {
        command,
        seq,
        arg: u32::from_le_bytes([a0, a1, a2, a3]),
        data,
    })
}

pub fn part_count(payload_len: usize) -> usize {
    payload_len.div_ceil(CHUNK).max(1)
}

pub fn part(out: &mut [u8; REPORT_LEN], req: &Request, payload: &[u8], index: usize) {
    *out = [0; REPORT_LEN];
    let mut w = Writer::new(out);
    w.bytes(&[
        req.command,
        req.seq,
        index as u8,
        part_count(payload.len()) as u8,
    ]);
    w.bytes(payload.chunks(CHUNK).nth(index).unwrap_or(&[]));
}

/// `detail` is the active protocol for `ErrorCode::WrongProtocol` and 0 otherwise.
pub fn error_report(out: &mut [u8; REPORT_LEN], req: &Request, code: u8, detail: u8) {
    *out = [0; REPORT_LEN];
    let mut w = Writer::new(out);
    w.bytes(&[req.command | ERROR_FLAG, req.seq, 0, 1, code, detail]);
}

#[derive(Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Data {
        command: u8,
        seq: u8,
        index: u8,
        count: u8,
        chunk: &'a [u8],
    },
    Error {
        command: u8,
        seq: u8,
        code: u8,
        detail: u8,
    },
}

pub fn parse_part(buf: &[u8]) -> Option<Part<'_>> {
    let buf = buf.get(..REPORT_LEN)?;
    let (&[command, seq, index, count], chunk) = buf.split_first_chunk::<HEADER_LEN>()?;
    Some(if command & ERROR_FLAG != 0 {
        let (&[code, detail], _) = chunk.split_first_chunk::<2>()?;
        Part::Error {
            command: command & !ERROR_FLAG,
            seq,
            code,
            detail,
        }
    } else {
        Part::Data {
            command,
            seq,
            index,
            count,
            chunk,
        }
    })
}

pub(crate) struct Writer<'a> {
    rest: Option<&'a mut [u8]>,
    cap: usize,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(buf: &'a mut [u8]) -> Self {
        let cap = buf.len();
        Self {
            rest: Some(buf),
            cap,
        }
    }

    pub(crate) fn finish(self) -> usize {
        self.rest.map_or(0, |r| self.cap.saturating_sub(r.len()))
    }

    pub(crate) fn bytes(&mut self, b: &[u8]) {
        let Some(rest) = self.rest.take() else {
            return;
        };
        let Some((dst, tail)) = rest.split_at_mut_checked(b.len()) else {
            return;
        };
        dst.copy_from_slice(b);
        self.rest = Some(tail);
    }

    pub(crate) fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }

    pub(crate) fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    pub(crate) fn noise(&mut self, n: &NoiseRecord) {
        self.u8(n.peak as u8);
        self.u16(n.busy);
        self.u16(n.strong);
    }

    pub(crate) fn rssi(&mut self, r: &Rssi) {
        self.bytes(&[r.min as u8, r.avg as u8, r.max as u8]);
    }
}

pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { rest: buf }
    }

    pub(crate) fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Short> {
        let (head, rest) = self.rest.split_first_chunk::<N>().ok_or(Short)?;
        self.rest = rest;
        Ok(*head)
    }

    pub fn u8(&mut self) -> Result<u8, Short> {
        let [b] = self.bytes()?;
        Ok(b)
    }

    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], Short> {
        let (head, rest) = self.rest.split_at_checked(n).ok_or(Short)?;
        self.rest = rest;
        Ok(head)
    }

    pub(crate) fn i8(&mut self) -> Result<i8, Short> {
        Ok(self.u8()? as i8)
    }

    pub(crate) fn u16(&mut self) -> Result<u16, Short> {
        Ok(u16::from_le_bytes(self.bytes()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Short> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64, Short> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    pub(crate) fn noise(&mut self) -> Result<NoiseRecord, Short> {
        Ok(NoiseRecord {
            peak: self.i8()?,
            busy: self.u16()?,
            strong: self.u16()?,
        })
    }

    pub(crate) fn rssi(&mut self) -> Result<Rssi, Short> {
        Ok(Rssi {
            min: self.i8()?,
            avg: self.i8()?,
            max: self.i8()?,
        })
    }
}

/// The items of a reply that counts them in a byte before them.
pub struct Items<'a, T> {
    r: Reader<'a>,
    left: u8,
    item: fn(&mut Reader<'a>) -> Result<T, Short>,
}

impl<'a, T> Items<'a, T> {
    pub(crate) fn new(
        mut r: Reader<'a>,
        item: fn(&mut Reader<'a>) -> Result<T, Short>,
    ) -> Result<Self, Short> {
        let left = r.u8()?;
        Ok(Self { r, left, item })
    }
}

impl<T> Iterator for Items<'_, T> {
    type Item = Result<T, Short>;

    fn next(&mut self) -> Option<Self::Item> {
        self.left = self.left.checked_sub(1)?;
        Some((self.item)(&mut self.r))
    }
}
