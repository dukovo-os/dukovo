// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app in a window of the developer's own system, where there is no
//! Dukovo desktop (ADR 1246).
//!
//! `cargo run` shows an app as Dukovo would: its windows are in Dukovo's
//! frames, over Dukovo's wallpaper, and its files are made for the run
//! ([`run`], in debug builds alone). The window of `dukovo preview` is a
//! program of the developer's like any other: the system frames it, and it
//! keeps its files ([`launch`]).

use std::path::PathBuf;

#[cfg(not(target_os = "macos"))]
use dukui_host::report::HOME;
use dukui_host::shown::{Allowed, Shown};
use dukui_host::window::{self, Show};
use dukui_host::{Dress, Icon, Kit, Stage};
use dukui_platform::{Size, WindowOptions};

#[cfg(not(target_os = "macos"))]
use super::stay::Stay;
use super::{allow, kit, no_window, shared_of};
use crate::app::{App, Folders, opening_title};
#[cfg(not(target_os = "macos"))]
use crate::app::{
    beside::{Copies, run_past},
    past::Asked,
};
#[cfg(not(target_os = "macos"))]
use crate::file::within::keep_within;
use crate::host::AppHost;
use crate::i18n::Catalog;
use crate::launch::Request;
use crate::rng::Rng;
use crate::time::settings;
use crate::{DateTime, Error, Result};

/// The size a window has until the app says one, in points.
const FIRST: Size = Size { width: 960, height: 640 };

/// Runs the app that `make` makes in a window with the system's own frame,
/// and returns once its last window closed. The window's ID for the system
/// is `id`, its icon is the SVG or PNG image `icon` where the system shows
/// one of the window's own, and what the app stores goes into `data`. The app
/// is made on a thread of its own, since macOS keeps the program's first for
/// the window.
///
/// Only the windows of `dukovo preview` and `dukovo trace` start so. What an
/// app is allowed on Dukovo by its person is allowed here, and what only
/// Dukovo has, as its notifications, is not there.
///
/// # Errors
///
/// When there is no desktop to show a window on, or it goes, and when the
/// app has no window.
pub fn launch(
    id: &str,
    icon: &[u8],
    data: PathBuf,
    make: impl FnOnce() -> App + Send + 'static,
) -> Result {
    settings::follow_computer();
    // It is no app of the project in the current folder.
    let show = showing(id, Dress::Bare, Kit { icon: Icon::new(icon.to_vec()), ..kit() });
    let ran = window::show(show, move |stage| kept(make(), stage, data));
    ran.unwrap_or_else(|error| Err(not_shown(id, &error)))
}

/// Runs `app` as Dukovo's desktop would show it, until its last window
/// closed. It begins with a recording if `dukovo replay` names one.
///
/// macOS wants the program's first thread for the window, and an app cannot
/// be moved to another.
#[cfg(not(target_os = "macos"))]
#[cfg_attr(
    any(feature = "wayland", test, not(debug_assertions)),
    expect(dead_code, reason = "an app is on the window server there, or is not for this system")
)]
pub(crate) fn run(mut app: App) -> Result {
    settings::follow_computer();
    let id = app.id().to_owned();
    let failed = |error: std::io::Error| Error::new(format!("{id} cannot start"), error);
    // A copy that shows the app's past says so to the app that started it,
    // which has the folders they share.
    let is_past = Asked::is_past();
    let says = is_past.then(sysapi::output::take).transpose().map_err(failed)?;
    let shared = std::env::var_os(HOME).filter(|_| is_past).map(PathBuf::from);
    let stay = Stay::new(shared).map_err(failed)?;
    let past = Asked::of(&app, &stay.data())?;
    past.begins(&mut app);
    if past.is_of_a_file() {
        keep_within(stay.root().to_owned());
    }
    let ran = window::show_beside(showing(&id, Dress::Dukovo, kit()), |stage| {
        let (mut host, windows, _) = super::alive::start(app, stage, &freely(), &stay)?;
        let failed = |error| Error::new(format!("{id} could not start"), error);
        if past.records() && !is_past {
            let home = Some((HOME, stay.root().to_owned()));
            host.shows_beside(Copies::of_this_program(&stay.data(), host.waker(), home));
        }
        past.opens(&mut host, windows, Request::default()).map_err(failed)?;
        let ran = match says {
            Some(says) => run_past(&mut host, says),
            None => host.run(),
        };
        ran.map_err(|error| stopped(&id, error))
    });
    ran.unwrap_or_else(|error| Err(not_shown(&id, &error)))
}

/// The usual look, with everything allowed: nobody is there to answer.
fn freely() -> Shown {
    Shown { allowed: Allowed::Everything, ..Shown::default() }
}

/// How the window of the app `id` is shown, whose frames are drawn with
/// `kit`.
fn showing(id: &str, dress: Dress, kit: Kit) -> Show {
    Show { id: id.to_owned(), dress, look: Shown::default().look(), follow: true, kit, size: FIRST }
}

/// Runs `app` on `stage` with its files in `data`.
fn kept(app: App, stage: Stage, data: PathBuf) -> Result {
    let id = app.id().to_owned();
    // English, which the program carries, is all it is in.
    let catalog = Catalog::new();
    let title = opening_title(&id, &catalog);
    let shared = shared_of(None, catalog, app.image_cache_size());
    let (_, runtime, windows) =
        app.start_with_window(Box::new(DateTime::now), Rng::from_system(), Folders::in_data(data));
    let windows = windows.ok_or_else(|| no_window(&id))?;
    let options = WindowOptions { title, app_id: id.clone(), ..WindowOptions::default() };
    let failed = |error| Error::new(format!("{id} could not start"), error);
    let mut host = AppHost::start(stage, runtime, shared, options, sysapi::time::monotonic_ns)
        .map_err(failed)?;
    allow(&mut host, &freely());
    host.open_first(windows, Request::default()).map_err(failed)?;
    host.run().map_err(|error| stopped(&id, error))
}

fn stopped(id: &str, error: impl std::fmt::Display) -> Error {
    Error::new(format!("{id} stopped: its window could not go on"), error)
}

fn not_shown(id: &str, error: &window::ShowError) -> Error {
    Error::new(format!("{id} cannot open a window here"), error)
}
