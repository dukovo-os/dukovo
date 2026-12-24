// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd is told of the windows, and what it has done with one
//! (`dukovo_shell_windows_v1`).

use input::abi::{
    BTN_LEFT, KEY_A, KEY_D, KEY_DOWN, KEY_F4, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT,
    KEY_TAB, KEY_UP,
};
use window_protocols::client::ShellWindow;
use window_protocols::shell::{Layout, ScreenId, TITLE_MOST, state};
use window_protocols::title_bar::{Kind as WindowKind, bar};
use window_test::Heard;

use super::desks::{SUPER_CTRL, active, chord};
use super::desktopd::{Desktopd, shows, titled};
use super::typed::program;
use super::who::app;
use super::{Program, World, framed};
use crate::clients::Kind;
use crate::settings::Settings;

/// The application ID the test program gives its window.
const TEST: &str = "org.dukovo.window-test";

/// The titles of the windows desktopd is told of, in the order they
/// opened.
fn titles(world: &mut World, desktopd: &Desktopd) -> Vec<String> {
    desktopd.list(world).windows.iter().map(|window| window.title.clone()).collect()
}

/// The bits of how each is, in the same order.
fn states(world: &mut World, desktopd: &Desktopd) -> Vec<u32> {
    desktopd.list(world).windows.iter().map(|window| window.state).collect()
}

/// What `program` is told until it has all, whether its window shows or
/// not.
pub(super) fn told(world: &mut World, program: &Program) -> Vec<Heard> {
    world.ask(program, |client| {
        client.caught_up().unwrap();
        std::iter::from_fn(|| client.heard(std::time::Duration::ZERO).ok()).collect()
    })
}

#[test]
fn each_window_is_told_with_its_title_its_place_and_who_it_belongs_to() {
    let mut world = World::one_screen();
    let _first = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let _second = titled(&mut world, "Numbers");
    let list = desktopd.list(&mut world);
    let [one, two] = &list.windows[..] else { panic!("{list:?}") };
    assert_eq!((&*one.title, &*two.title), ("Letter", "Numbers"));
    assert_eq!((one.state, two.state), (0, state::ACTIVE));
    assert_eq!((&one.launcher, &*one.program, one.elevated), (&None, TEST, false));
    assert_eq!((one.screen, one.desktop), (Some(ScreenId::from(&output)), 0));
    // In the middle, the second a step down and right.
    let (layout, (x, y)) = framed((320, 200));
    let size = (layout.frame.w as u32, layout.frame.h as u32);
    assert_eq!(one.place, (x, y, size.0, size.1));
    assert_eq!(two.place, (x + 32, y + 32, size.0, size.1));
    assert!(two.used > one.used);
    assert_eq!(list.desktops.len(), 1);
    assert_eq!((list.desktops[0].count(), list.desktops[0].shown), (1, 0));
}

#[test]
fn nothing_is_said_while_nothing_changed_and_what_did_in_one_batch() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    desktopd.catches_up(&mut world);
    let batches = desktopd.windows.batches();
    // A frame of the program's changes nothing that is told.
    world.show(&program, (320, 200), 8);
    world.settle();
    desktopd.catches_up(&mut world);
    assert_eq!(desktopd.windows.batches(), batches);
    // The keys that maximize it change how it is, and where once its
    // program has drawn it so.
    chord(&mut world, &[KEY_LEFTMETA], KEY_UP);
    assert_eq!(desktopd.window(&mut world, 0).state, state::ACTIVE | state::MAXIMIZED);
    assert_eq!(desktopd.windows.batches(), batches + 1);
    world.follow(&program, (320, 200), 8);
    let window = desktopd.window(&mut world, 0);
    assert_eq!((window.place.0, window.place.1, window.place.2), (0, 0, 1024));
    assert_eq!(desktopd.windows.batches(), batches + 2);
}

#[test]
fn a_title_that_changes_all_the_time_is_told_once_a_frame_and_the_last_is_told() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "0");
    let desktopd = Desktopd::on(&mut world);
    desktopd.catches_up(&mut world);
    let (batches, frames) = (desktopd.windows.batches(), world.showed());
    // Each comes in a turn of its own of windowd's loop.
    for number in 1..=200 {
        world.ask(&program, move |client| {
            client.title(&number.to_string()).unwrap();
            client.caught_up().unwrap();
        });
    }
    assert_eq!(titles(&mut world, &desktopd), ["200"]);
    let (batches, frames) =
        (desktopd.windows.batches() - batches, (world.showed() - frames) as u64);
    assert!(batches <= frames + 1, "{batches} batches in {frames} frames");
    assert!(frames < 200, "{frames}");
}

#[test]
fn a_title_is_cut_on_a_character_s_edge_and_holds_no_control_character() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "");
    let desktopd = Desktopd::on(&mut world);
    world.ask(&program, |client| client.title("a\tb\u{1b}[31mc").unwrap());
    assert_eq!(titles(&mut world, &desktopd), ["ab[31mc"]);
    let long = format!("a{}", "\u{e9}".repeat(1500));
    world.ask(&program, move |client| client.title(&long).unwrap());
    let title = titles(&mut world, &desktopd).remove(0);
    assert_eq!(title, format!("a{}", "\u{e9}".repeat((TITLE_MOST - 1) / 2)));
}

#[test]
fn a_dialog_and_a_utility_window_are_not_told_and_a_dialog_counts_for_its_window() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let other = titled(&mut world, "Numbers");
    let desktopd = Desktopd::on(&mut world);
    assert_eq!(states(&mut world, &desktopd), [0, state::ACTIVE]);
    world.ask(&program, |client| client.dialog((160, 100), 9, None, false).unwrap());
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    let list = desktopd.list(&mut world);
    assert_eq!(list.windows.len(), 2);
    if !list.windows[0].active() {
        chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    }
    let list = desktopd.list(&mut world);
    assert!(list.windows[0].active() && list.windows[0].used > list.windows[1].used);
    // A window that says it is a tool of another's goes from the list, and
    // comes back.
    world.ask(&other, |client| client.hint(|bar| bar.hints(0, WindowKind::Utility)).unwrap());
    assert_eq!(titles(&mut world, &desktopd), ["Letter"]);
    world.ask(&other, |client| client.hint(|bar| bar.hints(0, WindowKind::Normal)).unwrap());
    assert_eq!(titles(&mut world, &desktopd), ["Letter", "Numbers"]);
}

#[test]
fn a_window_that_becomes_another_s_dialog_is_closed_to_desktopd() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let find = world.ask(&program, |client| client.dialog((160, 100), 9, None, false).unwrap());
    assert_eq!(titles(&mut world, &desktopd), ["Letter"]);
    world.ask(&program, move |client| client.fasten(find, false).unwrap());
    assert_eq!(titles(&mut world, &desktopd), ["Letter", "window-test dialog"]);
    world.ask(&program, move |client| client.fasten(find, true).unwrap());
    assert_eq!(titles(&mut world, &desktopd), ["Letter"]);
}

#[test]
fn a_window_that_is_gone_is_closed_and_a_request_for_it_does_nothing() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let window = desktopd.window(&mut world, 0).id;
    program.ends(&mut world);
    // The request is sent before the word is read.
    desktopd.windows.maximize(window, true).unwrap();
    assert!(desktopd.list(&mut world).windows.is_empty());
    assert!(!desktopd.is_ended(&mut world));
}

#[test]
fn how_a_window_is_is_told_in_the_bits_of_the_protocol() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let is = |world: &mut World| states(world, &desktopd)[0];
    chord(&mut world, &[KEY_LEFTMETA], KEY_LEFT);
    assert_eq!(is(&mut world), state::ACTIVE | state::SNAPPED);
    world.ask(&program, |client| client.full(true, None).unwrap());
    assert_eq!(is(&mut world), state::ACTIVE | state::FULLSCREEN);
    world.ask(&program, |client| client.full(false, None).unwrap());
    world.ask(&program, |client| client.minimize().unwrap());
    assert_eq!(is(&mut world) & (state::ACTIVE | state::MINIMIZED), state::MINIMIZED);
    let bits = bar::PRIVATE | bar::EDITED;
    let hinted = titled(&mut world, "Hinted");
    world.ask(&hinted, move |client| client.hint(|b| b.hints(bits, WindowKind::Normal)).unwrap());
    let states = states(&mut world, &desktopd);
    assert_eq!(states[1], state::ACTIVE | state::PRIVATE | state::EDITED);
}

#[test]
fn an_app_s_window_is_told_as_its_own_bundle_s_whatever_it_calls_itself() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let notes = world.program_as(app("org.example.notes"));
    shows(&mut world, &notes, "Settings");
    world.ask(&notes, |client| client.call_itself("org.dukovo.settings").unwrap());
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.launcher.as_deref(), Some("org.example.notes/main"));
    // The bundle's list has one that its window names.
    let named = |id: &str| launchers::Launcher { id: id.to_owned(), ..Default::default() };
    let quick = ["org.example.notes/main", "org.example.notes/quick"].map(named);
    world.desktop.set_bundles(quick.into());
    world.ask(&notes, |client| client.call_itself("org.example.notes.quick").unwrap());
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.launcher.as_deref(), Some("org.example.notes/quick"));
}

#[test]
fn an_elevated_window_is_told_as_a_program_s_with_its_title() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let elevated = world.program_as(Kind::Elevated);
    shows(&mut world, &elevated, "Disks");
    let window = desktopd.window(&mut world, 0);
    assert_eq!((&*window.title, window.launcher, window.elevated), ("Disks", None, true));
}

#[test]
fn a_terminal_the_system_started_is_told_as_the_terminal_s_and_no_other_program() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    world.desktop.terminal_started(40);
    let [terminal, other] = [40, 41].map(|process| program(&mut world, process, Kind::Own));
    shows(&mut world, &terminal, "Shell");
    shows(&mut world, &other, "Shell");
    let list = desktopd.list(&mut world);
    assert_eq!(list.windows[0].launcher.as_deref(), Some("terminal"));
    assert_eq!((&list.windows[1].launcher, &*list.windows[1].program), (&None, TEST));
}

#[test]
fn a_window_is_shown_on_its_own_desktop_and_out_of_the_minimized_ones() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let window = desktopd.window(&mut world, 0).id;
    world.ask(&program, |client| client.minimize().unwrap());
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let list = desktopd.list(&mut world);
    assert_eq!((list.desktops[0].count(), list.desktops[0].shown), (2, 1));
    let serial = desktopd.serial(&mut world);
    desktopd.windows.activate(window, serial).unwrap();
    let list = desktopd.list(&mut world);
    assert_eq!(list.desktops[0].shown, 0);
    assert_eq!(list.windows[0].state, state::ACTIVE);
    assert!(active(&mut world, &program));
}

#[test]
fn a_window_with_a_modal_dialog_gives_the_keyboard_to_the_dialog() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let dialog = world.ask(&program, |client| client.dialog((160, 100), 9, None, true).unwrap());
    let other = titled(&mut world, "Numbers");
    let desktopd = Desktopd::on(&mut world);
    assert!(active(&mut world, &other));
    let window = desktopd.window(&mut world, 0).id;
    let serial = desktopd.serial(&mut world);
    desktopd.windows.activate(window, serial).unwrap();
    assert!(desktopd.window(&mut world, 0).active());
    world.ask(&program, move |client| {
        client.caught_up().unwrap();
        assert!(client.dialog_active(dialog).unwrap() && !client.active());
    });
}

#[test]
fn a_close_reaches_the_one_window_and_a_close_of_all_each_of_the_app_with_one_serial() {
    let mut world = World::one_screen();
    let [one, two] = ["One", "Two"].map(|title| titled(&mut world, title));
    // The administrator's windows are apart from the person's, though the
    // program calls itself the same.
    let elevated = world.program_as(Kind::Elevated);
    shows(&mut world, &elevated, "Elevated");
    let desktopd = Desktopd::on(&mut world);
    let closed = |world: &mut World| {
        [&one, &two, &elevated].map(|program| told(world, program).contains(&Heard::Close))
    };
    closed(&mut world);
    let window = desktopd.window(&mut world, 1).id;
    let serial = desktopd.serial(&mut world);
    desktopd.windows.close(window, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(closed(&mut world), [false, true, false]);
    // What the person does once closes as many as they asked for.
    let [first, last] = [0, 2].map(|at| desktopd.window(&mut world, at).id);
    let serial = desktopd.serial(&mut world);
    desktopd.windows.close(first, serial).unwrap();
    desktopd.windows.close(last, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(closed(&mut world), [true, false, true]);
}

#[test]
fn a_window_is_maximized_put_back_and_minimized_as_by_its_menu() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let was = desktopd.window(&mut world, 0);
    // One that is where it was stays there.
    desktopd.windows.maximize(was.id, false).unwrap();
    assert_eq!(desktopd.window(&mut world, 0).place, was.place);
    desktopd.windows.maximize(was.id, true).unwrap();
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.state, state::ACTIVE | state::MAXIMIZED);
    desktopd.windows.maximize(was.id, false).unwrap();
    let window = desktopd.window(&mut world, 0);
    assert_eq!((window.state, window.place), (state::ACTIVE, was.place));
    // One that fills its screen is its program's.
    world.ask(&program, |client| client.full(true, None).unwrap());
    for on in [false, true] {
        desktopd.windows.maximize(was.id, on).unwrap();
        assert_eq!(desktopd.window(&mut world, 0).state, state::ACTIVE | state::FULLSCREEN);
    }
    world.ask(&program, |client| client.full(false, None).unwrap());
    // A snapped one is put back too.
    chord(&mut world, &[KEY_LEFTMETA], KEY_RIGHT);
    assert_eq!(desktopd.window(&mut world, 0).state, state::ACTIVE | state::SNAPPED);
    desktopd.windows.maximize(was.id, false).unwrap();
    assert_eq!(desktopd.window(&mut world, 0).place, was.place);
    desktopd.windows.minimize(was.id).unwrap();
    assert_eq!(desktopd.window(&mut world, 0).state, state::MINIMIZED);
}

#[test]
fn a_window_moves_to_a_desktop_of_any_screen_and_not_to_one_that_is_not_there() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let outputs = world.ask(&desktopd.program, |client| client.outputs());
    chord(&mut world, &SUPER_CTRL, KEY_D);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    let window = desktopd.window(&mut world, 0);
    assert_eq!(window.screen, Some(ScreenId::from(&outputs[0])));
    // To the desktop of its screen that does not show.
    desktopd.windows.move_to(window.id, &outputs[0], 1).unwrap();
    let there = desktopd.window(&mut world, 0);
    assert_eq!((there.desktop, there.place, there.active()), (1, window.place, false));
    assert!(!active(&mut world, &program));
    desktopd.windows.move_to(window.id, &outputs[1], 0).unwrap();
    let there = desktopd.window(&mut world, 0);
    assert_eq!((there.screen, there.desktop), (Some(ScreenId::from(&outputs[1])), 0));
    let (x, y, width, height) = there.place;
    assert!(x >= 0 && y >= 0 && x + width as i32 <= 800 && y + height as i32 <= 600);
    desktopd.windows.move_to(window.id, &outputs[1], 7).unwrap();
    assert_eq!(desktopd.window(&mut world, 0).place, there.place);
}

#[test]
fn a_window_on_all_desktops_shows_on_each_and_on_the_one_it_is_taken_back_on() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let window = desktopd.window(&mut world, 0).id;
    desktopd.windows.show_everywhere(window, true).unwrap();
    assert_eq!(desktopd.window(&mut world, 0).state, state::ACTIVE | state::EVERYWHERE);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    assert_eq!(desktopd.window(&mut world, 0).desktop, 1);
    assert_eq!(world.desktop.titles_shown(), ["Letter"]);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(world.desktop.titles_shown(), ["Letter"]);
    assert!(active(&mut world, &program));
    desktopd.windows.show_everywhere(window, false).unwrap();
    assert_eq!(desktopd.window(&mut world, 0).state, state::ACTIVE);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert!(world.desktop.titles_shown().is_empty());
    let told = desktopd.window(&mut world, 0);
    assert_eq!((told.desktop, told.state), (0, 0));
}

#[test]
fn a_desktop_that_is_asked_for_shows_with_the_window_last_used_on_it() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    for _ in 0..2 {
        chord(&mut world, &SUPER_CTRL, KEY_D);
    }
    let shown = |world: &mut World| desktopd.list(world).desktops[0].shown;
    assert_eq!(shown(&mut world), 2);
    let serial = desktopd.serial(&mut world);
    desktopd.windows.show_desktop(&output, 9, serial).unwrap();
    assert_eq!(shown(&mut world), 2);
    // The same press is no reason for another, and neither is none.
    for wrong in [serial, 0] {
        desktopd.windows.show_desktop(&output, 0, wrong).unwrap();
        assert_eq!(shown(&mut world), 2);
    }
    let serial = desktopd.serial(&mut world);
    desktopd.windows.show_desktop(&output, 0, serial).unwrap();
    assert_eq!(shown(&mut world), 0);
    assert!(active(&mut world, &program));
}

/// Three windows of which the first is minimized.
fn three(world: &mut World) -> [Program; 3] {
    let three = ["One", "Two", "Three"].map(|title| titled(world, title));
    world.ask(&three[0], |client| client.minimize().unwrap());
    world.settle();
    three
}

#[test]
fn a_desk_that_is_cleared_comes_back_with_its_order_and_its_keyboard() {
    let mut world = World::one_screen();
    let [one, two, three] = three(&mut world);
    // The second is worked in, over the third.
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(active(&mut world, &two));
    let desktopd = Desktopd::on(&mut world);
    let order = world.desktop.titles_shown();
    assert_eq!(order, ["Three", "Two"]);
    desktopd.windows.clear(0).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.desktop.titles_shown(), order, "the person did not ask");
    let serial = desktopd.serial(&mut world);
    desktopd.windows.clear(serial).unwrap();
    assert_eq!(states(&mut world, &desktopd), [state::MINIMIZED; 3]);
    assert!([&one, &two, &three].iter().all(|program| !active(&mut world, program)));
    // Super+D is the same, by windowd itself.
    chord(&mut world, &[KEY_LEFTMETA], KEY_D);
    assert_eq!(world.desktop.titles_shown(), order);
    assert_eq!(states(&mut world, &desktopd), [state::MINIMIZED, state::ACTIVE, 0]);
    assert!(active(&mut world, &two));
    // And again.
    chord(&mut world, &[KEY_LEFTMETA], KEY_D);
    assert!(world.desktop.titles_shown().is_empty());
    let serial = desktopd.serial(&mut world);
    desktopd.windows.clear(serial).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.desktop.titles_shown(), order);
}

#[test]
fn a_window_opened_on_a_cleared_desk_is_cleared_over_the_others_and_comes_back_with_them() {
    let mut world = World::one_screen();
    let _three = three(&mut world);
    let clear = |world: &mut World| chord(world, &[KEY_LEFTMETA], KEY_D);
    clear(&mut world);
    let _four = titled(&mut world, "Four");
    assert_eq!(world.desktop.titles_shown(), ["Four"]);
    clear(&mut world);
    assert!(world.desktop.titles_shown().is_empty());
    clear(&mut world);
    // "One" was minimized before the desk was cleared.
    assert_eq!(world.desktop.titles_shown(), ["Two", "Three", "Four"]);
}

#[test]
fn a_window_brought_forward_from_a_cleared_desk_comes_alone_and_is_the_persons_again() {
    let mut world = World::one_screen();
    let _three = three(&mut world);
    let clear = |world: &mut World| chord(world, &[KEY_LEFTMETA], KEY_D);
    clear(&mut world);
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    let [alone] = world.desktop.titles_shown().try_into().unwrap();
    // The person minimizes it: clearing the desk did not, and does not bring
    // it back.
    chord(&mut world, &[KEY_LEFTMETA], KEY_DOWN);
    assert!(world.desktop.titles_shown().is_empty());
    clear(&mut world);
    let mut others = vec!["Two", "Three"];
    others.retain(|title| *title != alone);
    assert_eq!(world.desktop.titles_shown(), others);
}

#[test]
fn a_window_that_ended_while_the_desk_was_cleared_does_not_come_back() {
    let mut world = World::one_screen();
    let [_one, two, three] = three(&mut world);
    let clear = |world: &mut World| chord(world, &[KEY_LEFTMETA], KEY_D);
    clear(&mut world);
    drop(three);
    world.settle();
    clear(&mut world);
    assert_eq!(world.desktop.titles_shown(), ["Two"]);
    // The keyboard is the one's that is there.
    assert!(active(&mut world, &two));
}

#[test]
fn a_desktopd_that_reads_nothing_of_the_windows_costs_the_desktop_nothing() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    drop(desktopd.windows);
    world.ask(&desktopd.program, |client| client.caught_up().unwrap());
    // It let the list go: the windows' objects hear nothing more.
    world.ask(&program, |client| client.title("Other").unwrap());
    world.click(10, 10);
    world.button(BTN_LEFT, false);
    world.tap(KEY_A);
    chord(&mut world, &[KEY_LEFTALT], KEY_F4);
    world.settle();
    world.desktop.set(&Settings::default()).unwrap();
    let ended = world.ask(&desktopd.program, |client| client.caught_up().is_err());
    assert!(!ended);
}

/// The screen's windows as desktopd is told of them: whether they lie as
/// they were arranged, and the group and the place of each.
type Laid = (bool, Vec<(u32, (i32, i32))>);

fn laid(world: &mut World, desktopd: &Desktopd) -> Laid {
    let list = desktopd.list(world);
    let place = |window: &ShellWindow| (window.group, (window.place.0, window.place.1));
    (list.desktops[0].arranged, list.windows.iter().map(place).collect())
}

#[test]
fn windows_are_laid_side_by_side_and_put_back_and_desktopd_is_told_of_both() {
    let mut world = World::one_screen();
    let programs = ["One", "Two"].map(|title| titled(&mut world, title));
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let before = laid(&mut world, &desktopd);
    assert!(!before.0 && before.1.iter().all(|(group, _)| *group == 0));
    desktopd.windows.arrange(&output, Some(Layout::Halves)).unwrap();
    let (arranged, windows) = laid(&mut world, &desktopd);
    let [(one, at_one), (two, at_two)] = windows[..] else { panic!("{windows:?}") };
    // The one used last is the first of the two halves.
    assert!(arranged && one != 0 && one == two, "{one} {two}");
    assert_eq!((at_two, at_one.1), ((0, 0), 0));
    assert!(at_one.0 > 400, "{at_one:?}");
    // Nothing is said again while nothing changes.
    let batches = desktopd.windows.batches();
    world.settle();
    let list = desktopd.list(&mut world);
    assert_eq!(desktopd.windows.batches(), batches);
    let suit = [Layout::Halves, Layout::TwoThirds, Layout::Quarters, Layout::Stacked];
    assert_eq!(list.desktops[0].layouts, suit);
    desktopd.windows.arrange(&output, None).unwrap();
    assert_eq!(laid(&mut world, &desktopd), before);
    // Once the person changed one it says so, and that one stays.
    desktopd.windows.arrange(&output, Some(Layout::Halves)).unwrap();
    assert!(laid(&mut world, &desktopd).0);
    chord(&mut world, &[KEY_LEFTMETA], KEY_UP);
    let changed = laid(&mut world, &desktopd);
    assert!(!changed.0);
    desktopd.windows.arrange(&output, None).unwrap();
    let after = laid(&mut world, &desktopd);
    assert_eq!((after.0, after.1[0], after.1[1].1), (false, before.1[0], changed.1[1].1));
    drop(programs);
}

#[test]
fn a_group_comes_forward_together_for_a_person_s_serial_alone() {
    let mut world = World::one_screen();
    let [one, two] = ["One", "Two"].map(|title| titled(&mut world, title));
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    desktopd.windows.arrange(&output, Some(Layout::Halves)).unwrap();
    let group = desktopd.window(&mut world, 0).group;
    let over = titled(&mut world, "Three");
    let minimized = desktopd.window(&mut world, 0).id;
    desktopd.windows.minimize(minimized).unwrap();
    let serial = desktopd.serial(&mut world);
    let hidden = |world: &mut World| states(world, &desktopd)[0] & state::MINIMIZED != 0;
    desktopd.windows.show_group(group, serial + 1000).unwrap();
    // One that no window is in is passed over, though a person asks.
    desktopd.windows.show_group(group + 7, serial).unwrap();
    assert!(hidden(&mut world) && active(&mut world, &over));
    let serial = desktopd.serial(&mut world);
    desktopd.windows.show_group(group, serial).unwrap();
    assert!(!hidden(&mut world));
    assert!(active(&mut world, &one) || active(&mut world, &two));
    // Both lie over the third, which is in the middle.
    let order = world.desktop.titles_shown();
    assert_eq!(order.iter().position(|title| title == "Three"), Some(0), "{order:?}");
}
