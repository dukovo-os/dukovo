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
use manifest::bundle::actions::SKILLS;
use manifest::bundle::{Manifest, from_json};
use serde_json::Value;

use crate::error::{make_folder, read, write};
use crate::project::{Defaults, Project};
use crate::{Context, Error, Result, facts};

/// The folder of the licenses of what an app is made of, and the file in it.
pub const LICENSES: &str = "licenses/third-party.txt";

/// The biggest icon.
const ICON_MAX: u64 = 1 << 20;
/// The most files copied into a bundle from one folder of the project.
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
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("removing {}", folder.display()))?;
    }
    make_folder(folder)?;
    let programs: Vec<PathBuf> = stage.program.map(Path::to_path_buf).into_iter().collect();
    let manifest = project.manifest(stage.defaults)?;
    let added = add_actions(&project.folder, &manifest, &project.bundle.actions, &programs)?;
    added.findings.iter().for_each(say);
    if let Some(error) = refusal(&project.bundle.id, &added.findings) {
        return Err(error);
    }
    write(&folder.join(dkv::MANIFEST), &added.manifest)?;
    if let Some(program) = stage.program {
        let installed = folder.join("bin").join(project.program());
        copy(program, &installed)?;
        make_program(&installed)?;
    }
    icon(stage, folder)?;
    for name in ["i18n", SKILLS] {
        let from = project.folder.join(name);
        if from.is_dir() {
            copy_tree(&from, &folder.join(name))?;
        }
    }
    for name in &project.bundle.folders {
        let from = project.folder.join(name);
        let meta = std::fs::symlink_metadata(&from)
            .context(|| format!("`{name}` of [files] in bundle.toml is not there"))?;
        if !meta.is_dir() {
            return Err(Error::new(format!("`{name}` of [files] in bundle.toml is no folder")));
        }
        copy_tree(&from, &folder.join(name))?;
    }
    if let Some(text) = stage.licenses {
        write(&folder.join(LICENSES), text)?;
    }
    Ok(added.manifest)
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
fn own_sockets(id: &str, path: &Path) -> Result<Option<Finding>> {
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
/// as are the crates only its tests and its build use.
///
/// # Errors
///
/// If `metadata` is not as `cargo metadata` writes it, or a license file
/// cannot be read.
pub fn licenses(metadata: &Value, package: &str) -> Result<String> {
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
    let mut text = "The crates this app is made of, with their licenses.\n".to_string();
    for krate in crates {
        crate_license(&mut text, krate)?;
        if text.len() > LICENSES_MAX {
            return Err(Error::new("the licenses of the app's crates take more than 8 MiB"));
        }
    }
    Ok(text)
}

/// Adds to `text` the license of one crate of `cargo metadata`.
fn crate_license(text: &mut String, krate: &Value) -> Result<()> {
    let name = krate["name"].as_str().unwrap_or("?");
    let version = krate["version"].as_str().unwrap_or("?");
    let license = krate["license"].as_str().unwrap_or("see the file below");
    let _ = write!(text, "\n\n{name} {version}: {license}\n");
    let Some(folder) = krate["manifest_path"].as_str().and_then(|p| Path::new(p).parent()) else {
        return Ok(());
    };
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
    for path in files {
        let length =
            std::fs::metadata(&path).context(|| format!("reading {}", path.display()))?.len();
        if length > LICENSE_MAX {
            return Err(Error::new(format!("{} is too big for a license", path.display())));
        }
        let shown = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let body = std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
        let body = String::from_utf8_lossy(&body).replace("\r\n", "\n");
        let _ = write!(text, "\n--- {}\n\n{}\n", shown.unwrap_or_default(), body.trim_end());
    }
    Ok(())
}

/// Puts the icon the app names in the bundle.
fn icon(stage: &Stage<'_>, folder: &Path) -> Result<()> {
    let project = stage.project;
    let Some(installed) = project.icon_path() else { return Ok(()) };
    let line = project.bundle.line("icon");
    let toml = project.folder.join(crate::bundle::FILE);
    let from = match project.bundle.icon_file() {
        Some(file) => project.folder.join(file),
        None => stage.icons.join(format!("{}.svg", project.bundle.icon)),
    };
    let meta = std::fs::symlink_metadata(&from);
    if !meta.as_ref().is_ok_and(std::fs::Metadata::is_file) {
        return Err(Error::new(match project.bundle.icon_file() {
            Some(file) => format!("{}:{line}: the icon {file} is not there", toml.display()),
            None => format!(
                "{}:{line}: the icon `{}` is not in the system's set (the files of {})",
                toml.display(),
                project.bundle.icon,
                stage.icons.display()
            ),
        })
        .hint("Name an icon of the set, or a file icon.svg or icon.png of the project."));
    }
    if meta.is_ok_and(|meta| meta.len() > ICON_MAX) {
        return Err(Error::new(format!("{} is bigger than a MiB", from.display())));
    }
    if project.bundle.icon_file().is_some() {
        check_picture(&from)?;
    }
    copy(&from, &folder.join(installed))
}

/// Checks that a picture of the project is the kind its name says.
fn check_picture(path: &Path) -> Result<()> {
    let png = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
    let ok = if png {
        let bytes = std::fs::read(path).context(|| format!("reading {}", path.display()))?;
        bytes.starts_with(b"\x89PNG\r\n\x1a\n")
    } else {
        read(path)?.contains("<svg")
    };
    if ok {
        Ok(())
    } else {
        let kind = if png { "PNG" } else { "SVG" };
        Err(Error::new(format!("{} is no {kind} picture", path.display())))
    }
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

/// Gives the program at `path` the mode of one, where files have modes.
fn make_program(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .context(|| format!("writing {}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Copies the folder `from` to `to`: its files and folders, and nothing
/// else, so that no link leads what is packed out of the project.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let mut pending = vec![(from.to_path_buf(), to.to_path_buf())];
    let mut files = 0;
    while let Some((from, to)) = pending.pop() {
        make_folder(&to)?;
        for entry in std::fs::read_dir(&from).context(|| format!("reading {}", from.display()))? {
            let entry = entry.context(|| format!("reading {}", from.display()))?;
            let kind = entry.file_type().context(|| format!("reading {}", from.display()))?;
            let target = to.join(entry.file_name());
            files += 1;
            if files > FILES_MAX {
                return Err(Error::new(format!(
                    "{} holds more than {FILES_MAX} files",
                    from.display()
                )));
            }
            if kind.is_dir() {
                pending.push((entry.path(), target));
            } else if kind.is_file() {
                copy(&entry.path(), &target)?;
            } else {
                return Err(Error::new(format!(
                    "{} is a link or a device, which a bundle may not hold",
                    entry.path().display()
                )));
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

    #[test]
    fn a_link_in_the_project_is_not_packed() {
        let (folder, project, program) = app("link", "");
        std::fs::create_dir_all(folder.0.join("i18n")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", folder.0.join("i18n/x")).unwrap();
        let error = make(&folder.0, &project, &program).unwrap_err();
        assert!(error.message.contains("is a link"), "{error}");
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
        let text = licenses(&metadata, "app").unwrap();
        assert!(text.contains("alpha 1.0.0: MIT") && text.contains("deep 1.0.0"), "{text}");
        assert!(text.contains("Permission is granted."), "{text}");
        assert!(!text.contains("tool") && !text.contains("\napp "), "{text}");
        assert!(licenses(&json!({}), "app").is_err());
    }
}
