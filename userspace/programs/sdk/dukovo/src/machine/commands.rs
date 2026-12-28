// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo machine`: the test machines and the Dukovo computers.
//!
//! `machine keep NAME` is left out of the help: it is the process a machine
//! without a window has watching over it, which ends it when it is not used.

use std::path::{Path, PathBuf};
use std::time::Duration;

use app_build::bundle::Bundle;
use app_build::{Context, Error, Result};
use sdk_index::Number;
use serde_json::json;

use crate::Env;
use crate::cli::{Command, Given, flag};
use crate::machine::computers::{Computer, Computers};
use crate::machine::snapshot::{self, Files, State};
use crate::machine::ssh::Target;
use crate::machine::{
    Machine, Reached, Wanted, check_name, check_release, check_sdk, connect, developer_key,
    files_of, is_folder_name, quoted, reach, release_of, terminal,
};
use crate::say::{Say, Tone, size_in_words};
use crate::work;

/// How often a machine's keeper looks.
const KEEPER_LOOKS: Duration = Duration::from_secs(30);
/// The most test machines listed: a person has one or two for each SDK.
const LISTED_MAX: usize = 100;
/// How long `bundle develop --add-key` may take.
const ADD_TIME: Duration = Duration::from_secs(60);

const NAME: crate::cli::Flag = flag("name", Some("NAME"), "another machine than the SDK's own");
const SDK: crate::cli::Flag = flag("sdk", Some("VERSION"), "the SDK, if not the app's or newest");

const fn word(
    name: &'static str,
    operands: &'static str,
    brief: &'static str,
    flags: &'static [crate::cli::Flag],
    run: crate::cli::Run,
) -> Command {
    Command { name, group: None, operands, brief, help: "", flags, words: &[], run: Some(run) }
}

/// `dukovo machine`.
pub const MACHINE: Command = Command {
    name: "machine",
    group: Some(crate::cli::Group::TheKit),
    operands: "",
    brief: "test machines and Dukovo computers",
    help: "A test machine is a Dukovo in QEMU that the SDK starts. A Dukovo computer is\n\
           one you sign in to over SSH, as you do with `ssh`.",
    flags: &[],
    words: &[
        word("list", "", "the machines there are", &[], list),
        word("add", "USER@HOST [NAME]", "a Dukovo computer", &[], add),
        word(
            "start",
            "",
            "start the test machine",
            &[
                flag("headless", None, "show no window"),
                flag("memory", Some("MB"), "its memory, 4096 if not said"),
                flag("cpus", Some("N"), "its processors, 2 if not said"),
                NAME,
                SDK,
            ],
            start,
        ),
        word("stop", "", "end it; it starts again as it was made", &[NAME, SDK], stop),
        word("reset", "", "throw away what it holds and its snapshot", &[NAME, SDK], reset),
        word(
            "screen",
            "",
            "a picture of it",
            &[flag("png", Some("FILE"), "where to write the picture"), NAME, SDK],
            screen,
        ),
        word("shell", "", "a terminal on it", &[NAME, SDK], shell),
        word("remove", "NAME", "forget a machine", &[SDK], remove),
        // Not typed: what a machine without a window is watched over by.
        word("keep", "NAME", "", &[], keep),
    ],
    run: None,
};

/// `machine keep NAME`: the process that ends a machine nobody uses.
fn keep(env: &Env, given: &Given) -> Result<()> {
    let folder = given.only_operand("the machine's name")?;
    if !is_folder_name(folder) {
        return Err(no_machine(folder));
    }
    let files = Files { folder: env.home.machines().join(folder) };
    snapshot::keep(&files, snapshot::IDLE, KEEPER_LOOKS)
}

fn no_machine(name: &str) -> Error {
    Error::new(format!("there is no machine {name}"))
        .hint("`dukovo machine list` shows those there are.")
}

/// The number of the SDK that the folder `name` is of: an SDK's, or a test
/// machine's, whose own name may follow the number.
fn number_in(name: &str) -> Option<Number> {
    let mut number = name;
    loop {
        if let Ok(number) = number.parse() {
            return Some(number);
        }
        number = number.rsplit_once('-')?.0;
    }
}

/// The SDK a machine command means: `--sdk`'s, the app's here, or the newest
/// that is on this computer.
fn sdk_at_hand(env: &Env, given: &Given) -> Result<String> {
    if let Some(sdk) = given.value("sdk") {
        check_sdk(sdk)?;
        return Ok(sdk.to_string());
    }
    if let Ok(folder) = work::app_folder(env) {
        return Ok(Bundle::read(&folder)?.sdk);
    }
    let newest = |folder: PathBuf| {
        let names = std::fs::read_dir(folder).ok()?.flatten();
        let numbers = names.filter_map(|entry| number_in(entry.file_name().to_str()?));
        numbers.max().map(|number| number.to_string())
    };
    newest(env.home.sdks()).or_else(|| newest(env.home.machines())).ok_or_else(|| {
        Error::new("there is no SDK on this computer yet").hint("`--sdk 1.1` says which.")
    })
}

/// The machine a command is about.
fn wanted(env: &Env, given: &Given) -> Result<Wanted> {
    if let [first, ..] = given.operands.as_slice() {
        return Err(Error::new(format!("`{first}` is one word too many"))
            .hint("`--name NAME` says which machine."));
    }
    let name = given.value("name").map(ToString::to_string);
    if let Some(name) = &name {
        check_name(name)?;
    }
    Ok(Wanted {
        name,
        sdk: sdk_at_hand(env, given)?,
        headless: given.has("headless"),
        memory: super::memory_asked(given)?,
        cpus: super::cpus_asked(given)?,
    })
}

/// The folder of the test machine `wanted`, which must not be a computer.
fn test_files(env: &Env, wanted: &Wanted) -> Result<Files> {
    if let Some(name) = &wanted.name
        && Computers::read(env.home.config())?.find(name).is_some()
    {
        return Err(Error::new(format!("{name} is a computer, not a test machine")));
    }
    Ok(files_of(&env.home, &wanted.sdk, wanted.name.as_deref()))
}

fn called(wanted: &Wanted) -> String {
    match &wanted.name {
        None => format!("the test machine, SDK {}", wanted.sdk),
        Some(name) => format!("the test machine {name}, SDK {}", wanted.sdk),
    }
}

fn start(env: &Env, given: &Given) -> Result<()> {
    let wanted = wanted(env, given)?;
    let files = test_files(env, &wanted)?;
    let ran = files.running().map(|running| running.uuid);
    let machine = reach(env, &wanted)?;
    // A start that started nothing has said nothing yet.
    if ran.is_some() && ran == files.running().map(|running| running.uuid) {
        env.say.news(Tone::Good, "running", &called(&wanted), &[("sdk", json!(wanted.sdk))]);
    }
    env.say.lines(&format!("`dukovo machine shell` opens a terminal on {}.", machine.name()));
    Ok(())
}

fn stop(env: &Env, given: &Given) -> Result<()> {
    let wanted = wanted(env, given)?;
    let (state, text) = if snapshot::stop(&test_files(env, &wanted)?)? {
        ("stopped", called(&wanted))
    } else {
        ("stopped", format!("{}, which did not run", called(&wanted)))
    };
    env.say.news(Tone::Good, state, &text, &[("sdk", json!(wanted.sdk))]);
    Ok(())
}

fn reset(env: &Env, given: &Given) -> Result<()> {
    let wanted = wanted(env, given)?;
    let freed = snapshot::reset(&test_files(env, &wanted)?)?;
    env.say.news(
        Tone::Good,
        "reset",
        &format!("{}: {} given back", called(&wanted), size_in_words(freed)),
        &[("sdk", json!(wanted.sdk)), ("bytes", json!(freed))],
    );
    Ok(())
}

fn screen(env: &Env, given: &Given) -> Result<()> {
    let wanted = wanted(env, given)?;
    if let Some(name) = &wanted.name
        && Computers::read(env.home.config())?.find(name).is_some()
    {
        return Err(Error::new("a picture of a Dukovo computer's screen cannot be taken yet"));
    }
    let to = env.here.join(given.value("png").unwrap_or("screen.png"));
    snapshot::screen(&test_files(env, &wanted)?, &to)?;
    let shown = to.display().to_string();
    env.say.news(Tone::Good, "saved", &shown, &[("file", json!(shown))]);
    Ok(())
}

fn shell(env: &Env, given: &Given) -> Result<()> {
    let mut wanted = wanted(env, given)?;
    // A machine that runs is taken as it is, with a window or without one.
    let running = files_of(&env.home, &wanted.sdk, wanted.name.as_deref()).running();
    wanted.headless = running.is_some_and(|running| running.headless);
    let machine: Reached = reach(env, &wanted)?;
    let code = terminal::shell(&machine.client)?;
    if code == 0 {
        return Ok(());
    }
    Err(Error::new(format!("the shell ended with {code}")))
}

fn add(env: &Env, given: &Given) -> Result<()> {
    let (address, name) = match given.operands.as_slice() {
        [address] => (address, None),
        [address, name] => (address, Some(name)),
        [] => return Err(Error::new("USER@HOST is missing")),
        [_, _, more, ..] => return Err(Error::new(format!("`{more}` is one word too many"))),
    };
    let target = Target::parse(address)?;
    let name = name.cloned().unwrap_or_else(|| default_name(&target.host));
    check_name(&name)?;
    let config = env.home.config();
    check_free(config, &name, &target)?;
    // The key is read before anything is asked of the person.
    let key = developer_key(env)?;
    let machine = Reached { client: connect(&target)?, name: target.address(), test: None };
    let sdk = sdk_at_hand(env, given).unwrap_or_else(|_| "0".to_string());
    keep_computer(env.say, config, &name, &machine, &sdk, &key)
}

/// That `name` is not another computer's.
fn check_free(config: &Path, name: &str, target: &Target) -> Result<()> {
    if let Some(other) = Computers::read(config)?.find(name)
        && other.address != target.address()
    {
        return Err(Error::new(format!("{name} is {} already", other.address))
            .hint("Give this one another name: `dukovo machine add USER@HOST NAME`."));
    }
    Ok(())
}

/// What `machine add` does once it is signed in: checks the version there,
/// asks whether apps signed here may run there, and keeps the name.
fn keep_computer(
    say: Say,
    config: &Path,
    name: &str,
    machine: &Reached,
    sdk: &str,
    key: &str,
) -> Result<()> {
    let version = check_release(&release_of(machine)?, sdk, &machine.name)?;
    let agreed = say.agree("May apps signed on this computer run there as your own?")?;
    if agreed {
        add_key(machine, key)?;
    }
    let mut computers = Computers::read(config)?;
    computers.machines.insert(name.to_string(), Computer { address: machine.name.clone() });
    computers.write(config)?;
    say.news(
        Tone::Good,
        "added",
        &format!("{name}, {}, Dukovo {version}", machine.name),
        &[("name", json!(name)), ("address", json!(machine.name)), ("key", json!(agreed))],
    );
    if !agreed {
        say.lines("Apps cannot run there until you add it again and agree.");
    }
    Ok(())
}

/// Has the machine run apps signed with `key`.
fn add_key(machine: &Reached, key: &str) -> Result<()> {
    let words = ["bundle", "develop", "--add-key"].map(String::from);
    let input = format!("{}\n", key.trim_end());
    let output = machine.client.capture(&words, input.as_bytes(), ADD_TIME)?;
    if output.code == 0 {
        return Ok(());
    }
    let said: String = String::from_utf8_lossy(&output.err)
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(500)
        .collect();
    Err(Error::new(format!("`{}` on {} failed: {}", quoted(&words), machine.name, said.trim())))
}

/// A name for the computer at `host`: its first label, or the whole address
/// of one that is given by numbers.
fn default_name(host: &str) -> String {
    let numbers = host.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ':');
    let name = if numbers { host } else { host.split('.').next().unwrap_or(host) };
    let name: String = name.chars().map(|c| if c == ':' { '-' } else { c }).collect();
    name.chars().take(super::NAME_MAX).collect()
}

fn remove(env: &Env, given: &Given) -> Result<()> {
    let name = given.only_operand("NAME")?;
    if !is_folder_name(name) {
        return Err(no_machine(name));
    }
    let mut computers = Computers::read(env.home.config())?;
    if computers.machines.remove(name).is_some() {
        computers.write(env.home.config())?;
        env.say.news(Tone::Good, "removed", name, &[("name", json!(name))]);
        env.say.lines(
            "That computer still runs apps signed here. Settings there, For developers, \
             removes this computer's key.",
        );
        return Ok(());
    }
    // A test machine, by its folder's name or by the name `--name` gave it.
    let folder = env.home.machines().join(name);
    let files = if folder.is_dir() {
        Files { folder }
    } else {
        files_of(&env.home, &sdk_at_hand(env, given)?, Some(name))
    };
    if !files.folder.is_dir() {
        return Err(no_machine(name));
    }
    let freed = snapshot::remove(&files)?;
    env.say.news(
        Tone::Good,
        "removed",
        &format!("the test machine {name}: {} given back", size_in_words(freed)),
        &[("name", json!(name)), ("bytes", json!(freed))],
    );
    Ok(())
}

/// The folders of the test machines, in the order of their names.
fn test_machines(env: &Env) -> Result<Vec<String>> {
    let folder = env.home.machines();
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).context(|| format!("reading {}", folder.display())),
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_folder_name(name))
        .take(LISTED_MAX)
        .collect();
    names.sort();
    Ok(names)
}

fn list(env: &Env, given: &Given) -> Result<()> {
    if let [first, ..] = given.operands.as_slice() {
        return Err(Error::new(format!("`{first}` is one word too many")));
    }
    let tests = test_machines(env)?;
    let computers = Computers::read(env.home.config())?;
    for folder in &tests {
        let files = Files { folder: env.home.machines().join(folder) };
        let state = match snapshot::state(&files) {
            State::Running => "running",
            State::Stopped => "stopped",
            State::Busy => "busy",
        };
        let size = files.size();
        env.say.lines(&format!(
            "  {:<26}{:<10}{}",
            format!("test machine {folder}"),
            state,
            size_in_words(size)
        ));
        env.say.object(&json!({
            "kind": "machine", "name": folder, "test": true, "state": state, "bytes": size,
        }));
    }
    for (name, computer) in &computers.machines {
        env.say.lines(&format!("  {name:<26}{}", computer.address));
        env.say.object(&json!({
            "kind": "machine", "name": name, "test": false, "address": computer.address,
        }));
    }
    if tests.is_empty() && computers.machines.is_empty() {
        env.say.lines("No machine yet. The first run makes the test machine.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::testing::{Folder, Server, client_of};
    use crate::say::Form;

    static TABLE: [Command; 1] = [MACHINE];

    #[test]
    fn a_computer_that_is_added_gets_the_key_and_its_name_is_kept() {
        let folder = Folder::new("add");
        let server = Server::start(folder.path().join("guest"));
        server.put("etc/os-release", "ID=dukovo\nVERSION_ID=\"1.1.0\"\n");
        let client = client_of(&server, &folder);
        let machine = Reached { client, name: "alex@desk".into(), test: None };
        let say = Say::new(Form::Quiet, true);
        let config = folder.path().join("config");
        let env = Env {
            say,
            home: crate::home::Home::in_folder(&folder.path().join("home")),
            here: folder.path().to_path_buf(),
            package: None,
            confined: None,
        };
        let public = crate::key::get(&env).unwrap().public.encoded();
        // With this computer's name, by which its key is told from another's.
        let key = super::super::key_of(&public, Some("laptop.local"));
        keep_computer(say, &config, "desk", &machine, "1.1", &key).unwrap();
        let sent = format!("bundle develop --add-key <untrusted comment: laptop\n{public}\n");
        assert_eq!(server.commands(), [sent]);
        assert_eq!(Computers::read(&config).unwrap().find("desk").unwrap().address, "alex@desk");

        let other = Target::parse("eve@desk").unwrap();
        assert!(check_free(&config, "desk", &other).unwrap_err().message.contains("already"));
        check_free(&config, "desk", &Target::parse("alex@desk").unwrap()).unwrap();
        let older = keep_computer(say, &config, "desk", &machine, "1.2", "K");
        assert!(older.unwrap_err().message.contains("older than SDK 1.2"));
        assert_eq!(server.commands().len(), 1, "an older computer gets no key");
    }

    #[test]
    fn a_computer_is_named_by_its_first_label_or_its_whole_number() {
        assert_eq!(default_name("desk.local"), "desk");
        assert_eq!(default_name("192.168.1.20"), "192.168.1.20");
        assert_eq!(default_name("fe80::1"), "fe80--1");
        assert_eq!(default_name(&"a".repeat(60)).len(), super::super::NAME_MAX);
        for name in ["desk", "192.168.1.20", "fe80--1"] {
            check_name(name).unwrap();
        }
        for name in ["", "-a", ".a", "a/b", "a b", "../x"] {
            assert!(check_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn the_newest_sdk_is_found_by_its_whole_number() {
        let number = |name| number_in(name).map(|number| number.to_string());
        assert_eq!(number("1.2-beta.1").as_deref(), Some("1.2-beta.1"));
        assert_eq!(number("1.1-two").as_deref(), Some("1.1"));
        assert_eq!(number("1.2-beta.1-two-a").as_deref(), Some("1.2-beta.1"));
        assert_eq!(number("lost"), None);
        assert!(number_in("1.2") > number_in("1.2-beta.3"));
        assert!(number_in("1.10") > number_in("1.9"));
    }

    #[test]
    fn a_name_that_is_no_machines_is_shown_the_list() {
        let folder = Folder::new("names");
        let env = Env {
            say: Say::new(Form::Quiet, true),
            home: crate::home::Home::in_folder(folder.path()),
            here: folder.path().to_path_buf(),
            package: None,
            confined: None,
        };
        let long = snapshot::folder_name("1.2-beta.1", Some(&"n".repeat(24)));
        std::fs::create_dir_all(env.home.machines().join(&long)).unwrap();
        assert_eq!(test_machines(&env).unwrap(), std::slice::from_ref(&long));
        let given = |name: &str| {
            crate::cli::read(&TABLE, &["machine", "remove", name].map(String::from)).unwrap().1
        };
        keep(&env, &given(&long)).unwrap();
        remove(&env, &given(&long)).unwrap();
        assert!(test_machines(&env).unwrap().is_empty());
        for name in ["../1.1", "a b"] {
            assert!(remove(&env, &given(name)).unwrap_err().hint.unwrap().contains("list"));
        }
    }

    #[test]
    fn the_commands_of_machine_read_as_typed() {
        let line = |text: &str| -> Vec<String> {
            text.split_whitespace().map(ToString::to_string).collect()
        };
        let (path, given) =
            crate::cli::read(&TABLE, &line("machine start --headless --memory 2048 --name two"))
                .unwrap();
        assert_eq!(path.last().unwrap().name, "start");
        assert_eq!((given.value("memory"), given.value("name")), (Some("2048"), Some("two")));
        let (path, given) = crate::cli::read(&TABLE, &line("machine keep 1.1-two")).unwrap();
        assert_eq!((path.len(), given.operands), (2, vec!["1.1-two".into()]));
    }
}
