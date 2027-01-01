// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every message comes out as it went in, and one that is broken is refused
//! before anything of it is used.

use dukui_platform::clipboard::{Content, Offer};
use dukui_platform::keys::{Key, KeyEvent, Modifiers, Named};
use dukui_platform::{Button, PointerKind, Size, WindowId};

use super::*;
use crate::desk::Room;

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect { x, y, width, height }
}

/// What a sender wrote.
fn written(send: impl FnOnce(&mut Sender<&mut Vec<u8>>) -> io::Result<()>) -> Vec<u8> {
    let mut bytes = Vec::new();
    send(&mut Sender::new(&mut bytes)).unwrap();
    bytes
}

/// What a message of `kind` that says `body` is refused with.
fn refused(kind: u8, body: &[u8]) -> io::ErrorKind {
    let mut bytes = word(body.len() + 1).to_le_bytes().to_vec();
    bytes.push(kind);
    bytes.extend(body);
    Receiver::new(&bytes[..]).heard().unwrap_err().kind()
}

#[test]
fn what_the_person_does_comes_out_as_it_went_in() {
    let modifiers = Modifiers { shift: true, ..Modifiers::default() };
    let told = [
        Tell::Input(Input::Room(Room { width: 1280, height: 800, scale: 1.25 })),
        Tell::Input(Input::Size(Some(Size { width: 400, height: 300 }))),
        Tell::Input(Input::Pointer {
            kind: PointerKind::Button { button: Button::Primary, pressed: true },
            x: 12.5,
            y: 1.0 / 3.0,
            modifiers,
        }),
        Tell::Input(Input::Key(KeyEvent {
            window: WindowId(1),
            key: Key::Named(Named::F(5)),
            code: 63,
            text: Some("é\n\u{1f600}".into()),
            latin: Some('e'),
            pressed: true,
            repeat: false,
            modifiers,
            time: std::time::Duration::from_millis(7),
        })),
        Tell::Input(Input::Clipboard(Offer {
            contents: vec![Content { mime: "image/png".into(), bytes: [0, 255, 10].into() }],
            sensitive: false,
        })),
        Tell::Shown(Box::default()),
        Tell::Play("a file.dkr".into()),
        Tell::Game(Plays::At(1204)),
        Tell::Past { file: "a file.dkr".into(), step: 118 },
        Tell::PastShows { kept: 117, stopped: Some("`AddNote` is gone".into()), differs: Some(3) },
        Tell::End,
    ];
    let bytes = written(|to| told.iter().try_for_each(|told| to.tell(told)));
    let mut from = Receiver::new(&bytes[..]);
    for told in told {
        assert_eq!(from.told().unwrap(), Some(told));
    }
    assert_eq!(from.told().unwrap(), None, "the window went");
}

#[test]
fn what_the_window_was_not_told_yet_gives_way_to_what_follows_it() {
    let notice = |id: &str, title: &str| {
        Say::Notice(Notice { id: id.into(), title: title.into(), ..Notice::default() })
    };
    let past = |step| Say::Past { file: "steps".into(), step };
    let gone = |id: &str| Say::NoticeGone(id.into());
    assert!(past(3).replaces(&past(2)) && Say::PastEnd.replaces(&past(2)));
    assert!(past(2).replaces(&Say::PastEnd));
    assert!(notice("sync", "Done").replaces(&notice("sync", "Syncing")));
    assert!(gone("sync").replaces(&notice("sync", "Done")) && gone("sync").replaces(&gone("sync")));
    assert!(!notice("sync", "Again").replaces(&gone("sync")), "the one that shows is to go");
    assert!(!notice("sync", "Done").replaces(&notice("mail", "Done")));
    let game = |frame| Say::Game(Some(Box::new(Game { frame, ..Game::default() })));
    assert!(game(3).replaces(&game(2)) && Say::Game(None).replaces(&game(3)));
    assert!(!game(3).replaces(&past(2)) && !past(2).replaces(&game(3)));
    let test = |step| Say::Test { file: "steps".into(), step };
    assert!(!test(2).replaces(&test(1)) && !past(2).replaces(&test(1)), "each is asked for");
}

#[test]
fn a_picture_changes_only_where_it_is_another() {
    let pixels: Vec<u32> = (0..12).collect();
    let picture = Picture {
        width: 4,
        height: 3,
        pixels: &pixels,
        changed: vec![rect(1, 0, 2, 1), rect(3, 1, 1, 2)],
    };
    let bytes = written(|to| to.picture(&picture));
    let Some(Heard::Painted(painted)) = Receiver::new(&bytes[..]).heard().unwrap() else {
        panic!("no picture came")
    };
    let mut held = vec![99; 12];
    painted.put(&mut held);
    assert_eq!(held, [99, 1, 2, 99, 99, 99, 99, 7, 99, 99, 99, 11]);
    let mut other = vec![99; 5];
    painted.put(&mut other);
    assert_eq!(other, [0, 1, 2, 0, 0, 0, 0, 7, 0, 0, 0, 11], "a picture of another size is new");
}

#[test]
fn what_a_test_harness_prints_first_is_passed_over() {
    let mut bytes = b"\nrunning 1 test\ntest editor::long_titles::dukui_preview ... ".to_vec();
    let before = bytes.len();
    Sender::new(&mut bytes).greet().unwrap();
    Sender::new(&mut bytes).say(&Say::Saved { steps: 3 }).unwrap();
    let mut from = Receiver::new(&bytes[..]);
    assert_eq!(from.greeting().unwrap().unwrap(), &bytes[..before]);
    assert_eq!(from.heard().unwrap(), Some(Heard::Said(Say::Saved { steps: 3 })));
}

#[test]
fn a_program_that_never_greets_is_given_up() {
    assert_eq!(Receiver::new(&b"error: no such option\n"[..]).greeting().unwrap(), None);
    let endless = io::BufReader::new(io::repeat(b'a'));
    assert!(Receiver::new(endless).greeting().is_err());
}

#[test]
fn a_message_that_does_not_read_is_refused() {
    let invalid = io::ErrorKind::InvalidData;
    assert_eq!(refused(WORDS, b"{\"Nothing\":1}"), invalid);
    assert_eq!(refused(9, b""), invalid);
    let head = |numbers: &[u32]| numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    for picture in [
        &[4, 4][..],
        &[4, 4, 1, 0, 0],
        &[4, 4, 1, 3, 0, 2, 1, 7, 7],
        &[4, 4, 1, u32::MAX, 0, 2, 1, 7, 7],
        &[4, 4, 1, 0, 0, 2, 1, 7],
        &[4, 4, 1, 0, 0, 2, 1, 7, 7, 7],
        &[ROOM_MOST + 1, 4, 0],
        &[4, 4, RECTS_MOST + 1],
    ] {
        assert_eq!(refused(PICTURE, &head(picture)), invalid, "{picture:?}");
    }
}

#[test]
fn a_length_no_message_has_asks_for_no_memory() {
    for kind in [WORDS, PICTURE] {
        let mut bytes = u32::MAX.to_le_bytes().to_vec();
        bytes.push(kind);
        let error = Receiver::new(&bytes[..]).heard().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
    // One that says it is long and ends early.
    let mut bytes = 1000_u32.to_le_bytes().to_vec();
    bytes.extend([WORDS, b'{']);
    let error = Receiver::new(&bytes[..]).heard().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn what_is_too_long_for_a_message_is_left_out_and_the_next_goes_on() {
    let bytes = written(|to| {
        to.say(&Say::News(News::Link("a".repeat(WORDS_MOST))))?;
        to.say(&Say::Saved { steps: 3 })
    });
    let mut from = Receiver::new(&bytes[..]);
    assert_eq!(from.heard().unwrap(), Some(Heard::Said(Say::Saved { steps: 3 })));
    assert_eq!(from.heard().unwrap(), None);
}
