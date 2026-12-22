use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::device::{Device, Lost, PID, Transport, USAGE_PAGE, VID};
use crate::protocol::{REPORT_LEN, Status};

pub struct HidTransport {
    api: hidapi::HidApi,
    path: std::ffi::CString,
    /// `None` only after a reopen failed.
    device: Option<hidapi::HidDevice>,
}

/// hidapi on Linux fails a read that a signal interrupts, and resizing the terminal sends many.
fn unless_interrupted(read: hidapi::HidResult<usize>) -> hidapi::HidResult<usize> {
    match read {
        Err(hidapi::HidError::IoError { error })
            if error.kind() == std::io::ErrorKind::Interrupted =>
        {
            Ok(0)
        }
        other => other,
    }
}

fn lost(doing: &'static str, cause: hidapi::HidError) -> Lost {
    Lost {
        doing,
        cause: cause.into(),
    }
}

impl HidTransport {
    fn device(&self, doing: &'static str) -> Result<&hidapi::HidDevice, Lost> {
        self.device.as_ref().ok_or_else(|| {
            let message = "the dongle's handle is closed".into();
            lost(doing, hidapi::HidError::HidApiError { message })
        })
    }
}

impl Transport for HidTransport {
    fn write(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Lost> {
        let doing = "writing to the dongle";
        let mut out = [0u8; REPORT_LEN + 1];
        out[1..].copy_from_slice(report);
        self.device(doing)?
            .write(&out)
            .map_err(|cause| lost(doing, cause))?;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8; REPORT_LEN], timeout: Duration) -> Result<bool, Lost> {
        let doing = "reading from the dongle";
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let n = unless_interrupted(self.device(doing)?.read_timeout(buf, ms))
            .map_err(|cause| lost(doing, cause))?;
        Ok(n == REPORT_LEN)
    }

    fn reopen(&mut self) -> Result<(), Lost> {
        let doing = "reopening the dongle";
        // Closed first: Linux polls a HID interface only while it is open, and restarts the poll
        // only when the count of openers goes from zero to one.
        self.device = None;
        self.device = Some(
            self.api
                .open_path(&self.path)
                .map_err(|cause| lost(doing, cause))?,
        );
        Ok(())
    }
}

pub fn dongles(api: &hidapi::HidApi) -> impl Iterator<Item = &hidapi::DeviceInfo> {
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID && d.usage_page() == USAGE_PAGE)
}

/// The node the dongle with `serial` is opened through, while it is found.
pub(crate) fn path_of(serial: &str) -> Result<Option<String>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    Ok(dongles(&api)
        .find(|d| d.serial_number() == Some(serial))
        .map(|d| d.path().to_string_lossy().into_owned()))
}

pub fn none_found() -> anyhow::Error {
    anyhow::anyhow!("no {} with a diagnostic interface found", crate::PRODUCT)
}

pub fn open(serial: Option<&str>) -> Result<(Device<HidTransport>, Status)> {
    open_unchecked(serial)?.checked()
}

/// Skips the protocol check, for the commands every protocol version keeps.
pub fn open_unchecked(serial: Option<&str>) -> Result<Device<HidTransport>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    let found: Vec<_> = dongles(&api)
        .filter(|d| serial.is_none_or(|s| d.serial_number() == Some(s)))
        .collect();
    let info = match found.as_slice() {
        [] => return Err(none_found()),
        [one] => *one,
        many => {
            let serials: Vec<_> = many.iter().filter_map(|d| d.serial_number()).collect();
            bail!(
                "{} dongles found; pick one with --serial: {}",
                many.len(),
                serials.join(", ")
            );
        }
    };
    if let Ok(path) = info.path().to_str() {
        crate::access::wait_for_access(path)?;
    }
    let device = info.open_device(&api).context("opening the dongle")?;
    let path = info.path().to_owned();
    let transport = HidTransport {
        api,
        path,
        device: Some(device),
    };
    Ok(Device::new(transport))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_during_a_read_reads_nothing_and_any_other_failure_stays() {
        let failed = |kind: std::io::ErrorKind| {
            unless_interrupted(Err(hidapi::HidError::IoError { error: kind.into() }))
        };
        assert_eq!(failed(std::io::ErrorKind::Interrupted).unwrap(), 0);
        assert!(failed(std::io::ErrorKind::NotConnected).is_err());
        assert_eq!(unless_interrupted(Ok(REPORT_LEN)).unwrap(), REPORT_LEN);
    }
}
