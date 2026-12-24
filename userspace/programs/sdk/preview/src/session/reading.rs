// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Dukovo's screen reader says of the app's windows, in the order it
//! comes to it: the reader's own words, of the tree that it would keep.

use std::collections::{HashMap, HashSet};

use accesskit::TreeUpdate;
use dukui_platform::{AsRead, WindowId};
use reading::says;
use reading::tree::{Node, Role, State, Tree};

/// How many windows are read. An app has one, with its menus over it.
const WINDOWS_MOST: usize = 16;
/// How many things are listed: more than anyone reads to the end.
const LINES_MOST: usize = 2000;
/// How long a file's place in the code is at most.
const PLACE_MOST: usize = 1000;

/// What the reader says of one thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// What it is, in the reader's word: `button`. It is empty for what is
    /// plain from its name.
    pub kind: String,
    /// What else is said of it.
    pub words: String,
    /// It is something to use, and has no name to know it by.
    pub is_unnamed: bool,
    /// The file and the line where the app made it, if they are known.
    pub made: Option<(String, u32)>,
}

/// The windows' trees as the reader keeps them.
#[derive(Debug, Default)]
pub struct Reading {
    /// The first window first.
    windows: Vec<(WindowId, AsRead)>,
    /// Where the app made what has these numbers, by their windows.
    made: HashMap<(WindowId, u32), (String, u32)>,
}

impl Reading {
    /// Takes in what changed in `window`.
    pub fn hear(&mut self, window: WindowId, update: TreeUpdate) {
        for (id, node) in &update.nodes {
            let Ok(number) = u32::try_from(id.0) else { continue };
            match node.author_id().and_then(place) {
                Some(place) => _ = self.made.insert((window, number), place),
                None => _ = self.made.remove(&(window, number)),
            }
        }
        let known = self.windows.iter_mut().find(|(id, _)| *id == window);
        if let Some((_, read)) = known {
            read.apply(update);
            // The rows of a list come and go for as long as the app runs.
            let tree = read.tree();
            self.made.retain(|(of, id), _| *of != window || tree.node(*id).is_some());
        } else {
            if self.windows.len() == WINDOWS_MOST {
                // The oldest but the first, a menu's that closed long ago.
                let (gone, _) = self.windows.remove(1);
                self.made.retain(|(window, _), _| *window != gone);
            }
            let mut read = AsRead::default();
            read.apply(update);
            self.windows.push((window, read));
        }
    }

    /// What is said of the windows that are `shown`, thing by thing. One that
    /// is not may come back, and tells only what changed since.
    pub fn lines(&self, shown: impl Fn(WindowId) -> bool) -> Vec<Line> {
        let mut lines = Vec::new();
        for (window, read) in self.windows.iter().filter(|(window, _)| shown(*window)) {
            let tree = read.tree();
            let said = order(tree).into_iter().filter_map(|id| {
                let (kind, words) = says::apart(tree, id);
                let is_unnamed = tree.node(id).is_some_and(|node| has_no_name(tree, node));
                let made = self.made.get(&(*window, id)).cloned();
                let line = Line { kind, words, is_unnamed, made };
                (line.is_unnamed || !line.words.is_empty()).then_some(line)
            });
            lines.extend(said.take(LINES_MOST - lines.len()));
        }
        lines
    }
}

/// The things of `tree` in the order the reader comes to them, without
/// those whose words are said with what they are in.
fn order(tree: &Tree) -> Vec<u32> {
    let mut within: HashSet<u32> = HashSet::new();
    let mut order = tree.order();
    order.retain(|id| {
        let is_said = !within.contains(id);
        if let Some(node) = tree.node(*id)
            && (!is_said || node.is(State::ReadAsOne))
        {
            within.extend(&node.children);
        }
        is_said
    });
    order
}

/// Whether `node` is something a person uses or looks at, and nothing says
/// which.
fn has_no_name(tree: &Tree, node: &Node) -> bool {
    let needs_one = matches!(
        node.role,
        Role::Button
            | Role::Check
            | Role::Radio
            | Role::Field
            | Role::Tab
            | Role::Link
            | Role::Slider
            | Role::Image
            | Role::ToggleButton
            | Role::PopupButton
            | Role::Switch
            | Role::ComboBox
            | Role::SpinButton
            | Role::SearchField
            | Role::PasswordField
            | Role::DateField
            | Role::TimeField
    );
    let is_named_by = |id: &u32| tree.node(*id).is_some_and(|by| !by.name.trim().is_empty());
    needs_one && node.name.trim().is_empty() && !node.relations.labeled_by.iter().any(is_named_by)
}

/// The file and the line that `text` says as `src/library.rs:64`.
fn place(text: &str) -> Option<(String, u32)> {
    let (file, line) = text.rsplit_once(':').filter(|_| text.len() <= PLACE_MOST)?;
    let is_plain = !file.is_empty() && !file.contains(char::is_control);
    is_plain.then_some((file.to_owned(), line.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use accesskit::{Node as Told, NodeId, Role as Kit, TreeId, TreeInfo as Whole};

    use super::*;

    /// A window with a button named `name`, one with no name and a pane.
    fn update(name: &str) -> TreeUpdate {
        let mut window = Told::new(Kit::Window);
        window.set_label("Notes");
        window.set_children([2, 3, 4].map(NodeId));
        let mut named = Told::new(Kit::Button);
        named.set_label(name);
        let mut unnamed = Told::new(Kit::Button);
        unnamed.set_author_id("src/library.rs:64");
        let pane = Told::new(Kit::GenericContainer);
        TreeUpdate {
            nodes: [window, named, unnamed, pane]
                .into_iter()
                .zip(1..)
                .map(|(node, id)| (NodeId(id), node))
                .collect(),
            tree: Some(Whole::new(NodeId(1))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        }
    }

    #[test]
    fn a_window_is_read_thing_by_thing_and_what_has_no_name_says_where_it_is_made() {
        let mut reading = Reading::default();
        reading.hear(WindowId(1), update("Delete"));
        let lines = reading.lines(|_| true);
        let said: Vec<(&str, &str)> =
            lines.iter().map(|line| (line.kind.as_str(), line.words.as_str())).collect();
        assert_eq!(said, [("window", "Notes"), ("button", "Delete"), ("button", "")]);
        assert!(lines[2].is_unnamed && !lines[1].is_unnamed);
        assert_eq!(lines[2].made, Some(("src/library.rs".into(), 64)));
    }

    #[test]
    fn a_change_is_read_and_a_window_that_is_not_shown_is_not() {
        let mut reading = Reading::default();
        reading.hear(WindowId(1), update("Delete"));
        reading.hear(WindowId(1), TreeUpdate { tree: None, ..update("Remove") });
        assert_eq!(reading.lines(|_| true)[1].words, "Remove");
        assert!(reading.lines(|window| window != WindowId(1)).is_empty());
    }

    #[test]
    fn what_is_gone_from_a_window_is_forgotten_with_its_place() {
        let mut reading = Reading::default();
        reading.hear(WindowId(1), update("Delete"));
        reading.hear(WindowId(2), update("Delete"));
        let mut window = Told::new(Kit::Window);
        window.set_children([5].map(NodeId));
        let mut row = Told::new(Kit::Button);
        row.set_author_id("src/library.rs:80");
        let nodes = vec![(NodeId(1), window), (NodeId(5), row)];
        reading.hear(WindowId(1), TreeUpdate { nodes, tree: None, ..update("") });
        let mut made: Vec<_> = reading.made.keys().copied().collect();
        made.sort_unstable_by_key(|(window, id)| (window.0, *id));
        assert_eq!(made, [(WindowId(1), 5), (WindowId(2), 3)]);
    }

    #[test]
    fn an_app_that_opens_menus_without_end_keeps_its_first_window_and_the_newest() {
        let mut reading = Reading::default();
        for window in 1..100 {
            reading.hear(WindowId(window), update("Delete"));
        }
        assert_eq!(reading.windows.len(), WINDOWS_MOST);
        let windows: Vec<u32> = reading.windows.iter().map(|(WindowId(id), _)| *id).collect();
        assert_eq!((windows[0], windows[WINDOWS_MOST - 1]), (1, 99));
        assert_eq!(reading.made.len(), WINDOWS_MOST);
    }

    #[test]
    fn only_a_file_and_a_line_are_a_place() {
        assert_eq!(place("C:/notes/src/main.rs:7"), Some(("C:/notes/src/main.rs".into(), 7)));
        for text in ["", ":7", "src/main.rs", "src/main.rs:x", "a\n:7"] {
            assert_eq!(place(text), None, "{text:?}");
        }
    }
}
