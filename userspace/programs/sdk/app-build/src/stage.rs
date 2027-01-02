// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Making a bundle's folder from an app's project and its built program
//! (ADR 1242): `manifest.json`, `bin/`, the icon, `i18n/`, `skills/`, the
//! folders `[files]` names and the licenses of what the app is made of.
//!
//! What the app offers AI clients is made from its `commands/` and
//! `skills/` folders and checked on the way ([`add_actions`],
//! dukui-commands(5), THE BUNDLE BUILD). The folder is made afresh each
//! time; signing and packing it is the `dkv` crate's.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use dkv::actions::{COMMANDS, Declared, Finding, Severity, sockets};
use dkv::rollover::FILE as ROLLOVER;
use manifest::bundle::actions::SKILLS;
use manifest::bundle::{Manifest, from_json};
use serde_json::Value;

use crate::bundle::{FILE, Kind};
use crate::error::{make_folder, write};
use crate::project::{Defaults, Project, Wrong};
use crate::{Context, Error, Result, facts};

/// The folder of the licenses of what an app is made of, and the file in it.
pub const LICENSES: &str = "licenses/third-party.txt";

/// The biggest icon.
const ICON_MAX: u64 = 1 << 20;
/// The most files a bundle takes from the project.
const FILES_MAX: usize = 100_000;
/// The most text of one license file that goes in [`LICENSES`], and of all
/// of them: the longest common license is some 35 KiB.
const LICENSE_MAX: u64 = 256 << 10;
const LICENSES_MAX: usize = 8 << 20;
/// The names a crate's license and notice files begin with, lowercase.
const LICENSE_FILES: &[&str] =
    &["license", "licence", "copying", "notice", "unlicense", "copyright"];

/// What a bundle's folder is made of.
#[derive(Clone, Copy, Debug)]
pub struct Stage<'a> {
    /// The app.
    pub project: &'a Project,
    /// Its built program; none for a bundle of files alone.
    pub program: Option<&'a Path>,
    /// The folder of the system's icons, one `NAME.svg` each.
    pub icons: &'a Path,
    /// What the manifest says of an app that does not say it.
    pub defaults: &'a Defaults,
    /// The text of [`LICENSES`]; none for a bundle built from the tree,
    /// whose licenses the tree keeps track of.
    pub licenses: Option<&'a str>,
}

/// Makes the bundle's folder `folder`, which is made afresh, and gives the
/// text of its `manifest.json`. `say` is told of each finding about what the
/// app offers AI clients.
///
/// # Errors
///
/// If the app breaks a rule, after `say` has been told of each, or a file
/// cannot be read or written.
pub fn stage(stage: &Stage<'_>, folder: &Path, say: &dyn Fn(&Finding)) -> Result<String> {
    let project = stage.project;
    let named = |wrong: Wrong| wrong.error(&project.folder);
    let mut files = own_files(project).map_err(named)?;
    if let Some((to, from)) = named_icon(project, stage.icons).map_err(named)? {
        files.insert(to, from);
    }
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    make_folder(folder)?;
    let manifest = manifest(project, stage.defaults, stage.program, say)?;
    write(&folder.join(dkv::MANIFEST), &manifest)?;
    if let Some(program) = stage.program {
        let installed = folder.join("bin").join(project.program());
        copy(program, &installed)?;
        set_mode(&installed, 0o755)?;
    }
    for (to, from) in &files {
        copy(&project.folder.join(from), &folder.join(to))?;
        // Files from Windows and from many archives are marked as programs,
        // which nothing in a bundle of fonts may be.
        if project.bundle.fonts.is_some() {
            set_mode(&folder.join(to), 0o644)?;
        }
    }
    if let Some(text) = stage.licenses {
        write(&folder.join(LICENSES), text)?;
    }
    Ok(manifest)
}

/// The text of the manifest of `project`'s bundle, with what the app offers
/// AI clients. It is made of the project's files alone: `program`, the built
/// one, is only read for the sockets it opens itself, which `say` is told of.
///
/// # Errors
///
/// If the app breaks a rule, after `say` has been told of each, or a file
/// cannot be read.
pub fn manifest(
    project: &Project,
    defaults: &Defaults,
    program: Option<&Path>,
    say: &dyn Fn(&Finding),
) -> Result<String> {
    let programs: Vec<PathBuf> = program.map(Path::to_path_buf).into_iter().collect();
    let manifest = project.manifest(defaults)?;
    let added = add_actions(&project.folder, &manifest, &project.bundle.actions, &programs)?;
    added.findings.iter().for_each(say);
    match refusal(&project.bundle.id, &added.findings) {
        Some(error) => Err(error),
        None => Ok(added.manifest),
    }
}

/// A manifest with what the app offers AI clients, and what there is to say
/// of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actions {
    /// The manifest, with its `actions` when the app offers any and breaks no
    /// rule.
    pub manifest: String,
    /// What the build has to say.
    pub findings: Vec<Finding>,
}

/// `manifest`, the text of a bundle's, with the `actions` that the folder
/// `app` gives it. `declared` is the app's own `[actions]` table, and
/// `programs` are the bundle's programs as they were built, whose names are
/// read for the sockets they open themselves.
///
/// # Errors
///
/// If the manifest does not read, or a file cannot be read.
pub fn add_actions(
    app: &Path,
    manifest: &str,
    declared: &Declared,
    programs: &[PathBuf],
) -> Result<Actions> {
    let parsed = dkv::signed::parse_manifest(manifest.as_bytes()).map_err(Error::new)?;
    let mut section = dkv::actions::section(app, &parsed, declared, &[]).map_err(Error::new)?;
    if app.join(COMMANDS).is_dir() {
        for program in programs {
            section.findings.extend(own_sockets(&parsed.id.0, program)?);
        }
    }
    let manifest = match &section.actions {
        Some(actions) => with_field(manifest, "actions", &actions.to_string()),
        None => manifest.to_owned(),
    };
    // What is offered has rules with the rest of the manifest too, which an
    // install holds it to.
    if section.actions.is_some()
        && let Err(errors) = from_json(&manifest)
    {
        section.findings.extend(errors.into_iter().map(|error| Finding {
            severity: Severity::Refuses,
            rule: "manifest",
            message: error.message,
        }));
    }
    Ok(Actions { manifest, findings: section.findings })
}

/// The error that says an app breaks rules of what it offers, if any of
/// `findings` does.
#[must_use]
pub fn refusal(id: &str, findings: &[Finding]) -> Option<Error> {
    let refused = findings.iter().filter(|f| f.severity == Severity::Refuses).count();
    (refused > 0).then(|| {
        Error::new(format!(
            "{id} breaks {refused} of the rules for what it offers scripts and AI clients; each \
             line above that begins with `error` names one"
        ))
        .hint("dukui-commands(5) lists the rules under THE BUNDLE BUILD")
    })
}

/// `manifest` with a last field `name`, whose JSON is `value`: one that
/// only manifest version 2 has, which the manifest is then.
#[must_use]
pub fn with_field(manifest: &str, name: &str, value: &str) -> String {
    let body = manifest.trim_end().trim_end_matches('}').trim_end();
    format!("{body},\n  \"{name}\": {value}\n}}\n").replacen(
        "\"manifest_version\": 1,",
        "\"manifest_version\": 2,",
        1,
    )
}

/// What there is to say of the sockets the program `path` opens itself. A
/// file that is no ELF file, such as a script, has none.
///
/// # Errors
///
/// If the file cannot be read.
pub fn own_sockets(id: &str, path: &Path) -> Result<Option<Finding>> {
    let mut head = [0; 4];
    let file = std::fs::File::open(path).context(|| format!("reading {}", path.display()))?;
    std::io::Read::read_exact(&mut &file, &mut head).ok();
    if head != *b"\x7fELF" {
        return Ok(None);
    }
    Ok(sockets::check(id, facts::names(path)?.as_deref()))
}

/// The permissions `now`, a manifest, asks for that `before` did not, or asks
/// more of than it did: the person is asked about these on an update.
///
/// # Errors
///
/// If either manifest does not read.
pub fn asks_more(before: &str, now: &str) -> Result<Vec<String>> {
    let read = |text: &str| {
        from_json(text).map_err(|errors| {
            let why = errors.first().map_or_else(String::new, |error| error.message.clone());
            Error::new(format!("a manifest that does not read: {why}"))
        })
    };
    let (before, now): (Manifest, Manifest) = (read(before)?, read(now)?);
    let more =
        now.permissions.iter().filter(|(name, request)| match before.permissions.get(name) {
            None => true,
            Some(had) => {
                request.folders.iter().any(|folder| !had.folders.contains(folder))
                    || request.ports.iter().any(|port| !had.ports.contains(port))
                    || request.apps.iter().any(|app| !had.apps.contains(app))
            }
        });
    Ok(more.map(|(name, _)| name.to_string()).collect())
}

/// The text of [`LICENSES`] for the package `package`, from what `cargo
/// metadata` said of the app: each crate that goes into its program, with
/// its license and the text of each license file its folder holds. The
/// packages of the developer's workspace are the app's own and are left out,
/// as are the crates only its tests and its build use. `sdk` is the folder
/// of the SDK's package for Rust: its standard library, the C library and
/// what else is linked into each program follow, from the license files that
/// come with it.
///
/// # Errors
///
/// If `metadata` is not as `cargo metadata` writes it, or a license file
/// cannot be read.
pub fn licenses(metadata: &Value, package: &str, sdk: &Path) -> Result<String> {
    let mut text = "The crates this app is made of, with their licenses.\n".to_string();
    let mut told = BTreeSet::new();
    for krate in crates(metadata, package, &|_| false)? {
        crate_license(&mut text, krate)?;
        let word = |key: &str| krate[key].as_str().unwrap_or_default();
        told.insert(format!("{}-{}", word("name"), word("version")));
        if text.len() > LICENSES_MAX {
            return Err(Error::new("the licenses of the app's crates take more than 8 MiB"));
        }
    }
    linked_licenses(&mut text, &sdk.join("licenses"), &told)?;
    Ok(text)
}

/// The crates that go into the program of the app `package`, as `cargo
/// metadata` describes each in `metadata`, by their names. The packages of
/// the developer's workspace are not among them, nor the crates that only
/// the tests and the build of a package use, nor those that `is_left_out` holds
/// for, with what they alone use.
///
/// # Errors
///
/// If `metadata` is not as `cargo metadata` writes it.
pub fn crates<'m>(
    metadata: &'m Value,
    package: &str,
    is_left_out: &dyn Fn(&Value) -> bool,
) -> Result<Vec<&'m Value>> {
    let wrong = || Error::new("`cargo metadata` wrote what this program cannot read");
    let packages: BTreeMap<&str, &Value> = metadata["packages"]
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let nodes: BTreeMap<&str, &Value> = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .filter_map(|n| Some((n["id"].as_str()?, n)))
        .collect();
    let members: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let root = members
        .iter()
        .find(|id| packages.get(*id).is_some_and(|p| p["name"] == package))
        .ok_or_else(wrong)?;
    let mut reached = BTreeSet::from([*root]);
    let mut pending = VecDeque::from([*root]);
    while let Some(id) = pending.pop_front() {
        for dep in nodes.get(id).and_then(|node| node["deps"].as_array()).into_iter().flatten() {
            // A kind of null is an ordinary dependency.
            let normal = dep["dep_kinds"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind["kind"].is_null()));
            if let Some(next) = dep["pkg"].as_str()
                && normal
                && !packages.get(next).is_some_and(|krate| is_left_out(krate))
                && reached.insert(next)
            {
                pending.push_back(next);
            }
        }
    }
    let mut crates: Vec<&Value> = reached
        .into_iter()
        .filter(|id| !members.contains(id))
        .filter_map(|id| packages.get(id).copied())
        .collect();
    crates.sort_by_key(|krate| (krate["name"].as_str(), krate["version"].as_str()));
    Ok(crates)
}

/// Adds to `text` what the SDK's `licenses` folder holds of the code that is
/// linked into each program: a folder for each part of it, called as the
/// part, but for the crates `told` of already.
fn linked_licenses(text: &mut String, licenses: &Path, told: &BTreeSet<String>) -> Result<()> {
    text.push_str(
        "\n\nWhat is linked into every app for Dukovo, with its licenses.\n\n\n\
         Rust's standard library: MIT OR Apache-2.0, copyright The Rust Project contributors\n",
    );
    let mut parts: Vec<PathBuf> = Vec::new();
    let entries =
        std::fs::read_dir(licenses).context(|| format!("reading {}", licenses.display()))?;
    for entry in entries {
        parts.push(entry.context(|| format!("reading {}", licenses.display()))?.path());
    }
    parts.sort();
    for part in parts {
        let name = name_of(&part);
        if name == "rust" {
            // Its page of the standard library's authors is a megabyte of
            // HTML, and each license is there as text.
            for file in ["Apache-2.0.txt", "MIT.txt"] {
                license_text(text, &part.join("licenses").join(file))?;
            }
            continue;
        }
        if told.contains(&name) || !part.is_dir() {
            continue;
        }
        let _ = write!(text, "\n\n{name}\n");
        let mut files: Vec<PathBuf> = Vec::new();
        let entries = std::fs::read_dir(&part).context(|| format!("reading {}", part.display()))?;
        for entry in entries {
            files.push(entry.context(|| format!("reading {}", part.display()))?.path());
        }
        files.sort();
        for file in files.iter().filter(|file| file.is_file()) {
            license_text(text, file)?;
        }
    }
    Ok(())
}

/// Adds the license file `path` to `text`, under its name.
fn license_text(text: &mut String, path: &Path) -> Result<()> {
    let length = std::fs::metadata(path).context(|| format!("reading {}", path.display()))?.len();
    if length > LICENSE_MAX {
        return Err(Error::new(format!("{} is too big for a license", path.display())));
    }
    let body = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
    let body = String::from_utf8_lossy(&body).replace("\r\n", "\n");
    let _ = write!(text, "\n--- {}\n\n{}\n", name_of(path), body.trim_end());
    Ok(())
}

/// Adds to `text` the license of one crate of `cargo metadata`. A file that
/// is neither in the crate's folder nor called as a license is named and not
/// read: the bundle is handed out, and a crate says which file it is.
fn crate_license(text: &mut String, krate: &Value) -> Result<()> {
    let name = krate["name"].as_str().unwrap_or("?");
    let version = krate["version"].as_str().unwrap_or("?");
    let license = krate["license"].as_str().unwrap_or("see the file below");
    let _ = write!(text, "\n\n{name} {version}: {license}\n");
    let Some(folder) = folder_of(krate) else { return Ok(()) };
    let holder = folder.canonicalize().context(|| format!("reading {}", folder.display()))?;
    for path in license_files(krate)? {
        let led = path.canonicalize().context(|| format!("reading {}", path.display()))?;
        let name = name_of(&led).to_lowercase();
        if !led.starts_with(&holder) && !LICENSE_FILES.iter().any(|start| name.starts_with(start)) {
            let _ = write!(text, "\n--- {}: outside its folder\n", name_of(&path));
            continue;
        }
        license_text(text, &path)?;
    }
    Ok(())
}

/// The folder of a crate of `cargo metadata`.
fn folder_of(krate: &Value) -> Option<&Path> {
    Path::new(krate["manifest_path"].as_str()?).parent()
}

/// The files of a crate of `cargo metadata` that have its license: those in
/// its folder that are called as one, and the one that it names.
///
/// # Errors
///
/// If its folder cannot be read.
pub fn license_files(krate: &Value) -> Result<BTreeSet<PathBuf>> {
    let Some(folder) = folder_of(krate) else { return Ok(BTreeSet::new()) };
    let mut files = BTreeSet::new();
    let entries = std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))?;
    for entry in entries {
        let entry = entry.context(|| format!("reading {}", folder.display()))?;
        let file = entry.file_name().to_string_lossy().to_lowercase();
        if LICENSE_FILES.iter().any(|start| file.starts_with(start)) && entry.path().is_file() {
            files.insert(entry.path());
        }
    }
    files.extend(krate["license_file"].as_str().map(|file| folder.join(file)));
    Ok(files)
}

/// The name of the file `path`, without its folder.
fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The icon of the system's set that the app names, in `icons`, by its path
/// in the bundle; none for an app that has none or its own.
///
/// # Errors
///
/// If the set has none of that name.
pub fn named_icon(project: &Project, icons: &Path) -> Result<Option<(String, PathBuf)>, Wrong> {
    let (Some(installed), None) = (project.icon_path(), project.bundle.icon_file()) else {
        return Ok(None);
    };
    let name = &project.bundle.icon;
    let from = icons.join(format!("{name}.svg"));
    if from.is_file() {
        return Ok(Some((installed, from)));
    }
    let set = icons.display();
    let what = format!("the icon `{name}` is not in the system's set (the files of {set})");
    Err(Wrong::new(FILE, what)
        .at(project.bundle.at("icon"))
        .hint("Name an icon of the set, or a file icon.svg or icon.png of the project."))
}

/// The files that the bundle of `project` takes from it as they are, each by
/// its path in the bundle: an icon of its own, the translations, the skills,
/// the folders of `[files]`, and the `rollover` file of an app that moved to
/// a new key (ADR 0592).
///
/// # Errors
///
/// The first of them that a bundle may not hold: a link, so that none leads
/// what is packed out of the project, a device, or a name that is no path of
/// a bundle; a folder or an icon that is not there; or that a bundle of the
/// kind `files` has none, whose developer forgot to name them.
pub fn own_files(project: &Project) -> Result<BTreeMap<String, PathBuf>, Wrong> {
    let bundle = &project.bundle;
    let mut files = BTreeMap::new();
    if let (Some(installed), Some(icon)) = (project.icon_path(), bundle.icon_file()) {
        if !is_there(&project.folder, Path::new(icon), std::fs::Metadata::is_file)? {
            let wrong = Wrong::new(FILE, format!("the icon {icon} is not there"));
            return Err(wrong.at(bundle.at("icon")));
        }
        check_picture(&project.folder, Path::new(icon))?;
        files.insert(installed, PathBuf::from(icon));
    }
    for name in ["i18n", SKILLS] {
        if is_there(&project.folder, Path::new(name), std::fs::Metadata::is_dir)? {
            tree(&project.folder, name, &mut files)?;
        }
    }
    for (i, name) in bundle.folders.iter().enumerate() {
        if !is_there(&project.folder, Path::new(name), std::fs::Metadata::is_dir)? {
            let wrong = Wrong::new(FILE, format!("the project has no folder `{name}`"));
            return Err(wrong.at(bundle.at(&format!("files.folders.{i}"))));
        }
        tree(&project.folder, name, &mut files)?;
    }
    if let Some(name) = &bundle.fonts {
        if !is_there(&project.folder, Path::new(name), std::fs::Metadata::is_dir)? {
            let wrong = Wrong::new(FILE, format!("the project has no folder `{name}`"));
            return Err(wrong.at(bundle.at("fonts.folder")));
        }
        tree(&project.folder, name, &mut files)?;
        // The signing makes it of the fonts there are.
        files.remove(&format!("{name}/{}", dkv::fonts::INDEX));
    }
    let holds = |folder: &str| {
        files.keys().any(|path| path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/')))
    };
    if bundle.kind == Kind::Files
        && bundle.fonts.is_none()
        && !holds(SKILLS)
        && !bundle.folders.iter().any(|folder| holds(folder))
    {
        let wrong = Wrong::new(FILE, "it is a bundle of files, and it holds none");
        return Err(wrong
            .at(bundle.at("kind"))
            .hint("Name the project's folders to carry along:\n[files]\nfolders = [\"NAME\"]"));
    }
    if is_there(&project.folder, Path::new(ROLLOVER), std::fs::Metadata::is_file)? {
        files.insert(ROLLOVER.to_string(), PathBuf::from(ROLLOVER));
    }
    Ok(files)
}

/// All that is wrong with the fonts of `project`, whose bundle has `manifest`
/// and takes `files` ([`own_files`]) from it: what keeps it from being signed,
/// by the project's own files. A bundle that brings none has nothing wrong.
#[must_use]
pub fn wrong_fonts(
    project: &Project,
    manifest: &Manifest,
    files: &BTreeMap<String, PathBuf>,
) -> Vec<Wrong> {
    let size =
        |from: &PathBuf| std::fs::metadata(project.folder.join(from)).map_or(0, |file| file.len());
    // No mode is looked at, since the bundle's copies are given theirs.
    let listed: Vec<_> = files.iter().map(|(to, from)| (to.clone(), size(from), false)).collect();
    let read = |to: &str| {
        std::fs::read(project.folder.join(&files[to])).map_err(|why| format!("not read: {why}"))
    };
    let flaws = dkv::fonts::index_of(manifest, &listed, &read).err().unwrap_or_default();
    let of = |flaw: dkv::fonts::Flaw| {
        let file = files.get(&flaw.file).cloned().unwrap_or_else(|| flaw.file.into());
        Wrong::new(file, flaw.why)
    };
    flaws.into_iter().map(of).collect()
}

/// Whether `path`, below the folder `root`, is there and `is` what it should
/// be, with no link on the way to it.
fn is_there(root: &Path, path: &Path, is: fn(&std::fs::Metadata) -> bool) -> Result<bool, Wrong> {
    let mut below = PathBuf::new();
    let mut last = None;
    for part in path {
        below.push(part);
        let Ok(meta) = std::fs::symlink_metadata(root.join(&below)) else { return Ok(false) };
        if meta.is_symlink() {
            return Err(Wrong::new(below, NO_LINK));
        }
        last = Some(meta);
    }
    Ok(last.is_some_and(|meta| is(&meta)))
}

/// What is wrong with a link in a project.
const NO_LINK: &str = "it is a link, which a bundle may not hold";

/// Checks that the picture `file` of the project in `folder` is the kind its
/// name says.
fn check_picture(folder: &Path, file: &Path) -> Result<(), Wrong> {
    let path = folder.join(file);
    let unread = |why: std::io::Error| Wrong::new(file, format!("it does not read: {why}"));
    if std::fs::metadata(&path).map_err(unread)?.len() > ICON_MAX {
        return Err(Wrong::new(file, "it is bigger than a MiB"));
    }
    let bytes = std::fs::read(&path).map_err(unread)?;
    let png = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
    let (ok, kind) = if png {
        (bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "PNG")
    } else {
        (std::str::from_utf8(&bytes).is_ok_and(|text| text.contains("<svg")), "SVG")
    };
    if ok { Ok(()) } else { Err(Wrong::new(file, format!("it is no {kind} picture"))) }
}

/// Copies the file `from` to `to`, and makes its folder.
fn copy(from: &Path, to: &Path) -> Result<()> {
    if let Some(folder) = to.parent() {
        make_folder(folder)?;
    }
    std::fs::copy(from, to)
        .map(drop)
        .context(|| format!("copying {} to {}", from.display(), to.display()))
}

/// Gives the file at `path` the mode `mode`, where files have modes.
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .context(|| format!("writing {}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// Adds the files of the folder `name` of the project in `root` to `files`,
/// each at the same path in the bundle.
fn tree(root: &Path, name: &str, files: &mut BTreeMap<String, PathBuf>) -> Result<(), Wrong> {
    let mut pending = vec![name.to_string()];
    while let Some(folder) = pending.pop() {
        let unread = |why: std::io::Error| Wrong::new(&folder, format!("it does not read: {why}"));
        for entry in std::fs::read_dir(root.join(&folder)).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let below = Path::new(&folder).join(entry.file_name());
            let Some(name) = entry.file_name().to_str().map(|name| format!("{folder}/{name}"))
            else {
                return Err(Wrong::new(below, "its name is not text"));
            };
            dkv::sums::check_path(&name).map_err(|why| Wrong::new(&below, why))?;
            let kind = entry.file_type().map_err(unread)?;
            if kind.is_dir() {
                pending.push(name);
            } else if kind.is_symlink() {
                return Err(Wrong::new(below, NO_LINK));
            } else if !kind.is_file() {
                return Err(Wrong::new(below, "it is a device, which a bundle may not hold"));
            } else if files.len() == FILES_MAX {
                return Err(Wrong::new(
                    FILE,
                    format!("the bundle would take more than {FILES_MAX} files of the project"),
                ));
            } else {
                files.insert(name, below);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::project::tests::{Scratch, counter, defaults, scratch};

    fn icons(root: &Path) -> PathBuf {
        let icons = root.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("accessories-calculator.svg"), "<svg/>").unwrap();
        icons
    }

    /// The counter's project with its icon set and a program that was built.
    fn app(name: &str, more: &str) -> (Scratch, Project, PathBuf) {
        let folder = scratch(name);
        let project = counter(&folder.0, more).unwrap();
        let program = folder.0.join("built");
        std::fs::write(&program, "program").unwrap();
        (folder, project, program)
    }

    fn make(folder: &Path, project: &Project, program: &Path) -> Result<String> {
        let icons = icons(folder);
        let defaults = defaults();
        let stage = Stage {
            project,
            program: Some(program),
            icons: &icons,
            defaults: &defaults,
            licenses: Some("licenses\n"),
        };
        super::stage(&stage, &folder.join("bundle"), &|_| {})
    }

    #[test]
    fn the_bundle_holds_the_program_the_manifest_the_icon_and_the_translations() {
        let (folder, project, program) = app("stage", "[files]\nfolders = [\"art\"]\n");
        for (name, text) in [("i18n/en-US/main.ftl", "a = A\n"), ("art/x/one.txt", "1")] {
            let path = folder.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let bundle = folder.0.join("bundle");
        std::fs::create_dir_all(bundle.join("stale")).unwrap();
        let manifest = make(&folder.0, &project, &program).unwrap();
        let has = |name: &str, text: &str| {
            assert_eq!(std::fs::read_to_string(bundle.join(name)).unwrap(), text, "{name}");
        };
        has("manifest.json", &manifest);
        has("bin/counter", "program");
        has("resources/app.svg", "<svg/>");
        has("i18n/en-US/main.ftl", "a = A\n");
        has("art/x/one.txt", "1");
        has(LICENSES, "licenses\n");
        assert!(!bundle.join("stale").exists(), "the folder is made afresh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(bundle.join("bin/counter")).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }

    #[test]
    fn an_icon_of_the_project_is_a_picture_and_one_of_the_set_is_there() {
        let (folder, mut project, program) = app("icon", "");
        project.bundle.icon = "no-such-icon".into();
        let error = make(&folder.0, &project, &program).unwrap_err();
        assert!(error.message.contains("bundle.toml:3: the icon `no-such-icon`"), "{error}");
        project.bundle.icon = "icon.png".into();
        assert!(make(&folder.0, &project, &program).unwrap_err().message.contains("not there"));
        std::fs::write(folder.0.join("icon.png"), "<svg/>").unwrap();
        let error = make(&folder.0, &project, &program).unwrap_err();
        assert!(error.message.contains("no PNG picture"), "{error}");
        std::fs::write(folder.0.join("icon.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
        let manifest = make(&folder.0, &project, &program).unwrap();
        assert!(manifest.contains("\"icon\": \"resources/app.png\""), "{manifest}");
    }

    #[test]
    fn the_bundle_offers_the_commands_and_holds_the_skills() {
        let (folder, project, program) = app("offers", "");
        std::fs::create_dir_all(folder.0.join("commands")).unwrap();
        let commands = "prefix = \"counter\"\n\n[commands.increment]\ndescription = \"Adds.\"\n";
        std::fs::write(folder.0.join("commands/counter.toml"), commands).unwrap();
        let skill = folder.0.join("skills/counter-tally");
        std::fs::create_dir_all(&skill).unwrap();
        let head = "---\nname: counter-tally\ndescription: Counts.\n\
                    allowed-tools: counter_increment\n---\n";
        std::fs::write(skill.join("SKILL.md"), head).unwrap();
        let manifest = make(&folder.0, &project, &program).unwrap();
        let actions = from_json(&manifest).unwrap().actions.unwrap();
        assert_eq!(actions.list[0].name, *"increment");
        assert_eq!(actions.skills[0].files.len(), 1);
        let bundle = folder.0.join("bundle");
        assert!(bundle.join("skills/counter-tally/SKILL.md").is_file());
        assert!(!bundle.join("commands").exists(), "the manifest has what it says");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_read_for_the_names_of_its_functions() {
        let app = scratch("names");
        let script = app.0.join("script");
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        assert_eq!(own_sockets("org.example.notes", &script).unwrap(), None);
        // This test's own program has a table of names, and is no app.
        let program = std::env::current_exe().unwrap();
        let said = own_sockets("org.example.notes", &program).unwrap();
        assert!(said.is_none_or(|finding| finding.rule == "own-sockets"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_project_is_not_packed() {
        use std::os::unix::fs::symlink;
        let (folder, project, program) = app("link", "[files]\nfolders = [\"art/x\"]\n");
        std::fs::create_dir_all(folder.0.join("i18n")).unwrap();
        symlink("/etc/passwd", folder.0.join("i18n/x")).unwrap();
        let error = make(&folder.0, &project, &program).unwrap_err();
        assert!(error.message.contains("i18n/x: it is a link"), "{error}");
        std::fs::remove_dir_all(folder.0.join("i18n")).unwrap();
        // A folder that is one, and one on the way to a folder.
        symlink("/etc", folder.0.join("i18n")).unwrap();
        assert_eq!(own_files(&project).unwrap_err().file, Path::new("i18n"));
        std::fs::remove_file(folder.0.join("i18n")).unwrap();
        std::fs::create_dir_all(folder.0.join("elsewhere/x")).unwrap();
        symlink("elsewhere", folder.0.join("art")).unwrap();
        assert_eq!(own_files(&project).unwrap_err().file, Path::new("art"));
    }

    #[test]
    fn what_a_bundle_takes_from_the_project_is_there_and_has_a_name_it_may_have() {
        let (folder, project, _) = app("takes", "[files]\nfolders = [\"art\", \"art/x\"]\n");
        let wrong = own_files(&project).unwrap_err();
        assert_eq!(wrong.at, Some(project.bundle.at("files.folders.0")), "{wrong:?}");
        std::fs::create_dir_all(folder.0.join("art/x")).unwrap();
        std::fs::write(folder.0.join("art/x/one"), "1").unwrap();
        let files = own_files(&project).unwrap();
        assert_eq!(files.into_keys().collect::<Vec<_>>(), ["art/x/one"], "each file once");
        #[cfg(unix)]
        {
            std::fs::write(folder.0.join("art/a\\b"), "1").unwrap();
            let wrong = own_files(&project).unwrap_err();
            assert_eq!(wrong.file, Path::new("art/a\\b"), "{wrong:?}");
        }
    }

    #[test]
    fn a_bundle_of_files_that_holds_none_is_refused() {
        let folder = scratch("empty");
        let bundle = "id = \"org.example.a\"\nname = \"A\"\nsummary = \"S\"\nsdk = \"1.0\"\n\
                      license = \"MIT\"\npublisher = \"P\"\nkind = \"files\"\nversion = \"1.0.0\"\n";
        let write = |more: &str| {
            std::fs::write(folder.0.join(FILE), format!("{bundle}{more}")).unwrap();
            Project::read(&folder.0).unwrap()
        };
        let project = write("");
        let wrong = own_files(&project).unwrap_err();
        assert_eq!(wrong.at, Some(project.bundle.at("kind")), "{wrong:?}");
        // A folder with nothing in it is no better.
        std::fs::create_dir(folder.0.join("fonts")).unwrap();
        let project = write("[files]\nfolders = [\"fonts\"]\n");
        assert_eq!(own_files(&project).unwrap_err(), wrong);
        std::fs::write(folder.0.join("fonts/one"), "1").unwrap();
        assert!(own_files(&project).is_ok());
        // Skills are carried along without being named.
        std::fs::create_dir_all(folder.0.join("skills/tally")).unwrap();
        std::fs::write(folder.0.join("skills/tally/SKILL.md"), "1").unwrap();
        assert!(own_files(&write("")).is_ok());
    }

    /// A project in `folder` that brings the test font for every program.
    fn fonts(folder: &Path) -> Project {
        let bundle = "id = \"org.example.fonts\"\nname = \"Fonts\"\nkind = \"files\"\n\
                      sdk = \"1.1\"\nversion = \"1.0.0\"\nlicense = \"OFL-1.1\"\n\
                      [fonts]\nfolder = \"fonts\"\n";
        std::fs::write(folder.join(FILE), bundle).unwrap();
        std::fs::create_dir_all(folder.join("fonts")).unwrap();
        let font = include_bytes!("../../../dukui/dukui-render/testdata/NotoSans-Ascii.ttf");
        std::fs::write(folder.join("fonts/Sans.ttf"), font).unwrap();
        std::fs::write(folder.join("fonts/OFL.txt"), "SIL OPEN FONT LICENSE\n").unwrap();
        Project::read(folder).unwrap()
    }

    #[test]
    fn a_bundle_of_fonts_is_made_of_its_folder_and_signed_with_an_index() {
        let folder = scratch("fonts");
        let project = fonts(&folder.0);
        std::fs::write(folder.0.join("fonts/index"), "an old one").unwrap();
        set_mode(&folder.0.join("fonts/Sans.ttf"), 0o755).unwrap();
        let made = Stage {
            project: &project,
            program: None,
            icons: &folder.0,
            defaults: &defaults(),
            licenses: None,
        };
        let out = folder.0.join("out");
        let manifest = stage(&made, &out, &|_| {}).unwrap();
        let manifest = dkv::signed::parse_manifest(manifest.as_bytes()).unwrap();
        assert_eq!(manifest.fonts(), Some("fonts"));
        assert!(!out.join("fonts/index").exists());
        assert_eq!(wrong_fonts(&project, &manifest, &own_files(&project).unwrap()), []);
        let mut random = [3; 40];
        random[0] = 4;
        let key = dkv::minisign::SecretKey::generate(&random).unwrap();
        dkv::signed::sign_folder(&out, &key, 0, "2026-12-28T00:00:00Z").unwrap();
        let mut file = Vec::new();
        dkv::signed::pack_by_content(&out, &mut file).unwrap();
        dkv::signed::check_archive(&file[..]).unwrap();
    }

    #[test]
    fn what_is_wrong_with_fonts_is_told_by_the_file_of_the_project() {
        let folder = scratch("fonts-wrong");
        let project = fonts(&folder.0);
        std::fs::write(folder.0.join("fonts/Web.woff2"), "wOF2").unwrap();
        std::fs::write(folder.0.join("fonts/Cut.otf"), "OTTO").unwrap();
        let manifest = manifest(&project, &defaults(), None, &|_| {}).unwrap();
        let manifest = dkv::signed::parse_manifest(manifest.as_bytes()).unwrap();
        let wrongs = wrong_fonts(&project, &manifest, &own_files(&project).unwrap());
        let mut named: Vec<_> = wrongs.iter().map(|wrong| wrong.file.to_str().unwrap()).collect();
        named.sort_unstable();
        assert_eq!(named, ["fonts/Cut.otf", "fonts/Web.woff2"], "{wrongs:?}");
        std::fs::remove_dir_all(folder.0.join("fonts")).unwrap();
        let wrong = own_files(&project).unwrap_err();
        assert_eq!(wrong.at, Some(project.bundle.at("fonts.folder")), "{wrong:?}");
    }

    #[test]
    fn what_is_offered_is_held_to_the_rules_of_the_whole_manifest() {
        let app = scratch("whole");
        std::fs::create_dir_all(app.0.join("commands")).unwrap();
        let commands = "prefix = \"counter\"\n\n[commands.increment]\ndescription = \"Adds.\"\n";
        std::fs::write(app.0.join("commands/counter.toml"), commands).unwrap();
        // A bundle of files has no program that would answer.
        let whole = manifest::bundle::template("org.example.counter", "A", "P", "MIT");
        let mut files: Value = serde_json::from_str(&whole).unwrap();
        files["programs"] = json!({});
        files["commands"] = json!([]);
        let files = format!("{files:#}");
        assert!(from_json(&files).is_ok());
        let added = add_actions(&app.0, &files, &Declared::default(), &[]).unwrap();
        assert!(refusal("org.example.counter", &added.findings).is_some(), "{added:?}");
        assert!(added.findings.iter().any(|finding| finding.rule == "manifest"), "{added:?}");
    }

    #[test]
    fn what_is_asked_more_than_before_is_named() {
        let manifest = |permissions: &str| {
            manifest::bundle::template("org.example.a", "A", "P", "MIT")
                .replace("\"permissions\": {}", &format!("\"permissions\": {permissions}"))
        };
        let before = manifest(
            "{ \"network.listen\": { \"need\": \"required\", \"ports\": [80] },
               \"notifications\": { \"need\": \"required\" } }",
        );
        let now = manifest(
            "{ \"network.listen\": { \"need\": \"required\", \"ports\": [80, 443] },
               \"notifications\": { \"need\": \"optional\" },
               \"network.outbound\": { \"need\": \"required\" } }",
        );
        assert_eq!(asks_more(&before, &now).unwrap(), ["network.listen", "network.outbound"]);
        assert!(asks_more(&now, &before).unwrap().is_empty());
    }

    #[test]
    fn the_licenses_are_of_the_crates_the_program_holds() {
        let folder = scratch("licenses");
        let krate = folder.0.join("dep");
        std::fs::create_dir_all(&krate).unwrap();
        std::fs::write(krate.join("LICENSE-MIT"), "Permission is granted.\r\n").unwrap();
        std::fs::write(krate.join("Cargo.toml"), "").unwrap();
        let package = |id: &str, name: &str| {
            json!({ "id": id, "name": name, "version": "1.0.0", "license": "MIT",
                    "manifest_path": krate.join("Cargo.toml") })
        };
        let dep = |id: &str, kind: Value| json!({ "pkg": id, "dep_kinds": [{ "kind": kind }] });
        let metadata = json!({
            "packages": [package("app", "app"), package("a", "alpha"), package("t", "tool"),
                         package("d", "deep")],
            "workspace_members": ["app"],
            "resolve": { "nodes": [
                { "id": "app", "deps": [dep("a", Value::Null), dep("t", json!("dev"))] },
                { "id": "a", "deps": [dep("d", Value::Null)] },
            ] },
        });
        let sdk = folder.0.join("sdk");
        for (part, says) in [
            ("mlibc/LICENSE", "Of the C library."),
            ("alpha-1.0.0/LICENSE", "Said above."),
            ("rust/licenses/MIT.txt", "Of the standard library."),
            ("rust/licenses/Apache-2.0.txt", "Or this."),
            ("LICENSE-MIT", "The SDK's own."),
        ] {
            write(&sdk.join("licenses").join(part), says).unwrap();
        }
        let text = licenses(&metadata, "app", &sdk).unwrap();
        for has in
            ["\nmlibc\n\n--- LICENSE\n\nOf the C library.", "Of the standard library.", "Or this."]
        {
            assert!(text.contains(has), "{has}: {text}");
        }
        assert!(!text.contains("Said above.") && !text.contains("The SDK's own."), "{text}");
        assert!(text.contains("alpha 1.0.0: MIT") && text.contains("deep 1.0.0"), "{text}");
        assert!(text.contains("Permission is granted."), "{text}");
        assert!(!text.contains("tool") && !text.contains("\napp "), "{text}");
        assert!(licenses(&json!({}), "app", &sdk).is_err());
    }

    #[test]
    fn a_crate_puts_no_file_of_the_developers_in_a_bundle() {
        let folder = scratch("outside");
        let krate = folder.0.join("repository/dep");
        std::fs::create_dir_all(&krate).unwrap();
        for (path, text) in [
            ("id_ed25519", "secret"),
            ("repository/LICENSE", "Above it."),
            ("repository/dep/TERMS", "Its own."),
        ] {
            std::fs::write(folder.0.join(path), text).unwrap();
        }
        let license = |file: &Path| {
            let mut text = String::new();
            let krate = json!({ "name": "a", "version": "1.0.0", "license_file": file,
                                "manifest_path": krate.join("Cargo.toml") });
            crate_license(&mut text, &krate).unwrap();
            text
        };
        assert!(license(Path::new("TERMS")).contains("Its own."));
        assert!(license(Path::new("../LICENSE")).contains("Above it."));
        for file in [folder.0.join("id_ed25519"), "../../id_ed25519".into()] {
            let text = license(&file);
            assert!(!text.contains("secret") && text.contains("outside its folder"), "{text}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("../../id_ed25519", krate.join("LICENSE")).unwrap();
            assert!(!license(Path::new("TERMS")).contains("secret"));
        }
    }
}
