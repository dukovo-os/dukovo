// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of an app in the person's language: its name and its actions'
//! titles, from the Fluent messages of its bundle, and those of DukUI for
//! the standard commands.
//!
//! A title names a command with no arguments at hand, so a label that uses
//! them gives its `.title` instead.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use fluent_bundle::{FluentBundle, FluentResource};
use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use manifest::bundle::Manifest;
use manifest::bundle::actions::STANDARD_LABEL;
use manifest::unseen::hides_characters;
pub(super) use unic_langid::LanguageIdentifier as Language;

use super::find::folded;

/// DukUI's own messages, which are in English alone.
const DUKUI_ENGLISH: &str = include_str!("../../../dukui/dukui/i18n/en-US/dukui.ftl");

/// The message that holds an app's name, as DukUI reads it.
const APP_NAME: &str = "app-name";

/// The most characters of an app's name and of a title or a description: a
/// card and a list show no more.
const NAME_MOST: usize = 80;
const TEXT_MOST: usize = 1000;

/// The most `{` and `(` that may be open at once in a Fluent file. Its
/// parser calls itself for each and for nothing else, so a file of nothing
/// but those would use up the stack.
const NESTING_MOST: usize = 32;

/// The most bytes of one value of a message, a term or an attribute. A
/// reference copies what it names, and formatting follows at most 100, so
/// this bounds what one message can allocate to about 1 MiB.
const ENTRY_BYTES_MOST: usize = 8 << 10;

/// The most bytes from the `(` of a call to its `)`: more than the named
/// options of any.
const CALL_BYTES_MOST: usize = 256;

/// The most bytes a message formats to: more than the [`TEXT_MOST`]
/// characters that are kept of it.
const SAID_MOST: usize = 4 << 10;

/// The words of one app's actions, and the names it goes by.
#[derive(Debug, Default)]
pub struct Texts {
    /// The titles, by the action's ID.
    titles: BTreeMap<String, String>,
    /// The `.description` of a label, which a prompt has, by its ID.
    descriptions: BTreeMap<String, String>,
    /// Every name and short name, folded.
    pub(super) names: BTreeSet<String>,
}

impl Texts {
    /// The words of an app that is not there.
    pub(super) fn none() -> &'static Texts {
        static NONE: Texts = Texts {
            titles: BTreeMap::new(),
            descriptions: BTreeMap::new(),
            names: BTreeSet::new(),
        };
        &NONE
    }

    /// The title of the action `id`, in the person's language.
    #[must_use]
    pub fn title(&self, id: &str) -> Option<&str> {
        self.titles.get(id).map(String::as_str)
    }

    /// The description of the prompt `id`, in the person's language.
    #[must_use]
    pub fn description(&self, id: &str) -> Option<&str> {
        self.descriptions.get(id).map(String::as_str)
    }
}

/// The person's languages, those that are language tags.
pub(super) fn languages(tags: &[String]) -> Vec<Language> {
    tags.iter().filter_map(|tag| tag.parse().ok()).collect()
}

/// `bytes` as a Fluent file safe to parse and to format.
///
/// This is not a parser. It counts each `{` and `(` wherever it stands, and
/// takes one back only where the parser cannot be deeper than that, so it
/// counts too much and never too little.
pub(super) fn check(bytes: Vec<u8>) -> Result<String, String> {
    let text = String::from_utf8(bytes).map_err(|_| "not text".to_string())?;
    let mut open = Vec::with_capacity(NESTING_MOST + 1);
    let mut entry = 0_usize;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let from = start;
        start += line.len();
        // A comment line ends every pattern and is an error in every
        // expression, so the parser is in no placeable after it.
        if line.starts_with('#') {
            open.clear();
            entry = 0;
            continue;
        }
        if begins_a_pattern(line) {
            open.clear();
            entry = 0;
        }
        // A closer in a string literal closes nothing, and a literal begins
        // and ends on one line: so between the first and the last quote of a
        // line no closer is taken at its word.
        let quoted = line.find('"').zip(line.rfind('"'));
        for (at, byte) in line.bytes().enumerate() {
            let closes = match byte {
                b'{' | b'(' => {
                    let call = byte == b'(' && open.contains(&b'{') && calls(&text[..from + at]);
                    if call && !takes_no_reference(&text.as_bytes()[from + at + 1..]) {
                        return Err("a call takes something else than plain values".into());
                    }
                    open.push(byte);
                    if open.len() > NESTING_MOST {
                        return Err(format!("braces and brackets nest deeper than {NESTING_MOST}"));
                    }
                    continue;
                }
                b'}' => b'{',
                b')' => b'(',
                _ => continue,
            };
            let in_quotes = quoted.is_some_and(|(first, last)| first < at && at < last);
            if !in_quotes && open.last() == Some(&closes) {
                open.pop();
            }
        }
        entry += line.len();
        if entry > ENTRY_BYTES_MOST {
            return Err(format!("a message is longer than {ENTRY_BYTES_MOST} bytes"));
        }
    }
    Ok(text)
}

/// Whether `line` is `name =`, `-name =` or ` .name =`, with which a
/// message, a term or an attribute begins. No expression takes a `=` there,
/// so once the parser is past it, it is in no placeable of what came before.
fn begins_a_pattern(line: &str) -> bool {
    let indented = line.trim_start_matches(' ');
    let name = match indented.strip_prefix('.') {
        Some(attribute) => attribute,
        None if indented.len() == line.len() => line.strip_prefix('-').unwrap_or(line),
        None => return false,
    };
    let of_name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.trim_start_matches(of_name).trim_start_matches(' ').starts_with('=')
}

/// Whether the `(` after `before` may begin the arguments of a call that
/// the parser takes: of a function, whose name has no small letter, or of a
/// term.
fn calls(before: &str) -> bool {
    let before = before.trim_end_matches([' ', '\r', '\n']);
    let of_name = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let name = &before[before.trim_end_matches(of_name).len()..];
    name.starts_with('-') || !name.is_empty() && !name.contains(|c: char| c.is_ascii_lowercase())
}

/// Whether the arguments of a call, which `rest` begins with, name no
/// message and no term and hold no placeable. The resolver writes each
/// argument out whole before it calls, and counts none of those as a
/// placeable, so a call of many references to a long message costs without
/// bound.
fn takes_no_reference(rest: &[u8]) -> bool {
    let of_name = |byte: &u8| byte.is_ascii_alphanumeric() || b"-_".contains(byte);
    let rest = &rest[..rest.len().min(CALL_BYTES_MOST)];
    let mut at = 0;
    while let Some(&byte) = rest.get(at) {
        at += 1;
        match byte {
            b')' => return true,
            b' ' | b'\r' | b'\n' | b',' | b'.' => {}
            b'"' => {
                while let Some(&inside) = rest.get(at) {
                    at += 1 + usize::from(inside == b'\\');
                    if inside == b'"' || inside == b'\n' {
                        break;
                    }
                }
            }
            b'-' if !rest.get(at).is_some_and(u8::is_ascii_digit) => return false,
            // A number ends at its last digit: what is glued to it is the
            // next argument.
            b'-' | b'0'..=b'9' => {}
            b'$' => at += rest[at..].iter().take_while(|byte| of_name(byte)).count(),
            b'a'..=b'z' | b'A'..=b'Z' => {
                // Only the name of an option, which a `:` follows.
                at += rest[at..].iter().take_while(|byte| of_name(byte)).count();
                at += rest[at..].iter().take_while(|byte| b" \r\n".contains(byte)).count();
                if rest.get(at) != Some(&b':') {
                    return false;
                }
                at += 1;
            }
            b'{' => return false,
            // The parser takes no such argument, so it calls nothing.
            _ => return true,
        }
    }
    false
}

/// A writer that keeps the first [`SAID_MOST`] bytes and then fails, which
/// stops the formatting.
#[derive(Default)]
struct Cut {
    text: String,
    full: bool,
}

impl fmt::Write for Cut {
    fn write_str(&mut self, part: &str) -> fmt::Result {
        let room = SAID_MOST - self.text.len();
        if part.len() <= room {
            self.text.push_str(part);
            return Ok(());
        }
        self.text.push_str(&part[..part.floor_char_boundary(room)]);
        self.full = true;
        Err(fmt::Error)
    }
}

/// The message `id` of `bundle`, or its attribute `attribute`, with no
/// arguments, cut to [`SAID_MOST`] bytes; none when it needs any or names
/// what is not there.
fn formatted(
    bundle: &FluentBundle<FluentResource>,
    id: &str,
    attribute: Option<&str>,
) -> Option<String> {
    let message = bundle.get_message(id)?;
    let pattern = match attribute {
        None => message.value()?,
        Some(name) => message.get_attribute(name)?.value(),
    };
    let mut out = Cut::default();
    let mut errors = Vec::new();
    let written = unpanicked(|| bundle.write_pattern(&mut out, pattern, None, &mut errors))?;
    (errors.is_empty() && (written.is_ok() || out.full)).then_some(out.text)
}

/// What `work`, of the Fluent crates, gives, or nothing when it panics: they
/// do on some files, and a file is the app's. The parser slices a character
/// apart after a short `\u` escape, and the resolver gives up on a placeable
/// in a placeable once it followed 100.
fn unpanicked<T>(work: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).ok()
}

/// The messages of one language.
fn bundle<'a>(
    language: &Language,
    files: impl IntoIterator<Item = &'a str>,
) -> FluentBundle<FluentResource> {
    let mut bundle = FluentBundle::new(vec![language.clone()]);
    // A title has no arguments, and the marks would go to the client.
    bundle.set_use_isolating(false);
    for file in files {
        // A file with a syntax error keeps the messages that parsed.
        let parse = || FluentResource::try_new(file.to_owned()).unwrap_or_else(|(all, _)| all);
        if let Some(resource) = unpanicked(parse) {
            bundle.add_resource_overriding(resource);
        }
    }
    bundle
}

fn english() -> Language {
    "en-US".parse().expect("en-US is a language")
}

/// The languages an app's words are looked for in, the person's first.
pub(super) struct Messages {
    bundles: Vec<FluentBundle<FluentResource>>,
    standard: FluentBundle<FluentResource>,
}

impl Messages {
    pub(super) fn new(languages: &[Language], files: &[(Language, String)]) -> Messages {
        let available: BTreeSet<&Language> = files.iter().map(|(language, _)| language).collect();
        let available: Vec<Language> = available.into_iter().cloned().collect();
        let fallback = english();
        let fallback = available.contains(&fallback).then_some(&fallback);
        let chosen =
            negotiate_languages(languages, &available, fallback, NegotiationStrategy::Filtering);
        let of = |wanted: &Language| {
            let files = files.iter().filter(|(language, _)| language == wanted);
            bundle(wanted, files.map(|(_, text)| text.as_str()))
        };
        Messages {
            bundles: chosen.into_iter().map(of).collect(),
            standard: bundle(&english(), [DUKUI_ENGLISH]),
        }
    }

    /// The message `id`, or its attribute `attribute`, from the first
    /// language that can say it with no arguments.
    fn say(&self, id: &str, attribute: Option<&str>) -> Option<String> {
        let standard = id.starts_with(STANDARD_LABEL).then_some(&self.standard);
        let bundles = match &standard {
            Some(standard) => std::slice::from_ref(*standard),
            None => &self.bundles,
        };
        bundles.iter().find_map(|bundle| formatted(bundle, id, attribute))
    }
}

/// `text` as one line with nothing hidden in it, of at most `most`
/// characters.
fn shown(text: &str, most: usize) -> Option<String> {
    let mut line = String::new();
    for c in text.trim().chars().take(most) {
        let c = if c == '\n' { ' ' } else { c };
        let mut one = [0; 4];
        if !hides_characters(c.encode_utf8(&mut one)) {
            line.push(c);
        }
    }
    (!line.is_empty()).then_some(line)
}

/// The app's name in the person's language: the manifest's translation,
/// else the bundle's `app-name`, else the manifest's own.
fn name(manifest: &Manifest, languages: &[Language], messages: &Messages) -> String {
    name_of(manifest, languages, || messages.say(APP_NAME, None))
}

/// The app's name as its manifest alone says it, for an app whose other
/// words nothing needs.
pub(super) fn plain_name(manifest: &Manifest, languages: &[Language]) -> String {
    name_of(manifest, languages, || None)
}

fn name_of(
    manifest: &Manifest,
    languages: &[Language],
    message: impl FnOnce() -> Option<String>,
) -> String {
    let translated = languages.iter().find_map(|wanted| {
        manifest.translations.iter().find_map(|(tag, translation)| {
            let tag: Language = tag.0.parse().ok()?;
            (tag.language == wanted.language).then_some(translation.name.as_ref()?)
        })
    });
    translated
        .and_then(|line| shown(&line.0, NAME_MOST))
        .or_else(|| message().and_then(|said| shown(&said, NAME_MOST)))
        .or_else(|| shown(&manifest.name.0, NAME_MOST))
        .unwrap_or_else(|| manifest.id.0.clone())
}

/// The names an app goes by in every language it ships.
fn names(manifest: &Manifest, short: &str, files: &[(Language, String)]) -> BTreeSet<String> {
    // Each is cut as it is shown, before it is folded and kept.
    let kept = |name: &str| shown(name, NAME_MOST).map(|name| folded(&name));
    let mut names = BTreeSet::new();
    names.extend(kept(short));
    names.extend(kept(&manifest.name.0));
    for (_, translation) in manifest.translations.iter() {
        names.extend(translation.name.as_ref().and_then(|name| kept(&name.0)));
    }
    for (language, text) in files {
        let bundle = bundle(language, [text.as_str()]);
        names.extend(formatted(&bundle, APP_NAME, None).and_then(|said| kept(&said)));
    }
    names.remove("");
    names
}

/// The app's name, and the words of its actions.
pub(super) fn texts(
    manifest: &Manifest,
    short: &str,
    languages: &[Language],
    files: &[(Language, String)],
    messages: &Messages,
) -> (String, Texts) {
    let mut texts = Texts { names: names(manifest, short, files), ..Texts::default() };
    // Each message is formatted once, however many actions name it.
    let mut said: BTreeMap<&str, (Option<String>, Option<String>)> = BTreeMap::new();
    for action in manifest.actions.iter().flat_map(|actions| &actions.list) {
        let label = action.label.0.as_str();
        let (title, described) = said.entry(label).or_insert_with(|| {
            let title = messages.say(label, None).or_else(|| messages.say(label, Some("title")));
            let described = messages.say(label, Some("description"));
            let cut = |text: Option<String>| text.and_then(|text| shown(&text, TEXT_MOST));
            (cut(title), cut(described))
        });
        if let Some(title) = title {
            texts.titles.insert(action.id.0.clone(), title.clone());
        }
        if let Some(described) = described {
            texts.descriptions.insert(action.id.0.clone(), described.clone());
        }
    }
    (name(manifest, languages, messages), texts)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use super::*;

    fn checked(text: &str) -> Result<String, String> {
        check(text.as_bytes().to_vec())
    }

    /// Parses `text` with a stack of 256 KiB, which a parser that goes much
    /// deeper than the bound overruns. Built for debugging, each of its
    /// frames is several times as large.
    fn parse_on_a_small_stack(text: String) {
        let size = if cfg!(debug_assertions) { 512 << 10 } else { 256 << 10 };
        let parse = move || drop(FluentResource::try_new(text));
        let thread = std::thread::Builder::new().stack_size(size);
        thread.spawn(parse).unwrap().join().unwrap();
    }

    #[test]
    fn nesting_is_bounded_however_it_is_written() {
        for (before, unit) in [
            ("a = {", "A("),
            ("a = ", "{A(\"}\","),
            ("a = ", "{A(\"}\",\n"),
            ("a = ", "{\"\\\"\"}{A(\"\\\")\","),
            ("a = {", "-a(x: \")\","),
            ("a = { $x ->\n *[b] ", "{ $x ->\n *[b] )) "),
            ("a = {\n# }\n", "{"),
            ("a = x \"\n b = ", "{"),
        ] {
            let why = checked(&format!("{before}{}", unit.repeat(100))).unwrap_err();
            assert!(why.contains("nest") || why.contains("call"), "{unit}: {why}");
        }
    }

    #[test]
    fn what_translations_hold_is_taken() {
        let quoted: String = "m = Delete \"{ $name }\" (all)?\n".repeat(200);
        for text in [
            quoted.as_str(),
            "-brand = Notes\n    .gender = neuter\na = { -brand(case: \"genitive\") }\n",
            "a = { NUMBER($n, minimumFractionDigits: 2) } { DATETIME($d) }\n",
            "a = { $n ->\n    [one] One (of { $all })\n   *[other] { $n } files (hidden)\n  }\n",
            &format!("### {}\n", "-".repeat(20_000)),
        ] {
            assert!(checked(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn what_the_programs_of_the_system_say_is_taken() {
        let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let inside = |folder: &Path| -> Vec<PathBuf> {
            let entries = std::fs::read_dir(folder).into_iter().flatten();
            entries.map(|entry| entry.unwrap().path()).collect()
        };
        // The text editor's is a folder deeper.
        let mut folders = inside(&programs);
        folders.push(programs.join("text/app"));
        let mut offering = 0;
        for folder in folders.iter().filter(|folder| folder.join("actions.toml").is_file()) {
            offering += 1;
            for file in inside(&folder.join("i18n")).iter().flat_map(|one| inside(one)) {
                let text = std::fs::read_to_string(&file).unwrap();
                assert_eq!(checked(&text).as_deref(), Ok(text.as_str()), "{}", file.display());
            }
        }
        assert!(offering >= 6, "{offering}");
    }

    #[test]
    fn a_call_that_names_a_message_or_a_term_is_refused() {
        for call in [
            "F(m)",
            "F(-t)",
            "F(1, m.a)",
            "F(G(1))",
            "-t(m)",
            "-t.a (\n m)",
            "F({m})",
            "F(1m)",
            "F(1-t(m))",
            "F(\"a\"m)",
            "F($a,m)",
        ] {
            let why = checked(&format!("a = {{ {call} }}\n")).unwrap_err();
            assert!(why.contains("call"), "{call}: {why}");
        }
        let long = format!("a = {{ F({}) }}\n", "1 ".repeat(200));
        assert!(checked(&long).is_err());
    }

    #[test]
    fn a_message_too_long_to_copy_a_hundred_times_is_refused() {
        let long = format!("a = x\nb = {}\n", "x".repeat(ENTRY_BYTES_MOST));
        assert!(checked(&long).unwrap_err().contains("longer"));
    }

    #[test]
    fn nothing_that_is_taken_takes_the_parser_deep() {
        const ALPHABET: &[u8] = b"{}()\"\\ A,.-=$*[]>\n";
        // xorshift, from a seed that stays, so that a failure comes again.
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % below as u64).unwrap()
        };
        let started = Instant::now();
        let mut taken = Vec::new();
        for _ in 0..200_000 {
            if started.elapsed().as_millis() > 800 {
                break;
            }
            let unit: String =
                (0..=random(10)).map(|_| char::from(ALPHABET[random(ALPHABET.len())])).collect();
            let times = (ENTRY_BYTES_MOST - 8) / unit.len();
            let text = format!("a = {}", unit.repeat(times));
            if checked(&text).is_ok() {
                taken.push(text);
            }
        }
        assert!(taken.len() > 100, "{}", taken.len());
        parse_on_a_small_stack(taken.join("\n"));
    }

    #[test]
    fn the_deepest_file_of_2_mib_that_is_taken_parses_on_a_small_stack() {
        let mut text = String::new();
        let deepest = [
            format!("{}1{}", "{".repeat(NESTING_MOST), "}".repeat(NESTING_MOST)),
            format!("{{ \"{}\" }}", "(".repeat(NESTING_MOST - 1)),
            "{ $x ->\n *[b] ".repeat(NESTING_MOST),
        ];
        let mut number = 0;
        while text.len() < 2 << 20 {
            number += 1;
            text.push_str(&format!("m{number} = {}\n", deepest[number % deepest.len()]));
        }
        assert!(checked(&text).is_ok());
        parse_on_a_small_stack(text);
    }

    #[test]
    fn a_message_of_messages_formats_to_no_more_than_is_shown() {
        let big = "x".repeat(ENTRY_BYTES_MOST - 16);
        let text = format!("big = {big}\napp-name = {}\n", "{big}".repeat(99));
        let file = [(english(), checked(&text).unwrap())];
        let messages = Messages::new(&[], &file);
        assert_eq!(messages.say(APP_NAME, None).unwrap().len(), SAID_MOST);
    }

    #[test]
    fn a_file_on_which_the_fluent_crates_panic_says_nothing() {
        // A character cut apart, and a nested placeable after 100 others.
        let short = "a = {\"\\u0\u{e9}\"}\n";
        let many = format!("big = {}\na = {{{{ big }}}}\n", "{\"x\"}\n ".repeat(100));
        for text in [short.to_owned(), many] {
            let file = [(english(), checked(&text).unwrap())];
            assert_eq!(Messages::new(&[], &file).say("a", None), None, "{text}");
        }
    }

    #[test]
    fn a_chain_of_messages_that_each_nest_is_formatted_on_the_main_threads_stack() {
        let nests = NESTING_MOST - 2;
        let deep = |n| format!("m{n} = {}m{}{}\n", "{".repeat(nests), n + 1, "}".repeat(nests));
        let text: String = (0..200).map(deep).collect::<String>() + "m200 = x\n";
        let text = checked(&text).unwrap();
        // The resolver follows up to 100 references and each nests, so it
        // goes far deeper than the parser does.
        let format = move || Messages::new(&[], &[(english(), text)]).say("m0", None);
        let thread = std::thread::Builder::new().stack_size(8 << 20);
        // It ends in an error, at the hundredth reference.
        assert_eq!(thread.spawn(format).unwrap().join().unwrap(), None);
    }
}
