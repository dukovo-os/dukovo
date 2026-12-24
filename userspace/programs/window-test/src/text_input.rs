// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program's side of text input (windowd's ADR 1034): a field that
//! enables a text input, and the text an input method sends it
//! (`zwp_text_input_v3`).
//!
//! A program is told nothing of text input until it asks to be
//! ([`Client::use_text_input`]). The events that an input method sends
//! are kept until the `done` that ends them and told as one
//! ([`Heard::Text`]), as a program applies them.

use wayland_client::{Connection, Dispatch, QueueHandle};
pub use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ContentHint, ContentPurpose,
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};

use crate::{Client, Heard, Outcome, Told};

/// What an input method sent a text input between two `done` events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSent {
    /// How many commits the program had made, as the window server
    /// counted them. A program applies the events only if that is how
    /// many it made.
    pub serial: u32,
    /// The text being composed, and where its cursor starts and ends
    /// in it.
    pub preedit: Option<(String, i32, i32)>,
    /// The text to insert.
    pub commit: Option<String>,
    /// How many bytes to delete before the cursor and after it.
    pub delete: Option<(u32, u32)>,
}

/// The program's text input object, and what it was sent.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub(crate) manager: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
    object: Option<zwp_text_input_v3::ZwpTextInputV3>,
    /// A second text input of the same seat, which a well-behaved
    /// program never enables beside the first.
    second: Option<zwp_text_input_v3::ZwpTextInputV3>,
    /// How many times the program committed.
    commits: u32,
    /// What came since the last `done`.
    coming: TextSent,
}

impl Client {
    /// Has the program a text input, which the window server enters
    /// for the window while it has the keyboard ([`Heard::TextInput`]).
    ///
    /// # Errors
    ///
    /// When the window server offers no text input, or is gone.
    pub fn use_text_input(&mut self) -> Outcome {
        if self.told.text_input.object.is_some() {
            return Ok(());
        }
        let handle = self.queue.handle();
        let (Some(manager), Some(seat)) = (&self.told.text_input.manager, &self.told.seat) else {
            return Err("the window server offers no text input".into());
        };
        self.told.text_input.object = Some(manager.get_text_input(seat, &handle, ()));
        self.connection.flush().map_err(|err| err.to_string())
    }

    /// Enables the text input for a field of the `purpose` and the
    /// `hints` that holds `surrounding` and has its cursor at byte
    /// `cursor`, and commits.
    ///
    /// # Errors
    ///
    /// When the program has no text input ([`Client::use_text_input`]),
    /// or the window server is gone.
    pub fn enable_text_input(
        &mut self,
        purpose: ContentPurpose,
        hints: ContentHint,
        surrounding: &str,
        cursor: i32,
    ) -> Outcome {
        self.ask_text_input(purpose, hints, surrounding, cursor)?;
        self.commit_text_input()
    }

    /// Asks what [`Client::enable_text_input`] does, without the commit
    /// that has the window server take it in. The window server has read
    /// the requests when this returns, so what it does with them does not
    /// depend on what changes after.
    ///
    /// # Errors
    ///
    /// As [`Client::enable_text_input`].
    pub fn ask_text_input(
        &mut self,
        purpose: ContentPurpose,
        hints: ContentHint,
        surrounding: &str,
        cursor: i32,
    ) -> Outcome {
        let object = self.told.text_input.object.as_ref().ok_or("no text input")?;
        object.enable();
        object.set_surrounding_text(surrounding.to_owned(), cursor, cursor);
        object.set_content_type(hints, purpose);
        self.sent()
    }

    /// Says that the text cursor is at `at` on the window, with the size
    /// `size`, and commits.
    ///
    /// # Errors
    ///
    /// As [`Client::enable_text_input`].
    pub fn place_text_cursor(&mut self, at: (i32, i32), size: (i32, i32)) -> Outcome {
        let object = self.told.text_input.object.as_ref().ok_or("no text input")?;
        object.set_cursor_rectangle(at.0, at.1, size.0, size.1);
        self.commit_text_input()
    }

    /// Makes a second text input and enables it, with a commit, for a
    /// field that holds `surrounding`, as a program that breaks the
    /// protocol's rule of one enabled text input does. What it is sent
    /// is heard as the first's is.
    ///
    /// # Errors
    ///
    /// When the window server offers no text input, or is gone.
    pub fn enable_second_text_input(&mut self, surrounding: &str) -> Outcome {
        let handle = self.queue.handle();
        let kept = &mut self.told.text_input;
        let (Some(manager), Some(seat)) = (&kept.manager, &self.told.seat) else {
            return Err("the window server offers no text input".into());
        };
        let second = kept.second.insert(manager.get_text_input(seat, &handle, ()));
        second.enable();
        second.set_surrounding_text(surrounding.to_owned(), 0, 0);
        second.commit();
        self.sent()
    }

    /// Disables the text input, and commits.
    ///
    /// # Errors
    ///
    /// As [`Client::enable_text_input`].
    pub fn disable_text_input(&mut self) -> Outcome {
        self.told.text_input.object.as_ref().ok_or("no text input")?.disable();
        self.commit_text_input()
    }

    /// Commits what the program asked of the text input, if anything,
    /// and waits until the window server has the commit.
    ///
    /// # Errors
    ///
    /// As [`Client::enable_text_input`].
    pub fn commit_text_input(&mut self) -> Outcome {
        self.told.text_input.object.as_ref().ok_or("no text input")?.commit();
        self.told.text_input.commits += 1;
        self.sent()
    }

    /// How many times the program committed its text input.
    pub fn text_input_commits(&self) -> u32 {
        self.told.text_input.commits
    }
}

impl Dispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for Told {
    fn event(
        _told: &mut Told,
        _manager: &zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        _event: zwp_text_input_manager_v3::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
    }
}

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for Told {
    fn event(
        told: &mut Told,
        _object: &zwp_text_input_v3::ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        use zwp_text_input_v3::Event;
        let coming = &mut told.text_input.coming;
        match event {
            Event::Enter { .. } => told.heard.push_back(Heard::TextInput(true)),
            Event::Leave { .. } => told.heard.push_back(Heard::TextInput(false)),
            Event::PreeditString { text, cursor_begin, cursor_end } => {
                coming.preedit = Some((text.unwrap_or_default(), cursor_begin, cursor_end));
            }
            Event::CommitString { text } => coming.commit = Some(text.unwrap_or_default()),
            Event::DeleteSurroundingText { before_length, after_length } => {
                coming.delete = Some((before_length, after_length));
            }
            Event::Done { serial } => {
                let sent = TextSent { serial, ..std::mem::take(coming) };
                told.heard.push_back(Heard::Text(sent));
            }
            _ => {}
        }
    }
}
