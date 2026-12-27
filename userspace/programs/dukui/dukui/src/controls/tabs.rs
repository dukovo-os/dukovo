// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `tabs(value, make, [tab(label, || self.page()), ..])`: a strip of tabs
//! over the page of the one that is shown (section 12 of the design).
//!
//! Tabs are a value control like `choice`: they show the value they are
//! given and keep none of their own. `value` is a variant of an enum
//! argument ([`Choices`]) and the tabs given follow the enum's variants in
//! order; `make` gives the command that sets it, and picking a tab sends
//! that command with the tab's variant. A page that not everything has,
//! such as the versions of a file, keeps its place in that order and is
//! left out by [`Tab::only_if`]. Only the closure of the shown tab
//! is called, when the view is built, so a view never describes a page
//! nobody sees.
//!
//! The strip is one stop of Tab's, as a radio group is. The arrows move
//! among the tabs and pick the one they reach (automatic activation), Home
//! and End go to the first and the last, and Ctrl+Tab, Ctrl+Shift+Tab,
//! Ctrl+Page Down and Ctrl+Page Up pick the next and the previous tab
//! from anywhere in the tabs, the page included, going round at the ends.
//! A drag that rests on a tab picks it, so that what is dragged can be
//! dropped in another page.
//! For the screen reader the strip is a `TabList`, each tab a `Tab` with
//! its place among the others and the selected state, and the page a
//! `TabPanel` named by its tab. When the tabs misbehave, compare the nodes
//! of the accessibility tree with the tests of this module.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::badge;
use super::look::{
    Emphasis, Face, Shown, Touch, button_face, control_height, face_ink, from_start, same_act,
};
use crate::Choices;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::drag::springs;
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, UpdateCx,
};
use crate::window_tree::env::Env;

/// Room on each side of a tab's label.
const PADDING: f64 = 12.0;

/// Room between neighboring tabs, and before the first.
const GAP: f64 = 2.0;
const INDENT: f64 = 4.0;

/// How much taller the shown tab is than the others: it rises above them
/// and covers the line under the strip.
const RISE: f64 = 2.0;

/// One tab: its label, and the page it shows while it is picked.
pub struct Tab<'a, C> {
    label: Text,
    badge: Option<u32>,
    /// Whether it stands in the strip.
    offered: bool,
    page: Box<dyn FnOnce() -> Element<C> + 'a>,
}

/// Makes a tab named `label` whose page is what `page` makes. A component passes its method as `||
/// self.general()`.
pub fn tab<'a, C>(label: impl Into<Text>, page: impl FnOnce() -> Element<C> + 'a) -> Tab<'a, C> {
    Tab { label: label.into(), badge: None, offered: true, page: Box::new(page) }
}

impl<C> Tab<'_, C> {
    /// Shows a count after the label, as a mailbox's unread mail; a count
    /// of 0 shows nothing. The screen reader reads it as "3 unread".
    #[must_use]
    pub fn badge(mut self, count: u32) -> Self {
        self.badge = Some(count).filter(|count| *count > 0);
        self
    }

    /// Leaves the tab out of the strip unless `offered`: what the page is
    /// about does not have it. A tab whose page is only empty for now
    /// stays, and its page says so.
    #[must_use]
    pub fn only_if(mut self, offered: bool) -> Self {
        self.offered = offered;
        self
    }
}

/// Shows a strip of tabs over the page of the picked one. It takes one tab for each variant of `V`,
/// in the order the enum declares them. `value` is the shown one, and `make` gives the command that
/// picks one.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command, and when the tabs are not as
/// many as the variants of `V`.
#[track_caller]
pub fn tabs<'a, C, G, V>(
    value: &V,
    make: impl Fn(V) -> G,
    tabs: impl IntoIterator<Item = Tab<'a, C>>,
) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<V>,
    V: Choices,
{
    let variants = V::all();
    let tabs: Vec<Tab<'a, C>> = tabs.into_iter().collect();
    debug_assert!(
        tabs.len() == variants.len(),
        "tabs of {} variants were given {} tabs: each variant of the enum has one tab, in order",
        variants.len(),
        tabs.len()
    );
    let shown = make(value.clone());
    debug_assert!(
        shown.clone().with_value(value.clone()) == shown,
        "the `make` of the tabs for {shown:?} does more than place its argument in the command's \
         value field"
    );
    tabs_among(variants, value, make, tabs, None)
}

/// The tabs of [`tabs`], for the values `variants`: DukUI's own windows are
/// no part of what an app's messages name. `aside` stands at the end of the
/// strip, which leaves it its room.
pub(crate) fn tabs_among<'a, C, G, V>(
    variants: &[V],
    value: &V,
    make: impl Fn(V) -> G,
    tabs: Vec<Tab<'a, C>>,
    aside: Option<Element<C>>,
) -> Element<C>
where
    C: Uses<G>,
    G: Commands,
    V: Clone + PartialEq,
{
    let route = C::route();
    let shown = make(value.clone());
    let tabs = tabs.into_iter().zip(variants).enumerate();
    let tabs: Vec<_> = tabs.filter(|(_, (tab, _))| tab.offered).collect();
    let count = tabs.len();
    let gate = Act::new(Rc::new(shown), route);
    let mut strip = Vec::with_capacity(count);
    let mut page = None;
    let mut acts = Vec::with_capacity(count);
    let mut chosen = None;
    for (index, (place, (tab, variant))) in tabs.into_iter().enumerate() {
        let act = Act::new(Rc::new(make(variant.clone())), route);
        let on = variant == value;
        if on {
            chosen = Some(index);
            // Keyed by its tab, so the next tab's page keeps none of this
            // page's scroll, selection or focus.
            page = Some((tab.label.clone(), (tab.page)().key(PageOf(place))));
        }
        let item = ItemKind {
            label: tab.label,
            badge: tab.badge,
            act: act.clone(),
            gate: gate.clone(),
            on,
            index,
            count,
        };
        let item = Element::new(Kind::Widget(Rc::new(item)), Vec::new(), false);
        strip.push(if on { item } else { springs(item, &act) });
        acts.push(act);
    }
    let list = Element::new(
        Kind::Widget(Rc::new(ListKind { gate: gate.clone(), count, chosen })),
        strip,
        false,
    );
    let (name, page) = page.unzip();
    let panel =
        Element::new(Kind::Widget(Rc::new(PanelKind { name })), page.into_iter().collect(), false);
    let root = RootKind { gate, acts, chosen };
    Element::new(
        Kind::Widget(Rc::new(root)),
        [list, panel].into_iter().chain(aside).collect(),
        false,
    )
}

/// Where what stands beside the strip is among the tabs' children, after
/// the strip and the page.
const ASIDE: usize = 2;

/// The key of the page of the tab at a place among the variants, which a
/// tab that is left out does not move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PageOf(usize);

/// The tabs as a whole: a strip over a page, which also takes the keys
/// that pick a tab from anywhere inside.
#[derive(Clone)]
struct RootKind {
    /// The command made for the value that shows, whose state the tabs
    /// share.
    gate: Act,
    /// The command that picks each tab, in order.
    acts: Vec<Act>,
    chosen: Option<usize>,
}

impl ElementKind for RootKind {
    fn name(&self) -> &'static str {
        "tabs"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.gate.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.gate)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RootWidget {
            kind: self.clone(),
            shown: Shown::of(cx.env, &self.gate),
            strip: 0.0,
        })
    }
}

struct RootWidget {
    kind: RootKind,
    shown: Shown,
    /// How tall the strip is.
    strip: f64,
}

impl RootWidget {
    /// The act of the tab `by` places from the shown one, going round.
    fn beside(&self, by: isize) -> Option<&Act> {
        let count = isize::try_from(self.kind.acts.len()).ok().filter(|count| *count > 0)?;
        let at = isize::try_from(self.kind.chosen?).ok()?;
        self.kind.acts.get(usize::try_from((at + by).rem_euclid(count)).ok()?)
    }
}

impl AnyWidget for RootWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RootKind>() else { return };
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.gate);
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { 0.0 };
        let loose = Constraints {
            min: Size::new(width, 0.0),
            max: Size::new(room.max.width, room.max.height),
        };
        let aside = (cx.len() > ASIDE).then(|| cx.measure(ASIDE, room.loosen()));
        let kept = aside.map_or(0.0, |aside| aside.width);
        let strip = cx.measure(0, loose.deflate(kept, 0.0));
        cx.place(0, Point::new(0.0, 0.0), strip);
        self.strip = strip.height;
        if let Some(aside) = aside {
            // Its padding may reach over the strip's edges.
            let middle = (strip.height - aside.height) / 2.0;
            cx.place(ASIDE, Point::new(strip.width, middle), aside);
        }
        let below = (room.max.height - strip.height).max(0.0);
        let page_room =
            Constraints { min: Size::new(width, 0.0), max: Size::new(room.max.width, below) };
        let page = cx.measure(1, page_room);
        cx.place(1, Point::new(0.0, strip.height), page);
        room.fit(Size::new((strip.width + kept).max(page.width), strip.height + page.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if cx.len() > ASIDE {
            // The strip draws the line under itself, which goes on under
            // what stands beside it.
            paint_rule(cx, painter, self.strip);
        }
        cx.paint_children(painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        let held = key.modifiers();
        if key.phase() != KeyPhase::Down || !held.control || held.alt || held.logo {
            return Handled::No;
        }
        let by = match key.key() {
            Key::Named(Named::Tab) if held.shift => -1,
            Key::Named(Named::Tab | Named::PageDown) => 1,
            Key::Named(Named::PageUp) => -1,
            _ => return Handled::No,
        };
        if !self.shown.available {
            return Handled::No;
        }
        if let Some(act) = self.beside(by) {
            cx.send_edit(act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// The strip of tabs.
#[derive(Clone)]
struct ListKind {
    gate: Act,
    count: usize,
    /// The shown tab, which is drawn over the line under the strip.
    chosen: Option<usize>,
}

impl ElementKind for ListKind {
    fn name(&self) -> &'static str {
        "tab list"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ListWidget::new(self.clone(), cx.env))
    }
}

struct ListWidget {
    kind: ListKind,
    name: Text,
    shown: Shown,
}

impl ListWidget {
    fn new(kind: ListKind, env: &Env) -> ListWidget {
        let mut widget = ListWidget {
            kind,
            name: Text::verbatim(""),
            shown: Shown { available: true, reason: None },
        };
        widget.read(env);
        widget
    }

    /// The strip is named by the command's `.title`, which reads without
    /// the value beside it, or else by its label.
    fn read(&mut self, env: &Env) {
        let command = &*self.kind.gate.command;
        self.name = env
            .command_attribute(command, "title")
            .map_or_else(|| label_message(command), Text::from);
        self.shown = Shown::of(env, &self.kind.gate);
    }
}

impl AnyWidget for ListWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ListKind>() else { return };
        let (name, available, reason) =
            (self.name.clone(), self.shown.available, self.shown.reason.clone());
        self.kind = kind.clone();
        self.read(cx.env);
        if name != self.name || available != self.shown.available || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size()) + 1.0;
        let wanted =
            |width: f64| Constraints { min: Size::new(0.0, 0.0), max: Size::new(width, height) };
        let natural: Vec<f64> =
            (0..cx.len()).map(|index| cx.measure(index, wanted(f64::INFINITY)).width).collect();
        // Tabs that do not all fit share the room: the longest labels are
        // cut with an ellipsis first, so every tab stays within reach.
        let gaps = GAP * natural.len().saturating_sub(1) as f64;
        let free = room.max.width - 2.0 * INDENT - gaps;
        let cap = if free.is_finite() { widest_that_fits(&natural, free) } else { f64::INFINITY };
        let mut across = INDENT;
        for index in 0..cx.len() {
            let size = cx.measure(index, wanted(cap));
            let top = (height - 1.0 - size.height).max(0.0);
            cx.place(index, Point::new(across, top), size);
            across += size.width + GAP;
        }
        let width = if room.max.width.is_finite() { room.max.width } else { across };
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        paint_rule(cx, painter, cx.bounds().height());
        // The shown tab is drawn last, over the line under it.
        let raised = self.kind.chosen;
        (0..cx.len())
            .filter(|index| Some(*index) != raised)
            .for_each(|index| cx.paint_child(index, painter));
        if let Some(index) = raised {
            cx.paint_child(index, painter);
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Chooser } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        let held = key.modifiers();
        if key.phase() != KeyPhase::Down || held.alt || held.logo {
            return Handled::No;
        }
        let last = self.kind.count.saturating_sub(1);
        let target = match (key.key(), held.control, held.shift) {
            (Key::Named(Named::Home), false, false) => 0,
            (Key::Named(Named::End), false, false) => last,
            // The tab keys from the strip move the focus with the tab they
            // pick, as the arrows do; from the page the tabs take them.
            (Key::Named(Named::Tab), true, true) | (Key::Named(Named::PageUp), true, false) => {
                let Some(at) = self.kind.chosen else { return Handled::No };
                at.checked_sub(1).unwrap_or(last)
            }
            (Key::Named(Named::Tab | Named::PageDown), true, false) => {
                let Some(at) = self.kind.chosen else { return Handled::No };
                if at >= last { 0 } else { at + 1 }
            }
            _ => return Handled::No,
        };
        cx.focus_child(target);
        cx.activate_child(target);
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TabList);
        node.set_name(self.name.clone());
        if let Some(reason) = &self.shown.reason
            && !self.shown.available
        {
            node.set_disabled(reason.clone());
        }
    }
}

/// One tab of the strip.
#[derive(Clone)]
struct ItemKind {
    label: Text,
    /// The count after the label, which is never 0.
    badge: Option<u32>,
    /// The command that picks the tab.
    act: Act,
    /// The command of the whole strip, whose state the tab shares.
    gate: Act,
    on: bool,
    /// Its place among `count` tabs, from 0.
    index: usize,
    count: usize,
}

impl ElementKind for ItemKind {
    fn name(&self) -> &'static str {
        "tab"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ItemWidget::new(self.clone(), cx.env))
    }
}

struct ItemWidget {
    kind: ItemKind,
    words: String,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
    badge: Option<Arc<Laid>>,
}

impl ItemWidget {
    fn new(kind: ItemKind, env: &Env) -> ItemWidget {
        let mut widget = ItemWidget {
            kind,
            words: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
            badge: None,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.words = env.text(&self.kind.label);
        self.shown = Shown::of(env, &self.kind.gate);
    }

    /// Draws the tab's face in `bounds`: rounded at the top, with its
    /// bottom edge below the box, which the clip cuts off, so that no
    /// border runs along it.
    fn paint_face(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let radius = cx.token_size("corner.button");
        let tall =
            Rect::new(bounds.origin, Size::new(bounds.width(), bounds.height() + radius + 2.0));
        painter.clip(&bounds, |painter| {
            if self.kind.on {
                painter.fill(&RoundedRect::new(tall, radius), cx.color(Token::Background));
                let line = 1.0 + f64::from(cx.high_contrast());
                painter.stroke(
                    &RoundedRect::new(tall.inset(line / 2.0), radius),
                    cx.color(Token::Control),
                    &StrokeStyle::new(line),
                );
                if cx.high_contrast() {
                    let bar = Rect::new(bounds.origin, Size::new(bounds.width(), 3.0));
                    painter.fill(&bar, cx.color(Token::Accent));
                }
            } else {
                button_face(cx, painter, tall, self.touch.face(), Emphasis::Plain);
            }
        });
    }
}

impl AnyWidget for ItemWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ItemKind>() else { return };
        let (words, on, badge, index, count) =
            (self.words.clone(), self.kind.on, self.kind.badge, self.kind.index, self.kind.count);
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        let acted = !same_act(&kind.act, &self.kind.act);
        self.kind = kind.clone();
        self.read(cx.env);
        if words != self.words || on != kind.on || badge != kind.badge {
            cx.relayout();
            cx.accessibility_changed();
        } else if available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if reason != self.shown.reason || acted || index != kind.index || count != kind.count
        {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = room.max.height;
        let badge = self.kind.badge.map(|count| badge::lay_out(cx, count));
        let beside = badge.as_ref().map_or(0.0, |laid| badge::GAP + badge::width(laid));
        let available =
            room.max.width.is_finite().then(|| (room.max.width - 2.0 * PADDING - beside).max(0.0));
        let laid = cx.line(&self.words, &TextStyle::body(), available);
        let width = laid.size().width + 2.0 * PADDING + beside;
        self.text = Some(laid);
        self.badge = badge;
        // The shown tab rises above the others.
        let own = if self.kind.on { height } else { height - RISE - 1.0 };
        room.fit(Size::new(width, own.max(0.0)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            self.paint_face(cx, painter, bounds);
            let Some(laid) = &self.text else { return };
            let direction = cx.direction();
            let x = from_start(bounds, direction, PADDING, laid.size().width);
            let top = bounds.top() + ((bounds.height() - laid.size().height) / 2.0).round();
            let face = if self.kind.on { Face::Rest } else { self.touch.face() };
            let ink = face_ink(cx, face, self.shown.available);
            laid.paint(painter, Point::new(x, top), ink, Antialias::Gray);
            if let Some(count) = &self.badge {
                let start = PADDING + laid.size().width + badge::GAP;
                let left = from_start(bounds, direction, start, badge::width(count));
                badge::paint(cx, painter, count, left, bounds);
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn selected(&self) -> bool {
        self.kind.on
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available && !self.kind.on {
            cx.send_edit(self.kind.act.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Tab);
        node.set_name(self.kind.label.clone());
        node.set_position(self.kind.index + 1, self.kind.count);
        if self.kind.on {
            node.set_state(State::Selected);
        }
        if let Some(count) = self.kind.badge {
            node.set_description(badge::spoken(count, None));
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// The page of the shown tab.
#[derive(Clone)]
struct PanelKind {
    /// The shown tab's label, which names the page.
    name: Option<Text>,
}

impl ElementKind for PanelKind {
    fn name(&self) -> &'static str {
        "tab panel"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PanelWidget { kind: self.clone() })
    }
}

struct PanelWidget {
    kind: PanelKind,
}

impl AnyWidget for PanelWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PanelKind>() else { return };
        if kind.name != self.kind.name {
            self.kind = kind.clone();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.fit(Size::default());
        }
        let page = cx.measure(0, room.loosen());
        cx.place(0, Point::new(0.0, 0.0), page);
        room.fit(page)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::TabPanel);
        if let Some(name) = &self.kind.name {
            node.set_name(name.clone());
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod drag_tests;

#[cfg(all(test, feature = "testing"))]
mod golden;

/// The widest a tab may be so that the tabs, whose own widths are
/// Paints the line under the strip, which is `height` tall from the top of
/// the widget's bounds.
fn paint_rule(cx: &PaintCx<'_>, painter: &mut Painter<'_>, height: f64) {
    let bounds = cx.bounds();
    let line = 1.0 + f64::from(cx.high_contrast());
    let rule = Rect::new(
        Point::new(bounds.left(), bounds.top() + height - line),
        Size::new(bounds.width(), line),
    );
    painter.fill(&rule, cx.color(Token::Control));
}

/// `natural`, fit in `free`: the longest are cut to it, the others keep
/// their length. Infinite when they fit as they are.
fn widest_that_fits(natural: &[f64], free: f64) -> f64 {
    if natural.iter().sum::<f64>() <= free {
        return f64::INFINITY;
    }
    let mut sorted = natural.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut left = free.max(0.0);
    for (done, width) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - done) as f64;
        if *width > share {
            return share;
        }
        left -= width;
    }
    f64::INFINITY
}
