// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs::{self, File};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use file_work::apps::{Ask, Choose, How, Offer, Offered, Refused};
use file_work::versions::Kept;
use tokio::time::timeout;

use super::follows::Followed;
use super::stand_in::StandIn;
use super::{NotDone, Service};
use crate::file::tests::Folder;
use crate::file::{DIRECT_FROM, FileRef};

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
