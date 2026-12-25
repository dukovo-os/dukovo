// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows windowd offers for a place of a screen that is free: a
//! box of tiles, one for each window.
//!
//! A tile is the window's icon and title over the place of a small
//! picture of the window, which is a plain plate with the icon in its
//! middle. The tile of an administrator's window has the shield for its
//! icon and the word that says so under its picture (ADR 0875). [`fit`]
//! says how many tiles of which width a place of a screen has room for,
//! [`grid`] where they lie in their box, and [`draw`] draws the box. A
//! canvas may hold several boxes, so [`draw`] clears nothing.

use crate::app_icon::AppIcon;
use crate::canvas::{Canvas, Rect, all_round};
use crate::draw::{ADMINISTRATOR, icon, shield};
use crate::letters::{Letters, middle, words};
use crate::panel::{boxed_beside, word_colour};
use crate::theme::Theme;

/// The least and the most a tile is wide, in points.
const WIDTHS: (i32, i32) = (120, 200);

/// How a box of tiles is made up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    /// How many tiles show.
    pub count: usize,
    /// How many of them a row holds.
    pub columns: usize,
    /// How wide each is.
    pub width: i32,
}

/// A tile's places in its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The whole tile, which is the target.
    pub rect: Rect,
    /// Where the window's picture goes.
    pub picture: Rect,
}

/// How large a box is, and where its tiles are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    /// The box's width and height.
    pub size: (i32, i32),
    /// The tiles, row after row.
    pub tiles: Vec<Tile>,
}

/// What a tile says of its window.
#[derive(Clone, Copy, Debug)]
pub struct Face<'a> {
    /// The window's title.
    pub title: &'a str,
    /// The icon of its app, as large as the theme's icons are, if it has
    /// one.
    pub icon: Option<&'a AppIcon>,
    /// Whether an administrator's program drew it, which has the shield
    /// for an icon.
    pub elevated: bool,
}

/// The rows a tile's icon and title take, with the room under them.
fn head(theme: &Theme, letters: &dyn Letters) -> i32 {
    theme.icon_side.max(letters.rows(theme.text.tip_face())) + theme.panel.caption_room
}

/// The height of a tile `width` wide: its picture is eight by five.
fn height(theme: &Theme, letters: &dyn Letters, width: i32) -> i32 {
    let pad = theme.panel.padding;
    head(theme, letters) + (width - 2 * pad) * 5 / 8 + 2 * pad
}

/// The room between a box's edge and its tiles.
fn edge(theme: &Theme) -> i32 {
    theme.hairline + theme.panel.padding
}

/// The tiles of `count` windows that a place `room` wide and high holds:
/// as many in a row as are at least 120 wide, and as many rows as fit.
/// `None` if not one fits.
pub fn fit(theme: &Theme, letters: &dyn Letters, room: (i32, i32), count: usize) -> Option<Fit> {
    let gap = theme.panel.picture_gap;
    let across = room.0 - 2 * (edge(theme) + theme.panel.padding);
    let down = room.1 - 2 * (edge(theme) + theme.panel.padding);
    // Both are whole numbers of tiles, so none below zero.
    let most_across = ((across + gap) / (WIDTHS.0 + gap)).max(0) as usize;
    let columns = most_across.min(count);
    if columns == 0 {
        return None;
    }
    let width = ((across + gap) / columns as i32 - gap).min(WIDTHS.1);
    let rows = ((down + gap) / (height(theme, letters, width) + gap)).max(0) as usize;
    let count = count.min(columns * rows);
    (count > 0).then_some(Fit { count, columns, width })
}

/// The rows the word of an administrator's tile takes under its picture.
fn word_rows(theme: &Theme, letters: &dyn Letters) -> i32 {
    letters.rows(theme.text.word_face())
}

/// Places the tiles of `fit` in their box. `faces` says what each tile
/// shows: an administrator's has less picture, for the word under it.
pub fn grid(theme: &Theme, letters: &dyn Letters, fit: Fit, faces: &[Face<'_>]) -> Grid {
    let (gap, pad, edge) = (theme.panel.picture_gap, theme.panel.padding, edge(theme));
    let (width, high) = (fit.width, height(theme, letters, fit.width));
    let head = head(theme, letters);
    let tiles = (0..fit.count)
        .map(|index| {
            let (column, row) = ((index % fit.columns) as i32, (index / fit.columns) as i32);
            let rect =
                Rect::new(edge + column * (width + gap), edge + row * (high + gap), width, high);
            let elevated = faces.get(index).is_some_and(|face| face.elevated);
            let word = if elevated { word_rows(theme, letters) } else { 0 };
            let under = high - head - 2 * pad - word;
            let picture = Rect::new(rect.x + pad, rect.y + pad + head, width - 2 * pad, under);
            Tile { rect, picture }
        })
        .collect();
    let across = |count: usize, side: i32| count as i32 * (side + gap) - gap;
    let rows = fit.count.div_ceil(fit.columns);
    Grid { size: (across(fit.columns, width) + 2 * edge, across(rows, high) + 2 * edge), tiles }
}

/// Draws the window's icon with its corner at `at`.
fn mark(theme: &Theme, face: Face<'_>, at: (i32, i32), canvas: &mut Canvas<'_>) {
    match face.icon {
        _ if face.elevated => shield(canvas, theme, at, true),
        Some(own) => own.draw(canvas, at),
        None => icon(canvas, theme, at),
    }
}

/// Writes the word of an administrator's window in the middle of the
/// room under its picture, in a colour that reads on the tile.
fn word(
    theme: &Theme,
    letters: &dyn Letters,
    (place, chosen): (Tile, bool),
    canvas: &mut Canvas<'_>,
) {
    let face = theme.text.word_face();
    let wide = letters.width(face, ADMINISTRATOR).min(place.picture.w);
    let left = place.picture.x + (place.picture.w - wide) / 2;
    let rows = word_rows(theme, letters);
    let row = middle(letters, face, place.picture.bottom(), rows);
    let colour = word_colour(theme, chosen);
    words(canvas, letters, (left, row), wide, face, ADMINISTRATOR, colour, None);
}

/// Draws one tile, lit if it is the chosen one.
fn tile(
    theme: &Theme,
    letters: &dyn Letters,
    (place, face, chosen): (Tile, Face<'_>, bool),
    canvas: &mut Canvas<'_>,
) {
    let (panel, line) = (&theme.panel, theme.hairline);
    let radius = all_round(panel.row_radius);
    let inside = all_round(panel.row_radius - line);
    if chosen {
        canvas.round(place.rect, radius, |_| panel.chosen_line);
        canvas.round(place.rect.grown(-line), inside, |_| panel.chosen);
    }
    canvas.round(place.picture, radius, |_| panel.target_line);
    canvas.round(place.picture.grown(-line), inside, |_| panel.target);
    let side = theme.icon_side;
    let middle_of = |rect: Rect| (rect.x + (rect.w - side) / 2, rect.y + (rect.h - side) / 2);
    mark(theme, face, middle_of(place.picture), canvas);
    let top = place.rect.y + panel.padding;
    let rows = head(theme, letters) - panel.caption_room;
    let left = place.rect.x + panel.padding;
    mark(theme, face, (left, top + (rows - side) / 2), canvas);
    let from = left + side + panel.padding;
    let room = place.rect.right() - panel.padding - from;
    let text = theme.text.tip_face();
    let colour = if chosen { panel.chosen_words } else { panel.words };
    let row = middle(letters, text, top, rows);
    words(canvas, letters, (from, row), room, text, face.title, colour, None);
    if face.elevated {
        word(theme, letters, (place, chosen), canvas);
    }
}

/// Draws the box of `grid` with its corner at `at`, a tile for each of
/// `faces`, with the tile `chosen` lit.
pub fn draw(
    theme: &Theme,
    letters: &dyn Letters,
    (at, grid): ((i32, i32), &Grid),
    faces: &[Face<'_>],
    chosen: Option<usize>,
    canvas: &mut Canvas<'_>,
) {
    boxed_beside(theme, Rect::new(at.0, at.1, grid.size.0, grid.size.1), canvas);
    for (index, (place, face)) in grid.tiles.iter().zip(faces).enumerate() {
        let place =
            Tile { rect: place.rect.moved(at.0, at.1), picture: place.picture.moved(at.0, at.1) };
        tile(theme, letters, (place, *face, chosen == Some(index)), canvas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::at;
    use crate::letters::Fixed;

    const FACES: [Face<'static>; 2] = [
        Face { title: "One", icon: None, elevated: false },
        Face { title: "Two", icon: None, elevated: true },
    ];

    fn fitted(room: (i32, i32), count: usize) -> Option<Fit> {
        fit(&Theme::basic(), &Fixed::new(), room, count)
    }

    #[test]
    fn a_row_holds_as_many_tiles_as_are_at_least_120_wide() {
        // Twelve of padding and line beside 500 leave 488, the box's own.
        let few = fitted((500, 800), 2).unwrap();
        assert_eq!((few.count, few.columns, few.width), (2, 2, 200));
        let more = fitted((500, 800), 7).unwrap();
        assert_eq!((more.count, more.columns), (7, 3));
        assert!(more.width >= 120);
    }

    #[test]
    fn windows_that_do_not_fit_are_left_out_whole() {
        let some = fitted((300, 260), 9).unwrap();
        assert_eq!((some.columns, some.count), (2, 4));
        assert_eq!(fitted((130, 800), 3), None);
        assert_eq!(fitted((800, 40), 3), None);
        assert_eq!(fitted((800, 800), 0), None);
    }

    #[test]
    fn tiles_lie_apart_inside_their_box_with_the_picture_under_the_title() {
        let fit = fitted((500, 800), 7).unwrap();
        let grid = grid(&Theme::basic(), &Fixed::new(), fit, &[]);
        let around = Rect::new(0, 0, grid.size.0, grid.size.1);
        for (index, tile) in grid.tiles.iter().enumerate() {
            assert_eq!(around.shared(&tile.rect), tile.rect);
            assert_eq!(tile.rect.shared(&tile.picture), tile.picture);
            assert!(tile.picture.y >= tile.rect.y + 16);
            let others = grid.tiles.iter().skip(index + 1);
            assert!(others.into_iter().all(|other| tile.rect.shared(&other.rect).is_empty()));
        }
    }

    #[test]
    fn a_box_is_solid_and_the_chosen_tile_is_lit_beside_another_box() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let fit = fitted((500, 800), 2).unwrap();
        let grid = grid(&theme, &letters, fit, &FACES);
        let rect = Rect::new(0, 0, 2 * grid.size.0 + 20, grid.size.1);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        let canvas = &mut Canvas::over(rect, &mut pixels);
        draw(&theme, &letters, ((0, 0), &grid), &FACES, Some(1), canvas);
        draw(&theme, &letters, ((grid.size.0 + 20, 0), &grid), &FACES, None, canvas);
        let lit = theme.panel.chosen;
        let lit = [lit.red, lit.green, lit.blue, 255];
        let second = grid.tiles[1].rect;
        assert_eq!(at(&pixels, rect, second.x + 2, second.y + second.h / 2), lit);
        assert_ne!(
            at(&pixels, rect, second.x + 2 + grid.size.0 + 20, second.y + second.h / 2),
            lit
        );
        // Both boxes cover what is under them; the room between does not.
        assert_eq!(at(&pixels, rect, 4, 4)[3], 255);
        assert_eq!(at(&pixels, rect, grid.size.0 + 24, 4)[3], 255);
        assert_eq!(at(&pixels, rect, grid.size.0 + 10, 20)[3], 0);
    }

    #[test]
    fn a_tile_shows_its_app_s_icon_beside_the_title_and_in_its_picture_s_middle() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let side = theme.icon_side;
        let red = [0, 0, 255, 255].repeat((side * side) as usize);
        let own = AppIcon::new(side, red).unwrap();
        let grid = grid(&theme, &letters, fitted((500, 800), 2).unwrap(), &FACES);
        let faces = FACES.map(|face| Face { icon: Some(&own), ..face });
        let rect = Rect::new(0, 0, grid.size.0, grid.size.1);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        draw(&theme, &letters, ((0, 0), &grid), &faces, None, &mut Canvas::over(rect, &mut pixels));
        let shown = |tile: Tile| {
            let places = (tile.rect.y..tile.rect.bottom())
                .flat_map(|y| (tile.rect.x..tile.rect.right()).map(move |x| (x, y)));
            places.filter(|(x, y)| at(&pixels, rect, *x, *y) == [255, 0, 0, 255]).count()
        };
        assert_eq!(shown(grid.tiles[0]), 2 * (side * side) as usize);
        assert_eq!(shown(grid.tiles[1]), 0, "an administrator's has the shield");
    }

    #[test]
    fn an_administrators_tile_has_the_word_under_a_shorter_picture() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let fit = fitted((500, 800), 2).unwrap();
        let grid = grid(&theme, &letters, fit, &FACES);
        let [own, elevated] = [grid.tiles[0], grid.tiles[1]];
        assert_eq!(own.picture.h - elevated.picture.h, word_rows(&theme, &letters));
        let rect = Rect::new(0, 0, grid.size.0, grid.size.1);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        draw(&theme, &letters, ((0, 0), &grid), &FACES, None, &mut Canvas::over(rect, &mut pixels));
        let colour = word_colour(&theme, false);
        let colour = [colour.red, colour.green, colour.blue, 255];
        let has = |tile: Tile| {
            let rows = tile.picture.bottom()..tile.picture.bottom() + word_rows(&theme, &letters);
            let across = tile.picture.x..tile.picture.right();
            rows.flat_map(|y| across.clone().map(move |x| (x, y)))
                .any(|(x, y)| at(&pixels, rect, x, y) == colour)
        };
        // Each tile's own room under its picture, so the other's is bare.
        assert!(has(elevated));
        assert!(!has(Tile {
            picture: elevated.picture.moved(own.rect.x - elevated.rect.x, 0),
            ..own
        }));
    }
}
