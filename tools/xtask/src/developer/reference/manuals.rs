// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The manual pages a developer needs beside DukUI's items: the command
//! `dukovo` and the files of a project. They are the pages of `docs/man`,
//! shown as the support center shows them.

use std::collections::BTreeSet;
use std::process::Command;

use super::super::layout::Entry;
use super::super::{Page, Ready};
use crate::process;
use crate::site::{layout, man, markdown};
use crate::{Context, Ctx, Error, Result, docs};

/// The first page of the group.
pub const PATH: &str = "reference/manual/index";

/// The manual pages, in the order a project meets them.
const PAGES: [(&str, &str); 8] = [
    ("dukovo", "1"),
    ("dukovo-check", "7"),
    ("dukovo-sdk", "7"),
    ("bundle.toml", "5"),
    ("manifest.json", "5"),
    ("dukui-commands", "5"),
    ("dukui-documents", "7"),
    ("dukui-print", "7"),
];

/// Reads the pages, and gives them with the group's entry in the tree.
pub fn read(ctx: &Ctx, tree: usize) -> Result<(Vec<Page>, Entry)> {
    let all = docs::pages(ctx)?;
    let known: BTreeSet<String> =
        PAGES.iter().map(|(name, section)| format!("{name}.{section}")).collect();
    let mut pages = Vec::new();
    let mut list = String::new();
    let mut entry =
        Entry { title: "Commands and files".into(), path: PATH.into(), under: Vec::new() };
    for (name, section) in PAGES {
        let source = all
            .iter()
            .find(|page| page.name == name && page.section == section)
            .ok_or_else(|| Error::new(format!("there is no manual page {name}({section})")))?;
        let compiled = source.output(&ctx.target.join("developer/man"));
        docs::compile(ctx, source, &compiled)?;
        let rendered = |kind: &[&str]| -> Result<String> {
            let mut cmd = Command::new("mandoc");
            cmd.args(kind).arg(&compiled);
            Ok(String::from_utf8_lossy(&process::output(ctx, &mut cmd)?.stdout).into_owned())
        };
        let html = man::tidy(&rendered(&["-T", "html", "-O", "fragment"])?, &known);
        let plain = rendered(&["-T", "utf8", "-O", "width=100"])?;
        let text = std::fs::read_to_string(&source.source)
            .context(|| format!("reading {}", source.source.display()))?;
        let (aliases, summary) = man::name_line(&text);

        let title = format!("{name}({section})");
        let path = format!("reference/manual/{name}.{section}");
        list.push_str(&format!("- [{title}](page:{path}): {summary}\n"));
        entry.under.push((title.clone(), path.clone()));
        let mut page = Page::new(path, title, "Manual page", "Reference");
        page.tree = Some(tree);
        page.crumbs = vec![
            ("Reference".into(), "reference/index".into()),
            ("Commands and files".into(), PATH.into()),
        ];
        page.names = aliases;
        page.text = format!("```text\n{}\n```\n", without_marks(&plain).trim_matches('\n'));
        page.ready = Some(Ready {
            body: format!(
                "<p>{}</p>\n<div class=\"man\">{}</div>\n",
                layout::escape(&summary),
                html.body
            ),
            headings: html.headings,
            summary: markdown::first_sentence(&summary),
        });
        if let Ok(source) = source.source.strip_prefix(&ctx.root) {
            page.source = Some(source.to_string_lossy().into_owned());
        }
        pages.push(page);
    }
    let mut first = Page::new(PATH.into(), entry.title.clone(), "Reference", "Reference");
    first.tree = Some(tree);
    first.crumbs = vec![("Reference".into(), "reference/index".into())];
    first.text = format!("The manual pages of the SDK, as `man` shows them on a Dukovo.\n\n{list}");
    pages.insert(0, first);
    Ok((pages, entry))
}

/// Takes out the letters that a terminal would write twice, which is how
/// mandoc makes bold and underlined ones.
fn without_marks(text: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{8}' {
            out.pop();
            out.extend(chars.next());
        } else {
            out.push(c);
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::without_marks;

    #[test]
    fn bold_and_underlined_letters_are_written_once() {
        assert_eq!(without_marks("d\u{8}du\u{8}u _\u{8}F"), "du F");
    }
}
