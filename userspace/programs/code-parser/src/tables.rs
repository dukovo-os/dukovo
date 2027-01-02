// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a merge has to know of a language: which parts of its tree are
//! lists and whether their order has a meaning, and which give something a
//! name. Each language has a file here, and one without lists or names has
//! none.
//!
//! An order has no meaning only where the language itself says so, or nobody
//! could tell the difference. Where there is a doubt the order is kept: then
//! a person is asked, which costs a minute.

mod css;
mod json;
mod markdown;
mod python;
mod rust;
mod shell;
mod toml;
mod yaml;

use std::ops::Range;

use tree_sitter::{Language, Node};

use crate::syntax::Syntax;
use crate::text::Text;

/// Lists that a language has.
pub(crate) struct ListOf {
    /// The parts that have the items in them, beside each other.
    pub(crate) within: &'static [&'static str],
    /// The parts that an item is made of. Anything else between two items,
    /// but for a comment and the separator, ends the list.
    pub(crate) items: &'static [&'static str],
    /// The field that the items are in, where others of their kind are not.
    pub(crate) field: Option<&'static str>,
    /// What stands between two items.
    pub(crate) separator: Option<char>,
    /// What tells an item from the others.
    pub(crate) key: fn(&Node<'_>) -> Range<usize>,
    /// Whether the order has a meaning.
    pub(crate) order: Order,
    /// Whether a part of the right kind is an item of the list, with what
    /// belongs to it from `above` on.
    pub(crate) is_item: fn(&Place<'_, '_>, &Node<'_>, above: usize) -> bool,
}

/// Whether the order of a list has a meaning.
#[derive(Clone, Copy)]
pub(crate) enum Order {
    /// It has, or it may.
    Kept,
    /// It has none.
    Free,
    /// It has none in the places that this knows.
    FreeIf(fn(&Place<'_, '_>) -> bool),
    /// It has none in a text that has nothing of this kind.
    FreeWithout(&'static str),
}

/// Where a list is.
pub(crate) struct Place<'a, 't> {
    pub(crate) text: &'a Text,
    /// The parts around it, the one with the items last.
    pub(crate) around: &'a [Node<'t>],
}

impl ListOf {
    /// Items that stand below each other and are told apart by all of their
    /// text.
    const LINES: ListOf = ListOf {
        within: &[],
        items: &[],
        field: None,
        separator: None,
        key: |node| node.byte_range(),
        order: Order::Kept,
        is_item: |_, _, _| true,
    };
}

/// How a language names things.
pub(crate) struct NamesOf {
    /// The parts that are names. One that nothing below has is used.
    pub(crate) names: &'static [&'static str],
    /// Which of them, and which others, give something their name. The first
    /// that fits counts.
    pub(crate) defined: &'static [DefinedBy],
    /// The parts whose names belong to them, with what they are called. An
    /// empty name says that they belong to what is around the part.
    pub(crate) owners: &'static [(&'static str, Called)],
    /// The parts that keep their names to themselves, as the body of a
    /// function.
    pub(crate) inner: &'static [&'static str],
    /// A part whose names come from elsewhere, if this is so: they are given
    /// there as well as used, as another one of the same name may be meant.
    pub(crate) brought: Option<(&'static str, IsSo)>,
    /// A part with this word in it says that what follows is there under a
    /// condition, so that there may be two of it.
    pub(crate) condition: Option<(&'static str, &'static str)>,
    /// How a name has to start to be one.
    pub(crate) starts: &'static str,
}

/// Where a part says what it is called.
pub(crate) type Called = fn(&Node<'_>) -> Option<Range<usize>>;

/// Whether something is so for a part.
pub(crate) type IsSo = fn(&Node<'_>) -> bool;

/// A part that gives something its name.
pub(crate) struct DefinedBy {
    /// What the name is in.
    pub(crate) part: &'static str,
    /// The field that has it there.
    pub(crate) field: Option<&'static str>,
    /// What kind it is of, where others have no field either.
    pub(crate) kind: Option<&'static str>,
    /// What `part` itself is in, and its field there.
    pub(crate) of: Option<(&'static str, &'static str)>,
    pub(crate) how: How,
}

/// How often a name may be defined.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// Once in what it belongs to.
    Once,
    /// As often as one likes, as an argument.
    Often,
    /// As often as one likes, if it starts with a small letter. Else it is the
    /// name of a constant, which is used.
    Small,
    /// It is used at the same place too.
    AndUsed,
}

const fn once(part: &'static str, field: &'static str) -> DefinedBy {
    DefinedBy { part, field: Some(field), kind: None, of: None, how: How::Once }
}

const fn often(part: &'static str, field: &'static str) -> DefinedBy {
    DefinedBy { how: How::Often, ..once(part, field) }
}

/// A name that is a `kind` within a `part`.
const fn directly(part: &'static str, kind: &'static str, how: How) -> DefinedBy {
    DefinedBy { part, field: None, kind: Some(kind), of: None, how }
}

impl NamesOf {
    const NONE: NamesOf = NamesOf {
        names: &[],
        defined: &[],
        owners: &[],
        inner: &[],
        brought: None,
        condition: None,
        starts: "",
    };
}

/// The number of a kind of parts, which may be that of a sign.
pub(crate) fn kind_id(grammar: &Language, kind: &str) -> u16 {
    match grammar.id_for_node_kind(kind, true) {
        0 => grammar.id_for_node_kind(kind, false),
        id => id,
    }
}

/// The bytes of a field of `node`.
fn field(node: &Node<'_>, name: &str) -> Option<Range<usize>> {
    node.child_by_field_name(name).map(|field| field.byte_range())
}

/// The field `key` of a pair.
fn field_key(pair: &Node<'_>) -> Range<usize> {
    field(pair, "key").unwrap_or(pair.byte_range())
}

/// The first part of a pair.
fn first(pair: &Node<'_>) -> Option<Range<usize>> {
    pair.named_child(0).map(|key| key.byte_range())
}

/// The owner of the names in a whole text, which nobody calls by a name: none
/// for a text with several documents, each of which may have the same.
fn one_document(text: &Node<'_>) -> Option<Range<usize>> {
    let mut cursor = text.walk();
    let documents = text.named_children(&mut cursor).filter(|part| !part.is_extra());
    (documents.take(2).count() < 2).then_some(0..0)
}

/// How far up a list looks to know what it is, at the most. A text whose
/// parts all look up to its start would take a time that grows with the
/// square.
const UP_MAX: usize = 16;

/// The text in `range`, if it is as short as a word.
fn word(text: &Text, range: Range<usize>) -> Option<String> {
    (range.len() <= 64).then(|| text.slice(range))
}

impl Syntax {
    /// The lists of the language.
    pub(crate) fn lists(self) -> &'static [ListOf] {
        match self {
            Syntax::Json => json::LISTS,
            Syntax::Toml => toml::LISTS,
            Syntax::Yaml => yaml::LISTS,
            Syntax::Shell => shell::LISTS,
            Syntax::Css => css::LISTS,
            Syntax::Python => python::LISTS,
            Syntax::Rust => rust::LISTS,
            Syntax::Markdown => markdown::LISTS,
            // Settings in sections are of many programs. Some take the last
            // of two, and systemd(1) runs several of one key in their order.
            Syntax::Ini => &[],
            // What a page shows stands in the order of its parts.
            Syntax::Html => &[],
            // The lines of a patch are counted, and words are no list.
            Syntax::Diff | Syntax::MarkdownWords => &[],
        }
    }

    /// The parts beside comments that belong to what is below them.
    pub(crate) fn above(self) -> &'static [&'static str] {
        match self {
            Syntax::Rust => &["attribute_item"],
            _ => &[],
        }
    }

    /// How the language names things.
    pub(crate) fn names(self) -> &'static NamesOf {
        match self {
            Syntax::Json => &json::NAMES,
            Syntax::Toml => &toml::NAMES,
            Syntax::Yaml => &yaml::NAMES,
            Syntax::Shell => &shell::NAMES,
            Syntax::Css => &css::NAMES,
            Syntax::Python => &python::NAMES,
            Syntax::Rust => &rust::NAMES,
            // A key of settings in sections may be there more than once.
            Syntax::Ini => &NamesOf::NONE,
            // The names of Markdown's links are used in its words, which are a
            // tree for each line.
            Syntax::Markdown | Syntax::MarkdownWords => &NamesOf::NONE,
            Syntax::Diff | Syntax::Html => &NamesOf::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name of a part or a field that the grammar does not have would match
    /// nothing, without a word.
    #[test]
    fn what_the_tables_name_is_in_the_grammars() {
        for syntax in Syntax::ALL {
            let grammar = syntax.grammar();
            let is_part = |kind: &str| assert_ne!(kind_id(&grammar, kind), 0, "{syntax:?}: {kind}");
            let is_field = |name: &str| {
                assert!(grammar.field_id_for_name(name).is_some(), "{syntax:?}: {name}");
            };
            for list in syntax.lists() {
                list.within.iter().chain(list.items).copied().for_each(is_part);
                list.field.into_iter().for_each(is_field);
                if let Order::FreeWithout(kind) = list.order {
                    is_part(kind);
                }
            }
            syntax.above().iter().copied().for_each(is_part);
            let names = syntax.names();
            names.names.iter().chain(names.inner).copied().for_each(is_part);
            names.owners.iter().map(|(part, _)| *part).for_each(is_part);
            names.condition.iter().map(|(part, _)| *part).for_each(is_part);
            names.brought.iter().map(|(part, _)| *part).for_each(is_part);
            for DefinedBy { part, field, kind, of, .. } in names.defined {
                [Some(*part), *kind, of.map(|of| of.0)].into_iter().flatten().for_each(is_part);
                [*field, of.map(|of| of.1)].into_iter().flatten().for_each(is_field);
            }
        }
    }
}
