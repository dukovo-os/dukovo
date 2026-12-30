// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A computer's files in memory, for the tests: several drives, any call
//! of which can fail, one of which can be taken out, and each of which
//! forgets what was not written out when the power goes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use acl::{Acl, Entry, NO_ID, Tag};
use file_inside::unpack::{Failed, Out, Unpacking};
use file_work::archive::Unpack;
use file_work::lines;
use file_work::names::Names;
use file_work::plan::{Moment, Seen};
use file_work::said::NotKept;

pub use others::{ELSEWHERE, Others};

use crate::files::{
    Ahead, Dress, Drive, Facts, Files, Held, Kind, Lists, ListsFrom, Marks, NewRights, reach,
};
use crate::why::error;

mod others;

/// xorshift64*: the same numbers for the same seed.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() >> 33) as usize % limit
    }

    pub fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    pub fn of<'a, V>(&mut self, all: &'a [V]) -> &'a V {
        &all[self.below(all.len())]
    }
}

/// What a file or folder holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    File(Vec<u8>),
    Folder(BTreeMap<String, u64>),
    Link(String),
    Special,
}

#[derive(Clone, Debug)]
struct Node {
    what: What,
    links: u64,
    mode: u32,
    owner: (u32, u32),
    accessed: Moment,
    modified: Moment,
    changed: Moment,
    lists: Lists,
    marks: Marks,
    /// When its content was written last, by the count of calls.
    written: u64,
}

type Nodes = BTreeMap<u64, Arc<Node>>;

/// The number of each drive's top folder.
const TOP: u64 = 2;
/// How many files another computer keeps the numbers of: those that were
/// looked at last. It has to be more than a job has in hand at once.
const NUMBERS: usize = 12;

#[derive(Clone, Debug)]
pub struct Disk {
    /// The number of its filesystem, a new one each time it is attached.
    dev: u64,
    /// Where it is attached.
    pub path: String,
    source: &'static str,
    kind: DiskKind,
    /// Its own number.
    pub number: String,
    /// Whether it is there.
    present: bool,
    nodes: Nodes,
    next: u64,
    /// The numbers it gives of files that have another here.
    numbers: BTreeMap<u64, u64>,
    /// What it was asked about last, if it forgets numbers.
    asked: Vec<u64>,
    /// What it held after each change since it was written out, the first
    /// as it was then, by the count of calls.
    past: Vec<(u64, Nodes)>,
    saved: u64,
}

/// What a drive is like.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiskKind {
    pub clones: bool,
    pub removable: bool,
    pub remote: bool,
    /// Whether it is FAT: capitals do not count, no links, rights or owners.
    pub fat: bool,
    /// Another name by which it finds a file with FAT, and the one that it
    /// lists.
    pub also: Option<(&'static str, &'static str)>,
    /// Whether several files are copied at once.
    pub quick: bool,
}

/// What goes wrong at a call.
#[derive(Clone, Copy, Debug)]
pub enum Trouble {
    /// It fails with this error, once.
    Fails(i32),
    /// The drive with this number in [`Computer::disks`] is taken out.
    Gone(usize),
    /// The power goes: [`Model::cut`] has what is left then, and the job
    /// goes on in its own time.
    Cut,
    /// Somebody else changes a file or folder, by chance from this number.
    Others(u64),
    /// Somebody else does this.
    Does(fn(&mut Computer)),
}

#[derive(Clone, Debug)]
pub struct Computer {
    pub disks: Vec<Disk>,
    /// How many calls were made.
    pub calls: u64,
    pub trouble: Option<(u64, Trouble)>,
    pub others: Others,
    /// Whether that came.
    pub came: bool,
    pub rng: Rng,
    now: i64,
    /// The folders that are not the person's: nothing in them can be made,
    /// renamed or removed.
    closed: BTreeSet<(u64, u64)>,
    /// Further folders that lead to a drive of another computer: where each
    /// is, its number, and which of the [`disks`](Computer::disks) it is.
    ways: Vec<(String, u64, usize)>,
    /// Whether a computer that has a folder answers a look at a name from
    /// what it saw first, until somebody opens the file.
    pub keeps_list: bool,
    list: BTreeMap<Handle, Facts>,
    /// The content of a file of which a read gives all but the last byte.
    pub cut_short: Option<Vec<u8>>,
    /// What was read ahead each time: the names, and from which byte on.
    pub ahead: Vec<Vec<(String, u64)>>,
}

/// The files, and the computer as it was when the power went.
pub struct Model {
    computer: Mutex<Computer>,
    pub cut: Mutex<Option<Computer>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Handle {
    dev: u64,
    ino: u64,
}

impl Computer {
    pub fn new(seed: u64) -> Computer {
        let rng = Rng::new(seed);
        Computer {
            disks: Vec::new(),
            calls: 0,
            trouble: None,
            others: Others::default(),
            came: false,
            rng,
            now: 1000,
            closed: BTreeSet::new(),
            ways: Vec::new(),
            keeps_list: false,
            list: BTreeMap::new(),
            cut_short: None,
            ahead: Vec::new(),
        }
    }

    /// Attaches a new empty drive at `path`, a folder that is there but for
    /// the first drive, the system's: its top is not the person's.
    pub fn attach(&mut self, path: &str, source: &'static str, kind: DiskKind) {
        let top = Node { mode: 0o755, ..self.node(What::Folder(BTreeMap::new())) };
        let nodes = Nodes::from([(TOP, Arc::new(top))]);
        let dev = 10 + self.disks.len() as u64;
        let past = vec![(self.calls, nodes.clone())];
        let disk = Disk {
            dev,
            path: path.to_owned(),
            source,
            kind,
            number: format!("number-{dev}"),
            present: true,
            nodes,
            next: 3,
            numbers: BTreeMap::new(),
            asked: Vec::new(),
            past,
            saved: 0,
        };
        self.disks.push(disk);
        if path == "/" {
            self.closed.insert((dev, TOP));
        }
    }

    /// Has the folder at `path` lead to the drive at `to` as well, as a
    /// computer does that is reached by its name and by its address. Each
    /// file has another number there.
    pub fn attach_again(&mut self, path: &str, to: &str) {
        let at = self.disks.iter().position(|disk| disk.path == to).expect("a drive");
        self.ways.push((path.to_owned(), 1000 + self.ways.len() as u64, at));
    }

    /// Has the folder at `path` be somebody else's.
    pub fn close(&mut self, path: &str) {
        let at = self.look(path).expect("it is there");
        self.closed.insert((at.dev, at.ino));
    }

    /// Whether the person may change what is in a folder.
    fn may(&self, folder: Handle) -> io::Result<()> {
        if self.closed.contains(&(folder.dev, folder.ino)) {
            return Err(error(libc::EACCES));
        }
        Ok(())
    }

    /// Whether the person may put something in a folder: nothing can be put
    /// in one that was taken away while it is held open.
    fn may_add(&self, folder: Handle) -> io::Result<()> {
        if self.get(folder)?.links == 0 {
            return Err(error(libc::ENOENT));
        }
        self.may(folder)
    }

    fn node(&mut self, what: What) -> Node {
        let now = self.tick();
        let links = 1;
        let (owner, lists, marks) = ((1000, 1000), Lists::default(), Marks::new());
        let (accessed, modified, changed, written) = (now, now, now, self.calls);
        Node { what, links, mode: 0o600, owner, accessed, modified, changed, lists, marks, written }
    }

    pub fn tick(&mut self) -> Moment {
        self.now += 1;
        Moment(self.now, 5)
    }

    fn disk(&self, dev: u64) -> io::Result<&Disk> {
        self.at(dev).map(|at| &self.disks[at])
    }

    fn at(&self, dev: u64) -> io::Result<usize> {
        let way = self.ways.iter().find(|way| way.1 == dev).map(|way| way.2);
        let at = way.or_else(|| self.disks.iter().position(|disk| disk.dev == dev));
        at.filter(|&at| self.disks[at].present).ok_or_else(|| error(libc::ENXIO))
    }

    fn get(&self, at: Handle) -> io::Result<&Node> {
        let node = self.disk(at.dev)?.nodes.get(&at.ino);
        node.map(|node| &**node).ok_or_else(|| error(libc::ESTALE))
    }

    fn folder(&self, at: Handle) -> io::Result<&BTreeMap<String, u64>> {
        match &self.get(at)?.what {
            What::Folder(names) => Ok(names),
            _ => Err(error(libc::ENOTDIR)),
        }
    }

    /// Changes a file or folder.
    fn change(&mut self, at: Handle, change: impl FnOnce(&mut Node)) -> io::Result<()> {
        self.get(at)?;
        let now = self.tick();
        let disk = self.at(at.dev)?;
        let node = self.disks[disk].nodes.get_mut(&at.ino).expect("it is there");
        let node = Arc::make_mut(node);
        change(node);
        node.changed = now;
        Ok(())
    }

    fn change_names(
        &mut self,
        at: Handle,
        change: impl FnOnce(&mut BTreeMap<String, u64>),
    ) -> io::Result<()> {
        self.folder(at)?;
        let now = self.tick();
        self.change(at, |node| {
            if let What::Folder(names) = &mut node.what {
                change(names);
            }
            node.modified = now;
        })
    }

    /// Keeps what a drive holds after a change, for when the power goes.
    fn note(&mut self, dev: u64) {
        let calls = self.calls;
        if let Ok(at) = self.at(dev) {
            let disk = &mut self.disks[at];
            disk.past.push((calls, disk.nodes.clone()));
        }
    }

    /// Writes a drive out, with every filesystem on it.
    fn save(&mut self, dev: u64) -> io::Result<()> {
        let (at, calls) = (self.at(dev)?, self.calls);
        let source = self.disks[at].source;
        for disk in self.disks.iter_mut().filter(|disk| disk.source == source) {
            disk.past = vec![(calls, disk.nodes.clone())];
            disk.saved = calls;
        }
        Ok(())
    }

    /// Has the drive `source` hold what it may after it lost its power: all
    /// that was written out, and of what came after some of the changes, in
    /// their order. One that is not of the system's own kind may have names
    /// of files whose content never came. Another computer has every name, but
    /// only the content of the files that were saved.
    fn lose_power(&mut self, source: &str) {
        let on_it = |disk: &&mut Disk| disk.source == source;
        let past = self.disks.iter_mut().filter(on_it).flat_map(|disk| disk.past.iter());
        let moments: Vec<u64> = past.map(|&(calls, _)| calls).collect();
        let last = *self.rng.of(&moments);
        let empties = self.rng.one_in(2);
        for disk in self.disks.iter_mut().filter(on_it) {
            if disk.kind.remote {
                for node in disk.nodes.values_mut().filter(|node| node.written > disk.saved) {
                    if let What::File(_) = node.what {
                        Arc::make_mut(node).what = What::File(Vec::new());
                    }
                }
                disk.past = vec![(self.calls, disk.nodes.clone())];
                continue;
            }
            let kept = disk.past.iter().rposition(|&(calls, _)| calls <= last).unwrap_or(0);
            disk.nodes = disk.past.swap_remove(kept).1;
            if empties && disk.kind.removable {
                for node in disk.nodes.values_mut() {
                    if node.written > disk.saved && matches!(node.what, What::File(_)) {
                        Arc::make_mut(node).what = What::File(Vec::new());
                    }
                }
            }
            disk.past = vec![(self.calls, disk.nodes.clone())];
        }
    }

    /// Puts a drive that was taken out back in.
    pub fn put_in(&mut self) {
        for disk in &mut self.disks {
            if !disk.present {
                disk.present = true;
                disk.dev += 100;
            }
        }
    }

    /// Has the drive that is attached at `path` forget all of its numbers, as
    /// a server does that began anew.
    pub fn number_anew(&mut self, path: &str) {
        let at = self.disks.iter().position(|disk| disk.path == path).expect("a drive");
        let nodes: Vec<u64> = self.disks[at].nodes.keys().copied().collect();
        nodes.into_iter().filter(|&ino| ino != TOP).for_each(|ino| self.give_number(at, ino));
        self.disks[at].asked = Vec::new();
    }

    /// Gives a file on the drive `at` a number that none had.
    fn give_number(&mut self, at: usize, ino: u64) {
        let disk = &mut self.disks[at];
        disk.numbers.insert(ino, disk.next);
        disk.next += 1;
    }

    /// The number that a file has to whoever looks at it.
    fn number(&self, at: Handle) -> io::Result<u64> {
        let disk = self.disk(at.dev)?;
        let number = disk.numbers.get(&at.ino).copied().unwrap_or(at.ino);
        Ok(if disk.dev == at.dev { number } else { number + 1_000_000 })
    }

    /// Takes that somebody asks for the numbers of a file. Another computer
    /// has forgotten them if it was asked for enough others since.
    fn ask(&mut self, of: Handle) -> io::Result<()> {
        let at = self.at(of.dev)?;
        if !self.disks[at].kind.remote || of.ino == TOP {
            return Ok(());
        }
        let known = self.disks[at].asked.iter().position(|&ino| ino == of.ino);
        match known {
            Some(known) => _ = self.disks[at].asked.remove(known),
            None => self.give_number(at, of.ino),
        }
        let asked = &mut self.disks[at].asked;
        asked.push(of.ino);
        if asked.len() > NUMBERS {
            asked.remove(0);
        }
        Ok(())
    }

    /// The name in `names` that is `name` to the drive.
    fn known(disk: &Disk, names: &BTreeMap<String, u64>, name: &str) -> Option<String> {
        if disk.kind.fat {
            let is_it = |known: &&String| {
                let is_short = || short_name(known).eq_ignore_ascii_case(name);
                known.eq_ignore_ascii_case(name)
                    || name.contains('~') && is_short()
                    || disk.kind.also == Some((name, known))
            };
            return names.keys().find(is_it).cloned();
        }
        names.contains_key(name).then(|| name.to_owned())
    }

    /// The handle of `name` in the folder `at`, and past a drive that is
    /// attached there.
    fn find(&self, at: Handle, name: &str) -> io::Result<Option<Handle>> {
        let names = self.folder(at)?;
        if file_work::names::is_unread(name) {
            return Ok(None);
        }
        let Some(known) = Computer::known(self.disk(at.dev)?, names, name) else {
            return Ok(None);
        };
        let found = Handle { dev: at.dev, ino: names[&known] };
        let path = self.path_of(found);
        let disks = self.disks.iter().filter(|disk| disk.present);
        let mut tops = disks.map(|disk| (&disk.path, disk.dev)).chain(
            self.ways.iter().filter(|way| self.disks[way.2].present).map(|way| (&way.0, way.1)),
        );
        let over = tops.find(|(top, _)| **top == path);
        Ok(Some(over.map_or(found, |(_, dev)| Handle { dev, ino: TOP })))
    }

    /// The path of a folder where a drive could be attached: two parts deep
    /// at most.
    fn path_of(&self, at: Handle) -> String {
        let Ok(disk) = self.disk(at.dev) else { return String::new() };
        fn search(nodes: &Nodes, from: u64, ino: u64, path: &str, deep: usize) -> Option<String> {
            let What::Folder(names) = &nodes[&from].what else { return None };
            for (name, &at) in names {
                let path = file_work::join(path, name);
                if at == ino {
                    return Some(path);
                }
                if deep > 0
                    && let Some(path) = search(nodes, at, ino, &path, deep - 1)
                {
                    return Some(path);
                }
            }
            None
        }
        if disk.path != "/" {
            return String::new();
        }
        search(&disk.nodes, TOP, at.ino, "/", 1).unwrap_or_default()
    }

    /// The file or folder at `path`.
    pub fn look(&self, path: &str) -> Option<Handle> {
        let mut at = Handle { dev: self.disks[0].dev, ino: TOP };
        for part in path.split('/').filter(|part| !part.is_empty()) {
            at = self.find(at, part).ok()??;
        }
        Some(at)
    }

    pub fn what(&self, path: &str) -> Option<&What> {
        self.get(self.look(path)?).ok().map(|node| &node.what)
    }

    pub fn facts_of(&self, path: &str) -> Option<Facts> {
        let at = self.look(path)?;
        self.facts(at).ok()
    }

    pub fn lists_of(&self, path: &str) -> Option<Lists> {
        self.look(path).and_then(|at| Some(self.get(at).ok()?.lists.clone()))
    }

    /// Makes a file or folder at `path` without any call being counted, and
    /// takes that it is on the drive.
    pub fn put(&mut self, path: &str, what: What) {
        let (above, name) = file_work::split(path).expect("a path");
        if self.look(above).is_none() {
            self.put(above, What::Folder(BTreeMap::new()));
        }
        let above = self.look(above).expect("just made");
        let mode = if matches!(what, What::Folder(_)) { 0o755 } else { 0o644 };
        self.make(above, name, what, mode).expect("nothing is there");
        self.save(above.dev).expect("the drive is there");
    }

    /// Gives the file at `path` another content.
    pub fn write_new(&mut self, path: &str, content: Vec<u8>) {
        let at = self.look(path).expect("it is there");
        let (now, calls) = (self.tick(), self.calls);
        let written = self.change(at, |node| {
            node.what = What::File(content);
            (node.modified, node.written) = (now, calls);
        });
        written.expect("it can be written");
        self.save(at.dev).expect("the drive is there");
    }

    pub fn set_modified(&mut self, path: &str, modified: Moment) {
        let at = self.look(path).expect("it is there");
        self.change(at, |node| node.modified = modified).expect("it is there");
        self.save(at.dev).expect("the drive is there");
    }

    /// Gives what is at `path` to another person and group, with `mode`.
    pub fn give(&mut self, path: &str, owner: (u32, u32), mode: u32) {
        let at = self.look(path).expect("it is there");
        if self.disk(at.dev).expect("the drive is there").kind.fat {
            return;
        }
        let given = self.change(at, |node| {
            (node.owner, node.mode) = (owner, mode);
            node.lists.access = node.lists.access.take().map(|list| set_mode(&list, mode));
        });
        given.expect("it is there");
        self.save(at.dev).expect("the drive is there");
    }

    /// Gives the file at `path` these marks.
    pub fn give_marks(&mut self, path: &str, marks: Marks) {
        let at = self.look(path).expect("it is there");
        self.change(at, |node| node.marks = marks).expect("it is there");
        self.save(at.dev).expect("the drive is there");
    }

    /// The marks of the file at `path`.
    pub fn marks_of(&self, path: &str) -> Marks {
        self.get(self.look(path).expect("it is there")).expect("it is there").marks.clone()
    }

    /// Gives what is at `path` these access lists.
    pub fn give_lists(&mut self, path: &str, lists: Lists) {
        let at = self.look(path).expect("it is there");
        self.change(at, |node| node.lists = lists).expect("it is there");
        self.save(at.dev).expect("the drive is there");
    }

    /// Gives the file at `path` a second name.
    pub fn add(&mut self, path: &str, second: &str) {
        let at = self.look(path).expect("it is there");
        let (above, name) = file_work::split(second).expect("a path");
        let above = self.look(above).expect("a folder");
        self.change(at, |node| node.links += 1).expect("it is there");
        self.change_names(above, |names| {
            names.insert(name.to_owned(), at.ino);
        })
        .expect("a folder");
        self.save(at.dev).expect("the drive is there");
    }

    /// Takes away what is at `path`.
    pub fn take(&mut self, path: &str) {
        let (above, name) = file_work::split(path).expect("a path");
        let above = self.look(above).expect("a folder");
        if let Some(at) = self.look(path) {
            self.change(at, |node| node.links = node.links.saturating_sub(1)).expect("it is there");
        }
        self.change_names(above, |names| {
            names.remove(name);
        })
        .expect("a folder");
        self.save(above.dev).expect("the drive is there");
    }

    fn make(&mut self, at: Handle, name: &str, what: What, mode: u32) -> io::Result<Handle> {
        if self.find(at, name)?.is_some() {
            return Err(error(libc::EEXIST));
        }
        let disk = self.at(at.dev)?;
        let kind = self.disks[disk].kind;
        if kind.fat && Names::Windows.check(name).is_err() {
            return Err(error(libc::EINVAL));
        }
        if kind.fat && matches!(what, What::Link(_)) {
            return Err(error(libc::EOPNOTSUPP));
        }
        let mut node = self.node(what);
        let above = self.get(at)?;
        let inherited = above.lists.inherited.clone();
        // A folder that has it passes its group on, and that it does so.
        let passes_on = above.mode & 0o2000;
        if passes_on != 0 {
            node.owner.1 = above.owner.1;
        }
        let mode = match &inherited {
            _ if kind.fat => 0o700,
            Some(value) if !matches!(node.what, What::Link(_)) => {
                // The list for new files stands in for the umask.
                node.lists = with_mode(value, mode);
                if matches!(node.what, What::Folder(_)) {
                    node.lists.inherited.clone_from(&inherited);
                }
                mode_with(value, mode)
            }
            _ => mode & !0o022,
        };
        let is_folder = matches!(node.what, What::Folder(_));
        let mode = if is_folder && !kind.fat { mode | passes_on } else { mode };
        let disk = &mut self.disks[disk];
        let ino = disk.next;
        disk.next += 1;
        disk.nodes.insert(ino, Arc::new(Node { mode, ..node }));
        self.change_names(at, |names| {
            names.insert(name.to_owned(), ino);
        })?;
        Ok(Handle { dev: at.dev, ino })
    }

    /// Whether the folder `at` is `top`, or somewhere in it on the same drive.
    fn is_in(&self, at: Handle, top: Handle) -> bool {
        let inside = |names: &BTreeMap<String, u64>| {
            names.values().any(|&ino| self.is_in(at, Handle { ino, ..top }))
        };
        at == top || self.folder(top).is_ok_and(inside)
    }

    /// Every file and link, by path, with what it holds, and every folder
    /// with nothing: but for each Trash.
    pub fn tree(&self) -> BTreeMap<String, What> {
        let mut tree = self.everything();
        tree.retain(|path, _| !path.contains("/.Trash-1000") && !path.contains("/.local"));
        tree
    }

    /// The same with each Trash.
    pub fn everything(&self) -> BTreeMap<String, What> {
        fn walk(from: &Computer, at: Handle, path: &str, tree: &mut BTreeMap<String, What>) {
            let Ok(names) = from.folder(at) else { return };
            for name in names.keys() {
                let path = file_work::join(path, name);
                let Ok(Some(at)) = from.find(at, name) else { continue };
                let what = from.get(at).expect("it has a name").what.clone();
                if matches!(what, What::Folder(_)) {
                    walk(from, at, &path, tree);
                    tree.insert(path, What::Folder(BTreeMap::new()));
                } else {
                    tree.insert(path, what);
                }
            }
        }
        let mut tree = BTreeMap::new();
        walk(self, Handle { dev: self.disks[0].dev, ino: TOP }, "/", &mut tree);
        tree
    }

    fn facts(&self, at: Handle) -> io::Result<Facts> {
        let node = self.get(at)?;
        let disk = self.disk(at.dev)?;
        let fat = disk.kind.fat;
        let (kind, size) = match &node.what {
            What::File(content) => (Kind::File, content.len()),
            What::Folder(names) => (Kind::Folder, names.len()),
            What::Link(target) => (Kind::Link, target.len()),
            What::Special => (Kind::Special, 0),
        };
        // FAT keeps its times to two seconds, and none that only the kernel
        // sets.
        let coarse = |Moment(seconds, nanoseconds)| {
            if fat { Moment(seconds - seconds % 2, 0) } else { Moment(seconds, nanoseconds) }
        };
        let modified = coarse(node.modified);
        let changed = if fat { modified } else { node.changed };
        let size = size as u64;
        Ok(Facts {
            seen: Seen {
                dev: at.dev,
                ino: self.number(at)?,
                folder: kind == Kind::Folder,
                size,
                modified,
                changed,
            },
            kind,
            links: node.links,
            held: if size.is_multiple_of(5) { size / 2 } else { size },
            mode: node.mode,
            owner: node.owner,
            accessed: node.accessed,
        })
    }
}

impl Model {
    pub fn new(computer: Computer) -> Model {
        Model { computer: Mutex::new(computer), cut: Mutex::new(None) }
    }

    /// The computer, without a call.
    pub fn now(&self) -> MutexGuard<'_, Computer> {
        self.computer.lock().expect("no test panics with it")
    }

    /// Counts a call, and has the trouble come that comes with it.
    fn call(&self) -> io::Result<MutexGuard<'_, Computer>> {
        let mut computer = self.now();
        computer.calls += 1;
        assert!(computer.calls < 50_000, "the job does not end");
        let Some((at, trouble)) = computer.trouble else { return Ok(computer) };
        if at != computer.calls {
            return Ok(computer);
        }
        computer.came = true;
        match trouble {
            Trouble::Fails(number) => return Err(error(number)),
            Trouble::Gone(disk) => {
                let source = computer.disks[disk].source;
                computer.lose_power(source);
                computer.disks[disk].present = false;
            }
            Trouble::Others(seed) => computer.changed_by_others(seed),
            Trouble::Does(does) => does(&mut computer),
            Trouble::Cut => {
                let mut cut = computer.clone();
                let sources: BTreeSet<_> = cut.disks.iter().map(|disk| disk.source).collect();
                for source in sources {
                    cut.lose_power(source);
                }
                cut.trouble = None;
                *self.cut.lock().expect("no test panics with it") = Some(cut);
            }
        }
        Ok(computer)
    }

    /// A call that changes the drive `dev`.
    fn changing<V>(
        &self,
        dev: u64,
        change: impl FnOnce(&mut Computer) -> io::Result<V>,
    ) -> io::Result<V> {
        let mut computer = self.call()?;
        let changed = change(&mut computer)?;
        computer.note(dev);
        Ok(changed)
    }
}

/// The short name by which a drive with FAT finds the first of those that
/// begin as `name` does.
fn short_name(name: &str) -> String {
    let letters = name.chars().filter(char::is_ascii_alphanumeric).take(6);
    letters.map(|letter| letter.to_ascii_uppercase()).chain("~1".chars()).collect()
}

impl Files for Model {
    type Folder = Handle;
    type File = Handle;

    fn top(&self) -> io::Result<Handle> {
        Ok(Handle { dev: self.call()?.disks[0].dev, ino: TOP })
    }

    fn enter(&self, folder: &Handle, name: &str) -> io::Result<Handle> {
        let computer = self.call()?;
        let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
        computer.folder(at)?;
        Ok(at)
    }

    fn names(&self, folder: &Handle) -> io::Result<Vec<String>> {
        Ok(self.call()?.folder(*folder)?.keys().cloned().collect())
    }

    fn kinds(&self, folder: &Handle) -> io::Result<Vec<(String, Option<Kind>)>> {
        let computer = self.call()?;
        let kinds = computer.folder(*folder)?.iter().map(|(name, &ino)| {
            let kind = computer.facts(Handle { ino, ..*folder }).ok().map(|facts| facts.kind);
            // Some lists have names alone.
            (name.clone(), kind.filter(|_| ino % 4 != 0))
        });
        Ok(kinds.collect())
    }

    fn facts(&self, folder: &Handle, name: &str) -> io::Result<Option<Facts>> {
        let mut computer = self.call()?;
        let Some(at) = computer.find(*folder, name)? else { return Ok(None) };
        computer.ask(at)?;
        let facts = computer.facts(at)?;
        if computer.keeps_list && computer.disk(at.dev)?.kind.remote {
            let Seen { ino, .. } = facts.seen;
            let mut first = *computer.list.entry(at).or_insert(facts);
            first.seen.ino = ino;
            return Ok(Some(first));
        }
        Ok(Some(facts))
    }

    fn facts_of(&self, held: Held<'_, Model>) -> io::Result<Facts> {
        let mut computer = self.call()?;
        computer.ask(of(held))?;
        computer.facts(of(held))
    }

    fn real(&self, path: &str) -> io::Result<String> {
        let mut real = String::from("/");
        for part in path.split('/').filter(|part| !part.is_empty()) {
            let next = file_work::join(&real, part);
            real = match self.now().what(&next) {
                Some(What::Link(target)) => target.clone(),
                _ => next,
            };
        }
        reach(self, &real).map(|_| real)
    }

    fn disks(&self, folders: &[String]) -> BTreeSet<String> {
        folders.iter().map(|folder| self.drive(folder).source).collect()
    }

    fn tops(&self) -> Vec<String> {
        let computer = self.now();
        let here = |disk: &&Disk| disk.present && !disk.kind.remote;
        computer.disks.iter().filter(here).map(|disk| disk.path.clone()).collect()
    }

    fn umask(&self) -> u32 {
        0o022
    }

    fn drive(&self, path: &str) -> Drive {
        let computer = self.now();
        let disks = computer.disks.iter().map(|disk| (&disk.path, disk, disk.source.to_owned()));
        let ways =
            computer.ways.iter().map(|(top, _, at)| (top, &computer.disks[*at], top.clone()));
        let here =
            disks.chain(ways).filter(|(top, disk, _)| disk.present && file_work::is_in(path, top));
        let Some((top, disk, source)) = here.max_by_key(|(top, ..)| top.len()) else {
            return Drive::default();
        };
        let DiskKind { clones, removable, remote, fat, quick, .. } = disk.kind;
        Drive {
            source,
            top: top.clone(),
            clones,
            removable,
            remote,
            spins: !quick,
            names: if fat { Names::Windows } else { Names::Any },
            file_max: fat.then_some(1000),
            number: removable.then(|| disk.number.clone()),
        }
    }

    fn room(&self, _: &Handle) -> Option<u64> {
        None
    }

    fn write_out(&self, folder: &Handle) -> io::Result<()> {
        let mut computer = self.call()?;
        let is_remote = computer.disk(folder.dev)?.kind.remote;
        if is_remote { Ok(()) } else { computer.save(folder.dev) }
    }

    fn save(&self, file: &Handle) -> io::Result<()> {
        let mut computer = self.call()?;
        if !computer.disk(file.dev)?.kind.remote {
            return computer.save(file.dev);
        }
        computer.change(*file, |node| node.written = 0)
    }

    fn make_folder(&self, folder: &Handle, name: &str, mode: u32) -> io::Result<()> {
        let what = What::Folder(BTreeMap::new());
        self.changing(folder.dev, |computer| {
            computer.may_add(*folder)?;
            computer.make(*folder, name, what, mode).map(|_| ())
        })
    }

    fn make_link(&self, folder: &Handle, name: &str, target: &str) -> io::Result<()> {
        let what = What::Link(target.to_owned());
        self.changing(folder.dev, |computer| {
            computer.may_add(*folder)?;
            computer.make(*folder, name, what, 0o777).map(|_| ())
        })
    }

    fn target(&self, folder: &Handle, name: &str) -> io::Result<String> {
        let computer = self.call()?;
        let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
        match &computer.get(at)?.what {
            What::Link(target) => Ok(target.clone()),
            _ => Err(error(libc::EINVAL)),
        }
    }

    fn add_name(&self, folder: &Handle, name: &str, to: &Handle, new: &str) -> io::Result<()> {
        self.changing(to.dev, |computer| {
            let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            if at.dev != to.dev {
                return Err(error(libc::EXDEV));
            }
            computer.may_add(*to)?;
            // A folder has one name, on every drive.
            if computer.disk(at.dev)?.kind.fat || computer.folder(at).is_ok() {
                return Err(error(libc::EPERM));
            }
            if computer.find(*to, new)?.is_some() {
                return Err(error(libc::EEXIST));
            }
            computer.change(at, |node| node.links += 1)?;
            computer.change_names(*to, |names| {
                names.insert(new.to_owned(), at.ino);
            })
        })
    }

    fn rename(&self, folder: &Handle, name: &str, to: &Handle, new: &str) -> io::Result<()> {
        self.changing(to.dev, |computer| {
            let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            if at.dev != folder.dev {
                return Err(error(libc::EBUSY));
            }
            if at.dev != to.dev {
                return Err(error(libc::EXDEV));
            }
            computer.may(*folder)?;
            computer.may_add(*to)?;
            if folder != to {
                // A folder's own `..` changes.
                computer.may(at)?;
            }
            // Another may have moved the one into the other meanwhile.
            if computer.is_in(*to, at) {
                return Err(error(libc::EINVAL));
            }
            let disk = computer.disk(at.dev)?;
            if disk.kind.fat && Names::Windows.check(new).is_err() {
                return Err(error(libc::EINVAL));
            }
            if computer.find(*to, new)?.is_some_and(|there| there != at || new == name) {
                return Err(error(libc::EEXIST));
            }
            let known = Computer::known(computer.disk(at.dev)?, computer.folder(*folder)?, name);
            let known = known.expect("it was found");
            computer.change_names(*folder, |names| {
                names.remove(&known);
            })?;
            computer.change_names(*to, |names| {
                names.insert(new.to_owned(), at.ino);
            })?;
            if computer.disk(at.dev)?.kind.fat {
                // Its number is where its name is on the drive, and the new
                // name is there before the old one goes.
                let disk = computer.at(at.dev)?;
                computer.give_number(disk, at.ino);
            }
            computer.change(at, |_| ())
        })
    }

    fn replace(&self, folder: &Handle, new: &str, name: &str) -> io::Result<()> {
        self.now().others_wait();
        self.changing(folder.dev, |computer| {
            let at = computer.find(*folder, new)?.ok_or_else(|| error(libc::ENOENT))?;
            let there = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            computer.may(*folder)?;
            if computer.folder(there).is_ok() {
                return Err(error(libc::EISDIR));
            }
            computer.change(there, |node| node.links -= 1)?;
            computer.change_names(*folder, |names| {
                names.remove(new);
                names.insert(name.to_owned(), at.ino);
            })?;
            computer.change(at, |_| ())
        })
    }

    fn remove(&self, folder: &Handle, name: &str) -> io::Result<()> {
        self.now().others_wait();
        self.changing(folder.dev, |computer| {
            let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            computer.may(*folder)?;
            if computer.folder(at).is_ok() {
                return Err(error(libc::EISDIR));
            }
            let known = Computer::known(computer.disk(at.dev)?, computer.folder(*folder)?, name);
            let known = known.expect("it was found");
            computer.change(at, |node| node.links -= 1)?;
            computer.change_names(*folder, |names| {
                names.remove(&known);
            })
        })
    }

    fn remove_folder(&self, folder: &Handle, name: &str) -> io::Result<()> {
        self.changing(folder.dev, |computer| {
            let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            if at.dev != folder.dev {
                return Err(error(libc::EBUSY));
            }
            computer.may(*folder)?;
            if !computer.folder(at)?.is_empty() {
                return Err(error(libc::ENOTEMPTY));
            }
            computer.change(at, |node| node.links = 0)?;
            let known = Computer::known(computer.disk(at.dev)?, computer.folder(*folder)?, name);
            let known = known.expect("it was found");
            computer.change_names(*folder, |names| {
                names.remove(&known);
            })
        })
    }

    fn open(&self, folder: &Handle, name: &str) -> io::Result<Handle> {
        let computer = self.call()?;
        let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
        match computer.get(at)?.what {
            What::File(_) => Ok(at),
            What::Folder(_) => Err(error(libc::EISDIR)),
            _ => Err(error(libc::ELOOP)),
        }
    }

    fn create(&self, folder: &Handle, name: &str, mode: u32) -> io::Result<Handle> {
        let what = What::File(Vec::new());
        self.changing(folder.dev, |computer| {
            computer.may_add(*folder)?;
            computer.make(*folder, name, what, mode)
        })
    }

    fn append(&self, folder: &Handle, name: &str, lines: &[u8]) -> io::Result<()> {
        self.changing(folder.dev, |computer| {
            computer.may_add(*folder)?;
            let at = match computer.find(*folder, name)? {
                Some(at) => at,
                None => computer.make(*folder, name, What::File(Vec::new()), 0o600)?,
            };
            let (now, calls) = (computer.tick(), computer.calls);
            computer.change(at, |node| {
                if let What::File(content) = &mut node.what {
                    if content.last().is_some_and(|last| *last != b'\n') {
                        content.push(b'\n');
                    }
                    content.extend(lines);
                }
                (node.modified, node.written) = (now, calls);
            })
        })?;
        // The power can go in between.
        self.call()?.save(folder.dev)
    }

    fn read(&self, file: &Handle, at: u64, to: &mut [u8]) -> io::Result<usize> {
        let computer = self.call()?;
        let What::File(content) = &computer.get(*file)?.what else {
            return Err(error(libc::EISDIR));
        };
        let is_cut = computer.cut_short.as_ref() == Some(content);
        let content = &content[..content.len() - usize::from(is_cut)];
        let rest = content.get(at as usize..).unwrap_or_default();
        // Fewer bytes than were asked for are no end.
        let len = rest.len().min(to.len()).min(6);
        to[..len].copy_from_slice(&rest[..len]);
        Ok(len)
    }

    fn read_ahead(&self, next: &[Ahead<'_, Model>], _: u64, _: &AtomicBool) {
        let next = next.iter().map(|next| (next.name.to_owned(), next.at));
        self.now().ahead.push(next.collect());
    }

    fn write(&self, file: &Handle, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.changing(file.dev, |computer| {
            let (now, calls) = (computer.tick(), computer.calls);
            computer.change(*file, |node| {
                if let What::File(content) = &mut node.what {
                    let (at, end) = (at as usize, at as usize + bytes.len());
                    content.resize(content.len().max(end), 0);
                    content[at..end].copy_from_slice(bytes);
                }
                (node.modified, node.written) = (now, calls);
            })
        })
    }

    fn set_size(&self, file: &Handle, size: u64) -> io::Result<()> {
        self.changing(file.dev, |computer| {
            computer.change(*file, |node| {
                if let What::File(content) = &mut node.what {
                    content.resize(size as usize, 0);
                }
            })
        })
    }

    fn forget(&self, _: &Handle) -> io::Result<()> {
        self.call().map(drop)
    }

    fn share_data(&self, from: &Handle, to: &Handle) -> io::Result<()> {
        self.changing(to.dev, |computer| {
            let (one, other) = (computer.disk(from.dev)?, computer.disk(to.dev)?);
            if !(one.kind.clones && one.source == other.source) {
                return Err(error(libc::EXDEV));
            }
            let What::File(content) = &computer.get(*from)?.what else {
                return Err(error(libc::EINVAL));
            };
            let (content, now, calls) = (content.clone(), computer.tick(), computer.calls);
            computer.change(*to, |node| {
                node.what = What::File(content);
                (node.modified, node.written) = (now, calls);
            })
        })
    }

    fn dress(
        &self,
        from: Option<Held<'_, Model>>,
        to: Held<'_, Model>,
        dress: &Dress,
    ) -> io::Result<Vec<NotKept>> {
        let to = of(to);
        self.changing(to.dev, |computer| {
            let mut lists = computer.get(to)?.lists.clone();
            if dress.lists == ListsFrom::SourceAlone {
                lists = Lists::default();
            }
            if let Some(from) = from.filter(|_| dress.lists != ListsFrom::Folder) {
                // One that the old file does not have stays as it is.
                let Lists { access, inherited } = computer.get(of(from))?.lists.clone();
                lists.access = access.or(lists.access);
                lists.inherited = inherited.or(lists.inherited);
            }
            computer.wear(to, dress, lists)
        })
    }

    fn become_like(&self, from: &Handle, to: &Handle) -> io::Result<()> {
        self.changing(to.dev, |computer| {
            let from = computer.get(*from)?.clone();
            computer.change(*to, |node| {
                (node.owner, node.mode) = (from.owner, from.mode);
                (node.lists, node.marks) = (from.lists, from.marks);
            })
        })
    }

    fn sync(&self, held: Held<'_, Model>) -> io::Result<()> {
        self.call()?.save(of(held).dev)
    }

    fn dress_link(&self, folder: &Handle, name: &str, dress: &Dress) -> io::Result<Vec<NotKept>> {
        self.changing(folder.dev, |computer| {
            let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            computer.wear(at, dress, Lists::default())
        })
    }

    fn inherited(&self, folder: &Handle) -> io::Result<Option<Vec<u8>>> {
        Ok(self.call()?.get(*folder)?.lists.inherited.clone())
    }

    fn marks(&self, file: &Handle) -> io::Result<Marks> {
        Ok(self.call()?.get(*file)?.marks.clone())
    }

    fn mark(&self, file: &Handle, marks: &Marks) -> io::Result<()> {
        self.changing(file.dev, |computer| {
            let keeps = !computer.disk(file.dev)?.kind.fat;
            computer.change(*file, |node| {
                if keeps {
                    node.marks.clone_from(marks);
                }
            })
        })
    }

    fn lists(&self, folder: &Handle, name: &str) -> io::Result<Lists> {
        let computer = self.call()?;
        let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
        Ok(computer.get(at)?.lists.clone())
    }

    fn set_rights(
        &self,
        folder: &Handle,
        name: &str,
        id: (u64, u64),
        rights: &NewRights,
    ) -> io::Result<()> {
        self.changing(folder.dev, |computer| {
            let at = computer.find(*folder, name)?.ok_or_else(|| error(libc::ENOENT))?;
            if computer.facts(at)?.id() != id {
                return Err(error(libc::ESTALE));
            }
            if computer.disk(at.dev)?.kind.fat {
                return Err(error(libc::EPERM));
            }
            computer.change(at, |node| {
                node.owner.0 = rights.owner.unwrap_or(node.owner.0);
                node.owner.1 = rights.group.unwrap_or(node.owner.1);
                node.mode = rights.mode;
                node.lists = rights.lists.clone();
            })
        })
    }

    /// The archives of the tests are what a worker says of them, after a
    /// line with their password if they have one.
    fn unpack(&self, file: &Handle, _: &str, how: Unpack) -> io::Result<Unpacking> {
        let What::File(mut said) = self.call()?.get(*file)?.what.clone() else {
            return Err(error(libc::EISDIR));
        };
        if said.starts_with(b"locked ") {
            let end = said.iter().position(|&byte| byte == b'\n').expect("a password has an end");
            let password = String::from_utf8_lossy(&said[7..end]).into_owned();
            let failed = match how.password {
                None => Some(Failed::Locked),
                Some(given) => (given.0 != password).then_some(Failed::WrongPassword),
            };
            said.drain(..=end);
            if failed.is_some() {
                said.clear();
                lines::write(&mut said, &Out::Over(failed)).expect("a list takes it");
            }
        }
        let (here, mut there) = UnixStream::pair()?;
        // It is gone when the job is done with it.
        thread::spawn(move || there.write_all(&said));
        Ok(Unpacking::played(here))
    }

    fn now(&self) -> Moment {
        let computer = Model::now(self);
        Moment(computer.now, 5)
    }

    fn wall_clock(&self) -> String {
        "2026-12-23T17:04:09".into()
    }

    fn worked(&self) -> Duration {
        Duration::ZERO
    }

    fn random(&self) -> u32 {
        self.now().rng.next() as u32
    }
}

impl Computer {
    fn wear(&mut self, at: Handle, dress: &Dress, lists: Lists) -> io::Result<Vec<NotKept>> {
        let fat = self.disk(at.dev)?.kind.fat;
        self.change(at, |node| {
            (node.accessed, node.modified) = (dress.accessed, dress.modified);
            if !fat {
                node.mode = dress.mode;
                node.owner = dress.owner.unwrap_or(node.owner);
                node.lists = lists;
                node.lists.access =
                    node.lists.access.take().map(|list| set_mode(&list, dress.mode));
            }
        })?;
        Ok(if fat { vec![NotKept::Rights] } else { Vec::new() })
    }
}

/// The access list `value` once a file that has it was given `mode`, as the
/// kernel does it.
pub fn set_mode(value: &[u8], mode: u32) -> Vec<u8> {
    let mut list = Acl::from_value(value).expect("a list");
    let limit = if list.mask().is_some() { Tag::Mask } else { Tag::GroupObj };
    for (tag, shift) in [(Tag::UserObj, 6), (limit, 3), (Tag::Other, 0)] {
        list.set(Entry { tag, id: NO_ID, perm: (mode >> shift & 7) as u8 });
    }
    list.to_value()
}

/// The permissions of what is made with `mode` in a folder that has the list
/// `value` for it.
fn mode_with(value: &[u8], mode: u32) -> u32 {
    let list = Acl::from_value(value).expect("a list");
    let perm = |tag| list.get(tag, NO_ID).map_or(0, |entry| u32::from(entry.perm));
    let group = list.mask().map_or_else(|| perm(Tag::GroupObj), u32::from);
    (perm(Tag::UserObj) << 6 | group << 3 | perm(Tag::Other)) & mode
}

/// The access list of the same, if that says more than its permissions.
fn with_mode(value: &[u8], mode: u32) -> Lists {
    let access = set_mode(value, mode_with(value, mode));
    let is_base = Acl::from_value(&access).expect("a list").is_base();
    Lists { access: (!is_base).then_some(access), inherited: None }
}

fn of(held: Held<'_, Model>) -> Handle {
    match held {
        Held::File(at) | Held::Folder(at) => *at,
    }
}
