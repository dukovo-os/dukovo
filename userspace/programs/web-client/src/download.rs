// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An answer that goes into a file, and goes on where it was after a break.
//!
//! What came lies beside the file, in `NAME.part`, and `NAME.part-of` says of
//! which state of which address it is a part. The next try asks for the rest
//! of that state alone (`If-Range`), so that the two halves of two states are
//! never put together: a server whose file changed gives the whole. Without a
//! strong `ETag` or a date of last change there is nothing to tell the states
//! apart by, and each try begins anew. The file itself appears when it is
//! whole.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::answer::Incoming;
use crate::client::Client;
use crate::headers::only;
use crate::problem::Problem;
use crate::request::Request;
use crate::store::{hex, new_file, off_the_loop};

/// How much is gathered before it is written.
const BUFFER: usize = 256 * 1024;

impl Request {
    /// Puts the answer into the file `to`, in one of the app's own folders,
    /// which is whole when this is done and as it was if it fails. What came
    /// before a break is kept beside it, and the next call for the same
    /// address goes on from there, also after the app was ended.
    ///
    /// `progress` hears how many bytes are there, and how many there will be
    /// if the server says so. The answer may be as large as the request
    /// allows with [`at_most`](Request::at_most).
    ///
    /// # Errors
    ///
    /// As [`send`](Request::send), and when the file cannot be written or is
    /// being written by another download.
    pub async fn download(
        mut self,
        to: &Path,
        progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<(), Problem> {
        self.ask_to_go().await?;
        let client = self.client.clone();
        let _turn = Turn::take(&client, to)?;
        let address = self.url.clone()?;
        let mut part = Part::beside(to, address.as_str())?;
        // What is packed could not be gone on with in the middle.
        let request = self.header("accept-encoding", "identity");
        let mut number = 0;
        loop {
            match part.go_on(&request, &progress).await {
                Ok(()) => return part.keep_as(to).await,
                Err(problem) => {
                    // No try goes on with these, so they take no room.
                    if matches!(problem, Problem::TooLarge { .. } | Problem::Unreadable { .. }) {
                        part.remove()?;
                    }
                    request.before_again(problem, &mut number).await?;
                }
            }
        }
    }
}

/// That no other download of the app writes the same file.
struct Turn<'c> {
    taken: &'c Mutex<HashSet<PathBuf>>,
    to: PathBuf,
}

impl<'c> Turn<'c> {
    fn take(client: &'c Client, to: &Path) -> Result<Turn<'c>, Problem> {
        let taken = &client.shared.downloads;
        if !taken.lock().unwrap_or_else(PoisonError::into_inner).insert(to.to_owned()) {
            let busy = "another download writes this file";
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, busy).into());
        }
        Ok(Turn { taken, to: to.to_owned() })
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.to);
    }
}

/// Of what the bytes in `NAME.part` are a part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PartOf {
    /// A digest of the address, which may hold what nobody is to read.
    address: String,
    /// The server's word for the state of what is there.
    state: String,
}

/// What came so far.
struct Part {
    bytes: PathBuf,
    about: PathBuf,
    address: String,
}

impl Part {
    fn beside(to: &Path, address: &str) -> Result<Part, Problem> {
        let name = to.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "the download's file has no name")
        })?;
        let beside = |ending: &str| {
            let mut name = OsString::from(name);
            name.push(ending);
            to.with_file_name(name)
        };
        let digest = Sha256::digest(address);
        Ok(Part { bytes: beside(".part"), about: beside(".part-of"), address: hex(&digest) })
    }

    /// How many bytes are there of this address, and the server's word for
    /// their state.
    async fn so_far(&self) -> Option<(u64, String)> {
        let (bytes, about, address) =
            (self.bytes.clone(), self.about.clone(), self.address.clone());
        off_the_loop(move || {
            let of: PartOf = serde_json::from_slice(&fs::read(about)?).map_err(io::Error::other)?;
            Ok((of.address == address).then_some((fs::metadata(bytes)?.len(), of.state)))
        })
        .await
        .ok()
        .flatten()
        .filter(|(size, _)| *size > 0)
    }

    /// Asks for what is missing and writes it.
    async fn go_on(
        &mut self,
        request: &Request,
        progress: &(impl Fn(u64, Option<u64>) + Sync),
    ) -> Result<(), Problem> {
        let so_far = self.so_far().await.filter(|(size, _)| *size < request.most);
        let Some((there, state)) = so_far else { return self.begin(request, progress).await };
        let condition = HeaderValue::from_str(&state).ok();
        let Some(condition) = condition else { return self.begin(request, progress).await };
        let range = HeaderValue::from_str(&format!("bytes={there}-"))
            .map_err(|_| Problem::Unsendable { what: "a range".to_owned() })?;
        let more = [
            (HeaderName::from_static("range"), range),
            (HeaderName::from_static("if-range"), condition),
        ];
        match request.once(&more).await {
            Ok(incoming) if incoming.status() == 206 => {
                // Not every server that knows of parts knows of the condition.
                let is_another = self::state(incoming.headers()).is_some_and(|now| now != state);
                if begins_at(incoming.headers()) != Some(there) || is_another {
                    return self.begin(request, progress).await;
                }
                // At the place and not at the end: a try that was canceled
                // may still be writing its last piece, which is the same one.
                let mut file = File::options().write(true).open(&self.bytes)?;
                file.seek(SeekFrom::Start(there))?;
                fill(file, there, incoming, request.most, progress).await
            }
            // It is another state, which came as a whole.
            Ok(incoming) => self.fill_anew(incoming, request.most, progress).await,
            // The server has less than is there: another state as well.
            Err(Problem::Refused { status: 416, .. }) => self.begin(request, progress).await,
            Err(problem) => Err(problem),
        }
    }

    /// Asks for the whole and writes it.
    async fn begin(
        &self,
        request: &Request,
        progress: &(impl Fn(u64, Option<u64>) + Sync),
    ) -> Result<(), Problem> {
        let incoming = request.once(&[]).await?;
        self.fill_anew(incoming, request.most, progress).await
    }

    async fn fill_anew(
        &self,
        incoming: Incoming,
        most: u64,
        progress: &(impl Fn(u64, Option<u64>) + Sync),
    ) -> Result<(), Problem> {
        self.remove()?;
        let file = new_file(&self.bytes)?;
        if let Some(state) = state(incoming.headers()) {
            let of = PartOf { address: self.address.clone(), state };
            new_file(&self.about)?
                .write_all(&serde_json::to_vec(&of).map_err(io::Error::other)?)?;
        }
        fill(file, 0, incoming, most, progress).await
    }

    fn remove(&self) -> io::Result<()> {
        for path in [&self.about, &self.bytes] {
            match fs::remove_file(path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Puts the whole file in its place.
    async fn keep_as(self, to: &Path) -> Result<(), Problem> {
        let to = to.to_owned();
        Ok(off_the_loop(move || {
            File::open(&self.bytes)?.sync_all()?;
            fs::rename(&self.bytes, to)?;
            self.remove()
        })
        .await?)
    }
}

/// Writes what comes behind the `there` bytes that `file` has.
async fn fill(
    file: File,
    there: u64,
    mut incoming: Incoming,
    most: u64,
    progress: &(impl Fn(u64, Option<u64>) + Sync),
) -> Result<(), Problem> {
    if incoming.is_packed() {
        let what = "it is packed though that was not asked for".to_owned();
        return Err(Problem::Unreadable { host: incoming.host().to_owned(), what });
    }
    let whole = incoming.size().map(|size| there.saturating_add(size));
    let too_large = Problem::TooLarge { host: incoming.host().to_owned(), most };
    if whole.is_some_and(|whole| whole > most) {
        return Err(too_large);
    }
    let mut file = file;
    let mut gathered = Vec::with_capacity(BUFFER);
    loop {
        let piece = incoming.piece().await;
        if let Ok(Some(piece)) = &piece {
            gathered.extend_from_slice(piece);
            if there + incoming.got() > most {
                return Err(too_large);
            }
            progress(there + incoming.got(), whole);
            if gathered.len() < BUFFER {
                continue;
            }
        }
        // At a break too, so that the next try goes on behind it.
        let bytes = std::mem::replace(&mut gathered, Vec::with_capacity(BUFFER));
        file = off_the_loop(move || file.write_all(&bytes).map(|()| file)).await?;
        if piece?.is_none() {
            return Ok(());
        }
    }
}

/// The server's word for the state of what it has at an address: a strong
/// `ETag`, or else the date of its last change (RFC 9110, 13.1.5).
fn state(headers: &HeaderMap) -> Option<String> {
    let strong = only(headers, "etag").filter(|tag| tag.starts_with('"'));
    strong.or_else(|| only(headers, "last-modified")).map(str::to_owned)
}

/// The byte that a part begins at: 10 for `Content-Range: bytes 10-19/20`.
fn begins_at(headers: &HeaderMap) -> Option<u64> {
    let range = only(headers, "content-range")?.strip_prefix("bytes ")?;
    range.split_once('-')?.0.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(all: &[(&'static str, &'static str)]) -> HeaderMap {
        let pairs = all
            .iter()
            .map(|(name, value)| (HeaderName::from_static(name), HeaderValue::from_static(value)));
        pairs.collect()
    }

    #[test]
    fn a_state_is_told_by_a_strong_tag_or_a_date() {
        let date = ("last-modified", "Thu, 31 Dec 2026 12:01:00 GMT");
        assert_eq!(state(&headers(&[("etag", "\"1\""), date])).as_deref(), Some("\"1\""));
        assert_eq!(state(&headers(&[("etag", "W/\"1\""), date])).as_deref(), Some(date.1));
        assert_eq!(state(&headers(&[("etag", "W/\"1\"")])), None);
        assert_eq!(state(&headers(&[])), None);
    }

    #[test]
    fn a_part_says_where_it_begins() {
        let begins = |value| begins_at(&headers(&[("content-range", value)]));
        assert_eq!(begins("bytes 10-19/20"), Some(10));
        assert_eq!(begins("bytes 0-0/*"), Some(0));
        for value in ["bytes */20", "items 10-19/20", "bytes", "bytes -1-2/3", ""] {
            assert_eq!(begins(value), None, "{value}");
        }
    }
}
