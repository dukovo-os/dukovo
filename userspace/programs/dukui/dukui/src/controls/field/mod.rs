// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fields that take text (sections 10.1, 10.2 and 14.6 of the design):
//! `text_field`, `search_field`, `password_field` and `text_area`, which
//! edit a string or a secret.
//!
//! Every field shares `input`: the editing core, the layouts and the
//! translation of the window's events into intents. `frame` draws the
//! sunken box and the notes under it, `steps` is what Undo takes back, and
//! `find_bar` searches a text, of a code editor and of two versions.

mod draft;
mod editor;
pub(in crate::controls) mod find_bar;
pub(crate) mod frame;
mod input;
mod line;
mod number;
mod pattern;
mod steps;
mod suggestions;
mod token_field;

pub(crate) use draft::{Draft, draft_field};
pub(crate) use editor::AboutAsk;
pub use editor::{
    CodeEditor, Decoration, Decorations, Diagnostic, Diagnostics, Editor, Folds, GutterMark,
    GutterMarks, Indent, Severity, code_editor, text_editor,
};
pub(in crate::controls) use editor::{Merged, hidden_in, paint_mark, stand_ins};
pub(in crate::controls) use input::cover;
pub use line::{Field, combo_field, password_field, search_field, text_area, text_field};
pub(crate) use number::Glyphs;
pub use number::{NumberField, number_field, stepper};
pub use pattern::{Groups, InputPattern, Template};
pub use suggestions::Suggestion;
pub(crate) use suggestions::{Offered, SuggestionsAsk};
pub use token_field::{TokenField, TokenLook, token_field};

#[cfg(all(test, feature = "testing"))]
mod tests;
