#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use anyhow::bail;
use anyhow::{Context, Result};

#[cfg(target_os = "linux")]
const ACCESS_RETRY: Duration = Duration::from_millis(100);
#[cfg(target_os = "linux")]
const ACCESS_WAIT: Duration = Duration::from_secs(2);

/// macOS lists each USB port twice; the `tty.` side blocks on open until carrier detect.
pub fn usable_port(name: &str) -> bool {
    !name.starts_with("/dev/tty.")
}

/// Rust starts with SIGPIPE ignored, which turns a closed output pipe into a println! panic.
#[cfg(unix)]
pub fn restore_sigpipe() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
pub fn restore_sigpipe() {}

/// Waits until the device node at `path` can be opened for reading and writing, since udev grants
/// access a moment after the node appears. Other failures, and every failure on a system without
/// udev, are left for the open to report.
#[cfg(target_os = "linux")]
pub fn wait_for_access(path: &str) -> Result<()> {
    wait_for_access_within(path, ACCESS_WAIT)
}

#[cfg(not(target_os = "linux"))]
pub fn wait_for_access(_path: &str) -> Result<()> {
    Ok(())
}

pub const UDEV_RULE: &str = include_str!("../../tools/udev/70-spare-dongle.rules");

/// The commands that install the rule, as their arguments and what each reads on stdin.
fn udev_argv() -> [(Vec<String>, Option<&'static str>); 3] {
    let args = |args: &[&str]| args.iter().map(|a| a.to_string()).collect();
    let tool = crate::TOOL;
    [
        (
            args(&["sudo", "tee", &format!("/etc/udev/rules.d/70-{tool}.rules")]),
            Some(UDEV_RULE),
        ),
        (args(&["sudo", "udevadm", "control", "--reload"]), None),
        (
            args(&[
                "sudo",
                "udevadm",
                "trigger",
                "--subsystem-match=hidraw",
                "--subsystem-match=tty",
            ]),
            None,
        ),
    ]
}

/// The command that installs the udev rule, which grants access to a board's device nodes.
pub fn udev_command() -> String {
    format!("{} udev", crate::TOOL)
}

/// Runs the commands that install the rule, in the terminal so that sudo can ask for the
/// password; stops at the first that fails.
pub fn install_udev_rule() -> Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    for (argv, input) in udev_argv() {
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]);
        if input.is_some() {
            command.stdin(Stdio::piped()).stdout(Stdio::null());
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("running {}", argv.join(" ")))?;
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin
                .write_all(input.as_bytes())
                .with_context(|| format!("writing the rule to {}", argv.join(" ")))?;
        }
        let status = child.wait()?;
        anyhow::ensure!(status.success(), "{} failed: {status}", argv.join(" "));
    }
    Ok(())
}

/// Whether the node at `path` can be opened for reading and writing as far as permissions go;
/// any other failure is left for the open to report.
#[cfg(target_os = "linux")]
pub fn accessible(path: &str) -> bool {
    let Ok(c_path) = std::ffi::CString::new(path) else {
        return true;
    };
    // Checked with access(2) because opening a serial port can restart the board.
    (unsafe { libc::access(c_path.as_ptr(), libc::R_OK | libc::W_OK) }) == 0
        || std::io::Error::last_os_error().kind() != std::io::ErrorKind::PermissionDenied
}

#[cfg(not(target_os = "linux"))]
pub fn accessible(_path: &str) -> bool {
    true
}

#[cfg(target_os = "linux")]
fn wait_for_access_within(path: &str, wait: Duration) -> Result<()> {
    let deadline = Instant::now() + wait;
    while !accessible(path) {
        if Instant::now() >= deadline {
            bail!(
                "no access to {path}: run {} to install the udev rule with sudo; a source \
                 checkout holds the rule in tools/udev",
                udev_command()
            );
        }
        std::thread::sleep(ACCESS_RETRY);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_dial_in_ports_are_skipped() {
        assert!(usable_port("/dev/ttyACM0"));
        assert!(usable_port("/dev/cu.usbmodem1101"));
        assert!(!usable_port("/dev/tty.usbmodem1101"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_node_without_access_is_not_accessible() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!(
            "spare-dongle-not-accessible-{}",
            std::process::id()
        ));
        std::fs::write(&path, b"").unwrap();
        let path_text = path.to_str().unwrap();
        assert!(accessible(path_text));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let without = accessible(path_text);
        std::fs::remove_file(&path).unwrap();
        assert!(!without);
        assert!(accessible("/nonexistent/spare-dongle-node"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_node_without_access_names_the_udev_command() {
        use std::os::unix::fs::PermissionsExt;
        let path =
            std::env::temp_dir().join(format!("spare-dongle-no-access-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let path = path.to_str().unwrap();
        let err = wait_for_access_within(path, Duration::ZERO);
        std::fs::remove_file(path).unwrap();
        let err = err.unwrap_err().to_string();
        assert!(err.contains(path), "{err}");
        assert!(err.contains("run spare-dongle udev"), "{err}");
    }

    #[test]
    fn sudo_writes_the_rule_into_udevs_rules_with_tee() {
        assert_eq!(
            udev_argv()[0],
            (
                ["sudo", "tee", "/etc/udev/rules.d/70-spare-dongle.rules"]
                    .map(String::from)
                    .to_vec(),
                Some(UDEV_RULE),
            )
        );
    }
}
