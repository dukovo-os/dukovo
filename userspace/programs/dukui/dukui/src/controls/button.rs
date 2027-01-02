// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `button(command)`: a button that sends its command (section 12).
//!
//! The label, the name the screen reader reads and the shortcut it says
//! after the role ("Increment, button, Control+Up") come from the command.
//! A badge's count is read as its description, "3 unread", or as the
//! words `.badge_label` gives, as a list's row reads its badge, and a count
//! of 0 shows and reads nothing. `.content(element)` shows an element in
//! the button in place of the label, and the screen reader then reads the
//! content's texts as the button's value ("Calendar, button, 10:42 AM"). The face
//! is the spec's: at rest, under the pointer and pressed; `.primary()` is
//! the default button; a command that `command_state` refuses is drawn
//! dim and does nothing, and its reason is on its node and in its tip. A
//! button that is the header of something that shows and hides says which
//! by `.expanded(open)`.
//!
//! `.ball()` is a round button of glass with its command's icon: Back and
//! Forward in the head of a window (`ball`).
//!
//! A command marked `destructive`, or `.destructive()`, has a red border on
//! a soft red ground. `.hold(..)` runs the command only after a press that
//! long (`hold`).
//!
//! `.warns()` has a border and words in the color of a warning, for a button
//! that ends at once what others do and destroys nothing.
//!
//! `.pill(..)` is a button with round ends and small words, one of several
//! ways on from a page (`pill`).
//!
//! `.progress(..)` shows work that the button started: a fill along its
//! bottom edge, or a ring while the length is not known. A press then
//! sends `.on_stop(..)` in place of the command (`work`).

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use self::hold::{Held, Holding};
use self::pill::Pill;
pub use self::sign::Sign;
use self::work::Work;
use super::badge;
use super::look::{
    Emphasis, Face, LookState, Shown, Touch, button_face, control_height, emphasis_ink, from_start,
    in_the_middle, paint_icon, paint_on_face, same_act, underline,
};
use super::progress::Turning;
use crate::access::{self, Action, Role};
use crate::command::{Commands, Uses, control_label, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::log;
use crate::render::Painter;
use crate::style::ControlSize;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Env;

/// Room between a button's edge and its label.
const PADDING: f64 = 10.0;
/// The same of a button over a scene, whose words are larger too, and of the
/// prominent one.
const SCENE_PADDING: f64 = 18.0;
const PROMINENT_PADDING: f64 = 26.0;
const SCENE_WORDS: f32 = 14.0;
const PROMINENT_WORDS: f32 = 15.5;

/// How strong the fill of a held button is over its face, which keeps the
/// words on it at 4.5:1 in every scheme.
const HELD_STRENGTH: f32 = 0.45;

mod ball;
mod hold;
mod pill;
mod sign;
mod work;

#[cfg(test)]
mod tests;

/// A button, as `button(command)` makes it. `C` is the commands of the
/// component whose view holds it, and `G` the group the command is of.
pub struct Button<C, G> {
    command: G,
    emphasis: Emphasis,
    flat: bool,
    icon_only: bool,
    ball: bool,
    sign: Option<Sign>,
    pill: Option<Pill>,
    badge: Option<u32>,
    badge_label: Option<Text>,
    expanded: Option<bool>,
    destructive: bool,
    hold: Option<Duration>,
    work: Option<Work>,
    stop: Option<Act>,
    content: Option<Rc<Node>>,
    also: Option<Act>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A button that sends `command` when it is pressed.
#[track_caller]
pub fn button<C, G: Commands>(command: G) -> Button<C, G> {
    Button {
        command,
        emphasis: Emphasis::Plain,
        flat: false,
        icon_only: false,
        ball: false,
        sign: None,
        pill: None,
        badge: None,
        badge_label: None,
        expanded: None,
        destructive: false,
        hold: None,
        work: None,
        stop: None,
        content: None,
        also: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G: Commands> Button<C, G> {
    /// The main button of its page or dialog, with a blue edge. Give each
    /// only one.
    #[must_use]
    pub fn primary(mut self) -> Button<C, G> {
        self.emphasis = Emphasis::Primary;
        self
    }

    /// The one button that goes on: "Play again", "Go on". It is in the
    /// theme's highlight, so it is found at once over anything, and as high
    /// as `.control_size(..)` says, like any button: in a bar as the controls
    /// beside it, and over a picture or a game large, with
    /// `ControlSize::Scene`. A view has one; `.initial_focus()` makes it
    /// what Enter does.
    #[must_use]
    pub fn prominent(mut self) -> Button<C, G> {
        self.emphasis = Emphasis::Prominent;
        self
    }

    /// Looks like the row of a list and not like a button, as high as its
    /// `.content`: for the header of what opens under it in a list. One
    /// that is `.primary` is the chosen row.
    #[must_use]
    pub fn flat(mut self) -> Button<C, G> {
        self.flat = true;
        self
    }

    /// Shows the command's icon in place of its label, which is then its
    /// name and its tooltip.
    #[must_use]
    pub fn icon_only(mut self) -> Button<C, G> {
        self.icon_only = true;
        self
    }

    /// Shows `sign` in place of the command's label, which is then its name
    /// and its tooltip: for the buttons of a small bar over what it is about,
    /// such as one that finds words. The cross is for a `.flat()` one.
    #[must_use]
    pub fn sign(mut self, sign: Sign) -> Button<C, G> {
        self.icon_only = true;
        self.sign = Some(sign);
        self
    }

    /// A round button of glass that shows its command's icon alone, for Back
    /// and Forward in the head of a window, before the
    /// [`address_bar`](crate::address_bar). It takes no words, no badge and
    /// no content.
    #[must_use]
    pub fn ball(mut self) -> Button<C, G> {
        self.icon_only = true;
        self.ball = true;
        self
    }

    /// A button with round ends and small words, for one of several ways on
    /// from a page that stand in a `wrap(..)`: the pages used last, or an
    /// app's own settings. `icon` names an icon of the system's set that
    /// stands before the words; an empty name is no icon. It looks alike
    /// with every emphasis.
    #[must_use]
    pub fn pill(mut self, icon: &'static str) -> Button<C, G> {
        self.pill = Some(Pill { icon });
        self
    }

    /// Shows a count at the end of the label, as a folder's unread mail;
    /// a count of 0 shows nothing. The screen reader reads it as "3
    /// unread".
    #[must_use]
    pub fn badge(mut self, count: u32) -> Button<C, G> {
        self.badge = Some(count);
        self
    }

    /// The words the screen reader reads in place of "3 unread", where the
    /// count is not of unread items: "2 waiting". The badge still shows
    /// the count. It comes after `.badge`.
    #[must_use]
    pub fn badge_label(mut self, label: impl Into<Text>) -> Button<C, G> {
        if self.badge.is_none() {
            log::bug(format_args!("`.badge_label` is for a button that `.badge` came before"));
        }
        self.badge_label = Some(label.into());
        self
    }

    /// Says that what the button shows and hides is shown, or is not, as
    /// the header of a disclosure does.
    #[must_use]
    pub fn expanded(mut self, open: bool) -> Button<C, G> {
        self.expanded = Some(open);
        self
    }

    /// Has the face say that the command destroys something: a red border
    /// on a soft red ground. A command marked `destructive` has it without
    /// this.
    #[must_use]
    pub fn destructive(mut self) -> Button<C, G> {
        self.destructive = true;
        self
    }

    /// Has a border and words in the color of a warning: for the one button of
    /// a page that ends at once what others do, and that destroys nothing, such
    /// as "Stop all AI clients". The color alone tells nobody: the label says
    /// what it ends. What cannot be brought back is `.destructive()`.
    #[must_use]
    pub fn warns(mut self) -> Button<C, G> {
        self.emphasis = Emphasis::Warning;
        self
    }

    /// Runs the command only once the button has been held for `length`,
    /// by the pointer or by Enter or Space; the ground fills as it is held,
    /// and letting go early sends nothing. The screen reader and switch
    /// access, which cannot hold, are asked the question a `confirm`
    /// command asks. A `length` of nothing is no hold.
    #[must_use]
    pub fn hold(mut self, length: Duration) -> Button<C, G> {
        self.hold = (!length.is_zero()).then_some(length);
        self
    }

    /// Says that the work the button started is under way, and how far
    /// it is from 0 to 1: a thin fill along the bottom edge. `None` is work
    /// whose length is not known, shown as a ring in place of the icon.
    /// Leave this out once the work has ended; the screen reader is then
    /// told so. While it is under way a press sends `.on_stop`'s command,
    /// or nothing without one.
    #[must_use]
    pub fn progress(mut self, fraction: Option<f64>) -> Button<C, G> {
        self.work = Some(Work::new(fraction));
        self
    }

    /// The command a press sends while `.progress` shows work, with a
    /// small stop sign at the end of the button. Without `.progress` it is
    /// not used.
    #[must_use]
    pub fn on_stop<S: Commands>(mut self, command: S) -> Button<C, G>
    where
        C: Uses<S>,
    {
        self.stop = Some(Act::new(Rc::new(command), <C as Uses<S>>::route()));
        self
    }

    /// Sends `act` after its command.
    pub(crate) fn also(mut self, act: Act) -> Button<C, G> {
        self.also = Some(act);
        self
    }

    /// Shows `element` in place of the label; the button's name is still
    /// the command's label.
    #[must_use]
    pub fn content(mut self, element: impl IntoElement<C>) -> Button<C, G> {
        self.content = Some(element.into_element().node);
        self
    }
}

impl<C: Uses<G>, G: Commands> IntoElement<C> for Button<C, G> {
    fn into_element(self) -> Element<C> {
        if cfg!(debug_assertions)
            && self.content.is_none()
            && !self.icon_only
            && control_label(&self.command).is_none()
        {
            log::bug(format_args!(
                "the button of `{}` would show no words: its command is `internal`, which has \
                 no label. Give it a message, or `.content(..)`; in a dialog use `.answer(..)`",
                self.command.id()
            ));
        }
        let made = self.made;
        // A key that stands for the button, which nobody holds, asks as well.
        let act = Act {
            ask: self.hold.is_some(),
            destructive: self.destructive,
            ..Act::new(Rc::new(self.command), C::route())
        };
        let kind = ButtonKind {
            act,
            emphasis: self.emphasis,
            flat: self.flat,
            icon_only: self.icon_only,
            ball: self.ball,
            sign: self.sign,
            pill: self.pill,
            badge: self.badge.filter(|count| *count > 0),
            badge_label: self.badge_label,
            expanded: self.expanded,
            hold: self.hold,
            work: self.work,
            stop: self.stop,
            also: self.also,
        };
        let is_ball = self.ball;
        let children = self.content.into_iter().map(Element::from_rc).collect();
        // The element offers the command that stops, so the window knows
        // whether it can run.
        let stops = kind.stops().cloned();
        let mut element = Element::new(Kind::Widget(Rc::new(kind)), children, false).made(made);
        element.wrapped_mut().offers.extend(stops);
        // The ring around a ball is round, which the ball draws.
        if is_ball { element.own_focus_ring() } else { element }
    }
}

#[derive(Clone)]
pub(crate) struct ButtonKind {
    /// What a press sends. That of a button that is held asks the person
    /// first, which only a whole hold makes needless.
    act: Act,
    emphasis: Emphasis,
    flat: bool,
    icon_only: bool,
    ball: bool,
    /// What stands in the icon's place.
    sign: Option<Sign>,
    /// The round ends and the icon of one that is a pill.
    pill: Option<Pill>,
    /// The count its badge shows, which is never 0.
    badge: Option<u32>,
    badge_label: Option<Text>,
    expanded: Option<bool>,
    hold: Option<Duration>,
    /// The work under way, while there is some.
    work: Option<Work>,
    stop: Option<Act>,
    /// What it sends besides, after its own command.
    also: Option<Act>,
}

impl ButtonKind {
    /// The command that stops the work under way.
    fn stops(&self) -> Option<&Act> {
        self.stop.as_ref().filter(|_| self.work.is_some())
    }

    /// The hold a press needs now: none while the press stops the work.
    fn held(&self) -> Option<Duration> {
        self.hold.filter(|_| self.work.is_none())
    }
}

impl ButtonKind {
    /// Whether it is the one button that goes on.
    pub(super) fn is_prominent(&self) -> bool {
        self.emphasis == Emphasis::Prominent
    }
}

impl ElementKind for ButtonKind {
    fn name(&self) -> &'static str {
        "button"
    }

    fn command(&self) -> Option<&Act> {
        // A key that stands for the button (its access key, Enter for the
        // default button) must not stop work, so there is none then.
        self.work.is_none().then_some(&self.act)
    }

    fn tooltip(&self) -> Option<Text> {
        self.held().map(|_| {
            Text::message("dukui-button-hold").arg("label", label_message(&*self.act.command))
        })
    }

    fn shows_label(&self) -> bool {
        !self.icon_only
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ButtonWidget::new(self.clone(), cx.env))
    }
}

struct ButtonWidget {
    kind: ButtonKind,
    label: String,
    /// The command's first shortcut, as the screen reader says it.
    shortcut: Option<String>,
    /// The command's `.tooltip`, which the reader hears as a description.
    tooltip: Option<String>,
    shown: Shown,
    touch: Touch,
    /// A press on a button that `.hold`s, while it lasts.
    holding: Option<Holding>,
    /// The command a hold that lasted long enough sends.
    fired: Option<Act>,
    /// The ring of work whose length is not known.
    turning: Turning,
    /// The person reduces motion, so the ring stands still.
    is_still: bool,
    /// The person pressed the stop sign, so the end of the work is no news
    /// to them.
    stopped: bool,
    text: Option<Arc<Laid>>,
    badge: Option<Arc<Laid>>,
    has_content: bool,
    /// How large the icon of an icon-only button is drawn.
    icon_side: f64,
}

impl ButtonWidget {
    fn new(kind: ButtonKind, env: &Env) -> ButtonWidget {
        let mut widget = ButtonWidget {
            kind,
            label: String::new(),
            shortcut: None,
            tooltip: None,
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            holding: None,
            fired: None,
            turning: Turning::default(),
            is_still: false,
            stopped: false,
            text: None,
            badge: None,
            has_content: false,
            icon_side: 0.0,
        };
        widget.read(env);
        widget
    }

    /// What the window says of the command.
    fn read(&mut self, env: &Env) {
        self.is_still = env.reduce_motion;
        self.label = env.label(&*self.kind.act.command);
        self.shortcut = env.spoken_shortcut(&*self.kind.act.command);
        self.tooltip = env.command_attribute(&*self.kind.act.command, "tooltip");
        self.shown = match (self.kind.work, self.kind.stops()) {
            // Work that nothing stops is no unavailable button.
            (Some(_), None) => Shown { available: true, reason: None },
            (_, stop) => Shown::of(env, stop.unwrap_or(&self.kind.act)),
        };
    }

    fn face(&self) -> Face {
        match self.touch.face() {
            _ if !self.shown.available => Face::Rest,
            _ if self.kind.work.is_some() && self.kind.stop.is_none() => Face::Rest,
            // The fill says that a button is held.
            Face::Pressed if self.kind.held().is_some() => Face::Hover,
            face => face,
        }
    }

    /// Starts a hold of `by`, unless one is under way.
    fn start(&mut self, cx: &mut EventCx<'_>, by: Held, length: Duration) {
        if self.holding.is_none() && self.shown.available {
            self.holding = Some(Holding::new(by, cx.now(), length, cx.reduce_motion()));
            cx.repaint();
        }
    }

    /// Ends the hold with nothing sent, if `by` is what holds.
    fn let_go(&mut self, cx: &mut EventCx<'_>, by: Held) {
        if self.holding.is_some_and(|holding| holding.by == by) {
            self.holding = None;
            cx.repaint();
        }
    }

    /// The events of a button that `.hold`s for `length`.
    fn held_event(&mut self, cx: &mut EventCx<'_>, event: &Event, length: Duration) -> Handled {
        match event {
            Event::Pointer(pointer) => {
                if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
                    return Handled::No;
                }
                let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
                if touched.changed {
                    cx.repaint();
                }
                match pointer.phase() {
                    PointerPhase::Down if self.touch.pressed => {
                        self.start(cx, Held::Pointer, length);
                    }
                    PointerPhase::Down | PointerPhase::Scroll | PointerPhase::PenGesture => {}
                    _ if self.touch.pressed && self.touch.hovered => {}
                    _ => self.let_go(cx, Held::Pointer),
                }
                Handled::Yes
            }
            Event::Key(key) => match *key.key() {
                Key::Named(named @ (Named::Enter | Named::Space)) => {
                    match key.phase() {
                        KeyPhase::Down => self.start(cx, Held::Key(named), length),
                        KeyPhase::Repeat => {}
                        KeyPhase::Up | KeyPhase::Cancel => self.let_go(cx, Held::Key(named)),
                    }
                    Handled::Yes
                }
                Key::Named(Named::Escape) if self.holding.is_some() => {
                    self.holding = None;
                    cx.repaint();
                    Handled::Yes
                }
                _ => Handled::No,
            },
            Event::Focus(false) => {
                if self.holding.take().is_some() {
                    cx.repaint();
                }
                Handled::No
            }
            Event::Action(Action::Default) => {
                if self.shown.available {
                    cx.send(self.kind.act.clone());
                }
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    /// The press of a button whose work is under way.
    fn stop(&mut self, cx: &mut EventCx<'_>) {
        if let Some(stop) = self.kind.stops()
            && self.shown.available
        {
            self.stopped = true;
            cx.send(stop.clone());
        }
    }

    /// Draws the fill of a hold, from the start edge.
    fn paint_hold(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let Some(holding) = self.holding else { return };
        let width = (bounds.width() * holding.filled).round();
        if width <= 0.0 {
            return;
        }
        let destroys = self.emphasis() == Emphasis::Destructive;
        let token = if destroys { Token::Bad } else { Token::Accent };
        let left = from_start(bounds, cx.direction(), 0.0, width);
        let fill = Rect::new(Point::new(left, bounds.top()), Size::new(width, bounds.height()));
        let outline = RoundedRect::new(bounds, cx.token_size("corner.button"));
        painter.clip(&outline, |painter| {
            painter.fill(&fill, cx.color(token).with_alpha(HELD_STRENGTH));
        });
    }

    /// How much it stands out: the default button does only while it can be
    /// pressed, and red goes before any other.
    fn emphasis(&self) -> Emphasis {
        match (self.kind.act.emphasis(), self.kind.emphasis) {
            (Emphasis::Destructive, _) => Emphasis::Destructive,
            (_, Emphasis::Primary) if !self.shown.available => Emphasis::Plain,
            (_, emphasis) => emphasis,
        }
    }

    /// Whether it shows a ring.
    fn has_ring(&self) -> bool {
        self.kind.work == Some(Work::Unknown)
    }

    /// The room at both ends of its words, and their style, at `size`.
    fn words(&self, size: ControlSize) -> (f64, TextStyle) {
        let body = TextStyle::body();
        match (self.kind.emphasis, size) {
            (Emphasis::Prominent, ControlSize::Scene) => {
                (PROMINENT_PADDING, body.size(PROMINENT_WORDS).weight(Weight::Semibold))
            }
            (Emphasis::Prominent, _) => (PADDING, body.weight(Weight::Semibold)),
            (_, ControlSize::Scene) => (SCENE_PADDING, body.size(SCENE_WORDS)),
            _ => (PADDING, body),
        }
    }
}

impl AnyWidget for ButtonWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ButtonKind>() else { return };
        let (label, available, reason) =
            (self.label.clone(), self.shown.available, self.shown.reason.clone());
        let changed = !same_act(&kind.act, &self.kind.act)
            || (kind.emphasis, kind.flat, kind.icon_only, kind.ball, kind.badge, &kind.badge_label)
                != (
                    self.kind.emphasis,
                    self.kind.flat,
                    self.kind.icon_only,
                    self.kind.ball,
                    self.kind.badge,
                    &self.kind.badge_label,
                )
            || (kind.pill, kind.sign) != (self.kind.pill, self.kind.sign);
        let turned = kind.expanded != self.kind.expanded;
        let at_work = kind.work.is_some();
        let other_stop = match (&kind.stop, &self.kind.stop) {
            (Some(one), Some(other)) => !same_act(one, other),
            (one, other) => one.is_some() != other.is_some(),
        };
        let reshaped = at_work != self.kind.work.is_some()
            || kind.work.map(Work::is_known) != self.kind.work.map(Work::is_known)
            || other_stop;
        let moved = kind.work != self.kind.work;
        if at_work != self.kind.work.is_some() {
            // A press that began before is not one on what is there now.
            self.holding = None;
            self.touch.pressed = false;
            if at_work {
                self.stopped = false;
            } else if !self.stopped || self.kind.work.is_some_and(Work::is_done) {
                let label = label_message(&*kind.act.command);
                cx.announce(Text::message("dukui-button-done").arg("label", label));
            }
        }
        let repainted = kind.act.emphasis() != self.kind.act.emphasis();
        if kind.hold != self.kind.hold || !same_act(&kind.act, &self.kind.act) {
            self.holding = None;
        }
        self.kind = kind.clone();
        self.read(cx.env);
        if !self.shown.available {
            self.holding = None;
        }
        if repainted {
            cx.repaint();
        }
        if turned {
            cx.accessibility_changed();
        }
        if moved {
            cx.repaint();
            cx.accessibility_changed();
        }
        if changed || reshaped || label != self.label {
            cx.relayout();
        } else if available != self.shown.available || reason != self.shown.reason {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.control_size();
        let height = control_height(cx.inherited.tokens, size);
        let (padding, style) = self.words(size);
        let least = cx.token_size("control-size.button-width");
        self.has_content = cx.len() > 0;
        if let Some(pill) = self.kind.pill {
            if self.has_content {
                self.text = None;
                return pill.lay_out_content(cx, room);
            }
            let (laid, size) = pill.lay_out(cx, &self.label, room);
            self.text = Some(laid);
            return size;
        }
        self.badge = self.kind.badge.map(|count| badge::lay_out(cx, count));
        let badge = self.badge.as_ref().map_or(0.0, |laid| badge::GAP + badge::width(laid));
        let (lead, trail) = work::room(&self.kind);
        if self.has_content {
            let most = if self.kind.flat { room.max.height } else { height };
            let inner = Size::new((room.max.width - 2.0 * padding - lead - trail).max(0.0), most);
            let content = cx.measure(0, Constraints::loose(inner));
            let height = if self.kind.flat { content.height.max(height) } else { height };
            let width = content.width + 2.0 * padding + lead + trail;
            let size = room.fit(Size::new(width.max(least), height));
            let top = ((size.height - content.height) / 2.0).max(0.0);
            let start = ((size.width - content.width - lead - trail) / 2.0).max(0.0);
            cx.place(0, Point::new(start + lead, top), content);
            return size;
        }
        if self.kind.ball {
            self.text = None;
            let side = height + ball::WIDER;
            self.icon_side = ball::ICON * side / ball::SIDE;
            return room.fit(Size::new(side, side));
        }
        if self.kind.icon_only {
            self.text = None;
            self.icon_side = cx.icon_size();
            return room.fit(Size::new(height + trail, height));
        }
        let beside = 2.0 * padding + badge + lead + trail;
        let available = (room.max.width.is_finite()).then(|| (room.max.width - beside).max(0.0));
        let laid = cx.line(&self.label, &style, available);
        let width = (laid.size().width + beside).max(least);
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn baseline(&self) -> Option<f64> {
        None
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        if self.kind.ball {
            let icon = self.kind.act.command.attributes().menu_icon();
            let icon = icon.map(|icon| (icon, in_the_middle(bounds, self.icon_side)));
            ball::paint(cx, painter, bounds, self.shown.available.then(|| self.face()), icon);
            return;
        }
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        if let Some(pill) = self.kind.pill {
            let (face, words) = (self.face(), self.text.as_deref());
            painter.opacity(dim, |painter| pill.paint(cx, painter, bounds, face, words));
            return;
        }
        painter.opacity(dim, |painter| {
            let face = self.face();
            if self.kind.flat {
                let hovered = matches!(face, Face::Hover | Face::Pressed);
                let selected = self.kind.emphasis == Emphasis::Primary;
                let look = LookState { hovered, selected, ..LookState::default() };
                cx.item(painter, look, bounds);
            } else {
                button_face(cx, painter, bounds, face, self.emphasis());
            }
            self.paint_hold(cx, painter, bounds);
            work::paint_fill(&self.kind, cx, painter, bounds);
            let ink = emphasis_ink(cx, face, self.emphasis(), self.shown.available);
            let turned = self.turning.turned();
            let (lead, trail) = work::room(&self.kind);
            work::paint_stop(&self.kind, cx, painter, bounds, ink);
            if self.has_content {
                work::paint_ring_at_start(&self.kind, cx, painter, bounds, turned);
                match self.emphasis() {
                    Emphasis::Prominent => cx.paint_children_on_highlight(painter),
                    Emphasis::Destructive => paint_on_face(cx, painter, Face::Rest),
                    Emphasis::Plain | Emphasis::Primary | Emphasis::Warning => {
                        paint_on_face(cx, painter, face);
                    }
                }
                return;
            }
            if self.kind.icon_only {
                // The icon keeps to the square at the start.
                let side = bounds.width() - trail;
                let left = from_start(bounds, cx.direction(), 0.0, side);
                let square =
                    Rect::new(Point::new(left, bounds.top()), Size::new(side, bounds.height()));
                if self.has_ring() {
                    work::paint_ring_in(cx, painter, square, turned);
                } else if let Some(sign) = self.kind.sign {
                    sign.paint(painter, square.center(), ink);
                } else if let Some(icon) = self.kind.act.command.attributes().menu_icon() {
                    paint_icon(cx, painter, icon, in_the_middle(square, self.icon_side));
                }
                return;
            }
            let Some(laid) = &self.text else { return };
            let width = laid.size().width;
            let badge = self.badge.as_ref().map_or(0.0, |laid| badge::GAP + badge::width(laid));
            // In the middle of a button that is wider than its words.
            let all = lead + width + badge + trail;
            let mut start = ((bounds.width() - all) / 2.0).round().max(PADDING);
            let direction = cx.direction();
            if lead > 0.0 {
                let left = from_start(bounds, direction, start, work::RING);
                let place = Rect::new(
                    Point::new(left, bounds.top()),
                    Size::new(work::RING, bounds.height()),
                );
                work::paint_ring_in(cx, painter, place, turned);
                start += lead;
            }
            let x = from_start(bounds, direction, start, width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            laid.paint(painter, Point::new(x, top), ink, Antialias::Gray);
            if let Some(key) = cx.walk.env.shown_access_key(self.kind.act.command.id())
                && let Some(range) = key.underline.clone()
            {
                underline(painter, laid, Point::new(x, top), range, ink);
            }
            start += width + badge::GAP;
            if let Some(count) = &self.badge {
                let left = from_start(bounds, direction, start, badge::width(count));
                badge::paint(cx, painter, count, left, bounds);
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn due(&self) -> Option<Duration> {
        let turns = self.has_ring() && !self.is_still;
        // Nobody holds a button whose work is under way.
        self.holding.map(|holding| holding.due).or(turns.then(|| self.turning.due()))
    }

    fn tick(&mut self, now: Duration) -> bool {
        if let Some(holding) = &mut self.holding {
            if holding.tick(now) {
                self.holding = None;
                self.fired = Some(Act { ask: false, ..self.kind.act.clone() });
            }
        } else {
            self.turning.tick(now);
        }
        true
    }

    fn fired(&mut self) -> Option<Act> {
        self.fired.take()
    }

    fn wants_window(&self) -> bool {
        self.kind.held().is_some() || self.has_ring()
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if let Some(length) = self.kind.held() {
            return self.held_event(cx, event, length);
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.kind.work.is_some() {
            self.stop(cx);
        } else if touched.activated && self.shown.available {
            cx.send(self.kind.act.clone());
            if let Some(also) = &self.kind.also {
                cx.send(also.clone());
            }
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.act.command);
        if let Some(work) = self.kind.work {
            let label = label_message(&*self.kind.act.command);
            node.set_name(work.spoken(label, self.kind.stop.is_some()));
        } else if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
        if let Some(count) = self.kind.badge {
            node.set_description(badge::spoken(count, self.kind.badge_label.as_ref()));
        }
        if let Some(tooltip) = &self.tooltip {
            node.add_to_description([Text::data(tooltip)]);
        }
        if let Some(words) = self.kind.tooltip() {
            node.add_to_description([words]);
        }
        if self.has_content {
            node.read_content_as_value();
        } else if !self.kind.icon_only && self.kind.work.is_none() {
            node.show_name();
        }
        if let Some(open) = self.kind.expanded {
            node.set_state(if open { access::State::Expanded } else { access::State::Collapsed });
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ if self.kind.work.is_some() && self.kind.stop.is_none() => {}
            _ => node.add_action(Action::Default),
        }
    }
}
