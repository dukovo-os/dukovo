// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop of a person who is signed in at the screen, for a program of
//! theirs that runs outside it.
//!
//! A login with no desktop, such as one over SSH, has no `WAYLAND_DISPLAY`.
//! authd(8) keeps the sockets of each screen session in a folder that it
//! made (ADR 1120), and only the person connects to theirs, so the newest
//! of those is the desktop meant.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::process;

/// Where the screen sessions' sockets are: a folder of root's, mode 0755,
/// for each session, named by its number.
pub const SCREENS: &str = "/system/live/authd/screens";

/// The name of the window server's socket in a session's folder.
pub const WINDOW_SERVER_SOCKET: &str = "wayland-0";

/// A connection to the socket `name` of the newest screen session of the
/// person this program runs as; none if they have no session whose socket
/// answers.
pub fn connect_newest(name: &str) -> Option<UnixStream> {
    newest(Path::new(SCREENS), name, process::uid())
}

/// A connection to the socket `name` of the newest session under `screens`
/// where that socket is the account `uid`'s and answers.
fn newest(screens: &Path, name: &str, uid: u32) -> Option<UnixStream> {
    let mut sessions: Vec<u64> = fs::read_dir(screens)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    sessions.sort_unstable_by(|a, b| b.cmp(a));
    sessions.into_iter().find_map(|session| {
        let path = screens.join(session.to_string()).join(name);
        // Root reaches every socket, and is not every person.
        let theirs = fs::symlink_metadata(&path).is_ok_and(|socket| socket.uid() == uid);
        theirs.then(|| UnixStream::connect(&path).ok()).flatten()
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn the_newest_desktop_of_the_person_s_that_answers_is_meant() {
        let screens = std::env::temp_dir().join(format!("sysapi-screens-{}", std::process::id()));
        // A run that was stopped may have left it.
        let _ = fs::remove_dir_all(&screens);
        let listen = |session: &str, name: &str| {
            fs::create_dir_all(screens.join(session)).unwrap();
            UnixListener::bind(screens.join(session).join(name)).unwrap()
        };
        let uid = process::uid();
        assert!(newest(&screens, WINDOW_SERVER_SOCKET, uid).is_none(), "no folder at all");
        let _older = listen("9", WINDOW_SERVER_SOCKET);
        let newer = listen("10", WINDOW_SERVER_SOCKET);
        drop(listen("11", WINDOW_SERVER_SOCKET));
        let _another = listen("12", "actions-0");
        fs::create_dir_all(screens.join("notes")).unwrap();
        let connected = newest(&screens, WINDOW_SERVER_SOCKET, uid).expect("a desktop");
        newer.set_nonblocking(true).unwrap();
        newer.accept().expect("the newest that answers");
        drop(connected);
        assert!(newest(&screens, WINDOW_SERVER_SOCKET, uid + 1).is_none(), "another person's");
        fs::remove_dir_all(&screens).unwrap();
    }
}
