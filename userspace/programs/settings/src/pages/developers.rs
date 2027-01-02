// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! For developers: the person's developer key and its copy, the other
//! computers whose apps run here as theirs, the apps that run from their
//! folders (ADR 1244), and whether this computer lets apps do that.
//!
//! All of it is bundle(1)'s to say and to do, which the page runs as the
//! person, and as an administrator for what is everyone's. A password goes
//! to bundle's input and stands on no command line. Nothing here has to be
//! turned on before an app may be tried.

mod said;

use std::path::PathBuf;
use std::sync::Arc;

use dukui::Attributes;
use dukui::clipboard::ClipboardData;
use dukui::dialog::{Dialog, dialog, task_dialog};
use dukui::format::{self, DateStyle};
use dukui::icon::decorative;
use dukui::prelude::*;
use launchers::mark_of;

use super::power::{heading, labeled};
use super::{Group, Page};
use crate::ai::Ai;
use crate::computer::{self, Outcome};
use crate::look::Ground;
use crate::rows::{Row, own};
use crate::start::{Shows, Starter};
use crate::store::Store;
use said::{Developed, Key, Machine, Machines, SDK, Said, Sources, hear, short};

/// How wide the lists are at the most.
const LIST: f64 = 820.0;

/// How large the picture of a row is, and that of the row that warns.
const PICTURE: f64 = 28.0;
const WARNING: f64 = 20.0;

/// The room around what a row has, and between its parts.
const AROUND: f64 = 9.0;
const BESIDE: f64 = 11.0;

/// How wide the box for who may develop here is.
const BOX: f64 = 220.0;

/// How wide the fields of a dialog are.
const FIELD: f64 = 340.0;

/// The name that a copy of the key is offered under.
const COPY_NAME: &str = "developer-key-copy.key";

/// What gets the SDK, which is typed or pasted in a terminal.
fn get_sdk() -> String {
    format!("bundle install {SDK}")
}

pub(super) const PAGE: Page = Page {
    id: "developers",
    group: Group::System,
    title: || t!("developers"),
    words: || t!("developers-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    vec![
        own("developers", [], |store| Developers::of(&store.get()))
            .words(t!("dev-allowed-here"))
            .words(t!("dev-key"))
            .ai(Ai::Never),
    ]
}

/// What the computer said, which is itself alone, and after how many changes
/// it was asked.
#[derive(Clone, Debug)]
struct Heard {
    said: Arc<Said>,
    changes: u64,
}

impl PartialEq for Heard {
    fn eq(&self, other: &Heard) -> bool {
        Arc::ptr_eq(&self.said, &other.said)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum DevelopersCommand {
    Heard(Heard),
    /// The public key goes to the clipboard.
    CopyKey,
    /// The first key is made.
    MakeKey,
    /// Asks where a copy of the key goes, and takes what was chosen.
    SaveCopy,
    CopyChosen(Option<FileRef>),
    /// Asks for the file of another key, and takes what was chosen.
    UseAnother,
    KeyChosen(Option<FileRef>),
    Password(Secret),
    Again(Secret),
    /// The person said yes to what a dialog asks for.
    SaveIt,
    UseIt,
    RemoveIt,
    /// The dialog closes, and nothing is done.
    Close,
    /// Asks whether the computer with this key is removed.
    RemoveMachine(String),
    /// Opens the folder of the app of this ID in Atlas.
    ShowFolder(String),
    /// Atlas started, or why it did not.
    Shown(Result<(), String>),
    /// Asks whether the app of this ID is removed.
    RemoveApp(String),
    /// Whether apps run from folders on this computer.
    Allow(bool),
    /// The command that gets the SDK goes to the clipboard.
    CopySdk,
    /// The change was made, or not.
    Changed(Outcome),
}

impl Commands for DevelopersCommand {
    fn id(&self) -> &'static str {
        match self {
            DevelopersCommand::Heard(_) => "developers.heard",
            DevelopersCommand::CopyKey => "developers.copy-key",
            DevelopersCommand::MakeKey => "developers.make-key",
            DevelopersCommand::SaveCopy => "developers.save-copy",
            DevelopersCommand::CopyChosen(_) => "developers.copy-chosen",
            DevelopersCommand::UseAnother => "developers.use-another",
            DevelopersCommand::KeyChosen(_) => "developers.key-chosen",
            DevelopersCommand::Password(_) => "developers.password",
            DevelopersCommand::Again(_) => "developers.again",
            DevelopersCommand::SaveIt => "developers.save-it",
            DevelopersCommand::UseIt => "developers.use-it",
            DevelopersCommand::RemoveIt => "developers.remove-it",
            DevelopersCommand::Close => "developers.close",
            DevelopersCommand::RemoveMachine(_) => "developers.remove-machine",
            DevelopersCommand::ShowFolder(_) => "developers.show-folder",
            DevelopersCommand::Shown(_) => "developers.shown",
            DevelopersCommand::RemoveApp(_) => "developers.remove-app",
            DevelopersCommand::Allow(_) => "developers.allow",
            DevelopersCommand::CopySdk => "developers.copy-sdk",
            DevelopersCommand::Changed(_) => "developers.changed",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DevelopersCommand::Heard(_)
            | DevelopersCommand::CopyChosen(_)
            | DevelopersCommand::KeyChosen(_)
            | DevelopersCommand::Close
            | DevelopersCommand::Shown(_)
            | DevelopersCommand::Changed(_) => Attributes::new().internal(),
            // What a script could do to a key or an app, bundle(1) does.
            _ => Attributes::new().not_scriptable(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            DevelopersCommand::CopyKey | DevelopersCommand::CopySdk => t!("dev-copy"),
            DevelopersCommand::MakeKey => t!("dev-make-key"),
            DevelopersCommand::SaveCopy => t!("dev-save-copy"),
            DevelopersCommand::UseAnother => t!("dev-use-another"),
            DevelopersCommand::Password(_) => t!("dev-password"),
            DevelopersCommand::Again(_) => t!("dev-again"),
            DevelopersCommand::SaveIt => t!("dev-save-it"),
            DevelopersCommand::UseIt => t!("dev-use-it"),
            DevelopersCommand::RemoveIt => t!("dev-remove-it"),
            DevelopersCommand::ShowFolder(_) => t!("dev-show-folder"),
            DevelopersCommand::RemoveMachine(_) | DevelopersCommand::RemoveApp(_) => {
                t!("dev-remove")
            }
            DevelopersCommand::Allow(_) => t!("dev-allowed-here"),
            _ => return None,
        })
    }
}

impl SetsValue<Secret> for DevelopersCommand {
    fn with_value(self, value: Secret) -> DevelopersCommand {
        match self {
            DevelopersCommand::Password(_) => DevelopersCommand::Password(value),
            DevelopersCommand::Again(_) => DevelopersCommand::Again(value),
            other => other,
        }
    }
}

impl SetsValue<bool> for DevelopersCommand {
    fn with_value(self, value: bool) -> DevelopersCommand {
        match self {
            DevelopersCommand::Allow(_) => DevelopersCommand::Allow(value),
            other => other,
        }
    }
}

/// What the open dialog is about.
#[derive(Clone, Debug)]
enum Asks {
    /// The password of a copy that goes to this file.
    Copy(String),
    /// Whether the key in this file is the person's, and its password. It
    /// takes the place of the one they have if that showed.
    Use {
        file: String,
        replaces: bool,
    },
    Machine(Machine),
    App(Developed),
}

struct Developers {
    sources: Sources,
    /// elevate(8).
    elevate: PathBuf,
    /// The folder of the system's launchers, and who starts one of them.
    launchers: PathBuf,
    starter: Starter,
    /// What the computer said last.
    heard: Option<Arc<Said>>,
    /// How many changes were asked for, of which an answer from before the
    /// last one knows less.
    changes: u64,
    asks: Option<Asks>,
    password: Secret,
    again: Secret,
    /// What is said once the change on its way is made. Nothing else is
    /// changed until then.
    doing: Option<Text>,
    /// Why the last change was not made.
    why: Option<Text>,
}

/// `first` and `then` on a line.
fn and(first: Text, then: Text) -> Text {
    t!("dev-and", first = first, then = then)
}

/// A row of a list: `picture`, `name` over `about`, and what is pressed.
fn line(
    picture: Element<DevelopersCommand>,
    name: Element<DevelopersCommand>,
    about: Text,
    presses: Vec<Element<DevelopersCommand>>,
) -> Element<DevelopersCommand> {
    let words = col![name, text(about).caption()].spacing(1.0).width(Length::Fill);
    row![picture, words, dukui::row(presses).spacing(7.0)]
        .spacing(BESIDE)
        .align(Align::Center)
        .padding(AROUND)
        .width(Length::Fill)
}

/// `rows` in a frame, with a line between them.
fn list(rows: Vec<Element<DevelopersCommand>>) -> Element<DevelopersCommand> {
    let last = rows.len().saturating_sub(1);
    let rows = rows.into_iter().enumerate().map(|(at, row)| {
        let row = if at == last { row } else { Ground::Line.under(row) };
        row.key(at)
    });
    Ground::Edge.under(dukui::col(rows).spacing(0.0).width(Length::Fill)).max_width(LIST)
}

/// `rows` as a list, or `none` where there are none.
fn list_or(rows: Vec<Element<DevelopersCommand>>, none: Text) -> Element<DevelopersCommand> {
    if rows.is_empty() { says(none) } else { list(rows) }
}

/// What stands in the place of something that is not there.
fn says(why: Text) -> Element<DevelopersCommand> {
    text(why).caption().max_width(LIST)
}

fn picture<C>(name: &'static str, size: f64) -> Element<C> {
    decorative(name).width(Length::Fixed(size)).height(Length::Fixed(size))
}

/// The row of an app in the making, with the wrench on its icon.
fn app_line(app: &Developed) -> Element<DevelopersCommand> {
    let icon = match &app.icon {
        Some(icon) => dukui::image::decorative(icon.clone())
            .width(Length::Fixed(PICTURE))
            .height(Length::Fixed(PICTURE)),
        None => picture("application-x-executable", PICTURE),
    };
    let folder = Text::data(&app.folder);
    let mut about = if app.there { folder } else { t!("dev-folder-gone", folder = folder) };
    if let Some(bytes) = app.data.filter(|&bytes| bytes > 0) {
        about = and(about, t!("dev-data", size = format::bytes(bytes)));
    }
    if app.network {
        about = and(about, t!("dev-network"));
    }
    let show = app.there.then(|| {
        button(DevelopersCommand::ShowFolder(app.id.clone()))
            .accessible_name(t!("dev-show-folder-named", name = Text::data(&app.name)))
            .into_element()
    });
    let remove = button(DevelopersCommand::RemoveApp(app.id.clone()))
        .accessible_name(t!("dev-remove-named", name = Text::data(&app.name)));
    let presses = show.into_iter().chain([remove.into_element()]).collect();
    let name = text(Text::data(&app.name)).into_element();
    line(app_icon::developed(icon, PICTURE), name, about, presses)
}

/// The row of another computer.
fn machine_line(machine: &Machine) -> Element<DevelopersCommand> {
    let key = Text::data(&short(&machine.key, 3));
    let added = match machine.added {
        Some(day) => t!("dev-added-on", day = format::date(day, DateStyle::Long)),
        None => t!("dev-added"),
    };
    let about = and(and(key, added), t!("dev-folders-only"));
    let remove = button(DevelopersCommand::RemoveMachine(machine.key.clone()))
        .accessible_name(t!("dev-remove-named", name = Text::data(&machine.name)));
    let name = text(Text::data(&machine.name)).into_element();
    line(picture("computer", PICTURE), name, about, vec![remove.into_element()])
}

/// A section: its `heading`, a note under it, and what it has.
fn section(
    title: Text,
    note: Option<Text>,
    what: Element<DevelopersCommand>,
) -> Element<DevelopersCommand> {
    let note = note.map(|note| text(note).caption().max_width(LIST));
    col![heading(title, false), note, what].spacing(8.0).width(Length::Fill)
}

/// The rows of the person's own key.
fn key_rows(key: &Key) -> Element<DevelopersCommand> {
    let semibold = TextStyle::body().weight(dukui::Weight::Semibold);
    let name = text(Text::data(&short(&key.public, 4))).style(semibold).into_element();
    let since = match key.since {
        Some(day) => t!("dev-key-since", day = format::date(day, DateStyle::Long)),
        None => t!("dev-key-here"),
    };
    let mut presses = vec![
        button(DevelopersCommand::CopyKey).accessible_name(t!("dev-copy-key")).into_element(),
        button(DevelopersCommand::UseAnother).into_element(),
    ];
    let warns = !key.copied;
    if key.copied {
        presses.insert(1, button(DevelopersCommand::SaveCopy).into_element());
    }
    let own = line(picture("application-pgp-keys", PICTURE), name, since, presses);
    let care = warns.then(|| {
        let inside = row![
            picture("dialog-warning", WARNING),
            text(t!("dev-no-copy")).width(Length::Fill),
            button(DevelopersCommand::SaveCopy).primary(),
        ];
        let inside = inside.spacing(BESIDE).align(Align::Center).padding(AROUND);
        Ground::Care.under(inside.width(Length::Fill))
    });
    list(std::iter::once(own).chain(care).collect())
}

impl Developers {
    fn of(store: &Store) -> Developers {
        Developers {
            sources: Sources::of(store.computer(), store.bundled(), store.home()),
            elevate: store.computer().elevate.clone(),
            launchers: store.launchers().to_owned(),
            starter: store.computer().starter.clone(),
            heard: None,
            changes: 0,
            asks: None,
            password: Secret::default(),
            again: Secret::default(),
            doing: None,
            why: None,
        }
    }

    fn listen(&self, cx: &mut Cx<Developers>) {
        let (sources, changes) = (self.sources.clone(), self.changes);
        cx.spawn_blocking(
            move || Heard { said: Arc::new(hear(&sources)), changes },
            DevelopersCommand::Heard,
        );
    }

    /// The person's key, if they have one.
    fn own(&self) -> Option<&Key> {
        self.heard.as_ref()?.key.as_ref().ok()?.as_ref()
    }

    /// The app in the making of the ID `id`.
    fn app(&self, id: &str) -> Option<&Developed> {
        let apps = self.heard.as_ref()?.apps.as_ref().ok()?;
        apps.developed.iter().find(|app| app.id == id)
    }

    /// Whether apps run from folders on this computer, if it said so.
    fn allowed(&self) -> Option<bool> {
        Some(self.heard.as_ref()?.machines.as_ref().ok()?.allowed)
    }

    /// Asks for what is asked, from the start.
    fn ask(&mut self, asks: Asks) {
        self.asks = Some(asks);
        (self.password, self.again) = (Secret::default(), Secret::default());
        self.why = None;
    }

    /// Has bundle(1) do `words`, with the password on its input if `types`,
    /// after which the page says `done`.
    fn have(&mut self, words: &[&str], types: bool, done: Text, cx: &mut Cx<Developers>) {
        let words: Vec<String> = words.iter().map(|&word| word.to_owned()).collect();
        let bundle = self.sources.bundle.clone();
        let typed = types.then(|| self.password.clone());
        (self.doing, self.why) = (Some(done), None);
        cx.spawn_blocking(
            move || computer::as_the_person(&bundle, &words, typed.as_ref()),
            DevelopersCommand::Changed,
        );
    }

    /// Does what the open dialog asked about.
    fn go(&mut self, cx: &mut Cx<Developers>) {
        match self.asks.clone() {
            Some(Asks::Copy(file)) => {
                let done = t!("dev-copy-saved", file = Text::data(&file));
                self.have(&["key", "copy", &file], true, done, cx);
            }
            Some(Asks::Use { file, replaces }) => {
                let words = ["key", "use", &file, "--replace"];
                let words = if replaces { &words[..] } else { &words[..3] };
                self.have(words, true, t!("dev-key-used"), cx);
            }
            Some(Asks::Machine(machine)) => {
                let done = t!("dev-removed", name = Text::data(&machine.name));
                self.have(&["develop", "--remove-key", &machine.key], false, done, cx);
            }
            Some(Asks::App(app)) => {
                let done = t!("dev-removed", name = Text::data(&app.name));
                self.have(&["remove", &app.id, "--purge"], false, done, cx);
            }
            None => {}
        }
    }

    fn key(key: &Result<Option<Key>, Text>) -> Element<DevelopersCommand> {
        let (note, what) = match key {
            Ok(Some(key)) => (Some(t!("dev-key-note")), key_rows(key)),
            Ok(None) => {
                let first = button(DevelopersCommand::MakeKey);
                let presses = row![first, button(DevelopersCommand::UseAnother)];
                (Some(t!("dev-key-none")), presses.spacing(7.0))
            }
            Err(why) => (None, says(why.clone())),
        };
        section(t!("dev-key"), note, what)
    }

    fn computer(said: &Said) -> Element<DevelopersCommand> {
        let allowed = match &said.machines {
            Ok(Machines { allowed, .. }) => {
                let allowed = dukui::choice(*allowed, DevelopersCommand::Allow)
                    .of([true, false])
                    .label(|&yes| if yes { t!("dev-allowed") } else { t!("dev-not-allowed") })
                    .combo()
                    .width(Length::Fixed(BOX));
                row![allowed, picture("shield", 18.0)].spacing(9.0).align(Align::Center)
            }
            Err(why) => says(why.clone()),
        };
        let sdk = match said.apps.as_ref().map(|apps| &apps.sdk) {
            Err(why) => says(why.clone()),
            Ok(Some(version)) => {
                text(t!("dev-sdk-here", version = Text::data(version))).into_element()
            }
            Ok(None) => dukui::wrap([
                text(t!("dev-sdk-none")).into_element().key("none"),
                text(Text::data(&get_sdk())).style(TextStyle::mono()).into_element().key("gets"),
                button(DevelopersCommand::CopySdk)
                    .accessible_name(t!("dev-copy-sdk"))
                    .into_element()
                    .key("copy"),
            ])
            .spacing(9.0)
            .into_element(),
        };
        let rows = col![
            labeled(Some(t!("dev-allowed-here")), allowed),
            labeled(Some(t!("dev-sdk")), sdk),
        ];
        section(t!("dev-this-computer"), None, rows.spacing(10.0))
    }

    fn page(&self, said: &Said) -> Element<DevelopersCommand> {
        let machines = said.machines.as_ref().map(|machines| {
            let lines = machines.others.iter().map(machine_line);
            list_or(lines.collect(), t!("dev-machines-none"))
        });
        let apps = said.apps.as_ref().map(|apps| {
            let lines = apps.developed.iter().map(app_line);
            list_or(lines.collect(), t!("dev-apps-none"))
        });
        let or_why = |what: Result<_, &Text>| what.unwrap_or_else(|why| says(why.clone()));
        let why = self.why.clone().filter(|_| self.asks.is_none());
        col![
            Self::key(&said.key),
            section(t!("dev-machines"), None, or_why(machines)),
            section(t!("dev-apps"), None, or_why(apps)),
            Self::computer(said),
            why.map(|why| text(t!("not-changed", why = why))),
        ]
        .spacing(18.0)
        .width(Length::Fill)
    }

    /// A dialog that asks for the password of a key.
    fn with_password(
        &self,
        title: Text,
        note: Text,
        again: bool,
        go: DevelopersCommand,
    ) -> Dialog<DevelopersCommand> {
        let password = |value, make: fn(Secret) -> DevelopersCommand| {
            let kind = if again { Content::NewPassword } else { Content::Password };
            password_field(value, make).content(kind).on_submit(go.clone())
        };
        let field = |label: Text, field: Element<DevelopersCommand>| {
            col![text(label), field.width(Length::Fixed(FIELD))].spacing(4.0)
        };
        let unlike = again && !self.again.is_empty() && self.again != self.password;
        let first = password(&self.password, DevelopersCommand::Password).into_element();
        let second = password(&self.again, DevelopersCommand::Again).into_element();
        let label = if again { t!("dev-password") } else { t!("dev-password-if-any") };
        let content = col![
            text(title).heading(),
            text(note).max_width(FIELD),
            field(label, first),
            again.then(|| field(t!("dev-again"), second)),
            unlike.then(|| text(t!("dev-unlike"))),
            self.why.clone().map(|why| text(why).max_width(FIELD)),
        ];
        dialog(content.spacing(10.0)).button(go).on_cancel(DevelopersCommand::Close)
    }

    fn asked(&self, asks: &Asks) -> Dialog<DevelopersCommand> {
        let question = |title: Text, content: Text| {
            let content = match &self.why {
                Some(why) => t!("dev-lines", first = content, then = why.clone()),
                None => content,
            };
            task_dialog(title)
                .content(content)
                .button(DevelopersCommand::RemoveIt)
                .on_cancel(DevelopersCommand::Close)
        };
        match asks {
            Asks::Copy(_) => {
                let (title, note) = (t!("dev-copy-title"), t!("dev-copy-note"));
                self.with_password(title, note, true, DevelopersCommand::SaveIt)
            }
            Asks::Use { replaces, .. } => {
                let note = if *replaces { t!("dev-use-note") } else { t!("dev-use-note-first") };
                self.with_password(t!("dev-use-title"), note, false, DevelopersCommand::UseIt)
            }
            Asks::Machine(machine) => question(
                t!("dev-remove-question", name = Text::data(&machine.name)),
                t!("dev-remove-machine"),
            ),
            Asks::App(app) => {
                let goes = match app.data {
                    Some(bytes) => t!("dev-goes", size = format::bytes(bytes)),
                    None => t!("dev-goes-unmeasured"),
                };
                let stays = if app.there {
                    t!("dev-stays", folder = Text::data(&app.folder))
                } else {
                    t!("dev-folder-gone-full", folder = Text::data(&app.folder))
                };
                // The installed app of this name stays.
                let name = format!("{}{}", app.name, mark_of(&app.id));
                question(
                    t!("dev-remove-question", name = Text::data(&name)),
                    t!("dev-lines", first = goes, then = stays),
                )
            }
        }
    }
}

impl Component for Developers {
    type Command = DevelopersCommand;

    fn start(&self, cx: &mut Cx<Developers>) {
        self.listen(cx);
    }

    fn view(&self) -> Element<DevelopersCommand> {
        let page = self.heard.as_ref().map_or_else(Element::empty, |said| self.page(said));
        page.dialog(self.asks.as_ref().map(|asks| self.asked(asks)))
    }

    fn command_state(&self, command: &DevelopersCommand) -> CommandState {
        match command {
            DevelopersCommand::Heard(_)
            | DevelopersCommand::Changed(_)
            | DevelopersCommand::Close
            | DevelopersCommand::ShowFolder(_)
            | DevelopersCommand::Shown(_)
            | DevelopersCommand::CopyKey
            | DevelopersCommand::CopySdk => CommandState::available(),
            _ if self.doing.is_some() => CommandState::unavailable(t!("asking")),
            DevelopersCommand::SaveIt if self.password.is_empty() => {
                CommandState::unavailable(t!("dev-needs-password"))
            }
            DevelopersCommand::SaveIt if self.password != self.again => {
                CommandState::unavailable(t!("dev-unlike"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: DevelopersCommand, cx: &mut Cx<Developers>) {
        match command {
            DevelopersCommand::Heard(heard) => {
                if heard.changes == self.changes {
                    self.heard = Some(heard.said);
                }
            }
            DevelopersCommand::CopyKey => {
                if let Some(key) = self.own() {
                    cx.copy(ClipboardData::text(&*key.public));
                    cx.show_note(t!("dev-key-copied"));
                }
            }
            DevelopersCommand::CopySdk => {
                cx.copy(ClipboardData::text(get_sdk()));
                cx.show_note(t!("dev-sdk-copied"));
            }
            DevelopersCommand::MakeKey => self.have(&["key"], false, t!("dev-key-made"), cx),
            DevelopersCommand::SaveCopy => {
                let request = FileRequest::save(COPY_NAME).title(t!("dev-copy-title"));
                cx.save_file(request, DevelopersCommand::CopyChosen);
            }
            DevelopersCommand::UseAnother => {
                let request = FileRequest::open().title(t!("dev-use-title"));
                cx.choose_file(request, DevelopersCommand::KeyChosen);
            }
            DevelopersCommand::CopyChosen(None) | DevelopersCommand::KeyChosen(None) => {}
            DevelopersCommand::CopyChosen(Some(ref file))
            | DevelopersCommand::KeyChosen(Some(ref file)) => {
                let Some(path) = FileRef::at("/").path_of(file) else {
                    cx.show_note(t!("dev-file-unnamed"));
                    return;
                };
                let path = format!("/{path}");
                let copies = matches!(command, DevelopersCommand::CopyChosen(_));
                // Before a password is typed for nothing.
                if copies && std::fs::symlink_metadata(&path).is_ok() {
                    cx.show_note(t!("dev-copy-there", file = Text::data(&path)));
                    return;
                }
                let replaces = self.own().is_some();
                self.ask(if copies {
                    Asks::Copy(path)
                } else {
                    Asks::Use { file: path, replaces }
                });
            }
            DevelopersCommand::Password(password) => self.password = password,
            DevelopersCommand::Again(again) => self.again = again,
            DevelopersCommand::SaveIt | DevelopersCommand::UseIt | DevelopersCommand::RemoveIt => {
                self.go(cx);
            }
            DevelopersCommand::Close => {
                self.asks = None;
                (self.password, self.again) = (Secret::default(), Secret::default());
                self.why = None;
            }
            DevelopersCommand::RemoveMachine(key) => {
                let machines = self.heard.as_ref().and_then(|said| said.machines.as_ref().ok());
                let mut others = machines.into_iter().flat_map(|machines| &machines.others);
                if let Some(machine) = others.find(|its| its.key == key).cloned() {
                    self.ask(Asks::Machine(machine));
                }
            }
            DevelopersCommand::RemoveApp(id) => {
                if let Some(app) = self.app(&id).cloned() {
                    self.ask(Asks::App(app));
                }
            }
            DevelopersCommand::ShowFolder(id) => {
                let Some(folder) = self.app(&id).map(|app| app.path.clone()) else { return };
                let launchers = self.launchers.clone();
                let starter = self.starter.clone();
                let show = move || starter.atlas(&launchers, Shows::Files, &folder);
                cx.spawn_blocking(show, DevelopersCommand::Shown);
            }
            DevelopersCommand::Shown(Ok(())) => {}
            DevelopersCommand::Shown(Err(why)) => {
                cx.show_note(t!("atlas-not-opened", why = why));
            }
            DevelopersCommand::Allow(on) => {
                if self.allowed().is_none_or(|allowed| allowed == on) {
                    return;
                }
                let done = if on { t!("dev-now-allowed") } else { t!("dev-now-not-allowed") };
                (self.doing, self.why) = (Some(done), None);
                let elevate = self.elevate.clone();
                let words = ["bundle", "develop", "--allow", if on { "on" } else { "off" }];
                let words = words.map(str::to_owned);
                cx.spawn_blocking(
                    move || computer::as_administrator(&elevate, &words),
                    DevelopersCommand::Changed,
                );
            }
            DevelopersCommand::Changed(outcome) => {
                let done = self.doing.take();
                match outcome {
                    Outcome::Done => {
                        self.run(DevelopersCommand::Close, cx);
                        if let Some(done) = done {
                            cx.show_note(done);
                        }
                    }
                    Outcome::Canceled => {}
                    Outcome::Failed(why) => self.why = Some(why),
                }
                // What the computer says now is what shows.
                self.changes += 1;
                self.listen(cx);
            }
        }
    }
}
