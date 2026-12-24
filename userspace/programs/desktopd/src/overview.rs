// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The overview of the desktops (desktopd(8)): the windows of the desktop
//! that shows side by side as Spread places them, and every desktop of the
//! screen in a row below ([`row`](mod@row)). This model says where each thing
//! lies, what the pointer and the keys do to it, and what the window server
//! is asked; `panels/overview.rs` draws it.
//!
//! Windows lie where the person sees them, and the row is laid out from the
//! left whatever the language, so a pointer's place is told twice
//! ([`At`]).

mod pointer;
pub mod row;

use std::time::Duration;

use dukui::layout::{Point, Rect, Size};
use dukui::prelude::DateTime;
use dukui::shell::{SceneKind, SceneStep, SceneTarget, SceneTold, Screen, ShellRequest, WHOLE};
use settings_file::desktop::{DESKTOP_NAME_MOST, DESKTOPS_MOST};
use window_protocols::shell::ScreenId;

pub use self::pointer::{At, Button, Thing, cross, shut};
use self::row::Row;
use crate::menus::RowAct;
use crate::spread::arranged_places;
use crate::spread::places::{Direction, next};
use crate::views::{Entry, present};

/// The most windows it shows, the last used, as Spread does.
const SHOWN_MOST: usize = 64;

/// How much of the picture behind the windows shows, of [`WHOLE`].
const GROUND: u32 = 350;

/// How long the windows take to move.
const MOVE_MS: u32 = 200;

/// The room around the windows.
const EDGE: f64 = 24.0;

/// A desktop of the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    /// The number that stays its own wherever it goes.
    pub number: u32,
    /// What the person calls it; empty for a desktop without a name.
    pub name: String,
    /// How many windows are on it.
    pub windows: usize,
}

/// What the overview shows, as the desk reads it from the window server.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    /// The windows of the desktop that shows that are not minimized.
    pub windows: Vec<Entry>,
    /// The screen's desktops in their order.
    pub desktops: Vec<Desktop>,
    /// The place of the one that shows.
    pub shown: usize,
}

/// What the keys act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// A window.
    Window(u64),
    /// The desktop at this place.
    Desktop(usize),
    /// The plate that makes one more.
    New,
}

/// A name that is being typed. The field is empty at first, as it cannot
/// have the old name selected to be typed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Naming {
    /// The number of the desktop.
    pub number: u32,
    /// What the field holds.
    pub text: String,
    /// Whether the person typed: Enter on an untouched field keeps the name.
    typed: bool,
}

/// What the person does in the overview.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A button went down.
    Down(At, Button),
    /// The pointer moved.
    Move(At),
    /// The last button lifted.
    Up(At),
    /// The system took the contact back, or the pointer left.
    Canceled,
    /// The screen reader presses a thing.
    Press(Thing),
    /// An arrow.
    Arrow(Direction),
    /// Enter.
    Enter,
    /// Delete.
    Delete,
    /// F2.
    Rename,
    /// Page Up and Page Down, and a step of the wheel: to the desktop before
    /// or after.
    Step(i32),
    /// Escape.
    Escape,
    /// Super+Tab again.
    Leave,
    /// The name's field holds this.
    Typed(String),
    /// Enter in the name's field.
    Named,
    /// A line of a desktop's menu.
    Do(RowAct),
}

/// The overview of one screen while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Overview {
    screen: ScreenId,
    /// The screen's size in points.
    size: Size,
    /// The person's text size, as a factor.
    text: f64,
    /// The height of the taskbar, in points.
    bar: f64,
    contents: Contents,
    /// Where each window goes, in lengths.
    places: Vec<Rect>,
    row: Row,
    choice: Choice,
    naming: Option<Naming>,
    /// The name that was entered, for the desk to keep.
    named: Option<(u32, String)>,
    pointer: pointer::Pointer,
    arrived: bool,
    /// Its windows are on their way back.
    closing: bool,
    over: bool,
}

impl Overview {
    /// The overview of `screen` with `contents`, at the person's text size
    /// `text` as a factor, over a taskbar `bar` points high.
    #[must_use]
    pub fn open(screen: &Screen, contents: Contents, (text, bar): (f64, f64)) -> Overview {
        let mut overview = Overview {
            screen: screen.id,
            size: Size::new(f64::from(screen.size.width), f64::from(screen.size.height)),
            text,
            bar,
            contents: Contents::default(),
            places: Vec::new(),
            row: Row::default(),
            choice: Choice::Desktop(0),
            naming: None,
            named: None,
            pointer: pointer::Pointer::default(),
            arrived: false,
            closing: false,
            over: false,
        };
        overview.contents = bounded(contents);
        overview.choice = overview.first_choice();
        overview.lay();
        overview
    }

    /// Its screen.
    #[must_use]
    pub fn screen(&self) -> ScreenId {
        self.screen
    }

    /// The size of its panel, in lengths: the screen less the taskbar.
    #[must_use]
    pub fn room(&self) -> Size {
        Size::new(self.size.width / self.text, (self.size.height - self.bar) / self.text)
    }

    /// What it shows.
    #[must_use]
    pub fn contents(&self) -> &Contents {
        &self.contents
    }

    /// The windows, each with its place in the panel.
    pub fn windows(&self) -> impl Iterator<Item = (&Entry, Rect)> {
        self.contents.windows.iter().zip(self.places.iter().copied())
    }

    /// Where the window `id` lies, whose place is `place`: a dragged one
    /// follows the pointer at half its size.
    #[must_use]
    pub fn lies(&self, id: u64, place: Rect) -> Rect {
        match self.pointer.dragged_window() {
            Some((dragged, at)) if dragged == id => {
                let half = Size::new(place.width() / 2.0, place.height() / 2.0);
                let corner = Point::new(at.x - half.width / 2.0, at.y - half.height / 2.0);
                Rect::new(corner, half)
            }
            _ => place,
        }
    }

    /// The row of desktops.
    #[must_use]
    pub fn row(&self) -> &Row {
        &self.row
    }

    /// How many tiles the row has: the desktops, and the plate while there
    /// can be one more.
    #[must_use]
    pub fn tiles(&self) -> usize {
        let desktops = self.contents.desktops.len();
        desktops + usize::from(desktops < DESKTOPS_MOST)
    }

    /// What the keys act on.
    #[must_use]
    pub fn choice(&self) -> Choice {
        self.choice
    }

    /// The name that is being typed, and the place of its desktop.
    #[must_use]
    pub fn naming(&self) -> Option<(usize, &Naming)> {
        let naming = self.naming.as_ref()?;
        self.place_of(naming.number).map(|at| (at, naming))
    }

    /// Whether the windows are where they were told to go.
    #[must_use]
    pub fn arrived(&self) -> bool {
        self.arrived
    }

    /// Whether it is on its way out, with its panel empty.
    #[must_use]
    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Whether it is done.
    #[must_use]
    pub fn over(&self) -> bool {
        self.over
    }

    /// The name that the person entered since this was last asked, with the
    /// number of its desktop.
    pub fn take_named(&mut self) -> Option<(u32, String)> {
        self.named.take()
    }

    fn place_of(&self, number: u32) -> Option<usize> {
        self.contents.desktops.iter().position(|desktop| desktop.number == number)
    }

    /// The present window, or the present desktop where there is none.
    fn first_choice(&self) -> Choice {
        let window = present(&self.contents.windows).map(|at| self.contents.windows[at].id);
        window.map_or(Choice::Desktop(self.contents.shown), Choice::Window)
    }

    /// Works out the places of the windows and of the row anew.
    fn lay(&mut self) {
        self.lay_row();
        let room = self.room();
        let across = room.width - 2.0 * EDGE;
        let room =
            Rect::new(Point::new(EDGE, EDGE), Size::new(across, self.row.top() - 2.0 * EDGE));
        self.places = arranged_places(room, &self.contents.windows, self.text);
    }

    /// Lays the row out, scrolled so that the choice shows, or the present
    /// desktop while a window is chosen.
    fn lay_row(&mut self) {
        let focus = match self.choice {
            Choice::Desktop(at) => at,
            Choice::New => self.contents.desktops.len(),
            Choice::Window(_) => self.contents.shown,
        };
        let ratio = self.size.width / self.size.height.max(1.0);
        self.row = Row::new(self.room(), ratio, self.tiles(), (self.row.first, focus));
    }

    fn choose(&mut self, choice: Choice) {
        self.choice = choice;
        self.lay_row();
    }

    /// The step that moves the windows to where they lie.
    fn step(&self) -> SceneStep {
        let dragged = self.pointer.dragged_window();
        let targets = self.windows().map(|(entry, place)| {
            let place = self.lies(entry.id, place);
            let points = |length: f64| (length * self.text).round();
            SceneTarget {
                window: entry.id,
                place: (
                    points(place.left()) as i32,
                    points(place.top()) as i32,
                    points(place.width()) as u32,
                    points(place.height()) as u32,
                ),
                strength: WHOLE,
            }
        });
        SceneStep {
            targets: targets.collect(),
            front: dragged.map(|(id, _)| id),
            ground: GROUND,
            duration_ms: if dragged.is_some() { 0 } else { MOVE_MS },
        }
    }

    /// Begins the scene, or moves it on.
    #[must_use]
    pub fn commit(&self) -> Vec<ShellRequest> {
        vec![ShellRequest::Scene(self.screen, SceneKind::Overview, self.step())]
    }

    /// Takes the windows back.
    fn leave(&mut self) -> Vec<ShellRequest> {
        self.closing = true;
        self.naming = None;
        vec![ShellRequest::LeaveScene(self.screen, MOVE_MS)]
    }

    /// The scene ends at once, as something else opens over the windows.
    #[must_use]
    pub fn end(&self) -> Vec<ShellRequest> {
        vec![ShellRequest::EndScene(self.screen)]
    }

    /// Goes to the desktop at `at` and closes.
    fn go(&mut self, at: usize) -> Vec<ShellRequest> {
        if at == self.contents.shown {
            return self.leave();
        }
        // The window server has its own motion between desktops, which the
        // scene would hide: it knows the windows of this one only.
        self.over = true;
        let mut requests = self.end();
        requests.push(ShellRequest::ShowDesktop(self.screen, place(at)));
        requests
    }

    fn add(&self) -> Vec<ShellRequest> {
        let room = self.contents.desktops.len() < DESKTOPS_MOST;
        room.then_some(ShellRequest::AddDesktop(self.screen)).into_iter().collect()
    }

    fn close_desktop(&mut self, at: usize) -> Vec<ShellRequest> {
        if self.contents.desktops.len() < 2 || at >= self.contents.desktops.len() {
            return Vec::new();
        }
        vec![ShellRequest::CloseDesktop(self.screen, place(at))]
    }

    fn move_desktop(&mut self, from: usize, to: usize) -> Vec<ShellRequest> {
        let count = self.contents.desktops.len();
        if from == to || from >= count || to >= count {
            return Vec::new();
        }
        if self.choice == Choice::Desktop(from) {
            self.choose(Choice::Desktop(to));
        }
        vec![ShellRequest::MoveDesktop(self.screen, place(from), place(to))]
    }

    /// Asks the window `id` to close, and chooses the next.
    fn close_window(&mut self, id: u64) -> Vec<ShellRequest> {
        let windows = &self.contents.windows;
        if let Some(at) = windows.iter().position(|entry| entry.id == id)
            && self.choice == Choice::Window(id)
            && windows.len() > 1
        {
            self.choice = Choice::Window(windows[(at + 1) % windows.len()].id);
        }
        vec![ShellRequest::Close(id)]
    }

    /// Types the name of the desktop at `at`.
    pub fn name(&mut self, at: usize) {
        let Some(desktop) = self.contents.desktops.get(at) else { return };
        self.naming = Some(Naming { number: desktop.number, text: String::new(), typed: false });
        self.choose(Choice::Desktop(at));
    }

    fn typed(&mut self, text: &str) {
        if let Some(naming) = &mut self.naming {
            naming.typed = true;
            naming.text = text.chars().filter(|c| !c.is_control()).collect();
            let most = naming.text.floor_char_boundary(DESKTOP_NAME_MOST);
            naming.text.truncate(most);
        }
    }

    /// Takes in what the person did at `now`, and says what the window
    /// server is asked.
    pub fn input(&mut self, input: Input, now: DateTime) -> Vec<ShellRequest> {
        if self.closing || self.over {
            return Vec::new();
        }
        match input {
            Input::Down(at, button) => self.down(at, button),
            Input::Move(at) => self.moved(at),
            Input::Up(at) => self.up(at, now),
            Input::Canceled => self.canceled(),
            Input::Press(thing) => self.press(thing, Button::Primary, now),
            Input::Arrow(direction) => {
                self.arrow(direction);
                Vec::new()
            }
            Input::Enter => self.enter(),
            Input::Delete => self.delete(),
            Input::Rename => {
                let at = match self.choice {
                    Choice::Desktop(at) => at,
                    Choice::Window(_) | Choice::New => self.contents.shown,
                };
                self.name(at);
                Vec::new()
            }
            Input::Step(by) => self.go_along(by),
            Input::Escape if self.naming.is_some() => {
                self.naming = None;
                Vec::new()
            }
            Input::Escape | Input::Leave => self.leave(),
            Input::Typed(text) => {
                self.typed(&text);
                Vec::new()
            }
            Input::Named => {
                let typed = self.naming.take().filter(|naming| naming.typed);
                self.named = typed.map(|naming| (naming.number, naming.text));
                Vec::new()
            }
            Input::Do(act) => self.act(act),
        }
    }

    fn act(&mut self, act: RowAct) -> Vec<ShellRequest> {
        match act {
            RowAct::Go(at) | RowAct::Show(at) => self.go(at as usize),
            RowAct::Name(at) | RowAct::NameShown(at) => {
                self.name(at as usize);
                Vec::new()
            }
            RowAct::Move(from, to) => self.move_desktop(from as usize, to as usize),
            RowAct::Close(at) | RowAct::CloseShown(at) => self.close_desktop(at as usize),
            RowAct::New => self.add(),
            RowAct::EveryDesktop => Vec::new(),
        }
    }

    /// Goes `by` desktops along the row, without closing.
    fn go_along(&mut self, by: i32) -> Vec<ShellRequest> {
        let last = self.contents.desktops.len().saturating_sub(1);
        let shown = self.contents.shown;
        let to = shown.saturating_add_signed(by as isize).min(last);
        if to == shown {
            return Vec::new();
        }
        if self.choice == Choice::Desktop(shown) {
            self.choose(Choice::Desktop(to));
        }
        vec![ShellRequest::ShowDesktop(self.screen, place(to))]
    }

    /// An arrow: among the windows, down from the lowest to the row, along
    /// the row and up again.
    fn arrow(&mut self, direction: Direction) {
        let desktops = self.contents.desktops.len();
        let tile = match self.choice {
            Choice::Window(id) => {
                let from = self.windows().position(|(entry, _)| entry.id == id);
                match from.and_then(|from| next(&self.places, from, direction)) {
                    Some(at) => self.choose(Choice::Window(self.contents.windows[at].id)),
                    None if direction == Direction::Down => {
                        self.choose(Choice::Desktop(self.contents.shown));
                    }
                    None => {}
                }
                return;
            }
            Choice::Desktop(at) => at,
            Choice::New => desktops,
        };
        let to = match direction {
            Direction::Left => tile.saturating_sub(1),
            Direction::Right => (tile + 1).min(self.tiles() - 1),
            Direction::Up => {
                if let Choice::Window(id) = self.first_choice() {
                    self.choose(Choice::Window(id));
                }
                return;
            }
            Direction::Down => return,
        };
        self.choose(if to < desktops { Choice::Desktop(to) } else { Choice::New });
    }

    /// Does what a press on the choice does.
    fn enter(&mut self) -> Vec<ShellRequest> {
        match self.choice {
            Choice::Window(id) => self.show(id),
            Choice::Desktop(at) => self.go(at),
            Choice::New => self.add(),
        }
    }

    fn show(&mut self, id: u64) -> Vec<ShellRequest> {
        let mut requests = vec![ShellRequest::Activate(id)];
        requests.extend(self.leave());
        requests
    }

    fn delete(&mut self) -> Vec<ShellRequest> {
        match self.choice {
            Choice::Window(id) => self.close_window(id),
            Choice::Desktop(at) => self.close_desktop(at),
            Choice::New => Vec::new(),
        }
    }

    /// The screen is now `screen`: one of another size has everything laid
    /// out again.
    pub fn resize(&mut self, screen: &Screen) -> Vec<ShellRequest> {
        let size = Size::new(f64::from(screen.size.width), f64::from(screen.size.height));
        if size == self.size {
            return Vec::new();
        }
        self.size = size;
        self.lay();
        if self.closing { Vec::new() } else { self.commit() }
    }

    /// The window server told of the screen's scene.
    pub fn told(&mut self, told: SceneTold) {
        match told {
            SceneTold::Arrived => self.arrived = !self.closing,
            // One that was asked for by the view before this one says nothing
            // of this.
            SceneTold::Left if !self.closing => {}
            SceneTold::Left | SceneTold::Closed => self.over = true,
        }
    }

    /// The screen shows `contents`.
    pub fn refresh(&mut self, contents: Contents) -> Vec<ShellRequest> {
        let contents = bounded(contents);
        if self.closing || contents == self.contents {
            return Vec::new();
        }
        // The choice stays with its desktop where that moved.
        let chosen = match self.choice {
            Choice::Desktop(at) => self.contents.desktops.get(at).map(|d| d.number),
            Choice::Window(_) | Choice::New => None,
        };
        let other_desktop = contents.shown != self.contents.shown;
        let moved = shapes(&contents.windows) != shapes(&self.contents.windows);
        self.contents = contents;
        self.choice = match self.choice {
            Choice::Desktop(at) => {
                let last = self.contents.desktops.len().saturating_sub(1);
                let now = chosen.and_then(|number| self.place_of(number));
                Choice::Desktop(now.unwrap_or(at.min(last)))
            }
            Choice::Window(id)
                if !other_desktop && self.contents.windows.iter().any(|e| e.id == id) =>
            {
                Choice::Window(id)
            }
            Choice::Window(_) => self.first_choice(),
            Choice::New => Choice::New,
        };
        if self.naming.as_ref().is_some_and(|naming| self.place_of(naming.number).is_none()) {
            self.naming = None;
        }
        self.pointer.keep(&self.contents);
        self.lay();
        if moved { self.commit() } else { Vec::new() }
    }
}

/// A place of the row as the window server takes it.
fn place(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

/// What of the windows moves a place.
fn shapes(windows: &[Entry]) -> Vec<(u64, Rect)> {
    windows.iter().map(|entry| (entry.id, entry.place)).collect()
}

/// `contents` with no more windows and desktops than are shown.
fn bounded(mut contents: Contents) -> Contents {
    contents.windows.truncate(SHOWN_MOST);
    contents.desktops.truncate(DESKTOPS_MOST);
    contents.shown = contents.shown.min(contents.desktops.len().saturating_sub(1));
    contents
}

/// How long after a press on a name a second one on it types the name.
pub const DOUBLE_PRESS: Duration = Duration::from_millis(400);

#[cfg(test)]
mod tests;
