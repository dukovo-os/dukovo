// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo docs` with the pages of SDKs made for the test, and the reader
//! and the layout over every page of a real build where one is there.

use std::path::{Path, PathBuf};

use dev_pages::Index;

use super::markdown::{Block, Span, read};
use super::*;
use crate::home::Home;
use crate::outside::Scratch;
use crate::say::{Form, Say, hold};

fn page(title: &str, kind: &str, path: &str, names: &[&str]) -> Page {
    Page {
        title: title.into(),
        kind: kind.into(),
        path: path.into(),
        summary: format!("What {title} does."),
        names: names.iter().map(ToString::to_string).collect(),
        ..Page::default()
    }
}

/// Puts an SDK with the pages into the home of `folder`; each says which
/// SDK it is of.
fn sdk(folder: &Scratch, number: &str) {
    let pages = vec![
        page("Write an app", "Start", "index", &[]),
        page("News", "News", "news", &[]),
        page("Commands", "Guide", "guides/commands", &["shortcut"]),
        page("button", "Function", "reference/button", &["primary", "Commands"]),
        page("menu_button", "Function", "reference/menu_button", &["primary"]),
    ];
    let docs = format!("sdk/{number}/dev/docs");
    folder.write(&format!("sdk/{number}/dev/{}", app_build::kit::WHOLE), &"a".repeat(64));
    for page in &pages {
        let text = format!(
            "# {}\n\nSDK {number}. See [the news](../news.md), [keys](../guides/commands.md) and [this](#a).\n",
            page.title
        );
        folder.write(&format!("{docs}/{}.md", page.path), &text);
        folder.write(&format!("{docs}/{}.html", page.path), "<html>");
    }
    folder.write(&format!("{docs}/{}", dev_pages::FILE), &Index { pages }.write());
}

fn env(folder: &Scratch, form: Form, here: &str) -> Env {
    let here = folder.0.join(here);
    std::fs::create_dir_all(&here).unwrap();
    let home = Home::in_folder(&folder.0);
    Env { say: Say::uncolored(form), home, here, package: None, confined: None }
}

/// What `dukovo docs` says to `line`.
fn said(env: &Env, line: &str) -> Result<String> {
    let line: Vec<String> =
        ["docs"].into_iter().chain(line.split_whitespace()).map(str::to_string).collect();
    let (_, given) = crate::cli::read(crate::commands::COMMANDS, &line).ok().unwrap();
    let (done, said) = hold(|| docs(env, &given));
    done.map(|()| said.join("\n"))
}

#[test]
fn a_page_that_the_words_name_is_shown_and_others_of_the_name_are_said() {
    let folder = Scratch::new("docs-one");
    sdk(&folder, "1.1");
    let env = env(&folder, Form::Lines, "");
    let shown = said(&env, "menu button").unwrap();
    assert_eq!(shown, "# menu_button\n\nSDK 1.1. See the news, keys (Commands) and this.");
    let first = said(&env, "commands").unwrap();
    assert!(first.starts_with("# Commands\n"), "the title comes before another name: {first}");
    assert!(first.contains("See the news, keys and this."), "it names no link to itself");
    assert!(first.ends_with("\n\nAlso by that name: reference/button"), "{first}");
    assert!(said(&env, "shortc").unwrap().starts_with("# Commands"), "the only one that has it");
}

#[test]
fn an_address_shows_its_page() {
    let folder = Scratch::new("docs-address");
    sdk(&folder, "1.1");
    let env = env(&folder, Form::Lines, "");
    for address in ["reference/button", "reference/button.md", "reference/button.html#options"] {
        assert!(said(&env, address).unwrap().starts_with("# button"), "{address}");
    }
    assert!(said(&env, "../reference/button").is_err() || said(&env, "x/../news").is_err());
}

#[test]
fn several_pages_are_listed_with_how_to_see_one() {
    let folder = Scratch::new("docs-several");
    sdk(&folder, "1.1");
    let listed = said(&env(&folder, Form::Lines, ""), "does").unwrap();
    assert!(listed.starts_with("News  news\n  What News does.\n"), "{listed}");
    assert!(listed.contains("\nbutton  reference/button\n"), "{listed}");
    assert!(listed.ends_with("\nTo see one, type where it is: dukovo docs news"), "{listed}");
}

#[test]
fn nothing_found_names_the_nearest_three() {
    let folder = Scratch::new("docs-nothing");
    sdk(&folder, "1.1");
    let why = said(&env(&folder, Form::Lines, ""), "buttom").unwrap_err();
    assert_eq!(why.message, "Nothing by that name");
    let hint = why.hint.unwrap();
    assert!(hint.starts_with("The nearest:\nbutton  reference/button\n"), "{hint}");
    assert_eq!(hint.lines().count(), 5);
}

#[test]
fn without_words_it_says_what_there_is() {
    let folder = Scratch::new("docs-overview");
    sdk(&folder, "1.1");
    assert_eq!(
        said(&env(&folder, Form::Lines, ""), "").unwrap(),
        "The developer pages of SDK 1.1: 5 pages\n
News          1  News
Guides        1  Commands
Reference     2  button, menu_button

`dukovo docs WORDS` searches them, such as: dukovo docs save a file
`dukovo docs --open` opens them in the browser."
    );
}

#[test]
fn a_program_reads_objects_with_the_addresses_and_the_page_itself() {
    let folder = Scratch::new("docs-json");
    sdk(&folder, "1.1");
    let env = env(&folder, Form::Json, "");
    let objects = |line: &str| -> Vec<Value> {
        let said = said(&env, line).unwrap();
        said.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let shown = &objects("primary")[0];
    assert_eq!((&shown["kind"], &shown["page"]), (&json!("page"), &json!("reference/button")));
    assert_eq!(shown["others"], json!(["reference/menu_button"]));
    assert!(shown["text"].as_str().unwrap().contains("[the news](../news.md)"));
    let listed = objects("does");
    assert_eq!(listed.len(), 5);
    assert!(listed.iter().all(|found| found["kind"] == "found" && found["sdk"] == "1.1"));
    let parts = objects("");
    assert_eq!(parts[2], json!({"kind": "part", "text": "Reference", "sdk": "1.1", "pages": 2}));
}

#[test]
fn a_project_s_sdk_decides_and_elsewhere_the_newest_that_has_pages() {
    let folder = Scratch::new("docs-sdk");
    for number in ["1.9", "1.10-beta.1", "1.2"] {
        sdk(&folder, number);
    }
    folder.write("sdk/1.11/dev/icons/a.svg", "");
    folder.write(&format!("sdk/1.12/dev/{}", app_build::kit::WHOLE), &"b".repeat(64));
    folder.write("app/bundle.toml", "sdk = \"1.2\"\n");
    folder.write("other/bundle.toml", "sdk = \"1.12\"\n");
    folder.write("broken/bundle.toml", "sdk = \n");
    let shown = |here: &str| said(&env(&folder, Form::Lines, here), "news").unwrap();
    assert!(shown("").contains("SDK 1.10-beta.1."));
    assert!(shown("app/src").contains("SDK 1.2."));
    assert!(shown("broken").contains("SDK 1.10-beta.1."));
    let why = said(&env(&folder, Form::Lines, "other"), "news").unwrap_err();
    assert_eq!(why.message, "the developer pages of SDK 1.12 are not on this computer");
    assert!(why.hint.unwrap().contains("`dukovo sdk install 1.12` brings it up to date"));
}

#[test]
fn without_the_package_it_says_how_to_get_it() {
    let folder = Scratch::new("docs-none");
    let why = said(&env(&folder, Form::Lines, ""), "news").unwrap_err();
    assert_eq!(why.hint.unwrap(), "`dukovo sdk install` fetches them with the SDK.");
    folder.write("app/bundle.toml", "sdk = \"1.1\"\n");
    let why = said(&env(&folder, Form::Lines, "app"), "").unwrap_err();
    assert_eq!(why.hint.unwrap(), "`dukovo sdk install 1.1` fetches them.");
}

#[test]
fn no_page_is_read_outside_the_pages_folder_whatever_the_index_says() {
    let folder = Scratch::new("docs-outside");
    sdk(&folder, "1.1");
    folder.write("sdk/1.1/dev/secret.md", "secret");
    folder.write("secret.md", "secret");
    let whole = folder.0.join("secret").to_string_lossy().replace('\\', "/");
    let bad = ["../secret", "a/../../secret", r"..\secret", "C:secret", "con", "", &whole];
    let pages = bad.iter().map(|path| page("Bad", "Guide", path, &[])).collect();
    let docs = folder.0.join("sdk/1.1/dev/docs");
    std::fs::write(docs.join(dev_pages::FILE), Index { pages }.write()).unwrap();
    let pages = Pages::open("1.1".into(), docs).unwrap();
    for page in pages.all() {
        assert!(pages.text(page).is_err(), "{}", page.path);
        assert!(pages.file(page, "html").is_err(), "{}", page.path);
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_pages_folder_is_not_followed() {
    let folder = Scratch::new("docs-link");
    sdk(&folder, "1.1");
    folder.write("secret.md", "secret");
    let page = folder.0.join("sdk/1.1/dev/docs/news.md");
    std::fs::remove_file(&page).unwrap();
    std::os::unix::fs::symlink(folder.0.join("secret.md"), page).unwrap();
    assert!(said(&env(&folder, Form::Lines, ""), "news").is_err());
}

/// The pages of a real build: those that `ob docs developer` left in this
/// tree, or in the folder that `DUKOVO_TEST_PAGES` names.
fn built() -> Option<Pages> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../out/docs/developer");
    let folder = std::env::var_os("DUKOVO_TEST_PAGES").map_or(here, PathBuf::from);
    folder.join(dev_pages::FILE).is_file().then(|| Pages::open("1.1".into(), folder).unwrap())
}

/// The words of `blocks` that are not code, each with where it leads.
fn spans(blocks: &[Block]) -> Vec<&Span> {
    let mut all = Vec::new();
    for block in blocks {
        match block {
            Block::Heading(_, words) | Block::Paragraph(words) => all.extend(words),
            Block::List { items, .. } => all.extend(items.iter().flat_map(|item| spans(item))),
            Block::Terms(terms) => {
                for (term, meaning) in terms {
                    all.extend(term);
                    all.extend(spans(meaning));
                }
            }
            Block::Table { head, rows } => all.extend(rows.iter().flatten().chain(head).flatten()),
            Block::Note(inside) => all.extend(spans(inside)),
            Block::Code { .. } | Block::Picture { .. } | Block::Rule => {}
        }
    }
    all
}

/// The words of a page's Markdown that a reader sees: not the addresses of
/// links and pictures, and of the line that opens code only the title.
fn seen_words(text: &str) -> Vec<String> {
    let mut seen = String::new();
    let mut in_code = false;
    for line in text.lines() {
        if let Some(about) = line.trim_start().strip_prefix("```") {
            in_code = !in_code;
            seen.push_str(about.split("title=").nth(1).filter(|_| in_code).unwrap_or_default());
        } else if in_code {
            seen.push_str(line);
        } else {
            let mut parts = line.split("](");
            seen.push_str(parts.next().unwrap_or_default());
            for part in parts {
                // A picture's caption stands behind its address.
                let (address, rest) = part.split_once(')').unwrap_or(("", part));
                let caption = address.split_once('"').map_or("", |(_, caption)| caption);
                seen.push_str(&format!(" {caption} {rest}"));
            }
        }
        seen.push('\n');
    }
    dev_pages::words(&seen).collect()
}

#[test]
fn every_page_of_a_real_build_is_shown_with_all_its_words_and_no_marks() {
    let Some(pages) = built() else {
        eprintln!("no developer pages are built here: `ob docs developer` makes them");
        return;
    };
    let layout = Layout { say: Say::uncolored(Form::Lines), names: &|_, _| None };
    for page in pages.all() {
        let path = &page.path;
        let text = pages.text(page).unwrap();
        let blocks = read(&text);
        for span in spans(&blocks).into_iter().filter(|span| !span.style.is_code) {
            let left = ["](", "**", "``", "| "].iter().find(|mark| span.text.contains(*mark));
            assert!(left.is_none(), "{path}: {:?} has marks", span.text);
        }
        for address in spans(&blocks).iter().filter_map(|span| span.leads_to.as_deref()) {
            let is_known = address.contains("://")
                || address.starts_with('#')
                || address.starts_with("mailto:")
                || pages.page_from(address, page).is_some();
            assert!(is_known, "{path}: {address} leads to no page");
        }
        // As wide as this, no cell of a table is broken into lines.
        let shown = layout.lines(&blocks, 100_000).join("\n");
        let mut words = dev_pages::words(&shown);
        for word in seen_words(&text) {
            assert!(words.any(|shown| shown == word), "{path}: `{word}` is lost");
        }
        let code: Vec<&str> = text.lines().map(str::trim).collect();
        let shown = layout.lines(&blocks, 80);
        for line in shown.iter().filter(|line| line.chars().count() > 80) {
            let is_code = code.contains(&line.trim());
            assert!(is_code || !line.trim().contains(' '), "{path}: too wide: {line}");
        }
    }
}
