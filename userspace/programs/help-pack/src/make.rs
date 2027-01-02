// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A pack made from the folders its pages lie in: the handbook's chapters in
//! the order of its list, the man pages, and the answers.
//!
//! An answer begins with lines that say where it is listed and what its
//! "Do it" button opens:
//!
//! ```text
//! topic: files
//! do-it: settings://storage
//! icon: drive-harddisk
//! says: See what fills the disk.
//! asks: full space clean
//!
//! # Free room on the disk
//! ```
//!
//! `asks` has words that people ask with and the answer does not say.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io};

use miniz_oxide::deflate::compress_to_vec;

use crate::{DoIt, Index, Kind, MAGIC, Page, Topic, html, scd, words};

/// Where the pages lie.
pub struct Sources<'a> {
    /// The handbook's `src`, with its `SUMMARY.md`.
    pub handbook: &'a Path,
    /// The man pages, `NAME.SECTION.scd`.
    pub man: &'a Path,
    /// The answers, `ID.md`.
    pub answers: &'a Path,
    /// The man pages of the programs that are not the system's own, as
    /// mandoc(1) writes them in HTML: `NAME.SECTION.html`.
    pub programs: Option<&'a Path>,
}

/// The chapters of the handbook that have a topic of their own.
const TOPICS: &[(Topic, &[&str])] = &[
    (Topic::Desktop, &["desktop", "help", "screens", "input", "sound", "laptops", "text-editor"]),
    (Topic::Files, &["files", "your-files", "edit-a-system-file", "settings-files"]),
    (
        Topic::Apps,
        &["bundles", "tools", "python", "go", "nodejs", "linux-programs", "containers", "php"],
    ),
    (Topic::Network, &["networking", "checking-the-network", "ssh", "web-console", "getting-help"]),
    (Topic::Backups, &["updates"]),
    (
        Topic::Privacy,
        &["users", "keyring", "signing-in", "ai-clients", "privacy", "hardening", "secure-boot"],
    ),
    (Topic::Accessibility, &["screen-reader", "text-size-and-keys", "braille-displays"]),
];

/// The pack of the pages of `from`.
///
/// # Errors
///
/// If a folder or a page does not read, two pages have one name, or an
/// answer has no title or names no topic.
pub fn pack(from: &Sources<'_>) -> io::Result<Vec<u8>> {
    let mut made = Made::default();
    for file in files(from.answers, "md")? {
        answer(&mut made, &file)?;
    }
    let summary = read(&from.handbook.join("SUMMARY.md"))?;
    for link in summary.split("](").skip(1) {
        let Some(name) = link.split(')').next().and_then(|name| name.strip_suffix(".md")) else {
            continue;
        };
        let text = without_comments(&read(&from.handbook.join(format!("{name}.md")))?);
        let topic = TOPICS.iter().find(|(_, names)| names.contains(&name));
        let topic = topic.map_or(Topic::Reference, |(topic, _)| *topic);
        let title = title(&text).ok_or_else(|| no(name, "has no title"))?;
        made.add(name, &title, "", Kind::Chapter, topic, None, &text)?;
    }
    let mut manuals = BTreeMap::new();
    for file in files(from.man, "scd")? {
        manual(&mut manuals, &file, scd::markdown(&read(&file)?))?;
    }
    let own: BTreeSet<String> = manuals.values().map(|(id, _)| id.clone()).collect();
    for file in from.programs.map(|folder| files(folder, "html")).transpose()?.unwrap_or_default() {
        manual(&mut manuals, &file, html::markdown(&read(&file)?))?;
    }
    for (id, body) in manuals.values() {
        let text = format!("# {id}\n\n{body}");
        made.add(id, id, &summary_of(body), Kind::Manual, Topic::Commands, None, &text)?;
        if !own.contains(id) {
            made.of_another();
        }
    }
    made.finish()
}

/// Adds the page in `file`, whose Markdown is `body`, to `manuals`, which
/// are in the order of their names, in capitals or not.
fn manual(
    manuals: &mut BTreeMap<(String, String), (String, String)>,
    file: &Path,
    body: String,
) -> io::Result<()> {
    let stem = file.file_stem().and_then(|stem| stem.to_str());
    let Some((name, section)) = stem.and_then(|stem| stem.rsplit_once('.')) else {
        return Err(no(&file.display().to_string(), "has no section in its name"));
    };
    let id = format!("{name}({section})");
    if manuals.insert((id.to_lowercase(), id.clone()), (id.clone(), body)).is_some() {
        return Err(no(&id, "is the name of two pages"));
    }
    Ok(())
}

fn answer(made: &mut Made, file: &Path) -> io::Result<()> {
    let id = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    let text = without_comments(&read(file)?);
    let (front, body) = text.split_once("\n# ").ok_or_else(|| no(id, "has no title"))?;
    let body = format!("# {body}");
    let said = |key: &str| {
        let line = front.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':'));
        line.map(|said| said.trim().to_owned())
    };
    let topic = said("topic")
        .and_then(|topic| serde_json::from_value::<Topic>(serde_json::Value::String(topic)).ok());
    let topic = topic.ok_or_else(|| no(id, "names no topic"))?;
    let do_it = said("do-it").map(|link| {
        let [icon, says] =
            ["icon", "says"].map(|key| said(key).ok_or_else(|| no(id, "lacks a line")));
        Ok::<_, io::Error>(DoIt { link, icon: icon?, says: says? })
    });
    let title = title(&body).ok_or_else(|| no(id, "has no title"))?;
    made.add(id, &title, "", Kind::Answer, topic, do_it.transpose()?, &body)?;
    made.also(&said("asks").unwrap_or_default());
    Ok(())
}

/// How much a word of an answer's `asks` says about it.
const ASKED: u16 = 60;

/// How hard the pages are pressed together, of 10: it takes the build a
/// second.
const LEVEL: u8 = 9;

/// A pack that is being made.
#[derive(Default)]
pub(crate) struct Made {
    index: Index,
    /// The pages' Markdown, each compressed on its own.
    texts: Vec<u8>,
}

impl Made {
    #[expect(clippy::too_many_arguments, reason = "a page's parts")]
    pub(crate) fn add(
        &mut self,
        id: &str,
        title: &str,
        summary: &str,
        kind: Kind,
        topic: Topic,
        do_it: Option<DoIt>,
        text: &str,
    ) -> io::Result<()> {
        if self.index.pages.iter().any(|page| page.id == id) {
            return Err(no(id, "is the name of two pages"));
        }
        let number = u32::try_from(self.index.pages.len()).map_err(io::Error::other)?;
        let mut weights: BTreeMap<String, u16> = BTreeMap::new();
        let mut body: BTreeMap<String, u16> = BTreeMap::new();
        for line in text.lines() {
            let heading = line.starts_with('#');
            for word in words(&plain(line)) {
                if heading {
                    let weight = weights.entry(word).or_default();
                    *weight = (*weight).max(8);
                } else {
                    let count = body.entry(word).or_default();
                    *count = (*count + 1).min(4);
                }
            }
        }
        for (word, count) in body {
            *weights.entry(word).or_default() += count;
        }
        for word in words(do_it.as_ref().map_or("", |do_it| &do_it.says)) {
            *weights.entry(word).or_default() += 8;
        }
        for word in words(summary) {
            *weights.entry(word).or_default() += 12;
        }
        // An answer is what was asked for more often than a long chapter
        // that happens to name it.
        let title_weight = if kind == Kind::Answer { 80 } else { 40 };
        for word in words(title).chain(words(id)) {
            *weights.entry(word).or_default() += title_weight;
        }
        for (word, weight) in weights {
            self.index.words.entry(word).or_default().push((number, weight));
        }
        let at = self.texts.len();
        self.texts.extend(compress_to_vec(text.as_bytes(), LEVEL));
        self.index.pages.push(Page {
            id: id.to_owned(),
            title: title.to_owned(),
            summary: summary.to_owned(),
            kind,
            topic,
            of_another: false,
            do_it,
            at,
            len: self.texts.len() - at,
        });
        Ok(())
    }

    /// Says that the last page is of a program that is not the system's own.
    fn of_another(&mut self) {
        if let Some(page) = self.index.pages.last_mut() {
            page.of_another = true;
        }
    }

    /// Has the last page found by the words `asks` too, as if they stood in
    /// its title.
    fn also(&mut self, asks: &str) {
        let Some(number) = self.index.pages.len().checked_sub(1) else { return };
        let number = u32::try_from(number).unwrap_or(u32::MAX);
        for word in words(asks) {
            let pages = self.index.words.entry(word).or_default();
            match pages.iter_mut().find(|(page, _)| *page == number) {
                Some((_, weight)) => *weight = (*weight).max(ASKED),
                None => pages.push((number, ASKED)),
            }
        }
    }

    pub(crate) fn finish(self) -> io::Result<Vec<u8>> {
        let index = serde_json::to_vec(&self.index).map_err(io::Error::other)?;
        let index = compress_to_vec(&index, LEVEL);
        let len = u32::try_from(index.len()).map_err(io::Error::other)?;
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&index);
        out.extend_from_slice(&self.texts);
        if out.len() > crate::MOST {
            return Err(io::Error::other("the pack is larger than Help reads"));
        }
        Ok(out)
    }
}

/// The words of a line as it is read: without its tags and the addresses of
/// its links.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(['<', ']']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = if rest.starts_with("](") { ')' } else { '>' };
        match rest.find(end) {
            Some(end) if rest.starts_with('<') || end > 1 => {
                out.push(' ');
                rest = &rest[end + 1..];
            }
            _ => {
                out.push(' ');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// What the NAME section says after the name.
fn summary_of(body: &str) -> String {
    let of_name = body.split("## NAME").nth(1).and_then(|rest| rest.trim().split("\n\n").next());
    let said = of_name
        .and_then(|name| name.split_once(" - ").or_else(|| name.split_once(" \u{2014} ")))
        .map(|(_, said)| said);
    plain(said.unwrap_or_default())
        .replace('\\', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn title(text: &str) -> Option<String> {
    let line = text.lines().find_map(|line| line.strip_prefix("# "))?;
    Some(plain(line).replace('`', "").trim().to_owned())
}

/// `text` without its HTML comments, which the kit would show as words.
fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let mut fenced = false;
    while !rest.is_empty() {
        let end = rest.find('\n').map_or(rest.len(), |at| at + 1);
        let line = &rest[..end];
        fenced ^= line.trim_start().starts_with("```");
        match rest.find("<!--").filter(|&at| !fenced && at < end) {
            Some(at) => {
                out.push_str(&rest[..at]);
                let after = &rest[at + 4..];
                rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            }
            None => {
                out.push_str(line);
                rest = &rest[end..];
            }
        }
    }
    out.trim_start().to_owned()
}

fn files(folder: &Path, extension: &str) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|have| have == extension) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn read(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
        .map_err(|why| io::Error::new(why.kind(), format!("{}: {why}", path.display())))
}

fn no(page: &str, what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the page {page} {what}"))
}
