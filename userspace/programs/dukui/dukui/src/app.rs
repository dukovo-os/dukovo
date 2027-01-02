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

use manifest::bundle::Manifest;
use unic_langid::LanguageIdentifier;

use crate::about::{About, Facts};
use crate::component::Component;
use crate::context;
use crate::document::{AnyDesk, Chosen, Desk, Doc, Document, DocumentWindow, Recent, Source};
use crate::error::{Error, Result};
use crate::host::{MakePanel, Opens, OwnWindow, OwnWindows};
use crate::i18n::{self, Catalog, Translations};
use crate::image::DEFAULT_BUDGET;
use crate::log;
use crate::model::Model;
use crate::notification::NotificationEvent;
use crate::opened::Opened;
use crate::recording::{KEPT, Recording};
use crate::restore::{Restore, Restorer};
use crate::rng::Rng;
use crate::runtime::Runtime;
use crate::stored::{StoredFile, StoredStatus};
use crate::task;
use crate::window::{IntoWindow, WindowKind};
use crate::{Commands, DateTime, FileRef, Text, Url};

#[cfg(any(
    target_os = "radix",
    feature = "wayland",
    all(feature = "window", not(target_os = "macos")),
    test
))]
pub(crate) mod beside;
#[cfg_attr(
    not(any(target_os = "radix", feature = "wayland", all(test, target_os = "linux"))),
    path = "app/elsewhere.rs"
)]
mod desktop;
mod outside;
#[cfg(any(
    target_os = "radix",
    feature = "wayland",
    all(feature = "window", not(target_os = "macos")),
    test
))]
pub(crate) mod past;
#[cfg(any(target_os = "radix", feature = "wayland", all(test, target_os = "linux")))]
mod told;

pub use outside::data_folder_of;

/// The priority of the line an app that cannot start writes to the
/// system's log (logd(8)): the user facility's error, `<11>`.
const JOURNAL_ERROR: u8 = 11;

/// The message of the app's own that names it, as `dukui new` writes it
/// in `i18n/en-US/main.ftl`: `app-name = Counter`.
const APP_NAME: &str = "app-name";

/// An app being described in `main`: its ID, the models it holds and its
/// first window.
pub struct App {
    pub(crate) id: String,
    /// The models kept in files, which are read before any other is made.
    stored: Vec<Stored>,
    models: Vec<(TypeId, MakeModel)>,
    window: Option<OwnWindow>,
    /// Whether the app has one window of its first kind at most.
    single_window: bool,
    /// The app's Preferences window, if it has one.
    preferences: Option<OwnWindow>,
    /// What the app does with the files and links it is opened with.
    opens: Opens,
    /// The bytes the app's decoded pictures are kept to.
    image_cache: usize,
    /// The components whose windows open again.
    restorers: Vec<Restorer>,
    /// Whether the app is to go on now with no window open.
    stays: Option<Box<dyn Fn() -> bool>>,
    /// The panels each screen has, in the desktop's app.
    pub(crate) panels: Vec<MakePanel>,
    /// What it has of a past as it starts.
    pub(crate) begin: Begin,
    /// What it has for its documents (`App::documents`).
    desk: Option<Rc<dyn AnyDesk>>,
}

/// What an app has of a past as it starts, and whether it keeps what comes.
#[derive(Default)]
pub(crate) enum Begin {
    /// It has none, and none is kept.
    #[default]
    Plain,
    /// What enters it is written down.
    Recorded,
    /// It begins with what entered it as this was made, up to the command
    /// of this number, and goes on writing from there.
    Played(Recording, Option<usize>),
}

/// Makes one of the app's models in its runtime.
type MakeModel = Box<dyn FnOnce(&mut Runtime)>;

/// A model kept in a file.
struct Stored {
    model: TypeId,
    file: &'static str,
    make: MakeModel,
}

/// Where the app keeps its files.
#[derive(Clone, Debug)]
pub(crate) struct Folders {
    pub(crate) data: PathBuf,
    pub(crate) cache: PathBuf,
}

impl Folders {
    /// The folders of the app `id`, whose person's home is `home`. An app
    /// in a bundle runs with its data folder as its home (ADR 0225); one
    /// that is part of the system, or that a developer runs, has the folder
    /// of its ID in `~/.local/share`, among the person's other files: only
    /// bundled(8) makes and gives the folders bundles keep their data in
    /// (ADR 1099), and it runs no such app.
    fn of(id: &str, home: &Path, in_bundle: bool) -> Folders {
        let data =
            if in_bundle { home.to_path_buf() } else { home.join(".local").join("share").join(id) };
        Folders::in_data(data)
    }

    pub(crate) fn in_data(data: PathBuf) -> Folders {
        Folders { cache: data.join("cache"), data }
    }

    /// Folders for a test that reads and writes no file. They hold nothing,
    /// and even root can make nothing in them.
    #[cfg(test)]
    pub(crate) fn nowhere() -> Folders {
        Folders::in_data("/proc/nowhere".into())
    }

    /// The folders of the app that runs: on its UI thread, or in one of
    /// its tasks.
    fn of_running_app(call: &str) -> Folders {
        context::folders().or_else(|| task::current_inbox()?.folders().cloned()).unwrap_or_else(
            || {
                panic!(
                    "`{call}` was called before the app runs, or on a thread that is not the \
                     app's: make the model that needs the folder with `.model_with(|| ..)`, \
                     which is called once the app runs"
                )
            },
        )
    }
}

/// The folder for the app's own files, such as a notes app's one file for
/// each note, which it reads and writes in tasks without asking. DukUI
/// keeps the app's stored models here too, each as `NAME.toml`.
///
/// # Panics
///
/// Before the app runs, as in `main`: a model that needs the folder is made
/// with [`App::model_with`]. And on a thread the app started for itself.
#[must_use]
pub fn data_folder() -> PathBuf {
    made(Folders::of_running_app("app::data_folder()").data)
}

/// The folder for what the app can make again, such as thumbnails.
///
/// # Panics
///
/// As [`data_folder`].
#[must_use]
pub fn cache_folder() -> PathBuf {
    made(Folders::of_running_app("app::cache_folder()").cache)
}

/// `folder`, made if it is not there.
fn made(folder: PathBuf) -> PathBuf {
    // It nearly always is, and an app may ask for it at every save. What
    // cannot be made fails where the app uses it, with the reason.
    if !folder.is_dir()
        && let Err(error) = std::fs::create_dir_all(&folder)
    {
        log::info(format_args!("{} could not be made: {error}", folder.display()));
    }
    folder
}

/// How the last write of the app's stored model `M` went. A view that
/// reads it is built again when it changes.
///
/// # Panics
///
/// When the app stores no such model with [`App::stored`].
#[must_use]
pub fn stored_status<M: Model + StoredFile>() -> StoredStatus {
    context::stored_status(TypeId::of::<M>()).unwrap_or_else(|| {
        panic!(
            "the app stores no model of type {0}: add `.stored::<{0}>()` to `App::new` in main",
            std::any::type_name::<M>()
        )
    })
}

impl App {
    /// An app whose ID is `id`, in reverse-DNS form: `org.dukovo.notes`.
    #[must_use]
    pub fn new(id: &str) -> App {
        App {
            id: id.to_owned(),
            stored: Vec::new(),
            models: Vec::new(),
            window: None,
            single_window: false,
            preferences: None,
            opens: Opens::default(),
            image_cache: DEFAULT_BUDGET,
            restorers: Vec::new(),
            stays: None,
            panels: Vec::new(),
            begin: Begin::Plain,
            desk: None,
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
        self.check_new_model::<M>();
        self.models.push((
            TypeId::of::<M>(),
            Box::new(move |runtime: &mut Runtime| {
                runtime.add_app_model(make());
            }),
        ));
        self
    }

    /// Keeps the app's one model of type `M` in a file of the app's data
    /// folder, which its `#[stored(name = "..")]` names. It is read before
    /// the first window is made, and written, off the UI thread, half a
    /// second after a command changed it. Without a file, or with one that
    /// cannot be read, the model is its `Default`.
    ///
    /// Another program of the app may write the file meanwhile, such as a
    /// command in a terminal with [`stored::write`](crate::stored::write).
    /// The model takes what is new in it as soon as the system says that the
    /// file changed; a field that both changed stays as it is here. What the
    /// person changed on the app's page in Settings comes this way too, in a
    /// chain of the person's.
    ///
    /// # Panics
    ///
    /// If the app has a model of that type already, or another in a file of
    /// that name.
    #[must_use]
    pub fn stored<M: Model + StoredFile>(mut self) -> App {
        self.check_new_model::<M>();
        assert!(
            !self.stored.iter().any(|stored| stored.file == M::NAME),
            "the app stores two models in {}.toml: give each its own name in `#[stored(..)]`",
            M::NAME
        );
        self.stored.push(Stored {
            model: TypeId::of::<M>(),
            file: M::NAME,
            make: Box::new(Runtime::add_stored_model::<M>),
        });
        self
    }

    fn check_new_model<M: Model>(&self) {
        let model = TypeId::of::<M>();
        let made = self.models.iter().map(|(model, _)| *model);
        assert!(
            !made.chain(self.stored.iter().map(|stored| stored.model)).any(|had| had == model),
            "the app has a model of type {} already; one made more than once is made with \
             `Shared::new`",
            std::any::type_name::<M>()
        );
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

    /// Makes a window with `open` for each file the person opens with the
    /// app: named on the command line, or opened while the app runs, which
    /// this process is handed. `open` is most often the component's own
    /// function that takes a file: `.opens_files(Editor::open)`. With
    /// [`Window::unique`](crate::window::Window::unique) and the file as
    /// its key, a file that is open already comes forward instead. An app
    /// started with files opens their windows and not its first.
    ///
    /// An app that keeps several files in one window takes them with
    /// [`App::on_open`], and links have [`App::opens_links`].
    #[must_use]
    pub fn opens_files<C: Component, W: IntoWindow<C>>(
        mut self,
        open: impl Fn(FileRef) -> W + 'static,
    ) -> App {
        self.opens.files_with(move |file, _| open(file).into_window());
        self
    }

    /// Makes a window with `open` for each file, as [`App::opens_files`]
    /// does, and says which line it is to show, counted from 1, where the
    /// person started the app with `--line N`: for an app that shows text,
    /// so that another program can lead to a line of a file. `open` is
    /// called for a file that is open already too, whose window then comes
    /// forward and has to be told of the line.
    #[must_use]
    pub fn opens_files_at<C: Component, W: IntoWindow<C>>(
        mut self,
        open: impl Fn(FileRef, Option<u32>) -> W + 'static,
    ) -> App {
        self.opens.files_with(move |file, line| open(file, line).into_window());
        self.opens.takes_line = true;
        self
    }

    /// Makes a window with `open` for a link the app is opened with, at its
    /// start or while it runs, where `open` gives one, as for a page of the
    /// app that has a window of its own. [`App::on_open`] has the other
    /// links. An app started with such links alone opens their windows and
    /// not its first. With
    /// [`Window::unique`](crate::window::Window::unique), a window that is
    /// open already comes forward instead.
    ///
    /// An app calls this for each kind of window that has links of its own.
    /// A link is the first's that gives it a window, in the order of the
    /// calls.
    ///
    /// `open` runs on the UI thread and so decides by the link alone, not by
    /// what a disk or the network says of it.
    #[must_use]
    pub fn opens_links<C: Component, W: IntoWindow<C>>(
        mut self,
        open: impl Fn(&Url) -> Option<W> + 'static,
    ) -> App {
        self.opens.links_with(move |link| open(link).map(IntoWindow::into_window));
        self
    }

    /// Makes one window with `open` for all the files and links of one
    /// request, where `open` gives one, as for pictures that are opened at
    /// once and looked at one after the other. What it gives no window goes
    /// the ways of [`App::opens_files`], [`App::opens_links`] and
    /// [`App::on_open`]. An app started so opens that window and not its
    /// first.
    ///
    /// `open` runs on the UI thread and so decides by the names alone, not
    /// by what a disk or the network says of them.
    #[must_use]
    pub fn opens_together<C: Component, W: IntoWindow<C>>(
        mut self,
        open: impl Fn(&Opened) -> Option<W> + 'static,
    ) -> App {
        self.opens.together_with(move |opened| open(opened).map(IntoWindow::into_window));
        self
    }

    /// Makes a command with `make` of the files and links the app is
    /// opened with, one for each request, and sends it to the component of
    /// [`App::window`], in the window the person used last, or to a model
    /// of the app: `.on_open(NotesCommand::Opened)`. A command that starts
    /// the app comes once the window has started, whether or not a model has
    /// read its files by then, as [`Model::ready`](crate::Model::ready) holds
    /// back scripts and clients alone. In an app with
    /// [`App::opens_files`] too, only the links come here, and with
    /// [`App::opens_links`] or [`App::opens_together`] those that they give
    /// no window.
    ///
    /// The command is `#[command(internal)]`: only the system sends it. It
    /// belongs to the person's chain, but for a link that was followed in
    /// a client's or a page's, which comes as the app's own work
    /// ([`Origin::App`](crate::Origin::App)) and leaves their mark on what
    /// it changes. It reaches no command that a client may not send, nor one
    /// the person is asked about. Read a link as a request to show something,
    /// and ask the person before you change anything for one.
    ///
    /// The arguments that begin with `-` are the app's own to read, with
    /// `std::env::args`.
    #[must_use]
    pub fn on_open<G: Commands>(mut self, make: impl Fn(Opened) -> G + 'static) -> App {
        self.opens.command_with(make);
        self
    }

    /// Makes a command with `make` of what became of a notification, where
    /// no command held for it runs, and sends it as
    /// [`App::on_open`] sends its own, as the person's. So an app that a
    /// press on a notification started hears of the press, and an app
    /// learns that one was closed, or that Dukovo did not take it:
    /// `.on_notification(ChatCommand::Notified)`.
    ///
    /// With it, the app listens for answers from its start. The command is `#[command(internal)]`.
    #[must_use]
    pub fn on_notification<G: Commands>(
        mut self,
        make: impl Fn(NotificationEvent) -> G + 'static,
    ) -> App {
        self.opens.notified_with(make);
        self
    }

    /// Opens the windows of the component `C` again, each with what its
    /// [`Restore`] kept, after the person signs in again, after a restart
    /// for an update, and after a crash. A window that was closed, or
    /// that was open as the person quit the app, does not come back.
    ///
    /// # Panics
    ///
    /// If the app restores a component of that name already, as what was
    /// saved of a window names its component.
    #[must_use]
    pub fn restores<C: Restore>(mut self) -> App {
        let restorer = Restorer::of::<C>();
        assert!(
            !self.restorers.iter().any(|had| had.kind == restorer.kind),
            "the app restores a component named {} already: `.restores` takes each component \
             once, and two components it takes have different names",
            restorer.kind
        );
        self.restorers.push(restorer);
        self
    }

    /// Has the app documents of the type `T`, each in a window of its own
    /// that `make` describes: `.documents(|doc: Doc<Letter>| Editor::new(doc))`,
    /// or the component in a [`Window`] with the window's options, which are
    /// the same for every document.
    ///
    /// The window reads the document, saves it by itself, keeps what is in no
    /// file yet, and asks before anything would be lost. The app has the File
    /// menu's commands from New to Print, which its component does not
    /// handle, and opens the files it is launched with. It starts with a new
    /// document, or with [`App::start_page`]. The app describes no
    /// [`App::window`] of its own.
    ///
    /// # Panics
    ///
    /// If the app has documents of another type already.
    #[must_use]
    pub fn documents<T: Document, C: Component, W: IntoWindow<C>>(
        mut self,
        make: impl Fn(Doc<T>) -> W + 'static,
    ) -> App {
        assert!(self.desk.is_none(), "the app has documents already: `.documents` is said once");
        let desk = Desk::new(move |document| make(document).into_window());
        let new = Rc::clone(&desk);
        self.window = Some(OwnWindow::new(move || new.window(Source::New)));
        let files = Rc::clone(&desk);
        self.opens.files_with(move |file, _| files.window(Source::File(file.into())));
        self.opens.takes_line = T::has_lines();
        self.desk = Some(desk);
        self.model(Chosen::default()).stored::<Recent>().restores::<DocumentWindow<T, C>>()
    }

    /// Starts an app of [`App::documents`] with the window `make` describes
    /// in place of a new document, when the person starts it with no file and
    /// nothing comes back: a [`StartPage`](crate::StartPage), or a component
    /// of the app's own.
    ///
    /// # Panics
    ///
    /// If the app has no documents.
    #[must_use]
    pub fn start_page<C: Component, W: IntoWindow<C>>(self, make: impl Fn() -> W + 'static) -> App {
        assert!(self.desk.is_some(), "`.start_page` comes after `.documents`, which it opens");
        self.window(make)
    }

    /// Has the app one window of its first kind at most: New Window is not
    /// offered, as for a game or a calculator.
    #[must_use]
    pub fn single_window(self) -> App {
        App { single_window: true, ..self }
    }

    /// Has the app go on with no window open while `stays` says so of its
    /// model `M`, for something the person asked for that is theirs to hear
    /// of when it ends: a transfer, or a disk that is to be let go once it is
    /// done. A launch opens windows in it as ever, and a sign-out ends it.
    /// Say what comes of it with a notification
    /// ([`ModelCx::notify`](crate::ModelCx::notify)), as no window can.
    ///
    /// What only has to be written needs none of this: the app waits for a
    /// task with [`.latest`](crate::Spawning::latest) and for its stored
    /// files by itself.
    ///
    /// # Panics
    ///
    /// Once it runs, if the app has no model of the type `M`.
    #[must_use]
    pub fn stays_while<M: Model>(mut self, stays: impl Fn(&M) -> bool + 'static) -> App {
        self.stays = Some(Box::new(move || stays(&crate::Shared::<M>::of_app().get())));
        self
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
    /// An app that is started because an AI client calls one of its models
    /// opens no window: it answers its clients, opens its first window if
    /// the person launches it meanwhile or a client calls for what only a
    /// window has, and else ends once no client has needed it for a minute.
    ///
    /// One process is the app. When it runs already, this one gives it what
    /// it was started with and returns at once: the app that runs opens the
    /// files and links, or a new window, or for an
    /// [`App::single_window`] brings its window forward.
    ///
    /// # Errors
    ///
    /// When the app's ID is not the one the manifest of the bundle it runs
    /// from gives, when the app has no window, when there is no desktop
    /// or it lacks what a window needs, when the desktop goes while the app
    /// runs, and when the app runs already and does not answer for half a
    /// minute. The error's message and cause go to the system's log
    /// too.
    ///
    /// An app in a bundle that the person restarts for an update does not
    /// return: its process ends once its last writes have, and the new
    /// version starts.
    pub fn launch(self) -> Result {
        crate::marks::start();
        #[cfg(feature = "preview")]
        if let Some(refused) = crate::preview::refused(&self.id) {
            return Err(refused);
        }
        #[cfg(feature = "preview")]
        if crate::preview::launches() {
            return crate::preview::launch(self);
        }
        let id = self.id.clone();
        reported(&id, desktop::run(self, false))
    }

    /// Runs the app as [`App::launch`] does, and returns once the windows of
    /// the files and links it was started with are closed, also where the
    /// app runs already and opens them: for a program that has a person edit
    /// a file and goes on when they are done, as Git does with `EDITOR`.
    /// Where the app does not run, it is started as a process of its own,
    /// which goes on with the other windows that the person opens in it.
    ///
    /// # Errors
    ///
    /// Those of [`App::launch`].
    pub fn launch_and_wait(self) -> Result {
        let id = self.id.clone();
        reported(&id, desktop::run(self, true))
    }

    /// The app's ID, and how much of its pictures is kept.
    #[cfg(feature = "preview")]
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    #[cfg(feature = "preview")]
    pub(crate) fn image_cache_size(&self) -> usize {
        self.image_cache
    }

    /// The windows `main` described, if it named the first, and the About
    /// window, which shows `about`.
    fn take_windows(&mut self, about: Facts) -> Option<OwnWindows> {
        Some(OwnWindows {
            first: self.window.take()?,
            single: self.single_window,
            preferences: self.preferences.take(),
            about: OwnWindow::new(move || About::window(about.clone())),
            opens: std::mem::take(&mut self.opens),
            restorers: std::mem::take(&mut self.restorers),
            stays: self.stays.take(),
        })
    }

    /// Starts the app's runtime on this thread: its stored models are read,
    /// its other models are made, in the order `main` gave them, and then
    /// each is started.
    pub(crate) fn start(
        self,
        clock: Box<dyn FnMut() -> DateTime>,
        rng: Rng,
        folders: Folders,
    ) -> Runtime {
        log::name_app(&self.id);
        let mut runtime = Runtime::new(clock, rng, folders);
        match self.begin {
            Begin::Recorded if KEPT => runtime.keep_past(&self.id),
            Begin::Played(recording, until) if KEPT => {
                runtime.begin_play(recording.head(), until);
            }
            Begin::Plain | Begin::Recorded | Begin::Played(..) => {}
        }
        for stored in self.stored {
            (stored.make)(&mut runtime);
        }
        for (_, make) in self.models {
            make(&mut runtime);
        }
        if let Some(desk) = self.desk {
            desk.begin(&self.id, runtime.split_rng());
            context::set_desk(desk);
        }
        runtime.start_app_models();
        runtime
    }

    /// Starts the app as `launch` does, with `clock` and `rng`: the app's
    /// ID, its runtime and its windows, if it names the first, for
    /// `TestApp`, which opens that one on the platform with no screen.
    #[cfg(feature = "testing")]
    pub(crate) fn start_with_window(
        mut self,
        clock: Box<dyn FnMut() -> DateTime>,
        rng: Rng,
        folders: Folders,
    ) -> (String, Runtime, Option<OwnWindows>) {
        let windows = self.take_windows(Facts::of_system(Text::data(&self.id)));
        let id = self.id.clone();
        let runtime = self.start(clock, rng, folders);
        (id, runtime, windows)
    }
}

/// `ran`, with the error of an app `id` that could not start or go on
/// written to the system's log.
pub(crate) fn reported(id: &str, ran: Result) -> Result {
    if let Err(error) = &ran {
        // `main` returns the error too, which standard error shows.
        log::journal(JOURNAL_ERROR, &journal_line(id, error));
    }
    ran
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
pub(crate) fn opening_title(id: &str, catalog: &Catalog) -> String {
    name_in(&Translations::new(&["en-US"], catalog)).unwrap_or_else(|| id.to_owned())
}

/// `fonts`, with a line in the app's log for each index that went unused:
/// an app with no text otherwise says nothing of why.
fn logged(fonts: dukui_text::Fonts) -> dukui_text::Fonts {
    if let Some(problem) = fonts.index_problem() {
        log::info(format_args!("{problem}"));
    }
    for left_out in fonts.left_out() {
        log::info(format_args!("{left_out}"));
    }
    fonts
}

/// The bundle `program` runs from, if it runs from one: a bundle holds its
/// programs in `bin/`, beside its `manifest.json` (manifest.json(5)).
pub(crate) fn bundle_of(program: &Path) -> Option<&Path> {
    program
        .parent()
        .filter(|bin| bin.file_name().is_some_and(|name| name == "bin"))
        .and_then(Path::parent)
        .filter(|bundle| bundle.join("manifest.json").is_file())
}

/// The bundle `program` runs from, as [`bundle_of`] finds it, its manifest
/// checked to give `id`.
fn checked_bundle(id: &str, program: &Path) -> Result<Option<(PathBuf, Manifest)>> {
    let Some(bundle) = bundle_of(program) else { return Ok(None) };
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
    Ok(Some((bundle.to_path_buf(), manifest)))
}

/// The line [`reported`] writes to the system's log for `error`, at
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
    fn an_app_out_of_a_bundle_keeps_its_files_where_no_bundle_s_data_is() {
        let of = |in_bundle| Folders::of("org.example.counter", Path::new("/users/ann"), in_bundle);
        let (bundled, run) = (of(true), of(false));
        assert_eq!(bundled.data, Path::new("/users/ann"), "a bundle's app has its data as HOME");
        assert_eq!(run.data, Path::new("/users/ann/.local/share/org.example.counter"));
        assert_eq!(run.cache, run.data.join("cache"));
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
        let (found, manifest) = checked.unwrap().expect("the program is in a bundle");
        assert_eq!((found, manifest.name.0.as_str()), (folder, "Counter"));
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
        assert!(checked_bundle("org.example.counter", &elsewhere).unwrap().is_none());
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
