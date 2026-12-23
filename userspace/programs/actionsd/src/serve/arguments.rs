// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a client's arguments match an action's schema.
//!
//! A manifest's schemas hold only what the bundle build writes (the
//! manifest crate's `bundle/actions/schema.rs`), so this reads that subset
//! and no more, with the build's fixed patterns matched by hand. The words
//! are for a client's model, which corrects itself from them: they name the
//! argument and what it may be.

use std::cmp::Ordering;
use std::io;

use manifest::bundle::actions::pattern;
use serde_json::{Map, Number, Value};

/// The most steps of work for one call. A schema that refers to itself
/// through two choices doubles the work at each level a value goes down,
/// and the app that wrote it need not be honest.
const STEPS_MOST: u32 = 200_000;

/// The most steps of work for one answer of an app's, which may be 4 MiB:
/// room for every value of an honest one.
const ANSWER_STEPS_MOST: u32 = 2_000_000;

/// How many bytes of a text or a name are one step: reading so much takes
/// about as long as looking at a schema.
const BYTES_A_STEP: usize = 32;

/// How deep the check goes. A value has at most 128 levels, and `$defs` that
/// refer to one another could take hundreds of calls for each.
const DEPTH_MOST: u32 = 512;

/// The most characters of what a client sent that the words quote.
const QUOTED_MOST: usize = 64;

/// The most names of arguments or of choices that words list.
const NAMED_MOST: usize = 32;

/// Where a reference in a schema leads.
const DEFS: &str = "#/$defs/";

/// Checks `arguments` against `schema`, the root of an action's arguments.
///
/// # Errors
///
/// Words that say which argument does not fit, and what it may be.
pub fn check(schema: &Value, arguments: &Map<String, Value>) -> Result<(), String> {
    let mut checker = Checker::new(schema, STEPS_MOST);
    let checked = checker.object(schema, arguments, &Path::Root);
    // A choice given up for want of steps says nothing of the value.
    if checker.given_up {
        Err("The arguments are too large to be checked.".into())
    } else {
        checked
    }
}

/// Whether `value` matches `schema`, a part of the schema `root`.
#[must_use]
pub fn fits(root: &Value, schema: &Value, value: &Value) -> bool {
    let mut checker = Checker::new(root, STEPS_MOST);
    checker.quiet = 1;
    checker.value(schema, value, &Path::Root).is_ok()
}

/// Whether `answer`, which an app gave, matches `schema`, the root of an
/// action's output.
#[must_use]
pub fn answer_fits(schema: &Value, answer: &Value) -> bool {
    let mut checker = Checker::new(schema, ANSWER_STEPS_MOST);
    checker.quiet = 1;
    checker.value(schema, answer, &Path::Root).is_ok()
}

/// `text` as words quote it.
#[must_use]
pub fn quoted(text: &str) -> String {
    let mut short: String = text
        .chars()
        .take(QUOTED_MOST)
        .map(|c| if c.is_control() || !manifest::unseen::shown_as_is(c) { '?' } else { c })
        .collect();
    if text.chars().nth(QUOTED_MOST).is_some() {
        short.push_str("...");
    }
    format!("\"{short}\"")
}

/// The start of `value` as JSON, as words quote it, without writing out the
/// rest.
fn quoted_value(value: &Value) -> String {
    /// Takes what fits in its room, and then fails, which ends the writing.
    struct Start(Vec<u8>, usize);
    impl io::Write for Start {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let take = bytes.len().min(self.1 - self.0.len());
            self.0.extend_from_slice(&bytes[..take]);
            if take == 0 { Err(io::ErrorKind::WriteZero.into()) } else { Ok(take) }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    // Room for one character more than is quoted, however wide.
    let mut start = Start(Vec::new(), 4 * (QUOTED_MOST + 1));
    // The failure is the writer's own, once it has enough.
    let _ = serde_json::to_writer(&mut start, value);
    quoted(&String::from_utf8_lossy(&start.0))
}

/// Where in the arguments a value is, written out only for words.
enum Path<'p> {
    Root,
    Member(&'p Path<'p>, &'p str),
    Item(&'p Path<'p>, usize),
}

impl Path<'_> {
    fn written(&self) -> String {
        match self {
            Path::Root => String::new(),
            Path::Member(of, name) => match of.written() {
                of if of.is_empty() => (*name).to_owned(),
                of => format!("{of}.{name}"),
            },
            Path::Item(of, at) => format!("{}[{at}]", of.written()),
        }
    }
}

struct Checker<'a> {
    root: &'a Value,
    steps: u32,
    depth: u32,
    /// Whether the steps or the depth ran out.
    given_up: bool,
    /// In how many choices the check is, where only whether a value fits
    /// counts and no words are made.
    quiet: u32,
}

impl<'a> Checker<'a> {
    fn new(root: &'a Value, steps: u32) -> Checker<'a> {
        Checker { root, steps, depth: 0, given_up: false, quiet: 0 }
    }

    /// The failure that `words` say, which are made only where they are
    /// heard.
    fn fail(&self, words: impl FnOnce() -> String) -> Result<(), String> {
        Err(if self.quiet == 0 { words() } else { String::new() })
    }

    /// Takes `steps` of work, and `bytes` of a text or a name to read.
    fn spend(&mut self, steps: usize, bytes: usize) -> Result<(), String> {
        let cost = u32::try_from(steps + bytes / BYTES_A_STEP).unwrap_or(u32::MAX);
        let left = self.steps.checked_sub(cost);
        self.given_up |= left.is_none();
        self.steps = left.unwrap_or(0);
        if self.given_up { Err("It is too large to be checked.".into()) } else { Ok(()) }
    }

    fn value(&mut self, schema: &'a Value, value: &Value, path: &Path) -> Result<(), String> {
        self.spend(1, value.as_str().map_or(0, str::len))?;
        if self.depth == DEPTH_MOST {
            self.given_up = true;
            return Err("It is nested too deep to be checked.".into());
        }
        self.depth += 1;
        let checked = match self.referred(schema) {
            Some(target) => self.value(target, value, path),
            None => self.plain(schema, value, path),
        };
        self.depth -= 1;
        checked
    }

    /// Checks `value` against `schema`, which is no reference.
    fn plain(&mut self, schema: &'a Value, value: &Value, path: &Path) -> Result<(), String> {
        let unfit = |this: &Checker<'a>| {
            this.fail(|| {
                let (path, sent) = (path.written(), quoted_value(value));
                format!("`{path}` must be {}, not {sent}.", this.described(schema))
            })
        };
        if schema.get("not").is_some() {
            return self.fail(|| format!("`{}` is what only the person can give.", path.written()));
        }
        let choices = schema.get("anyOf").or_else(|| schema.get("oneOf"));
        if let Some(choices) = choices.and_then(Value::as_array) {
            // The build's choices are of kinds that no value is two of.
            self.quiet += 1;
            let fits = choices.iter().any(|one| self.value(one, value, path).is_ok());
            self.quiet -= 1;
            return if fits { Ok(()) } else { unfit(self) };
        }
        if schema.get("const").is_some_and(|only| only != value) {
            return unfit(self);
        }
        if let Some(words) = schema.get("enum").and_then(Value::as_array) {
            self.spend(words.len(), 0)?;
            if !words.contains(value) {
                return unfit(self);
            }
        }
        let fits = match schema.get("type").and_then(Value::as_str) {
            None => true,
            Some("null") => value.is_null(),
            Some("boolean") => value.is_boolean(),
            Some("number") => value.is_number() && within(schema, value),
            Some("integer") => (value.is_i64() || value.is_u64()) && within(schema, value),
            Some("string") => value.as_str().is_some_and(|text| is_text(schema, text)),
            Some("array") => match value.as_array() {
                Some(items) => return self.array(schema, items, path),
                None => false,
            },
            Some("object") => match value.as_object() {
                Some(fields) => return self.object(schema, fields, path),
                None => false,
            },
            Some(_) => false,
        };
        if fits { Ok(()) } else { unfit(self) }
    }

    fn referred(&self, schema: &Value) -> Option<&'a Value> {
        let name = schema.get("$ref")?.as_str()?.strip_prefix(DEFS)?;
        self.root.get("$defs")?.get(name)
    }

    fn array(&mut self, schema: &'a Value, items: &[Value], path: &Path) -> Result<(), String> {
        let count = items.len() as u64;
        let limit = |key: &str| schema.get(key).and_then(Value::as_u64);
        if let Some(least) = limit("minItems").filter(|least| count < *least) {
            return self.fail(|| {
                format!("`{}` must hold at least {least} items, not {count}.", path.written())
            });
        }
        if let Some(most) = limit("maxItems").filter(|most| count > *most) {
            return self.fail(|| {
                format!("`{}` must hold at most {most} items, not {count}.", path.written())
            });
        }
        let fixed = schema.get("prefixItems").and_then(Value::as_array);
        for (at, item) in items.iter().enumerate() {
            let of = fixed.and_then(|fixed| fixed.get(at)).or_else(|| schema.get("items"));
            if let Some(of) = of {
                self.value(of, item, &Path::Item(path, at))?;
            }
        }
        Ok(())
    }

    fn object(
        &mut self,
        schema: &'a Value,
        fields: &Map<String, Value>,
        path: &Path,
    ) -> Result<(), String> {
        let properties = schema.get("properties").and_then(Value::as_object);
        let required = schema.get("required").and_then(Value::as_array);
        for name in required.into_iter().flatten().filter_map(Value::as_str) {
            self.spend(1, name.len())?;
            if !fields.contains_key(name) {
                return self.fail(|| {
                    let of = properties.and_then(|all| all.get(name));
                    let what = of.map_or_else(|| "a value".into(), |of| self.described(of));
                    let name = Path::Member(path, name).written();
                    format!("`{name}` is missing: it must be {what}.")
                });
            }
        }
        for (name, value) in fields {
            self.spend(1, name.len())?;
            match properties.and_then(|all| all.get(name)) {
                Some(of) => self.value(of, value, &Path::Member(path, name))?,
                None if schema.get("additionalProperties") != Some(&Value::Bool(false)) => {}
                None => {
                    return self.fail(|| {
                        let names = properties.into_iter().flatten().map(|(name, _)| name);
                        let known: Vec<&str> = names.take(NAMED_MOST).map(String::as_str).collect();
                        let known = if known.is_empty() {
                            "it takes none".to_owned()
                        } else {
                            format!("it takes {}", known.join(", "))
                        };
                        let whole = path.written();
                        let whole = if whole.is_empty() { "this action" } else { &whole };
                        format!("{} is no argument of {whole}: {known}.", quoted(name))
                    });
                }
            }
        }
        Ok(())
    }

    /// What a value of `schema` is, in words.
    fn described(&self, schema: &'a Value) -> String {
        let mut schema = schema;
        // A reference leads to a part that is not made of itself.
        while let Some(target) = self.referred(schema) {
            schema = target;
        }
        if let Some(words) = schema.get("enum").and_then(Value::as_array) {
            let words: Vec<&str> =
                words.iter().filter_map(Value::as_str).take(NAMED_MOST).collect();
            return format!("one of \"{}\"", words.join("\", \""));
        }
        if schema.get("const").is_some() {
            return "true".into();
        }
        let choices = schema.get("anyOf").or_else(|| schema.get("oneOf"));
        if let Some(choices) = choices.and_then(Value::as_array) {
            // Only the kinds, so that the words do not grow with the depth.
            let mut kinds: Vec<&str> = choices
                .iter()
                .map(|one| {
                    let one = self.referred(one).unwrap_or(one);
                    one.get("type").and_then(Value::as_str).unwrap_or("another form")
                })
                .collect();
            kinds.dedup();
            return format!("a value of one of these kinds: {}", kinds.join(", "));
        }
        let bound = |key: &str| schema.get(key).map(Value::to_string);
        match schema.get("type").and_then(Value::as_str) {
            Some(kind @ ("integer" | "number")) => {
                let noun = if kind == "integer" { "a whole number" } else { "a number" };
                match (bound("minimum"), bound("maximum")) {
                    (Some(low), Some(high)) => format!("{noun} from {low} to {high}"),
                    (Some(low), None) => format!("{noun} of at least {low}"),
                    (None, Some(high)) => format!("{noun} of at most {high}"),
                    (None, None) => noun.into(),
                }
            }
            Some("string") => text_described(schema),
            Some("boolean") => "true or false".into(),
            Some("null") => "null".into(),
            Some("array") => "a list".into(),
            Some("object") => "an object".into(),
            _ => "a value of another form".into(),
        }
    }
}

/// How `a` compares with `b`: whole numbers exactly, which `f64` cannot
/// beyond 2^53.
fn compared(a: &Number, b: &Number) -> Option<Ordering> {
    let whole = |n: &Number| n.as_i64().map(i128::from).or_else(|| n.as_u64().map(i128::from));
    match (whole(a), whole(b)) {
        (Some(a), Some(b)) => Some(a.cmp(&b)),
        _ => a.as_f64()?.partial_cmp(&b.as_f64()?),
    }
}

fn within(schema: &Value, value: &Value) -> bool {
    let Value::Number(number) = value else { return false };
    let holds = |key: &str, beyond: Ordering| match schema.get(key) {
        Some(Value::Number(bound)) => compared(number, bound).is_some_and(|is| is != beyond),
        _ => true,
    };
    holds("minimum", Ordering::Less) && holds("maximum", Ordering::Greater)
}

fn is_text(schema: &Value, text: &str) -> bool {
    let count = text.chars().count() as u64;
    let limit = |key: &str| schema.get(key).and_then(Value::as_u64);
    if limit("minLength").is_some_and(|least| count < least)
        || limit("maxLength").is_some_and(|most| count > most)
    {
        return false;
    }
    let formed = match schema.get("format").and_then(Value::as_str) {
        Some("date") => is_date(text),
        Some("date-time") => text.split_once(['T', 't']).is_some_and(|(date, time)| {
            is_date(date) && time.len() >= 8 && is_time(&time[..time.floor_char_boundary(8)])
        }),
        _ => true,
    };
    let pattern = schema.get("pattern").and_then(Value::as_str);
    formed && pattern.is_none_or(|pattern| matches(pattern, text))
}

fn text_described(schema: &Value) -> String {
    let pattern = schema.get("pattern").and_then(Value::as_str);
    let format = schema.get("format").and_then(Value::as_str);
    match (pattern, format) {
        (Some(pattern::I64 | pattern::I128), _) => "a whole number written as a string".into(),
        (Some(pattern::U64 | pattern::U128), _) => {
            "a whole number of at least 0 written as a string, such as \"12\"".into()
        }
        (Some(pattern::DECIMAL), _) => "a decimal number written as a string".into(),
        (Some(pattern::DURATION), _) => "an ISO 8601 duration, such as \"PT1H30M\"".into(),
        (Some(pattern::TIME), _) => "a time of day, such as \"14:30\"".into(),
        (Some(pattern::URL), _) => "a URL".into(),
        (_, Some("date")) => "a date, such as \"2026-12-31\"".into(),
        (_, Some("date-time")) => "a date and time as RFC 3339 writes them".into(),
        _ => match (schema.get("minLength"), schema.get("maxLength")) {
            (Some(low), Some(high)) if low == high => format!("a string of {low} characters"),
            (Some(low), Some(high)) => format!("a string of {low} to {high} characters"),
            (Some(low), None) => format!("a string of at least {low} characters"),
            (None, Some(high)) => format!("a string of at most {high} characters"),
            (None, None) => "a string".into(),
        },
    }
}

/// The digits at the start of `text`, at least `least` and at most `most`,
/// and what follows them.
fn digits(text: &str, least: usize, most: usize) -> Option<&str> {
    let count = text.bytes().take_while(u8::is_ascii_digit).count();
    (least..=most).contains(&count).then(|| &text[count..])
}

/// `text` without a fraction, a `.` and at most `most` digits, if one is
/// there.
fn fraction(text: &str, most: usize) -> Option<&str> {
    text.strip_prefix('.').map_or(Some(text), |rest| digits(rest, 1, most))
}

/// Whether `text` matches the pattern `pattern`, one of the build's.
fn matches(pattern: &str, text: &str) -> bool {
    let signed = |most| digits(text.strip_prefix('-').unwrap_or(text), 1, most) == Some("");
    match pattern {
        pattern::I64 => signed(19),
        pattern::U64 => digits(text, 1, 20) == Some(""),
        pattern::I128 => signed(39),
        pattern::U128 => digits(text, 1, 39) == Some(""),
        pattern::DECIMAL => {
            let unsigned = text.strip_prefix('-').unwrap_or(text);
            digits(unsigned, 1, usize::MAX)
                .and_then(|rest| fraction(rest, usize::MAX))
                .is_some_and(str::is_empty)
        }
        pattern::DURATION => is_duration(text),
        pattern::TIME => is_time(text),
        pattern::URL => text.split_once(':').is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        }),
        _ => false,
    }
}

/// One part of a duration, digits and `unit`, if `text` starts with one.
fn part(text: &str, unit: char) -> &str {
    digits(text, 1, usize::MAX).and_then(|rest| rest.strip_prefix(unit)).unwrap_or(text)
}

fn is_duration(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('P') else { return false };
    let rest = part(rest, 'D');
    let Some(time) = rest.strip_prefix('T') else { return rest.is_empty() };
    let time = part(part(time, 'H'), 'M');
    let seconds = digits(time, 1, usize::MAX)
        .and_then(|rest| fraction(rest, usize::MAX))
        .and_then(|rest| rest.strip_prefix('S'));
    seconds.unwrap_or(time).is_empty()
}

fn is_time(text: &str) -> bool {
    let two = |text| digits(text, 2, 2);
    let Some(rest) = two(text).and_then(|rest| rest.strip_prefix(':')).and_then(two) else {
        return false;
    };
    let Some(seconds) = rest.strip_prefix(':') else { return rest.is_empty() };
    two(seconds).and_then(|rest| fraction(rest, 9)).is_some_and(str::is_empty)
}

fn is_date(text: &str) -> bool {
    let rest = digits(text, 4, 4)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| digits(rest, 2, 2))
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| digits(rest, 2, 2));
    rest == Some("")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn says(schema: &Value, arguments: &Value) -> Result<(), String> {
        check(schema, arguments.as_object().unwrap())
    }

    fn object(properties: &Value) -> Value {
        json!({
            "type": "object", "properties": properties, "additionalProperties": false,
            "$defs": {"note-id": {"type": "string", "pattern": pattern::U64}},
        })
    }

    #[test]
    fn each_pattern_of_the_build_takes_what_it_means_and_no_more() {
        let cases: [(&str, &[&str], &[&str]); 8] = [
            (pattern::I64, &["0", "-12"], &["", "-", "1.5", "12345678901234567890"]),
            (pattern::U64, &["7"], &["-7", "a", ""]),
            (pattern::I128, &["-7"], &["+7"]),
            (pattern::U128, &["7"], &["-7"]),
            (pattern::DECIMAL, &["-1.50", "2"], &["1.", ".5", "1.2.3"]),
            (pattern::DURATION, &["P", "P2D", "PT1H30M", "P1DT2.5S"], &["1D", "PT1", "P1H"]),
            (pattern::TIME, &["14:30", "14:30:05.25"], &["1:30", "14:30:", "14:30:05."]),
            (pattern::URL, &["https://a", "mailto:x"], &["a", "1a:x", ":x"]),
        ];
        for (pattern, good, bad) in cases {
            for text in good {
                assert!(matches(pattern, text), "{pattern} {text}");
            }
            for text in bad {
                assert!(!matches(pattern, text), "{pattern} {text}");
            }
        }
    }

    #[test]
    fn the_words_name_the_argument_and_what_it_may_be() {
        let schema = object(&json!({
            "note": {"$ref": "#/$defs/note-id"},
            "count": {"type": "integer", "minimum": 0, "maximum": 9},
            "color": {"type": "string", "enum": ["red", "blue"]},
            "tags": {"type": "array", "items": {"type": "string"}},
        }));
        for (arguments, words) in [
            (json!({"note": 5}), "`note` must be a whole number of at least 0"),
            (json!({"count": 10}), "`count` must be a whole number from 0 to 9, not \"10\""),
            (json!({"count": 1.5}), "`count` must be"),
            (json!({"color": "green"}), "one of \"red\", \"blue\""),
            (json!({"tags": ["a", 2]}), "`tags[1]` must be a string"),
            (json!({"colour": "red"}), "\"colour\" is no argument of this action"),
        ] {
            let why = says(&schema, &arguments).unwrap_err();
            assert!(why.contains(words), "{why}");
        }
        assert_eq!(says(&schema, &json!({"note": "5", "count": 9, "tags": []})), Ok(()));
    }

    #[test]
    fn what_is_required_must_be_there() {
        let mut schema = object(&json!({"note": {"$ref": "#/$defs/note-id"}}));
        schema["required"] = json!(["note"]);
        let why = says(&schema, &json!({})).unwrap_err();
        assert!(why.starts_with("`note` is missing"), "{why}");
    }

    #[test]
    fn choices_tuples_dates_and_consts_are_held_to() {
        let schema = object(&json!({
            "when": {"anyOf": [{"type": "string", "format": "date"}, {"type": "null"}]},
            "pair": {"type": "array", "prefixItems": [{"type": "integer"}, {"type": "boolean"}],
                     "minItems": 2, "maxItems": 2},
            "yes": {"const": true},
            "secret": {"not": {}},
            "at": {"type": "string", "format": "date-time"},
        }));
        let good = json!({"when": null, "pair": [1, true], "yes": true,
                          "at": "2026-12-22T10:00:00Z"});
        assert_eq!(says(&schema, &good), Ok(()));
        for bad in [
            json!({"when": "tomorrow"}),
            json!({"pair": [1]}),
            json!({"pair": [true, true]}),
            json!({"yes": false}),
            json!({"secret": "x"}),
            json!({"at": "2026-12-22Tééééé"}),
        ] {
            assert!(says(&schema, &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_a_client_sent_is_quoted_in_at_most_64_characters() {
        let schema = object(&json!({"color": {"type": "string", "enum": ["red"]}}));
        let why = says(&schema, &json!({"color": "x".repeat(5000)})).unwrap_err();
        assert!(why.len() < 200, "{why}");
    }

    #[test]
    fn a_schema_that_doubles_the_work_at_each_level_is_given_up() {
        let choice = json!({"type": "array", "items": {"$ref": "#/$defs/tree"}});
        let schema = json!({
            "type": "object", "properties": {"tree": {"$ref": "#/$defs/tree"}},
            "additionalProperties": false,
            "$defs": {"tree": {"anyOf": [choice, choice]}},
        });
        let mut value = json!(1);
        for _ in 0..100 {
            value = json!([value]);
        }
        assert_eq!(
            says(&schema, &json!({"tree": value})),
            Err("The arguments are too large to be checked.".into())
        );
    }

    #[test]
    fn a_choice_that_does_not_fit_costs_no_words_however_large_the_value() {
        let choice = json!({"type": "array", "items": {"$ref": "#/$defs/tree"}});
        let schema = json!({
            "type": "object", "properties": {"tree": {"$ref": "#/$defs/tree"}},
            "additionalProperties": false,
            "$defs": {"tree": {"anyOf": [choice, choice]}},
        });
        let mut value = json!(["x".repeat(1 << 20)]);
        for _ in 0..18 {
            value = json!([value]);
        }
        let started = std::time::Instant::now();
        assert!(says(&schema, &json!({"tree": value})).is_err());
        // Each try at the leaf reads the text, which counts against the
        // steps; writing the value out for each would take minutes.
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }

    #[test]
    fn whole_numbers_beyond_2_to_the_53_are_compared_exactly() {
        let schema = object(&json!({"at": {
            "type": "integer", "minimum": 9_007_199_254_740_993_u64,
            "maximum": 18_446_744_073_709_551_614_u64,
        }}));
        for (at, fits) in [
            (9_007_199_254_740_992_u64, false),
            (9_007_199_254_740_993, true),
            (18_446_744_073_709_551_614, true),
            (u64::MAX, false),
        ] {
            assert_eq!(says(&schema, &json!({"at": at})).is_ok(), fits, "{at}");
        }
    }

    #[test]
    fn parts_that_refer_to_one_another_are_given_up_before_the_stack_ends() {
        let mut defs: Map<String, Value> = (0..200)
            .map(|n| (format!("d{n}"), json!({"$ref": format!("#/$defs/d{}", n + 1)})))
            .collect();
        defs.insert("d200".into(), json!({"type": "array", "items": {"$ref": "#/$defs/d0"}}));
        let schema = json!({
            "type": "object", "properties": {"tree": {"$ref": "#/$defs/d0"}}, "$defs": defs,
        });
        let mut value = json!([]);
        for _ in 0..100 {
            value = json!([value]);
        }
        assert!(says(&schema, &json!({"tree": value})).is_err());
    }

    /// Prints what the worst calls take, for the limit of steps:
    /// `cargo test --release -- --ignored --nocapture takes_at_worst`.
    #[test]
    #[ignore = "a measurement, not a rule"]
    fn a_call_takes_at_worst() {
        let choice = json!({"type": "array", "items": {"$ref": "#/$defs/tree"}});
        let object = json!({"type": "object", "additionalProperties": false});
        let text = json!({"type": "string", "format": "date",
            "pattern": pattern::DECIMAL});
        for (leaf, of) in [
            (json!(["x".repeat(1 << 20)]), choice.clone()),
            (json!([1]), choice.clone()),
            (json!(vec![1; 500_000]), choice.clone()),
            (json!(vec!["1".repeat(30); 30_000]), json!({"type": "array", "items": text})),
            (json!(vec![json!({}); 300_000]), json!({"type": "array", "items": object})),
        ] {
            let schema = json!({
                "type": "object", "properties": {"tree": {"$ref": "#/$defs/tree"}},
                "$defs": {"tree": {"anyOf": [of, choice]}},
            });
            let mut value = leaf;
            for _ in 0..30 {
                value = json!([value]);
            }
            let mut arguments = Map::new();
            arguments.insert("tree".into(), value);
            let started = std::time::Instant::now();
            let checked = check(&schema, &arguments);
            println!("{:?} {}", started.elapsed(), checked.is_ok());
        }
    }
}
