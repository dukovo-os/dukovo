// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What files.json(5) holds: how Atlas and the desktop show files, how long
//! the Trash keeps them, what is in the index they are found with, and
//! which drives are for everyone.
//!
//! Two files hold it, as desktop.json(5) is held: the system's, [`SYSTEM`],
//! for everyone, and the person's own, [`PERSONAL`] in their home folder,
//! which is laid over it key by key. Atlas, the Settings program, docd,
//! findd and volumed read it here, so that all of them take it for the
//! same.
//!
//! Which view a folder has of its own is no setting but the state of a
//! window, and is not in it.
//!
//! [`KEYS`] is the one table of the keys. A key more is a field with its
//! default, and a line there.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

use crate::Reading;
use crate::laid::{self, Laid, Lay, Whose, put};

mod value;

/// The system's file, for everyone.
pub const SYSTEM: &str = "/system/settings/files.json";

/// The person's own file, in their home folder.
pub const PERSONAL: &str = ".config/files.json";

/// How many entries each list of folders in the files has at the most.
pub const PLACES_MOST: usize = 256;

/// How many days the Trash keeps a file at the most.
pub const DAYS_MOST: u32 = 3_650;

/// How many drives are for everyone at the most.
const DRIVES_MOST: usize = 256;

/// How many bytes a path has at the most, which is the kernel's limit.
const PATH_MOST: usize = 4_096;

/// How many bytes the person's own name for a favorite or a search has at
/// the most.
const NAME_MOST: usize = 255;

/// How many bytes there are at the most in what a kept search looks for.
const WORDS_MOST: usize = 4_096;

/// What a new window opens on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OpenAt {
    /// The home folder.
    #[default]
    Home,
    /// The list of drives.
    Computer,
    /// The folder that was opened last.
    Last,
    /// The folder with this path.
    Folder(String),
}

/// Where a folder opens that another program shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewIn {
    /// In a tab of the window that is open.
    #[default]
    Tab,
    /// In a window of its own.
    Window,
}

impl NewIn {
    /// The words of `new_in`.
    pub const WORDS: [(&str, NewIn); 2] = [("tab", NewIn::Tab), ("window", NewIn::Window)];
}

/// How a folder's files are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Look {
    /// Icons of 256 points.
    ExtraLarge,
    /// Icons of 96 points.
    Large,
    /// Icons of 48 points.
    Medium,
    /// Icons of 16 points with the name beside them.
    Small,
    /// Names that fill down, then across.
    List,
    /// A row for each, with columns.
    #[default]
    Details,
    /// Icons with the kind and the size beside them.
    Tiles,
    /// A wide row for each, with what is known of it.
    Content,
    /// A column for each folder on the way.
    Columns,
}

impl Look {
    /// The words of `view.default`, in the order of the menu.
    pub const WORDS: [(&str, Look); 9] = [
        ("extra-large-icons", Look::ExtraLarge),
        ("large-icons", Look::Large),
        ("medium-icons", Look::Medium),
        ("small-icons", Look::Small),
        ("list", Look::List),
        ("details", Look::Details),
        ("tiles", Look::Tiles),
        ("content", Look::Content),
        ("columns", Look::Columns),
    ];
}

/// Whether something is done always, never, or where it makes sense.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// Where it makes sense: boxes to tick with a touch screen, the sizes
    /// of folders, small pictures and the branches of folders on the drives
    /// of this computer.
    #[default]
    Fitting,
    /// Always.
    Always,
    /// Never.
    Never,
}

impl When {
    /// The words of `check_boxes`.
    pub const CHECK_BOXES: [(&str, When); 3] =
        [("auto", When::Fitting), ("always", When::Always), ("never", When::Never)];
    /// The words of `pictures`.
    pub const PICTURES: [(&str, When); 3] = When::FOLDER_SIZES;
    /// The words of `branches`.
    pub const BRANCHES: [(&str, When); 3] = When::FOLDER_SIZES;
    /// The words of `folder_sizes`.
    pub const FOLDER_SIZES: [(&str, When); 3] =
        [("here", When::Fitting), ("always", When::Always), ("never", When::Never)];
}

/// How the views are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The view of a folder that has none of its own.
    pub default: Look,
    /// Whether every folder has that one, whatever it had of its own.
    pub same: bool,
}

/// A folder or a file the person keeps at hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Favorite {
    /// Its path.
    pub path: String,
    /// The person's own name for it, if they gave it one.
    pub name: Option<String>,
}

/// What the sidebar of a window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sidebar {
    /// Whether a new folder in the home folder joins it by itself.
    pub join: bool,
    /// The favorites, in their order.
    pub favorites: Vec<Favorite>,
    /// The paths of the home folder's folders in the person's order. Those
    /// that are not named come after them, by name.
    pub order: Vec<String>,
    /// The paths of what it leaves out.
    pub hidden: Vec<String>,
}

/// What the Trash does by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trash {
    /// After how many days a file goes for good; none for never.
    pub days: Option<u32>,
}

/// What is in the index that files are found with, as findd(8) keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    /// Whether there is an index. Without one, folders are looked through
    /// at each question.
    pub files: bool,
    /// Whether what is inside files is in it, and not their names alone.
    pub inside: bool,
    /// Whether files are read for it while a battery runs down.
    pub battery: bool,
    /// The folders beside the home that are in it.
    pub add: Vec<String>,
    /// The folders that are left out.
    pub skip: Vec<String>,
    /// Whether the folders that programs fill in a person's projects are in
    /// it too: what they hold is made again from the rest.
    pub built: bool,
    /// Whether Atlas remembers what the person looked for.
    pub remember: bool,
    /// The searches that the person keeps, in their order.
    pub kept: Vec<Kept>,
}

/// A search that the person keeps in the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// Its name, by which it is known.
    pub name: String,
    /// What is looked for, as it can be typed.
    pub looks_for: String,
    /// The path of the folder it looks in; none for the whole computer.
    pub folder: Option<String>,
    /// Whether it looks at names alone, and not inside files.
    pub names_alone: bool,
    /// Whether it looks at hidden files, too.
    pub hidden: bool,
}

impl Default for Search {
    fn default() -> Search {
        Search {
            files: true,
            inside: true,
            battery: true,
            add: Vec::new(),
            skip: Vec::new(),
            built: false,
            remember: false,
            kept: Vec::new(),
        }
    }
}

/// What the desktop does when something is plugged in or put in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Plugged {
    /// It says so in a notification, which offers what can be done.
    #[default]
    Notice,
    /// It opens it in Atlas.
    Open,
    /// It has Atlas bring in the photos on it.
    Photos,
    /// Nothing.
    Nothing,
}

impl Plugged {
    /// The words of `drives.stick` and `drives.disc`, in the order in which
    /// they are offered.
    pub const DRIVE: [(&str, Plugged); 3] =
        [("notice", Plugged::Notice), ("open", Plugged::Open), ("nothing", Plugged::Nothing)];
    /// The words of `drives.phone`.
    pub const PHONE: [(&str, Plugged); 4] = [
        ("notice", Plugged::Notice),
        ("open", Plugged::Open),
        ("photos", Plugged::Photos),
        ("nothing", Plugged::Nothing),
    ];
}

/// What is done with drives and phones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drives {
    /// `drives.stick`: what comes of a stick, a card or a disk that is
    /// plugged in.
    pub stick: Plugged,
    /// `drives.phone`: what comes of a phone, a camera or a music player.
    pub phone: Plugged,
    /// `drives.disc`: what comes of a disc that is put in.
    pub disc: Plugged,
    /// The numbers of the drives that everyone here may use, as volumed(8)
    /// names them. It counts in the system's file alone.
    pub everyone: BTreeSet<String>,
}

/// The settings of files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    /// `open_at`.
    pub open_at: OpenAt,
    /// `new_in`.
    pub new_in: NewIn,
    /// `tab_row`: whether the row of tabs shows with one tab, too.
    pub tab_row: bool,
    /// `view`.
    pub view: View,
    /// `folders_first`: whether folders stand before files.
    pub folders_first: bool,
    /// `hidden`: whether hidden files are shown.
    pub hidden: bool,
    /// `endings`: whether a name is shown with its ending.
    pub endings: bool,
    /// `check_boxes`: whether each file has a box to tick.
    pub check_boxes: When,
    /// `folder_sizes`: whether what folders hold is counted.
    pub folder_sizes: When,
    /// `pictures`: whether files show a small picture of what is in them.
    pub pictures: When,
    /// `branches`: whether a folder that Git keeps the history of shows its
    /// branch.
    pub branches: When,
    /// `units`: whether a kilobyte is 1,024 bytes, and not 1,000.
    pub in_1024s: bool,
    /// `ask_trash`: whether a question comes before a move to the Trash.
    pub ask_trash: bool,
    /// `sidebar`.
    pub sidebar: Sidebar,
    /// `trash`.
    pub trash: Trash,
    /// `search`.
    pub search: Search,
    /// `drives`.
    pub drives: Drives,
    /// The keys that the person's file does not change, such as
    /// `trash.days`.
    pub fixed: BTreeSet<String>,
}

impl Default for Files {
    fn default() -> Files {
        Files {
            open_at: OpenAt::Home,
            new_in: NewIn::Tab,
            tab_row: false,
            view: View::default(),
            folders_first: true,
            hidden: false,
            endings: true,
            check_boxes: When::Fitting,
            folder_sizes: When::Fitting,
            pictures: When::Fitting,
            branches: When::Fitting,
            in_1024s: false,
            ask_trash: false,
            sidebar: Sidebar {
                join: true,
                favorites: Vec::new(),
                order: Vec::new(),
                hidden: Vec::new(),
            },
            trash: Trash { days: Some(30) },
            search: Search::default(),
            drives: Drives::default(),
            fixed: BTreeSet::new(),
        }
    }
}

/// Every key but `fixed`.
const KEYS: &[(&str, Lay<Files>)] = &[
    ("open_at", |set, file, key, value| put(&mut set.open_at, file.open_at(key, value))),
    ("new_in", |set, file, key, value| {
        put(&mut set.new_in, file.word(key, value, &NewIn::WORDS));
    }),
    ("tab_row", |set, file, key, value| put(&mut set.tab_row, file.flag(key, value))),
    ("view.default", |set, file, key, value| {
        put(&mut set.view.default, file.word(key, value, &Look::WORDS));
    }),
    ("view.same", |set, file, key, value| put(&mut set.view.same, file.flag(key, value))),
    ("folders_first", |set, file, key, value| {
        put(&mut set.folders_first, file.flag(key, value));
    }),
    ("hidden", |set, file, key, value| put(&mut set.hidden, file.flag(key, value))),
    ("endings", |set, file, key, value| put(&mut set.endings, file.flag(key, value))),
    ("check_boxes", |set, file, key, value| {
        put(&mut set.check_boxes, file.word(key, value, &When::CHECK_BOXES));
    }),
    ("folder_sizes", |set, file, key, value| {
        put(&mut set.folder_sizes, file.word(key, value, &When::FOLDER_SIZES));
    }),
    ("pictures", |set, file, key, value| {
        put(&mut set.pictures, file.word(key, value, &When::PICTURES));
    }),
    ("branches", |set, file, key, value| {
        put(&mut set.branches, file.word(key, value, &When::BRANCHES));
    }),
    ("units", |set, file, key, value| put(&mut set.in_1024s, file.units(key, value))),
    ("ask_trash", |set, file, key, value| put(&mut set.ask_trash, file.flag(key, value))),
    ("sidebar.join", |set, file, key, value| put(&mut set.sidebar.join, file.flag(key, value))),
    ("sidebar.favorites", |set, file, key, value| {
        put(&mut set.sidebar.favorites, file.favorites(key, value));
    }),
    ("sidebar.order", |set, file, key, value| {
        put(&mut set.sidebar.order, file.paths(key, value));
    }),
    ("sidebar.hidden", |set, file, key, value| {
        put(&mut set.sidebar.hidden, file.paths(key, value));
    }),
    ("trash.days", |set, file, key, value| put(&mut set.trash.days, file.days(key, value))),
    ("search.files", |set, file, key, value| put(&mut set.search.files, file.flag(key, value))),
    ("search.inside", |set, file, key, value| put(&mut set.search.inside, file.flag(key, value))),
    ("search.battery", |set, file, key, value| {
        put(&mut set.search.battery, file.flag(key, value));
    }),
    ("search.add", |set, file, key, value| put(&mut set.search.add, file.paths(key, value))),
    ("search.skip", |set, file, key, value| put(&mut set.search.skip, file.paths(key, value))),
    ("search.built", |set, file, key, value| put(&mut set.search.built, file.flag(key, value))),
    ("search.remember", |set, file, key, value| {
        put(&mut set.search.remember, file.flag(key, value));
    }),
    ("search.kept", |set, file, key, value| put(&mut set.search.kept, file.kept(key, value))),
    ("drives.stick", |set, file, key, value| {
        put(&mut set.drives.stick, file.word(key, value, &Plugged::DRIVE));
    }),
    ("drives.phone", |set, file, key, value| {
        put(&mut set.drives.phone, file.word(key, value, &Plugged::PHONE));
    }),
    ("drives.disc", |set, file, key, value| {
        put(&mut set.drives.disc, file.word(key, value, &Plugged::DRIVE));
    }),
    ("drives.everyone", |set, file, key, value| {
        put(&mut set.drives.everyone, file.drives(key, value));
    }),
];

/// Whether `path` can be the whole path of a file.
fn is_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= PATH_MOST && !path.contains('\0')
}

/// Whether `drive` can be a drive's number: letters, digits and dashes, as
/// every filesystem's is.
fn is_drive(drive: &str) -> bool {
    let is_one = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    !drive.is_empty() && drive.len() <= 64 && drive.bytes().all(is_one)
}

impl Reading<'_> {
    /// `value`, which is to be a place a window opens on.
    fn open_at(&mut self, key: &str, value: &Value) -> Option<OpenAt> {
        match value.as_str() {
            Some("home") => Some(OpenAt::Home),
            Some("computer") => Some(OpenAt::Computer),
            Some("last") => Some(OpenAt::Last),
            Some(path) if is_path(path) => Some(OpenAt::Folder(path.to_owned())),
            _ => {
                self.complain(
                    key,
                    format_args!(
                        "is {value}, not \"home\", \"computer\", \"last\" or a folder's whole \
                         path"
                    ),
                );
                None
            }
        }
    }

    /// `value`, which is to be how many bytes a kilobyte has.
    fn units(&mut self, key: &str, value: &Value) -> Option<bool> {
        let in_1024s = match value.as_u64() {
            Some(1_000) => Some(false),
            Some(1_024) => Some(true),
            _ => None,
        };
        if in_1024s.is_none() {
            self.complain(key, format_args!("is {value}, not 1000 or 1024"));
        }
        in_1024s
    }

    /// `value`, which is to be a number of days, or never.
    fn days(&mut self, key: &str, value: &Value) -> Option<Option<u32>> {
        if value.as_str() == Some("never") {
            return Some(None);
        }
        let days = value.as_u64().and_then(|days| u32::try_from(days).ok());
        let days = days.filter(|days| (1..=DAYS_MOST).contains(days));
        if days.is_none() {
            self.complain(
                key,
                format_args!("is {value}, not \"never\" or a whole number from 1 to {DAYS_MOST}"),
            );
        }
        days.map(Some)
    }

    /// The entries of `value`, a list of `what`, that `read` takes, each
    /// once and at most `most` of them.
    fn list<T: PartialEq>(
        &mut self,
        key: &str,
        value: &Value,
        (what, most): (&str, usize),
        read: impl Fn(&Value) -> Option<T>,
    ) -> Option<Vec<T>> {
        let Some(list) = value.as_array() else {
            self.complain(key, format_args!("is {value}, not a list of {what}"));
            return None;
        };
        let mut entries = Vec::new();
        for entry in list {
            let Some(entry) = read(entry) else {
                self.complain(key, format_args!("has {entry}, which is none of {what}"));
                continue;
            };
            if entries.contains(&entry) {
                continue;
            }
            if entries.len() == most {
                self.complain(key, format_args!("has more than {most} {what}"));
                break;
            }
            entries.push(entry);
        }
        Some(entries)
    }

    /// `value`, which is to be a list of paths.
    fn paths(&mut self, key: &str, value: &Value) -> Option<Vec<String>> {
        self.list(key, value, ("whole paths", PLACES_MOST), |entry| {
            entry.as_str().filter(|path| is_path(path)).map(str::to_owned)
        })
    }

    /// `value`, which is to be a list of favorites.
    fn favorites(&mut self, key: &str, value: &Value) -> Option<Vec<Favorite>> {
        self.list(key, value, ("whole paths or objects with a \"path\"", PLACES_MOST), favorite)
    }

    /// `value`, which is to be a list of searches, each with a name of its
    /// own.
    fn kept(&mut self, key: &str, value: &Value) -> Option<Vec<Kept>> {
        let what = ("searches with a \"name\" and what it \"looks_for\"", PLACES_MOST);
        let mut searches = self.list(key, value, what, kept)?;
        let mut names = BTreeSet::new();
        searches.retain(|one| names.insert(one.name.clone()));
        Some(searches)
    }

    /// `value`, which is to be a list of drives' numbers.
    fn drives(&mut self, key: &str, value: &Value) -> Option<BTreeSet<String>> {
        let drives = self.list(key, value, ("drives' numbers", DRIVES_MOST), |entry| {
            entry.as_str().filter(|drive| is_drive(drive)).map(str::to_owned)
        });
        Some(drives?.into_iter().collect())
    }
}

/// The favorite that `entry` of the list holds: a path, or an object with
/// a `path` and the person's `name` for it.
fn favorite(entry: &Value) -> Option<Favorite> {
    let whole = |path: &str| is_path(path).then(|| path.to_owned());
    match entry {
        Value::String(path) => Some(Favorite { path: whole(path)?, name: None }),
        Value::Object(entry) => {
            let path = whole(entry.get("path")?.as_str()?)?;
            let name = match entry.get("name") {
                Some(name) => Some(name.as_str().filter(|name| is_name(name))?.to_owned()),
                None => None,
            };
            Some(Favorite { path, name })
        }
        _ => None,
    }
}

/// The search that `entry` of the list holds.
fn kept(entry: &Value) -> Option<Kept> {
    let entry = entry.as_object()?;
    let text = |key| entry.get(key).and_then(Value::as_str);
    let is = |key| entry.get(key).map_or(Some(false), Value::as_bool);
    let folder = match text("in") {
        Some(path) => Some(is_path(path).then(|| path.to_owned())?),
        None if entry.contains_key("in") => return None,
        None => None,
    };
    Some(Kept {
        name: text("name").filter(|name| is_name(name))?.to_owned(),
        looks_for: text("looks_for").filter(|words| words.len() <= WORDS_MOST)?.to_owned(),
        folder,
        names_alone: is("names_alone")?,
        hidden: is("hidden")?,
    })
}

impl Kept {
    /// The search as an entry of `search.kept`.
    #[must_use]
    pub fn entry(&self) -> Value {
        let mut entry = Map::new();
        entry.insert("name".into(), self.name.clone().into());
        entry.insert("looks_for".into(), self.looks_for.clone().into());
        if let Some(folder) = &self.folder {
            entry.insert("in".into(), folder.clone().into());
        }
        for (key, is) in [("names_alone", self.names_alone), ("hidden", self.hidden)] {
            if is {
                entry.insert(key.into(), true.into());
            }
        }
        entry.into()
    }
}

/// Whether `name` can be the person's name for a favorite or a search.
#[must_use]
pub fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= NAME_MOST && !name.chars().any(char::is_control)
}

impl Favorite {
    /// The favorite as an entry of `sidebar.favorites`.
    #[must_use]
    pub fn entry(&self) -> Value {
        match &self.name {
            None => self.path.clone().into(),
            Some(name) => {
                let mut entry = Map::new();
                entry.insert("path".into(), self.path.clone().into());
                entry.insert("name".into(), name.clone().into());
                entry.into()
            }
        }
    }
}

impl Laid for Files {
    const SYSTEM: &'static str = SYSTEM;
    const KEYS: &'static [(&'static str, Lay<Files>)] = KEYS;
    const FOR_EVERYONE: &'static [&'static str] = &["drives.everyone"];
    const KNOWN_BY: &'static str = "Atlas";
    const EXAMPLE: &'static str = "trash.days";

    fn fixed(&mut self) -> &mut BTreeSet<String> {
        &mut self.fixed
    }
}

impl Files {
    /// Lays the settings of `text`, the JSON of the file `file`, over
    /// these: `whose` says if it is the system's file or the person's.
    /// Returns what is wrong in the text, a line for each thing; a key
    /// that is wrong stays as it was, and so does one that is fixed.
    pub fn lay(&mut self, file: &str, text: &str, whose: Whose) -> Vec<String> {
        laid::lay(self, file, text, whose)
    }

    /// Whether the system's file fixes the key `key`, such as `trash.days`:
    /// the person's file does not change it, so a program offers no change
    /// of it.
    #[must_use]
    pub fn is_fixed(&self, key: &str) -> bool {
        self.fixed.contains(key)
    }

    /// The settings of the system's file `system` with the person's
    /// `personal` laid over them, and what is wrong in the two. A file
    /// that is not there is not wrong.
    #[must_use]
    pub fn read(system: &Path, personal: Option<&Path>) -> (Files, Vec<String>) {
        laid::read_both(system, personal)
    }
}

#[cfg(test)]
mod known;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The settings of the system's file with `system` and the person's
    /// with `person`, and what is wrong in them.
    fn laid(system: &Value, person: &Value) -> (Files, Vec<String>) {
        let mut files = Files::default();
        let mut wrong = files.lay("system", &system.to_string(), Whose::System);
        wrong.extend(files.lay("person", &person.to_string(), Whose::Person));
        (files, wrong)
    }

    #[test]
    fn with_no_key_the_settings_are_as_built() {
        assert_eq!(laid(&json!({}), &json!({})), (Files::default(), vec![]));
    }

    #[test]
    fn every_key_is_read() {
        let person = json!({
            "open_at": "/home/dana/work",
            "new_in": "window",
            "tab_row": true,
            "view": {"default": "tiles", "same": true},
            "folders_first": false,
            "hidden": true,
            "endings": false,
            "check_boxes": "always",
            "folder_sizes": "never",
            "pictures": "always",
            "branches": "never",
            "units": 1024,
            "ask_trash": true,
            "sidebar": {
                "join": false,
                "favorites": ["/volumes/a", {"path": "/shared/b", "name": "Ours"}],
                "order": ["/home/dana/music"],
                "hidden": ["/home/dana/videos"],
            },
            "trash": {"days": 7},
            "search": {
                "files": false,
                "inside": false,
                "battery": false,
                "add": ["/shared/b"],
                "skip": ["/home/dana/old"],
                "built": true,
                "remember": true,
                "kept": [
                    {"name": "Big videos", "looks_for": "kind:video size:>1gb"},
                    {"name": "Tax", "looks_for": "tax", "in": "/home/dana", "names_alone": true},
                ],
            },
            "drives": {"stick": "open", "phone": "photos", "disc": "nothing"},
        });
        let (files, wrong) = laid(&json!({"drives": {"everyone": ["1A2B-3C4D"]}}), &person);
        let favorite = |path: &str, name: Option<&str>| Favorite {
            path: path.to_owned(),
            name: name.map(str::to_owned),
        };
        let read = Files {
            open_at: OpenAt::Folder("/home/dana/work".to_owned()),
            new_in: NewIn::Window,
            tab_row: true,
            view: View { default: Look::Tiles, same: true },
            folders_first: false,
            hidden: true,
            endings: false,
            check_boxes: When::Always,
            folder_sizes: When::Never,
            pictures: When::Always,
            branches: When::Never,
            in_1024s: true,
            ask_trash: true,
            sidebar: Sidebar {
                join: false,
                favorites: vec![favorite("/volumes/a", None), favorite("/shared/b", Some("Ours"))],
                order: vec!["/home/dana/music".to_owned()],
                hidden: vec!["/home/dana/videos".to_owned()],
            },
            trash: Trash { days: Some(7) },
            search: Search {
                files: false,
                inside: false,
                battery: false,
                add: vec!["/shared/b".to_owned()],
                skip: vec!["/home/dana/old".to_owned()],
                built: true,
                remember: true,
                kept: vec![
                    Kept {
                        name: "Big videos".to_owned(),
                        looks_for: "kind:video size:>1gb".to_owned(),
                        folder: None,
                        names_alone: false,
                        hidden: false,
                    },
                    Kept {
                        name: "Tax".to_owned(),
                        looks_for: "tax".to_owned(),
                        folder: Some("/home/dana".to_owned()),
                        names_alone: true,
                        hidden: false,
                    },
                ],
            },
            drives: Drives {
                stick: Plugged::Open,
                phone: Plugged::Photos,
                disc: Plugged::Nothing,
                everyone: BTreeSet::from(["1A2B-3C4D".to_owned()]),
            },
            fixed: BTreeSet::new(),
        };
        assert_eq!((files, wrong), (read, vec![]));
    }

    #[test]
    fn a_favorite_is_written_as_it_is_read() {
        for entry in [json!("/a"), json!({"path": "/b", "name": "B"})] {
            assert_eq!(favorite(&entry).map(|read| read.entry()), Some(entry));
        }
    }

    #[test]
    fn a_kept_search_is_written_as_it_is_read_and_its_name_is_its_own() {
        let whole = json!({"name": "Old", "looks_for": "-new", "in": "/a", "hidden": true});
        assert_eq!(kept(&whole).map(|read| read.entry()), Some(whole.clone()));
        let other = json!({"name": "Old", "looks_for": "old"});
        let person = json!({"search": {"kept": [whole, other, {"name": "None"}]}});
        let (files, wrong) = laid(&json!({}), &person);
        assert_eq!(
            files.search.kept.iter().map(|one| &*one.looks_for).collect::<Vec<_>>(),
            ["-new"]
        );
        assert_eq!(wrong.len(), 1, "{wrong:?}");
    }

    #[test]
    fn the_trash_can_keep_what_is_in_it_forever() {
        let (files, wrong) = laid(&json!({}), &json!({"trash": {"days": "never"}}));
        assert_eq!((files.trash.days, wrong), (None, vec![]));
    }

    #[test]
    fn a_mistake_costs_its_own_key_alone_and_is_said() {
        let person = json!({
            "open_at": "work",
            "units": 1000.5,
            "trash": {"days": 0},
            "sidebar": {"favorites": ["here", {"name": "Ours"}, {"path": "/a", "name": 5}, "/b"]},
            "hidden": true,
        });
        let (files, wrong) = laid(&json!({}), &person);
        let left = vec![Favorite { path: "/b".to_owned(), name: None }];
        assert_eq!((files.hidden, &files.sidebar.favorites), (true, &left));
        let as_built = Files::default();
        assert_eq!((files.open_at, files.trash), (as_built.open_at, as_built.trash));
        assert_eq!(wrong.len(), 6, "{wrong:?}");
        assert!(wrong.iter().any(|line| line.contains("is \"work\", not \"home\"")), "{wrong:?}");
    }

    #[test]
    fn a_person_cannot_make_a_drive_everyones() {
        let person = json!({"drives": {"everyone": ["1A2B-3C4D"]}});
        let (files, wrong) = laid(&json!({}), &person);
        assert!(files.drives.everyone.is_empty());
        let said = "person: `drives.everyone` counts in /system/settings/files.json alone";
        assert_eq!(wrong, [said]);
    }

    #[test]
    fn what_the_system_fixes_stays() {
        let system = json!({"trash": {"days": 90}, "fixed": ["trash.days"]});
        let (files, wrong) = laid(&system, &json!({"trash": {"days": 1}}));
        assert_eq!((files.trash.days, files.is_fixed("trash.days")), (Some(90), true));
        assert_eq!(wrong.len(), 1, "{wrong:?}");
    }

    #[test]
    fn a_list_ends_at_its_most_and_holds_each_entry_once() {
        let many: Vec<String> = (0..=PLACES_MOST).map(|at| format!("/{at}")).collect();
        let person = json!({"sidebar": {"hidden": many, "order": ["/a", "/b", "/a"]}});
        let (files, wrong) = laid(&json!({}), &person);
        assert_eq!(files.sidebar.hidden.len(), PLACES_MOST);
        assert_eq!(files.sidebar.order, ["/a", "/b"]);
        assert_eq!(wrong, ["person: `sidebar.hidden` has more than 256 whole paths"]);
    }
}
