// SPDX-License-Identifier: MPL-2.0

//! The one place Ledger hands a URL to `xdg-open`.
//!
//! Some of these URLs come from the network (Copilot's device-flow
//! verification URI, release links), and `xdg-open` will launch whatever
//! handler a scheme maps to (`file:`, `smb:`, custom app schemes). Only plain
//! web pages are ever opened.

/// Opens `url` in the default browser if it is an `http` or `https` URL.
/// `what` names the link in the log line when it is refused or fails to open.
pub fn open(url: &str, what: &str) {
    if !is_web_url(url) {
        tracing::warn!(url = %url, what, "refused to open a non-http(s) URL");
        return;
    }
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url);
    if let Err(error) = spawn_reaped(command) {
        tracing::warn!(url = %url, what, error = %error, "failed to open URL");
    }
}

/// Starts `command` and waits for it on a short-lived thread, so the exited
/// child is reaped instead of staying `<defunct>` for the applet's lifetime.
/// Returns the child's pid and the waiting thread.
fn spawn_reaped(
    mut command: std::process::Command,
) -> std::io::Result<(u32, std::thread::JoinHandle<()>)> {
    let mut child = command.spawn()?;
    let pid = child.id();
    let waiter = std::thread::Builder::new()
        .name("xdg-open-reaper".into())
        .spawn(move || {
            if let Err(error) = child.wait() {
                tracing::debug!(error = %error, "failed to reap xdg-open");
            }
        })?;
    Ok((pid, waiter))
}

/// True for `http://` and `https://` URLs with a host, scheme matched without case.
fn is_web_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !rest.is_empty()
        && !rest.starts_with('/')
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::{is_web_url, spawn_reaped};

    #[test]
    fn the_opener_process_is_reaped_after_it_exits() {
        let (pid, waiter) = spawn_reaped(std::process::Command::new("true")).unwrap();
        waiter.join().unwrap();
        // Give a non-reaping version time for the child to exit and turn zombie.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let state = stat.rsplit_once(") ").map(|(_, rest)| &rest[..1]);
        assert_ne!(state, Some("Z"), "pid {pid} was left as a zombie");
    }

    #[test]
    fn only_http_and_https_urls_are_opened() {
        for ok in [
            "https://github.com/login/device",
            "http://localhost:1455/auth/callback",
            "HTTPS://claude.ai/oauth/authorize?state=x",
        ] {
            assert!(is_web_url(ok), "{ok} should open");
        }
        for refused in [
            "file:///etc/passwd",
            "smb://host/share",
            "javascript:alert(1)",
            "steam://run/1",
            "https:///no-host",
            "https://",
            "httpsx://example.com",
            "/home/user/file.html",
            "https://example.com/\nfile:///etc/passwd",
            "",
        ] {
            assert!(!is_web_url(refused), "{refused:?} should be refused");
        }
    }
}
