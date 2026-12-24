// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures into files and onto the clipboard, and what is read of the
//! app's folder.

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use app_build::bundle::Bundle;
use app_build::recorded;
use app_watch::Project;
use app_watch::previews::{self, Program, Question, Stop};
use dukui::RelativePath;
use dukui::clipboard::ClipboardData;
use dukui::image::ImageKind;
use dukui::prelude::*;
use dukui_host::report::{Listed, stem};

use super::Window;
use super::command::PreviewCommand;
use super::editor::Spot;
use super::viewing::View;
use crate::session::screen::Starts;

/// A picture on its way into a file.
pub enum Picture {
    /// Its pixels.
    Drawn(Image),
    /// The bytes of its PNG.
    Written(Arc<[u8]>),
}

impl Picture {
    /// The bytes of its file.
    fn bytes(&self) -> Result<Arc<[u8]>, String> {
        match self {
            Picture::Drawn(image) => {
                let bytes = image.encode(ImageKind::Png).map_err(|error| error.to_string())?;
                Ok(bytes.into())
            }
            Picture::Written(bytes) => Ok(Arc::clone(bytes)),
        }
    }
}

impl<S: Starts + 'static> Window<S> {
    /// The picture that is chosen in the middle of the window, and the name
    /// of its file.
    pub(super) fn picture(&self) -> Option<(String, Picture)> {
        let file = |variant: &str| {
            let test = self.found().map_or("", |found| found.listed.test.as_str());
            format!("{}-{variant}.png", stem(test))
        };
        match self.viewing.get().view {
            View::One | View::Reader => {
                let scene = self.session.screen().scene()?;
                let name = if self.with.get().changed() == 0 { "usual" } else { "changed" };
                Some((file(name), Picture::Drawn(scene.picture.whole()?)))
            }
            View::All => {
                let cell = self.chosen_cell()?;
                Some((file(&cell.variant), Picture::Written(cell.picture.clone()?)))
            }
            View::Differences => {
                let chosen = self.chosen_difference()?;
                let bytes = fs::read(&chosen.now).ok()?;
                Some((format!("{}.png", chosen.name), Picture::Written(bytes.into())))
            }
        }
    }

    pub(super) fn save_picture(&mut self, cx: &mut Cx<Self>) {
        if let Some((name, _)) = self.picture() {
            let request = FileRequest::save(name).kinds([FileKind::Png]);
            cx.save_file(request, PreviewCommand::SaveInto);
        }
    }

    pub(super) fn save_into(&mut self, file: FileRef, cx: &mut Cx<Self>) {
        let Some((_, picture)) = self.picture() else { return };
        let write = move || {
            let name = file.name();
            let written = match picture.bytes() {
                Ok(bytes) => file.write_blocking(&bytes).map_err(|error| error.reason()),
                Err(reason) => Err(Text::data(&reason)),
            };
            match written {
                Ok(()) => Ok(t!("files-written", name = name)),
                Err(reason) => Err(t!("files-not-written", name = name, reason = reason)),
            }
        };
        cx.spawn_blocking(write, PreviewCommand::Done);
    }

    pub(super) fn copy_picture(&mut self, cx: &mut Cx<Self>) {
        match self.picture().map(|(_, picture)| picture.bytes()) {
            Some(Ok(bytes)) => {
                cx.copy(ClipboardData::image(bytes.to_vec()));
                cx.show_note(t!("files-copied"));
            }
            Some(Err(reason)) => _ = cx.show_note(t!("files-not-copied", reason = reason)),
            None => {}
        }
    }

    /// Writes the pictures of all previews, or of the `chosen` one, in every
    /// variant into `folder`.
    pub(super) fn save_all_into(&mut self, folder: FileRef, chosen: bool, cx: &mut Cx<Self>) {
        let mut programs = self.session.programs();
        if chosen {
            let test = self.found().map(|found| found.listed.test.clone());
            for (_, listed) in &mut programs {
                listed.retain(|one| Some(&one.test) == test.as_ref());
            }
            programs.retain(|(_, listed)| !listed.is_empty());
        }
        let stop = Stop::default();
        // The one before, if it still writes, is not wanted any more.
        self.writing = Writing(Some(stop.clone()));
        cx.show_note(t!("files-writing"));
        let write = move || match write_all(&programs, &folder, &stop) {
            Ok(count) => Ok(t!("files-all-written", count = count, name = folder.name())),
            Err(reason) => Err(t!("files-not-all-written", reason = reason)),
        };
        cx.spawn_blocking(write, PreviewCommand::Done);
    }

    /// Writes a test into the project that begins after `step` of what is
    /// written down in `recording`.
    pub(super) fn write_test(&mut self, recording: PathBuf, step: u64, cx: &mut Cx<Self>) {
        let folder = self.session.project().folder.clone();
        let write = move || test_in(&folder, &recording, step);
        cx.spawn_blocking(write, |written: Result<(String, Spot), String>| match written {
            Ok((name, spot)) => {
                PreviewCommand::TestWritten(t!("files-test-written", name = name), spot)
            }
            Err(reason) => PreviewCommand::Done(Err(t!("files-test-not-written", reason = reason))),
        });
    }

    /// Shows the previews of the app in `folder`, with the `dukovo` that
    /// started this window.
    pub(super) fn open_folder(&mut self, folder: &FileRef, cx: &mut Cx<Self>) {
        if let Err(reason) = preview(&self.session.project().wrapper, &folder.path()) {
            cx.show_note(t!("files-not-opened", name = folder.name(), reason = reason));
        }
    }
}

/// Ends the writing of many pictures when another takes its place, or the
/// window closes.
#[derive(Default)]
pub struct Writing(Option<Stop>);

impl Drop for Writing {
    fn drop(&mut self) {
        if let Some(stop) = &self.0 {
            stop.stop();
        }
    }
}

/// The longest recording that a test is made of, in bytes: ten times what an
/// afternoon in an app takes. It goes into the project, and its history.
const RECORDING_MOST: u64 = 1 << 20;

/// Writes a test into the project in `folder` that begins after `step` of
/// the `recording`, and gives its name and where the person writes on.
fn test_in(folder: &Path, recording: &Path, step: u64) -> Result<(String, Spot), String> {
    let mut text = String::new();
    let read = File::open(recording)
        .and_then(|file| file.take(RECORDING_MOST + 1).read_to_string(&mut text));
    match read.map(|length| length as u64 > RECORDING_MOST) {
        Ok(false) => {}
        Ok(true) => return Err("there are too many steps before it".to_owned()),
        Err(error) => return Err(error.to_string()),
    }
    let written = recorded::write(folder, step, &text).map_err(|error| error.message)?;
    let line = u32::try_from(written.line).unwrap_or(1);
    Ok((written.name, Spot::new(&folder.join(written.file), line, 1)))
}

/// Writes the pictures of `programs` into `folder`, each as it is made, and
/// gives how many there are.
fn write_all(
    programs: &[(Program, Vec<Listed>)],
    folder: &FileRef,
    stop: &Stop,
) -> Result<usize, String> {
    let question = Question {
        variants: app_watch::variants(),
        pictures: true,
        findings: false,
        in_turn: false,
    };
    let (mut count, mut wrong) = (0, None);
    for (program, listed) in programs {
        let answered = previews::ask(program, listed, &question, stop, |listed, seen| {
            let Some(picture) = seen.picture.as_ref().filter(|_| wrong.is_none()) else { return };
            let name = format!("{}-{}.png", stem(&listed.test), seen.variant);
            match write(picture, folder, &name) {
                Ok(()) => count += 1,
                Err(reason) => {
                    wrong = Some(reason);
                    stop.stop();
                }
            }
        });
        if let Some(reason) = wrong {
            return Err(reason);
        }
        if answered.map_err(|error| error.to_string())?.is_none() {
            break;
        }
    }
    Ok(count)
}

/// Writes the picture in the file `from` into `folder` under `name`, where
/// it takes the place of one that is there.
fn write(from: &Path, folder: &FileRef, name: &str) -> Result<(), String> {
    let bytes = fs::read(from).map_err(|error| error.to_string())?;
    let written = RelativePath::new(name)
        .and_then(|path| folder.child_blocking(&path))
        .or_else(|_| folder.create_blocking(name))
        .and_then(|file| file.write_blocking(&bytes));
    written.map_err(|error| format!("{name}: {}", error.reason().in_english()))
}

/// Starts `dukovo preview` in `folder`, whose window is one of its own.
fn preview(dukovo: &Path, folder: &Path) -> Result<(), String> {
    if !folder.join("bundle.toml").is_file() {
        return Err("it has no bundle.toml, which every app has".to_owned());
    }
    let mut command = Command::new(dukovo);
    command.arg("preview").current_dir(folder);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    app_watch::in_a_group(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let waits = thread::Builder::new().name("another-app".into()).spawn(move || child.wait());
    waits.map(drop).map_err(|error| error.to_string())
}

/// The name of the app of `project`.
pub(super) fn name_of(project: &Project) -> String {
    let read = Bundle::read(&project.folder);
    read.map_or_else(|_| project.package.name.clone(), |bundle| bundle.name)
}

/// The languages that the app in `folder` has words in.
pub(super) fn languages_of(folder: &Path) -> Vec<String> {
    let Ok(folders) = fs::read_dir(folder.join("i18n")) else { return Vec::new() };
    let folders = folders.filter_map(Result::ok).filter(|one| one.path().is_dir());
    folders.filter_map(|one| one.file_name().into_string().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of a test's own, gone when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let name = format!("dukovo-preview-files-{name}-{}", std::process::id());
            let folder = Folder(std::env::temp_dir().join(name));
            fs::create_dir_all(folder.0.join("src")).unwrap();
            folder
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_test_is_written_from_a_recording_that_is_read_whole_or_not_at_all() {
        let app = Folder::new("test");
        app.write("Cargo.toml", "[package]\nname = \"notes\"\nversion = \"0.1.0\"\n");
        let main = "fn notes() -> App {\n    App::new(\"org.example.notes\")\n}\n\n\
                    fn main() -> dukui::Result {\n    notes().launch()\n}\n";
        let main = app.write("src/main.rs", main);
        let recording = app.write("steps", "{}\n");
        let (name, spot) = test_in(&app.0, &recording, 12).unwrap();
        assert_eq!(name, "after_step_12");
        assert_eq!(spot.file, main.display().to_string());
        let written = fs::read_to_string(&main).unwrap();
        let line = written.lines().nth(spot.line as usize - 1).unwrap();
        assert!(line.contains("app.expect("), "{line}");

        let long = "x".repeat(usize::try_from(RECORDING_MOST).unwrap() + 1);
        app.write("steps", &long);
        assert!(test_in(&app.0, &recording, 13).is_err());
        assert_eq!(fs::read_to_string(&main).unwrap(), written, "the project is as it was");
    }

    #[test]
    fn the_app_has_the_languages_that_have_a_folder() {
        let app = Folder::new("names");
        assert_eq!(languages_of(&app.0), Vec::<String>::new());
        for language in ["de", "en-US"] {
            fs::create_dir_all(app.0.join("i18n").join(language)).unwrap();
        }
        app.write("i18n/README.md", "");
        let mut languages = languages_of(&app.0);
        languages.sort();
        assert_eq!(languages, ["de", "en-US"]);
    }

    #[test]
    fn another_folder_is_opened_only_if_an_app_is_in_it() {
        let folder = Folder::new("other");
        let why = preview(Path::new("no-such-program"), &folder.0).unwrap_err();
        assert!(why.contains("bundle.toml"), "{why}");
        folder.write("bundle.toml", "");
        // There is an app, and the program is started.
        let why = preview(Path::new("no-such-program"), &folder.0).unwrap_err();
        assert!(!why.contains("bundle.toml"), "{why}");
    }
}
