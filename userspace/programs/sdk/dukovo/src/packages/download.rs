// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Fetching one file of the index to the disk: hashed while it arrives,
//! gone on with where a cut left it, in this run or the next, and thrown
//! away if it is not what the index says.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

use app_build::{Context, Error, Result};
use sha2::{Digest, Sha256};

use crate::Env;
use crate::hash::hex;
use crate::say::size_in_words;
use tuf::Url;
use tuf::fetch;

/// How often in a row a fetch that brings nothing is tried again.
const TRIES: u32 = 4;

/// The wait before a new try.
const PAUSE: Duration = Duration::from_millis(500);

/// The bytes read at once.
const CHUNK: usize = 64 * 1024;

/// A file to fetch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wanted<'a> {
    pub url: &'a Url,
    pub length: u64,
    pub sha256: &'a str,
    /// What people call it, for a message.
    pub what: &'a str,
}

/// Fetches `wanted` into `file`, going on with what `file` holds of it.
/// `progress` hears how many bytes are there.
///
/// # Errors
///
/// If it cannot be fetched, the disk cannot be written, or what arrived is
/// not the file the index lists, which is then taken away.
pub(crate) fn fetch(wanted: &Wanted<'_>, file: &Path, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let on_disk = || format!("writing {}", file.display());
    let mut out = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file)
        .context(on_disk)?;
    let mut hash = Sha256::new();
    let mut have = hash_of(&mut out, &mut hash).context(on_disk)?;
    if have > wanted.length {
        (hash, have) = start_again(&mut out).context(on_disk)?;
    }
    let mut tries = 0;
    while have < wanted.length {
        let before = have;
        let cut = match fetch::open(wanted.url, have) {
            Ok(mut stream) => {
                if stream.start != have {
                    (hash, have) = start_again(&mut out).context(on_disk)?;
                }
                copy(&mut stream.reader, wanted, &mut out, &mut hash, &mut have, progress)?
            }
            Err(fetch::Error::NotFound) => {
                return Err(Error::new(format!("{} is not at {}", wanted.what, wanted.url)));
            }
            Err(why) => Some(why.to_string()),
        };
        if have < wanted.length {
            tries = if have > before { 0 } else { tries + 1 };
            if tries == TRIES {
                let why = cut.unwrap_or_else(|| "the server ended it early".into());
                return Err(Error::new(format!("fetching {} was cut: {why}", wanted.what))
                    .hint("What is here is kept: the same command goes on from there."));
            }
            std::thread::sleep(PAUSE);
        }
    }
    let found = hex(&hash.finalize());
    if found != wanted.sha256 {
        drop(out);
        std::fs::remove_file(file).context(|| format!("removing {}", file.display()))?;
        return Err(Error::new(format!(
            "{} is not what the index says, and was thrown away",
            wanted.what
        ))
        .hint("Try again. If a mirror serves it, bring the mirror up to date."));
    }
    // A file that is moved into its place from here on counts as whole, also
    // when the computer loses its power a moment later.
    out.sync_all().context(on_disk)
}

/// [`fetch`], showing how far it is.
///
/// # Errors
///
/// As for [`fetch`].
pub(crate) fn fetch_saying(env: &Env, wanted: &Wanted<'_>, file: &Path) -> Result<()> {
    let mut said = u64::MAX;
    let fetched = fetch(wanted, file, &mut |have| {
        let megabytes = have / 1_000_000;
        if megabytes != said {
            said = megabytes;
            let (have, length) = (size_in_words(have), size_in_words(wanted.length));
            env.say.progress(&format!("fetching {}  {have} of {length}", wanted.what));
        }
    });
    env.say.progress("");
    fetched
}

/// Hashes what `file` holds, and gives how much it is, leaving the position
/// at its end.
fn hash_of(file: &mut File, hash: &mut Sha256) -> std::io::Result<u64> {
    let mut chunk = vec![0; CHUNK];
    let mut length = 0;
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(length);
        }
        hash.update(&chunk[..read]);
        length += read as u64;
    }
}

fn start_again(file: &mut File) -> std::io::Result<(Sha256, u64)> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    Ok((Sha256::new(), 0))
}

/// Appends what `from` gives to `out`, until it ends or is cut: then why.
fn copy(
    from: &mut dyn Read,
    wanted: &Wanted<'_>,
    out: &mut File,
    hash: &mut Sha256,
    have: &mut u64,
    progress: &mut dyn FnMut(u64),
) -> Result<Option<String>> {
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match from.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(read) => read,
            Err(why) => return Ok(Some(why.to_string())),
        };
        // No server makes the file longer than the index says.
        let room = wanted.length - *have;
        if read as u64 > room {
            return Err(Error::new(format!("{} is longer than the index says it is", wanted.what)));
        }
        out.write_all(&chunk[..read]).context(|| format!("writing {}", wanted.what))?;
        hash.update(&chunk[..read]);
        *have += read as u64;
        progress(*have);
    }
}
