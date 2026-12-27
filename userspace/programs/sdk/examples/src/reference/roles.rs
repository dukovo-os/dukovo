// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page "Keys and roles" says what a screen reader calls each element.
//! The examples' tests hold it to that: an element's test names it with
//! [`hold`], and none on the page may go without.

use std::fs;
use std::path::Path;

use dukui::access::Role;
use dukui::testing::TestApp;

const PAGE: &str = include_str!("../../../../../../docs/developer/guides/element-keys.md");

/// Checks that `app` has the element `name` with the role `role`, which a
/// screen reader reads as `read`, and that the page gives it the same role.
pub(super) fn hold(app: &mut TestApp, elements: &[(&str, Role, &str)]) {
    for &(name, role, read) in elements {
        assert_eq!(on_the_page(name), Some(format!("{role:?}")), "the page's role of `{name}`");
        app.expect(role, read);
    }
}

/// The elements of the page's tables with the role of each.
fn rows() -> impl Iterator<Item = (&'static str, &'static str)> {
    PAGE.lines().filter_map(|line| {
        let mut cells = line.strip_prefix("| `")?.split(" | ");
        let element = cells.next()?.strip_suffix('`')?;
        let role = cells.next()?.strip_prefix('`')?.strip_suffix('`')?;
        Some((element, role))
    })
}

fn on_the_page(element: &str) -> Option<String> {
    rows().find(|(name, _)| *name == element).map(|(_, role)| role.to_owned())
}

/// The code of every example.
fn examples(folder: &Path, code: &mut String) {
    for entry in fs::read_dir(folder).expect("the examples' folder") {
        let path = entry.expect("an entry of the examples' folder").path();
        if path.is_dir() {
            examples(&path, code);
        } else {
            code.push_str(&fs::read_to_string(&path).expect("an example"));
        }
    }
}

#[test]
fn every_element_of_the_page_is_held_to_its_role() {
    let mut code = String::new();
    examples(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/reference"), &mut code);
    let elements: Vec<_> = rows().map(|(element, _)| element).collect();
    assert!(elements.len() > 30, "the page's tables were read as {elements:?}");
    for (at, element) in elements.iter().enumerate() {
        assert!(!elements[..at].contains(element), "`{element}` is on the page twice");
        assert!(code.contains(&format!("(\"{element}\", Role::")), "no test holds `{element}`");
    }
}
