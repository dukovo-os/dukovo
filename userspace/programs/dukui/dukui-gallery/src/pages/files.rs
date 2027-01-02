// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The File views page: the same made-up files as icons, a list that fills
//! down, details, tiles and content, all with one selection.

use dukui::prelude::*;
use dukui::{ColumnLayout, RowState, Selecting, Sorts, TextAlign, icon};

use crate::code::LookCommand;

use super::shown;

/// How large an icon can be, in points.
const SMALLEST: u16 = 16;
const LARGEST: u16 = 256;
/// The largest icon with its name beside it, not under it.
const BESIDE: u16 = 24;
/// How many files the page has.
const COUNT: u32 = 48;
/// The file the page shows as busy, until its button is pressed.
const BUSY: u32 = 17;

/// How the page shows its files.
#[derive(CommandArg, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Shape {
    Icons,
    List,
    Details,
    Tiles,
    Content,
}

/// The columns of the details.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Column {
    Name,
    Changed,
    Kind,
    Size,
}

pub struct Files {
    shape: Shape,
    points: u16,
    names: Vec<String>,
    order: Keys<u32>,
    sorts: Sorts<Column>,
    columns: ColumnLayout,
    chosen: Selection<u32>,
    copying: bool,
}

impl Default for Files {
    /// Two files are selected, to show how a selection looks.
    fn default() -> Files {
        let mut chosen = Selection::default();
        chosen.select_keys([2, 10]);
        let mut files = Files {
            shape: Shape::Icons,
            points: 72,
            names: (0..COUNT).map(name).collect(),
            order: Keys::default(),
            sorts: Sorts::by(Column::Name),
            columns: ColumnLayout::new(),
            chosen,
            copying: true,
        };
        files.put_in_order();
        files
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum FilesCommand {
    /// Shows the files another way.
    #[command(view)]
    Show(Shape),
    /// Sets how large the icons are.
    #[command(view)]
    Size(u16),
    /// Makes the icons larger or smaller with the wheel.
    #[command(internal)]
    Zoom(i32),
    /// Selects files.
    #[command(internal)]
    Choose(SelectionChange<u32>),
    /// Gives a file another name.
    #[command(internal)]
    Rename {
        /// The file's number.
        file: u32,
        /// Its new name.
        name: String,
    },
    /// Sorts the details.
    #[command(internal)]
    Sort(Sorts<Column>),
    /// Moves, sizes and hides the columns of the details.
    #[command(internal)]
    Arrange(ColumnLayout),
    /// Stops the copy that keeps a file busy.
    #[command(internal)]
    StopCopy,
}

/// What a made-up file is, by its number.
struct Sort {
    stem: &'static str,
    ending: &'static str,
    icon: &'static str,
}

const SORTS: [Sort; 8] = [
    Sort { stem: "Recipes", ending: "", icon: "folder" },
    Sort { stem: "Budget", ending: ".ods", icon: "x-office-spreadsheet" },
    Sort { stem: "Harbor at dusk", ending: ".jpeg", icon: "image-x-generic" },
    Sort { stem: "Letter to the school", ending: ".odt", icon: "x-office-document" },
    Sort { stem: "Rain", ending: ".flac", icon: "audio-x-generic" },
    Sort { stem: "Holiday", ending: ".webm", icon: "video-x-generic" },
    Sort { stem: "Notes", ending: ".txt", icon: "text-x-generic" },
    Sort { stem: "Garden plans", ending: ".zip", icon: "package-x-generic" },
];

fn sort(n: u32) -> &'static Sort {
    &SORTS[n as usize % SORTS.len()]
}

fn name(n: u32) -> String {
    let Sort { stem, ending, .. } = sort(n);
    format!("{stem} {}{ending}", n as usize / SORTS.len() + 1)
}

fn kind(n: u32) -> Text {
    match n as usize % SORTS.len() {
        0 => t!("files-folder"),
        1 => t!("files-spreadsheet"),
        2 => t!("files-picture"),
        3 => t!("files-document"),
        4 => t!("files-song"),
        5 => t!("files-video"),
        6 => t!("files-text"),
        _ => t!("files-archive"),
    }
}

fn kilobytes(n: u32) -> u32 {
    (n * 7919 + 48) % 9000
}

fn size(n: u32) -> Text {
    t!("lists-kilobytes", size = kilobytes(n))
}

fn day(n: u32) -> String {
    format!("2026-{:02}-{:02}", n * 5 % 12 + 1, n * 11 % 28 + 1)
}

fn changed(n: u32) -> Text {
    Text::data(&day(n))
}

/// The icon of file `n`, `points` large.
fn picture(n: u32, points: f64) -> Element<FilesCommand> {
    icon::decorative(sort(n).icon).width(Length::Fixed(points)).height(Length::Fixed(points))
}

// ANCHOR: options
/// The options every view of the files has.
macro_rules! files {
    ($view:expr, $files:expr) => {
        $view
            .selection(&$files.chosen, FilesCommand::Choose)
            .selecting(Selecting::new().by_frame().check_boxes(true))
            .row_name(|files: &Files, n: &u32| files.name(*n))
            .row_state(|files: &Files, n: &u32| files.state(*n))
            .edit_row(
                |files: &Files, n: &u32| files.name(*n),
                |file, name| FilesCommand::Rename { file, name },
            )
            .on_zoom(FilesCommand::Zoom)
            .inset(Space::Related)
            .accessible_name(t!("files-files"))
            .height(Length::Fixed(520.0))
    };
}
// ANCHOR_END: options

impl Files {
    fn order(&self) -> Keys<u32> {
        self.order.clone()
    }

    fn name(&self, n: u32) -> Text {
        Text::data(&self.names[n as usize])
    }

    fn state(&self, n: u32) -> RowState<FilesCommand> {
        if self.copying && n == BUSY {
            RowState::busy(t!("files-copying")).button(t!("files-stop"), FilesCommand::StopCopy)
        } else {
            RowState::plain()
        }
    }

    fn icons(&self) -> Element<FilesCommand> {
        let points = f64::from(self.points);
        let beside = self.points <= BESIDE;
        let cell = move |files: &Files, n: &u32| {
            let name = text(files.name(*n));
            if beside {
                return row![picture(*n, points), name.single_line()]
                    .align(Align::Center)
                    .padding(Space::Tight);
            }
            let name = name.max_lines(2).text_align(TextAlign::Center);
            col![picture(*n, points), name].align(Align::Center).padding(Space::Related)
        };
        let across = if beside { points + 150.0 } else { points.max(72.0) + 24.0 };
        let grid = grid_list(Files::order, cell).columns(GridColumns::Spread(across));
        files!(grid.gap(Space::Tight), self).into_element()
    }

    // ANCHOR: list
    fn list(&self) -> Element<FilesCommand> {
        let cell = |files: &Files, n: &u32| {
            row![picture(*n, 16.0), text(files.name(*n)).single_line()]
                .align(Align::Center)
                .padding(Space::Tight)
        };
        let grid =
            grid_list(Files::order, cell).columns(GridColumns::Fill(200.0)).flow(GridFlow::Down);
        files!(grid, self).into_element()
    }
    // ANCHOR_END: list

    fn details(&self) -> Element<FilesCommand> {
        let name = |files: &Files, n: &u32| {
            row![picture(*n, 16.0), text(files.name(*n)).single_line()].align(Align::Center)
        };
        let fact = |column: Column, title: Text, fact: fn(u32) -> Text| {
            let cell = move |_: &Files, n: &u32| text(fact(*n)).caption().single_line();
            table_column(title, cell).id(column).sort_key(column)
        };
        let columns = [
            table_column(t!("lists-name"), name)
                .id(Column::Name)
                .sort_key(Column::Name)
                .width(Length::Fill)
                .least_width(140.0)
                .required(),
            fact(Column::Changed, t!("files-changed"), changed)
                .width(Length::Fixed(116.0))
                .leaves(1),
            fact(Column::Kind, t!("files-kind"), kind).width(Length::Fixed(116.0)).leaves(2),
            fact(Column::Size, t!("lists-size"), size)
                .width(Length::Fixed(84.0))
                .cell_align(Align::End)
                .leaves(3),
        ];
        let table = table(Files::order, columns)
            .sort(self.sorts, FilesCommand::Sort)
            .columns(&self.columns, FilesCommand::Arrange)
            .column_menu()
            .quiet_header();
        files!(table, self).into_element()
    }

    fn tiles(&self) -> Element<FilesCommand> {
        let cell = |files: &Files, n: &u32| {
            let words = col![
                text(files.name(*n)).single_line(),
                text(kind(*n)).caption().single_line(),
                text(size(*n)).caption().single_line(),
            ];
            row![picture(*n, 48.0), words.spacing(0.0)].align(Align::Center).padding(Space::Related)
        };
        let grid = grid_list(Files::order, cell).columns(GridColumns::Fill(220.0));
        files!(grid.gap(Space::Tight), self).into_element()
    }

    fn content(&self) -> Element<FilesCommand> {
        let row = |files: &Files, n: &u32| {
            let start =
                col![text(files.name(*n)).single_line(), text(kind(*n)).caption().single_line(),];
            let end = col![text(changed(*n)).caption(), text(size(*n)).caption()];
            row![
                picture(*n, 32.0),
                start.spacing(0.0).width(Length::Fill),
                end.spacing(0.0).align(Align::End),
            ]
            .align(Align::Center)
            .padding(Space::Related)
        };
        files!(list(Files::order, row).ruled(), self).into_element()
    }

    /// Puts the files in the order the headers of the details ask for.
    fn put_in_order(&mut self) {
        let mut order: Vec<u32> = (0..COUNT).collect();
        order.sort_by(|a, b| {
            self.sorts.compare(a, b, |column, a, b| match column {
                Column::Name => self.names[*a as usize].cmp(&self.names[*b as usize]),
                Column::Changed => day(*a).cmp(&day(*b)),
                Column::Kind => sort(*a).ending.cmp(sort(*b).ending),
                Column::Size => kilobytes(*a).cmp(&kilobytes(*b)),
            })
        });
        self.order = order.into_iter().collect();
    }
}

impl Component for Files {
    type Command = FilesCommand;

    fn view(&self) -> Element<FilesCommand> {
        let sizes = slider(self.points, FilesCommand::Size)
            .range(SMALLEST..=LARGEST)
            .accessible_name(t!("files-size"))
            .width(Length::Fixed(180.0));
        let files = match self.shape {
            Shape::Icons => self.icons(),
            Shape::List => self.list(),
            Shape::Details => self.details(),
            Shape::Tiles => self.tiles(),
            Shape::Content => self.content(),
        };
        shown(
            t!("files-about"),
            col![
                wrap![
                    choice(self.shape, FilesCommand::Show).segmented(),
                    (self.shape == Shape::Icons).then_some(sizes),
                ]
                .align(Align::Center),
                // Each view has a scroll place of its own.
                files.id(self.shape),
            ],
        )
    }

    fn run(&mut self, command: FilesCommand, _cx: &mut Cx<Files>) {
        match command {
            FilesCommand::Show(shape) => self.shape = shape,
            FilesCommand::Size(points) => self.points = points,
            FilesCommand::Zoom(steps) => {
                let points = i32::from(self.points).saturating_add(steps.saturating_mul(8));
                let points = points.clamp(SMALLEST.into(), LARGEST.into());
                self.points = u16::try_from(points).unwrap_or(LARGEST);
            }
            FilesCommand::Choose(change) => self.chosen.apply(change),
            FilesCommand::Rename { file, name } => {
                self.names[file as usize] = name;
                self.put_in_order();
            }
            FilesCommand::Sort(sorts) => {
                self.sorts = sorts;
                self.put_in_order();
            }
            FilesCommand::Arrange(columns) => self.columns = columns,
            FilesCommand::StopCopy => self.copying = false,
        }
    }
}
