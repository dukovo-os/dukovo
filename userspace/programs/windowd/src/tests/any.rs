// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd may ask of the windows, in any order and with any
//! numbers: the desktop goes on, and what it tells of the windows holds
//! together. The panels have the same in `panels/any.rs`.

use input::abi::{KEY_D, KEY_LEFT, KEY_LEFTMETA, KEY_RIGHT};
use window_protocols::client::{SceneTarget, ShellScene};
use window_protocols::shell::{SceneKind, state};

use super::World;
use super::desks::{SUPER_CTRL, chord};
use super::desktopd::{Desktopd, titled};
use super::moving::{Shot, is_at_rest, pass, press};

/// Numbers in an order that looks like chance and is the same each time.
pub(super) struct Any(u64);

impl Any {
    pub(super) fn new(seed: u64) -> Any {
        Any(seed)
    }

    /// The next number (splitmix64).
    pub(super) fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// One of `those`.
    pub(super) fn of<T: Copy>(&mut self, those: &[T]) -> T {
        those[(self.number() % those.len() as u64) as usize]
    }
}

#[test]
fn whatever_desktopd_asks_of_the_windows_what_it_is_told_holds_together() {
    for seed in 0..3 {
        let mut any = Any::new(seed);
        let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
        let desktopd = Desktopd::on(&mut world);
        let outputs = world.ask(&desktopd.program, |client| client.outputs());
        let mut programs = vec![titled(&mut world, "One"), titled(&mut world, "Two")];
        for step in 0..40 {
            let ids: Vec<u64> =
                desktopd.list(&mut world).windows.iter().map(|window| window.id).collect();
            let id = if ids.is_empty() { u64::MAX } else { any.of(&ids) };
            let on = any.of(&[true, false]);
            let fresh = desktopd.serial(&mut world);
            let serial = any.of(&[fresh, fresh, 0, u32::MAX]);
            let (output, desktop) = (&outputs[any.of(&[0, 1])], any.of(&[0, 1, 2, u32::MAX]));
            let windows = &desktopd.windows;
            let what = any.number() % 12;
            if ids.is_empty() && what < 6 {
                continue;
            }
            match what {
                0 => windows.activate(id, serial).unwrap(),
                1 => windows.minimize(id).unwrap(),
                2 => windows.maximize(id, on).unwrap(),
                3 => windows.close(id, serial).unwrap(),
                4 => windows.move_to(id, output, desktop).unwrap(),
                5 => windows.show_everywhere(id, on).unwrap(),
                6 => windows.clear(serial).unwrap(),
                7 => windows.show_desktop(output, desktop, serial).unwrap(),
                8 => chord(&mut world, &[KEY_LEFTMETA], any.of(&[KEY_D, KEY_LEFT, KEY_RIGHT])),
                9 => world.click(any.of(&[0, 500, 1800]), any.of(&[0, 300, 760])),
                10 if programs.len() < 6 => programs.push(titled(&mut world, "More")),
                _ if programs.len() > 1 => {
                    let at = any.number() as usize % programs.len();
                    programs.swap_remove(at).ends(&mut world);
                }
                _ => {}
            }
            let list = desktopd.list(&mut world);
            let at = format!("seed {seed}, step {step}: {list:?}");
            let mut ids: Vec<u64> = list.windows.iter().map(|window| window.id).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), list.windows.len(), "{at}");
            let active = list.windows.iter().filter(|window| window.active());
            assert!(active.clone().count() <= 1, "{at}");
            assert!(active.clone().all(|window| !window.is(state::MINIMIZED)), "{at}");
            assert_eq!(list.desktops.len(), 2, "{at}");
            for desktops in &list.desktops {
                assert!(desktops.shown < desktops.count(), "{at}");
            }
            assert!(!desktopd.is_ended(&mut world), "{at}");
        }
    }
}

/// Where the corner of a box may be that desktopd says, and how long its
/// sides.
const PLACES: [i32; 6] = [0, 40, 700, -300, i32::MIN, i32::MAX];
const LENGTHS: [u32; 6] = [0, 1, 160, 400, 3000, u32::MAX];

/// Asks something of the view `scene` for the window `window`.
fn asks_of_view(any: &mut Any, desktopd: &Desktopd, scene: &ShellScene, window: u64) {
    let (windows, strength) = (&desktopd.windows, any.of(&[0, 1, 500, 1000, u32::MAX]));
    let for_ms = any.of(&[0, 1, 100, 200, u32::MAX]);
    let place = (any.of(&PLACES), any.of(&PLACES), any.of(&LENGTHS), any.of(&LENGTHS));
    // The window may be gone by the time that it is named.
    let _ = match any.number() % 8 {
        0..=2 => scene.set_target(SceneTarget { window, place, strength }, windows),
        3 => scene.unset_target(window, windows),
        4 => scene.set_front(window, windows),
        5 => scene.set_ground(strength),
        6 => scene.commit(for_ms),
        _ => scene.leave(for_ms),
    };
}

#[test]
fn whatever_desktopd_does_with_the_windows_they_are_themselves_once_it_is_gone() {
    for seed in 0..4 {
        let mut any = Any::new(seed);
        let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
        let mut programs = vec![titled(&mut world, "One"), titled(&mut world, "Two")];
        let desktopd = Desktopd::on(&mut world);
        world.motion(seed % 2 == 0);
        let outputs = world.ask(&desktopd.program, |client| client.outputs());
        let mut scenes = [None, None];
        for step in 0..80 {
            let ids: Vec<u64> =
                desktopd.windows.list().windows.iter().map(|window| window.id).collect();
            let id = if ids.is_empty() { u64::MAX } else { any.of(&ids) };
            let (on, at) = (any.of(&[true, false]), any.of(&[0, 1]));
            // A window that is gone is not peeked at.
            match any.number() % 16 {
                0 | 1 if scenes[at].is_some() => scenes[at] = None,
                0 | 1 => {
                    let made = desktopd.shell.scene(&outputs[at], SceneKind::Spread);
                    scenes[at] = Some(made.unwrap());
                }
                2 => drop(desktopd.windows.peek(id, on)),
                3 => desktopd.windows.look_through(&outputs[at], on).unwrap(),
                4 => press(&mut world, &[KEY_LEFTMETA], KEY_D),
                5 => press(&mut world, &SUPER_CTRL, any.of(&[KEY_D, KEY_LEFT, KEY_RIGHT])),
                6 => world.click(any.of(&[4, 500, 1800]), any.of(&[4, 300, 760])),
                7 if programs.len() < 5 => programs.push(titled(&mut world, "More")),
                8 if programs.len() > 1 => {
                    let at = any.number() as usize % programs.len();
                    programs.swap_remove(at).ends(&mut world);
                }
                _ => {
                    if let Some(scene) = &scenes[at] {
                        asks_of_view(&mut any, &desktopd, scene, id);
                    }
                }
            }
            assert!(!desktopd.is_ended(&mut world), "seed {seed}, step {step}");
            pass(&mut world, any.of(&[0, 0, 30, 90, 300]));
        }
        drop((scenes, desktopd));
        is_at_rest(&mut world);
        assert!(world.desktop.shell().windows.at_rest(), "seed {seed}");
        // A frame that is drawn from nothing shows the same.
        let shots = [0, 1].map(|screen| Shot::of(&mut world, screen));
        world.kernel.borrow_mut().lend(false);
        world.settle();
        world.kernel.borrow_mut().lend(true);
        is_at_rest(&mut world);
        assert_eq!(shots, [0, 1].map(|screen| Shot::of(&mut world, screen)), "seed {seed}");
    }
}
