// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the parser's events to values, and the rules of TOML that are about
//! what was defined before: a key once, a table once, and nothing added to
//! what was written whole.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use toml_datetime::Datetime;
use toml_parser::decoder::ScalarKind;
use toml_parser::parser::{Event, EventKind};
use toml_parser::{ParseError, Source};

use super::Read;
use crate::finding::{Finding, Report};
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::{NodeId, Value};
use crate::what::{What, excerpt};

/// How a table or a list of tables came to be, which says what may be added
/// to it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    /// Named on the way to a table's header: a header may still define it.
    Passed,
    /// By a dotted key: more dotted keys add to it, a header does not.
    Dotted,
    /// By its own `[header]`.
    Header,
    /// A list built by `[[headers]]`.
    List,
}

#[derive(Clone)]
struct Key {
    name: String,
    range: Range<usize>,
}

struct Reader<'a, 'r> {
    source: Source<'a>,
    lines: &'a Lines,
    report: &'r mut Report,
    read: Read,
    /// The tables that may still grow. An inline table and an array written
    /// as a value are not in it: nothing is added to them from outside.
    made: HashMap<NodeId, Made>,
    /// Each table's keys, to the number of the member.
    keys: HashMap<(NodeId, String), usize>,
    /// The table that key lines add to; none after a header that was
    /// refused, whose keys say nothing further.
    table: Option<NodeId>,
    /// The arrays and inline tables that are open.
    open: Vec<Option<NodeId>>,
    /// The keys read and not yet given a value.
    path: Vec<Key>,
    /// The dotted keys of each open inline table may add to its own tables.
    inline_dotted: HashMap<NodeId, ()>,
}

pub(super) fn read(
    source: Source<'_>,
    events: &[Event],
    lines: &Lines,
    stop: &Stop<'_>,
    errors: &mut Vec<ParseError>,
    report: &mut Report,
) -> Read {
    let mut read = Read::default();
    let root = read.tree.add(0..source.input().len(), Value::Object(Vec::new()));
    read.tree.root = Some(root);
    let mut reader = Reader {
        source,
        lines,
        report,
        read,
        made: HashMap::from([(root, Made::Header)]),
        keys: HashMap::new(),
        table: Some(root),
        open: Vec::new(),
        path: Vec::new(),
        inline_dotted: HashMap::new(),
    };
    let bad_lines: std::collections::HashSet<usize> = errors
        .iter()
        .filter_map(|error| error.unexpected().or_else(|| error.context()))
        .map(|span| lines.of(span.start()))
        .collect();
    let mut header = None;
    stop.rewind();
    for &event in events {
        let span = event.span().start()..event.span().end();
        if stop.at(span.start) {
            break;
        }
        match event.kind() {
            EventKind::StdTableOpen | EventKind::ArrayTableOpen => {
                reader.path.clear();
                reader.open.clear();
                header = Some(event.kind() == EventKind::ArrayTableOpen);
            }
            EventKind::StdTableClose | EventKind::ArrayTableClose => {
                if let Some(list) = header.take() {
                    reader.header(list, bad_lines.contains(&lines.of(span.start)));
                }
            }
            EventKind::SimpleKey => reader.key(event, errors),
            EventKind::Scalar => {
                let quiet = bad_lines.contains(&lines.of(span.start));
                reader.scalar(event, quiet, errors);
            }
            EventKind::ArrayOpen => {
                let quiet = bad_lines.contains(&lines.of(span.start));
                let node = reader.value(span, Value::Array(Vec::new()), quiet);
                reader.open.push(node);
            }
            EventKind::InlineTableOpen => {
                let quiet = bad_lines.contains(&lines.of(span.start));
                let node = reader.value(span, Value::Object(Vec::new()), quiet);
                reader.open.push(node);
            }
            EventKind::ArrayClose | EventKind::InlineTableClose => {
                if let Some(Some(node)) = reader.open.pop() {
                    reader.read.tree.nodes[node].range.end = span.end;
                }
            }
            EventKind::Comment => reader.read.quiet.push(span),
            EventKind::Newline if reader.open.is_empty() => reader.path.clear(),
            // A header that was never closed still ends with its line.
            EventKind::Newline => {}
            _ => {}
        }
        if event.kind() == EventKind::Newline {
            header = None;
        }
    }
    reader.read
}

impl<'a> Reader<'a, '_> {
    fn key(&mut self, event: Event, errors: &mut Vec<ParseError>) {
        let span = event.span().start()..event.span().end();
        let Some(raw) = self.source.get(event) else {
            return;
        };
        // Where a key is missing the parser gives an empty one, which the
        // decoding refuses.
        let mut name = Cow::Borrowed("");
        raw.decode_key(&mut name, errors);
        if event.encoding().is_some() {
            self.read.quiet.push(span.clone());
        }
        self.path.push(Key { name: name.into_owned(), range: span });
    }

    fn scalar(&mut self, event: Event, quiet: bool, errors: &mut Vec<ParseError>) {
        let span = event.span().start()..event.span().end();
        let Some(raw) = self.source.get(event) else {
            return;
        };
        let mut decoded = Cow::Borrowed("");
        let before = errors.len();
        let kind = raw.decode_scalar(&mut decoded, errors);
        let sound = errors.len() == before && !quiet;
        let written = &self.source.input()[span.clone()];
        let value = match kind {
            ScalarKind::String => {
                // Words with no quotes read as a string too, one in error.
                if event.encoding().is_some() {
                    self.read.quiet.push(span.clone());
                }
                Value::String(decoded.into_owned())
            }
            ScalarKind::Boolean(truth) => Value::Bool(truth),
            ScalarKind::DateTime => {
                if sound && decoded.parse::<Datetime>().is_err() {
                    let date = excerpt(written);
                    self.report.add(Finding::mistake(span.clone(), What::BadDate { date }));
                }
                Value::Date
            }
            ScalarKind::Float => Value::Number(decoded.parse().unwrap_or(0.0)),
            ScalarKind::Integer(radix) => match i64::from_str_radix(&decoded, radix.value()) {
                Ok(number) => Value::Number(number as f64),
                Err(_) => {
                    if sound {
                        let number = excerpt(written);
                        let what = What::NumberTooLarge { number };
                        self.report.add(Finding::mistake(span.clone(), what));
                    }
                    Value::Number(0.0)
                }
            },
        };
        self.value(span, value, quiet);
    }

    /// Puts a value where the keys before it and the open arrays and tables
    /// say, and gives its node. None where it cannot go.
    fn value(&mut self, span: Range<usize>, value: Value, quiet: bool) -> Option<NodeId> {
        let path = std::mem::take(&mut self.path);
        let parent = match self.open.last() {
            Some(&open) => open?,
            None => self.table?,
        };
        if matches!(self.read.tree.nodes[parent].value, Value::Array(_)) {
            let id = self.read.tree.add(span, value);
            self.read.tree.hold(parent, None, id);
            return Some(id);
        }
        let (last, way) = path.split_last()?;
        let mut table = parent;
        for key in way {
            table = self.dotted(table, key, quiet)?;
        }
        if let Some(&member) = self.keys.get(&(table, last.name.clone())) {
            if !quiet {
                let first = self.read.tree.members(table)[member].key_range.clone();
                let what =
                    What::KeyTwice { name: excerpt(&last.name), line: self.lines.of(first.start) };
                self.report.add(Finding::mistake(last.range.clone(), what).also(first));
            }
            return None;
        }
        Some(self.insert(table, last, span, value))
    }

    fn insert(&mut self, table: NodeId, key: &Key, span: Range<usize>, value: Value) -> NodeId {
        let id = self.read.tree.add(span, value);
        let member = self.read.tree.members(table).len();
        self.keys.insert((table, key.name.clone()), member);
        self.read.tree.hold(table, Some((key.name.clone(), key.range.clone())), id);
        id
    }

    fn table_twice(&mut self, table: NodeId, key: &Key, quiet: bool) {
        if quiet {
            return;
        }
        let Some(&member) = self.keys.get(&(table, key.name.clone())) else {
            return;
        };
        let first = self.read.tree.members(table)[member].key_range.clone();
        let what = What::TableTwice { name: excerpt(&key.name), line: self.lines.of(first.start) };
        self.report.add(Finding::mistake(key.range.clone(), what).also(first));
    }

    fn child(&self, table: NodeId, key: &Key) -> Option<NodeId> {
        let &member = self.keys.get(&(table, key.name.clone()))?;
        Some(self.read.tree.members(table)[member].value)
    }

    /// Steps into the table `key` of a dotted key, making it if need be.
    fn dotted(&mut self, table: NodeId, key: &Key, quiet: bool) -> Option<NodeId> {
        let Some(child) = self.child(table, key) else {
            let id = self.insert(table, key, key.range.clone(), Value::Object(Vec::new()));
            // Within an inline table only that table's own keys add to it.
            if self.open.is_empty() {
                self.made.insert(id, Made::Dotted);
            } else {
                self.inline_dotted.insert(id, ());
            }
            return Some(id);
        };
        let grows = if self.open.is_empty() {
            matches!(self.made.get(&child), Some(Made::Dotted | Made::Passed))
        } else {
            self.inline_dotted.contains_key(&child)
        };
        if !grows {
            self.table_twice(table, key, quiet);
            return None;
        }
        if self.open.is_empty() {
            self.made.insert(child, Made::Dotted);
        }
        Some(child)
    }

    /// A header's keys are all read: finds or makes its table.
    fn header(&mut self, list: bool, quiet: bool) {
        let path = std::mem::take(&mut self.path);
        self.table = self.define(&path, list, quiet);
    }

    fn define(&mut self, path: &[Key], list: bool, quiet: bool) -> Option<NodeId> {
        let (last, way) = path.split_last()?;
        let mut table = self.read.tree.root?;
        for key in way {
            table = match self.child(table, key) {
                None => {
                    let value = Value::Object(Vec::new());
                    let id = self.insert(table, key, key.range.clone(), value);
                    self.made.insert(id, Made::Passed);
                    id
                }
                Some(child) => match self.made.get(&child) {
                    Some(Made::List) => match &self.read.tree.nodes[child].value {
                        Value::Array(items) => *items.last()?,
                        _ => return None,
                    },
                    Some(_) => child,
                    None => {
                        self.table_twice(table, key, quiet);
                        return None;
                    }
                },
            };
        }
        let child = self.child(table, last);
        let made = child.and_then(|child| self.made.get(&child).copied());
        match (child, made, list) {
            (None, _, false) => {
                let id = self.insert(table, last, last.range.clone(), Value::Object(Vec::new()));
                self.made.insert(id, Made::Header);
                Some(id)
            }
            (Some(child), Some(Made::Passed), false) => {
                self.made.insert(child, Made::Header);
                Some(child)
            }
            (None, _, true) => {
                let array = self.insert(table, last, last.range.clone(), Value::Array(Vec::new()));
                self.made.insert(array, Made::List);
                Some(self.item(array, last))
            }
            (Some(array), Some(Made::List), true) => Some(self.item(array, last)),
            _ => {
                self.table_twice(table, last, quiet);
                None
            }
        }
    }

    /// A further table of the list `array`.
    fn item(&mut self, array: NodeId, key: &Key) -> NodeId {
        let id = self.read.tree.add(key.range.clone(), Value::Object(Vec::new()));
        self.read.tree.hold(array, None, id);
        self.made.insert(id, Made::Header);
        id
    }
}
