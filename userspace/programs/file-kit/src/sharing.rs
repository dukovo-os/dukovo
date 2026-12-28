// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! With whom a folder is shared, as the disk and shares.toml(5) have it, and
//! what makes it so when somebody wants it otherwise: rights that docd
//! changes, and words for share(1), which an administrator allows.
//!
//! To come to a folder is to come through every one that it is in, and a home
//! lets nobody through at first. So sharing also gives passage through the
//! folders above, and takes it away again once it leads to nothing that is
//! shared.
//!
//! What lies in a closed folder is often open to everybody by its own rights,
//! as nobody came to it. So one that lets somebody through for the first time
//! closes all that is in it ([`Rights::closes`]), the next folder on the way
//! too, which then gives passage in its turn. Where others came through
//! before, by a group or as the person set it, what they see stays theirs.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::path::Path;
use std::process::{Command, Stdio};

use file_work::is_in;
use file_work::plan::{Act, Item, May, Rights, Seen, Whom};
use file_work::shared::Mine;
use manifest::shares::{self, Share, Shares};

use crate::access::{self, Owned};
use crate::household::Household;
use crate::people::People;

/// A folder, as it was when the sheet looked at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// Its path, with no link on the way.
    pub path: String,
    /// Who may use it.
    pub rights: Owned,
    /// Which folder it is.
    pub seen: Seen,
}

impl Folder {
    /// The folder at `path`, which has no link on the way, if one is there
    /// that the person can look at.
    fn read(path: String) -> Option<Folder> {
        let meta = fs::symlink_metadata(&path).ok().filter(Metadata::is_dir)?;
        let rights = Owned::read(Path::new(&path), &meta);
        Some(Folder { path, rights, seen: access::seen(&meta) })
    }

    /// The people and groups that its access list names who may look into it
    /// or change it.
    fn people(&self) -> Vec<(Whom, May)> {
        let lines = access::lines(std::slice::from_ref(&self.rights), |_, _| true);
        let people = lines.into_iter().filter_map(|line| {
            let is_named = matches!(line.whom, Whom::Person(_) | Whom::People(_));
            let may = line.level.filter(|may| matches!(may, May::Read | May::Change));
            Some((line.whom, may.filter(|_| is_named)?))
        });
        people.collect()
    }

    fn item(&self) -> Item {
        Item { seen: Some(self.seen), ..Item::new(&self.path) }
    }
}

/// All that the sheet knows of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The folder.
    pub folder: Folder,
    /// Those that it is in, from the outermost.
    pub above: Vec<Folder>,
    /// The number of the person who shares it.
    pub me: u32,
    /// Who is here.
    pub people: People,
    /// All that the person shares with others here.
    pub mine: Vec<Mine>,
    /// All that this computer shares on the network.
    pub shares: Shares,
    /// The names of the shares that computers on the network this one is on
    /// now can open; none if nobody can say.
    pub open_here: Option<BTreeSet<String>>,
}

/// What somebody wants of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Who of this computer may do what with it, in the order of the list.
    pub people: Vec<(Whom, May)>,
    /// Whether these are let through the folders above that are closed.
    pub through: bool,
    /// Whether it is shared on the network.
    pub on: bool,
    /// How it is, or would be.
    pub network: OnNetwork,
    /// Whether computers on the network that this one is on now open it. One
    /// that is shared can have been on another network then.
    pub here: bool,
}

/// How a folder is shared on the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnNetwork {
    /// The name that others ask for.
    pub name: String,
    /// Whether nothing can be changed from there.
    pub read_only: bool,
    /// Whether Windows and Mac computers open it.
    pub smb: bool,
    /// Whether Linux and Unix computers do.
    pub nfs: bool,
}

/// A folder that is shared from this computer, for a list of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FromHere {
    /// Its path.
    pub path: String,
    /// Who of this computer may do what with it, if it is the person's.
    pub people: Vec<(Whom, May)>,
    /// How it is shared on the network, if it is, by whomever.
    pub share: Option<Share>,
}

/// The folders that the person shares with others here, and all that the
/// computer shares on the network by `household`'s file `shares`, by their
/// paths. It waits for the drives they are on.
#[must_use]
pub fn from_here(household: &Household, shares: &Path) -> Vec<FromHere> {
    let mut all = BTreeMap::new();
    for mine in &household.shares.by_me {
        // One that is gone by now is not shared either.
        let Some(folder) = Folder::read(mine.path.clone()) else { continue };
        let (path, people) = (folder.path.clone(), folder.people());
        all.insert(path.clone(), FromHere { path, people, share: None });
    }
    for share in written(shares).shares {
        let path = share.folder.clone();
        let new = FromHere { path: path.clone(), people: Vec::new(), share: None };
        all.entry(path).or_insert(new).share = Some(share);
    }
    all.into_values().collect()
}

/// What the computer shares on the network, by the file `shares`, of the
/// things at `paths` and of all that lies in them: each share ends when they
/// are renamed, moved or thrown away. A path is one with no link on the way.
#[must_use]
pub fn ends_with(paths: &[&str], shares: &Path) -> Vec<Share> {
    let mut all = written(shares).shares;
    all.retain(|share| paths.iter().any(|path| is_in(&share.folder, path)));
    all
}

/// The words for share(1) that end the share `name`.
#[must_use]
pub fn end(name: &str) -> Vec<String> {
    ["remove", "--", name].map(str::to_owned).to_vec()
}

/// What the file `shares` has. One that is damaged has nothing here, and is
/// for share(1) to say.
fn written(shares: &Path) -> Shares {
    let text = fs::read_to_string(shares).ok();
    text.and_then(|text| shares::from_toml(&text).ok()).unwrap_or_default()
}

/// The names of the shares that computers on the network this one is on now
/// can open, as `share`, share(1), says; none if it cannot say.
#[must_use]
pub fn open_here(share: &Path) -> Option<BTreeSet<String>> {
    let said = Command::new(share).arg("here").stdin(Stdio::null()).output().ok()?;
    let names = String::from_utf8(said.stdout).ok()?;
    said.status.success().then(|| names.lines().map(str::to_owned).collect())
}

/// What is wrong with a name on the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadName {
    /// It is none that a share can have.
    Unfit,
    /// Another folder has it.
    Taken,
}

impl Found {
    /// Looks at the folder at `path` for the person `me`; none if it is no
    /// folder that they can look at.
    #[must_use]
    pub fn look(path: &str, me: u32, household: &Household, shares: &Path) -> Option<Found> {
        let path = fs::canonicalize(path).ok()?.into_os_string().into_string().ok()?;
        let above = above(&path).into_iter().map(Folder::read).collect::<Option<_>>()?;
        let folder = Folder::read(path)?;
        Some(Found {
            folder,
            above,
            me,
            people: household.people.clone(),
            mine: household.shares.by_me.clone(),
            shares: written(shares),
            open_here: None,
        })
    }

    /// Whether it is the person's own, to share with others here.
    #[must_use]
    pub fn is_mine(&self) -> bool {
        self.folder.rights.uid == self.me
    }

    /// Whether computers on the network that this one is on now cannot open
    /// it, though it is shared.
    #[must_use]
    pub fn is_shut_here(&self) -> bool {
        let share = self.share().zip(self.open_here.as_ref());
        share.is_some_and(|(share, open)| !open.contains(&share.name))
    }

    /// What else computers on the network that this one is on now can open
    /// once the folder is shared as it is `wanted`: SMB is open to a network
    /// with all that is shared over it, or not at all.
    #[must_use]
    pub fn open_with_it(&self, wanted: &Wanted) -> Vec<&Share> {
        let Some(open) = &self.open_here else { return Vec::new() };
        let over_smb = || self.shares.shares.iter().filter(|share| share.smb);
        let is_open = over_smb().any(|share| open.contains(&share.name));
        if is_open || !(wanted.on && wanted.here && wanted.network.smb) {
            return Vec::new();
        }
        over_smb().filter(|share| share.folder != self.folder.path).collect()
    }

    /// How the folder is shared on the network, if it is. One that has the
    /// name of a folder that was shared is not that folder.
    #[must_use]
    pub fn share(&self) -> Option<&Share> {
        let is_it =
            |share: &&Share| share.folder == self.folder.path && share.is_of(self.folder.seen.ino);
        self.shares.shares.iter().find(is_it)
    }

    /// With whom it is shared now, and how it would be on the network at
    /// first.
    #[must_use]
    pub fn as_it_is(&self) -> Wanted {
        let share = self.share();
        let network = share.map_or_else(
            || OnNetwork { name: self.name(), read_only: true, smb: true, nfs: false },
            |share| OnNetwork {
                name: share.name.clone(),
                read_only: share.read_only,
                smb: share.smb,
                nfs: !share.nfs.is_empty(),
            },
        );
        Wanted {
            people: self.folder.people(),
            through: true,
            on: share.is_some(),
            network,
            here: !self.is_shut_here(),
        }
    }

    /// It shared with nobody any longer, as far as that is the person's to
    /// change.
    #[must_use]
    pub fn with_nobody(&self) -> Wanted {
        let now = Wanted { on: false, ..self.as_it_is() };
        if self.is_mine() {
            return Wanted { people: Vec::new(), ..now };
        }
        // Who may use somebody else's folder is theirs to say.
        Wanted { through: false, ..now }
    }

    /// A name for it on the network: its own, or the next to that which is
    /// free.
    fn name(&self) -> String {
        let own = file_work::split(&self.folder.path).map_or("", |(_, name)| name);
        let fits = |c: char| shares::check_name(&format!("a{c}a")).is_ok();
        let plain: String = own.chars().map(|c| if fits(c) { c } else { ' ' }).collect();
        // There is room for a number.
        let plain: String = plain.trim().chars().take(shares::NAME_MAX - 5).collect();
        let first = plain.trim_end().to_owned();
        let others = (2..).map(|number| format!("{first} {number}"));
        let free = std::iter::once(first.clone()).chain(others).take(1000);
        free.into_iter().find(|name| self.trouble(name).is_none()).unwrap_or(first)
    }

    /// What is wrong with `name` for it on the network.
    #[must_use]
    pub fn trouble(&self, name: &str) -> Option<BadName> {
        if shares::check_name(name).is_err() {
            return Some(BadName::Unfit);
        }
        let other = self.shares.find(name).filter(|share| share.folder != self.folder.path);
        other.map(|_| BadName::Taken)
    }

    /// Whether `whom` comes through `folder`.
    fn passes(&self, folder: &Owned, whom: Whom) -> bool {
        let passes = |uid: u32| folder.lets_through(uid, &self.people.groups_of(uid));
        match whom {
            Whom::Person(uid) => passes(uid),
            // Whoever is named in the list by themselves is let through or
            // kept out as that says, whatever their group may do.
            Whom::People(gid) => {
                let members = self.people.members(gid).into_iter();
                let named = |uid: &u32| folder.named(Whom::Person(*uid)).is_some();
                members.filter(|uid| !named(uid)).all(passes)
            }
            Whom::Owner | Whom::Group | Whom::Others => true,
        }
    }

    /// Who of `people` do not come through `folder`.
    fn kept_out<'a>(
        &self,
        folder: &Owned,
        people: &'a [(Whom, May)],
    ) -> impl Iterator<Item = Whom> + use<'a, '_> {
        let folder = folder.clone();
        people.iter().map(|&(whom, _)| whom).filter(move |&whom| !self.passes(&folder, whom))
    }

    /// The folders above that are closed to some of `people`: those that the
    /// person can open for them, and those of others.
    #[must_use]
    pub fn closed(&self, people: &[(Whom, May)]) -> (Vec<&Folder>, Vec<&Folder>) {
        let closed = |folder: &&Folder| self.kept_out(&folder.rights, people).next().is_some();
        self.above.iter().filter(closed).partition(|folder| folder.rights.uid == self.me)
    }

    /// Whether each of `folders` is closed to all of `people`.
    #[must_use]
    pub fn keeps_all_out(&self, folders: &[&Folder], people: &[(Whom, May)]) -> bool {
        folders.iter().all(|folder| self.kept_out(&folder.rights, people).count() == people.len())
    }

    /// Whether `whom` needs passage through `folder` for something else that
    /// the person shares in it.
    fn needs(&self, folder: &Folder, whom: Whom) -> bool {
        let people = match whom {
            Whom::Person(uid) => vec![uid],
            Whom::People(gid) => self.people.members(gid),
            Whom::Owner | Whom::Group | Whom::Others => return true,
        };
        let others = self.mine.iter().filter(|mine| mine.path != self.folder.path);
        let mut inside = others.filter(|mine| is_in(&mine.path, &folder.path));
        inside.any(|mine| people.iter().any(|uid| *uid != self.me && mine.with.contains(uid)))
    }

    /// The rights that `folder`, one above, gets once the folder is shared as
    /// it is `wanted` and no longer with those who are `gone`.
    fn passage(&self, folder: &Folder, wanted: &Wanted, gone: &[Whom]) -> Rights {
        let leads_nowhere = |whom: &Whom| {
            folder.rights.named(*whom) == Some(May::Pass) && !self.needs(folder, *whom)
        };
        let out: Vec<Whom> = gone.iter().copied().filter(leads_nowhere).collect();
        let mut then = folder.rights.clone();
        for whom in &out {
            then.forget(*whom);
        }
        let people = if wanted.through { &wanted.people[..] } else { &[] };
        let may: Vec<_> = self.kept_out(&then, people).map(|whom| (whom, May::Pass)).collect();
        let mut others = self.people.others(self.me);
        let closes = !may.is_empty()
            && !others.any(|uid| folder.rights.lets_through(uid, &self.people.groups_of(uid)));
        Rights { may, out, closes, ..Rights::default() }
    }

    /// The work that has the folder be shared with people here as it is
    /// `wanted`; none if it is already.
    #[must_use]
    pub fn work(&self, wanted: &Wanted) -> Option<(Act, Vec<Item>)> {
        let now = self.as_it_is().people;
        let new = wanted.people.iter().filter(|line| !now.contains(line)).copied();
        let gone = now.iter().map(|&(whom, _)| whom);
        let gone: Vec<Whom> =
            gone.filter(|whom| !wanted.people.iter().any(|(of, _)| of == whom)).collect();
        let shared = Rights { may: new.collect(), out: gone.clone(), ..Rights::default() };
        let mut each = Vec::new();
        // Whether the folder that the next is in closes it.
        let mut closes = false;
        for folder in self.above.iter().filter(|folder| folder.rights.uid == self.me) {
            let mut then = Cow::Borrowed(folder);
            if closes {
                then.to_mut().rights.close();
            }
            let rights = self.passage(&then, wanted, &gone);
            closes = rights.closes;
            if rights != Rights::default() {
                each.push((folder, rights));
            }
        }
        // It is there in any case, and first, since the work is said by it.
        let shared = if shared != Rights::default() {
            Rights { inside: true, ..shared }
        } else if each.is_empty() {
            return None;
        } else {
            Rights { may: wanted.people.clone(), ..Rights::default() }
        };
        each.insert(0, (&self.folder, shared));
        let items = each.iter().map(|(folder, _)| folder.item()).collect();
        let each = each.into_iter().map(|(folder, rights)| (folder.path.clone(), rights));
        Some((Act::Share(each.collect()), items))
    }

    /// The words for share(1) that have the folder be shared on the network
    /// as it is `wanted`; none if it is already.
    #[must_use]
    pub fn command(&self, wanted: &Wanted) -> Option<Vec<String>> {
        let now = self.as_it_is();
        if (now.on, wanted.on) == (false, false)
            || now.on && wanted.on && (now.here, &now.network) == (wanted.here, &wanted.network)
        {
            return None;
        }
        let words = |words: &[&str]| words.iter().map(|&word| word.to_owned()).collect();
        let OnNetwork { name, read_only, smb, nfs } = &wanted.network;
        if !wanted.on {
            return Some(end(&now.network.name));
        }
        let mut command: Vec<String> = words(&["set"]);
        command.extend(read_only.then(|| "--read-only".to_owned()));
        command.extend((!smb).then(|| "--no-smb".to_owned()));
        if *nfs {
            command.extend(words(&["--nfs", "here"]));
        }
        // What an administrator said of it elsewhere stays.
        if let Some(share) = self.share() {
            if !share.comment.is_empty() {
                command.extend(words(&["--comment", &share.comment]));
            }
            if *nfs {
                command.extend(share.nfs.iter().flat_map(|of| ["--nfs".to_owned(), of.clone()]));
                command.extend(
                    share.nfs_sec.iter().flat_map(|of| ["--nfs-sec".to_owned(), of.clone()]),
                );
            }
        }
        command.extend(words(&["--", name, &self.folder.path]));
        Some(command)
    }
}

/// The folders that `path` is in, from the outermost.
fn above(path: &str) -> Vec<String> {
    let mut above: Vec<String> =
        std::iter::successors(file_work::split(path), |(folder, _)| file_work::split(folder))
            .map(|(folder, _)| folder.to_owned())
            .collect();
    above.reverse();
    above
}

#[cfg(test)]
mod tests;
