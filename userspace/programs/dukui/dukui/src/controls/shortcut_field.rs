// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `shortcut_field(shortcut, make)`: the keys something is to have, shown as
//! key caps, which a person changes by pressing it and then the new keys.
//!
//! While it listens it has every key of the window ([`Catch`]), the window
//! server's own too. It keeps no keys of its own: it sends the command, and
//! shows what the view then gives it. Keys that
//! [`ShortcutField::taken_by`] says are in use are not sent; the field says
//! who has them and offers to take them.
//!
//! When a key is not taken, start at `FieldWidget::caught`, then
//! `controls/catch.rs` and `Shortcut::of`.

#[cfg(test)]
mod tests;
mod value;

use std::any::Any;
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, Options, TextStyle, Weight};
use dukui_tokens::Token;

pub use self::value::{NotAShortcut, Shortcut};
use super::catch::{Catch, Caught};
use super::field::frame::{NoteKind, Notes, PAD_X, paint_box};
use super::keys_label::CapRow;
use super::look::{Shown, Touch, control_height, from_start, same_act, shortcut_parts};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::host::keys::is_modifier;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerPhase, UpdateCx, value_command,
};

/// The narrowest the box is.
const WIDTH: f64 = 200.0;

/// Room between the box, the sentence under it and the link.
const GAP: f64 = 4.0;

/// The reader's key for the link.
const LINK: u64 = 1;

/// The least height of the link, which a finger can hit.
const LINK_HEIGHT: f64 = 24.0;

/// Who has keys that a person pressed, as
/// [`ShortcutField::taken_by`] answers.
#[derive(Clone, Debug)]
pub struct Taken<C> {
    /// What has them, such as the name of a command.
    pub name: Text,
    /// The command that gives the keys to what the field is for, sent by the
    /// link "Take it from there". None where they cannot be taken.
    pub take: Option<C>,
}

/// Asks who has a shortcut.
type TakenBy = Rc<dyn Fn(&Shortcut) -> Option<Taken<Act>>>;

/// A field of a shortcut, as `shortcut_field(shortcut, make)` makes it.
pub struct ShortcutField<C, G> {
    shortcut: Option<Shortcut>,
    command: G,
    send: Rc<dyn Fn(Option<Shortcut>) -> G>,
    taken: Option<TakenBy>,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A field showing the keys of `shortcut`, or "None". Pressed, it waits for
/// the next keys and sends the command `make` gives for them; Escape alone
/// ends the waiting and Backspace alone sends the command for none.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn shortcut_field<C, G>(
    shortcut: Option<Shortcut>,
    make: impl Fn(Option<Shortcut>) -> G + 'static,
) -> ShortcutField<C, G>
where
    G: Commands + SetsValue<Option<Shortcut>>,
{
    ShortcutField {
        shortcut,
        command: value_command(shortcut, &make),
        send: Rc::new(make),
        taken: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> ShortcutField<C, G> {
    /// Asks `who` about the keys a person presses. Where it answers, the
    /// field does not send them: it shows who has them under the box.
    #[must_use]
    pub fn taken_by<H: Commands>(
        mut self,
        who: impl Fn(&Shortcut) -> Option<Taken<H>> + 'static,
    ) -> ShortcutField<C, G>
    where
        C: Uses<H>,
    {
        let route = C::route();
        self.taken = Some(Rc::new(move |shortcut| {
            who(shortcut).map(|taken| Taken {
                name: taken.name,
                take: taken.take.map(|command| Act::new(Rc::new(command), route)),
            })
        }));
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<Option<Shortcut>>> IntoElement<C> for ShortcutField<C, G> {
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let send = self.send;
        let kind = FieldKind {
            shortcut: self.shortcut,
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(move |shortcut| Act::new(Rc::new(send(shortcut)), route)),
            taken: self.taken,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

/// The element the field makes.
#[derive(Clone)]
struct FieldKind {
    shortcut: Option<Shortcut>,
    /// The command made for the keys that show.
    shown: Act,
    send: Rc<dyn Fn(Option<Shortcut>) -> Act>,
    taken: Option<TakenBy>,
}

impl ElementKind for FieldKind {
    fn name(&self) -> &'static str {
        "shortcut_field"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FieldWidget {
            shown: Shown::of(cx.env, &self.shown),
            kind: self.clone(),
            touch: Touch::default(),
            catch: Catch::default(),
            focused: false,
            refusal: None,
            conflict: None,
            on_link: false,
            link_pressed: false,
            laid: Laidout::default(),
        })
    }
}

/// Lays the field out and tells the reader of it again.
fn changed(cx: &mut EventCx<'_>) {
    cx.relayout();
    cx.accessibility_changed();
}

/// Keys that were pressed and are in use.
struct Conflict {
    keys: Shortcut,
    taken: Taken<Act>,
}

/// What the last layout made.
#[derive(Default)]
struct Laidout {
    /// Where the box starts, which is narrower than the sentence under it
    /// may be.
    left: f64,
    size: Size,
    caps: CapRow,
    /// "None", or the words asking for keys.
    words: Option<Arc<Laid>>,
    notes: Notes,
    sentence: Option<Arc<Laid>>,
    sentence_at: f64,
    link: Option<(Arc<Laid>, Rect)>,
}

struct FieldWidget {
    kind: FieldKind,
    shown: Shown,
    touch: Touch,
    /// Waits for the keys after a press.
    catch: Catch,
    focused: bool,
    /// Why the keys last pressed cannot be a shortcut.
    refusal: Option<Text>,
    conflict: Option<Conflict>,
    /// Whether the keys act on the link rather than on the box.
    on_link: bool,
    link_pressed: bool,
    laid: Laidout,
}

impl FieldWidget {
    fn listen(&mut self, cx: &mut EventCx<'_>) {
        if !self.shown.available {
            return;
        }
        self.on_link = false;
        self.refusal = None;
        self.conflict = None;
        self.catch.start(cx, Text::message("dukui-shortcut-listening"));
        cx.relayout();
    }

    fn stop(&mut self, cx: &mut EventCx<'_>) {
        self.catch.stop(cx);
        cx.relayout();
    }

    fn send(&mut self, cx: &mut EventCx<'_>, shortcut: Option<Shortcut>) {
        if shortcut != self.kind.shortcut {
            cx.send_edit((self.kind.send)(shortcut));
        }
    }

    /// Takes the keys of `key`, which went down while the field listened. A
    /// modifier is only held for the key to come.
    fn caught(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) {
        if is_modifier(key.key()) {
            return;
        }
        let held = key.modifiers();
        let alone = !(held.shift || held.control || held.alt || held.logo);
        if alone && matches!(key.key(), Key::Named(Named::Backspace)) {
            self.send(cx, None);
        } else {
            self.choose(cx, Shortcut::of(key));
        }
        self.stop(cx);
    }

    /// Sends the keys pressed, or shows why not: they are no shortcut, or
    /// something else has them.
    fn choose(&mut self, cx: &mut EventCx<'_>, pressed: Result<Shortcut, Text>) {
        let keys = match pressed {
            Ok(keys) => keys,
            Err(why) => {
                cx.announce(why.clone());
                self.refusal = Some(why);
                return;
            }
        };
        match self.kind.taken.as_ref().and_then(|who| who(&keys)) {
            Some(taken) if Some(keys) != self.kind.shortcut => {
                cx.announce(sentence(keys, &taken.name));
                self.conflict = Some(Conflict { keys, taken });
            }
            _ => self.send(cx, Some(keys)),
        }
    }

    /// Whether the link shows and can be pressed.
    fn has_link(&self) -> bool {
        self.conflict.as_ref().is_some_and(|conflict| conflict.taken.take.is_some())
            && self.shown.available
    }

    fn take(&mut self, cx: &mut EventCx<'_>) {
        if let Some(act) = self.conflict.take().and_then(|conflict| conflict.taken.take) {
            cx.send(act);
        }
        self.on_link = false;
        changed(cx);
    }

    /// Moves the keys to the link, or back to the box. The reader's focus
    /// stays on the field, so it is told where they are.
    fn move_to_link(&mut self, cx: &mut EventCx<'_>, on_link: bool) {
        self.on_link = on_link;
        cx.announce(if on_link {
            Text::message("dukui-shortcut-take")
        } else {
            self.value_words()
        });
        cx.repaint();
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        if !matches!(key.phase(), KeyPhase::Down) {
            return Handled::No;
        }
        let held = key.modifiers();
        if held.control || held.alt || held.logo {
            return Handled::No;
        }
        match key.key() {
            // Tab goes from the box to the link under it and back.
            Key::Named(Named::Tab) if self.has_link() && held.shift == self.on_link => {
                self.move_to_link(cx, !self.on_link);
            }
            Key::Named(Named::Enter | Named::Space) if self.on_link => self.take(cx),
            Key::Named(Named::Enter | Named::Space) if !held.shift => self.listen(cx),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Pointer(pointer) = event else { return Handled::No };
        let is_primary = pointer.button().is_none_or(|button| button == PointerButton::Primary);
        let over_link = is_primary
            && self.has_link()
            && self.laid.link.as_ref().is_some_and(|(_, at)| at.contains(pointer.position()));
        match pointer.phase() {
            PointerPhase::Down if over_link => {
                self.link_pressed = true;
                return Handled::Yes;
            }
            PointerPhase::Up if self.link_pressed => {
                self.link_pressed = false;
                if over_link {
                    self.take(cx);
                }
                return Handled::Yes;
            }
            PointerPhase::Cancel => self.link_pressed = false,
            _ => {}
        }
        let at = pointer.position();
        let in_box = event.at(Point::new(at.x - self.laid.left, at.y));
        let Some(touched) = self.touch.event(&in_box, self.laid.size) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            if self.catch.catches() {
                self.stop(cx);
            } else {
                self.listen(cx);
            }
        }
        Handled::Yes
    }

    /// The keys in words, as the reader says them.
    fn value_words(&self) -> Text {
        match &self.kind.shortcut {
            _ if self.catch.catches() => Text::message("dukui-shortcut-listening"),
            Some(keys) => Text::data(&keys.spoken()),
            None => Text::message("dukui-shortcut-none"),
        }
    }
}

/// "Super+S is taken by "Search"."
fn sentence(keys: Shortcut, name: &Text) -> Text {
    Text::message("dukui-shortcut-taken").arg("keys", keys.to_string()).arg("name", name.clone())
}

/// Where `keys` stand in `words`, which name them, and the weight that has
/// them stand out.
fn strong(words: &str, keys: Shortcut) -> Option<(Range<usize>, Weight)> {
    let keys = keys.to_string();
    words.find(&keys).map(|at| (at..at + keys.len(), Weight::Bold))
}

impl AnyWidget for FieldWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FieldKind>() else { return };
        let shown = Shown::of(cx.env, &kind.shown);
        let same = same_act(&kind.shown, &self.kind.shown)
            && kind.shortcut == self.kind.shortcut
            && shown.available == self.shown.available
            && shown.reason == self.shown.reason;
        if !shown.available || kind.shortcut != self.kind.shortcut {
            self.refusal = None;
        }
        self.kind = kind.clone();
        self.shown = shown;
        if !self.shown.available {
            self.catch = Catch::default();
        }
        // The app says anew who has the keys: one that no longer has them is
        // not named, and there is nothing left to take.
        let had = self.conflict.take();
        let was = had.is_some();
        self.conflict = had.and_then(|Conflict { keys, .. }| {
            let taken = self.kind.taken.as_ref().and_then(|who| who(&keys))?;
            (Some(keys) != self.kind.shortcut).then_some(Conflict { keys, taken })
        });
        self.on_link &= self.has_link();
        if !same || was {
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let widest = if room.max.width.is_finite() { room.max.width } else { 2.0 * WIDTH };
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let body = TextStyle::body();
        let line = |cx: &LayoutCx<'_>, text: &Text, most: f64| {
            cx.line(&cx.env().text(text), &body, Some(most))
        };
        let inside = (widest - 2.0 * PAD_X).max(0.0);
        let mut laid = Laidout::default();
        match &self.kind.shortcut {
            _ if self.catch.catches() => {
                laid.words = Some(line(cx, &Text::message("dukui-shortcut-press"), inside));
            }
            Some(keys) => {
                let parts = shortcut_parts(&keys.to_string()).unwrap_or_default();
                let caps: Vec<String> = parts.iter().map(|part| part.cap().to_owned()).collect();
                laid.caps = CapRow::lay_out(cx, &caps);
            }
            None => laid.words = Some(line(cx, &Text::message("dukui-shortcut-none"), inside)),
        }
        let inner = laid.words.as_ref().map_or(laid.caps.size(), |words| words.size());
        let width = (inner.width + 2.0 * PAD_X).max(WIDTH).min(widest).ceil();
        laid.size = Size::new(width, height.max(inner.height));
        let refused: Vec<(String, NoteKind)> =
            self.refusal.iter().map(|why| (cx.env().text(why), NoteKind::Error)).collect();
        laid.notes = Notes::lay_out(cx, &refused, width);
        let mut bottom = laid.size.height + laid.notes.height();
        let mut wide = width;
        if let Some(Conflict { keys, taken }) = &self.conflict {
            let words = cx.env().text(&sentence(*keys, &taken.name));
            let weights = strong(&words, *keys).into_iter().collect();
            let options = Options { weights, ..Options::default() };
            let said = cx.lines_of(&words, &body, widest, &options);
            laid.sentence_at = bottom + GAP;
            bottom = laid.sentence_at + said.size().height;
            wide = wide.max(said.size().width);
            laid.sentence = Some(said);
            if self.has_link() {
                let link = line(cx, &Text::message("dukui-shortcut-take"), widest);
                let size = Size::new(link.size().width.max(LINK_HEIGHT), LINK_HEIGHT);
                wide = wide.max(size.width);
                laid.link = Some((link, Rect::new(Point::new(0.0, bottom), size)));
                bottom += size.height;
            }
        }
        let size = room.fit(Size::new(wide.ceil(), bottom.ceil()));
        // The box and the link start where the text of the region does.
        let bounds = Rect::new(Point::new(0.0, 0.0), size);
        let start = |width| from_start(bounds, cx.inherited.direction, 0.0, width);
        laid.left = start(laid.size.width);
        if let Some((_, at)) = &mut laid.link {
            at.origin.x = start(at.width());
        }
        self.laid = laid;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let all = cx.bounds();
        let size = self.laid.size;
        let bounds = Rect::new(Point::new(all.left() + self.laid.left, all.top()), size);
        let dim = if self.shown.available || cx.high_contrast() { 1.0 } else { 0.55 };
        let lit = self.catch.catches() || (self.focused && !self.on_link);
        painter.opacity(dim, |painter| {
            paint_box(cx, painter, bounds, lit, self.refusal.is_some());
            let inside = Rect::new(
                Point::new(bounds.left() + PAD_X, bounds.top()),
                Size::new((size.width - 2.0 * PAD_X).max(0.0), size.height),
            );
            if let Some(words) = &self.laid.words {
                let across = words.size();
                let x = from_start(inside, cx.direction(), 0.0, across.width);
                let y = bounds.top() + ((size.height - across.height) / 2.0).round();
                words.paint(painter, Point::new(x, y), cx.color(Token::Muted), Antialias::Gray);
            } else {
                let tall = self.laid.caps.size().height;
                let y = bounds.top() + ((size.height - tall) / 2.0).round();
                let row = Rect::new(Point::new(inside.left(), y), Size::new(inside.width(), tall));
                // Caps that have too little room end where the box does.
                painter.clip(&inside, |painter| self.laid.caps.paint(cx, painter, row));
            }
        });
        self.laid.notes.paint(cx, painter, bounds, bounds.bottom());
        if let Some(said) = &self.laid.sentence {
            let x = from_start(all, cx.direction(), 0.0, said.size().width);
            let at = Point::new(x, all.top() + self.laid.sentence_at);
            said.paint(painter, at, cx.color(Token::Text), Antialias::Gray);
        }
        if let Some((words, at)) = &self.laid.link {
            let across = words.size();
            let top = all.top() + at.top() + ((at.height() - across.height) / 2.0).round();
            let start = Point::new(all.left() + at.left(), top);
            let color = cx.ink(Token::Link);
            words.paint(painter, start, color, Antialias::Gray);
            if self.focused && self.on_link {
                let under = Point::new(start.x, start.y + across.height - 1.0);
                painter.fill(&Rect::new(under, Size::new(across.width, 2.0)), color);
            }
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn holds_keys(&self) -> bool {
        self.catch.catches()
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match self.catch.event(cx, event) {
            Caught::Pass => {}
            Caught::Swallowed => return Handled::Yes,
            Caught::Left => {
                cx.relayout();
                // Escape ends the listening and nothing behind it.
                if matches!(event, Event::Key(_)) {
                    return Handled::Yes;
                }
            }
            Caught::Key(key) => {
                self.caught(cx, key);
                return Handled::Yes;
            }
        }
        match event {
            Event::Focus(focused) => {
                self.focused = *focused;
                if !focused {
                    self.on_link = false;
                }
                cx.repaint();
                Handled::Yes
            }
            Event::Key(key) => self.key(cx, key),
            Event::Pointer(_) if self.shown.available => self.pointer(cx, event),
            Event::Action(Action::Default) if cx.part() == Some(LINK) => {
                if self.has_link() {
                    self.take(cx);
                }
                Handled::Yes
            }
            Event::Action(Action::Default) => {
                self.listen(cx);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value_text(self.value_words());
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
        if let Some(why) = &self.refusal {
            node.set_state(State::Invalid);
            node.add_to_description([why.clone()]);
        }
        let Some(Conflict { keys, taken }) = &self.conflict else { return };
        node.add_to_description([sentence(*keys, &taken.name)]);
        if let Some((_, at)) = &self.laid.link {
            let mut link = access::Node::default();
            link.set_role(Role::Link);
            link.set_name(Text::message("dukui-shortcut-take"));
            link.add_action(Action::Default);
            let origin = cx.bounds().origin;
            let place = Rect::new(Point::new(origin.x + at.left(), origin.y + at.top()), at.size);
            node.add_part(LINK, place, link);
        }
    }
}
