// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The updates are given to the copy of the tree that each of AccessKit's
//! adapters keeps, which refuses one out of turn with a panic.

use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler};

use super::*;

struct Nothing;

impl TreeChangeHandler for Nothing {
    fn node_added(&mut self, _: &NodeRef<'_>) {}
    fn node_updated(&mut self, _: &NodeRef<'_>, _: &NodeRef<'_>) {}
    fn focus_moved(&mut self, _: Option<&NodeRef<'_>>, _: Option<&NodeRef<'_>>) {}
    fn node_removed(&mut self, _: &NodeRef<'_>) {}
}

/// A reader, and the joined trees it reads.
struct Rig {
    joint: Joint,
    reader: Option<Tree>,
}

const MAIN: WindowId = WindowId(1);
const MENU: WindowId = WindowId(2);

fn placed(window: WindowId, (x, y): (i32, i32), keyboard: bool) -> Placed {
    let area = Area { x, y, width: 200, height: 100 };
    Placed { window, parent: None, title: String::new(), area, keyboard }
}

/// A window's whole tree: a root with `buttons`, the first of which has the
/// focus.
fn whole(buttons: &[u64]) -> TreeUpdate {
    let mut update = part(buttons, buttons);
    update.tree = Some(TreeInfo::new(NodeId(100)));
    update
}

/// The change that leaves a window with `buttons`, of which `new` are.
fn part(buttons: &[u64], new: &[u64]) -> TreeUpdate {
    let mut root = Node::new(Role::Window);
    root.set_children(buttons.iter().copied().map(NodeId).collect::<Vec<_>>());
    let mut nodes = vec![(NodeId(100), root)];
    for id in new {
        let mut button = Node::new(Role::Button);
        button.set_label(format!("Button {id}"));
        button.set_bounds(Rect::new(10.0, 10.0, 30.0, 20.0));
        nodes.push((NodeId(*id), button));
    }
    TreeUpdate { nodes, tree: None, tree_id: TreeId::ROOT, focus: NodeId(buttons[0]) }
}

impl Rig {
    fn new() -> Rig {
        let mut joint = Joint::default();
        joint.set_title("Notes");
        joint.set_picture((800, 600), 2.0);
        Rig { joint, reader: None }
    }

    /// Tells the reader what there is to tell, and says in how many
    /// updates.
    fn tell(&mut self) -> usize {
        let updates = self.joint.updates();
        let count = updates.len();
        for update in updates {
            match &mut self.reader {
                Some(tree) => tree.update_and_process_changes(update, &mut Nothing),
                none => *none = Some(Tree::new(update, true)),
            }
        }
        count
    }

    fn labels(&self) -> Vec<String> {
        fn add(node: &NodeRef<'_>, labels: &mut Vec<String>) {
            labels.extend(node.label().filter(|_| node.role() == Role::Button));
            node.children().for_each(|child| add(&child, labels));
        }
        let mut labels = Vec::new();
        add(&self.reader.as_ref().unwrap().state().root(), &mut labels);
        labels
    }

    fn focus(&self) -> Option<String> {
        self.reader.as_ref().unwrap().state().focus().and_then(|node| node.label())
    }
}

#[test]
fn the_windows_are_read_as_one_with_the_focus_in_the_one_that_has_the_keyboard() {
    let mut rig = Rig::new();
    rig.joint.hear(MAIN, whole(&[1, 2]));
    rig.joint.place(vec![placed(MAIN, (0, 0), true)]);
    rig.tell();
    assert_eq!(rig.labels(), ["Button 1", "Button 2"]);
    assert_eq!(rig.focus().unwrap(), "Button 1");

    // A menu opens: its tree is heard of before it shows.
    rig.joint.hear(MENU, whole(&[7]));
    assert_eq!(rig.tell(), 0);
    rig.joint.place(vec![placed(MAIN, (0, 0), false), placed(MENU, (40, 60), true)]);
    rig.tell();
    assert_eq!(rig.labels(), ["Button 1", "Button 2", "Button 7"]);
    assert_eq!(rig.focus().unwrap(), "Button 7");

    rig.joint.place(vec![placed(MAIN, (0, 0), true)]);
    rig.tell();
    assert_eq!(rig.labels(), ["Button 1", "Button 2"]);
    assert_eq!(rig.focus().unwrap(), "Button 1");
    assert_eq!(rig.tell(), 0, "nothing is another");
}

#[test]
fn a_change_goes_on_as_it_is_and_is_part_of_the_tree_that_is_told_later() {
    let mut rig = Rig::new();
    rig.joint.place(vec![placed(MAIN, (0, 0), true)]);
    rig.joint.hear(MAIN, part(&[1], &[1]));
    assert_eq!(rig.tell(), 1, "the root alone: no whole tree of the window came");
    rig.joint.hear(MAIN, whole(&[1, 2]));
    rig.tell();
    rig.joint.hear(MAIN, part(&[2, 3], &[3]));
    assert_eq!(rig.tell(), 1);
    assert_eq!(rig.labels(), ["Button 2", "Button 3"]);

    // It is minimized, changes, and comes back.
    rig.joint.place(Vec::new());
    rig.tell();
    assert_eq!((rig.labels().len(), rig.focus()), (0, Some("Notes".into())));
    rig.joint.hear(MAIN, part(&[3, 4], &[4]));
    rig.joint.place(vec![placed(MAIN, (0, 0), true)]);
    rig.tell();
    assert_eq!(rig.labels(), ["Button 3", "Button 4"]);
}

#[test]
fn a_node_lies_where_the_picture_shows_it() {
    let mut rig = Rig::new();
    rig.joint.hear(MENU, whole(&[7]));
    rig.joint.place(vec![placed(MENU, (40, 60), true)]);
    rig.tell();
    let state = rig.reader.as_ref().unwrap().state();
    let bounds = state.focus().unwrap().bounding_box().unwrap();
    assert_eq!(bounds, Rect::new(60.0, 80.0, 100.0, 100.0), "two pixels to a point");
    rig.joint.place(vec![placed(MENU, (50, 60), true)]);
    assert_eq!(rig.tell(), 1);
    let state = rig.reader.as_ref().unwrap().state();
    assert_eq!(state.focus().unwrap().bounding_box().unwrap().x0, 70.0);
}

#[test]
fn a_new_reader_is_told_everything_and_can_be_told_of_the_root_alone_first() {
    let mut rig = Rig::new();
    rig.joint.hear(MAIN, whole(&[1]));
    rig.joint.hear(MENU, whole(&[7]));
    rig.joint.place(vec![placed(MAIN, (0, 0), false), placed(MENU, (40, 60), true)]);
    rig.tell();
    rig.joint.hear(MENU, part(&[7, 8], &[8]));
    for alone in [false, true] {
        rig.joint.untold();
        rig.reader = alone.then(|| Tree::new(rig.joint.alone(), true));
        rig.tell();
        assert_eq!(rig.labels(), ["Button 1", "Button 7", "Button 8"]);
        assert_eq!(rig.focus().unwrap(), "Button 7");
    }
    rig.joint.forget();
    assert_eq!(rig.tell(), 1);
}

#[test]
fn a_reader_that_comes_while_another_is_told_gets_the_root_alone_and_then_everything() {
    let mut rig = Rig::new();
    rig.joint.hear(MAIN, whole(&[1]));
    rig.joint.place(vec![placed(MAIN, (0, 0), true)]);
    let mut given = 0;
    // The root goes to the first reader, and what follows it to the second.
    let same = std::cell::Cell::new(true);
    rig.joint.tell(
        || same.get(),
        |update| {
            let update = update();
            assert_eq!(update.tree_id, TreeId::ROOT, "the second one has no window yet");
            rig.reader = Some(Tree::new(update, true));
            same.set(false);
            given += 1;
        },
    );
    assert!(given > 1);
    assert_eq!(rig.labels().len(), 0);
    rig.tell();
    assert_eq!(rig.labels(), ["Button 1"]);
}

#[test]
fn the_trees_of_menus_that_closed_do_not_pile_up() {
    let mut joint = Joint::default();
    joint.hear(MAIN, whole(&[1]));
    let other = WindowId(2);
    joint.hear(other, whole(&[1]));
    for menu in 3..500 {
        joint.hear(WindowId(menu), whole(&[7]));
        joint.place(vec![placed(other, (0, 0), true), placed(WindowId(menu), (0, 0), false)]);
    }
    joint.place(Vec::new());
    assert_eq!(joint.kept.len(), HIDDEN_MOST + 1);
    assert!(joint.kept.contains_key(&MAIN), "it is minimized all the while");
    assert!(joint.kept.contains_key(&other), "it showed until now");
    assert!(joint.kept.contains_key(&WindowId(499)) && !joint.kept.contains_key(&WindowId(3)));
}

#[test]
fn the_nodes_that_left_a_window_do_not_pile_up() {
    let mut joint = Joint::default();
    joint.hear(MAIN, whole(&[1]));
    for button in 2..3 * NODES_LEAST as u64 {
        joint.hear(MAIN, part(&[button], &[button]));
        assert!(joint.kept[&MAIN].nodes.len() <= NODES_LEAST);
    }
}

#[test]
fn a_reader_asks_something_of_a_window_and_sets_no_endless_value() {
    let ask = |tree, value: usize| ActionRequest {
        action: accesskit::Action::SetValue,
        target_tree: tree,
        target_node: NodeId(7),
        data: Some(ActionData::Value("a".repeat(value).into())),
    };
    let (window, request) = ask_of(ask(tree_of(MENU), VALUE_MOST)).unwrap();
    assert_eq!((window, request.target_tree), (MENU, TreeId::ROOT));
    assert!(ask_of(ask(tree_of(MENU), VALUE_MOST + 1)).is_none());
    assert!(ask_of(ask(TreeId::ROOT, 1)).is_none());
}

#[test]
fn a_tree_has_the_number_of_its_window() {
    assert_eq!(window_of(tree_of(MENU)), Some(MENU));
    assert_eq!(window_of(TreeId::ROOT), None);
    assert_eq!(window_of(TreeId(Uuid::from_u128(1 << 40))), None);
}
