// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tables say of a language, as texts to read: merges by it, and the
//! lists and names of real files. `DUKUI_BLESS=1` writes them anew, to be
//! looked at before they are kept.

#![forbid(unsafe_code)]

mod common;

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use code_parser::document::Document;
use code_parser::walk::Untold;
use dukui::merging::{Finding, Names, State, names_after};
use dukui_code_protocol::{ITEMS_MAX, Language};

fn samples(folder: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples").join(folder)
}

/// Holds `told` against the file at `path`.
fn hold(path: &Path, told: &str) {
    if std::env::var_os("DUKUI_BLESS").is_some() {
        std::fs::write(path, told).unwrap();
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default();
    let differs = kept.lines().zip(told.lines()).position(|(kept, told)| kept != told);
    let line = differs.unwrap_or(kept.lines().count().min(told.lines().count()));
    assert!(kept == told, "{}, line {}:\n{told}", path.display(), line + 1);
}

/// The part of an example that begins with `head`.
fn part<'a>(example: &'a str, head: &str) -> &'a str {
    let (_, part) = example.split_once(&format!("--- {head}\n")).expect(head);
    part.find("\n--- ").map_or(part, |end| &part[..=end])
}

/// A file of examples: after `===` what one shows, then the three texts, and
/// what rules made of each place with the text that came out. An open place
/// has the lines from before there.
#[test]
fn each_languages_merges_come_out_as_the_examples_show() {
    for (file, language) in [
        ("rust.txt", Language::Rust),
        ("toml.txt", Language::Toml),
        ("json.txt", Language::Json),
        ("yaml.txt", Language::Yaml),
        ("python.txt", Language::Python),
        ("css.txt", Language::Css),
        ("shell.txt", Language::Shell),
        ("markdown.txt", Language::Markdown),
        ("ini.txt", Language::Ini),
        ("html.txt", Language::Html),
    ] {
        let path = samples("merges").join(file);
        let examples = std::fs::read_to_string(&path).unwrap();
        let mut told = String::new();
        for (number, example) in examples.split("=== ").enumerate() {
            if number == 0 {
                told.push_str(example);
                continue;
            }
            let texts = ["before", "one", "other"].map(|head| part(example, head));
            let merge = common::merged(language, texts);
            let places = (0..merge.places()).map(|place| match merge.state(place) {
                State::Filled { by, .. } => format!("{by:?}"),
                _ => "open".to_owned(),
            });
            let places = places.collect::<Vec<_>>().join(", ");
            let asked = example.split("--- result").next().unwrap();
            let text = String::from_utf8(merge.text_so_far().text).unwrap();
            write!(told, "=== {asked}--- result: {places}\n{text}").unwrap();
            if number < examples.matches("=== ").count() {
                told.push('\n');
            }
        }
        hold(&path, &told);
    }
}

/// The lists with the keys of their items and the names of `text`.
fn told(language: Language, text: &str) -> String {
    let mut document = Document::new(text.into(), 0, language);
    document.finish();
    let structure = document.structure(&mut || false).unwrap();
    let names = document.names(&mut || false).unwrap();
    let line = |at: usize| text[..at].matches('\n').count() + 1;
    let first_line = |text: &str| text.lines().next().unwrap_or_default().to_owned();
    let mut told = format!("errors: {}\n\nlists:\n", structure.errors);
    for list in &structure.lists {
        let order = if list.ordered { "in order" } else { "in any order" };
        let first = line(list.items[0].range.start);
        let separator = list.separator.map_or_default(|sign| format!(" with {sign}"));
        writeln!(told, "  line {first}, {order}{separator}").unwrap();
        for item in &list.items {
            let more =
                if line(item.range.start) < line(item.key.start) { " (and above)" } else { "" };
            writeln!(told, "    {}{more}", first_line(&text[item.key.clone()])).unwrap();
        }
    }
    told.push_str("\ndefines:\n");
    for name in &names.defined {
        let within = match name.within.clone().map(|within| &text[within]) {
            None => " (more than once)".to_owned(),
            Some("") => String::new(),
            Some(within) => format!(" of {within}"),
        };
        writeln!(told, "  {}: {}{within}", line(name.at.start), &text[name.at.clone()]).unwrap();
    }
    told.push_str("\nuses:\n");
    let mut last = 0;
    for at in names.used {
        let line = line(at.start);
        let start = if line == last { " ".to_owned() } else { format!("\n  {line}: ") };
        let start = if last == 0 { start.trim_start_matches('\n') } else { &start };
        write!(told, "{start}{}", &text[at]).unwrap();
        last = line;
    }
    told.trim_end().to_owned() + "\n"
}

#[test]
fn the_lists_and_names_of_real_files_are_those_that_a_person_sees() {
    for (file, language) in [
        ("pairs.rs", Language::Rust),
        ("package.toml", Language::Toml),
        ("disk-errors.json", Language::Json),
        ("alerts-receiver.py", Language::Python),
        ("wireguard.sh", Language::Shell),
        ("decision.md", Language::Markdown),
    ] {
        let path = samples("real").join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        hold(&samples("real").join(format!("{file}.told")), &told(language, &text));
    }
}

fn names(language: Language, text: &str) -> Names {
    let mut document = Document::new(text.into(), 0, language);
    document.finish();
    let told = document.names(&mut || false).unwrap();
    let defined = told.defined.into_iter().map(|name| dukui::merging::Defined {
        name: text[name.at.clone()].to_owned(),
        within: name.within.map(|within| text[within].to_owned()),
        at: name.at,
    });
    let used = told.used.into_iter().map(|at| (text[at.clone()].to_owned(), at));
    Names { defined: defined.collect(), used: used.collect() }
}

/// What there is to say of a merge of one file, or of several.
fn findings<const N: usize>(language: Language, versions: [[&str; N]; 4]) -> Vec<String> {
    let [base, one, other, result] = versions.map(|files| files.map(|text| names(language, text)));
    let says = |finding| match finding {
        Finding::Gone { name, renamed, .. } => {
            format!("{name} is gone, now {}", renamed.as_deref().unwrap_or("nothing"))
        }
        Finding::DefinedTwice { name, .. } => format!("{name} is there twice"),
    };
    names_after(&base, &one, &other, &result).into_iter().map(says).collect()
}

const SHIP: &str = "struct Ship {\n    speed: u8,\n}\n\nimpl Ship {\n    fn sail(&self) {}\n}\n";

#[test]
fn a_name_that_was_renamed_or_removed_and_is_used_in_a_new_place_is_found() {
    let uses = "fn start(ship: &Ship) {\n    ship.sail();\n}\n";
    let uses_more = format!("{uses}\nfn turn(ship: &Ship) {{\n    ship.sail();\n}}\n");
    let (renamed, now) = (SHIP.replace("sail", "go"), uses.replace("sail", "go"));
    let result = uses_more.replacen("sail", "go", 1);
    assert_eq!(
        findings(
            Language::Rust,
            [[SHIP, uses], [&renamed, &now], [SHIP, &uses_more], [&renamed, &result]]
        ),
        ["sail is gone, now go"]
    );
    // A field, which nobody used before.
    let without = SHIP.replace("    speed: u8,\n", "");
    let reads = "fn fast(ship: &Ship) -> bool {\n    ship.speed > 9\n}\n";
    assert_eq!(
        findings(Language::Rust, [[SHIP, ""], [&without, ""], [SHIP, reads], [&without, reads]]),
        ["speed is gone, now nothing"]
    );
    // An import from the same crate means the one that is gone.
    let imports = "use crate::ship::Ship;\n\nfn start(ship: &Ship) {}\n";
    let other = SHIP.replace("Ship", "Boat");
    assert_eq!(
        findings(Language::Rust, [[SHIP, ""], [&other, ""], [SHIP, imports], [&other, imports]]),
        ["Ship is gone, now Boat"]
    );
    // And of a module.
    let (module, caller) = ("def near(a):\n    return a\n", "from lib import near\n\nnear(1)\n");
    let other = module.replace("near", "nearest");
    assert_eq!(
        findings(
            Language::Python,
            [[module, ""], [&other, ""], [module, caller], [&other, caller]]
        ),
        ["near is gone, now nearest"]
    );
}

#[test]
fn a_name_that_both_sides_added_is_found() {
    let both = |language, base: &str, one: &str, other: &str| {
        let sides = [one, other].map(|side| format!("{base}{side}"));
        let result = format!("{base}{one}{other}");
        findings(language, [[base], [&sides[0]], [&sides[1]], [&result]])
    };
    let twice = ["near is there twice"];
    assert_eq!(both(Language::Rust, SHIP, "fn near() {}\n", "fn near(a: u8) {}\n"), twice);
    assert_eq!(both(Language::Python, "a = 1\n", "def near(): pass\n", "def near(): a\n"), twice);
    assert_eq!(both(Language::Toml, "[a]\nb = 1\n", "near = 1\n", "near = 2\n"), twice);
    assert_eq!(both(Language::Yaml, "# One.\na: 1\n", "near: 1\n", "near: 2\n"), twice);
    assert_eq!(both(Language::Shell, "", "near() { :; }\n", "near() { a; }\n"), twice);
}

#[test]
fn where_a_grammar_cannot_tell_nothing_is_said() {
    let quiet = |language, versions: [&str; 4]| {
        assert_eq!(findings(language, versions.map(|text| [text])), [""; 0], "{versions:?}");
    };
    let rust = Language::Rust;
    // An argument has the name of a function that is gone.
    let shadows = "fn b(near: u8) -> u8 {\n    near + near\n}\n";
    let base = "fn near() {}\n\nfn b() {}\n";
    let other = base.replace("fn b() {}\n", shadows);
    quiet(rust, [base, "fn b() {}\n", &other, shadows]);
    // Another type has a method of the same name.
    let both = "struct A;\nimpl A { fn near(&self) {} }\nstruct B;\nimpl B { fn near(&self) {} }\n";
    let one = both.replacen("near", "nearest", 1);
    let uses = "fn c(b: B) {\n    b.near();\n}\n";
    quiet(rust, [both, &one, &format!("{both}{uses}"), &format!("{one}{uses}")]);
    // It is used in words alone, and in a comment.
    let words = "fn b() {\n    // As near does.\n    say(\"near\");\n}\n";
    quiet(rust, [base, "fn b() {}\n", &base.replace("fn b() {}\n", words), words]);
    // Two functions have an argument, and two traits a method, of one name.
    let added = ["fn a(near: u8) {}\n", "fn b(near: u8) {}\n"];
    quiet(rust, ["", added[0], added[1], &added.concat()]);
    let added = [
        "impl From<A> for S {\n    fn from() {}\n}\n",
        "impl From<B> for S {\n    fn from() {}\n}\n",
    ];
    quiet(rust, ["", added[0], added[1], &added.concat()]);
    // One of two is there, by the system that it is made for.
    let added = ["#[cfg(unix)]\nfn near() {}\n", "#[cfg(windows)]\nfn near() {}\n"];
    quiet(rust, ["", added[0], added[1], &added.concat()]);
    // Methods of one type, each under a condition of its own.
    let added = ["A", "B"]
        .map(|bound| format!("impl<T> S<T>\nwhere\n    T: {bound},\n{{\n    fn near() {{}}\n}}\n"));
    quiet(rust, ["", &added[0], &added[1], &added.concat()]);
    // What nothing calls by its name.
    let added = ["const _: () = a();\n", "const _: () = b();\n"];
    quiet(rust, ["", added[0], added[1], &added.concat()]);
    // Another crate has one of the same name.
    for import in ["use far::near;\n", "use ::far::{a, near};\n", "pub use far::{a::near, b};\n"] {
        let uses = format!("{import}\nfn b() {{\n    near();\n}}\n");
        quiet(rust, [base, "fn b() {}\n", &base.replace("fn b() {}\n", &uses), &uses]);
    }
    // One of two documents in one text, or of two lines.
    let added = ["---\nnear: 1\n", "---\nnear: 2\n"];
    quiet(Language::Yaml, ["", added[0], added[1], &added.concat()]);
    let added = ["{\"near\": 1}\n", "{\"near\": 2}\n"];
    quiet(Language::JsonLines, ["", added[0], added[1], &added.concat()]);
    // One of the two holds, by what is found when it runs.
    let added = ["while a:\n    def near(): pass\n", "with b:\n    def near(): pass\n"];
    quiet(Language::Python, ["", added[0], added[1], &added.concat()]);
    // A property and what sets it, and a value given twice.
    let added = ["near = 1\n", "near = 2\n"];
    quiet(Language::Python, ["", added[0], added[1], &added.concat()]);
    let added = ["[[a]]\nnear = 1\n", "[[a]]\nnear = 2\n"];
    quiet(Language::Toml, ["", added[0], added[1], &added.concat()]);
}

/// How many items `text` has, when the look at it may take `patience`.
fn items(language: Language, text: &str, patience: Duration) -> Result<usize, Untold> {
    let mut document = Document::new(text.into(), 0, language);
    document.finish();
    let began = Instant::now();
    let lists = document.structure(&mut || began.elapsed() > patience);
    let names = document.names(&mut || began.elapsed() > patience);
    let late = began.elapsed().saturating_sub(patience);
    assert!(late < Duration::from_secs(5), "{language:?} ends when it is told to: {late:?}");
    if let Ok(names) = names {
        let ends =
            names.defined.last().map(|name| name.at.end).max(names.used.last().map(|at| at.end));
        assert!(ends.unwrap_or(0) <= text.len());
    }
    lists.map(|lists| lists.lists.iter().map(|list| list.items.len()).sum())
}

#[test]
fn a_text_that_means_harm_has_no_answer_or_a_right_one() {
    let none = Err(Untold::TooMuch);
    let (enough, short) = (Duration::from_secs(60), Duration::from_secs(1));
    let many = |count: usize| format!("[{}1]", "1,".repeat(count - 1));
    assert_eq!(items(Language::Json, &many(ITEMS_MAX), enough), Ok(ITEMS_MAX));
    assert_eq!(items(Language::Json, &many(ITEMS_MAX + 1), enough), none);
    assert_eq!(items(Language::Json, &many(100_000), enough), none);
    let keys = (0..100_000).fold(String::new(), |keys, key| keys + &format!("k{key} = 1\n"));
    assert_eq!(items(Language::Toml, &keys, enough), none);
    for brackets in ["[".repeat(1_000_000), "[".repeat(500_000) + &"]".repeat(500_000)] {
        assert!(items(Language::Json, &brackets, short).is_err());
    }
    // 5 MB of what is no code, and of what never ends.
    let _ = items(Language::Rust, &"} ) ]\n\"'x ".repeat(500_000), short);
    let _ = items(Language::Python, &"(\n  a=".repeat(700_000), short);
    assert_eq!(items(Language::Log, "a", short), none);
}
