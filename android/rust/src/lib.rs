mod descriptor;
mod usbfs;
mod view;

use descriptor::{is_diagnostic, report_descriptor_length};
use diagclient::device::{Device, Lost};
use jni::JNIEnv;
use jni::objects::{JByteArray, JClass};
use jni::sys::{JNI_FALSE, jboolean, jint, jlong, jstring};
use std::panic::{AssertUnwindSafe, catch_unwind};

type Dongle = Device<usbfs::Usbfs>;

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_open(
    _: JNIEnv,
    _: JClass,
    fd: jint,
    in_ep: jint,
    out_ep: jint,
) -> jlong {
    let transport = usbfs::Usbfs::new(fd, in_ep as u8, out_ep as u8);
    Box::into_raw(Box::new(Dongle::open(transport))) as jlong
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_readingJson(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    let dev = unsafe { &mut *(handle as *mut Dongle) };
    string_or_throw(env, || Ok(serde_json::to_string(&view::read(dev)?)?))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_valeronm_sparedongle_Native_reportText(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
) -> jstring {
    let dev = unsafe { &mut *(handle as *mut Dongle) };
    string_or_throw(env, || view::report_text(dev))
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

fn string_or_throw(mut env: JNIEnv, read: impl FnOnce() -> anyhow::Result<String>) -> jstring {
    let text = catch_unwind(AssertUnwindSafe(read))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("the status reader failed")));
    match text.and_then(|text| Ok(env.new_string(text)?)) {
        Ok(s) => s.into_raw(),
        Err(e) => {
            if matches!(env.exception_check(), Ok(false)) {
                let _ = env.throw_new(exception_class(&e), format!("{e:#}"));
            }
            std::ptr::null_mut()
        }
    }
}

fn exception_class(e: &anyhow::Error) -> &'static str {
    if e.is::<Lost>() {
        "io/github/valeronm/sparedongle/LostException"
    } else {
        "java/io/IOException"
    }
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
