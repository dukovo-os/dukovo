// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holds the search box of the site to [`Index::find`], which `dukovo docs`
//! and `dukovo mcp` search with: both are asked the same questions, and
//! must name the same pages in the same order. `site.js` runs in Node.js,
//! with an empty page around it.

use std::path::Path;
use std::process::Command;

use dev_pages::{Found, Index, Page};

use crate::process;
use crate::{Ctx, Error, Result};

/// What Node.js runs: the index and `site.js` as a browser would run them,
/// then its `find` for each question. It answers with the pages' addresses.
const ASK: &str = r#"
const { readFileSync } = require("node:fs");
const { createContext, runInContext } = require("node:vm");
const [, site, questions] = process.argv;
const none = { dataset: {}, querySelector: () => null, querySelectorAll: () => [] };
const context = createContext({ document: { ...none, body: none } });
for (const file of ["search-index.js", "site/site.js"]) {
  runInContext(readFileSync(`${site}/${file}`, "utf8"), context);
}
const { find, pages } = runInContext("({ find, pages: readyToSearch(PAGES) })", context);
const answers = JSON.parse(questions).map((typed) => {
  const found = find(pages, typed);
  return { nothing: found.nothing, pages: found.pages.map((row) => row[2]) };
});
process.stdout.write(JSON.stringify(answers));
"#;

/// Phrases a person types, beside the titles of the pages: several words,
/// the beginning of one, common words alone, and what no page has.
const PHRASES: [&str; 8] = [
    "how to save a file",
    "menu button",
    "layout_of",
    "short",
    "what is it",
    "Tastatur",
    "comand palete",
    "  ",
];

/// Every how many titles one is asked for with its last letter missing.
const SHORTENED: usize = 20;

/// The questions to which the two have different answers.
pub fn problems(ctx: &Ctx, index: &Index, out: &Path) -> Result<Vec<String>> {
    if process::find_program("node").is_none() {
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            return Err(Error::new("`node` is not installed, and the search box needs it"));
        }
        eprintln!("ob: `node` is not installed, so the search box of the site was not tried");
        return Ok(Vec::new());
    }
    let questions = questions(index);
    let asked = serde_json::Value::from(questions.clone()).to_string();
    let mut node = Command::new("node");
    node.args(["--eval", ASK, "--"]).arg(out).arg(asked);
    let answers = process::output(ctx, &mut node)?.stdout;
    let answers: Vec<Answer> = serde_json::from_slice(&answers)
        .map_err(|err| Error::new(format!("the search box's answers cannot be read: {err}")))?;
    Ok(differences(index, &questions, &answers))
}

/// What the search box says to one question.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct Answer {
    /// Whether no page has the words, so that the pages are only near.
    nothing: bool,
    pages: Vec<String>,
}

fn questions(index: &Index) -> Vec<String> {
    let titles = index.pages.iter().map(|page| page.title.clone());
    let shortened = index.pages.iter().step_by(SHORTENED).map(|page| {
        let mut title = page.title.clone();
        title.pop();
        title
    });
    let phrases = PHRASES.into_iter().map(String::from);
    titles.chain(shortened).chain(phrases).collect()
}

fn differences(index: &Index, questions: &[String], answers: &[Answer]) -> Vec<String> {
    if questions.len() != answers.len() {
        return vec![format!(
            "the search box answered {} of {} questions",
            answers.len(),
            questions.len()
        )];
    }
    let of = |nothing: bool, found: Vec<&Page>| Answer {
        nothing,
        pages: found.into_iter().map(|page| page.path.clone()).collect(),
    };
    questions
        .iter()
        .zip(answers)
        .filter_map(|(typed, box_says)| {
            let command_says = match index.find(typed) {
                Found::Pages(found) => of(false, found),
                Found::Nothing(near) => of(true, near),
            };
            (command_says != *box_says).then(|| {
                format!(
                    "for \"{typed}\" the search box finds {}, and `dukovo docs` {}",
                    box_says.pages.join(", "),
                    command_says.pages.join(", ")
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        let page = |title: &str, path: &str| Page {
            title: title.into(),
            path: path.into(),
            ..Page::default()
        };
        Index { pages: vec![page("button", "reference/button"), page("Lists", "guides/lists")] }
    }

    #[test]
    fn an_answer_that_differs_is_named() {
        let answer = |nothing, path: &str| Answer { nothing, pages: vec![path.into()] };
        let asked = ["button".to_string(), "lists".to_string()];
        let same = [answer(false, "reference/button"), answer(false, "guides/lists")];
        assert!(differences(&index(), &asked, &same).is_empty());
        let other = [answer(false, "guides/lists"), answer(true, "guides/lists")];
        let problems = differences(&index(), &asked, &other);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("\"button\"") && problems[0].contains("guides/lists"));
        assert_eq!(differences(&index(), &asked, &same[..1]).len(), 1);
    }

    #[test]
    fn every_title_is_asked_for() {
        let asked = questions(&index());
        assert!(asked.contains(&"button".to_string()) && asked.contains(&"butto".to_string()));
        assert_eq!(asked.len(), 2 + 1 + PHRASES.len());
    }
}
