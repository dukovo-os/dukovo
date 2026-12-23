// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sending a folder: only what changed, by size and SHA-256.
//!
//! After each send a list beside the folder there, its name with [`LIST`]
//! behind it, names every file and folder sent. It is not in the folder,
//! since a bundle that runs from a folder may hold only what was signed. The
//! next send compares the folder here with it. Before
//! anything there is changed the list is written again with every name it
//! could then hold and no hashes, so that a send that was cut off sends
//! them all once more and still removes what is gone here. Only names a list
//! holds are ever removed there, never what something else put beside them.
//!
//! A new file goes beside its place, with [`NEW`] behind its name, and is
//! renamed over it, so a program that runs there keeps the whole file it
//! opened.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::hash::hex;
use crate::machine::sftp::{Failure, NO_SUCH_FILE, Sftp};

/// What the name of the list of what was sent ends in, behind the folder's.
pub const LIST: &str = ".dukovo-sent";
/// What a file that is on its way ends in.
const NEW: &str = ".dukovo-new";
/// The first line of the list, with its format's number.
const HEADING: &str = "dukovo-sent 1";

/// The most files and folders sent: a bundle of thousands is large already.
const ENTRIES_MAX: usize = 20_000;
/// How deep folders may go: bundles go three or four.
const DEPTH_MAX: usize = 32;
/// The longest path below the folder, well under Linux's 4096.
const PATH_MAX: usize = 1024;
/// The largest list read: [`ENTRIES_MAX`] lines of 200 bytes.
const LIST_MAX: u64 = 4 * 1024 * 1024;

/// What a name of the list is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A folder.
    Folder,
    /// A file, by its size and SHA-256.
    File { size: u64, hash: String },
    /// A name whose content is not known: a send was cut off.
    Unknown,
}

/// What a folder holds: each name below it, with `/` between its parts.
pub type Entries = BTreeMap<String, Entry>;

/// What `from` holds here.
///
/// # Errors
///
/// If it cannot be read, or holds a link, a name that cannot be sent, or
/// more than [`ENTRIES_MAX`] names.
pub fn scan(from: &Path) -> Result<Entries> {
    let mut entries = Entries::new();
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(from.to_path_buf(), String::new(), 0)];
    while let Some((folder, below, depth)) = pending.pop() {
        let reading = || format!("reading {}", folder.display());
        for found in std::fs::read_dir(&folder).context(reading)? {
            let found = found.context(reading)?;
            let path = found.path();
            let Some(name) = found.file_name().to_str().map(str::to_string) else {
                return Err(Error::new(format!("{} has a name that is no text", path.display())));
            };
            let name = if below.is_empty() { name } else { format!("{below}/{name}") };
            if !is_sendable(&name) {
                return Err(Error::new(format!("{} has a name that is not sent", path.display())));
            }
            let kind = found.file_type().context(reading)?;
            let entry = if kind.is_dir() {
                if depth + 1 >= DEPTH_MAX {
                    return Err(Error::new(format!("{} is too deep to send", path.display())));
                }
                pending.push((path, name.clone(), depth + 1));
                Entry::Folder
            } else if kind.is_file() {
                hash(&path)?
            } else {
                return Err(Error::new(format!(
                    "{} is a link or a special file, which is not sent",
                    path.display()
                )));
            };
            entries.insert(name, entry);
            if entries.len() > ENTRIES_MAX {
                return Err(Error::new(format!(
                    "{} holds more than {ENTRIES_MAX} files",
                    from.display()
                )));
            }
        }
    }
    Ok(entries)
}

/// Whether `name` may be a file's below the folder, here and there: a
/// relative path without `.`, `..` or control characters, which the list
/// holds a line for.
fn is_sendable(name: &str) -> bool {
    name.len() <= PATH_MAX
        && !name.chars().any(char::is_control)
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
        && !name.ends_with(NEW)
}

fn hash(path: &Path) -> Result<Entry> {
    let reading = || format!("reading {}", path.display());
    let mut file = File::open(path).context(reading)?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; 64 * 1024];
    let mut size = 0;
    loop {
        let count = file.read(&mut chunk).context(reading)?;
        if count == 0 {
            break;
        }
        hasher.update(&chunk[..count]);
        size += count as u64;
    }
    Ok(Entry::File { size, hash: hex(&hasher.finalize()) })
}

/// The list's text for `entries`.
#[must_use]
pub fn write_list(entries: &Entries) -> String {
    let mut text = format!("{HEADING}\n");
    for (name, entry) in entries {
        let (hash, size) = match entry {
            Entry::Folder => ("folder", 0),
            Entry::File { size, hash } => (hash.as_str(), *size),
            Entry::Unknown => ("?", 0),
        };
        text.push_str(&format!("{hash} {size} {name}\n"));
    }
    text
}

/// What the list `text` holds. None if it is not one of ours, or names
/// something that is not below the folder.
#[must_use]
pub fn read_list(text: &str) -> Option<Entries> {
    let mut lines = text.lines();
    if lines.next()? != HEADING {
        return None;
    }
    let mut entries = Entries::new();
    for line in lines.take(ENTRIES_MAX * 2) {
        let mut words = line.splitn(3, ' ');
        let (hash, size, name) = (words.next()?, words.next()?, words.next()?);
        let size = size.parse().ok()?;
        if !is_sendable(name) {
            return None;
        }
        let entry = match hash {
            "folder" => Entry::Folder,
            "?" => Entry::Unknown,
            _ => Entry::File { size, hash: hash.to_string() },
        };
        entries.insert(name.to_string(), entry);
    }
    Some(entries)
}

/// Whether a file that begins with `start` is one to execute: an ELF
/// program or a script. Windows keeps no execute bit, so the content says.
#[must_use]
pub fn is_program(start: &[u8]) -> bool {
    start.starts_with(b"\x7fELF") || start.starts_with(b"#!")
}

/// Makes the folder `to` there hold what `from` holds here, and gives how
/// many bytes of files were sent.
///
/// # Errors
///
/// If a file cannot be read here or written there.
pub async fn send<S>(sftp: &mut Sftp<S>, from: &Path, to: &str) -> Result<u64>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let here = scan(from)?;
    let to = to.trim_end_matches('/');
    if to.is_empty() || to.chars().any(char::is_control) {
        return Err(Error::new("that is no folder to send to"));
    }
    make_folders(sftp, to).await?;
    let list = format!("{to}{LIST}");
    let there = read_sent(sftp, &list).await?.unwrap_or_default();
    let changed: Vec<(&String, &Entry)> =
        here.iter().filter(|(name, entry)| there.get(*name) != Some(*entry)).collect();
    let gone: Vec<&String> = there.keys().filter(|name| !here.contains_key(*name)).collect();
    if changed.is_empty() && gone.is_empty() {
        return Ok(0);
    }
    let names: BTreeSet<&String> = there.keys().chain(here.keys()).collect();
    let cut: Entries = names.into_iter().map(|name| (name.clone(), Entry::Unknown)).collect();
    put_list(sftp, &list, &cut).await?;
    // The names of a folder's files follow its own, so backwards empties a
    // folder before it is removed.
    for name in gone.iter().rev() {
        remove(sftp, &format!("{to}/{name}")).await?;
    }
    let mut sent = 0;
    for (name, entry) in changed {
        let path = format!("{to}/{name}");
        match entry {
            Entry::Folder => folder(sftp, &path).await?,
            Entry::File { .. } | Entry::Unknown => {
                sent += file(sftp, &from.join(name), &path).await?;
            }
        }
    }
    put_list(sftp, &list, &here).await?;
    Ok(sent)
}

/// Makes `to` and the folders above it that are not there.
async fn make_folders<S>(sftp: &mut Sftp<S>, to: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let ends: Vec<usize> = to.match_indices('/').map(|(at, _)| at).chain([to.len()]).collect();
    for end in ends.into_iter().filter(|end| *end > 0) {
        let path = &to[..end];
        if sftp.stat(path).await.context(|| there(path))?.is_none() {
            sftp.mkdir(path).await.context(|| there(path))?;
        }
    }
    Ok(())
}

/// The list there, if there is one that can be read.
async fn read_sent<S>(sftp: &mut Sftp<S>, list: &str) -> Result<Option<Entries>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if sftp.stat(list).await.context(|| there(list))?.is_none() {
        return Ok(None);
    }
    let text = sftp.read_file(list, LIST_MAX).await.context(|| there(list))?;
    Ok(text.and_then(|text| read_list(&String::from_utf8_lossy(&text))))
}

async fn put_list<S>(sftp: &mut Sftp<S>, list: &str, entries: &Entries) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let new = format!("{list}{NEW}");
    let text = write_list(entries);
    sftp.write_file(&new, &mut text.as_bytes()).await.context(|| there(&new))?;
    sftp.rename_over(&new, list).await.context(|| there(list))
}

/// Removes a file or folder that is gone here. A folder that holds
/// something else by now stays.
async fn remove<S>(sftp: &mut Sftp<S>, path: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let new = format!("{path}{NEW}");
    match sftp.remove(&new).await {
        Ok(()) | Err(Failure::Refused { .. }) => {}
        Err(failure) => return Err(failure).context(|| there(&new)),
    }
    match sftp.lstat(path).await.context(|| there(path))? {
        None => Ok(()),
        Some(found) if found.is_folder() => match sftp.rmdir(path).await {
            Ok(()) | Err(Failure::Refused { .. }) => Ok(()),
            Err(failure) => Err(failure).context(|| there(path)),
        },
        Some(_) => match sftp.remove(path).await {
            Ok(()) | Err(Failure::Refused { code: NO_SUCH_FILE, .. }) => Ok(()),
            Err(failure) => Err(failure).context(|| there(path)),
        },
    }
}

/// Makes the folder `path`, in place of a file of that name.
async fn folder<S>(sftp: &mut Sftp<S>, path: &str) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    match sftp.lstat(path).await.context(|| there(path))? {
        Some(found) if found.is_folder() => return Ok(()),
        Some(_) => sftp.remove(path).await.context(|| there(path))?,
        None => {}
    }
    sftp.mkdir(path).await.context(|| there(path))
}

/// Sends the file `from` to `path`.
async fn file<S>(sftp: &mut Sftp<S>, from: &Path, path: &str) -> Result<u64>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let reading = || format!("reading {}", from.display());
    let mut file = File::open(from).context(reading)?;
    let mut start = Vec::new();
    Read::by_ref(&mut file).take(4).read_to_end(&mut start).context(reading)?;
    file.rewind().context(reading)?;
    let new = format!("{path}{NEW}");
    let sent = sftp.write_file(&new, &mut file).await.context(|| there(&new))?;
    let mode = if is_program(&start) { 0o755 } else { 0o644 };
    sftp.set_mode(&new, mode).await.context(|| there(&new))?;
    if sftp.lstat(path).await.context(|| there(path))?.is_some_and(|found| found.is_folder()) {
        sftp.rmdir(path).await.context(|| there(path))?;
    }
    sftp.rename_over(&new, path).await.context(|| there(path))?;
    Ok(sent)
}

fn there(path: &str) -> String {
    format!("writing {path} there")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::ssh::Client;
    use crate::machine::testing::{Faults, Folder, Server, client_of};

    fn write(folder: &Path, name: &str, content: &[u8]) {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn sent(client: &Client, from: &Path, to: &str) -> Result<u64> {
        client.with_sftp(async |sftp| send(sftp, from, to).await)
    }

    /// A server, a client of it and a folder to send.
    fn setting(name: &str) -> (Folder, Server, Client) {
        let folder = Folder::new(name);
        let server = Server::start(folder.path().join("guest"));
        let client = client_of(&server, &folder);
        std::fs::create_dir(folder.path().join("here")).unwrap();
        (folder, server, client)
    }

    #[test]
    fn only_what_changed_is_sent_and_what_is_gone_is_removed() {
        let (folder, server, client) = setting("send");
        let here = folder.path().join("here");
        write(&here, "bin/app", b"\x7fELF and more");
        write(&here, "manifest.json", b"{}");
        write(&here, "old/note", b"note");
        std::fs::create_dir(here.join("empty")).unwrap();
        let size = 13 + 2 + 4;
        assert_eq!(sent(&client, &here, "apps/notes").unwrap(), size);
        assert_eq!(std::fs::read(server.path("apps/notes/bin/app")).unwrap(), b"\x7fELF and more");
        assert!(server.path("apps/notes/empty").is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |name: &str| {
                let path = server.path(&format!("apps/notes/{name}"));
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777
            };
            assert_eq!((mode("bin/app"), mode("manifest.json")), (0o755, 0o644));
        }
        assert!(!server.path("apps/notes/.dukovo-sent").exists(), "the folder holds what was sent");
        assert!(server.path("apps/notes.dukovo-sent").is_file());
        // Something the app keeps beside what was sent.
        server.put("apps/notes/log", "kept");
        assert_eq!(sent(&client, &here, "apps/notes").unwrap(), 0);

        write(&here, "manifest.json", b"[]");
        std::fs::remove_dir_all(here.join("old")).unwrap();
        std::fs::remove_dir(here.join("empty")).unwrap();
        assert_eq!(sent(&client, &here, "apps/notes").unwrap(), 2);
        assert_eq!(std::fs::read(server.path("apps/notes/manifest.json")).unwrap(), b"[]");
        assert!(!server.path("apps/notes/old").exists());
        assert!(!server.path("apps/notes/empty").exists());
        assert!(server.path("apps/notes/log").is_file(), "what was not sent stays");
    }

    #[test]
    fn a_file_becomes_a_folder_and_back_without_posix_rename() {
        let (folder, server, client) = setting("kinds");
        server.faults(Faults { plain_rename: true, ..Faults::default() });
        let here = folder.path().join("here");
        write(&here, "a", b"file");
        sent(&client, &here, "to").unwrap();
        std::fs::remove_file(here.join("a")).unwrap();
        write(&here, "a/b", b"inner");
        sent(&client, &here, "to").unwrap();
        assert_eq!(std::fs::read(server.path("to/a/b")).unwrap(), b"inner");
        std::fs::remove_dir_all(here.join("a")).unwrap();
        write(&here, "a", b"file again");
        sent(&client, &here, "to").unwrap();
        assert_eq!(std::fs::read(server.path("to/a")).unwrap(), b"file again");
    }

    #[test]
    fn a_send_that_was_cut_off_sends_everything_again() {
        let (folder, server, client) = setting("cut");
        let here = folder.path().join("here");
        write(&here, "a", b"one");
        write(&here, "gone", b"g");
        sent(&client, &here, "to").unwrap();
        std::fs::remove_file(here.join("gone")).unwrap();
        write(&here, "big", &vec![7; 200_000]);
        // The list's first writing is let through, the file is cut.
        server.faults(Faults { cut_after_writes: Some(3), ..Faults::default() });
        let error = sent(&client, &here, "to").unwrap_err();
        assert!(error.message.starts_with("writing "), "{error}");
        server.faults(Faults::default());
        let list = std::fs::read_to_string(server.path("to.dukovo-sent")).unwrap();
        assert!(list.contains("? 0 a\n") && list.contains("? 0 big\n"), "{list}");
        assert_eq!(sent(&client, &here, "to").unwrap(), 200_003);
        assert!(!server.path("to/gone").exists());
        assert!(!server.path("to/big.dukovo-new").exists());
    }

    #[test]
    fn without_a_list_everything_is_sent() {
        let (folder, server, client) = setting("nolist");
        let here = folder.path().join("here");
        write(&here, "a", b"one");
        sent(&client, &here, "to").unwrap();
        std::fs::remove_file(server.path("to.dukovo-sent")).unwrap();
        assert_eq!(sent(&client, &here, "to").unwrap(), 3);
        server.put("to.dukovo-sent", "dukovo-sent 1\n? 0 ../../x\n");
        assert_eq!(sent(&client, &here, "to").unwrap(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_sent() {
        let folder = Folder::new("link");
        std::os::unix::fs::symlink("/etc/passwd", folder.path().join("p")).unwrap();
        assert!(scan(folder.path()).unwrap_err().message.contains("is a link"));
    }

    #[test]
    fn a_server_that_sends_too_much_is_not_believed() {
        let (folder, server, client) = setting("endless");
        server.put("f", "short");
        server.faults(Faults { endless_read: true, ..Faults::default() });
        let read = client.with_sftp(async |sftp| {
            let read = sftp.read_file("f", 100_000).await.unwrap();
            server.faults(Faults { huge_packet: true, ..Faults::default() });
            Ok((read, sftp.stat("f").await.unwrap_err().to_string()))
        });
        let (read, why) = read.unwrap();
        assert_eq!(read, None);
        assert!(why.contains("4294967295 bytes"), "{why}");
        drop(folder);
    }

    #[test]
    fn a_full_disk_is_said_by_the_server() {
        let (folder, server, client) = setting("full");
        write(&folder.path().join("here"), "a", b"one");
        server.faults(Faults { full: true, ..Faults::default() });
        let error = sent(&client, &folder.path().join("here"), "to").unwrap_err();
        assert!(error.message.contains("Failure"), "{error}");
        let room = client.with_sftp(async |sftp| Ok(sftp.room(".").await.unwrap()));
        assert_eq!(room.unwrap(), Some(0));
    }

    #[test]
    fn a_list_reads_back_and_names_nothing_outside_its_folder() {
        let entries = Entries::from([
            ("a b/c".to_string(), Entry::File { size: 3, hash: "00ff".into() }),
            ("a b".to_string(), Entry::Folder),
            ("half".to_string(), Entry::Unknown),
        ]);
        assert_eq!(read_list(&write_list(&entries)), Some(entries));
        for name in ["../x", "/etc/passwd", "a//b", "a/..", "x.dukovo-new"] {
            assert_eq!(read_list(&format!("{HEADING}\n? 0 {name}\n")), None, "{name}");
        }
        assert_eq!(read_list("something else\n"), None);
        assert_eq!(read_list(&format!("{HEADING}\nshort\n")), None);
    }

    #[test]
    fn a_program_is_known_by_its_first_bytes() {
        assert!(is_program(b"\x7fELF\x02"));
        assert!(is_program(b"#!/bin/sh"));
        assert!(!is_program(b"{}"));
        assert!(!is_program(b""));
    }
}
