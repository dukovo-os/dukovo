// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Accessibility panel: the tree the screen reader keeps of the
//! window, as it reads it, and the rules of section 17.3 that its elements
//! break.
//!
//! A line's key is its node's number, which the reader knows it by; the
//! rules that are broken come first, each with a key of its own above
//! every number.

use reading::tree::{Node, Tree};

use super::check;
use super::read::{as_read, role_name};
use super::seen::{Fact, Key, Line, Outline, message};
use crate::Text;

/// The first key of the rules that are broken.
const BROKEN: Key = 1 << 32;

/// The window as `window` holds it, with what is told of `chosen`.
pub(crate) fn accessibility(
    window: check::Window<'_>,
    chosen: Option<Key>,
) -> (Outline, Vec<Text>, Vec<Fact>) {
    let tree = window.tree;
    let broken = check::check(window);
    let mut outline = Outline::default();
    let summary = message("rules").arg("count", broken.len());
    for (key, rule) in (BROKEN..).zip(&broken) {
        outline.add(None, key, Line::new(Text::data(&rule.what)).wrong(true));
    }
    if let Some(root) = tree.root() {
        add(tree, &mut outline, None, root);
    }
    let facts = chosen.map_or_else(Vec::new, |chosen| match chosen.checked_sub(BROKEN) {
        Some(at) => {
            let rule = usize::try_from(at).ok().and_then(|at| broken.get(at));
            rule.map(|rule| Fact::new("rule", Text::data(&rule.what))).into_iter().collect()
        }
        None => {
            let node = u32::try_from(chosen).ok().and_then(|id| tree.node(id));
            node.map_or_else(Vec::new, facts_of)
        }
    });
    (outline, vec![summary], facts)
}

fn add(tree: &Tree, outline: &mut Outline, around: Option<Key>, node: &Node) {
    let name = as_read(&node.name);
    let title = Text::data(role_of(node).as_str());
    let note = (!name.is_empty()).then(|| Text::data(&name));
    outline.add(around, node.id.into(), Line::new(title).note(note));
    for child in node.children.iter().filter_map(|child| tree.node(*child)) {
        add(tree, outline, Some(node.id.into()), child);
    }
}

/// The role as the app's code names it.
fn role_of(node: &Node) -> String {
    let named = role_name(node.role);
    named.strip_prefix("Role::").map_or(named.clone(), str::to_owned)
}

fn facts_of(node: &Node) -> Vec<Fact> {
    let mut facts = vec![Fact::new("role", Text::data(&role_of(node)))];
    let mut says = |name: &str, text: &str| {
        if !text.is_empty() {
            facts.push(Fact::new(name, Text::data(&as_read(text))));
        }
    };
    says("name", &node.name);
    says("description", &node.description);
    says("value", &node.value);
    says("placeholder", &node.placeholder);
    says("shortcut", &node.hint);
    says("reason", &node.reason);
    let states: Vec<String> = node.states.iter().map(|state| format!("{state:?}")).collect();
    says("state", &states.join(", "));
    let actions: Vec<String> = node.actions.iter().map(|action| format!("{action:?}")).collect();
    says("actions", &actions.join(", "));
    let commands: Vec<&str> = node.commands.iter().map(|command| command.name.as_str()).collect();
    says("commands", &commands.join(", "));
    if let Some(level) = node.level {
        facts.push(Fact::new("level", Text::data(&level.to_string())));
    }
    if let Some([place, of]) = node.set {
        facts.push(Fact::new("place", message("place-of").arg("place", place).arg("count", of)));
    }
    if let Some([x, y, width, height]) = node.at {
        let place =
            message("place").arg("x", x).arg("y", y).arg("width", width).arg("height", height);
        facts.push(Fact::new("box", place));
    }
    facts
}
