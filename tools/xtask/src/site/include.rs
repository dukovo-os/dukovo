// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files a Markdown page takes in by name: `{{#include path}}` for a
//! whole file and `{{#include path:part}}` for what stands between its
//! `ANCHOR: part` and `ANCHOR_END: part` lines, as mdBook reads them in the
//! handbook. A sample that people copy has no such lines, and
//! `{{#include path:fn count}}` takes the function `count` of it, or another
//! item, by its name. The support center and the developer site show the same
//! chapters, so both put them in place with this.

use crate::{Error, Result};

const OPEN: &str = "{{#include ";
const CLOSE: &str = "}}";

/// What an include names: a file, from the page's folder, and a part of it.
#[derive(Debug, PartialEq)]
pub struct Named<'a> {
    pub path: &'a str,
    pub part: Option<&'a str>,
}

/// What stands in an include's place.
#[derive(Default)]
pub struct Taken {
    pub text: String,
    /// The name its code block shows, when it shows one.
    pub title: Option<String>,
    /// A line that comes after its code block.
    pub after: Option<String>,
}

/// Puts what each include of `text` names in its place, keeping the
/// include's own indentation. The first include of a code block gives the
/// block its title: ```` ```rust title="src/main.rs" ````.
///
/// # Errors
///
/// `take`'s, with the line of the include.
pub fn expand(text: &str, take: &mut dyn FnMut(&Named) -> Result<Taken>) -> Result<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut fence: Option<usize> = None;
    let mut after: Vec<String> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if fence.take().is_some() {
                lines.push(line.to_string());
                for after in after.drain(..) {
                    lines.extend([String::new(), after]);
                }
                continue;
            }
            fence = Some(lines.len());
        }
        let Some(named) = named(trimmed) else {
            lines.push(line.to_string());
            continue;
        };
        let taken =
            take(&named).map_err(|error| Error::new(format!("line {}: {error}", number + 1)))?;
        if let (Some(at), Some(title)) = (fence, taken.title)
            && !lines[at].contains("title=")
        {
            lines[at].push_str(&format!(" title=\"{title}\""));
        }
        after.extend(taken.after.filter(|_| fence.is_some()));
        let indent = &line[..line.len() - trimmed.len()];
        for line in taken.text.lines() {
            lines.push(if line.is_empty() { String::new() } else { format!("{indent}{line}") });
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Ok(out)
}

/// The include a line holds, when it holds nothing else.
fn named(line: &str) -> Option<Named<'_>> {
    let inner = line.strip_prefix(OPEN)?.trim_end().strip_suffix(CLOSE)?.trim();
    Some(match inner.split_once(':') {
        Some((path, part)) => Named { path, part: Some(part) },
        None => Named { path: inner, part: None },
    })
}

/// The lines between `ANCHOR: name` and `ANCHOR_END: name`, moved to the
/// left edge, without the lines of other parts' anchors. A `name` of two
/// words, such as `fn count` or `struct Counts`, is an item of Rust, and
/// `message recipe-count` a message of a Fluent file.
pub fn part(text: &str, name: &str) -> Option<String> {
    if let Some(id) = name.strip_prefix("message ") {
        return message(text, id);
    }
    if name.contains(' ') {
        return item(text, name);
    }
    let mut lines = text.lines();
    lines.by_ref().find(|line| anchor(line, "ANCHOR:") == Some(name))?;
    let mut found = Vec::new();
    for line in lines {
        if anchor(line, "ANCHOR_END:") == Some(name) {
            return Some(dedent(&without_anchors(&found.join("\n"))));
        }
        found.push(line);
    }
    None
}

/// The item of Rust that `name` begins, such as `fn count`, with its comment
/// and attributes, moved to the left edge. The code is as `cargo fmt` writes
/// it: an item of more than a line ends at a bracket as far in as it begins.
fn item(text: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|line| begins(line, name))?;
    let indent = &lines[at][..lines[at].len() - lines[at].trim_start().len()];
    let above = |line: &&&str| {
        let line = line.trim_start();
        line.starts_with("///") || line.starts_with("#[")
    };
    let first = at - lines[..at].iter().rev().take_while(above).count();
    let ends = |line: &&str| {
        line.strip_prefix(indent).is_some_and(|line| line.starts_with(['}', ']', ')']))
    };
    let last = if lines[at].ends_with([';', '}']) {
        at
    } else {
        at + 1 + lines[at + 1..].iter().position(|line| ends(line) && line.ends_with(['}', ';']))?
    };
    Some(dedent(&lines[first..=last].join("\n")))
}

/// The message `id` of a Fluent file: its line and those further in under it.
fn message(text: &str, id: &str) -> Option<String> {
    let begins =
        |line: &str| line.strip_prefix(id).is_some_and(|rest| rest.trim_start().starts_with('='));
    let mut lines = text.lines().skip_while(|line| !begins(line));
    let first = lines.next()?;
    let under = lines.take_while(|line| line.starts_with([' ', '}']));
    Some(std::iter::once(first).chain(under).collect::<Vec<_>>().join("\n"))
}

/// Whether `line` begins the item `name`.
fn begins(line: &str, name: &str) -> bool {
    let line = line.trim_start();
    let line = line.strip_prefix("pub ").unwrap_or(line);
    line.strip_prefix(name)
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

/// A whole file as a page shows it: without its license header and the
/// lines of its anchors.
pub fn whole(text: &str) -> String {
    let body = text
        .lines()
        .skip_while(|line| line.contains("SPDX-") || line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    without_anchors(&body)
}

/// The name an anchor line gives, when `line` is one of kind `word`.
pub fn anchor<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let (before, after) = line.split_once(word)?;
    let comment = matches!(before.trim(), "//" | "#" | "<!--" | "/*");
    comment.then(|| after.trim_end_matches("-->").trim_end_matches("*/").trim())
}

fn without_anchors(text: &str) -> String {
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| anchor(line, "ANCHOR:").is_none() && anchor(line, "ANCHOR_END:").is_none())
        .collect();
    kept.join("\n").trim_matches('\n').to_string()
}

/// Takes away the indentation that every line shares.
pub fn dedent(text: &str) -> String {
    let shared = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    text.lines().map(|line| line.get(shared..).unwrap_or("")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    // REUSE-IgnoreStart: the header of the file that is taken in, not of
    // this one.
    const FILE: &str = "// SPDX-License-Identifier: MIT\n\nfn a() {\n    // ANCHOR: body\n    one();\n\
                        \n    // ANCHOR: inner\n    if two {\n        three();\n    }\n    // ANCHOR_END: inner\n    \
                        // ANCHOR_END: body\n}\n";
    // REUSE-IgnoreEnd

    #[test]
    fn takes_a_part_to_the_left_edge() {
        assert_eq!(part(FILE, "body").unwrap(), "one();\n\nif two {\n    three();\n}");
        assert_eq!(part(FILE, "inner").unwrap(), "if two {\n    three();\n}");
        assert_eq!(part(FILE, "outer"), None);
        assert!(whole(FILE).starts_with("fn a() {\n    one();"));
    }

    #[test]
    fn takes_an_item_by_its_name() {
        let text = "/// Most.\nconst MOST: u8 = 1;\n\nfn count_all() {}\n\n/// Counts.\n#[inline]\n\
                    pub fn count(\n    a: u8,\n) -> u8 {\n    if a {\n    }\n}\n\nmod tests {\n    \
                    #[test]\n    fn two() {\n        one();\n    }\n}\n";
        assert_eq!(part(text, "const MOST").unwrap(), "/// Most.\nconst MOST: u8 = 1;");
        assert_eq!(
            part(text, "fn count").unwrap(),
            "/// Counts.\n#[inline]\npub fn count(\n    a: u8,\n) -> u8 {\n    if a {\n    }\n}"
        );
        assert_eq!(part(text, "fn two").unwrap(), "#[test]\nfn two() {\n    one();\n}");
        assert_eq!(part(text, "fn three"), None);
    }

    #[test]
    fn puts_a_part_in_a_titled_block() {
        let page = "Text.\n\n```rust\n{{#include a.rs:inner}}\n```\n\n  {{#include b.md}}\n";
        let mut asked = Vec::new();
        let out = expand(page, &mut |named| {
            asked.push((named.path.to_string(), named.part.map(str::to_string)));
            let inner = named.part.is_some();
            Ok(Taken {
                text: "x\n\ny".into(),
                title: inner.then(|| "src/a.rs".to_string()),
                after: inner.then(|| "![a](a.png)".to_string()),
            })
        })
        .unwrap();
        assert_eq!(
            out,
            "Text.\n\n```rust title=\"src/a.rs\"\nx\n\ny\n```\n\n![a](a.png)\n\n  x\n\n  y\n"
        );
        assert_eq!(asked, [("a.rs".into(), Some("inner".into())), ("b.md".into(), None)]);
    }

    #[test]
    fn says_the_line_of_an_include_that_fails() {
        let failed = expand("a\n{{#include gone.rs}}\n", &mut |_| Err(Error::new("no such file")));
        assert_eq!(failed.unwrap_err().to_string(), "line 2: no such file");
    }

    #[test]
    fn a_message_is_found_with_all_its_forms() {
        let file = "recipe-add = Add recipe\nrecipe-count = { $count ->\n    [one] One\n   *[other] More\n}\nrecipe = Recipe\n";
        assert_eq!(
            part(file, "message recipe-count").as_deref(),
            Some("recipe-count = { $count ->\n    [one] One\n   *[other] More\n}")
        );
        assert_eq!(part(file, "message recipe").as_deref(), Some("recipe = Recipe"));
        assert_eq!(part(file, "message recip"), None);
    }
}
