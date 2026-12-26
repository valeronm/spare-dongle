#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod program;

fn main() {
    #[cfg(windows)]
    program::run();
}
