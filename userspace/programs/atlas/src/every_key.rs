// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window of every key, which Ctrl+? opens. It is made from the
//! commands of Atlas that have a key, so a command that gets one is in it
//! without a word here; only where each stands, and a shorter name for
//! some, is said here.

use dukui::TextStyle;
use dukui::access::{Node, Role};
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::Token;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, TextLayout,
    UpdateCx, Widget,
};
use file_kit::menus::Does;

use crate::commands::AtlasCommand;
use crate::look::{Ground, ground};

/// The size the window opens at, in points.
const SIZE: (f64, f64) = (1040.0, 670.0);
/// How small it can be made: one column still reads.
const LEAST: (f64, f64) = (420.0, 320.0);
/// How wide a column is at least.
const COLUMN: f64 = 300.0;
/// How wide the field to find in is.
const FIND: f64 = 260.0;

/// The window of every key.
#[derive(Default)]
pub struct EveryKey {
    /// What is typed to find a key or a command.
    find: String,
    /// The lines that are left: the group of each, and its place in it.
    found: Option<Vec<(Group, usize)>>,
}

/// What can be done in the window.
#[derive(Commands)]
#[commands(prefix = "atlas-keys")]
pub enum KeysCommand {
    /// Closes the window.
    #[command(not_scriptable, shortcut = "Escape")]
    Close,
    /// Something was typed to find.
    #[command(internal)]
    Find {
        /// What the field holds.
        #[value]
        value: String,
    },
}

/// The groups, in the order in which they fill the columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Going,
    Windows,
    Opening,
    Changing,
    Choosing,
    Looking,
}

/// The columns, from the start of the window, with the groups in each.
const COLUMNS: [[Group; 2]; 3] = [
    [Group::Going, Group::Windows],
    [Group::Opening, Group::Changing],
    [Group::Choosing, Group::Looking],
];

impl Group {
    fn title(self) -> Text {
        match self {
            Group::Going => t!("atlas-keys-going"),
            Group::Windows => t!("atlas-keys-windows"),
            Group::Opening => t!("atlas-keys-opening"),
            Group::Changing => t!("atlas-keys-changing"),
            Group::Choosing => t!("atlas-keys-choosing"),
            Group::Looking => t!("atlas-keys-looking"),
        }
    }

    /// The group of the command that does `does`. None for one that has
    /// no key.
    fn of(does: &Does) -> Option<Group> {
        use Does as D;
        Some(match does {
            D::Back | D::Forward | D::Up | D::Home | D::EditPath | D::Search | D::Connect => {
                Group::Going
            }
            D::NewWindow
            | D::NewTab
            | D::CloseTab
            | D::Reopen
            | D::NextTab
            | D::TabBefore
            | D::TwoSides
            | D::OtherSide
            | D::EveryKey => Group::Windows,
            D::Open | D::OpenInTab | D::OpenInWindow | D::Preview | D::Properties | D::ShowMenu => {
                Group::Opening
            }
            D::Cut
            | D::Copy
            | D::Paste
            | D::CopyPath
            | D::Duplicate
            | D::NewFolder
            | D::Rename
            | D::Trash
            | D::DeleteForGood
            | D::Undo
            | D::Redo => Group::Changing,
            D::SelectAll | D::SelectOthers | D::SelectByName => Group::Choosing,
            D::Look(_)
            | D::Larger
            | D::Smaller
            | D::UsualSize
            | D::ShowHidden
            | D::Sidebar
            | D::Details
            | D::PreviewPane
            | D::FullScreen
            | D::ReadAgain => Group::Looking,
            _ => return None,
        })
    }
}

/// One line of the window: a command, or a few that belong together, or none
/// for what typing does.
#[derive(Debug)]
struct Row {
    words: Text,
    commands: Vec<Does>,
}

/// The line that `does` shares with others, if it does.
fn shared(does: &Does) -> Option<Text> {
    Some(match does {
        Does::Cut | Does::Copy | Does::Paste => t!("atlas-keys-cut-copy-paste"),
        Does::Undo | Does::Redo => t!("atlas-keys-undo-redo"),
        Does::Larger | Does::Smaller => t!("atlas-keys-larger-smaller"),
        Does::Look(_) => t!("atlas-keys-views"),
        _ => return None,
    })
}

/// The words of a line of one command: shorter than the command's own
/// where the group says the rest.
fn words(does: &Does) -> Text {
    match does {
        Does::EditPath => t!("atlas-keys-address"),
        Does::CloseTab => t!("atlas-keys-close-tab"),
        Does::Reopen => t!("atlas-keys-reopen"),
        Does::OpenInTab => t!("atlas-keys-in-tab"),
        Does::OpenInWindow => t!("atlas-keys-in-window"),
        Does::ShowMenu => t!("atlas-keys-menu"),
        Does::Connect => t!("atlas-network-connect"),
        Does::CopyPath => t!("atlas-keys-copy-path"),
        Does::NewFolder => t!("atlas-keys-new-folder"),
        Does::Rename => t!("atlas-keys-rename"),
        Does::Trash => t!("atlas-keys-trash"),
        Does::DeleteForGood => t!("atlas-keys-delete"),
        Does::SelectAll => t!("atlas-keys-all"),
        Does::SelectOthers => t!("atlas-keys-others"),
        Does::SelectByName => t!("atlas-keys-by-name"),
        _ => own_words(does),
    }
}

/// What the command itself is called.
fn own_words(does: &Does) -> Text {
    AtlasCommand::Key(does.clone()).message().unwrap_or_else(|| Text::verbatim(does.command()))
}

/// The lines of `group`, made from the commands that have a key.
fn rows(group: Group) -> Vec<Row> {
    let mut commands: Vec<Does> = AtlasCommand::keyed()
        .filter_map(|command| match command {
            AtlasCommand::Key(does) => Some(does),
            _ => None,
        })
        .filter(|does| Group::of(does) == Some(group))
        .collect();
    // The views come first where they are.
    commands.sort_by_key(|does| !matches!(does, Does::Look(_)));
    let mut rows: Vec<Row> = Vec::new();
    for does in commands {
        let words = shared(&does).unwrap_or_else(|| words(&does));
        match rows.iter_mut().find(|row| row.words == words) {
            Some(row) => row.commands.push(does),
            None => rows.push(Row { words, commands: vec![does] }),
        }
    }
    if group == Group::Going {
        rows.push(Row { words: t!("atlas-keys-to-name"), commands: Vec::new() });
    }
    rows
}

/// Whether what was typed, `find`, is in a line that says `words` and has
/// these keys. A key is found however its parts are spaced.
fn fits(find: &str, words: &[String], keys: &[&str]) -> bool {
    let find = find.trim().to_lowercase();
    let close = |key: &str| key.to_lowercase().replace(' ', "");
    words.iter().any(|words| words.to_lowercase().contains(&find))
        || keys.iter().any(|key| close(key).contains(&close(&find)))
}

impl Row {
    fn keys(&self) -> impl Iterator<Item = &'static str> {
        self.commands.iter().flat_map(|does| does.keys().iter().copied())
    }

    fn view(&self) -> Element<KeysCommand> {
        let cap = |key: &str| cap(Text::data(key));
        let caps: Vec<Element<KeysCommand>> =
            if self.commands.len() > 2 && matches!(self.commands[0], Does::Look(_)) {
                // Nine keys in a run are said by their ends.
                let first = self.keys().next().unwrap_or_default();
                let last =
                    self.keys().last().and_then(|key| key.rsplit('+').next()).unwrap_or_default();
                let to = text(t!("atlas-keys-to")).caption().into_element();
                vec![cap(first).key(0), to.key(1), cap(last).key(2)]
            } else if self.commands.is_empty() {
                vec![self::cap(t!("atlas-keys-letter"))]
            } else {
                self.keys().enumerate().map(|(at, key)| cap(key).key(at)).collect()
            };
        let line = row![
            text(self.words.clone()).into_element().width(Length::Fill),
            row(caps).spacing(Space::Tight),
        ]
        .spacing(Space::Related)
        .align(Align::Center);
        col![line.padding(Inset::vertical(2.5)), rule()].spacing(0.0)
    }
}

/// A key in a small box, with its parts together as a person says them:
/// DukUI's caps are one for each part, which runs two keys of a command
/// into one another.
fn cap(words: Text) -> Element<KeysCommand> {
    <Cap as Widget<KeysCommand>>::element_with(words, [])
}

/// Room between a cap's edge and its words, across and down.
const CAP_PADDING: (f64, f64) = (5.0, 1.0);

struct Cap {
    words: Text,
    laid: Option<TextLayout>,
}

impl Widget<KeysCommand> for Cap {
    type Element = Text;

    fn build(words: &Text, _cx: &mut BuildCx<'_>) -> Self {
        Cap { words: words.clone(), laid: None }
    }

    fn update(&mut self, words: &Text, cx: &mut UpdateCx<'_>) {
        if self.words != *words {
            self.words = words.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let laid = cx.layout_text(&cx.words(&self.words), &TextStyle::caption(), None);
        let size =
            Size::new(laid.width() + 2.0 * CAP_PADDING.0, laid.height() + 2.0 * CAP_PADDING.1);
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
        painter.fill(&edge, cx.color(Token::Pane));
        painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
        let at = Point::new(bounds.left() + CAP_PADDING.0, bounds.top() + CAP_PADDING.1);
        cx.draw_text(painter, laid, at, cx.color(Token::Muted));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, KeysCommand>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Label);
        node.set_name(self.words.clone());
    }
}

/// A line under a row.
fn rule() -> Element<KeysCommand> {
    canvas::<KeysCommand>(|painter, cx| {
        let color = cx.color(Token::Border);
        let all = Rect::new(Point::new(0.0, 0.0), cx.size());
        painter.fill(&all, color);
    })
    .width(Length::Fill)
    .height(Length::Fixed(1.0))
}

impl EveryKey {
    /// The window, which is there once however often it is asked for.
    pub fn window() -> Window<EveryKey> {
        Window::new(EveryKey::default())
            .size(SIZE.0, SIZE.1)
            .min_size(LEAST.0, LEAST.1)
            .unique("atlas.every-key")
    }

    /// The lines of `group` that fit what was typed.
    fn shown(&self, group: Group) -> Vec<Row> {
        let rows = rows(group).into_iter().enumerate();
        let left = |at| self.found.as_ref().is_none_or(|found| found.contains(&(group, at)));
        rows.filter(|(at, _)| left(*at)).map(|(_, row)| row).collect()
    }

    /// The lines that have `find` in them, in their words or their keys.
    fn search(find: &str, words_of: impl Fn(&Text) -> String) -> Vec<(Group, usize)> {
        let fits = |row: &Row| {
            let own = row.commands.iter().map(own_words);
            let said: Vec<String> =
                own.chain([row.words.clone()]).map(|words| words_of(&words)).collect();
            let keys: Vec<&str> = row.keys().collect();
            fits(find, &said, &keys)
        };
        let in_group = |&group: &Group| {
            let rows = rows(group).into_iter().enumerate();
            rows.filter(|(_, row)| fits(row)).map(move |(at, _)| (group, at)).collect::<Vec<_>>()
        };
        COLUMNS.iter().flatten().flat_map(in_group).collect()
    }

    fn columns(&self) -> Element<KeysCommand> {
        let columns = COLUMNS.iter().enumerate().filter_map(|(at, column)| {
            let groups = column.iter().enumerate().filter_map(|(at, &group)| {
                let rows = self.shown(group);
                let title = text(group.title()).group_header();
                let lines = rows.iter().enumerate().map(|(at, row)| row.view().key(at));
                (!rows.is_empty())
                    .then(|| col![title, col(lines).spacing(0.0)].spacing(Space::Tight).key(at))
            });
            let groups: Vec<_> = groups.collect();
            (!groups.is_empty()).then(|| col(groups).spacing(12.0).key(at))
        });
        let columns: Vec<_> = columns.collect();
        if columns.is_empty() {
            return text(t!("atlas-keys-none")).into_element();
        }
        grid_auto(COLUMN, columns).spacing(26.0)
    }
}

impl Component for EveryKey {
    type Command = KeysCommand;

    fn view(&self) -> Element<KeysCommand> {
        let title = t!("atlas-keys-title");
        let find = text_field(&self.find, |value| KeysCommand::Find { value })
            .placeholder(t!("atlas-keys-search"))
            .into_element()
            .accessible_name(t!("atlas-keys-search"))
            .width(Length::Fixed(FIND));
        let head = row![text(title.clone()).heading().width(Length::Fill), find]
            .spacing(Space::Related)
            .align(Align::Center);
        let foot = row![
            text(t!("atlas-keys-made")).caption().into_element().width(Length::Fill),
            button(KeysCommand::Close).primary(),
        ]
        .spacing(Space::Related)
        .align(Align::Center);
        let body = self.columns().padding(Inset::vertical(14.0).horizontal(18.0));
        col![
            ground(Ground::Head, head.padding(Inset::vertical(12.0).horizontal(18.0)))
                .width(Length::Fill),
            scroll(body).into_element().height(Length::Fill).width(Length::Fill),
            ground(Ground::Foot, foot.padding(Inset::vertical(9.0).horizontal(13.0)))
                .width(Length::Fill),
        ]
        .window_title(title)
    }

    fn run(&mut self, command: KeysCommand, cx: &mut Cx<EveryKey>) {
        match command {
            KeysCommand::Close => cx.close_window(),
            KeysCommand::Find { value } => {
                self.found = (!value.trim().is_empty())
                    .then(|| EveryKey::search(&value, |words| cx.words(words)));
                self.find = value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use dukui::Commands;
    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::{COLUMNS, EveryKey, fits, rows};
    use crate::commands::AtlasCommand;

    #[test]
    fn every_command_with_a_key_is_in_exactly_one_group() {
        let mut times: HashMap<&str, usize> = HashMap::new();
        for group in COLUMNS.iter().flatten() {
            for does in rows(*group).iter().flat_map(|row| &row.commands) {
                *times.entry(does.command()).or_default() += 1;
            }
        }
        let mut keyed = 0;
        for command in AtlasCommand::keyed() {
            assert_eq!(times.get(command.id()), Some(&1), "{}", command.id());
            keyed += 1;
        }
        assert_eq!(times.len(), keyed);
    }

    #[test]
    fn a_key_or_a_part_of_the_words_is_found() {
        let words = ["The folder above".to_owned()];
        assert!(fits("FOLDER", &words, &["Alt+Up"]));
        assert!(fits("alt + up", &words, &["Alt+Up"]));
        assert!(!fits("ctrl", &words, &["Alt+Up"]));
    }

    fn window() -> TestApp {
        TestApp::showing(EveryKey::default())
    }

    #[test]
    fn typing_leaves_the_lines_that_fit() {
        let mut app = window();
        app.expect(Role::Heading, "Every key in Atlas");
        app.expect(Role::Label, "The folder above");
        app.expect(Role::Label, "Cut, copy, paste");
        app.expect(Role::Label, "Go to a name");
        app.click(Role::TextField, "Find a key or a command");
        app.type_text("paste");
        app.expect(Role::Label, "Cut, copy, paste");
        app.expect_none(Role::Label, "The folder above");
        app.type_text("zzz");
        app.expect(Role::Label, "Nothing has that name or key");
    }

    #[test]
    fn escape_closes_the_window() {
        let mut app = window();
        app.press("Escape");
        assert_eq!(app.windows(), 0);
    }
}
