// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Security check: every point that dukovo-check(8) looks at, what it found,
//! why it matters and what to do. [`Points`] is the page and, with only what
//! is open, a part of [`overview`](super::overview).
//!
//! The service looks once a day and keeps the result for administrators, so
//! the page shows it to them and says so to anybody else ([`crate::checked`]).
//! "Check again" has the system ask for an administrator and looks now. A
//! point has a button where the system can mend it by its own ways, and words
//! where it cannot. A warning can be kept as it is: it counts as kept, not as
//! open, until it is another or the person takes it up again. What failed
//! stays open. `dukovo-check --last` prints what the page shows.
//!
//! [`drawn`] is how it looks and [`words`] what it says. No AI client is
//! offered any of it.

mod drawn;
mod words;

use dukui::command::{Route, uses};
use dukui::prelude::*;
use dukui::{Attributes, Url, Uses};

use super::{Group, Page, overview};
use crate::ai::Ai;
use crate::checked::{self, Checked, Keeps, KeptPoints, NotKnown, Point};
use crate::computer::{Outcome, as_administrator};
use crate::place::Place;
use crate::rows::{Leaves, Row, note, own_placed};
use crate::store::Store;
use crate::window::WindowCommand;

/// The page's ID.
pub(crate) const ID: &str = "security-check";

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Privacy,
    title: || t!("security-check"),
    words: || t!("security-check-words"),
    rows,
    footed: false,
    ..Page::PLAIN
};

/// Help's answer on the points.
const HELP: &str = "manual://help/check-how-safe-this-computer-is";

fn rows() -> Vec<Row> {
    vec![
        note(t!("points-says")),
        own_placed("points", Points::<true>::new)
            .leaving::<Points<true>>()
            .words(t!("points-all"))
            .ai(Ai::Never),
    ]
}

/// What is done with the points. One goes by its name.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PointsCommand {
    /// The window went somewhere: if to this page, what was found is read.
    Look,
    /// It was read, or why not.
    Read(Box<Result<Checked, NotKnown>>),
    /// Other points are kept.
    Kept,
    /// Has an administrator look now.
    Again,
    /// What that found, or why nobody looked, if the person did not close the
    /// system's question.
    Came(Result<Box<Checked>, Option<Text>>),
    /// The point stays as it is.
    Keep(String),
    /// It is open again.
    TakeUp(String),
    /// Shows what to do about it.
    What(String),
    /// Turns the firewall on, as an administrator.
    TurnOn,
    /// It is on, or not.
    TurnedOn(Outcome),
    /// Opens Help's answer.
    Help,
    /// What to do is read.
    Close,
}

impl Commands for PointsCommand {
    fn id(&self) -> &'static str {
        match self {
            PointsCommand::Look => "points.look",
            PointsCommand::Read(_) => "points.read",
            PointsCommand::Kept => "points.kept",
            PointsCommand::Again => "points.again",
            PointsCommand::Came(_) => "points.came",
            PointsCommand::Keep(_) => "points.keep",
            PointsCommand::TakeUp(_) => "points.take-up",
            PointsCommand::What(_) => "points.what",
            PointsCommand::TurnOn => "points.turn-on",
            PointsCommand::TurnedOn(_) => "points.turned-on",
            PointsCommand::Help => "points.help",
            PointsCommand::Close => "points.close",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PointsCommand::Look
            | PointsCommand::Read(_)
            | PointsCommand::Kept
            | PointsCommand::Came(_)
            | PointsCommand::TurnedOn(_) => Attributes::new().internal(),
            PointsCommand::Help => Attributes::new().uses(&[uses::LINK_OPEN]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            PointsCommand::Look
            | PointsCommand::Read(_)
            | PointsCommand::Kept
            | PointsCommand::Came(_)
            | PointsCommand::TurnedOn(_) => return None,
            PointsCommand::Again => t!("points-again"),
            PointsCommand::Keep(_) => t!("points-keep"),
            PointsCommand::TakeUp(_) => t!("points-take-up"),
            PointsCommand::What(_) => t!("points-what"),
            PointsCommand::TurnOn => t!("points-turn-on"),
            PointsCommand::Help => t!("points-help"),
            PointsCommand::Close => t!("dismiss"),
        })
    }
}

impl Uses<WindowCommand> for PointsCommand {
    fn route() -> Route {
        Route::holder::<WindowCommand>()
    }
}

/// The points: all of them on a page of their own, or, if not `WHOLE`, those
/// that are open, as a part of another page.
pub(super) struct Points<const WHOLE: bool> {
    store: Shared<Store>,
    place: Shared<Place>,
    kept: Shared<KeptPoints>,
    /// What was found, once it was read, or why that is not known.
    found: Option<Result<Checked, NotKnown>>,
    /// Whether somebody looks now.
    looks: bool,
    /// The time when it was read last, by which "today" is said.
    now: DateTime,
    /// The point whose words on what to do show.
    shows: Option<String>,
}

impl<const WHOLE: bool> Points<WHOLE> {
    pub(super) fn new(store: Shared<Store>, place: Shared<Place>) -> Points<WHOLE> {
        Points {
            store,
            place,
            kept: Shared::of_app(),
            found: None,
            looks: false,
            now: DateTime::from(std::time::SystemTime::UNIX_EPOCH),
            shows: None,
        }
    }

    /// The point that is called `name`, if it was found.
    fn named(&self, name: &str) -> Option<&Point> {
        let found = self.found.as_ref()?.as_ref().ok()?;
        found.points.iter().find(|point| point.name() == name)
    }

    fn came(&mut self, came: Result<Box<Checked>, Option<Text>>, cx: &mut Cx<Points<WHOLE>>) {
        self.looks = false;
        match came {
            Ok(found) => {
                self.now = cx.now();
                self.found = Some(Ok(*found));
                cx.show_note(t!("points-looked"));
            }
            Err(Some(why)) => {
                cx.show_note(t!("points-not-looked", why = why));
            }
            Err(None) => {}
        }
    }
}

impl<const WHOLE: bool> Leaves for Points<WHOLE> {
    /// What was found is read anew when the page shows again.
    fn leaves(&mut self) {
        (self.found, self.shows) = (None, None);
    }
}

impl<const WHOLE: bool> Component for Points<WHOLE> {
    type Command = PointsCommand;

    fn start(&self, cx: &mut Cx<Points<WHOLE>>) {
        cx.run_next(PointsCommand::Look);
    }

    fn subscriptions(&self) -> Subscriptions<PointsCommand> {
        subscriptions![
            changes(&self.kept, PointsCommand::Kept),
            changes(&self.place, PointsCommand::Look),
        ]
    }

    fn view(&self) -> Element<PointsCommand> {
        self.drawn()
    }

    fn command_state(&self, command: &PointsCommand) -> CommandState {
        if self.looks && *command == PointsCommand::Again {
            return CommandState::unavailable(t!("points-looking"));
        }
        CommandState::available()
    }

    fn run(&mut self, command: PointsCommand, cx: &mut Cx<Points<WHOLE>>) {
        let page = if WHOLE { ID } else { overview::ID };
        match command {
            PointsCommand::Look if self.place.get().on(page).is_none() => {}
            PointsCommand::Look => {
                self.now = cx.now();
                let file = self.store.get().computer().checked.clone();
                let read = |found| PointsCommand::Read(Box::new(found));
                cx.spawn_blocking(move || checked::read(&file), read);
            }
            PointsCommand::Read(found) => self.found = Some(*found),
            PointsCommand::Kept => {}
            PointsCommand::Again => {
                self.looks = true;
                let computer = self.store.get().computer().clone();
                let came = |came: Result<Checked, _>| PointsCommand::Came(came.map(Box::new));
                cx.spawn_blocking(move || checked::again(&computer), came);
            }
            PointsCommand::Came(came) => self.came(came, cx),
            PointsCommand::Keep(name) => {
                cx.send(&self.kept, Keeps::Keep(name));
            }
            PointsCommand::TakeUp(name) => {
                cx.send(&self.kept, Keeps::TakeUp(name));
            }
            PointsCommand::What(name) => self.shows = Some(name),
            PointsCommand::TurnOn => {
                let elevate = self.store.get().computer().elevate.clone();
                let words = ["service", "firewall", "enable"].map(str::to_owned);
                let turn = move || as_administrator(&elevate, &words);
                cx.spawn_blocking(turn, PointsCommand::TurnedOn);
            }
            PointsCommand::TurnedOn(outcome) => match outcome {
                Outcome::Done => {
                    cx.show_note(t!("points-turned-on"));
                }
                Outcome::Failed(why) => {
                    cx.show_note(t!("not-changed", why = why));
                }
                Outcome::Canceled => {}
            },
            PointsCommand::Help => {
                if let Ok(url) = Url::parse(HELP) {
                    cx.open_url(&url);
                }
            }
            PointsCommand::Close => self.shows = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::App;
    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;
    use crate::tests::Folder;

    /// Root reads every file, so a test cannot take the right away: the page
    /// is told what it hears then.
    #[test]
    fn who_is_no_administrator_is_told_so_and_has_nothing_to_press() {
        let files = Folder::with("", "").files();
        let app = App::new("org.dukovo.settings.test").model(KeptPoints::default());
        let mut app = TestApp::new(app.window(move || {
            let store = Shared::new(Store::new(files.clone(), false));
            Window::new(Points::<true>::new(store, Shared::new(Place::default())))
        }));
        app.resize(640, 120);
        app.run(PointsCommand::Read(Box::new(Err(NotKnown::AdministratorsOnly))));
        app.settle();
        let _ = app.find_containing(Role::Group, "Only an administrator of this computer can see");
        assert!(app.names(Role::Button).iter().all(|name| !name.starts_with("Check")));
        app.snapshot("security-check-others");
        app.check_accessibility();
    }
}
