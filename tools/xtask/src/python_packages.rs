// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Python packages of an application, installed into its bundle by ob
//! (ob(1), PORTS; ADR 0932).
//!
//! A recipe's `[python]` names a lock: a requirements file that pins every
//! project the application runs on to a version and the SHA-256 of each of
//! its files. Before the port's build.sh runs, ob
//!
//! 1. reads the lock and keeps the lines whose markers hold on Radix,
//!    evaluated by the `packaging` that the build Python's pip carries
//!    (`markers.py`), leaving out what the recipe's `leave-out` names;
//! 2. takes each project that has a recipe in `wheels/` from `out/wheels`
//!    (`ob wheels`, ADR 0915), at the version the lock pins, and each other
//!    project's wheel of Python alone from PyPI by the lock's SHA-256
//!    ([`pypi`]); a project that is compiled and has no recipe, or is a
//!    source distribution alone, is named in the error, with every other
//!    that cannot be had;
//! 3. installs them with the build Python's pip, offline, for the platform
//!    of Dukovo, into the bundle's `lib/python<line>/site-packages`;
//! 4. puts the line's interpreter and standard library, from the python
//!    port's bundle, beside them, when the recipe says `interpreter`.
//!
//! build.sh then runs with `$PORT_PYTHON` and `$PORT_SITE_PACKAGES`, and may
//! add to the site-packages. Afterwards ob compiles everything the same way
//! on every run, checks each compiled file as `ob wheels check` does, and
//! lists the distributions with their licenses and license files in
//! `$PORT_INFO/python-packages.json` for the bundle's license manifest.
//! What was installed, and from which wheel, is in
//! `$PORT_INFO/python-resolved.json`; a port is built again when a wheel of
//! Dukovo's that it holds is not the one in `out/wheels`.
//!
//! When it misbehaves: the error names the project and its versions; `ob
//! wheels --list` shows what the recipes build, and `target/ports/work/<port>`
//! holds the wheels pip was given and the requirements file it read.

mod lock;
mod metadata;
mod pypi;

pub use lock::normalize;
pub use pypi::PROJECT_PAGE;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::ports::{self, Recipe};
use crate::process::{self, step};
use crate::wheels::{self, Entry, check};
use crate::{Context, Ctx, Error, Result, bail};
use lock::Requirement;

/// The scripts that evaluate the markers, which a port's stamp holds with
/// the code that reads the lock and installs it.
const MARKERS: &str = include_str!("python_packages/markers.py");

/// The code that decides what a bundle's packages are, which every port with
/// a `[python]` counts in its stamp.
pub const CODE: &[(&str, &str)] = &[
    ("python-packages", include_str!("python_packages.rs")),
    ("lock", include_str!("python_packages/lock.rs")),
    ("metadata", include_str!("python_packages/metadata.rs")),
    ("pypi", include_str!("python_packages/pypi.rs")),
    ("markers", MARKERS),
];

/// What Radix is to a marker (PEP 508), as the python port reports it:
/// `sys.platform` is `radix` (ADR 0495), `platform.system()` is the kernel's
/// `uname` name, and the machine is the only one Dukovo builds for. The
/// version of Python is the line's, which `markers.py` adds, and nothing is
/// taken from the build machine.
const MARKER_ENVIRONMENT: [(&str, &str); 8] = [
    ("os_name", "posix"),
    ("sys_platform", "radix"),
    ("platform_machine", "x86_64"),
    ("platform_system", "Dukovo"),
    ("platform_release", wheels::RELEASE),
    ("platform_version", ""),
    ("implementation_name", "cpython"),
    ("platform_python_implementation", "CPython"),
];

/// The list of what was installed and from where, in a port's info folder.
const RESOLVED: &str = "python-resolved.json";

/// The list of the distributions in the bundle with their licenses, in a
/// port's info folder, which the license manifest reads.
const PACKAGES: &str = "python-packages.json";

/// A recipe's `[python]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Python {
    /// The line of Python the packages are installed for: `3.12`. The
    /// python port whose `series` is the line gives the build Python, and
    /// the interpreter.
    pub line: String,
    /// The lock, in the port's directory or else in its source tree.
    pub lock: String,
    /// Projects of the lock that Dukovo builds as another project of the
    /// same version, by their normalized names: `psycopg-binary =
    /// "psycopg-c"`, as the first has no source distribution to build.
    #[serde(default)]
    pub replace: BTreeMap<String, String>,
    /// Projects of the lock that the bundle does without, by their
    /// normalized names. The recipe says in a comment why for each.
    #[serde(default, rename = "leave-out")]
    pub leave_out: Vec<String>,
    /// Whether the bundle carries the line's interpreter and standard
    /// library, from the python port's output, so that it runs by itself as
    /// every bundle does. The port must need that python port.
    #[serde(default)]
    pub interpreter: bool,
}

/// What is wrong with a recipe's `[python]` and `python-licenses`, if
/// anything.
pub fn recipe_problem(
    python: Option<&Python>,
    licenses: &BTreeMap<String, String>,
    is_bundle: bool,
) -> Option<String> {
    let Some(python) = python else {
        return licenses
            .keys()
            .next()
            .map(|name| format!("[python-licenses] names {name}, and the recipe has no [python]"));
    };
    if !is_bundle {
        return Some("[python] goes in a bundle's port, which has a [bundle]".into());
    }
    let minor = python.line.strip_prefix("3.").unwrap_or_default();
    if minor.is_empty() || !minor.bytes().all(|b| b.is_ascii_digit()) {
        return Some(format!("[python] line `{}` is not a line of Python 3, as 3.12", python.line));
    }
    let names = python
        .replace
        .iter()
        .flat_map(|(from, to)| [from, to])
        .chain(&python.leave_out)
        .chain(licenses.keys());
    for name in names {
        if lock::normalize(name) != *name {
            return Some(format!(
                "`{name}` is not a project's normalized name, as the lock has it"
            ));
        }
    }
    python
        .leave_out
        .iter()
        .find(|name| python.replace.contains_key(*name))
        .map(|name| format!("{name} is both replaced and left out"))
}

/// Where the packages of a bundle are: the site-packages folder of its
/// `line`.
fn site_packages(bundle: &Path, line: &str) -> PathBuf {
    bundle.join("lib").join(format!("python{line}")).join("site-packages")
}

/// A wheel of Dukovo's, from `out/wheels`.
struct Built {
    entry: Entry,
    bytes: Vec<u8>,
}

/// One project of the bundle as the lock and the recipe resolve it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Chosen {
    /// The project that is installed, which is the lock's unless `replace`
    /// names another.
    name: String,
    version: String,
    /// The SHA-256 of the wheel installed.
    sha256: String,
    /// Whether the wheel is Dukovo's, built by `ob wheels`.
    dukovo: bool,
    abi3: bool,
    /// Where its sources are: the source distribution of a wheel of
    /// Dukovo's, or the wheel's own address on PyPI.
    download: String,
    download_sha256: String,
    /// The license of a wheel of Dukovo's, as its recipe states it; empty
    /// for a wheel from PyPI, whose metadata is all there is.
    license: String,
}

/// A project chosen, with the wheel that is installed.
struct Picked {
    chosen: Chosen,
    file: String,
    bytes: Vec<u8>,
}

/// What a build records of its packages.
#[derive(Serialize, Deserialize)]
struct Resolved {
    line: String,
    packages: Vec<Chosen>,
}

/// Whether `markers` hold on Radix, each in turn, as the build Python's
/// pip evaluates them.
fn evaluate_markers(
    ctx: &Ctx,
    python: &Path,
    work: &Path,
    line: &str,
    markers: &[&str],
) -> Result<Vec<bool>> {
    let environment: BTreeMap<&str, &str> = MARKER_ENVIRONMENT.into_iter().collect();
    let request =
        serde_json::json!({ "line": line, "environment": environment, "markers": markers });
    let script = work.join("markers.py");
    ports::write_file(&script, MARKERS)?;
    let mut cmd = Command::new(python);
    cmd.arg("-I").arg(&script).arg(request.to_string());
    let answer = process::output(ctx, &mut cmd)?;
    serde_json::from_slice(&answer.stdout)
        .map_err(|err| Error::new(format!("evaluating the lock's markers: {err}")))
}

/// The requirements of `lock` that hold on Radix, one for each project,
/// without those `spec` leaves out.
fn applying(
    ctx: &Ctx,
    python: &Path,
    work: &Path,
    spec: &Python,
    lock: &[Requirement],
) -> Result<Vec<Requirement>> {
    let mut unique: Vec<&str> = lock.iter().filter_map(|r| r.marker.as_deref()).collect();
    unique.sort_unstable();
    unique.dedup();
    let holds = evaluate_markers(ctx, python, work, &spec.line, &unique)?;
    let applies: Vec<bool> = lock
        .iter()
        .map(|requirement| match &requirement.marker {
            None => true,
            Some(marker) => unique.iter().position(|m| m == marker).is_some_and(|at| holds[at]),
        })
        .collect();
    let mut chosen = lock::one_of_each(lock, &applies)?;
    chosen.retain(|requirement| !spec.leave_out.contains(&requirement.name));
    Ok(chosen)
}

/// Every project the lock pins, the recipe's `replace` and `leave-out` named
/// each is one of; an entry that no project has would outlive its project.
fn check_names(spec: &Python, lock: &[Requirement], port: &str) -> Result<()> {
    let names = lock::names(lock);
    for name in spec.replace.keys().chain(&spec.leave_out) {
        if !names.contains(name.as_str()) {
            bail!("port {port}: [python] names {name}, which its lock does not pin");
        }
    }
    for target in spec.replace.values() {
        if names.contains(target.as_str()) {
            bail!("port {port}: [python] replaces a project by {target}, which its lock pins too");
        }
    }
    Ok(())
}

/// What each requirement of `lock` is installed as: the wheel `built` holds
/// of the project (or its replacement) when `recipes` has one for it, else
/// the wheel of Python alone that `fetch` finds. The projects that cannot
/// be had are the second result, each with the reason.
fn resolve(
    lock: &[Requirement],
    spec: &Python,
    recipes: &BTreeSet<String>,
    built: &[Built],
    mut fetch: impl FnMut(&Requirement) -> Result<pypi::Fetched>,
) -> Result<(Vec<Picked>, Vec<String>)> {
    let mut picked = Vec::new();
    let mut problems = Vec::new();
    for requirement in lock {
        let project = spec.replace.get(&requirement.name).unwrap_or(&requirement.name);
        let what = format!("{} {}", requirement.name, requirement.version);
        if recipes.contains(project) {
            let wheels: Vec<&Built> =
                built.iter().filter(|wheel| wheel.entry.project == *project).collect();
            let found = wheels.iter().find(|wheel| wheel.entry.version == requirement.version);
            match (found, wheels.is_empty()) {
                (Some(wheel), _) => picked.push(dukovo_wheel(project, wheel)),
                (None, true) => problems.push(format!(
                    "{what}: wheels/{project} is not built for this line; run `./ob wheels`"
                )),
                (None, false) => {
                    let versions: Vec<&str> =
                        wheels.iter().map(|wheel| wheel.entry.version.as_str()).collect();
                    problems.push(format!(
                        "{what}: the lock pins {project} {}, and wheels/{project} builds {}",
                        requirement.version,
                        versions.join(", ")
                    ));
                }
            }
            continue;
        }
        if project != &requirement.name {
            problems.push(format!(
                "{what}: it is replaced by {project}, which has no recipe in wheels/"
            ));
            continue;
        }
        match fetch(requirement)? {
            pypi::Fetched::Wheel { path, sha256 } => {
                let bytes =
                    std::fs::read(&path).context(|| format!("reading {}", path.display()))?;
                picked.push(Picked {
                    chosen: Chosen {
                        name: requirement.name.clone(),
                        version: requirement.version.clone(),
                        sha256: sha256.clone(),
                        dukovo: false,
                        abi3: false,
                        download: format!(
                            "{}{}/{}/",
                            pypi::PROJECT_PAGE,
                            requirement.name,
                            requirement.version
                        ),
                        download_sha256: sha256,
                        license: String::new(),
                    },
                    file: pypi::file_name(&path),
                    bytes,
                });
            }
            pypi::Fetched::Absent(why) => problems.push(match why {
                pypi::Choice::Compiled => {
                    format!("{what}: compiled, and wheels/ has no recipe for it")
                }
                pypi::Choice::SdistOnly => format!(
                    "{what}: of Python alone, but PyPI has only its source distribution, \
                     which ob does not build"
                ),
                _ => format!("{what}: no file of it on PyPI has a hash the lock pins"),
            }),
        }
    }
    Ok((picked, problems))
}

/// A project of `out/wheels` as one chosen for the bundle.
fn dukovo_wheel(project: &str, wheel: &Built) -> Picked {
    let entry = &wheel.entry;
    Picked {
        chosen: Chosen {
            name: project.to_string(),
            version: entry.version.clone(),
            sha256: pypi::sha256_hex(&wheel.bytes),
            dukovo: true,
            abi3: entry.abi3,
            download: entry.sdist.clone(),
            download_sha256: entry.sdist_sha256.clone(),
            license: entry.license.clone(),
        },
        file: entry.file.clone(),
        bytes: wheel.bytes.clone(),
    }
}

/// The lock of the port `recipe`: its file in the port's directory, else in
/// its patched source.
fn read_lock(spec: &Python, dir: &Path, src: &Path, port: &str) -> Result<Vec<Requirement>> {
    let file = [dir.join(&spec.lock), src.join(&spec.lock)]
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            Error::new(format!(
                "port {port}: the lock {} is neither in the port's directory nor in its source",
                spec.lock
            ))
        })?;
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    lock::parse(&text, &file.display().to_string())
}

/// Installs the wheels `picked` into `target` with the pip of `python`,
/// offline and only from them, each checked against its SHA-256, for the
/// platform `platform` and CPython `line` (`pip install --target`): the
/// files pip is given are in `work`, with the requirements it reads.
fn pip_install(
    ctx: &Ctx,
    python: &Path,
    platform: &str,
    line: &str,
    picked: &[Picked],
    work: &Path,
    target: &Path,
) -> Result<()> {
    let wheels = work.join("wheels");
    process::create_dir(&wheels)?;
    let mut requirements = String::new();
    for pick in picked {
        let file = wheels.join(&pick.file);
        std::fs::write(&file, &pick.bytes).context(|| format!("writing {}", file.display()))?;
        let chosen = &pick.chosen;
        requirements.push_str(&format!(
            "{}=={} --hash=sha256:{}\n",
            chosen.name, chosen.version, chosen.sha256
        ));
    }
    let list = work.join("requirements.txt");
    ports::write_file(&list, &requirements)?;
    let mut cmd = Command::new(python);
    cmd.args(["-m", "pip", "install", "--disable-pip-version-check", "--no-input", "--quiet"])
        .args(["--no-cache-dir", "--no-compile", "--no-deps", "--no-index", "--require-hashes"])
        .args(["--only-binary=:all:", "--implementation", "cp", "--platform", platform])
        .args(["--python-version", line, "--abi", &format!("cp{}", line.replace('.', ""))])
        .arg("--find-links")
        .arg(&wheels)
        .arg("--target")
        .arg(target)
        .arg("-r")
        .arg(&list)
        // The build machine's pip settings must not reach this install.
        .env("PIP_CONFIG_FILE", "/dev/null")
        .env("PIP_ROOT_USER_ACTION", "ignore")
        .env_remove("PYTHONPATH");
    process::run(ctx, &mut cmd)
}

/// The wheels of Dukovo's the build Python of `line` has, and the projects
/// that have a recipe in `wheels/`.
fn dukovo_wheels(ctx: &Ctx, line: &str) -> Result<(BTreeSet<String>, Vec<Built>)> {
    let recipes: BTreeSet<String> =
        wheels::recipes(ctx)?.into_iter().map(|(recipe, _)| recipe.name).collect();
    // With no wheel built, each project that has a recipe is named as
    // missing, which says what to run.
    let built = wheels::built(ctx, line).unwrap_or_default();
    let built = built.into_iter().map(|(entry, bytes)| Built { entry, bytes }).collect();
    Ok((recipes, built))
}

/// Resolves and installs the packages of the port `recipe` into `bundle`
/// before its build.sh runs, writes `info`'s list of them, and returns the
/// environment build.sh gets: `PORT_PYTHON`, the build Python with pip, and
/// `PORT_SITE_PACKAGES`.
///
/// # Errors
///
/// If the lock cannot be read, a project cannot be had (all are named), the
/// install fails, or the interpreter has not been built.
pub fn prepare(
    ctx: &Ctx,
    recipe: &Recipe,
    spec: &Python,
    dir: &Path,
    src: &Path,
    bundle: &Path,
    info: &Path,
) -> Result<Vec<(&'static str, OsString)>> {
    let port = &recipe.name;
    let python = wheels::Python::of(ctx, &spec.line)?;
    python.check_built()?;
    if spec.interpreter && !recipe.depends.contains(&python.port) {
        bail!(
            "port {port}: [python] interpreter needs the port {}, which its depends does not name",
            python.port
        );
    }
    let lock = read_lock(spec, dir, src, port)?;
    check_names(spec, &lock, port)?;
    // The environment's Python has pip, which the build Python does not.
    let env = wheels::ensure_env(ctx, &python)?.join("bin/python");
    let work = ctx.target.join("ports/work").join(port).join("python");
    process::create_dir(&work)?;
    let wanted = applying(ctx, &env, &work, spec, &lock)?;
    step(&format!("Resolving {} Python packages for port {port}", wanted.len()));
    let (recipes, built) = dukovo_wheels(ctx, &spec.line)?;
    let minor: u32 = spec.line.trim_start_matches("3.").parse().unwrap_or_default();
    let (picked, problems) = resolve(&wanted, spec, &recipes, &built, |requirement| {
        pypi::fetch(ctx, port, &requirement.name, &requirement.version, &requirement.hashes, minor)
    })?;
    if !problems.is_empty() {
        return Err(Error::new(format!(
            "port {port}: {} of the lock's {} packages cannot be had for Dukovo:\n  {}",
            problems.len(),
            wanted.len(),
            problems.join("\n  ")
        ))
        .hint(if built.is_empty() {
            "out/wheels holds no wheel for this line: run `./ob wheels` first, then this \
             again; `./ob ports --no-python-apps` builds the other ports without it (ADR 0934)"
        } else {
            "a compiled project needs a recipe in wheels/ at the version the lock pins; \
             `replace` and `leave-out` in [python] change what the lock asks for"
        }));
    }
    if spec.interpreter {
        copy_interpreter(ctx, &python, bundle)?;
    }
    let site = site_packages(bundle, &spec.line);
    process::create_dir(&site)?;
    let policy = wheels::load_policy(ctx)?;
    step(&format!("Installing {} Python packages into the bundle of port {port}", picked.len()));
    pip_install(ctx, &env, &policy.tag, &spec.line, &picked, &work, &site)?;
    let resolved = Resolved {
        line: spec.line.clone(),
        packages: picked.into_iter().map(|p| p.chosen).collect(),
    };
    let json = serde_json::to_string_pretty(&resolved)
        .map_err(|err| Error::new(format!("writing {RESOLVED}: {err}")))?;
    ports::write_file(&info.join(RESOLVED), &format!("{json}\n"))?;
    Ok(vec![("PORT_PYTHON", env.into_os_string()), ("PORT_SITE_PACKAGES", site.into_os_string())])
}

/// Puts the line's interpreter and standard library, from the python port's
/// bundle, into `bundle`: the program, and the library without the test
/// suite, the python port's own site-packages (pip) and the compiled files,
/// which are made again for where this bundle is.
fn copy_interpreter(ctx: &Ctx, python: &wheels::Python, bundle: &Path) -> Result<()> {
    let from = crate::bundles::staging(ctx, &python.port);
    let program = from.join("bin/python3");
    let library = from.join("lib").join(format!("python{}", python.line));
    if !program.is_file() || !library.is_dir() {
        return Err(Error::new(format!(
            "{} has no bin/python3 and lib/python{}: port {} has not built it",
            from.display(),
            python.line,
            python.port
        ))
        .hint("run `./ob ports`"));
    }
    process::create_dir(&bundle.join("bin"))?;
    process::copy(&program, &bundle.join("bin/python3"))?;
    let to = bundle.join("lib").join(format!("python{}", python.line));
    ports::copy_tree(ctx, &library, &to)?;
    for gone in ["site-packages", "test"] {
        let path = to.join(gone);
        if path.exists() {
            std::fs::remove_dir_all(&path).context(|| format!("removing {}", path.display()))?;
        }
    }
    remove_caches(&to)
}

/// Removes every `__pycache__` folder beneath `folder`.
fn remove_caches(folder: &Path) -> Result<()> {
    for entry in std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))? {
        let path = entry.context(|| format!("reading {}", folder.display()))?.path();
        if path.is_symlink() || !path.is_dir() {
            continue;
        }
        if path.file_name().is_some_and(|name| name == "__pycache__") {
            std::fs::remove_dir_all(&path).context(|| format!("removing {}", path.display()))?;
        } else {
            remove_caches(&path)?;
        }
    }
    Ok(())
}

/// The path a line of a `RECORD` names: its first field, which is quoted
/// when the path holds a comma.
fn record_path(line: &str) -> String {
    let Some(quoted) = line.strip_prefix('"') else {
        return line.split(',').next().unwrap_or_default().to_string();
    };
    let mut path = String::new();
    let mut chars = quoted.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if chars.peek() == Some(&'"') => {
                path.push('"');
                chars.next();
            }
            '"' => break,
            c => path.push(c),
        }
    }
    path
}

/// The `.dist-info` folders of `site`, sorted.
fn dist_infos(site: &Path) -> Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(site).context(|| format!("reading {}", site.display()))? {
        let path = entry.context(|| format!("reading {}", site.display()))?.path();
        if path.is_dir() && path.extension().is_some_and(|ext| ext == "dist-info") {
            folders.push(path);
        }
    }
    folders.sort();
    Ok(folders)
}

/// The folders of `site` where `pip install --target` puts what a wheel
/// keeps outside its library: the programs of its entry points, and its C
/// headers.
const SCHEME_FOLDERS: [&str; 2] = ["bin", "include"];

/// Removes `site/bin` and `site/include`, and the lines of each `RECORD`
/// that name files outside the library, which pip writes for them as
/// `../../bin/tool`. The first line of a program says the Python of the
/// build machine, which the bundle does not have and which differs from one
/// build to the next, a bundle gives its commands itself, and it has no
/// compiler to use headers.
fn remove_scheme_folders(site: &Path) -> Result<()> {
    for name in SCHEME_FOLDERS {
        let folder = site.join(name);
        if folder.is_dir() {
            std::fs::remove_dir_all(&folder)
                .context(|| format!("removing {}", folder.display()))?;
        }
    }
    for info in dist_infos(site)? {
        let file = info.join("RECORD");
        let text =
            std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
        let kept: Vec<&str> =
            text.lines().filter(|line| !record_path(line).starts_with("../")).collect();
        if kept.len() != text.lines().count() {
            ports::write_file(&file, &format!("{}\n", kept.join("\n")))?;
        }
    }
    Ok(())
}

/// Every file beneath `folder` that is an ELF file, as a path beneath it,
/// sorted.
fn elf_files(folder: &Path, at: &Path, found: &mut Vec<String>) -> Result<()> {
    let entries = std::fs::read_dir(folder).context(|| format!("reading {}", folder.display()))?;
    for path in entries.flatten().map(|entry| entry.path()) {
        let meta =
            std::fs::symlink_metadata(&path).context(|| format!("reading {}", path.display()))?;
        if meta.is_dir() {
            elf_files(&path, at, found)?;
        } else if meta.is_file() && starts_with_elf(&path)? {
            let name = path.strip_prefix(at).unwrap_or(&path);
            found.push(name.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// Whether the file at `path` begins as an ELF file does.
fn starts_with_elf(path: &Path) -> Result<bool> {
    use std::io::Read as _;
    let mut head = [0u8; 4];
    let mut file = std::fs::File::open(path).context(|| format!("reading {}", path.display()))?;
    let read = file.read(&mut head).context(|| format!("reading {}", path.display()))?;
    Ok(wheels::is_elf(&head[..read]))
}

/// What is wrong with the compiled files of `site`, each as `ob wheels
/// check` finds it: every ELF file belongs to a distribution (its `RECORD`
/// lists it), is no file of a wheel of Python alone, and follows the
/// policy as that distribution's wheel is held to it.
fn compiled_problems(
    site: &Path,
    policy: &check::Policy,
    exports: &check::PythonExports,
    resolved: &Resolved,
) -> Result<Vec<String>> {
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    for info in dist_infos(site)? {
        let name = lock::normalize(&metadata::read(&info)?.name);
        let file = info.join("RECORD");
        let text =
            std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
        for line in text.lines() {
            owners.insert(record_path(line), name.clone());
        }
    }
    let mut files = Vec::new();
    elf_files(site, site, &mut files)?;
    let mut by_distribution: BTreeMap<String, Vec<check::ElfFacts>> = BTreeMap::new();
    let mut problems = Vec::new();
    for path in files {
        let Some(owner) = owners.get(&path) else {
            problems.push(format!("{path}: is compiled and no RECORD lists it"));
            continue;
        };
        let full = site.join(&path);
        let bytes = std::fs::read(&full).context(|| format!("reading {}", full.display()))?;
        match check::facts(&path, &bytes) {
            Ok(facts) => by_distribution.entry(owner.clone()).or_default().push(facts),
            Err(why) => problems.push(format!(
                "{path}: is no shared library for x86-64 that the check can read: {why}"
            )),
        }
    }
    for (name, facts) in &by_distribution {
        let chosen = resolved.packages.iter().find(|chosen| chosen.name == *name);
        if chosen.is_some_and(|chosen| !chosen.dukovo && !chosen.abi3) {
            problems.extend(
                facts
                    .iter()
                    .map(|f| format!("{}: a wheel of Python alone holds a compiled file", f.path)),
            );
            continue;
        }
        let subject = check::Subject {
            libs_dirs: check::libs_dirs(name),
            abi3: chosen.is_some_and(|chosen| chosen.abi3),
        };
        problems.extend(
            check::check_wheel(facts, policy, exports, &subject).iter().map(ToString::to_string),
        );
    }
    Ok(problems)
}

/// Compiles every `.py` file of the library `lib` of `bundle` the same way
/// on every run: the hash of the source is what the file keeps, which is
/// not checked (a sealed bundle's files do not change and keep no times of
/// their own), and the path it records for tracebacks is where the file is
/// once the bundle is installed under `prefix`. One process compiles the
/// files in the order of their names: marshal writes a back reference for
/// each object that something else holds too, so a worker that compiled
/// other files before writes some files differently from another, and
/// which worker gets which file changes from run to run.
fn compile(ctx: &Ctx, python: &Path, bundle: &Path, lib: &Path, prefix: &str) -> Result<()> {
    remove_caches(lib)?;
    let mut cmd = Command::new(python);
    cmd.args(["-I", "-m", "compileall", "-q"])
        .args(["--invalidation-mode", "unchecked-hash", "-s"])
        .arg(bundle)
        .args(["-p", prefix])
        .arg(lib)
        // The order of a set's items in the compiled code follows the
        // hashes of its strings.
        .env("PYTHONHASHSEED", "0");
    if ctx.verbose {
        eprintln!("+ {}", process::render(&cmd));
    }
    let output = cmd.output().map_err(|err| process::spawn_error("python3", &err))?;
    if output.status.success() {
        return Ok(());
    }
    let mut said = String::from_utf8_lossy(&output.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&output.stderr));
    Err(Error::new(format!(
        "compiling the bundle's Python files failed ({}):\n{}",
        output.status,
        said.trim_end()
    )))
}

/// A distribution of the bundle, as the license manifest takes it.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub version: String,
    /// An SPDX expression.
    pub license: String,
    /// Its license files, as paths in the bundle.
    pub notices: Vec<String>,
    /// Where its sources are, or `NOASSERTION`.
    pub download: String,
    pub sha256: Option<String>,
}

/// Every distribution in `site`, with the license its metadata gives, or
/// else the recipe's `licenses` states, and its license files; those whose
/// license cannot be read are named together.
fn list_packages(
    ctx: &Ctx,
    port: &str,
    site: &Path,
    bundle: &Path,
    resolved: &Resolved,
    licenses: &BTreeMap<String, String>,
) -> Result<Vec<Listed>> {
    let mut listed = Vec::new();
    let mut unread = Vec::new();
    let mut seen = BTreeSet::new();
    for info in dist_infos(site)? {
        let meta = metadata::read(&info)?;
        let key = lock::normalize(&meta.name);
        let stated = licenses.get(&key).cloned();
        let known = |text: &str| crate::licenses::is_known(&ctx.root, text);
        let source = resolved.packages.iter().find(|chosen| chosen.name == key);
        // A wheel of Dukovo's whose metadata names no license has the
        // license its recipe gives, which `ob wheels` writes into the
        // catalog's own manifest.
        let recipe_license = source.map(|c| c.license.clone()).filter(|l| !l.is_empty());
        let read = || metadata::license(&meta, known).or_else(|why| recipe_license.ok_or(why));
        let license = match stated.map_or_else(read, Ok) {
            Ok(license) => license,
            Err(why) => {
                unread.push(format!("{} {}: {why}", meta.name, meta.version));
                continue;
            }
        };
        let notices = metadata::notice_files(&info, &meta.license_files)?
            .iter()
            .map(|file| file.strip_prefix(bundle).unwrap_or(file).to_string_lossy().into_owned())
            .collect();
        seen.insert(key);
        listed.push(Listed {
            name: meta.name,
            version: meta.version,
            license,
            notices,
            download: source.map_or_else(|| "NOASSERTION".into(), |c| c.download.clone()),
            sha256: source.map(|c| c.download_sha256.clone()),
        });
    }
    if !unread.is_empty() {
        return Err(Error::new(format!(
            "port {port}: the license of a Python package its bundle holds is not known:\n  {}",
            unread.join("\n  ")
        ))
        .hint(
            "a recipe gives the license of a package whose metadata names none under \
             [python-licenses], with a comment saying where it is stated",
        ));
    }
    if let Some(name) = licenses.keys().find(|name| !seen.contains(*name)) {
        bail!(
            "port {port}: [python-licenses] gives a license for {name}, which its bundle does not hold"
        );
    }
    Ok(listed)
}

/// What a port's build leaves of its Python packages, once build.sh has
/// run: no programs for entry points, every file compiled, the compiled
/// files checked against the platform's policy, and the list of the
/// distributions and their licenses in `info`.
///
/// # Errors
///
/// If a compiled file breaks the policy (each is named), the compiling
/// fails, or a license is not known.
pub fn finish(ctx: &Ctx, recipe: &Recipe, spec: &Python, bundle: &Path, info: &Path) -> Result<()> {
    let python = wheels::Python::of(ctx, &spec.line)?;
    let site = site_packages(bundle, &spec.line);
    remove_scheme_folders(&site)?;
    let text = std::fs::read_to_string(info.join(RESOLVED))
        .context(|| format!("reading {}", info.join(RESOLVED).display()))?;
    let resolved: Resolved = serde_json::from_str(&text)
        .map_err(|err| Error::new(format!("{}: {err}", info.join(RESOLVED).display())))?;
    let policy = wheels::load_policy(ctx)?;
    let exports = wheels::load_python(&python, Some(&spec.line))?;
    let problems = compiled_problems(&site, &policy, &exports, &resolved)?;
    if !problems.is_empty() {
        bail!(
            "port {}: its Python packages break the policy of {}:\n  {}",
            recipe.name,
            policy.tag,
            problems.join("\n  ")
        );
    }
    let bundle_spec = recipe.bundle.as_ref().expect("a port with [python] has a [bundle]");
    let lib = bundle.join("lib").join(format!("python{}", spec.line));
    step(&format!("Compiling the Python files of the bundle of port {}", recipe.name));
    compile(
        ctx,
        &python.build_python(),
        bundle,
        &lib,
        &format!("/applications/{}", bundle_spec.key()),
    )?;
    let listed =
        list_packages(ctx, &recipe.name, &site, bundle, &resolved, &recipe.python_licenses)?;
    let json = serde_json::to_string_pretty(&listed)
        .map_err(|err| Error::new(format!("writing {PACKAGES}: {err}")))?;
    ports::write_file(&info.join(PACKAGES), &format!("{json}\n"))
}

/// The distributions the port's last build listed, for its license
/// manifest; none for a build that did not get so far.
///
/// # Errors
///
/// If the list cannot be read.
pub fn listed(info: &Path) -> Result<Option<Vec<Listed>>> {
    let file = info.join(PACKAGES);
    if !file.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|err| Error::new(format!("{}: {err}", file.display())))
}

/// Whether the port's last build installed a wheel of Dukovo's that is not
/// the one `out/wheels` holds now: a build of the wheel that came after
/// the port's, whose stamp does not count it. False when the build left no
/// record or `out/wheels` has no index to compare with.
pub fn wheels_changed(ctx: &Ctx, info: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(info.join(RESOLVED)) else {
        return false;
    };
    let Ok(resolved) = serde_json::from_str::<Resolved>(&text) else {
        return true;
    };
    let Ok(built) = wheels::built(ctx, &resolved.line) else {
        return false;
    };
    resolved.packages.iter().filter(|chosen| chosen.dukovo).any(|chosen| {
        !built.iter().any(|(entry, _)| {
            entry.project == chosen.name
                && entry.version == chosen.version
                && entry.sha256 == chosen.sha256
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::loaded::tests::Fixture;
    use crate::wheels::archive::{self, Member};
    use crate::wheels::check::{Policy, PythonExports};

    const SUM: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// A folder under the temporary folder, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-python-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn context(root: &Path) -> Ctx {
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root: root.to_path_buf(),
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    /// The `[python]` of a recipe, as a port's recipe.toml has it.
    fn spec_of(extra: &str) -> Python {
        let text = format!("line = \"3.12\"\nlock = \"requirements.lock\"\n{extra}");
        toml::from_str(&text).unwrap()
    }

    fn requirement(name: &str, version: &str) -> Requirement {
        Requirement {
            name: name.into(),
            version: version.into(),
            marker: None,
            hashes: vec![SUM.into()],
        }
    }

    /// A Python with pip and its `packaging`, the build machine's, if it
    /// has one: the install and the markers are pip's own, and a build
    /// machine without pip cannot run these tests.
    fn pip_python() -> Option<PathBuf> {
        let python = process::find_program("python3")?;
        let ok = Command::new(&python)
            .args(["-I", "-c", "import pip._vendor.packaging.markers"])
            .output()
            .is_ok_and(|out| out.status.success());
        if !ok {
            eprintln!("no python3 with pip on PATH: the test does not run here");
        }
        ok.then_some(python)
    }

    /// The line of Python of `python`: `3.13`.
    fn line_of(python: &Path) -> String {
        let out = Command::new(python)
            .args([
                "-I",
                "-c",
                "import platform as p; print('.'.join(p.python_version_tuple()[:2]))",
            ])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    #[test]
    fn the_python_table_has_its_fields_and_refuses_others() {
        let text = "name = \"app\"\nversion = \"1\"\nsummary = \"s\"\nlicense = \"MIT\"\n\
                    homepage = \"https://x\"\n";
        let with = |rest: &str| toml::from_str::<Recipe>(&format!("{text}{rest}"));
        let recipe = with(
            "[python]\nline = \"3.12\"\nlock = \"backend/x.lock\"\n\
             replace = { \"psycopg-binary\" = \"psycopg-c\" }\nleave-out = [\"uvloop\"]\n\
             interpreter = true\n[python-licenses]\naiocache = \"BSD-3-Clause\"\n",
        )
        .unwrap();
        let python = recipe.python.unwrap();
        assert_eq!(python.replace["psycopg-binary"], "psycopg-c");
        assert_eq!(python.leave_out, ["uvloop"]);
        assert!(python.interpreter);
        assert_eq!(recipe.python_licenses["aiocache"], "BSD-3-Clause");
        assert!(with("[python]\nline = \"3.12\"\nlock = \"x\"\nextra = 1\n").is_err());
        assert!(with("[python]\nline = \"3.12\"\n").is_err());
    }

    #[test]
    fn a_recipe_with_python_is_a_bundle_whose_names_are_normalized_projects() {
        let none = BTreeMap::new();
        let problem = |python: Option<&Python>, licenses: &BTreeMap<String, String>, bundle| {
            recipe_problem(python, licenses, bundle)
        };
        assert_eq!(problem(Some(&spec_of("")), &none, true), None);
        assert!(problem(Some(&spec_of("")), &none, false).unwrap().contains("[bundle]"));
        let licenses = BTreeMap::from([("aiocache".to_string(), "MIT".to_string())]);
        assert!(problem(None, &licenses, true).unwrap().contains("no [python]"));
        assert_eq!(problem(None, &none, false), None);
        let odd = Python { line: "4.1".into(), ..spec_of("") };
        assert!(problem(Some(&odd), &none, true).unwrap().contains("not a line of Python 3"));
        let upper = spec_of("leave-out = [\"UVLoop\"]\n");
        assert!(problem(Some(&upper), &none, true).unwrap().contains("normalized name"));
        let both = spec_of("leave-out = [\"a\"]\nreplace = { a = \"b\" }\n");
        assert!(problem(Some(&both), &none, true).unwrap().contains("both replaced and left out"));
    }

    #[test]
    fn what_replace_and_leave_out_name_must_be_in_the_lock() {
        let lock = [requirement("psycopg-binary", "3.3.4"), requirement("uvloop", "0.22.1")];
        let spec =
            spec_of("replace = { psycopg-binary = \"psycopg-c\" }\nleave-out = [\"uvloop\"]\n");
        check_names(&spec, &lock, "app").unwrap();
        let gone = spec_of("leave-out = [\"orjson\"]\n");
        let err = check_names(&gone, &lock, "app").unwrap_err().to_string();
        assert_eq!(err, "port app: [python] names orjson, which its lock does not pin");
        let twice = spec_of("replace = { uvloop = \"psycopg-binary\" }\n");
        assert!(check_names(&twice, &lock, "app").unwrap_err().to_string().contains("pins too"));
    }

    fn built(project: &str, version: &str, pure: bool) -> Built {
        let entry = Entry {
            file: format!("{project}-{version}.whl"),
            sha256: SUM.into(),
            size: 5,
            project: project.into(),
            version: version.into(),
            python: "3.12".into(),
            abi3: false,
            pure,
            license: "MIT".into(),
            homepage: String::new(),
            sdist: format!("https://files.example/{project}-{version}.tar.gz"),
            sdist_sha256: SUM.into(),
            links: Vec::new(),
            imports: Vec::new(),
            smoke: None,
        };
        Built { entry, bytes: format!("{project} {version}").into_bytes() }
    }

    #[test]
    fn a_project_with_a_recipe_takes_its_wheel_at_the_locked_version_and_no_other() {
        let dir = scratch("resolve");
        let recipes: BTreeSet<String> =
            ["numpy", "psycopg-c", "orjson", "cffi"].map(String::from).into();
        let wheels = [
            built("numpy", "2.4.6", false),
            built("numpy", "2.5.5", false),
            built("psycopg-c", "3.3.4", false),
            built("orjson", "3.11.9", false),
        ];
        let spec = spec_of("replace = { psycopg-binary = \"psycopg-c\", grpcio = \"grpc-c\" }\n");
        let lock = [
            requirement("numpy", "2.4.6"),
            requirement("psycopg-binary", "3.3.4"),
            requirement("orjson", "3.11.8"),
            requirement("cffi", "2.1.1"),
            requirement("grpcio", "1.85.1"),
        ];
        let (picked, problems) = resolve(&lock, &spec, &recipes, &wheels, |_| {
            panic!("a project with a recipe, or one replaced, is not asked of PyPI")
        })
        .unwrap();
        let names: Vec<(&str, &str)> =
            picked.iter().map(|p| (p.chosen.name.as_str(), p.chosen.version.as_str())).collect();
        assert_eq!(names, [("numpy", "2.4.6"), ("psycopg-c", "3.3.4")]);
        assert!(picked.iter().all(|p| p.chosen.dukovo));
        assert_eq!(picked[1].chosen.download, "https://files.example/psycopg-c-3.3.4.tar.gz");
        assert_eq!(
            problems,
            [
                "orjson 3.11.8: the lock pins orjson 3.11.8, and wheels/orjson builds 3.11.9",
                "cffi 2.1.1: wheels/cffi is not built for this line; run `./ob wheels`",
                "grpcio 1.85.1: it is replaced by grpc-c, which has no recipe in wheels/",
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_project_without_a_recipe_is_fetched_when_pure_and_named_when_it_is_not() {
        let dir = scratch("fetch");
        let file = dir.join("idna-3.20-py3-none-any.whl");
        std::fs::write(&file, b"idna").unwrap();
        let lock = [
            requirement("idna", "3.20"),
            requirement("grpcio", "1.85.1"),
            requirement("old", "0.1"),
            requirement("gone", "9"),
        ];
        let mut asked = Vec::new();
        let (picked, problems) =
            resolve(&lock, &spec_of(""), &BTreeSet::new(), &[], |requirement| {
                asked.push(requirement.name.clone());
                Ok(match requirement.name.as_str() {
                    "idna" => pypi::Fetched::Wheel { path: file.clone(), sha256: SUM.into() },
                    "grpcio" => pypi::Fetched::Absent(pypi::Choice::Compiled),
                    "old" => pypi::Fetched::Absent(pypi::Choice::SdistOnly),
                    _ => pypi::Fetched::Absent(pypi::Choice::NotListed),
                })
            })
            .unwrap();
        assert_eq!(asked, ["idna", "grpcio", "old", "gone"]);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].file, "idna-3.20-py3-none-any.whl");
        assert_eq!(picked[0].bytes, b"idna");
        assert_eq!(picked[0].chosen.download, "https://pypi.org/project/idna/3.20/");
        assert!(!picked[0].chosen.dukovo);
        assert_eq!(problems.len(), 3);
        assert!(problems[0].starts_with("grpcio 1.85.1: compiled, and wheels/ has no recipe"));
        assert!(problems[1].contains("only its source distribution, which ob does not build"));
        assert!(problems[2].contains("no file of it on PyPI has a hash the lock pins"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn markers_are_evaluated_for_radix_by_the_pip_of_the_build_python() {
        let Some(python) = pip_python() else { return };
        let dir = scratch("markers");
        let ctx = context(&dir);
        let line = line_of(&python);
        let markers = [
            "sys_platform == 'radix'",
            "sys_platform == 'win32'",
            "platform_system == 'Dukovo' and python_version >= '3.9'",
            "implementation_name != 'pypy' and platform_python_implementation == 'CPython'",
            "os_name == 'nt'",
            "platform_machine == 'x86_64' and platform_release == '1.0'",
            "python_full_version < '3.0'",
            "sys_platform != 'win32' and sys_platform != 'cygwin'",
        ];
        let holds = evaluate_markers(&ctx, &python, &dir, &line, &markers).unwrap();
        assert_eq!(holds, [true, false, true, true, false, true, false, true]);
        let err = evaluate_markers(&ctx, &python, &dir, "3.9", &markers).unwrap_err();
        assert!(err.to_string().contains("not a Python 3.9"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_lock_lines_that_hold_on_radix_are_kept_less_what_the_recipe_leaves_out() {
        let Some(python) = pip_python() else { return };
        let dir = scratch("applying");
        let ctx = context(&dir);
        let line = line_of(&python);
        let marked = |name: &str, version: &str, marker: &str| Requirement {
            marker: Some(marker.into()),
            ..requirement(name, version)
        };
        let lock = [
            requirement("anyio", "4.0"),
            marked("colorama", "0.4", "sys_platform == 'win32'"),
            marked("numpy", "1.26", "python_version < '3.9'"),
            marked("numpy", "2.4", "python_version >= '3.9'"),
            marked("uvloop", "0.22", "sys_platform != 'win32'"),
        ];
        let mut spec = spec_of("leave-out = [\"uvloop\"]\n");
        spec.line = line;
        let kept = applying(&ctx, &python, &dir, &spec, &lock).unwrap();
        let names: Vec<(&str, &str)> =
            kept.iter().map(|r| (r.name.as_str(), r.version.as_str())).collect();
        assert_eq!(names, [("anyio", "4.0"), ("numpy", "2.4")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A wheel of `name` at `version`, tagged `tag`, with `files` and a
    /// `.dist-info` folder whose METADATA has `metadata` after its name and
    /// version, and the license text `license` if any.
    fn wheel(
        name: &str,
        version: &str,
        tag: &str,
        metadata: &str,
        files: Vec<(&str, Vec<u8>)>,
    ) -> Picked {
        let info = format!("{name}-{version}.dist-info");
        let mut members: Vec<Member> = files
            .into_iter()
            .map(|(path, bytes)| Member { path: path.into(), bytes, mode: 0o644 })
            .collect();
        let text = format!("Metadata-Version: 2.4\nName: {name}\nVersion: {version}\n{metadata}");
        let wheel = format!(
            "Wheel-Version: 1.0\nGenerator: test\nRoot-Is-Purelib: {}\nTag: {tag}\n",
            tag == "py3-none-any"
        );
        members.push(Member { path: format!("{info}/METADATA"), bytes: text.into(), mode: 0o644 });
        members.push(Member { path: format!("{info}/WHEEL"), bytes: wheel.into(), mode: 0o644 });
        let record = archive::record(&info, &members);
        members.push(Member { path: format!("{info}/RECORD"), bytes: record.into(), mode: 0o644 });
        let bytes = archive::zip(&members).unwrap();
        Picked {
            chosen: Chosen {
                name: name.into(),
                version: version.into(),
                sha256: pypi::sha256_hex(&bytes),
                dukovo: tag != "py3-none-any",
                abi3: false,
                download: format!("https://example.org/{name}"),
                download_sha256: SUM.into(),
                license: String::new(),
            },
            file: format!("{name}-{version}-{tag}.whl"),
            bytes,
        }
    }

    /// The tiny application: `app` and `lib`, of Python alone (`app` with a
    /// program and a header, which pip keeps outside the library), and `ext`
    /// with a compiled module, as `module` has it.
    fn tiny_app(module: &[u8]) -> Vec<Picked> {
        vec![
            wheel(
                "app",
                "1.0",
                "py3-none-any",
                "License-Expression: MIT\nLicense-File: LICENSE\n",
                vec![
                    ("app/__init__.py", b"import lib\nVALUE = 1\n".to_vec()),
                    ("app-1.0.dist-info/licenses/LICENSE", b"MIT, by app\n".to_vec()),
                    ("app-1.0.data/scripts/app-tool", b"#!python\nprint(1)\n".to_vec()),
                    ("app-1.0.data/headers/app.h", b"int app;\n".to_vec()),
                ],
            ),
            wheel(
                "lib",
                "2.0",
                "py3-none-any",
                "License: BSD-3-Clause\n",
                vec![("lib.py", b"X = {'a', 'b'}\n".to_vec())],
            ),
            wheel(
                "ext",
                "3.0",
                "cp312-cp312-dukovo_1_0_x86_64",
                "Classifier: License :: OSI Approved :: MIT License\n",
                vec![("ext/_speed.cpython-312-x86_64-radix.so", module.to_vec())],
            ),
        ]
    }

    fn compiled_module() -> Vec<u8> {
        Fixture::new().needed(b"libc.so").undefined("strlen").undefined("PyModule_Create2").bytes()
    }

    fn policy() -> (Policy, PythonExports) {
        let mut policy = Policy::parse(check::DUKOVO_1_0).unwrap();
        policy.exports.insert("libc.so".into(), ["strlen".to_string()].into());
        let python = PythonExports {
            all: ["PyModule_Create2".to_string()].into(),
            ..PythonExports::default()
        };
        (policy, python)
    }

    fn resolved_of(picked: Vec<Picked>) -> Resolved {
        Resolved { line: "3.12".into(), packages: picked.into_iter().map(|p| p.chosen).collect() }
    }

    /// Installs the tiny application into a bundle in `root`, with pip as
    /// `finish` does the rest, and returns the bundle and what was chosen.
    fn install_tiny_app(python: &Path, root: &Path, module: &[u8]) -> (PathBuf, Resolved) {
        let ctx = context(root);
        let bundle = root.join("bundle");
        let site = site_packages(&bundle, "3.12");
        std::fs::create_dir_all(&site).unwrap();
        let picked = tiny_app(module);
        pip_install(&ctx, python, "dukovo_1_0_x86_64", "3.12", &picked, &root.join("work"), &site)
            .unwrap();
        (bundle, resolved_of(picked))
    }

    /// Every file under `folder` with its mode and SHA-256, sorted.
    fn files_of(folder: &Path) -> Vec<String> {
        use std::os::unix::fs::PermissionsExt as _;
        let mut found = Vec::new();
        let mut stack = vec![folder.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for path in std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let mode = path.metadata().unwrap().permissions().mode() & 0o777;
                    let sum = pypi::sha256_hex(&std::fs::read(&path).unwrap());
                    let name = path.strip_prefix(folder).unwrap().display().to_string();
                    found.push(format!("{mode:o} {sum} {name}"));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_tiny_app_is_installed_offline_without_what_pip_keeps_outside_the_library() {
        let Some(python) = pip_python() else { return };
        let root = scratch("install");
        let (bundle, _) = install_tiny_app(&python, &root, &compiled_module());
        let site = site_packages(&bundle, "3.12");
        for file in ["app/__init__.py", "lib.py", "ext/_speed.cpython-312-x86_64-radix.so"] {
            assert!(site.join(file).is_file(), "{file}");
        }
        assert!(site.join("bin/app-tool").is_file());
        // Its place under include/ is the running Python's, which pip names.
        assert!(site.join("include").is_dir());
        remove_scheme_folders(&site).unwrap();
        assert!(!site.join("bin").exists() && !site.join("include").exists());
        let record = std::fs::read_to_string(site.join("app-1.0.dist-info/RECORD")).unwrap();
        assert!(record.contains("app/__init__.py,"), "{record}");
        assert!(!record.contains("../") && !record.contains("app-tool"), "{record}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn pip_is_given_nothing_the_lock_does_not_pin() {
        let Some(python) = pip_python() else { return };
        let root = scratch("hashes");
        let ctx = context(&root);
        let site = root.join("site");
        std::fs::create_dir_all(&site).unwrap();
        let mut picked = tiny_app(&compiled_module());
        picked[1].chosen.sha256 = SUM.into();
        let result = pip_install(
            &ctx,
            &python,
            "dukovo_1_0_x86_64",
            "3.12",
            &picked,
            &root.join("w"),
            &site,
        );
        assert!(result.is_err());
        assert!(!site.join("lib.py").exists(), "pip installed a wheel whose hash is not pinned");
        // A wheel for another platform than Dukovo's is not installed.
        let site = root.join("other");
        std::fs::create_dir_all(&site).unwrap();
        let picked = tiny_app(&compiled_module());
        let result = pip_install(
            &ctx,
            &python,
            "manylinux_2_28_x86_64",
            "3.12",
            &picked,
            &root.join("w"),
            &site,
        );
        assert!(result.is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn every_compiled_file_is_held_to_the_policy_as_its_wheel_is() {
        let Some(python) = pip_python() else { return };
        let root = scratch("policy");
        let (policy, exports) = policy();
        let (bundle, resolved) = install_tiny_app(&python, &root, &compiled_module());
        let site = site_packages(&bundle, "3.12");
        assert_eq!(
            compiled_problems(&site, &policy, &exports, &resolved).unwrap(),
            Vec::<String>::new()
        );
        // A symbol that no library the module needs defines.
        let bad = Fixture::new().needed(b"libc.so").undefined("SSL_new").bytes();
        std::fs::write(site.join("ext/_speed.cpython-312-x86_64-radix.so"), &bad).unwrap();
        let found = compiled_problems(&site, &policy, &exports, &resolved).unwrap();
        assert_eq!(
            found,
            [
                "ext/_speed.cpython-312-x86_64-radix.so: uses a symbol that no library it needs defines: SSL_new"
            ]
        );
        // A compiled file in a wheel of Python alone, and one that no RECORD lists.
        std::fs::write(site.join("lib.so"), compiled_module()).unwrap();
        std::fs::write(site.join("stray.so"), compiled_module()).unwrap();
        let record = site.join("lib-2.0.dist-info/RECORD");
        let text = std::fs::read_to_string(&record).unwrap();
        std::fs::write(&record, format!("lib.so,,\n{text}")).unwrap();
        let found = compiled_problems(&site, &policy, &exports, &resolved).unwrap();
        assert!(
            found.contains(&"lib.so: a wheel of Python alone holds a compiled file".to_string())
        );
        assert!(found.contains(&"stray.so: is compiled and no RECORD lists it".to_string()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_files_are_compiled_for_the_path_they_have_once_installed_and_are_the_same_every_run() {
        let Some(python) = pip_python() else { return };
        let mut runs = Vec::new();
        for run in ["one", "two"] {
            let root = scratch(&format!("compile-{run}"));
            let ctx = context(&root);
            let (bundle, _) = install_tiny_app(&python, &root, &compiled_module());
            let site = site_packages(&bundle, "3.12");
            remove_scheme_folders(&site).unwrap();
            let lib = bundle.join("lib/python3.12");
            compile(&ctx, &python, &bundle, &lib, "/applications/org.example.app").unwrap();
            runs.push((root, bundle));
        }
        let pycache = site_packages(&runs[0].1, "3.12").join("app/__pycache__");
        let pyc = std::fs::read_dir(&pycache).unwrap().flatten().next().unwrap().path();
        let bytes = std::fs::read(pyc).unwrap();
        // A hash-based file whose source is not checked, with the path it has
        // on the machine the bundle is installed on.
        assert_eq!(bytes[4..8], [1, 0, 0, 0]);
        let want = b"/applications/org.example.app/lib/python3.12/site-packages/app/__init__.py";
        assert!(bytes.windows(want.len()).any(|window| window == want));
        assert_eq!(files_of(&runs[0].1), files_of(&runs[1].1));
        for (root, _) in runs {
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn each_distribution_is_listed_with_its_license_files_and_where_it_came_from() {
        let Some(python) = pip_python() else { return };
        let root = scratch("listed");
        let ctx = context(&root);
        let (bundle, resolved) = install_tiny_app(&python, &root, &compiled_module());
        let site = site_packages(&bundle, "3.12");
        let none = BTreeMap::new();
        let listed = list_packages(&ctx, "app", &site, &bundle, &resolved, &none).unwrap();
        let names: Vec<(&str, &str, &str)> = listed
            .iter()
            .map(|p| (p.name.as_str(), p.version.as_str(), p.license.as_str()))
            .collect();
        assert_eq!(
            names,
            [("app", "1.0", "MIT"), ("ext", "3.0", "MIT"), ("lib", "2.0", "BSD-3-Clause")]
        );
        assert_eq!(
            listed[0].notices,
            ["lib/python3.12/site-packages/app-1.0.dist-info/licenses/LICENSE"]
        );
        assert_eq!(listed[0].download, "https://example.org/app");
        assert_eq!(listed[0].sha256.as_deref(), Some(SUM));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_license_that_cannot_be_read_is_an_error_unless_the_recipe_states_it() {
        let Some(python) = pip_python() else { return };
        let root = scratch("unread");
        let ctx = context(&root);
        let (bundle, mut resolved) = install_tiny_app(&python, &root, &compiled_module());
        let site = site_packages(&bundle, "3.12");
        let metadata = site.join("lib-2.0.dist-info/METADATA");
        let text = std::fs::read_to_string(&metadata).unwrap();
        std::fs::write(&metadata, text.replace("License: BSD-3-Clause\n", "License: BSD\n"))
            .unwrap();
        let err = list_packages(&ctx, "app", &site, &bundle, &resolved, &BTreeMap::new())
            .unwrap_err()
            .to_string();
        assert!(err.starts_with(
            "port app: the license of a Python package its bundle holds is not known:"
        ));
        assert!(err.contains("lib 2.0: "), "{err}");
        let stated = BTreeMap::from([("lib".to_string(), "BSD-3-Clause".to_string())]);
        let listed = list_packages(&ctx, "app", &site, &bundle, &resolved, &stated).unwrap();
        assert_eq!(listed[2].license, "BSD-3-Clause");
        // A wheel of Dukovo's falls back on the license its recipe gives.
        let wheel = resolved.packages.iter_mut().find(|chosen| chosen.name == "lib").unwrap();
        wheel.license = "MIT".into();
        let listed =
            list_packages(&ctx, "app", &site, &bundle, &resolved, &BTreeMap::new()).unwrap();
        assert_eq!(listed[2].license, "MIT");
        // An entry for a package the bundle does not hold would outlive it.
        let stale = BTreeMap::from([("gone".to_string(), "MIT".to_string())]);
        let err = list_packages(&ctx, "app", &site, &bundle, &resolved, &stale).unwrap_err();
        assert!(err.to_string().contains("[python-licenses] gives a license for gone"), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_wheel_of_dukovos_that_changed_since_the_port_was_built_builds_it_again() {
        let root = scratch("changed");
        let ctx = context(&root);
        let info = root.join("info");
        std::fs::create_dir_all(&info).unwrap();
        // No record of a build: nothing to compare.
        assert!(!wheels_changed(&ctx, &info));
        let resolved =
            resolved_of(vec![wheel("ext", "3.0", "cp312-cp312-dukovo_1_0_x86_64", "", vec![])]);
        let sum = resolved.packages[0].sha256.clone();
        std::fs::write(info.join(RESOLVED), serde_json::to_string(&resolved).unwrap()).unwrap();
        // No index of wheels: the port is left as it is.
        assert!(!wheels_changed(&ctx, &info));
        let index = |sha: &str| {
            let mut entry = built("ext", "3.0", false).entry;
            entry.sha256 = sha.into();
            let wheels = serde_json::json!({ "wheels": [entry] });
            let folder = ctx.out.join("wheels");
            std::fs::create_dir_all(folder.join("3.12")).unwrap();
            std::fs::write(folder.join("3.12").join(&entry.file), b"x").unwrap();
            std::fs::write(folder.join("wheels.json"), wheels.to_string()).unwrap();
        };
        index(&sum);
        assert!(!wheels_changed(&ctx, &info));
        index(SUM);
        assert!(wheels_changed(&ctx, &info));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
