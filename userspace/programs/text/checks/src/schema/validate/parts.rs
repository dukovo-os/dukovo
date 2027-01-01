// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a schema asks of a number, a string, a list and an object.

use std::collections::HashSet;
use std::ops::Range;

use super::{Bound, Check, Place};
use crate::finding::{Finding, Fix};
use crate::kind::Kind;
use crate::schema::meant::{nearest, whole};
use crate::tree::{Member, NodeId, Value};
use crate::what::{FixKind, What, excerpt};

/// The longest text that is held to a `pattern`. An expression takes time for
/// each byte, which it cannot be told to stop in, and no setting is as long.
const MATCHED_MAX: usize = 64 * 1024;

impl Check<'_> {
    fn limit(&self, schema: NodeId, key: &str) -> Option<f64> {
        match self.schema.tree.nodes[self.schema.get(schema, key)?].value {
            Value::Number(number) => Some(number),
            _ => None,
        }
    }

    /// A count that bounds a length or a number of items.
    fn count(&self, schema: NodeId, key: &str) -> Option<usize> {
        // A negative count, which the standard forbids, reads as none.
        self.limit(schema, key).map(|limit| limit as usize)
    }

    pub(super) fn number(
        &mut self,
        schema: NodeId,
        place: &Place,
        number: f64,
        quiet: bool,
    ) -> bool {
        let range = self.tree.nodes[place.value].range.clone();
        let mut fits = true;
        let bounds: [Bound; 4] = [
            ("minimum", |n, l| n < l, |limit| What::NumberBelow { limit }),
            ("exclusiveMinimum", |n, l| n <= l, |limit| What::NumberNotAbove { limit }),
            ("maximum", |n, l| n > l, |limit| What::NumberAbove { limit }),
            ("exclusiveMaximum", |n, l| n >= l, |limit| What::NumberNotBelow { limit }),
        ];
        for (key, breaks, what) in bounds {
            if let Some(limit) = self.limit(schema, key)
                && breaks(number, limit)
            {
                fits = self.refuse(quiet, range.clone(), what(limit.to_string()));
            }
        }
        if let Some(of) = self.limit(schema, "multipleOf")
            && of > 0.0
        {
            let times = number / of;
            // A tenth is not exact in binary, and 0.3 is a multiple of 0.1.
            if (times - times.round()).abs() > 1e-9 * times.abs().max(1.0) {
                fits = self.refuse(quiet, range, What::NotMultiple { of: of.to_string() });
            }
        }
        fits
    }

    pub(super) fn string(
        &mut self,
        schema: NodeId,
        place: &Place,
        string: &str,
        quiet: bool,
    ) -> bool {
        let rules = self.schema;
        let range = self.tree.nodes[place.value].range.clone();
        let mut fits = true;
        let (least, most) = (self.count(schema, "minLength"), self.count(schema, "maxLength"));
        if least.is_some() || most.is_some() {
            let length = string.chars().count();
            if let Some(least) = least.filter(|&least| length < least) {
                fits = self.refuse(quiet, range.clone(), What::TooShort { least });
            }
            if let Some(most) = most.filter(|&most| length > most) {
                fits = self.refuse(quiet, range.clone(), What::TooLong { most });
            }
        }
        if let Some(pattern) = rules.get(schema, "pattern")
            && self.matches(pattern, string) == Some(false)
        {
            let pattern = excerpt(rules.string(pattern).unwrap_or_default());
            fits = self.refuse(quiet, range, What::NotMatching { pattern });
        }
        fits
    }

    /// Whether `text` matches the expression noted for the node `pattern`;
    /// none where that cannot be told.
    fn matches(&mut self, pattern: NodeId, text: &str) -> Option<bool> {
        let rules = self.schema;
        let noted = rules.patterns.get(&pattern)?;
        if text.len() > MATCHED_MAX || self.ended {
            self.unsure = true;
            return None;
        }
        let slow = noted.compiled.get().is_none() || text.len() > 256;
        let matches = noted.expression().map(|expression| expression.is_match(text));
        self.unsure |= matches.is_none();
        if slow {
            self.over_time();
        }
        matches
    }

    pub(super) fn array(
        &mut self,
        schema: NodeId,
        place: &Place,
        items: &[NodeId],
        quiet: bool,
        depth: usize,
    ) -> bool {
        let rules = self.schema;
        let at = self.mark(place);
        let mut fits = true;
        if let Some(least) = self.count(schema, "minItems").filter(|&least| items.len() < least) {
            fits = self.refuse(quiet, at.clone(), What::TooFewItems { least });
        }
        if let Some(most) = self.count(schema, "maxItems").filter(|&most| items.len() > most) {
            fits = self.refuse(quiet, at.clone(), What::TooManyItems { most });
        }
        // `prefixItems`, or the older list in `items`, then one schema for
        // the rest.
        let each = rules.get(schema, "items");
        let older = each.filter(|&each| matches!(rules.tree.nodes[each].value, Value::Array(_)));
        let first = rules.get(schema, "prefixItems").or(older).map_or(&[][..], |f| rules.items(f));
        let rest = match older {
            Some(_) => rules.get(schema, "additionalItems"),
            None => each,
        };
        for (number, &item) in items.iter().enumerate() {
            if let Some(&wanted) = first.get(number).or(rest.as_ref()) {
                fits &= self.judge(wanted, &Place { key: None, value: item }, quiet, depth);
                if !fits && quiet || self.ended {
                    return fits;
                }
            }
        }
        // With `minContains`, none may be enough.
        if let Some(wanted) = rules.get(schema, "contains")
            && rules.get(schema, "minContains").is_none()
            && !items
                .iter()
                .any(|&item| self.judge(wanted, &Place { key: None, value: item }, true, depth))
        {
            fits = self.refuse(quiet, at, What::ItemMissing);
        }
        let unique = rules
            .get(schema, "uniqueItems")
            .is_some_and(|unique| matches!(rules.tree.nodes[unique].value, Value::Bool(true)));
        if unique {
            fits &= self.all_differ(items, quiet);
        }
        fits
    }

    fn all_differ(&mut self, items: &[NodeId], quiet: bool) -> bool {
        let mut seen = HashSet::new();
        for &item in items {
            if self.over() {
                break;
            }
            let Some(whole) = whole(self.tree, item, self.text) else {
                self.unsure = true;
                continue;
            };
            if whole.len() > 256 {
                self.over_time();
            }
            if !seen.insert(whole) {
                let range = self.tree.nodes[item].range.clone();
                return self.refuse(quiet, range, What::ItemTwice);
            }
        }
        true
    }

    pub(super) fn object(
        &mut self,
        schema: NodeId,
        place: &Place,
        members: &[Member],
        quiet: bool,
        depth: usize,
    ) -> bool {
        let rules = self.schema;
        // `<<` in YAML brings the keys of other objects along, for the
        // programs that know it, and which those are is theirs to tell.
        let merged = self.kind == Kind::Yaml && members.iter().any(|member| member.key == "<<");
        self.unsure |= merged;
        let mut fits = merged || self.required(schema, place, members, quiet);
        let at = self.mark(place);
        // A file that names its schema does so in `$schema`, which the schema
        // itself need not know.
        let whole_file = self.roots.contains(&place.value);
        let own =
            |member: &Member| merged && member.key == "<<" || whole_file && member.key == "$schema";
        let count = members.iter().filter(|member| !own(member)).count();
        if let Some(least) =
            self.count(schema, "minProperties").filter(|&least| count < least && !merged)
        {
            fits = self.refuse(quiet, at.clone(), What::TooFewKeys { least });
        }
        if let Some(most) = self.count(schema, "maxProperties").filter(|&most| count > most) {
            fits = self.refuse(quiet, at, What::TooManyKeys { most });
        }
        let properties = rules.get(schema, "properties");
        let patterns = rules.get(schema, "patternProperties").map(|p| rules.tree.members(p));
        let others = rules.get(schema, "additionalProperties");
        let names = rules.get(schema, "propertyNames");
        for member in members {
            if self.over() || !fits && quiet {
                return fits;
            }
            if own(member) {
                continue;
            }
            let child = Place { key: Some(member.key_range.clone()), value: member.value };
            if let Some(names) = names {
                fits &= self.name(names, member, quiet);
            }
            let mut known = false;
            if let Some(wanted) = properties.and_then(|p| rules.get(p, &member.key)) {
                known = true;
                fits &= self.judge(wanted, &child, quiet, depth);
            }
            for pattern in patterns.unwrap_or_default() {
                match self.matches(pattern.value, &member.key) {
                    Some(true) => {
                        known = true;
                        fits &= self.judge(pattern.value, &child, quiet, depth);
                    }
                    Some(false) => {}
                    // An expression that cannot be read may name any key.
                    None => known = true,
                }
                if self.ended {
                    return fits;
                }
            }
            if !known && let Some(others) = others {
                if matches!(rules.tree.nodes[others].value, Value::Bool(false)) {
                    fits = false;
                    if !quiet {
                        self.unknown(properties, members, member);
                    }
                } else {
                    fits &= self.judge(others, &child, quiet, depth);
                }
            }
        }
        fits
    }

    /// `propertyNames`: the key held to a schema as a string.
    fn name(&mut self, wanted: NodeId, member: &Member, quiet: bool) -> bool {
        let rules = self.schema;
        let wanted = rules.refers.get(&wanted).copied().unwrap_or(wanted);
        let mut fits = true;
        // The other keywords are not looked at in a name.
        self.unsure = true;
        if let Some(pattern) = rules.get(wanted, "pattern")
            && self.matches(pattern, &member.key) == Some(false)
        {
            let pattern = excerpt(rules.string(pattern).unwrap_or_default());
            fits = self.refuse(quiet, member.key_range.clone(), What::NotMatching { pattern });
        }
        let length = member.key.chars().count();
        if let Some(most) = self.count(wanted, "maxLength").filter(|&most| length > most) {
            fits = self.refuse(quiet, member.key_range.clone(), What::TooLong { most });
        }
        if let Some(all) = rules.get(wanted, "enum")
            && !rules.items(all).iter().any(|&one| rules.string(one) == Some(&member.key))
        {
            let name = excerpt(&member.key);
            fits = self.refuse(quiet, member.key_range.clone(), What::KeyUnknown { name });
        }
        fits
    }

    fn required(&mut self, schema: NodeId, place: &Place, members: &[Member], quiet: bool) -> bool {
        let rules = self.schema;
        let mut wanted: Vec<NodeId> = Vec::new();
        if let Some(required) = rules.get(schema, "required") {
            wanted.extend_from_slice(rules.items(required));
        }
        let dependent = rules.get(schema, "dependentRequired");
        if wanted.is_empty() && dependent.is_none() {
            return true;
        }
        let present: HashSet<&str> = members.iter().map(|member| member.key.as_str()).collect();
        for member in dependent.map_or(&[][..], |dependent| rules.tree.members(dependent)) {
            if present.contains(member.key.as_str()) {
                wanted.extend_from_slice(rules.items(member.value));
            }
        }
        let mut fits = true;
        for name in wanted.iter().filter_map(|&name| rules.string(name)) {
            if !present.contains(name) {
                let at = self.mark(place);
                fits = self.refuse(quiet, at, What::KeyRequired { name: excerpt(name) });
                if quiet || self.over() {
                    break;
                }
            }
        }
        fits
    }

    /// Says that the schema has no key `member`, and which it has that is
    /// close and not yet used.
    fn unknown(&mut self, properties: Option<NodeId>, members: &[Member], member: &Member) {
        let rules = self.schema;
        let name = excerpt(&member.key);
        let used: HashSet<&str> = members.iter().map(|member| member.key.as_str()).collect();
        // Past the listed findings, what was meant is not looked for.
        let meant = properties.filter(|_| self.findings.len() < 200).and_then(|properties| {
            let free = rules
                .tree
                .members(properties)
                .iter()
                .map(|property| property.key.as_str())
                .filter(|name| !used.contains(name));
            nearest(&member.key, free, || self.over())
        });
        let range = member.key_range.clone();
        let finding = match meant {
            Some(meant) => {
                let with = self.rewritten(&range, meant);
                let what = What::KeyMisspelled { name, meant: excerpt(meant) };
                let fix = Fix::one(FixKind::Replace { with: with.clone() }, range.clone(), with);
                Finding::mistake(range, what).fixed_by(fix)
            }
            None => Finding::mistake(range, What::KeyUnknown { name }),
        };
        // A header of TOML names a table, and a fix there renames it whole
        // only if it is the only one: the fix is for a key on its own line.
        let looked = self.kind == Kind::Toml && self.findings.len() < 200;
        let finding = if looked && self.in_header(&finding.range) {
            Finding { fix: None, ..finding }
        } else {
            finding
        };
        self.say(finding);
    }

    fn in_header(&self, range: &Range<usize>) -> bool {
        let line = self.text[..range.start].rfind('\n').map_or(0, |end| end + 1);
        self.text[line..].trim_start().starts_with('[')
    }
}
