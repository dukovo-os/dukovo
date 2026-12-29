// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures on the pages: small tiles behind the home page and beside a
//! board that is over, the boards on the cards, the pictures that were found,
//! and the drawings of How to play.

use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::{Canvas, CanvasCx};

use crate::draw::small::Laid;
use crate::draw::{Contrast, Easel, Field, Kept, Look, Marks, Shown};
use crate::pictures::Rgb;
use crate::preferences::BoardSize;
use crate::rules::seen::Seen;
use crate::rules::{Cell, Game, Grid, Kind, Size as BoardOf, Status};

/// The side of a small tile behind a page.
const BEHIND: f64 = 12.5;
/// How much of a picture is lost behind words, and beside a board.
const DIM_BEHIND: f32 = 0.42;
const DIM_BESIDE: f32 = 0.72;
/// The gold round the picture of a day, and how wide it is with its edge.
pub(super) const GOLD: f64 = 10.0;
const GOLD_COLOR: Color = Color::rgb8(233, 182, 76);
const GOLD_EDGE: Color = Color::rgb8(91, 59, 12);
/// The plain tiles of a covered board and of a picture not yet found.
const PLAIN_DARK: Rgb = [30, 50, 60];
const PLAIN_LIGHT: Rgb = [178, 196, 206];

fn look(cx: &CanvasCx<'_, '_>) -> Look {
    Look::of(cx.scheme(), || Contrast {
        ground: cx.color(Token::Background),
        ink: cx.color(Token::Text),
        mark: cx.color(Token::Accent),
        line: cx.color(Token::Border),
    })
}

/// A grid whose small tiles of about `side` fill `size`.
fn filling(size: Size, side: f64) -> Grid {
    let count = |length: f64| (length / side / 3.0).ceil().clamp(1.0, 255.0) as u8;
    Grid { columns: count(size.width), rows: count(size.height) }
}

/// A canvas that small tiles fill, which `lay` gives for the look and the
/// grid. High contrast has the plain ground there.
fn filled<C, K: PartialEq + Clone + 'static>(
    key: &K,
    side: f64,
    lay: impl Fn(Look, Grid) -> Laid + 'static,
) -> Canvas<C> {
    canvas(move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let whole = Rect::new(Point::default(), cx.size());
        let look = look(cx);
        let Some(palette) = look.palette() else {
            painter.fill(&whole, cx.color(Token::Background));
            return;
        };
        let grid = filling(cx.size(), side);
        let laid = lay(look, grid);
        // Whole tiles, the last of which the window's edge cuts.
        let size =
            Size::new(f64::from(grid.columns) * 3.0 * side, f64::from(grid.rows) * 3.0 * side);
        let sprite = laid.sprite(size, cx.scale(), palette.joint, false);
        painter.sprite(&sprite, Point::new(size.width / 2.0, size.height / 2.0));
    })
    .redraw_when(key)
}

/// What lies behind the home page: the picture of number `found`, or dusk
/// before the first one is found.
pub(super) fn behind<C>(found: Option<u8>) -> Canvas<C> {
    filled(&found, BEHIND, move |look, grid| {
        let laid = found.map_or_else(|| Laid::dusk(grid), |number| Laid::picture(number, 4, grid));
        dimmed(laid, look, |palette| palette.behind, DIM_BEHIND)
    })
}

/// What lies beside a board that is over: its own picture.
pub(super) fn beside<C>(seen: &Seen) -> Canvas<C> {
    let (number, cut) = (seen.picture, seen.cut);
    filled(&(number, cut), 9.25, move |look, grid| {
        dimmed(Laid::picture(number, cut, grid), look, |palette| palette.beside, DIM_BESIDE)
    })
}

fn dimmed(
    laid: Laid,
    look: Look,
    into: impl Fn(&crate::draw::look::Palette) -> Color,
    part: f32,
) -> Laid {
    // Words stand on it, which are dark in a light window.
    let part = if look == Look::Light { part.max(0.66) } else { part };
    match look.palette() {
        Some(palette) => laid.dimmed(into(palette), part),
        None => laid,
    }
}

/// The tiles that cover a board while its clock stands.
pub(super) fn covered<C>() -> Canvas<C> {
    filled(&(), 10.5, |look, grid| Laid::plain(grid, plain(look)))
}

fn plain(look: Look) -> Rgb {
    if look == Look::Light { PLAIN_LIGHT } else { PLAIN_DARK }
}

/// The ground round a board that is played.
pub(super) fn ground<C>() -> Canvas<C> {
    canvas(|painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let color = look(cx).palette().map_or_else(|| cx.color(Token::Background), |it| it.ground);
        painter.fill(&Rect::new(Point::default(), cx.size()), color);
    })
    .redraw_when(&())
}

/// Light on the tile at `place`, which the pointer is over.
pub(super) fn lit(painter: &mut Painter<'_>, place: Rect) {
    let tile = RoundedRect::new(place.inset(place.size.width * 0.045), place.size.width * 0.14);
    painter.fill(&tile, Color::rgb8(255, 255, 255).with_alpha(0.18));
}

/// The gold frame round the picture of a day, which lies in `place`.
pub(super) fn gold(painter: &mut Painter<'_>, place: Rect) {
    painter.stroke(&place.outset(5.0), GOLD_COLOR, &StrokeStyle::new(5.0));
    painter.stroke(&place.outset(8.5), GOLD_EDGE, &StrokeStyle::new(1.5));
}

/// The board on the card of `size`: one that is half open.
pub(super) fn card<C>(size: BoardSize) -> Canvas<C> {
    let (of, first, picture) = match size {
        BoardSize::Small => (BoardOf::Small, Cell { x: 4, y: 5 }, 5),
        BoardSize::Medium => (BoardOf::Medium, Cell { x: 7, y: 4 }, 11),
        BoardSize::Large => (BoardOf::Large, Cell { x: 15, y: 7 }, 3),
        BoardSize::Yours => {
            let of = BoardOf::Custom { columns: 24, rows: 16, mines: 72 };
            (of, Cell { x: 10, y: 8 }, 8)
        }
    };
    let cell: f64 = match size {
        BoardSize::Small => 13.5,
        BoardSize::Medium => 8.5,
        BoardSize::Large | BoardSize::Yours => 6.0,
    };
    canvas(move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let seen = half_open(of, first, picture);
        // On a wider card the tiles are larger, so that they fill it.
        let cell = cell.max(cx.size().width / f64::from(of.grid().columns));
        let field = Field::new(of.grid(), cell, cx.size(), cx.scale());
        let grid = Size::new(field.size().width, field.size().height);
        // Tiles beyond the canvas are cut, about its middle.
        let corner = Point::new(
            (cx.size().width - grid.width) / 2.0,
            (cx.size().height - grid.height) / 2.0,
        );
        let field = Field { corner, ..field };
        let kept = Kept::default();
        let shown =
            Shown { seen: &seen, picture: true, marks: &Marks::default(), held: &[], won: None };
        Easel { kept: &kept, field, look: look(cx) }.draw(painter, cx, &shown);
    })
    .redraw_when(&size)
}

/// A board as somebody could have it in front of them: a few clearings are
/// open. It is made up, and tells nothing about a board that is played.
fn half_open(size: BoardOf, first: Cell, picture: u8) -> Seen {
    let mut game = Game::new(size, Kind::Any, 40 + u64::from(picture), 0);
    game.open(first);
    let grid = size.grid();
    for at in (0..grid.len()).step_by(17) {
        let before = game.clone();
        let is_enough =
            game.seen().tiles.iter().filter(|tile| is_open(tile)).count() * 5 > grid.len() * 3;
        if is_enough {
            break;
        }
        game.open(grid.cell(at));
        if matches!(game.status(), Status::Lost(_) | Status::Won) {
            game = before;
        }
    }
    Seen { picture, cut: 4, ..game.seen() }
}

fn is_open(tile: &crate::rules::seen::Tile) -> bool {
    matches!(tile, crate::rules::seen::Tile::Open(_))
}

/// The picture of number `found` in small tiles, framed in gold where it is
/// `gold`, or plain tiles for one that was not found.
pub(super) fn thumbnail<C>(found: Option<(u8, bool)>) -> Canvas<C> {
    canvas(move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let whole = Rect::new(Point::default(), cx.size());
        let gold = found.is_some_and(|found| found.1);
        let inner = whole.inset(if gold { 2.0 } else { 1.0 });
        let look = look(cx);
        let grid = Grid { columns: 7, rows: 5 };
        let laid = match found {
            Some((number, _)) => Laid::picture(number, 4, grid),
            None => Laid::plain(grid, plain(look)),
        };
        let joint = look.palette().map_or_else(|| cx.color(Token::Background), |it| it.joint);
        painter.clip(&RoundedRect::new(inner, 3.0), |painter| {
            painter.sprite(&laid.sprite(inner.size, cx.scale(), joint, false), inner.center());
        });
        let edge = RoundedRect::new(whole.inset(if gold { 1.0 } else { 0.5 }), 4.0);
        let (color, width) = if gold { (GOLD_COLOR, 2.0) } else { (cx.color(Token::Border), 1.0) };
        painter.stroke(&edge, color, &StrokeStyle::new(width));
    })
    .redraw_when(&found)
}

/// The picture of number `number` as large as the canvas allows, on a board
/// of a Medium one's shape, with its frame.
pub(super) fn large<C>(number: u8, gold: bool) -> Canvas<C> {
    canvas(move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let grid = Grid { columns: 16, rows: 16 };
        let room = Size::new(cx.size().width - 2.0 * GOLD, cx.size().height - 2.0 * GOLD);
        let field = Field::new(grid, Field::fitting(grid, room), cx.size(), cx.scale());
        let joint = look(cx).palette().map_or_else(|| cx.color(Token::Background), |it| it.joint);
        let laid = Laid::picture(number, 4, grid);
        let sprite = laid.sprite(field.size(), cx.scale(), joint, true);
        painter.sprite(&sprite, field.rect().center());
        if gold {
            self::gold(painter, field.rect());
        }
    })
    .redraw_when(&(number, gold))
}

/// What How to play tells, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lesson {
    Open,
    Number,
    Flag,
    Rest,
    Picture,
}

impl Lesson {
    pub(super) const ALL: [Lesson; 5] =
        [Lesson::Open, Lesson::Number, Lesson::Flag, Lesson::Rest, Lesson::Picture];
}

/// The picture of a lesson: three tiles by two of a board, or a picture.
pub(super) fn lesson<C>(lesson: Lesson) -> Canvas<C> {
    use crate::rules::seen::Tile::{Closed, Flagged, Open};
    canvas(move |painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>| {
        let tiles = match lesson {
            Lesson::Open => [Closed, Closed, Closed, Open(1), Open(1), Closed],
            Lesson::Number => [Closed, Closed, Closed, Open(1), Open(2), Open(2)],
            Lesson::Flag => [Closed, Flagged, Closed, Open(1), Open(2), Closed],
            Lesson::Rest => [Open(1), Flagged, Open(1), Open(1), Open(1), Open(1)],
            Lesson::Picture => [Open(0); 6],
        };
        let grid = Grid { columns: 3, rows: 2 };
        let size = BoardOf::Custom { columns: 3, rows: 2, mines: 1 };
        let mut seen = Game::new(size, Kind::Any, 1, 0).seen();
        (seen.tiles, seen.picture, seen.cut) = (tiles.to_vec(), 0, 4);
        let field = Field::new(grid, 28.0, cx.size(), cx.scale());
        let is_picture = lesson == Lesson::Picture;
        let ring = match lesson {
            Lesson::Number => vec![Cell { x: 1, y: 1 }],
            Lesson::Rest => vec![Cell { x: 1, y: 1 }],
            _ => Vec::new(),
        };
        let shown = Shown {
            seen: &seen,
            picture: true,
            marks: &Marks { rings: ring, safe: Vec::new() },
            held: &[],
            won: is_picture.then_some((Cell { x: 1, y: 1 }, 1.0)),
        };
        Easel { kept: &Kept::default(), field, look: look(cx) }.draw(painter, cx, &shown);
    })
    .redraw_when(&lesson)
}
