// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way to a folder or file that a service or a container is given, a
//! part at a time (ADR 1156).
//!
//! A path is looked up again each time it is opened, and whoever may write
//! in a folder on the way decides what its next part leads to: a person's
//! program may put a link to the system's own files where a folder was
//! when an administrator named it. So Spark, which opens a service's places
//! at every start, opens each part from the folder before it and holds it
//! ([`walk`]), and Hull, which opens a root container's folders, asks the
//! same of each part ([`refused_step`]). What is opened is what was
//! checked, whatever is renamed meanwhile.
//!
//! The walk knows a folder only as a [`Folder`], so that every rule has a
//! host test.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The most links a walk follows, as the kernel's do in one call.
const LINKS_MAX: usize = 40;

/// One part of a path as `lstat` sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// Its owner.
    pub owner: u32,
    /// Its mode's permission bits.
    pub mode: u32,
    /// Whether it is a symbolic link.
    pub link: bool,
}

/// Why the part `at` of a root container's bind source, as `step` shows
/// it, lets an account other than root and the asker `asker` change what
/// the source leads to, or `None` if only they can: a link may be swapped
/// by whoever may write its folder, so none is taken, and a part owned by
/// another account, or that its group or others may write, may be
/// replaced or renamed by them.
pub fn refused_step(at: &str, step: Step, asker: u32) -> Option<String> {
    if step.link {
        return Some(format!("{at} is a symbolic link: give the folder it leads to"));
    }
    if step.owner != 0 && step.owner != asker {
        return Some(format!("{at} belongs to an account other than root and the asker"));
    }
    if step.mode & 0o022 != 0 {
        return Some(format!("{at} may be changed by its group or by others"));
    }
    None
}

/// What a part of a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A folder.
    Folder,
    /// A regular file.
    File,
    /// A block or character device.
    Device,
    /// A symbolic link.
    Link,
    /// A pipe or a socket.
    Other,
}

/// A part of a path, as its folder shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// What it is.
    pub kind: Kind,
    /// Its owner.
    pub owner: u32,
    /// Its mode's permission bits.
    pub mode: u32,
}

impl Part {
    fn step(self) -> Step {
        Step { owner: self.owner, mode: self.mode, link: self.kind == Kind::Link }
    }

    /// Whether only root and `user` may change what is in this folder.
    fn is_changed_by(self, user: u32) -> bool {
        (self.owner == 0 || self.owner == user) && self.mode & 0o022 == 0
    }
}

/// An open folder, as [`walk`] goes through it. An error says why alone:
/// the walk puts the path before it.
pub trait Folder: Sized {
    /// What it is itself.
    ///
    /// # Errors
    ///
    /// Why it could not be looked at.
    fn this(&self) -> Result<Part, String>;

    /// What `name` in it is, a link itself; `None` if nothing is there.
    ///
    /// # Errors
    ///
    /// Why it could not be looked at.
    fn look(&self, name: &str) -> Result<Option<Part>, String>;

    /// The folder `name` in it, opened; a link is not followed.
    ///
    /// # Errors
    ///
    /// Why it could not be opened, as when it is no folder.
    fn enter(&self, name: &str) -> Result<Self, String>;

    /// Where the link `name` in it leads.
    ///
    /// # Errors
    ///
    /// Why it could not be read.
    fn target(&self, name: &str) -> Result<String, String>;

    /// Makes the folder `name` in it, root's.
    ///
    /// # Errors
    ///
    /// Why it could not be made.
    fn make(&self, name: &str) -> Result<(), String>;
}

/// What a walk lets the way go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// For what a container is given: no link and, with `asker`, the user
    /// number of the person it is given for, only parts that pass
    /// [`refused_step`]. Its end is a folder, a file or a device.
    Container {
        /// The person's user number, if it is known.
        asker: Option<u32>,
    },
    /// For any other place of a service that acts as `user`: a link only
    /// where root and `user` alone may put one, as long as the way there
    /// went only through such folders too.
    Service {
        /// The number of the user the service acts as.
        user: u32,
    },
}

/// The end of a way: `name` in the folder `folder`, which is open.
#[derive(Debug)]
pub struct End<F> {
    /// The folder it is in.
    pub folder: F,
    /// Its name there; `.` for the root itself.
    pub name: String,
    /// Its path, with no link in it.
    pub path: String,
    /// What it was as the walk came to it.
    pub kind: Kind,
    /// The folder itself, if the walk made it.
    pub made: Option<F>,
}

/// Goes from the folder `root` gives to `path`, absolute and clean, a part
/// at a time, each opened from the one before with no link followed. A
/// link that `rule` takes is read and gone after in the same way. With
/// `make`, a folder that is missing is made.
///
/// # Errors
///
/// The part of the path, and why the walk went no further.
pub fn walk<F: Folder>(
    root: impl Fn() -> Result<F, String>,
    path: &str,
    rule: Rule,
    make: bool,
) -> Result<End<F>, String> {
    let mut at = path.to_string();
    for _ in 0..LINKS_MAX {
        match pass(root()?, &at, rule, make)? {
            Pass::End(end) => return Ok(end),
            Pass::Again(path) => at = path,
        }
    }
    Err(format!("{path} leads through more than {LINKS_MAX} symbolic links"))
}

/// Checks what the walk to `path` came to, opened, as `rule` says: the end
/// of the way may have been changed since its folder showed it.
///
/// # Errors
///
/// Why it is refused.
pub fn check_end(path: &str, part: Part, rule: Rule) -> Result<(), String> {
    let Rule::Container { asker } = rule else { return Ok(()) };
    let refused = match (part.kind, asker) {
        (Kind::Other, _) => {
            Some(format!("{path} is a pipe or a socket, which no container is given"))
        }
        (Kind::Link, _) => refused_step(path, part.step(), 0),
        (_, asker) => asker.and_then(|asker| refused_step(path, part.step(), asker)),
    };
    refused.map_or(Ok(()), Err)
}

/// What a walk came to.
enum Pass<F> {
    End(End<F>),
    /// The path to walk in its place: a link's target and what comes after
    /// it, or what `..` makes of the way so far.
    Again(String),
}

/// One walk along `path`, up to its first link.
fn pass<F: Folder>(root: F, path: &str, rule: Rule, make: bool) -> Result<Pass<F>, String> {
    let mut folder = root;
    let mut at = String::from("/");
    let mut here = folder.this().map_err(|why| format!("{at}: {why}"))?;
    check_end(&at, here, rule)?;
    // Whether only root and the service's user can have made what is next.
    let mut trusted = true;
    let parts: Vec<&str> = path.split('/').filter(|part| !matches!(*part, "" | ".")).collect();
    for (n, name) in parts.iter().enumerate() {
        let rest = &parts[n + 1..];
        if *name == ".." {
            // No link is on the way so far: its last part goes.
            let above = at.rsplit_once('/').map_or("", |(above, _)| above);
            return Ok(Pass::Again(format!("{above}/{}", rest.join("/"))));
        }
        if let Rule::Service { user } = rule {
            trusted &= here.is_changed_by(user);
        }
        let next = if at == "/" { format!("/{name}") } else { format!("{at}/{name}") };
        let failed = |why| format!("{next}: {why}");
        let (part, made) = look_or_make(&folder, name, make).map_err(failed)?;
        let part = part.ok_or_else(|| format!("{next} is not there"))?;
        if part.kind == Kind::Link && matches!(rule, Rule::Service { .. }) {
            if !trusted {
                return Err(format!(
                    "{next} is a symbolic link in a folder that others may change, which is not \
                     followed: name the folder it leads to"
                ));
            }
            let target = folder.target(name).map_err(failed)?;
            let from = if target.starts_with('/') { "" } else { &at };
            return Ok(Pass::Again(format!("{from}/{target}/{}", rest.join("/"))));
        }
        check_end(&next, part, rule)?;
        let mut end =
            End { folder, name: name.to_string(), path: next, kind: part.kind, made: None };
        if rest.is_empty() && !made {
            return Ok(Pass::End(end));
        }
        let failed = |why| format!("{}: {why}", end.path);
        let inner = end.folder.enter(name).map_err(failed)?;
        here = inner.this().map_err(failed)?;
        check_end(&end.path, here, rule)?;
        if made && here.owner != 0 {
            return Err(format!("{} was replaced as it was made", end.path));
        }
        if rest.is_empty() {
            end.made = Some(inner);
            return Ok(Pass::End(end));
        }
        (folder, at) = (inner, end.path);
    }
    Ok(Pass::End(End { folder, name: ".".into(), path: at, kind: Kind::Folder, made: None }))
}

/// What `name` in `folder` is, made first if it is missing and `make` says
/// so, and whether it was made here.
fn look_or_make<F: Folder>(
    folder: &F,
    name: &str,
    make: bool,
) -> Result<(Option<Part>, bool), String> {
    let part = folder.look(name)?;
    if part.is_some() || !make {
        return Ok((part, false));
    }
    let made = folder.make(name);
    // One that another program made meanwhile is taken as any that is there.
    match (folder.look(name)?, made) {
        (None, Err(why)) => Err(why),
        (part, made) => Ok((part, made.is_ok())),
    }
}

#[cfg(test)]
mod tests;
