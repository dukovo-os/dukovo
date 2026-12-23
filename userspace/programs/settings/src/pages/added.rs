// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Added by you: the person's own programs, a file each (launchers(5)),
//! which the desktop reads and writes too. One row is open at a time, and
//! what is typed in it is written once it is a launcher, a name and a
//! command that is there, and has rested for a moment or the field was
//! left: a command half typed is often a program too. Until then the row
//! says which is missing.
//!
//! When a program added here does not start, "Try it" says why.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::layout::{Path as Line, Point};
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;
use launchers::own::Own;
use launchers::run::Command;
use serde_json::{Value, json};
use settings_file::desktop::PINS_MOST;

use super::{Group, Page};
use crate::change::Edit;
use crate::key::Key::{self, Desktop};
use crate::look::Ground;
use crate::rows::{Row, note, own};
use crate::store::{Store, StoreCommand};

/// The most startup apps, as the desktop starts them.
pub(super) const STARTUP_MOST: usize = 32;

/// How long what is typed stays as it is before it is written.
const REST: Duration = Duration::from_millis(600);

/// How long a removed program can be put back.
const UNDO: Duration = Duration::from_secs(10);

/// How wide the list is at the most, and the column of the form's labels.
const LIST: f64 = 680.0;
const LABEL: f64 = 100.0;
/// How far the form stands in from the row's start.
const INDENT: f64 = 28.0;

/// The most characters taken of a field.
const TYPED_MOST: usize = 4096;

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
        own("own-programs", [], List::new).words(t!("own-programs-words")),
    ]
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
        }
    }

    /// The command that the line is, or what is wrong with it.
    fn command(&self, home: &Path) -> Result<Command, Text> {
        let words = match nukesh::words(&self.line) {
            Ok(words) => words,
            Err(nukesh::NotWords::Open(quote)) => {
                return Err(t!("own-open-quote", quote = quote.to_string()));
            }
            Err(nukesh::NotWords::Shell) => return Err(t!("own-shell")),
        };
        let Some(program) = words.first() else { return Err(t!("own-no-command")) };
        let folder =
            if self.folder.is_empty() { home.to_owned() } else { PathBuf::from(&self.folder) };
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(t!("own-no-folder"));
        }
        if !is_there(program, &folder) {
            return Err(t!("own-not-there", program = Text::data(program)));
        }
        let command = Command { folder: self.folder.clone(), words };
        command.check().map_err(Text::data)?;
        Ok(command)
    }
}

/// What was removed, which can be put back until `until`.
#[derive(Clone, Debug)]
struct Gone {
    own: Own,
    /// Whether it was pinned to the taskbar and in the Super menu, and
    /// started at a sign-in.
    pinned: [bool; 2],
    starts: bool,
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
        _ => t!("icon-server"),
    }
}

/// The picture of a launcher with the icon `icon`: of the set, or the
/// terminal's for a picture's path.
fn picture<C>(icon: &str) -> Element<C> {
    let name = if icon.is_empty() || icon.starts_with('/') { ICONS[0] } else { icon };
    decorative(name).width(Length::Fixed(22.0)).height(Length::Fixed(22.0))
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

    /// Why the open row is not a launcher yet, or is not written as typed.
    fn missing(&self, draft: &Draft) -> Option<Text> {
        if draft.name.trim().is_empty() {
            return Some(t!("own-no-name"));
        }
        draft.command(self.store.get().home()).err()
    }

    /// The launcher that the open row is, if it is one.
    fn made(&self, draft: &Draft) -> Option<Own> {
        if draft.name.trim().is_empty() {
            return None;
        }
        let store = self.store.get();
        let command = draft.command(store.home()).ok()?;
        let saved = draft
            .file
            .as_ref()
            .and_then(|file| store.own().iter().find(|own| own.file == *file).cloned());
        let file = saved.as_ref().map_or_else(
            || {
                // The file is named by what the person called it.
                let called = Command { folder: String::new(), words: vec![draft.name.clone()] };
                Own::of(called, false, store.own()).file
            },
            |own| own.file.clone(),
        );
        let own = Own {
            file,
            name: draft.name.clone(),
            command,
            icon: draft.icon.clone(),
            terminal: draft.terminal,
            ..saved.unwrap_or_default()
        };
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
        let most = if key == LISTS[2] { STARTUP_MOST } else { PINS_MOST };
        cx.send(&self.store, in_list(key, id, there, most));
    }

    /// Takes the open program out, with its pins and its startup mark.
    fn remove(&mut self, cx: &mut Cx<List>) {
        let file = self.open.take().and_then(|draft| draft.file);
        let Some(own) = file.and_then(|file| self.saved(&file)) else { return };
        let [taskbar, menu, starts] = LISTS.map(|key| self.listed(key, &own.id()));
        for key in LISTS {
            if self.listed(key, &own.id()) {
                self.list(key, own.id(), false, cx);
            }
        }
        cx.send(&self.store, StoreCommand::RemoveOwn(own.file.clone()));
        let until = cx.now().plus(system::accessibility().timeout(UNDO));
        cx.announce(t!("own-removed", name = Text::data(&own.name)));
        self.gone = Some(Gone { own, pinned: [taskbar, menu], starts, until });
    }

    fn undo(&mut self, cx: &mut Cx<List>) {
        let Some(gone) = self.gone.take() else { return };
        let id = gone.own.id();
        cx.send(&self.store, StoreCommand::WriteOwn(Box::new(gone.own)));
        let were = [gone.pinned[0], gone.pinned[1], gone.starts];
        for (key, was) in LISTS.into_iter().zip(were) {
            if was {
                self.list(key, id.clone(), true, cx);
            }
        }
    }

    /// Starts the open row's command as the desktop would.
    fn try_it(&mut self, cx: &mut Cx<List>) {
        let Some(draft) = self.open.clone() else { return };
        let home = self.store.get().home().to_owned();
        let Ok(command) = draft.command(&home) else { return };
        let folder = if command.folder.is_empty() { home } else { PathBuf::from(&command.folder) };
        let terminal = draft.terminal;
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
                process.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                let mut child = process.spawn().map_err(|why| why.to_string())?;
                // Waited for, so that no ended process stays behind.
                std::thread::spawn(move || child.wait());
                Ok(())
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
            text(name.clone()).single_line().width(Length::Fixed(240.0)),
            text(Text::data(&draft.line))
                .style(TextStyle::mono())
                .single_line()
                .width(Length::Fill),
        ]
        .spacing(12.0)
        .align(Align::Center)
        .width(Length::Fill)
        .min_height(30.0);
        let turn = ListCommand::Turn(file.unwrap_or_default().to_owned());
        let pressed = button(turn).content(inside);
        let pressed = if open { pressed.primary() } else { pressed };
        pressed.accessible_name(name).width(Length::Fill)
    }

    fn form(&self, draft: &Draft) -> Element<ListCommand> {
        let error = self.missing(draft);
        // A program with no picture of the set's shows the first.
        let chosen = if draft.icon.is_empty() { ICONS[0] } else { &draft.icon }.to_owned();
        let set = chosen.clone();
        let icons = dukui::choice(chosen, ListCommand::Icon)
            .of(ICONS.map(str::to_owned))
            .label(|icon: &String| icon_name(icon))
            .drawn(|icon| {
                let inside = col![picture(icon)]
                    .padding(Space::Tight)
                    .align(Align::Center)
                    .width(Length::Fixed(44.0));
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
        let name = text_field(&draft.name, ListCommand::Name)
            .on_focus_change(ListCommand::Focus)
            .on_submit(ListCommand::Typed);
        let command = text_field(&draft.line, ListCommand::Line)
            .on_focus_change(ListCommand::Focus)
            .on_submit(ListCommand::Typed);
        let folder = row![
            text_field(&draft.folder, ListCommand::Folder)
                .on_focus_change(ListCommand::Focus)
                .on_submit(ListCommand::Typed)
                .placeholder(t!("own-home"))
                .width(Length::Fill),
            button(ListCommand::Choose),
        ]
        .spacing(8.0);
        let tried = self
            .tried
            .as_ref()
            .map(|why| text(t!("own-not-started", why = Text::data(why))).caption().into_element());
        let form = col![
            field(Some(t!("own-name")), name.into_element()),
            field(Some(t!("own-command")), command.into_element()),
            error.map(|why| field(None, text(why).caption().into_element())),
            field(Some(t!("own-folder")), folder.into_element()),
            field(Some(t!("own-icon")), icons),
            field(None, ticks.into_element()),
            field(
                Some(t!("own-also-on")),
                toggle(self.listed(LISTS[0], &id), ListCommand::Taskbar).into_element(),
            ),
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
        let open =
            |file: Option<&str>| self.open.as_ref().filter(|draft| draft.file.as_deref() == file);
        let mut rows = Vec::new();
        for its in &own {
            let file = Some(its.file.as_str());
            let draft = open(file).cloned().unwrap_or_else(|| Draft::of(its));
            let form = open(file).map(|draft| self.form(draft));
            let header = self.header(file, &draft);
            rows.push(col![header, form].spacing(0.0).width(Length::Fill).key(its.file.clone()));
        }
        // A row that has no file yet stands last.
        if let Some(draft) = open(None) {
            let new =
                col![self.header(None, draft), self.form(draft)].spacing(0.0).width(Length::Fill);
            rows.push(new.key(String::new()));
        }
        let rows = (!rows.is_empty()).then(|| {
            let rows = dukui::col(rows).spacing(1.0).width(Length::Fill);
            Ground::Edge.under(rows).width(Length::Fill).max_width(LIST)
        });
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
            ListCommand::Remove if !saved => unsaved(),
            ListCommand::Try => match draft.and_then(|draft| self.missing(draft)) {
                Some(why) => CommandState::unavailable(why),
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
            ListCommand::Add => {
                self.keep(cx);
                self.tried = None;
                self.open = Some(Draft::default());
            }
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
                let request = FileRequest::open().title(t!("own-picture-title"));
                cx.choose_file(request, ListCommand::Picture);
            }
            ListCommand::Picture(Some(file)) => match FileRef::at("/").path_of(&file) {
                Some(path) => {
                    let icon = format!("/{path}");
                    self.change(|draft| draft.icon = icon, cx);
                }
                None => {
                    cx.show_note(t!("folder-unnamed"));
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
            ListCommand::Try => self.try_it(cx),
            ListCommand::Tried(done) => self.tried = done.err(),
            ListCommand::Remove => self.remove(cx),
            ListCommand::Undo => self.undo(cx),
            ListCommand::Late => {
                if self.gone.as_ref().is_some_and(|gone| gone.until <= cx.now()) {
                    self.gone = None;
                }
            }
            ListCommand::Look => {
                let show = self.store.get().show().map(str::to_owned);
                if let Some(own) = show.and_then(|file| self.saved(&file)) {
                    self.open = Some(Draft::of(&own));
                    cx.send(&self.store, StoreCommand::ShowOwn(None));
                }
            }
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
