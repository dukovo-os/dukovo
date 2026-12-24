// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is over a panel and what is under it, what of one is drawn, and
//! what shows behind one of glass.

use std::any::Any;

use display::loan::Asked;
use display_pattern::pattern;
use input::abi::{KEY_ESC, KEY_LEFTALT, KEY_TAB};
use window_protocols::shell::edge::TOP;
use window_test::panels::{Backdrop, Ink, Keyboard, Layer, Lies};

use super::{Desk, TASKBAR, corner};
use crate::screens::BACKGROUND;
use crate::settings::Looks;
use crate::tests::consent::{Actionsd, change};
use crate::tests::direct::fills;
use crate::tests::full::asks;
use crate::tests::glass::dress;
use crate::tests::notices::{notice, notify};
use crate::tests::screens::pixel;
use crate::tests::{World, middle};

/// A panel of 200 by 100 in the middle of the screen, and its corner.
const MIDDLE: (Lies, (u32, u32)) =
    (Lies { size: (200, 100), edges: 0, margin: [0; 4], reserve: 0 }, (412, 334));

#[test]
fn background_is_under_the_windows_and_panel_and_top_are_over_them() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Background, corner((1024, 768)), Ink::Pattern(1));
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(3, 700), pattern::colour(1, 3, 700));
    assert_eq!(world.colour(left, top), pattern::colour(5, 0, 0));
    let (lies, (x, y)) = MIDDLE;
    desk.shows(&mut world, Layer::Top, Lies { size: (20, 20), ..lies }, Ink::Pattern(3));
    desk.shows(&mut world, Layer::Panel, lies, Ink::Pattern(2));
    assert_eq!(world.colour(x, y), pattern::colour(2, 0, 0));
    assert_eq!(world.colour(502, 374), pattern::colour(3, 0, 0));
    // A window that comes is in front of the others, and of no panel.
    let other = world.program();
    world.show(&other, (320, 200), 6);
    assert_eq!(world.colour(x + 150, y + 90), pattern::colour(2, 150, 90));
    assert_eq!(world.colour(502, 374), pattern::colour(3, 0, 0));
}

#[test]
fn a_full_screen_window_is_over_panel_and_under_top_and_goes_out_by_itself_without_one() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Background, corner((1024, 768)), Ink::Pattern(1));
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let window = world.program();
    fills(&mut world, &window, 6);
    assert_eq!(world.colour(500, 740), pattern::colour(6, 500, 740));
    assert!(world.desktop.straight(0).0.is_some());
    let level = desk.shows(&mut world, Layer::Top, corner((30, 20)), Ink::Pattern(3));
    assert_eq!(world.colour(0, 0), pattern::colour(3, 0, 0));
    assert_eq!(world.colour(500, 740), pattern::colour(6, 500, 740));
    assert!(world.desktop.straight(0).0.is_none());
    desk.does(&mut world, move |client| client.unmap_panel(level));
    assert!(world.desktop.straight(0).0.is_some());
    assert_eq!(asks(&mut world, &window, false, None), (320, 200));
    world.show(&window, (320, 200), 7);
    world.settle();
    assert_eq!(world.colour(500, 740), pattern::colour(2, 500, 20));
}

#[test]
fn a_full_screen_window_leaves_the_panels_of_the_other_screen() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let desk = Desk::on(&mut world);
    desk.does(&mut world, |client| client.show_panel(1, Layer::Panel, TASKBAR, Ink::Pattern(2)));
    let window = world.program();
    fills(&mut world, &window, 6);
    assert_eq!(pixel(&mut world, 1, (0, 552)), pattern::colour(2, 0, 0));
}

/// Fails unless what `shows` has the desktop show itself is over a panel
/// of the layer `top` that fills the screen.
fn is_over_every_panel(shows: impl Fn(&mut World) -> Box<dyn Any>) {
    is_over_every_panel_with(|_| Box::new(()), shows);
}

/// As [`is_over_every_panel`], where `first` has it show what may lie
/// under the panel.
fn is_over_every_panel_with(
    first: impl Fn(&mut World) -> Box<dyn Any>,
    shows: impl Fn(&mut World) -> Box<dyn Any>,
) {
    const SHADE: u8 = 0x93;
    let mut bare = World::one_screen();
    let _under = first(&mut bare);
    let (_, before) = bare.shows(0);
    let _kept = shows(&mut bare);
    let mut world = World::one_screen();
    let _under = first(&mut world);
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Top, corner((1024, 768)), Ink::Shade(SHADE, 255));
    let _kept = shows(&mut world);
    let (_, alone) = bare.shows(0);
    let (_, over) = world.shows(0);
    // What came and is lighter than the ground is the box and its words,
    // and what is darker its shadow.
    let [before, alone, over] = [&before, &alone, &over].map(|shown| shown.as_chunks::<4>().0);
    let came = before
        .iter()
        .zip(alone)
        .map(|(before, alone)| before != alone && alone[1] > BACKGROUND[1] + 8);
    let pairs = alone.iter().zip(over).zip(came);
    let own: Vec<_> = pairs.filter_map(|(pair, came)| came.then_some(pair)).collect();
    // Letters may have the panel's shade themselves.
    let covered = |(alone, over): &&(_, &[u8; 4])| over[..3] == [SHADE; 3] && alone != over;
    assert_eq!(own.iter().filter(covered).count(), 0, "of {}", own.len());
    assert!(own.iter().filter(|(alone, over)| alone == over).count() > 1000, "it does not show");
}

#[test]
fn no_panel_is_over_a_notification() {
    is_over_every_panel(|world| {
        notify(world, notice("Backup finished"));
        Box::new(())
    });
}

#[test]
fn no_panel_is_over_the_notice_that_a_password_is_asked_for() {
    is_over_every_panel(|world| {
        let now = world.now();
        world.desktop.asks(now, Some(Asked::Password));
        world.settle();
        Box::new(())
    });
}

#[test]
fn no_panel_is_over_a_card_that_asks_the_person() {
    is_over_every_panel(|world| {
        let actionsd = Actionsd::on(world);
        let card = actionsd.asks(world, 1, false, change("Editor"));
        Box::new((actionsd, card))
    });
}

#[test]
fn no_panel_is_over_the_sign_out_sheet() {
    let window = |world: &mut World| -> Box<dyn Any> {
        let window = world.program();
        world.show(&window, (320, 200), 5);
        Box::new(window)
    };
    is_over_every_panel_with(window, |world| {
        let now = world.now();
        world.desktop.sign_out(now, false);
        // The window stays open for longer than its program has to close
        // it.
        world.desktop.sign_out_step(now + 6_000_000_000);
        world.settle();
        assert!(world.desktop.sheet_rows().is_some());
        Box::new(())
    });
}

#[test]
fn what_changes_on_a_panel_is_drawn_and_nothing_else() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let before = world.showed();
    desk.does(&mut world, move |client| client.touch_panel(panel, (900, 10, 60, 20)));
    let showed = world.showed_since(before);
    let drawn: Vec<_> = showed.iter().filter(|showed| !showed.damage.is_empty()).collect();
    let clock = radix_display::Rect { x: 900, y: 730, width: 60, height: 20 };
    assert_eq!(drawn.len(), 1, "{showed:?}");
    assert_eq!(drawn[0].damage, [clock]);
    // A commit with nothing on it draws nothing.
    let before = world.showed();
    desk.does(&mut world, move |client| client.commit_panel(panel));
    assert_eq!(world.showed(), before);
    assert_eq!(world.desktop.due(world.now()), None);
}

/// The shades at the left and at the right of the line in the middle of
/// the screen, ten pixels from it, where the ground is white at the left
/// and the desktop's own at the right, and a panel that covers half of
/// what is under it lies over both, with `backdrop`.
fn shades_beside_the_line(glass: bool, backdrop: Backdrop) -> (u8, u8) {
    let mut world = World::one_screen();
    if glass {
        dress(&mut world, Looks { glass: true, ..Looks::default() });
    }
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Background, corner((512, 768)), Ink::Shade(255, 255));
    desk.does(&mut world, move |client| {
        let lies = Lies { size: (400, 100), edges: TOP, margin: [0; 4], reserve: 0 };
        let panel = client.make_panel(0, Layer::Panel, lies)?;
        client.behave_panel(panel, Keyboard::None, backdrop, false)?;
        client.commit_panel(panel)?;
        client.draw_panel(panel, Ink::Shade(0, 128))
    });
    (world.colour(501, 50)[0], world.colour(521, 50)[0])
}

#[test]
fn what_is_behind_a_panel_of_glass_is_blurred_where_the_look_has_transparency() {
    let sharp = shades_beside_the_line(true, Backdrop::None);
    assert!(sharp.0 >= 126 && sharp.1 <= 10, "{sharp:?}");
    // Without transparency, desktopd draws a ground of its own.
    assert_eq!(shades_beside_the_line(false, Backdrop::Glass), sharp);
    let blurred = shades_beside_the_line(true, Backdrop::Glass);
    assert!(blurred.0 < 120 && blurred.1 > 20 && blurred.0 > blurred.1, "{blurred:?}");
}

/// How much of the blur there is behind a panel is what desktopd says.
#[test]
fn a_panel_of_glass_blurs_as_much_as_it_says_and_with_none_what_is_behind_is_sharp() {
    let lies = Lies { size: (400, 100), edges: TOP, margin: [0; 4], reserve: 0 };
    let (mut world, desk, panel) = half_white(lies);
    desk.does(&mut world, move |client| client.draw_panel(panel, Ink::Shade(0, 128)));
    let mut beside = |blur| {
        desk.does(&mut world, move |client| {
            client.panel_manner(panel, blur, false)?;
            client.commit_panel(panel)
        });
        (world.colour(501, 50)[0], world.colour(521, 50)[0])
    };
    let whole = beside(1000);
    assert_eq!(whole, shades_beside_the_line(true, Backdrop::Glass));
    let some = beside(400);
    assert!(whole.0 < some.0 && some.1 < whole.1, "{whole:?} {some:?}");
    assert_eq!(beside(0), shades_beside_the_line(true, Backdrop::None));
    assert_eq!(beside(1000), whole);
}

/// A desktop with glass, whose ground is white at the left of the line in
/// its middle, and what makes a panel of glass that `lies` in it.
fn half_white(lies: Lies) -> (World, Desk, usize) {
    let mut world = World::one_screen();
    dress(&mut world, Looks { glass: true, ..Looks::default() });
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Background, corner((512, 768)), Ink::Shade(255, 255));
    let panel = desk.does(&mut world, move |client| {
        let panel = client.make_panel(0, Layer::Panel, lies)?;
        client.behave_panel(panel, Keyboard::None, Backdrop::Glass, false)?;
        client.commit_panel(panel)?;
        Ok(panel)
    });
    (world, desk, panel)
}

#[test]
fn a_panel_of_glass_that_reaches_past_its_screen_is_looked_under_where_it_shows() {
    let blurred = shades_beside_the_line(true, Backdrop::Glass);
    let beside = |world: &mut World| (world.colour(501, 50)[0], world.colour(521, 50)[0]);
    // Its corner is outside, at the left and over the top.
    let lies = Lies { margin: [-50, 0, 0, -300], ..corner((1000, 200)) };
    let (mut world, desk, panel) = half_white(lies);
    desk.does(&mut world, move |client| client.draw_panel(panel, Ink::Shade(0, 128)));
    assert_eq!(beside(&mut world), blurred);
    // One pixel says that it is larger than any screen.
    let (mut world, desk, panel) = half_white(corner((1024, 768)));
    let all = (65_535, 65_535);
    desk.does(&mut world, move |client| {
        client.stretch_panel(panel, (1, 1), all, Ink::Shade(0, 128))
    });
    assert_eq!(beside(&mut world), blurred);
}

#[test]
fn a_panel_of_glass_follows_what_is_behind_it() {
    let mut world = World::one_screen();
    dress(&mut world, Looks { glass: true, ..Looks::default() });
    let desk = Desk::on(&mut world);
    let ground =
        desk.shows(&mut world, Layer::Background, corner((1024, 768)), Ink::Shade(255, 255));
    desk.does(&mut world, |client| {
        let panel = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.behave_panel(panel, Keyboard::None, Backdrop::Glass, false)?;
        client.commit_panel(panel)?;
        client.draw_panel(panel, Ink::Shade(0, 128))
    });
    assert!((122..=128).contains(&world.colour(500, 740)[0]));
    desk.does(&mut world, move |client| {
        client.attach_to_panel(ground, (1024, 768), Ink::Shade(100, 255))?;
        client.commit_panel(ground)
    });
    let shade = world.colour(500, 740)[0];
    assert!((47..=52).contains(&shade), "{shade}");
}

#[test]
fn the_windows_own_order_is_what_it_is_without_panels() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, corner((40, 40)), Ink::Pattern(2));
    let (first, second) = (world.program(), world.program());
    world.show(&first, (320, 200), 5);
    world.show(&second, (320, 200), 6);
    let (left, top) = middle((320, 200));
    // The second is a step down and to the right.
    assert_eq!(world.colour(left + 100, top + 100), pattern::colour(6, 68, 68));
    world.chord(KEY_LEFTALT, KEY_TAB);
    world.settle();
    assert_eq!(world.colour(left + 100, top + 100), pattern::colour(5, 100, 100));
    world.tap(KEY_ESC);
}
