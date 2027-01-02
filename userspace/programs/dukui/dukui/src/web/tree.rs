// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a page holds, for the screen reader and for AI clients: the
//! engine's tree of it, joined under the view's own node.
//!
//! The engine tells the tree in the reader's own format, first all of it and
//! then what changed ([`PageTree::apply`]). Each of its nodes is a part of
//! the view (`access::Node::add_part`) that carries what the page said as it
//! is ([`access::Node::graft`]). A part is made again only when it or
//! something in it changed, so a page that moves one number costs one node.
//!
//! The page's own root is the view: a person comes from the button beside it
//! to the first heading with no second "web view" between the two.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use reading::tree::{Node as Told, Tree, Update};
use window_protocols::accessibility::Action as Does;
use window_protocols::web::messages::Ask;

use crate::access::{Action, Node, Role, State, TextRun};
use crate::layout::{Point, Rect, Size, Vector};

/// How deep a page's tree is followed. The engine cuts its own there.
const DEPTH_MOST: usize = 512;

/// The tree of one page.
#[derive(Default)]
pub(super) struct PageTree {
    told: Tree,
    /// The node that each is in, for all that the root reaches.
    parents: HashMap<u32, u32>,
    made: HashMap<u32, Rc<Node>>,
    /// Where the view was as they were made.
    corner: Point,
}

impl PageTree {
    /// Takes in what the engine told.
    pub(super) fn apply(&mut self, update: Update) {
        let mut stale: Vec<u32> = update.nodes.iter().map(|node| node.id).collect();
        // The one that had the keyboard shows it no more.
        stale.extend(self.told.focus().map(|node| node.id));
        self.told.apply(update);
        stale.extend(self.told.focus().map(|node| node.id));
        self.parents = self.found_parents();
        for changed in stale {
            let mut next = Some(changed);
            // One that is not there was dropped by another in it already.
            while let Some(id) = next.take_if(|id| self.made.remove(id).is_some() || *id == changed)
            {
                next = self.parents.get(&id).copied();
            }
        }
        self.made.retain(|id, _| self.parents.contains_key(id));
    }

    /// Whether the engine has told anything yet.
    pub(super) fn is_empty(&self) -> bool {
        self.told.root().is_none()
    }

    fn found_parents(&self) -> HashMap<u32, u32> {
        let mut parents = HashMap::new();
        let Some(root) = self.told.root() else { return parents };
        let mut level = vec![root];
        for _ in 0..DEPTH_MOST {
            let mut next = Vec::new();
            for node in level {
                for child in node.children.iter().filter_map(|id| self.told.node(*id)) {
                    // A node that two others claim is the first one's.
                    if child.id != root.id && !parents.contains_key(&child.id) {
                        parents.insert(child.id, node.id);
                        next.push(child);
                    }
                }
            }
            level = next;
        }
        parents
    }

    /// Puts what is in the page into `view`, the node of a view whose corner
    /// is at `corner` in its window.
    pub(super) fn describe(&mut self, corner: Point, view: &mut Node) {
        if self.corner != corner {
            self.made.clear();
            self.corner = corner;
        }
        let Some(root) = self.told.root().map(|root| root.id) else { return };
        self.add_children(root, view);
    }

    fn add_children(&mut self, id: u32, to: &mut Node) {
        let children = self.told.node(id).map_or_default(|node| node.children.clone());
        let mut added = HashSet::new();
        for child in children {
            if self.parents.get(&child) != Some(&id) || !added.insert(child) {
                continue;
            }
            let Some(rect) = self.told.node(child).map(|told| self.place(told)) else { continue };
            to.add_kept_part(child.into(), rect, self.part(child));
        }
    }

    fn part(&mut self, id: u32) -> Rc<Node> {
        if let Some(made) = self.made.get(&id) {
            return Rc::clone(made);
        }
        let mut node = Node::default();
        if let Some(told) = self.told.node(id) {
            node.set_role(Role::Group);
            node.graft(dukui_platform::grafted(told));
            if self.told.focus().is_some_and(|focus| focus.id == id) {
                node.set_state(State::Focused);
            }
            add_text(told, self.place(told), &mut node);
        }
        self.add_children(id, &mut node);
        let node = Rc::new(node);
        self.made.insert(id, Rc::clone(&node));
        node
    }

    /// Where `told` is in the window.
    fn place(&self, told: &Told) -> Rect {
        let [x, y, width, height] = told.at.unwrap_or_default().map(f64::from);
        let at = Point::new(x, y) + Vector::new(self.corner.x, self.corner.y);
        Rect::new(at, Size::new(width.max(0.0), height.max(0.0)))
    }

    /// What the page is asked when the reader asks `action` of its part
    /// `key`.
    pub(super) fn act(&self, key: u64, action: &Action) -> Option<Ask> {
        let told = self.told.node(u32::try_from(key).ok()?)?;
        let (does, argument) = match action {
            Action::Focus => (Does::Focus, String::new()),
            Action::Default => (Does::Press, String::new()),
            Action::ScrollIntoView => (Does::Show, String::new()),
            Action::Increment => (Does::Increment, String::new()),
            Action::Decrement => (Does::Decrement, String::new()),
            Action::Expand => (Does::Expand, String::new()),
            Action::Collapse => (Does::Collapse, String::new()),
            Action::ShowMenu => (Does::ShowMenu, String::new()),
            Action::SetValue(value) => (Does::SetValue, value.to_string()),
            Action::SetText(text) => (Does::SetValue, text.clone()),
            Action::SetSelection(range) => (Does::SetSelection, spots(&told.lines, range)),
            Action::Play | Action::Pause | Action::ShowTable | Action::Tick => return None,
        };
        Some(Ask::Act { node: told.id, action: does as u32, argument })
    }
}

/// Gives `node` the rows of `told`'s text, which take the room `place`
/// between them, and the text cursor in them.
fn add_text(told: &Told, place: Rect, node: &mut Node) {
    #[expect(clippy::cast_precision_loss, reason = "the engine tells a few hundred rows")]
    let height = place.height() / told.lines.len().max(1) as f64;
    let mut top = place.top();
    let mut starts = Vec::with_capacity(told.lines.len());
    let mut start = 0;
    for (index, line) in told.lines.iter().enumerate() {
        let mut text = line.clone();
        if index + 1 < told.lines.len() {
            text.push('\n');
        }
        starts.push(start);
        start += text.len();
        let rect = Rect::new(Point::new(place.left(), top), Size::new(place.width(), height));
        let character_ends = text.char_indices().map(|(at, of)| at + of.len_utf8()).collect();
        let word_starts = word_starts(&text);
        node.add_text_run(TextRun { text, rect, character_ends, word_starts });
        top += height;
    }
    let byte = |row: u32, character: u32| {
        let row = usize::try_from(row).ok()?;
        let line = told.lines.get(row)?;
        let before = line.char_indices().nth(usize::try_from(character).ok()?);
        Some(starts.get(row)? + before.map_or(line.len(), |(at, _)| at))
    };
    let caret = told.caret.and_then(|[row, character]| byte(row, character));
    let anchor = told.selection.and_then(|[row, character, ..]| byte(row, character));
    if let Some(caret) = caret {
        node.set_text_selection(anchor.unwrap_or(caret), caret);
    }
}

/// Where the words of `text` start, in bytes.
fn word_starts(text: &str) -> Vec<usize> {
    let mut in_word = false;
    let starts = text.char_indices().filter(|(_, of)| {
        let was = std::mem::replace(&mut in_word, !of.is_whitespace());
        in_word && !was
    });
    starts.map(|(at, _)| at).collect()
}

/// The bytes `range` of a text of `lines` as the protocol has a selection:
/// the row and the character of each end.
fn spots(lines: &[String], range: &Range<usize>) -> String {
    let spot = |byte: usize| {
        let mut left = byte;
        for (row, line) in lines.iter().enumerate() {
            if left <= line.len() || row + 1 == lines.len() {
                let before = line.floor_char_boundary(left);
                return (row, line[..before].chars().count());
            }
            left -= line.len() + 1;
        }
        (0, 0)
    };
    let ((row, from), (end_row, to)) = (spot(range.start), spot(range.end));
    format!("{row} {from} {end_row} {to}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"{"root":1,"focus":4,"nodes":[
        {"id":1,"role":"web-view","name":"Page","at":[0,0,400,300],"children":[2,3,9]},
        {"id":2,"role":"heading","name":"Lessons","level":1,"at":[10,10,200,30]},
        {"id":3,"role":"group","at":[10,50,300,100],"children":[4,5]},
        {"id":4,"role":"text","at":[10,50,300,40],"lines":["one two","drei für"],
         "caret":[1,6],"selection":[0,4,1,6],"actions":["set-value","set-selection"]},
        {"id":5,"role":"link","name":"Next","at":[10,100,60,20],"actions":["press"]}]}"#;

    fn page() -> PageTree {
        let mut page = PageTree::default();
        page.apply(update(PAGE));
        page
    }

    fn update(json: &str) -> Update {
        Update::read(json.as_bytes()).expect("an update")
    }

    fn described(page: &mut PageTree) -> Node {
        let mut view = Node::default();
        page.describe(Point::new(100.0, 20.0), &mut view);
        view
    }

    #[test]
    fn what_is_in_the_page_is_under_the_view_and_where_it_is_in_the_window() {
        let view = described(&mut page());
        let [heading, group] = view.part_nodes() else { panic!("two parts") };
        assert_eq!((heading.key, group.key), (2, 3));
        assert_eq!(heading.rect.origin, Point::new(110.0, 30.0));
        assert_eq!(group.node.part_nodes().len(), 2);
    }

    #[test]
    fn only_what_changed_and_what_it_is_in_is_made_again() {
        let mut page = page();
        let before = described(&mut page);
        page.apply(update(
            r#"{"nodes":[{"id":5,"role":"link","name":"Last","at":[10,100,60,20]}]}"#,
        ));
        let after = described(&mut page);
        let same =
            |at: usize| Rc::ptr_eq(&before.part_nodes()[at].node, &after.part_nodes()[at].node);
        assert!(same(0), "the heading is as it was");
        assert!(!same(1), "the group holds the link");
        let within =
            |node: &Node, at: usize| Rc::clone(&node.part_nodes()[1].node.part_nodes()[at].node);
        assert!(!Rc::ptr_eq(&within(&before, 1), &within(&after, 1)), "the link changed");
    }

    #[test]
    fn a_view_that_moved_has_its_parts_elsewhere() {
        let mut page = page();
        described(&mut page);
        let mut view = Node::default();
        page.describe(Point::new(0.0, 0.0), &mut view);
        assert_eq!(view.part_nodes()[0].rect.origin, Point::new(10.0, 10.0));
        let link = &view.part_nodes()[1].node.part_nodes()[1];
        assert_eq!(link.rect.origin, Point::new(10.0, 100.0));
    }

    #[test]
    fn the_keyboard_is_on_one_part_and_leaves_the_one_before() {
        let mut page = page();
        let on = |page: &mut PageTree, at: usize| {
            let view = described(page);
            view.part_nodes()[1].node.part_nodes()[at].node.has_state(State::Focused)
        };
        assert!(on(&mut page, 0) && !on(&mut page, 1));
        page.apply(update(r#"{"focus":5}"#));
        assert!(!on(&mut page, 0) && on(&mut page, 1));
    }

    #[test]
    fn a_tree_that_bites_its_tail_is_followed_once() {
        let mut page = PageTree::default();
        page.apply(update(
            r#"{"root":1,"nodes":[
                {"id":1,"role":"web-view","children":[2,2,1]},
                {"id":2,"role":"group","children":[3,1]},
                {"id":3,"role":"group","children":[2]}]}"#,
        ));
        let view = described(&mut page);
        let [only] = view.part_nodes() else { panic!("one part") };
        assert_eq!(only.node.part_nodes().len(), 1);
        assert!(only.node.part_nodes()[0].node.part_nodes().is_empty());
    }

    #[test]
    fn a_selection_is_the_same_place_in_bytes_and_in_rows() {
        let view = described(&mut page());
        let text = &view.part_nodes()[1].node.part_nodes()[0].node;
        // "one two\ndrei f" are 14 bytes, and the ü after them has two.
        assert_eq!(text.text_selection(), Some((4, 14)));
        let ask = page().act(4, &Action::SetSelection(4..16));
        let Some(Ask::Act { node: 4, action, argument }) = ask else { panic!("{ask:?}") };
        assert_eq!((action, argument.as_str()), (Does::SetSelection as u32, "0 4 1 7"));
    }

    #[test]
    fn a_part_that_is_gone_is_asked_nothing() {
        assert!(page().act(77, &Action::Default).is_none());
        assert!(page().act(5, &Action::Play).is_none());
        let ask = page().act(5, &Action::Default);
        assert!(matches!(ask, Some(Ask::Act { node: 5, action: 1, .. })), "{ask:?}");
    }
}
