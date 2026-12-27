// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the inspector reads of a window's widgets, and what it marks over
//! them (section 24.1 of the design): the element that is chosen, and the
//! pixels the last frame drew. `TestApp`'s accessibility check reads the
//! same.

use std::rc::Rc;

use accesskit::TreeUpdate;
use dukui_render::geometry::{self, Rect};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::adapter::Adapter;
use super::focus;
use super::{WindowTree, access, focused, paint, window_place};
use crate::Text;
use crate::access::Role;
use crate::element::Act;
use crate::keymap::Keymap;
use crate::reconcile::Retained;
use crate::render::Painter;

/// How thick the outline of the chosen element is, in logical pixels.
const OUTLINE: f64 = 2.0;

/// How much of a flash covers what it is over.
const FLASH: f32 = 0.35;

/// What the inspector shows over the window's content.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Marks {
    /// The element that is chosen, by its widget's serial.
    pub(crate) chosen: Option<u64>,
    /// Where the last frame drew.
    pub(crate) drawn: Vec<Rect>,
}

impl Marks {
    pub(super) fn show(&self) -> bool {
        self.chosen.is_some() || !self.drawn.is_empty()
    }
}

impl WindowTree {
    pub(crate) fn marks(&self) -> &Marks {
        &self.marks
    }

    /// Shows `marks` from the next frame on.
    pub(crate) fn mark(&mut self, marks: Marks) {
        if marks != self.marks {
            self.marks = marks;
            self.marked = true;
            self.repaint_over();
        }
    }

    /// Whether the marks changed since this was last asked.
    pub(crate) fn take_marked(&mut self) -> bool {
        std::mem::take(&mut self.marked)
    }

    /// Draws the marks into `painter`. The outline is where the element is
    /// in this frame; an element inside a popup is outlined under it, as
    /// the popup is on a surface of its own.
    pub(super) fn paint_marks(&self, painter: &mut Painter<'_>) {
        let tokens = self.env.tokens();
        let flash = paint::color(tokens.color(Token::Warn)).with_alpha(FLASH);
        for drawn in &self.marks.drawn {
            painter.fill(drawn, flash);
        }
        if let (Some(serial), Some(root)) = (self.marks.chosen, &self.root)
            && let Some(place) =
                self.path_of_serial(serial).and_then(|path| window_place(root, &path))
        {
            let color = paint::color(tokens.color(Token::Accent));
            painter.stroke(&place.inset(OUTLINE / 2.0), color, &StrokeStyle::new(OUTLINE));
        }
    }

    /// The window's elements as last laid out.
    pub(crate) fn root(&self) -> Option<&Retained> {
        self.root.as_ref()
    }

    /// The paths of the widgets the pointer was last over.
    pub(crate) fn hovered(&self) -> &[Vec<usize>] {
        &self.hover
    }

    /// The path of the widget with the keyboard's focus.
    pub(crate) fn focused_path(&self) -> Option<&[usize]> {
        self.focus()
    }

    /// The whole tree a screen reader that begins to listen now is given
    /// of the window titled `title`, or of its dialog on the root's child
    /// `dialog`, a modal one, with the popups opened from it. What a reader that listens
    /// was sent stays as it is.
    pub(crate) fn access_whole(
        &mut self,
        title: &str,
        dialog: Option<(usize, &[usize])>,
    ) -> Option<TreeUpdate> {
        let focus_path = self.focus_path();
        let (nodes, own) = match dialog {
            None => (self.access_nodes(), 0),
            Some((layer, popups)) => self.dialog_nodes(layer, popups)?,
        };
        let focus = focus_path.as_deref().and_then(|path| focused(&nodes, path));
        let mut adapter = Adapter::new();
        match dialog {
            None => adapter.update(&nodes, (title, self.size), focus, &self.env),
            Some(_) => {
                let (content, popups) = nodes.split_at(own);
                adapter.update_dialog(content, popups, (title, true), focus, &self.env)
            }
        }
    }

    /// The nodes of the dialog on the root's child `layer`, if it is open,
    /// then those of the popups opened from it, on the root's children
    /// `popups`, all in the dialog's own points; and how many are the
    /// dialog's.
    pub(super) fn dialog_nodes(
        &mut self,
        layer: usize,
        popups: &[usize],
    ) -> Option<(Vec<access::AccessNode>, usize)> {
        let root = self.root.as_mut()?;
        let points = geometry::Transform::scale(self.env.text_size);
        let mut nodes = Vec::new();
        let content = root.children.get_mut(layer)?.children.get_mut(0)?;
        if content.laid.placed {
            access::describe(
                content,
                points,
                &mut vec![layer, 0],
                &self.env.keymap,
                &mut self.numbers,
                false,
                &mut nodes,
            );
        }
        let own = nodes.len();
        for &popup in popups {
            let Some(child) = root.children.get_mut(popup).filter(|child| child.laid.placed) else {
                continue;
            };
            access::describe(
                child,
                points,
                &mut vec![popup],
                &self.env.keymap,
                &mut self.numbers,
                false,
                &mut nodes,
            );
        }
        super::link_tips(&mut nodes, &self.tips);
        Some((nodes, own))
    }

    /// The numbers the screen reader knows the widgets by that the
    /// keyboard's focus can land on, in view order, which is the focus
    /// order.
    pub(crate) fn focusable_numbers(&self) -> Vec<u32> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                if focus::focusable(node) != focus::Focus::None
                    && let Some(id) = node.access_id
                {
                    found.push(id);
                }
            });
        }
        found
    }

    /// Whether the keyboard works on the element at `path`: it is, has or is
    /// in something that takes the focus, or lies over it, as a pane does over
    /// the cards that it hears the pointer for.
    pub(crate) fn keyboard_works_on(&self, path: &[usize]) -> bool {
        let (Some(root), Some(place)) = (&self.root, self.window_place(path)) else {
            return false;
        };
        let mut works = false;
        focus::walk(root, &mut Vec::new(), &mut |node, stop| {
            if works || focus::focusable(node) == focus::Focus::None {
                return;
            }
            works = stop.starts_with(path)
                || path.starts_with(stop)
                || self.window_place(stop).is_some_and(|stop| place.contains(stop.center()));
        });
        works
    }

    /// The numbers of the parts that the widgets which take the focus
    /// write, as a canvas does its own.
    pub(crate) fn numbers_of_focusable_parts(&self) -> Vec<u32> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                if focus::focusable(node) != focus::Focus::None {
                    found.extend(node.part_ids.iter().map(|(_, number)| *number));
                }
            });
        }
        found
    }

    /// The number of each part that stands in a line of its widget's text.
    pub(crate) fn numbers_of_parts_in_lines(&self) -> Vec<u32> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                if node.part_ids.is_empty() {
                    return;
                }
                let mut left: Vec<Rc<crate::access::Node>> =
                    written(node).map(Rc::new).into_iter().collect();
                while let Some(around) = left.pop() {
                    for part in around.part_nodes() {
                        let id = node.part_ids.iter().find(|(key, _)| *key == part.key);
                        found.extend(id.filter(|_| part.node.is_in_line()).map(|(_, id)| *id));
                        // A part may have parts, as a line of a text has links.
                        left.push(part.node.clone());
                    }
                }
            });
        }
        found
    }

    /// The number of each node that stands for a drawing nothing describes.
    pub(crate) fn numbers_of_undescribed_drawings(&self) -> Vec<u32> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                if let Some(id) = node.access_id
                    && written(node).is_some_and(|written| written.undescribed())
                {
                    found.push(id);
                }
            });
        }
        found
    }

    /// The number, the path and the command of each control that sends one
    /// when it is pressed.
    pub(crate) fn senders(&self) -> Vec<(u32, Vec<usize>, Act)> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, path| {
                if let (Some(id), Some(act)) = (node.access_id, &node.sends) {
                    found.push((id, path.to_vec(), act.clone()));
                }
            });
        }
        found
    }

    /// The numbers the screen reader knows the rows of the collections by:
    /// a list's, a tree's and a table's rows, and a grid's cells.
    pub(crate) fn row_numbers(&self) -> Vec<u32> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| {
                let (Some(id), Some(written)) = (node.access_id, written(node)) else { return };
                if written.is_row() || written.role() == Some(Role::GridCell) {
                    found.push(id);
                }
            });
        }
        found
    }

    /// For each widget whose element carries `.accessible_name` and that
    /// has a label the person sees: its number, the name it was given, and
    /// the label, both as the person reads them.
    pub(crate) fn given_names(&self) -> Vec<(u32, String, String)> {
        let mut found = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |holder, _| {
                let mut before = None;
                for node in &holder.children {
                    if let (Some(id), Some(given)) =
                        (node.access_id, &node.modifiers.accessible_name)
                        && let Some(label) = label_shown(node, before)
                    {
                        found.push((id, self.env.text(given), self.env.text(&label)));
                    }
                    before = Some(node);
                }
            });
        }
        found
    }
}

/// What the widget of `node` writes of itself for the reader.
fn written(node: &Retained) -> Option<crate::access::Node> {
    let mut written = crate::access::Node::default();
    // Nobody here reads its keys.
    let cx =
        crate::widget::AccessCx { bounds: node.content, keymap: Keymap::default(), menu: false };
    node.state.as_ref()?.accessibility(&cx, &mut written);
    Some(written)
}

/// The label the person sees for the control of `node`: the name it draws,
/// or the text that a form puts `before` it. What a control shows in place
/// of its name is read as its value, by which voice control finds it too.
fn label_shown(node: &Retained, before: Option<&Retained>) -> Option<Text> {
    let own = written(node)?;
    if own.shows_name() {
        return own.name().cloned();
    }
    let label = before.filter(|before| before.modifiers.labels_next)?;
    written(label)?.name().cloned()
}
