// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lists of a text, and its errors: what a merge has to know of a
//! language. Which parts of a tree are lists is in [`crate::tables`]: a list
//! that is joined and should not be is wrong there.

use std::num::NonZeroU16;
use std::ops::Range;

use dukui_code_protocol::{ITEMS_MAX, Item, List, Structure};
use tree_sitter::{Language, Node, Tree};

use crate::syntax::Syntax;
use crate::tables::{ListOf, Order, Place, kind_id};
use crate::text::Text;
use crate::walk::{Step, Untold, walk};

/// The lists of `tree` that the tables name, and how many errors it has.
///
/// # Errors
///
/// As [`walk`], and [`Untold::TooMuch`] for a text with too many items.
pub(crate) fn structure(
    text: &Text,
    tree: &Tree,
    syntax: Syntax,
    stops: &mut dyn FnMut() -> bool,
) -> Result<Structure, Untold> {
    let grammar = syntax.grammar();
    let rows: Vec<Row> = syntax.lists().iter().map(|list| Row::new(list, &grammar)).collect();
    let mut rows_of: Vec<Vec<usize>> = vec![Vec::new(); grammar.node_kind_count()];
    for (number, row) in rows.iter().enumerate() {
        for within in row.list.within {
            rows_of[usize::from(kind_id(&grammar, within))].push(number);
        }
    }
    let above = syntax.above().iter().map(|kind| kind_id(&grammar, kind)).collect();
    let found = Structure { errors: errors(tree, stops)?, ..Structure::default() };
    let mut finder = Finder { text, rows, above, found, items: 0, comments: None };
    // The parts around the one that is looked at, each with its list so far.
    let mut path: Vec<Node<'_>> = Vec::new();
    let mut parts: Vec<Part<'_>> = Vec::new();
    walk(
        tree,
        stops,
        |node| !is_comment(node),
        |step| {
            match step {
                Step::In(node, field) => {
                    if let Some(part) = parts.last_mut().filter(|part| !part.rows.is_empty()) {
                        finder.child(part, &path, node, field)?;
                    }
                    finder.look_for_what_spoils(node.kind_id());
                    finder.comments = finder.comments_with(&node);
                    let rows = rows_of.get(usize::from(node.kind_id()));
                    path.push(node);
                    parts.push(Part { rows: rows.map_or(&[], Vec::as_slice), ..Part::default() });
                }
                Step::Out => {
                    if let Some(mut part) = parts.pop() {
                        finder.end(&mut part, &path);
                    }
                    path.pop();
                }
            }
            Ok(())
        },
    )?;
    Ok(finder.finish())
}

/// How many errors `tree` has.
///
/// # Errors
///
/// As [`walk`].
pub(crate) fn errors(tree: &Tree, stops: &mut dyn FnMut() -> bool) -> Result<usize, Untold> {
    let mut errors = 0;
    let mut path: Vec<Node<'_>> = Vec::new();
    walk(tree, stops, Node::has_error, |step| {
        match step {
            Step::In(node, _) => {
                errors += errors_at(&node, path.last());
                path.push(node);
            }
            Step::Out => drop(path.pop()),
        }
        Ok(())
    })?;
    Ok(errors)
}

/// How many errors a part of a tree is: one where something is missing or
/// where the grammar has no place for what comes, and one for each thing there.
/// So a mistake that spoils half of the text is not as good as a small one.
fn errors_at(node: &Node<'_>, parent: Option<&Node<'_>>) -> usize {
    usize::from(node.is_error() || node.is_missing())
        + usize::from(parent.is_some_and(Node::is_error))
}

/// Whether a part may stand between any two others. So may what the grammar has
/// no place for.
fn is_comment(node: &Node<'_>) -> bool {
    node.is_extra() && !node.is_error()
}

/// A row of the tables, in the numbers of the grammar.
struct Row {
    list: &'static ListOf,
    items: Vec<u16>,
    field: Option<NonZeroU16>,
    separator: Option<u16>,
    /// What gives the order a meaning if the text has it, and whether it has.
    unless: Option<u16>,
    is_spoiled: bool,
    /// The lists that depend on that.
    free: Vec<usize>,
}

impl Row {
    fn new(list: &'static ListOf, grammar: &Language) -> Row {
        let unless = match list.order {
            Order::FreeWithout(kind) => Some(kind_id(grammar, kind)),
            _ => None,
        };
        Row {
            list,
            items: list.items.iter().map(|kind| kind_id(grammar, kind)).collect(),
            field: list.field.and_then(|name| grammar.field_id_for_name(name)),
            separator: list.separator.map(|sign| kind_id(grammar, sign.encode_utf8(&mut [0; 4]))),
            unless,
            is_spoiled: false,
            free: Vec::new(),
        }
    }
}

/// A part whose children are gone through.
#[derive(Default)]
struct Part<'a> {
    /// The lists that it may have.
    rows: &'a [usize],
    list: Option<Begun>,
    /// Where what belongs to the next item begins, and the last row that the
    /// item may begin in.
    above: Option<(usize, usize)>,
    /// The row that the last child ended in.
    row: Option<usize>,
}

/// A list that may go on.
struct Begun {
    row: usize,
    items: Vec<Item>,
    /// Whether the last of them may go on.
    is_open: bool,
}

struct Finder<'a> {
    text: &'a Text,
    rows: Vec<Row>,
    /// What belongs to what is below it, beside comments.
    above: Vec<u16>,
    found: Structure,
    items: usize,
    /// The comments with a line of their own that were passed last, when
    /// nothing else came since.
    comments: Option<Comments>,
}

#[derive(Clone)]
struct Comments {
    range: Range<usize>,
    /// The last row that what they belong to may begin in.
    row: usize,
}

impl Finder<'_> {
    /// Takes a child of `part`, which is the last of `path`.
    fn child(
        &mut self,
        part: &mut Part<'_>,
        path: &[Node<'_>],
        node: Node<'_>,
        field: Option<NonZeroU16>,
    ) -> Result<(), Untold> {
        let kind = node.kind_id();
        self.give_back_comments(part);
        let Some(from) = self.start(part, node) else { return Ok(()) };
        if let Some(list) = &mut part.list
            && self.rows[list.row].separator == Some(kind)
        {
            list.is_open = false;
            return Ok(());
        }
        let place = Place { text: self.text, around: path };
        let fits = |row: &&usize| {
            let row = &self.rows[**row];
            row.items.contains(&kind)
                && (row.field.is_none() || row.field == field)
                && (row.list.is_item)(&place, &node, from)
        };
        let row = part.rows.iter().find(fits).copied();
        if part.list.as_ref().is_some_and(|list| Some(list.row) != row) {
            self.end(part, path);
        }
        let to = self.without_space(node.byte_range());
        let Some(row) = row.filter(|_| to > node.start_byte()) else { return Ok(()) };
        let begun = || Begun { row, items: Vec::new(), is_open: false };
        let list = part.list.get_or_insert_with(begun);
        if let Some(item) = list.items.last_mut().filter(|_| list.is_open) {
            (item.range.end, item.key.end) = (to, to);
            return Ok(());
        }
        self.items += 1;
        if self.items > ITEMS_MAX {
            return Err(Untold::TooMuch);
        }
        let key = (self.rows[row].list.key)(&node);
        list.items.push(Item { range: from..to, key: key.start..key.end.min(to) });
        list.is_open = self.rows[row].separator.is_some();
        Ok(())
    }

    /// Where `node` begins with what is above it and belongs to it. None, if it
    /// is itself such a thing, or a comment beside something.
    fn start(&self, part: &mut Part<'_>, node: Node<'_>) -> Option<usize> {
        let (first_row, end) = (node.start_position().row, node.end_position());
        // Some parts end with the end of their line.
        let last_row = end.row - usize::from(end.column == 0 && end.row > first_row);
        let begins_line = part.row.replace(last_row).is_none_or(|row| row < first_row);
        let above = part.above.take().filter(|above| first_row <= above.1).map(|above| above.0);
        let start = above.unwrap_or(node.start_byte());
        if self.above.contains(&node.kind_id()) {
            part.above = Some((start, usize::MAX));
        } else if is_comment(&node) {
            // Below a blank line, or beside an item, it is of something else.
            part.above = (begins_line || above.is_some()).then_some((start, last_row + 1));
        } else {
            return Some(start);
        }
        None
    }

    /// Ends the list that `part`, the last of `path`, has begun.
    fn end(&mut self, part: &mut Part<'_>, path: &[Node<'_>]) {
        self.give_back_comments(part);
        let Some(Begun { row, items, .. }) = part.list.take() else { return };
        let row = &mut self.rows[row];
        let ordered = match row.list.order {
            Order::Kept => true,
            Order::Free => false,
            Order::FreeIf(is_free) => !is_free(&Place { text: self.text, around: path }),
            Order::FreeWithout(_) => {
                row.free.push(self.found.lists.len());
                false
            }
        };
        let separator = row.list.separator;
        self.found.lists.push(List { items, ordered, separator });
    }

    /// The comments before what comes next, once `node` was passed.
    fn comments_with(&self, node: &Node<'_>) -> Option<Comments> {
        let start = node.start_byte();
        let line = self.text.line_start(start);
        if !is_comment(node) || self.without_space(line..start) > line {
            return None;
        }
        let row = node.start_position().row;
        let above = self.comments.as_ref().filter(|comments| comments.row == row);
        let start = above.map_or(start, |comments| comments.range.start);
        let end = self.without_space(node.byte_range());
        Some(Comments { range: start..end, row: node.end_position().row + 1 })
    }

    /// Gives comments below an item that are told as its end to what follows:
    /// YAML knows that an item has ended only once the next one begins.
    fn give_back_comments(&self, part: &mut Part<'_>) {
        let last = part.list.as_mut().and_then(|list| list.items.last_mut());
        if let (Some(Item { range, key }), Some(comments)) = (last, &self.comments)
            && range.end == comments.range.end
            && key.start < comments.range.start
        {
            range.end = self.without_space(range.start..comments.range.start);
            key.end = key.end.min(range.end);
            part.above = Some((comments.range.start, comments.row));
        }
    }

    /// Where the bytes in `range` end without the spaces after them, which
    /// some grammars count in.
    fn without_space(&self, range: Range<usize>) -> usize {
        let is_space = |at: usize| self.text.rest(at).first().is_some_and(u8::is_ascii_whitespace);
        let mut end = range.end;
        while end > range.start && is_space(end - 1) {
            end -= 1;
        }
        end
    }

    fn look_for_what_spoils(&mut self, kind: u16) {
        for row in &mut self.rows {
            row.is_spoiled |= row.unless == Some(kind);
        }
    }

    fn finish(mut self) -> Structure {
        for list in self.rows.iter().filter(|row| row.is_spoiled).flat_map(|row| &row.free) {
            self.found.lists[*list].ordered = true;
        }
        self.found
    }
}
