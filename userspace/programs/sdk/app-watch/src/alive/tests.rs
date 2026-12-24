// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program these tests run is this one: [`stand_ins`] has tests that
//! speak as an app's previews do.

use std::path::PathBuf;

use dukui_host::{Input, Room};

use super::*;
use crate::testing::Scratch;

/// What an app that is alive might do.
mod stand_ins {
    use super::*;

    /// Whether a test of [`super`] runs this one.
    fn asked() -> bool {
        std::env::var_os(MODE).is_some_and(|mode| mode == LIVE)
    }

    /// The pipe to the window. The harness has the standard output too, but
    /// writes nothing while a test runs on its thread.
    fn window() -> Sender<io::Stdout> {
        let mut to = Sender::new(io::stdout());
        to.greet().unwrap();
        to
    }

    /// Says each thing it is told, until it is told to end.
    #[test]
    fn echoes() {
        if !asked() {
            return;
        }
        let mut to = window();
        let mut from = Receiver::new(BufReader::new(io::stdin()));
        let home = std::env::var(HOME).unwrap();
        to.say(&Say::NoticeGone(home)).unwrap();
        while let Some(told) = from.told().unwrap() {
            to.say(&Say::NoticeGone(format!("{told:?}"))).unwrap();
            if told == Tell::End {
                std::process::exit(0);
            }
        }
    }

    /// Hears nothing, and never ends.
    #[test]
    fn hangs() {
        while asked() {
            window();
            thread::park();
        }
    }

    #[test]
    fn panics() {
        if asked() {
            window();
            eprintln!("\u{1b}[1mlast\twords{}", "x".repeat(2 * LINE_MOST));
            std::process::exit(3);
        }
    }

    /// Paints twice, though it may have been told of room for one.
    #[test]
    fn paints() {
        if asked() {
            let mut to = window();
            let mut from = Receiver::new(BufReader::new(io::stdin()));
            assert_eq!(from.told().unwrap(), Some(Tell::Painted));
            let changed = vec![dukui_platform::Rect { x: 0, y: 0, width: 1, height: 1 }];
            let picture = dukui_host::Picture { width: 1, height: 1, pixels: &[7], changed };
            for _ in 0..2 {
                to.picture(&picture).unwrap();
            }
            while from.told().unwrap().is_some_and(|told| told != Tell::End) {}
            std::process::exit(0);
        }
    }

    /// Writes to the pipe what is no message.
    #[test]
    fn babbles() {
        if asked() {
            window();
            print!("not a message at all");
            io::stdout().flush().unwrap();
            std::process::exit(0);
        }
    }
}

/// The stand-in `name`, alive, and what comes of it.
fn start(folder: &Scratch, name: &str) -> (Alive, mpsc::Receiver<Heard>) {
    let path = std::env::current_exe().unwrap();
    let program = Program { path, project: folder.path().to_owned(), resources: None };
    let (hears, heard) = mpsc::channel();
    let test = format!("alive::tests::stand_ins::{name}");
    let home = PathBuf::from("the home");
    let alive = Alive::start(&program, Some(&test), &home, move |one| hears.send(one).unwrap());
    (alive.unwrap(), heard)
}

/// What the stand-in that echoes says next.
fn echo(heard: &mpsc::Receiver<Heard>) -> String {
    match heard.recv().unwrap() {
        Heard::Said(Say::NoticeGone(said)) => said,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_program_hears_what_it_is_told_and_is_heard_until_it_ends() {
    let folder = Scratch::new("alive-echoes");
    let (alive, heard) = start(&folder, "echoes");
    assert_eq!(echo(&heard), "the home");
    alive.tell(Tell::Painted);
    alive.tell(Tell::Input(Input::Close));
    assert_eq!(echo(&heard), "Painted");
    assert_eq!(echo(&heard), "Input(Close)");
    alive.end();
    assert_eq!(echo(&heard), "End");
    let Heard::Ended(ended) = heard.recv().unwrap() else { panic!("it goes on") };
    assert!(ended.good, "{ended:?}");
    assert!(heard.recv().is_err(), "nothing comes after its end");
}

#[test]
fn a_program_that_hangs_is_ended_after_a_second() {
    let folder = Scratch::new("alive-hangs");
    let (alive, heard) = start(&folder, "hangs");
    // More than the pipe has room for.
    alive.tell(Tell::Save("x".repeat(1 << 20).into()));
    let began = Instant::now();
    alive.end();
    assert!(began.elapsed() >= LAST_WORDS, "{:?}", began.elapsed());
    let Heard::Ended(ended) = heard.recv().unwrap() else { panic!("it goes on") };
    assert!(!ended.good, "{ended:?}");
}

#[test]
fn a_program_that_ends_by_itself_leaves_its_last_words() {
    let folder = Scratch::new("alive-panics");
    let (_alive, heard) = start(&folder, "panics");
    let Heard::Ended(ended) = heard.recv().unwrap() else { panic!("it goes on") };
    assert!(!ended.good && ended.how.ends_with('3'), "{ended:?}");
    let last = ended.said.last().unwrap();
    assert!(last.starts_with("[1mlast wordsx"), "{last}");
    assert_eq!(last.chars().count(), LINE_MOST);
}

#[test]
fn what_is_no_message_ends_the_program_and_says_so() {
    let folder = Scratch::new("alive-babbles");
    let (_alive, heard) = start(&folder, "babbles");
    let Heard::Ended(ended) = heard.recv().unwrap() else { panic!("it goes on") };
    assert!(ended.said.last().unwrap().contains("does not read"), "{ended:?}");
}

#[test]
fn a_program_that_paints_with_no_room_for_a_picture_is_ended_and_says_so() {
    let folder = Scratch::new("alive-paints");
    let (alive, heard) = start(&folder, "paints");
    alive.tell(Tell::Painted);
    assert!(matches!(heard.recv().unwrap(), Heard::Painted(_)));
    let Heard::Ended(ended) = heard.recv().unwrap() else { panic!("it goes on") };
    assert!(ended.said.last().unwrap().contains("before its last was shown"), "{ended:?}");
}

#[test]
fn of_the_sizes_that_wait_the_last_alone_is_told() {
    let room = |width| Tell::Input(Input::Room(Room { width, height: 1, scale: 1.0 }));
    let told = Told::default();
    for tell in [room(1), room(2), Tell::Painted, room(3)] {
        told.push(tell);
    }
    told.close();
    let all: Vec<Tell> = std::iter::from_fn(|| told.next()).collect();
    assert_eq!(all, [room(2), Tell::Painted, room(3)]);
}

#[test]
fn input_for_a_program_that_never_listens_has_an_end_and_the_rest_waits() {
    let told = Told::default();
    for _ in 0..=TOLD_MOST {
        told.push(Tell::Input(Input::Close));
    }
    told.push(Tell::End);
    let row = lock(&told.row);
    assert_eq!((row.waits.len(), row.waits.back()), (TOLD_MOST + 1, Some(&Tell::End)));
}
