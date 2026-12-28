// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen reader calls each element, and what it does with the keys.
//! The guide "Keys and roles" says it for all of them in its tables, whose
//! roles the examples' tests check; the page of each element says its own
//! row again.

use std::collections::BTreeMap;

use crate::site;
use crate::{Ctx, Result};

/// The guide with the tables, and its place on the site.
const GUIDE: &str = "docs/developer/guides/element-keys.md";
const PLACE: &str = "guides/element-keys";

/// The section of each element's page, by the page's title.
#[derive(Debug, Default)]
pub struct Roles(BTreeMap<String, String>);

impl Roles {
    pub fn read(ctx: &Ctx) -> Result<Roles> {
        Ok(Roles::of(&site::read(ctx, GUIDE.as_ref())?))
    }

    /// Reads the tables of `guide` whose first column is headed "Element".
    fn of(guide: &str) -> Roles {
        let mut sections = BTreeMap::new();
        let mut about = None;
        for line in guide.lines() {
            let row = line.strip_prefix("| ").and_then(|line| line.strip_suffix(" |"));
            let cells: Vec<&str> = row.into_iter().flat_map(|row| row.split(" | ")).collect();
            match (cells.as_slice(), about) {
                (["Element", _, third], _) => about = Some(*third),
                ([], _) => about = None,
                ([element, role, words], Some(about)) if element.starts_with('`') => {
                    let role = role.trim_matches('`');
                    let section = format!(
                        "## Keys and screen readers\n\nA screen reader and a test know it as \
                         `Role::{role}`.\n\n**{about}:** {words}\n\n[Keys and roles](page:{PLACE}) \
                         has the same for every element.\n\n"
                    );
                    sections.insert(element.trim_matches('`').to_string(), section);
                }
                _ => {}
            }
        }
        Roles(sections)
    }

    /// The section for the page called `title`, or nothing.
    pub fn section(&self, title: &str) -> &str {
        self.0.get(title).map_or("", String::as_str)
    }

    pub fn elements(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_has_the_words_of_its_row() {
        let roles = Roles::of(
            "| Keys | What they do |\n| --- | --- |\n| `Tab` | goes on |\n\n\
             | Element | Role | Keys |\n| --- | --- | --- |\n\
             | `button` | `Button` | Enter presses it |\n\n\
             | Element | Role | What is read |\n| --- | --- | --- |\n\
             | `status_bar!` | `StatusBar` | What is in it |\n",
        );
        assert_eq!(roles.elements().collect::<Vec<_>>(), ["button", "status_bar!"]);
        let button = roles.section("button");
        assert!(button.contains("`Role::Button`.\n\n**Keys:** Enter presses it\n\n"), "{button}");
        assert!(roles.section("status_bar!").contains("**What is read:** What is in it"));
        assert_eq!(roles.section("row!"), "");
    }
}
