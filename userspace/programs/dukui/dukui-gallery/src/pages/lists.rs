// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Lists page.

use std::cmp::Reverse;
use std::time::Duration;

use dukui::graph::{Lanes, LanesBuilder, graph_cell};
use dukui::icon;
use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};
use dukui::time::{Date, Time};
use dukui::{
    Need, Paged, Ranges, Sorts, TableColumn, TickState, paged_list, paged_table, table_copy,
};

use crate::code::LookCommand;

use super::shown;

pub struct Lists {
    listed: Selection<u32>,
    gridded: Selection<u32>,
    rowed: Selection<u32>,
    treed: Selection<u32>,
    open: Keys<u32>,
    files: Keys<u32>,
    sorts: Sorts<Column>,
    /// Which reading of the programs' load is shown.
    reading: u32,
    /// Whether the load is read again and a line comes each second.
    reads: bool,
    /// The lines of the record that are here.
    record: Paged<u64>,
    marked: Ranges,
    /// The names that the person can change.
    names: Vec<String>,
    /// The lanes of a made-up history.
    lanes: Lanes,
    /// The files that have their tick box on.
    ticked: Vec<u32>,
    /// The steps of the made-up history that are undone.
    undone: Vec<u32>,
    chosen_step: Selection<u32>,
}

/// How many lines the record has.
const RECORD: u64 = 10_000_000;

impl Default for Lists {
    /// One row of the list is selected, to show how a selection looks.
    fn default() -> Lists {
        let mut listed = Selection::default();
        listed.select(2);
        let mut record = Paged::new();
        record.set_positions(0..RECORD);
        Lists {
            listed,
            gridded: Selection::default(),
            rowed: Selection::default(),
            treed: Selection::default(),
            open: [1].into_iter().collect(),
            files: [3, 0, 2, 1].into_iter().collect(),
            sorts: Sorts::by(Column::Name),
            reading: 0,
            reads: false,
            record,
            marked: Ranges::new(),
            names: FILES.map(|file| file.name.to_owned()).to_vec(),
            lanes: history(),
            ticked: vec![1],
            undone: vec![2],
            chosen_step: Selection::default(),
        }
    }
}

/// A made-up history: two branches beside the main line, which the rows 1,
/// 2, 5 and 6 are on.
fn history() -> Lanes {
    let parents: [&[usize]; 7] = [&[3], &[2, 4], &[5], &[5], &[5], &[6], &[]];
    let mut builder = LanesBuilder::new().kept_lanes(1);
    for (row, parents) in parents.into_iter().enumerate() {
        let parents = parents.iter().map(|&parent| Some(parent));
        if [1, 2, 5, 6].contains(&row) {
            builder.push_in(0, parents);
        } else {
            builder.push(parents);
        }
    }
    builder.finish()
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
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
    /// Has the load of the programs read, and a line come, each second.
    Read(bool),
    /// Reads the load of the programs.
    #[command(internal)]
    Reading,
    /// Reads lines of the record.
    #[command(internal)]
    Need(Need),
    /// Selects in the record.
    #[command(internal)]
    Marked(Ranges),
    /// Gives a file another name.
    #[command(internal)]
    Rename {
        /// The file's number.
        file: u32,
        /// Its new name.
        name: String,
    },
    /// Copies the files as a table.
    Copy,
    /// Ticks files, or takes their ticks away.
    #[command(internal)]
    Ticked(Keys<u32>, bool),
    /// Undoes a step.
    UndoStep(u32),
    /// Does an undone step again.
    RedoStep(u32),
    /// Selects a step.
    #[command(internal)]
    Step(SelectionChange<u32>),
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

/// How busy a program is, from 0 to 100, as the person writes a percentage.
fn busy(load: u32) -> Text {
    format::percent(f64::from(load) / 100.0)
}

/// A program's name, and how busy it was in each hour of a day: more columns
/// than a window has room for.
fn hours() -> Vec<TableColumn<Lists, u32>> {
    let name = table_column(t!("lists-program"), |_: &Lists, n: &u32| text(program_name(*n)));
    let hour = |hour: u32| {
        table_column(t!("lists-hour", hour = hour), move |_: &Lists, n: &u32| {
            text(busy((hour * 37 + 17) * (n + 3) % 100))
        })
        .cell_align(Align::End)
        .id(hour)
    };
    std::iter::once(name).chain((0..24).map(hour)).collect()
}

/// The columns the table sorts by.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Deserialize, Serialize)]
#[serde(crate = "dukui::serde")]
pub enum Column {
    Name,
    Size,
    Date,
}

/// The programs whose load changes with each reading.
const PROGRAMS: [&str; 6] = ["Desk", "Tracks", "Notes", "Atlas", "Mail", "Clock"];

fn program_name(n: u32) -> Text {
    Text::data(PROGRAMS[n as usize % PROGRAMS.len()])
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

/// The folders of one column.
fn folders(numbers: [u32; 2]) -> Element<ListsCommand> {
    let folder = |n: u32| row![icon::decorative("folder"), text(branch_name(n))].key(n);
    col(numbers.map(folder)).padding(Space::Related)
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

    /// How busy a program is, in percent.
    fn load(&self, program: u32) -> u32 {
        (self.reading * 37 + 17) * (program + 3) % 100
    }

    /// The programs, the busiest first.
    fn programs(&self) -> Keys<u32> {
        let mut programs: Vec<u32> = (0..6).collect();
        programs.sort_by_key(|program| Reverse(self.load(*program)));
        programs.into_iter().collect()
    }

    /// The numbers of the log's lines, the newest last.
    fn lines(&self) -> Keys<u32> {
        (1..=20 + self.reading).collect()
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

    fn renamed(&self) -> Keys<u32> {
        (0..4).collect()
    }

    fn name(&self, n: &u32) -> Text {
        Text::data(&self.names[*n as usize])
    }

    /// Copies the files with their sizes, to paste as a table.
    fn copy(&self, cx: &mut Cx<Lists>) {
        let rows = self.names.iter().zip(FILES);
        cx.copy(table_copy(rows.map(|(name, file)| [name.clone(), file.kilobytes.to_string()])));
    }

    fn changes(&self) -> Keys<u32> {
        (0..7).collect()
    }

    // ANCHOR: graph
    fn change_of(&self, &number: &u32) -> Element<ListsCommand> {
        let row = number as usize;
        let cell = graph_cell(&self.lanes, row);
        let cell = match row {
            0 => cell.pending(),
            1 => cell.current(),
            _ => cell,
        };
        row![cell, text(t!("lists-change", number = number)).single_line()].into_element()
    }
    // ANCHOR_END: graph

    // ANCHOR: steps
    /// The app keeps the steps, newest first.
    #[allow(clippy::unused_self, reason = "a list's items come from a method")]
    fn steps(&self) -> Keys<u32> {
        (0..3).collect()
    }

    fn step(&self, &step: &u32) -> Element<ListsCommand> {
        let (Some(today), Some(before)) = (Date::new(2027, 1, 1), Date::new(2026, 12, 31)) else {
            return Element::empty();
        };
        let now = today.at(Time::new(21, 41));
        let (icon, title, at) = match step {
            0 => ("user-trash", t!("lists-step-deleted"), today.at(Time::new(21, 38))),
            1 => ("document-save", t!("lists-step-sent"), today.at(Time::new(9, 24))),
            _ => ("folder", t!("lists-step-moved"), before.at(Time::new(8, 40))),
        };
        let row = step_row(icon, title).detail(t!("lists-step-files")).at(at, now);
        match step {
            // What others have cannot be taken back, and the row says so.
            1 => row.kept(t!("lists-step-kept")),
            _ if self.undone.contains(&step) => row.undone(ListsCommand::RedoStep(step)),
            _ => row.undo(ListsCommand::UndoStep(step)),
        }
        .into_element()
    }

    /// The list, what it shows while there is nothing, and below it what
    /// undoing the chosen step would do.
    fn steps_list(&self) -> Element<ListsCommand> {
        let steps = list(Lists::steps, Lists::step)
            .selection(&self.chosen_step, ListsCommand::Step)
            .single()
            .empty(status_page("edit-undo", t!("lists-no-steps")))
            .accessible_name(t!("lists-steps"))
            .height(Length::Fixed(168.0));
        let foot = self.chosen_step.first().map(|_| text(t!("lists-step-foot")));
        col![steps, foot].spacing(Space::Related)
    }
    // ANCHOR_END: steps

    fn tick_of(&self, n: &u32) -> TickState {
        if self.ticked.contains(n) { TickState::On } else { TickState::Off }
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
                t!("caption-steady"),
                col![
                    toggle(self.reads, ListsCommand::Read),
                    table(
                        Lists::programs,
                        [
                            table_column(t!("lists-program"), |_: &Lists, n: &u32| {
                                text(program_name(*n))
                            }),
                            table_column(t!("lists-load"), |page: &Lists, n: &u32| {
                                text(busy(page.load(*n)))
                            })
                            .cell_align(Align::End),
                        ]
                    )
                    .steady()
                    .row_name(|_: &Lists, n: &u32| program_name(*n))
                    .accessible_name(t!("lists-programs"))
                    .height(Length::Fixed(144.0)),
                ],
            ),
            shown(
                t!("caption-wide"),
                // ANCHOR: wide
                table(Lists::programs, hours())
                    .wide()
                    .row_name(|_: &Lists, n: &u32| program_name(*n))
                    .accessible_name(t!("lists-hours"))
                    .height(Length::Fixed(144.0)),
                // ANCHOR_END: wide
            ),
            shown(
                t!("caption-log"),
                list(Lists::lines, |_: &Lists, n: &u32| {
                    text(t!("lists-line", program = program_name(*n), line = *n))
                })
                .tells_new(|lines| t!("lists-new-lines", count = lines))
                .accessible_name(t!("lists-log"))
                .height(Length::Fixed(112.0)),
            ),
            shown(
                t!("caption-record"),
                paged_list(&self.record, |_: &Lists, line: &u64| {
                    text(t!("lists-record-line", line = *line + 1))
                })
                .on_need(ListsCommand::Need)
                .selection(&self.marked, ListsCommand::Marked)
                .accessible_name(t!("lists-record"))
                .height(Length::Fixed(112.0)),
            ),
            shown(
                t!("caption-paged-table"),
                paged_table(
                    &self.record,
                    [
                        table_column(t!("lists-record"), |_: &Lists, line: &u64| {
                            text(t!("lists-record-line", line = *line + 1))
                        }),
                        table_column(t!("lists-size"), |_: &Lists, line: &u64| {
                            text(t!("lists-kilobytes", size = *line % 90 + 1))
                        })
                        .cell_align(Align::End),
                    ]
                )
                .on_need(ListsCommand::Need)
                .accessible_name(t!("lists-record-table"))
                .height(Length::Fixed(112.0)),
            ),
            shown(
                t!("caption-rename"),
                col![
                    list(Lists::renamed, |page: &Lists, n: &u32| text(page.name(n)))
                        .selection(&self.gridded, ListsCommand::Gridded)
                        .row_name(Lists::name)
                        .edit_row_with(
                            row_edit(Lists::name, |file, name| ListsCommand::Rename { file, name })
                                .check(|_: &Lists, _: &u32, name: &str| {
                                    name.contains('/').then(|| t!("lists-no-slash"))
                                })
                                .tab_goes_on(),
                        )
                        .accessible_name(t!("lists-names"))
                        .height(Length::Fixed(112.0)),
                    button(ListsCommand::Copy),
                ],
            ),
            shown(
                t!("caption-columns"),
                column_browser([
                    browser_column(0u32, folders([1, 2])).label(t!("lists-tree")).width(160.0),
                    browser_column(1, folders([10, 11])).label(branch_name(1)).width(160.0),
                ])
                .into_element()
                .height(Length::Fixed(72.0)),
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
                t!("caption-tree-table"),
                table(
                    Lists::roots,
                    [
                        table_column(t!("lists-tree"), |_: &Lists, n: &u32| text(branch_name(*n))),
                        table_column(t!("lists-size"), |_: &Lists, n: &u32| {
                            text(t!("lists-kilobytes", size = *n * 4))
                        })
                        .cell_align(Align::End),
                    ]
                )
                .row_name(|_: &Lists, n: &u32| branch_name(*n))
                .children(Lists::children)
                .expanded(&self.open, ListsCommand::Opened)
                .accessible_name(t!("lists-tree-table"))
                .height(Length::Fixed(112.0)),
            ),
            shown(
                t!("caption-graph"),
                list(Lists::changes, Lists::change_of)
                    .accessible_name(t!("lists-graph"))
                    .height(Length::Fixed(136.0)),
            ),
            shown(
                t!("caption-ticks"),
                // ANCHOR: ticks
                list(Lists::items, |_: &Lists, n: &u32| text(file_name(*n)))
                    .ticks(Lists::tick_of, ListsCommand::Ticked)
                    .row_name(|_: &Lists, n: &u32| file_name(*n))
                    .accessible_name(t!("lists-ticks"))
                    .height(Length::Fixed(112.0)),
                // ANCHOR_END: ticks
            ),
            shown(t!("caption-undo-steps"), self.steps_list()),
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

    fn subscriptions(&self) -> Subscriptions<ListsCommand> {
        subscriptions![self.reads.then(|| every(Duration::from_secs(1), |_| ListsCommand::Reading)),]
    }

    fn run(&mut self, command: ListsCommand, cx: &mut Cx<Lists>) {
        match command {
            ListsCommand::Listed(change) => self.listed.apply(change),
            ListsCommand::Gridded(change) => self.gridded.apply(change),
            ListsCommand::Rowed(change) => self.rowed.apply(change),
            ListsCommand::Treed(change) => self.treed.apply(change),
            ListsCommand::Opened(open) => self.open = open,
            ListsCommand::Read(reads) => self.reads = reads,
            ListsCommand::Reading => self.reading = (self.reading + 1) % 100,
            ListsCommand::Need(need) => {
                self.record.take(&need, need.range());
            }
            ListsCommand::Marked(marked) => self.marked = marked,
            ListsCommand::Rename { file, name } => self.names[file as usize] = name,
            ListsCommand::Copy => self.copy(cx),
            ListsCommand::UndoStep(step) => self.undone.push(step),
            ListsCommand::RedoStep(step) => self.undone.retain(|undone| *undone != step),
            ListsCommand::Step(change) => self.chosen_step.apply(change),
            ListsCommand::Ticked(files, on) => {
                self.ticked.retain(|file| !files.contains(file));
                if on {
                    self.ticked.extend(files.iter().copied());
                }
            }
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
