// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page calls its controls, which is what a person looks for.

use super::*;
use crate::pages::PAGES;
use crate::search::found;
use crate::store::Store;

/// What a person sets something with.
const SETS: [Role; 7] = [
    Role::CheckBox,
    Role::Switch,
    Role::RadioButton,
    Role::ComboBox,
    Role::Slider,
    Role::SpinButton,
    Role::TextField,
];

/// What a person looks for is what the page calls it. The computer's own
/// screens and pictures have names that no list knows.
#[test]
fn a_search_finds_each_control_of_a_page_by_its_name() {
    let mut stage = Stage::on_machine("Wallpaper", "");
    let store = Store::new(stage.folder.files(), false);
    let mut missed = Vec::new();
    for page in PAGES {
        stage.app.run(WindowCommand::Go(page.id));
        stage.app.settle();
        for name in SETS.iter().flat_map(|role| stage.app.names(*role)).collect::<Vec<_>>() {
            let its_own = page.id == "wallpaper"
                && (name.starts_with("Screen ") || WALLPAPERS.contains(&&*name.to_lowercase()));
            if !its_own && !found(&name, &store).iter().any(|found| found.page == page.id) {
                missed.push(format!("{}: {name}", page.id));
            }
        }
    }
    assert!(missed.is_empty(), "the search does not find\n{}", missed.join("\n"));
}
