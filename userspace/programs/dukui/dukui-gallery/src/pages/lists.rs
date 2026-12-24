// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Lists page.

use dukui::Sorts;
use dukui::icon;
use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};

use super::shown;

pub struct Lists {
    listed: Selection<u32>,
    gridded: Selection<u32>,
    rowed: Selection<u32>,
    treed: Selection<u32>,
    open: Keys<u32>,
    files: Keys<u32>,
    sorts: Sorts<Column>,
}

impl Default for Lists {
    /// One row of the list is selected, to show how a selection looks.
    fn default() -> Lists {
        let mut listed = Selection::default();
        listed.select(2);
        Lists {
            listed,
            gridded: Selection::default(),
            rowed: Selection::default(),
            treed: Selection::default(),
            open: [1].into_iter().collect(),
            files: [3, 0, 2, 1].into_iter().collect(),
            sorts: Sorts::by(Column::Name),
        }
    }
}

#[derive(Commands)]
pub enum ListsCommand {
    /// Selects in the list.
    #[command(internal)]
    Listed(SelectionChange<u32>),
    /// Selects in the grid list.
    #[command(internal)]
    Gridded(SelectionChange<u32>),
    /// Selects in the table.
    #[command(internal)]
    Rowed(SelectionChange<u32>),
    /// Selects in the tree.
    #[command(internal)]
    Treed(SelectionChange<u32>),
    /// Opens or closes branches of the tree.
    #[command(internal)]
    Opened(Keys<u32>),
    /// Sorts the table.
    #[command(internal)]
    Sort(Sorts<Column>),
}

/// A file of the small app: its icon, name, caption, size and date.
struct File {
    icon: &'static str,
    name: &'static str,
    about: &'static str,
    kilobytes: u32,
    date: &'static str,
}

const FILES: [File; 4] = [
    File { icon: "folder", name: "Recipes", about: "Folder", kilobytes: 840, date: "2026-03-02" },
    File {
        icon: "folder-music",
        name: "Songs",
        about: "Folder",
        kilobytes: 5200,
        date: "2026-01-18",
    },
    File {
        icon: "accessories-text-editor",
        name: "Shopping",
        about: "Note",
        kilobytes: 4,
        date: "2026-04-11",
    },
    File {
        icon: "folder-pictures",
        name: "Holiday",
        about: "Album",
        kilobytes: 9100,
        date: "2025-12-27",
    },
];

fn file(n: u32) -> &'static File {
    &FILES[n as usize % FILES.len()]
}

fn file_name(n: u32) -> Text {
    Text::data(file(n).name)
}

fn row_of(n: u32) -> Element<ListsCommand> {
    let file = file(n);
    row![
        icon::decorative(file.icon),
        col![text(file_name(n)), text(Text::data(file.about)).caption()]
    ]
    .badge(n)
    .padding(Space::Related)
}

fn cell_of(n: u32) -> Element<ListsCommand> {
    col![icon::decorative(file(n).icon), text(file_name(n))]
        .align(Align::Center)
        .padding(Space::Related)
}

/// The columns the table sorts by.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Deserialize, Serialize)]
#[serde(crate = "dukui::serde")]
pub enum Column {
    Name,
    Size,
    Date,
}

fn branch_name(n: u32) -> Text {
    Text::data(match n {
        1 => "Home",
        2 => "Archive",
        10 => "Letters",
        11 => "Receipts",
        _ => "Old notes",
    })
}

#[allow(
    clippy::unused_self,
    clippy::trivially_copy_pass_by_ref,
    reason = "a list and a tree take their items from methods of this shape"
)]
impl Lists {
    fn items(&self) -> Keys<u32> {
        (0..4).collect()
    }

    fn sorted(&self) -> Keys<u32> {
        self.files.clone()
    }

    fn roots(&self) -> Keys<u32> {
        (1..=2).collect()
    }

    fn children(&self, parent: &u32) -> TreeChildren<u32> {
        if *parent < 10 {
            TreeChildren::Keys((parent * 10..parent * 10 + 2).collect())
        } else {
            TreeChildren::None
        }
    }

    fn nothing(&self) -> Keys<u32> {
        Keys::default()
    }
}

impl Component for Lists {
    type Command = ListsCommand;

    fn view(&self) -> Element<ListsCommand> {
        col![
            shown(
                t!("caption-list"),
                list(Lists::items, |_: &Lists, n: &u32| row_of(*n))
                    .selection(&self.listed, ListsCommand::Listed)
                    .row_name(|_: &Lists, n: &u32| file_name(*n))
                    .accessible_name(t!("lists-list"))
                    .height(Length::Fixed(232.0)),
            ),
            shown(
                t!("caption-grid-list"),
                grid_list(Lists::items, |_: &Lists, n: &u32| cell_of(*n))
                    .selection(&self.gridded, ListsCommand::Gridded)
                    .accessible_name(t!("lists-grid"))
                    .height(Length::Fixed(64.0)),
            ),
            shown(
                t!("caption-table"),
                table(
                    Lists::sorted,
                    [
                        table_column(t!("lists-name"), |_: &Lists, n: &u32| text(file_name(*n)))
                            .sort_key(Column::Name),
                        table_column(t!("lists-size"), |_: &Lists, n: &u32| {
                            text(t!("lists-kilobytes", size = file(*n).kilobytes))
                        })
                        .cell_align(Align::End)
                        .sort_key(Column::Size),
                        table_column(t!("lists-date"), |_: &Lists, n: &u32| {
                            text(Text::data(file(*n).date))
                        })
                        .sort_key(Column::Date),
                    ]
                )
                .sort(self.sorts, ListsCommand::Sort)
                .selection(&self.rowed, ListsCommand::Rowed)
                .row_name(|_: &Lists, n: &u32| file_name(*n))
                .accessible_name(t!("lists-table"))
                .height(Length::Fixed(112.0)),
            ),
            shown(
                t!("caption-tree"),
                tree(Lists::roots, Lists::children, |_: &Lists, n: &u32| {
                    row![icon::decorative("folder"), text(branch_name(*n))]
                })
                .selection(&self.treed, ListsCommand::Treed)
                .expanded(&self.open, ListsCommand::Opened)
                .row_name(|_: &Lists, n: &u32| branch_name(*n))
                .accessible_name(t!("lists-tree"))
                .height(Length::Fixed(104.0)),
            ),
            shown(
                t!("caption-empty"),
                list(Lists::nothing, |_: &Lists, n: &u32| row_of(*n))
                    .row_name(|_: &Lists, n: &u32| file_name(*n))
                    .empty(text(t!("lists-empty")))
                    .accessible_name(t!("lists-empty"))
                    .height(Length::Fixed(40.0)),
            ),
        ]
    }

    fn run(&mut self, command: ListsCommand, _cx: &mut Cx<Lists>) {
        match command {
            ListsCommand::Listed(change) => self.listed.apply(change),
            ListsCommand::Gridded(change) => self.gridded.apply(change),
            ListsCommand::Rowed(change) => self.rowed.apply(change),
            ListsCommand::Treed(change) => self.treed.apply(change),
            ListsCommand::Opened(open) => self.open = open,
            ListsCommand::Sort(sorts) => {
                self.sorts = sorts;
                let mut files: Vec<u32> = self.files.iter().copied().collect();
                files.sort_by(|a, b| {
                    sorts.compare(a, b, |column, a, b| match column {
                        Column::Name => file(*a).name.cmp(file(*b).name),
                        Column::Size => file(*a).kilobytes.cmp(&file(*b).kilobytes),
                        Column::Date => file(*a).date.cmp(file(*b).date),
                    })
                });
                self.files = files.into_iter().collect();
            }
        }
    }
}
