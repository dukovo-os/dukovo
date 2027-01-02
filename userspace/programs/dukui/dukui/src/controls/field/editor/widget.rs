// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of an editor: its box, its text and what is beside it, laid
//! out, drawn, and told what the person does.

use std::any::Any;
use std::collections::VecDeque;
use std::num::NonZeroU8;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::TextAlign;
use dukui_text::edit::{Change, Source};

use super::super::find_bar::{self, FindBar};
use super::super::frame::{NATURAL_WIDTH, PAD_X, PAD_Y, ink, paint_box, text_box};
use super::super::input::{Input, Outcome, Rules};
use super::about::AboutAsk;
use super::bars::{Bars, Told};
use super::drawing::Dressed;
use super::find::Found;
use super::folds::Folded;
use super::follow::Made;
use super::gutter::{Beside, Gutter};
use super::hidden::stand_ins;
use super::merged::Between;
use super::tips::Rest;
use super::tracked::Tracked;
use super::{Code, EditorKind};
use crate::access::{self, Action, Role, State};
use crate::controls::look::{DIMMED, Shown, control_height, same_act};
use crate::document::TextDocument;
use crate::element::{Act, ElementKind, Node};
use crate::keep::Kept;
use crate::render::Painter;
use crate::standard::Standard;
use crate::style::Token;
use crate::widget::{
    AccessCx, AnyWidget, Constraints, Content, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, TextInputState, UpdateCx,
};
use crate::window_tree::env::Env;
use crate::{CommandState, Text};

/// How many lines tall an editor is when its room has no end.
const LINES: f64 = 12.0;

/// The room between the gutter and the text.
const CODE_PAD: f64 = 10.0;

/// The longest text the editor gives the screen reader as its value, in
/// bytes; a longer document is read by its lines.
const READABLE: usize = 64 * 1024;

pub(super) struct EditorWidget {
    pub(super) kind: EditorKind,
    /// The document with the editor's own edits made, which may be ahead
    /// of the app's.
    pub(super) work: TextDocument,
    /// The revision of the app's document the editor last showed.
    pub(super) shown_revision: u64,
    pub(super) input: Input,
    /// The changes of the edits sent that the app has not yet given back.
    pub(super) own: VecDeque<Vec<Change>>,
    /// The edits that an undo takes back, the latest last.
    pub(super) undoable: Vec<Made>,
    /// The edits that a redo makes again, the next last.
    pub(super) redoable: Vec<Made>,
    pub(super) shown: Shown,
    pub(super) focused: bool,
    pub(super) size: Size,
    pub(super) marks: Tracked,
    /// The place the person rests on, which has a card when there is
    /// something to say of it.
    pub(super) rest: Option<Rest>,
    /// The diagnostics the cursor is in, which the reader was told of.
    pub(super) inside: Vec<usize>,
    pub(super) gutter: Gutter,
    /// What the person has folded.
    pub(super) folded: Folded,
    pub(super) bars: Bars,
    pub(super) told: Told,
    /// The commands to send that no event sends: where the text is scrolled
    /// to.
    pub(super) sends: Vec<Act>,
    /// The bracket the cursor is at and its pair, each one byte.
    pub(super) brackets: Option<[usize; 2]>,
    pub(super) find: Box<FindBar>,
    pub(super) found: Found,
    /// What stands between the lines of the result of a merge.
    pub(super) between: Between,
}

/// How many columns there are from one tab stop to the next in `code`.
fn stops(code: &Code) -> NonZeroU8 {
    NonZeroU8::new(code.typing.indent.columns()).unwrap_or(NonZeroU8::MIN)
}

/// The input `kind` edits its text in.
fn input_of(kind: &EditorKind, env: &Env) -> Input {
    let input = Input::new(env.shaper.clone(), kind.look.style(), env.device_scale());
    match &kind.code {
        Some(code) => input.for_code(stops(code), stand_ins),
        None => input,
    }
}

impl EditorWidget {
    pub(super) fn new(kind: EditorKind, env: &Env) -> EditorWidget {
        let mut input = input_of(&kind, env);
        if let Some(range) = &kind.chosen {
            input.choose(range, &kind.document);
        }
        let mut widget = EditorWidget {
            work: kind.document.clone(),
            shown_revision: kind.document.revision(),
            input,
            own: VecDeque::new(),
            undoable: Vec::new(),
            redoable: Vec::new(),
            shown: Shown::of(env, &kind.shown),
            focused: false,
            size: Size::default(),
            marks: Tracked::default(),
            rest: None,
            inside: Vec::new(),
            gutter: Gutter::default(),
            folded: Folded::default(),
            bars: Bars::default(),
            told: Told::default(),
            sends: Vec::new(),
            brackets: None,
            find: Box::new(FindBar::new(env)),
            found: Found::default(),
            between: Between::default(),
            kind,
        };
        widget.take_decorations();
        widget.take_problems();
        widget.take_signs();
        widget.take_folds();
        widget.take_merged(None);
        widget.told.follows = widget.follows();
        widget
    }

    pub(super) fn rules(&self) -> Rules {
        Rules {
            multiline: true,
            read_only: self.kind.read_only,
            secret: false,
            max_length: None,
            paste_most: None,
        }
    }

    /// Whether the app has the text follow its end.
    fn follows(&self) -> bool {
        let follow = self.kind.code.as_ref().and_then(|code| code.follow.as_ref());
        follow.is_some_and(|follow| follow.on)
    }

    /// Whether the lines wrap at the editor's width.
    pub(super) fn wraps(&self) -> bool {
        self.kind.code.as_ref().is_none_or(|code| code.wrap)
    }

    /// How far in from the control's edge its scroll bars are: past the line
    /// around it.
    pub(super) fn edge(&self) -> f64 {
        if self.kind.look.flat { 0.0 } else { 2.0 }
    }

    /// Where the text's part of the control starts, from its top.
    pub(super) fn text_top(&self) -> f64 {
        self.find.height()
    }

    /// The line the cursor is on, counted from 0.
    pub(super) fn line_of_cursor(&self) -> usize {
        self.work.paragraph_index(self.input.editing.selections()[0].head)
    }
}

impl EditorWidget {
    /// Follows what the person did with `event`, before which the cursor
    /// was at `head`: rests on what the pointer or the cursor came to, and
    /// says the diagnostics and the fold the cursor came into.
    fn follow_person(&mut self, cx: &mut EventCx<'_>, event: &Event, head: usize, edited: bool) {
        self.open_at_cursor();
        let moved = self.input.editing.selections()[0].head != head;
        if moved || edited {
            self.moved_into(cx);
        }
        if moved && !edited {
            self.say_fold(cx, head);
            self.say_hidden(cx);
            self.went_to(cx);
        }
        self.scrolled();
        if self.is_behind() {
            cx.relayout();
        }
        match event {
            _ if edited => self.leave(),
            Event::Pointer(pointer) => match pointer.phase() {
                PointerPhase::Move => self.point_at(pointer.position()),
                PointerPhase::Leave => self.pointer_left(),
                _ => self.leave(),
            },
            Event::Scroll(_) => self.leave(),
            _ if moved => self.rest_at_cursor(false),
            _ => {}
        }
    }
}

/// Whether `event` is an arrow up or down with Ctrl, which are the shortcuts
/// of commands on lines and not the cursor's.
fn moves_lines(event: &Event) -> bool {
    let Event::Key(key) = event else { return false };
    key.modifiers().control && matches!(key.key(), Key::Named(Named::Up | Named::Down))
}

/// What the size of the parts beside the text comes from.
fn beside(code: &Option<Code>) -> Option<([bool; 5], NonZeroU8)> {
    code.as_ref().map(|code| {
        let shown = [
            code.line_numbers,
            code.wrap,
            code.folds.is_some(),
            code.signs.is_some(),
            code.problems.is_some(),
        ];
        (shown, stops(code))
    })
}

impl EditorWidget {
    /// Takes what is for the parts beside the text: a press on the gutter,
    /// on a bar or on the sign of a fold, and the reader's action on a part.
    /// Returns whether it was for one of them.
    fn beside_event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> bool {
        match event {
            Event::Action(_) => {
                let Some(beside) = cx.part().and_then(|part| self.part_beside(part)) else {
                    return false;
                };
                self.press_beside(cx, &beside);
                true
            }
            Event::Pointer(pointer) => {
                if self.drag_bar(cx, pointer) || self.point_between(cx, pointer) {
                    return true;
                }
                let at = pointer.position();
                let pressed = pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Primary);
                if pressed && let Some(line) = self.fold_sign_at(at) {
                    self.toggle_fold(cx, &line);
                    return true;
                }
                match self.in_gutter(at) {
                    Some(beside) if pressed => {
                        self.press_beside(cx, &beside);
                        true
                    }
                    Some(Beside::Signs(line, place)) if pointer.phase() == PointerPhase::Move => {
                        self.rest_on_signs(&line, place);
                        !self.input.dragging()
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Draws the quiet ground of the line the cursor is on, across the
    /// text's part of `outer`, `edge` in from it.
    fn paint_line_of_cursor(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
        edge: f64,
    ) {
        let line = self.line_of_cursor();
        let left = outer.left() + self.gutter.width.max(edge);
        let right = outer.right() - edge;
        let top = self.text_top().max(edge);
        let text = Rect::new(
            Point::new(left, outer.top() + top),
            Size::new(right - left, self.size.height - top - edge),
        );
        painter.clip(&text, |painter| {
            for part in self.input.lines_in_view().filter(|part| part.number == line) {
                let place = Point::new(left, outer.top() + part.top);
                let ground = Rect::new(place, Size::new(right - left, part.height));
                if cx.high_contrast() {
                    // A ground this quiet does not show there, so a line does.
                    let below = Point::new(left, ground.bottom() - 1.0);
                    let under = Rect::new(below, Size::new(right - left, 1.0));
                    painter.fill(&under, cx.color(Token::Muted));
                } else {
                    painter.fill(&ground, cx.color_named("item.hover.1"));
                }
            }
        });
    }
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
        let mut anew = refused;
        if moved {
            match document.edits_since(self.shown_revision) {
                Some(edits) => anew = self.follow(edits, document),
                None => {
                    anew = true;
                    self.input.editing.reset(&self.work, document);
                    self.forget();
                    self.work = document.clone();
                    self.input.replaced(&self.work);
                }
            }
            self.shown_revision = document.revision();
            self.leave();
        } else if refused {
            self.refused(document);
        }
        if before.look.letters() != self.kind.look.letters() {
            self.input = input_of(&self.kind, cx.env);
            self.input.replaced(&self.work);
            cx.relayout();
        }
        let spaces = |kind: &EditorKind| kind.code.as_ref().is_some_and(|code| code.show_spaces);
        if self.take_marks(&before, anew)
            || before.look != self.kind.look
            || spaces(&before) != spaces(&self.kind)
        {
            cx.repaint();
        }
        let merged = before.code.as_ref().and_then(|code| code.merged.as_ref());
        if self.take_merged(merged) {
            cx.relayout();
            cx.accessibility_changed();
        }
        let follows = |kind: &EditorKind| {
            let follow = kind.code.as_ref().and_then(|code| code.follow.as_ref());
            follow.map(|follow| follow.on)
        };
        if follows(&before) != follows(&self.kind) {
            self.told.follows = self.follows();
            cx.relayout();
        }
        if let Some(code) = &self.kind.code {
            self.input.set_tab_stops(stops(code));
        }
        if beside(&before.code) != beside(&self.kind.code) {
            cx.relayout();
        }
        if before.chosen != self.kind.chosen
            && let Some(range) = &self.kind.chosen
        {
            self.input.choose(range, &self.work);
            self.open_at_cursor();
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
        let mut view = text_box(size, PAD_X, PAD_X, line);
        if self.kind.code.is_some() {
            self.refresh_finds();
            self.find.lines = self.work.lines().len();
            find_bar::lay_out(self, cx);
            self.lay_out_gutter(cx);
            self.find_brackets();
            let left = if self.gutter.width > 0.0 { self.gutter.width + CODE_PAD } else { PAD_X };
            let bottom = PAD_Y.max(self.bar_across());
            let top = self.text_top() + PAD_Y;
            view = Rect::new(
                Point::new(left, top),
                Size::new(
                    (size.width - left - PAD_X - self.bar_room() - self.edge()).max(1.0),
                    (size.height - top - bottom).max(line),
                ),
            );
        }
        self.leave_room(cx);
        let across = self.bar_across();
        self.input.lay_out(cx, &self.work, view, self.wraps(), TextAlign::Start);
        if self.bar_across() > across {
            // A line was found that is wider than the room, whose bar takes
            // some of it.
            view.size.height = (view.height() + PAD_Y - self.bar_across()).max(line);
            self.input.lay_out(cx, &self.work, view, self.wraps(), TextAlign::Start);
        }
        if self.kind.code.is_some() {
            self.find_bars(cx);
            self.follow_the_end();
            self.find_ticks();
        }
        size
    }

    fn baseline(&self) -> Option<f64> {
        Some(self.input.baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let outer = Rect::new(cx.bounds().origin, self.size);
        let dim = if self.shown.available { 1.0 } else { DIMMED };
        let in_text = self.focused && self.find.at.is_none();
        painter.opacity(dim, |painter| {
            if !self.kind.look.flat {
                paint_box(cx, painter, outer, in_text, false);
            }
            if self.kind.code.is_some() {
                let thick = cx.high_contrast() || in_text;
                let edge = if self.kind.look.flat { 0.0 } else { 1.0 + f64::from(thick) };
                find_bar::paint(self, cx, painter, outer, edge);
                self.paint_gutter(cx, painter, outer, edge);
                // Who a line is from says more than that the cursor is in it, so
                // a side's ground lies over the cursor's. In high contrast that
                // one is a line, which lies over both.
                if !cx.high_contrast() {
                    self.paint_line_of_cursor(cx, painter, outer, edge);
                }
                self.paint_line_grounds(cx, painter, outer);
                if cx.high_contrast() {
                    self.paint_line_of_cursor(cx, painter, outer, edge);
                }
            }
            let ink = ink(cx, self.shown.available);
            let dressed = Dressed { cx, widget: self };
            self.input.paint(cx, painter, outer, ink, &dressed, in_text);
            self.paint_merge_bars(cx, painter, outer);
            self.paint_bars(cx, painter, outer);
        });
    }

    fn keeps_tab(&self) -> bool {
        self.kind.code.is_some() && (!self.kind.read_only || self.find.at.is_some())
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
        if self.kind.code.is_some() {
            if let Event::Standard(standard) = event
                && self.find_command(cx, *standard)
            {
                return Handled::Yes;
            }
            if let Some(handled) = find_bar::event(self, cx, event) {
                return handled;
            }
            if self.beside_event(cx, event) {
                return Handled::Yes;
            }
            match event {
                Event::Standard(
                    standard @ (Standard::Fold
                    | Standard::Unfold
                    | Standard::FoldAll
                    | Standard::UnfoldAll),
                ) => {
                    self.fold_command(cx, *standard);
                    return Handled::Yes;
                }
                Event::Standard(standard @ (Standard::NextProblem | Standard::PreviousProblem)) => {
                    self.go_to_problem(cx, *standard);
                    return Handled::Yes;
                }
                Event::Standard(Standard::ShowDetails) => {
                    self.rest_at_cursor(true);
                    if self.about_asked().is_none() && self.resting_card(false).is_none() {
                        cx.announce(Text::message("dukui-editor-nothing-here"));
                    }
                    cx.show_own_details();
                    cx.relayout();
                    return Handled::Yes;
                }
                _ => {}
            }
        }
        let head = self.input.editing.selections()[0].head;
        if self.kind.code.is_some() && self.type_in(cx, event) {
            self.follow_person(cx, event, head, true);
            return Handled::Yes;
        }
        if self.kind.code.is_some() && moves_lines(event) {
            return Handled::No;
        }
        let rules = self.rules();
        let outcome = self.input.event(cx, event, &self.work, rules);
        let edited = matches!(outcome, Outcome::Changed(_));
        let handled = match outcome {
            Outcome::Ignored | Outcome::Submit | Outcome::Cancel => Handled::No,
            Outcome::Handled => Handled::Yes,
            Outcome::Changed(changes) => {
                self.commit(cx, &changes, None);
                Handled::Yes
            }
        };
        if self.kind.code.is_some() {
            self.follow_person(cx, event, head, edited);
        }
        handled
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
        find_bar::describe(self, cx, node);
        self.describe_gutter(cx, node);
        self.describe_bars(cx, node);
    }

    /// None while the editor is read-only: no on-screen keyboard or input
    /// method opens on text that cannot change.
    fn text_input(&self) -> Option<TextInputState> {
        if self.find.at.is_some() {
            return self.find.text_input();
        }
        if self.kind.read_only {
            return None;
        }
        Some(self.input.text_input(&self.work, Content::Text, self.rules()))
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        if self.find.at.is_some() {
            return self.find_standards();
        }
        let mut standards = self.input.standards(&self.work, self.rules());
        if let Some(code) = &self.kind.code {
            standards.extend(self.code_standards(code));
        }
        standards
    }

    fn wants_window(&self) -> bool {
        self.kind.code.is_some()
    }

    fn due(&self) -> Option<Duration> {
        [self.next_telling(), self.find_due(), self.follows_sides()].into_iter().flatten().min()
    }

    fn tick(&mut self, now: Duration) -> bool {
        // What there is to tell goes out with the layout that follows.
        self.follow_sides()
            || self.find_tick(now)
            || self.next_telling().is_some_and(|due| due <= now)
    }

    fn take_said(&mut self) -> Vec<Text> {
        self.find.take_said()
    }

    fn take_sends(&mut self, now: Duration) -> Vec<Act> {
        let mut sends = std::mem::take(&mut self.sends);
        sends.extend(self.tell_line(now));
        sends.extend(self.tell_selection());
        sends
    }

    fn about_ask(&self) -> Option<AboutAsk> {
        self.about_asked()
    }

    fn about_give(&mut self, about: Option<Rc<Node>>) -> Vec<Text> {
        self.about_given(about)
    }

    fn part_card(&self, on_card: bool) -> Option<(Rc<Node>, Rect)> {
        self.find.resting_card(on_card).or_else(|| self.resting_card(on_card))
    }
}
