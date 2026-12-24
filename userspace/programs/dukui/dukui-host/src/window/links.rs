// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening a link of the app's in the developer's own browser or mail
//! program.
//!
//! Only addresses of the web and of mail are opened: any other, a file's or
//! another program's own, could start something. The address is handed over
//! as one argument, and no shell reads it.

use std::io;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// How long an address is at most, in bytes: browsers take no longer ones
/// everywhere, and neither do command lines.
const ADDRESS_MOST: usize = 8192;

/// How soon the program that opens an address says that it could not. One
/// that ends later was the browser itself, which the person closed.
const FAILS_WITHIN: Duration = Duration::from_secs(10);

/// Why `address` is not opened, if it is not.
fn refusal(address: &str) -> Option<&'static str> {
    let (scheme, rest) = address.split_once(':').unwrap_or_default();
    let names = match scheme.to_ascii_lowercase().as_str() {
        "https" | "http" => rest.strip_prefix("//"),
        "mailto" => Some(rest),
        _ => None,
    };
    let plain = |letter: char| {
        !letter.is_control() && !letter.is_whitespace() && !"\"<>\\^`{|}".contains(letter)
    };
    if !names.is_some_and(|name| !name.is_empty() && !name.starts_with('/')) {
        Some("only links that begin with https:, http: or mailto: are opened")
    } else if address.len() > ADDRESS_MOST {
        Some("it is longer than browsers take")
    } else if !address.chars().all(plain) {
        Some("it holds characters that no address has")
    } else {
        None
    }
}

/// The program that opens an address on this system.
fn opener() -> Command {
    if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        Command::new("xdg-open")
    }
}

/// Opens `address`, or says why not: it is no link of the web or of mail, or
/// the system lacks the program that opens those.
pub(super) fn open(address: &str) -> io::Result<()> {
    if let Some(why) = refusal(address) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    let mut command = opener();
    command.arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound if name == "xdg-open" => io::Error::new(
            io::ErrorKind::NotFound,
            "links are opened with xdg-open, which is missing: install xdg-utils",
        ),
        _ => io::Error::new(error.kind(), format!("{name}: {error}")),
    })?;
    // It ends once the browser has the address, or with the browser.
    let begun = Instant::now();
    thread::Builder::new().name("link".into()).spawn(move || {
        let failed = child.wait().ok().filter(|ended| !ended.success());
        if let Some(ended) = failed.filter(|_| begun.elapsed() < FAILS_WITHIN) {
            eprintln!("A link was not opened: {name} failed ({ended}).");
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_of_the_web_and_of_mail_are_opened() {
        for address in [
            "https://dukovo.org/",
            "HTTP://dukovo.org/a?b=c&d=%20#e",
            "mailto:someone@dukovo.org?subject=Hello",
            "https://dukovo.org/ä",
        ] {
            assert_eq!(refusal(address), None, "{address}");
        }
    }

    #[test]
    fn nothing_else_is_opened() {
        for address in [
            "",
            "https:",
            "https://",
            "https:dukovo.org",
            "https:///etc/passwd",
            "mailto:",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ms-settings:display",
            "/etc/passwd",
            "--help",
            "dukovo.org",
            "https://dukovo.org/a b",
            "https://dukovo.org/\n",
            "https://dukovo.org/\"&calc",
        ] {
            let refused = open(address).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{address}");
        }
        let long = format!("https://dukovo.org/{}", "a".repeat(ADDRESS_MOST));
        assert_eq!(refusal(&long), Some("it is longer than browsers take"));
        let spaced = "https://dukovo.org/a b";
        assert_eq!(refusal(spaced), Some("it holds characters that no address has"));
    }
}
