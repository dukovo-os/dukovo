// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! files.json(5) as a program holds it: read, watched, and changed one key
//! at a time.
//!
//! [`Settings::news`] tells when a file changed, whoever changed it. What
//! the person changes here shows at once; the [`Write`] that comes of it
//! waits for the disk, so it goes to `cx.spawn_blocking`, and
//! [`Settings::take_back`] undoes a change that could not be written. A key
//! that the system's file fixes is not changed: [`Settings::is_fixed`] says
//! so before one offers it.
//!
//! What the files hold and which values a key takes is
//! `settings_file::files`. How each folder was looked at last is
//! [`crate::views`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dukui::{Commands, Subscription};
use serde_json::Value;
pub use settings_file::files::{
    Favorite, Files, Look, NewIn, OpenAt, PLACES_MOST, Sidebar, Trash, When,
};
use settings_file::files::{PERSONAL, SYSTEM};
use settings_file::{Watched, change, with, without};
use sysapi::poll::{PollFd, poll};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::bell::Bell;
use crate::places::Places;

/// A change of one setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// `open_at`.
    OpenAt(OpenAt),
    /// `new_in`.
    NewIn(NewIn),
    /// `one_press`.
    OnePress(bool),
    /// `tab_row`.
    TabRow(bool),
    /// `view.default`.
    DefaultLook(Look),
    /// `view.same`.
    SameView(bool),
    /// `folders_first`.
    FoldersFirst(bool),
    /// `hidden`.
    Hidden(bool),
    /// `endings`.
    Endings(bool),
    /// `check_boxes`.
    CheckBoxes(When),
    /// `folder_sizes`.
    FolderSizes(When),
    /// `units`: whether a kilobyte is 1,024 bytes.
    In1024s(bool),
    /// `ask_trash`.
    AskTrash(bool),
    /// `trash.days`.
    TrashDays(Option<u32>),
    /// `sidebar.join`.
    Join(bool),
    /// Puts a favorite into `sidebar.favorites`, before the one with the
    /// path `before` or at the end. One that is there is moved, and keeps
    /// its name.
    Favorite {
        /// Its path.
        path: String,
        /// The one it is to stand before.
        before: Option<String>,
    },
    /// Gives a favorite the person's own name, or its own again.
    NameFavorite {
        /// Its path.
        path: String,
        /// The name.
        name: Option<String>,
    },
    /// Takes the favorite with this path out.
    NoFavorite(String),
    /// `sidebar.order`: the home folder's folders, in this order.
    Order(Vec<String>),
    /// Leaves the place with this path out of the sidebar.
    Hide(String),
    /// Shows the place with this path in the sidebar again.
    Show(String),
}

impl Change {
    /// The key it changes, a group's as `group.key`.
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            Change::OpenAt(_) => "open_at",
            Change::NewIn(_) => "new_in",
            Change::OnePress(_) => "one_press",
            Change::TabRow(_) => "tab_row",
            Change::DefaultLook(_) => "view.default",
            Change::SameView(_) => "view.same",
            Change::FoldersFirst(_) => "folders_first",
            Change::Hidden(_) => "hidden",
            Change::Endings(_) => "endings",
            Change::CheckBoxes(_) => "check_boxes",
            Change::FolderSizes(_) => "folder_sizes",
            Change::In1024s(_) => "units",
            Change::AskTrash(_) => "ask_trash",
            Change::TrashDays(_) => "trash.days",
            Change::Join(_) => "sidebar.join",
            Change::Favorite { .. } | Change::NameFavorite { .. } | Change::NoFavorite(_) => {
                "sidebar.favorites"
            }
            Change::Order(_) => "sidebar.order",
            Change::Hide(_) | Change::Show(_) => "sidebar.hidden",
        }
    }

    /// Makes it in `files`.
    fn make(&self, files: &mut Files) {
        let sidebar = &mut files.sidebar;
        match self {
            Change::OpenAt(at) => files.open_at = at.clone(),
            Change::NewIn(new_in) => files.new_in = *new_in,
            Change::OnePress(is) => files.one_press = *is,
            Change::TabRow(is) => files.tab_row = *is,
            Change::DefaultLook(look) => files.view.default = *look,
            Change::SameView(is) => files.view.same = *is,
            Change::FoldersFirst(is) => files.folders_first = *is,
            Change::Hidden(is) => files.hidden = *is,
            Change::Endings(is) => files.endings = *is,
            Change::CheckBoxes(when) => files.check_boxes = *when,
            Change::FolderSizes(when) => files.folder_sizes = *when,
            Change::In1024s(is) => files.in_1024s = *is,
            Change::AskTrash(is) => files.ask_trash = *is,
            Change::TrashDays(days) => files.trash.days = *days,
            Change::Join(is) => sidebar.join = *is,
            Change::Favorite { path, before } => {
                put_favorite(&mut sidebar.favorites, path, before.as_deref());
            }
            Change::NameFavorite { path, name } => {
                if let Some(its) = sidebar.favorites.iter_mut().find(|its| its.path == *path) {
                    its.name.clone_from(name);
                }
            }
            Change::NoFavorite(path) => sidebar.favorites.retain(|its| its.path != *path),
            Change::Order(order) => sidebar.order.clone_from(order),
            Change::Hide(path) => {
                if !sidebar.hidden.contains(path) {
                    sidebar.hidden.push(path.clone());
                }
            }
            Change::Show(path) => sidebar.hidden.retain(|its| its != path),
        }
    }

    /// The value its key has in `files`, as the file is to hold it.
    fn value(&self, files: &Files) -> Value {
        match self {
            Change::OpenAt(_) => match &files.open_at {
                OpenAt::Home => "home".into(),
                OpenAt::Computer => "computer".into(),
                OpenAt::Last => "last".into(),
                OpenAt::Folder(path) => path.clone().into(),
            },
            Change::NewIn(_) => word_of(&NewIn::WORDS, &files.new_in),
            Change::OnePress(_) => files.one_press.into(),
            Change::TabRow(_) => files.tab_row.into(),
            Change::DefaultLook(_) => word_of(&Look::WORDS, &files.view.default),
            Change::SameView(_) => files.view.same.into(),
            Change::FoldersFirst(_) => files.folders_first.into(),
            Change::Hidden(_) => files.hidden.into(),
            Change::Endings(_) => files.endings.into(),
            Change::CheckBoxes(_) => word_of(&When::CHECK_BOXES, &files.check_boxes),
            Change::FolderSizes(_) => word_of(&When::FOLDER_SIZES, &files.folder_sizes),
            Change::In1024s(_) => if files.in_1024s { 1_024 } else { 1_000 }.into(),
            Change::AskTrash(_) => files.ask_trash.into(),
            Change::TrashDays(_) => files.trash.days.map_or("never".into(), Value::from),
            Change::Join(_) => files.sidebar.join.into(),
            Change::Favorite { .. } | Change::NameFavorite { .. } | Change::NoFavorite(_) => {
                files.sidebar.favorites.iter().map(Favorite::entry).collect()
            }
            Change::Order(_) => files.sidebar.order.clone().into(),
            Change::Hide(_) | Change::Show(_) => files.sidebar.hidden.clone().into(),
        }
    }
}

/// The word that stands for `value` in the file. Every value has one.
fn word_of<T: PartialEq>(words: &[(&str, T)], value: &T) -> Value {
    words.iter().find(|(_, its)| its == value).map_or(Value::Null, |(word, _)| (*word).into())
}

/// Puts the favorite `path` before the one with the path `before`, or at
/// the end. One more than the file may hold stays out.
fn put_favorite(favorites: &mut Vec<Favorite>, path: &str, before: Option<&str>) {
    if before == Some(path) {
        return;
    }
    let favorite = match favorites.iter().position(|its| its.path == path) {
        Some(at) => favorites.remove(at),
        None if favorites.len() >= PLACES_MOST => return,
        None => Favorite { path: path.to_owned(), name: None },
    };
    let at = favorites.iter().position(|its| Some(its.path.as_str()) == before);
    favorites.insert(at.unwrap_or(favorites.len()), favorite);
}

/// What is to be written of a change.
#[derive(Clone, Debug)]
enum Writing {
    Change(Change),
    /// The person's own value of this key goes.
    PutBack(&'static str),
}

/// A change that is still to be written to the person's file.
#[must_use = "the change is lost when the program ends"]
#[derive(Debug)]
pub struct Write {
    system: PathBuf,
    person: PathBuf,
    writing: Writing,
}

impl Write {
    /// Writes it into the person's file as it is by now, so that no other
    /// program's change is lost. It waits for the disk, and for a moment if
    /// another program is writing the file.
    ///
    /// # Errors
    ///
    /// Why the file was not written, in words for the person.
    pub fn write(self) -> Result<(), String> {
        let (system, person) = (&self.system, &self.person);
        change(person, |before| match &self.writing {
            Writing::Change(change) => {
                // What is wrong in the files is said when they are read.
                let (mut files, _) = Files::read(system, None);
                if let Some(text) = before {
                    let _ = files.lay("", text, settings_file::desktop::Whose::Person);
                }
                change.make(&mut files);
                let (within, key) = parts(change.key());
                with(before, &within, key, &change.value(&files)).map(Some)
            }
            Writing::PutBack(key) => {
                let (within, key) = parts(key);
                before.map(|text| without(text, &within, key)).transpose()
            }
        })
        .map(|_| ())
    }
}

/// The groups of `key` and its name in them.
fn parts(key: &'static str) -> (Vec<&'static str>, &'static str) {
    match key.split_once('.') {
        Some((group, key)) => (vec![group], key),
        None => (Vec::new(), key),
    }
}

/// What a file holds by now.
#[derive(Clone, Debug)]
pub struct News {
    files: Arc<Files>,
    /// What is wrong in the files, a line for each thing, for the log.
    pub wrong: Arc<[String]>,
}

impl PartialEq for News {
    fn eq(&self, other: &News) -> bool {
        Arc::ptr_eq(&self.files, &other.files)
    }
}

/// The settings of files, as the two files have them and as the person
/// changed them here since.
#[derive(Clone, Debug)]
pub struct Settings {
    number: u64,
    system: PathBuf,
    person: PathBuf,
    files: Arc<Files>,
}

/// How many were made, by which the subscription of each is known.
static MADE: AtomicU64 = AtomicU64::new(0);

impl Settings {
    /// The settings of the person whose home `places` knows. It reads both
    /// files, which are small and on the drive the program came from.
    #[must_use]
    pub fn read(places: &Places) -> Settings {
        Settings::of(SYSTEM.into(), Path::new(places.home()).join(PERSONAL))
    }

    /// The settings that the files `system` and `person` hold.
    #[must_use]
    pub fn of(system: PathBuf, person: PathBuf) -> Settings {
        // What is wrong in them comes with the first news.
        let (files, _) = Files::read(&system, Some(&person));
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        Settings { number, system, person, files: Arc::new(files) }
    }

    /// Tells what the files hold, at first and whenever one changed, for
    /// [`Settings::hear`].
    #[must_use]
    pub fn news<C: Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let (system, person) = (self.system.clone(), self.person.clone());
        dukui::subscription::stream(("file-kit.settings", self.number), move || {
            Followed::start(system.clone(), person.clone())
        })
        .map(make)
    }

    /// Takes what the files hold by now, and says whether it is something
    /// else than was held.
    pub fn hear(&mut self, news: News) -> bool {
        let is_new = self.files != news.files;
        self.files = news.files;
        is_new
    }

    /// The settings.
    #[must_use]
    pub fn get(&self) -> &Files {
        &self.files
    }

    /// Whether an administrator fixed the key that `change` is of, so that
    /// it is shown with a lock and not changed.
    #[must_use]
    pub fn is_fixed(&self, change: &Change) -> bool {
        self.files.is_fixed(change.key())
    }

    /// Makes `change` here, at once, and gives what writes it. A key that
    /// is fixed is not changed, and there is nothing to write.
    pub fn change(&mut self, change: Change) -> Option<Write> {
        if self.is_fixed(&change) {
            return None;
        }
        change.make(Arc::make_mut(&mut self.files));
        Some(self.write(Writing::Change(change)))
    }

    /// Takes the person's own value of `key` out of their file, so that the
    /// system's counts again. It shows once the file was written.
    pub fn put_back(&self, key: &'static str) -> Write {
        self.write(Writing::PutBack(key))
    }

    /// What the files hold counts again, once the change that
    /// [`Settings::change`] made last was written, or could not be. They
    /// are read at once, as they are small.
    pub fn read_again(&mut self) {
        let (files, _) = Files::read(&self.system, Some(&self.person));
        self.files = Arc::new(files);
    }

    fn write(&self, writing: Writing) -> Write {
        Write { system: self.system.clone(), person: self.person.clone(), writing }
    }
}

/// What the thread that watches the two files told.
struct Followed {
    news: UnboundedReceiver<News>,
    bell: Option<Arc<Bell>>,
}

impl Followed {
    /// Starts the thread. A kernel that gives none leaves the settings as
    /// they were read.
    fn start(system: PathBuf, person: PathBuf) -> Followed {
        let (to, news) = unbounded_channel();
        let started = Bell::new().map(Arc::new).and_then(|bell| {
            let rung = Arc::clone(&bell);
            let name = "files.json".to_owned();
            std::thread::Builder::new()
                .name(name)
                .spawn(move || follow(&system, &person, &rung, &to))?;
            Ok(bell)
        });
        Followed { news, bell: started.ok() }
    }
}

impl futures_core::Stream for Followed {
    type Item = News;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<News>> {
        self.news.poll_recv(cx)
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        self.news.close();
        if let Some(bell) = &self.bell {
            bell.ring();
        }
    }
}

/// Reads the two files at first and whenever one changed, until nobody
/// listens.
fn follow(system: &Path, person: &Path, bell: &Bell, to: &UnboundedSender<News>) {
    let mut watched = Watched::new([system, person], []);
    let began = Instant::now();
    let now = || u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    loop {
        let (files, wrong) = Files::read(system, Some(person));
        if to.send(News { files: Arc::new(files), wrong: wrong.into() }).is_err() {
            return;
        }
        loop {
            let due = watched.due().map(|due| Duration::from_nanos(due.saturating_sub(now())));
            let mut fds = [
                PollFd::new(bell.fd(), libc::POLLIN),
                PollFd::optional(watched.waited_on(), libc::POLLIN),
            ];
            // A signal is no news: the files are asked all the same.
            let _ = poll(&mut fds, due);
            if to.is_closed() {
                return;
            }
            if !watched.changed(now()).is_empty() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, next};

    fn settings(scratch: &Scratch) -> Settings {
        Settings::of(scratch.path("system.json").into(), scratch.path("person.json").into())
    }

    fn text(scratch: &Scratch) -> String {
        std::fs::read_to_string(scratch.path("person.json")).unwrap()
    }

    #[test]
    fn every_change_is_there_at_once_and_reads_back_from_the_file() {
        let path = || "/shared/work".to_owned();
        let changes = [
            Change::OpenAt(OpenAt::Folder(path())),
            Change::NewIn(NewIn::Window),
            Change::OnePress(true),
            Change::TabRow(true),
            Change::DefaultLook(Look::Tiles),
            Change::SameView(true),
            Change::FoldersFirst(false),
            Change::Hidden(true),
            Change::Endings(false),
            Change::CheckBoxes(When::Always),
            Change::FolderSizes(When::Never),
            Change::In1024s(true),
            Change::AskTrash(true),
            Change::TrashDays(None),
            Change::Join(false),
            Change::Favorite { path: path(), before: None },
            Change::Favorite { path: "/shared".into(), before: Some(path()) },
            Change::NameFavorite { path: path(), name: Some("Work".into()) },
            Change::Order(vec![path()]),
            Change::Hide(path()),
        ];
        let scratch = Scratch::new();
        let mut settings = settings(&scratch);
        for change in changes {
            let before = settings.get().clone();
            settings.change(change.clone()).unwrap().write().unwrap();
            assert_ne!(*settings.get(), before, "{change:?} does nothing");
            assert_eq!(super::tests::settings(&scratch).get(), settings.get(), "{change:?}");
        }
        let favorites = &settings.get().sidebar.favorites;
        let favorites: Vec<_> =
            favorites.iter().map(|its| (&*its.path, its.name.as_deref())).collect();
        assert_eq!(favorites, [("/shared", None), ("/shared/work", Some("Work"))]);
        settings.change(Change::NoFavorite(path())).unwrap().write().unwrap();
        settings.change(Change::Show(path())).unwrap().write().unwrap();
        let read = super::tests::settings(&scratch);
        assert_eq!(read.get().sidebar.favorites.len(), 1);
        assert!(read.get().sidebar.hidden.is_empty());
    }

    #[test]
    fn a_change_leaves_the_rest_of_the_file_as_somebody_wrote_it() {
        let scratch = Scratch::new();
        scratch.write("person.json", "{\n    \"hidden\": true,\n  \"later\": 1\n}\n");
        let mut settings = settings(&scratch);
        // Another program writes a key meanwhile.
        let written = text(&scratch).replace("true", "false");
        scratch.write("person.json", &written);
        settings.change(Change::Endings(false)).unwrap().write().unwrap();
        let text = text(&scratch);
        assert!(text.starts_with("{\n    \"hidden\"") && text.contains("\"later\": 1"), "{text}");
        assert!(
            text.contains("\"hidden\": false") && text.contains("\"endings\": false"),
            "{text}"
        );
        settings.put_back("endings").write().unwrap();
        assert!(!super::tests::text(&scratch).contains("endings"));
    }

    #[test]
    fn what_an_administrator_fixed_is_not_changed() {
        let scratch = Scratch::new();
        scratch.write("system.json", r#"{"hidden": true, "fixed": ["hidden"]}"#);
        let mut settings = settings(&scratch);
        assert!(settings.is_fixed(&Change::Hidden(false)));
        assert!(settings.change(Change::Hidden(false)).is_none());
        assert!(settings.get().hidden);
        assert!(!settings.is_fixed(&Change::Endings(false)));
    }

    #[test]
    fn a_change_of_the_file_is_told_and_one_that_failed_is_taken_back() {
        let scratch = Scratch::new();
        let mut settings = settings(&scratch);
        let (system, person) = (settings.system.clone(), settings.person.clone());
        let mut followed = Followed::start(system, person);
        assert!(!settings.hear(next(&mut followed)), "it is as it was read");
        scratch.write("person.json", r#"{"hidden": true}"#);
        assert!(settings.hear(next(&mut followed)));
        assert!(settings.get().hidden);
        drop(settings.change(Change::Hidden(false)));
        assert!(!settings.get().hidden);
        settings.read_again();
        assert!(settings.get().hidden, "nothing was written");
        scratch.write("person.json", "{ no");
        assert!(!next(&mut followed).wrong.is_empty());
    }
}
