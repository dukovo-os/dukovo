// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Workers that a test plays, honest ones and others.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use file_work::inside::{Answer, Fact, Holds, Kind, Name, Nothing, Picture, Preview};
use file_work::lines;
use file_work::said::Group;
use file_work::wire::Reader;

use super::{Look, Pixels, Text, Workers};
use crate::words::{Ask, Question, Said, Words};
use crate::worker::Worker;

/// Reads the question, and what is in the file beside it.
fn asked(stream: &UnixStream) -> Option<(Question, String)> {
    let mut reader = Reader::default();
    loop {
        if let Some(line) = reader.line().unwrap() {
            let question = serde_json::from_slice(line).unwrap();
            let mut file = File::from(reader.beside(1).unwrap().remove(0));
            let mut text = String::new();
            file.read_to_string(&mut text).unwrap();
            return Some((question, text));
        }
        if !reader.receive(stream).unwrap() {
            return None;
        }
    }
}

fn say(mut to: &UnixStream, said: &Said, then: &[u8]) {
    // Whoever is not believed is not heard to the end.
    let _ = lines::write(&mut to, said).and_then(|()| to.write_all(then));
}

/// Workers that each `answer` one question.
fn played(
    answer: impl Fn(&UnixStream, Question, String) + Clone + Send + Sync + 'static,
) -> Workers {
    Workers::with(Box::new(move || {
        let (here, there) = UnixStream::pair()?;
        let answer = answer.clone();
        thread::spawn(move || {
            if let Some((question, text)) = asked(&there) {
                answer(&there, question, text);
                // It waits to be ended.
                let _ = (&there).read(&mut [0]);
            }
        });
        Ok(Worker::played(here))
    }))
}

/// A worker that says `said` and `then` whatever it is asked.
fn says(said: Said, then: &[u8]) -> Workers {
    let then = then.to_vec();
    played(move |to, _, _| say(to, &said, &then))
}

/// Something to read.
fn file() -> File {
    File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap()
}

fn picture(width: u32, height: u32) -> Picture {
    Picture { width, height, frames: vec![] }
}

fn preview(preview: Preview) -> Said {
    Said::Inside(Answer::Preview(Box::new(preview)))
}

fn names(count: usize, more: bool) -> Said {
    let name = Name { path: "a".into(), kind: Kind::File, size: None, changed: None };
    Said::Inside(Answer::Names(Group { rows: vec![name; count], more }))
}

#[test]
fn a_worker_gets_the_one_file_and_its_question() {
    let workers = played(|to, question, text| {
        let Ask::Words { most } = question.ask else { panic!("{question:?}") };
        assert_eq!(question.name, "a.toml");
        let title = Some("Straße 7".into());
        say(to, &Said::Words(Words { bytes: most, title, more: true }), &text.as_bytes()[..most]);
    });
    let words = workers.words(&file(), "a.toml", 9).unwrap();
    let title = Some("Straße 7".into());
    assert_eq!(words, Text { text: "# SPDX-Fi".into(), title, more: true });
}

#[test]
fn a_picture_comes_with_its_pixels() {
    let workers = played(|to, question, _| {
        assert_eq!(question.ask, Ask::Picture { side: 3 });
        // The last one has more color than alpha.
        say(to, &Said::Inside(Answer::Picture(picture(2, 1))), &[1, 2, 3, 255, 9, 0, 0, 4]);
    });
    let bytes = vec![1, 2, 3, 255, 4, 0, 0, 4];
    assert_eq!(workers.picture(&file(), "", 3), Ok(Pixels { picture: picture(2, 1), bytes }));
}

#[test]
fn a_preview_comes_with_its_picture_and_all_names() {
    let shown = Preview {
        facts: vec![Fact::Pages(3)],
        picture: Some(picture(1, 1)),
        text: None,
        holds: Some(Holds { things: 5, bytes: 9, locked: false, more: false }),
    };
    let said = shown.clone();
    let workers = played(move |to, _, _| {
        say(to, &preview(said.clone()), &[0; 4]);
        say(to, &names(3, true), &[]);
        say(to, &names(2, false), &[]);
    });
    let Look { preview, pixels, names } = workers.preview(&file(), "", 100).unwrap();
    assert_eq!((preview, pixels.len(), names.len()), (shown, 4, 5));
}

#[test]
fn what_breaks_a_rule_is_nothing() {
    let inside = |answer| Said::Inside(answer);
    // More, or more of it, than was asked for, or not all of it.
    for (said, then) in [
        (inside(Answer::Picture(picture(9, 1))), 36),
        (inside(Answer::Picture(picture(2, 2))), 15),
        (inside(Answer::Picture(picture(0, 0))), 0),
        (inside(Answer::Picture(Picture { frames: vec![100; 2], ..picture(1, 1) })), 8),
        (Said::Words(Words { bytes: 0, title: None, more: false }), 0),
        (names(1, false), 0),
    ] {
        let workers = played(move |to, _, _| {
            say(to, &said, &vec![0; then]);
            let _ = to.shutdown(std::net::Shutdown::Write);
        });
        assert_eq!(workers.picture(&file(), "", 8), Err(Nothing::Damaged), "{then}");
    }
    let words =
        |bytes, title: &str| Said::Words(Words { bytes, title: Some(title.into()), more: false });
    for workers in [
        says(words(9, ""), &[b'x'; 9]),
        says(words(2, ""), &[0xff; 2]),
        says(words(1, "a\nb"), b"x"),
        says(names(1, false), &[]),
    ] {
        assert_eq!(workers.words(&file(), "", 8), Err(Nothing::Damaged));
    }
    let bad = Preview { facts: vec![Fact::Title(String::new())], ..Preview::default() };
    let holds = Some(Holds { things: 1, ..Holds::default() });
    let without_names = Preview { holds, ..Preview::default() };
    for workers in [says(preview(bad), &[]), says(preview(without_names), b"{}\n")] {
        assert_eq!(workers.preview(&file(), "", 8), Err(Nothing::Damaged));
    }
}

#[test]
fn an_archive_without_an_end_is_no_answer_without_an_end() {
    let holds = Some(Holds { things: 1, ..Holds::default() });
    let workers = played(move |to, _, _| {
        say(to, &preview(Preview { holds, ..Preview::default() }), &[]);
        let mut line = Vec::new();
        lines::write(&mut line, &names(1000, true)).unwrap();
        let mut to = to;
        while to.write_all(&line).is_ok() {}
    });
    assert_eq!(workers.preview(&file(), "", 8).unwrap().names.len(), super::NAMES_MAX);
}

#[test]
fn why_there_is_nothing_is_said() {
    let nothing = |why| says(Said::Inside(Answer::Nothing(why)), &[]);
    assert_eq!(nothing(Nothing::Locked).picture(&file(), "", 8), Err(Nothing::Locked));
    assert_eq!(nothing(Nothing::Unknown).words(&file(), "", 8), Err(Nothing::Unknown));
    let mut silent = played(|_, _, _| {});
    silent.patience = Duration::from_millis(20);
    assert_eq!(silent.picture(&file(), "", 8), Err(Nothing::Busy), "it may be the drive");
    let gone = played(|to, _, _| to.shutdown(std::net::Shutdown::Both).unwrap());
    assert_eq!(gone.picture(&file(), "", 8), Err(Nothing::Damaged));
    let none = Workers::with(Box::new(|| Err(std::io::ErrorKind::OutOfMemory.into())));
    assert_eq!(none.picture(&file(), "", 8), Err(Nothing::Busy));
}

#[test]
fn a_pipe_is_not_read() {
    let (from, _to) = std::io::pipe().unwrap();
    let from = File::from(std::os::fd::OwnedFd::from(from));
    let workers = played(|_, _, _| panic!("it was asked"));
    assert_eq!(workers.picture(&from, "", 8), Err(Nothing::Unknown));
}

/// Workers of which the process of the second ended while it waited, if
/// `is_one_gone`, and a count of all that were started.
fn counted(is_one_gone: bool) -> (Workers, Arc<AtomicUsize>) {
    let started = Arc::new(AtomicUsize::new(0));
    let honest = says(Said::Inside(Answer::Nothing(Nothing::Unknown)), &[]);
    let count = started.clone();
    let start = move || {
        if count.fetch_add(1, Ordering::Relaxed) == 1 && is_one_gone {
            return Ok(Worker::played(UnixStream::pair()?.0));
        }
        (honest.start)()
    };
    (Workers::with(Box::new(start)), started)
}

#[test]
fn as_many_wait_as_are_wanted_and_a_new_one_takes_the_place_of_one_that_is_gone() {
    let wait_of = |(workers, started): &(Workers, Arc<AtomicUsize>)| {
        (workers.spare().len(), started.load(Ordering::Relaxed))
    };
    let asked = |workers: &Workers| workers.picture(&file(), "", 8);

    let all = counted(false);
    all.0.keep_ready(1);
    assert_eq!(wait_of(&all), (0, 0), "nothing was asked yet");
    assert_eq!(asked(&all.0), Err(Nothing::Unknown));
    assert_eq!(wait_of(&all), (1, 2));
    assert_eq!(asked(&all.0), Err(Nothing::Unknown));
    assert_eq!(wait_of(&all), (1, 3));
    all.0.keep_ready(0);
    assert_eq!(wait_of(&all), (0, 3));
    assert_eq!(asked(&all.0), Err(Nothing::Unknown));
    assert_eq!(wait_of(&all), (0, 4));

    let one_gone = counted(true);
    one_gone.0.keep_ready(1);
    for _ in 0..2 {
        assert_eq!(asked(&one_gone.0), Err(Nothing::Unknown));
    }
    assert_eq!(wait_of(&one_gone), (1, 4));
}
