// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Setting a text with Parley: shaping, bidirectional order and line
//! breaks are Parley's; trimming, alignment and the glyph runs handed to
//! the renderer are DukUI's.
//!
//! Parley lays the text out at the layout's scale, so its line metrics
//! fall on whole device pixels; every length then goes back to logical
//! pixels, the one unit of `Laid`, and the painter scales the runs again.
//! The line that a limit of lines makes last is broken at no width, so it
//! holds the rest of its paragraph and is trimmed by clusters rather than
//! by words.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::geometry::{Point, Size};
use dukui_render::glyph::{Glyph, GlyphRun};
use icu_properties::CodePointMapData;
use icu_properties::props::Script;
use parley::setting::Tag;
use parley::{
    BaseDirection, FontContext, FontFamily, FontFamilyName, FontFeature, FontFeatures, FontStyle,
    FontWeight, Language, Layout, LayoutContext, LineHeight, OverflowWrap, StyleProperty,
    TextWrapMode,
};

use self::kept::{Kept, Shaping};
use crate::cache::Key;
use crate::direction::first_strong;
use crate::fonts::{Among, Fonts, Stack};
use crate::laid::{Cell, Laid, Line, Spelling};
use crate::style::{Direction, Options, Parts, TextAlign, Truncate};
use crate::trim::{self, Atom};

mod columns;
mod kept;

/// What an ellipsis is set with.
static PLAIN: Parts = Parts { slanted: Vec::new(), mono: Vec::new(), room: Vec::new() };

/// U+2026, which ends a text that is cut.
pub(crate) const ELLIPSIS: &str = "\u{2026}";

/// How many spaces lie between two of the stops that a tab goes to, as in a
/// terminal.
const STOPS: f32 = 8.0;

/// How large code in a sentence is beside the words around it: the mono
/// role's 12 to the body's 13.
const MONO_SHARE: f32 = 12.0 / 13.0;

/// How much longer than its room a line may be and still fit, in device
/// pixels: the rounding of the sum of its letters, which differs with the
/// place each has in its line. Text fits in a room of its own width.
const ROUNDING: f32 = 1.0 / 64.0;

/// What one thread shapes with: Parley's font context, a clone of the
/// shared collection, its layout context, which keeps scratch space from
/// one layout to the next, and what it shaped last.
pub(crate) struct Context {
    fonts: FontContext,
    layout: LayoutContext<()>,
    kept: Kept,
}

impl Context {
    pub(crate) fn new(fonts: &Fonts) -> Context {
        Context { fonts: fonts.context(), layout: LayoutContext::new(), kept: Kept::default() }
    }
}

/// The face and size a run of glyphs is drawn in.
#[derive(Clone, Debug, PartialEq)]
struct RunFace {
    /// The blob fontique holds the face's file in, and its number there.
    face: (u64, u32),
    /// In Parley's units: logical pixels times the scale.
    size: f32,
    coords: Vec<i16>,
    /// Whether its letters lean, as the family has no italics.
    slanted: bool,
}

/// An atom of a line as it is drawn: the clusters one ligature joins, or
/// one cluster.
struct Placed {
    /// Where its bytes start: its place in the text's order.
    start: usize,
    /// A space or a line break, which hangs past a line's end and which an
    /// ellipsis does not stand next to.
    space: bool,
    /// Which of its line's clusters it has, left to right.
    clusters: Range<usize>,
    /// Which of its line's glyphs, whose places are from its left edge.
    glyphs: Range<usize>,
    run: usize,
    advance: f32,
    /// Whether its run goes right to left.
    rtl: bool,
}

/// The ellipsis that ends a trimmed line.
#[derive(Clone)]
struct Ellipsis {
    run: RunFace,
    glyphs: Vec<parley::Glyph>,
    advance: f32,
}

/// What a line draws, left to right.
enum Item<'a> {
    Atom(&'a Placed),
    Ellipsis(&'a Ellipsis),
}

/// A line ready to be placed.
struct SetLine {
    range: Range<usize>,
    top: f32,
    baseline: f32,
    height: f32,
    /// The line's faces, which its atoms' `run` index.
    runs: Vec<RunFace>,
    /// Each cluster's bytes and advance, an atom's next to each other.
    clusters: Vec<(Range<usize>, f32)>,
    /// The glyphs of the atoms, likewise.
    glyphs: Vec<parley::Glyph>,
    placed: Vec<Placed>,
    ellipsis: Option<(usize, Ellipsis)>,
    /// Its width, without the spaces that hang past its end.
    content: f32,
    /// The width of those spaces.
    hanging: f32,
    /// How far in from the side the text starts at it starts.
    indent: f32,
}

/// Lays `key`'s text out in the families of `stack`.
pub(crate) fn set(cx: &mut Context, fonts: &Fonts, stack: &Stack, key: &Key) -> Laid {
    let scale = key.scale();
    let options = &key.options;
    let limit = options.max_lines.map(|lines| usize::try_from(lines.max(1)).unwrap_or(usize::MAX));
    let one_line = limit.is_some() && options.truncate != Truncate::End;
    let text: Cow<'_, str> = if one_line { spaced(&key.text) } else { Cow::Borrowed(&key.text) };
    measure!(crate::measure::shaped(&text));
    #[expect(clippy::cast_possible_truncation, reason = "a width in device pixels fits an f32")]
    let room = key.width().map(|width| (width * scale) as f32);
    let fits = room.map(|room| room + ROUNDING);
    let shaping = Shaping {
        text: &text,
        families: &stack.families,
        signs: Some(stack),
        style: &key.style,
        options,
        direction: if options.is_part {
            options.direction
        } else {
            first_strong(&text).unwrap_or(options.direction)
        },
        weights: &options.weights,
        parts: &options.parts,
        mono: stack.mono.as_ref(),
        scale,
        generation: fonts.generation(),
    };
    // The lines a wrapped line goes on in start as far in as it does, but
    // leave at least half the room for their text.
    let indent = match (options.tab_stops, room) {
        (Some(stops), Some(room)) if text.starts_with([' ', '\t']) => {
            let indent = columns::of(cx, shaping).indentation(&text, usize::from(stops.get()));
            (indent * scale as f32).min(room / 2.0)
        }
        _ => 0.0,
    };
    let lines = kept::with_shaped(cx, shaping, |cx, layout| {
        break_lines(layout, fits, indent, limit, one_line);
        let dropped = layout.lines().last().is_some_and(|line| line.text_range().end < text.len());
        let last = layout.len().saturating_sub(1);
        let mut lines = Vec::with_capacity(layout.len());
        for (at, line) in layout.lines().enumerate() {
            let mut set_line = line_of(&line);
            if at > 0 {
                set_line.indent = indent;
            }
            let overflows = fits.is_some_and(|fits| set_line.content > fits);
            if at == last && limit.is_some() && (dropped || overflows) {
                trim_line(cx, fonts, shaping, options.truncate, &mut set_line, room);
            }
            lines.push(set_line);
        }
        lines
    });
    place(fonts, &lines, key, shaping.direction)
}

/// `text` with each line break a space of the same length, so its bytes
/// keep their places.
fn spaced(text: &str) -> Cow<'_, str> {
    const BREAKS: [char; 6] = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}'];
    if !text.contains(BREAKS) && !text.contains('\u{2029}') {
        return Cow::Borrowed(text);
    }
    let spaced: String = text
        .chars()
        .flat_map(|character| {
            let spaces = if BREAKS.contains(&character) || character == '\u{2029}' {
                character.len_utf8()
            } else {
                0
            };
            let kept = (spaces == 0).then_some(character);
            kept.into_iter().chain(std::iter::repeat_n(' ', spaces))
        })
        .collect();
    Cow::Owned(spaced)
}

/// The text of `shaping` shaped, its lines to be broken.
fn build(cx: &mut Context, shaping: Shaping<'_>) -> Layout<()> {
    if !shaping.text.contains('\t') {
        return shape(cx, shaping, &[]);
    }
    // Fonts have no glyph for a tab. A space is as many bytes, so each
    // letter keeps its place in the text.
    let spaces = shaping.text.replace('\t', " ");
    let spaced = Shaping { text: &spaces, ..shaping };
    if let Some(stops) = shaping.options.tab_stops {
        // Counted in columns, which code has.
        let columns = columns::of(cx, shaping);
        return shape(cx, spaced, &columns.tabs(shaping.text, usize::from(stops.get())));
    }
    let mut layout = shape(cx, spaced, &[]);
    let gaps = to_stops(&mut layout, shaping.text, shaping.scale);
    shape(cx, spaced, &gaps)
}

/// What each tab of `text` is longer than a space, in logical pixels, so
/// that it reaches the next stop: `layout` is that text with a space for each
/// tab. Stops are counted from the start of a paragraph, also in the lines
/// that it goes on in.
#[expect(clippy::cast_possible_truncation, reason = "a scale is a small number")]
fn to_stops(layout: &mut Layout<()>, text: &str, scale: f64) -> Vec<(usize, f32)> {
    layout.break_all_lines(None);
    let mut gaps = Vec::new();
    for line in layout.lines() {
        let line = line_of(&line);
        let mut pen = 0.0;
        for at in in_order(&line.placed) {
            let Placed { start, advance, .. } = line.placed[at];
            pen += advance;
            if text.as_bytes()[start] == b'\t' && advance > 0.0 {
                let apart = advance * STOPS;
                // A tab is at least a space long.
                let gap = (pen / apart - ROUNDING).ceil().mul_add(apart, -pen);
                gaps.push((start, gap / scale as f32));
                pen += gap;
            }
        }
    }
    gaps
}

/// The text of `shaping` as Parley shapes it, with each letter at a place in
/// `gaps` longer by its gap, in logical pixels.
fn shape(cx: &mut Context, shaping: Shaping<'_>, gaps: &[(usize, f32)]) -> Layout<()> {
    let Shaping {
        text,
        families,
        signs,
        style,
        options,
        direction,
        weights,
        parts,
        mono,
        scale,
        ..
    } = shaping;
    let names = |first: Option<&'_ Arc<str>>| -> Vec<FontFamilyName<'_>> {
        let families = first.into_iter().chain(families);
        families.map(|family| FontFamilyName::Named(Cow::Owned(family.to_string()))).collect()
    };
    let digits = if style.tabular() { b"tnum" } else { b"pnum" };
    let features = [FontFeature::new(Tag::new(digits), 1)];
    let language = options.language.as_deref().and_then(|tag| Language::parse(tag).ok());
    #[expect(clippy::cast_possible_truncation, reason = "a scale is a small number")]
    let scale = scale as f32;
    let mut builder = cx.layout.ranged_builder(&mut cx.fonts, text, scale, true);
    builder.push_default(StyleProperty::FontFamily(FontFamily::List(Cow::Owned(names(None)))));
    builder.push_default(StyleProperty::FontSize(style.text_size()));
    builder.push_default(StyleProperty::LineHeight(LineHeight::Absolute(style.line_height())));
    builder.push_default(StyleProperty::FontWeight(font_weight(style.weight_value())));
    builder.push_default(StyleProperty::FontFeatures(FontFeatures::List(Cow::Borrowed(&features))));
    builder.push_default(StyleProperty::Locale(language));
    // A word longer than the line breaks where it must, so text stays
    // within its width.
    builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
    for (range, weight) in weights.iter().filter(|(range, _)| text.get(range.clone()).is_some()) {
        builder.push(StyleProperty::FontWeight(font_weight(weight.value())), range.clone());
    }
    let is_whole = |range: &&Range<usize>| text.get((*range).clone()).is_some();
    for range in parts.slanted.iter().filter(is_whole) {
        builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
    }
    for range in parts.mono.iter().filter(is_whole) {
        let family = FontFamily::List(Cow::Owned(names(mono)));
        builder.push(StyleProperty::FontFamily(family), range.clone());
        let size = style.text_size() * MONO_SHARE;
        builder.push(StyleProperty::FontSize(size), range.clone());
        // Digits of code are as the font has them.
        let digits = FontFeatures::List(Cow::Borrowed(&[]));
        builder.push(StyleProperty::FontFeatures(digits), range.clone());
    }
    for (range, among) in signs.iter().flat_map(|stack| &stack.stretches) {
        let emoji = signs.map_or(0..0, |stack| stack.emoji.clone());
        let others = families.iter().take(emoji.start);
        let first = (*among == Among::EmojiFirst).then(|| &families[emoji]);
        let families = first.into_iter().flatten().chain(others);
        let names = families.map(|family| FontFamilyName::Named(Cow::Owned(family.to_string())));
        let family = FontFamily::List(Cow::Owned(names.collect()));
        builder.push(StyleProperty::FontFamily(family), range.clone());
    }
    for &(at, room) in &parts.room {
        if let Some(character) = text.get(at..).and_then(|rest| rest.chars().next()) {
            let range = at..at + character.len_utf8();
            builder.push(StyleProperty::LetterSpacing(f32::from(room)), range);
        }
    }
    if options.tab_stops.is_some() {
        // A word too long for the line starts after the indentation all
        // the same, and leaves no line with nothing on it.
        let blank = text.len() - text.trim_start_matches([' ', '\t']).len();
        let first = text[blank..].chars().next().map_or(0, char::len_utf8);
        if blank > 0 {
            builder.push(StyleProperty::TextWrapMode(TextWrapMode::NoWrap), 0..blank + first);
        }
    }
    for &(at, gap) in gaps {
        builder.push(StyleProperty::LetterSpacing(gap), at..=at);
    }
    builder.set_base_direction(match direction {
        Direction::LeftToRight => BaseDirection::Ltr,
        Direction::RightToLeft => BaseDirection::Rtl,
    });
    builder.build(text)
}

fn font_weight(weight: u16) -> FontWeight {
    FontWeight::new(f32::from(weight))
}

/// Breaks lines at `room` (none: at paragraphs alone), and at most
/// `limit` of them, the last of which takes the rest of its paragraph. The
/// lines after the first have `indent` less room.
fn break_lines(
    layout: &mut Layout<()>,
    room: Option<f32>,
    indent: f32,
    limit: Option<usize>,
    one_line: bool,
) {
    let mut breaker = layout.break_lines();
    breaker.state_mut().set_layout_max_advance(f32::INFINITY);
    let mut lines = 0;
    loop {
        let last = one_line || limit.is_some_and(|limit| lines + 1 >= limit);
        let advance = if last { f32::INFINITY } else { room.unwrap_or(f32::INFINITY) };
        let advance = if lines > 0 { advance - indent } else { advance };
        breaker.state_mut().set_line_max_advance(advance);
        if breaker.break_next().is_none() {
            break;
        }
        lines += 1;
        if limit.is_some_and(|limit| lines >= limit) {
            break;
        }
    }
    breaker.finish();
}

/// A Parley line's atoms, left to right, and its metrics.
fn line_of(line: &parley::Line<'_, ()>) -> SetLine {
    let metrics = line.metrics();
    let mut runs = Vec::new();
    let mut clusters = Vec::new();
    let mut glyphs: Vec<parley::Glyph> = Vec::new();
    let mut placed: Vec<Placed> = Vec::new();
    for run in line.runs() {
        runs.push(run_face(&run));
        let first = placed.len();
        for cluster in run.clusters() {
            let space = cluster.is_space_or_nbsp() || cluster.is_hard_line_break();
            if !cluster.is_ligature_continuation() || placed.len() == first {
                placed.push(Placed {
                    start: cluster.text_range().start,
                    space: true,
                    clusters: clusters.len()..clusters.len(),
                    glyphs: glyphs.len()..glyphs.len(),
                    run: runs.len() - 1,
                    advance: 0.0,
                    rtl: run.is_rtl(),
                });
            }
            let atom = placed.last_mut().expect("an atom was pushed for the first cluster");
            let mut pen = 0.0;
            glyphs.extend(cluster.glyphs().map(|mut glyph| {
                glyph.x += pen;
                pen += glyph.advance;
                glyph
            }));
            atom.glyphs.end = glyphs.len();
            clusters.push((cluster.text_range(), cluster.advance()));
            atom.clusters.end = clusters.len();
            atom.advance += cluster.advance();
            atom.space &= space;
        }
        if run.is_rtl() {
            // Right to left, a ligature's first cluster is its rightmost.
            placed[first..].reverse();
            for atom in &placed[first..] {
                clusters[atom.clusters.clone()].reverse();
            }
        }
    }
    let order = in_order(&placed);
    let hanging: f32 = order
        .iter()
        .rev()
        .map(|&at| &placed[at])
        .take_while(|atom| atom.space)
        .map(|atom| atom.advance)
        .sum();
    let content = placed.iter().map(|atom| atom.advance).sum::<f32>() - hanging;
    SetLine {
        range: line.text_range(),
        top: metrics.block_min_coord,
        baseline: metrics.baseline,
        height: metrics.line_height,
        runs,
        clusters,
        glyphs,
        placed,
        ellipsis: None,
        content,
        hanging,
        indent: 0.0,
    }
}

fn run_face(run: &parley::Run<'_, ()>) -> RunFace {
    let font = run.font();
    RunFace {
        face: (font.data.id(), font.index),
        size: run.font_size(),
        coords: run.normalized_coords().iter().map(|coord| coord.to_bits()).collect(),
        slanted: run.synthesis().skew().is_some(),
    }
}

/// The places of `placed`'s atoms in the text's order.
fn in_order(placed: &[Placed]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..placed.len()).collect();
    order.sort_by_key(|&at| placed[at].start);
    order
}

/// Trims `line`, of the text of `shaping`, to `room` with an ellipsis. The
/// ellipsis takes the font of the atom it stands beside where the line
/// would be cut without it.
fn trim_line(
    cx: &mut Context,
    fonts: &Fonts,
    shaping: Shaping<'_>,
    truncate: Truncate,
    line: &mut SetLine,
    room: Option<f32>,
) {
    let room = room.unwrap_or(f32::INFINITY);
    let order = in_order(&line.placed);
    let atoms: Vec<Atom> = order
        .iter()
        .map(|&at| Atom { advance: line.placed[at].advance, space: line.placed[at].space })
        .collect();
    let beside = beside(trim::trim(&atoms, room, truncate), truncate, atoms.len());
    let family = beside.and_then(|atom| {
        let run = &line.runs[line.placed[order[atom]].run];
        fonts.painted(&[(run.face, run.slanted)]).pop().flatten().map(|painted| painted.family)
    });
    let ellipsis = ellipsis(cx, family.as_deref(), shaping);
    let width = ellipsis.as_ref().map_or(0.0, |ellipsis| ellipsis.advance);
    let kept = trim::trim(&atoms, room - width, truncate);
    let mut keeps = vec![false; line.placed.len()];
    for (atom, &at) in order.iter().enumerate() {
        keeps[at] = kept.keeps(atom);
    }
    let at = ellipsis_place(&keeps, truncate, shaping.direction);
    let placed = std::mem::take(&mut line.placed);
    line.placed =
        placed.into_iter().zip(&keeps).filter_map(|(atom, keep)| keep.then_some(atom)).collect();
    line.content = line.placed.iter().map(|atom| atom.advance).sum::<f32>() + width;
    line.hanging = 0.0;
    line.ellipsis = ellipsis.map(|ellipsis| (at, ellipsis));
}

/// The atom, in the text's order, an ellipsis stands beside once `kept`
/// is trimmed at `truncate`: the last kept before it, or the first kept
/// after it at the start.
fn beside(kept: trim::Kept, truncate: Truncate, atoms: usize) -> Option<usize> {
    let after = (kept.suffix < atoms).then_some(kept.suffix);
    let before = kept.prefix.checked_sub(1);
    let near = if truncate == Truncate::Start { after.or(before) } else { before.or(after) };
    near.or_else(|| atoms.checked_sub(1).map(|_| 0))
}

/// Where, among the line's atoms left to right, the ellipsis stands:
/// at the end the text's direction gives an end trimmed, at its start for
/// a start trimmed, and where the first atom left out was for the middle.
fn ellipsis_place(keeps: &[bool], truncate: Truncate, direction: Direction) -> usize {
    let kept = keeps.iter().filter(|keep| **keep).count();
    let right_to_left = direction == Direction::RightToLeft;
    match truncate {
        Truncate::End if right_to_left => 0,
        Truncate::End => kept,
        Truncate::Start if right_to_left => kept,
        Truncate::Start => 0,
        Truncate::Middle => {
            let first_gone = keeps.iter().position(|keep| !keep).unwrap_or(keeps.len());
            keeps[..first_gone].iter().filter(|keep| **keep).count()
        }
    }
}

/// The ellipsis in `family`, the font of the run beside it: U+2026, or
/// three full stops where the font has no U+2026, or U+2026 in the first
/// of the text's families that has it.
fn ellipsis(cx: &mut Context, family: Option<&str>, line: Shaping<'_>) -> Option<Ellipsis> {
    let line = Shaping { text: ELLIPSIS, signs: None, weights: &[], parts: &PLAIN, ..line };
    kept::ellipsis(cx, line, family, |cx| {
        let own: Vec<Arc<str>> = family.map(Arc::from).into_iter().collect();
        let tries = [(ELLIPSIS, &own[..]), ("...", &own[..]), (ELLIPSIS, line.families)];
        tries.into_iter().find_map(|(text, families)| dots(cx, Shaping { text, families, ..line }))
    })
}

/// The ellipsis that `dots` is, if its families have a font for it.
fn dots(cx: &mut Context, dots: Shaping<'_>) -> Option<Ellipsis> {
    if dots.families.is_empty() {
        return None;
    }
    let mut layout = build(cx, dots);
    layout.break_all_lines(None);
    let line = layout.lines().next()?;
    let run = line.runs().next()?;
    let mut glyphs = Vec::new();
    let mut pen = 0.0;
    for cluster in run.visual_clusters() {
        glyphs.extend(cluster.glyphs().map(|mut glyph| {
            glyph.x += pen;
            pen += glyph.advance;
            glyph
        }));
    }
    let drawn = !glyphs.is_empty() && glyphs.iter().all(|glyph| glyph.id != 0);
    drawn.then(|| Ellipsis { run: run_face(&run), glyphs, advance: run.advance() })
}

/// Aligns the lines of `key`'s text, which reads as `direction` says, and
/// gathers their glyph runs and clusters, in logical pixels.
fn place(fonts: &Fonts, lines: &[SetLine], key: &Key, direction: Direction) -> Laid {
    let scale = key.scale();
    let logical = |length: f32| f64::from(length) / scale;
    let widest = lines.iter().map(|line| line.content + line.indent).fold(0.0, f32::max);
    let room = key.width().map_or(widest, |width| width as f32 * scale as f32);
    let faces: Vec<((u64, u32), bool)> = lines
        .iter()
        .flat_map(|line| {
            let ellipsis = line.ellipsis.iter().map(|(_, ellipsis)| &ellipsis.run);
            line.runs.iter().chain(ellipsis).map(|run| (run.face, run.slanted))
        })
        .collect();
    let painted = fonts.painted(&faces);
    let painted = |run: &RunFace| {
        let at = faces.iter().position(|known| *known == (run.face, run.slanted))?;
        painted[at].clone()
    };
    let mut laid = Laid::new(Arc::clone(&key.text));
    laid.right_to_left = direction == Direction::RightToLeft;
    #[cfg(feature = "testing")]
    {
        laid.letters = (key.style.text_size(), key.style.weight_value());
    }
    for (number, line) in lines.iter().enumerate() {
        let x = line_start(line, room, &key.options, laid.right_to_left);
        laid.line_starts.push(logical(x));
        let baseline = logical(line.baseline);
        let mut groups = Groups::default();
        let mut pen = x;
        let items = items(line);
        for item in &items {
            let first = laid.cells.len();
            let (run, glyphs, advance) = match item {
                Item::Atom(atom) => {
                    let mut left = pen;
                    for (at, (range, advance)) in
                        line.clusters[atom.clusters.clone()].iter().enumerate()
                    {
                        laid.cells.push(Cell {
                            range: range.clone(),
                            line: number,
                            x: logical(left),
                            width: logical(*advance),
                            rtl: atom.rtl,
                            glyphs: if at == 0 { atom.glyphs.len() as u32 } else { 0 },
                            joined: at > 0,
                        });
                        left += advance;
                    }
                    (&line.runs[atom.run], &line.glyphs[atom.glyphs.clone()], atom.advance)
                }
                Item::Ellipsis(ellipsis) => (&ellipsis.run, &ellipsis.glyphs[..], ellipsis.advance),
            };
            let whole = matches!(item, Item::Atom(atom) if close_set(&key.text, line, atom));
            groups.add(run, glyphs, pen, whole);
            groups.spell(first..laid.cells.len(), glyphs.len());
            pen += advance;
        }
        for (run, start, glyphs, whole, spelling) in groups.done {
            let Some(painted) = painted(run) else {
                continue;
            };
            let glyphs: Vec<Glyph> = glyphs
                .iter()
                .map(|glyph| Glyph {
                    id: glyph.id,
                    x: (f64::from(glyph.x) / scale) as f32,
                    y: (f64::from(glyph.y) / scale) as f32,
                })
                .collect();
            laid.glyphs += glyphs.len();
            #[cfg(test)]
            laid.families.push(Arc::clone(&painted.family));
            let mut glyph_run =
                GlyphRun::new(painted.font, (f64::from(run.size) / scale) as f32, glyphs)
                    .with_coords(run.coords.clone());
            if whole || painted.monospace {
                glyph_run = glyph_run.on_whole_pixels();
            }
            laid.runs.push((glyph_run, Point::new(logical(start), baseline)));
            laid.spelling.push(spelling);
        }
        laid.lines.push(Line {
            range: line.range.clone(),
            top: logical(line.top),
            baseline,
            height: logical(line.height),
        });
        laid.truncated |= line.ellipsis.is_some();
    }
    laid.size = Size::new(
        logical(widest),
        lines.last().map_or(0.0, |line| logical(line.top + line.height)),
    );
    laid.first_baseline = laid.lines.first().map_or(0.0, |line| line.baseline);
    laid
}

/// What `line` draws, left to right.
fn items(line: &SetLine) -> Vec<Item<'_>> {
    let mut items: Vec<Item<'_>> = line.placed.iter().map(Item::Atom).collect();
    if let Some((at, ellipsis)) = &line.ellipsis {
        items.insert((*at).min(items.len()), Item::Ellipsis(ellipsis));
    }
    items
}

/// Where `line`'s left edge goes, in Parley's units, within `room`, whose
/// start is where what is around the text starts. Spaces that hang past a
/// line's end stay out of its alignment: in a text that is `right_to_left`,
/// they are on its left.
fn line_start(line: &SetLine, room: f32, options: &Options, right_to_left: bool) -> f32 {
    let free = room - line.indent - line.content;
    let content_left = if free <= 0.0 {
        if right_to_left { free } else { 0.0 }
    } else {
        match (options.align, options.direction == Direction::RightToLeft) {
            (TextAlign::Start, false) | (TextAlign::End, true) => 0.0,
            (TextAlign::Start, true) | (TextAlign::End, false) => free,
            (TextAlign::Center, _) => free / 2.0,
        }
    };
    content_left + if right_to_left { -line.hanging } else { line.indent }
}

/// Whether `atom` of `line` is in Chinese, Japanese or Korean, whose glyphs are
/// placed on whole pixels across.
fn close_set(text: &str, line: &SetLine, atom: &Placed) -> bool {
    let of = CodePointMapData::<Script>::new();
    let Some(first) =
        line.clusters[atom.clusters.clone()].first().and_then(|(range, _)| text.get(range.clone()))
    else {
        return false;
    };
    first.chars().any(|character| {
        matches!(
            of.get(character),
            Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul | Script::Bopomofo
        )
    })
}

/// Glyphs gathered into runs of one face, each from its left edge.
#[derive(Default)]
struct Groups<'a> {
    done: Vec<(&'a RunFace, f32, Vec<parley::Glyph>, bool, Spelling)>,
}

impl<'a> Groups<'a> {
    fn add(&mut self, run: &'a RunFace, glyphs: &[parley::Glyph], left: f32, whole: bool) {
        let same = self
            .done
            .last()
            .is_some_and(|(last, _, _, last_whole, _)| *last == run && *last_whole == whole);
        if !same {
            self.done.push((run, left, Vec::new(), whole, Spelling::default()));
        }
        let (_, start, kept, ..) = self.done.last_mut().expect("a group was pushed");
        let offset = left - *start;
        kept.extend(glyphs.iter().map(|glyph| parley::Glyph { x: glyph.x + offset, ..*glyph }));
    }

    /// Notes that the last `glyphs` glyphs draw the clusters `cells`, or an
    /// ellipsis where there are none.
    fn spell(&mut self, cells: Range<usize>, glyphs: usize) {
        let (_, _, kept, _, spelling) = self.done.last_mut().expect("a group was pushed");
        if cells.is_empty() {
            spelling.dots = Some((kept.len() - glyphs, glyphs));
        } else if spelling.cells.is_empty() {
            spelling.cells = cells;
        } else {
            spelling.cells.end = cells.end;
        }
    }
}

#[cfg(test)]
mod tests;
