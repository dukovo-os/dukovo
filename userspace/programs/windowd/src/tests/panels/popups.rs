// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Popups of a panel, as the menu of a taskbar's button: where one is,
//! what it is drawn over, and who has the keyboard while it is open.

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_A};
use window_protocols::shell::edge::TOP;
use window_test::Heard;
use window_test::panels::{Backdrop, Ink, Keyboard, Layer, Lies, PanelTold};

use super::{Desk, SURFACE, TASKBAR, corner, is_error, wrong};
use crate::tests::{World, middle};

/// The size of the popups.
const SIZE: (u32, u32) = (120, 200);

#[test]
fn a_popup_of_a_panel_is_kept_to_what_the_panels_leave_and_shows_over_every_panel() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let popup =
        move |client: &mut window_test::Client| client.panel_popup(bar, SIZE, (1000, 5), 8, false);
    // It slides up over the taskbar, two points from it, and in from the
    // screen's right.
    assert_eq!(desk.does(&mut world, popup), (904, -202, 120, 200));
    assert_eq!(world.colour(904, 518), pattern::colour(8, 0, 0));
    assert_eq!(world.colour(1023, 717), pattern::colour(8, 119, 199));
    assert_eq!(world.colour(1023, 720), pattern::colour(2, 1023, 0));
    // A panel made later is over the panel, and the popup is over both,
    // also where the other has the layer over it.
    let over = Lies { size: (100, 700), edges: 8, margin: [0; 4], reserve: 0 };
    for (layer, ink) in [(Layer::Panel, 3), (Layer::Top, 4)] {
        desk.shows(&mut world, layer, over, Ink::Pattern(ink));
        assert_eq!(world.colour(1023, 100), pattern::colour(ink, 99, 90));
        assert_eq!(world.colour(1023, 600), pattern::colour(8, 119, 82));
        assert_eq!(world.colour(904, 518), pattern::colour(8, 0, 0));
    }
    // A press there is the popup's.
    desk.does(&mut world, |client| Ok(client.take_heard()));
    world.click(1000, 600);
    let said = desk.does(&mut world, |client| {
        client.caught_up()?;
        Ok(client.take_heard())
    });
    assert!(said.contains(&Heard::Enter(96.5, 82.5)), "{said:?}");
    world.ask(&desk.program, window_test::Client::end_popup).unwrap();
    world.settle();
    assert_eq!(world.colour(904, 520), crate::screens::BACKGROUND);
}

#[test]
fn a_menu_of_a_panel_under_the_windows_is_over_them_and_hears_the_pointer() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let ground = desk.shows(&mut world, Layer::Background, corner((1024, 768)), Ink::Pattern(2));
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let (left, top) = middle((320, 200));
    let at = (left as i32, top as i32);
    desk.does(&mut world, move |client| client.panel_popup(ground, SIZE, at, 8, false));
    let menu = world.colour(left + 10, top + 10);
    assert_ne!(menu, pattern::colour(5, 10, 10), "the window does not hide it");
    assert_eq!(menu, pattern::colour(8, 10, 10));
    desk.does(&mut world, |client| Ok(client.take_heard()));
    world.click(at.0 + 10, at.1 + 10);
    let said = desk.does(&mut world, |client| {
        client.caught_up()?;
        Ok(client.take_heard())
    });
    let press = Heard::Button { code: u32::from(BTN_LEFT), pressed: true };
    assert!(said.contains(&press), "{said:?}");
    // What is beside it is the window's and the ground under it.
    assert_eq!(world.colour(3, 700), pattern::colour(2, 3, 700));
    world.ask(&desk.program, window_test::Client::end_popup).unwrap();
    world.settle();
    assert_eq!(world.colour(left + 10, top + 10), pattern::colour(5, 10, 10));
}

#[test]
fn a_popup_of_a_panel_that_reserves_nothing_stays_off_the_taskbar_too() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let menu = desk.shows(&mut world, Layer::Panel, corner((300, 700)), Ink::Pattern(3));
    let popup =
        desk.does(&mut world, move |client| client.panel_popup(menu, SIZE, (10, 600), 8, false));
    assert_eq!(popup, (10, 520, 120, 200));
}

#[test]
fn a_popup_that_grabs_has_the_keyboard_and_ends_with_a_press_elsewhere() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    world.click(20, 740);
    desk.does(&mut world, move |client| client.panel_popup(bar, SIZE, (10, 5), 8, true));
    world.ask(&window, |client| client.caught_up().unwrap());
    world.tap(KEY_A);
    let said = desk.does(&mut world, |client| {
        client.caught_up()?;
        Ok(client.take_heard())
    });
    assert!(said.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{said:?}");
    let (left, top) = middle((320, 200));
    world.click(left as i32 + 9, top as i32 + 9);
    let said = desk.does(&mut world, |client| {
        client.caught_up()?;
        Ok(client.take_heard())
    });
    assert!(said.contains(&Heard::PopupDone), "{said:?}");
    // The window has the keyboard, and not the taskbar, which cannot.
    world.tap(KEY_A);
    let said = world.ask(&window, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    });
    assert_eq!(said.iter().filter(|heard| matches!(heard, Heard::Key { .. })).count(), 2);
}

#[test]
fn a_press_after_a_menu_closed_is_where_the_pointer_went_in_one_move() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    world.click(20, 740);
    desk.does(&mut world, move |client| client.panel_popup(bar, SIZE, (10, 5), 8, true));
    // The menu closes by a key, and not by the pointer.
    world.ask(&desk.program, window_test::Client::end_popup).unwrap();
    world.settle();
    desk.does(&mut world, |client| Ok(client.take_heard()));
    world.click(500, 745);
    let said = desk.does(&mut world, |client| {
        client.caught_up()?;
        Ok(client.take_heard())
    });
    let press = Heard::Button { code: u32::from(BTN_LEFT), pressed: true };
    let until = said.iter().position(|heard| *heard == press).expect("the press is the bar's");
    let place = said[..until].iter().rev().find_map(|heard| match heard {
        Heard::Enter(x, y) | Heard::Motion(x, y) => Some((x.floor(), y.floor())),
        _ => None,
    });
    assert_eq!(place, Some((500.0, 25.0)), "{said:?}");
}

#[test]
fn a_press_on_a_popup_of_a_menu_is_not_outside_the_menu() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let menu = desk.does(&mut world, |client| {
        let lies = Lies { size: (200, 100), edges: TOP, margin: [0; 4], reserve: 0 };
        let menu = client.make_panel(0, Layer::Panel, lies)?;
        client.behave_panel(menu, Keyboard::OnDemand, Backdrop::None, true)?;
        client.commit_panel(menu)?;
        client.draw_panel(menu, Ink::Pattern(3))?;
        client.panel_told(menu)?;
        Ok(menu)
    });
    // The menu is in the middle of the top, and its popup beside it.
    desk.does(&mut world, move |client| client.panel_popup(menu, SIZE, (210, 10), 8, false));
    assert_eq!(world.colour(622, 10), pattern::colour(8, 0, 0));
    world.click(630, 150);
    assert_eq!(desk.told(&mut world, menu), []);
    let press = Heard::Button { code: u32::from(BTN_LEFT), pressed: true };
    assert!(desk.does(&mut world, |client| Ok(client.take_heard())).contains(&press));
    world.click(900, 600);
    assert_eq!(desk.told(&mut world, menu), [PanelTold::Dismissed]);
}

#[test]
fn a_popup_that_was_committed_or_has_a_parent_is_made_no_panel_s() {
    let mut world = World::one_screen();
    let why = wrong(&mut world, |client| {
        let panel = client.show_panel(0, Layer::Panel, TASKBAR, Ink::Pattern(2))?;
        client.panel_popup(panel, SIZE, (10, 5), 8, false)?;
        client.panel_adopts_the_popup(panel)
    });
    is_error(&why, SURFACE, 4);
}
