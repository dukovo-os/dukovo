// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A drag that the person carries over desktopd's surfaces. The press it
//! began with went to another program, so desktopd has no serial of it: each
//! step lets desktopd bring up one window to drop on, and do nothing else.

use input::abi::BTN_LEFT;
use window_protocols::shell::state;
use window_test::panels::{Ink, Layer};
use window_test::{Heard, KINDS};

use super::TASKBAR;
use super::driven::{Driven, heard_by};

/// A place on the taskbar, and one on both windows.
const ON_TASKBAR: (i32, i32) = (500, 740);
const ON_WINDOW: (u32, u32) = (512, 384);

/// Something the person did a while ago, or nothing.
const NO_SERIAL: u32 = 0;

/// A desktopd with a taskbar and two windows, from the second of which the
/// person drags something.
fn dragged() -> Driven {
    let mut driven = Driven::with(&["One", "Two"]);
    driven.desk.shows(&mut driven.world, Layer::Panel, TASKBAR, Ink::Pattern(3));
    driven.world.drags_as(&driven.programs[1], ON_WINDOW, (&KINDS, None));
    driven
}

/// desktopd asks to raise the window at `at` without a serial. Returns
/// whether the person works in it after that.
fn raises(driven: &mut Driven, at: usize) -> bool {
    let window = driven.number(at);
    driven.windows.activate(window, NO_SERIAL).unwrap();
    driven.answers();
    driven.windows.list().windows[at].state & state::ACTIVE != 0
}

/// Carries the drag to `at`.
fn goes_to(driven: &mut Driven, at: (i32, i32)) {
    driven.world.point(at.0, at.1);
    driven.world.settle();
}

#[test]
fn a_drag_over_a_panel_raises_one_window_at_each_step() {
    let mut driven = dragged();
    assert!(!raises(&mut driven, 0), "it is over a window");
    goes_to(&mut driven, ON_TASKBAR);
    assert!(raises(&mut driven, 0));
    assert!(!raises(&mut driven, 1), "the step is spent");
    goes_to(&mut driven, (ON_TASKBAR.0 + 60, ON_TASKBAR.1));
    assert!(raises(&mut driven, 1));
}

#[test]
fn a_drag_over_a_panel_closes_nothing_and_ends_with_its_drop() {
    let mut driven = dragged();
    goes_to(&mut driven, ON_TASKBAR);
    let window = driven.number(0);
    driven.windows.close(window, NO_SERIAL).unwrap();
    driven.answers();
    let heard = heard_by(&mut driven.world, &driven.programs[0]);
    assert!(!heard.contains(&Heard::Close));
    // What the step is for it still does, and the pointer alone lets nothing.
    assert!(raises(&mut driven, 0));
    driven.world.button(BTN_LEFT, false);
    goes_to(&mut driven, (ON_TASKBAR.0 + 60, ON_TASKBAR.1));
    assert!(!raises(&mut driven, 1));
}
