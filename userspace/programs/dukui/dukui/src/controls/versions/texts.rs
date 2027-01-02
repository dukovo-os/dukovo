// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of both versions laid out, each side in a stack of its own as a
//! code editor lays out a document. The stack knows nothing of rows: a line is
//! asked for by its number, and comes with its places from its own top left.

use std::num::NonZeroU8;
use std::ops::Range;

use dukui_render::geometry::{Point, Rect};
use dukui_text::edit::{Block, Editing, Layouts as _, Over, Splice, Stacked};
use dukui_text::{Direction, Options, TextStyle};

use crate::controls::field::stand_ins;
use crate::controls::look::text_options;
use crate::versions::{Side, SideText, Versions};
use crate::window_tree::env::Env;

/// How many columns there are from one tab stop to the next.
const TAB: NonZeroU8 = NonZeroU8::new(4).unwrap();

/// How much higher a line is than one of an editor: marks around words have
/// room between two lines.
const AIR: f32 = 20.0 / 18.0;

/// The style of the text, the line numbers and the signs.
pub(in crate::controls) fn style() -> TextStyle {
    TextStyle::mono().taller_lines(AIR)
}

/// A line of one side, or what of it is in view.
#[derive(Clone, Debug, Default)]
pub(in crate::controls) struct LaidLine {
    /// Its pieces, with their places from the top left of the line: one, but
    /// for a very long line.
    pub(in crate::controls) blocks: Vec<Block>,
    pub(in crate::controls) height: f64,
}

/// Both sides, laid out.
pub(in crate::controls) struct Texts {
    old: Stacked,
    new: Stacked,
}

impl Texts {
    pub(in crate::controls) fn new(env: &Env) -> Texts {
        let options = Texts::options(env);
        let stack = || {
            let scale = env.device_scale();
            let stack = Stacked::new(env.shaper.clone(), style(), options.clone(), None, scale);
            stack.in_parts().shown_as(stand_ins)
        };
        Texts { old: stack(), new: stack() }
    }

    /// Code reads from the left in every language.
    fn options(env: &Env) -> Options {
        let code = Options { tab_stops: Some(TAB), ..Options::default() };
        text_options(env, Direction::LeftToRight, &code)
    }

    /// Lays lines out for `width`, or each on one line, at `scale`. Returns
    /// whether that is another way than before.
    pub(in crate::controls) fn set_format(
        &mut self,
        env: &Env,
        width: Option<f64>,
        scale: f64,
    ) -> bool {
        let options = Texts::options(env);
        let old = self.old.set_format(options.clone(), width, scale);
        self.new.set_format(options, width, scale) || old
    }

    /// Lets go of what was laid out, for other versions.
    pub(in crate::controls) fn forget(&mut self) {
        self.old.forget();
        self.new.forget();
    }

    fn stack(&mut self, side: Side) -> &mut Stacked {
        match side {
            Side::Old => &mut self.old,
            Side::New => &mut self.new,
        }
    }

    pub(in crate::controls) fn line_height(&self) -> f64 {
        self.new.line_height()
    }

    pub(in crate::controls) fn line_baseline(&self) -> f64 {
        self.new.line_baseline()
    }

    /// The layouts of a side, as the editing core asks for them.
    pub(super) fn of<'a>(&'a mut self, versions: &'a Versions, side: Side) -> Over<'a> {
        let text: &SideText = versions.text(side);
        self.stack(side).over(text, &Splice::default())
    }

    /// Where line `line` begins in the heights that [`Texts::of`] goes by.
    pub(super) fn top(&mut self, versions: &Versions, side: Side, line: usize) -> f64 {
        let start = versions.text(side).start(line);
        self.of(versions, side).block(start, false).at.y
    }

    /// What is laid out of line `line` in the heights `down` and the widths
    /// `across`, both from its own top left.
    pub(in crate::controls) fn line(
        &mut self,
        versions: &Versions,
        (side, line): (Side, usize),
        down: &Range<f64>,
        across: &Range<f64>,
    ) -> LaidLine {
        let text = versions.text(side);
        let mut over = self.of(versions, side);
        let first = over.block(text.start(line), false);
        let top = first.at.y;
        if first.starts_paragraph() && first.ends_paragraph() {
            let height = first.laid.size().height;
            return LaidLine { blocks: vec![moved(first, top)], height };
        }
        // A line this long is in parts: beside each other on one line, or
        // below each other where it wraps.
        let in_line = first.row().is_some();
        let band = if in_line { top..top + 0.5 } else { top + down.start..top + down.end };
        let blocks: Vec<Block> = over
            .band(band, across.clone())
            .into_iter()
            .filter(|block| block.paragraph == line)
            .collect();
        let height = if in_line {
            first.laid.size().height
        } else if line + 1 < text.lines() {
            over.block(text.start(line + 1), false).at.y - top
        } else {
            over.size().height - top
        };
        LaidLine { blocks: blocks.into_iter().map(|block| moved(block, top)).collect(), height }
    }

    /// The width of the widest line laid out so far.
    pub(in crate::controls) fn width(&mut self, versions: &Versions) -> f64 {
        let old = self.of(versions, Side::Old).size().width;
        old.max(self.of(versions, Side::New).size().width)
    }

    /// The cursor of `editing` on line `line`, from the line's top left.
    pub(super) fn caret(
        &mut self,
        versions: &Versions,
        (side, line): (Side, usize),
        editing: &Editing,
    ) -> Rect {
        let top = self.top(versions, side, line);
        let caret = editing.caret(versions.text(side), &mut self.of(versions, side));
        Rect::new(Point::new(caret.left(), caret.top() - top), caret.size)
    }

    /// How many lines were laid out since this was made.
    #[cfg(test)]
    pub(in crate::controls) fn laid_out(&self) -> usize {
        self.old.laid_out() + self.new.laid_out()
    }
}

/// `block` with its place from `top` down.
fn moved(mut block: Block, top: f64) -> Block {
    block.at.y -= top;
    block
}

/// Whether line `line` is too long to look for words in it that changed.
pub(super) fn is_long(versions: &Versions, side: Side, line: usize) -> bool {
    versions.text(side).range(line).len() > LONG
}

/// A line with more bytes than this is laid out in parts, and shown plain.
const LONG: usize = 10_000;
