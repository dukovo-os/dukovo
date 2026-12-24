// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An SDK's packages: fetched when they are first needed, from a signed
//! index, after asking once (ADR 1240).
//!
//! [`need`] is what every command that builds starts from. The [`index`] is
//! a TUF repository; a file of it is [`download`]ed, checked, and
//! [`unpack`]ed beside its place and moved there whole ([`store`]). The
//! `rust` package takes a nightly of Rust's, which [`rustup`] brings.
//! [`commands`] is `dukovo sdk`, and [`update`] what replaces the program
//! itself.
//!
//! In the data folder of [`crate::home::Home`]:
//!
//! | Below it | What it holds |
//! |---|---|
//! | `sdk/1.1/rust/` | A package, with the file that says it is whole |
//! | `downloads/` | What was fetched of a file that is not unpacked yet |
//! | `index/` | What was trusted of an index, for each first root |
//! | `nightlies/` | The nightlies `dukovo` had rustup install |
//! | `lock` | Held by the `dukovo` that fetches, removes or makes a toolchain |

mod commands;
mod config;
mod download;
mod index;
mod outside;
mod rustup;
mod store;
mod unpack;
mod update;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use app_build::kit::{self, Kit};
use app_build::{Context, Error, Result, toolchain};
use sdk_index::{Number, Package};
use serde_json::{Value, json};

use self::index::{Index, Offer};
use self::outside::Outside;
use self::rustup::State;
use crate::Env;
use crate::say::{Tone, size_in_words};

pub use self::commands::SDK;
pub use self::outside::program;

/// A part of an SDK that is fetched by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// What a Rust app is built with, and the nightly it takes.
    Rust,
    /// Icons, fonts and pages for the developer's own computer.
    Dev,
    /// The disk image of the test machine.
    Machine,
}

impl Part {
    /// Every part.
    const ALL: [Part; 3] = [Part::Rust, Part::Dev, Part::Machine];

    /// The name of its package and of its folder.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Part::Rust => "rust",
            Part::Dev => kit::DEV,
            Part::Machine => "machine",
        }
    }

    /// What people call it.
    const fn words(self) -> &'static str {
        match self {
            Part::Rust => "Dukovo's libraries for Rust",
            Part::Dev => "Icons, fonts and pages",
            Part::Machine => "The test machine",
        }
    }
}

/// Sees to it that `parts` of the SDK `sdk` are on this computer, and gives
/// the SDK's folder, which has a folder for each part by its name. What is
/// missing is said with its size and place, asked for once, fetched and
/// checked.
///
/// # Errors
///
/// If the person says no, or something cannot be fetched or does not match.
pub fn need(env: &Env, sdk: &str, parts: &[Part]) -> Result<PathBuf> {
    let number: Number =
        sdk.parse().map_err(|why| Error::new(format!("`sdk = \"{sdk}\"`: {why}")))?;
    bring(env, &Outside::here(), number, parts)
}

/// That the SDK `sdk` lacks something, which is not fetched or made for a
/// client: the person decides what comes onto the computer.
fn not_here(sdk: Number) -> Error {
    Error::new(format!("the SDK {sdk} is not whole on this computer, and a client fetches nothing"))
        .hint(format!(
            "Type `dukovo sdk install {sdk}` in a terminal, and `dukovo build` in the app's folder."
        ))
}

/// Makes the toolchain of `kit` with `program` as its compiler of C, and has
/// `rustup` know it, unless both are so. Gives its folder. Of several
/// `dukovo` at once one does it, and the others wait.
///
/// # Errors
///
/// If the nightly of `kit` is not installed, or the toolchain cannot be made
/// or told.
pub fn make_toolchain(env: &Env, rustup: &Path, kit: &Kit, program: &Path) -> Result<PathBuf> {
    let name = toolchain::name(&kit.about.sdk);
    let made = env.home.toolchains().join(&name);
    let is_made = || toolchain::is_made(kit, program, &made);
    let is_told = || toolchain::is_told(rustup, &name, &made);
    if is_made() && is_told() {
        return Ok(made);
    }
    if env.confined.is_some() {
        let sdk: Result<Number> = kit.about.sdk.parse().map_err(|why| Error::new(format!("{why}")));
        return Err(not_here(sdk?));
    }
    let _lock = store::lock(env.home.data(), || {
        env.say.news(Tone::Notice, "waiting", "another dukovo is at work", &[]);
    })?;
    // The one that was waited for may have done it.
    if !is_made() {
        let rust = toolchain::folder_of(rustup, &kit.about.rust)?
            .ok_or_else(|| Error::new(format!("Rust {} is not installed", kit.about.rust)))?;
        toolchain::make(kit, &rust, program, &made)?;
    }
    if !is_told() {
        toolchain::tell_rustup(rustup, &name, &made)?;
    }
    Ok(made)
}

/// The number of the SDK a new project takes: the one the person chose
/// with `dukovo sdk use`, or this `dukovo`'s own release's.
///
/// # Errors
///
/// If the file of the choices cannot be read.
pub fn chosen(env: &Env) -> Result<String> {
    Ok(config::read(env)?.sdk.map_or_else(own_number, |number| number.to_string()))
}

/// The numbers of the SDKs the index offers, oldest first, or nothing when
/// it cannot be read, as without a network.
#[must_use]
pub fn offered(env: &Env) -> Option<Vec<Number>> {
    index::open(env, &Outside::here()).ok().map(|index| index.sdks())
}

/// Whether the package in `folder` is there, with nothing of it missing.
#[must_use]
pub fn is_whole(folder: &Path) -> bool {
    store::whole(folder).is_some()
}

/// The number of the SDK of this `dukovo`'s release: its first two.
fn own_number() -> String {
    env!("CARGO_PKG_VERSION").splitn(3, '.').take(2).collect::<Vec<_>>().join(".")
}

/// Whether a package that is here is fetched again when the index has
/// another of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fresh {
    /// What is here will do, and no index is read for it.
    No,
    /// The index says which is the newest.
    Yes,
}

/// The nightly a `rust` package takes, when rustup has something to do.
struct Nightly {
    channel: String,
    state: State,
    download: u64,
}

/// What is not on this computer.
struct Lacking<'a> {
    packages: Vec<(Part, &'a Offer<Package>)>,
    nightly: Option<Nightly>,
}

/// The parts of `parts`, in their order and each once, that are not whole
/// in `folder`.
fn missing(folder: &Path, parts: &[Part]) -> Vec<Part> {
    let mut missing: Vec<Part> = parts.to_vec();
    missing.sort();
    missing.dedup();
    missing.retain(|part| store::whole(&folder.join(part.name())).is_none());
    missing
}

/// The nightly that the `rust` package in `folder` takes and rustup lacks,
/// if the SDK's toolchain is not made of it already: it has the nightly's
/// files itself then.
fn installed_nightly(
    env: &Env,
    outside: &Outside,
    sdk: Number,
    folder: &Path,
) -> Result<Option<Nightly>> {
    let kit = Kit::open(&folder.join(Part::Rust.name()))?;
    let made = env.home.toolchains().join(toolchain::name(&sdk.to_string()));
    if toolchain::is_made(&kit, &outside.program, &made) {
        return Ok(None);
    }
    nightly(outside, kit.about.rust, rustup::DOWNLOAD)
}

fn nightly(outside: &Outside, channel: String, download: u64) -> Result<Option<Nightly>> {
    rustup::check_name(&channel)?;
    let state = rustup::state(&outside.rustup, &channel)?;
    Ok((state != State::Ready).then_some(Nightly { channel, state, download }))
}

/// [`need`], on the computer `outside`.
fn bring(env: &Env, outside: &Outside, sdk: Number, parts: &[Part]) -> Result<PathBuf> {
    bring_with(env, outside, sdk, parts, Fresh::No, None)
}

/// [`bring`], fetching again what the index has another of when `fresh`
/// says so, with the index in `known` if the caller has read it.
fn bring_with(
    env: &Env,
    outside: &Outside,
    sdk: Number,
    parts: &[Part],
    fresh: Fresh,
    known: Option<Index>,
) -> Result<PathBuf> {
    let folder = env.home.sdk(&sdk.to_string());
    if fresh == Fresh::No && missing(&folder, parts).is_empty() {
        let whole_rust = parts.contains(&Part::Rust);
        if !whole_rust || installed_nightly(env, outside, sdk, &folder)?.is_none() {
            return Ok(folder);
        }
    }
    if env.confined.is_some() {
        return Err(not_here(sdk));
    }
    let _lock = store::lock(env.home.data(), || {
        env.say.news(
            Tone::Notice,
            "waiting",
            "another dukovo is fetching; this one goes on after it",
            &[],
        );
    })?;
    // What the one before fetched is here now.
    let absent = missing(&folder, parts);
    let read = match known {
        Some(index) => index,
        None if fresh == Fresh::Yes || !absent.is_empty() => index::open(env, outside)?,
        None => Index::default(),
    };
    let lacking = lacking(env, outside, sdk, parts, fresh, &read)?;
    if lacking.packages.is_empty() && lacking.nightly.is_none() {
        return Ok(folder);
    }
    check_room(env, outside, &lacking)?;
    say_lacking(env, sdk, &folder, &lacking);
    let question = match (lacking.packages.len(), &lacking.nightly) {
        (1, None) | (0, Some(_)) => "Fetch it?",
        _ => "Fetch them?",
    };
    if !env.say.agree(question)? {
        return Err(Error::new("nothing was fetched"));
    }
    for (part, offer) in &lacking.packages {
        package(env, &folder, *part, offer)?;
    }
    if let Some(nightly) = &lacking.nightly {
        rustup::install(&outside.rustup, &nightly.channel, &nightly.state)?;
        if nightly.state == State::Missing {
            remember(env, &nightly.channel)?;
        }
        env.say.news(
            Tone::Good,
            "done",
            &format!("Rust {}", nightly.channel),
            &[("rust", nightly.channel.as_str().into())],
        );
    }
    Ok(folder)
}

fn lacking<'a>(
    env: &Env,
    outside: &Outside,
    sdk: Number,
    parts: &[Part],
    fresh: Fresh,
    index: &'a Index,
) -> Result<Lacking<'a>> {
    let folder = env.home.sdk(&sdk.to_string());
    let absent = missing(&folder, parts);
    let mut packages = Vec::new();
    for part in Part::ALL.into_iter().filter(|part| parts.contains(part)) {
        let here = store::whole(&folder.join(part.name()));
        if here.is_some() && fresh == Fresh::No {
            continue;
        }
        let offer = match index.package(sdk, part.name(), outside.version) {
            Ok(offer) => offer,
            // A part that is here and that the index no longer offers stays.
            Err(_) if !absent.contains(&part) => continue,
            Err(why) => return Err(why),
        };
        if here.as_ref() != Some(&offer.sha256) {
            packages.push((part, offer));
        }
    }
    let new_rust = packages.iter().find(|(part, _)| *part == Part::Rust);
    let nightly = match new_rust.and_then(|(_, offer)| offer.about.rust.as_ref()) {
        Some(rust) => nightly(outside, rust.channel.clone(), rust.download)?,
        None if parts.contains(&Part::Rust) && !absent.contains(&Part::Rust) => {
            installed_nightly(env, outside, sdk, &folder)?
        }
        None => None,
    };
    Ok(Lacking { packages, nightly })
}

/// Whether the disks have room for what is lacking: said before anything is
/// fetched.
fn check_room(env: &Env, outside: &Outside, lacking: &Lacking<'_>) -> Result<()> {
    let data = env.home.data();
    let downloads = data.join("downloads");
    let ours: u64 = lacking
        .packages
        .iter()
        .map(|(_, offer)| {
            let partial = downloads.join(format!("{}.partial", offer.sha256));
            let fetched = offer.length.saturating_sub(store::size(&partial));
            fetched.saturating_add(offer.about.unpacked)
        })
        .fold(0, u64::saturating_add);
    let theirs = if lacking.nightly.is_some() { rustup::ROOM } else { 0 };
    let rustup_home = &outside.rustup_home;
    let check = |folder: &Path, takes: u64| match (outside.room)(folder) {
        Some(free) if free < takes => Err(Error::new(format!(
            "there is not room: it takes {} and {} has {} free",
            size_in_words(takes),
            shown(folder),
            size_in_words(free),
        ))
        .hint("`dukovo sdk remove NUMBER` takes away an SDK you no longer use.")),
        _ => Ok(()),
    };
    if same_disk(data, rustup_home) {
        check(data, ours.saturating_add(theirs))
    } else {
        check(data, ours)?;
        check(rustup_home, theirs)
    }
}

#[cfg(unix)]
fn same_disk(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let disk = |path: &Path| {
        path.ancestors().find_map(|folder| std::fs::metadata(folder).ok()).map(|meta| meta.dev())
    };
    disk(one) == disk(other)
}

#[cfg(not(unix))]
fn same_disk(one: &Path, other: &Path) -> bool {
    one.components().next() == other.components().next()
}

/// `path` with the person's home written `~`.
fn shown(path: &Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok()) {
        Some(below) => Path::new("~").join(below).display().to_string(),
        None => path.display().to_string(),
    }
}

/// One line of the list of what will be fetched.
fn row(what: &str, bytes: u64, place: &str) -> String {
    format!("  {what:<28}{:>8}   {place}", size_in_words(bytes))
}

/// Says what will be fetched, how large it is and where it goes.
fn say_lacking(env: &Env, sdk: Number, folder: &Path, lacking: &Lacking<'_>) {
    let none = Part::ALL.iter().all(|part| store::whole(&folder.join(part.name())).is_none());
    let state = if none { "is not on this computer yet" } else { "is not all on this computer" };
    env.say.lines(&format!("Dukovo's SDK {sdk} {state}. It takes:"));
    let tell = |words: &str, bytes: u64, place: &str, fields: Value| {
        env.say.lines(&row(words, bytes, place));
        env.say.object(&fields);
    };
    for (part, offer) in &lacking.packages {
        tell(
            part.words(),
            offer.length,
            &shown(folder),
            json!({
                "kind": "missing", "sdk": sdk.to_string(), "part": part.name(),
                "bytes": offer.length, "unpacked": offer.about.unpacked,
                "place": folder.display().to_string(),
            }),
        );
    }
    if let Some(nightly) = &lacking.nightly {
        let (words, place) = match &nightly.state {
            State::Lacks(components) => {
                (format!("Rust {}'s {}", nightly.channel, components.join(", ")), "through rustup")
            }
            _ => (format!("Rust {}", nightly.channel), "through rustup, beside your own"),
        };
        tell(
            &words,
            nightly.download,
            place,
            json!({ "kind": "missing", "rust": nightly.channel, "bytes": nightly.download }),
        );
    }
}

/// Fetches the package `offer` and puts it in `folder` as `part`.
fn package(env: &Env, folder: &Path, part: Part, offer: &Offer<Package>) -> Result<()> {
    let downloads = env.home.data().join("downloads");
    std::fs::create_dir_all(&downloads).context(|| format!("making {}", downloads.display()))?;
    std::fs::create_dir_all(folder).context(|| format!("making {}", folder.display()))?;
    let archive = downloads.join(format!("{}.partial", offer.sha256));
    let wanted = download::Wanted {
        url: &offer.url,
        length: offer.length,
        sha256: &offer.sha256,
        what: part.words(),
    };
    let mut said = u64::MAX;
    let fetched = download::fetch(&wanted, &archive, &mut |have| {
        let megabytes = have / 1_000_000;
        if megabytes != said {
            said = megabytes;
            env.say.progress(&format!(
                "fetching {}  {} of {}",
                part.words(),
                size_in_words(have),
                size_in_words(offer.length)
            ));
        }
    });
    env.say.progress("");
    fetched?;
    let partial = folder.join(format!(".{}.partial", part.name()));
    store::remove(&partial)?;
    env.say.progress(&format!("unpacking {}", part.words()));
    let unpacked = unpack::unpack(&archive, &partial, offer.about.unpacked);
    env.say.progress("");
    unpacked.inspect_err(|_| {
        // Neither the half of a package nor a broken file is kept. A
        // failure to remove them must not hide why it is broken.
        let _ = store::remove(&partial);
        let _ = std::fs::remove_file(&archive);
    })?;
    let whole = partial.join(kit::WHOLE);
    std::fs::write(&whole, &offer.sha256).context(|| format!("writing {}", whole.display()))?;
    let place = folder.join(part.name());
    store::remove_package(&place)?;
    std::fs::rename(&partial, &place)
        .context(|| format!("moving {} into place", place.display()))?;
    std::fs::remove_file(&archive).context(|| format!("removing {}", archive.display()))?;
    env.say.news(
        Tone::Good,
        "done",
        &format!("{}, signature good", part.words()),
        &[("sdk", offer.about.sdk.to_string().into()), ("part", part.name().into())],
    );
    Ok(())
}

/// The folder that lists the nightlies `dukovo` had rustup install, which
/// alone `remove` offers to take away.
fn nightlies(env: &Env) -> PathBuf {
    env.home.data().join("nightlies")
}

fn remember(env: &Env, channel: &str) -> Result<()> {
    let folder = nightlies(env);
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join(channel), ""))
        .context(|| format!("writing into {}", folder.display()))
}
