// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cargo as an SDK runs it, for Dukovo and for the developer's own
//! computer (ADR 1241).
//!
//! A developer's `Cargo.toml` says nothing of Dukovo's: `--config`
//! arguments give Cargo the changed crates, the target's flags and the
//! profile that `dukovo run` builds with. A build for Dukovo has a lock and
//! a folder of its own, `target/dukovo/`, so that the app's own lock names
//! the crates crates.io has ([`crate::patches`]) and an editor at work does
//! not wait for it.
//!
//! What a build writes is the same whichever computer it runs on and
//! wherever the project is: rustc runs through `dukovo` itself, which names
//! crates by what they are ([`crate::identity`]), and every folder that is
//! not the same on another computer is written under a name.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde::{Deserialize, Serialize};

use crate::error::{make_folder, not_run, read, write};
use crate::identity::{self, Maps};
use crate::kit::{self, Kit};
use crate::patches::{self, Settled, toml_text};
use crate::toolchain::{self, compiler_name};
use crate::{Context, Error, Result, TARGET, given};

/// The variable that makes `dukovo` run rustc for Cargo, and holds the
/// [`Maps`] of the build.
pub const MAPS: &str = "DUKOVO_RUSTC_MAPS";
/// The wrapper Cargo would have run rustc through otherwise.
pub const NEXT: &str = "DUKOVO_RUSTC_NEXT_WRAPPER";

/// The variable that says to the Cargo of the SDK's toolchain that it is
/// given the SDK's crates already ([`crate::as_cargo`]).
pub(crate) const GIVEN: &str = "DUKOVO_CARGO_GIVEN";

/// What the project's folder is called in what a build writes.
pub const APP: &str = "/app";
/// What the SDK's package is called there.
pub const SDK: &str = "/dukovo-sdk";
/// What Cargo's home, with the crates it fetched, is called there.
const CARGO_HOME: &str = "/cargo";
/// What a build folder outside the project is called there.
const BUILD: &str = "/app-target";
/// What the folder is called that a crate beside the project is in, by its
/// name.
const CRATES: &str = "/crates";

/// The variables that would change what a build writes, or say otherwise
/// than what it is given here.
const NOT_THE_CALLERS: [&str; 14] = [
    "CARGO_BUILD_RUSTC",
    "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    "CARGO_BUILD_RUSTC_WRAPPER",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_TARGET",
    "CARGO_BUILD_TARGET_DIR",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_TARGET_DIR",
    "CARGO_TARGET_X86_64_UNKNOWN_RADIX_LINKER",
    "CARGO_TARGET_X86_64_UNKNOWN_RADIX_RUSTFLAGS",
    "RUSTC",
    "RUSTC_BOOTSTRAP",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTFLAGS",
];

/// Whether the variable `name`, which is right for a build for the
/// developer's own computer, would change a `profile` build for Dukovo:
/// flags for that computer's C code, such as those of its processor, and
/// for what is packed, or looks at that, the settings of a profile, which
/// are the project's to make.
fn is_of_the_host(name: &str, profile: Profile) -> bool {
    ["CFLAGS", "CXXFLAGS"].contains(&name)
        || ((profile.is_for_others() || profile == Profile::Trace)
            && (name == "CARGO_INCREMENTAL" || name.starts_with("CARGO_PROFILE_")))
}

/// A package of the developer's, where Cargo finds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// Its `Cargo.toml`.
    pub manifest: PathBuf,
    /// Its name.
    pub name: String,
    /// The program of it that is the app's.
    pub program: String,
    /// The folder of its workspace, its own when it is in none.
    pub workspace: PathBuf,
    /// Where its workspace's builds go.
    pub target: PathBuf,
}

/// What a build is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Trying the app: built again quickly, with the lines of its code
    /// and the checks of a debug build.
    Run,
    /// Seeing the app on the developer's own computer while its code
    /// changes: built again the quickest.
    Watch,
    /// Seeing where a version for others spends its time: the project's own
    /// release profile, with the lines of its code and DukUI's marks.
    Trace,
    /// A version for others: the project's own release profile.
    Release,
    /// A version for others that is the same to the byte whichever system it
    /// is built on, macOS too: [`Profile::Release`] without the step of the
    /// compiler that is not ([`Cargo::flags`]), and slower for it.
    Reproducible,
}

impl Profile {
    /// The name of Cargo's profile, and of its folder.
    const fn name(self) -> &'static str {
        match self {
            Profile::Run => "dukovo-run",
            Profile::Watch => "dukovo-watch",
            Profile::Trace => "dukovo-trace",
            Profile::Release => "release",
            Profile::Reproducible => "dukovo-reproducible",
        }
    }

    /// The profile's settings, which stand before the project's own. The
    /// lines of the crates an app uses are left out: they are most of a
    /// program, which is linked, signed and sent at each change, and what is
    /// told of a run is where in the app's own code it was. DukUI is a debug
    /// build wherever the app is one: it says what the app does wrong and
    /// keeps what enters it, which a release build never does.
    fn settings(self) -> &'static [&'static str] {
        match self {
            Profile::Run => &[
                "inherits=\"release\"",
                "opt-level=1",
                "debug=\"line-tables-only\"",
                "strip=\"none\"",
                "debug-assertions=true",
                "overflow-checks=true",
                "lto=\"off\"",
                "codegen-units=256",
                "incremental=true",
                "package.\"*\".opt-level=3",
                "package.\"*\".debug=false",
                "package.\"*\".debug-assertions=false",
                "package.dukui.debug-assertions=true",
            ],
            // The app's own code is not made faster, which would take
            // longer than it saves: what draws is in the crates it uses.
            Profile::Watch => &[
                "inherits=\"dev\"",
                "opt-level=0",
                "debug=\"line-tables-only\"",
                "incremental=true",
                "package.\"*\".opt-level=3",
                "package.\"*\".debug=false",
                "build-override.opt-level=3",
            ],
            Profile::Trace => &[
                "inherits=\"release\"",
                "debug=\"line-tables-only\"",
                "strip=\"none\"",
                "package.\"*\".debug=false",
            ],
            // The lines of its code, which `dukovo pack` keeps as symbols
            // and takes out of the program that it ships.
            Profile::Release => &["debug=\"line-tables-only\"", "strip=\"none\""],
            Profile::Reproducible => {
                &["inherits=\"release\"", "debug=\"line-tables-only\"", "strip=\"none\""]
            }
        }
    }

    /// Whether it is a version for others, which is shipped without the lines
    /// of its code.
    #[must_use]
    pub const fn is_for_others(self) -> bool {
        matches!(self, Profile::Release | Profile::Reproducible)
    }

    /// Whether DukUI marks what an app built with it does, for `dukovo
    /// trace`. In what is for others there is none of it.
    const fn has_marks(self) -> bool {
        matches!(self, Profile::Run | Profile::Trace)
    }
}

/// The flags by which the code of a version for others is the same whichever
/// computer builds it.
pub const SAME_EVERYWHERE: [&str; 2] = [
    // LLVM gives a function that several parts of a crate came to share a
    // name with a sum of the part that it is from, lines and all, and orders
    // functions by their names. rustc writes a path in the lines with `\` on
    // Windows. With this the name has the part's own name instead.
    "-Cllvm-args=-use-source-filename-for-promoted-locals",
    // LLVM works out the sine of a number that it knows, and the like, with
    // the C library of the computer that it runs on, and the last bit of
    // those is another on Windows. With this the app does it where it runs.
    "-Cllvm-args=-disable-fp-call-folding",
];

/// The crates an app's builds for Dukovo take, as [`Cargo::settle`] found
/// them.
#[derive(Clone, Debug)]
pub struct Crates {
    /// The changed crates among them, and those not changed that should be.
    settled: Settled,
    /// The lock that names them all.
    lock: PathBuf,
}

/// An SDK's Cargo for one package.
#[derive(Clone, Copy, Debug)]
pub struct Cargo<'a> {
    /// The SDK's package.
    pub kit: &'a Kit,
    /// The SDK's toolchain ([`crate::toolchain::make`]).
    pub toolchain: &'a Path,
    /// This program, which rustc is run through.
    pub wrapper: &'a Path,
    /// What is built.
    pub package: &'a Package,
}

impl Cargo<'_> {
    /// Cargo for the developer's own computer, as the app's tests need it:
    /// `subcommand` on the app's package, given DukUI.
    #[must_use]
    pub fn host(&self, subcommand: &str) -> Command {
        // An app that is tested before it is built takes the crates the SDK
        // was tried with too, and not the newest there are.
        let given = given::given(self.kit, &self.package.workspace, true, |sub| self.plain(sub));
        let mut cmd = self.plain(subcommand);
        cmd.args(patches::configs(&given));
        // What this Cargo writes is read, and with `quiet` in the person's
        // settings libtest names no test. `verbose` there adds lines to the
        // standard error alone.
        cmd.args(["--config", "term.quiet=false"]);
        cmd
    }

    /// Cargo for the developer's own computer, as [`Self::host`], building
    /// with `profile` in the folder of `dukovo`'s builds, so that it and an
    /// editor at work do not wait for each other.
    #[must_use]
    pub fn host_with(&self, subcommand: &str, profile: Profile) -> Command {
        let mut cmd = self.host(subcommand);
        self.build_with(&mut cmd, profile);
        cmd
    }

    /// `cargo metadata` of what the app's program for Dukovo is made of. A
    /// crate that only another system's program holds is not in it.
    #[must_use]
    pub fn metadata(&self) -> Command {
        let mut cmd = self.host("metadata");
        cmd.args(["--format-version", "1", "--filter-platform", TARGET]);
        cmd.arg("--config").arg(self.flags_setting(Profile::Release));
        cmd
    }

    /// The name that the app's `Cargo.toml` has for DukUI, if its program
    /// takes it.
    #[must_use]
    pub fn dukui(&self) -> Option<String> {
        dukui_in(&read(&self.package.manifest).ok()?)
    }

    /// Builds the app's program for the developer's own computer with
    /// `features`, as [`Self::host_with`] and with [`Profile::Watch`], and
    /// gives its file.
    ///
    /// # Errors
    ///
    /// If it does not build. Cargo has then said why.
    pub fn host_program(&self, features: &str) -> Result<PathBuf> {
        let mut cmd = self.host_with("build", Profile::Watch);
        cmd.args(["--bin", &self.package.program, "--features", features]);
        let built = messages_of(&mut cmd)?;
        let wrong = || Error::new(format!("{} does not build", self.package.name));
        let built = built.ok_or_else(wrong)?;
        programs_of(&built, false).pop().ok_or_else(wrong)
    }

    /// Builds the app's program for Dukovo and gives its file. `say` is
    /// told of each crate that is moved to the version Dukovo changes.
    ///
    /// # Errors
    ///
    /// If the app's crates cannot be settled, or it does not build. Cargo
    /// has then said why.
    pub fn build(&self, profile: Profile, say: &dyn Fn(&str)) -> Result<PathBuf> {
        let crates = self.settle(say)?;
        let status = self
            .build_command(profile, &crates)
            .stdin(Stdio::null())
            .status()
            .map_err(|err| not_run("cargo", &err).hint("Rust comes from https://rustup.rs"))?;
        if !status.success() {
            let what = format!("{} does not build for Dukovo", self.package.name);
            return Err(not_built(what, &crates.settled));
        }
        let program = &self.package.program;
        Ok(self.cargo_folder().join(TARGET).join(profile.name()).join(program))
    }

    /// Cargo building the app's program for Dukovo, of `crates`.
    #[must_use]
    pub fn build_command(&self, profile: Profile, crates: &Crates) -> Command {
        let mut cmd = self.radix("build", profile, crates);
        cmd.args(["--bin", &self.package.program]);
        let manifest = profile.has_marks().then(|| read(&self.package.manifest).ok()).flatten();
        if let Some(dukui) = manifest.as_deref().and_then(dukui_in) {
            cmd.args(["--features", &format!("{dukui}/marks")]);
        }
        cmd
    }

    /// Builds the app's test programs for Dukovo, as `cargo test` makes
    /// them, and gives their files. `say` is as for [`Self::build`].
    ///
    /// # Errors
    ///
    /// As for [`Self::build`].
    pub fn test_programs(&self, profile: Profile, say: &dyn Fn(&str)) -> Result<Vec<PathBuf>> {
        let crates = self.settle(say)?;
        let mut cmd = self.radix("test", profile, &crates);
        cmd.arg("--no-run");
        let built = messages_of(&mut cmd)?.ok_or_else(|| {
            let what = format!("the tests of {} do not build for Dukovo", self.package.name);
            not_built(what, &crates.settled)
        })?;
        Ok(programs_of(&built, true))
    }

    /// Settles which crates the app takes and writes the lock of its builds
    /// for Dukovo. It holds until the app's `Cargo.toml` or its own lock
    /// changes. `say` is as for [`Self::build`].
    ///
    /// # Errors
    ///
    /// If Cargo cannot read the app, or finds no crates that fit.
    pub fn settle(&self, say: &dyn Fn(&str)) -> Result<Crates> {
        let lock = self.package.workspace.join(kit::LOCK);
        if !lock.exists() {
            given::begin_lock(self.kit, &self.package.workspace)?;
        }
        let given = given::offered(self.kit, &self.package.workspace);
        let changed = self.kit.changed();
        let arguments = patches::configs(&given);
        let patches = (&*given, &*changed);
        let settled = patches::settle(&lock, &self.package.name, patches, say, |subcommand| {
            let mut cmd = self.plain(subcommand);
            cmd.args(&arguments);
            cmd
        })?;
        make_folder(&self.folder())?;
        self.forget_another_kits()?;
        let own_lock = self.lock_of_builds(&lock)?;
        Ok(Crates { settled, lock: own_lock })
    }

    /// Whether a build leaves the app's own `Cargo.lock` as it is: there is
    /// one, and [`Self::settle`] has nothing to change in it.
    #[must_use]
    pub fn keeps_the_lock(&self) -> bool {
        let offered = given::offered(self.kit, &self.package.workspace);
        let patches = [offered, self.kit.changed()].concat();
        let lock = std::fs::read_to_string(self.package.workspace.join(kit::LOCK));
        lock.is_ok_and(|lock| patches::is_settled(&lock, &self.package.name, &patches))
    }

    /// The lock of the builds for Dukovo, which begins as the app's own,
    /// `lock`. Cargo puts the changed crates into it at the first build and
    /// says each of them, so it stays until the app's lock or the SDK's
    /// package is another.
    fn lock_of_builds(&self, lock: &Path) -> Result<PathBuf> {
        let ours = self.folder().join(kit::LOCK);
        let note = self.folder().join("Cargo.lock.from");
        let from = self.kit.archive().map(|archive| Ok(format!("# {archive}\n{}", read(lock)?)));
        let from = from.transpose()?;
        let kept = from.is_some() && ours.exists() && std::fs::read_to_string(&note).ok() == from;
        if !kept {
            std::fs::copy(lock, &ours).context(|| format!("writing {}", ours.display()))?;
            write(&note, &from.unwrap_or_default())?;
        }
        Ok(ours)
    }

    /// Takes away what was built with another package of the same SDK, or
    /// by a `dukovo` that names crates in another way. Cargo builds a crate
    /// again when the compiler or the crate is another, and does not look
    /// at the standard library and the C library, which a package signed
    /// again may have others of.
    fn forget_another_kits(&self) -> Result<()> {
        let Some(archive) = self.kit.archive() else { return Ok(()) };
        let with = format!("{}\n{archive}\n", identity::FORMAT);
        // A workspace's apps may be of several SDKs, in one folder.
        let note = self.folder().join(format!("built-with-{}", self.kit.about.sdk));
        if std::fs::read_to_string(&note).is_ok_and(|before| before == with) {
            return Ok(());
        }
        let built = self.cargo_folder();
        if built.exists() {
            std::fs::remove_dir_all(&built).context(|| format!("removing {}", built.display()))?;
        }
        write(&note, &with)
    }

    /// Where the builds for Dukovo and what `dukovo` makes of them go.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        self.package.target.join("dukovo")
    }

    /// Cargo's own part of [`Self::folder`].
    fn cargo_folder(&self) -> PathBuf {
        self.folder().join("cargo")
    }

    /// Cargo for Dukovo's target, of `crates`.
    fn radix(&self, subcommand: &str, profile: Profile, crates: &Crates) -> Command {
        let mut cmd = self.plain(subcommand);
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(|name| is_of_the_host(name, profile)) {
                cmd.env_remove(name);
            }
        }
        cmd.args(["--target", TARGET]);
        self.build_with(&mut cmd, profile);
        let mut config = |line: String| {
            cmd.arg("--config").arg(line);
        };
        config(format!("resolver.lockfile-path={}", toml_text(&crates.lock.display().to_string())));
        config(self.flags_setting(profile));
        cmd.args(patches::configs(&crates.settled.used));
        let compiler = self.toolchain.join("bin").join(compiler_name());
        let variable = TARGET.replace('-', "_");
        cmd.env(format!("CC_{variable}"), compiler);
        // The linker writes its own version into a program with where it was
        // built from, which is not the same for the one Rust has on Linux.
        cmd.env("LLD_VERSION", "Linker: LLD");
        cmd
    }

    /// Has `cmd` build with `profile` in the folder of `dukovo`'s builds.
    fn build_with(&self, cmd: &mut Command, profile: Profile) {
        cmd.args(["--profile", profile.name(), "--target-dir"]).arg(self.cargo_folder());
        for setting in profile.settings() {
            cmd.arg("--config").arg(format!("profile.{}.{setting}", profile.name()));
        }
    }

    /// Cargo with the SDK's toolchain on the app's package, and rustc run
    /// through this program.
    fn plain(&self, subcommand: &str) -> Command {
        let mut cmd = Command::new("cargo");
        cmd.arg(subcommand).arg("--manifest-path").arg(&self.package.manifest).env(GIVEN, "1");
        if let Some(next) = std::env::var_os("RUSTC_WRAPPER").filter(|next| !next.is_empty()) {
            cmd.env(NEXT, next);
        }
        for variable in NOT_THE_CALLERS {
            cmd.env_remove(variable);
        }
        // Where the person has builds go, which their variable said to the
        // Cargo that was asked for it.
        cmd.env("CARGO_TARGET_DIR", &self.package.target)
            .env("RUSTUP_TOOLCHAIN", toolchain::name(&self.kit.about.sdk))
            .env("RUSTC_WRAPPER", self.wrapper)
            .env(MAPS, self.maps().encode());
        cmd
    }

    /// [`Self::flags`] as a setting of Cargo's.
    fn flags_setting(&self, profile: Profile) -> String {
        let flags: Vec<String> = self.flags(profile).iter().map(|flag| toml_text(flag)).collect();
        format!("target.{TARGET}.rustflags=[{}]", flags.join(","))
    }

    /// rustc's flags for Dukovo's target. rustc takes a target that is not
    /// its own only among unstable options. A crate that names the C
    /// library itself finds it in the target's folder. The maps are left to
    /// [`run_rustc`]: Cargo builds every crate again when a flag is another,
    /// so two apps with one folder of builds would build DukUI in turns.
    ///
    /// [`Profile::Reproducible`] leaves out LLVM's step that joins single
    /// numbers into vectors. Of choices that are as good it takes the one
    /// that a sort leaves first, and the C++ library that LLVM was built with
    /// decides which that is: on macOS a function can become other code than
    /// on Linux and Windows.
    fn flags(&self, profile: Profile) -> Vec<String> {
        let libraries = self.toolchain.join("lib").join("rustlib").join(TARGET).join("lib");
        let mut flags =
            vec!["-Zunstable-options".to_string(), format!("-Lnative={}", libraries.display())];
        if profile == Profile::Reproducible {
            flags.push("-Cno-vectorize-slp".to_string());
        }
        if profile.is_for_others() {
            flags.extend(SAME_EVERYWHERE.map(str::to_string));
        }
        flags
    }

    /// The folders that are not the same on another computer, by name.
    fn maps(&self) -> Maps {
        let mut named = vec![
            (self.package.workspace.clone(), APP),
            (self.kit.folder.clone(), SDK),
            (self.folder(), BUILD),
        ];
        if let Some(folder) = home() {
            named.push((folder, CARGO_HOME));
        }
        // Cargo names a folder that is reached through a link by either
        // path.
        let real = |folder: &Path| folder.canonicalize().ok();
        let also: Vec<(PathBuf, &str)> = named
            .iter()
            .filter_map(|(folder, name)| {
                real(folder).filter(|real| real != folder).map(|r| (r, *name))
            })
            .collect();
        Maps::new(
            named
                .into_iter()
                .chain(also)
                .map(|(folder, name)| (folder.display().to_string(), name.to_string())),
        )
    }
}

/// The name that `manifest`, the text of a `Cargo.toml`, has for DukUI, if
/// the program takes it.
fn dukui_in(manifest: &str) -> Option<String> {
    let manifest: toml::Table = manifest.parse().ok()?;
    let needs = manifest.get("dependencies")?.as_table()?;
    let of = |need: &toml::Value, key: &str| need.get(key).cloned();
    let is_dukui = |(name, need): &(&String, &toml::Value)| {
        let package = of(need, "package");
        let package = package.as_ref().and_then(toml::Value::as_str).unwrap_or(name);
        // One that may be left out would be taken in by the feature.
        package == "dukui" && of(need, "optional") != Some(toml::Value::Boolean(true))
    };
    needs.iter().find(is_dukui).map(|(name, _)| name.clone())
}

/// The error that `what` did not build, with the crates that are there
/// without Dukovo's change: rustc says what is wrong in one, and not that
/// another version of it would do.
fn not_built(what: String, settled: &Settled) -> Error {
    if settled.unchanged.is_empty() {
        return Error::new(what);
    }
    Error::new(what).hint(format!(
        "Dukovo changes these crates so that they run on it, and not at the version the app takes:\n  \
         {}\nIf the errors are in one of them, give the app a version of the crate that needs it \
         that takes the changed one.",
        settled.unchanged.join("\n  ")
    ))
}

/// Runs rustc as Cargo asks for it with `argv`, when this program is started
/// as the wrapper [`Cargo`] names: None when it is not.
#[must_use]
pub fn run_rustc(argv: &[String]) -> Option<ExitCode> {
    let variable = |name| std::env::var(name).unwrap_or_default();
    let maps = Maps::decode(&std::env::var(MAPS).ok()?);
    let crate_folder = variable("CARGO_MANIFEST_DIR");
    let maps = with_crate(maps, &crate_folder, &variable("CARGO_PKG_NAME"));
    let mut argv = argv.to_vec();
    if is_of_the_sdk(&crate_folder, &maps) && !argv.iter().any(|arg| arg.starts_with(CAP_LINTS)) {
        argv.push(format!("{CAP_LINTS}=allow"));
    }
    identity::run("dukovo", &argv, &maps, Some(TARGET), std::env::var_os(NEXT))
}

/// `maps` and, for the crate `name` in a `folder` that is in none of theirs,
/// as one beside the project is, that folder by the crate's name.
fn with_crate(maps: Maps, folder: &str, name: &str) -> Maps {
    if folder.is_empty() || maps.has(folder) {
        return maps;
    }
    maps.and([(folder.to_string(), format!("{CRATES}/{name}"))])
}

/// rustc's option for how much of a crate's warnings is said. Cargo has none
/// said of a crate from crates.io, and takes the SDK's, which are in
/// folders, for the developer's own.
const CAP_LINTS: &str = "--cap-lints";

/// Whether the crate in `folder` is one of the SDK's package.
fn is_of_the_sdk(folder: &str, maps: &Maps) -> bool {
    maps.normalize(folder).strip_prefix(SDK).is_some_and(|below| below.starts_with('/'))
}

/// Runs `cargo`, which builds, and gives its messages, of which those for a
/// person are shown. None if it does not build.
fn messages_of(cargo: &mut Command) -> Result<Option<String>> {
    let built = cargo
        .args(["--message-format", "json-render-diagnostics"])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| not_run("cargo", &err).hint("Rust comes from https://rustup.rs"))?;
    let messages = || String::from_utf8_lossy(&built.stdout).into_owned();
    Ok(built.status.success().then(messages))
}

/// The programs among the `messages` that `cargo` wrote as it built them:
/// those of tests, or the others.
fn programs_of(messages: &str, tests: bool) -> Vec<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact" && message["profile"]["test"] == tests
        })
        .filter_map(|message| message["executable"].as_str().map(PathBuf::from))
        .collect()
}

/// Cargo's home: `$CARGO_HOME`, or `.cargo` in the home folder.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".cargo")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::About;

    /// A folder with a package in `kit` and an app in `app`, gone when the
    /// test ends.
    struct Scratch {
        folder: PathBuf,
        kit: Kit,
        package: Package,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let name = format!("app-build-cargo-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&folder);
            let app = folder.join("app");
            let about = About {
                sdk: "1.1".into(),
                rust: "nightly-2026-10-15".into(),
                given: Vec::new(),
                changed: Vec::new(),
            };
            let kit = Kit { folder: folder.join("kit"), about };
            let entry =
                |name: &str| format!("[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\n");
            write(&kit.folder.join(kit::LOCK), &(entry("mio") + &entry("serde"))).unwrap();
            write(&app.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
            let package = Package {
                manifest: app.join("Cargo.toml"),
                name: "app".into(),
                program: "app".into(),
                target: app.join("target"),
                workspace: app,
            };
            Scratch { folder, kit, package }
        }

        fn cargo(&self) -> Cargo<'_> {
            let (kit, package) = (&self.kit, &self.package);
            Cargo { kit, toolchain: &self.folder, wrapper: Path::new("dukovo"), package }
        }

        /// Whether the build for Dukovo is asked for with `words`.
        fn build_has(&self, profile: Profile, words: &str) -> bool {
            let settled = Settled { used: Vec::new(), unchanged: Vec::new() };
            let crates = Crates { settled, lock: self.folder.join(kit::LOCK) };
            let cmd = self.cargo().build_command(profile, &crates);
            cmd.get_args().any(|arg| arg.to_string_lossy().contains(words))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn a_new_lock_holds_the_sdks_versions_but_of_a_crate_the_app_changes_itself() {
        let scratch = Scratch::new("lock");
        let lock = scratch.package.workspace.join(kit::LOCK);
        given::begin_lock(&scratch.kit, &scratch.package.workspace).unwrap();
        let text = read(&lock).unwrap();
        assert!(text.contains("\"mio\"") && text.contains("\"serde\""), "{text}");
        write(&scratch.package.manifest, "[patch.crates-io]\nmio = { path = \"mio\" }\n").unwrap();
        given::begin_lock(&scratch.kit, &scratch.package.workspace).unwrap();
        let text = read(&lock).unwrap();
        assert!(!text.contains("\"mio\"") && text.contains("\"serde\""), "{text}");
    }

    #[test]
    fn what_was_built_with_another_package_of_the_sdk_is_not_used() {
        let scratch = Scratch::new("another");
        let cargo = scratch.cargo();
        let built = cargo.cargo_folder().join("release/app");
        write(&built, "a program").unwrap();
        cargo.forget_another_kits().unwrap();
        assert!(built.exists(), "a package put there by hand says nothing of itself");
        let package = |hash: &str| write(&scratch.kit.folder.join(kit::WHOLE), hash).unwrap();
        package(&"a".repeat(64));
        cargo.forget_another_kits().unwrap();
        assert!(!built.exists());
        write(&built, "a program").unwrap();
        cargo.forget_another_kits().unwrap();
        assert!(built.exists());
        package(&"b".repeat(64));
        cargo.forget_another_kits().unwrap();
        assert!(!built.exists());
    }

    #[test]
    fn a_variable_for_the_persons_own_computer_does_not_reach_what_is_packed() {
        for name in ["CFLAGS", "CXXFLAGS", "CARGO_INCREMENTAL", "CARGO_PROFILE_RELEASE_DEBUG"] {
            assert!(is_of_the_host(name, Profile::Release), "{name}");
        }
        for name in ["CFLAGS_x86_64_unknown_radix", "CARGO_HOME", "PATH"] {
            assert!(!is_of_the_host(name, Profile::Release), "{name}");
        }
        assert!(is_of_the_host("CFLAGS", Profile::Run));
        assert!(!is_of_the_host("CARGO_INCREMENTAL", Profile::Run));
    }

    #[test]
    fn a_reproducible_build_is_a_release_without_the_step_that_is_another_on_macos() {
        let scratch = Scratch::new("reproducible");
        let has = |profile, words: &str| scratch.build_has(profile, words);
        assert!(!has(Profile::Release, "no-vectorize-slp"));
        assert!(has(Profile::Reproducible, "\"-Cno-vectorize-slp\""));
        assert!(has(Profile::Reproducible, "profile.dukovo-reproducible.inherits=\"release\""));
        assert!(is_of_the_host("CFLAGS", Profile::Reproducible));
        assert!(is_of_the_host("CARGO_PROFILE_RELEASE_DEBUG", Profile::Reproducible));
    }

    #[test]
    fn what_is_for_others_has_its_lines_and_is_the_same_code_everywhere() {
        let scratch = Scratch::new("for-others");
        for profile in [Profile::Release, Profile::Reproducible] {
            assert!(profile.is_for_others(), "{profile:?}");
            assert!(SAME_EVERYWHERE.iter().all(|flag| scratch.build_has(profile, flag)));
            assert!(profile.settings().contains(&"debug=\"line-tables-only\""), "{profile:?}");
        }
        for profile in [Profile::Run, Profile::Watch, Profile::Trace] {
            assert!(!profile.is_for_others(), "{profile:?}");
            assert!(!SAME_EVERYWHERE.iter().any(|flag| scratch.build_has(profile, flag)));
        }
    }

    #[test]
    fn dukui_marks_what_an_app_does_in_every_build_but_one_for_others() {
        let scratch = Scratch::new("marks");
        let settled = Settled { used: Vec::new(), unchanged: Vec::new() };
        let crates = Crates { settled, lock: scratch.folder.join(kit::LOCK) };
        let features = |profile, needs: &str| -> Option<String> {
            write(&scratch.package.manifest, &format!("[dependencies]\n{needs}\n")).unwrap();
            let cmd = scratch.cargo().build_command(profile, &crates);
            let args: Vec<_> =
                cmd.get_args().map(|arg| arg.to_str().unwrap().to_string()).collect();
            let at = args.iter().position(|arg| arg == "--features")?;
            args.get(at + 1).cloned()
        };
        let dukui = "dukui = \"0.9\"";
        for profile in [Profile::Run, Profile::Trace] {
            assert_eq!(features(profile, dukui).as_deref(), Some("dukui/marks"));
        }
        assert_eq!(features(Profile::Release, dukui), None);
        let renamed = "ui = { package = \"dukui\", version = \"0.9\" }";
        assert_eq!(features(Profile::Run, renamed).as_deref(), Some("ui/marks"));
        for other in [
            "serde = \"1\"",
            "dukui = { package = \"mine\", version = \"1\" }",
            "dukui = { version = \"0.9\", optional = true }",
        ] {
            assert_eq!(features(Profile::Run, other), None, "{other}");
        }
    }

    #[test]
    fn a_build_that_failed_names_the_crates_without_dukovos_change() {
        let settled = |unchanged: &[&str]| Settled {
            used: Vec::new(),
            unchanged: unchanged.iter().map(ToString::to_string).collect(),
        };
        assert_eq!(not_built("it".into(), &settled(&[])).hint, None);
        let one = not_built("it".into(), &settled(&["rustix 0.38.44 (Dukovo's: 1.1.5)"]));
        assert!(one.hint.unwrap().contains("\n  rustix 0.38.44 (Dukovo's: 1.1.5)\n"));
    }

    #[test]
    fn a_crate_beside_the_project_is_written_by_its_name() {
        let maps = Maps::new([("/home/ana/counter".to_string(), APP.to_string())]);
        let within = with_crate(maps.clone(), "/home/ana/counter/parts/words", "words");
        assert_eq!(within, maps);
        let beside = with_crate(maps, "/home/ana/counter-words", "words");
        assert_eq!(
            beside.normalize("/home/ana/counter-words/src/lib.rs"),
            "/crates/words/src/lib.rs"
        );
        assert_eq!(beside.normalize("/home/ana/counter/src/main.rs"), "/app/src/main.rs");
    }

    #[test]
    fn only_the_warnings_of_the_sdks_own_crates_are_left_out() {
        let maps = Maps::new([
            ("/h/sdk/1.1/rust".to_string(), SDK.to_string()),
            ("/h/app".to_string(), APP.to_string()),
        ]);
        assert!(is_of_the_sdk("/h/sdk/1.1/rust/crates/ring-0.17.14", &maps));
        assert!(!is_of_the_sdk("/h/sdk/1.1/rusty", &maps));
        assert!(!is_of_the_sdk("/h/app", &maps) && !is_of_the_sdk("", &maps));
    }

    #[test]
    fn a_first_test_begins_with_the_lock_of_the_sdk_and_a_later_one_keeps_the_apps() {
        let folder = std::env::temp_dir().join(format!("app-build-host-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("kit")).unwrap();
        std::fs::write(folder.join("kit").join(kit::LOCK), "version = 4\n").unwrap();
        std::fs::write(folder.join("Cargo.toml"), "[package]\nname = \"notes\"\n").unwrap();
        let about = kit::About {
            sdk: "0.0-of-a-test".into(),
            rust: "nightly".into(),
            given: Vec::new(),
            changed: Vec::new(),
        };
        let kit = Kit { folder: folder.join("kit"), about };
        let package = Package {
            manifest: folder.join("Cargo.toml"),
            name: "notes".into(),
            program: "notes".into(),
            workspace: folder.clone(),
            target: folder.join("target"),
        };
        let cargo = Cargo {
            kit: &kit,
            toolchain: &folder,
            wrapper: Path::new("dukovo"),
            package: &package,
        };
        let lock = || std::fs::read_to_string(folder.join(kit::LOCK)).unwrap();
        let _ = cargo.host("test");
        let first = lock();
        std::fs::write(folder.join(kit::LOCK), "# the app's\n").unwrap();
        let _ = cargo.host("test");
        let later = lock();
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!((first.as_str(), later.as_str()), ("version = 4\n", "# the app's\n"));
    }

    #[test]
    fn a_person_whose_cargo_is_quiet_has_each_test_named_too() {
        let scratch = Scratch::new("quiet");
        let app = &scratch.package.workspace;
        write(&app.join("src/lib.rs"), "#[test]\nfn it_adds() {}\n").unwrap();
        for setting in ["quiet = true", "verbose = true"] {
            write(&app.join(".cargo/config.toml"), &format!("[term]\n{setting}\n")).unwrap();
            let host = scratch.cargo().host("test");
            // Without the SDK's toolchain, which there is none of here.
            let mut cargo = Command::new("cargo");
            cargo.args(host.get_args()).arg("--offline").current_dir(app);
            let ran = cargo.env("CARGO_TARGET_DIR", &scratch.package.target).output().unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            let errors = String::from_utf8_lossy(&ran.stderr);
            assert!(said.contains("\ntest it_adds ... ok\n"), "{setting}: {said}{errors}");
        }
    }

    #[test]
    fn the_lock_of_the_builds_stays_until_what_it_came_from_changes() {
        let scratch = Scratch::new("builds-lock");
        let lock = scratch.package.workspace.join(kit::LOCK);
        write(&lock, "one").unwrap();
        let of_builds = || read(&scratch.cargo().lock_of_builds(&lock).unwrap()).unwrap();
        let ours = scratch.cargo().folder().join(kit::LOCK);
        make_folder(&scratch.cargo().folder()).unwrap();
        assert_eq!(of_builds(), "one");
        write(&ours, "one, with the changed crates").unwrap();
        assert_eq!(of_builds(), "one", "a package put there by hand may have changed");
        let whole = scratch.kit.folder.join(kit::WHOLE);
        write(&whole, "first").unwrap();
        assert_eq!(of_builds(), "one");
        write(&ours, "one, with the changed crates").unwrap();
        assert_eq!(of_builds(), "one, with the changed crates");
        write(&whole, "second").unwrap();
        assert_eq!(of_builds(), "one");
        write(&ours, "one, with the changed crates").unwrap();
        write(&lock, "two").unwrap();
        assert_eq!(of_builds(), "two");
        std::fs::remove_file(&ours).unwrap();
        assert_eq!(of_builds(), "two", "it was taken away");
    }

    #[test]
    fn the_programs_of_tests_are_told_from_the_others_that_cargo_built() {
        let artifact = |test: bool, executable: &str| {
            format!(
                "{{\"reason\":\"compiler-artifact\",\"profile\":{{\"test\":{test}}},\
                 \"executable\":{executable}}}"
            )
        };
        let messages = [
            artifact(false, "\"/t/notes\""),
            artifact(true, "null"),
            artifact(true, "\"/t/deps/notes-1f\""),
            "{\"reason\":\"build-finished\",\"success\":true}".to_string(),
            "not JSON".to_string(),
        ];
        let messages = messages.join("\n");
        assert_eq!(programs_of(&messages, true), [PathBuf::from("/t/deps/notes-1f")]);
        assert_eq!(programs_of(&messages, false), [PathBuf::from("/t/notes")]);
    }
}
