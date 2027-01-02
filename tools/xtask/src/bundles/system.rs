// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the system's own programs offer AI clients (actionsd(8), ADR 1266).
//!
//! A program of the system is no bundle and has no manifest of its own. One
//! whose launcher names it as an app has its commands folder beside its
//! source as an app has, and an [`ACTIONS`] with what no command says. The
//! image gets a `manifest.json` of it, made of these and of the launcher and
//! held to the rules of any bundle's, which bundled and actionsd read. Beside
//! it are the program's translations, as in a bundle, by which the person
//! reads what a client did, and the list of these files: the seal of the image
//! takes the place of its signature.

use std::fs;
use std::path::{Path, PathBuf};

use dkv::actions::Declared;
use dkv::sums::{self, Entry};
use launchers::System;
use serde_json::json;

use super::actions;
use crate::userspace::LAUNCHERS;
use crate::{Context, Ctx, Error, Result, process};

/// Where the manifests are in the image, each in a folder of its app's ID.
const DIR: &str = "system/resources/actions/apps";

/// Where the sources of the programs are, each in a folder of its name.
const PROGRAMS: &str = "userspace/programs";

/// The programs whose sources are in a folder of another name.
const NAMED_ELSE: [(&str, &str); 1] = [("text-editor", "text/app")];

/// The file of a program's folder that has the `[actions]` table of an app.
const ACTIONS: &str = "actions.toml";

/// The folder of a program's folder, and of a bundle, that has its
/// translations, each language in a folder of its own.
const TRANSLATIONS: &str = "i18n";

/// Installs the manifest of each program of the system that AI clients may
/// use with its translations, and adds them to `files`.
///
/// # Errors
///
/// If a program breaks a rule for what it offers, or offers nothing, or a
/// file cannot be read or written.
pub(crate) fn install(ctx: &Ctx, files: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let (launchers, passed) = launchers::system(&ctx.root.join(LAUNCHERS));
    if let Some(why) = passed.first() {
        return Err(Error::new(format!("a launcher of the system does not read: {why}")));
    }
    for launcher in &launchers {
        let Some(id) = &launcher.app else { continue };
        let mut offered = translations(&folder(ctx, launcher))?;
        offered.push((dkv::MANIFEST.to_owned(), manifest(ctx, launcher, id)?));
        let entry = |(path, text): &(String, String)| Entry {
            path: path.clone(),
            sha256: sums::sha256(text.as_bytes()),
        };
        let list = sums::write(&mut offered.iter().map(entry).collect::<Vec<_>>());
        offered.push((sums::LIST.to_owned(), list));
        for (name, text) in offered {
            let path = format!("{DIR}/{id}/{name}");
            let installed = ctx.out.join("sysroot").join(&path);
            process::create_dir(installed.parent().unwrap_or(&installed))?;
            fs::write(&installed, text).context(|| format!("writing {}", installed.display()))?;
            files.push((path, installed));
        }
    }
    Ok(())
}

/// The folder of the source of the program of `launcher`.
fn folder(ctx: &Ctx, launcher: &System) -> PathBuf {
    let program = program(launcher);
    let named = NAMED_ELSE.iter().find(|(name, _)| *name == program);
    ctx.root.join(PROGRAMS).join(named.map_or(program, |(_, folder)| folder))
}

/// The name of the program of `launcher`.
fn program(launcher: &System) -> &str {
    launcher.program.rsplit('/').next().unwrap_or_default()
}

/// The translations of the program whose source is in `folder`, each by its
/// path in there.
fn translations(folder: &Path) -> Result<Vec<(String, String)>> {
    let mut all = Vec::new();
    let languages = folder.join(TRANSLATIONS);
    if !languages.exists() {
        return Ok(all);
    }
    for language in names(&languages)? {
        for file in names(&languages.join(&language))? {
            let path = format!("{TRANSLATIONS}/{language}/{file}");
            let from = folder.join(&path);
            let text =
                fs::read_to_string(&from).context(|| format!("reading {}", from.display()))?;
            all.push((path, text));
        }
    }
    Ok(all)
}

/// The names in `folder`.
fn names(folder: &Path) -> Result<Vec<String>> {
    let reading = || format!("reading {}", folder.display());
    let entries = fs::read_dir(folder).context(reading)?;
    let name = |entry: std::io::Result<fs::DirEntry>| {
        let name = entry.context(reading)?.file_name();
        name.into_string().map_err(|name| Error::new(format!("{}: not text", name.display())))
    };
    entries.map(name).collect()
}

/// The manifest of the program of `launcher`, which is the app `id`.
fn manifest(ctx: &Ctx, launcher: &System, id: &str) -> Result<String> {
    let (program, folder) = (program(launcher), folder(ctx, launcher));
    let declared = folder.join(ACTIONS);
    let text = fs::read_to_string(&declared)
        .context(|| format!("{id} is offered to AI clients: reading {}", declared.display()))?;
    let declared: Declared =
        toml::from_str(&text).map_err(|e| Error::new(format!("{}: {e}", declared.display())))?;
    let plain = json!({
        "manifest_version": 2,
        "id": id,
        "name": launcher.launcher.name,
        "summary": launcher.launcher.summary,
        "version": crate::VERSION,
        "publisher": { "name": "Dukovo" },
        "license": "Apache-2.0 OR MIT",
        "requires_os": "1.0",
        "architectures": ["x86_64"],
        "programs": { program: { "path": { "x86_64": launcher.program.trim_start_matches('/') } } },
    });
    let text = actions::add(&folder, &format!("{plain:#}"), &declared, &[])?;
    let read = dkv::signed::parse_manifest(text.as_bytes())
        .map_err(|why| Error::new(format!("{id}: {why}")))?;
    if read.actions.is_none_or(|actions| actions.list.is_empty()) {
        return Err(Error::new(format!(
            "{id} offers AI clients nothing, and its launcher says that they may use it"
        )));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::userspace::STD_ARCHIVE;

    /// A tree with the launcher of a program that is the app
    /// `org.example.notes`, and what it says beside its source.
    fn tree(name: &str, files: &[(&str, &str)]) -> Ctx {
        let root = std::env::temp_dir().join(format!("ob-system-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let launcher = "id = \"notes\"\nname = \"Notes\"\nsummary = \"Short texts\"\n\
                        program = \"/system/commands/notes\"\napp = \"org.example.notes\"\n";
        let all = [&[("launchers/notes.toml", launcher)], files].concat();
        for (name, text) in all {
            let path = root.join("userspace").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    const NOTE: &str = "prefix = \"note\"\nowner = \"model\"\n\n[commands.new]\ndescription = \
                        \"Makes a note.\"\n";

    #[test]
    fn a_program_that_ai_clients_use_has_a_manifest_of_what_it_offers() {
        let ctx = tree(
            "offers",
            &[
                ("programs/notes/commands/note.toml", NOTE),
                ("programs/notes/actions.toml", "kinds = [\"notes\"]\n"),
                ("programs/notes/i18n/en-US/main.ftl", "note-new = New note\n"),
            ],
        );
        let mut files = Vec::new();
        install(&ctx, &mut files).unwrap();
        let folder = "system/resources/actions/apps/org.example.notes";
        let text = |name: &str| {
            let path = format!("{folder}/{name}");
            let (_, file) = files.iter().find(|(its, _)| *its == path).unwrap();
            fs::read_to_string(file).unwrap()
        };
        assert_eq!(files.len(), 3);
        let listed = sums::read(&text(sums::LIST)).unwrap();
        let [words, _] = listed.as_slice() else { panic!("{listed:?}") };
        assert_eq!(words.path, "i18n/en-US/main.ftl");
        assert_eq!(words.sha256, sums::sha256(text(&words.path).as_bytes()));
        let read = dkv::signed::manifest_of(text(dkv::MANIFEST).as_bytes(), &listed).unwrap();
        assert_eq!((&*read.name.0, &*read.version.0), ("Notes", crate::VERSION));
        assert_eq!(read.actions.unwrap().list[0].id, *"note.new");
        fs::remove_dir_all(&ctx.root).unwrap();
    }

    /// This tree itself.
    fn tree_of_this() -> Ctx {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    /// What this tree's own program with the launcher `name` offers clients,
    /// each action with its class, which says when the person is asked.
    fn offered(name: &str) -> Vec<String> {
        let ctx = tree_of_this();
        let (launchers, _) = launchers::system(&ctx.root.join(LAUNCHERS));
        let launcher = launchers.iter().find(|launcher| launcher.launcher.id == name).unwrap();
        let text = manifest(&ctx, launcher, launcher.app.as_ref().unwrap()).unwrap();
        let read = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        let actions = read.actions.unwrap();
        assert!(!actions.sends_out, "nothing of it leaves the computer");
        let offered = actions.list.iter().filter(|action| action.scriptable);
        offered.map(|action| format!("{} {:?}", action.id, action.class())).collect()
    }

    /// What a client can do as the person must be a choice that somebody
    /// made: a new command of any window of Atlas is offered to clients by
    /// itself, unless it says that it is not.
    #[test]
    fn atlas_offers_these_actions_and_no_others() {
        let all = [
            "files.at Reads",
            "files.compress Changes",
            "files.copy Changes",
            "files.details Reads",
            "files.drives Reads",
            "files.list Reads",
            "files.move Changes",
            "files.new-folder Changes",
            "files.open Changes",
            "files.places Looks",
            "files.put-back Changes",
            "files.rename Changes",
            "files.search Reads",
            "files.show Looks",
            "files.trash Changes",
            "files.trashed Reads",
        ];
        let mut offered = offered("atlas");
        offered.sort_unstable();
        assert_eq!(offered, all);
    }

    #[test]
    fn the_text_editor_offers_these_actions_and_no_others() {
        let all = [
            "text.create Changes",
            "text.documents Reads",
            "text.find-words Reads",
            "text.go-to-line Looks",
            "text.insert Changes",
            "text.kinds Looks",
            "text.mistakes Reads",
            "text.read Reads",
            "text.replace Changes",
            "text.save-file AlwaysAsked",
            "text.tidy-up Changes",
        ];
        let mut offered = offered("text");
        offered.sort_unstable();
        assert_eq!(offered, all);
    }

    #[test]
    fn system_monitor_offers_these_actions_and_no_others() {
        let all = [
            "monitor.go-on Changes",
            "monitor.pause Changes",
            "monitor.programs Reads",
            "monitor.summary Looks",
        ];
        let mut offered = offered("monitor");
        offered.sort_unstable();
        assert_eq!(offered, all);
    }

    /// Six, whatever the pages have. What a client may do with each setting
    /// is in the program's own list (`settings/src/ai/classes.txt`).
    #[test]
    fn settings_offers_these_actions_and_no_others() {
        let all = [
            "settings.find Looks",
            "settings.get Looks",
            "settings.set Changes",
            "settings.set-for-everyone AlwaysAsked",
            "settings.show Changes",
            "settings.undo Changes",
        ];
        let mut offered = offered("settings");
        offered.sort_unstable();
        assert_eq!(offered, all);
    }

    /// A client's model reads the list of its tools at every step, so what
    /// Settings adds to it stays under 900 tokens: of each action its name,
    /// what it does, what it takes and what it gives. A token of such a list
    /// is four bytes: three tokenizers of large models made 752 to 794 tokens
    /// of 3,249 bytes of it.
    #[test]
    fn settings_costs_a_client_less_than_900_tokens() {
        let ctx = tree_of_this();
        let (launchers, _) = launchers::system(&ctx.root.join(LAUNCHERS));
        let launcher = launchers.iter().find(|its| its.launcher.id == "settings").unwrap();
        let text = manifest(&ctx, launcher, launcher.app.as_ref().unwrap()).unwrap();
        let root: serde_json::Value = serde_json::from_str(&text).unwrap();
        let of = |action: &serde_json::Value| {
            let heard = ["id", "description", "input_schema", "output_schema"];
            heard.iter().map(|part| action[part].to_string().len()).sum::<usize>()
        };
        let bytes: usize = root["actions"]["list"].as_array().unwrap().iter().map(of).sum();
        assert!(bytes / 4 < 900, "{bytes} bytes");
    }

    #[test]
    fn help_offers_these_actions_and_no_others() {
        let all = [
            "help.do-it Changes",
            "help.find-pages Looks",
            "help.open-page Looks",
            "help.page-text Looks",
            "help.search Looks",
            "help.show Looks",
        ];
        let mut offered = offered("help");
        offered.sort_unstable();
        assert_eq!(offered, all);
    }

    #[test]
    fn the_desktop_offers_these_actions_and_no_others() {
        let all = [
            "desktop.answer-notification AlwaysAsked",
            "desktop.apps Reads",
            "desktop.arrange-windows Changes",
            "desktop.ask-for-picture AlwaysAsked",
            "desktop.clear-notifications AlwaysAsked",
            "desktop.close-window AlwaysAsked",
            "desktop.desktops Reads",
            "desktop.layouts Reads",
            "desktop.lock Changes",
            "desktop.minimize-window Changes",
            "desktop.move-window Changes",
            "desktop.name-desktop Changes",
            "desktop.new-desktop Changes",
            "desktop.notifications Reads",
            "desktop.open-app Changes",
            "desktop.press-notification-button AlwaysAsked",
            "desktop.put-on-clipboard Changes",
            "desktop.quick-settings Looks",
            "desktop.restart AlwaysAsked",
            "desktop.set-brightness Changes",
            "desktop.set-dark Changes",
            "desktop.set-do-not-disturb AlwaysAsked",
            "desktop.set-power-mode Changes",
            "desktop.set-volume Changes",
            "desktop.show-window Changes",
            "desktop.shut-down AlwaysAsked",
            "desktop.sign-out AlwaysAsked",
            "desktop.switch-desktop Changes",
            "desktop.window-titles Reads",
            "desktop.windows Reads",
        ];
        let mut offered = offered("desktop");
        offered.sort_unstable();
        assert_eq!(offered, all);
    }

    /// One that lacks its `actions.toml` stops the build of the image, and
    /// says so here first.
    #[test]
    fn each_program_of_this_tree_that_clients_use_offers_something() {
        let (launchers, passed) = launchers::system(&tree_of_this().root.join(LAUNCHERS));
        assert!(passed.is_empty(), "{passed:?}");
        let used = launchers.iter().filter(|launcher| launcher.app.is_some());
        for launcher in used {
            assert!(!offered(&launcher.launcher.id).is_empty(), "{}", launcher.launcher.id);
        }
    }

    /// The person reads what a client did by the labels of the actions, in
    /// Settings and with `actions log`, and sees an ID where there is none.
    #[test]
    fn what_a_program_of_this_tree_offers_has_a_label() {
        let ctx = tree_of_this();
        let (launchers, _) = launchers::system(&ctx.root.join(LAUNCHERS));
        for launcher in launchers.iter().filter(|launcher| launcher.app.is_some()) {
            let id = launcher.app.as_ref().unwrap();
            let text = manifest(&ctx, launcher, id).unwrap();
            let read = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
            let words = translations(&folder(&ctx, launcher)).unwrap();
            let english = words.iter().filter(|(path, _)| path.starts_with("i18n/en-US/"));
            let english: String = english.map(|(_, text)| text.as_str()).collect();
            for action in read.actions.unwrap().list.iter().filter(|action| action.scriptable) {
                let label = &action.label.0;
                let message = format!("{label} = ");
                // DukUI itself has those of its standard commands.
                if label.starts_with("dukui-standard-") {
                    continue;
                }
                let mut lines = english.lines().skip_while(|line| !line.starts_with(&message));
                let Some(first) = lines.next() else {
                    panic!("{id}: {} has no label {label}", action.id);
                };
                // One that waits for a value says nothing without its title.
                let mut more = lines.take_while(|line| line.starts_with(' '));
                let is_said = !first.contains("{ $")
                    || more.any(|line| line.trim_start().starts_with(".title = "));
                assert!(is_said, "{id}: {label} needs a `.title`");
            }
        }
    }

    /// The programs of the image that open a window and offer clients
    /// nothing, each with the reason.
    const CLOSED: &str = "userspace/actions/closed.toml";

    /// A crate that puts a window or a part of one on the screen: DukUI's
    /// host, or the frame a program draws around what it paints itself.
    const WINDOWS: [&str; 2] = ["dukui", "window-frame"];

    /// A program that a client cannot use is one that somebody decided on: a
    /// person who asks for something in it is told why it cannot be done,
    /// and no window of the system is forgotten.
    #[test]
    fn every_system_program_has_a_list() {
        let ctx = tree_of_this();
        let (launchers, _) = launchers::system(&ctx.root.join(LAUNCHERS));
        let text = fs::read_to_string(ctx.root.join(CLOSED)).unwrap();
        let closed: BTreeMap<String, String> = toml::from_str(&text).unwrap();
        for (program, why) in &closed {
            assert!(why.ends_with('.'), "the reason of `{program}` is a sentence: {why:?}");
        }
        let mut left: BTreeSet<&str> = closed.keys().map(String::as_str).collect();
        let programs = STD_ARCHIVE.iter().filter(|(at, _)| at.starts_with("system/commands/"));
        for (at, package) in programs {
            let folder = match *package {
                "dukovo-install" => "installer",
                "text-editor" => "text/app",
                name => name,
            };
            let cargo = ctx.root.join(PROGRAMS).join(folder).join("Cargo.toml");
            let cargo: toml::Table = toml::from_str(&fs::read_to_string(cargo).unwrap()).unwrap();
            let has = |name: &&str| cargo["dependencies"].get(name).is_some();
            if !WINDOWS.iter().any(has) {
                continue;
            }
            let offers = launchers
                .iter()
                .any(|launcher| launcher.app.is_some() && launcher.program == format!("/{at}"));
            let said = left.remove(package);
            assert!(offers || said, "`{package}` has neither a list nor a line in {CLOSED}");
            assert!(
                !(offers && said),
                "`{package}` offers something, and {CLOSED} says it does not"
            );
        }
        assert!(left.is_empty(), "{CLOSED} names what is no program with a window: {left:?}");
    }

    #[test]
    fn one_that_says_nothing_or_offers_nothing_stops_the_build() {
        let refused = |name, files: &[_], why: &str| {
            let ctx = tree(name, files);
            let said = install(&ctx, &mut Vec::new()).unwrap_err().to_string();
            assert!(said.contains(why), "{said}");
            fs::remove_dir_all(&ctx.root).unwrap();
        };
        refused("silent", &[("programs/notes/commands/note.toml", NOTE)], "actions.toml");
        let nothing = ("programs/notes/actions.toml", "kinds = [\"notes\"]\n");
        refused("nothing", &[nothing], "offers AI clients nothing");
        let unknown = ("programs/notes/actions.toml", "kind = \"notes\"\n");
        refused("unknown", &[unknown], "unknown field");
    }

    #[test]
    fn the_launchers_of_the_tree_read() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(launchers::system(&root.join(LAUNCHERS)).1.is_empty());
    }
}
