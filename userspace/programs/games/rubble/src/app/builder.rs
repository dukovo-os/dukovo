// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The builder of walls: the materials and the places at the start, the
//! wall in its field, and what is wrong with it under that.
//!
//! The [`Draft`] knows how a wall is drawn and undone. Each change goes to
//! the app's walls at once ([`ShelfCommand::Put`]), so there is nothing to
//! save. The field is a canvas with a node for each place a brick can have
//! ([`board`]), so that the keyboard and a screen reader build as the mouse
//! does.

mod board;

use std::sync::Arc;

use dukui::layout::Room;
use dukui::menu;
use dukui::prelude::*;
use dukui::style::Border;
use dukui::{Choices, Numerals, Weight};

use super::shelf::{Shelf, ShelfCommand};
use super::window::AppCommand;
use super::{scenes, words};
use crate::kept::shelf::MOST;
use crate::walls::{COLUMNS, Cell, Cells, Draft, Fault, Material, NAME_LETTERS, Place, ROWS};
use crate::walls::{Wall, faults, held};

/// How wide the pane at the start is.
const PANE: f64 = 206.0;
/// The narrowest page with the pane beside the field.
const BESIDE: f64 = 640.0;
/// The height a line under the field needs.
const UNDER: f64 = 74.0;

/// The builder with one wall.
pub(crate) struct Builder {
    shelf: Shared<Shelf>,
    /// The wall's ID; none for one that has no brick yet and isn't kept.
    pub(super) id: Option<String>,
    /// What tells the shelf that the wall is still in the builder.
    hold: Arc<()>,
    pub(super) draft: Draft,
    pub(super) faults: Vec<Fault>,
    /// The cell the keys are at, and whether the field has the focus.
    cursor: Cell,
    /// The cell under the pointer.
    under: Option<Cell>,
    /// Whether the bricks are marked that keep others up.
    shows_holds: bool,
    /// Whether the bricks with a fault are ringed.
    shows_faults: bool,
    /// The name as the person types it, while they do.
    naming: Option<String>,
}

impl Builder {
    /// The builder with the wall `id`, or with a wall that isn't kept yet.
    pub(super) fn new(id: Option<String>, wall: Wall) -> Builder {
        let faults = faults(&wall);
        Builder {
            shelf: Shared::of_app(),
            id,
            hold: Arc::new(()),
            draft: Draft::new(wall),
            faults,
            cursor: Cell { column: COLUMNS / 2 - 1, row: 0 },
            under: None,
            shows_holds: false,
            shows_faults: false,
            naming: None,
        }
    }

    /// The same with its faults ringed.
    #[cfg(test)]
    pub(super) fn shows_its_faults(&mut self) {
        self.shows_faults = true;
        self.draft.set_mirror(true);
    }

    /// Has the shelf keep AI clients from the wall for as long as it is here.
    pub(super) fn holds_on<C: Component>(&self, cx: &mut Cx<C>) {
        if let Some(id) = self.id.clone() {
            let by = Carried::new(Arc::downgrade(&self.hold));
            cx.send(&self.shelf, ShelfCommand::Built { id, by });
        }
    }

    /// Whether the wall can be played.
    fn is_playable(&self) -> bool {
        self.faults.is_empty()
    }

    fn has_bricks(&self) -> bool {
        self.draft.wall().bricks().next().is_some()
    }

    /// Takes a change of the draft: looks what is wrong and has it kept.
    fn changed(&mut self, cx: &mut Cx<Builder>) {
        self.faults = faults(self.draft.wall());
        self.shows_faults &= !self.faults.is_empty();
        let wall = self.draft.wall();
        let is_new = self.id.is_none();
        let shelf = self.shelf.get();
        let id = self.id.get_or_insert_with(|| shelf.free_id(wall.name(), &[])).clone();
        let wall = Some(Arc::new(wall.clone()));
        drop(shelf);
        if is_new {
            self.holds_on(cx);
        }
        cx.send(&self.shelf, ShelfCommand::Put { id, wall });
    }

    /// The bricks that others fall with, if the person asks to see them.
    fn holds(&self) -> Cells {
        if !self.shows_holds {
            return Cells::default();
        }
        let wall = self.draft.wall();
        let (bricks, iron) = (wall.cells(|_| true), wall.cells(|brick| !brick.breaks()));
        let stands = held(bricks, iron).len();
        let one = |cell: Cell| std::iter::once(cell).collect::<Cells>();
        let falls = |cell: &Cell| held(bricks.without(one(*cell)), iron).len() + 1 < stands;
        bricks.without(iron).iter().filter(falls).collect()
    }
}

/// What can be done in the builder.
#[derive(Commands)]
#[commands(prefix = "builder")]
pub(crate) enum BuilderCommand {
    /// A press on a cell, with the button that takes away or not.
    #[command(internal)]
    Press {
        /// The cell.
        cell: Cell,
        /// Whether it takes a brick away.
        takes: bool,
    },
    /// The pointer is over a cell, or over none.
    #[command(internal)]
    Over(Option<Cell>),
    /// The press goes on to a cell.
    #[command(internal)]
    DrawTo(Cell),
    /// A press beside the cells, or with a button that does nothing.
    #[command(internal)]
    PressBeside,
    /// Moves the place the keys are at.
    #[command(internal)]
    Move {
        /// By so many columns.
        across: i8,
        /// By so many rows.
        down: i8,
    },
    /// Lays a brick where the keys are, or takes one away.
    #[command(internal)]
    Here {
        /// Whether it takes a brick away.
        takes: bool,
    },
    /// Chooses the material that is laid.
    #[command(not_scriptable)]
    Material(Material),
    /// Chooses the place that is behind the wall.
    #[command(not_scriptable)]
    Place(Place),
    /// Draws both sides at once, or one.
    #[command(not_scriptable, shortcut = "M")]
    Mirror(bool),
    /// Marks the bricks that keep others up, or not.
    #[command(not_scriptable, shortcut = "H")]
    ShowHolds(bool),
    /// Rings the bricks with a fault.
    #[command(not_scriptable)]
    ShowFaults,
    /// Takes the last change back.
    #[command(not_scriptable, shortcut = "Ctrl+Z")]
    Undo,
    /// Makes the change again that was taken back.
    #[command(not_scriptable, shortcut = "Ctrl+Y", shortcut = "Ctrl+Shift+Z")]
    Redo,
    /// Asks for the wall's name.
    #[command(not_scriptable, shortcut = "F2")]
    Rename,
    /// The name as it is typed.
    #[command(internal)]
    Typed(String),
    /// Gives the wall the typed name.
    #[command(not_scriptable)]
    TakeName,
    /// Leaves the name as it was.
    #[command(internal)]
    KeepName,
    /// Has the keys go to the field.
    #[command(internal)]
    TakeFocus,
    /// Tries the wall at once.
    #[command(not_scriptable, shortcut = "F5")]
    TryIt,
    /// Begins another wall.
    #[command(not_scriptable)]
    NewWall,
    /// Goes on with a copy of the wall.
    #[command(not_scriptable)]
    CopyWall,
    /// Saves the wall as a file.
    #[command(not_scriptable, shortcut = "Ctrl+S")]
    SaveWall,
    /// Goes back to the home page. The wall is kept.
    #[command(not_scriptable)]
    GoHome,
}

impl BuilderCommand {
    /// What the window does for a command that is more than building.
    pub(super) fn asks(&self) -> Option<AppCommand> {
        match self {
            BuilderCommand::TryIt => Some(AppCommand::TryIt),
            BuilderCommand::NewWall => Some(AppCommand::NewWall),
            BuilderCommand::CopyWall => Some(AppCommand::CopyWall),
            BuilderCommand::SaveWall => Some(AppCommand::SaveWall),
            BuilderCommand::GoHome => Some(AppCommand::GoHome),
            _ => None,
        }
    }
}

impl Component for Builder {
    type Command = BuilderCommand;

    fn view(&self) -> Element<BuilderCommand> {
        let page = responsive(|builder: &Builder, room: Room| {
            if room.width() >= BESIDE {
                let pane = scroll(builder.pane()).around(Inset::of(14.0, 14.0));
                let pane = pane.width(Length::Fixed(PANE)).height(Length::Fill);
                let field = builder.field(room.width() - PANE, room.height());
                row![pane, divider(), field].spacing(0.0)
            } else {
                let field = builder.field(room.width(), room.height() * 0.62);
                let pane = scroll(builder.pane()).around(Inset::of(8.0, 14.0));
                col![field, pane.height(Length::Fill)].spacing(0.0)
            }
        });
        let name = Text::data(self.draft.wall().name());
        col![self.bar(), page.height(Length::Fill)]
            .spacing(0.0)
            .model(&self.shelf)
            .window_title(t!("builder-window", name = name))
            .dialog(self.naming.as_ref().map(|name| self.name_dialog(name)))
    }

    fn command_state(&self, command: &BuilderCommand) -> CommandState {
        let (can, reason) = match command {
            BuilderCommand::Undo => (self.draft.can_undo(), t!("nothing-to-undo")),
            BuilderCommand::Redo => (self.draft.can_redo(), t!("nothing-to-redo")),
            BuilderCommand::TryIt => (self.is_playable(), t!("wall-is-faulty")),
            BuilderCommand::NewWall | BuilderCommand::CopyWall => {
                (!self.shelf.get().is_full(), t!("shelf-full", most = MOST))
            }
            BuilderCommand::ShowFaults => (!self.faults.is_empty(), t!("nothing-wrong")),
            BuilderCommand::TakeName => {
                let name = self.naming.as_deref().unwrap_or_default();
                (dukui::text::safe_name(name, NAME_LETTERS).is_some(), t!("needs-name"))
            }
            _ => return CommandState::available(),
        };
        if can { CommandState::available() } else { CommandState::unavailable(reason) }
    }

    fn run(&mut self, command: BuilderCommand, cx: &mut Cx<Builder>) {
        let has_changed = match command {
            BuilderCommand::Press { cell, takes } => {
                self.cursor = cell;
                self.put(cell, takes)
            }
            BuilderCommand::DrawTo(cell) => {
                self.under = Some(cell);
                self.draft.draw_to(cell)
            }
            BuilderCommand::Here { takes } => {
                let changed = self.put(self.cursor, takes);
                self.say_here(cx);
                changed
            }
            BuilderCommand::Undo => self.draft.undo(),
            BuilderCommand::Redo => self.draft.redo(),
            BuilderCommand::Place(place) => self.draft.set_place(place),
            BuilderCommand::TakeName => {
                self.naming.take().is_some_and(|name| self.draft.rename(&name))
            }
            _ => {
                self.look(command, cx);
                false
            }
        };
        if has_changed {
            self.changed(cx);
        }
    }
}

impl Builder {
    fn put(&mut self, cell: Cell, takes: bool) -> bool {
        if takes { self.draft.take(cell) } else { self.draft.lay(cell) }
    }

    /// Does what changes how the wall is shown, and not the wall.
    fn look(&mut self, command: BuilderCommand, cx: &mut Cx<Builder>) {
        match command {
            BuilderCommand::Over(cell) => self.under = cell,
            BuilderCommand::PressBeside => self.draft.lift(),
            BuilderCommand::Move { across, down } => {
                let to = |at: u8, by: i8, count: u8| at.saturating_add_signed(by).min(count - 1);
                self.cursor.column = to(self.cursor.column, across, COLUMNS);
                self.cursor.row = to(self.cursor.row, down, ROWS);
                self.under = None;
                self.say_here(cx);
            }
            BuilderCommand::Material(material) => {
                self.draft.set_material(material);
                cx.announce(material.label());
            }
            BuilderCommand::Mirror(on) => self.draft.set_mirror(on),
            BuilderCommand::ShowHolds(on) => self.shows_holds = on,
            BuilderCommand::ShowFaults => {
                self.shows_faults = true;
                for fault in &self.faults {
                    cx.announce(words::fault_places(fault));
                }
            }
            BuilderCommand::Rename => {
                self.naming = Some(self.draft.wall().name().to_owned());
            }
            BuilderCommand::Typed(name) => self.naming = Some(name),
            BuilderCommand::KeepName => self.naming = None,
            BuilderCommand::TakeFocus => cx.focus("board"),
            _ => {}
        }
    }

    /// Has the reader say what is where the keys are.
    fn say_here(&self, cx: &mut Cx<Builder>) {
        cx.announce(words::cell(self.cursor, self.draft.wall().brick(self.cursor)));
    }

    /// The bar of commands over the page, and what tries the wall at its
    /// end, which says its key and why it can't.
    fn bar(&self) -> Element<BuilderCommand> {
        let key = TextStyle::body().size(11.0);
        let words = row![text(t!("builder-try-it")), text(t!("key-f5")).style(key)];
        let try_it = button(BuilderCommand::TryIt).content(words.spacing(8.0).align(Align::Center));
        let bar = command_bar![
            menu::submenu(t!("wall"), Builder::wall_menu),
            menu::item(BuilderCommand::Undo),
            menu::item(BuilderCommand::Redo),
            menu::separator(),
            menu::check_item(self.draft.mirrors(), BuilderCommand::Mirror),
            menu::check_item(self.shows_holds, BuilderCommand::ShowHolds),
        ]
        .inline();
        let bar = row![bar.into_element().width(Length::Fill), try_it].align(Align::Center);
        col![bar.padding(Inset::of(4.0, 10.0).start(4.0)), divider()].spacing(0.0)
    }

    fn wall_menu(&self) -> Menu<BuilderCommand> {
        menu![
            t!("wall"),
            menu::item(BuilderCommand::NewWall),
            menu::item(BuilderCommand::Rename),
            menu::item(BuilderCommand::CopyWall),
            menu::item(BuilderCommand::SaveWall),
            menu::separator(),
            menu::item(BuilderCommand::GoHome),
        ]
    }

    /// The materials with their keys, and the places.
    fn pane(&self) -> Element<BuilderCommand> {
        let title = |words: Text| {
            text(words)
                .style(TextStyle::body().size(12.5).weight(Weight::Semibold))
                .into_element()
                .heading_level(2)
        };
        let chosen = self.draft.material();
        let materials = choice(chosen, BuilderCommand::Material)
            .drawn(move |&material| material_row(material, material == chosen))
            .describe(|&material| words::material_about(material))
            .spacing(2.0);
        let place = self.draft.wall().place();
        let places = choice(place, BuilderCommand::Place)
            .drawn(move |&one| place_card(one, one == place))
            .describe(|&place| words::place_about(place))
            .spacing(6.0);
        let about = text(words::material_about(chosen))
            .style(TextStyle::body().size(12.0))
            .color(Token::Muted);
        col![title(t!("material")), materials, about, title(t!("place-behind")), places]
            .spacing(8.0)
    }

    /// The field in a room of `width` and `height`, and what is wrong.
    fn field(&self, width: f64, height: f64) -> Element<BuilderCommand> {
        let room = Size::new((width - 28.0).max(1.0), (height - UNDER).max(1.0));
        let board = board::board(self, room);
        let col = col![board, self.verdict()].spacing(10.0);
        col.width(Length::Fixed(width)).padding(Inset::of(12.0, 14.0))
    }

    /// What is wrong with the wall, or that it stands.
    fn verdict(&self) -> Element<BuilderCommand> {
        if !self.has_bricks() {
            return text(t!("pick-and-draw")).color(Token::Muted).into_element();
        }
        let Some(fault) = self.faults.first() else {
            let count = self.draft.wall().bricks().count();
            return text(t!("wall-stands", bricks = count)).color(Token::Muted).into_element();
        };
        let warn = TextStyle::body().size(13.0).weight(Weight::Semibold);
        let more = self.faults.len() - 1;
        let words = wrap![
            text(words::fault(fault)).style(warn).color(Token::Warn),
            text(words::fault_about(fault.kind)).color(Token::Muted),
            (more > 0).then(|| text(t!("more-faults", count = more)).color(Token::Muted)),
        ];
        row![
            words.spacing(8.0).width(Length::Fill),
            (!fault.bricks.is_empty()).then(|| link(BuilderCommand::ShowFaults)),
        ]
        .spacing(8.0)
        .align(Align::Center)
    }

    fn name_dialog(&self, name: &str) -> Dialog<BuilderCommand> {
        let field = text_field(name, BuilderCommand::Typed)
            .max_length(NAME_LETTERS)
            .on_submit(BuilderCommand::TakeName)
            .accessible_name(t!("wall-name"))
            .initial_focus();
        let content = col![text(t!("name-the-wall")).heading(), field].spacing(10.0);
        dialog(content).button(BuilderCommand::TakeName).on_cancel(BuilderCommand::KeepName)
    }
}

fn material_row(material: Material, is_chosen: bool) -> Element<BuilderCommand> {
    let key = TextStyle::body().size(11.0).numerals(Numerals::Tabular);
    let number = material as u32 + 1;
    let row = row![
        scenes::brick(material).width(Length::Fixed(44.0)).height(Length::Fixed(22.0)),
        text(material.label()).style(TextStyle::body().size(12.5)),
        spacer(),
        text(format::number(number)).style(key).color(Token::Muted),
    ]
    .spacing(9.0)
    .align(Align::Center)
    .width(Length::Fixed(PANE - 28.0))
    .padding(Inset::of(4.0, 7.0));
    if is_chosen { row.border(Border::Chosen) } else { row }
}

fn place_card(place: Place, is_chosen: bool) -> Element<BuilderCommand> {
    let name = text(place.label()).style(TextStyle::body().size(11.5)).single_line();
    let picture = scenes::place(place).height(Length::Fixed(40.0));
    let card = card(name).picture(picture).width(Length::Fixed((PANE - 34.0) / 2.0));
    if is_chosen { card.border(Border::Chosen) } else { card.into_element() }
}
