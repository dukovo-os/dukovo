// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The builder's field: two canvases on each other. The lower one draws the
//! place, the bricks and the grid, and is drawn again only when the wall
//! changes. The upper one has what follows the hand: the cell the keys are
//! at, its mirror, the rings, the presses, the keys, and a node for each
//! cell, by which a screen reader builds.

use dukui::access::{Action, Role, State};
use dukui::layout::{Rect, Size, Vector};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::Color;
use dukui::widget::{KeyEvent, PointerButton, PointerEvent, PointerPhase};
use dukui::{CanvasCx, CanvasNode};

use super::{Builder, BuilderCommand};
use crate::app::words;
use crate::draw::{self, Look};
use crate::walls::{COLUMNS, Cell, Cells, Material, ROWS};

/// The field as it is drawn: 16 cells of 40 by 19, a ceiling over them, and
/// the room under the lowest row in which the paddle would be.
const FIELD: Size = Size::new(640.0, 440.0);
const CELL: Size = Size::new(40.0, 19.0);
const TOP: f64 = 20.0;
/// The lines of the grid over a place.
const GRID: Color = Color::rgb8(200, 220, 255);
const GRID_SHOWS: f32 = 0.14;

/// Where the cells are in a field that is `scale` times [`FIELD`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lie {
    scale: f64,
}

impl Lie {
    /// The largest that fits in `room`.
    fn fitting(room: Size) -> Lie {
        let scale = (room.width / FIELD.width).min(room.height / FIELD.height);
        Lie { scale: scale.max(0.1) }
    }

    fn size(self) -> Size {
        Size::new(FIELD.width * self.scale, FIELD.height * self.scale)
    }

    fn cell(self) -> Size {
        Size::new(CELL.width * self.scale, CELL.height * self.scale)
    }

    fn corner(self) -> Point {
        Point::new(0.0, TOP * self.scale)
    }

    fn place(self, cell: Cell) -> Rect {
        draw::brick_at(cell, self.corner(), self.cell())
    }

    fn at(self, point: Point) -> Option<Cell> {
        let size = self.cell();
        let column = (point.x / size.width).floor();
        let row = ((point.y - self.corner().y) / size.height).floor();
        let is_in =
            (0.0..f64::from(COLUMNS)).contains(&column) && (0.0..f64::from(ROWS)).contains(&row);
        is_in.then_some(Cell { column: column as u8, row: row as u8 })
    }
}

/// What of the upper canvas follows the hand.
#[derive(Clone, PartialEq)]
struct Marks {
    at: Cell,
    mirrors: bool,
    holds: Cells,
    faults: Cells,
    scale: u64,
}

/// The field of `builder`, as large as `room` lets it be.
pub(super) fn board(builder: &Builder, room: Size) -> Element<BuilderCommand> {
    let lie = Lie::fitting(room);
    let wall = builder.draft.wall().clone();
    let key = (wall.clone(), lie.scale.to_bits());
    let lower = canvas(move |painter, cx: &CanvasCx<'_, '_>| {
        let look = Look::of(cx.scheme(), |token| cx.color(token));
        draw::scene(painter, look, cx.size(), wall.place());
        grid(painter, look, lie);
        draw::bricks_of(painter, look, &wall, lie.corner(), lie.cell());
    });
    let ringed = builder.faults.iter().flat_map(|fault| &fault.bricks).copied();
    let marks = Marks {
        at: builder.under.unwrap_or(builder.cursor),
        mirrors: builder.draft.mirrors(),
        holds: builder.holds(),
        faults: if builder.shows_faults { ringed.collect() } else { Cells::default() },
        scale: lie.scale.to_bits(),
    };
    let drawn = marks.clone();
    let upper = canvas(move |painter, cx: &CanvasCx<'_, '_>| {
        let look = Look::of(cx.scheme(), |token| cx.color(token));
        mark(painter, look, lie, &drawn);
    });
    let before = builder.under;
    let upper = upper
        .redraw_when(&marks)
        .describe(t!("builder-field", name = Text::data(builder.draft.wall().name())))
        .accessible(nodes(builder, lie))
        .on_pointer(move |event| pointed(&event, lie, before))
        .on_key(|event| typed(&event))
        .focusable();
    let size = lie.size();
    let (wide, high) = (Length::Fixed(size.width), Length::Fixed(size.height));
    let upper = upper.own_focus_ring().initial_focus().id("board");
    stack![lower.redraw_when(&key).width(wide).height(high), upper.width(wide).height(high)]
        .keep_direction()
        .width(wide)
        .height(high)
}

/// The faint lines between the cells.
fn grid(painter: &mut Painter<'_>, look: Look, lie: Lie) {
    let color = match look {
        Look::Colors(_) => GRID.with_alpha(GRID_SHOWS),
        Look::Contrast(contrast) => contrast.ink.with_alpha(0.35),
    };
    let (cell, top) = (lie.cell(), lie.corner().y);
    let size = Size::new(cell.width * f64::from(COLUMNS), cell.height * f64::from(ROWS));
    for column in 1..COLUMNS {
        let x = (f64::from(column) * cell.width).round();
        painter.fill(&Rect::new(Point::new(x, top), Size::new(1.0, size.height)), color);
    }
    for row in 0..=ROWS {
        let y = (top + f64::from(row) * cell.height).round();
        painter.fill(&Rect::new(Point::new(0.0, y), Size::new(size.width, 1.0)), color);
    }
}

/// Draws what follows the hand.
fn mark(painter: &mut Painter<'_>, look: Look, lie: Lie, marks: &Marks) {
    let color = look.mark();
    let line = StrokeStyle::new(2.0);
    for cell in marks.holds.iter() {
        let middle = lie.place(cell).center();
        let radius = lie.cell().height * 0.2;
        painter.fill(&Circle::new(middle, radius + 1.5), Color::rgb8(0, 0, 0).with_alpha(0.6));
        painter.fill(&Circle::new(middle, radius), color);
    }
    for cell in marks.faults.iter() {
        let ring = RoundedRect::new(lie.place(cell).outset(1.0), 3.0);
        painter.stroke(&ring, look.fault(), &line);
    }
    let place = lie.place(marks.at);
    painter.fill(&place, color.with_alpha(0.28));
    painter.stroke(&place, color, &line);
    if marks.mirrors {
        let dashed = StrokeStyle::new(2.0).dashes(&[5.0, 4.0]);
        painter.stroke(&lie.place(marks.at.mirrored()), color, &dashed);
        let mut middle = Path::new();
        let x = lie.size().width / 2.0;
        middle.move_to(Point::new(x, lie.corner().y));
        middle.line_to(Point::new(x, 0.0) + Vector::new(0.0, lie.size().height * 0.72));
        painter.stroke(&middle, color.with_alpha(0.7), &StrokeStyle::new(1.5).dashes(&[6.0, 6.0]));
    }
}

/// What a pointer over the field does. `before` is the cell it was over.
fn pointed(event: &PointerEvent, lie: Lie, before: Option<Cell>) -> Option<BuilderCommand> {
    let cell = lie.at(event.position());
    match event.phase() {
        PointerPhase::Down => {
            let takes = match event.button() {
                None | Some(PointerButton::Primary) => false,
                Some(PointerButton::Secondary) => true,
                Some(_) => return Some(BuilderCommand::PressBeside),
            };
            Some(
                cell.map_or(BuilderCommand::PressBeside, |cell| BuilderCommand::Press {
                    cell,
                    takes,
                }),
            )
        }
        PointerPhase::Move if event.buttons().iter().next().is_some() => {
            cell.filter(|_| cell != before).map(BuilderCommand::DrawTo)
        }
        PointerPhase::Move | PointerPhase::Enter => {
            (cell != before).then_some(BuilderCommand::Over(cell))
        }
        PointerPhase::Leave | PointerPhase::Cancel => {
            before.is_some().then_some(BuilderCommand::Over(None))
        }
        _ => None,
    }
}

/// What a key does in the field: the arrows, Space, Delete, and 1 to 6 for
/// the materials.
fn typed(event: &KeyEvent) -> Option<BuilderCommand> {
    let modifiers = event.modifiers();
    if modifiers.alt || modifiers.logo || modifiers.control {
        return None;
    }
    let step = |across, down| Some(BuilderCommand::Move { across, down });
    let number = match event.code() {
        KeyCode::ArrowLeft => return step(-1, 0),
        KeyCode::ArrowRight => return step(1, 0),
        KeyCode::ArrowUp => return step(0, -1),
        KeyCode::ArrowDown => return step(0, 1),
        KeyCode::Space => return Some(BuilderCommand::Here { takes: false }),
        KeyCode::Delete | KeyCode::Backspace => return Some(BuilderCommand::Here { takes: true }),
        KeyCode::Digit1 | KeyCode::Numpad1 => 0,
        KeyCode::Digit2 | KeyCode::Numpad2 => 1,
        KeyCode::Digit3 | KeyCode::Numpad3 => 2,
        KeyCode::Digit4 | KeyCode::Numpad4 => 3,
        KeyCode::Digit5 | KeyCode::Numpad5 => 4,
        KeyCode::Digit6 | KeyCode::Numpad6 => 5,
        _ => return None,
    };
    Some(BuilderCommand::Material(Material::ALL[number]))
}

/// A node for each cell in its row. Its press lays a brick, and its menu
/// takes it away.
fn nodes(builder: &Builder, lie: Lie) -> Vec<CanvasNode<BuilderCommand>> {
    let wall = builder.draft.wall();
    let node = |cell: Cell| {
        CanvasNode::new(lie.place(cell), Role::GridCell)
            .key((cell.column, cell.row))
            .name(words::cell(cell, wall.brick(cell)))
            .states((cell == builder.cursor).then_some(State::Focused))
            .actions([
                (Action::Default, BuilderCommand::Press { cell, takes: false }),
                (Action::ShowMenu, BuilderCommand::Press { cell, takes: true }),
            ])
    };
    let row = |row: u8| {
        let first = lie.place(Cell { column: 0, row });
        let wide = Size::new(first.width() * f64::from(COLUMNS), first.height());
        CanvasNode::new(Rect::new(first.origin, wide), Role::Row)
            .key(row)
            .name(t!("row", row = row + 1))
            .children((0..COLUMNS).map(|column| node(Cell { column, row })))
    };
    (0..ROWS).map(row).collect()
}
