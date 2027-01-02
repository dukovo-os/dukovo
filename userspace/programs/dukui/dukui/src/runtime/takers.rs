// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who takes a client's call: a command or a query named by its ID, with
//! no offer to say where it goes (sections 9.8 and 43.4 of the design).
//!
//! The app's one model of a type is found first and needs no window. In a
//! window it is the nearest component on the focus path that has the
//! command, or a model that `.model(&handle)` names there, and failing that
//! the only one of the window. Where several have it the client is told
//! their [`Taker::part`]s: what each shows, such as a list, and never its
//! name, which may hold what the person writes.

use dukui_actions_protocol::Arguments;

use super::{Runtime, reach};
use crate::command::AnyCommand;
use crate::element::{Kind, Node};
use crate::holders::Holders;
use crate::ids::{Address, InstanceId};

/// What a call asks for, as its taker reads it.
#[derive(Debug)]
pub(crate) enum Took {
    /// The command, or why the arguments are not its own.
    Command(Result<Box<dyn AnyCommand>, String>),
    /// A query.
    Query,
}

/// Who takes a call.
#[derive(Debug)]
pub(crate) struct Taker {
    pub(crate) to: Address,
    pub(crate) took: Took,
    /// What the component shows, or the one whose view names the model.
    pub(crate) part: &'static str,
}

impl Runtime {
    /// The app's own model that takes `action`.
    pub(crate) fn model_taking(&mut self, action: &str, arguments: &Arguments) -> Option<Taker> {
        let models: Vec<Address> =
            self.app_models.iter().map(|model| Address::Model(model.id())).collect();
        models.into_iter().find_map(|to| self.call_taker(to, action, arguments))
    }

    /// The nearest that takes `action` along `path`, the focus path of
    /// `view`, the view of the window whose root is `root`.
    pub(crate) fn taking_along(
        &mut self,
        (root, view, path): (InstanceId, &Node, &[usize]),
        action: &str,
        arguments: &Arguments,
    ) -> Option<Taker> {
        let (holders, _) = Holders::along(root, view, path);
        let along: Vec<Address> = holders
            .outward()
            .flat_map(|(owner, routes)| {
                let models = routes.iter().rev().map(|route| Address::Model(route.id));
                std::iter::once(Address::Instance(owner)).chain(models)
            })
            .collect();
        along.into_iter().find_map(|to| self.call_taker(to, action, arguments))
    }

    /// What takes `action` beside the element at `path` of `view`, the view
    /// of the window whose root is `root`: the component whose view shows it,
    /// or a model that this view names around it. No component further out
    /// does.
    pub(crate) fn taking_beside(
        &mut self,
        (root, view, path): (InstanceId, &Node, &[usize]),
        action: &str,
        arguments: &Arguments,
    ) -> Option<Taker> {
        let (holders, _) = Holders::along(root, view, path);
        let (owner, routes) = holders.outward().next()?;
        let models: Vec<Address> =
            routes.iter().rev().map(|route| Address::Model(route.id)).collect();
        std::iter::once(Address::Instance(owner))
            .chain(models)
            .find_map(|to| self.call_taker(to, action, arguments))
    }

    /// Every one in the window whose root is `root` that takes `action`, in
    /// the order of its views.
    pub(crate) fn taking_in(
        &mut self,
        root: InstanceId,
        action: &str,
        arguments: &Arguments,
    ) -> Vec<Taker> {
        let mut found: Vec<(Address, &'static str)> = Vec::new();
        self.parts_of(root, &mut found);
        found
            .into_iter()
            .filter_map(|(to, part)| {
                Some(Taker { part, ..self.call_taker(to, action, arguments)? })
            })
            .collect()
    }

    /// Adds the component `instance`, the models its view names and the
    /// parts it shows, in the order of its view.
    fn parts_of(&self, instance: InstanceId, found: &mut Vec<(Address, &'static str)>) {
        let Some(view) = self.instances.get(&instance).map(|found| found.view.clone()) else {
            return;
        };
        let part = view.as_deref().and_then(shows).unwrap_or(PART);
        found.push((Address::Instance(instance), part));
        let mut nodes: Vec<_> = view.into_iter().collect();
        while let Some(node) = nodes.pop() {
            for route in &node.models {
                let model = Address::Model(route.id);
                if !found.iter().any(|(had, _)| *had == model) {
                    found.push((model, shows(&node).unwrap_or(part)));
                }
            }
            if let Kind::Part(shown) = &node.kind {
                self.parts_of(shown.id, found);
            }
            let mut inside: Vec<_> = node.children.iter().chain(node.surfaces()).cloned().collect();
            inside.reverse();
            nodes.append(&mut inside);
        }
    }

    /// `to` as the taker of `action`, if it has it. A command that is
    /// internal is none the group has for a client.
    pub(crate) fn call_taker(
        &mut self,
        to: Address,
        action: &str,
        arguments: &Arguments,
    ) -> Option<Taker> {
        let read = match to {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| {
                    component.read_called(action, arguments)
                })?
            }
            Address::Model(model) => self.model(model)?.read_called(action, arguments),
        };
        let took = match read {
            Some(command) => Took::Command(command),
            None if self.answers(to, action) => Took::Query,
            None => return None,
        };
        Some(Taker { to, took, part: PART })
    }

    /// Whether `to` has not ended.
    pub(crate) fn is_there(&self, to: Address) -> bool {
        match to {
            Address::Instance(instance) => self.instances.contains_key(&instance),
            Address::Model(model) => self.model(model).is_some(),
        }
    }

    /// Whether `to` can take a call now (`ready()`, section 8.1), or none
    /// when it has ended.
    pub(crate) fn is_ready(&mut self, to: Address) -> Option<bool> {
        match to {
            Address::Instance(instance) => {
                reach(&mut self.roots, &self.instances, instance, |component| component.is_ready())
            }
            Address::Model(model) => self.model(model).map(|model| model.is_ready()),
        }
    }

    /// Whether a view of the window whose root is `root` reads `to`: a
    /// model, or a component of the window.
    pub(crate) fn shows(&self, root: InstanceId, to: Address) -> bool {
        match to {
            Address::Instance(_) => self.window_of(to) == Some(root),
            Address::Model(model) => self
                .instances
                .values()
                .any(|instance| instance.window == root && instance.reads.models.contains(&model)),
        }
    }
}

/// What a component is called that shows none of the kinds in [`shows`].
const PART: &str = "part";

/// What `view` shows foremost, in a client's words: the first of the
/// elements that hold content, down to the parts, which show their own.
fn shows(view: &Node) -> Option<&'static str> {
    if let Kind::Widget(kind) = &view.kind {
        let shown = match kind.name() {
            "list" => "list",
            "table" => "table",
            "grid" => "grid",
            "text_editor" | "field" | "password_field" | "token_field" => "text field",
            "form" => "form",
            "canvas" => "canvas",
            "calendar" => "calendar",
            "image" => "image",
            "tabs" => "tabs",
            _ => "",
        };
        if !shown.is_empty() {
            return Some(shown);
        }
    }
    view.children.iter().find_map(|child| shows(child))
}
