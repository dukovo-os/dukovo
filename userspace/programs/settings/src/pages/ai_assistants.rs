// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AI assistants: which clients use the person's apps, what each may do and
//! did, and what stops them or takes it back (ADR 1272).
//!
//! All of it is actionsd(8)'s word, asked through actions(1) ([`told`]), which
//! tells the page anew as anything changes. The page asks for what a client may
//! do less at once. What lets one do more, "Don't ask again" and the end of
//! "Ask about every change", goes with the serial of the person's press, and
//! actionsd has the window server say whether it was one. So nothing that
//! drives this window loosens anything, and what is refused here says why in a
//! note. No client is offered any of this page.
//!
//! [`drawn`] is how it looks and [`words`] what it says. What was done has the
//! words of "Changed lately" where a setting was changed, which can go back
//! from here too.

mod drawn;
pub(super) mod told;
mod words;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use actions::page::{Act, App, Class, Client, Done};
use dukui::clipboard::ClipboardData;
use dukui::command::uses;
use dukui::prelude::*;
use dukui::subscription::at;
use dukui::{Attributes, SetsValue, Url};

use super::installed::{self, Pictures};
use super::{Group, Page, services};
use crate::ai::Ai;
use crate::changed::{Line, Service};
use crate::followed::Followed;
use crate::place::Place;
use crate::rows::{Leaves, Row, own_placed};
use crate::store::{Store, StoreCommand};
use told::Seen;
pub(super) use words::time;

/// The page's ID.
pub(crate) const ID: &str = "ai-assistants";

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Privacy,
    title: || t!("ai-assistants"),
    words: || t!("ai-assistants-words"),
    rows,
    footed: false,
    ..Page::PLAIN
};

/// How long after actionsd told no more it is asked again.
const OFTEN: Duration = Duration::from_secs(3);

/// The most pixels on one side of a picture that the page takes, which is more
/// than any size at which it shows one.
const PIXELS: u16 = 120;

/// How a client is started in a box, for the person to type.
const BOX: &str = "actions box --folder ~/Code agent";

/// Help's answers on how one is connected, and on boxes.
const HOW: &str = "manual://help/connect-an-ai-assistant";
const BOXES: &str = "manual://help/run-an-ai-assistant-in-a-box";

/// No AI client is offered what AI clients may do.
fn rows() -> Vec<Row> {
    let page = own_placed(ID, Assistants::new).leaving::<Assistants>();
    vec![page.words(t!("ai-assistants")).ai(Ai::Never)]
}

/// What waits for the serial of the person's press, as it lets clients do more.
#[derive(Clone, Debug, PartialEq)]
enum Loosens {
    /// This client does not ask about what is of the class in the app.
    In(String, String, Class),
    /// Clients ask as it was loosened for each.
    Each,
}

/// What is done on the page. A client goes by its key and an app by its ID.
#[derive(Clone, Debug, PartialEq)]
enum AssistantsCommand {
    /// The window went somewhere: if to this page, what clients do is to be
    /// told.
    Look,
    /// What was told, by the following of this number, or that it is over.
    Told(u64, Option<Box<Result<Seen, Text>>>),
    /// The apps' own pictures.
    Pictures(Pictures),
    /// Shows what this client may do and did, whose name is beside it.
    Client(String, Text),
    /// Shows what it may do in this app.
    App(String),
    /// The client asks each time about what is of the class in the app, or not
    /// again.
    Ask(String, String, Class, bool),
    /// It was pressed with the event of this serial, if the person pressed.
    Pressed(Loosens, Option<u32>),
    /// Every client asks about every change, or not.
    Each(bool),
    /// Stops every client.
    StopAll,
    /// Ends what the client does.
    Stop(String),
    /// Asks whether to take back what the client may do.
    TakeBack(String),
    /// Takes it back, in one app or in all.
    Took(String, Option<String>),
    /// actionsd did what it was to, or not, and why.
    Did(Result<(), Text>),
    /// Shows how the client is started in a box.
    Box(String),
    /// Puts the command for that on the clipboard.
    Copy,
    /// Opens Help on boxes.
    Boxes,
    /// Opens Help on how a client is connected.
    How,
    /// Says why some things are never offered.
    Why,
    /// The dialog closes, and nothing is done.
    Close,
    /// Shows all that the client did, or only the last of it.
    Log(String),
    /// The log of the client was read, or not, and why.
    Read(String, Result<Vec<Done>, Text>),
    /// Puts these changes of settings back.
    PutBack(Vec<u64>),
    /// Has the service that keeps a setting put it back.
    TurnBack(Service),
    /// The last changes that services keep themselves were read.
    Turned(Vec<Line>),
}

impl Commands for AssistantsCommand {
    fn id(&self) -> &'static str {
        match self {
            AssistantsCommand::Look => "ai-assistants.look",
            AssistantsCommand::Told(..) => "ai-assistants.told",
            AssistantsCommand::Pictures(_) => "ai-assistants.pictures",
            AssistantsCommand::Client(..) => "ai-assistants.client",
            AssistantsCommand::App(_) => "ai-assistants.app",
            AssistantsCommand::Ask(..) => "ai-assistants.ask",
            AssistantsCommand::Pressed(..) => "ai-assistants.pressed",
            AssistantsCommand::Each(_) => "ai-assistants.each",
            AssistantsCommand::StopAll => "ai-assistants.stop-all",
            AssistantsCommand::Stop(_) => "ai-assistants.stop",
            AssistantsCommand::TakeBack(_) => "ai-assistants.take-back",
            AssistantsCommand::Took(..) => "ai-assistants.took",
            AssistantsCommand::Did(_) => "ai-assistants.did",
            AssistantsCommand::Box(_) => "ai-assistants.box",
            AssistantsCommand::Copy => "ai-assistants.copy",
            AssistantsCommand::Boxes => "ai-assistants.boxes",
            AssistantsCommand::How => "ai-assistants.how",
            AssistantsCommand::Why => "ai-assistants.why",
            AssistantsCommand::Close => "ai-assistants.close",
            AssistantsCommand::Log(_) => "ai-assistants.log",
            AssistantsCommand::Read(..) => "ai-assistants.read",
            AssistantsCommand::PutBack(_) => "ai-assistants.put-back",
            AssistantsCommand::TurnBack(_) => "ai-assistants.turn-back",
            AssistantsCommand::Turned(_) => "ai-assistants.turned",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            AssistantsCommand::Look
            | AssistantsCommand::Told(..)
            | AssistantsCommand::Pictures(_)
            | AssistantsCommand::Pressed(..)
            | AssistantsCommand::Did(_)
            | AssistantsCommand::Turned(_)
            | AssistantsCommand::Read(..) => Attributes::new().internal(),
            AssistantsCommand::How | AssistantsCommand::Boxes => {
                Attributes::new().uses(&[uses::LINK_OPEN])
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            AssistantsCommand::Look
            | AssistantsCommand::Told(..)
            | AssistantsCommand::Pictures(_)
            | AssistantsCommand::Pressed(..)
            | AssistantsCommand::Did(_)
            | AssistantsCommand::Turned(_)
            | AssistantsCommand::Read(..) => return None,
            AssistantsCommand::Client(_, name) => t!("ai-choose", name = name.clone()),
            AssistantsCommand::App(_) => t!("ai-app"),
            AssistantsCommand::Ask(..) => t!("ai-asks"),
            AssistantsCommand::Each(_) => t!("ai-ask-each"),
            AssistantsCommand::StopAll => t!("ai-stop-all"),
            AssistantsCommand::Stop(_) => t!("ai-stop"),
            AssistantsCommand::TakeBack(_) => t!("ai-take-back"),
            AssistantsCommand::Took(..) => t!("ai-take-back-all"),
            AssistantsCommand::Box(_) => t!("ai-start-in-box"),
            AssistantsCommand::Copy => t!("ai-box-copy"),
            AssistantsCommand::Boxes => t!("ai-box-help"),
            AssistantsCommand::How => t!("ai-how"),
            AssistantsCommand::Why => t!("ai-why"),
            AssistantsCommand::Close => t!("dismiss"),
            AssistantsCommand::Log(_) => t!("ai-log"),
            AssistantsCommand::PutBack(_) | AssistantsCommand::TurnBack(_) => t!("ai-put-back"),
        })
    }
}

impl SetsValue<String> for AssistantsCommand {
    fn with_value(self, app: String) -> AssistantsCommand {
        AssistantsCommand::App(app)
    }
}

impl SetsValue<bool> for AssistantsCommand {
    fn with_value(self, on: bool) -> AssistantsCommand {
        match self {
            AssistantsCommand::Ask(client, app, class, _) => {
                AssistantsCommand::Ask(client, app, class, on)
            }
            _ => AssistantsCommand::Each(on),
        }
    }
}

/// What a dialog is about: a client, or what no client is offered.
#[derive(Clone, Debug, PartialEq)]
enum Shows {
    TakeBack(String),
    Box(String),
    Why,
}

/// All that a client did, once it was read.
#[derive(Debug)]
struct Log {
    key: String,
    done: Option<Result<Vec<Done>, Text>>,
}

/// The page.
struct Assistants {
    store: Shared<Store>,
    place: Shared<Place>,
    heard: Option<Result<Seen, Text>>,
    /// How it is told while the page shows, with the number of this following
    /// and whether it told of anything yet.
    told: Option<Followed>,
    followed: u64,
    has_told: bool,
    /// When actionsd is asked again, after it told no more.
    again: Option<DateTime>,
    /// The time when it told last, by which "today" is said.
    now: DateTime,
    /// The client and the app that show, once any do.
    client: String,
    app: String,
    shows: Option<Shows>,
    log: Option<Log>,
    /// The apps' own pictures, by their IDs, once they were read.
    pictures: HashMap<String, Option<Image>>,
    /// The last changes of settings that services keep themselves.
    by_services: Vec<Line>,
}

impl Assistants {
    fn new(store: Shared<Store>, place: Shared<Place>) -> Assistants {
        Assistants {
            store,
            place,
            heard: None,
            told: None,
            followed: 0,
            has_told: false,
            again: None,
            now: DateTime::from(std::time::SystemTime::UNIX_EPOCH),
            client: String::new(),
            app: String::new(),
            shows: None,
            log: None,
            pictures: HashMap::new(),
            by_services: Vec::new(),
        }
    }

    /// Has the client and the app that show stay, whoever does something
    /// next. The service lists the one first that did something last, so a
    /// client could else come under the person's press, which was for what
    /// they read there.
    fn stays(&mut self) {
        let Some(Ok(seen)) = &self.heard else { return };
        let Some(client) = self.chosen(seen) else { return };
        let app = self.app_of(client).map_or_default(|app| app.id.clone());
        (self.client, self.app) = (client.key.clone(), app);
    }

    /// The client that shows: the chosen one, else the first.
    fn chosen<'a>(&self, seen: &'a Seen) -> Option<&'a Client> {
        let chosen = seen.clients.iter().find(|client| client.key == self.client);
        chosen.or_else(|| seen.clients.first())
    }

    /// The app of `client` that shows: the chosen one, else the one that it
    /// works in, else the one it used last of those that offer anything.
    fn app_of<'a>(&self, client: &'a Client) -> Option<&'a App> {
        let chosen = client.apps.iter().find(|app| app.id == self.app);
        let works = || client.apps.iter().find(|app| client.works.as_ref() == Some(&app.name));
        let last = || client.apps.iter().max_by_key(|app| (!app.classes.is_empty(), app.used));
        chosen.or_else(works).or_else(last)
    }

    /// Has the services say who changed their settings last.
    fn asks_services(&self, cx: &mut Cx<Assistants>) {
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(move || services::lines(&computer), AssistantsCommand::Turned);
    }

    fn actions(&self) -> PathBuf {
        self.store.get().computer().actions.clone()
    }

    fn follow(&mut self, cx: &mut Cx<Assistants>) {
        self.followed += 1;
        (self.has_told, self.again, self.now) = (false, None, cx.now());
        let (number, sender) = (self.followed, cx.sender());
        let heard = move |told: Option<Result<Seen, Text>>| {
            sender.send(AssistantsCommand::Told(number, told.map(Box::new)))
        };
        match told::pages(self.actions(), heard) {
            Ok(told) => self.told = Some(told),
            Err(why) => {
                self.heard = Some(Err(t!("computer-silent", why = why.to_string())));
                self.again = Some(cx.now().plus(OFTEN));
            }
        }
    }

    fn heard(&mut self, told: Option<Result<Seen, Text>>, cx: &mut Cx<Assistants>) {
        self.now = cx.now();
        match told {
            Some(Ok(seen)) => {
                self.has_told = true;
                let before = self.log.as_ref().map(|log| (log.key.clone(), self.last_of(&log.key)));
                self.heard = Some(Ok(seen));
                self.stays();
                if let Some((key, last)) = before
                    && self.last_of(&key) != last
                {
                    self.reads(key, cx);
                }
            }
            // One that told the page and then went, as after an update, is
            // asked again before the page says that it is gone.
            Some(Err(_)) if self.has_told => {}
            Some(Err(why)) => self.heard = Some(Err(why)),
            None => (self.told, self.again) = (None, Some(cx.now().plus(OFTEN))),
        }
    }

    /// Has actionsd do `act`.
    fn has_done(&self, act: Act, cx: &mut Cx<Assistants>) {
        let program = self.actions();
        cx.spawn_blocking(move || told::has_done(&program, &act), AssistantsCommand::Did);
    }

    /// Asks for what lets clients do more: with no serial of a press, nothing.
    fn loosens(&self, loosens: Loosens, serial: Option<u32>, cx: &mut Cx<Assistants>) {
        let Some(press) = serial else { return };
        let act = match loosens {
            Loosens::In(client, app, class) => Act::Loosen { client, app, class, press },
            Loosens::Each => Act::AskAsLoosened { press },
        };
        self.has_done(act, cx);
    }

    /// Reads all that the client `key` did, or shows the last of it again.
    fn turns_log(&mut self, key: String, cx: &mut Cx<Assistants>) {
        if self.log.take().is_some_and(|log| log.key == key) {
            return;
        }
        self.log = Some(Log { key: key.clone(), done: None });
        self.reads(key, cx);
    }

    /// The last that the client `key` did.
    fn last_of(&self, key: &str) -> Option<Done> {
        let seen = self.heard.as_ref()?.as_ref().ok()?;
        seen.clients.iter().find(|client| client.key == key)?.done.first().cloned()
    }

    /// Reads what the log has of the client `key`.
    fn reads(&self, key: String, cx: &mut Cx<Assistants>) {
        let (program, its) = (self.actions(), key.clone());
        cx.spawn_blocking(
            move || told::log(&program, &its),
            move |done| AssistantsCommand::Read(key, done),
        );
    }
}

impl Leaves for Assistants {
    /// Nothing is followed while the page does not show, and what was heard is
    /// asked anew when it does again.
    fn leaves(&mut self) {
        (self.heard, self.told, self.again) = (None, None, None);
        (self.shows, self.log) = (None, None);
    }
}

/// What reads the pictures of the apps, for a thread that may wait: of the
/// installed ones, and of those that came with the system, by the ID that each
/// gives itself.
fn pictures(store: &Store) -> impl FnOnce() -> Pictures + Send + 'static {
    let installed = installed::pictures(store, None);
    let folder = store.launchers().to_owned();
    move || {
        let Pictures(mut all) = installed();
        let own = |file: &str| {
            let bytes = app_icon::read(Path::new(file)).ok()?;
            Image::decode_within(&bytes, PIXELS, PIXELS).ok()
        };
        for its in launchers::system(&folder).0 {
            if let Some(app) = its.app {
                all.push((app, own(&its.launcher.icon)));
            }
        }
        Pictures(all)
    }
}

impl Component for Assistants {
    type Command = AssistantsCommand;

    fn start(&self, cx: &mut Cx<Assistants>) {
        cx.run_next(AssistantsCommand::Look);
        if self.pictures.is_empty() {
            let read = pictures(&self.store.get());
            cx.spawn_blocking(read, AssistantsCommand::Pictures);
        }
    }

    fn subscriptions(&self) -> Subscriptions<AssistantsCommand> {
        subscriptions![
            changes(&self.place, AssistantsCommand::Look),
            self.again.map(|again| at(again, |_| AssistantsCommand::Look)),
        ]
    }

    fn view(&self) -> Element<AssistantsCommand> {
        self.drawn()
    }

    fn run(&mut self, command: AssistantsCommand, cx: &mut Cx<Assistants>) {
        match command {
            AssistantsCommand::Look if self.place.get().on(ID).is_none() => {}
            AssistantsCommand::Look => self.follow(cx),
            AssistantsCommand::Told(number, told) if number == self.followed => {
                self.heard(told.map(|told| *told), cx);
                self.asks_services(cx);
            }
            AssistantsCommand::Told(..) => {}
            AssistantsCommand::Pictures(Pictures(its)) => self.pictures.extend(its),
            AssistantsCommand::Client(key, _) => {
                (self.client, self.app) = (key, String::new());
                self.stays();
            }
            AssistantsCommand::App(id) => self.app = id,
            AssistantsCommand::Ask(client, app, class, true) => {
                self.has_done(Act::AskAgain { client, app, class }, cx);
            }
            AssistantsCommand::Ask(client, app, class, false) => {
                let loosens = Loosens::In(client, app, class);
                cx.last_press(|serial| AssistantsCommand::Pressed(loosens, serial));
            }
            AssistantsCommand::Pressed(loosens, serial) => self.loosens(loosens, serial, cx),
            AssistantsCommand::Each(true) => self.has_done(Act::AskEach, cx),
            AssistantsCommand::Each(false) => {
                cx.last_press(|serial| AssistantsCommand::Pressed(Loosens::Each, serial));
            }
            AssistantsCommand::StopAll => self.has_done(Act::StopAll, cx),
            AssistantsCommand::Stop(client) => self.has_done(Act::Stop { client }, cx),
            AssistantsCommand::TakeBack(key) => self.shows = Some(Shows::TakeBack(key)),
            AssistantsCommand::Took(client, app) => {
                self.shows = None;
                self.has_done(Act::TakeBack { client, app }, cx);
            }
            AssistantsCommand::Did(Ok(())) => self.asks_services(cx),
            AssistantsCommand::Did(Err(why)) => {
                cx.show_note(t!("not-changed", why = why));
            }
            AssistantsCommand::Box(key) => self.shows = Some(Shows::Box(key)),
            AssistantsCommand::Copy => {
                cx.copy(ClipboardData::text(BOX));
                cx.show_note(t!("ai-box-copied"));
            }
            AssistantsCommand::Boxes => opens(BOXES, cx),
            AssistantsCommand::How => opens(HOW, cx),
            AssistantsCommand::Why => self.shows = Some(Shows::Why),
            AssistantsCommand::Close => self.shows = None,
            AssistantsCommand::Log(key) => self.turns_log(key, cx),
            AssistantsCommand::Read(key, done) => {
                if let Some(log) = self.log.as_mut().filter(|log| log.key == key) {
                    log.done = Some(done);
                }
            }
            AssistantsCommand::Turned(lines) => self.by_services = lines,
            AssistantsCommand::TurnBack(service) => {
                let computer = self.store.get().computer().clone();
                cx.spawn_blocking(
                    move || services::put_back(&computer, service),
                    AssistantsCommand::Did,
                );
            }
            AssistantsCommand::PutBack(numbers) => {
                cx.send(&self.store, StoreCommand::PutBack(numbers));
            }
        }
    }
}

/// Opens Help at `address`, one of this page's own.
fn opens(address: &str, cx: &mut Cx<Assistants>) {
    if let Ok(url) = Url::parse(address) {
        cx.open_url(&url);
    }
}
