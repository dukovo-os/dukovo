// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A panel that slides away while nobody needs it (`set_auto_hide`), as a
//! taskbar does: what brings it back, and what keeps it there or away.

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_LEFT, KEY_TAB};
use window_protocols::shell::edge::{BOTTOM, LEFT, RIGHT, TOP};
use window_protocols::shell::surface;
use window_test::panels::{Backdrop, Ink, Keyboard, Layer, Lies, PanelTold};

use super::{Desk, SURFACE, TASKBAR, corner, is_error, wrong};
use crate::screens::BACKGROUND;
use crate::tests::World;
use crate::tests::direct::fills;
use crate::tests::panels::driven::Driven;
use crate::tests::snap::arrow;

/// Lets `ms` thousandths of a second pass.
fn passes(world: &mut World, ms: u64) {
    let until = world.now() + ms * 1_000_000;
    while world.now() < until {
        world.turn();
    }
}

/// Lets time pass until the world is as `wanted`, for a second at the
/// most. Returns whether it came to be.
fn turns_until(world: &mut World, wanted: impl Fn(&mut World) -> bool) -> bool {
    let until = world.now() + 1_000_000_000;
    while !wanted(world) {
        if world.now() >= until {
            return false;
        }
        world.turn();
    }
    true
}

/// Shows a taskbar that hides, with the pointer in the middle of the
/// screen, and waits until it is away.
fn hides(world: &mut World, desk: &Desk) -> usize {
    world.point(500, 300);
    let bar = desk.shows(world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    assert!(is_there(world));
    desk.does(world, move |client| {
        client.panel_manner(bar, 1000, true)?;
        client.ask_panel_frame(bar)
    });
    passes(world, 600);
    assert!(is_away(world));
    bar
}

/// Whether the whole taskbar shows.
fn is_there(world: &mut World) -> bool {
    world.colour(700, 720) == pattern::colour(2, 700, 0)
}

/// Whether nothing of it shows.
fn is_away(world: &mut World) -> bool {
    world.colour(700, 720) == BACKGROUND && world.colour(700, 767) == BACKGROUND
}

#[test]
fn a_panel_that_hides_comes_back_for_a_pointer_that_rests_at_its_edge() {
    let mut world = World::one_screen();
    world.motion(true);
    let desk = Desk::on(&mut world);
    let bar = hides(&mut world, &desk);
    let suspended = |told: Vec<PanelTold>| {
        told.into_iter().filter(|told| matches!(told, PanelTold::Suspended(_))).collect::<Vec<_>>()
    };
    assert_eq!(suspended(desk.told(&mut world, bar)), [PanelTold::Suspended(true)]);
    assert_eq!(world.desktop.due(world.now()), None, "no frame is asked for while it is away");
    // Near the edge is not at it, and one that passes does not rest.
    world.point(500, 764);
    passes(&mut world, 300);
    assert!(is_away(&mut world));
    world.point(500, 767);
    passes(&mut world, 60);
    world.point(500, 300);
    passes(&mut world, 300);
    assert!(is_away(&mut world));
    world.point(500, 767);
    passes(&mut world, 90);
    assert!(is_away(&mut world));
    // Which frame shows the first of it hangs on when the screen's next is.
    let slides_by = world.now() + 100_000_000;
    while is_away(&mut world) && world.now() < slides_by {
        world.turn();
    }
    assert!(!is_away(&mut world) && !is_there(&mut world), "it slides");
    passes(&mut world, 200);
    assert!(is_there(&mut world));
    assert_eq!(suspended(desk.told(&mut world, bar)), [PanelTold::Suspended(false)]);
    // It stays while the pointer is on it, and goes once that left.
    world.point(500, 725);
    passes(&mut world, 1000);
    assert!(is_there(&mut world));
    world.point(500, 300);
    passes(&mut world, 200);
    assert!(is_there(&mut world));
    passes(&mut world, 400);
    assert!(is_away(&mut world));
}

#[test]
fn a_panel_that_hides_reserves_nothing_at_any_edge() {
    let left = Lies { size: (62, 0), edges: LEFT | TOP | BOTTOM, margin: [0; 4], reserve: 62 };
    let right = Lies { edges: RIGHT | TOP | BOTTOM, ..left };
    let top = Lies { edges: TOP | LEFT | RIGHT, ..TASKBAR };
    // The size of what a window that fills the left half draws, with the
    // panel there and with it away.
    for (lies, (width, height)) in
        [(TASKBAR, (0, 48)), (top, (0, 48)), (left, (31, 0)), (right, (31, 0))]
    {
        let half = |hides: bool| {
            let mut world = World::one_screen();
            let desk = Desk::on(&mut world);
            desk.does(&mut world, move |client| {
                let bar = client.make_panel(0, Layer::Panel, lies)?;
                client.panel_manner(bar, 1000, hides)?;
                client.commit_panel(bar)?;
                client.draw_panel(bar, Ink::Pattern(2))
            });
            let window = world.program();
            world.show(&window, (320, 200), 5);
            arrow(&mut world, &window, KEY_LEFT, 6)
        };
        let (there, away) = (half(false), half(true));
        assert_eq!((there.0 + width, there.1 + height), away, "{lies:?}");
    }
}

#[test]
fn a_panel_that_hides_stays_while_a_menu_of_it_shows() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let bar = hides(&mut world, &desk);
    world.point(500, 767);
    passes(&mut world, 300);
    world.click(500, 740);
    desk.does(&mut world, move |client| client.panel_popup(bar, (120, 200), (10, 5), 8, true));
    world.point(500, 300);
    passes(&mut world, 1000);
    assert!(is_there(&mut world));
    world.ask(&desk.program, window_test::Client::end_popup).unwrap();
    passes(&mut world, 600);
    assert!(is_away(&mut world));
}

#[test]
fn a_panel_that_hides_stays_while_a_panel_over_the_windows_is_open() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    hides(&mut world, &desk);
    // As the Super menu, which is told that the person is done with it.
    let menu = desk.does(&mut world, |client| {
        let menu = client.make_panel(0, Layer::Top, corner((200, 100)))?;
        client.behave_panel(menu, Keyboard::OnDemand, Backdrop::None, true)?;
        client.commit_panel(menu)?;
        client.draw_panel(menu, Ink::Pattern(3))?;
        Ok(menu)
    });
    passes(&mut world, 600);
    assert!(is_there(&mut world), "it comes with what opens from it");
    desk.does(&mut world, move |client| client.end_panel(menu));
    passes(&mut world, 600);
    assert!(is_away(&mut world));
}

#[test]
fn a_panel_that_hides_does_not_come_for_a_switch_between_the_windows() {
    let mut driven = Driven::with(&["One", "Two"]);
    hides(&mut driven.world, &driven.desk);
    driven.alt(true);
    driven.world.tap(KEY_TAB);
    driven.pass(160);
    let serial = driven.pressed().remove(0).serial;
    driven.answers();
    driven.shows_panel(serial);
    assert!(driven.panel_has_keys());
    driven.pass(600);
    assert!(is_away(&mut driven.world));
    // Nor as the switch ends and its panel is there yet.
    driven.alt(false);
    driven.answers();
    driven.pass(600);
    assert!(is_away(&mut driven.world));
}

#[test]
fn a_panel_that_hides_does_not_come_over_a_full_screen_window() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    hides(&mut world, &desk);
    let window = world.program();
    fills(&mut world, &window, 7);
    world.point(500, 767);
    passes(&mut world, 1000);
    assert_eq!(world.colour(700, 740), pattern::colour(7, 700, 740));
}

#[test]
fn a_panel_that_hides_does_not_come_while_a_button_is_held() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    hides(&mut world, &desk);
    world.button(BTN_LEFT, true);
    world.point(500, 767);
    passes(&mut world, 1000);
    assert!(is_away(&mut world));
    world.button(BTN_LEFT, false);
    passes(&mut world, 300);
    assert!(is_there(&mut world));
}

#[test]
fn more_than_the_whole_blur_is_an_error() {
    let mut world = World::one_screen();
    let why = wrong(&mut world, |client| {
        let panel = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.panel_manner(panel, 1001, false)?;
        client.commit_panel(panel)
    });
    is_error(&why, SURFACE, surface::BAD_VALUE);
}
