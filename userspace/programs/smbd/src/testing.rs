// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! smbd for the tests of its own and of smb(1), the client (feature
//! `testing`): the listener's sign-in of the account alice, with authd's
//! NTLMv2 check done here, then the worker serving the share `Docs`, a
//! folder, as the user the tests run as, on a port of the loopback.

use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;

use manifest::shares::{Share, Shares};

use crate::listener::{Finish, SignIn, Step};
use crate::wire;
use crate::worker::Worker;

/// alice's sharing password.
pub const PASSWORD: &str = "correct horse battery staple";

/// Serves `folder` as `Docs` to the loopback, on a port of its own: its
/// address. Each connection is served by a thread, for as long as the
/// tests run.
///
/// # Errors
///
/// What binding the port failed with.
pub fn serve(folder: &Path) -> io::Result<SocketAddr> {
    let socket = TcpListener::bind("127.0.0.1:0")?;
    let addr = socket.local_addr()?;
    let folder: PathBuf = folder.into();
    thread::spawn(move || {
        for stream in socket.incoming().flatten() {
            let folder = folder.clone();
            // A connection that fails is the client's to hear of.
            thread::spawn(move || connection(&stream, &folder));
        }
    });
    Ok(addr)
}

/// Serves one connection as smbd would, with `Docs` at `folder`.
///
/// # Errors
///
/// What reading or answering the client failed with.
pub(crate) fn connection(stream: &TcpStream, folder: &Path) -> io::Result<()> {
    let hash = accounts::ntlm::nt_hash(PASSWORD.as_bytes())
        .ok_or_else(|| io::Error::other("a password without a hash"))?;
    let challenges = vec![[2; 8], [3; 8], [4; 8]];
    let mut sign_in = SignIn::new("127.0.0.1".into(), [7; 16], "testbox", [1; 32], 42, challenges);
    loop {
        let Some(frame) = wire::read_frame_max(&mut &*stream, 64 * 1024)? else { return Ok(()) };
        let pending = match sign_in.frame(&frame) {
            Step::Answer(response) if response.is_empty() => continue,
            Step::Answer(response) => {
                wire::write_frame(&mut &*stream, &response)?;
                continue;
            }
            Step::End(response, _) => {
                if let Some(response) = response {
                    wire::write_frame(&mut &*stream, &response)?;
                }
                return Ok(());
            }
            Step::Check(pending) => pending,
        };
        let [negotiate, challenge, authenticate] = &pending.messages;
        let answer = accounts::ntlm::check(&hash, negotiate, challenge, authenticate)
            .map(|key| ("alice".to_string(), key))
            .map_err(|why| why.to_string());
        match sign_in.finish(&pending, answer) {
            Finish::Again(response) => wire::write_frame(&mut &*stream, &response)?,
            Finish::End(response, _) => return wire::write_frame(&mut &*stream, &response),
            Finish::Accepted(handoff, response) => {
                let mut worker = Worker::new(*handoff);
                worker.catalog.shares = Shares {
                    shares: vec![Share {
                        name: "Docs".into(),
                        folder: folder.to_string_lossy().into_owned(),
                        comment: "documents".into(),
                        read_only: false,
                        smb: true,
                        nfs: Vec::new(),
                        nfs_sec: Vec::new(),
                    }],
                };
                wire::write_frame(&mut &*stream, &response)?;
                return worker.serve(stream);
            }
        }
    }
}
