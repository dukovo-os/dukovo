// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo sdk`: the SDKs on this computer and those there are (dukovo(1),
//! dukovo-sdk(7)).

use std::collections::BTreeSet;
use std::path::PathBuf;

use app_build::bundle;
use app_build::kit::Kit;
use app_build::{Context, Error, Result, toolchain};
use sdk_index::{Channel, Number};
use serde_json::json;
use toml_edit::{DocumentMut, Item, value};

use super::config;
use super::outside::Outside;
use super::{Fresh, Part, bring_with, index, nightlies, rustup, store, update};
use crate::Env;
use crate::cli::{Command, Given, Group, flag};
use crate::machine;
use crate::outside;
use crate::permissions;
use crate::project::init::with_line_ends_of;
use crate::say::{Tone, size_in_words};
use crate::work;

/// `dukovo sdk`.
pub const SDK: Command = Command {
    name: "sdk",
    group: Some(Group::TheKit),
    operands: "",
    brief: "versions of the SDK",
    help: "An SDK belongs to one release of Dukovo and has its number. dukovo-sdk(7)\n\
           says what it is and where it is kept.",
    flags: &[],
    words: &[
        word("list", "", "the SDKs here and those there are", "", &[], list),
        word(
            "install",
            "[NUMBER]",
            "fetch one, or bring it up to date",
            "Without a number, the newest of the releases you follow. The test machine comes\n\
             with the first run that needs it.",
            &[flag(
                "machine",
                None,
                "fetch the test machine now, as for a computer without a network",
            )],
            install,
        ),
        word(
            "use",
            "NUMBER|beta",
            "the SDK this app, or a new one, takes",
            "In an app's folder it changes `sdk` in bundle.toml. `beta` also follows the\n\
             beta releases of Dukovo.",
            &[],
            use_sdk,
        ),
        word(
            "remove",
            "NUMBER|--all",
            "take one away, or with --all every one",
            "Projects and your key stay.",
            &[flag("all", None, "every SDK, toolchain and test machine dukovo made")],
            remove,
        ),
        word("update", "", "replace this program with a newer one", "", &[], update_program),
    ],
    run: None,
};

const fn word(
    name: &'static str,
    operands: &'static str,
    brief: &'static str,
    help: &'static str,
    flags: &'static [crate::cli::Flag],
    run: crate::cli::Run,
) -> Command {
    Command { name, group: None, operands, brief, help, flags, words: &[], run: Some(run) }
}

fn no_operand(given: &Given) -> Result<()> {
    match given.operands.first() {
        Some(word) => Err(Error::new(format!("`{word}` is one word too many"))),
        None => Ok(()),
    }
}

fn number(text: &str) -> Result<Number> {
    text.parse().map_err(|why| Error::new(format!("`{text}`: {why}")))
}

/// An SDK of which something is on this computer.
struct Here {
    number: Number,
    parts: Vec<Part>,
    bytes: u64,
}

/// The SDKs of which a package is whole, oldest first.
fn installed(env: &Env) -> Vec<Here> {
    let mut found: Vec<Here> = store::folders(&env.home.sdks())
        .iter()
        .filter_map(|name| {
            let number: Number = name.parse().ok()?;
            let folder = env.home.sdk(name);
            let parts: Vec<Part> = Part::ALL
                .into_iter()
                .filter(|part| store::whole(&folder.join(part.name())).is_some())
                .collect();
            let bytes = store::size(&folder);
            (!parts.is_empty()).then_some(Here { number, parts, bytes })
        })
        .collect();
    found.sort_by_key(|here| here.number);
    found
}

fn list(env: &Env, given: &Given) -> Result<()> {
    no_operand(given)?;
    list_on(env, &Outside::here())
}

pub(super) fn list_on(env: &Env, outside: &Outside) -> Result<()> {
    let choices = config::read(env)?;
    let here = installed(env);
    // What is here is listed with no network too.
    let index = index::open(env, outside)
        .inspect_err(|why| {
            env.say.news(Tone::Notice, "note", &why.message, &[]);
        })
        .ok();
    let offered = index.as_ref().map_or_default(index::Index::sdks);
    let numbers: BTreeSet<Number> =
        here.iter().map(|sdk| sdk.number).chain(offered.iter().copied()).collect();
    let newest = offered.iter().rev().find(|number| number.beta.is_none());
    let chosen = super::chosen(env)?;
    if numbers.is_empty() {
        env.say.lines("No SDK is here, and none is offered.");
    }
    for number in numbers {
        let found = here.iter().find(|sdk| sdk.number == number);
        let state = if found.is_some() { "installed" } else { "not here" };
        let mut notes = Vec::new();
        if number.beta.is_some() {
            notes.push("beta".to_string());
        }
        if Some(&number) == newest {
            notes.push("newest".to_string());
        }
        if number.to_string() == chosen {
            notes.push("yours".to_string());
        }
        if let Some(sdk) = found {
            let parts: Vec<&str> = sdk.parts.iter().map(|part| part.name()).collect();
            notes.push(format!("{}, {}", parts.join(" "), size_in_words(sdk.bytes)));
        }
        env.say.lines(format!("  {number:<14}{state:<11}{}", notes.join("; ")).trim_end());
        env.say.object(&json!({
            "kind": "sdk",
            "sdk": number.to_string(),
            "installed": found.map_or_default(|sdk| {
                sdk.parts.iter().map(|part| part.name()).collect::<Vec<_>>()
            }),
            "bytes": found.map(|sdk| sdk.bytes),
            "offered": offered.contains(&number),
            "beta": number.beta.is_some(),
            "chosen": number.to_string() == chosen,
        }));
    }
    let newer = index.as_ref().and_then(|index| update::newer(index, outside, choices.channel));
    if let Some(offer) = newer {
        env.say.news(
            Tone::Notice,
            "note",
            &format!("dukovo {} is there: dukovo sdk update", offer.about.version),
            &[("version", offer.about.version.as_str().into())],
        );
    }
    Ok(())
}

fn install(env: &Env, given: &Given) -> Result<()> {
    let named = match given.operands.as_slice() {
        [] => None,
        _ => Some(number(given.only_operand("a number")?)?),
    };
    install_on(env, &Outside::here(), named, given.has("machine"))
}

pub(super) fn install_on(
    env: &Env,
    outside: &Outside,
    named: Option<Number>,
    with_machine: bool,
) -> Result<()> {
    let choices = config::read(env)?;
    let read = index::open(env, outside)?;
    let follows = |number: &Number| choices.channel == Channel::Beta || number.beta.is_none();
    let sdk = match named {
        Some(number) => number,
        None => read
            .sdks()
            .into_iter()
            .rfind(follows)
            .ok_or_else(|| Error::new("the index offers no SDK"))?,
    };
    let mut parts = vec![Part::Rust, Part::Dev];
    if with_machine
        || store::whole(&env.home.sdk(&sdk.to_string()).join(Part::Machine.name())).is_some()
    {
        parts.push(Part::Machine);
    }
    bring_with(env, outside, sdk, &parts, Fresh::Yes, Some(read))?;
    env.say.done("done", &format!("SDK {sdk} is here and up to date"));
    Ok(())
}

fn use_sdk(env: &Env, given: &Given) -> Result<()> {
    use_on(env, &Outside::here(), given.only_operand("a number, or `beta`,")?)
}

pub(super) fn use_on(env: &Env, outside: &Outside, word: &str) -> Result<()> {
    let mut choices = config::read(env)?;
    let sdk = if word == "beta" {
        choices.channel = Channel::Beta;
        let offered = index::open(env, outside)?.sdks();
        *offered.last().ok_or_else(|| Error::new("the index offers no SDK"))?
    } else {
        let sdk = number(word)?;
        let here = installed(env).iter().any(|found| found.number == sdk);
        if !here && !index::open(env, outside)?.sdks().contains(&sdk) {
            return Err(Error::new(format!("there is no SDK {sdk}"))
                .hint("`dukovo sdk list` shows those there are."));
        }
        choices.channel = sdk.channel();
        sdk
    };
    let text = match work::app_folder(env) {
        Ok(folder) => {
            set_in_bundle(&folder.join(bundle::FILE), sdk)?;
            format!("this app builds with SDK {sdk}")
        }
        Err(_) => {
            choices.sdk = Some(sdk);
            format!("`dukovo new` takes SDK {sdk}")
        }
    };
    config::write(env, &choices)?;
    env.say.news(Tone::Good, "done", &text, &[("sdk", sdk.to_string().into())]);
    Ok(())
}

/// Sets `sdk` in the `bundle.toml` at `path`, whose comments and order
/// stay.
fn set_in_bundle(path: &std::path::Path, sdk: Number) -> Result<()> {
    let text = outside::read(path, permissions::BUNDLE_MOST)?;
    let mut document: DocumentMut =
        text.parse().map_err(|why| Error::new(format!("{}: {why}", path.display())))?;
    let mut new = value(sdk.to_string());
    // The line's comment is the value's.
    if let (Some(old), Item::Value(new)) = (document.get("sdk").and_then(Item::as_value), &mut new)
    {
        *new.decor_mut() = old.decor().clone();
    }
    document["sdk"] = new;
    outside::replace(path, with_line_ends_of(&text, document.to_string()).as_bytes())
}

fn remove(env: &Env, given: &Given) -> Result<()> {
    let outside = Outside::here();
    if given.has("all") {
        no_operand(given)?;
        remove_all(env, &outside)
    } else {
        remove_one(env, &outside, number(given.only_operand("a number, or `--all`,")?)?)
    }
}

/// The folders of the test machines of the SDK `sdk`: `1.1`, and `1.1-NAME`
/// for one with a name.
fn machines_of(env: &Env, sdk: Number) -> Vec<PathBuf> {
    let number = sdk.to_string();
    store::folders(&env.home.machines())
        .into_iter()
        .filter(|name| match name.strip_prefix(&number) {
            Some("") => true,
            // `1.2-beta.1` is another SDK, not a machine of 1.2.
            Some(rest) => rest.starts_with('-') && !rest.starts_with("-beta."),
            None => false,
        })
        .map(|name| env.home.machines().join(name))
        .collect()
}

/// The nightly the `rust` package of `sdk` takes.
fn nightly_of(env: &Env, sdk: Number) -> Option<String> {
    let kit = Kit::open(&env.home.sdk(&sdk.to_string()).join(Part::Rust.name())).ok()?;
    rustup::check_name(&kit.about.rust).ok()?;
    Some(kit.about.rust)
}

/// Asks before the test machines of `sdk` go with it, saying their room.
fn agree_to_machines(env: &Env, sdk: Number) -> Result<()> {
    let machines = machines_of(env, sdk);
    if machines.is_empty() {
        return Ok(());
    }
    let room = machines.iter().map(|folder| machine::room_of_test_machine(folder)).sum();
    let what = if machines.len() == 1 { "test machine" } else { "test machines" };
    let question = format!("Remove SDK {sdk} and its {what}, which take {}?", size_in_words(room));
    if !env.say.agree(&question)? {
        return Err(Error::new("nothing was removed"));
    }
    Ok(())
}

/// Takes away the SDK `sdk` with its toolchain and test machines, and gives
/// the bytes that are free again. The toolchain's files are links, which
/// take no room of their own.
fn take_away(env: &Env, outside: &Outside, sdk: Number) -> Result<u64> {
    let mut bytes = 0;
    let name = toolchain::name(&sdk.to_string());
    let made = env.home.toolchains().join(&name);
    if made.exists() {
        // A link of rustup's to a folder that is about to go. With no
        // rustup there is no link either.
        if let Err(why) = rustup::uninstall(&outside.rustup, &name) {
            env.say.news(Tone::Notice, "note", &why.message, &[]);
        }
        store::remove(&made)?;
    }
    for folder in machines_of(env, sdk) {
        bytes += store::size(&folder);
        // A machine that runs is ended first.
        machine::remove_test_machine(&folder)?;
    }
    let folder = env.home.sdk(&sdk.to_string());
    bytes += store::size(&folder);
    for part in Part::ALL {
        store::remove_package(&folder.join(part.name()))?;
    }
    store::remove(&folder)?;
    Ok(bytes)
}

/// Offers to take away the nightlies `dukovo` had rustup install that no
/// SDK here takes now. One the person had before is never offered.
fn offer_nightlies(env: &Env, outside: &Outside, gone: &[String]) -> Result<()> {
    let used: Vec<String> =
        installed(env).iter().filter_map(|sdk| nightly_of(env, sdk.number)).collect();
    for channel in gone.iter().collect::<BTreeSet<_>>() {
        let note = nightlies(env).join(channel);
        if used.contains(channel) || !note.is_file() {
            continue;
        }
        let question = format!("Also remove Rust {channel}, which dukovo had rustup install?");
        // With nobody to ask, it stays.
        if env.say.agree(&question).unwrap_or(false) {
            rustup::uninstall(&outside.rustup, channel)?;
            env.say.done("removed", &format!("Rust {channel}"));
            std::fs::remove_file(&note).context(|| format!("removing {}", note.display()))?;
        } else {
            env.say.lines(&format!(
                "Rust {channel} stays. `rustup toolchain uninstall {channel}` removes it."
            ));
        }
    }
    Ok(())
}

fn waiting(env: &Env) -> impl FnOnce() + '_ {
    || env.say.news(Tone::Notice, "waiting", "another dukovo is at work", &[])
}

pub(super) fn remove_one(env: &Env, outside: &Outside, sdk: Number) -> Result<()> {
    let _lock = store::lock(env.home.data(), waiting(env))?;
    if !env.home.sdk(&sdk.to_string()).is_dir() {
        return Err(Error::new(format!("SDK {sdk} is not on this computer"))
            .hint("`dukovo sdk list` shows what is."));
    }
    agree_to_machines(env, sdk)?;
    let nightly = nightly_of(env, sdk);
    let bytes = take_away(env, outside, sdk)?;
    env.say.news(
        Tone::Good,
        "removed",
        &format!("SDK {sdk}, {} of room", size_in_words(bytes)),
        &[("sdk", sdk.to_string().into()), ("bytes", bytes.into())],
    );
    offer_nightlies(env, outside, nightly.as_slice())
}

pub(super) fn remove_all(env: &Env, outside: &Outside) -> Result<()> {
    let _lock = store::lock(env.home.data(), waiting(env))?;
    let sdks: Vec<Number> =
        store::folders(&env.home.sdks()).iter().filter_map(|name| name.parse().ok()).collect();
    let data = env.home.data();
    let others = [
        env.home.sdks(),
        env.home.toolchains(),
        env.home.machines(),
        data.join(super::windows::WINDOWS),
        data.join("downloads"),
        data.join("index"),
    ];
    // The toolchains' files are links.
    let bytes: u64 = others
        .iter()
        .filter(|folder| **folder != env.home.toolchains())
        .map(|folder| store::size(folder))
        .sum();
    if others.iter().all(|folder| !folder.exists()) {
        env.say.done("done", "there is nothing of the SDK to remove");
        return Ok(());
    }
    let size = size_in_words(bytes);
    env.say.lines(&format!(
        "Every SDK, toolchain and test machine dukovo made is removed: {size}.\n\
         Your projects and your key stay."
    ));
    if !env.say.agree("Remove them?")? {
        return Err(Error::new("nothing was removed"));
    }
    let gone: Vec<String> = sdks.iter().filter_map(|sdk| nightly_of(env, *sdk)).collect();
    let installed_by_us = store::files(&nightlies(env));
    for sdk in sdks {
        take_away(env, outside, sdk)?;
    }
    // Those of an SDK that went before still run, perhaps.
    for name in store::folders(&env.home.machines()) {
        machine::remove_test_machine(&env.home.machines().join(name))?;
    }
    for folder in &others {
        store::remove(folder)?;
    }
    env.say.news(
        Tone::Good,
        "removed",
        &format!("the SDK, {size} of room"),
        &[("bytes", bytes.into())],
    );
    let gone: Vec<String> = gone.into_iter().chain(installed_by_us).collect();
    offer_nightlies(env, outside, &gone)
}

fn update_program(env: &Env, given: &Given) -> Result<()> {
    no_operand(given)?;
    update::update(env, &Outside::here())
}
