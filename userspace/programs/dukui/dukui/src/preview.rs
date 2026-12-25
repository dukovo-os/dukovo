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
//!
//! With the feature `window` an app that `cargo run` starts opens a window
//! of the developer's own system, and so does the window of `dukovo
//! preview`, which is an app of DukUI's too ([`native`]).

mod alive;
#[cfg(all(feature = "window", not(target_os = "radix")))]
pub mod native;
mod past;
mod stay;
mod variants;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dukui_host::report::{Ask, LIST, LIVE, Listed, MODE, PROJECT, RESOURCES};
use dukui_host::shown::{Allowed, Shown};
use dukui_host::{Icon, Kit};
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
        page: what.page,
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

/// The error of an app that names no window of its own.
fn no_window(id: &str) -> Error {
    Error::new(
        format!("{id} has no window to show"),
        "`App::window` names the function that makes the app's first window",
    )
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
    shared_of(project(), catalog(), cache)
}

/// The same for an app whose pictures are in `folder` and whose words are
/// in `catalog`.
fn shared_of(folder: Option<PathBuf>, catalog: Catalog, cache: usize) -> Shared {
    let resources = resources();
    let mut shared = Shared::new(Shaper::new(fonts(resources.as_ref())), catalog);
    shared.icons = Rc::new(icons(resources.as_ref()));
    shared.pictures = Rc::new(Pictures::new(folder, cache));
    shared
}

/// The project's words, as they are in its files now.
fn catalog() -> Catalog {
    project().as_deref().map_or_else(Catalog::new, Catalog::read)
}

/// What the frames of the app's windows are drawn with.
fn kit() -> Kit {
    let resources = resources();
    let icon = project().and_then(|project| own_icon(&project, resources.as_deref()));
    Kit { resources, icon }
}

/// The icon that _bundle.toml_ in the folder `project` names: one of the set
/// in `resources`, or a file of the project. What is wrong with it `dukovo
/// check` says, and the frames then have none.
fn own_icon(project: &Path, resources: Option<&Path>) -> Option<Icon> {
    let bundle: toml::Table = fs::read_to_string(project.join("bundle.toml")).ok()?.parse().ok()?;
    let name = bundle.get("icon")?.as_str()?;
    let is_file = Path::new(name).extension().is_some();
    let file = match resources {
        _ if is_file => project.join(name),
        Some(folder) => folder.join("icons").join(format!("{name}.svg")),
        None => return None,
    };
    Icon::new(fs::read(file).ok()?)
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
/// names. An app that Cargo runs finds that of the SDK it is built with.
fn resources() -> Option<PathBuf> {
    std::env::var_os(RESOURCES)
        .map(PathBuf::from)
        .or_else(|| of_toolchain(Path::new(&std::env::var_os("CARGO")?)))
}

/// The folder with the resources of the SDK whose toolchain has the program
/// `cargo`: `dukovo.toml` in the toolchain names the SDK's package, which
/// the one that has them is beside. None for a toolchain of Rust's own.
fn of_toolchain(cargo: &Path) -> Option<PathBuf> {
    let made_of = cargo.parent()?.with_file_name("dukovo.toml");
    let made_of: toml::Table = fs::read_to_string(made_of).ok()?.parse().ok()?;
    let package = Path::new(made_of.get("package")?.as_str()?);
    Some(package.with_file_name("dev")).filter(|folder| folder.join("fonts/index").is_file())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_the_sdk_s_cargo_runs_finds_its_fonts() {
        let home = std::env::temp_dir().join(format!("dukui-toolchain-{}", std::process::id()));
        let (tools, dev) = (home.join("toolchain"), home.join("sdk/dev"));
        fs::create_dir_all(dev.join("fonts")).unwrap();
        fs::create_dir_all(tools.join("bin")).unwrap();
        let cargo = tools.join("bin/cargo");
        assert_eq!(of_toolchain(&cargo), None, "it is Rust's own");
        let made_of = toml::Table::from_iter([(
            "package".to_owned(),
            home.join("sdk/rust").to_str().unwrap().into(),
        )]);
        fs::write(tools.join("dukovo.toml"), made_of.to_string()).unwrap();
        assert_eq!(of_toolchain(&cargo), None, "it has no fonts");
        fs::write(dev.join("fonts/index"), "").unwrap();
        assert_eq!(of_toolchain(&cargo), Some(dev));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_icon_is_the_one_bundle_toml_names_from_the_set_or_the_project() {
        const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#;
        let home = std::env::temp_dir().join(format!("dukui-icon-{}", std::process::id()));
        let (project, set) = (home.join("notes"), home.join("dev"));
        for folder in [&project, &set.join("icons")] {
            fs::create_dir_all(folder).unwrap();
        }
        let has = |bundle: &str| {
            fs::write(project.join("bundle.toml"), bundle).unwrap();
            own_icon(&project, Some(&set)).is_some()
        };
        assert!(own_icon(&project, Some(&set)).is_none(), "no bundle.toml is there");
        assert!(!has("icon = \"note\""), "the set has no such icon");
        fs::write(set.join("icons/note.svg"), ICON).unwrap();
        assert!(has("icon = \"note\""));
        assert!(own_icon(&project, None).is_none(), "there is no set");
        assert!(!has("icon = \"art/notes.svg\""), "the project has no such file");
        fs::create_dir_all(project.join("art")).unwrap();
        fs::write(project.join("art/notes.svg"), ICON).unwrap();
        assert!(has("icon = \"art/notes.svg\""));
        fs::write(project.join("art/notes.svg"), "<svg").unwrap();
        assert!(!has("icon = \"art/notes.svg\""), "it is no picture");
        assert!(!has("icon = 7") && !has("icon ="));
        fs::remove_dir_all(home).unwrap();
    }
}
