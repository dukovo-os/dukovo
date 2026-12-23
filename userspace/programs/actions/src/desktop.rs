// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the desktop's actionsd listens: at `actions-0` beside the socket
//! that `WAYLAND_DISPLAY` names.
//!
//! A login with no desktop, such as one over SSH, has no such variable. The
//! person's screen sessions each keep their sockets in a folder that authd
//! made (ADR 1120), and only the person connects to theirs, so the newest
//! of those is the desktop to ask.

use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use actions::SOCKET;

/// Where authd keeps the screen sessions' sockets, a folder each, named by
/// the session's number.
const SCREENS: &str = "/system/live/authd/screens";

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
        None => newest(Path::new(SCREENS), sysapi::process::uid()).ok_or(NO_DESKTOP.into()),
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

/// A connection to the newest screen session under `screens` whose socket
/// is the account `uid`'s.
fn newest(screens: &Path, uid: u32) -> Option<UnixStream> {
    let mut sessions: Vec<u64> = std::fs::read_dir(screens)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    sessions.sort_unstable_by(|a, b| b.cmp(a));
    sessions.into_iter().find_map(|session| {
        let path = screens.join(session.to_string()).join(SOCKET);
        // Root reaches every socket, and is not every person.
        let theirs = std::fs::symlink_metadata(&path).is_ok_and(|socket| socket.uid() == uid);
        theirs.then(|| UnixStream::connect(&path).ok()).flatten()
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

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

    #[test]
    fn with_no_display_the_newest_desktop_of_the_person_s_is_asked() {
        let screens = std::env::temp_dir().join(format!("actions-screens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&screens);
        let listen = |session: &str| {
            std::fs::create_dir_all(screens.join(session)).unwrap();
            UnixListener::bind(screens.join(session).join(SOCKET)).unwrap()
        };
        let uid = sysapi::process::uid();
        assert!(newest(&screens, uid).is_none(), "no folder at all");
        let _older = listen("9");
        let newer = listen("10");
        drop(listen("11"));
        std::fs::create_dir_all(screens.join("notes")).unwrap();
        let connected = newest(&screens, uid).expect("a desktop");
        newer.set_nonblocking(true).unwrap();
        newer.accept().expect("the newest that answers");
        drop(connected);
        assert!(newest(&screens, uid + 1).is_none(), "another person's");
        std::fs::remove_dir_all(&screens).unwrap();
    }
}
