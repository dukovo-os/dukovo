// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Nodes that come to an app already in the reader's words, as those of a
//! web page do, made AccessKit's again to stand among the window's own.
//!
//! It is what [`Described::written`](super::Described) does, the other way
//! round: what a node of version 2 says comes out of the window's update as
//! it went in. Its number, its place, its text's rows and what it names of
//! other nodes are the window's to give, so they are left out here.

use accesskit::{
    Action as Asks, HasPopup, Invalid, Live as Heard, Node as KitNode, Role as Kit, Toggled,
};
use reading::tree::{Action, Live, Node, Role, State};

/// What sets one thing of a node.
type Sets<T> = fn(&mut KitNode, T);

/// AccessKit's node that says what `node` does.
#[must_use]
pub fn grafted(node: &Node) -> KitNode {
    let mut kit = KitNode::new(kit_of(node.role));
    let texts: [(&str, Sets<String>); 7] = [
        (&node.name, KitNode::set_label),
        (&node.value, KitNode::set_value),
        (&node.hint, KitNode::set_keyboard_shortcut),
        (&node.description, KitNode::set_description),
        (&node.placeholder, KitNode::set_placeholder),
        (&node.reason, KitNode::set_state_description),
        (&node.language, KitNode::set_language),
    ];
    for (text, set) in texts {
        if !text.is_empty() {
            set(&mut kit, text.to_owned());
        }
    }
    let numbers: [(Option<u32>, Sets<usize>); 7] = [
        (node.level, KitNode::set_level),
        (node.set.map(|[at, _]| at), KitNode::set_position_in_set),
        (node.set.map(|[_, of]| of), KitNode::set_size_of_set),
        (node.count, KitNode::set_row_count),
        (node.columns, KitNode::set_column_count),
        // The reader counts them from 1.
        (node.cell.and_then(|[row, _]| row.checked_sub(1)), KitNode::set_row_index),
        (node.cell.and_then(|[_, column]| column.checked_sub(1)), KitNode::set_column_index),
    ];
    for (number, set) in numbers {
        if let Some(number) = number.and_then(|number| usize::try_from(number).ok()) {
            set(&mut kit, number);
        }
    }
    if let Some(range) = node.range {
        kit.set_min_numeric_value(range.min);
        kit.set_max_numeric_value(range.max);
        if let Some(step) = range.step {
            kit.set_numeric_value_step(step);
        }
        if let Some(now) = range.now {
            kit.set_numeric_value(now);
        }
    }
    match node.live {
        Some(Live::Assertive) => kit.set_live(Heard::Assertive),
        Some(Live::Polite | Live::Unknown) => kit.set_live(Heard::Polite),
        None => {}
    }
    if matches!(
        node.role,
        Role::Check
            | Role::Switch
            | Role::Radio
            | Role::ToggleButton
            | Role::CheckMenuItem
            | Role::RadioMenuItem
    ) {
        kit.set_toggled(Toggled::False);
    }
    if node.role == Role::PopupButton {
        kit.set_has_popup(HasPopup::Menu);
    }
    node.states.iter().for_each(|state| set_state(&mut kit, *state));
    kit.add_action(Asks::ScrollIntoView);
    for action in &node.actions {
        match action {
            Action::Focus => kit.add_action(Asks::Focus),
            Action::Press => kit.add_action(Asks::Click),
            Action::Show => kit.add_action(Asks::ScrollIntoView),
            Action::SetValue => kit.add_action(Asks::SetValue),
            Action::Increment => kit.add_action(Asks::Increment),
            Action::Decrement => kit.add_action(Asks::Decrement),
            Action::Expand => kit.add_action(Asks::Expand),
            Action::Collapse => kit.add_action(Asks::Collapse),
            Action::SetSelection => kit.add_action(Asks::SetTextSelection),
            Action::ShowMenu => kit.add_action(Asks::ShowContextMenu),
            Action::Unknown => {}
        }
    }
    kit
}

fn set_state(kit: &mut KitNode, state: State) {
    match state {
        State::Disabled => kit.set_disabled(),
        State::Checked | State::Pressed => kit.set_toggled(Toggled::True),
        State::Mixed => kit.set_toggled(Toggled::Mixed),
        State::Selected => kit.set_selected(true),
        State::Expanded => kit.set_expanded(true),
        State::Collapsed => kit.set_expanded(false),
        State::Busy => kit.set_busy(),
        State::Invalid => kit.set_invalid(Invalid::True),
        State::Required => kit.set_required(),
        State::ReadOnly => kit.set_read_only(),
        State::Modal => kit.set_modal(),
        State::Visited => kit.set_visited(),
        State::HasPopup => kit.set_has_popup(HasPopup::Menu),
        State::Multiselectable => kit.set_multiselectable(),
        // The kind of the node says these two.
        State::Multiline => kit.set_role(Kit::MultilineTextInput),
        State::Protected => kit.set_role(Kit::PasswordInput),
        // They are about windows and rows of the system's own.
        State::Minimized
        | State::Elevated
        | State::NamesItself
        | State::ReadAsOne
        | State::Unknown => {}
    }
}

/// The kind that [`role_of`](super::role_of) reads as `role`.
fn kit_of(role: Role) -> Kit {
    match role {
        Role::Window => Kit::Window,
        Role::Pane => Kit::Pane,
        Role::Label => Kit::Label,
        Role::Button | Role::ToggleButton | Role::PopupButton => Kit::Button,
        Role::Check => Kit::CheckBox,
        Role::Radio => Kit::RadioButton,
        Role::Field => Kit::TextInput,
        Role::Text => Kit::Paragraph,
        Role::Terminal => Kit::Terminal,
        Role::List => Kit::List,
        Role::Item => Kit::ListItem,
        Role::Menu => Kit::Menu,
        Role::MenuItem => Kit::MenuItem,
        Role::Tabs => Kit::TabList,
        Role::Tab => Kit::Tab,
        Role::Dialog => Kit::Dialog,
        Role::Alert => Kit::Alert,
        Role::Status => Kit::Status,
        Role::Image => Kit::Image,
        Role::Link => Kit::Link,
        Role::Progress => Kit::ProgressIndicator,
        Role::Slider => Kit::Slider,
        Role::AlertDialog => Kit::AlertDialog,
        Role::Toolbar => Kit::Toolbar,
        Role::MenuBar => Kit::MenuBar,
        Role::StatusBar => Kit::ContentInfo,
        Role::Navigation => Kit::Navigation,
        Role::CheckMenuItem => Kit::MenuItemCheckBox,
        Role::RadioMenuItem => Kit::MenuItemRadio,
        Role::Heading => Kit::Heading,
        Role::Switch => Kit::Switch,
        Role::RadioGroup => Kit::RadioGroup,
        Role::ComboBox => Kit::ComboBox,
        Role::SpinButton => Kit::SpinButton,
        Role::Meter => Kit::Meter,
        Role::SearchField => Kit::SearchInput,
        Role::PasswordField => Kit::PasswordInput,
        Role::DateField => Kit::DateInput,
        Role::TimeField => Kit::TimeInput,
        Role::Document => Kit::Document,
        Role::Grid => Kit::Grid,
        Role::GridCell => Kit::GridCell,
        Role::Table => Kit::Table,
        Role::Row => Kit::Row,
        Role::Cell => Kit::Cell,
        Role::ColumnHeader => Kit::ColumnHeader,
        Role::RowHeader => Kit::RowHeader,
        Role::Tree => Kit::Tree,
        Role::TreeItem => Kit::TreeItem,
        Role::TabPanel => Kit::TabPanel,
        Role::Chart => Kit::GraphicsDocument,
        Role::Video => Kit::Video,
        Role::WebView => Kit::WebView,
        Role::Tooltip => Kit::Tooltip,
        Role::Canvas => Kit::Canvas,
        Role::GpuView => Kit::EmbeddedObject,
        Role::Separator => Kit::Splitter,
        // What a later version of the page's engine says is read by its name.
        Role::Group | Role::Unknown => Kit::Group,
    }
}

#[cfg(test)]
mod tests {
    use accesskit::{NodeId, TreeId, TreeInfo, TreeUpdate};
    use reading::tree::{Range, Tree, Update};

    use super::super::as_read;
    use super::*;

    /// `node` as the reader has it once it went through a window.
    fn through(node: &Node) -> Node {
        let id = NodeId(node.id.into());
        let tree: Tree = as_read(TreeUpdate {
            nodes: vec![(id, grafted(node))],
            tree: Some(TreeInfo::new(id)),
            tree_id: TreeId::ROOT,
            focus: id,
        });
        tree.root().expect("the node").clone()
    }

    fn told(json: &str) -> Node {
        let update = format!(r#"{{"root":7,"nodes":[{json}]}}"#);
        let mut tree = Tree::default();
        tree.apply(Update::read(update.as_bytes()).expect("an update"));
        tree.root().expect("the node").clone()
    }

    #[test]
    fn every_role_a_page_has_comes_out_as_it_went_in() {
        let roles = "window pane label button check radio field text list item menu menu-item tabs \
                     tab dialog alert status image link progress slider alert-dialog toolbar \
                     menu-bar navigation check-menu-item radio-menu-item heading toggle-button \
                     popup-button switch radio-group combo-box spin-button meter search-field \
                     password-field date-field time-field document grid grid-cell table row cell \
                     column-header row-header tree tree-item tab-panel chart video web-view \
                     tooltip canvas separator group status-bar gpu-view terminal";
        for role in roles.split_whitespace() {
            let node = told(&format!(r#"{{"id":7,"role":"{role}","name":"Here"}}"#));
            assert_ne!(node.role, Role::Unknown, "{role} is no role");
            assert_eq!(through(&node).role, node.role, "{role}");
        }
    }

    #[test]
    fn what_a_node_says_is_all_there_after_it_went_through_a_window() {
        let node = told(
            r#"{"id":7,"role":"cell","name":"Name","value":"Value","hint":"Alt+N",
                "description":"More","placeholder":"Type here","reason":"Why","language":"fr",
                "states":["disabled","selected","expanded","busy","invalid","required",
                          "read-only","modal","visited","has-popup","multiselectable"],
                "level":3,"set":[2,9],"count":40,"columns":5,"cell":[4,1],"live":"assertive",
                "range":{"min":1.0,"max":9.0,"step":0.5,"now":3.0},
                "actions":["press","set-value","increment","decrement","collapse",
                           "set-selection","show-menu"]}"#,
        );
        assert_eq!(through(&node), node);
    }

    #[test]
    fn a_check_box_that_is_not_checked_has_no_state() {
        let node = told(r#"{"id":7,"role":"check","name":"Remember me"}"#);
        assert!(grafted(&node).toggled().is_some());
        assert_eq!(through(&node), node);
    }

    #[test]
    fn a_range_with_no_step_and_no_value_says_neither() {
        let node = told(r#"{"id":7,"role":"progress","range":{"min":0.0,"max":1.0}}"#);
        let range = through(&node).range;
        assert_eq!(range, Some(Range { min: 0.0, max: 1.0, step: None, now: None }));
    }
}
