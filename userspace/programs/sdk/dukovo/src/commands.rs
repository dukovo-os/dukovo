// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What can be typed after `dukovo`: the table [`crate::cli`] reads a line
//! by, and the help that is made of it. The list shows the commands that
//! have a group; the others are typed less often, and `--help` and
//! dukovo(1) say what each does.

use std::path::Path;

use crate::cli::{Command, EVERYWHERE, Flag, Group, any_number, typed};
use crate::project::{init, new};
use crate::say::{Say, Tone, printable, shown_path};
use crate::{
    check, completions, docs, doctor, gallery, key, machine, mcp, outside, pack, packages,
    permissions, preview, publish, replay, report, run, test, trace, words, work,
};

/// The first line of the list.
const TITLE: &str = "write, see, test and publish apps for Dukovo";

/// The column the list and the options say what a thing does in.
const COLUMN: usize = 17;

/// A name or a version of an app is shorter than this.
const SHOWN_MOST: usize = 100;

/// The groups of the list, in its order, with their headings.
const GROUPS: &[(Group, &str)] = &[
    (Group::Begin, "Begin"),
    (Group::Write, "Write"),
    (Group::LookCloser, "Look closer"),
    (Group::HandItOut, "Hand it out"),
    (Group::TheKit, "The kit"),
];

/// Every command, in the order of the list. Each is written where its work
/// is done.
pub const COMMANDS: &[Command] = &[
    new::NEW,
    init::INIT,
    doctor::DOCTOR,
    preview::PREVIEW,
    run::RUN,
    permissions::PERMISSIONS,
    words::WORDS,
    test::TEST,
    check::CHECK,
    trace::TRACE,
    replay::REPLAY,
    work::BUILD,
    pack::PACK,
    publish::PUBLISH,
    key::KEY,
    machine::commands::MACHINE,
    packages::SDK,
    report::REPORT,
    gallery::GALLERY,
    docs::DOCS,
    mcp::MCP,
    completions::COMPLETIONS,
];

/// What `--help` prints for the command `path`, or the list of them all.
#[must_use]
pub fn help(say: Say, path: &[&'static Command]) -> String {
    if path.is_empty() {
        let here = std::env::current_dir().ok();
        let home = std::env::home_dir();
        let app = here.and_then(|here| at_hand(&here, home.as_deref()));
        list(say, COMMANDS, app.as_deref())
    } else {
        page(say, path)
    }
}

/// How the command `path` is typed: `dukovo new NAME`.
#[must_use]
pub fn usage_line(path: &[&'static Command]) -> String {
    let mut line = typed(path);
    let Some(command) = path.last() else { return line };
    let names: Vec<&str> = offered_words(command).map(|word| word.name).collect();
    if !names.is_empty() {
        let names = names.join(" | ");
        // A command that does something by itself may stand without a word.
        line.push_str(&if command.run.is_some() {
            format!(" [{names}]")
        } else {
            format!(" {names}")
        });
    }
    if !command.operands.is_empty() {
        line.push_str(&format!(" {}", command.operands));
    }
    line
}

/// The words that may follow `command`, but for those nobody types.
fn offered_words(command: &Command) -> impl Iterator<Item = &Command> {
    command.words.iter().filter(|word| !word.brief.is_empty())
}

/// What `--help` prints for the command `path`.
fn page(say: Say, path: &[&'static Command]) -> String {
    let Some(command) = path.last() else { return String::new() };
    let mut text = format!("{}  {}\n", say.tone(Tone::Strong, &typed(path)), command.brief);
    text.push_str(&format!("\nUsage: {}", usage_line(path)));
    text.push('\n');
    if !command.help.is_empty() {
        text.push_str(&format!("\n{}\n", command.help));
    }
    for (i, word) in offered_words(command).enumerate() {
        if i == 0 {
            text.push('\n');
        }
        text.push_str(&row(&usage(word), word.brief));
    }
    text.push_str(&format!("\n{}\n", say.tone(Tone::Strong, "Options")));
    let flags = path.iter().rev().flat_map(|command| command.flags);
    for flag in flags.chain(EVERYWHERE) {
        text.push_str(&row(&option(flag), flag.help));
    }
    text.trim_end().to_string()
}

/// What `dukovo` alone prints: the commands by step, and `app`, which is
/// the app at hand.
fn list(say: Say, commands: &[Command], app: Option<&str>) -> String {
    let mut text = format!("{}  {TITLE}\n\n", say.tone(Tone::Strong, "dukovo"));
    for (group, heading) in GROUPS {
        let commands: Vec<&Command> =
            commands.iter().filter(|command| command.group == Some(*group)).collect();
        if commands.is_empty() {
            continue;
        }
        text.push_str(&format!("{}\n", say.tone(Tone::Strong, heading)));
        for command in commands {
            // The list shows what a command needs, or is given most of the
            // time; `--help` shows what it may be given besides, in
            // brackets.
            let typed = if let Some(words) = any_number(command.operands) {
                format!("{} {words}", command.name)
            } else if command.operands.starts_with('[') {
                command.name.to_string()
            } else {
                usage(command)
            };
            text.push_str(&row(&typed, command.brief));
        }
    }
    let app = app.unwrap_or("`dukovo new NAME` begins an app.");
    text.push_str(&format!("\nEach has --help and --json. {app}"));
    text
}

/// The app in `here` or above it, as the list says it:
/// `In ~/notes: Notes 0.1.0, SDK 1.1.`
fn at_hand(here: &Path, home: Option<&Path>) -> Option<String> {
    let folder = here.ancestors().find(|folder| folder.join(app_build::bundle::FILE).is_file())?;
    let document = permissions::read_bundle(folder).ok()?;
    let name = permissions::text_of(&document, "name")?;
    let sdk = permissions::text_of(&document, "sdk")?;
    let version = version(folder).map_or_default(|version| format!(" {version}"));
    Some(format!("In {}: {name}{version}, SDK {sdk}.", shown_path(folder, home)))
}

/// The version of the package in `folder`, from its `Cargo.toml` or, where
/// that says so, its workspace's. Cargo is not asked, since the list comes
/// at once and needs no toolchain.
fn version(folder: &Path) -> Option<String> {
    let manifest = |folder: &Path| {
        outside::read(&folder.join("Cargo.toml"), outside::CARGO_TOML_MOST)
            .ok()?
            .parse::<toml_edit::DocumentMut>()
            .ok()
    };
    let document = manifest(folder)?;
    let version = document.get("package")?.get("version")?;
    let text = match version.as_str() {
        Some(text) => text.to_string(),
        None => {
            let workspace = manifest(&outside::workspace_of(folder)?)?;
            let package = workspace.get("workspace")?.get("package")?;
            package.get("version")?.as_str()?.to_string()
        }
    };
    Some(printable(&text, SHOWN_MOST))
}

fn usage(command: &Command) -> String {
    format!("{} {}", command.name, command.operands).trim_end().to_string()
}

fn option(flag: &Flag) -> String {
    match flag.value {
        Some(value) => format!("--{} {value}", flag.name),
        None => format!("--{}", flag.name),
    }
}

/// A row of two columns. A first that is as wide as its column has the
/// second on a line of its own.
fn row(first: &str, second: &str) -> String {
    if first.len() < COLUMN {
        format!("  {first:COLUMN$}{second}\n")
    } else {
        format!("  {first}\n  {:COLUMN$}{second}\n", "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{VERSION, flag, read};
    use crate::outside::Scratch;
    use crate::say::Form;

    fn plain() -> Say {
        Say::new(Form::Quiet, false)
    }

    #[test]
    fn the_list_is_the_drawing_s() {
        assert_eq!(
            list(plain(), COMMANDS, Some("In ~/notes: Notes 0.1.0, SDK 1.1.")),
            "dukovo  write, see, test and publish apps for Dukovo

Begin
  new NAME         write a project that runs
  init             make an app of a project you have
  doctor           what this computer still needs
Write
  preview          see the app, in every theme and language
  run              run it on a Dukovo (--watch follows the code)
  permissions      what it asks for, uses and was refused
Look closer
  test             run its tests
  check            what a compiler cannot see
  trace            what it asked of the system, and when
  replay FILE      go back through a recording
Hand it out
  pack             one signed file
  publish          a page with updates, from your own site
The kit
  machine          test machines and Dukovo computers
  sdk              versions of the SDK
  gallery          every control, with its code
  docs WORDS       the developer pages, also without a network

Each has --help and --json. In ~/notes: Notes 0.1.0, SDK 1.1."
        );
        assert!(
            list(plain(), COMMANDS, None)
                .ends_with("\nEach has --help and --json. `dukovo new NAME` begins an app.")
        );
    }

    #[test]
    fn a_nested_command_has_a_page_with_every_option_it_takes() {
        const WHERE: &[Command] = &[Command {
            name: "machine",
            group: None,
            operands: "",
            brief: "machines",
            help: "",
            flags: &[flag("headless", None, "show no window")],
            words: &[Command {
                name: "add",
                group: None,
                operands: "USER@HOST [NAME]",
                brief: "keep a computer by a name",
                help: "Signs in to the computer and keeps its name.",
                flags: &[flag("memory", Some("MB"), "its memory")],
                words: &[],
                run: None,
            }],
            run: None,
        }];
        let line: Vec<String> = ["machine", "add", "--help"].map(String::from).to_vec();
        let (path, _) = read(WHERE, &line).unwrap();
        assert_eq!(
            page(plain(), &path),
            "dukovo machine add  keep a computer by a name

Usage: dukovo machine add USER@HOST [NAME]

Signs in to the computer and keeps its name.

Options
  --memory MB      its memory
  --headless       show no window
  --package NAME   the app, in a workspace that has several
  --yes            ask nothing, and take what would have been asked as agreed
  --json           write each line of news as an object of JSON
  --quiet          write errors only
  --help           say what the command does and takes"
        );
    }

    #[test]
    fn a_command_with_words_lists_them_on_its_page() {
        assert!(page(plain(), &[&permissions::PERMISSIONS]).starts_with(
            "dukovo permissions  what it asks for, uses and was refused

Usage: dukovo permissions [add | remove]

Lists what bundle.toml asks for, each with what people read, and what the
app's last runs were refused without asking and have not used.

  add NAME         ask for one more, with its reason
  remove NAME      stop asking for one

Options
"
        ));
    }

    #[test]
    fn the_app_at_hand_is_said_with_its_version_and_sdk() {
        let home = Scratch::new("commands-at-hand");
        home.write("notes/bundle.toml", "name = \"Notes\"\nsdk = \"1.1\"\n");
        home.write("notes/Cargo.toml", "[package]\nname = \"notes\"\nversion = \"0.1.0\"\n");
        home.write("notes/src/main.rs", "");
        let shown = shown_path(&home.0.join("notes"), Some(&home.0));
        assert_eq!(
            at_hand(&home.0.join("notes/src"), Some(&home.0)),
            Some(format!("In {shown}: Notes 0.1.0, SDK 1.1."))
        );
        home.write("Cargo.toml", "[workspace.package]\nversion = \"2.0.0\"\n");
        home.write("notes/Cargo.toml", "[package]\nname = \"notes\"\nversion.workspace = true\n");
        assert!(at_hand(&home.0.join("notes"), None).unwrap().contains("Notes 2.0.0,"));
        assert_eq!(at_hand(&home.0, None), None);
    }

    #[test]
    fn the_manual_page_names_every_command_and_option() {
        let page = include_str!("../../../../../docs/man/dukovo.1.scd");
        // As scdoc writes them: `*--on*`, `*permissions add*`.
        let named = |word: &str| {
            page.match_indices(word).any(|(at, _)| {
                let around = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '-');
                around(page[..at].chars().next_back())
                    && around(page[at + word.len()..].chars().next())
            })
        };
        let mut next: Vec<(String, &Command)> =
            COMMANDS.iter().map(|command| (command.name.to_string(), command)).collect();
        while let Some((line, command)) = next.pop() {
            if command.brief.is_empty() {
                continue;
            }
            assert!(named(&line), "dukovo(1) lacks `{line}`");
            for flag in command.flags {
                assert!(named(&format!("--{}", flag.name)), "dukovo(1) lacks --{}", flag.name);
            }
            next.extend(command.words.iter().map(|word| (format!("{line} {}", word.name), word)));
        }
        for flag in EVERYWHERE.iter().chain([&VERSION]) {
            assert!(named(&format!("--{}", flag.name)), "dukovo(1) lacks --{}", flag.name);
        }
    }
}
