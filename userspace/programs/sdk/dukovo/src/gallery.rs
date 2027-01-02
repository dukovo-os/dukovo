// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo gallery`: every control of DukUI in the window of the previews,
//! each with its code.
//!
//! The gallery is an app of the system, `dukui-gallery`, whose pages are
//! previews. Its code is built into the command, which writes it as a project
//! of its own beside the SDKs and shows that project's previews. A file is
//! written only where it differs, so that the second time Cargo has nothing
//! to build. The project of another release goes once this one's is opened.
//!
//! The list of its files is written by hand; a test holds it to what its
//! folder holds.

use std::fs;
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};

use crate::cli::{Command, Given, Group};
use crate::project::sdk_number;
use crate::{Env, preview};

/// The release this command belongs to, whose DukUI the gallery shows.
const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// `dukovo gallery`.
pub const GALLERY: Command = Command {
    name: "gallery",
    group: Some(Group::TheKit),
    operands: "[PAGE]",
    brief: "every control, with its code",
    help: "Opens the window of the previews with DukUI's gallery: every control on a\n\
           page, each with the code that makes it, and a field that finds one by its\n\
           name. PAGE is the page to begin with, such as sliders or lists. The first\n\
           time the gallery is built, which takes some minutes. Ctrl+C closes the window.",
    flags: &[],
    words: &[],
    run: Some(gallery),
};

/// The folder of the gallery's code from here.
macro_rules! gallery {
    ($($file:literal),+ $(,)?) => {
        &[$((
            $file,
            include_str!(concat!("../../../dukui/dukui-gallery/", $file)),
        )),+]
    };
}

/// The files of the gallery that its previews need.
const FILES: &[(&str, &str)] = gallery![
    "i18n/en-US/main.ftl",
    "src/code.rs",
    "src/main.rs",
    "src/pages/bars.rs",
    "src/pages/buttons.rs",
    "src/pages/charts.rs",
    "src/pages/choices.rs",
    "src/pages/containers.rs",
    "src/pages/display.rs",
    "src/pages/drawing.rs",
    "src/pages/fields.rs",
    "src/pages/files.rs",
    "src/pages/games.rs",
    "src/pages/lists.rs",
    "src/pages/merging.rs",
    "src/pages/mod.rs",
    "src/pages/numbers.rs",
    "src/pages/reading.rs",
    "src/pages/scenery.rs",
    "src/pages/sliders.rs",
    "src/pages/source.rs",
    "src/pages/text.rs",
    "src/pages/versions.rs",
    "src/pages/welcome.rs",
    "src/pages/work.rs",
    "src/previews.rs",
    "src/window.rs",
];

/// The rating that the page of drawing shows, which the kit's tests have.
const RATING: &str = include_str!("../../../dukui/dukui/tests/custom_widget/rating.rs");

/// The gallery's ID as a bundle's, which is in small letters.
const ID: &str = "org.dukovo.dukui-gallery";

/// What stands in the gallery's files and not in its project, and what is
/// there in its place: files that the project does not have, and the ID of
/// the system's own app.
const ELSEWHERE: [(&str, &str, &str); 3] = [
    ("src/main.rs", "#[cfg(test)]\nmod tests;\n", ""),
    ("src/pages/mod.rs", "#[path = \"../../../dukui/tests/custom_widget/rating.rs\"]\n", ""),
    ("src/window.rs", "org.dukovo.DukuiGallery", ID),
];

fn gallery(env: &Env, given: &Given) -> Result<()> {
    let page = match given.operands.as_slice() {
        [] => None,
        [page] => Some(known(page)?),
        [_, more, ..] => return Err(Error::new(format!("`{more}` is one word too many"))),
    };
    let all = env.home.data().join("gallery");
    let here = all.join(RELEASE);
    remove_others(&all, RELEASE);
    for (path, text) in project(&sdk_number(None)?) {
        write(&here.join(path), &text)?;
    }
    // The project is the gallery's, whatever the folder is that this was
    // typed in.
    preview::open(&Env { here, package: None, ..env.clone() }, page)
}

/// The pages by the names that `dukovo gallery` takes: each is a preview.
fn pages() -> impl Iterator<Item = &'static str> {
    let previews = FILES.iter().find(|(path, _)| *path == "src/previews.rs");
    let source = previews.map_or("", |(_, text)| *text);
    source.lines().filter_map(|line| line.strip_prefix("fn ")?.strip_suffix("() -> App {"))
}

/// `page`, if the gallery has it: the window would say so of another only
/// once all of it is built.
fn known(page: &str) -> Result<&'static str> {
    pages().find(|name| *name == page).ok_or_else(|| {
        let names: Vec<_> = pages().collect();
        Error::new(format!("the gallery has no page `{}`", page.escape_debug()))
            .hint(format!("Its pages are: {}.", names.join(", ")))
    })
}

/// Removes what is in `all` for another release than `release`: with what
/// Cargo built of it each takes gigabytes, and can be made again.
fn remove_others(all: &Path, release: &str) {
    let entries = fs::read_dir(all).into_iter().flatten().flatten();
    let is_folder = |entry: &fs::DirEntry| entry.file_type().is_ok_and(|kind| kind.is_dir());
    for other in entries.filter(|entry| entry.file_name() != release && is_folder(entry)) {
        // What stays only takes room, and the next time tries again.
        let _ = fs::remove_dir_all(other.path());
    }
}

/// The files of the gallery as a project of its own, for the SDK `sdk`.
fn project(sdk: &str) -> Vec<(PathBuf, String)> {
    let cargo = format!(
        "[package]\n\
         name = \"dukui-gallery\"\n\
         version = \"{RELEASE}\"\n\
         edition = \"2024\"\n\
         publish = false\n\
         \n\
         [dependencies]\n\
         dukui = {{ version = \"{RELEASE}\", features = [\"unstable-widget-api\"] }}\n\
         \n\
         [dev-dependencies]\n\
         dukui = {{ version = \"{RELEASE}\", features = [\"testing\"] }}\n\
         \n\
         [profile.dev.package]\n\
         dukui-render.opt-level = 2\n\
         fearless_simd.opt-level = 2\n\
         vello_common.opt-level = 2\n\
         vello_cpu.opt-level = 2\n\
         \n\
         [workspace]\n"
    );
    let bundle = format!(
        "id = \"{ID}\"\n\
         name = \"DukUI Gallery\"\n\
         icon = \"applications-graphics\"\n\
         sdk = \"{sdk}\"\n"
    );
    let own = FILES.iter().map(|(path, text)| {
        let mut text = (*text).to_owned();
        for (_, from, to) in ELSEWHERE.iter().filter(|(of, ..)| of == path) {
            text = text.replace(from, to);
        }
        (PathBuf::from(path), text)
    });
    let made = [("Cargo.toml", cargo), ("bundle.toml", bundle)];
    let made = made.map(|(path, text)| (PathBuf::from(path), text));
    let rating = (PathBuf::from("src/pages/rating.rs"), RATING.to_owned());
    own.chain(made).chain([rating]).collect()
}

/// Writes `text` to `path`, unless that is what it holds.
fn write(path: &Path, text: &str) -> Result<()> {
    if fs::read_to_string(path).is_ok_and(|held| held == text) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    }
    fs::write(path, text).context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use app_build::bundle::{Bundle, Kind};

    use super::*;
    use crate::outside::Scratch;

    /// The files below `folder`, by their paths from `all`.
    fn held(all: &Path, folder: &str, files: &mut Vec<String>) {
        for entry in fs::read_dir(all.join(folder)).unwrap() {
            let entry = entry.unwrap();
            let path = format!("{folder}/{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                held(all, &path, files);
            } else {
                files.push(path);
            }
        }
    }

    #[test]
    fn the_gallery_s_files_are_listed_as_its_folder_holds_them() {
        let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dukui/dukui-gallery");
        let mut files = Vec::new();
        held(&all, "i18n", &mut files);
        held(&all, "src", &mut files);
        files.retain(|path| path != "src/tests.rs");
        files.sort();
        let listed: Vec<_> = FILES.iter().map(|(path, _)| *path).collect();
        assert_eq!(listed, files);
    }

    #[test]
    fn the_gallery_s_project_names_no_file_outside_of_it() {
        for (path, from, _) in ELSEWHERE {
            let (_, text) = FILES.iter().find(|(file, _)| *file == path).unwrap();
            assert!(text.contains(from), "{path} has no {from:?}");
        }
        for (path, text) in project("1.0") {
            for outside in ["#[path", "mod tests;", "../../../"] {
                assert!(!text.contains(outside), "{} has {outside}", path.display());
            }
        }
        let made = |name: &str| {
            let (_, text) = project("1.0").into_iter().find(|(path, _)| path == name).unwrap();
            text.parse::<toml_edit::DocumentMut>().unwrap()
        };
        assert_eq!(made("bundle.toml")["sdk"].as_str(), Some("1.0"));
        assert_eq!(made("Cargo.toml")["dependencies"]["dukui"]["version"].as_str(), Some(RELEASE));
    }

    #[test]
    fn the_gallery_s_project_is_an_app() {
        let folder = Scratch::new("gallery-app");
        for (path, text) in project(&sdk_number(None).unwrap()) {
            write(&folder.0.join(path), &text).unwrap();
        }
        let bundle = Bundle::read(&folder.0).unwrap();
        assert_eq!(bundle.kind, Kind::App);
    }

    #[test]
    fn a_page_is_known_by_its_name_before_anything_is_built() {
        assert_eq!(pages().count(), FILES.iter().filter(|(path, _)| is_page(path)).count());
        assert_eq!(known("sliders").unwrap(), "sliders");
        let error = known("slider\n").unwrap_err().to_string();
        assert!(error.contains("no page `slider\\n`"), "{error}");
    }

    fn is_page(path: &str) -> bool {
        let name = path.strip_prefix("src/pages/");
        // Two of them are parts of the page of code.
        let others = ["mod.rs", "scenery.rs", "merging.rs", "versions.rs"];
        name.is_some_and(|name| !others.contains(&name))
    }

    #[test]
    fn the_gallery_of_another_release_goes_and_nothing_else() {
        let all = Scratch::new("gallery-others");
        for file in ["0.9.0/target/debug/big", "1.0.0/src/main.rs", "notes"] {
            write(&all.0.join(file), "x").unwrap();
        }
        remove_others(&all.0, "1.0.0");
        let mut left: Vec<_> =
            fs::read_dir(&all.0).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["1.0.0", "notes"]);
        remove_others(&all.0.join("none"), "1.0.0");
    }

    #[test]
    fn a_file_that_is_as_it_was_is_not_written_again() {
        let folder = Scratch::new("gallery");
        let path = folder.0.join("src/one.rs");
        write(&path, "one").unwrap();
        let first = fs::metadata(&path).unwrap().modified().unwrap();
        write(&path, "one").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), first);
        write(&path, "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
    }
}
