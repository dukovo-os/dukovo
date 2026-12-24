// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app as it was after a step, in a window of its own beside the one
//! with the previews.
//!
//! That one has the session, and says what the copy of the app shows
//! ([`Was`]). This one shows it and tells the copy what the person does in
//! it. When the person closes it, it has the copy end, and the session hears
//! that as it hears any program's end.

use std::sync::{Arc, Weak};

use dukui::prelude::*;
use dukui_host::wire::Tell;
use dukui_host::{Cursor, Input, Room as Pixels};
use window_parts::ground::measured;

use super::live::{Sends, live};
use super::stage::Stage;
use crate::session::picture::Picture;
use crate::session::screen::{Runs, past};

/// The least size of the window: enough of a window's title to read.
const LEAST_SIZE: Size = Size { width: 200.0, height: 120.0 };

/// What the copy of the app shows, and the room there is for it.
#[derive(Default)]
pub struct Was {
    shown: Option<Shown>,
    room: Option<Pixels>,
}

/// What a copy shows.
#[derive(Clone)]
pub struct Shown {
    number: u64,
    title: String,
    picture: Picture,
    cursor: Option<Cursor>,
    runs: Weak<dyn Runs>,
}

impl Shown {
    /// What `copy` shows now.
    pub fn of<R: Runs>(copy: &past::Shown<'_, R>) -> Shown {
        let scene = copy.scene;
        Shown {
            number: copy.number,
            title: scene.title.clone(),
            picture: scene.picture.to_show(),
            cursor: scene.cursor,
            runs: Weak::clone(&copy.runs) as Weak<dyn Runs>,
        }
    }
}

/// What the two windows tell each other.
#[derive(Commands)]
#[commands(prefix = "was", model = Was)]
pub enum WasCommand {
    /// The copy shows this now, or there is none.
    #[command(internal)]
    Shows(Carried<Option<Shown>>),
    /// The room for its picture is this wide and this high, in pixels, of
    /// which so many are a point.
    #[command(internal)]
    HasRoom(u32, u32, f64),
}

impl Model for Was {
    type Command = WasCommand;

    fn run(&mut self, command: WasCommand, _cx: &mut ModelCx<Was>) {
        match command {
            WasCommand::Shows(shown) => self.shown = shown.into_inner(),
            WasCommand::HasRoom(width, height, scale) => {
                self.room = Some(Pixels { width, height, scale });
            }
        }
    }
}

impl Was {
    /// One of a copy that shows `picture` and does nothing.
    #[cfg(test)]
    pub fn showing(title: &str, picture: &Picture) -> Was {
        let runs: Weak<crate::session::screen::tests::Fake> = Weak::new();
        let (title, picture) = (title.to_owned(), picture.to_show());
        Was { shown: Some(Shown { number: 1, title, picture, cursor: None, runs }), room: None }
    }

    /// The room for the copy's picture, once its window has some.
    pub fn room(&self) -> Option<Pixels> {
        self.room
    }
}

/// The commands of the window.
#[derive(Commands)]
#[commands(prefix = "past")]
pub enum PastCommand {
    /// The copy shows something else, or another copy does.
    #[command(internal)]
    Changed,
    /// The room for the picture is this wide and this high, with so many of
    /// the screen's pixels to a point.
    #[command(internal)]
    Staged(f64, f64, f64),
    /// The person did this in the picture.
    #[command(internal)]
    Input(Carried<Input>),
    /// The person leaves the picture by the keyboard.
    #[command(internal)]
    LeavePicture,
    /// The picture was shown.
    #[command(internal)]
    Presented,
}

/// The window's one component.
pub struct Past {
    was: Shared<Was>,
    /// The copy that shows, by its number and what tells it something.
    copy: Option<(u64, Weak<dyn Runs>)>,
    stage: Option<Stage>,
    /// Whether the picture has the keyboard.
    is_inside: bool,
    /// Whether the copy waits to hear that its picture was shown.
    owes: bool,
    /// Goes with the window, by which the other one knows whether it is
    /// open.
    _open: Arc<()>,
}

impl Past {
    /// A window that shows what `was` says, `size` large at first, and what
    /// is there for as long as it is open.
    pub fn window(was: &Shared<Was>, size: Size) -> (Window<Past>, Weak<()>) {
        let open = Arc::new(());
        let is_open = Arc::downgrade(&open);
        let past = Past {
            was: was.clone(),
            copy: None,
            stage: None,
            is_inside: false,
            owes: false,
            _open: open,
        };
        let least = LEAST_SIZE;
        let size = Size::new(size.width.max(least.width), size.height.max(least.height));
        let window = Window::new(past).size(size.width, size.height);
        (window.min_size(least.width, least.height).owned(), is_open)
    }

    fn tell(&self, tell: Tell) {
        if let Some(runs) = self.copy.as_ref().and_then(|(_, runs)| runs.upgrade()) {
            runs.tell(tell);
        }
    }

    /// Follows what the copy shows.
    fn follow(&mut self) {
        let was = self.was.clone();
        let was = was.get();
        let Some(shown) = &was.shown else { return self.copy = None };
        self.owes = true;
        if self.copy.as_ref().is_none_or(|(number, _)| *number != shown.number) {
            self.copy = Some((shown.number, shown.runs.clone()));
            if self.is_inside {
                self.tell(Tell::Input(Input::Focus(true)));
            }
        }
    }

    fn staged(&mut self, size: Size, pixels: f64, cx: &mut Cx<Past>) {
        let points = dukui::system::accessibility().text_size();
        let stage = Stage { size, pixels, points };
        self.stage = Some(stage);
        let room = stage.whole().room;
        if self.was.get().room != Some(room) {
            cx.send(&self.was, WasCommand::HasRoom(room.width, room.height, room.scale));
        }
    }

    fn picture(&self, shown: &Shown) -> Option<Element<PastCommand>> {
        let size = self.stage?.whole().drawn_of(&shown.picture);
        let sends = Sends {
            input: |input| PastCommand::Input(Carried::new(input)),
            leave: || PastCommand::LeavePicture,
        };
        let name = t!("one-picture-name", title = shown.title.as_str());
        Some(live(&shown.picture, size, shown.cursor, name, sends).id("picture"))
    }
}

impl Drop for Past {
    /// The person closed the window, or it closes with the copy.
    fn drop(&mut self) {
        self.tell(Tell::End);
    }
}

impl Component for Past {
    type Command = PastCommand;

    fn view(&self) -> Element<PastCommand> {
        let was = self.was.get();
        let shown = was.shown.as_ref();
        let title = shown.map_or("", |shown| &shown.title);
        let picture = stack![shown.and_then(|shown| self.picture(shown))];
        let filled = picture.width(Length::Fill).height(Length::Fill);
        measured(Token::Sunken, PastCommand::Staged, filled).window_title(Text::data(title))
    }

    fn run(&mut self, command: PastCommand, cx: &mut Cx<Past>) {
        match command {
            PastCommand::Changed => self.follow(),
            PastCommand::Staged(width, height, pixels) => {
                self.staged(Size::new(width, height), pixels, cx);
            }
            PastCommand::Input(input) => {
                let input = input.into_inner();
                if let Input::Focus(is_inside) = input {
                    self.is_inside = is_inside;
                }
                self.tell(Tell::Input(input));
            }
            // There is nothing beside the picture that could have it.
            PastCommand::LeavePicture => {}
            PastCommand::Presented => {
                self.owes = false;
                self.tell(Tell::Painted);
            }
        }
    }

    fn start(&self, cx: &mut Cx<Past>) {
        cx.run_next(PastCommand::Changed);
    }

    fn subscriptions(&self) -> Subscriptions<PastCommand> {
        let shown =
            self.owes.then(|| subscription::frames(|_| PastCommand::Presented).follows_input());
        subscriptions![changes(&self.was, PastCommand::Changed), shown]
    }
}
