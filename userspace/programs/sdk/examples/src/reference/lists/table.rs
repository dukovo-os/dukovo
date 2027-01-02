// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table, by the files of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{ColumnLayout, MOST_SORTS, table_copy};

use crate::reference::roles;
use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum By {
    Name,
    Size,
}

#[derive(Clone, PartialEq)]
struct Document {
    name: &'static str,
    size: u64,
}

struct Documents {
    files: Vec<Document>,
    sorts: Sorts<By>,
    layout: ColumnLayout,
}

impl Default for Documents {
    fn default() -> Documents {
        let files = vec![
            Document { name: "Boarding pass", size: 84_000 },
            Document { name: "Hotel", size: 212_000 },
            Document { name: "Train tickets", size: 130_000 },
        ];
        Documents { files, sorts: Sorts::by(By::Name), layout: ColumnLayout::new() }
    }
}

#[derive(Commands)]
enum DocumentCommand {
    /// Sorts the files.
    #[command(internal)]
    Sort(Sorts<By>),
    /// Keeps the widths and the order of the columns.
    #[command(internal)]
    Layout(ColumnLayout),
    /// Copies the list of files.
    CopyList,
}

impl Documents {
    fn files(&self) -> &[Document] {
        &self.files
    }

    // ANCHOR: Sorts
    fn sort(&mut self, sorts: Sorts<By>) {
        self.files.sort_by(|a, b| {
            sorts.compare(a, b, |by, a, b| match by {
                By::Name => a.name.cmp(b.name),
                By::Size => a.size.cmp(&b.size),
            })
        });
        self.sorts = sorts;
    }
    // ANCHOR_END: Sorts

    // ANCHOR: table_copy
    /// Copies the list, to paste as a table.
    fn copy_list(&self, cx: &mut Cx<Self>) {
        let rows = self.files.iter().map(|file| [file.name.to_owned(), file.size.to_string()]);
        cx.copy(table_copy(rows));
    }
    // ANCHOR_END: table_copy
}

impl Component for Documents {
    type Command = DocumentCommand;

    fn view(&self) -> Element<DocumentCommand> {
        // ANCHOR: table
        table(
            Self::files,
            [
                // ANCHOR: table_column
                table_column(t!("documents-name"), |_: &Self, file: &Document| {
                    text(Text::data(file.name))
                })
                .sort_key(By::Name)
                .required(),
                // ANCHOR_END: table_column
                table_column(t!("documents-size"), |_: &Self, file: &Document| {
                    text(format::bytes(file.size))
                })
                .id("size")
                .sort_key(By::Size)
                .width(Length::Fixed(90.0))
                .cell_align(Align::End),
            ],
        )
        .key_by(|file: &Document| file.name)
        // ANCHOR: Sort
        .sort(self.sorts, DocumentCommand::Sort)
        // ANCHOR_END: Sort
        // ANCHOR: ColumnLayout
        .columns(&self.layout, DocumentCommand::Layout)
        // ANCHOR_END: ColumnLayout
        // ANCHOR_END: table
        .accessible_name(t!("documents-title"))
    }

    fn run(&mut self, command: DocumentCommand, cx: &mut Cx<Self>) {
        match command {
            DocumentCommand::Sort(sorts) => self.sort(sorts),
            DocumentCommand::Layout(layout) => self.layout = layout,
            DocumentCommand::CopyList => self.copy_list(cx),
        }
    }
}

/// The papers of a trip, two of them in a folder.
const PAPERS: [&str; 3] = ["Tickets", "Train", "Museum"];

/// The papers as a table, by their places in [`PAPERS`].
#[derive(Default)]
struct Papers {
    open: Keys<usize>,
}

#[derive(Commands)]
enum PapersCommand {
    /// Shows or hides what is in the folders.
    #[command(internal)]
    Expand(Keys<usize>),
}

impl Papers {
    fn roots(&self) -> &[usize] {
        &[0]
    }

    fn inside(&self, paper: &usize) -> TreeChildren<usize> {
        match paper {
            0 => TreeChildren::Keys([1, 2].into_iter().collect()),
            _ => TreeChildren::None,
        }
    }
}

impl Component for Papers {
    type Command = PapersCommand;

    fn view(&self) -> Element<PapersCommand> {
        let name = |_: &Self, paper: &usize| text(Text::data(PAPERS[*paper]));
        // ANCHOR: TreeTable
        table(Self::roots, [table_column(t!("documents-name"), name)])
            .children(Self::inside)
            .expanded(&self.open, PapersCommand::Expand)
            // ANCHOR_END: TreeTable
            .accessible_name(t!("documents-title"))
    }

    fn run(&mut self, command: PapersCommand, _cx: &mut Cx<Self>) {
        let PapersCommand::Expand(open) = command;
        self.open = open;
    }
}

// ANCHOR: MOST_SORTS
/// The sorts to keep for the next start: never more than a table takes.
fn kept(sorts: &Sorts<By>) -> Vec<By> {
    sorts.iter().take(MOST_SORTS).map(|sort| sort.key).collect()
}
// ANCHOR_END: MOST_SORTS

#[dukui::preview]
fn table_picture() -> App {
    shown(Documents::default, 320.0, 130.0)
}

#[dukui::preview]
fn table_column_picture() -> App {
    table_picture()
}

#[dukui::preview]
fn sort_picture() -> App {
    table_picture()
}

#[dukui::preview]
fn column_layout_picture() -> App {
    shown(
        || Documents { layout: ColumnLayout::new().hidden("size", true), ..Documents::default() },
        320.0,
        130.0,
    )
}

#[dukui::preview]
fn tree_table_picture() -> App {
    shown(|| Papers { open: [0].into_iter().collect() }, 320.0, 130.0)
}

#[test]
fn a_folder_of_a_table_opens() {
    let mut app = TestApp::showing(Papers::default());
    app.click(Role::RowHeader, "Tickets");
    app.press("Right");
    app.expect(Role::RowHeader, "Museum");
}

#[test]
fn a_click_on_a_header_sorts_by_it() {
    let mut app = TestApp::showing(Documents::default());
    app.click(Role::ColumnHeader, "Size");
    let mut top = |name| app.find(Role::RowHeader, name).place().map(|[_, top, ..]| top);
    assert!(top("Train tickets") < top("Hotel"));
    assert_eq!(kept(&Sorts::by(By::Size)), [By::Size]);
}

#[test]
fn the_files_are_read_as_a_table() {
    let mut app = TestApp::new(table_picture());
    roles::hold(&mut app, &[("table", Role::Table, "Files")]);
}
