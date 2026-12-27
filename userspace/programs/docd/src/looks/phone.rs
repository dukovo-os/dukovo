// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures that a phone or a camera has of its photos.
//!
//! It made one of each photo as that was taken. A few kilobytes come over
//! the cable then in place of all the photo's megabytes, so a page of photos
//! shows at once, whatever the settings say of files that are away.

use std::fs::File;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use file_work::lines;
use file_work::phones::{Ask, Say};
use file_work::served::Folder;
use file_work::wire::Reader;
use sysapi::poll::wait_readable;

/// How long a phone may take for one, which it reads from its storage.
const PATIENCE: Duration = Duration::from_secs(10);

/// The picture that the phone has of its photo at `path`, as phone-files(8)
/// at `socket` hands it out. None if it has none, or `path` is on no phone.
pub fn small(socket: &Path, path: &str) -> Option<File> {
    let is_on_one = Path::new(path).starts_with(Folder::Phones.path());
    // One that cannot be asked cannot be read either, which is said then.
    is_on_one.then(|| ask(socket, path).ok().flatten()).flatten()
}

fn ask(socket: &Path, path: &str) -> io::Result<Option<File>> {
    let mut stream = UnixStream::connect(socket)?;
    lines::write(&mut stream, &Ask::Small(path.to_owned()))?;
    let mut reader = Reader::default();
    loop {
        if let Some(line) = reader.line()? {
            return match serde_json::from_slice(line)? {
                Say::Small(length) if length > 0 => Ok(reader.beside(1)?.pop().map(File::from)),
                _ => Ok(None),
            };
        }
        if !wait_readable(&stream, PATIENCE)? || !reader.receive(&stream)? {
            return Ok(None);
        }
    }
}
