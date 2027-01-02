// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chooser's dialog, a component built from DukUI's own widgets: a
//! sidebar tree of folders, the folder's files in a virtual table, the
//! path, a name field and the buttons. It ends by handing its answer to
//! the runtime (`Cx::chooser_done`).

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::listing::{self, Entry, MOST_ENTRIES, Target};
use crate::collate::SortKey;
use crate::command::{Attributes, Commands, Keyed, KeyedMake, SetsValue};
use crate::controls::look::Emphasis;
use crate::dialog::{FrameKind, Press, framed, own_button};
use crate::element::{Act, Element, IntoElement};
use crate::file::service::Service;
use crate::file::{FileKind, FileRef, is_name};
use crate::format::{DateStyle, bytes, date, file_name, sort_key};
use crate::layout::{Arrangement, Length, Space, arrange};
use crate::{
    Component, Cx, Selection, SelectionChange, Sorts, Text, TreeChildren, button, choice, table,
    table_column, text, text_field, tree,
};

/// How wide and tall the dialog's parts are, in logical pixels. A narrower
/// window gives them what it has.
const WIDTH: f64 = 640.0;
const SIDEBAR: f64 = 170.0;
const ROWS: f64 = 320.0;

/// The most characters of a name or a path the person types.
const MOST_TYPED: usize = 4096;

/// What a chooser is opened to do.
pub(crate) struct Setup {
    pub(crate) mode: Mode,
    pub(crate) title: Option<Text>,
    pub(crate) kinds: Vec<FileKind>,
    /// The name offered to save under.
    pub(crate) name: String,
    /// The folder shown first.
    pub(crate) folder: PathBuf,
    pub(crate) home: PathBuf,
    /// The folder that the person sees nothing outside of.
    pub(crate) within: PathBuf,
    /// The docd that handed the app files, which knows where one can last.
    pub(crate) service: Option<Arc<Service>>,
}

/// What the chooser asks the person for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Open { many: bool },
    Save,
    Folder,
}

/// A column the files sort by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Column {
    Name,
    Size,
    Modified,
}

/// A folder of the sidebar: which of its first folders it is under, and
/// its path, since one folder shows under several.
type Place = (usize, PathBuf);

/// What the chooser's controls and tasks send.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cmd {
    Listed(u32, Vec<Entry>),
    Ended(u32, bool, Option<Text>),
    Select(SelectionChange<u32>),
    Activate(u32),
    Sort(Sorts<Column>),
    Filter(u32),
    Up,
    UpFromList,
    Hidden,
    GoTo,
    /// The text of the field that shows: a name, a new folder's name or a
    /// path.
    Typed(String),
    SidebarSelect(SelectionChange<Place>),
    Expand(Place),
    /// The folders under one, and whether hidden ones were asked for.
    Subfolders(PathBuf, bool, Vec<PathBuf>),
    /// The home folder's own folders that are there.
    OfHome(Vec<PathBuf>),
    /// Where a typed path leads.
    Found(PathBuf, Option<OsString>),
    NewFolder,
    FolderMade(Result<PathBuf, Text>),
    Accept,
    Checked(PathBuf, Target),
    Replace,
    Ready(Result<Vec<FileRef>, Text>),
    Cancel,
    /// A listing's task ended; what it found came before.
    Done,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Listed(..) => "dukui-chooser.listed",
            Cmd::Ended(..) => "dukui-chooser.ended",
            Cmd::Select(_) => "dukui-chooser.select",
            Cmd::Activate(_) => "dukui-chooser.activate",
            Cmd::Sort(_) => "dukui-chooser.sort",
            Cmd::Filter(_) => "dukui-chooser.filter",
            Cmd::Up => "dukui-chooser.up",
            Cmd::UpFromList => "dukui-chooser.up-from-list",
            Cmd::Hidden => "dukui-chooser.hidden",
            Cmd::GoTo => "dukui-chooser.go-to",
            Cmd::Typed(_) => "dukui-chooser.typed",
            Cmd::SidebarSelect(_) => "dukui-chooser.sidebar-select",
            Cmd::Expand(_) => "dukui-chooser.expand",
            Cmd::Subfolders(..) => "dukui-chooser.subfolders",
            Cmd::OfHome(_) => "dukui-chooser.of-home",
            Cmd::Found(..) => "dukui-chooser.found",
            Cmd::NewFolder => "dukui-chooser.new-folder",
            Cmd::FolderMade(_) => "dukui-chooser.folder-made",
            Cmd::Accept => "dukui-chooser.accept",
            Cmd::Checked(..) => "dukui-chooser.checked",
            Cmd::Replace => "dukui-chooser.replace",
            Cmd::Ready(_) => "dukui-chooser.ready",
            Cmd::Cancel => "dukui-chooser.cancel",
            Cmd::Done => "dukui-chooser.done",
        }
    }

    // Internal, so that no palette, menu or client offers them.
    fn attributes(&self) -> Attributes {
        let attributes = Attributes::new().internal();
        match self {
            Cmd::Up => attributes.shortcuts(&["Alt+Up"]),
            Cmd::UpFromList => attributes.shortcuts(&["Backspace"]),
            Cmd::Hidden => attributes.shortcuts(&["Ctrl+H"]),
            Cmd::GoTo => attributes.shortcuts(&["Ctrl+L"]),
            _ => attributes,
        }
    }

    fn message(&self) -> Option<Text> {
        let name = match self {
            Cmd::Up | Cmd::UpFromList => "up",
            Cmd::NewFolder => "new-folder",
            Cmd::Replace => "replace",
            _ => return None,
        };
        Some(message(name))
    }

    fn keyed() -> Vec<Keyed<Cmd>> {
        [Cmd::Up, Cmd::Hidden, Cmd::GoTo]
            .into_iter()
            .map(|command| Keyed {
                keys: command.attributes().shortcuts,
                make: KeyedMake::Whole(command),
            })
            .collect()
    }
}

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        match self {
            Cmd::Typed(_) => Cmd::Typed(value),
            other => other,
        }
    }
}

impl SetsValue<u32> for Cmd {
    fn with_value(self, value: u32) -> Cmd {
        match self {
            Cmd::Filter(_) => Cmd::Filter(value),
            other => other,
        }
    }
}

/// The message `dukui-chooser-{name}`.
fn message(name: &str) -> Text {
    Text::message(format!("dukui-chooser-{name}"))
}

/// The messages `dukui-chooser-kind-{name}` of the shared kinds.
const KIND_NAMES: [(FileKind, &str); 13] = [
    (FileKind::Text, "text"),
    (FileKind::Markdown, "markdown"),
    (FileKind::Html, "html"),
    (FileKind::Pdf, "pdf"),
    (FileKind::Csv, "csv"),
    (FileKind::Json, "json"),
    (FileKind::Png, "png"),
    (FileKind::Jpeg, "jpeg"),
    (FileKind::Image, "image"),
    (FileKind::Video, "video"),
    (FileKind::Audio, "audio"),
    (FileKind::Captions, "captions"),
    (FileKind::Folder, "folder"),
];

/// What a chooser calls `kind`.
pub(crate) fn kind_name(kind: FileKind) -> Text {
    match KIND_NAMES.iter().find(|(known, _)| *known == kind) {
        Some((_, name)) => message(&format!("kind-{name}")),
        None => Text::data(kind.id()),
    }
}

/// The field under the list, but for a save's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asking {
    Nothing,
    FolderName,
    Path,
}

/// The chooser's state.
pub(crate) struct Chooser {
    setup: Setup,
    folder: PathBuf,
    /// Every entry read, with its name's place in the person's order. A
    /// row's key is its index here.
    entries: Vec<(Entry, SortKey)>,
    /// The rows shown, in order.
    shown: Vec<u32>,
    version: u64,
    listing: u32,
    loading: bool,
    /// The folder holds more than the chooser lists.
    cut: bool,
    /// Why the folder could not be read.
    failed: Option<Text>,
    /// The rows take the focus once there are some: a list of none takes
    /// none.
    focus_rows: bool,
    selection: Selection<u32>,
    sorts: Sorts<Column>,
    /// 0 for every kind asked for, else one more than the kind's place;
    /// one past the last kind is every file, when opening.
    filter: u32,
    hidden: bool,
    /// The sidebar's first folders, each with a number that stays its own.
    places: Vec<Place>,
    /// A typed file to select once its folder's listing has it.
    wanted: Option<OsString>,
    /// The folders under each the sidebar has opened; none while read.
    below: HashMap<PathBuf, Option<Vec<PathBuf>>>,
    sidebar: Selection<Place>,
    name: String,
    asking: Asking,
    typed: String,
    /// Why the last answer or new folder was refused.
    refused: Option<Text>,
    /// The file a save asks to replace.
    replacing: Option<PathBuf>,
}

impl Chooser {
    pub(crate) fn new(setup: Setup) -> Chooser {
        // A kind no file name gives would list nothing, so such a request
        // starts on every file.
        let unknown = setup.kinds.iter().any(|kind| !kind.is_told_by_name());
        let filter = match setup.mode {
            Mode::Open { .. } if unknown => u32::try_from(setup.kinds.len() + 1).unwrap_or(0),
            _ => 0,
        };
        Chooser {
            folder: setup.folder.clone(),
            name: setup.name.clone(),
            // Nothing here reads the disk, which may not answer.
            places: std::iter::once((0, setup.home.clone()))
                .chain((setup.within != setup.home).then(|| (1, setup.within.clone())))
                .collect(),
            wanted: None,
            setup,
            entries: Vec::new(),
            shown: Vec::new(),
            version: 0,
            listing: 0,
            loading: false,
            cut: false,
            failed: None,
            focus_rows: false,
            selection: Selection::default(),
            sorts: Sorts::by(Column::Name),
            filter,
            hidden: false,
            below: HashMap::new(),
            sidebar: Selection::default(),
            asking: Asking::Nothing,
            typed: String::new(),
            refused: None,
            replacing: None,
        }
    }

    /// Reads the folder shown, dropping what an earlier read still sends.
    fn read(&mut self, cx: &mut Cx<Chooser>) {
        self.listing = self.listing.wrapping_add(1);
        self.entries.clear();
        self.shown.clear();
        self.version += 1;
        self.selection = Selection::default();
        self.loading = true;
        self.cut = false;
        self.failed = None;
        let (folder, listing, sender) = (self.folder.clone(), self.listing, cx.sender());
        cx.spawn_blocking_with_progress(
            move |progress| listing::list(&folder, listing, &sender, &progress),
            |()| Cmd::Done,
        )
        .replacing("listing");
    }

    fn go(&mut self, folder: PathBuf, cx: &mut Cx<Chooser>) {
        let shown = folder.starts_with(&self.setup.within);
        self.folder = if shown { folder } else { self.setup.home.clone() };
        self.asking = Asking::Nothing;
        self.typed.clear();
        self.refused = None;
        self.replacing = None;
        self.wanted = None;
        self.focus_rows = true;
        self.read(cx);
    }

    fn up(&mut self, cx: &mut Cx<Chooser>) {
        if let Some(parent) = self.folder.parent() {
            self.go(parent.to_path_buf(), cx);
        }
    }

    fn shows(&self, entry: &Entry) -> bool {
        if !self.hidden && entry.name.starts_with('.') {
            return false;
        }
        if self.setup.mode == Mode::Folder {
            return entry.folder;
        }
        if entry.folder || self.setup.kinds.is_empty() || self.filter == self.every_file() {
            return true;
        }
        let chosen = self.filter.checked_sub(1);
        match chosen.and_then(|at| self.setup.kinds.get(at as usize)) {
            Some(kind) => kind.takes(&entry.name, entry.kind),
            None => self.setup.kinds.iter().any(|kind| kind.takes(&entry.name, entry.kind)),
        }
    }

    /// The filter's value for every file, which only opening offers.
    fn every_file(&self) -> u32 {
        match self.setup.mode {
            Mode::Open { .. } => u32::try_from(self.setup.kinds.len() + 1).unwrap_or(0),
            _ => u32::MAX,
        }
    }

    /// Folders first, then by the sorted columns, then by name.
    fn order(&self, first: u32, second: u32) -> std::cmp::Ordering {
        let (a, a_key) = &self.entries[first as usize];
        let (b, b_key) = &self.entries[second as usize];
        b.folder.cmp(&a.folder).then_with(|| {
            let sorted = self.sorts.iter().fold(std::cmp::Ordering::Equal, |order, sort| {
                order.then_with(|| {
                    let by = match sort.key {
                        Column::Name => a_key.cmp(b_key),
                        Column::Size => a.size.cmp(&b.size),
                        Column::Modified => a.modified.cmp(&b.modified),
                    };
                    if sort.descending { by.reverse() } else { by }
                })
            });
            sorted.then_with(|| a_key.cmp(b_key))
        })
    }

    /// Describes `shown` again after the order or the filter changed.
    fn arrange_rows(&mut self) {
        let count = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let mut shown: Vec<u32> =
            (0..count).filter(|at| self.shows(&self.entries[*at as usize].0)).collect();
        shown.sort_by(|a, b| self.order(*a, *b));
        self.shown = shown;
        self.version += 1;
    }

    /// Adds a batch, merged into the rows already in order.
    fn add(&mut self, batch: Vec<Entry>) {
        let from = self.entries.len();
        for entry in batch.into_iter().take(MOST_ENTRIES.saturating_sub(from)) {
            let key = sort_key(&entry.name);
            self.entries.push((entry, key));
        }
        let mut new: Vec<u32> = (from..self.entries.len())
            .filter(|at| self.shows(&self.entries[*at].0))
            .filter_map(|at| u32::try_from(at).ok())
            .collect();
        if new.is_empty() {
            return;
        }
        new.sort_by(|a, b| self.order(*a, *b));
        let mut merged = Vec::with_capacity(self.shown.len() + new.len());
        let mut old = self.shown.iter().copied().peekable();
        for row in new {
            while let Some(before) = old.next_if(|before| self.order(*before, row).is_le()) {
                merged.push(before);
            }
            merged.push(row);
        }
        merged.extend(old);
        self.shown = merged;
        self.version += 1;
    }

    /// The entries selected, in the order they show.
    fn selected(&self) -> Vec<&Entry> {
        self.shown
            .iter()
            .filter(|row| self.selection.contains(row))
            .map(|row| &self.entries[*row as usize].0)
            .collect()
    }

    /// Hands `paths` to the app once they are looked at.
    fn choose(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Chooser>) {
        let there = self.setup.mode != Mode::Save;
        cx.spawn_blocking(move || listing::chosen(paths, there), Cmd::Ready).replacing("answer");
    }

    /// Says, to the eye and to a screen reader, why nothing was done.
    fn refuse(&mut self, reason: Text, cx: &mut Cx<Chooser>) {
        cx.announce(reason.clone());
        self.refused = Some(reason);
    }

    /// What Open, Save or Choose does.
    fn accept(&mut self, cx: &mut Cx<Chooser>) {
        if self.replacing.is_some() {
            return;
        }
        match self.asking {
            Asking::FolderName => return self.make_folder(cx),
            Asking::Path => return self.go_to_typed(cx),
            Asking::Nothing => {}
        }
        let selected = self.selected();
        let folder = match selected.as_slice() {
            [only] if only.folder => Some(self.folder.join(&only.file)),
            _ => None,
        };
        match self.setup.mode {
            Mode::Folder => {
                let chosen = folder.unwrap_or_else(|| self.folder.clone());
                match self.failed.clone() {
                    Some(reason) => self.refuse(reason, cx),
                    None => self.choose(vec![chosen], cx),
                }
            }
            Mode::Open { .. } => {
                if let Some(folder) = folder {
                    return self.go(folder, cx);
                }
                let paths: Vec<PathBuf> = selected
                    .iter()
                    .filter(|entry| !entry.folder)
                    .map(|entry| self.folder.join(&entry.file))
                    .collect();
                if paths.is_empty() {
                    let reason = self.failed.clone().unwrap_or_else(|| message("choose-first"));
                    self.refuse(reason, cx);
                } else {
                    self.choose(paths, cx);
                }
            }
            Mode::Save => self.save(cx),
        }
    }

    fn save(&mut self, cx: &mut Cx<Chooser>) {
        if !is_name(&self.name) {
            self.refuse(message("bad-name"), cx);
            return;
        }
        self.refused = None;
        let path = self.folder.join(&self.name);
        let service = self.setup.service.clone();
        cx.spawn_blocking(
            move || {
                let mut target = listing::target(&path);
                let is_lost = || service.is_some_and(|service| service.hands_alone(&path));
                if target == Target::Free && is_lost() {
                    target = Target::Refused(message("lost"));
                }
                (path, target)
            },
            |(path, target): (PathBuf, Target)| Cmd::Checked(path, target),
        )
        .replacing("answer");
    }

    fn checked(&mut self, path: PathBuf, target: Target, cx: &mut Cx<Chooser>) {
        // The person went elsewhere or typed on while the disk answered.
        if path != self.folder.join(&self.name) {
            return;
        }
        match target {
            Target::Free => self.choose(vec![path], cx),
            Target::Taken => {
                cx.announce(message("exists").arg("name", self.name.clone()));
                self.replacing = Some(path);
            }
            Target::Folder => {
                self.name.clear();
                self.go(path, cx);
            }
            Target::Refused(reason) => self.refuse(reason, cx),
        }
    }

    fn make_folder(&mut self, cx: &mut Cx<Chooser>) {
        if !is_name(&self.typed) {
            self.refuse(message("bad-name"), cx);
            return;
        }
        let (folder, name) = (self.folder.clone(), self.typed.clone());
        cx.spawn_blocking(move || listing::new_folder(&folder, &name), Cmd::FolderMade)
            .replacing("answer");
    }

    fn go_to_typed(&mut self, cx: &mut Cx<Chooser>) {
        let typed = Path::new(&self.typed);
        let path = match typed.strip_prefix("~") {
            Ok(below) => self.setup.home.join(below),
            Err(_) => self.folder.join(typed),
        };
        cx.spawn_blocking(move || listing::look(&path), |(folder, file)| Cmd::Found(folder, file))
            .replacing("look");
    }

    /// Shows the folder a typed path led to, with the file it named.
    fn found(&mut self, folder: PathBuf, file: Option<OsString>, cx: &mut Cx<Chooser>) {
        self.go(folder, cx);
        if let Some(file) = &file {
            let name = file.to_string_lossy();
            self.hidden |= name.starts_with('.');
            if self.setup.mode == Mode::Save {
                self.name = name.into_owned();
            }
        }
        self.wanted = file;
    }

    /// Reads the folders under `path` for the sidebar.
    fn read_below(&self, path: PathBuf, cx: &mut Cx<Chooser>) {
        let hidden = self.hidden;
        cx.spawn_blocking(
            move || {
                let found = listing::subfolders(&path, hidden);
                (path, found)
            },
            move |(path, found): (PathBuf, Vec<PathBuf>)| Cmd::Subfolders(path, hidden, found),
        );
    }

    fn kind_name(&self, at: u32) -> Text {
        if at == self.every_file() {
            return message("all-files");
        }
        let kind = at.checked_sub(1).and_then(|at| self.setup.kinds.get(at as usize));
        kind.map_or_else(|| message("all-kinds"), |kind| kind_name(*kind))
    }

    /// The entry of `row`. A list may still ask about a row of the folder
    /// left behind, which has none.
    fn entry(&self, row: u32) -> Option<&Entry> {
        self.entries.get(row as usize).map(|(entry, _)| entry)
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "a table calls it by reference")]
    fn row_name(&self, row: &u32) -> Text {
        Text::data(&file_name(self.entry(*row).map_or("", |entry| &entry.name)))
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "a table calls it by reference")]
    fn name_cell(&self, row: &u32) -> Element<Cmd> {
        text(self.row_name(row)).into_element()
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "a table calls it by reference")]
    fn size_cell(&self, row: &u32) -> Element<Cmd> {
        let size = self.entry(*row).map_or_else(
            || Text::verbatim(""),
            |entry| if entry.folder { message("kind-folder") } else { bytes(entry.size) },
        );
        text(size).into_element()
    }

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "a table calls it by reference")]
    fn date_cell(&self, row: &u32) -> Element<Cmd> {
        let modified = self.entry(*row).and_then(|entry| entry.modified);
        let words = modified.map_or_else(
            || Text::verbatim(""),
            |modified| date(modified.date(), DateStyle::Medium),
        );
        text(words).into_element()
    }

    fn rows(&self) -> &[u32] {
        &self.shown
    }

    fn roots(&self) -> crate::Keys<Place> {
        self.places.iter().cloned().collect()
    }

    fn children_of(&self, (root, path): &Place) -> TreeChildren<Place> {
        match self.below.get(path) {
            Some(Some(folders)) if folders.is_empty() => TreeChildren::None,
            Some(Some(folders)) => {
                TreeChildren::Keys(folders.iter().map(|folder| (*root, folder.clone())).collect())
            }
            _ => TreeChildren::Loading,
        }
    }

    fn place_row(&self, (_, path): &Place) -> Element<Cmd> {
        let words = if *path == self.setup.home {
            message("home")
        } else {
            let name = path.file_name().unwrap_or(path.as_os_str());
            Text::data(&file_name(&name.to_string_lossy()))
        };
        text(words).into_element()
    }

    fn title(&self) -> Text {
        self.setup.title.clone().unwrap_or_else(|| {
            message(match self.setup.mode {
                Mode::Open { many: false } => "open-title",
                Mode::Open { many: true } => "open-many-title",
                Mode::Save => "save-title",
                Mode::Folder => "folder-title",
            })
        })
    }

    /// What stands in place of rows when there are none to show.
    fn no_rows(&self) -> &'static str {
        if self.loading {
            "loading"
        } else if self.entries.is_empty() || self.setup.mode == Mode::Folder {
            "empty"
        } else {
            "no-type"
        }
    }

    fn list(&self) -> Element<Cmd> {
        if let Some(reason) = &self.failed {
            return text(reason.clone())
                .into_element()
                .width(Length::Fill)
                .height(Length::Fixed(ROWS));
        }
        let columns = [
            table_column(message("name"), Chooser::name_cell)
                .width(Length::Share(3))
                .sort_key(Column::Name)
                .required(),
            table_column(message("size"), Chooser::size_cell).sort_key(Column::Size),
            table_column(message("modified"), Chooser::date_cell).sort_key(Column::Modified),
        ];
        let files = table(Chooser::rows, columns)
            .version(self.version)
            .row_name(Chooser::row_name)
            .selection(&self.selection, Cmd::Select)
            .on_activate(Cmd::Activate)
            .sort(self.sorts, Cmd::Sort)
            .empty(text(message(self.no_rows())));
        let files = if self.setup.mode == (Mode::Open { many: true }) {
            files.multiple()
        } else {
            files.single()
        };
        files
            .into_element()
            .offer(Cmd::UpFromList)
            .id("files")
            .accessible_name(message("files"))
            .width(Length::Fill)
            .height(Length::Fixed(ROWS))
    }

    fn sidebar(&self) -> Element<Cmd> {
        tree(Chooser::roots, Chooser::children_of, Chooser::place_row)
            .selection(&self.sidebar, Cmd::SidebarSelect)
            .single()
            .on_expand(Cmd::Expand)
            .into_element()
            .id("places")
            .accessible_name(message("places"))
            .width(Length::Fixed(SIDEBAR))
            .height(Length::Fixed(ROWS))
    }

    fn path_row(&self) -> Element<Cmd> {
        // Under the person's home, the path is written from `~`.
        let written = match self.folder.strip_prefix(&self.setup.home) {
            Ok(below) if below.as_os_str().is_empty() => "~".to_owned(),
            Ok(below) => format!("~/{}", below.to_string_lossy()),
            Err(_) => self.folder.to_string_lossy().into_owned(),
        };
        let path =
            text(Text::data(&file_name(&written))).into_element().width(Length::Fill).key("path");
        let mut row = vec![button(Cmd::Up).into_element().key("up"), path];
        if !self.setup.kinds.is_empty() && self.setup.mode != Mode::Folder {
            let count = u32::try_from(self.setup.kinds.len()).unwrap_or(0);
            let last = if self.every_file() == u32::MAX { count } else { self.every_file() };
            let filter = choice(self.filter, Cmd::Filter)
                .of(0..=last)
                .label(|at: &u32| self.kind_name(*at))
                .combo();
            row.push(filter.into_element().accessible_name(message("kinds")).key("kinds"));
        }
        if self.setup.mode != (Mode::Open { many: false })
            && self.setup.mode != (Mode::Open { many: true })
        {
            row.push(button(Cmd::NewFolder).into_element().key("new-folder"));
        }
        arrange(Arrangement::Row, row).width(Length::Fill)
    }

    /// The fields under the list, each with its label.
    fn fields(&self) -> Vec<Element<Cmd>> {
        let field = |label: Text, value: &str, id: &'static str| {
            let input = text_field(value, Cmd::Typed)
                .on_submit(Cmd::Accept)
                .max_length(MOST_TYPED)
                .into_element()
                .id(id)
                .accessible_name(label.clone())
                .width(Length::Fill);
            arrange(Arrangement::Row, vec![text(label).into_element().key("label"), input])
                .width(Length::Fill)
                .key(id)
        };
        let mut fields = Vec::new();
        match self.asking {
            Asking::FolderName => fields.push(field(message("folder-name"), &self.typed, "asked")),
            Asking::Path => fields.push(field(message("path"), &self.typed, "asked")),
            Asking::Nothing if self.setup.mode == Mode::Save => {
                fields.push(field(message("file-name"), &self.name, "name"));
            }
            Asking::Nothing => {}
        }
        if let Some(reason) = &self.refused {
            fields.push(text(reason.clone()).into_element().key("refused"));
        }
        if self.cut {
            let most = message("cut").arg("count", MOST_ENTRIES as u64);
            fields.push(text(most).caption().into_element().key("cut"));
        }
        fields
    }

    /// The buttons, the default one first, and what Enter does.
    fn buttons(&self) -> (Vec<Element<Cmd>>, Cmd) {
        let cancel = |emphasis| {
            let press = Press::Act(own(Cmd::Cancel));
            own_button(Text::message("dukui-dialog-cancel"), press, emphasis).key("cancel")
        };
        if self.replacing.is_some() {
            // Replacing loses a file, so Enter never does it.
            let replace = button(Cmd::Replace).into_element().key("replace");
            return (vec![cancel(Emphasis::Primary), replace], Cmd::Cancel);
        }
        let name = match (self.asking, self.setup.mode) {
            (Asking::FolderName, _) => "create",
            (Asking::Path, _) => "go",
            (Asking::Nothing, Mode::Open { .. }) => "open",
            (Asking::Nothing, Mode::Save) => "save",
            (Asking::Nothing, Mode::Folder) => "choose",
        };
        let press = Press::Act(own(Cmd::Accept));
        let accept = own_button(message(name), press, Emphasis::Primary).key(name);
        (vec![accept, cancel(Emphasis::Plain)], Cmd::Accept)
    }
}

/// The act that sends `command` to the chooser.
fn own(command: Cmd) -> Act {
    Act::new(std::rc::Rc::new(command), <Cmd as crate::command::Uses<Cmd>>::route())
}

impl Component for Chooser {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let folders = vec![self.sidebar(), self.list()];
        let mut shown = vec![
            text(self.title()).heading().into_element().key("title"),
            self.path_row().key("path"),
            arrange(Arrangement::Row, folders).width(Length::Fill).key("folders"),
        ];
        if let Some(path) = &self.replacing {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let question = message("exists").arg("name", Text::data(&file_name(&name)));
            shown.push(text(question).into_element().key("exists"));
        } else {
            shown.extend(self.fields());
        }
        let (buttons, enter) = self.buttons();
        let row = shown.len();
        let buttons = arrange(Arrangement::ButtonRow, buttons).width(Length::Fill);
        shown.push(buttons.key("buttons"));
        let content =
            arrange(Arrangement::Col, shown).spacing(Space::Related).width(Length::Fixed(WIDTH));
        let kind = FrameKind {
            name: Some(self.title()),
            task: false,
            enter: Some(Press::Act(own(enter))),
            width: None,
            default: Some(vec![0, row, 0]),
            to_edges: false,
        };
        framed(kind, content)
    }

    fn start(&self, cx: &mut Cx<Chooser>) {
        cx.sender().send(Cmd::GoTo);
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Chooser>) {
        match command {
            Cmd::Listed(listing, batch) if listing == self.listing => {
                let from = self.entries.len();
                self.add(batch);
                let wanted = self.wanted.as_ref().and_then(|wanted| {
                    let mut added = self.entries.iter().skip(from);
                    added.position(|(entry, _)| entry.file == *wanted)
                });
                if let Some(row) = wanted.and_then(|at| u32::try_from(from + at).ok()) {
                    self.selection.select(row);
                    self.wanted = None;
                }
                if !self.shown.is_empty() && std::mem::take(&mut self.focus_rows) {
                    cx.focus("files");
                }
            }
            Cmd::Ended(listing, cut, failed) if listing == self.listing => {
                self.loading = false;
                self.cut = cut;
                if let Some(reason) = &failed {
                    cx.announce(reason.clone());
                }
                self.failed = failed;
            }
            Cmd::Listed(..) | Cmd::Ended(..) => {}
            Cmd::Select(change) => {
                self.selection.apply(change);
                self.refused = None;
                if self.setup.mode == Mode::Save
                    && let [only] = self.selected().as_slice()
                    && !only.folder
                {
                    self.name = only.name.clone();
                    self.replacing = None;
                }
            }
            Cmd::Activate(row) => {
                let Some((entry, _)) = self.entries.get(row as usize) else { return };
                let path = self.folder.join(&entry.file);
                if entry.folder {
                    self.go(path, cx);
                } else if self.setup.mode == Mode::Save {
                    self.name = entry.name.clone();
                    self.accept(cx);
                } else if self.selection.contains(&row) {
                    self.accept(cx);
                } else {
                    self.choose(vec![path], cx);
                }
            }
            Cmd::Sort(sorts) => {
                self.sorts = sorts;
                self.arrange_rows();
            }
            Cmd::Filter(filter) => {
                self.filter = filter;
                self.selection = Selection::default();
                self.arrange_rows();
            }
            Cmd::Up | Cmd::UpFromList => self.up(cx),
            Cmd::Hidden => {
                self.hidden = !self.hidden;
                self.below.clear();
                self.arrange_rows();
            }
            // Sent once by `start`, which takes `&self` and so cannot read
            // the folder itself, and by Ctrl+L after that.
            Cmd::GoTo if self.listing == 0 => {
                self.read(cx);
                let home = self.setup.home.clone();
                cx.spawn_blocking(move || listing::of_home(&home), Cmd::OfHome);
                if self.setup.mode == Mode::Save {
                    cx.focus("name");
                } else {
                    self.focus_rows = true;
                }
            }
            Cmd::GoTo => {
                self.asking = Asking::Path;
                self.typed = self.folder.to_string_lossy().into_owned();
                self.replacing = None;
                cx.focus("asked");
            }
            Cmd::Done => {}
            Cmd::Typed(typed) => match self.asking {
                Asking::Nothing if self.setup.mode == Mode::Save => {
                    self.name = typed;
                    self.refused = None;
                }
                Asking::Nothing => {}
                Asking::FolderName | Asking::Path => self.typed = typed,
            },
            Cmd::SidebarSelect(change) => {
                self.sidebar.apply(change);
                if let Some((_, path)) = self.sidebar.only()
                    && *path != self.folder
                {
                    let path = path.clone();
                    self.go(path, cx);
                    self.focus_rows = false;
                }
            }
            Cmd::Expand((_, path)) => {
                if !self.below.contains_key(&path) {
                    self.below.insert(path.clone(), None);
                    self.read_below(path, cx);
                }
            }
            // Ctrl+H was pressed while the folder was read.
            Cmd::Subfolders(path, hidden, _) if hidden != self.hidden => self.read_below(path, cx),
            Cmd::Subfolders(path, _, found) => {
                self.below.insert(path, Some(found));
            }
            Cmd::OfHome(found) => {
                let numbered = found.into_iter().enumerate().map(|(at, path)| (at + 2, path));
                self.places.splice(1..1, numbered);
            }
            Cmd::Found(folder, file) => self.found(folder, file, cx),
            Cmd::NewFolder => {
                self.asking = Asking::FolderName;
                self.typed.clear();
                self.refused = None;
                self.replacing = None;
                cx.focus("asked");
            }
            Cmd::FolderMade(Ok(path)) => {
                if let Some(parent) = path.parent()
                    && self.below.contains_key(parent)
                {
                    self.read_below(parent.to_path_buf(), cx);
                }
                self.go(path, cx);
            }
            Cmd::FolderMade(Err(reason)) => self.refuse(reason, cx),
            Cmd::Accept => self.accept(cx),
            Cmd::Checked(path, target) => self.checked(path, target, cx),
            Cmd::Replace => {
                if let Some(path) = self.replacing.take() {
                    self.choose(vec![path], cx);
                }
            }
            Cmd::Ready(Ok(files)) => cx.chooser_done(files, Some(self.folder.clone())),
            Cmd::Ready(Err(reason)) => self.refuse(reason, cx),
            // Escape and Cancel step back from a question first.
            Cmd::Cancel => {
                if self.replacing.take().is_none() {
                    if self.asking == Asking::Nothing {
                        cx.chooser_done(Vec::new(), None);
                    } else {
                        self.asking = Asking::Nothing;
                        self.refused = None;
                        cx.cancel("look");
                        cx.focus("files");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::testing::TestApp;

    #[test]
    fn a_new_chooser_asks_the_disk_for_no_place() {
        let app = TestApp::new(App::new("org.example.editor"));
        let home = app.test_folder();
        home.folder("Documents");
        let home = home.path().to_path_buf();
        let chooser = Chooser::new(Setup {
            mode: Mode::Open { many: false },
            title: None,
            kinds: Vec::new(),
            name: String::new(),
            folder: home.clone(),
            home: home.clone(),
            within: PathBuf::from("/"),
            service: None,
        });
        assert_eq!(chooser.places, [(0, home), (1, PathBuf::from("/"))]);
    }
}
