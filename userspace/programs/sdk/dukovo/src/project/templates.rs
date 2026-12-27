// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text of every file a new project has.
//!
//! The text of a template is in `templates/`, with `{id}`, `{title}` and the
//! like where the project's own words go, but for the app's code, which is
//! the app `org.example.counter`, Counter, and is built as it stands for the
//! developer site. That of a sample is in `userspace/programs/sdk/samples/`,
//! a project that builds by itself. Both are built into the command, so it
//! needs nothing from the disk to write them. `dukui new`, the tree's own
//! tool, reads the app's templates from here too.
//!
//! The list of the samples' files is written by hand; a test holds it to
//! what the folders hold.

use app_build::{Context, Error, Result, toolchain};
use toml_edit::{DocumentMut, value};

use super::{Kind, short_name, title};
use crate::cli::nearest;

/// The release this command belongs to, whose DukUI a new app depends on.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

const APP_CARGO: &str = include_str!("../../templates/app/Cargo.toml.in");
const APP_MAIN: &str = include_str!("../../templates/app/src/main.rs");
const APP_WORDS: &str = include_str!("../../templates/app/i18n/en-US/main.ftl");
const APP_COMMANDS: &str = include_str!("../../templates/app/commands/counter.toml");
const COMMAND_CARGO: &str = include_str!("../../templates/command/Cargo.toml.in");
const COMMAND_MAIN: &str = include_str!("../../templates/command/main.rs.in");
const WALLPAPER: &str = include_str!("../../templates/files/wallpaper.svg");
const BUNDLE: &str = include_str!("../../templates/common/bundle.toml.in");
const README: &str = include_str!("../../templates/common/README.md.in");
const GITIGNORE: &str = include_str!("../../templates/common/gitignore.in");
const WORKFLOW: &str = include_str!("../../templates/github/dukovo.yml.in");
const DEPENDABOT: &str = include_str!("../../templates/github/dependabot.yml.in");

/// The samples that a service, a tool and a game begin as.
const SERVICE: &str = "hello-http";
const TOOL: &str = "greenhouse";
const GAME: &str = "comet";

/// What a project is written with.
#[derive(Clone, Debug)]
pub struct Words {
    /// The folder's and the package's name.
    pub name: String,
    /// The bundle's ID.
    pub id: String,
    /// The SDK's number.
    pub sdk: String,
}

/// A sample: a project that runs, which `--from` copies.
#[derive(Debug)]
pub struct Sample {
    /// Its name, which `--from` takes.
    pub name: &'static str,
    /// Its files, by their paths in it with `/` between the parts.
    pub files: &'static [(&'static str, &'static str)],
    /// Its files that are no text, such as the pictures its tests compare
    /// with, which are copied as they are.
    pub pictures: &'static [(&'static str, &'static [u8])],
}

/// A sample whose files are those named, below its folder: the text, and
/// after `pictures` those that are not.
macro_rules! sample {
    ($name:literal, [$($file:literal),+ $(,)?] $(, pictures [$($picture:literal),+])?) => {
        Sample {
            name: $name,
            files: &[$((
                $file,
                include_str!(concat!("../../../samples/", $name, "/", $file)),
            )),+],
            pictures: &[$($((
                $picture,
                include_bytes!(concat!("../../../samples/", $name, "/", $picture)).as_slice(),
            )),+)?],
        }
    };
}

/// Every sample.
pub const SAMPLES: &[Sample] = &[
    sample!(
        "clock",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/clock.toml",
            "i18n/en-US/main.ftl",
            "src/face.rs",
            "src/main.rs",
            "src/previews.rs",
            "src/tests.rs",
        ]
    ),
    sample!(
        "comet",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/kept.toml",
            "commands/play.toml",
            "i18n/en-US/main.ftl",
            "icon.svg",
            "src/look.rs",
            "src/main.rs",
            "src/previews.rs",
            "src/rules.rs",
            "src/tests.rs",
            "src/world.rs",
            "stages.toml",
        ],
        pictures["tests/golden/sky-in-high-contrast.png", "tests/golden/sky.png"]
    ),
    sample!(
        "counter",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/counter.toml",
            "i18n/en-US/main.ftl",
            "src/main.rs",
        ]
    ),
    sample!(
        "greenhouse",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/greenhouse.toml",
            "commands/house.toml",
            "commands/prefs.toml",
            "help/en-US.md",
            "i18n/en-US/main.ftl",
            "previews/beds.csv",
            "previews/days.csv",
            "src/house.rs",
            "src/main.rs",
            "src/prefs.rs",
            "src/previews.rs",
            "src/tests.rs",
        ]
    ),
    sample!("hello-http", [".gitignore", "Cargo.toml", "README.md", "bundle.toml", "src/main.rs"]),
    sample!(
        "markdown",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/markdown.toml",
            "i18n/en-US/main.ftl",
            "src/main.rs",
            "src/page.rs",
            "src/previews.rs",
            "src/tests.rs",
        ]
    ),
    sample!(
        "notes",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/notes.toml",
            "i18n/en-US/main.ftl",
            "src/main.rs",
            "src/previews.rs",
            "src/store.rs",
            "src/tests.rs",
        ]
    ),
    sample!(
        "pictures",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/pictures.toml",
            "i18n/en-US/main.ftl",
            "src/main.rs",
            "src/previews.rs",
            "src/tests.rs",
        ]
    ),
    sample!(
        "preferences",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/prefs-window.toml",
            "commands/prefs.toml",
            "commands/water.toml",
            "i18n/en-US/main.ftl",
            "src/main.rs",
            "src/prefs.rs",
            "src/previews.rs",
            "src/tests.rs",
        ]
    ),
    sample!(
        "tasks",
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "bundle.toml",
            "commands/task.toml",
            "commands/tasks-window.toml",
            "i18n/en-US/main.ftl",
            "src/main.rs",
            "src/model.rs",
            "src/previews.rs",
            "src/tests.rs",
        ]
    ),
    sample!("wordcount", [".gitignore", "Cargo.toml", "README.md", "bundle.toml", "src/main.rs"]),
];

/// The sample `name`.
pub fn sample(name: &str) -> Result<&'static Sample> {
    SAMPLES.iter().find(|sample| sample.name == name).ok_or_else(|| {
        let names = || SAMPLES.iter().map(|sample| sample.name);
        let near = nearest(name, names()).map(|near| format!("Is it `{near}`? "));
        Error::new(format!("there is no sample `{}`", name.escape_debug())).hint(format!(
            "{}The samples are {}.",
            near.unwrap_or_default(),
            names().collect::<Vec<_>>().join(", ")
        ))
    })
}

impl Sample {
    /// What it is, in the first sentence of its `README.md`.
    pub fn what(&self) -> String {
        let readme = self.files.iter().find(|(path, _)| *path == "README.md");
        let told = readme
            .map_or("", |(_, text)| text)
            .lines()
            .skip_while(|line| line.is_empty() || line.starts_with('#'));
        let told: Vec<&str> = told.take_while(|line| !line.is_empty()).collect();
        let told = told.join(" ").replace('`', "");
        told.split_once(". ").map_or(told.clone(), |(first, _)| format!("{first}."))
    }

    /// What kind of project it is, as its `bundle.toml` says.
    pub fn kind(&self) -> Result<Kind> {
        let bundle = self.files.iter().find(|(path, _)| *path == "bundle.toml");
        let bundle = parse(self.name, bundle.map_or("", |(_, text)| text))?;
        bundle.get("kind").and_then(|kind| kind.as_str()).map_or(Ok(Kind::App), Kind::named)
    }

    /// Its files as the project `words` has them.
    pub fn files_as(&self, words: &Words) -> Result<Vec<(String, String)>> {
        let title = title(&words.name);
        let own_id = format!("\"org.example.{}\"", self.name);
        let mut files = Vec::new();
        for &(path, text) in self.files {
            let text = match path {
                "Cargo.toml" => {
                    let mut cargo = parse(path, text)?;
                    cargo["package"]["name"] = value(&words.name);
                    take_this_dukui(&mut cargo);
                    cargo.to_string()
                }
                "bundle.toml" => {
                    let mut bundle = parse(path, text)?;
                    bundle["id"] = value(&words.id);
                    bundle["name"] = value(&title);
                    bundle["sdk"] = value(&words.sdk);
                    if self.kind()? == Kind::App
                        && let Some(short) = short_name(&words.id)
                    {
                        bundle["short_name"] = value(short);
                    }
                    bundle.to_string()
                }
                "src/main.rs" => text.replace(&own_id, &format!("\"{}\"", words.id)),
                "i18n/en-US/main.ftl" => with_line(text, "app-name = ", &title),
                "README.md" => with_line(text, "# ", &title),
                _ => text.to_string(),
            };
            files.push((path.to_string(), text));
        }
        Ok(files)
    }
}

/// Has a sample's `cargo` depend on the DukUI of this release, whatever the
/// sample says.
fn take_this_dukui(cargo: &mut DocumentMut) {
    for table in ["dependencies", "dev-dependencies"] {
        let Some(dukui) = cargo.get_mut(table).and_then(|all| all.get_mut("dukui")) else {
            continue;
        };
        match dukui.get_mut("version") {
            Some(version) => *version = value(RELEASE),
            None => *dukui = value(RELEASE),
        }
    }
}

/// The line that runs a project of `kind`, or one begun with the sample
/// `from`: a command that is given nothing has nothing to show.
pub fn run_line(kind: Kind, from: Option<&Sample>) -> &'static str {
    match (kind, from) {
        (Kind::Command, None) => "dukovo run -- Ada",
        (Kind::Command, Some(_)) => "dukovo run --open README.md",
        _ => "dukovo run",
    }
}

/// `text` with what follows `start` on the line that begins with it
/// replaced by `rest`.
fn with_line(text: &str, start: &str, rest: &str) -> String {
    let replace = |line: &str| match line.strip_prefix(start) {
        Some(_) => format!("{start}{rest}\n"),
        None => format!("{line}\n"),
    };
    text.lines().map(replace).collect()
}

fn parse(file: &str, text: &str) -> Result<DocumentMut> {
    text.parse().context(|| format!("reading the {file} this command holds"))
}

/// `text` with each `{key}` of `words` replaced.
fn fill(text: &str, words: &[(&str, &str)]) -> String {
    words
        .iter()
        .fold(text.to_string(), |text, (key, word)| text.replace(&format!("{{{key}}}"), word))
}

/// The files of a new project of `kind`.
pub fn files(kind: Kind, words: &Words) -> Result<Vec<(String, String)>> {
    let mut files = match kind {
        Kind::App => app(words),
        Kind::Command => command(words),
        Kind::Tool => sample(TOOL)?.files_as(words)?,
        Kind::Game => sample(GAME)?.files_as(words)?,
        Kind::Service => sample(SERVICE)?.files_as(words)?,
        Kind::Files => files_only(words),
    };
    if kind.has_program() {
        files.push(("rust-toolchain.toml".to_string(), toolchain_file(&words.sdk)));
    }
    Ok(files)
}

/// The files of a new project that are no text: those of the sample it
/// begins as.
pub fn pictures(
    kind: Kind,
    from: Option<&'static Sample>,
) -> Result<&'static [(&'static str, &'static [u8])]> {
    Ok(match from {
        Some(sample) => sample.pictures,
        None if kind == Kind::Game => sample(GAME)?.pictures,
        None => &[],
    })
}

/// The `rust-toolchain.toml` that has Cargo and an editor use the toolchain
/// of the SDK `sdk`.
pub fn toolchain_file(sdk: &str) -> String {
    format!(
        "# The toolchain of Dukovo's SDK {sdk}, which `dukovo` makes.\n\
         [toolchain]\nchannel = \"{}\"\n",
        toolchain::name(sdk)
    )
}

/// The dependency on DukUI that an app's tests need.
pub fn testing_dependency() -> String {
    format!("{{ version = \"{RELEASE}\", features = [\"testing\"] }}")
}

fn app(words: &Words) -> Vec<(String, String)> {
    let title = title(&words.name);
    let testing = testing_dependency();
    let release = format!("\"{RELEASE}\"");
    let cargo = fill(
        &APP_CARGO.replace("{patches}\n", ""),
        &[("name", &words.name), ("dukui_testing", &testing), ("dukui", &release)],
    );
    [
        (".gitignore", GITIGNORE.to_string()),
        ("Cargo.toml", cargo),
        ("README.md", readme(&title, "An app with a window: a counter.", PROGRAM_COMMANDS)),
        ("bundle.toml", bundle(Kind::App, words)),
        ("commands/counter.toml", APP_COMMANDS.to_string()),
        (
            "i18n/en-US/main.ftl",
            APP_WORDS.replace("app-name = Counter", &format!("app-name = {title}")),
        ),
        ("src/main.rs", APP_MAIN.replace("org.example.counter", &words.id)),
    ]
    .map(|(path, text)| (path.to_string(), text))
    .into()
}

/// What a person types in a project with a program.
const PROGRAM_COMMANDS: &str = "dukovo run\ndukovo test";

fn command(words: &Words) -> Vec<(String, String)> {
    let title = title(&words.name);
    let about = "A command for the terminal. It greets whom it is given.";
    [
        (".gitignore", GITIGNORE.to_string()),
        ("Cargo.toml", fill(COMMAND_CARGO, &[("name", &words.name)])),
        ("README.md", readme(&title, about, "dukovo run -- Ada\ndukovo test")),
        ("bundle.toml", bundle(Kind::Command, words)),
        ("src/main.rs", COMMAND_MAIN.to_string()),
    ]
    .map(|(path, text)| (path.to_string(), text))
    .into()
}

fn files_only(words: &Words) -> Vec<(String, String)> {
    let title = title(&words.name);
    let about = "Files for others to use, such as fonts and wallpapers: those in `files/`.";
    [
        ("README.md", readme(&title, about, "dukovo pack")),
        ("bundle.toml", bundle(Kind::Files, words)),
        ("files/wallpaper.svg", WALLPAPER.to_string()),
    ]
    .map(|(path, text)| (path.to_string(), text))
    .into()
}

fn readme(title: &str, about: &str, commands: &str) -> String {
    fill(README, &[("title", title), ("about", about), ("commands", commands)])
}

/// The `bundle.toml` of a project of `kind`.
pub fn bundle(kind: Kind, words: &Words) -> String {
    let (thing, icon, extra) = match kind {
        // A new tool or game has its sample's file: this is what an app says.
        Kind::App | Kind::Tool | Kind::Game => (
            "app",
            "accessories-calculator",
            "\n# What the app asks of the person, each with the reason they read.\n\
             [permissions]\n\
             # \"network.outbound\" = \"Syncs your notes with your own server.\"\n\n\
             # The words people find the app by besides its name, and whether it also works in a\n\
             # terminal, where there is no desktop (bundle.toml(5)).\n\
             # [app]\n\
             # keywords = [\"sums\", \"add up\"]\n\
             # terminal = true",
        ),
        Kind::Command => (
            "command",
            "utilities-terminal",
            "# A program for the terminal, with no window.\nkind = \"command\"\n\n\
             # What the command asks of the person, each with the reason they read.\n\
             [permissions]\n\
             # \"network.outbound\" = \"Fetches the list from your own server.\"",
        ),
        Kind::Service => (
            "service",
            "network-server",
            "# A service: it runs without a window, as an account of its own.\nkind = \"service\"\n\n\
             # What the service asks of the person, each with the reason they read.\n\
             [permissions]\n\
             \"network.listen\" = { why = \"Answers requests on port 8080.\", ports = [8080] }",
        ),
        Kind::Files => (
            "files",
            "folder",
            "# Files for others to use, with no program.\nkind = \"files\"\n\
             # Its version: raise it for each one you hand out.\nversion = \"0.1.0\"\n\n\
             # The folders the bundle carries.\n[files]\nfolders = [\"files\"]",
        ),
    };
    let title = title(&words.name);
    let short = match short_name(&words.id) {
        Some(short) if kind == Kind::App => {
            format!("# What its actions' names start with.\nshort_name = \"{short}\"\n")
        }
        _ => String::new(),
    };
    fill(
        BUNDLE,
        &[
            ("thing", thing),
            ("id", &words.id),
            ("short_name", &short),
            ("title", &title),
            ("icon", icon),
            ("sdk", &words.sdk),
            ("extra", extra),
        ],
    )
}

/// The two files that have GitHub test a project of `kind`, publish it at a
/// tag and renew its feed.
pub fn github(kind: Kind) -> [(String, String); 2] {
    let run = if kind.has_program() {
        "dukovo check && dukovo test && dukovo pack"
    } else {
        "dukovo check && dukovo pack"
    };
    let ecosystems: &[&str] =
        if kind.has_program() { &["cargo", "github-actions"] } else { &["github-actions"] };
    let updates: Vec<String> = ecosystems
        .iter()
        .map(|ecosystem| {
            format!(
                "  - package-ecosystem: {ecosystem}\n    directory: /\n    schedule:\n      \
                 interval: weekly"
            )
        })
        .collect();
    [
        (
            ".github/workflows/dukovo.yml".to_string(),
            fill(WORKFLOW, &[("run", run), ("release", RELEASE)]),
        ),
        (
            ".github/dependabot.yml".to_string(),
            fill(DEPENDABOT, &[("updates", &updates.join("\n"))]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::key::KEY_VARIABLE;
    use crate::project::tests::listing;

    fn words(name: &str) -> Words {
        Words { name: name.into(), id: format!("org.example.{name}"), sdk: "1.0".into() }
    }

    /// Every text built into the command.
    fn built_in() -> Vec<&'static str> {
        let templates = [
            APP_CARGO,
            APP_MAIN,
            APP_WORDS,
            APP_COMMANDS,
            COMMAND_CARGO,
            COMMAND_MAIN,
            WALLPAPER,
            BUNDLE,
            README,
            GITIGNORE,
            WORKFLOW,
            DEPENDABOT,
        ];
        let samples = SAMPLES.iter().flat_map(|sample| sample.files.iter().map(|(_, text)| *text));
        templates.into_iter().chain(samples).collect()
    }

    #[test]
    fn no_file_has_a_line_end_of_windows() {
        for text in built_in() {
            assert!(!text.contains('\r'), "{text:.80}");
        }
    }

    #[test]
    fn the_crates_a_new_app_optimizes_are_those_that_dukui_draws_with() {
        let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../host/Cargo.lock");
        let lock = std::fs::read_to_string(lock).unwrap();
        let (_, profile) = APP_CARGO.split_once("[profile.dev.package]\n").unwrap();
        let named: Vec<&str> =
            profile.lines().map_while(|line| line.strip_suffix(".opt-level = 2")).collect();
        assert!(named.contains(&"dukui-render"), "{named:?}");
        for name in named {
            assert!(
                lock.contains(&format!("name = \"{name}\"\n")),
                "{name} is no crate of DukUI's"
            );
        }
        let counter = SAMPLES.iter().find(|sample| sample.name == "counter").unwrap();
        let (_, cargo) = counter.files.iter().find(|(path, _)| *path == "Cargo.toml").unwrap();
        assert!(cargo.contains(profile.split("\n\n").next().unwrap()), "{cargo}");
    }

    #[test]
    fn the_samples_are_listed_as_their_folders_hold_them() {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples");
        let held: Vec<String> = listing(&samples)
            .into_iter()
            // What a build of a sample leaves is not of the sample.
            .filter(|path| {
                !path.split('/').any(|part| part == "target" || part == ".tests")
                    && !path.ends_with("Cargo.lock")
                    && !path.ends_with('/')
                    && ![".gitattributes", "rustfmt.toml"].contains(&path.as_str())
            })
            .collect();
        let mut listed: Vec<String> = SAMPLES
            .iter()
            .flat_map(|sample| {
                let pictures = sample.pictures.iter().map(|(path, _)| path);
                let paths = sample.files.iter().map(|(path, _)| path).chain(pictures);
                paths.map(move |path| format!("{}/{path}", sample.name))
            })
            .collect();
        listed.sort();
        assert_eq!(listed, held);
    }

    #[test]
    fn a_sample_takes_the_projects_name_id_and_sdk() {
        for sample in SAMPLES {
            let mut new = words("my-thing");
            new.sdk = "1.7".into();
            let kind = sample.kind().unwrap();
            let files = sample.files_as(&new).unwrap();
            let text = |path: &str| {
                let file = files.iter().find(|(known, _)| known == path);
                &file.unwrap_or_else(|| panic!("{} has no {path}", sample.name)).1
            };
            let cargo: toml_edit::DocumentMut = text("Cargo.toml").parse().unwrap();
            assert_eq!(cargo["package"]["name"].as_str(), Some("my-thing"));
            for table in ["dependencies", "dev-dependencies"] {
                let Some(dukui) = cargo.get(table).and_then(|all| all.get("dukui")) else {
                    assert_ne!(kind, Kind::App, "{} has no DukUI in {table}", sample.name);
                    continue;
                };
                let version = dukui.as_str().or_else(|| dukui.get("version")?.as_str());
                assert_eq!(version, Some(RELEASE), "{} in {table}", sample.name);
            }
            let bundle: toml_edit::DocumentMut = text("bundle.toml").parse().unwrap();
            assert_eq!(bundle["id"].as_str(), Some("org.example.my-thing"));
            assert_eq!(bundle["name"].as_str(), Some("My Thing"));
            assert_eq!(bundle["sdk"].as_str(), Some("1.7"));
            let short = (kind == Kind::App).then_some("mything");
            assert_eq!(bundle.get("short_name").and_then(|s| s.as_str()), short, "{}", sample.name);
            assert!(text("README.md").starts_with("# My Thing\n"));
            let main = text("src/main.rs");
            if kind == Kind::App {
                assert!(main.contains("App::new(\"org.example.my-thing\")"), "{}", sample.name);
                assert!(text("i18n/en-US/main.ftl").contains("app-name = My Thing\n"));
            }
            let old = format!("org.example.{}\"", sample.name);
            assert!(files.iter().all(|(_, text)| !text.contains(&old)), "{}", sample.name);
        }
    }

    #[test]
    fn a_sample_of_another_release_still_takes_the_dukui_of_this_one() {
        let mut cargo: DocumentMut = "[dependencies]\ndukui = \"0.9.0\"\n[dev-dependencies]\n\
                                      dukui = { version = \"0.9.0\", features = [\"testing\"] }\n"
            .parse()
            .unwrap();
        take_this_dukui(&mut cargo);
        assert_eq!(cargo["dependencies"]["dukui"].as_str(), Some(RELEASE));
        assert_eq!(cargo["dev-dependencies"]["dukui"]["version"].as_str(), Some(RELEASE));
        assert_eq!(cargo["dev-dependencies"]["dukui"]["features"][0].as_str(), Some("testing"));
    }

    #[test]
    fn a_readme_runs_the_project_with_the_line_new_ends_with() {
        let readme = |files: Vec<(String, String)>| {
            files.into_iter().find(|(path, _)| path == "README.md").unwrap().1
        };
        for kind in Kind::ALL.into_iter().filter(|kind| kind.has_program()) {
            let text = readme(files(kind, &words("one")).unwrap());
            assert!(text.contains(&format!("\n{}\n", run_line(kind, None))), "{text}");
        }
        for sample in SAMPLES {
            let text = readme(sample.files_as(&words("one")).unwrap());
            let line = run_line(sample.kind().unwrap(), Some(sample));
            assert!(text.contains(&format!("\n{line}\n")), "{text}");
        }
    }

    #[test]
    fn each_sample_says_what_it_is_and_has_tests() {
        for sample in SAMPLES {
            let kind = sample.kind().unwrap();
            let expected = match sample.name {
                "wordcount" => Kind::Command,
                "hello-http" => Kind::Service,
                _ => Kind::App,
            };
            assert_eq!(kind, expected, "{}", sample.name);
            let sources = sample
                .files
                .iter()
                .filter(|(path, _)| Path::new(path).extension().is_some_and(|end| end == "rs"));
            let tests: usize = sources.map(|(_, text)| text.matches("#[test]").count()).sum();
            assert!(tests >= 2, "{}", sample.name);
            let what = sample.what();
            assert!(what.ends_with('.') && (20..160).contains(&what.len()), "{what}");
        }
    }

    #[test]
    fn a_sample_that_is_not_there_names_those_that_are() {
        let why = sample("note").unwrap_err();
        assert!(why.message.contains("`note`"), "{why}");
        let hint = why.hint.unwrap();
        assert!(hint.starts_with("Is it `notes`?") && hint.contains("hello-http"), "{hint}");
    }

    #[test]
    fn every_kinds_files_are_read_back_by_what_reads_them() {
        for kind in Kind::ALL {
            let files = files(kind, &words("my-notes")).unwrap();
            for (path, text) in &files {
                assert!(!text.contains("{id}") && !text.contains("{title}"), "{path}");
                if Path::new(path).extension().is_some_and(|end| end == "toml") {
                    let read: std::result::Result<DocumentMut, _> = text.parse();
                    assert!(read.is_ok(), "{kind:?} {path}: {read:?}");
                }
            }
            let has = |path: &str| files.iter().any(|(known, _)| known == path);
            assert_eq!(has("Cargo.toml"), kind.has_program(), "{kind:?}");
            assert_eq!(has("rust-toolchain.toml"), kind.has_program(), "{kind:?}");
            let has_window = matches!(kind, Kind::App | Kind::Tool | Kind::Game);
            assert_eq!(has("i18n/en-US/main.ftl"), has_window, "{kind:?}");
            let bundle = files.iter().find(|(path, _)| path == "bundle.toml").unwrap();
            let bundle: DocumentMut = bundle.1.parse().unwrap();
            let named = bundle.get("kind").and_then(|kind| kind.as_str());
            assert_eq!(named, (!has_window).then_some(kind.name()));
        }
    }

    #[test]
    fn a_new_apps_bundle_toml_is_one_dukovo_reads() {
        let folder = crate::project::tests::scratch("bundle");
        std::fs::write(folder.join("bundle.toml"), bundle(Kind::App, &words("notes"))).unwrap();
        let read = app_build::bundle::Bundle::read(&folder);
        let _ = std::fs::remove_dir_all(&folder);
        let read = read.unwrap();
        assert_eq!((read.id.as_str(), read.name.as_str()), ("org.example.notes", "Notes"));
        assert_eq!(read.sdk, "1.0");
        assert!(read.permissions.is_empty(), "the example is a comment");
    }

    #[test]
    fn every_kinds_bundle_toml_is_one_dukovo_reads_and_files_say_their_version() {
        for kind in Kind::ALL.into_iter().filter(|kind| !kind.is_written_by_new_alone()) {
            let folder = crate::project::tests::scratch(&format!("bundle-{}", kind.name()));
            std::fs::write(folder.join("bundle.toml"), bundle(kind, &words("my-notes"))).unwrap();
            let read = app_build::bundle::Bundle::read(&folder);
            let _ = std::fs::remove_dir_all(&folder);
            let read = read.unwrap_or_else(|why| panic!("{kind:?}: {why}"));
            // A program's is in its Cargo.toml, and `pack` wants one.
            assert_eq!(read.version.as_deref(), (kind == Kind::Files).then_some("0.1.0"));
        }
    }

    #[test]
    fn an_app_depends_on_the_dukui_of_this_release_and_names_its_toolchain() {
        let files = files(Kind::App, &words("notes")).unwrap();
        let text = |path: &str| &files.iter().find(|(known, _)| known == path).unwrap().1;
        let cargo: DocumentMut = text("Cargo.toml").parse().unwrap();
        assert_eq!(cargo["dependencies"]["dukui"].as_str(), Some(RELEASE));
        assert_eq!(cargo["dev-dependencies"]["dukui"]["version"].as_str(), Some(RELEASE));
        assert_eq!(cargo["dev-dependencies"]["dukui"]["features"][0].as_str(), Some("testing"));
        let toolchain: DocumentMut = text("rust-toolchain.toml").parse().unwrap();
        assert_eq!(toolchain["toolchain"]["channel"].as_str(), Some("dukovo-1.0"));
        assert!(text("src/main.rs").contains("App::new(\"org.example.notes\")"));
    }

    #[test]
    fn the_github_workflow_tests_publishes_and_renews() {
        let [(workflow, run), (dependabot, updates)] = github(Kind::App);
        assert_eq!(workflow, ".github/workflows/dukovo.yml");
        // An action of others is one commit, which a moved tag does not
        // replace, with its release beside it for the person and Dependabot.
        let used = run.lines().filter_map(|line| line.split_once("uses: "));
        for (_, action) in used.filter(|(_, action)| !action.starts_with("dukovo-os/")) {
            let (_, pin) = action.split_once('@').unwrap();
            let (commit, release) = pin.split_once(" # v").unwrap();
            let is_commit = commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit());
            assert!(is_commit && !release.is_empty(), "{action}");
        }
        let (before, jobs) = run.split_once("\njobs:\n").unwrap();
        assert!(before.contains("permissions:\n  contents: read\n"), "{before}");
        let (test, others) = jobs.split_once("\n  publish:\n").unwrap();
        let (publish, renew) = others.split_once("\n  renew:\n").unwrap();
        // The Action of this release, whose tag nobody can move, and which
        // brings this very `dukovo`.
        assert_eq!(run.matches(&format!("dukovo-os/setup-dukovo@v{RELEASE}\n")).count(), 3);
        assert_eq!(run.matches(&format!("setup-dukovo/report@v{RELEASE}\n")).count(), 1);
        // What another job left is in no package that is published.
        assert!(test.contains("cache: ${{ github.ref_type != 'tag' }}\n"), "{test}");
        assert!(test.contains("run: dukovo check && dukovo test && dukovo pack\n"), "{test}");
        // The job that runs the app's code gets no secret, and those that
        // have the key run none of it.
        assert!(!test.contains("secrets."), "{test}");
        for (job, line) in [(publish, "publish --built "), (renew, "publish --renew\n")] {
            assert!(job.contains(&format!("run: dukovo {line}")), "{job}");
            assert!(job.contains(&format!("{KEY_VARIABLE}: ${{{{ secrets.{KEY_VARIABLE} }}}}")));
            assert!(job.contains("release"), "{job}");
            assert_eq!(job.matches("run: dukovo ").count(), 1, "{job}");
            assert!(job.contains("cache: false"), "{job}");
        }
        assert_eq!(dependabot, ".github/dependabot.yml");
        assert!(updates.contains("package-ecosystem: cargo"), "{updates}");
        let [(_, run), (_, updates)] = github(Kind::Files);
        assert!(run.contains("run: dukovo check && dukovo pack\n"), "{run}");
        assert!(!updates.contains("cargo"), "{updates}");
    }
}
