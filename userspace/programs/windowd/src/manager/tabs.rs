// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does to a bar of tabs: it turns the frame to a tab,
//! closes one, asks for a new one, scrolls the bar, and takes a tab in hand.
//!
//! A tab that is held and moved along its own bar goes to the place where a
//! line shows. Off the bar it goes along as a small label, with the outline
//! of the window it makes where it is let go; over the bar of another frame
//! of its group the line shows there. Nothing changes before the button goes
//! up, so Esc, and the end of the program, have nothing to put back.
//!
//! The only tab of a frame is its title bar: held, it moves the window. Over
//! the bar of another frame of its group the window stays where it is, and
//! the tab goes in there as any other does.
//!
//! The windows may change while a tab is held. So what is under the pointer
//! is looked for again as the button goes up, and a hold whose window left
//! its frame ends ([`TabHold::stands`]).

use input::abi::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Size};
use window_frame::tabs::{self, Row, Tab, TabPart};
use window_frame::{Canvas, Part, Rect};

use super::{Hold, Manager, SLOP, apart, close};
use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;
use crate::shell::Shell;
use crate::tabs_protocol;
use crate::window_menu::WindowMenu;
use crate::windows::tabs::Touch;
use crate::windows::{Framed, Under};

/// How many rows of the desktop a wheel or a finger scrolls for the bar to
/// scroll by one tab: a notch of a wheel is as many.
const TAB_ROWS: f64 = 45.0;

/// How many characters of a tab's title its tip shows at the most.
const TIP_MOST: usize = 80;

/// A button that is down on a bar of tabs.
#[derive(Debug)]
pub(super) struct TabHold {
    /// The window whose tab it is on, or the one in front of the frame.
    window: Window,
    part: TabPart,
    pub(super) code: u16,
    pressed: Point<f64, Logical>,
    carried: Option<Carried>,
}

/// Where the tab in hand goes if it is let go now.
#[derive(Debug, Clone, PartialEq)]
enum To {
    /// To this place of the bar of the frame that shows `front`, where a line
    /// says so. The label shows too, but over its own bar, which has the tab.
    Bar { front: Window, place: usize, label: bool },
    /// To a window of its own, with its frame's corner there.
    Own(Point<i32, Logical>),
}

/// A tab that follows the pointer.
#[derive(Debug)]
struct Carried {
    /// Where in the tab the pointer has hold of it, and how large the window
    /// is that it makes.
    grip: Point<f64, Logical>,
    size: Size<i32, Logical>,
    to: To,
    pictures: Pictures,
}

/// The label of a tab in hand and the outline of its window, for one screen.
#[derive(Debug)]
struct Pictures {
    on: On,
    at: Point<i32, Logical>,
    label: Picture,
    /// The outline's top, bottom, left and right.
    outline: [Picture; 4],
}

impl Pictures {
    fn new(
        dress: &Dress,
        framed: &Framed,
        size: Size<i32, Logical>,
        mirrored: bool,
        on: On,
    ) -> Pictures {
        let zoom = on.1;
        let (theme, letters) = (dress.theme.zoomed(zoom), &*dress.letters);
        let title = framed.title_shown();
        let its = Tab { title: &title, edited: framed.edited() };
        let icon = framed.icon_at(theme.tabs.icon_side);
        let (width, height) = tabs::label_size(&theme, letters, its);
        let label = Picture::of(zoom, Rect::new(0, 0, width, height), |canvas| {
            tabs::label(&theme, letters, its, icon.as_deref(), mirrored, canvas);
        });
        let line = tabs::outline_width(&theme);
        let (width, height) = zoom.size((size.w, size.h));
        let strips = [
            Rect::new(0, 0, width, line),
            Rect::new(0, height - line, width, line),
            Rect::new(0, line, line, height - 2 * line),
            Rect::new(width - line, line, line, height - 2 * line),
        ];
        let outline = strips.map(|strip| {
            let draw = |canvas: &mut Canvas<'_>| tabs::outline(&theme, (width, height), canvas);
            Picture::of(zoom, strip, draw)
        });
        Pictures { on, at: Point::default(), label, outline }
    }
}

/// Where in a bar of tabs the tab of `window` would go at `at`, if that is on
/// one it may go into, and the row of the desktop below that bar. A bar
/// reaches over the whole of its title bar, and a frame of the group with one
/// window and no bar takes a tab too, after its own where the program draws
/// in the title bar and no line can show.
fn bar_under(shell: &Shell, window: &Window, at: Point<f64, Logical>) -> Option<(To, i32)> {
    // A window that follows the pointer lies over the others.
    let alone = shell.windows.tabs_of(window).len() == 1;
    let among = shell.windows.stacked();
    let among = among.filter(|framed| !alone || shell.windows.root(&framed.window) != *window);
    let under = shell.windows.under_among(among, at);
    let framed = shell.windows.framed(under.window()?)?;
    let within = (at - framed.at().to_f64()).to_i32_floor::<i32>();
    let own = shell.windows.tabs_of(window).contains(&framed.window);
    if !(own || shell.windows.may_join(window, &framed.window))
        || !(0..framed.layout().bar_rows()).contains(&within.y)
    {
        return None;
    }
    let layout = framed.layout();
    let laid = layout.tabs.or_else(|| {
        // The bar it gets for the line.
        let mirrored = shell.windows.tabs_mirrored();
        let row = Row { count: 1, front: 0, first: 0, plus: false, mirrored };
        layout.with_tabs(&shell.windows.dress().theme, Some(row)).tabs
    });
    let place = laid.map_or(1, |laid| laid.place_at(within.x));
    let to = To::Bar { front: framed.window.clone(), place, label: !own || laid.is_none() };
    Some((to, framed.at().y + layout.bar_rows()))
}

/// The hold of the only tab of the frame of `window`, for a press on `part`
/// that takes that by it.
pub(super) fn only(
    window: &Window,
    part: Part,
    press: (u16, Point<f64, Logical>),
) -> Option<Box<TabHold>> {
    let Part::Tab(part) = part else { return None };
    Some(Box::new(TabHold::new(window.clone(), part, press)))
}

impl TabHold {
    /// Whether what it holds is still there.
    pub(super) fn stands(&self, shell: &Shell) -> bool {
        let there = shell.windows.framed(&self.window).is_some_and(|framed| !framed.minimized());
        there && (self.carried.is_none() || shell.windows.tabs_of(&self.window).len() > 1)
    }

    /// Whether a tab follows the pointer.
    pub(super) fn carries(&self) -> bool {
        self.carried.is_some()
    }

    /// What shows of the tab in hand, from the front to the back.
    pub(super) fn overs(&self) -> Vec<Over<'_>> {
        let Some(Carried { to, pictures, .. }) = &self.carried else { return Vec::new() };
        let mut overs = vec![Over { at: pictures.at, picture: &pictures.label }];
        match to {
            To::Bar { label: true, .. } => {}
            To::Bar { .. } => overs.clear(),
            To::Own(corner) => {
                overs.extend(pictures.outline.iter().map(|picture| Over { at: *corner, picture }));
            }
        }
        overs
    }

    /// The pointer moved to `at`.
    pub(super) fn motion(&mut self, shell: &mut Shell, at: Point<f64, Logical>) {
        let follows = self.code == BTN_LEFT && matches!(self.part, TabPart::Tab(_));
        if !follows || (self.carried.is_none() && apart(self.pressed, at) < SLOP) {
            return;
        }
        let Some(framed) = shell.windows.framed(&self.window) else { return };
        let within = self.pressed - framed.at().to_f64();
        self.carry(shell, at, within, bar_under(shell, &self.window, at));
    }

    /// The window of the tab, the only one of its frame, is moved by it, the
    /// pointer at `grip` in the frame's box and at `at`. Returns whether that
    /// is over tabs it goes among: the window stays where it is then, under
    /// their frame.
    pub(super) fn over_tabs(
        &mut self,
        shell: &mut Shell,
        at: Point<f64, Logical>,
        grip: Point<f64, Logical>,
    ) -> bool {
        let bar = bar_under(shell, &self.window, at);
        let raised = match &bar {
            Some((To::Bar { front, .. }, _)) => Some(front),
            _ => self.carried.take().is_some().then_some(&self.window),
        };
        if let Some(raised) = raised {
            shell.windows.raise_family(raised);
        }
        let over = bar.is_some();
        if over {
            self.carry(shell, at, grip, bar);
        }
        over
    }

    /// The tab follows the pointer to `at`, and goes to the bar `bar` or to a
    /// window of its own. `within` is where in the frame's box it was taken.
    fn carry(
        &mut self,
        shell: &mut Shell,
        at: Point<f64, Logical>,
        within: Point<f64, Logical>,
        bar: Option<(To, i32)>,
    ) {
        let Some(framed) = shell.windows.framed(&self.window) else { return };
        let on = shell.windows.on_at(at);
        let (grip, size) = match &self.carried {
            Some(carried) => (carried.grip, carried.size),
            None => {
                let laid = framed.layout().tabs;
                let tab = laid.zip(self.part.tab()).and_then(|(laid, tab)| laid.tab(tab));
                let corner = tab.map_or_default(|tab| Point::from((tab.x, tab.y)));
                let size = framed.free_size().unwrap_or(framed.frame().size);
                (within - corner.to_f64(), size)
            }
        };
        let mut corner = (at - grip).to_i32_round();
        let to = match bar {
            Some((to, below)) => {
                // The line shows above it.
                corner.y = below;
                to
            }
            None => {
                // Its tab is the first of the new window's bar, under the
                // pointer as it is now.
                let first = Point::from((framed.layout().icon.x, 0)).to_f64();
                To::Own((at - grip - first).to_i32_round())
            }
        };
        let kept = self.carried.take().map(|carried| carried.pictures);
        let mut pictures = kept.filter(|pictures| pictures.on == on).unwrap_or_else(|| {
            let mirrored = shell.windows.tabs_mirrored();
            Pictures::new(shell.windows.dress(), framed, size, mirrored, on)
        });
        pictures.at = corner;
        self.carried = Some(Carried { grip, size, to, pictures });
        shell.changed.windows = true;
    }

    /// The tab that follows the pointer is let go: it goes where that says.
    pub(super) fn dropped(self, shell: &mut Shell) {
        let TabHold { window, carried, .. } = self;
        match carried.map(|carried| carried.to) {
            Some(To::Bar { front, place, .. }) => {
                if shell.windows.tabs_of(&front).contains(&window) {
                    shell.windows.reorder_tab(&window, place);
                } else {
                    shell.tab_in(&window, &front, Some(place));
                    shell.focus(Some(&window));
                }
            }
            Some(To::Own(corner)) => {
                shell.move_tab_out(&window, Some(corner));
                shell.focus(Some(&window));
            }
            None => {}
        }
    }

    /// What the bar of the frame that shows a window has to show of the hold,
    /// with the pointer over `under`.
    fn touch(&self, shell: &Shell, under: &Under) -> Option<(Window, Touch)> {
        match self.carried.as_ref().map(|carried| &carried.to) {
            Some(To::Bar { front: frame, place, .. }) => {
                let tabs = shell.windows.tabs_of(frame);
                let in_hand = tabs.iter().position(|tab| *tab == self.window);
                let touch = Touch { place: Some(*place), in_hand, ..Touch::default() };
                Some((frame.clone(), touch))
            }
            Some(To::Own(_)) => {
                let front = shell.windows.front_tab(&self.window);
                let tabs = shell.windows.tabs_of(&self.window);
                let in_hand = tabs.iter().position(|tab| *tab == self.window);
                Some((front.clone(), Touch { in_hand, ..Touch::default() }))
            }
            None => {
                let (frame, part) = part_under(under)?;
                let same = part == self.part && *frame == *shell.windows.front_tab(&self.window);
                let held = same.then_some(part);
                Some((frame.clone(), Touch { lit: held, pressed: held, ..Touch::default() }))
            }
        }
    }
}

/// The part of a bar of tabs that `under` is, and the window in front of its
/// frame.
fn part_under(under: &Under) -> Option<(&Window, TabPart)> {
    match under {
        Under::Part { window, part: Part::Tab(part) } => Some((window, *part)),
        _ => None,
    }
}

impl Manager {
    /// A button went down on the part `part` of the bar of tabs of the frame
    /// that shows `window`, which has the keyboard by now.
    pub(super) fn press_tabs(
        &mut self,
        shell: &mut Shell,
        window: &Window,
        part: TabPart,
        (code, at): (u16, Point<f64, Logical>),
    ) {
        let tab = part.tab().and_then(|tab| shell.windows.tabs_of(window).get(tab).cloned());
        let on_tab = tab.clone().unwrap_or_else(|| window.clone());
        match (code, part) {
            (BTN_RIGHT, _) => match tab {
                Some(tab) => self.tab_menu(shell, tab, at.to_i32_floor()),
                None => self.menu(shell, window.clone(), at.to_i32_floor()),
            },
            (BTN_LEFT, TabPart::Tab(_)) => {
                shell.focus(Some(&on_tab));
                self.hold = Hold::Tab(Box::new(TabHold::new(on_tab, part, (code, at))));
            }
            (BTN_LEFT, _) | (BTN_MIDDLE, TabPart::Tab(_) | TabPart::Close(_)) => {
                self.hold = Hold::Tab(Box::new(TabHold::new(on_tab, part, (code, at))));
            }
            _ => {}
        }
    }

    /// The menu of the tab of `window` shows with its corner at `at`.
    fn tab_menu(&mut self, shell: &mut Shell, window: Window, at: Point<i32, Logical>) {
        if let Some(menu) = WindowMenu::of_tab(shell, window, at) {
            self.hold = Hold::Menu(Box::new(menu));
            shell.changed.windows = true;
        }
    }

    /// The button that is held on a bar of tabs went up at `at`, over
    /// `under`.
    pub(super) fn release_tab(
        &mut self,
        shell: &mut Shell,
        under: &Under,
        at: Point<f64, Logical>,
    ) {
        let Hold::Tab(hold) = &mut self.hold else { return };
        // The windows may be others than when the pointer last moved.
        if hold.carries() {
            hold.motion(shell, at);
        }
        let Hold::Tab(hold) = core::mem::replace(&mut self.hold, Hold::None) else { return };
        shell.changed.windows = true;
        if hold.carries() {
            return hold.dropped(shell);
        }
        let TabHold { window, part, code, .. } = *hold;
        let Some((frame, on)) = part_under(under).filter(|(_, on)| on.tab() == part.tab()) else {
            return;
        };
        if on.tab().is_some_and(|tab| shell.windows.tabs_of(frame).get(tab) != Some(&window)) {
            return;
        }
        match on {
            TabPart::Tab(_) | TabPart::Close(_) if code == BTN_MIDDLE => close(shell, &window),
            _ if on != part => {}
            TabPart::Close(_) => close(shell, &window),
            TabPart::New => {
                tabs_protocol::ask_new_tab(&shell.display, frame);
                if let Some(toplevel) = frame.toplevel() {
                    // The window that opens for it answers the person.
                    shell.brought_to(toplevel.wl_surface());
                }
            }
            TabPart::Earlier => shell.windows.page_tabs(frame, true),
            TabPart::Later => shell.windows.page_tabs(frame, false),
            TabPart::Tab(_) => {}
        }
    }

    /// The wheel or a touchpad scrolls by `rows` of the desktop with the
    /// pointer over `under`. Returns whether that is on a bar of tabs, which
    /// scrolls by whole tabs.
    pub fn scroll_tabs(&mut self, shell: &mut Shell, under: &Under, rows: f64) -> bool {
        let Some((frame, _)) = part_under(under).filter(|_| matches!(self.hold, Hold::None)) else {
            return false;
        };
        self.scrolled += rows / TAB_ROWS;
        let tabs = self.scrolled.trunc();
        self.scrolled -= tabs;
        // A turn of a wheel is a few tabs, and a cast holds what is more.
        shell.windows.scroll_tabs(frame, tabs as i32);
        true
    }

    /// What the bar of tabs that the pointer is on shows for it, over
    /// `under`.
    pub fn on_tabs(&self, shell: &Shell, under: &Under) -> Option<(Window, Touch)> {
        match &self.hold {
            Hold::Tab(hold) => hold.touch(shell, under),
            Hold::Move { tab: Some(hold), .. } if hold.carries() => hold.touch(shell, under),
            Hold::None => {
                let (frame, part) = part_under(under)?;
                Some((frame.clone(), Touch { lit: Some(part), ..Touch::default() }))
            }
            _ => None,
        }
    }

    /// Whether a press on `part` of the frame of `window` is one on its title
    /// bar: the only tab of a frame is a part of that.
    pub(super) fn is_title(shell: &Shell, window: &Window, part: Part) -> bool {
        let alone = shell.windows.tabs_of(window).len() == 1;
        part == Part::Title || (alone && matches!(part, Part::Tab(TabPart::Tab(_))))
    }
}

impl TabHold {
    fn new(window: Window, part: TabPart, (code, pressed): (u16, Point<f64, Logical>)) -> TabHold {
        TabHold { window, part, code, pressed, carried: None }
    }
}

/// `title` as a tip shows it.
fn short(title: &str) -> String {
    match title.char_indices().nth(TIP_MOST) {
        Some((end, _)) => format!("{}\u{2026}", title[..end].trim_end()),
        None => title.to_owned(),
    }
}

/// Where `part` of the bar of tabs of `framed` lies in its frame, and what a
/// tip says of it: the whole title for a tab.
pub(super) fn named(framed: &Framed, part: TabPart) -> Option<(Rect, String)> {
    let (laid, bar) = (framed.layout().tabs?, framed.tab_bar()?);
    Some(match part {
        TabPart::Tab(tab) => (laid.tab(tab)?, short(&bar.tabs().get(tab)?.0)),
        TabPart::Close(tab) => (laid.close(tab)?, "Close tab".to_owned()),
        TabPart::New => (laid.plus()?, "New tab".to_owned()),
        TabPart::Earlier => (laid.arrows()?[0], "Earlier tabs".to_owned()),
        TabPart::Later => (laid.arrows()?[1], "Later tabs".to_owned()),
    })
}
