// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whose view an element of a window stands in.
//!
//! A window's tree is its components' views, one inside another: a part's
//! view stands under the node that shows the part. What a dialog or a
//! popover shows is the exception. It is drawn in a surface's layer after
//! the app's own view (`host::surfaces`), far from the view that declared
//! it, so the layer says whose view that is, and the commands, the lists
//! and the names in it are that component's. When a command goes to the
//! wrong component, compare its element's [`Holders`] with the parts
//! around it.

use crate::element::{Kind, ModelRoute, Node};
use crate::ids::InstanceId;

/// The components whose views an element is in, the window's root first,
/// each with the models `.model(&handle)` names around the element in that
/// component's view.
#[derive(Clone, Debug)]
pub(crate) struct Holders {
    /// The component whose view holds the element.
    component: InstanceId,
    routes: Vec<ModelRoute>,
    /// The components around that one, the window's root first.
    around: Vec<(InstanceId, Vec<ModelRoute>)>,
}

impl Holders {
    /// Those of the element at `path` of `view`, the window's view of
    /// `root`, with the element. Where the path has gone, they are those of
    /// the last element on it, and there is no element.
    pub(crate) fn along<'a>(
        root: InstanceId,
        view: &'a Node,
        path: &[usize],
    ) -> (Holders, Option<&'a Node>) {
        let mut holders =
            Holders { component: root, routes: view.models.clone(), around: Vec::new() };
        let mut node = view;
        for &index in path {
            let Some(child) = node.children.get(index) else { return (holders, None) };
            holders.step(node, child);
            node = child;
        }
        (holders, Some(node))
    }

    /// Goes from `node` down to its `child`.
    fn step(&mut self, node: &Node, child: &Node) {
        if let Some(layer) = of_layer(child) {
            self.clone_from(layer);
        } else if let Kind::Part(part) = &node.kind {
            let holder = std::mem::replace(&mut self.component, part.id);
            self.around.push((holder, std::mem::take(&mut self.routes)));
        }
        self.routes.extend(child.models.iter().copied());
    }

    /// The component whose view holds the element.
    pub(crate) fn component(&self) -> InstanceId {
        self.component
    }

    /// The models named around the element in that component's view, the
    /// nearest last.
    pub(crate) fn routes(&self) -> &[ModelRoute] {
        &self.routes
    }

    /// Every component with the models named in its view, the nearest
    /// first.
    pub(crate) fn outward(&self) -> impl Iterator<Item = (InstanceId, &[ModelRoute])> {
        let around = self.around.iter().rev().map(|(holder, routes)| (*holder, routes.as_slice()));
        std::iter::once((self.component, self.routes.as_slice())).chain(around)
    }
}

/// The component whose view holds the children of `node`, which is in the
/// view of `owner`.
pub(crate) fn component_in(node: &Node, owner: InstanceId) -> InstanceId {
    match &node.kind {
        Kind::Part(part) => part.id,
        Kind::Empty | Kind::Widget(_) => of_layer(node).map_or(owner, Holders::component),
    }
}

/// Whose view declared what `node` shows, when it is a surface's layer.
fn of_layer(node: &Node) -> Option<&Holders> {
    match &node.kind {
        Kind::Widget(kind) => kind.holders(),
        Kind::Empty | Kind::Part(_) => None,
    }
}
