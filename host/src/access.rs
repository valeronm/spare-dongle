#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
const ACCESS_RETRY: Duration = Duration::from_millis(100);
#[cfg(target_os = "linux")]
const ACCESS_WAIT: Duration = Duration::from_secs(2);

/// Waits until the device node at `path` can be opened for reading and writing, since udev grants
/// access a moment after the node appears. Other failures, and every failure on a system without
/// udev, are left for the open to report.
#[cfg(target_os = "linux")]
pub(crate) fn wait_for_access(path: &str) -> Result<(), NoAccess> {
    wait_for_access_within(path, ACCESS_WAIT)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn wait_for_access(_path: &str) -> Result<(), NoAccess> {
    Ok(())
}

pub const UDEV_RULE: &str = include_str!("../../tools/udev/70-spare-dongle.rules");

/// The command that installs the udev rule, which grants access to a board's device nodes.
pub fn udev_command() -> String {
    format!("{} udev", crate::TOOL)
}

pub struct UdevCommand {
    pub argv: Vec<String>,
    pub input: Option<&'static str>,
}

/// To be run as root, in order.
pub fn udev_install_commands() -> [UdevCommand; 3] {
    let command = |args: &[&str], input| UdevCommand {
        argv: args.iter().map(|a| a.to_string()).collect(),
        input,
    };
    let rules = format!("/etc/udev/rules.d/70-{}.rules", crate::TOOL);
    [
        command(&["tee", &rules], Some(UDEV_RULE)),
        command(&["udevadm", "control", "--reload"], None),
        command(
            &[
                "udevadm",
                "trigger",
                "--subsystem-match=hidraw",
                "--subsystem-match=tty",
            ],
            None,
        ),
    ]
}

/// `udev_install_commands` as one command, for a program that asks for root once.
pub fn udev_install_script() -> UdevCommand {
    let script = udev_install_commands()
        .map(|c| {
            let line = c.argv.join(" ");
            match c.input {
                Some(_) => format!("{line} > /dev/null"),
                None => line,
            }
        })
        .join(" && ");
    UdevCommand {
        argv: vec!["sh".into(), "-c".into(), script],
        input: Some(UDEV_RULE),
    }
}

/// The device node at `path` cannot be opened for reading and writing.
#[derive(Debug)]
pub struct NoAccess {
    pub path: String,
}

impl std::error::Error for NoAccess {}

impl std::fmt::Display for NoAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "no access to {}: run {} to install the udev rule with sudo; a source \
             checkout holds the rule in tools/udev",
            self.path,
            udev_command()
        )
    }
}

/// Whether the node at `path` can be opened for reading and writing as far as permissions go;
/// any other failure is left for the open to report.
#[cfg(target_os = "linux")]
pub(crate) fn accessible(path: &str) -> bool {
    let Ok(c_path) = std::ffi::CString::new(path) else {
        return true;
    };
    // Checked with access(2) because opening a serial port can restart the board.
    (unsafe { libc::access(c_path.as_ptr(), libc::R_OK | libc::W_OK) }) == 0
        || std::io::Error::last_os_error().kind() != std::io::ErrorKind::PermissionDenied
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn accessible(_path: &str) -> bool {
    true
}

#[cfg(target_os = "linux")]
fn wait_for_access_within(path: &str, wait: Duration) -> Result<(), NoAccess> {
    let deadline = Instant::now() + wait;
    while !accessible(path) {
        if Instant::now() >= deadline {
            return Err(NoAccess { path: path.into() });
        }
        std::thread::sleep(ACCESS_RETRY);
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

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
}

#[cfg(test)]
mod udev_tests {
    use super::*;

    #[test]
    fn the_rule_goes_into_udevs_rules_first() {
        let [write, ..] = udev_install_commands();
        assert_eq!(
            write.argv,
            ["tee", "/etc/udev/rules.d/70-spare-dongle.rules"]
        );
        assert_eq!(write.input, Some(UDEV_RULE));
    }

    #[test]
    fn the_script_stops_at_the_first_command_that_fails() {
        let script = udev_install_script();
        assert_eq!(
            script.argv,
            [
                "sh",
                "-c",
                "tee /etc/udev/rules.d/70-spare-dongle.rules > /dev/null \
                 && udevadm control --reload \
                 && udevadm trigger --subsystem-match=hidraw --subsystem-match=tty"
            ]
        );
        assert_eq!(script.input, Some(UDEV_RULE));
    }

    #[test]
    fn no_argument_needs_quoting_in_the_script() {
        for arg in udev_install_commands().iter().flat_map(|c| &c.argv) {
            assert!(
                !arg.is_empty()
                    && arg
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "/._=-".contains(c)),
                "{arg}"
            );
        }
    }
}
