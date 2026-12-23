// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo pack`: the signed `.dkv` file of an app, to hand out.
//!
//! The app is checked ([`crate::check`]), built for release, its bundle's
//! folder is made ([`app_build::stage`]), signed with the developer key
//! ([`crate::key`]) and packed. The same project packed on another computer
//! is the same file, byte for byte: the files are sorted, their times are
//! fixed and their modes are decided by what they hold, never by the file
//! system. The time written in it is that of `SOURCE_DATE_EPOCH`, or the
//! start of 1980.
//!
//! The builds' folder, `target/dukovo/`, keeps the manifest of the last
//! version packed, in `packed/`, so that the next one can say what it asks
//! for that this one did not.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use app_build::bundle::{Bundle, Kind};
use app_build::cargo::Profile;
use app_build::project::Project;
use app_build::stage::{self, Stage};
use app_build::{Context, Error, Result};
use dkv::minisign::SecretKey;
use serde_json::{Value, json};

use crate::Env;
use crate::check;
use crate::cli::{Command, Given, Group, flag};
use crate::outside;
use crate::packages::{self, Part};
use crate::say::{Tone, size_in_words};
use crate::times;
use crate::{key, work};

/// The time written in a packed bundle without `SOURCE_DATE_EPOCH`: the
/// start of 1980, the first a zip file can name.
const EPOCH: u64 = 315_532_800;

/// Where the system's icons are in the SDK's package for Rust, folder by
/// folder.
const ICONS: [&str; 5] = ["dukui", "userspace", "programs", "dukui", "dukui-render"];

/// `dukovo pack`.
pub const PACK: Command = Command {
    name: "pack",
    group: Some(Group::HandItOut),
    operands: "",
    brief: "one signed file",
    help: "Checks the app, builds it for release and makes its .dkv file, signed with your\n\
           developer key. `bundle install` on a Dukovo installs it. The same project makes\n\
           the same file on every computer.",
    flags: &[flag("out", Some("FILE"), "where the file goes, instead of target/dukovo/")],
    words: &[],
    run: Some(pack),
};

/// What an app's bundle folder is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// A `.dkv` file.
    Pack,
    /// A run from the folder.
    Run,
}

impl For {
    /// The folder below the builds' that the bundle is made in.
    const fn folder(self) -> &'static str {
        match self {
            For::Pack => "bundle",
            For::Run => "run",
        }
    }

    /// What cannot be done while the check finds an error.
    const fn refused(self) -> &'static str {
        match self {
            For::Pack => "packed",
            For::Run => "run",
        }
    }
}

/// An app's bundle folder, made from its project and build.
#[derive(Debug)]
pub struct Staged {
    /// The folder of the bundle.
    pub folder: PathBuf,
    /// The app.
    pub project: Project,
    /// Its `manifest.json`.
    pub manifest: String,
    /// The folder of builds for Dukovo, where `dukovo` keeps what it makes.
    pub builds: PathBuf,
    /// The program that was built, with the lines of its code; none for a
    /// bundle of files.
    pub program: Option<PathBuf>,
}

/// Checks the app at hand, builds it with `profile` and makes its bundle's
/// folder, in `target/dukovo/` as `purpose` names it. Its manifest is also written to
/// `target/dukovo/manifest.json`, for the developer to read.
///
/// # Errors
///
/// If the check finds an error, or the app does not build.
pub fn stage_app(env: &Env, profile: Profile, purpose: For) -> Result<Staged> {
    let folder = work::app_folder(env)?;
    let read = check::of_project(&folder)?;
    stop_on_errors(env, &read.findings, purpose)?;
    let Some(project) = &read.project else {
        return Err(Error::new("the project cannot be read"));
    };
    let (builds, kit, program, licenses) = if project.bundle.kind == Kind::Files {
        // Read as an app's is, so that one without an SDK is told to name it.
        let sdk = Bundle::read(&folder)?.sdk;
        let sdk = packages::need(env, &sdk, &[Part::Rust])?;
        let builds = folder.join("target").join("dukovo");
        (builds, sdk.join(Part::Rust.name()), None, None)
    } else {
        let ready = work::ready(env)?;
        let began = std::time::Instant::now();
        let program = ready.cargo().build(profile, &|news| env.say.done("moved", news))?;
        let took = began.elapsed().as_secs_f32();
        let version = project.version()?;
        env.say.news(
            Tone::Good,
            "built",
            &format!("{} {version} in {took:.1} s", ready.package.name),
            &[("name", json!(ready.package.name)), ("version", json!(version))],
        );
        let mut cargo = ready.cargo().host("metadata");
        let licenses = stage::licenses(&metadata(&mut cargo)?, &ready.package.name)?;
        (ready.cargo().folder(), ready.kit.folder.clone(), Some(program), Some(licenses))
    };
    let last = check::packed(&builds, &project.bundle.id);
    let previous = outside::read(&last, check::MANIFEST_MOST).ok();
    let mut findings = read.findings.clone();
    findings.extend(check::of_program(&read, program.as_deref(), previous.as_deref())?);
    stop_on_errors(env, &findings, purpose)?;
    check::print(env, &findings);
    let icons = ICONS.iter().fold(kit, |path, part| path.join(part)).join("icons");
    let out = builds.join(purpose.folder());
    let defaults = check::defaults();
    let what = Stage {
        project,
        program: program.as_deref(),
        icons: &icons,
        defaults: &defaults,
        licenses: licenses.as_deref(),
    };
    // What the app offers was said by the check.
    let manifest = stage::stage(&what, &out, &|_| {})?;
    let kept = builds.join("manifest.json");
    std::fs::write(&kept, &manifest).context(|| format!("writing {}", kept.display()))?;
    let project = project.clone();
    Ok(Staged { folder: out, project, manifest, builds, program })
}

/// Says the findings and ends with an error if one of them is an error.
///
/// # Errors
///
/// If one of them is an error.
pub fn stop_on_errors(env: &Env, findings: &[check::Finding], purpose: For) -> Result<()> {
    let wrong = check::errors(findings);
    if wrong == 0 {
        return Ok(());
    }
    check::print(env, findings);
    Err(Error::new(format!("{wrong} to fix before the app can be {}", purpose.refused()))
        .hint("`dukovo check` says them again."))
}

/// What `cargo metadata` says, from `cargo`, a command for it.
fn metadata(cargo: &mut std::process::Command) -> Result<Value> {
    let said =
        cargo.args(["--format-version", "1"]).output().context(|| "running cargo".to_string())?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(Error::new(format!("Cargo cannot read the app:\n{}", why.trim_end())));
    }
    serde_json::from_slice(&said.stdout)
        .context(|| "reading what `cargo metadata` wrote".to_string())
}

/// `dukovo pack`.
fn pack(env: &Env, given: &Given) -> Result<()> {
    let staged = stage_app(env, Profile::Release, For::Pack)?;
    let key = key::get(env)?;
    let version = staged.project.version()?;
    let name = format!("{}-{version}.{}", staged.project.program(), dkv::EXTENSION);
    let out = match given.value("out") {
        Some(file) => env.here.join(file),
        None => staged.builds.join(&name),
    };
    let time = epoch(std::env::var("SOURCE_DATE_EPOCH").ok().as_deref())?;
    sign_and_pack(&staged.folder, key.secret(), time, &out)?;

    let packed = check::packed(&staged.builds, &staged.project.bundle.id);
    if let Ok(before) = outside::read(&packed, check::MANIFEST_MOST)
        && let Some(text) = asks(&stage::asks_more(&before, &staged.manifest)?)
    {
        env.say.news(Tone::Notice, "asks", &text, &[]);
    }
    keep(&packed, &staged.manifest)?;

    let size = std::fs::metadata(&out).context(|| format!("reading {}", out.display()))?.len();
    let file = out.file_name().map(|name| name.to_string_lossy().into_owned());
    env.say.news(
        Tone::Good,
        "packed",
        &format!("{}, {}", file.unwrap_or_default(), size_in_words(size)),
        &[
            ("file", json!(out.display().to_string())),
            ("bytes", json!(size)),
            ("id", json!(staged.project.bundle.id)),
            ("version", json!(version)),
        ],
    );
    env.say.lines(&out.display().to_string());
    Ok(())
}

/// The time written in the bundle: that of `SOURCE_DATE_EPOCH`, if it is
/// set.
fn epoch(set: Option<&str>) -> Result<u64> {
    let Some(set) = set.filter(|set| !set.is_empty()) else { return Ok(EPOCH) };
    set.parse().map_err(|_| {
        Error::new("SOURCE_DATE_EPOCH is not a number of seconds")
            .hint("Unset it, or set it to the seconds since 1970.")
    })
}

/// Signs the bundle in `folder` with `secret`, as of `time`: its list of
/// files and the signature of it, which an install and a run from the folder
/// both want.
///
/// # Errors
///
/// If the folder cannot be read or written.
pub fn sign(folder: &Path, secret: &SecretKey, time: u64) -> Result<()> {
    let signed_at = i64::try_from(time)
        .map_err(|_| Error::new("SOURCE_DATE_EPOCH is too far in the future"))?;
    dkv::signed::sign_folder(folder, secret, signed_at, &times::rfc3339(time))
        .map_err(|why| Error::new(format!("signing: {why}")))?;
    Ok(())
}

/// Signs the bundle in `folder` with `secret`, as of `time`, and packs it
/// into the file `out`.
fn sign_and_pack(folder: &Path, secret: &SecretKey, time: u64, out: &Path) -> Result<()> {
    sign(folder, secret, time)?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    let file = std::fs::File::create(out).context(|| format!("writing {}", out.display()))?;
    let mut writer = std::io::BufWriter::new(file);
    dkv::signed::pack_by_content(folder, &mut writer)
        .map_err(|why| Error::new(format!("packing: {why}")))?;
    writer.flush().context(|| format!("writing {}", out.display()))
}

/// Keeps `manifest` as that of the last version packed, at `path`.
fn keep(path: &Path, manifest: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    std::fs::write(path, manifest).context(|| format!("writing {}", path.display()))
}

/// What the news says of the permissions `more` than the last version had.
fn asks(more: &[String]) -> Option<String> {
    let count = match more.len() {
        0 => return None,
        1 => "one thing".to_string(),
        2 => "two things".to_string(),
        3 => "three things".to_string(),
        many => format!("{many} things"),
    };
    Some(format!("for {count} more: {}", more.join(", ")))
}

#[cfg(test)]
mod tests;
