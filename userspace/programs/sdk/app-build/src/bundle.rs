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
use sdk_index::Number;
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
    "app",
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
    "fonts",
    "opens",
    "types",
    "added_launchers",
    "settings",
    "file_actions",
    "start",
    "search",
    "notices",
    "shortcuts",
    "actions",
    "provides",
    "uses",
    "update",
    "publish",
];

/// The keys of a permission written as a table.
pub const PERMISSION_KEYS: &[&str] = &["why", "need", "folders", "ports", "apps"];

/// The keys of `[data]`.
pub const DATA_KEYS: &[&str] = &["settings", "data", "cache", "skip_in_backup"];

/// The keys of `[added_launchers]`.
pub const ADDED_LAUNCHERS_KEYS: &[&str] = &["arguments"];

/// The keys of `[publish]`.
pub const PUBLISH_KEYS: &[&str] = &["to", "address", "key", "page"];

/// The word of `publish.to` for the project's own repository on GitHub: its
/// releases, and its site on GitHub Pages.
pub const GITHUB: &str = "github";

/// The keys of `[files]`.
pub const FILES_KEYS: &[&str] = &["folders"];

/// The keys of a page of `[[settings]]`.
pub const PAGE_KEYS: &[&str] = &["id", "title", "icon", "model", "keys", "steps", "search"];

/// The keys that go into the manifest's `entries` as they are written
/// (ADR 1291).
pub const ADDS: &[&str] = &["file_actions", "start", "search", "notices", "shortcuts"];

/// The keys of `[fonts]`.
pub const FONTS_KEYS: &[&str] = &["folder"];

/// The keys of `[app]`.
pub const APP_KEYS: &[&str] = &["keywords", "terminal"];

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

/// What of a bundle `dukovo` and the signing make themselves, which `[files]`
/// and `[fonts]` may not name, and `target`, where the bundle is made.
const OWN_FOLDERS: &[&str] = &[
    "bin",
    "resources",
    "i18n",
    "skills",
    "licenses",
    "target",
    dkv::MANIFEST,
    dkv::sums::LIST,
    dkv::sums::SIGNATURE,
    dkv::sbom::SBOM,
    dkv::rollover::FILE,
];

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

/// A page of the app's own in Settings (ADR 1273): which settings stand on
/// it. The rest of it comes from the code ([`crate::settings`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// Its ID, one word.
    pub id: String,
    /// Its title, in English.
    pub title: String,
    /// The name of an icon of the system's set.
    pub icon: Option<String>,
    /// The name of the file of the settings it shows, which an app with one
    /// need not say.
    pub model: Option<String>,
    /// Its rows, in order: a setting by its key, a heading after `#`, or a
    /// button by the ID of the command it opens the app at.
    pub keys: Vec<String>,
    /// What one press changes a number by, where that is not 1.
    pub steps: BTreeMap<String, f64>,
    /// Other words it is found by.
    pub search: Vec<String>,
}

/// Where `dukovo publish` puts the app (ADR 1248). Its update feed is there
/// too, so the manifest's `update` is made from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publish {
    /// [`GITHUB`], or a folder that a web server serves.
    pub to: String,
    /// The address people find it at.
    pub address: String,
    /// The public half of the key that signs the app and its feed.
    pub key: String,
    /// Whether `dukovo` makes a page of the app there.
    pub page: bool,
}

/// What `bundle.toml` says.
#[derive(Clone, Debug, Default, PartialEq)]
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
    /// Whether an app with windows works in a terminal too, `terminal` of
    /// `[app]`: it then needs no desktop, and `display` is optional for it.
    pub terminal: bool,
    /// The words that people find an app with windows by besides its name,
    /// `keywords` of `[app]`.
    pub keywords: Vec<String>,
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
    pub data: Option<BTreeMap<String, Json>>,
    /// Whether the arguments it is run with can run code or reach its data.
    pub arguments_reach_data: bool,
    /// The commands of a `command`, each with how it runs.
    pub commands: BTreeMap<String, String>,
    /// The settings of a `service`.
    pub service: Option<serde_json::Map<String, Json>>,
    /// The folders of the project to carry along.
    pub folders: Vec<String>,
    /// The folder of the project with the fonts that a bundle of files
    /// brings for every program, `folder` of `[fonts]` (ADR 1313).
    pub fonts: Option<String>,
    /// The files and links it opens, as `manifest.json` has them in
    /// `entries`.
    pub opens: Option<Json>,
    /// The kinds of files it brings, as `manifest.json` has them there.
    pub types: Option<Json>,
    /// How the launchers start that the app adds while it runs, as
    /// `manifest.json` has them there. The program is the app's own.
    pub added_launchers: Option<serde_json::Map<String, Json>>,
    /// Its pages in Settings.
    pub settings: Vec<Page>,
    /// What it adds to the system beside these, the keys of [`ADDS`] that
    /// it has, each as `manifest.json` has it in `entries`.
    pub adds: Vec<(&'static str, Json)>,
    /// What the app is to AI clients.
    pub actions: Declared,
    /// The interfaces and sockets it offers, as `manifest.json` has them.
    pub provides: Option<Json>,
    /// The interfaces and sockets it talks to, as `manifest.json` has them.
    pub uses: Option<Json>,
    /// Its own update feed, as `manifest.json` has it.
    pub update: Option<Json>,
    /// Where it is published.
    pub publish: Option<Publish>,
    /// Where each key is, by its dotted path, such as
    /// `permissions.network.outbound.why`.
    pub places: BTreeMap<String, At>,
}

/// A place in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    /// The line, from 1.
    pub line: usize,
    /// The character of the line, from 1.
    pub column: usize,
}

impl At {
    /// Where a file begins.
    pub const START: At = At { line: 1, column: 1 };

    /// Where the byte `offset` of `text` is.
    #[must_use]
    pub fn of(text: &str, offset: usize) -> At {
        let before = text.get(..offset).unwrap_or(text);
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        At { line: before.matches('\n').count() + 1, column: before[start..].chars().count() + 1 }
    }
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
    /// Where: at the key that is wrong, or the one whose value is.
    pub at: At,
    /// What is wrong, in a sentence without its full stop.
    pub message: String,
    /// A name it was probably meant to be.
    pub suggestion: Option<Suggestion>,
}

impl Problem {
    fn new(at: At, message: impl Into<String>) -> Problem {
        Problem { at, message: message.into(), suggestion: None }
    }

    /// The problem as an error that names the file at `path`.
    #[must_use]
    pub fn error(&self, path: &Path) -> Error {
        let line = self.at.line;
        let error = Error::new(format!("{}:{line}: {}", path.display(), self.message));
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
        bundle.names_its_sdk().map_err(|problem| Error {
            message: format!("{}: {}", path.display(), problem.message),
            ..problem
        })?;
        Ok(bundle)
    }

    /// Holds that the file names its SDK, which only the tree's own builds
    /// need not.
    ///
    /// # Errors
    ///
    /// If it does not, with the line to add.
    pub fn names_its_sdk(&self) -> Result<()> {
        if !self.sdk.is_empty() {
            return Ok(());
        }
        Err(Error::new("it has no `sdk` line").hint(format!(
            "Add one that names the SDK, such as sdk = \"{}\".",
            sdk_of_this_release()
        )))
    }

    /// What the text of a `bundle.toml` says.
    ///
    /// # Errors
    ///
    /// The first thing wrong with it.
    pub fn parse(text: &str) -> std::result::Result<Bundle, Problem> {
        if text.len() > FILE_MAX {
            return Err(Problem::new(At::START, format!("it is bigger than {FILE_MAX} bytes")));
        }
        let table: toml::Table = text.parse().map_err(|why: toml::de::Error| {
            let at = why.span().map_or(At::START, |span| At::of(text, span.start));
            Problem::new(at, in_words(why.message(), text, at))
        })?;
        let places = places_of(text);
        let mut reader = Reader { places: &places };
        let mut bundle = reader.bundle(&table)?;
        bundle.places = places;
        Ok(bundle)
    }

    /// Where the key `path` is, or the nearest table above it.
    #[must_use]
    pub fn at(&self, path: &str) -> At {
        place_of(&self.places, path)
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
///
/// # Panics
///
/// Never: the build gives the program a version.
#[must_use]
pub fn sdk_of_this_release() -> String {
    let number = Number::of_version(env!("CARGO_PKG_VERSION"));
    number.expect("a program's version is one").to_string()
}

/// What the TOML reader's `message` about the place `at` of `text` means to
/// a person who may not know TOML, for the mistakes that people make. Any
/// other is said in the reader's own words.
pub(crate) fn in_words(message: &str, text: &str, at: At) -> String {
    let line = text.lines().nth(at.line - 1).unwrap_or_default();
    let (key, value) = line.split_once('=').unwrap_or((line, ""));
    let (key, value) = (key.trim(), value.split('#').next().unwrap_or_default().trim());
    let is = |start: &str| message.starts_with(start);
    if is("invalid basic string") || is("invalid literal string") {
        "the text has no quote at its end".into()
    } else if is("string values must be quoted") && value.is_empty() {
        format!("`{key}` has no value after the `=`")
    } else if is("string values must be quoted") || is("invalid float") || is("invalid integer") {
        format!("the value of `{key}` is no number: text stands in double quotes")
    } else if is("key with no value") {
        "there is no `=` between the key and its value".into()
    } else if is("duplicate key") {
        format!("`{key}` is there twice")
    } else if is("unclosed table") {
        "the name of the table has no `]` at its end".into()
    } else if is("unclosed array") {
        "the list has no `]` at its end".into()
    } else {
        message.replace('\n', "; ")
    }
}

/// Where the key `path` is, or the nearest table above it, or the start.
pub(crate) fn place_of(places: &BTreeMap<String, At>, path: &str) -> At {
    let mut path = path;
    loop {
        if let Some(at) = places.get(path) {
            return *at;
        }
        match path.rsplit_once('.') {
            Some((parent, _)) => path = parent,
            None => return At::START,
        }
    }
}

/// Where every key of `text` is, by its dotted path. A key of a table
/// inside an array is under the array's path and its place, `provides.0.to`.
pub(crate) fn places_of(text: &str) -> BTreeMap<String, At> {
    fn walk(
        text: &str,
        prefix: &str,
        table: &toml::de::DeTable<'_>,
        places: &mut BTreeMap<String, At>,
    ) {
        for (key, value) in table {
            let path = if prefix.is_empty() {
                key.get_ref().to_string()
            } else {
                format!("{prefix}.{}", key.get_ref())
            };
            places.entry(path.clone()).or_insert_with(|| At::of(text, key.span().start));
            match value.get_ref() {
                toml::de::DeValue::Table(inner) => walk(text, &path, inner, places),
                toml::de::DeValue::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        let path = format!("{path}.{i}");
                        places.insert(path.clone(), At::of(text, item.span().start));
                        if let toml::de::DeValue::Table(inner) = item.get_ref() {
                            walk(text, &path, inner, places);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut places = BTreeMap::new();
    // The text parsed already, so this cannot fail.
    if let Ok(table) = toml::de::DeTable::parse(text) {
        walk(text, "", table.get_ref(), &mut places);
    }
    places
}

/// Reads the values of a parsed file, naming the place of what is wrong.
struct Reader<'a> {
    places: &'a BTreeMap<String, At>,
}

impl Reader<'_> {
    fn wrong(&self, path: &str, message: impl Into<String>) -> Problem {
        Problem::new(place_of(self.places, path), message)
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
        self.text(table, key)?
            .ok_or_else(|| Problem::new(At::START, format!("it has no `{key}` line")))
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
        // An install refuses the second kind of ID, which the app itself has
        // while it runs from its folder.
        check_id(&id)
            .and_then(|()| dkv::develop::check_id(&id))
            .map_err(|why| self.wrong("id", why))?;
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
        let (terminal, keywords) = self.app(table, kind)?;
        let commands = self.commands(table, kind)?;
        let service = self.service(table, kind)?;
        let json = |key: &str| table.get(key).map(|value| self.json(key, value)).transpose();
        Ok(Bundle {
            id,
            name,
            icon,
            sdk,
            kind,
            terminal,
            keywords,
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
            fonts: self.fonts(table, kind)?,
            opens: json("opens")?,
            types: json("types")?,
            added_launchers: self.added_launchers(table, kind)?,
            settings: self.pages(table)?,
            adds: ADDS
                .iter()
                .filter_map(|&key| json(key).transpose().map(|value| value.map(|v| (key, v))))
                .collect::<Result<_, _>>()?,
            actions,
            provides: json("provides")?,
            uses: json("uses")?,
            update: json("update")?,
            publish: self.publish(table)?,
            places: BTreeMap::new(),
        })
    }

    /// The table of the launchers that the app adds, which only an app of
    /// windows does.
    fn added_launchers(
        &self,
        table: &toml::Table,
        kind: Kind,
    ) -> Result<Option<serde_json::Map<String, Json>>, Problem> {
        let Some(added) = self.table(table, "added_launchers")? else { return Ok(None) };
        if kind != Kind::App {
            let why = "[added_launchers] is for an app of windows";
            return Err(self.wrong("added_launchers", why));
        }
        self.settings("added_launchers", added, ADDED_LAUNCHERS_KEYS).map(Some)
    }

    /// The keys of `table`, at `at`, as `manifest.json` has them, none of
    /// which is missing in `known`.
    fn settings(
        &self,
        at: &str,
        table: &toml::Table,
        known: &[&str],
    ) -> Result<serde_json::Map<String, Json>, Problem> {
        self.only(at, table, known)?;
        let keys = table.iter();
        keys.map(|(key, value)| Ok((key.clone(), self.json(&format!("{at}.{key}"), value)?)))
            .collect()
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

    /// An SDK's number is the release of Dukovo it belongs to, `1.1`, or a
    /// beta of it, `1.1-beta.1`.
    fn sdk(&self, sdk: &str) -> Result<(), Problem> {
        if sdk.is_empty() || sdk.parse::<Number>().is_ok() {
            return Ok(());
        }
        Err(self.wrong(
            "sdk",
            format!(
                "`sdk` is a release such as \"1.1\", or a beta of one such as \"1.1-beta.1\", not \
                 `{}`",
                sdk.escape_debug()
            ),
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

    fn data(&self, table: &toml::Table) -> Result<Option<BTreeMap<String, Json>>, Problem> {
        let Some(data) = self.table(table, "data")? else { return Ok(None) };
        self.only("data", data, DATA_KEYS)?;
        let mut kept = BTreeMap::new();
        for (key, value) in data {
            let path = format!("data.{key}");
            let value = if key == "skip_in_backup" {
                // The manifest's reader holds each folder to its rules.
                self.json(&path, value)?
            } else {
                let kept = value.as_bool();
                Json::from(
                    kept.ok_or_else(|| self.wrong(&path, format!("`{key}` is true or false")))?,
                )
            };
            kept.insert(key.clone(), value);
        }
        Ok(Some(kept))
    }

    fn publish(&self, table: &toml::Table) -> Result<Option<Publish>, Problem> {
        let Some(publish) = self.table(table, "publish")? else { return Ok(None) };
        self.only("publish", publish, PUBLISH_KEYS)?;
        if table.contains_key("update") {
            return Err(self.wrong(
                "update",
                "`[publish]` says where the app updates from; take `update` out",
            ));
        }
        let text = |key: &str| match publish.get(key) {
            Some(toml::Value::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
            Some(_) => Err(self.wrong(
                &format!("publish.{key}"),
                format!("`publish.{key}` is a text, and not an empty one"),
            )),
            None => Err(self.wrong("publish", format!("`[publish]` has no `{key}`"))),
        };
        let to = text("to")?;
        if to != GITHUB && !to.contains(['/', '\\']) {
            return Err(self.wrong(
                "publish.to",
                format!(
                    "`publish.to` is \"{GITHUB}\" or the path of a folder, such as \"../site/notes\""
                ),
            ));
        }
        let page = match publish.get("page") {
            None => true,
            Some(toml::Value::Boolean(page)) => *page,
            Some(_) => return Err(self.wrong("publish.page", "`publish.page` is true or false")),
        };
        Ok(Some(Publish { to, address: text("address")?, key: text("key")?, page }))
    }

    /// What `[app]` says: whether the app works in a terminal too, and the
    /// words it is found by.
    fn app(&self, table: &toml::Table, kind: Kind) -> Result<(bool, Vec<String>), Problem> {
        let Some(app) = self.table(table, "app")? else { return Ok((false, Vec::new())) };
        if kind != Kind::App {
            return Err(self.wrong("app", "[app] is for kind = \"app\", a program with windows"));
        }
        self.only("app", app, APP_KEYS)?;
        let terminal = match app.get("terminal") {
            None => false,
            Some(toml::Value::Boolean(terminal)) => *terminal,
            Some(_) => return Err(self.wrong("app.terminal", "`app.terminal` is true or false")),
        };
        let keywords = match app.get("keywords") {
            None => Some(Vec::new()),
            Some(toml::Value::Array(words)) => {
                words.iter().map(|word| word.as_str().map(str::to_string)).collect()
            }
            Some(_) => None,
        };
        let keywords = keywords.ok_or_else(|| {
            self.wrong("app.keywords", "`app.keywords` is a list of words, each in double quotes")
        })?;
        Ok((terminal, keywords))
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
        self.settings("service", service, SERVICE_KEYS).map(Some)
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
            self.carried(&format!("files.folders.{i}"), folder)?;
        }
        Ok(folders)
    }

    /// The pages of `[[settings]]`.
    fn pages(&self, table: &toml::Table) -> Result<Vec<Page>, Problem> {
        let Some(value) = table.get("settings") else { return Ok(Vec::new()) };
        let tables: Option<Vec<&toml::Table>> =
            value.as_array().and_then(|pages| pages.iter().map(toml::Value::as_table).collect());
        let tables =
            tables.ok_or_else(|| self.wrong("settings", "each page is a table [[settings]]"))?;
        let mut pages = Vec::new();
        for (i, page) in tables.into_iter().enumerate() {
            let path = format!("settings.{i}");
            self.only(&path, page, PAGE_KEYS)?;
            let wrong = |key: &str, why: &str| self.wrong(&format!("{path}.{key}"), why);
            let text = |key: &str| match page.get(key) {
                None => Ok(None),
                Some(toml::Value::String(text)) => Ok(Some(text.clone())),
                Some(_) => Err(wrong(key, &format!("`{key}` is text in double quotes"))),
            };
            let needed = |key: &str| {
                let none = || self.wrong(&path, format!("a page of settings has its `{key}`"));
                text(key)?.ok_or_else(none)
            };
            let texts = |key: &str| {
                let Some(value) = page.get(key) else { return Ok(Vec::new()) };
                let texts: Option<Vec<String>> = value.as_array().and_then(|items| {
                    items.iter().map(|item| item.as_str().map(str::to_owned)).collect()
                });
                texts.ok_or_else(|| wrong(key, &format!("`{key}` is a list of texts")))
            };
            let number = |value: &toml::Value| match value {
                toml::Value::Integer(number) => Some(*number as f64),
                toml::Value::Float(number) => number.is_finite().then_some(*number),
                _ => None,
            };
            let steps: Option<BTreeMap<String, f64>> = match page.get("steps") {
                None => Some(BTreeMap::new()),
                Some(steps) => steps.as_table().and_then(|steps| {
                    steps.iter().map(|(key, step)| Some((key.clone(), number(step)?))).collect()
                }),
            };
            pages.push(Page {
                id: needed("id")?,
                title: needed("title")?,
                icon: text("icon")?,
                model: text("model")?,
                keys: texts("keys")?,
                steps: steps.ok_or_else(|| {
                    wrong("steps", "`steps` has a number for each key, such as { zoom = 0.25 }")
                })?,
                search: texts("search")?,
            });
        }
        Ok(pages)
    }

    /// The folder of `[fonts]`, which only a bundle without a program has:
    /// what every program reads comes with nothing beside it.
    fn fonts(&self, table: &toml::Table, kind: Kind) -> Result<Option<String>, Problem> {
        let Some(fonts) = self.table(table, "fonts")? else { return Ok(None) };
        self.only("fonts", fonts, FONTS_KEYS)?;
        if kind != Kind::Files {
            return Err(self.wrong(
                "fonts",
                "`[fonts]` brings fonts for every program, which a bundle of its own does, of \
                 kind = \"files\"; fonts for this app alone go into `[files]`",
            ));
        }
        if table.contains_key("files") {
            return Err(self.wrong(
                "files",
                "a bundle that brings fonts holds nothing else: put the folders of `[files]` \
                 into a bundle of their own",
            ));
        }
        let folder = match fonts.get("folder") {
            Some(toml::Value::String(folder)) => folder,
            Some(_) => {
                return Err(self.wrong("fonts.folder", "`folder` is text in double quotes"));
            }
            None => {
                return Err(self.wrong(
                    "fonts",
                    "`[fonts]` names the project's folder of fonts: folder = \"fonts\"",
                ));
            }
        };
        self.carried("fonts.folder", folder)?;
        Ok(Some(folder.clone()))
    }

    /// Holds that `folder`, the value of the key `path`, is one of the project
    /// that can go into the bundle as it is.
    fn carried(&self, path: &str, folder: &str) -> Result<(), Problem> {
        check_bundle_path(folder).map_err(|why| self.wrong(path, why))?;
        let top = folder.split('/').next().unwrap_or_default();
        // Two names that differ in case alone are one folder on macOS and
        // Windows.
        if OWN_FOLDERS.iter().any(|own| own.eq_ignore_ascii_case(top)) {
            return Err(self.wrong(
                path,
                format!("`dukovo` makes `{top}` itself, so it is none to carry along"),
            ));
        }
        Ok(())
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
mod known;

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
        let lists = [
            APP_KEYS,
            PERMISSION_KEYS,
            DATA_KEYS,
            PUBLISH_KEYS,
            FILES_KEYS,
            FONTS_KEYS,
            COMMAND_KEYS,
            SERVICE_KEYS,
        ];
        for word in lists.into_iter().flatten().chain(&Kind::WORDS) {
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
        assert_eq!(bundle.at("permissions.notifications"), At { line: 8, column: 1 });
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
            assert_eq!(problem.at.line, line, "{more}: {}", problem.message);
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
            ("[files]\nfolders = [\"bin\"]\n", 6, "none to carry along"),
            ("[files]\nfolders = [\"Resources/x\"]\n", 6, "none to carry along"),
            ("[files]\nfolders = [\"signature\"]\n", 6, "none to carry along"),
            ("[files]\nfolders = [\"target\"]\n", 6, "none to carry along"),
            ("[files]\nfolders = [\"../x\"]\n", 6, "not a path"),
        ] {
            let problem = wrong(more);
            assert_eq!(problem.at.line, line, "{more}: {}", problem.message);
            assert!(problem.message.contains(part), "{more}: {}", problem.message);
        }
        let problem = Bundle::parse("id = \"org.example.a\"\nname = \n").unwrap_err();
        assert_eq!(problem.at.line, 2, "a file that is no TOML names the line");
        let big = "#".repeat(FILE_MAX + 1);
        assert!(Bundle::parse(&big).unwrap_err().message.contains("bigger"));
    }

    #[test]
    fn only_a_bundle_of_files_alone_brings_fonts_and_it_brings_nothing_beside() {
        let fonts = |more: &str| {
            Bundle::parse(&format!(
                "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\n{more}"
            ))
        };
        let good = fonts("[fonts]\nfolder = \"share/fonts\"\n").unwrap();
        assert_eq!(good.fonts.as_deref(), Some("share/fonts"));
        assert_eq!(fonts("").unwrap().fonts, None);
        for (more, line, words) in [
            ("[fonts]\n", 4, "folder = "),
            ("[fonts]\nfolder = 1\n", 5, "double quotes"),
            ("[fonts]\nfolder = \"../fonts\"\n", 5, "not a path"),
            ("[fonts]\nfolder = \"licenses\"\n", 5, "none to carry along"),
            ("[fonts]\nfolders = [\"fonts\"]\n", 5, "not a key"),
            ("[files]\nfolders = [\"a\"]\n[fonts]\nfolder = \"b\"\n", 4, "nothing else"),
        ] {
            let problem = fonts(more).unwrap_err();
            assert_eq!(problem.at.line, line, "{more}: {}", problem.message);
            assert!(problem.message.contains(words), "{more}: {}", problem.message);
        }
        let app = wrong("[fonts]\nfolder = \"fonts\"\n");
        assert!(app.message.contains("kind = \"files\""), "{}", app.message);
    }

    #[test]
    fn an_app_says_that_it_works_in_a_terminal_and_what_it_is_found_by() {
        assert!(!with("").unwrap().terminal);
        assert!(!with("[app]\n").unwrap().terminal);
        assert!(with("[app]\nterminal = true\n").unwrap().terminal);
        let found = with("[app]\nkeywords = [\"snake\", \"maze\"]\n").unwrap();
        assert_eq!((found.keywords, found.terminal), (vec!["snake".into(), "maze".into()], false));
        for (more, line, said) in [
            ("[app]\nterminal = \"yes\"\n", 6, "true or false"),
            ("[app]\nterminals = true\n", 6, "not a key of [app]"),
            ("[app]\nkeywords = \"snake\"\n", 6, "a list of words"),
            ("[app]\nkeywords = [\"snake\", 2]\n", 6, "a list of words"),
            ("kind = \"command\"\n[app]\nterminal = true\n", 6, "kind = \"app\""),
        ] {
            let problem = wrong(more);
            assert_eq!(problem.at.line, line, "{more}");
            assert!(problem.message.contains(said), "{}", problem.message);
        }
    }

    #[test]
    fn where_it_is_published_is_said_once_and_whole() {
        let publish = "[publish]\nto = \"github\"\naddress = \"https://alex.example.org/notes/\"\n\
                       key = \"RWS4\"\n";
        let read = with(publish).unwrap().publish.unwrap();
        assert_eq!((read.to.as_str(), read.key.as_str(), read.page), (GITHUB, "RWS4", true));
        assert!(!with(&format!("{publish}page = false\n")).unwrap().publish.unwrap().page);
        assert_eq!(with("").unwrap().publish, None);
        for (more, line, said) in [
            (publish.replace("github", "gitlab"), 6, "the path of a folder"),
            (publish.replace("key = \"RWS4\"\n", ""), 5, "`[publish]` has no `key`"),
            (publish.replace("\"RWS4\"", "7"), 8, "`publish.key` is a text, and not an empty one"),
            (format!("{publish}page = \"no\"\n"), 9, "`publish.page` is true or false"),
            (format!("{publish}adress = \"\"\n"), 9, "`adress` is not a key of [publish]"),
            (format!("{publish}[update]\nfeed = \"\"\n"), 9, "take `update` out"),
        ] {
            let problem = wrong(&more);
            assert!(problem.message.contains(said), "{}", problem.message);
            assert_eq!(problem.at.line, line, "{}", problem.message);
        }
        assert!(with(&publish.replace("github", "../site/notes")).is_ok());
        let of_the_guide = with(include_str!("bundle/published.toml")).unwrap().publish.unwrap();
        assert_eq!(of_the_guide.address, "https://alex.github.io/notes/");
    }

    /// What the guides show is a bundle.toml that is read.
    #[test]
    fn the_guides_show_what_a_bundle_toml_takes() {
        let app = Bundle::parse(include_str!("bundle/guide_app.toml")).unwrap();
        assert_eq!(app.kind, Kind::App);
        let command = Bundle::parse(include_str!("bundle/guide_command.toml")).unwrap();
        assert_eq!(command.commands["wordcount"], "your-access");
        let service = Bundle::parse(include_str!("bundle/guide_service.toml")).unwrap();
        assert_eq!(service.kind, Kind::Service);
    }

    #[test]
    fn the_handbooks_app_opens_what_it_says() {
        let opens = with(include_str!("bundle/opens.toml")).unwrap().opens.unwrap();
        let types = serde_json::json!(["text/markdown", "text/plain"]);
        assert_eq!(opens, serde_json::json!([{"types": types, "role": "edit"}]));
    }

    #[test]
    fn the_handbooks_app_with_web_pages_uses_the_engine_and_the_network() {
        let app = with(include_str!("bundle/web_pages.toml")).unwrap();
        assert_eq!(
            app.uses,
            Some(serde_json::json!([{ "interface": "dukovo.web/1", "need": "required" }]))
        );
        assert!(app.permissions.contains_key("network.outbound"));
    }

    #[test]
    fn the_handbooks_app_adds_a_line_for_files_and_a_page_to_settings() {
        let adds = with(include_str!("bundle/file_actions.toml")).unwrap().adds;
        let count = serde_json::json!([{
            "id": "count",
            "name": "Count words",
            "types": ["text/*"],
            "arguments": ["--count"],
        }]);
        assert_eq!(adds, [("file_actions", count)]);
        let pages = with(include_str!("bundle/settings.toml")).unwrap().settings;
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn a_mistake_of_toml_is_said_in_words_a_person_knows() {
        for (text, line, words) in [
            ("id = \"a\nname = \"b\"\n", 1, "the text has no quote at its end"),
            ("id = 'a\n", 1, "the text has no quote at its end"),
            ("id = \"a\"\nname = \n", 2, "`name` has no value after the `=`"),
            ("id = \"a\"\nname = # none\n", 2, "`name` has no value after the `=`"),
            ("id = org.a.b\n", 1, "the value of `id` is no number: text stands in double quotes"),
            (
                "version = 1.0.0\n",
                1,
                "the value of `version` is no number: text stands in double quotes",
            ),
            ("id \"a\"\n", 1, "there is no `=` between the key and its value"),
            ("id = \"a\"\nid = \"b\"\n", 2, "`id` is there twice"),
            ("[permissions\nx = 1\n", 1, "the name of the table has no `]` at its end"),
            ("a = [1, 2\n", 1, "the list has no `]` at its end"),
        ] {
            let problem = Bundle::parse(text).unwrap_err();
            assert_eq!((problem.at.line, problem.message.as_str()), (line, words), "{text}");
        }
    }

    #[test]
    fn an_id_is_one_that_an_install_takes() {
        for id in ["notes", "org.Example.notes", "org.example.notes.dev"] {
            let problem = Bundle::parse(&NOTES.replace("org.example.notes", id)).unwrap_err();
            assert_eq!(problem.at, At { line: 1, column: 1 }, "{id}: {}", problem.message);
        }
    }

    #[test]
    fn a_place_is_counted_in_characters_from_one() {
        let text = "a = \"ä\" # ö\n\"b\" = { ü = 1 }\n";
        assert_eq!(At::of(text, 0), At { line: 1, column: 1 });
        assert_eq!(At::of(text, text.find('ü').unwrap()), At { line: 2, column: 9 });
        let places = places_of("one = { two = 1 }\n[three]\nfour = [{ five = 1 }]\n");
        assert_eq!(places["one.two"], At { line: 1, column: 9 });
        assert_eq!(places["three.four.0.five"], At { line: 3, column: 11 });
    }

    #[test]
    fn an_sdk_is_a_release_and_an_icon_is_a_name_or_a_picture() {
        for icon in ["accessories-calculator", "icon.svg", "art/icon.png"] {
            let text = NOTES.replace("accessories-text-editor", icon);
            assert_eq!(Bundle::parse(&text).unwrap().icon, icon);
        }
        for icon in ["icon.jpg", "../icon.svg", "Big Icon"] {
            let text = NOTES.replace("accessories-text-editor", icon);
            assert_eq!(Bundle::parse(&text).unwrap_err().at.line, 3, "{icon}");
        }
        let beta = NOTES.replace("1.1", "1.1-beta.2");
        assert_eq!(Bundle::parse(&beta).unwrap().sdk, "1.1-beta.2");
        for sdk in ["1", "1.1.1", "one.two", "1.x", "1.1-rc.1", "1.1-beta.2/.."] {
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
        assert!(error.message.ends_with("bundle.toml: it has no `sdk` line"), "{error}");
    }
}
