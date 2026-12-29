// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The server's folder as the files of a place of `folder-server`, which
//! serves them through /devices/fuse (ADR 0226, ADR 1231).
//!
//! A node stands for a filehandle, which a rename leaves as it is; its
//! number is the server's file number, as Linux's client shows it, unless
//! another node has it already (a file of another of the server's
//! filesystems). Owners and modes are the server's: the kernel checks
//! them, as Linux's `default_permissions`, and each call carries its
//! caller's numbers and groups, for the server to check them again.
//!
//! A listing asks what each name is, and keeps that for a moment, for the
//! person who listed, so that the looks that follow ask the server nothing.
//! A look at a folder keeps what it found too, or each file would ask for all
//! the folders above it again. A change drops what is kept of the name it was made to, and all that is
//! kept if the file has, or may have, other names.
//!
//! Each file the kernel opens is opened on the server, by an open-owner
//! of its own, and closed when the kernel releases it; an open the server
//! lost, after it restarted or the lease ran out, is opened again.
//! Writes are UNSTABLE, as Linux's client sends them: the data is kept
//! until a COMMIT, on fsync and release or past 16 MiB, finds it written,
//! and is written again, FILE_SYNC, if the server restarted before it
//! was. Nobody hears of an error of a release, so a file whose server
//! cannot be reached then keeps its data and stays open, and is committed
//! and closed before a later call, or at the end.

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use folder_server::{
    Changes, FileAttr, FileType, Files, Kept, Links, Listed, ListingBound, Made, ROOT, Said, Space,
    TimeOrNow, Who, is_name,
};
use libc::c_int;
use nfsd::nfs::{Attrs, err, kind, op};
use nfsd::xdr::{self, Reader, Writer};

use crate::attrs::{self, Attr, Set, When};
use crate::client::{Client, Fail, Ops, Results, lost_state};
use crate::ids::Ids;
use crate::options::Target;
use crate::rpc::Cred;

/// Where node numbers of files whose own are taken start.
const OTHERS: u64 = 1 << 63;

/// OPEN's share_access: to read, to write; and the want of no
/// delegation, which this client cannot be called back about.
const READ: u32 = 1;
const WRITE: u32 = 2;
const NO_DELEGATION: u32 = 0x0400;

/// OPEN's createmode4s.
const UNCHECKED: u32 = 0;
const GUARDED: u32 = 1;

/// stable_how4: UNSTABLE, and FILE_SYNC.
const UNSTABLE: u32 = 0;
const FILE_SYNC: u32 = 2;

/// How much unstable data a file keeps before it is committed.
const KEEP_MAX: usize = 16 << 20;

/// The size of a block as statfs gives it.
const BLOCK: u64 = 4096;

/// The most folders one is in, of what a server says: more than any path
/// has names, and an end where each is in the other.
const DEPTH_MAX: usize = 4096;

/// A file the kernel holds: its filehandle, how many times the kernel
/// was given it, the folder and name it was last given as, and whether it
/// was given as another before, which a link has, or a folder that was
/// moved.
struct Node {
    fh: Vec<u8>,
    lookups: u64,
    place: Option<(u64, OsString)>,
    has_moved: bool,
}

/// The nodes the kernel holds, by number and by filehandle.
struct Nodes {
    nodes: HashMap<u64, Node>,
    by_fh: HashMap<Vec<u8>, u64>,
    next: u64,
}

impl Nodes {
    /// The root's alone, the folder of `fh`.
    fn new(fh: &[u8]) -> Nodes {
        let mut nodes = HashMap::new();
        nodes.insert(ROOT, Node { fh: fh.to_vec(), lookups: 1, place: None, has_moved: false });
        let mut by_fh = HashMap::new();
        by_fh.insert(fh.to_vec(), ROOT);
        Nodes { nodes, by_fh, next: OTHERS }
    }

    /// The filehandle of node `ino`.
    fn fh(&self, ino: u64) -> Result<Vec<u8>, c_int> {
        self.nodes.get(&ino).map(|node| node.fh.clone()).ok_or(libc::ESTALE)
    }

    /// The path from the root on of the folder node `ino` is in, and
    /// whether both were given to the kernel as nothing else. None for the
    /// root, and for what is in a folder the kernel let go of.
    fn folder(&self, ino: u64) -> Option<(PathBuf, bool)> {
        let (mut names, mut is_sure) = (Vec::new(), true);
        let mut at = ino;
        while at != ROOT && names.len() < DEPTH_MAX {
            let node = self.nodes.get(&at)?;
            let (folder, name) = node.place.as_ref()?;
            is_sure &= !node.has_moved;
            names.push(name);
            at = *folder;
        }
        (at == ROOT && ino != ROOT).then(|| (names.into_iter().skip(1).rev().collect(), is_sure))
    }

    /// The node number of `fh`, given to the kernel once more, as `name` in
    /// `folder`: the server's number for it, `fileid`, if no other node has
    /// it.
    fn give(&mut self, fh: &[u8], fileid: u64, folder: u64, name: &OsStr) -> u64 {
        if let Some(&ino) = self.by_fh.get(fh) {
            if let Some(node) = self.nodes.get_mut(&ino) {
                node.lookups += 1;
                let is_there =
                    node.place.as_ref().is_some_and(|(at, its)| *at == folder && its == name);
                if !is_there {
                    node.has_moved = true;
                    node.place = Some((folder, name.to_owned()));
                }
            }
            return ino;
        }
        let mut ino = fileid;
        if ino <= ROOT || ino >= OTHERS || self.nodes.contains_key(&ino) {
            while self.nodes.contains_key(&self.next) {
                self.next = self.next.wrapping_add(1).max(OTHERS);
            }
            ino = self.next;
            self.next = self.next.wrapping_add(1).max(OTHERS);
        }
        let place = Some((folder, name.to_owned()));
        self.nodes.insert(ino, Node { fh: fh.to_vec(), lookups: 1, place, has_moved: false });
        self.by_fh.insert(fh.to_vec(), ino);
        ino
    }

    /// What was at `from`, a folder and a name in it, is at `to` now.
    fn moved(&mut self, from: (u64, &OsStr), to: (u64, &OsStr)) {
        for node in self.nodes.values_mut() {
            if node.place.as_ref().is_some_and(|(folder, name)| (*folder, name.as_ref()) == from) {
                node.has_moved = true;
                node.place = Some((to.0, to.1.to_owned()));
            }
        }
    }

    /// The kernel lets go of `count` of node `ino`'s lookups; the node
    /// goes with its last.
    fn forget(&mut self, ino: u64, count: u64) {
        let Some(node) = self.nodes.get_mut(&ino) else { return };
        node.lookups = node.lookups.saturating_sub(count);
        if node.lookups == 0
            && ino != ROOT
            && let Some(node) = self.nodes.remove(&ino)
        {
            self.by_fh.remove(&node.fh);
        }
    }
}

/// Unstable data a file was given and the server has not committed.
#[derive(Default)]
struct Unstable {
    /// The server's write verifier when it took the data.
    verifier: Option<[u8; 8]>,
    kept: VecDeque<(u64, Vec<u8>)>,
    bytes: usize,
}

/// A file opened on the server.
struct Open {
    fh: Vec<u8>,
    /// OPEN's share_access.
    access: u32,
    /// Who opened it, who its reads and writes are sent as.
    cred: Cred,
    owner: Vec<u8>,
    stateid: [u8; 16],
    /// The client ID's generation it was opened in.
    generation: u64,
    unstable: Unstable,
    /// What the server said of it as it was opened.
    said: Said<Attr>,
}

/// What an OPEN gave: its stateid, a delegation's, and the file's
/// attributes.
type Opened = ([u8; 16], Option<[u8; 16]>, Attr);

/// Whose listing of which folder is kept: folder, user and group.
type Listing = (u64, u32, u32);

/// The files of a server's folder.
pub struct NfsFs {
    client: Arc<Mutex<Client>>,
    ids: Ids,
    nodes: Nodes,
    files: HashMap<u64, Open>,
    /// The files the kernel closed that the server is still to be told of.
    closing: Vec<u64>,
    /// What listings said: each name's filehandle and attributes.
    listed: Kept<Listing, (Vec<u8>, Attr)>,
    next_handle: u64,
    /// Where links may lead; anywhere if none.
    links: Option<Links>,
    read_only: bool,
    keeps: Duration,
    /// The lease is renewed until this is dropped.
    _renewing: Sender<()>,
}

/// Renews the lease while no call does, from a thread of its own.
fn renewing(client: Arc<Mutex<Client>>) -> Sender<()> {
    let (keep, dropped) = mpsc::channel();
    let _ = thread::Builder::new().name("lease".into()).spawn(move || {
        let lock = || client.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let period = (lock().lease / 3).max(Duration::from_secs(5));
            if dropped.recv_timeout(period) != Err(RecvTimeoutError::Timeout) {
                break;
            }
            let mut client = lock();
            if client.last.elapsed() >= period {
                let _ = client.renew();
            }
        }
    });
    keep
}

/// The node kind of an nfs_ftype4.
fn file_type(kind: u32) -> FileType {
    match kind {
        kind::DIR => FileType::Directory,
        kind::LNK => FileType::Symlink,
        kind::BLK => FileType::BlockDevice,
        kind::CHR => FileType::CharDevice,
        kind::SOCK => FileType::Socket,
        kind::FIFO => FileType::NamedPipe,
        _ => FileType::RegularFile,
    }
}

/// OPEN's share_access for open(2)'s `flags`.
fn access_of(flags: i32) -> u32 {
    match flags & libc::O_ACCMODE {
        libc::O_WRONLY => WRITE,
        libc::O_RDWR => READ | WRITE,
        _ => READ,
    }
}

/// OPEN's arguments, after its number: `access` asked for by `owner`;
/// made if `how` says so; the current filehandle's file, or its folder's
/// `name`.
fn open_args(
    w: &mut Writer,
    access: u32,
    client: u64,
    owner: &[u8],
    how: Option<(u32, &Set)>,
    name: Option<&[u8]>,
) {
    w.u32(0).u32(access | NO_DELEGATION).u32(0).u64(client).opaque(owner);
    match how {
        None => {
            w.u32(0);
        }
        Some((mode, set)) => {
            w.u32(1).u32(mode);
            set.write(w);
        }
    }
    match name {
        Some(name) => {
            w.u32(0).opaque(name);
        }
        None => {
            w.u32(4);
        }
    }
}

/// OPEN's result: its stateid, and a delegation's if the server gave one
/// though none was wanted.
fn open_result(r: &mut Reader) -> xdr::Result<([u8; 16], Option<[u8; 16]>)> {
    let stateid = r.array()?;
    // change_info4, rflags, attrset.
    r.bool()?;
    r.u64()?;
    r.u64()?;
    r.u32()?;
    r.bitmap()?;
    let delegation = match r.u32()? {
        0 => None,
        kind @ (1 | 2) => {
            let stateid = r.array()?;
            r.bool()?;
            if kind == 2 {
                match r.u32()? {
                    1 => {
                        r.u64()?;
                    }
                    2 => {
                        r.u32()?;
                        r.u32()?;
                    }
                    _ => return Err(xdr::Bad),
                }
            }
            // nfsace4: type, flag, mask, who.
            r.u32()?;
            r.u32()?;
            r.u32()?;
            r.opaque(1024)?;
            Some(stateid)
        }
        3 => {
            // Why none: contention and resources say one thing more.
            if matches!(r.u32()?, 1 | 2) {
                r.bool()?;
            }
            None
        }
        _ => return Err(xdr::Bad),
    };
    Ok((stateid, delegation))
}

/// A GETATTR of `attrs`.
fn getattr(ops: &mut Ops, attrs: Attrs) {
    attrs::ask(ops.op(op::GETATTR), attrs);
}

/// Linux's dev_t of a device's numbers.
fn device(major: u32, minor: u32) -> u32 {
    ((major & 0xfff) << 8) | (minor & 0xff) | ((minor & !0xff) << 12)
}

impl NfsFs {
    /// The files of the folder `root`, on `client`'s server, both as
    /// [`crate::connect`] gives them. The kernel may keep what it is told of
    /// them for `keeps`.
    #[must_use]
    pub fn new(client: Client, root: &[u8], read_only: bool, keeps: Duration) -> NfsFs {
        let client = Arc::new(Mutex::new(client));
        NfsFs {
            _renewing: renewing(Arc::clone(&client)),
            client,
            ids: Ids::new(),
            nodes: Nodes::new(root),
            files: HashMap::new(),
            closing: Vec::new(),
            listed: Kept::new(keeps),
            next_handle: 1,
            links: None,
            read_only,
            keeps,
        }
    }

    /// Has links lead to files of this folder alone, which is seen at
    /// `path` and is `target`'s: for whoever does not trust the server with
    /// the rest.
    #[must_use]
    pub fn seen_at(self, path: PathBuf, target: &Target) -> NfsFs {
        let mut top = PathBuf::from("/");
        top.extend(&target.names);
        NfsFs { links: Some(Links::new(path, Some(top))), ..self }
    }

    pub(crate) fn client(&self) -> MutexGuard<'_, Client> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, cred: &Cred, ops: &Ops) -> Result<Results, c_int> {
        self.client().run(cred, ops).map_err(|fail| fail.errno())
    }

    fn handle(&mut self) -> u64 {
        self.next_handle += 1;
        self.next_handle - 1
    }

    fn writable(&self) -> Result<(), c_int> {
        if self.read_only { Err(libc::EROFS) } else { Ok(()) }
    }

    /// The credential of `who`, with their other groups.
    fn cred(&mut self, who: Who) -> Cred {
        self.ids.cred(who.uid, who.gid)
    }

    /// Begins a call that asks the server. The call's time starts before it
    /// waits for the client, and covers what the server is still owed.
    fn begin(&mut self) {
        let started = Instant::now();
        self.client().begin(started);
        self.settle();
    }

    /// Lets go of what listings said of `name` in `folder`, which a call
    /// makes, changes or removes, and of the folder's times. A listing has
    /// what a file was when it was listed, so if it may have other names,
    /// all listings go.
    fn name_changes(&mut self, folder: u64, name: &OsStr) {
        let was = self.listed.changed(|(listed, ..)| *listed == folder, name);
        if was.is_none_or(|(_, a)| a.nlink > 1 && a.kind != kind::DIR) {
            self.listed.clear();
        } else if let Some((above, name)) =
            self.nodes.nodes.get(&folder).and_then(|node| node.place.as_ref())
        {
            self.listed.changed(|(listed, ..)| listed == above, name);
        }
    }

    /// [`NfsFs::name_changes`], for the file of `fh`.
    fn file_changes(&mut self, fh: &[u8]) {
        self.asks_again(fh);
        let node = self.nodes.by_fh.get(fh).and_then(|ino| self.nodes.nodes.get(ino));
        match node.and_then(|node| node.place.clone()) {
            Some((folder, name)) => self.name_changes(folder, &name),
            None => self.listed.clear(),
        }
    }

    /// Has the next look through what is open of the file of `fh` ask the
    /// server.
    fn asks_again(&mut self, fh: &[u8]) {
        let open = self.files.values_mut().filter(|open| open.fh == fh);
        open.for_each(|open| open.said.forget());
    }

    /// The filehandle of the file `name` in `folder`, if that is open.
    fn open_at(&self, folder: u64, name: &OsStr) -> Option<Vec<u8>> {
        let is_there = |open: &&Open| {
            let node = self.nodes.by_fh.get(&open.fh).and_then(|ino| self.nodes.nodes.get(ino));
            let place = node.and_then(|node| node.place.as_ref());
            place.is_some_and(|(at, its)| *at == folder && its == name)
        };
        self.files.values().find(is_there).map(|open| open.fh.clone())
    }

    /// Asks the server what the file of `fh` is.
    fn ask(&mut self, cred: &Cred, fh: &[u8]) -> Result<Attr, c_int> {
        let mut ops = Ops::new();
        ops.putfh(fh);
        getattr(&mut ops, attrs::FILE);
        let results = self.run(cred, &ops)?;
        (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            Ok(attrs::decode(walk.next(op::GETATTR)?)?)
        })()
        .map_err(|fail| fail.errno())
    }

    /// Opens the file of `fh` for `owner` and asks what it is, in one
    /// COMPOUND. `name` is where the kernel found it, a folder's filehandle
    /// and a name there: that is looked up anew, as another file may have
    /// its place by now, which whoever opens the name means.
    fn open_as(
        &mut self,
        cred: &Cred,
        (access, client_id, owner): (u32, u64, &[u8]),
        fh: &[u8],
        name: Option<(&[u8], &OsStr)>,
    ) -> Result<Opened, c_int> {
        let mut ops = Ops::kept();
        if let Some((dir, name)) = name {
            ops.putfh(dir).op(op::LOOKUP).opaque(name.as_bytes());
            ops.op(op::GETFH);
        } else {
            ops.putfh(fh);
        }
        open_args(ops.op(op::OPEN), access, client_id, owner, None, None);
        getattr(&mut ops, attrs::FILE);
        let results = self.run(cred, &ops)?;
        let mut walk = results.walk();
        let there = (|| -> Result<_, Fail> {
            walk.next(op::PUTFH)?;
            if name.is_none() {
                return Ok(fh.to_vec());
            }
            walk.next(op::LOOKUP)?;
            Ok(walk.next(op::GETFH)?.opaque(128)?.to_vec())
        })();
        let there = match there {
            // It was renamed or removed on the server, and may be open here.
            Err(Fail::Status(err::NOENT)) if name.is_some() => {
                return self.open_as(cred, (access, client_id, owner), fh, None);
            }
            there => there.map_err(|fail| fail.errno())?,
        };
        let opened = (|| -> Result<_, Fail> { Ok(open_result(walk.next(op::OPEN)?)?) })();
        let (stateid, delegation) = opened.map_err(|fail| fail.errno())?;
        let said = (|| -> Result<_, Fail> { Ok(attrs::decode(walk.next(op::GETATTR)?)?) })();
        let error = match said {
            Ok(said) if there == fh => return Ok((stateid, delegation, said)),
            Ok(_) => libc::ESTALE,
            Err(fail) => fail.errno(),
        };
        self.give_back(cred, &there, delegation);
        let mut ops = Ops::kept();
        ops.putfh(&there).op(op::CLOSE).u32(0).fixed(&stateid);
        // Why it is not opened is the error to tell.
        let _ = self.run(cred, &ops);
        Err(error)
    }

    /// Commits and closes the files the kernel closed while the server could
    /// not be reached, as far as it can be reached.
    fn settle(&mut self) {
        while let Some(&handle) = self.closing.last() {
            if self.finish(handle).is_err() && self.client().lost {
                return;
            }
            self.closing.pop();
        }
    }

    /// Asks the server what `name` in the folder of `dir` is: its
    /// filehandle and attributes.
    fn ask_name(&mut self, who: Who, dir: &[u8], name: &OsStr) -> Result<(Vec<u8>, Attr), c_int> {
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::new();
        ops.putfh(dir).op(op::LOOKUP).opaque(name.as_bytes());
        ops.op(op::GETFH);
        getattr(&mut ops, attrs::FILE);
        let results = self.run(&cred, &ops)?;
        (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            walk.next(op::LOOKUP)?;
            let fh = walk.next(op::GETFH)?.opaque(128)?.to_vec();
            Ok((fh, attrs::decode(walk.next(op::GETATTR)?)?))
        })()
        .map_err(|fail| fail.errno())
    }

    /// Gives the file `from` the name `to` and takes `from` away, in one
    /// COMPOUND: names in the folders of the filehandles beside them. The
    /// server looks `from` up in the same breath, so that the file which gets
    /// the new name is the one that loses the old.
    fn rename_file(
        &mut self,
        who: Who,
        (from_dir, from): (&[u8], (u64, &OsStr)),
        (to_dir, to): (&[u8], (u64, &OsStr)),
    ) -> Result<(), c_int> {
        self.name_changes(from.0, from.1);
        self.name_changes(to.0, to.1);
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::kept();
        ops.putfh(from_dir).op(op::LOOKUP).opaque(from.1.as_bytes());
        ops.op(op::SAVEFH);
        ops.putfh(to_dir).op(op::LINK).opaque(to.1.as_bytes());
        ops.putfh(from_dir).op(op::REMOVE).opaque(from.1.as_bytes());
        let results = self.run(&cred, &ops)?;
        let mut walk = results.walk();
        let linked = (|| -> Result<(), Fail> {
            walk.next(op::PUTFH)?;
            walk.next(op::LOOKUP)?;
            walk.next(op::SAVEFH)?;
            walk.next(op::PUTFH)?;
            // change_info4.
            let r = walk.next(op::LINK)?;
            r.bool()?;
            r.u64()?;
            r.u64()?;
            Ok(())
        })();
        linked.map_err(|fail| fail.errno())?;
        let removed = (|| -> Result<(), Fail> {
            walk.next(op::PUTFH)?;
            walk.next(op::REMOVE).map(drop)
        })();
        let Err(fail) = removed else { return Ok(()) };
        // The old name stays, so the new one goes again.
        let mut ops = Ops::kept();
        ops.putfh(to_dir).op(op::REMOVE).opaque(to.1.as_bytes());
        let _ = self.run(&cred, &ops);
        Err(fail.errno())
    }

    /// Node `ino`'s attributes, as the kernel is given them.
    fn attr(&mut self, ino: u64, a: &Attr) -> FileAttr {
        let ctime = a.ctime.unwrap_or(UNIX_EPOCH);
        let blksize = self.client().max_write;
        FileAttr {
            ino,
            size: a.size,
            blocks: a.space_used.div_ceil(512),
            atime: a.atime.unwrap_or(UNIX_EPOCH),
            mtime: a.mtime.unwrap_or(UNIX_EPOCH),
            ctime,
            crtime: ctime,
            kind: file_type(a.kind),
            perm: (a.mode & 0o7777) as u16,
            nlink: a.nlink,
            uid: self.ids.uid(&a.owner),
            gid: self.ids.gid(&a.group),
            rdev: device(a.rdev.0, a.rdev.1),
            blksize,
            flags: 0,
        }
    }

    /// The file of `fh`, found with attributes `a` as `name` in `folder`:
    /// its node, given to the kernel, and attributes.
    fn found(&mut self, fh: &[u8], a: &Attr, folder: u64, name: &OsStr) -> FileAttr {
        let ino = self.nodes.give(fh, a.fileid, folder, name);
        self.attr(ino, a)
    }

    /// The open-owner of open file `handle`, unique to it.
    fn owner(handle: u64) -> Vec<u8> {
        let mut owner = b"dukovo-nfs-".to_vec();
        owner.extend_from_slice(&handle.to_be_bytes());
        owner
    }

    /// Returns a delegation given though none was wanted.
    fn give_back(&self, cred: &Cred, fh: &[u8], delegation: Option<[u8; 16]>) {
        let Some(stateid) = delegation else { return };
        let mut ops = Ops::kept();
        ops.putfh(fh).op(op::DELEGRETURN).fixed(&stateid);
        let _ = self.run(cred, &ops);
    }

    /// Opens file `handle` again, after the server lost its open.
    fn reopen(&mut self, handle: u64) -> Result<(), c_int> {
        let open = self.files.get(&handle).ok_or(libc::EBADF)?;
        let client_id = self.client().client_id();
        let mut ops = Ops::kept();
        ops.putfh(&open.fh);
        open_args(ops.op(op::OPEN), open.access, client_id, &open.owner, None, None);
        let (cred, fh) = (open.cred.clone(), open.fh.clone());
        let results = self.run(&cred, &ops)?;
        let (stateid, delegation) = (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            Ok(open_result(walk.next(op::OPEN)?)?)
        })()
        .map_err(|fail| fail.errno())?;
        self.give_back(&cred, &fh, delegation);
        let generation = self.client().generation;
        let open = self.files.get_mut(&handle).ok_or(libc::EBADF)?;
        open.stateid = stateid;
        open.generation = generation;
        Ok(())
    }

    /// Runs `call` with open file `handle` and the client; once more after
    /// opening the file again if the server lost its open.
    fn with_open<T>(
        &mut self,
        handle: u64,
        mut call: impl FnMut(&mut Client, &Open) -> Result<T, Fail>,
    ) -> Result<T, c_int> {
        for again in [false, true] {
            let stale = {
                let open = self.files.get(&handle).ok_or(libc::EBADF)?;
                open.generation != self.client().generation
            };
            if stale {
                self.reopen(handle)?;
            }
            let done = {
                let open = self.files.get(&handle).ok_or(libc::EBADF)?;
                let mut client = self.client.lock().unwrap_or_else(PoisonError::into_inner);
                call(&mut client, open)
            };
            match done {
                Err(Fail::Status(status)) if lost_state(status) && !again => {
                    self.reopen(handle)?;
                }
                done => return done.map_err(|fail| fail.errno()),
            }
        }
        Err(libc::EIO)
    }

    /// Writes `data` to file `handle` at `offset`, `stable` as WRITE says:
    /// how many bytes the server took, its verifier, and whether it holds
    /// them only unstably.
    fn write_once(
        &mut self,
        handle: u64,
        offset: u64,
        data: &[u8],
        stable: u32,
    ) -> Result<(usize, [u8; 8], bool), c_int> {
        self.with_open(handle, |client, open| {
            let n = data.len().min(client.max_write as usize);
            let mut ops = Ops::new();
            let w = ops.putfh(&open.fh).op(op::WRITE);
            w.fixed(&open.stateid).u64(offset).u32(stable).opaque(&data[..n]);
            let results = client.run(&open.cred, &ops)?;
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            let r = walk.next(op::WRITE)?;
            let count = r.u32()? as usize;
            let committed = r.u32()?;
            let verifier = r.array()?;
            Ok((count.min(n), verifier, committed == UNSTABLE))
        })
    }

    /// Writes the unstable data file `handle` keeps again, FILE_SYNC. What
    /// is not written stays kept.
    fn rewrite(&mut self, handle: u64) -> Result<(), c_int> {
        loop {
            let open = self.files.get_mut(&handle).ok_or(libc::EBADF)?;
            let Some((offset, data)) = open.unstable.kept.pop_front() else {
                open.unstable = Unstable::default();
                return Ok(());
            };
            // The file is not as a listing found it.
            self.listed.clear();
            if let Err(err) = self.write_stable(handle, offset, &data) {
                let open = self.files.get_mut(&handle).ok_or(libc::EBADF)?;
                open.unstable.kept.push_front((offset, data));
                return Err(err);
            }
        }
    }

    /// Writes all of `data` to file `handle` at `offset`, FILE_SYNC.
    fn write_stable(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<(), c_int> {
        let mut done = 0;
        while done < data.len() {
            let at = offset + done as u64;
            let (n, _, _) = self.write_once(handle, at, &data[done..], FILE_SYNC)?;
            if n == 0 {
                return Err(libc::EIO);
            }
            done += n;
        }
        Ok(())
    }

    /// Has the server commit what file `handle` wrote unstably.
    fn commit(&mut self, handle: u64) -> Result<(), c_int> {
        if self.files.get(&handle).ok_or(libc::EBADF)?.unstable.kept.is_empty() {
            return Ok(());
        }
        let verifier = self.with_open(handle, |client, open| {
            let mut ops = Ops::new();
            ops.putfh(&open.fh).op(op::COMMIT).u64(0).u32(0);
            let results = client.run(&open.cred, &ops)?;
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            Ok(walk.next(op::COMMIT)?.array::<8>()?)
        })?;
        let open = self.files.get_mut(&handle).ok_or(libc::EBADF)?;
        if open.unstable.verifier == Some(verifier) {
            open.unstable = Unstable::default();
            return Ok(());
        }
        self.rewrite(handle)
    }

    /// Commits what file `handle` wrote and closes it. A file whose server
    /// cannot be reached stays as it is, with its data, for a later try;
    /// one whose server answers is closed, whatever it answers.
    fn finish(&mut self, handle: u64) -> Result<(), c_int> {
        let committed = self.commit(handle);
        if committed.is_err() && self.client().lost {
            return committed;
        }
        let open = self.files.remove(&handle).ok_or(libc::EBADF)?;
        if open.generation == self.client().generation {
            let mut ops = Ops::kept();
            ops.putfh(&open.fh).op(op::CLOSE).u32(0).fixed(&open.stateid);
            let _ = self.run(&open.cred, &ops);
        }
        committed
    }

    /// Scrambles the verifiers of the data kept, so that the next COMMIT
    /// finds a server that restarted: for the tests.
    #[cfg(test)]
    pub(crate) fn expect_a_restart(&mut self) {
        for open in self.files.values_mut() {
            open.unstable.verifier = open.unstable.verifier.map(|_| [0xff; 8]);
        }
    }
}

impl Files for NfsFs {
    fn keeps(&self) -> Duration {
        self.keeps
    }

    fn look_up(&mut self, who: Who, folder: u64, name: &OsStr) -> Result<FileAttr, c_int> {
        let dir = self.nodes.fh(folder)?;
        let whose = (folder, who.uid, who.gid);
        // What is open is asked for, however newly it was listed: whoever
        // opens the name from here on may get the file that is open.
        let open = self.open_at(folder, name);
        if let Some(fh) = &open {
            self.asks_again(fh);
        }
        let kept = self.listed.find(&whose, name).filter(|_| open.is_none()).cloned();
        let (fh, a) = match kept.or_else(|| self.listed.way(&whose, name).cloned()) {
            Some(kept) => kept,
            None => {
                let found = self.ask_name(who, &dir, name)?;
                if found.1.kind == kind::DIR {
                    self.listed.put_way(whose, name, found.clone());
                }
                found
            }
        };
        Ok(self.found(&fh, &a, folder, name))
    }

    fn forget(&mut self, node: u64, count: u64) {
        self.nodes.forget(node, count);
    }

    fn attributes(&mut self, who: Who, node: u64) -> Result<FileAttr, c_int> {
        let held = self.nodes.nodes.get(&node).ok_or(libc::ESTALE)?;
        let fh = held.fh.clone();
        let listed = held.place.as_ref().and_then(|(folder, name)| {
            let (listed, a) = self.listed.find(&(*folder, who.uid, who.gid), name)?;
            (*listed == fh).then(|| a.clone())
        });
        if let Some(a) = listed {
            return Ok(self.attr(node, &a));
        }
        self.begin();
        let cred = self.cred(who);
        let a = self.ask(&cred, &fh)?;
        Ok(self.attr(node, &a))
    }

    fn look_through(&mut self, who: Who, node: u64, handle: u64) -> Result<FileAttr, c_int> {
        let Some(open) = self.files.get(&handle) else { return self.attributes(who, node) };
        let a = match open.said.get() {
            Some(said) => said,
            None => {
                let (cred, fh) = (open.cred.clone(), open.fh.clone());
                self.begin();
                self.ask(&cred, &fh)?
            }
        };
        Ok(self.attr(node, &a))
    }

    fn set(&mut self, who: Who, node: u64, changes: &Changes) -> Result<FileAttr, c_int> {
        self.writable()?;
        let fh = self.nodes.fh(node)?;
        self.file_changes(&fh);
        self.begin();
        let cred = self.cred(who);
        let set = Set {
            size: changes.size,
            mode: changes.mode,
            uid: changes.uid,
            gid: changes.gid,
            atime: changes.accessed.map(when),
            mtime: changes.modified.map(when),
        };
        // A size is set through the file's open, if it is open to write;
        // else with the anonymous stateid, all zeros.
        let stateid = changes
            .handle
            .and_then(|handle| self.files.get(&handle))
            .filter(|open| open.access & WRITE != 0 && set.size.is_some())
            .filter(|open| open.generation == self.client().generation)
            .map_or([0; 16], |open| open.stateid);
        let mut ops = Ops::kept();
        ops.putfh(&fh);
        set.write(ops.op(op::SETATTR).fixed(&stateid));
        getattr(&mut ops, attrs::FILE);
        let results = self.run(&cred, &ops)?;
        let a = (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            walk.next(op::SETATTR)?.bitmap()?;
            Ok(attrs::decode(walk.next(op::GETATTR)?)?)
        })()
        .map_err(|fail| fail.errno())?;
        Ok(self.attr(node, &a))
    }

    fn read_link(&mut self, who: Who, node: u64) -> Result<Vec<u8>, c_int> {
        let fh = self.nodes.fh(node)?;
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::new();
        ops.putfh(&fh).op(op::READLINK);
        let results = self.run(&cred, &ops)?;
        let mut walk = results.walk();
        let target = (|| -> Result<_, Fail> {
            walk.next(op::PUTFH)?;
            Ok(walk.next(op::READLINK)?.opaque(4096)?.to_vec())
        })();
        let target = target.map_err(|fail| fail.errno())?;
        let Some(links) = &self.links else { return Ok(target) };
        let folder = self.nodes.folder(node);
        let folder = folder.as_ref().map(|(folder, is_sure)| (folder.as_path(), *is_sure));
        links.text(&target, folder).ok_or(libc::EACCES)
    }

    fn make(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        made: Made<'_>,
        mode: u32,
    ) -> Result<FileAttr, c_int> {
        self.writable()?;
        let dir = self.nodes.fh(folder)?;
        self.name_changes(folder, name);
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::kept();
        ops.putfh(&dir);
        let w = ops.op(op::CREATE);
        let set = match made {
            Made::Folder => {
                w.u32(kind::DIR);
                Set::mode(mode)
            }
            Made::Link(target) => {
                w.u32(kind::LNK).opaque(target.as_bytes());
                Set::default()
            }
            Made::Fifo => {
                w.u32(kind::FIFO);
                Set::mode(mode)
            }
            Made::Socket => {
                w.u32(kind::SOCK);
                Set::mode(mode)
            }
        };
        w.opaque(name.as_bytes());
        set.write(w);
        ops.op(op::GETFH);
        getattr(&mut ops, attrs::FILE);
        let results = self.run(&cred, &ops)?;
        let (fh, a) = (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            let r = walk.next(op::CREATE)?;
            r.bool()?;
            r.u64()?;
            r.u64()?;
            r.bitmap()?;
            let fh = walk.next(op::GETFH)?.opaque(128)?.to_vec();
            Ok((fh, attrs::decode(walk.next(op::GETATTR)?)?))
        })()
        .map_err(|fail| fail.errno())?;
        Ok(self.found(&fh, &a, folder, name))
    }

    /// REMOVE takes a file and an empty folder alike.
    fn remove(&mut self, who: Who, folder: u64, name: &OsStr, _: bool) -> Result<(), c_int> {
        self.writable()?;
        let dir = self.nodes.fh(folder)?;
        self.name_changes(folder, name);
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::kept();
        ops.putfh(&dir).op(op::REMOVE).opaque(name.as_bytes());
        let results = self.run(&cred, &ops)?;
        let mut walk = results.walk();
        walk.next(op::PUTFH).map_err(|fail| fail.errno())?;
        walk.next(op::REMOVE).map(drop).map_err(|fail| fail.errno())
    }

    /// NFS 4's RENAME replaces what is there. To leave it, a file gets the
    /// new name beside its old one, which fails if there is such a name, and
    /// then loses the old one. Where there are no second names, and for a
    /// folder, which has one alone, it is looked whether the new one is free:
    /// what another client makes there in between is replaced, of folders
    /// only an empty one.
    fn rename(
        &mut self,
        who: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), c_int> {
        self.writable()?;
        let (from_dir, to_dir) = (self.nodes.fh(from.0)?, self.nodes.fh(to.0)?);
        if !replace {
            let is_folder = match self.listed.find(&(from.0, who.uid, who.gid), from.1) {
                Some((_, listed)) => listed.kind == kind::DIR,
                None => self.ask_name(who, &from_dir, from.1)?.1.kind == kind::DIR,
            };
            if !is_folder {
                match self.rename_file(who, (&from_dir, from), (&to_dir, to)) {
                    // A filesystem of the server's without second names, or a
                    // folder that took the place of what was listed.
                    Err(libc::EPERM | libc::EOPNOTSUPP | libc::EMLINK | libc::EISDIR) => {}
                    done => {
                        // The file is opened by its place from here on.
                        if done.is_ok() {
                            self.nodes.moved(from, to);
                        }
                        return done;
                    }
                }
            }
            match self.ask_name(who, &to_dir, to.1) {
                Ok(_) => return Err(libc::EEXIST),
                Err(libc::ENOENT) => {}
                Err(err) => return Err(err),
            }
        }
        self.name_changes(from.0, from.1);
        self.name_changes(to.0, to.1);
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::kept();
        ops.putfh(&from_dir).op(op::SAVEFH);
        ops.putfh(&to_dir).op(op::RENAME).opaque(from.1.as_bytes()).opaque(to.1.as_bytes());
        let results = self.run(&cred, &ops)?;
        let mut walk = results.walk();
        let done = (|| -> Result<(), Fail> {
            walk.next(op::PUTFH)?;
            walk.next(op::SAVEFH)?;
            walk.next(op::PUTFH)?;
            walk.next(op::RENAME)?;
            Ok(())
        })();
        done.map_err(|fail| fail.errno())?;
        self.nodes.moved(from, to);
        Ok(())
    }

    fn link(&mut self, who: Who, node: u64, folder: u64, name: &OsStr) -> Result<FileAttr, c_int> {
        self.writable()?;
        let (fh, dir) = (self.nodes.fh(node)?, self.nodes.fh(folder)?);
        self.listed.clear();
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::kept();
        ops.putfh(&fh).op(op::SAVEFH);
        ops.putfh(&dir).op(op::LINK).opaque(name.as_bytes());
        ops.op(op::RESTOREFH);
        getattr(&mut ops, attrs::FILE);
        let results = self.run(&cred, &ops)?;
        let a = (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            walk.next(op::SAVEFH)?;
            walk.next(op::PUTFH)?;
            // change_info4.
            let r = walk.next(op::LINK)?;
            r.bool()?;
            r.u64()?;
            r.u64()?;
            walk.next(op::RESTOREFH)?;
            Ok(attrs::decode(walk.next(op::GETATTR)?)?)
        })()
        .map_err(|fail| fail.errno())?;
        Ok(self.found(&fh, &a, folder, name))
    }

    fn open(&mut self, who: Who, node: u64, flags: i32) -> Result<u64, c_int> {
        let access = access_of(flags);
        if access & WRITE != 0 {
            self.writable()?;
        }
        let fh = self.nodes.fh(node)?;
        let place = self.nodes.nodes.get(&node).and_then(|node| node.place.clone());
        if let Some((folder, name)) = &place {
            self.listed.ask_again(|(listed, ..)| listed == folder, name);
        }
        // The kernel may have let go of the folder.
        let place = place.and_then(|(folder, name)| Some((self.nodes.fh(folder).ok()?, name)));
        self.begin();
        let cred = self.cred(who);
        let handle = self.handle();
        let owner = Self::owner(handle);
        let (client_id, generation) = {
            let client = self.client();
            (client.client_id(), client.generation)
        };
        let place = place.as_ref().map(|(dir, name)| (dir.as_slice(), name.as_os_str()));
        let (stateid, delegation, said) =
            self.open_as(&cred, (access, client_id, &owner), &fh, place)?;
        self.give_back(&cred, &fh, delegation);
        let generation = generation.max(self.client().generation);
        let (unstable, said) = (Unstable::default(), Said::new(said, self.keeps));
        let open = Open { fh, access, cred, owner, stateid, generation, unstable, said };
        self.files.insert(handle, open);
        Ok(handle)
    }

    fn create(
        &mut self,
        who: Who,
        folder: u64,
        name: &OsStr,
        mode: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), c_int> {
        self.writable()?;
        let dir = self.nodes.fh(folder)?;
        self.name_changes(folder, name);
        self.begin();
        let cred = self.cred(who);
        let access = access_of(flags) | WRITE;
        let handle = self.handle();
        let owner = Self::owner(handle);
        let exclusive = flags & libc::O_EXCL != 0;
        let mut set = Set::mode(mode);
        if flags & libc::O_TRUNC != 0 && !exclusive {
            set.size = Some(0);
        }
        let how = if exclusive { GUARDED } else { UNCHECKED };
        let client_id = self.client().client_id();
        let mut ops = Ops::kept();
        ops.putfh(&dir);
        open_args(
            ops.op(op::OPEN),
            access,
            client_id,
            &owner,
            Some((how, &set)),
            Some(name.as_bytes()),
        );
        ops.op(op::GETFH);
        getattr(&mut ops, attrs::FILE);
        let results = self.run(&cred, &ops)?;
        let (stateid, delegation, fh, a) = (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            let (stateid, delegation) = open_result(walk.next(op::OPEN)?)?;
            let fh = walk.next(op::GETFH)?.opaque(128)?.to_vec();
            Ok((stateid, delegation, fh, attrs::decode(walk.next(op::GETATTR)?)?))
        })()
        .map_err(|fail| fail.errno())?;
        self.give_back(&cred, &fh, delegation);
        let generation = self.client().generation;
        let open = Open {
            fh: fh.clone(),
            access,
            cred,
            owner,
            stateid,
            generation,
            unstable: Unstable::default(),
            said: Said::new(a.clone(), self.keeps),
        };
        self.files.insert(handle, open);
        Ok((self.found(&fh, &a, folder, name), handle))
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, c_int> {
        self.files.get_mut(&handle).ok_or(libc::EBADF)?.said.forget();
        self.begin();
        let mut data = Vec::with_capacity(size as usize);
        while data.len() < size as usize {
            let at = offset + data.len() as u64;
            let want = (size as usize - data.len()) as u32;
            let (eof, got) = self.with_open(handle, |client, open| {
                let want = want.min(client.max_read);
                let mut ops = Ops::new();
                ops.putfh(&open.fh).op(op::READ).fixed(&open.stateid).u64(at).u32(want);
                let results = client.run(&open.cred, &ops)?;
                let mut walk = results.walk();
                walk.next(op::PUTFH)?;
                let r = walk.next(op::READ)?;
                let eof = r.bool()?;
                Ok((eof, r.opaque(want as usize)?.to_vec()))
            })?;
            let short = got.is_empty();
            data.extend_from_slice(&got);
            if eof || short {
                break;
            }
        }
        Ok(data)
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, c_int> {
        let fh = self.files.get(&handle).ok_or(libc::EBADF)?.fh.clone();
        self.file_changes(&fh);
        self.begin();
        let mut done = 0;
        while done < data.len() {
            let at = offset + done as u64;
            let (n, verifier, unstable) = self.write_once(handle, at, &data[done..], UNSTABLE)?;
            if n == 0 {
                return Err(libc::EIO);
            }
            if unstable {
                let open = self.files.get(&handle).ok_or(libc::EBADF)?;
                if open.unstable.verifier.is_some_and(|kept| kept != verifier) {
                    // The server restarted after it took the data kept,
                    // which it may have lost: it is written again, to stay.
                    self.rewrite(handle)?;
                }
                let open = self.files.get_mut(&handle).ok_or(libc::EBADF)?;
                open.unstable.verifier = Some(verifier);
                open.unstable.kept.push_back((at, data[done..done + n].to_vec()));
                open.unstable.bytes += n;
            }
            done += n;
        }
        if self.files.get(&handle).is_some_and(|open| open.unstable.bytes > KEEP_MAX) {
            self.commit(handle)?;
        }
        u32::try_from(done).map_err(|_| libc::EIO)
    }

    fn sync(&mut self, handle: u64) -> Result<(), c_int> {
        self.begin();
        self.commit(handle)
    }

    fn close(&mut self, handle: u64) -> Result<(), c_int> {
        if !self.files.contains_key(&handle) {
            return Err(libc::EBADF);
        }
        let done = if self.client().lost {
            Err(libc::ENOTCONN)
        } else {
            self.begin();
            self.finish(handle)
        };
        if done.is_err() && self.files.contains_key(&handle) {
            self.closing.push(handle);
        }
        done
    }

    fn list(&mut self, who: Who, node: u64) -> Result<Vec<Listed>, c_int> {
        let fh = self.nodes.fh(node)?;
        self.begin();
        let cred = self.cred(who);
        let most = self.client().max_read.min(1 << 17);
        let (mut listed, mut looks) = (Vec::new(), HashMap::new());
        let (mut cookie, mut verifier) = (0u64, [0u8; 8]);
        let mut said = ListingBound::default();
        loop {
            let mut ops = Ops::new();
            let w = ops.putfh(&fh).op(op::READDIR);
            w.u64(cookie).fixed(&verifier).u32(most / 4).u32(most);
            attrs::ask(w, attrs::LISTED);
            let results = self.run(&cred, &ops)?;
            let (mut entries, mut bytes) = (0, 0);
            let eof = (|| -> Result<_, Fail> {
                let mut walk = results.walk();
                walk.next(op::PUTFH)?;
                let r = walk.next(op::READDIR)?;
                verifier = r.array()?;
                while r.bool()? {
                    cookie = r.u64()?;
                    let name = r.opaque(4096)?.to_vec();
                    let a = attrs::decode(r)?;
                    entries += 1;
                    let name = OsString::from_vec(name);
                    if !is_name(&name) {
                        continue;
                    }
                    bytes += name.len() + a.fh.len();
                    listed.push(Listed { name: name.clone(), kind: file_type(a.kind) });
                    // A server may leave a name's attributes out.
                    if a.error == 0 && !a.fh.is_empty() {
                        looks.insert(name, (a.fh.clone(), a));
                    }
                }
                Ok(r.bool()?)
            })()
            .map_err(|fail| fail.errno())?;
            said.add(entries, bytes)?;
            if eof || entries == 0 {
                break;
            }
            // A large folder is many answers, each with its own time.
            self.client().begin(Instant::now());
        }
        self.listed.put((node, who.uid, who.gid), looks);
        Ok(listed)
    }

    fn space(&mut self, who: Who, node: u64) -> Result<Space, c_int> {
        let fh = self.nodes.fh(node)?;
        self.begin();
        let cred = self.cred(who);
        let mut ops = Ops::new();
        ops.putfh(&fh);
        getattr(&mut ops, attrs::SPACE);
        let results = self.run(&cred, &ops)?;
        let a = (|| -> Result<_, Fail> {
            let mut walk = results.walk();
            walk.next(op::PUTFH)?;
            Ok(attrs::decode(walk.next(op::GETATTR)?)?)
        })()
        .map_err(|fail| fail.errno())?;
        Ok(Space {
            block: BLOCK as u32,
            blocks: a.space_total / BLOCK,
            free: a.space_free / BLOCK,
            available: a.space_avail / BLOCK,
            files: a.files_total,
            files_free: a.files_avail,
            name_max: if a.max_name == 0 { 255 } else { a.max_name },
        })
    }

    /// Commits and closes what is open, as far as the server can be reached,
    /// and ends the session.
    fn end(&mut self) {
        let handles: Vec<u64> = self.files.keys().copied().collect();
        for handle in handles {
            self.client().begin(Instant::now());
            if self.finish(handle).is_err() && self.client().lost {
                break;
            }
        }
        self.client().goodbye();
    }
}

/// A time to set, from the kernel's.
fn when(time: TimeOrNow) -> When {
    match time {
        TimeOrNow::SpecificTime(at) => When::At(at),
        TimeOrNow::Now => When::Now,
    }
}
