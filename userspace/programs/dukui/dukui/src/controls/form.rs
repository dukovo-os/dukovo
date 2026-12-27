// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `form![..]` and `section![title, ..]`: value controls with their labels
//! in a column before them (section 10.3 of the design).
//!
//! Each value control's label, its command's, goes in a column of labels
//! `Space::Label` before the control, and each row is `Space::Related`
//! from the next. A section's heading is `Space::Unrelated` from what
//! comes before it, and `.indent()` sets a dependent option in by
//! `Space::Indent`. A control that draws its own label, as a toggle does
//! after its box, and any other element, take the row alone. When the
//! window is too narrow for the column and the widest control, each label
//! moves above its control. A control that fills its row
//! (`.width(Length::Fill)`) needs no more beside its label than the
//! `.min_width(..)` it may have.
//!
//! A form is one layout node whose children are, one for one, the labels,
//! controls and elements of its rows, so the labels of a section line up
//! with the form's own: a section inside a form gives its rows to the
//! form. The screen reader is told that each label names the control after
//! it. When a form lays out wrongly, read its node's `Debug` output for
//! the parts it holds, and compare the control's `form_label`.

use std::any::Any;
use std::rc::Rc;

use super::text;
use crate::Text;
use crate::access;
use crate::command::control_label;
use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::layout::{Point, Size, Space};
use crate::modifiers::Modifiers;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, Length, PaintCx,
    UpdateCx,
};

/// What each child of a form is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A section's heading.
    Heading,
    /// The label of the control after it.
    Label,
    /// A control with a label before it.
    Control,
    /// An element that takes its row alone: a toggle, or any other.
    Alone,
}

/// A form's node: what each of its children is.
#[derive(Clone, Debug, PartialEq)]
struct FormKind {
    parts: Vec<Part>,
}

impl ElementKind for FormKind {
    fn name(&self) -> &'static str {
        "form"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(FormWidget { kind: self.clone() })
    }
}

/// The parts and the children `items` make: each control with a label
/// gets one before it, and the rows of a form or a section among them
/// join these, so one column of labels serves them all.
fn rows<C>(items: impl IntoIterator<Item = Element<C>>) -> (Vec<Part>, Vec<Element<C>>) {
    let mut parts = Vec::new();
    let mut children = Vec::new();
    for item in items {
        let node = &item.node;
        let Kind::Widget(kind) = &node.kind else {
            parts.push(Part::Alone);
            children.push(item);
            continue;
        };
        let any: &dyn Any = &**kind;
        if let Some(inner) = any.downcast_ref::<FormKind>()
            && *node.modifiers == Modifiers::default()
        {
            parts.extend(&inner.parts);
            children.extend(node.children.iter().cloned().map(Element::from_rc));
        } else if let Some(label) = label_of(node, &**kind) {
            parts.extend([Part::Label, Part::Control]);
            children.push(labelled(label));
            children.push(item);
        } else {
            parts.push(Part::Alone);
            children.push(item);
        }
    }
    (parts, children)
}

/// The label a form shows before the control `kind` of `node`: its
/// command's. An internal command has none (section 9.2), as a password
/// field's is, so there it is the name the view gave the control.
pub(crate) fn label_of(node: &crate::element::Node, kind: &dyn ElementKind) -> Option<Text> {
    let label = kind.form_label()?;
    let labeled = kind.command().is_none_or(|act| control_label(&*act.command).is_some());
    let given = node.modifiers.accessible_name.as_ref();
    Some(given.filter(|_| !labeled).cloned().unwrap_or(label))
}

/// The text of a label, which the screen reader takes as the name of the
/// control after it.
fn labelled<C>(label: Text) -> Element<C> {
    text(label).into_element().modified(|modifiers| modifiers.labels_next = true)
}

/// A row of a form for what is no control: `shown` with `label` in the
/// form's column of labels, as for words that say what can't be chosen.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(size: Text) -> Element<()> {
/// form![labeled(Text::verbatim("Size"), text(size))]
/// # }
/// ```
#[track_caller]
pub fn labeled<C>(label: Text, shown: impl IntoElement<C>) -> Element<C> {
    let kind = FormKind { parts: vec![Part::Label, Part::Control] };
    let children = vec![text(label).into_element(), shown.into_element()];
    Element::new(Kind::Widget(Rc::new(kind)), children, false)
}

/// A row of a form with two controls: `control`, with its label in the
/// form's column as any other has, and `beside` next to it, as a field has
/// a button that fills it. The label is `control`'s; `beside` says its own.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(number: Element<()>, any: Element<()>) -> Element<()> {
/// form![form_row(number, any)]
/// # }
/// ```
#[track_caller]
pub fn form_row<C>(control: impl IntoElement<C>, beside: impl IntoElement<C>) -> Element<C> {
    let control = control.into_element();
    let label = match &control.node.kind {
        Kind::Widget(kind) => label_of(&control.node, &**kind),
        _ => None,
    };
    let both: Element<C> = crate::row![control, beside.into_element()].into_element();
    let (parts, children) = match label {
        Some(label) => (vec![Part::Label, Part::Control], vec![labelled(label), both]),
        None => (vec![Part::Alone], vec![both]),
    };
    Element::new(Kind::Widget(Rc::new(FormKind { parts })), children, false)
}

/// A form of `items`, as `form![..]` makes it.
#[doc(hidden)]
#[track_caller]
pub fn form<C>(items: impl IntoIterator<Item = Element<C>>) -> Element<C> {
    let (parts, children) = rows(items);
    Element::new(Kind::Widget(Rc::new(FormKind { parts })), children, false)
}

/// A section of `items` under the heading `title`, as `section![..]`
/// makes it.
#[doc(hidden)]
#[track_caller]
pub fn section<C>(
    title: impl Into<Text>,
    items: impl IntoIterator<Item = Element<C>>,
) -> Element<C> {
    let heading: Element<C> = text(title).category().into_element();
    let (mut parts, mut children) = rows(items);
    parts.insert(0, Part::Heading);
    children.insert(0, heading.heading_level(2));
    Element::new(Kind::Widget(Rc::new(FormKind { parts })), children, false)
}

/// One row of a form: the children it holds, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Heading(usize),
    Labeled { label: usize, control: usize },
    Alone(usize),
}

/// The rows the parts of a form make.
fn rows_of(parts: &[Part]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut remaining = parts.iter().enumerate();
    while let Some((index, part)) = remaining.next() {
        match part {
            Part::Heading => rows.push(Row::Heading(index)),
            Part::Alone => rows.push(Row::Alone(index)),
            Part::Label => {
                remaining.next();
                rows.push(Row::Labeled { label: index, control: index + 1 });
            }
            // Taken with its label.
            Part::Control => {}
        }
    }
    rows
}

/// The spacing grid's sizes a form lays out with.
struct Gaps {
    label: f64,
    row: f64,
    section: f64,
    indent: f64,
}

impl Gaps {
    fn of(cx: &LayoutCx<'_>) -> Gaps {
        Gaps {
            label: cx.space(Space::Label),
            row: cx.spacing(Space::Related),
            section: cx.space(Space::Unrelated),
            indent: cx.space(Space::Indent),
        }
    }
}

/// How the labels sit: in a column before the controls, or above each.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Labels {
    /// In a column `width` wide, which holds the indents of its rows.
    Beside {
        width: f64,
    },
    Above,
}

struct FormWidget {
    kind: FormKind,
}

impl FormWidget {
    /// How far child `index` is set in from the start edge.
    fn indent(cx: &LayoutCx<'_>, gaps: &Gaps, index: usize) -> f64 {
        if cx.child(index).indent { gaps.indent } else { 0.0 }
    }

    /// Whether the labels fit in a column before the widest control within
    /// `available`, and how wide the column is if they do.
    fn labels(cx: &mut LayoutCx<'_>, gaps: &Gaps, rows: &[Row], available: f64) -> Labels {
        let (mut labels, mut controls) = (0.0_f64, 0.0_f64);
        for row in rows {
            if let Row::Labeled { label, control } = *row {
                let named = cx.measure(label, Constraints::unbounded()).width;
                labels = labels.max(FormWidget::indent(cx, gaps, control) + named);
                let least = cx.child(control).min_width;
                let needed = least.filter(|_| cx.child(control).width == Length::Fill);
                let needed =
                    needed.unwrap_or_else(|| cx.measure(control, Constraints::unbounded()).width);
                controls = controls.max(needed);
            }
        }
        if labels + gaps.label + controls <= available {
            Labels::Beside { width: labels }
        } else {
            Labels::Above
        }
    }

    /// Measures child `index` within `width`, and as tall as it likes.
    fn measure(cx: &mut LayoutCx<'_>, index: usize, width: f64) -> Size {
        cx.measure(index, Constraints::loose(Size::new(width.max(0.0), f64::INFINITY)))
    }

    /// Places the row `row` with its top `down` from the form's, and
    /// returns its size.
    fn place_row(
        cx: &mut LayoutCx<'_>,
        gaps: &Gaps,
        row: Row,
        labels: Labels,
        (available, down): (f64, f64),
    ) -> Size {
        match row {
            Row::Heading(index) => {
                let size = FormWidget::measure(cx, index, available);
                cx.place(index, Point::new(0.0, down), size);
                size
            }
            Row::Alone(index) => {
                let indent = FormWidget::indent(cx, gaps, index);
                let size = FormWidget::measure(cx, index, available - indent);
                cx.place(index, Point::new(indent, down), size);
                Size::new(indent + size.width, size.height)
            }
            Row::Labeled { label, control } => {
                let indent = FormWidget::indent(cx, gaps, control);
                match labels {
                    Labels::Beside { width } => FormWidget::place_beside(
                        cx,
                        gaps,
                        (label, control),
                        (indent, width),
                        (available, down),
                    ),
                    Labels::Above => {
                        let room = available - indent;
                        let named = FormWidget::measure(cx, label, room);
                        let shown = FormWidget::measure(cx, control, room);
                        cx.place(label, Point::new(indent, down), named);
                        let below = down + named.height + gaps.label;
                        cx.place(control, Point::new(indent, below), shown);
                        Size::new(
                            indent + named.width.max(shown.width),
                            named.height + gaps.label + shown.height,
                        )
                    }
                }
            }
        }
    }

    /// Places a label and its control side by side, each centered on the
    /// other's height, with the control after the labels' column.
    fn place_beside(
        cx: &mut LayoutCx<'_>,
        gaps: &Gaps,
        (label, control): (usize, usize),
        (indent, column): (f64, f64),
        (available, down): (f64, f64),
    ) -> Size {
        let at = column + gaps.label;
        let named = FormWidget::measure(cx, label, f64::INFINITY);
        let shown = FormWidget::measure(cx, control, available - at);
        let height = named.height.max(shown.height);
        let centered = |size: Size| down + ((height - size.height) / 2.0).round();
        cx.place(label, Point::new(indent, centered(named)), named);
        cx.place(control, Point::new(at, centered(shown)), shown);
        Size::new(at + shown.width, height)
    }
}

impl AnyWidget for FormWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<FormKind>()
            && *kind != self.kind
        {
            self.kind = kind.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let rows = rows_of(&self.kind.parts);
        let gaps = Gaps::of(cx);
        let available = room.max.width;
        let labels = FormWidget::labels(cx, &gaps, &rows, available);
        let (mut down, mut widest) = (0.0, 0.0_f64);
        let mut first = true;
        for row in &rows {
            // A row that stands for nothing takes no gap.
            let nothing = matches!(row, Row::Alone(index) if cx.is_nothing(*index));
            if !first && !nothing {
                down += if matches!(row, Row::Heading(_)) { gaps.section } else { gaps.row };
            }
            first &= nothing;
            let size = FormWidget::place_row(cx, &gaps, *row, labels, (available, down));
            widest = widest.max(size.width);
            down += size.height;
        }
        room.grow(Size::new(widest, down))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// Stacks value controls with their labels in a column before them
/// (section 10.3): `form![text_field(..), toggle(..), section![title,
/// ..]]` takes any mix of controls and elements.
#[macro_export]
macro_rules! form {
    ($($child:expr),* $(,)?) => {
        $crate::__private::form([$($crate::IntoElement::into_element($child)),*])
    };
}

/// Puts a heading over its rows, in a form or on its own: `section![title, toggle(..), ..]`. A
/// section in a form shares the form's column of labels.
#[macro_export]
macro_rules! section {
    ($title:expr $(, $child:expr)* $(,)?) => {
        $crate::__private::section(
            $title,
            [$($crate::IntoElement::into_element($child)),*],
        )
    };
}

#[cfg(test)]
mod tests;
