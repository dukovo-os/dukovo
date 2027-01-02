// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use file_work::apps::{Ask, Choose, How, NotInPlace, Offer, Offered, Refused};
use file_work::versions::Kept;
use file_work::write::{Never, NoSave, Saving};
use tokio::time::timeout;

use super::follows::Followed;
use super::stand_in::StandIn;
use super::{NotDone, Open, Service};
use crate::file::administrator::hash;
use crate::file::tests::Folder;
use crate::file::{
    DIRECT_FROM, FileErrorKind, FileRef, FileSaving, FileToken, NeverSaved, NotSaved,
};
use crate::{Reason, Text};

fn choose() -> Choose {
    Choose { how: How::One, kinds: Vec::new(), title: None, window: "w".to_owned(), folder: None }
}

#[test]
fn a_ticket_hands_files_over_once_to_be_read_or_changed() {
    let docd = StandIn::new(true);
    let file = docd.file("notes.txt", b"notes");
    let ticket = |change| docd.service.ticket(&[FileRef::at(&file)], change).expect("a ticket");
    // The app that copies is not in the sandbox that this one is in.
    let outside = StandIn::new(false);
    assert!(outside.service.ticket(&[FileRef::at(&file)], false).is_ok());
    let offered = Offered::At(file.to_str().unwrap().to_owned());
    assert_eq!(outside.asked(), [Ask::Offer(Offer { files: vec![offered], change: false })]);

    let first = ticket(true);
    let files = docd.service.take(first.clone(), true).expect("the files");
    let [taken] = &files[..] else { panic!("one file: {files:?}") };
    assert_eq!(taken.read_blocking().unwrap(), b"notes");
    assert!(taken.may_change() && !taken.is_copy());
    assert!(matches!(docd.service.take(first, true), Err(NotDone::Refused(Refused::NoTicket))));
    let read_alone = docd.service.take(ticket(false), true).expect("the files");
    assert!(!read_alone[0].may_change(), "the ticket was for no more");
    let read_alone = docd.service.take(ticket(true), false).expect("the files");
    assert!(!read_alone[0].may_change(), "the person asked for no more");
}

#[test]
fn an_app_in_a_sandbox_gives_a_file_of_its_own_by_what_is_in_it() {
    let docd = StandIn::new(true);
    let own = Folder::new();
    fs::write(own.0.join("made.txt"), b"made").unwrap();
    let ticket = docd.service.ticket(&[FileRef::at(own.0.join("made.txt"))], false).unwrap();
    let made = Offered::Made("made.txt".to_owned());
    assert_eq!(docd.asked(), [Ask::Offer(Offer { files: vec![made], change: false })]);
    let files = docd.service.take(ticket, false).unwrap();
    assert_eq!(files[0].read_blocking().unwrap(), b"made");
}

#[test]
fn what_the_person_leaves_out_goes_to_docd_with_the_line_that_says_so() {
    let docd = StandIn::new(true);
    let (file, draft) = (opened(&docd, "notes.txt").path(), docd.file("draft", b"mine"));
    docd.service.keep_version(&file, Kept::Saved, "org.one").expect("a version");
    assert!(docd.left_out().is_empty());
    let draft = File::open(draft).unwrap();
    docd.service.keep_left_out(&file, &draft, "org.one").expect("a version");
    assert_eq!(docd.left_out(), ["mine"]);
}

/// The file `name` that the person opened with the app.
fn opened(docd: &StandIn, name: &str) -> FileRef {
    let ticket = docd.service.ticket(&[FileRef::at(docd.file(name, b"text"))], true).unwrap();
    docd.service.take(ticket, true).unwrap().remove(0)
}

fn until(what: &str, is_so: impl Fn() -> bool) {
    let patience = Instant::now() + Duration::from_secs(10);
    while !is_so() {
        assert!(Instant::now() < patience, "{what}");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn an_app_follows_its_files_on_one_connection_which_ends_with_the_last() {
    let docd = StandIn::new(true);
    let [one, two] = ["one.txt", "two.txt"].map(|name| opened(&docd, name).path());
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let hears = |followed: &Followed| {
        let news = async { timeout(Duration::from_millis(200), followed.news()).await.is_ok() };
        runtime.block_on(news)
    };
    let first = docd.service.follow(&one).unwrap();
    let second = docd.service.follow(&two).unwrap();
    // Each is told once that it is followed, and then what is its own.
    assert!(hears(&first) && hears(&second));
    until("both are followed", || docd.is_followed(&one) && docd.is_followed(&two));
    docd.tells(&two, None);
    assert!(hears(&second) && !hears(&first));
    let asked = docd.asked().into_iter().filter(|ask| matches!(ask, Ask::Watch { .. })).count();
    assert_eq!(asked, 1, "the second came on the connection of the first");

    drop(first);
    until("the first is not followed", || !docd.is_followed(&one));
    assert!(docd.is_followed(&two) && !second.is_over());
    docd.tells(&two, Some(&Refused::NotYours));
    assert!(hears(&second) && second.is_over());
    drop(second);

    // The next has a connection of its own, and hears that docd is gone.
    let third = docd.service.follow(&one).unwrap();
    assert!(hears(&third));
    until("the third is followed", || docd.is_followed(&one));
    docd.lets_go();
    assert!(hears(&third) && third.is_over());
    // While the third is there still.
    let fourth = docd.service.follow(&one).unwrap();
    assert!(hears(&fourth) && !fourth.is_over());
}

#[test]
fn a_file_that_went_to_the_trash_is_told_from_one_that_is_gone() {
    let docd = StandIn::new(true);
    let (thrown, gone) = (opened(&docd, "thrown.txt"), opened(&docd, "gone.txt"));
    docd.throws(&thrown.path());
    fs::remove_file(gone.path()).unwrap();
    assert!(thrown.is_in_trash() && !gone.is_in_trash());
}

#[test]
fn a_file_that_was_handed_over_is_shown_by_where_it_is() {
    let docd = StandIn::new(true);
    let file = docd.file("notes.txt", b"notes");
    let ticket = docd.service.ticket(&[FileRef::at(&file)], true).unwrap();
    let taken = docd.service.take(ticket, true).unwrap().remove(0);
    assert_ne!(taken.path(), file, "the app finds it elsewhere");
    assert_eq!(taken.place(), file);
    assert_eq!(FileRef::at("/a/b").place(), PathBuf::from("/a/b"));
}

#[test]
fn a_file_that_the_app_was_opened_with_is_shown_by_where_it_is_too() {
    let docd = StandIn::new(true);
    let file = docd.file("notes.txt", b"notes");
    let served = docd.serves(&file);
    let asked = docd.asked().len();
    // One from a command line, which gives no more than the path that the
    // app has, beside one of the app's own.
    let (opened, own) = (FileRef::chosen(served.clone()), FileRef::at("/a/b"));
    assert_eq!((opened.place(), opened.may_change()), (served.clone(), true));
    let told = docd.service.tells_of(vec![own.clone(), opened.clone()]);
    assert_eq!(told, [own, opened]);
    assert_eq!((told[1].place(), told[1].may_change()), (file, false));
    assert_eq!((told[1].path(), told[1].read_blocking().unwrap()), (served, b"notes".to_vec()));
    assert_eq!(told[0].place(), PathBuf::from("/a/b"));
    assert_eq!(docd.asked().len(), asked + 1);
    // What docd told of once is not asked for again, nor what it does not
    // serve.
    docd.service.tells_of(told);
    assert_eq!(docd.asked().len(), asked + 1);
}

#[test]
fn a_file_that_docd_knows_nothing_of_stays_as_it_was() {
    let docd = StandIn::new(true);
    let served = docd.serves(&docd.file("notes.txt", b"notes"));
    let file = FileRef::chosen(served.clone());
    let gone = Service::at("/none".into(), docd.service.documents.clone(), true);
    let told = gone.tells_of(vec![file]);
    assert_eq!((told[0].place(), told[0].read_blocking().unwrap()), (served, b"notes".to_vec()));
}

#[test]
fn a_large_file_is_read_from_the_disk_itself_until_it_is_another() {
    let docd = StandIn::new(true);
    let size = usize::try_from(DIRECT_FROM).unwrap();
    let file = docd.file("film", &vec![1; size]);
    let ticket = docd.service.ticket(&[FileRef::at(&file)], false).unwrap();
    let taken = docd.service.take(ticket, false).unwrap().remove(0);
    let again = || docd.asked().iter().filter(|ask| matches!(ask, Ask::Again { .. })).count();
    assert_eq!(taken.read_blocking().unwrap(), vec![1; size]);
    assert_eq!(again(), 0, "by what it was handed over with");
    // Another in its place, as a save leaves one.
    fs::remove_file(&file).unwrap();
    docd.write(&file, &vec![2; size]);
    assert_eq!(taken.read_blocking().unwrap(), vec![2; size]);
    assert_eq!(again(), 1, "docd is asked for the new one");
    assert_eq!(taken.read_blocking().unwrap(), vec![2; size]);
    assert_eq!(again(), 1, "and once");
    docd.write(&file, b"short");
    assert_eq!(taken.read_blocking().unwrap(), b"short");
    assert_eq!(again(), 1, "a small one is not worth the question");
}

#[test]
fn a_chooser_answers_once_the_person_did_and_closes_when_nobody_waits() {
    let docd = StandIn::new(true);
    let file = docd.file("notes.txt", b"notes");
    let choosing = docd.service.choose(choose()).expect("a chooser");
    docd.choose(Ok(vec![file.clone()]));
    let files = choosing.wait().expect("what they chose");
    assert_eq!(files.iter().map(FileRef::place).collect::<Vec<_>>(), [file]);
    assert!(files[0].may_change());
    assert_eq!(docd.closed(), 0);

    docd.choose(Err(Refused::NoDesktop));
    let refused = docd.service.choose(choose()).expect("a chooser").wait();
    assert!(matches!(refused, Err(NotDone::Refused(Refused::NoDesktop))));

    let choosing = docd.service.choose(choose()).expect("a chooser");
    drop(choosing.closer().expect("its connection"));
    assert!(matches!(choosing.wait(), Err(NotDone::Gone(_))));
    let start = Instant::now();
    while docd.closed() == 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "docd hears that it closed");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn without_docd_it_is_said_that_it_is_not_there() {
    let folder = Folder::new();
    let service = Service::at(folder.0.join("socket"), folder.0.join("documents"), false);
    assert!(matches!(service.choose(choose()).map(drop), Err(NotDone::Gone(_))));
    assert!(matches!(service.ticket(&[FileRef::at("/a")], false), Err(NotDone::Gone(_))));
}

/// A file that docd handed over, and its own path.
fn handed(docd: &StandIn, bytes: &[u8]) -> (FileRef, PathBuf) {
    let file = docd.file("sshd_config", bytes);
    let ticket = docd.service.ticket(&[FileRef::at(&file)], true).unwrap();
    (docd.service.take(ticket, true).unwrap().remove(0), file)
}

#[test]
fn an_app_is_told_how_a_file_can_be_saved_before_it_is_written_in() {
    let docd = StandIn::new(true);
    let (file, _) = handed(&docd, b"one");
    let link = Saving::Never(Never::Link("/a".into()));
    for (saves, saving) in [
        (Saving::Freely, FileSaving::Freely),
        (Saving::AsAdministrator, FileSaving::AsAdministrator),
        (Saving::NotAdministrator, FileSaving::NotAdministrator),
        (link, FileSaving::Never(NeverSaved::Link("/a".into()))),
    ] {
        docd.saves(saves, None);
        assert_eq!(file.saving_blocking(), Ok(saving));
    }
    let own = Folder::new();
    fs::write(own.0.join("own"), "x").unwrap();
    assert_eq!(FileRef::at(own.0.join("own")).saving_blocking(), Ok(FileSaving::Freely));
}

#[test]
fn a_file_is_saved_as_an_administrator_over_what_the_app_read() {
    let docd = StandIn::new(true);
    let (file, place) = handed(&docd, b"one");
    let open = Open::default();
    let save = |bytes: &[u8]| file.save_as_administrator(file.was_read(), bytes, &open.link());
    assert_eq!(save(b"two"), Err(NotSaved::Changed), "the app has not read it");
    assert_eq!(docd.texts().len(), 0);
    assert_eq!(file.read_blocking().unwrap(), b"one");
    let saved = save(b"two").unwrap();
    let path = file.path().to_str().unwrap().to_owned();
    let write = |was: &[u8]| Ask::Write { file: path.clone(), hash: hash(was) };
    assert_eq!(docd.asked().last(), Some(&write(b"one")));
    assert_eq!((docd.texts(), fs::read(place).unwrap()), (vec![b"two".to_vec()], b"two".to_vec()));
    // The next save is over the one before, with no read between them.
    save(b"three").unwrap();
    assert_eq!(docd.asked().last(), Some(&write(b"two")));
    saved.undo(&open.link()).unwrap();
    assert_eq!(docd.asked().last(), Some(&Ask::Unwrite { act: 1 }));
    assert_eq!(save(b"four"), Err(NotSaved::Changed), "the app reads what is back first");
    // What is read later is none of what the save was made of.
    file.read_blocking().unwrap();
    let was = file.was_read();
    fs::write(file.path(), "another's").unwrap();
    file.read_blocking().unwrap();
    let _ = file.save_as_administrator(was, b"five", &open.link());
    assert_eq!(docd.asked().last().cloned(), was.map(|hash| Ask::Write { file: path, hash }));
}

#[test]
fn a_program_outside_a_sandbox_asks_for_what_the_person_may_not_write_to() {
    let docd = StandIn::new(false);
    let (theirs, _) = handed(&docd, b"one");
    docd.saves(Saving::AsAdministrator, None);
    assert_eq!(theirs.saving_blocking(), Ok(FileSaving::Freely));
    let asked = docd.asked().len();
    theirs.read_blocking().unwrap();
    assert_eq!((theirs.was_read(), docd.asked().len()), (None, asked), "it is theirs to save");

    let service = Service {
        socket: docd.service.socket.clone(),
        documents: docd.service.documents.clone(),
        confined: false,
        theirs: |_| false,
        #[cfg(any(target_os = "linux", target_os = "radix"))]
        follows: super::follows::Follows::default(),
        saves: std::sync::OnceLock::new(),
    };
    let service = Arc::new(service);
    let ticket = service.ticket(&[FileRef::at(docd.file("a.toml", b"one"))], true).unwrap();
    let file = service.take(ticket, true).unwrap().remove(0);
    assert_eq!(file.saving_blocking(), Ok(FileSaving::AsAdministrator));
    file.read_blocking().unwrap();
    let open = Open::default();
    file.save_as_administrator(file.was_read(), b"two", &open.link()).unwrap();
    let path = file.path().to_str().unwrap().to_owned();
    assert_eq!(docd.asked().last(), Some(&Ask::Write { file: path, hash: hash(b"one") }));
    // docd is told no path that leads through a link.
    let elsewhere = Folder::new();
    let link = elsewhere.0.join("link");
    symlink(file.path().parent().unwrap(), &link).unwrap();
    let real = file.path().parent().unwrap().canonicalize().unwrap().join("a.toml");
    let named = service.saves(&link.join("a.toml")).unwrap().unwrap();
    assert_eq!(named, real.to_str().unwrap());
}

#[test]
fn an_app_hears_from_docd_why_a_file_was_not_saved() {
    let docd = StandIn::new(true);
    let (file, place) = handed(&docd, b"one");
    file.read_blocking().unwrap();
    let open = Open::default();
    for (keeps, why) in [
        (NoSave::Changed, NotSaved::Changed),
        (NoSave::Canceled, NotSaved::Canceled),
        (NoSave::NotAdministrator, NotSaved::NotAdministrator),
        (NoSave::Busy, NotSaved::Busy),
        (NoSave::NotKept, NotSaved::NotKept),
        (NoSave::Full, NotSaved::Full),
        (NoSave::NoScreen, NotSaved::Failed),
    ] {
        docd.saves(Saving::AsAdministrator, Some(keeps));
        let saved = file.save_as_administrator(file.was_read(), b"two", &open.link());
        assert_eq!(saved, Err(why));
    }
    assert_eq!(fs::read(place).unwrap(), b"one");
    // One that docd did not hand over is none that it writes.
    let own = Folder::new();
    fs::write(own.0.join("own"), "x").unwrap();
    let own = FileRef::at(own.0.join("own"));
    let saved = own.save_as_administrator(None, b"y", &open.link());
    assert_eq!(saved, Err(NotSaved::NotAllowed));
}

#[test]
fn a_question_that_nobody_waits_for_is_not_put() {
    let docd = StandIn::new(true);
    let open = Open::default();
    let link = open.link();
    drop(open);
    let gone = docd.service.asks(Ask::Unwrite { act: 1 }, None, &link);
    assert!(matches!(gone, Err(NotDone::Gone(_))), "{gone:?}");
}

#[test]
fn authd_is_asked_by_what_is_written_and_answers_with_one_line() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    use super::link::asks_at;

    let folder = Folder::new();
    let socket = folder.0.join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let answers = |says: &'static [u8]| {
        std::thread::scope(|scope| {
            let authd = scope.spawn(|| {
                let mut link = listener.accept().unwrap().0;
                let mut asked = Vec::new();
                link.read_to_end(&mut asked).unwrap();
                link.write_all(says).unwrap();
                asked
            });
            let open = Open::default();
            let said = asks_at(&socket, b"administrator\0\"look\"\0", &open.link());
            assert_eq!(authd.join().unwrap(), b"administrator\0\"look\"\0");
            said.ok()
        })
    };
    assert_eq!(answers(b"ok {}\n").as_deref(), Some("ok {}"));
    // One that ends before its line does said nothing that counts.
    assert_eq!(answers(b"ok {\"came\""), None);
    assert_eq!(answers(b""), None);
    // Nobody waits any more, so nobody is asked.
    let link = Open::default().link();
    assert!(asks_at(&socket, b"x", &link).is_err());
}

#[test]
fn what_lasts_is_kept_open_until_either_side_ends_it() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    use super::link::asks_lasting_at;

    let folder = Folder::new();
    let socket = folder.0.join("socket");
    let listener = UnixListener::bind(&socket).unwrap();
    let asked = |says: &'static [u8]| {
        let open = Open::default();
        let link = open.link();
        std::thread::scope(|scope| {
            let authd = scope.spawn(|| {
                let mut link = listener.accept().unwrap().0;
                link.read_to_end(&mut Vec::new()).unwrap();
                link.write_all(says).unwrap();
                link
            });
            let said = asks_lasting_at(&socket, b"x", &link).ok();
            (authd.join().unwrap(), said, link.lasts())
        })
    };
    // Nobody waits any more, and what was allowed goes on.
    let (mut authd, said, closer) = asked(b"ok {}\n");
    let (said, lasting) = said.expect("an answer");
    assert_eq!(said, "ok {}");
    assert!(authd.write_all(b"x").is_ok(), "the connection is open");
    drop(closer.expect("a closer"));
    assert!(authd.write_all(b"x").is_err());
    lasting.wait();
    // authd ends it.
    let (authd, said, _closer) = asked(b"ok {}\n");
    drop(authd);
    said.expect("an answer").1.wait();
    // Whoever let go before the answer came keeps nothing open.
    let open = Open::default();
    let link = open.link();
    drop(open);
    assert!(asks_lasting_at(&socket, b"x", &link).is_err());
    assert!(link.lasts().is_none());
    assert!(asks_lasting_at(&socket, b"x", &link).is_err(), "it stays closed");
}

#[test]
fn a_folder_to_work_in_is_kept_and_there_again_until_it_is_let_go_of_or_taken_back() {
    let docd = StandIn::new(true);
    let work = Folder::new();
    let choosing = docd.service.choose(Choose { how: How::FolderInPlace, ..choose() }).unwrap();
    docd.choose(Ok(vec![work.0.clone()]));
    let folder = choosing.wait().unwrap().remove(0);
    assert_eq!(folder.path(), work.0, "at its own path");
    assert!(folder.may_change());
    let stored = serde_json::to_string(&folder.keep()).unwrap();
    assert!(stored.contains(r#""in_place":true"#), "{stored}");
    let token: FileToken = serde_json::from_str(&stored).unwrap();
    let opens = || token.has_again_by(&docd.service);
    let again = opens().unwrap().expect("docd gives it");
    assert_eq!((again.path(), again.keep()), (work.0.clone(), token.clone()));
    assert_eq!(again, folder, "the same folder");

    // What is refused is said in the system's words, and nothing is asked for.
    for (why, kind, says) in [
        (NotInPlace::Moved, FileErrorKind::Gone, "dukui-in-place-moved"),
        (NotInPlace::OtherName, FileErrorKind::Denied, "dukui-in-place-other-name"),
    ] {
        docd.has_in_place(&work.0, Some(Refused::InPlace(why)));
        let error = opens().unwrap_err();
        assert_eq!((error.kind(), error.reason()), (kind, Text::message(says)));
    }
    docd.has_in_place(&work.0, Some(Refused::NotAllowed));
    assert_eq!(opens().unwrap_err().kind(), FileErrorKind::Denied);

    docd.service.let_go(&work.0).unwrap();
    // The app has the folder in another way, so its path is enough.
    assert_eq!(opens().unwrap(), None);
    drop(work);
    assert_eq!(opens().unwrap_err().kind(), FileErrorKind::Gone);
}

#[test]
fn a_service_that_does_not_answer_is_no_reason_to_forget_a_folder() {
    let docd = StandIn::new(true);
    let work = Folder::new();
    docd.has_in_place(&work.0, None);
    let token = docd.service.has_again(&work.0).unwrap().keep();
    let gone = Service::at("/nowhere/files".into(), "/documents".into(), true);
    let error = token.has_again_by(&gone).unwrap_err();
    assert_eq!(error.kind(), FileErrorKind::Other);
}

#[test]
fn a_file_among_the_documents_and_a_program_outside_a_sandbox_have_nothing_in_place() {
    for confined in [true, false] {
        let docd = StandIn::new(confined);
        let file = docd.file("notes.txt", b"notes");
        let choosing = docd.service.choose(choose()).unwrap();
        docd.choose(Ok(vec![file]));
        let stored = serde_json::to_string(&choosing.wait().unwrap()[0].keep()).unwrap();
        assert!(!stored.contains("in_place"), "{stored}");
    }
}
