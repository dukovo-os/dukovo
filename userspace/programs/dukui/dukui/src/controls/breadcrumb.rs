// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `breadcrumb(&self.path, make)`: the places a person went through to
//! the one they are in, as links with a separator after each (section 12
//! of the design; Files' address bar).
//!
//! Like `pages`, the breadcrumb shows the path it is given and keeps none
//! of its own: choosing a place sends the command `make` gives for the
//! path up to it. The last place is the current one and is not a link.
//! When the path does not fit its room, its middle folds into a button
//! that shows "…" and opens a menu of the places it holds, as many of the
//! last places staying beside the first as fit; they come back as the
//! room grows. When even the first place, the fold and the current place
//! do not fit, the first place gives way before the current one.
//! A path longer than the breadcrumb holds loses its earliest places.
//!
//! For the screen reader the breadcrumb is a `Navigation` landmark of
//! `Link`s and one label for the current place, with the fold, "Earlier
//! places", after the first place, where it shows. Each link is a stop of
//! Tab's, and Enter or Space follows it; the focus then moves to the
//! link before the place followed. When places fold wrongly, read `fit`,
//! which decides how many stay.
//!
//! `address_bar(icon, &self.path, make)` is the same in a field, for the
//! head of a window: the icon of what shows in front, an arrow between two
//! places, and their names as plain words that light up under the pointer
//! (`address`).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{Shown, Touch, at_start, control_height, from_start, paint_icon, same_act};
use super::menu::{Check, MenuArg, MenuSource, Spec, fold_menu_button};
use crate::access::{self, Action, Role};
use crate::arg::Choices;
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// Room on each side of a place's name.
const PADDING: f64 = 4.0;

/// The width of the separator after a place.
const SEPARATOR: f64 = 12.0;

/// The child that is the fold's button.
const FOLD: usize = 1;

/// The least the first place gives way to before the current place does:
/// room for its padding, its separator and an ellipsis.
const LEAST_FIRST: f64 = 2.0 * PADDING + SEPARATOR + 12.0;

/// How many places a path holds: a person's folders are a handful deep,
/// and the limit keeps a path from the outside from allocating without
/// end.
const MOST_PLACES: usize = 256;

/// Gives each place of a path the name that a breadcrumb shows.
pub trait Crumb: Clone {
    /// What the place reads as.
    fn name(&self) -> Text;
}

impl Crumb for String {
    fn name(&self) -> Text {
        Text::data(self)
    }
}

impl<T: Choices> Crumb for T {
    fn name(&self) -> Text {
        self.label()
    }
}

/// Shows the places of `path` as links, the last one being the current place. Choosing one sends
/// the command `make` gives for the path up to it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn breadcrumb<C, G, P>(path: &[P], make: impl Fn(Vec<P>) -> G) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<Vec<P>>,
    P: Crumb,
{
    bar(None, path, make)
}

/// Shows where the person is as the head of a window has it, between Back and Forward and the search:
/// a field with the icon `icon`, and the places of `path` with an arrow between two. It is a
/// [`breadcrumb`] in all it does.
///
/// ```
/// use dukui::SetsValue;
/// use dukui::prelude::*;
///
/// fn head<C>(
///     (back, forward): (C, C),
///     path: &[String],
///     go: fn(Vec<String>) -> C,
///     search: Element<C>,
/// ) -> Element<C>
/// where
///     C: Commands + SetsValue<Vec<String>>,
/// {
///     row![
///         button(back).ball(),
///         button(forward).ball(),
///         address_bar("help-browser", path, go).width(Length::Fill),
///         search,
///     ]
///     .spacing(Space::Related)
///     .align(Align::Center)
///     .extend_glass()
/// }
/// ```
///
/// # Panics
///
/// As [`breadcrumb`].
#[track_caller]
pub fn address_bar<C, G, P>(
    icon: &'static str,
    path: &[P],
    make: impl Fn(Vec<P>) -> G,
) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<Vec<P>>,
    P: Crumb,
{
    bar(Some(icon), path, make)
}

/// The places of `path`, in a field that begins with an icon where there is
/// one.
#[track_caller]
fn bar<C, G, P>(icon: Option<&'static str>, path: &[P], make: impl Fn(Vec<P>) -> G) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<Vec<P>>,
    P: Crumb,
{
    let route = C::route();
    let shown = make(path.to_vec());
    debug_assert!(
        shown.clone().with_value(path.to_vec()) == shown,
        "the `make` of the breadcrumb for {shown:?} does more than place its argument in the \
         command's value field"
    );
    let start = path.len().saturating_sub(MOST_PLACES);
    let count = path.len() - start;
    let mut places: Vec<Element<C>> = Vec::with_capacity(count);
    let mut specs = Vec::with_capacity(count);
    for (at, place) in path.iter().enumerate().skip(start) {
        let last = at + 1 == path.len();
        let act = (!last).then(|| Act::new(Rc::new(make(path[..=at].to_vec())), route));
        if let Some(act) = &act {
            specs.push(Spec::Command {
                act: act.clone(),
                label: Some(place.name()),
                check: Check::None,
                beside: None,
                state: None,
                own: Rc::default(),
            });
        }
        let kind = PlaceKind { name: place.name(), act, last, in_field: icon.is_some() };
        // A link that becomes the current place is another element, so
        // the focus it held goes to the link before it rather than staying
        // on a label.
        let place = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false);
        places.push(place.key((at, last)));
    }
    let fold = Rc::new(Fold { specs, hidden: RefCell::default() });
    let source: Rc<dyn MenuSource> = Rc::new(FoldSource { fold: Rc::clone(&fold) });
    let button = fold_menu_button::<C>(
        Text::message("dukui-breadcrumb-folded"),
        MenuArg::from_source(source),
    );
    // The fold is the second child, where it shows, so Tab and the screen
    // reader meet it between the first place and the ones after it.
    let mut places = places.into_iter();
    let children: Vec<Element<C>> =
        places.next().into_iter().chain([button.into_element()]).chain(places).collect();
    Element::new(Kind::Widget(Rc::new(BarKind { fold, icon })), children, false)
}

/// The child that shows the place at `at` of a path, after the fold that
/// is the second child.
fn child_of(at: usize) -> usize {
    if at == 0 { 0 } else { at + 1 }
}

/// The places of the path that can be chosen, as menu entries, and the
/// range of them the last layout folded.
struct Fold {
    specs: Vec<Spec>,
    hidden: RefCell<std::ops::Range<usize>>,
}

/// The folded menu's source: the places the layout folded.
struct FoldSource {
    fold: Rc<Fold>,
}

impl MenuSource for FoldSource {
    fn owner_type(&self) -> &'static str {
        "breadcrumb"
    }

    fn build(&self, _owner: &dyn Any) -> Option<Vec<Spec>> {
        let range = self.fold.hidden.borrow().clone();
        Some(self.fold.specs.get(range)?.to_vec())
    }
}

#[derive(Clone)]
struct BarKind {
    fold: Rc<Fold>,
    /// The icon in front of a field; none for places on the bare ground.
    icon: Option<&'static str>,
}

impl ElementKind for BarKind {
    fn name(&self) -> &'static str {
        "breadcrumb"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BarWidget { kind: self.clone(), placed: Vec::new(), after_fold: None })
    }
}

struct BarWidget {
    kind: BarKind,
    /// The children the last layout placed, in order.
    placed: Vec<usize>,
    /// Where the separator after the fold goes, when it shows.
    after_fold: Option<Rect>,
}

/// The width of what stands between two places, in a field or not.
fn separator(in_field: bool) -> f64 {
    if in_field { address::ARROW } else { SEPARATOR }
}

/// How many places fold, from the second on, so that the first, the
/// button and the last places fit in `room`, whose places are `widths`
/// wide, and the button `button`. The last place stays whatever the room.
fn fit(widths: &[f64], button: f64, room: f64) -> usize {
    let count = widths.len();
    if widths.iter().sum::<f64>() <= room || count < 3 {
        return 0;
    }
    // Places fold from the second one on, until the first, the button and
    // the tail that remains fit.
    for folded in 1..count - 1 {
        let tail: f64 = widths[1 + folded..].iter().sum();
        if widths[0] + button + tail <= room {
            return folded;
        }
    }
    count - 2
}

impl AnyWidget for BarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<BarKind>() else { return };
        self.kind = kind.clone();
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let count = cx.len() - 1;
        let row = cx.token_size("control-size.row");
        let in_field = self.kind.icon.is_some();
        // In a field, the places stand between its ends and in its middle.
        let (height, high, before, after) = if in_field {
            let height = control_height(cx.inherited.tokens, cx.control_size());
            (height, row + address::TALLER, address::BEFORE, address::EDGE)
        } else {
            (row, row, 0.0, 0.0)
        };
        let top = ((height - high) / 2.0).floor();
        let separator = separator(in_field);
        self.placed.clear();
        self.after_fold = None;
        if count == 0 {
            return room.fit(Size::new(before + after, height));
        }
        let loose = Constraints::loose(Size::new(f64::INFINITY, high));
        let widths: Vec<f64> = (0..count).map(|at| cx.measure(child_of(at), loose).width).collect();
        let button = cx.measure(FOLD, loose);
        let wide = if room.max.width.is_finite() {
            (room.max.width - before - after).max(0.0)
        } else {
            f64::INFINITY
        };
        let folded = fit(&widths, button.width + separator, wide);
        // In a field the icon stands for the first place, which goes into the
        // menu too before its name is cut.
        let beside_fold = button.width + separator + widths[count - 1];
        let keeps_first = !in_field || widths[0] + beside_fold <= wide;
        let hidden = if folded == 0 { 0..0 } else { usize::from(keeps_first)..1 + folded };
        let mut across = 0.0;
        let shown: Vec<usize> = (0..count).filter(|at| !hidden.contains(at)).collect();
        *self.kind.fold.hidden.borrow_mut() = hidden;
        let last = shown.last().copied();
        for at in shown {
            if folded > 0 && at > folded && self.after_fold.is_none() {
                let above = (height - button.height) / 2.0;
                cx.place(FOLD, Point::new(before + across, above), button);
                across += button.width;
                self.placed.push(FOLD);
                self.after_fold =
                    Some(Rect::new(Point::new(before + across, 0.0), Size::new(separator, height)));
                across += separator;
            }
            let limit = if Some(at) == last {
                (wide - across).max(0.0)
            } else if at == 0 && folded > 0 {
                // The first place gives way before the current one, which
                // keeps the width it needs while the room has it.
                (wide - beside_fold).max(LEAST_FIRST.min(widths[0]))
            } else {
                f64::INFINITY
            };
            let size = cx.measure(child_of(at), Constraints::loose(Size::new(limit, high)));
            cx.place(child_of(at), Point::new(before + across, top), size);
            across += size.width;
            self.placed.push(child_of(at));
        }
        // A field takes the room it is given.
        let width = if in_field && wide.is_finite() { wide } else { wide.min(across) };
        room.fit(Size::new(before + width + after, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if let Some(icon) = self.kind.icon {
            let bounds = cx.bounds();
            address::ground(cx, painter, bounds);
            let place = at_start(bounds, cx.direction(), address::EDGE, address::ICON);
            paint_icon(cx, painter, icon, place);
            address::arrow(cx, painter, bounds, address::EDGE + address::ICON);
        }
        for at in &self.placed {
            cx.paint_child(*at, painter);
        }
        if let Some(after) = self.after_fold {
            let bounds = cx.bounds();
            let x = match cx.direction() {
                Direction::LeftToRight => bounds.left() + after.left(),
                Direction::RightToLeft => bounds.right() - after.right(),
            };
            let place = Rect::new(Point::new(x, bounds.top()), after.size);
            if self.kind.icon.is_some() {
                address::arrow(cx, painter, place, 0.0);
            } else {
                paint_separator(painter, place, cx.direction(), 0.0, cx.color(Token::Muted));
            }
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Navigation);
        node.set_name(Text::message("dukui-breadcrumb"));
    }
}

/// One place of the path, with the separator after it unless it is the
/// last.
#[derive(Clone)]
struct PlaceKind {
    name: Text,
    /// What choosing it sends; none for the current place.
    act: Option<Act>,
    last: bool,
    /// It is in the field of an address bar.
    in_field: bool,
}

impl ElementKind for PlaceKind {
    fn name(&self) -> &'static str {
        "breadcrumb_place"
    }

    fn command(&self) -> Option<&Act> {
        self.act.as_ref()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PlaceWidget::new(self.clone(), cx.env))
    }
}

struct PlaceWidget {
    kind: PlaceKind,
    words: String,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
}

impl PlaceWidget {
    fn new(kind: PlaceKind, env: &Env) -> PlaceWidget {
        let mut widget = PlaceWidget {
            kind,
            words: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            text: None,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.words = env.text(&self.kind.name);
        if let Some(act) = &self.kind.act {
            self.shown = Shown::of(env, act);
        }
    }

    fn is_link(&self) -> bool {
        self.kind.act.is_some()
    }
}

impl AnyWidget for PlaceWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<PlaceKind>() else { return };
        let (words, available, last) = (self.words.clone(), self.shown.available, self.kind.last);
        let acted = match (&kind.act, &self.kind.act) {
            (Some(new), Some(old)) => !same_act(new, old),
            (None, None) => false,
            _ => true,
        };
        self.kind = kind.clone();
        self.read(cx.env);
        if words != self.words || last != self.kind.last {
            cx.relayout();
            cx.accessibility_changed();
        } else if available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if acted {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let taller = if self.kind.in_field { address::TALLER } else { 0.0 };
        let height = cx.token_size("control-size.row") + taller;
        let after = if self.kind.last { 0.0 } else { separator(self.kind.in_field) };
        let available =
            room.max.width.is_finite().then(|| (room.max.width - 2.0 * PADDING - after).max(0.0));
        let laid = cx.line(&self.words, &TextStyle::body(), available);
        let width = laid.size().width + 2.0 * PADDING + after;
        self.text = Some(laid);
        room.fit(Size::new(width, height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            let lit = self.touch.hovered && self.shown.available;
            let in_field = self.kind.in_field;
            let ink = match (self.is_link() && !in_field, lit) {
                (false, _) => Token::Text,
                (true, true) => Token::LinkHover,
                (true, false) => Token::Link,
            };
            let color = cx.color(ink);
            let Some(laid) = &self.text else { return };
            let size = laid.size();
            let x = from_start(bounds, direction, PADDING, size.width);
            if in_field && self.is_link() && lit {
                let wide = 2.0 * PADDING + size.width;
                let left = from_start(bounds, direction, 0.0, wide);
                let plate =
                    Rect::new(Point::new(left, bounds.top()), Size::new(wide, bounds.height()));
                address::plate(cx, painter, plate, self.touch.pressed);
            }
            let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
            laid.paint(painter, Point::new(x, top), color, Antialias::Gray);
            if self.is_link() && lit && !in_field {
                let line =
                    Rect::new(Point::new(x, top + size.height - 1.0), Size::new(size.width, 1.0));
                painter.fill(&line, color);
            }
            if !self.kind.last && in_field {
                address::arrow(cx, painter, bounds, PADDING + size.width + PADDING);
            } else if !self.kind.last {
                paint_separator(
                    painter,
                    bounds,
                    direction,
                    PADDING + size.width + PADDING,
                    cx.color(Token::Muted),
                );
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.is_link() && self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(act) = self.kind.act.clone() else { return Handled::No };
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated && self.shown.available {
            cx.send(act);
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_name(self.kind.name.clone());
        if !self.is_link() {
            node.set_role(Role::Label);
            return;
        }
        node.set_role(Role::Link);
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// Draws the chevron between two places, `start` from the start edge of
/// `bounds`.
pub(super) fn paint_separator(
    painter: &mut Painter<'_>,
    bounds: Rect,
    direction: Direction,
    start: f64,
    color: dukui_render::color::Color,
) {
    let x = from_start(bounds, direction, start + SEPARATOR / 2.0 - 1.5, 3.0);
    let (near, far) = match direction {
        Direction::LeftToRight => (x, x + 3.0),
        Direction::RightToLeft => (x + 3.0, x),
    };
    let middle = bounds.center().y;
    let mut chevron = Path::new();
    chevron.move_to(Point::new(near, middle - 3.0));
    chevron.line_to(Point::new(far, middle));
    chevron.line_to(Point::new(near, middle + 3.0));
    painter.stroke(&chevron, color, &StrokeStyle::new(1.2).cap(Cap::Round).join(Join::Round));
}

mod address;

#[cfg(all(test, feature = "testing"))]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod golden;
