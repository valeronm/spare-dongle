//! A throwaway: does the Linux app's logic drive a native Windows 11 window? It only reads the dongle.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(dead_code)]

#[path = "../../app/src/model/mod.rs"]
mod model;
#[path = "../../app/src/session.rs"]
mod session;
#[path = "../../app/src/text.rs"]
mod text;
#[path = "../../app/src/worker.rs"]
mod worker;

#[cfg(windows)]
mod window;

fn main() {
    #[cfg(windows)]
    window::run();
}
