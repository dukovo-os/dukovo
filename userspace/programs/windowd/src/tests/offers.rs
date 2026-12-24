// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boxes of tiles that a snap offers for the free zones
//! ([`crate::offers`]): what of the screen is drawn again as another tile is
//! the chosen one. What the boxes show and do is tested with the snap itself.

use input::abi::{KEY_LEFT, KEY_TAB, KEY_UP};
use window_frame::Rect;

use super::snap::{LOWER_LEFT, RIGHT_HALF, arrow, boxed, shows_offer, tile_middle};
use super::{Program, World};

/// A desktop whose window Three fills the upper left quarter, with the
/// windows One and Two offered for the right half and the lower left quarter.
fn offered() -> (World, [Program; 3]) {
    let mut world = World::one_screen();
    let programs = [(7, "One"), (8, "Two"), (9, "Three")].map(|(seed, title)| {
        let program = world.program();
        world.show(&program, (320, 200), seed);
        world.ask(&program, move |client| client.title(title)).unwrap();
        program
    });
    world.settle();
    arrow(&mut world, &programs[2], KEY_LEFT, 10);
    arrow(&mut world, &programs[2], KEY_UP, 11);
    (world, programs)
}

/// Which of the boxes in `areas` any of the main picture was drawn again of
/// since the frame `from`.
fn drawn_since(world: &World, from: usize, areas: [((i32, i32), (i32, i32)); 2]) -> [bool; 2] {
    let damage = world.showed_since(from).into_iter().flat_map(|showed| showed.damage);
    let drawn: Vec<Rect> = damage
        .map(|rect| Rect::new(rect.x, rect.y, rect.width as i32, rect.height as i32))
        .collect();
    areas.map(|area| {
        let ((x, y), grid) = boxed(area, 2);
        let its = Rect::new(x, y, grid.size.0, grid.size.1);
        drawn.iter().any(|rect| rect.shared(&its).w > 0 && rect.shared(&its).h > 0)
    })
}

#[test]
fn another_tile_has_the_boxes_it_is_and_was_in_drawn_again_and_no_other() {
    let (mut world, _programs) = offered();
    let titles = ["Two", "One"];
    let shows = |world: &mut World, right: Option<usize>, left: Option<usize>| {
        shows_offer(world, RIGHT_HALF, &titles, right);
        shows_offer(world, LOWER_LEFT, &titles, left);
    };
    shows(&mut world, Some(0), None);
    let by_key = |world: &mut World| {
        world.tap(KEY_TAB);
        world.settle();
    };
    let areas = [RIGHT_HALF, LOWER_LEFT];
    let from = world.showed();
    by_key(&mut world);
    assert_eq!(drawn_since(&world, from, areas), [true, false]);
    shows(&mut world, Some(1), None);
    // On to the first tile of the other box.
    let from = world.showed();
    by_key(&mut world);
    assert_eq!(drawn_since(&world, from, areas), [true, true]);
    shows(&mut world, None, Some(0));
    // The pointer comes to the second tile there.
    let (x, y) = tile_middle(LOWER_LEFT, 2, 1);
    let from = world.showed();
    world.point(x, y);
    world.settle();
    assert_eq!(drawn_since(&world, from, areas), [false, true]);
    shows(&mut world, None, Some(1));
    // Over the tile it changes nothing more.
    let from = world.showed();
    world.point(x + 5, y + 5);
    world.settle();
    assert_eq!(drawn_since(&world, from, areas), [false, false]);
}
