// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The whole way of a request: a kernel at the other end of a socket pair,
//! which writes Linux's FUSE messages and reads the answers, and places in
//! memory.

use std::collections::{BTreeMap, HashMap};
use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixDatagram;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::nodes::LAST;
use crate::{
    Begins, Changes, Errno, FileAttr, FileType, Files, Listed, Made, ROOT, Space, Tree, Who,
    folder, serve,
};

const DANA: Who = Who { uid: 1000, gid: 1000 };
const FIRST: u64 = 1 << 40;

mod op {
    pub const LOOKUP: u32 = 1;
    pub const FORGET: u32 = 2;
    pub const GETATTR: u32 = 3;
    pub const SETATTR: u32 = 4;
    pub const MKDIR: u32 = 9;
    pub const UNLINK: u32 = 10;
    pub const OPEN: u32 = 14;
    pub const READ: u32 = 15;
    pub const WRITE: u32 = 16;
    pub const STATFS: u32 = 17;
    pub const RELEASE: u32 = 18;
    pub const INIT: u32 = 26;
    pub const READDIR: u32 = 28;
    pub const CREATE: u32 = 35;
    pub const RENAME2: u32 = 45;
}

/// The kernel's side of a connection.
struct Kernel {
    socket: UnixDatagram,
    last: u64,
    /// Answers that came while another was waited for.
    early: HashMap<u64, Result<Vec<u8>, Errno>>,
    server: Option<JoinHandle<()>>,
}

impl Kernel {
    fn new(tree: &Tree) -> Kernel {
        let (socket, theirs) = UnixDatagram::pair().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let tree = tree.clone();
        let server = Some(thread::spawn(move || {
            serve(&tree, OwnedFd::from(theirs), Begins::New).unwrap();
        }));
        let mut kernel = Kernel { socket, last: 0, early: HashMap::new(), server };
        let body = [7_u32, 31, 0, 1 << 5 | 1 << 6 | 1 << 22].map(u32::to_le_bytes).concat();
        kernel.call(op::INIT, 0, &body).unwrap();
        kernel
    }

    /// Sends a request and gives its number.
    fn send(&mut self, operation: u32, node: u64, body: &[u8]) -> u64 {
        self.last += 2;
        let length = u32::try_from(40 + body.len()).unwrap();
        let mut bytes = [length, operation].map(u32::to_le_bytes).concat();
        bytes.extend([self.last, node].map(u64::to_le_bytes).concat());
        bytes.extend([1000_u32, 1000, 7, 0].map(u32::to_le_bytes).concat());
        bytes.extend_from_slice(body);
        self.socket.send(&bytes).unwrap();
        self.last
    }

    fn answer(&mut self, number: u64) -> Result<Vec<u8>, Errno> {
        loop {
            if let Some(answer) = self.early.remove(&number) {
                return answer;
            }
            let mut buffer = vec![0; 2 << 20];
            let length = self.socket.recv(&mut buffer).expect("no answer in ten seconds");
            let error = i32::from_le_bytes(buffer[4..8].try_into().unwrap());
            let answered = u64::from_le_bytes(buffer[8..16].try_into().unwrap());
            let body = buffer[16..length].to_vec();
            self.early.insert(answered, if error == 0 { Ok(body) } else { Err(-error) });
        }
    }

    fn call(&mut self, operation: u32, node: u64, body: &[u8]) -> Result<Vec<u8>, Errno> {
        let number = self.send(operation, node, body);
        self.answer(number)
    }

    fn look_up(&mut self, folder: u64, name: &str) -> Result<u64, Errno> {
        self.call(op::LOOKUP, folder, &named(&[], &[name])).map(|entry| word(&entry, 0))
    }

    fn find(&mut self, path: &[&str]) -> u64 {
        path.iter().fold(ROOT, |at, name| self.look_up(at, name).unwrap())
    }

    /// The names of folder `node` that one answer gives, and the cursor
    /// after them.
    fn list(&mut self, node: u64, cursor: u64) -> Result<(Vec<String>, u64), Errno> {
        let mut body = [0; 40];
        body[8..16].copy_from_slice(&cursor.to_le_bytes());
        body[16..20].copy_from_slice(&8192_u32.to_le_bytes());
        let answer = self.call(op::READDIR, node, &body)?;
        let (mut names, mut cursor, mut at) = (Vec::new(), cursor, 0);
        while at < answer.len() {
            cursor = word(&answer, at + 8);
            let length = u32::from_le_bytes(answer[at + 16..at + 20].try_into().unwrap()) as usize;
            let name = &answer[at + 24..at + 24 + length];
            names.push(String::from_utf8(name.to_vec()).unwrap());
            at += (24 + length).next_multiple_of(8);
        }
        Ok((names, cursor))
    }

    fn create(&mut self, folder: u64, name: &str) -> Result<(u64, u64), Errno> {
        let flags = (libc::O_CREAT | libc::O_RDWR).unsigned_abs();
        let body = [flags, 0o100_644, 0, 0].map(u32::to_le_bytes).concat();
        // The answer has the entry, 128 bytes, then the handle.
        let made = self.call(op::CREATE, folder, &named(&body, &[name]))?;
        Ok((word(&made, 0), word(&made, 128)))
    }

    fn write(&mut self, node: u64, handle: u64, data: &[u8]) -> Result<Vec<u8>, Errno> {
        let mut body = [handle, 0].map(u64::to_le_bytes).concat();
        body.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
        body.resize(40, 0);
        body.extend_from_slice(data);
        self.call(op::WRITE, node, &body)
    }

    fn read(&mut self, node: u64, handle: u64) -> Result<Vec<u8>, Errno> {
        let mut body = [handle, 0].map(u64::to_le_bytes).concat();
        body.extend(4096_u32.to_le_bytes());
        body.resize(40, 0);
        self.call(op::READ, node, &body)
    }

    fn rename(&mut self, from: (u64, &str), to: (u64, &str), flags: u32) -> Result<(), Errno> {
        let mut body = to.0.to_le_bytes().to_vec();
        body.extend(flags.to_le_bytes());
        body.extend([0; 4]);
        self.call(op::RENAME2, from.0, &named(&body, &[from.1, to.1])).map(drop)
    }

    fn forget(&mut self, node: u64, count: u64) {
        self.send(op::FORGET, node, &count.to_le_bytes());
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        // What is no request ends the server.
        self.socket.send(&[0]).unwrap();
        let ended = self.server.take().unwrap().join();
        assert!(ended.is_ok() || thread::panicking());
    }
}

/// `body`, then names that each end in a NUL.
fn named(body: &[u8], names: &[&str]) -> Vec<u8> {
    let mut body = body.to_vec();
    for name in names {
        body.extend_from_slice(name.as_bytes());
        body.push(0);
    }
    body
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

/// The mode in the answer to a `GETATTR`.
fn mode(answer: &[u8]) -> u32 {
    u32::from_le_bytes(answer[76..80].try_into().unwrap())
}

/// What a test sees of a place: the calls it had, but for what lets go.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn add(&self, what: impl Into<String>) {
        self.0.lock().unwrap().push(what.into());
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// A place with one folder of files.
struct Memory {
    log: Log,
    files: BTreeMap<OsString, (u64, Vec<u8>)>,
    last: u64,
    /// Waited for before each look for `slow`, and what comes of it.
    gate: Option<Receiver<Result<(), Errno>>>,
}

impl Memory {
    fn with(names: &[&str]) -> (Memory, Log) {
        let log = Log::default();
        let mut place = Memory { log: log.clone(), files: BTreeMap::new(), last: 9, gate: None };
        for name in names {
            place.last += 1;
            place.files.insert((*name).into(), (place.last, Vec::new()));
        }
        (place, log)
    }

    fn gated(mut self) -> (Memory, Sender<Result<(), Errno>>) {
        let (open, gate) = channel();
        self.gate = Some(gate);
        (self, open)
    }

    fn named(&self, node: u64) -> Result<&OsString, Errno> {
        self.files.iter().find(|(_, file)| file.0 == node).map(|(name, _)| name).ok_or(libc::ENOENT)
    }

    fn file(node: u64, size: usize) -> FileAttr {
        let kind = FileType::RegularFile;
        FileAttr { ino: node, size: size as u64, kind, ..folder(DANA, 0o640) }
    }

    fn data(&mut self, node: u64) -> Result<&mut Vec<u8>, Errno> {
        let mut files = self.files.values_mut();
        files.find(|file| file.0 == node).map(|file| &mut file.1).ok_or(libc::EBADF)
    }
}

impl Files for Memory {
    fn look_up(&mut self, who: Who, _: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        assert_eq!(who, DANA);
        self.log.add(format!("look up {}", name.display()));
        if name == "slow"
            && let Some(gate) = &self.gate
        {
            gate.recv().unwrap()?;
        }
        let (node, data) = self.files.get(name).ok_or(libc::ENOENT)?;
        Ok(Self::file(*node, data.len()))
    }

    fn forget(&mut self, node: u64, count: u64) {
        self.log.add(format!("forget {node} {count}"));
    }

    fn look_through(&mut self, _: Who, node: u64, handle: u64) -> Result<FileAttr, Errno> {
        self.log.add(format!("look through {handle}"));
        Ok(Self::file(node, 0))
    }

    fn attributes(&mut self, _: Who, node: u64) -> Result<FileAttr, Errno> {
        self.log.add(format!("attributes {node}"));
        if node == ROOT {
            return Ok(folder(DANA, 0o751));
        }
        let size = self.data(node)?.len();
        Ok(Self::file(node, size))
    }

    fn set(&mut self, _: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        let size = usize::try_from(changes.size.ok_or(libc::EPERM)?).unwrap();
        self.data(node)?.resize(size, 0);
        Ok(Self::file(node, size))
    }

    fn make(
        &mut self,
        _: Who,
        _: u64,
        name: &OsStr,
        made: Made<'_>,
        mode: u32,
    ) -> Result<FileAttr, Errno> {
        self.log.add(format!("make {} {made:?} {mode:o}", name.display()));
        Ok(FileAttr { ino: 1234, ..folder(DANA, 0o700) })
    }

    fn remove(&mut self, _: Who, _: u64, name: &OsStr, _: bool) -> Result<(), Errno> {
        self.files.remove(name).map(drop).ok_or(libc::ENOENT)
    }

    fn rename(
        &mut self,
        _: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        assert_eq!((from.0, to.0), (ROOT, ROOT));
        if !replace && self.files.contains_key(to.1) {
            return Err(libc::EEXIST);
        }
        let file = self.files.remove(from.1).ok_or(libc::ENOENT)?;
        self.files.insert(to.1.to_owned(), file);
        Ok(())
    }

    fn open(&mut self, _: Who, node: u64, _: i32) -> Result<u64, Errno> {
        self.named(node).map(|_| node)
    }

    fn create(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        _: u32,
        _: i32,
    ) -> Result<(FileAttr, u64), Errno> {
        assert_eq!(folder, ROOT);
        self.last += 1;
        self.files.insert(name.to_owned(), (self.last, Vec::new()));
        Ok((Self::file(self.last, 0), self.last))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        let from = usize::try_from(offset).unwrap();
        Ok(self.data(handle)?.iter().skip(from).take(size as usize).copied().collect())
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        let from = usize::try_from(offset).unwrap();
        let file = self.data(handle)?;
        file.resize(file.len().max(from + data.len()), 0);
        file[from..from + data.len()].copy_from_slice(data);
        Ok(u32::try_from(data.len()).unwrap())
    }

    fn sync(&mut self, _: u64) -> Result<(), Errno> {
        Ok(())
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        self.log.add(format!("close {handle}"));
        if self.named(handle)? == "full" { Err(libc::EDQUOT) } else { Ok(()) }
    }

    fn list(&mut self, _: Who, node: u64) -> Result<Vec<Listed>, Errno> {
        self.log.add(format!("list {node}"));
        let kind = FileType::RegularFile;
        Ok(self.files.keys().map(|name| Listed { name: name.clone(), kind }).collect())
    }

    fn space(&mut self, _: Who, node: u64) -> Result<Space, Errno> {
        Ok(Space { blocks: 100, free: node, ..Space::default() })
    }

    fn end(&mut self) {
        self.log.add("end");
    }
}

fn tree_with(path: &[&str], place: Memory) -> Tree {
    let tree = Tree::new(DANA, FIRST);
    tree.put(path, Box::new(place)).unwrap();
    tree
}

#[test]
fn a_place_is_asked_only_when_somebody_looks_into_it() {
    let (media, log) = Memory::with(&["a", "b"]);
    let tree = tree_with(&["nas", "media"], media);
    let mut kernel = Kernel::new(&tree);
    assert_eq!(kernel.list(ROOT, 0).unwrap().0, ["nas"]);
    let nas = kernel.look_up(ROOT, "nas").unwrap();
    assert!(nas >= FIRST);
    assert_eq!(kernel.list(nas, 0).unwrap().0, ["media"]);
    let media = kernel.look_up(nas, "media").unwrap();
    let folder = kernel.call(op::GETATTR, nas, &[0; 16]).unwrap();
    assert_eq!(mode(&folder), 0o040_500);
    let root = kernel.call(op::GETATTR, media, &[0; 16]).unwrap();
    assert_eq!(mode(&root), 0o040_700);
    assert_eq!(kernel.look_up(nas, "photos"), Err(libc::ENOENT));
    assert!(log.take().is_empty());
    assert_eq!(kernel.list(media, 0).unwrap().0, ["a", "b"]);
    assert_eq!(log.take(), ["list 1"]);
}

#[test]
fn a_look_at_an_open_file_says_by_which_handle() {
    let (media, log) = Memory::with(&[]);
    let tree = tree_with(&["media"], media);
    let mut kernel = Kernel::new(&tree);
    let media = kernel.look_up(ROOT, "media").unwrap();
    let (file, handle) = kernel.create(media, "new").unwrap();
    let through = [1, handle].map(u64::to_le_bytes).concat();
    let looked = kernel.call(op::GETATTR, file, &through).unwrap();
    assert_eq!(word(&looked, 16), file);
    assert_eq!(log.take(), [format!("look through {handle}")]);
    kernel.call(op::GETATTR, file, &[0; 16]).unwrap();
    // Without one, the place is asked by its own number of the file.
    assert_eq!(log.take(), ["attributes 10"]);
}

#[test]
fn a_place_has_a_thread_only_once_somebody_looks_into_it() {
    let tree = Tree::new(DANA, FIRST);
    let [media, photos] = ["media", "photos"].map(|name| {
        let (files, _) = Memory::with(&["a"]);
        tree.put(&["nas", name], Box::new(files)).unwrap()
    });
    let is_at_work = |id| tree.lock().place(id).unwrap().is_at_work();
    let mut kernel = Kernel::new(&tree);
    let folder = kernel.find(&["nas", "media"]);
    kernel.find(&["nas", "photos"]);
    assert_eq!([media, photos].map(is_at_work), [false, false]);
    kernel.look_up(folder, "a").unwrap();
    assert_eq!([media, photos].map(is_at_work), [true, false]);
    // One that nobody looked into ends its files all the same.
    let began = std::time::Instant::now();
    tree.end(Duration::from_secs(10));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_file_is_made_written_read_renamed_and_removed() {
    let (media, log) = Memory::with(&["there"]);
    let tree = tree_with(&["nas", "media"], media);
    let mut kernel = Kernel::new(&tree);
    let media = kernel.find(&["nas", "media"]);
    let (file, handle) = kernel.create(media, "new").unwrap();
    kernel.write(file, handle, b"hello").unwrap();
    assert_eq!(kernel.read(file, handle).unwrap(), b"hello");
    let mut size = [0; 88];
    size[0] = 1 << 3;
    size[16] = 2;
    let shorter = kernel.call(op::SETATTR, file, &size).unwrap();
    assert_eq!((word(&shorter, 16), word(&shorter, 24)), (file, 2));
    // The kernel's flag for a rename that replaces nothing is heeded, and
    // one that nobody here knows is refused.
    let to = |name| (media, name);
    assert_eq!(kernel.rename(to("new"), to("there"), 1), Err(libc::EEXIST));
    assert_eq!(kernel.rename(to("new"), to("there"), 2), Err(libc::EINVAL));
    kernel.rename(to("new"), to("there"), 0).unwrap();
    let mut release = handle.to_le_bytes().to_vec();
    release.resize(24, 0);
    kernel.call(op::RELEASE, file, &release).unwrap();
    kernel.call(op::UNLINK, media, &named(&[], &["there"])).unwrap();
    assert_eq!(kernel.look_up(media, "there"), Err(libc::ENOENT));
    assert_eq!(log.take(), [format!("close {handle}"), "look up there".into()]);
}

#[test]
fn a_file_whose_end_was_not_written_is_told_of_by_nobody_but_the_log() {
    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let (media, _) = Memory::with(&[]);
    let tree = tree_with(&["media"], media).reports(|why| TOLD.lock().unwrap().push(why.into()));
    let mut kernel = Kernel::new(&tree);
    let media = kernel.look_up(ROOT, "media").unwrap();
    for name in ["good", "full"] {
        let (file, handle) = kernel.create(media, name).unwrap();
        let mut release = handle.to_le_bytes().to_vec();
        release.resize(24, 0);
        kernel.call(op::RELEASE, file, &release).unwrap();
    }
    // The place does one thing after the other: this comes after both.
    kernel.look_up(media, "good").unwrap();
    let told = TOLD.lock().unwrap();
    assert_eq!(told.len(), 1);
    assert!(told[0].starts_with("the end of a file may not have been written: "));
}

#[test]
fn how_much_room_there_is_is_asked_of_the_place() {
    let (media, _) = Memory::with(&["a"]);
    let tree = tree_with(&["nas", "media"], media);
    let mut kernel = Kernel::new(&tree);
    let media = kernel.find(&["nas", "media"]);
    let file = kernel.look_up(media, "a").unwrap();
    for (node, its) in [(media, ROOT), (file, 10)] {
        let room = kernel.call(op::STATFS, node, &[]).unwrap();
        assert_eq!((word(&room, 0), word(&room, 8)), (100, its));
    }
    assert_eq!(kernel.call(op::STATFS, ROOT, &[]), Err(libc::EOPNOTSUPP), "there is none above");
}

#[test]
fn nothing_is_made_or_moved_above_the_places() {
    let (media, log) = Memory::with(&["a"]);
    let tree = tree_with(&["nas", "media"], media);
    let (photos, _) = Memory::with(&[]);
    tree.put(&["nas", "photos"], Box::new(photos)).unwrap();
    let mut kernel = Kernel::new(&tree);
    let nas = kernel.look_up(ROOT, "nas").unwrap();
    let mkdir = named(&[0; 8], &["new"]);
    assert_eq!(kernel.call(op::MKDIR, nas, &mkdir), Err(libc::EACCES));
    assert_eq!(kernel.create(nas, "new"), Err(libc::EACCES));
    let media = kernel.look_up(nas, "media").unwrap();
    let photos = kernel.look_up(nas, "photos").unwrap();
    assert_eq!(kernel.rename((media, "a"), (nas, "a"), 0), Err(libc::EACCES));
    assert_eq!(kernel.rename((media, "a"), (photos, "a"), 0), Err(libc::EXDEV));
    assert_eq!(kernel.call(op::SETATTR, media, &[0; 88]), Err(libc::EPERM));
    assert!(log.take().is_empty());
}

#[test]
fn a_place_that_hangs_holds_up_only_who_looks_there() {
    let (hangs, open) = Memory::with(&["slow"]).0.gated();
    let tree = tree_with(&["nas", "media"], hangs);
    tree.put(&["other"], Box::new(Memory::with(&["a"]).0)).unwrap();
    let mut kernel = Kernel::new(&tree);
    let media = kernel.find(&["nas", "media"]);
    let waiting = kernel.send(op::LOOKUP, media, &named(&[], &["slow"]));
    let other = kernel.look_up(ROOT, "other").unwrap();
    assert_eq!(kernel.list(other, 0).unwrap().0, ["a"]);
    assert!(tree.idle().is_zero());
    open.send(Ok(())).unwrap();
    kernel.answer(waiting).unwrap();
}

#[test]
fn who_waits_behind_a_lost_computer_fails_with_the_first() {
    let (place, log) = Memory::with(&["slow", "a"]);
    let (place, open) = place.gated();
    let tree = tree_with(&["nas", "media"], place);
    let mut kernel = Kernel::new(&tree);
    let media = kernel.find(&["nas", "media"]);
    let first = kernel.send(op::LOOKUP, media, &named(&[], &["slow"]));
    let behind = [(); 3].map(|()| kernel.send(op::LOOKUP, media, &named(&[], &["a"])));
    // All were taken once a later request of another folder is answered.
    kernel.look_up(ROOT, "nas").unwrap();
    open.send(Err(libc::ETIMEDOUT)).unwrap();
    for number in [first, behind[0], behind[1], behind[2]] {
        assert_eq!(kernel.answer(number), Err(libc::ETIMEDOUT));
    }
    assert_eq!(log.take(), ["look up slow"]);
    // The next one tries again.
    kernel.look_up(media, "a").unwrap();
    // An error that is about one file is that file's alone.
    let first = kernel.send(op::LOOKUP, media, &named(&[], &["slow"]));
    let next = kernel.send(op::LOOKUP, media, &named(&[], &["a"]));
    open.send(Err(libc::EACCES)).unwrap();
    assert_eq!(kernel.answer(first), Err(libc::EACCES));
    kernel.answer(next).unwrap();
}

#[test]
fn a_tree_is_idle_once_the_kernel_holds_nothing_of_it() {
    let (media, log) = Memory::with(&["a"]);
    let tree = tree_with(&["nas", "media"], media);
    let mut kernel = Kernel::new(&tree);
    let nas = kernel.look_up(ROOT, "nas").unwrap();
    let media = kernel.look_up(nas, "media").unwrap();
    let file = kernel.look_up(media, "a").unwrap();
    assert_eq!(kernel.look_up(media, "a").unwrap(), file, "one file has one number");
    kernel.forget(nas, 1);
    kernel.forget(media, 1);
    kernel.forget(file, 1);
    kernel.list(ROOT, 0).unwrap();
    assert!(tree.idle().is_zero(), "the file was given twice");
    kernel.forget(file, 1);
    kernel.list(ROOT, 0).unwrap();
    thread::sleep(Duration::from_millis(5));
    assert!(!tree.idle().is_zero());
    tree.end(Duration::from_secs(5));
    assert_eq!(log.take(), ["look up a", "look up a", "end"]);
}

#[test]
fn a_place_that_is_taken_away_fails_what_is_open_there() {
    let (media, log) = Memory::with(&["a"]);
    let tree = Tree::new(DANA, FIRST);
    let id = tree.put(&["nas", "media"], Box::new(media)).unwrap();
    let mut kernel = Kernel::new(&tree);
    let media = kernel.find(&["nas", "media"]);
    let file = kernel.look_up(media, "a").unwrap();
    // Nothing goes on or below a place, or where a folder is.
    let another = || Box::new(Memory::with(&[]).0);
    assert!(tree.put(&["nas", "media"], another()).is_none());
    assert!(tree.put(&["nas", "media", "x"], another()).is_none());
    assert!(tree.put(&["nas"], another()).is_none());
    for name in ["", "..", "a/b", &"x".repeat(1025)] {
        assert!(tree.put(&["nas", name], another()).is_none());
    }
    tree.take_away(id);
    assert_eq!(kernel.read(file, 10), Err(libc::ESTALE));
    assert_eq!(kernel.list(media, 0), Err(libc::ESTALE));
    assert_eq!(kernel.list(ROOT, 0).unwrap().0, Vec::<String>::new(), "nor is its folder there");
    // A new one there is another place, though its files have the numbers.
    tree.put(&["nas", "media"], another()).unwrap();
    assert_ne!(kernel.find(&["nas", "media"]), media);
    assert_eq!(kernel.read(file, 10), Err(libc::ESTALE));
    drop(kernel);
    // Its thread ends it when it comes to it: the tree, which has it no
    // more, waits for the new place alone.
    let until = Instant::now() + Duration::from_secs(5);
    while log.count() < 2 && Instant::now() < until {
        thread::sleep(Duration::from_millis(1));
    }
    tree.end(Duration::from_secs(5));
    assert_eq!(log.take(), ["look up a", "end"]);
}

#[test]
fn a_long_listing_passes_over_nothing_while_its_files_go() {
    let names: Vec<String> = (0..700).map(|i| format!("file-{i:04}")).collect();
    let (media, log) = Memory::with(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let tree = tree_with(&["media"], media);
    let mut kernel = Kernel::new(&tree);
    let media = kernel.look_up(ROOT, "media").unwrap();
    let (mut found, mut cursor) = (Vec::new(), 0);
    loop {
        let (some, next) = kernel.list(media, cursor).unwrap();
        if some.is_empty() {
            break;
        }
        for name in &some {
            kernel.call(op::UNLINK, media, &named(&[], &[name])).unwrap();
        }
        found.extend(some);
        cursor = next;
    }
    assert_eq!(found, names);
    assert_eq!(log.take(), ["list 1"], "it is asked for once");
}

#[test]
fn a_mount_of_one_place_keeps_its_numbers_and_its_root() {
    let (share, log) = Memory::with(&["a"]);
    let tree = Tree::alone(Box::new(share));
    let mut kernel = Kernel::new(&tree);
    let root = kernel.call(op::GETATTR, ROOT, &[0; 16]).unwrap();
    assert_eq!(mode(&root), 0o040_751);
    let file = kernel.look_up(ROOT, "a").unwrap();
    assert_eq!(file, 10);
    kernel.forget(file, 3);
    let open = kernel.call(op::OPEN, file, &[0; 8]).unwrap();
    assert_eq!(word(&open, 0), 10);
    assert_eq!(log.take(), ["attributes 1", "look up a"], "a file looked at again is the same one");
    for other in 0..LAST as u64 {
        kernel.forget(100 + other, 1);
    }
    kernel.call(op::GETATTR, ROOT, &[0; 16]).unwrap();
    assert_eq!(log.take(), ["forget 10 3", "attributes 1"]);
}

#[test]
fn a_name_is_given_to_the_place_as_it_is() {
    let (share, log) = Memory::with(&[]);
    let tree = Tree::alone(Box::new(share));
    let mut kernel = Kernel::new(&tree);
    let mut mkdir = 0o040_755_u32.to_le_bytes().to_vec();
    mkdir.extend(0o022_u32.to_le_bytes());
    mkdir.extend_from_slice(OsStr::from_bytes(b"f\xe9te\0").as_bytes());
    kernel.call(op::MKDIR, ROOT, &mkdir).unwrap();
    assert_eq!(log.take(), ["make f\u{fffd}te Folder 755"]);
}
