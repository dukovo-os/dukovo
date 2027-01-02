// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader is told of a text to read: its headings with
//! their levels, its lists, tables, notes and links, for what is in view,
//! as a list tells of its rows.

use std::iter;

use dukui_render::geometry::{Point, Rect, Size, Vector};

use super::input::Does;
use super::page::{COLUMNS, What, Words};
use super::widget::RichWidget;
use crate::Text;
use crate::access::{self, Action, Role, State, TextRun};
use crate::rich::{BlockKind, ListMark, StyledText};
use crate::widget::AccessCx;

/// What sets the keys of the parts of a table apart from those of blocks,
/// and both from those of links (`Stop::key`).
const ROW: u64 = 1 << 62;
const CELL: u64 = 1 << 61;

/// The longest name of a block, in bytes: that of a paragraph of a book.
const LONGEST_NAME: usize = 2048;

/// A node of a block that others may stand in, until all of them are read.
struct Open {
    depth: usize,
    key: u64,
    rect: Rect,
    node: access::Node,
}

/// `one` and `other`, and what is between them.
fn around(one: Rect, other: Rect) -> Rect {
    let (left, top) = (one.left().min(other.left()), one.top().min(other.top()));
    let (right, bottom) = (one.right().max(other.right()), one.bottom().max(other.bottom()));
    Rect::new(Point::new(left, top), Size::new(right - left, bottom - top))
}

/// Gives `open` to the block it stands in, or to `page`.
fn close(open: &mut Vec<Open>, page: &mut access::Node) {
    let Some(done) = open.pop() else { return };
    match open.last_mut() {
        Some(outer) => {
            outer.rect = around(outer.rect, done.rect);
            outer.node.add_part(done.key, done.rect, done.node);
        }
        None => page.add_part(done.key, done.rect, done.node),
    }
}

/// Names `node` by its words, as a text of the app is. Of very long ones only
/// the start is a name: the reader reads on in the lines.
fn name(node: &mut access::Node, words: &StyledText) {
    let words = words.text();
    node.set_name(Text::data(&words[..words.floor_char_boundary(LONGEST_NAME)]));
}

impl RichWidget {
    pub(super) fn tell(&self, cx: &AccessCx, page: &mut access::Node) {
        page.set_role(Role::Document);
        if let Some(name) = &self.kind.name {
            page.set_name(name.clone());
        } else if let Some(first) = self.kind.text.outline().first() {
            page.set_name(Text::data(first.words()));
        }
        let corner = Vector::new(
            cx.bounds().left() + self.view.left(),
            cx.bounds().top() + self.view.top() - self.scrolled(),
        );
        let blocks = self.kind.text.blocks();
        let mut open: Vec<Open> = Vec::new();
        let mut last = None;
        for piece in self.shown.clone() {
            let Some(set) = self.page.laid(piece) else { continue };
            let of = self.page.pieces[piece];
            let block = &blocks[of.block as usize];
            if self.page.picture(of.block as usize).is_some() {
                // A picture that shows has a node of its own, and its link
                // stands beside it.
                while open.last().is_some_and(|it| it.depth >= block.depth()) {
                    close(&mut open, page);
                }
                last = Some(of.block);
                let outer = open.last_mut().map_or(&mut *page, |outer| &mut outer.node);
                self.tell_links(outer, piece, of.leaf as usize, corner);
                continue;
            }
            let top = self.page.top(piece);
            let rect = Rect::new(
                Point::new(corner.x, corner.y + top + set.gap),
                Size::new(self.view.width(), (set.height - set.gap - set.under).max(0.0)),
            );
            let at = Vector::new(corner.x - self.page.slid(of.block as usize), corner.y + top);
            if last != Some(of.block) {
                last = Some(of.block);
                while open.last().is_some_and(|it| it.depth >= block.depth()) {
                    close(&mut open, page);
                }
                let node = self.told(of.block as usize);
                open.push(Open { depth: block.depth(), key: of.block.into(), rect, node });
            }
            let Some(here) = open.last_mut() else { continue };
            here.rect = around(here.rect, rect);
            if let What::Row(row) = of.what {
                let mut node = access::Node::default();
                node.set_role(Role::Row);
                if let BlockKind::Table(table) = block.kind() {
                    node.set_position(row as usize + 1, table.rows());
                }
                // The cells behind the last that has words have no stretch.
                let leaves = self.page.leaves(piece).map(Some).chain(iter::repeat(None));
                for (column, (leaf, words)) in leaves.zip(&set.words).enumerate() {
                    let mut cell = access::Node::default();
                    cell.set_role(if row == 0 { Role::ColumnHeader } else { Role::Cell });
                    cell.set_name(Text::data(words.laid.text()));
                    if let Some(leaf) = leaf {
                        self.tell_links(&mut cell, piece, leaf, corner);
                    }
                    let place = Rect::new(words.at + at, words.laid.size());
                    let key = (piece * COLUMNS + column) as u64;
                    node.add_part(CELL | key, place, cell);
                }
                here.node.add_part(ROW | piece as u64, rect, node);
                continue;
            }
            for (leaf, words) in self.page.leaves(piece).zip(&set.words) {
                Self::tell_words(&mut here.node, words, at);
                self.tell_links(&mut here.node, piece, leaf, corner);
            }
        }
        while !open.is_empty() {
            close(&mut open, page);
        }
    }

    /// The node of `block`, without its words.
    fn told(&self, block: usize) -> access::Node {
        let blocks = self.kind.text.blocks();
        let mut node = access::Node::default();
        match blocks[block].kind() {
            BlockKind::Heading(level, words) => {
                node.set_role(Role::Heading);
                node.set_heading_level(*level);
                name(&mut node, words);
            }
            BlockKind::Item(mark, words) => {
                node.set_role(Role::ListItem);
                name(&mut node, words);
                let (position, count) = self.page.position(block);
                node.set_position(position, count);
                node.set_level(self.page.list_level(block));
                // A box that can be ticked has a node of its own.
                if *mark == ListMark::Task(true) && !self.page.has_boxes {
                    node.set_state(State::Checked);
                }
            }
            BlockKind::Note(kind, _) => {
                node.set_role(Role::Group);
                node.set_name(Text::message(super::widget::NOTES[super::page::place_of(*kind)]));
            }
            BlockKind::Quote(_) => {
                node.set_role(Role::Group);
                node.set_name(Text::message("dukui-rich-quote"));
            }
            BlockKind::Code(code) => {
                node.set_role(Role::Group);
                node.set_name(match code.language() {
                    Some(language) => Text::message("dukui-rich-code-in").arg("language", language),
                    None => Text::message("dukui-rich-code"),
                });
            }
            BlockKind::Table(table) => {
                node.set_role(Role::Table);
                // A table of a text has no title of its own: the names of its
                // columns tell it from another.
                let columns: Vec<_> = table.words_of(0).iter().map(StyledText::text).collect();
                node.set_name(Text::data(&columns.join(", ")));
                node.set_description(
                    Text::message("dukui-rich-table")
                        .arg("rows", table.rows() as f64)
                        .arg("columns", table.columns().len() as f64),
                );
            }
            BlockKind::Picture(picture) => {
                node.set_role(Role::Image);
                node.set_name(Text::data(picture.description()));
                // On a button the words are the button's own.
                let offer = self.page.offer(block).filter(|offer| !offer.is_button);
                if let Some(offer) = offer {
                    node.set_description(Text::data(&offer.words));
                }
            }
            BlockKind::Break => node.set_role(Role::Separator),
            kind => {
                node.set_role(Role::Label);
                kind.words().into_iter().for_each(|words| name(&mut node, words));
            }
        }
        node
    }

    fn tell_words(node: &mut access::Node, words: &Words, at: Vector) {
        let text = words.laid.text();
        if text.is_empty() {
            return;
        }
        for run in TextRun::lines(text, &words.laid, words.at + at) {
            node.add_text_run(run);
        }
    }

    /// Tells of the links in the stretch `leaf`, and of the button of code. The
    /// page begins at `corner`.
    fn tell_links(&self, node: &mut access::Node, piece: usize, leaf: usize, corner: Vector) {
        let Some(set) = self.page.laid(piece) else { return };
        let first = self.page.leaves(piece).start;
        for stop in self.page.stops_in(piece, leaf) {
            let place = self.page.targets(&stop, false).into_iter().reduce(around);
            let Some(place) = place else { continue };
            let mut link = access::Node::default();
            match &stop.does {
                Does::Follow(to) => {
                    let block = self.page.block_of(leaf);
                    let words = match self.kind.text.blocks()[block].kind() {
                        BlockKind::Picture(picture) if picture.description().is_empty() => {
                            to.as_str()
                        }
                        BlockKind::Picture(picture) => picture.description(),
                        _ => &set.words[leaf - first].laid.text()[stop.range.clone()],
                    };
                    link.set_role(Role::Link);
                    link.set_name(Text::data(words));
                    // What the writer says of one that leaves the app may be
                    // untrue.
                    let address = self.address_of(to);
                    let own = || to.title().unwrap_or(to.as_str()).to_owned();
                    link.set_description(Text::data(&address.unwrap_or_else(own)));
                    if self.page.is_in_line(&stop) {
                        link.set_in_line();
                    }
                }
                Does::Copy(_) => {
                    link.set_role(Role::Button);
                    link.set_name(Text::message("dukui-rich-copy-code"));
                }
                Does::Tick(block, ticked) => {
                    link.set_role(Role::CheckBox);
                    if let Some(words) = self.kind.text.blocks()[*block].words() {
                        name(&mut link, words);
                    }
                    if !ticked {
                        link.set_state(State::Checked);
                    }
                }
                Does::Load => {
                    link.set_role(Role::Button);
                    if let Some(offer) = self.page.offer(self.page.block_of(leaf)) {
                        link.set_name(Text::data(&offer.words));
                    }
                }
            }
            link.add_action(Action::Default);
            link.add_action(Action::Focus);
            if self.focused && self.stop.as_ref() == Some(&stop) {
                link.set_state(State::Focused);
            }
            node.add_part(stop.key(), Rect::new(place.origin + corner, place.size), link);
        }
    }
}
