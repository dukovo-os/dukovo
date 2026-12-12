// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A locked screen session: its toplevels are suspended (xdg-shell's
//! `suspended` state) until it is unlocked, and those that come while it
//! is locked are born suspended. The banners that wait are in
//! `notices`.

use super::World;

#[test]
fn a_locked_desktop_suspends_each_toplevel_and_an_unlocked_one_does_not() {
    let mut world = World::one_screen();
    let first = world.program();
    world.show(&first, (320, 200), 1);
    assert_eq!(world.desktop.suspended_toplevels(), [false]);
    let now = world.now();
    world.desktop.lock(true, now);
    world.settle();
    assert_eq!(world.desktop.suspended_toplevels(), [true]);
    // A window that opens while it is locked is suspended from its first
    // configure on.
    let second = world.program();
    world.show(&second, (200, 120), 2);
    assert_eq!(world.desktop.suspended_toplevels(), [true, true]);
    let now = world.now();
    world.desktop.lock(false, now);
    world.settle();
    assert_eq!(world.desktop.suspended_toplevels(), [false, false]);
}
