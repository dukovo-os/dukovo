// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Texts of apps, one of them hostile, over real files, and an authd(8) that
//! is played: it writes without a question, or says what it is told to.

use std::io::Write as _;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use accounts::request::{Answer, Request};
use file_work::allow::Asked;
use file_work::lines;
use file_work::places::Keeper;
use file_work::write::NotWritten;
use sysapi::net;
use sysapi::poll::{PollFd, poll};

use super::*;

/// What the played authd does next.
enum Plays {
    /// The administrator says yes: it writes.
    Yes,
    /// They do, and the file is not written.
    Fails(NotWritten),
    No(Refused),
    /// It asks, and nobody answers before docd goes away.
    Waits,
}

/// A question that authd was asked, with the text beside it.
struct Question {
    program: u32,
    write: Write,
    text: Vec<u8>,
}

struct World {
    folder: PathBuf,
    saves: Saves,
    plays: Sender<Plays>,
    questions: Receiver<Question>,
}

fn play(socket: &UnixListener, plays: &Receiver<Plays>, questions: &Sender<Question>) {
    for stream in socket.incoming() {
        let mut stream = stream.unwrap();
        let (mut bytes, mut given) = (vec![0; 64 << 10], Vec::new());
        let len = net::receive_with_fds(&stream, &mut bytes, &mut given, 3).unwrap();
        let Ok(Request::Files { ref asked, .. }) = Request::decode(&bytes[..len]) else { panic!() };
        let Asked::Write { program, write } = serde_json::from_str(asked).unwrap() else {
            panic!("{asked}")
        };
        let mut given = given.into_iter().map(File::from);
        let (sent, mut says) = (given.next().unwrap(), given.next().unwrap());
        assert!(is_sealed(sent.as_fd()));
        let text = read(&System, &sent, sent.metadata().unwrap().len()).unwrap();
        let path = write.path.clone();
        questions.send(Question { program, write: *write, text: text.clone() }).unwrap();
        let wrote = match plays.recv().unwrap() {
            Plays::Yes => {
                // As file-job does: a new file takes the old one's name.
                fs::write(format!("{path}.new"), text).unwrap();
                fs::rename(format!("{path}.new"), &path).unwrap();
                Wrote::Done(facts(&path, "").unwrap().unwrap().seen)
            }
            Plays::Fails(why) => Wrote::Not(why),
            Plays::No(why) => {
                stream.write_all(Answer::Refused(why.write()).encode().as_bytes()).unwrap();
                continue;
            }
            Plays::Waits => {
                // Nothing is awaited of the line but its end.
                let mut line = [PollFd::new(stream.as_fd(), 0)];
                poll(&mut line, None).unwrap();
                continue;
            }
        };
        stream.write_all(b"ok\n").unwrap();
        lines::write(&mut says, &wrote).unwrap();
    }
}

impl World {
    fn new(name: &str) -> World {
        let folder = std::env::temp_dir().join(format!("saving-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let socket = UnixListener::bind(folder.join("authd")).unwrap();
        let ((plays, played), (asks, questions)) = (channel(), channel());
        thread::spawn(move || play(&socket, &played, &asks));
        let saves = Saves::new(Authd::at(&folder.join("authd")), "/users/dana");
        World { folder, saves, plays, questions }
    }

    fn path(&self, name: &str) -> String {
        self.folder.join(name).to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, text: &str) -> String {
        fs::write(self.path(name), text).unwrap();
        self.path(name)
    }

    /// Has `app` save `text` over the file `name`, which held `was`.
    fn save(&self, app: &Saver, name: &str, was: &str, text: &str) -> Result<u64, NoSave> {
        self.saves.save(app, &self.path(name), &hash(was.as_bytes()), &sealed(text), &|| true)
    }

    fn is_asked(&self) -> bool {
        self.questions.try_recv().is_ok()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn sealed(text: &str) -> File {
    MemoryFile::sealed_with([text.as_bytes()]).unwrap().into()
}

fn app(id: &str) -> Saver {
    Saver { key: Some(AppKey { id: id.into(), key: "0a".into() }), run: 71 }
}

#[test]
fn a_text_takes_the_files_place_and_the_old_one_comes_back() {
    let world = World::new("back");
    let (path, editor) = (world.write("a.toml", "one\n"), app("org.edit"));
    world.plays.send(Plays::Yes).unwrap();
    let act = world.save(&editor, "a.toml", "one\n", "two\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two\n");
    let asked = world.questions.recv().unwrap();
    assert_eq!((asked.program, asked.text.as_slice()), (71, &b"two\n"[..]));
    assert_eq!((&asked.write.path, asked.write.seen.size), (&path, 4));
    assert_eq!((asked.write.hash, asked.write.back), (hash(b"one\n"), false));

    // An administrator is asked for the way back too, and it can be taken
    // back as well.
    assert_eq!(world.saves.place(&editor, act), Some(path.clone()));
    world.plays.send(Plays::Yes).unwrap();
    let back = world.saves.back(&editor, act, &|| true).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one\n");
    assert!(world.questions.recv().unwrap().write.back);
    assert_eq!(world.saves.back(&editor, act, &|| true), Err(NoSave::Changed), "it is back");
    world.plays.send(Plays::Yes).unwrap();
    world.saves.back(&editor, back, &|| true).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two\n");
}

#[test]
fn nobody_is_asked_about_a_file_that_the_app_did_not_read_as_it_is() {
    let world = World::new("changed");
    let path = world.write("a.toml", "one\n");
    assert_eq!(world.save(&app("org.edit"), "a.toml", "0\n", "two\n"), Err(NoSave::Changed));
    assert!(!world.is_asked());
    assert_eq!(fs::read(path).unwrap(), b"one\n");
}

#[test]
fn the_way_back_ends_where_somebody_else_wrote() {
    let world = World::new("other");
    let (path, editor) = (world.write("a.toml", "one\n"), app("org.edit"));
    world.plays.send(Plays::Yes).unwrap();
    let act = world.save(&editor, "a.toml", "one\n", "two\n").unwrap();
    world.write("a.toml", "somebody's\n");
    assert_eq!(world.saves.back(&editor, act, &|| true), Err(NoSave::Changed));
    assert_eq!(fs::read(&path).unwrap(), b"somebody's\n");
    assert_eq!(world.saves.place(&app("org.other"), act), None, "it is no other app's");
    assert_eq!(world.saves.back(&app("org.other"), act, &|| true), Err(NoSave::Changed));
    // A no leaves the way open.
    world.write("a.toml", "two\n");
    world.plays.send(Plays::No(Refused::Canceled)).unwrap();
    assert_eq!(world.saves.back(&editor, act, &|| true), Err(NoSave::Canceled));
    world.plays.send(Plays::Yes).unwrap();
    assert!(world.saves.back(&editor, act, &|| true).is_ok());
}

#[test]
fn a_thousand_requests_open_one_question() {
    let world = World::new("thousand");
    let (path, saves) = (world.write("a.toml", "one\n"), world.saves.clone());
    let first = thread::scope(|scope| {
        let first = scope.spawn(|| {
            saves.save(&app("org.bad"), &path, &hash(b"one\n"), &sealed("bad\n"), &|| true)
        });
        world.questions.recv().unwrap();
        for number in 0..1000 {
            let other = app(if number % 2 == 0 { "org.bad" } else { "org.worse" });
            assert_eq!(world.save(&other, "a.toml", "one\n", "bad\n"), Err(NoSave::Busy));
        }
        world.plays.send(Plays::No(Refused::Canceled)).unwrap();
        first.join().unwrap()
    });
    assert_eq!(first, Err(NoSave::Canceled));
    assert!(!world.is_asked());
}

#[test]
fn an_app_whose_questions_are_closed_again_and_again_asks_no_more() {
    let world = World::new("closed");
    world.write("a.toml", "one\n");
    let (bad, good) = (app("org.bad"), app("org.good"));
    let refused = |app: &Saver| {
        world.plays.send(Plays::No(Refused::Canceled)).unwrap();
        assert_eq!(world.save(app, "a.toml", "one\n", "bad\n"), Err(NoSave::Canceled));
        assert!(world.is_asked());
    };
    (0..CLOSED_MAX).for_each(|_| refused(&bad));
    assert_eq!(world.save(&bad, "a.toml", "one\n", "bad\n"), Err(NoSave::Busy));
    assert!(!world.is_asked());
    // Another app is not held to it, and a save is a new beginning.
    (1..CLOSED_MAX).for_each(|_| refused(&good));
    world.plays.send(Plays::Yes).unwrap();
    world.save(&good, "a.toml", "one\n", "one\n").unwrap();
    assert!(world.is_asked());
    (1..CLOSED_MAX).for_each(|_| refused(&good));
    let later = Instant::now() + CLOSED_WITHIN;
    assert!(world.saves.turn(&bad.key, later).is_ok(), "it is over");
}

#[test]
fn programs_outside_a_sandbox_count_as_one_and_apps_apart_from_them() {
    let world = World::new("outside");
    world.write("a.toml", "one\n");
    let of = |run: u32| Saver::of(&Who::Person(run)).unwrap();
    for run in 1..=u32::try_from(CLOSED_MAX).unwrap() {
        world.plays.send(Plays::No(Refused::Canceled)).unwrap();
        assert_eq!(world.save(&of(run), "a.toml", "one\n", "two\n"), Err(NoSave::Canceled));
        assert_eq!(world.questions.recv().unwrap().program, run, "whose screen the prompt is at");
    }
    assert_eq!(world.save(&of(99), "a.toml", "one\n", "two\n"), Err(NoSave::Busy));
    world.plays.send(Plays::Yes).unwrap();
    let act = world.save(&app("org.edit"), "a.toml", "one\n", "two\n").unwrap();
    assert_eq!(world.saves.place(&of(1), act), None, "what an app saved is the app's");
    assert_eq!(Saver::of(&Who::Unknown), None);
}

#[test]
fn a_question_goes_with_the_app_which_cannot_have_one_come_and_go_without_an_end() {
    let world = World::new("gone");
    let path = world.write("a.toml", "one\n");
    let (editor, saves) = (app("org.edit"), world.saves.clone());
    let waits = AtomicBool::new(true);
    for _ in 0..CLOSED_MAX {
        waits.store(true, Ordering::Relaxed);
        world.plays.send(Plays::Waits).unwrap();
        let saved = thread::scope(|scope| {
            let saved = scope.spawn(|| {
                let is_heard = || waits.load(Ordering::Relaxed);
                saves.save(&editor, &path, &hash(b"one\n"), &sealed("two\n"), &is_heard)
            });
            world.questions.recv().unwrap();
            waits.store(false, Ordering::Relaxed);
            saved.join().unwrap()
        });
        assert_eq!(saved, Err(NoSave::Canceled));
    }
    assert_eq!(world.save(&editor, "a.toml", "one\n", "two\n"), Err(NoSave::Busy));
    assert!(!world.is_asked());
    assert_eq!(fs::read(path).unwrap(), b"one\n");
}

#[test]
fn a_text_that_the_app_changes_after_it_sent_it_is_the_one_it_sent() {
    let world = World::new("mapped");
    let path = world.write("a.toml", "one\n");
    let mut made = MemoryFile::new().unwrap();
    made.set_len(5).unwrap();
    // The app keeps the one mapping that its seals leave it to write.
    let (mut mapping, sent) = made.seal_and_give(5).unwrap();
    mapping.bytes_mut().copy_from_slice(b"good\n");
    let sent = File::from(sent);
    thread::scope(|scope| {
        let saved = scope
            .spawn(|| world.saves.save(&app("org.bad"), &path, &hash(b"one\n"), &sent, &|| true));
        assert_eq!(world.questions.recv().unwrap().text, b"good\n");
        mapping.bytes_mut().copy_from_slice(b"evil\n");
        world.plays.send(Plays::Yes).unwrap();
        saved.join().unwrap().unwrap();
    });
    assert_eq!(fs::read(path).unwrap(), b"good\n");
}

#[test]
fn a_text_comes_in_a_sealed_memory_file_that_is_not_too_long() {
    let world = World::new("sent");
    let path = world.write("a.toml", "one\n");
    let save =
        |text: File| world.saves.save(&app("org.bad"), &path, &hash(b"one\n"), &text, &|| true);
    let failed = save(File::open(&path).unwrap());
    assert!(matches!(failed, Err(NoSave::Failed(Why::Other(_)))), "{failed:?}");
    let mut large = MemoryFile::new().unwrap();
    large.set_len(TEXT_MAX + 1).unwrap();
    let (_mapping, large) = large.seal_and_give(1).unwrap();
    assert_eq!(save(large.into()), Err(NoSave::Never(Never::TooLarge)));
    let (reads, _writes) = io::pipe().unwrap();
    assert!(save(File::from(std::os::fd::OwnedFd::from(reads))).is_err());
    assert!(!world.is_asked());
}

#[test]
fn only_a_regular_file_of_one_name_is_written_and_a_link_says_where_it_leads() {
    let world = World::new("never");
    world.write("real", "one\n");
    world.write("large", "");
    File::options().write(true).open(world.path("large")).unwrap().set_len(TEXT_MAX + 1).unwrap();
    world.write("runs", "one\n");
    fs::set_permissions(world.path("runs"), fs::Permissions::from_mode(0o4755)).unwrap();
    symlink("/system/settings/shadow", world.path("link")).unwrap();
    fs::create_dir(world.path("folder")).unwrap();
    fs::hard_link(world.path("real"), world.path("second")).unwrap();
    let save = |place: &str| {
        let saved =
            world.saves.save(&app("org.bad"), place, &hash(b""), &sealed("two\n"), &|| true);
        saved.unwrap_err()
    };
    for (name, never) in [
        ("link", Never::Link("/system/settings/shadow".into())),
        ("folder", Never::Special),
        ("authd", Never::Special),
        ("runs", Never::Special),
        ("real", Never::Names),
        ("large", Never::TooLarge),
    ] {
        assert_eq!(save(&world.path(name)), NoSave::Never(never), "{name}");
    }
    let kept = Never::Kept(Keeper::System);
    assert_eq!(save("/system/commands/service"), NoSave::Never(kept));
    assert_eq!(save(&world.path("none")), NoSave::Failed(Why::Missing));
    symlink(&world.folder, world.path("around")).unwrap();
    let beyond = save(&world.path("around/real"));
    assert!(matches!(beyond, NoSave::Failed(_)), "no link on the way is followed: {beyond:?}");
    assert!(!world.is_asked());
}

#[test]
fn an_app_hears_why_nothing_was_written() {
    let world = World::new("why");
    world.write("a.toml", "one\n");
    let kept = Refused::Kept { path: "/a".into(), keeper: Keeper::App };
    for (plays, why) in [
        (Plays::No(Refused::NotAdministrator), NoSave::NotAdministrator),
        (Plays::No(Refused::NoScreen), NoSave::NoScreen),
        (Plays::No(Refused::Busy), NoSave::Busy),
        (Plays::No(Refused::Changed), NoSave::Changed),
        (Plays::No(kept), NoSave::Never(Never::Kept(Keeper::App))),
        (Plays::Fails(NotWritten::Full), NoSave::Full),
        (Plays::Fails(NotWritten::NotKept), NoSave::NotKept),
        (Plays::Fails(NotWritten::Changed), NoSave::Changed),
        (Plays::Fails(NotWritten::Failed(Why::DriveGone)), NoSave::Failed(Why::DriveGone)),
    ] {
        world.plays.send(plays).unwrap();
        assert_eq!(world.save(&app("org.edit"), "a.toml", "one\n", "two\n"), Err(why));
    }
    let nobody = Saves::new(Authd::at(&world.folder.join("none")), "/users/dana");
    let was = hash(b"one\n");
    let saved =
        nobody.save(&app("org.edit"), &world.path("a.toml"), &was, &sealed("two\n"), &|| true);
    assert!(matches!(saved, Err(NoSave::Failed(_))), "{saved:?}");
}

#[test]
fn so_many_saves_can_be_taken_back_and_no_more() {
    let world = World::new("many");
    let editor = app("org.edit");
    let done = |act: u64, size: usize| Done {
        act,
        key: editor.key.clone(),
        place: "/a".into(),
        hash: [0; 32],
        old: vec![0; size],
    };
    let kept = || world.saves.state().done.iter().map(|done| done.act).collect::<Vec<_>>();
    (1..=25).for_each(|act| world.saves.keep(done(act, 0)));
    assert_eq!(kept(), (6..=25).collect::<Vec<_>>());
    let largest = usize::try_from(TEXT_MAX).unwrap();
    (26..=30).for_each(|act| world.saves.keep(done(act, largest)));
    assert_eq!(kept(), [28, 29, 30]);
}

#[test]
fn a_file_is_saved_freely_with_a_yes_or_never() {
    let world = World::new("cases");
    let facts = || facts(&world.write("a.toml", "one\n"), "");
    let missing = || Err(io::ErrorKind::NotFound.into());
    let never = || Ok(Err(Never::Names));
    assert_eq!(case(facts(), || true, || panic!("why look")), Saving::Freely);
    assert_eq!(case(facts(), || false, || true), Saving::AsAdministrator);
    assert_eq!(case(facts(), || false, || false), Saving::NotAdministrator);
    assert_eq!(case(never(), || true, || true), Saving::Freely, "their own rights do");
    assert_eq!(case(never(), || false, || true), Saving::Never(Never::Names));
    assert_eq!(case(missing(), || false, || true), Saving::Freely);
    assert_eq!(world.saves.saving(&world.path("a.toml")), Saving::Freely, "it is ours");
}
