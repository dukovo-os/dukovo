// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AccessKit's tree as version 2 writes it: every role, state, action,
//! relation and text run; what is sent after the whole tree; the pieces
//! and the size an update keeps to; the stop windowd makes; and the
//! reader's asks read back.

use accesskit::{
    Action as Asks, ActionData, CustomAction, HasPopup, Invalid, Live as Heard, Node as KitNode,
    NodeId, Rect, Role as Kit, TextPosition, TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use reading::tree::{Action, Command, Live, Range, Role, Say, State, Update};
use window_protocols::accessibility::Action as Reader;

use super::{AsRead, Listener, PIECE_MOST, WHOLE_MOST, fitted, pieces, role_of_kind};

const WINDOW: NodeId = NodeId(1);

fn node(role: Kit) -> KitNode {
    KitNode::new(role)
}

/// A whole tree: a window holding `nodes`, in their order, but for the
/// text runs among them, which their texts hold.
fn whole(nodes: Vec<(NodeId, KitNode)>) -> TreeUpdate {
    let mut window = node(Kit::Window);
    window.set_label("Notes");
    let held = nodes.iter().filter(|(_, node)| node.role() != Kit::TextRun);
    window.set_children(held.map(|(id, _)| *id).collect::<Vec<_>>());
    let mut all = vec![(WINDOW, window)];
    all.extend(nodes);
    TreeUpdate {
        nodes: all,
        tree: Some(TreeInfo::new(WINDOW)),
        tree_id: TreeId::ROOT,
        focus: WINDOW,
    }
}

/// The changes `nodes`, with the focus on the window.
fn changes(nodes: Vec<(NodeId, KitNode)>) -> TreeUpdate {
    TreeUpdate { nodes, tree: None, tree_id: TreeId::ROOT, focus: WINDOW }
}

fn listening() -> Listener {
    let mut listener = Listener::default();
    assert!(listener.listen(true, true));
    listener
}

/// What the reader reads of what `listener` sends for `update`.
fn sent(listener: &mut Listener, update: TreeUpdate) -> Option<Update> {
    let bytes = listener.take(update, WHOLE_MOST)?;
    Some(Update::read(&bytes).expect("the reader reads every update a window sends"))
}

/// The one node a whole tree of `kit` sends beside the window.
fn written(kit: KitNode) -> reading::tree::Node {
    let mut update = sent(&mut listening(), whole(vec![(NodeId(2), kit)])).unwrap();
    assert_eq!(update.nodes.len(), 2);
    update.nodes.remove(1)
}

#[test]
fn every_role_of_version_2_has_its_accesskit_role() {
    let roles = [
        (Kit::Window, Role::Window),
        (Kit::Pane, Role::Pane),
        (Kit::Group, Role::Group),
        (Kit::Label, Role::Label),
        (Kit::CheckBox, Role::Check),
        (Kit::RadioButton, Role::Radio),
        (Kit::TextInput, Role::Field),
        (Kit::Paragraph, Role::Text),
        (Kit::Terminal, Role::Terminal),
        (Kit::List, Role::List),
        (Kit::ListItem, Role::Item),
        (Kit::Menu, Role::Menu),
        (Kit::MenuItem, Role::MenuItem),
        (Kit::TabList, Role::Tabs),
        (Kit::Tab, Role::Tab),
        (Kit::Dialog, Role::Dialog),
        (Kit::Alert, Role::Alert),
        (Kit::Status, Role::Status),
        (Kit::Image, Role::Image),
        (Kit::Link, Role::Link),
        (Kit::ProgressIndicator, Role::Progress),
        (Kit::Slider, Role::Slider),
        (Kit::AlertDialog, Role::AlertDialog),
        (Kit::Toolbar, Role::Toolbar),
        (Kit::MenuBar, Role::MenuBar),
        (Kit::ContentInfo, Role::StatusBar),
        (Kit::Navigation, Role::Navigation),
        (Kit::MenuItemCheckBox, Role::CheckMenuItem),
        (Kit::MenuItemRadio, Role::RadioMenuItem),
        (Kit::Heading, Role::Heading),
        (Kit::Switch, Role::Switch),
        (Kit::RadioGroup, Role::RadioGroup),
        (Kit::ComboBox, Role::ComboBox),
        (Kit::SpinButton, Role::SpinButton),
        (Kit::Meter, Role::Meter),
        (Kit::SearchInput, Role::SearchField),
        (Kit::DateInput, Role::DateField),
        (Kit::TimeInput, Role::TimeField),
        (Kit::Document, Role::Document),
        (Kit::Grid, Role::Grid),
        (Kit::GridCell, Role::GridCell),
        (Kit::Table, Role::Table),
        (Kit::Row, Role::Row),
        (Kit::Cell, Role::Cell),
        (Kit::ColumnHeader, Role::ColumnHeader),
        (Kit::RowHeader, Role::RowHeader),
        (Kit::Tree, Role::Tree),
        (Kit::TreeItem, Role::TreeItem),
        (Kit::TabPanel, Role::TabPanel),
        (Kit::GraphicsDocument, Role::Chart),
        (Kit::Video, Role::Video),
        (Kit::WebView, Role::WebView),
        (Kit::Tooltip, Role::Tooltip),
        (Kit::Canvas, Role::Canvas),
        (Kit::EmbeddedObject, Role::GpuView),
        (Kit::Splitter, Role::Separator),
        (Kit::Marquee, Role::Unknown),
    ];
    for (kit, role) in roles {
        assert_eq!(role_of_kind(kit), role, "{kit:?}");
        assert_eq!(written(node(kit)).role, role, "{kit:?} as it is sent");
    }
    // The roles a button, a field and a password's field mark otherwise.
    let mut toggle = node(Kit::Button);
    toggle.set_toggled(Toggled::True);
    assert_eq!(
        (written(toggle.clone()).role, written(toggle).states),
        (Role::ToggleButton, vec![State::Pressed])
    );
    let mut popup = node(Kit::Button);
    popup.set_has_popup(HasPopup::Menu);
    let popup = written(popup);
    assert_eq!((popup.role, popup.states), (Role::PopupButton, vec![State::HasPopup]));
    let multiline = written(node(Kit::MultilineTextInput));
    assert_eq!((multiline.role, multiline.states), (Role::Field, vec![State::Multiline]));
    let password = written(node(Kit::PasswordInput));
    assert_eq!((password.role, password.states), (Role::PasswordField, vec![State::Protected]));
    assert_eq!(written(node(Kit::Button)).role, Role::Button);
}

#[test]
fn every_state_of_version_2_that_accesskit_has_is_written() {
    let set = |set: fn(&mut KitNode)| {
        let mut kit = node(Kit::CheckBox);
        set(&mut kit);
        written(kit).states
    };
    type Setter = fn(&mut KitNode);
    let states: [(Setter, State); 14] = [
        (|kit| kit.set_disabled(), State::Disabled),
        (|kit| kit.set_toggled(Toggled::True), State::Checked),
        (|kit| kit.set_toggled(Toggled::Mixed), State::Mixed),
        (|kit| kit.set_selected(true), State::Selected),
        (|kit| kit.set_expanded(true), State::Expanded),
        (|kit| kit.set_expanded(false), State::Collapsed),
        (|kit| kit.set_busy(), State::Busy),
        (|kit| kit.set_invalid(Invalid::True), State::Invalid),
        (|kit| kit.set_required(), State::Required),
        (|kit| kit.set_read_only(), State::ReadOnly),
        (|kit| kit.set_modal(), State::Modal),
        (|kit| kit.set_visited(), State::Visited),
        (|kit| kit.set_has_popup(HasPopup::Dialog), State::HasPopup),
        (|kit| kit.set_multiselectable(), State::Multiselectable),
    ];
    for (setter, state) in states {
        assert_eq!(set(setter), [state]);
    }
    assert!(set(|kit| kit.set_toggled(Toggled::False)).is_empty(), "the reader says not checked");
    assert!(set(|kit| kit.set_selected(false)).is_empty(), "nothing is said of it");
}

#[test]
fn a_node_s_words_numbers_actions_commands_and_relations_are_written() {
    let mut kit = node(Kit::Slider);
    kit.set_label("Volume");
    kit.set_value("40 percent");
    kit.set_description("Of the speakers");
    kit.set_placeholder("None");
    kit.set_state_description("Muted by the system");
    kit.set_keyboard_shortcut("Control+Up");
    kit.set_language("de");
    kit.set_live(Heard::Polite);
    kit.set_level(3);
    kit.set_numeric_value(40.0);
    kit.set_min_numeric_value(0.0);
    kit.set_max_numeric_value(100.0);
    kit.set_numeric_value_step(5.0);
    kit.set_position_in_set(36);
    kit.set_size_of_set(1_000_000);
    kit.set_row_count(12);
    kit.set_column_count(3);
    kit.set_row_index(4);
    kit.set_column_index(1);
    kit.set_bounds(Rect { x0: 10.4, y0: 20.6, x1: 110.4, y1: 44.6 });
    for asks in [Asks::Click, Asks::Increment, Asks::Decrement, Asks::Focus, Asks::ShowContextMenu]
    {
        kit.add_action(asks);
    }
    kit.set_custom_actions(vec![CustomAction { id: 7, description: "Pin".into() }]);
    kit.set_labelled_by(vec![NodeId(3)]);
    kit.set_described_by(vec![NodeId(4)]);
    kit.set_controls(vec![NodeId(5)]);
    kit.set_details(vec![NodeId(6)]);
    kit.set_error_message(NodeId(7));
    kit.set_flow_to(vec![NodeId(8), NodeId(u64::MAX)]);
    let slider = written(kit);
    assert_eq!(
        (slider.name.as_str(), slider.value.as_str(), slider.description.as_str()),
        ("Volume", "40 percent", "Of the speakers")
    );
    assert_eq!(
        (slider.placeholder.as_str(), slider.reason.as_str()),
        ("None", "Muted by the system")
    );
    assert_eq!((slider.hint.as_str(), slider.language.as_str()), ("Control+Up", "de"));
    assert_eq!((slider.live, slider.level), (Some(Live::Polite), Some(3)));
    assert_eq!(
        slider.range,
        Some(Range { min: 0.0, max: 100.0, step: Some(5.0), now: Some(40.0) })
    );
    assert_eq!(
        (slider.set, slider.count, slider.columns),
        (Some([36, 1_000_000]), Some(12), Some(3))
    );
    assert_eq!(slider.cell, Some([5, 2]), "a row and a column are counted from 1");
    assert_eq!(slider.at, Some([10, 21, 100, 24]));
    assert_eq!(
        slider.actions,
        [Action::Press, Action::Increment, Action::Decrement, Action::ShowMenu],
        "the focus is every node's"
    );
    assert_eq!(slider.commands, [Command { id: "7".to_owned(), name: "Pin".to_owned() }]);
    let relations = slider.relations;
    assert_eq!(
        [relations.labeled_by, relations.described_by, relations.controls, relations.details],
        [[3], [4], [5], [6]]
    );
    assert_eq!((relations.error_message, relations.flows_to), (vec![7], vec![8]));
}

#[test]
fn a_value_that_is_not_a_number_leaves_the_range_out() {
    let mut kit = node(Kit::ProgressIndicator);
    kit.set_min_numeric_value(0.0);
    kit.set_max_numeric_value(1.0);
    kit.set_numeric_value(f64::NAN);
    assert_eq!(
        written(kit.clone()).range,
        Some(Range { min: 0.0, max: 1.0, step: None, now: None })
    );
    kit.set_max_numeric_value(f64::INFINITY);
    assert_eq!(written(kit).range, None);
}

/// A text of `lines` as runs: each line one run, but the first, which is
/// two joined by `next_on_line`; the first line ends with a hard break.
fn text(lines: &[&str]) -> Vec<(NodeId, KitNode)> {
    let mut label = node(Kit::Label);
    label.set_label(lines.concat());
    let mut runs = Vec::new();
    let mut add = |value: String, next: Option<NodeId>| {
        let id = NodeId((u64::try_from(runs.len()).unwrap() + 1) << 32 | 2);
        let mut run = node(Kit::TextRun);
        run.set_character_lengths(
            value.chars().map(|c| u8::try_from(c.len_utf8()).unwrap()).collect::<Vec<u8>>(),
        );
        run.set_value(value);
        if let Some(next) = next {
            run.set_next_on_line(next);
        }
        runs.push((id, run));
    };
    let (head, tail) = lines[0].split_at(3);
    add(head.to_owned(), Some(NodeId((2 << 32) | 2)));
    add(format!("{tail}\n"), None);
    for line in &lines[1..] {
        add((*line).to_owned(), None);
    }
    label.set_children(runs.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    let mut all = vec![(NodeId(2), label)];
    all.extend(runs);
    all
}

#[test]
fn text_runs_are_the_rows_of_their_text_with_its_selection() {
    let mut nodes = text(&["Hello world", "second row"]);
    let selection = TextSelection {
        anchor: TextPosition { node: NodeId((2 << 32) | 2), character_index: 2 },
        focus: TextPosition { node: NodeId((3 << 32) | 2), character_index: 6 },
    };
    nodes[0].1.set_text_selection(selection);
    let mut listener = listening();
    let update = sent(&mut listener, whole(nodes.clone())).unwrap();
    assert_eq!(update.nodes.len(), 2, "runs are no nodes of version 2");
    let label = &update.nodes[1];
    assert_eq!(label.lines, ["Hello world", "second row"]);
    assert!(label.children.is_empty());
    assert_eq!(
        label.selection,
        Some([0, 5, 1, 6]),
        "the second run starts at the row's sixth character"
    );
    assert_eq!(label.caret, Some([1, 6]));
    // A run that changes alone sends its text again, whole.
    let mut run = nodes[3].1.clone();
    run.set_value("Second row");
    let update = sent(&mut listener, changes(vec![(nodes[3].0, run)])).unwrap();
    assert_eq!(update.nodes.len(), 1);
    assert_eq!(update.nodes[0].lines, ["Hello world", "Second row"]);
}

#[test]
fn after_the_whole_tree_only_what_changed_is_sent() {
    let mut listener = listening();
    let (save, open) = (NodeId(2), NodeId(3));
    let named = |name: &str| {
        let mut button = node(Kit::Button);
        button.set_label(name);
        button
    };
    let first =
        sent(&mut listener, whole(vec![(save, named("Save")), (open, named("Open"))])).unwrap();
    assert_eq!((first.root, first.focus, first.nodes.len()), (Some(1), Some(1), 3));
    let later = sent(&mut listener, changes(vec![(open, named("Open…"))])).unwrap();
    assert_eq!((later.root, later.focus), (None, None), "neither the root nor the focus moved");
    assert_eq!(later.nodes.iter().map(|node| node.id).collect::<Vec<_>>(), [3]);
    assert_eq!(later.nodes[0].name, "Open…");
    assert!(listener.take(changes(Vec::new()), WHOLE_MOST).is_none(), "nothing changed");
    let focused = sent(&mut listener, TreeUpdate { focus: save, ..changes(Vec::new()) }).unwrap();
    assert_eq!((focused.focus, focused.nodes.len()), (Some(2), 0));
    // A node a parent no longer holds is gone, and an ask of it too.
    let mut window = node(Kit::Window);
    window.set_children(vec![save]);
    sent(&mut listener, changes(vec![(WINDOW, window)])).unwrap();
    assert!(listener.request(3, Reader::Press, "").is_none());
    assert!(listener.request(2, Reader::Press, "").is_some());
}

#[test]
fn what_the_reader_keeps_follows_the_changes_after_the_whole_tree() {
    let button = |name: &str| {
        let mut button = node(Kit::Button);
        button.set_label(name);
        button
    };
    let mut read = AsRead::default();
    read.apply(changes(vec![(NodeId(2), button("Save"))]));
    assert!(read.tree().root().is_none(), "it waits for the whole tree");
    read.apply(whole(vec![(NodeId(2), button("Save")), (NodeId(3), button("Close"))]));
    read.apply(changes(vec![(NodeId(2), button("Saved"))]));
    let name = |id| read.tree().node(id).map(|node| node.name.clone());
    assert_eq!((name(2).as_deref(), name(3).as_deref()), (Some("Saved"), Some("Close")));
}

#[test]
fn nobody_listening_is_sent_nothing_and_a_new_listener_waits_for_the_whole_tree() {
    let mut listener = Listener::default();
    let tree = || whole(vec![(NodeId(2), node(Kit::Button))]);
    assert!(listener.take(tree(), WHOLE_MOST).is_none(), "nobody listens");
    assert!(listener.listen(true, true));
    assert!(!listener.listen(true, false), "it listened already");
    assert!(listener.take(changes(vec![(NodeId(2), node(Kit::Label))]), WHOLE_MOST).is_none());
    assert!(sent(&mut listener, tree()).is_some_and(|update| update.root == Some(1)));
    assert!(listener.take(changes(vec![(NodeId(2), node(Kit::Label))]), WHOLE_MOST).is_some());
}

#[test]
fn the_stop_at_64_waiting_updates_starts_the_reader_over_with_the_whole_tree() {
    let mut listener = listening();
    let tree = || whole(vec![(NodeId(2), node(Kit::Button))]);
    let change = |role| changes(vec![(NodeId(2), node(role))]);
    sent(&mut listener, tree()).unwrap();
    for _ in 0..64 {
        assert!(listener.take(change(Kit::Label), WHOLE_MOST).is_some());
        assert!(listener.take(change(Kit::Button), WHOLE_MOST).is_some());
    }
    // windowd's `wanted` without the tree: 64 updates wait.
    assert!(listener.listen(false, false));
    assert!(listener.take(change(Kit::Label), WHOLE_MOST).is_none());
    assert!(listener.request(2, Reader::Press, "").is_none(), "nobody listens to ask");
    // The reader read them, and windowd wants the tree again.
    assert!(listener.listen(true, true));
    assert!(listener.take(change(Kit::Button), WHOLE_MOST).is_none(), "a change of a tree it lost");
    let again = sent(&mut listener, tree()).unwrap();
    assert_eq!((again.root, again.nodes.len()), (Some(1), 2));
}

#[test]
fn a_reader_that_stopped_and_began_between_two_looks_is_sent_the_whole_tree() {
    let mut listener = listening();
    let tree = || whole(vec![(NodeId(2), node(Kit::Button))]);
    sent(&mut listener, tree()).unwrap();
    assert!(listener.listen(true, true), "the app is told, though a reader listens as before");
    let change = changes(vec![(NodeId(2), node(Kit::Label))]);
    assert!(listener.take(change, WHOLE_MOST).is_none(), "a change of a tree the reader never had");
    let again = sent(&mut listener, tree()).unwrap();
    assert_eq!((again.root, again.nodes.len()), (Some(1), 2));
    // One that began and stopped again is not there to be told anything.
    assert!(listener.listen(false, true));
    assert!(!listener.listen(false, true));
}

#[test]
fn an_update_goes_in_pieces_of_256_kib_up_to_16_mib() {
    assert_eq!((PIECE_MOST, WHOLE_MOST), (262_144, 16 << 20));
    let bytes = vec![b' '; WHOLE_MOST];
    let (before, last) = pieces(&bytes);
    assert_eq!((before.len(), last.len()), (63, PIECE_MOST), "64 pieces, the last for `update`");
    assert!(before.iter().all(|piece| piece.len() == PIECE_MOST));
    let (before, last) = pieces(&bytes[..PIECE_MOST]);
    assert_eq!((before.len(), last.len()), (0, PIECE_MOST), "one piece is a plain update");
    let (before, last) = pieces(&bytes[..=PIECE_MOST]);
    assert_eq!((before.len(), last.len()), (1, 1));
}

#[test]
fn words_that_are_no_widget_s_are_said_and_are_no_node() {
    let mut listener = listening();
    sent(&mut listener, whole(vec![(NodeId(2), node(Kit::Button))])).unwrap();
    let says = |words: &str, live, id| {
        let mut window = node(Kit::Window);
        window.set_children([NodeId(2), id]);
        let mut said = node(Kit::Status);
        said.set_label(words);
        said.set_live(live);
        changes(vec![(WINDOW, window), (id, said)])
    };
    let of_no_widget = NodeId((1 << 32) | 1);
    for (live, now) in [(Heard::Polite, false), (Heard::Assertive, true)] {
        let update = sent(&mut listener, says("Copied", live, of_no_widget)).unwrap();
        assert_eq!(update.say, [Say { text: "Copied".to_owned(), now }]);
        assert_eq!(update.nodes.iter().map(|node| node.id).collect::<Vec<_>>(), [1]);
        assert_eq!(update.nodes[0].children, [2]);
    }
    let quiet = [says("", Heard::Polite, of_no_widget), says("Copied", Heard::Off, of_no_widget)];
    for update in quiet {
        assert_eq!(sent(&mut listener, update).unwrap().say, []);
    }
    // A live widget is sent as it is: the reader hears that it changed.
    let update = sent(&mut listener, says("3 files", Heard::Polite, NodeId(3))).unwrap();
    assert_eq!((update.say.len(), update.nodes[1].live), (0, Some(Live::Polite)));
}

#[test]
fn an_update_larger_than_its_limit_keeps_the_top_of_the_tree() {
    let named = |id: u32| {
        let mut item = reading::tree::Node { id, role: Role::Item, ..Default::default() };
        item.name = "x".repeat(1000);
        item
    };
    let update =
        Update { root: Some(1), nodes: (1..=400).map(named).collect(), ..Update::default() };
    let all = update.written();
    assert!(all.len() > PIECE_MOST);
    assert_eq!(
        fitted(update.clone(), all.len()),
        (all, Vec::new()),
        "an update that fits is whole"
    );
    let (bytes, left_out) = fitted(update, PIECE_MOST);
    let cut = Update::read(&bytes).unwrap();
    let kept = cut.written().len();
    assert!(kept <= PIECE_MOST && kept + 1100 > PIECE_MOST, "{kept} bytes");
    let ids: Vec<u32> = cut.nodes.iter().map(|node| node.id).collect();
    assert_eq!(ids, (1..=u32::try_from(ids.len()).unwrap()).collect::<Vec<_>>(), "the first nodes");
    assert_eq!(left_out, (u32::try_from(ids.len()).unwrap() + 1..=400).collect::<Vec<_>>());
    // A window server of version 1 takes one file, and its reader reads it.
    let mut listener = listening();
    let many: Vec<(NodeId, KitNode)> = (2..400)
        .map(|id| {
            let mut item = node(Kit::ListItem);
            item.set_label("y".repeat(1000));
            (NodeId(id), item)
        })
        .collect();
    let bytes = listener.take(whole(many), PIECE_MOST).unwrap();
    assert!(bytes.len() <= PIECE_MOST);
    assert!(Update::read(&bytes).is_some_and(|update| update.root == Some(1)));
}

#[test]
fn a_node_left_out_of_an_update_is_not_taken_as_the_reader_s() {
    let item = || {
        let mut item = node(Kit::ListItem);
        item.set_label("y".repeat(1000));
        item
    };
    let mut listener = listening();
    let many: Vec<(NodeId, KitNode)> = (2..400).map(|id| (NodeId(id), item())).collect();
    let bytes = listener.take(whole(many), PIECE_MOST).unwrap();
    let kept = Update::read(&bytes).unwrap().nodes.len();
    let (first_out, last_kept) = (u32::try_from(kept + 1).unwrap(), u32::try_from(kept).unwrap());
    assert!(first_out < 400, "the tree is cut");
    assert!(listener.request(last_kept, Reader::Focus, "").is_some(), "the reader has it");
    assert!(listener.request(first_out, Reader::Focus, "").is_none(), "the reader never had it");
    let again = sent(&mut listener, changes(vec![(NodeId(first_out.into()), item())])).unwrap();
    let ids: Vec<u32> = again.nodes.iter().map(|node| node.id).collect();
    assert_eq!(ids, [first_out], "its next change sends it");
    assert!(listener.request(first_out, Reader::Focus, "").is_some());
}

#[test]
fn the_reader_s_asks_are_accesskit_s_requests() {
    let mut nodes = text(&["Hello world", "second row"]);
    let mut slider = node(Kit::Slider);
    slider.set_custom_actions(vec![CustomAction { id: 4, description: "Pin".into() }]);
    nodes.push((NodeId(9), slider));
    let mut listener = listening();
    sent(&mut listener, whole(nodes)).unwrap();
    let asked = |node, action, argument: &str| {
        listener.request(node, action, argument).map(|request| {
            assert_eq!(
                (request.target_node, request.target_tree),
                (NodeId(node.into()), TreeId::ROOT)
            );
            (request.action, request.data)
        })
    };
    let plain = [
        (Reader::Focus, Asks::Focus),
        (Reader::Press, Asks::Click),
        (Reader::Show, Asks::ScrollIntoView),
        (Reader::Increment, Asks::Increment),
        (Reader::Decrement, Asks::Decrement),
        (Reader::Expand, Asks::Expand),
        (Reader::Collapse, Asks::Collapse),
        (Reader::ShowMenu, Asks::ShowContextMenu),
    ];
    for (reader, asks) in plain {
        assert_eq!(asked(9, reader, ""), Some((asks, None)));
    }
    let value = |data| Some((Asks::SetValue, Some(data)));
    assert_eq!(asked(9, Reader::SetValue, "37.5"), value(ActionData::NumericValue(37.5)));
    assert_eq!(asked(9, Reader::SetValue, "NaN"), value(ActionData::Value("NaN".into())));
    assert_eq!(asked(9, Reader::SetValue, "inf"), value(ActionData::Value("inf".into())));
    assert_eq!(
        asked(9, Reader::Run, "4"),
        Some((Asks::CustomAction, Some(ActionData::CustomAction(4))))
    );
    assert_eq!(asked(9, Reader::Run, "5"), None, "a command the node does not offer");
    assert_eq!(asked(9, Reader::Run, "pin"), None);
    let selection = |anchor: (u64, usize), focus: (u64, usize)| TextSelection {
        anchor: TextPosition { node: NodeId((anchor.0 << 32) | 2), character_index: anchor.1 },
        focus: TextPosition { node: NodeId((focus.0 << 32) | 2), character_index: focus.1 },
    };
    let selected = |data| Some((Asks::SetTextSelection, Some(ActionData::SetTextSelection(data))));
    assert_eq!(asked(2, Reader::SetSelection, "0 1 1 10"), selected(selection((1, 1), (3, 10))));
    assert_eq!(asked(2, Reader::SetSelection, "0 3 0 11"), selected(selection((1, 3), (2, 8))));
    for wrong in ["0 1 1 11", "0 1 2 0", "0 1 1", "a b c d", "0 1 1 -1"] {
        assert_eq!(asked(2, Reader::SetSelection, wrong), None, "{wrong}");
    }
    assert_eq!(asked(77, Reader::Press, ""), None, "no such node");
    assert_eq!(
        asked(9, Reader::SetValue, &"1".repeat(1025)),
        None,
        "longer than an argument may be"
    );
}
