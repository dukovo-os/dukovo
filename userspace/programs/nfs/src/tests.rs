// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client against nfsd(8), served in the tests' process from a
//! folder of their own: files made, written, read back and committed,
//! folders listed, names renamed and linked, attributes set, errors as
//! errnos, opens made again after the server lost the client, and a server
//! that stops answering.

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use folder_server::{Changes, FileType, Files, KEEPS, Made, ROOT, TimeOrNow, Who};

use crate::client::Ops;
use crate::{ConnectError, NfsFs, Options, Target, caller, connect};

mod kerberos;

/// A fresh folder for a test.
fn tempdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nfs-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn me() -> Who {
    Who { uid: sysapi::process::uid(), gid: sysapi::process::gid() }
}

/// A test's mount: the filesystem, the shared folder, and who calls.
struct Mounted {
    fs: NfsFs,
    dir: PathBuf,
    who: Who,
}

/// The files of the server at `addr`'s folder Music, mounted with `add`
/// and ending each call `within`.
fn files_at(addr: SocketAddr, add: &str, within: Option<Duration>) -> NfsFs {
    files_kept(addr, add, within, KEEPS)
}

/// [`files_at`], with what the server says kept for `keeps`.
fn files_kept(addr: SocketAddr, add: &str, within: Option<Duration>, keeps: Duration) -> NfsFs {
    let mut options = Options { within, ..Options::default() };
    options.add(&format!("soft,timeo=50,port={}", addr.port())).unwrap();
    options.add(add).unwrap();
    let target = Target::parse("127.0.0.1:/Music").unwrap();
    let (client, root) = connect(&target, &options, &caller()).unwrap();
    NfsFs::new(client, &root, options.read_only, keeps)
}

/// nfsd sharing a fresh folder as Music, mounted with `options`.
fn mounted_with(name: &str, add: &str) -> Mounted {
    let dir = tempdir(name);
    let addr = nfsd::testing::serve(&[("Music", dir.clone())]).unwrap();
    Mounted { fs: files_at(addr, add, None), dir, who: me() }
}

fn mounted(name: &str) -> Mounted {
    mounted_with(name, "")
}

fn name(text: &str) -> &OsStr {
    OsStr::new(text)
}

/// Makes `file` in the root with `data` in it, and closes it: its node.
fn put(fs: &mut NfsFs, file: &str, data: &[u8]) -> u64 {
    let (made, handle) = fs.create(me(), ROOT, name(file), 0o644, libc::O_WRONLY).unwrap();
    fs.write(handle, 0, data).unwrap();
    fs.close(handle).unwrap();
    made.ino
}

#[test]
fn files_are_made_written_and_read_back() {
    let Mounted { mut fs, dir, who } = mounted("files");
    let (attr, handle) =
        fs.create(who, ROOT, name("song.txt"), 0o640, libc::O_WRONLY | libc::O_EXCL).unwrap();
    assert_eq!((attr.kind, attr.perm, attr.size), (FileType::RegularFile, 0o640, 0));
    assert_eq!(fs.write(handle, 0, b"hello, ").unwrap(), 7);
    assert_eq!(fs.write(handle, 7, b"world").unwrap(), 5);
    fs.sync(handle).unwrap();
    fs.close(handle).unwrap();
    assert_eq!(fs::read(dir.join("song.txt")).unwrap(), b"hello, world");

    let found = fs.look_up(who, ROOT, name("song.txt")).unwrap();
    assert_eq!((found.ino, found.size), (attr.ino, 12));
    let handle = fs.open(who, found.ino, libc::O_RDONLY).unwrap();
    assert_eq!(fs.read(handle, 0, 100).unwrap(), b"hello, world");
    assert_eq!(fs.read(handle, 7, 3).unwrap(), b"wor");
    assert_eq!(fs.read(handle, 50, 10).unwrap(), b"");
    fs.close(handle).unwrap();

    // Made again, exclusively: it is there.
    let again = fs.create(who, ROOT, name("song.txt"), 0o640, libc::O_WRONLY | libc::O_EXCL);
    assert_eq!(again.err(), Some(libc::EEXIST));
    // Made again, cut short.
    let (attr, handle) =
        fs.create(who, ROOT, name("song.txt"), 0o640, libc::O_WRONLY | libc::O_TRUNC).unwrap();
    assert_eq!(attr.size, 0);
    fs.close(handle).unwrap();
    assert_eq!(fs.look_up(who, ROOT, name("gone")).err(), Some(libc::ENOENT));
}

#[test]
fn writes_larger_than_the_server_takes_are_split() {
    let Mounted { mut fs, dir, who } = mounted_with("split", "wsize=4096,rsize=4096");
    let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
    let (_, handle) = fs.create(who, ROOT, name("big"), 0o600, libc::O_RDWR).unwrap();
    assert_eq!(fs.write(handle, 0, &data).unwrap(), 20_000);
    assert_eq!(fs.read(handle, 0, 20_000).unwrap(), data);
    fs.close(handle).unwrap();
    assert_eq!(fs::read(dir.join("big")).unwrap(), data);
}

#[test]
fn folders_names_and_links() {
    let Mounted { mut fs, dir, who } = mounted("names");
    let folder = fs.make(who, ROOT, name("album"), Made::Folder, 0o750).unwrap();
    assert_eq!((folder.kind, folder.perm), (FileType::Directory, 0o750));
    let (file, handle) = fs.create(who, folder.ino, name("a"), 0o644, libc::O_WRONLY).unwrap();
    fs.write(handle, 0, b"track").unwrap();
    fs.close(handle).unwrap();

    let link = fs.make(who, ROOT, name("link"), Made::Link(name("album/a")), 0o777).unwrap();
    assert_eq!(link.kind, FileType::Symlink);
    assert_eq!(fs.read_link(who, link.ino).unwrap(), b"album/a");
    let hard = fs.link(who, file.ino, ROOT, name("hard")).unwrap();
    assert_eq!((hard.ino, hard.nlink), (file.ino, 2));

    fs.rename(who, (folder.ino, name("a")), (ROOT, name("b")), true).unwrap();
    assert_eq!(fs::read(dir.join("b")).unwrap(), b"track");
    // The node is the file's still, by its handle.
    assert_eq!(fs.attributes(who, file.ino).unwrap().size, 5);

    let mut names = fs.list(who, ROOT).unwrap();
    names.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<(&str, FileType)> =
        names.iter().map(|listed| (listed.name.to_str().unwrap(), listed.kind)).collect();
    assert_eq!(
        names,
        [
            ("album", FileType::Directory),
            ("b", FileType::RegularFile),
            ("hard", FileType::RegularFile),
            ("link", FileType::Symlink)
        ]
    );

    fs.remove(who, ROOT, name("hard"), false).unwrap();
    let full = fs.make(who, folder.ino, name("inner"), Made::Folder, 0o700).unwrap();
    assert_eq!(fs.remove(who, ROOT, name("album"), true).err(), Some(libc::ENOTEMPTY));
    fs.remove(who, folder.ino, name("inner"), true).unwrap();
    fs.forget(full.ino, 1);
    fs.remove(who, ROOT, name("album"), true).unwrap();
    assert!(!dir.join("album").exists());
}

#[test]
fn a_name_that_is_taken_is_not_replaced_unless_asked() {
    let Mounted { mut fs, dir, who } = mounted("taken");
    let a = put(&mut fs, "a", b"a");
    put(&mut fs, "b", b"b");
    for folder in ["c", "d"] {
        fs.make(who, ROOT, name(folder), Made::Folder, 0o755).unwrap();
    }
    fs.make(who, ROOT, name("l"), Made::Link(name("b")), 0o777).unwrap();
    for (from, to) in [("a", "b"), ("a", "c"), ("c", "d"), ("c", "b"), ("l", "b"), ("a", "a")] {
        let done = fs.rename(who, (ROOT, name(from)), (ROOT, name(to)), false);
        assert_eq!(done, Err(libc::EEXIST), "{from} to {to}");
    }
    assert_eq!(fs::read(dir.join("b")).unwrap(), b"b");
    for (from, to) in [("a", "a2"), ("c", "c2"), ("l", "l2")] {
        fs.rename(who, (ROOT, name(from)), (ROOT, name(to)), false).unwrap();
        assert!(dir.join(from).symlink_metadata().is_err(), "{from}");
    }
    assert!(dir.join("c2").is_dir());
    assert_eq!(fs::read_link(dir.join("l2")).unwrap(), PathBuf::from("b"));
    let moved = fs.look_up(who, ROOT, name("a2")).unwrap();
    assert_eq!((moved.ino, moved.nlink), (a, 1));
    let gone = fs.rename(who, (ROOT, name("a")), (ROOT, name("a3")), false);
    assert_eq!(gone, Err(libc::ENOENT));
}

#[test]
fn a_link_that_leads_out_of_the_folder_is_not_told() {
    let Mounted { fs, who, .. } = mounted("out");
    let target = Target::parse("127.0.0.1:/Music").unwrap();
    let mut fs = fs.seen_at("/network/nas:/Music".into(), &target);
    let album = fs.make(who, ROOT, name("album"), Made::Folder, 0o755).unwrap().ino;
    let told = |fs: &mut NfsFs, target: &str| {
        fs.make(who, album, name("l"), Made::Link(name(target)), 0o777).unwrap();
        let link = fs.look_up(who, album, name("l")).unwrap().ino;
        let text = fs.read_link(who, link).map(|text| String::from_utf8(text).unwrap());
        fs.remove(who, album, name("l"), false).unwrap();
        fs.forget(link, 2);
        text
    };
    assert_eq!(told(&mut fs, "../b").as_deref(), Ok("../b"));
    assert_eq!(told(&mut fs, "/Music/b").as_deref(), Ok("../b"));
    assert_eq!(told(&mut fs, "/etc/passwd"), Err(libc::EACCES));
    assert_eq!(told(&mut fs, "../../../home/dana/notes"), Err(libc::EACCES));
    // Who came by the old path would climb out from the new one.
    fs.make(who, ROOT, name("deep"), Made::Folder, 0o755).unwrap();
    let deep = fs.look_up(who, ROOT, name("deep")).unwrap().ino;
    fs.rename(who, (ROOT, name("album")), (deep, name("album")), true).unwrap();
    let text = told(&mut fs, "../../b");
    assert_eq!(text.as_deref(), Ok("/network/nas:/Music/b"));
}

#[test]
fn a_long_folder_is_listed_in_full() {
    // Answers 4 KiB long, which 300 names fill several of.
    let Mounted { mut fs, who, .. } = mounted_with("long", "rsize=4096");
    for i in 0..300 {
        fs.make(who, ROOT, name(&format!("folder-with-a-long-name-{i:04}")), Made::Folder, 0o700)
            .unwrap();
    }
    let mut names: Vec<_> = fs.list(who, ROOT).unwrap().into_iter().map(|l| l.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 300);
}

#[test]
fn a_listing_answers_the_looks_that_follow_it() {
    let Mounted { mut fs, who, .. } = mounted("looks");
    let files = ["a", "bb", "ccc"];
    for file in files {
        put(&mut fs, file, file.as_bytes());
    }
    let asked = fs.client().sequence();
    fs.list(who, ROOT).unwrap();
    for file in files {
        let found = fs.look_up(who, ROOT, name(file)).unwrap();
        assert_eq!((found.size, found.perm, found.uid), (file.len() as u64, 0o644, who.uid));
        assert_eq!(fs.attributes(who, found.ino).unwrap(), found);
    }
    assert_eq!(fs.client().sequence(), asked + 1, "the listing alone was sent");
    // What one person listed answers nobody else.
    let other = Who { uid: who.uid + 1, ..who };
    fs.look_up(other, ROOT, name("a")).unwrap();
    assert_eq!(fs.client().sequence(), asked + 2);
}

#[test]
fn what_was_saved_after_a_file_was_listed_is_told_as_the_server_has_it() {
    let dir = tempdir("saved");
    let addr = nfsd::testing::serve(&[("Music", dir.clone())]).unwrap();
    let mut fs = files_kept(addr, "", None, Duration::from_secs(60));
    let who = me();
    fs::write(dir.join("f"), b"old").unwrap();
    fs.list(who, ROOT).unwrap();
    fs::write(dir.join("f"), b"newer").unwrap();
    let f = fs.look_up(who, ROOT, name("f")).unwrap().ino;
    let handle = fs.open(who, f, libc::O_RDONLY).unwrap();
    assert_eq!(fs.look_through(who, f, handle).unwrap().size, 5);
    assert_eq!(fs.read(handle, 0, 100).unwrap(), b"newer");
    // It grows while it is copied.
    fs::write(dir.join("f"), b"newer still").unwrap();
    assert_eq!(fs.look_through(who, f, handle).unwrap().size, 11);
    fs.close(handle).unwrap();
    // The old file has another name, and a newer one its place.
    fs.list(who, ROOT).unwrap();
    fs::rename(dir.join("f"), dir.join("f~")).unwrap();
    fs::write(dir.join("f"), b"the newest").unwrap();
    assert_eq!(fs.look_up(who, ROOT, name("f")).unwrap().ino, f, "as it was listed");
    assert_eq!(fs.open(who, f, libc::O_RDONLY), Err(libc::ESTALE));
    let new = fs.look_up(who, ROOT, name("f")).unwrap();
    assert_eq!(new.size, 10);
    assert_ne!(new.ino, f);
    let handle = fs.open(who, new.ino, libc::O_RDONLY).unwrap();
    assert_eq!(fs.read(handle, 0, 100).unwrap(), b"the newest");
    // The kernel does not open it once more while it is open.
    fs::rename(dir.join("f~"), dir.join("f")).unwrap();
    fs.list(who, ROOT).unwrap();
    assert_eq!(fs.look_up(who, ROOT, name("f")).unwrap().ino, f);
    fs.end();
}

#[test]
fn the_file_that_gets_a_new_name_is_the_one_that_has_the_old() {
    let dir = tempdir("renamed-over");
    let addr = nfsd::testing::serve(&[("Music", dir.clone())]).unwrap();
    let mut fs = files_kept(addr, "", None, Duration::from_secs(60));
    let who = me();
    fs::write(dir.join("f"), b"old").unwrap();
    fs.list(who, ROOT).unwrap();
    // An editor leaves the old file as its backup.
    fs::rename(dir.join("f"), dir.join("f~")).unwrap();
    fs::write(dir.join("f"), b"newer").unwrap();
    fs.rename(who, (ROOT, name("f")), (ROOT, name("g")), false).unwrap();
    assert_eq!(fs::read(dir.join("g")).unwrap(), b"newer");
    assert_eq!(fs::read(dir.join("f~")).unwrap(), b"old");
    // What was listed as a file may be a folder by now.
    fs.list(who, ROOT).unwrap();
    fs::rename(dir.join("g"), dir.join("kept")).unwrap();
    fs::create_dir(dir.join("g")).unwrap();
    fs.rename(who, (ROOT, name("g")), (ROOT, name("folder")), false).unwrap();
    assert!(dir.join("folder").is_dir());
    fs.end();
}

#[test]
fn a_file_that_was_renamed_is_opened_all_the_same() {
    let Mounted { mut fs, dir, who } = mounted("renamed-open");
    let f = put(&mut fs, "f", b"data");
    fs.rename(who, (ROOT, name("f")), (ROOT, name("g")), false).unwrap();
    fs::write(dir.join("f"), b"another").unwrap();
    let handle = fs.open(who, f, libc::O_RDONLY).unwrap();
    assert_eq!(fs.read(handle, 0, 100).unwrap(), b"data");
    fs::rename(dir.join("g"), dir.join("h")).unwrap();
    let again = fs.open(who, f, libc::O_RDONLY).unwrap();
    assert_eq!(fs.read(again, 0, 100).unwrap(), b"data");
    fs.end();
}

#[test]
fn a_look_at_a_folder_answers_the_next_until_something_in_it_changes() {
    let Mounted { mut fs, dir, who } = mounted("ways");
    fs::create_dir_all(dir.join("a/b")).unwrap();
    for file in ["x", "y", "z"] {
        fs::write(dir.join("a/b").join(file), file).unwrap();
    }
    let looks = |fs: &mut NfsFs, file: &str| {
        let a = fs.look_up(who, ROOT, name("a"))?;
        let b = fs.look_up(who, a.ino, name("b"))?;
        fs.look_up(who, b.ino, name(file)).map(|_| (a.ino, b.ino))
    };
    let asked = fs.client().sequence();
    looks(&mut fs, "x").unwrap();
    assert_eq!(fs.client().sequence(), asked + 3);
    looks(&mut fs, "y").unwrap();
    let (a, b) = looks(&mut fs, "z").unwrap();
    assert_eq!(fs.client().sequence(), asked + 5, "only the files were asked for");
    // What one person looked at answers nobody else.
    let other = Who { uid: who.uid + 1, ..who };
    fs.look_up(other, ROOT, name("a")).unwrap();
    assert_eq!(fs.client().sequence(), asked + 6);
    fs.make(who, b, name("new"), Made::Folder, 0o755).unwrap();
    let asked = fs.client().sequence();
    looks(&mut fs, "x").unwrap();
    assert!(fs.client().sequence() >= asked + 2, "the folder whose times changed is asked again");
    fs.rename(who, (a, name("b")), (ROOT, name("b")), false).unwrap();
    assert_eq!(looks(&mut fs, "x"), Err(libc::ENOENT));
}

#[test]
fn a_folder_that_was_listed_is_emptied_without_asking_what_each_file_is() {
    let Mounted { mut fs, who, .. } = mounted("emptied");
    let files: Vec<String> = (0..20).map(|number| format!("f{number}")).collect();
    for file in &files {
        put(&mut fs, file, b"");
    }
    fs.list(who, ROOT).unwrap();
    let asked = fs.client().sequence();
    for file in &files {
        fs.look_up(who, ROOT, name(file)).unwrap();
        fs.remove(who, ROOT, name(file), false).unwrap();
    }
    assert_eq!(fs.client().sequence(), asked + files.len() as u32);
}

#[test]
fn a_write_is_seen_by_the_next_look() {
    let Mounted { mut fs, who, .. } = mounted("seen");
    let node = put(&mut fs, "f", b"");
    fs.list(who, ROOT).unwrap();
    assert_eq!(fs.look_up(who, ROOT, name("f")).unwrap().size, 0);
    let handle = fs.open(who, node, libc::O_WRONLY).unwrap();
    fs.write(handle, 0, b"track").unwrap();
    assert_eq!(fs.attributes(who, node).unwrap().size, 5);
    assert_eq!(fs.look_up(who, ROOT, name("f")).unwrap().size, 5);
    fs.close(handle).unwrap();
}

#[test]
fn attributes_are_set() {
    let Mounted { mut fs, dir, who } = mounted("attributes");
    let (file, handle) = fs.create(who, ROOT, name("f"), 0o644, libc::O_RDWR).unwrap();
    fs.write(handle, 0, b"0123456789").unwrap();
    let cut = Changes { size: Some(4), handle: Some(handle), ..Changes::default() };
    assert_eq!(fs.set(who, file.ino, &cut).unwrap().size, 4);
    fs.close(handle).unwrap();
    let at = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let changes = Changes {
        mode: Some(0o600),
        modified: Some(TimeOrNow::SpecificTime(at)),
        ..Changes::default()
    };
    let after = fs.set(who, file.ino, &changes).unwrap();
    assert_eq!((after.perm, after.mtime, after.size), (0o600, at, 4));
    // Without an open: the anonymous stateid.
    let grow = Changes { size: Some(8), ..Changes::default() };
    assert_eq!(fs.set(who, file.ino, &grow).unwrap().size, 8);
    assert_eq!(fs::read(dir.join("f")).unwrap(), b"0123\0\0\0\0");
    let space = fs.space(who, ROOT).unwrap();
    assert!(space.blocks > 0 && space.name_max > 0, "{space:?}");
}

#[test]
fn opens_are_made_again_after_the_server_lost_the_client() {
    let Mounted { mut fs, dir, who } = mounted("lost");
    let (_, handle) = fs.create(who, ROOT, name("f"), 0o644, libc::O_RDWR).unwrap();
    fs.write(handle, 0, b"before").unwrap();
    // As a client that restarted: a new verifier, so the server drops the
    // old client's state, the open among it.
    fs.client().forget([9; 8]);
    fs.write(handle, 6, b" and after").unwrap();
    assert_eq!(fs.read(handle, 0, 64).unwrap(), b"before and after");
    fs.close(handle).unwrap();
    assert_eq!(fs::read(dir.join("f")).unwrap(), b"before and after");
}

#[test]
fn calls_whose_reply_was_lost_are_sent_again() {
    let dir = tempdir("again");
    let addr = nfsd::testing::serve(&[("Music", dir.clone())]).unwrap();
    let mut options = Options::default();
    options.add(&format!("soft,timeo=50,port={}", addr.port())).unwrap();
    let target = Target::parse("127.0.0.1:/Music").unwrap();
    let cred = caller();
    let (mut client, root) = connect(&target, &options, &cred).unwrap();
    // One whose reply the server kept, which it gives again.
    let mut kept = Ops::kept();
    kept.putfh(&root);
    client.run(&cred, &kept).unwrap();
    client.lose_reply();
    client.run(&cred, &kept).unwrap();
    // One whose reply it did not keep: sent again as a new call.
    let mut read = Ops::new();
    read.putfh(&root);
    client.run(&cred, &read).unwrap();
    client.lose_reply();
    client.run(&cred, &read).unwrap();
    client.run(&cred, &read).unwrap();
}

#[test]
fn read_only_mounts_refuse_changes() {
    let Mounted { mut fs, who, .. } = mounted_with("ro", "ro");
    assert_eq!(fs.make(who, ROOT, name("x"), Made::Folder, 0o700).err(), Some(libc::EROFS));
    assert_eq!(fs.open(who, ROOT, libc::O_WRONLY).err(), Some(libc::EROFS));
}

#[test]
fn a_folder_that_is_not_reached_says_why() {
    let dir = tempdir("why");
    let addr = nfsd::testing::serve(&[("Music", dir)]).unwrap();
    // A port that nothing listens on once it is let go of.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let why = |source: &str, port: u16| {
        let mut options = Options::default();
        options.add(&format!("timeo=50,retrans=0,port={port}")).unwrap();
        connect(&Target::parse(source).unwrap(), &options, &caller()).map(drop).unwrap_err()
    };
    let gone = why("127.0.0.1:/Music", closed.port());
    assert!(matches!(gone, ConnectError::Unreachable(_)), "{gone:?}");
    let missing = why("127.0.0.1:/Films", addr.port());
    assert!(matches!(missing, ConnectError::Failed(_)), "{missing:?}");
}

/// The way to a server, on which requests or replies can get lost.
struct Way {
    addr: SocketAddr,
    loses_requests: Arc<AtomicBool>,
    loses_replies: Arc<AtomicBool>,
}

impl Way {
    fn to(server: SocketAddr) -> Way {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let way = Way {
            addr: listener.local_addr().unwrap(),
            loses_requests: Arc::default(),
            loses_replies: Arc::default(),
        };
        let (requests, replies) = (way.loses_requests.clone(), way.loses_replies.clone());
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let server = TcpStream::connect(server).unwrap();
                let back = (server.try_clone().unwrap(), client.try_clone().unwrap());
                let (requests, replies) = (requests.clone(), replies.clone());
                thread::spawn(move || forward(client, server, &requests));
                thread::spawn(move || forward(back.0, back.1, &replies));
            }
        });
        way
    }

    fn lose(&self, requests: bool, replies: bool) {
        self.loses_requests.store(requests, Ordering::SeqCst);
        self.loses_replies.store(replies, Ordering::SeqCst);
    }
}

fn forward(mut from: TcpStream, mut to: TcpStream, lose: &AtomicBool) {
    let mut bytes = [0; 4096];
    while let Ok(n @ 1..) = from.read(&mut bytes) {
        if !lose.load(Ordering::SeqCst) && to.write_all(&bytes[..n]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}

/// nfsd sharing a fresh folder, mounted by way of a [`Way`], each call
/// ending within a second.
fn far(name: &str) -> (Mounted, Way) {
    let dir = tempdir(name);
    let way = Way::to(nfsd::testing::serve(&[("Music", dir.clone())]).unwrap());
    let fs = files_at(way.addr, "", Some(Duration::from_secs(1)));
    (Mounted { fs, dir, who: me() }, way)
}

#[test]
fn a_server_that_stops_answering_ends_a_call_in_time_and_is_used_again() {
    let (Mounted { mut fs, dir, who }, way) = far("silent");
    let a = put(&mut fs, "a", b"a");
    let b = put(&mut fs, "b", b"bb");
    let mode = |mode| Changes { mode: Some(mode), ..Changes::default() };
    // The server gets the first and not the second.
    for (requests, replies) in [(false, true), (true, false)] {
        way.lose(requests, replies);
        let asked = Instant::now();
        let err = fs.set(who, a, &mode(0o600)).unwrap_err();
        assert!(folder_server::is_lost(err), "{err}");
        assert!(asked.elapsed() < Duration::from_secs(4), "{:?}", asked.elapsed());
        way.lose(false, false);
        // Not the answer that was kept for the call given up.
        let after = fs.set(who, b, &mode(0o640)).unwrap();
        assert_eq!((after.size, after.perm), (2, 0o640));
        let on_server = fs::metadata(dir.join("b")).unwrap().permissions().mode();
        assert_eq!(on_server & 0o777, 0o640);
        fs.set(who, b, &mode(0o644)).unwrap();
    }
}

#[test]
fn what_a_closed_file_could_not_commit_is_written_once_the_server_is_back() {
    let (Mounted { mut fs, dir, who }, way) = far("closed");
    let (file, handle) = fs.create(who, ROOT, name("f"), 0o644, libc::O_WRONLY).unwrap();
    fs.write(handle, 0, b"track").unwrap();
    way.lose(false, true);
    let err = fs.close(handle).unwrap_err();
    assert!(folder_server::is_lost(err), "{err}");
    // The server restarts, and what it had not committed is gone.
    fs::write(dir.join("f"), b"").unwrap();
    fs.expect_a_restart();
    way.lose(false, false);
    fs.attributes(who, file.ino).unwrap();
    assert_eq!(fs::read(dir.join("f")).unwrap(), b"track");
}

#[test]
fn the_end_of_a_mount_does_not_wait_long_for_a_server_that_is_gone() {
    let (Mounted { mut fs, .. }, way) = far("goodbye");
    way.lose(true, true);
    let asked = Instant::now();
    fs.end();
    assert!(asked.elapsed() < Duration::from_secs(8), "{:?}", asked.elapsed());
}
