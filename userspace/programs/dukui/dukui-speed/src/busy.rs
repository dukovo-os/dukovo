// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app at work: a list whose first row holds a busy bar, a button that
//! opens a dialog with one, and a button whose command computes on the UI
//! thread for [`COMPUTES`]. The rows of motion measure it
//! (`rows/motion.rs`). A busy bar's shine does not move until the render
//! thread runs widgets' loops (`docs/deferred.md`).

use std::time::{Duration, Instant};

use dukui::prelude::*;

/// The window's size, as the counter's.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The button that opens the dialog.
pub const SHOW: &str = "Show Progress";

/// The dialog's button.
pub const DONE: &str = "Done";

/// The button that computes.
pub const COMPUTE: &str = "Compute";

/// The keys that compute, which a row presses so that no pointer moves over
/// the window.
pub const COMPUTE_KEYS: &str = "Ctrl+B";

/// How long the computing takes.
pub const COMPUTES: Duration = Duration::from_millis(300);

/// The rows of the list.
const ROWS: u32 = 50;

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    App::new(id).window(|| Window::new(Busy::default()).size(SIZE.0, SIZE.1))
}

/// The list, and whether the dialog shows.
#[derive(Debug)]
pub struct Busy {
    rows: Vec<u32>,
    open: bool,
}

impl Default for Busy {
    fn default() -> Busy {
        Busy { rows: (0..ROWS).collect(), open: false }
    }
}

/// What a person can do in the app.
#[derive(Commands)]
pub enum BusyCommand {
    /// Opens the dialog.
    Show,
    /// Closes it.
    Done,
    /// Computes on the UI thread.
    #[command(shortcut = "Ctrl+B")]
    Compute,
}

impl Busy {
    fn rows(&self) -> &[u32] {
        &self.rows
    }

    fn row(row: u32) -> Element<BusyCommand> {
        if row == 0 {
            progress::busy().into_element()
        } else {
            text(t!("busy-row", number = row)).into_element()
        }
    }
}

impl Component for Busy {
    type Command = BusyCommand;

    fn view(&self) -> Element<BusyCommand> {
        col![
            row![button(BusyCommand::Show), button(BusyCommand::Compute)],
            list(Self::rows, |_: &Busy, row: &u32| Self::row(*row)),
        ]
        .padding(Space::Margin)
        .dialog(self.open.then(|| dialog(progress::busy()).button(BusyCommand::Done)))
    }

    fn run(&mut self, command: BusyCommand, _cx: &mut Cx<Self>) {
        match command {
            BusyCommand::Show => self.open = true,
            BusyCommand::Done => self.open = false,
            BusyCommand::Compute => compute(COMPUTES),
        }
    }
}

/// Keeps the thread computing for `span`.
fn compute(span: Duration) {
    let until = Instant::now() + span;
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    #[test]
    fn the_dialog_opens_and_closes_and_the_computing_takes_its_time() {
        let mut app = TestApp::new(app("org.dukovo.speed.busy"));
        app.expect(Role::Button, SHOW);
        app.expect(Role::Button, COMPUTE);
        // A list's row is one node, which has no name where it holds the bar.
        app.expect(Role::ListItem, "");
        app.click(Role::Button, SHOW);
        app.expect(Role::ProgressBar, "");
        app.expect(Role::Button, DONE);
        app.click(Role::Button, DONE);
        app.expect_none(Role::Button, DONE);
        let began = Instant::now();
        app.press(COMPUTE_KEYS);
        assert!(began.elapsed() >= COMPUTES);
    }
}
