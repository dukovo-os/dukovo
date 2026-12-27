// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `code_editor` in a window, as a person and the screen reader meet it.
//!
//! `Source` is the app the tests share: one document in a code editor,
//! dressed as each test says, whose component applies each edit.

mod anyhow;
mod beside;
mod find;
mod hidden;
mod long;
mod marks;
mod speed;
mod typing;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use dukui_platform::PointerKind;

use crate::access::Role;
use crate::testing::{Announcement, Modifiers, TestApp};
use crate::{
    Attributes, CodeEditor, Commands, Component, Cx, Decorations, Diagnostics, Edit, Element,
    GutterMarks, IntoElement, SetsValue, Text, TextDocument, code_editor,
};

/// The width of a letter of the code font at 100 % text, and the height of
/// its line.
const LETTER: f64 = 7.2;
const LINE: f64 = 18.0;

/// The commands of `Source`.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    /// The person's edit.
    Edit(Edit),
    /// The app's own edit: these bytes become this text.
    Put(Range<usize>, String),
    /// A diagnostic's fix, which does the same.
    Fix(Range<usize>, String),
    /// The first line in view.
    Seen(usize),
    /// What is selected.
    Selected(Range<usize>),
    /// Whether the text follows its end.
    Follow(bool),
    /// A gutter mark was pressed.
    Mark(usize),
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Edit(_) => "source.edit",
            Do::Put(..) => "source.put",
            Do::Fix(..) => "source.fix",
            Do::Seen(_) => "source.seen",
            Do::Selected(_) => "source.selected",
            Do::Follow(_) => "source.follow",
            Do::Mark(_) => "source.mark",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Do::Edit(_) | Do::Seen(_) | Do::Selected(_) | Do::Follow(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            Do::Edit(_) | Do::Seen(_) | Do::Selected(_) | Do::Follow(_) => None,
            Do::Put(..) => Some(Text::verbatim("Put")),
            Do::Fix(..) => Some(Text::verbatim("Close the bracket")),
            Do::Mark(_) => Some(Text::verbatim("Stop here")),
        }
    }
}

impl SetsValue<Edit> for Do {
    fn with_value(self, value: Edit) -> Do {
        match self {
            Do::Edit(_) => Do::Edit(value),
            other => panic!("{other:?} has no edit"),
        }
    }
}

impl SetsValue<bool> for Do {
    fn with_value(self, value: bool) -> Do {
        match self {
            Do::Follow(_) => Do::Follow(value),
            other => panic!("{other:?} has no switch"),
        }
    }
}

type Dress = fn(&Source, CodeEditor<Do, Do>) -> CodeEditor<Do, Do>;

/// A document in a code editor.
struct Source {
    text: TextDocument,
    decorations: Option<Decorations>,
    diagnostics: Option<Diagnostics<Do>>,
    marks: Option<GutterMarks<Do>>,
    dress: Dress,
    follow: bool,
    /// What the editor told the app besides its edits.
    told: Rc<RefCell<Vec<Do>>>,
    /// The text the app has.
    now: Rc<RefCell<String>>,
}

impl Source {
    fn new(text: &str) -> Source {
        Source {
            text: TextDocument::from(text),
            decorations: None,
            diagnostics: None,
            marks: None,
            dress: |_, editor| editor,
            follow: false,
            told: Rc::default(),
            now: Rc::default(),
        }
    }

    fn dressed(mut self, dress: Dress) -> Source {
        self.dress = dress;
        self
    }

    /// In a window, with the keyboard in the editor and the cursor at its
    /// start.
    fn shown(self) -> TestApp {
        let mut app = TestApp::showing(self);
        app.settle();
        app
    }
}

impl Component for Source {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        if self.text.len() < 10_000 {
            *self.now.borrow_mut() = self.text.to_string();
        }
        let mut editor =
            code_editor(&self.text, Do::Edit).accessible_name(Text::verbatim("Source"));
        if let Some(decorations) = &self.decorations {
            editor = editor.decorations(decorations);
        }
        if let Some(diagnostics) = &self.diagnostics {
            editor = editor.diagnostics(diagnostics);
        }
        if let Some(marks) = &self.marks {
            editor = editor.gutter(marks);
        }
        (self.dress)(self, editor).into_element()
    }

    fn run(&mut self, command: Do, cx: &mut Cx<Source>) {
        let has =
            |edit: &Edit, sign: char| edit.ranges().iter().any(|(_, text)| text.contains(sign));
        let edit = match command {
            // The app takes no `§`, and does an edit of its own for a `¤`.
            Do::Edit(edit) if has(&edit, '§') => return,
            Do::Edit(edit) if has(&edit, '¤') => Edit::replace(0..0, "ab"),
            Do::Edit(edit) => edit,
            Do::Put(range, text) | Do::Fix(range, text) => Edit::replace(range, text),
            told => {
                if let Do::Follow(follow) = told {
                    self.follow = follow;
                }
                self.told.borrow_mut().push(told);
                return;
            }
        };
        if let Ok(inverse) = self.text.apply(edit) {
            cx.undo(Do::Edit(inverse));
        }
    }
}

/// The document's text, as the reader reads it.
fn text(app: &mut TestApp) -> String {
    app.find(Role::TextField, "Source").value()
}

/// What the reader was given to say since `before`.
fn said(app: &mut TestApp, before: usize) -> Vec<String> {
    app.announcements().into_iter().skip(before).map(|Announcement { text, .. }| text).collect()
}

/// How far in the text starts beside a gutter with signs alone.
const SIGNS: f64 = 42.0;

/// Rests the pointer on the letter `column` of line `line` of the lines in
/// view, while the text is at its start, `from` in from the control's edge.
fn point(app: &mut TestApp, line: usize, column: usize, from: f64) {
    let [x, y, ..] = app.find(Role::TextField, "Source").place().expect("it has a place");
    let at = (
        f64::from(x) + from + (column as f64 + 0.5) * LETTER,
        f64::from(y) + 4.0 + (line as f64 + 0.5) * LINE,
    );
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
}
