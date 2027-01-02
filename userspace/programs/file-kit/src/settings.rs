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
//! Two things are desktop.json(5)'s, as they are the same on the desktop and
//! in a window of files: whether one press opens ([`Settings::one_press`]),
//! and the lines that the person took out of the menus, which
//! [`Settings::edited`] leaves out. They are read and watched here too.
//!
//! What the files hold and which values a key takes is
//! `settings_file::files`. How each folder was looked at last is
//! [`crate::views`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::{Commands, Subscription};
use settings_file::desktop::{self, Desktop, Hidden};
pub use settings_file::files::{
    Favorite, Files, Kept, Look, NewIn, OpenAt, PLACES_MOST, Sidebar, Trash, When,
};
use settings_file::files::{PERSONAL, SYSTEM};
use settings_file::{change, with, without};
use tokio::sync::mpsc::UnboundedSender;

use crate::bell::Bell;
use crate::following::{Following, Watching, Woken};
use crate::menus::Menu;
use crate::places::Places;

/// A change of one setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// `open_at`.
    OpenAt(OpenAt),
    /// `new_in`.
    NewIn(NewIn),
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
    /// `pictures`.
    Pictures(When),
    /// `branches`.
    Branches(When),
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
    /// Keeps a search, in place of the one that has its name.
    KeepSearch(Kept),
    /// Gives the search `from` the name `to`, which no other has.
    NameSearch {
        /// Its name.
        from: String,
        /// The new one.
        to: String,
    },
    /// Keeps the search with this name no longer.
    NoSearch(String),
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
            Change::TabRow(_) => "tab_row",
            Change::DefaultLook(_) => "view.default",
            Change::SameView(_) => "view.same",
            Change::FoldersFirst(_) => "folders_first",
            Change::Hidden(_) => "hidden",
            Change::Endings(_) => "endings",
            Change::CheckBoxes(_) => "check_boxes",
            Change::FolderSizes(_) => "folder_sizes",
            Change::Pictures(_) => "pictures",
            Change::Branches(_) => "branches",
            Change::In1024s(_) => "units",
            Change::AskTrash(_) => "ask_trash",
            Change::TrashDays(_) => "trash.days",
            Change::Join(_) => "sidebar.join",
            Change::Favorite { .. } | Change::NameFavorite { .. } | Change::NoFavorite(_) => {
                "sidebar.favorites"
            }
            Change::KeepSearch(_) | Change::NameSearch { .. } | Change::NoSearch(_) => {
                "search.kept"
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
            Change::TabRow(is) => files.tab_row = *is,
            Change::DefaultLook(look) => files.view.default = *look,
            Change::SameView(is) => files.view.same = *is,
            Change::FoldersFirst(is) => files.folders_first = *is,
            Change::Hidden(is) => files.hidden = *is,
            Change::Endings(is) => files.endings = *is,
            Change::CheckBoxes(when) => files.check_boxes = *when,
            Change::FolderSizes(when) => files.folder_sizes = *when,
            Change::Pictures(when) => files.pictures = *when,
            Change::Branches(when) => files.branches = *when,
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
            Change::KeepSearch(search) => {
                let kept = &mut files.search.kept;
                match kept.iter().position(|its| its.name == search.name) {
                    Some(at) => kept[at].clone_from(search),
                    None if kept.len() < PLACES_MOST => kept.push(search.clone()),
                    None => {}
                }
            }
            Change::NameSearch { from, to } => {
                let kept = &mut files.search.kept;
                if kept.iter().all(|its| its.name != *to)
                    && let Some(its) = kept.iter_mut().find(|its| its.name == *from)
                {
                    its.name.clone_from(to);
                }
            }
            Change::NoSearch(name) => files.search.kept.retain(|its| its.name != *name),
            Change::Order(order) => sidebar.order.clone_from(order),
            Change::Hide(path) => {
                if !sidebar.hidden.contains(path) {
                    sidebar.hidden.push(path.clone());
                }
            }
            Change::Show(path) => sidebar.hidden.retain(|its| its != path),
        }
    }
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
                let value = files.value(change.key()).unwrap_or_default();
                let (within, key) = parts(change.key());
                with(before, &within, key, &value).map(Some)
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

/// What the desktop's files say of files.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shared {
    /// The lines that the person took out of the menus.
    hidden: Hidden,
    /// Whether one press opens.
    one_press: bool,
    /// Whether the files that were opened lately are listed.
    lists_recent: bool,
}

/// What a file holds by now.
#[derive(Clone, Debug)]
pub struct News {
    files: Arc<Files>,
    shared: Arc<Shared>,
    /// What is wrong in the files, a line for each thing, for the log.
    pub wrong: Arc<[String]>,
}

impl PartialEq for News {
    fn eq(&self, other: &News) -> bool {
        Arc::ptr_eq(&self.files, &other.files) && Arc::ptr_eq(&self.shared, &other.shared)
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
    shared: Arc<Shared>,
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

    /// The settings that the files `system` and `person` hold, with what the
    /// desktop.json beside each has.
    #[must_use]
    pub fn of(system: PathBuf, person: PathBuf) -> Settings {
        // What is wrong in them comes with the first news.
        let (files, _) = Files::read(&system, Some(&person));
        let shared = Arc::new(shared_in(&beside([&system, &person])));
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        Settings { number, system, person, files: Arc::new(files), shared }
    }

    /// Tells what the files hold, at first and whenever one changed, for
    /// [`Settings::hear`].
    #[must_use]
    pub fn news<C: Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let (system, person) = (self.system.clone(), self.person.clone());
        dukui::subscription::stream(("file-kit.settings", self.number), move || {
            start(system.clone(), person.clone())
        })
        .map(make)
    }

    /// Takes what the files hold by now, and says whether it is something
    /// else than was held.
    pub fn hear(&mut self, news: News) -> bool {
        let is_new = self.files != news.files || self.shared != news.shared;
        self.files = news.files;
        self.shared = news.shared;
        is_new
    }

    /// The settings.
    #[must_use]
    pub fn get(&self) -> &Files {
        &self.files
    }

    /// Whether one press opens a file, and not two.
    #[must_use]
    pub fn one_press(&self) -> bool {
        self.shared.one_press
    }

    /// Whether the files that were opened lately are listed.
    #[must_use]
    pub fn lists_recent(&self) -> bool {
        self.shared.lists_recent
    }

    /// `menu` as it is to be shown: without the lines that the person took
    /// out of it.
    #[must_use]
    pub fn edited(&self, menu: Menu) -> Menu {
        menu.without(&self.shared.hidden)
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

/// The two files of the desktop's settings, the system's and the person's,
/// which are in the folders of these two.
fn beside(files: [&Path; 2]) -> [PathBuf; 2] {
    let name = Path::new(desktop::SYSTEM).file_name().unwrap_or_default();
    files.map(|file| file.with_file_name(name))
}

/// What the desktop's files have by now. What is wrong in those is the
/// desktop's to say.
fn shared_in([system, person]: &[PathBuf; 2]) -> Shared {
    let (desktop, _) = Desktop::read(system, Some(person));
    Shared {
        hidden: desktop.hidden_lines,
        one_press: desktop.icons.one_press,
        lists_recent: desktop.super_menu.show_recent,
    }
}

/// Reads the files at first and whenever one changed, until nobody listens.
fn follow(system: &Path, person: &Path, bell: &Bell, to: &UnboundedSender<News>) {
    let desktop = beside([system, person]);
    let mut watching = Watching::new([system, person, &desktop[0], &desktop[1]]);
    loop {
        let (files, wrong) = Files::read(system, Some(person));
        let shared = Arc::new(shared_in(&desktop));
        if to.send(News { files: Arc::new(files), shared, wrong: wrong.into() }).is_err() {
            return;
        }
        if watching.wait(bell, to, None) == Woken::Alone {
            return;
        }
    }
}

/// Follows the files of the system and of the person.
fn start(system: PathBuf, person: PathBuf) -> Following<News> {
    Following::start("files.json", move |bell, to| follow(&system, &person, bell, to))
}

#[cfg(test)]
mod tests {
    use dukui::Text;

    use super::*;
    use crate::menus::{Does, Line, Part};
    use crate::scratch::{Scratch, next};

    fn settings(scratch: &Scratch) -> Settings {
        Settings::of(scratch.path("system.json").into(), scratch.path("person.json").into())
    }

    fn text(scratch: &Scratch) -> String {
        std::fs::read_to_string(scratch.path("person.json")).unwrap()
    }

    fn kept(name: &str) -> Kept {
        let (looks_for, folder) = ("tax kind:text".to_owned(), Some("/shared".to_owned()));
        Kept { name: name.into(), looks_for, folder, names_alone: false, hidden: true }
    }

    #[test]
    fn a_kept_search_has_a_name_of_its_own() {
        let mut files = Files::default();
        for name in ["Tax", "Old", "Tax"] {
            Change::KeepSearch(kept(name)).make(&mut files);
        }
        Change::NameSearch { from: "Tax".into(), to: "Old".into() }.make(&mut files);
        let names: Vec<_> = files.search.kept.iter().map(|its| &*its.name).collect();
        assert_eq!(names, ["Tax", "Old"]);
    }

    #[test]
    fn every_change_is_there_at_once_and_reads_back_from_the_file() {
        let path = || "/shared/work".to_owned();
        let changes = [
            Change::OpenAt(OpenAt::Folder(path())),
            Change::NewIn(NewIn::Window),
            Change::TabRow(true),
            Change::DefaultLook(Look::Tiles),
            Change::SameView(true),
            Change::FoldersFirst(false),
            Change::Hidden(true),
            Change::Endings(false),
            Change::CheckBoxes(When::Always),
            Change::FolderSizes(When::Never),
            Change::Pictures(When::Always),
            Change::Branches(When::Never),
            Change::In1024s(true),
            Change::AskTrash(true),
            Change::TrashDays(None),
            Change::Join(false),
            Change::Favorite { path: path(), before: None },
            Change::Favorite { path: "/shared".into(), before: Some(path()) },
            Change::NameFavorite { path: path(), name: Some("Work".into()) },
            Change::KeepSearch(kept("Tax")),
            Change::NameSearch { from: "Tax".into(), to: "Taxes".into() },
            Change::NoSearch("Taxes".into()),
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
    fn the_lines_of_a_menu_and_the_press_that_opens_are_the_desktops_file_to_say() {
        let scratch = Scratch::new();
        let file = |whose: &str| PathBuf::from(scratch.path(whose)).join("files.json");
        let mut settings = Settings::of(file("system"), file("person"));
        let lines = |settings: &Settings| {
            let does = Does::PLAIN.iter().filter(|does| matches!(does, Does::Open | Does::Eject));
            let line = |does: &Does| Line {
                does: does.clone(),
                words: Text::data(does.id()),
                app: None,
                icon: None,
                ticked: None,
                refusal: None,
            };
            let parts = does.map(|does| Part::Line(line(does))).collect();
            let menu = Menu { name: "drive", row: Vec::new(), parts };
            settings.edited(menu).lines().map(|line| line.does.clone()).collect::<Vec<_>>()
        };
        assert_eq!(lines(&settings), [Does::Open, Does::Eject]);
        assert!(!settings.one_press());
        let mut followed = start(settings.system.clone(), settings.person.clone());
        assert!(!settings.hear(next(&mut followed)));
        scratch.folder("person");
        scratch.write("person/desktop.json", r#"{"menus": {"hidden": {"drive": ["open"]}}}"#);
        assert!(settings.hear(next(&mut followed)));
        assert_eq!(lines(&settings), [Does::Eject]);
        assert_eq!(lines(&Settings::of(file("system"), file("person"))), [Does::Eject]);
        scratch.write("person/desktop.json", r#"{"icons": {"one_press": true}}"#);
        assert!(settings.hear(next(&mut followed)));
        assert!(settings.one_press());
    }

    #[test]
    fn a_change_of_the_file_is_told_and_one_that_failed_is_taken_back() {
        let scratch = Scratch::new();
        let mut settings = settings(&scratch);
        let (system, person) = (settings.system.clone(), settings.person.clone());
        let mut followed = start(system, person);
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
