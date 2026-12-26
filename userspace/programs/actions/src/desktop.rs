// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the desktop's actionsd listens: at `actions-0` beside the socket
//! that `WAYLAND_DISPLAY` names.
//!
//! A login with no desktop, such as one over SSH, has no such variable: the
//! newest desktop the person is signed in to is the one to ask.

use std::ffi::OsStr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use actions::SOCKET;
use sysapi::desktop::connect_newest;

/// What is said when there is nobody to ask.
const NO_DESKTOP: &str = "there is no desktop on which to ask you: sign in at the screen, or use \
                          the web console's own server (admin mcp(1))";

/// A connection to the actionsd of the person's desktop.
pub fn connect() -> Result<UnixStream, String> {
    let display = std::env::var_os("WAYLAND_DISPLAY");
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    match display.filter(|display| !display.is_empty()) {
        Some(display) => {
            let path = beside(&display, runtime.as_deref()).ok_or(NO_DESKTOP)?;
            UnixStream::connect(&path).map_err(|err| {
                format!("no service for AI clients answers at {}: {err}", path.display())
            })
        }
        None => connect_newest(SOCKET).ok_or(NO_DESKTOP.into()),
    }
}

/// actionsd's socket beside the window server's: `display` is
/// `WAYLAND_DISPLAY`, an absolute path or a name in `runtime`, which is
/// `XDG_RUNTIME_DIR`.
fn beside(display: &OsStr, runtime: Option<&OsStr>) -> Option<PathBuf> {
    let display = Path::new(display);
    let display =
        if display.is_absolute() { display.to_owned() } else { Path::new(runtime?).join(display) };
    display.is_absolute().then(|| display.with_file_name(SOCKET))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actionsd_s_socket_is_beside_the_window_server_s() {
        let at = |display: &str, runtime: Option<&str>| {
            beside(OsStr::new(display), runtime.map(OsStr::new))
        };
        let beside = Some(PathBuf::from("/run/u/actions-0"));
        assert_eq!(at("wayland-0", Some("/run/u")), beside);
        assert_eq!(at("/run/u/wayland-0", None), beside);
        assert_eq!(at("wayland-0", None), None);
        assert_eq!(at("wayland-0", Some("run")), None);
    }
}
