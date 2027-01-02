// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo init`: makes a Dukovo project of a Cargo package that exists.
//!
//! It writes the files that are not there, `bundle.toml` and
//! `rust-toolchain.toml`, and shows what it would change in those that are,
//! as lines with `+` and `-`. It changes a file only after a yes. Every
//! question is asked before anything is written, so that a question nobody
//! answers leaves the project as it was. `toml_edit` keeps the comments and
//! the order of what it changes.

use std::path::{Path, PathBuf};

use app_build::{Error, Result, bundle};
use serde_json::{Value, json};
use toml_edit::{DocumentMut, InlineTable, Item, Table, value};

use super::new::git;
use super::templates::{self, Words};
use super::{EDITOR, Extras, GITHUB, ID, KIND, Kind, SDK, below, free_command, id_of, sdk_number};
use crate::Env;
use crate::cli::{Command, Given, Group};
use crate::outside;
use crate::packages;
use crate::say::{Say, Tone};
use crate::work;

/// `dukovo init`.
pub const INIT: Command = Command {
    name: "init",
    group: Some(Group::Begin),
    operands: "",
    brief: "make an app of a project you have",
    help: "Writes bundle.toml and rust-toolchain.toml for the Cargo package here, and\n\
           shows what it would add to Cargo.toml. It changes no file without a yes.",
    flags: &[KIND, EDITOR, GITHUB, ID, SDK],
    words: &[],
    run: Some(run),
};

/// The file rustup reads before `rust-toolchain.toml`.
const OLD_TOOLCHAIN: &str = "rust-toolchain";
const TOOLCHAIN: &str = "rust-toolchain.toml";
const CARGO: &str = "Cargo.toml";

/// A change to a file that exists, which is made only after a yes.
#[derive(Debug)]
struct Change {
    file: &'static str,
    /// The lines that change, each with its `+` or `-`, and the headings
    /// they stand under.
    diff: Vec<String>,
    text: String,
    /// The file as it was when the change was made of it.
    old: String,
}

/// What `init` is to do in a project.
#[derive(Debug)]
struct Plan {
    folder: PathBuf,
    kind: Kind,
    sdk: String,
    /// The files to write, none of which is there.
    new: Vec<(String, String)>,
    /// The files that are there and stay as they are.
    kept: Vec<String>,
    changes: Vec<Change>,
    /// What the person should know besides.
    warnings: Vec<String>,
}

fn run(env: &Env, given: &Given) -> Result<()> {
    if let Some(word) = given.operands.first() {
        return Err(Error::new(format!("`{word}` is one word too many"))
            .hint("`dukovo init` makes a project of the folder it is typed in."));
    }
    let plan = plan(&env.here, given, &packages::chosen(env)?)?;
    work::toolchain(env, &plan.sdk)?;
    let agreed = ask(env.say, &plan)?;
    apply(env.say, &plan, &agreed)
}

/// The nearest folder at or above `here` with a `Cargo.toml`.
fn package_folder(here: &Path) -> Result<PathBuf> {
    here.ancestors().find(|folder| folder.join(CARGO).is_file()).map(Path::to_path_buf).ok_or_else(
        || {
            Error::new(format!(
                "there is no Cargo project here: no {CARGO} in this folder or above"
            ))
            .hint("`dukovo new NAME` writes a new one.")
        },
    )
}

fn read(path: &Path) -> Result<String> {
    outside::read(path, outside::CARGO_TOML_MOST)
}

fn parse(path: &Path, text: &str) -> Result<DocumentMut> {
    text.parse().map_err(|why| Error::new(format!("{}: {why}", path.display())))
}

/// What to do for the package at or above `here`.
fn plan(here: &Path, given: &Given, chosen: &str) -> Result<Plan> {
    let folder = package_folder(here)?;
    let cargo_path = folder.join(CARGO);
    let cargo_text = read(&cargo_path)?;
    let cargo = parse(&cargo_path, &cargo_text)?;
    let name = package_name(&cargo_path, &cargo)?;
    if !has_program(&folder, &cargo) {
        return Err(Error::new(format!("{name} has no program"))
            .hint("An app is a package with a `src/main.rs`, or a `[[bin]]` of its own."));
    }
    let mut plan = Plan {
        folder: folder.clone(),
        kind: Kind::default(),
        sdk: String::new(),
        new: Vec::new(),
        kept: Vec::new(),
        changes: Vec::new(),
        warnings: Vec::new(),
    };
    let bundle_path = folder.join(bundle::FILE);
    if bundle_path.is_file() {
        keep_bundle(&mut plan, &bundle_path, given, chosen)?;
    } else {
        write_bundle(&mut plan, &name, &cargo, given, chosen)?;
    }
    toolchain(&mut plan)?;
    if plan.kind == Kind::App
        && let Some(change) = dukui(&cargo, &cargo_text)?
    {
        plan.changes.push(change);
    }
    let extras = Extras::given(given)?;
    extras.check_github(is_below_top(&folder))?;
    for (path, text) in extras.files(plan.kind) {
        if below(&folder, &path).exists() {
            plan.kept.push(path);
        } else {
            plan.new.push((path, text));
        }
    }
    Ok(plan)
}

/// Whether `folder` is in a Git repository that begins above it.
fn is_below_top(folder: &Path) -> bool {
    let said = git(folder).args(["rev-parse", "--show-prefix"]).output();
    said.is_ok_and(|said| said.status.success() && !said.stdout.trim_ascii().is_empty())
}

fn package_name(path: &Path, cargo: &DocumentMut) -> Result<String> {
    let name = cargo.get("package").and_then(|package| package.get("name")?.as_str());
    // What Cargo takes for a name, which goes into `bundle.toml` as it is.
    let fits = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    if let Some(bad) = name.and_then(|name| name.chars().find(|c| !fits(*c))) {
        return Err(Error::new(format!(
            "{}: a package's name has no `{}`",
            path.display(),
            bad.escape_debug()
        ))
        .hint("It is letters, digits, `-` and `_`."));
    }
    name.map(ToString::to_string).ok_or_else(|| {
        Error::new(format!("{} names no package", path.display())).hint(
            if cargo.contains_key("workspace") {
                "It is a workspace. Run `dukovo init` in the folder of the app's own package."
            } else {
                "A package has a `[package]` table with its `name`. `dukovo new NAME` writes one."
            },
        )
    })
}

/// Whether the package has a program that Cargo would build.
fn has_program(folder: &Path, cargo: &DocumentMut) -> bool {
    let named = cargo.get("bin").and_then(Item::as_array_of_tables);
    named.is_some_and(|bins| !bins.is_empty())
        || folder.join("src").join("main.rs").is_file()
        || folder.join("src").join("bin").is_dir()
}

/// Takes the kind and the SDK from the `bundle.toml` that is there, which
/// stays as it is.
fn keep_bundle(plan: &mut Plan, path: &Path, given: &Given, chosen: &str) -> Result<()> {
    let written = parse(path, &read(path)?)?;
    let said = |key: &str| written.get(key).and_then(Item::as_str);
    if let Some(flag) = [KIND.name, ID.name, SDK.name].into_iter().find(|flag| given.has(flag)) {
        return Err(Error::new(format!(
            "--{flag} would change {}, which is there",
            path.display()
        ))
        .hint("Change it in the file."));
    }
    plan.kind = said("kind").map_or(Ok(Kind::App), Kind::named)?;
    let sdk = said("sdk").ok_or_else(|| {
        Error::new(format!("{} has no `sdk` line", path.display()))
            .hint(format!("Add one, such as sdk = \"{chosen}\"."))
    })?;
    plan.sdk = sdk_number(Some(sdk))?;
    plan.kept.push(bundle::FILE.to_string());
    Ok(())
}

/// Plans the `bundle.toml` of a project that has none.
fn write_bundle(
    plan: &mut Plan,
    name: &str,
    cargo: &DocumentMut,
    given: &Given,
    chosen: &str,
) -> Result<()> {
    let kind = given.value(KIND.name).map(Kind::named).transpose()?;
    plan.kind =
        kind.unwrap_or_else(|| if depends_on_dukui(cargo) { Kind::App } else { Kind::Command });
    if plan.kind.is_written_by_new_alone() {
        let name = plan.kind.name();
        return Err(Error::new(format!("`init` writes no {name}"))
            .hint(format!("`dukovo new NAME --kind {name}` writes one.")));
    }
    if !plan.kind.has_program() {
        return Err(Error::new("a project of files has no program, and this one has")
            .hint("`dukovo new NAME --kind files` writes one."));
    }
    plan.sdk = match given.value(SDK.name) {
        Some(number) => sdk_number(Some(number))?,
        None => chosen.to_string(),
    };
    let id = match given.value(ID.name) {
        Some(id) => id_of(name, Some(id))?,
        None => id_in_code(&plan.folder).map_or_else(|| id_from_package(name), Ok)?,
    };
    free_command(&id)?;
    // The bundle's name is the package's, which may hold `_`.
    let words = Words { name: name.to_string(), id, sdk: plan.sdk.clone() };
    plan.new.push((bundle::FILE.to_string(), templates::bundle(plan.kind, &words)));
    Ok(())
}

fn depends_on_dukui(cargo: &DocumentMut) -> bool {
    cargo.get("dependencies").and_then(|all| all.get("dukui")).is_some()
}

/// The ID the app's code gives itself, which `launch` holds to the one in
/// `bundle.toml`: the first `App::new("..")` of `src/main.rs`.
fn id_in_code(folder: &Path) -> Option<String> {
    let code = outside::read(&folder.join("src").join("main.rs"), outside::SOURCE_MOST).ok()?;
    let (_, after) = code.split_once("App::new(\"")?;
    let (id, _) = after.split_once('"')?;
    manifest::bundle::check_id(id).is_ok().then(|| id.to_string())
}

/// The ID under `org.example` of the package `name`, whose `_` and capitals
/// an ID does not take.
fn id_from_package(name: &str) -> Result<String> {
    let last = name.to_ascii_lowercase().replace('_', "-");
    id_of(last.trim_matches('-'), None).map_err(|_| {
        Error::new(format!("no ID can be made of the package's name `{name}`"))
            .hint("Give it one with `--id org.example.notes`.")
    })
}

/// Plans `rust-toolchain.toml`, or the change to the one there.
fn toolchain(plan: &mut Plan) -> Result<()> {
    let name = app_build::toolchain::name(&plan.sdk);
    let older = outside::read(&plan.folder.join(OLD_TOOLCHAIN), outside::CARGO_TOML_MOST).ok();
    if older.is_some_and(|text| text.trim() != name) {
        plan.warnings.push(format!(
            "{OLD_TOOLCHAIN} is read before {TOOLCHAIN}: remove it, or have it say {name}"
        ));
    }
    let path = plan.folder.join(TOOLCHAIN);
    if !path.is_file() {
        plan.new.push((TOOLCHAIN.to_string(), templates::toolchain_file(&plan.sdk)));
        return Ok(());
    }
    let old = read(&path)?;
    let mut document = parse(&path, &old)?;
    let table = document.entry("toolchain").or_insert(Item::Table(Table::new()));
    let Some(table) = table.as_table_like_mut() else {
        return Err(Error::new(format!("{}: `toolchain` is no table", path.display())));
    };
    let channel = table.get("channel").and_then(Item::as_str).map(ToString::to_string);
    if channel.as_deref() == Some(&name) {
        plan.kept.push(TOOLCHAIN.to_string());
        return Ok(());
    }
    let mut diff = vec!["  [toolchain]".to_string()];
    for key in ["channel", "path"] {
        if let Some(said) = table.get(key).and_then(Item::as_value) {
            diff.push(format!("- {key} = {}", said.to_string().trim()));
        }
    }
    diff.push(format!("+ channel = \"{name}\""));
    // rustup takes a channel or a path, never both.
    table.remove("path");
    table.insert("channel", value(&name));
    let text = with_line_ends_of(&old, document.to_string());
    plan.changes.push(Change { file: TOOLCHAIN, diff, text, old });
    Ok(())
}

/// The change that has `Cargo.toml` depend on DukUI, and on its testing
/// engine for tests, where it does not say.
fn dukui(cargo: &DocumentMut, text: &str) -> Result<Option<Change>> {
    let mut changed = cargo.clone();
    let mut diff = Vec::new();
    let depended = changed.get("dependencies").and_then(|all| all.get("dukui")).cloned();
    if depended.is_none() {
        add(&mut changed, "dependencies", value(templates::RELEASE), &mut diff)?;
    }
    if changed.get("dev-dependencies").and_then(|all| all.get("dukui")).is_none() {
        let testing = testing(depended.as_ref());
        add(&mut changed, "dev-dependencies", value(testing), &mut diff)?;
    }
    if diff.is_empty() {
        return Ok(None);
    }
    let new = with_line_ends_of(text, changed.to_string());
    Ok(Some(Change { file: CARGO, diff, text: new, old: text.to_string() }))
}

/// The dependency `depended` with the testing feature, or that of this
/// release when there is none.
fn testing(depended: Option<&Item>) -> InlineTable {
    let mut spec = match depended.and_then(|item| item.clone().into_value().ok()) {
        Some(toml_edit::Value::InlineTable(spec)) => spec,
        Some(version) => InlineTable::from_iter([("version", version)]),
        None => InlineTable::from_iter([("version", templates::RELEASE)]),
    };
    spec.remove("optional");
    let features = spec.entry("features").or_insert_with(|| toml_edit::Array::new().into());
    if let Some(features) = features.as_array_mut()
        && !features.iter().any(|feature| feature.as_str() == Some("testing"))
    {
        features.push("testing");
    }
    spec.fmt();
    spec
}

/// Puts `dukui = spec` in the table `table` of `cargo`, and the lines of
/// that change in `diff`.
fn add(cargo: &mut DocumentMut, table: &str, spec: Item, diff: &mut Vec<String>) -> Result<()> {
    let heading = if cargo.contains_key(table) { ' ' } else { '+' };
    let held = cargo.entry(table).or_insert(Item::Table(Table::new()));
    let Some(held) = held.as_table_like_mut() else {
        return Err(Error::new(format!("{CARGO}: `{table}` is no table")));
    };
    let line = spec.as_value().map_or_else(String::new, ToString::to_string);
    diff.push(format!("{heading} [{table}]"));
    diff.push(format!("+ dukui = {}", line.trim()));
    held.insert("dukui", spec);
    Ok(())
}

/// `new` with the line ends `old` has.
pub(crate) fn with_line_ends_of(old: &str, new: String) -> String {
    if old.contains("\r\n") { new.replace("\r\n", "\n").replace('\n', "\r\n") } else { new }
}

/// Shows each change and asks for it: the files the person agreed to.
fn ask(say: Say, plan: &Plan) -> Result<Vec<&'static str>> {
    let mut agreed = Vec::new();
    for change in &plan.changes {
        say.lines(&format!("\n{} would change:", say.tone(Tone::Place, change.file)));
        for line in &change.diff {
            say.lines(&format!("  {line}"));
        }
        say.object(&json!({ "kind": "change", "file": change.file, "lines": change.diff }));
        if say.agree(&format!("Change {}?", change.file))? {
            agreed.push(change.file);
        }
    }
    Ok(agreed)
}

/// Writes the new files and the changes agreed to.
fn apply(say: Say, plan: &Plan, agreed: &[&str]) -> Result<()> {
    let told = |state: &str, tone: Tone, file: &str| {
        say.news(tone, state, file, &[("file", Value::from(file))]);
    };
    for (path, text) in &plan.new {
        super::write_file(&plan.folder, path, text)?;
        told("wrote", Tone::Good, path);
    }
    for path in &plan.kept {
        told("kept", Tone::Faint, path);
    }
    for change in &plan.changes {
        if agreed.contains(&change.file) {
            let path = plan.folder.join(change.file);
            // What was saved while the SDK came and the question waited is
            // the person's, and the text made of the older file has none.
            if read(&path)? != change.old {
                return Err(Error::new(format!("{} changed meanwhile", change.file))
                    .hint("Type `dukovo init` again."));
            }
            outside::replace(&path, change.text.as_bytes())?;
            told("changed", Tone::Good, change.file);
        } else {
            told("kept", Tone::Notice, change.file);
        }
    }
    for warning in &plan.warnings {
        say.news(Tone::Notice, "notice", warning, &[]);
    }
    say.lines("\nNext:  dukovo run               run it on a Dukovo");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::cli;
    use crate::project::tests::{listing, scratch};
    use crate::say::Form;

    /// The SDK a new `bundle.toml` names when the person has chosen none.
    fn own() -> String {
        sdk_number(None).unwrap()
    }

    fn line(text: &str) -> Given {
        const TABLE: &[Command] = &[INIT];
        let words: Vec<String> = text.split_whitespace().map(ToString::to_string).collect();
        cli::read(TABLE, &words).unwrap().1
    }

    /// A Cargo package in a new folder of `name`'s, with `files`.
    fn package(name: &str, files: &[(&str, &str)]) -> PathBuf {
        // The tests of `new` run beside these, with folders of their own.
        let folder = scratch(&format!("init-{name}"));
        for (path, text) in files {
            super::super::write_file(&folder, path, text).unwrap();
        }
        folder
    }

    const MAIN: &str = "fn main() {}\n";

    const LOAN: &str = "# The loan calculator.\n[package]\nname = \"loan_app\"\n\
        version = \"0.2.0\" # kept\n\n[dependencies]\nserde = \"1\"\n";

    fn read_of(folder: &Path, file: &str) -> String {
        fs::read_to_string(folder.join(file)).unwrap()
    }

    fn done(folder: &Path, text: &str, agree: bool) -> Plan {
        let plan = plan(folder, &line(text), &own()).unwrap();
        let say = Say::new(Form::Quiet, agree);
        let agreed = if agree { ask(say, &plan).unwrap() } else { Vec::new() };
        apply(say, &plan, &agreed).unwrap();
        plan
    }

    #[test]
    fn a_package_without_dukui_gets_its_two_files_and_keeps_its_own() {
        let folder = package("plain", &[("Cargo.toml", LOAN), ("src/main.rs", MAIN)]);
        let plan = done(&folder, "init", true);
        let files = listing(&folder);
        let cargo = read_of(&folder, "Cargo.toml");
        let bundle = read_of(&folder, "bundle.toml");
        let toolchain = read_of(&folder, "rust-toolchain.toml");
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(plan.kind, Kind::Command);
        assert!(plan.changes.is_empty());
        assert_eq!(cargo, LOAN);
        assert_eq!(
            files,
            ["Cargo.toml", "bundle.toml", "rust-toolchain.toml", "src/", "src/main.rs"]
        );
        assert!(bundle.contains("id = \"org.example.loan-app\""), "{bundle}");
        assert!(bundle.contains("name = \"Loan App\""), "{bundle}");
        assert!(bundle.contains("kind = \"command\""), "{bundle}");
        assert!(toolchain.contains("channel = \"dukovo-1.0\""), "{toolchain}");
    }

    #[test]
    fn the_workflow_is_for_an_app_at_the_top_of_its_repository() {
        let files = [("notes/Cargo.toml", LOAN), ("notes/src/main.rs", MAIN)];
        let top = package("init-github-below", &files);
        let folder = top.join("notes");
        let planned = |text: &str| plan(&folder, &line(text), &own());
        let begins = |at: &Path| git(at).args(["init", "--quiet"]).status().unwrap().success();
        assert!(begins(&top));
        let why = planned("init --github").map(drop).unwrap_err();
        assert!(why.message.contains("at the top of its repository"), "{why}");
        planned("init").unwrap();
        assert!(begins(&folder));
        let plan = planned("init --github").unwrap();
        let _ = fs::remove_dir_all(&top);
        assert!(plan.new.iter().any(|(path, _)| path == ".github/workflows/dukovo.yml"));
    }

    #[test]
    fn an_app_gets_dukui_added_after_a_yes_and_comments_stay() {
        let folder = package(
            "app",
            &[("Cargo.toml", LOAN), ("src/main.rs", "fn main() { App::new(\"net.ada.loan\"); }\n")],
        );
        let plan = done(&folder, "init --kind app", true);
        let cargo = read_of(&folder, "Cargo.toml");
        let bundle = read_of(&folder, "bundle.toml");
        let _ = fs::remove_dir_all(&folder);
        let release = templates::RELEASE;
        assert_eq!(
            plan.changes[0].diff,
            [
                "  [dependencies]".to_string(),
                format!("+ dukui = \"{release}\""),
                "+ [dev-dependencies]".to_string(),
                format!("+ dukui = {{ version = \"{release}\", features = [\"testing\"] }}"),
            ]
        );
        assert!(cargo.starts_with("# The loan calculator."), "{cargo}");
        assert!(cargo.contains("version = \"0.2.0\" # kept"), "{cargo}");
        let cargo: DocumentMut = cargo.parse().unwrap();
        assert_eq!(cargo["dependencies"]["dukui"].as_str(), Some(release));
        assert_eq!(cargo["dependencies"]["serde"].as_str(), Some("1"));
        assert_eq!(cargo["dev-dependencies"]["dukui"]["features"][0].as_str(), Some("testing"));
        assert!(bundle.contains("id = \"net.ada.loan\""), "the code's own: {bundle}");
    }

    #[test]
    fn a_no_leaves_the_file_as_it_was_and_writes_the_new_ones() {
        let folder = package(
            "no",
            &[
                ("Cargo.toml", LOAN),
                ("src/main.rs", MAIN),
                ("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n"),
            ],
        );
        done(&folder, "init --kind app", false);
        let cargo = read_of(&folder, "Cargo.toml");
        let toolchain = read_of(&folder, "rust-toolchain.toml");
        let written = folder.join("bundle.toml").is_file();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(cargo, LOAN);
        assert_eq!(toolchain, "[toolchain]\nchannel = \"stable\"\n");
        assert!(written);
    }

    #[test]
    fn a_toolchain_that_is_there_is_shown_both_ways_and_changed_after_a_yes() {
        let old = "# Ours.\r\n[toolchain]\r\nchannel = \"stable\"\r\ncomponents = [\"clippy\"]\r\n";
        let folder = package(
            "toolchain",
            &[("Cargo.toml", LOAN), ("src/main.rs", MAIN), ("rust-toolchain.toml", old)],
        );
        let plan = done(&folder, "init --sdk 1.1", true);
        let new = read_of(&folder, "rust-toolchain.toml");
        let left: Vec<String> = listing(&folder);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(
            plan.changes[0].diff,
            ["  [toolchain]", "- channel = \"stable\"", "+ channel = \"dukovo-1.1\""]
        );
        assert_eq!(new, old.replace("\"stable\"", "\"dukovo-1.1\""));
        assert_eq!(left.len(), 5, "nothing beside them: {left:?}");
    }

    #[test]
    fn a_toolchain_given_by_path_loses_it_and_an_older_file_is_said() {
        let folder = package(
            "path",
            &[
                ("Cargo.toml", LOAN),
                ("src/main.rs", MAIN),
                ("rust-toolchain.toml", "[toolchain]\npath = \"/opt/rust\"\n"),
                ("rust-toolchain", "nightly\n"),
            ],
        );
        let plan = done(&folder, "init", true);
        let new = read_of(&folder, "rust-toolchain.toml");
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(new, "[toolchain]\nchannel = \"dukovo-1.0\"\n");
        assert!(plan.changes[0].diff.contains(&"- path = \"/opt/rust\"".to_string()));
        assert!(plan.warnings[0].contains("rust-toolchain is read before"), "{:?}", plan.warnings);
    }

    #[test]
    fn a_project_that_is_whole_is_left_alone() {
        let bundle = "id = \"org.example.loan\"\nname = \"Loan\"\nsdk = \"1.2\"\n";
        let cargo = "[package]\nname = \"loan\"\n[dependencies]\ndukui = { path = \"../d\" }\n\
                     [dev-dependencies]\ndukui = { path = \"../d\", features = [\"testing\"] }\n";
        let folder = package(
            "whole",
            &[
                ("Cargo.toml", cargo),
                ("bundle.toml", bundle),
                ("src/main.rs", MAIN),
                ("rust-toolchain.toml", "[toolchain]\nchannel = \"dukovo-1.2\"\n"),
            ],
        );
        let below = folder.join("src");
        let plan = plan(&below, &line("init"), &own()).unwrap();
        let refused = super::plan(&folder, &line("init --id org.example.other"), &own());
        let _ = fs::remove_dir_all(&folder);
        assert!(plan.new.is_empty() && plan.changes.is_empty(), "{plan:?}");
        assert_eq!(plan.kept, ["bundle.toml", "rust-toolchain.toml"]);
        assert_eq!(plan.sdk, "1.2");
        assert!(refused.unwrap_err().message.contains("--id would change"));
    }

    #[test]
    fn a_dependency_on_dukui_by_path_is_tested_by_the_same_path() {
        let cargo: DocumentMut =
            "[dependencies.dukui]\npath = \"../d\"\noptional = true\n".parse().unwrap();
        let change = dukui(&cargo, "").unwrap().unwrap();
        assert_eq!(
            change.diff,
            ["+ [dev-dependencies]", "+ dukui = { path = \"../d\", features = [\"testing\"] }"]
        );
    }

    #[test]
    fn what_cannot_be_made_a_project_is_refused_with_nothing_written() {
        let workspace = "[workspace]\nmembers = [\"a\"]\n";
        let library = "[package]\nname = \"lib\"\n";
        for (name, files, text, message) in [
            ("none", &[][..], "init", "no Cargo project here"),
            ("space", &[("Cargo.toml", workspace)][..], "init", "names no package"),
            (
                "quote",
                &[("Cargo.toml", "[package]\nname = 'a\"b'\n"), ("src/main.rs", MAIN)][..],
                "init",
                "a package's name has no",
            ),
            ("lib", &[("Cargo.toml", library), ("src/lib.rs", "")][..], "init", "has no program"),
            (
                "bad",
                &[("Cargo.toml", LOAN), ("src/main.rs", MAIN)][..],
                "init --kind files",
                "has no program, and this one has",
            ),
        ] {
            let folder = package(name, files);
            let before = listing(&folder);
            let why = plan(&folder, &line(text), &own()).unwrap_err();
            let after = listing(&folder);
            let _ = fs::remove_dir_all(&folder);
            assert!(why.message.contains(message), "{name}: {why}");
            assert_eq!(before, after);
        }
    }

    #[test]
    fn an_id_is_made_of_the_packages_name() {
        assert_eq!(id_from_package("My_App").unwrap(), "org.example.my-app");
        assert!(id_from_package("___").is_err());
    }

    #[test]
    fn a_file_saved_while_init_asked_stays_as_saved() {
        let cargo = format!("{LOAN}dukui = \"1\"\n");
        let folder = package("saved", &[("Cargo.toml", &cargo), ("src/main.rs", MAIN)]);
        let plan = plan(&folder, &line("init"), &own()).unwrap();
        assert!(!plan.changes.is_empty());
        let saved = format!("{cargo}# saved meanwhile\n");
        std::fs::write(folder.join("Cargo.toml"), &saved).unwrap();
        let why = apply(Say::new(Form::Quiet, true), &plan, &[CARGO]).unwrap_err();
        let now = read_of(&folder, "Cargo.toml");
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(why.message, "Cargo.toml changed meanwhile");
        assert_eq!(now, saved);
    }
}
