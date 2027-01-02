// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small picture of the one of the screen that was taken last (ADR 1317):
//! the person drags it into a window, opens it, saves it elsewhere or throws
//! it away.
//!
//! windowd holds the picture and says when it goes from the corner, which is
//! when its file is written. What the person does with it here needs the file,
//! so that is asked for first ([`ShellRequest::SaveShot`]) and the act follows
//! once it is there. For a drag windowd writes it by itself.

use dukui::drag::DragData;
use dukui::image::{Image, decorative};
use dukui::menu::{ContextMenu, item, separator, submenu_of};
use dukui::prelude::*;
use dukui::shell::{self, Panel, SHOT_TAKEN, ShellEvent, ShellRequest, ShotTaken};
use dukui::{Attributes, FileRef, Weight};
use file_kit::kinds;
use file_kit::list::What;
use file_kit::menus::Does;
use file_kit::work::{Step, words};
use file_work::apps::With;
use file_work::plan::{Act, Item};

use super::lay::{self, Over, ROOM};
use super::{EDGE, over, points};
use crate::desk::{Desk, DeskCommand, WorkCommand};
use crate::desktop_files::DesktopFiles;
use crate::look::{Ground, ground};

/// How wide the panel is, and how high the picture on it is at the most.
const WIDE: f64 = 250.0;
const HIGH: f64 = 150.0;

/// How long the longer side of the picture is at the least, and how high the
/// place is that it is pressed at: a picture of a few dots is something to see
/// and to take hold of too.
const LEAST: f64 = 48.0;

/// What reaches it.
#[derive(Clone, Debug, PartialEq)]
enum TakenCommand {
    /// Do this with the picture.
    Do(Does),
    /// Open it with the app of this launcher, which has this name.
    With(String, String),
    /// docd told something of its way to the Trash.
    Thrown(Step),
    /// The window server told something.
    Told(ShellEvent),
}

impl Commands for TakenCommand {
    fn id(&self) -> &'static str {
        match self {
            TakenCommand::Do(_) => "shot-taken.do",
            TakenCommand::With(..) => "shot-taken.with",
            TakenCommand::Thrown(_) => "shot-taken.thrown",
            TakenCommand::Told(_) => "shot-taken.told",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            TakenCommand::Do(Does::Trash) => Attributes::new().icon("user-trash"),
            TakenCommand::Do(Does::MoveTo) => Attributes::new().icon("document-save"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            TakenCommand::Do(Does::OpenWithOther) => t!("shot-open-with-other"),
            TakenCommand::Do(Does::MoveTo) => t!("shot-save-as"),
            TakenCommand::Do(Does::Trash) => t!("shot-trash"),
            TakenCommand::Do(_) => t!("shot-open"),
            TakenCommand::With(_, name) => Text::data(name),
            TakenCommand::Thrown(_) | TakenCommand::Told(_) => return None,
        })
    }
}

/// The small picture while it stands there.
struct Taken {
    desk: Shared<Desk>,
    files: Shared<DesktopFiles>,
    taken: ShotTaken,
    /// It as it shows, if it can be read.
    small: Option<Image>,
    /// Where its file is, once it is written.
    path: Option<String>,
    /// What is done once the file is there.
    then: Option<TakenCommand>,
}

/// Shows `taken` on its screen.
pub(super) fn open<T: Component>(
    taken: ShotTaken,
    desk: &Shared<Desk>,
    files: &Shared<DesktopFiles>,
    cx: &mut Cx<T>,
) {
    let screen = taken.screen;
    let place = lay::place(&desk.get(), screen, Over::Area, (points(WIDE), 0), ROOM);
    // By this name windowd leaves it out of every picture. A press on it leaves
    // the keyboard with the window the person works in.
    let panel = Panel { lent: true, ..over(screen, SHOT_TAKEN, place) };
    // It is no more pixels than a small picture has: this takes a moment.
    let small = Image::decode(&taken.small).ok();
    let number = taken.number;
    let (desk, files) = (desk.clone(), files.clone());
    let shows = Taken { desk, files, taken, small, path: None, then: None };
    cx.open_window(Window::new(shows).panel(panel).unique(number));
}

/// The width and height that a picture of `size` pixels asks for: its own, or
/// more until the longer side has [`LEAST`].
fn shown_at((width, height): (u32, u32)) -> (f64, f64) {
    let (width, height) = (f64::from(width), f64::from(height));
    let times = (LEAST / width.max(height).max(1.0)).max(1.0);
    (width * times, height * times)
}

impl Taken {
    /// What a drag of it takes along: the picture itself, and the file.
    fn carried(&self) -> DragData {
        let path = self.path.as_ref().unwrap_or(&self.taken.path);
        DragData::image(self.taken.png.to_vec()).and(DragData::files([FileRef::at(path)]))
    }

    fn menu(&self) -> ContextMenu<TakenCommand> {
        let kind = kinds::of(&self.taken.path, What::File, None);
        let apps = self.files.get().openers().of_all([kind]);
        ContextMenu::untitled(|entries| {
            entries.push(item(TakenCommand::Do(Does::Open)));
            entries.push(submenu_of(t!("shot-open-with"), |entries| {
                for app in apps {
                    entries.push(item(TakenCommand::With(app.launcher, app.name)));
                }
                entries.push(item(TakenCommand::Do(Does::OpenWithOther)));
            }));
            entries.push(item(TakenCommand::Do(Does::MoveTo)));
            entries.push(separator());
            entries.push(item(TakenCommand::Do(Does::Trash)));
        })
    }

    /// Does `act` with the file at `path`. What needs a question or a sheet is
    /// Atlas's to do.
    fn act(&self, act: &TakenCommand, path: String, cx: &mut Cx<Taken>) {
        let paths = vec![path];
        let work = match act {
            TakenCommand::With(launcher, _) => {
                Some(WorkCommand::Open(paths, Some(With::of(launcher))))
            }
            TakenCommand::Do(Does::Open) => Some(WorkCommand::Open(paths, None)),
            TakenCommand::Do(Does::Trash) if !self.files.get().settings().get().ask_trash => {
                let items = paths.into_iter().map(Item::new).collect();
                let told = self.files.get().docd().act(Act::Trash, items);
                cx.stream(told, TakenCommand::Thrown);
                return;
            }
            TakenCommand::Do(does) => WorkCommand::atlas(does, &paths),
            TakenCommand::Thrown(_) | TakenCommand::Told(_) => None,
        };
        if let Some(work) = work {
            cx.send(&self.desk, DeskCommand::Work(work));
        }
        cx.close_window();
    }

    /// Does `act` once the file is there.
    fn once_saved(&mut self, act: TakenCommand, cx: &mut Cx<Taken>) {
        if let Some(path) = self.path.clone() {
            return self.act(&act, path, cx);
        }
        self.then = Some(act);
        cx.ask_shell(ShellRequest::SaveShot(self.taken.number));
    }

    /// The window server told `event`.
    fn told(&mut self, event: ShellEvent, cx: &mut Cx<Taken>) {
        match event {
            // Another takes its place.
            ShellEvent::ShotTaken(_) => cx.close_window(),
            ShellEvent::ShotSaved(number, path) if number == self.taken.number => {
                // windowd's notification says why a file could not be written.
                self.path = path;
                match (self.then.take(), self.path.clone()) {
                    (Some(act), Some(path)) => self.act(&act, path, cx),
                    (Some(_), None) => cx.close_window(),
                    (None, _) => {}
                }
            }
            // What the person asked for is done before it goes.
            ShellEvent::ShotPutAway(number)
                if number == self.taken.number && self.then.is_none() =>
            {
                cx.close_window();
            }
            _ => {}
        }
    }
}

impl Component for Taken {
    type Command = TakenCommand;

    fn view(&self) -> Element<TakenCommand> {
        let (width, height) = self.taken.size;
        let says = t!("shot-taken", width = width, height = height);
        let small = self.small.clone().map(|small| {
            let (across, down) = shown_at(self.taken.size);
            let small = decorative(small).framed().size_hint(across, down);
            small.into_element().max_height(HIGH).max_width(WIDE)
        });
        let picture = button(TakenCommand::Do(Does::Open))
            .flat()
            .content(row![small].align(Align::Center).min_width(LEAST).min_height(LEAST))
            .into_element()
            .accessible_name(says)
            .drag(Taken::carried)
            .context_menu(Taken::menu);
        let words = text(t!("shot-copied")).style(TextStyle::body().weight(Weight::Bold));
        let folder = file_work::split(&self.taken.path).map_or("/", |(folder, _)| folder);
        let folder = self.files.get().places().words_in_list(folder);
        let sheet = col![picture, words, text(t!("shot-then", folder = folder)).caption()]
            .spacing(6.0)
            .padding(10.0)
            .width(Length::Fill);
        let sheet = ground(Ground::Sheet, sheet).width(Length::Fill);
        ground(Ground::Frame, dukui::col![sheet].padding(EDGE).width(Length::Fill))
            .width(Length::Fill)
            .window_title(t!("shot-small"))
    }

    fn run(&mut self, command: TakenCommand, cx: &mut Cx<Taken>) {
        match command {
            TakenCommand::Told(event) => self.told(event, cx),
            TakenCommand::Thrown(step) => {
                let why = match step {
                    Step::Ended(_) => None,
                    Step::Refused(failure) if failure.is_canceled() => None,
                    Step::Refused(failure) => {
                        Some(words::refused(&failure, self.files.get().places()))
                    }
                    Step::Lost => Some(words::lost()),
                    // The Trash asks nothing, and what is left of a long way
                    // there shows in the desktop's own notice.
                    _ => return,
                };
                if let Some(why) = why {
                    cx.send(&self.desk, DeskCommand::Done(Err(why)));
                }
                cx.close_window();
            }
            act => self.once_saved(act, cx),
        }
    }

    fn start(&self, cx: &mut Cx<Taken>) {
        cx.announce(t!("shot-copied"));
    }

    fn subscriptions(&self) -> Subscriptions<TakenCommand> {
        subscriptions![shell::events(TakenCommand::Told)]
    }
}
