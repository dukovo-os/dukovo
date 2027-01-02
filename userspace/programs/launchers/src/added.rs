// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Having bundled(8) keep a launcher that an app adds (ADR 1408), and
//! remove it. The window server does the first once the person agreed, and
//! tells the app of those that are gone; whatever the person removes one
//! with does the second. Each call waits for the answer, and is not for the
//! thread that draws.

use std::io;
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;

pub use crate::ask::SOCKET;
use crate::ask::{asked, done};
use crate::{Launcher, add_request, remove_request, told_request};

/// The most launchers that one app adds for a person.
pub const OF_APP_MAX: usize = 64;

/// The most that all apps of a person add: a list of launchers has room for
/// them and for what else is installed.
pub const OF_PERSON_MAX: usize = 128;

/// The most bytes of a picture: twice those of the pixels of the largest
/// that the window server takes.
pub const PICTURE_MAX: u64 = 512 * 1024;

/// The app of `all` that added `added`, if one did, as [`app_of`] has it.
#[must_use]
pub fn adder<'a>(
    all: impl Iterator<Item = &'a Launcher> + Clone,
    added: &Launcher,
) -> Option<&'a Launcher> {
    app_of(all, bundle_of(added).filter(|_| added.added)?)
}

/// The app of `all` that is the bundle `bundle`, by the launcher people know
/// it by: the first that its manifest declares and a menu lists, or any
/// other of it.
#[must_use]
pub fn app_of<'a>(
    all: impl Iterator<Item = &'a Launcher> + Clone,
    bundle: &str,
) -> Option<&'a Launcher> {
    let mut its = all.filter(|other| !other.added && bundle_of(other) == Some(bundle));
    its.clone().find(|other| other.listed).or_else(|| its.next())
}

fn bundle_of(launcher: &Launcher) -> Option<&str> {
    launcher.id.split_once('/').map(|(bundle, _)| bundle)
}

/// Has bundled at `socket`, which is [`SOCKET`] but in tests, keep the
/// launcher `id` for the person who asks, called `name` and with the words
/// `summary`. Its picture is the PNG that `picture` is open at.
///
/// # Errors
///
/// When bundled is not there, and why it does not keep it.
pub fn add(
    socket: &Path,
    id: &str,
    (name, summary): (&str, &str),
    picture: BorrowedFd<'_>,
) -> io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    done(asked(&stream, &add_request(id, name, summary), &[picture])?)
}

/// Has bundled at `socket` remove the launcher `id`, which an app of the
/// person's who asks added.
///
/// # Errors
///
/// As [`add`].
pub fn remove(socket: &Path, id: &str) -> io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    done(asked(&stream, &remove_request(id), &[])?)
}

/// Says to bundled at `socket` that the app knows that its launcher `id` is
/// gone, and needs to be told no more.
///
/// # Errors
///
/// As [`add`].
pub fn told(socket: &Path, id: &str) -> io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    done(asked(&stream, &told_request(id), &[])?)
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use super::*;
    use crate::ask::testing::bundled;

    #[test]
    fn a_launcher_is_kept_and_removed_or_bundled_says_why_not() {
        let id = "org.example.browser/maps";
        let picture = std::fs::File::open("/dev/null").unwrap();
        let (socket, heard) = bundled("add", b"ok added the launcher\n".to_vec());
        add(&socket, id, ("Maps", "maps.example.org"), picture.as_fd()).unwrap();
        let asked = "launcher-add\torg.example.browser/maps\tMaps\tmaps.example.org\n";
        assert_eq!(heard.join().unwrap(), asked);
        let (socket, heard) = bundled("remove", b"error it added no launcher maps\n".to_vec());
        let why = remove(&socket, id).unwrap_err();
        assert_eq!(why.to_string(), "it added no launcher maps");
        assert_eq!(heard.join().unwrap(), "launcher-remove\torg.example.browser/maps\n");
        let (socket, heard) = bundled("told", b"ok\n".to_vec());
        told(&socket, id).unwrap();
        assert_eq!(heard.join().unwrap(), "launcher-told\torg.example.browser/maps\n");
    }
}
