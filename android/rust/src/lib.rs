mod descriptor;
mod usbfs;
mod view;

use descriptor::{is_diagnostic, report_descriptor_length};
use diagclient::device::{Device, Lost};
use diagclient::protocol::Running;
use jni::JNIEnv;
use jni::objects::{JByteArray, JClass};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong, jstring};
use std::panic::{AssertUnwindSafe, catch_unwind};

struct Dongle {
    device: Device<usbfs::Usbfs>,
    running: Running,
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_open(
    mut env: JNIEnv,
    _: JClass,
    fd: jint,
    in_ep: jint,
    out_ep: jint,
) -> jlong {
    let opened = guarded("opening the dongle failed", || {
        let mut device = Device::open(usbfs::Usbfs::new(fd, in_ep as u8, out_ep as u8));
        let running = device.board()?.running()?;
        Ok(Dongle { device, running })
    });
    match opened {
        Ok(dongle) => Box::into_raw(Box::new(dongle)) as jlong,
        Err(e) => {
            throw(&mut env, &e);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_snapshotJson(
    mut env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    let dev = unsafe { &mut *(handle as *mut Dongle) };
    let json = guarded("the status reader failed", || {
        let s = dev.device.status()?;
        let shown = dev.device.shown(&s)?;
        Ok(serde_json::to_string(&view::snapshot(
            &s,
            &dev.running,
            &shown,
        ))?)
    });
    match json.and_then(|json| Ok(env.new_string(json)?)) {
        Ok(s) => s.into_raw(),
        Err(e) => {
            throw(&mut env, &e);
            std::ptr::null_mut()
        }
    }
}

fn guarded<T>(failed: &str, f: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(anyhow::anyhow!("{failed}")))
}

fn throw(env: &mut JNIEnv, e: &anyhow::Error) {
    if matches!(env.exception_check(), Ok(false)) {
        let _ = env.throw_new(exception_class(e), format!("{e:#}"));
    }
}

fn exception_class(e: &anyhow::Error) -> &'static str {
    if e.is::<Lost>() {
        "io/github/valeronm/sparedongle/LostException"
    } else {
        "java/io/IOException"
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_isDiagnostic(
    env: JNIEnv,
    _: JClass,
    descriptor: JByteArray,
) -> jboolean {
    let checked = catch_unwind(AssertUnwindSafe(|| {
        env.convert_byte_array(&descriptor)
            .is_ok_and(|bytes| is_diagnostic(&bytes))
    }));
    checked.map_or(JNI_FALSE, jboolean::from)
}

/// Returns 0 when the length is unknown.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_reportDescriptorLength(
    env: JNIEnv,
    _: JClass,
    raw: JByteArray,
    interface_number: jint,
) -> jint {
    let length = catch_unwind(AssertUnwindSafe(|| {
        let bytes = env.convert_byte_array(&raw).ok()?;
        report_descriptor_length(&bytes, u8::try_from(interface_number).ok()?)
    }));
    length.ok().flatten().map_or(0, jint::from)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_close(
    _: JNIEnv,
    _: JClass,
    handle: jlong,
) {
    drop(unsafe { Box::from_raw(handle as *mut Dongle) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use diagclient::device::Refused;
    use diagclient::protocol::{Command, ErrorCode};

    #[test]
    fn a_lost_dongle_throws_its_own_exception() {
        let lost = Lost {
            doing: "reading the reply failed",
            cause: "gone".into(),
        };
        assert_eq!(
            exception_class(&lost.into()),
            "io/github/valeronm/sparedongle/LostException"
        );
    }

    #[test]
    fn a_refused_request_throws_an_io_exception() {
        let refused = Refused {
            command: Command::Status,
            code: Ok(ErrorCode::WrongProtocol),
            running: None,
        };
        assert_eq!(exception_class(&refused.into()), "java/io/IOException");
    }
}
