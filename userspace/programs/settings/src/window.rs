// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: the way through the pages, the path and the search on its
//! glass, the tree of the pages on the left and one page on the right.
//!
//! It knows of a page only what [`PAGES`] says. The settings are the
//! [`Store`]'s, to which it hands on what the rows change.

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::prelude::*;
use settings_file::before::{self, Kept};

use crate::answers::Answers;
use crate::changed::Service;
use crate::key::Key;
use crate::last::{Last, Remember};
use crate::look::{Face, Ground, Step, press, title};
use crate::pages::{Group, PAGES, Page, PutBack, Undoes, home, installed, services};
use crate::place::{Go, Place};
use crate::results;
use crate::rows::{Owns, Row};
use crate::search::{Listed, found, listed};
use crate::store::{Store, StoreCommand};

/// The window's size as it opens, high enough that the tree of the pages
/// has every group open, and the least it is made: low enough in the
/// largest text for a screen of 600 points, since each page scrolls.
const SIZE: (f64, f64) = (1026.0, 674.0);
const LEAST: (f64, f64) = (400.0, 320.0);

/// The width below which the tree is behind a button, and the one below which
/// the glass has no more than the way back, the page's name and the search.
const NARROW: f64 = 860.0;
const TIGHT: f64 = 480.0;

/// How wide the tree is, and the search box, which is narrower beside the
/// tree's button, and in the least room.
const TREE: f64 = 210.0;
const SEARCH: [f64; 3] = [190.0, 150.0, 110.0];

/// How high the row on the glass is.
const BAR: f64 = 43.0;

/// How high the tree is that opens from its button, at the most.
const TREE_HIGH: f64 = 380.0;

/// How high the line under a page is.
const FOOT: f64 = 44.0;

/// The room around a page, how far apart its rows are, and how high one is at least.
pub(crate) const AROUND: f64 = 20.0;
const APART: f64 = 10.0;
const ROW: f64 = 24.0;

/// How long a row stays lit that a search found.
pub(crate) const LIT: Duration = Duration::from_millis(1600);

/// How many pages Back goes through at the most: more than a person looks
/// at before they close the window.
const BACK_MOST: usize = 100;

/// What is done in the window.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowCommand {
    /// A row changes the settings.
    Store(StoreCommand),
    /// Goes to the page with this ID.
    Go(&'static str),
    /// Opens the page with this ID in a window of its own.
    Another(&'static str),
    /// Goes to a page, and to the row of this name there.
    Find(&'static str, Option<&'static str>),
    /// Goes to an app's own settings, as a search found them.
    FindIts(String),
    /// The page went elsewhere on itself, or the window told it to.
    Placed,
    /// Goes to the page looked at before.
    Back,
    /// Goes to the page that Back left.
    Forward,
    /// Goes to the page of Storage, from a line of Home that warns of a disk.
    ShowStorage,
    /// Asks whether the update that waits is to restart the computer now.
    AskRestart,
    /// Installs it and restarts the computer, after the system asked for the
    /// administrator.
    Restart,
    /// The computer is not restarted, as the person chose.
    NoRestart,
    /// Whether that began, or why not.
    Restarts(Result<(), String>),
    /// Put back, of a change that cannot be: it says why.
    Stays {
        /// Whether it is the whole computer's.
        of_computer: bool,
    },
    /// Has the service that keeps a setting put it back.
    TurnBack(Service),
    /// Whether it did, or why not.
    Turned(Result<(), Text>),
    /// What Home says of the computer was read.
    Facts(Box<home::Facts>),
    /// Goes to the page of every change, under Home.
    Changes,
    /// Forgets the pages used last.
    Forget,
    /// Goes to the search box.
    Search,
    /// The search box holds this.
    Asked(String),
    /// Goes to the first that the search found.
    First,
    /// The pages of Help were read, for their answers.
    Answers(Answers),
    /// Opens Help at the answer with this ID.
    Answer(String),
    /// The tree behind its button shows or does not.
    Tree(bool),
    /// Puts the page back as it was built, or asks about the pins first.
    PutBack,
    /// The pins are put back too, or stay.
    PinsToo(bool),
    /// What the person made elsewhere is put back too, or stays.
    AppsToo(bool),
    /// What another program keeps was put back, with what undoes that, or
    /// why it was not.
    Elsewhere(PutBack),
    /// A change of another program's was undone, or why it was not.
    Undone(Result<(), Text>),
    /// Puts the page back, after it asked.
    PutBackSo,
    /// The page stays as it is.
    Keep,
    /// The row that was found is lit no longer.
    Unlit,
    /// The settings changed: a reset may have reached the files.
    Changed,
    /// The program was started again, for the page with this ID and what of
    /// the page's own was named with it.
    Opened(Option<&'static str>, Option<String>),
    /// The program was started for a page that there is not, of this name.
    NoPage(String),
}

impl Commands for WindowCommand {
    fn id(&self) -> &'static str {
        match self {
            WindowCommand::Store(command) => command.id(),
            WindowCommand::Go(_) => "window.go",
            WindowCommand::Another(_) => "window.another",
            WindowCommand::Find(..) => "window.find",
            WindowCommand::FindIts(_) => "window.find-its",
            WindowCommand::Placed => "window.placed",
            WindowCommand::Back => "window.back",
            WindowCommand::Forward => "window.forward",
            WindowCommand::Changes => "window.changes",
            WindowCommand::ShowStorage => "window.show-storage",
            WindowCommand::AskRestart => "window.ask-restart",
            WindowCommand::Restart => "window.restart",
            WindowCommand::NoRestart => "window.no-restart",
            WindowCommand::Restarts(_) => "window.restarts",
            WindowCommand::Stays { .. } => "window.stays",
            WindowCommand::TurnBack(_) => "window.turn-back",
            WindowCommand::Turned(_) => "window.turned",
            WindowCommand::Facts(_) => "window.facts",
            WindowCommand::Forget => "window.forget",
            WindowCommand::Search => "window.search",
            WindowCommand::Asked(_) => "window.asked",
            WindowCommand::First => "window.first",
            WindowCommand::Answers(_) => "window.answers",
            WindowCommand::Answer(_) => "window.answer",
            WindowCommand::Tree(_) => "window.tree",
            WindowCommand::PutBack => "window.put-back",
            WindowCommand::PinsToo(_) => "window.pins-too",
            WindowCommand::AppsToo(_) => "window.apps-too",
            WindowCommand::Elsewhere(_) => "window.elsewhere",
            WindowCommand::Undone(_) => "window.undone",
            WindowCommand::PutBackSo => "window.put-back-so",
            WindowCommand::Keep => "window.keep",
            WindowCommand::Unlit => "window.unlit",
            WindowCommand::Changed => "window.changed",
            WindowCommand::Opened(..) => "window.opened",
            WindowCommand::NoPage(_) => "window.no-page",
        }
    }

    fn attributes(&self) -> Attributes {
        let its = Attributes::new();
        match self {
            WindowCommand::Store(command) => command.attributes(),
            WindowCommand::Back => its.standard("navigate.back").shortcuts(&["Alt+Left"]),
            WindowCommand::Forward => its.standard("navigate.forward").shortcuts(&["Alt+Right"]),
            WindowCommand::Search => its.standard("edit.find").shortcuts(&["Ctrl+F"]),
            WindowCommand::Opened(..)
            | WindowCommand::NoPage(_)
            | WindowCommand::Unlit
            | WindowCommand::Changed
            | WindowCommand::Placed
            | WindowCommand::Answers(_)
            | WindowCommand::Elsewhere(_)
            | WindowCommand::Undone(_)
            | WindowCommand::Restarts(_)
            | WindowCommand::Turned(_)
            | WindowCommand::Facts(_) => its.internal(),
            _ => its,
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            WindowCommand::Store(command) => return command.message(),
            WindowCommand::Go(_) | WindowCommand::Find(..) | WindowCommand::FindIts(_) => {
                t!("go-to-page")
            }
            WindowCommand::Another(_) => t!("open-another"),
            WindowCommand::Back => t!("back"),
            WindowCommand::Forward => t!("forward"),
            WindowCommand::Search | WindowCommand::Asked(_) => t!("search"),
            WindowCommand::Tree(_) => t!("pages"),
            WindowCommand::PutBack => t!("put-page-back"),
            WindowCommand::Changes => t!("home-all"),
            WindowCommand::ShowStorage => t!("home-show-storage"),
            WindowCommand::AskRestart => t!("home-restart"),
            WindowCommand::Restart => t!("home-update-and-restart"),
            WindowCommand::Stays { .. } | WindowCommand::TurnBack(_) => t!("lately-put-back"),
            WindowCommand::Forget => t!("home-forget"),
            WindowCommand::PinsToo(_) => t!("pins-too"),
            WindowCommand::AppsToo(_) => t!("apps-too"),
            WindowCommand::PutBackSo => t!("put-back-so"),
            _ => return None,
        })
    }
}

impl SetsValue<&'static str> for WindowCommand {
    fn with_value(self, page: &'static str) -> WindowCommand {
        WindowCommand::Go(page)
    }
}

impl SetsValue<bool> for WindowCommand {
    fn with_value(self, value: bool) -> WindowCommand {
        match self {
            WindowCommand::Store(command) => WindowCommand::Store(command.with_value(value)),
            WindowCommand::Tree(_) => WindowCommand::Tree(value),
            WindowCommand::PinsToo(_) => WindowCommand::PinsToo(value),
            WindowCommand::AppsToo(_) => WindowCommand::AppsToo(value),
            other => other,
        }
    }
}

impl SetsValue<String> for WindowCommand {
    fn with_value(self, value: String) -> WindowCommand {
        match self {
            WindowCommand::Store(command) => WindowCommand::Store(command.with_value(value)),
            _ => WindowCommand::Asked(value),
        }
    }
}

impl SetsValue<u32> for WindowCommand {
    fn with_value(self, value: u32) -> WindowCommand {
        match self {
            WindowCommand::Store(command) => WindowCommand::Store(command.with_value(value)),
            other => other,
        }
    }
}

impl SetsValue<f64> for WindowCommand {
    fn with_value(self, value: f64) -> WindowCommand {
        match self {
            WindowCommand::Store(command) => WindowCommand::Store(command.with_value(value)),
            other => other,
        }
    }
}

/// Where the window is, or was.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    /// The page, by its ID.
    page: &'static str,
    /// What of the page, where it has places of its own ([`Page::spot`]).
    its: Option<String>,
}

impl Spot {
    /// The page `page` itself.
    fn of(page: &'static str) -> Spot {
        Spot { page, its: None }
    }
}

/// What the window was opened at and does not have. A line over the page says
/// it, which the screen reader hears as it comes.
enum Missing {
    /// A page of this name.
    Page(String),
    /// A setting of this name, on the page that shows.
    Setting(String),
    /// A setting that the page has on other computers, or by another setting.
    NotHere(Listed),
}

impl Missing {
    /// The line that says so, while it is so.
    fn line(&self, store: &Store) -> Option<Text> {
        match self {
            Missing::Page(name) => Some(t!("no-such-page", page = Text::data(name))),
            Missing::Setting(name) => Some(t!("no-such-setting", setting = Text::data(name))),
            Missing::NotHere(its) => {
                (!its.is_there(store)).then(|| t!("setting-not-here", setting = its.title.clone()))
            }
        }
    }
}

/// The pages that have things of their own, one of which can be named: a
/// program of the person's, and a desktop.
const NAMING: [&str; 2] = ["added-by-you", "wallpaper"];

/// The most characters of a name in such a line.
const NAME_MOST: usize = 64;

/// The window's content, around whichever page it is on.
pub struct Frame {
    store: Shared<Store>,
    last: Shared<Last>,
    /// Where the window is, as its page reads it.
    place: Shared<Place>,
    page: &'static Page,
    /// What of the page shows, if not all of it ([`Spot::its`]).
    its: Option<String>,
    /// What Home says of the computer, read as it is gone to.
    facts: home::Facts,
    back: Vec<Spot>,
    forward: Vec<Spot>,
    asked: String,
    /// The answers of Help, which are read once something is asked for.
    answers: Option<Answers>,
    /// The row that a search found, and until when it is lit.
    lit: Option<(&'static str, DateTime)>,
    /// Whether the tree behind its button shows.
    tree: bool,
    /// While it asks how to put the page back, whether the pins go too.
    asks: Option<bool>,
    /// Whether it asks if the computer is to restart now.
    asks_restart: bool,
    /// What undoes the last putting back of what another program keeps.
    undoes: Option<Undoes>,
    /// Why another program did not put back all of what it keeps.
    refused: Option<Text>,
    /// What was asked for and is not there.
    missing: Option<Missing>,
    /// How many resets the reader was told of.
    said: u64,
    owns: Owns,
}

/// The tree beside the page, in a window with room for both. In a narrow one
/// the tree is not shown, as it opens from a button then.
struct Beside;

impl Layout for Beside {
    fn size(&self, room: Constraints, _children: &mut Children<'_>) -> Size {
        room.fit(Size::new(room.max_width(), room.max_height()))
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let tree = if bounds.width() < NARROW { 0.0 } else { TREE };
        let sizes = [tree, bounds.width() - tree].map(|wide| Size::new(wide, bounds.height()));
        for (child, size) in sizes.into_iter().enumerate() {
            children.measure(child, Constraints::tight(size));
        }
        if tree > 0.0 {
            children.place(0, bounds.origin, sizes[0]);
        }
        children.place(1, Point::new(bounds.left() + tree, bounds.top()), sizes[1]);
    }
}

/// The steps of the path in one line. In too little room the first are left
/// out, so that the page's own name, the last, is always there.
struct Trail;

/// The room between two steps of the path.
const STEPS_APART: f64 = 9.0;

impl Layout for Trail {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let loose = Constraints::loose(Size::new(f64::INFINITY, f64::INFINITY));
        let (mut wide, mut high) = (0.0, 0.0_f64);
        for child in 0..children.len() {
            let size = children.measure(child, loose);
            wide += size.width + if child > 0 { STEPS_APART } else { 0.0 };
            high = high.max(size.height);
        }
        room.fit(Size::new(wide, high))
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let loose = Constraints::loose(Size::new(f64::INFINITY, f64::INFINITY));
        let sizes: Vec<Size> =
            (0..children.len()).map(|child| children.measure(child, loose)).collect();
        let Some(mut first) = sizes.len().checked_sub(1) else { return };
        let mut wide = sizes[first].width;
        while first > 0 && wide + STEPS_APART + sizes[first - 1].width <= bounds.width() {
            first -= 1;
            wide += STEPS_APART + sizes[first].width;
        }
        let mut left = bounds.left();
        for (child, size) in sizes.iter().enumerate().skip(first) {
            let mut size = *size;
            if size.width > bounds.width() {
                size.width = bounds.width();
                children.measure(child, Constraints::tight(size));
            }
            let top = bounds.top() + (bounds.height() - size.height) / 2.0;
            children.place(child, Point::new(left, top), size);
            left += size.width + STEPS_APART;
        }
    }
}

/// The name that a row of the page is scrolled to by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RowOf(&'static str);

/// The page that the window opens on before one was used.
const FIRST: &str = home::ID;

/// What F1 opens in Help on the page `id`: the answer that speaks of it, or
/// the program's own page.
pub(crate) fn help_on(id: &str) -> &'static str {
    match id {
        "ai-assistants" => "connect-an-ai-assistant",
        "date-and-time" => "set-the-time",
        "default-apps" => "choose-what-opens-a-file",
        "display" => "make-text-larger",
        "drives" => "take-a-drive-out",
        "installed-apps" => "remove-an-app",
        "layouts" => "add-a-keyboard-layout",
        "notifications" => "quiet-an-app",
        "overview" | "security-check" => "check-how-safe-this-computer-is",
        "permissions" => "change-what-an-app-may-do",
        "screen-capture" => "take-a-picture-of-the-screen",
        "shared-folders" => "share-a-folder",
        "startup-apps" => "stop-an-app-starting-by-itself",
        "storage" => "free-room-on-a-disk",
        "wallpaper" => "change-the-wallpaper",
        _ => "settings(1)",
    }
}

/// The search box's name, where the keyboard goes.
const SEARCH_BOX: &str = "search";

impl Frame {
    /// The window on the page used last.
    #[must_use]
    pub fn window(store: Shared<Store>, last: Shared<Last>) -> Window<Frame> {
        Frame::window_on(store, last, None)
    }

    /// A window on `page`, or on the page used last.
    fn window_on(
        store: Shared<Store>,
        last: Shared<Last>,
        page: Option<&'static Page>,
    ) -> Window<Frame> {
        let used = || Page::named(&last.get().page).or(Page::named(FIRST));
        let page = page.or_else(used).unwrap_or(&PAGES[0]);
        let rows = PAGES.iter().flat_map(|page| (page.rows)());
        let place = Shared::new(Place::default());
        let owns = Owns::of_rows(rows, &store, &place);
        let facts = home::Facts::unread(store.get().computer());
        let frame = Frame {
            facts,
            store,
            last,
            place,
            page,
            its: None,
            back: Vec::new(),
            forward: Vec::new(),
            asked: String::new(),
            answers: None,
            lit: None,
            tree: false,
            asks: None,
            asks_restart: false,
            undoes: None,
            refused: None,
            missing: None,
            said: 0,
            owns,
        };
        Window::new(frame).size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1)
    }

    /// The elements that the pages draw themselves.
    pub(crate) fn owns_mut(&mut self) -> &mut Owns {
        &mut self.owns
    }

    /// Where the window is.
    fn spot(&self) -> Spot {
        Spot { page: self.page.id, its: self.its.clone() }
    }

    /// Shows what is at `to`, and what goes with leaving the page before.
    fn show(&mut self, to: Spot, cx: &mut Cx<Frame>) {
        self.tree = false;
        self.lit = None;
        (self.asks, self.asks_restart) = (None, false);
        self.missing = None;
        let Some(page) = Page::named(to.page) else { return };
        if page.id == home::ID {
            self.facts.now = cx.now();
            self.read_facts(cx);
        }
        if page.id != self.page.id {
            self.page = page;
            self.its = None;
            self.owns.leave();
            (self.undoes, self.refused) = (None, None);
            cx.send(&self.store, StoreCommand::Settle);
            cx.send(&self.last, Remember::WentTo(page.id));
        }
        self.its.clone_from(&to.its);
        cx.send(&self.place, Go::To(page.id, to.its));
    }

    /// Has what Home says of the computer read, off the thread that draws.
    fn read_facts(&self, cx: &mut Cx<Frame>) {
        let computer = self.store.get().computer().clone();
        let read = move || Box::new(home::Facts::read(&computer));
        cx.spawn_blocking(read, WindowCommand::Facts);
    }

    /// Goes to `to`, from which Back leads here.
    fn go(&mut self, to: Spot, cx: &mut Cx<Frame>) {
        self.asked.clear();
        let from = self.spot();
        self.show(to, cx);
        self.came(from);
    }

    /// The person was at `from`: Back leads there, if they went anywhere.
    fn came(&mut self, from: Spot) {
        if self.spot() != from {
            self.forward.clear();
            self.back.push(from);
            if self.back.len() > BACK_MOST {
                self.back.remove(0);
            }
        }
    }

    /// Takes in where the page went by itself, as the person opened an app
    /// there.
    fn follow(&mut self, cx: &mut Cx<Frame>) {
        let place = self.place.get();
        let to = place.on(self.page.id).map(|its| its.and_then(self.page.spot));
        drop(place);
        let Some(to) = to.filter(|to| *to != self.its) else { return };
        let from = self.spot();
        self.its = to;
        self.came(from);
        self.say_page(cx);
    }

    /// Goes to the row that a client leads the person to, if one does.
    fn be_led(&mut self, cx: &mut Cx<Frame>) {
        let led = self.store.get().led();
        if let Some((page, row)) = led {
            self.find(page, Some(row), cx);
            cx.send(&self.store, StoreCommand::Arrived);
        }
    }

    /// Goes to what `its` names of the page `page`: an app, a page of its
    /// settings, or a row of one, which the keyboard goes to.
    fn go_to_its(&mut self, page: &'static Page, its: String, cx: &mut Cx<Frame>) {
        self.go(Spot { page: page.id, its: (page.spot)(&its) }, cx);
        cx.send(&self.place, Go::To(page.id, Some(its)));
    }

    /// What the page is called: that of an app by the app's name.
    fn title(&self) -> Text {
        let its = self.its.as_ref();
        let its = its.and_then(|its| (self.page.steps)(&self.store.get(), its).into_iter().next());
        its.unwrap_or_else(self.page.title)
    }

    /// Has the screen reader say which page shows, after a way there that
    /// leaves the keyboard where it was.
    fn say_page(&self, cx: &mut Cx<Frame>) {
        cx.announce(self.title());
    }

    /// Goes to the row `row` of the page `id`: the keyboard goes to the
    /// row's first control, and the row is lit for a moment.
    fn find(&mut self, id: &'static str, row: Option<&'static str>, cx: &mut Cx<Frame>) {
        self.asked.clear();
        self.go(Spot::of(id), cx);
        // A row may have gone since the search found it.
        let there = |name: &&str| {
            let store = self.store.get();
            let rows = (self.page.rows)();
            rows.iter().any(|row| row.name() == Some(*name) && row.is_there(&store))
        };
        if let Some(row) = row.filter(there) {
            self.lit = Some((row, cx.now().plus(LIT)));
            cx.scroll_into_sight(RowOf(row));
            cx.focus(RowOf(row));
        } else {
            self.say_page(cx);
        }
    }

    /// Goes to `setting` of the page `id`, or to the page alone, which then says
    /// that it is not there: the desktop's search has the settings of every
    /// computer. Where the row has several boxes the keyboard goes to the one
    /// that is meant, since Space ticks it.
    fn open_at(&mut self, id: &'static str, setting: Listed, cx: &mut Cx<Frame>) {
        let there = setting.is_there(&self.store.get());
        self.find(id, there.then_some(setting.row), cx);
        if !there {
            self.missing = Some(Missing::NotHere(setting));
        } else if let Some(name) = setting.in_box {
            cx.focus(name);
        }
    }

    /// `command`, with the theme that high contrast takes the place of
    /// remembered, and given back when its box is taken off.
    fn keeping_theme(&self, command: StoreCommand) -> StoreCommand {
        let theme = Key::Windows("look.theme");
        let store = self.store.get();
        let now = store.value(theme);
        let now = now.as_str().unwrap_or_default();
        let (command, to) = match command {
            StoreCommand::Set(changes) if changes.key == theme => {
                let to = changes.value.as_str().unwrap_or_default().to_owned();
                (StoreCommand::Set(changes), to)
            }
            StoreCommand::Tick(changes, [on, off], ticked) if changes.key == theme => {
                let before =
                    if now == Kept::Theme.away() { Kept::Theme.back(store.home()) } else { off };
                let to = if ticked { on } else { before };
                (StoreCommand::Tick(changes, [on, before], ticked), to.to_owned())
            }
            other => return other,
        };
        if !store.is_fixed(theme)
            && let Err(why) = before::changed(store.home(), Kept::Theme, now, &to)
        {
            eprintln!("settings: the theme before high contrast is not kept: {why}");
        }
        command
    }

    /// Puts the page back. With `pins` also what the person made
    /// themselves.
    fn put_back(&mut self, pins: bool, cx: &mut Cx<Frame>) {
        (self.asks, self.refused) = (None, None);
        let page = self.page;
        let store = self.store.get();
        let stays = |key: Key| {
            let own = store.personal(key).filter(|_| !pins)?;
            (page.stays)(key, &store.built(key), &own, store.plugged())
        };
        let keys = page.home_keys().into_iter().map(|key| (key, stays(key)));
        let too = page.pins.iter().filter(|_| pins).map(|key| (*key, None));
        let keys = keys.chain(too).collect();
        let at = store.at().clone();
        drop(store);
        cx.send(&self.store, StoreCommand::Reset(keys));
        if let Some(elsewhere) = page.elsewhere {
            cx.spawn_blocking(move || (elsewhere.put_back)(&at, pins), WindowCommand::Elsewhere);
        }
    }

    /// Undoes what [`Frame::put_back`] did at another program.
    fn undo_elsewhere(&mut self, cx: &mut Cx<Frame>) {
        if let Some(undoes) = self.undoes.take() {
            cx.spawn_blocking(move || undoes.undo(), WindowCommand::Undone);
        }
    }

    /// What is on the window's glass.
    fn bar(&self, room: Room) -> Element<WindowCommand> {
        let (narrow, tight) = (room.width() < NARROW, room.width() < TIGHT);
        let wide = SEARCH[usize::from(narrow) + usize::from(tight)];
        let way = |forward, name, command, pages: &Vec<Spot>| {
            let nowhere = pages.is_empty().then(|| t!("no-page"));
            press(Face::Orb { forward }, name, command).dimmed(nowhere)
        };
        let tree = narrow.then(|| {
            popover_button(self.tree, WindowCommand::Tree, || {
                scroll(self.tree(TREE_HIGH)).height(Length::Fixed(TREE_HIGH))
            })
        });
        let search = search_field(&self.asked, WindowCommand::Asked)
            .placeholder(t!("search"))
            .on_submit(WindowCommand::First)
            .id(SEARCH_BOX);
        row![
            tree,
            way(false, t!("back"), WindowCommand::Back, &self.back),
            // Its keys go there too.
            (!tight).then(|| way(true, t!("forward"), WindowCommand::Forward, &self.forward)),
            self.path(tight).width(Length::Fill),
            search.width(Length::Fixed(wide)),
        ]
        .spacing(8.0)
        .align(Align::Center)
        .padding(8.0)
        .extend_glass()
    }

    /// Where the page is. In a `tight` room it has no picture before it.
    fn path(&self, tight: bool) -> Element<WindowCommand> {
        let group = (!self.page.group.is_page()).then(|| self.page.group.title());
        let steps = [Some(t!("settings")), group, Some((self.page.title)())];
        let its = self.its.as_ref().map(|its| (self.page.steps)(&self.store.get(), its));
        let its = its.into_iter().flatten().map(Some);
        let step = |step| row![Step, text(step).single_line()].spacing(8.0).align(Align::Center);
        let steps = steps.into_iter().chain(its).enumerate();
        let steps = steps.filter_map(|(at, its)| Some(step(its?).key(at)));
        let steps = layout(Trail, steps.collect::<Vec<_>>()).width(Length::Fill);
        let path = row![(!tight).then(|| decorative("preferences-system")), steps]
            .spacing(8.0)
            .align(Align::Center)
            .padding(Space::Tight)
            .min_height(ROW);
        Ground::Sunken.under(path).read_as_one()
    }

    /// The tree of the pages, in a scroll that is `height` high.
    fn tree(&self, height: f64) -> Element<WindowCommand> {
        let groups = Group::ALL.into_iter().flat_map(|group| {
            let its = PAGES.iter().filter(move |page| page.group == group);
            // From an app's page the row leads back to all of the apps.
            let row = |page: &Page| {
                let is_deeper = page.id == self.page.id && self.its.is_some();
                nav_item(group.icon(), (page.title)(), page.id).deeper(is_deeper)
            };
            let items: Vec<_> = its.map(row).collect();
            if group.is_page() || items.is_empty() {
                return items;
            }
            vec![nav_group(group.icon(), group.title(), items)]
        });
        nav_pane_within(height, &self.page.id, WindowCommand::Go, groups)
            .one_group_at_a_time()
            .on_middle_press(WindowCommand::Another)
            .accessible_name(t!("pages"))
    }

    /// The page, with what stands over and under its rows.
    fn page(&self) -> Element<WindowCommand> {
        let store = self.store.get();
        let rows = (self.page.rows)();
        let rows = rows.iter().enumerate().filter(|(_, row)| row.is_there(&store));
        let rows = rows.map(|(at, row)| self.row(row, &store).key((self.page.id, at)));
        let own = (self.page.id == home::ID)
            .then(|| home::view(&store, &self.last.get(), &self.facts, self.its.is_some()));
        let heading = title(self.title(), TextStyle::heading().size(18.0), 1);
        // While something is asked for, what it finds is in the page's place.
        let searches = !self.asked.trim().is_empty();
        let head = std::iter::once(heading.key("title"));
        // One that is an element from edge to edge has its own title.
        let whole = (self.page.whole && !searches)
            .then(|| (self.page.rows)().first().and_then(|row| row.element(&self.owns)))
            .flatten()
            .map(|whole| whole.height(Length::Fill).key(self.page.id));
        let content: Vec<Element<WindowCommand>> = if searches {
            results::view(&self.asked, &store, self.answers.as_ref())
        } else {
            head.chain(rows).chain(own.into_iter().flatten()).collect()
        };
        let page = scroll(col(content).spacing(APART).padding(AROUND)).id(self.page.id);
        // A page opens at its top, wherever the one before it was scrolled to.
        let page = page.height(Length::Fill).into_element();
        let page = page.key((self.page.id, self.its.clone(), searches));
        let page = whole.unwrap_or(page);
        let trouble = store.trouble().map(|why| {
            info_bar(InfoKind::Error, why.clone())
                .command(WindowCommand::Store(StoreCommand::Dismiss))
        });
        let put_back = !self.page.keys().is_empty() || self.page.elsewhere.is_some();
        let missing = self.missing.as_ref().and_then(|missing| missing.line(&store));
        let missing = missing.map(|line| info_bar(InfoKind::Info, line));
        // What was found is no page to put back.
        let foot = if searches { Element::empty() } else { self.foot(&store, put_back) };
        col![missing, trouble, page, foot].spacing(0.0)
    }

    fn row(&self, row: &Row, store: &Store) -> Element<WindowCommand> {
        let shown = row.shown(store, &self.owns).min_height(ROW);
        if row.begins() {
            return col![Element::empty().height(Length::Fixed(4.0)), shown].spacing(0.0);
        }
        let Some(name) = row.name() else { return shown };
        let lit = self.lit.is_some_and(|(lit, _)| lit == name);
        Ground::Lit(lit).under(shown).id(RowOf(name))
    }

    /// The line at the foot of every page.
    fn foot(&self, store: &Store, put_back: bool) -> Element<WindowCommand> {
        if !self.page.footed && !store.was_reset() && self.refused.is_none() {
            return Element::empty();
        }
        let (mut said, command, name) = if store.was_reset() {
            (t!("put-back"), WindowCommand::Store(StoreCommand::Undo), t!("undo"))
        } else {
            (t!("shows-at-once"), WindowCommand::PutBack, t!("put-page-back"))
        };
        if let Some(why) = &self.refused {
            said = t!("not-changed", why = why.clone());
        }
        // A page without settings of its own has nothing to put back.
        let link = (put_back || store.was_reset())
            .then(|| press(Face::Link, name, command).into_element().key("link"));
        let said = text(said).caption().into_element().key("said");
        let line = wrap(std::iter::once(said).chain(link));
        let side = Element::empty().width(Length::Fixed(AROUND));
        row![side, line.spacing(Space::Tight)].spacing(0.0).align(Align::Center).min_height(FOOT)
    }

    /// Asks whether the pins are put back too.
    fn question(&self, pins: bool) -> Dialog<WindowCommand> {
        let too: fn(bool) -> WindowCommand = if self.page.elsewhere.is_some() {
            WindowCommand::AppsToo
        } else {
            WindowCommand::PinsToo
        };
        task_dialog(t!("put-back-question", page = (self.page.title)()))
            .content(t!("put-back-content"))
            .verification(pins, too)
            .button(WindowCommand::PutBackSo)
            .on_cancel(WindowCommand::Keep)
    }

    /// Asks before the computer restarts for the update that waits.
    fn restart_question() -> Dialog<WindowCommand> {
        task_dialog(t!("home-restart-asks"))
            .content(t!("home-restart-says"))
            .button(WindowCommand::Restart)
            .on_cancel(WindowCommand::NoRestart)
    }

    /// Has the update that waits installed, and the computer restarted.
    fn restart(&self, cx: &mut Cx<Frame>) {
        let store = self.store.get();
        let (computer, launchers) = (store.computer().clone(), store.launchers().to_owned());
        let work = move || {
            let (terminal, elevate) = (&computer.terminal, &computer.elevate);
            computer.starter.update_and_restart(&launchers, terminal, elevate)
        };
        cx.spawn_blocking(work, WindowCommand::Restarts);
    }
}

impl Component for Frame {
    type Command = WindowCommand;

    fn view(&self) -> Element<WindowCommand> {
        // The page is no part of what is made for its room, as an element of
        // its own is a component, which only a whole view holds.
        let bar = responsive(Frame::bar).height(Length::Fixed(BAR));
        let tree = responsive(|frame: &Frame, room: Room| {
            if room.width() < TREE {
                return Element::empty();
            }
            scroll(frame.tree(room.height())).height(Length::Fill)
        });
        let body = layout(Beside, [tree, self.page()]).height(Length::Fill);
        col![bar, body]
            .spacing(0.0)
            .window_title(t!("settings"))
            .help(help_on(self.page.id))
            .dialog(
                self.asks
                    .map(|pins| self.question(pins))
                    .or_else(|| self.asks_restart.then(Frame::restart_question)),
            )
            .offer(WindowCommand::Search)
            .offer(WindowCommand::Back)
            .offer(WindowCommand::Forward)
    }

    fn command_state(&self, command: &WindowCommand) -> CommandState {
        let goes = |pages: &[Spot]| {
            if pages.is_empty() {
                return CommandState::unavailable(t!("no-page"));
            }
            CommandState::available()
        };
        match command {
            WindowCommand::Store(command) => self.store.get().command_state(command),
            WindowCommand::Stays { of_computer: true } => {
                CommandState::unavailable(t!("home-stays-of-computer"))
            }
            WindowCommand::Stays { .. } => CommandState::unavailable(t!("home-stays")),
            WindowCommand::Back => goes(&self.back),
            WindowCommand::Forward => goes(&self.forward),
            _ => CommandState::available(),
        }
    }

    fn start(&self, cx: &mut Cx<Frame>) {
        // A window that a client's call opened is to be somewhere.
        cx.run_next(WindowCommand::Changed);
        if self.page.id == home::ID {
            self.read_facts(cx);
        }
        cx.send(&self.place, Go::To(self.page.id, None));
    }

    fn subscriptions(&self) -> Subscriptions<WindowCommand> {
        subscriptions![
            self.lit.map(|(_, until)| subscription::at(until, |_| WindowCommand::Unlit)),
            subscription::changes(&self.store, WindowCommand::Changed),
            subscription::changes(&self.place, WindowCommand::Placed),
        ]
    }

    fn run(&mut self, command: WindowCommand, cx: &mut Cx<Frame>) {
        match command {
            WindowCommand::Store(command) => {
                if command == StoreCommand::Undo {
                    self.refused = None;
                    self.undo_elsewhere(cx);
                }
                let command = self.keeping_theme(command);
                cx.send(&self.store, command);
            }
            WindowCommand::Go(id) => self.go(Spot::of(id), cx),
            WindowCommand::Another(id) => {
                let (store, last) = (self.store.clone(), self.last.clone());
                cx.open_window(Frame::window_on(store, last, Page::named(id)));
            }
            WindowCommand::Find(id, row) => self.find(id, row, cx),
            WindowCommand::FindIts(its) => {
                self.asked.clear();
                if let Some(page) = Page::named(installed::ID) {
                    self.go_to_its(page, its, cx);
                    self.say_page(cx);
                }
            }
            WindowCommand::Placed => self.follow(cx),
            WindowCommand::Back => {
                if let Some(to) = self.back.pop() {
                    self.forward.push(self.spot());
                    self.show(to, cx);
                    self.say_page(cx);
                }
            }
            WindowCommand::Forward => {
                if let Some(to) = self.forward.pop() {
                    self.back.push(self.spot());
                    self.show(to, cx);
                    self.say_page(cx);
                }
            }
            WindowCommand::Search => cx.focus(SEARCH_BOX),
            WindowCommand::Changes => {
                self.go(Spot { page: home::ID, its: Some(home::ALL.to_owned()) }, cx);
                self.say_page(cx);
            }
            WindowCommand::ShowStorage => {
                self.go(Spot::of("storage"), cx);
                self.say_page(cx);
            }
            WindowCommand::AskRestart => self.asks_restart = true,
            WindowCommand::NoRestart => self.asks_restart = false,
            WindowCommand::Restart => {
                self.asks_restart = false;
                self.restart(cx);
            }
            WindowCommand::Restarts(Ok(())) => {}
            WindowCommand::Restarts(Err(why)) => {
                cx.show_note(t!("home-not-restarted", why = why));
            }
            WindowCommand::Stays { .. } => {}
            WindowCommand::TurnBack(service) => {
                let computer = self.store.get().computer().clone();
                cx.spawn_blocking(
                    move || services::put_back(&computer, service),
                    WindowCommand::Turned,
                );
            }
            WindowCommand::Turned(Ok(())) => {
                cx.announce(t!("put-back"));
                self.read_facts(cx);
            }
            WindowCommand::Turned(Err(why)) => {
                cx.show_note(t!("not-changed", why = why));
                self.read_facts(cx);
            }
            WindowCommand::Facts(mut facts) => {
                facts.now = cx.now();
                self.facts = *facts;
            }
            WindowCommand::Forget => {
                cx.send(&self.last, Remember::Forget);
            }
            WindowCommand::Asked(asked) => {
                let store = self.store.get();
                // How many show is said as it changes.
                let count =
                    |asked: &str| (!asked.trim().is_empty()).then(|| found(asked, &store).len());
                match count(&asked) {
                    now if now == count(&self.asked) => {}
                    Some(0) => cx.announce(t!("search-none")),
                    Some(count) => cx.announce(t!("search-count", count = count)),
                    None => {}
                }
                if self.answers.is_none() && !asked.trim().is_empty() {
                    // Until they are read there are none.
                    self.answers = Some(Answers::default());
                    let help = store.computer().help.clone();
                    cx.spawn_blocking(move || Answers::read(&help), WindowCommand::Answers);
                }
                drop(store);
                self.asked = asked;
            }
            WindowCommand::First => {
                let first = found(&self.asked, &self.store.get()).into_iter().next();
                if let Some(first) = first {
                    self.run(first.command(), cx);
                } else if !self.asked.trim().is_empty() {
                    cx.announce(t!("search-none"));
                }
            }
            WindowCommand::Answers(answers) => self.answers = Some(answers),
            WindowCommand::Answer(id) => cx.open_help(id),
            WindowCommand::Tree(shows) => self.tree = shows,
            WindowCommand::PutBack
                if self.page.pins.is_empty()
                    && !self.page.elsewhere.is_some_and(|its| its.asks) =>
            {
                self.put_back(false, cx);
            }
            WindowCommand::PutBack => self.asks = Some(false),
            WindowCommand::PinsToo(too) | WindowCommand::AppsToo(too) => self.asks = Some(too),
            WindowCommand::Elsewhere((undoes, refused)) => {
                self.undoes = undoes;
                if let Some(why) = &refused {
                    cx.announce(t!("not-changed", why = why.clone()));
                }
                self.refused = refused;
            }
            WindowCommand::Undone(done) => {
                if let Err(why) = done {
                    cx.announce(t!("not-changed", why = why));
                }
            }
            WindowCommand::PutBackSo => self.put_back(self.asks == Some(true), cx),
            WindowCommand::Keep => self.asks = None,
            WindowCommand::Unlit => self.lit = None,
            WindowCommand::Changed => {
                self.facts.now = cx.now();
                let put_backs = self.store.get().put_backs();
                if put_backs != self.said {
                    self.said = put_backs;
                    cx.announce(t!("put-back"));
                }
                self.be_led(cx);
            }
            WindowCommand::NoPage(name) => {
                self.go(Spot::of(FIRST), cx);
                self.missing = Some(Missing::Page(name.chars().take(NAME_MOST).collect()));
            }
            WindowCommand::Opened(id, its) => {
                let Some(page) = id.and_then(Page::named) else { return };
                let Some(its) = its else {
                    self.go(Spot::of(page.id), cx);
                    return self.say_page(cx);
                };
                let setting = listed(page).0.into_iter().find(|setting| setting.id == its);
                if let Some(setting) = setting {
                    self.open_at(page.id, setting, cx);
                } else if NAMING.contains(&page.id) || (page.spot)(&its).is_some() {
                    self.go_to_its(page, its.clone(), cx);
                    self.say_page(cx);
                    // The row of a launcher, or a desktop's picture, which the
                    // element that has it looks for in the store.
                    cx.send(&self.store, StoreCommand::Point(Some(its)));
                } else {
                    self.go(Spot::of(page.id), cx);
                    self.say_page(cx);
                    self.missing = Some(Missing::Setting(its.chars().take(NAME_MOST).collect()));
                }
            }
        }
    }
}
