// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is new in a version, in the developer's words: from the file
//! `--notes` names, the version's section of `CHANGELOG.md`, the words of
//! its tag, or the developer's editor.

use std::io::IsTerminal as _;
use std::path::Path;
use std::process::Command;

use app_build::{Context, Error, Result};
use bundle_feed::NOTES_MAX;

use super::git::{self, Git};
use crate::Env;
use crate::outside;

/// The file many projects keep the news of their versions in.
const CHANGELOG: &str = "CHANGELOG.md";
/// Longer than a changelog of many years.
const CHANGELOG_MOST: u64 = 4 << 20;
/// The line of the editor's file that all below it is left out from.
const BELOW: &str = "# ---- What is below this line is left out ----";

/// What is new in `version` of the app in `folder`: none for one that says
/// nothing, and where nobody can be asked. `git` is the project's
/// repository, and `is_first` says that no version was out before.
///
/// # Errors
///
/// If the words are too long, or what holds them cannot be read.
pub fn of_version(
    env: &Env,
    folder: &Path,
    git: Option<&Git>,
    version: &str,
    given: Option<&str>,
    is_first: bool,
) -> Result<Option<String>> {
    if let Some(file) = given {
        let path = env.here.join(file);
        let text = outside::read(&path, CHANGELOG_MOST)?;
        return checked(&text, &path.display().to_string());
    }
    let changelog = folder.join(CHANGELOG);
    if let Some(text) = outside::read_if_there(&changelog, CHANGELOG_MOST)?
        && let Some(section) = section(&text, version)
    {
        return checked(&section, CHANGELOG);
    }
    let words = git.map(|git| git.words_of_tag(&format!("v{version}"))).transpose()?.flatten();
    if let Some(words) = words {
        return checked(&words, "the tag's words");
    }
    match git {
        Some(git) if !is_first && !env.say.is_agreed() && !env.say.is_json() => {
            typed(git, folder, version)
        }
        _ => Ok(None),
    }
}

/// The section of `version` in the changelog `text`: what is below its
/// heading, `## 1.3.0` or `## [1.3.0] - 2026-12-24`, up to the next of the
/// same rank.
fn section(text: &str, version: &str) -> Option<String> {
    let is_of = |line: &str| {
        let word = line.trim_start_matches('#').split_whitespace().next().unwrap_or_default();
        let word = word.trim_matches(|c| "[](),:".contains(c));
        word.strip_prefix(['v', 'V']).unwrap_or(word) == version
    };
    let mut in_code = false;
    // Each line with its rank as a heading, 0 for one that is none.
    let mut lines = text.lines().map(|line| {
        let marks = line.bytes().take_while(|b| *b == b'#').count();
        in_code ^= line.trim_start().starts_with("```");
        let is_heading = !in_code && line[marks..].starts_with([' ', '\t']);
        (if is_heading { marks } else { 0 }, line)
    });
    let (heading, _) = lines.find(|(rank, line)| *rank > 0 && is_of(line))?;
    let below: Vec<&str> = lines
        .take_while(|(rank, _)| *rank == 0 || *rank > heading)
        .map(|(_, line)| line)
        // The targets of links that the headings have.
        .filter(|line| !(line.starts_with('[') && line.contains("]: ")))
        .collect();
    let below = below.join("\n").trim().to_string();
    (!below.is_empty()).then_some(below)
}

/// `text` without the space around it, if a feed takes it. `named` says
/// where it is from.
fn checked(text: &str, named: &str) -> Result<Option<String>> {
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() > NOTES_MAX {
        return Err(Error::new(format!(
            "what {named} says of this version is {} bytes, and {NOTES_MAX} is the most",
            text.len()
        ))
        .hint("Say in it what people notice; every computer that has the app fetches it."));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(Error::new(format!("{named} has a character that no text has")));
    }
    Ok(Some(text.to_string()))
}

/// What the developer types in their editor.
fn typed(git: &Git, folder: &Path, version: &str) -> Result<Option<String>> {
    if !std::io::stdin().is_terminal() {
        return Ok(None);
    }
    let editor = git.editor()?;
    // Beside the build, where nobody else may put anything in its way.
    let folder = folder.join("target").join("dukovo");
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let file = folder.join(format!("new-in-{version}.md"));
    let text = format!(
        "\n\n{BELOW}\n# What is new in {version}, for the people who have the app: a line or two\n\
         # above this one, for its page and beside the update. None is fine too.\n"
    );
    std::fs::write(&file, text).context(|| format!("writing {}", file.display()))?;
    let mut shell = shell(&editor, &file);
    shell.stdin(std::process::Stdio::inherit());
    let ended = shell.status().context(|| format!("running the editor `{editor}`"));
    let read = outside::read(&file, CHANGELOG_MOST);
    // Nothing of worth is in it by now.
    let _ = std::fs::remove_file(&file);
    if !ended?.success() {
        return Err(Error::new(format!("the editor `{editor}` failed"))
            .hint("`--notes FILE` takes the words from a file."));
    }
    let read = read?;
    checked(read.split(BELOW).next().unwrap_or_default(), "the text")
}

/// What opens `file` in `editor`, which may have words of its own, as Git
/// starts it.
#[cfg(not(windows))]
fn shell(editor: &str, file: &Path) -> Command {
    let mut shell = git::command("sh");
    shell.args(["-c", &format!("{editor} \"$@\""), editor]).arg(file);
    shell
}

/// What opens `file` in `editor`. Git's own on Windows, `vi`, is one that
/// only Git's shell finds.
#[cfg(windows)]
fn shell(editor: &str, file: &Path) -> Command {
    use std::os::windows::process::CommandExt as _;
    let editor = if editor == "vi" { "notepad" } else { editor };
    let mut shell = git::command("cmd");
    shell.arg("/C").raw_arg(format!("\"{editor} \"{}\"\"", file.display()));
    shell
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_versions_section_of_a_changelog_is_what_is_below_its_heading() {
        let text = "# Changelog\n\n## Unreleased\n- Soon\n\n## [1.3.0] - 2026-12-24\n\n### Added\n\
                    - A note can have a day.\n```\n## 1.2.1 is no heading here\n```\n\n\
                    ## v1.2.1\nFixes.\n\n## 1.2.0\n\n[1.3.0]: https://example.org/\n";
        assert_eq!(
            section(text, "1.3.0").unwrap(),
            "### Added\n- A note can have a day.\n```\n## 1.2.1 is no heading here\n```"
        );
        assert_eq!(section(text, "1.2.1").unwrap(), "Fixes.");
        assert_eq!(section(text, "1.2.0"), None, "it says nothing");
        assert_eq!(section(text, "1.2"), None);
        assert_eq!(section("1.3.0\nno heading", "1.3.0"), None);
    }

    #[test]
    fn words_that_a_feed_would_not_take_are_refused_with_their_place() {
        assert_eq!(
            checked(" \r\n A line.\r\nAnother.\n", "x").unwrap().unwrap(),
            "A line.\nAnother."
        );
        assert_eq!(checked("\n", "x").unwrap(), None);
        let said = checked(&"a".repeat(NOTES_MAX + 1), CHANGELOG).unwrap_err();
        assert!(said.message.contains("CHANGELOG.md"), "{said}");
        assert!(checked("a\u{1b}[2J", "x").is_err());
    }
}
