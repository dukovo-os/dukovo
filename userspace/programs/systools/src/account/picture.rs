// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `user picture NAME FILE` and `user picture NAME --remove`: sets or
//! removes an account's picture (ADR 1127), the person's own or, for an
//! administrator, anyone's.
//!
//! The command opens FILE as the person who runs it, so that a picture
//! they may not read is never sent, and copies at most 512 KiB and one
//! byte into a memory file, which it sends to authd(8) with the request:
//! authd never opens a path a person names, and a file that is too long
//! shows as the one byte over. authd checks the kind and size.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use accounts::picture::MAX_BYTES;
use accounts::request::{Answer, Request};
use sysapi::memory::MemoryFile;

use super::{Accounts, done, operands_between};
use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail, usage};

/// `user picture NAME FILE` or `user picture NAME --remove`.
pub(super) fn picture(args: &mut Args) -> Result<i32, Fail> {
    let help = "user picture name file\n       user picture name --remove";
    let mut remove = false;
    let (operands, _) = operands_between(
        args,
        &format!("user picture needs an account and a file, or --remove\nUsage: {help}"),
        1,
        2,
        |_, arg| {
            let asked = matches!(arg, Arg::Long(l) if l == "remove");
            remove |= asked;
            Ok(asked)
        },
    )?;
    let name = &operands[0];
    match (remove, operands.get(1)) {
        (true, None) => {
            Accounts::read()?.user(name)?;
            let answer = send(name, true, None)?;
            done(answer, |_| println!("Removed the picture of {name}."))
        }
        (false, Some(path)) => {
            Accounts::read()?.user(name)?;
            let bytes = read_picture(path)?;
            let answer = send(name, false, Some(&bytes))?;
            done(answer, |_| println!("Set the picture of {name}."))
        }
        _ => Err(usage(format!("user picture takes a file or --remove, not both\nUsage: {help}"))),
    }
}

/// At most [`MAX_BYTES`] and one byte of `path`, read as the person who
/// runs the command.
fn read_picture(path: &str) -> Result<Vec<u8>, Fail> {
    let cannot =
        |err: io::Error| fail(format!("cannot read {path}: {}", util::strip_os_error(&err)));
    let file = File::open(path).map_err(cannot)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(cannot)?;
    Ok(bytes)
}

/// Asks authd to set `name`'s picture to `bytes`, or to remove it.
fn send(name: &str, remove: bool, bytes: Option<&[u8]>) -> Result<Answer, Fail> {
    let unreachable = |err: io::Error| {
        fail(format!("cannot ask authd at {}: {}", accounts::SOCKET, util::strip_os_error(&err)))
    };
    let request = Request::SetPicture { name: name.into(), remove };
    let stream = UnixStream::connect(accounts::SOCKET).map_err(unreachable)?;
    let sent = match bytes {
        Some(bytes) => {
            let memory = MemoryFile::new().and_then(MemoryFile::into_fd).map_err(unreachable)?;
            let mut file = File::from(memory);
            file.write_all(bytes).map_err(unreachable)?;
            sysapi::net::send_with_fds(&stream, &request.encode(), &[file.as_fd()])
        }
        None => (&stream).write_all(&request.encode()),
    };
    sent.and_then(|()| stream.shutdown(Shutdown::Write)).map_err(unreachable)?;
    let mut answer = String::new();
    (&stream).read_to_string(&mut answer).map_err(unreachable)?;
    Ok(Answer::decode(&answer))
}
