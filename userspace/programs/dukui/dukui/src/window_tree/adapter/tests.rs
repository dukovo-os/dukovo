// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The adapter's tests: each of DukUI's roles and states reaches the tree a
//! reader keeps as section 17.8 names it, through AccessKit and the
//! headless platform; a text's lines are its runs, in pieces of at most
//! 255 characters; a selection is the bytes it covers.

use accesskit::{NodeId, TextPosition, TextSelection};
use dukui_platform::{Headless, Platform, WindowId, WindowOptions};
use dukui_text::{Fonts, Options, Shaper, TextStyle};
use reading::tree::{self, Tree};

use super::{Adapter, run_id};
use crate::Text;
use crate::access::{Action, Node, Role, State, TextRun};
use crate::layout::{Point, Rect, Size};
use crate::window_tree::access::AccessNode;
use crate::window_tree::env::Env;

/// The size of the tests' window.
const SIZE: Size = Size { width: 320.0, height: 200.0 };

/// Every role of DukUI's.
const ROLES: [Role; 58] = [
    Role::Window,
    Role::Dialog,
    Role::AlertDialog,
    Role::Pane,
    Role::Toolbar,
    Role::MenuBar,
    Role::StatusBar,
    Role::Navigation,
    Role::Menu,
    Role::MenuItem,
    Role::CheckMenuItem,
    Role::RadioMenuItem,
    Role::Separator,
    Role::Group,
    Role::Heading,
    Role::Label,
    Role::Link,
    Role::Image,
    Role::Button,
    Role::ToggleButton,
    Role::PopupButton,
    Role::CheckBox,
    Role::Switch,
    Role::RadioGroup,
    Role::RadioButton,
    Role::ComboBox,
    Role::Slider,
    Role::SpinButton,
    Role::ProgressBar,
    Role::Meter,
    Role::TextField,
    Role::SearchField,
    Role::PasswordField,
    Role::DateField,
    Role::TimeField,
    Role::Document,
    Role::List,
    Role::ListItem,
    Role::Grid,
    Role::GridCell,
    Role::Table,
    Role::Row,
    Role::Cell,
    Role::ColumnHeader,
    Role::RowHeader,
    Role::Tree,
    Role::TreeItem,
    Role::TabList,
    Role::Tab,
    Role::TabPanel,
    Role::Chart,
    Role::Video,
    Role::WebView,
    Role::Alert,
    Role::Status,
    Role::Tooltip,
    Role::Canvas,
    Role::GpuView,
];

fn with_role(role: Role) -> Node {
    let mut node = Node::default();
    node.set_role(role);
    node
}

/// A widget's node numbered `id`, with nothing within it.
fn leaf(id: u32, node: Node) -> AccessNode {
    AccessNode {
        id,
        path: vec![usize::try_from(id).unwrap()],
        node: node.into(),
        bounds: Rect::new(Point::new(2.0, 4.0), Size::new(30.0, 10.0)),
        offers: Vec::new(),
        sends: None,
        children: Vec::new(),
        part: None,
    }
}

/// A run of `text` whose characters are its code points and whose only
/// word starts at its start.
fn run(text: &str) -> TextRun {
    TextRun {
        text: text.to_owned(),
        rect: Rect::new(Point::new(2.0, 4.0), Size::new(30.0, 10.0)),
        character_ends: text.char_indices().map(|(at, code)| at + code.len_utf8()).collect(),
        word_starts: vec![0],
    }
}

/// The headless platform after a reader listening to its window was sent
/// the whole tree `nodes` make, with the focus on `focus`.
fn read(nodes: &[AccessNode], focus: Option<u32>) -> (Headless, WindowId) {
    let update = Adapter::new().update(nodes, ("Notes", SIZE), focus, &Env::for_tests());
    let mut platform = Headless::default();
    let window = platform
        .open(&WindowOptions {
            title: "Notes".into(),
            app_id: "org.example.notes".into(),
            size: dukui_platform::Size { width: 320, height: 200 },
            ..WindowOptions::default()
        })
        .unwrap();
    platform.listen(window, true);
    platform.access(window, update.expect("the first update holds the whole tree")).unwrap();
    (platform, window)
}

fn kept(platform: &Headless, window: WindowId) -> &Tree {
    platform.tree(window).expect("the window is open")
}

fn numbered(count: usize) -> impl Iterator<Item = u32> {
    (2..).take(count)
}

#[test]
fn every_role_reaches_the_reader_as_section_17_8_names_it() {
    let nodes: Vec<AccessNode> = ROLES
        .iter()
        .zip(numbered(ROLES.len()))
        .map(|(role, id)| leaf(id, with_role(*role)))
        .collect();
    let (platform, window) = read(&nodes, None);
    let tree = kept(&platform, window);
    assert_eq!(
        tree.root().map(|root| (root.role, root.name.as_str())),
        Some((tree::Role::Window, "Notes"))
    );
    for (role, id) in ROLES.iter().zip(numbered(ROLES.len())) {
        let name = format!("{role:?}");
        let expected = match name.as_str() {
            "CheckBox" => "Check",
            "RadioButton" => "Radio",
            "ProgressBar" => "Progress",
            "TextField" => "Field",
            "ListItem" => "Item",
            "TabList" => "Tabs",
            same => same,
        };
        let read = tree.node(id).map(|node| format!("{:?}", node.role));
        assert_eq!(read.as_deref(), Some(expected), "{name}");
    }
}

#[test]
fn every_state_reaches_the_reader() {
    use tree::State as Read;
    let cases = [
        (Role::CheckBox, State::Checked, Read::Checked),
        (Role::ToggleButton, State::Checked, Read::Pressed),
        (Role::CheckBox, State::Mixed, Read::Mixed),
        (Role::ListItem, State::Selected, Read::Selected),
        (Role::TreeItem, State::Expanded, Read::Expanded),
        (Role::TreeItem, State::Collapsed, Read::Collapsed),
        (Role::Button, State::Disabled, Read::Disabled),
        (Role::TextField, State::Invalid, Read::Invalid),
        (Role::List, State::Busy, Read::Busy),
    ];
    let mut nodes: Vec<AccessNode> = cases
        .iter()
        .zip(numbered(cases.len()))
        .map(|((role, state, _), id)| {
            let mut node = with_role(*role);
            node.set_state(*state);
            leaf(id, node)
        })
        .collect();
    let plain = u32::try_from(cases.len()).unwrap() + 2;
    nodes.push(leaf(plain, with_role(Role::CheckBox)));
    nodes.push(leaf(plain + 1, with_role(Role::PopupButton)));
    let (platform, window) = read(&nodes, Some(plain));
    let tree = kept(&platform, window);
    for ((_, state, expected), id) in cases.iter().zip(numbered(cases.len())) {
        assert_eq!(tree.node(id).unwrap().states, [*expected], "{state:?}");
    }
    assert!(tree.node(plain).unwrap().states.is_empty(), "a box not checked has no state");
    assert_eq!(tree.node(plain + 1).unwrap().states, [Read::HasPopup]);
    assert_eq!(tree.focus().map(|node| node.id), Some(plain), "the focus is the window's to say");
}

#[test]
fn a_node_s_words_value_level_reason_actions_and_commands_reach_the_reader() {
    let mut slider = with_role(Role::Slider);
    slider.set_name(Text::verbatim("Volume"));
    slider.set_description(Text::verbatim("How loud it plays"));
    slider.set_value_text(Text::verbatim("Half"));
    slider.set_value(5.0, 0.0..=10.0);
    slider.add_action(Action::Increment);
    slider.add_action(Action::Decrement);
    slider.add_command("player.mute", Text::verbatim("Mute"));
    let mut heading = with_role(Role::Heading);
    heading.set_name(Text::verbatim("Songs"));
    heading.set_heading_level(2);
    let mut play = with_role(Role::Button);
    play.set_name(Text::verbatim("Play"));
    play.set_disabled(Text::verbatim("Nothing to play"));
    let (platform, window) = read(&[leaf(2, slider), leaf(3, heading), leaf(4, play)], None);
    let tree = kept(&platform, window);

    let slider = tree.node(2).unwrap();
    assert_eq!(
        (slider.name.as_str(), slider.description.as_str(), slider.value.as_str()),
        ("Volume", "How loud it plays", "Half")
    );
    let range = slider.range.as_ref().unwrap();
    assert_eq!((range.min, range.max, range.now), (0.0, 10.0, Some(5.0)));
    for action in [tree::Action::Increment, tree::Action::Decrement] {
        assert!(slider.actions.contains(&action), "{action:?}");
    }
    let commands: Vec<&str> = slider.commands.iter().map(|command| command.name.as_str()).collect();
    assert_eq!(commands, ["Mute"]);
    assert_eq!(slider.at, Some([2, 4, 30, 10]));

    assert_eq!(tree.node(3).unwrap().level, Some(2));
    let play = tree.node(4).unwrap();
    assert_eq!(
        (play.states.as_slice(), play.reason.as_str()),
        (&[tree::State::Disabled][..], "Nothing to play")
    );
}

#[test]
fn the_reader_is_on_the_part_the_keyboard_works_on_while_its_widget_has_it() {
    let part = |id: u32, focused: bool| {
        let mut square = with_role(Role::Cell);
        if focused {
            square.set_state(State::Focused);
        }
        AccessNode { path: vec![2], part: Some(id.into()), ..leaf(id, square) }
    };
    let mut row = AccessNode { path: vec![2], part: Some(3), ..leaf(3, with_role(Role::Row)) };
    row.children = vec![part(4, false), part(5, true)];
    let mut board = leaf(2, with_role(Role::Group));
    board.children = vec![row];
    let nodes = [board, leaf(6, with_role(Role::Button))];
    let mut adapter = Adapter::new();
    let mut focus = |on| {
        let update = adapter.update(&nodes, ("Notes", SIZE), Some(on), &Env::for_tests());
        update.map(|update| update.focus)
    };
    assert_eq!(focus(2), Some(NodeId(5)));
    assert_eq!(focus(6), Some(NodeId(6)), "another widget has the keyboard");
}

#[test]
fn a_button_s_content_is_its_value_joined_in_reading_order() {
    let mut calendar = with_role(Role::Button);
    calendar.set_name(Text::verbatim("Open the calendar"));
    calendar.read_content_as_value();
    calendar.set_value_parts(vec![Text::verbatim("Calendar"), Text::verbatim("10:42 AM")]);
    let nodes = [leaf(2, calendar)];
    let update = Adapter::new().update(&nodes, ("Notes", SIZE), None, &Env::for_tests()).unwrap();
    let (_, sent) = update.nodes.iter().find(|(id, _)| *id == NodeId(2)).unwrap();
    assert_eq!(sent.value(), Some("Calendar, 10:42 AM"));
    let (platform, window) = read(&nodes, None);
    let read = kept(&platform, window).node(2).unwrap();
    assert_eq!(
        (read.name.as_str(), read.value.as_str()),
        ("Open the calendar", "Calendar, 10:42 AM")
    );
}

#[test]
fn a_line_of_more_than_255_characters_goes_in_runs_that_lead_on() {
    let long = "a".repeat(600);
    let mut field = with_role(Role::TextField);
    field.add_text_run(run(&long));
    field.add_text_run(run("b"));
    let nodes = [leaf(2, field)];
    let update = Adapter::new().update(&nodes, ("Notes", SIZE), None, &Env::for_tests()).unwrap();
    let sent = |index| {
        let id = run_id(2, index);
        update.nodes.iter().find(|(sent, _)| *sent == id).map(|(_, node)| node).unwrap()
    };
    let lengths: Vec<usize> = (0..4).map(|index| sent(index).character_lengths().len()).collect();
    assert_eq!(lengths, [255, 255, 90, 1]);
    assert_eq!(sent(0).word_starts(), [0]);
    assert!(sent(1).word_starts().is_empty());
    assert_eq!((sent(0).previous_on_line(), sent(0).next_on_line()), (None, Some(run_id(2, 1))));
    assert_eq!((sent(2).previous_on_line(), sent(2).next_on_line()), (Some(run_id(2, 1)), None));
    assert_eq!((sent(3).previous_on_line(), sent(3).next_on_line()), (None, None));

    let (platform, window) = read(&nodes, None);
    assert_eq!(kept(&platform, window).node(2).unwrap().lines, [long, "b".to_owned()]);
}

#[test]
fn a_character_of_more_than_255_bytes_is_cut_between_its_code_points() {
    let marked = format!("e{}", "\u{301}".repeat(200));
    let mut field = with_role(Role::TextField);
    field.add_text_run(TextRun { character_ends: vec![marked.len()], ..run(&marked) });
    let update =
        Adapter::new().update(&[leaf(2, field)], ("Notes", SIZE), None, &Env::for_tests()).unwrap();
    let (_, sent) = update.nodes.iter().find(|(id, _)| *id == run_id(2, 0)).unwrap();
    assert_eq!(sent.character_lengths(), [255, 146]);
    assert_eq!(sent.value(), Some(marked.as_str()));
}

#[test]
fn a_text_controls_selection_reaches_the_reader_as_places_in_its_runs() {
    let selected = |anchor, head| {
        let mut field = with_role(Role::TextField);
        field.add_text_run(run("héllo "));
        field.add_text_run(run("wörld"));
        field.set_text_selection(anchor, head);
        let update = Adapter::new()
            .update(&[leaf(2, field)], ("Notes", SIZE), None, &Env::for_tests())
            .unwrap();
        let (_, sent) = update.nodes.iter().find(|(id, _)| *id == NodeId(2)).unwrap();
        sent.text_selection().copied()
    };
    let at = |run, character_index| TextPosition { node: run, character_index };
    assert_eq!(
        selected(10, 1),
        Some(TextSelection { anchor: at(run_id(2, 1), 2), focus: at(run_id(2, 0), 1) }),
        "from the end of \"wö\" back to the end of \"h\""
    );
    assert_eq!(
        selected(7, 7),
        Some(TextSelection { anchor: at(run_id(2, 0), 6), focus: at(run_id(2, 0), 6) }),
        "a caret at a line's end stays on that line"
    );
    assert_eq!(selected(13, 13).map(|selection| selection.focus), Some(at(run_id(2, 1), 5)));
    assert_eq!(selected(14, 0), None, "past the end");
    assert_eq!(selected(2, 2), None, "inside a character");
}

#[test]
fn a_reader_s_selection_is_the_bytes_of_the_text_it_covers() {
    let mut field = with_role(Role::TextField);
    field.add_text_run(run("héllo "));
    field.add_text_run(run("wörld"));
    let mut other = with_role(Role::TextField);
    other.add_text_run(run("other"));
    let mut adapter = Adapter::new();
    adapter
        .update(&[leaf(2, field), leaf(3, other)], ("Notes", SIZE), None, &Env::for_tests())
        .unwrap();
    let at = |run, character_index| TextPosition { node: run, character_index };
    let selection = |anchor, focus| TextSelection { anchor, focus };
    let field = NodeId(2);
    assert_eq!(
        adapter.selection(field, &selection(at(run_id(2, 1), 2), at(run_id(2, 0), 1))),
        Some(1..10),
        "from the end of \"wö\" back to the end of \"h\""
    );
    assert_eq!(
        adapter.selection(field, &selection(at(run_id(2, 1), 5), at(run_id(2, 1), 5))),
        Some(13..13)
    );
    assert_eq!(
        adapter.selection(field, &selection(at(run_id(2, 0), 0), at(run_id(2, 1), 6))),
        None,
        "past the end"
    );
    assert_eq!(
        adapter.selection(field, &selection(at(run_id(3, 0), 0), at(run_id(2, 0), 0))),
        None,
        "another's text"
    );
}

#[test]
fn a_text_s_runs_are_the_lines_it_is_laid_in() {
    let text = "Hello world, and again";
    let laid = Shaper::new(Fonts::for_tests()).layout(
        text,
        &TextStyle::body(),
        &Options::default(),
        Some(60.0),
        1.0,
    );
    let runs = TextRun::lines(text, &laid, Point::new(4.0, 8.0));
    assert!(runs.len() > 1, "{runs:?}");
    assert_eq!(runs.len(), laid.lines().len());
    assert_eq!(runs.iter().map(|run| run.text.as_str()).collect::<String>(), text);
    let mut words = Vec::new();
    for (run, line) in runs.iter().zip(laid.lines()) {
        assert_eq!(run.text, text[line.range.clone()]);
        assert_eq!((run.rect.top(), run.rect.height()), (line.top + 8.0, line.height));
        assert!(run.rect.left() >= 4.0 && run.rect.width() > 0.0, "{run:?}");
        assert_eq!(run.character_ends.last(), Some(&run.text.len()));
        assert_eq!(run.character_ends.len(), run.text.chars().count());
        words.extend(run.word_starts.iter().map(|start| &run.text[*start..]));
    }
    assert_eq!(words.first().map(|word| &word[..5]), Some("Hello"));
    assert!(words.iter().any(|word| word.starts_with("again")), "{words:?}");
}

#[test]
fn what_is_said_is_a_live_node_as_urgent_as_asked() {
    use crate::access::Politeness;

    for (politeness, live) in [
        (Politeness::Polite, accesskit::Live::Polite),
        (Politeness::Assertive, accesskit::Live::Assertive),
    ] {
        let mut adapter = Adapter::new();
        adapter.say("Disk full".to_owned(), politeness);
        let update = adapter.update(&[], ("Editor", SIZE), None, &Env::for_tests()).unwrap();
        let (_, said) = update.nodes.last().unwrap();
        assert_eq!(said.live(), Some(live));
        assert_eq!(said.label(), Some("Disk full"));
    }
}

#[test]
fn a_dialog_with_a_new_root_is_sent_with_the_parts_that_are_as_before() {
    let (env, mut adapter) = (Env::for_tests(), Adapter::new());
    let mut tile = leaf(3, with_role(Role::Button));
    tile.part = Some(1);
    let framed = |role: Role| {
        let mut frame = leaf(2, with_role(role));
        frame.children = vec![tile.clone()];
        frame
    };
    let mut sent = |frame: AccessNode| {
        let update = adapter.update_dialog(&[frame], &[], ("Notes", true), None, &env);
        let mut ids: Vec<_> = update.expect("a change").nodes.iter().map(|(id, _)| id.0).collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(sent(framed(Role::Dialog)), [2, 3]);
    assert_eq!(sent(framed(Role::Group)), [2, 3, super::dialog_root().0]);
}
