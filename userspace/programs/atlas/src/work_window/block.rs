// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds the row of one job and takes the keyboard for it. The arrows
//! go from row to row, Space pauses the job or has it go on, and Delete
//! stops it, also while the focus is on one of the row's own buttons. A
//! list would hide those buttons from the screen reader.

use dukui::access::{Node, Role};
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyCode, KeyEvent, KeyPhase, LayoutCx,
    PaintCx, UpdateCx, Widget,
};
use dukui::{Element, IntoElement, Text};

use super::WorkCommand;

/// The row of the job `job`, called `name`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Block {
    job: u64,
    name: Text,
}

impl Block {
    /// The row of the job `job` around `content`.
    pub(super) fn holding(
        job: u64,
        name: Text,
        content: impl IntoElement<WorkCommand>,
    ) -> Element<WorkCommand> {
        let block = Block { job, name };
        <Held as Widget<WorkCommand>>::element_with(block, [content.into_element()])
            .own_focus_ring()
            .key(job)
            .id(Block::id(job))
    }

    /// The name of the row of `job`, for the focus.
    pub(super) fn id(job: u64) -> (&'static str, u64) {
        ("atlas.job", job)
    }

    /// What `key` says to this row.
    fn command(&self, key: &KeyEvent) -> Option<WorkCommand> {
        let held = key.modifiers();
        if key.phase() == KeyPhase::Up || held.control || held.shift || held.alt || held.logo {
            return None;
        }
        match key.code() {
            KeyCode::Space => Some(WorkCommand::PauseOrGo(self.job)),
            KeyCode::Delete => Some(WorkCommand::Delete(self.job)),
            KeyCode::ArrowUp => Some(WorkCommand::Walk(self.job, false)),
            KeyCode::ArrowDown => Some(WorkCommand::Walk(self.job, true)),
            _ => None,
        }
    }
}

struct Held {
    block: Block,
    size: Size,
}

impl Widget<WorkCommand> for Held {
    type Element = Block;

    fn build(element: &Block, _cx: &mut BuildCx<'_>) -> Self {
        Held { block: element.clone(), size: Size::new(0.0, 0.0) }
    }

    fn update(&mut self, element: &Block, cx: &mut UpdateCx<'_>) {
        if self.block != *element {
            self.block = element.clone();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let content = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        self.size = room.fit(content);
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
        if cx.ringed() {
            let bounds: Rect = cx.bounds();
            cx.focus_ring(painter, &RoundedRect::new(bounds.inset(2.0), 2.0));
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, WorkCommand>, event: &Event) -> Handled {
        let command = match event {
            Event::Key(key) => self.block.command(key),
            Event::Focus(true) => Some(WorkCommand::Choose(self.block.job)),
            _ => None,
        };
        let Some(command) = command else { return Handled::No };
        cx.send(command);
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Group);
        node.set_name(self.block.name.clone());
    }
}
