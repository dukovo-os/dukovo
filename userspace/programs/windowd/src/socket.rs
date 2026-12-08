// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where programs find the desktop: its sockets.
//!
//! A program connects to the socket WAYLAND_DISPLAY names in the folder
//! XDG_RUNTIME_DIR names. The desktop listens at `wayland-0` there, or
//! at the first of `wayland-1` and so on that no other desktop of the
//! person listens at. The folder is the person's alone: the one
//! XDG_RUNTIME_DIR names if the environment has one, and otherwise
//! `/tmp/runtime-N` for the person of number N, which is made. Whoever
//! can open the folder can draw windows and read the keys they get, so
//! a folder that others can open is not used.
//!
//! Beside the desktop's socket lies the one the runners of bundles'
//! programs bring their apps' sockets to (`crate::apps`): `wayland-0.apps`
//! beside `wayland-0`.
//!
//! `desktop` makes both sockets and keeps them for as long as the
//! desktop lasts ([`Sockets`]), and the window server it starts hears
//! on them ([`Listening`]): a server that is started again finds the
//! programs that connected meanwhile waiting there (ADR 0847).

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use crate::apps::Apps;

/// How many names are tried.
const NAMES: u32 = 32;

/// Where a desktop's sockets lie, which is what the programs'
/// environment says to find it. The sockets are taken away with it.
#[derive(Debug)]
pub struct Place {
    /// XDG_RUNTIME_DIR.
    pub folder: PathBuf,
    /// WAYLAND_DISPLAY.
    pub name: String,
}

/// A desktop's sockets, as `desktop` makes them.
#[derive(Debug)]
pub struct Sockets {
    /// The desktop's socket.
    pub listener: UnixListener,
    /// The runners' socket.
    pub runners: UnixListener,
    /// Where they lie.
    pub place: Place,
}

/// The sockets as the window server hears on them.
#[derive(Debug)]
pub struct Listening {
    /// The desktop's socket.
    pub listener: UnixListener,
    /// The runners' socket, and the apps' sockets they brought.
    pub apps: Apps,
}

/// The person's folder for the sockets of what they run: `named`, which
/// is what the environment's XDG_RUNTIME_DIR says, or one made for the
/// person of number `uid`.
fn folder(named: Option<PathBuf>, uid: u32) -> io::Result<PathBuf> {
    let folder = match named.filter(|named| named.is_absolute()) {
        Some(named) => named,
        None => {
            let own = PathBuf::from(format!("/tmp/runtime-{uid}"));
            match DirBuilder::new().mode(0o700).create(&own) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
                _ => own,
            }
        }
    };
    // Not through a link another person may have put in its place.
    let found = fs::symlink_metadata(&folder)?;
    if !found.is_dir() || found.uid() != uid || found.mode() & 0o077 != 0 {
        let why = format!("{} is not a folder of the person's alone", folder.display());
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, why));
    }
    Ok(folder)
}

/// Listens at the first free name in `folder`.
fn listen_in(folder: &Path) -> io::Result<(UnixListener, String)> {
    for number in 0..NAMES {
        let name = format!("wayland-{number}");
        let path = folder.join(&name);
        match UnixListener::bind(&path) {
            Ok(listener) => return Ok((listener, name)),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
            Err(error) => return Err(error),
        }
        if UnixStream::connect(&path).is_ok() {
            continue;
        }
        // Nothing listens there: a desktop that ended without tidying
        // up left it.
        fs::remove_file(&path)?;
        return Ok((UnixListener::bind(&path)?, name));
    }
    Err(io::Error::new(io::ErrorKind::AddrInUse, "every name for a desktop's socket is taken"))
}

/// Where the runners' socket of the desktop that listens at `name` in
/// `folder` lies.
fn runners_path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}{}", display::apps::SUFFIX))
}

/// Listens for runners beside the desktop's socket `name` in `folder`.
/// The name is this desktop's from the moment it listens there, so
/// what lies at the runners' path was left by a desktop that ended.
fn listen_for_runners(folder: &Path, name: &str) -> io::Result<UnixListener> {
    let path = runners_path(folder, name);
    match fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => UnixListener::bind(&path),
    }
}

impl Sockets {
    /// Makes the sockets for the programs of the person of number
    /// `uid`, whose environment names the folder `named`, if any, and
    /// for the runners of their bundles' programs.
    ///
    /// # Errors
    ///
    /// When the folder is not the person's alone or cannot be made, and
    /// what bind(2) fails with.
    pub fn start(named: Option<PathBuf>, uid: u32) -> io::Result<Sockets> {
        let folder = folder(named, uid)?;
        let (listener, name) = listen_in(&folder)?;
        // From here on the name is this desktop's, to take away.
        let place = Place { folder, name };
        let runners = listen_for_runners(&place.folder, &place.name)?;
        Ok(Sockets { listener, runners, place })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // A socket that stays is taken away by the next desktop.
        let _ = fs::remove_file(self.folder.join(&self.name));
        let _ = fs::remove_file(runners_path(&self.folder, &self.name));
    }
}

impl Listening {
    /// Hears on the desktop's socket and the runners' socket, which
    /// `desktop` made. Neither is waited on from here on.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn new(listener: UnixListener, runners: UnixListener) -> io::Result<Listening> {
        listener.set_nonblocking(true)?;
        Ok(Listening { listener, apps: Apps::new(runners)? })
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A folder of the test's own, which is gone with it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let path = std::env::temp_dir().join(format!("windowd-{name}-{}", std::process::id()));
            DirBuilder::new().mode(0o700).create(&path).unwrap();
            Scratch(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn uid() -> u32 {
        sysapi::process::euid()
    }

    #[test]
    fn a_second_desktop_listens_at_the_next_name_and_a_stale_socket_is_taken_over() {
        let scratch = Scratch::new("names");
        let first = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        assert_eq!((first.place.name.as_str(), &first.place.folder), ("wayland-0", &scratch.0));
        let second = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        assert_eq!(second.place.name, "wayland-1");
        // A desktop that ended tidies up, and one that was killed left
        // sockets nothing listens at.
        drop(first);
        assert!(!scratch.0.join("wayland-0").exists());
        drop(UnixListener::bind(scratch.0.join("wayland-0")).unwrap());
        assert!(scratch.0.join("wayland-0").exists());
        let third = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        assert_eq!(third.place.name, "wayland-0");
        assert!(UnixStream::connect(scratch.0.join("wayland-0")).is_ok());
    }

    #[test]
    fn each_desktop_listens_for_runners_beside_its_own_socket() {
        let scratch = Scratch::new("runners");
        let first = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        let second = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        assert!(UnixStream::connect(scratch.0.join("wayland-0.apps")).is_ok());
        assert!(UnixStream::connect(scratch.0.join("wayland-1.apps")).is_ok());
        drop((first, second));
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
        // What a desktop that was killed left is taken over with its
        // name.
        drop(UnixListener::bind(scratch.0.join("wayland-0")).unwrap());
        drop(UnixListener::bind(scratch.0.join("wayland-0.apps")).unwrap());
        let _third = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        assert!(UnixStream::connect(scratch.0.join("wayland-0.apps")).is_ok());
    }

    #[test]
    fn a_window_server_started_again_finds_the_programs_that_connected_meanwhile() {
        let scratch = Scratch::new("again");
        let sockets = Sockets::start(Some(scratch.0.clone()), uid()).unwrap();
        let again = |sockets: &Sockets| {
            let (listener, runners) = (sockets.listener.try_clone(), sockets.runners.try_clone());
            Listening::new(listener.unwrap(), runners.unwrap()).unwrap()
        };
        // The first server ends with nobody heard; a program connects
        // while none runs, and the next server finds it.
        let first = again(&sockets);
        assert!(first.listener.accept().is_err());
        drop(first);
        let program = UnixStream::connect(scratch.0.join("wayland-0")).unwrap();
        let second = again(&sockets);
        assert!(second.listener.accept().is_ok());
        assert!(second.listener.accept().is_err());
        // A server's end takes no socket away: the desktop's does.
        drop((second, program));
        assert!(scratch.0.join("wayland-0").exists());
        drop(sockets);
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_others_can_open_or_that_is_another_s_is_not_used() {
        let scratch = Scratch::new("open");
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o750)).unwrap();
        let refused = Sockets::start(Some(scratch.0.clone()), uid()).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        fs::set_permissions(&scratch.0, fs::Permissions::from_mode(0o700)).unwrap();
        let refused = Sockets::start(Some(scratch.0.clone()), uid() + 1).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        // A link to a folder is not the folder.
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(&scratch.0, &link).unwrap();
        let refused = Sockets::start(Some(link), uid()).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
    }
}
