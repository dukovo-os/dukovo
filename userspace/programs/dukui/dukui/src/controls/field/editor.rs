// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text_editor(&document, make)`: the control for text that may grow
//! past what a string should carry (section 14.6 of the design). It shows
//! a [`TextDocument`] and sends each change as an [`Edit`], which the app
//! applies to its document.
//!
//! The editor keeps a copy of the document, which shares its text, and
//! makes its own edits to it as they are sent, so what the person typed
//! shows before the app has run the command. When the app gives it a
//! document it did not make, the document says how it got there:
//!
//! * the edits since the revision the editor showed are its own, which
//!   the cursors already stand after;
//! * an undo's or a redo's, which are the inverses the editor knows of
//!   its own edits, one after another, and put the cursor on the text they
//!   bring back;
//! * any other, which each cursor is moved through, as the text moves;
//! * or none at all, for a document made afresh, which keeps each cursor
//!   on its line and column.
//!
//! A document at the revision the editor showed while edits it sent are
//! still to come back refused them: the editor shows the document as it
//! is, and its cursors keep their lines and columns.
//!
//! The text is laid out in one piece for each paragraph that holds a
//! cursor or shows, and a screen above and below; the rest are taken to be
//! a line each until they come into view (`Stacked`), so a key costs the
//! same in a document of millions of lines as in a short one.

use std::any::Any;
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;

use dukui_render::geometry::{Rect, Size};
use dukui_text::edit::{Change, ChangeKind, Changes};
use dukui_text::{TextAlign, TextStyle};

use super::frame::{NATURAL_WIDTH, PAD_X, PAD_Y, ink, paint_box, text_box};
use super::input::{Input, Outcome, Rules};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::controls::look::{Shown, control_height, same_act};
use crate::document::{Edit, EditKind, TextDocument};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, RunMark};
use crate::keep::Kept;
use crate::log;
use crate::render::Painter;
use crate::runtime::MOST_IN_A_RUN;
use crate::standard::Standard;
use crate::style::Token;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Content, Event, EventCx, Focus, Handled, LayoutCx,
    PaintCx, TextInputState, UpdateCx,
};
use crate::{CommandState, Text};

/// How many lines tall an editor is when its room has no end.
const LINES: f64 = 12.0;

/// The longest text the editor gives the screen reader as its value, in
/// bytes; a longer document is read by its lines.
const READABLE: usize = 64 * 1024;

/// How many of its own edits the editor remembers, both those the app has
/// not yet given back and those an undo takes back: as many as the longest
/// run of typing that is one step of the history.
const REMEMBERED: usize = MOST_IN_A_RUN;

/// An editor of the document the view gives it, whose changes send the
/// command `make` gives for each [`Edit`].
pub struct Editor<C, G> {
    document: TextDocument,
    command: G,
    name: Option<Text>,
    read_only: bool,
    chosen: Option<Range<usize>>,
    look: Look,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// How an editor shows its text.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    /// In the font whose letters are all as wide.
    mono: bool,
    /// With no box around it.
    flat: bool,
    /// The parts that have a color of their own, in the order of the text.
    colors: Rc<[(Range<usize>, Token)]>,
}

impl Look {
    fn style(&self) -> TextStyle {
        if self.mono { TextStyle::mono() } else { TextStyle::body() }
    }
}

/// An editor showing `document`, whose changes send the command `make`
/// gives for each [`Edit`]. The app applies it with
/// [`TextDocument::apply`] and records the edit it gives back with
/// `cx.undo`.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, and when the view shows the editor without
/// [`accessible_name`](Editor::accessible_name), naming the command.
#[track_caller]
pub fn text_editor<C, G>(document: &TextDocument, make: impl Fn(Edit) -> G) -> Editor<C, G>
where
    G: Commands + SetsValue<Edit>,
{
    let probe = Edit::replace(0..0, "");
    let command = make(probe.clone());
    debug_assert!(
        command.clone().with_value(Edit::replace(0..0, "x")) == make(Edit::replace(0..0, "x")),
        "the `make` of the editor for {command:?} does more than place its argument in the \
         command's value field: it must make the same command for either edit"
    );
    Editor {
        document: document.clone(),
        command,
        name: None,
        read_only: false,
        chosen: None,
        look: Look::default(),
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C, G: Commands> Editor<C, G> {
    /// Names the editor for the screen reader and a form's label: an
    /// editor's command is internal and has no label of its own.
    #[must_use]
    pub fn accessible_name(mut self, name: impl Into<Text>) -> Editor<C, G> {
        self.name = Some(name.into());
        self
    }

    /// Shows the document for reading: the person can move the cursor,
    /// select, copy and find, and nothing they type changes it.
    #[must_use]
    pub fn read_only(mut self, read_only: bool) -> Editor<C, G> {
        self.read_only = read_only;
        self
    }

    /// Selects these bytes of the document and brings them into sight each
    /// time they are others than before, as the next place that a search in
    /// the text found. The person's own selection stands until then.
    #[must_use]
    pub fn chosen(mut self, range: Option<Range<usize>>) -> Editor<C, G> {
        self.chosen = range;
        self
    }

    /// Shows the text in the font whose letters are all as wide, as code is
    /// read.
    #[must_use]
    pub fn mono(mut self) -> Editor<C, G> {
        self.look.mono = true;
        self
    }

    /// Shows the text with no box around it, where it is all that a window
    /// has.
    #[must_use]
    pub fn flat(mut self) -> Editor<C, G> {
        self.look.flat = true;
        self
    }

    /// Shows each of `parts`, byte ranges of a document that is only read, in
    /// the color beside it: what a part of code is, say. The parts are in the
    /// order of the text and none reaches into the next.
    #[must_use]
    pub fn colored(
        mut self,
        parts: impl IntoIterator<Item = (Range<usize>, Token)>,
    ) -> Editor<C, G> {
        self.look.colors = parts.into_iter().collect();
        debug_assert!(
            self.look.colors.windows(2).all(|two| two[0].0.end <= two[1].0.start),
            "the colored parts of the editor for {:?} are out of order or reach into another",
            self.command
        );
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Edit>> IntoElement<C> for Editor<C, G> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        debug_assert!(
            self.name.is_some(),
            "the editor for {:?} has no accessible name: its command is internal and has no \
             label, so give it `.accessible_name(..)`",
            self.command
        );
        let route = C::route();
        let shown = Act::new(Rc::new(self.command.clone()), route);
        let command = self.command;
        let send = move |edit: Edit| Act::new(Rc::new(command.clone().with_value(edit)), route);
        let kind = EditorKind {
            document: self.document,
            shown,
            send: Rc::new(send),
            name: self.name,
            read_only: self.read_only,
            chosen: self.chosen,
            look: self.look,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

#[derive(Clone)]
struct EditorKind {
    document: TextDocument,
    /// The command made for an empty edit: it is the editor's command.
    shown: Act,
    /// The command for an edit.
    send: Rc<dyn Fn(Edit) -> Act>,
    name: Option<Text>,
    read_only: bool,
    chosen: Option<Range<usize>>,
    look: Look,
}

impl ElementKind for EditorKind {
    fn name(&self) -> &'static str {
        "text_editor"
    }

    fn form_label(&self) -> Option<Text> {
        self.name.clone()
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut input = Input::new(cx.env.shaper.clone(), self.look.style(), cx.env.device_scale());
        if let Some(range) = &self.chosen {
            input.choose(range, &self.document);
        }
        Box::new(EditorWidget {
            work: self.document.clone(),
            shown_revision: self.document.revision(),
            kind: self.clone(),
            input,
            own: VecDeque::new(),
            undoable: Vec::new(),
            redoable: Vec::new(),
            shown: Shown { available: true, reason: None },
            focused: false,
            size: Size::default(),
        })
    }
}

/// An edit the editor made, with the edit that undoes it.
#[derive(Clone, Debug)]
struct Made {
    /// The edit that made it.
    forward: Vec<Change>,
    /// What undoes it.
    inverse: Vec<Change>,
}

struct EditorWidget {
    kind: EditorKind,
    /// The document with the editor's own edits made, which may be ahead
    /// of the app's.
    work: TextDocument,
    /// The revision of the app's document the editor last showed.
    shown_revision: u64,
    input: Input,
    /// The changes of the edits sent that the app has not yet given back.
    own: VecDeque<Vec<Change>>,
    /// The edits that an undo takes back, the latest last.
    undoable: Vec<Made>,
    /// The edits that a redo makes again, the next last.
    redoable: Vec<Made>,
    shown: Shown,
    focused: bool,
    size: Size,
}

impl EditorWidget {
    fn rules(&self) -> Rules {
        Rules {
            multiline: true,
            read_only: self.kind.read_only,
            secret: false,
            max_length: None,
            paste_most: None,
        }
    }

    /// Makes the editor's own edit `changes`, which the input made, to its
    /// document and sends it.
    fn commit(&mut self, cx: &mut EventCx<'_>, changes: &Changes) {
        let edit = edit_of(changes);
        match self.work.apply(edit.clone()) {
            Ok(inverse) => {
                self.own.push_back(changes.changes.clone());
                if self.own.len() > REMEMBERED {
                    self.own.pop_front();
                }
                self.undoable.push(Made {
                    forward: changes.changes.clone(),
                    inverse: changes_of(&inverse).changes,
                });
                if self.undoable.len() > REMEMBERED {
                    self.undoable.remove(0);
                }
                self.redoable.clear();
                cx.send_text_edit((self.kind.send)(edit), RunMark::of(changes));
                self.input.made(&self.work, changes);
            }
            Err(error) => {
                log::bug(format_args!("the editor made an edit its document refused: {error:?}"));
                self.input.relay(&self.work);
            }
        }
    }

    /// Takes in the edits the app's document has made since the one the
    /// editor showed, and lays it out.
    fn follow<'a>(&mut self, edits: impl IntoIterator<Item = &'a Edit>, document: &TextDocument) {
        // The text the layouts follow: the editor's own, made of the
        // document the editor showed and its own edits. Once those have all
        // come back, any other edit is made to it in turn; one that comes
        // before them leaves the layouts nothing to follow.
        let mut followed = Some(self.work.clone());
        for edit in edits {
            let changes = changes_of(edit);
            if self.own.front() == Some(&changes.changes) {
                self.own.pop_front();
                self.input.editing.rebased(std::slice::from_ref(&changes));
                continue;
            }
            if self.undoable.last().is_some_and(|made| made.inverse == changes.changes) {
                self.redoable.extend(self.undoable.pop());
                self.input.editing.select_changed(&changes);
            } else if self.redoable.last().is_some_and(|made| made.forward == changes.changes) {
                self.undoable.extend(self.redoable.pop());
                self.input.editing.select_changed(&changes);
            } else {
                // The edits the editor sent that have not come back never
                // will, as their text is gone; the undo and redo it knows
                // stay, as an undo of this edit puts their text back. The
                // layouts follow a text that holds them.
                if !self.own.is_empty() {
                    followed = None;
                    self.own.clear();
                }
                self.input.editing.rebased(std::slice::from_ref(&changes));
            }
            followed = followed.filter(|_| self.own.is_empty()).and_then(|mut text| {
                text.apply(edit.clone()).ok()?;
                self.input.changed(&text, &changes);
                Some(text)
            });
        }
        self.work = document.clone();
        self.input.editing.snap(&self.work);
        if followed.is_some() {
            self.input.relay(&self.work);
        } else {
            self.input.replaced(&self.work);
        }
    }

    /// Shows `document`, which holds none of the edits the editor sent
    /// since it showed this revision: the app refused them. Each cursor
    /// keeps its line and column.
    fn refused(&mut self, document: &TextDocument) {
        while let Some(sent) = self.own.pop_back() {
            if self.undoable.last().is_some_and(|made| made.forward == sent) {
                self.undoable.pop();
            }
        }
        self.input.editing.reset(&self.work, document);
        self.work = document.clone();
        self.input.replaced(&self.work);
    }

    /// Forgets the edits the editor made, once the document is made afresh
    /// and has no history with the one shown.
    fn forget(&mut self) {
        self.own.clear();
        self.undoable.clear();
        self.redoable.clear();
    }
}

/// `changes` as the edit that makes them, which the app applies.
fn edit_of(changes: &Changes) -> Edit {
    let ranges = changes.changes.iter().map(|change| (change.range.clone(), change.text.clone()));
    Edit::new(ranges.collect(), EditKind::of_change(changes.kind), changes.starts_new_step)
}

/// The changes of `edit`, which the editing core reads the ranges and the
/// text of; the kind it gives is not the edit's.
fn changes_of(edit: &Edit) -> Changes {
    let changes = edit
        .ranges()
        .iter()
        .map(|(range, text)| Change { range: range.clone(), text: text.clone() })
        .collect();
    Changes { changes, kind: ChangeKind::Replace, starts_new_step: edit.starts_new_step() }
}

impl AnyWidget for EditorWidget {
    fn inspect(&self) -> Vec<(&'static str, String)> {
        let mut told = self.input.place().inspect();
        told.push(("lines", self.work.lines().len().to_string()));
        told.push(("undo steps", self.undoable.len().to_string()));
        told
    }

    fn kept(&self) -> Option<Kept> {
        Some(Kept { text: Some(self.input.place()), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        if let Some(place) = kept.text {
            self.input.return_to(place);
        }
    }

    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<EditorKind>() else { return };
        let (label, available, reason) =
            (self.kind.name.clone(), self.shown.available, self.shown.reason.clone());
        let before = std::mem::replace(&mut self.kind, kind.clone());
        self.shown = Shown::of(cx.env, &kind.shown);
        let document = &kind.document;
        let moved = document.revision() != self.shown_revision;
        let refused = !moved && !self.own.is_empty();
        if moved {
            match document.edits_since(self.shown_revision) {
                Some(edits) => self.follow(edits, document),
                None => {
                    self.input.editing.reset(&self.work, document);
                    self.forget();
                    self.work = document.clone();
                    self.input.replaced(&self.work);
                }
            }
            self.shown_revision = document.revision();
        } else if refused {
            self.refused(document);
        }
        if before.look.mono != self.kind.look.mono {
            let style = self.kind.look.style();
            self.input = Input::new(cx.env.shaper.clone(), style, cx.env.device_scale());
            self.input.replaced(&self.work);
            cx.relayout();
        }
        if before.look != self.kind.look {
            cx.repaint();
        }
        if before.chosen != self.kind.chosen
            && let Some(range) = &self.kind.chosen
        {
            self.input.choose(range, &self.work);
            cx.relayout();
        }
        if moved
            || refused
            || label != kind.name
            || before.read_only != kind.read_only
            || !same_act(&kind.shown, &before.shown)
        {
            cx.relayout();
        } else if available != self.shown.available || reason != self.shown.reason {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let line = cx.line("Ag", &self.kind.look.style(), None).size().height;
        let width = if room.max.width.is_finite() { room.max.width } else { 2.0 * NATURAL_WIDTH };
        let height =
            if room.max.height.is_finite() { room.max.height } else { LINES * line + 2.0 * PAD_Y };
        let size = room.fit(Size::new(
            width,
            height.max(control_height(cx.inherited.tokens, cx.control_size())),
        ));
        self.size = size;
        let view = text_box(size, PAD_X, PAD_X, line);
        self.input.lay_out(cx, &self.work, view, true, TextAlign::Start);
        size
    }

    fn baseline(&self) -> Option<f64> {
        Some(self.input.baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let outer = Rect::new(cx.bounds().origin, self.size);
        let dim = match (self.shown.available, cx.high_contrast()) {
            (true, _) | (false, true) => 1.0,
            (false, false) => 0.55,
        };
        painter.opacity(dim, |painter| {
            if !self.kind.look.flat {
                paint_box(cx, painter, outer, self.focused, false);
            }
            let colors = self.kind.look.colors.iter();
            let colors: Vec<_> =
                colors.map(|(range, token)| (range.clone(), cx.color(*token))).collect();
            let ink = ink(cx, self.shown.available);
            self.input.paint(cx, painter, outer, ink, &colors, self.focused);
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Focus(gained) => {
                self.focused = *gained;
                cx.relayout();
                return Handled::Yes;
            }
            _ if !self.shown.available => return Handled::No,
            _ => {}
        }
        let rules = self.rules();
        match self.input.event(cx, event, &self.work, rules) {
            Outcome::Ignored | Outcome::Submit | Outcome::Cancel => Handled::No,
            Outcome::Handled => Handled::Yes,
            Outcome::Changed(changes) => {
                self.commit(cx, &changes);
                Handled::Yes
            }
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TextField);
        node.set_multiline();
        if let Some(name) = &self.kind.name {
            node.set_name(name.clone());
        }
        if self.work.len() <= READABLE {
            node.set_value_text(Text::data(&self.work.to_string()));
        }
        node.add_action(Action::SetSelection(0..0));
        if self.kind.read_only {
            node.set_state(State::ReadOnly);
        }
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
        self.input.describe(cx, node, &self.work);
    }

    /// None while the editor is read-only: no on-screen keyboard or input
    /// method opens on text that cannot change.
    fn text_input(&self) -> Option<TextInputState> {
        if self.kind.read_only {
            return None;
        }
        Some(self.input.text_input(&self.work, Content::Text, self.rules()))
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        self.input.standards(&self.work, self.rules())
    }
}
