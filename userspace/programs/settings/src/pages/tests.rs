// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds every page to the table, the settings files, the words, the
//! manual and the list for the desktop's search.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use settings_file::desktop::Whose;
use settings_file::{windows, with};

use super::*;
use crate::key::Held;
use crate::search;
use crate::store::Store;

/// Whether `key` takes `value`: laid over the settings, it is there.
fn takes(key: Key, value: &Value) -> bool {
    if let Key::Windows(name) = key {
        return windows::takes(name).is_some_and(|takes| takes.takes(value));
    }
    let (group, name) = key.path();
    let text = with(None, group.as_slice(), name, value).unwrap();
    let mut held = Held::default();
    held.lay(key.file(), &text, Whose::Person);
    held.value(key) == *value
}

#[test]
fn every_key_of_a_page_is_one_of_its_file_s() {
    for page in PAGES {
        for key in page.keys().iter().chain(page.pins) {
            assert!(key.exists(), "{}: {key:?}", page.id);
        }
    }
}

#[test]
fn no_key_is_on_two_pages() {
    let mut seen = BTreeSet::new();
    for page in PAGES {
        for key in page.keys().iter().chain(page.pins) {
            // People look for the look's keys on Accessibility too, and for
            // the taskbar's clock on Date and time, which have them besides
            // the page that is their home. How things open is one switch for
            // the desktop and Atlas.
            let both = page.id == "atlas" && *key == Key::Desktop("icons.one_press");
            let also = both || ["accessibility", "date-and-time"].contains(&page.id);
            let also = also && seen.contains(key);
            assert!(seen.insert(*key) || also, "{}: {key:?} is on another page or twice", page.id);
        }
    }
}

#[test]
fn every_answer_of_a_row_is_one_that_its_key_takes() {
    for page in PAGES {
        for row in (page.rows)() {
            assert!(row.is_whole(), "{}: a slider without its values", page.id);
            for (key, answer) in row.answers() {
                assert!(takes(key, &answer), "{}: {key:?} is not {answer}", page.id);
            }
        }
    }
}

#[test]
fn the_launcher_of_settings_names_every_page_in_their_order() {
    // The desktop opens no page that the launcher does not name.
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let launcher = launchers::system_launcher(&folder, "settings").unwrap();
    let pages: Vec<&str> = PAGES.iter().map(|page| page.id).collect();
    assert_eq!(launcher.pages, pages);
}

#[test]
fn every_page_has_an_id_a_title_and_words() {
    let mut ids = BTreeSet::new();
    for page in PAGES {
        let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        assert!(!page.id.is_empty() && page.id.bytes().all(plain), "{:?}", page.id);
        assert!(ids.insert(page.id), "{} is there twice", page.id);
        for text in [(page.title)(), (page.words)()] {
            assert!(!text.in_english().trim().is_empty(), "{}", page.id);
        }
        for row in (page.rows)().iter().filter(|row| !row.keys().is_empty()) {
            assert!(row.title().is_some(), "{}: a row that no search can show", page.id);
        }
    }
}

#[test]
fn the_pages_are_in_the_order_of_the_tree() {
    let place = |page: &Page| Group::ALL.iter().position(|group| *group == page.group);
    assert!(PAGES.iter().map(place).is_sorted());
}

#[test]
fn a_search_finds_every_page_by_its_title_and_a_row_by_its_words() {
    let folder = crate::tests::Folder::with("", "");
    let store = Store::new(folder.files(), false);
    for page in PAGES {
        let title = (page.title)().in_english();
        assert_eq!(search::found(&title, &store)[0].page, page.id, "{title}");
    }
    let found = search::found("date show", &store);
    assert_eq!((found[0].page, found[0].row), ("taskbar", Some("taskbar.date")));
    assert!(search::found("  ", &store).is_empty());
    assert!(search::found("no such thing", &store).is_empty());
}

#[test]
fn a_search_has_first_what_is_called_that_and_finds_a_heading_s_first_row() {
    let folder = crate::tests::Folder::with("", "");
    let store = Store::new(folder.files(), false);
    let first = |asked: &str| {
        let found = search::found(asked, &store).into_iter().next();
        // Without the marks around the words that are filled in.
        found
            .map(|found| (found.page, found.row, found.title.replace(['\u{2068}', '\u{2069}'], "")))
    };
    let reader = |title: &str| Some(("accessibility", Some("reader"), title.to_owned()));
    // Shortcuts, a page before it, has these words in the names of three keys.
    assert_eq!(first("read the screen aloud"), reader("Read the screen aloud (Accessibility)"));
    assert_eq!(first("Screen reader"), reader("Screen reader (Accessibility)"));
    // A row that its heading and its own words find is there once.
    let found = search::found("screen reader", &store);
    let rows = found.iter().filter(|found| found.row == Some("reader"));
    assert_eq!(rows.count(), 1);
}

#[test]
fn a_search_leaves_out_the_rows_that_the_computer_does_not_have() {
    let folder = crate::tests::Folder::with("", "");
    let of = |store: &Store, row| {
        let found = search::found("brightness", store);
        found.iter().any(|found| found.row == Some(row))
    };
    assert!(!of(&Store::new(folder.files(), false), "brightness"));
    fs::create_dir_all(folder.files().computer.backlight.join("acpi_video0")).unwrap();
    assert!(of(&Store::new(folder.files(), false), "brightness"));
}

/// The file `name` of the repository.
fn text_of(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

#[test]
fn permissions_has_nothing_that_an_ai_client_is_offered() {
    let page = PAGES.iter().find(|page| page.id == "permissions").unwrap();
    let settings = (page.rows)().iter().flat_map(|row| row.settings(page.id)).collect::<Vec<_>>();
    assert!(settings.iter().all(|its| its.ai == crate::ai::Ai::Never));
}

#[test]
fn the_list_for_the_desktop_s_search_is_what_the_program_prints() {
    let list = text_of("search.json");
    assert!(list == search::list(), "write `settings --search-list` to search.json");
}

#[test]
fn the_manual_lists_every_page() {
    let manual = text_of("../../../docs/man/settings.1.scd");
    let pages = manual.split("# PAGES").nth(1).and_then(|rest| rest.split("\n# ").next());
    let listed: Vec<&str> = pages
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix('*')?.strip_suffix('*'))
        .collect();
    assert_eq!(listed, PAGES.iter().map(|page| page.id).collect::<Vec<_>>());
}
