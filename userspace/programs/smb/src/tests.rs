// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client against smbd in the tests' process, through a relay that
//! can cut the connections, as a server that restarts does, or pass
//! nothing on, as one that hangs.

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use folder_server::{
    ANSWER_MAX, Changes, Errno, FileAttr, FileType, Files, KEEPS, Made, ROOT, Who,
};

use smbd::testing::{PASSWORD, Plays};

use crate::share::{Account, Share};
use crate::{Shown, SmbFs, shares};

const WHO: Who = Who { uid: 1000, gid: 1000 };

/// What stands between the client and smbd.
struct Relay {
    addr: SocketAddr,
    streams: Arc<Mutex<Vec<TcpStream>>>,
    silent: Arc<AtomicBool>,
    /// It has the client offer nothing after SMB 3.0.2.
    lowers: Arc<AtomicBool>,
}

/// Passes on what `from` sends, or drops it while `silent`.
fn pass(mut from: TcpStream, mut to: TcpStream, silent: &AtomicBool) {
    let mut buffer = vec![0; 64 * 1024];
    while let Ok(read @ 1..) = from.read(&mut buffer) {
        if !silent.load(Ordering::SeqCst) && to.write_all(&buffer[..read]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Both);
}

impl Relay {
    fn to(server: SocketAddr) -> Relay {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let relay =
            Relay { addr, streams: Arc::default(), silent: Arc::default(), lowers: Arc::default() };
        let (streams, silent) = (relay.streams.clone(), relay.silent.clone());
        let lowers = relay.lowers.clone();
        thread::spawn(move || {
            for mut client in listener.incoming().flatten() {
                let mut server = TcpStream::connect(server).unwrap();
                if lowers.load(Ordering::SeqCst) {
                    let mut length = [0; 4];
                    client.read_exact(&mut length).unwrap();
                    let mut request = vec![0; u32::from_be_bytes(length) as usize];
                    client.read_exact(&mut request).unwrap();
                    smbd::testing::change_dialect(&mut request, 0x0311, 0x0302);
                    server.write_all(&[&length[..], &request].concat()).unwrap();
                }
                let ends = [&client, &server].map(|end| end.try_clone().unwrap());
                streams.lock().unwrap().extend(ends);
                let (back_from, back_to) =
                    (server.try_clone().unwrap(), client.try_clone().unwrap());
                let (there, back) = (silent.clone(), silent.clone());
                thread::spawn(move || pass(client, server, &there));
                thread::spawn(move || pass(back_from, back_to, &back));
            }
        });
        relay
    }

    /// Ends every connection, with the sessions and open files on it.
    fn restart(&self) {
        for stream in self.streams.lock().unwrap().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// smbd sharing a folder of its own, behind a relay.
struct Server {
    folder: PathBuf,
    relay: Relay,
}

impl Server {
    fn new(name: &str) -> Server {
        Server::playing(name, Plays::default())
    }

    fn playing(name: &str, plays: Plays) -> Server {
        let folder = std::env::temp_dir().join(format!("smb-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let folder = fs::canonicalize(&folder).unwrap();
        let relay = Relay::to(smbd::testing::serve_as(&folder, plays).unwrap());
        Server { folder, relay }
    }

    fn account(&self, password: &str) -> Account {
        Account {
            addr: self.relay.addr.to_string(),
            user: "alice".into(),
            password: password.into(),
            domain: String::new(),
        }
    }

    fn files(&self, answer_max: Duration) -> SmbFs {
        self.files_kept(answer_max, KEEPS)
    }

    fn files_kept(&self, answer_max: Duration, keeps: Duration) -> SmbFs {
        let account = self.account(PASSWORD);
        let mut share = Share::connect_and_wait(&account, "Docs", ANSWER_MAX, answer_max).unwrap();
        // Every call that may not be repeated looks first.
        share.stale_after = Duration::ZERO;
        let shown = Shown { uid: WHO.uid, gid: WHO.gid, file_mode: 0o644, dir_mode: 0o755 };
        SmbFs::new(share, "", shown, false, keeps)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn name(name: &str) -> &OsStr {
    OsStr::new(name)
}

fn create(files: &mut SmbFs, folder: u64, file: &str, data: &[u8]) -> (FileAttr, u64) {
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
    let (made, handle) = files.create(WHO, folder, name(file), 0o644, flags).unwrap();
    assert_eq!(files.write(handle, 0, data).unwrap() as usize, data.len());
    (made, handle)
}

fn names(files: &mut SmbFs, folder: u64) -> Vec<String> {
    let listed = files.list(WHO, folder).unwrap();
    let mut names: Vec<String> =
        listed.into_iter().map(|listed| listed.name.into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn files_are_made_written_read_listed_and_cut() {
    let server = Server::new("files");
    let mut files = server.files(folder_server::ANSWER_MAX);
    let folder = files.make(WHO, ROOT, name("d"), Made::Folder, 0o755).unwrap();
    assert_eq!(folder.kind, FileType::Directory);
    let data: Vec<u8> = (0..3_000_000_u32).map(|i| (i % 251) as u8).collect();
    let (made, handle) = create(&mut files, folder.ino, "big", &data);
    files.sync(handle).unwrap();
    assert_eq!(fs::read(server.folder.join("d/big")).unwrap(), data);
    assert!(files.read(handle, 0, 4_000_000).unwrap() == data);
    assert_eq!(files.read(handle, 2_999_999, 10).unwrap(), data[2_999_999..]);
    assert_eq!(files.read(handle, 3_000_000, 10).unwrap(), b"");
    assert_eq!(names(&mut files, folder.ino), ["big"]);
    assert_eq!(files.look_up(WHO, folder.ino, name("big")).unwrap().size, 3_000_000);
    let changes = Changes { size: Some(5), mode: Some(0o444), ..Changes::default() };
    let cut = files.set(WHO, made.ino, &changes).unwrap();
    assert_eq!((cut.size, cut.perm), (5, 0o444));
    assert_eq!(files.attributes(WHO, made.ino).unwrap().size, 5);
    files.close(handle).unwrap();
    let space = files.space(WHO, ROOT).unwrap();
    assert!(space.blocks >= space.free && space.block >= 512);
    files.end();
}

#[test]
fn a_look_at_a_folder_answers_the_next_until_something_in_it_changes() {
    let server = Server::new("ways");
    fs::create_dir_all(server.folder.join("a/b")).unwrap();
    fs::write(server.folder.join("a/b/f"), b"12345").unwrap();
    let mut files = server.files_kept(Duration::from_secs(1), Duration::from_secs(60));
    let a = files.look_up(WHO, ROOT, name("a")).unwrap();
    let b = files.look_up(WHO, a.ino, name("b")).unwrap();
    files.look_up(WHO, b.ino, name("f")).unwrap();
    // No answer of the server's comes from here on.
    server.relay.silent.store(true, Ordering::SeqCst);
    assert_eq!(files.look_up(WHO, ROOT, name("a")), Ok(a));
    assert_eq!(files.look_up(WHO, a.ino, name("b")), Ok(b));
    assert!(files.look_up(WHO, b.ino, name("f")).is_err(), "a file is asked for each time");
    server.relay.silent.store(false, Ordering::SeqCst);
    server.relay.restart();
    // What this computer does there is seen at once.
    let was = files.look_up(WHO, a.ino, name("b")).unwrap();
    thread::sleep(Duration::from_millis(20));
    files.make(WHO, b.ino, name("new"), Made::Folder, 0o755).unwrap();
    assert!(files.look_up(WHO, a.ino, name("b")).unwrap().mtime > was.mtime);
    files.rename(WHO, (a.ino, name("b")), (ROOT, name("c")), false).unwrap();
    assert_eq!(files.look_up(WHO, a.ino, name("b")), Err(libc::ENOENT));
    files.remove(WHO, ROOT, name("a"), true).unwrap();
    assert_eq!(files.look_up(WHO, ROOT, name("a")), Err(libc::ENOENT));
    files.end();
}

#[test]
fn what_was_saved_after_a_file_was_listed_is_told_as_the_server_has_it() {
    let server = Server::new("saved");
    let on_disk = |file: &str| server.folder.join(file);
    fs::write(on_disk("f"), b"old").unwrap();
    let mut files = server.files_kept(ANSWER_MAX, Duration::from_secs(60));
    files.list(WHO, ROOT).unwrap();
    fs::write(on_disk("f"), b"newer").unwrap();
    let f = files.look_up(WHO, ROOT, name("f")).unwrap().ino;
    let handle = files.open(WHO, f, libc::O_RDONLY).unwrap();
    let opened = files.look_through(WHO, f, handle).unwrap();
    assert_eq!((opened.ino, opened.size, opened.kind), (f, 5, FileType::RegularFile));
    assert_eq!(files.read(handle, 0, 100).unwrap(), b"newer");
    let read = files.look_through(WHO, f, handle).unwrap();
    assert_eq!(FileAttr { atime: opened.atime, ..read }, opened, "only it was read since");
    // It grows while it is copied.
    fs::write(on_disk("f"), b"newer still").unwrap();
    assert_eq!(files.look_through(WHO, f, handle).unwrap().size, 11);
    // Another file takes its place, and is not taken for the open one.
    fs::write(on_disk("saved"), b"the newest").unwrap();
    fs::rename(on_disk("saved"), on_disk("f")).unwrap();
    files.list(WHO, ROOT).unwrap();
    let new = files.look_up(WHO, ROOT, name("f")).unwrap();
    assert_eq!(new.size, 10);
    assert_ne!(new.ino, f);
    let opened = files.open(WHO, new.ino, libc::O_RDONLY).unwrap();
    assert_eq!(files.read(opened, 0, 100).unwrap(), b"the newest");
    assert_eq!(files.read(handle, 0, 100).unwrap(), b"newer still");
    assert_eq!(files.look_up(WHO, ROOT, name("f")).unwrap().ino, new.ino);
    files.end();
}

#[test]
fn renaming_replaces_only_when_asked_and_what_is_removed_is_gone() {
    let server = Server::new("rename");
    let mut files = server.files(folder_server::ANSWER_MAX);
    for (file, data) in [("a", b"from a"), ("b", b"from b")] {
        let (_, handle) = create(&mut files, ROOT, file, data);
        files.close(handle).unwrap();
    }
    let kept = files.rename(WHO, (ROOT, name("a")), (ROOT, name("b")), false);
    assert_eq!(kept, Err(libc::EEXIST));
    files.rename(WHO, (ROOT, name("a")), (ROOT, name("b")), true).unwrap();
    assert_eq!(names(&mut files, ROOT), ["b"]);
    assert_eq!(fs::read(server.folder.join("b")).unwrap(), b"from a");
    files.make(WHO, ROOT, name("d"), Made::Folder, 0o755).unwrap();
    let link = files.make(WHO, ROOT, name("l"), Made::Link(name("b")), 0o777);
    assert_eq!(link.map(|made| made.ino), Err(libc::EPERM));
    files.remove(WHO, ROOT, name("b"), false).unwrap();
    files.remove(WHO, ROOT, name("d"), true).unwrap();
    assert_eq!(names(&mut files, ROOT), Vec::<String>::new());
    let gone = files.look_up(WHO, ROOT, name("b"));
    assert_eq!(gone.map(|found| found.ino), Err(libc::ENOENT));
    files.end();
}

#[test]
fn a_wrong_password_is_refused_and_a_server_that_is_not_there_is_lost() {
    let server = Server::new("refused");
    let refused = Share::connect(&server.account("wrong"), "Docs", ANSWER_MAX).err().unwrap();
    assert!(refused.is_refused() && !refused.is_lost(), "{refused}");
    let listed = shares(&server.account(PASSWORD), ANSWER_MAX).unwrap();
    assert!(listed.iter().any(|share| share.name == "Docs"));
    let unused = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let account = Account { addr: unused.to_string(), ..server.account("any") };
    let lost = Share::connect(&account, "Docs", ANSWER_MAX).err().unwrap();
    assert!(lost.is_lost() && !lost.is_refused(), "{lost}");
}

#[test]
fn a_server_that_restarted_is_reached_again_with_the_open_files() {
    let server = Server::new("restart");
    let mut files = server.files(folder_server::ANSWER_MAX);
    let (_, handle) = create(&mut files, ROOT, "open", b"still here");
    let (_, doomed) = create(&mut files, ROOT, "doomed", b"x");
    server.relay.restart();
    assert_eq!(files.read(handle, 0, 100).unwrap(), b"still here");
    fs::remove_file(server.folder.join("doomed")).unwrap();
    assert_eq!(files.read(doomed, 0, 1), Err(libc::ESTALE));
    let (_, other) = create(&mut files, ROOT, "other", b"one");
    fs::write(server.folder.join("other"), b"another").unwrap();
    server.relay.restart();
    assert_eq!(files.read(other, 0, 10), Err(libc::ESTALE), "it is not what was open");
    files.remove(WHO, ROOT, name("other"), false).unwrap();
    server.relay.restart();
    assert_eq!(files.write(handle, 0, b"STILL").unwrap(), 5);
    assert_eq!(files.sync(handle), Err(libc::EIO), "some was written before");
    assert_eq!(files.sync(handle), Ok(()));
    server.relay.restart();
    files.make(WHO, ROOT, name("after"), Made::Folder, 0o755).unwrap();
    assert_eq!(names(&mut files, ROOT), ["after", "open"]);
    server.relay.restart();
    assert_eq!(files.close(handle), Ok(()));
    files.end();
}

#[test]
fn a_server_that_stops_answering_ends_a_call_in_time() {
    let server = Server::new("silent");
    let mut files = server.files(Duration::from_secs(1));
    let (_, handle) = create(&mut files, ROOT, "f", b"data");
    let mut listing = server.files(Duration::from_secs(1));
    server.relay.silent.store(true, Ordering::SeqCst);
    let ends_in_time = |call: &mut dyn FnMut() -> Result<(), Errno>| {
        let asked = Instant::now();
        let answer = call();
        assert!(answer.is_err_and(folder_server::is_lost), "{answer:?}");
        assert!(asked.elapsed() < Duration::from_secs(5), "{:?}", asked.elapsed());
    };
    ends_in_time(&mut || files.read(handle, 0, 4).map(drop));
    // A listing has a time limit for each of its answers.
    ends_in_time(&mut || listing.list(WHO, ROOT).map(drop));
    let asked = Instant::now();
    files.end();
    assert!(asked.elapsed() < Duration::from_secs(5), "{:?}", asked.elapsed());
}

#[test]
fn a_session_is_encrypted_where_the_server_can_and_does_not_ask_for_it() {
    for (name, is_older) in [("asks-nothing", false), ("asks-nothing-older", true)] {
        let server = Server::playing(name, Plays { asks_nothing: true, is_older });
        let mut files = server.files(folder_server::ANSWER_MAX);
        create(&mut files, ROOT, "f", b"data");
        server.relay.restart();
        assert_eq!(names(&mut files, ROOT), ["f"]);
        let share = Share::connect(&server.account(PASSWORD), "Docs", ANSWER_MAX).unwrap();
        assert!(share.is_encrypted());
        assert_eq!(share.protocol(), if is_older { "SMB 3.0.2" } else { "SMB 3.1.1" });
    }
}

#[test]
fn a_share_is_not_used_when_the_dialects_were_changed_on_the_way() {
    let server = Server::new("lowered");
    server.relay.lowers.store(true, Ordering::SeqCst);
    let account = server.account(PASSWORD);
    assert!(Share::connect(&account, "Docs", ANSWER_MAX).is_err());
    server.relay.lowers.store(false, Ordering::SeqCst);
    assert!(Share::connect(&account, "Docs", ANSWER_MAX).is_ok());
}
