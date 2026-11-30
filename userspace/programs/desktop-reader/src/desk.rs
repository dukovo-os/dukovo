// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the reader knows of the desktop, and what it says of it (ADR
//! 0883).
//!
//! The window server tells the reader of the windows, of which has the
//! keyboard, and passes on what each window's program says the window
//! holds: a tree of nodes, in updates (dukovo-accessibility(7)). The
//! window server's own menus, lists and notices are the tree of window
//! 0, and are read as a window's is.
//!
//! The reader is on one thing at a time: its place. The place follows
//! the keyboard, and the reader's own keys move it off the keyboard's
//! thing to look around ([`crate::keys`]), until a key is typed for the
//! program. What is said:
//!
//! - a window that comes to have the keyboard is named, then the thing
//!   in it that has the keyboard;
//! - a thing the keyboard comes to is said by its name, what it is and
//!   how it is (`reading::says`);
//! - what a program writes to a terminal is said by the consoles' rules
//!   (`reading::rules`), a line as it ends;
//! - what a program or the window server asks to have said.
//!
//! A window that does not have the keyboard is kept up to date and
//! says nothing. What a protected thing holds is never said or shown,
//! whether its program sent it or not.

use std::collections::BTreeMap;
use std::time::Instant;

use display::loan::reader::Screen;
use reading::tree::{Node, Role, Say, State, Tree, Update};
use reading::{Reading, Typed, says};
use window_protocols::reader::{Kind, OWN};

use crate::sheet::Sheet;
use crate::wire::Out;

/// What the desktop is called when no window has the keyboard.
const DESKTOP: &str = "Desktop";

/// What a window without a title is called.
const UNTITLED: &str = "Window";

/// A window the reader was told of.
#[derive(Debug, Default)]
struct Window {
    title: String,
    /// The name its program goes by, as `org.dukovo.terminal`.
    program: String,
    kind: Kind,
    /// What it holds, as its program has said so far.
    tree: Tree,
}

impl Window {
    /// What the window is called: its title, the last part of its
    /// program's name unless the title has it, and whose it is when it
    /// is an administrator's. The title has the name when it has its
    /// letters and numbers, however they are set apart: `Screen check`
    /// has `screen-check`.
    fn name(&self) -> String {
        let title = self.title.trim();
        let mut parts = vec![if title.is_empty() { UNTITLED } else { title }];
        let program = self.program.rsplit('.').next().unwrap_or_default().trim();
        let letters = |words: &str| -> String {
            words.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
        };
        if !letters(program).is_empty() && !letters(title).contains(&letters(program)) {
            parts.push(program);
        }
        parts.push("window");
        if self.kind == Kind::Elevated {
            parts.push("Administrator");
        }
        parts.join(", ")
    }
}

/// What is said of a thing when the keyboard is on it, kept to tell
/// what of it changed.
#[derive(Debug)]
struct Thing {
    role: Role,
    name: String,
    value: String,
    states: Vec<State>,
}

impl Thing {
    fn of(node: &Node) -> Thing {
        Thing {
            role: node.role,
            name: node.name.clone(),
            value: node.value.clone(),
            states: node.states.clone(),
        }
    }
}

/// Where the reader is: a window, 0 for the desktop's own things, and
/// a node of its tree, if the reader is on one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub window: u32,
    pub node: Option<u32>,
}

/// The desktop as the reader knows it.
#[derive(Debug)]
pub struct Desk {
    windows: BTreeMap<u32, Window>,
    /// The window server's own things: the tree of window 0.
    own: Tree,
    /// The window that has the keyboard, or 0.
    keyboard: u32,
    /// Whether the desktop is in front. While it is not, nothing is
    /// said.
    front: bool,
    pub(crate) place: Place,
    /// The rules that read the place's page.
    pub(crate) reading: Reading,
    /// Whether the keyboard came to another window, or the desktop to
    /// the front, and the place is to be named when the window server
    /// has said everything that came with it.
    arrived: bool,
    /// Whether the person wants a mark around what is read.
    pub(crate) marks: bool,
    /// What the braille display and the mark were last given.
    shown: Option<Screen>,
    marked: Option<(u32, [i32; 4])>,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk {
            windows: BTreeMap::new(),
            own: Tree::default(),
            keyboard: OWN,
            front: false,
            place: Place::default(),
            reading: Reading::default(),
            arrived: false,
            marks: true,
            shown: None,
            marked: None,
        }
    }
}

impl Desk {
    /// The tree of `window`, if the reader was told of the window.
    pub(crate) fn tree(&self, window: u32) -> Option<&Tree> {
        if window == OWN { Some(&self.own) } else { self.windows.get(&window).map(|w| &w.tree) }
    }

    /// Where the keyboard is: on a thing of the window server's own
    /// while one has the keys, and otherwise on the thing that has it
    /// in the window that has it.
    pub(crate) fn keyboard_place(&self) -> Place {
        if let Some(focus) = self.own.focus() {
            return Place { window: OWN, node: Some(focus.id) };
        }
        let focus = self.tree(self.keyboard).and_then(Tree::focus);
        Place { window: self.keyboard, node: focus.map(|node| node.id) }
    }

    /// What the window of the place is called.
    pub(crate) fn window_name(&self, window: u32) -> String {
        self.windows.get(&window).map_or_else(|| DESKTOP.to_owned(), Window::name)
    }

    /// The page of the place.
    pub(crate) fn sheet(&self) -> Sheet {
        match (self.tree(self.place.window), self.place.node) {
            (Some(tree), Some(node)) if tree.node(node).is_some() => Sheet::of(tree, node),
            _ => Sheet::row(&self.window_name(self.place.window)),
        }
    }

    /// Puts the reader on `place`, and has the rules start over on its
    /// page.
    pub(crate) fn go(&mut self, place: Place) {
        self.place = place;
        self.reading.start(&self.sheet());
    }

    /// Says the thing the reader is on: by what it is, and for a
    /// program's own text by the line its cursor is on too. `now` says
    /// it over what is being said.
    pub(crate) fn say_place(&self, now: bool, out: &mut impl Out) {
        let Place { window, node } = self.place;
        let said = self.tree(window).zip(node).map(|(tree, node)| says::of(tree, node));
        let Some(said) = said.filter(|said| !said.is_empty()) else { return };
        if now {
            out.now(&said);
        } else {
            out.say(&said);
        }
        let sheet = self.sheet();
        if sheet.is_text() {
            Reading::cursor_line(&sheet, out);
        }
    }

    /// A window is there, or has another title.
    pub fn window(&mut self, id: u32, title: String, program: String, kind: Kind) {
        let window = self.windows.entry(id).or_default();
        (window.title, window.program, window.kind) = (title, program, kind);
    }

    /// The window `id` is gone.
    pub fn gone(&mut self, id: u32) {
        self.windows.remove(&id);
        // The keyboard is another window's then, or none's: whichever
        // the window server says next is named.
        if self.keyboard == id {
            (self.keyboard, self.arrived) = (OWN, true);
        }
        if self.place.window == id {
            self.go(Place::default());
        }
    }

    /// The window `id` has the keyboard, or with 0 none has.
    pub fn keyboard(&mut self, id: u32) {
        self.arrived |= self.keyboard != id;
        self.keyboard = id;
    }

    /// The desktop came to the front, or left it.
    pub fn front(&mut self, front: bool) {
        self.arrived |= front && !self.front;
        self.front = front;
        if !front {
            self.reading.forget();
        }
    }

    /// An update of the tree of `window` came, in `bytes`, with the
    /// serial `serial`, at `now`.
    pub fn tree_update(
        &mut self,
        window: u32,
        serial: u32,
        bytes: &[u8],
        now: Instant,
        out: &mut impl Out,
    ) {
        // Read or not, the window server counts it as waiting no more.
        out.read(window, serial);
        let Some(update) = Update::read(bytes) else { return };
        let was = self.keyboard_place();
        let before = self.keyboard_thing().map(Thing::of);
        let tree = match self.windows.get_mut(&window) {
            Some(window) => &mut window.tree,
            None if window == OWN => &mut self.own,
            // Of a window the reader was never told of, or that is gone.
            None => return,
        };
        let changed = tree.apply(update);
        let has = self.keyboard_place();
        // A window without the keyboard is kept up to date and says
        // nothing, and so does every window while a console shows.
        if !self.front || (window != OWN && window != has.window) {
            return;
        }
        let mut say = changed.say;
        // A window that just came to have the keyboard is named first,
        // with the thing that has the keyboard after it
        // ([`Desk::settle`]).
        let named_later = self.arrived;
        if has != was && !named_later {
            self.go(has);
            // A key that moved the keyboard in a program stopped the
            // speech; a key of the window server's own did not.
            self.say_place(window == OWN, out);
        } else if changed.focus
            && !named_later
            && let Some(before) = before
        {
            self.say_changed(&before, out);
        }
        // What the program wrote to the text the reader is on.
        let sheet = self.sheet();
        if window == self.place.window && sheet.is_text() {
            let wrote = changed.wrote.into_iter().find(|(node, _)| Some(*node) == self.place.node);
            let wrote = wrote.map_or_default(|(_, wrote)| wrote);
            // A program that names what has its focus is heard by the
            // name, and what it drew with it is not read (ADR 0325).
            let named = if reading::Page::names_itself(&sheet) { say.pop() } else { None };
            if !wrote.is_empty() || named.is_some() {
                let named = named.as_ref().map(|say| say.text.as_str());
                self.reading.written(&wrote, named, &sheet, now, out);
            }
        }
        for Say { text, now } in say {
            if now {
                out.now(&text);
            } else {
                out.say(&text);
            }
        }
    }

    /// The thing that has the keyboard.
    fn keyboard_thing(&self) -> Option<&Node> {
        let Place { window, node } = self.keyboard_place();
        self.tree(window)?.node(node?)
    }

    /// Says what changed of the thing that has the keyboard, which was
    /// `before`, after what is being said: all of it when it is another
    /// kind of thing or in another state, as a check box that was
    /// checked, and what it holds when only that changed, as a slider
    /// that moved. Of a thing that is typed into, what it holds is not
    /// said as it changes: the person typed it.
    fn say_changed(&self, before: &Thing, out: &mut impl Out) {
        let Place { window, node } = self.keyboard_place();
        let Some((tree, node)) = self.tree(window).zip(node) else { return };
        let Some(now) = tree.node(node) else { return };
        let typed_into = matches!(now.role, Role::Field | Role::Text | Role::Terminal);
        let renamed = now.name != before.name && !typed_into;
        if now.role != before.role || now.states != before.states || renamed {
            out.say(&says::of(tree, node));
        } else if now.value != before.value && !typed_into && !now.is(State::Protected) {
            out.say(now.value.trim());
        }
    }

    /// A key went to the program that has the keyboard, at `now`: what
    /// was being said stops, and the reader is where the keyboard is.
    pub fn typed(&mut self, typed: Typed, now: Instant, out: &mut impl Out) {
        let has = self.keyboard_place();
        if self.place != has && typed != Typed::Stop {
            self.go(has);
        }
        // In a program's own text, what the key moved the cursor onto
        // is said if the program writes nothing in answer.
        if self.sheet().is_text() {
            self.reading.typed(typed, now, out);
        } else {
            out.stop();
        }
    }

    /// When [`Desk::settle`] is next to be called though nothing came.
    pub fn due(&self) -> Option<Instant> {
        self.reading.settle_at()
    }

    /// Does what follows from everything the window server said so
    /// far, at `now`: names the window the keyboard came to, says what
    /// a page that has been quiet still holds unsaid, and gives the
    /// braille display and the mark what the reader is on now.
    pub fn settle(&mut self, now: Instant, out: &mut impl Out) {
        if !self.front {
            return;
        }
        if std::mem::take(&mut self.arrived) {
            let has = self.keyboard_place();
            self.go(has);
            if has.window == OWN {
                // A thing of the window server's own says what it is;
                // with none, no window has the keyboard.
                if has.node.is_none() {
                    out.now(DESKTOP);
                }
                self.say_place(true, out);
            } else {
                out.now(&self.window_name(has.window));
                self.say_place(false, out);
            }
        }
        let sheet = self.sheet();
        if self.reading.settle_at().is_some_and(|at| at <= now) {
            self.reading.written("", None, &sheet, now, out);
        }
        let screen = sheet.screen();
        if self.shown.as_ref() != Some(&screen) {
            out.show(&screen);
            self.shown = Some(screen);
        }
        let Place { window, node } = self.place;
        let at = self.tree(window).zip(node).and_then(|(tree, node)| tree.node(node)?.at);
        let marked = at.filter(|_| self.marks).map(|at| (window, at));
        if self.marked != marked {
            out.mark(window, marked.map(|(_, at)| at));
            self.marked = marked;
        }
    }

    /// What is said of each notice that shows, the newest first.
    pub(crate) fn notices(&self) -> Vec<String> {
        let shown = self.own.order().into_iter().filter_map(|id| self.own.node(id));
        shown.filter(|node| node.role == Role::Alert).map(|node| node.name.clone()).collect()
    }
}
