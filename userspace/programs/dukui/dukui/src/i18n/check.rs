// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui::i18n::check()` (section 14.5 of the design): a test helper that
//! fails when a translation has a message the English file no longer has,
//! a message whose arguments differ from the English, or a broken plural.
//!
//! A translation is formatted as the program formats it: against every
//! file of its language, with the English terms where it defines none of
//! its own, so a message may place a term or another message. A select is
//! a plural when its English select's keys are all plural categories or
//! it selects on `NUMBER(..)`; one on a gender, with `*[other]` beside
//! `[masculine]`, is not.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluent_bundle::{FluentArgs, FluentValue};
use fluent_syntax::ast;
use unic_langid::LanguageIdentifier;

use super::{Bundle, bundle, terms};

/// The plural categories a select's key may name.
const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// Numbers a plural select is formatted with, to find one it cannot take.
const SAMPLES: [f64; 9] = [0.0, 1.0, 2.0, 3.0, 5.0, 11.0, 21.0, 100.0, 1.5];

/// Checks the translations of the crate that is being tested: its
/// `i18n/` folders, beside the `Cargo.toml` that `CARGO_MANIFEST_DIR`
/// names. Every problem is one line of the error, naming the file.
///
/// # Errors
///
/// The problems found, when a mark (`<b>`, `<i>`) is not closed in the words
/// that open it, two messages with one key differ, so that one
/// of them never shows, or a translation has a message or an attribute
/// the English `i18n/en-US` no longer has, uses other arguments than the
/// English does, marks no words where the English marks some, has a plural
/// select whose keys are no plural category, or cannot be formatted with a
/// number.
pub fn check() -> Result<(), Vec<String>> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).ok_or_else(|| {
        vec!["CARGO_MANIFEST_DIR is not set: run the check from a test".to_owned()]
    })?;
    check_folder(&root)
}

/// Checks the translations of the crate whose `Cargo.toml` is in `root`,
/// as [`check`] does for the crate under test.
///
/// # Errors
///
/// The problems found, as `check` gives them.
pub fn check_folder(root: &Path) -> Result<(), Vec<String>> {
    let folder = root.join("i18n");
    let english = read_language(&folder.join("en-US"))?;
    let english_terms = terms(english.files.iter().map(String::as_str));
    let mut problems = Vec::new();
    check_marks(&english, &mut problems);
    let mut languages: Vec<PathBuf> =
        std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    languages.sort();
    for path in languages {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let Some(name) = name.filter(|name| name != "en-US" && path.is_dir()) else { continue };
        let Ok(language) = name.parse::<LanguageIdentifier>() else {
            problems
                .push(format!("i18n/{name} is not a language: name the folder by its BCP 47 tag"));
            continue;
        };
        match read_language(&path) {
            Ok(translation) => {
                check_marks(&translation, &mut problems);
                let files = translation.files.iter().map(String::as_str);
                let bundle = bundle(
                    language.clone(),
                    &language,
                    std::iter::once(english_terms.as_str()).chain(files),
                );
                compare(&bundle, &english, &translation, &mut problems);
            }
            Err(more) => problems.extend(more),
        }
    }
    if problems.is_empty() { Ok(()) } else { Err(problems) }
}

/// The messages of one language, and the text of each of its files.
struct Language {
    messages: BTreeMap<String, Entry>,
    files: Vec<String>,
}

/// One message as the check reads it.
struct Entry {
    file: String,
    /// Its value and its attributes as they are written.
    source: String,
    /// The value's parts then each attribute's, by attribute name (the
    /// value under the empty name).
    parts: BTreeMap<String, Part>,
}

#[derive(Clone, Default)]
struct Part {
    variables: BTreeSet<String>,
    /// The variables `NUMBER` is given, which take a number.
    numbers: BTreeSet<String>,
    selects: Vec<Select>,
    /// A mark in its words that is not closed or not open.
    unpaired: Option<&'static str>,
    /// Whether any of its words are marked.
    marked: bool,
    /// The messages it places, each by its ID and the part named (the
    /// value under the empty name).
    placed: BTreeSet<(String, String)>,
}

#[derive(Clone)]
struct Select {
    /// The variable it selects on, alone or through `NUMBER`.
    variable: Option<String>,
    /// It selects on `NUMBER(..)`, whose keys are plural categories.
    number: bool,
    keys: Vec<Key>,
}

#[derive(Clone)]
struct Key {
    name: String,
    identifier: bool,
    default: bool,
}

impl Select {
    /// Whether the select is a plural by its selector and its own keys.
    fn plural_by_itself(&self) -> bool {
        self.number
            || self
                .keys
                .iter()
                .filter(|key| key.identifier)
                .all(|key| CATEGORIES.contains(&key.name.as_str()))
    }
}

impl Part {
    /// The part with those of the messages it places, followed through
    /// theirs: a placed message is formatted with the same arguments.
    fn through(&self, messages: &BTreeMap<String, Entry>) -> Part {
        let mut whole = self.clone();
        let mut seen = BTreeSet::new();
        let mut next: Vec<&(String, String)> = self.placed.iter().collect();
        while let Some(reference) = next.pop() {
            let (id, attribute) = reference;
            if !seen.insert(reference) {
                continue;
            }
            let Some(placed) = messages.get(id).and_then(|entry| entry.parts.get(attribute)) else {
                continue;
            };
            whole.variables.extend(placed.variables.iter().cloned());
            whole.numbers.extend(placed.numbers.iter().cloned());
            whole.selects.extend(placed.selects.iter().cloned());
            whole.marked |= placed.marked;
            next.extend(&placed.placed);
        }
        whole
    }
}

/// Every message of `folder`'s `.ftl` files, by ID, and the files' text.
fn read_language(folder: &Path) -> Result<Language, Vec<String>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|_| vec![format!("{} is missing", folder.display())])?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "ftl"))
        .collect();
    paths.sort();
    let mut problems = Vec::new();
    let mut messages: BTreeMap<String, Entry> = BTreeMap::new();
    let mut files: Vec<String> = Vec::new();
    for path in paths {
        let label = display(&path);
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) => {
                problems.push(format!("{label} could not be read: {error}"));
                continue;
            }
        };
        match fluent_syntax::parser::parse(source.as_str()) {
            Ok(resource) => {
                for entry in resource.body {
                    let ast::Entry::Message(message) = entry else { continue };
                    let (id, entry) = (message.id.name.to_owned(), entry_of(&label, &message));
                    if let Some(first) = messages.get(&id).filter(|it| it.source != entry.source) {
                        problems.push(format!(
                            "{label}{} has another `{id}` than {}: only one of them shows, so \
                             give the other a key of its own",
                            lines_of(&source, &id),
                            first.file
                        ));
                    }
                    messages.insert(id, entry);
                }
            }
            Err((_, errors)) => {
                for error in errors {
                    problems.push(format!("{label} is not valid Fluent: {error}"));
                }
                continue;
            }
        }
        files.push(source);
    }
    if problems.is_empty() { Ok(Language { messages, files }) } else { Err(problems) }
}

/// The lines of `source` that a message `id` begins on, as `, line 3 and 9`.
fn lines_of(source: &str, id: &str) -> String {
    let begins =
        |line: &str| line.strip_prefix(id).is_some_and(|rest| rest.trim_start().starts_with('='));
    let found = source.lines().zip(1..).filter(|(line, _)| begins(line));
    let numbers: Vec<String> = found.map(|(_, number): (_, usize)| number.to_string()).collect();
    format!(", line {},", numbers.join(" and "))
}

/// A file as its last two path parts, `fr/main.ftl`, as problems name it.
fn display(path: &Path) -> String {
    let parts: Vec<_> = path.components().rev().take(2).collect();
    let mut name = PathBuf::new();
    for part in parts.into_iter().rev() {
        name.push(part);
    }
    name.display().to_string()
}

fn entry_of(file: &str, message: &ast::Message<&str>) -> Entry {
    let mut parts = BTreeMap::new();
    if let Some(pattern) = &message.value {
        parts.insert(String::new(), part_of(pattern));
    }
    for attribute in &message.attributes {
        parts.insert(attribute.id.name.to_owned(), part_of(&attribute.value));
    }
    let entry = ast::Entry::Message(ast::Message { comment: None, ..message.clone() });
    let source = fluent_syntax::serializer::serialize(&ast::Resource { body: vec![entry] });
    Entry { file: file.to_owned(), source, parts }
}

fn part_of(pattern: &ast::Pattern<&str>) -> Part {
    let mut part = Part {
        unpaired: super::marked::unpaired(pattern),
        marked: super::marked::is_marked(pattern),
        ..Part::default()
    };
    walk_pattern(pattern, &mut part);
    part
}

fn walk_pattern(pattern: &ast::Pattern<&str>, part: &mut Part) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            walk_expression(expression, part);
        }
    }
}

fn walk_expression(expression: &ast::Expression<&str>, part: &mut Part) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            walk_inline(selector, part);
            let (variable, number) = match selector {
                ast::InlineExpression::VariableReference { id } => {
                    (Some(id.name.to_owned()), false)
                }
                ast::InlineExpression::FunctionReference { id, arguments }
                    if id.name == "NUMBER" =>
                {
                    (arguments.positional.first().and_then(variable_of), true)
                }
                _ => (None, false),
            };
            let keys = variants
                .iter()
                .map(|variant| match &variant.key {
                    ast::VariantKey::Identifier { name } => {
                        Key { name: (*name).to_owned(), identifier: true, default: variant.default }
                    }
                    ast::VariantKey::NumberLiteral { value } => Key {
                        name: (*value).to_owned(),
                        identifier: false,
                        default: variant.default,
                    },
                })
                .collect();
            part.selects.push(Select { variable, number, keys });
            for variant in variants {
                walk_pattern(&variant.value, part);
            }
        }
        ast::Expression::Inline(inline) => walk_inline(inline, part),
    }
}

fn walk_inline(inline: &ast::InlineExpression<&str>, part: &mut Part) {
    match inline {
        ast::InlineExpression::VariableReference { id } => {
            part.variables.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { id, arguments } => {
            if id.name == "NUMBER" {
                part.numbers.extend(arguments.positional.iter().filter_map(variable_of));
            }
            walk_arguments(arguments, part);
        }
        ast::InlineExpression::TermReference { arguments: Some(arguments), .. } => {
            walk_arguments(arguments, part);
        }
        ast::InlineExpression::MessageReference { id, attribute } => {
            let attribute = attribute.as_ref().map_or("", |attribute| attribute.name);
            part.placed.insert((id.name.to_owned(), attribute.to_owned()));
        }
        ast::InlineExpression::Placeable { expression } => walk_expression(expression, part),
        _ => {}
    }
}

fn walk_arguments(arguments: &ast::CallArguments<&str>, part: &mut Part) {
    for argument in &arguments.positional {
        walk_inline(argument, part);
    }
    for named in &arguments.named {
        walk_inline(&named.value, part);
    }
}

fn variable_of(inline: &ast::InlineExpression<&str>) -> Option<String> {
    match inline {
        ast::InlineExpression::VariableReference { id } => Some(id.name.to_owned()),
        _ => None,
    }
}

/// The marks of `language` that are not closed, or that close nothing.
fn check_marks(language: &Language, problems: &mut Vec<String>) {
    for (id, entry) in &language.messages {
        for (attribute, part) in &entry.parts {
            let Some(mark) = part.unpaired else { continue };
            let dot = if attribute.is_empty() { "" } else { "." };
            problems.push(format!(
                "{}: `{id}{dot}{attribute}` has a `{mark}` without its other half: words that \
                 are marked end where they begin, in the same variant of a select",
                entry.file
            ));
        }
    }
}

/// Compares each message of `translation`, formatted from `bundle`, with
/// its English.
fn compare(
    bundle: &Bundle,
    english: &Language,
    translation: &Language,
    problems: &mut Vec<String>,
) {
    for (id, entry) in &translation.messages {
        let at = &entry.file;
        let Some(original) = english.messages.get(id) else {
            problems.push(format!("{at}: `{id}` is not in the English messages any more"));
            continue;
        };
        for (attribute, part) in &entry.parts {
            let shown = if attribute.is_empty() {
                format!("`{id}`")
            } else {
                format!("`{id}.{attribute}`")
            };
            let Some(first) = original.parts.get(attribute) else {
                problems.push(format!("{at}: {shown} is not in the English messages any more"));
                continue;
            };
            let whole = part.through(&translation.messages);
            let whole_first = first.through(&english.messages);
            if whole.variables != whole_first.variables {
                problems.push(format!(
                    "{at}: {shown} uses {} where the English uses {}",
                    list(&whole.variables),
                    list(&whole_first.variables)
                ));
            }
            // Another language may stress its words where English makes them
            // strong, or fewer of them.
            if whole_first.marked && !whole.marked {
                problems.push(format!(
                    "{at}: {shown} marks none of its words with `<b>` or `<i>`, and the \
                     English does"
                ));
            }
            for select in &part.selects {
                check_select(at, &shown, select, first, problems);
            }
            let Some(message) = bundle.get_message(id) else { continue };
            let pattern = if attribute.is_empty() {
                message.value()
            } else {
                message.get_attribute(attribute).map(|attribute| attribute.value())
            };
            if let Some(problem) =
                pattern.and_then(|pattern| format_problem(bundle, pattern, &whole, &whole_first))
            {
                problems.push(format!("{at}: {shown} cannot be formatted with {problem}"));
            }
        }
    }
}

fn list(variables: &BTreeSet<String>) -> String {
    if variables.is_empty() {
        "no arguments".to_owned()
    } else {
        variables.iter().map(|name| format!("${name}")).collect::<Vec<_>>().join(", ")
    }
}

/// A plural select must name real plural categories, and end in the
/// default `other`. A select is a plural when it selects on `NUMBER(..)`,
/// when the English selects on the same variable with plural categories
/// alone, or, where the English does not select on it, when its own keys
/// are plural categories alone.
fn check_select(
    at: &str,
    shown: &str,
    select: &Select,
    english: &Part,
    problems: &mut Vec<String>,
) {
    let originals: Vec<&Select> = english
        .selects
        .iter()
        .filter(|original| original.variable.is_some() && original.variable == select.variable)
        .collect();
    let plural = select.number
        || if originals.is_empty() {
            select.plural_by_itself()
        } else {
            originals.iter().any(|original| original.plural_by_itself())
        };
    if !plural {
        return;
    }
    for key in select.keys.iter().filter(|key| key.identifier) {
        if !CATEGORIES.contains(&key.name.as_str()) {
            problems.push(format!(
                "{at}: {shown} selects on `[{}]`, which is no plural category (zero, one, two, \
                 few, many, other)",
                key.name
            ));
        }
    }
    let default_is_other = select.keys.iter().any(|key| key.default && key.name == "other");
    if !default_is_other {
        problems.push(format!("{at}: {shown}'s plural needs `*[other]` as its default"));
    }
}

/// The first failure to format `pattern`, a part of a translation, with
/// the number it was formatted with: a broken plural or a broken
/// placeable. Each variable that a plural selects on or `NUMBER` takes is
/// given sample numbers, and the rest a word; `whole` is the part and
/// `english` the English it translates, both followed through the
/// messages they place.
fn format_problem(
    bundle: &Bundle,
    pattern: &ast::Pattern<&str>,
    whole: &Part,
    english: &Part,
) -> Option<String> {
    let plural = whole
        .selects
        .iter()
        .chain(&english.selects)
        .filter(|select| select.plural_by_itself())
        .filter_map(|select| select.variable.as_ref());
    let numbers: BTreeSet<&String> =
        whole.numbers.iter().chain(&english.numbers).chain(plural).collect();
    let samples: &[f64] = if numbers.is_empty() { &[0.0] } else { &SAMPLES };
    for sample in samples {
        let mut args = FluentArgs::new();
        for variable in whole.variables.iter().chain(&english.variables) {
            let value = if numbers.contains(variable) {
                FluentValue::from(*sample)
            } else {
                FluentValue::from("sample")
            };
            args.set(variable.clone(), value);
        }
        let mut errors = Vec::new();
        // Only the errors tell; the words formatted are not needed.
        let _ = bundle.format_pattern(pattern, Some(&args), &mut errors);
        if let Some(error) = errors.first() {
            return Some(format!("{sample}: {error}"));
        }
    }
    None
}
