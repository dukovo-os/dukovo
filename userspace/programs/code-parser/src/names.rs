// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names that a text defines and uses, as far as its grammar alone can
//! tell. What gives a name is in [`crate::tables`].
//!
//! Who compares versions by these says that a name is gone, or there twice. So
//! a name that holds in a part of the text alone is told as one that may be
//! there more than once, and what could be a use is a use.

use std::num::NonZeroU16;
use std::ops::Range;

use dukui_code_protocol::{Defined, NAMES_MAX, Names, WITHIN_MAX};
use tree_sitter::{Language, Node, Tree};

use crate::syntax::Syntax;
use crate::tables::{Called, DefinedBy, How, NamesOf, kind_id};
use crate::text::Text;
use crate::walk::{Step, Untold, walk};

/// The names in `tree`.
///
/// # Errors
///
/// As [`walk`], and [`Untold::TooMuch`] for a text with too many names.
pub(crate) fn names(
    text: &Text,
    tree: &Tree,
    syntax: Syntax,
    stops: &mut dyn FnMut() -> bool,
) -> Result<Names, Untold> {
    let kinds = Kinds::new(syntax.names(), &syntax.grammar());
    let mut names = Names::default();
    let mut path: Vec<Part> = Vec::new();
    walk(
        tree,
        stops,
        |_| true,
        |step| {
            let Step::In(node, field) = step else {
                path.pop();
                return Ok(());
            };
            let kind = node.kind_id();
            let is_condition = kinds.is_condition(text, &node);
            let outer = match path.last_mut() {
                None => Owner::Text,
                Some(part) if part.has_condition && !is_condition && !node.is_extra() => {
                    part.has_condition = false;
                    Owner::Inner
                }
                Some(part) => {
                    part.has_condition |= is_condition;
                    part.inner.clone()
                }
            };
            if let Some(how) = kinds.how(&path, kind, field) {
                let within = path.last().and_then(|part| part.outer.range());
                kinds.take(text, node.byte_range(), how, within, &mut names);
            }
            if names.defined.len().max(names.used.len()) > NAMES_MAX {
                return Err(Untold::TooMuch);
            }
            let inner = kinds.owner(text, &node, &outer);
            let is_brought =
                path.last().is_some_and(|part| part.is_brought) || kinds.is_brought(&node);
            path.push(Part { kind, field, outer, inner, is_brought, has_condition: false });
            Ok(())
        },
    )?;
    Ok(names)
}

/// A key without its quotes.
fn unquoted(text: &Text, range: Range<usize>) -> Range<usize> {
    let sign = |at: usize| text.rest(at).first().copied();
    let first = sign(range.start);
    let is_quoted =
        range.len() > 1 && matches!(first, Some(b'"' | b'\'')) && first == sign(range.end - 1);
    if is_quoted { range.start + 1..range.end - 1 } else { range }
}

/// What a name belongs to.
#[derive(Clone)]
enum Owner {
    /// The whole text.
    Text,
    /// What is called so here.
    One(Range<usize>),
    /// A part that keeps it to itself, or one within another.
    Inner,
}

impl Owner {
    fn range(&self) -> Option<Range<usize>> {
        match self {
            Owner::Text => Some(0..0),
            Owner::One(range) => Some(range.clone()),
            Owner::Inner => None,
        }
    }
}

/// A part around the one that is looked at.
struct Part {
    kind: u16,
    field: Option<NonZeroU16>,
    /// What its own name belongs to.
    outer: Owner,
    /// What the names in it belong to.
    inner: Owner,
    /// Whether the names in it come from elsewhere.
    is_brought: bool,
    /// Whether the next child is there under a condition.
    has_condition: bool,
}

/// What a part says of the name that it is.
#[derive(Clone, Copy)]
enum Says {
    Defines(How),
    Uses,
}

/// A table, in the numbers of the grammar.
struct Kinds {
    of: &'static NamesOf,
    names: Vec<u16>,
    defined: Vec<Gives>,
    owners: Vec<(u16, Called)>,
    inner: Vec<u16>,
    brought: Option<u16>,
    condition: Option<u16>,
}

/// A [`DefinedBy`].
struct Gives {
    part: u16,
    field: Option<NonZeroU16>,
    kind: Option<u16>,
    of: Option<(u16, Option<NonZeroU16>)>,
    how: How,
}

impl Kinds {
    fn new(of: &'static NamesOf, grammar: &Language) -> Kinds {
        let id = |kind: &str| kind_id(grammar, kind);
        let gives = |by: &DefinedBy| Gives {
            part: id(by.part),
            field: by.field.and_then(|name| grammar.field_id_for_name(name)),
            kind: by.kind.map(id),
            of: by.of.map(|(part, field)| (id(part), grammar.field_id_for_name(field))),
            how: by.how,
        };
        Kinds {
            of,
            names: of.names.iter().copied().map(id).collect(),
            defined: of.defined.iter().map(gives).collect(),
            owners: of.owners.iter().map(|(part, called)| (id(part), *called)).collect(),
            inner: of.inner.iter().copied().map(id).collect(),
            brought: of.brought.map(|(part, _)| id(part)),
            condition: of.condition.map(|(part, _)| id(part)),
        }
    }

    /// What a part of this kind, within those of `path`, says as a name.
    /// None, if it is none.
    fn how(&self, path: &[Part], kind: u16, field: Option<NonZeroU16>) -> Option<Says> {
        let part = path.last()?;
        let is_name = self.names.contains(&kind);
        let around = path.len().checked_sub(2).map(|above| (path[above].kind, part.field));
        let fits = |by: &&Gives| {
            by.part == part.kind
                && by.field.is_none_or(|name| field == Some(name))
                && by.kind.is_none_or(|one| kind == one)
                && by.of.is_none_or(|of| around == Some(of))
        };
        let by = self.defined.iter().find(fits).filter(|by| is_name || by.is_whole());
        let other = if part.is_brought { Says::Defines(How::AndUsed) } else { Says::Uses };
        by.map(|by| Says::Defines(by.how)).or(is_name.then_some(other))
    }

    /// Adds the name in `range`.
    fn take(
        &self,
        text: &Text,
        range: Range<usize>,
        says: Says,
        within: Option<Range<usize>>,
        names: &mut Names,
    ) {
        let at = unquoted(text, range);
        let starts = self.of.starts.as_bytes();
        // What is called `_` cannot be called by its name.
        let is_nameless = at.is_empty() || (at.len() == 1 && text.rest(at.start).starts_with(b"_"));
        if is_nameless || !text.parts(at.start..at.start + starts.len()).flatten().eq(starts) {
            return;
        }
        let is_large = || text.rest(at.start).first().is_some_and(u8::is_ascii_uppercase);
        let (defines, uses) = match says {
            Says::Uses => (None, true),
            Says::Defines(How::Once) => (Some(within), false),
            Says::Defines(How::Often) => (Some(None), false),
            Says::Defines(How::AndUsed) => (Some(None), true),
            Says::Defines(How::Small) if is_large() => (None, true),
            Says::Defines(How::Small) => (Some(None), false),
        };
        names.defined.extend(defines.map(|within| Defined { at: at.clone(), within }));
        names.used.extend(uses.then_some(at));
    }

    /// What the names in `node` belong to, which itself belongs to `outer`.
    fn owner(&self, text: &Text, node: &Node<'_>, outer: &Owner) -> Owner {
        let kind = node.kind_id();
        if self.inner.contains(&kind) {
            return Owner::Inner;
        }
        let Some((_, called)) = self.owners.iter().find(|(part, _)| *part == kind) else {
            return outer.clone();
        };
        match (outer, called(node).filter(|name| name.len() <= WITHIN_MAX)) {
            (_, Some(name)) if name.is_empty() => outer.clone(),
            (Owner::Text, Some(name)) => Owner::One(unquoted(text, name)),
            _ => Owner::Inner,
        }
    }

    fn is_brought(&self, node: &Node<'_>) -> bool {
        self.brought == Some(node.kind_id())
            && self.of.brought.is_some_and(|(_, is_from_elsewhere)| is_from_elsewhere(node))
    }

    fn is_condition(&self, text: &Text, node: &Node<'_>) -> bool {
        self.condition == Some(node.kind_id())
            && self
                .of
                .condition
                .is_some_and(|(_, word)| text.slice(node.byte_range()).contains(word))
    }
}

impl Gives {
    /// Whether all that the field has is the name, whatever it is made of, as
    /// a key.
    fn is_whole(&self) -> bool {
        self.kind.is_some() || self.how == How::Once
    }
}
