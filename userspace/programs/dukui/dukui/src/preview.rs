// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app on a developer's computer (ADR 1246 and 1247), with the feature
//! `preview`, which `dukovo` turns on and no bundle is built with.
//!
//! The app's test program runs one of its previews, or the app's own
//! program the app, and the variable `DUKUI_PREVIEW` says how. Alive
//! (`alive`), it runs as on Dukovo but for its platform: its windows are on
//! a [`dukui_host::Stage`], and the window of `dukovo preview` shows them
//! and says what the person does, over the program's standard input and
//! output. In variants (`variants`), each is shown by a `TestApp` of its
//! own, still, and its picture and what is wrong with it go to files.
//!
//! Nothing of it reaches the developer's own files or accounts: the app's
//! data folder and the home its choosers show are made for the run and go
//! with it (`stay`).

mod alive;
mod past;
mod stay;
mod variants;

use std::path::PathBuf;
use std::rc::Rc;

use dukui_host::report::{Ask, LIST, LIVE, Listed, MODE, PROJECT, RESOURCES};
use dukui_host::shown::{Allowed, Shown};
use dukui_platform::Platform;
use dukui_render::icon::IconSet;
use dukui_text::{Fonts, Shaper};

use crate::App;
use crate::error::{Error, Result};
use crate::host::AppHost;
use crate::i18n::Catalog;
use crate::image::Pictures;
use crate::network::Network;
use crate::permission::{PermissionKind, PermissionState};
use crate::testing::Previewed;
use crate::window_tree::env::Shared;

/// Does what the environment asks of the preview `what`, which `make` makes.
/// Returns whether it asked anything.
///
/// # Panics
///
/// When it cannot do it, so that the test that called it fails.
pub(crate) fn asked(what: &Previewed, make: &(dyn Fn() -> App + Sync)) -> bool {
    let Some(mode) = std::env::var_os(MODE) else { return false };
    let listed = Listed {
        test: what.test(),
        name: what.name.to_owned(),
        file: what.file.into(),
        line: what.line,
        golden: what.golden,
    };
    let done = if mode == LIST {
        listed.line().map(|line| println!("{line}"))
    } else if mode == LIVE {
        alive::run(make())
    } else {
        Ask::read(mode.as_ref()).and_then(|ask| variants::answer(&ask, &listed, make))
    };
    done.unwrap_or_else(|error| panic!("the preview {} cannot be shown: {error}", what.name));
    true
}

/// Whether the app's own program is to run alive in the window of `dukovo
/// preview`, as one with no previews is.
pub(crate) fn launches() -> bool {
    std::env::var_os(MODE).is_some_and(|mode| mode == LIVE)
}

/// Runs the app of the app's own program alive.
pub(crate) fn launch(app: App) -> Result {
    let id = app.id().to_owned();
    alive::run(app).map_err(|error| Error::new(format!("{id} cannot be previewed"), error))
}

/// Has the app of `host` be allowed what `shown` says: the network, and what
/// it asks the person for.
pub(crate) fn allow<P: Platform>(host: &mut AppHost<P>, shown: &Shown) {
    host.network_is(Network::parse(if shown.online() { "online" } else { "offline" }));
    let state = match shown.allowed {
        Allowed::AsAsked | Allowed::NoNetwork => PermissionState::NotAsked,
        Allowed::Everything => PermissionState::Granted,
        Allowed::Nothing => PermissionState::Denied,
    };
    for kind in PermissionKind::ALL {
        host.runtime_mut().permission_changed(kind, state);
    }
}

/// What the windows of an app that keeps `cache` bytes of its pictures are
/// shown with: the project's words and pictures, and Dukovo's fonts and
/// icons.
fn shared(cache: usize) -> Shared {
    let (project, resources) = (project(), resources());
    let catalog = catalog();
    let mut shared = Shared::new(Shaper::new(fonts(resources.as_ref())), catalog);
    shared.icons = Rc::new(icons(resources.as_ref()));
    shared.pictures = Rc::new(Pictures::new(project, cache));
    shared
}

/// The project's words, as they are in its files now.
fn catalog() -> Catalog {
    project().as_deref().map_or_else(Catalog::new, Catalog::read)
}

/// The folder of Dukovo's fonts as the window frames find them.
fn named_fonts() -> Option<PathBuf> {
    resources().map(|folder| folder.join("fonts"))
}

/// The project's folder.
fn project() -> Option<PathBuf> {
    let folder = std::env::var_os(PROJECT).or_else(|| std::env::var_os("CARGO_MANIFEST_DIR"))?;
    Some(PathBuf::from(folder))
}

/// The folder of Dukovo's time zones, where `dukovo` names one.
pub(crate) fn zones() -> Option<PathBuf> {
    resources().map(|folder| folder.join("zoneinfo"))
}

/// The folder of Dukovo's own fonts, icons and time zones, which `dukovo`
/// names.
fn resources() -> Option<PathBuf> {
    std::env::var_os(RESOURCES).map(PathBuf::from)
}

/// The fonts of `resources`, or without them those of the tests.
fn fonts(resources: Option<&PathBuf>) -> Fonts {
    match resources {
        Some(folder) => Fonts::from_index_file(&folder.join("fonts").join("index")),
        None => Fonts::for_tests(),
    }
}

/// The icons of `resources`, or without them those of the source tree.
fn icons(resources: Option<&PathBuf>) -> IconSet {
    let Some(folder) = resources.map(|folder| folder.join("icons")) else {
        return IconSet::for_tests();
    };
    IconSet::open(&folder).unwrap_or_else(|error| {
        crate::log::info(format_args!("no icon shows: {error}"));
        IconSet::empty(folder)
    })
}
