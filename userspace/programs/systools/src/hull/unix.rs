// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hull's and hull-monitor's Unix sockets, bound and connected to by paths
//! that may be longer than a socket's address.
//!
//! An address holds 107 bytes of a path, and a container's ID alone is 64,
//! so a state folder that is not at the top of the tree, as a service's
//! under `--root`, is past that. The socket is then named from its own
//! folder, which is the process's working folder for that one call: Dukovo
//! has no /proc/self/fd to name the folder by in a short address, as conmon
//! does on Linux. The working folder is the whole process's, so these are
//! for a program that has one thread, or whose others use no relative path:
//! hull connects before it starts the thread that passes signals on, and
//! the keeper and hull-monitor have one thread.

use std::fs::File;
use std::io;
use std::path::Path;

use socket2::{SockAddr, Socket};
use sysapi::fs::in_folder;

/// The longest path a Unix socket address holds, the zero byte included.
pub const SUN_PATH_MAX: usize = 108;

/// Binds `socket` to `path`.
///
/// # Errors
///
/// What bind(2) fails with, or opening the folder of a long path.
pub fn bind(socket: &Socket, path: &Path) -> io::Result<()> {
    at(path, |address| socket.bind(address))
}

/// Connects `socket` to the socket at `path`.
///
/// # Errors
///
/// What connect(2) fails with, or opening the folder of a long path.
pub fn connect(socket: &Socket, path: &Path) -> io::Result<()> {
    at(path, |address| socket.connect(address))
}

/// Runs `call` with the address of the socket at `path`: the path itself
/// when an address holds it, else the socket's name, from its folder.
fn at(path: &Path, call: impl FnOnce(&SockAddr) -> io::Result<()>) -> io::Result<()> {
    match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) if path.as_os_str().len() >= SUN_PATH_MAX => {
            let folder = File::open(folder)?;
            in_folder(&folder, || call(&SockAddr::unix(name)?))
        }
        _ => call(&SockAddr::unix(path)?),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use socket2::{Domain, Type};

    use super::*;

    /// A new folder whose path alone is more than an address holds, and the
    /// folder to remove after.
    pub fn long_folder(name: &str) -> (PathBuf, PathBuf) {
        let top = std::env::temp_dir().join(format!("hull-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let folder = top.join("a".repeat(60)).join("b".repeat(64));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(folder.as_os_str().len() > SUN_PATH_MAX);
        (folder, top)
    }

    fn a_socket() -> Socket {
        Socket::new(Domain::UNIX, Type::SEQPACKET, None).unwrap()
    }

    #[test]
    fn a_socket_past_an_address_is_bound_and_connected_to_from_its_folder() {
        let (folder, top) = long_folder("unix-long");
        let listener = a_socket();
        let path = folder.join("keeper");
        bind(&listener, &path).unwrap();
        listener.listen(1).unwrap();
        assert!(path.exists());
        connect(&a_socket(), &path).unwrap();
        std::fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn a_socket_that_is_not_there_is_told_apart_from_one_no_one_listens_on() {
        let (folder, top) = long_folder("unix-none");
        let path = folder.join("keeper");
        let refused = || connect(&a_socket(), &path).unwrap_err().kind();
        assert_eq!(refused(), io::ErrorKind::NotFound);
        bind(&a_socket(), &path).unwrap();
        assert_eq!(refused(), io::ErrorKind::ConnectionRefused);
        std::fs::remove_dir_all(top).unwrap();
    }
}
