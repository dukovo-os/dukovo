// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The public test suites of JSON, TOML and YAML: what each says a reader
//! takes and refuses, the checks take and refuse, but for the files listed
//! here with their reasons.
//!
//! - `suites/json`: `test_parsing` of nst/JSONTestSuite at 1ef36fa01286
//!   (MIT).
//! - `suites/toml`: the TOML 1.1 list of toml-lang/toml-test at
//!   96fd088448ec (MIT), its `.toml` files.
//! - `suites/yaml`: the inputs of yaml/yaml-test-suite's data branch at
//!   6ad3d2c62885 (MIT), sorted into `valid` and `invalid`.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use text_checks::{Kind, Severity, check};

/// Whether the checks take `bytes` as a file of `kind` that its reader
/// reads. A file that is not UTF-8 is refused before any check: the editor
/// reads none of it as text of this kind.
fn takes(kind: Kind, bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let findings = check(text, kind, None, &|| false);
    findings.listed.iter().all(|finding| finding.severity != Severity::Mistake)
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).expect("the suite's folder") {
        let path = entry.expect("a suite's file").path();
        if path.is_dir() {
            files.extend(self::files(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn suite(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/suites").join(name)
}

/// Runs the files of a suite, where `right` says what each should come to,
/// and holds the ones that differ to `listed`.
fn run(name: &str, kind: Kind, right: fn(&Path) -> Option<bool>, listed: &[(&str, &str)]) {
    let folder = suite(name);
    let mut differ = Vec::new();
    let mut count = 0;
    for path in files(&folder) {
        let Some(right) = right(&path) else {
            continue;
        };
        count += 1;
        let bytes = std::fs::read(&path).expect("a suite's file");
        if takes(kind, &bytes) != right {
            let short = path.strip_prefix(&folder).expect("a file of the suite");
            differ.push(short.to_string_lossy().into_owned());
        }
    }
    assert!(count > 90, "{count} files of {name}");
    let expected: Vec<&str> = listed.iter().map(|(file, _)| *file).collect();
    assert_eq!(differ, expected);
}

#[test]
fn json_takes_and_refuses_what_its_suite_says() {
    // `y_` must be taken, `n_` refused, and `i_` is for a reader to choose.
    let right = |path: &Path| match path.file_name()?.to_str()?.get(..2)? {
        "y_" => Some(true),
        "n_" => Some(false),
        _ => None,
    };
    run("json", Kind::Json, right, &[]);
}

#[test]
fn toml_takes_and_refuses_what_its_suite_says() {
    let right = |path: &Path| {
        if path.extension()? != "toml" {
            return None;
        }
        Some(path.components().any(|part| part.as_os_str() == "valid"))
    };
    run("toml", Kind::Toml, right, &[]);
}

#[test]
fn yaml_takes_and_refuses_what_its_suite_says() {
    let right = |path: &Path| {
        if path.extension()? != "yaml" {
            return None;
        }
        Some(path.parent()?.ends_with("valid"))
    };
    // 2JQS has two entries with no key. The suite reads syntax alone; YAML
    // has each key once, and no key is one.
    let listed = [("valid/2JQS.yaml", "a key twice")];
    run("yaml", Kind::Yaml, right, &listed);
}
