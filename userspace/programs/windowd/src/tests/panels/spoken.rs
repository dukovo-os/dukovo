// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader and the magnifier hear of a panel: it is a
//! window of desktopd's to them.

use display::loan::reader::Speech;
use display_pattern::pattern;
use window_protocols::reader::Kind;
use window_protocols::shell::SAID_MOST;
use window_test::ReaderTold;
use window_test::panels::{Backdrop, Ink, Keyboard, Layer};
use window_test::{Action, Spot};

use super::{Desk, TASKBAR, is_error, wrong};

use crate::tests::screens::set;
use crate::tests::{Program, World};

/// What `reader` was told since it was last asked, without the trees of
/// windowd's own things.
fn told(world: &mut World, reader: &Program) -> Vec<ReaderTold> {
    world.settle();
    let mut told = world.ask(reader, |client| client.reader_told().unwrap());
    told.retain(|told| !matches!(told, ReaderTold::Tree { window: 0, .. }));
    told
}

/// Shows a taskbar that can have the keyboard, and that desktopd
/// describes.
fn describes(desk: &Desk, world: &mut World) -> usize {
    desk.does(world, |client| {
        let bar = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.behave_panel(bar, Keyboard::OnDemand, Backdrop::None, false)?;
        client.describe_panel(bar)?;
        client.commit_panel(bar)?;
        Ok(bar)
    })
}

#[test]
fn a_panel_that_shows_is_a_window_to_the_reader_whose_tree_names_it() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    let bar = describes(&desk, &mut world);
    let reader = world.reader();
    world.ask(&reader, |client| client.read_desktop().unwrap());
    // The panel does not show yet: the reader hears of the window alone.
    let first = told(&mut world, &reader);
    let is_window = |told: &&ReaderTold| matches!(told, ReaderTold::Window { .. });
    assert_eq!(first.iter().filter(is_window).count(), 1, "{first:?}");
    let wants =
        move |client: &mut window_test::Client| Ok(client.panel_accessible(bar)?.wants_tree());
    assert!(!desk.does(&mut world, wants));
    desk.does(&mut world, move |client| client.draw_panel(bar, Ink::Pattern(2)));
    let came = told(&mut world, &reader);
    let [ReaderTold::Window { id, title, program, kind }, ReaderTold::Speaks { version: 2, .. }] =
        &came[..]
    else {
        panic!("{came:?}");
    };
    let number = *id;
    // The name that the desktop knows it by is no word for a person.
    assert_eq!((&title[..], &program[..], *kind), ("", "", Kind::Own));
    // Its tree is asked for, passed on, and done with.
    assert!(desk.does(&mut world, wants));
    desk.does(&mut world, move |client| client.update_panel(bar, "{}"));
    let tree = told(&mut world, &reader);
    assert!(
        matches!(tree[..], [ReaderTold::Tree { window, size: 2, .. }] if window == number),
        "{tree:?}"
    );
    // It has the keyboard, and what the reader asks of it reaches it.
    world.click(500, 740);
    let keyed = told(&mut world, &reader);
    assert!(matches!(keyed[..], [ReaderTold::Keyboard(id)] if id == number), "{keyed:?}");
    world.ask(&reader, move |client| {
        client.reader().unwrap().act(number, 7, Action::Press).unwrap();
        client.caught_up().unwrap();
    });
    let asked = desk.does(&mut world, move |client| Ok(client.panel_accessible(bar)?.asked()));
    assert!(matches!(&asked[..], [asked] if asked.node == 7), "{asked:?}");
    // It shows no more: it is gone to the reader, and the window has the
    // keyboard.
    desk.does(&mut world, move |client| client.unmap_panel(bar));
    let gone = told(&mut world, &reader);
    assert!(
        matches!(gone[..], [ReaderTold::WindowGone(id), ReaderTold::Keyboard(1)] if id == number),
        "{gone:?}"
    );
}

#[test]
fn what_desktopd_has_the_reader_say_is_said_with_a_window_in_front_and_only_while_it_listens() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    desk.does(&mut world, |client| client.has_said("Nobody hears this", true));
    let reader = world.reader();
    world.ask(&reader, |client| client.read_desktop().unwrap());
    assert_eq!(world.own_words(&reader), [""; 0]);
    desk.does(&mut world, |client| client.has_said("Maps\tis removed", false));
    assert_eq!(world.own_words(&reader), ["Maps is removed"]);
    let long = "é".repeat(SAID_MOST);
    desk.does(&mut world, move |client| client.has_said(&long, false));
    let said = world.own_words(&reader);
    assert_eq!(said, ["é".repeat(SAID_MOST / 2)]);
    // What cannot wait is said by the window server itself.
    world.desktop.read_out();
    desk.does(&mut world, |client| client.has_said("The battery is almost empty", true));
    assert_eq!(world.own_words(&reader), [""; 0]);
    let now = Speech::Now("The battery is almost empty".to_owned());
    assert_eq!(world.desktop.read_out().0, [now]);
}

#[test]
fn the_mark_of_what_the_reader_reads_is_at_its_place_of_a_panel() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let reader = world.reader();
    world.ask(&reader, |client| client.read_desktop().unwrap());
    world.settle();
    let line = |world: &mut World| world.colour(97, 735);
    assert_eq!(line(&mut world), pattern::colour(2, 97, 15));
    world.ask(&reader, |client| {
        client.reader().unwrap().mark(1, Some([100, 10, 60, 20])).unwrap();
        client.caught_up().unwrap();
    });
    world.settle();
    // The line is around it, with two pixels of the panel between.
    assert_eq!(line(&mut world), [0xff, 0xd1, 0x66]);
    assert_eq!(world.colour(98, 735), pattern::colour(2, 98, 15));
}

#[test]
fn the_magnifier_follows_the_text_cursor_of_the_panel_with_the_keyboard() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    let bar = describes(&desk, &mut world);
    desk.does(&mut world, move |client| client.draw_panel(bar, Ink::Pattern(2)));
    world.click(500, 740);
    world.point(1023, 0);
    set(&mut world, r#"{"magnifier": {"on": true, "percent": 400, "smooth": false}}"#);
    let wants = desk.does(&mut world, move |client| Ok(client.panel_accessible(bar)?.wants_spot()));
    assert!(wants);
    desk.does(&mut world, move |client| {
        client.panel_accessible(bar)?.spot(Spot::Caret, (500, 20, 2, 16))?;
        client.caught_up()
    });
    // The cursor is in the middle of the 256 by 192 points that show, as
    // far as the screen goes: they begin at (373, 576).
    assert_eq!(world.colour(1, 577), pattern::colour(2, 373, 0));
    assert_eq!(world.colour(1021, 765), pattern::colour(2, 628, 47));
}

#[test]
fn a_surface_that_is_no_panel_has_no_accessible_object_and_a_panel_has_one() {
    let mut world = World::one_screen();
    const ACCESSIBILITY: &str = "dukovo_accessibility_manager_v1";
    let why = wrong(&mut world, window_test::Client::describe_a_plain_surface);
    is_error(&why, ACCESSIBILITY, 1);
    let why = wrong(&mut world, |client| {
        let bar = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.describe_panel(bar)?;
        client.describe_panel(bar)
    });
    is_error(&why, ACCESSIBILITY, 0);
}
