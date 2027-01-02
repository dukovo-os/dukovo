// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's project: what `bundle.toml`, `Cargo.toml` and the Fluent files
//! say of it, and the `manifest.json` made of them (ADR 1242).
//!
//! `dukovo` and `ob app` both make manifests here, so that an app is the
//! same bundle wherever it is built. What differs between the two is given:
//! who publishes an app that does not say ([`Defaults`]). The manifest is
//! held to manifest.json(5) by the same reader that installs it, and each of
//! its errors is named where it came from ([`Wrong`]): on a line of
//! `bundle.toml` or `Cargo.toml`, or in the folder of a language.
//! [`crate::stage`] puts the manifest in a folder with the rest of the
//! bundle and adds what the app offers AI clients.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dkv::actions::kept::{self, Kept};
use fluent_syntax::{ast, serializer};
use manifest::bundle::launchers::MADE_ID;
use manifest::bundle::{ICON_EXTENSIONS, VERSION};
use sdk_index::Number;
use serde_json::{Map, Value as Json, json};

use crate::bundle::{self, At, Bundle, Kind, Permission, in_words, place_of, places_of};
use crate::error::read;
use crate::settings::{Maker, Messages, Said};
use crate::{Context, Error, Result, system_commands};

/// Where a bundle keeps its icon, without the file's extension.
pub const ICON_AT: &str = "resources/app";

/// The biggest Fluent file read for translations.
const FLUENT_MAX: u64 = 1 << 20;
/// The app's `Cargo.toml`.
const CARGO: &str = "Cargo.toml";
/// The folder of the app's Fluent files.
const I18N: &str = "i18n";

/// The language of the texts that the manifest has outside of its
/// `translations`.
const ENGLISH: &str = "en-US";
/// The key of the keys an app asks to have everywhere, which its code says
/// too.
const SHORTCUTS: &str = "shortcuts";

/// What is wrong with a project, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    /// The file or folder, below the project's, or by its whole path when it
    /// is elsewhere, as a workspace's `Cargo.toml` is.
    pub file: PathBuf,
    /// The place in the file, when it is in one.
    pub at: Option<At>,
    /// What is wrong, in a sentence without its full stop.
    pub message: String,
    /// What to do about it.
    pub hint: Option<String>,
}

impl Wrong {
    /// What is wrong with the whole of `file`.
    pub(crate) fn new(file: impl Into<PathBuf>, message: impl Into<String>) -> Wrong {
        Wrong { file: file.into(), at: None, message: message.into(), hint: None }
    }

    pub(crate) fn at(mut self, at: At) -> Wrong {
        self.at = Some(at);
        self
    }

    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Wrong {
        self.hint = Some(hint.into());
        self
    }

    /// It as an error that names the file in `folder`, the project's.
    #[must_use]
    pub fn error(&self, folder: &Path) -> Error {
        let path = folder.join(&self.file);
        let place = self.at.map_or_else(String::new, |at| format!(":{}", at.line));
        let message = format!("{}{place}: {}", path.display(), self.message);
        Error { message, hint: self.hint.clone() }
    }
}

/// Where a line of the manifest came from.
#[derive(Clone, Debug)]
enum Origin {
    /// The key of `bundle.toml`, by its dotted path.
    Bundle(String),
    /// The key of `[package]` in `Cargo.toml`.
    Cargo(&'static str),
    /// The Fluent files of a language.
    Words(String),
}

/// What a manifest says of an app that does not say it itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defaults {
    /// Who publishes it.
    pub publisher: String,
    /// Its license.
    pub license: String,
    /// What it is in one line; the app's name when none.
    pub summary: Option<String>,
}

/// What `Cargo.toml` says of the app's package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CargoFile {
    /// The package's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its license, an SPDX expression.
    pub license: Option<String>,
    /// Its web site, or else its repository's address.
    pub homepage: Option<String>,
    /// What it is, in a sentence.
    pub description: Option<String>,
    /// Who wrote it, the first name without the address.
    pub author: Option<String>,
}

/// An app's project.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// Its folder.
    pub folder: PathBuf,
    /// Its `bundle.toml`.
    pub bundle: Bundle,
    /// Its `Cargo.toml`, which a bundle of files alone may be without.
    pub cargo: Option<CargoFile>,
}

impl Project {
    /// Reads the project in `folder`.
    ///
    /// # Errors
    ///
    /// If a file is missing or breaks a rule.
    pub fn read(folder: &Path) -> Result<Project> {
        let path = folder.join(bundle::FILE);
        let bundle = Bundle::parse(&read(&path)?).map_err(|problem| problem.error(&path))?;
        Project::of(folder, bundle).map_err(|wrong| wrong.error(folder))
    }

    /// The project in `folder` whose `bundle.toml` is `bundle`.
    ///
    /// # Errors
    ///
    /// What is wrong with its `Cargo.toml`.
    pub fn of(folder: &Path, bundle: Bundle) -> Result<Project, Wrong> {
        let cargo = if bundle.kind == Kind::Files && !folder.join(CARGO).exists() {
            None
        } else {
            Some(cargo_file(folder)?)
        };
        Ok(Project { folder: folder.to_path_buf(), bundle, cargo })
    }

    /// A program of the source tree as an app of its own, which a test
    /// installs: it has no `bundle.toml` or `Cargo.toml` to read.
    #[must_use]
    pub fn of_the_tree(folder: &Path, bundle: Bundle, package: &str) -> Project {
        let cargo = CargoFile {
            name: package.to_string(),
            version: "0.1.0".to_string(),
            ..CargoFile::default()
        };
        Project { folder: folder.to_path_buf(), bundle, cargo: Some(cargo) }
    }

    /// The name of the program in the bundle and of the command that runs
    /// it: the last part of the ID, as manifest.json(5)'s template names it.
    #[must_use]
    pub fn program(&self) -> &str {
        self.bundle.id.rsplit('.').next().unwrap_or(&self.bundle.id)
    }

    /// The app's version: `Cargo.toml`'s, or `bundle.toml`'s for a bundle
    /// without one.
    ///
    /// # Errors
    ///
    /// If neither says.
    pub fn version(&self) -> Result<&str> {
        self.cargo
            .as_ref()
            .map(|cargo| cargo.version.as_str())
            .or(self.bundle.version.as_deref())
            .ok_or_else(|| {
                Error::new(format!("{} has no version", self.folder.display()))
                    .hint("Add a line version = \"1.0.0\" to bundle.toml.")
            })
    }

    /// The bundle's icon as it stands in the bundle, none for an app without.
    #[must_use]
    pub fn icon_path(&self) -> Option<String> {
        if self.bundle.icon.is_empty() {
            return None;
        }
        let extension = self
            .bundle
            .icon_file()
            .and_then(|file| file.rsplit_once('.'))
            .map_or(ICON_EXTENSIONS[0], |(_, extension)| extension);
        Some(format!("{ICON_AT}.{}", extension.to_ascii_lowercase()))
    }

    /// The bundle's `manifest.json`, without its `actions`.
    ///
    /// # Errors
    ///
    /// The first few of what [`Project::made`] finds wrong, as one.
    pub fn manifest(&self, defaults: &Defaults) -> Result<String> {
        self.made(defaults).map_err(|wrongs| {
            let errors = wrongs.iter().take(3).map(|wrong| wrong.error(&self.folder));
            let (messages, hints): (Vec<_>, Vec<_>) =
                errors.map(|error| (error.message, error.hint)).unzip();
            Error { message: messages.join("\n"), hint: hints.into_iter().flatten().next() }
        })
    }

    /// The bundle's `manifest.json`, without its `actions`.
    ///
    /// # Errors
    ///
    /// Each rule of manifest.json(5) it breaks, where the project does.
    pub fn made(&self, defaults: &Defaults) -> Result<String, Vec<Wrong>> {
        let mut out = Writer::default();
        self.identity(&mut out, defaults).map_err(|wrong| vec![wrong])?;
        self.runs(&mut out);
        self.asks(&mut out);
        self.rest(&mut out).map_err(|wrong| vec![wrong])?;
        let (text, origins) = out.finish();
        match manifest::bundle::from_json(&text) {
            Ok(manifest) => match self.taken(&manifest) {
                wrongs if wrongs.is_empty() => Ok(text),
                wrongs => Err(wrongs),
            },
            Err(errors) => Err(self.refused(&errors, &origins)),
        }
    }

    /// The commands of `manifest` that a Dukovo has already, for which it would
    /// refuse to install the app.
    fn taken(&self, manifest: &manifest::bundle::Manifest) -> Vec<Wrong> {
        let names = manifest.commands.iter().map(|command| command.name.to_string());
        let taken = names.filter(|name| system_commands::has(name));
        taken
            .map(|name| {
                let what = format!("its command `{name}` is one of the system's own");
                let wrong = Wrong::new(bundle::FILE, what);
                if self.bundle.commands.contains_key(&name) {
                    let hint = "Give the command another name.";
                    wrong.at(self.bundle.at(&format!("commands.{name}"))).hint(hint)
                } else if self.bundle.kind == Kind::Command {
                    let hint = "Give the command a name of its own in `[commands]`, or the ID \
                                another last part.";
                    wrong.at(self.bundle.at("id")).hint(hint)
                } else {
                    let hint = "The command is named after the last part of the ID. Give the ID \
                                another one.";
                    wrong.at(self.bundle.at("id")).hint(hint)
                }
            })
            .collect()
    }

    /// The fields that say what the app is.
    fn identity(&self, out: &mut Writer, defaults: &Defaults) -> Result<(), Wrong> {
        let bundle = &self.bundle;
        let cargo = self.cargo.clone().unwrap_or_default();
        // The value that bundle.toml has under `key`, or else Cargo.toml's.
        let either = |own: &Option<String>, key: &str, theirs: Option<String>, cargo| match own {
            Some(own) => Some((own.clone(), Origin::Bundle(key.into()))),
            None => theirs.map(|text| (text, Origin::Cargo(cargo))),
        };
        out.field("manifest_version", &json!(VERSION), None);
        out.keyed("id", &json!(bundle.id));
        if let Some(short) = &bundle.short_name {
            out.keyed("short_name", &json!(short));
        }
        out.keyed("name", &json!(bundle.name));
        let description = cargo.description.as_deref().map(one_line);
        let (summary, origin) = either(&bundle.summary, "summary", description, "description")
            .unwrap_or_else(|| {
                let name = defaults.summary.clone().unwrap_or_else(|| bundle.name.clone());
                (name, Origin::Bundle("name".into()))
            });
        out.field("summary", &json!(summary), Some(origin));
        if let Some(description) = &bundle.description {
            out.keyed("description", &json!(description));
        }
        let version = self.version().map_err(|error| Wrong {
            hint: error.hint,
            ..Wrong::new(bundle::FILE, "it has no `version` line")
        })?;
        let origin = match &self.cargo {
            Some(_) => Origin::Cargo("version"),
            None => Origin::Bundle("version".into()),
        };
        out.field("version", &json!(version), Some(origin));
        let mut publisher = Map::new();
        let (name, origin) = either(&bundle.publisher, "publisher", cargo.author, "authors")
            .map_or_else(
                || (defaults.publisher.clone(), None),
                |(name, origin)| (name, Some(origin)),
            );
        publisher.insert("name".into(), json!(name));
        if let Some(url) = &bundle.publisher_url {
            publisher.insert("url".into(), json!(url));
        }
        // What is wrong with the two is said in one, of the one written here.
        let origin = match &bundle.publisher_url {
            Some(_) if bundle.publisher.is_none() => Some(Origin::Bundle("publisher_url".into())),
            _ => origin,
        };
        out.field("publisher", &Json::Object(publisher), origin);
        // Cargo's older way of writing a choice of licenses.
        let theirs = cargo.license.map(|license| license.replace('/', " OR "));
        match either(&bundle.license, "license", theirs, "license") {
            Some((license, origin)) => out.field("license", &json!(license), Some(origin)),
            None => out.field("license", &json!(defaults.license), None),
        }
        if let Some(source) = &bundle.source {
            out.keyed("source", &json!(source));
        }
        if let Some((homepage, origin)) =
            either(&bundle.homepage, "homepage", cargo.homepage, "homepage")
        {
            out.field("homepage", &json!(homepage), Some(origin));
        }
        if let Some(support) = &bundle.support {
            out.keyed("support", &json!(support));
        }
        if let Some(icon) = self.icon_path() {
            out.keyed("icon", &json!(icon));
        }
        // The system counts a beta as its release. Only the tree's own builds
        // name no SDK.
        let sdk = bundle.sdk.parse::<Number>();
        let release = sdk.map_or_else(|_| "1.0".into(), |sdk| sdk.release().to_string());
        out.field("requires_os", &json!(release), Some(Origin::Bundle("sdk".into())));
        out.field("architectures", &json!(["x86_64"]), None);
        Ok(())
    }

    /// The programs, commands and services.
    fn runs(&self, out: &mut Writer) {
        let program = self.program();
        let bundle = &self.bundle;
        let mut programs = Vec::new();
        if bundle.kind != Kind::Files {
            let path = json!({ "path": { "x86_64": format!("bin/{program}") } });
            programs.push((program.to_string(), path, Origin::Bundle("id".into())));
        }
        out.members("programs", programs);
        let commands: BTreeMap<&str, &str> = match bundle.kind {
            Kind::Command if !bundle.commands.is_empty() => {
                bundle.commands.iter().map(|(n, r)| (n.as_str(), r.as_str())).collect()
            }
            Kind::App | Kind::Command => [(program, "sandbox")].into(),
            Kind::Service | Kind::Files => BTreeMap::new(),
        };
        if !commands.is_empty() {
            let commands = commands.into_iter().map(|(name, runs_with)| {
                let value = json!({ "name": name, "program": program, "runs_with": runs_with });
                (value, Origin::Bundle(format!("commands.{name}")))
            });
            out.items("commands", commands.collect());
        }
        if bundle.terminal {
            out.field("terminal", &json!(true), Some(Origin::Bundle("app.terminal".into())));
        }
        if bundle.kind == Kind::Service {
            let mut service = bundle.service.clone().unwrap_or_default();
            service.entry("name").or_insert_with(|| json!(program));
            service.insert("program".into(), json!(program));
            let origin = Origin::Bundle("service".into());
            out.items("services", vec![(Json::Object(service), origin)]);
        }
    }

    /// The permissions, and what the app keeps.
    fn asks(&self, out: &mut Writer) {
        let bundle = &self.bundle;
        let mut permissions: BTreeMap<&str, Permission> =
            bundle.permissions.iter().map(|(name, p)| (name.as_str(), p.clone())).collect();
        if bundle.kind == Kind::App {
            permissions.entry("display").or_default();
        }
        let permissions = permissions.into_iter().map(|(name, permission)| {
            let mut request = Map::new();
            // A terminal app runs where there is no desktop, so it does
            // without one unless it says otherwise.
            let without_it = bundle.terminal && name == "display";
            let need = permission
                .need
                .unwrap_or_else(|| if without_it { "optional" } else { "required" }.into());
            request.insert("need".into(), json!(need));
            if let Some(why) = permission.why {
                request.insert("why".into(), json!(why));
            }
            request.extend(permission.takes);
            let origin = Origin::Bundle(format!("permissions.{name}"));
            (name.to_string(), Json::Object(request), origin)
        });
        out.members("permissions", permissions.collect());
        if bundle.kind != Kind::Files {
            let data =
                bundle.data.clone().unwrap_or_else(|| [("settings".into(), json!(true))].into());
            out.keyed("data", &json!(data));
        }
        if bundle.arguments_reach_data {
            out.keyed("arguments_reach_data", &json!(true));
        }
    }

    /// What the app opens, the interfaces, the update feed and the
    /// translations.
    fn rest(&self, out: &mut Writer) -> Result<(), Wrong> {
        let bundle = &self.bundle;
        let opening = [("opens", &bundle.opens), ("types", &bundle.types)].into_iter();
        let opening = opening.filter_map(|(key, value)| {
            Some((key.to_owned(), value.clone()?, Origin::Bundle(key.into())))
        });
        // An app that says no more of its launcher has the one every app of
        // windows has (manifest.json(5)); this is that one, with its words.
        let launcher = (!bundle.keywords.is_empty()).then(|| {
            let launcher = json!({
                "id": MADE_ID,
                "program": self.program(),
                "keywords": bundle.keywords,
            });
            let origin = Origin::Bundle("app.keywords".into());
            ("launchers".to_owned(), json!([launcher]), origin)
        });
        let added = bundle.added_launchers.clone().map(|mut added| {
            added.insert("program".into(), json!(self.program()));
            let origin = Origin::Bundle("added_launchers".into());
            ("added_launchers".to_owned(), Json::Object(added), origin)
        });
        let fonts = bundle.fonts.as_ref().map(|folder| {
            let origin = Origin::Bundle("fonts".into());
            ("fonts".to_owned(), json!({ "folder": folder }), origin)
        });
        let words = languages(&self.folder)?;
        let kept = self.kept()?;
        let no_words = Messages::new();
        let maker = Maker {
            kept: &kept,
            english: words.get(ENGLISH).unwrap_or(&no_words),
            at: &|path| bundle.at(path),
        };
        let mut made = maker.pages(&bundle.settings)?;
        let pages = std::mem::take(&mut made.pages);
        let pages = (!pages.is_empty())
            .then(|| ("settings".to_owned(), json!(pages), Origin::Bundle("settings".into())));
        let written = bundle.adds.iter().find(|(key, _)| *key == SHORTCUTS).map(|(_, value)| value);
        let (keys, keys_said) = maker.shortcuts(written);
        let keys = (!keys.is_empty())
            .then(|| (SHORTCUTS.to_owned(), json!(keys), Origin::Bundle(SHORTCUTS.into())));
        let mut said = made.said;
        said.extend(keys_said);
        said.extend(self.names_said());
        let adds =
            bundle.adds.iter().filter(|(key, _)| *key != SHORTCUTS).map(|(key, value)| {
                ((*key).to_owned(), value.clone(), Origin::Bundle((*key).into()))
            });
        let entries: Vec<_> = launcher
            .into_iter()
            .chain(opening)
            .chain(added)
            .chain(pages)
            .chain(adds)
            .chain(keys)
            .chain(fonts)
            .collect();
        if !entries.is_empty() {
            out.members("entries", entries);
        }
        for (key, value) in
            [("provides", &bundle.provides), ("uses", &bundle.uses), ("update", &bundle.update)]
        {
            if let Some(value) = value {
                out.keyed(key, value);
            }
        }
        if let Some(publish) = &bundle.publish {
            let update = json!({ "feed": publish.address, "key": publish.key });
            out.field("update", &update, Some(Origin::Bundle("publish".into())));
        }
        let translations = translations(&words, &self.asked(), &said);
        if !translations.is_empty() {
            let languages = translations.into_iter().map(|(language, texts)| {
                let origin = Origin::Words(language.clone());
                (language, texts, origin)
            });
            out.members("translations", languages.collect());
        }
        Ok(())
    }

    /// What the code says of the app's settings and commands. A folder that
    /// does not read is told of with what the app offers AI clients, unless
    /// a page needs it here.
    fn kept(&self) -> Result<Kept, Wrong> {
        match kept::kept(&self.folder) {
            Ok(kept) => Ok(kept),
            Err(_) if self.bundle.settings.is_empty() => Ok(Kept::default()),
            Err(why) => Err(Wrong::new(bundle::FILE, why).at(self.bundle.at("settings"))),
        }
    }

    /// Which messages say the names of what the app adds to the system in
    /// other languages: `file-action-ID` and `notice-ID`.
    fn names_said(&self) -> Vec<Said> {
        let tables = [("file_actions", "file-action"), ("notices", "notice")];
        let named = tables.into_iter().flat_map(|(key, message)| {
            let list = self.bundle.adds.iter().find(|(name, _)| *name == key);
            let list = list.and_then(|(_, list)| list.as_array()).into_iter().flatten();
            list.filter_map(move |one| {
                let id = one["id"].as_str()?;
                let by = vec![format!("{message}-{id}")];
                Some(Said { table: "entries", name: format!("{key}.{id}"), by })
            })
        });
        named.collect()
    }

    /// The names of the permissions the manifest asks for.
    fn asked(&self) -> Vec<&str> {
        self.bundle.permissions.keys().map(String::as_str).collect()
    }

    /// The manifest's errors, each where the field came from.
    fn refused(
        &self,
        errors: &[manifest::Error],
        origins: &[(usize, Option<Origin>)],
    ) -> Vec<Wrong> {
        let origin_of = |line: usize| {
            let (_, origin) = origins.iter().rev().find(|(at, _)| *at <= line)?;
            origin.as_ref()
        };
        errors
            .iter()
            .map(|error| match error.line.and_then(origin_of) {
                Some(Origin::Bundle(key)) => {
                    Wrong::new(bundle::FILE, &error.message).at(self.bundle.at(key))
                }
                Some(Origin::Cargo(key)) => {
                    Wrong::new(CARGO, &error.message).at(self.at_in_cargo(key))
                }
                Some(Origin::Words(language)) => {
                    Wrong::new(Path::new(I18N).join(language), &error.message)
                }
                None => Wrong::new(bundle::FILE, &error.message),
            })
            .collect()
    }

    /// Where `Cargo.toml` has the package's `key`; a web site that is not
    /// there is the repository's address.
    fn at_in_cargo(&self, key: &str) -> At {
        // It was read before: one that went away since has no place to name.
        let text = read(&self.folder.join(CARGO)).unwrap_or_default();
        let places = places_of(&text);
        let written = |key: &str| places.contains_key(&format!("package.{key}"));
        let key = if key == "homepage" && !written(key) { "repository" } else { key };
        place_of(&places, &format!("package.{key}"))
    }
}

/// Writes a manifest a line for each field, and remembers where each line
/// came from.
#[derive(Default)]
struct Writer {
    lines: Vec<String>,
    origins: Vec<(usize, Option<Origin>)>,
}

impl Writer {
    /// Starts a line, after a comma for the one before unless it opened a
    /// table.
    fn push(&mut self, text: String) {
        if let Some(last) = self.lines.last_mut()
            && !last.ends_with(['{', '['])
        {
            last.push(',');
        }
        self.lines.push(text);
    }

    /// Notes that the last line, and those after it up to the next noted,
    /// came from `origin`.
    fn origin(&mut self, origin: Option<Origin>) {
        // The first line of a manifest is its opening brace.
        self.origins.push((self.lines.len() + 1, origin));
    }

    fn field(&mut self, key: &str, value: &Json, origin: Option<Origin>) {
        self.push(format!("  {}: {}", json!(key), inline(value)));
        self.origin(origin);
    }

    /// A field that `bundle.toml` has under the same name.
    fn keyed(&mut self, key: &str, value: &Json) {
        self.field(key, value, Some(Origin::Bundle(key.into())));
    }

    fn members(&mut self, key: &str, members: Vec<(String, Json, Origin)>) {
        if members.is_empty() {
            self.field(key, &json!({}), None);
            return;
        }
        self.push(format!("  {}: {{", json!(key)));
        for (name, value, origin) in members {
            self.push(format!("    {}: {}", json!(name), inline(&value)));
            self.origin(Some(origin));
        }
        self.lines.push("  }".into());
    }

    fn items(&mut self, key: &str, items: Vec<(Json, Origin)>) {
        self.push(format!("  {}: [", json!(key)));
        for (value, origin) in items {
            self.push(format!("    {}", inline(&value)));
            self.origin(Some(origin));
        }
        self.lines.push("  ]".into());
    }

    fn finish(self) -> (String, Vec<(usize, Option<Origin>)>) {
        (format!("{{\n{}\n}}\n", self.lines.join("\n")), self.origins)
    }
}

/// `value` on one line, with a space after each comma and colon.
fn inline(value: &Json) -> String {
    match value {
        Json::Array(items) => {
            let items: Vec<String> = items.iter().map(inline).collect();
            format!("[{}]", items.join(", "))
        }
        Json::Object(object) if !object.is_empty() => {
            let members: Vec<String> = object
                .iter()
                .map(|(key, value)| format!("{}: {}", json!(key), inline(value)))
                .collect();
            format!("{{ {} }}", members.join(", "))
        }
        other => other.to_string(),
    }
}

/// The first line of a description, which a summary is.
fn one_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

/// The texts of the manifest in each of `languages` but English: the
/// messages `app-name`, `app-summary`, `app-description` and, for each
/// permission, `permission-` with its name, its dots as hyphens, and what
/// `said` says of the rest.
fn translations(
    languages: &BTreeMap<String, Messages>,
    asked: &[&str],
    said: &[Said],
) -> Map<String, Json> {
    let mut translations = Map::new();
    for (language, messages) in languages {
        if language == ENGLISH {
            continue;
        }
        let mut texts = Map::new();
        for (field, id) in
            [("name", "app-name"), ("summary", "app-summary"), ("description", "app-description")]
        {
            if let Some(text) = messages.get(id) {
                texts.insert(field.into(), json!(text));
            }
        }
        let why: Map<String, Json> = asked
            .iter()
            .filter_map(|name| {
                let text = messages.get(&format!("permission-{}", name.replace('.', "-")))?;
                Some(((*name).to_string(), json!(text)))
            })
            .collect();
        if !why.is_empty() {
            texts.insert("why".into(), Json::Object(why));
        }
        for Said { table, name, by } in said {
            if let Some(text) = by.iter().find_map(|id| messages.get(id)) {
                texts.entry(*table).or_insert_with(|| json!({}))[name] = json!(text);
            }
        }
        if !texts.is_empty() {
            translations.insert(language.clone(), Json::Object(texts));
        }
    }
    translations
}

/// The messages of each language of the app in `folder`, by their IDs, and
/// their attributes, by the ID, a dot and the attribute's name, each that is
/// plain text with no argument.
fn languages(folder: &Path) -> Result<BTreeMap<String, Messages>, Wrong> {
    let mut languages = BTreeMap::new();
    for (language, file) in fluent_files(folder).map_err(|error| Wrong::new(I18N, error.message))? {
        let messages: &mut Messages = languages.entry(language).or_default();
        let text = fluent_text(folder, &file)?;
        let resource = fluent(&file, &text)?;
        for entry in &resource.body {
            let ast::Entry::Message(message) = entry else { continue };
            let id = message.id.name;
            let own = message.value.iter().map(|value| (id.to_string(), value));
            let attributes =
                message.attributes.iter().map(|a| (format!("{id}.{}", a.id.name), &a.value));
            for (name, pattern) in own.chain(attributes) {
                if let Some(text) = plain(pattern) {
                    messages.insert(name, text);
                }
            }
        }
    }
    Ok(languages)
}

/// The text of `pattern`, if it is one without an argument.
fn plain(pattern: &ast::Pattern<&str>) -> Option<String> {
    let elements = pattern.elements.iter();
    elements
        .map(|element| match element {
            ast::PatternElement::TextElement { value } => Some(*value),
            ast::PatternElement::Placeable { .. } => None,
        })
        .collect()
}

/// The Fluent files of the app in `folder`, each with its language and by
/// its path below the folder, in the order of their paths.
fn fluent_files(folder: &Path) -> Result<Vec<(String, PathBuf)>> {
    let i18n = folder.join(I18N);
    let mut files = Vec::new();
    if !i18n.is_dir() {
        return Ok(files);
    }
    let entries = |dir: &Path| -> Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
            paths.push(entry.context(|| format!("reading {}", dir.display()))?.path());
        }
        paths.sort();
        Ok(paths)
    };
    for language in entries(&i18n)?.into_iter().filter(|path| path.is_dir()) {
        let Some(name) = language.file_name().and_then(|name| name.to_str()) else { continue };
        let name = name.to_string();
        for file in entries(&language)? {
            if file.extension().is_some_and(|extension| extension == "ftl") {
                let file =
                    file.strip_prefix(folder).map_or_else(|_| file.clone(), Path::to_path_buf);
                files.push((name.clone(), file));
            }
        }
    }
    Ok(files)
}

/// A message of one of the app's Fluent files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The language of the folder it is in, such as `en-US`.
    pub language: String,
    /// Its ID.
    pub id: String,
    /// The arguments it and its attributes name.
    pub variables: BTreeSet<String>,
    /// It with its attributes as it is written, without its comment.
    pub written: String,
    /// The file it is in, below the app's folder.
    pub file: PathBuf,
    /// Where in the file it begins.
    pub at: At,
}

/// Every message of every language of the app in `folder`, in the order of
/// the files.
///
/// # Errors
///
/// If a file cannot be read, or is no Fluent file: the error names the line.
pub fn messages(folder: &Path) -> Result<Vec<Message>, Wrong> {
    let mut found = Vec::new();
    // What each message of a language places, by its ID and attribute.
    let mut placed: BTreeMap<(String, String), Placing> = BTreeMap::new();
    // What each message of `found` places.
    let mut referenced = Vec::new();
    for (language, file) in fluent_files(folder).map_err(|error| Wrong::new(I18N, error.message))? {
        let text = fluent_text(folder, &file)?;
        let resource = fluent(&file, &text)?;
        for entry in &resource.body {
            let ast::Entry::Message(message) = entry else { continue };
            let mut own = Placing::default();
            if let Some(value) = &message.value {
                let mut part = Placing::default();
                pattern_variables(value, &mut part);
                own.add(&part);
                placed.insert((language.clone(), message.id.name.to_string()), part);
            }
            for attribute in &message.attributes {
                let mut part = Placing::default();
                pattern_variables(&attribute.value, &mut part);
                own.add(&part);
                let name = format!("{}.{}", message.id.name, attribute.id.name);
                placed.insert((language.clone(), name), part);
            }
            // The ID is a slice of `text`, so where it is says its line.
            let at = message.id.name.as_ptr() as usize - text.as_ptr() as usize;
            found.push(Message {
                language: language.clone(),
                id: message.id.name.to_string(),
                variables: own.variables,
                written: written(message),
                file: file.clone(),
                at: At::of(&text, at),
            });
            referenced.push(own.messages);
        }
    }
    // A placed message is formatted with the arguments of the one that places
    // it, as DukUI's `t!` has it.
    for (message, mut next) in found.iter_mut().zip(referenced) {
        let mut seen = BTreeSet::new();
        while let Some(reference) = next.pop_first() {
            let at = (message.language.clone(), reference);
            if seen.contains(&at) {
                continue;
            }
            if let Some(part) = placed.get(&at) {
                message.variables.extend(part.variables.iter().cloned());
                next.extend(part.messages.iter().cloned());
            }
            seen.insert(at);
        }
    }
    Ok(found)
}

/// The arguments a part of a message names itself, and the parts of other
/// messages it places, as `id` or `id.attribute`.
#[derive(Default)]
struct Placing {
    variables: BTreeSet<String>,
    messages: BTreeSet<String>,
}

impl Placing {
    fn add(&mut self, other: &Placing) {
        self.variables.extend(other.variables.iter().cloned());
        self.messages.extend(other.messages.iter().cloned());
    }
}

/// `message` with its attributes, without its comment.
fn written(message: &ast::Message<&str>) -> String {
    let alone = ast::Message { comment: None, ..message.clone() };
    serializer::serialize(&ast::Resource { body: vec![ast::Entry::Message(alone)] })
}

/// The text of the Fluent file `file` of the app in `folder`, which is at
/// most [`FLUENT_MAX`].
fn fluent_text(folder: &Path, file: &Path) -> Result<String, Wrong> {
    let path = folder.join(file);
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > FLUENT_MAX) {
        return Err(Wrong::new(file, "it is bigger than a MiB"));
    }
    std::fs::read_to_string(&path)
        .map_err(|why| Wrong::new(file, format!("it does not read: {why}")))
}

/// The messages of `text`, that of the Fluent file `file`.
fn fluent<'t>(file: &Path, text: &'t str) -> Result<ast::Resource<&'t str>, Wrong> {
    if let Some(at) = nests_too_deep(text) {
        let what = format!("its braces and brackets nest deeper than {NESTING_MOST}");
        return Err(Wrong::new(file, what).at(At::of(text, at)));
    }
    fluent_syntax::parser::parse(text).map_err(|(_, errors)| {
        let at = errors.first().map_or(0, |error| error.pos.start);
        Wrong::new(file, "this line is no Fluent").at(At::of(text, at))
    })
}

/// The deepest the braces and brackets of one message may nest: the parser
/// calls itself for each, and a file that nests without end ends the program.
const NESTING_MOST: usize = 64;

/// Where `text`, a Fluent file, nests deeper than [`NESTING_MOST`], if it
/// does.
///
/// This is not a parser: it counts too much and never too little. A closer
/// between the quotes of a line may be in a string, so it closes nothing.
#[must_use]
pub fn nests_too_deep(text: &str) -> Option<usize> {
    let mut open = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        // A comment ends every pattern and is an error in every expression, so
        // the parser is in no placeable there either.
        if line.starts_with('#') || begins_a_pattern(line) {
            open.clear();
        }
        let quoted = line.find('"').zip(line.rfind('"'));
        for (at, byte) in line.bytes().enumerate() {
            let opener = match byte {
                b'{' | b'(' => {
                    open.push(byte);
                    if open.len() > NESTING_MOST {
                        return Some(start + at);
                    }
                    continue;
                }
                b'}' => b'{',
                b')' => b'(',
                _ => continue,
            };
            let in_quotes = quoted.is_some_and(|(first, last)| first < at && at < last);
            if !in_quotes && open.last() == Some(&opener) {
                open.pop();
            }
        }
        start += line.len();
    }
    None
}

/// Whether `line` is `name =`, `-name =` or ` .name =`, with which a message, a
/// term or an attribute begins, as actionsd's `catalog::label` has it. No
/// expression takes a `=` there, so the parser is in no placeable of what came
/// before. An indented `name =` is text of the pattern it stands in, however
/// deep that is.
fn begins_a_pattern(line: &str) -> bool {
    let indented = line.trim_start_matches(' ');
    let name = match indented.strip_prefix('.') {
        Some(attribute) => attribute,
        None if indented.len() == line.len() => line.strip_prefix('-').unwrap_or(line),
        None => return false,
    };
    let of_name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.trim_start_matches(of_name).trim_start_matches(' ').starts_with('=')
}

/// Adds the arguments `pattern` names to `found`.
fn pattern_variables(pattern: &ast::Pattern<&str>, found: &mut Placing) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_variables(expression, found);
        }
    }
}

fn expression_variables(expression: &ast::Expression<&str>, found: &mut Placing) {
    match expression {
        ast::Expression::Inline(inline) => inline_variables(inline, found),
        ast::Expression::Select { selector, variants } => {
            inline_variables(selector, found);
            variants.iter().for_each(|variant| pattern_variables(&variant.value, found));
        }
    }
}

fn inline_variables(expression: &ast::InlineExpression<&str>, found: &mut Placing) {
    match expression {
        ast::InlineExpression::VariableReference { id } => {
            found.variables.insert(id.name.to_string());
        }
        ast::InlineExpression::MessageReference { id, attribute } => {
            found.messages.insert(match attribute {
                Some(attribute) => format!("{}.{}", id.name, attribute.name),
                None => id.name.to_string(),
            });
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            arguments.positional.iter().for_each(|a| inline_variables(a, found));
        }
        ast::InlineExpression::Placeable { expression } => {
            expression_variables(expression, found);
        }
        _ => {}
    }
}

/// Reads the `[package]` of the `Cargo.toml` in `folder`, taking what it
/// leaves to the workspace from the workspace's.
fn cargo_file(folder: &Path) -> Result<CargoFile, Wrong> {
    let cargo = table(&folder.join(CARGO), CARGO.into())?;
    let package = cargo.get("package").and_then(toml::Value::as_table).ok_or_else(|| {
        Wrong::new(CARGO, "it has no [package]")
            .hint("An app is one package; name it with `--package` in a workspace.")
    })?;
    let workspace = if package.values().any(inherited) {
        workspace_package(folder)?
    } else {
        toml::Table::new()
    };
    let field = |key: &str| {
        let value = package.get(key)?;
        if inherited(value) { workspace.get(key) } else { Some(value) }
    };
    let text = |key: &str| field(key).and_then(toml::Value::as_str).map(str::to_string);
    let needed = |key: &str| {
        let missing = || Wrong::new(CARGO, format!("its [package] has no `{key}` with text"));
        text(key).ok_or_else(missing)
    };
    let author = field("authors")
        .and_then(toml::Value::as_array)
        .and_then(|authors| authors.first())
        .and_then(toml::Value::as_str)
        .map(|author| author.split('<').next().unwrap_or_default().trim().to_string())
        .filter(|author| !author.is_empty());
    Ok(CargoFile {
        name: needed("name")?,
        version: needed("version")?,
        license: text("license"),
        homepage: text("homepage").or_else(|| text("repository")),
        description: text("description"),
        author,
    })
}

/// Whether a field of `[package]` is the workspace's: `x.workspace = true`.
fn inherited(value: &toml::Value) -> bool {
    value.get("workspace").and_then(toml::Value::as_bool) == Some(true)
}

/// The `[workspace.package]` of the nearest workspace above `folder`.
fn workspace_package(folder: &Path) -> Result<toml::Table, Wrong> {
    for above in folder.ancestors() {
        let path = above.join(CARGO);
        if !path.is_file() {
            continue;
        }
        if let Some(workspace) = table(&path, path.clone())?.get("workspace") {
            let package = workspace.get("package").and_then(toml::Value::as_table);
            return Ok(package.cloned().unwrap_or_default());
        }
    }
    Ok(toml::Table::new())
}

/// The table in the TOML file `path`, which `file` names.
fn table(path: &Path, file: PathBuf) -> Result<toml::Table, Wrong> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(why) => return Err(Wrong::new(file, format!("it does not read: {why}"))),
    };
    text.parse().map_err(|why: toml::de::Error| {
        let at = why.span().map_or(At::START, |span| At::of(&text, span.start));
        Wrong::new(file, in_words(why.message(), &text, at)).at(at)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use manifest::bundle::Data;

    use super::*;

    pub(crate) fn defaults() -> Defaults {
        Defaults { publisher: "Built with dukui run".into(), license: "MIT".into(), summary: None }
    }

    pub(crate) struct Scratch(pub PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn scratch(name: &str) -> Scratch {
        let folder = std::env::temp_dir().join(format!("app-build-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Scratch(folder)
    }

    pub(crate) const BUNDLE: &str = "id = \"org.example.counter\"\nname = \"Counter\"\n\
                                     icon = \"accessories-calculator\"\nsdk = \"1.1\"\n";

    pub(crate) fn counter(folder: &Path, more: &str) -> Result<Project> {
        std::fs::write(
            folder.join("Cargo.toml"),
            "[package]\nname = \"counter\"\nversion = \"0.2.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        std::fs::write(folder.join(bundle::FILE), format!("{BUNDLE}{more}")).unwrap();
        Project::read(folder)
    }

    fn parsed(project: &Project) -> manifest::bundle::Manifest {
        manifest::bundle::from_json(&project.manifest(&defaults()).unwrap()).unwrap()
    }

    #[test]
    fn a_message_says_its_line_and_the_arguments_of_all_its_parts() {
        let folder = scratch("messages");
        let i18n = folder.0.join("i18n/en-US");
        std::fs::create_dir_all(&i18n).unwrap();
        let text = "# A note.\nhello = Hi { $name }\n    .tooltip = { $count ->\n        [one] one\n       *[other] { $many }\n    }\nbare = x\n";
        std::fs::write(i18n.join("main.ftl"), text).unwrap();
        let found = messages(&folder.0).unwrap();
        let ids: Vec<(&str, usize)> = found.iter().map(|m| (m.id.as_str(), m.at.line)).collect();
        assert_eq!(ids, [("hello", 2), ("bare", 7)]);
        let names: Vec<&str> = found[0].variables.iter().map(String::as_str).collect();
        assert_eq!(names, ["count", "many", "name"]);
        for (text, line) in [("hello = Hi\n= x\n", 2), ("a = A\nb = { $x\nc = C\n", 3)] {
            std::fs::write(i18n.join("main.ftl"), text).unwrap();
            let wrong = messages(&folder.0).unwrap_err();
            assert_eq!(wrong.file, Path::new("i18n/en-US/main.ftl"));
            assert_eq!(wrong.at.unwrap().line, line, "{text}");
        }
    }

    #[test]
    fn a_file_that_nests_without_end_is_refused_whatever_its_lines_look_like() {
        // Each of these is a placeable in a variant of the one before. The
        // indented `b =` is text there and begins no message.
        for unit in ["{ $x ->\n *[o]\n  b = ", "{ $x ->\n *[o] ", "{\n ", "{ F("] {
            let text = format!("a = {}", unit.repeat(5000));
            assert!(nests_too_deep(&text).is_some(), "{unit}");
        }
        let many = "a = { $x ->\n *[o] y }\n    .b = { $x }\n-c = { a }\n".repeat(5000);
        assert_eq!(nests_too_deep(&many), None);
    }

    #[test]
    fn an_app_has_its_window_its_command_and_the_release_of_its_sdk() {
        let folder = scratch("app");
        let project = counter(&folder.0, "").unwrap();
        let manifest = parsed(&project);
        assert_eq!(manifest.id.0, "org.example.counter");
        assert_eq!(manifest.requires_os.to_string(), "1.1");
        // Each beta counts as its release, for the system too.
        let beta = Bundle { sdk: "1.1-beta.2".into(), ..project.bundle.clone() };
        let of_a_beta = parsed(&Project { bundle: beta, ..project.clone() });
        assert_eq!(of_a_beta.requires_os.to_string(), "1.1");
        assert_eq!(manifest.version.0, "0.2.0");
        assert_eq!(manifest.commands[0].name.to_string(), "counter");
        assert!(manifest.permissions.get("display").is_some());
        assert_eq!(manifest.publisher.name.0, "Built with dukui run");
        let text = project.manifest(&defaults()).unwrap();
        assert!(text.contains("\"path\": { \"x86_64\": \"bin/counter\" }"), "{text}");
        assert!(text.contains("\"icon\": \"resources/app.svg\""), "{text}");
    }

    #[test]
    fn an_app_that_works_in_a_terminal_does_without_a_display() {
        use manifest::bundle::Need;
        let folder = scratch("terminal");
        let need = |more: &str| {
            let manifest = parsed(&counter(&folder.0, more).unwrap());
            (manifest.terminal, manifest.permissions.get("display").unwrap().need)
        };
        assert_eq!(need(""), (false, Need::Required));
        assert_eq!(need("[app]\nterminal = true\n"), (true, Need::Optional));
        let why = "[app]\nterminal = true\n[permissions]\ndisplay = \"Shows the board.\"\n";
        assert_eq!(need(why), (true, Need::Optional));
        let needed = "[app]\nterminal = true\n[permissions]\n\
                      display = { need = \"required\", why = \"Shows the board.\" }\n";
        assert_eq!(need(needed), (true, Need::Required));
        let project = counter(&folder.0, "[app]\nterminal = true\n").unwrap();
        assert_eq!(parsed(&project).commands[0].name.to_string(), "counter");
    }

    #[test]
    fn cargo_and_the_workspace_say_what_bundle_toml_leaves_out() {
        let folder = scratch("workspace");
        std::fs::write(
            folder.0.join("Cargo.toml"),
            "[workspace]\nmembers = [\"app\"]\n[workspace.package]\nversion = \"2.0.0\"\n\
             license = \"MIT/Apache-2.0\"\n",
        )
        .unwrap();
        let app = folder.0.join("app");
        std::fs::create_dir(&app).unwrap();
        std::fs::write(
            app.join("Cargo.toml"),
            "[package]\nname = \"counter\"\nversion.workspace = true\n\
             license.workspace = true\nauthors = [\"Kim Ode <kim@example.org>\"]\n\
             description = \"Counts.\\nAnd more.\"\nrepository = \"https://example.org/c\"\n",
        )
        .unwrap();
        std::fs::write(app.join(bundle::FILE), BUNDLE).unwrap();
        let manifest = parsed(&Project::read(&app).unwrap());
        assert_eq!(manifest.version.0, "2.0.0");
        assert_eq!(manifest.license.0, "MIT OR Apache-2.0");
        assert_eq!(manifest.publisher.name.0, "Kim Ode");
        assert_eq!(manifest.summary.0, "Counts.");
        assert_eq!(manifest.homepage.unwrap().0, "https://example.org/c");
    }

    #[test]
    fn permissions_keep_their_reason_and_what_they_take() {
        let folder = scratch("permissions");
        let project = counter(
            &folder.0,
            "[permissions]\nnetwork.listen = { why = \"Serves.\", ports = [80] }\n\
             notifications = { why = \"Reminds you.\", need = \"optional\" }\n",
        )
        .unwrap();
        let manifest = parsed(&project);
        let listen = manifest.permissions.get("network.listen").unwrap();
        assert_eq!(listen.ports.len(), 1);
        let notes = manifest.permissions.get("notifications").unwrap();
        assert_eq!(notes.need, manifest::bundle::Need::Optional);
    }

    #[test]
    fn what_it_adds_to_the_system_goes_among_its_entries() {
        let folder = scratch("adds");
        let project = counter(
            &folder.0,
            "[start]\narguments = [\"--hidden\"]\n[[notices]]\nid = \"done\"\nname = \"Done\"\n",
        )
        .unwrap();
        let entries = parsed(&project).entries.expect("entries");
        assert_eq!(entries.start.expect("a start").arguments[0].0, "--hidden");
        assert_eq!(entries.notices[0].id.0, "done");
    }

    /// The counter with settings as its code would have them in `commands/`,
    /// words in English and German, and `more` in its `bundle.toml`.
    fn with_settings(folder: &Path, more: &str) -> Result<Project> {
        let write = |path: &str, text: &str| {
            let path = folder.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "commands/prefs.toml",
            "format = 1\nprefix = \"prefs\"\nowner = \"model\"\n\n\
             [commands.wrap]\nargs = [{ name = \"value\", type = \"bool\" }]\n\n\
             [commands.goal]\nargs = [{ name = \"value\", type = \"u8\" }]\nrange = \"1..=20\"\n\n\
             [commands.zoom]\nargs = [{ name = \"value\", type = \"f32\" }]\nrange = \"0.5..=4.0\"\n\n\
             [commands.order]\nargs = [{ name = \"value\", type = \"by\" }]\n\n\
             [commands.name]\nargs = [{ name = \"value\", type = \"string\" }]\n\n\
             [commands.nameless]\nargs = [{ name = \"value\", type = \"bool\" }]\n\n\
             [commands.seen]\nargs = [{ name = \"value\", type = \"u64\" }]\n\n\
             [commands.start-again]\nglobal-shortcut = \"Ctrl+Alt+R\"\n\n\
             [stored.prefs]\nversion = 3\ndefaults = { goal = 8, name = \"\", nameless = false, \
             order = \"day\", seen = \"0\", wrap = true, zoom = 1.0 }\n\n\
             [types.by]\nvariants = [\"day\", \"count\"]\n",
        );
        write(
            "i18n/en-US/main.ftl",
            "prefs-wrap = Wrap lines\n    .detail = Long ones go on below\n\
             prefs-goal = { $value } glasses\n    .title = Glasses in a day\n\
             prefs-zoom = Size\nprefs-order = Order\nprefs-name = Your name\nprefs-seen = Seen\n\
             prefs-start-again = Start again\nby-day = By day\nby-count = By count\n",
        );
        write(
            "i18n/de/main.ftl",
            "settings-general = Allgemein\n    .search = Umbruch, Größe\n\
             settings-general-how-it-looks = Aussehen\nprefs-wrap = Zeilen umbrechen\n\
             by-count = Nach Anzahl\nprefs-start-again = Neu beginnen\nnotice-done = Fertig\n",
        );
        counter(folder, more)
    }

    const PAGE: &str = "[[settings]]\nid = \"general\"\ntitle = \"General\"\n\
         keys = [\"wrap\", \"# How it looks\", \"zoom\", \"order\", \"goal\", \"name\", \
         \"prefs.start-again\"]\nsteps = { zoom = 0.25 }\n";

    #[test]
    fn a_page_of_settings_has_its_facts_from_the_code_and_its_words_from_every_language() {
        use manifest::bundle::settings::SettingsRow;

        let folder = scratch("settings");
        let more = format!("{PAGE}[[notices]]\nid = \"done\"\nname = \"Done\"\n");
        let manifest = parsed(&with_settings(&folder.0, &more).unwrap());
        let entries = manifest.entries.as_ref().expect("entries");
        let [page] = entries.settings.as_slice() else { panic!("{:?}", entries.settings) };
        assert_eq!((page.model.0.as_str(), page.version), ("prefs", 3));
        let SettingsRow::Switch { label, detail, default: true, .. } = &page.rows[0] else {
            panic!("{:?}", page.rows[0])
        };
        assert_eq!(
            (label.0.as_str(), detail.as_ref().unwrap().0.as_str()),
            ("Wrap lines", "Long ones go on below")
        );
        assert!(matches!(&page.rows[1], SettingsRow::Heading { id, title }
            if id.0 == "heading-how-it-looks" && title.0 == "How it looks"));
        assert!(matches!(
            page.rows[2],
            SettingsRow::Number { min: 50, max: 400, step: 25, decimals: 2, default: 100, .. }
        ));
        assert!(matches!(&page.rows[3], SettingsRow::Choice { choices, default, .. }
            if choices[1].label.0 == "By count" && default.0 == "day"));
        assert!(matches!(&page.rows[4], SettingsRow::Number { label, min: 1, max: 20, step: 1,
            decimals: 0, default: 8, .. } if label.0 == "Glasses in a day"));
        assert!(matches!(page.rows[5], SettingsRow::Text { max: 200, .. }));
        assert!(matches!(&page.rows[6], SettingsRow::Button { command, .. }
            if command.0 == "prefs.start-again"));
        // A key that works everywhere is asked for by the code alone.
        let shortcut = &entries.shortcuts[0];
        assert_eq!(
            (shortcut.keys.0.as_str(), shortcut.name.0.as_str()),
            ("Ctrl+Alt+R", "Start again")
        );

        let (_, german) = &manifest.translations.0[0];
        let said = |name: &str| german.settings.get(name).map(|line| line.0.as_str());
        assert_eq!(said("general"), Some("Allgemein"));
        assert_eq!(said("general:search"), Some("Umbruch, Größe"));
        assert_eq!(said("general.heading-how-it-looks"), Some("Aussehen"));
        assert_eq!(said("general.wrap"), Some("Zeilen umbrechen"));
        assert_eq!(said("general.order.count"), Some("Nach Anzahl"));
        assert_eq!(said("general.order"), None, "what is not translated is said in English");
        let named = |name: &str| german.entries.get(name).map(|line| line.0.as_str());
        assert_eq!(named("notices.done"), Some("Fertig"));
        assert_eq!(named("shortcuts.prefs.start-again"), Some("Neu beginnen"));
    }

    #[test]
    fn what_cannot_stand_on_a_page_is_refused_where_bundle_toml_asks_for_it() {
        let folder = scratch("settings-wrong");
        let page = |keys: &str| {
            format!("[[settings]]\nid = \"general\"\ntitle = \"General\"\nkeys = [{keys}]\n")
        };
        for (more, words) in [
            (page("\"wrpa\""), "prefs has no setting wrpa. It has goal"),
            (page("\"seen\""), "64 bits"),
            (page("\"nameless\""), "no text of i18n/en-US says what nameless is called"),
            (page("\"prefs.zoom\""), "has arguments"),
            (page("\"prefs.open\""), "no command prefs.open"),
            (page("\"wrap\"") + "steps = { goal = 2 }\n", "no row goal"),
            (page("\"wrap\"") + "steps = { wrap = 2 }\n", "only a number has a step"),
            (page("\"goal\"") + "steps = { goal = 0.5 }\n", "a whole number"),
            (page("\"wrap\"") + "model = \"look\"\n", "no settings kept as look, but prefs"),
            (page("\"wrap\", \"wrap\""), "two rows wrap"),
            (page("\"wrap\"").replace("General", "Firewall"), "a page of the system"),
        ] {
            let error = with_settings(&folder.0, &more).unwrap().manifest(&defaults()).unwrap_err();
            assert!(error.message.contains(words), "{words}: {}", error.message);
            assert!(error.message.contains("bundle.toml:"), "{}", error.message);
        }
        // The app's own check could refuse what Settings writes.
        let file = folder.0.join("commands/prefs.toml");
        with_settings(&folder.0, &page("\"wrap\"")).unwrap();
        let checked = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, checked.replace("version = 3", "version = 3\nchecked = true"))
            .unwrap();
        let project = Project::read(&folder.0).unwrap();
        let error = project.manifest(&defaults()).unwrap_err();
        assert!(error.message.contains("#[stored(check = ..)]"), "{}", error.message);
    }

    #[test]
    fn the_folders_that_backups_skip_go_into_the_manifest_s_data() {
        let folder = scratch("skipped");
        let table = "[data]\ndata = true\nskip_in_backup = [\"index\"]\n";
        let project = counter(&folder.0, table).unwrap();
        let data = parsed(&project).data;
        assert!(data.data && data.skip_in_backup[0].0 == "index");
    }

    #[test]
    fn what_it_opens_goes_among_its_entries_beside_the_app_itself() {
        let folder = scratch("opens");
        let project = counter(
            &folder.0,
            "[[opens]]\ntypes = [\"text/csv\"]\nrole = \"view\"\n\
             [[types]]\ntype = \"application/vnd.example.count\"\nwords = \"Count\"\n\
             endings = [\"count\"]\n",
        )
        .unwrap();
        let manifest = parsed(&project);
        let opens = manifest.opens();
        assert_eq!(opens.len(), 1);
        assert_eq!(opens[0].role, Some(manifest::bundle::opens::Role::View));
        let entries = manifest.entries.unwrap();
        assert_eq!(entries.types[0].endings[0].0, "count");
        // The app still has the launcher that every app of windows has.
        assert!(entries.launchers.is_empty());
    }

    #[test]
    fn what_starts_the_launchers_that_it_adds_is_its_own_program() {
        let folder = scratch("added");
        let added = "[added_launchers]\narguments = [\"--open={id}\"]\n";
        let manifest = parsed(&counter(&folder.0, added).unwrap());
        let added = manifest.added_launchers().unwrap();
        assert_eq!(added.program, "counter");
        assert_eq!(added.arguments_of("maps"), ["--open=maps"]);
        assert!(parsed(&counter(&folder.0, "").unwrap()).added_launchers().is_none());
    }

    #[test]
    fn an_app_is_found_by_its_keywords_at_the_launcher_it_has_anyway() {
        let folder = scratch("keywords");
        let project = counter(&folder.0, "[app]\nkeywords = [\"tally\", \"add up\"]\n").unwrap();
        let launchers = parsed(&project).launchers();
        let [launcher] = launchers.as_slice() else { panic!("{launchers:?}") };
        let words: Vec<&str> = launcher.keywords.iter().map(|word| word.0.as_str()).collect();
        assert_eq!(words, ["tally", "add up"]);
        let made = parsed(&counter(&folder.0, "").unwrap()).launchers();
        assert_eq!((&made[0].id, &made[0].program), (&launcher.id, &launcher.program));
    }

    #[test]
    fn an_error_of_the_manifest_names_the_line_of_bundle_toml() {
        let folder = scratch("line");
        for (more, line) in [
            ("[permissions]\nnetwork.listen = \"Serves.\"\n", 6),
            ("short_name = \"Not Lower\"\n", 5),
            ("[app]\nkeywords = [\"\"]\n", 6),
            ("support = \"nobody\"\n", 5),
            ("opens = [{ types = [\"text/csv\"], role = \"read\" }]\n", 5),
            ("types = [{ type = \"csv\", words = \"Table\", endings = [\"csv\"] }]\n", 5),
            ("[added_launchers]\narguments = [\"--new\"]\n", 5),
        ] {
            let error = counter(&folder.0, more).unwrap().manifest(&defaults()).unwrap_err();
            let at = format!("{}:{line}: ", folder.0.join(bundle::FILE).display());
            assert!(error.message.starts_with(&at), "{more}: {}", error.message);
        }
    }

    #[test]
    fn a_cargo_toml_that_says_no_package_is_named_with_the_line() {
        let folder = scratch("cargo");
        let bundle = Bundle::parse(BUNDLE).unwrap();
        for (text, at) in [
            ("[package]\nname = \"a\nversion = \"1\"\n", true),
            ("[package]\nname = \"a\"\n", false),
            ("[workspace]\n", false),
        ] {
            std::fs::write(folder.0.join(CARGO), text).unwrap();
            let wrong = Project::of(&folder.0, bundle.clone()).unwrap_err();
            assert_eq!(wrong.file, Path::new(CARGO), "{text}: {}", wrong.message);
            assert_eq!(wrong.at.map(|at| at.line), at.then_some(2), "{text}: {}", wrong.message);
        }
        std::fs::remove_file(folder.0.join(CARGO)).unwrap();
        assert_eq!(Project::of(&folder.0, bundle).unwrap_err().file, Path::new(CARGO));
    }

    #[test]
    fn a_bundle_of_files_says_its_version_itself() {
        let folder = scratch("files-version");
        let text = "id = \"org.example.art\"\nname = \"Art\"\nsdk = \"1.1\"\nkind = \"files\"\n";
        let made = |text: &str| {
            let project = Project::of(&folder.0, Bundle::parse(text).unwrap()).unwrap();
            project.made(&defaults())
        };
        let wrongs = made(text).unwrap_err();
        assert_eq!(wrongs[0].message, "it has no `version` line");
        assert!(wrongs[0].hint.as_ref().unwrap().contains("bundle.toml"), "{wrongs:?}");
        assert!(made(&format!("{text}version = \"1.0.0\"\n")).is_ok());
    }

    #[test]
    fn an_error_of_what_another_file_says_names_that_file() {
        let folder = scratch("elsewhere");
        let wrong = |cargo: &str| {
            let text = format!("[package]\nname = \"counter\"\nversion = \"0.2.0\"\n{cargo}\n");
            std::fs::write(folder.0.join(CARGO), text).unwrap();
            std::fs::write(folder.0.join(bundle::FILE), BUNDLE).unwrap();
            let wrongs = Project::read(&folder.0).unwrap().made(&defaults()).unwrap_err();
            assert_eq!(wrongs.len(), 1, "{wrongs:?}");
            wrongs[0].clone()
        };
        for cargo in [
            "homepage = \"http://example.org\"",
            "repository = \"git@example.org:counter\"",
            "license = \"GPL-3.0-only\"",
        ] {
            let wrong = wrong(cargo);
            assert_eq!(wrong.file, Path::new(CARGO), "{cargo}: {}", wrong.message);
            assert_eq!(wrong.at, Some(At { line: 4, column: 1 }), "{cargo}");
        }
        let german = folder.0.join("i18n/de");
        std::fs::create_dir_all(&german).unwrap();
        std::fs::write(german.join("main.ftl"), "app-name = Zwei\n    Zeilen\n").unwrap();
        assert_eq!(wrong("").file, Path::new("i18n/de"));
    }

    #[test]
    fn a_command_of_the_system_s_own_name_is_refused_where_its_name_is_from() {
        let folder = scratch("taken");
        let wrong = |more: &str, id: &str| {
            counter(&folder.0, more).unwrap();
            let file = folder.0.join(bundle::FILE);
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace("org.example.counter", id)).unwrap();
            let wrongs = Project::read(&folder.0).unwrap().made(&defaults()).unwrap_err();
            let [wrong] = &wrongs[..] else { panic!("{wrongs:?}") };
            assert_eq!(wrong.file, Path::new(bundle::FILE));
            (wrong.message.clone(), wrong.at.unwrap().line, wrong.hint.clone().unwrap())
        };
        let (message, line, hint) = wrong("", "org.example.tar");
        assert_eq!(message, "its command `tar` is one of the system's own");
        assert_eq!((line, hint.contains("[commands]")), (1, false));
        let (_, line, hint) = wrong("kind = \"command\"\n", "org.example.tar");
        assert_eq!((line, hint.contains("[commands]")), (1, true));
        // The ID may end in any name when the command has another.
        let more = "kind = \"command\"\n[commands]\nls = \"sandbox\"\npack = \"sandbox\"\n";
        let (message, line, _) = wrong(more, "org.example.tar");
        assert_eq!((message.as_str(), line), ("its command `ls` is one of the system's own", 7));
        // A service adds no command.
        std::fs::write(
            folder.0.join(bundle::FILE),
            BUNDLE.replace("counter", "tar") + "kind = \"service\"\n",
        )
        .unwrap();
        Project::read(&folder.0).unwrap().made(&defaults()).unwrap();
    }

    #[test]
    fn a_command_and_a_service_and_files_have_the_parts_of_their_kind() {
        let folder = scratch("kinds");
        let command =
            counter(&folder.0, "kind = \"command\"\n[commands]\ncount = \"sandbox\"\n").unwrap();
        let manifest = parsed(&command);
        assert_eq!(manifest.commands[0].name.to_string(), "count");
        assert!(manifest.permissions.get("display").is_none());
        let service = counter(
            &folder.0,
            "kind = \"service\"\n[permissions]\n\
             network.listen = { why = \"Serves.\", ports = [8080] }\n\
             [service]\nrestart = \"on-failure\"\n",
        )
        .unwrap();
        let manifest = parsed(&service);
        assert_eq!(manifest.services[0].name.0, "counter");
        assert!(manifest.commands.is_empty());

        let files = scratch("files");
        std::fs::write(
            files.0.join(bundle::FILE),
            "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\nsdk = \"1.1\"\n\
             version = \"1.0.0\"\n",
        )
        .unwrap();
        let project = Project::read(&files.0).unwrap();
        assert_eq!(project.cargo, None);
        let manifest = parsed(&project);
        assert!(manifest.programs.0.is_empty() && manifest.data == Data::default());
    }

    #[test]
    fn the_fluent_files_translate_the_name_and_the_reasons() {
        let folder = scratch("fluent");
        let project =
            counter(&folder.0, "[permissions]\nnetwork.outbound = \"Syncs your notes.\"\n")
                .unwrap();
        for (language, text) in [
            ("en-US", "app-name = Counter\n"),
            (
                "de",
                "app-name = Zähler\npermission-network-outbound = Gleicht Ihre Notizen ab.\n\
                 app-summary = { $n } nicht übersetzbar\n",
            ),
        ] {
            let dir = folder.0.join("i18n").join(language);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("main.ftl"), text).unwrap();
        }
        let manifest = parsed(&project);
        let (language, german) = &manifest.translations.0[0];
        assert_eq!((language.0.as_str(), manifest.translations.0.len()), ("de", 1));
        assert_eq!(german.name.as_ref().unwrap().0, "Zähler");
        assert!(german.summary.is_none());
        assert_eq!(german.why.0[0].0, "network.outbound");
    }

    fn ftl(folder: &Path, language: &str, text: &str) {
        let at = folder.join("i18n").join(language);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("main.ftl"), text).unwrap();
    }

    #[test]
    fn a_placed_message_brings_its_arguments() {
        let folder = scratch("placed");
        ftl(
            &folder.0,
            "en-US",
            "items = { $count } items\ntotal = In all { items }\n    .hint = { items.short }\n\
             .short = x\nbare = Bare\n",
        );
        ftl(&folder.0, "de", "total = Insgesamt { $count } Stück\n");
        let found = messages(&folder.0).unwrap();
        let of = |language: &str, id: &str| {
            let message = found.iter().find(|m| m.language == language && m.id == id).unwrap();
            message.variables.iter().cloned().collect::<Vec<_>>()
        };
        assert_eq!(of("en-US", "total"), ["count"]);
        assert_eq!(of("de", "total"), ["count"]);
    }

    #[test]
    fn a_file_that_nests_deeply_is_refused_and_not_parsed() {
        let folder = scratch("nested");
        ftl(&folder.0, "en-US", &format!("deep = {}", "{".repeat((1 << 20) - 16)));
        let wrong = messages(&folder.0).unwrap_err();
        assert!(wrong.message.contains("nest"), "{}", wrong.message);
    }
}
