use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::protocol::{REPORT_LEN, Status};

#[cfg(test)]
pub(crate) use diagclient::device::testing as tests;
pub use diagclient::device::*;

pub struct HidTransport {
    api: hidapi::HidApi,
    path: std::ffi::CString,
    /// `None` only after a reopen failed.
    device: Option<hidapi::HidDevice>,
}

impl HidTransport {
    fn device(&self, doing: &'static str) -> Result<&hidapi::HidDevice, Lost> {
        self.device.as_ref().ok_or_else(|| {
            lost(doing)(hidapi::HidError::HidApiError {
                message: "the dongle's handle is closed".into(),
            })
        })
    }
}

fn lost(doing: &'static str) -> impl FnOnce(hidapi::HidError) -> Lost {
    move |cause| Lost {
        doing,
        cause: Box::new(cause),
    }
}

impl Transport for HidTransport {
    fn write(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), Lost> {
        let doing = "writing to the dongle";
        let mut out = [0u8; REPORT_LEN + 1];
        out[1..].copy_from_slice(report);
        self.device(doing)?.write(&out).map_err(lost(doing))?;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8; REPORT_LEN], timeout: Duration) -> Result<bool, Lost> {
        let doing = "reading from the dongle";
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let n = self
            .device(doing)?
            .read_timeout(buf, ms)
            .map_err(lost(doing))?;
        Ok(n == REPORT_LEN)
    }

    fn reopen(&mut self) -> Result<(), Lost> {
        let doing = "reopening the dongle";
        // Closed first: Linux polls a HID interface only while it is open, and restarts the poll
        // only when the count of openers goes from zero to one.
        self.device = None;
        self.device = Some(self.api.open_path(&self.path).map_err(lost(doing))?);
        Ok(())
    }
}

pub fn dongles(api: &hidapi::HidApi) -> impl Iterator<Item = &hidapi::DeviceInfo> {
    api.device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID && d.usage_page() == USAGE_PAGE)
}

pub fn serials() -> Result<Vec<String>> {
    let api = hidapi::HidApi::new().context("starting hidapi")?;
    Ok(dongles(&api)
        .filter_map(|d| d.serial_number().map(str::to_string))
        .collect())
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
        crate::platform::wait_for_access(path)?;
    }
    let device = info.open_device(&api).context("opening the dongle")?;
    // A reply left over from an earlier run must not match this run's first sequence number.
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as u8);
    let path = info.path().to_owned();
    let transport = HidTransport {
        api,
        path,
        device: Some(device),
    };
    Ok(Device::new(transport, seq))
}
