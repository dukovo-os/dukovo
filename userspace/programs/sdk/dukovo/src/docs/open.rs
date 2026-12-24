// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opens a file of the disk in the browser. The system's own program is
//! started with the address as one argument, and no shell reads it.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use app_build::{Error, Result};

/// How long the system's program is waited for. One that cannot open
/// anything says so at once, and one that runs on is the browser itself.
const WAITED: Duration = Duration::from_secs(3);

/// How often it is asked whether it has ended.
const ASKED_EVERY: Duration = Duration::from_millis(20);

/// The address of `file`, whose path is absolute, for a browser.
#[must_use]
pub fn address(file: &Path) -> String {
    address_of(file.as_os_str().as_encoded_bytes(), cfg!(windows))
}

/// The address of the file at `path`, which is one of Windows' with a drive
/// or a server in front when `on_windows`.
fn address_of(path: &[u8], on_windows: bool) -> String {
    let mut path = path.to_vec();
    if on_windows {
        path.iter_mut().filter(|byte| **byte == b'\\').for_each(|byte| *byte = b'/');
        // The form that Windows itself gives a path it has resolved.
        if let Some(rest) = path.strip_prefix(b"//?/UNC/") {
            path = [b"//", rest].concat();
        } else if let Some(rest) = path.strip_prefix(b"//?/") {
            path = rest.to_vec();
        }
    }
    let begin = match path.as_slice() {
        // The server's name follows.
        [b'/', b'/', ..] if on_windows => "file:",
        [b'/', ..] => "file://",
        _ => "file:///",
    };
    let mut address = begin.to_string();
    for byte in path {
        let is_plain = byte.is_ascii_alphanumeric()
            || b"-._~/".contains(&byte)
            || (on_windows && byte == b':');
        if is_plain {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

/// Has the system open `address` in the browser.
///
/// # Errors
///
/// If it has no program for that, or that program finds no browser.
pub fn open(address: &str) -> Result<()> {
    run(opener(address), WAITED).map_err(|why| {
        Error::new(format!("no browser could be opened: {why}"))
            .hint(format!("Open this address in one:\n{address}"))
    })
}

#[cfg(target_os = "macos")]
fn opener(address: &str) -> Command {
    let mut open = Command::new("/usr/bin/open");
    open.arg(address);
    open
}

/// `start` is a word of a shell; this is what it does for an address.
#[cfg(windows)]
fn opener(address: &str) -> Command {
    let mut open = Command::new(crate::outside::system_program("rundll32.exe"));
    open.args(["url.dll,FileProtocolHandler", address]);
    open
}

#[cfg(not(any(target_os = "macos", windows)))]
fn opener(address: &str) -> Command {
    let mut open = Command::new("xdg-open");
    open.arg(address);
    open
}

/// Starts `program` and gives why it ended badly within `waited`.
fn run(mut program: Command, waited: Duration) -> std::result::Result<(), String> {
    let name = program.get_program().to_string_lossy().into_owned();
    let mut child = program
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|why| format!("{name}: {why}"))?;
    let began = Instant::now();
    while began.elapsed() < waited {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("{name} ended with {status}")),
            Ok(None) => std::thread::sleep(ASKED_EVERY),
            Err(why) => return Err(format!("{name}: {why}")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_every_letter_that_means_something_in_one_escaped() {
        for (path, address) in [
            ("/home/alex/sdk/1.1/index.html", "file:///home/alex/sdk/1.1/index.html"),
            ("/a b/50%/#1?/é.html", "file:///a%20b/50%25/%231%3F/%C3%A9.html"),
            ("/c:/back\\slash", "file:///c%3A/back%5Cslash"),
        ] {
            assert_eq!(address_of(path.as_bytes(), false), address);
        }
    }

    #[test]
    fn a_path_of_windows_keeps_its_drive_or_its_server() {
        for (path, address) in [
            (r"C:\Users\A b\docs\index.html", "file:///C:/Users/A%20b/docs/index.html"),
            (r"\\?\C:\docs\index.html", "file:///C:/docs/index.html"),
            (r"\\server\share\index.html", "file://server/share/index.html"),
            (r"\\?\UNC\server\share\a.html", "file://server/share/a.html"),
            (r"C:\a&b\%PATH%\x.html", "file:///C:/a%26b/%25PATH%25/x.html"),
        ] {
            assert_eq!(address_of(path.as_bytes(), true), address);
        }
    }

    #[test]
    fn a_program_that_opens_nothing_is_told_from_one_that_runs_on() {
        let none = run(Command::new("dukovo-no-such-program"), WAITED).unwrap_err();
        assert!(none.starts_with("dukovo-no-such-program: "), "{none}");
        // This test's own program ends badly when it is asked for nonsense.
        let me = || Command::new(std::env::current_exe().unwrap());
        let mut fails = me();
        fails.arg("--no-such-option");
        assert!(run(fails, Duration::from_secs(60)).unwrap_err().contains(" ended with "));
        let mut lists = me();
        lists.args(["--list", "no_such_test"]);
        run(lists, Duration::from_secs(60)).unwrap();
        let mut runs_on = me();
        runs_on.args(["--ignored", "--exact", "docs::open::tests::runs_on"]);
        let began = Instant::now();
        run(runs_on, Duration::from_millis(100)).unwrap();
        assert!(began.elapsed() < Duration::from_secs(2), "it is not waited for");
    }

    #[test]
    #[ignore = "what the test of a program that runs on starts"]
    fn runs_on() {
        std::thread::sleep(Duration::from_secs(3));
    }
}
