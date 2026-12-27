// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of `date_field`, `time_field` and `date_range_field`: a box of
//! the parts of a date or a time, one of which is current and edited by the
//! keys, and, for days, a button that opens a calendar (`range.rs`).
//!
//! The field shows the value it is given and sends each whole value as an
//! edit, so a run of steps is one undo step. Digits typed into a part that
//! more may follow are held beside the value, shown in the part's place, and
//! taken when the focus leaves. When a key does the wrong thing, start at
//! `FieldWidget::key`, or `popup_key` while the calendar is open.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::RangeShortcut;
use super::parts::{
    Names, Part, Reach, Shown as Written, Typed, Value, read_date, read_range, read_time, within,
    without_isolates, write, year_of,
};
use super::range::{CellAt, CellWhat, Popup, panel};
use crate::CommandState;
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::clipboard::ClipboardData;
use crate::command::label_message;
use crate::controls::field::Glyphs;
use crate::controls::field::frame::{NoteKind, Notes, PAD_X, paint_box};
use crate::controls::look::{Shown, control_height, from_start, same_act};
use crate::controls::paint_arrow;
use crate::element::{Act, ElementKind};
use crate::format::{self, DateStyle};
use crate::i18n::Translations;
use crate::render::Painter;
use crate::standard::Standard;
use crate::time::Date;
use crate::time::settings::{self, HourCycle, time_settings};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase, PopupEvent, Surface, SurfaceKind,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// How wide the button that opens the calendar is.
const BUTTON: f64 = 20.0;

/// The narrowest a day field and a time field are.
const DATE_WIDTH: f64 = 200.0;
const TIME_WIDTH: f64 = 120.0;

/// The element the three fields make.
#[derive(Clone)]
pub(super) struct FieldKind {
    pub(super) value: Value,
    /// The command made for the value that shows.
    pub(super) shown: Act,
    pub(super) send: Rc<dyn Fn(Value) -> Act>,
    pub(super) reach: Reach,
    pub(super) seconds: bool,
    pub(super) shortcuts: Rc<[RangeShortcut]>,
    pub(super) today: Date,
    pub(super) cycle: HourCycle,
}

impl ElementKind for FieldKind {
    fn name(&self) -> &'static str {
        match self.value {
            Value::Date(_) => "date_field",
            Value::Time(_) => "time_field",
            Value::Range(..) => "date_range_field",
        }
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FieldWidget::new(self.clone(), cx.env))
    }
}

struct FieldWidget {
    kind: FieldKind,
    value: Value,
    shown: Shown,
    words: Rc<Translations>,
    names: Names,
    /// What the box shows, with what is typed in the current part's place.
    written: Written,
    /// The part the keys act on.
    current: usize,
    typed: Option<Typed>,
    /// The day typed into an end, where the month lacks it: where the day
    /// comes first, the month it is of is typed after it.
    kept_day: Option<(usize, u8)>,
    focused: bool,
    /// Why what was pasted is no date or time.
    refusal: Option<Text>,
    popup: Option<Popup>,
    laid: Option<Arc<Laid>>,
    /// Where each part is, from the widget's corner, as last laid out.
    places: Vec<Rect>,
    notes: Notes,
    /// The size of the box, without the notes under it.
    size: Size,
    rtl: bool,
}

impl FieldWidget {
    fn new(kind: FieldKind, env: &Env) -> FieldWidget {
        let mut widget = FieldWidget {
            value: kind.value,
            shown: Shown::of(env, &kind.shown),
            words: Rc::clone(&env.translations),
            names: Names::default(),
            written: Written::default(),
            current: 0,
            typed: None,
            kept_day: None,
            focused: false,
            refusal: None,
            popup: None,
            laid: None,
            places: Vec::new(),
            notes: Notes::default(),
            size: Size::default(),
            rtl: false,
            kind,
        };
        widget.read_language();
        widget.rewrite();
        widget
    }

    fn read_language(&mut self) {
        let language = self.words.formatting_language();
        self.names = Names::of(&self.words, &language);
    }

    /// Writes what the box shows again.
    fn rewrite(&mut self) {
        let language = self.words.formatting_language();
        let mut written = write(self.value, self.kind.seconds, &self.words, &language);
        self.current = self.current.min(written.slots.len().saturating_sub(1));
        if let Some(typed) = self.typed {
            let digits = self.digits(typed.number, typed.digits as usize);
            written = written.with_typed(self.current, &digits);
        }
        self.written = written;
    }

    /// `number` in the person's digits, `least` of them at least.
    fn digits(&self, number: u32, least: usize) -> String {
        let glyphs = Glyphs::of(&self.words);
        format!("{number:0least$}").chars().map(|c| glyphs.written(c)).collect()
    }

    fn part(&self) -> Option<(usize, Part)> {
        self.written.slots.get(self.current).map(|slot| (slot.end, slot.part))
    }

    fn has_calendar(&self) -> bool {
        !matches!(self.value, Value::Time(_))
    }

    /// Sends `value` if it is another than the field's.
    fn apply(&mut self, cx: &mut EventCx<'_>, value: Value) {
        if value != self.value && self.shown.available {
            self.value = value;
            cx.send_edit((self.kind.send)(value));
        }
        self.refusal = None;
        self.changed(cx);
    }

    /// Shows what it holds now.
    fn changed(&mut self, cx: &mut EventCx<'_>) {
        self.rewrite();
        cx.relayout();
        cx.accessibility_changed();
    }

    /// The value with `number` typed or picked for a part. A day that the
    /// month lacks is kept for the month or the year that comes after it.
    fn with_part(&mut self, end: usize, part: Part, number: u32) -> Value {
        let value = self.value.set(end, part, number, self.kind.cycle, self.kind.reach);
        if part == Part::Day {
            let day = u8::try_from(number.min(31)).ok();
            let lacks = value.date(end).is_some_and(|date| u32::from(date.day()) < number);
            self.kept_day = day.filter(|_| lacks).map(|day| (end, day));
        }
        self.with_kept_day(end, part, value)
    }

    /// `value`, whose `part` of `end` has changed, with the day that was
    /// typed for it.
    fn with_kept_day(&self, end: usize, part: Part, value: Value) -> Value {
        match self.kept_day {
            Some((of, day)) if of == end && matches!(part, Part::Month | Part::Year) => {
                value.with_day(end, day, self.kind.reach)
            }
            _ => value,
        }
    }

    /// Ends the typing of a part: its digits are taken where they make a
    /// number of it. A year is whole, or its last two digits.
    fn settle(&mut self, cx: &mut EventCx<'_>) {
        let Some(typed) = self.typed.take() else { return };
        let Some((end, part)) = self.part() else { return };
        let (least, _) = self.value.limits(end, part, self.kind.cycle);
        let number = match part {
            Part::Year if typed.digits == 2 => {
                year_of(typed.number, 2).and_then(|year| u32::try_from(year).ok())
            }
            Part::Year => None,
            _ => Some(typed.number).filter(|number| *number >= least),
        };
        match number {
            Some(number) => {
                let value = self.with_part(end, part, number);
                self.apply(cx, value);
            }
            None => self.changed(cx),
        }
    }

    /// The name and the value of the current part, for the screen reader,
    /// after the end it is of where the person has just come to that.
    fn announce_part(&self, cx: &mut EventCx<'_>, came_to_end: bool) {
        let Some((end, part)) = self.part() else { return };
        let number = self.value.number(end, part, self.kind.cycle);
        let value = match part {
            Part::Month => self.names.months.get(number as usize - 1).cloned().unwrap_or_default(),
            Part::Period => self.names.periods[number.min(1) as usize].clone(),
            Part::Minute | Part::Second => self.digits(number, 2),
            _ => self.digits(number, 1),
        };
        let name = self.words.format(&part.name());
        let words = if came_to_end {
            Text::message("dukui-date-end-part-value").arg("end", self.words.format(&end_name(end)))
        } else {
            Text::message("dukui-date-part-value")
        };
        cx.announce(words.arg("part", name).arg("value", value));
    }

    fn move_to(&mut self, cx: &mut EventCx<'_>, index: usize) {
        self.settle(cx);
        if index < self.written.slots.len() && index != self.current {
            let end = self.part().map(|(end, _)| end);
            self.current = index;
            self.announce_part(cx, self.part().map(|(end, _)| end) != end);
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    /// Goes to the part that stands right of the current one, or left of it:
    /// by where they are, so the arrows follow the text's direction.
    fn move_across(&mut self, cx: &mut EventCx<'_>, rightward: bool) {
        let mut order: Vec<usize> = (0..self.places.len()).collect();
        order.sort_by(|&a, &b| self.places[a].left().total_cmp(&self.places[b].left()));
        let at = order.iter().position(|&index| index == self.current);
        let next = at.and_then(|at| {
            let to = if rightward { at.checked_add(1) } else { at.checked_sub(1) };
            to.and_then(|to| order.get(to))
        });
        match next {
            Some(&next) => self.move_to(cx, next),
            None => self.settle(cx),
        }
    }

    fn step(&mut self, cx: &mut EventCx<'_>, up: bool) {
        self.settle(cx);
        let Some((end, part)) = self.part() else { return };
        if part == Part::Day {
            self.kept_day = None;
        }
        let value = self.value.step(end, part, up, self.kind.cycle, self.kind.reach);
        let value = self.with_kept_day(end, part, value);
        self.apply(cx, value);
        self.announce_part(cx, false);
    }

    /// Goes to the next part, if there is one, once a part is whole.
    fn advance(&mut self, cx: &mut EventCx<'_>) {
        if self.current + 1 < self.written.slots.len() {
            self.move_to(cx, self.current + 1);
        }
    }

    fn character(&mut self, cx: &mut EventCx<'_>, character: char) -> Handled {
        let Some((end, part)) = self.part() else { return Handled::No };
        let digit = Glyphs::of(&self.words).digit(character);
        if let Some(digit) = digit {
            if part == Part::Period {
                return Handled::Yes;
            }
            let (_, most) = self.value.limits(end, part, self.kind.cycle);
            // A day may be typed before its month.
            let most = if part == Part::Day { 31 } else { most };
            let (typed, whole) = self.typed.unwrap_or_default().with(digit, part, most);
            self.typed = Some(typed);
            if whole {
                let value = self.with_part(end, part, typed.number);
                self.typed = None;
                self.apply(cx, value);
                self.advance(cx);
            } else {
                self.changed(cx);
            }
            return Handled::Yes;
        }
        if character.is_alphabetic() {
            let number = match part {
                Part::Month => {
                    let now = self.value.number(end, part, self.kind.cycle);
                    self.names.month_after(character, now)
                }
                Part::Period => self.names.period(character),
                _ => None,
            };
            let Some(number) = number else { return Handled::No };
            let value = self.with_part(end, part, number);
            self.apply(cx, value);
            self.announce_part(cx, false);
            return Handled::Yes;
        }
        // The mark between two parts ends the one being typed.
        if self.typed.is_some() {
            self.settle(cx);
            self.advance(cx);
            return Handled::Yes;
        }
        Handled::No
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) || !self.shown.available {
            return Handled::No;
        }
        if self.popup.is_some() {
            return self.popup_key(cx, key);
        }
        if self.has_calendar()
            && matches!(
                (key.key(), held.alt),
                (Key::Named(Named::Down), true) | (Key::Named(Named::F(4)), false)
            )
        {
            self.open(cx);
            return Handled::Yes;
        }
        if held.control || held.alt || held.logo {
            return Handled::No;
        }
        match key.key() {
            Key::Named(Named::Left) => self.move_across(cx, false),
            Key::Named(Named::Right) => self.move_across(cx, true),
            Key::Named(Named::Up) => self.step(cx, true),
            Key::Named(Named::Down) => self.step(cx, false),
            Key::Named(named @ (Named::PageUp | Named::PageDown)) => {
                let Some((end, Part::Day)) = self.part() else { return Handled::No };
                self.settle(cx);
                let months = if *named == Named::PageUp { 1 } else { -1 };
                let Some(date) = self.value.date(end) else { return Handled::No };
                let value = self.value.with_date(end, date.plus_months(months), self.kind.reach);
                self.kept_day = None;
                self.apply(cx, value);
                self.announce_part(cx, false);
            }
            Key::Named(Named::Home) => self.move_to(cx, 0),
            Key::Named(Named::End) => {
                self.move_to(cx, self.written.slots.len().saturating_sub(1));
            }
            Key::Named(Named::Backspace) if self.typed.is_some() => {
                self.typed = None;
                self.changed(cx);
            }
            Key::Named(Named::Enter) if self.typed.is_some() => self.settle(cx),
            Key::Character(typed) => {
                let Some(character) = typed.chars().next() else { return Handled::No };
                return self.character(cx, character);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn range(&self) -> (Date, Date) {
        let first = self.value.date(0).unwrap_or(self.kind.today);
        (first, self.value.date(1).unwrap_or(first))
    }

    fn open(&mut self, cx: &mut EventCx<'_>) {
        if !self.has_calendar() || !self.shown.available {
            return;
        }
        self.settle(cx);
        let ranged = matches!(self.value, Value::Range(..));
        let lit = if ranged { self.range().1 } else { self.range().0 };
        self.popup = Some(Popup::new(within(lit, self.kind.reach), ranged));
        cx.announce(format::date(lit, DateStyle::Full));
        cx.relayout();
        cx.accessibility_changed();
    }

    fn close(&mut self, cx: &mut EventCx<'_>) {
        if self.popup.take().is_some() {
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn cells(&self, popup: &Popup) -> Vec<CellAt> {
        popup.cells(
            self.range(),
            matches!(self.value, Value::Range(..)),
            self.kind.today,
            time_settings().first_day(),
            self.kind.reach,
            &self.kind.shortcuts,
        )
    }

    /// Chooses `day` in the calendar: the field's day, or an end of its
    /// range.
    fn choose(&mut self, cx: &mut EventCx<'_>, day: Date, pressed: bool) {
        if within(day, self.kind.reach) != day {
            return;
        }
        let ranged = matches!(self.value, Value::Range(..));
        let Some(popup) = &mut self.popup else { return };
        let value = match popup.anchor {
            _ if !ranged => Value::Date(day),
            None => {
                popup.anchor = Some(day);
                popup.pressed = pressed.then_some(day);
                popup.hover = None;
                popup.light(day);
                cx.announce(
                    Text::message("dukui-date-first-end")
                        .arg("day", self.words.format(&format::date(day, DateStyle::Full))),
                );
                cx.relayout();
                cx.accessibility_changed();
                return;
            }
            Some(anchor) => Value::Range(anchor.min(day), anchor.max(day)),
        };
        self.pick(cx, value);
    }

    /// Takes `value` from the calendar, which closes.
    fn pick(&mut self, cx: &mut EventCx<'_>, value: Value) {
        self.close(cx);
        self.kept_day = None;
        self.apply(cx, value);
    }

    fn pick_shortcut(&mut self, cx: &mut EventCx<'_>, shortcut: RangeShortcut) {
        let (first, last) = shortcut.days(self.kind.today);
        let reach = self.kind.reach;
        self.pick(cx, Value::Range(within(first, reach), within(last, reach)));
    }

    /// Moves the keys to the shortcut at `index` under the calendar, or back
    /// to its days.
    fn move_to_shortcut(&mut self, cx: &mut EventCx<'_>, index: Option<usize>) {
        let Some(popup) = &mut self.popup else { return };
        popup.go_to_shortcut(index);
        cx.announce(match index.and_then(|index| self.kind.shortcuts.get(index)) {
            Some(shortcut) => shortcut.words(),
            None => format::date(popup.lit, DateStyle::Full),
        });
        cx.relayout();
        cx.accessibility_changed();
    }

    /// The keys while they are on the shortcut at `index`: Up and Down and
    /// Tab go along them, back to the days and, with Tab, out of the field.
    fn shortcut_key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent, index: usize) -> Handled {
        let last = self.kind.shortcuts.len().saturating_sub(1);
        let held = key.modifiers();
        match key.key() {
            Key::Named(Named::Up) if held.alt => self.close(cx),
            Key::Named(Named::Escape | Named::F(4)) => self.close(cx),
            Key::Named(Named::Tab) if !held.shift && index >= last => return Handled::No,
            Key::Named(Named::Down) if index >= last => {}
            Key::Named(Named::Up) => self.move_to_shortcut(cx, index.checked_sub(1)),
            Key::Named(Named::Tab) if held.shift => {
                self.move_to_shortcut(cx, index.checked_sub(1));
            }
            Key::Named(Named::Down | Named::Tab) => self.move_to_shortcut(cx, Some(index + 1)),
            Key::Named(Named::Enter | Named::Space) => {
                if let Some(&shortcut) = self.kind.shortcuts.get(index) {
                    self.pick_shortcut(cx, shortcut);
                }
            }
            _ => {}
        }
        Handled::Yes
    }

    fn move_lit(&mut self, cx: &mut EventCx<'_>, day: Date) {
        let day = within(day, self.kind.reach);
        let Some(popup) = &mut self.popup else { return };
        if day != popup.lit || popup.shortcut.is_some() {
            popup.hover = None;
            popup.light(day);
            cx.announce(format::date(day, DateStyle::Full));
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn popup_key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let Some(popup) = &self.popup else { return Handled::No };
        if let Some(index) = popup.shortcut {
            return self.shortcut_key(cx, key, index);
        }
        let lit = popup.lit;
        let forward = match cx.direction() {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        let first_day = time_settings().first_day();
        match key.key() {
            Key::Named(Named::Escape | Named::F(4)) => self.close(cx),
            Key::Named(Named::Up) if held.alt => self.close(cx),
            Key::Named(Named::Up) => self.move_lit(cx, lit.plus_days(-7)),
            Key::Named(Named::Down) => self.move_lit(cx, lit.plus_days(7)),
            Key::Named(named @ (Named::Left | Named::Right)) => {
                let days = if *named == forward { 1 } else { -1 };
                self.move_lit(cx, lit.plus_days(days));
            }
            Key::Named(Named::PageUp) => self.move_lit(cx, lit.plus_months(-1)),
            Key::Named(Named::PageDown) => self.move_lit(cx, lit.plus_months(1)),
            Key::Named(Named::Home) => self.move_lit(cx, lit.start_of_week(first_day)),
            Key::Named(Named::End) => {
                self.move_lit(cx, lit.start_of_week(first_day).plus_days(6));
            }
            Key::Named(Named::Enter | Named::Space) => self.choose(cx, lit, false),
            Key::Named(Named::Tab) if !held.shift && !self.kind.shortcuts.is_empty() => {
                self.move_to_shortcut(cx, Some(0));
            }
            // Tab leaves the field, which closes the calendar.
            Key::Named(Named::Tab) => return Handled::No,
            _ => {}
        }
        Handled::Yes
    }

    fn popup_event(&mut self, cx: &mut EventCx<'_>, event: PopupEvent) -> Handled {
        let Some(popup) = &self.popup else { return Handled::No };
        let what = match event {
            PopupEvent::Pick(row) | PopupEvent::Release(row) | PopupEvent::Hover(row) => {
                self.cells(popup).get(row).map(|cell| cell.what)
            }
            _ => None,
        };
        let lit = popup.lit;
        match (event, what) {
            (PopupEvent::Dismiss, _) => self.close(cx),
            (PopupEvent::Scroll(months), _) => {
                // A wheel moves a month a notch.
                let months = i32::try_from(months.signum()).unwrap_or(0);
                self.move_lit(cx, lit.plus_months(months));
            }
            (PopupEvent::Pick(_), Some(CellWhat::Back)) => {
                self.move_lit(cx, lit.plus_months(-1));
            }
            (PopupEvent::Pick(_), Some(CellWhat::Ahead)) => {
                self.move_lit(cx, lit.plus_months(1));
            }
            (PopupEvent::Pick(_), Some(CellWhat::Day { date, .. })) => {
                self.choose(cx, date, true);
            }
            (PopupEvent::Pick(_), Some(CellWhat::Shortcut { shortcut, .. })) => {
                self.pick_shortcut(cx, shortcut);
            }
            (PopupEvent::Hover(_), Some(CellWhat::Day { date, .. })) => {
                if within(date, self.kind.reach) == date
                    && let Some(popup) = &mut self.popup
                    && popup.anchor.is_some()
                    && popup.hover != Some(date)
                {
                    popup.hover = Some(date);
                    popup.version += 1;
                    cx.relayout();
                }
            }
            (PopupEvent::Release(_), Some(CellWhat::Day { date, .. })) => {
                let pressed = self.popup.as_mut().and_then(|popup| popup.pressed.take());
                if pressed.is_some_and(|pressed| pressed != date) {
                    self.choose(cx, date, false);
                }
            }
            _ => {}
        }
        Handled::Yes
    }

    /// Where the calendar's button is, from the widget's corner.
    fn button(&self) -> Option<Rect> {
        self.has_calendar().then(|| {
            let left = if self.rtl { 0.0 } else { self.size.width - BUTTON };
            Rect::new(Point::new(left, 0.0), Size::new(BUTTON, self.size.height))
        })
    }

    fn press(&mut self, cx: &mut EventCx<'_>, at: Point) {
        if self.button().is_some_and(|button| button.contains(at)) {
            if self.popup.is_some() {
                self.close(cx);
            } else {
                self.open(cx);
            }
            return;
        }
        // The part under the pointer, or the nearest.
        let at = Point::new(at.x - self.shift(), at.y);
        let distance = |place: &Rect| (place.left() - at.x).max(at.x - place.right()).max(0.0);
        let nearest = (0..self.places.len())
            .min_by(|&a, &b| distance(&self.places[a]).total_cmp(&distance(&self.places[b])));
        if let Some(nearest) = nearest {
            self.move_to(cx, nearest);
        }
    }

    fn copy(&self, cx: &mut EventCx<'_>) {
        cx.copy(ClipboardData::text(without_isolates(&self.written.text)));
        cx.announce(Text::message("dukui-field-copied"));
    }

    fn pasted(&mut self, cx: &mut EventCx<'_>, text: &str) {
        if !self.shown.available {
            return;
        }
        (self.typed, self.kept_day) = (None, None);
        let value = self.read(text);
        match value {
            Some(value) => self.apply(cx, value),
            None => {
                let reason = Text::message(match self.value {
                    Value::Time(_) => "dukui-date-not-a-time",
                    _ => "dukui-date-not-a-date",
                });
                if self.refusal.is_none() {
                    cx.announce(reason.clone());
                }
                self.refusal = Some(reason);
                self.changed(cx);
            }
        }
    }

    /// The value `text` says, if all of its days can be chosen: both ends of
    /// a range, or a day for the end that has the current part.
    fn read(&self, text: &str) -> Option<Value> {
        let language = self.words.formatting_language();
        let reach = self.kind.reach;
        let in_reach = |date: &Date| within(*date, reach) == *date;
        match self.value {
            Value::Time(_) => read_time(text, &self.names, &self.words).map(Value::Time),
            Value::Range(..)
                if let Some((first, last)) =
                    read_range(text, &self.names, &self.words, &language) =>
            {
                (in_reach(&first) && in_reach(&last)).then_some(Value::Range(first, last))
            }
            _ => {
                let end = self.part().map_or(0, |(end, _)| end);
                read_date(text, &self.names, &self.words, &language)
                    .filter(in_reach)
                    .map(|date| self.value.with_date(end, date, reach))
            }
        }
    }

    fn act(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        if !self.shown.available {
            return Handled::No;
        }
        // A request on an end of a range is for a part of that end.
        if let Some(end) = cx.part()
            && self.part().is_some_and(|(at, _)| at as u64 != end)
            && let Some(first) = self.written.slots.iter().position(|slot| slot.end as u64 == end)
        {
            self.move_to(cx, first);
        }
        match action {
            Action::Increment => self.step(cx, true),
            Action::Decrement => self.step(cx, false),
            Action::SetValue(number) => {
                let Some((end, part)) = self.part() else { return Handled::No };
                // A number that is none, or outside the part, is taken into it.
                let number =
                    if number.is_finite() { number.round() as u32 } else { return Handled::No };
                (self.typed, self.kept_day) = (None, None);
                let value = self.value.set(end, part, number, self.kind.cycle, self.kind.reach);
                self.apply(cx, value);
            }
            Action::Default | Action::Expand if self.popup.is_none() => self.open(cx),
            Action::Default | Action::Collapse => self.close(cx),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    /// The room before and after the text, in the order it reads.
    fn sides(&self) -> (f64, f64) {
        (PAD_X, if self.has_calendar() { BUTTON + PAD_X } else { PAD_X })
    }

    /// Where the text begins, from the widget's left.
    fn text_left(&self, width: f64) -> f64 {
        let (start, _) = self.sides();
        if self.rtl { self.size.width - start - width } else { start }
    }

    /// The room for the text, from the widget's corner.
    fn inside(&self) -> Rect {
        let (start, end) = self.sides();
        let left = if self.rtl { end } else { start };
        let width = (self.size.width - start - end).max(0.0);
        Rect::new(Point::new(left, 0.0), Size::new(width, self.size.height))
    }

    /// How far right the text is moved, so that the current part of one that
    /// is wider than its room shows.
    fn shift(&self) -> f64 {
        let Some(place) = self.places.get(self.current).filter(|_| self.focused) else {
            return 0.0;
        };
        let inside = self.inside();
        (inside.right() - place.right()).min(0.0) + (inside.left() - place.left()).max(0.0)
    }
}

impl AnyWidget for FieldWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FieldKind>() else { return };
        let words_changed = !Rc::ptr_eq(&self.words, &cx.env.translations);
        let shown = Shown::of(cx.env, &kind.shown);
        let changed = kind.value != self.value
            || kind.cycle != self.kind.cycle
            || kind.seconds != self.kind.seconds
            || kind.today != self.kind.today
            || kind.reach != self.kind.reach
            || words_changed;
        let renamed = !same_act(&kind.shown, &self.kind.shown);
        let availability =
            shown.available != self.shown.available || shown.reason != self.shown.reason;
        self.shown = shown;
        if kind.value != self.value || !self.shown.available {
            (self.kept_day, self.refusal) = (None, None);
        }
        self.value = kind.value;
        self.kind = kind.clone();
        if !self.shown.available {
            self.typed = None;
            self.popup = None;
        }
        if words_changed {
            self.words = Rc::clone(&cx.env.translations);
            self.read_language();
        }
        if changed && let Some(popup) = &mut self.popup {
            popup.version += 1;
        }
        if changed || availability {
            self.rewrite();
            cx.relayout();
        }
        if changed || renamed || availability {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.rtl = cx.inherited.direction == Direction::RightToLeft;
        let text = cx.line(&self.written.text, &TextStyle::body(), None);
        let (start, end) = self.sides();
        let least = if self.has_calendar() { DATE_WIDTH } else { TIME_WIDTH };
        let width = (text.size().width + start + end).max(least);
        let height = control_height(cx.inherited.tokens, cx.control_size()).max(text.size().height);
        let notes: Vec<(String, NoteKind)> =
            self.refusal.iter().map(|reason| (cx.env().text(reason), NoteKind::Error)).collect();
        let size = room.fit(Size::new(width.ceil(), height));
        self.notes = Notes::lay_out(cx, &notes, size.width);
        self.size = size;
        let left = self.text_left(text.size().width);
        let top = ((size.height - text.size().height) / 2.0).round();
        self.places = self
            .written
            .slots
            .iter()
            .map(|slot| {
                let rects = text.range_rects(slot.range.clone());
                let from = rects.iter().map(Rect::left).fold(f64::MAX, f64::min);
                let to = rects.iter().map(Rect::right).fold(f64::MIN, f64::max);
                Rect::new(
                    Point::new(left + from, top),
                    Size::new((to - from).max(0.0), text.size().height),
                )
            })
            .collect();
        self.laid = Some(text);
        room.fit(Size::new(size.width, size.height + self.notes.height()))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let all = cx.bounds();
        let bounds = Rect::new(all.origin, self.size);
        let dim = if self.shown.available || cx.high_contrast() { 1.0 } else { 0.55 };
        painter.opacity(dim, |painter| {
            paint_box(cx, painter, bounds, self.focused, self.refusal.is_some());
            let moved = |place: Rect, by: f64| {
                Rect::new(
                    Point::new(bounds.left() + place.left() + by, bounds.top() + place.top()),
                    place.size,
                )
            };
            let shift = self.shift();
            // A letter may reach a little out of its place.
            let mut room = moved(self.inside(), 0.0);
            room.origin.x -= PAD_X / 2.0;
            room.size.width += PAD_X;
            painter.clip(&room, |painter| {
                if self.focused
                    && let Some(&place) = self.places.get(self.current)
                {
                    let place = moved(place, shift);
                    painter.fill(&place, cx.color_named("selection"));
                    if cx.high_contrast() {
                        painter.stroke(&place, cx.color(Token::Focus), &StrokeStyle::new(1.0));
                    }
                }
                if let Some(laid) = &self.laid {
                    let size = laid.size();
                    let origin = Point::new(
                        bounds.left() + self.text_left(size.width) + shift,
                        bounds.top() + ((bounds.height() - size.height) / 2.0).round(),
                    );
                    let ink = if self.shown.available { Token::Text } else { Token::Muted };
                    laid.paint(painter, origin, cx.color(ink), Antialias::Gray);
                }
            });
            if let Some(button) = self.button() {
                let cell = moved(button, 0.0);
                let line = from_start(bounds, cx.direction(), bounds.width() - BUTTON, 1.0);
                painter.fill(
                    &Rect::new(
                        Point::new(line, bounds.top() + 1.0),
                        Size::new(1.0, bounds.height() - 2.0),
                    ),
                    cx.color_named("field.border"),
                );
                paint_arrow(cx, painter, cell, self.popup.is_some());
            }
        });
        if cx.ringed() {
            painter.stroke(
                &RoundedRect::new(bounds.inset(-1.0), cx.token_size("corner.field") + 1.0),
                cx.color(Token::Focus),
                &StrokeStyle::new(2.0),
            );
        }
        self.notes.paint(cx, painter, all, bounds.bottom());
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        vec![
            (Standard::Copy, CommandState::available()),
            (Standard::Paste, CommandState::available()),
        ]
    }

    fn wants_window(&self) -> bool {
        self.has_calendar()
    }

    fn surface(&self) -> Option<Surface> {
        let popup = self.popup.as_ref()?;
        // It hangs from the edge the box starts at.
        let (anchor_edge, gravity) = if self.rtl {
            (Edge::BottomRight, Edge::BottomLeft)
        } else {
            (Edge::BottomLeft, Edge::BottomRight)
        };
        let name = label_message(&*self.kind.shown.command);
        Some(Surface {
            content: panel(&self.cells(popup), name, &popup.narrow),
            version: popup.version,
            kind: SurfaceKind::Popup {
                anchor: Some(Rect::new(Point::new(0.0, 0.0), self.size)),
                anchor_edge,
                gravity,
                offset: (0.0, 2.0),
                grab: true,
                pointer: true,
            },
        })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.rtl = cx.direction() == Direction::RightToLeft;
        match event {
            Event::Focus(focused) => {
                self.focused = *focused;
                if !focused {
                    // What was typed is the person's, as in a field of a number.
                    self.settle(cx);
                    (self.kept_day, self.refusal, self.popup) = (None, None, None);
                    self.rewrite();
                    cx.relayout();
                }
                cx.repaint();
                Handled::Yes
            }
            Event::Pointer(pointer) => {
                let primary =
                    pointer.button().is_none_or(|button| button == PointerButton::Primary);
                if pointer.phase() == PointerPhase::Down && primary && self.shown.available {
                    self.press(cx, pointer.position());
                    return Handled::Yes;
                }
                Handled::No
            }
            Event::Key(key) => self.key(cx, key),
            Event::Popup(event) => self.popup_event(cx, *event),
            Event::Standard(Standard::Copy) => {
                self.copy(cx);
                Handled::Yes
            }
            Event::Standard(Standard::Paste) => {
                cx.paste();
                Handled::Yes
            }
            Event::Pasted(text) => {
                self.pasted(cx, text);
                Handled::Yes
            }
            Event::Action(action) => self.act(cx, action),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.name_by_command(&*self.kind.shown.command);
        let available = self.shown.available;
        if !available && let Some(reason) = &self.shown.reason {
            node.set_disabled(reason.clone());
        }
        if let Some(reason) = &self.refusal {
            node.set_state(State::Invalid);
            node.add_to_description([reason.clone()]);
        }
        let actions = [Action::Increment, Action::Decrement];
        match self.value {
            Value::Range(..) => {
                node.set_role(Role::Group);
                let origin = cx.bounds().origin;
                for end in 0..2 {
                    let mut part = access::Node::default();
                    part.set_role(Role::DateField);
                    part.set_name(end_name(end));
                    part.set_value_text(self.value.words(end, false));
                    match &self.shown.reason {
                        Some(reason) if !available => part.set_disabled(reason.clone()),
                        _ => actions.iter().for_each(|action| part.add_action(action.clone())),
                    }
                    // Each end has its half of the box, which a finger can hit.
                    let (start, after) = self.sides();
                    let half = (self.size.width - start - after) / 2.0;
                    let first_half = (end == 0) != self.rtl;
                    let from = if self.rtl { after } else { start };
                    let left = from + if first_half { 0.0 } else { half };
                    let place = Rect::new(
                        Point::new(origin.x + left, origin.y),
                        Size::new(half, self.size.height),
                    );
                    node.add_part(end as u64, place, part);
                }
            }
            Value::Date(_) => node.set_role(Role::DateField),
            Value::Time(_) => node.set_role(Role::TimeField),
        }
        if !matches!(self.value, Value::Range(..)) {
            node.set_value_text(self.value.words(0, self.kind.seconds));
            if available {
                actions.into_iter().for_each(|action| node.add_action(action));
                if let Some((end, part)) = self.part() {
                    let number = self.value.number(end, part, self.kind.cycle);
                    node.add_action(Action::SetValue(f64::from(number)));
                }
            }
        }
        if self.has_calendar() && available {
            let open = self.popup.is_some();
            node.set_state(if open { State::Expanded } else { State::Collapsed });
            node.add_action(Action::Default);
        }
    }
}

/// What the screen reader calls an end of a range.
fn end_name(end: usize) -> Text {
    Text::message(if end == 0 { "dukui-date-from" } else { "dukui-date-to" })
}

/// Today, as the view that describes a field reads it.
pub(super) fn today_and_cycle() -> (Date, HourCycle) {
    (settings::today(), time_settings().hour_cycle())
}
