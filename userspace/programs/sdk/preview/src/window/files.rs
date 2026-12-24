// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures into files and onto the clipboard, and what is read of the
//! app's folder.

use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use app_build::bundle::Bundle;
use app_build::recorded::{self, RECORDING_MOST};
use app_watch::Project;
use app_watch::previews::{self, Program, Question, Stop};
use dukui::RelativePath;
use dukui::image::ImageKind;
use dukui::prelude::*;
use dukui_host::report::{Listed, stem};

use super::Window;
use super::command::PreviewCommand;
use super::editor::Spot;
use super::viewing::View;
use crate::session::scene::cut;
use crate::session::screen::Starts;
use crate::session::work::{AtWork, Work};
use crate::session::{Event, Failed, Opened, grid};

/// How long a writing of many pictures that is stopped is waited for as the
/// window closes. Its program is ended, and its folder is cleared away.
const STOPS_MOST: Duration = Duration::from_secs(2);

/// A picture on its way into a file.
pub enum Picture {
    /// Its pixels.
    Drawn(Image),
    /// The bytes of its PNG.
    Written(Arc<[u8]>),
    /// The file it is in.
    Kept(PathBuf),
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
            Picture::Kept(file) => grid::read(file).map_err(|error| error.to_string()),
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
                Some((format!("{}.png", chosen.name), Picture::Kept(chosen.now.clone())))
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
        let Some((_, picture)) = self.picture() else {
            // It went while its file was chosen.
            cx.show_note(t!("preview-has-no-picture"));
            return;
        };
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
        let Some((_, picture)) = self.picture() else { return };
        cx.spawn_blocking(
            move || picture.bytes(),
            |read: Result<Arc<[u8]>, String>| match read {
                Ok(bytes) => PreviewCommand::PutPicture(Carried::new(bytes)),
                Err(reason) => PreviewCommand::Done(Err(t!("files-not-copied", reason = reason))),
            },
        );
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
        let (stop, work) = self.writing.begin();
        cx.show_note(t!("files-writing"));
        let write = move || {
            let written = write_all(&programs, &folder, &stop);
            drop(work);
            match written {
                Ok(count) => Ok(t!("files-all-written", count = count, name = folder.name())),
                Err(reason) => Err(t!("files-not-all-written", reason = reason)),
            }
        };
        cx.spawn_blocking(write, PreviewCommand::Done);
    }

    /// Writes a test into the project that begins after `step` of what is
    /// written down in `recording`.
    pub(super) fn write_test(&mut self, recording: PathBuf, step: u64, cx: &mut Cx<Self>) {
        let project = self.session.project();
        let (folder, program) = (project.folder.clone(), project.package.program.clone());
        let write = move || test_in(&folder, &program, &recording, step);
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
        let (post, name) = (self.session.post(), folder.name());
        let failed = move |ended: ExitStatus| {
            let how = ended.to_string();
            post.put(Event::Failed(Failed { what: Opened::App, name, how }));
        };
        if let Err(reason) = preview(&self.session.project().wrapper, &folder.path(), failed) {
            cx.show_note(t!("files-not-opened", name = folder.name(), reason = reason));
        }
    }
}

/// The writing of many pictures, which ends when another takes its place or
/// the window closes.
#[derive(Default)]
pub struct Writing {
    stop: Stop,
    works: AtWork,
}

impl Writing {
    /// Another begins, and the one before is not wanted any more. Gives what
    /// ends it, and what says that it goes on.
    fn begin(&mut self) -> (Stop, Work) {
        self.stop.stop();
        self.stop = Stop::default();
        (self.stop.clone(), self.works.begin())
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.stop.stop();
        self.works.wait(STOPS_MOST);
    }
}

/// Writes a test into the project in `folder` that begins after `step` of
/// the `recording` of its `program`, and gives its name and where the person
/// writes on.
fn test_in(
    folder: &Path,
    program: &str,
    recording: &Path,
    step: u64,
) -> Result<(String, Spot), String> {
    let mut text = String::new();
    let read = File::open(recording)
        .and_then(|file| file.take(RECORDING_MOST as u64 + 1).read_to_string(&mut text));
    match read.map(|length| length > RECORDING_MOST) {
        Ok(false) => {}
        Ok(true) => return Err("there are too many steps before it".to_owned()),
        Err(error) => return Err(error.to_string()),
    }
    let written = recorded::write(folder, program, step, &text).map_err(|error| error.message)?;
    let line = u32::try_from(written.line).unwrap_or(1);
    Ok((written.name, Spot::new(&folder.join(written.file), line, 1)))
}

/// Writes the pictures of `programs` into `folder`, each as it is made, and
/// gives how many there are. What could not be made is said once the others
/// are written.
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
    // How many could not be made, and why the first was not.
    let (mut failed, mut why) = (0, None);
    for (program, listed) in programs {
        let answered = previews::ask(program, listed, &question, stop, |listed, seen| {
            if wrong.is_some() {
                return;
            }
            let name = format!("{}-{}.png", stem(&listed.test), seen.variant);
            let Some(picture) = &seen.picture else {
                failed += 1;
                why.get_or_insert_with(|| {
                    let why = seen.failed.as_deref().unwrap_or("it gave no picture");
                    format!("{name}: {}", cut(why))
                });
                return;
            };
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
            return Err("others are written in their place".to_owned());
        }
    }
    match why {
        None => Ok(count),
        Some(why) if failed == 1 => Err(why),
        Some(why) => Err(format!("{failed} could not be made, the first of them {why}")),
    }
}

/// Writes the picture in the file `from` into `folder` under `name`, where
/// it takes the place of one that is there.
fn write(from: &Path, folder: &FileRef, name: &str) -> Result<(), String> {
    let bytes = grid::read(from).map_err(|error| error.to_string())?;
    let written = RelativePath::new(name)
        .and_then(|path| folder.child_blocking(&path))
        .or_else(|_| folder.create_blocking(name))
        .and_then(|file| file.write_blocking(&bytes));
    written.map_err(|error| format!("{name}: {}", error.reason().in_english()))
}

/// Starts `dukovo preview` in `folder`, whose window is one of its own. It is
/// given no terminal, which it may outlive: `failed` is told how it ended, if
/// it failed.
fn preview(
    dukovo: &Path,
    folder: &Path,
    failed: impl FnOnce(ExitStatus) + Send + 'static,
) -> Result<(), String> {
    if !folder.join("bundle.toml").is_file() {
        return Err("it has no bundle.toml, which every app has".to_owned());
    }
    let mut command = Command::new(dukovo);
    command.arg("preview").current_dir(folder);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    app_watch::in_a_group(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let waits = move || {
        if let Some(ended) = child.wait().ok().filter(|ended| !ended.success()) {
            failed(ended);
        }
    };
    let waits = thread::Builder::new().name("another-app".into()).spawn(waits);
    waits.map(drop).map_err(|error| error.to_string())
}

/// The words for what `failed`.
pub(super) fn failed_words(failed: &Failed) -> Text {
    let Failed { what, name, how } = failed;
    match what {
        Opened::Editor => t!("editor-failed", program = name.as_str(), how = how.as_str()),
        Opened::App => t!("files-app-failed", name = name.as_str(), how = how.as_str()),
    }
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
        let (name, spot) = test_in(&app.0, "notes", &recording, 12).unwrap();
        assert_eq!(name, "after_step_12");
        assert_eq!(spot.file, main.display().to_string());
        let written = fs::read_to_string(&main).unwrap();
        let line = written.lines().nth(spot.line as usize - 1).unwrap();
        assert!(line.contains("app.expect("), "{line}");

        let long = "x".repeat(RECORDING_MOST + 1);
        app.write("steps", &long);
        assert!(test_in(&app.0, "notes", &recording, 13).is_err());
        assert_eq!(fs::read_to_string(&main).unwrap(), written, "the project is as it was");
    }

    #[test]
    fn pictures_that_cannot_be_made_are_said_and_a_writing_that_ends_too_soon_too() {
        let folder = Folder::new("all");
        let path = std::env::current_exe().unwrap();
        let program = Program { path, project: folder.0.clone(), resources: None };
        let listed = Listed {
            test: format!("gone{}", dukui_host::report::TEST),
            name: "Gone".into(),
            file: "src/main.rs".into(),
            line: 1,
            golden: false,
            page: false,
        };
        let (programs, into) = ([(program, vec![listed])], FileRef::at(&folder.0));
        let mut writing = Writing::default();
        let (stop, _work) = writing.begin();
        let why = write_all(&programs, &into, &stop).unwrap_err();
        assert!(why.starts_with("9 could not be made, the first of them gone-"), "{why}");
        writing.begin();
        let why = write_all(&programs, &into, &stop).unwrap_err();
        assert_eq!(why, "others are written in their place");
    }

    #[test]
    fn a_window_that_closes_waits_for_the_pictures_that_it_stopped() {
        let mut writing = Writing::default();
        let (stop, work) = writing.begin();
        let over = std::sync::atomic::AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(5));
                over.store(true, std::sync::atomic::Ordering::Relaxed);
                drop((stop, work));
            });
            drop(writing);
            assert!(over.load(std::sync::atomic::Ordering::Relaxed));
        });
    }

    #[test]
    fn a_picture_that_is_kept_is_read_as_it_is_written_or_says_why_not() {
        let folder = Folder::new("kept");
        let file = folder.write("a.png", "a picture");
        assert_eq!(&*Picture::Kept(file.clone()).bytes().unwrap(), b"a picture");
        fs::remove_file(&file).unwrap();
        assert!(Picture::Kept(file).bytes().is_err());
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
        let why = preview(Path::new("no-such-program"), &folder.0, |_| ()).unwrap_err();
        assert!(why.contains("bundle.toml"), "{why}");
        folder.write("bundle.toml", "");
        // There is an app, and the program is started.
        let why = preview(Path::new("no-such-program"), &folder.0, |_| ()).unwrap_err();
        assert!(!why.contains("bundle.toml"), "{why}");
    }
}
