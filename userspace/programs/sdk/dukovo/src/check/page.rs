// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `dukovo check` says of the folder `page/`, from which the Store
//! shows an app: its texts in each language, its pictures for light and dark,
//! its categories and the words to find it by.
//!
//! ```text
//! page/page.toml              categories = ["office"], words = ["notes"]
//! page/en/about.md            what the app is, in English
//! page/en/new.md              what is new in this version
//! page/de/about.md            the same in another language
//! page/pictures/NAME-light.png and NAME-dark.png
//! ```
//!
//! A project may come from anyone, and its page is shown to many: a link or
//! a file that is too large is not followed or read, and the texts are
//! Markdown without pictures, HTML or links that are not `https`.

use std::path::Path;

use app_build::Result;
use manifest::unseen;
use pulldown_cmark::{Event, Options, Parser, Tag};
use serde::Deserialize;

use super::{Finding, Level};
use crate::advice::Place;
use crate::outside;
use crate::publish::page::size_of;

/// The folder, in the project's.
const FOLDER: &str = "page";

/// The categories the Store has.
const CATEGORIES: [&str; 6] = ["internet", "office", "media", "games", "developer", "tools"];

/// The most categories an app is in, and words it is found by, with the most
/// letters of a word.
const CATEGORIES_MOST: usize = 2;
const WORDS_MOST: usize = 10;
const WORD_MOST: usize = 30;

/// The most letters of each text.
const TEXTS: [(&str, usize); 2] = [("about.md", 4000), ("new.md", 2000)];

/// The most pairs of pictures, the most bytes of one, and the sides.
const PAIRS_MOST: usize = 8;
const PICTURE_MOST: u64 = 2 << 20;
const SIDES: std::ops::RangeInclusive<u32> = 400..=4096;

/// The most entries a folder of the page is listed to.
const ENTRIES_MOST: usize = 100;

/// `page.toml`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct About {
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    words: Vec<String>,
}

/// Says what is missing or wrong in the folder `page/` of the project in
/// `project`; nothing for one that has no such folder.
///
/// # Errors
///
/// If a file cannot be read.
pub fn look(project: &Path, findings: &mut Vec<Finding>) -> Result<()> {
    let folder = project.join(FOLDER);
    if std::fs::symlink_metadata(&folder).is_err() {
        return Ok(());
    }
    let mut page = Page { folder: &folder, findings };
    let Some(entries) = page.entries("")? else { return Ok(()) };
    let mut languages = Vec::new();
    for (name, is_folder) in entries {
        match (name.as_str(), is_folder) {
            ("page.toml", false) | ("pictures", true) => {}
            (name, true) if is_language(name) => languages.push(name.to_string()),
            _ => page.wrong(&name, "the page has no such file", "Delete it or move it out."),
        }
    }
    page.about()?;
    if !languages.iter().any(|language| language == "en") {
        page.wrong("en/about.md", "there is no English text", "Write what the app is in it.");
    }
    for language in &languages {
        page.texts(language)?;
    }
    page.pictures()
}

/// Whether `name` names a language: `de`, `pt-BR`.
fn is_language(name: &str) -> bool {
    let (language, region) = name.split_once('-').unwrap_or((name, "US"));
    (2..=3).contains(&language.len())
        && language.bytes().all(|byte| byte.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// The first character of `text` that a reader does not see and that has no
/// use where it stands, and its place: with one that turns the direction of
/// text, a sentence can read as another. A line's end and a tab are Markdown.
fn first_hidden(text: &str) -> Option<(usize, char)> {
    text.char_indices().find(|&(at, character)| {
        !matches!(character, '\n' | '\r' | '\t')
            && !unseen::shown_as_is(character)
            && !unseen::has_use(&text[..at], character, &text[at + character.len_utf8()..])
    })
}

struct Page<'a> {
    folder: &'a Path,
    findings: &'a mut Vec<Finding>,
}

impl Page<'_> {
    fn say(&mut self, level: Level, file: &str, what: impl Into<String>, fix: impl Into<String>) {
        self.say_at(level, (file, 1), what, fix);
    }

    fn say_at(
        &mut self,
        level: Level,
        (file, line): (&str, usize),
        what: impl Into<String>,
        fix: impl Into<String>,
    ) {
        let place = Place::new(&Path::new(FOLDER).join(file), line);
        let what = format!("{}: {}", place.file, what.into());
        self.findings.push(Finding::new(level, "page", what).at(place).fixed_by(fix));
    }

    fn wrong(&mut self, file: &str, what: impl Into<String>, fix: impl Into<String>) {
        self.say(Level::Error, file, what, fix);
    }

    /// The names in the folder `inside` the page, sorted, and whether each
    /// is a folder; none, said, if it is no folder of its own.
    fn entries(&mut self, inside: &str) -> Result<Option<Vec<(String, bool)>>> {
        // Joined to nothing it would end in `/`, which follows a link.
        let path =
            if inside.is_empty() { self.folder.to_path_buf() } else { self.folder.join(inside) };
        if !std::fs::symlink_metadata(&path).is_ok_and(|about| about.is_dir()) {
            self.wrong(inside, "it is not a folder", "Make it a folder, not a link or a file.");
            return Ok(None);
        }
        let mut names = Vec::new();
        let listed = std::fs::read_dir(&path)
            .map_err(|why| app_build::Error::new(format!("reading {}: {why}", path.display())))?;
        for entry in listed {
            let Ok(entry) = entry else { continue };
            if names.len() == ENTRIES_MOST {
                self.wrong(inside, "it holds too many files", "Keep the page's files alone.");
                return Ok(None);
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().ok();
            if kind.is_some_and(|kind| kind.is_dir() || kind.is_file()) {
                names.push((name, kind.is_some_and(|kind| kind.is_dir())));
            } else {
                let file = Path::new(inside).join(&name).to_string_lossy().into_owned();
                self.wrong(&file, "it is a link", "Put the file itself there.");
            }
        }
        names.sort();
        Ok(Some(names))
    }

    /// The bytes of `file`, if it has `most` at the most; said if not.
    fn read(&mut self, file: &str, most: u64) -> Result<Option<Vec<u8>>> {
        let path = self.folder.join(file);
        if std::fs::metadata(&path).is_ok_and(|about| about.len() > most) {
            let what = format!("it is larger than {most} bytes");
            self.wrong(file, what, "Make it smaller.");
            return Ok(None);
        }
        outside::read_bytes(&path, most).map(Some)
    }

    fn about(&mut self) -> Result<()> {
        const FILE: &str = "page.toml";
        let path = self.folder.join(FILE);
        if !std::fs::symlink_metadata(path).is_ok_and(|about| about.is_file()) {
            self.wrong(FILE, "it is not there", "Write categories = [\"tools\"] in it.");
            return Ok(());
        }
        let Some(bytes) = self.read(FILE, 4096)? else { return Ok(()) };
        let about: About = match toml::from_str(&String::from_utf8_lossy(&bytes)) {
            Ok(about) => about,
            Err(why) => {
                self.wrong(FILE, why.message(), "It takes categories and words alone.");
                return Ok(());
            }
        };
        let list = CATEGORIES.join(", ");
        if !(1..=CATEGORIES_MOST).contains(&about.categories.len()) {
            let what = format!("an app is in one or {CATEGORIES_MOST} categories");
            self.wrong(FILE, what, format!("Name them in categories, from: {list}."));
        }
        for category in &about.categories {
            if !CATEGORIES.contains(&category.as_str()) {
                let what = format!("there is no category {category:?}");
                self.wrong(FILE, what, format!("Take one of: {list}."));
            }
        }
        if let [one, other] = &about.categories[..]
            && one == other
        {
            self.wrong(FILE, "it names a category twice", "Name it once.");
        }
        if about.words.is_empty() {
            let fix = "Add words = [..]: what people type who do not know its name.";
            self.say(Level::Advice, FILE, "there are no words to find it by", fix);
        }
        if about.words.len() > WORDS_MOST {
            let what = format!("there are more than {WORDS_MOST} words");
            self.wrong(FILE, what, "Keep the ones people would type.");
        }
        let long = |word: &&String| word.trim().is_empty() || word.chars().count() > WORD_MOST;
        if about.words.iter().any(|word| long(&word)) {
            let what = format!("a word is empty or longer than {WORD_MOST} letters");
            self.wrong(FILE, what, "Give short words.");
        }
        if about.words.iter().any(|word| unseen::hides_characters(word)) {
            self.wrong(FILE, "a word holds a character that nobody sees", "Type the word again.");
        }
        Ok(())
    }

    fn texts(&mut self, language: &str) -> Result<()> {
        let Some(entries) = self.entries(language)? else { return Ok(()) };
        for (name, is_folder) in &entries {
            if *is_folder || !TEXTS.iter().any(|(text, _)| text == name) {
                let file = format!("{language}/{name}");
                self.wrong(
                    &file,
                    "the page has no such file",
                    "A language has about.md and new.md.",
                );
            }
        }
        for (name, most) in TEXTS {
            let file = format!("{language}/{name}");
            if !entries.iter().any(|(there, is_folder)| there == name && !is_folder) {
                if name == "about.md" {
                    self.wrong(&file, "it is not there", "Write what the app is in it.");
                } else {
                    let fix = "Say in it what changed: people read it before they update.";
                    self.say(Level::Advice, &file, "it is not there", fix);
                }
                continue;
            }
            // A letter takes four bytes at the most.
            let Some(bytes) = self.read(&file, 4 * most as u64)? else { continue };
            let Ok(text) = String::from_utf8(bytes) else {
                self.wrong(&file, "it is not UTF-8 text", "Save it as UTF-8.");
                continue;
            };
            if text.trim().is_empty() {
                self.wrong(&file, "it is empty", "Write the text in it.");
            }
            if text.chars().count() > most {
                let what = format!("it has more than {most} letters");
                self.wrong(&file, what, "Say it shorter.");
            }
            self.markdown(&file, &text);
        }
        Ok(())
    }

    /// Says what in `text` the Store does not show, each once, where it is
    /// first.
    fn markdown(&mut self, file: &str, text: &str) {
        let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
        let mut found = Vec::new();
        for (event, at) in Parser::new_ext(text, options).into_offset_iter() {
            let (what, fix) = match event {
                Event::Start(Tag::Image { .. }) => {
                    ("a text has no pictures".into(), "Put pictures in page/pictures/.")
                }
                Event::Html(_) | Event::InlineHtml(_) => {
                    ("a text has no HTML".into(), "Write it in Markdown.")
                }
                Event::Start(Tag::Link { dest_url, .. }) if !dest_url.starts_with("https://") => (
                    format!("the link to {:?} is not https", &*dest_url),
                    "Link to an https:// address, or write it as words.",
                ),
                _ => continue,
            };
            found.push((at.start, what, fix));
        }
        if let Some((at, hidden)) = first_hidden(text) {
            let what = format!("it holds the character {hidden:?}, which nobody sees");
            found.push((at, what, "Delete it: it can turn or hide the words around it."));
        }
        let mut said = std::collections::BTreeSet::new();
        for (at, what, fix) in found {
            if said.insert(what.clone()) {
                let line = 1 + text[..at].matches('\n').count();
                self.say_at(Level::Error, (file, line), what, fix);
            }
        }
    }

    fn pictures(&mut self) -> Result<()> {
        let there = std::fs::symlink_metadata(self.folder.join("pictures")).is_ok();
        let entries = if there { self.entries("pictures")? } else { Some(Vec::new()) };
        let Some(entries) = entries else { return Ok(()) };
        if entries.is_empty() {
            let fix = "Add pictures/NAME-light.png and NAME-dark.png of the app at work.";
            self.say(Level::Advice, "pictures", "the page has no pictures", fix);
        }
        let mut pairs = std::collections::BTreeMap::<&str, Vec<(u32, u32)>>::new();
        for (name, is_folder) in &entries {
            let file = format!("pictures/{name}");
            let stem = name.strip_suffix(".png").filter(|_| !is_folder);
            let Some(pair) = stem.and_then(|stem| {
                stem.strip_suffix("-light").or_else(|| stem.strip_suffix("-dark"))
            }) else {
                self.wrong(&file, "it is not NAME-light.png or NAME-dark.png", "Rename it.");
                continue;
            };
            let sizes = pairs.entry(pair).or_default();
            let Some(bytes) = self.read(&file, PICTURE_MOST)? else { continue };
            match size_of(&bytes) {
                Some((width, height)) if SIDES.contains(&width) && SIDES.contains(&height) => {
                    sizes.push((width, height));
                }
                Some((width, height)) => {
                    let what = format!("it is {width} by {height} pixels");
                    let fix =
                        format!("Each side is from {} to {} pixels.", SIDES.start(), SIDES.end());
                    self.wrong(&file, what, fix);
                }
                None => self.wrong(&file, "it is not a PNG picture", "Save it as PNG."),
            }
        }
        if pairs.len() > PAIRS_MOST {
            let what = format!("there are more than {PAIRS_MOST} pairs");
            self.wrong("pictures", what, "Show the best.");
        }
        let named = |mode: &str, pair: &str| format!("{pair}-{mode}.png");
        for (pair, sizes) in &pairs {
            let has = |mode| entries.iter().any(|(name, _)| *name == named(mode, pair));
            for (mode, other) in [("light", "dark"), ("dark", "light")] {
                if !has(mode) {
                    let file = format!("pictures/{}", named(other, pair));
                    let fix = format!("Add {} beside it.", named(mode, pair));
                    self.wrong(&file, format!("it has no {mode} one"), fix);
                }
            }
            if let [one, other] = sizes[..]
                && one != other
            {
                let file = format!("pictures/{}", named("dark", pair));
                let fix = "Take both at the same size.";
                self.wrong(&file, "it is not as large as the light one", fix);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
