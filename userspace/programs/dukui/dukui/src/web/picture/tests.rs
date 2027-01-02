// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dukui_render::scene::Scene;
use dukui_render::tiles::{CallingThread, Pixels, Renderer};

use super::*;
use crate::layout::{Rect, Size};
use crate::web::files;

/// A buffer of `width` by `height` pixels, each of its row and column.
fn buffer(width: u32, height: u32, stride: u32) -> File {
    let mut bytes = Vec::new();
    for row in 0..height {
        let mut line: Vec<u8> = (0..width)
            .flat_map(|column| [column as u8, row as u8, (column >> 8) as u8, 255])
            .collect();
        line.resize(stride as usize, 0);
        bytes.extend(line);
    }
    files::put(&bytes, u32::MAX).unwrap().0
}

fn damage(rects: &[[i32; 4]]) -> Vec<u8> {
    rects.iter().flatten().flat_map(|number| number.to_ne_bytes()).collect()
}

/// The page's squares, to see which of them are the same ones later.
fn squares(pictures: &Pictures) -> Vec<Option<Sprite>> {
    pictures.surfaces[&PAGE].squares.clone()
}

fn changed(before: &[Option<Sprite>], after: &[Option<Sprite>]) -> Vec<usize> {
    let same = |(one, other): (&Option<Sprite>, &Option<Sprite>)| one == other;
    (0..after.len()).filter(|at| !same((&before[*at], &after[*at]))).collect()
}

#[test]
fn only_the_squares_that_changed_are_made_again() {
    let mut pictures = Pictures::default();
    assert!(!pictures.has_page());
    // Three squares by three, the last ones cut off.
    for number in [1, 2] {
        pictures.add(number, buffer(300, 260, 1280), (300, 260), 1280);
    }
    pictures.drawn(PAGE, 1, &damage(&[[0, 0, 1, 1]]), 1.0);
    let first = squares(&pictures);
    assert_eq!(first.len(), 9);
    assert!(first.iter().all(Option::is_some), "a new size draws all of it");
    let sizes: Vec<Size> = first.iter().flatten().map(Sprite::size).collect();
    assert_eq!((sizes[0], sizes[8]), (Size::new(128.0, 128.0), Size::new(44.0, 4.0)));

    pictures.drawn(PAGE, 2, &damage(&[[130, 10, 2, 16]]), 1.0);
    let second = squares(&pictures);
    assert_eq!(changed(&first, &second), [1], "the cursor blinks in one square");
    pictures.drawn(PAGE, 1, &damage(&[[127, 127, 2, 2], [299, 259, 9, 9]]), 1.0);
    let third = squares(&pictures);
    assert_eq!(changed(&second, &third), [0, 1, 3, 4, 8]);
    pictures.drawn(PAGE, 2, &[], 1.0);
    assert_eq!(changed(&third, &squares(&pictures)).len(), 9, "no damage is all of it");
}

#[test]
fn what_the_engine_draws_is_what_shows() {
    let mut pictures = Pictures::default();
    pictures.add(1, buffer(300, 200, 1200), (300, 200), 1200);
    pictures.drawn(PAGE, 1, &[], 2.0);
    let mut scene = Scene::new(2.0);
    let bounds = Rect::new(Point::new(0.0, 0.0), Size::new(150.0, 100.0));
    pictures.draw(&mut Painter::new(&mut scene, bounds));
    let mut drawn = vec![0; 300 * 200 * 4];
    let mut pixels = Pixels::new(&mut drawn, 300, 200, 1200).unwrap();
    Renderer::new().draw(&scene, &mut pixels, None, &CallingThread);
    for (x, y) in [(0_usize, 0_usize), (127, 5), (128, 5), (299, 199), (255, 128)] {
        let at = (y * 300 + x) * 4;
        // Blue is first in the engine's pixels and last in ours.
        let wanted = [(x >> 8) as u8, y as u8, x as u8, 255];
        assert_eq!(drawn[at..at + 4], wanted, "the pixel at {x}, {y}");
    }
}

#[test]
fn a_list_shows_over_the_page_until_it_closes() {
    let mut pictures = Pictures::default();
    pictures.add(1, buffer(40, 40, 160), (40, 40), 160);
    pictures.drawn(3, 1, &[], 1.0);
    assert!(!pictures.surfaces.contains_key(&3), "it is nowhere yet");
    pictures.place(3, Point::new(5.0, 9.0), 40);
    pictures.drawn(3, 1, &[], 1.0);
    assert_eq!(pictures.surfaces[&3].at, Point::new(5.0, 9.0));
    assert_eq!(pictures.surfaces[&3].squares.len(), 1);
    pictures.place(3, Point::new(0.0, 0.0), 0);
    assert!(!pictures.surfaces.contains_key(&3));
    pictures.place(PAGE, Point::new(5.0, 9.0), 40);
    assert!(!pictures.surfaces.contains_key(&PAGE), "the page itself has one place");
}

#[test]
fn a_buffer_that_is_not_what_it_says_draws_nothing() {
    let mut pictures = Pictures::default();
    let file = || buffer(8, 8, 32);
    for (size, stride) in
        [((0, 8), 32), ((8, 0), 32), ((8, 8), 31), ((16_385, 8), 65_540), ((8, 8), u32::MAX)]
    {
        pictures.add(1, file(), size, stride);
        assert!(pictures.buffers.is_empty(), "{size:?} with {stride} was taken");
    }
    // Shorter than it says it is.
    pictures.add(1, file(), (8, 900), 32);
    pictures.drawn(PAGE, 1, &[], 1.0);
    assert!(squares(&pictures).iter().all(Option::is_none));
    pictures.drawn(PAGE, 7, &[], 1.0);

    let whole = Part { x: 0, y: 0, width: 8, height: 8 };
    let far = damage(&[
        [i32::MIN, i32::MIN, i32::MAX, i32::MAX],
        [i32::MAX, 0, i32::MAX, 1],
        [2, 2, -1, 4],
        [6, 7, 100, 100],
    ]);
    assert_eq!(parts_of(&far, whole), [Part { x: 6, y: 7, width: 2, height: 1 }]);
}
