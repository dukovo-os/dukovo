// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a node of the screen reader's tree is named to a developer, in the
//! inspector and in a test's failure.

use std::fmt::Write as _;

use reading::tree::{Node, Role as Reader, State};

use crate::access::Role;

/// Each of DukUI's roles, and the role the screen reader reads it as: what
/// the adapter's AccessKit role and the platform's reading of it make of
/// it. No two of DukUI's roles read the same.
pub(crate) const ROLES: [(Role, Reader); 58] = [
    (Role::Window, Reader::Window),
    (Role::Dialog, Reader::Dialog),
    (Role::AlertDialog, Reader::AlertDialog),
    (Role::Pane, Reader::Pane),
    (Role::Toolbar, Reader::Toolbar),
    (Role::MenuBar, Reader::MenuBar),
    (Role::StatusBar, Reader::StatusBar),
    (Role::Navigation, Reader::Navigation),
    (Role::Menu, Reader::Menu),
    (Role::MenuItem, Reader::MenuItem),
    (Role::CheckMenuItem, Reader::CheckMenuItem),
    (Role::RadioMenuItem, Reader::RadioMenuItem),
    (Role::Separator, Reader::Separator),
    (Role::Group, Reader::Group),
    (Role::Heading, Reader::Heading),
    (Role::Label, Reader::Label),
    (Role::Link, Reader::Link),
    (Role::Image, Reader::Image),
    (Role::Button, Reader::Button),
    (Role::ToggleButton, Reader::ToggleButton),
    (Role::PopupButton, Reader::PopupButton),
    (Role::CheckBox, Reader::Check),
    (Role::Switch, Reader::Switch),
    (Role::RadioGroup, Reader::RadioGroup),
    (Role::RadioButton, Reader::Radio),
    (Role::ComboBox, Reader::ComboBox),
    (Role::Slider, Reader::Slider),
    (Role::SpinButton, Reader::SpinButton),
    (Role::ProgressBar, Reader::Progress),
    (Role::Meter, Reader::Meter),
    (Role::TextField, Reader::Field),
    (Role::SearchField, Reader::SearchField),
    (Role::PasswordField, Reader::PasswordField),
    (Role::DateField, Reader::DateField),
    (Role::TimeField, Reader::TimeField),
    (Role::Document, Reader::Document),
    (Role::List, Reader::List),
    (Role::ListItem, Reader::Item),
    (Role::Grid, Reader::Grid),
    (Role::GridCell, Reader::GridCell),
    (Role::Table, Reader::Table),
    (Role::Row, Reader::Row),
    (Role::Cell, Reader::Cell),
    (Role::ColumnHeader, Reader::ColumnHeader),
    (Role::RowHeader, Reader::RowHeader),
    (Role::Tree, Reader::Tree),
    (Role::TreeItem, Reader::TreeItem),
    (Role::TabList, Reader::Tabs),
    (Role::Tab, Reader::Tab),
    (Role::TabPanel, Reader::TabPanel),
    (Role::Chart, Reader::Chart),
    (Role::Video, Reader::Video),
    (Role::WebView, Reader::WebView),
    (Role::Alert, Reader::Alert),
    (Role::Status, Reader::Status),
    (Role::Tooltip, Reader::Tooltip),
    (Role::Canvas, Reader::Canvas),
    (Role::GpuView, Reader::GpuView),
];

/// The role the screen reader reads `role` as.
pub(crate) fn reader_role(role: Role) -> Reader {
    ROLES.iter().find(|(ours, _)| *ours == role).map_or(Reader::Unknown, |(_, read)| *read)
}

/// How a failure names the role the screen reader read: as DukUI's role
/// it comes from, or as the reader's own when no role of DukUI's reads so.
pub(crate) fn role_name(read: Reader) -> String {
    match ROLES.iter().find(|(_, theirs)| *theirs == read) {
        Some((role, _)) => format!("Role::{role:?}"),
        None => format!("a node read as {read:?}"),
    }
}

/// `text` as a person reads it: without Fluent's direction marks around
/// arguments (U+2068 and U+2069), and with the no-break spaces of
/// formatting (U+00A0 and U+202F) as plain spaces.
pub(crate) fn as_read(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
        .map(|c| if matches!(c, '\u{a0}' | '\u{202f}') { ' ' } else { c })
        .collect()
}

/// A node as a failure names it: its role, its name, and its value or
/// place when it has one.
pub(crate) fn described(node: &Node) -> String {
    let mut out = role_name(node.role);
    let name = as_read(&node.name);
    if !name.is_empty() {
        let _ = write!(out, " {name:?}");
    }
    if !node.value.is_empty() {
        let _ = write!(out, ", value {:?}", as_read(&node.value));
    }
    if node.is(State::Disabled) {
        out.push_str(", disabled");
    }
    out
}
