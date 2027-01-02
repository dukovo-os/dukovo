// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text to read on paper: what each block says it is to who has the pages
//! read aloud, as the accessibility tree says it of a window.

use std::sync::atomic::{AtomicU32, Ordering};

use dukui_render::paper::Tag;

use super::page::What;
use super::widget::RichWidget;
use crate::render::Painter;
use crate::rich::BlockKind;

/// Set in the key of a list, whose number may be that of a block.
const LIST: u64 = 1 << 31;

/// A number that no other text has, by which its blocks are told from those
/// of another in one document.
pub(super) fn next_number() -> u32 {
    static NUMBERS: AtomicU32 = AtomicU32::new(0);
    NUMBERS.fetch_add(1, Ordering::Relaxed)
}

impl RichWidget {
    /// Calls `draw` to draw `piece`, as a part of the block it is of.
    pub(super) fn tagged(
        &self,
        painter: &mut Painter<'_>,
        piece: usize,
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        if !painter.for_paper() {
            return draw(painter);
        }
        let of = self.page.pieces[piece];
        let block = of.block as usize;
        // The elements around the text count theirs from 0.
        let key = |number: u64| Some(1 << 63 | u64::from(self.number) << 32 | number);
        let own = key(u64::from(of.block));
        match self.kind.text.blocks()[block].kind() {
            BlockKind::Heading(level, _) => painter.tagged(Tag::Heading(*level), own, draw),
            BlockKind::Item(..) => {
                let list = key(LIST | self.page.list_of(block));
                painter.tagged(Tag::List, list, |painter| painter.tagged(Tag::Item, own, draw));
            }
            BlockKind::Table(_) if matches!(of.what, What::Row(_)) => {
                painter.tagged(Tag::Table, own, |painter| painter.tagged(Tag::Row, None, draw));
            }
            BlockKind::Picture(picture) => {
                painter.tagged(Tag::Figure(picture.description().into()), own, draw);
            }
            BlockKind::Break => draw(painter),
            _ => painter.tagged(Tag::Paragraph, own, draw),
        }
    }
}
