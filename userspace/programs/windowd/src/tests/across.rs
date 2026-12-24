// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags from one program into another (ADR 1227): what the program under
//! the pointer is told, that it reads nothing before the drop, how files go
//! by a ticket, and the picture under the pointer.

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTCTRL};
use window_protocols::client::DragTold;
use window_protocols::drag::{FILES_KIND, FILES_TO_CHANGE, Held, OWN_KIND};
use window_test::{Client, Heard, KINDS, Picture, Surface, Takes};

use super::clipboard::serves;
use super::dragged::of_drag;
use super::who::app;
use super::{PATIENCE, Program, World, middle};
use crate::clients::Kind;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// A picture with nothing see-through, and its corner off the pointer.
const PICTURE: Picture = Picture { size: (40, 24), seed: 50, corner: (12, 8) };

/// Every kind of data a program drags files with.
const FILES: &[&str] = &[OWN_KIND, FILES_KIND, FILES_TO_CHANGE, "text/uri-list", "text/plain"];

/// Two programs on one screen, and the drag of the first.
struct Two {
    world: World,
    /// The program that drags, whose window is in front.
    from: Program,
    /// The other, whose window shows 32 points further right and down.
    into: Program,
}

/// Where on the screen a part of the other's window shows.
fn on_the_other() -> (i32, i32) {
    let (left, top) = middle(SIZE);
    (left as i32 + 340, top as i32 + 180)
}

impl Two {
    fn new(from: Kind, into: Kind) -> Two {
        let mut world = World::one_screen();
        let from = world.window_of(from, 7);
        let into = world.window_of(into, 8);
        world.ask(&into, Client::keep_drops);
        Two { world, from, into }
    }

    /// Starts a drag with `kinds` from the first one's window, and
    /// `picture` under the pointer.
    fn drags(&mut self, kinds: &'static [&'static str], picture: Option<Picture>) {
        let (left, top) = middle(SIZE);
        self.world.drags_as(&self.from, (left + 4, top + 100), (kinds, picture));
        assert_eq!(self.world.next_of_drag(&self.from), Heard::DragEnter(4.0, 100.0));
        self.world.told(&self.into);
    }

    /// Takes the drag over the other's window, which says how it takes it.
    fn goes_over(&mut self) {
        let (x, y) = on_the_other();
        self.world.point(x, y);
        self.world.settle();
        self.world.pongs(&self.into);
    }

    /// Lets go there.
    fn drops(&mut self) {
        self.world.button(BTN_LEFT, false);
        self.world.settle();
    }

    /// The kinds of data the other is told that the drag over it has.
    fn kinds(&mut self) -> Option<Vec<String>> {
        self.world.ask(&self.into, |client| client.drag_kinds().unwrap())
    }

    /// What the other reads of the kind `kind`, which the first writes if
    /// it is asked to.
    fn reads(&mut self, kind: &'static str, served: bool) -> String {
        if served {
            serves(&self.from);
        }
        self.world.ask(&self.into, move |client| client.read_drag(kind, PATIENCE).unwrap())
    }

    /// The kinds of data that the first was asked for since.
    fn asked_for(&mut self) -> Vec<String> {
        self.world.ask(&self.from, |client| client.asked_for().unwrap())
    }

    /// What the other heard of drags beside the drags.
    fn told(&mut self) -> Vec<DragTold> {
        self.world.ask(&self.into, |client| client.drags_told().unwrap())
    }
}

#[test]
fn a_drag_is_dropped_on_another_program_which_reads_it_only_then() {
    let mut two = Two::new(Kind::Own, app("org.example.draw"));
    two.drags(&KINDS, None);
    two.goes_over();
    assert_eq!(two.world.next_of_drag(&two.from), Heard::DragLeave);
    assert!(matches!(two.world.next_of_drag(&two.into), Heard::DragEnter(..)));
    assert_eq!(two.kinds().unwrap(), KINDS);
    assert_eq!(two.reads(KINDS[0], false), "");
    assert_eq!(two.asked_for(), [""; 0]);
    two.drops();
    assert_eq!(two.world.next_of_drag(&two.from), Heard::DropPerformed);
    assert_eq!(two.world.next_of_drag(&two.into), Heard::Dropped);
    assert_eq!(two.reads(KINDS[0], true), "carried");
    // The window dropped on has the keyboard, for what it may ask.
    let keys = two.world.ask(&two.into, Client::keyboard_on).unwrap();
    assert_eq!(keys, Some(Surface::Window));
    two.world.ask(&two.into, |client| client.finish_drop().unwrap());
    assert_eq!(two.world.next_of_drag(&two.from), Heard::DragFinished);
}

#[test]
fn another_program_is_told_of_the_kinds_that_are_for_it() {
    let draw = || app("org.example.draw");
    for (from, into, told) in [
        (Kind::Own, draw(), &[FILES_KIND, "text/uri-list", "text/plain"][..]),
        // An app's list of paths would have the other open what the app
        // cannot.
        (draw(), Kind::Own, &[FILES_KIND, "text/plain"]),
        (draw(), app("org.example.notes"), &[FILES_KIND, "text/plain"]),
    ] {
        let mut two = Two::new(from.clone(), into);
        two.drags(FILES, None);
        two.goes_over();
        assert_eq!(two.kinds().unwrap(), told, "from {from:?}");
        two.drops();
        for kind in FILES.iter().filter(|kind| !told.contains(kind)) {
            assert_eq!(two.reads(kind, false), "", "{kind} from {from:?}");
        }
        assert_eq!(two.asked_for(), [""; 0]);
    }
}

#[test]
fn an_elevated_program_takes_part_in_no_drag_with_another() {
    for (from, into) in [(Kind::Own, Kind::Elevated), (Kind::Elevated, Kind::Own)] {
        let mut two = Two::new(from.clone(), into);
        two.drags(&KINDS, None);
        two.goes_over();
        assert_eq!(two.kinds(), None, "from {from:?}");
        two.drops();
        two.world.copy_is_over(&two.from);
        let heard = two.world.told(&two.into);
        assert!(!heard.iter().any(of_drag), "from {from:?}: {heard:?}");
    }
    let mut world = World::one_screen();
    for (kind, hears) in
        [(Kind::Own, true), (app("org.example.draw"), true), (Kind::Elevated, false)]
    {
        let program = world.program_as(kind);
        assert_eq!(world.ask(&program, Client::hear_of_drags).is_ok(), hears);
    }
}

#[test]
fn files_can_be_changed_by_who_they_are_dropped_on_only_with_alt() {
    for (alt, kinds, asked) in [
        (false, FILES, FILES_KIND),
        (true, FILES, FILES_TO_CHANGE),
        // The program they are from does not allow it.
        (true, &[FILES_KIND][..], FILES_KIND),
    ] {
        let mut two = Two::new(Kind::Own, app("org.example.draw"));
        two.drags(kinds, None);
        two.goes_over();
        two.world.key(KEY_LEFTALT, alt);
        two.drops();
        // What is held after the drop says nothing.
        two.world.key(KEY_LEFTALT, !alt);
        assert_eq!(two.reads(FILES_TO_CHANGE, false), "");
        assert_eq!(two.reads(FILES_KIND, true), "carried");
        assert_eq!(two.asked_for(), [asked], "alt {alt}, {kinds:?}");
    }
}

#[test]
fn the_window_under_a_drag_is_told_the_keys_held_and_where_the_picture_is() {
    let mut two = Two::new(Kind::Own, app("org.example.draw"));
    two.world.ask(&two.into, |client| client.hear_of_drags().unwrap());
    two.world.key(KEY_LEFTCTRL, true);
    two.drags(&KINDS, Some(PICTURE));
    assert_eq!(two.told(), []);
    two.goes_over();
    let (ctrl, alt) =
        (Held { ctrl: true, ..Held::default() }, Held { alt: true, ..Held::default() });
    assert_eq!(two.told(), [DragTold::Held(ctrl), DragTold::Picture((12, 8), (40, 24))]);
    two.world.key(KEY_LEFTCTRL, false);
    two.world.key(KEY_LEFTALT, true);
    assert_eq!(two.told(), [DragTold::Held(Held::default()), DragTold::Held(alt)]);
    // Once the drag is elsewhere it hears no key.
    two.world.point(5, 5);
    two.world.key(KEY_LEFTALT, false);
    assert_eq!(two.told(), []);
}

#[test]
fn the_picture_goes_with_the_pointer_and_is_gone_with_the_drag() {
    // One kind has the program draw the picture in its own window itself.
    for (kinds, in_its_own) in [(&KINDS[..], true), (FILES, false)] {
        let mut two = Two::new(Kind::Own, app("org.example.draw"));
        two.drags(kinds, Some(PICTURE));
        two.world.settle();
        let shows = |two: &mut Two, (x, y): (i32, i32)| {
            let (x, y) = ((x + PICTURE.corner.0) as u32, (y + PICTURE.corner.1) as u32);
            [(0, 0), (39, 0), (20, 12), (39, 23)]
                .iter()
                .all(|(dx, dy)| two.world.colour(x + dx, y + dy) == pattern::colour(50, *dx, *dy))
        };
        let (left, top) = middle(SIZE);
        let own = (left as i32 + 4, top as i32 + 100);
        assert_eq!(shows(&mut two, own), in_its_own, "{kinds:?}");
        two.goes_over();
        let over = on_the_other();
        assert!(shows(&mut two, over), "{kinds:?}");
        // Over the desktop, where nothing takes it.
        two.world.point(100, 600);
        two.world.settle();
        assert!(shows(&mut two, (100, 600)), "{kinds:?}");
        assert!(!shows(&mut two, over), "{kinds:?}");
        two.drops();
        assert!(!shows(&mut two, (100, 600)), "{kinds:?}");
    }
}

#[test]
fn a_lock_ends_a_drag() {
    let mut two = Two::new(Kind::Own, app("org.example.draw"));
    two.drags(&KINDS, Some(PICTURE));
    two.goes_over();
    let now = two.world.now();
    two.world.desktop.lock(true, now);
    two.world.copy_is_over(&two.from);
    two.world.desktop.lock(false, now);
    two.drops();
    let heard = two.world.told(&two.into);
    assert!(!heard.contains(&Heard::Dropped), "{heard:?}");
}

#[test]
fn a_window_that_takes_nothing_is_not_dropped_on() {
    let mut two = Two::new(Kind::Own, app("org.example.draw"));
    two.world.ask(&two.into, |client| client.answer_drags(Takes::Nothing).unwrap());
    two.drags(&KINDS, None);
    two.goes_over();
    assert!(matches!(two.world.next_of_drag(&two.into), Heard::DragEnter(..)));
    two.drops();
    two.world.copy_is_over(&two.from);
    assert_eq!(two.world.next_of_drag(&two.into), Heard::DragLeave);
    let keys = two.world.ask(&two.from, Client::keyboard_on).unwrap();
    assert_eq!(keys, Some(Surface::Window));
}
