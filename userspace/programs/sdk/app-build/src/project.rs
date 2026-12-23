// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's project: what `bundle.toml`, `Cargo.toml` and the Fluent files
//! say of it, and the `manifest.json` made of them (ADR 1242).
//!
//! `dukovo` and `ob app` both make manifests here, so that an app is the
//! same bundle wherever it is built. What differs between the two is given:
//! who publishes an app that does not say ([`Defaults`]). The manifest is
//! held to manifest.json(5) by the same reader that installs it, and each of
//! its errors is named on the line of `bundle.toml` that it came from.
//! [`crate::stage`] puts the manifest in a folder with the rest of the
//! bundle and adds what the app offers AI clients.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluent_syntax::ast;
use manifest::bundle::{ICON_EXTENSIONS, VERSION};
use serde_json::{Map, Value as Json, json};

use crate::bundle::{self, Bundle, Kind, Permission};
use crate::error::read;
use crate::{Context, Error, Result};

/// Where a bundle keeps its icon, without the file's extension.
const ICON_AT: &str = "resources/app";

/// The biggest Fluent file read for translations.
const FLUENT_MAX: u64 = 1 << 20;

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
#[derive(Clone, Debug, PartialEq, Eq)]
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
        let cargo = if bundle.kind == Kind::Files && !folder.join("Cargo.toml").exists() {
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
    /// If it breaks a rule of manifest.json(5); the message names the line
    /// of `bundle.toml`.
    pub fn manifest(&self, defaults: &Defaults) -> Result<String> {
        let mut out = Writer::default();
        self.identity(&mut out, defaults)?;
        self.runs(&mut out);
        self.asks(&mut out);
        self.rest(&mut out)?;
        let (text, origins) = out.finish();
        match manifest::bundle::from_json(&text) {
            Ok(_) => Ok(text),
            Err(errors) => Err(self.refused(&errors, &origins)),
        }
    }

    /// The fields that say what the app is.
    fn identity(&self, out: &mut Writer, defaults: &Defaults) -> Result<()> {
        let bundle = &self.bundle;
        let cargo = self.cargo.clone().unwrap_or_default();
        out.field("manifest_version", &json!(VERSION), None);
        out.field("id", &json!(bundle.id), Some("id"));
        if let Some(short) = &bundle.short_name {
            out.field("short_name", &json!(short), Some("short_name"));
        }
        out.field("name", &json!(bundle.name), Some("name"));
        let summary = bundle
            .summary
            .clone()
            .or(cargo.description.clone().map(|text| one_line(&text)))
            .or_else(|| defaults.summary.clone())
            .unwrap_or_else(|| bundle.name.clone());
        out.field("summary", &json!(summary), Some("summary"));
        if let Some(description) = &bundle.description {
            out.field("description", &json!(description), Some("description"));
        }
        out.field("version", &json!(self.version()?), Some("version"));
        let mut publisher = Map::new();
        let name = bundle.publisher.clone().or(cargo.author);
        publisher.insert("name".into(), json!(name.unwrap_or_else(|| defaults.publisher.clone())));
        if let Some(url) = &bundle.publisher_url {
            publisher.insert("url".into(), json!(url));
        }
        out.field("publisher", &Json::Object(publisher), Some("publisher"));
        // Cargo's older way of writing a choice of licenses.
        let license = bundle
            .license
            .clone()
            .or(cargo.license.map(|license| license.replace('/', " OR ")))
            .unwrap_or_else(|| defaults.license.clone());
        out.field("license", &json!(license), Some("license"));
        if let Some(source) = &bundle.source {
            out.field("source", &json!(source), Some("source"));
        }
        if let Some(homepage) = bundle.homepage.clone().or(cargo.homepage) {
            out.field("homepage", &json!(homepage), Some("homepage"));
        }
        if let Some(support) = &bundle.support {
            out.field("support", &json!(support), Some("support"));
        }
        if let Some(icon) = self.icon_path() {
            out.field("icon", &json!(icon), Some("icon"));
        }
        let release = if bundle.sdk.is_empty() { "1.0" } else { &bundle.sdk };
        out.field("requires_os", &json!(release), Some("sdk"));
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
            programs.push((program.to_string(), path, "id".to_string()));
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
                (value, format!("commands.{name}"))
            });
            out.items("commands", commands.collect());
        }
        if bundle.kind == Kind::Service {
            let mut service = bundle.service.clone().unwrap_or_default();
            service.entry("name").or_insert_with(|| json!(program));
            service.insert("program".into(), json!(program));
            out.items("services", vec![(Json::Object(service), "service".to_string())]);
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
            let need = permission.need.unwrap_or_else(|| "required".into());
            request.insert("need".into(), json!(need));
            if let Some(why) = permission.why {
                request.insert("why".into(), json!(why));
            }
            request.extend(permission.takes);
            (name.to_string(), Json::Object(request), format!("permissions.{name}"))
        });
        out.members("permissions", permissions.collect());
        if bundle.kind != Kind::Files {
            let data = bundle.data.clone().unwrap_or_else(|| [("settings".into(), true)].into());
            out.field("data", &json!(data), Some("data"));
        }
        if bundle.arguments_reach_data {
            out.field("arguments_reach_data", &json!(true), Some("arguments_reach_data"));
        }
    }

    /// The interfaces, the update feed and the translations.
    fn rest(&self, out: &mut Writer) -> Result<()> {
        let bundle = &self.bundle;
        for (key, value) in
            [("provides", &bundle.provides), ("uses", &bundle.uses), ("update", &bundle.update)]
        {
            if let Some(value) = value {
                out.field(key, value, Some(key));
            }
        }
        let translations = translations(&self.folder, &self.asked())?;
        if !translations.is_empty() {
            out.field("translations", &Json::Object(translations), None);
        }
        Ok(())
    }

    /// The names of the permissions the manifest asks for.
    fn asked(&self) -> Vec<&str> {
        self.bundle.permissions.keys().map(String::as_str).collect()
    }

    /// The manifest's errors, each on the line of `bundle.toml` that the
    /// field came from.
    fn refused(&self, errors: &[manifest::Error], origins: &[(usize, String)]) -> Error {
        let path = self.folder.join(bundle::FILE);
        let said: Vec<String> = errors
            .iter()
            .take(3)
            .map(|error| {
                let origin = error.line.and_then(|line| {
                    origins.iter().rev().find(|(at, _)| *at <= line).map(|(_, origin)| origin)
                });
                match origin {
                    Some(origin) => format!(
                        "{}:{}: {}",
                        path.display(),
                        self.bundle.line(origin),
                        error.message
                    ),
                    None => format!("{}: {}", path.display(), error.message),
                }
            })
            .collect();
        Error::new(said.join("\n"))
    }
}

/// Writes a manifest a line for each field, and remembers which key of
/// `bundle.toml` each line came from.
#[derive(Default)]
struct Writer {
    lines: Vec<String>,
    origins: Vec<(usize, String)>,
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

    fn origin(&mut self, origin: &str) {
        // The first line of a manifest is its opening brace.
        self.origins.push((self.lines.len() + 1, origin.to_string()));
    }

    fn field(&mut self, key: &str, value: &Json, origin: Option<&str>) {
        self.push(format!("  {}: {}", json!(key), inline(value)));
        if let Some(origin) = origin {
            self.origin(origin);
        }
    }

    fn members(&mut self, key: &str, members: Vec<(String, Json, String)>) {
        if members.is_empty() {
            self.push(format!("  {}: {{}}", json!(key)));
            return;
        }
        self.push(format!("  {}: {{", json!(key)));
        for (name, value, origin) in members {
            self.push(format!("    {}: {}", json!(name), inline(&value)));
            self.origin(&origin);
        }
        self.lines.push("  }".into());
    }

    fn items(&mut self, key: &str, items: Vec<(Json, String)>) {
        self.push(format!("  {}: [", json!(key)));
        for (value, origin) in items {
            self.push(format!("    {}", inline(&value)));
            self.origin(&origin);
        }
        self.lines.push("  ]".into());
    }

    fn finish(self) -> (String, Vec<(usize, String)>) {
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

/// The texts of the manifest in each language of the app's `i18n/` but
/// English: the messages `app-name`, `app-summary`, `app-description` and,
/// for each permission, `permission-` with its name, its dots as hyphens.
fn translations(folder: &Path, asked: &[&str]) -> Result<Map<String, Json>> {
    let mut translations = Map::new();
    for (language, messages) in languages(folder)? {
        if language == "en-US" {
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
        if !texts.is_empty() {
            translations.insert(language, Json::Object(texts));
        }
    }
    Ok(translations)
}

/// The messages of each language of the app in `folder`, by their IDs, each
/// that is plain text with no argument.
fn languages(folder: &Path) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    let mut languages = BTreeMap::new();
    for (language, path) in fluent_files(folder)? {
        let messages: &mut BTreeMap<String, String> = languages.entry(language).or_default();
        let text = fluent_text(&path)?;
        let resource = fluent_syntax::parser::parse(text.as_str()).map_err(|_| {
            Error::new(format!("{} is not a Fluent file", path.display()))
                .hint("`dukovo check` names the line.")
        })?;
        for entry in &resource.body {
            let ast::Entry::Message(message) = entry else { continue };
            let Some(pattern) = &message.value else { continue };
            let text: Option<String> = pattern
                .elements
                .iter()
                .map(|element| match element {
                    ast::PatternElement::TextElement { value } => Some(*value),
                    ast::PatternElement::Placeable { .. } => None,
                })
                .collect();
            if let Some(text) = text {
                messages.insert(message.id.name.to_string(), text);
            }
        }
    }
    Ok(languages)
}

/// The Fluent files of the app in `folder`, each with its language, in the
/// order of their paths.
pub(crate) fn fluent_files(folder: &Path) -> Result<Vec<(String, PathBuf)>> {
    let i18n = folder.join("i18n");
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
    /// The file it is in.
    pub file: PathBuf,
    /// The line it begins on, from 1.
    pub line: usize,
}

/// Every message of every language of the app in `folder`, in the order of
/// the files.
///
/// # Errors
///
/// If a file cannot be read, or is no Fluent file: the error names the line.
pub fn messages(folder: &Path) -> Result<Vec<Message>> {
    let mut found = Vec::new();
    for (language, file) in fluent_files(folder)? {
        let text = fluent_text(&file)?;
        let line_of = |at: usize| text.get(..at).map_or(0, |before| before.lines().count() + 1);
        let resource = match fluent_syntax::parser::parse(text.as_str()) {
            Ok(resource) => resource,
            Err((_, errors)) => {
                let at = errors.first().map_or(0, |error| error.pos.start);
                return Err(Error::new(format!(
                    "{}:{}: this line is no Fluent",
                    file.display(),
                    line_of(at).max(1)
                )));
            }
        };
        for entry in &resource.body {
            let ast::Entry::Message(message) = entry else { continue };
            let mut variables = BTreeSet::new();
            let patterns = message.value.iter();
            for pattern in patterns.chain(message.attributes.iter().map(|a| &a.value)) {
                pattern_variables(pattern, &mut variables);
            }
            // The ID is a slice of `text`, so where it is says its line.
            let at = message.id.name.as_ptr() as usize - text.as_ptr() as usize;
            let line = text.get(..at).map_or(1, |before| before.matches('\n').count() + 1);
            found.push(Message {
                language: language.clone(),
                id: message.id.name.to_string(),
                variables,
                file: file.clone(),
                line,
            });
        }
    }
    Ok(found)
}

/// The text of the Fluent file `file`, which is at most [`FLUENT_MAX`].
fn fluent_text(file: &Path) -> Result<String> {
    let length = std::fs::metadata(file).context(|| format!("reading {}", file.display()))?.len();
    if length > FLUENT_MAX {
        return Err(Error::new(format!("{} is bigger than a MiB", file.display())));
    }
    read(file)
}

/// Adds the arguments `pattern` names to `found`.
fn pattern_variables(pattern: &ast::Pattern<&str>, found: &mut BTreeSet<String>) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_variables(expression, found);
        }
    }
}

fn expression_variables(expression: &ast::Expression<&str>, found: &mut BTreeSet<String>) {
    match expression {
        ast::Expression::Inline(inline) => inline_variables(inline, found),
        ast::Expression::Select { selector, variants } => {
            inline_variables(selector, found);
            variants.iter().for_each(|variant| pattern_variables(&variant.value, found));
        }
    }
}

fn inline_variables(expression: &ast::InlineExpression<&str>, found: &mut BTreeSet<String>) {
    match expression {
        ast::InlineExpression::VariableReference { id } => {
            found.insert(id.name.to_string());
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
fn cargo_file(folder: &Path) -> Result<CargoFile> {
    let path = folder.join("Cargo.toml");
    let cargo = table(&path)?;
    let package = cargo.get("package").and_then(toml::Value::as_table).ok_or_else(|| {
        Error::new(format!("{} has no [package]", path.display()))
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
        text(key).ok_or_else(|| {
            Error::new(format!("{} has no package `{key}` with text", path.display()))
        })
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
fn workspace_package(folder: &Path) -> Result<toml::Table> {
    for above in folder.ancestors() {
        let path = above.join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        if let Some(workspace) = table(&path)?.get("workspace") {
            let package = workspace.get("package").and_then(toml::Value::as_table);
            return Ok(package.cloned().unwrap_or_default());
        }
    }
    Ok(toml::Table::new())
}

/// The table in the TOML file `path`.
fn table(path: &Path) -> Result<toml::Table> {
    read(path)?.parse().map_err(|why| Error::new(format!("{}: {why}", path.display())))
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
        let ids: Vec<(&str, usize)> = found.iter().map(|m| (m.id.as_str(), m.line)).collect();
        assert_eq!(ids, [("hello", 2), ("bare", 7)]);
        let names: Vec<&str> = found[0].variables.iter().map(String::as_str).collect();
        assert_eq!(names, ["count", "many", "name"]);
        std::fs::write(i18n.join("main.ftl"), "hello = Hi\n= x\n").unwrap();
        let said = messages(&folder.0).unwrap_err().to_string();
        assert!(said.contains("main.ftl:2:"), "{said}");
    }

    #[test]
    fn an_app_has_its_window_its_command_and_the_release_of_its_sdk() {
        let folder = scratch("app");
        let project = counter(&folder.0, "").unwrap();
        let manifest = parsed(&project);
        assert_eq!(manifest.id.0, "org.example.counter");
        assert_eq!(manifest.requires_os.to_string(), "1.1");
        assert_eq!(manifest.version.0, "0.2.0");
        assert_eq!(manifest.commands[0].name.to_string(), "counter");
        assert!(manifest.permissions.get("display").is_some());
        assert_eq!(manifest.publisher.name.0, "Built with dukui run");
        let text = project.manifest(&defaults()).unwrap();
        assert!(text.contains("\"path\": { \"x86_64\": \"bin/counter\" }"), "{text}");
        assert!(text.contains("\"icon\": \"resources/app.svg\""), "{text}");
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
    fn an_error_of_the_manifest_names_the_line_of_bundle_toml() {
        let folder = scratch("line");
        for (more, line) in [
            ("[permissions]\nnetwork.listen = \"Serves.\"\n", 6),
            ("short_name = \"Not Lower\"\n", 5),
            ("support = \"nobody\"\n", 5),
        ] {
            let error = counter(&folder.0, more).unwrap().manifest(&defaults()).unwrap_err();
            let at = format!("{}:{line}: ", folder.0.join(bundle::FILE).display());
            assert!(error.message.starts_with(&at), "{more}: {}", error.message);
        }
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
}
