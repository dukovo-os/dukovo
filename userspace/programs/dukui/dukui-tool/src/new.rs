// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui new`: writes section 5's first app, the counter, as a project.
//!
//! The text of each file is in `template/`, with `{id}`, `{name}`,
//! `{title}` and the two `dukui` dependency lines where the app's name
//! goes. Inside a Dukovo tree the dependency is the tree's own `dukui`,
//! by a path, since the tree's crate is not on crates.io; elsewhere it is
//! the release the tool was built with.

use std::path::{Component, Path, PathBuf};

use crate::{language, run};

/// The publisher part of the ID every first app has, `org.example`.
const ID_PREFIX: &str = "org.example";

/// Where the tree's `dukui` crate is, below the tree's root.
const TREE_DUKUI: &str = "userspace/programs/dukui/dukui";

const GITIGNORE: &str = include_str!("../template/gitignore.in");
const CARGO_TOML: &str = include_str!("../template/Cargo.toml.in");
const BUNDLE_TOML: &str = include_str!("../template/bundle.toml.in");
const MAIN_RS: &str = include_str!("../template/main.rs.in");
const MAIN_FTL: &str = include_str!("../template/main.ftl.in");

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
    let dukui = match run::tree_root(here) {
        Some(tree) => Dependency::Path(relative(&folder, &tree.join(TREE_DUKUI))),
        None => Dependency::Release,
    };
    write(&folder, name, &dukui).map_err(Refusal::Other)?;
    Ok(folder)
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
fn files(name: &str, dukui: &Dependency) -> Vec<(&'static str, String)> {
    let id = format!("{ID_PREFIX}.{name}");
    let fill = |text: &str| {
        text.replace("{id}", &id)
            .replace("{title}", &title(name))
            .replace("{short_name}", &short_name(name))
            .replace("{dukui_testing}", &dukui.testing())
            .replace("{dukui}", &dukui.plain())
            .replace("{name}", name)
    };
    vec![
        (".gitignore", GITIGNORE.to_owned()),
        ("Cargo.toml", fill(CARGO_TOML)),
        ("bundle.toml", fill(BUNDLE_TOML)),
        ("src/main.rs", fill(MAIN_RS)),
        ("i18n/en-US/main.ftl", fill(MAIN_FTL)),
    ]
}

/// Writes the files and the empty `commands/` folder into `folder`, which
/// must not exist.
fn write(folder: &Path, name: &str, dukui: &Dependency) -> Result<(), String> {
    if folder.exists() {
        return Err(format!(
            "{} exists already; choose another name or remove it",
            folder.display()
        ));
    }
    let failed =
        |path: &Path, err: std::io::Error| format!("cannot write {}: {err}", path.display());
    for (path, text) in files(name, dukui) {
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
        assert_eq!(read("src/main.rs"), MAIN_RS.replace("{id}", "org.example.my-notes"));
        assert_eq!(read("i18n/en-US/main.ftl"), MAIN_FTL.replace("{title}", "My Notes"));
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

    /// The template is DukUI's own counter test with the names left open,
    /// so it builds and passes wherever that test does: a derive rule the
    /// template breaks fails that test, not a boot test of `dukui new`.
    #[test]
    fn the_main_file_is_the_design_s_counter_that_dukui_s_tests_build() {
        let counter = include_str!("../../dukui/tests/counter.rs");
        let code = &counter[counter.find("use dukui::prelude::*;").unwrap()..];
        assert_eq!(MAIN_RS, code.replace("\"org.example.counter\"", "\"{id}\""));
        let messages = include_str!("../../dukui/i18n/en-US/counter.ftl");
        let messages = &messages[messages.find("app-name = ").unwrap()..];
        assert_eq!(MAIN_FTL, messages.replace("app-name = Counter", "app-name = {title}"));
    }

    #[test]
    fn inside_a_tree_the_dependency_is_the_trees_own_dukui() {
        let tree = scratch("tree");
        std::fs::write(tree.join("ob"), "#!/bin/sh\n").unwrap();
        std::fs::create_dir_all(tree.join("work")).unwrap();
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
