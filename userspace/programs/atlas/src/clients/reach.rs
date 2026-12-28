// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can reach through Atlas (ADR 1268): what a person sees of
//! their own files, the folder for everyone and the drives that are plugged
//! in.
//!
//! Nothing hidden: keys, settings and what starts by itself are there.
//! Nothing on another computer or a phone, so that nothing a client says
//! leaves this one. Nothing of the system or of other people's homes.
//!
//! Every path goes through here, one that a client said and one that the
//! disk or an index gave. The links on its way are followed first, one after
//! the other, for none of them may lead out; and no step is taken onto
//! another computer, which might not answer. Each step goes by the name that
//! the folder lists, and by no other that the drive takes for it, since what
//! is hidden and which file is which is told by the names.

use std::collections::VecDeque;
use std::path::Path;
use std::{fs, io};

use dukui::prelude::*;
use file_kit::drives::Mounts;
use file_kit::list::{hidden_in, is_hidden};
use file_kit::work::words;
use file_work::places::EVERYONE;
use file_work::{is_in, join, split};

/// Where the drives are.
const VOLUMES: &str = "/volumes";
/// How many links are followed on the way to a file, as many as the kernel
/// follows.
const LINKS: usize = 40;

/// Why a client does not reach a file.
#[derive(Debug)]
pub enum Beyond {
    /// It is hidden, or in something that is.
    Hidden,
    /// It is on another computer or a phone.
    Far,
    /// It is neither the person's own, nor for everyone, nor on a drive.
    Outside,
    /// A link stands in the way to where it was, and leads elsewhere.
    Elsewhere,
    /// The disk says why.
    Fails(io::Error),
}

impl Beyond {
    /// The words for the client.
    #[must_use]
    pub fn words(&self) -> Text {
        match self {
            Beyond::Hidden => t!("atlas-client-hidden"),
            Beyond::Far => t!("atlas-client-far"),
            Beyond::Outside => t!("atlas-client-outside"),
            Beyond::Elsewhere => t!("atlas-client-elsewhere"),
            Beyond::Fails(error) if error.kind() == io::ErrorKind::NotADirectory => {
                t!("atlas-client-no-folder")
            }
            Beyond::Fails(error) => words::error(error),
        }
    }
}

impl From<io::Error> for Beyond {
    fn from(error: io::Error) -> Beyond {
        Beyond::Fails(error)
    }
}

/// What the clients of one person can reach.
#[derive(Clone, Debug)]
pub struct Reach {
    home: String,
}

impl Reach {
    /// The reach of the clients of the person whose home is `home`.
    #[must_use]
    pub fn new(home: impl Into<String>) -> Reach {
        Reach { home: home.into() }
    }

    /// The path that a client means with `said`: from the home on, unless it
    /// is a whole one.
    #[must_use]
    pub fn meant(&self, said: &str) -> String {
        let said = said.trim();
        match said.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => join(&self.home, rest),
            _ if said.starts_with('/') => said.to_owned(),
            _ => join(&self.home, said),
        }
    }

    /// The path of the file or folder at `path` once no link is on the way
    /// to it. If it is a link itself, the path is that of the link.
    ///
    /// # Errors
    ///
    /// Why a client does not reach it.
    pub fn file(&self, path: &str) -> Result<String, Beyond> {
        self.reached(path, false)
    }

    /// The path of the folder at `path`, or that a link at `path` leads to.
    ///
    /// # Errors
    ///
    /// Why a client does not reach it.
    pub fn folder(&self, path: &str) -> Result<String, Beyond> {
        let folder = self.reached(path, true)?;
        if !fs::metadata(&folder)?.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory).into());
        }
        Ok(folder)
    }

    /// The path of the person's home, with no link on the way to it.
    ///
    /// # Errors
    ///
    /// Why it cannot be looked at.
    pub fn home(&self) -> Result<String, Beyond> {
        resolved(&self.home, true, &Mounts::now(), None)
    }

    fn reached(&self, path: &str, through: bool) -> Result<String, Beyond> {
        let mounts = Mounts::now();
        let home = resolved(&self.home, true, &mounts, None)?;
        let roots = [home.as_str(), &self.home, EVERYONE, VOLUMES];
        let path = resolved(path, through, &mounts, Some(&roots))?;
        if roots.iter().any(|root| is_in(&path, root)) { Ok(path) } else { Err(Beyond::Outside) }
    }

    /// Whether a client could reach what was at `path`, a whole path that
    /// had no links, before it was put in the Trash.
    #[must_use]
    pub fn reached_before(&self, path: &str) -> bool {
        let mut roots = [self.home.as_str(), EVERYONE, VOLUMES].into_iter();
        roots.find(|root| is_in(path, root)).is_some_and(|root| shows(root, path))
    }

    /// Lets a client have what was at `path` put back there.
    ///
    /// # Errors
    ///
    /// Why it cannot: what is hidden by now, or no longer the folder it was.
    pub fn way_back(&self, path: &str) -> Result<(), Beyond> {
        if !self.reached_before(path) {
            return Err(Beyond::Hidden);
        }
        // The folders that are gone are made again, in the last that is there.
        for folder in above(path) {
            match self.folder(folder) {
                Err(Beyond::Fails(error)) if error.kind() == io::ErrorKind::NotFound => {}
                Ok(at) if at == folder => return Ok(()),
                Ok(_) => return Err(Beyond::Elsewhere),
                Err(why) => return Err(why),
            }
        }
        Err(Beyond::Outside)
    }
}

/// The folders that `path` is in, the nearest first.
pub fn above(path: &str) -> impl Iterator<Item = &str> {
    let folder = |path| split(path).map(|(folder, _)| folder);
    std::iter::successors(folder(path), move |path| folder(path))
}

/// Whether nothing on the way from `root` to `path` is hidden.
fn shows(root: &str, path: &str) -> bool {
    let mut folder = root.to_owned();
    path[root.len()..].split('/').filter(|part| !part.is_empty()).all(|part| {
        let shows = !is_hidden(part, &hidden_in(&folder));
        folder = join(&folder, part);
        shows
    })
}

/// Whether a client may know what is at `path`: it is on the way to one of
/// `roots`, or in one and not hidden in its folder.
fn may_look(path: &str, folder: &str, name: &str, roots: &[&str]) -> Result<(), Beyond> {
    if roots.iter().any(|root| is_in(root, path)) {
        return Ok(());
    }
    if !roots.iter().any(|root| is_in(path, root)) {
        return Err(Beyond::Outside);
    }
    if is_hidden(name, &hidden_in(folder)) { Err(Beyond::Hidden) } else { Ok(()) }
}

/// Whether the folder at `folder` lists `name`, letter for letter.
fn lists(folder: &str, name: &str) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        if entry?.file_name() == name {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `path` without links; the last part is followed if `through` says so.
/// With `roots` nothing is looked at that a client does not reach in one of
/// them: the answer is the same whether it is there or not.
fn resolved(
    path: &str,
    through: bool,
    mounts: &Mounts,
    roots: Option<&[&str]>,
) -> Result<String, Beyond> {
    if !path.starts_with('/') {
        return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
    }
    let mut left: VecDeque<String> = path.split('/').map(str::to_owned).collect();
    let (mut at, mut links) = ("/".to_owned(), 0);
    while let Some(part) = left.pop_front() {
        match part.as_str() {
            "" | "." => continue,
            ".." => {
                at = split(&at).map_or("/", |(above, _)| above).to_owned();
                continue;
            }
            _ => {}
        }
        let next = join(&at, &part);
        if finding::walk::is_far(&next) || mounts.is_far(&next) {
            return Err(Beyond::Far);
        }
        if let Some(roots) = roots {
            may_look(&next, &at, &part, roots)?;
        }
        let is_last = left.iter().all(|part| part.is_empty() || part == ".");
        let kind = fs::symlink_metadata(&next)?.file_type();
        if !mounts.has_one_name(&at) && !lists(&at, &part)? {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        if !kind.is_symlink() || is_last && !through {
            at = next;
            continue;
        }
        links += 1;
        if links > LINKS {
            return Err(io::Error::from_raw_os_error(libc::ELOOP).into());
        }
        let to = fs::read_link(Path::new(&next))?;
        // One that is no text cannot be told to docd.
        let to = to.to_str().ok_or(Beyond::Outside)?;
        if to.starts_with('/') {
            "/".clone_into(&mut at);
        }
        for part in to.split('/').rev() {
            left.push_front(part.to_owned());
        }
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::scratch::Scratch;

    fn said(result: Result<String, Beyond>, scratch: &Scratch) -> String {
        match result {
            Ok(path) => path.replace(&scratch.path(""), "~"),
            Err(Beyond::Fails(error)) => format!("{:?}", error.kind()),
            Err(why) => format!("{why:?}"),
        }
    }

    #[test]
    fn a_name_that_its_folder_does_not_list_leads_nowhere() {
        // The kernel has a folder for each thread, and lists those of whole
        // programs.
        let resolved = |number: i64| {
            let status = format!("/proc/{number}/status");
            assert!(fs::exists(&status).unwrap());
            match resolved(&status, false, &Mounts::default(), None) {
                Ok(path) => path == status,
                Err(Beyond::Fails(error)) if error.kind() == io::ErrorKind::NotFound => false,
                Err(why) => panic!("{why:?}"),
            }
        };
        assert!(resolved(std::process::id().into()));
        let (tell, hears) = std::sync::mpsc::channel();
        let (end, waits) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let itself = fs::read_link("/proc/thread-self").unwrap();
            tell.send(itself.file_name().unwrap().to_str().unwrap().parse().unwrap()).unwrap();
            // It ends when the test does.
            let _ = waits.recv();
        });
        assert!(!resolved(hears.recv().unwrap()));
        drop(end);
        other.join().unwrap();
    }

    #[test]
    fn a_client_reaches_what_the_person_sees_and_no_more() {
        let scratch = Scratch::of_alex();
        for name in ["documents/plan.txt", ".ssh/key", "notes/kept/a.txt", "notes/b.txt"] {
            scratch.write(name, "x");
        }
        scratch.write("notes/.hidden", "kept\n");
        fs::write(scratch.path("../kim.txt"), "x").unwrap();
        for (to, link) in [
            ("documents", "work"),
            ("../.ssh", "documents/keys"),
            ("/network/nas", "nas"),
            ("/etc", "system"),
            ("../kim.txt", "kim"),
            ("round", "round"),
            ("nowhere", "lost"),
        ] {
            symlink(to, scratch.path(link)).unwrap();
        }
        let reach = Reach::new(scratch.path(""));
        let file = |path: &str| said(reach.file(&reach.meant(path)), &scratch);
        let folder = |path: &str| said(reach.folder(&reach.meant(path)), &scratch);

        assert_eq!(file("documents/plan.txt"), "~/documents/plan.txt");
        assert_eq!(file("~/work/./plan.txt"), "~/documents/plan.txt");
        assert_eq!(file(&scratch.path("notes/../documents")), "~/documents");
        assert_eq!(file("~"), "~");
        assert_eq!(file(".ssh/key"), "Hidden");
        assert_eq!(file("documents/keys/key"), "Hidden");
        // Whether it is there is not told.
        assert_eq!(file(".ssh/other"), "Hidden");
        assert_eq!(file(".gone"), "Hidden");
        assert_eq!(file("../gone.txt"), "Outside");
        assert_eq!(file("/etc/gone"), "Outside");
        assert_eq!(file("notes/kept/a.txt"), "Hidden");
        assert_eq!(file("notes/b.txt"), "~/notes/b.txt");
        assert_eq!(file("nas/a.txt"), "Far");
        assert_eq!(file("/network"), "Far");
        assert_eq!(file("/phones/one"), "Far");
        assert_eq!(file("/etc/passwd"), "Outside");
        assert_eq!(file("system/passwd"), "Outside");
        assert_eq!(file("../kim.txt"), "Outside");
        assert_eq!(file("/"), "Outside");
        assert_eq!(file("gone.txt"), "NotFound");
        assert_eq!(file("round/a"), "FilesystemLoop");

        // A link is a file of its own, and leads somewhere as a folder.
        assert_eq!(file("kim"), "~/kim");
        assert_eq!(file("lost"), "~/lost");
        assert_eq!(folder("work"), "~/documents");
        assert_eq!(folder("nas"), "Far");
        assert_eq!(folder("system"), "Outside");
        assert_eq!(folder("documents/plan.txt"), "NotADirectory");

        let before = |path: &str| reach.reached_before(&reach.meant(path));
        assert!(before("gone/letter.txt") && before("/volumes/STICK/a.txt"));
        assert!(!before(".ssh/gone") && !before("notes/kept/gone") && !before("/etc/gone"));

        let back = |path: &str| {
            let back = reach.way_back(&reach.meant(path));
            said(back.map(|()| "ok".to_owned()), &scratch)
        };
        assert_eq!(back("documents/letter.txt"), "ok");
        assert_eq!(back("gone/deep/letter.txt"), "ok");
        assert_eq!(back(".ssh/gone"), "Hidden");
        // It was a folder as the file was put in the Trash.
        assert_eq!(back("work/letter.txt"), "Elsewhere");
        assert_eq!(back("nas/letter.txt"), "Far");
        assert_eq!(back("documents/plan.txt/letter.txt"), "NotADirectory");
    }
}
