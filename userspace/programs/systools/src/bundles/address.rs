// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle install https://…/APP.dkv`: a bundle from its publisher's own
//! page (ADR 1248), which this person's program fetches and hands to
//! bundled as it does a file of theirs.
//!
//! It comes over TLS alone. The key that signed it is most often new to
//! this computer, so the address the person typed is all that says whose
//! it is, and on the way only TLS holds that. Once the app is installed,
//! its key does, wherever its updates come from.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tuf::Url;

use super::EXTENSION;
use crate::util::{self, Fail, fail};

/// The longest file that is fetched, so that an address which never ends
/// does not fill the disk: twice what the folder of an app may have.
const FILE_MOST: u64 = 16 << 30;

/// Whether `install`'s operand `what` is an address, not a file or a word.
pub fn is_one(what: &str) -> bool {
    what.contains("://")
}

/// Fetches the bundle at `address` into a file of no name, which is gone
/// once it is closed.
///
/// # Errors
///
/// If the address is not one of a bundle's file over https, or the file
/// cannot be fetched whole or kept.
pub fn fetch(address: &str) -> Result<File, Fail> {
    let url = checked(address).map_err(|why| fail(format!("{address}: {why}")))?;
    let mut body = tuf::http::get_https(&url).map_err(|why| fail(format!("{address}: {why}")))?;
    println!("fetching {address}");
    keep(&mut body, &folder(), FILE_MOST).map_err(|why| util::failed(&address, why))
}

/// `address`, if a bundle may be installed from it.
fn checked(address: &str) -> Result<Url, String> {
    let url = Url::parse(address).map_err(|_| "this is not a whole address")?;
    if url.scheme() != "https" {
        return Err("only an address that begins with https:// says who sends what it has: fetch \
                    the file yourself, and install that"
            .into());
    }
    if !url.path().ends_with(&format!(".{EXTENSION}")) {
        return Err(format!(
            "a bundle's file ends in .{EXTENSION}: the app's page has its address under \"Get it for \
             Dukovo\""
        ));
    }
    Ok(url)
}

/// Where a file that is being fetched is kept: on the disk the person's
/// own files are on, as a bundle may be larger than the memory /tmp is in.
fn folder() -> PathBuf {
    std::env::home_dir().filter(|home| home.is_dir()).unwrap_or_else(std::env::temp_dir)
}

/// All of `body`, at most `most` bytes, in a file in `folder` whose name is
/// gone at once.
fn keep(body: &mut dyn Read, folder: &Path, most: u64) -> io::Result<File> {
    let path =
        folder.join(format!(".bundle-{}-{}.{EXTENSION}", std::process::id(), util::now_ns()));
    let mut file =
        OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    fs::remove_file(&path)?;
    if io::copy(&mut body.take(most + 1), &mut file)? > most {
        let error = format!("it is longer than the {most} bytes that a bundle may have");
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, error));
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bundle_s_file_over_https_is_fetched() {
        assert!(is_one("https://alex.example.org/notes/notes.dkv"));
        assert!(!is_one("notes.dkv") && !is_one("./a:/notes.dkv") && !is_one("org.example.notes"));
        for good in [
            "https://alex.example.org/notes/notes.dkv",
            "https://github.com/alex/notes/releases/download/v1.0.0/notes-1.0.0.dkv?download=1",
        ] {
            assert_eq!(checked(good).unwrap().to_string(), good);
        }
        let why = |address: &str| checked(address).unwrap_err();
        assert!(why("http://alex.example.org/notes/notes.dkv").contains("begins with https://"));
        assert!(why("file:///home/alex/notes.dkv").contains("begins with https://"));
        assert!(why("https://alex.example.org/notes/").contains("ends in .dkv"));
        assert_eq!(why("https://"), "this is not a whole address");
    }

    #[test]
    fn what_was_fetched_has_no_name() {
        let folder = std::env::temp_dir().join(format!("bundle-address-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut file = keep(&mut &b"a bundle"[..], &folder, 8).unwrap();
        assert_eq!(io::read_to_string(&mut file).unwrap(), "a bundle");
        let longer = keep(&mut &b"a bundle"[..], &folder, 7).unwrap_err();
        assert!(longer.to_string().contains("longer than the 7 bytes"), "{longer}");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir(&folder).unwrap();
    }
}
