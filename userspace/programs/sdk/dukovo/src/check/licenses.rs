// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the licenses of an app's crates ask of whoever hands the app out.
//!
//! `dukovo pack` writes the text of each into the bundle
//! ([`app_build::stage::licenses`]). What it cannot mend is a finding: a crate
//! that came without the text its license wants to be carried, and one that
//! may not be in an app whose source is not open, or only if that can be
//! linked again. A crate that is a macro runs in the compiler, and neither it
//! nor what it alone uses is looked at.
//!
//! All of it is advice, and keeps no app from being packed: whoever hands the
//! app to nobody owes nothing, and who holds the rights to a crate may have
//! given its use to a developer under other terms. Nor is it legal advice: it
//! says only what the well known licenses ask for, and of any other that
//! somebody has to read it.

use app_build::{Result, stage};
use serde_json::Value;

use super::{Finding, Level, Read};
use crate::{pack, work};

/// The licenses that ask for nothing which a bundle is without. The text of
/// Apache-2.0 is in every one, with Rust's own libraries, and where the source
/// of a crate under MPL-2.0 is follows from its name and version.
const FREE: [&str; 9] =
    ["0BSD", "Apache-2.0", "BSL-1.0", "CC0-1.0", "MIT-0", "MPL-2.0", "Unlicense", "WTFPL", "Zlib"];
/// Those that ask for their text, with the names of whoever holds the
/// copyright.
const CARRIED: [&str; 23] = [
    "AFL-3.0",
    "Apache-1.1",
    "Artistic-2.0",
    "BSD-1-Clause",
    "BSD-2-Clause",
    "BSD-2-Clause-Patent",
    "BSD-3-Clause",
    "BSD-3-Clause-Clear",
    "CC-BY-3.0",
    "CC-BY-4.0",
    "CDDL-1.0",
    "CDDL-1.1",
    "CDLA-Permissive-2.0",
    "EPL-2.0",
    "ISC",
    "MIT",
    "NCSA",
    "OFL-1.1",
    "OpenSSL",
    "PSF-2.0",
    "Python-2.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
];
/// What the names begin with of those that ask for the source of the whole
/// program. What lawyers do not agree on, such as whether a program that links
/// a crate under the EUPL or the OSL is made from it, is none of these.
const OPEN: [&str; 5] = ["AGPL-", "CECILL-2", "GPL-", "RPL-", "SSPL-"];
/// The same of those that ask only that a person can link the program again,
/// with a version of the crate of their own.
const RELINKED: &str = "LGPL-";
/// The exceptions to both that let a program link the crate as any other.
const LINKING: [&str; 4] = [
    "Classpath-exception-2.0",
    "GCC-exception-2.0",
    "GCC-exception-3.1",
    "LGPL-3.0-linking-exception",
];
/// The longest expression that is read: ten times the longest on crates.io.
const EXPRESSION_MOST: usize = 1000;
/// The crates a finding names. It counts the others.
const NAMED_MOST: usize = 8;

/// What a license asks of an app that holds the crate, from the least.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Asks {
    Nothing,
    /// That its text is carried.
    Text,
    /// That the program can be linked again.
    Relinking,
    /// Something this does not know.
    Unknown,
    /// That the app is open.
    Source,
}

impl Asks {
    /// What the license of the SPDX name `name` asks, with `exception`.
    fn of(name: &str, exception: Option<&str>) -> Asks {
        let is = |known: &&str| known.eq_ignore_ascii_case(name);
        let begins = |known: &str| {
            name.get(..known.len()).is_some_and(|start| start.eq_ignore_ascii_case(known))
        };
        if FREE.iter().any(&is) {
            Asks::Nothing
        } else if CARRIED.iter().any(is) {
            Asks::Text
        } else if begins(RELINKED) || OPEN.iter().any(|open| begins(open)) {
            let links =
                |exception: &str| LINKING.iter().any(|known| known.eq_ignore_ascii_case(exception));
            match exception {
                None if begins(RELINKED) => Asks::Relinking,
                None => Asks::Source,
                Some(exception) if links(exception) => Asks::Text,
                Some(_) => Asks::Unknown,
            }
        } else {
            Asks::Unknown
        }
    }
}

/// What `expression` asks. Unknown for one that is not written by SPDX's
/// rules.
fn asks(expression: &str) -> Asks {
    least(expression, &Asks::of).unwrap_or(Asks::Unknown)
}

/// What `of` gives for each license of `expression`, with its exception, as
/// one, by SPDX's rules: of licenses with `OR` between them whoever takes the
/// crate has the choice, and so the least, and `AND` binds them to all. None
/// for what is no such expression.
fn least<T: Ord>(expression: &str, of: &dyn Fn(&str, Option<&str>) -> T) -> Option<T> {
    if expression.len() > EXPRESSION_MOST {
        return None;
    }
    // Cargo's older way of writing a choice.
    let spaced = expression.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut left = &words[..];
    any(&mut left, of).filter(|_| left.is_empty())
}

/// Reads licenses with `OR` between them off the start of `words`.
fn any<T: Ord>(words: &mut &[&str], of: &dyn Fn(&str, Option<&str>) -> T) -> Option<T> {
    let mut least = all(words, of)?;
    while take(words, "OR") {
        least = least.min(all(words, of)?);
    }
    Some(least)
}

/// Reads licenses with `AND` between them.
fn all<T: Ord>(words: &mut &[&str], of: &dyn Fn(&str, Option<&str>) -> T) -> Option<T> {
    let mut most = one(words, of)?;
    while take(words, "AND") {
        most = most.max(one(words, of)?);
    }
    Some(most)
}

/// Reads a license with its exception, or an expression in parentheses.
fn one<T: Ord>(words: &mut &[&str], of: &dyn Fn(&str, Option<&str>) -> T) -> Option<T> {
    if take(words, "(") {
        let inside = any(words, of)?;
        return take(words, ")").then_some(inside);
    }
    let name = next(words)?;
    if ["AND", "OR", "WITH", ")"].iter().any(|word| word.eq_ignore_ascii_case(name)) {
        return None;
    }
    let exception = if take(words, "WITH") { Some(next(words)?) } else { None };
    Some(of(name.trim_end_matches('+'), exception))
}

fn next<'w>(words: &mut &[&'w str]) -> Option<&'w str> {
    let (first, rest) = words.split_first()?;
    *words = rest;
    Some(first)
}

/// Whether the next of `words` is `word`, large or small, which is taken
/// then.
fn take(words: &mut &[&str], word: &str) -> bool {
    let is = words.first().is_some_and(|next| next.eq_ignore_ascii_case(word));
    if is {
        *words = &words[1..];
    }
    is
}

/// What is wrong with the licenses of the crates of the app `read`, which
/// `ready` builds.
///
/// # Errors
///
/// If Cargo does not say which crates there are, or a crate's folder does
/// not read.
pub(super) fn look(read: &Read, ready: &work::Ready) -> Result<Vec<Finding>> {
    let metadata = pack::metadata(&mut ready.cargo().metadata())?;
    let license = read.manifest.as_deref().map_or_else(String::new, license_of);
    found(&metadata, &ready.package.name, &license)
}

/// The license a manifest has.
fn license_of(manifest: &str) -> String {
    let manifest: Value = serde_json::from_str(manifest).unwrap_or_default();
    manifest["license"].as_str().unwrap_or_default().to_string()
}

/// Whether an app under `license` is one whose source nobody is promised:
/// every choice there is holds a license of the publisher's own.
fn is_closed(license: &str) -> bool {
    least(license, &|name, _| name.starts_with("LicenseRef-")).unwrap_or(true)
}

/// Whether a crate of `cargo metadata` runs in the compiler, as a macro does,
/// and is no part of the program.
fn is_macro(krate: &Value) -> bool {
    let targets = krate["targets"].as_array().into_iter().flatten();
    let mut kinds = targets.filter_map(|target| target["kind"].as_array()).flatten();
    kinds.any(|kind| kind == "proc-macro")
}

/// The findings of the crates in the program of the package `app`, which is
/// under `license`.
fn found(metadata: &Value, app: &str, license: &str) -> Result<Vec<Finding>> {
    let (mut bare, mut unread) = (Vec::new(), Vec::new());
    let (mut open, mut relinked) = (Vec::new(), Vec::new());
    for krate in stage::crates(metadata, app, &is_macro)? {
        // One from a folder is the developer's own.
        if krate["source"].is_null() {
            continue;
        }
        let word = |key: &str| krate[key].as_str().unwrap_or_default();
        let (name, expression) = (format!("{} {}", word("name"), word("version")), word("license"));
        let has_text = !stage::license_files(krate)?.is_empty();
        let asked = asks(expression);
        if !has_text && !matches!(asked, Asks::Nothing | Asks::Unknown) {
            bare.push(format!("{name} ({expression})"));
        }
        match asked {
            Asks::Nothing | Asks::Text => {}
            Asks::Unknown if expression.is_empty() => {
                unread.push(format!("{name} ({})", if has_text { "its own" } else { "none" }));
            }
            Asks::Unknown => unread.push(format!("{name} ({expression})")),
            Asks::Relinking => relinked.push(format!("{name} ({expression})")),
            Asks::Source => open.push(format!("{name} ({expression})")),
        }
    }
    let mut findings = Vec::new();
    if !open.is_empty() && is_closed(license) {
        let what = format!(
            "the license wants whoever gets the app to get its source, and the app does not say \
             that it is open: {}",
            listed(&open)
        );
        findings.push(Finding::new(Level::Advice, "licenses", what).fixed_by(
            "Give the app a license that goes with it, as `license = \"..\"` in Cargo.toml,\n\
             or use another crate, unless you give the app to nobody or may use the crate\n\
             under other terms.",
        ));
    }
    if !relinked.is_empty() && is_closed(license) {
        let what = format!(
            "the license wants that whoever has the app can link it with a version of \
             their own of these: {}",
            listed(&relinked)
        );
        findings.push(Finding::new(Level::Advice, "licenses", what).fixed_by(
            "Offer the app's object files too, or give it an open license, as\n\
             `license = \"..\"` in Cargo.toml, or use another crate.",
        ));
    }
    if !bare.is_empty() {
        let what = format!(
            "the license wants its text in the bundle, and these came without it: {}",
            listed(&bare)
        );
        findings.push(Finding::new(Level::Advice, "licenses", what).fixed_by(
            "Put the text of each, from where the crate is developed, in a file of a\n\
             folder that `[files]` in bundle.toml names.",
        ));
    }
    if !unread.is_empty() {
        let what =
            format!("somebody has to read whether the app may hold these: {}", listed(&unread));
        findings.push(
            Finding::new(Level::Advice, "licenses", what)
                .fixed_by("Their licenses are none that this knows."),
        );
    }
    Ok(findings)
}

/// `crates` in a list that names the first few.
fn listed(crates: &[String]) -> String {
    let named = crates.iter().take(NAMED_MOST).cloned().collect::<Vec<_>>().join(", ");
    match crates.len().checked_sub(NAMED_MOST) {
        Some(more @ 1..) => format!("{named} and {more} more"),
        _ => named,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_expression_asks_what_the_choice_that_asks_the_least_does() {
        for (expression, asked) in [
            ("MIT", Asks::Text),
            ("MIT OR Apache-2.0", Asks::Nothing),
            ("MIT/Unlicense", Asks::Nothing),
            ("(MIT OR Apache-2.0) AND Unicode-3.0", Asks::Text),
            ("GPL-3.0-only OR MIT", Asks::Text),
            ("GPL-2.0+", Asks::Source),
            ("MIT AND LGPL-2.1-or-later", Asks::Relinking),
            ("LGPL-3.0-only OR LicenseRef-Paid", Asks::Relinking),
            ("LGPL-3.0-only WITH LGPL-3.0-linking-exception", Asks::Text),
            ("GPL-3.0-only OR LicenseRef-Paid", Asks::Unknown),
            ("Apache-2.0 WITH LLVM-exception", Asks::Nothing),
            ("GPL-3.0-only WITH GCC-exception-3.1", Asks::Text),
            ("GPL-2.0-only WITH a-name-of-its-own", Asks::Unknown),
            ("GPL-2.0-only WITH openvpn-openssl-exception", Asks::Unknown),
            ("gpl-2.0-only with classpath-exception-2.0", Asks::Text),
            ("mit or gpl-3.0-only", Asks::Text),
            ("EUPL-1.2", Asks::Unknown),
            ("CC-BY-SA-4.0", Asks::Unknown),
            ("MIT AND BSD-3-Clause OR GPL-2.0-only", Asks::Text),
            ("LicenseRef-Mine", Asks::Unknown),
        ] {
            assert_eq!(asks(expression), asked, "{expression}");
        }
    }

    #[test]
    fn what_is_no_expression_has_to_be_read_by_somebody() {
        let deep = "(".repeat(EXPRESSION_MOST + 1);
        for expression in
            ["", "MIT OR", "(MIT", "MIT)", "MIT Apache-2.0", "AND", "MIT WITH", &*deep]
        {
            assert_eq!(asks(expression), Asks::Unknown, "{expression}");
        }
    }

    /// What `cargo metadata` says of an app with these crates, each with its
    /// license, whether a file of its folder has the text, and whether it is
    /// from a registry.
    fn metadata(name: &str, crates: &[(&str, &str, bool, bool)]) -> (std::path::PathBuf, Value) {
        let folder =
            std::env::temp_dir().join(format!("dukovo-licenses-{name}-{}", std::process::id()));
        let mut packages = vec![json!({ "id": "app", "name": "app", "version": "1.0.0" })];
        let mut deps = Vec::new();
        for (name, license, has_text, is_fetched) in crates {
            let of = folder.join(name);
            std::fs::create_dir_all(&of).unwrap();
            if *has_text {
                std::fs::write(of.join("LICENSE"), "text").unwrap();
            }
            let source = is_fetched.then_some("registry+x");
            let license = Some(*license).filter(|license| !license.is_empty());
            packages.push(json!({ "id": name, "name": name, "version": "2.0.0", "source": source,
                "license": license, "manifest_path": of.join("Cargo.toml") }));
            deps.push(json!({ "pkg": name, "dep_kinds": [{ "kind": null }] }));
        }
        let nodes = json!([{ "id": "app", "deps": deps }]);
        let metadata = json!({ "packages": packages, "workspace_members": ["app"],
                               "resolve": { "nodes": nodes } });
        (folder, metadata)
    }

    fn found_in(name: &str, crates: &[(&str, &str, bool, bool)], license: &str) -> Vec<Finding> {
        let (folder, metadata) = metadata(name, crates);
        let found = found(&metadata, "app", license).unwrap();
        let _ = std::fs::remove_dir_all(folder);
        found
    }

    #[test]
    fn a_crate_without_the_text_its_license_wants_carried_is_advice() {
        let crates = [
            ("bare", "MIT", false, true),
            ("whole", "MIT", true, true),
            ("either", "MIT OR Apache-2.0", false, true),
            ("mine", "", false, false),
        ];
        let found = found_in("bare", &crates, "");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].level, Level::Advice);
        assert!(found[0].message.ends_with("without it: bare 2.0.0 (MIT)"), "{found:?}");
    }

    #[test]
    fn only_an_open_app_holds_a_crate_that_asks_for_that() {
        let crates = [("strict", "GPL-3.0-or-later", true, true)];
        for closed in ["", "LicenseRef-Proprietary"] {
            let found = found_in("closed", &crates, closed);
            assert_eq!((found.len(), found[0].level), (1, Level::Advice));
            assert!(
                found[0].message.ends_with("open: strict 2.0.0 (GPL-3.0-or-later)"),
                "{found:?}"
            );
        }
        for open in ["GPL-3.0-or-later", "LicenseRef-Paid OR GPL-3.0-only"] {
            assert_eq!(found_in("open", &crates, open), [], "{open}");
        }
    }

    #[test]
    fn a_crate_that_a_closed_app_may_hold_so_it_can_be_linked_again_is_advice() {
        let crates = [("shared", "LGPL-2.1-only", true, true)];
        let found = found_in("linked", &crates, "");
        assert_eq!((found.len(), found[0].level), (1, Level::Advice));
        assert!(found[0].message.ends_with("shared 2.0.0 (LGPL-2.1-only)"), "{found:?}");
        assert_eq!(found_in("linked-open", &crates, "MIT"), []);
    }

    #[test]
    fn what_runs_in_the_compiler_alone_is_no_part_of_the_app() {
        let crates = [("derive", "GPL-3.0-only", false, true), ("parser", "MIT", false, true)];
        let (folder, mut metadata) = metadata("macro", &crates);
        metadata["packages"][1]["targets"] = json!([{ "kind": ["proc-macro"] }]);
        // The macro alone uses the parser.
        let nodes = &mut metadata["resolve"]["nodes"];
        let parser = nodes[0]["deps"].as_array_mut().unwrap().remove(1);
        nodes.as_array_mut().unwrap().push(json!({ "id": "derive", "deps": [parser] }));
        let found = found(&metadata, "app", "").unwrap();
        let _ = std::fs::remove_dir_all(folder);
        assert_eq!(found, []);
    }

    #[test]
    fn an_app_is_closed_when_no_choice_of_its_license_is_open() {
        for (license, closed) in [
            ("", true),
            ("LicenseRef-Proprietary", true),
            ("LicenseRef-Mine AND MIT", true),
            ("LicenseRef-Mine OR LicenseRef-Paid", true),
            ("LicenseRef-Mine OR AGPL-3.0-only", false),
            ("MIT", false),
        ] {
            assert_eq!(is_closed(license), closed, "{license}");
        }
    }

    #[test]
    fn a_license_that_is_not_known_is_for_somebody_to_read() {
        let crates = [
            ("odd", "LicenseRef-Odd", true, true),
            ("none", "", false, true),
            ("file", "", true, true),
        ];
        let found = found_in("odd", &crates, "MIT");
        assert_eq!((found.len(), found[0].level), (1, Level::Advice));
        let end = "file 2.0.0 (its own), none 2.0.0 (none), odd 2.0.0 (LicenseRef-Odd)";
        assert!(found[0].message.ends_with(end), "{found:?}");
    }

    #[test]
    fn a_long_list_names_the_first_and_counts_the_rest() {
        let crates: Vec<_> = (0..NAMED_MOST + 2).map(|n| format!("c{n}")).collect();
        assert!(listed(&crates).ends_with("c7 and 2 more"));
        assert_eq!(listed(&crates[..2]), "c0, c1");
    }
}
