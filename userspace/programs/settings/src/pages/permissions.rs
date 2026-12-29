// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Permissions: what each app may do, by kind, with what takes it back
//! (ADR 0221, ADR 1270).
//!
//! All of it is bundled(8)'s word, asked through bundle(1): `bundle list`,
//! then `bundle info` of each app, and `bundle revoke` for what is taken
//! back, which ends at once. Nothing gives a permission back from here:
//! `bundle grant` asks on a console, and an app asks again when it needs
//! it. A kind is here when an installed app asks for it; those that only an
//! administrator gives, and no app has yet, are not. A line that is wrong is
//! looked at with `bundle info ID`.
//!
//! The kinds are a list in a box with how many apps have each, and the apps
//! of the chosen one stand beside it with a check box each. [`said`] reads
//! what bundle(1) says.

mod said;

use std::collections::HashMap;
use std::path::PathBuf;

use dukui::prelude::*;
use dukui::{Attributes, Weight};
use manifest::bundle::permissions::{LIST, Permission};

use super::installed::{self, Pictures};
use super::{Group, Page};
use crate::ai::Ai;
use crate::computer;
use crate::look::title;
use crate::results::Split;
use crate::rows::{Leaves, Row, own_that_leaves};
use crate::store::Store;
pub(crate) use said::App;
use said::{Stands, read};

pub(super) const PAGE: Page = Page {
    id: "permissions",
    group: Group::Privacy,
    title: || t!("permissions"),
    words: || t!("permissions-words"),
    rows,
    ..Page::PLAIN
};

/// How wide the list of the kinds is, and from which width of the page the
/// apps stand beside it.
const KINDS: f64 = 252.0;
const BESIDE: f64 = 520.0;

/// How large an app's picture is.
const PICTURE: f64 = 20.0;

/// No AI client is offered what apps may do.
fn rows() -> Vec<Row> {
    vec![
        own_that_leaves("permissions", [], Permissions::new)
            .words(t!("permissions-words"))
            .ai(Ai::Never),
    ]
}

#[derive(Clone, Debug, PartialEq)]
enum PermissionsCommand {
    /// What bundled says of the apps, or why that is not known.
    Heard(Box<Result<Vec<App>, Text>>),
    /// Shows the apps of the permission of this name.
    Kind(String),
    /// The apps' own pictures.
    Pictures(Pictures),
    /// The app of this ID may have the permission of this name, or not.
    Allow(String, String, bool),
    /// Takes the permission of this name back from every app that has it.
    TakeAll(String),
    /// It was taken back, or why not all of it was.
    Took(Result<(), Text>),
}

impl Commands for PermissionsCommand {
    fn id(&self) -> &'static str {
        match self {
            PermissionsCommand::Heard(_) => "permissions.heard",
            PermissionsCommand::Kind(_) => "permissions.kind",
            PermissionsCommand::Pictures(_) => "permissions.pictures",
            PermissionsCommand::Allow(..) => "permissions.allow",
            PermissionsCommand::TakeAll(_) => "permissions.take-all",
            PermissionsCommand::Took(_) => "permissions.took",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PermissionsCommand::Heard(_)
            | PermissionsCommand::Pictures(_)
            | PermissionsCommand::Took(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            PermissionsCommand::Kind(_) => t!("permissions-kind"),
            PermissionsCommand::Allow(..) => t!("permissions-allowed"),
            PermissionsCommand::TakeAll(_) => t!("permissions-take-all"),
            _ => return None,
        })
    }
}

impl SetsValue<String> for PermissionsCommand {
    fn with_value(self, kind: String) -> PermissionsCommand {
        PermissionsCommand::Kind(kind)
    }
}

impl SetsValue<bool> for PermissionsCommand {
    fn with_value(self, allowed: bool) -> PermissionsCommand {
        match self {
            PermissionsCommand::Allow(id, kind, _) => PermissionsCommand::Allow(id, kind, allowed),
            other => other,
        }
    }
}

/// The page: the kinds, and the apps of the one that is chosen.
struct Permissions {
    store: Shared<Store>,
    heard: Option<Result<Vec<App>, Text>>,
    kind: String,
    /// The apps' own pictures, by their IDs, once they were read.
    pictures: HashMap<String, Option<Image>>,
}

/// What a kind is called in the list; the system's sentence for it stands
/// over its apps.
fn called(kind: &Permission) -> Text {
    match kind.name {
        "files.folder" => t!("kind-files-folder"),
        "files.volumes" => t!("kind-files-volumes"),
        "files.shared" => t!("kind-files-shared"),
        "files.home" => t!("kind-files-home"),
        "files.app-data" => t!("kind-files-app-data"),
        "keyring.shared" => t!("kind-keyring-shared"),
        "network.outbound" => t!("kind-network-outbound"),
        "network.listen" => t!("kind-network-listen"),
        "network.local" => t!("kind-network-local"),
        "devices.serial" => t!("kind-devices-serial"),
        "memory.jit" => t!("kind-memory-jit"),
        "start-at-login" => t!("kind-start-at-login"),
        "notifications" => t!("kind-notifications"),
        "notifications.critical" => t!("kind-notifications-critical"),
        "display" => t!("kind-display"),
        "clipboard.read" => t!("kind-clipboard-read"),
        "screen.capture" => t!("kind-screen-capture"),
        "input.control" => t!("kind-input-control"),
        "processes.debug" => t!("kind-processes-debug"),
        "shortcuts.global" => t!("kind-shortcuts-global"),
        _ => Text::data(kind.lets),
    }
}

/// The picture of a kind in the list.
fn icon(kind: &str) -> &'static str {
    match kind {
        "files.folder" => "folder",
        "files.volumes" | "devices.serial" => "drive-removable-media-usb",
        "files.shared" => "folder-publicshare",
        "files.home" => "user-home",
        "files.app-data" => "folder-documents",
        "keyring.shared" => "application-pgp-keys",
        "network.outbound" => "web-browser",
        "network.listen" => "network-server",
        "network.local" => "network-workgroup",
        "memory.jit" => "text-x-script",
        "start-at-login" => "media-playback-start",
        "notifications" => "notifications",
        "notifications.critical" => "dialog-warning",
        "display" => "user-desktop",
        "clipboard.read" => "edit-paste",
        "screen.capture" => "screenshot",
        "input.control" | "shortcuts.global" => "input-keyboard",
        "processes.debug" => "utilities-system-monitor",
        _ => "preferences-system",
    }
}

/// What a kind lets an app do, with what matters most of it in bold.
fn lets(kind: &Permission) -> Element<PermissionsCommand> {
    match kind.name {
        "screen.capture" => text(t!("permissions-screen", pick = t!("permissions-screen-pick")))
            .filled_in_strong()
            .into_element(),
        _ => text(Text::data(kind.lets)).into_element(),
    }
}

/// The kinds that one of `apps` asks for, in the order of manifest.json(5).
fn kinds(apps: &[App]) -> Vec<&'static Permission> {
    let asked = |kind: &&Permission| apps.iter().any(|app| app.stands(kind).is_some());
    LIST.iter().filter(asked).collect()
}

/// The apps of `apps` that have `kind`.
fn holders<'a>(apps: &'a [App], kind: &'a Permission) -> impl Iterator<Item = &'a App> {
    apps.iter().filter(|app| app.stands(kind).is_some_and(Stands::has))
}

impl Permissions {
    fn new(store: Shared<Store>) -> Permissions {
        Permissions { store, heard: None, kind: String::new(), pictures: HashMap::new() }
    }

    fn bundle(&self) -> PathBuf {
        self.store.get().computer().bundle.clone()
    }

    fn listen(&self, cx: &mut Cx<Permissions>) {
        let bundle = self.bundle();
        let ask = move || Box::new(read(&bundle));
        cx.spawn_blocking(ask, PermissionsCommand::Heard);
        if self.pictures.is_empty() {
            let read = installed::pictures(&self.store.get());
            cx.spawn_blocking(read, PermissionsCommand::Pictures);
        }
    }

    /// Takes `kind` back from the apps `ids`, one after another.
    fn take(&self, ids: Vec<String>, kind: String, cx: &mut Cx<Permissions>) {
        let bundle = self.bundle();
        let revoke = move || {
            let mut took = Ok(());
            for id in ids {
                if let Err(why) = computer::ask(&bundle, &["revoke", &id, &kind]) {
                    took = Err(why);
                }
            }
            took
        };
        cx.spawn_blocking(revoke, PermissionsCommand::Took);
    }

    /// The kind that shows: the chosen one, else the first.
    fn shown<'a>(&self, kinds: &[&'a Permission]) -> Option<&'a Permission> {
        let chosen = kinds.iter().find(|kind| kind.name == self.kind);
        chosen.or_else(|| kinds.first()).copied()
    }

    /// The apps that ask for `kind`, each with a check box.
    fn of_kind(&self, apps: &[App], kind: &Permission) -> Element<PermissionsCommand> {
        let heading = title(called(kind), TextStyle::body().weight(Weight::Semibold), 2);
        let asking = apps.iter().filter_map(|app| Some((app, app.stands(kind)?)));
        let lines = asking.map(|(app, stands)| {
            let (id, name) = (app.id.clone(), Text::data(&app.name));
            let allowed = t!("permissions-allowed-to", app = name.clone());
            let allow = move |on| PermissionsCommand::Allow(id.clone(), kind.name.to_owned(), on);
            let own = self.pictures.get(&app.id).and_then(Option::as_ref);
            box_line(text(name))
                .icon(installed::picture(own, &app.id, PICTURE))
                .beside(text(stands.words()).caption())
                .beside(toggle(stands.has(), allow).accessible_name(allowed))
                .key(app.id.clone())
        });
        let all = button(PermissionsCommand::TakeAll(kind.name.to_owned()));
        let never =
            (kind.name == "screen.capture").then(|| text(t!("permissions-screen-never")).caption());
        col![
            heading,
            lets(kind),
            line_box(lines),
            row![all],
            never,
            text(t!("permissions-ends")).caption()
        ]
        .spacing(10.0)
        .into_element()
    }

    fn known(&self, apps: &[App]) -> Element<PermissionsCommand> {
        let kinds = kinds(apps);
        let Some(shown) = self.shown(&kinds) else {
            return status_page("shield", t!("permissions-none")).into_element();
        };
        let names: Vec<String> = kinds.iter().map(|kind| kind.name.to_owned()).collect();
        let named = |name: &String| kinds.iter().find(|kind| kind.name == name);
        let list = choice(shown.name.to_owned(), PermissionsCommand::Kind)
            .of(names)
            .label(|name| named(name).map_or_else(|| Text::data(name), |kind| called(kind)))
            .listed()
            .icon(|name| icon(name))
            .trailing(|name| {
                let count = named(name).map_or(0, |kind| holders(apps, kind).count());
                t!("permissions-counted", count = count)
            })
            .accessible_name(t!("permissions-kind"));
        let split = Split { beside: BESIDE, list: KINDS };
        layout(split, [list.key("kinds"), self.of_kind(apps, shown).key("apps")])
            .width(Length::Fill)
    }
}

impl Leaves for Permissions {
    /// What was heard is asked anew when the page shows again.
    fn leaves(&mut self) {
        self.heard = None;
    }
}

impl Component for Permissions {
    type Command = PermissionsCommand;

    fn start(&self, cx: &mut Cx<Permissions>) {
        self.listen(cx);
    }

    fn view(&self) -> Element<PermissionsCommand> {
        let shows = match &self.heard {
            None => text(t!("permissions-asking")).into_element(),
            Some(Err(why)) => info_bar(InfoKind::Error, why.clone()).into_element(),
            Some(Ok(apps)) => self.known(apps),
        };
        col![
            text(t!("permissions-what")).caption(),
            shows,
            text(t!("permissions-unused")).caption(),
        ]
        .spacing(14.0)
        .width(Length::Fill)
    }

    fn command_state(&self, command: &PermissionsCommand) -> CommandState {
        // What was not allowed is asked by the app itself, in the system's
        // own window: bundle(1) gives nothing without a console.
        if let PermissionsCommand::Allow(id, name, _) = command
            && let Some(Ok(apps)) = &self.heard
            && let Some(kind) = LIST.iter().find(|kind| kind.name == name)
            && !holders(apps, kind).any(|app| app.id == *id)
        {
            return CommandState::unavailable(t!("permissions-asks-itself"));
        }
        if let PermissionsCommand::TakeAll(name) = command
            && let Some(Ok(apps)) = &self.heard
            && let Some(kind) = LIST.iter().find(|kind| kind.name == name)
            && holders(apps, kind).next().is_none()
        {
            return CommandState::unavailable(t!("permissions-nobody-has"));
        }
        CommandState::available()
    }

    fn run(&mut self, command: PermissionsCommand, cx: &mut Cx<Permissions>) {
        match command {
            PermissionsCommand::Heard(heard) => self.heard = Some(*heard),
            PermissionsCommand::Kind(kind) => self.kind = kind,
            PermissionsCommand::Pictures(Pictures(its)) => self.pictures.extend(its),
            PermissionsCommand::Allow(id, kind, false) => self.take(vec![id], kind, cx),
            PermissionsCommand::Allow(..) => {}
            PermissionsCommand::TakeAll(name) => {
                let Some(Ok(apps)) = &self.heard else { return };
                let Some(kind) = LIST.iter().find(|kind| kind.name == name) else { return };
                let ids = holders(apps, kind).map(|app| app.id.clone()).collect();
                self.take(ids, name, cx);
            }
            PermissionsCommand::Took(took) => {
                if let Err(why) = took {
                    cx.show_note(t!("not-changed", why = why));
                }
                self.listen(cx);
            }
        }
    }
}
