// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `bundle.toml`: what a developer writes about their app by hand
//! (bundle.toml(5), ADR 1242).
//!
//! [`Bundle::parse`] reads it strictly: a key it does not know is an error
//! that names the nearest one it does, and every error names its line. What
//! the file says goes into the manifest as [`crate::project`] writes it,
//! and the manifest's own reader holds the values to its rules, so nothing
//! is checked twice here but what only `bundle.toml` can get wrong.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dkv::actions::Declared;
use manifest::bundle::{check_bundle_path, check_id, permissions};
use serde_json::Value as Json;

use crate::error::read;
use crate::{Error, Result};

/// The file's name, beside the app's `Cargo.toml`.
pub const FILE: &str = "bundle.toml";

/// The longest `bundle.toml`: a person writes it, and nothing in it is long.
pub const FILE_MAX: usize = 64 << 10;

/// Every key of `bundle.toml`, in the order bundle.toml(5) describes them.
pub const KEYS: &[&str] = &[
    "id",
    "name",
    "icon",
    "sdk",
    "kind",
    "short_name",
    "summary",
    "description",
    "version",
    "publisher",
    "publisher_url",
    "homepage",
    "source",
    "support",
    "license",
    "permissions",
    "data",
    "arguments_reach_data",
    "commands",
    "service",
    "files",
    "actions",
    "provides",
    "uses",
    "update",
];

/// The keys of a permission written as a table.
pub const PERMISSION_KEYS: &[&str] = &["why", "need", "folders", "ports", "apps"];

/// The keys of `[data]`.
pub const DATA_KEYS: &[&str] = &["settings", "data", "cache"];

/// The keys of `[files]`.
pub const FILES_KEYS: &[&str] = &["folders"];

/// The keys of a command in `[commands]`.
pub const COMMAND_KEYS: &[&str] = &["runs_with"];

/// The keys of `[service]`: the settings manifest.json(5) gives a service,
/// but for the program, which is the app's own.
pub const SERVICE_KEYS: &[&str] = &[
    "name",
    "arguments",
    "environment",
    "account",
    "restart",
    "limits",
    "secrets",
    "start",
    "sockets",
    "stop",
    "backup",
    "needs",
    "requires",
    "wants",
    "after",
    "give_up_after",
    "ready",
    "health",
    "timer",
    "logs",
];

/// The folders of a bundle that `dukovo` fills itself, which `[files]` may
/// not name.
const OWN_FOLDERS: &[&str] = &["bin", "resources", "i18n", "skills", "licenses"];

/// What an app is to the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A program with windows, which the desktop starts.
    #[default]
    App,
    /// A program of the terminal.
    Command,
    /// A program that runs in the background.
    Service,
    /// Files for others to use, with no program.
    Files,
}

impl Kind {
    /// The words `kind` takes, in the order bundle.toml(5) has them.
    pub const WORDS: [&str; 4] = ["app", "command", "service", "files"];

    /// The word `bundle.toml` says it with.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Command => "command",
            Kind::Service => "service",
            Kind::Files => "files",
        }
    }
}

/// What the app asks of one permission.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Permission {
    /// The reason people read; none only for `display`, which an app
    /// always has.
    pub why: Option<String>,
    /// `required`, the default, or `optional`.
    pub need: Option<String>,
    /// The rest of what it takes, as the manifest writes it: `folders`,
    /// `ports` and `apps`.
    pub takes: BTreeMap<String, Json>,
}

/// What `bundle.toml` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bundle {
    /// The bundle's ID, such as `org.example.notes`.
    pub id: String,
    /// What people call the app.
    pub name: String,
    /// The name of an icon of the system's set, or a file of the project,
    /// `icon.svg` or `icon.png`. Empty for a bundle of files alone that has
    /// none.
    pub icon: String,
    /// The number of the SDK it is built with, such as `1.1`; empty when
    /// the file does not say, which the tree's own builds need not.
    pub sdk: String,
    /// What the app is.
    pub kind: Kind,
    /// What the names of the app's tools start with, when its ID does not
    /// say.
    pub short_name: Option<String>,
    /// What it is, in one line.
    pub summary: Option<String>,
    /// More about it.
    pub description: Option<String>,
    /// Its version, for a bundle that has no `Cargo.toml` to say it.
    pub version: Option<String>,
    /// Who publishes it.
    pub publisher: Option<String>,
    /// The publisher's web site.
    pub publisher_url: Option<String>,
    /// The app's web site.
    pub homepage: Option<String>,
    /// Where the exact source of this version is.
    pub source: Option<String>,
    /// Where problems are reported.
    pub support: Option<String>,
    /// Its license, an SPDX expression.
    pub license: Option<String>,
    /// What it asks people for, by the permission's name.
    pub permissions: BTreeMap<String, Permission>,
    /// The folders it keeps data in, as `manifest.json` has `data`.
    pub data: Option<BTreeMap<String, bool>>,
    /// Whether the arguments it is run with can run code or reach its data.
    pub arguments_reach_data: bool,
    /// The commands of a `command`, each with how it runs.
    pub commands: BTreeMap<String, String>,
    /// The settings of a `service`.
    pub service: Option<serde_json::Map<String, Json>>,
    /// The folders of the project to carry along.
    pub folders: Vec<String>,
    /// What the app is to AI clients.
    pub actions: Declared,
    /// The interfaces and sockets it offers, as `manifest.json` has them.
    pub provides: Option<Json>,
    /// The interfaces and sockets it talks to, as `manifest.json` has them.
    pub uses: Option<Json>,
    /// Its own update feed, as `manifest.json` has it.
    pub update: Option<Json>,
    /// The line each key is on, by its dotted path, such as
    /// `permissions.network.outbound.why`.
    pub lines: BTreeMap<String, usize>,
}

/// A name that is wrong and the one it was probably meant to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// The name as written.
    pub written: String,
    /// The name it is near.
    pub meant: String,
}

/// What is wrong with a `bundle.toml`, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The line, from 1.
    pub line: usize,
    /// What is wrong, in a sentence without its full stop.
    pub message: String,
    /// A name it was probably meant to be.
    pub suggestion: Option<Suggestion>,
}

impl Problem {
    fn new(line: usize, message: impl Into<String>) -> Problem {
        Problem { line, message: message.into(), suggestion: None }
    }

    /// The problem as an error that names the file at `path`.
    #[must_use]
    pub fn error(&self, path: &Path) -> Error {
        let error = Error::new(format!("{}:{}: {}", path.display(), self.line, self.message));
        match &self.suggestion {
            Some(near) => error.hint(format!("Did you mean `{}`?", near.meant)),
            None => error,
        }
    }
}

impl Bundle {
    /// Reads the `bundle.toml` in `folder`, which names its SDK.
    ///
    /// # Errors
    ///
    /// If there is none, it breaks a rule, or it names no SDK.
    pub fn read(folder: &Path) -> Result<Bundle> {
        let path: PathBuf = folder.join(FILE);
        let bundle = Bundle::parse(&read(&path)?).map_err(|problem| problem.error(&path))?;
        if bundle.sdk.is_empty() {
            return Err(Error::new(format!("{} has no `sdk` line", path.display())).hint(format!(
                "Add one that names the SDK, such as sdk = \"{}\".",
                sdk_of_this_release()
            )));
        }
        Ok(bundle)
    }

    /// What the text of a `bundle.toml` says.
    ///
    /// # Errors
    ///
    /// The first thing wrong with it.
    pub fn parse(text: &str) -> std::result::Result<Bundle, Problem> {
        if text.len() > FILE_MAX {
            return Err(Problem::new(1, format!("it is bigger than {FILE_MAX} bytes")));
        }
        let table: toml::Table = text.parse().map_err(|why: toml::de::Error| {
            let line = why.span().map_or(1, |span| line_of(text, span.start));
            Problem::new(line, why.message().replace('\n', "; "))
        })?;
        let lines = lines_of(text);
        let mut reader = Reader { lines: &lines };
        let mut bundle = reader.bundle(&table)?;
        bundle.lines = lines;
        Ok(bundle)
    }

    /// The line the key `path` is on, or that of the nearest table above it.
    #[must_use]
    pub fn line(&self, path: &str) -> usize {
        line_at(&self.lines, path)
    }

    /// The icon's file name in the project, when it names a file.
    #[must_use]
    pub fn icon_file(&self) -> Option<&str> {
        let is_file = self.icon.rsplit_once('.').is_some_and(|(_, ext)| {
            manifest::bundle::ICON_EXTENSIONS.iter().any(|known| ext.eq_ignore_ascii_case(known))
        });
        is_file.then_some(self.icon.as_str())
    }
}

/// The SDK of this program's own release, `1.0` of `1.0.0-alpha.1`.
#[must_use]
pub fn sdk_of_this_release() -> String {
    let mut parts = env!("CARGO_PKG_VERSION").split('.');
    let major = parts.next().unwrap_or("1");
    let minor = parts.next().unwrap_or("0");
    format!("{major}.{minor}")
}

/// The line the key `path` is on, or that of the nearest table above it, or
/// the first.
fn line_at(lines: &BTreeMap<String, usize>, path: &str) -> usize {
    let mut path = path;
    loop {
        if let Some(line) = lines.get(path) {
            return *line;
        }
        match path.rsplit_once('.') {
            Some((parent, _)) => path = parent,
            None => return 1,
        }
    }
}

fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())].iter().filter(|&&b| b == b'\n').count() + 1
}

/// The line of every key of `text`, by its dotted path. A key of a table
/// inside an array is under the array's path and its place, `provides.0.to`.
fn lines_of(text: &str) -> BTreeMap<String, usize> {
    fn walk(
        text: &str,
        prefix: &str,
        table: &toml::de::DeTable<'_>,
        lines: &mut BTreeMap<String, usize>,
    ) {
        for (key, value) in table {
            let path = if prefix.is_empty() {
                key.get_ref().to_string()
            } else {
                format!("{prefix}.{}", key.get_ref())
            };
            lines.entry(path.clone()).or_insert_with(|| line_of(text, key.span().start));
            match value.get_ref() {
                toml::de::DeValue::Table(inner) => walk(text, &path, inner, lines),
                toml::de::DeValue::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        let path = format!("{path}.{i}");
                        lines.insert(path.clone(), line_of(text, item.span().start));
                        if let toml::de::DeValue::Table(inner) = item.get_ref() {
                            walk(text, &path, inner, lines);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut lines = BTreeMap::new();
    // The text parsed already, so this cannot fail.
    if let Ok(table) = toml::de::DeTable::parse(text) {
        walk(text, "", table.get_ref(), &mut lines);
    }
    lines
}

/// Reads the values of a parsed file, naming the line of what is wrong.
struct Reader<'a> {
    lines: &'a BTreeMap<String, usize>,
}

impl Reader<'_> {
    fn wrong(&self, path: &str, message: impl Into<String>) -> Problem {
        Problem::new(line_at(self.lines, path), message)
    }

    /// Refuses a key of `table`, at `at`, that is not among `known`.
    fn only(&self, at: &str, table: &toml::Table, known: &[&str]) -> Result<(), Problem> {
        let Some(key) = table.keys().find(|key| !known.contains(&key.as_str())) else {
            return Ok(());
        };
        let path = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
        let place = if at.is_empty() { FILE.to_string() } else { format!("[{at}]") };
        let mut problem =
            self.wrong(&path, format!("`{}` is not a key of {place}", key.escape_debug()));
        problem.suggestion = manifest::nearest(key, known.iter().copied())
            .map(|meant| Suggestion { written: key.clone(), meant: meant.to_string() });
        Err(problem)
    }

    fn text(&self, table: &toml::Table, key: &str) -> Result<Option<String>, Problem> {
        match table.get(key) {
            None => Ok(None),
            Some(toml::Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(self.wrong(key, format!("`{key}` is text in double quotes"))),
        }
    }

    fn needed(&self, table: &toml::Table, key: &str) -> Result<String, Problem> {
        self.text(table, key)?.ok_or_else(|| Problem::new(1, format!("it has no `{key}` line")))
    }

    fn table<'t>(
        &self,
        table: &'t toml::Table,
        key: &str,
    ) -> Result<Option<&'t toml::Table>, Problem> {
        match table.get(key) {
            None => Ok(None),
            Some(toml::Value::Table(inner)) => Ok(Some(inner)),
            Some(_) => Err(self.wrong(key, format!("`{key}` is a table, [{key}]"))),
        }
    }

    fn bundle(&mut self, table: &toml::Table) -> Result<Bundle, Problem> {
        self.only("", table, KEYS)?;
        let kind = self.kind(table)?;
        let id = self.needed(table, "id")?;
        check_id(&id).map_err(|why| self.wrong("id", why))?;
        let name = self.needed(table, "name")?;
        let icon = if kind == Kind::Files {
            self.text(table, "icon")?.unwrap_or_default()
        } else {
            self.needed(table, "icon")?
        };
        self.icon(&icon)?;
        let sdk = self.text(table, "sdk")?.unwrap_or_default();
        self.sdk(&sdk)?;
        let arguments_reach_data = match table.get("arguments_reach_data") {
            None => false,
            Some(toml::Value::Boolean(reach)) => *reach,
            Some(_) => {
                return Err(
                    self.wrong("arguments_reach_data", "`arguments_reach_data` is true or false")
                );
            }
        };
        let actions = match table.get("actions") {
            None => Declared::default(),
            Some(value) => value.clone().try_into().map_err(|why: toml::de::Error| {
                self.wrong("actions", format!("`actions`: {}", why.message()))
            })?,
        };
        let commands = self.commands(table, kind)?;
        let service = self.service(table, kind)?;
        let json = |key: &str| table.get(key).map(|value| self.json(key, value)).transpose();
        Ok(Bundle {
            id,
            name,
            icon,
            sdk,
            kind,
            short_name: self.text(table, "short_name")?,
            summary: self.text(table, "summary")?,
            description: self.text(table, "description")?,
            version: self.text(table, "version")?,
            publisher: self.text(table, "publisher")?,
            publisher_url: self.text(table, "publisher_url")?,
            homepage: self.text(table, "homepage")?,
            source: self.text(table, "source")?,
            support: self.text(table, "support")?,
            license: self.text(table, "license")?,
            permissions: self.permissions(table)?,
            data: self.data(table)?,
            arguments_reach_data,
            commands,
            service,
            folders: self.folders(table)?,
            actions,
            provides: json("provides")?,
            uses: json("uses")?,
            update: json("update")?,
            lines: BTreeMap::new(),
        })
    }

    fn kind(&self, table: &toml::Table) -> Result<Kind, Problem> {
        let Some(word) = self.text(table, "kind")? else { return Ok(Kind::App) };
        match word.as_str() {
            "app" => Ok(Kind::App),
            "command" => Ok(Kind::Command),
            "service" => Ok(Kind::Service),
            "files" => Ok(Kind::Files),
            _ => {
                let mut problem =
                    self.wrong("kind", format!("`kind` is one of {}", Kind::WORDS.join(", ")));
                problem.suggestion = manifest::nearest(&word, Kind::WORDS.into_iter())
                    .map(|meant| Suggestion { written: word.clone(), meant: meant.to_string() });
                Err(problem)
            }
        }
    }

    /// An icon is a name of the system's set, or a picture of the project.
    fn icon(&self, icon: &str) -> Result<(), Problem> {
        if icon.is_empty() {
            return Ok(());
        }
        let file = icon.contains(['/', '\\', '.']);
        let ok = if file {
            check_bundle_path(icon).is_ok()
                && icon.rsplit_once('.').is_some_and(|(_, ext)| {
                    manifest::bundle::ICON_EXTENSIONS
                        .iter()
                        .any(|known| ext.eq_ignore_ascii_case(known))
                })
        } else {
            icon.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        if ok {
            Ok(())
        } else {
            Err(self.wrong(
                "icon",
                format!(
                    "`icon` is a name of the system's set, such as accessories-calculator, or an \
                     SVG or PNG file of the project, not `{}`",
                    icon.escape_debug()
                ),
            ))
        }
    }

    /// An SDK's number is the release of Dukovo it belongs to, `1.1`.
    fn sdk(&self, sdk: &str) -> Result<(), Problem> {
        let number =
            |part: &str| !part.is_empty() && part.len() <= 4 && part.parse::<u32>().is_ok();
        let parts: Vec<&str> = sdk.split('.').collect();
        if sdk.is_empty() || (parts.len() == 2 && parts.iter().all(|part| number(part))) {
            return Ok(());
        }
        Err(self.wrong(
            "sdk",
            format!("`sdk` is a release such as \"1.1\", not `{}`", sdk.escape_debug()),
        ))
    }

    /// The permissions of `[permissions]`. A dotted name such as
    /// `network.outbound` is a table inside a table in TOML, so the tables
    /// are walked until the name is one of the system's.
    fn permissions(&self, table: &toml::Table) -> Result<BTreeMap<String, Permission>, Problem> {
        let mut asked = BTreeMap::new();
        if let Some(permissions) = self.table(table, "permissions")? {
            self.walk_permissions("", permissions, &mut asked)?;
        }
        Ok(asked)
    }

    fn walk_permissions(
        &self,
        prefix: &str,
        table: &toml::Table,
        asked: &mut BTreeMap<String, Permission>,
    ) -> Result<(), Problem> {
        for (key, value) in table {
            let name = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
            let path = format!("permissions.{name}");
            if let Some(known) = permissions::find(&name) {
                if let Some(release) = known.reserved_until {
                    return Err(self.wrong(
                        &path,
                        format!(
                            "`{name}` comes with Dukovo {release}: this release has no such \
                                 permission"
                        ),
                    ));
                }
                if asked.insert(name.clone(), self.permission(&name, value)?).is_some() {
                    return Err(self.wrong(&path, format!("`{name}` is written twice")));
                }
                continue;
            }
            match value {
                toml::Value::Table(inner)
                    if permissions::LIST
                        .iter()
                        .any(|p| p.name.starts_with(&format!("{name}."))) =>
                {
                    self.walk_permissions(&name, inner, asked)?;
                }
                _ => {
                    let mut problem =
                        self.wrong(&path, format!("`{}` is not a permission", name.escape_debug()));
                    problem.suggestion =
                        manifest::nearest(&name, permissions::LIST.iter().map(|p| p.name)).map(
                            |meant| Suggestion { written: name.clone(), meant: meant.to_string() },
                        );
                    return Err(problem);
                }
            }
        }
        Ok(())
    }

    fn permission(&self, name: &str, value: &toml::Value) -> Result<Permission, Problem> {
        let path = format!("permissions.{name}");
        let mut permission = Permission::default();
        match value {
            toml::Value::String(why) => permission.why = Some(why.clone()),
            toml::Value::Table(table) => {
                self.only(&path, table, PERMISSION_KEYS)?;
                for (key, value) in table {
                    let here = format!("{path}.{key}");
                    let text = || {
                        value.as_str().map(str::to_string).ok_or_else(|| {
                            self.wrong(&here, format!("`{key}` is text in double quotes"))
                        })
                    };
                    match key.as_str() {
                        "why" => permission.why = Some(text()?),
                        "need" => permission.need = Some(text()?),
                        _ => {
                            permission.takes.insert(key.clone(), self.json(&here, value)?);
                        }
                    }
                }
            }
            _ => {
                return Err(self.wrong(
                    &path,
                    format!("`{name}` is the reason people read, in double quotes, or a table"),
                ));
            }
        }
        // `display` is what an app with windows has anyway.
        if permission.why.as_deref().is_some_and(|why| why.trim().is_empty())
            || (permission.why.is_none() && name != "display")
        {
            return Err(self.wrong(
                &path,
                format!("`{name}` needs a reason, which people read when they are asked"),
            ));
        }
        Ok(permission)
    }

    fn data(&self, table: &toml::Table) -> Result<Option<BTreeMap<String, bool>>, Problem> {
        let Some(data) = self.table(table, "data")? else { return Ok(None) };
        self.only("data", data, DATA_KEYS)?;
        let mut kept = BTreeMap::new();
        for (key, value) in data {
            let value = value.as_bool().ok_or_else(|| {
                self.wrong(&format!("data.{key}"), format!("`{key}` is true or false"))
            })?;
            kept.insert(key.clone(), value);
        }
        Ok(Some(kept))
    }

    fn commands(
        &self,
        table: &toml::Table,
        kind: Kind,
    ) -> Result<BTreeMap<String, String>, Problem> {
        let mut commands = BTreeMap::new();
        let Some(listed) = self.table(table, "commands")? else { return Ok(commands) };
        if kind != Kind::Command {
            return Err(self.wrong(
                "commands",
                "[commands] is for kind = \"command\"; an app is started from the desktop",
            ));
        }
        for (name, value) in listed {
            let path = format!("commands.{name}");
            let runs_with = match value {
                toml::Value::String(runs_with) => runs_with.clone(),
                toml::Value::Table(inner) => {
                    self.only(&path, inner, COMMAND_KEYS)?;
                    match inner.get("runs_with") {
                        None => "sandbox".to_string(),
                        Some(value) => value.as_str().map(str::to_string).ok_or_else(|| {
                            self.wrong(&path, "`runs_with` is \"sandbox\" or \"your-access\"")
                        })?,
                    }
                }
                _ => {
                    return Err(self.wrong(
                        &path,
                        format!("`{name}` is \"sandbox\" or \"your-access\", or a table"),
                    ));
                }
            };
            commands.insert(name.clone(), runs_with);
        }
        Ok(commands)
    }

    fn service(
        &self,
        table: &toml::Table,
        kind: Kind,
    ) -> Result<Option<serde_json::Map<String, Json>>, Problem> {
        let Some(service) = self.table(table, "service")? else { return Ok(None) };
        if kind != Kind::Service {
            return Err(self.wrong("service", "[service] is for kind = \"service\""));
        }
        self.only("service", service, SERVICE_KEYS)?;
        let mut settings = serde_json::Map::new();
        for (key, value) in service {
            settings.insert(key.clone(), self.json(&format!("service.{key}"), value)?);
        }
        Ok(Some(settings))
    }

    fn folders(&self, table: &toml::Table) -> Result<Vec<String>, Problem> {
        let Some(files) = self.table(table, "files")? else { return Ok(Vec::new()) };
        self.only("files", files, FILES_KEYS)?;
        let Some(value) = files.get("folders") else { return Ok(Vec::new()) };
        let folders: Option<Vec<String>> = value
            .as_array()
            .and_then(|items| items.iter().map(|item| item.as_str().map(str::to_string)).collect());
        let folders = folders
            .ok_or_else(|| self.wrong("files.folders", "`folders` is a list of folder names"))?;
        for (i, folder) in folders.iter().enumerate() {
            let path = format!("files.folders.{i}");
            check_bundle_path(folder).map_err(|why| self.wrong(&path, why))?;
            let top = folder.split('/').next().unwrap_or_default();
            if OWN_FOLDERS.contains(&top) || top == dkv::MANIFEST {
                return Err(self.wrong(
                    &path,
                    format!("`{top}` in a bundle is made from the project's other files"),
                ));
            }
        }
        Ok(folders)
    }

    /// `value` as JSON, which has no dates.
    fn json(&self, path: &str, value: &toml::Value) -> Result<Json, Problem> {
        Ok(match value {
            toml::Value::String(text) => Json::from(text.as_str()),
            toml::Value::Integer(number) => Json::from(*number),
            toml::Value::Boolean(flag) => Json::from(*flag),
            toml::Value::Float(number) => {
                serde_json::Number::from_f64(*number)
                    .map(Json::Number)
                    .ok_or_else(|| self.wrong(path, "a number that is not a number"))?
            }
            toml::Value::Datetime(_) => {
                return Err(self.wrong(path, "a date has no place in a manifest; write text"));
            }
            toml::Value::Array(items) => {
                let items = items.iter().map(|item| self.json(path, item));
                Json::Array(items.collect::<Result<_, _>>()?)
            }
            toml::Value::Table(table) => {
                let mut object = serde_json::Map::new();
                for (key, value) in table {
                    object.insert(key.clone(), self.json(path, value)?);
                }
                Json::Object(object)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "id = \"org.example.notes\"\nname = \"Notes\"\n\
                         icon = \"accessories-text-editor\"\nsdk = \"1.1\"\n";

    fn with(more: &str) -> std::result::Result<Bundle, Problem> {
        Bundle::parse(&format!("{NOTES}{more}"))
    }

    fn wrong(more: &str) -> Problem {
        with(more).unwrap_err()
    }

    #[test]
    fn its_page_names_every_key() {
        let page = include_str!("../../../../../docs/man/bundle.toml.5.scd");
        for key in KEYS {
            assert!(page.contains(&format!("\n*{key}* = ")), "{key}");
        }
        let lists =
            [PERMISSION_KEYS, DATA_KEYS, FILES_KEYS, COMMAND_KEYS, SERVICE_KEYS, &Kind::WORDS];
        for word in lists.into_iter().flatten() {
            let bold = page.contains(&format!("*{word}*"));
            assert!(bold || page.contains(&format!("_\"{word}\"_")), "{word}");
        }
    }

    #[test]
    fn what_it_says_is_read() {
        let bundle = with(
            "short_name = \"notes\"\n[permissions]\nnetwork.outbound = \"Syncs your notes.\"\n\
             notifications = { why = \"Reminds you.\", need = \"optional\" }\n\
             \"files.folder\" = { why = \"Saves.\", folders = { documents = \"read\" } }\n",
        )
        .unwrap();
        assert_eq!((bundle.sdk.as_str(), bundle.kind), ("1.1", Kind::App));
        assert_eq!(bundle.short_name.as_deref(), Some("notes"));
        let names: Vec<&str> = bundle.permissions.keys().map(String::as_str).collect();
        assert_eq!(names, ["files.folder", "network.outbound", "notifications"]);
        assert_eq!(
            bundle.permissions["network.outbound"].why.as_deref(),
            Some("Syncs your notes.")
        );
        assert_eq!(bundle.permissions["notifications"].need.as_deref(), Some("optional"));
        assert_eq!(bundle.permissions["files.folder"].takes["folders"]["documents"], "read");
        assert_eq!(bundle.line("permissions.notifications"), 8);
    }

    #[test]
    fn a_key_it_does_not_know_is_refused_with_the_nearest_and_its_line() {
        for (more, line, written, meant) in [
            ("sumary = \"x\"\n", 5, "sumary", "summary"),
            ("[permissions]\nnotification = \"x\"\n", 6, "notification", "notifications"),
            ("[permissions]\nnetwork.outbond = \"x\"\n", 6, "network.outbond", "network.outbound"),
            ("[permissions]\nnotifications = { whi = \"x\" }\n", 6, "whi", "why"),
            ("[data]\ncach = true\n", 6, "cach", "cache"),
            ("kind = \"servic\"\n", 5, "servic", "service"),
        ] {
            let problem = wrong(more);
            assert_eq!(problem.line, line, "{more}: {}", problem.message);
            let near = problem.suggestion.unwrap();
            assert_eq!((near.written.as_str(), near.meant.as_str()), (written, meant), "{more}");
        }
    }

    #[test]
    fn what_breaks_a_rule_is_refused_on_its_line() {
        for (more, line, part) in [
            ("[permissions]\nnotifications = \"\"\n", 6, "needs a reason"),
            ("[permissions]\nnetwork.listen = { ports = [80] }\n", 6, "needs a reason"),
            ("[permissions]\n\"devices.camera\" = \"x\"\n", 6, "comes with Dukovo"),
            ("short_name = 1\n", 5, "is text"),
            ("arguments_reach_data = 1\n", 5, "true or false"),
            ("[actions]\nkind = []\n", 5, "unknown field `kind`"),
            ("[commands]\na = \"sandbox\"\n", 5, "kind = \"command\""),
            ("[files]\nfolders = [\"bin\"]\n", 6, "made from the project"),
            ("[files]\nfolders = [\"../x\"]\n", 6, "not a path"),
        ] {
            let problem = wrong(more);
            assert_eq!(problem.line, line, "{more}: {}", problem.message);
            assert!(problem.message.contains(part), "{more}: {}", problem.message);
        }
        let problem = Bundle::parse("id = \"org.example.a\"\nname = \n").unwrap_err();
        assert_eq!(problem.line, 2, "a file that is no TOML names the line");
        let big = "#".repeat(FILE_MAX + 1);
        assert!(Bundle::parse(&big).unwrap_err().message.contains("bigger"));
    }

    #[test]
    fn an_sdk_is_a_release_and_an_icon_is_a_name_or_a_picture() {
        for icon in ["accessories-calculator", "icon.svg", "art/icon.png"] {
            let text = NOTES.replace("accessories-text-editor", icon);
            assert_eq!(Bundle::parse(&text).unwrap().icon, icon);
        }
        for icon in ["icon.jpg", "../icon.svg", "Big Icon"] {
            let text = NOTES.replace("accessories-text-editor", icon);
            assert_eq!(Bundle::parse(&text).unwrap_err().line, 3, "{icon}");
        }
        for sdk in ["1", "1.1.1", "one.two", "1.x"] {
            let text = NOTES.replace("1.1", sdk);
            assert!(Bundle::parse(&text).unwrap_err().message.contains("sdk"), "{sdk}");
        }
    }

    #[test]
    fn a_bundle_of_files_needs_no_icon_and_the_tree_needs_no_sdk() {
        let files = "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\n\
                     version = \"1.0.0\"\n[files]\nfolders = [\"fonts\"]\n";
        let bundle = Bundle::parse(files).unwrap();
        assert_eq!((bundle.kind, bundle.sdk.as_str()), (Kind::Files, ""));
        assert_eq!(bundle.folders, ["fonts"]);
        let folder = std::env::temp_dir().join(format!("app-build-nosdk-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(FILE), files).unwrap();
        let error = Bundle::read(&folder).unwrap_err();
        let _ = std::fs::remove_dir_all(&folder);
        assert!(error.message.contains("has no `sdk` line"), "{error}");
    }
}
