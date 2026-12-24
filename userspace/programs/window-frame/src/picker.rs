// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of layouts windowd shows: under a window's maximize
//! button, and in the bar that comes down while a window is dragged.
//!
//! A layout is a list of [`Part`]s, the places a window snaps to as
//! shares of a screen. Each layout is a small picture of a screen
//! divided into its parts, the pictures in rows, and each part is a
//! target the person points at. Over the pictures there may stand the
//! name of what a click on the button under them does, as a tip has it
//! for the other buttons (ADR 0874). [`place`] says how large the box is
//! and where each picture and target lies in it, from the box's own top
//! left corner; [`draw`] draws it, with the digits that choose a layout
//! or a part by the keys. What a window does when a target is chosen is
//! windowd's to know.

use crate::canvas::{Canvas, Rect, all_round};
use crate::letters::{Letters, middle, words};
use crate::panel::boxed;
use crate::theme::Theme;

/// The share of a screen's width or height that is the whole of it.
pub const WHOLE: i32 = 1 << 16;

/// The room of a digit's plate at each side of the digit, in points.
const DIGIT_MARGIN: i32 = 3;

/// A place of a screen, each side a share of [`WHOLE`] from the screen's
/// left or top edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// Its left side.
    pub left: i32,
    /// Its upper side.
    pub top: i32,
    /// Its right side.
    pub right: i32,
    /// Its lower side.
    pub bottom: i32,
}

/// What a box of pictures holds.
#[derive(Clone, Copy, Debug)]
pub struct Menu<'a> {
    /// The parts of each layout.
    pub layouts: &'a [Vec<Part>],
    /// How many pictures a row holds at most.
    pub columns: usize,
    /// The name over the pictures, if there is one.
    pub name: Option<&'a str>,
}

/// Which digits are written on the pictures, for the keys to choose by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    /// None.
    None,
    /// Each picture has its layout's number.
    Layouts,
    /// Each part of the layout of this index has its own number.
    Zones(usize),
}

/// A target: a part of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Where it lies in the box.
    pub rect: Rect,
    /// Which layout it is in.
    pub layout: usize,
    /// Which of that layout's parts it is.
    pub zone: usize,
}

/// How large the box is, and where its pictures and targets are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The box's width and height.
    pub size: (i32, i32),
    /// Each layout's picture.
    pub pictures: Vec<Rect>,
    /// The targets, picture after picture.
    pub targets: Vec<Target>,
}

impl Placed {
    /// The target the point (`x`, `y`) is in, if any.
    pub fn target_at(&self, x: i32, y: i32) -> Option<usize> {
        self.targets.iter().position(|target| target.rect.contains(x, y))
    }
}

/// The rows the name takes over the pictures, with the room under it.
fn head(theme: &Theme, letters: &dyn Letters, name: Option<&str>) -> i32 {
    name.map_or(0, |_| letters.rows(theme.text.tip_face()) + theme.panel.caption_room)
}

/// The columns or rows from `from` to `to`, shares of [`WHOLE`], of a
/// picture `length` long whose parts are `room` apart: where they begin
/// in it, and how many they are.
fn span((from, to): (i32, i32), length: i32, room: i32) -> (i32, i32) {
    // Each part takes the room after it, which the last one's share
    // of the picture's length is given beyond its end.
    let at = |share: i32| {
        let (along, whole) = (i64::from(length + room) * i64::from(share), i64::from(WHOLE));
        ((along + whole / 2) / whole) as i32
    };
    (at(from), at(to) - at(from) - room)
}

/// The place in `picture` of `part`.
fn target_rect(theme: &Theme, picture: Rect, part: Part) -> Rect {
    let room = theme.panel.picture_room;
    let (x, w) = span((part.left, part.right), picture.w, room);
    let (y, h) = span((part.top, part.bottom), picture.h, room);
    Rect::new(picture.x + x, picture.y + y, w, h)
}

/// How far the plate of a picture reaches past it on every side.
fn plate(theme: &Theme) -> i32 {
    theme.panel.picture_room + theme.hairline
}

/// Places the pictures of `menu`, under its name written in `letters`.
pub fn place(theme: &Theme, letters: &dyn Letters, menu: &Menu<'_>) -> Placed {
    let panel = &theme.panel;
    let plate = plate(theme);
    let ((width, height), gap) = (panel.picture, panel.picture_gap + 2 * plate);
    // The line around the box is a hairline.
    let edge = theme.hairline + panel.padding + plate;
    let top = edge + head(theme, letters, menu.name);
    let columns = menu.columns.min(menu.layouts.len()).max(1);
    let rows = menu.layouts.len().div_ceil(columns).max(1);
    let (mut pictures, mut targets) = (Vec::new(), Vec::new());
    for (layout, parts) in menu.layouts.iter().enumerate() {
        let (column, row) = ((layout % columns) as i32, (layout / columns) as i32);
        let picture =
            Rect::new(edge + column * (width + gap), top + row * (height + gap), width, height);
        for (zone, part) in parts.iter().enumerate() {
            targets.push(Target { rect: target_rect(theme, picture, *part), layout, zone });
        }
        pictures.push(picture);
    }
    let across = |count: usize, side: i32| count as i32 * (side + gap) - gap;
    let size = (across(columns, width) + 2 * edge, top + across(rows, height) + edge);
    Placed { size, pictures, targets }
}

/// Writes `digit` in a box in the middle of `rect`.
fn number(theme: &Theme, letters: &dyn Letters, rect: Rect, digit: usize, canvas: &mut Canvas<'_>) {
    let (panel, face) = (&theme.panel, theme.text.tip_face());
    let text = digit.to_string();
    let (width, rows) = (letters.width(face, &text), letters.rows(face));
    let (left, top) = (rect.x + (rect.w - width) / 2, rect.y + (rect.h - rows) / 2);
    let margin = theme.points(DIGIT_MARGIN);
    let badge = Rect::new(left - margin, top, width + 2 * margin, rows);
    let radius = panel.row_radius.min(rows / 2);
    canvas.round(badge.grown(theme.hairline), all_round(radius + theme.hairline), |_| {
        panel.chosen_line
    });
    canvas.round(badge, all_round(radius), |_| panel.chosen);
    let row = middle(letters, face, badge.y, badge.h);
    words(canvas, letters, (left, row), width, face, &text, panel.chosen_words, None);
}

/// Writes the digits `numbers` asks for on the pictures of `placed`.
fn numbered(
    theme: &Theme,
    letters: &dyn Letters,
    placed: &Placed,
    numbers: Numbers,
    canvas: &mut Canvas<'_>,
) {
    match numbers {
        Numbers::None => {}
        Numbers::Layouts => {
            for (layout, picture) in placed.pictures.iter().enumerate() {
                number(theme, letters, *picture, layout + 1, canvas);
            }
        }
        Numbers::Zones(layout) => {
            for target in placed.targets.iter().filter(|target| target.layout == layout) {
                number(theme, letters, target.rect, target.zone + 1, canvas);
            }
        }
    }
}

/// Draws the box of `menu`, with the target `hot` lit and the digits
/// `numbers` asks for, where it lies in `canvas`. What the canvas held
/// is gone.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    menu: &Menu<'_>,
    hot: Option<usize>,
    numbers: Numbers,
    canvas: &mut Canvas<'_>,
) {
    let panel = &theme.panel;
    let placed = place(theme, letters, menu);
    let around = Rect::new(0, 0, placed.size.0, placed.size.1);
    boxed(theme, around, canvas);
    let hairline = theme.hairline;
    let edge = hairline + panel.padding + plate(theme);
    if let Some(name) = menu.name {
        let room = around.w - 2 * edge;
        words(canvas, letters, (edge, edge), room, theme.text.tip_face(), name, panel.words, None);
    }
    let zone = &panel.zone;
    for picture in &placed.pictures {
        canvas.round(picture.grown(plate(theme)), all_round(panel.row_radius), |_| zone.plate);
    }
    for (index, target) in placed.targets.iter().enumerate() {
        let (line, fill) =
            if hot == Some(index) { (zone.lit_line, zone.lit) } else { (zone.line, zone.fill) };
        canvas.round(target.rect, all_round(panel.row_radius), |_| line);
        let (inner, radius) = (target.rect.grown(-hairline), panel.row_radius - hairline);
        canvas.round(inner, all_round(radius), |y| fill.at(y - inner.y, inner.h));
    }
    numbered(theme, letters, &placed, numbers, canvas);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Colour;
    use crate::draw::tests::at;
    use crate::letters::Fixed;
    use crate::zoom::Zoom;

    /// The rows the name takes in the consoles' letters, 16 high, with
    /// the 5 under it.
    const HEAD: i32 = 21;

    const HALF: i32 = WHOLE / 2;

    const fn part(left: i32, top: i32, right: i32, bottom: i32) -> Part {
        Part { left, top, right, bottom }
    }

    /// Two sides; the left side and the right's parts; four parts; two
    /// thirds and a third.
    fn layouts() -> Vec<Vec<Part>> {
        let left = part(0, 0, HALF, WHOLE);
        let upper = part(HALF, 0, WHOLE, HALF);
        let lower = part(HALF, HALF, WHOLE, WHOLE);
        let two_thirds = (WHOLE * 2 + 2) / 3;
        vec![
            vec![left, part(HALF, 0, WHOLE, WHOLE)],
            vec![left, upper, lower],
            vec![part(0, 0, HALF, HALF), upper, part(0, HALF, HALF, WHOLE), lower],
            vec![part(0, 0, two_thirds, WHOLE), part(two_thirds, 0, WHOLE, WHOLE)],
        ]
    }

    fn placed(layouts: &[Vec<Part>]) -> Placed {
        let menu = Menu { layouts, columns: 3, name: Some("Maximize") };
        place(&Theme::basic(), &Fixed::new(), &menu)
    }

    fn drawn(hot: Option<usize>, numbers: Numbers) -> (Rect, Vec<u8>) {
        let (theme, layouts) = (Theme::basic(), layouts());
        let menu = Menu { layouts: &layouts, columns: 3, name: Some("Maximize") };
        let size = place(&theme, &Fixed::new(), &menu).size;
        let rect = Rect::new(0, 0, size.0, size.1);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(&theme, &Fixed::new(), &menu, hot, numbers, &mut Canvas::over(rect, &mut pixels));
        (rect, pixels)
    }

    fn rgb(value: u32) -> [u8; 4] {
        [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]
    }

    /// The room between the box's edge and its pictures: the line, the
    /// padding and what the plates reach past them.
    const EDGE: i32 = 1 + 5 + PLATE;
    const PLATE: i32 = 3;

    /// The room between two pictures.
    const APART: i32 = 10 + 2 * PLATE;

    #[test]
    fn three_pictures_stand_in_a_row_and_the_next_begins_under_the_first() {
        let placed = placed(&layouts());
        let (wide, high) = (3 * 72 + 2 * APART, HEAD + 2 * 48 + APART);
        assert_eq!(placed.size, (2 * EDGE + wide, 2 * EDGE + high));
        let top = EDGE + HEAD;
        assert_eq!(placed.pictures[0], Rect::new(EDGE, top, 72, 48));
        assert_eq!(placed.pictures[2], Rect::new(EDGE + 2 * (72 + APART), top, 72, 48));
        assert_eq!(placed.pictures[3], Rect::new(EDGE, top + 48 + APART, 72, 48));
    }

    #[test]
    fn a_part_has_its_true_share_of_a_picture_with_room_between_parts() {
        let placed = placed(&layouts());
        let (top, second) = (EDGE + HEAD, EDGE + 72 + APART);
        let rects: Vec<Rect> = placed.targets.iter().map(|target| target.rect).collect();
        assert_eq!(rects[0], Rect::new(EDGE, top, 35, 48));
        assert_eq!(rects[1], Rect::new(EDGE + 37, top, 35, 48));
        assert_eq!(rects[3], Rect::new(second + 37, top, 35, 23));
        assert_eq!(rects[4], Rect::new(second + 37, top + 25, 35, 23));
        // Two thirds of 74 is 49, of which 2 are the room.
        assert_eq!(rects[9], Rect::new(EDGE, top + 48 + APART, 47, 48));
        assert_eq!(rects[10], Rect::new(EDGE + 49, top + 48 + APART, 23, 48));
        let stands_for = |index: usize| (placed.targets[index].layout, placed.targets[index].zone);
        assert_eq!((stands_for(4), stands_for(10)), ((1, 2), (3, 1)));
    }

    #[test]
    fn a_row_of_all_pictures_holds_no_more_than_it_has() {
        let layouts = layouts();
        let menu = Menu { layouts: &layouts[..2], columns: 3, name: None };
        let placed = place(&Theme::basic(), &Fixed::new(), &menu);
        assert_eq!(placed.size, (2 * EDGE + 2 * 72 + APART, 2 * EDGE + 48));
        assert_eq!(placed.pictures[0].y, EDGE);
    }

    #[test]
    fn a_point_is_in_one_target_or_in_none() {
        let placed = placed(&layouts());
        let (top, right) = (EDGE + HEAD, EDGE + 72 + APART + 37);
        assert_eq!(placed.target_at(EDGE, top), Some(0));
        assert_eq!(placed.target_at(EDGE + 35, top + 24), None);
        assert_eq!(placed.target_at(EDGE + 37, top + 47), Some(1));
        assert_eq!(placed.target_at(right, top + 23), None);
        assert_eq!(placed.target_at(right, top + 25), Some(4));
        assert_eq!(placed.target_at(0, 0), None);
        // The name is no target.
        assert_eq!(placed.target_at(10, 10), None);
        for (index, target) in placed.targets.iter().enumerate() {
            let others = placed.targets.iter().skip(index + 1);
            assert!(others.into_iter().all(|other| target.rect.shared(&other.rect).is_empty()));
        }
    }

    /// The pixels that are not the same in two pictures of the box.
    fn differ(rect: Rect, one: &[u8], other: &[u8]) -> Vec<(i32, i32)> {
        let pixels = one.as_chunks::<4>().0.iter().zip(other.as_chunks::<4>().0.iter());
        pixels
            .enumerate()
            .filter(|(_, (one, other))| one != other)
            .map(|(index, _)| (index as i32 % rect.w, index as i32 / rect.w))
            .collect()
    }

    #[test]
    fn the_target_under_the_pointer_is_lit_and_no_other_changes() {
        let (rect, plain) = drawn(None, Numbers::None);
        let (_, hot) = drawn(Some(3), Numbers::None);
        let targets = placed(&layouts()).targets;
        let (upper, lower) = (targets[3].rect, targets[4].rect);
        let zone = Theme::basic().panel.zone;
        let of = |color: Colour| [color.red, color.green, color.blue, 255];
        // The first row within a zone's line has the first of its colors.
        let first = |pixels: &[u8], zone: Rect| at(pixels, rect, zone.x + 9, zone.y + 1);
        assert_eq!(at(&plain, rect, 0, 0), [0; 4]);
        assert_eq!(at(&plain, rect, 0, 30), rgb(0x3a_5677));
        assert_eq!(first(&plain, upper), of(zone.fill.top));
        assert_eq!(first(&hot, upper), of(zone.lit.top));
        assert_eq!(at(&hot, rect, upper.x, upper.y + 9), of(zone.lit_line));
        assert_eq!(first(&hot, lower), of(zone.fill.top));
        assert_eq!(at(&plain, rect, upper.x + 9, upper.y - 2), of(zone.plate));
        // The name is written over the pictures, in the panel's words'
        // colour, and stays as it is.
        let named = |pixels: &[u8]| {
            (EDGE..80).any(|x| (EDGE..EDGE + 16).any(|y| at(pixels, rect, x, y) == rgb(0xe8_f0fa)))
        };
        assert!(named(&plain) && named(&hot));
        let lit = placed(&layouts()).targets[3].rect;
        let differ = differ(rect, &plain, &hot);
        assert!(!differ.is_empty());
        assert!(differ.into_iter().all(|(x, y)| lit.contains(x, y)));
    }

    #[test]
    fn a_number_has_as_much_room_beside_it_on_a_screen_of_any_zoom() {
        for (times, reaches) in [(1.0, 1 + 3), (2.0, 2 * (1 + 3))] {
            let theme = Theme::basic().zoomed(Zoom::of(times).unwrap());
            let rect = Rect::new(0, 0, 100, 60);
            let mut pixels = vec![0; Canvas::bytes_of(&rect)];
            number(&theme, &Fixed::new(), rect, 4, &mut Canvas::over(rect, &mut pixels));
            let drawn = |x: &i32| at(&pixels, rect, *x, rect.h / 2) != [0; 4];
            let (first, last) = ((0..100).find(drawn).unwrap(), (0..100).rev().find(drawn));
            // The consoles' letters are 8 wide at every zoom.
            assert_eq!((first, last), (46 - reaches, Some(53 + reaches)), "{times}");
        }
    }

    #[test]
    fn the_layouts_have_their_numbers_and_then_one_layout_s_parts_have_theirs() {
        let placed = placed(&layouts());
        let (rect, plain) = drawn(None, Numbers::None);
        let (_, layouts) = drawn(None, Numbers::Layouts);
        let (_, zones) = drawn(None, Numbers::Zones(1));
        let within = |pixels: Vec<(i32, i32)>, rects: &[Rect]| {
            let inside = |(x, y): &(i32, i32)| rects.iter().any(|rect| rect.contains(*x, *y));
            !pixels.is_empty() && pixels.iter().all(inside)
        };
        assert!(within(differ(rect, &plain, &layouts), &placed.pictures));
        let own: Vec<Rect> =
            placed.targets.iter().filter(|t| t.layout == 1).map(|t| t.rect).collect();
        assert!(within(differ(rect, &plain, &zones), &own));
        assert_ne!(layouts, zones);
    }
}
