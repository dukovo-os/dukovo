// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a scene is told of a laid-out text as it is drawn, for a check of
//! what a person sees of it.

use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::words::Words;

use crate::laid::Laid;
use crate::style::Weight;

/// How high small letters are, in ems: about what they are in every face
/// that is read on a screen.
const SMALL_LETTERS: f64 = 0.5;

/// The words of `laid` drawn with its top left at `origin`, in the scene
/// that `to_scene` takes a rectangle to.
pub(crate) fn of(laid: &Laid, origin: Point, to_scene: &dyn Fn(Rect) -> Rect) -> Words {
    let (size, weight) = laid.letters;
    let height = f64::from(size) * SMALL_LETTERS;
    // The left and the right edge of what is written in each line, found in
    // one pass: a long text has very many of both.
    let mut edges: Vec<Option<(f64, f64)>> = vec![None; laid.lines.len()];
    for cell in &laid.cells {
        if let Some(edge) = edges.get_mut(cell.line)
            && !laid.text()[cell.range.clone()].trim().is_empty()
        {
            let (left, right) = edge.unwrap_or((f64::INFINITY, f64::NEG_INFINITY));
            *edge = Some((left.min(cell.x), right.max(cell.x + cell.width)));
        }
    }
    let lines = laid.lines.iter().zip(edges).filter_map(|(line, edge)| {
        let (left, right) = edge?;
        let corner = Point::new(origin.x + left, origin.y + line.baseline - height);
        Some(to_scene(Rect::new(corner, Size::new(right - left, height))))
    });
    Words {
        whole: laid.text().into(),
        trimmed: laid.truncated().then(|| trimmed(laid)),
        lines: lines.collect(),
        clip: None,
        own_clip: None,
        size: size.into(),
        bold: weight >= Weight::Bold.value(),
        by: 0,
        items: 0..0,
    }
}

/// What is drawn of a text that was trimmed, with an ellipsis where letters
/// are missing.
fn trimmed(laid: &Laid) -> String {
    let text = laid.text();
    let mut shown = String::new();
    let mut end = 0;
    let mut add = |range: std::ops::Range<usize>| {
        if text.get(end..range.start).is_some_and(|missing| !missing.trim().is_empty()) {
            shown.push('…');
        }
        shown.push_str(&text[range.clone()]);
        end = range.end;
    };
    let mut drawn: Vec<_> = laid.cells.iter().map(|cell| cell.range.clone()).collect();
    drawn.sort_unstable_by_key(|range| range.start);
    drawn.dedup();
    drawn.into_iter().for_each(&mut add);
    add(text.len()..text.len());
    shown
}

#[cfg(test)]
mod tests {
    use dukui_render::color::Color;
    use dukui_render::glyph::Antialias;
    use dukui_render::painter::Painter;
    use dukui_render::scene::Scene;

    use crate::{Fonts, Options, Shaper, TextStyle, Truncate};

    use super::*;

    const TEXT: &str = "Water the lavender at noon";

    fn drawn(options: &Options, width: f64) -> Words {
        let laid = Shaper::new(Fonts::for_tests()).layout(
            TEXT,
            &TextStyle::body(),
            options,
            Some(width),
            1.0,
        );
        let mut scene = Scene::new(1.0);
        let all = Rect::new(Point::default(), Size::new(400.0, 400.0));
        let mut painter = Painter::new(&mut scene, all);
        laid.paint(&mut painter, Point::new(10.0, 20.0), Color::rgb8(0, 0, 0), Antialias::Gray);
        scene.words()[0].clone()
    }

    #[test]
    fn a_text_that_fits_is_drawn_whole_in_the_lines_it_takes() {
        let words = drawn(&Options::default(), 120.0);
        assert_eq!((&*words.whole, words.trimmed), (TEXT, None));
        assert_eq!((words.size, words.bold), (13.0, false));
        assert_eq!(words.lines.len(), 2);
        for line in &words.lines {
            assert!(line.left() >= 10.0 && line.right() <= 130.0 && line.top() > 20.0, "{line:?}");
            assert!((line.height() - 6.5).abs() < 1e-6, "{line:?}");
        }
    }

    #[test]
    fn a_trimmed_text_says_what_is_left_of_it() {
        let trimmed = |truncate| {
            let options = Options { max_lines: Some(1), truncate, ..Options::default() };
            drawn(&options, 90.0).trimmed.unwrap()
        };
        let end = trimmed(Truncate::End);
        let left = end.strip_suffix('…').unwrap();
        assert!(!left.is_empty() && TEXT.starts_with(left), "{end}");
        let middle = trimmed(Truncate::Middle);
        let (before, after) = middle.split_once('…').unwrap();
        assert!(TEXT.starts_with(before) && TEXT.ends_with(after), "{middle}");
        assert!(!before.is_empty() && !after.is_empty(), "{middle}");
    }
}
