// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A long command that ends while you are on another console says so
//! (ADR 0263): when a command typed at an interactive shell ran for
//! settings.toml's `[notify] after` seconds or more, the shell sends
//! notifyd(8) a notification naming the command, how it ended and how
//! long it took, with the shell's terminal. consoled(8) does not show it
//! while that terminal's console is the one on the screen: you saw it
//! end. Programs you work in while they run, such as an editor or a
//! pager, never send one.

use std::io::Write;

use sysapi::deadline::Quiet;

/// notifyd's socket.
const SOCKET: &str = "/system/live/notify/socket";

/// Programs that are used, not waited for.
const INTERACTIVE: &[&str] = &[
    "vi", "vim", "nvim", "nano", "micro", "hx", "emacs", "less", "more", "most", "man", "info",
    "top", "htop", "btop", "watch", "tmux", "screen", "ssh", "mosh", "nukesh", "bash", "sh", "zsh",
    "fish", "python", "python3", "node", "irb", "sqlite3", "psql", "mysql", "ftp", "sftp",
    "telnet", "nc", "journal", "fg",
];

/// The account a root shell's notification is addressed to: the one
/// elevate opened the shell for, or root. What root sends to nobody in
/// particular is the system's, which everyone reads (ADR 1210), and a
/// command line may hold a secret.
fn addressee() -> Option<u32> {
    let asker = || std::env::var("SUDO_UID").ok()?.parse().ok();
    (crate::sys::geteuid() == 0).then(|| asker().unwrap_or(0))
}

/// Whether `command` is worth a notification.
pub fn worth_telling(command: &str) -> bool {
    let first = command
        .split_whitespace()
        .find(|w| !w.contains('=') && !matches!(*w, "sudo" | "elevate" | "doas" | "time" | "exec"))
        .unwrap_or("");
    let name = first.rsplit('/').next().unwrap_or(first);
    !name.is_empty() && !INTERACTIVE.contains(&name)
}

/// The terminal standard input is, as `pts/3` or `tty2`.
pub fn terminal() -> Option<String> {
    let path = crate::sys::tty_path(0)?;
    let name = path.strip_prefix("/devices/").or_else(|| path.strip_prefix("/dev/"))?;
    Some(name.to_string())
}

pub fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The request, as a line of JSON.
pub fn request(
    command: &str,
    status: i32,
    millis: u64,
    terminal: Option<&str>,
    to: Option<u32>,
) -> String {
    let shown: String = command.replace('\n', " ").chars().take(60).collect();
    let how =
        if status == 0 { "finished".to_string() } else { format!("failed with status {status}") };
    let title = format!("{shown} {how}");
    let mut body = format!("after {}", crate::record::duration(millis));
    if let Some(terminal) = terminal {
        body.push_str(&format!(" on {terminal}"));
    }
    let mut line = format!(
        "{{\"ask\":\"send\",\"title\":{},\"body\":{},\"app\":\"nukesh\"",
        json(&title),
        json(&body)
    );
    if let Some(terminal) = terminal {
        line.push_str(&format!(",\"terminal\":{}", json(terminal)));
    }
    if let Some(to) = to {
        line.push_str(&format!(",\"to\":[{to}]"));
    }
    line.push_str("}\n");
    line
}

/// After a command: tells notifyd when it was long enough.
pub fn after_command(shell: &crate::shell::Shell, command: &str, status: i32, millis: u64) {
    let settings = &shell.settings;
    let after = settings.notify_after.saturating_mul(1000);
    if shell.private || !settings.notify || after == 0 || millis < after || !worth_telling(command)
    {
        return;
    }
    let Ok(socket) = std::os::unix::net::UnixStream::connect(SOCKET) else { return };
    let Ok(mut socket) = Quiet::new(socket, std::time::Duration::from_millis(200)) else { return };
    let request = request(command, status, millis, terminal().as_deref(), addressee());
    let _ = socket.write_all(request.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editors_and_pagers_are_not_waited_for() {
        assert!(worth_telling("make -j8"));
        assert!(worth_telling("sudo apt upgrade"));
        assert!(!worth_telling("vim notes.txt"));
        assert!(!worth_telling("LESS=R /usr/bin/less x"));
        assert!(!worth_telling(""));
    }

    #[test]
    fn the_request_is_a_line_of_json() {
        let line = request("make \"all\"", 2, 95_000, Some("pts/1"), None);
        assert_eq!(
            line,
            "{\"ask\":\"send\",\"title\":\"make \\\"all\\\" failed with status 2\",\"body\":\"after 1m 35s on pts/1\",\"app\":\"nukesh\",\"terminal\":\"pts/1\"}\n"
        );
        let line = request("mkfs /devices/sdb", 0, 95_000, None, Some(1000));
        assert!(line.ends_with(",\"app\":\"nukesh\",\"to\":[1000]}\n"), "{line}");
    }
}
