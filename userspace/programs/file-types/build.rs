// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Builds the system's list of kinds of files into the crate, from
//! `userspace/types` (types(5)), and says that Radix is a `target_os`.
//!
//! It writes `list.rs`, which `src/kinds.rs` takes in and describes. A list
//! that does not read, or that has a word twice, ends the build.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::Path;
use std::{env, fs};

#[path = "src/kinds/form.rs"]
mod form;
#[path = "src/kinds/source.rs"]
mod source;

use form::{EMPTY, slots};
use source::{CLASSES, Row, read};

/// Where the list is, from here.
const TYPES: &str = "../../types";

fn main() {
    // Naming the files keeps Cargo from running this again whenever the
    // newest time among the crate's files differs from its last build's, as
    // it does in a build CI restores (ADR 0928).
    for own in ["build.rs", "src/kinds/form.rs", "src/kinds/source.rs"] {
        println!("cargo::rerun-if-changed={own}");
    }
    for class in CLASSES {
        println!("cargo::rerun-if-changed={TYPES}/{class}.toml");
    }
    println!("cargo::rustc-check-cfg=cfg(target_os, values(\"radix\"))");

    let rows = read(Path::new(TYPES)).unwrap_or_else(|why| panic!("the kinds of files: {why}"));
    let out = env::var_os("OUT_DIR").expect("Cargo names a folder for what is built");
    fs::write(Path::new(&out).join("list.rs"), written(&rows)).expect("the list is written");
}

/// All of one sort, one after the other, each once.
struct Joined<'a> {
    bytes: Vec<u8>,
    places: HashMap<&'a [u8], u32>,
}

impl<'a> Joined<'a> {
    fn new() -> Joined<'a> {
        Joined { bytes: Vec::new(), places: HashMap::new() }
    }

    /// The place of `one`: where it begins, and in the last byte how long it
    /// is.
    fn place(&mut self, one: &'a [u8]) -> u32 {
        *self.places.entry(one).or_insert_with(|| {
            let length = u8::try_from(one.len()).expect("no word of the list is so long");
            let begins = u32::try_from(self.bytes.len()).expect("the list is small");
            assert!(begins < 1 << 24, "the list is small");
            self.bytes.extend(one);
            begins << 8 | u32::from(length)
        })
    }
}

/// `number`, which counts something of the list.
fn small(number: usize) -> u16 {
    u16::try_from(number).ok().filter(|number| *number != EMPTY).expect("the list is small")
}

/// The slots of a table of `words`, each with its number.
fn table(what: &str, words: &[(&str, u16)]) -> Vec<u16> {
    let mut table = vec![EMPTY; (words.len() * 4 / 3 + 1).next_power_of_two()];
    let mut seen = HashMap::new();
    for (word, number) in words {
        let twice = seen.insert(word.to_ascii_lowercase(), number);
        assert!(twice.is_none(), "the {what} {word:?} is in the kinds of files twice");
        let free = slots(word, table.len()).find(|slot| table[*slot] == EMPTY);
        table[free.expect("there are more slots than words")] = *number;
    }
    table
}

/// Words that a kind is found by, each with its number.
type Found<'a> = Vec<(&'a str, u16)>;

/// The words of the kinds, a kind after the other.
struct Words<'a> {
    text: Joined<'a>,
    places: Vec<u32>,
    /// The kind of each.
    of: Vec<u16>,
}

impl<'a> Words<'a> {
    /// Adds `some` of the kind that comes `place`th, and says as Rust which
    /// they are.
    fn part(&mut self, place: usize, some: impl IntoIterator<Item = &'a String>) -> String {
        let begins = self.places.len();
        self.places.extend(some.into_iter().map(|word| self.text.place(word.as_bytes())));
        self.of.resize(self.places.len(), small(place));
        part(begins, self.places.len())
    }

    /// The same for words that a kind is found by, which `found` takes.
    fn part_of(
        &mut self,
        place: usize,
        some: impl IntoIterator<Item = &'a String> + Clone,
        found: &mut Found<'a>,
    ) -> String {
        let numbers = self.places.len()..;
        found.extend(some.clone().into_iter().map(String::as_str).zip(numbers.map(small)));
        self.part(place, some)
    }
}

/// The numbers from `begins` to before `ends`, as Rust.
fn part(begins: usize, ends: usize) -> String {
    format!("Part({}, {})", small(begins), small(ends))
}

/// `places` as Rust.
fn places(places: &[u32]) -> String {
    places.iter().fold(String::new(), |rust, place| rust + &format!("Place({place}),"))
}

/// The list as Rust.
fn written<'a>(rows: &'a [Row]) -> String {
    let mut words = Words { text: Joined::new(), places: Vec::new(), of: Vec::new() };
    let (mut bytes, mut patterns) = (Joined::new(), Vec::new());
    let (mut types, mut endings) = (Found::new(), Found::new());
    let (mut names, mut interpreters) = (Found::new(), Found::new());
    let mut kinds = String::new();
    for (place, row) in rows.iter().enumerate() {
        let own = std::iter::once(&row.name).chain(&row.also);
        let own = words.part_of(place, own, &mut types);
        let its_endings = words.part_of(place, &row.endings, &mut endings);
        words.part_of(place, &row.names, &mut names);
        words.part_of(place, &row.interpreters, &mut interpreters);
        let starts = words.part(place, &row.text);
        let begins = patterns.len();
        patterns.extend(row.bytes.iter().map(|pattern| bytes.place(pattern)));
        let its_patterns = part(begins, patterns.len());

        let (first, rest) = row.class.split_at(1);
        let class = first.to_ascii_uppercase() + rest;
        let acts = row.acts.map_or("None".into(), |acts| format!("Some(Acts::{acts:?})"));
        let mut word = |word: &'a String| words.text.place(word.as_bytes());
        let parent = row.parent.as_ref().map(&mut word);
        let parent = parent.map_or("None".into(), |parent| format!("Some(Place({parent}))"));
        let (says, icon) = (word(&row.words), word(&row.icon));
        kinds += &format!(
            "    Kind {{ place: {place}, class: Class::{class}, acts: {acts}, words: Place({says}), \
             icon: Place({icon}), parent: {parent}, types: {own}, endings: {its_endings}, \
             starts: {starts}, patterns: {its_patterns} }},\n",
        );
    }
    let longest = endings.iter().map(|(ending, _)| ending.len()).max().unwrap_or(0);
    let mut rust = format!(
        "pub(super) static TEXT: &str = {:?};\n\
         pub(super) static BYTES: &[u8] = b\"{}\";\n\
         pub(super) static WORDS: &[Place] = &[{}];\n\
         pub(super) static OF: &[u16] = &{:?};\n\
         pub(super) static PATTERNS: &[Place] = &[{}];\n\
         pub(super) const LONGEST: usize = {longest};\n\
         pub(super) static KINDS: &[Kind] = &[\n{kinds}];\n",
        str::from_utf8(&words.text.bytes).expect("words are text"),
        bytes.bytes.escape_ascii(),
        places(&words.places),
        words.of,
        places(&patterns),
    );
    for (name, what, words) in [
        ("TYPES", "type", types),
        ("ENDINGS", "ending", endings),
        ("NAMES", "name", names),
        ("INTERPRETERS", "interpreter", interpreters),
    ] {
        rust += &format!("pub(super) static {name}: &[u16] = &{:?};\n", table(what, &words));
    }
    rust
}
