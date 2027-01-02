// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One window of the terminal: its tabs, where everything lies in it,
//! and the picture the window server shows.
//!
//! A window is the terminal's own before it is the window server's: it
//! has its tabs, its size and its text's size whether a window server
//! shows it or not, so that it outlives one (ADR 0865). What it is to a
//! window server, its surface and what goes with it, is made when there
//! is one ([`Window::show`]) and let go when that one is gone
//! ([`Window::hide`]).
//!
//! Nothing is drawn when it changes. What changed is noted, and
//! [`Window::draw`] draws it, once, when the window server has shown
//! the picture before: a program that writes faster than the screen
//! shows is drawn as fast as the screen shows.

mod pointer;
mod taskbar;

use std::io::{self, Write};
use std::ops::Range;
use std::os::fd::AsFd;
use std::time::Instant;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::{TermDamage, TermMode};
use sysapi::Pid;
use sysapi::memory::MemoryFile;
use wayland_client::Proxy;
use wayland_client::backend::ObjectId;
use wayland_client::protocol::wl_surface;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1;
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};
use window_frame::Rect;
use window_protocols::accessibility::{self, Action};
use window_protocols::client::{self, Accessible, BarSaid, TitleBar};
use window_protocols::shell::Progress;
use window_protocols::title_bar::Mode;

use self::pointer::Pointer;
pub use self::pointer::Wish;
use crate::access::{self, Described, Seen};
use crate::desktop::{Asked, Desktop, Number};
use crate::notice::{Notice, Paste};
use crate::paint::{self, Grid, Row, Scale, Shows, Tabs, Tone};
use crate::pixels::Pixels;
use crate::strip::{self, Laid};
use crate::tab::{self, Tab, Took};
use crate::text::Letters;
use crate::{palette, paste, select};

/// What the window server knows the terminal's windows as.
const APP_ID: &str = "org.dukovo.terminal";

/// The screen of a new window, in cells.
const COLUMNS: u16 = 80;
/// See [`COLUMNS`].
const LINES: u16 = 24;

/// The least a window is asked to be, in window units: a few words on
/// a few lines beneath one tab.
const SMALLEST: (i32, i32) = (240, 120);

/// The least and the most the text's size is, in window units.
const TEXT_LEAST: f32 = 8.0;
/// See [`TEXT_LEAST`].
const TEXT_MOST: f32 = 40.0;

/// What the window is to a window server.
#[derive(Debug)]
struct Shown {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    viewport: Option<wp_viewport::WpViewport>,
    fraction: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    bar: Option<TitleBar>,
    /// Through which a screen reader is told what the window holds,
    /// and what one was last told.
    accessible: Option<Accessible>,
    described: Described,
    /// Where the window server was last told the text cursor is,
    /// while it wants to be told.
    caret: Option<(i32, i32, i32, i32)>,
    /// The configure the next drawing answers.
    serial: Option<u32>,
    /// Whether the window server said what the window is to be: until
    /// then it has no picture.
    configured: bool,
    /// Whether the window server has a picture it has not shown yet.
    awaited: bool,
    /// What the window server was last told: the part of the title bar
    /// that is the terminal's, the window's size, and its title.
    region: Option<(i32, i32, i32, i32)>,
    view: (i32, i32),
    title: String,
    /// The progress the taskbar was last told of.
    progress: (Progress, u32),
}

/// What of the window's picture is to be drawn again.
#[derive(Clone, Copy, Debug, Default)]
struct Stale {
    /// All of it.
    all: bool,
    /// The row of tabs.
    row: bool,
    /// What the screen of the tab in front says changed, and its
    /// cursor.
    text: bool,
}

/// A window.
#[derive(Debug)]
pub struct Window {
    number: Number,
    shown: Option<Shown>,
    pixels: Pixels,
    /// How wide and high the window is, in window units; nothing until
    /// a window server says.
    size: (i32, i32),
    scale: Scale,
    /// The text's size, in window units.
    text: f32,
    active: bool,
    /// A program rang the bell while the window had not the keyboard, and
    /// the taskbar is still to be told.
    rang: bool,
    /// What the window server said of the title bar the layout is for,
    /// and of the bar's tone the tabs in it are drawn for.
    said: Option<BarSaid>,
    tone: Option<Tone>,
    tabs: Vec<Tab>,
    /// How wide each tab's name is.
    widths: Vec<i32>,
    front: usize,
    /// The first tab a row that scrolls shows.
    first: usize,
    /// The room the row of tabs has.
    room: i32,
    laid: Laid,
    row: Row,
    grid: Grid,
    stale: Stale,
    /// What was selected, and how far back the view was of how many
    /// lines kept, when the picture was last drawn.
    selected: Option<SelectionRange>,
    scrolled: (usize, usize),
    pointer: Pointer,
    /// What the person is told of the clipboard's text before it is pasted.
    notice: Option<Notice>,
    /// Whether it lies in a place of an app's window.
    in_pane: bool,
}

/// The screen of a tab in a window that no window server has given a
/// size yet.
pub fn first_screen(letters: &mut dyn Letters) -> tab::Size {
    let cell = letters.cell(paint::TEXT);
    tab::Size { columns: COLUMNS, lines: LINES, cell: (cell.width as u16, cell.height as u16) }
}

impl Window {
    /// The window of the number `number` with the one tab `tab`, which
    /// no window server shows yet.
    pub fn new(number: Number, tab: Tab, letters: &mut dyn Letters) -> Window {
        let widths = vec![letters.name_width(tab.name(), paint::NAME)];
        Window {
            number,
            shown: None,
            pixels: Pixels::default(),
            size: (0, 0),
            scale: Scale::ONE,
            text: paint::TEXT,
            active: false,
            rang: false,
            said: None,
            tone: None,
            laid: strip::lay(&widths, 0, 0),
            tabs: vec![tab],
            widths,
            front: 0,
            first: 0,
            room: 0,
            row: Row { x: paint::OWN_LEFT, height: paint::OWN_ROW, own: true },
            grid: Grid { at: (0, 0), cell: letters.cell(paint::TEXT), size: paint::TEXT },
            stale: Stale::default(),
            selected: None,
            scrolled: (0, 0),
            pointer: Pointer::default(),
            notice: None,
            in_pane: false,
        }
    }

    /// Has the window lie in the place of an app's window that the terminal
    /// was started for, once it shows, or in none any more.
    pub fn lies_in_pane(&mut self, lies: bool) {
        self.in_pane = lies;
    }

    /// Whether it lies in a place of an app's window.
    pub fn in_pane(&self) -> bool {
        self.in_pane
    }

    /// Whether nothing is lost if the window closes.
    pub fn is_idle(&self) -> bool {
        self.tabs.iter().all(Tab::is_idle)
    }

    /// The number the window is known by.
    pub fn number(&self) -> Number {
        self.number
    }

    /// The window's tabs, in their order.
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    /// The window's tabs, to give them what their programs wrote and
    /// what they are owed.
    pub fn tabs_mut(&mut self) -> &mut [Tab] {
        &mut self.tabs
    }

    /// The place of the tab in front.
    pub fn front(&self) -> usize {
        self.front
    }

    /// The tab in front.
    pub fn front_tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.front]
    }

    /// The screen a new tab of the window has.
    pub fn screen(&self) -> tab::Size {
        self.tabs[self.front].size()
    }

    /// Makes the window at the window server, under the name that
    /// window server knows it again by, so that it shows where a window
    /// of that name last was (ADR 0729). The window server answers with
    /// what the window is to be ([`Window::configure`]).
    ///
    /// # Errors
    ///
    /// When the window server offers no windows.
    pub fn show(&mut self, desktop: &Desktop) -> io::Result<()> {
        let (told, handle) = (&desktop.told, desktop.handle());
        let (Some(compositor), Some(shell)) = (&told.compositor, &told.shell) else {
            return Err(io::Error::other("the window server offers no windows"));
        };
        let surface = compositor.create_surface(&handle, self.number);
        let role = shell.get_xdg_surface(&surface, &handle, self.number);
        let toplevel = role.get_toplevel(&handle, self.number);
        let title = self.title();
        toplevel.set_app_id(APP_ID.to_owned());
        toplevel.set_title(title.clone());
        toplevel.set_min_size(SMALLEST.0, SMALLEST.1);
        // Without a viewport a picture is as large as it shows: the
        // terminal then draws in window units whatever the screen's
        // scale is, and does not ask for it.
        let viewport = told.viewporter.as_ref().map(|all| all.get_viewport(&surface, &handle, ()));
        let fraction = told.fractions.as_ref().filter(|_| viewport.is_some());
        let fraction = fraction.map(|all| all.get_fractional_scale(&surface, &handle, self.number));
        // A connection that is gone is found when it is read: a bar or
        // a name that could not be asked for is not a failure of its
        // own.
        let backend = desktop.connection.backend();
        let registry = desktop.registry();
        let bar = registry.as_ref().zip(told.title_bars).and_then(|(registry, global)| {
            TitleBar::of(&backend, registry, global, &toplevel.id()).ok()
        });
        // Where a pane lies is the app's to say.
        let names = told.names.filter(|_| !self.in_pane);
        if let Some(pane) = desktop.pane.as_ref().filter(|_| self.in_pane) {
            let _ = pane.take(&toplevel.id());
        }
        if let Some((registry, global)) = registry.as_ref().zip(names) {
            let name = format!("window-{}", self.number);
            let _ = client::name_window(&backend, registry, global, &toplevel.id(), &name);
        }
        // The program describes its windows in version 1, whose three
        // actions are all it takes.
        let accessible = registry.as_ref().zip(told.describes).and_then(|(registry, global)| {
            let global = (global.0, global.1.min(1));
            Accessible::of(&backend, registry, global, &toplevel.id()).ok()
        });
        // A commit with no picture asks for the first configure.
        surface.commit();
        self.shown = Some(Shown {
            surface,
            role,
            toplevel,
            viewport,
            fraction,
            bar,
            accessible,
            described: Described::default(),
            caret: None,
            serial: None,
            configured: false,
            awaited: false,
            region: None,
            view: (0, 0),
            title,
            progress: (Progress::None, 0),
        });
        Ok(())
    }

    /// The window server is gone: the window is no window server's, and
    /// keeps its tabs and its size.
    pub fn hide(&mut self) {
        self.shown = None;
        self.in_pane = false;
        self.pixels = Pixels::default();
        self.pointer = Pointer::default();
        self.active = false;
    }

    /// Closes the window: takes it from the window server, and ends
    /// what runs in its tabs, whose terminals are closed with them.
    pub fn close(mut self) {
        self.pixels.close();
        let Some(shown) = self.shown.take() else { return };
        if let Some(bar) = shown.bar {
            let _ = bar.give_back();
        }
        if let Some(accessible) = shown.accessible {
            let _ = accessible.stop();
        }
        if let Some(fraction) = shown.fraction {
            fraction.destroy();
        }
        if let Some(viewport) = shown.viewport {
            viewport.destroy();
        }
        shown.toplevel.destroy();
        shown.role.destroy();
        shown.surface.destroy();
    }

    /// Whether `said` shares a bar the tabs fit: one that is higher
    /// than where a tab starts.
    fn shares(said: &BarSaid) -> bool {
        said.mode == Mode::Shared
            && i32::try_from(said.height).is_ok_and(|rows| rows > paint::TAB_TOP)
    }

    /// The window server says what the window is to be from its next
    /// drawing, which answers `serial`.
    pub fn configure(&mut self, letters: &mut dyn Letters, asked: Asked, serial: u32) {
        let Some(shown) = &mut self.shown else { return };
        let first = !std::mem::replace(&mut shown.configured, true);
        shown.serial = Some(serial);
        let said = shown.bar.as_ref().and_then(TitleBar::said);
        let bar_changed = std::mem::replace(&mut self.said, said) != said;
        let tone = shown.bar.as_ref().and_then(TitleBar::tone);
        let tone = tone.map(|tone| Tone::of(tone.scheme, tone.ground, tone.words));
        if std::mem::replace(&mut self.tone, tone) != tone {
            self.stale.row = true;
        }
        if self.active != asked.active {
            self.active = asked.active;
            self.rang &= !asked.active;
            self.stale.row = true;
            self.stale.text = true;
        }
        // A size left to the terminal is the one the window has, and
        // for a window that has none, the one its screen needs.
        let own = if self.size == (0, 0) { self.own_size(letters) } else { self.size };
        let pick = |asked: i32, own: i32| if asked > 0 { asked } else { own };
        let size = (pick(asked.size.0, own.0), pick(asked.size.1, own.1));
        if first || bar_changed || size != self.size {
            self.size = size;
            self.layout(letters);
        }
    }

    /// The screen the window is on has the scale `scale`, in 120ths.
    pub fn rescale(&mut self, letters: &mut dyn Letters, scale: u32) {
        let scale = Scale(scale.max(1));
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        if self.size != (0, 0) {
            self.layout(letters);
        }
    }

    /// The row the tabs lie in for what the window server said of the
    /// bar, and how far from the window's right edge it ends.
    fn row_for(said: Option<BarSaid>) -> (Row, i32) {
        let units = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        match said.filter(Window::shares) {
            Some(said) => (
                Row { x: units(said.left), height: units(said.height), own: false },
                units(said.right),
            ),
            None => {
                (Row { x: paint::OWN_LEFT, height: paint::OWN_ROW, own: true }, paint::OWN_LEFT)
            }
        }
    }

    /// The size of a window whose screen is the tab in front's, in
    /// window units.
    fn own_size(&self, letters: &mut dyn Letters) -> (i32, i32) {
        let scale = self.scale;
        let (row, _) = Window::row_for(self.said);
        let cell = letters.cell(scale.of(self.text));
        let screen = self.tabs[self.front].size();
        let wide = i32::from(screen.columns) * cell.width + 2 * scale.px(paint::BESIDE);
        let high = i32::from(screen.lines) * cell.height
            + scale.px(row.height)
            + 2 * scale.px(paint::ABOVE);
        (scale.units(wide), scale.units(high))
    }

    /// Lays the window out anew for its size, its scale, its text's
    /// size and its bar: where the row of tabs and the screen lie, and
    /// how many cells the screen has, which every tab is told.
    fn layout(&mut self, letters: &mut dyn Letters) {
        let scale = self.scale;
        let (row, right) = Window::row_for(self.said);
        self.row = row;
        self.room = self.size.0 - row.x - right;
        let size = scale.of(self.text);
        let cell = letters.cell(size);
        let top = scale.px(row.height) + scale.px(paint::ABOVE);
        self.grid = Grid { at: (scale.px(paint::BESIDE), top), cell, size };
        let pixels = (scale.px(self.size.0).max(1), scale.px(self.size.1).max(1));
        let columns = (pixels.0 - 2 * scale.px(paint::BESIDE)) / cell.width;
        let lines = (pixels.1 - top - scale.px(paint::ABOVE)) / cell.height;
        // A screen has two columns and a line at the least, however
        // small its window is.
        let cells = |count: i32, least: u16| u16::try_from(count).unwrap_or(least).max(least);
        let cell = |side: i32| u16::try_from(side).unwrap_or(u16::MAX);
        let screen = tab::Size {
            columns: cells(columns, 2),
            lines: cells(lines, 1),
            cell: (cell(self.grid.cell.width), cell(self.grid.cell.height)),
        };
        for tab in &mut self.tabs {
            tab.resize(screen);
        }
        self.pixels.resize(pixels);
        self.stale.all = true;
        self.lay_row(true);
    }

    /// Lays the row of tabs out anew, with the tab in front in view if
    /// `reveal` says so.
    fn lay_row(&mut self, reveal: bool) {
        let first_of = |laid: &Laid| laid.tabs.first().map_or(0, |shown| shown.tab);
        let mut laid = strip::lay(&self.widths, self.room, self.first);
        if reveal && laid.arrows.is_some() {
            let first = strip::first_with(self.front, first_of(&laid), laid.shown());
            if first != first_of(&laid) {
                laid = strip::lay(&self.widths, self.room, first);
            }
        }
        self.first = first_of(&laid);
        self.laid = laid;
        self.stale.row = true;
    }

    /// Shows the tabs `by` further along a row that scrolls, or before.
    fn scroll_row(&mut self, by: i32) {
        if self.laid.arrows.is_none() {
            return;
        }
        let first = self.first as i64 + i64::from(by);
        self.first = usize::try_from(first.max(0)).unwrap_or(0);
        self.lay_row(false);
    }

    /// Opens `tab` after the last, in front.
    pub fn open(&mut self, tab: Tab, letters: &mut dyn Letters) {
        self.widths.push(letters.name_width(tab.name(), paint::NAME));
        self.tabs.push(tab);
        self.bring_front(self.tabs.len() - 1);
    }

    /// Takes the tab at the place `at` out of the window; the tab
    /// after it takes its place, in front too if it was. `None` when
    /// there is none there. A window whose last tab was taken is to be
    /// closed: it has nothing to show.
    pub fn shut(&mut self, at: usize) -> Option<Tab> {
        if at >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(at);
        self.widths.remove(at);
        if at < self.front || self.front >= self.tabs.len() {
            self.front = self.front.saturating_sub(1);
        }
        self.pointer.let_go();
        if !self.tabs.is_empty() {
            self.bring_front(self.front);
        }
        Some(tab)
    }

    /// Brings the tab at the place `at` to the front.
    pub fn bring_front(&mut self, at: usize) {
        let Some(tab) = self.tabs.get_mut(at) else { return };
        tab.seen();
        self.front = at;
        self.notice = None;
        self.stale.all = true;
        self.lay_row(true);
    }

    /// Brings the tab `by` places after the one in front to the front,
    /// or before it, around the ends.
    pub fn step(&mut self, by: isize) {
        let count = self.tabs.len() as isize;
        self.bring_front((self.front as isize + by).rem_euclid(count) as usize);
    }

    /// Moves the tab at the place `from` to the place `to`. The tab in
    /// front stays in front.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        let width = self.widths.remove(from);
        self.widths.insert(to, width);
        self.front = if self.front == from {
            to
        } else if (from..to).contains(&self.front) {
            // The tabs between moved a place towards where it was.
            self.front - 1
        } else if (to..from).contains(&self.front) {
            self.front + 1
        } else {
            self.front
        };
        self.lay_row(true);
    }

    /// Moves the tab in front a place towards the last, or the first.
    pub fn move_front(&mut self, by: isize) {
        if let Some(to) = self.front.checked_add_signed(by) {
            self.move_tab(self.front, to);
        }
    }

    /// The place of the first tab whose program ended, if one did.
    pub fn ended(&self) -> Option<usize> {
        self.tabs.iter().position(Tab::ended)
    }

    /// Notes what came of the tab at the place `at` taking in what its
    /// program wrote.
    pub fn took(&mut self, at: usize, took: &Took) {
        self.rang |= took.rang && !self.active;
        if at == self.front {
            self.stale.text |= took.changed;
        } else if took.changed || took.rang {
            // It may have a mark it had not.
            self.stale.row = true;
        }
    }

    /// Names every tab anew ([`Tab::rename`]); `home` is the person's
    /// home folder.
    pub fn rename(&mut self, home: &[u8], letters: &mut dyn Letters) {
        let mut renamed = false;
        for (tab, width) in self.tabs.iter_mut().zip(&mut self.widths) {
            if tab.rename(home) {
                *width = letters.name_width(tab.name(), paint::NAME);
                renamed = true;
            }
        }
        if renamed {
            self.lay_row(false);
        }
    }

    /// The window's title: the name of the tab in front, and whose
    /// window it is.
    fn title(&self) -> String {
        format!("{} - Terminal", self.tabs[self.front].name())
    }

    /// Shows the view of the tab in front elsewhere in what it keeps.
    pub fn scroll(&mut self, scroll: Scroll) {
        self.tabs[self.front].screen_mut().scroll_display(scroll);
        self.stale.text = true;
    }

    /// Sends `bytes` to the program of the tab in front as what the
    /// person typed or pasted, which shows the end of what the tab
    /// keeps and takes the selection away. What a program that does
    /// not read is owed beyond what a tab holds is not sent.
    pub fn types(&mut self, bytes: &[u8]) {
        self.puts_away();
        let tab = &mut self.tabs[self.front];
        let screen = tab.screen_mut();
        if screen.grid().display_offset() != 0 {
            screen.scroll_display(Scroll::Bottom);
        }
        screen.selection = None;
        let _ = tab.write(bytes);
        self.stale.text = true;
    }

    /// What is selected in the tab in front, which is selected no
    /// more: copying takes the selection away, so that the next Ctrl+C
    /// is the program's.
    pub fn take_selected(&mut self) -> Option<String> {
        let screen = self.tabs[self.front].screen_mut();
        let text = select::text(screen);
        if select::clear(screen) {
            self.stale.text = true;
        }
        text
    }

    /// Makes the text `step` window units larger, or smaller, within
    /// what it may be; with no step, the size it started with. The
    /// window keeps its size, and its screen gets more cells or fewer.
    pub fn zoom(&mut self, letters: &mut dyn Letters, step: Option<f32>) {
        let text = step.map_or(paint::TEXT, |step| (self.text + step).clamp(TEXT_LEAST, TEXT_MOST));
        if text == self.text {
            return;
        }
        self.text = text;
        if self.size != (0, 0) {
            self.layout(letters);
        }
    }

    /// Whether the cursor of the tab in front blinks: its program asked
    /// for one that does, it shows, and the window is the one in front.
    pub fn blinks(&self) -> bool {
        let screen = self.tabs[self.front].screen();
        self.shown.is_some()
            && self.active
            && screen.cursor_style().blinking
            && screen.mode().contains(TermMode::SHOW_CURSOR)
    }

    /// The cursor went on or off.
    pub fn blink(&mut self) {
        self.stale.text = true;
    }

    /// Lets the person move the window with the pointer, whose button
    /// went down with the serial `serial`.
    pub fn drag(&self, desktop: &Desktop, serial: u32) {
        if let Some(shown) = &self.shown {
            desktop.drag(&shown.toplevel, serial);
        }
    }

    /// Sends the pasted `text` to the tab whose program is the process
    /// `child`, if the window still has it: between the marks of a
    /// paste when its program asked for them, and as typed when the tab
    /// is in front.
    pub fn pasted(&mut self, child: Pid, text: &str) {
        let Some(at) = self.tabs.iter().position(|tab| tab.child() == child) else { return };
        self.tabs[at].is_given_text();
        let bracketed = self.tabs[at].mode().contains(TermMode::BRACKETED_PASTE);
        let bytes = paste::bytes(text, bracketed);
        if at == self.front {
            self.types(&bytes);
        } else {
            let _ = self.tabs[at].write(&bytes);
        }
    }

    /// Shows `notice` in the tab whose program is the process `child`, if that
    /// is still the one in front.
    pub fn tells(&mut self, child: Pid, mut notice: Notice) {
        if self.tabs[self.front].child() == child {
            let screen = self.tabs[self.front].screen();
            // What is typed or pasted shows at the cursor, which is not to be
            // covered.
            let line = usize::try_from(screen.grid().cursor.point.line.0).unwrap_or(0);
            notice.above = line >= screen.screen_lines() / 2;
            self.notice = Some(notice);
            self.stale.all = true;
        }
    }

    /// What a paste of the text `of`, which an AI client put on the
    /// clipboard, is at `now`. The one that is meant puts the words away.
    pub fn pastes_of_client(&mut self, of: &ObjectId, now: Instant) -> Paste {
        let paste = self.notice.as_ref().map_or(Paste::First, |notice| notice.paste(of, now));
        if paste == Paste::Meant {
            self.puts_away();
        }
        paste
    }

    /// Puts away what the person is told over the screen. Whether anything was
    /// there.
    pub fn puts_away(&mut self) -> bool {
        let there = self.notice.take().is_some();
        self.stale.all |= there;
        there
    }

    /// Tells a screen reader what the window holds, when one listens
    /// and the window is not as the reader was last told
    /// (dukovo-accessibility(7)), and does what the reader asked of
    /// the window's tabs.
    ///
    /// The reader is told when the window is drawn, so at most once
    /// for each picture the window server shows: of a program that
    /// writes faster, the reader hears what the screen shows then, as
    /// the person who looks sees it. Nothing is read or built while no
    /// reader listens.
    pub fn describe(&mut self) {
        let Some(accessible) = self.shown.as_ref().and_then(|shown| shown.accessible.as_ref())
        else {
            return;
        };
        let (asked, wanted) = (accessible.asked(), accessible.wants_tree());
        let began = accessible.reader_began();
        for client::Asked { node, action, .. } in asked {
            // A tab that is pressed, or given the keyboard, comes to
            // the front. Its screen has the keyboard then.
            let at = self.tabs.iter().position(|tab| access::tab_id(tab.number()) == node);
            if let (Some(at), Action::Focus | Action::Press) = (at, action) {
                self.bring_front(at);
            }
        }
        let stale = self.stale.all || self.stale.row || self.stale.text;
        let (title, front) = (self.title(), self.front);
        let area = [0, self.row.height, self.size.0, self.size.1 - self.row.height];
        let Some(shown) = &mut self.shown else { return };
        if !wanted || began {
            // Whoever listens next is told of everything.
            shown.described.forget();
        }
        if !wanted {
            return;
        }
        // What changes the window makes its picture stale too.
        if !shown.configured || shown.awaited || (shown.described.told() && !stale) {
            return;
        }
        let names = self.tabs[front].names();
        let told = self.notice.as_mut().and_then(Notice::say);
        let (names, named) = (names.itself(), told.or_else(|| names.take()));
        let seen = Seen {
            title: &title,
            tabs: self.tabs.iter().map(|tab| (tab.number(), tab.name())).collect(),
            front,
            rows: access::rows(self.tabs[front].screen()),
            names,
            named,
            area,
        };
        let Some(update) = shown.described.update(seen) else { return };
        let sent = shown.accessible.as_ref().is_some_and(|accessible| {
            let bytes = access::fitted(update);
            let file = MemoryFile::new().and_then(MemoryFile::into_fd).map(std::fs::File::from);
            let size = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
            file.and_then(|mut file| file.write_all(&bytes).map(|()| file))
                .is_ok_and(|file| accessible.update(file.as_fd(), size).is_ok())
        });
        if !sent {
            // The reader has less than was noted: it is told of
            // everything the next time.
            shown.described.forget();
        }
    }

    /// Tells the window server where the text cursor is, while a
    /// magnifier follows it and when it is somewhere else than the
    /// window server was last told (dukovo-accessibility(7)): nowhere,
    /// when the program in front hides its cursor or the screen is
    /// scrolled back past it.
    pub fn tell_cursor(&mut self) {
        let cursor = paint::cursor(self.tabs[self.front].screen(), &self.grid);
        let scale = self.scale;
        let Some(shown) = &mut self.shown else { return };
        let Some(accessible) = &shown.accessible else { return };
        if !accessible.wants_spot() {
            // Whoever follows next is told where it is then.
            shown.caret = None;
            return;
        }
        let area = cursor.map_or((0, 0, 0, 0), |cursor| scale.around(cursor));
        if shown.configured
            && shown.caret != Some(area)
            && accessible.spot(accessibility::Spot::Caret, area).is_ok()
        {
            shown.caret = Some(area);
        }
    }

    /// The window server reads the buffer `buffer` no more.
    pub fn given_back(&mut self, buffer: u32) {
        self.pixels.given_back(buffer);
    }

    /// The window server shows the window's last picture.
    pub fn showed(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.awaited = false;
        }
    }

    /// Whether there is something to draw or to answer, and the window
    /// server is ready for it.
    pub fn draws(&self) -> bool {
        let Some(shown) = &self.shown else { return false };
        let stale = self.stale.all || self.stale.row || self.stale.text;
        shown.configured
            && !shown.awaited
            && (stale || shown.serial.is_some() || self.pixels.changed())
    }

    /// Where the bar that shows how far back the view is lies, in
    /// pixels.
    fn track(&self) -> Rect {
        let (wide, high) = self.pixels.size();
        let (across, top) = (self.scale.px(paint::SCROLL), self.scale.px(self.row.height));
        Rect::new(wide - across, top, across, high - top)
    }

    /// The rows of the view that are to be drawn again, in runs: what
    /// the screen says changed since it was drawn, and what is selected
    /// now or was then.
    fn stale_rows(&mut self, stale: Stale) -> Vec<Range<usize>> {
        let screen = self.tabs[self.front].screen_mut();
        let mut rows = vec![stale.all; screen.screen_lines()];
        if stale.all || stale.text {
            match screen.damage() {
                TermDamage::Full => rows.fill(true),
                TermDamage::Partial(lines) => {
                    for line in lines {
                        if let Some(row) = rows.get_mut(line.line) {
                            *row = true;
                        }
                    }
                }
            }
            screen.reset_damage();
        }
        let selected = select::range(screen);
        let back = screen.grid().display_offset() as i32;
        if let Some((from, to)) = select::changed(self.selected, selected) {
            let (from, to) = ((from.0 + back).max(0), (to.0 + back).min(rows.len() as i32 - 1));
            for row in from..=to {
                rows[row as usize] = true;
            }
        }
        self.selected = selected;
        let mut runs: Vec<Range<usize>> = Vec::new();
        for row in (0..rows.len()).filter(|row| rows[*row]) {
            match runs.last_mut() {
                Some(run) if run.end == row => run.end = row + 1,
                _ => runs.push(row..row + 1),
            }
        }
        runs
    }

    /// Draws what is stale into the window's picture; `lit` says
    /// whether a cursor that blinks shows now.
    fn paint(&mut self, letters: &mut dyn Letters, lit: bool) {
        let stale = std::mem::take(&mut self.stale);
        let rows = self.stale_rows(stale);
        let (scale, grid, row) = (self.scale, self.grid, self.row);
        let (wide, high) = self.pixels.size();
        let whole = Rect::new(0, 0, wide, high);
        if stale.all {
            self.pixels.draw(whole, |canvas| canvas.fill(whole, palette::GROUND));
        }
        if stale.all || stale.row {
            let tabs = Tabs {
                laid: &self.laid,
                names: self.tabs.iter().map(Tab::name).collect(),
                marks: self.tabs.iter().map(Tab::mark).collect(),
                front: self.front,
                on: self.pointer.on(),
                carried: self.pointer.carried(&self.laid),
                active: self.active,
                tone: self.tone,
            };
            let rect = Rect::new(0, 0, wide, scale.px(row.height));
            self.pixels.draw(rect, |canvas| paint::tabs(canvas, letters, scale, row, &tabs));
        }
        let track = self.track();
        let screen = self.tabs[self.front].screen();
        let shows = Shows { active: self.active, lit };
        // What lies beside the text is drawn with it, the ground and
        // the scroll bar's part: a letter that leans out of the last
        // cell of a line is taken away with the line.
        let end = grid.at.0 + screen.columns() as i32 * grid.cell.width;
        for run in &rows {
            let top = grid.at.1 + run.start as i32 * grid.cell.height;
            let rect = Rect::new(0, top, wide, run.len() as i32 * grid.cell.height);
            self.pixels.draw(rect, |canvas| {
                canvas.fill(Rect::new(0, rect.y, grid.at.0, rect.h), palette::GROUND);
                canvas.fill(Rect::new(end, rect.y, track.x - end, rect.h), palette::GROUND);
                paint::rows(canvas, letters, screen, &grid, run.clone(), shows);
                paint::scroll_bar(canvas, scale, track, screen);
            });
        }
        let scrolled = (screen.grid().history_size(), screen.grid().display_offset());
        if stale.all || scrolled != self.scrolled {
            self.pixels.draw(track, |canvas| paint::scroll_bar(canvas, scale, track, screen));
            self.scrolled = scrolled;
        }
        // Over what was drawn, whatever of it that was.
        if let Some(notice) = &self.notice {
            let area = notice.area(letters, scale, (wide, high), scale.px(row.height));
            self.pixels.draw(area, |canvas| notice.draw(canvas, letters, scale, area));
        }
    }

    /// The part of a shared title bar that is the terminal's: the
    /// strip its tabs take, and the rows above it a tab that is carried
    /// is lifted into.
    fn region(&self) -> Option<(i32, i32, i32, i32)> {
        let lift = if self.pointer.carries() { paint::LIFT } else { 0 };
        let top = paint::TAB_TOP - lift;
        (!self.row.own).then(|| (self.row.x, top, self.laid.width, self.row.height - top))
    }

    /// Draws what changed and sends the picture to the window server,
    /// with the answer to its last configure; `lit` says whether a
    /// cursor that blinks shows now. Nothing is done while the window
    /// server has a picture it has not shown ([`Window::draws`]).
    ///
    /// # Errors
    ///
    /// When a buffer's memory cannot be had or written.
    pub fn draw(
        &mut self,
        letters: &mut dyn Letters,
        desktop: &Desktop,
        lit: bool,
    ) -> io::Result<()> {
        let Some(shm) = &desktop.told.shm else { return Ok(()) };
        if !self.draws() {
            return Ok(());
        }
        self.paint(letters, lit);
        let (region, title, size, number) = (self.region(), self.title(), self.size, self.number);
        let Some(shown) = &mut self.shown else { return Ok(()) };
        // What the bar's region is goes with the commit that draws it.
        if region != shown.region {
            if let (Some(bar), Some(region)) = (&shown.bar, region) {
                let _ = bar.region(region);
            }
            shown.region = region;
        }
        if size != shown.view {
            if let Some(viewport) = &shown.viewport {
                viewport.set_destination(size.0, size.1);
            }
            shown.view = size;
        }
        if title != shown.title {
            shown.toplevel.set_title(title.clone());
            shown.title = title;
        }
        let handle = desktop.handle();
        let sent = self.pixels.send(number, &shown.surface, shm, &handle)?;
        if !sent && self.pixels.changed() {
            // The window server reads every buffer: the picture goes
            // when it gives one back.
            return Ok(());
        }
        if let Some(serial) = shown.serial.take() {
            shown.role.ack_configure(serial);
        }
        if sent {
            shown.surface.frame(&handle, number);
            shown.awaited = true;
        }
        shown.surface.commit();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use window_frame::Colour;

    use super::*;
    use crate::keys::Mods;
    use crate::tab::tests::{line_of, tab_of};
    use crate::text::testing::Blocks;

    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false, logo: false };
    const LEFT: u32 = 0x110;
    const RIGHT: u32 = 0x111;
    const MIDDLE: u32 = 0x112;

    /// The bar windowd shares: 36 rows, of which it keeps 30 columns
    /// at the left and 226 at the right.
    const SHARED: BarSaid = BarSaid { mode: Mode::Shared, height: 36, left: 30, right: 226 };

    /// A window of `tabs` tabs, laid out for the size its screen needs
    /// under the bar `said`, and the programs' ends of its tabs.
    fn window(tabs: usize, said: Option<BarSaid>) -> (Window, Vec<UnixStream>) {
        let mut programs = Vec::new();
        let mut open = |child| {
            let (tab, program) = tab_of(child, 80, 24);
            programs.push(program);
            tab
        };
        let mut window = Window::new(1, open(100), &mut Blocks);
        for child in 1..tabs {
            window.open(open(100 + child as Pid), &mut Blocks);
        }
        window.bring_front(0);
        window.said = said;
        window.size = window.own_size(&mut Blocks);
        window.active = true;
        window.layout(&mut Blocks);
        (window, programs)
    }

    /// `count` numbered lines, as a program writes them.
    fn lines_of(count: usize) -> String {
        (0..count).fold(String::new(), |lines, line| lines + &format!("line {line}\r\n"))
    }

    /// Gives the tab at `at` what its program wrote.
    fn written(window: &mut Window, programs: &mut [UnixStream], at: usize, bytes: &[u8]) {
        programs[at].write_all(bytes).unwrap();
        let front = window.front();
        let took = window.tabs_mut()[at].take(&mut [0; 4096], at == front);
        window.took(at, &took);
    }

    /// What the program of the tab at `at` was sent.
    fn sent(programs: &mut [UnixStream], at: usize) -> Vec<u8> {
        programs[at].set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        let _ = programs[at].read_to_end(&mut bytes);
        bytes
    }

    fn is(window: &Window, x: i32, y: i32, colour: Colour) -> bool {
        window.pixels.at(x, y) == [colour.blue, colour.green, colour.red, 255]
    }

    /// A click of `button` at (`x`, `y`): what was wished at its press
    /// and at its release.
    fn click(window: &mut Window, button: u32, at: (f64, f64)) -> [Option<Wish>; 2] {
        window.moved(at, NONE);
        [window.button(button, true, (7, 0), NONE), window.button(button, false, (8, 0), NONE)]
    }

    #[test]
    fn a_window_is_as_large_as_its_screen_needs_under_either_bar() {
        // A row of its own: 35 rows, then 10 of ground, 24 lines of 21,
        // and 10 of ground; 12 of ground beside 80 columns of 8.
        let (window, _programs) = window(1, None);
        assert_eq!(window.size, (12 + 80 * 8 + 12, 35 + 10 + 24 * 21 + 10));
        assert_eq!(window.row, Row { x: paint::OWN_LEFT, height: 35, own: true });
        assert_eq!(window.grid.at, (12, 45));
        assert_eq!((window.screen().columns, window.screen().lines), (80, 24));
        // In a shared bar the tabs start where windowd's part ends, and
        // have the room between its two parts.
        let (shared, _programs) = super::tests::window(1, Some(SHARED));
        assert_eq!(shared.size, (664, 36 + 10 + 24 * 21 + 10));
        assert_eq!(shared.row, Row { x: 30, height: 36, own: false });
        assert_eq!(shared.room, 664 - 30 - 226);
        assert_eq!(shared.region(), Some((30, 6, shared.laid.width, 30)));
        assert_eq!(window.region(), None);
    }

    #[test]
    fn a_new_size_or_scale_gives_every_tab_a_new_screen() {
        let (mut window, _programs) = window(2, None);
        window.size = (12 + 100 * 8 + 12 + 5, 35 + 10 + 30 * 21 + 10 + 20);
        window.layout(&mut Blocks);
        for tab in window.tabs() {
            assert_eq!((tab.size().columns, tab.size().lines), (100, 30));
        }
        // At one and a half, a cell is 12 by 32 pixels (the test's
        // letters), and the same window units hold fewer of them.
        window.rescale(&mut Blocks, 180);
        let cell = window.grid.cell;
        assert_eq!((cell.width, cell.height), (12, 32));
        assert_eq!(
            window.pixels.size(),
            (Scale(180).px(window.size.0), Scale(180).px(window.size.1))
        );
        let columns = (window.pixels.size().0 - 2 * 18) / 12;
        assert_eq!(i32::from(window.screen().columns), columns);
        // Larger text, within what it may be.
        window.rescale(&mut Blocks, 120);
        for _ in 0..40 {
            window.zoom(&mut Blocks, Some(1.0));
        }
        assert_eq!(window.text, TEXT_MOST);
        window.zoom(&mut Blocks, None);
        assert_eq!(window.text, paint::TEXT);
        assert_eq!((window.screen().columns, window.screen().lines), (100, 30));
        // However small the window, a screen has two columns and a line.
        window.size = (10, 10);
        window.layout(&mut Blocks);
        assert_eq!((window.screen().columns, window.screen().lines), (2, 1));
    }

    #[test]
    fn the_first_picture_is_all_of_the_window_and_the_next_only_what_changed() {
        let (mut window, mut programs) = window(1, Some(SHARED));
        written(&mut window, &mut programs, 0, b"hello");
        window.paint(&mut Blocks, true);
        assert_eq!(window.pixels.changed_rows(), Some((0, window.pixels.size().1)));
        // The bar's rows are see-through but for the tab; the text has
        // its ground, and a letter where one was written.
        assert_eq!(window.pixels.at(5, 20), [0, 0, 0, 0]);
        assert!(is(&window, 3, 100, palette::GROUND));
        assert!(is(&window, 12 + 4, 46 + 10, palette::TEXT));
        window.pixels.forget_changed();

        // Nothing changed: nothing is drawn.
        window.paint(&mut Blocks, true);
        assert_eq!(window.pixels.changed_rows(), None);

        // A line written further down: that line and the one the
        // cursor left are drawn, and nothing beneath them.
        written(&mut window, &mut programs, 0, b"\x1b[5;1Hmore");
        window.paint(&mut Blocks, true);
        assert_eq!(window.pixels.changed_rows(), Some((46, 46 + 5 * 21)));
        assert!(is(&window, 12 + 4, 46 + 4 * 21 + 10, palette::TEXT));
    }

    #[test]
    fn a_text_of_an_ai_client_is_pasted_by_the_paste_after_the_words_that_say_so() {
        let (mut window, mut programs) = window(2, None);
        let (of, now) = (ObjectId::null(), Instant::now());
        let later = now + Duration::from_secs(1);
        let tell = |window: &mut Window| {
            window.tells(100, Notice::new(ObjectId::null(), "Assistant", now));
        };
        assert_eq!(window.pastes_of_client(&of, now), Paste::First);
        tell(&mut window);
        assert_eq!(window.pastes_of_client(&of, now), Paste::TooSoon);

        // The words lie over the last lines, also once those are drawn again,
        // and over the first while the cursor is among the last.
        let ground = palette::GROUND;
        let (x, y) = (300, window.pixels.size().1 - 3);
        window.paint(&mut Blocks, true);
        assert!(!is(&window, x, y, ground));
        written(&mut window, &mut programs, 0, b"\x1b[24;1Hmore");
        window.paint(&mut Blocks, true);
        assert!(!is(&window, x, y, ground) && !is(&window, x, y - 21, ground));
        assert_eq!(window.pastes_of_client(&of, later), Paste::Meant);
        window.paint(&mut Blocks, true);
        assert!(is(&window, x, y, ground), "they went with the paste");
        assert_eq!(window.pastes_of_client(&of, later), Paste::First, "each paste is told");

        // Another key, Esc and another tab put them away.
        tell(&mut window);
        window.paint(&mut Blocks, true);
        assert!(is(&window, x, y, ground) && !is(&window, x, 45, ground));
        window.types(b"l");
        assert!(!window.puts_away());
        tell(&mut window);
        assert!(window.puts_away());
        tell(&mut window);
        window.bring_front(1);
        assert!(!window.puts_away());
        // A name that comes once the tab is behind shows over no other tab.
        tell(&mut window);
        assert_eq!(window.pastes_of_client(&of, later), Paste::First);
    }

    #[test]
    fn what_is_selected_and_no_more_is_drawn_again() {
        let (mut window, mut programs) = window(1, None);
        written(&mut window, &mut programs, 0, b"one\r\ntwo\r\nthree\r\nfour");
        window.paint(&mut Blocks, true);
        let cell =
            |column: i32, row: i32| (f64::from(12 + column * 8 + 1), f64::from(45 + row * 21 + 3));
        window.moved(cell(0, 1), NONE);
        assert_eq!(window.button(LEFT, true, (1, 0), NONE), None);
        window.moved(cell(3, 2), NONE);
        // The two selected lines are drawn again, and the cursor's,
        // which always is.
        assert!(is(&window, 12 + 60, 45 + 21 + 3, palette::GROUND));
        window.pixels.forget_changed();
        window.paint(&mut Blocks, true);
        assert_eq!(window.pixels.changed_rows(), Some((45 + 21, 45 + 4 * 21)));
        assert!(is(&window, 12 + 60, 45 + 21 + 3, palette::SELECTED));
        assert!(is(&window, 12 + 60, 45 + 2 * 21 + 3, palette::GROUND));
        assert_eq!(window.button(LEFT, false, (2, 0), NONE), None);
        // The right button copies what is selected, and pastes when
        // nothing is.
        assert_eq!(click(&mut window, RIGHT, cell(5, 5))[0], Some(Wish::Copy));
        assert_eq!(window.take_selected().as_deref(), Some("two\nthr"));
        assert_eq!(click(&mut window, RIGHT, cell(5, 5))[0], Some(Wish::Paste));
        // A click that moved nowhere selects nothing.
        assert_eq!(click(&mut window, LEFT, cell(2, 0)), [None, None]);
        assert_eq!(window.take_selected(), None);
        // Two clicks select a word, three the line.
        window.button(LEFT, true, (3, 1000), NONE);
        window.button(LEFT, false, (3, 1010), NONE);
        window.button(LEFT, true, (3, 1100), NONE);
        window.button(LEFT, false, (3, 1110), NONE);
        assert_eq!(window.take_selected().as_deref(), Some("one"));
    }

    #[test]
    fn a_tab_is_brought_to_the_front_closed_and_carried_by_the_pointer() {
        let (mut window, mut programs) = window(3, Some(SHARED));
        let middle = |window: &Window, tab: usize| {
            let span = window.laid.tab(tab).unwrap().span;
            (f64::from(30 + span.x + 20), 20.0)
        };
        written(&mut window, &mut programs, 2, b"news");
        assert_eq!(window.tabs()[2].mark(), tab::Mark::NewText);
        let third = middle(&window, 2);
        assert_eq!(click(&mut window, LEFT, third), [None, None]);
        assert_eq!(window.front(), 2);
        assert_eq!(window.tabs()[2].mark(), tab::Mark::None);
        // The middle button closes a tab; the left one on its close
        // button does when it is let go there.
        let second = middle(&window, 1);
        assert_eq!(click(&mut window, MIDDLE, second)[0], Some(Wish::Close(1)));
        let close = window.laid.tab(0).unwrap().close();
        let on_close = (f64::from(30 + close.x + 8), 20.0);
        assert_eq!(click(&mut window, LEFT, on_close), [None, Some(Wish::Close(0))]);
        window.moved(on_close, NONE);
        window.button(LEFT, true, (1, 0), NONE);
        window.moved((500.0, 300.0), NONE);
        assert_eq!(window.button(LEFT, false, (2, 0), NONE), None);
        // The button for a new tab; the bar between two tabs moves the
        // window; above the tabs nothing is the terminal's.
        let new = (f64::from(30 + window.laid.new.x + 10), 20.0);
        assert_eq!(click(&mut window, LEFT, new), [None, Some(Wish::NewTab)]);
        let gap = (f64::from(30 + window.laid.tab(1).unwrap().span.x - 2), 20.0);
        assert_eq!(click(&mut window, LEFT, gap)[0], Some(Wish::Move(7)));
        assert_eq!(click(&mut window, LEFT, (second.0, 3.0))[0], Some(Wish::Move(7)));

        // Carried past the middle of the first tab, the third takes its
        // place, and stays in front.
        let from = middle(&window, 2);
        window.moved(from, NONE);
        window.button(LEFT, true, (1, 0), NONE);
        let children = |window: &Window| window.tabs().iter().map(Tab::child).collect::<Vec<_>>();
        window.moved((from.0 - 5.0, 20.0), NONE);
        assert!(!window.pointer.carries(), "a click that slipped carries nothing");
        window.moved((35.0, 20.0), NONE);
        assert!(window.pointer.carries());
        assert_eq!(children(&window), [102, 100, 101]);
        assert_eq!(window.front(), 0);
        // While it is carried the region reaches up to where it is
        // lifted.
        assert_eq!(window.region().map(|region| region.1), Some(paint::TAB_TOP - paint::LIFT));
        window.button(LEFT, false, (2, 0), NONE);
        assert_eq!(window.region().map(|region| region.1), Some(paint::TAB_TOP));
    }

    #[test]
    fn tabs_keep_their_order_and_the_front_one_through_moves_and_closes() {
        let (mut window, _programs) = window(4, None);
        let children = |window: &Window| window.tabs().iter().map(Tab::child).collect::<Vec<_>>();
        window.bring_front(1);
        window.move_tab(3, 0);
        assert_eq!((children(&window), window.front()), (vec![103, 100, 101, 102], 2));
        window.move_front(1);
        assert_eq!((children(&window), window.front()), (vec![103, 100, 102, 101], 3));
        // At the end there is no place further.
        window.move_front(1);
        assert_eq!(window.front(), 3);
        window.step(1);
        assert_eq!(window.front(), 0);
        window.step(-1);
        assert_eq!(window.front(), 3);
        // The tab after the one in front takes its place; after the
        // last, the one before.
        assert_eq!(window.shut(3).map(|tab| tab.child()), Some(101));
        assert_eq!(window.front(), 2);
        window.bring_front(1);
        assert_eq!(window.shut(0).map(|tab| tab.child()), Some(103));
        assert_eq!((children(&window), window.front()), (vec![100, 102], 0));
        assert_eq!(window.shut(0).map(|tab| tab.child()), Some(100));
        assert_eq!((children(&window), window.front()), (vec![102], 0));
        assert!(window.shut(5).is_none());
        assert!(window.shut(0).is_some() && window.tabs().is_empty());
    }

    #[test]
    fn the_wheel_shows_what_is_kept_or_is_the_programs() {
        let (mut window, mut programs) = window(1, None);
        let lines = lines_of(60);
        written(&mut window, &mut programs, 0, lines.as_bytes());
        window.moved((100.0, 200.0), NONE);
        let back = |window: &Window| window.tabs()[0].screen().grid().display_offset();
        // A notch is three lines; half a notch waits for the other.
        window.wheel(-120, 0.0, NONE);
        assert_eq!(back(&window), 3);
        window.wheel(-60, 0.0, NONE);
        assert_eq!(back(&window), 3);
        window.wheel(-60, 0.0, NONE);
        assert_eq!(back(&window), 6);
        // A touchpad slides by lines of 21 pixels.
        window.wheel(0, 42.0, NONE);
        assert_eq!(back(&window), 4);
        // Typing shows the end again.
        window.types(b"x");
        assert_eq!((back(&window), sent(&mut programs, 0)), (0, b"x".to_vec()));

        // On the other screen the wheel is the arrow keys, in the mode
        // the program set them to.
        written(&mut window, &mut programs, 0, b"\x1b[?1049h");
        window.wheel(120, 0.0, NONE);
        assert_eq!(sent(&mut programs, 0), b"\x1b[B\x1b[B\x1b[B");
        written(&mut window, &mut programs, 0, b"\x1b[?1h");
        window.wheel(-120, 0.0, NONE);
        assert_eq!(sent(&mut programs, 0), b"\x1bOA\x1bOA\x1bOA");
        // A program that asked for the mouse is told of the wheel and
        // the buttons, and Shift gives them back to the terminal.
        written(&mut window, &mut programs, 0, b"\x1b[?1000h\x1b[?1006h");
        window.moved((12.0 + 8.0 * 4.0, 45.0 + 21.0 * 2.0), NONE);
        window.wheel(120, 0.0, NONE);
        assert_eq!(sent(&mut programs, 0), b"\x1b[<65;5;3M");
        assert_eq!(click(&mut window, LEFT, (12.0, 45.0)), [None, None]);
        assert_eq!(sent(&mut programs, 0), b"\x1b[<0;1;1M\x1b[<0;1;1m");
        window.button(LEFT, true, (1, 0), SHIFT);
        window.button(LEFT, false, (2, 0), SHIFT);
        assert_eq!(sent(&mut programs, 0), b"");
    }

    #[test]
    fn the_scroll_bars_thumb_is_dragged_to_what_is_kept() {
        let (mut window, mut programs) = window(1, None);
        let x = f64::from(window.size.0 - 4);
        // Nothing kept: the ground beside the text is the text's.
        assert_eq!(click(&mut window, LEFT, (x, 100.0)), [None, None]);
        assert!(window.tabs()[0].screen().selection.is_none());
        let lines = lines_of(100);
        written(&mut window, &mut programs, 0, lines.as_bytes());
        let back = |window: &Window| window.tabs()[0].screen().grid().display_offset();
        let kept = window.tabs()[0].screen().grid().history_size();
        assert_eq!(kept, 77);
        // A press at the track's top brings the thumb there: all the
        // way back. Dragged to the track's end, it shows the end.
        window.moved((x, 36.0), NONE);
        window.button(LEFT, true, (1, 0), NONE);
        assert_eq!(back(&window), kept);
        window.moved((x, f64::from(window.size.1)), NONE);
        assert_eq!(back(&window), 0);
        window.moved((x, 300.0), NONE);
        assert!(back(&window) > 0 && back(&window) < kept);
        window.button(LEFT, false, (2, 0), NONE);
        assert_eq!(line_of(&window.tabs()[0], 22), "line 99");
    }

    #[test]
    fn the_pointer_is_the_beam_over_text_a_drag_would_select_and_the_arrow_elsewhere() {
        use crate::desktop::Pointing;

        let (mut window, mut programs) = window(2, None);
        let lines = lines_of(100);
        written(&mut window, &mut programs, 0, lines.as_bytes());
        let (text, tabs) = ((100.0, 200.0), (100.0, 10.0));
        let bar = (f64::from(window.size.0 - 4), 200.0);
        window.entered(text, NONE);
        assert_eq!(window.pointing(NONE), Pointing::Beam);
        // Over the tabs and the scroll bar, the arrow.
        window.moved(tabs, NONE);
        assert_eq!(window.pointing(NONE), Pointing::Arrow);
        window.moved(bar, NONE);
        assert_eq!(window.pointing(NONE), Pointing::Arrow);
        // While text is selected the beam stays, wherever the pointer
        // is dragged to; a tab that is held is carried with the arrow.
        window.moved(text, NONE);
        window.button(LEFT, true, (1, 0), NONE);
        window.moved(tabs, NONE);
        assert_eq!(window.pointing(NONE), Pointing::Beam);
        window.button(LEFT, false, (2, 0), NONE);
        assert_eq!(window.pointing(NONE), Pointing::Arrow);
        window.button(LEFT, true, (3, 0), NONE);
        window.moved(text, NONE);
        assert_eq!(window.pointing(NONE), Pointing::Arrow);
        window.button(LEFT, false, (4, 0), NONE);
        assert_eq!(window.pointing(NONE), Pointing::Beam);
        // A program that asked for the mouse gets the arrow over its
        // text, and Shift, which gives the mouse back to the terminal,
        // the beam.
        written(&mut window, &mut programs, 0, b"\x1b[?1000h\x1b[?1006h");
        assert_eq!(window.pointing(NONE), Pointing::Arrow);
        assert_eq!(window.pointing(SHIFT), Pointing::Beam);
    }

    #[test]
    fn a_paste_goes_to_the_tab_it_was_asked_for() {
        let (mut window, mut programs) = window(2, None);
        written(&mut window, &mut programs, 1, b"\x1b[?2004h");
        window.pasted(101, "ls\n");
        assert_eq!(sent(&mut programs, 1), b"\x1b[200~ls\r\x1b[201~");
        window.pasted(100, "pwd");
        assert_eq!(sent(&mut programs, 0), b"pwd");
        // A tab that closed meanwhile gets nothing, and nobody else.
        window.pasted(555, "rm");
        assert_eq!((sent(&mut programs, 0), sent(&mut programs, 1)), (Vec::new(), Vec::new()));
    }

    #[test]
    fn a_bell_asks_for_the_person_only_while_the_window_has_not_the_keyboard() {
        let (mut window, mut programs) = window(2, None);
        written(&mut window, &mut programs, 1, b"\x07");
        assert!(!window.rang);
        window.active = false;
        written(&mut window, &mut programs, 1, b"\x07");
        assert!(window.rang);
    }

    #[test]
    fn the_button_shows_the_front_tab_s_progress_or_else_another_s() {
        let (mut window, mut programs) = window(2, None);
        written(&mut window, &mut programs, 1, b"\x1b]9;4;1;20\x07");
        assert_eq!(window.progress(), (Progress::Normal, 200));
        written(&mut window, &mut programs, 0, b"\x1b]9;4;2;70\x07");
        assert_eq!(window.progress(), (Progress::Failed, 700));
    }
}
