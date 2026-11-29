// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does in a window: on the row of tabs, on the text,
//! and on the bar that shows how far back the view is.
//!
//! A program that asked for the mouse gets it, as xterm reports it
//! ([`crate::mouse`]), and Shift gives it back to the terminal. What
//! the window cannot do alone, it wishes ([`Wish`]): a new tab needs a
//! shell started, and the clipboard is the terminal's, not a window's.

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::TermMode;

use super::Window;
use crate::desktop::Pointing;
use crate::keys::Mods;
use crate::mouse::{self, Button, Did};
use crate::paint;
use crate::select::{self, Clicks, Spot};
use crate::strip::{Laid, Part};

/// The buttons, as the input layer numbers them (radix-input(2)'s
/// `BTN_LEFT`, `BTN_RIGHT` and `BTN_MIDDLE`).
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

/// How far a tab is moved with the button held before it is carried,
/// in window units: less is a click that slipped.
const CARRY_AFTER: i32 = 8;

/// How many lines a notch of the wheel scrolls.
const WHEEL_LINES: i32 = 3;

/// What a window wishes of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// A new tab.
    NewTab,
    /// The tab at this place closed.
    Close(usize),
    /// What is selected copied.
    Copy,
    /// The clipboard pasted.
    Paste,
    /// The window moved with the pointer, as its title bar moves it;
    /// the button that went down had this serial.
    Move(u32),
}

/// What the pointer holds since a button went down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Held {
    /// Nothing.
    #[default]
    Nothing,
    /// The tab at the place `tab`, taken at `from` of the row, `grip`
    /// from the tab's left end; `carried` once it moved.
    Tab { tab: usize, from: i32, grip: i32, carried: bool },
    /// The close button of the tab at this place.
    Close(usize),
    /// The button for a new tab.
    New,
    /// The thumb of the scroll bar, this many pixels beneath its top.
    Thumb(i32),
    /// The text: it is being selected.
    Select,
    /// The buttons the program in the tab was told went down.
    Program,
}

/// The pointer in a window.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pointer {
    /// Where it is, in window units.
    at: (f64, f64),
    /// The part of the row of tabs it is on.
    on: Option<Part>,
    held: Held,
    clicks: Clicks,
    /// The buttons a program was told are down: left, middle, right.
    told: [bool; 3],
    /// The cell a program was last told the pointer is on.
    cell: Option<(usize, usize)>,
    /// What the wheel turned that is not a notch yet, in 120ths, and
    /// what a touchpad slid that is not a line yet, in pixels.
    turned: i32,
    slid: f64,
    /// How many lines a turn of the clock scrolls while text is being
    /// selected beyond the screen's edge: back, or with a minus on.
    pull: i32,
}

impl Pointer {
    /// The part of the row of tabs the pointer is on.
    pub(super) fn on(&self) -> Option<Part> {
        self.on
    }

    /// Whether a tab is being carried.
    pub(super) fn carries(&self) -> bool {
        matches!(self.held, Held::Tab { carried: true, .. })
    }

    /// The tab that is being carried and where its left end is in the
    /// row `laid`: with the pointer, within the tabs that show.
    pub(super) fn carried(&self, laid: &Laid) -> Option<(usize, i32)> {
        let Held::Tab { tab, grip, carried: true, .. } = self.held else { return None };
        let width = laid.tab(tab)?.span.w;
        let (first, last) = (laid.tabs.first()?.span.x, laid.tabs.last()?.span.end());
        Some((tab, (self.x() - grip).clamp(first, (last - width).max(first))))
    }

    /// Lets go of what is held: the tabs it names are no more.
    pub(super) fn let_go(&mut self) {
        self.held = Held::Nothing;
        self.on = None;
        self.pull = 0;
    }

    /// Where the pointer is across, in whole window units.
    fn x(&self) -> i32 {
        self.at.0.floor() as i32
    }
}

/// The button of the number `button`, if it is one of the three.
fn button_of(button: u32) -> Option<Button> {
    match button {
        BTN_LEFT => Some(Button::Left),
        BTN_MIDDLE => Some(Button::Middle),
        BTN_RIGHT => Some(Button::Right),
        _ => None,
    }
}

/// What of a window the pointer is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    /// The rows of the tabs, and the part of the row there, if any.
    Row(Option<Part>),
    /// The bar that shows how far back the view is.
    Bar,
    /// The text.
    Text,
}

impl Window {
    /// What the pointer is on.
    fn zone(&self) -> Zone {
        let (x, y) = (self.pointer.x(), self.pointer.at.1.floor() as i32);
        if y < self.row.height {
            let in_tabs = y >= paint::TAB_TOP;
            return Zone::Row(self.laid.part_at(x - self.row.x).filter(|_| in_tabs));
        }
        let kept = self.tabs[self.front].screen().grid().history_size();
        if kept > 0 && x >= self.size.0 - paint::SCROLL { Zone::Bar } else { Zone::Text }
    }

    /// What the pointer shows where it is: the beam over text that a
    /// drag would select, and while one does, and the arrow elsewhere.
    pub fn pointing(&self, mods: Mods) -> Pointing {
        let selects = match self.pointer.held {
            Held::Select => true,
            Held::Nothing => self.zone() == Zone::Text && !self.program_has_mouse(mods),
            _ => false,
        };
        if selects { Pointing::Beam } else { Pointing::Arrow }
    }

    /// The pixel of the picture the pointer is on.
    fn pixel(&self) -> (i32, i32) {
        let pixels = |units: f64| (units * f64::from(self.scale.0) / 120.0).floor() as i32;
        (pixels(self.pointer.at.0), pixels(self.pointer.at.1))
    }

    /// The spot of the screen the pointer is on, or nearest to.
    fn spot(&self) -> Spot {
        let screen = self.tabs[self.front].screen();
        select::spot(&self.grid, (screen.columns(), screen.screen_lines()), self.pixel())
    }

    /// Whether the program in the tab in front gets the mouse: it
    /// asked for it, and Shift is not held.
    fn program_has_mouse(&self, mods: Mods) -> bool {
        !mods.shift && self.tabs[self.front].mode().intersects(TermMode::MOUSE_MODE)
    }

    /// Tells the program in the tab in front what the mouse did, if it
    /// asked to be told of that.
    fn tell(&mut self, did: Did, mods: Mods) {
        let cell = self.spot().cell();
        self.pointer.cell = Some(cell);
        let tab = &mut self.tabs[self.front];
        if let Some(report) = mouse::report(tab.mode(), did, cell, mods) {
            let _ = tab.write(&report);
        }
    }

    /// The pointer came onto the window at `at`, in window units.
    pub fn entered(&mut self, at: (f64, f64), mods: Mods) {
        self.moved(at, mods);
    }

    /// The pointer left the window.
    pub fn left(&mut self) {
        if self.pointer.on.take().is_some() {
            self.stale.row = true;
        }
        self.pointer.cell = None;
    }

    /// The pointer moved to `at`, in window units.
    pub fn moved(&mut self, at: (f64, f64), mods: Mods) {
        self.pointer.at = at;
        match self.pointer.held {
            Held::Tab { .. } => self.carry(),
            Held::Thumb(grip) => self.drag_thumb(grip),
            Held::Select => self.select_to(),
            Held::Program => self.tell_moved(mods),
            Held::Close(_) | Held::New | Held::Nothing => {
                let zone = self.zone();
                let on = if let Zone::Row(part) = zone { part } else { None };
                if on != self.pointer.on {
                    self.pointer.on = on;
                    self.stale.row = true;
                }
                if zone == Zone::Text && self.program_has_mouse(mods) {
                    self.tell_moved(mods);
                }
            }
        }
    }

    /// Tells the program that the pointer is on another cell, if it is.
    fn tell_moved(&mut self, mods: Mods) {
        if self.pointer.cell == Some(self.spot().cell()) {
            return;
        }
        let buttons = [Button::Left, Button::Middle, Button::Right];
        let down = buttons.into_iter().zip(self.pointer.told).find(|(_, down)| *down);
        self.tell(Did::Moved(down.map(|(button, _)| button)), mods);
    }

    /// Takes the tab that is held along with the pointer: once it has
    /// moved far enough to be meant, the tab is carried, and takes the
    /// place among the others its middle is at.
    fn carry(&mut self) {
        let Held::Tab { tab, from, grip, carried } = self.pointer.held else { return };
        let x = self.pointer.x() - self.row.x;
        if !carried && (x - from).abs() <= CARRY_AFTER {
            return;
        }
        let Some(width) = self.laid.tab(tab).map(|shown| shown.span.w) else { return };
        let place = self.laid.place_at(tab, x - grip + width / 2);
        self.pointer.held = Held::Tab { tab: place, from, grip, carried: true };
        self.move_tab(tab, place);
        self.stale.row = true;
    }

    /// The scroll bar's track, the least its thumb is high, and what
    /// it shows: the lines kept, how far back the view is, and the
    /// lines of a screen.
    fn bar(&self) -> (i32, i32, i32, [usize; 3]) {
        let track = self.track();
        let screen = self.tabs[self.front].screen();
        let grid = screen.grid();
        let shows = [grid.history_size(), grid.display_offset(), screen.screen_lines()];
        (track.y, track.h, self.scale.px(paint::THUMB_LEAST), shows)
    }

    /// Takes the scroll bar's thumb where the pointer is; a press
    /// beside the thumb brings its middle there.
    fn take_thumb(&mut self) {
        let (top, track, least, [kept, back, lines]) = self.bar();
        let Some((thumb, high)) = paint::thumb(track, least, kept, back, lines) else { return };
        let down = self.pixel().1 - top;
        let grip = if (thumb..thumb + high).contains(&down) { down - thumb } else { high / 2 };
        self.pointer.held = Held::Thumb(grip);
        self.drag_thumb(grip);
    }

    /// Shows the view the thumb, held `grip` beneath its top, is at
    /// with the pointer.
    fn drag_thumb(&mut self, grip: i32) {
        let (top, track, least, [kept, back, lines]) = self.bar();
        let to = paint::back_at(track, least, kept, lines, self.pixel().1 - top - grip);
        if to != back {
            self.scroll(Scroll::Delta(to as i32 - back as i32));
        }
    }

    /// Takes the selection's end to where the pointer is; beyond the
    /// screen's upper or lower edge, the view follows, a line at each
    /// turn of the clock ([`Window::pull`]).
    fn select_to(&mut self) {
        let (spot, y) = (self.spot(), self.pixel().1);
        let screen = self.tabs[self.front].screen_mut();
        let end = self.grid.at.1 + screen.screen_lines() as i32 * self.grid.cell.height;
        self.pointer.pull = i32::from(y < self.grid.at.1) - i32::from(y >= end);
        select::extend(screen, spot);
        self.stale.text = true;
    }

    /// Whether the view follows a selection beyond the screen's edge.
    pub fn pulled(&self) -> bool {
        self.pointer.held == Held::Select && self.pointer.pull != 0
    }

    /// A turn of the clock while [`Window::pulled`]: the view moves a
    /// line, and the selection with it.
    pub fn pull(&mut self) {
        if self.pulled() {
            self.scroll(Scroll::Delta(self.pointer.pull));
            self.select_to();
        }
    }

    /// The button of the number `button` went down or up, with the
    /// serial `serial`, at `time` in milliseconds. Returns what the
    /// window wishes of the terminal for it.
    pub fn button(
        &mut self,
        button: u32,
        pressed: bool,
        (serial, time): (u32, u32),
        mods: Mods,
    ) -> Option<Wish> {
        let button = button_of(button)?;
        if pressed {
            self.pressed(button, (serial, time), mods)
        } else {
            self.released(button, mods)
        }
    }

    fn pressed(&mut self, button: Button, (serial, time): (u32, u32), mods: Mods) -> Option<Wish> {
        if self.pointer.held == Held::Program {
            // Another button, while the program has one.
            self.pointer.told[button as usize] = true;
            self.tell(Did::Pressed(button), mods);
            return None;
        }
        match (self.zone(), button) {
            (Zone::Row(part), _) => self.pressed_on_row(part, button, serial),
            (Zone::Bar, Button::Left) => {
                self.take_thumb();
                None
            }
            (Zone::Bar, _) => None,
            (Zone::Text, _) if self.program_has_mouse(mods) => {
                self.pointer.held = Held::Program;
                self.pointer.told[button as usize] = true;
                self.tell(Did::Pressed(button), mods);
                None
            }
            (Zone::Text, Button::Left) => {
                self.select_from(time, mods);
                None
            }
            // As on Windows: the right button copies what is selected,
            // and pastes when nothing is.
            (Zone::Text, Button::Right) => {
                let selected = select::text(self.tabs[self.front].screen()).is_some();
                Some(if selected { Wish::Copy } else { Wish::Paste })
            }
            (Zone::Text, Button::Middle) => None,
        }
    }

    fn pressed_on_row(&mut self, part: Option<Part>, button: Button, serial: u32) -> Option<Wish> {
        match (button, part) {
            (Button::Left, Some(Part::Tab(tab))) => {
                self.bring_front(tab);
                let x = self.pointer.x() - self.row.x;
                let left = self.laid.tab(tab).map_or(x, |shown| shown.span.x);
                self.pointer.held = Held::Tab { tab, from: x, grip: x - left, carried: false };
                None
            }
            (Button::Left, Some(Part::Close(tab))) => {
                self.pointer.held = Held::Close(tab);
                None
            }
            (Button::Left, Some(Part::New)) => {
                self.pointer.held = Held::New;
                None
            }
            (Button::Left, Some(Part::Earlier)) => {
                self.scroll_row(-1);
                None
            }
            (Button::Left, Some(Part::Later)) => {
                self.scroll_row(1);
                None
            }
            // The bar between the tabs is the window's to be moved by,
            // as the bar beside them is.
            (Button::Left, None) if !self.row.own => Some(Wish::Move(serial)),
            (Button::Middle, Some(Part::Tab(tab) | Part::Close(tab))) => Some(Wish::Close(tab)),
            _ => None,
        }
    }

    /// Starts to select at the pointer: by character, by word on a
    /// second click and by line on a third, and a block with Alt. With
    /// Shift, what is selected reaches to the pointer instead.
    fn select_from(&mut self, time: u32, mods: Mods) {
        let spot = self.spot();
        let count = self.pointer.clicks.click(time, spot.cell());
        let screen = self.tabs[self.front].screen_mut();
        if !(mods.shift && select::extend(screen, spot)) {
            select::start(screen, select::kind(count, mods.alt), spot);
        }
        self.pointer.held = Held::Select;
        self.pointer.pull = 0;
        self.stale.text = true;
    }

    fn released(&mut self, button: Button, mods: Mods) -> Option<Wish> {
        if self.pointer.held == Held::Program {
            if std::mem::take(&mut self.pointer.told[button as usize]) {
                self.tell(Did::Released(button), mods);
            }
            if self.pointer.told == [false; 3] {
                self.pointer.held = Held::Nothing;
            }
            return None;
        }
        if button != Button::Left {
            return None;
        }
        let zone = self.zone();
        match std::mem::take(&mut self.pointer.held) {
            Held::Close(tab) if zone == Zone::Row(Some(Part::Close(tab))) => Some(Wish::Close(tab)),
            Held::New if zone == Zone::Row(Some(Part::New)) => Some(Wish::NewTab),
            Held::Tab { carried: true, .. } => {
                // It is set down where it is.
                self.stale.row = true;
                None
            }
            Held::Select => {
                self.pointer.pull = 0;
                select::clear_if_empty(self.tabs[self.front].screen_mut());
                self.stale.text = true;
                None
            }
            _ => None,
        }
    }

    /// The wheel turned `notches` 120ths of a notch, or a touchpad slid
    /// `slid` window units: down, or up with a minus on.
    pub fn wheel(&mut self, notches: i32, slid: f64, mods: Mods) {
        self.pointer.turned += notches;
        let turned = self.pointer.turned / 120;
        self.pointer.turned %= 120;
        self.pointer.slid += slid * f64::from(self.scale.0) / 120.0;
        let line = f64::from(self.grid.cell.height);
        let slid = (self.pointer.slid / line).trunc();
        self.pointer.slid -= slid * line;
        let slid = slid as i32;
        if let Zone::Row(_) = self.zone() {
            self.scroll_row(turned + slid);
            return;
        }
        let lines = turned * WHEEL_LINES + slid;
        if lines == 0 {
            return;
        }
        let mode = self.tabs[self.front].mode();
        if self.program_has_mouse(mods) {
            // A notch is a turn of the wheel to the program, and so is
            // a line a touchpad slid.
            for _ in 0..(turned.abs() + slid.abs()) {
                self.tell(Did::Wheel { up: lines < 0 }, mods);
            }
        } else if !mods.shift && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // A program on the other screen keeps no lines to show: it
            // gets the wheel as its arrow keys (xterm's alternateScroll).
            let arrow: &[u8] = match (mode.contains(TermMode::APP_CURSOR), lines < 0) {
                (false, true) => b"\x1b[A",
                (false, false) => b"\x1b[B",
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1bOB",
            };
            let _ = self.tabs[self.front].write(&arrow.repeat(lines.unsigned_abs() as usize));
        } else {
            self.scroll(Scroll::Delta(-lines));
        }
    }
}
