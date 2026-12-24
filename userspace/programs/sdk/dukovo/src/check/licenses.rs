// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the licenses of an app's crates ask of whoever hands the app out.
//!
//! `dukovo pack` writes the text of each into the bundle
//! ([`app_build::stage::licenses`]). What it cannot mend is a finding: a crate
//! that came without the text its license wants to be carried, and one that
//! may not be in an app whose source is not open.
//!
//! This is no legal advice, and says only what the well known licenses ask
//! for; of any other it says that somebody has to read it.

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
/// program, or for what is needed to link it again.
const OPEN: [&str; 9] =
    ["AGPL-", "CC-BY-SA-", "CECILL-2", "EUPL-", "GPL-", "LGPL-", "OSL-", "RPL-", "SSPL-"];
/// The exceptions to those that let a program link the crate as any other.
const LINKING: [&str; 5] = [
    "Classpath-exception-2.0",
    "GCC-exception-2.0",
    "GCC-exception-3.1",
    "LGPL-3.0-linking-exception",
    "openvpn-openssl-exception",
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
    /// Something this does not know.
    Unknown,
    /// That the app is open.
    Source,
}

impl Asks {
    /// What the license of the SPDX name `name` asks, with `exception`.
    fn of(name: &str, exception: Option<&str>) -> Asks {
        let is = |known: &&str| known.eq_ignore_ascii_case(name);
        let begins = |known: &&str| {
            name.get(..known.len()).is_some_and(|start| start.eq_ignore_ascii_case(known))
        };
        if FREE.iter().any(&is) {
            Asks::Nothing
        } else if CARRIED.iter().any(is) {
            Asks::Text
        } else if OPEN.iter().any(begins) {
            match exception {
                None => Asks::Source,
                Some(exception) if LINKING.contains(&exception) => Asks::Text,
                Some(_) => Asks::Unknown,
            }
        } else {
            Asks::Unknown
        }
    }
}

/// What `expression` asks, by SPDX's rules: of licenses with `OR` between
/// them the app takes the one that asks the least, and `AND` binds it to
/// all. Unknown for one that is not written by them.
fn asks(expression: &str) -> Asks {
    if expression.len() > EXPRESSION_MOST {
        return Asks::Unknown;
    }
    // Cargo's older way of writing a choice.
    let spaced = expression.replace('/', " OR ").replace('(', " ( ").replace(')', " ) ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut left = &words[..];
    match any(&mut left) {
        Some(asks) if left.is_empty() => asks,
        _ => Asks::Unknown,
    }
}

/// Reads licenses with `OR` between them off the start of `words`.
fn any(words: &mut &[&str]) -> Option<Asks> {
    let mut least = all(words)?;
    while take(words, "OR") {
        least = least.min(all(words)?);
    }
    Some(least)
}

/// Reads licenses with `AND` between them.
fn all(words: &mut &[&str]) -> Option<Asks> {
    let mut most = one(words)?;
    while take(words, "AND") {
        most = most.max(one(words)?);
    }
    Some(most)
}

/// Reads a license with its exception, or an expression in parentheses.
fn one(words: &mut &[&str]) -> Option<Asks> {
    if take(words, "(") {
        let asks = any(words)?;
        return take(words, ")").then_some(asks);
    }
    let name = next(words)?;
    if ["AND", "OR", "WITH", ")"].contains(&name) {
        return None;
    }
    let exception = if take(words, "WITH") { Some(next(words)?) } else { None };
    Some(Asks::of(name.trim_end_matches('+'), exception))
}

fn next<'w>(words: &mut &[&'w str]) -> Option<&'w str> {
    let (first, rest) = words.split_first()?;
    *words = rest;
    Some(first)
}

/// Whether the next of `words` is `word`, which is taken then.
fn take(words: &mut &[&str], word: &str) -> bool {
    let is = words.first() == Some(&word);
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

/// Whether an app under `license` is one whose source nobody is promised.
fn is_closed(license: &str) -> bool {
    license.is_empty() || license.starts_with("LicenseRef-")
}

/// The findings of the crates in the program of the package `app`, which is
/// under `license`.
fn found(metadata: &Value, app: &str, license: &str) -> Result<Vec<Finding>> {
    let (mut bare, mut unread, mut open) = (Vec::new(), Vec::new(), Vec::new());
    for krate in stage::crates(metadata, app)? {
        // One from a folder is the developer's own.
        if krate["source"].is_null() {
            continue;
        }
        let word = |key: &str| krate[key].as_str().unwrap_or_default();
        let (name, expression) = (format!("{} {}", word("name"), word("version")), word("license"));
        let has_text = !stage::license_files(krate)?.is_empty();
        match asks(expression) {
            Asks::Nothing => {}
            Asks::Text if has_text => {}
            Asks::Text => bare.push(format!("{name} ({expression})")),
            Asks::Unknown if expression.is_empty() => {
                unread.push(format!("{name} ({})", if has_text { "its own" } else { "none" }));
            }
            Asks::Unknown => unread.push(format!("{name} ({expression})")),
            Asks::Source => open.push(format!("{name} ({expression})")),
        }
    }
    let mut findings = Vec::new();
    if !open.is_empty() && is_closed(license) {
        let what = format!(
            "the app does not say that it is open, and holds what only an open app may: {}",
            listed(&open)
        );
        findings.push(Finding::new(Level::Error, "licenses", what).fixed_by(
            "Give the app a license that goes with it, as `license = \"..\"` in Cargo.toml,\n\
             or use another crate.",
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
            ("MIT AND LGPL-2.1-or-later", Asks::Source),
            ("Apache-2.0 WITH LLVM-exception", Asks::Nothing),
            ("GPL-3.0-only WITH GCC-exception-3.1", Asks::Text),
            ("GPL-2.0-only WITH a-name-of-its-own", Asks::Unknown),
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
            assert_eq!((found.len(), found[0].level), (1, Level::Error));
            assert!(found[0].message.contains("strict 2.0.0"), "{found:?}");
        }
        assert_eq!(found_in("open", &crates, "GPL-3.0-or-later"), []);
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
