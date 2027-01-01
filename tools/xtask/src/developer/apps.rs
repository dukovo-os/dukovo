// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps whose code the developer site shows: the SDK's samples, the app
//! that `dukovo new` writes and the steps of the Notes app. Each is a project of its own, as a reader has
//! it, so they are put together under `target/developer/apps` into one
//! workspace, with the tree's DukUI in place of the published one, and are
//! built and tested there at once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::{Context, Ctx, Error, Result, patched, process, userspace};

/// The samples, each a project of its own.
pub const SAMPLES: &str = "userspace/programs/sdk/samples";

/// The steps of the Notes app: each folder `step-N` holds the files that
/// step changes. The last step is the sample.
pub const STEPS: &str = "docs/developer/learn/notes";

/// The app that `dukovo new` writes, without the files that are filled in for
/// each project: those are the sample's that it is a smaller one of.
pub const NEW_APP: &str = "userspace/programs/sdk/dukovo/templates/app";

/// The sample that [`NEW_APP`] is a smaller one of.
const NEW_APP_IS: &str = "counter";

/// The name of [`NEW_APP`] in the workspace.
const NEW_APP_NAME: &str = "new-app";

/// What is written after the code of [`NEW_APP`] for its picture, which a new
/// project does without: `dukovo preview` shows it the app itself.
const NEW_APP_PREVIEW: &str = r#"
#[dukui::preview]
fn counting() -> App {
    let window = || Window::new(Counter { count: 3 }).size(500.0, 260.0);
    App::new("org.example.counter").window(window)
}
"#;

/// The package of the examples of the reference and the pictures of the
/// design pages, which is one of the programs' workspace.
pub const EXAMPLES: &str = "userspace/programs/sdk/examples";

/// The crate of [`EXAMPLES`].
const EXAMPLES_PACKAGE: &str = "dukui-examples";

/// A project made of the files of each of its layers, where a later one
/// goes before an earlier one.
#[derive(Debug, PartialEq)]
struct App {
    /// Its folder in the workspace and the name of its package.
    name: String,
    layers: Vec<PathBuf>,
}

/// A test program, whose previews can be asked for pictures.
#[derive(Debug)]
pub struct Program {
    /// The folder of the tree that its files are in, or of the layers for a
    /// step, which a picture's address starts with.
    pub folder: String,
    pub file: PathBuf,
    /// The project it is built from.
    pub project: PathBuf,
}

/// Builds the test program of every app and example, and with `test` runs
/// the apps' tests. The examples' own are run with the programs' unit
/// tests.
pub fn build(ctx: &Ctx, test: bool) -> Result<Vec<Program>> {
    let mut cmd = userspace::host_cargo_of(ctx, "test", &[EXAMPLES_PACKAGE])?;
    let mut programs = built(ctx, &mut cmd, |_| Some(EXAMPLES.to_string()))?;

    let apps = apps(&ctx.root)?;
    let workspace = ctx.target.join("developer/apps");
    write_workspace(ctx, &apps, &workspace)?;
    let folder = |project: &Path| {
        let name = project.file_name()?.to_str()?;
        Some(match name.strip_prefix("notes-step-") {
            Some(step) => format!("{STEPS}/step-{step}"),
            None if name == NEW_APP_NAME => NEW_APP.to_string(),
            None => format!("{SAMPLES}/{name}"),
        })
    };
    programs.extend(built(ctx, &mut cargo(ctx, &workspace), folder)?);
    if test {
        process::run(ctx, &mut cargo(ctx, &workspace))?;
    }
    Ok(programs)
}

fn cargo(ctx: &Ctx, workspace: &Path) -> Command {
    let mut cmd = process::cargo(ctx);
    cmd.args(["test", "--workspace", "--manifest-path"])
        .arg(workspace.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(ctx.target.join("programs-host"));
    cmd
}

/// Builds what `cmd` would test, and finds the programs Cargo made of the
/// projects that `folder` knows.
fn built(
    ctx: &Ctx,
    cmd: &mut Command,
    folder: impl Fn(&Path) -> Option<String>,
) -> Result<Vec<Program>> {
    cmd.args(["--no-run", "--message-format=json-render-diagnostics"]);
    let out = process::output(ctx, cmd)?;
    let programs = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let told: Value = serde_json::from_str(line).ok()?;
            let file = PathBuf::from(told.get("executable")?.as_str()?);
            let project = Path::new(told.get("manifest_path")?.as_str()?).parent()?.to_path_buf();
            told["profile"]["test"].as_bool()?.then_some(())?;
            Some(Program { folder: folder(&project)?, file, project })
        })
        .collect();
    Ok(programs)
}

/// The preview that a page shows beside the whole of an app's file.
pub fn preview_of(path: &str, file: &str) -> Option<String> {
    let shown = if path == format!("{NEW_APP}/src/main.rs") { NEW_APP_PREVIEW } else { file };
    super::previews(shown).first().map(ToString::to_string)
}

/// Every app, by the folders of the tree.
fn apps(root: &Path) -> Result<Vec<App>> {
    let samples = folders(&root.join(SAMPLES), "")?;
    let mut apps: Vec<App> =
        samples.into_iter().map(|(name, folder)| App { name, layers: vec![folder] }).collect();
    let mut layers = Vec::new();
    for (name, folder) in folders(&root.join(STEPS), "step-")? {
        layers.push(folder);
        apps.push(App { name: format!("notes-{name}"), layers: layers.clone() });
    }
    let layers = vec![root.join(SAMPLES).join(NEW_APP_IS), root.join(NEW_APP)];
    apps.push(App { name: NEW_APP_NAME.to_string(), layers });
    Ok(apps)
}

/// The folders below `folder` whose names start with `start`, in order.
pub fn folders(folder: &Path, start: &str) -> Result<BTreeMap<String, PathBuf>> {
    let mut found = BTreeMap::new();
    if !folder.exists() {
        return Ok(found);
    }
    let reading = || format!("reading {}", folder.display());
    for entry in std::fs::read_dir(folder).context(reading)? {
        let path = entry.context(reading)?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if path.is_dir() && name.starts_with(start) {
            found.insert(name, path);
        }
    }
    Ok(found)
}

/// Writes the workspace. A file that is as it was is left alone, so that
/// Cargo builds only what changed.
fn write_workspace(ctx: &Ctx, apps: &[App], workspace: &Path) -> Result<()> {
    let mut files: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    for app in apps {
        for layer in &app.layers {
            collect(layer, &workspace.join(&app.name), &mut files)?;
        }
        if app.name == NEW_APP_NAME {
            let main = files.entry(workspace.join(&app.name).join("src/main.rs")).or_default();
            main.extend_from_slice(NEW_APP_PREVIEW.as_bytes());
        }
        let manifest = workspace.join(&app.name).join("Cargo.toml");
        let text = files
            .get(&manifest)
            .ok_or_else(|| Error::new(format!("{} has no Cargo.toml", app.name)))?;
        let member = member(&String::from_utf8_lossy(text), &app.name)?;
        files.insert(manifest, member.into_bytes());
    }
    files.insert(workspace.join("Cargo.toml"), root(ctx, apps)?.into_bytes());
    let lock = workspace.join("Cargo.lock");
    let seed = std::fs::read(ctx.root.join(userspace::HOST_LOCK))
        .context(|| format!("reading {}", userspace::HOST_LOCK))?;
    // Cargo takes its own packages into the lock, so the lock is written
    // anew only when the programs' has changed.
    let seeded = workspace.join("seeded-from");
    if std::fs::read(&seeded).ok().as_deref() != Some(seed.as_slice()) || !lock.exists() {
        files.insert(lock.clone(), seed.clone());
        files.insert(seeded.clone(), seed);
    }
    forget(workspace, &|path| files.contains_key(path) || path == lock || path == seeded)?;
    for (path, bytes) in &files {
        if std::fs::read(path).ok().as_ref() != Some(bytes) {
            process::create_dir(path.parent().unwrap_or(workspace))?;
            std::fs::write(path, bytes).context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Adds the files of `from`, but for those a project's words are filled into.
fn collect(from: &Path, to: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) -> Result<()> {
    let reading = || format!("reading {}", from.display());
    for entry in std::fs::read_dir(from).context(reading)? {
        let path = entry.context(reading)?.path();
        let to = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            collect(&path, &to, files)?;
        } else if path.extension().is_none_or(|end| end != "in") {
            files.insert(to, std::fs::read(&path).context(reading)?);
        }
    }
    Ok(())
}

/// Takes away the files of an app that has them no longer.
fn forget(folder: &Path, kept: &dyn Fn(&Path) -> bool) -> Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    let reading = || format!("reading {}", folder.display());
    for entry in std::fs::read_dir(folder).context(reading)? {
        let path = entry.context(reading)?.path();
        if path.is_dir() {
            forget(&path, kept)?;
        } else if !kept(&path) {
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
}

/// An app's `Cargo.toml` as a member of the workspace: a package of the
/// name its folder has, whose tests can be asked for pictures. How it is
/// built is the workspace's to say.
fn member(text: &str, name: &str) -> Result<String> {
    let wrong = |what: &str| Error::new(format!("the Cargo.toml of {name} {what}"));
    let mut manifest: toml::Table =
        text.parse().map_err(|error| wrong(&format!("cannot be read: {error}")))?;
    manifest.remove("workspace").ok_or_else(|| wrong("is no workspace of its own"))?;
    manifest.remove("profile");
    let package = manifest.get_mut("package").and_then(toml::Value::as_table_mut);
    package.ok_or_else(|| wrong("has no package"))?.insert("name".into(), name.into());
    let testing = manifest
        .get_mut("dev-dependencies")
        .and_then(|needs| needs.get_mut("dukui")?.get_mut("features")?.as_array_mut());
    if let Some(features) = testing {
        features.push("preview".into());
    }
    Ok(manifest.to_string())
}

fn root(ctx: &Ctx, apps: &[App]) -> Result<String> {
    patched::ensure(ctx, &patched::PROGRAMS)?;
    let members: Vec<String> = apps.iter().map(|app| format!("{:?}", app.name)).collect();
    let mut out = format!(
        "[workspace]\nresolver = \"3\"\nmembers = [{}]\n\n[patch.crates-io]\ndukui = {{ path = {:?} }}\n",
        members.join(", "),
        ctx.root.join("userspace/programs/dukui/dukui")
    );
    for krate in patched::crates(ctx, &patched::PROGRAMS)? {
        let folder = patched::dir(ctx, &patched::PROGRAMS, &krate);
        out.push_str(&format!("{} = {{ path = {folder:?} }}\n", krate.name));
    }
    let sample = ctx.root.join(SAMPLES).join("counter/Cargo.toml");
    let text =
        std::fs::read_to_string(&sample).context(|| format!("reading {}", sample.display()))?;
    out.push_str(
        &profile(&text)
            .map_err(|error| Error::new(format!("{} cannot be read: {error}", sample.display())))?,
    );
    let programs = ctx.root.join("userspace/programs/Cargo.toml");
    let text =
        std::fs::read_to_string(&programs).context(|| format!("reading {}", programs.display()))?;
    out.push_str(
        &debug_info(&text).map_err(|error| {
            Error::new(format!("{} cannot be read: {error}", programs.display()))
        })?,
    );
    out.push_str(&without_debug_info(apps));
    Ok(out)
}

/// The part of an app's `Cargo.toml` that says how its builds are made.
fn profile(text: &str) -> std::result::Result<String, toml::de::Error> {
    let manifest: toml::Table = text.parse()?;
    let profile = manifest.into_iter().filter(|(name, _)| name == "profile");
    Ok(format!("\n{}", profile.collect::<toml::Table>()))
}

/// How much debug info the programs' tests are built with, as their
/// workspace's `Cargo.toml` says it. The apps' must say the same, or Cargo
/// builds every crate the two share a second time.
fn debug_info(programs: &str) -> std::result::Result<String, toml::de::Error> {
    let manifest: toml::Table = programs.parse()?;
    let debug = manifest.get("profile").and_then(|p| p.get("dev")?.get("debug"));
    Ok(debug.map_or_default(|debug| format!("\n[profile.dev]\ndebug = {debug}\n")))
}

/// The profiles that leave the debug info out of the apps' programs. Each has
/// two, which would hold all of DukUI's again: 25 GB for all apps, more than
/// CI's machines have left. The crates keep theirs, so that they are the ones
/// that the programs' tests built.
fn without_debug_info(apps: &[App]) -> String {
    let profile =
        |app: &App| format!("\n[profile.dev.package.{}]\nstrip = \"debuginfo\"\n", app.name);
    apps.iter().map(profile).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_joins_the_workspace_under_its_folders_name() {
        let text = "[package]\nname = \"notes\"\nversion = \"0.1.0\"\n\n[dependencies]\ndukui = \"1\"\n\n\
                    [dev-dependencies]\ndukui = { version = \"1\", features = [\"testing\"] }\n\n\
                    [profile.dev.package]\ndukui-render.opt-level = 2\n\n[workspace]\n";
        let member: toml::Table = member(text, "notes-step-1").unwrap().parse().unwrap();
        assert_eq!(member["package"]["name"].as_str(), Some("notes-step-1"));
        assert!(!member.contains_key("workspace") && !member.contains_key("profile"));
        let root: toml::Table = profile(text).unwrap().parse().unwrap();
        let drawing = &root["profile"]["dev"]["package"]["dukui-render"];
        assert_eq!(drawing["opt-level"].as_integer(), Some(2));
        let features = member["dev-dependencies"]["dukui"]["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert!(super::member("[package]\nname = \"a\"\n", "a").is_err());
    }

    #[test]
    fn a_step_has_the_files_of_those_before_it() {
        let root =
            std::env::temp_dir().join(format!("xtask-developer-apps-{}", std::process::id()));
        for folder in ["step-1", "step-2"] {
            std::fs::create_dir_all(root.join(STEPS).join(folder)).unwrap();
        }
        std::fs::create_dir_all(root.join(SAMPLES).join("notes")).unwrap();
        let apps = apps(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["notes", "notes-step-1", "notes-step-2", "new-app"]);
        assert_eq!(apps[2].layers.len(), 2);
        let profiles: toml::Table = without_debug_info(&apps).parse().unwrap();
        for app in &apps {
            let own = &profiles["profile"]["dev"]["package"][&app.name];
            assert_eq!(own["strip"].as_str(), Some("debuginfo"), "{}", app.name);
        }
    }

    /// The crates the apps share with the programs are built once only if both
    /// workspaces build them alike.
    #[test]
    fn the_apps_crates_have_the_debug_info_of_the_programs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let programs = std::fs::read_to_string(root.join("userspace/programs/Cargo.toml")).unwrap();
        let sample = root.join(SAMPLES).join("counter/Cargo.toml");
        let sample = std::fs::read_to_string(sample).unwrap();
        let apps = apps(&root).unwrap();
        let text = profile(&sample).unwrap()
            + &debug_info(&programs).unwrap()
            + &without_debug_info(&apps);
        let (apps, programs): (toml::Table, toml::Table) =
            (text.parse().unwrap(), programs.parse().unwrap());
        let (apps, programs) = (&apps["profile"]["dev"], &programs["profile"]["dev"]);
        assert_eq!(apps.get("debug"), programs.get("debug"));
        for (krate, profile) in programs["package"].as_table().unwrap() {
            if krate != "zstd-sys" {
                assert_eq!(apps["package"].get(krate), Some(profile), "{krate}");
            }
        }
        assert_eq!(debug_info("[profile.release]\nstrip = true\n").unwrap(), "");
    }
}
