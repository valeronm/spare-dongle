#![cfg(windows)]

#[expect(unsafe_code, reason = "Windows itself is called only from here")]
pub mod native;
pub mod window;
