// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bundle manifests (manifest.json(5), ADR 0221): what an app or service
//! bundle is, what it runs and what it asks for, in the `manifest.json`
//! at the top of its `.dkv` file.
//!
//! Version 1 holds what Dukovo 1.0 uses: the bundle's identity, its
//! programs, commands and services, the permissions it asks for, the data
//! it keeps, the interfaces it provides and uses, and its update feed.
//! Version 2 adds `runtime`, which says that the bundle holds Linux
//! programs (ADR 0625), `actions`, `short_name` and
//! `arguments_reach_data`, what an app offers AI clients and what reaches
//! its data (ADR 1044, [`actions`]), and `entries`, how its apps show on the
//! desktop (ADR 1203, [`launchers`]), what they open (ADR 0760, [`opens`])
//! and the fonts a bundle brings for every program (ADR 1313, [`fonts`]); a
//! version 1 manifest reads as a version 2 one without them.
//! Each is a preview until 1.0.0, when it freezes, and then only grows: a
//! later version adds fields and never changes what one means.
//!
//! The reading is strict. An unknown field is an error, but for `x-`
//! fields, which are a vendor's own and which Dukovo ignores, and
//! `$schema`, which editors read. The names of what later versions bring
//! (`display` and `plugins`) are reserved, and so are the permissions later
//! releases define. A manifest for a later version is refused with a
//! message to update Dukovo. Each error says its line and what is wrong, in
//! plain words.
//!
//! The same types make the JSON Schema (`bundle schema`), so the two
//! cannot drift apart.

mod locate;
pub mod permissions;
pub mod spdx;
mod version;

use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;

use serde::Deserialize;
use serde::de::{self, DeserializeOwned, Deserializer, IgnoredAny, MapAccess, Visitor};

use self::actions::{ACTIONS_VERSION, Actions, ShortName};
use self::launchers::Entries;
use self::locate::{Step, locate};
use self::permissions::{PERSONAL_FOLDERS, Takes};
pub use self::version::{BUILD_MAX, compare_versions, split_build, with_build};
pub use crate::service::OPEN_FILES_MAX;
use crate::service::{self, Oom, Ports, Restart, check_account};
use crate::{Error, line_of};

#[cfg(feature = "schema")]
use crate::limits::WEIGHT_MAX;
#[cfg(feature = "schema")]
use alloc::borrow::Cow;
#[cfg(feature = "schema")]
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

/// The status an app of a bundle ends with to be started again, as one
/// that was updated while it ran does when the person restarts it: `bundle
/// run` then starts the version installed now, for an app that was given
/// the desktop. It is past the statuses of the signals.
pub const START_AGAIN: i32 = 213;

/// The interface that an app which shows web pages uses. The system starts
/// a web engine for such an app (bundle(1), WEB PAGES).
pub const WEB_PAGES: &str = "dukovo.web/1";

/// The version of the format this reads, the newest there is. Every
/// version from 1 is read.
pub const VERSION: u32 = 2;

/// The version that brought `runtime`.
pub const RUNTIME_VERSION: u32 = 2;

/// Every field of a manifest, in the order manifest.json(5) describes
/// them.
pub const KEYS: &[&str] = &[
    "manifest_version",
    "id",
    "short_name",
    "name",
    "summary",
    "description",
    "version",
    "line",
    "line_files",
    "add_ons",
    "publisher",
    "license",
    "source",
    "homepage",
    "support",
    "icon",
    "requires_os",
    "architectures",
    "runtime",
    "programs",
    "commands",
    "terminal",
    "services",
    "permissions",
    "data",
    "arguments_reach_data",
    "provides",
    "uses",
    "actions",
    "entries",
    "update",
    "translations",
];

/// The fields a manifest must have.
const REQUIRED: &[&str] = &[
    "manifest_version",
    "id",
    "name",
    "summary",
    "version",
    "publisher",
    "license",
    "requires_os",
    "architectures",
    "programs",
];

/// The names later manifest versions define: what windows (`display`) and
/// plugins bring.
pub const RESERVED: &[&str] = &["display", "plugins"];

/// The most characters of a [`Line`].
const LINE_MAX: usize = 200;

/// The kinds of picture a bundle's icon may be, by its file's extension.
pub const ICON_EXTENSIONS: &[&str] = &["svg", "png"];

/// The architectures a bundle may carry programs for.
pub const ARCHITECTURES: &[&str] = &["x86_64", "aarch64", "riscv64", "wasm"];

/// A bundle's manifest, read and checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The version of the format it is written in, 1 to [`VERSION`].
    pub manifest_version: u32,
    /// Its ID: reverse DNS, lowercase, such as `org.nginx.nginx`.
    pub id: Id,
    /// What the names of its actions start with, when the last part of
    /// its ID cannot be that: [`Manifest::short_name`] gives either.
    pub short_name: Option<ShortName>,
    /// What people call it.
    pub name: Line,
    /// What it is, in one line.
    pub summary: Line,
    /// More about it, in paragraphs.
    pub description: Option<Text>,
    /// Its version.
    pub version: Version,
    /// The major version line its version belongs to, which keeps it
    /// beside the bundle's other lines as a bundle of its own, `ID@LINE`
    /// (ADR 0387).
    pub line: Option<VersionLine>,
    /// The files a project keeps that say which line it wants, such as
    /// `.nvmrc`.
    pub line_files: Vec<FileName>,
    /// Where its package manager installs what each person adds, such as
    /// `npm install -g` does (ADR 0388).
    pub add_ons: Option<AddOns>,
    /// Who publishes it; the key comes from its signature.
    pub publisher: Publisher,
    /// Its license, as an SPDX expression.
    pub license: License,
    /// Where its exact source is, which a GNU license needs.
    pub source: Option<Url>,
    /// Its web site.
    pub homepage: Option<Url>,
    /// Where problems with it are reported: an email address or a web
    /// address, so that a report about a catalog's bundle reaches its
    /// publisher (ADR 0389).
    pub support: Option<Support>,
    /// Its icon: an SVG or PNG file in the bundle.
    pub icon: Option<BundlePath>,
    /// The first Dukovo release it runs on.
    pub requires_os: OsVersion,
    /// The architectures it carries programs for.
    pub architectures: Vec<Arch>,
    /// What its programs are built for: Dukovo, or Linux (ADR 0625).
    pub runtime: Runtime,
    /// Its programs, by name.
    pub programs: Map<Name, Program>,
    /// The commands it adds to the terminal.
    pub commands: Vec<Command>,
    /// Whether an app with windows works in a terminal too: its command is
    /// then a way to use it where there is no desktop, and `display` can
    /// be optional for it.
    pub terminal: bool,
    /// The services it runs.
    pub services: Vec<Service>,
    /// The permissions it asks for, by name.
    pub permissions: Permissions,
    /// What it keeps in its data folder.
    pub data: Data,
    /// Whether the arguments its programs are run with can make them run
    /// code, or show or change what is in its data folder, as an
    /// interpreter's or an export command's can.
    pub arguments_reach_data: bool,
    /// The interfaces and sockets it offers other bundles.
    pub provides: Vec<Provide>,
    /// The interfaces of other bundles and of the system it talks to.
    pub uses: Vec<Use>,
    /// What it offers AI clients (ADR 1044).
    pub actions: Option<Actions>,
    /// What it adds to the desktop (ADR 1203, a preview until 1.0.0).
    pub entries: Option<Entries>,
    /// Its own update feed, for a bundle outside a catalog.
    pub update: Option<Update>,
    /// Its texts in other languages, by language.
    pub translations: Map<Language, Translation>,
}

/// Reads and checks the manifest `text`: every error found, each with its
/// line where it has one.
pub fn from_json(text: &str) -> Result<Manifest, Vec<Error>> {
    // The version first, so that a later one is refused for what it is
    // and not for the first field this version does not know.
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| vec![shown(json_error(&err))])?;
    let Some(object) = value.as_object() else {
        return Err(vec![Error::at(1, "a manifest is an object, between { and }")]);
    };
    match object.get("manifest_version") {
        None => {
            return Err(vec![Error::new(format!(
                "it has no manifest_version: add \"manifest_version\": {VERSION}"
            ))]);
        }
        Some(serde_json::Value::Number(n))
            if n.as_u64().is_some_and(|v| v > u64::from(VERSION)) =>
        {
            return Err(vec![Error::at(
                at(text, &[Step::Key("manifest_version")]),
                format!(
                    "this bundle is for manifest version {n}, and this Dukovo reads version \
                     {VERSION}: update Dukovo to install it"
                ),
            )]);
        }
        Some(serde_json::Value::Number(n))
            if n.as_u64().is_some_and(|v| (1..=u64::from(VERSION)).contains(&v)) => {}
        Some(other) => {
            return Err(vec![Error::at(
                at(text, &[Step::Key("manifest_version")]),
                format!("manifest_version is 1 to {VERSION}, not {other}"),
            )]);
        }
    }
    let (manifest, wrong) =
        match serde_json::from_str(text).map_err(|err| vec![shown(json_error(&err))])? {
            Top::Whole(manifest, wrong) => (*manifest, wrong),
            Top::Missing(key) => {
                return Err(vec![Error::new(format!(
                    "it has no {key}; manifest.json(5) says what it holds"
                ))]);
            }
        };
    let mut errors: Vec<Error> = wrong
        .iter()
        .map(|(name, why)| {
            Error::at(at(text, &[Step::Key("permissions"), Step::Key(name)]), why.clone())
        })
        .collect();
    let failed: Vec<&str> = wrong.iter().map(|(name, _)| name.as_str()).collect();
    errors.extend(manifest.problems(text, &failed));
    if errors.is_empty() { Ok(manifest) } else { Err(errors.into_iter().map(shown).collect()) }
}

/// `error` with each control character its message quotes from the
/// manifest written as an escape, so that a manifest cannot write to the
/// terminal that `bundle check` prints to.
fn shown(mut error: Error) -> Error {
    if error.message.chars().any(char::is_control) {
        error.message = error
            .message
            .chars()
            .map(|c| if c.is_control() { c.escape_debug().to_string() } else { c.to_string() })
            .collect();
    }
    error
}

/// The error serde_json found, with its line, in plain words.
fn json_error(err: &serde_json::Error) -> Error {
    let mut message = err.to_string();
    // serde_json ends its messages with where it was.
    if let Some(cut) = message.rfind(" at line ") {
        message.truncate(cut);
    }
    let message = crate::plain(&message)
        .replace("is not a setting here; service.toml(5)", "is not a field here; manifest.json(5)")
        .replace("expected a table", "expected an object")
        .replace("expected value", "expected a value")
        .replace("expected struct ", "expected an object for ")
        .replace("invalid type: ", "");
    match err.line() {
        0 => Error::new(message),
        line => Error::at(line, message),
    }
}

/// The line of what `path` leads to in `text`, or the first line.
fn at(text: &str, path: &[Step<'_>]) -> usize {
    locate(text, path).map_or(1, |offset| line_of(text, offset))
}

impl Manifest {
    /// Its full ID: `ID@LINE` when it has a line, else its ID (ADR 0387).
    #[must_use]
    pub fn full_id(&self) -> String {
        full_id(&self.id.0, self.line.as_ref().map(|l| l.0.as_str()))
    }

    /// The bounds of `data.skip_in_backup`; each path's own form is
    /// [`BundlePath`]'s.
    fn skipped_problems(&self, fail: &mut impl FnMut(&[Step<'_>], String)) {
        let path = [Step::Key("data"), Step::Key("skip_in_backup")];
        let skipped = &self.data.skip_in_backup;
        if skipped.len() > SKIPPED_MAX {
            fail(&path, format!("skip_in_backup names at most {SKIPPED_MAX} folders"));
        } else if !skipped.is_empty() && !self.data.data && !self.data.settings {
            fail(&path, "skip_in_backup names folders of data that the app keeps: none".into());
        }
    }

    /// The checks that need more than one field: each problem, with the
    /// line of the field it is about. The permissions named in `failed`
    /// were asked for, but wrongly, which is said already.
    fn problems(&self, text: &str, failed: &[&str]) -> Vec<Error> {
        let asks = |name: &str| self.permissions.get(name).is_some() || failed.contains(&name);
        let mut errors = Vec::new();
        let mut fail = |path: &[Step<'_>], message: String| {
            errors.push(Error::at(at(text, path), message));
        };
        use Step::{Index, Key};

        // What its programs are built for, a field of version 2; a Linux
        // bundle's programs run in a Linux view, which no service does yet.
        if self.manifest_version < RUNTIME_VERSION && locate(text, &[Key("runtime")]).is_some() {
            fail(
                &[Key("runtime")],
                format!(
                    "runtime comes with manifest version {RUNTIME_VERSION}: make manifest_version \
                     {RUNTIME_VERSION}"
                ),
            );
        }
        for field in ["short_name", "actions", "arguments_reach_data", "entries", "terminal"] {
            if self.manifest_version < ACTIONS_VERSION && locate(text, &[Key(field)]).is_some() {
                fail(
                    &[Key(field)],
                    format!(
                        "{field} comes with manifest version {ACTIONS_VERSION}: make \
                         manifest_version {ACTIONS_VERSION}"
                    ),
                );
            }
        }
        if let Some(actions) = &self.actions {
            actions.problems(self, &mut fail);
        }
        self.launcher_problems(&mut fail);
        self.opens_problems(&mut fail);
        self.fonts_problems(&mut fail);
        self.settings_problems(&mut fail);
        self.adds_problems(&mut fail);
        self.skipped_problems(&mut fail);
        if self.manifest_version < ACTIONS_VERSION
            && locate(text, &[Key("data"), Key("skip_in_backup")]).is_some()
        {
            fail(
                &[Key("data"), Key("skip_in_backup")],
                format!(
                    "skip_in_backup comes with manifest version {ACTIONS_VERSION}: make \
                     manifest_version {ACTIONS_VERSION}"
                ),
            );
        }
        if self.runtime == Runtime::Linux && !self.services.is_empty() {
            fail(
                &[Key("services")],
                "a Linux bundle runs no services yet: its programs run in a Linux view, which \
                 only a person's run makes"
                    .into(),
            );
        }
        if self.runtime == Runtime::Linux {
            for name in LINUX_NOT_GIVEN.iter().filter(|name| self.permissions.get(name).is_some()) {
                fail(
                    &[Key("permissions"), Key(name)],
                    format!("a Linux bundle's programs are not given {name} yet"),
                );
            }
        }

        // A line, which its version is of, and the files that choose it.
        if let Some(line) = &self.line {
            if !in_line(&self.version.0, &line.0) {
                fail(
                    &[Key("line")],
                    format!(
                        "version {} is not of line {line}: a line's versions start with it, as \
                         {line}.1 does",
                        self.version
                    ),
                );
            }
            if !self.services.is_empty() {
                fail(
                    &[Key("line")],
                    "a bundle with a line runs no services yet: its lines would run services \
                     of the same names"
                        .into(),
                );
            }
        } else if !self.line_files.is_empty() {
            fail(&[Key("line_files")], "line_files chooses a line, so it needs a line".into());
        }
        if let Some(add_ons) = &self.add_ons {
            if self.line.is_none() {
                fail(
                    &[Key("add_ons")],
                    "add_ons are kept for each line, so they need a line".into(),
                );
            }
            if !self.commands.iter().any(|c| c.runs_with == RunsWith::YourAccess) {
                fail(
                    &[Key("add_ons")],
                    "add_ons are installed by a command that runs with your access, and none does"
                        .into(),
                );
            }
            if !(1..=4).contains(&add_ons.variables.len()) {
                fail(&[Key("add_ons"), Key("variables")], "add_ons names 1 to 4 variables".into());
            }
            for (i, name) in add_ons.variables.iter().enumerate() {
                if add_ons.variables[..i].contains(name) {
                    fail(
                        &[Key("add_ons"), Key("variables"), Index(i)],
                        format!("add_ons names {name} twice"),
                    );
                }
            }
        }
        if self.line_files.len() > 8 {
            fail(&[Key("line_files")], "line_files names at most 8 files".into());
        }
        for (i, file) in self.line_files.iter().enumerate() {
            if self.line_files[..i].contains(file) {
                fail(&[Key("line_files"), Index(i)], format!("line_files names {file} twice"));
            }
        }

        // The architectures, and a program for each.
        if self.architectures.is_empty() {
            fail(
                &[Key("architectures")],
                "architectures names at least one, such as x86_64".into(),
            );
        }
        for (i, arch) in self.architectures.iter().enumerate() {
            if self.architectures[..i].contains(arch) {
                fail(
                    &[Key("architectures"), Index(i)],
                    format!("architectures names {arch} twice"),
                );
            }
        }
        // A bundle of files alone, such as fonts or wallpapers, has no
        // program. One that names something to run needs one.
        let runs = !self.commands.is_empty() || !self.services.is_empty() || self.actions.is_some();
        if self.programs.is_empty() && runs {
            fail(&[Key("programs")], "programs names at least one program".into());
        }
        for (name, program) in self.programs.iter() {
            let here = [Key("programs"), Key(&name.0), Key("path")];
            for arch in &self.architectures {
                if program.path.get(arch).is_none() {
                    fail(&here, format!("program {name} has no path for {arch}"));
                }
            }
            for (arch, _) in program.path.iter() {
                if !self.architectures.contains(arch) {
                    fail(
                        &here,
                        format!(
                            "program {name} has a path for {arch}, which architectures does not \
                             name"
                        ),
                    );
                }
            }
            for (i, permission) in program.permissions.iter().enumerate() {
                if !asks(permission) {
                    fail(
                        &[Key("programs"), Key(&name.0), Key("permissions"), Index(i)],
                        format!(
                            "program {name} narrows itself to {permission}, which the bundle \
                             does not ask for in permissions"
                        ),
                    );
                }
            }
        }

        // Commands and services run programs it has, under names of their
        // own.
        for (i, command) in self.commands.iter().enumerate() {
            if self.commands[..i].iter().any(|c| c.name == command.name) {
                fail(
                    &[Key("commands"), Index(i)],
                    format!("command {} is named twice", command.name),
                );
            }
            if self.programs.get(&command.program).is_none() {
                fail(
                    &[Key("commands"), Index(i), Key("program")],
                    format!(
                        "command {} runs {}, which programs does not name",
                        command.name, command.program
                    ),
                );
            }
        }
        // A terminal finds the app by a command that runs in its sandbox.
        if self.terminal && !self.commands.iter().any(|c| c.runs_with == RunsWith::Sandbox) {
            fail(
                &[Key("terminal")],
                "terminal needs a command that runs in the sandbox, by which a terminal \
                 finds the app"
                    .into(),
            );
        }
        // The sockets Spark makes and holds for the services, by their names.
        let made: Vec<&str> = self
            .services
            .iter()
            .flat_map(|svc| svc.sockets.iter())
            .filter_map(|socket| socket.path.as_deref())
            .collect();
        let listen = if failed.contains(&"network.listen") {
            None
        } else {
            Some(self.permissions.get("network.listen").map_or(&[][..], |r| r.ports.as_slice()))
        };
        for (i, svc) in self.services.iter().enumerate() {
            if self.services[..i].iter().any(|s| s.name == svc.name) {
                fail(&[Key("services"), Index(i)], format!("service {} is named twice", svc.name));
            }
            if self.programs.get(&svc.program).is_none() {
                fail(
                    &[Key("services"), Index(i), Key("program")],
                    format!(
                        "service {} runs {}, which programs does not name",
                        svc.name, svc.program
                    ),
                );
            }
            if svc.account.is_none() && check_account(&svc.name.0).is_err() {
                fail(
                    &[Key("services"), Index(i), Key("name")],
                    format!(
                        "service {} runs as an account of its name unless it names one, and \
                         {} cannot be an account's: add \"account\", such as \"{}\"",
                        svc.name,
                        svc.name,
                        account_like(&svc.name.0)
                    ),
                );
            }
            if svc.start == Start::OnConnection && svc.sockets.is_empty() {
                fail(
                    &[Key("services"), Index(i), Key("start")],
                    format!(
                        "service {} starts on a connection, but its sockets names none to wait \
                         on",
                        svc.name
                    ),
                );
            }
            svc.check_sockets(i, listen, &mut fail);
            if let Some(stop) = &svc.stop
                && let Some(timeout) = stop.timeout
                && !(1..=service::STOP_TIMEOUT_MAX).contains(&timeout)
            {
                fail(
                    &[Key("services"), Index(i), Key("stop"), Key("timeout")],
                    format!(
                        "service {}'s stop.timeout is from 1 to {} seconds, not {timeout}",
                        svc.name,
                        service::STOP_TIMEOUT_MAX
                    ),
                );
            }
            if let Some(backup) = &svc.backup
                && let Err(why) = backup.check(&self.programs)
            {
                fail(
                    &[Key("services"), Index(i), Key("backup")],
                    format!("service {}'s backup {why}", svc.name),
                );
            }
            for (j, need) in svc.needs.iter().enumerate() {
                if svc.needs[..j].contains(need) {
                    fail(
                        &[Key("services"), Index(i), Key("needs"), Index(j)],
                        format!("service {} needs {need} twice", svc.name),
                    );
                }
            }
            if let Some(health) = &svc.health {
                let at = [Key("services"), Index(i), Key("health")];
                // Spark takes connections at the sockets it holds before the
                // service runs, so only one the service makes itself tells
                // that it works (ADRs 0386 and 0477).
                if let Some(socket) = &health.socket
                    && made.contains(&socket.0.as_str())
                {
                    fail(
                        &at,
                        format!(
                            "service {} is checked through the socket {socket}, which Spark \
                             holds and so answers before the service does: check through a \
                             socket the service makes itself, or with health.command",
                            svc.name
                        ),
                    );
                }
                if health.socket.is_none() && health.command.is_none() {
                    fail(&at, format!("service {}'s health names a socket or a command", svc.name));
                }
                if let Some(command) = &health.command
                    && let Err(why) = command.check(&self.programs)
                {
                    fail(&at, format!("service {}'s health.command {why}", svc.name));
                }
            }
            for (at, why) in svc.graph_mistakes() {
                fail(&[Key("services"), Index(i), Key(at)], format!("service {}: {why}", svc.name));
            }
            if let Some(timer) = &svc.timer
                && let Err(why) = timer.check()
            {
                fail(
                    &[Key("services"), Index(i), Key("timer")],
                    format!("service {}'s timer: {why}", svc.name),
                );
            }
        }
        for (i, provide) in self.provides.iter().enumerate() {
            let same = |p: &Provide| p.socket == provide.socket && p.interface == provide.interface;
            if self.provides[..i].iter().any(same) {
                fail(&[Key("provides"), Index(i)], "provides names it twice".into());
            }
            if let Some(socket) = &provide.socket
                && !made.contains(&socket.0.as_str())
            {
                fail(
                    &[Key("provides"), Index(i), Key("socket")],
                    format!(
                        "provides offers the socket {socket}, which no service's sockets makes \
                         as a path: add `{{\"path\": \"{socket}\"}}` to the sockets of the \
                         service that listens on it"
                    ),
                );
            }
            // A socket offered to the publisher's bundles or to those
            // approved has a group of its own, its service's account's
            // name and `-socket` (ADR 0477), which is a name as any
            // account's: at most 32 characters.
            let maker = provide.socket.as_ref().and_then(|socket| {
                self.services.iter().find(|svc| {
                    svc.sockets.iter().any(|s| s.path.as_deref() == Some(socket.0.as_str()))
                })
            });
            if let Some(svc) = maker
                && matches!(provide.to, To::Publisher | To::Approved)
            {
                let account = svc.account.as_ref().map_or(svc.name.0.as_str(), |a| a.0.as_str());
                if account.len() > SOCKET_GROUP_ACCOUNT_MAX {
                    fail(
                        &[Key("provides"), Index(i), Key("to")],
                        format!(
                            "provides offers a socket of the account {account} to {}, which \
                             gives it the group {account}-socket: that account's name has at \
                             most {SOCKET_GROUP_ACCOUNT_MAX} characters, for the group's to fit \
                             in 32; give service {} a shorter `account`",
                            provide.to, svc.name
                        ),
                    );
                }
            }
        }

        for (i, used) in self.uses.iter().enumerate() {
            if self.uses[..i]
                .iter()
                .any(|u| u.interface == used.interface && u.socket == used.socket)
            {
                fail(&[Key("uses"), Index(i)], format!("uses names {} twice", used.what()));
            }
        }

        // The license, and the source a GNU license needs.
        let ids = spdx::check(&self.license.0).unwrap_or_default();
        if self.source.is_none()
            && let Some(gnu) = ids.iter().find(|id| spdx::needs_source(id))
        {
            fail(
                &[Key("license")],
                format!(
                    "a bundle under {gnu} links to its exact source: add \"source\", such as \
                     \"https://example.org/source/app-1.0.tar.xz\""
                ),
            );
        }
        if let Some(icon) = &self.icon
            && !icon.0.rsplit_once('.').is_some_and(|(_, ext)| {
                ICON_EXTENSIONS.iter().any(|known| ext.eq_ignore_ascii_case(known))
            })
        {
            fail(
                &[Key("icon")],
                format!("icon is an SVG or PNG file in the bundle, not {}", icon.0),
            );
        }

        // Translations explain only what it asks for.
        for (language, translation) in self.translations.iter() {
            for (permission, _) in translation.why.iter() {
                if !asks(permission) {
                    fail(
                        &[Key("translations"), Key(&language.0), Key("why"), Key(permission)],
                        format!(
                            "the {language} translation explains {permission}, which the bundle \
                             does not ask for"
                        ),
                    );
                }
            }
        }
        errors
    }

    /// What `bundle check` points out without refusing it.
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        for (name, request) in self.permissions.iter() {
            if request.why.is_none() {
                notes.push(format!(
                    "{name} has no `why`: people see only the system's words for it, not why \
                     {} asks",
                    self.name
                ));
            }
        }
        notes
    }
}

/// The manifest's object, read field by field: an unknown field is an
/// error, an `x-` field and `$schema` are skipped, and each field is
/// written once. A missing field is said without a line, which the end
/// of the object would be.
enum Top {
    /// The manifest, and each permission whose fields were wrong for it,
    /// with why: left out of the manifest, and said with its line.
    Whole(Box<Manifest>, Vec<(String, String)>),
    Missing(&'static str),
}

impl<'de> Deserialize<'de> for Top {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Top, D::Error> {
        struct Fields;

        impl<'de> Visitor<'de> for Fields {
            type Value = Top;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object, the manifest")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Top, A::Error> {
                let mut seen = BTreeSet::new();
                let mut manifest_version = None;
                let mut runtime = None;
                let mut id = None;
                let mut short_name = None;
                let mut name = None;
                let mut summary = None;
                let mut description = None;
                let mut version = None;
                let mut line = None;
                let mut line_files = None;
                let mut add_ons = None;
                let mut publisher = None;
                let mut license = None;
                let mut source = None;
                let mut homepage = None;
                let mut support = None;
                let mut icon = None;
                let mut requires_os = None;
                let mut architectures = None;
                let mut programs = None;
                let mut commands = None;
                let mut terminal = false;
                let mut services = None;
                let mut permissions = None;
                let mut data = None;
                let mut arguments_reach_data = false;
                let mut provides = None;
                let mut uses = None;
                let mut actions = None;
                let mut entries = None;
                let mut update = None;
                let mut translations = None;
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(de::Error::custom(format!("{key} is written twice")));
                    }
                    match key.as_str() {
                        "manifest_version" => manifest_version = Some(map.next_value::<u32>()?),
                        "$schema" => {
                            map.next_value::<String>()?;
                        }
                        x if x.starts_with("x-") => {
                            map.next_value::<IgnoredAny>()?;
                        }
                        "id" => id = Some(map.next_value()?),
                        "short_name" => short_name = Some(map.next_value()?),
                        "name" => name = Some(map.next_value()?),
                        "summary" => summary = Some(map.next_value()?),
                        "description" => description = Some(map.next_value()?),
                        "version" => version = Some(map.next_value()?),
                        "line" => line = Some(map.next_value()?),
                        "line_files" => line_files = Some(map.next_value()?),
                        "add_ons" => add_ons = Some(map.next_value()?),
                        "publisher" => publisher = Some(map.next_value()?),
                        "license" => license = Some(map.next_value()?),
                        "source" => source = Some(map.next_value()?),
                        "homepage" => homepage = Some(map.next_value()?),
                        "support" => support = Some(map.next_value()?),
                        "icon" => icon = Some(map.next_value()?),
                        "requires_os" => requires_os = Some(map.next_value()?),
                        "architectures" => architectures = Some(map.next_value()?),
                        "runtime" => runtime = Some(map.next_value()?),
                        "programs" => programs = Some(map.next_value()?),
                        "commands" => commands = Some(map.next_value()?),
                        "terminal" => terminal = map.next_value()?,
                        "services" => services = Some(map.next_value()?),
                        "permissions" => permissions = Some(map.next_value::<RawPermissions>()?),
                        "data" => data = Some(map.next_value()?),
                        "provides" => provides = Some(map.next_value()?),
                        "arguments_reach_data" => arguments_reach_data = map.next_value()?,
                        "uses" => uses = Some(map.next_value()?),
                        "actions" => actions = Some(map.next_value()?),
                        "entries" => entries = Some(map.next_value()?),
                        "update" => update = Some(map.next_value()?),
                        "translations" => translations = Some(map.next_value()?),
                        reserved if RESERVED.contains(&reserved) => {
                            return Err(de::Error::custom(format!(
                                "{reserved} comes in a later manifest version: version \
                                 {VERSION} reserves its name"
                            )));
                        }
                        other => {
                            return Err(de::Error::custom(format!(
                                "{other} is not a field of a manifest; manifest.json(5) lists \
                                 them, and a vendor's own fields start with x-"
                            )));
                        }
                    }
                }
                let (Some(id), Some(name), Some(summary), Some(version), Some(publisher)) =
                    (id, name, summary, version, publisher)
                else {
                    return Ok(Top::Missing(missing(&seen)));
                };
                let (Some(license), Some(requires_os), Some(architectures), Some(programs)) =
                    (license, requires_os, architectures, programs)
                else {
                    return Ok(Top::Missing(missing(&seen)));
                };
                let Some(manifest_version) = manifest_version else {
                    return Ok(Top::Missing("manifest_version"));
                };
                let mut asked = Vec::new();
                let mut wrong = Vec::new();
                for (name, raw) in permissions.into_iter().flat_map(|p| p.0) {
                    let takes = permissions::find(&name).map_or(Takes::Nothing, |p| p.takes);
                    match request(&name, takes, raw) {
                        Ok(request) => asked.push((name, request)),
                        Err(why) => wrong.push((name, why)),
                    }
                }
                Ok(Top::Whole(
                    Box::new(Manifest {
                        manifest_version,
                        id,
                        short_name,
                        name,
                        summary,
                        description,
                        version,
                        line,
                        line_files: line_files.unwrap_or_default(),
                        add_ons,
                        publisher,
                        license,
                        source,
                        homepage,
                        support,
                        icon,
                        requires_os,
                        architectures,
                        runtime: runtime.unwrap_or(Runtime::Native),
                        programs,
                        commands: commands.unwrap_or_default(),
                        terminal,
                        services: services.unwrap_or_default(),
                        permissions: Permissions(asked),
                        data: data.unwrap_or_default(),
                        arguments_reach_data,
                        provides: provides.unwrap_or_default(),
                        uses: uses.unwrap_or_default(),
                        actions,
                        entries,
                        update,
                        translations: translations.unwrap_or_default(),
                    }),
                    wrong,
                ))
            }
        }

        d.deserialize_map(Fields)
    }
}

/// The first field [`REQUIRED`] names that `seen` lacks.
fn missing(seen: &BTreeSet<String>) -> &'static str {
    REQUIRED.iter().find(|key| !seen.contains(**key)).copied().unwrap_or("manifest_version")
}

/// An object whose members' names are `K`, each once, in the order
/// written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map<K, V>(pub Vec<(K, V)>);

impl<K, V> Default for Map<K, V> {
    fn default() -> Self {
        Map(Vec::new())
    }
}

impl<K: PartialEq, V> Map<K, V> {
    /// The value of member `key`.
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: PartialEq<Q>,
        Q: ?Sized,
    {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The members, in the order written.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.0.iter().map(|(k, v)| (k, v))
    }

    /// How many members it has.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'de, K, V> Deserialize<'de> for Map<K, V>
where
    K: DeserializeOwned + PartialEq + fmt::Display,
    V: DeserializeOwned,
{
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Members<K, V>(PhantomData<(K, V)>);

        impl<'de, K, V> Visitor<'de> for Members<K, V>
        where
            K: DeserializeOwned + PartialEq + fmt::Display,
            V: DeserializeOwned,
        {
            type Value = Map<K, V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Map<K, V>, A::Error> {
                let mut members: Vec<(K, V)> = Vec::new();
                while let Some(key) = map.next_key::<K>()? {
                    if members.iter().any(|(k, _)| *k == key) {
                        return Err(de::Error::custom(format!("{key} is written twice")));
                    }
                    let value = map.next_value()?;
                    members.push((key, value));
                }
                Ok(Map(members))
            }
        }

        d.deserialize_map(Members(PhantomData))
    }
}

#[cfg(feature = "schema")]
impl<K: JsonSchema, V: JsonSchema> JsonSchema for Map<K, V> {
    fn schema_name() -> Cow<'static, str> {
        format!("Map_of_{}", V::schema_name()).into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let names = generator.subschema_for::<K>();
        let values = generator.subschema_for::<V>();
        json_schema!({"type": "object", "propertyNames": names, "additionalProperties": values})
    }
}

/// Defines a text field's type, which checks what it holds as it is read
/// with `check`, and whose schema is a string described by `what`, with
/// `pattern` when one is given.
macro_rules! text {
    ($(#[$doc:meta])* $name:ident, $what:literal, $(@pattern $pattern:literal,)? $check:expr) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(pub String);

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<$name, D::Error> {
                let text = String::deserialize(d)?;
                let check: fn(&str) -> Result<(), String> = $check;
                check(&text).map_err(de::Error::custom)?;
                Ok($name(text))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<String> for $name {
            fn eq(&self, other: &String) -> bool {
                self.0 == *other
            }
        }

        #[cfg(feature = "schema")]
        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                #[allow(unused_mut, reason = "a text without a pattern changes nothing")]
                let mut schema = json_schema!({"type": "string", "description": $what});
                $(schema.insert("pattern".into(), $pattern.into());)?
                schema
            }
        }
    };
}

text!(
    /// A bundle's ID: reverse DNS, lowercase, such as `org.nginx.nginx`.
    Id,
    "Reverse DNS, lowercase, such as org.nginx.nginx",
    @pattern "^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$",
    check_id
);

text!(
    /// One line of text, as people read it: not empty, and at most 200
    /// characters.
    Line,
    "One line of text, at most 200 characters",
    @pattern "^[^\\n\\r]{1,200}$",
    |text| check_line(text, LINE_MAX)
);

text!(
    /// Text of paragraphs, at most 4000 characters.
    Text,
    "Text, in paragraphs, at most 4000 characters",
    check_text
);

text!(
    /// A version of the bundle: numbers between dots, such as `17.2` or
    /// `1.27.3`, with a `-` pre-release and `+` metadata as semantic
    /// versioning has them, and last, for a rebuild of the same version,
    /// a build number from `_2` to `_9999` (ADR 0595).
    Version,
    "A version, such as 1.27.3 or 17.2, as semantic versioning writes it; 1.27.3_2 is its second build",
    @pattern "^(0|[1-9][0-9]*)(\\.(0|[1-9][0-9]*)){0,3}(-[0-9A-Za-z.-]+)?(\\+[0-9A-Za-z.-]+)?(_([2-9]|[1-9][0-9]{1,3}))?$",
    check_version
);

text!(
    /// A major version line: numbers between dots, such as `22` or
    /// `3.13`, which the versions of the line start with.
    VersionLine,
    "A major version line: numbers between dots, such as 22 or 3.13",
    @pattern "^(0|[1-9][0-9]*)(\\.(0|[1-9][0-9]*)){0,2}$",
    check_version_line
);

text!(
    /// The name of a file, such as `.nvmrc`: no folder, at most 64
    /// characters.
    FileName,
    "A file's name, such as .nvmrc, without a /",
    @pattern "^[^/]{1,64}$",
    check_file_name
);

text!(
    /// An environment variable's name, such as `NPM_CONFIG_PREFIX`:
    /// capitals, digits and `_`, and none the system sets.
    VariableName,
    "An environment variable's name, such as NPM_CONFIG_PREFIX",
    @pattern "^[A-Z_][A-Z0-9_]{0,63}$",
    check_variable_name
);

text!(
    /// A folder in another, such as `bin`: one to three names between
    /// `/`, none `.` or `..`.
    InnerPath,
    "A folder in another, such as bin: one to three names between /",
    @pattern "^[^/]{1,64}(/[^/]{1,64}){0,2}$",
    check_inner_path
);

text!(
    /// Where problems are reported: an email address, such as
    /// `bugs@example.org`, or a web address, `https://`.
    Support,
    "An email address, such as bugs@example.org, or a web address, https://",
    check_support
);

text!(
    /// A feed's web address, `https://` or `http://`: what it serves is
    /// signed, as a catalog's is (ADR 0390).
    FeedUrl,
    "A web address, starting https:// or http://",
    @pattern "^https?://[^\\s]+$",
    check_feed_url
);

text!(
    /// A web address, `https://`.
    Url,
    "A web address, starting https://",
    @pattern "^https://[^\\s]+$",
    check_url
);

text!(
    /// A license, as an SPDX expression such as `MIT OR Apache-2.0`.
    License,
    "An SPDX license expression, such as MIT or GPL-2.0-only",
    |text| spdx::check(text).map(|_| ())
);

text!(
    /// A path of a file in the bundle, such as `bin/nginx`.
    BundlePath,
    "A path inside the bundle, such as bin/nginx",
    @pattern "^[^/\\\\][^\\\\]*$",
    check_bundle_path
);

text!(
    /// The name of a program, command or socket: letters, digits, `.`,
    /// `_`, `+` and `-`, starting with a letter or digit.
    Name,
    "A name of letters, digits, '.', '_', '+' and '-', starting with a letter or digit",
    @pattern "^[A-Za-z0-9][A-Za-z0-9._+-]{0,63}$",
    |text| check_name(text, "a name")
);

text!(
    /// A service's name, as service files have them.
    ServiceName,
    "A service's name: letters, digits, '-', '_' and '.'",
    @pattern "^[A-Za-z0-9_][A-Za-z0-9_.-]*$",
    service::check_name
);

text!(
    /// An account's name, as Debian's: lowercase letters, digits, `_`,
    /// `-` and `.`, starting with a letter or `_`.
    Account,
    "An account's name: lowercase letters, digits, '_', '-' and '.', up to 32",
    @pattern "^[a-z_][a-z0-9_.-]{0,31}$",
    check_account
);

text!(
    /// An interface's name and major version, such as
    /// `dukovo.certificates/1`.
    Interface,
    "An interface's name and major version, such as dukovo.certificates/1",
    @pattern "^[a-z0-9][a-z0-9.-]*/[1-9][0-9]*$",
    check_interface
);

text!(
    /// A socket another bundle offers: its ID and the socket's name, such
    /// as `org.php.php-fpm/fpm`.
    SocketRef,
    "A socket's provider ID and its name, such as org.php.php-fpm/fpm",
    check_socket_ref
);

text!(
    /// A language, as a BCP 47 tag such as `de` or `pt-BR`.
    Language,
    "A language, as a BCP 47 tag such as de or pt-BR",
    @pattern "^[a-z]{2,3}(-[A-Za-z0-9]{2,8})*$",
    check_language
);

text!(
    /// A minisign public key, as `minisign -G` writes it.
    PublicKey,
    "A minisign public key, as minisign -G writes it",
    @pattern "^RW[A-Za-z0-9+/]{54}$",
    check_public_key
);

text!(
    /// The name of a secret, as service files have them.
    SecretName,
    "A secret's name",
    service::check_secret
);

/// Checks a bundle's ID: reverse DNS, lowercase, such as
/// `org.nginx.nginx`.
pub fn check_id(id: &str) -> Result<(), String> {
    let labels: Vec<&str> = id.split('.').collect();
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if id.len() <= 255 && labels.len() >= 2 && labels.iter().all(|l| label_ok(l)) {
        Ok(())
    } else {
        Err(format!(
            "id is a reverse DNS name in lowercase, such as org.example.app, from a domain its \
             publisher holds; not `{}`",
            id.escape_debug()
        ))
    }
}

fn check_line(text: &str, max: usize) -> Result<(), String> {
    if text.trim().is_empty() {
        Err("this text is empty: write it, or leave the field out where it may be".into())
    } else if text.chars().any(char::is_control) {
        Err(format!("`{}` is one line, without control characters", text.escape_debug()))
    } else if text.chars().count() > max {
        // Only the start, so that a text of a megabyte is not printed whole.
        let start: String = text.chars().take(max.min(60)).collect();
        let cut = if start.len() < text.len() { "..." } else { "" };
        Err(format!("`{start}{cut}` is longer than {max} characters"))
    } else {
        Ok(())
    }
}

fn check_text(text: &str) -> Result<(), String> {
    if text.chars().any(|c| c.is_control() && c != '\n') {
        Err("it holds a control character other than a line's end".into())
    } else if text.chars().count() > 4000 {
        Err("it is longer than 4000 characters".into())
    } else {
        Ok(())
    }
}

/// Checks a bundle's version: one to four numbers between dots, a
/// pre-release after `-` and metadata after `+` as semantic versioning
/// writes them, and last, for a rebuild, a build number from `_2` to
/// `_9999` (ADR 0595).
///
/// # Errors
///
/// When `version` is none of that, saying what a version is.
pub fn check_version(version: &str) -> Result<(), String> {
    let (release, _) = split_build(version);
    let (rest, metadata) = release.split_once('+').map_or((release, None), |(a, b)| (a, Some(b)));
    let (core, pre) = rest.split_once('-').map_or((rest, None), |(a, b)| (a, Some(b)));
    let tag_ok = |tag: &str| {
        !tag.is_empty()
            && tag.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
    };
    let number_ok = |n: &str| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    };
    let parts: Vec<&str> = core.split('.').collect();
    if (1..=4).contains(&parts.len())
        && parts.iter().all(|n| number_ok(n))
        && pre.is_none_or(tag_ok)
        && metadata.is_none_or(tag_ok)
    {
        Ok(())
    } else {
        Err(format!(
            "version is numbers between dots, such as 1.27.3 or 17.2, perhaps with a -beta.1 \
             and +metadata as semantic versioning has them, and last a build number from _2 to \
             _9999 for a rebuild of the same version; not `{}`",
            version.escape_debug()
        ))
    }
}

/// The numbers of `text`, numbers between dots without a leading zero,
/// or `None`.
fn numbers(text: &str) -> Option<Vec<u64>> {
    let number_ok = |n: &str| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    };
    text.split('.').map(|n| if number_ok(n) { n.parse().ok() } else { None }).collect()
}

/// Checks a version line: one to three numbers between dots.
pub fn check_version_line(line: &str) -> Result<(), String> {
    match numbers(line) {
        Some(n) if (1..=3).contains(&n.len()) => Ok(()),
        _ => Err(format!(
            "line is a major version line, one to three numbers between dots such as 22 or \
             3.13; not `{}`",
            line.escape_debug()
        )),
    }
}

/// Whether `version` is of `line`: its numbers start with the line's,
/// whatever its build.
#[must_use]
pub fn in_line(version: &str, line: &str) -> bool {
    let core = split_build(version).0.split(['-', '+']).next().unwrap_or_default();
    match (numbers(core), numbers(line)) {
        (Some(v), Some(l)) => v.starts_with(&l),
        _ => false,
    }
}

fn check_file_name(name: &str) -> Result<(), String> {
    let fits = (1..=64).contains(&name.chars().count())
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.chars().any(char::is_control);
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a file's name: 1 to 64 characters, without a / or control characters",
            name.escape_debug()
        ))
    }
}

/// The variables the system sets or reads itself, which `add_ons` may
/// not name.
const SYSTEM_VARIABLES: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TERM",
    "TZ",
    "LANG",
    "PWD",
    "OLDPWD",
    "IFS",
    "ENV",
    "BASH_ENV",
    "TMPDIR",
    "BUNDLE_LINES",
];

/// The variable that names the lines an add-on's command runs on
/// (ADR 0388): full IDs between spaces.
pub const BUNDLE_LINES: &str = "BUNDLE_LINES";

fn check_variable_name(name: &str) -> Result<(), String> {
    let shaped = (1..=64).contains(&name.len())
        && name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_uppercase() || b == b'_' || (i > 0 && b.is_ascii_digit()));
    if !shaped {
        return Err(format!(
            "`{}` is not a variable's name: capitals, digits and _, at most 64, not starting \
             with a digit",
            name.escape_debug()
        ));
    }
    if SYSTEM_VARIABLES.contains(&name) || name.starts_with("LC_") || name.starts_with("LD_") {
        return Err(format!("{name} is the system's to set"));
    }
    Ok(())
}

fn check_inner_path(path: &str) -> Result<(), String> {
    let parts: Vec<&str> = path.split('/').collect();
    let fits = (1..=3).contains(&parts.len())
        && parts.iter().all(|p| check_file_name(p).is_ok() && *p != "." && *p != "..");
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a folder in another: one to three names between /, none . or ..",
            path.escape_debug()
        ))
    }
}

/// The full ID of a bundle of ID `id` and line `line`: `ID@LINE`, or the
/// ID when it has no line (ADR 0387).
#[must_use]
pub fn full_id(id: &str, line: Option<&str>) -> String {
    match line {
        Some(line) => format!("{id}@{line}"),
        None => id.into(),
    }
}

/// A full ID's ID and line, each checked.
pub fn split_full_id(full: &str) -> Result<(&str, Option<&str>), String> {
    match full.split_once('@') {
        Some((id, line)) => {
            check_id(id)?;
            check_version_line(line)?;
            Ok((id, Some(line)))
        }
        None => check_id(full).map(|()| (full, None)),
    }
}

/// Checks a full ID: an ID, perhaps with `@` and a line.
pub fn check_full_id(full: &str) -> Result<(), String> {
    split_full_id(full).map(|_| ())
}

/// What the ID of an app that runs from its developer's folder ends in,
/// behind the ID in its manifest (ADR 1244). No bundle that is installed has
/// such an ID.
pub const DEVELOPED: &str = ".dev";

/// What stands behind the name of an app that runs from its developer's
/// folder, wherever a person meets it, so that nobody takes it for the
/// installed one.
pub const DEVELOPING: &str = " (developing)";

/// What an app that runs from a folder is to the person who runs it, which
/// the end of its ID says (ADR 1244). Two apps of two IDs share neither data
/// nor permissions, so the person's own build and a package that somebody
/// else signed have an ending each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FromFolder {
    /// The build of its developer, who runs it.
    Build,
    /// A package that somebody else signed, or nobody, which a developer
    /// tries.
    Package,
}

impl FromFolder {
    /// What the ID ends in, behind the ID in the manifest. No bundle that is
    /// installed has such an ID.
    #[must_use]
    pub const fn ending(self) -> &'static str {
        match self {
            FromFolder::Build => DEVELOPED,
            FromFolder::Package => ".dev-package",
        }
    }

    /// What stands behind the app's name wherever a person meets it.
    #[must_use]
    pub const fn mark(self) -> &'static str {
        match self {
            FromFolder::Build => DEVELOPING,
            FromFolder::Package => " (package)",
        }
    }

    /// The ID in the manifest of the app of the ID `id`, which has no line,
    /// and what the app is; none for one that does not run from a folder.
    #[must_use]
    pub fn split(id: &str) -> Option<(&str, FromFolder)> {
        [FromFolder::Build, FromFolder::Package]
            .into_iter()
            .find_map(|what| Some((id.strip_suffix(what.ending())?, what)))
    }

    /// What the app of the full ID `full` is; none for one that does not run
    /// from a folder.
    #[must_use]
    pub fn of(full: &str) -> Option<FromFolder> {
        let id = full.split_once('@').map_or(full, |(id, _)| id);
        FromFolder::split(id).map(|(_, what)| what)
    }
}

/// Whether the full ID `full` is of an app that runs from a folder.
pub fn is_developed(full: &str) -> bool {
    FromFolder::of(full).is_some()
}

/// What the app of the full ID `full` is called, in `most` bytes, where
/// nothing but its ID is known: the last part of the ID in its manifest, as
/// `notes` of `org.example.notes`, or that whole ID if the part is empty,
/// with the mark of an app that runs from a folder.
#[must_use]
pub fn name_by_id(full: &str, most: usize) -> String {
    let id = full.split_once('@').map_or(full, |(id, _)| id);
    let (id, mark) = FromFolder::split(id).map_or((id, ""), |(id, what)| (id, what.mark()));
    let name = id.rsplit('.').next().filter(|last| !last.is_empty()).unwrap_or(id);
    let room = name.floor_char_boundary(most.saturating_sub(mark.len()));
    format!("{}{mark}", &name[..room])
}

/// What stands between an app's ID and the number of its maker in a name of
/// [`said_of`]. No ID has it.
const MAKER: char = '~';

/// The name by which a program keeps what a person said of the app `id`, whose
/// full ID may have a line: its ID alone for the first maker that the ID had on
/// this computer, and with the number of the maker behind it for another, as
/// `org.example.chat~2` (ADR 1291). `maker` counts from 0, as bundled(8) says
/// it. So the app of another key with the ID of a removed one finds nothing
/// that was said of that one, and the app of the first key that comes back
/// finds it again.
#[must_use]
pub fn said_of(id: &str, maker: u32) -> String {
    match maker {
        0 => id.into(),
        later => format!("{id}{MAKER}{}", u64::from(later) + 1),
    }
}

/// The app's ID in `name`, a name of [`said_of`]. Whose the name is it leaves
/// out, so it is for words that people read and never for what an app may.
#[must_use]
pub fn id_said(name: &str) -> &str {
    name.split_once(MAKER).map_or(name, |(id, _)| id)
}

/// Checks a name of [`said_of`] for an app without a line.
///
/// # Errors
///
/// When it is none, saying what is wrong.
pub fn check_said(name: &str) -> Result<(), String> {
    let Some((id, maker)) = name.split_once(MAKER) else { return check_id(name) };
    let number = maker.parse::<u64>().ok().filter(|number| *number >= 2);
    if number.is_none_or(|number| number.to_string() != maker) {
        return Err(format!("{maker:?} is not the number of a later maker"));
    }
    check_id(id)
}

/// What a project's file asks for of the lines `lines`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// This one of them.
    Line(String),
    /// A version none of them is or holds.
    Missing(String),
    /// Nothing a line answers, such as `lts/iron` or `system`.
    Nothing,
}

/// What `text`, a project's `.nvmrc` or the like, asks for of the lines
/// `lines`: its first word, a `v` before it dropped, is a version or a
/// line. A line it is of, or one of it, answers: of several, the newest,
/// so that `3` takes 3.13 before 3.12.
#[must_use]
pub fn wished_line(text: &str, lines: &[&str]) -> Wish {
    let Some(word) = text.split_whitespace().next() else { return Wish::Nothing };
    let word = word.strip_prefix(['v', 'V']).unwrap_or(word);
    let core = word.split(['-', '+']).next().unwrap_or_default();
    let Some(wanted) = numbers(core) else { return Wish::Nothing };
    let best = lines
        .iter()
        .filter_map(|line| numbers(line).map(|n| (*line, n)))
        .filter(|(_, n)| wanted.starts_with(n) || n.starts_with(&wanted))
        .max_by(|a, b| a.1.cmp(&b.1));
    match best {
        Some((line, _)) => Wish::Line(line.into()),
        None => Wish::Missing(core.into()),
    }
}

fn check_support(support: &str) -> Result<(), String> {
    if support.starts_with("https://") {
        return check_url(support);
    }
    let (local, domain) = support.split_once('@').unwrap_or_default();
    let local_ok = (1..=64).contains(&local.len())
        && local.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b))
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..");
    let domain_ok = (3..=253).contains(&domain.len())
        && domain.contains('.')
        && domain.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !part.starts_with('-')
                && !part.ends_with('-')
        });
    if local_ok && domain_ok {
        Ok(())
    } else {
        Err(format!(
            "`{}` is neither an email address, such as bugs@example.org, nor a web address, \
             https://",
            support.escape_debug()
        ))
    }
}

fn check_feed_url(url: &str) -> Result<(), String> {
    match url.strip_prefix("http://") {
        Some(rest) => check_url(&format!("https://{rest}")),
        None => check_url(url),
    }
    .map_err(|_| {
        format!("`{}` is not a web address starting https:// or http://", url.escape_debug())
    })
}

fn check_url(url: &str) -> Result<(), String> {
    match url.strip_prefix("https://") {
        Some(rest)
            if !rest.is_empty() && !rest.chars().any(|c| c.is_whitespace() || c.is_control()) =>
        {
            Ok(())
        }
        _ => Err(format!("`{}` is not a web address starting https://", url.escape_debug())),
    }
}

/// Checks that `path` names a file inside a bundle: relative, without `.`,
/// `..`, empty parts, backslashes or control characters, so that it cannot
/// climb out of the folder a bundle is unpacked into.
pub fn check_bundle_path(path: &str) -> Result<(), String> {
    let fits = !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a path in the bundle: write one such as bin/app, without a / first, \
             `.`, `..`, `//`, `\\` or control characters",
            path.escape_debug()
        ))
    }
}

/// Checks the name of a program, command or socket, as [`Name`] does.
pub fn check_command_name(name: &str) -> Result<(), String> {
    check_name(name, "a name")
}

fn check_name(name: &str, what: &str) -> Result<(), String> {
    let fits = (1..=64).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        && name.as_bytes()[0].is_ascii_alphanumeric();
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not {what}: it has 1 to 64 letters, digits, `.`, `_`, `+` and `-`, and \
             starts with a letter or a digit",
            name.escape_debug()
        ))
    }
}

/// `name` as an account's name may be: lowercase, with what an account's
/// name cannot hold left out.
fn account_like(name: &str) -> String {
    let lower: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "_-.".contains(*c))
        .map(|c| c.to_ascii_lowercase())
        .take(32)
        .collect();
    match lower.chars().next() {
        Some(c) if c.is_ascii_lowercase() || c == '_' => lower,
        _ => format!("_{}", &lower[..lower.len().min(31)]),
    }
}

fn check_socket_ref(text: &str) -> Result<(), String> {
    let fits = text.split_once('/').is_some_and(|(id, name)| {
        check_id(id).is_ok() && check_name(name, "a socket's name").is_ok()
    });
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a socket: write its provider's ID and its name, such as \
             org.php.php-fpm/fpm",
            text.escape_debug()
        ))
    }
}

fn check_interface(text: &str) -> Result<(), String> {
    let fits = text.split_once('/').is_some_and(|(name, major)| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b))
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && !major.is_empty()
            && !major.starts_with('0')
            && major.bytes().all(|b| b.is_ascii_digit())
    });
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not an interface: write its name and major version, such as \
             dukovo.certificates/1",
            text.escape_debug()
        ))
    }
}

fn check_language(tag: &str) -> Result<(), String> {
    let mut parts = tag.split('-');
    let first = parts.next().unwrap_or("");
    let fits = (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts
            .all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    if fits {
        Ok(())
    } else {
        Err(format!("`{}` is not a language tag such as de or pt-BR", tag.escape_debug()))
    }
}

/// The bytes base64 `text` holds, if it is base64.
fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let text = text.trim_end_matches('=');
    let mut out = Vec::new();
    let (mut bits, mut acc) = (0u32, 0u32);
    for b in text.bytes() {
        acc = (acc << 6) | u32::from(value(b)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn check_public_key(key: &str) -> Result<(), String> {
    // minisign: "Ed", an 8-byte key ID and the 32-byte Ed25519 key.
    match base64(key) {
        Some(bytes) if bytes.len() == 42 && bytes.starts_with(b"Ed") => Ok(()),
        _ => Err(format!(
            "`{}` is not a minisign public key: it is the line after the comment in the .pub \
             file minisign -G writes, starting RW",
            key.escape_debug()
        )),
    }
}

/// The longest name of the account of a service that offers a socket
/// with a group of its own: the group is the name and `-socket`, and a
/// name has at most 32 characters (accounts' NAME_MAX).
pub const SOCKET_GROUP_ACCOUNT_MAX: usize = 32 - "-socket".len();

/// Defines a field that holds one of a few words.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident, $field:literal, [$($(#[$vdoc:meta])* $variant:ident = $word:literal),+ $(,)?]) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$vdoc])* $variant),+
        }

        impl $name {
            /// The words a manifest writes them with.
            pub const WORDS: &[&str] = &[$($word),+];
            const ALL: &[$name] = &[$($name::$variant),+];

            /// The word a manifest writes it with.
            pub fn word(self) -> &'static str {
                Self::WORDS[Self::ALL.iter().position(|v| *v == self).unwrap_or(0)]
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.word())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<$name, D::Error> {
                Ok(Self::ALL[service::word(d, $field, Self::WORDS)?])
            }
        }

        #[cfg(feature = "schema")]
        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({"type": "string", "enum": Self::WORDS})
            }
        }
    };
}

// After the two macros above, which it defines its fields' types with.
pub mod actions;
pub mod adds;
pub mod fonts;
pub mod launchers;
pub mod opens;
pub mod settings;
pub mod skill;
pub mod tested;
pub mod ways;

words!(
    /// An architecture a bundle carries programs for.
    Arch,
    "architectures",
    [
        /// 64-bit x86.
        X86_64 = "x86_64",
        /// 64-bit Arm (Dukovo 1.16).
        Aarch64 = "aarch64",
        /// 64-bit RISC-V (Dukovo 1.17).
        Riscv64 = "riscv64",
        /// WebAssembly (Dukovo 1.9).
        Wasm = "wasm",
    ]
);

/// The permissions a Linux bundle may not ask for yet: a Linux view has no
/// serial ports, and a Linux program does not reach the keyring.
const LINUX_NOT_GIVEN: &[&str] = &["devices.serial", "keyring.shared"];

words!(
    /// What a bundle's programs are built for (ADR 0625).
    Runtime,
    "runtime",
    [
        /// Dukovo: each program is a Dukovo program, as `ob` builds them.
        Native = "native",
        /// Linux: each program is an x86-64 Linux program, which runs in a
        /// Linux view of its own, as `linux run` starts it (ADR 0622).
        Linux = "linux",
    ]
);

words!(
    /// How a command runs.
    RunsWith,
    "runs_with",
    [
        /// In the bundle's sandbox, with what its permissions give.
        Sandbox = "sandbox",
        /// With everything the shell that starts it holds, as a program
        /// of the system's.
        YourAccess = "your-access",
    ]
);

words!(
    /// When a service starts.
    Start,
    "start",
    [
        /// When an administrator enables it.
        WhenEnabled = "when-enabled",
        /// At boot, once it is installed.
        AtBoot = "at-boot",
        /// On the first connection to a socket it provides.
        OnConnection = "on-connection",
    ]
);

words!(
    /// Whether a permission or an interface is needed.
    Need,
    "need",
    [
        /// The bundle does not work without it, and is not installed
        /// without it.
        Required = "required",
        /// The bundle works without it, with less.
        Optional = "optional",
    ]
);

words!(
    /// What a folder permission lets the program do.
    Access,
    "folders",
    [
        /// Read it.
        Read = "read",
        /// Read and change it.
        ReadWrite = "read-write",
    ]
);

words!(
    /// Who may connect to what a bundle provides.
    To,
    "to",
    [
        /// The programs an administrator, or the person, approves.
        Approved = "approved",
        /// Any bundle.
        Anyone = "anyone",
        /// The publisher's other bundles.
        Publisher = "publisher",
        /// The system's programs only.
        System = "system",
    ]
);

/// The first Dukovo release a bundle runs on: `1.0`, or `1.4.1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OsVersion(pub u32, pub u32, pub u32);

impl fmt::Display for OsVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.2 {
            0 => write!(f, "{}.{}", self.0, self.1),
            patch => write!(f, "{}.{}.{patch}", self.0, self.1),
        }
    }
}

impl<'de> Deserialize<'de> for OsVersion {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<OsVersion, D::Error> {
        let text = String::deserialize(d)?;
        let numbers: Option<Vec<u32>> = text
            .split('.')
            .map(|n| if n.bytes().all(|b| b.is_ascii_digit()) { n.parse().ok() } else { None })
            .collect();
        match numbers.as_deref() {
            Some(&[major, minor]) => Ok(OsVersion(major, minor, 0)),
            Some(&[major, minor, patch]) => Ok(OsVersion(major, minor, patch)),
            _ => Err(de::Error::custom(format!(
                "requires_os is a Dukovo release, such as \"1.0\" or \"1.4.1\", not `{}`",
                text.escape_debug()
            ))),
        }
    }
}

#[cfg(feature = "schema")]
impl JsonSchema for OsVersion {
    fn schema_name() -> Cow<'static, str> {
        "OsVersion".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "description": "A Dukovo release, such as 1.0 or 1.4.1",
            "pattern": "^[0-9]+\\.[0-9]+(\\.[0-9]+)?$"
        })
    }
}

/// Who publishes a bundle.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Publisher {
    /// Their name, as people know them.
    pub name: Line,
    /// Their web site.
    #[serde(default)]
    pub url: Option<Url>,
}

/// A program of the bundle.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// Its file for each architecture.
    pub path: Map<Arch, BundlePath>,
    /// The permissions it runs with, if fewer than the bundle's: each one
    /// the bundle asks for.
    #[serde(default)]
    pub permissions: Vec<String>,
}

/// A command the bundle adds to the terminal.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Command {
    /// What people type.
    pub name: Name,
    /// The program it runs.
    pub program: Name,
    /// Whether it runs in the bundle's sandbox or with your access.
    pub runs_with: RunsWith,
}

/// A service the bundle runs: the same settings as a service file
/// (service.toml(5)), with its program by name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Service {
    /// Its name, which `service` takes.
    pub name: ServiceName,
    /// The program it runs.
    pub program: Name,
    /// The arguments after the program's name.
    #[serde(default)]
    pub arguments: Vec<String>,
    /// More of the environment, as names and values.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Map<String, String>"))]
    pub environment: Environment,
    /// The account it runs as, its own; the service's name when left out.
    #[serde(default)]
    pub account: Option<Account>,
    /// When it is started again after it ends.
    #[serde(default, deserialize_with = "service::restart")]
    #[cfg_attr(feature = "schema", schemars(with = "RestartWord"))]
    pub restart: Restart,
    /// What it may use.
    #[serde(default)]
    pub limits: Limits,
    /// The names of the secrets it gets as read-only files.
    #[serde(default, deserialize_with = "service::secret_names")]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<SecretName>"))]
    pub secrets: Vec<String>,
    /// When it starts.
    #[serde(default = "when_enabled")]
    pub start: Start,
    /// The interfaces that must be up before it starts.
    #[serde(default)]
    pub needs: Vec<Interface>,
    /// The services it requires: started first and ready, or it does not
    /// start; it stops when one stops for good (ADR 0470). Each is one of
    /// the bundle's own, or one the system brings.
    #[serde(default)]
    pub requires: Vec<ServiceName>,
    /// The services it wants: started first, but it starts whether or not
    /// they do.
    #[serde(default)]
    pub wants: Vec<ServiceName>,
    /// The services it starts after, when they start too.
    #[serde(default)]
    pub after: Vec<ServiceName>,
    /// The failed starts in a row after which Spark stops trying; 0, the
    /// default, for never.
    #[serde(default)]
    pub give_up_after: u32,
    /// When it is ready, if not once it has started.
    #[serde(default)]
    pub ready: Option<Ready>,
    /// How to tell that it works.
    #[serde(default)]
    pub health: Option<Health>,
    /// The sockets Spark makes and holds for it, as service.toml(5)'s
    /// `[[sockets]]`: a `path` is a name in the bundle's own live folder
    /// (ADR 0477).
    #[serde(default)]
    pub sockets: Vec<service::SocketFile>,
    /// How Spark stops it: service.toml(5)'s `[stop]` (ADR 0477).
    #[serde(default)]
    pub stop: Option<Stop>,
    /// What it runs around backups' snapshots: service.toml(5)'s
    /// `[backup]`, with programs of the bundle by name.
    #[serde(default)]
    pub backup: Option<BackupHooks>,
    /// When timerd starts it, if at set times: service.toml(5)'s
    /// `[timer]` (ADR 0478).
    #[serde(default)]
    pub timer: Option<service::TimerFile>,
    /// Its own log files, which logturn(8) turns over: service.toml(5)'s
    /// `[logs]` (ADR 0478).
    #[serde(default)]
    pub logs: Option<service::LogsFile>,
}

impl Service {
    /// Whether it uses a key of service_version 2 (ADR 0470), which a
    /// release before 1.0 does not read.
    pub fn uses_version_2(&self) -> bool {
        !self.requires.is_empty()
            || !self.wants.is_empty()
            || !self.after.is_empty()
            || self.give_up_after > 0
            || self.ready.is_some()
            || self.health.as_ref().is_some_and(|health| health.command.is_some())
            || self.stop.is_some()
    }
}

/// How Spark stops a bundle's service: service.toml(5)'s `[stop]`
/// (ADR 0477).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// The signal that asks it to stop; SIGTERM when left out.
    #[serde(default, deserialize_with = "service::stop_signal_optional")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<StopSignalWord>"))]
    pub signal: Option<service::Signal>,
    /// The seconds from the signal to ending what is left of it, from 1
    /// to 3600; 5 when left out.
    #[serde(default)]
    pub timeout: Option<u32>,
}

/// `stop.signal`'s words, for the schema.
#[cfg(feature = "schema")]
struct StopSignalWord;

#[cfg(feature = "schema")]
impl JsonSchema for StopSignalWord {
    fn schema_name() -> Cow<'static, str> {
        "StopSignal".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let words: Vec<&str> =
            service::Signal::WORDS.iter().copied().filter(|word| *word != "SIGHUP").collect();
        json_schema!({"type": "string", "enum": words})
    }
}

/// The commands a bundle's service runs around backups' snapshots:
/// service.toml(5)'s `[backup]`, with each program by name (ADR 0463).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BackupHooks {
    /// Run as backup(8) is about to make the snapshots.
    #[serde(default)]
    pub before: Option<HookCommand>,
    /// Run once the snapshots are made.
    #[serde(default)]
    pub after: Option<HookCommand>,
    /// The seconds each may run, from 1 to 3600; 300 when left out.
    #[serde(default)]
    pub time_limit: Option<u32>,
}

/// A program of the bundle's and its arguments, which a backup hook runs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct HookCommand {
    /// The program it runs, one of the bundle's.
    pub program: Name,
    /// The arguments after the program's name.
    #[serde(default)]
    pub arguments: Vec<String>,
}

impl BackupHooks {
    /// What is wrong with it, among the bundle's `programs`, if anything.
    fn check(&self, programs: &Map<Name, Program>) -> Result<(), String> {
        for (key, hook) in [("before", &self.before), ("after", &self.after)] {
            if let Some(hook) = hook
                && programs.get(hook.program.0.as_str()).is_none()
            {
                return Err(format!("{key} runs {}, which programs does not name", hook.program));
            }
        }
        match self.time_limit {
            Some(limit) if !(1..=service::HOOK_TIME_MAX).contains(&limit) => Err(format!(
                "has time_limit from 1 to {} seconds, not {limit}",
                service::HOOK_TIME_MAX
            )),
            _ => Ok(()),
        }
    }
}

/// When a bundle's service is ready (ADR 0470): service.toml(5)'s
/// `[ready]`, with the socket a name in its `RUNTIME_DIRECTORY`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// Once it has started, listens on a port, has made its socket,
    /// passes its health check, or has ended as it should.
    pub when: ReadyWord,
    /// For `listening`: the port; left out, any port it listens on.
    #[serde(default)]
    pub port: Option<u16>,
    /// For `socket`: the socket's name, in its `RUNTIME_DIRECTORY`.
    #[serde(default)]
    pub path: Option<Name>,
    /// The seconds it has to get ready, from 1 to 3600; 90 when left out.
    #[serde(default)]
    pub timeout: Option<u32>,
}

/// `ready.when`'s words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ReadyWord {
    /// Once it has started.
    #[default]
    Started,
    /// Once it listens on its port.
    Listening,
    /// Once it has made its socket.
    Socket,
    /// Once its health check passes.
    Healthy,
    /// Once it has ended as it should, as a setup step does.
    Ended,
}

impl ReadyWord {
    /// The word, as service.toml(5) writes it.
    pub fn name(self) -> &'static str {
        match self {
            ReadyWord::Started => "started",
            ReadyWord::Listening => "listening",
            ReadyWord::Socket => "socket",
            ReadyWord::Healthy => "healthy",
            ReadyWord::Ended => "ended",
        }
    }
}

fn when_enabled() -> Start {
    Start::WhenEnabled
}

/// A service's environment: names and values, in the order written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment(pub Vec<(String, String)>);

impl<'de> Deserialize<'de> for Environment {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Environment, D::Error> {
        service::Environment::deserialize(d).map(|e| Environment(e.0))
    }
}

/// `restart`'s words, for the schema.
#[cfg(feature = "schema")]
struct RestartWord;

#[cfg(feature = "schema")]
impl JsonSchema for RestartWord {
    fn schema_name() -> Cow<'static, str> {
        "Restart".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "enum": Restart::WORDS})
    }
}

/// What a service's domain may use: a service file's limits, and how many
/// files each process may have open.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Its share of the CPUs, from 1 to 10000; 100 is everyone's.
    #[serde(default = "service::weight_default", deserialize_with = "service::weight")]
    pub cpu_weight: u32,
    /// Its memory limit, in bytes, if it has one.
    #[serde(default, deserialize_with = "service::memory")]
    pub memory: Option<u64>,
    /// Which programs the out-of-memory policy stops first.
    #[serde(default, deserialize_with = "service::oom")]
    pub oom: Oom,
    /// How many files each of its processes may have open at once
    /// (RLIMIT_NOFILE), if not a program's 1024.
    #[serde(default, deserialize_with = "service::open_files")]
    pub open_files: Option<u32>,
}

impl Default for Limits {
    fn default() -> Limits {
        let service::Limits { cpu_weight, memory, oom, .. } = service::Limits::default();
        Limits { cpu_weight, memory, oom, open_files: None }
    }
}

#[cfg(feature = "schema")]
impl JsonSchema for Limits {
    fn schema_name() -> Cow<'static, str> {
        "Limits".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "properties": {
                "cpu_weight": {"type": "integer", "minimum": 1, "maximum": WEIGHT_MAX},
                "memory": {
                    "description": "A size such as \"512M\" or \"4G\", a number of bytes, or \"none\"",
                    "anyOf": [
                        {"type": "integer", "minimum": 1},
                        {"type": "string", "pattern": "^([0-9]+([KMGkmg]|KiB|MiB|GiB)?|none)$"}
                    ]
                },
                "oom": {"type": "string", "enum": Oom::WORDS},
                "open_files": {"type": "integer", "minimum": 1, "maximum": OPEN_FILES_MAX}
            },
            "additionalProperties": false
        })
    }
}

/// How to tell that a service works.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Health {
    /// A socket the service makes itself in its live folder, which
    /// answers once it works: bundled tries it as it installs the bundle
    /// (ADR 0386). Never one of its `sockets`, which Spark holds.
    #[serde(default)]
    pub socket: Option<Name>,
    /// A command Spark runs while the service runs, which passes when it
    /// exits 0 (ADR 0470).
    #[serde(default)]
    pub command: Option<HealthCommand>,
}

/// A service's health check command: service.toml(5)'s `[health]`, with
/// its program by name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct HealthCommand {
    /// The program it runs, one of the bundle's.
    pub program: Name,
    /// The arguments after the program's name.
    #[serde(default)]
    pub arguments: Vec<String>,
    /// The seconds between checks, from 1 to 86400; 30 when left out.
    #[serde(default)]
    pub every: Option<u32>,
    /// The seconds a check may take, from 1 to `every`; 10 when left out.
    #[serde(default)]
    pub timeout: Option<u32>,
    /// The failed checks in a row before Spark restarts it, from 1 to
    /// 100; 3 when left out.
    #[serde(default)]
    pub failures: Option<u32>,
}

impl HealthCommand {
    /// What is wrong with it, among the bundle's `programs`, if anything.
    fn check(&self, programs: &Map<Name, Program>) -> Result<(), String> {
        if programs.get(self.program.0.as_str()).is_none() {
            return Err(format!("runs {}, which programs does not name", self.program));
        }
        let every = self.every.unwrap_or(30);
        let ranges = [
            ("every", Some(every), service::HEALTH_EVERY_MAX, " seconds"),
            ("timeout", self.timeout, every.min(service::READY_TIMEOUT_MAX), " seconds"),
            ("failures", self.failures, service::HEALTH_FAILURES_MAX, " failed checks"),
        ];
        for (key, value, most, unit) in ranges {
            if let Some(value) = value
                && !(1..=most).contains(&value)
            {
                return Err(format!("has {key} from 1 to {most}{unit}, not {value}"));
            }
        }
        Ok(())
    }
}

impl Service {
    /// Reports each mistake of its `sockets`, the service at place `at`
    /// of the manifest's, through `fail`. `listen` is the ports the
    /// bundle asks to listen on, or none when that is wrong already.
    fn check_sockets(
        &self,
        at: usize,
        listen: Option<&[Ports]>,
        fail: &mut impl FnMut(&[Step<'_>], String),
    ) {
        use Step::{Index, Key};
        if self.sockets.len() > service::SOCKETS_MAX {
            fail(
                &[Key("services"), Index(at), Key("sockets")],
                format!(
                    "service {} names {} sockets, and at most {} are allowed",
                    self.name,
                    self.sockets.len(),
                    service::SOCKETS_MAX
                ),
            );
            return;
        }
        // Who connects to a socket the bundle offers is its `provides`'
        // to say, which bundled writes into the service file as it
        // installs the bundle (ADR 0477).
        for (i, socket) in self.sockets.iter().enumerate() {
            if socket.says_who_connects() {
                let key = if socket.to.is_some() { "to" } else { "group" };
                fail(
                    &[Key("services"), Index(at), Key("sockets"), Index(i), Key(key)],
                    format!(
                        "service {}: a bundle's socket has no {key}: offer it to others in \
                         provides, with its to",
                        self.name
                    ),
                );
                return;
            }
        }
        let Err(problem) = service::sockets_from(&self.sockets, listen) else { return };
        let mut place = vec![Key("services"), Index(at), Key("sockets"), Index(problem.index)];
        place.extend(problem.key.map(Key));
        let fix = problem.fix.map_or_else(String::new, |fix| format!(": {fix}"));
        fail(&place, format!("service {}: {}{fix}", self.name, problem.message));
    }

    /// What is wrong with its `requires`, `wants`, `after`,
    /// `give_up_after` and `ready`, each with the key it is under. Whether
    /// a name it links to is a service of the bundle's or of the system's
    /// is for bundled to say as it installs it.
    fn graph_mistakes(&self) -> Vec<(&'static str, String)> {
        let mut mistakes = Vec::new();
        let lists = [("requires", &self.requires), ("wants", &self.wants), ("after", &self.after)];
        for (key, names) in lists {
            if names.len() > service::LINKS_MAX {
                mistakes
                    .push((key, format!("{key} names at most {} services", service::LINKS_MAX)));
            }
            for (at, name) in names.iter().enumerate() {
                if *name == self.name {
                    mistakes.push((key, format!("{key} names {name}, the service itself")));
                } else if names[..at].contains(name) {
                    mistakes.push((key, format!("{key} names {name} twice")));
                }
            }
        }
        let names = |list: &[ServiceName]| list.iter().map(|n| n.0.clone()).collect::<Vec<_>>();
        let (requires, wants, after) =
            (names(&self.requires), names(&self.wants), names(&self.after));
        if let Err(why) = service::check_named_once(&requires, &wants, &after) {
            mistakes.push(("after", why.to_string()));
        }
        if self.give_up_after > service::GIVE_UP_AFTER_MAX {
            mistakes.push((
                "give_up_after",
                format!(
                    "give_up_after is from 0 to {} failed starts, not {}",
                    service::GIVE_UP_AFTER_MAX,
                    self.give_up_after
                ),
            ));
        }
        if let Some(ready) = &self.ready
            && let Err(why) = ready.check(self)
        {
            mistakes.push(("ready", why));
        }
        mistakes
    }
}

impl Ready {
    /// What is wrong with it, for `service`, if anything; whether its port
    /// is one the service listens on is for its service file to say.
    fn check(&self, service: &Service) -> Result<(), String> {
        if self.port.is_some() && self.when != ReadyWord::Listening {
            return Err("ready.port is for ready.when = \"listening\" alone".into());
        }
        if self.path.is_some() != (self.when == ReadyWord::Socket) {
            return Err(
                "ready.when = \"socket\", and it alone, names its socket in ready.path".into()
            );
        }
        if let Some(timeout) = self.timeout
            && !(1..=service::READY_TIMEOUT_MAX).contains(&timeout)
        {
            return Err(format!(
                "ready.timeout is from 1 to {} seconds, not {timeout}",
                service::READY_TIMEOUT_MAX
            ));
        }
        let command = service.health.as_ref().and_then(|health| health.command.as_ref());
        if self.when == ReadyWord::Healthy && command.is_none() {
            return Err("ready.when = \"healthy\" needs a health.command".into());
        }
        if self.when == ReadyWord::Ended && service.restart == Restart::Always {
            return Err("ready.when = \"ended\" is for a service that ends, so its restart is \
                        on-failure or never, not always"
                .into());
        }
        Ok(())
    }
}

/// The permissions a bundle asks for, by name, each with what it takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Permissions(pub Vec<(String, Request)>);

impl Permissions {
    /// What it asks of permission `name`.
    pub fn get(&self, name: &str) -> Option<&Request> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, r)| r)
    }

    /// The permissions, in the order written.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Request)> {
        self.0.iter().map(|(n, r)| (n.as_str(), r))
    }
}

/// What a bundle asks of a permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Whether it works without it.
    pub need: Need,
    /// Why it asks, in its own words, shown under the system's.
    pub why: Option<Line>,
    /// `files.folder` and `files.shared`: the folders, each with what it
    /// may do there.
    pub folders: Vec<(String, Access)>,
    /// `network.listen`: the ports and ranges of ports.
    pub ports: Vec<Ports>,
    /// `files.app-data`: the other apps whose data it reads.
    pub apps: Vec<Id>,
}

/// A permission's object as written, before what it takes is checked
/// against the permission.
#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
struct RawRequest {
    /// Whether the bundle works without it.
    need: Need,
    /// Why it asks, in its own words.
    #[serde(default)]
    why: Option<Line>,
    /// files.folder and files.shared: each folder, and read or read-write.
    #[serde(default)]
    folders: Option<Map<String, Access>>,
    /// network.listen: ports, and ranges such as "8000-8009".
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<PortsSchema>>"))]
    ports: Option<Vec<Ports>>,
    /// files.app-data: other bundles' IDs.
    #[serde(default)]
    apps: Option<Vec<Id>>,
}

/// `ports`' items, for the schema.
#[cfg(feature = "schema")]
struct PortsSchema;

#[cfg(feature = "schema")]
impl JsonSchema for PortsSchema {
    fn schema_name() -> Cow<'static, str> {
        "Ports".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A port, or a range such as \"8000-8009\"",
            "anyOf": [
                {"type": "integer", "minimum": 1, "maximum": 65535},
                {"type": "string", "pattern": "^[0-9]+-[0-9]+$"}
            ]
        })
    }
}

/// `permissions` as written: each permission's name checked against the
/// list as it is read, and its fields not yet against what it takes.
struct RawPermissions(Vec<(String, RawRequest)>);

impl<'de> Deserialize<'de> for RawPermissions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<RawPermissions, D::Error> {
        struct Members;

        impl<'de> Visitor<'de> for Members {
            type Value = RawPermissions;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of permissions, by name")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawPermissions, A::Error> {
                let mut asked: Vec<(String, RawRequest)> = Vec::new();
                while let Some(name) = map.next_key::<String>()? {
                    if asked.iter().any(|(n, _)| *n == name) {
                        return Err(de::Error::custom(format!("{name} is written twice")));
                    }
                    let permission = permissions::find(&name).ok_or_else(|| {
                        de::Error::custom(format!(
                            "{name} is not a permission; manifest.json(5) lists them"
                        ))
                    })?;
                    if let Some(release) = permission.reserved_until {
                        return Err(de::Error::custom(format!(
                            "{name} comes with Dukovo {release}: this Dukovo reserves its name"
                        )));
                    }
                    asked.push((name, map.next_value()?));
                }
                Ok(RawPermissions(asked))
            }
        }

        d.deserialize_map(Members)
    }
}

/// What `raw` asks of permission `name`, which takes `takes`.
fn request(name: &str, takes: Takes, raw: RawRequest) -> Result<Request, String> {
    let mut request = Request {
        need: raw.need,
        why: raw.why,
        folders: Vec::new(),
        ports: Vec::new(),
        apps: Vec::new(),
    };
    let takes_word = match takes {
        Takes::Nothing => None,
        Takes::PersonalFolders | Takes::SharedFolders => Some("folders"),
        Takes::Ports => Some("ports"),
        Takes::Apps => Some("apps"),
    };
    for (given, word) in [
        (raw.folders.is_some(), "folders"),
        (raw.ports.is_some(), "ports"),
        (raw.apps.is_some(), "apps"),
    ] {
        if given && takes_word != Some(word) {
            return Err(format!("{name} takes no {word}"));
        }
    }
    match takes {
        Takes::Nothing => {}
        Takes::PersonalFolders | Takes::SharedFolders => {
            let folders = raw.folders.unwrap_or_default();
            if folders.is_empty() {
                return Err(format!(
                    "{name} names its folders, such as \"folders\": {{ \"documents\": \"read\" }}"
                ));
            }
            for (folder, _) in folders.iter() {
                if takes == Takes::PersonalFolders && !PERSONAL_FOLDERS.contains(&folder.as_str()) {
                    return Err(format!(
                        "{folder} is not one of your folders; files.folder takes {}",
                        PERSONAL_FOLDERS.join(", ")
                    ));
                }
                if takes == Takes::SharedFolders {
                    check_name(folder, "a folder of /shared")?;
                }
            }
            request.folders = folders.0;
        }
        Takes::Ports => {
            let ports = raw.ports.unwrap_or_default();
            if ports.is_empty() {
                return Err(format!("{name} names its ports, such as \"ports\": [80, 443]"));
            }
            for (i, a) in ports.iter().enumerate() {
                if let Some(b) = ports[..i].iter().find(|b| a.first <= b.last && b.first <= a.last)
                {
                    return Err(format!("{name}: {a} overlaps {b}"));
                }
            }
            request.ports = ports;
        }
        Takes::Apps => {
            let apps = raw.apps.unwrap_or_default();
            if let Some(twice) = apps.iter().enumerate().find(|(i, a)| apps[..*i].contains(a)) {
                return Err(format!("{name} names {} twice", twice.1));
            }
            if apps.is_empty() {
                return Err(format!(
                    "{name} names the apps, such as \"apps\": [\"org.example.app\"]"
                ));
            }
            request.apps = apps;
        }
    }
    Ok(request)
}

/// What a bundle keeps in its data folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Data {
    /// Settings, which backups keep.
    #[serde(default)]
    pub settings: bool,
    /// Data, which backups keep.
    #[serde(default)]
    pub data: bool,
    /// A cache, never backed up or snapshotted.
    #[serde(default)]
    pub cache: bool,
    /// Folders below the data folder that can be made again, which backups
    /// leave out, at most [`SKIPPED_MAX`].
    #[serde(default)]
    pub skip_in_backup: Vec<BundlePath>,
}

/// The most folders `data.skip_in_backup` names.
pub const SKIPPED_MAX: usize = 32;

/// A socket or an interface a bundle offers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawProvide")]
pub struct Provide {
    /// A socket, by name.
    pub socket: Option<Name>,
    /// An interface, by name and major version.
    pub interface: Option<Interface>,
    /// Who may connect.
    pub to: To,
}

#[cfg(feature = "schema")]
impl JsonSchema for Provide {
    fn schema_name() -> Cow<'static, str> {
        "Provide".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let socket = generator.subschema_for::<Name>();
        let interface = generator.subschema_for::<Interface>();
        let to = generator.subschema_for::<To>();
        json_schema!({
            "description": "A socket or an interface the bundle offers, one of the two, and who may connect",
            "type": "object",
            "properties": {"socket": socket, "interface": interface, "to": to},
            "required": ["to"],
            "oneOf": [{"required": ["socket"]}, {"required": ["interface"]}],
            "additionalProperties": false
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProvide {
    #[serde(default)]
    socket: Option<Name>,
    #[serde(default)]
    interface: Option<Interface>,
    to: To,
}

impl TryFrom<RawProvide> for Provide {
    type Error = String;

    fn try_from(raw: RawProvide) -> Result<Provide, String> {
        if raw.socket.is_some() == raw.interface.is_some() {
            return Err("each of provides names a socket or an interface, one of the two".into());
        }
        Ok(Provide { socket: raw.socket, interface: raw.interface, to: raw.to })
    }
}

/// An interface or a socket another bundle offers, which a bundle talks
/// to.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawUse")]
pub struct Use {
    /// The interface, by name and major version.
    pub interface: Option<Interface>,
    /// The socket, by its provider's ID and its name.
    pub socket: Option<SocketRef>,
    /// Whether the bundle works without it.
    pub need: Need,
}

impl Use {
    /// What it uses, as its manifest names it.
    pub fn what(&self) -> String {
        match (&self.interface, &self.socket) {
            (Some(interface), _) => interface.to_string(),
            (None, Some(socket)) => socket.to_string(),
            (None, None) => String::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUse {
    #[serde(default)]
    interface: Option<Interface>,
    #[serde(default)]
    socket: Option<SocketRef>,
    need: Need,
}

impl TryFrom<RawUse> for Use {
    type Error = String;

    fn try_from(raw: RawUse) -> Result<Use, String> {
        if raw.socket.is_some() == raw.interface.is_some() {
            return Err("each of uses names a socket or an interface, one of the two".into());
        }
        Ok(Use { interface: raw.interface, socket: raw.socket, need: raw.need })
    }
}

#[cfg(feature = "schema")]
impl JsonSchema for Use {
    fn schema_name() -> Cow<'static, str> {
        "Use".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let socket = generator.subschema_for::<SocketRef>();
        let interface = generator.subschema_for::<Interface>();
        let need = generator.subschema_for::<Need>();
        json_schema!({
            "description": "An interface, or a socket another bundle offers, which the bundle talks to, one of the two, and whether it works without it",
            "type": "object",
            "properties": {"socket": socket, "interface": interface, "need": need},
            "required": ["need"],
            "oneOf": [{"required": ["socket"]}, {"required": ["interface"]}],
            "additionalProperties": false
        })
    }
}

#[cfg(feature = "schema")]
impl JsonSchema for service::SocketFile {
    fn schema_name() -> Cow<'static, str> {
        "Socket".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A socket Spark makes for the service: a port, or a path, one of the two",
            "type": "object",
            "properties": {
                "port": {"type": "integer", "minimum": 1, "maximum": 65535},
                "address": {"type": "string", "description": "\"0.0.0.0\", \"::\" or one address; for a port"},
                "udp": {"type": "boolean", "description": "A datagram socket; for a port"},
                "path": {"type": "string", "pattern": "^[A-Za-z0-9_.-]+$", "description": "A plain name in the service's live folder"},
                "name": {"type": "string", "pattern": "^[A-Za-z0-9_.-]{1,64}$"},
                "backlog": {"type": "integer", "minimum": 1, "maximum": 65535},
                "non-blocking": {"type": "boolean", "description": "Passed with O_NONBLOCK set, for a program that waits for it with poll(2)"}
            },
            "oneOf": [{"required": ["port"]}, {"required": ["path"]}],
            "additionalProperties": false
        })
    }
}

/// A bundle's own update feed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Update {
    /// Where its feed is, a TUF repository with `metadata/` and
    /// `targets/` under it (ADR 0390).
    pub feed: FeedUrl,
    /// The key its first root names for root, a minisign key.
    pub key: PublicKey,
}

/// Where a line's package manager installs what each person adds, such
/// as `npm install -g` does: a folder of their own for the line,
/// `~/applications/add-ons/ID@LINE`, whose commands bundled links where
/// theirs are (ADR 0388).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AddOns {
    /// The environment variables that tell its commands the folder, such
    /// as `NPM_CONFIG_PREFIX`.
    pub variables: Vec<VariableName>,
    /// The folder in it where the package manager puts commands, such as
    /// `bin`.
    pub commands: InnerPath,
}

/// A bundle's texts in another language.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Translation {
    /// Its name.
    #[serde(default)]
    pub name: Option<Line>,
    /// Its summary.
    #[serde(default)]
    pub summary: Option<Line>,
    /// Its description.
    #[serde(default)]
    pub description: Option<Text>,
    /// Why it asks for each permission.
    #[serde(default)]
    pub why: Map<String, Line>,
    /// The words of its settings pages: `PAGE`, `PAGE:search`, `PAGE.ROW`,
    /// `PAGE.ROW:detail` and `PAGE.ROW.CHOICE`.
    #[serde(default)]
    pub settings: Map<String, Line>,
    /// The names of what it adds to the system: `file_actions.ID`,
    /// `notices.ID` and `shortcuts.COMMAND`.
    #[serde(default)]
    pub entries: Map<String, Line>,
}

/// The shape of a manifest, for its JSON Schema: every field, those that
/// may be left out as options. [`from_json`] reads the same fields.
#[cfg(feature = "schema")]
#[derive(JsonSchema)]
#[schemars(deny_unknown_fields, transform = extensions, rename = "Manifest")]
#[allow(dead_code)]
struct Shape {
    /// The version of this format: 1 or 2.
    manifest_version: ManifestVersion,
    id: Id,
    short_name: Option<ShortName>,
    name: Line,
    summary: Line,
    description: Option<Text>,
    version: Version,
    line: Option<VersionLine>,
    line_files: Option<Vec<FileName>>,
    add_ons: Option<AddOns>,
    publisher: Publisher,
    license: License,
    source: Option<Url>,
    homepage: Option<Url>,
    support: Option<Support>,
    icon: Option<BundlePath>,
    requires_os: OsVersion,
    architectures: Vec<Arch>,
    runtime: Option<Runtime>,
    programs: Map<Name, Program>,
    commands: Option<Vec<Command>>,
    terminal: Option<bool>,
    services: Option<Vec<Service>>,
    permissions: Option<PermissionsSchema>,
    data: Option<Data>,
    arguments_reach_data: Option<bool>,
    provides: Option<Vec<Provide>>,
    uses: Option<Vec<Use>>,
    actions: Option<Actions>,
    entries: Option<Entries>,
    update: Option<Update>,
    translations: Option<Map<Language, Translation>>,
}

/// `manifest_version`, for the schema.
#[cfg(feature = "schema")]
struct ManifestVersion;

#[cfg(feature = "schema")]
impl JsonSchema for ManifestVersion {
    fn schema_name() -> Cow<'static, str> {
        "ManifestVersion".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "integer", "minimum": 1, "maximum": VERSION})
    }
}

/// `permissions`, for the schema: each permission version 1 defines,
/// with the fields it takes.
#[cfg(feature = "schema")]
struct PermissionsSchema;

#[cfg(feature = "schema")]
impl JsonSchema for PermissionsSchema {
    fn schema_name() -> Cow<'static, str> {
        "Permissions".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let request = generator.subschema_for::<RawRequest>();
        let mut properties = serde_json::Map::new();
        for permission in permissions::LIST.iter().filter(|p| p.reserved_until.is_none()) {
            let takes = match permission.takes {
                Takes::Nothing => {
                    serde_json::json!({"properties": {"folders": false, "ports": false, "apps": false}})
                }
                Takes::PersonalFolders => serde_json::json!({
                    "required": ["folders"],
                    "properties": {
                        "ports": false,
                        "apps": false,
                        "folders": {"propertyNames": {"enum": PERSONAL_FOLDERS}}
                    }
                }),
                Takes::SharedFolders => {
                    serde_json::json!({"required": ["folders"], "properties": {"ports": false, "apps": false}})
                }
                Takes::Ports => {
                    serde_json::json!({"required": ["ports"], "properties": {"folders": false, "apps": false}})
                }
                Takes::Apps => {
                    serde_json::json!({"required": ["apps"], "properties": {"folders": false, "ports": false}})
                }
            };
            let mut one = serde_json::Map::new();
            one.insert("description".into(), permission.lets.into());
            one.insert("allOf".into(), serde_json::json!([request.clone(), takes]));
            properties.insert(permission.name.into(), one.into());
        }
        json_schema!({"type": "object", "properties": properties, "additionalProperties": false})
    }
}

/// Lets a manifest hold `$schema` and `x-` fields.
#[cfg(feature = "schema")]
fn extensions(schema: &mut Schema) {
    if let Some(serde_json::Value::Object(properties)) = schema.get_mut("properties") {
        properties.insert("$schema".into(), serde_json::json!({"type": "string"}));
    }
    schema.insert("patternProperties".into(), serde_json::json!({"^x-": true}));
}

/// The JSON Schema of manifest version 1, as `bundle schema` prints it.
#[cfg(feature = "schema")]
pub fn schema() -> String {
    let mut schema = schemars::schema_for!(Shape);
    schema.insert(
        "$id".into(),
        serde_json::json!(format!("https://dukovo.org/schemas/manifest-{VERSION}.json")),
    );
    schema.insert(
        "description".into(),
        "A Dukovo bundle's manifest.json, version 2 (a preview until Dukovo 1.0), which \
         reads version 1 too; manifest.json(5) explains each field"
            .into(),
    );
    serde_json::to_string_pretty(&schema).unwrap_or_default()
}

/// The manifest `bundle new` writes for a bundle `id` named `name`, by
/// `publisher`, under `license`: one program and its command, which
/// manifest.json(5) explains with every other field. `id` is checked
/// already; the texts are written as JSON strings.
pub fn template(id: &str, name: &str, publisher: &str, license: &str) -> String {
    let program = id.rsplit('.').next().unwrap_or(id);
    let quote = |text: &str| serde_json::to_string(text).unwrap_or_default();
    format!(
        r#"{{
  "manifest_version": {VERSION},
  "id": {id},
  "name": {name},
  "summary": {summary},
  "version": "0.1.0",
  "publisher": {{ "name": {publisher} }},
  "license": {license},
  "requires_os": "1.0",
  "architectures": ["x86_64"],
  "programs": {{
    {program}: {{ "path": {{ "x86_64": {path} }} }}
  }},
  "commands": [
    {{ "name": {program}, "program": {program}, "runs_with": "sandbox" }}
  ],
  "permissions": {{}},
  "data": {{ "settings": true }}
}}
"#,
        id = quote(id),
        name = quote(name),
        summary = quote(&format!("What {name} does, in a few words")),
        publisher = quote(publisher),
        license = quote(license),
        program = quote(program),
        path = quote(&format!("bin/{program}")),
    )
}

#[cfg(test)]
mod tests;
