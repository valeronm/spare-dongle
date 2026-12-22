//! Nordic's serial DFU, which the nRF5 SDK's USB bootloader speaks: an init packet describing
//! the image, then the image in flash-page objects, each written, checked by CRC and executed.

use std::io::{Read, Write};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

use crate::slip;

const OP_CREATE: u8 = 0x01;
const OP_SET_RECEIPTS: u8 = 0x02;
const OP_CHECKSUM: u8 = 0x03;
const OP_EXECUTE: u8 = 0x04;
const OP_SELECT: u8 = 0x06;
const OP_MTU: u8 = 0x07;
const OP_WRITE: u8 = 0x08;
const OP_PING: u8 = 0x09;
const OP_RESPONSE: u8 = 0x60;
const OBJECT_COMMAND: u8 = 1;
const OBJECT_DATA: u8 = 2;
const RESULT_SUCCESS: u8 = 0x01;
const RESULT_EXTENDED: u8 = 0x0B;
const PING_ID: u8 = 1;
/// `NRF_DFU_HW_VERSION` in the configuration Nordic builds its USB bootloader with.
const HW_VERSION: u64 = 52;
/// Covers erasing the flash page a data object fills and hashing the whole image after the last.
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(3);

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn number(out: &mut Vec<u8>, field: u64, value: u64) {
    varint(out, field << 3);
    varint(out, value);
}

fn bytes(out: &mut Vec<u8>, field: u64, value: &[u8]) {
    varint(out, field << 3 | 2);
    varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

/// The protobuf init command `nrfutil pkg generate` writes for an application, unsigned. The
/// bootloader checks the hardware version, the SoftDevice requirement and the SHA-256.
fn init_packet(image: &[u8]) -> Vec<u8> {
    let mut hash = Sha256::digest(image).to_vec();
    hash.reverse();
    let mut digest = Vec::new();
    number(&mut digest, 1, 3); // SHA256
    bytes(&mut digest, 2, &hash);
    // CRC boot validation makes the bootloader check the image on every reset, so firmware that
    // breaks its own checksum lands back in DFU mode.
    let mut validation = Vec::new();
    number(&mut validation, 1, 1); // VALIDATE_GENERATED_CRC
    bytes(&mut validation, 2, &[]);
    let mut init = Vec::new();
    number(&mut init, 1, 0); // fw_version
    number(&mut init, 2, HW_VERSION);
    bytes(&mut init, 3, &[0]); // sd_req: no SoftDevice
    number(&mut init, 4, 0); // APPLICATION
    number(&mut init, 5, 0); // sd_size
    number(&mut init, 6, 0); // bl_size
    number(&mut init, 7, image.len() as u64);
    bytes(&mut init, 8, &digest);
    number(&mut init, 9, 0); // is_debug
    bytes(&mut init, 10, &validation);
    let mut command = Vec::new();
    number(&mut command, 1, 1); // INIT
    bytes(&mut command, 2, &init);
    let mut packet = Vec::new();
    bytes(&mut packet, 1, &command);
    packet
}

fn crc32(crc: u32, data: &[u8]) -> u32 {
    !data.iter().fold(!crc, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| {
            if c & 1 == 1 {
                c >> 1 ^ 0xEDB8_8320
            } else {
                c >> 1
            }
        })
    })
}

fn result_name(result: u8) -> &'static str {
    match result {
        0x00 => "an invalid request",
        0x02 => "an unsupported request",
        0x03 => "an invalid parameter",
        0x04 => "insufficient resources",
        0x05 => "an invalid object",
        0x07 => "an unsupported object type",
        0x08 => "an operation not permitted in its state",
        0x0A => "a failed operation",
        _ => "an unknown result",
    }
}

fn extended_error_name(code: u8) -> &'static str {
    match code {
        0x02 => "the command is malformed",
        0x03 => "the command is unknown",
        0x04 => "the init packet is invalid",
        0x05 => "the firmware version is too low",
        0x06 => "the hardware version does not match",
        0x07 => "the SoftDevice it requires is not on the board",
        0x08 => "the init packet is unsigned",
        0x09 => "the hash type is not supported",
        0x0A => "the hash could not be computed",
        0x0B => "the signature type is not supported",
        0x0C => "the image does not match its hash",
        0x0D => "the image does not fit",
        _ => "an unknown extended error",
    }
}

struct Bootloader<'a, P> {
    port: &'a mut P,
}

impl<P: Read + Write> Bootloader<'_, P> {
    fn send(&mut self, request: &[u8]) -> Result<()> {
        self.port
            .write_all(&slip::encode(request))
            .context("writing to the bootloader")
    }

    fn ask(&mut self, request: &[u8], what: &str) -> Result<Vec<u8>> {
        self.send(request)?;
        let response = slip::read_frame(self.port, RESPONSE_TIMEOUT, false)?;
        let [OP_RESPONSE, op, result, rest @ ..] = response.as_slice() else {
            bail!("the bootloader sent {response:02x?} where a response to {what} was due");
        };
        ensure!(
            Some(op) == request.first(),
            "the bootloader answered request {op:#04x} where {what} was due"
        );
        match (*result, rest) {
            (RESULT_SUCCESS, rest) => Ok(rest.to_vec()),
            (RESULT_EXTENDED, [code, ..]) => bail!(
                "the bootloader refused {what}: {}",
                extended_error_name(*code)
            ),
            (result, _) => bail!("the bootloader refused {what} with {}", result_name(result)),
        }
    }

    fn select(&mut self, kind: u8, what: &str) -> Result<usize> {
        let reply = self.ask(&[OP_SELECT, kind], what)?;
        let max = reply
            .first_chunk::<4>()
            .with_context(|| format!("the bootloader's answer to {what} is too short"))?;
        Ok(u32::from_le_bytes(*max) as usize)
    }

    /// Creates an object of `kind` holding `data`, writes it in `chunk`-byte pieces, checks the
    /// bootloader received it, and executes it. `offset` and `crc` are what the bootloader
    /// already holds of the same stream.
    fn transfer(
        &mut self,
        kind: u8,
        data: &[u8],
        chunk: usize,
        offset: usize,
        crc: u32,
        what: &str,
    ) -> Result<u32> {
        let size = u32::try_from(data.len()).context("an object over 4 GB")?;
        self.ask(
            &[&[OP_CREATE, kind][..], &size.to_le_bytes()].concat(),
            what,
        )?;
        for piece in data.chunks(chunk) {
            self.send(&[&[OP_WRITE][..], piece].concat())?;
        }
        let reply = self.ask(&[OP_CHECKSUM], what)?;
        let (Some(got_offset), Some(got_crc)) = (
            reply.first_chunk::<4>().map(|b| u32::from_le_bytes(*b)),
            reply
                .get(4..8)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes),
        ) else {
            bail!("the bootloader's checksum of {what} is too short");
        };
        let sent = offset + data.len();
        let crc = crc32(crc, data);
        ensure!(
            got_offset as usize == sent,
            "the bootloader received {got_offset} bytes of {what} where {sent} were sent"
        );
        ensure!(
            got_crc == crc,
            "the bootloader's checksum of {what} does not match what was sent"
        );
        self.ask(&[OP_EXECUTE], what)?;
        Ok(crc)
    }
}

/// Uploads `image` as the application; the bootloader starts it after the last object.
pub fn upload<P: Read + Write>(
    port: &mut P,
    image: &[u8],
    progress: &mut dyn FnMut(usize, usize),
) -> Result<()> {
    let mut bootloader = Bootloader { port };
    let ping = bootloader.ask(&[OP_PING, PING_ID], "the ping")?;
    ensure!(
        ping.first() == Some(&PING_ID),
        "the bootloader echoed the wrong ping"
    );
    bootloader.ask(&[OP_SET_RECEIPTS, 0, 0], "turning off packet receipts")?;
    let mtu = bootloader.ask(&[OP_MTU], "the MTU")?;
    let mtu = mtu
        .first_chunk::<2>()
        .map(|b| usize::from(u16::from_le_bytes(*b)))
        .context("the bootloader's MTU is too short")?;
    // The MTU bounds a SLIP frame, in which every byte may take two.
    let chunk = (mtu.saturating_sub(1) / 2).saturating_sub(1);
    ensure!(
        chunk > 0,
        "the bootloader's MTU of {mtu} bytes holds no data"
    );

    let init = init_packet(image);
    let max = bootloader.select(OBJECT_COMMAND, "the init packet")?;
    ensure!(
        init.len() <= max,
        "the init packet is {} bytes, more than the bootloader's {max}",
        init.len()
    );
    bootloader.transfer(OBJECT_COMMAND, &init, chunk, 0, 0, "the init packet")?;

    let max = bootloader.select(OBJECT_DATA, "the firmware")?;
    ensure!(max > 0, "the bootloader takes no firmware objects");
    let objects = image.chunks(max);
    let total = objects.len();
    let mut crc = 0;
    for (i, object) in objects.enumerate() {
        let what = format!("firmware object {} of {total}", i + 1);
        crc = bootloader.transfer(OBJECT_DATA, object, chunk, i * max, crc, &what)?;
        progress(i + 1, total);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::io;

    use super::*;
    use crate::protocol::testing::fixture_lines;

    fn test_image() -> Vec<u8> {
        (0..9000u32).map(|i| ((i * 7 + 3) & 0xff) as u8).collect()
    }

    /// Answers each request as the bootloader does when everything succeeds, unless `answer`
    /// says otherwise, and keeps every frame written to it.
    struct FakeBootloader {
        frames: Vec<Vec<u8>>,
        partial: Vec<u8>,
        replies: VecDeque<u8>,
        object: Vec<u8>,
        answer: fn(op: u8, ok: Vec<u8>) -> Option<Vec<u8>>,
    }

    impl FakeBootloader {
        fn new() -> Self {
            Self::answering(|_, ok| Some(ok))
        }

        fn answering(answer: fn(u8, Vec<u8>) -> Option<Vec<u8>>) -> Self {
            Self {
                frames: Vec::new(),
                partial: Vec::new(),
                replies: VecDeque::new(),
                object: Vec::new(),
                answer,
            }
        }

        fn request(&mut self, request: &[u8]) {
            let (&op, body) = request.split_first().unwrap();
            let words = |ws: &[u32]| ws.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
            let reply = match op {
                OP_PING => Some(body[..1].to_vec()),
                OP_MTU => Some(2051u16.to_le_bytes().to_vec()),
                OP_SELECT => {
                    self.object.clear();
                    let max = if body[0] == OBJECT_COMMAND { 512 } else { 4096 };
                    Some(words(&[max, 0, 0]))
                }
                OP_WRITE => {
                    self.object.extend_from_slice(body);
                    None
                }
                OP_CHECKSUM => Some(words(&[self.object.len() as u32, crc32(0, &self.object)])),
                _ => Some(vec![]),
            };
            if let Some(reply) = reply {
                let ok = [vec![OP_RESPONSE, op, RESULT_SUCCESS], reply].concat();
                if let Some(answer) = (self.answer)(op, ok) {
                    self.replies.extend(slip::encode(&answer));
                }
            }
        }
    }

    impl io::Write for FakeBootloader {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            for &b in buf {
                self.partial.push(b);
                if b == slip::END {
                    let frame = std::mem::take(&mut self.partial);
                    let request = slip::decode(&frame);
                    self.frames.push(frame);
                    if !request.is_empty() {
                        self.request(&request);
                    }
                }
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl io::Read for FakeBootloader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.replies.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    fn upload_to(port: &mut FakeBootloader) -> Result<Vec<(usize, usize)>> {
        let mut progress = Vec::new();
        upload(port, &test_image(), &mut |n, t| progress.push((n, t)))?;
        Ok(progress)
    }

    #[test]
    fn the_crc_is_crc32() {
        assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn the_init_packet_matches_nrfutil() {
        assert_eq!(
            init_packet(&test_image()),
            fixture_lines("nordic-dfu-frames.hex")[0]
        );
    }

    #[test]
    fn an_upload_sends_nrfutils_frames() {
        let mut port = FakeBootloader::new();
        upload_to(&mut port).unwrap();
        assert_eq!(port.frames, fixture_lines("nordic-dfu-frames.hex")[1..]);
    }

    #[test]
    fn progress_counts_the_data_objects() {
        let mut port = FakeBootloader::new();
        assert_eq!(upload_to(&mut port).unwrap(), [(1, 3), (2, 3), (3, 3)]);
    }

    #[test]
    fn a_refused_init_packet_names_the_reason() {
        let mut port = FakeBootloader::answering(|op, ok| {
            Some(if op == OP_EXECUTE {
                vec![OP_RESPONSE, OP_EXECUTE, RESULT_EXTENDED, 0x07]
            } else {
                ok
            })
        });
        let err = upload_to(&mut port).unwrap_err().to_string();
        assert!(err.contains("SoftDevice"), "{err}");
    }

    #[test]
    fn a_failed_operation_names_the_result() {
        let mut port = FakeBootloader::answering(|op, ok| {
            Some(if op == OP_CREATE {
                vec![OP_RESPONSE, OP_CREATE, 0x04]
            } else {
                ok
            })
        });
        let err = upload_to(&mut port).unwrap_err().to_string();
        assert!(err.contains("insufficient resources"), "{err}");
    }

    #[test]
    fn a_wrong_checksum_stops_the_upload() {
        let mut port = FakeBootloader::answering(|op, mut ok| {
            if op == OP_CHECKSUM {
                ok[7] ^= 1;
            }
            Some(ok)
        });
        let err = upload_to(&mut port).unwrap_err().to_string();
        assert!(err.contains("checksum"), "{err}");
    }

    #[test]
    fn a_wrong_offset_stops_the_upload() {
        let mut port = FakeBootloader::answering(|op, mut ok| {
            if op == OP_CHECKSUM {
                ok[3] ^= 1;
            }
            Some(ok)
        });
        let err = upload_to(&mut port).unwrap_err().to_string();
        assert!(err.contains("received"), "{err}");
    }

    #[test]
    fn an_answer_to_another_request_stops_the_upload() {
        let mut port = FakeBootloader::answering(|op, mut ok| {
            if op == OP_MTU {
                ok[1] = OP_SELECT;
            }
            Some(ok)
        });
        let err = upload_to(&mut port).unwrap_err().to_string();
        assert!(err.contains("answered"), "{err}");
    }

    #[test]
    fn a_silent_bootloader_stops_the_upload() {
        let mut port = FakeBootloader::answering(|_, _| None);
        let err = upload_to(&mut port).unwrap_err().to_string();
        assert!(err.contains("did not answer"), "{err}");
    }
}
