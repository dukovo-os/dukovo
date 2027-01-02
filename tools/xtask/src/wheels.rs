// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob wheels` (ADR 0915): builds Python packages for Dukovo as wheels,
//! from their sdists, and checks what each links.
//!
//! A recipe in `wheels/<project>/` names the sdist, its SHA-256 and what
//! builds it. The build runs the build machine's own Python, the python
//! port's host build of the same version (`$PORT_INFO/build-python`), in a
//! virtual environment with the pinned build requirements, made to see
//! Dukovo through `sitecustomize.py` and the target's sysconfig data, with
//! the toolchain's compilers. The wheel the backend writes is unpacked,
//! its compiled files checked against the platform's policy
//! ([`check::check_wheel`]) and stripped, its tag checked, `RECORD` written
//! again, and the archive written the same on every run
//! ([`archive::zip`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ports::{self, Toolchain};
use crate::process::{self, step};
use crate::{Args, Context, Ctx, Error, Result, bail};

pub mod archive;
pub mod check;
pub mod patches;
pub mod recipe;

use archive::Member;
use check::{Policy, PythonExports, Subject};
use recipe::{Backend, Recipe};

/// Where the wheels, their metadata and the environments are, under `out/`.
const OUT: &str = "wheels";

/// The file that lists every wheel built, and the SBOM beside it.
const INDEX: &str = "wheels.json";
const SBOM: &str = "wheels.spdx";

/// The release of Dukovo the build tells the backends it runs on:
/// `os.uname().release`, with the first two numbers of the wheel
/// platform's tag.
pub(crate) const RELEASE: &str = "1.0";

/// The sysconfig data's name in the Radix build of Python.
const SYSCONFIGDATA: &str = "_sysconfigdata__radix_x86_64-radix";

/// `build-requirements-<line>.txt`'s folder, and the recipes'.
const FOLDER: &str = "wheels";

/// What the build calls the folders it works in, in what it writes down
/// (`__FILE__`, panic locations, debug information), so that a wheel is
/// the same file wherever the checkout and the work folder are (ADR 0535).
const WORK_NAME: &str = "/build";

/// Where a build's Cargo home is called, as `ob ports` calls its own.
const CARGO_NAME: &str = "/cargo";

/// The name of the target maturin builds for, which Cargo for Radix knows.
const RUST_TARGET: &str = "x86_64-unknown-radix";

/// The scripts the environment is given.
const SITECUSTOMIZE: &str = include_str!("wheels/sitecustomize.py");

/// The code that checks a wheel and writes it again, which each wheel's
/// stamp holds besides the policy: a change to the check checks every wheel
/// again, and a change to the writer writes it again.
const CHECK_CODE: &[(&str, &[u8])] = &[
    ("check", include_bytes!("wheels/check.rs")),
    ("loaded", include_bytes!("elf/loaded.rs")),
    ("archive", include_bytes!("wheels/archive.rs")),
    // The build's own logic and the wrappers it runs the compilers through.
    ("builder", include_bytes!("wheels.rs")),
    ("recipes", include_bytes!("wheels/recipe.rs")),
    ("repro", include_bytes!("repro.rs")),
    ("rustc-wrapper", include_bytes!("rustc_wrapper.rs")),
    ("identity", include_bytes!("../../../userspace/programs/sdk/app-build/src/identity.rs")),
];

/// `ob wheels [PROJECT...]`, `ob wheels --list` and `ob wheels check
/// FILE.whl`.
///
/// # Errors
///
/// If a recipe is wrong, a build fails or a wheel breaks the policy.
pub fn run(ctx: &Ctx, args: &mut Args) -> Result<()> {
    if args.flag("--list") {
        args.finish()?;
        return list(ctx);
    }
    let mut words = Vec::new();
    while let Some(word) = args.positional() {
        words.push(word);
    }
    args.finish()?;
    if words.first().map(String::as_str) == Some("check") {
        return match &words[1..] {
            [file] => check_file(ctx, Path::new(file)),
            _ => bail!("`./ob wheels check` takes one wheel; see `./ob help wheels`"),
        };
    }
    build_all(ctx, &words)
}

/// Every recipe in `wheels/`, by project and version, with its folder: a
/// recipe with `also` versions is one recipe for each of them.
///
/// # Errors
///
/// If one cannot be read, is wrong, or links a port that is not there.
pub fn recipes(ctx: &Ctx) -> Result<Vec<(Recipe, PathBuf)>> {
    let folder = ctx.root.join(FOLDER);
    let mut found = BTreeMap::new();
    let entries = std::fs::read_dir(&folder).context(|| format!("reading {}", folder.display()))?;
    for entry in entries {
        let dir = entry.context(|| format!("reading {}", folder.display()))?.path();
        if !dir.join("recipe.toml").is_file() {
            continue;
        }
        let recipe = Recipe::read(&dir).map_err(Error::new)?;
        for port in &recipe.links {
            if !ctx.root.join("ports").join(port).join("recipe.toml").is_file() {
                bail!("wheels/{}: links {port}, which is no port", recipe.name);
            }
        }
        for version in recipe.versions() {
            found.insert((version.name.clone(), version.version.clone()), (version, dir.clone()));
        }
    }
    Ok(found.into_values().collect())
}

/// `ob wheels --list`.
fn list(ctx: &Ctx) -> Result<()> {
    for (recipe, _) in recipes(ctx)? {
        let lines = match &recipe.abi3 {
            Some(line) => format!("abi3 {line}"),
            None => recipe.pythons.join(" "),
        };
        println!("{} {} ({:?}) for Python {lines}", recipe.name, recipe.version, recipe.backend);
    }
    Ok(())
}

/// One line of Python as the python port built it.
pub(crate) struct Python {
    /// `3.15`.
    pub(crate) line: String,
    /// The port: `python`, or `python3.12`.
    pub(crate) port: String,
    /// The port's folder in `out/ports`.
    info: PathBuf,
}

impl Python {
    /// The port that builds `line`: the one with a bundle whose `series`
    /// is the line.
    pub(crate) fn of(ctx: &Ctx, line: &str) -> Result<Python> {
        let found = ports::recipes(ctx)?
            .into_iter()
            .find(|(recipe, _)| {
                recipe.name.starts_with("python")
                    && recipe.bundle.is_some()
                    && recipe.series.as_deref() == Some(line)
            })
            .map(|(recipe, _)| recipe.name);
        let port =
            found.ok_or_else(|| Error::new(format!("no python port builds Python {line}")))?;
        Ok(Python { line: line.to_string(), info: ports::info_dir(ctx, &port), port })
    }

    /// The build machine's Python of this line, installed by the port's
    /// build.sh.
    pub(crate) fn build_python(&self) -> PathBuf {
        self.info.join("build-python/bin/python3")
    }

    /// The interpreter for Radix, whose exported symbols a module may use.
    pub(crate) fn target_python(&self) -> PathBuf {
        self.info.join("bundle/bin/python3")
    }

    /// The target's `_sysconfigdata`, its JSON beside it for the lines
    /// that have one, which are in the library of the bundle.
    fn sysconfigdata(&self) -> PathBuf {
        self.info.join(format!("bundle/lib/python{}", self.line))
    }

    /// The target's headers, which build.sh keeps beside the bundle.
    fn headers(&self) -> PathBuf {
        self.info.join(format!("include/python{}", self.line))
    }

    fn stable_abi(&self) -> PathBuf {
        self.info.join("stable_abi.toml")
    }

    /// Fails, saying what to build, if something the wheels need is not
    /// there.
    pub(crate) fn check_built(&self) -> Result<()> {
        for path in [
            self.build_python(),
            self.target_python(),
            self.headers().join("Python.h"),
            self.stable_abi(),
        ] {
            if !path.is_file() {
                return Err(Error::new(format!(
                    "{} is not there: port {} has not built it",
                    path.display(),
                    self.port
                ))
                .hint("run `./ob ports`"));
            }
        }
        Ok(())
    }
}

/// The platform's policy with the symbols of each library read from the
/// build's own files.
pub(crate) fn load_policy(ctx: &Ctx) -> Result<Policy> {
    Policy::parse(check::DUKOVO_1_0)
        .and_then(|policy| {
            policy.with_exports(|name, path| {
                let file = ctx.out.join(path);
                let bytes = std::fs::read(&file).map_err(|err| {
                    format!(
                        "reading the symbols of {name}, {}: {err} (`./ob ports`)",
                        file.display()
                    )
                })?;
                check::exports(&bytes).map_err(|err| format!("{}: {err}", file.display()))
            })
        })
        .map_err(Error::new)
}

/// The interpreter's exported symbols, and for an abi3 wheel the stable
/// ABI's of `abi3` (`3.12`).
pub(crate) fn load_python(python: &Python, abi3: Option<&str>) -> Result<PythonExports> {
    let program = python.target_python();
    let bytes = std::fs::read(&program).context(|| format!("reading {}", program.display()))?;
    let all = check::exports(&bytes)
        .map_err(|err| Error::new(format!("{}: {err}", program.display())))?;
    let mut exports = PythonExports { all, stable: BTreeSet::new() };
    if let Some(version) = abi3 {
        let file = python.stable_abi();
        let text =
            std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
        exports.stable = check::stable_abi(&text, version).map_err(Error::new)?;
    }
    Ok(exports)
}

/// Whether `bytes` start as an ELF file does.
pub(crate) fn is_elf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF")
}

/// What a wheel's file name says.
#[derive(Debug, PartialEq, Eq)]
pub struct WheelName {
    pub distribution: String,
    pub version: String,
    /// `cp312`.
    pub python: String,
    /// `cp312`, or `abi3`.
    pub abi: String,
    pub platform: String,
}

impl WheelName {
    /// PEP 427's `{distribution}-{version}(-{build})?-{python}-{abi}-{platform}.whl`.
    ///
    /// # Errors
    ///
    /// If it is not that.
    pub fn parse(file: &str) -> std::result::Result<WheelName, String> {
        let stem = file.strip_suffix(".whl").ok_or_else(|| format!("{file} is no .whl file"))?;
        let parts: Vec<&str> = stem.split('-').collect();
        let [distribution, version, rest @ ..] = parts.as_slice() else {
            return Err(format!("{file} is no wheel's name"));
        };
        let [python, abi, platform] = match rest {
            [_, python, abi, platform] | [python, abi, platform] => [*python, *abi, *platform],
            _ => return Err(format!("{file} is no wheel's name")),
        };
        Ok(WheelName {
            distribution: (*distribution).to_string(),
            version: (*version).to_string(),
            python: python.to_string(),
            abi: abi.to_string(),
            platform: platform.to_string(),
        })
    }

    /// The line of Python of its tag: `3.12` for `cp312`.
    ///
    /// # Errors
    ///
    /// If the tag is not CPython 3's.
    pub fn line(&self) -> std::result::Result<String, String> {
        match self.python.strip_prefix("cp3") {
            Some(minor) if !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit()) => {
                Ok(format!("3.{minor}"))
            }
            _ => Err(format!("`{}` is no tag of CPython 3", self.python)),
        }
    }

    pub fn abi3(&self) -> bool {
        self.abi == "abi3"
    }

    /// Whether it is a wheel of Python alone, `py3-none-any`.
    pub fn pure(&self) -> bool {
        format!("{}-{}-{}", self.python, self.abi, self.platform) == recipe::PURE_TAG
    }
}

/// What is wrong with a wheel's name and its `WHEEL` file's tags: it is
/// not for CPython 3 (`cp3N-cp3N` or `cp3N-abi3`) on the platform of the
/// policy, or its `WHEEL` says another tag or a pure Python wheel.
pub fn tag_problems(name: &WheelName, wheel_file: &str, platform: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let tags: Vec<&str> = wheel_file.lines().filter_map(|l| l.strip_prefix("Tag: ")).collect();
    let wanted = format!("{}-{}-{}", name.python, name.abi, name.platform);
    if tags != [wanted.as_str()] {
        problems.push(format!("its WHEEL says Tag {tags:?}, not {wanted}"));
    }
    // A wheel of Python alone has no platform to check, and no compiled
    // file, which the files' check looks for.
    let purelib = format!("Root-Is-Purelib: {}", name.pure());
    if !wheel_file.lines().any(|line| line == purelib) {
        problems.push(format!("its WHEEL does not say {purelib}"));
    }
    if name.pure() {
        return problems;
    }
    if name.platform != platform {
        problems.push(format!("the platform is {}, not {platform}", name.platform));
    }
    match name.line() {
        Ok(_) => {
            if name.abi != name.python && !name.abi3() {
                problems.push(format!("the ABI is {}, not {} or abi3", name.abi, name.python));
            }
        }
        Err(err) => problems.push(err),
    }
    problems
}

/// The `.dist-info` folder at the top of a wheel's files.
fn dist_info(members: &[Member]) -> std::result::Result<String, String> {
    let folders: BTreeSet<&str> = members
        .iter()
        .filter_map(|member| member.path.split_once('/'))
        .map(|(top, _)| top)
        .filter(|top| top.ends_with(".dist-info"))
        .collect();
    match folders.len() {
        1 => Ok(folders.into_iter().next().unwrap_or_default().to_string()),
        n => Err(format!("a wheel has one .dist-info folder, this one has {n}")),
    }
}

/// What the check finds in the files of a wheel: the breaches of the
/// policy by its compiled files, each read as the dynamic linker reads it,
/// and what is wrong with its `.dist-info` folder and its tag.
fn inspect(
    members: &[Member],
    name: &WheelName,
    policy: &Policy,
    python: &PythonExports,
) -> Vec<String> {
    let compiled: Vec<&Member> = members.iter().filter(|m| is_elf(&m.bytes)).collect();
    let mut problems = Vec::new();
    if name.pure() {
        for member in &compiled {
            problems
                .push(format!("{}: a wheel of Python alone holds a compiled file", member.path));
        }
    } else if compiled.is_empty() {
        problems.push(format!("a wheel tagged {} holds no compiled file", name.platform));
    } else {
        let mut facts = Vec::new();
        for member in compiled {
            match check::facts(&member.path, &member.bytes) {
                Ok(found) => facts.push(found),
                Err(err) => problems.push(format!(
                    "{}: is no shared library for x86-64 that the check can read: {err}",
                    member.path
                )),
            }
        }
        let subject =
            Subject { libs_dirs: check::libs_dirs(&name.distribution), abi3: name.abi3() };
        problems.extend(
            check::check_wheel(&facts, policy, python, &subject).iter().map(ToString::to_string),
        );
    }
    let info = match dist_info(members) {
        Ok(info) => info,
        Err(err) => {
            problems.push(err);
            return problems;
        }
    };
    let wanted = recipe::dist_info(&name.distribution, &name.version);
    if info != wanted {
        problems.push(format!("its .dist-info folder is {info}, not {wanted}"));
    }
    match members.iter().find(|member| member.path == format!("{info}/WHEEL")) {
        Some(wheel) => {
            problems.extend(tag_problems(
                name,
                &String::from_utf8_lossy(&wheel.bytes),
                &policy.tag,
            ));
        }
        None => problems.push(format!("the wheel has no {info}/WHEEL")),
    }
    problems
}

/// `ob wheels check FILE.whl`: the wheel's tag, and the policy for each
/// compiled file in it.
fn check_file(ctx: &Ctx, file: &Path) -> Result<()> {
    let base = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let name = WheelName::parse(base).map_err(Error::new)?;
    let policy = load_policy(ctx)?;
    // What a wheel of Python alone has no use for.
    let exports = if name.pure() {
        PythonExports::default()
    } else {
        let line = name.line().map_err(Error::new)?;
        let python = Python::of(ctx, &line)?;
        python.check_built()?;
        load_python(&python, name.abi3().then_some(line.as_str()))?
    };
    let bytes = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
    let members =
        archive::read(&bytes).map_err(|err| Error::new(format!("{}: {err}", file.display())))?;
    let mut problems = inspect(&members, &name, &policy, &exports);
    problems.extend(record_problems(&members));
    if problems.is_empty() {
        println!("{base}: follows the policy of {}", policy.tag);
        Ok(())
    } else {
        Err(Error::new(format!(
            "{base} breaks the policy of {}:\n  {}",
            policy.tag,
            problems.join("\n  ")
        )))
    }
}

/// The first thing wrong with a wheel's `RECORD`: that it has none, or a
/// file it does not list or lists with another hash or size.
fn record_problems(members: &[Member]) -> Option<String> {
    let info = match dist_info(members) {
        Ok(info) => info,
        Err(err) => return Some(err),
    };
    let Some(record) = members.iter().find(|m| m.path == format!("{info}/RECORD")) else {
        return Some(format!("the wheel has no {info}/RECORD"));
    };
    let text = String::from_utf8_lossy(&record.bytes);
    let lines: BTreeSet<&str> = text.lines().collect();
    for member in members.iter().filter(|m| m.path != record.path) {
        let want = format!(
            "{},{},{}",
            member.path,
            archive::record_hash(&member.bytes),
            member.bytes.len()
        );
        if !lines.contains(want.as_str()) {
            return Some(format!("RECORD does not list {} as it is", member.path));
        }
    }
    None
}

/// What of a build is kept in `wheels.json`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub file: String,
    pub sha256: String,
    pub size: u64,
    pub project: String,
    pub version: String,
    /// The line of Python the wheel is built with: `3.12`.
    pub python: String,
    pub abi3: bool,
    /// A wheel of Python alone, which every line of Python takes.
    pub pure: bool,
    pub license: String,
    pub homepage: String,
    /// The sdist's address and SHA-256.
    pub sdist: String,
    pub sdist_sha256: String,
    /// For a package under a license of the GPL's family built with
    /// patches, the file of them the catalog publishes beside the sdist
    /// (in `target/wheels/sources`), and its SHA-256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patches: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patches_sha256: Option<String>,
    /// The ports whose static libraries it links.
    pub links: Vec<String>,
    /// The modules the boot test imports, and its smoke check.
    pub imports: Vec<String>,
    pub smoke: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct Index {
    wheels: Vec<Entry>,
}

/// Where the wheels are, each line's in a folder of its own, with
/// `wheels.json`, which `ob catalog sign` signs into the catalog (ADR
/// 0916).
pub fn dir(ctx: &Ctx) -> PathBuf {
    ctx.out.join(OUT)
}

/// Where the sdists the wheels are built from are kept once fetched,
/// which the catalog publishes beside the wheels whose license asks for
/// it (ADR 0916).
pub fn sources_dir(ctx: &Ctx) -> PathBuf {
    ctx.target.join(OUT).join("sources")
}

/// Where the wheels of Python `line` are.
fn line_dir(ctx: &Ctx, line: &str) -> PathBuf {
    ctx.out.join(OUT).join(line)
}

/// The stamp of what a wheel is built from, which the wheel's file keeps
/// beside it: the recipe, its patches, the build requirements, the policy
/// and the code that checks and writes the wheel, the scripts of the
/// environment and the stamps of the ports it counts on.
fn stamp(
    ctx: &Ctx,
    toolchain: &Toolchain,
    recipe: &Recipe,
    dir: &Path,
    line: &str,
) -> Result<String> {
    let mut hash = Sha256::new();
    let mut feed = |label: &str, bytes: &[u8]| {
        hash.update(label.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    let read = |path: &Path| std::fs::read(path).context(|| format!("reading {}", path.display()));
    feed("recipe", &read(&dir.join("recipe.toml"))?);
    // The recipe holds each version's sdist, but only this one is built.
    feed("version", recipe.version.as_bytes());
    feed("sdist", recipe.source.sha256.as_bytes());
    for file in patches_of(dir, &recipe.version)? {
        feed("patch", &read(&file)?);
    }
    feed(
        "requirements",
        &read(&ctx.root.join(FOLDER).join(format!("build-requirements-{line}.txt")))?,
    );
    feed("policy", check::DUKOVO_1_0.as_bytes());
    for (label, code) in CHECK_CODE {
        feed(label, code);
    }
    feed("sitecustomize", SITECUSTOMIZE.as_bytes());
    feed("toolchain", toolchain.identity().as_bytes());
    let python = Python::of(ctx, line)?;
    let mut ports = vec![python.port.clone(), "mlibc".to_string(), "llvm-runtimes".to_string()];
    ports.extend(recipe.links.iter().cloned());
    if recipe.backend == Backend::Maturin {
        // What builds it, and the crates it is patched with.
        ports.extend(["maturin", "rust-crates", "rust-std"].map(String::from));
    }
    for port in ports {
        let file = ctx.out.join("ports").join(format!("{port}.stamp"));
        feed(&port, std::fs::read_to_string(&file).unwrap_or_default().as_bytes());
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// The patches that apply to one version of a project: the `.patch` files
/// of `patches/`, and then those of `patches/<version>/` when the folder is
/// there, which belong to that version only (a project built in more than
/// one version, `[[also]]`, keeps each version's own patches there, as a
/// patch of one version applied to another could take a fuzz it should not).
fn patches_of(dir: &Path, version: &str) -> Result<Vec<PathBuf>> {
    let patches = dir.join("patches");
    let mut files = Vec::new();
    if patches.is_dir() {
        files = ports::patch_files(&patches)?;
        let own = patches.join(version);
        if own.is_dir() {
            files.extend(ports::patch_files(&own)?);
        }
    }
    Ok(files)
}

/// `ob wheels [PROJECT...]`: each recipe asked for, for each line of
/// Python it names, and the files that describe them all.
pub fn build_all(ctx: &Ctx, projects: &[String]) -> Result<()> {
    let all = recipes(ctx)?;
    for project in projects {
        if !all.iter().any(|(recipe, _)| &recipe.name == project) {
            bail!("wheels/ has no recipe for {project}; `./ob wheels --list` lists them");
        }
    }
    let toolchain = ports::find_toolchain(ctx)?;
    let policy = load_policy(ctx)?;
    // The index lists the wheels of the recipes as they are now: each one
    // asked for, built if it is not up to date, and each other that is.
    let mut wheels = Vec::new();
    let mut files = BTreeSet::new();
    for (recipe, dir) in &all {
        let asked = projects.is_empty() || projects.contains(&recipe.name);
        for line in recipe.built_with() {
            files.insert(line_dir(ctx, line).join(wheel_file(recipe, line, &policy)?));
            if asked {
                wheels.push(build_wheel(ctx, &toolchain, &policy, recipe, dir, line)?);
            } else {
                wheels.extend(up_to_date(ctx, &toolchain, &policy, recipe, dir, line)?);
            }
        }
    }
    remove_stale(ctx, &files)?;
    wheels.sort_by(|a, b| a.file.cmp(&b.file));
    let index = Index { wheels };
    let index_file = ctx.out.join(OUT).join(INDEX);
    let json = serde_json::to_string_pretty(&index)
        .map_err(|err| Error::new(format!("writing {INDEX}: {err}")))?;
    ports::write_file(&index_file, &format!("{json}\n"))?;
    let epoch = all.iter().map(|(recipe, _)| recipe.source.epoch).max().unwrap_or_default();
    ports::write_file(&ctx.out.join(OUT).join(SBOM), &spdx(ctx, &index.wheels, epoch)?)?;
    Ok(())
}

/// The file name of the wheel of `recipe` for `line`.
fn wheel_file(recipe: &Recipe, line: &str, policy: &Policy) -> Result<String> {
    let tag = recipe::wheel_tag(line, recipe.abi3.is_some(), recipe.pure, &policy.tag)
        .map_err(Error::new)?;
    Ok(recipe::wheel_file(&recipe.name, &recipe.version, &tag))
}

/// What `wheels.json` says of the wheel `file` of `recipe` for `line`,
/// whose bytes are `bytes`.
fn entry(
    ctx: &Ctx,
    recipe: &Recipe,
    dir: &Path,
    line: &str,
    file: &str,
    bytes: &[u8],
) -> Result<Entry> {
    let (patches, patches_sha256) = match publish_patches(ctx, recipe, dir)? {
        Some((name, sha256)) => (Some(name), Some(sha256)),
        None => (None, None),
    };
    Ok(Entry {
        file: file.to_string(),
        sha256: hex(&Sha256::digest(bytes)),
        size: bytes.len() as u64,
        project: recipe.name.clone(),
        version: recipe.version.clone(),
        python: line.to_string(),
        abi3: recipe.abi3.is_some(),
        pure: recipe.pure,
        license: recipe.license.clone(),
        homepage: recipe.homepage.clone(),
        sdist: recipe.source.url.clone(),
        sdist_sha256: recipe.source.sha256.clone(),
        patches,
        patches_sha256,
        links: recipe.links.clone(),
        imports: recipe.imports.clone(),
        smoke: recipe.smoke.clone(),
    })
}

/// The sentence of a license manifest that says where the patches of a
/// wheel under a license of the GPL's family are: with the sdist, they are
/// its Corresponding Source.
pub fn patches_note(name: &str, sha256: Option<&str>) -> String {
    let sum = sha256.map_or_else(String::new, |sum| format!(" (SHA-256 {sum})"));
    format!(
        "Dukovo builds it with patches to the sdist, which with the sdist are its Corresponding \
         Source: {}{}{name}{sum}.",
        crate::catalog::URL,
        dkv::wheels::SOURCES
    )
}

/// For a recipe under a license of the GPL's family with patches, writes
/// them as one file beside its sdist in `target/wheels/sources`, which `ob
/// catalog sign` publishes next to the sdist, so that what is offered is
/// the Corresponding Source of the wheel; gives its name and SHA-256. None
/// for a recipe with no patches, or under another license.
fn publish_patches(ctx: &Ctx, recipe: &Recipe, dir: &Path) -> Result<Option<(String, String)>> {
    if !dkv::wheels::copyleft(&recipe.license) {
        return Ok(None);
    }
    let files = patches_of(dir, &recipe.version)?;
    if files.is_empty() {
        return Ok(None);
    }
    let bytes = patches::archive(&dir.join("patches"), &files)?;
    let name = patches::file_name(&recipe.source.url);
    let file = sources_dir(ctx).join(&name);
    if std::fs::read(&file).ok().as_deref() != Some(&bytes) {
        process::create_dir(&sources_dir(ctx))?;
        std::fs::write(&file, &bytes).context(|| format!("writing {}", file.display()))?;
    }
    Ok(Some((name, hex(&Sha256::digest(&bytes)))))
}

/// The entry of the wheel of `recipe` for `line` if `out/wheels` holds it
/// built from what it is made of now, as its stamp says.
fn up_to_date(
    ctx: &Ctx,
    toolchain: &Toolchain,
    policy: &Policy,
    recipe: &Recipe,
    dir: &Path,
    line: &str,
) -> Result<Option<Entry>> {
    let file = wheel_file(recipe, line, policy)?;
    let output = line_dir(ctx, line).join(&file);
    let stamped = std::fs::read_to_string(line_dir(ctx, line).join(format!("{file}.stamp")));
    if !output.is_file() || stamped.ok() != Some(stamp(ctx, toolchain, recipe, dir, line)?) {
        return Ok(None);
    }
    let bytes = std::fs::read(&output).context(|| format!("reading {}", output.display()))?;
    entry(ctx, recipe, dir, line, &file, &bytes).map(Some)
}

/// Removes the wheels in `out/wheels`, and their stamps, that are not
/// `files`, the wheels of the recipes as they are now: those of a recipe
/// that has gone, or of another version of one.
fn remove_stale(ctx: &Ctx, files: &BTreeSet<PathBuf>) -> Result<()> {
    let out = ctx.out.join(OUT);
    let Ok(folders) = std::fs::read_dir(&out) else {
        return Ok(());
    };
    for folder in folders.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
        // The build environments are in `env`, and hold no wheel of ours.
        if !folder.is_dir() || folder.file_name().is_some_and(|name| name == "env") {
            continue;
        }
        let entries =
            std::fs::read_dir(&folder).context(|| format!("reading {}", folder.display()))?;
        for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
            let name = name.unwrap_or_default();
            let wheel = name.strip_suffix(".stamp").unwrap_or(&name);
            let wheel = Path::new(wheel);
            if wheel.extension().is_some_and(|ext| ext == "whl")
                && !files.contains(&folder.join(wheel))
            {
                std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Fails, saying which wheels, if `./ob wheels` has not built each wheel of
/// each recipe as the recipes and ports are now: what a test that installs
/// them needs, and no test builds them for itself.
///
/// # Errors
///
/// If a wheel is missing or was built from something that has changed.
pub fn require_built(ctx: &Ctx) -> Result<()> {
    let toolchain = ports::find_toolchain(ctx)?;
    let policy = load_policy(ctx)?;
    let mut stale = Vec::new();
    for (recipe, dir) in recipes(ctx)? {
        for line in recipe.built_with() {
            if up_to_date(ctx, &toolchain, &policy, &recipe, &dir, line)?.is_none() {
                stale.push(format!("{} {} for Python {line}", recipe.name, recipe.version));
            }
        }
    }
    if stale.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = stale.iter().take(5).map(String::as_str).collect();
    let more = if stale.len() > shown.len() {
        format!(" and {} more", stale.len() - shown.len())
    } else {
        String::new()
    };
    Err(Error::new(format!(
        "{} wheels are missing or out of date: {}{more}; run `./ob wheels`",
        stale.len(),
        shown.join(", ")
    )))
}

/// One recipe built for one line of Python: the wheel in
/// `out/wheels/<line>/`, checked.
fn build_wheel(
    ctx: &Ctx,
    toolchain: &Toolchain,
    policy: &Policy,
    recipe: &Recipe,
    dir: &Path,
    line: &str,
) -> Result<Entry> {
    let python = Python::of(ctx, line)?;
    python.check_built()?;
    if let Some(built) = up_to_date(ctx, toolchain, policy, recipe, dir, line)? {
        return Ok(built);
    }
    let abi3 = recipe.abi3.is_some();
    let file = wheel_file(recipe, line, policy)?;
    let out_dir = line_dir(ctx, line);
    let output = out_dir.join(&file);
    let stamp_file = out_dir.join(format!("{file}.stamp"));
    let stamp = stamp(ctx, toolchain, recipe, dir, line)?;
    step(&format!("Building wheel {} {} for Python {line}", recipe.name, recipe.version));
    check_toolchain(ctx, recipe)?;
    let env = ensure_env(ctx, &python)?;
    let sdist = fetch_sdist(ctx, recipe)?;
    let work = ctx
        .target
        .join(OUT)
        .join("work")
        .join(format!("{}-{}-{line}", recipe.name, recipe.version));
    if work.exists() {
        std::fs::remove_dir_all(&work).context(|| format!("removing {}", work.display()))?;
    }
    let src = work.join("src");
    process::create_dir(&src)?;
    process::run(
        ctx,
        Command::new("tar")
            .arg("-xzf")
            .arg(&sdist)
            .arg("-C")
            .arg(&src)
            .args(["--strip-components=1", "--no-same-owner"]),
    )?;
    // The backend is the build's: the recipe's patches may name another than
    // the sdist's (tiktoken's setuptools-rust, which the build has not, for
    // maturin).
    ports::apply_patch_files(ctx, &patches_of(dir, &recipe.version)?, &src)?;
    check_backend(&src, recipe)?;
    let dist = work.join("dist");
    process::create_dir(&dist)?;
    if recipe.backend == Backend::Maturin {
        fetch_crates(ctx, toolchain, &src.join(&recipe.crates))?;
    }
    let mut cmd = Command::new(env.join("bin/python"));
    cmd.args(["-m", "build", "--wheel", "--no-isolation", "--skip-dependency-check", "--outdir"])
        .arg(&dist)
        .current_dir(&work);
    let build = Build { ctx, toolchain, python: &python, env: &env, recipe, work: &work };
    build.environment(&mut cmd)?;
    build.backend(&mut cmd)?;
    cmd.arg(&src);
    process::run(ctx, &mut cmd)?;
    let built = single_wheel(&dist)?;
    let bytes = std::fs::read(&built).context(|| format!("reading {}", built.display()))?;
    let wheel = finish(
        ctx,
        toolchain,
        policy,
        &python,
        recipe,
        &file,
        &bytes,
        abi3.then_some(line),
        &work,
    )?;
    process::create_dir(&out_dir)?;
    std::fs::write(&output, &wheel).context(|| format!("writing {}", output.display()))?;
    ports::write_file(&stamp_file, &stamp)?;
    let _ = std::fs::remove_dir_all(&work);
    entry(ctx, recipe, dir, line, &file, &wheel)
}

/// Fails, saying what to build, if a program or library the recipe's build
/// needs of the ports is not there.
fn check_toolchain(ctx: &Ctx, recipe: &Recipe) -> Result<()> {
    let mut needed = Vec::new();
    if !recipe.pure {
        needed.push(libcxx_dir(ctx).join("libc++.so"));
    }
    if recipe.backend == Backend::Maturin {
        needed.push(maturin_dir(ctx).join("maturin"));
    }
    for path in needed {
        if !path.exists() {
            return Err(Error::new(format!(
                "{} is not there, and wheels/{} needs it",
                path.display(),
                recipe.name
            ))
            .hint("run `./ob ports`"));
        }
    }
    Ok(())
}

/// Lowercase hexadecimal.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The one wheel the backend wrote in `dist`.
fn single_wheel(dist: &Path) -> Result<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dist)
        .context(|| format!("reading {}", dist.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "whl"))
        .collect();
    match (found.pop(), found.is_empty()) {
        (Some(wheel), true) => Ok(wheel),
        _ => Err(Error::new(format!(
            "the build did not write exactly one wheel to {}",
            dist.display()
        ))),
    }
}

/// The wheel the backend wrote, checked, stripped and written again: the
/// bytes of the wheel `file`.
#[allow(clippy::too_many_arguments)] // The build's own parts, each used once.
fn finish(
    ctx: &Ctx,
    toolchain: &Toolchain,
    policy: &Policy,
    python: &Python,
    recipe: &Recipe,
    file: &str,
    bytes: &[u8],
    abi3: Option<&str>,
    work: &Path,
) -> Result<Vec<u8>> {
    let name = WheelName::parse(file).map_err(Error::new)?;
    let mut members =
        archive::read(bytes).map_err(|err| Error::new(format!("the wheel built: {err}")))?;
    let exports = if name.pure() { PythonExports::default() } else { load_python(python, abi3)? };
    let refuse = |problems: Vec<String>| -> Result<()> {
        if problems.is_empty() {
            return Ok(());
        }
        Err(Error::new(format!(
            "{} {} for Python {} breaks the policy of {}:\n  {}",
            recipe.name,
            recipe.version,
            python.line,
            policy.tag,
            problems.join("\n  ")
        )))
    };
    if abi3.is_some() {
        retag(&mut members, &name)?;
    }
    refuse(inspect(&members, &name, policy, &exports))?;
    add_licenses_of_linked(ctx, recipe, &mut members)?;
    // What a package wrote of where it was built into its own files (numpy
    // writes its compilers and flags into `__config__.py`) is the same
    // wherever the checkout is.
    let names = path_names(ctx, work);
    for member in &mut members {
        if let Some(text) = scrubbed(&member.bytes, &names) {
            member.bytes = text.into_bytes();
        }
    }
    // Stripped as python3 is, but for what a link needs.
    let scratch = ctx.target.join(OUT).join("scratch");
    process::create_dir(&scratch)?;
    for (index, member) in members.iter_mut().enumerate().filter(|(_, m)| is_elf(&m.bytes)) {
        let (from, to) =
            (scratch.join(format!("in-{index}")), scratch.join(format!("out-{index}")));
        std::fs::write(&from, &member.bytes).context(|| format!("writing {}", from.display()))?;
        process::run(
            ctx,
            Command::new(toolchain.bin().join(format!("{}-strip", ports::TRIPLE)))
                .arg("--strip-unneeded")
                .arg("-o")
                .arg(&to)
                .arg(&from),
        )?;
        member.bytes = std::fs::read(&to).context(|| format!("reading {}", to.display()))?;
        member.mode = 0o755;
    }
    let _ = std::fs::remove_dir_all(&scratch);
    let wheel = renewed(members).map_err(Error::new)?;
    // What was written must read back with a RECORD that is right, and its
    // stripped files follow the policy as the backend's did.
    let again = archive::read(&wheel).map_err(Error::new)?;
    if let Some(wrong) = record_problems(&again) {
        return Err(Error::new(wrong));
    }
    refuse(inspect(&again, &name, policy, &exports))?;
    Ok(wheel)
}

/// The license and notice files of each port the recipe links, put into the
/// wheel as `<dist-info>/licenses/<port>/<file>`: the wheel holds that
/// code, and a wheel carries the licenses of what it holds (the port's own
/// license expression is in the SBOM, `wheels.spdx`).
fn add_licenses_of_linked(ctx: &Ctx, recipe: &Recipe, members: &mut Vec<Member>) -> Result<()> {
    if recipe.links.is_empty() {
        return Ok(());
    }
    let info = dist_info(members).map_err(Error::new)?;
    let all = ports::recipes(ctx)?;
    for port in &recipe.links {
        let (linked, dir) =
            all.iter().find(|(candidate, _)| &candidate.name == port).ok_or_else(|| {
                Error::new(format!("{}: it links port {port}, which there is none of", recipe.name))
            })?;
        let source = ports::fetch_source(ctx, linked)?.ok_or_else(|| {
            Error::new(format!(
                "{}: port {port} has no source to take its license from",
                recipe.name
            ))
        })?;
        let notices = crate::licenses::port_notices(linked, &source, dir);
        if notices.is_empty() {
            return Err(Error::new(format!(
                "port {port} has no license file to put in {}",
                recipe.name
            )));
        }
        for (file, name) in notices.iter().zip(crate::licenses::notice_names(&notices)) {
            let bytes = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
            members.push(Member {
                path: format!("{info}/licenses/{port}/{name}"),
                bytes,
                mode: 0o644,
            });
        }
    }
    Ok(())
}

/// Makes an `abi3` wheel say the tag it is named for. A package in Rust names
/// the oldest Python its crate supports (`cp310-abi3`, from PyO3's
/// `abi3-py310`), and Dukovo has the lines of its ports only: the wheel is
/// the stable ABI of the line that built it, as its recipe says (`abi3 =
/// "3.12"`), and its file and its `WHEEL` agree on that.
///
/// Only that tag is rewritten: every `Tag:` line must be `cp3N-abi3-` and
/// the platform of the name, with N no newer than the line, and the wheel
/// must hold no module built for one version (`.cpython-312-`), which the
/// stable ABI does not allow. A build that is not the stable ABI is refused
/// here and not labeled as it.
fn retag(members: &mut [Member], name: &WheelName) -> Result<()> {
    let line = name.line().map_err(Error::new)?;
    let minor: u32 = line
        .trim_start_matches("3.")
        .parse()
        .map_err(|_| Error::new(format!("`{}` has no minor version", name.python)))?;
    if let Some(module) = members.iter().find(|m| m.path.contains(".cpython-3")) {
        return Err(Error::new(format!(
            "{} is an abi3 wheel, yet it holds {}, built for one version of Python",
            name.distribution, module.path
        )));
    }
    let info = dist_info(members).map_err(Error::new)?;
    let path = format!("{info}/WHEEL");
    let wanted = format!("Tag: {}-{}-{}", name.python, name.abi, name.platform);
    let member = members
        .iter_mut()
        .find(|member| member.path == path)
        .ok_or_else(|| Error::new(format!("the wheel built has no {path}")))?;
    let text = String::from_utf8_lossy(&member.bytes).into_owned();
    let mut changed = String::with_capacity(text.len());
    let mut tags = 0;
    for line in text.split_inclusive('\n') {
        if let Some(tag) = line.strip_prefix("Tag: ") {
            let tag = tag.trim_end();
            if !abi3_tag_of_no_newer_line(tag, &name.platform, minor) {
                return Err(Error::new(format!(
                    "{} is built as `{tag}`, not for the stable ABI of {} (cp3N-abi3-{}, N up to {minor})",
                    name.distribution, name.python, name.platform
                )));
            }
            let end = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
            changed.push_str(&wanted);
            changed.push_str(end);
            tags += 1;
        } else {
            changed.push_str(line);
        }
    }
    if tags == 0 {
        return Err(Error::new(format!("{path} has no Tag")));
    }
    member.bytes = changed.into_bytes();
    Ok(())
}

/// Whether `tag` is `cp3N-abi3-<platform>` for an N of `minor` or older.
fn abi3_tag_of_no_newer_line(tag: &str, platform: &str, minor: u32) -> bool {
    let parts: Vec<&str> = tag.split('-').collect();
    let [python, "abi3", tag_platform] = parts.as_slice() else {
        return false;
    };
    *tag_platform == platform
        && python
            .strip_prefix("cp3")
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|n| n <= minor)
}

/// The files of a wheel with their `RECORD` made again, in order, and
/// written as an archive that is the same on every run.
///
/// # Errors
///
/// If the wheel has no one `.dist-info` folder, or is too big.
pub fn renewed(mut members: Vec<Member>) -> std::result::Result<Vec<u8>, String> {
    let info = dist_info(&members)?;
    let record = format!("{info}/RECORD");
    // A signature of the backend's own would not hold for the new bytes.
    members.retain(|m| {
        m.path != record
            && m.path != format!("{info}/RECORD.jws")
            && m.path != format!("{info}/RECORD.p7s")
    });
    members.sort_by(|a, b| a.path.cmp(&b.path));
    let text = archive::record(&info, &members);
    members.push(Member { path: record, bytes: text.into_bytes(), mode: 0o644 });
    archive::zip(&members)
}

/// Fetches the sdist of `recipe` into `target/wheels/sources` once, and
/// checks its SHA-256.
fn fetch_sdist(ctx: &Ctx, recipe: &Recipe) -> Result<PathBuf> {
    let name = recipe.source.url.rsplit('/').next().unwrap_or_default();
    let dir = sources_dir(ctx);
    let file = dir.join(name);
    if file.is_file() && process::sha256(ctx, &file)? == recipe.source.sha256 {
        return Ok(file);
    }
    step(&format!("Fetching {name} from PyPI"));
    process::create_dir(&dir)?;
    let partial = dir.join(format!("{name}.partial"));
    process::run(
        ctx,
        Command::new("curl")
            .args(process::CURL_DOWNLOAD)
            .arg("-o")
            .arg(&partial)
            .arg(&recipe.source.url),
    )?;
    let sum = process::sha256(ctx, &partial)?;
    if sum != recipe.source.sha256 {
        let _ = std::fs::remove_file(&partial);
        return Err(Error::new(format!(
            "{} has SHA-256 {sum}, not the {} the recipe pins; not using it",
            recipe.source.url, recipe.source.sha256
        )));
    }
    std::fs::rename(&partial, &file).context(|| format!("moving it to {}", file.display()))?;
    Ok(file)
}

/// The backend `pyproject.toml` of the unpacked sdist names must be the
/// recipe's (a project without one is setuptools'), and one the sdist keeps
/// in its own tree must be the one the recipe names (`in_tree_backend`).
fn check_backend(src: &Path, recipe: &Recipe) -> Result<()> {
    let file = src.join("pyproject.toml");
    let named = match std::fs::read_to_string(&file) {
        Ok(text) => backend_of(&text, recipe.in_tree_backend.as_deref())
            .map_err(|err| Error::new(format!("{}: {err}", file.display())))?,
        Err(_) => Some(Backend::Setuptools),
    };
    if named == Some(recipe.backend) {
        Ok(())
    } else {
        Err(Error::new(format!(
            "wheels/{}: the recipe says {:?} builds it, its pyproject.toml says {named:?}",
            recipe.name, recipe.backend
        )))
    }
}

/// The backend of a `pyproject.toml`, if it names one that is known: a
/// file with no `build-backend` is setuptools', and so is the one the
/// recipe names as the sdist's own (`in_tree`), if `backend-path` says the
/// sdist keeps it.
///
/// # Errors
///
/// If the text is not TOML.
pub fn backend_of(
    text: &str,
    in_tree: Option<&str>,
) -> std::result::Result<Option<Backend>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|err| err.to_string())?;
    let system = table.get("build-system");
    let named = system.and_then(|system| system.get("build-backend")).and_then(toml::Value::as_str);
    let kept = system
        .and_then(|system| system.get("backend-path"))
        .and_then(toml::Value::as_array)
        .is_some_and(|paths| !paths.is_empty());
    Ok(match named {
        None => Some(Backend::Setuptools),
        Some(name) if kept && in_tree == Some(name) => Some(Backend::Setuptools),
        Some(name) => Backend::named(name),
    })
}

/// The virtual environment of the build Python of `python`'s line, made
/// again when its requirements, its Python or its scripts changed.
pub(crate) fn ensure_env(ctx: &Ctx, python: &Python) -> Result<PathBuf> {
    let env = ctx.out.join(OUT).join("env").join(&python.line);
    let requirements =
        ctx.root.join(FOLDER).join(format!("build-requirements-{}.txt", python.line));
    let text = std::fs::read_to_string(&requirements)
        .context(|| format!("reading {}", requirements.display()))?;
    let ported =
        std::fs::read_to_string(ctx.out.join("ports").join(format!("{}.stamp", python.port)))
            .unwrap_or_default();
    let mut hash = Sha256::new();
    for part in [text.as_str(), SITECUSTOMIZE, ported.as_str()] {
        hash.update(part.as_bytes());
        hash.update([0]);
    }
    let want = format!("{:x}", hash.finalize());
    let stamp = env.join(".stamp");
    if std::fs::read_to_string(&stamp).ok().as_deref() == Some(want.as_str()) {
        return Ok(env);
    }
    step(&format!("Making the build environment for Python {}", python.line));
    if env.exists() {
        std::fs::remove_dir_all(&env).context(|| format!("removing {}", env.display()))?;
    }
    process::create_dir(env.parent().unwrap_or(&env))?;
    process::run(ctx, Command::new(python.build_python()).args(["-m", "venv"]).arg(&env))?;
    // pip fetches the pinned requirements, each checked against its hash,
    // and builds nothing: the build that follows needs no network.
    let cache = ctx.target.join(OUT).join("pip-cache");
    process::run(
        ctx,
        Command::new(env.join("bin/python"))
            .args(["-m", "pip", "install", "--require-hashes", "--only-binary=:all:", "--no-deps"])
            .args(["--disable-pip-version-check", "--no-input", "-r"])
            .arg(&requirements)
            .env("PIP_CACHE_DIR", cache),
    )?;
    // A requirement the file leaves out would fail in the middle of a build.
    process::run(
        ctx,
        Command::new(env.join("bin/python")).args([
            "-m",
            "pip",
            "check",
            "--disable-pip-version-check",
        ]),
    )?;
    // maturin's Python front end is what the build tool asks for; its
    // program is PyPI's, which does not know Dukovo: the toolchain's is
    // the one a build runs (ADR 0914).
    let _ = std::fs::remove_file(env.join("bin/maturin"));
    let site = std::fs::read_dir(env.join("lib"))
        .context(|| format!("reading {}", env.join("lib").display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path().join("site-packages")))
        .find(|path| path.is_dir())
        .ok_or_else(|| Error::new(format!("{} has no site-packages", env.display())))?;
    ports::write_file(&site.join("sitecustomize.py"), SITECUSTOMIZE)?;
    // The target's sysconfig data alone, in a folder of its own, which is
    // what PyO3 reads for the Python it builds for (with the
    // build-details.json of the lines that write one).
    let target = env.join("target");
    process::create_dir(&target)?;
    let mut copied = false;
    for entry in std::fs::read_dir(python.sysconfigdata())
        .context(|| format!("reading {}", python.sysconfigdata().display()))?
        .filter_map(std::result::Result::ok)
    {
        let file = entry.file_name().to_string_lossy().into_owned();
        if file.starts_with(&format!("{SYSCONFIGDATA}."))
            || file.starts_with("_sysconfig_vars__radix")
            || file == "build-details.json"
        {
            process::copy(&entry.path(), &target.join(&file))?;
            copied |= Path::new(&file).extension().is_some_and(|ext| ext == "py");
        }
    }
    if !copied {
        return Err(Error::new(format!(
            "{} has no {SYSCONFIGDATA}.py: port {} has not built it",
            python.sysconfigdata().display(),
            python.port
        )));
    }
    ports::write_file(&stamp, &want)?;
    Ok(env)
}

/// What one build is given: the build Python's environment and the folder
/// the build works in.
struct Build<'a> {
    ctx: &'a Ctx,
    toolchain: &'a Toolchain,
    python: &'a Python,
    env: &'a Path,
    recipe: &'a Recipe,
    work: &'a Path,
}

/// The folder of a port's headers (`include`) and static libraries
/// (`libraries`) that a recipe links: the port's `for-bundles` folder when
/// it keeps one (openssl does, as its static libraries are not in the
/// sysroot), else the sysroot's `system` folder, where the ports install
/// theirs.
///
/// # Errors
///
/// If the port has built neither, which says what to build.
fn linked_dir(ctx: &Ctx, port: &str) -> Result<PathBuf> {
    let kept = ports::info_dir(ctx, port).join("for-bundles");
    if kept.join("include").is_dir() {
        return Ok(kept);
    }
    let sysroot = ctx.out.join("sysroot/system");
    if sysroot.join("libraries").is_dir() && sysroot.join("include").is_dir() {
        return Ok(sysroot);
    }
    Err(Error::new(format!(
        "port {port} has installed no headers and libraries for a wheel to link; \
         run `./ob ports {port}`"
    )))
}

/// The folder of `libc++.so`, the link that a dynamic C++ link of the
/// build names with `-L`: the sysroot has none, so that the ports' C++
/// links stay static (ADR 0919).
fn libcxx_dir(ctx: &Ctx) -> PathBuf {
    ctx.out.join("ports/llvm-runtimes/for-bundles/libraries")
}

/// The patched maturin's folder, which the maturin port installs into the
/// toolchain (ADR 0914).
fn maturin_dir(ctx: &Ctx) -> PathBuf {
    ctx.out.join("toolchain/maturin/bin")
}

/// Where Cargo keeps the crates a build fetches: in the wheels' cache, so
/// that CI can keep it and a second build needs no network.
fn cargo_home(ctx: &Ctx) -> PathBuf {
    ctx.target.join(OUT).join("cargo")
}

/// `dir`, and the path it leads to if that is another: a compiler writes
/// down either.
fn named_twice(dir: &Path) -> Vec<PathBuf> {
    let mut names = vec![dir.to_path_buf()];
    names.extend(dir.canonicalize().ok().filter(|real| real != dir));
    names
}

/// The flags that make a C or C++ compiler write the names of the
/// checkout, the build directory and this build's work folder
/// ([`WORK_NAME`]) where it would write their paths. The work folder comes
/// last, as the compilers take the last map that matches.
fn c_maps(ctx: &Ctx, work: &Path) -> Vec<String> {
    let mut flags = crate::repro::cc_flags(ctx);
    flags.extend(
        named_twice(work)
            .iter()
            .map(|dir| format!("-ffile-prefix-map={}={WORK_NAME}", dir.display())),
    );
    flags
}

/// The same for rustc, with the build's Cargo home as well, in which it
/// finds the crates.
fn rust_maps(ctx: &Ctx, work: &Path) -> Vec<String> {
    let mut flags = crate::repro::rustc_flags(ctx);
    for (dir, name) in [(cargo_home(ctx), CARGO_NAME), (work.to_path_buf(), WORK_NAME)] {
        flags.extend(
            named_twice(&dir)
                .iter()
                .map(|dir| format!("--remap-path-prefix={}={name}", dir.display())),
        );
    }
    flags
}

/// The folders a build reads and writes, and the names a wheel gives them
/// (the compilers' own, [`c_maps`] and [`rust_maps`]), the longest path
/// first, so that a folder inside another is named for itself.
fn path_names(ctx: &Ctx, work: &Path) -> Vec<(String, &'static str)> {
    let mut names: Vec<(String, &'static str)> = crate::repro::maps(ctx)
        .into_iter()
        .map(|(dir, name)| (dir.display().to_string(), name))
        .collect();
    for (dir, name) in [(cargo_home(ctx), CARGO_NAME), (work.to_path_buf(), WORK_NAME)] {
        names.extend(named_twice(&dir).iter().map(|dir| (dir.display().to_string(), name)));
    }
    names.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.len()));
    names
}

/// `bytes` as the text it is, with each folder of `names` written as its
/// name, if it is text that names one; none for a compiled file and for a
/// file that names no folder of the build.
fn scrubbed(bytes: &[u8], names: &[(String, &'static str)]) -> Option<String> {
    if is_elf(bytes) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    if !names.iter().any(|(dir, _)| text.contains(dir.as_str())) {
        return None;
    }
    Some(names.iter().fold(text.to_string(), |text, (dir, name)| text.replace(dir.as_str(), name)))
}

/// The text of a setting of the recipe's `env` that adds to ours:
/// `ours`, then its own.
fn appended(ours: &str, recipe: &Recipe, name: &str) -> String {
    match recipe.env.get(name) {
        Some(value) => format!("{ours} {value}"),
        None => ours.to_string(),
    }
}

impl Build<'_> {
    /// What the build runs with: the environment of the build Python, the
    /// toolchain's compilers and the target's sysconfig, as 4.6 of the
    /// design lists them. Nothing of the build machine's environment
    /// reaches it but the search path's end.
    fn environment(&self, cmd: &mut Command) -> Result<()> {
        let (ctx, toolchain, recipe) = (self.ctx, self.toolchain, self.recipe);
        let sysroot = ctx.out.join("sysroot");
        let bin = toolchain.bin();
        let tool = |name: &str| bin.join(format!("{}-{name}", ports::TRIPLE));
        let mut path = Vec::new();
        // The toolchain's maturin, not the one a wheel of PyPI's brings.
        if recipe.backend == Backend::Maturin {
            path.push(maturin_dir(ctx));
        }
        path.extend([self.env.join("bin"), bin.clone()]);
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let headers = self.python.headers();
        // What the compilers write down of where they ran, as the wrappers
        // do for the checkout; and the C++ runtime a dynamic link takes.
        let maps = c_maps(ctx, self.work).join(" ");
        let mut cflags = format!("-I{} {maps}", headers.display());
        let mut ldflags = format!("-L{}", libcxx_dir(ctx).display());
        // The headers and static libraries of the ports it links.
        let mut seen = Vec::new();
        for port in &recipe.links {
            let linked = linked_dir(ctx, port)?;
            if !seen.contains(&linked) {
                cflags += &format!(" -I{}", linked.join("include").display());
                ldflags += &format!(" -L{}", linked.join("libraries").display());
                seen.push(linked);
            }
        }
        // A module that holds a port's static library keeps its symbols to
        // itself: a second module that links the same library, or a program
        // that loads it, would otherwise meet the first one's copy.
        if !recipe.links.is_empty() {
            ldflags += " -Wl,--exclude-libs,ALL";
        }
        cmd.env_clear()
            .env(
                "PATH",
                std::env::join_paths(path).map_err(|err| Error::new(format!("PATH: {err}")))?,
            )
            .env("HOME", self.work.join("home"))
            .env("TMPDIR", self.work)
            .env("LANG", "C.UTF-8")
            .env("TZ", "UTC")
            .env("SOURCE_DATE_EPOCH", recipe.source.epoch.to_string())
            .env("PYTHONHASHSEED", "0")
            .env("PYTHONNOUSERSITE", "1")
            .env("PIP_NO_INDEX", "1")
            // The backend sees Dukovo (sitecustomize.py).
            .env("DUKOVO_CROSS", "1")
            .env("DUKOVO_RELEASE", RELEASE)
            .env("DUKOVO_SYSCONFIGDATA_DIR", self.env.join("target"))
            .env("DUKOVO_INCLUDE", &headers)
            .env("_PYTHON_SYSCONFIGDATA_NAME", SYSCONFIGDATA)
            .env("_PYTHON_SYSCONFIGDATA_PATH", self.env.join("target"))
            .env("_PYTHON_HOST_PLATFORM", format!("dukovo-{RELEASE}-x86_64"))
            // The toolchain's compilers, and the libraries of the sysroot.
            .env("CC", toolchain.cc())
            .env("CXX", toolchain.cxx())
            .env("LDSHARED", format!("{} -shared", toolchain.cc().display()))
            .env("LDCXXSHARED", format!("{} -shared", toolchain.cxx().display()))
            .env("AR", tool("ar"))
            .env("NM", tool("nm"))
            .env("STRIP", tool("strip"))
            .env("READELF", tool("readelf"))
            .env("PKG_CONFIG_LIBDIR", sysroot.join("system/libraries/pkgconfig"))
            .env("PKG_CONFIG_SYSROOT_DIR", &sysroot)
            .env("CFLAGS", appended(&cflags, recipe, "CFLAGS"))
            .env("CXXFLAGS", appended(&cflags, recipe, "CXXFLAGS"))
            .env("LDFLAGS", appended(&ldflags, recipe, "LDFLAGS"));
        std::fs::create_dir_all(self.work.join("home"))
            .context(|| "making the build's home".to_string())?;
        // The recipe's own settings (recipe::reserved keeps it from the
        // ones above; its flags went after ours).
        for (name, value) in &recipe.env {
            if !matches!(name.as_str(), "CFLAGS" | "CXXFLAGS" | "LDFLAGS") {
                cmd.env(name, value);
            }
        }
        Ok(())
    }

    /// What the backend adds: for maturin, the Rust toolchain and the
    /// Python PyO3 builds for; for meson-python, the cross file; for
    /// scikit-build-core, the toolchain file of CMake. Settings of the
    /// recipe follow.
    fn backend(&self, cmd: &mut Command) -> Result<()> {
        match self.recipe.backend {
            Backend::Maturin => self.rust_environment(cmd)?,
            Backend::MesonPython => {
                let file = self.work.join("meson-cross.ini");
                ports::write_file(&file, &self.meson_cross())?;
                cmd.arg(format!("-Csetup-args=--cross-file={}", file.display()));
            }
            // CMake builds for Radix with the toolchain's file, which makes
            // the compilers and the sysroot its own.
            Backend::ScikitBuildCore => {
                let runs_python = self.work.join("runs-python");
                ports::write_script(&runs_python, &runs_python_script(self.env))?;
                cmd.env("CMAKE_TOOLCHAIN_FILE", self.toolchain.cmake_toolchain_file())
                    .env("CMAKE_CROSSCOMPILING_EMULATOR", runs_python);
            }
            _ => {}
        }
        for setting in &self.recipe.config_settings {
            cmd.arg(format!("-C{setting}"));
        }
        Ok(())
    }

    /// maturin builds with the toolchain's Cargo for Radix, for the
    /// target's Python that PyO3 reads from the sysconfig data, offline
    /// from the crates fetched into the build's Cargo home.
    fn rust_environment(&self, cmd: &mut Command) -> Result<()> {
        let (ctx, toolchain) = (self.ctx, self.toolchain);
        let home = std::env::var_os("HOME").unwrap_or_default();
        let rustup = std::env::var_os("RUSTUP_HOME")
            .map_or_else(|| Path::new(&home).join(".rustup"), PathBuf::from);
        // maturin, and Cargo through it, asks the compiler for the target's
        // `cfg` with no flags, and rustc knows a target of ours only among
        // unstable options.
        let rustc = self.work.join("rustc");
        ports::write_script(&rustc, &rustc_script())?;
        cmd.env("CARGO", toolchain.cargo())
            .env("RUSTC", rustc)
            .env("RUST_TARGET_PATH", ctx.root.join(crate::userspace::STD_TARGET_FOLDER))
            .env("RUSTUP_TOOLCHAIN", ports::rust_channel(ctx)?)
            .env("CARGO_HOME", cargo_home(ctx))
            .env("CARGO_NET_OFFLINE", "true")
            .env("RUSTUP_HOME", rustup)
            .env("PYO3_CROSS_LIB_DIR", self.env.join("target"))
            .env("PYO3_CROSS_PYTHON_VERSION", &self.python.line)
            .env("MATURIN_NO_INSTALL_RUST", "1")
            .envs(self.openssl()?)
            .env("MATURIN_PEP517_ARGS", format!("--offline --target {RUST_TARGET}"))
            .env("CARGO_ENCODED_RUSTFLAGS", rust_maps(ctx, self.work).join("\x1f"));
        // Cargo's crates have the identities they would have anywhere.
        let folders: Vec<(PathBuf, &str)> =
            [(cargo_home(ctx), CARGO_NAME), (self.work.to_path_buf(), WORK_NAME)]
                .iter()
                .flat_map(|(dir, name)| named_twice(dir).into_iter().map(move |dir| (dir, *name)))
                .collect();
        crate::rustc_wrapper::configure_with(ctx, cmd, &folders);
        Ok(())
    }

    /// What the openssl crates need to link the openssl port's static
    /// libraries (`OPENSSL_STATIC` and the folders), if the recipe links it.
    fn openssl(&self) -> Result<Vec<(&'static str, OsString)>> {
        if !self.recipe.links.iter().any(|port| port == "openssl") {
            return Ok(Vec::new());
        }
        let dir = linked_dir(self.ctx, "openssl")?;
        Ok(vec![
            ("OPENSSL_STATIC", "1".into()),
            ("OPENSSL_DIR", dir.clone().into()),
            ("OPENSSL_INCLUDE_DIR", dir.join("include").into()),
            ("OPENSSL_LIB_DIR", dir.join("libraries").into()),
        ])
    }

    /// Meson's cross file for Radix: the toolchain's compilers and tools,
    /// the build Python (which makes the backend see Dukovo), what a
    /// program cannot be run to tell (an x87 `long double` on x86-64, and
    /// that nothing built runs here), and the flags every build has.
    fn meson_cross(&self) -> String {
        let toolchain = self.toolchain;
        let tool = |name: &str| toolchain.bin().join(format!("{}-{name}", ports::TRIPLE));
        let list = |flags: Vec<String>| {
            flags.iter().map(|flag| format!("'{flag}'")).collect::<Vec<_>>().join(", ")
        };
        let compile = list(c_maps(self.ctx, self.work));
        let link = list(vec![format!("-L{}", libcxx_dir(self.ctx).display())]);
        format!(
            "# Written by ob (ob(1), WHEELS): Meson's cross file for Radix.\n\
             [binaries]\n\
             c = '{cc}'\n\
             cpp = '{cxx}'\n\
             ar = '{ar}'\n\
             strip = '{strip}'\n\
             nm = '{nm}'\n\
             pkg-config = 'pkg-config'\n\
             python = '{python}'\n\
             \n\
             [host_machine]\n\
             system = 'radix'\n\
             cpu_family = 'x86_64'\n\
             cpu = 'x86_64'\n\
             endian = 'little'\n\
             \n\
             [properties]\n\
             longdouble_format = 'INTEL_EXTENDED_16_BYTES_LE'\n\
             needs_exe_wrapper = true\n\
             \n\
             [built-in options]\n\
             c_args = [{compile}]\n\
             cpp_args = [{compile}]\n\
             c_link_args = [{link}]\n\
             cpp_link_args = [{link}]\n",
            cc = toolchain.cc().display(),
            cxx = toolchain.cxx().display(),
            ar = tool("ar").display(),
            strip = tool("strip").display(),
            nm = tool("nm").display(),
            python = self.env.join("bin/python").display(),
        )
    }
}

/// The compiler for a build in Rust: rustc, which takes the target of
/// Radix, `x86_64-unknown-radix`, only among unstable options, is told that
/// they are meant when it is given that target, as maturin and the crates
/// that read Cargo's configuration give it with no more (ADR 0914).
fn rustc_script() -> String {
    format!(
        "#!/bin/sh\n\
         # Written by ob (ob(1), WHEELS): rustc that takes {RUST_TARGET}.\n\
         custom=\n\
         for arg do\n\
         \t[ \"${{arg#--target=}}\" = '{RUST_TARGET}' ] && custom=yes\n\
         done\n\
         exec rustc ${{custom:+-Zunstable-options}} \"$@\"\n"
    )
}

/// What CMake runs the target's programs with. Since 4.1 it asks a Python
/// for its headers in a cross build only through this (its policy CMP0190),
/// and it gets the build's Python, which answers for the target's. No other
/// program is run: one made for Radix does not belong on the build machine.
fn runs_python_script(env: &Path) -> String {
    format!(
        "#!/bin/sh\n\
         # Written by ob (ob(1), WHEELS): runs the build's Python for CMake.\n\
         case $1 in\n\
         '{env}'/bin/python*) exec \"$@\" ;;\n\
         esac\n\
         echo \"only the build's Python runs on the build machine, not $1\" >&2\n\
         exit 126\n",
        env = env.display()
    )
}

/// What a package in Rust is built from: the crates of its `Cargo.lock`,
/// with each crate that the ports patch for Radix at the version of the
/// patched crate (target-lexicon 0.13.5 among them, ADR 0914), fetched into
/// the build's Cargo home, where the build then finds them with no network.
fn fetch_crates(ctx: &Ctx, toolchain: &Toolchain, src: &Path) -> Result<()> {
    let file = src.join("Cargo.lock");
    let patched = patched_crates(toolchain)?;
    let home = cargo_home(ctx);
    process::create_dir(&home)?;
    let channel = ports::rust_channel(ctx)?;
    let cargo = |args: &[&str]| {
        let mut cmd = Command::new("cargo");
        cmd.args(args)
            .current_dir(src)
            .env("CARGO_HOME", &home)
            .env("RUSTUP_TOOLCHAIN", &channel)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS");
        cmd
    };
    // One at a time: moving a crate may move what it depends on too.
    let mut tried: Vec<(String, String)> = Vec::new();
    for _ in 0..patched.len() * 4 {
        let lock = std::fs::read_to_string(&file).map_err(|_| {
            Error::new("a package in Rust ships its Cargo.lock in its sdist, and this one has none")
        })?;
        let moves = crates_to_move(&lock, &patched).map_err(Error::new)?;
        let Some((name, from, to)) = moves.into_iter().next() else { break };
        if tried.contains(&(name.clone(), from.clone())) {
            return Err(Error::new(format!(
                "Cargo.lock still names {name} {from} after it was moved to {to}: the sdist \
                 gets its crates from a source of its own (a vendored folder), which a patch of \
                 the recipe should take away"
            )));
        }
        tried.push((name.clone(), from.clone()));
        step(&format!(
            "Moving Cargo.lock from {name} {from} to {to}, which the ports patch for Radix"
        ));
        let spec = format!("{name}@{from}");
        // From the index a build kept, if it has the version; or the index.
        let offline = ["update", "--offline", "-p", &spec, "--precise", &to];
        if process::output(ctx, &mut cargo(&offline)).is_err() {
            process::run(ctx, &mut cargo(&["update", "-p", &spec, "--precise", &to]))?;
        }
    }
    step("Fetching the crates of Cargo.lock");
    process::run(ctx, &mut cargo(&["fetch", "--locked"]))
}

/// The crates the ports patch for Radix, and the version of each, from the
/// names of the toolchain's `[patch]` files (`<name>-<version>.toml`).
fn patched_crates(toolchain: &Toolchain) -> Result<Vec<(String, String)>> {
    let dir = toolchain.crate_patches();
    let entries = std::fs::read_dir(&dir).context(|| format!("reading {}", dir.display()))?;
    let mut found: Vec<(String, String)> = entries
        .filter_map(|entry| {
            entry.ok()?.file_name().to_str()?.strip_suffix(".toml").map(String::from)
        })
        .filter_map(|stem| {
            let (name, version) = stem.rsplit_once('-')?;
            Some((name.to_string(), version.to_string()))
        })
        .collect();
    found.sort();
    Ok(found)
}

/// The part of a version that Cargo takes as compatible: the major version
/// of 1.0 and later, the minor of 0.x, and the whole of 0.0.x.
fn compatible_line(version: &str) -> Option<String> {
    let mut parts = version.split('.');
    let (major, minor, patch) = (parts.next()?, parts.next()?, parts.next()?);
    Some(match (major, minor) {
        ("0", "0") => format!("0.0.{patch}"),
        ("0", minor) => format!("0.{minor}"),
        (major, _) => major.to_string(),
    })
}

/// The crates of a `Cargo.lock` that the ports patch for Radix, at a version
/// of the patched crate's compatible line that is not the patched crate's:
/// the name, the version in the lock and the patched one. Cargo uses a
/// patch only for the version the lock names.
fn crates_to_move(
    lock: &str,
    patched: &[(String, String)],
) -> std::result::Result<Vec<(String, String, String)>, String> {
    let table: toml::Table = toml::from_str(lock).map_err(|err| format!("Cargo.lock: {err}"))?;
    let mut found = Vec::new();
    for package in table.get("package").and_then(toml::Value::as_array).into_iter().flatten() {
        let name = package.get("name").and_then(toml::Value::as_str);
        let version = package.get("version").and_then(toml::Value::as_str);
        let (Some(name), Some(version)) = (name, version) else { continue };
        for (patched_name, to) in patched {
            if patched_name == name
                && to != version
                && compatible_line(to) == compatible_line(version)
            {
                found.push((name.to_string(), version.to_string(), to.clone()));
            }
        }
    }
    Ok(found)
}

/// The SPDX 2.3 document (tag-value, as the SBOMs of bundles are) of the
/// wheels built: each wheel as a package generated from its sdist, and the
/// ports whose libraries it links, statically.
fn spdx(ctx: &Ctx, entries: &[Entry], epoch: u64) -> Result<String> {
    let ports_by_name: BTreeMap<String, ports::Recipe> =
        ports::recipes(ctx)?.into_iter().map(|(recipe, _)| (recipe.name.clone(), recipe)).collect();
    // The licenses that are no SPDX license (`LicenseRef-`) have their text
    // from the recipe of the wheel that names them.
    let mut texts = BTreeMap::new();
    for (recipe, _) in recipes(ctx)? {
        for id in license_refs(&recipe.license) {
            let text = recipe.license_texts.get(&id).ok_or_else(|| {
                Error::new(format!("wheels/{}: license_texts has no text for {id}", recipe.name))
            })?;
            texts.insert(id, text.clone());
        }
    }
    // A port's own, which its notices carry.
    for port in entries.iter().flat_map(|entry| &entry.links) {
        for id in ports_by_name.get(port).iter().flat_map(|r| license_refs(&r.license)) {
            texts.entry(id).or_insert_with(|| {
                format!("The text is in the notices of port {port}, which the wheel links.")
            });
        }
    }
    Ok(render_spdx(entries, &ports_by_name, &texts, epoch))
}

/// The `LicenseRef-` identifiers of a license expression.
fn license_refs(expression: &str) -> Vec<String> {
    expression
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
        .filter(|word| word.starts_with("LicenseRef-"))
        .map(str::to_string)
        .collect()
}

/// [`spdx`], for the facts it needs.
fn render_spdx(
    entries: &[Entry],
    ports: &BTreeMap<String, ports::Recipe>,
    texts: &BTreeMap<String, String>,
    epoch: u64,
) -> String {
    let id = |text: &str| -> String {
        text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' }).collect()
    };
    let mut namespace = Sha256::new();
    for entry in entries {
        namespace.update(entry.sha256.as_bytes());
    }
    let mut out = String::new();
    let o = &mut out;
    let _ = writeln!(o, "SPDXVersion: SPDX-2.3");
    let _ = writeln!(o, "DataLicense: CC0-1.0");
    let _ = writeln!(o, "SPDXID: SPDXRef-DOCUMENT");
    let _ = writeln!(o, "DocumentName: dukovo-wheels");
    let _ = writeln!(
        o,
        "DocumentNamespace: https://dukovo.org/spdx/wheels/{}",
        &hex(&namespace.finalize())[..32]
    );
    let _ = writeln!(o, "Creator: Tool: ob-{}", crate::VERSION);
    let _ = writeln!(
        o,
        "Created: {}",
        crate::licenses::rfc3339(i64::try_from(epoch).unwrap_or_default())
    );
    let mut linked: BTreeSet<&str> = BTreeSet::new();
    for entry in entries {
        let wheel = format!("SPDXRef-Wheel-{}", id(&entry.file.replace(".whl", "")));
        let _ = writeln!(o);
        let _ = writeln!(o, "PackageName: {}", entry.project);
        let _ = writeln!(o, "SPDXID: {wheel}");
        let _ = writeln!(o, "PackageVersion: {}", entry.version);
        let _ = writeln!(o, "PackageFileName: {}", entry.file);
        let _ = writeln!(o, "PackageDownloadLocation: {}", entry.sdist);
        let _ = writeln!(o, "FilesAnalyzed: false");
        let _ = writeln!(o, "PackageChecksum: SHA256: {}", entry.sha256);
        let _ = writeln!(o, "PackageHomePage: {}", entry.homepage);
        let _ = writeln!(o, "PackageLicenseConcluded: NOASSERTION");
        let _ = writeln!(o, "PackageLicenseDeclared: {}", entry.license);
        let _ = writeln!(o, "PackageCopyrightText: NOASSERTION");
        let _ = writeln!(
            o,
            "ExternalRef: PACKAGE-MANAGER purl pkg:pypi/{}@{}",
            entry.project, entry.version
        );
        let patched = entry.patches.as_deref().map_or_else(String::new, |name| {
            format!(" {}", patches_note(name, entry.patches_sha256.as_deref()))
        });
        let _ = writeln!(
            o,
            "PackageComment: <text>The wheel of Python {} built by ob from the sdist whose SHA-256 is {}.{patched}</text>",
            entry.python, entry.sdist_sha256
        );
        let _ = writeln!(o, "Relationship: SPDXRef-DOCUMENT DESCRIBES {wheel}");
        for port in &entry.links {
            let _ = writeln!(o, "Relationship: {wheel} STATIC_LINK SPDXRef-Port-{}", id(port));
            linked.insert(port.as_str());
        }
    }
    for port in linked {
        let _ = writeln!(o);
        let _ = writeln!(o, "PackageName: {port}");
        let _ = writeln!(o, "SPDXID: SPDXRef-Port-{}", id(port));
        match ports.get(port) {
            Some(recipe) => {
                let _ = writeln!(o, "PackageVersion: {}", recipe.version);
                let _ = writeln!(o, "PackageDownloadLocation: {}", recipe.homepage);
                let _ = writeln!(o, "FilesAnalyzed: false");
                let _ = writeln!(o, "PackageLicenseConcluded: NOASSERTION");
                let _ = writeln!(o, "PackageLicenseDeclared: {}", recipe.license);
            }
            None => {
                let _ = writeln!(o, "PackageDownloadLocation: NOASSERTION");
                let _ = writeln!(o, "FilesAnalyzed: false");
                let _ = writeln!(o, "PackageLicenseConcluded: NOASSERTION");
                let _ = writeln!(o, "PackageLicenseDeclared: NOASSERTION");
            }
        }
        let _ = writeln!(o, "PackageCopyrightText: NOASSERTION");
        let _ = writeln!(o, "PackageComment: <text>A port of Dukovo, linked statically.</text>");
    }
    for (license, text) in texts {
        let _ = writeln!(o);
        let _ = writeln!(o, "LicenseID: {license}");
        let _ = writeln!(o, "LicenseName: {license}");
        let _ = writeln!(o, "ExtractedText: <text>{}</text>", text.trim());
    }
    out
}

/// The wheels to install in a test, from `out/wheels`: each wheel's file
/// name and bytes, and what to import and check, for every line.
///
/// # Errors
///
/// If `./ob wheels` has not built them.
pub fn built(ctx: &Ctx, line: &str) -> std::result::Result<Vec<(Entry, Vec<u8>)>, String> {
    let file = ctx.out.join(OUT).join(INDEX);
    let text = std::fs::read_to_string(&file)
        .map_err(|err| format!("reading {}: {err} (run `./ob wheels`)", file.display()))?;
    let index: Index =
        serde_json::from_str(&text).map_err(|err| format!("{}: {err}", file.display()))?;
    let mut found = Vec::new();
    for entry in index.wheels {
        // An abi3 wheel, built with the oldest line, runs on every later.
        let usable = entry.python == line
            || entry.pure
            || (entry.abi3 && entry.python.as_str() <= line && entry.python.len() == line.len());
        if !usable {
            continue;
        }
        let path = line_dir(ctx, &entry.python).join(&entry.file);
        let bytes = std::fs::read(&path)
            .map_err(|err| format!("reading {}: {err} (run `./ob wheels`)", path.display()))?;
        found.push((entry, bytes));
    }
    if found.is_empty() {
        return Err(format!("out/wheels has no wheel for Python {line} (run `./ob wheels`)"));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::loaded::tests::Fixture;

    fn member(path: &str, bytes: &[u8]) -> Member {
        Member { path: path.into(), bytes: bytes.to_vec(), mode: 0o644 }
    }

    /// The policy, with a few symbols of the C library's.
    fn policy() -> Policy {
        let mut policy = Policy::parse(check::DUKOVO_1_0).unwrap();
        policy.exports.insert("libc.so".into(), ["strlen".to_string()].into());
        policy
    }

    /// What `inspect` finds in a wheel of `name` that holds `files` and the
    /// `.dist-info` folder `info`, whose `WHEEL` says the name's tag.
    fn inspected(name: &str, info: &str, files: Vec<Member>) -> Vec<String> {
        let name = WheelName::parse(name).unwrap();
        let wheel = format!(
            "Wheel-Version: 1.0\nRoot-Is-Purelib: {}\nTag: {}-{}-{}\n",
            name.pure(),
            name.python,
            name.abi,
            name.platform
        );
        let mut members = files;
        members.push(member(&format!("{info}/WHEEL"), wheel.as_bytes()));
        let python = PythonExports {
            all: ["PyModule_Create2".to_string()].into(),
            ..PythonExports::default()
        };
        inspect(&members, &name, &policy(), &python)
    }

    /// CMake's `try_run` would start a program for Radix with the same
    /// script: it must not run.
    #[test]
    fn cmake_runs_the_builds_python_and_nothing_else() {
        let env = std::env::temp_dir().join(format!("ob-runs-python-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&env);
        std::fs::create_dir_all(env.join("bin")).unwrap();
        for name in ["python3", "other"] {
            std::os::unix::fs::symlink("/bin/sh", env.join("bin").join(name)).unwrap();
        }
        let script = env.join("runs-python");
        std::fs::write(&script, runs_python_script(&env)).unwrap();
        let run = |name: &str| {
            let program = env.join("bin").join(name);
            let mut cmd = Command::new("sh");
            let said = cmd.arg(&script).arg(program).args(["-c", "echo ran"]).output().unwrap();
            (said.status.code(), String::from_utf8(said.stdout).unwrap())
        };
        assert_eq!(run("python3"), (Some(0), "ran\n".to_string()));
        assert_eq!(run("other"), (Some(126), String::new()));
        std::fs::remove_dir_all(&env).unwrap();
    }

    #[test]
    fn a_wheel_is_checked_by_its_compiled_files_as_the_loader_reads_them() {
        const NAME: &str = "m-1-cp315-cp315-dukovo_1_0_x86_64.whl";
        let module =
            Fixture::new().needed(b"libc.so").undefined("strlen").undefined("PyModule_Create2");
        let found = inspected(
            NAME,
            "m-1.dist-info",
            vec![
                member("m/_x.cpython-315-x86_64-radix.so", &module.bytes()),
                member("m/a.py", b""),
            ],
        );
        assert_eq!(found, Vec::<String>::new());
        // Python's symbols are Python's alone: python3 defines OpenSSL's
        // too, and a module may not take them from it.
        let module = Fixture::new().needed(b"libc.so").undefined("SSL_new");
        let found = inspected(NAME, "m-1.dist-info", vec![member("m/_x.so", &module.bytes())]);
        assert_eq!(found, ["m/_x.so: uses a symbol that no library it needs defines: SSL_new"]);
        // A wheel tagged for the platform has a compiled file.
        let found = inspected(NAME, "m-1.dist-info", vec![member("m/a.py", b"")]);
        assert_eq!(found, ["a wheel tagged dukovo_1_0_x86_64 holds no compiled file"]);
        // A file the check cannot read whole is refused.
        let other = Fixture { machine: 183, ..Fixture::new() }.bytes();
        let found = inspected(NAME, "m-1.dist-info", vec![member("m/_x.so", &other)]);
        assert!(found[0].starts_with("m/_x.so: is no shared library for x86-64"), "{found:?}");
        // A program, in the scripts of the wheel, not named as a library.
        let program = Fixture { interpreter: true, ..Fixture::new() }.needed(b"libc.so").bytes();
        let found =
            inspected(NAME, "m-1.dist-info", vec![member("m-1.data/scripts/tool", &program)]);
        assert_eq!(found.len(), 3, "{found:?}");
        // The .dist-info folder is the project's, as the file names it.
        let found =
            inspected(NAME, "M-1.dist-info", vec![member("m/_x.so", &Fixture::new().bytes())]);
        assert_eq!(found, ["its .dist-info folder is M-1.dist-info, not m-1.dist-info"]);
    }

    #[test]
    fn a_wheel_of_python_alone_holds_no_compiled_file() {
        const NAME: &str = "m-1-py3-none-any.whl";
        assert_eq!(
            inspected(NAME, "m-1.dist-info", vec![member("m/a.py", b"")]),
            Vec::<String>::new()
        );
        let found =
            inspected(NAME, "m-1.dist-info", vec![member("m/_x.so", &Fixture::new().bytes())]);
        assert_eq!(found, ["m/_x.so: a wheel of Python alone holds a compiled file"]);
    }

    #[test]
    fn a_wheel_without_a_record_is_refused() {
        let files = [member("m-1.dist-info/WHEEL", b"w"), member("m/a.py", b"a")];
        assert_eq!(record_problems(&files).unwrap(), "the wheel has no m-1.dist-info/RECORD");
        assert!(record_problems(&[member("m/a.py", b"a")]).unwrap().contains(".dist-info"));
    }

    #[test]
    fn the_wheels_no_recipe_builds_now_are_removed() {
        let root = std::env::temp_dir().join(format!("ob-wheels-stale-{}", std::process::id()));
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let line = line_dir(&ctx, "3.15");
        let env = ctx.out.join(OUT).join("env/3.15");
        std::fs::create_dir_all(&line).unwrap();
        std::fs::create_dir_all(&env).unwrap();
        for file in
            ["m-2.whl", "m-2.whl.stamp", "m-1.whl", "m-1.whl.stamp", "gone-1.whl", "notes.txt"]
        {
            std::fs::write(line.join(file), "").unwrap();
        }
        std::fs::write(env.join("x-1.whl"), "").unwrap();
        let kept = remove_stale(&ctx, &[line.join("m-2.whl")].into());
        let mut left: Vec<String> = std::fs::read_dir(&line)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        let env_kept = env.join("x-1.whl").is_file();
        std::fs::remove_dir_all(&root).unwrap();
        kept.unwrap();
        assert_eq!(left, ["m-2.whl", "m-2.whl.stamp", "notes.txt"]);
        assert!(env_kept);
    }

    #[test]
    fn the_stamp_holds_the_code_of_the_check() {
        let labels: Vec<&str> = CHECK_CODE.iter().map(|(label, _)| *label).collect();
        assert_eq!(
            labels,
            [
                "check",
                "loaded",
                "archive",
                "builder",
                "recipes",
                "repro",
                "rustc-wrapper",
                "identity"
            ]
        );
        assert!(CHECK_CODE.iter().all(|(_, code)| code.starts_with(b"// SPDX-FileCopyrightText")));
    }

    #[test]
    fn a_lock_moves_to_the_versions_the_ports_patch() {
        let lock = |versions: &[(&str, &str)]| {
            versions.iter().fold(String::from("version = 4\n"), |text, (name, version)| {
                format!("{text}\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n")
            })
        };
        let patched: Vec<(String, String)> =
            [("libc", "0.2.191"), ("target-lexicon", "0.13.5"), ("nix", "0.30.1")]
                .map(|(name, version)| (name.to_string(), version.to_string()))
                .to_vec();
        let moves = |versions: &[(&str, &str)]| crates_to_move(&lock(versions), &patched).unwrap();
        let one = |name: &str, from: &str, to: &str| {
            vec![(name.to_string(), from.to_string(), to.to_string())]
        };
        assert_eq!(
            moves(&[("target-lexicon", "0.13.6")]),
            one("target-lexicon", "0.13.6", "0.13.5")
        );
        assert_eq!(
            moves(&[("libc", "0.2.185"), ("pyo3", "0.30.1")]),
            one("libc", "0.2.185", "0.2.191")
        );
        // Another line of the crate is not the patch's, and the patch's own
        // version stays.
        assert!(
            moves(&[("target-lexicon", "0.12.16"), ("nix", "0.29.0"), ("nix", "0.31.3")])
                .is_empty()
        );
        assert!(moves(&[("target-lexicon", "0.13.5"), ("libc", "0.2.191")]).is_empty());
        assert!(moves(&[]).is_empty());
        assert!(crates_to_move("[[package", &patched).is_err());
        assert_eq!(compatible_line("1.4.2").as_deref(), Some("1"));
        assert_eq!(compatible_line("0.0.7").as_deref(), Some("0.0.7"));
        assert_eq!(compatible_line("0.13"), None);
    }

    #[test]
    fn a_build_names_none_of_the_paths_it_runs_in() {
        let ctx = Ctx {
            root: "/home/a/dukovo".into(),
            out: "/home/a/dukovo/out".into(),
            target: "/home/a/dukovo/target".into(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let work = Path::new("/home/a/dukovo/target/wheels/work/numpy-2.5.5-3.15");
        let c = c_maps(&ctx, work);
        assert!(c.contains(&"-ffile-prefix-map=/home/a/dukovo=/dukovo".to_string()));
        // The work folder is last, where the compilers take the map that matches.
        assert_eq!(c.last().unwrap(), &format!("-ffile-prefix-map={}=/build", work.display()));
        let rust = rust_maps(&ctx, work);
        assert!(rust.contains(&"--remap-path-prefix=/home/a/dukovo=/dukovo".to_string()));
        assert!(rust.contains(
            &"--remap-path-prefix=/home/a/dukovo/target/wheels/cargo=/cargo".to_string()
        ));
        assert_eq!(rust.last().unwrap(), &format!("--remap-path-prefix={}=/build", work.display()));
    }

    #[test]
    fn the_folders_of_a_build_are_written_as_their_names_in_the_text_of_a_wheel() {
        let names = vec![
            ("/home/a/dukovo/target/wheels/work/n-1".to_string(), "/build"),
            ("/home/a/dukovo".to_string(), "/dukovo"),
        ];
        let text = "cc = r\"/home/a/dukovo/out/toolchain/bin/cc\"\nsrc = '/home/a/dukovo/target/wheels/work/n-1/src'\n";
        assert_eq!(
            scrubbed(text.as_bytes(), &names).unwrap(),
            "cc = r\"/dukovo/out/toolchain/bin/cc\"\nsrc = '/build/src'\n"
        );
        assert_eq!(scrubbed(b"nothing of the build", &names), None);
        assert_eq!(scrubbed(b"\x7fELF/home/a/dukovo", &names), None);
        assert_eq!(scrubbed(b"\xff/home/a/dukovo", &names), None);
    }

    #[test]
    fn a_wheel_name_is_read_and_its_tag_checked() {
        let name = WheelName::parse("markupsafe-3.0.4-cp312-cp312-dukovo_1_0_x86_64.whl").unwrap();
        assert_eq!(name.distribution, "markupsafe");
        assert_eq!(name.line().unwrap(), "3.12");
        assert!(!name.abi3());
        let wheel =
            "Wheel-Version: 1.0\nRoot-Is-Purelib: false\nTag: cp312-cp312-dukovo_1_0_x86_64\n";
        assert_eq!(tag_problems(&name, wheel, "dukovo_1_0_x86_64"), Vec::<String>::new());
        let abi3 = WheelName::parse("a-1-1-cp312-abi3-dukovo_1_0_x86_64.whl").unwrap();
        assert!(abi3.abi3() && abi3.version == "1");
        assert!(WheelName::parse("a-1.whl").is_err());
        assert!(WheelName::parse("a-1-py3-none-any").is_err());
    }

    #[test]
    fn an_abi3_wheel_says_the_tag_it_is_named_for() {
        let platform = "dukovo_1_0_x86_64";
        let name = WheelName::parse("bcrypt-5.0.0-cp312-abi3-dukovo_1_0_x86_64.whl").unwrap();
        let wheel =
            "Wheel-Version: 1.0\nRoot-Is-Purelib: false\nTag: cp310-abi3-dukovo_1_0_x86_64\n";
        let mut members = vec![
            member("bcrypt/__init__.py", b""),
            member("bcrypt-5.0.0.dist-info/WHEEL", wheel.as_bytes()),
        ];
        // maturin's tag is its crate's oldest Python, which is not the name's.
        assert!(!tag_problems(&name, wheel, platform).is_empty());
        retag(&mut members, &name).unwrap();
        let text = String::from_utf8(members[1].bytes.clone()).unwrap();
        assert_eq!(
            text,
            "Wheel-Version: 1.0\nRoot-Is-Purelib: false\nTag: cp312-abi3-dukovo_1_0_x86_64\n"
        );
        assert!(tag_problems(&name, &text, platform).is_empty());
        assert_eq!(members[0].bytes, b"");
        // A wheel with no WHEEL file is not retagged.
        let mut none = vec![member("bcrypt-5.0.0.dist-info/METADATA", b"")];
        assert!(retag(&mut none, &name).is_err());
    }

    #[test]
    fn only_the_stable_abi_of_the_line_or_an_older_one_is_retagged() {
        let name = WheelName::parse("bcrypt-5.0.0-cp312-abi3-dukovo_1_0_x86_64.whl").unwrap();
        let with = |tag: &str| {
            vec![member(
                "bcrypt-5.0.0.dist-info/WHEEL",
                format!("Wheel-Version: 1.0\nTag: {tag}\n").as_bytes(),
            )]
        };
        for tag in ["cp312-abi3-dukovo_1_0_x86_64", "cp39-abi3-dukovo_1_0_x86_64"] {
            assert!(retag(&mut with(tag), &name).is_ok(), "{tag}");
        }
        for tag in [
            "cp312-cp312-dukovo_1_0_x86_64",
            "cp313-abi3-dukovo_1_0_x86_64",
            "cp310-abi3-linux_x86_64",
            "py3-none-any",
        ] {
            assert!(retag(&mut with(tag), &name).is_err(), "{tag}");
        }
        // A module built for one version is no stable ABI.
        let mut one = with("cp310-abi3-dukovo_1_0_x86_64");
        one.push(member("bcrypt/_b.cpython-312-x86_64-radix.so", b""));
        assert!(retag(&mut one, &name).unwrap_err().to_string().contains("one version"));
        // No Tag at all is refused.
        let mut none = vec![member("bcrypt-5.0.0.dist-info/WHEEL", b"Wheel-Version: 1.0\n")];
        assert!(retag(&mut none, &name).is_err());
    }

    #[test]
    fn a_wheel_for_another_system_or_a_pure_one_is_refused() {
        let wheel = "Root-Is-Purelib: false\nTag: cp312-cp312-linux_x86_64\n";
        let name = WheelName::parse("m-1-cp312-cp312-linux_x86_64.whl").unwrap();
        assert!(tag_problems(&name, wheel, "dukovo_1_0_x86_64")[0].contains("platform"));
        // A wheel of Python alone has no platform, and says so.
        let pure = WheelName::parse("m-1-py3-none-any.whl").unwrap();
        assert!(pure.pure() && pure.line().is_err());
        let said = "Root-Is-Purelib: true\nTag: py3-none-any\n";
        assert_eq!(tag_problems(&pure, said, "dukovo_1_0_x86_64"), Vec::<String>::new());
        let said = "Root-Is-Purelib: false\nTag: py3-none-any\n";
        assert_eq!(tag_problems(&pure, said, "dukovo_1_0_x86_64").len(), 1);
        let name = WheelName::parse("m-1-cp312-cp313-dukovo_1_0_x86_64.whl").unwrap();
        let wheel = "Root-Is-Purelib: true\nTag: cp312-cp312-dukovo_1_0_x86_64\n";
        let problems = tag_problems(&name, wheel, "dukovo_1_0_x86_64");
        assert_eq!(problems.len(), 3, "{problems:?}");
        let name = WheelName::parse("m-1-pp312-pypy312_pp73-dukovo_1_0_x86_64.whl").unwrap();
        assert!(name.line().is_err());
    }

    #[test]
    fn the_record_is_made_again_in_the_same_order_and_the_archive_is_the_same() {
        let make = || {
            vec![
                member("m-1.dist-info/RECORD", b"old"),
                member("m/b.py", b"b"),
                member("m-1.dist-info/WHEEL", b"w"),
                member("m/a.py", b"a"),
            ]
        };
        let first = renewed(make()).unwrap();
        assert_eq!(first, renewed(make()).unwrap());
        let files = archive::read(&first).unwrap();
        let names: Vec<&str> = files.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(names, ["m-1.dist-info/WHEEL", "m/a.py", "m/b.py", "m-1.dist-info/RECORD"]);
        assert_eq!(record_problems(&files), None);
        let mut damaged = files;
        damaged[1].bytes = b"changed".to_vec();
        assert!(record_problems(&damaged).unwrap().contains("m/a.py"));
        assert!(renewed(vec![member("m.py", b"")]).is_err());
    }

    #[test]
    fn the_backend_is_read_from_pyproject() {
        let text = "[build-system]\nrequires = [\"setuptools\"]\nbuild-backend = \"setuptools.build_meta\"\n";
        assert_eq!(backend_of(text, None).unwrap(), Some(Backend::Setuptools));
        assert_eq!(
            backend_of("[project]\nname = \"x\"\n", None).unwrap(),
            Some(Backend::Setuptools)
        );
        assert_eq!(
            backend_of("[build-system]\nbuild-backend = \"mesonpy\"\n", None).unwrap(),
            Some(Backend::MesonPython)
        );
        assert_eq!(
            backend_of("[build-system]\nbuild-backend = \"pdm.backend\"\n", None).unwrap(),
            None
        );
        assert!(backend_of("not toml [", None).is_err());
    }

    #[test]
    fn a_backend_of_the_sdists_own_is_setuptools_only_when_the_recipe_names_it() {
        let own = "[build-system]\nbuild-backend = \"backend\"\nbackend-path = [\"b\"]\n";
        assert_eq!(backend_of(own, Some("backend")).unwrap(), Some(Backend::Setuptools));
        // Not named by the recipe: not a backend that was looked at.
        assert_eq!(backend_of(own, None).unwrap(), None);
        assert_eq!(backend_of(own, Some("other")).unwrap(), None);
        // The name without a `backend-path` is a module of some other package.
        let none = "[build-system]\nbuild-backend = \"backend\"\n";
        assert_eq!(backend_of(none, Some("backend")).unwrap(), None);
    }

    fn entry(project: &str, links: &[&str]) -> Entry {
        Entry {
            file: format!("{project}-1.0-cp312-cp312-dukovo_1_0_x86_64.whl"),
            sha256: "ab".repeat(32),
            size: 10,
            project: project.into(),
            version: "1.0".into(),
            python: "3.12".into(),
            abi3: false,
            pure: false,
            license: "MIT".into(),
            homepage: "https://example.org".into(),
            sdist: "https://files.pythonhosted.org/x.tar.gz".into(),
            sdist_sha256: "cd".repeat(32),
            patches: None,
            patches_sha256: None,
            links: links.iter().map(ToString::to_string).collect(),
            imports: vec![project.into()],
            smoke: None,
        }
    }

    fn folder_of(name: &str) -> (Ctx, PathBuf) {
        let root = std::env::temp_dir().join(format!("xtask-wheels-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ctx = Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.clone(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        (ctx, root)
    }

    #[test]
    fn patches_are_published_only_for_a_license_of_the_gpls_family_that_has_them() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wheels");
        let (ctx, root) = folder_of("patches");
        let read = |project: &str| Recipe::read(&repo.join(project)).unwrap();
        // psycopg-c is under the LGPL and has patches.
        let psycopg = read("psycopg-c");
        let (name, sha256) =
            publish_patches(&ctx, &psycopg, &repo.join("psycopg-c")).unwrap().unwrap();
        assert_eq!(name, format!("psycopg_c-{}.dukovo-patches.tar", psycopg.version));
        let file = sources_dir(&ctx).join(&name);
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(sha256, hex(&Sha256::digest(&bytes)));
        // The patches, in order, by their names in the folder.
        let text = String::from_utf8_lossy(&bytes);
        let first = text.find("0001-libpq-of-the-sysroot.patch").unwrap();
        assert!(first < text.find("0002-endian-h-on-radix.patch").unwrap());
        // Made again, the same bytes, and the file is not written again.
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert_eq!(
            publish_patches(&ctx, &psycopg, &repo.join("psycopg-c")).unwrap().unwrap().1,
            sha256
        );
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), before);
        // The wheels of psycopg2-binary, under the LGPL, are as well.
        let psycopg2 = read("psycopg2-binary");
        assert!(publish_patches(&ctx, &psycopg2, &repo.join("psycopg2-binary")).unwrap().is_some());
        // A project under another license, with patches, publishes none, and
        // an LGPL one without patches none.
        let mut permissive = read("psycopg-c");
        permissive.license = "MIT".into();
        assert!(publish_patches(&ctx, &permissive, &repo.join("psycopg-c")).unwrap().is_none());
        assert!(publish_patches(&ctx, &psycopg, &root).unwrap().is_none());
        // Only the LGPL ones have a file.
        assert_eq!(std::fs::read_dir(sources_dir(&ctx)).unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_license_manifest_says_where_a_wheels_patches_are() {
        let mut patched = entry("psycopg-c", &[]);
        patched.license = "LGPL-3.0-only".into();
        patched.patches = Some("psycopg_c-1.0.dukovo-patches.tar".into());
        patched.patches_sha256 = Some("ef".repeat(32));
        let text = render_spdx(
            &[patched, entry("markupsafe", &[])],
            &BTreeMap::new(),
            &BTreeMap::new(),
            0,
        );
        let comments: Vec<&str> =
            text.lines().filter(|l| l.starts_with("PackageComment")).collect();
        assert_eq!(comments.len(), 2);
        assert!(comments[0].contains(&format!(
            "{}python/sources/psycopg_c-1.0.dukovo-patches.tar (SHA-256 {})",
            crate::catalog::URL,
            "ef".repeat(32)
        )));
        assert!(comments[0].contains("Corresponding Source"));
        assert!(!comments[1].contains("patches"));
    }

    #[test]
    fn the_sbom_lists_each_wheel_and_the_ports_it_links() {
        let text = render_spdx(
            &[entry("cffi", &["libffi"]), entry("markupsafe", &[])],
            &BTreeMap::new(),
            &BTreeMap::new(),
            1_790_982_442,
        );
        assert!(text.starts_with("SPDXVersion: SPDX-2.3\n"));
        assert!(text.contains("Created: 2026-10-02T23:07:22Z"));
        assert_eq!(text.matches("PackageName: ").count(), 3);
        assert!(text.contains("Relationship: SPDXRef-Wheel-cffi-1.0-cp312-cp312-dukovo-1-0-x86-64 STATIC_LINK SPDXRef-Port-libffi"));
        assert!(text.contains("ExternalRef: PACKAGE-MANAGER purl pkg:pypi/markupsafe@1.0"));
        assert_eq!(
            text,
            render_spdx(
                &[entry("cffi", &["libffi"]), entry("markupsafe", &[])],
                &BTreeMap::new(),
                &BTreeMap::new(),
                1_790_982_442
            )
        );
    }

    #[test]
    fn a_license_that_is_no_spdx_license_has_its_text_in_the_sbom() {
        assert_eq!(
            license_refs("LGPL-3.0-or-later AND (MIT OR LicenseRef-a.b-c) AND LicenseRef-d"),
            ["LicenseRef-a.b-c", "LicenseRef-d"]
        );
        let texts = BTreeMap::from([("LicenseRef-x".to_string(), " Its text.\n".to_string())]);
        let text = render_spdx(&[entry("m", &[])], &BTreeMap::new(), &texts, 0);
        assert!(text.contains("LicenseID: LicenseRef-x\n"));
        assert!(text.contains("ExtractedText: <text>Its text.</text>\n"));
    }

    #[test]
    fn the_index_round_trips() {
        let index = Index { wheels: vec![entry("cffi", &["libffi"])] };
        let json = serde_json::to_string_pretty(&index).unwrap();
        let back: Index = serde_json::from_str(&json).unwrap();
        assert_eq!(back.wheels, index.wheels);
    }

    #[test]
    fn the_recipes_of_the_repository_are_recipes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let folder = root.join(FOLDER);
        let mut found = 0;
        for entry in std::fs::read_dir(&folder).unwrap() {
            let dir = entry.unwrap().path();
            if dir.join("recipe.toml").is_file() {
                let whole = Recipe::read(&dir).unwrap();
                found += 1;
                // Each version of a project is a wheel of its own.
                let files: BTreeSet<String> = whole
                    .versions()
                    .iter()
                    .map(|one| recipe::wheel_file(&one.name, &one.version, "t"))
                    .collect();
                assert_eq!(files.len(), whole.versions().len(), "{}", whole.name);
                for recipe in whole.versions() {
                    for line in recipe.built_with() {
                        let requirements = folder.join(format!("build-requirements-{line}.txt"));
                        let text = std::fs::read_to_string(&requirements).unwrap();
                        // Each requirement is pinned and hashed.
                        for chunk in text.split("\n\n").filter(|c| !c.trim_start().starts_with('#'))
                        {
                            assert!(
                                chunk.contains("==") && chunk.contains("--hash=sha256:"),
                                "{chunk}"
                            );
                        }
                    }
                    for port in &recipe.links {
                        assert!(
                            root.join("ports").join(port).join("recipe.toml").is_file(),
                            "{port}"
                        );
                    }
                }
            }
        }
        assert!(found >= 2, "recipes for markupsafe and cffi");
    }
}
