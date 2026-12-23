// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The head of a skill's `SKILL.md`: the lines between two `---` that name
//! the skill, say what it is for and list the tools it may use.
//!
//! An AI client reads the head as YAML and gives the skill the tools it
//! lists without asking again, so what it may say is decided here: the
//! bundle build holds each skill to it, and actionsd reads a skill again
//! when it serves one. Of YAML the head has only `key: value` on one line,
//! plain or in quotation marks, so that no two readers read it two ways,
//! and only the keys of the Agent Skills format: some clients run what
//! other keys name.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::actions::{DESCRIPTION_MAX, check_description, is_kebab};
use crate::unseen::hides_characters;

/// The keys of a skill's head.
const KEYS: [&str; 6] =
    ["name", "description", "license", "compatibility", "metadata", "allowed-tools"];

/// The line before and after the head.
const FENCE: &str = "---";

/// What the head of a `SKILL.md` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// The skill's name, which is its folder's.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// The tools its host lets it use without asking.
    pub allowed_tools: Vec<String>,
}

impl Head {
    /// Reads the head of `text`, a whole `SKILL.md`.
    ///
    /// # Errors
    ///
    /// What is wrong with it, with the number of the line.
    pub fn read(text: &str) -> Result<Head, String> {
        let mut lines = text.lines().zip(1..);
        if lines.next().is_none_or(|(line, _)| line != FENCE) {
            return Err(format!(
                "it does not begin with a line {FENCE}, then its name and description"
            ));
        }
        let mut values: [Option<String>; KEYS.len()] = [const { None }; KEYS.len()];
        let mut in_metadata = false;
        for (line, number) in lines {
            if line == FENCE {
                return Head::of(values);
            }
            // The one key that holds a table, whose rows no client gives a
            // meaning to.
            if in_metadata && line.starts_with("  ") {
                continue;
            }
            let read = line.split_once(':').and_then(|(key, value)| {
                Some((KEYS.iter().position(|known| *known == key)?, value))
            });
            let Some((key, value)) = read else {
                return Err(format!(
                    "line {number} is not one of {}, `:` and its value on the same line",
                    KEYS.join(", ")
                ));
            };
            in_metadata = KEYS[key] == "metadata";
            let value = scalar(value).map_err(|why| format!("line {number}: {why}"))?;
            if values[key].replace(value).is_some() {
                return Err(format!("line {number} gives {} a second time", KEYS[key]));
            }
        }
        Err(format!("its head has no end: a line {FENCE} closes it"))
    }

    fn of(values: [Option<String>; KEYS.len()]) -> Result<Head, String> {
        let [name, description, _, _, _, tools] = values;
        let given = |value: Option<String>, key: &str| {
            value.filter(|value| !value.is_empty()).ok_or(format!("its head has no {key}"))
        };
        let description = given(description, "description")?;
        check_description(&description, DESCRIPTION_MAX)?;
        let allowed_tools = tools.unwrap_or_default();
        Ok(Head {
            name: given(name, "name")?,
            description,
            allowed_tools: allowed_tools
                .split([' ', ','])
                .filter(|tool| !tool.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
        })
    }

    /// Checks the head of the skill in the folder `folder`, of the app whose
    /// tool names start with `short`: `offered` says whether the app offers
    /// clients the tool of a name, without `short` and `_` before it.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn check(
        &self,
        folder: &str,
        short: &str,
        offered: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        if self.name != folder {
            return Err(format!(
                "its name is `{}`, and a skill is named as its folder, {folder}",
                self.name.escape_debug()
            ));
        }
        let own = folder.strip_prefix(short).and_then(|rest| rest.strip_prefix('-'));
        if !own.is_some_and(is_kebab) || folder.len() > 64 {
            return Err(format!(
                "a skill's name is the app's short name, `-` and a name in kebab case, such as \
                 {short}-weekly-review, of at most 64 characters"
            ));
        }
        let is_own = |tool: &String| {
            let rest = tool.strip_prefix(short).and_then(|rest| rest.strip_prefix('_'));
            rest.is_some_and(&offered)
        };
        match self.allowed_tools.iter().find(|tool| !is_own(tool)) {
            Some(other) => Err(format!(
                "allowed-tools names `{}`, and may name only what this app offers clients, such \
                 as {short}_note_new",
                other.escape_debug()
            )),
            None => Ok(()),
        }
    }
}

/// Reads the value after a key: plain text, or text in quotation marks.
fn scalar(value: &str) -> Result<String, String> {
    let value = value.trim();
    if hides_characters(value) {
        return Err("the value holds a character that does not show".into());
    }
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote) {
            return match rest.strip_suffix(quote) {
                Some(inside) if !inside.contains([quote, '\\']) => Ok(inside.to_string()),
                _ => Err(format!(
                    "the value begins with {quote}, so it ends with it too, and has no other and \
                     no \\ inside"
                )),
            };
        }
    }
    // What YAML gives a meaning at the start of a value or inside one.
    let special = value.starts_with([
        '|', '>', '[', ']', '{', '}', '&', '*', '!', '%', '@', '`', '#', '-', '?', ',', ':',
    ]);
    if special || value.contains(": ") || value.contains(" #") || value.ends_with(':') {
        return Err("write the value on this line and put it in quotation marks: YAML reads a \
                    sign in it as its own"
            .into());
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEW: &str = "---\nname: notes-weekly-review\n\
        description: Reviews the week's notes and lists what is still open.\n\
        license: MIT\nmetadata:\n  author: Example\n\
        allowed-tools: notes_note_notes notes_note_text\n---\n\n# Weekly review\n";

    #[test]
    fn a_head_gives_the_name_the_description_and_the_tools() {
        let head = Head::read(REVIEW).unwrap();
        assert_eq!(head.name, "notes-weekly-review");
        assert_eq!(head.description, "Reviews the week's notes and lists what is still open.");
        assert_eq!(head.allowed_tools, ["notes_note_notes", "notes_note_text"]);
        let offered = |tool: &str| tool.starts_with("note_");
        assert_eq!(head.check("notes-weekly-review", "notes", offered), Ok(()));
        let quoted = REVIEW.replace("Reviews the", "\"Reviews: the").replace("open.", "open.\"");
        assert!(Head::read(&quoted).unwrap().description.starts_with("Reviews: the"));
    }

    #[test]
    fn a_head_that_two_readers_could_read_two_ways_is_refused() {
        for (part, text) in [
            ("does not begin", "# Weekly review\n".to_owned()),
            ("has no end", "---\nname: notes-a\n".to_owned()),
            ("no description", "---\nname: notes-a\n---\n".to_owned()),
            ("no name", "---\ndescription: A.\n---\n".to_owned()),
            ("line 2 is not one of", REVIEW.replace("name:", "hooks:")),
            ("line 3 is not one of", REVIEW.replace("review\n", "review\n  more\n")),
            ("a second time", REVIEW.replace("license: MIT", "name: other")),
            ("line 3: write the value", REVIEW.replace("Reviews the week's", "> Reviews")),
            ("line 3: write the value", REVIEW.replace("Reviews the", "Reviews: the")),
            ("ends with it too", REVIEW.replace("Reviews the", "\"Reviews the")),
            ("does not show", REVIEW.replace("week's", "week\u{202e}s")),
            ("1001 characters", REVIEW.replace("open.", &"a".repeat(952))),
        ] {
            let error = Head::read(&text).expect_err(part);
            assert!(error.contains(part), "{part}: {error}");
        }
    }

    #[test]
    fn a_skill_is_its_folders_and_names_its_own_apps_tools_alone() {
        let head = Head::read(REVIEW).unwrap();
        let all = |_: &str| true;
        assert!(head.check("notes-daily", "notes", all).unwrap_err().contains("as its folder"));
        let error = head.check("notes-weekly-review", "mail", all).unwrap_err();
        assert!(error.contains("mail-weekly-review"), "{error}");
        let error = head.check("notes-weekly-review", "notes", |tool| tool == "note_notes");
        assert!(error.unwrap_err().contains("`notes_note_text`"));
        for other in ["Bash", "mail_message_send", "notes_", "*"] {
            let head = Head { allowed_tools: Vec::from([other.to_owned()]), ..head.clone() };
            let error = head.check("notes-weekly-review", "notes", |tool| tool == "note_notes");
            assert!(error.unwrap_err().contains(other), "{other}");
        }
    }
}
