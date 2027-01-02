// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window's menu: what the person can have windowd do with one window
//! (windowd(1), THE WINDOW'S MENU).
//!
//! It is the same menu wherever it is opened from: the right button on the
//! title bar, Alt+Space, the window's program, or desktopd for a window of
//! its taskbar. What cannot be done now is dimmed.
//!
//! Three of its lines open another menu beside it: the layouts, which is
//! the picker a maximize button shows ([`crate::picker`]), the desktops of
//! the window's screen, and the other screens. One is open at a time. It
//! opens once the pointer has rested [`OPENS_NS`] on the line, so that a
//! pointer on its way over the lines, or across them to the menu beside,
//! opens and closes nothing; a press, Right and Enter open it at once.
//!
//! A [`WindowMenu`] is told the pointer and the keys by the manager
//! ([`crate::manager`]), which does what is [`Chosen`]: the menu itself
//! changes no window, and [`act`] does what needs no hold of the manager's.

mod acts;
mod lines;

use input::abi::{
    KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESC, KEY_HOME, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_SPACE,
    KEY_TAB, KEY_UP,
};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::{Canvas, Rect};

pub use acts::act;
use lines::{DESKTOPS, Item, Lines, Opens, SCREENS, desktops, lines, screens, tab_lines};
pub use lines::{Does, LAYOUTS};

use crate::look::Dress;
use crate::manager::Showing;
use crate::panel::{self, Panel, Row};
use crate::picker::{Picker, Pressed as InPicker};
use crate::picture::{On, Picture};
use crate::scene::Over;
use crate::shell::Shell;
use crate::windows::Framed;
use crate::windows::layouts::Layout;
use crate::windows::zones::Zone;

/// How long the pointer rests on a line before the menu that the line
/// opens comes, or the one that another line opened goes.
const OPENS_NS: u64 = 200_000_000;

/// What the person chose in the menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Chosen {
    /// A line.
    Line(Does),
    /// A zone of a layout, for the screen of this name.
    Zone(String, (Layout, Zone)),
}

/// What a key did to the menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Pressed {
    /// It stays, and may show another thing.
    Stays,
    /// It is to go, with nothing chosen.
    Closes,
    /// Something is chosen.
    Chose(Chosen),
}

/// A menu of lines.
#[derive(Debug)]
struct Level {
    panel: Panel,
    items: Vec<Item>,
}

/// The menu a line opened.
#[derive(Debug)]
enum Beside {
    Lines(&'static str, Level),
    Layouts(Picker),
}

/// A window's menu, as it shows.
#[derive(Debug)]
pub struct WindowMenu {
    window: Window,
    /// What the screen reader calls it.
    name: &'static str,
    /// Whether the window was minimized as the menu opened.
    minimized: bool,
    /// The name of the screen the window is on.
    screen: String,
    /// The screen the menu shows on.
    on: On,
    main: Level,
    /// The menu that is open beside it, and the line that opened it.
    beside: Option<(usize, Beside)>,
    /// Whether the keys are in that one.
    in_beside: bool,
    /// The line of the main menu the pointer has come to, which is not the
    /// one whose menu is open, and since when it rests there: the time is
    /// not known until [`WindowMenu::stamp`].
    rests: Option<(usize, Option<u64>)>,
    /// Both menus, while two show.
    picture: Option<Picture>,
}

/// The rows of `lines`, and what each is for.
fn apart(lines: Lines) -> (Vec<Item>, Vec<Row>) {
    lines.into_iter().unzip()
}

impl Level {
    /// Where the row `row` lies on the desktop.
    fn area_of(&self, row: usize) -> Rectangle<i32, Logical> {
        let area = self.panel.rows().nth(row).and_then(|(_, area)| area);
        area.unwrap_or_else(|| self.panel.area())
    }

    /// What the line at the place `at` does, if it does something and is
    /// not off.
    fn does_at(&self, at: Point<f64, Logical>) -> Option<Does> {
        self.does(self.panel.row_at(at)?)
    }

    fn does(&self, row: usize) -> Option<Does> {
        match self.items.get(row)? {
            Item::Does(does) => Some(does.clone()),
            Item::Opens(_) | Item::Gap => None,
        }
    }

    fn opens(&self, row: usize) -> Option<Opens> {
        match self.items.get(row)? {
            Item::Opens(which) => Some(*which),
            Item::Does(_) | Item::Gap => None,
        }
    }
}

impl WindowMenu {
    /// The menu of `window` with its corner at `at`, whole on the screen
    /// there. A place that a panel of the desktop's own has kept free of
    /// windows is the panel's: the menu goes over the panel then.
    pub fn open(shell: &Shell, window: Window, at: Point<i32, Logical>) -> Option<WindowMenu> {
        let lines = lines(shell, shell.windows.framed(&window)?);
        WindowMenu::with("Window menu", lines, shell, window, at)
    }

    /// The menu of the tab of `window`, as [`WindowMenu::open`] places one.
    pub fn of_tab(shell: &Shell, window: Window, at: Point<i32, Logical>) -> Option<WindowMenu> {
        WindowMenu::with("Tab menu", tab_lines(shell, &window), shell, window, at)
    }

    fn with(
        name: &'static str,
        lines: Lines,
        shell: &Shell,
        window: Window,
        at: Point<i32, Logical>,
    ) -> Option<WindowMenu> {
        let framed = shell.windows.framed(&window)?;
        let (work, zoom) = shell.windows.on_at(at.to_f64());
        let area = if work.contains(at) { work } else { shell.windows.screen_at(at.to_f64()) };
        let on = (area, zoom);
        let dress = shell.windows.dress();
        let (items, rows) = apart(lines);
        let panel = Panel::menu(dress, rows, at, on);
        Some(WindowMenu {
            minimized: framed.minimized(),
            screen: framed.screen().to_owned(),
            window,
            name,
            on,
            main: Level { panel, items },
            beside: None,
            in_beside: false,
            rests: None,
            picture: None,
        })
    }

    /// The window it is the menu of.
    pub fn window(&self) -> &Window {
        &self.window
    }

    /// Whether the window is still there as the menu has it: a window that
    /// was minimized since, or came back, takes its menu with it.
    pub fn stands(&self, shell: &Shell) -> bool {
        let framed = shell.windows.framed(&self.window);
        framed.is_some_and(|framed| {
            framed.minimized() == self.minimized && framed.screen() == self.screen
        })
    }

    /// The menu the keys are in, as the screen reader is told of it.
    pub fn reads(&self) -> Showing<'_> {
        match &self.beside {
            Some((_, Beside::Lines(name, level))) if self.in_beside => {
                Showing::Menu(&level.panel, name, None)
            }
            Some((_, Beside::Layouts(picker))) if self.in_beside => Showing::Picker(picker),
            beside => {
                let open = beside.as_ref().map(|(row, _)| *row);
                Showing::Menu(&self.main.panel, self.name, open)
            }
        }
    }

    /// Whether a line has its own menu open.
    #[cfg(test)]
    pub fn is_open_beside(&self) -> bool {
        self.beside.is_some()
    }

    /// What shows, and where.
    pub fn over(&self) -> Over<'_> {
        let alone = self.main.panel.over();
        self.picture.as_ref().map_or(alone, |picture| Over { picture, ..alone })
    }

    /// Whether the place `at` is on the menu, or on the one beside it.
    pub fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.main.panel.holds(at) || self.on_beside(at)
    }

    fn on_beside(&self, at: Point<f64, Logical>) -> bool {
        match &self.beside {
            Some((_, Beside::Lines(_, level))) => level.panel.holds(at),
            Some((_, Beside::Layouts(picker))) => picker.area().to_f64().contains(at),
            None => false,
        }
    }

    /// Draws both menus into one picture, if two show.
    fn compose(&mut self) {
        let Some((_, beside)) = &self.beside else {
            self.picture = None;
            return;
        };
        let over = match beside {
            Beside::Lines(_, level) => level.panel.over(),
            Beside::Layouts(picker) => picker.over(),
        };
        let main = self.main.panel.over();
        let zoom = self.on.1;
        let by = over.at - main.at;
        let moved = over.picture.rect().moved(zoom.pixels(by.x), zoom.pixels(by.y));
        let own = main.picture.rect();
        let (x, y) = (own.x.min(moved.x), own.y.min(moved.y));
        let (right, bottom) = (own.right().max(moved.right()), own.bottom().max(moved.bottom()));
        let all = Rect::new(x, y, right - x, bottom - y);
        let picture = self.picture.get_or_insert_default();
        picture.draw(zoom, all, |canvas: &mut Canvas<'_>| {
            canvas.clear();
            canvas.lay(own, &main.picture.pixels());
            canvas.lay(moved, &over.picture.pixels());
        });
    }

    /// Opens the menu the line `row` opens, and has the keys go there if
    /// `keyed`. Returns whether the line opens one.
    fn open_beside(&mut self, shell: &Shell, row: usize, keyed: bool) -> bool {
        let (Some(which), Some(framed)) =
            (self.main.opens(row), shell.windows.framed(&self.window))
        else {
            return false;
        };
        let dress = shell.windows.dress();
        self.rests = None;
        self.main.panel.choose(dress, Some(row));
        let from = (self.main.panel.area(), self.main.area_of(row));
        let menu = |name, lines| {
            let (items, rows) = apart(lines);
            let mut panel = Panel::beside(dress, rows, from, self.on);
            if keyed {
                panel.step(dress, false);
            }
            Beside::Lines(name, Level { panel, items })
        };
        let beside = match which {
            Opens::Desktops => menu(DESKTOPS, desktops(shell, framed)),
            Opens::Screens => menu(SCREENS, screens(shell, framed.screen())),
            Opens::Layouts => Beside::Layouts(self.layouts(shell, framed, from, keyed)),
        };
        self.beside = Some((row, beside));
        self.in_beside = keyed;
        self.compose();
        true
    }

    /// The picker of the layouts the screen of `framed` offers, beside the
    /// box and the line `from`, which may be on another.
    fn layouts(
        &self,
        shell: &Shell,
        framed: &Framed,
        from: (Rectangle<i32, Logical>, Rectangle<i32, Logical>),
        keyed: bool,
    ) -> Picker {
        let dress = shell.windows.dress();
        let middle = framed.frame().loc + framed.frame().size.downscale(2).to_point();
        let (work, _) = shell.windows.on_at(middle.to_f64());
        let mut picker = Picker::under(dress, LAYOUTS, from.1, (work, self.on.1));
        picker.move_to(panel::beside(picker.area().size, from.0, from.1, self.on.0));
        if keyed { picker.keyed(dress) } else { picker }
    }

    /// Closes the menu that is open beside this one.
    fn close_beside(&mut self) {
        (self.beside, self.in_beside, self.rests) = (None, false, None);
        self.compose();
    }

    /// The pointer moved to `at`. Returns whether the menu shows another
    /// thing.
    pub fn motion(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let mut changed = false;
        if self.on_beside(at) {
            let Some((row, beside)) = &mut self.beside else { return false };
            // The lines the pointer crossed on its way here are not chosen.
            changed |= self.main.panel.choose(dress, Some(*row));
            (self.rests, self.in_beside) = (None, true);
            changed |= match beside {
                Beside::Layouts(picker) => picker.point(dress, at),
                Beside::Lines(_, level) => {
                    let row = level.panel.row_at(at);
                    row.is_some() && level.panel.choose(dress, row)
                }
            };
        } else if let Some(row) = self.main.panel.row_at(at) {
            // The pointer chooses the line it comes to, and leaves the
            // keys' choice when it is on none.
            changed |= self.main.panel.choose(dress, Some(row));
            self.in_beside = false;
            let open = self.beside.as_ref().map(|(row, _)| *row);
            let changes = open != Some(row) && (open.is_some() || self.main.opens(row).is_some());
            if !changes {
                self.rests = None;
            } else if self.rests.is_none_or(|(rests, _)| rests != row) {
                self.rests = Some((row, None));
            }
        } else {
            self.rests = None;
        }
        if changed {
            self.compose();
        }
        changed
    }

    /// The motion that was told last was at `time_ns`.
    pub fn stamp(&mut self, time_ns: u64) {
        if let Some((_, since @ None)) = &mut self.rests {
            *since = Some(time_ns);
        }
    }

    /// When the pointer has rested on a line for long enough, on the
    /// monotonic clock.
    pub fn due(&self) -> Option<u64> {
        let (_, since) = self.rests?;
        Some(since?.saturating_add(OPENS_NS))
    }

    /// It is `now_ns`: the menu that the line under the pointer opens
    /// opens, or the one another line opened closes. Returns whether
    /// either did.
    pub fn tick(&mut self, shell: &Shell, now_ns: u64) -> bool {
        let Some((row, _)) = self.rests.filter(|_| self.due().is_some_and(|due| due <= now_ns))
        else {
            return false;
        };
        if !self.open_beside(shell, row, false) {
            self.close_beside();
        }
        true
    }

    /// A button went down at `at`, which is on the menu: a line that opens
    /// another menu opens it. What is chosen is so as the button goes up.
    pub fn press(&mut self, shell: &Shell, at: Point<f64, Logical>) {
        self.motion(shell.windows.dress(), at);
        if self.on_beside(at) {
            return;
        }
        let open = self.beside.as_ref().map(|(row, _)| *row);
        if let Some(row) = self.main.panel.row_at(at).filter(|row| Some(*row) != open) {
            self.open_beside(shell, row, false);
        }
    }

    /// The left button went up at `at`: what that chooses.
    pub fn release(&self, at: Point<f64, Logical>) -> Option<Chosen> {
        match &self.beside {
            Some((_, Beside::Layouts(picker))) if picker.area().to_f64().contains(at) => {
                Some(Chosen::Zone(self.screen.clone(), picker.zone_at(at)?))
            }
            Some((_, Beside::Lines(_, level))) if level.panel.holds(at) => {
                level.does_at(at).map(Chosen::Line)
            }
            _ => self.main.does_at(at).map(Chosen::Line),
        }
    }

    /// The key `code` went down, which types `letter`, with Shift held or
    /// not.
    pub fn key(&mut self, shell: &Shell, code: u16, letter: Option<char>, shift: bool) -> Pressed {
        let dress = shell.windows.dress();
        self.rests = None;
        if let Some((_, Beside::Layouts(picker))) = self.beside.as_mut().filter(|_| self.in_beside)
        {
            match picker.key(dress, code) {
                InPicker::Stays => self.compose(),
                InPicker::Closes => self.close_beside(),
                InPicker::Chose(layout, zone) => {
                    return Pressed::Chose(Chosen::Zone(self.screen.clone(), (layout, zone)));
                }
            }
            return Pressed::Stays;
        }
        let alone = self.beside.is_none();
        let level = match &mut self.beside {
            Some((_, Beside::Lines(_, level))) if self.in_beside => level,
            _ => &mut self.main,
        };
        let chosen = level.panel.chosen();
        match (code, letter) {
            (KEY_UP, _) => level.panel.step(dress, true),
            (KEY_DOWN, _) => level.panel.step(dress, false),
            (KEY_TAB, _) => level.panel.step(dress, shift),
            (KEY_HOME, _) => level.panel.go_to_end(dress, false),
            (KEY_END, _) => level.panel.go_to_end(dress, true),
            (KEY_ENTER | KEY_KPENTER | KEY_SPACE, _) => {
                let Some(row) = chosen else { return Pressed::Stays };
                if let Some(does) = level.does(row) {
                    return Pressed::Chose(Chosen::Line(does));
                }
                self.open_beside(shell, row, true);
            }
            (KEY_RIGHT, _) => {
                if let Some(row) = chosen.filter(|_| !self.in_beside) {
                    self.open_beside(shell, row, true);
                }
            }
            (KEY_ESC, _) if alone => return Pressed::Closes,
            (KEY_LEFT | KEY_ESC, _) => self.close_beside(),
            (_, Some(letter)) => level.panel.step_to_letter(dress, letter),
            _ => {}
        }
        self.close_other();
        self.compose();
        Pressed::Stays
    }

    /// Closes the menu beside this one once the keys chose another line than
    /// the one that opened it.
    fn close_other(&mut self) {
        let open = self.beside.as_ref().map(|(row, _)| *row);
        if open.is_some() && open != self.main.panel.chosen() {
            self.close_beside();
        }
    }
}
