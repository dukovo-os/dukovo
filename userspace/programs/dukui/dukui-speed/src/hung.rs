// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reads that never return: the app starts [`HUNG`] blocking tasks, each of
//! which reads a pipe that nobody writes. An app that is quick beside them
//! does not let a stopped disk or service slow a person.

use std::io::Read;

use dukui::prelude::*;

/// The tasks that wait, which are all the blocking pool gives an app.
pub const HUNG: usize = 64;

/// The model whose start makes the tasks.
#[derive(Debug)]
pub struct Hung;

/// What makes them wait, and what one would say if its read returned.
#[derive(Commands)]
#[commands(model = Hung)]
pub enum HungCommand {
    /// Starts the tasks.
    #[command(internal)]
    Wait,
    /// A read returned.
    #[command(internal)]
    Returned(u64),
}

impl Model for Hung {
    type Command = HungCommand;

    fn start(&self, cx: &mut ModelCx<Hung>) {
        cx.run_next(HungCommand::Wait);
    }

    fn run(&mut self, command: HungCommand, cx: &mut ModelCx<Hung>) {
        match command {
            HungCommand::Wait => {
                for _ in 0..HUNG {
                    cx.spawn_blocking(read_forever, HungCommand::Returned);
                }
            }
            HungCommand::Returned(_) => {}
        }
    }
}

/// Reads a pipe whose write end this thread holds and never writes. Returns
/// the bytes read, which is only when there is no pipe to be had.
fn read_forever() -> u64 {
    let Ok((mut reader, _writer)) = std::io::pipe() else { return 0 };
    let read = reader.read(&mut [0]).unwrap_or_default();
    read as u64
}

#[cfg(test)]
mod tests {
    use dukui::testing;

    use super::*;

    #[test]
    fn each_task_the_pool_gives_an_app_is_taken() {
        let effects = testing::run(&mut Hung, HungCommand::Wait);
        assert_eq!(effects.tasks().len(), HUNG);
    }
}
