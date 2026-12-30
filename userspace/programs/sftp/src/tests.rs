// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client against the server of [`crate::testing`], on a thread at the
//! other end of a socket pair, which serves a temporary folder.

use std::ffi::OsStr;
use std::fs::{self, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use folder_server::{ANSWER_MAX, Changes, FileType, Files, Made, ROOT, Space, TimeOrNow, Who};

use crate::testing::{How, NUMBER, Served, Shared, names_packet, status_packet};
use crate::wire::{Attrs, Bad, Extensions, Limits, Reply, Statvfs, Writer, kind, open, status};
use crate::{Client, Server, SftpFs, Stream};

const DANA: Who = Who { uid: 4711, gid: 4712 };

/// The client's end of the socket pair.
struct Line(UnixStream);

impl Read for Line {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}

impl Write for Line {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Stream for Line {
    fn give_up_at(&mut self, until: Instant) {
        let left = until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        #[allow(clippy::disallowed_methods, reason = "the tests run on Linux, where it works")]
        self.0.set_read_timeout(Some(left)).unwrap();
    }
}

/// The way to a test's server: each connection is one of its own.
struct Way {
    home: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

impl Server for Way {
    type Stream = Line;

    fn connect(&mut self, _: Instant) -> Result<Line, i32> {
        if self.shared.lock().unwrap().how.is_gone {
            return Err(libc::ECONNREFUSED);
        }
        let (ours, theirs) = UnixStream::pair().unwrap();
        let served = Served::new(self.home.clone(), self.shared.clone());
        thread::spawn(move || served.run(theirs));
        Ok(Line(ours))
    }
}

/// The folder a test is served from, removed with it.
struct Home {
    path: PathBuf,
    shared: Arc<Mutex<Shared>>,
}

impl Drop for Home {
    fn drop(&mut self) {
        // What is left in the temporary folder harms no other test.
        let _ = fs::remove_dir_all(&self.path);
    }
}

impl Home {
    fn new(how: How) -> Home {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sftp-test-{}-{number}", std::process::id()));
        fs::create_dir_all(path.join("top")).unwrap();
        let shared = Arc::new(Mutex::new(Shared { how, asked: Vec::new() }));
        Home { path: fs::canonicalize(path).unwrap(), shared }
    }

    fn way(&self) -> Way {
        Way { home: self.path.clone(), shared: self.shared.clone() }
    }

    fn folder(&self) -> SftpFs<Way> {
        SftpFs::new(self.way(), "top".into(), DANA, Duration::from_secs(60), soon()).unwrap()
    }

    fn how(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap()
    }

    /// The requests since the last look.
    fn asked(&self) -> Vec<u8> {
        std::mem::take(&mut self.how().asked).into_iter().map(|(kind, _)| kind).collect()
    }

    fn on_disk(&self, name: &str) -> PathBuf {
        self.path.join("top").join(name)
    }

    fn put(&self, name: &str, data: &[u8]) {
        fs::write(self.on_disk(name), data).unwrap();
    }

    fn data(&self, name: &str) -> Vec<u8> {
        fs::read(self.on_disk(name)).unwrap()
    }
}

fn name(name: &str) -> &OsStr {
    OsStr::new(name)
}

/// The number of `file` in the folder's root.
fn node(files: &mut SftpFs<Way>, file: &str) -> u64 {
    files.look_up(DANA, ROOT, name(file)).unwrap().ino
}

fn open_file(files: &mut SftpFs<Way>, file: &str, flags: i32) -> u64 {
    let node = node(files, file);
    files.open(DANA, node, flags).unwrap()
}

/// Bytes that differ from one place to another.
fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i % 251) as u8).collect()
}

#[test]
fn a_file_is_made_written_read_and_listed() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    let flags = libc::O_RDWR | libc::O_CREAT;
    let (made, handle) = files.create(DANA, ROOT, name("new"), 0o640, flags).unwrap();
    assert_eq!(
        (made.kind, made.perm, made.uid, made.gid),
        (FileType::RegularFile, 0o640, 4711, 4712)
    );
    let data = pattern(1 << 20);
    assert_eq!(files.write(handle, 0, &data).unwrap(), 1 << 20);
    assert_eq!(files.read(handle, 0, 1 << 20).unwrap(), data);
    assert_eq!(files.read(handle, 1000, 5).unwrap(), data[1000..1005]);
    assert_eq!(files.read(handle, data.len() as u64 - 3, 100).unwrap().len(), 3);
    assert!(files.read(handle, 1 << 30, 100).unwrap().is_empty());
    files.close(handle).unwrap();
    assert_eq!(files.read(handle, 0, 1), Err(libc::EBADF));
    assert_eq!(home.data("new"), data);
    let listed = files.list(DANA, ROOT).unwrap();
    assert_eq!((listed[0].name.as_os_str(), listed.len()), (name("new"), 1));
    assert_eq!(files.attributes(DANA, ROOT).unwrap().kind, FileType::Directory);
}

#[test]
fn the_parts_of_a_long_read_or_write_are_on_the_way_at_once_and_answered_in_any_order() {
    let home = Home::new(How { limit: Some(32 << 10), ..How::default() });
    let mut files = home.folder();
    let data = pattern(256 << 10);
    home.put("f", b"");
    let handle = open_file(&mut files, "f", libc::O_RDWR);
    // The server answers none of eight before it has them all.
    home.how().how.batch = 8;
    files.write(handle, 0, &data).unwrap();
    assert_eq!(files.read(handle, 0, 256 << 10).unwrap(), data);
}

#[test]
fn parts_are_as_long_as_the_server_takes_them_and_no_longer_than_255_kib() {
    for (limit, plain, parts) in
        [(None, false, 5), (Some(1 << 30), false, 5), (Some(0), false, 32), (None, true, 32)]
    {
        let home = Home::new(How { limit, is_plain: plain, ..How::default() });
        let mut files = home.folder();
        home.put("f", &pattern(1 << 20));
        let handle = open_file(&mut files, "f", libc::O_RDONLY);
        home.how().asked.clear();
        assert_eq!(files.read(handle, 0, 1 << 20).unwrap(), pattern(1 << 20));
        let asked = std::mem::take(&mut home.how().asked);
        assert_eq!(asked.len(), parts, "{limit:?} {plain}");
        assert!(asked.iter().all(|&(_, length)| length <= 255 << 10));
    }
}

#[test]
fn a_short_read_is_asked_for_its_rest_and_only_the_end_of_the_file_ends_early() {
    let home = Home::new(How { short: Some(1000), ..How::default() });
    let mut files = home.folder();
    home.put("f", &pattern(100_000));
    let handle = open_file(&mut files, "f", libc::O_RDONLY);
    assert_eq!(files.read(handle, 10, 90_000).unwrap(), pattern(100_000)[10..90_010]);
    assert_eq!(files.read(handle, 99_000, 1 << 20).unwrap(), pattern(100_000)[99_000..]);
}

#[test]
fn answers_that_come_in_pieces_are_put_together() {
    let home = Home::new(How { piece: Some(1), ..How::default() });
    let mut files = home.folder();
    home.put("f", &pattern(3000));
    let handle = open_file(&mut files, "f", libc::O_RDONLY);
    assert_eq!(files.read(handle, 0, 3000).unwrap(), pattern(3000));
}

#[test]
fn an_error_in_the_middle_of_a_long_read_leaves_nothing_on_the_way() {
    let home = Home::new(How { limit: Some(32 << 10), ..How::default() });
    let mut files = home.folder();
    home.put("f", &pattern(8 << 20));
    let handle = open_file(&mut files, "f", libc::O_RDWR);
    home.how().how.refuses = Some((kind::READ, status::PERMISSION_DENIED));
    assert_eq!(files.read(handle, 0, 4 << 20), Err(libc::EACCES));
    home.how().how.refuses = Some((kind::WRITE, status::FAILURE));
    assert_eq!(files.write(handle, 0, &pattern(4 << 20)), Err(libc::ENOSPC));
    // An answer left over would be taken for this one.
    home.how().how.refuses = None;
    assert_eq!(files.read(handle, 0, 100).unwrap(), pattern(100));
}

#[test]
fn what_a_listing_said_answers_the_looks_after_it() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    for file in ["a", "b", "c", "d"] {
        home.put(file, b"12345");
    }
    home.asked();
    let mut listed = files.list(DANA, ROOT).unwrap();
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(listed.len(), 4);
    home.asked();
    for listed in &listed {
        let file = files.look_up(DANA, ROOT, &listed.name).unwrap();
        assert_eq!(files.attributes(DANA, file.ino).unwrap().size, 5);
    }
    assert!(home.asked().is_empty());
    // A change in the folder is seen.
    let handle = open_file(&mut files, "a", libc::O_WRONLY);
    files.write(handle, 5, b"678").unwrap();
    let a = node(&mut files, "a");
    assert_eq!(files.attributes(DANA, a).unwrap().size, 8);
}

#[test]
fn a_file_that_was_saved_after_it_was_listed_is_told_as_the_server_has_it() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"old");
    files.list(DANA, ROOT).unwrap();
    home.put("f", b"newer");
    home.asked();
    let f = node(&mut files, "f");
    let handle = files.open(DANA, f, libc::O_RDONLY).unwrap();
    assert_eq!(files.look_through(DANA, f, handle).unwrap().size, 5);
    assert_eq!(files.read(handle, 0, 100), Ok(b"newer".to_vec()));
    // It grows while it is copied.
    home.put("f", b"newer still");
    assert_eq!(files.look_through(DANA, f, handle).unwrap().size, 11);
    files.close(handle).unwrap();
    home.put("f", b"newest");
    assert_eq!(files.look_up(DANA, ROOT, name("f")).unwrap().size, 6);
    // The second `READ` finds the end of the file. `CLOSE` is not waited for.
    let small = [kind::OPEN, kind::FSTAT, kind::READ, kind::READ, kind::FSTAT, kind::CLOSE];
    assert_eq!(home.asked(), [&small[..], &[kind::LSTAT]].concat());
    assert_eq!(files.attributes(DANA, f).unwrap().size, 6);
}

#[test]
fn a_file_that_took_the_place_of_an_open_one_is_opened_and_not_the_old_one() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"old");
    home.put("same", b"same");
    let [old, same] = ["f", "same"].map(|file| node(&mut files, file));
    let handle = files.open(DANA, old, libc::O_RDONLY).unwrap();
    files.open(DANA, same, libc::O_RDONLY).unwrap();
    home.put("saved", b"newer");
    fs::rename(home.on_disk("saved"), home.on_disk("f")).unwrap();
    // Even a listing that is newer than the opening does not answer.
    files.list(DANA, ROOT).unwrap();
    let new = files.look_up(DANA, ROOT, name("f")).unwrap();
    assert_eq!(new.size, 5);
    assert_ne!(new.ino, old);
    assert_eq!(files.look_through(DANA, old, handle).unwrap().size, 3);
    assert_eq!(files.read(handle, 0, 100), Ok(b"old".to_vec()));
    let opened = files.open(DANA, new.ino, libc::O_RDONLY).unwrap();
    assert_eq!(files.read(opened, 0, 100), Ok(b"newer".to_vec()));
    assert_eq!(node(&mut files, "same"), same, "it is the one that is open");
    // Its size is what this side wrote, not what it was.
    let written = files.open(DANA, same, libc::O_WRONLY).unwrap();
    files.write(written, 4, b" and more").unwrap();
    assert_eq!(node(&mut files, "same"), same);
}

#[test]
fn a_look_at_a_folder_answers_the_next_until_something_in_it_changes() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    fs::create_dir(home.on_disk("a")).unwrap();
    fs::create_dir(home.on_disk("a/b")).unwrap();
    for file in ["a/b/x", "a/b/y", "a/b/z"] {
        home.put(file, b"12345");
    }
    let looks = |files: &mut SftpFs<Way>, file: &str| {
        let a = files.look_up(DANA, ROOT, name("a"))?;
        let b = files.look_up(DANA, a.ino, name("b"))?;
        files.look_up(DANA, b.ino, name(file)).map(|_| b.ino)
    };
    looks(&mut files, "x").unwrap();
    home.asked();
    looks(&mut files, "y").unwrap();
    let b = looks(&mut files, "z").unwrap();
    assert_eq!(home.asked(), [kind::LSTAT; 2], "only the files were asked for");
    files.make(DANA, b, name("new"), Made::Folder, 0o755).unwrap();
    home.asked();
    looks(&mut files, "x").unwrap();
    assert_eq!(home.asked().len(), 2, "the folder whose times changed is asked for again");
    let a = node(&mut files, "a");
    files.rename(DANA, (a, name("b")), (ROOT, name("b")), false).unwrap();
    assert_eq!(looks(&mut files, "x"), Err(libc::ENOENT));
}

#[test]
fn names_that_can_be_no_file_are_left_out() {
    let more = [&b""[..], b"a/b", b"/etc", b"x\0y", &[b'n'; 2000], b"f\xe9te"];
    let more_names = more.iter().map(|name| name.to_vec()).collect();
    let home = Home::new(How { more_names, ..How::default() });
    let mut files = home.folder();
    let listed = files.list(DANA, ROOT).unwrap();
    let names: Vec<&[u8]> = listed.iter().map(|listed| listed.name.as_bytes()).collect();
    assert_eq!(names, [b"f\xe9te"]);
}

#[test]
fn a_file_keeps_its_number_while_it_and_its_folder_are_renamed() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    let folder = files.make(DANA, ROOT, name("d"), Made::Folder, 0o755).unwrap();
    assert_eq!(folder.kind, FileType::Directory);
    home.put("d/f", b"inside");
    let file = files.look_up(DANA, folder.ino, name("f")).unwrap().ino;
    files.rename(DANA, (ROOT, name("d")), (ROOT, name("e")), false).unwrap();
    files.rename(DANA, (folder.ino, name("f")), (ROOT, name("g")), true).unwrap();
    assert_eq!(files.attributes(DANA, file).unwrap().size, 6);
    assert_eq!(home.data("g"), b"inside");
    files.remove(DANA, ROOT, name("g"), false).unwrap();
    files.remove(DANA, ROOT, name("e"), true).unwrap();
    assert_eq!(files.attributes(DANA, file), Err(libc::ENOENT));
    assert_eq!(files.look_up(DANA, ROOT, name("e")), Err(libc::ENOENT));
}

#[test]
fn a_name_that_is_taken_is_not_written_over_unless_asked() {
    for is_plain in [false, true] {
        let home = Home::new(How { is_plain, ..How::default() });
        let mut files = home.folder();
        home.put("a", b"a");
        home.put("b", b"b");
        let (a, b) = ((ROOT, name("a")), (ROOT, name("b")));
        assert_eq!(files.rename(DANA, a, b, false), Err(libc::EEXIST));
        let made = files.make(DANA, ROOT, name("a"), Made::Folder, 0o755);
        assert_eq!(made, Err(libc::EEXIST));
        let made = files.make(DANA, ROOT, name("a"), Made::Link(name("b")), 0o777);
        assert_eq!(made, Err(libc::EEXIST));
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL;
        let made = files.create(DANA, ROOT, name("a"), 0o644, flags);
        assert_eq!(made, Err(libc::EEXIST));
        // One that is there is opened without O_EXCL.
        files.create(DANA, ROOT, name("a"), 0o644, libc::O_WRONLY).unwrap();
        assert_eq!((home.data("a"), home.data("b")), (b"a".to_vec(), b"b".to_vec()));
        let replaced = files.rename(DANA, a, b, true);
        if is_plain {
            assert_eq!(replaced, Err(libc::EEXIST));
            assert_eq!(home.data("b"), b"b", "nothing is removed to make room");
        } else {
            replaced.unwrap();
            assert_eq!(home.data("b"), b"a");
        }
    }
}

#[test]
fn a_name_that_is_taken_stays_where_the_server_would_replace_it() {
    let home = Home::new(How { replaces: true, ..How::default() });
    let mut files = home.folder();
    home.put("a", b"a");
    home.put("b", b"b");
    let (a, b) = ((ROOT, name("a")), (ROOT, name("b")));
    assert_eq!(files.rename(DANA, a, b, false), Err(libc::EEXIST));
    assert_eq!((home.data("a"), home.data("b")), (b"a".to_vec(), b"b".to_vec()));
    assert_eq!(files.rename(DANA, a, (ROOT, name("c")), false), Ok(()));
    assert_eq!(home.data("c"), b"a");
}

#[test]
fn a_folder_that_is_not_empty_stays() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    fs::create_dir_all(home.on_disk("full/inside")).unwrap();
    fs::create_dir(home.on_disk("empty")).unwrap();
    home.put("file", b"");
    assert_eq!(files.remove(DANA, ROOT, name("full"), true), Err(libc::ENOTEMPTY));
    let to_full = (ROOT, name("full"));
    assert_eq!(files.rename(DANA, (ROOT, name("empty")), to_full, true), Err(libc::ENOTEMPTY));
    assert_eq!(files.rename(DANA, (ROOT, name("file")), to_full, true), Err(libc::EISDIR));
}

#[test]
fn what_the_server_refuses_has_the_number_of_the_reason() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"");
    assert_eq!(files.look_up(DANA, ROOT, name("none")), Err(libc::ENOENT));
    let f = node(&mut files, "f");
    for (code, error) in [
        (status::PERMISSION_DENIED, libc::EACCES),
        (status::OP_UNSUPPORTED, libc::EOPNOTSUPP),
        (status::NO_CONNECTION, libc::ENOTCONN),
        (status::CONNECTION_LOST, libc::ENOTCONN),
        (status::FAILURE, libc::EIO),
        (99, libc::EIO),
    ] {
        home.how().how.refuses = Some((kind::OPEN, code));
        assert_eq!(files.open(DANA, f, libc::O_RDONLY), Err(error), "{code}");
    }
}

#[test]
fn links_are_links_and_no_fifo_is_made() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"data");
    let link = files.make(DANA, ROOT, name("l"), Made::Link(name("f")), 0o777).unwrap();
    assert_eq!(link.kind, FileType::Symlink);
    assert_eq!(files.read_link(DANA, link.ino).unwrap(), b"f");
    assert_eq!(fs::read_link(home.on_disk("l")).unwrap(), Path::new("f"));
    let mode = Changes { mode: Some(0o600), ..Changes::default() };
    assert_eq!(files.set(DANA, link.ino, &mode), Err(libc::EOPNOTSUPP));
    for made in [Made::Fifo, Made::Socket] {
        assert_eq!(files.make(DANA, ROOT, name("p"), made, 0o644), Err(libc::EPERM));
    }
}

#[test]
fn a_link_that_leads_out_of_the_folder_is_not_told() {
    let home = Home::new(How::default());
    let mut files = home.folder().seen_at("/network/nas:/top".into());
    let music = files.make(DANA, ROOT, name("music"), Made::Folder, 0o755).unwrap().ino;
    let inside = home.on_disk("photos/a").into_os_string().into_string().unwrap();
    for (link, target, expected) in [
        ("near", "../f", Ok("../f")),
        ("absolute", inside.as_str(), Ok("../photos/a")),
        ("out", "../../../../home/dana/notes", Err(libc::EACCES)),
        ("root", "/etc/passwd", Err(libc::EACCES)),
    ] {
        let made = files.make(DANA, music, name(link), Made::Link(name(target)), 0o777).unwrap();
        let text = files.read_link(DANA, made.ino).map(|text| String::from_utf8(text).unwrap());
        assert_eq!(text.as_deref().map_err(|error| *error), expected, "{link}");
    }
}

#[test]
fn a_folder_that_was_listed_is_emptied_without_asking_what_each_file_is() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    let all: Vec<String> = (0..20).map(|number| format!("f{number}")).collect();
    for file in &all {
        home.put(file, b"");
    }
    assert_eq!(files.list(DANA, ROOT).unwrap().len(), all.len());
    home.asked();
    for file in &all {
        files.look_up(DANA, ROOT, name(file)).unwrap();
        files.remove(DANA, ROOT, name(file), false).unwrap();
    }
    assert_eq!(home.asked(), vec![kind::REMOVE; all.len()]);
}

#[test]
fn another_name_for_a_file_is_made_only_where_the_server_can() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"data");
    let f = node(&mut files, "f");
    files.link(DANA, f, ROOT, name("g")).unwrap();
    assert_eq!(home.data("g"), b"data");
    assert_eq!(files.link(DANA, f, ROOT, name("g")), Err(libc::EEXIST));
    let home = Home::new(How { is_plain: true, ..How::default() });
    let mut files = home.folder();
    home.put("f", b"data");
    let f = node(&mut files, "f");
    assert_eq!(files.link(DANA, f, ROOT, name("g")), Err(libc::EPERM));
}

#[test]
fn room_is_told_and_data_made_to_last_where_the_server_can() {
    for is_plain in [false, true] {
        let home = Home::new(How { is_plain, ..How::default() });
        let mut files = home.folder();
        home.put("f", b"");
        let handle = open_file(&mut files, "f", libc::O_WRONLY);
        home.asked();
        files.sync(handle).unwrap();
        let space = files.space(DANA, ROOT).unwrap();
        if is_plain {
            assert_eq!(space, Space::default());
            assert!(home.asked().is_empty());
        } else {
            let told = Space {
                block: 512,
                blocks: 100,
                free: 60,
                available: 50,
                files: 30,
                files_free: 20,
                name_max: 255,
            };
            assert_eq!(space, told);
            assert_eq!(home.asked(), [kind::EXTENDED; 2]);
        }
    }
}

#[test]
fn size_mode_and_times_are_set_and_owners_are_not() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"0123456789");
    let f = node(&mut files, "f");
    let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
    let both = Changes {
        accessed: Some(TimeOrNow::SpecificTime(at(1000))),
        modified: Some(TimeOrNow::SpecificTime(at(2000))),
        ..Changes::default()
    };
    let set = files.set(DANA, f, &both).unwrap();
    assert_eq!((set.atime, set.mtime), (at(1000), at(2000)));
    let one = Changes { modified: Some(TimeOrNow::Now), ..Changes::default() };
    let set = files.set(DANA, f, &one).unwrap();
    assert_eq!(set.atime, at(1000), "the time that was not given stays");
    assert!(set.mtime > SystemTime::now() - Duration::from_secs(60));
    let shorter = Changes { size: Some(4), mode: Some(0o600), ..Changes::default() };
    let set = files.set(DANA, f, &shorter).unwrap();
    assert_eq!((set.size, set.perm), (4, 0o600));
    let handle = files.open(DANA, f, libc::O_WRONLY).unwrap();
    let longer = Changes { size: Some(6), handle: Some(handle), ..Changes::default() };
    assert_eq!(files.set(DANA, f, &longer).unwrap().size, 6);
    assert_eq!(home.data("f"), b"0123\0\0");
    for owner in [
        Changes { uid: Some(0), ..Changes::default() },
        Changes { gid: Some(0), ..Changes::default() },
    ] {
        assert_eq!(files.set(DANA, f, &owner), Err(libc::EPERM));
    }
}

#[test]
fn a_file_is_cut_off_as_it_is_opened_and_written_where_the_kernel_says() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"old");
    let handle = open_file(&mut files, "f", libc::O_WRONLY | libc::O_APPEND);
    files.write(handle, 0, b"O").unwrap();
    files.write(handle, 3, b"er").unwrap();
    assert_eq!(home.data("f"), b"Older");
    open_file(&mut files, "f", libc::O_WRONLY | libc::O_TRUNC);
    assert!(home.data("f").is_empty());
}

#[test]
fn a_file_of_another_account_is_left_to_the_server_to_refuse() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"");
    fs::set_permissions(home.on_disk("f"), Permissions::from_mode(0o461)).unwrap();
    let own = files.look_up(DANA, ROOT, name("f")).unwrap();
    assert_eq!(own.perm, 0o461);
    let home = Home::new(How { owner: Some(12345), ..How::default() });
    let mut files = home.folder();
    home.put("f", b"");
    fs::set_permissions(home.on_disk("f"), Permissions::from_mode(0o461)).unwrap();
    let anothers = files.look_up(DANA, ROOT, name("f")).unwrap();
    assert_eq!((anothers.perm, anothers.uid), (0o761, DANA.uid));
}

#[test]
fn the_folder_is_one_that_is_there_from_the_home_folder_on() {
    let home = Home::new(How::default());
    home.put("f", b"");
    for (top, error) in [("top/f", libc::ENOTDIR), ("none", libc::ENOENT)] {
        let folder = SftpFs::new(home.way(), top.into(), DANA, Duration::ZERO, soon());
        assert_eq!(folder.err(), Some(error), "{top}");
    }
    let mut files = SftpFs::new(home.way(), PathBuf::new(), DANA, Duration::ZERO, soon()).unwrap();
    assert_eq!(files.list(DANA, ROOT).unwrap()[0].name, "top");
}

#[test]
fn what_is_open_is_closed_at_the_end() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"");
    open_file(&mut files, "f", libc::O_RDONLY);
    open_file(&mut files, "f", libc::O_RDONLY);
    home.asked();
    files.end();
    assert_eq!(home.asked(), [kind::CLOSE; 2]);
}

/// Has the server answer the next request with `garbage`, and checks that
/// this ends the connection.
fn ends_the_connection(garbage: &[u8]) {
    let home = Home::new(How::default());
    home.put("f", b"12");
    let mut client = Client::new(home.way().connect(Instant::now()).unwrap(), soon()).unwrap();
    let file = home.on_disk("f");
    let handle = client.open(file.as_os_str().as_bytes(), open::READ, Attrs::default()).unwrap();
    home.how().how.garbage = Some(garbage.to_vec());
    assert_eq!(client.read(&handle, 0, 2), Err(libc::ENOTCONN), "{garbage:?}");
    home.asked();
    assert_eq!(client.fstat(&handle), Err(libc::ENOTCONN));
    assert!(home.asked().is_empty());
}

fn soon() -> Instant {
    Instant::now() + ANSWER_MAX
}

#[test]
fn what_is_no_answer_ends_the_connection() {
    // A length past the most, and one with no packet.
    ends_the_connection(&[0xff; 4]);
    ends_the_connection(&[0; 4]);
    // A type that is no answer.
    ends_the_connection(&[&[0, 0, 0, 5, 99][..], &NUMBER].concat());
    // A number that nobody waits for.
    ends_the_connection(&status_packet(77_777, status::OK));
    let number = u32::from_be_bytes(NUMBER);
    // More than was asked for, another kind of answer, and `OK` for data.
    ends_the_connection(&Writer::new(kind::DATA).u32(number).string(b"123").finish());
    ends_the_connection(&Writer::new(kind::HANDLE).u32(number).string(b"h").finish());
    ends_the_connection(&status_packet(number, status::OK));
}

#[test]
fn a_server_that_does_not_answer_ends_a_call_in_time() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"");
    open_file(&mut files, "f", libc::O_RDONLY);
    files.answer_max = Duration::from_millis(200);
    home.how().how.is_silent = true;
    let start = Instant::now();
    assert_eq!(files.list(DANA, ROOT), Err(libc::ETIMEDOUT));
    assert_eq!(files.make(DANA, ROOT, name("d"), Made::Folder, 0o700), Err(libc::ETIMEDOUT));
    files.end();
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_server_that_is_gone_fails_every_call_until_it_is_back() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"12");
    let handle = open_file(&mut files, "f", libc::O_RDONLY);
    home.how().how.is_gone = true;
    for _ in 0..2 {
        assert_eq!(files.list(DANA, ROOT), Err(libc::ECONNREFUSED));
        assert_eq!(files.read(handle, 0, 2), Err(libc::ECONNREFUSED));
    }
    home.how().how.is_gone = false;
    assert_eq!(files.read(handle, 0, 2), Ok(b"12".to_vec()));
    files.end();
}

#[test]
fn a_lost_connection_is_made_again_with_the_open_files() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"12");
    home.put("g", b"");
    let read = open_file(&mut files, "f", libc::O_RDONLY);
    let written = open_file(&mut files, "g", libc::O_WRONLY | libc::O_TRUNC);
    home.how().how.drops = true;
    assert_eq!(files.write(written, 0, b"ab"), Ok(2));
    // The other file is opened again when it is used, and only once.
    assert_eq!(files.read(read, 0, 2), Ok(b"12".to_vec()));
    home.asked();
    assert_eq!(files.read(read, 1, 1), Ok(b"2".to_vec()));
    assert_eq!(home.asked(), [kind::READ]);
    assert_eq!(files.write(written, 2, b"c"), Ok(1));
    assert_eq!(home.data("g"), b"abc");
    // A file of a connection that is gone is not closed on another.
    home.how().how.drops = true;
    files.list(DANA, ROOT).unwrap();
    home.asked();
    assert_eq!(files.close(read), Ok(()));
    assert!(home.asked().is_empty());
    // One that is gone meanwhile says so, and the others go on.
    fs::remove_file(home.on_disk("g")).unwrap();
    assert_eq!(files.write(written, 0, b"x"), Err(libc::ESTALE));
    assert!(files.list(DANA, ROOT).is_ok());
}

#[test]
fn another_file_at_the_path_is_not_read_on_after_a_lost_connection() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    let names = ["same", "longer", "newer"];
    names.iter().for_each(|name| home.put(name, b"12"));
    // What was just looked at may be another file as it is opened.
    let node = node(&mut files, "same");
    home.asked();
    let same = files.open(DANA, node, libc::O_RDONLY).unwrap();
    assert_eq!(home.asked(), [kind::OPEN, kind::FSTAT]);
    let [longer, newer] = ["longer", "newer"].map(|file| open_file(&mut files, file, 0));
    home.put("longer", b"123");
    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(home.on_disk("newer")).unwrap();
    file.set_modified(hour_ago).unwrap();
    home.how().how.drops = true;
    assert_eq!(files.read(longer, 0, 2), Err(libc::ESTALE));
    assert_eq!(files.read(newer, 0, 2), Err(libc::ESTALE));
    assert_eq!(files.read(same, 0, 2), Ok(b"12".to_vec()));
}

#[test]
fn what_was_not_saved_before_the_connection_was_lost_is_not_called_saved() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"");
    let written = open_file(&mut files, "f", libc::O_WRONLY);
    files.write(written, 0, b"ab").unwrap();
    files.sync(written).unwrap();
    home.how().how.drops = true;
    assert_eq!(files.sync(written), Ok(()), "it was saved before");
    files.write(written, 2, b"cd").unwrap();
    home.how().how.drops = true;
    files.write(written, 4, b"ef").unwrap();
    assert_eq!(files.sync(written), Err(libc::EIO));
    assert_eq!(files.sync(written), Ok(()), "it is told once");
    assert_eq!(home.data("f"), b"abcdef");
}

#[test]
fn a_disk_that_is_full_is_called_that() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.put("f", b"");
    let written = open_file(&mut files, "f", libc::O_WRONLY);
    home.how().how.refuses = Some((kind::WRITE, status::FAILURE));
    // The server has 50 blocks of 512 bytes.
    assert_eq!(files.write(written, 0, &pattern(25_601)), Err(libc::ENOSPC));
    assert_eq!(files.write(written, 0, &pattern(25_600)), Err(libc::EIO));
}

#[test]
fn a_folder_is_not_moved_into_itself() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    fs::create_dir_all(home.on_disk("d/e")).unwrap();
    let folder = node(&mut files, "d");
    let inner = files.look_up(DANA, folder, name("e")).unwrap().ino;
    home.asked();
    let moved = files.rename(DANA, (ROOT, name("d")), (inner, name("f")), true);
    assert_eq!(moved, Err(libc::EINVAL));
    assert!(home.asked().is_empty(), "the server is not asked");
}

#[test]
fn what_may_not_be_done_twice_is_not_sent_twice() {
    let home = Home::new(How::default());
    let mut files = home.folder();
    home.how().how.drops = true;
    let made = files.make(DANA, ROOT, name("d"), Made::Folder, 0o700);
    assert_eq!(made, Err(libc::ENOTCONN));
    assert!(home.on_disk("d").is_dir());
    // After a while without an answer, a look finds out first.
    files.stale_after = Duration::ZERO;
    home.how().how.drops = true;
    assert!(files.make(DANA, ROOT, name("e"), Made::Folder, 0o700).is_ok());
    home.how().how.drops = true;
    assert_eq!(files.remove(DANA, ROOT, name("e"), true), Ok(()));
}

#[test]
fn a_server_of_another_version_is_not_spoken_to() {
    let home = Home::new(How { version: Some(2), ..How::default() });
    let stream = home.way().connect(soon()).unwrap();
    assert_eq!(Client::new(stream, soon()).err(), Some(libc::EPROTONOSUPPORT));
}

#[test]
fn an_answer_cut_short_or_with_too_many_names_is_bad() {
    let names = names_packet(1, &[(b"a".to_vec(), Attrs { size: Some(1), ..Attrs::default() })]);
    let whole = &names[4..];
    assert!(Reply::read(whole).is_ok());
    for length in 0..whole.len() {
        assert_eq!(Reply::read(&whole[..length]), Err(Bad), "{length}");
    }
    let many = Writer::new(kind::NAME).u32(1).u32(u32::MAX).finish();
    assert_eq!(Reply::read(&many[4..]), Err(Bad));
    let handle = Writer::new(kind::HANDLE).u32(1).string(&[0; 257]).finish();
    assert_eq!(Reply::read(&handle[4..]), Err(Bad));
    // Extended attributes are passed over, as far as they are there.
    let attrs = Writer::new(kind::ATTRS).u32(1).u32(0x8000_0000).u32(u32::MAX).finish();
    assert_eq!(Reply::read(&attrs[4..]), Err(Bad));
    let attrs = Writer::new(kind::ATTRS).u32(1).u32(0x8000_0000).u32(1).string(b"k").string(b"v");
    assert_eq!(Reply::read(&attrs.finish()[4..]), Ok((1, Reply::Attrs(Attrs::default()))));
    assert_eq!(Extensions::read(&[kind::VERSION, 0, 0, 0, 3, 0]), Err(Bad));
    assert_eq!(Statvfs::read(&[0; 87]), Err(Bad));
    assert_eq!(Limits::read(&[0; 23]), Err(Bad));
}
