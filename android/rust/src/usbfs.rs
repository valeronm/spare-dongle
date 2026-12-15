use std::os::fd::RawFd;
use std::time::Duration;

use diagclient::device::{Lost, Transport};
use diagclient::protocol::REPORT_LEN;

#[repr(C)]
struct BulkTransfer {
    ep: libc::c_uint,
    len: libc::c_uint,
    timeout_ms: libc::c_uint,
    data: *mut libc::c_void,
}

/// `_IOWR('U', 2, struct usbdevfs_bulktransfer)` from linux/usbdevice_fs.h.
const USBDEVFS_BULK: libc::c_ulong = (3 << 30)
    | ((std::mem::size_of::<BulkTransfer>() as libc::c_ulong) << 16)
    | ((b'U' as libc::c_ulong) << 8)
    | 2;

/// Borrows `fd`, which the Android `UsbDeviceConnection` owns and closes.
pub struct Usbfs {
    fd: RawFd,
    in_ep: u8,
    out_ep: u8,
}

impl Usbfs {
    pub fn new(fd: RawFd, in_ep: u8, out_ep: u8) -> Self {
        Self { fd, in_ep, out_ep }
    }

    fn transfer(
        &self,
        ep: u8,
        buf: &mut [u8; REPORT_LEN],
        timeout: Duration,
    ) -> std::io::Result<Option<usize>> {
        let mut t = BulkTransfer {
            ep: ep.into(),
            len: REPORT_LEN as libc::c_uint,
            timeout_ms: timeout.as_millis().clamp(1, u32::MAX.into()) as libc::c_uint,
            data: buf.as_mut_ptr().cast(),
        };
        let n = unsafe { libc::ioctl(self.fd, USBDEVFS_BULK as _, &mut t) };
        if n >= 0 {
            return Ok(Some(n as usize));
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ETIMEDOUT) {
            Ok(None)
        } else {
            Err(e)
        }
    }
}

impl Transport for Usbfs {
    fn write(&mut self, report: &[u8; REPORT_LEN]) -> anyhow::Result<()> {
        let mut buf = *report;
        written(self.transfer(self.out_ep, &mut buf, Duration::from_secs(1)))
    }

    fn read(&mut self, buf: &mut [u8; REPORT_LEN], timeout: Duration) -> anyhow::Result<bool> {
        match self.transfer(self.in_ep, buf, timeout) {
            Ok(n) => Ok(n == Some(REPORT_LEN)),
            Err(e) => Err(failed("reading from the dongle", e)),
        }
    }

    // Each read submits its own transfer, so no poll is left to restart.
    fn reopen(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

fn written(transfer: std::io::Result<Option<usize>>) -> anyhow::Result<()> {
    match transfer {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(anyhow::anyhow!("writing to the dongle timed out")),
        Err(e) => Err(failed("writing to the dongle", e)),
    }
}

/// usbfs fails a transfer with ENODEV or ESHUTDOWN once the device is unplugged, and reports
/// bus errors such as a CRC error that the next transfer may not repeat.
fn failed(doing: &'static str, e: std::io::Error) -> anyhow::Error {
    if matches!(e.raw_os_error(), Some(libc::ENODEV | libc::ESHUTDOWN)) {
        Lost {
            doing,
            cause: Box::new(e),
        }
        .into()
    } else {
        anyhow::Error::new(e).context(doing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errno(code: i32) -> std::io::Error {
        std::io::Error::from_raw_os_error(code)
    }

    #[test]
    fn a_dongle_that_is_gone_is_lost() {
        for code in [libc::ENODEV, libc::ESHUTDOWN] {
            assert!(failed("reading from the dongle", errno(code)).is::<Lost>());
        }
    }

    #[test]
    fn a_failed_transfer_costs_only_its_request() {
        for code in [libc::EPROTO, libc::EILSEQ, libc::EOVERFLOW, libc::EPIPE] {
            assert!(!failed("reading from the dongle", errno(code)).is::<Lost>());
        }
    }

    #[test]
    fn a_write_that_times_out_costs_only_its_request() {
        assert!(!written(Ok(None)).unwrap_err().is::<Lost>());
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn the_bulk_request_is_the_kernels() {
        assert_eq!(USBDEVFS_BULK, 0xc018_5502);
    }
}
