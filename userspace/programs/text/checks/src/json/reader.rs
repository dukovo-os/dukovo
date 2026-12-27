// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Putting JSON's tokens together, and going on after a mistake.
//!
//! The reader knows what it expects next ([`Expect`]). Where something else
//! comes, it says one thing and reads on as if the text were mended in the
//! likeliest way: a missing comma or colon is taken as there, a stray closer
//! closes what is open, and what fits nowhere is passed over up to the next
//! comma or closer of the same level. A semicolon for a comma and an equals
//! sign for a colon are read as what they were meant to be. A string or
//! comment that never closes swallows what follows it, and a character that
//! fits nowhere hides what was meant, so the complaint that would come of
//! either is left out ([`Reader::forgive`]).

use std::collections::HashMap;
use std::ops::Range;

use super::Flavor;
use super::lex::{self, Flaw, Lexer, Sort, Token};
use crate::finding::{EDITS_MAX, Finding, Fix, Report, Severity};
use crate::lines::Lines;
use crate::stop::Stop;
use crate::tree::{NodeId, Tree, Value};
use crate::what::{FixKind, What, code_of, excerpt};

/// What one reading of a file keeps at hand.
pub(super) struct Context<'a> {
    pub text: &'a str,
    pub lines: &'a Lines,
    pub flavor: Flavor,
    pub stop: &'a Stop<'a>,
}

/// What may come next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// The file's one value.
    Top,
    /// A value, after a colon or after a comma in an array.
    Value,
    /// A value or the end of an array just opened.
    FirstValue,
    /// A key, after a comma in an object.
    Key,
    /// A key or the end of an object just opened.
    FirstKey,
    Colon,
    /// A comma or the closer of what is open.
    Comma,
    /// Nothing: the value is read.
    End,
}

/// An object or array that is open.
struct Open {
    is_object: bool,
    /// Where its bracket or brace is.
    at: usize,
    /// Its node, when a tree is built.
    node: NodeId,
    /// Where each key was first used.
    keys: HashMap<String, usize>,
    /// The key whose value is awaited.
    key: Option<(String, Range<usize>)>,
}

impl Open {
    fn closer(&self) -> char {
        if self.is_object { '}' } else { ']' }
    }
}

struct Reader<'a, 'r> {
    context: &'a Context<'a>,
    report: &'r mut Report,
    tree: Tree,
    build: bool,
    stack: Vec<Open>,
    expect: Expect,
    /// The bytes of the last token that was taken, after which a missing
    /// comma or value belongs.
    last: Range<usize>,
    /// The comma that was read last, while nothing has followed it.
    comma: Range<usize>,
    /// The last token was never closed or fits nowhere, so what follows may
    /// be its doing.
    forgive: bool,
    /// How many brackets deep the reader is in what it passes over.
    skipping: Option<usize>,
    /// Only the first of the tokens after the value is spoken of.
    said_extra: bool,
    /// Where the first comment is, and the edits that take every one out, as
    /// many as a fix may make and one more.
    comments: Vec<(Range<usize>, String)>,
}

/// Reads the bytes `range` of the text as one value.
pub(super) fn read(
    context: &Context<'_>,
    range: Range<usize>,
    build: bool,
    report: &mut Report,
) -> Tree {
    let mut reader = Reader {
        context,
        report,
        tree: Tree::default(),
        build,
        stack: Vec::new(),
        expect: Expect::Top,
        last: range.start..range.start,
        comma: 0..0,
        forgive: false,
        skipping: None,
        said_extra: false,
        comments: Vec::new(),
    };
    for token in Lexer::new(context.text, range.clone()) {
        if context.stop.at(token.range.start) {
            return reader.tree;
        }
        reader.take(&token);
    }
    reader.end(range);
    reader.tree
}

impl Reader<'_, '_> {
    fn words(&self, range: &Range<usize>) -> String {
        excerpt(&self.context.text[range.clone()])
    }

    /// The item before the next one, as a sentence names it: a key with its
    /// value, from the start of its line.
    fn item_before(&self) -> String {
        // No further back than a sentence shows: a whole file may be one
        // line.
        let line = self.context.lines.start_of(self.last.start);
        let near = self.context.text.floor_char_boundary(self.last.end.saturating_sub(100));
        let text = self.context.text[line.max(near)..self.last.end].trim_start();
        let text = text.trim_start_matches(['{', '[', ',']).trim_start();
        if text.chars().count() > 30 { self.words(&self.last) } else { excerpt(text) }
    }

    fn mistake(&mut self, range: Range<usize>, what: What) {
        self.report.add(Finding::mistake(range, what));
    }

    /// Says a mistake that follows from how the tokens lie, unless the one
    /// before swallowed what was meant.
    fn complain(&mut self, finding: Finding) {
        if !self.forgive {
            self.report.add(finding);
        }
    }

    fn flaws(&mut self, token: &Token) {
        for flaw in &token.flaws {
            let range = token.range.clone();
            match flaw {
                Flaw::CurlyQuotes => self.quotes(token, What::CurlyQuotes),
                Flaw::Hash if self.context.flavor == Flavor::Comments => {
                    let sign = range.start..range.start + 1;
                    let what = What::CommentSign { sign: "//".into(), found: "#".into() };
                    let fix = FixKind::Replace { with: "//".into() };
                    let fix = Fix::one(fix, sign.clone(), "//");
                    self.report.add(Finding::mistake(sign, what).fixed_by(fix));
                }
                Flaw::Hash => {}
                Flaw::NotClosed => {
                    let finding = if token.sort == Sort::String {
                        let quote = &self.context.text[range.start..=range.start];
                        let written = self.context.text[range.clone()].trim_end();
                        // What ends in a comma or a closer may have meant
                        // the quote to come before it: that is not sure.
                        let sure = !written.ends_with([',', '}', ']']);
                        let end = range.start + written.len();
                        let fix = Fix::one(FixKind::AddQuote, end..end, quote);
                        let finding = Finding::mistake(range, What::StringNotClosed);
                        if sure { finding.fixed_by(fix) } else { finding }
                    } else {
                        Finding::mistake(range, What::CommentNotClosed)
                    };
                    self.report.add(finding);
                }
                Flaw::Escape(at) => {
                    let escape = self.words(at);
                    self.mistake(at.clone(), What::BadEscape { escape });
                }
                &Flaw::Control(at) => {
                    let found = self.context.text[at..].chars().next().unwrap_or('\0');
                    let escape = match found {
                        '\t' => "\\t".to_string(),
                        _ => format!("\\u{:04x}", u32::from(found)),
                    };
                    let what = What::ControlInString { code: code_of(found) };
                    let fix = Fix::one(FixKind::Escape, at..at + 1, escape);
                    self.report.add(Finding::mistake(at..at + 1, what).fixed_by(fix));
                }
                Flaw::OddSpace(run) => {
                    let found = self.context.text[run.clone()].chars().next().unwrap_or('\0');
                    let range = run.clone();
                    let what = What::OddSpace { code: code_of(found) };
                    let fix = Fix::one(FixKind::PlainSpace, range.clone(), " ");
                    self.report.add(Finding::mistake(range, what).fixed_by(fix));
                }
            }
        }
        if token.sort == Sort::String && self.context.text[token.range.clone()].starts_with('\'') {
            self.quotes(token, What::SingleQuotes);
        }
    }

    /// Reports the string `token`, whose quotes are not JSON's.
    fn quotes(&mut self, token: &Token, what: What) {
        let mut finding = Finding::mistake(token.range.clone(), what);
        if !token.flaws.contains(&Flaw::NotClosed) {
            let quoted = quote(&lex::decode(&self.context.text[token.range.clone()]));
            let fix = Fix::one(FixKind::DoubleQuotes, token.range.clone(), quoted);
            finding = finding.fixed_by(fix);
        }
        self.report.add(finding);
    }

    fn comment(&mut self, token: &Token) {
        // A comment left open is said once, as that.
        let open = token.flaws.contains(&Flaw::NotClosed);
        if token.range.is_empty() || open || self.context.flavor == Flavor::Comments {
            return;
        }
        if self.comments.len() > EDITS_MAX {
            return;
        }
        // Without the comment in `1/**/2` the two numbers would be one.
        let text = self.context.text;
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '+' | '-' | '.');
        let parts =
            text[..token.range.start].ends_with(word) && text[token.range.end..].starts_with(word);
        self.comments.push((token.range.clone(), if parts { " " } else { "" }.to_string()));
    }

    fn take(&mut self, token: &Token) {
        self.flaws(token);
        if matches!(token.sort, Sort::LineComment | Sort::BlockComment) {
            self.comment(token);
            self.forgive |= token.flaws.contains(&Flaw::NotClosed);
            return;
        }
        let swallows = token.flaws.contains(&Flaw::NotClosed);
        if self.skip(token) {
            self.forgive = swallows;
            return;
        }
        let meant = self.meant(token);
        self.place(token, meant);
        if meant != token.sort {
            // It has been spoken of, so it is not also a comma too many.
            self.comma = 0..0;
        }
        self.forgive = swallows || meant == Sort::Junk;
        // A comma or colon is missing after what makes sense, not after a
        // character that makes none.
        if meant != Sort::Junk {
            self.last = token.range.clone();
        }
    }

    /// Passes over `token` if it is part of what fits nowhere.
    fn skip(&mut self, token: &Token) -> bool {
        let Some(depth) = self.skipping else {
            return false;
        };
        match token.sort {
            Sort::OpenObject | Sort::OpenArray => self.skipping = Some(depth + 1),
            Sort::CloseObject | Sort::CloseArray if depth > 0 => self.skipping = Some(depth - 1),
            Sort::CloseObject | Sort::CloseArray | Sort::Comma if depth == 0 => {
                self.skipping = None;
                return false;
            }
            _ => {}
        }
        self.last = token.range.clone();
        true
    }

    /// Reports `token` as fitting nowhere and passes over what belongs to
    /// it.
    fn stray(&mut self, token: &Token) {
        let found = self.words(&token.range);
        self.complain(Finding::mistake(token.range.clone(), What::Unexpected { found }));
        let opens = matches!(token.sort, Sort::OpenObject | Sort::OpenArray);
        self.skipping = Some(usize::from(opens));
        self.expect = Expect::Comma;
    }

    /// The sort that `token` is taken for: a semicolon where a comma belongs
    /// is one, and an equals sign where a colon does. Says so.
    fn meant(&mut self, token: &Token) -> Sort {
        let written = &self.context.text[token.range.clone()];
        let (sort, with) = match (token.sort, self.expect, written) {
            (Sort::Junk, Expect::Comma, ";") => (Sort::Comma, ","),
            (Sort::Junk, Expect::Colon, "=") => (Sort::Colon, ":"),
            _ => return token.sort,
        };
        let what = What::Unexpected { found: written.to_string() };
        let fix = Fix::one(FixKind::Replace { with: with.into() }, token.range.clone(), with);
        self.complain(Finding::mistake(token.range.clone(), what).fixed_by(fix));
        sort
    }

    /// Puts `token`, which is meant as a token of `sort`, where it belongs.
    fn place(&mut self, token: &Token, sort: Sort) {
        match sort {
            Sort::OpenObject | Sort::OpenArray => self.value(token),
            Sort::CloseObject | Sort::CloseArray => self.close(token),
            Sort::String | Sort::Number | Sort::Word => self.value(token),
            Sort::Comma => self.comma(token),
            Sort::Colon => self.colon(token),
            Sort::Junk => {
                if self.expect == Expect::End {
                    self.extra(token);
                } else {
                    let found = self.words(&token.range);
                    let what = What::Unexpected { found };
                    self.complain(Finding::mistake(token.range.clone(), what));
                }
            }
            Sort::LineComment | Sort::BlockComment => {}
        }
    }

    fn extra(&mut self, token: &Token) {
        if !self.said_extra {
            self.said_extra = true;
            let closer = self.context.text[token.range.clone()].chars().next();
            let what = match token.sort {
                Sort::CloseObject | Sort::CloseArray => {
                    What::CloserExtra { found: closer.unwrap_or(']') }
                }
                _ => What::ExtraAfterValue,
            };
            self.complain(Finding::mistake(token.range.clone(), what));
        }
    }

    /// A string, a number, a word or an opening bracket has come.
    fn value(&mut self, token: &Token) {
        match self.expect {
            Expect::End => return self.extra(token),
            Expect::Key | Expect::FirstKey => return self.key(token),
            Expect::Colon => {
                let key = self.words(&self.last);
                let at = self.last.end..self.last.end;
                let fix = Fix::one(FixKind::AddColon, at, ":");
                let finding = Finding::mistake(self.last.clone(), What::ColonMissing { key });
                self.complain(finding.fixed_by(fix));
            }
            Expect::Comma if self.stack.last().is_some_and(|open| open.is_object) => {
                // Only what can be a key tells of a comma left out.
                if !matches!(token.sort, Sort::String | Sort::Word) {
                    return self.stray(token);
                }
                self.comma_missing(token);
                return self.key(token);
            }
            Expect::Comma => self.comma_missing(token),
            Expect::Top | Expect::Value | Expect::FirstValue => {}
        }
        match token.sort {
            Sort::OpenObject | Sort::OpenArray => self.open(token),
            _ => {
                let value = self.scalar(token);
                self.add(token.range.clone(), value);
                self.expect = self.after_value();
            }
        }
    }

    fn comma_missing(&mut self, token: &Token) {
        let after = self.item_before();
        let at = self.last.end..self.last.end;
        let fix = Fix::one(FixKind::AddComma, at, ",");
        let finding = Finding::mistake(self.last.clone(), What::CommaMissing { after });
        self.complain(finding.also(token.range.clone()).fixed_by(fix));
    }

    fn scalar(&mut self, token: &Token) -> Value {
        let written = &self.context.text[token.range.clone()];
        match token.sort {
            Sort::String => Value::String(lex::decode(written)),
            Sort::Number => {
                if !lex::is_number(written) {
                    let number = excerpt(written);
                    self.mistake(token.range.clone(), What::BadNumber { number });
                }
                Value::Number(written.parse().unwrap_or(0.0))
            }
            _ => match written {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                "null" => Value::Null,
                _ => self.not_a_value(token),
            },
        }
    }

    fn not_a_value(&mut self, token: &Token) -> Value {
        let written = &self.context.text[token.range.clone()];
        let meant = match written.to_ascii_lowercase().as_str() {
            "true" => Some(("true", Value::Bool(true))),
            "false" => Some(("false", Value::Bool(false))),
            "null" | "none" | "nil" | "undefined" => Some(("null", Value::Null)),
            _ => None,
        };
        let word = excerpt(written);
        let mut finding = Finding::mistake(token.range.clone(), What::NotAValue { word });
        let value = match meant {
            Some((with, value)) => {
                let fix = FixKind::Replace { with: with.to_string() };
                finding = finding.fixed_by(Fix::one(fix, token.range.clone(), with));
                value
            }
            None => Value::String(written.to_string()),
        };
        self.report.add(finding);
        value
    }

    fn after_value(&self) -> Expect {
        if self.stack.is_empty() { Expect::End } else { Expect::Comma }
    }

    /// Puts a value into the tree and into what is open.
    fn add(&mut self, range: Range<usize>, value: Value) -> NodeId {
        let key = self.stack.last_mut().and_then(|open| open.key.take());
        if !self.build {
            return 0;
        }
        let id = self.tree.add(range, value);
        match self.stack.last() {
            Some(open) => self.tree.hold(open.node, key, id),
            None => self.tree.root = Some(id),
        }
        id
    }

    fn open(&mut self, token: &Token) {
        let is_object = token.sort == Sort::OpenObject;
        let value = if is_object { Value::Object(Vec::new()) } else { Value::Array(Vec::new()) };
        let node = self.add(token.range.clone(), value);
        let at = token.range.start;
        self.stack.push(Open { is_object, at, node, keys: HashMap::new(), key: None });
        self.expect = if is_object { Expect::FirstKey } else { Expect::FirstValue };
    }

    /// A key is expected, and `token` is no comma or closer.
    fn key(&mut self, token: &Token) {
        let written = &self.context.text[token.range.clone()];
        let name = match token.sort {
            Sort::String => lex::decode(written),
            Sort::Word | Sort::Number => {
                let name = excerpt(written);
                let fix = Fix::one(FixKind::QuoteKey, token.range.clone(), quote(written));
                let finding = Finding::mistake(token.range.clone(), What::KeyNotQuoted { name });
                self.complain(finding.fixed_by(fix));
                written.to_string()
            }
            _ => return self.stray(token),
        };
        let Some(open) = self.stack.last_mut() else {
            return;
        };
        match open.keys.get(&name) {
            Some(&first) => {
                let what =
                    What::KeyTwice { name: excerpt(&name), line: self.context.lines.of(first) };
                let first_end = Lexer::new(self.context.text, first..self.context.text.len())
                    .next()
                    .map_or(first, |key| key.range.end);
                let finding = Finding::new(token.range.clone(), Severity::Advice, what);
                self.report.add(finding.also(first..first_end));
            }
            None => {
                open.keys.insert(name.clone(), token.range.start);
            }
        }
        open.key = Some((name, token.range.clone()));
        self.expect = Expect::Colon;
    }

    fn comma(&mut self, token: &Token) {
        let in_object = self.stack.last().is_some_and(|open| open.is_object);
        let next = if in_object { Expect::Key } else { Expect::Value };
        match self.expect {
            Expect::End => return self.extra(token),
            Expect::Comma => {}
            Expect::Value if in_object => self.value_missing(),
            Expect::Colon => {
                let key = self.words(&self.last);
                let finding = Finding::mistake(self.last.clone(), What::ColonMissing { key });
                self.complain(finding);
            }
            _ => {
                let fix = Fix::one(FixKind::RemoveComma, token.range.clone(), "");
                let finding = Finding::mistake(token.range.clone(), What::CommaExtra);
                self.complain(finding.fixed_by(fix));
                if self.expect != Expect::Top {
                    // The comma too many has been spoken of, so it is not
                    // also the last item's.
                    self.comma = 0..0;
                    self.expect = next;
                }
                return;
            }
        }
        self.comma = token.range.clone();
        self.expect = next;
    }

    fn value_missing(&mut self) {
        let after = self.item_before();
        self.complain(Finding::mistake(self.last.clone(), What::ValueMissing { after }));
    }

    fn colon(&mut self, token: &Token) {
        match self.expect {
            Expect::End => self.extra(token),
            Expect::Colon => self.expect = Expect::Value,
            Expect::Key | Expect::FirstKey => {
                self.complain(Finding::mistake(token.range.clone(), What::KeyMissing));
                self.expect = Expect::Value;
            }
            _ => self.stray(token),
        }
    }

    fn close(&mut self, token: &Token) {
        if self.expect == Expect::End {
            return self.extra(token);
        }
        let found = if token.sort == Sort::CloseObject { '}' } else { ']' };
        let Some(open) = self.stack.last() else {
            self.complain(Finding::mistake(token.range.clone(), What::CloserExtra { found }));
            return;
        };
        let expected = open.closer();
        match self.expect {
            Expect::Value if open.is_object => self.value_missing(),
            Expect::Key | Expect::Value => {
                // Where comments may stand, so may this comma (the file is
                // then "JSON with comments").
                if self.context.flavor != Flavor::Comments && !self.comma.is_empty() {
                    let fix = Fix::one(FixKind::RemoveComma, self.comma.clone(), "");
                    let finding = Finding::mistake(self.comma.clone(), What::CommaTrailing);
                    self.complain(finding.fixed_by(fix));
                }
            }
            Expect::Colon => {
                let key = self.words(&self.last);
                let finding = Finding::mistake(self.last.clone(), What::ColonMissing { key });
                self.complain(finding);
            }
            _ => {}
        }
        if found != expected {
            if self.stack.iter().any(|open| open.closer() == found) {
                self.close_up_to(found, token);
            } else {
                let fix = FixKind::Close { closer: expected };
                let fix = Fix::one(fix, token.range.clone(), expected.to_string());
                let what = What::CloserWrong { expected, found };
                self.complain(Finding::mistake(token.range.clone(), what).fixed_by(fix));
            }
        }
        self.pop(token.range.end);
    }

    /// Closes what was left open inside the bracket that `token` closes.
    fn close_up_to(&mut self, found: char, token: &Token) {
        let mut said = false;
        while let Some(open) = self.stack.last() {
            if open.closer() == found {
                break;
            }
            if !said {
                said = true;
                let at = self.last_before(token.range.start);
                let finding = self.not_closed(open.closer(), open.at, at);
                self.complain(finding);
            }
            self.pop(token.range.start);
        }
    }

    /// The end of what stands before byte `at`.
    fn last_before(&self, at: usize) -> usize {
        self.context.text[..at].trim_end().len()
    }

    fn not_closed(&self, closer: char, opener: usize, at: usize) -> Finding {
        let what = What::NotClosed { closer, line: self.context.lines.of(opener) };
        let fix = Fix::one(FixKind::Close { closer }, at..at, closer.to_string());
        Finding::mistake(at..at, what).also(opener..opener + 1).fixed_by(fix)
    }

    fn pop(&mut self, end: usize) {
        if let Some(open) = self.stack.pop()
            && self.build
        {
            self.tree.nodes[open.node].range.end = end;
        }
        self.expect = self.after_value();
    }

    /// The tokens are at their end.
    fn end(&mut self, range: Range<usize>) {
        if !self.comments.is_empty() {
            let first = self.comments[0].0.clone();
            let edits = std::mem::take(&mut self.comments);
            let mut finding = Finding::mistake(first, What::CommentInJson);
            if edits.len() <= EDITS_MAX {
                finding = finding.fixed_by(Fix { what: FixKind::RemoveComments, edits });
            }
            self.report.add(finding);
        }
        let written = &self.context.text[range.clone()];
        let end = range.start + written.trim_end().len();
        if let Some(open) = self.stack.last() {
            let finding = self.not_closed(open.closer(), open.at, end);
            self.complain(finding);
            while !self.stack.is_empty() {
                self.pop(end);
            }
        } else if self.expect == Expect::Top {
            let at = end.max(range.start);
            self.complain(Finding::mistake(at..at, What::Empty));
        }
    }
}

/// `words` as a JSON string.
pub(crate) fn quote(words: &str) -> String {
    let mut out = String::with_capacity(words.len() + 2);
    out.push('"');
    for next in words.chars() {
        match next {
            '"' | '\\' => out.extend(['\\', next]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(control))),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
