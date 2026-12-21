// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The least a text control does, for the window's tests: a field that
//! edits a `String` through the editing core and sends each edit as its
//! command, with the mark that runs it into the undo step before. It
//! takes typed text, the input method's, the edit commands, a paste's
//! answer, Backspace, Delete, the arrows with Shift or without and a
//! press that places the caret, and offers its selection as the primary
//! selection while it has one. It draws nothing: the tests read its
//! value through the screen reader's tree, and what it shows and the keys
//! it was sent through `shown` and `keys`.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::edit::{ChangeKind, Changes, Editing, Intent, Motion, Stacked, Unit};
use dukui_text::{Options, TextStyle};

use crate::access::{self, Role};
use crate::clipboard::ClipboardData;
use crate::element::{Act, ElementKind, RunMark};
use crate::render::Painter;
use crate::standard::Standard;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Content, Event, EventCx, Focus, Handled, KeyCode,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase, TextInputState, UpdateCx,
};
use crate::{CommandState, Text};

/// What the field says when Cut or Copy finds nothing selected.
pub(super) const NOTHING_SELECTED: &str = "Nothing is selected.";

thread_local! {
    /// What each field shows, by its name, as last laid out: its text with
    /// the composition in it.
    static SHOWN: RefCell<HashMap<&'static str, String>> = RefCell::new(HashMap::new());
    /// The keys each field was sent, in order, by its name.
    static KEYS: RefCell<Vec<(&'static str, KeyPhase, KeyCode)>> = const { RefCell::new(Vec::new()) };
}

/// What the field named `name` shows, the composition in its text.
pub(super) fn shown(name: &str) -> String {
    SHOWN.with_borrow(|shown| shown.get(name).cloned().unwrap_or_default())
}

/// The keys the fields were sent since this was last asked, each with
/// the name of its field and its phase.
pub(super) fn keys() -> Vec<(&'static str, KeyPhase, KeyCode)> {
    KEYS.with_borrow_mut(std::mem::take)
}

/// Forgets what the fields of an earlier test showed and were sent.
pub(super) fn forget() {
    SHOWN.with_borrow_mut(HashMap::clear);
    keys();
}

/// A field showing `text`, named `name`, whose edits `edit` makes into
/// the command it sends.
pub(super) struct FieldKind {
    pub(super) text: String,
    pub(super) name: &'static str,
    pub(super) edit: Rc<dyn Fn(Changes) -> Act>,
}

impl ElementKind for FieldKind {
    fn name(&self) -> &'static str {
        "test-field"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let layouts =
            Stacked::new(cx.env.shaper.clone(), TextStyle::body(), Options::default(), None, 1.0);
        let mut field = Field {
            text: self.text.clone(),
            name: self.name,
            edit: Rc::clone(&self.edit),
            editing: Editing::default(),
            layouts,
            caret: Rect::default(),
        };
        field.lay_out();
        Box::new(field)
    }
}

struct Field {
    /// The text as the field last made it or was given it.
    text: String,
    name: &'static str,
    edit: Rc<dyn Fn(Changes) -> Act>,
    editing: Editing,
    layouts: Stacked,
    /// The caret, from the field's top-left corner, as last laid out.
    caret: Rect,
}

impl Field {
    /// Lays the text out with the composition, and finds the caret in it.
    fn lay_out(&mut self) {
        let splice = self.editing.splice();
        self.layouts.forget();
        self.caret = self.editing.caret(&self.text, &mut self.layouts.over(&self.text, &splice));
        let (shown, _) = self.editing.shown(&self.text, 0..self.text.len());
        SHOWN.with_borrow_mut(|fields| fields.insert(self.name, shown.into_owned()));
    }

    /// Does `intent` and sends the edit it makes, if any; a selection it
    /// changes is offered as the primary selection, and the offer is taken
    /// back when the selection goes, as the line field does.
    fn act(&mut self, cx: &mut EventCx<'_>, intent: Intent) {
        let selected = self.editing.selected_text(&self.text);
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(&self.text, &splice);
        if let Some(changes) = self.editing.act(intent, &self.text, &mut layouts, cx.now()) {
            changes.apply(&mut self.text);
            let mark = RunMark::of(&changes);
            cx.send_text_edit((self.edit)(changes), mark);
        }
        self.lay_out();
        let now = self.editing.selected_text(&self.text);
        if now != selected {
            cx.set_primary_selection(now);
        }
        cx.relayout();
    }

    /// What `standard` does: its intent, if it edits or selects.
    fn standard(&mut self, cx: &mut EventCx<'_>, standard: Standard) -> Option<Intent> {
        let selected = self.editing.selected_text(&self.text);
        match standard {
            Standard::Copy | Standard::Cut => {
                cx.copy(ClipboardData::text(selected?));
                if standard == Standard::Copy {
                    cx.announce(Text::verbatim("Copied"));
                    return None;
                }
                Some(Intent::Cut)
            }
            Standard::Paste | Standard::PasteAsText => {
                cx.paste();
                None
            }
            Standard::SelectAll => Some(Intent::SelectAll),
            Standard::Delete => Some(Intent::DeleteForward(Unit::Character)),
            _ => None,
        }
    }
}

impl AnyWidget for Field {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FieldKind>() else { return };
        self.edit = Rc::clone(&kind.edit);
        if kind.text != self.text {
            // A value the field did not make, as an undo's: each cursor
            // keeps its line and column.
            let old = std::mem::replace(&mut self.text, kind.text.clone());
            self.editing.reset(&old, &self.text);
            self.lay_out();
            cx.relayout();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let splice = self.editing.splice();
        let height = self.layouts.over(&self.text, &splice).size().height.max(20.0);
        room.fit(Size::new(240.0, height))
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if let Event::Key(key) = event {
            KEYS.with_borrow_mut(|keys| keys.push((self.name, key.phase(), key.code())));
        }
        let intent = match event {
            Event::Text(text) => Intent::Type(text.clone()),
            Event::Commit(text) => {
                Intent::Commit { text: text.clone(), kind: ChangeKind::InputMethod }
            }
            Event::Compose(composition) => Intent::Compose(composition.clone()),
            Event::DeleteAround(before, after) => {
                Intent::DeleteAround { before: *before, after: *after }
            }
            Event::Pasted(text) => Intent::Paste(text.clone()),
            Event::Standard(standard) => match self.standard(cx, *standard) {
                Some(intent) => intent,
                None => return Handled::Yes,
            },
            Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
                let extend = key.modifiers().shift;
                match key.key() {
                    Key::Named(Named::Backspace) => Intent::DeleteBackward(Unit::Character),
                    Key::Named(Named::Delete) => Intent::DeleteForward(Unit::Character),
                    Key::Named(Named::Left) => Intent::Move { motion: Motion::Left, extend },
                    Key::Named(Named::Right) => Intent::Move { motion: Motion::Right, extend },
                    _ => return Handled::No,
                }
            }
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && matches!(
                        pointer.button(),
                        Some(PointerButton::Primary | PointerButton::Middle)
                    ) =>
            {
                let at = pointer.position();
                Intent::Place { at: Point::new(at.x, at.y), extend: false }
            }
            _ => return Handled::No,
        };
        self.act(cx, intent);
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TextField);
        node.set_name(Text::verbatim(self.name));
        node.set_value_text(Text::data(&self.text));
    }

    fn text_input(&self) -> Option<TextInputState> {
        Some(TextInputState::of(&self.editing, &self.text, Content::Text, self.caret))
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        let selection = if self.editing.selected_text(&self.text).is_some() {
            CommandState::available()
        } else {
            CommandState::unavailable(Text::verbatim(NOTHING_SELECTED))
        };
        vec![
            (Standard::Cut, selection.clone()),
            (Standard::Copy, selection),
            (Standard::Paste, CommandState::available()),
            (Standard::PasteAsText, CommandState::available()),
            (Standard::SelectAll, CommandState::available()),
            (Standard::Delete, CommandState::available()),
            (Standard::EmojiAndSymbols, CommandState::available()),
        ]
    }
}
