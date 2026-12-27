// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words a scene draws, for a check of what a person sees of them:
//! where their letters are, who drew them, and the scene without them or
//! with blocks in their place, whose pixels tell the color of the words
//! from the color behind them.
//!
//! A letter's own pixels are mostly edges, half ink and half ground. A
//! block as high as the small letters, drawn in the scene where the letters
//! are, has the ink as the scene shows it: faded by the layers around it,
//! cut by their clips and covered by what is drawn after it.

use std::ops::Range;
use std::sync::Arc;

use vello_common::color::{AlphaColor, Srgb};
use vello_common::kurbo::{self, BezPath, Shape as _};
use vello_common::peniko::Fill as FillRule;

use crate::geometry::Rect;
use crate::scene::{Bounds, Brush, Fill, Geometry, Item, Scene};

/// Words that were drawn together: a text's, with its lines.
#[derive(Clone, Debug)]
pub struct Words {
    /// All of them.
    pub whole: Arc<str>,
    /// What shows of them, with an ellipsis, when they were trimmed.
    pub trimmed: Option<String>,
    /// Where the small letters of each line are in the scene, in logical
    /// pixels: down to the baseline.
    pub lines: Vec<Rect>,
    /// Where the clips around them end, in the same pixels; none without a
    /// clip.
    pub clip: Option<Rect>,
    /// Where the clips end that who drew them opened.
    pub own_clip: Option<Rect>,
    /// How large they are drawn, in logical pixels an em of the scene.
    pub size: f64,
    /// Whether they are bold.
    pub bold: bool,
    /// The number of who drew them, as [`Painter::drawn_by`] was told.
    ///
    /// [`Painter::drawn_by`]: crate::painter::Painter::drawn_by
    pub by: u64,
    /// The items of the scene that draw them, which [`Painter::words`] sets,
    /// as it does `by` and the clips. It makes `size` the scene's too.
    ///
    /// [`Painter::words`]: crate::painter::Painter::words
    pub items: Range<usize>,
}

/// What is drawn where a scene's words are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InPlace {
    /// Nothing, so what is behind them shows.
    Nothing,
    /// Blocks in their own color.
    Blocks,
    /// Blocks in a color far from their own, which differ from
    /// [`InPlace::Nothing`] wherever any of the words shows.
    Marks,
}

impl Scene {
    /// The words it draws, in the order they are drawn, but for those in
    /// what [`Painter::draw_again`](crate::painter::Painter::draw_again)
    /// drew.
    #[must_use]
    pub fn words(&self) -> &[Words] {
        &self.words
    }

    /// The scene with `what` in the place of all its words.
    #[must_use]
    pub fn with_words_as(&self, what: InPlace) -> Scene {
        let mut scene = self.clone();
        for words in &self.words {
            let ink = self.items()[words.items.clone()].iter().find_map(ink_of);
            let mut blocks = match (what, ink) {
                (InPlace::Nothing, _) | (_, None) => None,
                (InPlace::Blocks, Some(ink)) => Some(self.blocks(words, ink)),
                (InPlace::Marks, Some(ink)) => Some(self.blocks(words, far_from(ink))),
            };
            // An item for each there was, so that groups end where they did.
            // The blocks are one, wherever the items they stand for are.
            let items = &mut scene.items[words.items.clone()];
            let all = items.iter().fold(Bounds::EMPTY, |all, item| all.union(item.bounds()));
            for item in items {
                *item = match blocks.take() {
                    Some(blocks) => Item::Fill(blocks, all),
                    None => Item::Fill(nothing(), item.bounds()),
                };
            }
        }
        scene
    }

    fn blocks(&self, words: &Words, ink: AlphaColor<Srgb>) -> Fill {
        let mut path = BezPath::new();
        for line in &words.lines {
            let [x0, y0, x1, y1] =
                [line.left(), line.top(), line.right(), line.bottom()].map(|at| at * self.scale());
            path.extend(kurbo::Rect::new(x0, y0, x1, y1).path_elements(0.1));
        }
        Fill {
            geometry: Geometry::Path(Arc::new(path)),
            rule: FillRule::NonZero,
            brush: Brush::Solid(ink),
        }
    }
}

/// The color a part of the words is drawn in.
fn ink_of(item: &Item) -> Option<AlphaColor<Srgb>> {
    match item {
        Item::Glyphs(run, _) => Some(run.color),
        Item::Fill(Fill { brush: Brush::Solid(color), .. }, _) => Some(*color),
        _ => None,
    }
}

/// A color each of whose channels is at the end far from `ink`'s.
fn far_from(ink: AlphaColor<Srgb>) -> AlphaColor<Srgb> {
    let [red, green, blue, _] = ink.components.map(|channel| if channel < 0.5 { 1.0 } else { 0.0 });
    AlphaColor::new([red, green, blue, 1.0])
}

fn nothing() -> Fill {
    Fill {
        geometry: Geometry::Rect(kurbo::Rect::ZERO),
        rule: FillRule::NonZero,
        brush: Brush::Solid(AlphaColor::TRANSPARENT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::geometry::{Point, Size, Transform, Vector};
    use crate::golden::{self, Picture};
    use crate::painter::Painter;
    use crate::tiles::CallingThread;

    const INK: Color = Color::rgb8(0xF0, 0xF0, 0xF0);
    const GROUND: Color = Color::rgb8(0x20, 0x30, 0x40);

    fn rect([x, y, width, height]: [f64; 4]) -> Rect {
        Rect::new(Point::new(x, y), Size::new(width, height))
    }

    /// A word whose letters are at 10,10 and 20 by 6.
    fn of_a_word(to_scene: &dyn Fn(Rect) -> Rect) -> Words {
        Words {
            whole: "word".into(),
            trimmed: None,
            lines: vec![to_scene(rect([10.0, 10.0, 20.0, 6.0]))],
            clip: None,
            own_clip: None,
            size: 13.0,
            bold: false,
            by: 0,
            items: 0..0,
        }
    }

    /// Draws that word as an outline.
    fn word(painter: &mut Painter<'_>) {
        painter.words(of_a_word, |painter| painter.fill(&rect([10.0, 8.0, 20.0, 1.0]), INK));
    }

    /// 40 by 40 pixels on the ground, with what `draw` draws.
    fn scene(draw: impl FnOnce(&mut Painter<'_>)) -> Scene {
        let all = rect([0.0, 0.0, 40.0, 40.0]);
        let mut scene = Scene::new(1.0);
        let mut painter = Painter::new(&mut scene, all);
        painter.fill(&all, GROUND);
        draw(&mut painter);
        scene
    }

    fn picture(scene: &Scene, what: InPlace) -> Picture {
        let renderer = golden::scalar_renderer();
        golden::draw(&scene.with_words_as(what), 40.0, 40.0, &renderer, &CallingThread)
    }

    fn at(picture: &Picture, x: usize, y: usize) -> [u8; 4] {
        let from = (y * usize::from(picture.width) + x) * 4;
        picture.data[from..from + 4].try_into().unwrap()
    }

    #[test]
    fn blocks_are_where_the_letters_are_and_nothing_else_is() {
        let scene = scene(word);
        let (without, blocks) =
            (picture(&scene, InPlace::Nothing), picture(&scene, InPlace::Blocks));
        assert_eq!(at(&without, 15, 12), [0x20, 0x30, 0x40, 0xFF]);
        assert_eq!(at(&without, 15, 8), [0x20, 0x30, 0x40, 0xFF], "the letters are gone");
        assert_eq!(at(&blocks, 15, 12), [0xF0, 0xF0, 0xF0, 0xFF]);
        assert_eq!(at(&blocks, 15, 8), [0x20, 0x30, 0x40, 0xFF]);
    }

    #[test]
    fn the_lines_of_a_text_have_blocks_however_far_apart_they_are_drawn() {
        let all = rect([0.0, 0.0, 40.0, 600.0]);
        let mut scene = Scene::new(1.0);
        let mut painter = Painter::new(&mut scene, all);
        painter.fill(&all, GROUND);
        let words = |to_scene: &dyn Fn(Rect) -> Rect| Words {
            lines: [10.0, 590.0].map(|top| to_scene(rect([10.0, top, 20.0, 6.0]))).into(),
            ..of_a_word(to_scene)
        };
        painter.words(words, |painter| {
            for top in [8.0, 588.0] {
                painter.fill(&rect([10.0, top, 20.0, 1.0]), INK);
            }
        });
        let renderer = golden::scalar_renderer();
        let scene = scene.with_words_as(InPlace::Blocks);
        let blocks = golden::draw(&scene, 40.0, 600.0, &renderer, &CallingThread);
        assert_eq!([12, 592].map(|y| at(&blocks, 15, y)), [[0xF0, 0xF0, 0xF0, 0xFF]; 2]);
    }

    #[test]
    fn a_faded_group_fades_the_blocks_in_it() {
        let scene = scene(|painter| painter.opacity(0.5, word));
        let [red, ..] = at(&picture(&scene, InPlace::Blocks), 15, 12);
        assert!((0x87..=0x89).contains(&red), "half way from 20 to F0: {red:x}");
    }

    #[test]
    fn marks_differ_from_the_ground_that_has_the_color_of_the_ink() {
        let scene = scene(|painter| {
            painter.fill(&rect([0.0, 0.0, 40.0, 40.0]), INK);
            word(painter);
        });
        let pictures = [InPlace::Nothing, InPlace::Blocks, InPlace::Marks]
            .map(|what| at(&picture(&scene, what), 15, 12));
        assert_eq!(pictures[0], pictures[1]);
        assert_ne!(pictures[0], pictures[2]);
    }

    #[test]
    fn words_that_a_clip_hides_whole_are_not_there() {
        let scene = scene(|painter| {
            painter.clip(&rect([0.0, 30.0, 10.0, 10.0]), word);
            word(painter);
            painter.clip(&rect([0.0, 0.0, 40.0, 14.0]), |painter| {
                painter.clip(&rect([12.0, 0.0, 40.0, 40.0]), word);
            });
        });
        let clips: Vec<_> = scene.words().iter().map(|words| words.clip).collect();
        assert_eq!(clips, [None, Some(rect([12.0, 0.0, 28.0, 14.0]))]);
        assert_eq!(at(&picture(&scene, InPlace::Blocks), 15, 12), [0xF0, 0xF0, 0xF0, 0xFF]);
    }

    #[test]
    fn words_are_where_the_painter_s_space_puts_them_and_name_who_drew_them() {
        let scene = scene(|painter| {
            painter.drawn_by(7, |painter| {
                painter.drawn_by(8, word);
                painter.transform(Transform::translate(Vector::new(5.0, 2.0)), word);
            });
        });
        let drawn: Vec<_> = scene.words().iter().map(|words| (words.by, words.lines[0])).collect();
        assert_eq!(drawn, [(8, rect([10.0, 10.0, 20.0, 6.0])), (7, rect([15.0, 12.0, 20.0, 6.0]))]);
    }

    #[test]
    fn words_are_as_large_as_they_are_drawn() {
        let scene = scene(|painter| {
            word(painter);
            painter.transform(Transform::scale(0.5), word);
            painter.transform(Transform::rotate(0.5), word);
        });
        let sizes: Vec<f64> = scene.words().iter().map(|words| words.size.round()).collect();
        assert_eq!(sizes, [13.0, 7.0, 13.0]);
    }

    #[test]
    fn a_clip_is_its_own_that_who_drew_the_words_opened() {
        let scene = scene(|painter| {
            painter.clip(&rect([0.0, 0.0, 30.0, 30.0]), |painter| {
                painter.drawn_by(7, |painter| {
                    word(painter);
                    painter.clip(&rect([5.0, 5.0, 40.0, 40.0]), |painter| {
                        word(painter);
                        painter.drawn_by(8, word);
                    });
                });
            });
        });
        let (outer, both) = (rect([0.0, 0.0, 30.0, 30.0]), rect([5.0, 5.0, 25.0, 25.0]));
        let clips: Vec<_> =
            scene.words().iter().map(|words| (words.clip.unwrap(), words.own_clip)).collect();
        let own = rect([5.0, 5.0, 40.0, 40.0]);
        assert_eq!(clips, [(outer, None), (both, Some(own)), (both, None)]);
    }
}
