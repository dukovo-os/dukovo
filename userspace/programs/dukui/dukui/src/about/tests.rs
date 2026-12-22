// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::time::Duration;

use super::*;
use crate::access::Role;
use crate::style::Scheme;
use crate::testing::{TestApp, TestFolder, Variants};
use crate::window_tree::env::Direction;

const MANIFEST: &str = r#"{
    "manifest_version": 1,
    "id": "org.example.notes",
    "name": "Notes",
    "summary": "Keeps what you write down",
    "version": "1.2.0",
    "publisher": { "name": "Example, Inc." },
    "license": "MIT",
    "homepage": "https://example.org/notes",
    "support": "help@example.org",
    "requires_os": "1.0",
    "architectures": ["x86_64"],
    "programs": { "notes": { "path": { "x86_64": "bin/notes" } } }
}"#;

const DOCUMENT: &str = "\
SPDXVersion: SPDX-2.3

PackageName: org.example.notes
PackageVersion: 1.2.0
PackageLicenseDeclared: MIT

PackageName: regex
PackageVersion: 1.11.1
PackageLicenseDeclared: MIT OR Apache-2.0
PackageComment: <text>From crates.io. Notices: licenses/notices/regex-1.11.1.</text>

PackageName: tables
PackageLicenseDeclared: Unicode-3.0
";

/// A folder of a test's own.
fn folder() -> TestFolder {
    TestApp::showing(About::new(Facts::of_system(Text::verbatim("Notes")))).test_folder()
}

/// The app's bundle as its build leaves it, in `folder`.
fn bundle(folder: &TestFolder) -> Facts {
    folder.file("sbom.spdx", DOCUMENT);
    folder.file("licenses/texts/MIT.txt", "Permission is hereby granted");
    folder.file("licenses/texts/Apache-2.0.txt", "Apache License");
    folder.file("licenses/notices/regex-1.11.1/LICENSE-MIT", "Copyright (c) 2014 The Rust Project");
    let manifest = manifest::bundle::from_json(MANIFEST).unwrap();
    Facts::of_bundle(None, folder.path(), &manifest)
}

#[test]
fn it_says_what_the_manifest_says_and_lists_what_the_app_was_built_from() {
    let folder = folder();
    let mut app = TestApp::showing(About::new(bundle(&folder)));
    assert_eq!(app.window(0).title(), "About \u{2068}Notes\u{2069}");
    app.expect(Role::Heading, "Notes");
    for line in [
        "Version 1.2.0",
        "Keeps what you write down",
        "Published by Example, Inc.",
        "License: MIT",
        "Website: https://example.org/notes",
        "Support: help@example.org",
    ] {
        app.expect(Role::Label, line);
    }
    app.click(Role::Button, "Licenses");
    app.settle();
    app.expect(Role::ListItem, "org.example.notes 1.2.0");
    app.expect(Role::ListItem, "tables");
    app.double_click(Role::ListItem, "regex 1.11.1");
    app.settle();
    app.expect(Role::Label, "License: MIT OR Apache-2.0");
    let shown = app.find(Role::TextField, "regex 1.11.1").value();
    let order = ["Copyright (c) 2014", "Permission is hereby granted", "Apache License"];
    let places = order.map(|text| shown.find(text).expect(text));
    assert!(places.is_sorted(), "{shown}");
    // What is shown is for reading.
    app.press("Alt+Left");
    app.double_click(Role::ListItem, "tables");
    app.settle();
    app.expect(Role::Label, "The app came with no text for this component.");
}

#[test]
fn golden_about_and_its_licenses() {
    let folder = folder();
    let mut app = TestApp::showing(About::new(bundle(&folder)));
    app.resize(440, 440);
    let light = Variants::one(Scheme::Light, 100, Direction::LeftToRight);
    app.snapshot_in("about", light);
    app.click(Role::Button, "Licenses");
    app.settle();
    app.advance(Duration::from_secs(1));
    app.snapshot_in("about-licenses", light);
}

#[test]
fn licenses_that_cannot_be_read_say_why() {
    let folder = folder();
    let facts = bundle(&folder);
    std::fs::remove_file(folder.path().join("sbom.spdx")).unwrap();
    let mut app = TestApp::showing(About::new(facts));
    app.click(Role::Button, "Licenses");
    app.settle();
    let _ = app.find_containing(Role::Label, "The licenses could not be read");
}
