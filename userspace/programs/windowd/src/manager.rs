// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer and the keys do to the windows themselves: moving
//! and resizing them, their buttons, a window's menu
//! ([`crate::window_menu`]) and the list of windows (ADR 0721), and
//! snapping them to the sides of a screen (ADR 0727).
//!
//! While windowd does any of that, it has a [`Hold`]: the pointer is
//! over no program's surface, as the programs see it, and for a menu,
//! a list and a move or a resize by the keys, the keys reach none
//! either. A hold begins with a press on a frame, a key of windowd's
//! or a program's request to be moved or resized, and ends with the
//! button's release, a choice, Esc, or the window's going.
//!
//! A window dragged by its title bar to an edge of the desktop shows a
//! preview of the side, the part of one or the whole screen it fills
//! when it is let go there; near the top, the snap bar comes down with
//! the layouts ([`crate::snap_bar`]). After a snap, the other windows of
//! the desktop are offered for the zones of the layout that are free
//! ([`crate::offers`]). A pointer that rests on a maximize button is
//! shown the picker of layouts ([`crate::picker`]), to choose a zone for
//! the window from, and Super+Z opens it for the keys. One that rests on
//! another button of a frame is shown the button's name in a tip, which
//! is no hold: the pointer and the keys do what they do without it,
//! and it goes with the first press or key (ADR 0874). What the pointer does
//! to a bar of tabs is in the module `tabs` (ADR 1357).
//!
//! The [`Manager`] is told each press, release, motion and key by the
//! desktop, which then gives the programs what is left for them.
//! Nothing here waits or draws.

mod tabs;

use std::borrow::Cow;

use input::abi::{
    BTN_LEFT, BTN_RIGHT, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESC, KEY_HOME, KEY_KPENTER, KEY_LEFT,
    KEY_PAGEDOWN, KEY_PAGEUP, KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use smithay::desktop::Window;
use smithay::input::keyboard::ModifiersState;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point};
use window_frame::panel::Mark;
use window_frame::tabs::TabPart;
use window_frame::{Button, Edge, Part};

use smithay::utils::Rectangle;

use tabs::TabHold;

use crate::capture::sign::stops_what;
use crate::consent::ForAll;
use crate::drives::HeldBy;
use crate::hints::Hints;
use crate::keys::Ask;
use crate::offers::Offers;
use crate::panel::{Panel, Row};
use crate::picker::{Picker, Pressed, arrow_of};
use crate::pointer::{self, Shape};
use crate::scene::leave_out::Thing;
use crate::scene::{Over, Preview, Shade};
use crate::session_protocol::Listed;
use crate::settings::Settings;
use crate::shake::Shake;
use crate::shell::Shell;
use crate::sign_out::{self, Choice};
use crate::snap_bar::SnapBar;
use crate::stuck::{self, Stuck};
use crate::tips::{self, Tip};
use crate::window_menu::{self, Chosen, Does, WindowMenu};
use crate::windows::desks::Desk;
use crate::windows::layouts::Layout;
use crate::windows::zones::{self, Fills, Then, Zone};
use crate::windows::{Framed, Restore, Split, Under, elevated};

/// How far the pointer moves with a button held on a title bar before
/// the window follows it, and how far apart the two presses of a double
/// click may be.
const SLOP: f64 = 4.0;

/// How long the pointer rests on a button of a frame before what
/// that shows comes: the picker of layouts under a maximize button, a
/// tip with the button's name under another.
const REST_NS: u64 = 500_000_000;

/// How far an arrow key moves a window or its edges, and how far with
/// Ctrl held.
const STEPS: (i32, i32) = (16, 1);

/// How many rows Page Up and Page Down scroll the list of AI clients by.
const PAGE: isize = 4;

/// How many rows the key `code` scrolls a list by that has more rows than
/// show, down for more than none.
fn scroll_key(code: u16) -> Option<isize> {
    Some(match code {
        KEY_UP => -1,
        KEY_DOWN => 1,
        KEY_PAGEUP => -PAGE,
        KEY_PAGEDOWN => PAGE,
        KEY_HOME => isize::MIN,
        KEY_END => isize::MAX,
        _ => return None,
    })
}

/// What a line of the list says for a window without a title.
const UNTITLED: &str = "Window";

/// What a program asked of the window manager.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// To have the pointer move its window, with the button of this
    /// code held.
    Move(Window, u16),
    /// To have the pointer resize its window by an edge, with the
    /// button of this code held.
    Resize(Window, Edge, u16),
    /// The window menu, at a place of the desktop.
    Menu(Window, Point<i32, Logical>),
    /// To have its window closed, which it did not itself: the person
    /// closed the window of a program that does not answer.
    Stuck(Window),
}

/// What windowd has the pointer or the keys for.
#[derive(Debug)]
enum Hold {
    /// Nothing: they are the programs'.
    None,
    /// A button of a frame is held down.
    Button { window: Window, button: Button },
    /// A window is moved by the pointer, with the button `code` held.
    /// `grip` is where in the frame's box the pointer has hold of it,
    /// once it has moved far enough from `pressed` for the window to
    /// follow, and `was` where the window was then. `to` is what it
    /// fills if it is let go where the pointer is, and the area of
    /// that. `tab` is the only tab of its frame, for one that was taken by
    /// that: over the tabs of another frame it is a tab in hand.
    Move {
        window: Window,
        code: u16,
        pressed: Point<f64, Logical>,
        grip: Option<Point<f64, Logical>>,
        was: Option<Restore>,
        to: Option<(Fills, Rectangle<i32, Logical>)>,
        bar: SnapBar,
        shake: Shake,
        tab: Option<Box<TabHold>>,
    },
    /// A window is resized by the pointer, which was at `pressed` when
    /// it began.
    Resize { window: Window, edge: Edge, code: u16, pressed: Point<f64, Logical> },
    /// The pointer, which was at `pressed` when it began, moves where
    /// the zones of a screen meet, by the edge `edge` of a snapped
    /// window.
    Split { split: Split, edge: Edge, code: u16, pressed: Point<f64, Logical> },
    /// A button is down on a bar of tabs, or a tab follows the pointer.
    Tab(Box<TabHold>),
    /// A window's menu shows ([`crate::window_menu`]).
    Menu(Box<WindowMenu>),
    /// The list of windows shows: `listed` is the window of each row
    /// from the row `first` on; the rows before are the battery's. With
    /// `held`, letting go of what it says chooses.
    List { panel: Panel, listed: Vec<Window>, first: usize, held: Option<HeldBy> },
    /// The windows that are not snapped are offered for the free zones
    /// of a layout.
    Offer(Offers),
    /// The picker of layouts shows for `window` on the screen named
    /// `screen`, until a zone is chosen: by the pointer, until it leaves
    /// `around`, the rectangle around the picker and the button it shows
    /// under; opened by the keys, which it then has, with no `around`.
    Picker {
        window: Window,
        screen: String,
        picker: Picker,
        around: Option<Rectangle<i32, Logical>>,
    },
    /// The sign-out sheet shows: `choices` is what each row does
    /// ([`crate::sign_out`]).
    SignOut { panel: Panel, choices: Vec<Option<Choice>> },
    /// The list of what AI clients do now and what apps capture shows
    /// ([`crate::consent`]), over the mark at `mark` if that shows: each of
    /// `does` does that for all clients, each of `stops` stops what the app
    /// of that ID captures, and `drag` scrolls it while the button is down on
    /// it.
    Clients {
        panel: Panel,
        does: Vec<(usize, ForAll)>,
        stops: Vec<(usize, String)>,
        mark: Option<Rectangle<i32, Logical>>,
        drag: Option<Drag>,
    },
    /// The box over a window whose program does not answer shows
    /// ([`crate::stuck`]).
    Stuck(Box<stuck::Sheet>),
    /// The arrow keys move a window, or resize it, from where its
    /// frame's corner was at `start`; `by` is how far they have.
    Keys { window: Window, size: bool, start: Point<i32, Logical>, by: Point<i32, Logical> },
}

/// A button that is down on the list of AI clients: once it has gone far
/// enough it scrolls the list, and its release chooses nothing.
#[derive(Debug, Clone, Copy)]
struct Drag {
    /// Where it went down, and where it was when it last scrolled.
    from: f64,
    last: f64,
    moved: bool,
}

impl Drag {
    fn at(row: f64) -> Drag {
        Drag { from: row, last: row, moved: false }
    }

    /// The pointer is at the row `row`: how many rows down the list that
    /// scrolls it, once it is a drag.
    fn to(&mut self, row: f64) -> Option<f64> {
        self.moved |= (row - self.from).abs() >= SLOP;
        self.moved.then(|| core::mem::replace(&mut self.last, row) - row)
    }
}

/// What windowd shows that has the keys, for the screen reader to be
/// told of ([`crate::reader::own`]).
#[derive(Debug, Clone, Copy)]
pub enum Showing<'a> {
    /// A window's menu, or the one that a line of it opened, with its name
    /// and the row whose own menu is open beside it.
    Menu(&'a Panel, &'static str, Option<usize>),
    /// The picker of layouts, by itself or beside a window's menu.
    Picker(&'a Picker),
    /// The list of windows, with the window of each row from the row
    /// of the number on.
    List(&'a Panel, &'a [Window], usize),
    /// The windows offered for the free zones.
    Offer(&'a Offers),
    /// The sign-out sheet.
    SignOut(&'a Panel),
    /// What AI clients do now.
    Clients(&'a Panel),
    /// The box over a window whose program does not answer.
    Stuck(&'a stuck::Sheet),
}

/// A press on a title bar, which a second makes a double click.
#[derive(Debug)]
struct Click {
    window: Window,
    at: Point<f64, Logical>,
    time_ns: u64,
    /// Whether a title that opens something was pressed, in the window that
    /// the person worked in before: a press on another raises that and does
    /// no more.
    opens: bool,
    /// Whether the button went up again where it went down.
    is_up: bool,
}

/// The window manager's state over the seat.
#[derive(Debug)]
pub struct Manager {
    hold: Hold,
    clicked: Option<Click>,
    /// How long after a press a second makes a double click
    /// (windowd.json(5)).
    pub double_click_ns: u64,
    /// What the renderer knows the preview of a snap by.
    shade: Shade,
    /// The button of a frame the pointer is on with nothing held.
    rest: Option<Rest>,
    /// The tip that names that button.
    tip: Option<Tip>,
    /// How much of a tab a bar of tabs was scrolled since it last did.
    scrolled: f64,
    /// What the hidden windows were told of a show to come.
    hints: Hints,
    /// What the battery is doing, as sessiond says it, for the list's
    /// first line; empty without a battery.
    battery: String,
    /// Whether the snap bar comes down for a window that is dragged
    /// (windowd.json(5), `windows.snap_bar`).
    pub snap_bar: bool,
    /// Whether a window that is shaken has the others minimized
    /// (windowd.json(5), `windows.shake`).
    pub shake: bool,
    /// Whether the pointer that rests on a maximize button opens the
    /// layouts, and whether a snap offers the other windows for the zones
    /// that are free ([`Manager::shows_layouts`]).
    picks: bool,
    assists: bool,
}

/// What of a frame the pointer rests on that has something to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Button(Button),
    /// The pin of a window that is kept on top.
    Pin,
    /// A part of its bar of tabs.
    Tab(TabPart),
}

/// A stay of the pointer on a button of a frame, or on its pin.
#[derive(Debug)]
struct Rest {
    window: Window,
    spot: Spot,
    /// When the pointer came to it, on the monotonic clock.
    since_ns: u64,
    /// Whether what a rest shows was shown for this stay: it is shown
    /// once.
    shown: bool,
}

/// Where `spot` of `framed`'s frame lies on the desktop.
fn on_desktop(framed: &Framed, spot: Spot) -> Rectangle<i32, Logical> {
    let rect = match spot {
        Spot::Button(button) => framed.layout().button(button),
        Spot::Pin => framed.layout().pin().unwrap_or_default(),
        Spot::Tab(part) => tabs::named(framed, part).map_or_default(|(rect, _)| rect),
    };
    Rectangle::new(framed.at() + Point::from((rect.x, rect.y)), (rect.w, rect.h).into())
}

impl Default for Manager {
    fn default() -> Manager {
        let double_click_ns = u64::from(Settings::default().double_click_ms) * 1_000_000;
        let shade = Shade::default();
        Manager {
            hold: Hold::None,
            clicked: None,
            double_click_ns,
            shade,
            rest: None,
            tip: None,
            scrolled: 0.0,
            hints: Hints::default(),
            battery: String::new(),
            snap_bar: Settings::default().snap_bar,
            shake: Settings::default().shake,
            picks: Settings::default().picker,
            assists: Settings::default().assist,
        }
    }
}

/// A button of a window's frame.
pub type OnButton<'a> = Option<(&'a Window, Button)>;

/// How far `one` is from `other`.
fn apart(one: Point<f64, Logical>, other: Point<f64, Logical>) -> f64 {
    (one.x - other.x).hypot(one.y - other.y)
}

impl Manager {
    /// Whether windowd keeps the pointer from the programs now.
    pub fn takes_pointer(&self) -> bool {
        !matches!(self.hold, Hold::None)
    }

    /// Whether windowd keeps the keys from the programs now.
    pub fn takes_keys(&self) -> bool {
        let keys = matches!(
            self.hold,
            Hold::Menu(_)
                | Hold::List { .. }
                | Hold::Keys { .. }
                | Hold::SignOut { .. }
                | Hold::Clients { .. }
                | Hold::Stuck(_)
                | Hold::Picker { around: None, .. }
        );
        keys || self.in_hand().is_some() || self.offers()
    }

    /// The battery is doing what `words` say, empty for no battery: the
    /// list of windows shows them in its first line from when it next
    /// opens.
    pub fn set_battery(&mut self, words: String) {
        self.battery = words;
    }

    /// What the battery is doing, as sessiond last said it.
    pub fn battery(&self) -> &str {
        &self.battery
    }

    /// From now on the pointer that rests on a maximize button opens the
    /// layouts if it `picks`, and a snap offers the other windows for the
    /// zones that are free if it `assists` (windowd.json(5),
    /// `windows.picker` and `windows.assist`). What shows and would not come
    /// any more goes.
    pub fn shows_layouts(&mut self, shell: &mut Shell, picks: bool, assists: bool) {
        (self.picks, self.assists) = (picks, assists);
        let goes = match self.hold {
            Hold::Picker { around: Some(_), .. } => !picks,
            Hold::Offer(_) => !assists,
            _ => false,
        };
        if goes {
            self.let_go(shell);
        }
    }

    /// Whether the windows are offered for a zone now. A key of the
    /// window manager's own asks what it does at any time then, and the
    /// offer goes for it.
    pub fn offers(&self) -> bool {
        matches!(self.hold, Hold::Offer(_))
    }

    /// Where the small picture of each window that is offered goes on
    /// the desktop.
    pub fn picture_places(&self) -> Vec<(Window, Rectangle<i32, Logical>)> {
        match &self.hold {
            Hold::Offer(offers) => offers.picture_places(),
            _ => Vec::new(),
        }
    }

    /// The panel that shows with the keys in it, if one does.
    pub fn showing(&self) -> Option<Showing<'_>> {
        match &self.hold {
            Hold::Menu(menu) => Some(menu.reads()),
            Hold::Picker { picker, around: None, .. } => Some(Showing::Picker(picker)),
            Hold::List { panel, listed, first, .. } => Some(Showing::List(panel, listed, *first)),
            Hold::Offer(offers) => Some(Showing::Offer(offers)),
            Hold::SignOut { panel, .. } => Some(Showing::SignOut(panel)),
            Hold::Clients { panel, .. } => Some(Showing::Clients(panel)),
            Hold::Stuck(sheet) => Some(Showing::Stuck(sheet)),
            _ => None,
        }
    }

    /// Whether a line of the window's menu has its own menu open.
    #[cfg(test)]
    pub fn menu_beside(&self) -> bool {
        matches!(&self.hold, Hold::Menu(menu) if menu.is_open_beside())
    }

    /// Whether a tip shows.
    #[cfg(test)]
    pub fn shows_tip(&self) -> bool {
        self.tip.is_some()
    }

    /// The boxes that show over the windows, from the front to the back: a
    /// panel, the picker, a tip or the tiles of an offer.
    pub fn overs(&self) -> Vec<Over<'_>> {
        let over = match &self.hold {
            Hold::Menu(menu) => Some(menu.over()),
            Hold::List { panel, .. }
            | Hold::SignOut { panel, .. }
            | Hold::Clients { panel, .. } => Some(panel.over()),
            Hold::Offer(offers) => return offers.overs().collect(),
            Hold::Tab(hold) | Hold::Move { tab: Some(hold), .. } if hold.carries() => {
                return hold.overs();
            }
            Hold::Picker { picker, .. } => Some(picker.over()),
            Hold::Move { bar, .. } => bar.over(),
            Hold::Stuck(sheet) => Some(sheet.over()),
            Hold::None => {
                self.tip.as_ref().map(|tip| Over { at: tip.area().loc, picture: tip.picture() })
            }
            _ => None,
        };
        over.into_iter().collect()
    }

    /// What those are to a picture.
    pub fn overs_are(&self) -> Thing {
        match &self.hold {
            Hold::Clients { .. } => Thing::Sign,
            _ => Thing::Box,
        }
    }

    /// The name of the screen that those are cut to, if they are to one.
    pub fn overs_on(&self) -> Option<&str> {
        match &self.hold {
            Hold::Move { bar, .. } if self.in_hand().is_none() => bar.screen(),
            _ => None,
        }
    }

    /// The tab that follows the pointer.
    fn in_hand(&self) -> Option<&TabHold> {
        match &self.hold {
            Hold::Tab(hold) | Hold::Move { tab: Some(hold), .. } => {
                Some(&**hold).filter(|hold| hold.carries())
            }
            _ => None,
        }
    }

    /// The button of a frame `under` is, or its pin, if the pointer has
    /// nothing held: what a pointer there rests on.
    fn rested_on<'a>(&self, under: &'a Under) -> Option<(&'a Window, Spot)> {
        match (&self.hold, under) {
            (Hold::None, Under::Part { window, part: Part::Button(button) }) => {
                Some((window, Spot::Button(*button)))
            }
            (Hold::None, Under::Part { window, part: Part::Pin }) => Some((window, Spot::Pin)),
            (Hold::None, Under::Part { window, part: Part::Tab(part) }) => {
                Some((window, Spot::Tab(*part)))
            }
            _ => None,
        }
    }

    /// The pointer moved, and is over `under` at `time_ns`: it rests
    /// on a button of a frame from when it came to it, with nothing
    /// held. A tip goes when the pointer leaves the button it names.
    pub fn rests(&mut self, shell: &mut Shell, under: &Under, time_ns: u64) {
        match &mut self.hold {
            Hold::Move { window, bar, shake, .. } => {
                bar.stamp(time_ns);
                if shake.stamp(time_ns) && self.shake {
                    shell.shaken(window);
                }
            }
            Hold::Menu(menu) => menu.stamp(time_ns),
            _ => {}
        }
        let on = self.rested_on(under);
        let stays = self.rest.take().filter(|rest| Some((&rest.window, rest.spot)) == on);
        if stays.is_none() {
            self.put_away_tip(shell);
        }
        self.rest = stays.or_else(|| {
            let (window, spot) = on?;
            Some(Rest { window: window.clone(), spot, since_ns: time_ns, shown: false })
        });
    }

    /// The windows changed under a pointer that did not move, which is
    /// now over `under`: a rest on a button that is no longer there is
    /// over, with its tip. None begins: a button that comes under a
    /// still pointer is not asked its name.
    pub fn stays(&mut self, shell: &mut Shell, under: &Under) {
        let on = self.rested_on(under);
        if self.rest.as_ref().is_some_and(|rest| Some((&rest.window, rest.spot)) != on) {
            self.rest = None;
            self.put_away_tip(shell);
        }
    }

    /// When the pointer has rested long enough on a button of a frame
    /// for what that shows to come, on the monotonic clock, if it
    /// rests on one and that did not show yet.
    fn rest_due(&self) -> Option<u64> {
        let rest = self.rest.as_ref().filter(|rest| !rest.shown)?;
        Some(rest.since_ns.saturating_add(REST_NS))
    }

    /// When the window manager next has something to do for the time
    /// that passes: what a rest on a button shows, a hint to a window
    /// the list of windows rests on ([`crate::hints`]), the snap bar's
    /// coming, or what a title opens.
    pub fn due(&self) -> Option<u64> {
        let bar = match &self.hold {
            Hold::Move { bar, .. } => bar.due(),
            Hold::Stuck(sheet) => Some(sheet.due()),
            Hold::Menu(menu) => menu.due(),
            _ => None,
        };
        [self.rest_due(), self.hints.due(), bar, self.title_due()].into_iter().flatten().min()
    }

    /// When a press on a title is known to be no double click's first, if one
    /// may still become that.
    fn title_due(&self) -> Option<u64> {
        let click = self.clicked.as_ref().filter(|click| click.is_up && click.opens)?;
        Some(click.time_ns.saturating_add(self.double_click_ns + 1))
    }

    /// It is `now_ns`: a title that was pressed once opens what it opens.
    /// Returns whether its program was told.
    fn title_tick(&mut self, shell: &mut Shell, now_ns: u64) -> bool {
        if self.title_due().is_none_or(|due| due > now_ns) {
            return false;
        }
        let Some(Click { window, at, .. }) = self.clicked.take() else { return false };
        // The person may have gone elsewhere by the keys.
        let opens = matches!(self.hold, Hold::None) && shell.active() == Some(&window);
        if opens {
            shell.press_title(&window, at);
        }
        opens
    }

    /// It is `now_ns`: the snap bar of a drag comes down or slides on.
    /// Returns whether it shows another thing.
    fn bar_tick(&mut self, shell: &mut Shell, now_ns: u64) -> bool {
        let Hold::Move { to, bar, .. } = &mut self.hold else { return false };
        if !bar.tick(&shell.windows, now_ns) {
            return false;
        }
        *to = would_fill(shell, bar, bar.pointer());
        shell.changed.windows = true;
        true
    }

    /// It is `now_ns`: the menu that the line under the pointer opens comes
    /// beside a window's menu, or goes. Returns whether one did.
    fn menu_tick(&mut self, shell: &mut Shell, now_ns: u64) -> bool {
        let Hold::Menu(menu) = &mut self.hold else { return false };
        let turned = menu.tick(shell, now_ns);
        shell.changed.windows |= turned;
        turned
    }

    /// It is `now_ns`, and the list of windows, or a switch between them
    /// without it, may have opened, closed or moved its selection: the
    /// windows it hints are told, as are those whose hint is due. Returns
    /// whether a program was told.
    pub fn hint(&mut self, shell: &Shell, now_ns: u64) -> bool {
        let selected = match &self.hold {
            Hold::List { panel, listed, first, .. } => {
                panel.chosen().and_then(|row| window_of(listed, *first, row))
            }
            _ => {
                let switched = shell.drives.switch.chosen().or(shell.desktopd.keys.shows());
                // The one that desktopd showed is told no other thing.
                let Some(window) = switched else {
                    return self.hints.closed(shell, shell.active());
                };
                Some(window)
            }
        };
        let canceled = self.hints.selecting(shell, selected, now_ns);
        self.hints.tick(shell, now_ns) || canceled
    }

    /// It is `now_ns`: under the button the pointer has rested on long
    /// enough shows the picker of layouts, if it is a maximize button,
    /// or a tip with the button's name, and a window dragged near the top
    /// long enough has the snap bar come down. A maximize button has nothing
    /// to show where the person turned its picker off. Returns whether any of
    /// that changes what shows, or a program was told of its title.
    pub fn rested(&mut self, shell: &mut Shell, now_ns: u64) -> bool {
        if self.title_tick(shell, now_ns)
            || self.bar_tick(shell, now_ns)
            || self.stuck_tick(shell, now_ns)
            || self.menu_tick(shell, now_ns)
        {
            return true;
        }
        if self.rest_due().is_none_or(|due| due > now_ns) {
            return false;
        }
        let Some(rest) = &mut self.rest else { return false };
        rest.shown = true;
        let opens = rest.spot != Spot::Button(Button::Maximize) || self.picks;
        if !opens || !matches!(self.hold, Hold::None) {
            return false;
        }
        let Some(framed) = shell.windows.framed(&rest.window) else { return false };
        let on = on_desktop(framed, rest.spot);
        let screen = shell.windows.on_at(on.loc.to_f64());
        let shape = framed.layout().shape;
        let dress = shell.windows.dress();
        if rest.spot == Spot::Button(Button::Maximize) {
            let picker = Picker::under(dress, tips::name(Button::Maximize, shape), on, screen);
            let around = Some(on.merge(picker.area()));
            let Some(screen) = shell.windows.screen_name_at(on.loc.to_f64()) else { return false };
            self.hold = Hold::Picker { window: rest.window.clone(), screen, picker, around };
        } else {
            let name: Cow<'static, str> = match rest.spot {
                Spot::Button(button) => tips::name(button, shape).into(),
                Spot::Pin => tips::KEPT.into(),
                Spot::Tab(part) => {
                    let Some((_, title)) = tabs::named(framed, part) else { return false };
                    title.into()
                }
            };
            self.tip = Some(Tip::new(dress, &name, on, screen));
        }
        shell.changed.windows = true;
        true
    }

    /// Takes the tip away, if one shows.
    fn put_away_tip(&mut self, shell: &mut Shell) {
        if self.tip.take().is_some() {
            shell.changed.windows = true;
        }
    }

    /// A key went down, or the desktop's look changed: a tip goes, and
    /// none comes while the pointer stays on its button, whether the
    /// tip showed yet or not. The picker of layouts is no tip: it
    /// comes under a maximize button after the rest all the same.
    pub fn hush(&mut self, shell: &mut Shell) {
        self.put_away_tip(shell);
        if let Some(rest) = &mut self.rest {
            rest.shown |= rest.spot != Spot::Button(Button::Maximize);
        }
    }

    /// The preview of what the window that is dragged fills if it is
    /// let go now.
    pub fn preview(&self) -> Option<Preview<'_>> {
        match &self.hold {
            Hold::Move { window, to: Some((_, area)), .. } => {
                Some(Preview { window, area: *area, shade: &self.shade })
            }
            _ => None,
        }
    }

    /// The button of a frame the pointer is on, and the one that is
    /// held down and shows so, when the pointer is over `under`.
    pub fn buttons<'a>(&'a self, under: &'a Under) -> (OnButton<'a>, OnButton<'a>) {
        let over = match under {
            Under::Part { window, part: Part::Button(button) } => Some((window, *button)),
            _ => None,
        };
        match &self.hold {
            Hold::None => (over, None),
            Hold::Button { window, button } => {
                let on = over.filter(|over| *over == (window, *button));
                (on, on)
            }
            // The button the picker shows under is lit while it does.
            Hold::Picker { window, .. } => (Some((window, Button::Maximize)), None),
            _ => (None, None),
        }
    }

    /// The shape windowd shows as the pointer over `under`, or `None`
    /// for what the program whose surface is there asks for.
    pub fn picture(&self, under: &Under) -> Option<Shape> {
        match (&self.hold, under) {
            (Hold::Resize { edge, .. } | Hold::Split { edge, .. }, _) => Some(pointer::of(*edge)),
            (Hold::None, Under::Part { part: Part::Edge(edge), .. }) => Some(pointer::of(*edge)),
            // A window that follows the pointer.
            (Hold::Move { grip: Some(_), .. }, _) => Some(Shape::Move),
            (Hold::Tab(hold), _) if hold.carries() => Some(Shape::Move),
            (Hold::None, Under::Surface { .. } | Under::Panel { .. }) => None,
            _ => Some(Shape::Default),
        }
    }

    /// Ends the hold. A resize that was under way is over, and a button
    /// held is let go off it: what its press hinted is canceled.
    fn let_go(&mut self, shell: &mut Shell) {
        match core::mem::replace(&mut self.hold, Hold::None) {
            Hold::Resize { window, .. } | Hold::Keys { window, size: true, .. } => {
                shell.windows.resize_done(&window);
            }
            Hold::Split { split, .. } => shell.windows.split_done(&split),
            Hold::Button { .. } => self.hints.released(shell, false),
            _ => {}
        }
        shell.changed.windows = true;
    }

    /// Ends a hold whose window is gone or off the screens, and takes
    /// away a tip whose button is not where it was: its window moved,
    /// changed or went.
    pub fn check(&mut self, shell: &mut Shell) {
        let named = self.rest.as_ref().and_then(|rest| {
            let framed = shell.windows.framed(&rest.window).filter(|framed| !framed.minimized());
            Some(on_desktop(framed?, rest.spot))
        });
        let idle = matches!(self.hold, Hold::None);
        if self.tip.as_ref().is_some_and(|tip| !idle || Some(tip.button()) != named) {
            self.put_away_tip(shell);
        }
        let there = |window: &Window| shell.windows.framed(window).is_some();
        let shows = |window: &Window| {
            shell.windows.framed(window).is_some_and(|framed| !framed.minimized())
        };
        let holds = match &self.hold {
            Hold::None | Hold::Split { .. } | Hold::SignOut { .. } | Hold::Clients { .. } => true,
            Hold::Button { window, .. }
            | Hold::Move { window, .. }
            | Hold::Resize { window, .. }
            | Hold::Keys { window, .. } => shows(window),
            Hold::Picker { window, .. } => shell.windows.showing(window),
            Hold::Tab(hold) => hold.stands(shell),
            Hold::Menu(menu) => menu.stands(shell),
            Hold::Stuck(sheet) => shows(sheet.window()),
            Hold::List { listed, .. } => listed.iter().all(there),
            Hold::Offer(offers) => {
                offers.listed().all(there) && shell.windows.shows_desk(offers.desk())
            }
        };
        if !holds {
            self.let_go(shell);
        }
        self.stuck_answered(shell);
        // The list of AI clients follows what they do.
        if let Hold::Clients { panel, mark, drag, .. } = &self.hold {
            let (rows, does, stops) = goes_on(shell);
            if !panel.is_of(&rows) {
                let (mark, at, drag) = (*mark, panel.area().loc.to_f64(), *drag);
                let (first, chosen) = (panel.first(), panel.chosen().is_some());
                self.show_clients(shell, (rows, does, stops), mark, at);
                self.put_back(shell, first, chosen, drag);
            }
        }
    }

    /// Shows what AI clients do now, over the mark at `mark` or, with none,
    /// in the middle of the screen the pointer, at `at`, is on; or puts it
    /// away if it shows.
    pub fn clients(
        &mut self,
        shell: &mut Shell,
        mark: Option<Rectangle<i32, Logical>>,
        at: Point<f64, Logical>,
    ) {
        if self.offers() {
            self.let_go(shell);
        }
        match self.hold {
            Hold::Clients { .. } => self.let_go(shell),
            Hold::None => {
                let listed = goes_on(shell);
                self.show_clients(shell, listed, mark, at);
            }
            _ => {}
        }
    }

    fn show_clients(
        &mut self,
        shell: &mut Shell,
        (rows, does, stops): GoesOn,
        mark: Option<Rectangle<i32, Logical>>,
        at: Point<f64, Logical>,
    ) {
        let dress = shell.windows.dress();
        let width = dress.theme.panel.list_width;
        let panel = match mark {
            Some(mark) => {
                let on = shell.windows.on_at(mark.loc.to_f64());
                Panel::above(dress, width, rows, None, (mark, on))
            }
            None => Panel::in_the_middle(dress, width, rows, None, shell.windows.on_at(at)),
        };
        // It opens at its first row, with the log's row chosen if that
        // shows.
        let mut panel = panel;
        if let Some(log) = log_of(&does) {
            panel.choose_shown(dress, log);
        }
        self.hold = Hold::Clients { panel, does, stops, mark, drag: None };
        shell.changed.windows = true;
    }

    /// Has the list of AI clients, shown anew, be where it was: scrolled to
    /// the row `first`, with the log's row chosen if it was and still shows,
    /// and `drag` going on.
    fn put_back(&mut self, shell: &Shell, first: usize, chosen: bool, held: Option<Drag>) {
        let dress = shell.windows.dress();
        let Hold::Clients { panel, does, drag, .. } = &mut self.hold else { return };
        *drag = held;
        let by = isize::try_from(first).unwrap_or(isize::MAX);
        panel.scroll_rows(dress, by - isize::try_from(panel.first()).unwrap_or(0));
        match log_of(does).filter(|_| chosen) {
            Some(log) => panel.choose_shown(dress, log),
            None => {
                panel.choose(dress, None);
            }
        }
    }

    /// The wheel or a touchpad scrolls by `rows` of the desktop with the
    /// pointer at `at`. Returns whether that is on the list of AI clients,
    /// which scrolls: no program hears of it then.
    pub fn scroll(&mut self, shell: &mut Shell, at: Point<f64, Logical>, rows: f64) -> bool {
        let Hold::Clients { panel, .. } = &mut self.hold else { return false };
        if !panel.holds(at) {
            return false;
        }
        shell.changed.windows |= panel.scroll(shell.windows.dress(), rows);
        true
    }

    /// A button of Linux code `code` went down at `at`, which is over
    /// `under`, at `time_ns`.
    pub fn press(
        &mut self,
        shell: &mut Shell,
        under: &Under,
        at: Point<f64, Logical>,
        code: u16,
        time_ns: u64,
    ) {
        self.rest = None;
        self.put_away_tip(shell);
        let clicked = self.clicked.take();
        // A press on a target of the picker waits for the release; any
        // other puts the picker away, and is what it is without it.
        if let Hold::Picker { picker, .. } = &self.hold {
            if picker.zone_at(at).is_some() {
                return;
            }
            self.let_go(shell);
        }
        if !matches!(self.hold, Hold::None) {
            return self.press_in_hold(shell, at, code);
        }
        if *under == Under::Edge {
            return shell.uncover_desk();
        }
        let Some(window) = under.window().cloned() else { return };
        let was_active = shell.active() == Some(&window);
        shell.focus(Some(&window));
        shell.went_to(&window);
        let Under::Part { part, .. } = under else { return };
        match (code, *part) {
            (BTN_LEFT, part) if Manager::is_title(shell, &window, part) => {
                let second = clicked.is_some_and(|first| {
                    first.window == window
                        && apart(first.at, at) <= SLOP
                        && time_ns.saturating_sub(first.time_ns) <= self.double_click_ns
                });
                if second {
                    toggle(shell, &window);
                } else {
                    let opens = was_active && shell.title_pressed(&window, at).is_some();
                    let click = Click { window: window.clone(), at, time_ns, opens, is_up: false };
                    self.clicked = Some(click);
                    let tab = tabs::only(&window, part, (code, at));
                    self.hold = moved(shell.windows.holder(&window), code, at, tab);
                }
            }
            (BTN_LEFT, Part::Button(button)) => {
                self.hints.pressed(shell, &window, button);
                self.hold = Hold::Button { window, button };
            }
            (BTN_LEFT, Part::Edge(edge)) => self.by_edge(shell, window, edge, code, at),
            (BTN_LEFT, Part::Pin) => shell.keep_above(&window, false),
            (_, Part::Tab(part)) => self.press_tabs(shell, &window, part, (code, at)),
            (BTN_RIGHT, Part::Title | Part::Pin) => self.menu(shell, window, at.to_i32_floor()),
            _ => {}
        }
    }

    /// The same, while windowd has the pointer already: the press is no
    /// window's.
    fn press_in_hold(&mut self, shell: &mut Shell, at: Point<f64, Logical>, code: u16) {
        if let Hold::Clients { panel, drag, .. } = &mut self.hold
            && code == BTN_LEFT
        {
            *drag = panel.holds(at).then(|| Drag::at(at.y));
        }
        let dress = shell.windows.dress();
        match &mut self.hold {
            Hold::Offer(offers) => match offers.tile_at(at) {
                Some(tile) => shell.changed.windows |= offers.choose(dress, tile),
                None => self.let_go(shell),
            },
            Hold::Menu(menu) if menu.holds(at) => {
                menu.press(shell, at);
                shell.changed.windows = true;
            }
            Hold::List { panel, .. }
            | Hold::SignOut { panel, .. }
            | Hold::Clients { panel, .. }
                if panel.holds(at) =>
            {
                // It chooses the line it is on, which the release does.
                shell.changed.windows |= panel.choose(dress, panel.row_at(at));
            }
            // A press beside a box puts it away, and one while the keys move
            // a window keeps what they did. The sign-out sheet and the box
            // over a stuck window end by their own buttons alone.
            Hold::Menu(_) | Hold::List { .. } | Hold::Clients { .. } | Hold::Keys { .. } => {
                self.let_go(shell);
            }
            _ => {}
        }
    }

    /// A button of Linux code `code` went up at `at`, which is over
    /// `under`.
    pub fn release(
        &mut self,
        shell: &mut Shell,
        under: &Under,
        at: Point<f64, Logical>,
        code: u16,
    ) {
        if let Hold::Clients { drag, .. } = &mut self.hold
            && code == BTN_LEFT
            && drag.take().is_some_and(|drag| drag.moved)
        {
            return;
        }
        match &self.hold {
            Hold::Button { window, button } if code == BTN_LEFT => {
                let (window, button) = (window.clone(), *button);
                let on =
                    *under == Under::Part { window: window.clone(), part: Part::Button(button) };
                // Before the hold ends, which would cancel what was hinted.
                self.hints.released(shell, on);
                self.let_go(shell);
                if on {
                    match button {
                        Button::Minimize => shell.minimize(&window),
                        Button::Maximize => toggle(shell, &window),
                        Button::Close => shell.close_frame(&window),
                    }
                }
            }
            Hold::Move { code: held, .. } if *held == code => self.drop_window(shell, at),
            Hold::Tab(hold) if hold.code == code => self.release_tab(shell, under, at),
            Hold::Resize { code: held, .. } | Hold::Split { code: held, .. } if *held == code => {
                self.let_go(shell);
            }
            _ if code == BTN_LEFT => self.release_in_box(shell, at),
            _ => {}
        }
    }

    /// The buttons are let go of though none of them was seen to go up, as
    /// when the desktop goes to the back or locks: a hold with one that is not
    /// `down` still ends, and leaves its window where it is.
    pub fn buttons_let_go(&mut self, shell: &mut Shell, down: impl Fn(u16) -> bool) {
        let code = match self.hold {
            Hold::Button { .. } => BTN_LEFT,
            Hold::Tab(ref hold) => hold.code,
            Hold::Move { code, .. } | Hold::Resize { code, .. } | Hold::Split { code, .. } => code,
            _ => return,
        };
        if !down(code) {
            self.let_go(shell);
        }
    }

    /// Whether a button that is held down moves a window or an edge of one.
    pub fn drags(&self) -> bool {
        self.in_hand().is_some()
            || matches!(self.hold, Hold::Move { .. } | Hold::Resize { .. } | Hold::Split { .. })
    }

    /// The window that the pointer moves is let go of at `at`: over a zone of
    /// the snap bar it snaps there, at an edge as that says, and elsewhere it
    /// stays where it is. One that the pointer did not move was pressed on
    /// its title bar, which may open something in a moment.
    fn drop_window(&mut self, shell: &mut Shell, at: Point<f64, Logical>) {
        if self.in_hand().is_some() {
            // The windows may be others than when the pointer last moved.
            self.motion(shell, at);
        }
        let Hold::Move { window, grip, was, to, bar, tab, .. } = &mut self.hold else { return };
        if let Some(hold) = tab.take_if(|tab| tab.carries()) {
            self.let_go(shell);
            return hold.dropped(shell);
        }
        if grip.is_none() {
            self.clicked.iter_mut().for_each(|click| click.is_up = true);
            return self.let_go(shell);
        }
        let in_bar = bar.zone_at(at);
        let in_bar = in_bar.map(|(screen, layout, zone)| (screen.to_owned(), layout, zone));
        let (window, was) = (window.clone(), *was);
        let dropped = to.map(|(fills, _)| fills);
        self.let_go(shell);
        if let Some((screen, layout, zone)) = in_bar {
            self.snap_to(shell, &window, &screen, (layout, zone));
            if let Some(was) = was {
                shell.windows.restores_from(&window, was);
            }
        } else if let Some(fills) = dropped {
            shell.windows.drop_at(&window, at, fills, was);
            self.offer(shell, &window, None);
        }
    }

    /// The left button went up at `at` while a box of windowd's shows: what
    /// is there is chosen.
    fn release_in_box(&mut self, shell: &mut Shell, at: Point<f64, Logical>) {
        match &self.hold {
            Hold::Picker { window, screen, picker, .. } => {
                let Some(choice) = picker.zone_at(at) else { return };
                let (window, screen) = (window.clone(), screen.clone());
                self.let_go(shell);
                self.snap_to(shell, &window, &screen, choice);
            }
            Hold::Stuck(sheet) => {
                if let Some(choice) = sheet.choice_at(at) {
                    self.choose_stuck(shell, choice);
                }
            }
            Hold::Offer(offers) => {
                if let Some(tile) = offers.tile_at(at) {
                    self.take_offered(shell, tile);
                }
            }
            Hold::Menu(menu) => {
                if let Some(chosen) = menu.release(at) {
                    self.menu_chose(shell, chosen);
                }
            }
            Hold::List { panel, .. }
            | Hold::SignOut { panel, .. }
            | Hold::Clients { panel, .. } => {
                if let Some(row) = panel.row_at(at) {
                    self.choose(shell, row);
                }
            }
            _ => {}
        }
    }

    /// The pointer moved to `at`.
    pub fn motion(&mut self, shell: &mut Shell, at: Point<f64, Logical>) {
        if let Hold::Clients { panel, drag: Some(drag), .. } = &mut self.hold
            && let Some(rows) = drag.to(at.y)
        {
            shell.changed.windows |= panel.scroll(shell.windows.dress(), rows);
            return;
        }
        match &mut self.hold {
            Hold::Move { window, pressed, grip, was, to, bar, shake, tab, .. } => {
                let Some(framed) = shell.windows.framed(window) else { return };
                let frame = framed.frame();
                if grip.is_none() && apart(*pressed, at) >= SLOP {
                    *was = shell.windows.restores_to(window);
                }
                let hold = match *grip {
                    Some(grip) => grip,
                    None if apart(*pressed, at) < SLOP => return,
                    None if framed.fills() != Fills::Nothing => {
                        // The window is restored under the pointer, at
                        // the same share of its width.
                        let share = (pressed.x - f64::from(frame.loc.x)) / f64::from(frame.size.w);
                        let width = shell.windows.restored_width(window).unwrap_or(frame.size.w);
                        let within = (share * f64::from(width), pressed.y - f64::from(frame.loc.y));
                        shell.windows.restore(window);
                        Point::from(within)
                    }
                    None => *pressed - frame.loc.to_f64(),
                };
                *grip = Some(hold);
                self.clicked = None;
                if tab.as_mut().is_some_and(|tab| tab.over_tabs(shell, at, hold)) {
                    *to = None;
                    return;
                }
                shake.to(at.x);
                shell.windows.move_to(window, (at - hold).to_i32_round());
                if self.snap_bar {
                    bar.follow(&shell.windows, at);
                }
                *to = would_fill(shell, bar, at);
                shell.changed.windows = true;
            }
            Hold::Resize { window, pressed, .. } => {
                shell.windows.resize_by(window, (at - *pressed).to_i32_round());
                shell.changed.windows = true;
            }
            Hold::Split { split, pressed, .. } => {
                shell.windows.split_to(split, (at - *pressed).to_i32_round());
                shell.changed.windows = true;
            }
            Hold::Tab(hold) => hold.motion(shell, at),
            _ => self.point_in_box(shell, at),
        }
    }

    /// The pointer moved to `at` while a box of windowd's shows: what is
    /// there is lit, or chosen until the pointer comes to another.
    fn point_in_box(&mut self, shell: &mut Shell, at: Point<f64, Logical>) {
        let dress = shell.windows.dress();
        match &mut self.hold {
            Hold::Picker { picker, around, .. } => {
                if around.is_some_and(|around| !around.to_f64().contains(at)) {
                    self.let_go(shell);
                } else {
                    shell.changed.windows |= picker.point(dress, at);
                }
            }
            Hold::Stuck(sheet) => shell.changed.windows |= sheet.point(dress, at),
            Hold::Offer(offers) => {
                if let Some(tile) = offers.tile_at(at) {
                    shell.changed.windows |= offers.choose(dress, tile);
                }
            }
            Hold::Menu(menu) => shell.changed.windows |= menu.motion(dress, at),
            Hold::List { panel, .. }
            | Hold::SignOut { panel, .. }
            | Hold::Clients { panel, .. } => {
                // The pointer chooses the line it comes to, and leaves
                // the keys' choice when it is on none.
                let row = panel.row_at(at);
                shell.changed.windows |= row.is_some() && panel.choose(dress, row);
            }
            _ => {}
        }
    }

    /// A key that is no modifier, of Linux code `code`, went down while
    /// windowd has the keys, with Ctrl or Shift held or not. `letter` is
    /// what the key types.
    pub fn key(
        &mut self,
        shell: &mut Shell,
        code: u16,
        letter: Option<char>,
        (ctrl, shift): (bool, bool),
    ) {
        match &mut self.hold {
            Hold::Menu(menu) => {
                shell.changed.windows = true;
                match menu.key(shell, code, letter, shift) {
                    window_menu::Pressed::Stays => {}
                    window_menu::Pressed::Closes => self.let_go(shell),
                    window_menu::Pressed::Chose(chosen) => self.menu_chose(shell, chosen),
                }
            }
            Hold::Offer(_) => self.offer_key(shell, code, shift),
            Hold::Picker { .. } => self.picker_key(shell, code),
            Hold::Stuck(sheet) => {
                shell.changed.windows = true;
                let pressed = sheet.key(shell.windows.dress(), code, shift);
                if let stuck::Pressed::Chose(choice) = pressed {
                    self.choose_stuck(shell, choice);
                }
            }
            Hold::Keys { .. } => self.window_key(shell, code, ctrl),
            // Esc leaves the tab in hand where it was.
            Hold::Tab(_) | Hold::Move { .. } if code != KEY_ESC => {}
            Hold::Tab(_) | Hold::Move { .. } => self.let_go(shell),
            _ => self.list_key(shell, code, shift),
        }
    }

    /// A key while the keys are in a list of windowd's: that of the windows
    /// or of the AI clients, or the sign-out sheet.
    fn list_key(&mut self, shell: &mut Shell, code: u16, shift: bool) {
        let dress = shell.windows.dress().clone();
        let sheet = matches!(self.hold, Hold::SignOut { .. });
        if let Hold::Clients { panel, .. } = &mut self.hold
            && panel.scrolls()
            && let Some(by) = scroll_key(code)
        {
            shell.changed.windows |= panel.scroll_rows(&dress, by);
            return;
        }
        let (Hold::List { panel, .. } | Hold::SignOut { panel, .. } | Hold::Clients { panel, .. }) =
            &mut self.hold
        else {
            return;
        };
        let back = match code {
            KEY_UP | KEY_LEFT => Some(true),
            KEY_DOWN | KEY_RIGHT => Some(false),
            KEY_TAB => Some(shift),
            _ => None,
        };
        if let Some(back) = back {
            panel.step(&dress, back);
            shell.changed.windows = true;
            return;
        }
        match (code, panel.chosen()) {
            (KEY_ENTER | KEY_KPENTER | KEY_SPACE, Some(row)) => self.choose(shell, row),
            (KEY_ESC, _) if sheet => self.cancel_sheet(shell, None),
            (KEY_ESC, _) => self.let_go(shell),
            _ => {}
        }
    }

    /// A key while the keys move a window or resize it: a step, or with
    /// `ctrl` a small one. Enter keeps what they did, and Esc does not.
    fn window_key(&mut self, shell: &mut Shell, code: u16, ctrl: bool) {
        let Hold::Keys { window, size, start, by } = &mut self.hold else { return };
        let step = if ctrl { STEPS.1 } else { STEPS.0 };
        let moved = match code {
            KEY_LEFT => (-step, 0),
            KEY_RIGHT => (step, 0),
            KEY_UP => (0, -step),
            KEY_DOWN => (0, step),
            KEY_ESC => (-by.x, -by.y),
            KEY_ENTER | KEY_KPENTER => return self.let_go(shell),
            _ => return,
        };
        *by += Point::from(moved);
        if *size {
            shell.windows.resize_by(window, *by);
        } else {
            let width = shell.windows.framed(window).map_or(0, |framed| framed.frame().size.w);
            let to = shell.windows.reachable(*start + *by, width);
            *by = to - *start;
            shell.windows.move_to(window, to);
        }
        shell.changed.windows = true;
        if code == KEY_ESC {
            self.let_go(shell);
        }
    }

    /// The modifiers `held` are held still: a list that waited for one that
    /// is not among them has its choice.
    pub fn keys_let_go(&mut self, shell: &mut Shell, held: &ModifiersState) {
        if let Hold::List { held: Some(by), .. } = &self.hold
            && !by.holds(held)
        {
            self.let_list_go(shell);
        }
    }

    /// A list that is held has its choice: what held it was let go.
    pub fn let_list_go(&mut self, shell: &mut Shell) {
        if let Hold::List { panel, held: Some(_), .. } = &self.hold {
            match panel.chosen() {
                Some(row) => self.choose(shell, row),
                None => self.let_go(shell),
            }
        }
    }

    /// Whether the list of windows shows.
    pub fn lists(&self) -> bool {
        matches!(self.hold, Hold::List { .. })
    }

    /// The list of windows that is held goes with
    /// none chosen: the swipe that showed it came back.
    pub fn put_away(&mut self, shell: &mut Shell) {
        if let Hold::List { held: Some(_), .. } = &self.hold {
            self.let_go(shell);
        }
    }

    /// Takes the windows that are offered for a zone away, if they are.
    pub fn put_away_offer(&mut self, shell: &mut Shell) {
        if self.offers() {
            self.let_go(shell);
        }
    }

    /// A key of windowd's asked `ask`, with the pointer at `at`. `held` is
    /// what holds a list that it shows.
    pub fn ask(
        &mut self,
        shell: &mut Shell,
        ask: Ask,
        at: Point<f64, Logical>,
        held: Option<HeldBy>,
    ) {
        let dress = shell.windows.dress().clone();
        self.put_away_offer(shell);
        match (ask, &mut self.hold) {
            (Ask::Next | Ask::Previous, Hold::List { panel, .. }) => {
                panel.step(&dress, ask == Ask::Previous);
                shell.changed.windows = true;
            }
            (Ask::Next | Ask::Previous, Hold::None) => {
                self.list(shell, at, Some(ask == Ask::Previous), held);
            }
            (Ask::List, Hold::List { .. }) => self.let_go(shell),
            (Ask::List, Hold::None) => self.list(shell, at, None, None),
            (Ask::Layouts, Hold::None | Hold::Picker { around: Some(_), .. }) => {
                self.open_picker(shell);
            }
            // What a key asks while the keys are in the picker closes
            // it, as any other key does.
            (_, Hold::Picker { around: None, .. }) => self.let_go(shell),
            (Ask::DeskNew, Hold::None) => shell.desk(Desk::New, false),
            (Ask::DeskClose, Hold::None) => shell.desk(Desk::Close, false),
            (Ask::DeskStep { back, along }, Hold::None) => shell.desk(Desk::Step { back }, along),
            (Ask::Clear, Hold::None) => shell.clear_desk(),
            // What Alt+F4 closes is what the person looks at: a menu, and
            // not the window behind it.
            (Ask::Close, Hold::None) if shell.menu_has_keys() => shell.close_menu(),
            (Ask::Pane { closes }, Hold::None) => shell.cross_pane(closes),
            (Ask::Close | Ask::Menu | Ask::Arrow(_) | Ask::ToScreen { .. }, Hold::None) => {
                let Some(window) = shell.active().cloned() else { return };
                let Some(framed) = shell.windows.framed(&window) else { return };
                let holder = shell.windows.holder(&window);
                match ask {
                    Ask::Close => shell.close_frame(&window),
                    Ask::Menu => {
                        let under_bar = framed.at() + Point::from((0, framed.layout().bar_rows()));
                        self.menu(shell, window, under_bar);
                    }
                    Ask::ToScreen { back } => shell.windows.next_screen(&window, back),
                    Ask::Arrow(arrow) => match zones::after(shell.windows.fills(&holder), arrow) {
                        Then::Fill(fills) => {
                            shell.windows.fill(&window, fills);
                            if matches!(fills, Fills::Zone(_)) {
                                self.offer(shell, &window, None);
                            }
                        }
                        Then::Minimize => shell.minimize(&window),
                        Then::Stay => {}
                    },
                    _ => {}
                }
                shell.changed.windows = true;
            }
            _ => {}
        }
    }

    /// A program asked `asked`, with the pointer at `at`.
    pub fn asked(&mut self, shell: &mut Shell, asked: Asked, at: Point<f64, Logical>) {
        if !matches!(self.hold, Hold::None) {
            return;
        }
        match asked {
            // A full-screen window has no place to be moved to.
            Asked::Move(window, _) if shell.windows.fills(&window) == Fills::Screen => {}
            Asked::Move(window, code) => {
                self.hold = moved(shell.windows.holder(&window), code, at, None);
            }
            Asked::Resize(window, edge, code) => self.by_edge(shell, window, edge, code, at),
            Asked::Menu(window, at) => self.menu(shell, window, at),
            Asked::Stuck(window) => self.show_stuck(shell, &window),
        }
        shell.changed.windows = true;
    }

    /// The edge `edge` of `window` is taken hold of with the button
    /// `code`, the pointer at `at`: the edge of a snapped window where
    /// its zone meets the others moves the splits, and any other
    /// resizes the window.
    fn by_edge(
        &mut self,
        shell: &mut Shell,
        window: Window,
        edge: Edge,
        code: u16,
        at: Point<f64, Logical>,
    ) {
        if let Some(split) = shell.windows.split_from(&window, edge) {
            self.hold = Hold::Split { split, edge, code, pressed: at };
        } else if shell.windows.resize_from(&window, edge) {
            self.hold = Hold::Resize { window, edge, code, pressed: at };
        }
    }

    /// Offers the windows that are not snapped for the free zones of the
    /// layout of the zones `layout`, or of the one the zone suggests
    /// that `window` was snapped to just now, if there is such a zone and
    /// such a window, and the person has them offered.
    fn offer(&mut self, shell: &mut Shell, window: &Window, layout: Option<&[Zone]>) {
        if !self.assists {
            return;
        }
        let Some(offered) = shell.windows.offered(window, layout) else { return };
        let Some((_, area)) = offered.free.first() else { return };
        let (_, zoom) = shell.windows.on_at(area.loc.to_f64());
        let Some(offers) = Offers::new(shell.windows.dress(), &offered, zoom) else { return };
        self.hold = Hold::Offer(offers);
        shell.changed.windows = true;
    }

    /// Snaps `window` to the zone of the layout chosen for it on the
    /// screen named `screen`, and offers the others the rest of that
    /// layout.
    fn snap_to(
        &mut self,
        shell: &mut Shell,
        window: &Window,
        screen: &str,
        (layout, zone): (Layout, Zone),
    ) {
        shell.windows.snap_in(window, screen, layout, zone);
        self.offer(shell, window, Some(layout.zones()));
        shell.changed.windows = true;
    }

    /// The person chose the tile `tile` of the offer: its window snaps to
    /// the zone of its box, and the rest are offered what is free then.
    fn take_offered(&mut self, shell: &mut Shell, tile: usize) {
        let Hold::Offer(offers) = core::mem::replace(&mut self.hold, Hold::None) else { return };
        shell.changed.windows = true;
        let Some((window, zone, at)) = offers.choice(tile) else { return };
        shell.windows.drop_at(window, at, Fills::Zone(zone), None);
        shell.focus(Some(window));
        self.offer(shell, window, Some(offers.layout()));
    }

    /// A key while the windows are offered: Tab and the arrows go among
    /// the tiles, Enter and Space choose, and any other key ends the
    /// offer.
    fn offer_key(&mut self, shell: &mut Shell, code: u16, shift: bool) {
        let Hold::Offer(offers) = &mut self.hold else { return };
        let dress = shell.windows.dress();
        if let Some(arrow) = arrow_of(code) {
            offers.arrow(dress, arrow);
        } else if code == KEY_TAB {
            offers.step(dress, shift);
        } else if matches!(code, KEY_ENTER | KEY_KPENTER | KEY_SPACE) {
            let tile = offers.chosen();
            return self.take_offered(shell, tile);
        } else {
            return self.let_go(shell);
        }
        shell.changed.windows = true;
    }

    /// Shows the picker of layouts for the window that has the keyboard,
    /// to choose from by the keys.
    fn open_picker(&mut self, shell: &mut Shell) {
        let Some(active) = shell.active().cloned() else { return };
        let Some((window, anchor)) = shell.windows.picker_anchor(&active) else { return };
        let screen_at = anchor.loc.to_f64();
        let Some(screen) = shell.windows.screen_name_at(screen_at) else { return };
        let dress = shell.windows.dress();
        let on = shell.windows.on_at(screen_at);
        let picker = Picker::under(dress, window_menu::LAYOUTS, anchor, on).keyed(dress);
        self.hold = Hold::Picker { window, screen, picker, around: None };
        shell.changed.windows = true;
    }

    /// A key while the keys are in the picker of layouts.
    fn picker_key(&mut self, shell: &mut Shell, code: u16) {
        let Hold::Picker { window, screen, picker, .. } = &mut self.hold else { return };
        match picker.key(shell.windows.dress(), code) {
            Pressed::Stays => shell.changed.windows = true,
            Pressed::Closes => self.let_go(shell),
            Pressed::Chose(layout, zone) => {
                let (window, screen) = (window.clone(), screen.clone());
                self.let_go(shell);
                self.snap_to(shell, &window, &screen, (layout, zone));
            }
        }
    }

    /// Shows the sign-out sheet for the windows `listed`, over the
    /// screen the place `at` is on, with Cancel chosen. Whatever else
    /// windowd held is let go.
    pub fn sign_out(&mut self, shell: &mut Shell, listed: &[Listed], at: Point<f64, Logical>) {
        self.let_go(shell);
        let sheet = sign_out::Sheet::of(listed);
        let dress = shell.windows.dress();
        let screen = shell.windows.on_at(at);
        let width = dress.theme.panel.list_width;
        let panel = Panel::in_the_middle(dress, width, sheet.rows, Some(sheet.cancel), screen);
        self.hold = Hold::SignOut { panel, choices: sheet.choices };
        shell.changed.windows = true;
    }

    /// Shows the box that says that the program of `window` does not answer,
    /// over that window.
    fn show_stuck(&mut self, shell: &mut Shell, window: &Window) {
        let passed = stuck_for(shell, window);
        let (Some(passed), Some(framed)) = (passed, shell.windows.framed(window)) else { return };
        let (frame, title) = (framed.frame(), framed.title().to_owned());
        let middle = frame.loc + frame.size.downscale(2).to_point();
        let screen = shell.windows.on_at(middle.to_f64());
        let kind = (elevated(window), framed.paused());
        let of = (window.clone(), title.as_str(), kind);
        let sheet = stuck::Sheet::over_window(shell.windows.dress(), of, frame, screen, passed);
        self.hold = Hold::Stuck(Box::new(sheet));
        shell.changed.windows = true;
    }

    /// The screens are others: the box over a window whose program does not
    /// answer goes where that window is by now, and what the person was to
    /// choose from for a place on the screens as they were is put away.
    pub fn screens_changed(&mut self, shell: &mut Shell) {
        match &self.hold {
            Hold::Stuck(sheet) => {
                let window = sheet.window().clone();
                self.show_stuck(shell, &window);
            }
            Hold::Offer(_) | Hold::Picker { .. } | Hold::Menu(_) => self.let_go(shell),
            _ => {}
        }
    }

    /// It is `now_ns`: the box over a window whose program does not answer
    /// says how long that has been. Returns whether it says another thing.
    fn stuck_tick(&mut self, shell: &mut Shell, now_ns: u64) -> bool {
        let Hold::Stuck(sheet) = &mut self.hold else { return false };
        if sheet.due() > now_ns {
            return false;
        }
        let passed = stuck_for(shell, sheet.window()).unwrap_or(0);
        let says = sheet.count(shell.windows.dress(), now_ns, passed);
        shell.changed.windows |= says;
        says
    }

    /// Takes the box away once the program answers: its window is then asked
    /// to close, as the person wanted.
    fn stuck_answered(&mut self, shell: &mut Shell) {
        let Hold::Stuck(sheet) = &self.hold else { return };
        let window = sheet.window().clone();
        if stuck_for(shell, &window).is_none() {
            self.let_go(shell);
            close(shell, &window);
        }
    }

    /// The person chose `choice` in the box over a window whose program does
    /// not answer.
    fn choose_stuck(&mut self, shell: &mut Shell, choice: stuck::Choice) {
        let Hold::Stuck(sheet) = &self.hold else { return };
        match choice {
            stuck::Choice::End => shell.ends.extend(Stuck::of(sheet.window())),
            stuck::Choice::GoOn => shell.go_ons.extend(Stuck::of(sheet.window())),
            stuck::Choice::Wait => {}
        }
        self.let_go(shell);
    }

    /// Takes a sheet that waits for the person away if one shows, without an
    /// answer.
    pub fn put_away_sheet(&mut self, shell: &mut Shell) {
        if matches!(self.hold, Hold::SignOut { .. } | Hold::Stuck(_)) {
            self.let_go(shell);
        }
    }

    /// The person chose `choice` on the sign-out sheet, or none: Esc
    /// is Cancel. The sheet goes, and the sign-out ends as the choice
    /// says: Show also has its window the keyboard, in front.
    fn cancel_sheet(&mut self, shell: &mut Shell, choice: Option<Choice>) {
        self.let_go(shell);
        match choice {
            Some(Choice::Anyway) => shell.sessions.sign_out_anyway(),
            Some(Choice::Show(surface)) => {
                shell.sessions.cancel_sign_out();
                let window = shell.window_with(&surface);
                shell.focus(window.as_ref());
            }
            Some(Choice::Cancel) | None => shell.sessions.cancel_sign_out(),
        }
    }

    /// Shows the menu of `window` with its corner at `at`.
    fn menu(&mut self, shell: &mut Shell, window: Window, at: Point<i32, Logical>) {
        if let Some(menu) = WindowMenu::open(shell, window, at) {
            self.hold = Hold::Menu(Box::new(menu));
            shell.changed.windows = true;
        }
    }

    /// The person chose `chosen` in the menu of a window, which goes.
    fn menu_chose(&mut self, shell: &mut Shell, chosen: Chosen) {
        let Hold::Menu(menu) = &self.hold else { return };
        let window = menu.window().clone();
        self.let_go(shell);
        match chosen {
            Chosen::Zone(screen, choice) => self.snap_to(shell, &window, &screen, choice),
            Chosen::Line(Does::Close) => shell.close_frame(&window),
            Chosen::Line(does @ (Does::Move | Does::Size)) => {
                let size = does == Does::Size;
                let Some(start) = shell.windows.framed(&window).map(Framed::at) else { return };
                if !size || shell.windows.resize_from(&window, Edge::BottomRight) {
                    self.hold = Hold::Keys { window, size, start, by: Point::default() };
                }
            }
            Chosen::Line(does) => window_menu::act(shell, &window, does),
        }
    }

    /// Shows the list of windows on the screen the pointer, at `at`, is
    /// on: those of the desktops that show, or with `back` those that Alt+Tab
    /// goes through ([`Shell::switched_alone`]), with the one used before
    /// the present one chosen, or for `back` the one used longest ago.
    /// `held` is what holds it open, if anything does.
    fn list(
        &mut self,
        shell: &mut Shell,
        at: Point<f64, Logical>,
        back: Option<bool>,
        held: Option<HeldBy>,
    ) {
        let Some(back) = back else {
            let listed = shell.windows.listed();
            let listed = listed.iter().map(|framed| framed.window.clone()).collect();
            return self.list_of(shell, at, (listed, 0), held);
        };
        let (listed, present) = shell.switched_alone();
        // From no window it goes to the first, or to the last.
        let last = listed.len().saturating_sub(1);
        let chosen = match (back, present) {
            (true, at) => at.unwrap_or(0).checked_sub(1).unwrap_or(last),
            (false, Some(at)) if at < last => at + 1,
            (false, _) => 0,
        };
        self.list_of(shell, at, (listed, chosen), held);
    }

    /// Shows the list of the windows `listed`, with the one at `chosen`
    /// chosen, on the screen the pointer, at `at`, is on. `held` is what
    /// holds it open, if anything does.
    pub fn list_of(
        &mut self,
        shell: &mut Shell,
        at: Point<f64, Logical>,
        (mut listed, chosen): (Vec<Window>, usize),
        held: Option<HeldBy>,
    ) {
        listed.retain(|window| shell.windows.framed(window).is_some());
        let all: Vec<&Framed> =
            listed.iter().filter_map(|window| shell.windows.framed(window)).collect();
        if all.is_empty() {
            return;
        }
        // The battery, until a taskbar shows it (section 4.21).
        let mut rows = Vec::new();
        if !self.battery.is_empty() {
            let words = self.battery.clone();
            rows.extend([Row::Line { words, key: "", mark: Mark::None, off: true }, Row::Gap]);
        }
        let first = rows.len();
        rows.extend(all.iter().map(|framed| row_of(framed)));
        let chosen = chosen.min(listed.len() - 1);
        let dress = shell.windows.dress();
        let screen = shell.windows.on_at(at);
        let width = dress.theme.panel.list_width;
        let panel = Panel::in_the_middle(dress, width, rows, Some(first + chosen), screen);
        self.hold = Hold::List { panel, listed, first, held };
        shell.changed.windows = true;
    }

    /// `window` was chosen of those that are switched between without the
    /// list: it shows, with the keyboard.
    pub fn show(&mut self, shell: &mut Shell, window: &Window) {
        self.hints.closed(shell, Some(window));
        shell.go_to(window);
    }

    /// The person chose the row `row` of the panel that shows.
    fn choose(&mut self, shell: &mut Shell, row: usize) {
        match core::mem::replace(&mut self.hold, Hold::None) {
            Hold::List { listed, first, .. } => {
                let window = window_of(&listed, first, row);
                self.hints.closed(shell, window);
                // It may be on a desktop that does not show.
                match window {
                    Some(window) => shell.go_to(window),
                    None => shell.focus(None),
                }
            }
            Hold::SignOut { choices, .. } => {
                let choice = choices.get(row).cloned().flatten();
                if let Some(choice) = choice {
                    self.cancel_sheet(shell, Some(choice));
                }
            }
            Hold::Clients { does, stops, .. } => {
                if let Some((_, does)) = does.iter().find(|(at, _)| *at == row) {
                    match does {
                        ForAll::Log => shell.sessions.open_log(None),
                        ForAll::Stop => shell.stop_clients(),
                        // A program that drives the desktop may be the one
                        // that was stopped.
                        ForAll::GoOn | ForAll::PutBack(_) if shell.clipboard.inputs.driven => {}
                        ForAll::GoOn => shell.let_clients_go_on(),
                        ForAll::Ask => shell.consents.after.ask_again(),
                        ForAll::Did(client) => shell.show_last_of(*client),
                        ForAll::PutBack(client) => shell.put_last_back(*client),
                    }
                } else if let Some((_, app)) = stops.iter().find(|(at, _)| *at == row) {
                    shell.captures.stop(app);
                }
            }
            other => self.hold = other,
        }
        shell.changed.windows = true;
    }
}

/// The rows of the list of what goes on, what some of them do for all AI
/// clients, and which stop what the app of that ID captures.
type GoesOn = (Vec<Row>, Vec<(usize, ForAll)>, Vec<(usize, String)>);

/// The row of `does` that opens the log.
fn log_of(does: &[(usize, ForAll)]) -> Option<usize> {
    does.iter().find(|(_, does)| *does == ForAll::Log).map(|(row, _)| *row)
}

/// What AI clients do now, and below that a row for each app that captures,
/// which stops it: so a person without a mouse reaches what the button on the
/// sign does ([`crate::capture::sign`]).
fn goes_on(shell: &Shell) -> GoesOn {
    let (mut rows, does) = shell.consents.listed();
    let mut stops: Vec<(usize, String)> = Vec::new();
    for (process, bundle, _) in shell.captures.streams() {
        if stops.iter().any(|(_, app)| app == bundle) {
            continue;
        }
        if stops.is_empty() {
            rows.push(Row::Gap);
        }
        let name = shell.permissions.name_of(process).unwrap_or(bundle);
        let words = stops_what(name);
        stops.push((rows.len(), bundle.to_owned()));
        rows.push(Row::Line { words, key: "", mark: Mark::None, off: false });
    }
    (rows, does, stops)
}

/// The hold of `window` by its title bar, or by that of one fastened to it,
/// with the button `code` held and the pointer at `at`.
fn moved(window: Window, code: u16, at: Point<f64, Logical>, tab: Option<Box<TabHold>>) -> Hold {
    let bar = SnapBar::default();
    let shake = Shake::from(at.x);
    Hold::Move { window, code, pressed: at, grip: None, was: None, to: None, bar, shake, tab }
}

/// What a dragged window would fill if it were let go at `at`, and the
/// area of that: the zone of the snap bar the pointer is on, or what the
/// edges of the screen say.
fn would_fill(
    shell: &Shell,
    bar: &SnapBar,
    at: Point<f64, Logical>,
) -> Option<(Fills, Rectangle<i32, Logical>)> {
    match bar.zone_at(at) {
        Some((screen, layout, zone)) => {
            Some((Fills::Zone(zone), shell.windows.area_in(screen, layout, zone)?))
        }
        None => shell.windows.dropped_at(at),
    }
}

/// The row of a list for `framed`: its title, after its icon or, for
/// an elevated program's window, the shield (ADR 0875).
fn row_of(framed: &Framed) -> Row {
    let title = framed.title_shown();
    let title = if title.is_empty() { UNTITLED } else { &title };
    let mark = if elevated(&framed.window) { Mark::Shield } else { Mark::Icon };
    Row::Line { words: title.to_owned(), key: "", mark, off: false }
}

/// The window of the row `row` of a list whose windows `listed` start
/// at its row `first`.
pub(crate) fn window_of(listed: &[Window], first: usize, row: usize) -> Option<&Window> {
    row.checked_sub(first).and_then(|at| listed.get(at))
}

/// Maximizes `window`, or restores it if it is maximized. One that lies in a
/// place of another's has a frame of its own again.
fn toggle(shell: &mut Shell, window: &Window) {
    if shell.windows.in_pane(window) {
        shell.windows.take_from_pane(window);
        return shell.focus(Some(window));
    }
    if shell.windows.framed(window).is_some_and(Framed::maximized) {
        shell.windows.restore(window);
    } else {
        shell.windows.maximize(window);
    }
}

/// For how long the program of `window` has not answered, in nanoseconds, if
/// it does not.
fn stuck_for(shell: &Shell, window: &Window) -> Option<u64> {
    let client = window.toplevel()?.wl_surface().client()?;
    shell.answers.stuck_for(&client.id())
}

/// Asks the program of `window` to close it, as the person wants: what it
/// asks them first comes forward. Where the program does not answer, the
/// person is asked instead whether to end it.
pub fn close(shell: &mut Shell, window: &Window) {
    if stuck_for(shell, window).is_some() {
        shell.asked.push(Asked::Stuck(window.clone()));
    } else if let Some(toplevel) = window.toplevel() {
        shell.answers.ask(toplevel);
        toplevel.send_close();
        shell.brought_to(toplevel.wl_surface());
    }
}
