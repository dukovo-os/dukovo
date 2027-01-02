// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Added by you: the person's own programs, a file each (launchers(5)),
//! which the desktop reads and writes too. One row is open at a time, and
//! what is typed in it is written once it is a launcher, a name and a
//! command that is there, and has rested for a moment or the field was
//! left: a command half typed is often a program too. Until then the row
//! says which is missing. `settings added-by-you new` opens the page with
//! an empty row, or the row of a launcher whose file a person named `new`.
//!
//! When a program added here does not start, "Try it" says why.
//!
//! Under them stand those that the person's apps added, while there are any.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use dukui::Attributes;
use dukui::icon::decorative_or;
use dukui::image;
use dukui::layout::{Path as Line, Point};
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;
use launchers::own::{NAME_MAX, NEW, Own};
use launchers::run::Command;
use serde_json::{Value, json};
use settings_file::desktop::{Item, PINS_MOST};

mod by_apps;

use by_apps::ByApps;

use super::desktop::{ITEMS, icon_back, icon_of, put_icon};
use super::{Group, Page};
use crate::ai::Ai;
use crate::change::Edit;
use crate::key::Key::{self, Desktop};
use crate::look::Ground;
use crate::rows::{Row, heading, note, own};
use crate::store::{Store, StoreCommand};

/// The most startup apps, as the desktop starts them.
pub(super) const STARTUP_MOST: usize = 32;

/// How long what is typed stays as it is before it is written.
const REST: Duration = Duration::from_millis(600);

/// How long a removed program can be put back.
const UNDO: Duration = Duration::from_secs(10);

/// How wide the list is at the most, the column of the form's labels, and
/// the fields beside it.
const LIST: f64 = 680.0;
const LABEL: f64 = 100.0;
const FIELD: f64 = 330.0;
/// How far the form stands in from the row's start.
const INDENT: f64 = 28.0;

/// The most characters taken of a field.
const TYPED_MOST: usize = 4096;

/// What the row that was opened empty is told apart by while it is open,
/// whatever its file is called once it has one: a new key would make its
/// fields anew, and the keyboard would leave the one that is typed in. No
/// file's name has a slash.
const NEW_ROW: &str = "/new";

/// The field of the name in the open row, where the keyboard goes.
const NAME_FIELD: &str = "own-name";

/// The terminal's program, for "Try it".
const TERMINAL: &str = "/system/commands/terminal";

/// The icons of the system's set that are offered, each with its name.
const ICONS: [&str; 5] =
    ["utilities-terminal", "backup", "folder-pictures", "drive-harddisk", "network-server"];

pub(super) const PAGE: Page = Page {
    id: "added-by-you",
    group: Group::Apps,
    title: || t!("own-programs"),
    words: || t!("own-programs-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        note(t!("own-programs-note")),
        own("own-programs", [], List::new)
            .words(t!("own-programs"))
            .words(t!("own-programs-words"))
            .ai(Ai::Never),
        heading(t!("added-by-apps")).only_with(has_added),
        note(t!("added-by-apps-note")).only_with(has_added),
        own("added-by-apps", [], ByApps::new)
            .words(t!("added-by-apps"))
            .words(t!("added-by-apps-words"))
            .ai(Ai::Never)
            .only_with(has_added),
    ]
}

/// Whether an app of the person's added another to the menus.
fn has_added(store: &Store) -> bool {
    !store.added().is_empty()
}

/// `words` as a line that splits into them again.
fn line_of(words: &[String]) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_./=:,+@%".contains(c);
    let quoted = |word: &String| {
        if !word.is_empty() && word.chars().all(plain) {
            word.clone()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        }
    };
    words.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// Whether the file at `path` is a program.
fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

/// Whether `program` is there, run in `folder`: a path from it, or a name on
/// the person's `PATH`.
fn is_there(program: &str, folder: &Path) -> bool {
    if program.contains('/') {
        return is_program(&folder.join(program));
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|within| is_program(&within.join(program)))
}

/// What is typed in the open row.
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    /// Its file, once it has one.
    file: Option<String>,
    name: String,
    line: String,
    folder: String,
    icon: String,
    terminal: bool,
    /// Whether the row was opened empty.
    fresh: bool,
}

/// A field of the form under which a mistake stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Command,
    Folder,
    Icon,
}

impl Draft {
    fn of(own: &Own) -> Draft {
        Draft {
            file: Some(own.file.clone()),
            name: own.name.clone(),
            line: line_of(&own.command.words),
            folder: own.command.folder.clone(),
            icon: own.icon.clone(),
            terminal: own.terminal,
            fresh: false,
        }
    }

    /// The command that the line is, or what is wrong with it and where.
    fn command(&self, home: &Path) -> Result<Command, (Field, Text)> {
        let wrong = |why| (Field::Command, why);
        let words = match nukesh::words(&self.line) {
            Ok(words) => words,
            Err(nukesh::NotWords::Open(quote)) => {
                return Err(wrong(t!("own-open-quote", quote = quote.to_string())));
            }
            Err(nukesh::NotWords::Shell) => return Err(wrong(t!("own-shell"))),
        };
        let Some(program) = words.first() else { return Err(wrong(t!("own-no-command"))) };
        let folder =
            if self.folder.is_empty() { home.to_owned() } else { PathBuf::from(&self.folder) };
        if !folder.is_absolute() || !folder.is_dir() {
            return Err((Field::Folder, t!("own-no-folder")));
        }
        if !is_there(program, &folder) {
            return Err(wrong(t!("own-not-there", program = Text::data(program))));
        }
        let command = Command { folder: self.folder.clone(), words };
        command.check().map_err(|why| wrong(Text::data(why)))?;
        Ok(command)
    }
}

/// What was removed, which can be put back until `until`.
#[derive(Clone, Debug)]
struct Gone {
    own: Own,
    /// Where it stood in each of [`LISTS`], if it was there.
    places: [Option<usize>; 3],
    /// Its icon on the desktop with its place in the list, if it had one.
    icon: Option<(usize, Item)>,
    until: DateTime,
}

/// The lists that a launcher is named in.
const LISTS: [Key; 3] =
    [Desktop("taskbar.pinned"), Desktop("super_menu.pinned"), Desktop("session.startup")];

/// The edit that has `id` in the list of `key`, or not, keeping at most
/// `most` there.
pub(super) fn in_list(key: Key, id: String, there: bool, most: usize) -> StoreCommand {
    let edit = Edit::new(move |value: Value| {
        let mut list: Vec<String> = serde_json::from_value(value).unwrap_or_default();
        if !there {
            list.retain(|its| *its != id);
        } else if !list.contains(&id) && list.len() < most {
            list.push(id.clone());
        }
        json!(list)
    });
    StoreCommand::Edit(key, edit)
}

/// The edit that has `id` in the list of `key` again where it stood.
fn back_in_list(key: Key, id: String, at: usize, most: usize) -> StoreCommand {
    let edit = Edit::new(move |value: Value| {
        let mut list: Vec<String> = serde_json::from_value(value).unwrap_or_default();
        if !list.contains(&id) && list.len() < most {
            list.insert(at.min(list.len()), id.clone());
        }
        json!(list)
    });
    StoreCommand::Edit(key, edit)
}

/// What is done with the list.
#[derive(Clone, Debug, PartialEq)]
enum ListCommand {
    /// The row of this file opens, or closes.
    Turn(String),
    /// An empty row opens.
    Add,
    Name(String),
    Line(String),
    Folder(String),
    /// What was typed is to be written: it rested, or Enter was pressed.
    Typed,
    /// A field got the keyboard, or was left.
    Focus(bool),
    /// Asks for a folder, and takes what was chosen.
    Choose,
    Chosen(Option<FileRef>),
    Icon(String),
    /// Asks for a picture, and takes what was chosen.
    More,
    Picture(Option<FileRef>),
    Terminal(bool),
    Starts(bool),
    Taskbar(bool),
    Desktop(bool),
    Try,
    Tried(Result<(), String>),
    Remove,
    Undo,
    /// The time to undo is over.
    Late,
    /// The settings changed.
    Look,
}

impl Commands for ListCommand {
    fn id(&self) -> &'static str {
        match self {
            ListCommand::Turn(_) => "own.turn",
            ListCommand::Add => "own.add",
            ListCommand::Name(_) => "own.name",
            ListCommand::Line(_) => "own.command",
            ListCommand::Folder(_) => "own.folder",
            ListCommand::Typed => "own.typed",
            ListCommand::Focus(_) => "own.focus",
            ListCommand::Choose => "own.choose",
            ListCommand::Chosen(_) => "own.chosen",
            ListCommand::Icon(_) => "own.icon",
            ListCommand::More => "own.more",
            ListCommand::Picture(_) => "own.picture",
            ListCommand::Terminal(_) => "own.terminal",
            ListCommand::Starts(_) => "own.starts",
            ListCommand::Taskbar(_) => "own.taskbar",
            ListCommand::Desktop(_) => "own.desktop",
            ListCommand::Try => "own.try",
            ListCommand::Tried(_) => "own.tried",
            ListCommand::Remove => "own.remove",
            ListCommand::Undo => "own.undo",
            ListCommand::Late => "own.late",
            ListCommand::Look => "own.look",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            ListCommand::Add => t!("own-add"),
            ListCommand::Name(_) => t!("own-name"),
            ListCommand::Line(_) => t!("own-command"),
            ListCommand::Folder(_) => t!("own-folder"),
            ListCommand::Choose => t!("own-choose"),
            ListCommand::Icon(_) => t!("own-icon"),
            ListCommand::More => t!("own-more"),
            ListCommand::Terminal(_) => t!("own-terminal"),
            ListCommand::Starts(_) => t!("own-starts"),
            ListCommand::Taskbar(_) => t!("own-taskbar"),
            ListCommand::Desktop(_) => t!("own-desktop"),
            ListCommand::Try => t!("own-try"),
            ListCommand::Remove => t!("own-remove"),
            ListCommand::Undo => t!("undo"),
            _ => return None,
        })
    }
}

impl SetsValue<bool> for ListCommand {
    fn with_value(self, value: bool) -> ListCommand {
        match self {
            ListCommand::Focus(_) => ListCommand::Focus(value),
            ListCommand::Terminal(_) => ListCommand::Terminal(value),
            ListCommand::Starts(_) => ListCommand::Starts(value),
            ListCommand::Taskbar(_) => ListCommand::Taskbar(value),
            ListCommand::Desktop(_) => ListCommand::Desktop(value),
            other => other,
        }
    }
}

impl SetsValue<String> for ListCommand {
    fn with_value(self, value: String) -> ListCommand {
        let value: String = value.chars().filter(|c| !c.is_control()).take(TYPED_MOST).collect();
        match self {
            ListCommand::Name(_) => ListCommand::Name(value),
            ListCommand::Line(_) => ListCommand::Line(value),
            ListCommand::Folder(_) => ListCommand::Folder(value),
            ListCommand::Icon(_) => ListCommand::Icon(value),
            other => other,
        }
    }
}

/// What the screen reader calls an icon of the set.
fn icon_name(icon: &str) -> Text {
    match icon {
        "utilities-terminal" => t!("icon-terminal"),
        "backup" => t!("icon-backup"),
        "folder-pictures" => t!("icon-pictures"),
        "drive-harddisk" => t!("icon-disk"),
        "network-server" => t!("icon-server"),
        _ => t!("your-picture"),
    }
}

/// The picture of a launcher with the icon `icon`: of the set, or the
/// person's own at a path.
fn picture<C>(icon: &str) -> Element<C> {
    let (side, name) = (Length::Fixed(22.0), if icon.is_empty() { ICONS[0] } else { icon });
    if name.starts_with('/') {
        let drawn = image::decorative(ImageSource::file(&FileRef::at(name)));
        return drawn.fit(dukui::Fit::Contain).width(side).height(side);
    }
    decorative_or(name, ICONS[0]).width(side).height(side)
}

/// The arrow of a row, which points down while it is open.
fn chevron<C: Commands>(open: bool) -> Element<C> {
    canvas(move |painter, cx| {
        let points = if open {
            [(2.0, 4.0), (6.0, 8.0), (10.0, 4.0)]
        } else {
            [(4.0, 2.0), (8.0, 6.0), (4.0, 10.0)]
        };
        let mut arrow = Line::new();
        arrow.move_to(Point::new(points[0].0, points[0].1));
        for (x, y) in &points[1..] {
            arrow.line_to(Point::new(*x, *y));
        }
        painter.stroke(&arrow, cx.color(Token::Text), &StrokeStyle::new(1.6));
    })
    .into_element()
    .width(Length::Fixed(12.0))
    .height(Length::Fixed(12.0))
}

/// A line of the form: `label` and what it labels.
fn field(label: Option<Text>, of: Element<ListCommand>) -> Element<ListCommand> {
    let label = match label {
        Some(label) => text(label).into_element(),
        None => Element::empty(),
    };
    row![label.width(Length::Fixed(LABEL)), of.width(Length::Fill)]
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::Fill)
}

/// The most entries that the list of `key` keeps.
fn most_in(key: Key) -> usize {
    if key == LISTS[2] { STARTUP_MOST } else { PINS_MOST }
}

struct List {
    store: Shared<Store>,
    open: Option<Draft>,
    gone: Option<Gone>,
    /// Until when what was typed last rests.
    rests: Option<DateTime>,
    /// Why "Try it" did not start the program.
    tried: Option<String>,
}

impl List {
    fn new(store: Shared<Store>) -> List {
        List { store, open: None, gone: None, rests: None, tried: None }
    }

    fn saved(&self, file: &str) -> Option<Own> {
        self.store.get().own().iter().find(|own| own.file == file).cloned()
    }

    /// What keeps the open row from being written as it is typed, each
    /// mistake with the field it is under.
    fn mistakes(&self, draft: &Draft) -> Vec<(Field, Text)> {
        let mut mistakes = Vec::new();
        if draft.name.trim().is_empty() {
            mistakes.push((Field::Name, t!("own-no-name")));
        }
        match draft.command(self.store.get().home()) {
            Err(wrong) => mistakes.push(wrong),
            // What the launcher's own check says of the rest: the name and
            // the command are seen to above, so it is of the icon.
            Ok(command) if mistakes.is_empty() => {
                if let Err(why) = self.launcher(draft, command).check() {
                    mistakes.push((Field::Icon, Text::data(&why)));
                }
            }
            Ok(_) => {}
        }
        mistakes
    }

    /// The open row as a launcher that runs `command`.
    fn launcher(&self, draft: &Draft, command: Command) -> Own {
        let store = self.store.get();
        let saved = draft
            .file
            .as_ref()
            .and_then(|file| store.own().iter().find(|own| own.file == *file).cloned());
        let file = saved.as_ref().map(|own| own.file.clone()).or_else(|| draft.file.clone());
        let file = file.unwrap_or_else(|| {
            // The file is named by what the person called it.
            let called = Command { folder: String::new(), words: vec![draft.name.clone()] };
            Own::of(called, false, store.own()).file
        });
        Own {
            file,
            name: draft.name.clone(),
            command,
            icon: draft.icon.clone(),
            terminal: draft.terminal,
            ..saved.unwrap_or_default()
        }
    }

    /// The launcher that the open row is, if it is one.
    fn made(&self, draft: &Draft) -> Option<Own> {
        if draft.name.trim().is_empty() {
            return None;
        }
        let command = draft.command(self.store.get().home()).ok()?;
        let own = self.launcher(draft, command);
        own.check().is_ok().then_some(own)
    }

    /// Writes the open row, if it is a launcher and not as its file has it.
    fn keep(&mut self, cx: &mut Cx<List>) {
        self.rests = None;
        let Some(draft) = self.open.clone() else { return };
        let Some(own) = self.made(&draft) else { return };
        if self.saved(&own.file).as_ref() == Some(&own) {
            return;
        }
        if let Some(open) = &mut self.open {
            open.file = Some(own.file.clone());
        }
        cx.send(&self.store, StoreCommand::WriteOwn(Box::new(own)));
    }

    fn change(&mut self, edit: impl FnOnce(&mut Draft), cx: &mut Cx<List>) {
        self.tried = None;
        if let Some(draft) = &mut self.open {
            edit(draft);
        }
        self.keep(cx);
    }

    /// Takes in what is typed, which is written once it rests.
    fn typed(&mut self, edit: impl FnOnce(&mut Draft), cx: &mut Cx<List>) {
        self.tried = None;
        if let Some(draft) = &mut self.open {
            edit(draft);
        }
        self.rests = Some(cx.now().plus(REST));
    }

    /// Whether the list of `key` has the launcher `id`.
    fn listed(&self, key: Key, id: &str) -> bool {
        let list = self.store.get().value(key);
        list.as_array().is_some_and(|list| list.iter().any(|its| its == id))
    }

    fn list(&self, key: Key, id: String, there: bool, cx: &mut Cx<List>) {
        cx.send(&self.store, in_list(key, id, there, most_in(key)));
    }

    /// Where `id` stands in the list of `key`.
    fn place_in(&self, key: Key, id: &str) -> Option<usize> {
        self.store.get().value(key).as_array()?.iter().position(|its| its == id)
    }

    /// Opens an empty row, or goes to the one that is open and not saved,
    /// with the keyboard in its first field.
    fn add(&mut self, cx: &mut Cx<List>) {
        self.keep(cx);
        self.tried = None;
        if !self.open.as_ref().is_some_and(|open| open.fresh && open.file.is_none()) {
            self.open = Some(Draft { fresh: true, ..Draft::default() });
        }
        cx.focus(NAME_FIELD);
        cx.scroll_into_sight(NAME_FIELD);
    }

    /// Takes the open program out, with its pins, its icon on the desktop and
    /// its startup mark.
    fn remove(&mut self, cx: &mut Cx<List>) {
        let file = self.open.take().and_then(|draft| draft.file);
        let Some(own) = file.and_then(|file| self.saved(&file)) else { return };
        let places = LISTS.map(|key| self.place_in(key, &own.id()));
        for (key, place) in LISTS.into_iter().zip(places) {
            if place.is_some() {
                self.list(key, own.id(), false, cx);
            }
        }
        let icon = icon_of(&self.store.get(), &own.id());
        if icon.is_some() {
            cx.send(&self.store, put_icon(own.id(), false));
        }
        cx.send(&self.store, StoreCommand::RemoveOwn(own.file.clone()));
        let until = cx.now().plus(system::accessibility().timeout(UNDO));
        cx.announce(t!("own-removed", name = Text::data(&own.name)));
        self.gone = Some(Gone { own, places, icon, until });
    }

    fn undo(&mut self, cx: &mut Cx<List>) {
        let Some(gone) = self.gone.take() else { return };
        let id = gone.own.id();
        cx.send(&self.store, StoreCommand::WriteOwn(Box::new(gone.own)));
        for (key, place) in LISTS.into_iter().zip(gone.places) {
            if let Some(at) = place {
                cx.send(&self.store, back_in_list(key, id.clone(), at, most_in(key)));
            }
        }
        if let Some((at, icon)) = gone.icon {
            cx.send(&self.store, icon_back(at, icon));
        }
    }

    /// Opens the row that the store has to show, if it has one.
    fn look(&mut self, cx: &mut Cx<List>) {
        let Some(show) = self.store.get().show().map(str::to_owned) else { return };
        if let Some(own) = self.saved(&show) {
            // A new launcher whose file's name was taken got another: the
            // row stays as it is typed.
            let renamed = self.open.as_ref().is_some_and(|open| {
                open.fresh && open.file.as_ref().is_some_and(|file| self.saved(file).is_none())
            });
            match &mut self.open {
                Some(open) if renamed => open.file = Some(own.file),
                _ => self.open = Some(Draft::of(&own)),
            }
        } else if show == NEW {
            self.add(cx);
        } else {
            return;
        }
        cx.send(&self.store, StoreCommand::Point(None));
    }

    /// Starts the open row's command as the desktop would.
    fn try_it(&mut self, cx: &mut Cx<List>) {
        let Some(draft) = self.open.clone() else { return };
        let home = self.store.get().home().to_owned();
        let Ok(command) = draft.command(&home) else { return };
        let folder = if command.folder.is_empty() { home } else { PathBuf::from(&command.folder) };
        let terminal = draft.terminal;
        let starter = self.store.get().computer().starter.clone();
        cx.spawn_blocking(
            move || {
                let mut words = command.words.into_iter();
                let program = words.next().unwrap_or_default();
                let mut process = if terminal {
                    let mut process = Process::new(TERMINAL);
                    process.arg(program);
                    process
                } else {
                    Process::new(program)
                };
                process.args(words).current_dir(folder);
                starter.begin(process)
            },
            ListCommand::Tried,
        );
    }

    fn header(&self, file: Option<&str>, draft: &Draft) -> Element<ListCommand> {
        let open = self.open.as_ref().is_some_and(|open| open.file.as_deref() == file);
        let name = if draft.name.is_empty() { t!("own-new") } else { Text::data(&draft.name) };
        let inside = row![
            chevron(open),
            picture(&draft.icon),
            text(name.clone()).single_line().width(Length::Fixed(168.0)),
            text(Text::data(&draft.line))
                .style(TextStyle::mono())
                .single_line()
                .width(Length::Fill),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::Fill)
        .min_height(34.0);
        let turn = ListCommand::Turn(file.unwrap_or_default().to_owned());
        let pressed = button(turn).content(inside).flat();
        let pressed = if open { pressed.primary() } else { pressed };
        pressed.expanded(open).accessible_name(name).width(Length::Fill)
    }

    fn form(&self, draft: &Draft) -> Element<ListCommand> {
        let mistakes = self.mistakes(draft);
        let wrong = |at: Field| {
            let its = mistakes.iter().find(|(field_of, _)| *field_of == at);
            its.map(|(_, why)| field(None, text(why.clone()).caption().into_element()))
        };
        // A program with no picture of the set's shows the first.
        let chosen = if draft.icon.is_empty() { ICONS[0] } else { &draft.icon }.to_owned();
        let set = chosen.clone();
        // A picture of the person's own is one more to choose.
        let own = Some(&draft.icon).filter(|icon| icon.starts_with('/'));
        let icons = dukui::choice(chosen, ListCommand::Icon)
            .of(ICONS.map(str::to_owned).into_iter().chain(own.cloned()))
            .label(|icon: &String| icon_name(icon))
            .describe(|_| Text::verbatim(""))
            .drawn(|icon| {
                let inside = col![picture(icon)]
                    .padding(5.0)
                    .align(Align::Center)
                    .width(Length::Fixed(32.0));
                Ground::Picked(*icon == set).under(inside)
            });
        let icons = row![icons, button(ListCommand::More)].spacing(8.0).align(Align::Center);
        let saved = draft.file.as_deref();
        let id = saved.map_or_else(String::new, |file| format!("own/{file}"));
        let ticks = row![
            toggle(draft.terminal, ListCommand::Terminal),
            toggle(self.listed(LISTS[2], &id), ListCommand::Starts),
        ]
        .spacing(18.0);
        let also = row![
            toggle(self.listed(LISTS[0], &id), ListCommand::Taskbar),
            toggle(icon_of(&self.store.get(), &id).is_some(), ListCommand::Desktop),
        ]
        .spacing(18.0);
        let name = text_field(&draft.name, ListCommand::Name)
            .max_length(NAME_MAX)
            .on_focus_change(ListCommand::Focus)
            .on_submit(ListCommand::Typed)
            .id(NAME_FIELD)
            .width(Length::Fixed(FIELD));
        let command = text_field(&draft.line, ListCommand::Line)
            .mono()
            .on_focus_change(ListCommand::Focus)
            .on_submit(ListCommand::Typed)
            .width(Length::Fixed(FIELD));
        let folder = row![
            text_field(&draft.folder, ListCommand::Folder)
                .mono()
                .on_focus_change(ListCommand::Focus)
                .on_submit(ListCommand::Typed)
                .placeholder(t!("own-home"))
                .width(Length::Fixed(FIELD)),
            button(ListCommand::Choose),
        ]
        .spacing(8.0);
        let tried = self
            .tried
            .as_ref()
            .map(|why| text(t!("own-not-started", why = Text::data(why))).caption().into_element());
        let form = col![
            field(Some(t!("own-name")), row![name]),
            wrong(Field::Name),
            field(Some(t!("own-command")), row![command]),
            wrong(Field::Command),
            field(Some(t!("own-folder")), folder.into_element()),
            wrong(Field::Folder),
            field(Some(t!("own-icon")), icons),
            wrong(Field::Icon),
            field(None, ticks.into_element()),
            field(Some(t!("own-also-on")), also.into_element()),
            field(
                None,
                row![button(ListCommand::Try), button(ListCommand::Remove)]
                    .spacing(8.0)
                    .into_element(),
            ),
            tried.map(|why| field(None, why)),
        ]
        .spacing(9.0)
        .padding(14.0)
        .width(Length::Fill);
        row![Element::empty().width(Length::Fixed(INDENT)), form].spacing(0.0).width(Length::Fill)
    }
}

impl Component for List {
    type Command = ListCommand;

    fn view(&self) -> Element<ListCommand> {
        let own: Vec<Own> = self.store.get().own().to_vec();
        let fresh = self.open.as_ref().filter(|draft| draft.fresh);
        let mut rows = Vec::new();
        for its in &own {
            // The row that was opened empty stays last while it is open.
            if fresh.is_some_and(|draft| draft.file.as_ref() == Some(&its.file)) {
                continue;
            }
            let file = Some(its.file.as_str());
            let open = self.open.as_ref().filter(|draft| draft.file.as_deref() == file);
            let draft = open.cloned().unwrap_or_else(|| Draft::of(its));
            let form = open.map(|draft| self.form(draft));
            let header = self.header(file, &draft);
            let row = col![header, form].spacing(0.0).width(Length::Fill);
            rows.push(Ground::Line.under(row).key(its.file.clone()));
        }
        if let Some(draft) = fresh {
            let header = self.header(draft.file.as_deref(), draft);
            let new = col![header, self.form(draft)].spacing(0.0).width(Length::Fill);
            rows.push(Ground::Line.under(new).key(NEW_ROW.to_owned()));
        }
        let rows = if rows.is_empty() {
            text(t!("own-none")).into_element()
        } else {
            // The line under the last row is a part of the list's edge.
            Ground::Edge.under(dukui::col(rows).spacing(0.0)).max_width(LIST)
        };
        let gone = self.gone.as_ref().map(|gone| {
            row![
                text(t!("own-removed", name = Text::data(&gone.own.name))),
                button(ListCommand::Undo),
            ]
            .spacing(12.0)
            .align(Align::Center)
        });
        col![rows, gone, row![button(ListCommand::Add)]].spacing(12.0).width(Length::Fill)
    }

    fn command_state(&self, command: &ListCommand) -> CommandState {
        let draft = self.open.as_ref();
        let saved = draft.is_some_and(|draft| draft.file.is_some());
        let unsaved = || CommandState::unavailable(t!("own-not-yet"));
        let fixed = |key: Key| self.store.get().is_fixed(key);
        let list = |key: Key| {
            if fixed(key) {
                return CommandState::unavailable(t!("fixed")).managed();
            }
            if saved { CommandState::available() } else { unsaved() }
        };
        match command {
            ListCommand::Starts(_) => list(LISTS[2]),
            ListCommand::Taskbar(_) => list(LISTS[0]),
            ListCommand::Desktop(_) => list(ITEMS),
            ListCommand::Remove if !saved => unsaved(),
            ListCommand::Try => match draft.and_then(|draft| self.mistakes(draft).pop()) {
                Some((_, why)) => CommandState::unavailable(why),
                None => CommandState::available(),
            },
            ListCommand::Add if self.store.get().own().len() >= launchers::own::FILES_MAX => {
                CommandState::unavailable(t!("own-full", most = launchers::own::FILES_MAX))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<ListCommand> {
        subscriptions![
            changes(&self.store, ListCommand::Look),
            self.rests.map(|until| subscription::at(until, |_| ListCommand::Typed)),
            self.gone.as_ref().map(|gone| subscription::at(gone.until, |_| ListCommand::Late)),
        ]
    }

    fn start(&self, cx: &mut Cx<List>) {
        cx.run_next(ListCommand::Look);
    }

    fn run(&mut self, command: ListCommand, cx: &mut Cx<List>) {
        match command {
            ListCommand::Turn(file) => {
                self.keep(cx);
                let file = Some(file).filter(|file| !file.is_empty());
                let is_open = self.open.as_ref().is_some_and(|open| open.file == file);
                self.tried = None;
                let draft = file.and_then(|file| self.saved(&file)).map(|own| Draft::of(&own));
                self.open = draft.filter(|_| !is_open);
            }
            ListCommand::Add => self.add(cx),
            ListCommand::Name(name) => self.typed(|draft| draft.name = name, cx),
            ListCommand::Line(line) => self.typed(|draft| draft.line = line, cx),
            ListCommand::Folder(folder) => self.typed(|draft| draft.folder = folder, cx),
            ListCommand::Typed | ListCommand::Focus(false) => self.keep(cx),
            ListCommand::Focus(true) => {}
            ListCommand::Choose => {
                let request = FolderRequest::new().title(t!("own-folder-title"));
                cx.choose_folder(request, ListCommand::Chosen);
            }
            ListCommand::Chosen(Some(folder)) => match FileRef::at("/").path_of(&folder) {
                Some(path) => {
                    let folder = format!("/{path}");
                    self.change(|draft| draft.folder = folder, cx);
                }
                None => {
                    cx.show_note(t!("folder-unnamed"));
                }
            },
            ListCommand::Icon(icon) => self.change(|draft| draft.icon = icon, cx),
            ListCommand::More => {
                let request =
                    FileRequest::open().title(t!("own-picture-title")).kinds([FileKind::Image]);
                cx.choose_file(request, ListCommand::Picture);
            }
            ListCommand::Picture(Some(file)) => match FileRef::at("/").path_of(&file) {
                Some(path) => {
                    let icon = format!("/{path}");
                    self.change(|draft| draft.icon = icon, cx);
                }
                None => {
                    cx.show_note(t!("picture-unnamed"));
                }
            },
            ListCommand::Chosen(None) | ListCommand::Picture(None) => {}
            ListCommand::Terminal(on) => self.change(|draft| draft.terminal = on, cx),
            ListCommand::Starts(on) | ListCommand::Taskbar(on) => {
                let key =
                    if matches!(command, ListCommand::Starts(_)) { LISTS[2] } else { LISTS[0] };
                if let Some(file) = self.open.as_ref().and_then(|draft| draft.file.as_ref()) {
                    self.list(key, format!("own/{file}"), on, cx);
                }
            }
            ListCommand::Desktop(on) => {
                if let Some(file) = self.open.as_ref().and_then(|draft| draft.file.as_ref()) {
                    cx.send(&self.store, put_icon(format!("own/{file}"), on));
                }
            }
            ListCommand::Try => self.try_it(cx),
            ListCommand::Tried(done) => self.tried = done.err(),
            ListCommand::Remove => self.remove(cx),
            ListCommand::Undo => self.undo(cx),
            ListCommand::Late => {
                if self.gone.as_ref().is_some_and(|gone| gone.until <= cx.now()) {
                    self.gone = None;
                }
            }
            ListCommand::Look => self.look(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_shows_as_a_line_that_splits_into_its_words_again() {
        for words in [
            &["./serve.sh", "--port", "8000"][..],
            &["disk", "usage", "/users/alex"],
            &["a b", "it's", "", "$HOME", "x;y"],
        ] {
            let words: Vec<String> = words.iter().map(|&w| w.to_owned()).collect();
            assert_eq!(nukesh::words(&line_of(&words)).as_ref(), Ok(&words), "{words:?}");
        }
    }
}
