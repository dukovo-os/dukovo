// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! F1, which opens Help at what speaks of the page.

use super::*;
use crate::pages::PAGES;
use crate::window::help_on;

/// What F1 opened last.
fn opened(app: &mut TestApp) -> String {
    app.press("F1");
    app.opened_links().last().expect("a page of Help").url().as_str().to_owned()
}

#[test]
fn f1_opens_the_answer_for_the_page_that_shows() {
    let mut stage = Stage::new();
    assert_eq!(opened(&mut stage.app), "manual://1/settings");
    stage.app.run(WindowCommand::Go("wallpaper"));
    assert_eq!(opened(&mut stage.app), "manual://help/change-the-wallpaper");
}

#[test]
fn every_page_of_help_that_f1_opens_is_there() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    for page in PAGES {
        let named = help_on(page.id);
        let file = match named.split_once('(') {
            Some((name, _)) => docs.join(format!("man/{name}.1.scd")),
            None => docs.join(format!("help/answers/{named}.md")),
        };
        assert!(file.is_file(), "{}: {named}", page.id);
    }
}

/// A search in Settings has the answers that Help itself finds, read from the
/// very pages of Help.
#[test]
fn a_search_has_the_answers_of_help_under_it_and_opens_help_at_one() {
    let folder = Folder::with("", "");
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    let from = help_pack::make::Sources {
        handbook: &docs.join("handbook/src"),
        man: &docs.join("man"),
        answers: &docs.join("help/answers"),
        programs: None,
    };
    fs::create_dir_all(folder.files().computer.help.parent().unwrap()).unwrap();
    fs::write(folder.files().computer.help, help_pack::make::pack(&from).unwrap()).unwrap();
    let mut stage = Stage::opened(folder);
    stage.app.press("Ctrl+F");
    stage.app.type_text("wallpaper");
    stage.until(|app| app.names(Role::Heading).iter().any(|name| name == "Answers in Help"));
    stage.app.resize(1040, 1000);
    stage.app.check_accessibility();
    stage.app.snapshot("results-help");
    stage.app.click(Role::Link, "Open Change the wallpaper");
    stage.app.settle();
    let opened = stage.app.opened_links();
    assert_eq!(opened.last().unwrap().url().as_str(), "manual://help/change-the-wallpaper");
}

/// Without its pages the search has the settings alone.
#[test]
fn a_search_without_the_pages_of_help_has_the_settings_alone() {
    let mut stage = Stage::new();
    stage.app.press("Ctrl+F");
    stage.app.type_text("wallpaper");
    stage.app.settle();
    stage.app.expect_none(Role::Heading, "Answers in Help");
    let _ = stage.app.find_containing(Role::Heading, "Results for");
}
