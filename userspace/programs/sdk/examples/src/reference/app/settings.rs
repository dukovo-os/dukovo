// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Settings that are kept between runs, by the units of a recipe.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{StoredFile, StoredStatus};

// ANCHOR: Settings
#[derive(Settings, Stored, Clone, Default)]
#[stored(name = "cooking")]
struct Cooking {
    /// Shows amounts in metric units.
    metric: bool,
    /// Keeps the screen on while a recipe is open.
    awake: bool,
}
// ANCHOR_END: Settings

#[derive(Default)]
struct Preferences {
    thumbnails: Vec<Vec<u8>>,
    failed: Option<FileError>,
}

#[derive(Commands)]
#[commands(uses(CookingCommand))]
enum PreferencesCommand {
    /// Keeps a shopping list beside the settings.
    SaveList,
    /// Takes how the saving went.
    #[command(internal)]
    Saved(Result<(), FileError>),
}

impl Component for Preferences {
    type Command = PreferencesCommand;

    fn view(&self) -> Element<PreferencesCommand> {
        let cooking = Shared::<Cooking>::of_app();
        col![
            toggle(cooking.get().metric, CookingCommand::Metric),
            toggle(cooking.get().awake, CookingCommand::Awake),
            save_line(),
            button(PreferencesCommand::SaveList),
            self.failed.as_ref().map(|error| text(error.reason())),
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: data_folder
    fn run(&mut self, command: PreferencesCommand, cx: &mut Cx<Self>) {
        match command {
            PreferencesCommand::SaveList => {
                let list = FileRef::at(app::data_folder().join("shopping.txt"));
                let save = async move { list.write("Flour\nEggs\n").await };
                cx.spawn(save, PreferencesCommand::Saved);
            }
            PreferencesCommand::Saved(saved) => self.failed = saved.err(),
        }
    }
    // ANCHOR_END: data_folder

    // ANCHOR: TrimLevel
    fn trim(&mut self, level: TrimLevel) {
        if level >= TrimLevel::Low {
            self.thumbnails.clear();
        }
    }
    // ANCHOR_END: TrimLevel
}

// ANCHOR: cache_folder
/// Where a thumbnail that can be made again is kept.
fn thumbnail_of(recipe: &str) -> std::path::PathBuf {
    app::cache_folder().join(recipe).with_extension("png")
}
// ANCHOR_END: cache_folder

// ANCHOR: stored_status
// ANCHOR: StoredStatus
fn save_line<C>() -> Option<Element<C>> {
    match app::stored_status::<Cooking>() {
        StoredStatus::Failed(error) => Some(text(error.reason()).into_element()),
        _ => None,
    }
}
// ANCHOR_END: StoredStatus
// ANCHOR_END: stored_status

// ANCHOR: StoredFile
/// The name of the file a stored model is kept in, in the data folder.
fn file_name<M: StoredFile>() -> String {
    format!("{}.toml", M::NAME)
}
// ANCHOR_END: StoredFile

fn preferences() -> App {
    App::new("org.example.cooking")
        .stored::<Cooking>()
        .window(|| Window::new(Preferences::default()).size(360.0, 200.0))
}

#[dukui::preview]
fn settings_picture() -> App {
    preferences()
}

#[test]
fn a_switch_sets_the_stored_setting() {
    let mut app = TestApp::new(preferences());
    app.click(Role::CheckBox, "Metric units");
    assert!(app.find(Role::CheckBox, "Metric units").is_checked());
    app.click(Role::Button, "Save shopping list");
    app.settle();
    assert!(app.data_folder().join("shopping.txt").exists());
    assert_eq!(file_name::<Cooking>(), "cooking.toml");
    assert!(thumbnail_of("soup").ends_with("soup.png"));
}
