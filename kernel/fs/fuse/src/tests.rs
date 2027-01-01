// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests: a filesystem in memory, served from a thread as a program
//! would serve it, through a connection the tests mount.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::thread;

use radix_vfs::mem::KArc;
use radix_vfs::{Access, Error, FileSystem, Kind, NodeRef, Slice, SliceMut, want};

use crate::abi::{self, Attr, Entry, InHeader, OutHeader, Reader, Writer, errno, op};
use crate::{Caller, Connection, DeviceError, FuseFs, Hooks, Wake};

thread_local! {
    /// What the next waits of this thread end with once the flag is set,
    /// as a signal or a stop would.
    static CUT: Cell<Option<(Wake, &'static AtomicBool)>> = const { Cell::new(None) };
    /// A flag set once a wait of this thread has ended so.
    static CUT_SEEN: Cell<Option<&'static AtomicBool>> = const { Cell::new(None) };
}

fn wait(_key: usize, ready: &dyn Fn() -> bool, signals: bool) -> Wake {
    loop {
        if ready() {
            return Wake::Ready;
        }
        if let Some((how, flag)) = CUT.with(Cell::get)
            && flag.load(Ordering::Acquire)
            && (how == Wake::Stop || signals)
        {
            if let Some(seen) = CUT_SEEN.with(Cell::get) {
                seen.store(true, Ordering::Release);
            }
            return how;
        }
        thread::yield_now();
    }
}

static CLOCK: AtomicU64 = AtomicU64::new(1);

fn setup() {
    crate::set_hooks(Hooks {
        wait,
        wake: |_| {},
        caller: || Caller { uid: 1000, gid: 1000, pid: 42, thread: 43 },
        now: || CLOCK.fetch_add(1, Ordering::Relaxed),
    });
}

/// A node of the memory filesystem.
#[derive(Clone, Default)]
struct MemNode {
    mode: u32,
    data: Vec<u8>,
    children: BTreeMap<Vec<u8>, u64>,
    /// How many names the kernel holds of it.
    lookups: u64,
}

/// The memory filesystem, and what the tests look at.
#[derive(Default)]
struct Mem {
    nodes: HashMap<u64, MemNode>,
    next: u64,
    next_fh: u64,
    open: u64,
    /// The `WRITE` sizes seen.
    writes: Vec<u32>,
    /// The minor version to answer `INIT` with, and the most a write
    /// takes.
    minor: u32,
    max_write: u32,
    /// The requests seen, by operation.
    seen: Vec<u32>,
    /// Requests left unanswered, by number.
    held: Vec<u64>,
    hold: Option<u32>,
    /// How many seconds the kernel may keep the attributes an answer
    /// gives: 0 for those that change at any time, as linuxd's of a
    /// process's files.
    kept_for: u64,
    /// The error to answer `RENAME2` with, as a program that cannot tell
    /// whether a name is there does.
    no_rename_new: Option<i32>,
    /// The error it answers an operation on extended attributes with.
    attributes: i32,
    /// The error it answers `GETATTR` with, if it does.
    no_look: Option<i32>,
    /// The open files that `GETATTR` named, 0 for none.
    looked_through: Vec<u64>,
}

fn attr(id: u64, n: &MemNode) -> Attr {
    Attr {
        ino: id,
        size: n.data.len() as u64,
        mode: n.mode,
        nlink: 1,
        uid: 1000,
        gid: 1000,
        mtime: 1_700_000_000,
        mtimensec: 5,
        ..Attr::default()
    }
}

fn name(r: &mut Reader<'_>) -> Vec<u8> {
    let rest = r.rest();
    let end = rest.iter().position(|&b| b == 0).unwrap();
    let n = rest[..end].to_vec();
    r.take(end + 1).unwrap();
    n
}

impl Mem {
    fn new(minor: u32, max_write: u32) -> Mem {
        let attributes = errno::ENOSYS;
        let mut m = Mem { next: 2, minor, max_write, kept_for: 1, attributes, ..Mem::default() };
        m.nodes.insert(
            abi::ROOT,
            MemNode { mode: abi::file_type::DIRECTORY | 0o755, ..MemNode::default() },
        );
        m
    }

    fn entry(&mut self, id: u64) -> Vec<u8> {
        let node = self.nodes.get_mut(&id).unwrap();
        node.lookups += 1;
        let e = Entry {
            nodeid: id,
            attr_valid: self.kept_for,
            attr: attr(id, node),
            ..Entry::default()
        };
        let mut w = Writer::with_capacity(128).unwrap();
        e.write(&mut w).unwrap();
        w.0.clone()
    }

    fn make(&mut self, parent: u64, name: Vec<u8>, mode: u32) -> Result<u64, i32> {
        let dir = self.nodes.get_mut(&parent).ok_or(errno::ENOENT)?;
        if dir.children.contains_key(&name) {
            return Err(errno::EEXIST);
        }
        let id = self.next;
        self.next += 1;
        dir.children.insert(name, id);
        self.nodes.insert(id, MemNode { mode, ..MemNode::default() });
        Ok(id)
    }

    /// Answers one request: the answer's data, or an error number; none
    /// for a request without an answer.
    fn answer(&mut self, h: &InHeader, body: &[u8]) -> Option<Result<Vec<u8>, i32>> {
        let mut r = Reader::new(body);
        let id = h.nodeid;
        Some(match h.opcode {
            op::INIT => {
                let mut w = Writer::with_capacity(64).unwrap();
                w.u32(7).unwrap().u32(self.minor).unwrap().u32(0).unwrap().u32(0).unwrap();
                w.bytes(&[0; 4]).unwrap().u32(self.max_write).unwrap();
                Ok(w.0.clone())
            }
            op::FORGET => {
                let n = r.u64().unwrap();
                let node = self.nodes.get_mut(&id).unwrap();
                assert!(node.lookups >= n, "forgot more names than were given");
                node.lookups -= n;
                return None;
            }
            op::INTERRUPT => return None,
            op::LOOKUP => {
                let n = name(&mut r);
                match self.nodes[&id].children.get(&n) {
                    Some(&child) => Ok(self.entry(child)),
                    None => Err(errno::ENOENT),
                }
            }
            op::GETATTR | op::SETATTR => {
                if h.opcode == op::GETATTR {
                    let names_one = r.u32().unwrap() & abi::GETATTR_FH != 0;
                    r.u32().unwrap();
                    let fh = r.u64().unwrap();
                    self.looked_through.push(if names_one { fh } else { 0 });
                    if let Some(errno) = self.no_look {
                        return Some(Err(errno));
                    }
                }
                if h.opcode == op::SETATTR {
                    let valid = r.u32().unwrap();
                    r.take(12).unwrap();
                    let size = r.u64().unwrap();
                    if valid & abi::set::SIZE != 0 {
                        self.nodes.get_mut(&id).unwrap().data.resize(size as usize, 0);
                    }
                }
                let mut w = Writer::with_capacity(104).unwrap();
                w.u64(self.kept_for).unwrap().u32(0).unwrap().u32(0).unwrap();
                attr(id, &self.nodes[&id]).write(&mut w).unwrap();
                Ok(w.0.clone())
            }
            op::MKDIR => {
                let mode = r.u32().unwrap();
                r.u32().unwrap();
                let n = name(&mut r);
                self.make(id, n, abi::file_type::DIRECTORY | mode).map(|c| self.entry(c))
            }
            op::CREATE | op::MKNOD => {
                let first = r.u32().unwrap();
                let second = r.u32().unwrap();
                r.take(8).unwrap();
                let mode = if h.opcode == op::CREATE { second } else { first };
                let n = name(&mut r);
                self.make(id, n, mode).map(|c| {
                    let mut e = self.entry(c);
                    if h.opcode == op::CREATE {
                        self.next_fh += 1;
                        self.open += 1;
                        e.extend_from_slice(&self.next_fh.to_le_bytes());
                        e.extend_from_slice(&[0; 8]);
                    }
                    e
                })
            }
            op::SYMLINK => {
                let n = name(&mut r);
                let target = name(&mut r);
                self.make(id, n, abi::file_type::LINK | 0o777).map(|c| {
                    self.nodes.get_mut(&c).unwrap().data = target;
                    self.entry(c)
                })
            }
            op::READLINK => Ok(self.nodes[&id].data.clone()),
            op::OPEN | op::OPENDIR => {
                self.next_fh += 1;
                self.open += 1;
                let mut a = self.next_fh.to_le_bytes().to_vec();
                a.extend_from_slice(&[0; 8]);
                Ok(a)
            }
            op::RELEASE | op::RELEASEDIR => {
                self.open -= 1;
                Ok(Vec::new())
            }
            op::READ => {
                r.u64().unwrap();
                let at = r.u64().unwrap() as usize;
                let size = r.u32().unwrap() as usize;
                let data = &self.nodes[&id].data;
                let start = at.min(data.len());
                Ok(data[start..(start + size).min(data.len())].to_vec())
            }
            op::WRITE => {
                r.u64().unwrap();
                let at = r.u64().unwrap() as usize;
                let size = r.u32().unwrap();
                r.take(20).unwrap();
                self.writes.push(size);
                let data = &mut self.nodes.get_mut(&id).unwrap().data;
                let bytes = r.rest();
                assert_eq!(bytes.len(), size as usize);
                if data.len() < at + bytes.len() {
                    data.resize(at + bytes.len(), 0);
                }
                data[at..at + bytes.len()].copy_from_slice(bytes);
                Ok([size.to_le_bytes(), [0; 4]].concat())
            }
            op::READDIR => {
                r.u64().unwrap();
                let at = r.u64().unwrap() as usize;
                let mut w = Writer::with_capacity(4096).unwrap();
                let children: Vec<(Vec<u8>, u64)> =
                    self.nodes[&id].children.iter().map(|(n, &c)| (n.clone(), c)).collect();
                for (i, (n, c)) in children.iter().enumerate().skip(at) {
                    let t = (self.nodes[c].mode & abi::file_type::MASK) >> 12;
                    w.u64(*c).unwrap().u64(i as u64 + 1).unwrap().u32(n.len() as u32).unwrap();
                    w.u32(t).unwrap().bytes(n).unwrap();
                    let pad = (24 + n.len()).next_multiple_of(8) - (24 + n.len());
                    w.bytes(&[0; 8][..pad]).unwrap();
                }
                Ok(w.0.clone())
            }
            op::UNLINK | op::RMDIR => {
                let n = name(&mut r);
                let Some(&child) = self.nodes[&id].children.get(&n) else {
                    return Some(Err(errno::ENOENT));
                };
                let is_dir =
                    self.nodes[&child].mode & abi::file_type::MASK == abi::file_type::DIRECTORY;
                if is_dir != (h.opcode == op::RMDIR) {
                    return Some(Err(if is_dir { errno::EISDIR } else { errno::ENOTDIR }));
                }
                self.nodes.get_mut(&id).unwrap().children.remove(&n);
                Ok(Vec::new())
            }
            op::RENAME => {
                let to_dir = r.u64().unwrap();
                let from = name(&mut r);
                let to = name(&mut r);
                let child = self.nodes.get_mut(&id).unwrap().children.remove(&from).unwrap();
                self.nodes.get_mut(&to_dir).unwrap().children.insert(to, child);
                Ok(Vec::new())
            }
            op::RENAME2 => {
                if let Some(errno) = self.no_rename_new {
                    return Some(Err(errno));
                }
                let to_dir = r.u64().unwrap();
                assert_eq!(r.u32().unwrap(), abi::RENAME_NOREPLACE);
                assert_eq!(r.u32().unwrap(), 0);
                let from = name(&mut r);
                let to = name(&mut r);
                if self.nodes[&to_dir].children.contains_key(&to) {
                    return Some(Err(errno::EEXIST));
                }
                let child = self.nodes.get_mut(&id).unwrap().children.remove(&from).unwrap();
                self.nodes.get_mut(&to_dir).unwrap().children.insert(to, child);
                Ok(Vec::new())
            }
            op::STATFS => {
                let mut w = Writer::with_capacity(80).unwrap();
                // What is below its root is on another drive.
                w.u64(if id == abi::ROOT { 100 } else { 200 })
                    .unwrap()
                    .u64(60)
                    .unwrap()
                    .u64(50)
                    .unwrap()
                    .u64(10)
                    .unwrap()
                    .u64(5)
                    .unwrap();
                w.u32(4096).unwrap().u32(255).unwrap().u32(4096).unwrap().bytes(&[0; 28]).unwrap();
                Ok(w.0.clone())
            }
            op::SETXATTR | op::GETXATTR | op::LISTXATTR | op::REMOVEXATTR => Err(self.attributes),
            _ => Err(errno::ENOSYS),
        })
    }
}

fn reply(conn: &Connection, unique: u64, answer: Result<Vec<u8>, i32>) {
    let (error, data) = match answer {
        Ok(data) => (0, data),
        Err(e) => (-e, Vec::new()),
    };
    let len = (abi::OUT_HEADER + data.len()) as u32;
    let mut w = Writer::with_capacity(len as usize).unwrap();
    OutHeader { len, error, unique }.write(&mut w).unwrap();
    w.bytes(&data).unwrap();
    assert_eq!(conn.write(&Slice(&w.0)), Ok(len as usize));
}

/// Serves `mem` on `conn` until the mount goes.
fn serve(conn: KArc<Connection>, mem: Arc<StdMutex<Mem>>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = vec![0u8; crate::max_request()];
        loop {
            let n = match conn.read(&mut SliceMut(&mut buf), false) {
                Ok(n) => n,
                Err(DeviceError::NoDevice) => return,
                Err(err) => panic!("read: {err:?}"),
            };
            let mut r = Reader::new(&buf[..n]);
            let h = InHeader::read(&mut r).unwrap();
            assert_eq!(h.len as usize, n);
            let mut m = mem.lock().unwrap();
            m.seen.push(h.opcode);
            if m.hold == Some(h.opcode) {
                m.held.push(h.unique);
                continue;
            }
            let answer = m.answer(&h, r.rest());
            drop(m);
            if let Some(answer) = answer {
                reply(&conn, h.unique, answer);
            }
        }
    })
}

fn mounted(
    minor: u32,
    max_write: u32,
) -> (KArc<FuseFs>, Arc<StdMutex<Mem>>, thread::JoinHandle<()>) {
    setup();
    let conn = Connection::new().unwrap();
    let fs = FuseFs::mount(&conn, false).unwrap();
    let mem = Arc::new(StdMutex::new(Mem::new(minor, max_write)));
    let server = serve(conn, mem.clone());
    (fs, mem, server)
}

const RW: Access = Access { owner: 1000, group: 1000, mode: 0o644 };

fn names(dir: &NodeRef) -> Vec<(String, Kind)> {
    let mut found = Vec::new();
    dir.list(0, &mut |_, name, kind| {
        found.push((name.to_string(), kind));
        true
    })
    .unwrap();
    found
}

#[test]
fn files_are_made_written_read_listed_and_removed() {
    let (fs, mem, server) = mounted(31, 1 << 20);
    let root = fs.root();
    assert_eq!(root.lookup("missing").err(), Some(Error::NotFound));
    let dir = root.create("docs", Kind::Directory, Access { mode: 0o755, ..RW }).unwrap();
    let file = dir.create("note", Kind::File, RW).unwrap();
    assert_eq!(file.write(0, &Slice(b"hello, ")).unwrap(), 7);
    assert_eq!(file.write(radix_vfs::APPEND, &Slice(b"world")).unwrap(), 5);
    let mut back = [0u8; 32];
    assert_eq!(file.read(0, &mut SliceMut(&mut back)).unwrap(), 12);
    assert_eq!(&back[..12], b"hello, world");
    let stat = file.stat();
    assert_eq!((stat.kind, stat.size, stat.modified), (Kind::File, 12, 1_700_000_000_000_000_005));
    assert_eq!(file.access(), RW);
    // The same node for the same file, while it lives.
    let again = dir.lookup("note").unwrap();
    assert!(KArc::ptr_eq(&again, &file));
    let link = dir.make_link("to-note", "note", RW).unwrap();
    let mut target = [0u8; 16];
    assert_eq!(link.read_link(&mut SliceMut(&mut target)).unwrap(), 4);
    assert_eq!(&target[..4], b"note");
    assert_eq!(
        names(&dir),
        vec![("note".to_string(), Kind::File), ("to-note".to_string(), Kind::Symlink)]
    );
    dir.rename("note", &*root, "moved").unwrap();
    assert!(dir.lookup("note").is_err());
    file.set_size(5).unwrap();
    assert_eq!(file.stat().size, 5);
    let info = fs.info();
    assert_eq!((info.block_size, info.blocks, info.free), (4096, 100, 50));
    assert_eq!(fs.info_at(&*file).blocks, 200);
    assert_eq!(fs.info_at(&*root).blocks, 100);
    root.remove("moved").unwrap();
    dir.remove("to-note").unwrap();
    // A directory goes with RMDIR, after UNLINK says it is one.
    root.remove("docs").unwrap();
    assert!(mem.lock().unwrap().seen.ends_with(&[op::UNLINK, op::RMDIR]));
    drop((file, again, link, dir));
    // Extended attributes: the program has none, and is asked once.
    assert_eq!(root.get_attribute(b"user.x").err(), Some(Error::NotSupported));
    assert_eq!(root.get_attribute(b"user.x").err(), Some(Error::NotSupported));
    assert_eq!(mem.lock().unwrap().seen.iter().filter(|&&o| o == op::GETXATTR).count(), 1);
    drop(root);
    drop(fs);
    server.join().unwrap();
    let m = mem.lock().unwrap();
    // Every name given back, every file closed.
    assert!(m.nodes.values().all(|n| n.lookups == 0), "names not forgotten");
    assert_eq!(m.open, 0);
}

#[test]
fn a_rename_that_replaces_nothing_is_the_programs_to_make() {
    let (fs, mem, server) = mounted(31, 4096);
    let root = fs.root();
    let dir = root.create("docs", Kind::Directory, Access { mode: 0o755, ..RW }).unwrap();
    let moving = root.create("moving", Kind::File, RW).unwrap();
    let there = dir.create("there", Kind::File, RW).unwrap();
    there.write(0, &Slice(b"kept")).unwrap();
    assert_eq!(root.move_entry("moving", &*dir, "there", false), Err(Error::Exists));
    assert_eq!(there.stat().size, 4);
    root.move_entry("moving", &*dir, "moved", false).unwrap();
    assert!(KArc::ptr_eq(&dir.lookup("moved").unwrap(), &moving));
    assert!(root.lookup("moving").is_err());
    assert!(!mem.lock().unwrap().seen.contains(&op::RENAME));
    // Programs without the request, and with it but not the flag.
    for errno in [errno::ENOSYS, errno::EINVAL] {
        mem.lock().unwrap().no_rename_new = Some(errno);
        assert_eq!(dir.move_entry("moved", &*root, "back", false), Err(Error::NotSupported));
    }
    assert!(dir.lookup("moved").is_ok());
    drop((there, moving, dir, root));
    drop(fs);
    server.join().unwrap();
}

#[test]
fn a_program_without_an_operation_on_attributes_is_asked_once_and_one_that_refuses_each_time() {
    let (fs, mem, server) = mounted(31, 4096);
    let file = fs.root().create("log", Kind::File, RW).unwrap();
    let asked = |opcode| mem.lock().unwrap().seen.iter().filter(|&&o| o == opcode).count();
    let write = || radix_vfs::owners::remove_privileges(&*file).unwrap();
    // Refusals of a name or of the file.
    for refusal in [errno::EOPNOTSUPP, errno::EACCES, errno::ENODATA] {
        mem.lock().unwrap().attributes = refusal;
        let before = asked(op::GETXATTR);
        write();
        write();
        assert_eq!(asked(op::GETXATTR), before + 2, "errno {refusal}");
    }
    mem.lock().unwrap().attributes = errno::ENOSYS;
    let before = asked(op::GETXATTR);
    write();
    write();
    assert_eq!(asked(op::GETXATTR), before + 1);
    // The others may still be there.
    let set = || file.set_attribute(b"user.x", b"1", radix_vfs::Setting::Either).err();
    assert_eq!((set(), set()), (Some(Error::NotSupported), Some(Error::NotSupported)));
    assert_eq!(asked(op::SETXATTR), 1);
    drop(file);
    drop(fs);
    server.join().unwrap();
}

#[test]
fn the_attributes_kept_are_read_without_asking_the_program() {
    let (fs, mem, server) = mounted(31, 4096);
    mem.lock().unwrap().kept_for = 0;
    let file = fs.root().create("status", Kind::File, RW).unwrap();
    file.write(0, &Slice(b"State: R")).unwrap();
    let asked = || mem.lock().unwrap().seen.iter().filter(|&&o| o == op::GETATTR).count();
    let before = asked();
    // What CREATE said: the program is not asked, though nothing it says
    // may be kept.
    let kept = file.stat_kept();
    assert_eq!((kept.kind, kept.size), (Kind::File, 0));
    assert_eq!(asked(), before);
    assert_eq!(file.stat().size, 8);
    assert_eq!(asked(), before + 1);
    assert_eq!(file.stat_kept().size, 8);
    assert_eq!(asked(), before + 1);
    drop(file);
    drop(fs);
    server.join().unwrap();
}

/// The size that a program sees which looks at `file`, holding it open if
/// `is_open`.
fn looked(file: &NodeRef, is_open: bool) -> u64 {
    file.ask(is_open).unwrap();
    file.stat_kept().size
}

#[test]
fn a_look_through_an_open_file_asks_the_program_by_that_file() {
    let (fs, mem, server) = mounted(31, 4096);
    mem.lock().unwrap().kept_for = 1000;
    drop(fs.root().create("copied", Kind::File, RW).unwrap());
    let file = fs.root().lookup("copied").unwrap();
    let id = mem.lock().unwrap().nodes[&abi::ROOT].children[b"copied".as_slice()];
    let grow = || mem.lock().unwrap().nodes.get_mut(&id).unwrap().data.push(b'x');
    let asked = || std::mem::take(&mut mem.lock().unwrap().looked_through);
    grow();
    // Nothing is open yet, and what the program said is good for a while.
    assert_eq!((looked(&file, true), looked(&file, false)), (0, 0));
    assert_eq!(asked(), []);
    file.open(want::READ).unwrap();
    let fh = mem.lock().unwrap().next_fh;
    assert_eq!(looked(&file, true), 1);
    grow();
    assert_eq!(looked(&file, true), 2);
    assert_eq!(asked(), [fh, fh]);
    assert_eq!((looked(&file, false), file.stat().size), (2, 2));
    assert_eq!(asked(), []);
    drop(file);
    drop(fs);
    server.join().unwrap();
}

#[test]
fn a_look_at_a_file_that_cannot_be_reached_fails() {
    let (fs, mem, server) = mounted(31, 4096);
    mem.lock().unwrap().kept_for = 0;
    let file = fs.root().create("far", Kind::File, RW).unwrap();
    for (errno, error) in [
        (errno::ENOTCONN, Error::NotConnected),
        (errno::ESTALE, Error::Io),
        (errno::EIO, Error::Io),
    ] {
        mem.lock().unwrap().no_look = Some(errno);
        assert_eq!(file.ask(true).err(), Some(error));
        assert_eq!(file.ask(false).err(), Some(error));
    }
    // A program that does not know a file without a name has gone nowhere.
    mem.lock().unwrap().no_look = Some(errno::ENOENT);
    assert_eq!(looked(&file, true), 0);
    mem.lock().unwrap().no_look = None;
    drop(file);
    drop(fs);
    server.join().unwrap();
}

#[test]
fn a_listed_name_that_is_a_path_fails_the_listing() {
    let (fs, mem, server) = mounted(31, 4096);
    fs.root().create("plain", Kind::File, RW).map(drop).unwrap();
    assert_eq!(names(&fs.root()), [("plain".to_string(), Kind::File)]);
    // One that is no text is listed as far as it can be read.
    {
        let mut m = mem.lock().unwrap();
        let id = m.nodes[&abi::ROOT].children[b"plain".as_slice()];
        m.nodes.get_mut(&abi::ROOT).unwrap().children.insert(b"br\xfcn".to_vec(), id);
    }
    let listed = names(&fs.root());
    assert!(listed.contains(&("br\u{fffd}n".to_string(), Kind::File)), "{listed:?}");
    // The program lists a name that would lead a walker out of the mount.
    {
        let mut m = mem.lock().unwrap();
        let id = m.nodes[&abi::ROOT].children[b"plain".as_slice()];
        m.nodes.get_mut(&abi::ROOT).unwrap().children.insert(b"../out".to_vec(), id);
    }
    assert_eq!(fs.root().list(0, &mut |_, _, _| true).err(), Some(Error::Io));
    drop(fs);
    server.join().unwrap();
}

#[test]
fn an_open_asks_the_program_to_open_a_file_once_for_each_way_and_a_directory_never() {
    let (fs, mem, server) = mounted(31, 4096);
    let dir = fs.root().create("docs", Kind::Directory, Access { mode: 0o755, ..RW }).unwrap();
    // CREATE opened the file to write, which the node keeps.
    let file = dir.create("note", Kind::File, RW).unwrap();
    let opens = || mem.lock().unwrap().seen.iter().filter(|&&o| o == op::OPEN).count();
    let before = opens();
    assert!(dir.open(want::READ).unwrap().is_none());
    assert_eq!(opens(), before);
    assert!(file.open(want::READ | want::WRITE).unwrap().is_none());
    assert_eq!(opens(), before + 1);
    assert!(file.open(want::READ).unwrap().is_none());
    assert_eq!(opens(), before + 1);
    drop((file, dir));
    drop(fs);
    server.join().unwrap();
}

#[test]
fn writes_are_split_as_init_says() {
    // A program of 7.19, as fuser is by default: no pages in its answer,
    // so 32 pages a request at most, and its own 16 KiB.
    let (fs, mem, server) = mounted(19, 16 * 1024);
    let file = fs.root().create("big", Kind::File, RW).unwrap();
    let data = vec![7u8; 40 * 1024];
    assert_eq!(file.write(0, &Slice(&data)).unwrap(), data.len());
    assert_eq!(mem.lock().unwrap().writes, vec![16384, 16384, 8192]);
    let mut back = vec![0u8; 50 * 1024];
    assert_eq!(file.read(0, &mut SliceMut(&mut back)).unwrap(), data.len());
    assert_eq!(&back[..data.len()], &data[..]);
    drop(file);
    drop(fs);
    server.join().unwrap();
}

#[test]
fn an_older_protocol_is_refused() {
    let (fs, _mem, server) = mounted(11, 4096);
    assert_eq!(fs.root().lookup("x").err(), Some(Error::NotConnected));
    drop(fs);
    server.join().unwrap();
}

#[test]
fn a_lost_program_fails_the_calls() {
    setup();
    let conn = Connection::new().unwrap();
    let fs = FuseFs::mount(&conn, false).unwrap();
    // A second mount of the same connection is refused.
    assert_eq!(FuseFs::mount(&conn, false).err().map(|_| ()), Some(()));
    let mem = Arc::new(StdMutex::new(Mem::new(31, 4096)));
    mem.lock().unwrap().hold = Some(op::LOOKUP);
    let server = serve(conn.clone(), mem.clone());
    let root = fs.root();
    let asker = thread::spawn(move || root.lookup("x").err());
    while mem.lock().unwrap().held.is_empty() {
        thread::yield_now();
    }
    conn.lose();
    assert_eq!(asker.join().unwrap(), Some(Error::NotConnected));
    assert_eq!(fs.root().lookup("y").err(), Some(Error::NotConnected));
    server.join().unwrap();
}

/// Reads the next request, waiting for it: its header.
fn next(conn: &Connection, buf: &mut [u8]) -> (InHeader, usize) {
    loop {
        match conn.read(&mut SliceMut(buf), true) {
            Ok(n) => break (InHeader::read(&mut Reader::new(&buf[..n])).unwrap(), n),
            Err(DeviceError::WouldBlock) => thread::yield_now(),
            Err(err) => panic!("{err:?}"),
        }
    }
}

/// A connection mounted, its `INIT` answered and nothing more read.
fn initialized() -> (KArc<Connection>, KArc<FuseFs>, Vec<u8>) {
    initialized_with(|conn| FuseFs::mount(conn, false))
}

/// [`initialized`], mounted by `mount`.
fn initialized_with(
    mount: impl FnOnce(&KArc<Connection>) -> radix_vfs::Result<KArc<FuseFs>>,
) -> (KArc<Connection>, KArc<FuseFs>, Vec<u8>) {
    setup();
    let conn = Connection::new().unwrap();
    let fs = mount(&conn).unwrap();
    let mut buf = vec![0u8; crate::max_request()];
    let (h, n) = next(&conn, &mut buf);
    let answer = Mem::new(31, 4096).answer(&h, &buf[abi::IN_HEADER..n]).unwrap();
    reply(&conn, h.unique, answer);
    (conn, fs, buf)
}

/// Looks `name` up in a thread whose waits a signal ends once `gate` is
/// set, which sets `seen` when one does.
fn signalled_lookup(
    fs: &KArc<FuseFs>,
    name: &'static str,
    gate: &'static AtomicBool,
    seen: Option<&'static AtomicBool>,
) -> thread::JoinHandle<Option<Error>> {
    let root = fs.root();
    thread::spawn(move || {
        CUT.with(|c| c.set(Some((Wake::Signal, gate))));
        CUT_SEEN.with(|c| c.set(seen));
        root.lookup(name).err()
    })
}

#[test]
fn a_signal_sends_interrupt_once_the_request_is_read() {
    static GATE: AtomicBool = AtomicBool::new(true);
    let (conn, fs, mut buf) = initialized();
    // A call with a signal for its thread: it waits on.
    let asker = signalled_lookup(&fs, "x", &GATE, None);
    // Its request, then INTERRUPT for it, numbered as it with the lowest
    // bit set, which the program answers by stopping the call.
    let (call, _) = next(&conn, &mut buf);
    assert_eq!(call.opcode, op::LOOKUP);
    assert_eq!(call.unique & 1, 0);
    let (interrupt, n) = next(&conn, &mut buf);
    assert_eq!((interrupt.opcode, interrupt.unique), (op::INTERRUPT, call.unique | 1));
    assert_eq!((interrupt.uid, interrupt.gid, interrupt.pid), (0, 0, 0));
    assert_eq!(Reader::new(&buf[abi::IN_HEADER..n]).u64().unwrap(), call.unique);
    assert!(!asker.is_finished());
    reply(&conn, call.unique, Err(errno::EINTR));
    assert_eq!(asker.join().unwrap(), Some(Error::Interrupted));
    assert_eq!(conn.read(&mut SliceMut(&mut buf), true), Err(DeviceError::WouldBlock));
    drop(fs);
    assert_eq!(conn.read(&mut SliceMut(&mut buf), true), Err(DeviceError::NoDevice));
}

#[test]
fn interrupt_is_sent_again_or_no_more_as_the_program_answers() {
    static GATE: AtomicBool = AtomicBool::new(true);
    static SEEN: AtomicBool = AtomicBool::new(false);
    let (conn, fs, mut buf) = initialized();
    let first = signalled_lookup(&fs, "x", &GATE, None);
    let (call, _) = next(&conn, &mut buf);
    let (interrupt, _) = next(&conn, &mut buf);
    assert_eq!(interrupt.unique, call.unique | 1);
    // EAGAIN: the program does not have the request yet; sent again.
    reply(&conn, interrupt.unique, Err(errno::EAGAIN));
    let (again, _) = next(&conn, &mut buf);
    assert_eq!((again.opcode, again.unique), (op::INTERRUPT, call.unique | 1));
    // ENOSYS: it cannot stop requests; none is sent again.
    reply(&conn, again.unique, Err(errno::ENOSYS));
    reply(&conn, call.unique, Err(errno::ENOENT));
    assert_eq!(first.join().unwrap(), Some(Error::NotFound));
    // An answer to INTERRUPT for a call answered names nothing.
    let mut w = Writer::with_capacity(abi::OUT_HEADER).unwrap();
    OutHeader { len: abi::OUT_HEADER as u32, error: -errno::ENOSYS, unique: call.unique | 1 }
        .write(&mut w)
        .unwrap();
    assert_eq!(conn.write(&Slice(&w.0)), Err(DeviceError::NotFound));
    let second = signalled_lookup(&fs, "y", &GATE, Some(&SEEN));
    let (call, _) = next(&conn, &mut buf);
    while !SEEN.load(Ordering::Acquire) {
        thread::yield_now();
    }
    reply(&conn, call.unique, Err(errno::ENOENT));
    assert_eq!(second.join().unwrap(), Some(Error::NotFound));
    assert_eq!(conn.read(&mut SliceMut(&mut buf), true), Err(DeviceError::WouldBlock));
}

#[test]
fn a_stopped_call_forgets_the_node_it_was_given() {
    let (fs, mem, server) = mounted(31, 4096);
    static READ: AtomicBool = AtomicBool::new(false);
    fs.root().create("kept", Kind::File, RW).map(drop).unwrap();
    mem.lock().unwrap().hold = Some(op::LOOKUP);
    let root = fs.root();
    let asker = thread::spawn(move || {
        CUT.with(|c| c.set(Some((Wake::Stop, &READ))));
        root.lookup("kept").err()
    });
    while mem.lock().unwrap().held.is_empty() {
        thread::yield_now();
    }
    READ.store(true, Ordering::Release);
    assert_eq!(asker.join().unwrap(), Some(Error::Interrupted));
    // The program answers late: the kernel gives the name straight back.
    let unique = {
        let mut m = mem.lock().unwrap();
        m.hold = None;
        let unique = m.held.pop().unwrap();
        let child = m.nodes[&abi::ROOT].children[b"kept".as_slice()];
        Entry::read(&mut Reader::new(&m.entry(child))).unwrap();
        (unique, child)
    };
    let mut m = mem.lock().unwrap();
    let e = {
        let node = &m.nodes[&unique.1];
        let mut w = Writer::with_capacity(128).unwrap();
        Entry { nodeid: unique.1, attr: attr(unique.1, node), ..Entry::default() }
            .write(&mut w)
            .unwrap();
        w.0.clone()
    };
    drop(m);
    reply(fs.connection(), unique.0, Ok(e));
    // Its FORGET comes, then the mount goes.
    while mem.lock().unwrap().nodes[&unique.1].lookups != 0 {
        thread::yield_now();
    }
    m = mem.lock().unwrap();
    assert!(m.seen.contains(&op::FORGET));
    drop(m);
    drop(fs);
    server.join().unwrap();
}

/// Tells the kernel, as a program that takes the place of one that ended,
/// to send again what that one had read.
fn resend(conn: &Connection) {
    let mut w = Writer::with_capacity(abi::OUT_HEADER).unwrap();
    OutHeader { len: abi::OUT_HEADER as u32, error: abi::NOTIFY_RESEND, unique: 0 }
        .write(&mut w)
        .unwrap();
    assert_eq!(conn.write(&Slice(&w.0)), Ok(abi::OUT_HEADER));
}

#[test]
fn the_program_that_takes_over_is_sent_the_questions_its_forerunner_had_read() {
    let (conn, fs, mut buf) = initialized();
    let mut mem = Mem::new(31, 4096);
    let root = fs.root();
    let looker = thread::spawn(move || root.lookup("x").err());
    let (question, _) = next(&conn, &mut buf);
    assert_eq!(question.opcode, op::LOOKUP);
    let root = fs.root();
    let maker = thread::spawn(move || {
        root.create("made", Kind::Directory, Access { mode: 0o755, ..RW }).map(drop).err()
    });
    let (change, _) = next(&conn, &mut buf);
    assert_eq!(change.opcode, op::MKDIR);
    // One that nobody read: it stays behind the one that was.
    let root = fs.root();
    let later = thread::spawn(move || root.lookup("later").err());
    while !conn.readable() {
        thread::yield_now();
    }
    // The program ends with both unanswered, and another takes its place.
    resend(&conn);
    // Nobody knows whether the directory was made.
    assert_eq!(maker.join().unwrap(), Some(Error::Io));
    let (again, n) = next(&conn, &mut buf);
    assert_eq!(again, question);
    assert_eq!(&buf[abi::IN_HEADER..n], b"x\0");
    let (last, n) = next(&conn, &mut buf);
    assert_eq!((last.opcode, &buf[abi::IN_HEADER..n]), (op::LOOKUP, &b"later\0"[..]));
    assert!(!looker.is_finished());
    for asked in [again, last] {
        reply(&conn, asked.unique, mem.answer(&asked, b"x\0").unwrap());
    }
    assert_eq!(looker.join().unwrap(), Some(Error::NotFound));
    assert_eq!(later.join().unwrap(), Some(Error::NotFound));
    assert_eq!(conn.read(&mut SliceMut(&mut buf), true), Err(DeviceError::WouldBlock));
}

#[test]
fn init_is_asked_of_the_program_that_takes_over_if_its_forerunner_did_not_answer_it() {
    setup();
    let conn = Connection::new().unwrap();
    let fs = FuseFs::mount(&conn, false).unwrap();
    let root = fs.root();
    let asker = thread::spawn(move || root.lookup("x").err());
    let mut buf = vec![0u8; crate::max_request()];
    assert_eq!(next(&conn, &mut buf).0.opcode, op::INIT);
    resend(&conn);
    let mem = Arc::new(StdMutex::new(Mem::new(31, 4096)));
    let server = serve(conn, mem);
    assert_eq!(asker.join().unwrap(), Some(Error::NotFound));
    drop(fs);
    server.join().unwrap();
}

#[test]
fn a_request_sent_again_is_interrupted_again_and_one_nobody_waits_for_is_not_sent() {
    static SIGNAL: AtomicBool = AtomicBool::new(true);
    static STOP: AtomicBool = AtomicBool::new(false);
    let (conn, fs, mut buf) = initialized();
    let signalled = signalled_lookup(&fs, "x", &SIGNAL, None);
    let (call, _) = next(&conn, &mut buf);
    let (interrupt, _) = next(&conn, &mut buf);
    assert_eq!(interrupt.unique, call.unique | 1);
    let root = fs.root();
    let stopped = thread::spawn(move || {
        CUT.with(|c| c.set(Some((Wake::Stop, &STOP))));
        root.lookup("y").err()
    });
    assert_eq!(next(&conn, &mut buf).0.opcode, op::LOOKUP);
    STOP.store(true, Ordering::Release);
    assert_eq!(stopped.join().unwrap(), Some(Error::Interrupted));
    resend(&conn);
    assert_eq!(next(&conn, &mut buf).0, call);
    assert_eq!(next(&conn, &mut buf).0, interrupt);
    assert_eq!(conn.read(&mut SliceMut(&mut buf), true), Err(DeviceError::WouldBlock));
    reply(&conn, call.unique, Err(errno::EINTR));
    assert_eq!(signalled.join().unwrap(), Some(Error::Interrupted));
}

#[test]
fn an_open_the_program_does_not_answer_holds_no_other_opener() {
    let (conn, fs, mut buf) = initialized();
    let mut mem = Mem::new(31, 4096);
    mem.make(abi::ROOT, b"note".to_vec(), abi::file_type::FILE | 0o644).unwrap();
    let root = fs.root();
    let finder = thread::spawn(move || root.lookup("note").unwrap());
    let (find, n) = next(&conn, &mut buf);
    reply(&conn, find.unique, mem.answer(&find, &buf[abi::IN_HEADER..n]).unwrap());
    let file = finder.join().unwrap();
    let open = || {
        let file = file.clone();
        thread::spawn(move || file.open(want::READ).map(drop))
    };
    let first = open();
    let (stuck, n) = next(&conn, &mut buf);
    let body = buf[abi::IN_HEADER..n].to_vec();
    assert_eq!(stuck.opcode, op::OPEN);
    let second = open();
    let (other, _) = next(&conn, &mut buf);
    assert_eq!(other.opcode, op::OPEN);
    reply(&conn, other.unique, mem.answer(&other, &body).unwrap());
    second.join().unwrap().unwrap();
    // The first's file, once answered, is one too many.
    reply(&conn, stuck.unique, mem.answer(&stuck, &body).unwrap());
    first.join().unwrap().unwrap();
    let (closed, n) = next(&conn, &mut buf);
    assert_eq!(closed.opcode, op::RELEASE);
    assert_eq!(Reader::new(&buf[abi::IN_HEADER..n]).u64().unwrap(), 2);
}

/// What a lookup of a file by its header's process and thread are, on a
/// filesystem mounted by `mount`.
fn who_asks(
    mount: impl FnOnce(&KArc<Connection>) -> radix_vfs::Result<KArc<FuseFs>>,
) -> (u32, u32) {
    let (conn, fs, mut buf) = initialized_with(mount);
    let root = fs.root();
    let asker = thread::spawn(move || root.lookup("x").err());
    let (h, _) = next(&conn, &mut buf);
    reply(&conn, h.unique, Err(errno::ENOENT));
    asker.join().unwrap();
    (h.pid, h.thread)
}

#[test]
fn a_request_names_its_thread_only_to_a_program_that_serves_a_view() {
    assert_eq!(who_asks(|conn| FuseFs::mount(conn, false)), (42, 0));
    assert_eq!(who_asks(|conn| FuseFs::serve(conn, None)), (42, 43));
}

#[test]
fn owners_given_inside_a_map_are_records_of_the_makers_files() {
    // The memory filesystem gives every node to 1000.
    let shown = |maker| {
        setup();
        let conn = Connection::new().unwrap();
        let fs = FuseFs::serve(&conn, maker).unwrap();
        let server = serve(conn, Arc::new(StdMutex::new(Mem::new(31, 4096))));
        let file = fs.root().create("note", Kind::File, RW).unwrap();
        let found = (file.access(), file.owner_record().map(|record| record.access()));
        drop((file, fs));
        server.join().unwrap();
        found
    };
    assert_eq!(shown(None), (RW, None));
    assert_eq!(shown(Some((7, 8))), (Access { owner: 7, group: 8, ..RW }, Some(RW)));
}
