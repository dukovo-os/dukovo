// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! YAML: `saphyr-parser` tells the syntax, and what it leaves to its caller
//! is here: keys twice, the plain words that older programs read as other
//! than text, and the [`Tree`] a schema is held against.
//!
//! An alias is the number of the node it names in the tree, so a file whose
//! aliases multiply (a "billion laughs") costs no more than its text. The
//! parser stops at its first mistake, so a file has at most one mistake of
//! syntax. When a file is wrongly refused or passed, start with the public
//! suite in `tests/suites.rs`; what is said of a mistake is in [`syntax`].

mod syntax;

use std::collections::HashMap;
use std::ops::Range;

use saphyr_parser::{Event, Parser, ScalarStyle, Tag};

use crate::finding::{Finding, Fix, Report};
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::{NodeId, Tree, Value};
use crate::what::{FixKind, What, excerpt};

/// What reading a YAML file gives besides its findings.
#[derive(Default)]
pub(crate) struct Read {
    /// Every document's values; [`Tree::root`] is the first document's.
    pub tree: Tree,
    pub documents: Vec<NodeId>,
    /// The quoted strings, block strings and comments, where odd spaces are
    /// text like any other.
    pub quiet: Vec<Range<usize>>,
}

/// Turns the parser's places, counted in characters, into bytes. It goes
/// from the last place asked for, and the parser's places mostly rise.
struct Places<'a> {
    text: &'a str,
    skipped: usize,
    character: usize,
    byte: usize,
}

impl Places<'_> {
    fn byte(&mut self, character: usize) -> usize {
        let bytes = self.text.as_bytes();
        let starts_character = |at: usize| bytes[at] & 0xc0 != 0x80;
        while self.character < character && self.byte < bytes.len() {
            self.byte += 1;
            while self.byte < bytes.len() && !starts_character(self.byte) {
                self.byte += 1;
            }
            self.character += 1;
        }
        while self.character > character {
            self.byte -= 1;
            while !starts_character(self.byte) {
                self.byte -= 1;
            }
            self.character -= 1;
        }
        self.skipped + self.byte
    }
}

/// A sequence or mapping that is open.
struct Open {
    node: NodeId,
    is_mapping: bool,
    anchor: usize,
    /// The key that waits for its value.
    key: Option<(String, Range<usize>)>,
    /// Each key's first place, by its value: `1` and `"1"` are two keys.
    keys: HashMap<String, Range<usize>>,
}

struct Reader<'a, 'r> {
    text: &'a str,
    lines: &'a Lines,
    report: &'r mut Report,
    read: Read,
    open: Vec<Open>,
    anchors: HashMap<usize, NodeId>,
}

pub(crate) fn check(text: &str, lines: &Lines, stop: &Stop<'_>, report: &mut Report) -> Read {
    let skipped = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let body = &text[skipped..];
    let mut places = Places { text: body, skipped, character: 0, byte: 0 };
    let mut reader = Reader {
        text,
        lines,
        report,
        read: Read::default(),
        open: Vec::new(),
        anchors: HashMap::new(),
    };
    for event in Parser::new_from_str(body) {
        match event {
            Ok((event, span)) => {
                let start = places.byte(span.start.index());
                let end = places.byte(span.end.index()).max(start);
                if stop.at(start) {
                    break;
                }
                reader.event(event, start..end);
            }
            Err(error) => {
                let at = places.byte(error.marker().index());
                reader.report.add(syntax::said(text, lines, &error, at));
                break;
            }
        }
    }
    reader.read.quiet.sort_by_key(|range| range.start);
    comments(text, &mut reader.read.quiet);
    reader.read
}

/// Adds the comments to the quoted ranges: a `#` after a space or at the
/// start of a line, outside every quoted or block string.
fn comments(text: &str, quiet: &mut Vec<Range<usize>>) {
    let bytes = text.as_bytes();
    let mut strings = quiet.iter().peekable();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        while strings.next_if(|range| range.end <= at).is_some() {}
        if let Some(range) = strings.peek()
            && range.start <= at
        {
            at = range.end;
        } else if bytes[at] == b'#' && (at == 0 || bytes[at - 1].is_ascii_whitespace()) {
            let end = text[at..].find(['\n', '\r']).map_or(text.len(), |end| at + end);
            found.push(at..end);
            at = end;
        } else {
            at += 1;
        }
    }
    quiet.append(&mut found);
    quiet.sort_by_key(|range| range.start);
}

/// The bytes of a scalar without the anchor and the tag in front of it,
/// which the parser counts to it.
fn without_properties(text: &str, span: Range<usize>) -> Range<usize> {
    let mut written = &text[span.clone()];
    while written.starts_with(['&', '!']) {
        let Some((_, rest)) = written.split_once(|c: char| c.is_ascii_whitespace()) else {
            break;
        };
        written = rest.trim_start();
    }
    span.end - written.len()..span.end
}

/// What the core schema of YAML 1.2 reads a plain scalar as.
pub(crate) fn resolve(word: &str) -> Value {
    match word {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        ".nan" | ".NaN" | ".NAN" => Value::Number(f64::NAN),
        _ => match number(word) {
            Some(number) => Value::Number(number),
            None => Value::String(word.to_string()),
        },
    }
}

fn number(word: &str) -> Option<f64> {
    if let Some(digits) = word.strip_prefix("0x") {
        return u64::from_str_radix(digits, 16).ok().map(|number| number as f64);
    }
    if let Some(digits) = word.strip_prefix("0o") {
        return u64::from_str_radix(digits, 8).ok().map(|number| number as f64);
    }
    let unsigned = word.strip_prefix(['+', '-']).unwrap_or(word);
    if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
        return Some(if word.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    // Rust also reads "inf" and "nan", which YAML holds to be words.
    let starts_well = unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    if starts_well { word.parse().ok() } else { None }
}

/// The advice on a plain value that older programs read otherwise.
pub(crate) fn old_reading(word: &str) -> Option<What> {
    let booleans = [
        "y", "Y", "yes", "Yes", "YES", "n", "N", "no", "No", "NO", "on", "On", "ON", "off", "Off",
        "OFF",
    ];
    if booleans.contains(&word) {
        return Some(What::OldBool { word: word.to_string() });
    }
    let digits = word.strip_prefix(['+', '-']).unwrap_or(word);
    let leading_zero = digits.len() > 1
        && digits.starts_with('0')
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    leading_zero.then(|| What::OldOctal { number: excerpt(word) })
}

impl Reader<'_, '_> {
    fn event(&mut self, event: Event<'_>, span: Range<usize>) {
        match event {
            Event::DocumentStart(_) => self.anchors.clear(),
            Event::Scalar(value, style, anchor, tag) => {
                let value = value.into_owned();
                let id = self.scalar(value, style, tag.as_deref(), span);
                if anchor != 0 {
                    self.anchors.insert(anchor, id);
                }
            }
            Event::SequenceStart(anchor, tag) => self.start(false, anchor, tag.as_deref(), span),
            Event::MappingStart(anchor, tag) => self.start(true, anchor, tag.as_deref(), span),
            Event::SequenceEnd | Event::MappingEnd => self.end(span),
            Event::Alias(anchor) => {
                // An alias of a mapping or sequence that is still open would
                // hold itself: what it is, is left open.
                let id = match self.anchors.get(&anchor) {
                    Some(&id) => id,
                    None => {
                        let id = self.read.tree.add(span.clone(), Value::Null);
                        self.read.tree.unknown.insert(id);
                        id
                    }
                };
                let name = excerpt(&self.text[span.clone()]);
                self.place(id, span, name);
            }
            _ => {}
        }
    }

    fn scalar(
        &mut self,
        value: String,
        style: ScalarStyle,
        tag: Option<&Tag>,
        span: Range<usize>,
    ) -> NodeId {
        let span = without_properties(self.text, span);
        if style != ScalarStyle::Plain {
            self.read.quiet.push(span.clone());
        }
        let core = tag.filter(|tag| tag.is_yaml_core_schema()).map(|tag| tag.suffix.as_str());
        let text = match core {
            Some("str") => true,
            // `!!int "5"` is a number, whatever its quotes.
            Some("int" | "float" | "bool" | "null") => false,
            _ => style != ScalarStyle::Plain,
        };
        let resolved = if text { Value::String(value.clone()) } else { resolve(&value) };
        let is_key = self.open.last().is_some_and(|open| open.is_mapping && open.key.is_none());
        if !is_key
            && style == ScalarStyle::Plain
            && tag.is_none()
            && let Some(what) = old_reading(&value)
        {
            let fix = Fix::one(FixKind::Quote, span.clone(), format!("\"{value}\""));
            self.report.add(Finding::advice(span.clone(), what).fixed_by(fix));
        }
        let canonical = match &resolved {
            Value::String(string) => format!("s{string}"),
            Value::Number(number) => format!("n{number}"),
            Value::Bool(truth) => format!("b{truth}"),
            _ => "null".to_string(),
        };
        let id = self.read.tree.add(span.clone(), resolved);
        self.tagged(id, tag);
        if is_key {
            self.key(value, canonical, span);
        } else {
            self.place(id, span, value);
        }
        id
    }

    fn key(&mut self, name: String, canonical: String, span: Range<usize>) {
        let Some(open) = self.open.last_mut() else {
            return;
        };
        match open.keys.get(&canonical) {
            Some(first) => {
                let what =
                    What::KeyTwice { name: excerpt(&name), line: self.lines.of(first.start) };
                let finding = Finding::mistake(span.clone(), what).also(first.clone());
                self.report.add(finding);
            }
            None => {
                open.keys.insert(canonical, span.clone());
            }
        }
        open.key = Some((name, span));
    }

    /// Puts the node `id` where it belongs. One in the place of a key is a
    /// key of more than one scalar, or an alias, and is shown as `name`.
    fn place(&mut self, id: NodeId, span: Range<usize>, name: String) {
        let Some(open) = self.open.last_mut() else {
            self.read.documents.push(id);
            self.read.tree.root.get_or_insert(id);
            return;
        };
        if open.is_mapping {
            match open.key.take() {
                Some(key) => self.read.tree.hold(open.node, Some(key), id),
                None => open.key = Some((name, span)),
            }
        } else {
            self.read.tree.hold(open.node, None, id);
        }
    }

    /// What a program makes of a value with a tag of its own, such as
    /// `!secret name`, only the program knows.
    fn tagged(&mut self, id: NodeId, tag: Option<&Tag>) {
        let own = |tag: &Tag| {
            let known = ["str", "int", "float", "bool", "null", "seq", "map"];
            !tag.is_yaml_core_schema() || !known.contains(&tag.suffix.as_str())
        };
        if tag.is_some_and(own) {
            self.read.tree.unknown.insert(id);
        }
    }

    fn start(&mut self, is_mapping: bool, anchor: usize, tag: Option<&Tag>, span: Range<usize>) {
        let value = if is_mapping { Value::Object(Vec::new()) } else { Value::Array(Vec::new()) };
        let node = self.read.tree.add(span, value);
        self.tagged(node, tag);
        self.open.push(Open { node, is_mapping, anchor, key: None, keys: HashMap::new() });
    }

    fn end(&mut self, span: Range<usize>) {
        let Some(open) = self.open.pop() else {
            return;
        };
        // A block collection ends where its last item does: the parser's
        // place for its end is the next thing's.
        let flow = self.text[..span.end].ends_with([']', '}']);
        let last = match &self.read.tree.nodes[open.node].value {
            Value::Array(items) => items.last().map(|&item| self.read.tree.nodes[item].range.end),
            Value::Object(members) => {
                members.last().map(|member| self.read.tree.nodes[member.value].range.end)
            }
            _ => None,
        };
        let node = &mut self.read.tree.nodes[open.node];
        let end = if flow { Some(span.end) } else { last };
        node.range.end = end.unwrap_or(node.range.end).max(node.range.start);
        if open.anchor != 0 {
            self.anchors.insert(open.anchor, open.node);
        }
        let range = node.range.clone();
        let name = excerpt(&self.text[range.clone()]);
        self.place(open.node, range, name);
    }
}
