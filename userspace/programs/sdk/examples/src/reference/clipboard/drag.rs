// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drag and drop, by a board of tasks.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(CommandArg, Clone, Debug, PartialEq)]
struct Task(String);

struct Board {
    todo: Vec<Task>,
    done: Vec<Task>,
}

#[derive(Commands)]
enum BoardCommand {
    /// Takes the task dropped on the done list.
    #[command(internal)]
    Finish(Carried<DropData>),
    /// Moves the first task to the done list, without dragging it.
    #[command(standard = MoveTo)]
    MoveFirst,
}

impl Component for Board {
    type Command = BoardCommand;

    fn view(&self) -> Element<BoardCommand> {
        col![
            text(t!("board-todo", count = self.todo.len())),
            button(BoardCommand::MoveFirst),
            // ANCHOR: DragData
            // ANCHOR: drag
            self.todo.first().map(|_| text(t!("board-first")).drag(Self::carry)),
            // ANCHOR_END: drag
            // ANCHOR_END: DragData
            // ANCHOR: drop
            text(t!("board-done", count = self.done.len()))
                .drop(&[DataKind::own::<Task>()], |data| {
                    BoardCommand::Finish(Carried::new(data))
                })
                .accepts(Self::accept),
            // ANCHOR_END: drop
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    // ANCHOR: DropData
    fn run(&mut self, command: BoardCommand, _cx: &mut Cx<Self>) {
        match command {
            BoardCommand::Finish(dropped) => {
                if let Some(task) = dropped.into_inner().own::<Task>() {
                    self.todo.retain(|open| *open != task);
                    self.done.push(task);
                }
            }
            BoardCommand::MoveFirst if !self.todo.is_empty() => {
                self.done.push(self.todo.remove(0));
            }
            BoardCommand::MoveFirst => {}
        }
    }
    // ANCHOR_END: DropData
}

impl Board {
    // ANCHOR: DropOperation
    fn carry(&self) -> DragData {
        let task = self.todo.first().cloned().unwrap_or(Task(String::new()));
        let text = DragData::text(task.0.clone());
        DragData::own(task).and(text).operations(&[DropOperation::Move])
    }
    // ANCHOR_END: DropOperation

    // ANCHOR: DropOffer
    /// Takes a task only as a move.
    fn accept(&self, offer: &DropOffer) -> Option<DropOperation> {
        (offer.proposed() == DropOperation::Move).then_some(DropOperation::Move)
    }
    // ANCHOR_END: DropOffer
}

fn board() -> Board {
    Board { todo: vec![Task("Book the flights".to_owned())], done: Vec::new() }
}

#[dukui::preview]
fn drag_picture() -> App {
    shown(board, 320.0, 140.0)
}

#[test]
fn a_task_dragged_to_done_is_finished() {
    let mut app = TestApp::showing(board());
    app.drag((Role::Label, "Drag the first task"), (Role::Label, "Nothing is done"));
    app.expect(Role::Label, "1 task done");
}
