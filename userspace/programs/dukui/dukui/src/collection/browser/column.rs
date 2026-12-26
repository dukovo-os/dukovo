// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One column: its content at the column's size, a group of the screen
//! reader's with the column's label, which remembers the widget in it that
//! had the focus last.

use std::any::Any;

use dukui_render::geometry::{Point, Size};

use crate::access::{self, Role};
use crate::element::ElementKind;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

#[derive(Clone)]
pub(super) struct ColumnKind {
    pub(super) label: Option<Text>,
}

impl ElementKind for ColumnKind {
    fn name(&self) -> &'static str {
        "browser_column"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ColumnWidget { kind: self.clone() })
    }
}

struct ColumnWidget {
    kind: ColumnKind,
}

impl AnyWidget for ColumnWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<ColumnKind>() {
            if kind.label != self.kind.label {
                cx.accessibility_changed();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let all = |most: f64| if most.is_finite() { most } else { 0.0 };
        let size = room.fit(Size::new(all(room.max.width), all(room.max.height)));
        let content = cx.measure(0, Constraints::tight(size));
        cx.place(0, Point::new(0.0, 0.0), content);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut crate::render::Painter<'_>) {
        cx.paint_children(painter);
    }

    fn remembers_focus(&self) -> bool {
        true
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        if let Some(label) = &self.kind.label {
            node.set_name(label.clone());
        }
    }
}
