// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files a Markdown page takes in by name: `{{#include path}}` for a
//! whole file and `{{#include path:part}}` for what stands between its
//! `ANCHOR: part` and `ANCHOR_END: part` lines, as mdBook reads them in the
//! handbook. The support center and the developer site show the same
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
/// left edge, without the lines of other parts' anchors.
pub fn part(text: &str, name: &str) -> Option<String> {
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
}
