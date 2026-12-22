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

#[cfg(test)]
mod tests {
    use super::*;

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
}
