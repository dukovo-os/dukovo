// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop at sign-in (desktop(1), ADR 0850).
//!
//! A person may set their desktop to start whenever they sign in at a
//! console. The shell they sign in to starts it, once its sign-in files
//! are read and before its first prompt, by running `desktop
//! --signed-in`: that command knows whether the person set one, and
//! keeps the desktop until it ends. Then the prompt is there.
//!
//! The shell leaves the command out where it would do nothing: in a
//! shell that is not a console's first sign-in shell, and for a person
//! who has no desktop settings of their own. So a sign-in costs a
//! person who set nothing one look for a file.

use std::rc::Rc;

use crate::shell::Shell;

/// What starts the desktop for a person who set it to start.
const SIGNED_IN: &str = "/system/commands/desktop --signed-in";

/// The person's desktop settings, below their home folder
/// (windowd.json(5)).
const SETTINGS: &str = ".config/windowd.json";

/// What of a shell says whether it starts the desktop.
struct Start<'a> {
    /// Whether it is a sign-in shell.
    login: bool,
    /// `SHLVL`: 1 in the first shell of a session.
    level: Option<&'a str>,
    /// `XDG_VTNR`, which consoled sets to the console's number.
    console: Option<&'a str>,
    /// `HOME`.
    home: Option<&'a str>,
}

impl Start<'_> {
    /// The settings file to look for, if the shell is the first
    /// sign-in shell of a console's session.
    fn settings(&self) -> Option<String> {
        let first = self.login && self.level == Some("1");
        let at_console = self.console.is_some_and(|number| !number.is_empty());
        let home = self.home.filter(|home| !home.is_empty() && first && at_console)?;
        Some(format!("{}/{SETTINGS}", home.trim_end_matches('/')))
    }
}

/// Starts the desktop, and waits for its end, if `shell` is the first
/// sign-in shell on a console and its person has desktop settings.
pub fn at_sign_in(shell: &mut Shell) {
    let (level, console, home) = (shell.get("SHLVL"), shell.get("XDG_VTNR"), shell.get("HOME"));
    let start = Start {
        login: shell.login,
        level: level.as_deref(),
        console: console.as_deref(),
        home: home.as_deref(),
    };
    if start.settings().is_some_and(|file| std::path::Path::new(&file).exists()) {
        // What it says and how it ends are the person's to read, as
        // those of a command they typed.
        let _ = shell.run_text(SIGNED_IN, Rc::from("desktop"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGN_IN: Start<'static> =
        Start { login: true, level: Some("1"), console: Some("2"), home: Some("/home/alice/") };

    #[test]
    fn only_the_first_sign_in_shell_on_a_console_looks_for_the_settings() {
        assert_eq!(SIGN_IN.settings().as_deref(), Some("/home/alice/.config/windowd.json"));
        // A shell started in the session, a sign-in over the network
        // or on a serial port, and a person with no home folder.
        assert_eq!(Start { login: false, ..SIGN_IN }.settings(), None);
        assert_eq!(Start { level: Some("2"), ..SIGN_IN }.settings(), None);
        assert_eq!(Start { level: None, ..SIGN_IN }.settings(), None);
        assert_eq!(Start { console: None, ..SIGN_IN }.settings(), None);
        assert_eq!(Start { console: Some(""), ..SIGN_IN }.settings(), None);
        assert_eq!(Start { home: None, ..SIGN_IN }.settings(), None);
        assert_eq!(Start { home: Some(""), ..SIGN_IN }.settings(), None);
    }
}
