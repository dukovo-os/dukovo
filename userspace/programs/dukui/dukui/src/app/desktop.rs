// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app on Dukovo's desktop: one process, its connection to the window
//! server, and its start again after an update.

#[cfg(any(test, feature = "shell"))]
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;

#[cfg(any(test, feature = "shell"))]
use dukui_platform::Platform as _;
use dukui_platform::{PlatformError, Wayland, WindowOptions};
use serde_json::json;

use super::beside::{self, Copies};
use super::past::Asked;
use super::told::{HEARS, Told};
use super::{APP_NAME, App, Folders, checked_bundle, logged, name_in, opening_title};
use crate::about::Facts;
use crate::context;
use crate::error::{Error, Result};
use crate::file::service::Service;
use crate::host::first::FirstFrame;
use crate::host::{AppHost, OwnWindows};
use crate::i18n::{Catalog, Translations};
use crate::image::Pictures;
use crate::launch::single::{self, Joined};
use crate::launch::{self, Request};
use crate::log;
use crate::notification::Outbox;
use crate::rng::Rng;
use crate::stored::store::OWN;
use crate::window_tree::env::Shared;
use crate::{DateTime, Text};

/// Has the app say when its first window shows, as `dukovo run` asks.
const TELL: &str = "DUKUI_TELL";

/// The start of the line on the standard error that says it. JSON follows:
/// `after_ms`, `width` and `height`. `dukovo` reads it
/// (`sdk/dukovo/src/run/log.rs`).
const SHOWN: &str = "dukovo-shown: ";

/// Runs the app on the desktop that this process belongs to, as
/// [`App::launch`] says.
///
/// One that `waits` hands its files to the app that runs, or to one that
/// it starts, and returns once their windows are closed.
pub(super) fn run(mut app: App, waits: bool) -> Result {
    let started = sysapi::time::monotonic_ns();
    let bundle = match std::env::current_exe() {
        Ok(program) => checked_bundle(&app.id, &program)?,
        Err(_) => None,
    };
    let catalog = bundle.as_ref().map_or_else(Catalog::new, |(bundle, _)| Catalog::read(bundle));
    let named = name_in(&Translations::new(&["en-US"], &catalog)).map(|_| Text::message(APP_NAME));
    let facts = match &bundle {
        Some((bundle, manifest)) => Facts::of_bundle(named, bundle, manifest),
        None => Facts::of_system(named.unwrap_or_else(|| Text::data(&app.id))),
    };
    let bundle = bundle.map(|(bundle, _)| bundle);
    let in_bundle = bundle.is_some();
    let id = app.id.clone();
    let Some(windows) = app.take_windows(facts) else {
        return Err(Error::new(
            format!("{id} has no window to show"),
            "`App::window` names the function that makes the app's first window",
        ));
    };
    let request = Request::of_this_process(windows.opens.takes_line);
    if Asked::is_past() {
        return run_past(app, windows, catalog, bundle);
    }
    if waits && let Ok(Some(folder)) = single::folder() {
        let request = Request { waits, ..request };
        return single::join_and_wait(&folder, &id, &request, single::PATIENCE, start_quietly)
            .map_err(|error| Error::new(format!("{id} could not open the file"), error));
    }
    let serving = match joined(&id, &request, in_bundle) {
        Ok(Some(Joined::HandedOver)) => return Ok(()),
        Ok(Some(Joined::App(serving))) => Some(serving),
        Ok(None) => None,
        Err(error) => return Err(Error::new(format!("{id} could not start"), error)),
    };
    let folders = folders(&id, in_bundle);
    let past = Asked::of(&app, &folders.data)?;
    past.begins(&mut app);
    let data = folders.data.clone();
    let platform = Wayland::connect().map_err(|error| desktop_error(&id, &error))?;
    let mut host = app.host(platform, folders, catalog, bundle.clone())?;
    if past.records() {
        crate::game::replay::write_in(data.join(OWN));
        host.shows_beside(Copies::of_this_program(&data, host.waker(), None));
    }
    past.opens(&mut host, windows, request.told()).map_err(|error| desktop_error(&id, &error))?;
    host.send_notifications(Outbox::to_notifyd());
    host.serve(serving);
    if std::env::var_os(TELL).is_some_and(|tell| tell == "1") {
        host.tell_first_frame(started, |FirstFrame { after_ms, size }| {
            let shown = json!({ "after_ms": after_ms, "width": size.width, "height": size.height });
            eprintln!("{SHOWN}{shown}");
        });
    }
    let ran =
        if past.leaves() { run_developed(&mut host, &past, bundle.as_deref()) } else { host.run() };
    let again = host.starts_again();
    // With it go the app's lock and its last notifications.
    drop(host);
    if again {
        start_again(in_bundle);
    }
    ran.map_err(|error| Error::new(format!("{id} stopped: its window could not go on"), error))
}

/// Runs `app` as the copy that shows it as it was, for the app that started
/// it ([`beside`]).
fn run_past(
    mut app: App,
    windows: OwnWindows,
    catalog: Catalog,
    bundle: Option<PathBuf>,
) -> Result {
    let id = app.id.clone();
    // The app's own words go where its errors do from here on.
    let to = sysapi::output::take()
        .map_err(|error| Error::new(format!("{id} cannot say that it shows its past"), error))?;
    let folders = folders(&id, bundle.is_some());
    let past = Asked::of(&app, &folders.data)?;
    past.begins(&mut app);
    let platform = Wayland::connect().map_err(|error| desktop_error(&id, &error))?;
    let mut host = app.host(platform, folders, catalog, bundle)?;
    let shown = past.opens(&mut host, windows, Request::default());
    shown.and_then(|()| beside::run_past(&mut host, to)).map_err(|error| desktop_error(&id, &error))
}

impl App {
    /// Runs the app as [`App::launch_as_desktop`] says.
    #[cfg(any(test, feature = "shell"))]
    pub(crate) fn run_as_desktop(mut self, connection: UnixStream) -> Result {
        let id = self.id.clone();
        let platform =
            Wayland::from_socket(connection).map_err(|error| desktop_error(&id, &error))?;
        if !platform.is_desktop() {
            return Err(Error::new(
                format!("{id} cannot start: the window server did not start it as its desktop"),
                "only what the window server runs as the desktop is one",
            ));
        }
        let panels = std::mem::take(&mut self.panels);
        let folders = folders(&id, false);
        let mut host = self.host(platform, folders, Catalog::new(), None)?;
        host.be_desktop(panels);
        host.send_notifications(Outbox::to_notifyd());
        match host.run() {
            Ok(()) | Err(PlatformError::Gone) => Ok(()),
            Err(error) => Err(Error::new(format!("{id} stopped: it could not go on"), error)),
        }
    }

    /// Starts the app on `platform`, with its files in `folders`, the
    /// messages of `catalog` and, for one in a bundle, the bundle's folder:
    /// its models are made, and it has no window yet.
    fn host(
        self,
        platform: Wayland,
        folders: Folders,
        catalog: Catalog,
        bundle: Option<PathBuf>,
    ) -> Result<AppHost<Wayland>> {
        let id = self.id.clone();
        let image_cache = self.image_cache;
        let mut runtime = self.start(Box::new(DateTime::now), Rng::from_system(), folders);
        let service = Service::of_the_person();
        if let Some(desk) = context::desk() {
            desk.keep_with(service.as_ref());
        }
        runtime.hand_over_by(service);
        runtime.store().listen();
        let options = WindowOptions {
            title: opening_title(&id, &catalog),
            app_id: id.clone(),
            ..WindowOptions::default()
        };
        let shaper = dukui_text::Shaper::new(logged(dukui_text::Fonts::system()));
        let mut shared = Shared::new(shaper, catalog);
        shared.pictures = Rc::new(Pictures::new(bundle, image_cache).online());
        let mut host =
            AppHost::start(platform, runtime, shared, options, sysapi::time::monotonic_ns)
                .map_err(|error| desktop_error(&id, &error))?;
        host.follow_machine();
        Ok(host)
    }
}

/// The folders of the app `id`, which is in a bundle or not.
fn folders(id: &str, in_bundle: bool) -> Folders {
    let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    Folders::of(id, &home, in_bundle)
}

/// Runs the app of `host` as [`AppHost::run`] does, for `dukovo run
/// --watch`: it reads its words and pictures again from `bundle` when they
/// change, and leaves its recording when its next version comes.
fn run_developed(
    host: &mut AppHost<Wayland>,
    past: &Asked,
    bundle: Option<&Path>,
) -> std::result::Result<(), PlatformError> {
    match Told::hear(host.waker()) {
        Ok(()) => {
            past.forget_left();
            eprintln!("{HEARS}");
        }
        Err(error) => {
            log::info(format_args!("the app begins afresh at each change: {error}"));
        }
    }
    host.run_with(|host| {
        match Told::take() {
            Some(Told::End) => {
                host.games_leave();
                past.leave(host);
                return false;
            }
            Some(Told::Reread) => {
                host.read_again(bundle.map_or_else(Catalog::new, Catalog::read));
            }
            None => {}
        }
        true
    })
}

/// Has the program start again as it is installed now, without the files
/// and links it was started with: the windows that show them open again as
/// they were.
fn start_again(in_bundle: bool) {
    if in_bundle {
        // The sandbox holds the version that it was made for, so what made
        // it makes another for the new one.
        std::process::exit(manifest::bundle::START_AGAIN);
    }
    let started = std::env::current_exe().and_then(|program| {
        std::process::Command::new(program).args(launch::own_arguments()).spawn()
    });
    // The child is left to run on: this process ends at once.
    if let Err(error) = started {
        log::info(format_args!("the app could not be started again: {error}"));
    }
}

/// Starts this program as the app, in no window until a launch asks for one.
fn start_quietly() -> std::io::Result<()> {
    let mut app = std::process::Command::new(std::env::current_exe()?);
    app.env(launch::STARTED_FOR, "client").env_remove(launch::ACTIVATION_TOKEN);
    // It outlives the terminal's program that waits here, and says nothing
    // in between.
    app.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    app.spawn().map(drop)
}

/// Finds out whether this process is the app `id`, or hands `request` to
/// the one that is. None where nothing can tell, as outside a session: the
/// app then runs beside any other of its ID.
fn joined(id: &str, request: &Request, in_bundle: bool) -> std::io::Result<Option<Joined>> {
    let service = single::Service::of(in_bundle);
    match single::folder() {
        Ok(Some(folder)) => {
            single::join(&folder, id, request, &service, single::PATIENCE).map(Some)
        }
        Ok(None) => Ok(None),
        Err(error) => {
            log::info(format_args!("the app cannot tell whether it runs already: {error}"));
            Ok(None)
        }
    }
}

/// The error of an app `id` that cannot reach the desktop, or that the
/// desktop cannot give a window.
fn desktop_error(id: &str, error: &PlatformError) -> Error {
    match error {
        PlatformError::Lacks(what) => Error::new(
            format!("{id} cannot start: the desktop lacks {what}, which DukUI needs"),
            error,
        ),
        _ => Error::new(format!("{id} cannot start: it cannot reach the desktop"), error),
    }
}
