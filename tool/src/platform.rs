use anyhow::{Context, Result};
use spare_dongle_host::access::UDEV_RULE;

/// Rust starts with SIGPIPE ignored, which turns a closed output pipe into a println! panic.
#[cfg(unix)]
pub fn restore_sigpipe() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

#[cfg(not(unix))]
pub fn restore_sigpipe() {}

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

#[cfg(test)]
mod tests {
    use super::*;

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
