// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app hears that captures a screen or a window
//! (`dukovo_capture_v1`, ADR 1274), on the whole desktop: what gets it nothing first,
//! then how what it has ends, and then its frames. The person who picks is
//! this test.

use std::collections::BTreeSet;
use std::fs::File;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;

use input::abi::{BTN_LEFT, KEY_A};
use manifest::bundle::permissions::at_use::{Kind as Permission, State, Told as Says};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Rectangle;
use sysapi::memory::is_sealed;
use sysapi::time::monotonic_ns;
use window_frame::consent::Spot;
use window_protocols::capture::{Asks, How, Kind, Pointer, Reason};
use window_protocols::client::{Capture, CaptureFrame, CaptureTold as Told, Captures};

use super::permissions::{MEETING, Meeting, SCREEN, state};
use super::screens::set;
use super::who::app;
use super::{Program, framed};
use crate::capture::Source;
use window_test::Client;

const SECOND: u64 = 1_000_000_000;

/// An app that may capture, with a window.
pub(super) struct Sharing {
    pub(super) meeting: Meeting,
    pub(super) captures: Captures,
    /// The app's own window.
    window: WlSurface,
    /// Another app that shares.
    other: Option<Program>,
    /// The memory of the capture that was last taken from.
    memory: Option<File>,
}

pub(super) fn asks(sources: &[Kind], how: How) -> Asks {
    Asks { sources: sources.to_vec(), how, pointer: Pointer::Hidden, max_rate: 0 }
}

pub(super) fn any() -> Asks {
    asks(&[Kind::Screen, Kind::Window], How::Stream)
}

/// The pixels of `frame` in `memory`.
fn pixels(memory: &File, frame: CaptureFrame) -> Vec<u8> {
    let mut bytes = vec![0; (frame.stride * frame.size.1) as usize];
    memory.read_exact_at(&mut bytes, frame.offset.into()).unwrap();
    bytes
}

/// A frame that an app took and gave back.
pub(super) struct Taken {
    pub(super) frame: CaptureFrame,
    changed: Vec<[u32; 4]>,
    pub(super) bytes: Vec<u8>,
}

pub(super) fn reason(told: &[Told]) -> Option<Reason> {
    told.iter().find_map(|told| match told {
        Told::Ended(reason) => Some(*reason),
        _ => None,
    })
}

pub(super) fn token(told: &[Told]) -> String {
    let token = told.iter().find_map(|told| match told {
        Told::Chosen { token, .. } => Some(token.clone()),
        _ => None,
    });
    token.expect("nothing was chosen")
}

pub(super) fn frames(told: &[Told]) -> Vec<CaptureFrame> {
    let frame = |told: &Told| match told {
        Told::Frame(frame) => Some(*frame),
        _ => None,
    };
    told.iter().filter_map(frame).collect()
}

fn memory(told: Vec<Told>) -> Option<OwnedFd> {
    told.into_iter().find_map(|told| match told {
        Told::Memory { memory, .. } => Some(memory),
        _ => None,
    })
}

impl Sharing {
    /// An app of whose permission bundled says `stands`.
    pub(super) fn that(stands: State) -> Sharing {
        Sharing::of(Meeting::new(), stands)
    }

    /// The app of `meeting`, of whose permission bundled says `stands`.
    pub(super) fn of(mut meeting: Meeting, stands: State) -> Sharing {
        meeting.bundled_says(state(Permission::ScreenCapture, stands));
        let captures = meeting.world.ask(&meeting.program, |client| client.captures().unwrap());
        let window = meeting.world.desktop.surfaces().swap_remove(0);
        Sharing { meeting, captures, window, other: None, memory: None }
    }

    pub(super) fn new() -> Sharing {
        Sharing::that(State::Granted)
    }

    pub(super) fn settle(&mut self) {
        let Meeting { world, program, .. } = &mut self.meeting;
        for _ in 0..2 {
            for program in self.other.iter().chain([&*program]) {
                world.ask(program, |client| client.caught_up().unwrap());
            }
            world.settle();
        }
    }

    /// Asks with what the person just did.
    pub(super) fn picks(&mut self, asks: &Asks) -> Capture {
        let serial = self.meeting.press();
        self.picks_with(asks, serial)
    }

    pub(super) fn picks_with(&mut self, asks: &Asks, serial: u32) -> Capture {
        let capture = self.captures.pick(asks, serial).unwrap();
        self.settle();
        capture
    }

    pub(super) fn restores(&mut self, token: &str) -> Capture {
        let serial = self.meeting.press();
        let capture = self.captures.restore(token, Pointer::Drawn, 0, serial).unwrap();
        self.settle();
        capture
    }

    /// The capture that waits for the person.
    pub(super) fn waits(&mut self) -> Option<ObjectId> {
        self.meeting.world.desktop.captures().picking().map(|picking| picking.object.clone())
    }

    /// The app's own window.
    pub(super) fn window(&self) -> Source {
        Source::Window(self.window.id())
    }

    /// The person picks the app's own window for `asks`.
    pub(super) fn streams(&mut self, asks: &Asks) -> (Capture, ObjectId) {
        let window = self.window();
        self.streams_of(asks, window)
    }

    /// The person picks `source` for `asks`.
    pub(super) fn streams_of(&mut self, asks: &Asks, source: Source) -> (Capture, ObjectId) {
        let capture = self.picks(asks);
        let object = self.waits().unwrap();
        self.meeting.world.desktop.picks(source);
        self.settle();
        (capture, object)
    }

    /// The app draws its window anew, all of one `shade`.
    pub(super) fn paints(&mut self, shade: u8) {
        let Meeting { world, program, .. } = &mut self.meeting;
        world.ask(program, move |client| client.repaint(shade).unwrap());
        self.meeting.world.settle();
    }

    /// The app's window as it is drawn at once and whole.
    pub(super) fn shows_window(&mut self) -> Vec<u8> {
        self.meeting.world.desktop.window_alone(&self.window).unwrap().bytes
    }

    /// The last frame that the app was told of, which it gives back.
    pub(super) fn takes(&mut self, capture: &Capture) -> Taken {
        let mut memory = self.memory.take();
        let taken = self.takes_from(capture, &mut memory);
        self.memory = memory;
        taken
    }

    /// The same of one capture of several, whose `memory` is its own.
    pub(super) fn takes_from(&mut self, capture: &Capture, memory: &mut Option<File>) -> Taken {
        self.next_from(capture, memory).expect("no frame came")
    }

    fn next_from(&mut self, capture: &Capture, memory: &mut Option<File>) -> Option<Taken> {
        let mut told = self.told(capture);
        let frame = *frames(&told).last()?;
        let changed = told.iter().filter_map(|told| match told {
            Told::Changed(area) => Some(*area),
            _ => None,
        });
        let changed = changed.collect();
        if let Some(at) = told.iter().rposition(|told| matches!(told, Told::Memory { .. }))
            && let Told::Memory { memory: given, .. } = told.remove(at)
        {
            *memory = Some(File::from(given));
        }
        let bytes = pixels(memory.as_ref().unwrap(), frame);
        for frame in frames(&told) {
            capture.release(frame.number).unwrap();
        }
        self.settle();
        Some(Taken { frame, changed, bytes })
    }

    /// The first screen.
    pub(super) fn screen(&mut self) -> Source {
        let windows = &self.meeting.world.desktop.shell().windows;
        Source::Screen(windows.screens()[0].0.clone())
    }

    /// The first screen as others may see it, drawn at once and whole.
    pub(super) fn shows_screen(&mut self) -> Vec<u8> {
        self.meeting.world.desktop.as_shared().unwrap().remove(0).bytes
    }

    pub(super) fn told(&mut self, capture: &Capture) -> Vec<Told> {
        self.settle();
        capture.told()
    }
}

#[test]
fn an_app_that_may_not_capture_gets_no_picker() {
    for stands in [State::NotAsked, State::Denied, State::Undeclared] {
        let mut sharing = Sharing::that(stands);
        let capture = sharing.picks(&any());
        assert_eq!(sharing.waits(), None, "{stands:?}");
        assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotAllowed), "{stands:?}");
    }
    // One of the person's own programs is no app, and nobody may ask for it.
    let mut sharing = Sharing::new();
    let own = sharing.meeting.world.program();
    let capture = sharing.meeting.world.ask(&own, |client| {
        let capture = client.captures().unwrap().pick(&any(), 0).unwrap();
        client.caught_up().unwrap();
        capture
    });
    assert_eq!(reason(&capture.told()), Some(Reason::NotAllowed));
    assert_eq!(sharing.waits(), None);
}

#[test]
fn an_app_that_captures_without_the_person_s_press_gets_no_picker() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks_with(&any(), 0);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow));
    // A number it makes up.
    let serial = sharing.meeting.press();
    let capture = sharing.picks_with(&any(), serial.wrapping_add(1000));
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow));
    // A press that it captured with before.
    let first = sharing.picks_with(&any(), serial);
    assert!(sharing.waits().is_some());
    first.stop().unwrap();
    sharing.settle();
    assert_eq!(sharing.waits(), None, "the picker goes with the capture");
    let capture = sharing.picks_with(&any(), serial);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow));
    assert_eq!(sharing.waits(), None);
}

#[test]
fn the_person_s_yes_to_the_question_counts_once_and_a_no_never() {
    // "Don't allow" is the last button, and "Allow" the first.
    for (button, stands, first) in
        [(2, State::Denied, Some(Reason::NotAllowed)), (0, State::Granted, None)]
    {
        let mut sharing = Sharing::that(State::NotAsked);
        let serial = sharing.meeting.press();
        sharing.meeting.asks(SCREEN, serial);
        assert!(sharing.meeting.card());
        sharing.meeting.world.answers(Spot::Button(button));
        sharing.meeting.bundled_says(state(Permission::ScreenCapture, stands));
        let capture = sharing.picks_with(&any(), 0);
        assert_eq!(reason(&sharing.told(&capture)), first);
        assert_eq!(sharing.waits().is_some(), first.is_none());
        let _ = capture.stop();
        sharing.settle();
        let again = sharing.picks_with(&any(), 0);
        assert!(reason(&sharing.told(&again)).is_some(), "it counts once");
    }
    let permissions = |sharing: &mut Sharing, after: u64| {
        let now = monotonic_ns() + after;
        let permissions = sharing.meeting.world.desktop.permissions();
        permissions.take_yes(now, 0, Permission::ScreenCapture).is_some()
    };
    let mut sharing = Sharing::that(State::NotAsked);
    let serial = sharing.meeting.press();
    sharing.meeting.asks(SCREEN, serial);
    sharing.meeting.world.answers(Spot::Button(0));
    assert!(!permissions(&mut sharing, 6 * SECOND), "it is long over");
}

#[test]
fn the_person_s_yes_is_over_with_the_desktop_out_of_sight_and_with_a_press_that_was_used() {
    type Between = fn(&mut Sharing);
    let between: [(&str, Between); 4] = [
        ("the lock", |sharing| {
            for locked in [true, false] {
                let now = sharing.meeting.world.now();
                sharing.meeting.world.desktop.lock(locked, now);
            }
        }),
        ("another session in front", |sharing| {
            for lent in [false, true] {
                sharing.meeting.world.kernel.borrow_mut().lend(lent);
                sharing.meeting.world.settle();
            }
        }),
        ("bundled went away", |sharing| {
            for linked in [false, true] {
                sharing.meeting.world.desktop.permissions().set_linked(linked);
            }
            let (id, name) = (MEETING.to_owned(), "Meeting".to_owned());
            sharing.meeting.bundled_says(Says::Run { process: 0, id, name });
            sharing.meeting.bundled_says(state(Permission::ScreenCapture, State::Granted));
        }),
        ("a press that it captured with", |sharing| {
            let capture = sharing.picks(&any());
            assert!(sharing.waits().is_some());
            capture.stop().unwrap();
            sharing.settle();
        }),
    ];
    for (what, goes_by) in between {
        let mut sharing = Sharing::that(State::NotAsked);
        let serial = sharing.meeting.press();
        sharing.meeting.asks(SCREEN, serial);
        sharing.meeting.world.answers(Spot::Button(0));
        sharing.meeting.bundled_says(state(Permission::ScreenCapture, State::Granted));
        goes_by(&mut sharing);
        let capture = sharing.picks_with(&any(), 0);
        assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow), "{what}");
        assert_eq!(sharing.waits(), None, "{what}");
    }
}

#[test]
fn nobody_captures_while_the_session_is_locked_or_not_in_front() {
    let mut sharing = Sharing::new();
    let serial = sharing.meeting.press();
    sharing.meeting.world.kernel.borrow_mut().lend(false);
    sharing.meeting.world.settle();
    let capture = sharing.picks_with(&any(), serial);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow));
    let mut sharing = Sharing::new();
    let serial = sharing.meeting.press();
    let now = sharing.meeting.world.now();
    sharing.meeting.world.desktop.lock(true, now);
    let capture = sharing.picks_with(&any(), serial);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow));
}

#[test]
fn the_person_picks_one_thing_at_a_time_and_an_app_has_four_at_the_most() {
    let mut sharing = Sharing::new();
    let first = sharing.picks(&any());
    let second = sharing.picks(&any());
    assert_eq!(reason(&sharing.told(&second)), Some(Reason::NotNow));
    assert_eq!(reason(&sharing.told(&first)), None);
    first.stop().unwrap();
    sharing.settle();
    let mut kept: Vec<_> = (0..4).map(|_| sharing.streams(&any())).collect();
    let more = sharing.picks(&any());
    assert_eq!(reason(&sharing.told(&more)), Some(Reason::NotNow));
    assert_eq!(sharing.meeting.world.desktop.captures().sources().count(), 4);
    kept.pop().unwrap().0.stop().unwrap();
    let another = sharing.picks(&any());
    assert_eq!(reason(&sharing.told(&another)), None);
}

#[test]
fn numbers_that_the_protocol_does_not_name_end_the_connection() {
    let bad = [asks(&[], How::Picture), asks(&[Kind::Area], How::Stream)];
    for bad in bad {
        let sharing = &mut Sharing::new();
        let _capture = sharing.captures.pick(&bad, 0).unwrap();
        let Meeting { world, program, .. } = &mut sharing.meeting;
        assert!(world.ask(program, |client| client.caught_up().is_err()), "{bad:?}");
    }
    for bad in ["", "0123", &"G".repeat(64), &"0".repeat(65)] {
        let sharing = &mut Sharing::new();
        let _capture = sharing.captures.restore(bad, Pointer::Drawn, 0, 0).unwrap();
        let Meeting { world, program, .. } = &mut sharing.meeting;
        assert!(world.ask(program, |client| client.caught_up().is_err()), "{bad}");
    }
}

#[test]
fn a_program_that_keeps_every_capture_it_was_refused_is_let_go() {
    let sharing = &mut Sharing::new();
    // Nothing the person did leads to these, so each ends at once.
    for turn in 0..100 {
        let capture = sharing.picks_with(&any(), 0);
        assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow), "{turn}");
        capture.stop().unwrap();
    }
    sharing.settle();
    let kept: Vec<Capture> = (0..64).map(|_| sharing.picks_with(&any(), 0)).collect();
    assert_eq!(reason(&sharing.told(&kept[63])), Some(Reason::NotNow));
    let _one_more = sharing.captures.pick(&any(), 0).unwrap();
    let Meeting { world, program, .. } = &mut sharing.meeting;
    assert!(world.ask(program, |client| client.caught_up().is_err()));
}

#[test]
fn a_token_streams_the_same_again_once_and_for_no_other_app() {
    let mut sharing = Sharing::new();
    let guess = sharing.restores(&"0".repeat(64));
    assert_eq!(reason(&sharing.told(&guess)), Some(Reason::Gone));
    let (capture, _) = sharing.streams(&any());
    let first = token(&sharing.told(&capture));
    capture.stop().unwrap();
    // Without a press it is worth nothing, and is not used up.
    let capture = sharing.captures.restore(&first, Pointer::Drawn, 0, 0).unwrap();
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::NotNow));
    let again = sharing.restores(&first);
    let second = token(&sharing.told(&again));
    assert_ne!(first, second);
    let window = sharing.window();
    let captures = sharing.meeting.world.desktop.captures();
    assert!(captures.sources().map(|(.., source)| source).eq([&window]));
    let used = sharing.restores(&first);
    assert_eq!(reason(&sharing.told(&used)), Some(Reason::Gone));
    // What the person took back is not had again with a token of before.
    for stands in [State::Denied, State::Granted] {
        sharing.meeting.bundled_says(state(Permission::ScreenCapture, stands));
    }
    let late = sharing.restores(&second);
    assert_eq!(reason(&sharing.told(&late)), Some(Reason::Gone));
}

#[test]
fn a_capture_and_a_picker_end_at_once_with_what_let_them_be() {
    type End = fn(&mut Meeting);
    let ends: [(End, Reason); 4] = [
        (
            |meeting| {
                let now = meeting.world.now();
                meeting.world.desktop.lock(true, now);
            },
            Reason::Away,
        ),
        (
            |meeting| {
                meeting.world.kernel.borrow_mut().lend(false);
                meeting.world.settle();
            },
            Reason::Away,
        ),
        (
            |meeting| meeting.bundled_says(state(Permission::ScreenCapture, State::Denied)),
            Reason::TakenBack,
        ),
        (
            |meeting| {
                meeting.world.desktop.permissions().set_linked(false);
                meeting.world.settle();
            },
            Reason::TakenBack,
        ),
    ];
    for (end, why) in ends {
        let mut sharing = Sharing::new();
        let (stream, _) = sharing.streams(&any());
        let picker = sharing.picks(&any());
        assert_eq!(frames(&sharing.told(&stream)).len(), 1);
        end(&mut sharing.meeting);
        let captures = sharing.meeting.world.desktop.captures();
        assert_eq!((captures.sources().count(), captures.picking().is_some()), (0, false));
        sharing.paints(3);
        let told = sharing.told(&stream);
        assert_eq!((reason(&told), frames(&told)), (Some(why), Vec::new()));
        assert_eq!(reason(&sharing.told(&picker)), Some(why));
    }
}

#[test]
fn an_app_can_only_read_the_frames_and_has_two_at_the_most() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let told = sharing.told(&capture);
    let [first] = frames(&told)[..] else { panic!("{told:?}") };
    let memory = File::from(memory(told).unwrap());
    assert!(is_sealed(memory.as_fd()));
    assert!(memory.write_at(&[0], 0).is_err());
    assert!(memory.set_len(0).is_err());
    let (one, two) = (pixels(&memory, first), sharing.shows_window());
    assert_eq!(one, two);
    // Two more pictures, and it has room for one.
    sharing.paints(8);
    let told = sharing.told(&capture);
    let [second] = frames(&told)[..] else { panic!("{told:?}") };
    let two = pixels(&memory, second);
    assert_ne!(one, two);
    sharing.paints(9);
    assert!(sharing.told(&capture).is_empty());
    assert!(
        sharing.meeting.world.desktop.captures().due((0.0, 0.0).into()).is_none(),
        "it holds nothing up"
    );
    assert_eq!((pixels(&memory, first), pixels(&memory, second)), (one, two.clone()));
    // It gives back one that it does not have, and then one that it has:
    // the frame it gets is the newest.
    capture.release(77).unwrap();
    assert!(sharing.told(&capture).is_empty());
    capture.release(first.number).unwrap();
    let told = sharing.told(&capture);
    let [third] = frames(&told)[..] else { panic!("{told:?}") };
    assert_eq!(pixels(&memory, third), sharing.shows_window());
    assert_eq!(pixels(&memory, second), two);
}

#[test]
fn a_frame_comes_only_when_what_is_captured_changed_and_says_where() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let mut had = sharing.takes(&capture);
    assert_eq!(had.changed, [[0, 0, had.frame.size.0, had.frame.size.1]]);
    assert!(sharing.told(&capture).is_empty());
    // Another window comes in front of it and covers it.
    let other = sharing.meeting.world.program();
    sharing.meeting.world.show(&other, (640, 480), 3);
    sharing.settle();
    let told = sharing.told(&capture);
    // The frame of a window that is not worked in is another, and its
    // contents are not.
    if let Some(frame) = frames(&told).last() {
        capture.release(frame.number).unwrap();
        sharing.settle();
    }
    sharing.told(&capture);
    sharing.paints(8);
    had = sharing.takes(&capture);
    let (width, height) = had.frame.size;
    let area = |[_, _, w, h]: &[u32; 4]| w * h;
    assert!(had.changed.iter().map(area).max().unwrap() >= 320 * 200);
    assert!(!had.changed.contains(&[0, 0, width, height]), "the title bar stayed as it was");
    assert_eq!(had.bytes, sharing.shows_window(), "what covers it is not in it");
}

#[test]
fn a_window_is_followed_as_it_grows_and_is_minimized_until_it_closes() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let first = sharing.takes(&capture);
    let grows = |client: &mut Client| client.show_color((400, 300), [1, 2, 3, 255]).unwrap();
    sharing.meeting.world.ask(&sharing.meeting.program, grows);
    sharing.meeting.world.settle();
    let grown = sharing.takes(&capture);
    assert_eq!(grown.frame.size.0, first.frame.size.0 + 80);
    assert_eq!(grown.frame.size.1, first.frame.size.1 + 100);
    assert_eq!(grown.bytes, sharing.shows_window());
    let window = sharing.meeting.world.desktop.shell_mut().active().unwrap().clone();
    sharing.meeting.world.desktop.shell_mut().minimize(&window);
    sharing.meeting.world.settle();
    let told = sharing.told(&capture);
    assert_eq!(reason(&told), None);
    for frame in frames(&told) {
        capture.release(frame.number).unwrap();
    }
    sharing.settle();
    // It is drawn while it does not show.
    sharing.paints(10);
    assert_eq!(sharing.takes(&capture).bytes, sharing.shows_window());
    // It ends though the app has two frames and takes no more.
    for shade in [12, 13] {
        sharing.paints(shade);
        assert_eq!(frames(&sharing.told(&capture)).len(), 1);
    }
    sharing.meeting.world.ask(&sharing.meeting.program, |client| client.close_window().unwrap());
    sharing.meeting.world.settle();
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Gone));
}

#[test]
fn a_window_that_hides_what_it_shows_is_a_plate_from_the_next_frame_on() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let shown = sharing.takes(&capture);
    let shell = sharing.meeting.world.desktop.shell_mut();
    shell.windows.kept_out.insert(MEETING.to_owned());
    shell.changed.windows = true;
    sharing.meeting.world.settle();
    let plate = sharing.takes(&capture);
    assert_eq!(plate.frame.size, shown.frame.size);
    let colors = |bytes: &[u8]| {
        let all: BTreeSet<[u8; 4]> = bytes.as_chunks::<4>().0.iter().copied().collect();
        all.len()
    };
    assert!(colors(&plate.bytes) * 4 < colors(&shown.bytes), "it is a plate");
    // What it draws beneath the plate brings no frame.
    sharing.paints(11);
    assert!(sharing.told(&capture).is_empty());
}

#[test]
fn a_screen_is_streamed_as_others_may_see_it_with_the_pointer_where_it_is_wanted() {
    for wants in [Pointer::Drawn, Pointer::Hidden, Pointer::Beside] {
        let mut sharing = Sharing::new();
        sharing.meeting.world.point(100, 80);
        sharing.meeting.world.settle();
        let screen = sharing.screen();
        let (capture, _) = sharing.streams_of(&Asks { pointer: wants, ..any() }, screen);
        let had = sharing.takes(&capture);
        let still = sharing.meeting.world.desktop.as_shared().unwrap().remove(0);
        assert_eq!(had.frame.size, still.size);
        assert_eq!(had.bytes == still.bytes, wants != Pointer::Drawn, "{wants:?}");
        let told = sharing.told(&capture);
        assert!(told.is_empty(), "{wants:?}: {told:?}");
        sharing.meeting.world.point(300, 200);
        sharing.meeting.world.settle();
        let told = sharing.told(&capture);
        match wants {
            Pointer::Hidden => assert!(frames(&told).is_empty(), "{told:?}"),
            Pointer::Drawn => assert!(!frames(&told).is_empty()),
            Pointer::Beside => {
                let at = told.iter().rev().find_map(|told| match told {
                    Told::Pointer(at) => Some(*at),
                    _ => None,
                });
                assert_eq!(at, Some(Some((300, 200))));
            }
        }
    }
}

#[test]
fn a_picture_of_an_area_is_one_frame_and_has_no_token() {
    let mut sharing = Sharing::new();
    let name = sharing.meeting.world.desktop.shell_mut().windows.screens()[0].0.clone();
    let area = Rectangle::new((30, 40).into(), (80, 20).into());
    let asks = asks(&[Kind::Area], How::Picture);
    let (capture, _) = sharing.streams_of(&asks, Source::Area(name, area));
    let told = sharing.told(&capture);
    assert!(matches!(&told[0], Told::Chosen { source: Kind::Area, token } if token.is_empty()));
    assert_eq!(reason(&told), Some(Reason::Done));
    let [frame] = frames(&told)[..] else { panic!("{told:?}") };
    let had = pixels(&File::from(memory(told).unwrap()), frame);
    let still = sharing.meeting.world.desktop.as_shared().unwrap().remove(0);
    let rows = (40..60).map(|y| (y * still.size.0 as usize + 30) * 4);
    let of_screen: Vec<u8> = rows.flat_map(|at| still.bytes[at..at + 320].to_vec()).collect();
    assert_eq!((frame.size, had), ((80, 20), of_screen));
    // A screen that there is not.
    let gone = Source::Screen("HDMI-9".to_owned());
    let (capture, _) = sharing.streams_of(&any(), gone);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Gone));
}

#[test]
fn a_frame_comes_no_sooner_than_the_app_wants_one_and_the_last_is_not_lost() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&Asks { max_rate: 1, ..any() });
    let first = sharing.takes(&capture);
    sharing.paints(8);
    let told = sharing.told(&capture);
    let soon = sharing.meeting.world.now() < first.frame.time_ns + SECOND / 2;
    assert!(!soon || frames(&told).is_empty(), "{told:?}");
    sharing.meeting.world.kernel.borrow_mut().pass(SECOND);
    sharing.meeting.world.settle();
    let had = if frames(&told).is_empty() { sharing.told(&capture) } else { told };
    assert_eq!(frames(&had).len(), 1);
}

#[test]
fn a_window_that_the_person_moves_is_captured_as_before_and_the_screen_as_it_shows() {
    let mut sharing = Sharing::new();
    let (window, _) = sharing.streams(&any());
    let screen = sharing.screen();
    let (screen, _) = sharing.streams_of(&any(), screen);
    let (mut of_window, mut of_screen) = (None, None);
    let still = sharing.takes_from(&window, &mut of_window);
    let mut before = sharing.takes_from(&screen, &mut of_screen).bytes;
    let (_, (left, top)) = framed((320, 200));
    sharing.meeting.world.point(left + 100, top + 15);
    sharing.meeting.world.button(BTN_LEFT, true);
    for step in 1..6 {
        sharing.meeting.world.point(left + 100 + 9 * step, top + 15 + 40 * step);
        sharing.meeting.world.settle();
        let shown = sharing.takes_from(&screen, &mut of_screen);
        assert!(shown.bytes == sharing.shows_screen(), "step {step}");
        assert!(shown.bytes != before, "it moved");
        assert!(shown.changed.iter().map(|[_, _, w, h]| w * h).sum::<u32>() < 1024 * 768 / 2);
        before = shown.bytes;
        assert!(sharing.told(&window).is_empty(), "nothing in the window changed");
    }
    // What it draws on the way is in both.
    sharing.paints(9);
    let moved = sharing.takes_from(&window, &mut of_window);
    assert_eq!(moved.frame.size, still.frame.size);
    assert!(moved.bytes == sharing.shows_window());
    assert!(sharing.takes_from(&screen, &mut of_screen).bytes == sharing.shows_screen());
    sharing.meeting.world.button(BTN_LEFT, false);
    sharing.meeting.world.settle();
    assert_eq!((reason(&sharing.told(&window)), reason(&sharing.told(&screen))), (None, None));
}

#[test]
fn two_apps_that_share_at_once_hold_each_other_up_in_nothing_but_the_picking() {
    let mut sharing = Sharing::new();
    let first = sharing.picks(&any());
    // The second is another app, with the keyboard and a press of its own.
    let world = &mut sharing.meeting.world;
    let notes = world.program_as(app("org.lantern.notes"));
    world.show(&notes, (200, 100), 5);
    let captures = world.ask(&notes, |client| client.captures().unwrap());
    sharing.other = Some(notes);
    let picks = |sharing: &mut Sharing| {
        sharing.meeting.world.tap(KEY_A);
        sharing.settle();
        let notes = sharing.other.as_ref().unwrap();
        let serial = sharing.meeting.world.ask(notes, |client| client.input_serial().unwrap());
        let capture = captures.pick(&any(), serial).unwrap();
        sharing.settle();
        capture
    };
    let early = picks(&mut sharing);
    assert_eq!(reason(&early.told()), Some(Reason::NotNow));
    let (window, screen) = (sharing.window(), sharing.screen());
    sharing.meeting.world.desktop.picks(window);
    let second = picks(&mut sharing);
    sharing.meeting.world.desktop.picks(screen);
    let (mut of_first, mut of_second) = (None, None);
    sharing.takes_from(&first, &mut of_first);
    sharing.takes_from(&second, &mut of_second);
    // The first gives back none of its frames, and the second goes on.
    for shade in 20..26 {
        sharing.paints(shade);
        assert!(sharing.takes_from(&second, &mut of_second).bytes == sharing.shows_screen());
    }
    assert_eq!(frames(&sharing.told(&first)).len(), 2);
    first.stop().unwrap();
    sharing.paints(30);
    assert!(sharing.takes_from(&second, &mut of_second).bytes == sharing.shows_screen());
    let bundles = |(_, bundle, _): (&ObjectId, &str, &Source)| bundle.to_owned();
    let all: Vec<_> = sharing.meeting.world.desktop.captures().sources().map(bundles).collect();
    assert_eq!(all, ["org.lantern.notes"]);
}

#[test]
fn what_the_magnifier_makes_larger_is_streamed_as_large_as_it_is() {
    let mut sharing = Sharing::new();
    sharing.meeting.world.point(600, 400);
    sharing.meeting.world.settle();
    let (screen, asks) = (sharing.screen(), Asks { pointer: Pointer::Beside, ..any() });
    let (screen, _) = sharing.streams_of(&asks, screen);
    let (window, _) = sharing.streams(&any());
    let (mut of_screen, mut of_window) = (None, None);
    let before = sharing.takes_from(&screen, &mut of_screen);
    let alone = sharing.takes_from(&window, &mut of_window);
    set(&mut sharing.meeting.world, r#"{"magnifier": {"on": true, "smooth": false}}"#);
    sharing.paints(50);
    let mut with = [before, alone];
    while let Some(next) = sharing.next_from(&screen, &mut of_screen) {
        assert_eq!(next.frame.size, with[0].frame.size);
        with[0] = next;
    }
    while let Some(next) = sharing.next_from(&window, &mut of_window) {
        assert_eq!(next.frame.size, with[1].frame.size);
        with[1] = next;
    }
    // windowd's own frame of the window is drawn for the person's larger
    // pixels meanwhile. What the program drew is as it was, in its place.
    let (layout, corner) = framed((320, 200));
    let (x, y) = (layout.content.x, layout.content.y);
    let content = |of: &Taken, (x, y): (i32, i32)| -> Vec<u8> {
        let rows = (y..y + 200).map(|y| y as usize * of.frame.stride as usize + x as usize * 4);
        rows.flat_map(|at| of.bytes[at..at + 320 * 4].to_vec()).collect()
    };
    let plain = |bytes: Vec<u8>| bytes.chunks(4).all(|pixel| pixel == [50, 50, 50, 255]);
    assert!(plain(content(&with[0], (corner.0 + x, corner.1 + y))));
    assert!(plain(content(&with[1], (x, y))));
    // The view goes with the pointer, which is where it is on the desktop,
    // and nothing else of the picture changes for that.
    sharing.meeting.world.point(1000, 700);
    sharing.meeting.world.settle();
    let told = sharing.told(&screen);
    assert!(told.iter().any(|told| matches!(told, Told::Pointer(Some((1000, 700))))), "{told:?}");
    assert!(!told.iter().any(|told| matches!(told, Told::Changed(_))), "{told:?}");
    assert!(sharing.told(&window).is_empty());
}

#[test]
fn the_pointer_in_a_picture_stays_as_it_is_while_something_else_changes() {
    let mut sharing = Sharing::new();
    sharing.meeting.world.point(100, 80);
    sharing.meeting.world.settle();
    let screen = sharing.screen();
    let (capture, _) = sharing.streams_of(&Asks { pointer: Pointer::Drawn, ..any() }, screen);
    let first = sharing.takes(&capture);
    let about = |of: &Taken| -> Vec<u8> {
        let rows = (60..140).map(|y| (y * of.frame.stride + 80 * 4) as usize);
        rows.flat_map(|at| of.bytes[at..at + 80 * 4].to_vec()).collect()
    };
    for shade in 40..45 {
        sharing.paints(shade);
        let next = sharing.takes(&capture);
        assert!(about(&next) == about(&first), "{shade}");
        assert!(next.bytes != first.bytes);
    }
}

#[test]
fn a_hundred_captures_that_ended_leave_windowd_nothing_to_hold() {
    let mut sharing = Sharing::new();
    let mut kept = Vec::new();
    for turn in 0..100 {
        let (capture, _) = sharing.streams(&any());
        let told = sharing.told(&capture);
        assert_eq!(frames(&told).len(), 1, "turn {turn}");
        // The app keeps what it was given, whichever way the capture ends.
        kept.push(File::from(memory(told).unwrap()));
        if turn % 2 == 0 {
            capture.stop().unwrap();
        } else {
            let object = sharing.meeting.world.desktop.captures().sources().next();
            let object = object.unwrap().0.clone();
            sharing.meeting.world.desktop.captures().end(&object, Reason::Gone);
        }
        sharing.settle();
    }
    assert_eq!(sharing.meeting.world.desktop.captures().sources().count(), 0);
    // This process is the app too, which holds a descriptor of each and has
    // mapped none.
    let node = |file: &File| file.metadata().unwrap().ino();
    let nodes: BTreeSet<u64> = kept.iter().map(node).collect();
    assert_eq!(nodes.len(), 100);
    let process = if cfg!(target_os = "radix") { "/processes" } else { "/proc" };
    let process = Path::new(process).join(std::process::id().to_string());
    let maps = std::fs::read_to_string(process.join("maps")).unwrap();
    let mapped = maps.lines().filter_map(|line| line.split_whitespace().nth(4)?.parse().ok());
    assert_eq!(mapped.filter(|node: &u64| nodes.contains(node)).count(), 0);
    let open = nodes_open(&process);
    assert_eq!(open.iter().filter(|node| nodes.contains(node)).count(), 100);
}

/// The node of each descriptor of the process whose folder is `process`.
#[cfg(target_os = "radix")]
fn nodes_open(process: &Path) -> Vec<u64> {
    let files = std::fs::read_to_string(process.join("files")).unwrap();
    let descriptors = files.lines().filter(|line| line.starts_with("fd="));
    let node = |line: &str| line.split(' ').find_map(|word| word.strip_prefix("id="))?.parse().ok();
    descriptors.filter_map(node).collect()
}

/// The node of each descriptor of the process whose folder is `process`.
#[cfg(not(target_os = "radix"))]
fn nodes_open(process: &Path) -> Vec<u64> {
    let node = |entry: std::io::Result<std::fs::DirEntry>| {
        Some(std::fs::metadata(entry.ok()?.path()).ok()?.ino())
    };
    std::fs::read_dir(process.join("fd")).unwrap().filter_map(node).collect()
}

#[test]
fn an_app_s_captures_go_with_it() {
    let mut sharing = Sharing::new();
    let (capture, _) = sharing.streams(&any());
    let picker = sharing.picks(&any());
    let Sharing { meeting: Meeting { mut world, program, permissions }, captures, .. } = sharing;
    drop((program, permissions, captures, capture, picker));
    world.settle();
    assert_eq!(world.desktop.captures().sources().count(), 0);
    assert!(world.desktop.captures().picking().is_none());
}
