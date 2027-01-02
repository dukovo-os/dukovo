// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of a file or folder field: the icon, the name, and the face
//! of the button at the end. The whole row is the button, for the pointer,
//! the keyboard and the reader alike; the button that takes the file away is
//! one of its own on it.

use std::any::Any;
use std::ffi::OsStr;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, Options, TextStyle, Truncate};
use dukui_tokens::Token;

use super::{FileCmd, Found, message};
use crate::access::{self, Action, Role, State};
use crate::command::label_message;
use crate::controls::field::frame::{NoteKind, Notes, PAD_X};
use crate::controls::look::{
    DIMMED, Emphasis, Face, Shown, Touch, button_face, control_height, face_ink, from_start,
    paint_cross, same_act,
};
use crate::element::{Act, ElementKind};
use crate::file::{FileKind, FileRef};
use crate::format;
use crate::render::Painter;
use crate::runtime::{Ask, Mode};
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Effect, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, UpdateCx,
};

/// How wide the field is where nothing sets a width.
const WIDTH: f64 = 280.0;

/// Room between the icon and the name, and after the name.
const GAP: f64 = 8.0;

/// Room between the edge of the button at the end and its words.
const PADDING: f64 = 10.0;

/// How wide the button that takes the file away is, and the room after it.
const CLEAR: f64 = 24.0;
const CLEAR_GAP: f64 = 4.0;

/// The command that the app hears for a file, or for none.
pub(super) type Send = Rc<dyn Fn(Option<FileRef>) -> Act>;

/// What a field holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Holds {
    /// A file of one of these kinds, or of any where there are none.
    File(Rc<[FileKind]>),
    Folder,
}

impl Holds {
    /// What the chooser is asked for.
    fn ask(&self) -> Ask {
        let (mode, kinds) = match self {
            Holds::File(kinds) => (Mode::Open { many: false }, kinds.to_vec()),
            Holds::Folder => (Mode::Folder, Vec::new()),
        };
        Ask::new(mode, None, kinds, String::new())
    }

    /// Why `file`, of which a look `found` this, does not go in the field.
    fn refusal_of(&self, file: &FileRef, found: Found) -> Option<Text> {
        if !found.is_there {
            return Some(message("gone-why"));
        }
        let Holds::File(kinds) = self else {
            return (!found.is_folder).then(|| message("only-folder"));
        };
        let name = file.name();
        let of_name = FileKind::of_name(OsStr::new(&name));
        // A document of some kinds is a folder of files.
        let fits =
            |kind: &FileKind| kind.is_package() == found.is_folder && kind.takes(&name, of_name);
        if kinds.iter().any(fits) || (kinds.is_empty() && !found.is_folder) {
            return None;
        }
        Some(if found.is_folder {
            message("only-file")
        } else {
            message("other-kind").arg("name", file.shown_name())
        })
    }
}

/// A field as its element says.
#[derive(Clone)]
pub(super) struct FieldKind {
    pub(super) file: Option<FileRef>,
    pub(super) holds: Holds,
    /// The command made for the file that shows, which names the field.
    pub(super) shown: Act,
    pub(super) send: Send,
    /// Whether there is a file to take away, and the person may.
    pub(super) clears: bool,
    /// Why the field cannot be used, as the view says. `command_state` may say
    /// so too.
    pub(super) unavailable: Option<Text>,
}

impl ElementKind for FieldKind {
    fn name(&self) -> &'static str {
        match self.holds {
            Holds::File(_) => "file_field",
            Holds::Folder => "folder_field",
        }
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn tooltip(&self) -> Option<Text> {
        self.file.as_ref().map(place)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        cx.effects.extend(self.file.clone().map(Effect::LookAt));
        Box::new(FieldWidget {
            kind: self.clone(),
            state: Shown::of(cx.env, &self.shown),
            touch: Touch::default(),
            is_gone: false,
            dropped: None,
            refusal: None,
            laid: None,
        })
    }
}

/// Where `file` is for the person, whole. A folder's name can deceive as a
/// file's can.
fn place(file: &FileRef) -> Text {
    Text::data(&format::file_name(&file.place().to_string_lossy()))
}

/// What the last layout made.
struct Laidout {
    name: Arc<Laid>,
    /// Where the name starts, from the field's start.
    name_at: f64,
    choose: Arc<Laid>,
    /// How large the button is.
    button: Size,
    notes: Notes,
}

struct FieldWidget {
    kind: FieldKind,
    /// What `command_state` says of the command.
    state: Shown,
    touch: Touch,
    /// Whether the last look did not find the file.
    is_gone: bool,
    /// A file that was dropped and is being looked at.
    dropped: Option<FileRef>,
    /// Why what was dropped last does not go here.
    refusal: Option<Text>,
    laid: Option<Laidout>,
}

impl FieldWidget {
    fn is_available(&self) -> bool {
        self.kind.unavailable.is_none() && self.state.available
    }

    /// Why the field cannot be used.
    fn why_not(&self) -> Option<Text> {
        self.kind.unavailable.clone().or_else(|| self.state.reason.clone())
    }

    /// The name as it shows and is read.
    fn name(&self) -> Text {
        match &self.kind.file {
            Some(file) if self.is_gone => message("gone").arg("name", file.shown_name()),
            Some(file) => file.shown_name(),
            None => message(match self.kind.holds {
                Holds::File(_) => "none",
                Holds::Folder => "no-folder",
            }),
        }
    }

    /// Sends the app `file`, which the person chose or dropped. One that the
    /// field has already may be back where it was missing.
    fn take(&mut self, cx: &mut EventCx<'_>, file: FileRef) {
        if self.refusal.take().is_some() {
            changed(cx);
        }
        if self.kind.file.as_ref() == Some(&file) {
            cx.effect(Effect::LookAt(file));
        } else {
            cx.send_edit((self.kind.send)(Some(file)));
        }
    }

    fn refuse(&mut self, cx: &mut EventCx<'_>, why: Text) {
        cx.announce(why.clone());
        self.refusal = Some(why);
        changed(cx);
    }

    /// Does what the window has for the field.
    fn own(&mut self, cx: &mut EventCx<'_>, command: &FileCmd) {
        match command {
            FileCmd::Chosen(file) => match self.why_not() {
                // The app took the field back while the chooser was open.
                Some(why) => self.refuse(cx, why),
                None => self.take(cx, file.clone()),
            },
            FileCmd::Dropped(files) => match (self.why_not(), files.as_slice()) {
                (Some(why), _) => self.refuse(cx, why),
                (None, []) => {}
                (None, [file]) => {
                    self.dropped = Some(file.clone());
                    cx.effect(Effect::LookAt(file.clone()));
                }
                (None, _) => self.refuse(cx, message("only-one")),
            },
            FileCmd::Looked(file, found) => {
                if self.dropped.take_if(|dropped| dropped == file).is_some() {
                    // The app may have taken the field back while the disk
                    // was asked.
                    match self.why_not().or_else(|| self.kind.holds.refusal_of(file, *found)) {
                        Some(why) => self.refuse(cx, why),
                        None => self.take(cx, file.clone()),
                    }
                } else if self.kind.file.as_ref() == Some(file) {
                    self.is_gone = !found.is_there;
                    changed(cx);
                }
            }
        }
    }

    /// The button's place in `bounds`, whose end it is at.
    fn button_in(bounds: Rect, size: Size, cx: &PaintCx<'_>) -> Rect {
        let start = bounds.width() - size.width;
        let left = from_start(bounds, cx.direction(), start, size.width);
        Rect::new(Point::new(left, bounds.top()), size)
    }
}

/// Lays the field out and tells the reader of it again.
fn changed(cx: &mut EventCx<'_>) {
    cx.relayout();
    cx.accessibility_changed();
}

impl AnyWidget for FieldWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FieldKind>() else { return };
        let is_other = kind.file != self.kind.file;
        if is_other {
            (self.is_gone, self.refusal) = (false, None);
            cx.effects.extend(kind.file.clone().map(Effect::LookAt));
        }
        let before = (self.is_available(), self.why_not());
        let is_changed =
            is_other || kind.clears != self.kind.clears || !same_act(&kind.shown, &self.kind.shown);
        self.kind = kind.clone();
        self.state = Shown::of(cx.env, &self.kind.shown);
        if is_changed || before != (self.is_available(), self.why_not()) {
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let body = TextStyle::body();
        let width = room.fit(Size::new(WIDTH, 0.0)).width;
        let choose = cx.line(&cx.env().text(&message("choose")), &body, None);
        let least = cx.token_size("control-size.button-width");
        let height =
            control_height(cx.inherited.tokens, cx.control_size()).max(choose.size().height);
        let button = Size::new((choose.size().width + 2.0 * PADDING).max(least).ceil(), height);
        let mut end = button.width + GAP;
        let mut name_at = 0.0;
        if self.kind.file.is_some() {
            let icon = cx.measure(0, Constraints::loose(Size::new(height, height)));
            cx.place(0, Point::new(0.0, ((height - icon.height) / 2.0).round()), icon);
            name_at = icon.width + GAP;
        }
        if self.kind.clears {
            let size = Size::new(CLEAR, height);
            cx.measure(1, Constraints::tight(size));
            let start = width - button.width - CLEAR_GAP - CLEAR;
            cx.place(1, Point::new(start, 0.0), size);
            end += CLEAR_GAP + CLEAR;
        }
        let one_line =
            Options { max_lines: Some(1), truncate: Truncate::Middle, ..Options::default() };
        let left = (width - name_at - end).max(0.0);
        let name = cx.lines_of(&cx.env().text(&self.name()), &body, left, &one_line);
        let refused: Vec<(String, NoteKind)> =
            self.refusal.iter().map(|why| (cx.env().text(why), NoteKind::Error)).collect();
        let notes = Notes::lay_out(cx, &refused, width);
        let size = room.fit(Size::new(width, (height + notes.height()).ceil()));
        self.laid = Some(Laidout { name, name_at, choose, button, notes });
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let row = Rect::new(bounds.origin, Size::new(bounds.width(), laid.button.height));
        let middle =
            |words: &Laid| row.top() + ((row.height() - words.size().height) / 2.0).round();
        let button = FieldWidget::button_in(row, laid.button, cx);
        let is_available = self.is_available();
        let dim = if is_available { 1.0 } else { DIMMED };
        painter.opacity(dim, |painter| {
            cx.paint_children(painter);
            let is_plain = is_available && !self.is_gone && self.kind.file.is_some();
            let ink = cx.color(if is_plain { Token::Text } else { Token::Muted });
            let x = from_start(row, cx.direction(), laid.name_at, laid.name.size().width);
            laid.name.paint(painter, Point::new(x, middle(&laid.name)), ink, Antialias::Gray);
            let face = if is_available { self.touch.face() } else { Face::Rest };
            button_face(cx, painter, button, face, Emphasis::Plain);
            let words = laid.choose.size().width;
            let x = button.left() + ((button.width() - words) / 2.0).round();
            let ink = face_ink(cx, face, is_available);
            laid.choose.paint(painter, Point::new(x, middle(&laid.choose)), ink, Antialias::Gray);
        });
        // The words of a note begin where the row does, which has no box.
        let wide = Size::new(bounds.width() + 2.0 * PAD_X, bounds.height());
        let under = Rect::new(Point::new(bounds.left() - PAD_X, bounds.top()), wide);
        laid.notes.paint(cx, painter, under, row.bottom());
    }

    fn focus(&self) -> Focus {
        if self.is_available() { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if let Event::Own(sent) = event {
            if let Some(command) = sent.of::<FileCmd>() {
                self.own(cx, command);
            }
            return Handled::Yes;
        }
        if !self.is_available() {
            return Handled::No;
        }
        if let Event::Key(key) = event
            && matches!(key.key(), Key::Named(Named::Delete | Named::Backspace))
            && key.phase() == KeyPhase::Down
            && self.kind.clears
        {
            cx.send_edit((self.kind.send)(None));
            return Handled::Yes;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            cx.effect(Effect::Choose(self.kind.holds.ask()));
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value_text(self.name());
        if self.is_gone {
            node.add_to_description([message("gone-why")]);
        }
        node.add_to_description(self.kind.file.as_ref().map(place));
        if let Some(why) = &self.refusal {
            node.set_state(State::Invalid);
            node.add_to_description([why.clone()]);
        }
        match self.why_not() {
            Some(why) => node.set_disabled(why),
            None => node.add_action(Action::Default),
        }
    }
}

/// The button on a field that takes the file away.
#[derive(Clone)]
pub(super) struct ClearKind {
    pub(super) shown: Act,
    pub(super) send: Send,
}

impl ElementKind for ClearKind {
    fn name(&self) -> &'static str {
        "file_field_clear"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn tooltip(&self) -> Option<Text> {
        Some(message("clear"))
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let state = Shown::of(cx.env, &self.shown);
        Box::new(ClearWidget { kind: self.clone(), state, touch: Touch::default() })
    }
}

struct ClearWidget {
    kind: ClearKind,
    state: Shown,
    touch: Touch,
}

impl AnyWidget for ClearWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ClearKind>() else { return };
        self.kind = kind.clone();
        let state = Shown::of(cx.env, &self.kind.shown);
        if (state.available, &state.reason) != (self.state.available, &self.state.reason) {
            cx.repaint();
            cx.accessibility_changed();
        }
        self.state = state;
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.max
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let is_hovered = self.touch.hovered && self.state.available;
        let ink = cx.color(if is_hovered { Token::Text } else { Token::Muted });
        // The field dims it with itself.
        paint_cross(painter, cx.bounds().center(), (4.0, 1.5), ink);
    }

    fn focus(&self) -> Focus {
        if self.state.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.state.available {
            return Handled::No;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            cx.send_edit((self.kind.send)(None));
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(message("clear"));
        match &self.state.reason {
            Some(why) if !self.state.available => node.set_disabled(why.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}
