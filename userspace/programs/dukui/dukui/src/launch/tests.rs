// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use dukui_platform::Claim;
use file_work::apps::Sender;
use sysapi::net::FDS_MAX;

use super::single::{self, HandedOver, Joined, Service, Serving, Whose};
use super::{Request, is_for_client, line_of, opened};
use crate::file::service::stand_in::StandIn;
use crate::opened::Opened;
use crate::{FileRef, Origin};

const APP: &str = "org.example.notes";
const PATIENCE: Duration = Duration::from_secs(20);

/// A folder of the test's own, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("dukui-launch-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn file(&self, name: &str, holds: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, holds).unwrap();
        path
    }

    /// Joins the app as a launch with `request` does.
    fn join(&self, request: &Request) -> Joined {
        single::join(&self.0, APP, request, &Service::Brought, PATIENCE).unwrap()
    }

    /// The app, as its first launch.
    fn app(&self) -> Serving {
        match self.join(&Request::default()) {
            Joined::App(serving) => serving,
            Joined::HandedOver => panic!("another process is the app"),
        }
    }

    /// Joins the app from another thread, as another process does.
    fn launch(&self, request: Request) -> thread::JoinHandle<std::io::Result<Joined>> {
        let folder = self.0.clone();
        thread::spawn(move || single::join(&folder, APP, &request, &Service::Brought, PATIENCE))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The next request that comes to the app.
fn next(app: &Serving) -> HandedOver {
    let until = Instant::now() + PATIENCE;
    loop {
        if let Some(handed) = app.take().into_iter().next() {
            return handed;
        }
        assert!(Instant::now() < until, "no request came");
        thread::sleep(Duration::from_millis(5));
    }
}

fn read(arguments: &[&str]) -> (Vec<PathBuf>, Vec<String>) {
    let opened = opened(arguments.iter().map(OsString::from));
    let files = opened.files().iter().map(FileRef::path).collect();
    (files, opened.links().iter().map(ToString::to_string).collect())
}

#[test]
fn a_command_line_names_files_and_links_and_leaves_the_app_its_own_arguments() {
    let folder = Folder::new();
    let plans = folder.file("Plans 1.txt", "one");
    let plans_text = plans.to_str().unwrap();
    let as_link = format!("file://{}", plans_text.replace(' ', "%20"));
    let (files, links) =
        read(&["--verbose", plans_text, "notes://today/", &as_link, "-", "--", "-odd.txt"]);
    let here = std::env::current_dir().unwrap();
    assert_eq!(files, [plans.clone(), plans, here.join("-odd.txt")]);
    assert_eq!(links, ["notes://today/"]);
    // A file is what it is, whatever its name reads as.
    let odd = folder.0.join("notes:");
    fs::create_dir_all(odd.join("today")).unwrap();
    let odd = odd.join("today");
    assert_eq!(read(&[odd.to_str().unwrap()]), (vec![odd], Vec::new()));
}

#[test]
fn a_second_launch_hands_over_its_request_and_the_files_it_could_read() {
    let folder = Folder::new();
    let app = folder.app();
    let plans = folder.file("Plans.txt", "one");
    let request = Request {
        opened: opened(
            [plans.clone().into(), folder.0.join("New\n.txt").into(), "notes://today/".into()]
                .into_iter(),
        ),
        token: Some("a1".into()),
        line: Some(12),
        ..Request::default()
    };
    let launch = folder.launch(request.clone());
    let handed = next(&app);
    assert_eq!(handed.request, request);
    // What the launch had open is read whatever became of its path.
    fs::remove_file(&plans).unwrap();
    assert_eq!(handed.request.opened.files()[0].read_blocking().unwrap(), b"one");
    assert!(!launch.is_finished(), "the launch waits until the app took its request");
    handed.taken();
    assert!(matches!(launch.join().unwrap().unwrap(), Joined::HandedOver));
}

#[test]
fn a_file_that_docd_serves_is_opened_by_the_app_in_its_own_documents() {
    let folder = Folder::new();
    let app = folder.app();
    let docd = StandIn::new(true);
    let ticket = docd.service.ticket(&[FileRef::at(docd.file("a.txt", b"one"))], true).unwrap();
    let mut files = docd.service.take(ticket, true).unwrap();
    assert_eq!(files[0].read_blocking().unwrap(), b"one");
    // Each run has a tree of its own, so that the same path is another file
    // there, and what this one has open ends with it.
    let served = files[0].path();
    fs::remove_file(&served).unwrap();
    fs::write(&served, "the app's").unwrap();
    files.push(FileRef::chosen(folder.file("own.txt", "own")));
    let opened = Opened { files, ..Opened::default() };
    let launch = folder.launch(Request { opened, ..Request::default() });
    let handed = next(&app);
    let read = handed.request.opened.files().iter().map(|file| file.read_blocking().unwrap());
    assert_eq!(read.collect::<Vec<_>>(), [&b"the app's"[..], b"own"]);
    handed.taken();
    launch.join().unwrap().unwrap();
}

#[test]
fn a_launch_for_a_client_is_handed_over_as_one() {
    assert!(is_for_client(Some("client".as_ref())));
    for not in [None, Some("".as_ref()), Some("person".as_ref())] {
        assert!(!is_for_client(not), "{not:?}");
    }
    let folder = Folder::new();
    let app = folder.app();
    for quiet in [true, false] {
        let launch = folder.launch(Request { quiet, ..Request::default() });
        assert_eq!(next(&app).taken().quiet, quiet);
        launch.join().unwrap().unwrap();
    }
}

#[test]
fn more_files_than_a_message_takes_all_come() {
    let folder = Folder::new();
    let app = folder.app();
    let paths: Vec<PathBuf> = (0..FDS_MAX + 2).map(|n| folder.file(&format!("{n}"), "x")).collect();
    let files = paths.iter().map(|path| FileRef::chosen(path.clone())).collect();
    let opened = Opened { files, ..Opened::default() };
    let launch = folder.launch(Request { opened, ..Request::default() });
    let handed = next(&app);
    let came: Vec<PathBuf> = handed.request.opened.files().iter().map(FileRef::path).collect();
    assert_eq!(came, paths);
    handed.taken();
    launch.join().unwrap().unwrap();
}

#[test]
fn a_launch_while_the_app_quits_is_the_app_once_it_has_ended() {
    let folder = Folder::new();
    let app = folder.app();
    let launch = folder.launch(Request::default());
    // The app quits with the request read and not taken.
    let handed = next(&app);
    drop(app);
    drop(handed);
    let Joined::App(app) = launch.join().unwrap().unwrap() else { panic!("no one took it") };
    // It serves the launches after it, as any.
    let launch = folder.launch(Request::default());
    next(&app).taken();
    assert!(matches!(launch.join().unwrap().unwrap(), Joined::HandedOver));
}

#[test]
fn a_launch_gives_up_on_an_app_that_does_not_answer() {
    let folder = Folder::new();
    let _app = folder.app();
    let given_up = single::join(
        &folder.0,
        APP,
        &Request::default(),
        &Service::Brought,
        Duration::from_millis(100),
    )
    .unwrap_err();
    // Which of the two waits ended it, only the wait knows.
    assert_eq!(given_up.kind(), ErrorKind::TimedOut);
}

#[test]
fn an_app_that_ended_without_tidying_up_is_no_hindrance() {
    let folder = Folder::new();
    fs::write(folder.0.join(format!("{APP}.sock")), "").unwrap();
    fs::write(folder.0.join(format!("{APP}.lock")), "").unwrap();
    let app = folder.app();
    drop(app);
    assert!(!folder.0.join(format!("{APP}.sock")).exists());
}

#[test]
fn two_apps_know_nothing_of_each_other() {
    let folder = Folder::new();
    let _notes = folder.app();
    let other = single::join(
        &folder.0,
        "org.example.mail",
        &Request::default(),
        &Service::Brought,
        Duration::ZERO,
    )
    .unwrap();
    assert!(matches!(other, Joined::App(_)));
}

/// What the app answers to `bytes`, sent as a request.
fn answered(folder: &Path, bytes: &[u8]) -> Vec<u8> {
    let mut stream = UnixStream::connect(folder.join(format!("{APP}.sock"))).unwrap();
    // The app may have hung up on what it read so far.
    let _ = stream.write_all(bytes);
    let _ = stream.shutdown(Shutdown::Write);
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    answer
}

#[test]
fn what_is_no_whole_request_is_not_taken() {
    let folder = Folder::new();
    let app = folder.app();
    let part: [&[u8]; 7] = [
        b"",
        b"dukui launch 1\0",
        b"dukui launch 1\0F/a",
        b"dukui launch 2\0end\0",
        // A file that is to come with a descriptor and does not.
        b"dukui launch 1\0H/a\0end\0",
        b"dukui launch 1\0Lnowhere\0end\0",
        b"dukui launch 1\0\0end\0",
    ];
    for bytes in part {
        assert_eq!(answered(&folder.0, bytes), b"", "{bytes:?}");
    }
    assert!(app.take().is_empty());
    // And the app serves on.
    let launch = folder.launch(Request::default());
    next(&app).taken();
    launch.join().unwrap().unwrap();
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "a name on Dukovo is text")]
fn a_name_that_is_no_text_is_handed_over_as_it_is() {
    let folder = Folder::new();
    let app = folder.app();
    let name = folder.0.join(OsString::from_vec(b"\xff.txt".to_vec()));
    fs::write(&name, "odd").unwrap();
    let opened = Opened { files: vec![FileRef::chosen(name.clone())], ..Opened::default() };
    let launch = folder.launch(Request { opened, ..Request::default() });
    let handed = next(&app);
    assert_eq!(handed.request.opened.files()[0].path(), name);
    handed.taken();
    launch.join().unwrap().unwrap();
}

#[test]
fn the_app_s_user_launches_it_and_the_system_alone_brings_the_service() {
    assert_eq!(single::who(1000, 1000), Some(Whose::Launch));
    assert_eq!(single::who(0, 1000), Some(Whose::Service));
    assert_eq!(single::who(1001, 1000), None);
    // A program that root runs is launched by root, and has no service.
    assert_eq!(single::who(0, 0), Some(Whose::Launch));
}

/// What the app that is knocked at has for the service, and what bundled
/// heard of it, which answers `line`.
fn fetched(line: &str) -> (std::io::Result<UnixStream>, String) {
    let folder = Folder::new();
    let socket = folder.0.join("bundled");
    let listener = UnixListener::bind(&socket).unwrap();
    let line = line.to_owned();
    let bundled = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut heard = String::new();
        BufReader::new(&stream).read_line(&mut heard).unwrap();
        stream.write_all(line.as_bytes()).unwrap();
        heard
    });
    let (knock, _root) = UnixStream::pair().unwrap();
    let comes = Service::Fetched(socket).comes(knock, APP);
    (comes, bundled.join().unwrap())
}

#[test]
fn a_program_of_the_system_makes_the_service_s_connection_when_root_knocks() {
    let (service, heard) = fetched("ok org.example.notes takes calls\nhello");
    assert_eq!(heard, "takes-calls\torg.example.notes\n");
    // Nothing of what the service says at once is lost.
    let mut said = String::new();
    let service = service.unwrap();
    service.set_nonblocking(false).unwrap();
    (&service).read_to_string(&mut said).unwrap();
    assert_eq!(said, "hello");

    for (refusal, kind) in [
        ("error Notes was not opened from the desktop\n", ErrorKind::PermissionDenied),
        ("", ErrorKind::UnexpectedEof),
        ("ok without an end", ErrorKind::UnexpectedEof),
    ] {
        assert_eq!(fetched(refusal).0.unwrap_err().kind(), kind, "{refusal:?}");
    }
}

#[test]
fn an_app_in_a_bundle_has_the_connection_that_root_makes() {
    let (service, mut root) = UnixStream::pair().unwrap();
    let mut service = Service::Brought.comes(service, APP).unwrap();
    root.write_all(b"hello").unwrap();
    drop(root);
    let mut said = String::new();
    service.read_to_string(&mut said).unwrap();
    assert_eq!(said, "hello");
}

#[test]
fn a_folder_that_others_write_in_is_refused() {
    let folder = Folder::new();
    let ours = folder.0.join("dukui");
    single::own_folder(&ours).unwrap();
    single::own_folder(&ours).unwrap();
    fs::set_permissions(&ours, fs::Permissions::from_mode(0o777)).unwrap();
    let refused = single::own_folder(&ours).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
    let link = folder.0.join("link");
    std::os::unix::fs::symlink(&folder.0, &link).unwrap();
    assert!(single::own_folder(&link).is_err());
}

#[test]
fn a_line_is_a_number_after_its_word_and_no_file() {
    let read = |arguments: &[&str]| {
        let mut arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
        let line = line_of(&mut arguments);
        (line, arguments.join(" ".as_ref()).into_string().unwrap())
    };
    assert_eq!(read(&["--line", "12", "a.txt"]), (Some(12), "a.txt".into()));
    assert_eq!(read(&["a.txt", "--line", "12"]), (Some(12), "a.txt".into()));
    assert_eq!(read(&["--line", "x", "a.txt"]), (None, "a.txt".into()));
    assert_eq!(read(&["--", "--line", "12"]), (None, "-- --line 12".into()));
    assert_eq!(read(&["--line"]), (None, String::new()));
}

#[test]
fn a_launch_that_waits_ends_with_the_windows_it_opened() {
    let folder = Folder::new();
    let app = folder.app();
    let request = Request { waits: true, ..Request::default() };
    let path = folder.0.clone();
    let launch = thread::spawn(move || {
        single::join_and_wait(&path, APP, &request, PATIENCE, || panic!("the app runs"))
    });
    let handed = next(&app);
    assert!(handed.request.waits);
    let waiting = handed.taken_and_waits();
    thread::sleep(Duration::from_millis(50));
    assert!(!launch.is_finished());
    drop(waiting);
    launch.join().unwrap().unwrap();
}

#[test]
fn a_launch_that_waits_starts_the_app_where_it_does_not_run() {
    let folder = Folder::new();
    let request = Request { waits: true, ..Request::default() };
    let (path, started) = (folder.0.clone(), Arc::new(AtomicU32::new(0)));
    let starts = Arc::clone(&started);
    let launch = thread::spawn(move || {
        single::join_and_wait(&path, APP, &request, PATIENCE, || {
            starts.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
    });
    while started.load(Ordering::Relaxed) == 0 {
        thread::sleep(Duration::from_millis(5));
    }
    let app = folder.app();
    drop(next(&app).taken_and_waits());
    launch.join().unwrap().unwrap();
}

#[test]
fn a_link_that_no_app_is_given_is_neither_a_link_nor_a_file() {
    let long = format!("mailto:{}", "a".repeat(1 << 20));
    let refused = ["javascript://a/%0Aalert(1)", "https://example.org/\u{202e}", long.as_str()];
    assert_eq!(read(&refused), (Vec::new(), Vec::new()));
}

#[test]
fn a_link_is_the_persons_only_where_a_press_of_theirs_led_to_it() {
    let sent = |app: Option<&str>, client: Option<&str>, pressed| {
        let sender = Sender { app: app.map(Into::into), client: client.map(Into::into), pressed };
        let request = Request { token: Some("a1".into()), ..Request::default() };
        let request = request.sent_by(Some(sender));
        let claim = request.claim();
        (request.by, request.opened.sender, claim)
    };
    let mail = || Some("org.example.mail".to_owned());
    let token = || Some(Claim::Token("a1".into()));
    let nobody = || Some(Claim::Nobody);
    assert_eq!(sent(mail().as_deref(), None, true), (Origin::Person, mail(), token()));
    assert_eq!(sent(mail().as_deref(), None, false), (Origin::App, mail(), nobody()));
    assert_eq!(sent(None, None, false), (Origin::App, None, nobody()));
    let client = Origin::client("Terminal");
    assert_eq!(sent(mail().as_deref(), Some("Terminal"), false), (client, mail(), nobody()));
}

#[test]
fn a_link_whose_sender_docd_does_not_know_is_not_the_persons() {
    let request = Request { sent: Some("made up".into()), ..Request::default() };
    let told = request.told();
    assert_eq!((told.by, told.opened.sender, told.sent), (Origin::App, None, None));
    // One that came with no number was started by a program of the person's.
    assert_eq!(Request::default().told().by, Origin::Person);
}

#[test]
fn a_second_launch_with_a_link_says_that_another_sent_it() {
    let folder = Folder::new();
    let app = folder.app();
    let opened = opened(["notes://today/".into()].into_iter());
    let launch = folder.launch(Request { opened, sent: Some("0f".into()), ..Request::default() });
    let handed = next(&app);
    assert_eq!(handed.request.by, Origin::App, "the app that runs asks docd, which knows of none");
    handed.taken();
    launch.join().unwrap().unwrap();
}
