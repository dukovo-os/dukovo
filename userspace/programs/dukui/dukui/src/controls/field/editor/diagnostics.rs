// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a checker found in a document: each [`Diagnostic`] is a range, how
//! much it matters, what is wrong in the person's words, and the commands
//! that fix it. The editor draws the line under it and the sign beside its
//! line, shows the words and the fixes on a card, and says them to the
//! screen reader (section 14.9 of the design).

use std::ops::Range;
use std::rc::Rc;

use super::decorations::Severity;
use super::marks::Marks;
use crate::command::{Commands, Uses};
use crate::controls::button;
use crate::document::TextDocument;
use crate::element::{Element, IntoElement, Node};
use crate::layout::{Align, Space};
use crate::{Text, col, icon, row, text};

/// The widest the words on a card are, in logical pixels: about sixty
/// letters, which a person reads without losing the line.
pub(super) const WIDEST: f64 = 360.0;

/// A thing found in a document, with what fixes it.
pub struct Diagnostic<C> {
    range: Range<usize>,
    pub(super) severity: Severity,
    pub(super) message: Text,
    fixes: Vec<Rc<dyn Fn() -> Element<C>>>,
}

impl<C: 'static> Diagnostic<C> {
    /// What `message` says of the bytes `range` of a document: a whole
    /// sentence, in the person's words.
    #[must_use]
    pub fn new(range: Range<usize>, severity: Severity, message: impl Into<Text>) -> Diagnostic<C> {
        Diagnostic { range, severity, message: message.into(), fixes: Vec::new() }
    }

    /// Offers `command` to fix it, by its label. A second fix comes after
    /// the first.
    #[must_use]
    pub fn fix<G: Commands>(mut self, command: G) -> Diagnostic<C>
    where
        C: Uses<G>,
    {
        self.fixes.push(Rc::new(move || button(command.clone()).into_element()));
        self
    }
}

/// The diagnostics of a document as it was at one revision, sorted once,
/// when they are made. A clone shares them, so a view hands the ones its
/// component keeps to the editor each time.
pub struct Diagnostics<C>(Rc<Listed<C>>);

struct Listed<C> {
    revision: u64,
    items: Vec<Diagnostic<C>>,
    marks: Marks<Found>,
}

/// What an editor keeps beside the range of a diagnostic: which one it is,
/// and how much it matters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Found {
    pub(super) number: usize,
    pub(super) severity: Severity,
}

impl<C> Clone for Diagnostics<C> {
    fn clone(&self) -> Diagnostics<C> {
        Diagnostics(Rc::clone(&self.0))
    }
}

impl<C> Diagnostics<C> {
    /// `diagnostics` of `document` as it is now, in any order.
    #[must_use]
    pub fn new(
        document: &TextDocument,
        diagnostics: impl IntoIterator<Item = Diagnostic<C>>,
    ) -> Diagnostics<C> {
        let items: Vec<Diagnostic<C>> = diagnostics.into_iter().collect();
        let marks =
            Marks::new(items.iter().enumerate().map(|(number, item)| {
                (item.range.clone(), Found { number, severity: item.severity })
            }));
        Diagnostics(Rc::new(Listed { revision: document.revision(), items, marks }))
    }
}

/// [`Diagnostics`], with the commands of the app hidden.
pub(super) trait Problems {
    /// The same for clones of one list.
    fn id(&self) -> *const ();

    fn revision(&self) -> u64;

    fn marks(&self) -> &Marks<Found>;

    /// What the reader says of the diagnostic `number`: how much it
    /// matters, and its words.
    fn said(&self, number: usize) -> Text;

    /// What a card shows of the diagnostics `numbers`: the sign, the words
    /// and the fixes of each.
    fn card(&self, numbers: &[usize]) -> Vec<Rc<Node>>;
}

impl<C: Commands> Problems for Diagnostics<C> {
    fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    fn revision(&self) -> u64 {
        self.0.revision
    }

    fn marks(&self) -> &Marks<Found> {
        &self.0.marks
    }

    fn said(&self, number: usize) -> Text {
        let item = &self.0.items[number];
        Text::message(item.severity.says()).arg("message", item.message.clone())
    }

    fn card(&self, numbers: &[usize]) -> Vec<Rc<Node>> {
        let one = |&number: &usize| {
            let item = &self.0.items[number];
            let words = text(item.message.clone()).max_width(WIDEST);
            let sign = icon(item.severity.icon(), Text::message(item.severity.word()));
            let mut lines: Vec<Element<C>> =
                vec![row![sign, words].align(Align::Start).into_element()];
            if !item.fixes.is_empty() {
                let fixes = item.fixes.iter().map(|fix| fix());
                lines.push(row(fixes).into_element());
            }
            col(lines).spacing(Space::Related).into_element().node
        };
        numbers.iter().map(one).collect()
    }
}

impl Severity {
    /// The icon beside a line that has one.
    pub(super) fn icon(self) -> &'static str {
        match self {
            Severity::Note => "dialog-information",
            Severity::Warning => "dialog-warning",
            Severity::Mistake => "dialog-error",
        }
    }

    /// The message that says one of it with its words.
    fn says(self) -> &'static str {
        match self {
            Severity::Note => "dukui-editor-note",
            Severity::Warning => "dukui-editor-warning",
            Severity::Mistake => "dukui-editor-mistake",
        }
    }

    /// The message that is its name.
    pub(super) fn word(self) -> &'static str {
        match self {
            Severity::Note => "dukui-editor-note-sign",
            Severity::Warning => "dukui-editor-warning-sign",
            Severity::Mistake => "dukui-editor-mistake-sign",
        }
    }
}
