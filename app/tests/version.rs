use std::process::Command;

#[test]
fn the_app_prints_its_version_without_a_display() {
    let output = Command::new(env!("CARGO_BIN_EXE_spare-dongle-app"))
        .arg("--version")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!("spare-dongle-app ", env!("CARGO_PKG_VERSION"), "\n")
    );
}
