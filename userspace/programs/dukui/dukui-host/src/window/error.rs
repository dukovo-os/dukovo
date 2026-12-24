// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why no window could be shown, and what to do about it.

use std::fmt;
use std::io;

use winit::error::EventLoopError;

/// Why a stage was not shown, or no longer.
#[derive(Debug)]
#[non_exhaustive]
pub enum ShowError {
    /// The program runs where there is no desktop, as over SSH.
    NoDesktop,
    /// The system lacks these libraries, by their files' names, or some of
    /// them.
    Missing(Vec<&'static str>),
    /// The program showed a window before, which it can do once.
    Again,
    /// The system refused the window, with its reason.
    Window(String),
    /// The desktop went away while the window showed.
    Lost(String),
    /// The app's thread, or one the window needs, did not start.
    Thread(io::Error),
}

impl fmt::Display for ShowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShowError::NoDesktop => f.write_str(
                "There is no desktop to open a window on: neither WAYLAND_DISPLAY nor DISPLAY is \
                 set.",
            ),
            ShowError::Missing(names) => {
                let (first, last) = match names.split_last() {
                    Some((last, [])) => (String::new(), *last),
                    Some((last, rest)) => (format!("{} or ", rest.join(", ")), *last),
                    None => (String::new(), "one of them"),
                };
                write!(
                    f,
                    "A library that windows need is missing: {first}{last}. Install the package \
                     that has it."
                )
            }
            ShowError::Again => {
                f.write_str("The program has shown a window before, and shows one only.")
            }
            ShowError::Window(why) => write!(f, "The desktop opened no window: {why}."),
            ShowError::Lost(why) => write!(f, "The desktop no longer shows the window: {why}."),
            ShowError::Thread(error) => write!(f, "A thread did not start: {error}"),
        }
    }
}

impl std::error::Error for ShowError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ShowError::Thread(error) => Some(error),
            _ => None,
        }
    }
}

/// The words of an error of winit's, without the place in its source that
/// they begin with (`os error at src/linux/mod.rs:788: `).
pub(super) fn said(error: &impl fmt::Display) -> String {
    let words = error.to_string();
    let after_place = words
        .strip_prefix("os error at ")
        .and_then(|rest| rest.split_once(".rs:"))
        .and_then(|(_, rest)| rest.split_once(": "))
        .map(|(_, why)| why.to_owned());
    after_place.unwrap_or(words).trim_end_matches('.').to_owned()
}

/// Why the loop did not begin.
pub(super) fn beginning(error: &EventLoopError) -> ShowError {
    if matches!(error, EventLoopError::RecreationAttempt) {
        return ShowError::Again;
    }
    #[cfg(target_os = "linux")]
    if let Some(names) = desktop::missing(&format!("{error:?}")) {
        return ShowError::Missing(names);
    }
    ShowError::Window(said(error))
}

/// Refuses to begin where winit would panic, or say less.
#[cfg(target_os = "linux")]
pub(super) fn check() -> Result<(), ShowError> {
    let lacks = desktop::lacking(
        desktop::Kind::of(|name| std::env::var_os(name)).ok_or(ShowError::NoDesktop)?,
    );
    if lacks.is_empty() { Ok(()) } else { Err(ShowError::Missing(lacks)) }
}

/// macOS and Windows have what a window needs.
#[cfg(not(target_os = "linux"))]
pub(super) fn check() -> Result<(), ShowError> {
    Ok(())
}

#[cfg(target_os = "linux")]
mod desktop {
    use std::ffi::OsString;

    /// How a desktop on Linux is spoken to.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Wayland,
        X11,
    }

    impl Kind {
        /// The desktop there is, by the variables winit goes by, which
        /// `read` reads.
        pub fn of(read: impl Fn(&str) -> Option<OsString>) -> Option<Kind> {
            let set = |name| read(name).is_some_and(|value| !value.is_empty());
            if set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET") {
                Some(Kind::Wayland)
            } else {
                set("DISPLAY").then_some(Kind::X11)
            }
        }
    }

    /// The libraries of the keyboard that are missing: winit has no error
    /// for them.
    pub fn lacking(kind: Kind) -> Vec<&'static str> {
        let mut lacks = Vec::new();
        if xkbcommon_dl::xkbcommon_option().is_none() {
            lacks.push("libxkbcommon.so.0");
        }
        if kind == Kind::X11 && xkbcommon_dl::x11::xkbcommon_x11_option().is_none() {
            lacks.push("libxkbcommon-x11.so.0");
        }
        lacks
    }

    /// The libraries that an error of winit's, in its own words, says are
    /// missing: it names the kind of desktop, and not the file.
    pub fn missing(error: &str) -> Option<Vec<&'static str>> {
        let x11 = ["libX11.so.6", "libX11-xcb.so.1", "libXcursor.so.1", "libXi.so.6"];
        if error.contains("NoWaylandLib") {
            return Some(vec!["libwayland-client.so.0"]);
        }
        error.contains("LibraryOpenError").then(|| {
            let named = x11.iter().find(|name| error.contains(**name));
            named.map_or_else(|| x11.to_vec(), |name| vec![*name])
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_desktop_is_the_one_whose_variable_is_set_and_wayland_comes_first() {
            let kind = |set: &[(&str, &str)]| {
                Kind::of(|name| {
                    set.iter().find(|(known, _)| *known == name).map(|(_, value)| value.into())
                })
            };
            assert_eq!(kind(&[]), None);
            assert_eq!(kind(&[("WAYLAND_DISPLAY", ""), ("DISPLAY", "")]), None);
            assert_eq!(kind(&[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":0")]), Some(Kind::X11));
            let both = [("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")];
            assert_eq!(kind(&both), Some(Kind::Wayland));
            assert_eq!(kind(&[("WAYLAND_SOCKET", "5")]), Some(Kind::Wayland));
        }

        #[test]
        fn a_missing_library_is_named_as_closely_as_winit_does() {
            let error = "Os(OsError { error: XNotSupported(LibraryOpenError(OpenError { \
                         kind: Library, detail: \"libXi.so.6: cannot open shared object file\" })) })";
            assert_eq!(missing(error), Some(vec!["libXi.so.6"]));
            assert_eq!(missing("LibraryOpenError").unwrap().len(), 4);
            assert_eq!(missing("Connection(NoWaylandLib)"), Some(vec!["libwayland-client.so.0"]));
            assert_eq!(missing("XOpenDisplayFailed"), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_says_what_to_do() {
        assert_eq!(
            ShowError::NoDesktop.to_string(),
            "There is no desktop to open a window on: neither WAYLAND_DISPLAY nor DISPLAY is set."
        );
        assert_eq!(
            ShowError::Missing(vec!["libxkbcommon-x11.so.0"]).to_string(),
            "A library that windows need is missing: libxkbcommon-x11.so.0. Install the package \
             that has it."
        );
        let some = ShowError::Missing(vec!["a", "b", "c"]).to_string();
        assert!(some.contains("missing: a, b or c."), "{some}");
    }

    #[test]
    fn an_error_of_the_system_s_is_told_without_a_place_in_the_source() {
        let error = "os error at /registry/winit-0.30.13/src/linux/mod.rs:788: Failed to open: 5";
        assert_eq!(said(&error), "Failed to open: 5");
        let error = r"os error at C:\registry\winit\mod.rs:12: Access is denied.";
        assert_eq!(said(&error), "Access is denied", "the sentence around it ends itself");
        assert_eq!(said(&"Exit Failure: 1"), "Exit Failure: 1");
    }
}
