// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What desktopd may ask of the windows, in any order and with any
//! numbers: the desktop goes on, and what it tells of the windows holds
//! together. The panels have the same in `panels/any.rs`.

use input::abi::{KEY_D, KEY_LEFT, KEY_LEFTMETA, KEY_RIGHT};
use window_protocols::shell::state;

use super::World;
use super::desks::chord;
use super::desktopd::{Desktopd, titled};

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
                    drop(programs.swap_remove(at));
                    world.settle();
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
                assert!(desktops.shown < desktops.count, "{at}");
            }
            assert!(!desktopd.is_ended(&mut world), "{at}");
        }
    }
}
