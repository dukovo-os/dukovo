// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo pack`: the signed `.dkv` file of an app, to hand out.
//!
//! The app is checked ([`crate::check`]), built for release, its bundle's
//! folder is made ([`app_build::stage`]), signed with the developer key
//! ([`crate::key`]) and packed. The same project packed on another computer
//! is the same file, byte for byte: the files are sorted, their times are
//! fixed and their modes are decided by what they hold, never by the file
//! system. On macOS the compiler can make other code of a function, unless
//! the build is told to leave out what does ([`Profile::Reproducible`]). The
//! time written in the file is that of `SOURCE_DATE_EPOCH`, or the start of
//! 1980.
//!
//! The builds' folder, `target/dukovo/`, keeps the manifest of the last
//! version packed and what it weighs, in `packed/`, so that the next one can
//! say what it asks for that this one did not, and what grew.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use app_build::bundle::{Bundle, Kind};
use app_build::cargo::{Cargo, Profile};
use app_build::facts;
use app_build::project::Project;
use app_build::stage::{self, Stage};
use app_build::{Context, Error, Result};
use dkv::minisign::{PublicKey, SecretKey};
use dkv::rollover;
use serde_json::{Value, json};

use crate::Env;
use crate::check::{self, Weight};
use crate::cli::{Command, Given, Group, flag};
use crate::offers;
use crate::outside;
use crate::packages::{self, Part};
use crate::publish::{committed, page};
use crate::report;
use crate::say::{self, Tone, size_in_words};
use crate::times;
use crate::{key, work};

mod symbols;

/// The time written in a packed bundle without `SOURCE_DATE_EPOCH`: the
/// start of 1980, the first a zip file can name.
///
/// It is not one that every bundle can be signed at. An install holds a
/// bundle whose key took over from another to the times in its links
/// (`dkv::rollover`), and refuses one signed before the last of them, so
/// such a bundle is signed at the time of its last link ([`signing_time`]).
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
           the same file on every computer with Linux or Windows, and with --reproducible\n\
           on a Mac too. Beside it go its label and the symbols of its program.",
    flags: &[
        flag("out", Some("FILE"), "where the file goes, instead of target/dukovo/"),
        flag("reproducible", None, "the same file on every system; the app is a little slower"),
    ],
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
    /// The manifest of the version last packed, if there is one.
    pub before: Option<String>,
    /// The folder of builds for Dukovo, where `dukovo` keeps what it makes.
    pub builds: PathBuf,
    /// The program that was built, with its symbols and the lines of its
    /// code; none for a bundle of files.
    pub program: Option<PathBuf>,
    /// How many previews the check showed, for an app that is packed.
    pub previews: usize,
    /// How long they take to open.
    pub openings: check::Openings,
}

/// An app that was built, and what of the SDK its bundle takes.
#[derive(Debug)]
pub struct Built {
    /// The program; none for a bundle of files.
    program: Option<PathBuf>,
    /// The copy of a release build that is shipped, without its lines and
    /// its symbol table.
    shipped: Option<PathBuf>,
    /// The folder of the system's icons.
    icons: PathBuf,
    /// The folder of builds for Dukovo.
    builds: PathBuf,
    /// How long Cargo took, in seconds.
    took: f32,
    /// The app's package with its toolchain; none for a bundle of files.
    ready: Option<work::Ready>,
}

/// Builds `project`, the app at hand, with `profile`. For a bundle of files
/// there is nothing to build, and the SDK is fetched only for an icon of the
/// system's set.
///
/// # Errors
///
/// If the SDK cannot be had, or the app does not build.
pub fn build(env: &Env, project: &Project, profile: Profile) -> Result<Built> {
    if project.bundle.kind == Kind::Files {
        let of_the_set = project.icon_path().is_some() && project.bundle.icon_file().is_none();
        let icons = if of_the_set {
            let sdk = packages::need(env, &project.bundle.sdk, &[Part::Rust])?;
            icons_of(&sdk.join(Part::Rust.name()))
        } else {
            PathBuf::new()
        };
        let builds = builds_of(env, project)?;
        let (program, shipped) = (None, None);
        return Ok(Built { program, shipped, icons, builds, took: 0.0, ready: None });
    }
    let ready = work::ready(env)?;
    let began = std::time::Instant::now();
    let program = ready.cargo().build(profile, &|news| env.say.done("moved", news))?;
    let took = began.elapsed().as_secs_f32();
    let (icons, builds) = (icons_of(&ready.kit.folder), ready.cargo().folder());
    let shipped = match profile {
        Profile::Release => {
            let manifest = ready.package.workspace.join("Cargo.toml");
            let manifest = std::fs::read_to_string(&manifest)
                .context(|| format!("reading {}", manifest.display()))?;
            let names = symbols::ships_names(&manifest);
            Some(symbols::strip(&ready.toolchain, &program, names)?)
        }
        _ => None,
    };
    Ok(Built { program: Some(program), shipped, icons, builds, took, ready: Some(ready) })
}

/// The folder of builds for Dukovo of `project`, where what `dukovo` keeps
/// of an app is.
///
/// # Errors
///
/// If the SDK cannot be had, or Cargo cannot read the app.
pub fn builds_of(env: &Env, project: &Project) -> Result<PathBuf> {
    if project.bundle.kind == Kind::Files {
        return Ok(project.folder.join("target").join("dukovo"));
    }
    Ok(work::ready(env)?.cargo().folder())
}

/// The folder of the system's icons in `kit`, the SDK's package for Rust.
fn icons_of(kit: &Path) -> PathBuf {
    ICONS.iter().fold(kit.to_path_buf(), |path, part| path.join(part)).join("icons")
}

impl Built {
    /// The program as the bundle has it.
    fn installed(&self) -> Option<&Path> {
        self.shipped.as_deref().or(self.program.as_deref())
    }

    /// What the check finds in the app of `read` once it is built, and the
    /// manifest of the version last packed, which it was compared with.
    ///
    /// # Errors
    ///
    /// If a file cannot be read.
    pub fn look(
        &self,
        env: &Env,
        read: &check::Read,
    ) -> Result<(Vec<check::Finding>, Option<String>)> {
        let Some(project) = &read.project else { return Ok((Vec::new(), None)) };
        let before = check::last_packed(env, &self.builds, &project.bundle.id);
        // The program as it was built: what is shipped no longer says what it
        // is made of.
        let mut findings = check::of_program(read, self.program.as_deref(), before.as_deref())?;
        findings.extend(check::of_icon(project, &self.icons));
        Ok((findings, before))
    }

    /// What there is to say of the app of `read`, which was built, before it
    /// is handed out ([`check::closer`]). A bundle of files has neither
    /// previews nor crates.
    ///
    /// # Errors
    ///
    /// As for [`check::closer`].
    pub fn closer(&self, env: &Env, read: &check::Read, timed: bool) -> Result<check::Looked> {
        match &self.ready {
            Some(ready) => check::closer(env, read, ready, timed),
            None => Ok(check::Looked::default()),
        }
    }

    /// Brings the commands folder of the app in `folder`, which `read` is of
    /// and this built, up to date with its code, and reads the project again
    /// if that changed it.
    ///
    /// # Errors
    ///
    /// As for [`offers::before_packing`] and [`check::of_project`].
    pub fn bring_folder(&self, env: &Env, folder: &Path, read: &mut check::Read) -> Result<()> {
        let (Some(program), Some(ready)) = (&self.program, &self.ready) else { return Ok(()) };
        read_again(folder, read, |project| offers::before_packing(env, project, program, ready))
    }

    /// The folder of builds for Dukovo.
    #[must_use]
    pub fn builds(&self) -> &Path {
        &self.builds
    }
}

/// Checks the app at hand, builds it with `profile` and makes its bundle's
/// folder, in `target/dukovo/` as `purpose` names it. Its manifest is also
/// written to `target/dukovo/manifest.json`, for the developer to read.
///
/// # Errors
///
/// If the check finds an error, or the app does not build.
pub fn stage_app(env: &Env, profile: Profile, purpose: For) -> Result<Staged> {
    let folder = work::app_folder(env)?;
    let mut read = check::of_project(&folder)?;
    stop_before_build(env, &read, purpose, writes_the_folder(env))?;
    let unread = || Error::new("the project cannot be read");
    let project = read.project.as_ref().ok_or_else(unread)?;
    let built = build(env, project, profile)?;
    // What the app offers goes into its manifest from a folder, which is
    // brought up to date with the code before.
    if purpose == For::Pack || check::errors(&read.findings) > 0 {
        built.bring_folder(env, &folder, &mut read)?;
        stop_on_errors(env, &read.findings, purpose)?;
    }
    if purpose == For::Pack
        && let (Some(project), Some(program)) = (&read.project, &built.program)
    {
        let unlike = check::unlike_packed(project, &facts::read(program)?)?;
        stop_on_errors(env, &unlike, purpose)?;
    }
    let project = read.project.as_ref().ok_or_else(unread)?;
    // A run is there to look at the app, and does not wait for this.
    let mut looked = check::Looked::default();
    if purpose == For::Pack {
        looked = built.closer(env, &read, true)?;
        read.findings.append(&mut looked.findings);
    }
    let licenses = match &built.ready {
        Some(ready) => {
            let version = project.version()?;
            env.say.news(
                Tone::Good,
                "built",
                &format!("{} {version} in {:.1} s", ready.package.name, built.took),
                &[("name", json!(ready.package.name)), ("version", json!(version))],
            );
            Some(licenses(&ready.cargo())?)
        }
        None => None,
    };
    let staged = make_folder(env, &read, built, licenses.as_deref(), purpose, &mut Vec::new())?;
    Ok(Staged { previews: looked.count, openings: looked.openings, ..staged })
}

/// The licenses of the crates the app of `cargo` is built from.
fn licenses(cargo: &Cargo<'_>) -> Result<String> {
    let metadata = metadata(cargo.host("metadata").args(["--format-version", "1"]))?;
    stage::licenses(&metadata, &cargo.package.name, &cargo.kit.folder)
}

/// The bundle's folder of an app that is built again as its files change
/// (`dukovo run --watch`).
#[derive(Debug)]
pub struct Again {
    app: app_watch::Project,
    /// The SDK it is built with.
    sdk: String,
    /// The licenses of its crates, and the `Cargo.lock` they are of.
    licenses: Option<(Vec<u8>, String)>,
    /// What the check found the last time, which is not said again.
    said: Vec<check::Finding>,
}

impl Again {
    /// The folder of `app`, which is built with the SDK `sdk`.
    #[must_use]
    pub fn new(app: app_watch::Project, sdk: &str) -> Again {
        Again { app, sdk: sdk.to_string(), licenses: None, said: Vec::new() }
    }

    /// Makes the bundle's folder of the app as its files are now, with
    /// `program`.
    ///
    /// # Errors
    ///
    /// As for [`stage_app`], and if the app wants another SDK by now.
    pub fn stage(&mut self, env: &Env, program: &Path) -> Result<Staged> {
        let mut read = check::of_project(&self.app.folder)?;
        stop_before_build(env, &read, For::Run, writes_the_folder(env))?;
        if let Some(project) = &read.project
            && (project.bundle.sdk != self.sdk || project.bundle.kind == Kind::Files)
        {
            return Err(Error::new("bundle.toml has another SDK or kind of app by now")
                .hint("Stop this with Ctrl+C and start it again."));
        }
        if check::errors(&read.findings) > 0 {
            let ready = work::ready(env)?;
            read_again(&self.app.folder, &mut read, |project| {
                offers::before_packing(env, project, program, &ready)
            })?;
            stop_on_errors(env, &read.findings, For::Run)?;
        }
        let cargo = self.app.cargo();
        // The lock says each crate with its version, and is small.
        let lock = std::fs::read(self.app.package.workspace.join("Cargo.lock"))
            .context(|| "reading Cargo.lock".to_string())?;
        if self.licenses.as_ref().is_none_or(|(of, _)| *of != lock) {
            self.licenses = Some((lock, licenses(&cargo)?));
        }
        let built = Built {
            program: Some(program.to_path_buf()),
            shipped: None,
            icons: icons_of(&self.app.kit.folder),
            builds: cargo.folder(),
            took: 0.0,
            ready: None,
        };
        let licenses = self.licenses.as_ref().map(|(_, text)| text.as_str());
        make_folder(env, &read, built, licenses, For::Run, &mut self.said)
    }
}

/// Makes the bundle's folder of the app `read`, as `purpose` names it, once
/// it is `built`. What the check finds is said but for what is in `said`,
/// which holds all of it then.
fn make_folder(
    env: &Env,
    read: &check::Read,
    built: Built,
    licenses: Option<&str>,
    purpose: For,
    said: &mut Vec<check::Finding>,
) -> Result<Staged> {
    let Some(project) = &read.project else {
        return Err(Error::new("the project cannot be read"));
    };
    let (found, before) = built.look(env, read)?;
    let mut findings = [read.findings.clone(), found].concat();
    if purpose == For::Run {
        // It is written while the app runs.
        findings.retain(|finding| !check::is_of_folder(finding));
    }
    stop_on_errors(env, &findings, purpose)?;
    let new: Vec<_> = findings.iter().filter(|finding| !said.contains(finding)).cloned().collect();
    check::print(env, &new);
    *said = findings;
    let out = built.builds.join(purpose.folder());
    let defaults = check::defaults();
    let what = Stage {
        project,
        program: built.installed(),
        icons: &built.icons,
        defaults: &defaults,
        licenses,
    };
    // What the app offers was said by the check.
    let manifest = stage::stage(&what, &out, &|_| {})?;
    let Built { program, builds, .. } = built;
    let kept = builds.join("manifest.json");
    std::fs::write(&kept, &manifest).context(|| format!("writing {}", kept.display()))?;
    let project = project.clone();
    let openings = check::Openings::new();
    Ok(Staged { folder: out, project, manifest, before, builds, program, previews: 0, openings })
}

/// Whether `dukovo` may write the commands folder here: a job compares it
/// with the code, and a client of `dukovo mcp` changes nothing of the app.
#[must_use]
pub fn writes_the_folder(env: &Env) -> bool {
    env.confined.is_none() && !say::in_a_job()
}

/// What to type where `dukovo` writes nothing and the commands folder is of
/// older code.
pub const WRITE_IT_THERE: &str = "If the code says otherwise by now, type `dukovo test` on your \
                                  computer and commit what it changes in commands/.";

/// Stops on what is wrong with the app of `read` before it is built. Where all
/// of it is what the commands folder says, which may be of older code, and the
/// folder may be written (`writes`), the build goes on, for the folder to be
/// brought up to date before the errors count ([`read_again`]).
///
/// # Errors
///
/// If something is wrong that a build does not mend.
pub fn stop_before_build(env: &Env, read: &check::Read, purpose: For, writes: bool) -> Result<()> {
    let of_folder = read.is_of_folder_alone();
    if of_folder && writes {
        return Ok(());
    }
    stop_on_errors(env, &read.findings, purpose)
        .map_err(|why| if of_folder { why.hint(WRITE_IT_THERE) } else { why })
}

/// Has `bring` write the commands folder of the app in `folder` as its code
/// has it, and reads the project again into `read` if that changed it.
///
/// # Errors
///
/// As for `bring` and [`check::of_project`].
pub fn read_again(
    folder: &Path,
    read: &mut check::Read,
    bring: impl FnOnce(&Project) -> Result<bool>,
) -> Result<()> {
    if let Some(project) = &read.project
        && bring(project)?
    {
        *read = check::of_project(folder)?;
    }
    Ok(())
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
///
/// # Errors
///
/// If Cargo cannot read the app.
pub fn metadata(cargo: &mut std::process::Command) -> Result<Value> {
    let said = cargo.output().context(|| "running cargo".to_string())?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(Error::new(format!("Cargo cannot read the app:\n{}", why.trim_end())));
    }
    serde_json::from_slice(&said.stdout)
        .context(|| "reading what `cargo metadata` wrote".to_string())
}

impl Staged {
    /// What the bundle weighs and how long the app takes to open. What grew
    /// since the version last packed is said.
    ///
    /// # Errors
    ///
    /// If a file of the bundle cannot be read.
    pub fn weigh(&self, env: &Env) -> Result<Weight> {
        let id = &self.project.bundle.id;
        let openings = self.openings.clone();
        let weight = Weight {
            version: self.project.version()?.to_string(),
            parts: Weight::of_bundle(&self.folder)?,
            // An app without previews has no times that are of a computer.
            computer: if openings.is_empty() { String::new() } else { check::computer(env)? },
            openings,
            packed: None,
        };
        if let Some(last) = Weight::last(&self.builds, id) {
            let mut heavier: Vec<_> =
                check::grown(&last, &weight.parts, true).into_iter().collect();
            if last.computer == weight.computer {
                heavier.extend(check::slower(&last, &weight.openings));
            }
            check::print(env, &heavier);
        }
        Ok(weight)
    }

    /// Keeps the manifest and `weight` as those of the version last packed.
    ///
    /// # Errors
    ///
    /// If they cannot be written.
    pub fn remember(&self, weight: &Weight) -> Result<()> {
        let id = &self.project.bundle.id;
        keep(&check::packed(&self.builds, id), &self.manifest)?;
        weight.keep(&self.builds, id)
    }

    /// What the report of a job says of the package `file` of `bytes`, which
    /// asks for `more` than the version before, if there was one.
    fn for_report(&self, file: &Path, bytes: u64, more: Option<Vec<String>>) -> report::Packed {
        let permissions = &self.project.bundle.permissions;
        let is_compared = more.is_some();
        // Every app with windows has this one.
        let all = || permissions.keys().filter(|name| *name != "display").cloned().collect();
        let why = |name: &String| permissions.get(name).and_then(|asked| asked.why.clone());
        let named = |name: String| (name.clone(), why(&name).unwrap_or_default());
        report::Packed {
            file: file.to_path_buf(),
            pictures: self.builds.join(page::PICTURES),
            bytes,
            before: Weight::last(&self.builds, &self.project.bundle.id)
                .and_then(|last| last.packed),
            is_compared,
            asks: more.unwrap_or_else(all).into_iter().map(named).collect(),
        }
    }
}

/// The name of the file `version` of `project` is packed into.
#[must_use]
pub fn file_name(project: &Project, version: &str) -> String {
    format!("{}-{version}.{}", project.program(), dkv::EXTENSION)
}

/// How the app is built for people, by what the line `given` says.
#[must_use]
pub fn profile(given: &Given) -> Profile {
    if given.has("reproducible") { Profile::Reproducible } else { Profile::Release }
}

/// `dukovo pack`.
fn pack(env: &Env, given: &Given) -> Result<()> {
    let staged = stage_app(env, profile(given), For::Pack)?;
    let bundle = &staged.project.bundle;
    let workspace = match bundle.kind {
        Kind::Files => None,
        _ => Some(work::ready(env)?.package.workspace),
    };
    committed::look(env, &staged.project, workspace.as_deref())?;
    let (id, version) = (&bundle.id, staged.project.version()?);
    let mut weight = staged.weigh(env)?;
    let key = key::of_app(env, &staged.project)?;
    let out = match given.value("out") {
        Some(file) => env.here.join(file),
        None => staged.builds.join(file_name(&staged.project, version)),
    };
    let label = out.with_extension(dkv::LABEL_EXTENSION);
    let symbols = out.with_extension(symbols::EXTENSION);
    if label == out || symbols == out {
        return Err(Error::new(format!("{} would be written over", out.display()))
            .hint("Give --out a name that ends in .dkv."));
    }
    sign_and_pack(&staged.folder, bundle, key.secret(), &out)?;
    write_beside(&out, &label, &symbols, &staged)?;

    let size = std::fs::metadata(&out).context(|| format!("reading {}", out.display()))?.len();
    let more = match &staged.before {
        Some(before) => {
            let more = stage::asks_more(before, &staged.manifest)?;
            if let Some(text) = asks(&more) {
                env.say.news(Tone::Notice, "asks", &text, &[]);
            }
            Some(more)
        }
        None => None,
    };
    report::leave("pack", || Ok(json!(staged.for_report(&out, size, more))))?;
    weight.packed = Some(size);
    staged.remember(&weight)?;
    // A job of CI that publishes the package takes them with it.
    page::take(env, &staged.project, &staged.builds)?;

    let file = out.file_name().map(|name| name.to_string_lossy().into_owned());
    env.say.news(
        Tone::Good,
        "packed",
        &format!("{}, {}", file.unwrap_or_default(), size_in_words(size)),
        &[
            ("file", json!(out.display().to_string())),
            ("bytes", json!(size)),
            ("id", json!(id)),
            ("version", json!(version)),
            ("parts", json!(weight.parts)),
        ],
    );
    env.say.lines(&format!("  {}", check::in_words(&weight.parts)));
    env.say.lines(&out.display().to_string());
    Ok(())
}

/// Writes what goes beside the package `out`: its label, as `label`, and the
/// symbols of its program, as `symbols`.
fn write_beside(out: &Path, label: &Path, symbols: &Path, staged: &Staged) -> Result<()> {
    let file = std::fs::File::open(out).context(|| format!("reading {}", out.display()))?;
    let wrong = |why: String| Error::new(format!("the label of {}: {why}", out.display()));
    let bytes = dkv::label::of(&file).map_err(wrong)?;
    // As whoever installs will read it.
    dkv::label::read(&bytes[..]).map_err(wrong)?;
    outside::replace(label, &bytes)?;
    if let Some(program) = &staged.program {
        let path = format!("bin/{}", staged.project.program());
        let bytes = symbols::of(program, &staged.folder.join(&path), &path)?;
        outside::replace(symbols, &bytes)?;
    }
    Ok(())
}

/// The time the bundle `id`, whose key moved as the text `links` says, is
/// signed at: that of [`epoch`], or of the last link if that is later. The
/// links have to lead to `signer`, unless it is none: then the key is not
/// the app's, and the package is one to try.
fn signing_time(
    links: &str,
    id: &str,
    signer: Option<&PublicKey>,
    set: Option<&str>,
) -> Result<u64> {
    let time = epoch(set)?;
    if links.is_empty() {
        return Ok(time);
    }
    let wrong = |why: String| Error::new(format!("{}: {why}", rollover::FILE));
    let links = rollover::read(links).map_err(wrong)?;
    let (Some(first), Some(last)) = (links.first(), links.last()) else { return Ok(time) };
    if let Some(signer) = signer {
        rollover::chain(&links, id, &first.from, signer, None).map_err(wrong)?;
    }
    Ok(time.max(last.since.unsigned_abs()))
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

/// Signs the bundle in `folder`, which is that of `bundle`, with `secret` and
/// packs it into the file `out`, which is written beside its place and takes
/// it once it is whole and one that an install would take: a file that was
/// there stays until then. Another key than the one that `[publish]` names
/// makes a package to try, as a job without the app's key does.
///
/// # Errors
///
/// If it cannot be signed or written, or an install would refuse it.
pub fn sign_and_pack(folder: &Path, bundle: &Bundle, secret: &SecretKey, out: &Path) -> Result<()> {
    let links = outside::read_if_there(&folder.join(rollover::FILE), rollover::FILE_MAX)?;
    let set = std::env::var("SOURCE_DATE_EPOCH").ok();
    let wanted = bundle.publish.as_ref().map(|publish| PublicKey::decode(&publish.key));
    let public = secret.public();
    let is_the_apps = wanted.transpose().map_err(Error::new)?.is_none_or(|key| key == public);
    let signer = is_the_apps.then_some(&public);
    let time = signing_time(&links.unwrap_or_default(), &bundle.id, signer, set.as_deref())?;
    sign(folder, secret, time)?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    let beside = app_build::beside(out);
    let packed = pack_whole(folder, &beside).and_then(|()| {
        std::fs::rename(&beside, out).context(|| format!("writing {}", out.display()))
    });
    if packed.is_err() {
        // What cannot be removed stays, under a name that says what it is.
        let _ = std::fs::remove_file(&beside);
    }
    packed
}

/// Packs the signed bundle in `folder` into the file `path`, and reads it
/// again as an install does.
fn pack_whole(folder: &Path, path: &Path) -> Result<()> {
    let writing = || format!("writing {}", path.display());
    let mut writer = std::io::BufWriter::new(std::fs::File::create(path).context(writing)?);
    dkv::signed::pack_by_content(folder, &mut writer)
        .map_err(|why| Error::new(format!("packing: {why}")))?;
    writer.flush().context(writing)?;
    drop(writer);
    let file = std::fs::File::open(path).context(|| format!("reading {}", path.display()))?;
    dkv::signed::check_archive(&file)
        .map(drop)
        .map_err(|why| Error::new(format!("an install would refuse the file: {why}")))
}

/// Keeps `manifest` as that of the last version packed, at `path`
/// ([`check::packed`]).
///
/// # Errors
///
/// If it cannot be written.
pub fn keep(path: &Path, manifest: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context(|| format!("making {}", parent.display()))?;
    }
    outside::replace(path, manifest.as_bytes())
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
