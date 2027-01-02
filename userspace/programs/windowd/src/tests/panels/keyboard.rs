// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which panel has the keyboard, what becomes of the keys typed before a
//! menu shows, the pointer over a panel, and when one is told that the
//! person is done with it.

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_A, KEY_B, KEY_C, KEY_ESC, KEY_F4, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT,
    KEY_TAB,
};
use window_protocols::client::ShellTold;
use window_protocols::shell::Pasted;
use window_test::panels::{Backdrop, Ink, Keyboard, Layer, Lies, PanelTold};
use window_test::{Client, Heard};

use super::{Desk, TASKBAR, corner};
use crate::clients::Kind;
use crate::tests::direct::fills;
use crate::tests::{Program, World};

/// The corner of the screen a menu of these tests is in, and a place that
/// is on neither a panel nor a window.
const MENU: Lies = corner((200, 300));
const NOWHERE: (i32, i32) = (900, 100);

/// Longer than keys are held for a panel.
const HOLD_NS: u64 = 260_000_000;

/// Makes and commits a panel that lies as `lies` says and can have the
/// `keyboard`, and is told that the person is done with it if `dismiss`.
fn makes(
    client: &mut Client,
    lies: Lies,
    keyboard: Keyboard,
    dismiss: bool,
) -> Result<usize, String> {
    let panel = client.make_panel(0, Layer::Panel, lies)?;
    client.behave_panel(panel, keyboard, Backdrop::None, dismiss)?;
    client.commit_panel(panel)?;
    Ok(panel)
}

/// Shows such a panel, and returns its number.
fn shows(desk: &Desk, world: &mut World, lies: Lies, keyboard: Keyboard, dismiss: bool) -> usize {
    desk.does(world, move |client| {
        let panel = makes(client, lies, keyboard, dismiss)?;
        client.draw_panel(panel, Ink::Pattern(2))?;
        client.panel_told(panel)?;
        Ok(panel)
    })
}

/// The panel that has the keyboard.
fn keyboard_on(desk: &Desk, world: &mut World) -> Option<usize> {
    desk.does(world, Client::keyboard_on_panel)
}

/// Everything `program` was told since it was last asked.
fn heard(world: &mut World, program: &Program) -> Vec<Heard> {
    world.settle();
    world.ask(program, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    })
}

/// The keys of `heard`, in order: each with whether it went down.
fn keys(heard: &[Heard]) -> Vec<(u16, bool)> {
    let key = |heard: &Heard| match heard {
        Heard::Key { code, pressed } => Some((*code as u16, *pressed)),
        _ => None,
    };
    heard.iter().filter_map(key).collect()
}

/// What a program with the keyboard hears of `codes` tapped in turn.
fn taps(codes: &[u16]) -> Vec<(u16, bool)> {
    codes.iter().flat_map(|code| [(*code, true), (*code, false)]).collect()
}

/// A desktop with a window that has the keyboard, and desktopd.
fn with_a_window() -> (World, Program, Desk) {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    // The pointer is on neither the window nor a panel.
    world.point(NOWHERE.0, NOWHERE.1);
    heard(&mut world, &window);
    (world, window, desk)
}

#[test]
fn a_press_gives_a_panel_that_can_have_it_the_keyboard_and_the_window_stays_the_active_one() {
    let (mut world, window, desk) = with_a_window();
    let panel = shows(&desk, &mut world, TASKBAR, Keyboard::OnDemand, false);
    assert_eq!(keyboard_on(&desk, &mut world), None);
    world.click(500, 740);
    assert_eq!(keyboard_on(&desk, &mut world), Some(panel));
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(false)]);
    world.tap(KEY_A);
    assert_eq!(keys(&heard(&mut world, &desk.program)), taps(&[KEY_A]));
    assert_eq!(heard(&mut world, &window), []);
    // It shows no more, and the window has the keyboard again.
    desk.does(&mut world, move |client| client.unmap_panel(panel));
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(true)]);
}

#[cfg(feature = "test-input")]
#[test]
fn a_test_is_told_that_no_window_has_the_keyboard_while_a_panel_does() {
    use crate::tests::test_input::{drive, start};

    let (mut world, _window, desk) = with_a_window();
    let tester = start(&mut world);
    let goes_to = |world: &mut World, number: u32| {
        drive(world, &tester, move |driver| {
            driver.wait_for(crate::tests::PATIENCE, |said| (said.active == number).then_some(()))
        })
        .unwrap()
    };
    let panel = shows(&desk, &mut world, TASKBAR, Keyboard::OnDemand, false);
    assert_eq!(goes_to(&mut world, 1), Some(()));
    world.click(500, 740);
    assert_eq!(goes_to(&mut world, 0), Some(()));
    desk.does(&mut world, move |client| client.unmap_panel(panel));
    assert_eq!(goes_to(&mut world, 1), Some(()));
}

#[test]
fn a_panel_that_goes_or_cannot_have_the_keyboard_any_more_gives_it_back() {
    let (mut world, window, desk) = with_a_window();
    let panel = shows(&desk, &mut world, TASKBAR, Keyboard::OnDemand, false);
    world.click(500, 740);
    desk.does(&mut world, move |client| {
        client.behave_panel(panel, Keyboard::None, Backdrop::None, false)?;
        client.commit_panel(panel)
    });
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(false), Heard::Keyboard(true)]);
    // A press gives it none then, and changes nothing for the window.
    world.click(500, 740);
    assert_eq!(heard(&mut world, &window), []);
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, false);
    world.click(100, 100);
    assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
    desk.does(&mut world, move |client| client.end_panel(menu));
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(false), Heard::Keyboard(true)]);
    shows(&desk, &mut world, MENU, Keyboard::OnDemand, false);
    world.click(100, 100);
    desk.ends(&mut world);
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(false), Heard::Keyboard(true)]);
}

#[test]
fn a_panel_takes_the_keyboard_for_what_the_person_did_and_only_once_for_each() {
    let (mut world, _window, desk) = with_a_window();
    shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, false);
    // The person did nothing with the desktop.
    desk.does(&mut world, move |client| client.panel_takes_keys(menu, Some(77)));
    assert_eq!(keyboard_on(&desk, &mut world), None);
    world.click(500, 740);
    let press = desk.does(&mut world, |client| Ok(client.input_serial()));
    desk.does(&mut world, move |client| client.panel_takes_keys(menu, press));
    assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
    // The person goes back to the window: the same press is no reason.
    let (left, top) = crate::tests::middle((320, 200));
    world.click(left as i32 + 10, top as i32 + 10);
    assert_eq!(keyboard_on(&desk, &mut world), None);
    desk.does(&mut world, move |client| client.panel_takes_keys(menu, press));
    assert_eq!(keyboard_on(&desk, &mut world), None);
}

#[test]
fn a_panel_that_leaves_the_keyboard_gives_it_back_and_one_without_it_takes_it_from_none() {
    let (mut world, window, desk) = with_a_window();
    let bar = shows(&desk, &mut world, TASKBAR, Keyboard::OnDemand, false);
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, false);
    world.click(500, 740);
    assert_eq!(keyboard_on(&desk, &mut world), Some(bar));
    desk.does(&mut world, move |client| client.panel_leaves_keys(menu));
    assert_eq!(keyboard_on(&desk, &mut world), Some(bar));
    desk.does(&mut world, move |client| client.panel_leaves_keys(bar));
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(false), Heard::Keyboard(true)]);
    world.tap(KEY_A);
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[KEY_A]));
}

#[test]
fn a_menu_that_shows_long_after_it_was_asked_for_does_not_take_the_keyboard() {
    for late in [false, true] {
        let (mut world, _window, desk) = with_a_window();
        shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
        world.click(500, 740);
        let menu = desk.does(&mut world, |client| {
            let menu = makes(client, MENU, Keyboard::OnDemand, true)?;
            client.panel_takes_keys(menu, None)?;
            Ok(menu)
        });
        if late {
            world.desktop.panel_keys_are_late();
        }
        desk.does(&mut world, move |client| client.draw_panel(menu, Ink::Pattern(2)));
        assert_eq!(keyboard_on(&desk, &mut world), (!late).then_some(menu));
    }
}

#[test]
fn a_window_that_comes_forward_leaves_an_open_menu_the_keyboard_and_has_it_after() {
    let (mut world, window, desk) = with_a_window();
    let other = world.program();
    world.show(&other, (320, 200), 6);
    shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    world.click(500, 740);
    let press = desk.does(&mut world, |client| {
        client.caught_up()?;
        client.token(client.input_serial())
    });
    let menu = desk.does(&mut world, |client| {
        let menu = makes(client, MENU, Keyboard::OnDemand, true)?;
        client.panel_takes_keys(menu, None)?;
        client.draw_panel(menu, Ink::Pattern(2))?;
        Ok(menu)
    });
    assert!(world.works_in(&other) && keyboard_on(&desk, &mut world) == Some(menu));
    world.comes_forward(&window, press);
    assert!(world.works_in(&window) && !world.works_in(&other));
    assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
    heard(&mut world, &window);
    desk.does(&mut world, move |client| client.panel_leaves_keys(menu));
    world.tap(KEY_A);
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[KEY_A]));
}

#[test]
fn a_window_that_the_person_chose_in_a_menu_has_the_keyboard_and_the_menu_is_done_with() {
    for goes_on in [false, true] {
        let (mut world, window, desk) = with_a_window();
        let other = world.program();
        world.show(&other, (320, 200), 6);
        let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
        world.click(100, 100);
        assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
        // As at a press on a notification of a program that runs.
        desk.does(&mut world, |client| {
            client.caught_up()?;
            let press = client.input_serial().ok_or("it was not pressed in")?;
            client.desktop()?.open_here(9, "", press).map_err(|_| "it is gone".to_owned())
        });
        let mut told = desk.does(&mut world, Client::desktop_told).into_iter();
        let token = told.find_map(|told| match told {
            ShellTold::OpensFor { pressed: true, activation, .. } => Some(activation),
            _ => None,
        });
        let token = token.expect("it was a press");
        if goes_on {
            world.tap(KEY_A);
        }
        world.comes_forward(&window, token);
        assert!(world.works_in(&window) && !world.works_in(&other));
        let told = desk.told(&mut world, menu);
        assert_eq!(told.contains(&PanelTold::Dismissed), !goes_on, "{told:?}");
        assert_eq!(keyboard_on(&desk, &mut world), goes_on.then_some(menu));
    }
}

#[test]
fn what_is_typed_before_a_menu_shows_is_given_to_it_in_order() {
    let (mut world, window, desk) = with_a_window();
    shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    world.click(500, 740);
    let menu = desk.does(&mut world, |client| {
        let menu = makes(client, MENU, Keyboard::OnDemand, true)?;
        client.panel_takes_keys(menu, None)?;
        client.take_heard();
        Ok(menu)
    });
    world.tap(KEY_A);
    world.key(KEY_LEFTSHIFT, true);
    world.tap(KEY_B);
    world.key(KEY_LEFTSHIFT, false);
    world.key(KEY_C, true);
    // Nobody has them while the menu does not show.
    assert_eq!(keys(&heard(&mut world, &window)), []);
    assert_eq!(keys(&heard(&mut world, &desk.program)), []);
    desk.does(&mut world, move |client| client.draw_panel(menu, Ink::Pattern(2)));
    assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
    let shift = |down| (KEY_LEFTSHIFT, down);
    let b = taps(&[KEY_B]);
    let all = [&taps(&[KEY_A])[..], &[shift(true)], &b, &[shift(false), (KEY_C, true)]].concat();
    assert_eq!(keys(&heard(&mut world, &desk.program)), all);
    // From then on they are the menu's as they come.
    world.key(KEY_C, false);
    assert_eq!(keys(&heard(&mut world, &desk.program)), [(KEY_C, false)]);
    assert_eq!(keys(&heard(&mut world, &window)), []);
}

#[test]
fn a_key_that_was_held_comes_with_the_modifiers_that_were_down_with_it() {
    let (mut world, _window, desk) = with_a_window();
    shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    world.click(500, 740);
    let menu = desk.does(&mut world, |client| {
        let menu = makes(client, MENU, Keyboard::OnDemand, true)?;
        client.panel_takes_keys(menu, None)?;
        Ok(menu)
    });
    world.chord(KEY_LEFTSHIFT, KEY_B);
    // Shift is up again when the menu comes.
    desk.does(&mut world, move |client| client.draw_panel(menu, Ink::Pattern(2)));
    let last = desk.does(&mut world, Client::pressed_with);
    assert_eq!(last, Some((u32::from(KEY_B), 1)));
    world.tap(KEY_C);
    let last = desk.does(&mut world, Client::pressed_with);
    assert_eq!(last, Some((u32::from(KEY_C), 0)));
}

#[test]
fn a_panel_with_the_keyboard_has_the_text_input_and_the_clipboard() {
    let (mut world, window, desk) = with_a_window();
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, false);
    desk.does(&mut world, |client| {
        client.use_text_input()?;
        client.use_clipboard()
    });
    heard(&mut world, &desk.program);
    world.click(100, 100);
    let said = heard(&mut world, &desk.program);
    assert!(said.contains(&Heard::TextInput(true)), "{said:?}");
    assert!(said.contains(&Heard::Clipboard(None)), "{said:?}");
    desk.does(&mut world, move |client| client.unmap_panel(menu));
    let said = heard(&mut world, &desk.program);
    assert!(said.contains(&Heard::TextInput(false)), "{said:?}");
    assert_eq!(heard(&mut world, &window), [Heard::Keyboard(false), Heard::Keyboard(true)]);
}

#[test]
fn keys_held_for_a_panel_that_does_not_come_go_where_the_keyboard_is() {
    let (mut world, window, _desk) = with_a_window();
    let now = world.now();
    world.desktop.hold_keys(now);
    world.tap(KEY_A);
    world.tap(KEY_B);
    assert_eq!(keys(&heard(&mut world, &window)), []);
    world.kernel.borrow_mut().pass(HOLD_NS);
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[KEY_A, KEY_B]));
    assert_eq!(world.desktop.due(world.now()), None);
    world.tap(KEY_C);
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[KEY_C]));
}

#[test]
fn keys_that_are_typed_after_the_time_is_up_come_after_those_that_were_held() {
    let (mut world, window, _desk) = with_a_window();
    let now = world.now();
    world.desktop.hold_keys(now);
    world.tap(KEY_A);
    world.kernel.borrow_mut().pass(HOLD_NS);
    world.tap(KEY_B);
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[KEY_A, KEY_B]));
}

#[test]
fn no_more_keys_are_held_than_there_is_room_for_and_none_is_lost() {
    let (mut world, window, _desk) = with_a_window();
    let now = world.now();
    world.desktop.hold_keys(now);
    for _ in 0..40 {
        world.tap(KEY_A);
    }
    // More than are held, long before the time is up.
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[KEY_A; 40]));
}

#[test]
fn the_keys_that_are_windowd_s_own_are_never_held() {
    let (mut world, window, _desk) = with_a_window();
    let now = world.now();
    world.desktop.hold_keys(now);
    world.chord(KEY_LEFTALT, KEY_F4);
    let said = world.ask(&window, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    });
    // The keyboard leaves and comes back, so that the program doesn't take
    // the lone Alt it was told of as asking for its menu bar.
    assert_eq!(said, [Heard::Close, Heard::Keyboard(false), Heard::Keyboard(true)]);
}

#[test]
fn alt_f4_closes_the_menu_that_shows_and_not_the_window_behind_it() {
    let (mut world, window, desk) = with_a_window();
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
    world.click(100, 100);
    assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
    heard(&mut world, &window);
    world.chord(KEY_LEFTALT, KEY_F4);
    assert_eq!(desk.told(&mut world, menu), [PanelTold::Dismissed]);
    assert!(!heard(&mut world, &window).contains(&Heard::Close));
}

#[test]
fn a_window_that_opens_by_itself_takes_nothing_from_a_menu_and_has_the_keyboard_after_it() {
    let (mut world, window, desk) = with_a_window();
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
    world.click(100, 100);
    let other = world.program();
    world.show(&other, (300, 200), 6);
    assert_eq!(keyboard_on(&desk, &mut world), Some(menu));
    assert_eq!(desk.told(&mut world, menu), []);
    heard(&mut world, &window);
    desk.does(&mut world, move |client| client.end_panel(menu));
    let said = heard(&mut world, &other);
    assert!(said.contains(&Heard::Keyboard(true)), "{said:?}");
    assert_eq!(heard(&mut world, &window), []);
}

#[test]
fn a_window_that_opens_by_itself_takes_nothing_from_a_menu_that_is_about_to_show() {
    // The window shows before desktopd asks for the keyboard, and after.
    for asked in [false, true] {
        let (mut world, _window, desk) = with_a_window();
        shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
        world.click(500, 740);
        let press = desk.does(&mut world, |client| Ok(client.input_serial()));
        let menu = desk.does(&mut world, |client| makes(client, MENU, Keyboard::OnDemand, true));
        let asks = move |client: &mut Client| client.panel_takes_keys(menu, press);
        if asked {
            desk.does(&mut world, asks);
        }
        let other = world.program();
        world.show(&other, (300, 200), 6);
        if !asked {
            desk.does(&mut world, asks);
        }
        world.tap(KEY_A);
        desk.does(&mut world, move |client| client.draw_panel(menu, Ink::Pattern(2)));
        assert_eq!(keyboard_on(&desk, &mut world), Some(menu), "asked: {asked}");
        assert!(!desk.told(&mut world, menu).contains(&PanelTold::Dismissed));
        world.tap(KEY_B);
        assert_eq!(keys(&heard(&mut world, &desk.program)), taps(&[KEY_A, KEY_B]));
        assert_eq!(keys(&heard(&mut world, &other)), []);
        // It is the window the person works in once the menu is gone.
        desk.does(&mut world, move |client| client.end_panel(menu));
        world.tap(KEY_C);
        assert_eq!(keys(&heard(&mut world, &other)), taps(&[KEY_C]));
    }
}

#[test]
fn a_press_anywhere_but_on_a_menu_dismisses_it_and_reaches_what_it_hit() {
    let (mut world, window, desk) = with_a_window();
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
    world.click(100, 100);
    world.click(60, 50);
    assert_eq!(desk.told(&mut world, menu), []);
    heard(&mut world, &window);
    let (left, top) = crate::tests::middle((320, 200));
    world.click(left as i32 + 10, top as i32 + 20);
    assert_eq!(desk.told(&mut world, menu), [PanelTold::Dismissed]);
    let press = Heard::Button { code: u32::from(BTN_LEFT), pressed: true };
    let said = heard(&mut world, &window);
    assert!(said.contains(&press) && said.contains(&Heard::Keyboard(true)), "{said:?}");
    // It is told once, whatever else is pressed until it comes again.
    world.click(NOWHERE.0, NOWHERE.1);
    assert_eq!(desk.told(&mut world, menu), []);
    desk.does(&mut world, move |client| client.unmap_panel(menu));
    desk.does(&mut world, move |client| client.draw_panel(menu, Ink::Pattern(2)));
    desk.told(&mut world, menu);
    world.click(NOWHERE.0, NOWHERE.1);
    assert_eq!(desk.told(&mut world, menu), [PanelTold::Dismissed]);
}

#[test]
fn a_press_on_another_panel_dismisses_a_menu_and_one_that_does_not_ask_is_told_nothing() {
    let (mut world, _window, desk) = with_a_window();
    let bar = shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
    world.click(500, 740);
    assert_eq!(desk.told(&mut world, menu), [PanelTold::Dismissed]);
    assert_eq!(desk.told(&mut world, bar), []);
    let press = Heard::Button { code: u32::from(BTN_LEFT), pressed: true };
    assert!(heard(&mut world, &desk.program).contains(&press));
}

#[test]
fn escape_is_a_menu_s_own_key_and_dismisses_nothing() {
    let (mut world, _window, desk) = with_a_window();
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
    world.click(100, 100);
    heard(&mut world, &desk.program);
    world.tap(KEY_ESC);
    assert_eq!(desk.told(&mut world, menu), []);
    assert_eq!(keys(&heard(&mut world, &desk.program)), taps(&[KEY_ESC]));
}

#[test]
fn a_window_the_person_goes_to_takes_the_keyboard_from_a_menu_and_dismisses_it() {
    let (mut world, _window, desk) = with_a_window();
    let other = world.program();
    world.show(&other, (300, 200), 6);
    let menu = shows(&desk, &mut world, MENU, Keyboard::OnDemand, true);
    world.click(100, 100);
    heard(&mut world, &other);
    world.chord(KEY_LEFTALT, KEY_TAB);
    assert_eq!(desk.told(&mut world, menu), [PanelTold::Dismissed]);
    assert_eq!(keyboard_on(&desk, &mut world), None);
}

#[test]
fn the_pointer_is_told_where_it_is_on_a_panel_and_leaves_what_is_under_it() {
    let (mut world, window, desk) = with_a_window();
    let (left, top) = crate::tests::middle((320, 200));
    let (left, top) = (left as i32, top as i32);
    world.point(left + 5, top + 5);
    heard(&mut world, &window);
    let over = Lies { size: (100, 60), margin: [top, 0, 0, left], ..corner((0, 0)) };
    let panel = shows(&desk, &mut world, over, Keyboard::None, false);
    assert_eq!(heard(&mut world, &window), [Heard::Leave]);
    world.point(left + 40, top + 30);
    let said = heard(&mut world, &desk.program);
    assert!(
        matches!(said[..], [Heard::Enter(5.5, 5.5), .., Heard::Motion(40.5, 30.5)]),
        "{said:?}"
    );
    // Where it takes no input, the window under it has the pointer.
    desk.does(&mut world, move |client| client.panel_hears_in(panel, (0, 0, 20, 20)));
    assert_eq!(heard(&mut world, &desk.program), [Heard::Leave]);
    assert_eq!(heard(&mut world, &window), [Heard::Enter(40.5, 30.5)]);
}

#[test]
fn a_part_of_a_panel_shows_over_it_and_has_the_pointer_from_its_own_corner() {
    let (mut world, _window, desk) = with_a_window();
    let panel = shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    desk.does(&mut world, move |client| {
        client.part_of_panel(panel, (100, 10), (30, 20), Ink::Pattern(7))
    });
    assert_eq!(world.colour(100, 730), pattern::colour(7, 0, 0));
    assert_eq!(world.colour(99, 730), pattern::colour(2, 99, 10));
    world.point(105, 733);
    assert_eq!(heard(&mut world, &desk.program), [Heard::Enter(5.5, 3.5)]);
}

#[test]
fn a_press_on_a_panel_changes_nothing_of_the_windows() {
    let (mut world, first, desk) = with_a_window();
    let second = world.program();
    world.show(&second, (320, 200), 6);
    shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    world.point(NOWHERE.0, NOWHERE.1);
    let (first_said, second_said) = (heard(&mut world, &first), heard(&mut world, &second));
    assert!(first_said.contains(&Heard::Active(false)), "{first_said:?}");
    assert!(second_said.contains(&Heard::Active(true)), "{second_said:?}");
    world.click(500, 740);
    assert_eq!((heard(&mut world, &first), heard(&mut world, &second)), (vec![], vec![]));
}

#[test]
fn a_panel_over_a_full_screen_window_has_the_pointer_and_a_covered_one_does_not() {
    let (mut world, window, desk) = with_a_window();
    shows(&desk, &mut world, TASKBAR, Keyboard::None, false);
    fills(&mut world, &window, 6);
    heard(&mut world, &desk.program);
    world.point(500, 740);
    assert_eq!(heard(&mut world, &desk.program), []);
    desk.shows(&mut world, Layer::Top, corner((40, 40)), Ink::Pattern(3));
    world.point(10, 10);
    assert_eq!(heard(&mut world, &desk.program), [Heard::Enter(10.5, 10.5)]);
}

/// Has desktopd paste for the last key it was sent, and returns what became
/// of that.
fn pastes(desk: &Desk, world: &mut World) -> Vec<Pasted> {
    desk.does(world, Client::desktop_told);
    desk.does(world, |client| client.pastes_for_the_person("picked"));
    let told = desk.does(world, Client::desktop_told).into_iter();
    told.filter_map(|told| if let ShellTold::Pasted(how) = told { Some(how) } else { None })
        .collect()
}

#[test]
fn the_panel_gives_the_keyboard_back_for_a_paste_and_what_is_held_down_is_not_told() {
    const PASTE: u16 = 135;
    let (mut world, window, desk) = with_a_window();
    let panel = shows(&desk, &mut world, TASKBAR, Keyboard::OnDemand, false);
    world.click(500, 740);
    world.key(KEY_LEFTCTRL, true);
    world.key(KEY_A, true);
    assert_eq!(keyboard_on(&desk, &mut world), Some(panel));
    heard(&mut world, &window);
    assert_eq!(pastes(&desk, &mut world), [Pasted::Pressed]);
    assert_eq!(keyboard_on(&desk, &mut world), None);
    assert_eq!(keys(&heard(&mut world, &window)), taps(&[PASTE]));
    let with = world.ask(&window, |client| client.pressed_with().unwrap().unwrap());
    assert_eq!(with, (PASTE.into(), 0), "Ctrl is held down for the panel's sake");
    // What the person presses next comes with what they hold.
    world.key(KEY_B, true);
    heard(&mut world, &window);
    let (key, held) = world.ask(&window, |client| client.pressed_with().unwrap().unwrap());
    assert_eq!(key, u32::from(KEY_B));
    assert_ne!(held, 0);
}

#[test]
fn a_panel_keeps_the_keyboard_where_nothing_is_pressed_for_a_paste() {
    let mut world = World::one_screen();
    let elevated = world.program_as(Kind::Elevated);
    world.show(&elevated, (320, 200), 5);
    let desk = Desk::on(&mut world);
    let panel = shows(&desk, &mut world, TASKBAR, Keyboard::OnDemand, false);
    world.click(500, 740);
    world.tap(KEY_A);
    heard(&mut world, &elevated);
    assert_eq!(pastes(&desk, &mut world), [Pasted::Elevated]);
    assert_eq!(keyboard_on(&desk, &mut world), Some(panel));
    assert_eq!(keys(&heard(&mut world, &elevated)), []);
}
