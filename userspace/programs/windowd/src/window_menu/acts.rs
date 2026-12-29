// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the lines of a window's menu do, but for what the manager has a
//! hand in.

use std::collections::BTreeSet;

use smithay::desktop::Window;

use super::Does;
use super::lines::named_app;
use crate::manager;
use crate::screen_picture;
use crate::settings::Choice as Kept;
use crate::shell::Shell;
use crate::windows::Framed;
use crate::windows::desks::Desk;

/// Shows `window`, which is minimized or on a desktop that does not show,
/// where it is, with the keyboard.
fn bring_back(shell: &mut Shell, window: &Window) {
    let Some(framed) = shell.windows.framed(window) else { return };
    let (screen, desk) = (framed.screen().to_owned(), framed.desk());
    shell.show_desk(&screen, desk);
    shell.focus(Some(window));
}

/// Moves `window` to a new desktop behind the last of its screen.
fn to_new_desk(shell: &mut Shell, window: &Window) {
    let Some(screen) = shell.windows.framed(window).map(|framed| framed.screen().to_owned()) else {
        return;
    };
    let before = shell.windows.desks().row(&screen).count();
    shell.change_desks(&screen, Desk::Append, None);
    if shell.windows.desks().row(&screen).count() > before {
        shell.windows.move_to_desk(window, &screen, before);
        shell.pass_on();
    }
}

/// Has `app` share its windows' title bars, or not, now and from the next
/// sign-in on.
fn share_bar(shell: &mut Shell, app: String, shares: bool) {
    shell.title_bars.set(&app, shares);
    shell.settle_bars();
    shell.chosen.push((app, shares));
}

/// Has `app` be one of `apps`, which the settings have as `entry` of
/// `group`, or no more, now and from the next sign-in on.
fn keep(
    apps: &mut BTreeSet<String>,
    chose: &mut Vec<Kept>,
    (group, entry): (&'static str, &str),
    (app, on): (String, bool),
) {
    if on {
        apps.insert(app.clone());
    } else {
        apps.remove(&app);
    }
    let entry = Some(entry.to_owned());
    chose.push(Kept { group, entry, key: app, value: on.into(), layout: None });
}

/// Does what the person chose for `window`, but for what the manager itself
/// has a hand in: to move, to resize and to close it.
pub fn act(shell: &mut Shell, window: &Window, does: Does) {
    match does {
        Does::Restore if shell.windows.framed(window).is_some_and(Framed::minimized) => {
            bring_back(shell, window);
        }
        Does::Restore => shell.windows.restore(window),
        Does::Maximize => shell.windows.maximize(window),
        Does::Minimize => shell.minimize(window),
        Does::Above(on) => shell.keep_above(window, on),
        Does::Everywhere(on) => {
            shell.windows.show_everywhere(window, on);
            shell.pass_on();
        }
        Does::Hide(on) => {
            if let Some(app) = named_app(window) {
                let Shell { windows, chose, .. } = &mut *shell;
                keep(&mut windows.hidden, chose, ("previews", "hidden"), (app, on));
            }
        }
        Does::KeepOut(on) => {
            if let Some(app) = named_app(window) {
                let Shell { windows, chose, .. } = &mut *shell;
                keep(&mut windows.kept_out, chose, ("capture", "kept_out"), (app, on));
            }
        }
        Does::SharesBar(shares) => {
            if let Some(app) = named_app(window) {
                share_bar(shell, app, shares);
            }
        }
        // A program that drives the desktop has none taken: this one shows
        // what is private in the window, too.
        Does::Picture if shell.clipboard.inputs.driven => {}
        Does::Picture => {
            shell.picture_asked = Some(screen_picture::Asked::Window(window.clone()));
        }
        Does::ToDesk(desk) => {
            let screen = shell.windows.framed(window).map(|framed| framed.screen().to_owned());
            if let Some(screen) = screen {
                shell.windows.move_to_desk(window, &screen, desk);
                shell.pass_on();
            }
        }
        Does::ToNewDesk => to_new_desk(shell, window),
        Does::ToScreen(screen) => {
            let desk = shell.windows.shown_desk(&screen);
            shell.windows.move_to_desk(window, &screen, desk);
            shell.pass_on();
        }
        Does::MoveOut => {
            shell.move_tab_out(window, None);
            shell.focus(Some(window));
        }
        Does::CloseTab => manager::close(shell, window),
        Does::CloseOthers => shell.close_other_tabs(window),
        Does::Move | Does::Size | Does::Close => {}
    }
    shell.changed.windows = true;
}
