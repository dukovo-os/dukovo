// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! New folders, new files and links.

use std::io;

use file_work::names;
use file_work::plan::{Item, Moment, Seen, Step};
use file_work::said::Why;

use super::copy::{Taken, To};
use super::{At, Done, Job, as_new};
use crate::files::{Facts, Files, Held, Kind};
use crate::talk::Talk;
use crate::why::{because, error, is_unsupported};

/// The permissions a new folder and a new file ask for, as with every other
/// program: the person's umask and the folder's access list say what of it
/// they get.
const FOLDER: u32 = 0o777;
const FILE: u32 = 0o666;

/// The largest template: one is read whole.
const TEMPLATE_MAX: u64 = 64 << 20;

/// Whom something new goes to, if to somebody else than the person, and
/// whether its drive saves each file by itself.
#[derive(Clone, Copy)]
struct Fresh {
    owner: Option<(u32, u32)>,
    saves: bool,
}

/// Makes something with a name in a folder.
type Make<'a, F> = dyn Fn(&F, &<F as Files>::Folder, &str, Fresh) -> io::Result<()> + 'a;

/// Makes a link that leads to `to`, for that owner and group if any.
fn make_link<F: Files>(
    files: &F,
    folder: &F::Folder,
    name: &str,
    to: &str,
    owner: Option<(u32, u32)>,
) -> io::Result<()> {
    files.make_link(folder, name, to)?;
    if owner.is_some()
        && let Some(facts) = files.facts(folder, name)?
    {
        files.dress_link(folder, name, &as_new(facts.mode, owner, &facts))?;
    }
    Ok(())
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    pub(super) fn link_item(&mut self, item: &Item) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        let make: &Make<'_, F> = &|files, folder, new, fresh| {
            let made = make_link(files, folder, new, &item.path, fresh.owner);
            made.map_err(|e| if is_unsupported(&e) { because(Why::NoLinks) } else { e })
        };
        self.make((&from, &name, &facts), item, Kind::Link, make)
    }

    pub(super) fn point_item(&mut self, item: &Item, to: &str) -> Done<()> {
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        self.point(&from, &name, &facts, to)
    }

    /// Has the link `name` lead to `to`. What a link holds cannot be
    /// changed, so another one takes its place, in one step: there is no
    /// moment without a link, nor is one lost if the drive has no room.
    pub(super) fn point(&mut self, from: &At<F>, name: &str, facts: &Facts, to: &str) -> Done<()> {
        let path = from.path_of(name);
        if facts.kind != Kind::Link {
            self.leave(&path, None, Why::Changed);
            return Ok(());
        }
        let old = self.tried(&path, None, |files| files.target(&from.folder, name))?;
        let Some(old) = old else { return Ok(()) };
        if old == to {
            self.count();
            return Ok(());
        }
        self.will_change(from);
        let new = names::part(name, self.plan.mark, self.files.random());
        let owner = self.as_root().then_some(facts.owner);
        let pointed = self.tried(&path, None, |files| {
            let took = make_link(files, &from.folder, &new, to, owner).and_then(|()| {
                // Somebody may have put another file there since it was read.
                match files.facts(&from.folder, name)? {
                    Some(now) if now.seen == facts.seen => {}
                    _ => return Err(because(Why::Changed)),
                }
                files.replace(&from.folder, &new, name)
            });
            if took.is_err() {
                let _ = files.remove(&from.folder, &new);
            }
            took
        })?;
        if pointed.is_none() {
            return Ok(());
        }
        self.count();
        if let Some(seen) = self.seen_at(&path) {
            self.touched.insert((seen.dev, seen.ino));
            self.note(Step::Pointed { path, to: old, seen });
        }
        Ok(())
    }

    pub(super) fn make_folder_item(&mut self, item: &Item) -> Done<()> {
        self.make_new(item, Kind::Folder, &|files, folder, new, fresh| {
            files.make_folder(folder, new, FOLDER)?;
            give_folder(files, folder, new, None, fresh.owner)
        })
    }

    pub(super) fn make_file_item(&mut self, item: &Item) -> Done<()> {
        if item.path.is_empty() {
            return self.make_new(item, Kind::File, &|files, folder, new, fresh| {
                give_fresh(files, &files.create(folder, new, FILE)?, fresh)
            });
        }
        let Some((from, name, facts)) = self.source(item)? else { return Ok(()) };
        if facts.kind != Kind::File || facts.seen.size > TEMPLATE_MAX {
            let why = if facts.kind == Kind::File { Why::TooLarge } else { Why::Special };
            self.leave(&item.path, item.to.as_deref(), why);
            return Ok(());
        }
        let text = self.tried(&item.path, item.to.as_deref(), |files| {
            read_whole(files, &files.open(&from.folder, &name)?, facts.seen.size)
        })?;
        let Some(text) = text else { return Ok(()) };
        // The person's umask holds for it, and it is new today: it is no
        // copy of the template but for what is in it.
        self.make((&from, &name, &facts), item, Kind::File, &|files, folder, new, fresh| {
            let file = files.create(folder, new, FILE)?;
            let written = files.write(&file, 0, &text);
            let given = written.and_then(|()| give_fresh(files, &file, fresh));
            if given.is_err() {
                let _ = files.remove(folder, new);
            }
            given
        })
    }

    /// Makes something that comes of no file.
    fn make_new(&mut self, item: &Item, kind: Kind, make: &Make<'_, F>) -> Done<()> {
        let Some((at, to)) = self.target(item)? else { return Ok(()) };
        self.make((&at, &to.name, &nothing(kind)), item, kind, make)
    }

    /// Makes the item's `to` of what is at `from`, and gives it to whoever
    /// has the folder it is in if the job is root's.
    fn make(
        &mut self,
        from: (&At<F>, &str, &Facts),
        item: &Item,
        kind: Kind,
        make: &Make<'_, F>,
    ) -> Done<()> {
        let Some((into, mut to)) = self.target(item)? else { return Ok(()) };
        let of = if item.path.is_empty() { item.to.as_deref() } else { Some(&*item.path) };
        let of = of.unwrap_or_default();
        if self.again && self.is_made(of, &into, &mut to) {
            self.count();
            return Ok(());
        }
        let owner = self.as_root().then_some(into.owner);
        let fresh = Fresh { owner, saves: self.drive(&into).remote };
        let made = |files: &F, folder: &F::Folder, new: &str| make(files, folder, new, fresh);
        if self.take_name(from, &into, &mut to, &made)? != Taken::Yes {
            return Ok(());
        }
        self.count();
        let path = into.path_of(&to.name);
        self.given.insert(self.hash(&path), self.hash(of));
        if let Some(seen) = self.seen_at(&path) {
            self.touched.insert((seen.dev, seen.ino));
            let is_empty = kind == Kind::Folder || kind == Kind::File && seen.size == 0;
            self.note(if is_empty { Step::New { path, seen } } else { Step::Made { path, seen } });
        }
        Ok(())
    }

    /// Whether what is made of `of` is there from before a drive went.
    fn is_made(&self, of: &str, into: &At<F>, to: &mut To) -> bool {
        while let Ok(Some(there)) = self.files.facts(&into.folder, &to.name) {
            if self.is_own(&into.path_of(&to.name), of) {
                return true;
            }
            if !to.free {
                return false;
            }
            to.name = names::next(&to.name, there.kind == Kind::Folder);
        }
        false
    }
}

/// The facts of something that comes of no file.
pub(super) fn nothing(kind: Kind) -> Facts {
    let none = Moment::default();
    let folder = kind == Kind::Folder;
    let seen = Seen { dev: 0, ino: 0, folder, size: 0, modified: none, changed: none };
    Facts { seen, kind, links: 1, held: 0, mode: 0, owner: (0, 0), accessed: none }
}

/// Has the new folder `name` have the permissions `mode`, or those it was
/// made with, and gives it to `owner` if there is one. It has to be empty, as
/// a new one is: only what this job made changes its owner.
///
/// # Errors
///
/// `ENOTDIR` for a folder with something in it.
pub(super) fn give_folder<F: Files>(
    files: &F,
    folder: &F::Folder,
    name: &str,
    mode: Option<u32>,
    owner: Option<(u32, u32)>,
) -> io::Result<()> {
    if mode.is_none() && owner.is_none() {
        return Ok(());
    }
    let made = files.enter(folder, name)?;
    if !files.names(&made)?.is_empty() {
        return Err(error(libc::ENOTDIR));
    }
    let facts = files.facts_of(Held::Folder(&made))?;
    let dress = as_new(mode.unwrap_or(facts.mode), owner, &facts);
    files.dress(None, Held::Folder(&made), &dress).map(|_| ())
}

/// The same for a new file.
pub(super) fn give_file<F: Files>(
    files: &F,
    file: &F::File,
    mode: Option<u32>,
    owner: Option<(u32, u32)>,
) -> io::Result<()> {
    if mode.is_none() && owner.is_none() {
        return Ok(());
    }
    let facts = files.facts_of(Held::File(file))?;
    let dress = as_new(mode.unwrap_or(facts.mode), owner, &facts);
    files.dress(None, Held::File(file), &dress).map(|_| ())
}

fn give_fresh<F: Files>(files: &F, file: &F::File, fresh: Fresh) -> io::Result<()> {
    give_file(files, file, None, fresh.owner)?;
    if fresh.saves { files.save(file) } else { Ok(()) }
}

fn read_whole<F: Files>(files: &F, file: &F::File, size: u64) -> io::Result<Vec<u8>> {
    let mut text = vec![0; usize::try_from(size).unwrap_or(0)];
    let mut len = 0;
    while len < text.len() {
        match files.read(file, len as u64, &mut text[len..])? {
            0 => break,
            read => len += read,
        }
    }
    text.truncate(len);
    Ok(text)
}
