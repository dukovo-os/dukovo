// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob release status [--json]`, `ob release start VERSION` and `ob
//! release rerun VERSION`: where the release of the version main builds
//! is, and the two steps that run its checks (ADR 0783). Dukovo Ops'
//! release card reads `status --json` every minute and shows the one
//! button its `next` names; without `--json` it prints the same for a
//! terminal, with the command that button runs.
//!
//! The status reads the checkout, GitHub's runs of the three gates on its
//! commit ([`crate::release_gates`]), this PC's build in
//! `out/release-build`, what is signed and made in `out/`, what
//! updates.dukovo.org serves on beta, and the release's tag and page on
//! GitHub. It never builds, signs or pushes. The one thing it writes is
//! CI's lists of the commit, downloaded once its reproducible run passed
//! into `out/release-sign/ci-COMMIT/`, where `ob release sign` reads them
//! too.
//!
//! When the status says something unexpected, each part is read where it
//! comes from: a gate on GitHub's Actions page for the commit, the build
//! in `out/release-build`, the server with `./ob release check`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::catalog_pr::gh_ready;
use crate::identity::hex;
use crate::process::{self, step};
use crate::release::{self, BUILD_FILES, REPO, TOOLCHAIN_FILE, URL};
use crate::release_gates::{self, Gate, State};
use crate::release_publish::{self, asset_names};
use crate::release_sign::{self, CI_BUILDS, is_digest};
use crate::updates::count;
use crate::{Ctx, Error, Result, VERSION, bail, release_images, release_notes};

/// The channel a release goes on (ADR 0456), whose version the status
/// reads from the server.
const CHANNEL: &str = "beta";

/// How many of a failed gate's jobs, and of the files two builds differ
/// in, `status --json` names.
const NAMED: usize = 10;

/// How long `start` waits for GitHub to show a run of each gate.
const START_WAIT: Duration = Duration::from_secs(120);

/// What moves the release on: the button Dukovo Ops shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Start,
    /// The checks run; nothing is to be done but wait.
    Wait,
    Rerun,
    Build,
    Review,
    FinishDeploy,
    FinishImages,
    Publish,
    Notes,
    /// A person must do something first, which `why` says.
    Blocked,
    /// The release is out.
    None,
}

impl Next {
    fn word(self) -> &'static str {
        match self {
            Next::Start => "start",
            Next::Wait => "wait",
            Next::Rerun => "rerun",
            Next::Build => "build",
            Next::Review => "review",
            Next::FinishDeploy => "finish-deploy",
            Next::FinishImages => "finish-images",
            Next::Publish => "publish",
            Next::Notes => "notes",
            Next::Blocked => "blocked",
            Next::None => "none",
        }
    }

    /// The command Dukovo Ops' button runs, for a terminal.
    fn command(self, version: &str) -> Option<String> {
        Some(match self {
            Next::Start => format!("./ob release start {version}"),
            Next::Rerun => format!("./ob release rerun {version}"),
            Next::Build => "./ob release build".into(),
            Next::Review => format!("./ob release sign {version}"),
            Next::FinishDeploy => format!("./ob release deploy out/release-sign/{version}"),
            Next::FinishImages => format!("./ob release images {version}"),
            Next::Publish => format!("./ob release publish {version}"),
            Next::Notes => format!("./ob release publish {version} --notes-from main"),
            Next::Wait | Next::Blocked | Next::None => return None,
        })
    }
}

/// The branch a release is made from in a checkout that is on `branch`: a
/// release branch (ADR 0534) if that is one, and else main.
fn source(branch: &str) -> &str {
    if branch.starts_with("release/") { branch } else { "main" }
}

/// What the status reads, from which [`next`] says where the release is.
#[derive(Debug, Default)]
struct Status {
    /// The version the release's branch ([`source`]) builds.
    version: String,
    /// The version the checkout builds, which is its branch's once the
    /// release is started.
    checkout_version: String,
    commit: String,
    branch: String,
    clean: bool,
    behind: u64,
    notes_path: String,
    notes_present: bool,
    notes_problem: Option<String>,
    toolchain_here: Vec<String>,
    toolchain_ci: Option<Vec<String>>,
    toolchain_problem: Option<String>,
    gates: Vec<Gate>,
    /// Why CI's lists of a reproducible run that passed were not
    /// downloaded.
    ci_problem: Option<String>,
    build: Build,
    signed: Signed,
    /// The version the server serves on [`CHANNEL`].
    served: Option<String>,
    images: Images,
    tag_pushed: bool,
    github: Option<Page>,
}

/// This PC's build, in `out/release-build`.
#[derive(Debug, Default)]
struct Build {
    present: bool,
    commit: Option<String>,
    list_sha256: Option<String>,
    /// Whether it is CI's, once CI's lists are here.
    same_as_ci: Option<bool>,
    differs: Option<Differs>,
}

/// How this PC's build differs from CI's.
#[derive(Debug, Default, PartialEq, Eq)]
struct Differs {
    /// The first line of the two `toolchain.txt` that differs, this PC's
    /// and CI's.
    toolchain_line: Option<(String, String)>,
    /// Every path whose line in the two `files.txt` differs, sorted.
    files: Vec<String>,
}

/// The release as `ob release sign` left it in `out/release-sign/VERSION`.
#[derive(Debug, Default)]
struct Signed {
    present: bool,
    dir: String,
    list_sha256: Option<String>,
    /// Whether the Rekor log's answer for its signature is kept.
    recorded: bool,
}

/// The install images as `ob release images` left them.
#[derive(Debug, Default)]
struct Images {
    dir: String,
    /// The files the GitHub release gets that are there, in upload order:
    /// name, size and SHA-256.
    files: Vec<(String, u64, String)>,
    /// Whether all four are.
    present: bool,
    recorded: bool,
}

/// The release's GitHub page.
#[derive(Debug, Default)]
struct Page {
    url: Option<String>,
    prerelease: Option<bool>,
    /// Each file it has, and whether GitHub's SHA-256 of it is that of
    /// the file here, when there is one here.
    assets: Vec<(String, Option<bool>)>,
    /// Whether its notes are main's notes file, as published.
    notes_match: Option<bool>,
}

/// `ob release status [--json]`.
pub fn status(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let json = match args {
        [] => false,
        ["--json"] => true,
        _ => bail!("usage: ./ob release status [--json]"),
    };
    let status = read(ctx)?;
    let (stage, next, why) = next(&status);
    if json {
        println!("{}", to_json(&status, stage, next, &why));
        return Ok(());
    }
    let short = &status.commit[..status.commit.len().min(12)];
    println!("Dukovo {}; the checkout is at commit {short} on {}", status.version, status.branch);
    for gate in &status.gates {
        let at = gate.url.as_deref().map_or_default(|url| format!(", {url}"));
        println!("{}: {}{at}", gate.workflow.title, gate.state.word());
        for (name, url) in &gate.failed_jobs {
            println!("  failed: {name}, {url}");
        }
    }
    println!("Beta serves {}.", status.served.as_deref().unwrap_or("nothing"));
    println!("Stage {stage} of 5. {why}");
    if let Some(command) = next.command(&status.version) {
        println!("Next: {command}");
    }
    Ok(())
}

/// Reads everything the status says.
fn read(ctx: &Ctx) -> Result<Status> {
    gh_ready(ctx, "the release's checks are read from GitHub")?;
    let branch = git(ctx, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let from = source(&branch);
    git(ctx, &["fetch", "--quiet", "origin", from])?;
    let Some(version) = cargo_version(&git(ctx, &["show", &format!("origin/{from}:Cargo.toml")])?)
    else {
        bail!("{from}'s Cargo.toml names no [workspace.package] version");
    };
    let commit = git(ctx, &["rev-parse", "HEAD"])?;
    let behind = git(ctx, &["rev-list", "--count", &format!("HEAD..origin/{from}")])?;
    let mut status = Status {
        checkout_version: VERSION.to_string(),
        behind: behind
            .parse()
            .map_err(|_| Error::new(format!("git counted `{behind}` commits")))?,
        clean: git(ctx, &["status", "--porcelain"])?.is_empty(),
        notes_path: format!("{}/{version}.md", release_notes::DIR),
        ..Status::default()
    };
    // Before the release is started, the notes are read as its branch has
    // them, which the start pulls.
    let notes = if status.checkout_version == version {
        std::fs::read_to_string(ctx.root.join(&status.notes_path)).ok()
    } else {
        git(ctx, &["show", &format!("origin/{from}:{}", status.notes_path)]).ok()
    };
    status.notes_present = notes.is_some();
    status.notes_problem = notes.as_deref().and_then(release_notes::problem);
    match release::build_toolchain(ctx, &ctx.out.join("release-build")) {
        Ok(lines) => status.toolchain_here = lines,
        Err(err) => status.toolchain_problem = Some(sentence(&err)),
    }
    status.gates = release_gates::read(ctx, &commit)?;
    let reproducible = status
        .gates
        .iter()
        .find(|gate| gate.workflow.name == "reproducible" && gate.state == State::Passed)
        .and_then(|gate| gate.run);
    let ci = match reproducible.map(|run| ci_lists(ctx, &commit, run)) {
        Some(Ok(ci)) => Some(ci),
        Some(Err(err)) => {
            status.ci_problem = Some(sentence(&err));
            None
        }
        None => None,
    };
    status.toolchain_ci = ci.as_ref().and_then(|[first, _]| {
        let text = std::fs::read_to_string(first.join(TOOLCHAIN_FILE)).ok()?;
        Some(text.lines().map(str::to_string).collect())
    });
    status.build = build_of(&ctx.out.join("release-build"), ci.as_ref());
    let signed_dir = ctx.out.join("release-sign").join(&version);
    let list = release_publish::signed_list(ctx, &version);
    status.signed = Signed {
        present: list.is_some(),
        dir: ctx.display(&signed_dir),
        list_sha256: list
            .and_then(|list| std::fs::read(list).ok())
            .map(|bytes| hex(&Sha256::digest(bytes))),
        recorded: release_sign::entry_paths(ctx, &version).1.is_file(),
    };
    status.served = served(ctx)?;
    let images_dir = ctx.out.join("release-images").join(&version);
    let (files, present) = images_of(&images_dir, &version);
    status.images = Images {
        dir: ctx.display(&images_dir),
        files,
        present,
        recorded: release_images::entry_paths(ctx, &version).1.is_file(),
    };
    let tag = release_publish::tag(&version);
    status.tag_pushed =
        !git(ctx, &["ls-remote", "origin", &format!("refs/tags/{tag}")])?.is_empty();
    status.github = release_publish::release(ctx, &version)?
        .map(|page| page_of(ctx, &page, &version, &images_dir, &status.images));
    status.commit = commit;
    status.branch = branch;
    status.version = version;
    Ok(status)
}

/// The version a `Cargo.toml` gives its workspace's packages.
fn cargo_version(text: &str) -> Option<String> {
    let file: toml::Value = toml::from_str(text).ok()?;
    Some(file.get("workspace")?.get("package")?.get("version")?.as_str()?.to_string())
}

/// An error as one sentence for the card: its message, then its hint.
fn sentence(err: &Error) -> String {
    match &err.hint {
        Some(hint) => format!("{}; {hint}", err.message),
        None => err.message.clone(),
    }
}

/// The folders CI's lists of `commit` are in, from the reproducible
/// workflow's `run` that passed: downloaded the first time.
fn ci_lists(ctx: &Ctx, commit: &str, run: u64) -> Result<[PathBuf; 2]> {
    let dir = release_sign::ci_dir(ctx, commit);
    let folders = CI_BUILDS.map(|name| dir.join(name));
    if folders.iter().all(|folder| folder.join(BUILD_FILES[2]).is_file()) {
        return Ok(folders);
    }
    release_sign::ci_builds(ctx, commit, run)
}

/// This PC's build in `built`, compared with CI's in `ci` when they are
/// here.
fn build_of(built: &Path, ci: Option<&[PathBuf; 2]>) -> Build {
    let [_, list, sum] = BUILD_FILES.map(|name| built.join(name));
    let Ok(sum) = std::fs::read_to_string(sum) else {
        return Build::default();
    };
    let commit = std::fs::read(list)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|listed| listed["commit"].as_str().map(str::to_string));
    let (same_as_ci, differs) = match ci {
        None => (None, None),
        Some(ci) if release_sign::same_builds(built, ci).is_ok() => (Some(true), None),
        Some([first, _]) => (Some(false), Some(differs(built, first))),
    };
    Build {
        present: true,
        commit,
        list_sha256: sum
            .split_whitespace()
            .next()
            .filter(|digest| is_digest(digest))
            .map(str::to_string),
        same_as_ci,
        differs,
    }
}

/// How the build in `built` differs from CI's in `ci`.
fn differs(built: &Path, ci: &Path) -> Differs {
    let read = |dir: &Path, name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let toolchain_line = match (read(built, TOOLCHAIN_FILE), read(ci, TOOLCHAIN_FILE)) {
        (Some(here), Some(theirs)) => release::toolchain_differs(&here, &theirs),
        _ => None,
    };
    let files = BUILD_FILES[0];
    Differs {
        toolchain_line,
        files: differing_paths(
            &read(built, files).unwrap_or_default(),
            &read(ci, files).unwrap_or_default(),
        ),
    }
}

/// The paths whose lines differ between two `files.txt`
/// ([`release::file_list`]), or that one of them lacks, sorted.
fn differing_paths(ours: &str, theirs: &str) -> Vec<String> {
    let by_path = |text: &'_ str| -> BTreeMap<String, String> {
        text.lines()
            .filter_map(|line| Some((line.split('\t').nth(5)?.to_string(), line.to_string())))
            .collect()
    };
    let (ours, theirs) = (by_path(ours), by_path(theirs));
    let mut paths: Vec<String> = ours
        .iter()
        .filter(|(path, line)| theirs.get(*path) != Some(line))
        .map(|(path, _)| path.clone())
        .collect();
    paths.extend(theirs.keys().filter(|path| !ours.contains_key(*path)).cloned());
    paths.sort();
    paths
}

/// The version the server serves on [`CHANNEL`], read as a computer online
/// reads it, from the production root, as `ob release check` does.
pub(crate) fn served(ctx: &Ctx) -> Result<Option<String>> {
    release::production_root(ctx)?;
    let mut cmd = Command::new(release::tool(ctx)?);
    cmd.arg("served")
        .arg("--json")
        .arg("--root")
        .arg(ctx.root.join(REPO).join("metadata/1.root.json"))
        .arg(URL);
    let output = process::output(ctx, &mut cmd)?;
    let answer: Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| Error::new(format!("system-release served said what is not JSON: {err}")))?;
    Ok(channel_version(&answer))
}

/// The version `served --json`'s `answer` names for [`CHANNEL`]; a server
/// that serves nothing yet names none.
fn channel_version(answer: &Value) -> Option<String> {
    let channels = answer["channels"].as_array()?;
    let channel = channels.iter().find(|channel| channel["channel"] == CHANNEL)?;
    channel["version"].as_str().map(str::to_string)
}

/// The files of `images` the GitHub release of `version` gets, in upload
/// order, with their size and SHA-256, and whether all four are there.
/// The images' SHA-256 are the signed `SHA256SUMS`'s, which `ob release
/// publish` checks them against before it uploads them.
fn images_of(images: &Path, version: &str) -> (Vec<(String, u64, String)>, bool) {
    let Some(serial) = release_publish::images_serial(images) else {
        return (Vec::new(), false);
    };
    let names = asset_names(version, serial);
    let sums = std::fs::read_to_string(images.join("SHA256SUMS")).unwrap_or_default();
    let mut files = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let path = images.join(name);
        let Ok(metadata) = std::fs::metadata(&path) else { continue };
        let sha256 = if index < 2 {
            sums.lines().find_map(|line| {
                let (sum, listed) = line.split_once("  ")?;
                (listed == name).then(|| sum.to_string())
            })
        } else {
            std::fs::read(&path).ok().map(|bytes| hex(&Sha256::digest(bytes)))
        };
        if let Some(sha256) = sha256 {
            files.push((name.clone(), metadata.len(), sha256));
        }
    }
    let present = files.len() == names.len();
    (files, present)
}

/// The release `page` GitHub gave for `version`, beside the images here.
fn page_of(ctx: &Ctx, page: &Value, version: &str, images_dir: &Path, images: &Images) -> Page {
    let mut serial = release_publish::images_serial(images_dir);
    let mut assets = Vec::new();
    for asset in page["assets"].as_array().map_or_default(Vec::as_slice) {
        let Some(name) = asset["name"].as_str() else { continue };
        let here = images.files.iter().find(|(file, _, _)| file == name);
        let matches = here.map(|(_, _, sha256)| {
            asset["digest"].as_str() == Some(format!("sha256:{sha256}").as_str())
        });
        assets.push((name.to_string(), matches));
        serial = serial.or_else(|| {
            name.strip_prefix("SHA256SUMS.yubikey-")?.strip_suffix(".sig")?.parse().ok()
        });
    }
    let notes_match = serial.and_then(|serial| {
        let notes = release_publish::notes_at(ctx, "origin/main", version, serial)
            .or_else(|_| {
                release_publish::notes_at(ctx, &release_publish::tag(version), version, serial)
            })
            .ok()?;
        Some(release_publish::same_notes(page["body"].as_str().unwrap_or_default(), &notes))
    });
    Page {
        url: page["html_url"].as_str().map(str::to_string),
        prerelease: page["prerelease"].as_bool(),
        assets,
        notes_match,
    }
}

/// Where the release is: its stage, 1 Ready to start, 2 Checks, 3 Review,
/// 4 Signing, 5 Released; what moves it on; and one sentence for the card.
fn next(status: &Status) -> (u8, Next, String) {
    let version = &status.version;
    let served = status.served.as_deref() == Some(version.as_str());
    if status.signed.present || served || status.github.is_some() {
        return finishing(status);
    }
    let short = &status.commit[..status.commit.len().min(12)];
    if !status.clean {
        return (1, Next::Blocked, "The checkout has changes: a release is made from its commit alone, so commit or remove them first.".into());
    }
    let from = source(&status.branch);
    if status.branch != from {
        return (
            1,
            Next::Blocked,
            format!(
                "The checkout is on {}, not main: switch it to main, which the release is made \
                 from, or to the release's own branch.",
                status.branch
            ),
        );
    }
    let from = if from == "main" { "Main" } else { from };
    if !status.notes_present {
        return (
            1,
            Next::Blocked,
            format!(
                "{} is not there: a release's notes are written in the pull request that bumps its version.",
                status.notes_path
            ),
        );
    }
    if let Some(problem) = &status.notes_problem {
        return (
            1,
            Next::Blocked,
            format!("The notes in {} are not ready: {problem}.", status.notes_path),
        );
    }
    if let Some(problem) = &status.toolchain_problem {
        return (1, Next::Blocked, format!("This PC cannot build the release: {problem}."));
    }
    if status.checkout_version != *version {
        return (
            1,
            Next::Start,
            format!(
                "{from} builds Dukovo {version}, and the checkout is at an older commit: starting pulls it and runs its checks."
            ),
        );
    }
    let titles = |state: &dyn Fn(State) -> bool| -> Vec<&str> {
        status
            .gates
            .iter()
            .filter(|gate| state(gate.state))
            .map(|gate| gate.workflow.title)
            .collect()
    };
    let missing = titles(&|state| state == State::Missing);
    if missing.len() == status.gates.len() {
        return (
            1,
            Next::Start,
            format!("{from} builds Dukovo {version}: starting runs its checks on commit {short}."),
        );
    }
    if !missing.is_empty() {
        let verb = if missing.len() == 1 { "has" } else { "have" };
        return (
            1,
            Next::Start,
            format!("{} {verb} not run on commit {short}: starting runs them.", and(&missing)),
        );
    }
    let failed: Vec<String> = status
        .gates
        .iter()
        .filter(|gate| gate.state == State::Failed)
        .map(|gate| format!("{} failed: {}", gate.workflow.title, failed_jobs(gate)))
        .collect();
    if !failed.is_empty() {
        return (2, Next::Rerun, format!("{}.", failed.join("; ")));
    }
    if let Some(problem) = &status.ci_problem {
        return (
            2,
            Next::Blocked,
            format!("CI's builds of commit {short} cannot be downloaded: {problem}."),
        );
    }
    let build = &status.build;
    // CI's lists are here once the reproducible build passed: this PC's
    // build is compared with them while the other checks still run.
    if build.same_as_ci.is_some() || status.toolchain_ci.is_some() || reproducible_passed(status) {
        if !build.present || build.commit.as_deref() != Some(status.commit.as_str()) {
            return (2, Next::Build, "The reproducible build passed: build the release on this PC to compare it with CI's.".into());
        }
        if let Some(differs) = &build.differs {
            return (2, Next::Build, differs_why(differs));
        }
    }
    let running = titles(&|state| matches!(state, State::Queued | State::Running));
    if !running.is_empty() {
        let verb = if running.len() == 1 { "runs" } else { "run" };
        return (2, Next::Wait, format!("{} {verb} on GitHub.", and(&running)));
    }
    (
        3,
        Next::Review,
        "The three checks passed and this PC's build is CI's: review the release and sign it."
            .into(),
    )
}

/// Where a release that is signed here, served or on GitHub is.
fn finishing(status: &Status) -> (u8, Next, String) {
    let version = &status.version;
    if status.served.as_deref() != Some(version.as_str()) {
        if status.signed.present {
            return (
                4,
                Next::FinishDeploy,
                format!(
                    "Dukovo {version} is signed: deploy it, make its install images and publish it."
                ),
            );
        }
        return (
            4,
            Next::Blocked,
            format!(
                "GitHub has a release of Dukovo {version} that beta does not serve and this PC did not sign."
            ),
        );
    }
    if !status.images.present && status.github.is_none() {
        if status.signed.present {
            return (
                4,
                Next::FinishImages,
                format!("Beta serves Dukovo {version}: make its install images and publish it."),
            );
        }
        return (
            4,
            Next::Blocked,
            format!(
                "Beta serves Dukovo {version}, which another PC signed: its images are made there."
            ),
        );
    }
    let lacking = status.images.present
        && status.github.as_ref().is_none_or(|page| {
            !status.images.files.iter().all(|(name, _, _)| {
                page.assets.iter().any(|asset| asset == &(name.clone(), Some(true)))
            })
        });
    let unrecorded = (status.signed.present && !status.signed.recorded)
        || (status.images.present && !status.images.recorded);
    match &status.github {
        None => (
            4,
            Next::Publish,
            format!("Dukovo {version}'s install images are made: publish it on GitHub."),
        ),
        Some(_) if lacking => (
            4,
            Next::Publish,
            format!("Dukovo {version}'s GitHub release lacks some of its files: publish it again."),
        ),
        Some(_) if unrecorded => (
            4,
            Next::Publish,
            format!(
                "Dukovo {version}'s signatures are not in the Rekor log yet: publishing records them."
            ),
        ),
        Some(page) if page.notes_match == Some(false) => (
            5,
            Next::Notes,
            format!(
                "The notes of Dukovo {version} on main are not the ones on its GitHub release: update them."
            ),
        ),
        Some(_) => (
            5,
            Next::None,
            format!("Dukovo {version} is released: {}", release_publish::release_url(version)),
        ),
    }
}

fn reproducible_passed(status: &Status) -> bool {
    status
        .gates
        .iter()
        .any(|gate| gate.workflow.name == "reproducible" && gate.state == State::Passed)
}

/// A failed gate's jobs, for the card: how many, and the first three by
/// name.
fn failed_jobs(gate: &Gate) -> String {
    let names: Vec<&str> = gate.failed_jobs.iter().map(|(name, _)| name.as_str()).collect();
    match names.len() {
        0 => "its run did not finish".into(),
        n if n <= 3 => format!("{} ({})", count(n, "job"), and(&names)),
        n => format!("{} ({}, {} and {} more)", count(n, "job"), names[0], names[1], n - 2),
    }
}

/// Why this PC's build is not CI's, for the card.
fn differs_why(differs: &Differs) -> String {
    match (&differs.toolchain_line, differs.files.first()) {
        (Some((here, ci)), _) => format!(
            "This PC builds with `{here}` and CI with `{ci}`: install what CI builds with, then build again."
        ),
        (None, Some(first)) => format!(
            "This PC's build differs from CI's in {}, the first {first}: build again to see whether it differs the same way.",
            count(differs.files.len(), "file")
        ),
        (None, None) => {
            "This PC's release list is not CI's, though their trees are the same: build again."
                .into()
        }
    }
}

/// `items` as a person lists them: `a`, `a and b`, `a, b and c`.
fn and(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The status as `--json` prints it (format 1).
fn to_json(status: &Status, stage: u8, next: Next, why: &str) -> Value {
    let gates: Vec<Value> = status
        .gates
        .iter()
        .map(|gate| {
            let failed: Vec<Value> = gate
                .failed_jobs
                .iter()
                .take(NAMED)
                .map(|(name, url)| json!({ "name": name, "url": url }))
                .collect();
            json!({
                "name": gate.workflow.name,
                "title": gate.workflow.title,
                "state": gate.state.word(),
                "url": gate.url,
                "started": gate.started,
                "finished": gate.finished,
                "failed_jobs": failed,
            })
        })
        .collect();
    let build = &status.build;
    let differs = build.differs.as_ref().map(|differs| {
        json!({
            "toolchain_line": differs.toolchain_line.as_ref().map(|(here, ci)| json!({ "here": here, "ci": ci })),
            "files": differs.files.len(),
            "first": differs.files.iter().take(NAMED).collect::<Vec<_>>(),
        })
    });
    let version = &status.version;
    let page = status.github.as_ref();
    json!({
        "format": 1,
        "version": version,
        "commit": status.commit,
        "branch": status.branch,
        "clean": status.clean,
        "behind": status.behind,
        "notes": {
            "path": status.notes_path,
            "present": status.notes_present,
            "problem": status.notes_problem,
        },
        "toolchain": {
            "here": status.toolchain_here,
            "ci": status.toolchain_ci,
            "problem": status.toolchain_problem,
        },
        "gates": gates,
        "build": {
            "present": build.present,
            "commit": build.commit,
            "list_sha256": build.list_sha256,
            "same_as_ci": build.same_as_ci,
            "differs": differs,
        },
        "signed": {
            "present": status.signed.present,
            "dir": status.signed.dir,
            "list_sha256": status.signed.list_sha256,
            "recorded": status.signed.recorded,
        },
        "served": { "channel": CHANNEL, "version": status.served },
        "images": {
            "present": status.images.present,
            "dir": status.images.dir,
            "files": status.images.files.iter().map(|(name, bytes, sha256)| {
                json!({ "name": name, "bytes": bytes, "sha256": sha256 })
            }).collect::<Vec<_>>(),
            "recorded": status.images.recorded,
        },
        "tag": { "name": release_publish::tag(version), "pushed": status.tag_pushed },
        "github": {
            "url": page.and_then(|page| page.url.clone()),
            "present": page.is_some(),
            "prerelease": page.and_then(|page| page.prerelease),
            "assets": page.map_or_default(|page| page.assets.iter().map(|(name, matches)| {
                json!({ "name": name, "matches": matches })
            }).collect::<Vec<_>>()),
            "notes_match": page.and_then(|page| page.notes_match),
        },
        "stage": stage,
        "next": next.word(),
        "why": why,
    })
}

/// `ob release start VERSION`: pulls main, or the release branch the
/// checkout is on, checks that it builds
/// `VERSION` with its notes and that this PC can build it, starts each
/// gate that has not run on its commit, and waits until GitHub shows a
/// run of each. `ob release build` follows it, in Dukovo Ops' Start the
/// release, so that this PC's build is ready when the checks are.
pub fn start(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let [version] = args else { bail!("usage: ./ob release start <version>") };
    if slots::version::Version::parse(version).is_none() {
        bail!("{version} is not a version, such as 1.0.0-alpha.2");
    }
    gh_ready(ctx, "the release's checks are started on GitHub")?;
    release_sign::unchanged(ctx)?;
    let branch = git(ctx, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch != source(&branch) {
        bail!(
            "the checkout is on {branch}: a release starts from main (`git switch main`), or from \
             its own branch, such as release/{version}"
        );
    }
    step(&format!("Pulling {branch}"));
    git(ctx, &["pull", "--ff-only", "--quiet", "origin", &branch])?;
    // This ob was built before the pull: the version is read from the tree.
    let cargo = ctx.root.join("Cargo.toml");
    let text = std::fs::read_to_string(&cargo)
        .map_err(|err| Error::new(format!("reading Cargo.toml: {err}")))?;
    let Some(builds) = cargo_version(&text) else {
        bail!("Cargo.toml names no [workspace.package] version")
    };
    if builds != *version {
        bail!(
            "{branch} builds Dukovo {builds}, not {version}: a release starts once the change that \
             bumps the version is in it"
        );
    }
    release_notes::read_checked(ctx, &release_notes::path(ctx, version))?;
    release::build_toolchain(ctx, &ctx.out.join("release-build"))?;
    let commit = git(ctx, &["rev-parse", "HEAD"])?;
    for gate in release_gates::read(ctx, &commit)? {
        if gate.state == State::Missing {
            step(&format!("Starting {} on {branch}", gate.workflow.title));
            release_gates::start(ctx, gate.workflow, &branch)?;
        }
    }
    let begun = std::time::Instant::now();
    loop {
        let gates = release_gates::read(ctx, &commit)?;
        let missing: Vec<&str> = gates
            .iter()
            .filter(|gate| gate.state == State::Missing)
            .map(|gate| gate.workflow.title)
            .collect();
        if missing.is_empty() {
            break;
        }
        if begun.elapsed() >= START_WAIT {
            return Err(Error::new(format!(
                "GitHub shows no run of {} on commit {commit} {} seconds after it was started",
                and(&missing),
                START_WAIT.as_secs()
            ))
            .hint(format!("{branch} may have moved on since the pull: start again")));
        }
        std::thread::sleep(Duration::from_secs(10));
    }
    println!("Started: the checks of {commit} run on GitHub.");
    Ok(())
}

/// `ob release rerun VERSION`: runs the failed jobs of each gate that
/// failed on the checkout's commit again.
pub fn rerun(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let [version] = args else { bail!("usage: ./ob release rerun <version>") };
    if *version != VERSION {
        bail!(
            "this checkout builds Dukovo {VERSION}, not {version}: the checks run again are its commit's"
        );
    }
    gh_ready(ctx, "the release's checks are run again on GitHub")?;
    let commit = git(ctx, &["rev-parse", "HEAD"])?;
    let gates = release_gates::read(ctx, &commit)?;
    let failed: Vec<(&Gate, u64)> = gates
        .iter()
        .filter(|gate| gate.state == State::Failed)
        .filter_map(|gate| Some((gate, gate.run?)))
        .collect();
    if failed.is_empty() {
        bail!("no check of commit {commit} failed: nothing was run again");
    }
    for (gate, run) in failed {
        step(&format!("Running the failed jobs of {} again", gate.workflow.title));
        release_gates::rerun(ctx, run)?;
        println!(
            "Re-run: {} of {}.",
            count(gate.failed_jobs.len(), "failed job"),
            release_gates::run_url(run)
        );
    }
    Ok(())
}

/// What `git ARGS` prints in the checkout, trimmed.
fn git(ctx: &Ctx, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(&ctx.root).args(args);
    let output = process::output(ctx, &mut cmd)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release_gates::GATES;

    const COMMIT: &str = "40e1a2b3c4d5e6f708192a3b4c5d6e7f80910111";

    fn gate(index: usize, state: State) -> Gate {
        Gate {
            workflow: GATES[index],
            state,
            run: (state != State::Missing).then_some(100 + index as u64),
            url: None,
            started: None,
            finished: None,
            failed_jobs: Vec::new(),
        }
    }

    /// A release of 1.0.0-alpha.2 whose checks passed on its commit, and
    /// whose build here is CI's.
    fn ready() -> Status {
        Status {
            version: "1.0.0-alpha.2".into(),
            checkout_version: "1.0.0-alpha.2".into(),
            commit: COMMIT.into(),
            branch: "main".into(),
            clean: true,
            notes_path: "releases/notes/1.0.0-alpha.2.md".into(),
            notes_present: true,
            gates: (0..3).map(|index| gate(index, State::Passed)).collect(),
            toolchain_ci: Some(vec!["rustc: rustc 1.93.0-nightly".into()]),
            build: Build {
                present: true,
                commit: Some(COMMIT.into()),
                list_sha256: Some("ab".repeat(32)),
                same_as_ci: Some(true),
                differs: None,
            },
            served: Some("1.0.0-alpha.1".into()),
            ..Status::default()
        }
    }

    fn signed(mut status: Status) -> Status {
        status.signed = Signed {
            present: true,
            dir: "out/release-sign/1.0.0-alpha.2".into(),
            list_sha256: Some("ab".repeat(32)),
            recorded: true,
        };
        status
    }

    fn with_images(mut status: Status) -> Status {
        status.served = Some(status.version.clone());
        status.images.present = true;
        status.images.recorded = true;
        status.images.files =
            asset_names(&status.version, 7).map(|name| (name, 1, "cd".repeat(32))).to_vec();
        status
    }

    fn published(status: Status) -> Status {
        let assets =
            status.images.files.iter().map(|(name, _, _)| (name.clone(), Some(true))).collect();
        Status {
            github: Some(Page { assets, notes_match: Some(true), ..Page::default() }),
            ..status
        }
    }

    fn next_of(status: &Status) -> (u8, &'static str) {
        let (stage, next, _) = next(status);
        (stage, next.word())
    }

    #[test]
    fn a_release_moves_from_start_through_its_checks_to_the_review() {
        let mut status = ready();
        status.gates = (0..3).map(|index| gate(index, State::Missing)).collect();
        assert_eq!(next_of(&status), (1, "start"));
        // CI runs on main by itself: the start starts the other two.
        status.gates[0].state = State::Passed;
        let (_, _, why) = next(&status);
        assert_eq!(
            why,
            "Update matrix, full and Reproducible build have not run on commit 40e1a2b3c4d5: starting runs them."
        );
        status.gates[1].state = State::Running;
        status.gates[2].state = State::Queued;
        status.toolchain_ci = None;
        status.build.same_as_ci = None;
        assert_eq!(next(&status).2, "Update matrix, full and Reproducible build run on GitHub.");
        assert_eq!(next_of(&status), (2, "wait"));
        status.gates[2].state = State::Passed;
        status.build.present = false;
        assert_eq!(next_of(&status), (2, "build"));
        assert_eq!(next_of(&ready()), (3, "review"));
    }

    #[test]
    fn a_checkout_behind_mains_version_bump_is_started_and_one_with_changes_is_blocked() {
        let mut status = ready();
        status.checkout_version = "1.0.0-alpha.1".into();
        assert_eq!(next_of(&status), (1, "start"));
        status.clean = false;
        assert_eq!(next_of(&status), (1, "blocked"));
        let mut elsewhere = ready();
        elsewhere.branch = "fix-notes".into();
        assert!(next(&elsewhere).2.contains("on fix-notes, not main"));
    }

    #[test]
    fn a_release_is_made_from_its_own_branch_as_from_main() {
        assert_eq!(source("release/1.0.0-alpha.3"), "release/1.0.0-alpha.3");
        assert_eq!(source("main"), "main");
        assert_eq!(source("released"), "main");
        let mut status = ready();
        status.branch = "release/1.0.0-alpha.2".into();
        assert_eq!(next_of(&status), (3, "review"));
        status.checkout_version = "1.0.0-alpha.1".into();
        let (_, next, why) = next(&status);
        assert_eq!(next, Next::Start);
        assert!(why.starts_with("release/1.0.0-alpha.2 builds Dukovo 1.0.0-alpha.2, and"), "{why}");
    }

    #[test]
    fn missing_notes_and_a_toolchain_of_two_llvms_block_the_release_with_what_to_do() {
        let mut status = ready();
        status.notes_present = false;
        assert_eq!(
            next(&status),
            (
                1,
                Next::Blocked,
                "releases/notes/1.0.0-alpha.2.md is not there: a release's notes are written in the pull \
                 request that bumps its version."
                    .into()
            )
        );
        let mut status = ready();
        status.toolchain_problem = Some(
            "LLD and LLVM's tools must be Clang's LLVM 20; sudo apt install lld-20 llvm-20".into(),
        );
        assert!(next(&status).2.ends_with("sudo apt install lld-20 llvm-20."));
    }

    #[test]
    fn a_failed_check_names_its_jobs_and_is_run_again_while_the_others_run() {
        let mut status = ready();
        status.gates[1].state = State::Failed;
        status.gates[1].failed_jobs = vec![("Windows file sharing".into(), "https://j/1".into())];
        status.gates[2].state = State::Running;
        assert_eq!(
            next(&status),
            (2, Next::Rerun, "Update matrix, full failed: 1 job (Windows file sharing).".into())
        );
        status.gates[1].failed_jobs =
            (1..=5).map(|n| (format!("job {n}"), String::new())).collect();
        assert_eq!(
            next(&status).2,
            "Update matrix, full failed: 5 jobs (job 1, job 2 and 3 more)."
        );
    }

    #[test]
    fn a_build_that_is_not_cis_names_the_toolchain_line_or_the_files_and_is_built_again() {
        let mut status = ready();
        status.build.same_as_ci = Some(false);
        status.build.differs = Some(Differs {
            toolchain_line: Some(("ld.lld: LLD 18.1.3".into(), "ld.lld: LLD 20.1.2".into())),
            files: vec!["system/bin/x".into()],
        });
        assert_eq!(
            next(&status),
            (
                2,
                Next::Build,
                "This PC builds with `ld.lld: LLD 18.1.3` and CI with `ld.lld: LLD 20.1.2`: install what CI \
                 builds with, then build again."
                    .into()
            )
        );
        status.build.differs =
            Some(Differs { toolchain_line: None, files: vec!["a".into(), "b".into()] });
        assert!(
            next(&status)
                .2
                .starts_with("This PC's build differs from CI's in 2 files, the first a:")
        );
        // A build of an older commit is not compared.
        let mut old = ready();
        old.build.commit = Some("1".repeat(40));
        assert_eq!(next_of(&old), (2, "build"));
    }

    #[test]
    fn a_signed_release_is_deployed_then_imaged_then_published_then_done() {
        let status = signed(ready());
        assert_eq!(next_of(&status), (4, "finish-deploy"));
        let mut status = signed(ready());
        status.served = Some(status.version.clone());
        assert_eq!(next_of(&status), (4, "finish-images"));
        let status = with_images(signed(ready()));
        assert_eq!(next_of(&status), (4, "publish"));
        let mut status = published(with_images(signed(ready())));
        assert_eq!(
            next(&status),
            (5, Next::None, "Dukovo 1.0.0-alpha.2 is released: https://github.com/dukovo-os/dukovo/releases/tag/v1.0.0-alpha.2".into())
        );
        status.github.as_mut().unwrap().assets[1].1 = Some(false);
        assert_eq!(next_of(&status), (4, "publish"));
        let mut status = published(with_images(signed(ready())));
        status.images.recorded = false;
        assert!(next(&status).2.contains("Rekor"));
        let mut status = published(with_images(signed(ready())));
        status.github.as_mut().unwrap().notes_match = Some(false);
        assert_eq!(next_of(&status), (5, "notes"));
        // Once it is out, the checkout may have moved on.
        let mut status = published(with_images(signed(ready())));
        status.clean = false;
        status.gates.clear();
        assert_eq!(next_of(&status), (5, "none"));
    }

    #[test]
    fn the_status_document_has_every_key_of_format_1() {
        let status = published(with_images(signed(ready())));
        let (stage, next, why) = next(&status);
        let document = to_json(&status, stage, next, &why);
        let keys: Vec<&str> = document.as_object().unwrap().keys().map(String::as_str).collect();
        let mut expected = [
            "format",
            "version",
            "commit",
            "branch",
            "clean",
            "behind",
            "notes",
            "toolchain",
            "gates",
            "build",
            "signed",
            "served",
            "images",
            "tag",
            "github",
            "stage",
            "next",
            "why",
        ];
        expected.sort_unstable();
        let mut keys = keys;
        keys.sort_unstable();
        assert_eq!(keys, expected);
        assert_eq!(document["format"], 1);
        assert_eq!(document["served"], json!({ "channel": "beta", "version": "1.0.0-alpha.2" }));
        assert_eq!(
            document["gates"][0],
            json!({
                "name": "ci", "title": "CI", "state": "passed", "url": null, "started": null, "finished": null, "failed_jobs": [],
            })
        );
        assert_eq!(document["images"]["files"][3]["name"], "SHA256SUMS.yubikey-7.sig");
        assert_eq!(document["github"]["assets"][0]["matches"], true);
        assert_eq!(document["tag"], json!({ "name": "v1.0.0-alpha.2", "pushed": false }));
        assert_eq!(document["build"]["differs"], Value::Null);
        // One line, as Dukovo Ops reads it.
        assert!(!document.to_string().contains('\n'));
    }

    #[test]
    fn two_file_lists_differ_in_the_paths_whose_lines_differ_or_that_one_lacks() {
        let ours = "f\t0644\taa\t1\t0\tbin/a\nf\t0644\tbb\t1\t0\tbin/b\nd\t0755\t-\t-\t0\tetc\n";
        let theirs =
            "f\t0644\taa\t1\t0\tbin/a\nf\t0644\tcc\t1\t0\tbin/b\nf\t0644\tdd\t1\t0\tbin/c\n";
        assert_eq!(differing_paths(ours, theirs), ["bin/b", "bin/c", "etc"]);
        assert!(differing_paths(ours, ours).is_empty());
    }

    #[test]
    fn the_server_names_the_version_of_beta_and_none_before_anything_is_deployed() {
        let served = json!({ "channels": [
            { "channel": "stable", "version": "0.17.0", "firmware": null },
            { "channel": "beta", "version": "1.0.0-alpha.1", "firmware": null },
        ]});
        assert_eq!(channel_version(&served).as_deref(), Some("1.0.0-alpha.1"));
        assert_eq!(
            channel_version(
                &json!({ "url": "https://updates.dukovo.org/system/", "published": false })
            ),
            None
        );
    }

    #[test]
    fn a_workspace_version_is_read_from_cargo_toml() {
        let text =
            "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"1.0.0-alpha.2\"\n";
        assert_eq!(cargo_version(text).as_deref(), Some("1.0.0-alpha.2"));
        assert_eq!(cargo_version("[package]\nversion = \"1.0.0\"\n"), None);
        let root =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
                .unwrap();
        assert_eq!(cargo_version(&root).as_deref(), Some(VERSION));
    }

    #[test]
    fn each_button_runs_the_command_a_terminal_would() {
        let version = "1.0.0-alpha.2";
        assert_eq!(
            Next::Review.command(version).as_deref(),
            Some("./ob release sign 1.0.0-alpha.2")
        );
        assert_eq!(
            Next::Notes.command(version).as_deref(),
            Some("./ob release publish 1.0.0-alpha.2 --notes-from main")
        );
        assert_eq!(Next::Wait.command(version), None);
        assert_eq!(and(&["a", "b", "c"]), "a, b and c");
    }
}
