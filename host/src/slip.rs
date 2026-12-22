//! SLIP framing, which the bootloaders' serial DFU wraps its packets in.

use std::io::{ErrorKind, Read};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

pub const END: u8 = 0xC0;
const ESC: u8 = 0xDB;
const ESC_END: u8 = 0xDC;
const ESC_ESC: u8 = 0xDD;

/// `packet` with its delimiter bytes escaped, followed by the closing delimiter.
pub fn encode(packet: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(packet.len() + 1);
    for &b in packet {
        match b {
            END => out.extend([ESC, ESC_END]),
            ESC => out.extend([ESC, ESC_ESC]),
            b => out.push(b),
        }
    }
    out.push(END);
    out
}

/// The bytes of a frame with its escapes undone and its delimiters dropped.
pub fn decode(frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.len());
    let mut bytes = frame.iter();
    while let Some(&b) = bytes.next() {
        match b {
            END => {}
            ESC => out.push(match bytes.next() {
                Some(&ESC_END) => END,
                _ => ESC,
            }),
            b => out.push(b),
        }
    }
    out
}

/// Reads the next non-empty frame. With `opened`, bytes before the first delimiter are dropped,
/// since the Adafruit bootloader opens each reply with one; Nordic's sends only the closing one.
pub fn read_frame<P: Read>(port: &mut P, timeout: Duration, opened: bool) -> Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut raw = Vec::new();
    let mut open = !opened;
    let mut byte = [0u8; 1];
    loop {
        if Instant::now() > deadline {
            bail!("the bootloader did not answer within {timeout:?}");
        }
        match port.read(&mut byte) {
            Ok(0) => {}
            Ok(_) if byte[0] == END => {
                if !raw.is_empty() {
                    return Ok(decode(&raw));
                }
                open = true;
            }
            Ok(_) if open => raw.push(byte[0]),
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e).context("reading from the bootloader"),
        }
    }
}
