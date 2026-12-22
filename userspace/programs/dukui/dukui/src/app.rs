// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app: its ID, its models and its first window, and `launch`, which
//! runs it (sections 7.1 and 25.2 of the design).
//!
//! `launch` checks the ID against the manifest of the bundle the app runs
//! from, connects to the desktop, opens the first window through the
//! window host (`crate::host`), and runs until that window closes and the
//! app's last writes end. When the app cannot start or go on, `launch`
//! returns a `dukui::Error`, which `main` returns, and writes its message
//! and cause to the system's log first, under the app's ID, as logger(1)
//! does: `log -t PROGRAM` shows them for an app started from the Start
//! menu.

use std::any::TypeId;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dukui_platform::{PlatformError, Wayland, WindowOptions};
use unic_langid::LanguageIdentifier;

use crate::component::Component;
use crate::error::{Error, Result};
use crate::host::{AppHost, OwnWindow, OwnWindows};
use crate::i18n::{self, Catalog, Translations};
use crate::image::{DEFAULT_BUDGET, Pictures};
use crate::log;
use crate::model::Model;
use crate::rng::Rng;
use crate::runtime::Runtime;
use crate::window::{IntoWindow, WindowKind};
use crate::window_tree::env::Shared;
use crate::{DateTime, Text};

/// The priority of the line an app that cannot start writes to the
/// system's log (logd(8)): the user facility's error, `<11>`.
const JOURNAL_ERROR: u8 = 11;

/// The message of the app's own that names it, as `dukui new` writes it
/// in `i18n/en-US/main.ftl`: `app-name = Counter`.
const APP_NAME: &str = "app-name";

/// An app being described in `main`: its ID, the models it holds and its
/// first window.
pub struct App {
    id: String,
    models: Vec<(TypeId, MakeModel)>,
    window: Option<OwnWindow>,
    /// Whether the app has one window of its first kind at most.
    single_window: bool,
    /// The app's Preferences window, if it has one.
    preferences: Option<OwnWindow>,
    /// The bytes the app's decoded pictures are kept to.
    image_cache: usize,
}

/// Makes one of the app's models in its runtime.
type MakeModel = Box<dyn FnOnce(&mut Runtime)>;

impl App {
    /// An app whose ID is `id`, in reverse-DNS form: `org.dukovo.notes`.
    #[must_use]
    pub fn new(id: &str) -> App {
        App {
            id: id.to_owned(),
            models: Vec::new(),
            window: None,
            single_window: false,
            preferences: None,
            image_cache: DEFAULT_BUDGET,
        }
    }

    /// Keeps the app's decoded pictures to `bytes`, rather than 64 MB.
    /// Pictures on screen are kept past it; of the rest, those shown
    /// longest ago are dropped first.
    #[must_use]
    pub fn image_cache(self, bytes: usize) -> App {
        App { image_cache: bytes, ..self }
    }

    /// Holds `model` as the app's one model of its type, in memory.
    #[must_use]
    pub fn model<M: Model>(self, model: M) -> App {
        self.model_with(move || model)
    }

    /// Makes the app's one model of its type with `make` when the app
    /// starts, inside the app, for a model that reads the app's folders.
    ///
    /// # Panics
    ///
    /// If the app has a model of that type already.
    #[must_use]
    pub fn model_with<M: Model>(mut self, make: impl FnOnce() -> M + 'static) -> App {
        let name = std::any::type_name::<M>();
        assert!(
            !self.models.iter().any(|(model, _)| *model == TypeId::of::<M>()),
            "the app has a model of type {name} already; one made more than once is made with `Shared::new`"
        );
        self.models.push((
            TypeId::of::<M>(),
            Box::new(move |runtime: &mut Runtime| runtime.add_app_model(make())),
        ));
        self
    }

    /// Makes the app's first window with `make`, which returns the
    /// component it shows, or the component in a [`Window`] with the
    /// window's options: `.window(Counter::default)`, or
    /// `.window(|| Window::new(Editor::default()).min_size(400.0, 300.0))`.
    /// The person's New Window (Ctrl+Shift+N) opens another window of it
    /// unless the app is [`App::single_window`].
    #[must_use]
    pub fn window<C: Component, W: IntoWindow<C>>(mut self, make: impl Fn() -> W + 'static) -> App {
        self.window = Some(OwnWindow::new(move || make().into_window()));
        self
    }

    /// Makes the app's Preferences window with `make`, which takes and
    /// returns what [`App::window`]'s does: the person's Preferences
    /// (Ctrl+Comma, and the Edit menu) opens it. It is a utility window,
    /// and there is one of it at most: asked for again, it comes forward.
    #[must_use]
    pub fn preferences<C: Component, W: IntoWindow<C>>(
        mut self,
        make: impl Fn() -> W + 'static,
    ) -> App {
        self.preferences =
            Some(OwnWindow::new(move || make().into_window().kind(WindowKind::Utility).unique(())));
        self
    }

    /// Has the app one window of its first kind at most: New Window is not
    /// offered, as for a game or a calculator.
    #[must_use]
    pub fn single_window(self) -> App {
        App { single_window: true, ..self }
    }

    /// The languages the app's bundle has messages in, American English
    /// first: what the app's own preferences page may offer for the same
    /// choice Settings gives, a language for this app alone. The choice
    /// itself reaches the app as the first language the person's look
    /// names, which `system::locale()` gives.
    #[must_use]
    pub fn languages() -> Vec<LanguageIdentifier> {
        i18n::languages_carried()
    }

    /// Runs the app: connects to the desktop, opens the first window, and
    /// returns once the window is closed and the app's last writes have
    /// ended.
    ///
    /// # Errors
    ///
    /// When the app's ID is not the one the manifest of the bundle it runs
    /// from gives, when the app has no window, when there is no desktop
    /// or it lacks what a window needs, and when the desktop goes while
    /// the app runs. The error's message and cause go to the system's log
    /// too.
    pub fn launch(self) -> Result {
        let id = self.id.clone();
        let launched = self.run();
        if let Err(error) = &launched {
            let line = journal_line(&id, error);
            // The log is a courtesy: `main` returns the error, which
            // standard error shows, whether or not the line is written.
            // Through the kernel log capability, which an app's sandbox
            // holds though its view has no `/devices/kmsg`.
            let _ = sysapi::kernel::log(JOURNAL_ERROR, &line);
        }
        launched
    }

    fn run(mut self) -> Result {
        let bundle = match std::env::current_exe() {
            Ok(program) => checked_bundle(&self.id, &program)?,
            Err(_) => None,
        };
        let id = self.id.clone();
        let image_cache = self.image_cache;
        let Some(windows) = self.take_windows() else {
            return Err(Error::new(
                format!("{id} has no window to show"),
                "`App::window` names the function that makes the app's first window",
            ));
        };
        let platform = Wayland::connect().map_err(|error| desktop_error(&id, &error))?;
        let runtime = self.start_on_system();
        let catalog = bundle.as_deref().map_or_else(Catalog::new, Catalog::read);
        let options = WindowOptions {
            title: opening_title(&id, &catalog),
            app_id: id.clone(),
            ..WindowOptions::default()
        };
        let shaper = dukui_text::Shaper::new(logged(dukui_text::Fonts::system()));
        let mut shared = Shared::new(shaper, catalog);
        shared.pictures = Rc::new(Pictures::new(bundle, image_cache));
        let mut host =
            AppHost::start(platform, runtime, shared, options, sysapi::time::monotonic_ns)
                .map_err(|error| desktop_error(&id, &error))?;
        host.open_first(windows).map_err(|error| desktop_error(&id, &error))?;
        host.run()
            .map_err(|error| Error::new(format!("{id} stopped: its window could not go on"), error))
    }

    /// The windows `main` described, if it named the first.
    fn take_windows(&mut self) -> Option<OwnWindows> {
        Some(OwnWindows {
            first: self.window.take()?,
            single: self.single_window,
            preferences: self.preferences.take(),
        })
    }

    /// Starts the app's runtime on this thread: its models are made and
    /// started, in the order `main` gave them.
    pub(crate) fn start(self, clock: Box<dyn FnMut() -> DateTime>, rng: Rng) -> Runtime {
        log::name_app(&self.id);
        let mut runtime = Runtime::new(clock, rng);
        for (_, make) in self.models {
            make(&mut runtime);
        }
        runtime
    }

    /// Starts the app with the system's clock and random bytes.
    pub(crate) fn start_on_system(self) -> Runtime {
        self.start(Box::new(DateTime::now), Rng::from_system())
    }

    /// Starts the app as `launch` does, with `clock` and `rng`: the app's
    /// ID, its runtime and its windows, if it names the first, for
    /// `TestApp`, which opens that one on the platform with no screen.
    #[cfg(feature = "testing")]
    pub(crate) fn start_with_window(
        mut self,
        clock: Box<dyn FnMut() -> DateTime>,
        rng: Rng,
    ) -> (String, Runtime, Option<OwnWindows>) {
        let windows = self.take_windows();
        let id = self.id.clone();
        let runtime = self.start(clock, rng);
        (id, runtime, windows)
    }
}

/// The app's name in `translations`, from its own messages, or none when
/// none of their languages names it: a window shows it as its title, or
/// the app's ID without it.
pub(crate) fn name_in(translations: &Translations) -> Option<String> {
    // A message no language has formats as its ID.
    Some(translations.format(&Text::message(APP_NAME))).filter(|name| name != APP_NAME)
}

/// The title the window of the app `id` opens with: the app's English
/// name in `catalog`, or its ID when the catalog does not name it. The
/// person's languages come with the desktop's look, after the window
/// opens, and the window host gives the name in them once they come.
fn opening_title(id: &str, catalog: &Catalog) -> String {
    name_in(&Translations::new(&["en-US"], catalog)).unwrap_or_else(|| id.to_owned())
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

/// `fonts`, with a line in the app's log when their index went unused: an
/// app with no text otherwise says nothing of why.
fn logged(fonts: dukui_text::Fonts) -> dukui_text::Fonts {
    if let Some(problem) = fonts.index_problem() {
        log::info(format_args!("{problem}"));
    }
    fonts
}

/// The bundle `program` runs from, if it runs from one, its manifest
/// checked to give `id`: a bundle holds its programs in `bin/`, beside its
/// `manifest.json` (manifest.json(5)).
fn checked_bundle(id: &str, program: &Path) -> Result<Option<PathBuf>> {
    let Some(bundle) = program
        .parent()
        .filter(|bin| bin.file_name().is_some_and(|name| name == "bin"))
        .and_then(Path::parent)
        .filter(|bundle| bundle.join("manifest.json").is_file())
    else {
        return Ok(None);
    };
    let path = bundle.join("manifest.json");
    let unread = |why: String| {
        Error::new(
            format!("{id} cannot start: its bundle's manifest cannot be read"),
            format!("{}: {why}", path.display()),
        )
    };
    let text = std::fs::read_to_string(&path).map_err(|error| unread(error.to_string()))?;
    let manifest = manifest::bundle::from_json(&text).map_err(|errors| {
        unread(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
    })?;
    if manifest.id != *id {
        return Err(Error::new(
            format!("{id} cannot start: its bundle's manifest gives the ID {}", manifest.id),
            format!(
                "`App::new` names {id} and {} names {}; the two must be the same",
                path.display(),
                manifest.id
            ),
        ));
    }
    Ok(Some(bundle.to_path_buf()))
}

/// The line `launch` writes to the system's log for `error`, at
/// [`JOURNAL_ERROR`]: one line under the app's ID, whatever the message
/// and cause hold.
fn journal_line(id: &str, error: &Error) -> String {
    let text = format!("{id}: {}: {}", error.message(), error.cause());
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A bundle's folder under the test's own, holding `manifest`.
    fn bundle(name: &str, manifest: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("dukui-app-{}-{name}", std::process::id()));
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        std::fs::write(folder.join("manifest.json"), manifest).unwrap();
        folder
    }

    fn manifest(id: &str) -> String {
        format!(
            r#"{{
  "manifest_version": 1,
  "id": "{id}",
  "name": "Counter",
  "version": "1.0.0",
  "summary": "Counts.",
  "publisher": {{ "name": "Example" }},
  "license": "MIT",
  "requires_os": "0.1.0",
  "architectures": ["x86_64"],
  "programs": {{ "counter": {{ "path": {{ "x86_64": "bin/counter" }} }} }}
}}"#
        )
    }

    #[test]
    fn fonts_whose_index_went_unused_say_why_in_the_log() {
        let folder = std::env::temp_dir().join(format!("dukui-app-{}-fonts", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        logged(dukui_text::Fonts::from_index_file(&folder.join("index")));
        let lines = log::take();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with(&format!("{}: ", folder.join("index").display())));
        assert!(lines[0].ends_with("were scanned in its place"), "{lines:?}");
        logged(dukui_text::Fonts::for_tests());
        assert!(log::take().is_empty(), "fonts read from their index say nothing");
    }

    #[test]
    fn an_app_run_from_its_bundle_has_the_manifest_s_id() {
        let folder = bundle("same", &manifest("org.example.counter"));
        let program = folder.join("bin/counter");
        let checked = checked_bundle("org.example.counter", &program);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(checked.unwrap(), Some(folder));
    }

    #[test]
    fn an_id_the_manifest_does_not_give_is_refused_naming_both() {
        let folder = bundle("other", &manifest("org.example.count"));
        let checked = checked_bundle("org.example.counter", &folder.join("bin/counter"));
        std::fs::remove_dir_all(&folder).unwrap();
        let error = checked.unwrap_err();
        assert_eq!(
            error.message(),
            "org.example.counter cannot start: its bundle's manifest gives the ID \
             org.example.count"
        );
        assert!(error.cause().contains("`App::new` names org.example.counter and "));
        assert!(
            error
                .cause()
                .ends_with("manifest.json names org.example.count; the two must be the same")
        );
    }

    #[test]
    fn a_manifest_that_does_not_read_is_refused_and_no_bundle_is_no_check() {
        let folder = bundle("broken", "{ \"id\": ");
        let checked = checked_bundle("org.example.counter", &folder.join("bin/counter"));
        std::fs::remove_dir_all(&folder).unwrap();
        let error = checked.unwrap_err();
        assert_eq!(
            error.message(),
            "org.example.counter cannot start: its bundle's manifest cannot be read"
        );
        let elsewhere = std::env::temp_dir().join("target/debug/counter");
        assert_eq!(checked_bundle("org.example.counter", &elsewhere).unwrap(), None);
    }

    #[test]
    fn the_window_opens_titled_with_the_app_s_english_name_or_its_id() {
        let mut catalog = Catalog::new();
        assert_eq!(opening_title("org.example.counter", &catalog), "org.example.counter");
        catalog.add("de", "app-name = Zähler\n");
        assert_eq!(opening_title("org.example.counter", &catalog), "org.example.counter");
        catalog.add("en-US", "app-name = Counter\ncounter-count = Count\n");
        assert_eq!(opening_title("org.example.counter", &catalog), "Counter");
    }

    #[test]
    fn the_app_s_name_is_in_the_languages_its_messages_have() {
        let mut catalog = Catalog::new();
        catalog.add("en-US", "app-name = Counter\n");
        catalog.add("de", "app-name = Zähler\n");
        let name = |languages: &[&str]| name_in(&Translations::new(languages, &catalog));
        assert_eq!(name(&["de", "en-US"]).as_deref(), Some("Zähler"));
        assert_eq!(name(&["fr", "en-US"]).as_deref(), Some("Counter"));
        assert_eq!(name(&["fr"]), None);
        assert_eq!(name(&[]), None);
    }

    #[test]
    fn the_log_line_is_one_error_line_under_the_app_s_id() {
        let error = Error::new("org.example.counter cannot start", "no desktop\nat all");
        assert_eq!(
            journal_line("org.example.counter", &error),
            "org.example.counter: org.example.counter cannot start: no desktop at all"
        );
    }
}
