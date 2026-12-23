// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps DukUI's speed is measured with, each a program of its own
//! (`src/bin`), so that its size and its memory are those of one app.
//! `dukui-speed` (`main.rs`) starts them, drives them and measures; it finds
//! them by the app IDs here. All of them are for test machines and are in no
//! image.

#![forbid(unsafe_code)]

pub mod canvas;
pub mod counter;
pub mod editor;
pub mod load;
pub mod window;

/// The app ID of `speed-canvas`.
pub const CANVAS: &str = "org.dukovo.speed.canvas";

/// The app ID of `speed-editor`.
pub const EDITOR: &str = "org.dukovo.speed.editor";

/// The app ID of `speed-window`.
pub const WINDOW: &str = "org.dukovo.speed.window";

/// The app ID of `speed-counter`.
pub const COUNTER: &str = "org.dukovo.speed.counter";

/// The app ID of `speed-notes`, which is the Notes app's own.
pub const NOTES: &str = "org.dukovo.notes";

#[cfg(test)]
mod tests {
    use dukui::testing::{Role, TestApp};
    use dukui_notes::samples::many_notes;
    use dukui_notes::{NoteStore, notes_app_with};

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
}
