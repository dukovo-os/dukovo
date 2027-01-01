// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one thread shaped last, for the next text that needs the same.
//!
//! A label is set several times in a row as the window is laid out: in the
//! room it could have, in what its neighbors leave it, and in the box it is
//! drawn in. Only its lines and its ellipsis differ, so the text is shaped
//! once and broken again. And the names of a list of files are cut with
//! one and the same ellipsis.

use std::num::NonZeroU8;
use std::ops::Range;
use std::sync::Arc;

use parley::Layout;

use super::columns::Columns;
use super::{Context, Ellipsis, build};
use crate::fonts::Stack;
use crate::style::{Direction, Options, Parts, TextStyle, Weight};

/// What a text is shaped with: all that changes its glyphs, and nothing of
/// how they are broken into lines and placed.
#[derive(Clone, Copy)]
pub(super) struct Shaping<'a> {
    pub(super) text: &'a str,
    pub(super) families: &'a [Arc<str>],
    /// The families with the stretches of the text that try them otherwise,
    /// for a text that is not a piece of another. They follow from the text
    /// and the families, so a kept text is not compared by them.
    pub(super) signs: Option<&'a Stack>,
    pub(super) style: &'a TextStyle,
    pub(super) options: &'a Options,
    /// Which way the text reads.
    pub(super) direction: Direction,
    /// The ranges of `text` with a weight of their own.
    pub(super) weights: &'a [(Range<usize>, Weight)],
    /// What else some of `text` differs in.
    pub(super) parts: &'a Parts,
    /// The family of what is set as code, if there is any.
    pub(super) mono: Option<&'a Arc<str>>,
    pub(super) scale: f64,
    /// The fonts' generation, as a font of the same name may have come.
    pub(super) generation: u64,
}

/// A [`Shaping`] that is kept.
struct Shaped {
    text: String,
    families: Vec<Arc<str>>,
    style: TextStyle,
    direction: Direction,
    language: Option<String>,
    tab_stops: Option<NonZeroU8>,
    weights: Vec<(Range<usize>, Weight)>,
    parts: Parts,
    scale: f64,
    generation: u64,
}

impl Shaped {
    fn of(shaping: Shaping<'_>) -> Shaped {
        Shaped {
            text: shaping.text.to_owned(),
            families: shaping.families.to_vec(),
            style: shaping.style.clone(),
            direction: shaping.direction,
            language: shaping.options.language.clone(),
            tab_stops: shaping.options.tab_stops,
            weights: shaping.weights.to_vec(),
            parts: shaping.parts.clone(),
            scale: shaping.scale,
            generation: shaping.generation,
        }
    }

    fn is(&self, shaping: Shaping<'_>) -> bool {
        self.text == shaping.text
            && self.families == shaping.families
            && self.style == *shaping.style
            && self.direction == shaping.direction
            && self.language == shaping.options.language
            && self.tab_stops == shaping.options.tab_stops
            && self.weights == shaping.weights
            && self.parts == *shaping.parts
            && self.scale.to_bits() == shaping.scale.to_bits()
            && self.generation == shaping.generation
    }
}

/// The last text a thread shaped, and the last ellipsis.
#[derive(Default)]
pub(super) struct Kept {
    text: Option<(Shaped, Layout<()>)>,
    /// With the family of the run it stands beside, whose font it takes.
    ellipsis: Option<(Shaped, Option<String>, Ellipsis)>,
    /// With the text the digit was measured for, whose bytes do not count.
    columns: Option<(Shaped, Columns)>,
}

/// Calls `f` with the text of `shaping` shaped, its lines to be broken.
pub(super) fn with_shaped<R>(
    cx: &mut Context,
    shaping: Shaping<'_>,
    f: impl FnOnce(&mut Context, &mut Layout<()>) -> R,
) -> R {
    let (shaped, mut layout) =
        cx.kept.text.take().filter(|(shaped, _)| shaped.is(shaping)).unwrap_or_else(|| {
            let layout = build(cx, shaping);
            (Shaped::of(shaping), layout)
        });
    let result = f(cx, &mut layout);
    cx.kept.text = Some((shaped, layout));
    result
}

/// The ellipsis for `shaping` beside a run in `family`, which `make` makes
/// unless it is the last one again.
pub(super) fn ellipsis(
    cx: &mut Context,
    shaping: Shaping<'_>,
    family: Option<&str>,
    make: impl FnOnce(&mut Context) -> Option<Ellipsis>,
) -> Option<Ellipsis> {
    if let Some((shaped, beside, ellipsis)) = &cx.kept.ellipsis
        && beside.as_deref() == family
        && shaped.is(shaping)
    {
        return Some(ellipsis.clone());
    }
    let made = make(cx)?;
    cx.kept.ellipsis = Some((Shaped::of(shaping), family.map(str::to_owned), made.clone()));
    Some(made)
}

/// The columns `shaping`'s text is set in, which `make` measures unless they
/// are the last ones again.
pub(super) fn columns(
    cx: &mut Context,
    shaping: Shaping<'_>,
    make: impl FnOnce(&mut Context) -> Columns,
) -> Columns {
    if let Some((shaped, columns)) = &cx.kept.columns
        && shaped.is(shaping)
    {
        return *columns;
    }
    let made = make(cx);
    cx.kept.columns = Some((Shaped::of(shaping), made));
    made
}
