// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app in which something always moves: a mark over a list that a spring
//! carries to the window's other end each second, before it has come to rest
//! at this one. A button opens a dialog with such a mark, and another computes
//! on the UI thread for [`COMPUTES`], which must not stop what moves. In a
//! window of its own the mark is a layer that the render thread moves; in a
//! row of the list, where [`Place::Row`] has it, it is painted with the row.
//! The rows of motion measure both (`rows/motion.rs`).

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

/// The keys that open another window like the first.
pub const ANOTHER_KEYS: &str = "Ctrl+N";

/// How long the computing takes.
pub const COMPUTES: Duration = Duration::from_millis(300);

/// The rows of the list.
const ROWS: u32 = 50;

/// The room the mark has where it rests.
const MARK: f64 = 80.0;

/// How far the mark goes, which the dialog has room for as well.
const FAR: f64 = 200.0;

/// Between two turns of the mark.
const TURN: Duration = Duration::from_secs(1);

/// The seconds in which the mark's spring gets about to its end: more than
/// [`TURN`], so that it never rests.
const RESPONSE: f64 = 2.0;

/// Where the mark is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Over the list.
    Window,
    /// In the list's first row.
    Row,
}

/// The app, with the ID `id` and its mark at `place`.
pub fn app(id: &str, place: Place) -> App {
    App::new(id).window(move || window(place))
}

/// A window with its mark at `place`.
fn window(place: Place) -> Window<Moving> {
    Window::new(Moving::new(place)).size(SIZE.0, SIZE.1)
}

/// The list, where the mark is and which end it goes to, and whether the
/// dialog shows.
#[derive(Debug)]
pub struct Moving {
    rows: Vec<u32>,
    place: Place,
    far: bool,
    open: bool,
}

/// What a person can do in the app.
#[derive(Commands)]
pub enum MotionCommand {
    /// Sends the mark to its other end.
    #[command(internal)]
    Turn,
    /// Opens the dialog.
    Show,
    /// Closes it.
    Done,
    /// Computes on the UI thread.
    #[command(shortcut = "Ctrl+B")]
    Compute,
    /// Opens another window with a mark that moves.
    #[command(shortcut = "Ctrl+N")]
    Another,
}

impl Moving {
    fn new(place: Place) -> Moving {
        Moving { rows: (0..ROWS).collect(), place, far: false, open: false }
    }

    fn rows(&self) -> &[u32] {
        &self.rows
    }

    fn row(&self, row: u32) -> Element<MotionCommand> {
        if row == 0 && self.place == Place::Row {
            return self.mark();
        }
        text(t!("motion-row", number = row)).into_element()
    }

    /// The mark, on its way to the end that `far` says.
    fn mark(&self) -> Element<MotionCommand> {
        text(t!("motion-mark"))
            .width(Length::Fixed(MARK))
            .offset_x(if self.far { FAR } else { 0.0 })
            .animate(Motion::spring(RESPONSE, 1.0))
    }
}

impl Component for Moving {
    type Command = MotionCommand;

    fn view(&self) -> Element<MotionCommand> {
        col![
            row![button(MotionCommand::Show), button(MotionCommand::Compute)],
            (self.place == Place::Window).then(|| self.mark()),
            list(Self::rows, |shown: &Moving, row: &u32| shown.row(*row)),
        ]
        .padding(Space::Margin)
        .dialog(self.open.then(|| {
            let room = row![self.mark()].width(Length::Fixed(FAR + MARK));
            dialog(room).button(MotionCommand::Done)
        }))
    }

    fn subscriptions(&self) -> Subscriptions<MotionCommand> {
        subscriptions![every(TURN, |_| MotionCommand::Turn)]
    }

    fn run(&mut self, command: MotionCommand, cx: &mut Cx<Self>) {
        match command {
            MotionCommand::Turn => self.far = !self.far,
            MotionCommand::Show => self.open = true,
            MotionCommand::Done => self.open = false,
            MotionCommand::Compute => compute(COMPUTES),
            MotionCommand::Another => {
                cx.open_window(window(self.place));
            }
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

    const ID: &str = "org.dukovo.speed.motion";

    #[test]
    fn the_mark_is_over_the_list_or_in_its_first_row() {
        let mut window = TestApp::new(app(ID, Place::Window));
        window.expect(Role::Label, "Moving");
        window.expect(Role::ListItem, "Row 0");
        // One app runs on a thread at a time.
        drop(window);
        let mut row = TestApp::new(app(ID, Place::Row));
        row.expect_none(Role::Label, "Moving");
        row.expect(Role::ListItem, "Moving");
    }

    #[test]
    fn the_mark_turns_each_second_before_it_rests() {
        let mut app = TestApp::new(app(ID, Place::Row));
        app.click(Role::Button, SHOW);
        let targets = [(); 3].map(|()| {
            app.advance(TURN);
            app.find(Role::Label, "Moving").motion().map(|moving| moving.target)
        });
        // The first second of the clock may begin before the first of these.
        let there = [Some(FAR), Some(0.0), Some(FAR)];
        let back = [Some(0.0), Some(FAR), Some(0.0)];
        assert!(targets == there || targets == back, "{targets:?}");
    }

    #[test]
    fn the_dialog_opens_and_closes_and_the_computing_takes_its_time() {
        let mut app = TestApp::new(app(ID, Place::Row));
        app.expect(Role::Button, COMPUTE);
        app.expect(Role::ListItem, "Moving");
        app.click(Role::Button, SHOW);
        app.expect(Role::Label, "Moving");
        app.click(Role::Button, DONE);
        app.expect_none(Role::Button, DONE);
        let began = Instant::now();
        app.press(COMPUTE_KEYS);
        assert!(began.elapsed() >= COMPUTES);
    }

    #[test]
    fn another_window_has_a_mark_of_its_own() {
        let mut app = TestApp::new(app(ID, Place::Window));
        app.press(ANOTHER_KEYS);
        assert_eq!(app.windows(), 2);
        app.expect(Role::Label, "Moving");
    }
}
