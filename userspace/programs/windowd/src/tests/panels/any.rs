// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Panels that lie, draw, take the keyboard and go in any order and with
//! any numbers: a desktopd that breaks the protocol is ended, and the
//! desktop goes on as if there had been none.

use input::abi::{KEY_A, KEY_ESC};

use super::super::any::Any;
use super::*;

/// The sizes a panel says it has, the greatest one row high.
const SIZES: [(u32, u32); 8] =
    [(0, 48), (48, 0), (0, 0), (1, 1), (300, 200), (2000, 1200), (16384, 1), (1, 16384)];

/// How far off an edge it says it keeps, and how much it reserves.
const MARGINS: [i32; 6] = [0, 0, 12, 900, i32::MIN, i32::MAX];
const RESERVES: [u32; 6] = [0, 0, 48, 700, 5000, u32::MAX];

fn lies(any: &mut Any) -> Lies {
    Lies {
        size: any.of(&SIZES),
        edges: (any.number() % 16) as u32,
        margin: std::array::from_fn(|_| any.of(&MARGINS)),
        reserve: any.of(&RESERVES),
    }
}

#[test]
fn whatever_desktopd_asks_of_its_panels_the_desktop_goes_on() {
    for seed in 0..4 {
        let mut any = Any::new(seed);
        let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
        let program = world.program();
        world.show(&program, (320, 200), 5);
        let mut desk = Desk::on(&mut world);
        let mut panels = 0;
        for _ in 0..150 {
            let panel = any.number() as usize % (panels + 1);
            let (lies, serial) = (lies(&mut any), any.of(&[None, Some(0), Some(u32::MAX)]));
            let (screen, layer) =
                (any.of(&[0, 1]), any.of(&[Layer::Background, Layer::Panel, Layer::Top]));
            let what = any.number() % 10;
            let makes = panels == panel;
            let done = world.ask(&desk.program, move |client| match what {
                _ if makes => client.show_panel(screen, layer, lies, Ink::Pattern(3)).map(|_| ()),
                0 | 1 => client.lay_panel(panel, lies).and_then(|()| client.commit_panel(panel)),
                2 => client.draw_panel(panel, Ink::Pattern(4)),
                3 => client.unmap_panel(panel),
                4 => client.end_panel(panel),
                5 | 6 => client.panel_takes_keys(panel, serial),
                7 => client.commit_panel(panel),
                8 => client.panel_leaves_keys(panel),
                _ => client.panel_told(panel).map(|_| ()),
            });
            panels += usize::from(makes);
            world.settle();
            match any.number() % 4 {
                0 => world.click(any.of(&[0, 500, 1800]), any.of(&[0, 300, 760])),
                1 => world.tap(any.of(&[KEY_A, KEY_ESC])),
                _ => {}
            }
            if done.is_err() {
                desk.ends(&mut world);
                desk = Desk::on(&mut world);
                panels = 0;
            }
        }
        // What they reserved stays for the desktopd that follows this one,
        // and here none is to.
        world.desktop.end_desktopd();
        world.settle();
        drop(desk);
        // Nothing is left of them: a window that opens lies in the middle
        // of the whole screen, the first, where the person pressed last, a
        // step from where the one before it opened.
        program.ends(&mut world);
        world.click(500, 760);
        let program = world.program();
        world.show(&program, (320, 200), 6);
        // The other screen may tell of a frame before this one shows it.
        world.settle();
        let (left, top) = middle((320, 200));
        assert_eq!(world.colour(left + 32, top + 32), pattern::colour(6, 0, 0), "seed {seed}");
        assert_eq!(world.colour(500, 760), BACKGROUND, "seed {seed}");
    }
}
