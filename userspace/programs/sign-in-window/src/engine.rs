// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The web engine that this program runs for itself, in a sandbox, as the
//! runner of an app does for the app (ADR 1405): bundle(1) waits at a socket
//! and starts the engine when the first page is asked for. It ends when this
//! program does, however that comes, as the connection to it closes then.

use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// The program that runs bundles.
const BUNDLE: &str = "/system/commands/bundle";

/// Where in the home folder the store is that the sign-ins share.
const STORE: &str = ".local/share/sign-in/web";

/// The engine, which ends with this.
pub(crate) struct Engine {
    /// Holding it is what keeps the engine.
    connection: Option<UnixStream>,
    waits: Child,
    folder: PathBuf,
}

impl Engine {
    /// Has an engine wait for the pages of this program, whose ID is `id`,
    /// with its store in the folder `home`.
    ///
    /// # Errors
    ///
    /// Why it does not: a folder cannot be made, or bundle(1) not started.
    pub(crate) fn start(id: &str, home: &str) -> io::Result<Engine> {
        let store = Path::new(home).join(STORE);
        DirBuilder::new().recursive(true).mode(0o700).create(&store)?;
        let store = File::open(&store)?;
        let tmp = format!("/tmp/.app-{id}.web");
        let folder = PathBuf::from(format!("{tmp}-{}", std::process::id()));
        own_folder(&folder)?;
        let socket = folder.join("engine");
        // One that a program of the same number left.
        let _ = fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        let (connection, its) = UnixStream::pair()?;
        let mut command = Command::new(BUNDLE);
        // Those who sign people in are on the internet, and a company's own
        // may be in its network.
        command.args(["run-web", id, &tmp, "--outbound", "--local"]);
        command.process_group(0).stdin(OwnedFd::from(its)).stdout(Stdio::null());
        let waits = command.spawn()?;
        let engine = Engine { connection: Some(connection), waits, folder };
        if let Some(connection) = &engine.connection {
            sysapi::net::send_with_fds(connection, b"x", &[listener.as_fd(), store.as_fd()])?;
        }
        dukui::shell::web_engine_at(socket);
        Ok(engine)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        drop(self.connection.take());
        // What the sites keep is written by then.
        let _ = self.waits.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Makes the folder at `path`, which nobody else may look into, or takes the
/// one that is there if it is this person's.
fn own_folder(path: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Err(why) if why.kind() != io::ErrorKind::AlreadyExists => return Err(why),
        _ => {}
    }
    let found = fs::symlink_metadata(path)?;
    if found.is_dir() && found.uid() == sysapi::process::uid() && found.mode() & 0o077 == 0 {
        return Ok(());
    }
    Err(io::Error::other(format!("{} is not a folder of yours alone", path.display())))
}
