// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in a person's Trash, on each drive that has one.

use std::io;

use file_work::ask::Trashed;
use file_work::join;
use file_work::plan::{Person, Seen};
use file_work::trash::{ENDING, FILES, IN_HOME, INFO, INFO_MAX, Info, on_drive};

use crate::files::{Facts, Files, Held, Kind, reach};

/// A Trash that is there.
pub struct Bin<F: Files> {
    /// Its `files`, and the path of it.
    pub files: F::Folder,
    /// See [`Bin::files`].
    pub path: String,
    /// Its `info`.
    pub info: F::Folder,
    /// The top of the drive it is at; none for the one in the home.
    pub top: Option<String>,
    /// Where the drive is attached that it is on: `/` for the system's,
    /// also where a part of it, such as the homes, is attached apart.
    pub drive: String,
}

/// The Trashes of `person` on the drives of this computer, their own first.
pub fn all<F: Files>(files: &F, person: &Person) -> Vec<Bin<F>> {
    let mut bins = Vec::new();
    let system = files.drive("/");
    let drive_at = |path: &str| {
        let drive = files.drive(path);
        if drive.source == system.source { system.top.clone() } else { drive.top }
    };
    let home = &person.home;
    if let Ok(bin) = open(files, &join(home, IN_HOME)) {
        let drive = drive_at(home);
        bins.push(Bin { files: bin.0, path: bin.1, info: bin.2, top: None, drive });
    }
    for top in files.tops() {
        let trash = join(&top, &on_drive(person.uid));
        if !is_theirs(files, &top, &trash, person.uid).unwrap_or(false) {
            continue;
        }
        if let Ok(bin) = open(files, &trash) {
            let drive = drive_at(&top);
            bins.push(Bin { files: bin.0, path: bin.1, info: bin.2, top: Some(top), drive });
        }
    }
    bins
}

fn open<F: Files>(files: &F, trash: &str) -> io::Result<(F::Folder, String, F::Folder)> {
    let path = join(trash, FILES);
    Ok((reach(files, &path)?, path, reach(files, &join(trash, INFO))?))
}

/// Whether the folder `trash` at the top of a drive is the person's:
/// somebody else could have made one with that name. On a drive without
/// owners it is whose the top is.
pub fn is_theirs<F: Files>(files: &F, top: &str, trash: &str, uid: u32) -> io::Result<bool> {
    let owner = |path: &str| {
        let folder = reach(files, path)?;
        Ok::<u32, io::Error>(files.facts_of(Held::Folder(&folder))?.owner.0)
    };
    let theirs = owner(trash)?;
    Ok(theirs == uid || theirs == owner(top)?)
}

impl<F: Files> Bin<F> {
    /// What it notes of `name`; none when it notes nothing that can be
    /// read.
    pub fn info_of(&self, files: &F, name: &str) -> Option<Info> {
        read_info(files, &self.info, name).ok().flatten()
    }
}

/// What the `info` folder of a Trash says of `name`.
///
/// # Errors
///
/// What reading it fails with. Nothing is wrong when it is not there.
pub fn read_info<F: Files>(files: &F, info: &F::Folder, name: &str) -> io::Result<Option<Info>> {
    let file = match files.open(info, &format!("{name}{ENDING}")) {
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return Ok(None),
        file => file?,
    };
    let mut text = vec![0; INFO_MAX as usize];
    let mut len = 0;
    while len < text.len() {
        match files.read(&file, len as u64, &mut text[len..])? {
            0 => break,
            read => len += read,
        }
    }
    Ok(std::str::from_utf8(&text[..len]).ok().and_then(Info::from_text))
}

/// What is in `bins`, given to `each` one by one, with the file as it is.
/// What cannot be read is left out: the drive may be gone by now.
pub fn trashed<F: Files>(files: &F, bins: &[Bin<F>], mut each: impl FnMut(Trashed, Seen)) {
    for bin in bins {
        for name in files.names(&bin.files).unwrap_or_default() {
            let info = bin.info_of(files, &name);
            // One that is not whole is on its way in, or was given up.
            if file_work::names::is_part(&name) && info.is_none() {
                continue;
            }
            let Ok(Some(facts)) = files.facts(&bin.files, &name) else { continue };
            each(row(bin, &name, &facts, info), facts.seen);
        }
    }
}

fn row<F: Files>(bin: &Bin<F>, name: &str, facts: &Facts, info: Option<Info>) -> Trashed {
    let from = info.as_ref().and_then(|info| info.whole_path(bin.top.as_deref()));
    let folder = facts.kind == Kind::Folder;
    Trashed {
        at: join(&bin.path, name),
        from,
        when: info.map(|info| info.when),
        until: None,
        folder,
        size: if folder { 0 } else { facts.seen.size },
        drive: bin.drive.clone(),
    }
}
