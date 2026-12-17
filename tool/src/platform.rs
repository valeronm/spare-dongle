#[cfg(unix)]
use std::time::{Duration, Instant};

use std::path::{Path, PathBuf};

#[cfg(unix)]
use anyhow::bail;
use anyhow::{Context, Result};

#[cfg(unix)]
const ACCESS_RETRY: Duration = Duration::from_millis(100);
#[cfg(unix)]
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
/// access a moment after the node appears. Other failures are left for the open to report.
#[cfg(unix)]
pub fn wait_for_access(path: &str) -> Result<()> {
    wait_for_access_within(path, ACCESS_WAIT)
}

#[cfg(not(unix))]
pub fn wait_for_access(_path: &str) -> Result<()> {
    Ok(())
}

pub const UDEV_RULE: &str = include_str!("../../tools/udev/70-spare-dongle.rules");

/// Where the tool leaves the udev rule for the commands to copy, under the home directory `home`.
pub fn rule_path(home: &Path) -> PathBuf {
    let tool = crate::TOOL;
    home.join(format!(".local/share/{tool}/70-{tool}.rules"))
}

/// Writes the udev rule where the commands copy it from, and returns that path.
pub fn write_udev_rule(home: &Path) -> Result<PathBuf> {
    let rule = rule_path(home);
    if let Some(dir) = rule.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(&rule, UDEV_RULE).with_context(|| format!("writing {}", rule.display()))?;
    Ok(rule)
}

/// The commands that install the rule at `rule`, as their arguments.
pub fn udev_argv(rule: &Path) -> [Vec<String>; 3] {
    let args = |args: &[&str]| args.iter().map(|a| a.to_string()).collect();
    [
        args(&["sudo", "cp", &rule.to_string_lossy(), "/etc/udev/rules.d/"]),
        args(&["sudo", "udevadm", "control", "--reload"]),
        args(&[
            "sudo",
            "udevadm",
            "trigger",
            "--subsystem-match=hidraw",
            "--subsystem-match=tty",
        ]),
    ]
}

/// The udev rule grants access to a board's device nodes.
pub fn udev_commands() -> [String; 3] {
    udev_argv(&rule_path(Path::new("~"))).map(|argv| argv.join(" "))
}

/// Writes the rule and runs the commands that install it, in the terminal so that sudo can ask
/// for the password; stops at the first that fails.
pub fn install_udev_rule() -> Result<()> {
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    let rule = write_udev_rule(Path::new(&home))?;
    for argv in udev_argv(&rule) {
        let status = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .status()
            .with_context(|| format!("running {}", argv.join(" ")))?;
        anyhow::ensure!(status.success(), "{} failed: {status}", argv.join(" "));
    }
    Ok(())
}

/// Whether the node at `path` can be opened for reading and writing as far as permissions go;
/// any other failure is left for the open to report.
#[cfg(unix)]
pub fn accessible(path: &str) -> bool {
    let Ok(c_path) = std::ffi::CString::new(path) else {
        return true;
    };
    // Checked with access(2) because opening a serial port can restart the board.
    (unsafe { libc::access(c_path.as_ptr(), libc::R_OK | libc::W_OK) }) == 0
        || std::io::Error::last_os_error().kind() != std::io::ErrorKind::PermissionDenied
}

#[cfg(not(unix))]
pub fn accessible(_path: &str) -> bool {
    true
}

#[cfg(unix)]
fn wait_for_access_within(path: &str, wait: Duration) -> Result<()> {
    let deadline = Instant::now() + wait;
    while !accessible(path) {
        if Instant::now() >= deadline {
            let [install, reload, trigger] = udev_commands();
            bail!(
                "no access to {path}: install the udev rule with {install}, then {reload} and \
                 {trigger}; a source checkout holds the rule in tools/udev"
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

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[test]
    fn a_node_without_access_names_the_udev_rule() {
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
        for command in udev_commands() {
            assert!(err.contains(&command), "{command} in {err}");
        }
    }

    #[test]
    fn the_rule_is_written_where_the_commands_copy_it_from() {
        let home = std::env::temp_dir().join(format!("spare-dongle-home-{}", std::process::id()));
        let rule = write_udev_rule(&home).unwrap();
        assert_eq!(std::fs::read_to_string(&rule).unwrap(), UDEV_RULE);
        assert_eq!(udev_argv(&rule)[0][2], rule.to_str().unwrap());
        assert_eq!(write_udev_rule(&home).unwrap(), rule);
        std::fs::remove_dir_all(&home).unwrap();
    }

    // Windows joins the path with a backslash.
    #[cfg(unix)]
    #[test]
    fn the_displayed_commands_are_the_ones_run_with_home_as_a_tilde() {
        let shown = udev_commands();
        assert_eq!(
            shown[0],
            "sudo cp ~/.local/share/spare-dongle/70-spare-dongle.rules /etc/udev/rules.d/"
        );
        let run = udev_argv(&rule_path(std::path::Path::new("~")));
        for (shown, run) in shown.iter().zip(run) {
            assert_eq!(*shown, run.join(" "));
        }
    }
}
