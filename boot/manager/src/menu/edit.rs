// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The edit line of the menu's `e` (design 3.6.5): the start's words before
//! the image's flags and the words after them, with the flags shown between
//! and never changed.

use alloc::string::String;
use alloc::vec::Vec;

use crate::plan::Edit;

/// The most characters the two parts hold together, so that a held key does
/// not grow the line without end.
pub const MAX_LENGTH: usize = 1024;

/// Which part the cursor is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The words before the image's flags.
    Before,
    /// The words after them.
    After,
}

/// What a key did to the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// Nothing: the key does not apply here, or the line is as long as it
    /// may be.
    No,
    /// The cursor moved.
    Cursor,
    /// The text changed.
    Text,
}

/// The line being edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditLine {
    before: Vec<char>,
    flags: String,
    after: Vec<char>,
    part: Part,
    offset: usize,
}

impl EditLine {
    /// The line for `edit`, with the cursor at the end of the last word.
    #[must_use]
    pub fn new(edit: &Edit) -> EditLine {
        let after: Vec<char> = edit.after.chars().collect();
        EditLine {
            before: edit.before.chars().collect(),
            flags: edit.flags.clone(),
            offset: after.len(),
            after,
            part: Part::After,
        }
    }

    /// The words before the image's flags.
    #[must_use]
    pub fn before(&self) -> String {
        self.before.iter().collect()
    }

    /// The image's flags, which never change.
    #[must_use]
    pub fn flags(&self) -> &str {
        &self.flags
    }

    /// The words after the image's flags.
    #[must_use]
    pub fn after(&self) -> String {
        self.after.iter().collect()
    }

    /// The part the cursor is in, and its place in it counted in characters.
    #[must_use]
    pub fn cursor(&self) -> (Part, usize) {
        (self.part, self.offset)
    }

    /// The line as the plan starts it.
    #[must_use]
    pub fn edit(&self) -> Edit {
        Edit { before: self.before(), flags: self.flags.clone(), after: self.after() }
    }

    fn text(&mut self) -> &mut Vec<char> {
        match self.part {
            Part::Before => &mut self.before,
            Part::After => &mut self.after,
        }
    }

    /// One place left. At the start of the words after the flags the cursor
    /// jumps over the flags to the end of the words before them.
    pub fn left(&mut self) -> Changed {
        if self.offset > 0 {
            self.offset -= 1;
        } else if self.part == Part::After {
            self.part = Part::Before;
            self.offset = self.before.len();
        } else {
            return Changed::No;
        }
        Changed::Cursor
    }

    /// One place right, over the flags as `left` is.
    pub fn right(&mut self) -> Changed {
        if self.offset < self.text().len() {
            self.offset += 1;
        } else if self.part == Part::Before {
            self.part = Part::After;
            self.offset = 0;
        } else {
            return Changed::No;
        }
        Changed::Cursor
    }

    /// To the start of the words before the flags.
    pub fn home(&mut self) -> Changed {
        self.move_to(Part::Before, 0)
    }

    /// To the end of the words after the flags.
    pub fn end(&mut self) -> Changed {
        let end = self.after.len();
        self.move_to(Part::After, end)
    }

    fn move_to(&mut self, part: Part, offset: usize) -> Changed {
        if (self.part, self.offset) == (part, offset) {
            return Changed::No;
        }
        (self.part, self.offset) = (part, offset);
        Changed::Cursor
    }

    /// Inserts `c` at the cursor. A control character is not text, and a
    /// line feed would start another line of the start request.
    pub fn insert(&mut self, c: char) -> Changed {
        if c.is_control() || self.before.len() + self.after.len() >= MAX_LENGTH {
            return Changed::No;
        }
        let offset = self.offset;
        self.text().insert(offset, c);
        self.offset += 1;
        Changed::Text
    }

    /// Removes the character before the cursor. The flags are not reached:
    /// at the start of the words after them nothing is removed.
    pub fn backspace(&mut self) -> Changed {
        if self.offset == 0 {
            return Changed::No;
        }
        let offset = self.offset - 1;
        self.text().remove(offset);
        self.offset = offset;
        Changed::Text
    }

    /// Removes the character at the cursor.
    pub fn delete(&mut self) -> Changed {
        let offset = self.offset;
        if offset >= self.text().len() {
            return Changed::No;
        }
        self.text().remove(offset);
        Changed::Text
    }
}
