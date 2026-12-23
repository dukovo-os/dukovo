// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a panel is asked to draw: its frame callbacks, its presentation
//! feedback and its frame clock, and what it is told when nobody sees it.

use window_test::Heard;
use window_test::panels::{Ink, Layer, PanelTold};

use super::{Desk, TASKBAR, corner};
use crate::tests::World;
use crate::tests::direct::fills;
use crate::tests::full::asks;

/// Shows a panel of the first screen in `layer` that asks for frames.
fn animates(desk: &Desk, world: &mut World, layer: Layer) -> usize {
    let lies = if layer == Layer::Panel { TASKBAR } else { corner((60, 40)) };
    let panel = desk.shows(world, layer, lies, Ink::Pattern(2));
    desk.does(world, move |client| client.ask_panel_frame(panel));
    panel
}

/// Whether the panel `number` was told that nobody sees it, or that
/// somebody does, since this was last asked.
fn suspensions(desk: &Desk, world: &mut World, number: usize) -> Vec<bool> {
    let told = desk.told(world, number).into_iter();
    told.filter_map(|told| if let PanelTold::Suspended(on) = told { Some(on) } else { None })
        .collect()
}

/// How many frames the program was told of since this was last asked.
fn frames(desk: &Desk, world: &mut World) -> usize {
    world.settle();
    let heard = world.ask(&desk.program, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    });
    heard.iter().filter(|heard| matches!(heard, Heard::Frame(_))).count()
}

#[test]
fn a_panel_that_asks_for_a_frame_is_told_when_to_draw_the_next() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = animates(&desk, &mut world, Layer::Panel);
    assert_eq!(frames(&desk, &mut world), 1);
    for _ in 0..3 {
        desk.does(&mut world, move |client| client.ask_panel_frame(panel));
        assert_eq!(frames(&desk, &mut world), 1);
    }
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn a_panel_is_told_the_beat_its_frame_showed_at() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    desk.does(&mut world, move |client| {
        client.ask_shown();
        client.touch_panel(panel, (0, 0, 10, 10))
    });
    let shown = world.heard(&desk.program, |heard| matches!(heard, Heard::Shown { .. }));
    assert!(matches!(shown.last(), Some(Heard::Shown { at_beat: true, .. })), "{shown:?}");
}

#[test]
fn a_panel_s_frame_clock_follows_its_screen() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let desk = Desk::on(&mut world);
    let panel = desk.does(&mut world, |client| {
        let panel = client.make_panel(1, Layer::Panel, TASKBAR)?;
        client.hear_panel_clock(panel)?;
        Ok(panel)
    });
    // A panel is on its screen from the first.
    let timing = desk.does(&mut world, move |client| client.panel_clock_said(panel));
    let timing = timing.expect("the clock was told nothing");
    assert!(timing.refresh_ns > 0 && timing.lead_ns < timing.refresh_ns, "{timing:?}");
}

#[test]
fn a_panel_that_draws_is_told_while_the_session_is_locked_or_in_the_back() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let panel = animates(&desk, &mut world, Layer::Top);
    assert!(suspensions(&desk, &mut world, panel).is_empty());
    let now = world.now();
    world.desktop.lock(true, now);
    assert_eq!(suspensions(&desk, &mut world, panel), [true]);
    let now = world.now();
    world.desktop.lock(false, now);
    assert_eq!(suspensions(&desk, &mut world, panel), [false]);
    world.kernel.borrow_mut().lend(false);
    assert_eq!(suspensions(&desk, &mut world, panel), [true]);
    world.kernel.borrow_mut().lend(true);
    assert_eq!(suspensions(&desk, &mut world, panel), [false]);
}

#[test]
fn a_panel_of_a_session_in_the_back_is_suspended_only_once_it_is_drawn() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    world.kernel.borrow_mut().lend(false);
    // As DukUI does: it hears the clock from the start, and draws nothing
    // while it is suspended.
    let panel = desk.does(&mut world, |client| {
        let panel = client.make_panel(0, Layer::Panel, TASKBAR)?;
        client.hear_panel_clock(panel)?;
        client.commit_panel(panel)?;
        Ok(panel)
    });
    assert!(suspensions(&desk, &mut world, panel).is_empty());
    desk.does(&mut world, move |client| client.draw_panel(panel, Ink::Pattern(2)));
    assert_eq!(suspensions(&desk, &mut world, panel), [true]);
    // It goes, and may be drawn again before it shows.
    desk.does(&mut world, move |client| client.unmap_panel(panel));
    assert_eq!(suspensions(&desk, &mut world, panel), [false]);
    desk.does(&mut world, move |client| {
        client.commit_panel(panel)?;
        client.draw_panel(panel, Ink::Pattern(3))
    });
    assert_eq!(suspensions(&desk, &mut world, panel), [true]);
    world.kernel.borrow_mut().lend(true);
    assert_eq!(suspensions(&desk, &mut world, panel), [false]);
}

#[test]
fn a_full_screen_window_suspends_what_it_covers_and_no_panel_that_never_asked_for_frames() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let [ground, bar, top] = [Layer::Background, Layer::Panel, Layer::Top]
        .map(|layer| animates(&desk, &mut world, layer));
    let still = desk.shows(&mut world, Layer::Panel, corner((5, 5)), Ink::Pattern(9));
    frames(&desk, &mut world);
    let window = world.program();
    fills(&mut world, &window, 6);
    for (panel, told) in [(ground, &[true][..]), (bar, &[true]), (top, &[]), (still, &[])] {
        assert_eq!(suspensions(&desk, &mut world, panel), told, "{panel}");
    }
    // One that asks for the first time then is told at once.
    desk.does(&mut world, move |client| client.hear_panel_clock(still));
    assert_eq!(suspensions(&desk, &mut world, still), [true]);
    let menu = desk.shows(&mut world, Layer::Panel, corner((9, 9)), Ink::Pattern(9));
    assert!(suspensions(&desk, &mut world, menu).is_empty());
    desk.does(&mut world, move |client| client.ask_panel_frame(menu));
    assert_eq!(suspensions(&desk, &mut world, menu), [true]);
    // One that is covered is told of no frame until it shows again.
    desk.does(&mut world, move |client| client.ask_panel_frame(bar));
    assert_eq!(frames(&desk, &mut world), 0);
    desk.does(&mut world, move |client| client.ask_panel_frame(top));
    assert_eq!(frames(&desk, &mut world), 1);
    asks(&mut world, &window, false, None);
    world.show(&window, (320, 200), 7);
    assert_eq!(suspensions(&desk, &mut world, bar), [false]);
    assert_eq!(suspensions(&desk, &mut world, ground), [false]);
    // The taskbar's and the menu's, which waited.
    assert_eq!(frames(&desk, &mut world), 2);
}
