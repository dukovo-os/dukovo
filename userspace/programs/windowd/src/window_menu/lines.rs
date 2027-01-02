// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of a window's menu and of the menus beside it: what each says
//! and does, and whether that can be done now.

use smithay::desktop::Window;
use smithay::output::Output;
use window_frame::menu::{Check, Icon};

use crate::panel::Row;
use crate::shell::{Shell, app_of};
use crate::titlebar::TitleBar;
use crate::windows::desks;
use crate::windows::zones::Fills;
use crate::windows::{Framed, elevated};

/// What the line that opens the picker of layouts says, and the picker
/// over its pictures.
pub const LAYOUTS: &str = "Put it in a layout";

/// What the line says that keeps a window out of captures.
const KEEP_OUT: &str = "Keep out of recordings and sharing";

/// What the line that opens the menu of desktops says, and that menu to
/// the screen reader. The menu of screens has its own.
pub(super) const DESKTOPS: &str = "Move to desktop";
pub(super) const SCREENS: &str = "Move to screen";

/// What a line does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Does {
    /// Has the window as it was before it was minimized, or before it
    /// filled a zone or its screen.
    Restore,
    /// Has the arrow keys move it.
    Move,
    /// Has the arrow keys resize it.
    Size,
    /// Minimizes it.
    Minimize,
    /// Maximizes it.
    Maximize,
    /// Keeps it on top, or no longer.
    Above(bool),
    /// Has it on all desktops, or on one.
    Everywhere(bool),
    /// Hides the contents of its application's windows in previews, or no
    /// longer.
    Hide(bool),
    /// Keeps its application's windows out of what apps record and share, or
    /// no longer.
    KeepOut(bool),
    /// Has its application share the title bar, or not.
    SharesBar(bool),
    /// Takes a picture of it, with its contents.
    Picture,
    /// Closes it, with every tab of its frame.
    Close,
    /// Has it, a tab, have a frame of its own.
    MoveOut,
    /// Closes it alone, or every other tab of its frame.
    CloseTab,
    CloseOthers,
    /// Moves it to the desktop at this place of its screen.
    ToDesk(usize),
    /// Makes a desktop behind the last of its screen and moves it there.
    ToNewDesk,
    /// Moves it to the screen of this name.
    ToScreen(String),
}

/// Which menu a line opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Opens {
    Layouts,
    Desktops,
    Screens,
}

/// What a line is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Item {
    Does(Does),
    Opens(Opens),
    /// The room between two groups.
    Gap,
}

/// The lines of a menu, each with its row.
pub(super) type Lines = Vec<(Item, Row)>;

/// A line that `does` something.
fn line(words: &str, does: Does, off: bool) -> (Item, Row) {
    let row = Row::Choice {
        words: words.to_owned(),
        key: String::new(),
        icon: None,
        check: Check::None,
        opens: false,
        off,
    };
    (Item::Does(does), row)
}

/// A line that turns something on or off, which is `on` now.
fn turns(words: &str, on: bool, does: fn(bool) -> Does, off: bool) -> (Item, Row) {
    checked(line(words, does(!on), off), if on { Check::On } else { Check::None })
}

/// `line` with `keys`, which do the same, if there are such.
fn with_keys((item, mut row): (Item, Row), keys: Option<String>) -> (Item, Row) {
    if let Row::Choice { key, .. } = &mut row {
        *key = keys.unwrap_or_default();
    }
    (item, row)
}

/// `line` with `mark` at its left.
fn checked((item, mut row): (Item, Row), mark: Check) -> (Item, Row) {
    if let Row::Choice { check, .. } = &mut row {
        *check = mark;
    }
    (item, row)
}

/// `line` with `picture` at its left.
fn with_icon((item, mut row): (Item, Row), picture: Icon) -> (Item, Row) {
    if let Row::Choice { icon, .. } = &mut row {
        *icon = Some(picture);
    }
    (item, row)
}

/// A line that opens another menu.
fn opening(words: &str, picture: Icon, which: Opens, off: bool) -> (Item, Row) {
    let row = Row::Choice {
        words: words.to_owned(),
        key: String::new(),
        icon: Some(picture),
        check: Check::None,
        opens: true,
        off,
    };
    (Item::Opens(which), row)
}

fn gap() -> (Item, Row) {
    (Item::Gap, Row::Gap)
}

/// The application of `window`, if it has a name for settings to be kept
/// by.
pub(super) fn named_app(window: &Window) -> Option<String> {
    window.toplevel().map(app_of).filter(|app| !app.is_empty())
}

/// The lines of the menu of `framed`. Of one that is fastened to another, as
/// what lies in a place of an app's window is, they say how that one is: it
/// is the one that they move, maximize and keep on top.
pub(super) fn lines(shell: &Shell, framed: &Framed) -> Lines {
    let window = &framed.window;
    let holder = shell.windows.holder(window);
    let moves = shell.windows.framed(&holder).unwrap_or(framed);
    let (fills, minimized) = (moves.fills(), moves.minimized());
    let shows = shell.windows.showing(window);
    let free = fills == Fills::Nothing;
    let full = fills == Fills::Screen;
    let keys = |row, built| shell.shortcuts.own.words(row, built);
    let least = line("Minimize", Does::Minimize, minimized);
    let most = line("Maximize", Does::Maximize, minimized || full || fills == Fills::All);
    let mut lines = vec![
        line("Restore", Does::Restore, free && !minimized),
        // A window that fills a zone or the screen is restored first to be
        // moved or resized.
        line("Move", Does::Move, !free || !shows),
        line("Size", Does::Size, !free || !shows || framed.fixed() || framed.fastened()),
        with_keys(least, keys("snap_down", "Super+Down")),
        with_keys(most, keys("snap_up", "Super+Up")),
        gap(),
        opening(LAYOUTS, Icon::Layouts, Opens::Layouts, full || !shows),
        // A window that is on all desktops has none to be moved to.
        opening(DESKTOPS, Icon::Desktops, Opens::Desktops, moves.everywhere()),
    ];
    if shell.windows.screens().len() > 1 {
        lines.push(opening(SCREENS, Icon::Screen, Opens::Screens, false));
    }
    let app = named_app(window);
    let own = TitleBar::of(window).hints().private;
    let hides = app.as_deref().is_some_and(|app| shell.windows.hidden.contains(app));
    lines.extend([
        gap(),
        turns("Keep on top", TitleBar::of(&holder).above(), Does::Above, false),
        turns("Show on all desktops", moves.everywhere(), Does::Everywhere, false),
        // A program that hides its window itself is not overruled.
        turns("Hide contents in previews", hides || own, Does::Hide, own || app.is_none()),
    ]);
    // An elevated window is in no picture, and what hides its contents is in
    // none of others' whatever the person says here.
    if !elevated(window) {
        let never = shell.windows.private(window);
        let kept = app.as_deref().is_some_and(|app| shell.windows.kept_out.contains(app));
        lines.push(turns(KEEP_OUT, kept || never, Does::KeepOut, never || app.is_none()));
    }
    // Only a program that asks to share the title bar has one to be taken
    // from it, and an elevated program's is never shared.
    if let Some(app) = app.filter(|_| TitleBar::of(window).asked() && !elevated(window)) {
        let full = !shell.title_bars.lets(&app);
        let shares = |full: bool| Does::SharesBar(!full);
        lines.push(turns("Full title bar for this app", full, shares, false));
    }
    // One that hides its contents is taken from here alone.
    if !elevated(window) {
        let its = (!hides && !own).then(|| keys("picture_window", "Alt+Print")).flatten();
        let picture = line("Take a picture of it", Does::Picture, false);
        lines.push(with_keys(with_icon(picture, Icon::Picture), its));
    }
    let close = with_icon(line("Close", Does::Close, false), Icon::Close);
    lines.extend([gap(), with_keys(close, keys("close", "Alt+F4"))]);
    lines
}

/// The lines of the menu of the tab of `window`.
pub(super) fn tab_lines(shell: &Shell, window: &Window) -> Lines {
    let alone = shell.windows.tabs_of(window).len() < 2;
    let only = alone.then(|| "This is the only tab".to_owned());
    let mut lines = vec![
        with_keys(line("Move to a new window", Does::MoveOut, alone), only),
        gap(),
        with_icon(line("Close", Does::CloseTab, false), Icon::Close),
    ];
    if !alone {
        lines.push(line("Close the others", Does::CloseOthers, false));
    }
    lines
}

/// The lines of the menu of the desktops of `screen`, on which `framed`
/// is.
pub(super) fn desktops(shell: &Shell, framed: &Framed) -> Lines {
    let (all, screen) = (shell.windows.desks(), framed.screen());
    let count = all.row(screen).count();
    let one = |desk: usize| {
        let its = desk == framed.desk();
        // The dot says which it is on: to choose that one changes nothing.
        let line = line(&all.name(screen, desk), Does::ToDesk(desk), false);
        checked(line, if its { Check::One } else { Check::None })
    };
    let more = line("A new desktop", Does::ToNewDesk, count >= desks::MOST);
    (0..count).map(one).chain([gap(), with_icon(more, Icon::More)]).collect()
}

/// What `screen` is called to the person: its maker and model, or the name
/// of its connector where it does not say them.
fn called(screen: &Output) -> String {
    let is = screen.physical_properties();
    let words = format!("{} {}", is.make.trim(), is.model.trim()).trim().to_owned();
    if words.is_empty() { screen.name() } else { words }
}

/// The lines of the menu of the screens but `own`. Two of the same maker
/// and model are told apart by their connectors.
pub(super) fn screens(shell: &Shell, own: &str) -> Lines {
    let all: Vec<(String, String)> =
        shell.windows.space.outputs().map(|screen| (screen.name(), called(screen))).collect();
    let others = all.iter().filter(|(name, _)| name != own);
    let one = |(name, words): &(String, String)| {
        let alike = all.iter().filter(|(_, other)| other == words).count() > 1;
        let words = if alike { format!("{words} ({name})") } else { words.clone() };
        line(&words, Does::ToScreen(name.clone()), false)
    };
    others.map(one).collect()
}
