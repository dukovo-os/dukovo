// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages of Settings, for the Super menu's search: the list that
//! settings(1) prints with `--search-list` and that the image has as
//! [`FILE`].
//!
//! The desk reads it once, off the thread that draws. A file that does not
//! read is said once in the system log, which `log` shows, and the search
//! then finds no page.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

/// Where the list is.
pub const FILE: &str = "/system/resources/settings/search.json";

/// The most of the file that is read: the list of some tens of pages is a
/// few kibibytes.
const BYTES_MOST: u64 = 256 * 1024;

/// The most pages, a few times what the tree of Settings has.
const PAGES_MOST: usize = 64;

/// The most characters of a page's ID, title and group, which show in one
/// line.
const NAME_MOST: usize = 100;

/// The most words of one page: every label and description on it.
const WORDS_MOST: usize = 512;

/// A page of Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// What `settings` takes to open it.
    pub id: String,
    /// What it is called.
    pub title: String,
    /// The group of the tree it is in.
    pub group: String,
    /// The words it is found by, besides its title, each once.
    pub words: Vec<String>,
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
    Ok(list.iter().filter_map(page).take(PAGES_MOST).collect())
}

fn page(entry: &Value) -> Option<Page> {
    let name = |key: &str| {
        let name = entry.get(key)?.as_str()?;
        let right = !name.is_empty() && !name.chars().any(char::is_control);
        right.then(|| name.chars().take(NAME_MOST).collect::<String>())
    };
    let words = entry.get("words")?.as_str()?.split_whitespace();
    let words = words.filter(|word| !word.chars().any(char::is_control));
    // Its sentences share many, which each letter of a search would look at
    // again.
    let mut had = HashSet::new();
    let words = words.filter(|word| had.insert(word.to_lowercase()));
    let cut = |word: &str| word.chars().take(NAME_MOST).collect();
    Some(Page {
        id: name("id")?,
        title: name("title")?,
        group: name("group")?,
        words: words.take(WORDS_MOST).map(cut).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_its_id_title_group_and_words() {
        let list = r#"[{"id": "taskbar", "title": "Taskbar", "group": "Personalize",
            "words": "size  edge Size edge"}]"#;
        let page = &pages(list).unwrap()[0];
        assert_eq!((page.id.as_str(), page.title.as_str()), ("taskbar", "Taskbar"));
        assert_eq!(
            (page.group.as_str(), page.words.as_slice()),
            ("Personalize", &["size".to_owned(), "edge".to_owned()][..])
        );
    }

    #[test]
    fn an_entry_that_cannot_show_is_left_out_and_the_rest_stay() {
        let list = r#"[{"id": "a", "title": "A\u001b[2J", "group": "G", "words": ""},
            {"title": "B", "group": "G", "words": ""},
            {"id": "c", "title": "C", "group": "G", "words": "x\u0001 y"}]"#;
        let pages = pages(list).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!((pages[0].id.as_str(), pages[0].words.as_slice()), ("c", &["y".to_owned()][..]));
    }

    #[test]
    fn the_pages_and_what_is_read_of_each_have_bounds() {
        let words: Vec<String> = (0..2000).map(|at| format!("w{at}")).collect();
        let entry = serde_json::json!({
            "id": "a", "title": "t".repeat(500), "group": "G", "words": words.join(" "),
        });
        let pages = pages(&Value::from(vec![entry; 100]).to_string()).unwrap();
        assert_eq!(pages.len(), PAGES_MOST);
        assert_eq!((pages[0].title.len(), pages[0].words.len()), (NAME_MOST, WORDS_MOST));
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
