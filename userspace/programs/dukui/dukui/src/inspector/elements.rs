// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Elements panel: the window's elements as its last view made them,
//! each with where the app's code made it, its box, its widget's state and
//! its inputs.
//!
//! A line's key is its node's serial, which the node keeps from view to
//! view, so a chosen element stays chosen while it moves in the tree.

use std::fmt::Write as _;
use std::panic::Location;
use std::rc::Rc;

use super::seen::{Fact, Key, Line, Outline, message, place};
use crate::Text;
use crate::element::{Kind, Node};
use crate::modifiers::Modifiers;
use crate::reconcile::Retained;
use crate::window_tree::env::Env;

/// The longest words of an element that its line shows, in characters.
const LONGEST: usize = 48;

/// The window the elements are of, beside them: its environment, and where
/// the person's input is, by the paths of its elements.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    /// The window's component, whose view it shows.
    pub(crate) component: &'static str,
    pub(crate) env: &'a Env,
    pub(crate) focus: Option<&'a [usize]>,
    /// The elements under the pointer.
    pub(crate) hovered: &'a [Vec<usize>],
}

/// The window whose view is `view`, laid out as `root`, with what is told
/// of `chosen`.
pub(crate) fn elements(
    view: &Node,
    root: &Retained,
    chosen: Option<Key>,
    window: Around<'_>,
) -> (Outline, Vec<Fact>) {
    let mut outline = Outline::default();
    let mut facts = Vec::new();
    let mut walk = Walk { outline: &mut outline, facts: &mut facts, chosen, window };
    walk.add(None, view, root, &mut Vec::new());
    (outline, facts)
}

/// The element of `view` at `path` as one line: what it is in, from the
/// outermost on, and it, each with what tells it from others of its kind.
/// `component` is the component whose view it is, if it is a whole one.
pub(crate) fn path_to(
    view: &Node,
    path: &[usize],
    component: Option<&'static str>,
    env: &Env,
) -> String {
    let named = |node: &Node, component| {
        let title = title(node, component);
        told(node, env).map_or(title.clone(), |told| format!("{title} ({told})"))
    };
    let mut line = named(view, component);
    let mut node = view;
    for &index in path {
        let Some(child) = node.children.get(index) else { break };
        let alike = |one: &&Rc<Node>| title(one, None) == title(child, None);
        let several = node.children.iter().filter(alike).count() > 1;
        line.push_str(" > ");
        line.push_str(&named(child, None));
        if several && told(child, env).is_none() {
            let place = node.children[..=index].iter().filter(alike).count();
            _ = write!(line, " {place}");
        }
        node = child;
    }
    line
}

struct Walk<'a> {
    outline: &'a mut Outline,
    facts: &'a mut Vec<Fact>,
    chosen: Option<Key>,
    window: Around<'a>,
}

impl Walk<'_> {
    fn add(&mut self, around: Option<Key>, node: &Node, laid: &Retained, path: &mut Vec<usize>) {
        let key = laid.serial;
        self.outline.add(
            around,
            key,
            Line::new(Text::data(&title(node, self.component_at(path))))
                .note(told(node, self.window.env).map(|told| Text::data(&told))),
        );
        if self.chosen == Some(key) {
            *self.facts = self.facts_of(node, laid, path);
        }
        for (index, (child, laid)) in node.children.iter().zip(&laid.children).enumerate() {
            path.push(index);
            self.add(Some(key), child, laid, path);
            path.pop();
        }
    }

    fn facts_of(&self, node: &Node, laid: &Retained, path: &[usize]) -> Vec<Fact> {
        let mut facts = Vec::new();
        if let Some(made) = node.made.place() {
            facts.push(Fact::new("made", Text::data(&written(made))));
        }
        if let Some(component) = component_of(node, self.component_at(path)) {
            facts.push(Fact::new("component", Text::data(component)));
        }
        if laid.laid.placed {
            facts.push(Fact::new("box", place(laid.place)));
            if laid.content != laid.place {
                facts.push(Fact::new("content", place(laid.content)));
            }
        } else {
            facts.push(Fact::new("box", message("not-placed")));
        }
        let mut states = Vec::new();
        if self.window.focus == Some(path) {
            states.push(message("focused"));
        }
        if self.window.hovered.iter().any(|under| under == path) {
            states.push(message("under-pointer"));
        }
        facts.extend(states.into_iter().map(|state| Fact::new("state", state)));
        if let Some(widget) = &laid.state {
            let told = widget.inspect().into_iter();
            facts.extend(told.map(|(name, says)| Fact::of_code(name, &says)));
        }
        facts.extend(node.key.iter().map(|key| Fact::of_code(".key", &format!("{key:?}"))));
        facts.extend(node.name.iter().map(|name| Fact::of_code(".id", &format!("{name:?}"))));
        if let Kind::Widget(kind) = &node.kind {
            facts.extend(kind.words().map(|words| Fact::new("words", words.clone())));
            facts.extend(kind.command().map(|act| {
                Fact::new("command", Text::data(&super::record::written(&*act.command)))
            }));
        }
        for act in &node.offers {
            facts.push(Fact::of_code(".offer", &super::record::written(&*act.command)));
        }
        facts.extend(modifiers(&node.modifiers));
        facts
    }

    /// The component whose view the element at `path` is, if it is the
    /// window's whole view.
    fn component_at(&self, path: &[usize]) -> Option<&'static str> {
        path.is_empty().then_some(self.window.component)
    }
}

/// The component whose view `node` is: one that the app placed there, or
/// else `whole`.
fn component_of(node: &Node, whole: Option<&'static str>) -> Option<&'static str> {
    match &node.kind {
        Kind::Part(part) => Some(part.type_name),
        _ => whole,
    }
}

/// The name of `node`, which is the view of the component `whole` if there
/// is one: that component's without its path, or its kind's.
fn title(node: &Node, whole: Option<&'static str>) -> String {
    let component = component_of(node, whole).map(super::record::short);
    component.unwrap_or_else(|| node.kind.name().to_owned())
}

/// What tells `node` from others of its kind at a glance: its `.id`, its
/// words, the command it sends, or else its key.
fn told(node: &Node, env: &Env) -> Option<String> {
    if let Some(name) = &node.name {
        return Some(cut(&format!("{name:?}")));
    }
    if let Kind::Widget(kind) = &node.kind {
        if let Some(words) = kind.words() {
            return Some(cut(&env.text(words)));
        }
        if let Some(act) = kind.command() {
            return Some(cut(act.command.id()));
        }
    }
    Some(cut(&format!("{:?}", node.key.as_ref()?)))
}

/// `says` in one line of at most [`LONGEST`] characters.
fn cut(says: &str) -> String {
    let mut line: String = says.chars().take(LONGEST + 1).collect();
    if line.chars().count() > LONGEST {
        line.pop();
        line.push('…');
    }
    line.replace(['\n', '\r'], " ")
}

/// `made` as a compiler writes it, which an editor opens.
fn written(made: &Location<'_>) -> String {
    format!("{}:{}:{}", made.file(), made.line(), made.column())
}

/// The modifiers that are not as an element without any has them, as the
/// fields the app's code sets: the lines of the `Debug` form that differ
/// from the default's.
fn modifiers(of: &Modifiers) -> Vec<Fact> {
    let plain = fields(&format!("{:#?}", Modifiers::default()));
    fields(&format!("{of:#?}"))
        .into_iter()
        .filter(|field| !plain.contains(field))
        .map(|(name, says)| Fact::of_code(&format!(".{name}"), &some(&says)))
        .collect()
}

/// `says` without the `Some(..)` around it.
fn some(says: &str) -> String {
    let inside = says.strip_prefix("Some(").and_then(|says| says.strip_suffix(')'));
    let Some(inside) = inside else { return says.to_owned() };
    // The value was one level deeper inside its `Some`.
    let lines: Vec<&str> = inside
        .trim_matches('\n')
        .lines()
        .map(|line| line.strip_prefix("    ").unwrap_or(line))
        .collect();
    lines.join("\n").trim_end_matches(',').to_owned()
}

/// The fields of a struct written with `{:#?}`, each with its value.
fn fields(written: &str) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in written.lines().skip(1) {
        let Some(line) = line.strip_prefix("    ") else { break };
        match line.split_once(": ") {
            Some((name, says)) if !name.starts_with([' ', ')', '}', ']']) => {
                fields.push((name.to_owned(), says.to_owned()));
            }
            _ => {
                if let Some((_, says)) = fields.last_mut() {
                    says.push('\n');
                    says.push_str(line);
                }
            }
        }
    }
    for (_, says) in &mut fields {
        if says.ends_with(',') {
            says.pop();
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    #[expect(dead_code, reason = "only their Debug form is read")]
    struct Styled {
        padding: Option<(f64, f64)>,
        hidden: bool,
        name: Option<&'static str>,
    }

    #[test]
    fn the_fields_of_a_struct_are_read_from_its_debug_form() {
        let styled = Styled { padding: Some((1.0, 2.0)), hidden: true, name: Some("a: b") };
        let fields = fields(&format!("{styled:#?}"));
        let read: Vec<(&str, String)> =
            fields.iter().map(|(name, says)| (name.as_str(), some(says))).collect();
        assert_eq!(
            read,
            [
                ("padding", "(\n    1.0,\n    2.0,\n)".to_owned()),
                ("hidden", "true".to_owned()),
                ("name", "\"a: b\"".to_owned()),
            ]
        );
    }

    #[test]
    fn only_the_modifiers_the_code_set_are_told() {
        assert!(modifiers(&Modifiers::default()).is_empty());
        let set = Modifiers { read_as_one: true, ..Modifiers::default() };
        assert_eq!(modifiers(&set), [Fact::of_code(".read_as_one", "true")]);
    }

    #[test]
    fn long_words_are_cut_to_a_line() {
        assert_eq!(cut("one\ntwo"), "one two");
        let long = "a".repeat(LONGEST);
        assert_eq!(cut(&long), long);
        assert_eq!(cut(&format!("{long}b")), format!("{long}…"));
    }
}
