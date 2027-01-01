// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holding a file's values to a schema.
//!
//! Each pair of a schema and a value is judged once and remembered, so
//! references that fork and aliases that multiply cost no more than the
//! pairs there are. What is remembered of one that fits is also whether that
//! is sure: a keyword that is not looked at may still refuse the value. The work ends after [`TIME_MAX`] and when the app says
//! stop. [`parts`] has what is asked of each type of value.

mod parts;

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use super::Schema;
use crate::finding::{Finding, Fix, Report};
use crate::kind::Kind;
use crate::schema::meant::{nearest, written};
use crate::stop::Stop;
use crate::tree::{NodeId, Tree, Value};
use crate::what::{FixKind, What, excerpt};
use crate::yaml;

/// The longest a schema is checked with (design section 7.3).
pub(super) const TIME_MAX: Duration = Duration::from_secs(1);

/// How many schemas and values may lie inside one another while one is
/// judged. Each takes a frame of the stack, and no file that a person wrote
/// is near it.
const DEPTH_MAX: usize = 256;

/// A keyword that bounds a number, when the number breaks it, and what is
/// then said of the limit.
type Bound = (&'static str, fn(f64, f64) -> bool, fn(String) -> What);

/// What is known of a schema and a value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Judged {
    Fits,
    /// Nothing that was looked at refuses it.
    MayFit,
    /// It does not, and nothing has been said of it.
    Fails,
    /// It does not, and the findings say why.
    Said,
}

struct Check<'a> {
    schema: &'a Schema,
    tree: &'a Tree,
    text: &'a str,
    kind: Kind,
    stop: &'a Stop<'a>,
    until: Instant,
    steps: u32,
    ended: bool,
    /// Something in the schema that is being judged was not looked at.
    unsure: bool,
    /// The values of whole documents.
    roots: &'a [NodeId],
    judged: HashMap<(NodeId, NodeId), Judged>,
    findings: Vec<Finding>,
}

/// Where a value stands, for a finding about all of it.
#[derive(Clone)]
struct Place {
    /// The key that names it, if one does.
    key: Option<Range<usize>>,
    value: NodeId,
}

/// Holds the values at `roots` of `tree` to `schema`.
pub(crate) fn hold(
    schema: &Schema,
    tree: &Tree,
    roots: &[NodeId],
    text: &str,
    kind: Kind,
    stop: &Stop<'_>,
    report: &mut Report,
) {
    let mut check = Check {
        schema,
        tree,
        text,
        kind,
        stop,
        until: Instant::now() + TIME_MAX,
        steps: 0,
        ended: false,
        unsure: false,
        roots,
        judged: HashMap::new(),
        findings: Vec::new(),
    };
    for &root in roots {
        check.judge(schema.root, &Place { key: None, value: root }, false, 0);
    }
    if check.ended && !stop.now() {
        report.add(Finding::new(0..0, crate::Severity::Note, What::SchemaTooSlow));
    }
    for finding in check.findings {
        report.add(finding);
    }
}

/// The names JSON Schema has for what `value` is.
fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.fract() == 0.0 => "integer",
        Value::Number(_) => "number",
        Value::String(_) | Value::Date => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn takes_type(wanted: &str, found: &str) -> bool {
    wanted == found || wanted == "number" && found == "integer"
}

impl<'a> Check<'a> {
    /// Whether to give up, looked at every so many steps.
    fn over(&mut self) -> bool {
        self.steps = self.steps.wrapping_add(1);
        if self.steps.is_multiple_of(256) { self.over_time() } else { self.ended }
    }

    /// Whether to give up, looked at once: after what may take long by
    /// itself.
    fn over_time(&mut self) -> bool {
        self.ended = self.ended || self.stop.now() || Instant::now() > self.until;
        self.ended
    }

    /// Whether the value at `place` fits `schema`. Unless `quiet`, says why
    /// not.
    fn judge(&mut self, schema: NodeId, place: &Place, quiet: bool, depth: usize) -> bool {
        if depth > DEPTH_MAX {
            self.ended = true;
        }
        if self.over() || self.tree.unknown.contains(&place.value) {
            self.unsure = true;
            return true;
        }
        let pair = (schema, place.value);
        match self.judged.get(&pair) {
            Some(Judged::Fits) => return true,
            Some(Judged::MayFit) => {
                self.unsure = true;
                return true;
            }
            Some(Judged::Said) => return false,
            Some(Judged::Fails) if quiet => return false,
            _ => {}
        }
        // A schema that refers back to itself with the same value asks
        // nothing more of it.
        self.judged.insert(pair, Judged::MayFit);
        let around = std::mem::replace(&mut self.unsure, self.schema.undecided.contains(&schema));
        let fits = self.ask(schema, place, quiet, depth + 1);
        let judged = match (fits, quiet) {
            (true, _) if self.unsure => Judged::MayFit,
            (true, _) => Judged::Fits,
            (false, true) => Judged::Fails,
            (false, false) => Judged::Said,
        };
        self.unsure = around || judged == Judged::MayFit;
        self.judged.insert(pair, judged);
        fits
    }

    /// Whether the value at `place` fits `schema`; none where that hangs on
    /// what is not looked at.
    fn surely(&mut self, schema: NodeId, place: &Place, depth: usize) -> Option<bool> {
        let around = std::mem::replace(&mut self.unsure, false);
        let fits = self.judge(schema, place, true, depth);
        let sure = !fits || !self.unsure;
        self.unsure = around;
        sure.then_some(fits)
    }

    /// The bytes a finding about the whole value at `place` marks: its key,
    /// or the start of it.
    fn mark(&self, place: &Place) -> Range<usize> {
        let range = &self.tree.nodes[place.value].range;
        match (&self.tree.nodes[place.value].value, &place.key) {
            (Value::Object(_) | Value::Array(_), Some(key)) => key.clone(),
            (Value::Object(_) | Value::Array(_), None) => range.start..range.start,
            _ => range.clone(),
        }
    }

    /// Notes that the value does not fit, and says so unless `quiet`. The
    /// answer is that it does not.
    fn refuse(&mut self, quiet: bool, range: Range<usize>, what: What) -> bool {
        if !quiet {
            self.say(Finding::mistake(range, what));
        }
        false
    }

    fn say(&mut self, finding: Finding) {
        // A report lists the first hundred; more than that are only counted,
        // and a file of a million mistakes must not fill the memory.
        // Once the time is over, what fits is no longer known, and `not` and
        // its kin would take it for the opposite.
        if self.findings.len() < 10_000 && !self.ended {
            self.findings.push(finding);
        }
    }

    fn ask(&mut self, schema: NodeId, place: &Place, quiet: bool, depth: usize) -> bool {
        let rules = self.schema;
        match rules.tree.nodes[schema].value {
            Value::Bool(false) => {
                let at = self.mark(place);
                return self.refuse(quiet, at, What::Forbidden);
            }
            Value::Object(_) => {}
            _ => return true,
        }
        let mut fits = true;
        if let Some(&target) = rules.refers.get(&schema) {
            fits = self.judge(target, place, quiet, depth);
            if rules.reference_alone {
                return fits;
            }
        }
        // The wrong type is all there is to say of a value.
        if !self.has_type(schema, place, quiet || !fits) {
            return false;
        }
        fits &= self.listed(schema, place, quiet);
        fits &= self.combined(schema, place, quiet, depth);
        let tree = self.tree;
        fits &= match &tree.nodes[place.value].value {
            Value::Number(number) => self.number(schema, place, *number, quiet),
            Value::String(string) => self.string(schema, place, string, quiet),
            Value::Array(items) => self.array(schema, place, items, quiet, depth),
            Value::Object(members) => self.object(schema, place, members, quiet, depth),
            Value::Null | Value::Bool(_) | Value::Date => true,
        };
        fits
    }

    /// The types `schema` names.
    fn types(&self, schema: NodeId) -> Vec<&'a str> {
        let rules = self.schema;
        let Some(wanted) = rules.get(schema, "type") else {
            return Vec::new();
        };
        match rules.string(wanted) {
            Some(one) => vec![one],
            None => rules.items(wanted).iter().filter_map(|&t| rules.string(t)).collect(),
        }
    }

    fn has_type(&mut self, schema: NodeId, place: &Place, quiet: bool) -> bool {
        let wanted = self.types(schema);
        let value = &self.tree.nodes[place.value].value;
        let found = type_of(value);
        if wanted.is_empty() {
            return true;
        }
        if matches!(value, Value::Date) && wanted.contains(&"string") {
            if !quiet {
                let range = self.tree.nodes[place.value].range.clone();
                let quoted = format!("\"{}\"", &self.text[range.clone()]);
                let fix = Fix::one(FixKind::Quote, range.clone(), quoted);
                self.say(Finding::advice(range, What::DateNotText).fixed_by(fix));
            }
            return true;
        }
        if wanted.iter().any(|wanted| takes_type(wanted, found)) {
            return true;
        }
        let what = What::WrongType {
            expected: excerpt(wanted[0]),
            or: match wanted[1..] {
                [] => "none".to_string(),
                [second] => excerpt(second),
                _ => "other".to_string(),
            },
        };
        let at = self.mark(place);
        if quiet {
            return false;
        }
        let mut finding = Finding::mistake(at, what);
        if found == "string"
            && let Some((quoted, bare)) = self.unquoted(place, &wanted)
        {
            finding = finding.fixed_by(Fix::one(FixKind::Unquote, quoted, bare));
        }
        self.say(finding);
        false
    }

    /// The text at `place` and what it is without its quotes, if that alone
    /// makes it one of the types `wanted`.
    fn unquoted(&self, place: &Place, wanted: &[&str]) -> Option<(Range<usize>, String)> {
        let range = self.tree.nodes[place.value].range.clone();
        let quoted = &self.text[range.clone()];
        let bare = ['"', '\''].iter().find_map(|&quote| {
            quoted.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote))
        })?;
        let digits = bare.strip_prefix('-').unwrap_or(bare);
        let is_number = digits.len() <= 15
            && !digits.is_empty()
            && digits.bytes().all(|byte| byte.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'));
        let fits = |wanted: &&str| match *wanted {
            "integer" | "number" => is_number,
            "boolean" => matches!(bare, "true" | "false"),
            _ => false,
        };
        wanted.iter().any(fits).then(|| (range, bare.to_owned()))
    }

    /// `enum` and `const`.
    fn listed(&mut self, schema: NodeId, place: &Place, quiet: bool) -> bool {
        let rules = self.schema;
        let allowed: Vec<NodeId> = if let Some(one) = rules.get(schema, "const") {
            vec![one]
        } else if let Some(all) = rules.get(schema, "enum") {
            rules.items(all).to_vec()
        } else {
            return true;
        };
        if allowed.iter().any(|&allowed| self.same(allowed, place.value)) {
            return true;
        }
        if quiet {
            return false;
        }
        let shown: Vec<String> =
            allowed.iter().take(8).map(|&value| written(&rules.tree, value)).collect();
        let mut words = shown.join(", ");
        if allowed.len() > shown.len() {
            words.push_str(", …");
        }
        let at = self.mark(place);
        let mut finding = Finding::mistake(at.clone(), What::NotAllowed { allowed: words });
        // A name a little off the only one that is near it can be mended.
        if let Value::String(found) = &self.tree.nodes[place.value].value {
            let names = allowed.iter().filter_map(|&value| rules.string(value));
            // A block of text in YAML ends with its line's end, which one
            // word in its place would take out.
            if let Some(meant) = nearest(found, names, || self.over())
                && !self.text[at.clone()].contains(['\n', '\r'])
            {
                let with = self.rewritten(&at, meant);
                let fix = FixKind::Replace { with: with.clone() };
                finding = finding.fixed_by(Fix::one(fix, at, with));
            }
        }
        self.say(finding);
        false
    }

    /// `name` written as the text at `range` is, in the same quotes. One that
    /// cannot stand bare, or would read as other than text, gets quotes.
    fn rewritten(&self, range: &Range<usize>, name: &str) -> String {
        let old = &self.text[range.clone()];
        let is_text =
            || matches!(yaml::resolve(name), Value::String(_)) && yaml::old_reading(name).is_none();
        let bare = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            && (self.kind != Kind::Yaml || is_text());
        match old.chars().next() {
            Some('\'') if !name.contains('\'') => format!("'{name}'"),
            Some('"' | '\'') => crate::json::quote(name),
            _ if bare => name.to_string(),
            _ => crate::json::quote(name),
        }
    }

    /// Whether a value of the schema and one of the file are the same.
    fn same(&mut self, wanted: NodeId, value: NodeId) -> bool {
        if self.over() {
            return true;
        }
        let rules = self.schema;
        let tree = self.tree;
        match (&rules.tree.nodes[wanted].value, &tree.nodes[value].value) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(one), Value::Bool(other)) => one == other,
            (Value::Number(one), Value::Number(other)) => one == other,
            (Value::String(one), Value::String(other)) => one == other,
            (Value::Array(one), Value::Array(other)) => {
                one.len() == other.len()
                    && one.iter().zip(other).all(|(&one, &other)| self.same(one, other))
            }
            (Value::Object(one), Value::Object(other)) => {
                let found: HashMap<&str, NodeId> =
                    other.iter().map(|member| (member.key.as_str(), member.value)).collect();
                one.len() == found.len()
                    && one.iter().all(|member| {
                        found
                            .get(member.key.as_str())
                            .is_some_and(|&other| self.same(member.value, other))
                    })
            }
            _ => false,
        }
    }

    /// `allOf`, `anyOf`, `oneOf`, `not` and `if`.
    fn combined(&mut self, schema: NodeId, place: &Place, quiet: bool, depth: usize) -> bool {
        let rules = self.schema;
        let mut fits = true;
        if let Some(all) = rules.get(schema, "allOf") {
            for &one in rules.items(all) {
                fits &= self.judge(one, place, quiet, depth);
            }
        }
        if let Some(any) = rules.get(schema, "anyOf") {
            let forms = rules.items(any);
            if !forms.iter().any(|&form| self.judge(form, place, true, depth)) {
                fits = self.none_fits(forms, place, quiet, depth);
            }
        }
        if let Some(one) = rules.get(schema, "oneOf") {
            let forms = rules.items(one);
            let mut count = 0;
            let mut may = false;
            for &form in forms {
                match self.surely(form, place, depth) {
                    Some(fits) => count += usize::from(fits),
                    None => may = true,
                }
                if count > 1 {
                    break;
                }
            }
            self.unsure |= may;
            if count == 0 && !may {
                fits = self.none_fits(forms, place, quiet, depth);
            } else if count > 1 {
                let at = self.mark(place);
                fits = self.refuse(quiet, at, What::SeveralFormsFit);
            }
        }
        if let Some(not) = rules.get(schema, "not") {
            match self.surely(not, place, depth) {
                Some(true) => {
                    let at = self.mark(place);
                    fits = self.refuse(quiet, at, What::Forbidden);
                }
                Some(false) => {}
                None => self.unsure = true,
            }
        }
        if let Some(condition) = rules.get(schema, "if") {
            let branch = match self.surely(condition, place, depth) {
                Some(true) => rules.get(schema, "then"),
                Some(false) => rules.get(schema, "else"),
                None => {
                    self.unsure = true;
                    None
                }
            };
            if let Some(branch) = branch {
                fits &= self.judge(branch, place, quiet, depth);
            }
        }
        fits
    }

    /// No form of an `anyOf` or `oneOf` takes the value. Where one form
    /// alone is of the value's type, what it says is what is wrong.
    fn none_fits(&mut self, forms: &[NodeId], place: &Place, quiet: bool, depth: usize) -> bool {
        if quiet {
            return false;
        }
        let rules = self.schema;
        let found = type_of(&self.tree.nodes[place.value].value);
        let of_type: Vec<NodeId> = forms
            .iter()
            .copied()
            .filter(|&form| {
                let form = rules.refers.get(&form).copied().unwrap_or(form);
                let types = self.types(form);
                types.is_empty() || types.iter().any(|wanted| takes_type(wanted, found))
            })
            .collect();
        match of_type[..] {
            [form] if !self.judge(form, place, false, depth) => false,
            _ => {
                let at = self.mark(place);
                let what = match self.one_key_each(&of_type) {
                    Some(names) if found == "object" => What::OneRequired { names },
                    _ => What::NoFormFits,
                };
                self.refuse(false, at, what)
            }
        }
    }

    /// The keys of `forms`, where each asks for one key and nothing else.
    fn one_key_each(&self, forms: &[NodeId]) -> Option<String> {
        let rules = self.schema;
        let mut names = Vec::new();
        for &form in forms {
            let Value::Object(members) = &rules.tree.nodes[form].value else { return None };
            let [name] = rules.items(rules.get(form, "required")?) else { return None };
            if members.len() != 1 {
                return None;
            }
            names.push(excerpt(rules.string(*name)?));
        }
        (!names.is_empty()).then(|| names.join(", "))
    }
}
