// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How each folder is shown: the view, the size of its icons, the order
//! and the columns.
//!
//! A folder has its own view once the person changed it there, else the one
//! that fits what it is for (Pictures and Videos large icons, Downloads the
//! newest first by day), else the default of files.json(5). With `view.same`
//! every folder has the default.
//!
//! The views the person made are the state of windows and no settings, so
//! they are in a file of their own, [`FILE`] in the home folder, for the
//! last [`FOLDERS_MOST`] folders. A file that cannot be read counts as none:
//! nothing but the views is lost with it.
//!
//! Settings forgets them all while a window of Atlas is open, which that
//! window hears by [`Views::news`].

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dukui::{Commands, Subscription};
use serde::{Deserialize, Serialize};
use settings_file::change;
use settings_file::files::{Files, Look};
use tokio::sync::mpsc::UnboundedSender;

use crate::bell::Bell;
use crate::following::{Following, Watching, Woken};
use crate::order::{Column, Groups, Order};
use crate::places::{Place, Places, Where};

/// The file with the views, in the home folder.
pub const FILE: &str = ".local/state/files/views.json";

/// How many folders keep a view of their own.
pub const FOLDERS_MOST: usize = 2_000;

/// How many bytes of the file the views take at the most, well within what
/// a file of settings may have. Folders with very long paths reach it first.
const BYTES_MOST: usize = 900 << 10;

/// The smallest and the largest icon, in points.
pub const POINTS: std::ops::RangeInclusive<u16> = 16..=256;

/// How long the thread that follows the file waits for a change that is on
/// its way into it.
const UNWRITTEN: Duration = Duration::from_millis(500);

/// How a folder is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The view.
    pub look: Look,
    /// The size of the icons in points, where it is between the sizes that
    /// the views have.
    pub points: Option<u16>,
    /// The order.
    pub order: Order,
    /// The columns of "Details", in their order.
    pub columns: Vec<Column>,
}

impl View {
    /// The size of its icons, in points.
    #[must_use]
    pub fn icon_points(&self) -> u16 {
        self.points.unwrap_or(match self.look {
            Look::ExtraLarge => 256,
            Look::Large => 96,
            Look::Medium | Look::Tiles | Look::Content => 48,
            Look::Small | Look::List | Look::Details | Look::Columns => 16,
        })
    }

    /// The same with the icons of `points`: a view of icons becomes the one
    /// whose size is nearest below.
    #[must_use]
    pub fn sized(self, points: u16) -> View {
        let points = points.clamp(*POINTS.start(), *POINTS.end());
        let look = match self.look {
            Look::ExtraLarge | Look::Large | Look::Medium | Look::Small => match points {
                ..32 => Look::Small,
                32..72 => Look::Medium,
                72..176 => Look::Large,
                _ => Look::ExtraLarge,
            },
            look => look,
        };
        let sized = View { look, points: None, ..self };
        if sized.icon_points() == points { sized } else { View { points: Some(points), ..sized } }
    }

    /// The same as `look`, whose icons have the size that view has.
    #[must_use]
    pub fn looking(self, look: Look) -> View {
        View { look, points: None, ..self }
    }
}

/// The columns a folder has at first.
const COLUMNS: [Column; 4] = [Column::Name, Column::Changed, Column::Kind, Column::Size];
/// The columns the Trash has at first.
const TRASH_COLUMNS: [Column; 5] =
    [Column::Name, Column::Deleted, Column::From, Column::Size, Column::Goes];

/// The columns of the top of the main disk, whose folders are told by what
/// they are for.
const MAIN_DISK_COLUMNS: [Column; 2] = [Column::Name, Column::Kind];

/// The columns that show what was found at first.
const SEARCH_COLUMNS: [Column; 5] =
    [Column::Name, Column::Folder, Column::Changed, Column::Kind, Column::Size];

/// The columns that the recent files have at first.
const RECENT_COLUMNS: [Column; 3] = [Column::Name, Column::Folder, Column::Opened];
/// Those of the folders that others share.
const SHARED_COLUMNS: [Column; 3] = [Column::Name, Column::Owner, Column::Changed];

/// The view of the place `at` until the person changes it there.
#[must_use]
pub fn first(at: &Where, files: &Files, places: &Places) -> View {
    let order = Order { folders_first: files.folders_first, ..Order::default() };
    let view = |look, order| View { look, points: None, order, columns: COLUMNS.to_vec() };
    let plain = view(files.view.default, order);
    match at {
        Where::Earlier(was) => first(&Where::Folder(was.now()), files, places),
        // What went last is what is looked for, be it a folder or a file.
        Where::Trash => {
            let newest = Order { folders_first: false, ..order.sorted_by(Column::Deleted) };
            View { columns: TRASH_COLUMNS.to_vec(), ..view(Look::Details, newest) }
        }
        // It has room for the words that were found in a file.
        Where::Search(_) => {
            View { columns: SEARCH_COLUMNS.to_vec(), ..view(Look::Content, Order::BEST) }
        }
        Where::Recent => {
            let columns = RECENT_COLUMNS.to_vec();
            View { columns, ..view(Look::Details, Order::LAST_OPENED) }
        }
        Where::Shared => View { columns: SHARED_COLUMNS.to_vec(), ..view(Look::Details, order) },
        Where::Folder(path) if !files.view.same => match places.place(path) {
            Some(Place::Pictures | Place::Videos) => view(Look::Large, order),
            Some(Place::Music) => view(Look::Details, order),
            Some(Place::Downloads) => {
                let newest = Order { groups: Groups::Day, ..order.sorted_by(Column::Changed) };
                view(Look::Details, newest)
            }
            Some(Place::MainDisk) => {
                View { columns: MAIN_DISK_COLUMNS.to_vec(), ..view(Look::Details, order) }
            }
            _ => plain,
        },
        _ => plain,
    }
}

/// A folder's view as the file has it. A word that this version does not
/// know leaves the first view's in its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    path: String,
    look: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    points: Option<u16>,
    by: String,
    #[serde(default)]
    down: bool,
    #[serde(default)]
    groups: String,
    #[serde(default)]
    columns: Vec<String>,
}

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Folders {
    /// The folders, the one changed last at the end.
    folders: Vec<Kept>,
}

/// The views the person gave folders.
#[derive(Clone, Debug)]
pub struct Views {
    file: PathBuf,
    kept: Folders,
    written: Arc<Written>,
}

/// How far the changes made here are written, which tells whether the file
/// has all of them.
#[derive(Debug, Default)]
struct Written {
    /// How many changes were begun and ended, of which each counts twice.
    turns: AtomicU64,
    /// How many are not written yet.
    left: AtomicU64,
}

impl Written {
    /// Nothing is left to be written: how many turns there were. None
    /// while something is.
    fn whole(&self) -> Option<u64> {
        let turns = self.turns.load(Ordering::SeqCst);
        let is_whole = self.left.load(Ordering::SeqCst) == 0;
        // The last change may have been written between the two.
        (is_whole && self.turns.load(Ordering::SeqCst) == turns).then_some(turns)
    }
}

/// The views as the file had them, for [`Views::hear`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    /// How many turns there were before the file was read.
    turns: u64,
    kept: Arc<Folders>,
}

/// A change of the views that is still to be written.
#[must_use = "the view is lost when the program ends"]
#[derive(Debug)]
pub struct Write {
    file: PathBuf,
    /// The view to keep, or none to forget them all.
    kept: Option<Kept>,
    _under_way: UnderWay,
}

/// Counts a change as under way until it goes, written or not.
#[derive(Debug)]
struct UnderWay(Arc<Written>);

impl UnderWay {
    fn new(written: &Arc<Written>) -> UnderWay {
        written.left.fetch_add(1, Ordering::SeqCst);
        written.turns.fetch_add(1, Ordering::SeqCst);
        UnderWay(Arc::clone(written))
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        self.0.turns.fetch_add(1, Ordering::SeqCst);
        self.0.left.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Write {
    /// Writes it. It waits for the disk.
    ///
    /// # Errors
    ///
    /// Why the file was not written, in words for the log: the view counts
    /// in this window until the file changes.
    pub fn write(self) -> Result<(), String> {
        let Write { file, kept, _under_way } = self;
        change(&file, |before| {
            let mut folders = Folders::default();
            if let Some(kept) = kept {
                folders = before.map_or_default(Folders::of);
                folders.keep(kept);
            }
            serde_json::to_string(&folders).map(Some).map_err(|error| error.to_string())
        })
        .map(|_| ())
    }
}

impl Folders {
    /// Those that `file` has. One that cannot be read has none.
    fn in_file(file: &Path) -> Folders {
        let text = settings_file::read(file).ok().flatten();
        text.as_deref().map_or_default(Folders::of)
    }

    fn of(text: &str) -> Folders {
        serde_json::from_str(text).unwrap_or_default()
    }

    /// Keeps `kept` as the last, and lets the first go where there are too
    /// many.
    fn keep(&mut self, kept: Kept) {
        self.folders.retain(|its| its.path != kept.path);
        self.folders.push(kept);
        let mut bytes = 0;
        // The words beside a path take less than this.
        let fit = self.folders.iter().rev().take(FOLDERS_MOST).take_while(|its| {
            bytes += 2 * its.path.len() + 256;
            bytes <= BYTES_MOST
        });
        let gone = self.folders.len() - fit.count();
        self.folders.drain(..gone);
    }
}

impl Views {
    /// The views of the person whose home `places` knows.
    #[must_use]
    pub fn read(places: &Places) -> Views {
        Views::of(Path::new(places.home()).join(FILE))
    }

    /// The views that the file `file` holds.
    #[must_use]
    pub fn of(file: PathBuf) -> Views {
        let kept = Folders::in_file(&file);
        Views { file, kept, written: Arc::default() }
    }

    /// Whether no folder has a view of its own.
    #[must_use]
    pub fn are_none(&self) -> bool {
        self.kept.folders.is_empty()
    }

    /// Tells what the file holds, at first and whenever it changed, for
    /// [`Views::hear`].
    #[must_use]
    pub fn news<C: Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let (file, written) = (self.file.clone(), Arc::clone(&self.written));
        dukui::subscription::stream(("file-kit.views", file.clone()), move || {
            start(file.clone(), Arc::clone(&written))
        })
        .map(make)
    }

    /// Takes what the file holds by now, and says whether it is something
    /// else than was held. What was read before the last change made here
    /// was written says nothing.
    pub fn hear(&mut self, news: News) -> bool {
        let is_new = self.written.whole() == Some(news.turns) && self.kept != *news.kept;
        if is_new {
            self.kept = Arc::unwrap_or_clone(news.kept);
        }
        is_new
    }

    /// The view of the place `at`.
    #[must_use]
    pub fn view(&self, at: &Where, files: &Files, places: &Places) -> View {
        let first = first(at, files, places);
        if files.view.same && !matches!(at, Where::Trash) && !at.gathers() {
            return first;
        }
        let name = name_of(at);
        match self.kept.folders.iter().rfind(|kept| kept.path == name) {
            Some(kept) => kept.view(first),
            None => first,
        }
    }

    /// Keeps `view` for the place `at`, and gives what writes it.
    pub fn keep(&mut self, at: &Where, view: &View) -> Write {
        let kept = Kept::of(&name_of(at), view);
        self.kept.keep(kept.clone());
        self.write(Some(kept))
    }

    /// Forgets the views of all folders, and gives what writes that.
    pub fn forget(&mut self) -> Write {
        self.kept = Folders::default();
        self.write(None)
    }

    fn write(&self, kept: Option<Kept>) -> Write {
        Write { file: self.file.clone(), kept, _under_way: UnderWay::new(&self.written) }
    }
}

/// Follows the file `file`, of which `written` says how far what was changed
/// here is in it.
fn start(file: PathBuf, written: Arc<Written>) -> Following<News> {
    Following::start("views.json", move |bell, to| follow(&file, &written, bell, to))
}

/// Tells what the file holds at first and whenever it changed, until nobody
/// listens.
fn follow(file: &Path, written: &Written, bell: &Bell, to: &UnboundedSender<News>) {
    let mut watching = Watching::new([file]);
    loop {
        // Asked before the file is read, which then has all of them.
        let turns = written.whole();
        if let Some(turns) = turns {
            let kept = Arc::new(watching.text(file).map_or_default(Folders::of));
            if to.send(News { turns, kept }).is_err() {
                return;
            }
        }
        // What is on its way into the file may be there before it counts
        // as written, and nothing changes after that.
        let again = turns.is_none().then(|| Instant::now() + UNWRITTEN);
        if watching.wait(bell, to, again) == Woken::Alone {
            return;
        }
    }
}

/// The name of a place in the file. No path is without a slash.
fn name_of(at: &Where) -> Cow<'_, str> {
    Cow::Borrowed(match at {
        Where::Folder(path) | Where::Administrator(path) => path,
        Where::Computer => "computer",
        Where::Photos(_) => "photos",
        Where::Trash => "trash",
        Where::Recent => "recent",
        Where::Shared => "shared",
        Where::Network => "network",
        // Whatever is looked for, it is shown in one way.
        Where::Search(_) => "search",
        // A folder looks the same at every moment.
        Where::Earlier(was) => return Cow::Owned(was.now()),
    })
}

/// The words of the orders and the groups in the file.
const COLUMN_WORDS: [(&str, Column); 14] = [
    ("name", Column::Name),
    ("changed", Column::Changed),
    ("made", Column::Made),
    ("kind", Column::Kind),
    ("size", Column::Size),
    ("owner", Column::Owner),
    ("rights", Column::Rights),
    ("ending", Column::Ending),
    ("deleted", Column::Deleted),
    ("from", Column::From),
    ("goes", Column::Goes),
    ("best", Column::Best),
    ("folder", Column::Folder),
    ("opened", Column::Opened),
];
const GROUPS_WORDS: [(&str, Groups); 6] = [
    ("no", Groups::No),
    ("name", Groups::Name),
    ("kind", Groups::Kind),
    ("day", Groups::Day),
    ("size", Groups::Size),
    ("found", Groups::Found),
];

/// The word of `value`. Each has one.
fn word<T: PartialEq>(words: &[(&'static str, T)], value: &T) -> String {
    words.iter().find(|(_, its)| its == value).map_or("", |(word, _)| *word).to_owned()
}

/// What `word` stands for.
fn read<T: Copy>(words: &[(&str, T)], word: &str) -> Option<T> {
    words.iter().find(|(its, _)| *its == word).map(|(_, value)| *value)
}

impl Kept {
    fn of(path: &str, view: &View) -> Kept {
        Kept {
            path: path.to_owned(),
            look: word(&Look::WORDS, &view.look),
            points: view.points,
            by: word(&COLUMN_WORDS, &view.order.by),
            down: view.order.down,
            groups: word(&GROUPS_WORDS, &view.order.groups),
            columns: view.columns.iter().map(|column| word(&COLUMN_WORDS, column)).collect(),
        }
    }

    /// The view, with that of `first` for each part it does not say.
    fn view(&self, first: View) -> View {
        let mut columns: Vec<Column> = Vec::new();
        for column in self.columns.iter().filter_map(|word| read(&COLUMN_WORDS, word)) {
            if !columns.contains(&column) {
                columns.push(column);
            }
        }
        // A list without names is none.
        if !columns.contains(&Column::Name) {
            columns = first.columns;
        }
        let order = read(&COLUMN_WORDS, &self.by).map_or(first.order, |by| Order {
            by,
            down: self.down,
            groups: read(&GROUPS_WORDS, &self.groups).unwrap_or_default(),
            folders_first: first.order.folders_first,
        });
        View {
            look: read(&Look::WORDS, &self.look).unwrap_or(first.look),
            points: self.points.filter(|points| POINTS.contains(points)),
            order,
            columns,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::{Scratch, next};

    fn at(path: &str) -> Where {
        Where::Folder(path.to_owned())
    }

    fn places() -> Places {
        Places::new("/users/dana")
    }

    #[test]
    fn a_folder_has_the_view_its_kind_wants_until_it_gets_its_own() {
        let mut files = Files::default();
        let looks = |files: &Files, path| first(&at(path), files, &places()).look;
        assert_eq!(looks(&files, "/users/dana/pictures"), Look::Large);
        assert_eq!(looks(&files, "/users/dana/work"), files.view.default);
        let downloads = first(&at("/users/dana/downloads"), &files, &places());
        assert_eq!((downloads.order.by, downloads.order.down), (Column::Changed, true));
        assert_eq!(downloads.order.groups, Groups::Day);
        let main_disk = first(&at("/"), &files, &places());
        assert_eq!(main_disk.columns, [Column::Name, Column::Kind], "its folders tell what for");
        files.view.same = true;
        assert_eq!(looks(&files, "/users/dana/pictures"), files.view.default);
        assert_eq!(first(&at("/"), &files, &places()).columns, COLUMNS);
        let trash = first(&Where::Trash, &files, &places());
        assert!(trash.columns.contains(&Column::From), "the Trash has columns of its own");
        assert_eq!((trash.order.by, trash.order.folders_first), (Column::Deleted, false));
        let recent = first(&Where::Recent, &files, &places());
        assert_eq!(recent.columns, RECENT_COLUMNS, "so have the recent files");
        assert_eq!(recent.order, Order::LAST_OPENED);
    }

    #[test]
    fn a_view_is_kept_written_and_read() {
        let scratch = Scratch::new();
        let file = PathBuf::from(scratch.path("state/files/views.json"));
        let (files, places) = (Files::default(), places());
        let mut views = Views::of(file.clone());
        let work = at("/users/dana/work");
        let mut view = views.view(&work, &files, &places).looking(Look::Details);
        view.order = Order { groups: Groups::Kind, ..view.order.sorted_by(Column::Made) };
        view.columns = vec![Column::Size, Column::Name, Column::Made];
        views.keep(&work, &view).write().unwrap();
        assert_eq!(views.view(&work, &files, &places), view);
        // Another window's change is not lost.
        let mut other = Views::of(file.clone());
        let large = view.clone().sized(130);
        other.keep(&Where::Computer, &large).write().unwrap();
        views.keep(&work, &view).write().unwrap();
        let read = Views::of(file.clone());
        assert_eq!(read.view(&work, &files, &places), view);
        assert_eq!(read.view(&Where::Computer, &files, &places), large);
        views.forget().write().unwrap();
        assert_eq!(Views::of(file).view(&work, &files, &places), first(&work, &files, &places));
    }

    #[test]
    fn what_another_program_does_to_the_views_is_heard_and_nothing_older() {
        let scratch = Scratch::new();
        let file = PathBuf::from(scratch.path("views.json"));
        let (files, places) = (Files::default(), places());
        let mut views = Views::of(file.clone());
        let work = at("/users/dana/work");
        let view = views.view(&work, &files, &places).looking(Look::Tiles);
        let mut followed = start(file.clone(), Arc::clone(&views.written));
        let empty = next(&mut followed);
        // What was read before the view was kept does not take it away,
        // neither while it is on its way nor once it is written.
        let write = views.keep(&work, &view);
        assert!(!views.hear(empty.clone()));
        write.write().unwrap();
        assert!(!views.hear(empty));
        assert!(!views.are_none());
        let written = next(&mut followed);
        assert!(!views.hear(written), "it is what is held");
        // Settings forgets them.
        Views::of(file).forget().write().unwrap();
        while !views.hear(next(&mut followed)) {}
        assert!(views.are_none());
        assert_eq!(views.view(&work, &files, &places), first(&work, &files, &places));
    }

    #[test]
    fn words_of_another_version_leave_the_first_views_in_their_place() {
        let scratch = Scratch::new();
        scratch.write(
            "views.json",
            r#"{"folders": [{"path": "/a", "look": "carousel", "by": "mood", "groups": "color",
                "columns": ["name", "mood", "size", "size"], "points": 9000}]}"#,
        );
        let (files, places) = (Files::default(), places());
        let views = Views::of(scratch.path("views.json").into());
        let (view, first) =
            (views.view(&at("/a"), &files, &places), first(&at("/a"), &files, &places));
        assert_eq!((view.look, view.order), (first.look, first.order));
        assert_eq!(view.columns, [Column::Name, Column::Size]);
        assert!(POINTS.contains(&view.icon_points()));
        scratch.write("views.json", "no JSON");
        let views = Views::of(scratch.path("views.json").into());
        assert_eq!(views.view(&at("/a"), &files, &places), first);
    }

    #[test]
    fn only_the_last_folders_are_kept() {
        let mut folders = Folders::default();
        let view = first(&at("/"), &Files::default(), &places());
        for number in 0..FOLDERS_MOST + 5 {
            folders.keep(Kept::of(&format!("/{number}"), &view));
        }
        assert_eq!(folders.folders.len(), FOLDERS_MOST);
        assert_eq!(folders.folders[0].path, "/5");
        // Paths may be long, and the file is read whole at each start.
        for number in 0..FOLDERS_MOST {
            folders.keep(Kept::of(&format!("/{number}/{}", "x".repeat(4_000)), &view));
        }
        assert!(serde_json::to_string(&folders).unwrap().len() <= BYTES_MOST);
        assert!(folders.folders.len() > 50);
    }

    #[test]
    fn sizes_between_go_from_view_to_view() {
        let view = first(&at("/"), &Files::default(), &places()).looking(Look::Medium);
        assert_eq!(view.icon_points(), 48);
        let larger = view.clone().sized(100);
        assert_eq!((larger.look, larger.points), (Look::Large, Some(100)));
        let exact = view.clone().sized(96);
        assert_eq!((exact.look, exact.points), (Look::Large, None));
        assert_eq!(view.clone().sized(5_000).look, Look::ExtraLarge);
        assert_eq!(view.sized(0).icon_points(), 16);
    }
}
