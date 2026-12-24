// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wheel over desktopd's surfaces: a step of it has no serial, and lets
//! desktopd go to one other desktop, and do nothing else.

use launchers::Launcher;
use smithay::backend::input::AxisSource;
use window_protocols::shell::{How, state};
use window_test::Heard;
use window_test::panels::{Ink, Layer};

use super::TASKBAR;
use super::driven::{Driven, heard_by};

/// A place on the taskbar, and one on the window.
const ON_TASKBAR: (i32, i32) = (500, 740);
const ON_WINDOW: (i32, i32) = (512, 384);

/// Something the person did a while ago, or nothing.
const NO_SERIAL: u32 = 0;

/// A desktopd with a taskbar on a screen that has two desktops, the first of
/// which shows with a window.
fn with_two_desktops() -> Driven {
    let mut driven = Driven::with(&["One"]);
    driven.desk.shows(&mut driven.world, Layer::Panel, TASKBAR, Ink::Pattern(3));
    let output = driven.desk.does(&mut driven.world, |client| Ok(client.outputs()[0].clone()));
    driven.windows.add_desktop(&output).unwrap();
    assert_eq!(shows(&mut driven), (0, 2));
    driven
}

/// Which desktop shows, of how many.
fn shows(driven: &mut Driven) -> (u32, u32) {
    driven.answers();
    let desktops = &driven.windows.list().desktops[0];
    (desktops.shown, desktops.count())
}

/// desktopd asks for the desktop `to` without a serial of the person's.
/// Returns whether it came to show.
fn goes_to(driven: &mut Driven, to: u32) -> bool {
    let output = driven.desk.does(&mut driven.world, |client| Ok(client.outputs()[0].clone()));
    driven.windows.show_desktop(&output, to, NO_SERIAL).unwrap();
    shows(driven).0 == to
}

/// The wheel turns by a notch with the pointer at `at`.
fn turns(driven: &mut Driven, at: (i32, i32)) {
    driven.world.point(at.0, at.1);
    let now = driven.world.now();
    driven.world.desktop.wheel(now, 120, 0);
    driven.world.settle();
}

#[test]
fn a_step_of_the_wheel_over_a_panel_goes_to_one_other_desktop() {
    let mut driven = with_two_desktops();
    assert!(!goes_to(&mut driven, 1), "nobody turned it");
    turns(&mut driven, ON_TASKBAR);
    assert!(goes_to(&mut driven, 1));
    assert!(!goes_to(&mut driven, 0), "the step is spent");
    // So do fingers that scroll there.
    let now = driven.world.now();
    driven.world.desktop.scrolled(now, AxisSource::Finger, 0.0, 15.0);
    assert!(goes_to(&mut driven, 0));
    assert!(!goes_to(&mut driven, 1));
}

#[test]
fn a_wheel_that_turns_over_a_window_is_nothing_of_desktopd_s() {
    let mut driven = with_two_desktops();
    turns(&mut driven, ON_WINDOW);
    assert!(!goes_to(&mut driven, 1));
}

#[test]
fn a_step_of_the_wheel_raises_closes_clears_and_starts_nothing_for_the_person() {
    const NOTES: &str = "org.example.notes/main";
    let mut driven = with_two_desktops();
    let bundle = Launcher { id: NOTES.to_owned(), ..Launcher::default() };
    driven.world.desktop.set_bundles(vec![bundle]);
    let window = driven.number(0);
    driven.windows.minimize(window).unwrap();
    turns(&mut driven, ON_TASKBAR);
    driven.windows.activate(window, NO_SERIAL).unwrap();
    driven.windows.close(window, NO_SERIAL).unwrap();
    driven.desk.does(&mut driven.world, |client| {
        Ok(client.desktop()?.launch(1, NOTES, "", "", How::Person, NO_SERIAL)?)
    });
    driven.answers();
    let list = driven.windows.list();
    assert_eq!((list.windows.len(), list.windows[0].state), (1, state::MINIMIZED));
    let starts = driven.world.desktop.take_launches();
    assert!(matches!(&starts[..], [start] if !start.by_person), "{starts:?}");
    // With the window there, there is something to clear.
    let serial = driven.serial();
    driven.windows.activate(window, serial).unwrap();
    driven.windows.clear(NO_SERIAL).unwrap();
    driven.answers();
    assert_eq!(driven.windows.list().windows[0].state, state::ACTIVE);
    assert!(!heard_by(&mut driven.world, &driven.programs[0]).contains(&Heard::Close));
    // What the step is for it still does.
    assert!(goes_to(&mut driven, 1));
}

#[test]
fn a_wheel_that_turned_for_one_desktopd_is_nothing_to_the_next() {
    let mut driven = with_two_desktops();
    turns(&mut driven, ON_TASKBAR);
    let Driven { mut world, programs, desk, windows, keys } = driven;
    drop((windows, keys));
    desk.ends(&mut world);
    let mut next = Driven::on(world, &[]);
    next.programs = programs;
    assert_eq!(shows(&mut next), (0, 2));
    assert!(!goes_to(&mut next, 1));
}
