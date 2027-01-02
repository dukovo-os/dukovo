// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages of Settings and the settings on them, for the Super menu's
//! search: the list that settings(1) prints with `--search-list` and that the
//! image has as [`FILE`].
//!
//! The desk reads it once, off the thread that draws. A file that does not
//! read is said once in the system log, which `log` shows, and the search
//! then finds no page. Of one that has too much the first is read.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

/// Where the list is.
pub const FILE: &str = "/system/resources/settings/search.json";

/// The most of the file that is read: the list of some tens of pages with
/// their rows is some tens of kibibytes.
const BYTES_MOST: u64 = 256 * 1024;

/// The most pages, a few times what the tree of Settings has.
const PAGES_MOST: usize = 64;

/// The most rows of one page, a few times what the fullest has.
const PAGE_ROWS_MOST: usize = 64;

/// The most rows of all pages, a few times what they have: each letter that is
/// typed looks at all of them.
const ROWS_MOST: usize = 1024;

/// The most characters of an ID, a title and a group, which show in one
/// line.
const NAME_MOST: usize = 100;

/// The most sentences that find a page or a row, and the most characters of
/// one: the page Shortcuts has the name of each shortcut, some seventy.
const SENTENCES_MOST: usize = 256;
const SENTENCE_MOST: usize = 400;

/// A page of Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// What `settings` takes to open it.
    pub id: String,
    /// What it is called.
    pub title: String,
    /// The group of the tree it is in.
    pub group: String,
    /// The sentences it is found by, besides its title.
    pub words: Vec<String>,
    /// Its rows, from the top.
    pub rows: Vec<Row>,
}

/// A row of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What `settings` takes after the page to open it there.
    pub id: String,
    /// What it is called.
    pub title: String,
    /// The sentences it is found by, besides its title.
    pub words: Vec<String>,
}

/// The ID that a page's row is opened by: the page's own, and the row's
/// behind a slash, as the launcher of Settings takes them.
#[must_use]
pub fn row_id(page: &str, row: &str) -> String {
    format!("{page}/{row}")
}

/// The page that `id` opens, and the row of it if it opens one.
#[must_use]
pub fn page_and_row(id: &str) -> (&str, Option<&str>) {
    id.split_once('/').map_or((id, None), |(page, row)| (page, Some(row)))
}

/// The pages that the file `path` lists.
///
/// # Errors
///
/// Why it lists none, in words for the system log.
pub fn read(path: &Path) -> Result<Vec<Page>, String> {
    let said = |why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
    let mut text = String::new();
    let file = File::open(path).map_err(|why| said(&why))?;
    file.take(BYTES_MOST + 1).read_to_string(&mut text).map_err(|why| said(&why))?;
    if text.len() as u64 > BYTES_MOST {
        return Err(said(&format_args!("is longer than {BYTES_MOST} bytes")));
    }
    pages(&text).map_err(|why| said(&why))
}

/// The pages of the list `text`. An entry that lacks a part, or has a
/// control character in what shows, is left out.
fn pages(text: &str) -> Result<Vec<Page>, String> {
    let list: Value = serde_json::from_str(text).map_err(|why| why.to_string())?;
    let list = list.as_array().ok_or("is not a list")?;
    let mut pages: Vec<Page> = list.iter().filter_map(page).take(PAGES_MOST).collect();
    let mut left = ROWS_MOST;
    for page in &mut pages {
        page.rows.truncate(left);
        left -= page.rows.len();
    }
    Ok(pages)
}

fn page(entry: &Value) -> Option<Page> {
    let rows = entry.get("rows")?.as_array()?;
    Some(Page {
        id: name(entry, "id")?,
        title: name(entry, "title")?,
        group: name(entry, "group")?,
        words: sentences(entry)?,
        rows: rows.iter().filter_map(row).take(PAGE_ROWS_MOST).collect(),
    })
}

/// The row that `entry` is. One whose ID the launcher of Settings does not
/// take could not be opened.
fn row(entry: &Value) -> Option<Row> {
    let is_one_word = |id: &String| !id.contains('/') && launchers::check_id(id).is_ok();
    let id = name(entry, "id").filter(is_one_word)?;
    Some(Row { id, title: name(entry, "title")?, words: sentences(entry)? })
}

/// What `entry` has as `key`, which shows in one line.
fn name(entry: &Value, key: &str) -> Option<String> {
    let name = entry.get(key)?.as_str()?;
    let right = !name.is_empty() && !name.chars().any(char::is_control);
    right.then(|| name.chars().take(NAME_MOST).collect())
}

/// The sentences that find `entry`, which show nowhere. Those that differ in
/// their capitals alone are one, which each letter of a search would look at
/// again.
fn sentences(entry: &Value) -> Option<Vec<String>> {
    let words = entry.get("words")?.as_array()?.iter().filter_map(Value::as_str);
    let mut had = HashSet::new();
    let words = words.take(SENTENCES_MOST).filter(|words| had.insert(words.to_lowercase()));
    Some(words.map(|words| words.chars().take(SENTENCE_MOST).collect()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_its_id_title_group_words_and_rows() {
        let list = r#"[{"id": "taskbar", "title": "Taskbar", "group": "Personalize",
            "words": ["bar panel", "Bar panel"],
            "rows": [{"id": "taskbar-size", "title": "Size", "words": ["Place and look"]}]}]"#;
        let row = Row {
            id: "taskbar-size".into(),
            title: "Size".into(),
            words: vec!["Place and look".into()],
        };
        let page = Page {
            id: "taskbar".into(),
            title: "Taskbar".into(),
            group: "Personalize".into(),
            words: vec!["bar panel".into()],
            rows: vec![row],
        };
        assert_eq!(pages(list).unwrap(), [page]);
        assert_eq!(page_and_row(&row_id("taskbar", "size")), ("taskbar", Some("size")));
        assert_eq!(page_and_row("taskbar"), ("taskbar", None));
    }

    #[test]
    fn an_entry_that_cannot_show_or_open_is_left_out_and_the_rest_stay() {
        let list = r#"[{"id": "a", "title": "A\u001b[2J", "group": "G", "words": [], "rows": []},
            {"title": "B", "group": "G", "words": [], "rows": []},
            {"id": "c", "title": "C", "group": "G", "words": [7, "y"], "rows": [
                {"id": "one", "title": "One\nmore", "words": []},
                {"id": "../two", "title": "Two", "words": []},
                {"id": "three", "title": "Three"},
                {"id": "four", "title": "Four", "words": []}]}]"#;
        let pages = pages(list).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!((pages[0].id.as_str(), pages[0].words.as_slice()), ("c", &["y".to_owned()][..]));
        let rows: Vec<&str> = pages[0].rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(rows, ["four"]);
    }

    #[test]
    fn the_pages_their_rows_and_what_is_read_of_each_have_bounds() {
        let words: Vec<String> = (0..300).map(|at| format!("w{at} {}", "x".repeat(900))).collect();
        let row = serde_json::json!({ "id": "r", "title": "t".repeat(500), "words": words });
        let of = |rows: usize| {
            serde_json::json!({
                "id": "a", "title": "t".repeat(500), "group": "G", "words": words,
                "rows": vec![row.clone(); rows],
            })
        };
        let pages = |pages: Vec<Value>| pages_of(&Value::from(pages).to_string());
        let one = &pages(vec![of(100)])[0];
        assert_eq!(one.rows.len(), PAGE_ROWS_MOST);
        for (title, words) in [(&one.title, &one.words), (&one.rows[0].title, &one.rows[0].words)] {
            assert_eq!((title.len(), words.len()), (NAME_MOST, SENTENCES_MOST));
            assert!(words.iter().all(|words| words.len() == SENTENCE_MOST));
        }
        let many = pages(vec![of(60); 100]);
        assert_eq!(many.len(), PAGES_MOST);
        assert_eq!(many.iter().map(|page| page.rows.len()).sum::<usize>(), ROWS_MOST);
        assert!(many.last().unwrap().rows.is_empty());
    }

    #[test]
    fn nothing_of_the_system_s_own_list_is_cut() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../settings/search.json");
        let list: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let read = read(&file).unwrap();
        let count = |of: &Value, key: &str| of[key].as_array().unwrap().len();
        assert_eq!(read.len(), list.as_array().unwrap().len());
        for (page, its) in read.iter().zip(list.as_array().unwrap()) {
            assert_eq!(page.words.len(), count(its, "words"), "{}", page.id);
            assert_eq!(page.rows.len(), count(its, "rows"), "{}", page.id);
            for (row, its) in page.rows.iter().zip(its["rows"].as_array().unwrap()) {
                let had = (row.id.as_str(), row.title.as_str(), row.words.len());
                let its_id = (its["id"].as_str().unwrap(), its["title"].as_str().unwrap());
                assert_eq!(had, (its_id.0, its_id.1, count(its, "words")));
            }
        }
    }

    fn pages_of(text: &str) -> Vec<Page> {
        pages(text).unwrap()
    }

    #[test]
    fn a_file_that_does_not_read_says_which_it_is() {
        let folder = crate::scratch::folder("pages");
        let file = folder.join("search.json");
        assert!(read(&file).unwrap_err().contains("search.json"));
        std::fs::write(&file, "{}").unwrap();
        assert!(read(&file).unwrap_err().ends_with("is not a list"));
        std::fs::write(&file, " ".repeat(BYTES_MOST as usize + 1)).unwrap();
        assert!(read(&file).unwrap_err().contains("longer than"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
