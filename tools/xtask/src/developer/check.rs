// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `ob docs developer --check` asks of the site beside its tests:
//! that every link leads somewhere, every name of the SDK has a group and
//! an example, code comes from files that are built, a command that a page
//! types is one `dukovo` has, search finds each page by its name and
//! answers in a browser as in a terminal ([`alike`]), and the front page
//! and the index stay small.

use std::path::Path;

use dev_pages::{Found, Index};

use super::layout::Look;
use super::{Page, Release, alike, page, reference};
use crate::site::{self, check};
use crate::{Context, Ctx, Error, Result};

/// The most bytes that the front page takes with all it loads.
const FRONT_MOST: u64 = 200 * 1000;

/// The most bytes of the search index as a server sends it.
const INDEX_MOST: usize = 1000 * 1000;

/// How many problems are printed.
const SHOWN: usize = 2000;

/// The languages whose code must come from a file that is built.
const BUILT: [&str; 3] = ["rust", "ftl", "toml"];

/// Where the names of the command `dukovo` are.
const COMMANDS: &str = "userspace/programs/sdk/dukovo/src/commands.rs";

/// Checks the site in `out` and says all that is wrong with it.
pub fn all(
    ctx: &Ctx,
    release: &Release,
    index: &Index,
    out: &Path,
    mut problems: Vec<String>,
) -> Result<()> {
    problems.extend(release.problems.iter().cloned());
    problems.extend(check::link_problems(out)?);
    let commands = commands(&site::read(ctx, Path::new(COMMANDS))?);
    for page in &release.pages {
        problems.extend(of_page(page, &commands));
    }
    problems.extend(not_found(index));
    problems.extend(alike::problems(ctx, index, out)?);
    problems.extend(too_big(out, index)?);
    if problems.is_empty() {
        return Ok(());
    }
    for problem in problems.iter().take(SHOWN) {
        eprintln!("    {problem}");
    }
    if problems.len() > SHOWN {
        eprintln!("    and {} more", problems.len() - SHOWN);
    }
    Err(Error::new(format!("{} developer site problem(s)", problems.len())))
}

/// What is wrong with the text of one page.
fn of_page(page: &Page, commands: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    // A page of the reference has its code from doc comments and examples.
    let is_written = page.look != Look::Wide && !page.path.starts_with("reference/");
    let mut language: Option<&str> = None;
    for line in page.text.lines() {
        if let Some(info) = line.trim_start().strip_prefix("```") {
            language = if language.is_some() { None } else { Some(page::fence(info).0) };
            if let Some(shown) = language
                && is_written
                && BUILT.contains(&shown)
                && page::fence(info).1.is_none()
            {
                problems.push(format!(
                    "{}: take its {shown} code from a file that is built, with {{{{#include}}}}",
                    page.path
                ));
            }
        } else if matches!(language, Some("sh" | "console")) {
            let typed = line.strip_prefix("$ ").unwrap_or(line);
            for part in typed.split("&&").chain(typed.split('|')) {
                let mut words = part.split_whitespace();
                if words.next() == Some("dukovo")
                    && let Some(word) = words.next()
                    && !word.starts_with('-')
                    && !commands.iter().any(|command| command == word)
                {
                    problems.push(format!("{}: there is no `dukovo {word}`", page.path));
                }
            }
        }
    }
    if is_written && let Some(what) = reference::unfit(&page.text) {
        problems.push(format!("{} says \"{what}\", which is not for a reader of it", page.path));
    }
    problems
}

/// The commands of `dukovo`, from its table, which names the constant of
/// each: `new::NEW`.
fn commands(table: &str) -> Vec<String> {
    let rows = table.lines().skip_while(|line| !line.starts_with("pub const COMMANDS:")).skip(1);
    rows.take_while(|line| !line.starts_with("];"))
        .filter_map(|line| line.trim().trim_end_matches(',').rsplit("::").next())
        .map(str::to_lowercase)
        .collect()
}

/// The pages that a search for their own title does not show among the
/// first.
fn not_found(index: &Index) -> Vec<String> {
    const FIRST: usize = 4;
    index
        .pages
        .iter()
        .filter(|page| match index.find(&page.title) {
            Found::Pages(found) => !found.iter().take(FIRST).any(|found| found.path == page.path),
            Found::Nothing(_) => true,
        })
        .map(|page| format!("a search for \"{}\" does not show {}", page.title, page.path))
        .collect()
}

/// The front page's weight with one look of its picture, and the index's
/// as it is sent.
fn too_big(out: &Path, index: &Index) -> Result<Vec<String>> {
    let size = |file: &str| -> Result<u64> {
        let path = out.join(file);
        Ok(std::fs::metadata(&path).context(|| format!("reading {}", path.display()))?.len())
    };
    let html = std::fs::read_to_string(out.join("index.html"))
        .context(|| "reading index.html".to_string())?;
    let loaded = html
        .split([' ', '\n'])
        .filter_map(|word| {
            word.strip_prefix("src=\"").or_else(|| word.strip_prefix("href=\"site/"))
        })
        .filter_map(|rest| rest.split('"').next())
        .map(|file| if file.contains('/') { file.to_string() } else { format!("site/{file}") })
        .filter(|file| !file.ends_with(".light.webp"));
    let mut front = size("index.html")?;
    for file in loaded {
        let file = if file == "site/versions.js" { "versions.js".to_string() } else { file };
        front += size(&file)?;
    }
    let css = std::fs::read_to_string(out.join("site/site.css"))
        .context(|| "reading site.css".to_string())?;
    for font in css.split("url(").skip(1).filter_map(|rest| rest.split(')').next()) {
        front += size(&format!("site/{font}"))?;
    }
    let mut problems = Vec::new();
    if front > FRONT_MOST {
        problems.push(format!("the front page takes {front} bytes, more than {FRONT_MOST}"));
    }
    let sent = compressed(index.write().as_bytes());
    if sent > INDEX_MOST {
        problems.push(format!("the search index takes {sent} bytes, more than {INDEX_MOST}"));
    }
    Ok(problems)
}

/// How many bytes `text` takes when a server compresses it.
fn compressed(text: &[u8]) -> usize {
    miniz_oxide::deflate::compress_to_vec(text, 6).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_must_come_from_a_file_and_a_command_must_exist() {
        let mut page = Page::new("guides/a".into(), "A".into(), "Guide", "Guides");
        page.text = "```rust\na\n```\n\n```rust title=\"a.rs\"\na\n```\n\n```sh\ndukovo new a && dukovo fly\n\
                     $ dukovo --help\n```\n"
            .into();
        let commands = commands("pub const COMMANDS: &[Command] = &[\n    new::NEW,\n];\n");
        assert_eq!(commands, ["new"]);
        let problems = of_page(&page, &commands);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("rust code") && problems[1].contains("dukovo fly"));
    }

    #[test]
    fn a_page_is_found_by_its_title() {
        let page = |title: &str, path: &str| dev_pages::Page {
            title: title.into(),
            path: path.into(),
            ..dev_pages::Page::default()
        };
        let index = Index { pages: vec![page("Lists", "a"), page("Keys", "b")] };
        assert!(not_found(&index).is_empty());
    }
}
