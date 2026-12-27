// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: the previews at one side, what they are shown with at the
//! other, and in the middle the app itself.
//!
//! [`Window`] holds the session, which does the work, and shows what the
//! session has. What it hears comes as [`PreviewCommand::Heard`] from the
//! session's stream; a picture is acknowledged with the frame that showed
//! it, so an app that animates behind a window nobody sees rests.

mod all;
mod bar;
mod command;
mod differences;
mod editor;
mod files;
mod game;
mod list;
mod live;
mod none;
mod one;
mod panel;
mod past;
mod reader;
mod run;
mod stage;
mod status;
mod trouble;
mod viewing;
mod with;
mod words;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Weak;
use std::time::Instant;

use app_build::Context;
use app_watch::Opening;
use dukui::layout::Edge;
use dukui::prelude::*;
use dukui_host::Room as Pixels;
use window_parts::ground::ground;

use crate::session::Session;
use crate::session::apps::Apps;
use crate::session::post::Taken;
use crate::session::reading::Line;
use crate::session::screen::Starts;
use crate::session::{Event, Found};
use all::Variants;
use command::PreviewCommand;
use differences::Differing;
use files::Writing;
use list::Listing;
use past::Was;
use stage::Stage;
use viewing::{View, Viewing};
use with::With;

/// The app's ID.
const ID: &str = "org.dukovo.preview";

/// The icon of the window, where the system shows one of its own.
#[cfg(not(target_os = "radix"))]
const ICON: &[u8] = include_bytes!("../../icon.svg");

/// The size the window has at first, in points.
const FIRST_SIZE: Size = Size { width: 1230.0, height: 690.0 };
/// The least it has: the narrowest picture and its two lists above it.
const LEAST_SIZE: Size = Size { width: 360.0, height: 300.0 };
/// Below this width, in points, the lists are above the picture.
const NARROW: f64 = 520.0;
/// Below this one there is no room for what it is shown with.
const MIDDLE: f64 = 600.0;
/// How wide the list of the previews is.
const LIST: f64 = 200.0;
/// How wide what they are shown with is.
const PANEL: f64 = 236.0;

/// The app of the window that shows `opening` and closes once `ends`
/// returns.
///
/// It ends the program when the window has nothing to show the project
/// with: neither a thread nor a folder for the programs.
pub fn app(opening: Opening, ends: impl FnOnce() + Send + 'static) -> App {
    let ends = Cell::new(Some(ends));
    let window = move || match open(opening.clone(), ends.take()) {
        Ok(window) => in_window(window),
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };
    App::new(ID).model_with(With::default).stored::<Viewing>().single_window().window(window)
}

/// The window with a session of its own.
fn open(
    opening: Opening,
    ends: Option<impl FnOnce() + Send + 'static>,
) -> app_build::Result<Window> {
    let (session, events) = Session::open(opening)?;
    if let Some(ends) = ends {
        session.close_after(ends).context(|| "waiting for the window's end".to_string())?;
    }
    Ok(Window::new(session, events))
}

/// Shows the window of `opening` until it is closed or `ends` returns.
/// Nothing stays behind either way: neither the programs that the window
/// runs nor their files.
///
/// # Errors
///
/// When there is no desktop to show it on.
pub fn show(opening: Opening, ends: impl FnOnce() + Send + 'static) -> dukui::Result {
    #[cfg(target_os = "radix")]
    return app(opening, ends).launch();
    #[cfg(not(target_os = "radix"))]
    {
        let data = opening.data.clone();
        dukui::native::launch(ID, ICON, data, move || app(opening, ends))
    }
}

fn in_window<S: Starts + 'static>(window: Window<S>) -> dukui::Window<Window<S>> {
    dukui::Window::new(window)
        .size(FIRST_SIZE.width, FIRST_SIZE.height)
        .min_size(LEAST_SIZE.width, LEAST_SIZE.height)
}

/// How much room the window has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Width {
    /// The lists are two buttons above the picture.
    Narrow,
    /// The list is beside it.
    Middle,
    /// Both are.
    Wide,
}

impl Width {
    fn of(room: Room) -> Width {
        match room.width() {
            width if width < NARROW => Width::Narrow,
            width if width < MIDDLE => Width::Middle,
            _ => Width::Wide,
        }
    }
}

/// What the window that shows the app as it was was told last.
#[derive(Default)]
struct PastShown {
    /// How often it had changed by then.
    changes: u64,
    /// The window, and what is there for as long as it is open.
    window: Option<(WindowId, Weak<()>)>,
}

/// The window's one component.
struct Window<S: Starts + 'static = Apps> {
    session: Session<S>,
    /// The app's name.
    name: String,
    /// What the session hears, until the window begins to take it.
    events: Rc<Cell<Option<Taken<Event>>>>,
    with: Shared<With>,
    viewing: Shared<Viewing>,
    /// The languages the app can be shown in.
    languages: Vec<String>,
    listing: Listing,
    /// The preview that shows, as the list has it.
    chosen: Selection<String>,
    /// The room for the picture, once it is known.
    stage: Option<Stage>,
    /// How large the picture is drawn, in percent. With none all of it
    /// shows.
    zoom: Option<u32>,
    /// What the program was told of its room.
    room: Option<Pixels>,
    /// Whether the picture has the keyboard.
    is_inside: bool,
    /// Whether the person held the app's game, which has not said so yet.
    holds_game: bool,
    /// The place in the picture, in its pixels, of the element that the
    /// person asked the menu of, until they go on in the app.
    pointed: Option<(f64, f64)>,
    /// When a program that is waited for has had its time.
    waits: Option<(Instant, DateTime)>,
    variants: Variants,
    differing: Differing,
    /// What the screen reader says of the preview, while that is shown.
    lines: Vec<Line>,
    /// What the window that shows the app as it was is told, and tells.
    was: Shared<Was>,
    past: PastShown,
    /// Ends the writing of many pictures.
    writing: Writing,
    /// Whether what the app printed is shown.
    shows_printed: bool,
    /// Whether what it is shown with is over the picture, where there is no
    /// room beside it.
    shows_panel: bool,
}

impl<S: Starts + 'static> Window<S> {
    /// A window that shows `session`, which hears `events`.
    fn new(session: Session<S>, events: Taken<Event>) -> Window<S> {
        let languages = panel::languages(files::languages_of(&session.project().folder));
        Window {
            name: files::name_of(session.project()),
            session,
            events: Rc::new(Cell::new(Some(events))),
            with: Shared::of_app(),
            viewing: Shared::of_app(),
            languages,
            listing: Listing::default(),
            chosen: Selection::default(),
            stage: None,
            zoom: None,
            room: None,
            is_inside: false,
            holds_game: false,
            pointed: None,
            waits: None,
            variants: Variants::default(),
            differing: Differing::default(),
            lines: Vec::new(),
            was: Shared::new(Was::default()),
            past: PastShown::default(),
            writing: Writing::default(),
            shows_printed: false,
            shows_panel: false,
        }
    }

    /// The parts of the window, as there is `room` for them.
    fn parts(&self, room: Room) -> Element<PreviewCommand> {
        let width = Width::of(room);
        let viewing = self.viewing.get();
        let has_panel = matches!(viewing.view, View::One | View::All);
        let list = (width != Width::Narrow && viewing.list).then(|| {
            let pane = ground(Token::Pane, Some(Edge::End), self.list_pane(width));
            pane.width(Length::Fixed(LIST)).height(Length::Fill)
        });
        let panel = (width == Width::Wide && viewing.panel && has_panel).then(|| {
            let pane = ground(Token::Pane, Some(Edge::Start), self.panel_pane());
            pane.width(Length::Fixed(PANEL)).height(Length::Fill)
        });
        let middle = match viewing.view {
            View::One => self.one(room),
            View::All => self.all(width, room),
            View::Reader => self.reader(room),
            View::Differences => self.differences(self.middle_of(width, room)),
        };
        let above = (width == Width::Narrow).then(|| self.narrow_lists(has_panel));
        let middle = col![above, middle.height(Length::Fill)].spacing(0.0);
        let across = row![list, middle.width(Length::Fill).height(Length::Fill), panel];
        col![self.bar(width), across.spacing(0.0).height(Length::Fill), self.status(width),]
            .spacing(0.0)
    }

    /// How wide the middle of a window with `room` is.
    fn middle_of(&self, width: Width, room: Room) -> f64 {
        let viewing = self.viewing.get();
        let list = if viewing.list && width != Width::Narrow { LIST } else { 0.0 };
        let panel = if viewing.panel && width == Width::Wide { PANEL } else { 0.0 };
        room.width() - list - panel
    }

    /// The preview that shows.
    fn found(&self) -> Option<&Found> {
        self.session.chosen()
    }
}

impl<S: Starts + 'static> Component for Window<S> {
    type Command = PreviewCommand;

    fn view(&self) -> Element<PreviewCommand> {
        let name = Text::data(&self.name);
        responsive(Self::parts)
            .window_title(t!("preview-window-title", name = name))
            .dialog(self.printed())
    }

    fn run(&mut self, command: PreviewCommand, cx: &mut Cx<Window<S>>) {
        if matches!(command, PreviewCommand::LeavePicture) {
            // Where no list of previews shows, or one with nothing in it,
            // the bar has the focus: the picture never keeps it.
            cx.focus("bar");
        }
        self.does(command, cx);
    }

    fn command_state(&self, command: &PreviewCommand) -> CommandState {
        self.state_of(command)
    }

    fn start(&self, cx: &mut Cx<Window<S>>) {
        cx.run_next(PreviewCommand::ViewingChanged);
    }

    fn subscriptions(&self) -> Subscriptions<PreviewCommand> {
        let time =
            |(_, at): (Instant, DateTime)| subscription::at(at, |_| PreviewCommand::TimeIsUp);
        let shown = self
            .session
            .owes()
            .then(|| subscription::frames(|_| PreviewCommand::Presented).follows_input());
        let events = Rc::clone(&self.events);
        let heard =
            subscription::stream("session", move || events.take().unwrap_or_else(Taken::over));
        subscriptions![
            heard.map(|event| PreviewCommand::Heard(Carried::new(event))),
            changes(&self.with, PreviewCommand::WithChanged),
            changes(&self.viewing, PreviewCommand::ViewingChanged),
            changes(&self.was, PreviewCommand::WasChanged),
            self.waits.map(time),
            shown,
        ]
    }

    fn ready(&self) -> bool {
        self.session.previews().is_some()
    }
}

#[cfg(test)]
mod previews;
#[cfg(test)]
mod stand;
#[cfg(test)]
mod tests;
