// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A message cut into its own words and the values put into it, so that a
//! card shows each apart and windowd isolates the values (section 43.5 of
//! the design); and the translations in use on this thread, which the
//! words of a card are made with.
//!
//! One variable is read two ways: a select chooses on its raw value (`true`,
//! a choice's name, a number's plural category) and a placeable shows what a
//! person reads (a choice's label, an item's name). Fluent has one value for
//! each variable, so the pattern is copied with each placeable's variable
//! renamed, and what is shown goes in as a marker that the result is cut at.
//! A marker in the copy also says where a function reads a variable and
//! where a select chose a variant that stands for one value. So a card
//! counts as said what the formatted text holds, and nothing of the
//! variants that were not chosen.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use dukui_actions_protocol::Piece;
use fluent_bundle::{FluentArgs, FluentValue};
use fluent_syntax::ast::{
    Expression, InlineExpression, Pattern, PatternElement, Variant, VariantKey,
};

use super::{Catalog, Translations};

/// The marks around a variable's number in a formatted message, from the
/// area Unicode keeps for private use, which no translation holds.
const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';
/// The marks around what a function made of a variable, such as a date.
const VALUE_OPEN: &str = "\u{e002}";
const VALUE_CLOSE: &str = "\u{e003}";
/// What stands in place of [`OPEN`] before the number of a variable whose
/// value a function shows.
const GIVEN: char = '\u{e004}';
/// And of one that a select chose a variant by which no other value has.
const CHOSEN: char = '\u{e005}';

/// Whether `c` is one of these marks.
fn is_mark(c: char) -> bool {
    (OPEN..=CHOSEN).contains(&c)
}

thread_local! {
    static CURRENT: RefCell<Option<(Rc<Translations>, Arc<Catalog>)>> = const { RefCell::new(None) };
}

/// Takes the translations the windows of this thread's app read, and the
/// app's messages they were made from.
pub(crate) fn set_current(translations: Rc<Translations>, catalog: Arc<Catalog>) {
    CURRENT.set(Some((translations, catalog)));
}

/// What [`set_current`] took last, or English with no message of an app's.
pub(crate) fn current() -> (Rc<Translations>, Arc<Catalog>) {
    CURRENT
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| (Rc::new(Translations::english()), Arc::new(Catalog::new())))
}

/// The raw value of a variable, which a select chooses on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Raw {
    Text(String),
    Integer(i64),
    Number(f64),
}

/// A variable of a message.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Var {
    pub(crate) name: String,
    pub(crate) raw: Raw,
    /// What a person reads where the message places the variable.
    pub(crate) shown: String,
}

/// A message cut into pieces.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Pieced {
    pub(crate) pieces: Vec<Piece>,
    /// The variables whose values the text shows.
    pub(crate) placed: BTreeSet<String>,
    /// The variables whose raw values the text says by the variant a select
    /// chose, which it chooses for no other value.
    pub(crate) chosen: BTreeSet<String>,
}

impl Pieced {
    /// The whole text.
    pub(crate) fn text(&self) -> String {
        self.pieces
            .iter()
            .map(|piece| match piece {
                Piece::Words(words) => words.as_str(),
                Piece::Name(name) => name.as_str(),
            })
            .collect()
    }
}

/// `text` without the marks Fluent puts around each value, which would not
/// pair up across the pieces it is cut into.
pub(crate) fn without_isolates(text: &str) -> String {
    text.chars().filter(|c| !is_isolate(*c)).collect()
}

fn is_isolate(c: char) -> bool {
    matches!(c, '\u{2068}' | '\u{2069}')
}

/// Whether `name` starts with `word`, which is in lower case, as a person
/// reads it: case does not count, and neither do the marks around a value.
pub(crate) fn starts_with(name: &str, word: &str) -> bool {
    // Most of a million names differ in their first letters, and those need
    // no table of letters as long as they are ASCII.
    let mut same = 0;
    for (name, word) in name.bytes().zip(word.bytes()) {
        if !name.is_ascii() || !word.is_ascii() {
            break;
        }
        if name.to_ascii_lowercase() != word {
            return false;
        }
        same += 1;
    }
    let (name, word) = (&name[same..], &word[same..]);
    let read = name.chars().filter(|c| !is_isolate(*c));
    let mut name = read.flat_map(char::to_lowercase);
    word.chars().all(|letter| name.next() == Some(letter))
}

impl Translations {
    /// The value of the message `id`, or its attribute `attribute`, filled
    /// with `vars`, or none when no language has it, English included.
    pub(crate) fn pieces(
        &self,
        id: &str,
        english: Option<&'static str>,
        attribute: Option<&str>,
        vars: &[Var],
    ) -> Option<Pieced> {
        let embedded = english.map(|source| self.embedded(source));
        let own = self.own.with(id);
        let candidates = self
            .bundles
            .iter()
            .map(|written| (written, false))
            .chain(embedded.as_deref().map(|written| (written, true)))
            .chain(std::iter::once((&*own, true)));
        let marked: BTreeMap<&str, Marked<'_>> = vars
            .iter()
            .enumerate()
            .map(|(index, var)| (var.name.as_str(), Marked::of(index, var)))
            .collect();
        let mut values = FluentArgs::new();
        for (index, var) in vars.iter().enumerate() {
            let raw = match &var.raw {
                // A message that this one refers to places it as it is.
                Raw::Text(text) => FluentValue::from(text.replace(is_mark, "")),
                Raw::Integer(number) => FluentValue::from(*number),
                Raw::Number(number) => FluentValue::from(*number),
            };
            values.set(var.name.clone(), raw);
            values.set(marked[var.name.as_str()].shown.clone(), format!("{OPEN}{index}{CLOSE}"));
        }
        for (written, last) in candidates {
            let bundle = &written.words;
            let Some(message) = bundle.get_message(id) else { continue };
            let pattern = match attribute {
                None => message.value(),
                Some(name) => message.get_attribute(name).map(|attribute| attribute.value()),
            };
            let Some(pattern) = pattern else { continue };
            let mut pattern: Pattern<&str> = pattern.clone();
            Marks { marked: &marked }.pattern(&mut pattern);
            let mut errors = Vec::new();
            let words = crate::format::written_in(&written.shown_in, || {
                bundle.format_pattern(&pattern, Some(&values), &mut errors).into_owned()
            });
            if errors.is_empty() || last {
                return Some(cut(&words, vars));
            }
        }
        None
    }
}

/// `words` cut at the markers of `vars`.
fn cut(words: &str, vars: &[Var]) -> Pieced {
    let mut pieced = Pieced::default();
    let push = |pieced: &mut Pieced, text: &str| {
        let text = super::marked::plain(without_isolates(text));
        if !text.is_empty() {
            pieced.pieces.push(Piece::Words(text));
        }
    };
    let mut rest = words;
    while let Some(at) = rest.find(is_mark) {
        let (before, marked) = rest.split_at(at);
        push(&mut pieced, before);
        if let Some(marked) = marked.strip_prefix(VALUE_OPEN) {
            let (value, after) = marked.split_once(VALUE_CLOSE).unwrap_or((marked, ""));
            pieced.pieces.push(Piece::Name(without_isolates(value)));
            rest = after;
            continue;
        }
        let mark = marked.chars().next().unwrap_or(OPEN);
        let marked = &marked[mark.len_utf8()..];
        let Some((number, after)) = marked.split_once(CLOSE) else {
            rest = marked;
            break;
        };
        if let Some(var) = number.parse::<usize>().ok().and_then(|index| vars.get(index)) {
            if mark == CHOSEN {
                pieced.chosen.insert(var.name.clone());
            } else {
                pieced.placed.insert(var.name.clone());
            }
            if mark == OPEN {
                pieced.pieces.push(Piece::Name(var.shown.clone()));
            }
        }
        rest = after;
    }
    push(&mut pieced, rest);
    pieced
}

/// What a variable is to a copied pattern.
struct Marked<'v> {
    raw: &'v Raw,
    /// The name a placeable has it by.
    shown: String,
    /// The text that says that a function shows its value.
    given: String,
    /// The text that says that a variant stands for its value.
    chosen: String,
}

impl Marked<'_> {
    fn of(index: usize, var: &Var) -> Marked<'_> {
        Marked {
            raw: &var.raw,
            shown: format!("{}__shown", var.name),
            given: format!("{GIVEN}{index}{CLOSE}"),
            chosen: format!("{CHOSEN}{index}{CLOSE}"),
        }
    }
}

/// Puts the marks into a pattern.
struct Marks<'m, 'n> {
    marked: &'n BTreeMap<&'m str, Marked<'m>>,
}

impl<'n> Marks<'_, 'n> {
    fn pattern(&self, pattern: &mut Pattern<&'n str>) {
        let elements = std::mem::take(&mut pattern.elements);
        for mut element in elements {
            let mut given = Vec::new();
            if let PatternElement::Placeable { expression } = &mut element {
                self.given_in(expression, &mut given);
                self.expression(expression);
            }
            let is_value = !given.is_empty();
            let texts = given.into_iter().chain(is_value.then_some(VALUE_OPEN));
            pattern.elements.extend(texts.map(|value| PatternElement::TextElement { value }));
            pattern.elements.push(element);
            if is_value {
                pattern.elements.push(PatternElement::TextElement { value: VALUE_CLOSE });
            }
        }
    }

    /// Adds the marks of the variables that a function in `expression` is
    /// given. Each variant of a select has its own.
    fn given_in(&self, expression: &Expression<&'n str>, given: &mut Vec<&'n str>) {
        match expression {
            Expression::Inline(InlineExpression::FunctionReference { id: function, arguments }) => {
                for argument in &arguments.positional {
                    // `NUMBER` shows nothing of what is no number.
                    let shows =
                        |raw: &Raw| function.name != "NUMBER" || !matches!(raw, Raw::Text(_));
                    if let InlineExpression::VariableReference { id } = argument
                        && let Some(marked) = self.marked.get(id.name)
                        && shows(marked.raw)
                    {
                        given.push(&marked.given);
                    }
                }
            }
            Expression::Inline(InlineExpression::Placeable { expression }) => {
                self.given_in(expression, given);
            }
            Expression::Inline(_) | Expression::Select { .. } => {}
        }
    }

    fn expression(&self, expression: &mut Expression<&'n str>) {
        match expression {
            Expression::Inline(InlineExpression::VariableReference { id }) => {
                if let Some(marked) = self.marked.get(id.name) {
                    id.name = &marked.shown;
                }
            }
            Expression::Inline(InlineExpression::Placeable { expression }) => {
                self.expression(expression);
            }
            Expression::Inline(_) => {}
            Expression::Select { selector, variants } => {
                let chosen = self.chosen(selector, variants);
                for (variant, chosen) in variants.iter_mut().zip(chosen) {
                    self.pattern(&mut variant.value);
                    if let Some(value) = chosen {
                        variant.value.elements.insert(0, PatternElement::TextElement { value });
                    }
                }
            }
        }
    }

    /// For each of `variants` the mark of the variable that `selector` is,
    /// if the variant stands for its value alone: by its key, or as the
    /// default beside the one for the other value of a `bool`.
    fn chosen(
        &self,
        selector: &InlineExpression<&'n str>,
        variants: &[Variant<&'n str>],
    ) -> Vec<Option<&'n str>> {
        let marked = match selector {
            InlineExpression::VariableReference { id } => self.marked.get(id.name),
            _ => None,
        };
        let Some(Marked { raw: Raw::Text(raw), chosen, .. }) = marked else {
            return vec![None; variants.len()];
        };
        let is_for = |variant: &Variant<&str>, value: &str| match &variant.key {
            VariantKey::Identifier { name } => *name == value,
            VariantKey::NumberLiteral { .. } => false,
        };
        let other = match raw.as_str() {
            "true" => Some("false"),
            "false" => Some("true"),
            _ => None,
        };
        let has_other =
            other.is_some_and(|other| variants.iter().any(|variant| is_for(variant, other)));
        variants
            .iter()
            .map(|variant| {
                let says = is_for(variant, raw) || (variant.default && has_other);
                says.then_some(chosen.as_str())
            })
            .collect()
    }
}
