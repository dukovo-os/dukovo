// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small web engine for tests, which `TestApp::set_web` puts in the place
//! of the system's.
//!
//! It serves pages from the test's table, shows each as its title's colors
//! and a bar for each part, tells what is in it, follows its links, takes
//! text into its fields and runs no script: what a script would do, the
//! test does (`testing/web.rs`). It speaks the engine's protocol with the
//! same code on DukUI's side, so what a test sees of a page is what an app
//! does.
//!
//! It answers nothing while it is asked. What it was asked waits until the
//! test app's next turn ([`World::turn`]), as what another process says
//! comes later, and every run goes the same way.

mod html;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reading::tree::{Action as Offers, Node, Role, State as Is, Update};
use serde_json::Value;
use window_protocols::accessibility::Action as Does;
use window_protocols::web::messages::{Ask, Ears, Source, Start, Told};
use window_protocols::web::{
    Edit, Field, Focus, HTML_MOST, JSON_MOST, OFFER_MOST, Pick, Reason, RemotePictures, Reply,
    Security, State, Step, Way, can, drag, menu, modifiers,
};

use super::engine::{Cleared, Engine, Line, Person};
use super::files;
use super::link::Ear;
use crate::Url;
use html::{Html, Part, place};

/// The keys that do something in a page of a test's.
const TAB: u32 = 0xff09;
const ENTER: u32 = 0xff0d;
const BACKSPACE: u32 = 0xff08;
const LETTER_V: u32 = 0x76;

/// The kernel's number of a mouse's first button.
const PRIMARY: u32 = 0x110;
const SECONDARY: u32 = 0x111;

/// The number of the page's root in its tree. Its parts come after it.
const ROOT: u32 = 1;

/// A table of web pages for a test, which
/// [`TestApp::set_web`](crate::testing::TestApp::set_web) has the app's web views show.
///
/// A page is an address, or the name of a file in the bundle's `web` folder,
/// and its HTML, of which a test's page has the title, headings, words,
/// links, buttons, fields and pictures. It runs no script. An address that
/// is not in the table is one that no server has.
///
/// ```
/// use dukui::testing::TestWeb;
///
/// let web = TestWeb::with([
///     ("https://learn.example.org/", "<h1>Lessons</h1><a href='/1'>First</a>"),
///     ("https://learn.example.org/1", "<title>Lesson 1</title><h1>Verbs</h1>"),
///     ("index.html", "<h1>Welcome</h1>"),
/// ]);
/// # let _ = web;
/// ```
#[derive(Clone)]
pub struct TestWeb(Arc<World>);

impl std::fmt::Debug for TestWeb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("TestWeb").field(&self.0.lock().pages.keys()).finish()
    }
}

impl TestWeb {
    /// The pages of `table`, each by its address or its file's name.
    #[must_use]
    pub fn with<A, H>(table: impl IntoIterator<Item = (A, H)>) -> TestWeb
    where
        A: Into<String>,
        H: Into<String>,
    {
        let pages = table.into_iter().map(|(at, html)| (at.into(), html.into())).collect();
        TestWeb(Arc::new(World(Mutex::new(Held { pages, ..Held::default() }))))
    }

    pub(crate) fn engine(&self) -> Arc<dyn Engine> {
        Arc::new(Shared(Arc::clone(&self.0)))
    }

    pub(crate) fn world(&self) -> &Arc<World> {
        &self.0
    }
}

/// The engine's state, which the test, the app and its render thread reach.
pub(crate) struct World(Mutex<Held>);

#[derive(Default)]
struct Held {
    pages: BTreeMap<String, String>,
    asked: VecDeque<Asked>,
    /// Every page that was opened, in order. One that closed stays, so the
    /// numbers of the others do.
    open: Vec<Page>,
    person: Person,
    /// The stores that were emptied, each by its origin or all of them.
    cleared: Vec<Option<String>>,
    /// How many questions the pages have asked.
    questions: u32,
}

enum Asked {
    Open(Box<Source>, Arc<Ear>),
    Of(usize, Ask),
    Closed(usize),
    Clear(Option<String>, Cleared),
}

/// The world as the app's pages hold it.
struct Shared(Arc<World>);

impl Engine for Shared {
    fn open(&self, source: Source, ear: Arc<Ear>) {
        self.0.lock().asked.push_back(Asked::Open(Box::new(source), ear));
    }

    fn set_person(&self, person: Person) {
        self.0.lock().person = person;
    }

    fn clear(&self, origin: Option<String>, done: Cleared) {
        self.0.lock().asked.push_back(Asked::Clear(origin, done));
    }
}

/// The way to the page of this number.
struct To(Arc<World>, usize);

impl Line for To {
    fn ask(&self, ask: Ask) {
        self.0.lock().asked.push_back(Asked::Of(self.1, ask));
    }
}

impl Drop for To {
    fn drop(&mut self) {
        self.0.lock().asked.push_back(Asked::Closed(self.1));
    }
}

impl World {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does what was asked since the last time. Returns whether that was
    /// anything.
    pub(crate) fn turn(self: &Arc<World>) -> bool {
        let mut has_done = false;
        loop {
            let mut held = self.lock();
            let Some(asked) = held.asked.pop_front() else { return has_done };
            has_done = true;
            // What is told may be answered at once, which needs the lock.
            match asked {
                Asked::Open(source, ear) => {
                    let number = held.open.len();
                    held.open.push(Page::new(*source, Arc::clone(&ear)));
                    drop(held);
                    ear.opened(Box::new(To(Arc::clone(self), number)));
                    self.change(number, Page::start);
                }
                Asked::Of(number, ask) => {
                    drop(held);
                    self.change(number, |page, world| page.asked(ask, world));
                }
                Asked::Closed(number) => held.open[number].is_open = false,
                Asked::Clear(origin, done) => {
                    held.cleared.push(origin);
                    drop(held);
                    done(Ok(()));
                }
            }
        }
    }

    /// Changes the page `number`, and has the app told what it says then.
    fn change<T>(&self, number: usize, change: impl FnOnce(&mut Page, &mut Table<'_>) -> T) -> T {
        let mut held = self.lock();
        let Held { pages, open, questions, .. } = &mut *held;
        let page = &mut open[number];
        let done = change(page, &mut Table { pages, questions });
        page.describe();
        let (told, ear) = (std::mem::take(&mut page.told), Arc::clone(&page.ear));
        drop(held);
        told.into_iter().for_each(|told| ear.hear(told));
        done
    }

    /// The number of the `at`th page that is open.
    pub(crate) fn number_of(&self, at: usize) -> Option<usize> {
        let held = self.lock();
        let open = held.open.iter().enumerate().filter(|(_, page)| page.is_open);
        open.map(|(number, _)| number).nth(at)
    }

    /// What `read` reads of the page `number`.
    pub(crate) fn read<T>(&self, number: usize, read: impl FnOnce(&Page) -> T) -> T {
        read(&self.lock().open[number])
    }

    /// Has the page `number` tell what `make` gives for the number of a new
    /// question. Returns that number.
    pub(crate) fn ask(&self, number: usize, make: impl FnOnce(u32) -> Told) -> u32 {
        self.change(number, |page, table| {
            let question = table.question();
            page.told.push(make(question));
            question
        })
    }

    /// Has the page `number` call the bridge, as its script would.
    pub(crate) fn call(&self, number: usize, id: &str, arguments: &Value) -> Result<u32, String> {
        let origin = self.read(number, |page| {
            let origin = page.origin();
            let is_listed =
                origin.as_ref().is_some_and(|origin| page.source.bridge.contains(origin));
            origin.clone().filter(|_| is_listed).ok_or_else(|| {
                let origin = origin.unwrap_or_else(|| "a page of HTML".to_owned());
                format!(
                    "{origin} has no bridge: the source's `.bridge(..)` lists {:?}",
                    page.source.bridge
                )
            })
        })?;
        let text = arguments.to_string();
        let (file, size) = files::put(text.as_bytes(), JSON_MOST).map_err(|why| why.to_string())?;
        let command = id.to_owned();
        Ok(self.ask(number, |question| Told::Call { question, origin, command, file, size }))
    }

    /// Ends the page `number` as its process does when it crashes, or with
    /// `engine` the engine and all its pages.
    pub(crate) fn crash(&self, number: usize, engine: bool) {
        if !engine {
            self.change(number, |page, _| page.fail(Reason::Crashed, "CRASHED"));
            return;
        }
        let ears: Vec<_> = {
            let mut held = self.lock();
            let open = held.open.iter_mut().filter(|page| page.is_open);
            open.map(|page| {
                page.is_open = false;
                Arc::clone(&page.ear)
            })
            .collect()
        };
        ears.iter().for_each(|ear| ear.lost());
    }

    /// The stores the app emptied.
    #[cfg(test)]
    pub(crate) fn cleared(&self) -> Vec<Option<String>> {
        self.lock().cleared.clone()
    }

    #[cfg(test)]
    pub(crate) fn person(&self) -> Person {
        self.lock().person.clone()
    }
}

/// What a page needs of the world that it is in.
struct Table<'a> {
    pages: &'a BTreeMap<String, String>,
    questions: &'a mut u32,
}

impl Table<'_> {
    fn question(&mut self) -> u32 {
        *self.questions += 1;
        *self.questions
    }
}

/// How the app answered what the page asked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answered {
    Reply(Reply),
    Text(String),
    Name(String, String),
    /// The names of the files.
    Files(Vec<String>),
    Download,
    /// What a bridge's call gave.
    Gave(Value),
    /// Why it did not.
    Refused(String),
}

/// A page of the engine's.
pub(crate) struct Page {
    source: Source,
    ear: Arc<Ear>,
    pub(crate) is_open: bool,
    /// What is told once the lock is free.
    told: Vec<Told>,
    /// Where it was, where it is and where Back left.
    visits: Vec<Visit>,
    at: usize,
    html: Html,
    size: (u32, u32, u32),
    /// Counts the pictures, each in a buffer of its own.
    pictures: u32,
    wants_frame: bool,
    pointer: (f64, f64),
    /// The part with the keyboard, and whether the page has it at all.
    focus: Option<usize>,
    has_keyboard: bool,
    is_described: bool,
    /// The tree is another than was told.
    is_changed: bool,
    find: (usize, usize),
    pub(crate) held_back: bool,
    /// The menu that is open, by its number, and the link it is on.
    menu: Option<(u32, String)>,
    offered: Option<String>,
    offered_files: Vec<String>,
    /// What the page would do with what is over it.
    takes: u32,
    /// The names of the files that were dropped on it.
    pub(crate) dropped: Vec<String>,
    /// What became of what was dragged out of it.
    pub(crate) drag_ended: Option<u32>,
    /// Where the page goes when the app answers yes.
    leaving: Vec<(u32, Visit)>,
    pub(crate) posted: Vec<String>,
    pub(crate) answers: BTreeMap<u32, Answered>,
    /// The buttons that were pressed.
    pub(crate) pressed: Vec<String>,
    pub(crate) is_shown: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Visit {
    Address(String),
    Asset(String),
    Html(String),
}

impl Page {
    fn new(source: Source, ear: Arc<Ear>) -> Page {
        Page {
            source,
            ear,
            is_open: true,
            told: Vec::new(),
            visits: Vec::new(),
            at: 0,
            html: Html::default(),
            size: (0, 0, 120),
            pictures: 0,
            wants_frame: false,
            pointer: (0.0, 0.0),
            focus: None,
            has_keyboard: false,
            is_described: false,
            is_changed: true,
            find: (0, 0),
            held_back: false,
            menu: None,
            offered: None,
            offered_files: Vec::new(),
            takes: 0,
            dropped: Vec::new(),
            drag_ended: None,
            leaving: Vec::new(),
            posted: Vec::new(),
            answers: BTreeMap::new(),
            pressed: Vec::new(),
            is_shown: false,
        }
    }

    fn start(&mut self, table: &mut Table<'_>) {
        let first = match self.source.start.clone() {
            Start::Address(address) => Visit::Address(address),
            Start::Asset(name) => Visit::Asset(name),
            Start::Html(text, _) => Visit::Html(text),
        };
        self.go(first, table);
    }

    fn go(&mut self, to: Visit, table: &Table<'_>) {
        self.visits.truncate(self.at + 1);
        self.visits.push(to);
        self.at = self.visits.len() - 1;
        self.show(table);
    }

    /// Loads the page that it is at.
    fn show(&mut self, table: &Table<'_>) {
        let Some(visit) = self.visits.get(self.at).cloned() else { return };
        self.told.push(Told::State { state: State::Loading, progress: 0 });
        let (address, text, security) = match visit {
            Visit::Address(address) => {
                let html = table.pages.get(&address).cloned();
                (address, html, Security::Secure)
            }
            Visit::Asset(name) => {
                let html = table.pages.get(&name).cloned();
                (format!("app://bundle/{name}"), html, Security::Bundle)
            }
            Visit::Html(text) => (String::new(), Some(text), Security::None),
        };
        let is_of_the_web = address.starts_with("https://");
        self.told.push(Told::Address { address: address.clone(), whole: true });
        (self.html, self.focus, self.held_back) = (Html::default(), None, false);
        self.is_changed = true;
        let Some(text) = text else {
            let why = match security {
                Security::Bundle => (Reason::NotFound, "ERR_FILE_NOT_FOUND"),
                _ if is_of_the_web => (Reason::NoSuchName, "ERR_NAME_NOT_RESOLVED"),
                _ => (Reason::NotAllowed, "ERR_BLOCKED_BY_CLIENT"),
            };
            self.tell_can();
            return self.fail(why.0, why.1);
        };
        self.html = Html::read(&text);
        self.told.push(Told::Title { title: self.html.title.clone() });
        self.told.push(Told::Security { security });
        self.tell_can();
        if address.is_empty()
            && self.source.remote_pictures == RemotePictures::Ask
            && self.html.has_remote_pictures()
        {
            self.held_back = true;
            self.told.push(Told::HeldBack);
        }
        self.told.push(Told::State { state: State::Loaded, progress: 1000 });
        self.changed();
    }

    fn fail(&mut self, reason: Reason, words: &str) {
        self.told.push(Told::Failed { reason, words: words.to_owned() });
        self.told.push(Told::State { state: State::Failed, progress: 1000 });
    }

    fn tell_can(&mut self) {
        let mut what = 0;
        for (is, bit) in [
            (self.at > 0, can::BACK),
            (self.at + 1 < self.visits.len(), can::FORWARD),
            (self.field().is_some(), can::PASTE),
        ] {
            what |= if is { bit } else { 0 };
        }
        self.told.push(Told::Can { can: what });
    }

    /// It shows something else now.
    fn changed(&mut self) {
        self.is_changed = true;
        if !self.wants_frame && self.size.0 > 0 {
            self.wants_frame = true;
            self.told.push(Told::WantsFrame);
        }
    }

    /// Where it is, as an origin.
    pub(crate) fn origin(&self) -> Option<String> {
        match self.visits.get(self.at)? {
            Visit::Address(address) => {
                Url::parse(address).ok().map(|url| url.origin().as_str().to_owned())
            }
            // The one origin of the app's own that its source names.
            Visit::Asset(_) => {
                self.source.bridge.iter().find(|origin| origin.starts_with("app://")).cloned()
            }
            Visit::Html(_) => None,
        }
    }

    fn asked(&mut self, ask: Ask, table: &mut Table<'_>) {
        match ask {
            Ask::SetSize { width, height, scale } => {
                self.size = (width, height, scale);
                self.changed();
            }
            Ask::SetShown { shown } => self.is_shown = shown,
            Ask::Frame { .. } => self.draw(),
            Ask::Release { buffer } => self.told.push(Told::BufferGone { buffer }),
            Ask::Load { address } => self.go(Visit::Address(address), table),
            Ask::LoadHtml { file, size, .. } => {
                self.go(Visit::Html(text_of(&file, size, HTML_MOST)), table);
            }
            Ask::Go { step } => self.step(step, table),
            Ask::LoadRemote => self.held_back = false,
            Ask::Focus { focus } => self.set_focus(focus),
            Ask::Pointer { x, y, .. } => self.pointer = (x, y),
            Ask::Button { button: PRIMARY, pressed: true, .. } => {
                let under = self.under_pointer();
                self.put_focus(under.filter(|at| self.html.parts[*at].takes_focus()));
            }
            Ask::Button { button: PRIMARY, pressed: false, .. } => {
                if let Some(at) = self.under_pointer().filter(|at| Some(*at) == self.focus) {
                    self.press(at, table);
                }
            }
            Ask::Button { button: SECONDARY, pressed: true, .. } => self.open_menu(table),
            Ask::Key { number, symbol, text, pressed: true, modifiers: held, .. } => {
                if !self.key(symbol, &text, held, table) {
                    self.told.push(Told::KeyUnused { number });
                }
            }
            Ask::Type { text, .. } => self.type_text(&text),
            Ask::Edit { edit: Edit::Delete } => self.set_text(String::new()),
            Ask::Offer { kind, file, size } if kind.starts_with("text/plain") => {
                self.offered = Some(text_of(&file, size, OFFER_MOST));
            }
            Ask::OfferFile { name, .. } => self.offered_files.push(name),
            Ask::Paste { .. } => self.paste(),
            Ask::DragOver { x, y, allowed, .. } => {
                // What was offered before says only which forms there are.
                self.offered = None;
                self.offered_files.clear();
                self.pointer = (x, y);
                let under = self.under_pointer().and_then(|at| self.html.parts.get(at));
                let is_field = matches!(under, Some(Part::Field { .. }));
                let takes = if is_field { drag::COPY & allowed } else { 0 };
                if std::mem::replace(&mut self.takes, takes) != takes {
                    self.told.push(Told::DragTakes { does: takes });
                }
            }
            Ask::DragLeft => {
                (self.takes, self.offered) = (0, None);
                self.offered_files.clear();
            }
            Ask::Drop => {
                self.takes = 0;
                self.dropped.append(&mut self.offered_files);
                let under = self.under_pointer();
                self.put_focus(under);
                self.paste();
            }
            Ask::DragEnded { done } => self.drag_ended = Some(done),
            Ask::Find { text, match_case } => {
                let count = self.html.count(&text, match_case);
                self.find = (count, count.min(1));
                self.tell_found();
            }
            Ask::FindNext { backward } => {
                let (count, current) = self.find;
                if count > 0 {
                    let step = if backward { count - 1 } else { 1 };
                    self.find.1 = (current + count - 1 + step) % count + 1;
                }
                self.tell_found();
            }
            Ask::SetZoom { zoom } => {
                self.told.push(Told::Zoom { zoom });
                self.changed();
            }
            Ask::Answer { question, answer } => {
                let leaving = self.leaving.extract_if(.., |(of, _)| *of == question).next();
                if let Some((_, to)) = leaving.filter(|_| answer == Reply::Yes) {
                    self.go(to, table);
                }
                self.answers.insert(question, Answered::Reply(answer));
            }
            Ask::AnswerText { question, text } => {
                self.answers.insert(question, Answered::Text(text));
            }
            Ask::AnswerName { question, name, password } => {
                self.answers.insert(question, Answered::Name(name, password));
            }
            Ask::AnswerFiles { question } => {
                let files = std::mem::take(&mut self.offered_files);
                self.answers.insert(question, Answered::Files(files));
            }
            Ask::AnswerDownload { question, .. } => {
                self.answers.insert(question, Answered::Download);
            }
            Ask::AnswerCall { question, file, size } => {
                let gave = serde_json::from_str(&text_of(&file, size, JSON_MOST));
                self.answers.insert(question, Answered::Gave(gave.unwrap_or_default()));
            }
            Ask::RefuseCall { question, words } => {
                self.answers.insert(question, Answered::Refused(words));
            }
            Ask::Pick { menu, pick } => {
                let picked = self.menu.take().filter(|(number, _)| *number == menu);
                if let Some((_, to)) = picked.filter(|_| pick == Pick::OpenLink) {
                    self.follow(&to, true, table);
                }
            }
            Ask::Post { file, size } => self.posted.push(text_of(&file, size, JSON_MOST)),
            Ask::SetDescribed { described } => {
                (self.is_described, self.is_changed) = (described, true);
            }
            Ask::Act { node, action, argument } => self.act(node, action, argument, table),
            _ => {}
        }
    }

    fn step(&mut self, step: Step, table: &Table<'_>) {
        match step {
            Step::Back if self.at > 0 => self.at -= 1,
            Step::Forward if self.at + 1 < self.visits.len() => self.at += 1,
            Step::Reload | Step::ReloadAll => {}
            _ => return,
        }
        self.show(table);
    }

    fn tell_found(&mut self) {
        let (count, current) = (short(self.find.0), short(self.find.1));
        self.told.push(Told::Found { count, current });
    }

    /// Asks for the menu of what is under the pointer.
    fn open_menu(&mut self, table: &mut Table<'_>) {
        let (on, link) = match self.under_pointer().and_then(|at| self.html.parts.get(at)) {
            Some(Part::Link { to, .. }) => (menu::LINK, to.clone()),
            Some(Part::Field { .. }) => (menu::FIELD, String::new()),
            _ => (0, String::new()),
        };
        let number = table.question();
        self.menu = Some((number, link.clone()));
        let [x, y] = [self.pointer.0, self.pointer.1].map(|at| at as i32);
        self.told.push(Told::Menu { menu: number, on, x, y, link });
    }

    fn under_pointer(&self) -> Option<usize> {
        let (x, y) = self.pointer;
        let is_in = |at: i32, length: i32, place: f64| {
            (f64::from(at)..f64::from(at + length)).contains(&place)
        };
        let mut parts = self.html.parts.iter().enumerate();
        parts.find_map(|(index, part)| {
            let [left, top, width, height] = place(index, part);
            (is_in(left, width, x) && is_in(top, height, y)).then_some(index)
        })
    }

    /// The person or the reader does what the part `at` is for.
    fn press(&mut self, at: usize, table: &mut Table<'_>) {
        match self.html.parts.get(at).cloned() {
            Some(Part::Link { to, .. }) => self.follow(&to, true, table),
            Some(Part::Button(words)) => self.pressed.push(words),
            _ => {}
        }
    }

    /// Goes to where a link to `to` leads: in the view, or by asking the app.
    fn follow(&mut self, to: &str, person: bool, table: &mut Table<'_>) {
        let origin = self.origin();
        let address = match (&origin, to) {
            (_, to) if to.contains(':') => to.to_owned(),
            (Some(origin), to) => format!("{origin}/{}", to.trim_start_matches('/')),
            (None, to) => to.to_owned(),
        };
        if let Some(Visit::Asset(_)) = self.visits.get(self.at)
            && !to.contains(':')
        {
            return self.go(Visit::Asset(to.trim_start_matches('/').to_owned()), table);
        }
        let goes_to = Url::parse(&address).ok().map(|url| url.origin().as_str().to_owned());
        let first = match &self.source.start {
            Start::Address(first) => {
                Url::parse(first).ok().map(|url| url.origin().as_str().to_owned())
            }
            _ => None,
        };
        let is_in = if self.source.goes_anywhere && address.starts_with("https://") {
            true
        } else if self.source.sites.is_empty() {
            goes_to.is_some() && goes_to == first
        } else {
            goes_to.is_some_and(|origin| self.source.sites.contains(&origin))
        };
        if is_in {
            return self.go(Visit::Address(address), table);
        }
        let question = table.question();
        self.leaving.push((question, Visit::Address(address.clone())));
        self.told.push(Told::Navigates { question, address, way: Way::ALL[0], person });
    }

    /// What a script of the page does when it goes to `to` by itself.
    fn wander(&mut self, to: &str, table: &mut Table<'_>) {
        self.follow(to, false, table);
    }

    fn set_focus(&mut self, focus: Focus) {
        let mut stops = self.stops();
        self.has_keyboard = focus != Focus::Lost;
        match focus {
            Focus::Lost | Focus::Given => self.tell_field(),
            Focus::First => self.put_focus(stops.next()),
            Focus::Last => self.put_focus(stops.next_back()),
        }
        self.changed();
    }

    fn stops(&self) -> impl DoubleEndedIterator<Item = usize> + use<> {
        let parts = self.html.parts.iter().enumerate();
        let stops: Vec<_> =
            parts.filter(|(_, part)| part.takes_focus()).map(|(at, _)| at).collect();
        stops.into_iter()
    }

    fn put_focus(&mut self, at: Option<usize>) {
        if self.focus != at {
            self.focus = at;
            self.tell_field();
            self.tell_can();
            self.changed();
        }
    }

    /// The text of the field that has the keyboard.
    fn field(&self) -> Option<(&str, bool)> {
        match self.html.parts.get(self.focus?)? {
            Part::Field { value, is_password, .. } => Some((value, *is_password)),
            _ => None,
        }
    }

    fn tell_field(&mut self) {
        let field = self.field().filter(|_| self.has_keyboard);
        let (field, text) = match field {
            Some((text, true)) => (Field::Password, text.to_owned()),
            Some((text, false)) => (Field::Text, text.to_owned()),
            None => (Field::None, String::new()),
        };
        let at = self.focus.and_then(|at| Some(place(at, self.html.parts.get(at)?)));
        let [x, y, _, height] = at.unwrap_or_default();
        self.told.push(Told::Field { field, x, y, width: 1, height });
        let cursor = short(text.len());
        self.told.push(Told::FieldText { text, cursor, anchor: cursor });
    }

    fn type_text(&mut self, text: &str) {
        if let Some((had, _)) = self.field() {
            let text = format!("{had}{text}");
            self.set_text(text);
        }
    }

    fn set_text(&mut self, text: String) {
        let part = self.focus.and_then(|at| self.html.parts.get_mut(at));
        if let Some(Part::Field { value, .. }) = part {
            *value = text;
            self.tell_field();
            self.changed();
        }
    }

    /// Whether the page has a use for the key.
    fn key(&mut self, symbol: u32, text: &str, held: u32, table: &mut Table<'_>) -> bool {
        if symbol == TAB {
            let is_back = held & modifiers::SHIFT != 0;
            let next = match (self.focus, is_back) {
                (Some(on), false) => self.stops().find(|at| *at > on),
                (Some(on), true) => self.stops().rfind(|at| *at < on),
                (None, false) => self.stops().next(),
                (None, true) => self.stops().next_back(),
            };
            match next {
                Some(at) => self.put_focus(Some(at)),
                None => self.told.push(Told::FocusLeft { backward: is_back }),
            }
            return true;
        }
        if symbol == ENTER
            && let Some(at) = self.focus.filter(|_| self.field().is_none())
        {
            self.press(at, table);
            return true;
        }
        let Some((had, _)) = self.field() else { return false };
        let is_command = held & (modifiers::CONTROL | modifiers::ALT | modifiers::SUPER) != 0;
        if symbol == BACKSPACE {
            let mut left = had.to_owned();
            left.pop();
            self.set_text(left);
        } else if symbol == LETTER_V && held & modifiers::CONTROL != 0 {
            self.paste();
        } else if is_command || text.is_empty() || text.chars().any(char::is_control) {
            return false;
        } else {
            self.type_text(text);
        }
        true
    }

    fn paste(&mut self) {
        if let Some(text) = self.offered.take() {
            self.type_text(&text);
        }
    }

    fn act(&mut self, node: u32, action: u32, argument: String, table: &mut Table<'_>) {
        let at = usize::try_from(node.saturating_sub(ROOT + 1)).unwrap_or(usize::MAX);
        let Some(part) = self.html.parts.get(at) else { return };
        let takes_focus = part.takes_focus();
        match Does::of(action) {
            Some(Does::Press) => self.press(at, table),
            Some(Does::Focus) if takes_focus => self.put_focus(Some(at)),
            Some(Does::SetValue) => {
                self.put_focus(Some(at));
                self.set_text(argument);
            }
            _ => {}
        }
    }

    /// Tells what is in the page, if it is to and that changed.
    fn describe(&mut self) {
        if !self.is_described || !std::mem::take(&mut self.is_changed) {
            return;
        }
        let mut nodes = vec![Node {
            id: ROOT,
            role: Role::WebView,
            name: self.html.title.clone(),
            children: (0..self.html.parts.len()).map(node_of).collect(),
            ..Node::default()
        }];
        nodes.extend(self.html.parts.iter().enumerate().map(|(at, part)| described(at, part)));
        let focus = self.focus.filter(|_| self.has_keyboard).map_or(ROOT, node_of);
        let update = Update { root: Some(ROOT), focus: Some(focus), nodes, ..Update::default() };
        if let Ok((file, size)) = files::put(&update.written(), JSON_MOST) {
            self.told.push(Told::Tree { file, size });
        }
    }

    /// Draws a pattern: a ground in a color of the page's title, and a bar
    /// where each part is.
    fn draw(&mut self) {
        if !std::mem::take(&mut self.wants_frame) {
            return;
        }
        let (width, height, scale) = self.size;
        let pixels = |units: u32| (u64::from(units) * u64::from(scale)).div_ceil(120);
        let (wide, high) = (pixels(width), pixels(height));
        let ground = self.html.title.bytes().fold(0u8, u8::wrapping_add);
        let light = [255 - ground % 48, 255, 255 - ground % 24, 255];
        let mut row_of = vec![light; usize::try_from(wide).unwrap_or(0)];
        let mut picture = Vec::with_capacity(row_of.len() * usize::try_from(high).unwrap_or(0) * 4);
        let bars: Vec<_> =
            self.html.parts.iter().enumerate().map(|(at, part)| place(at, part)).collect();
        for y in 0..high {
            let unit = i64::try_from(y * 120 / u64::from(scale.max(1))).unwrap_or(i64::MAX);
            let is_in =
                |bar: &&[i32; 4]| (i64::from(bar[1])..i64::from(bar[1] + bar[3])).contains(&unit);
            let bar = bars.iter().find(is_in);
            let [from, to] = bar.map_or([0, 0], |[x, _, long, _]| {
                [*x, x + long].map(|at| pixels(u32::try_from(at).unwrap_or(0)).min(wide))
            });
            row_of.fill(light);
            if let (Ok(from), Ok(to)) = (usize::try_from(from), usize::try_from(to)) {
                row_of[from..to].fill([90, 80, 70, 255]);
            }
            picture.extend(row_of.iter().flatten());
        }
        let (Ok(width), Ok(height)) = (u32::try_from(wide), u32::try_from(high)) else { return };
        if let Ok((file, _)) = files::put(&picture, u32::MAX) {
            self.pictures += 1;
            let buffer = self.pictures;
            self.told.push(Told::Buffer { buffer, file, width, height, stride: width * 4 });
            self.told.push(Told::Picture { surface: 0, buffer, damage: Vec::new() });
        }
    }

    /// Where it is, as its address.
    pub(crate) fn address(&self) -> &str {
        match self.visits.get(self.at) {
            Some(Visit::Address(address) | Visit::Asset(address)) => address,
            Some(Visit::Html(_)) | None => "",
        }
    }
}

impl World {
    /// Has the script of the page `number` go to `address` by itself.
    pub(crate) fn wander(&self, number: usize, address: &str) {
        self.change(number, |page, table| page.wander(address, table));
    }

    /// Tells `told` as the page `number` would.
    pub(crate) fn tell(&self, number: usize, told: Told) {
        self.change(number, |page, _| page.told.push(told));
    }
}

fn node_of(at: usize) -> u32 {
    short(at) + ROOT + 1
}

fn described(at: usize, part: &Part) -> Node {
    let (role, actions) = match part {
        Part::Heading(..) => (Role::Heading, Vec::new()),
        Part::Words(_) => (Role::Label, Vec::new()),
        Part::Link { .. } => (Role::Link, vec![Offers::Press]),
        Part::Button(_) => (Role::Button, vec![Offers::Press]),
        Part::Field { is_password: true, .. } => (Role::PasswordField, vec![Offers::SetValue]),
        Part::Field { .. } => (Role::Field, vec![Offers::SetValue]),
        Part::Picture { .. } => (Role::Image, Vec::new()),
    };
    let (value, states) = match part {
        Part::Field { is_password: true, .. } => (String::new(), vec![Is::Protected]),
        Part::Field { value, .. } => (value.clone(), Vec::new()),
        _ => (String::new(), Vec::new()),
    };
    let level = if let Part::Heading(level, _) = part { Some(*level) } else { None };
    Node {
        id: node_of(at),
        role,
        name: part.words().to_owned(),
        value,
        states,
        actions,
        level,
        at: Some(place(at, part)),
        ..Node::default()
    }
}

fn text_of(file: &std::fs::File, size: u32, most: u32) -> String {
    let bytes = files::take(file, size, most).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn short(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
