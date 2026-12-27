// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps DukUI's speed is measured with, each a program of its own
//! (`src/bin`), so that its size and its memory are those of one app.
//! `dukui-speed` (`main.rs`) starts them, drives them and measures; it finds
//! them by the app IDs here. All of them are for test machines and are in no
//! image.

#![forbid(unsafe_code)]

#[cfg(target_os = "radix")]
use dukui_shared as _;

pub mod canvas;
pub mod clock;
pub mod counter;
pub mod editor;
#[cfg(feature = "atlas")]
pub mod file_service;
pub mod files;
pub mod game;
pub mod hung;
pub mod load;
pub mod motion;
pub mod photos;
pub mod pictures;
#[cfg(feature = "desktop")]
pub mod places;
pub mod redraw;
pub mod window;

/// The app ID of `speed-atlas`, which is Atlas's own.
pub const ATLAS: &str = "org.dukovo.atlas";

/// The app ID of `speed-canvas`.
pub const CANVAS: &str = "org.dukovo.speed.canvas";

/// The app ID of `speed-editor`.
pub const EDITOR: &str = "org.dukovo.speed.editor";

/// The app ID of `speed-game`.
pub const GAME: &str = "org.dukovo.speed.game";

/// The app ID of `speed-motion`.
pub const MOTION: &str = "org.dukovo.speed.motion";

/// The app ID of `speed-pictures`.
pub const PICTURES: &str = "org.dukovo.speed.pictures";

/// The app ID of `speed-redraw`.
pub const REDRAW: &str = "org.dukovo.speed.redraw";

/// The app ID of `speed-window`.
pub const WINDOW: &str = "org.dukovo.speed.window";

/// The app ID of `speed-counter`.
pub const COUNTER: &str = "org.dukovo.speed.counter";

/// The app ID of `speed-notes`, which is the Notes app's own.
pub const NOTES: &str = "org.dukovo.notes";

/// The app IDs of `speed-clock -1` and `-2`.
pub const CLOCKS: [&str; 2] = ["org.dukovo.speed.clock1", "org.dukovo.speed.clock2"];

/// The app IDs of `speed-counter -1` to `-10`.
pub const COUNTERS: [&str; 10] = [
    "org.dukovo.speed.counter1",
    "org.dukovo.speed.counter2",
    "org.dukovo.speed.counter3",
    "org.dukovo.speed.counter4",
    "org.dukovo.speed.counter5",
    "org.dukovo.speed.counter6",
    "org.dukovo.speed.counter7",
    "org.dukovo.speed.counter8",
    "org.dukovo.speed.counter9",
    "org.dukovo.speed.counter10",
];

/// The one of `ids` that the argument `asked` names by its number from 1, as
/// `-3`, or the first where it names none.
#[must_use]
pub fn numbered(ids: &[&'static str], asked: Option<&str>) -> &'static str {
    let number = asked.and_then(|word| word.strip_prefix('-')?.parse::<usize>().ok());
    number.and_then(|number| ids.get(number.checked_sub(1)?)).unwrap_or(&ids[0])
}

#[cfg(test)]
mod tests {
    use dukui::testing::{Role, TestApp};
    use dukui_notes::samples::many_notes;
    use dukui_notes::{NoteStore, notes_app_with};

    use super::*;

    /// What the row `type_ahead` does, in a library of a hundred notes.
    #[test]
    fn typing_to_the_notes_list_finds_the_newest_note_the_word_starts() {
        let mut app = TestApp::new(notes_app_with(|| NoteStore::in_memory(many_notes(100))));
        app.settle();
        app.click(Role::ListItem, "Note 100");
        app.press("Home");
        app.type_text("note 5");
        app.settle();
        assert!(app.find(Role::ListItem, "Note 59").has_focus());
    }

    #[test]
    fn a_number_names_one_of_the_ids() {
        assert_eq!(numbered(&CLOCKS, Some("-2")), CLOCKS[1]);
        for none in [None, Some("-0"), Some("-3"), Some("2"), Some("-x")] {
            assert_eq!(numbered(&CLOCKS, none), CLOCKS[0], "{none:?}");
        }
    }
}
