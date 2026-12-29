// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui new`: writes section 5's first app, the counter, as a project.
//!
//! The text of each file has `{id}`, `{name}`, `{title}` and the two
//! `dukui` dependency lines where the app's name goes. `bundle.toml` is in
//! `template/`; the others are those `dukovo new` writes, read from
//! `sdk/dukovo/templates/`, so that there is one of each. Inside a Dukovo
//! tree the dependency is the tree's own `dukui`, by a path, since the
//! tree's crate is not on crates.io; elsewhere it is the release the tool
//! was built with.
//!
//! In a tree the app also gets what `cargo test` needs to build it as the
//! tree does: `[patch.crates-io]` lines for the crates the tree changes and
//! `dukui` reaches, and the tree's lock of its host builds, without which
//! Cargo takes the newest version of every crate.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use app_build::lock;

use crate::{language, run};

/// The publisher part of the ID every first app has, `org.example`.
const ID_PREFIX: &str = "org.example";

/// Where the tree's `dukui` crate is, below the tree's root.
const TREE_DUKUI: &str = "userspace/programs/dukui/dukui";

/// The workspace of the tree's programs, whose `[patch.crates-io]` names
/// the crates the tree builds with changes of its own.
const TREE_PROGRAMS: &str = "userspace/programs";

/// The lock of the tree's host builds, below the tree's root.
const TREE_LOCK: &str = "userspace/programs/host/Cargo.lock";

const GITIGNORE: &str = include_str!("../../../sdk/dukovo/templates/common/gitignore.in");
const CARGO_TOML: &str = include_str!("../../../sdk/dukovo/templates/app/Cargo.toml.in");
const BUNDLE_TOML: &str = include_str!("../template/bundle.toml.in");
const MAIN_RS: &str = include_str!("../../../sdk/dukovo/templates/app/src/main.rs");
const MAIN_FTL: &str = include_str!("../../../sdk/dukovo/templates/app/i18n/en-US/main.ftl");

/// Why `dukui new` wrote nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The language has no template yet, or is not one of the nine.
    Language(String),
    /// The name or the folder is wrong, or a file could not be written.
    Other(String),
}

/// Writes the project `name` below `here`, for `language`, and gives its
/// folder.
pub fn command(here: &Path, name: &str, language: &str) -> Result<PathBuf, Refusal> {
    match language::arrival(language) {
        Ok(None) => {}
        Ok(Some(message)) | Err(message) => return Err(Refusal::Language(message)),
    }
    check_name(name).map_err(Refusal::Other)?;
    let folder = here.join(name);
    refuse_existing(&folder).map_err(Refusal::Other)?;
    let source = match run::tree_root(here) {
        Some(tree) => Source::of_tree(&tree, &folder).map_err(Refusal::Other)?,
        None => Source { dukui: Dependency::Release, patches: String::new(), lock: None },
    };
    write(&folder, name, &source).map_err(Refusal::Other)?;
    Ok(folder)
}

/// What the app's crates come from.
#[derive(Debug)]
struct Source {
    dukui: Dependency,
    /// The end of `Cargo.toml`: the patched crates, if any.
    patches: String,
    /// The text of the app's `Cargo.lock`, if it starts with one.
    lock: Option<String>,
}

impl Source {
    /// The crates of the tree at `tree`, for an app in `folder`. Makes the
    /// tree's patched crates with `ob crates` if one is missing.
    fn of_tree(tree: &Path, folder: &Path) -> Result<Source, String> {
        let read = |path: PathBuf| {
            std::fs::read_to_string(&path)
                .map_err(|err| format!("cannot read {}: {err}", path.display()))
        };
        let lock = read(tree.join(TREE_LOCK))?;
        let manifest = tree.join(TREE_PROGRAMS).join("Cargo.toml");
        let patched = patched(&read(manifest)?, &lock)?;
        let dirs: Vec<PathBuf> =
            patched.iter().map(|(_, path)| tree.join(TREE_PROGRAMS).join(path)).collect();
        make_patched(tree, &dirs)?;
        let mut patches = String::new();
        if !patched.is_empty() {
            patches.push_str(
                "\n# The crates the tree builds with changes of its own that dukui needs.\n\
                 # `./ob crates`, run in the tree, makes them.\n[patch.crates-io]\n",
            );
        }
        for ((name, _), dir) in patched.iter().zip(&dirs) {
            patches.push_str(&format!("{name} = {{ path = \"{}\" }}\n", relative(folder, dir)));
        }
        let dukui = Dependency::Path(relative(folder, &tree.join(TREE_DUKUI)));
        Ok(Source { dukui, patches, lock: Some(lock) })
    }
}

/// The name and path of each crate that `manifest`, the programs'
/// `Cargo.toml`, patches and that `dukui` reaches in `lock`.
fn patched(manifest: &str, lock: &str) -> Result<Vec<(String, String)>, String> {
    let reached = lock::reached(lock, "dukui").map_err(|why| format!("{TREE_LOCK}: {why}"))?;
    let table: toml::Table = manifest
        .parse()
        .map_err(|why| format!("{TREE_PROGRAMS}/Cargo.toml is not valid: {why}"))?;
    let patches =
        table.get("patch").and_then(|patch| patch.get("crates-io")).and_then(toml::Value::as_table);
    let mut found = Vec::new();
    for (name, patch) in patches.into_iter().flatten() {
        if let Some(path) = patch.get("path").and_then(toml::Value::as_str)
            && reached.iter().any(|package| package.name == *name)
        {
            found.push((name.clone(), path.to_owned()));
        }
    }
    Ok(found)
}

/// Has the tree's `ob` make the patched crates, if one of `dirs` is not
/// there.
fn make_patched(tree: &Path, dirs: &[PathBuf]) -> Result<(), String> {
    let missing = || dirs.iter().find(|dir| !dir.join("Cargo.toml").is_file());
    if missing().is_none() {
        return Ok(());
    }
    println!("Making the tree's patched crates with `./ob crates`, which the app builds with.");
    // `ob` is a shell script, which `sh` runs whether or not the checkout
    // kept its mode.
    let ran = Command::new("sh").arg(tree.join("ob")).arg("crates").current_dir(tree).status();
    let why = match ran {
        Ok(status) if status.success() => match missing() {
            None => return Ok(()),
            Some(dir) => format!("{} is still missing", dir.display()),
        },
        Ok(status) => format!("it failed ({status})"),
        Err(err) => err.to_string(),
    };
    Err(format!(
        "`./ob crates` did not make the tree's patched crates: {why}. Run it in {}, then \
         `dukui new` again",
        tree.display()
    ))
}

/// Where the app's `dukui` comes from.
#[derive(Debug, PartialEq, Eq)]
enum Dependency {
    /// The release the tool belongs to.
    Release,
    /// A folder, as Cargo writes it: relative to the app's own.
    Path(String),
}

impl Dependency {
    /// The value of `dukui = ..` in `[dependencies]`.
    fn plain(&self) -> String {
        match self {
            Dependency::Release => format!("\"{}\"", env!("CARGO_PKG_VERSION")),
            Dependency::Path(path) => format!("{{ path = \"{path}\" }}"),
        }
    }

    /// The value of `dukui = ..` in `[dev-dependencies]`, with the testing
    /// feature the app's test needs.
    fn testing(&self) -> String {
        match self {
            Dependency::Release => {
                format!(
                    "{{ version = \"{}\", features = [\"testing\"] }}",
                    env!("CARGO_PKG_VERSION")
                )
            }
            Dependency::Path(path) => format!("{{ path = \"{path}\", features = [\"testing\"] }}"),
        }
    }
}

/// Whether `name` is the last part of an app ID and a Cargo package name:
/// lowercase letters, digits and single hyphens, starting with a letter.
fn check_name(name: &str) -> Result<(), String> {
    let wrong = |why: &str| {
        Err(format!(
            "`{name}` cannot name an app: {why}. Use lowercase letters, digits and single hyphens, \
             starting with a letter, such as `counter` or `my-notes`"
        ))
    };
    let Some(first) = name.chars().next() else {
        return wrong("it is empty");
    };
    if name.len() > 64 {
        return wrong("it is longer than 64 characters");
    }
    if !first.is_ascii_lowercase() {
        return wrong("it does not start with a lowercase letter");
    }
    if let Some(bad) =
        name.chars().find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-'))
    {
        return wrong(&format!("it has `{bad}`"));
    }
    if name.ends_with('-') || name.contains("--") {
        return wrong("it has a hyphen at its end or two in a row");
    }
    if name == "dukui" {
        return wrong("the app's package would be named as the crate it depends on");
    }
    Ok(())
}

/// The name as a window's title has it: each hyphenated word capitalized,
/// as `my-notes` is `My Notes`.
fn title(name: &str) -> String {
    let words: Vec<String> = name
        .split('-')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + letters.as_str()
            })
        })
        .collect();
    words.join(" ")
}

/// The `short_name` line of `bundle.toml`: an app's short name is letters
/// and digits alone, so a name with a hyphen is written without it, and
/// any other is the ID's last part, which needs no line.
fn short_name(name: &str) -> String {
    if name.contains('-') {
        format!("short_name = \"{}\"\n", name.replace('-', ""))
    } else {
        String::new()
    }
}

/// The project's files and their text, by path in the project, in the
/// order the design lists them.
fn files(name: &str, source: &Source) -> Vec<(&'static str, String)> {
    let Source { dukui, patches, lock } = source;
    let id = format!("{ID_PREFIX}.{name}");
    let fill = |text: &str| {
        text.replace("{id}", &id)
            .replace("{title}", &title(name))
            .replace("{short_name}", &short_name(name))
            .replace("{dukui_testing}", &dukui.testing())
            .replace("{dukui}", &dukui.plain())
            .replace("{patches}\n", patches)
            .replace("{name}", name)
    };
    let mut files = vec![
        (".gitignore", GITIGNORE.to_owned()),
        ("Cargo.toml", fill(CARGO_TOML)),
        ("bundle.toml", fill(BUNDLE_TOML)),
        ("src/main.rs", MAIN_RS.replace("org.example.counter", &id)),
        (
            "i18n/en-US/main.ftl",
            MAIN_FTL.replace("app-name = Counter", &format!("app-name = {}", title(name))),
        ),
    ];
    if let Some(lock) = lock {
        files.push(("Cargo.lock", lock.clone()));
    }
    files
}

/// An app is written into a folder of its own, never over one.
fn refuse_existing(folder: &Path) -> Result<(), String> {
    if folder.exists() {
        return Err(format!(
            "{} exists already; choose another name or remove it",
            folder.display()
        ));
    }
    Ok(())
}

/// Writes the files and the empty `commands/` folder into `folder`, which
/// does not exist.
fn write(folder: &Path, name: &str, source: &Source) -> Result<(), String> {
    let failed =
        |path: &Path, err: std::io::Error| format!("cannot write {}: {err}", path.display());
    for (path, text) in files(name, source) {
        let file = folder.join(path);
        let parent = file.parent().unwrap_or(folder);
        std::fs::create_dir_all(parent).map_err(|err| failed(parent, err))?;
        std::fs::write(&file, text).map_err(|err| failed(&file, err))?;
    }
    let commands = folder.join("commands");
    std::fs::create_dir_all(&commands).map_err(|err| failed(&commands, err))
}

/// `to` as a path written from the folder `from`, with `/` between its
/// parts. Both are absolute.
fn relative(from: &Path, to: &Path) -> String {
    let (from, to): (Vec<Component>, Vec<Component>) =
        (from.components().collect(), to.components().collect());
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); from.len() - shared];
    parts.extend(to[shared..].iter().map(|part| part.as_os_str().to_string_lossy().into_owned()));
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dukui-tool-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn listing(folder: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut pending = vec![folder.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let shown = path.strip_prefix(folder).unwrap().display().to_string();
                if path.is_dir() {
                    found.push(format!("{shown}/"));
                    pending.push(path);
                } else {
                    found.push(shown);
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn new_writes_the_five_things_of_the_design_and_what_git_leaves_out() {
        let here = scratch("five");
        let folder = command(&here, "counter", "rust").unwrap();
        assert_eq!(folder, here.join("counter"));
        assert_eq!(
            listing(&folder),
            [
                ".gitignore",
                "Cargo.toml",
                "bundle.toml",
                "commands/",
                "i18n/",
                "i18n/en-US/",
                "i18n/en-US/main.ftl",
                "src/",
                "src/main.rs"
            ]
        );
        assert!(std::fs::read_dir(folder.join("commands")).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn the_files_are_the_template_with_the_names_filled_in() {
        let here = scratch("template");
        let folder = command(&here, "my-notes", "rust").unwrap();
        let read = |path: &str| std::fs::read_to_string(folder.join(path)).unwrap();
        assert_eq!(
            read("src/main.rs"),
            MAIN_RS.replace("org.example.counter", "org.example.my-notes")
        );
        let words = MAIN_FTL.replace("app-name = Counter", "app-name = My Notes");
        assert_eq!(read("i18n/en-US/main.ftl"), words);
        let bundle: toml::Table = read("bundle.toml").parse().unwrap();
        assert_eq!(bundle["id"].as_str(), Some("org.example.my-notes"));
        assert_eq!(bundle["name"].as_str(), Some("My Notes"));
        assert_eq!(bundle["short_name"].as_str(), Some("mynotes"));
        assert_eq!(read(".gitignore"), GITIGNORE);
        let cargo: toml::Table = read("Cargo.toml").parse().unwrap();
        assert_eq!(cargo["package"]["name"].as_str(), Some("my-notes"));
        assert_eq!(cargo["package"]["edition"].as_str(), Some("2024"));
        let release = env!("CARGO_PKG_VERSION");
        assert_eq!(cargo["dependencies"]["dukui"].as_str(), Some(release));
        assert_eq!(cargo["dev-dependencies"]["dukui"]["features"][0].as_str(), Some("testing"));
        for path in ["Cargo.toml", "bundle.toml", "src/main.rs", "i18n/en-US/main.ftl"] {
            let text = read(path);
            for placeholder in ["{id}", "{name}", "{title}", "{short_name}", "{dukui"] {
                assert!(!text.contains(placeholder), "{path} keeps {placeholder}");
            }
        }
        let _ = std::fs::remove_dir_all(&here);
    }

    /// `code` without what a formatter decides: the template is written as
    /// `cargo fmt` writes a developer's code, and this tree has a style of
    /// its own.
    fn unformatted(code: &str) -> String {
        let code: String = code.split_whitespace().collect();
        code.replace(",]", "]").replace(",)", ")").replace(",}", "}")
    }

    /// The template is DukUI's own counter test, so it builds and passes
    /// wherever that test does: a derive rule the template breaks fails that
    /// test, not a boot test of `dukui new`.
    #[test]
    fn the_main_file_is_the_design_s_counter_that_dukui_s_tests_build() {
        // What is before the first `use` is each file's own.
        let code_of =
            |file: &str| unformatted(&file[file.find("use dukui::prelude::*;").unwrap()..]);
        assert_eq!(code_of(MAIN_RS), code_of(include_str!("../../dukui/tests/counter.rs")));
        let messages = include_str!("../../dukui/i18n/en-US/counter.ftl");
        let messages = &messages[messages.find("app-name = ").unwrap()..];
        assert_eq!(MAIN_FTL, messages);
    }

    const PROGRAMS_TOML: &str = "[patch.crates-io]\n\
        paint = { path = \"patched/paint-0.5.0\" }\n\
        server = { path = \"patched/server-0.7.0\" }\n";

    const HOST_LOCK: &str = "[[package]]\nname = \"dukui\"\nversion = \"1.0.0\"\n\
        dependencies = [\"paint\"]\n\n\
        [[package]]\nname = \"paint\"\nversion = \"0.5.0\"\n\n\
        [[package]]\nname = \"server\"\nversion = \"0.7.0\"\n";

    /// A tree whose `ob` is the script `ob`, with a programs' workspace that
    /// patches a crate `dukui` reaches and one it does not.
    fn tree(name: &str, ob: &str) -> PathBuf {
        let tree = scratch(name);
        std::fs::create_dir_all(tree.join("userspace/programs/host")).unwrap();
        std::fs::create_dir_all(tree.join("work")).unwrap();
        std::fs::write(tree.join("ob"), ob).unwrap();
        std::fs::write(tree.join("userspace/programs/Cargo.toml"), PROGRAMS_TOML).unwrap();
        std::fs::write(tree.join(TREE_LOCK), HOST_LOCK).unwrap();
        tree
    }

    /// An `ob` whose `crates` makes the folder of the patched crate.
    const MAKES_CRATES: &str = "#!/bin/sh\n[ \"$1\" = crates ] || exit 1\n\
        mkdir -p userspace/programs/patched/paint-0.5.0\n\
        : >userspace/programs/patched/paint-0.5.0/Cargo.toml\necho made >>ran\n";

    #[test]
    fn inside_a_tree_the_app_names_the_patched_crates_dukui_reaches_and_takes_the_lock() {
        let tree = tree("patched", MAKES_CRATES);
        let folder = command(&tree.join("work"), "counter", "rust").unwrap();
        let cargo: toml::Table =
            std::fs::read_to_string(folder.join("Cargo.toml")).unwrap().parse().unwrap();
        let patches = cargo["patch"]["crates-io"].as_table().unwrap();
        assert_eq!(patches.keys().collect::<Vec<_>>(), ["paint"]);
        assert_eq!(
            patches["paint"]["path"].as_str(),
            Some("../../userspace/programs/patched/paint-0.5.0")
        );
        assert_eq!(std::fs::read_to_string(folder.join("Cargo.lock")).unwrap(), HOST_LOCK);
        command(&tree.join("work"), "second", "rust").unwrap();
        assert_eq!(std::fs::read_to_string(tree.join("ran")).unwrap(), "made\n", "run once");
        let _ = std::fs::remove_dir_all(&tree);
    }

    #[test]
    fn patched_crates_that_cannot_be_made_say_what_to_run_and_write_nothing() {
        for ob in ["#!/bin/sh\nexit 3\n", "#!/bin/sh\nexit 0\n"] {
            let tree = tree("unmade", ob);
            let Err(Refusal::Other(said)) = command(&tree.join("work"), "counter", "rust") else {
                panic!("an app that cannot build was written");
            };
            assert!(said.contains("./ob crates") && said.contains("dukui new"), "{said}");
            assert!(std::fs::read_dir(tree.join("work")).unwrap().next().is_none());
            let _ = std::fs::remove_dir_all(&tree);
        }
    }

    #[test]
    fn outside_a_tree_there_is_no_patch_and_no_lock() {
        let source = Source { dukui: Dependency::Release, patches: String::new(), lock: None };
        let files = files("counter", &source);
        assert!(files.iter().all(|(path, _)| *path != "Cargo.lock"));
        let cargo = &files.iter().find(|(path, _)| *path == "Cargo.toml").unwrap().1;
        assert!(cargo.ends_with("[workspace]\n"), "{cargo}");
    }

    #[test]
    fn the_trees_own_files_name_the_renderers_patched_crates() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
        let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        let found = patched(&read("userspace/programs/Cargo.toml"), &read(TREE_LOCK)).unwrap();
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert!(names.contains(&"vello_cpu") && names.contains(&"vello_common"), "{names:?}");
        assert!(!names.contains(&"smithay"), "{names:?}");
    }

    #[test]
    fn inside_a_tree_the_dependency_is_the_trees_own_dukui() {
        let tree = tree("tree", MAKES_CRATES);
        let folder = command(&tree.join("work"), "counter", "rust").unwrap();
        let cargo: toml::Table =
            std::fs::read_to_string(folder.join("Cargo.toml")).unwrap().parse().unwrap();
        assert_eq!(
            cargo["dependencies"]["dukui"]["path"].as_str(),
            Some("../../userspace/programs/dukui/dukui")
        );
        assert_eq!(
            cargo["dev-dependencies"]["dukui"]["path"].as_str(),
            Some("../../userspace/programs/dukui/dukui")
        );
        let _ = std::fs::remove_dir_all(&tree);
    }

    #[test]
    fn the_app_is_a_workspace_of_its_own_inside_one_that_does_not_list_it() {
        let here = scratch("workspace");
        std::fs::write(here.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
        let folder = command(&here, "counter", "rust").unwrap();
        let cargo: toml::Table =
            std::fs::read_to_string(folder.join("Cargo.toml")).unwrap().parse().unwrap();
        assert_eq!(cargo["workspace"].as_table(), Some(&toml::Table::new()));
        // Cargo reads which workspace a package is in without resolving
        // its dependencies, so the release named need not be at hand.
        let located =
            std::process::Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
                .args(["locate-project", "--workspace", "--message-format", "plain", "--offline"])
                .current_dir(&folder)
                .output()
                .unwrap();
        assert!(located.status.success(), "{}", String::from_utf8_lossy(&located.stderr));
        let root = folder.canonicalize().unwrap().join("Cargo.toml");
        assert_eq!(String::from_utf8_lossy(&located.stdout).trim(), root.display().to_string());
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn a_folder_that_exists_is_left_alone() {
        let here = scratch("exists");
        std::fs::create_dir_all(here.join("counter")).unwrap();
        std::fs::write(here.join("counter/mine.txt"), "mine").unwrap();
        let Err(Refusal::Other(said)) = command(&here, "counter", "rust") else {
            panic!("a folder that exists was written into");
        };
        assert!(said.contains("exists already"), "{said}");
        assert_eq!(listing(&here.join("counter")), ["mine.txt"]);
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn a_name_that_is_no_part_of_an_id_writes_nothing() {
        let here = scratch("names");
        for name in ["", "Counter", "1st", "-a", "a-", "a--b", "a_b", "a.b", "a b", "dukui", "ä"] {
            assert!(matches!(command(&here, name, "rust"), Err(Refusal::Other(_))), "{name}");
        }
        assert!(matches!(command(&here, &"a".repeat(65), "rust"), Err(Refusal::Other(_))));
        assert!(std::fs::read_dir(&here).unwrap().next().is_none());
        for name in ["counter", "a", "my-notes", "app2", &"a".repeat(64)] {
            assert_eq!(check_name(name), Ok(()), "{name}");
        }
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn another_language_names_its_phase_and_writes_nothing() {
        let here = scratch("language");
        let Err(Refusal::Language(said)) = command(&here, "counter", "python") else {
            panic!("python has no template yet");
        };
        assert!(said.contains("Phase 24"), "{said}");
        assert!(matches!(command(&here, "counter", "cobol"), Err(Refusal::Language(_))));
        assert!(std::fs::read_dir(&here).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn a_short_name_is_written_only_where_the_id_has_none() {
        assert_eq!(short_name("counter"), "");
        assert_eq!(short_name("my-notes-2"), "short_name = \"mynotes2\"\n");
    }

    #[test]
    fn a_title_capitalizes_each_word_of_the_name() {
        assert_eq!(title("counter"), "Counter");
        assert_eq!(title("my-notes-2"), "My Notes 2");
    }

    #[test]
    fn a_relative_path_climbs_out_of_the_folders_it_does_not_share() {
        assert_eq!(relative(Path::new("/t/a/b"), Path::new("/t/x/y")), "../../x/y");
        assert_eq!(relative(Path::new("/t"), Path::new("/t/x")), "x");
    }
}
