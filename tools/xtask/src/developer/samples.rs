// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page for each of the SDK's samples: what its README says, a picture of
//! its window, and its code. `dukovo new --from` starts a project from the
//! same files.

use std::path::Path;

use super::layout::{Entry, Group, Tree};
use super::{Page, apps, contents, picture_line, previews};
use crate::site;
use crate::{Ctx, Error, Result};

/// The files of a sample that its page shows, in this order, with the
/// language each is written in.
const SHOWN: [(&str, &str); 5] = [
    ("src/main.rs", "rust"),
    ("src/house.rs", "rust"),
    ("src/page.rs", "rust"),
    ("i18n/en-US/main.ftl", "ftl"),
    ("bundle.toml", "toml"),
];

/// The page before the samples, which gives them in the order they are to
/// be read: `docs/developer/samples.md`.
const FIRST: &str = "samples.md";

/// Reads the samples. Their tree is number `tree`.
pub fn read(ctx: &Ctx, tree: usize) -> Result<(Vec<Page>, Tree)> {
    let source = format!("{}/{FIRST}", contents::FOLDER);
    let text = site::read(ctx, Path::new(&source))?;
    let mut first = Page::new("samples/index".into(), "Samples".into(), "Samples", "Samples");
    first.tree = Some(tree);
    first.text = super::without_title(&text);
    first.from = Path::new(contents::FOLDER).to_path_buf();
    first.source = Some(source);

    let mut pages = Vec::new();
    for name in order(ctx, &first.text)? {
        pages.push(sample(ctx, &name, tree)?);
    }
    let entry = |page: &Page| Entry {
        title: page.title.clone(),
        path: page.path.clone(),
        under: Vec::new(),
    };
    let mut entries = vec![entry(&first)];
    entries.extend(pages.iter().map(entry));
    pages.insert(0, first);
    Ok((pages, Tree { groups: vec![Group { title: "Samples".into(), entries }] }))
}

/// The samples in the order the first page links to them, which must be
/// all there are.
fn order(ctx: &Ctx, text: &str) -> Result<Vec<String>> {
    let named: Vec<String> = text
        .split("](page:samples/")
        .skip(1)
        .filter_map(|rest| Some(rest.split_once(')')?.0.to_string()))
        .collect();
    for name in apps::folders(&ctx.root.join(apps::SAMPLES), "")?.into_keys() {
        if !named.contains(&name) {
            return Err(Error::new(format!(
                "{}/{FIRST} does not link to the sample {name}",
                contents::FOLDER
            )));
        }
    }
    Ok(named)
}

fn sample(ctx: &Ctx, name: &str, tree: usize) -> Result<Page> {
    let folder = format!("{}/{name}", apps::SAMPLES);
    let readme = format!("{folder}/README.md");
    let text = site::read(ctx, Path::new(&readme))?;
    let title = text.lines().find_map(|line| line.strip_prefix("# ")).unwrap_or(name).to_string();
    let mut page = Page::new(format!("samples/{name}"), title, "Sample", "Samples");
    page.tree = Some(tree);
    page.from = Path::new(&folder).to_path_buf();
    // The commands of a README stand in blocks without a language.
    page.text = super::without_title(&text).replace("```\ndukovo", "```sh\ndukovo");
    page.text.push_str(&format!(
        "\nTo start a project from it: `dukovo new --from {name} FOLDER`.\n\n## Its code\n"
    ));
    let main = format!("{folder}/{}", SHOWN[0].0);
    let code = site::read(ctx, Path::new(&main))?;
    if let Some(function) = previews(&code).first() {
        let at = page.text.find("\n```").unwrap_or(0);
        page.text.insert_str(at, &format!("\n{}\n", picture_line(&main, function)));
    }
    for (file, language) in SHOWN {
        let path = format!("{folder}/{file}");
        if ctx.root.join(&path).exists() {
            let text = site::include::whole(&site::read(ctx, Path::new(&path))?);
            page.text.push_str(&format!("\n```{language} title=\"{file}\"\n{text}\n```\n"));
        }
    }
    page.source = Some(readme);
    page.example = Some(main);
    page.names = vec![name.to_string()];
    Ok(page)
}
