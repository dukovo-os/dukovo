// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The combo box: a box that shows the chosen choice and opens the list of
//! the others over the window.
//!
//! The box keeps the focus while its list is open, as the palette's field
//! does: Up, Down, Home, End, Page Up and Page Down move the light along
//! the rows, Enter or a press picks the lit one, Escape and a press
//! outside close the list, and typing finds the first choice that starts
//! with what was typed, or else holds it. The list is the window's layer
//! (`host::popup`), which asks the box for it (`AnyWidget::surface`) and sends
//! it what the person does there. The box sends the pick's command the
//! way a radio button does, and shows what the state holds afterwards.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::super::look::{Face, Shown, Touch, control_height, from_start, same_act, two_stops};
use super::group::{joined_face, paint_divider};
use super::list::{ROWS, Row, list};
use super::{Pick, same_picks};
use crate::access::{self, Action, Role, State};
use crate::command::label_message;
use crate::element::{Act, ElementKind};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// How wide the cell with the arrow is, and the room around the words.
const ARROW: f64 = 20.0;
const ACROSS: f64 = 8.0;

/// How many of the longest choices are measured for the box's width.
const MEASURED: usize = 8;

/// How long a pause ends what the person typed to find a choice.
const TYPING: Duration = Duration::from_secs(1);

/// A combo box, as its element says.
#[derive(Clone)]
pub(super) struct ComboKind {
    /// The command made for the value that shows, which names the box and
    /// which the window says whether it can run.
    pub(super) shown: Act,
    pub(super) picks: Rc<[Pick]>,
    /// The place in `picks` of the value that shows.
    pub(super) chosen: Option<usize>,
}

impl ElementKind for ComboKind {
    fn name(&self) -> &'static str {
        "combo box"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn values(&self) -> Vec<(Act, Text)> {
        self.picks.iter().map(|pick| (pick.act.clone(), pick.label.clone())).collect()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ComboWidget::new(self.clone(), cx.env))
    }
}

/// What an open list is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Light {
    /// The choice the keys are on.
    at: usize,
    /// The first choice that shows in the list.
    top: usize,
    /// What the person typed to find a choice, and when the last letter
    /// came.
    typed: String,
    last_typed: Duration,
}

struct ComboWidget {
    kind: ComboKind,
    name: Text,
    /// Each choice's words as the person reads them now.
    words: Vec<String>,
    /// What the list says when it holds no choice.
    nothing: String,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    open: Option<Light>,
    /// Changes whenever the list does, for the window to show it again.
    version: u64,
    /// How wide the box is, which the list is at least.
    across: f64,
    /// Whether the box reads right to left, which the list opens from.
    rtl: bool,
}

impl ComboWidget {
    fn new(kind: ComboKind, env: &Env) -> ComboWidget {
        let mut widget = ComboWidget {
            kind,
            name: Text::verbatim(""),
            words: Vec::new(),
            nothing: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            open: None,
            version: 0,
            across: 0.0,
            rtl: false,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        let command = &*self.kind.shown.command;
        self.name = env
            .command_attribute(command, "title")
            .map_or_else(|| label_message(command), Text::from);
        self.words = self.kind.picks.iter().map(|pick| env.text(&pick.label)).collect();
        self.nothing = env.text(&Text::message("dukui-choice-none"));
        self.shown = Shown::of(env, &self.kind.shown);
    }

    fn open_list(&mut self) {
        let at = self.kind.chosen.unwrap_or(0);
        self.open = Some(Light { at, ..Light::default() });
        self.scroll_to(at);
        self.version += 1;
    }

    fn close_list(&mut self) {
        self.open = None;
        self.version += 1;
    }

    /// Puts the light on choice `at`, or the nearest there is, and scrolls
    /// the list to show it.
    fn light(&mut self, at: usize) {
        let at = at.min(self.words.len().saturating_sub(1));
        if self.open.as_ref().is_some_and(|light| light.at == at) {
            return;
        }
        if let Some(light) = &mut self.open {
            light.at = at;
        }
        self.scroll_to(at);
        self.version += 1;
    }

    /// Scrolls the list the least that shows choice `at`.
    fn scroll_to(&mut self, at: usize) {
        let Some(light) = &mut self.open else { return };
        if at < light.top {
            light.top = at;
        } else if at >= light.top + ROWS {
            light.top = at + 1 - ROWS;
        }
    }

    /// Scrolls the list by `rows` without moving the light.
    fn scroll_by(&mut self, rows: isize) {
        let last_top = self.words.len().saturating_sub(ROWS);
        let Some(light) = &mut self.open else { return };
        let top = light.top.saturating_add_signed(rows).min(last_top);
        if top != light.top {
            light.top = top;
            self.version += 1;
        }
    }

    /// Picks choice `at`: its command is sent unless it is the one that
    /// shows, and the list closes.
    fn pick(&mut self, cx: &mut EventCx<'_>, at: usize) {
        if self.kind.chosen != Some(at)
            && self.shown.available
            && let Some(pick) = self.kind.picks.get(at)
        {
            cx.send_edit(pick.act.clone());
        }
        self.close_list();
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Moves the light to the first choice that starts with what was typed
    /// with `more`, or else holds it, as a search box matches.
    fn find(&mut self, more: &str, now: Duration) {
        let Some(light) = &mut self.open else { return };
        if now.saturating_sub(light.last_typed) > TYPING {
            light.typed.clear();
        }
        light.typed.push_str(more);
        light.last_typed = now;
        let language = crate::i18n::locale();
        let wanted = crate::collate::fold(&light.typed, &language);
        let folded: Vec<String> =
            self.words.iter().map(|words| crate::collate::fold(words, &language)).collect();
        let found = folded
            .iter()
            .position(|words| words.starts_with(&wanted))
            .or_else(|| folded.iter().position(|words| words.contains(&wanted)));
        if let Some(found) = found {
            self.light(found);
        }
    }

    fn key_in_list(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        if held.control || held.alt || held.logo {
            return Handled::No;
        }
        let at = self.open.as_ref().map_or(0, |light| light.at);
        let last = self.words.len().saturating_sub(1);
        let handled = self.move_in_list(cx, key, at, last);
        // The focus stays on the box, so the reader follows the light only
        // when it is told where the light went.
        if let Some(light) = &self.open
            && light.at != at
            && let Some(words) = self.words.get(light.at)
        {
            cx.announce(Text::data(words));
        }
        handled
    }

    fn move_in_list(
        &mut self,
        cx: &mut EventCx<'_>,
        key: &KeyEvent,
        at: usize,
        last: usize,
    ) -> Handled {
        match key.key() {
            Key::Named(Named::Escape) => {
                self.close_list();
                cx.repaint();
                cx.accessibility_changed();
            }
            Key::Named(Named::Tab) => {
                self.close_list();
                cx.repaint();
                cx.accessibility_changed();
                return Handled::No;
            }
            Key::Named(Named::Enter) => self.pick(cx, at),
            Key::Named(Named::Down) => self.light((at + 1).min(last)),
            Key::Named(Named::Up) => self.light(at.saturating_sub(1)),
            Key::Named(Named::Home) => self.light(0),
            Key::Named(Named::End) => self.light(last),
            Key::Named(Named::PageDown) => self.light((at + ROWS).min(last)),
            Key::Named(Named::PageUp) => self.light(at.saturating_sub(ROWS)),
            Key::Named(Named::Backspace) => {
                let kept = self.open.as_mut().and_then(|light| {
                    light.typed.pop()?;
                    Some(std::mem::take(&mut light.typed))
                });
                if let Some(kept) = kept {
                    self.find(&kept, key.time());
                }
            }
            _ => {
                let typed = key.text().filter(|text| !text.chars().any(char::is_control));
                match typed {
                    Some(" ") if self.open.as_ref().is_some_and(|light| light.typed.is_empty()) => {
                        self.pick(cx, at);
                    }
                    Some(typed) => self.find(typed, key.time()),
                    None => return Handled::No,
                }
            }
        }
        Handled::Yes
    }

    fn lay_out_closed(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let style = TextStyle::body();
        let height = control_height(cx.inherited.tokens, cx.control_size());
        // The widest is among those with the most characters: a list of
        // hundreds is not laid out whole for the box that shows one.
        let mut longest: Vec<&String> = self.words.iter().collect();
        longest.sort_by_key(|words| std::cmp::Reverse(words.chars().count()));
        longest.truncate(MEASURED);
        let widths = longest.into_iter().map(|words| cx.line(words, &style, None).size().width);
        let natural = widths.fold(0.0, f64::max);
        let least = cx.token_size("control-size.button-width");
        let width = (natural + 2.0 * ACROSS + ARROW).max(least);
        let size = room.fit(Size::new(width, height));
        self.across = size.width;
        let inside = (size.width - 2.0 * ACROSS - ARROW).max(0.0);
        self.text = self
            .kind
            .chosen
            .and_then(|chosen| self.words.get(chosen))
            .map(|words| cx.line(words, &style, Some(inside)));
        size
    }

    fn rows(&self, light: &Light) -> Vec<Row> {
        if self.words.is_empty() {
            let words = self.nothing.clone();
            let (lit, held) = (false, false);
            return vec![Row { words, icon: None, lit, held, place: None, key: None }];
        }
        (light.top..self.words.len().min(light.top + ROWS))
            .map(|at| Row {
                words: self.words[at].clone(),
                icon: None,
                lit: at == light.at,
                held: self.kind.chosen == Some(at),
                place: Some((at + 1, self.words.len())),
                key: None,
            })
            .collect()
    }

    /// What the list says of how many choices it holds.
    fn how_many(&self) -> Text {
        Text::message("dukui-choice-count").arg("count", self.words.len())
    }
}

impl AnyWidget for ComboWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ComboKind>() else { return };
        let (words, name, available, reason) = (
            self.words.clone(),
            self.name.clone(),
            self.shown.available,
            self.shown.reason.clone(),
        );
        let chosen = self.kind.chosen;
        let changed = !same_act(&kind.shown, &self.kind.shown)
            || !same_picks(&kind.picks, &self.kind.picks)
            || kind.chosen != chosen;
        self.kind = kind.clone();
        self.read(cx.env);
        if self.open.is_some() && changed {
            // The list the person has open follows what the view holds.
            let last = self.words.len().saturating_sub(1);
            if let Some(light) = &mut self.open {
                light.at = light.at.min(last);
                light.top = light.top.min(self.words.len().saturating_sub(ROWS));
            }
            self.version += 1;
        }
        // The words in the box are laid out with it, so another choice is
        // laid out anew also where the list stays as it is.
        if words != self.words || kind.chosen != chosen {
            cx.relayout();
        } else if changed || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if name != self.name || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.lay_out_closed(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let is_open = self.open.is_some();
        paint_drop_box(cx, painter, is_open, self.touch, self.shown.available, |painter| {
            let Some(laid) = &self.text else { return };
            let x = from_start(bounds, cx.direction(), ACROSS, laid.size().width);
            let y = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            let ink = if self.shown.available { Token::Text } else { Token::Muted };
            laid.paint(painter, Point::new(x, y), cx.color(ink), Antialias::Gray);
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let light = self.open.as_ref()?;
        let rows = self.rows(light);
        // The list hangs from the edge the box starts at.
        let (anchor_edge, gravity) = if self.rtl {
            (Edge::BottomRight, Edge::BottomLeft)
        } else {
            (Edge::BottomLeft, Edge::BottomRight)
        };
        Some(Surface {
            content: list(self.name.clone(), self.how_many(), rows, self.across),
            version: self.version,
            kind: SurfaceKind::Popup {
                anchor: None,
                anchor_edge,
                gravity,
                offset: (0.0, 0.0),
                grab: true,
                pointer: true,
            },
        })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        self.rtl = cx.direction() == Direction::RightToLeft;
        match event {
            Event::Popup(PopupEvent::Hover(row)) => {
                if let Some(top) = self.open.as_ref().map(|light| light.top) {
                    self.light(top + row);
                }
                Handled::Yes
            }
            Event::Popup(PopupEvent::Pick(row)) => {
                if let Some(top) = self.open.as_ref().map(|light| light.top) {
                    self.pick(cx, top + row);
                }
                Handled::Yes
            }
            Event::Popup(PopupEvent::Scroll(rows)) => {
                self.scroll_by(*rows);
                Handled::Yes
            }
            Event::Popup(PopupEvent::Dismiss) => {
                self.close_list();
                cx.repaint();
                cx.accessibility_changed();
                Handled::Yes
            }
            Event::Key(key) if self.open.is_some() => match key.phase() {
                KeyPhase::Down | KeyPhase::Repeat => self.key_in_list(cx, key),
                _ => Handled::Yes,
            },
            Event::Key(key)
                if self.shown.available
                    && key.phase() == KeyPhase::Down
                    && matches!(key.key(), Key::Named(Named::Down | Named::Up)) =>
            {
                self.open_list();
                cx.repaint();
                cx.accessibility_changed();
                Handled::Yes
            }
            _ => {
                let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
                if touched.changed {
                    cx.repaint();
                }
                if touched.activated && self.shown.available {
                    if self.open.is_some() {
                        self.close_list();
                    } else {
                        self.open_list();
                    }
                    cx.repaint();
                    cx.accessibility_changed();
                }
                Handled::Yes
            }
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::ComboBox);
        node.set_name(self.name.clone());
        if let Some(words) = self.kind.chosen.and_then(|chosen| self.words.get(chosen)) {
            node.set_value_text(Text::data(words));
        }
        node.set_state(if self.open.is_some() { State::Expanded } else { State::Collapsed });
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// Draws the box of a control that opens a list over the window: its ground,
/// the arrow in a cell at its end, what `words` draws, and its edge. The
/// box looks pressed while its list is open.
pub(crate) fn paint_drop_box(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    is_open: bool,
    touch: Touch,
    is_available: bool,
    words: impl FnOnce(&mut Painter<'_>),
) {
    let bounds = cx.bounds();
    let dim = if is_available { 1.0 } else { 0.6 };
    painter.opacity(dim, |painter| {
        let radius = cx.token_size("corner.field");
        let outline = RoundedRect::new(bounds, radius);
        let direction = cx.direction();
        let (top, bottom) = (cx.color(Token::Sunken), cx.color(Token::Background));
        painter.fill(&outline, two_stops(&bounds, top, bottom));
        let width = ARROW.min(bounds.width());
        let start = from_start(bounds, direction, bounds.width() - width, width);
        let cell = Rect::new(Point::new(start, bounds.top()), Size::new(width, bounds.height()));
        let at_end = direction == Direction::LeftToRight;
        let face = if is_open { Face::Pressed } else { touch.face() };
        painter.clip(&outline, |painter| {
            joined_face(cx, painter, cell, face, at_end, !at_end);
            if !at_end {
                paint_divider(cx, painter, cell, face, true);
            }
        });
        paint_arrow(cx, painter, cell, is_available && touch.hovered);
        let held = is_open || (touch.pressed && touch.hovered);
        let border = match (held, touch.hovered && is_available) {
            (true, _) => "button.pressed.border",
            (false, true) => "button.hover.border",
            (false, false) => "field.border",
        };
        let edge = RoundedRect::new(bounds.inset(0.5), radius);
        painter.stroke(&edge, cx.color_named(border), &StrokeStyle::new(1.0));
        words(painter);
    });
}

/// The arrow that says the box opens: a small triangle in the middle of
/// its cell, in the text's color while the pointer is over it.
pub(crate) fn paint_arrow(cx: &PaintCx<'_>, painter: &mut Painter<'_>, cell: Rect, hot: bool) {
    let center = cell.center();
    let mut arrow = Path::new();
    arrow.move_to(Point::new(center.x - 3.5, center.y - 1.5));
    arrow.line_to(Point::new(center.x + 3.5, center.y - 1.5));
    arrow.line_to(Point::new(center.x, center.y + 2.5));
    arrow.close();
    let ink = if hot || cx.high_contrast() { Token::Text } else { Token::Muted };
    painter.fill(&arrow, cx.color(ink));
}
