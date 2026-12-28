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
