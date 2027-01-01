// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field that renames a list's item in place (`.edit_row`): a text
//! field that keeps the person's edits in a draft of the item's name and
//! sends the app nothing. It tells its list how the draft ended, and what
//! it holds at each change, so that the list can say what is wrong with it.
//!
//! The field is as low as the text it stands in for, so the row keeps its
//! height, and the list shows the reason a name is refused, over the rows
//! below.

use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_text::TextAlign;
use dukui_text::edit::Selection;

use super::line::sealed::Value;
use super::line::{Edits, LineKind, LineWidget, Look};
use crate::Text;
use crate::command::Route;
use crate::element::{Act, Element, Kind, Node};
use crate::standard::Standard;
use crate::widget::{Content, DraftEnd, Event, EventCx, Handled, KeyPhase, SubmitLabel};

/// What the field of an item being renamed holds.
pub(crate) struct Draft {
    /// The item's name, which the draft starts as.
    pub(crate) name: String,
    /// How much of the name is selected as the field opens, in bytes from
    /// its start.
    pub(crate) selected: usize,
    /// Whether Tab ends the draft, for the list to go on with the next item.
    pub(crate) tab_goes_on: bool,
    /// What is wrong with the text the draft holds, for the screen reader;
    /// the list shows it.
    pub(crate) refusal: Option<Text>,
}

/// The node of the field that holds `draft`.
pub(crate) fn draft_field(draft: Draft) -> Rc<Node> {
    let Draft { name, selected, tab_goes_on, refusal } = draft;
    let kind = LineKind {
        value: name,
        shown: Act::new(Rc::new(Standard::Rename), Route::Own),
        edits: Edits::Drafted { selected, tab_goes_on },
        look: Look::Line,
        mono: false,
        placeholder: None,
        content: Content::Text,
        capitalize: None,
        autocorrect: None,
        submit_label: SubmitLabel::Done,
        max_length: None,
        submit: None,
        cancel: None,
        selected: 0..0,
        focus: None,
        error: refusal,
        numbers: None,
        align: TextAlign::Start,
        unit: None,
        suggestions: None,
        tab_completes: false,
        lens_at_end: false,
        pattern: None,
    };
    // The box shows the focus by its line: a ring around it would lie over
    // the rows beside.
    let field = Element::<()>::new(Kind::Widget(Rc::new(kind)), Vec::new(), false);
    field.modified(|modifiers| modifiers.own_ring = true).node
}

impl<V: Value> LineWidget<V> {
    /// Whether the field holds a draft of an item's name.
    pub(super) fn drafts(&self) -> bool {
        matches!(self.kind.edits, Edits::Drafted { .. })
    }

    /// Selects the part of the name that a draft opens with selected, so
    /// typing replaces it.
    pub(super) fn select_draft(&mut self) {
        let Edits::Drafted { selected, .. } = self.kind.edits else { return };
        let end = (0..=selected.min(self.text.len()))
            .rev()
            .find(|at| self.text.is_char_boundary(*at))
            .unwrap_or(0);
        self.input.editing.select(vec![Selection::new(0, end)], &self.text);
    }

    /// Does what only a draft does with `event`: ends with Tab.
    pub(super) fn draft_event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Option<Handled> {
        let Edits::Drafted { tab_goes_on, .. } = self.kind.edits else { return None };
        match event {
            Event::Key(key)
                if tab_goes_on
                    && key.phase() == KeyPhase::Down
                    && *key.key() == Key::Named(Named::Tab)
                    && !(key.modifiers().control || key.modifiers().alt) =>
            {
                cx.end_draft(DraftEnd::Tab { name: self.new_name(), back: key.modifiers().shift });
                Some(Handled::Yes)
            }
            _ => None,
        }
    }

    /// The text of a draft, where it is another than the name it opened
    /// with.
    pub(super) fn new_name(&self) -> Option<String> {
        (self.text != self.value.mirror()).then(|| self.text.clone())
    }
}
