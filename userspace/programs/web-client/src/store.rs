// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Answers kept on the disk, so that a server is asked only whether they
//! still hold, and so that there is something to show without a network.
//!
//! Each answer is one file in a folder of the app's, which nobody else can
//! read. Its name is two digests, of the account and of what was asked, so
//! the folder's listing tells neither, and one account's answers can be
//! forgotten together. What was asked is the address with all headers that
//! are no secret, so no answer is given for a question that the server might
//! have answered otherwise (`Vary`); the secrets are the account's. A file
//! begins with a line of JSON (what the answer was, with the digest of its
//! body) and ends with the body. Headers that hold secrets are left out, and
//! an answer that the server marks `no-store` is not kept.
//!
//! A file's time is when the server last said that it holds, and the oldest go
//! first when the folder is full. A file that is not whole, or was changed, is
//! removed as if it had never been there.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use bytes::Bytes;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::headers::{is_secret, only};
use crate::limits::{HEAD, HEADERS};

/// What a file of a kept answer begins with, and its version.
const MARK: &str = "web-client-answer 1 ";

/// The headers whose change is written to the disk. The others, such as how
/// many requests are left, differ each time and say nothing of the answer.
const TELLING: [&str; 5] = ["cache-control", "etag", "last-modified", "link", "vary"];

/// An answer takes no more than this part of the store, so that one large one
/// does not push out all the others.
const MOST_OF_THE_STORE: u64 = 4;

/// Answers kept in a folder, for [`ClientBuilder::store`](crate::ClientBuilder::store).
///
/// An app gives a folder in [`app::cache_folder()`](dukui::app::cache_folder),
/// which the system empties when the disk is full.
#[derive(Clone, Debug)]
pub struct Store {
    folder: Arc<Path>,
    most: u64,
}

impl Store {
    /// A store in `folder`, which is made when the first answer is kept and
    /// then holds `most` bytes at most.
    pub fn new(folder: impl Into<PathBuf>, most: u64) -> Store {
        Store { folder: folder.into().into(), most }
    }

    /// Removes what is kept of `account`, as when the person signs out.
    ///
    /// # Errors
    ///
    /// When a file cannot be removed.
    pub async fn forget(&self, account: &str) -> io::Result<()> {
        let (folder, begin) = (Arc::clone(&self.folder), digest(&[account]));
        off_the_loop(move || {
            let of_it = |path: &PathBuf| {
                let name = path.file_name().and_then(|name| name.to_str());
                name.is_some_and(|name| name.starts_with(&begin))
            };
            let its = files(&folder)?.into_iter().map(|(path, _)| path).filter(of_it);
            // One that cannot be removed keeps none of the others.
            its.map(|path| remove(&path)).fold(Ok(()), io::Result::and)
        })
        .await
    }

    /// The name of the answer to a request for `address` by `account` with
    /// `headers`.
    pub(crate) fn key(&self, account: Option<&str>, address: &str, headers: &HeaderMap) -> Key {
        // No account is none that could be called so.
        let account = account.map_or_else(|| digest(&[""; 0]), |account| digest(&[account]));
        let told = headers.iter().filter(|(_, value)| !value.is_sensitive());
        let mut told: Vec<_> = told.map(|(name, v)| (name.as_str(), v.as_bytes())).collect();
        told.sort_unstable();
        let told = told.iter().flat_map(|(name, value)| [name.as_bytes(), value]);
        let asked: Vec<&[u8]> = std::iter::once(address.as_bytes()).chain(told).collect();
        Key(self.folder.join(format!("{account}-{}", digest(&asked))))
    }

    /// The answer that is kept as `key`.
    pub(crate) async fn read(&self, key: &Key) -> Option<KeptAnswer> {
        let (path, most) = (key.0.clone(), self.most);
        off_the_loop(move || {
            let found = read(&path, most);
            if found.is_err() {
                let _ = remove(&path);
            }
            found
        })
        .await
        .ok()
    }

    /// Keeps an answer as `key`, which the server gave at `now`. That it
    /// cannot be kept is no matter: it is asked for again.
    pub(crate) async fn write(&self, key: &Key, headers: &HeaderMap, body: Bytes, now: SystemTime) {
        if !may_be_kept(headers) || body.len() as u64 > self.most / MOST_OF_THE_STORE {
            self.remove(key).await;
            return;
        }
        let (store, path) = (self.clone(), key.0.clone());
        let headers = headers.clone();
        let _ = off_the_loop(move || {
            store.make_folder()?;
            write(&path, &headers, &body, now)?;
            store.make_room()
        })
        .await;
    }

    /// Notes that what is kept as `key` still held at `now`.
    pub(crate) async fn still_holds(&self, key: &Key, now: SystemTime) {
        let path = key.0.clone();
        let _ =
            off_the_loop(move || File::options().write(true).open(path)?.set_modified(now)).await;
    }

    /// Keeps nothing as `key` any more.
    pub(crate) async fn remove(&self, key: &Key) {
        let path = key.0.clone();
        let _ = off_the_loop(move || remove(&path)).await;
    }

    fn make_folder(&self) -> io::Result<()> {
        let mut maker = fs::DirBuilder::new();
        maker.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
        maker.create(&self.folder)
    }

    /// Removes the oldest until the rest fits.
    fn make_room(&self) -> io::Result<()> {
        let mut all: Vec<(SystemTime, u64, PathBuf)> = files(&self.folder)?
            .into_iter()
            .filter_map(|(path, about)| Some((about.modified().ok()?, about.len(), path)))
            .collect();
        let mut size: u64 = all.iter().map(|(_, size, _)| size).sum();
        all.sort_unstable();
        for (_, its_size, path) in all {
            if size <= self.most {
                break;
            }
            remove(&path)?;
            size -= its_size;
        }
        Ok(())
    }
}

/// What an answer is kept as.
#[derive(Clone)]
pub(crate) struct Key(PathBuf);

/// An answer from the store.
pub(crate) struct KeptAnswer {
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
    /// When the server last said that it holds.
    pub(crate) checked: SystemTime,
}

/// What the first line of a file says of the answer.
#[derive(Serialize, Deserialize)]
struct About {
    headers: Vec<(String, String)>,
    sha256: String,
}

/// Runs `work` on a thread that may wait for the disk.
pub(crate) async fn off_the_loop<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
}

/// Removes the file `path`, which another thread or another process of the
/// app may just have done.
fn remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
        .or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

/// A digest of `parts`, in which no two lists of parts are alike.
fn digest(parts: &[impl AsRef<[u8]>]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        let part = part.as_ref();
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part);
    }
    // Half of it is enough that no two are alike, and keeps names short.
    hex(&digest.finalize()[..16])
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Whether the server lets an answer be kept, and can say later whether it
/// still holds.
fn may_be_kept(headers: &HeaderMap) -> bool {
    let can_be_checked = headers.contains_key("etag") || headers.contains_key("last-modified");
    let has = |name: &str, word: &str| {
        let values = headers.get_all(name).iter().filter_map(|value| value.to_str().ok());
        values.flat_map(|value| value.split(',')).any(|one| one.trim().eq_ignore_ascii_case(word))
    };
    // `Vary: *` says that it is for this one request alone.
    can_be_checked && !has("cache-control", "no-store") && !has("vary", "*")
}

/// The headers `kept`, with those that `newer`, a 304, has in their place. It
/// says how things are now: that a list has a next page says no body and no
/// `ETag` (RFC 9111, 3.2).
pub(crate) fn brought_up_to_date(kept: &HeaderMap, newer: &HeaderMap) -> HeaderMap {
    let about_it = |name: &HeaderName| {
        let name = name.as_str();
        // What describes the body is the kept one's.
        !name.starts_with("content-") && name != "transfer-encoding"
    };
    let mut headers = kept.clone();
    for name in newer.keys().filter(|name| about_it(name)) {
        headers.remove(name);
        for value in newer.get_all(name) {
            headers.append(name, value.clone());
        }
    }
    headers
}

/// Whether `newer` has another word for how `kept` is to be kept or gone on
/// with.
pub(crate) fn is_news(kept: &HeaderMap, newer: &HeaderMap) -> bool {
    TELLING.iter().any(|name| kept.get_all(*name) != newer.get_all(*name))
}

/// The files of answers in `folder`, and none if there is no folder.
fn files(folder: &Path) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        // One that another thread just removed is none.
        if let Ok(about) = entry.metadata()
            && about.is_file()
        {
            files.push((entry.path(), about));
        }
    }
    Ok(files)
}

/// The line that is in front of `body` in a file, without the headers that
/// hold secrets.
pub(crate) fn first_line(headers: &HeaderMap, body: &[u8]) -> io::Result<String> {
    let text = |(name, value): (&HeaderName, &HeaderValue)| {
        Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
    };
    let about = About {
        headers: headers
            .iter()
            .filter(|(name, _)| !is_secret(name.as_str()))
            .filter_map(text)
            .collect(),
        sha256: hex(&Sha256::digest(body)),
    };
    Ok(format!("{MARK}{}\n", serde_json::to_string(&about).map_err(io::Error::other)?))
}

fn write(path: &Path, headers: &HeaderMap, body: &[u8], now: SystemTime) -> io::Result<()> {
    let first_line = first_line(headers, body)?;
    // Two requests may write at once, and a reader sees one or the other.
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let unfinished = path.with_extension(format!("{}-{number}.new", std::process::id()));
    let written = new_file(&unfinished).and_then(|mut file| {
        file.write_all(first_line.as_bytes())?;
        file.write_all(body)?;
        file.set_modified(now)?;
        fs::rename(&unfinished, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&unfinished);
    }
    written
}

/// Makes a file that only the person can read.
pub(crate) fn new_file(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn read(path: &Path, most: u64) -> io::Result<KeptAnswer> {
    let file = File::open(path)?;
    let checked = file.metadata()?.modified()?;
    let mut all = Vec::new();
    // The first line has twice the headers' letters at most, in JSON.
    let limit = most.saturating_add(4 * HEAD as u64);
    file.take(limit).read_to_end(&mut all)?;
    let (headers, body) = parts(all)?;
    Ok(KeptAnswer { headers, body, checked })
}

/// The headers and the body in what a file holds.
pub(crate) fn parts(all: Vec<u8>) -> io::Result<(HeaderMap, Bytes)> {
    let broken = || io::Error::new(io::ErrorKind::InvalidData, "it is not as it was written");
    let end = all.iter().position(|&byte| byte == b'\n').ok_or_else(broken)?;
    let about = all[..end].strip_prefix(MARK.as_bytes()).ok_or_else(broken)?;
    let about: About = serde_json::from_slice(about).map_err(io::Error::other)?;
    let body = Bytes::from(all).slice(end + 1..);
    if hex(&Sha256::digest(&body)) != about.sha256 {
        return Err(broken());
    }
    // No answer was ever kept with more, and there is an end to what a map
    // of them takes.
    if about.headers.len() > HEADERS {
        return Err(broken());
    }
    let mut headers = HeaderMap::new();
    for (name, value) in about.headers {
        let name: HeaderName = name.parse().map_err(io::Error::other)?;
        headers.append(name, HeaderValue::from_str(&value).map_err(io::Error::other)?);
    }
    Ok((headers, body))
}

/// What a request has to say so that the server tells whether what is kept
/// still holds.
pub(crate) fn conditions(kept: &HeaderMap) -> Vec<(HeaderName, HeaderValue)> {
    let condition = |name: &'static str, of: &str| {
        let value = only(kept, of)?;
        Some((HeaderName::from_static(name), HeaderValue::from_str(value).ok()?))
    };
    [condition("if-none-match", "etag"), condition("if-modified-since", "last-modified")]
        .into_iter()
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests;
