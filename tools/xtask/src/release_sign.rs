// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob release sign VERSION` and `ob release record VERSION`: the
//! project's release signed on a YubiKey, after three builds agree and
//! every gate is green (ADRs 0450, 0457 and 0778), and its signature
//! recorded in Sigstore's public Rekor log, as the signature of its
//! install images' checksums is ([`crate::release_images`]).
//!
//! `sign` refuses unless the checkout has nothing changed, builds this
//! version, and its commit is on main or a release branch on GitHub with
//! CI passed, a full run of the update test matrix and a reproducible
//! run green. It downloads the two builds of that run, builds the release
//! a third time here, and refuses unless all three are the same. Then
//! the boot programs of the tree are signed for Secure Boot on the
//! YubiKey ([`crate::release_secure_boot`]; one PIN, a touch or two),
//! after checking each against the list the three builds agreed on, and
//! the tree is listed again. system-release fetches what updates.dukovo.org serves
//! into `out/release-sign/VERSION`, shows what it is about to sign, asks
//! for the version to be typed, and signs the release and the channel's
//! move on the YubiKey with a PIN and a touch. The repository is deployed
//! with `./ob release deploy`, as any other.
//!
//! `--preview` does everything but sign: it writes what would be signed
//! to `out/release-sign/plan.json`, with the release's notes as its page
//! will show them and a digest, and prints `Plan: PATH` last. `--expect
//! DIGEST` then signs without the version typed, from the build the
//! preview made, only if what it would sign has that digest: if the
//! server served anything new in between, nothing is signed (ADR 0783).
//! Dukovo Ops' Review and sign runs the first, and its Sign and publish
//! the second.
//!
//! When it stops, the message says which gate or build it was: a gate's
//! run is on GitHub's Actions page for the commit, and a build that
//! differs from CI's names the first line of the two `toolchain.txt`
//! that differs, or else is read with `diff` of the two `files.txt`,
//! which are left in `out/release-sign/ci-COMMIT/`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::catalog_pr::{GITHUB, gh_ready};
use crate::process::{self, step};
use crate::release::{self, BUILD_FILES, BUILD_TREE, REPO, SIGNED_LIST, TOOLCHAIN_FILE, URL};
use crate::release_gates::{self, State};
use crate::{Context, Ctx, Error, Result, VERSION, bail};

/// Sigstore's public Rekor log. `$DUKOVO_REKOR` names another, such as
/// its staging log at `https://rekor.sigstage.dev`, for a trial.
const REKOR: &str = "https://rekor.sigstore.dev";

/// The artifacts of the reproducible workflow's two builds, which hold
/// [`BUILD_FILES`] and [`TOOLCHAIN_FILE`] each.
pub(crate) const CI_BUILDS: [&str; 2] = ["reproducible-first", "reproducible-second"];

/// The file `--preview` writes, which Dukovo Ops shows and `--expect`
/// holds the signing to.
pub(crate) const PLAN: &str = "plan.json";

/// What `sign` is asked for.
#[derive(Debug, PartialEq, Eq)]
struct Request<'a> {
    version: &'a str,
    channel: &'a str,
    serial: Option<&'a str>,
    mode: Mode<'a>,
}

/// How `sign` ends.
#[derive(Debug, PartialEq, Eq)]
enum Mode<'a> {
    /// It signs once the version is typed.
    Typed,
    /// It writes the plan and signs nothing.
    Preview,
    /// It signs, without the version typed, only what has this digest.
    Expect(&'a str),
}

/// `VERSION [--channel CHANNEL] [--serial N] [--preview | --expect
/// DIGEST]`: a release goes on the beta channel unless another is named
/// (ADR 0456).
fn request<'a>(args: &[&'a str]) -> Result<Request<'a>> {
    let usage = "usage: ./ob release sign <version> [--channel <channel>] [--serial <number>] \
                 [--preview | --expect <digest>]";
    let [version, rest @ ..] = args else { bail!("{usage}") };
    let mut request = Request { version, channel: "beta", serial: None, mode: Mode::Typed };
    let mut rest = rest.iter();
    while let Some(option) = rest.next() {
        match (*option, request.mode == Mode::Typed) {
            ("--preview", true) => request.mode = Mode::Preview,
            ("--expect", true) => match rest.next() {
                Some(digest) if is_digest(digest) => request.mode = Mode::Expect(digest),
                _ => bail!("--expect takes the plan's digest, 64 hexadecimal digits"),
            },
            ("--channel", _) => match rest.next() {
                Some(channel) => request.channel = channel,
                None => bail!("{usage}"),
            },
            ("--serial", _) => match rest.next() {
                Some(serial) => request.serial = Some(serial),
                None => bail!("{usage}"),
            },
            _ => bail!("{usage}"),
        }
    }
    if version.starts_with('-') {
        bail!("{usage}");
    }
    Ok(request)
}

/// Whether `text` is a SHA-256 as ob writes one: 64 lower-case
/// hexadecimal digits.
pub(crate) fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Where `sign` leaves what it makes: the repository of each version, its
/// Rekor entry and the log's answer, and CI's builds.
fn sign_dir(ctx: &Ctx) -> PathBuf {
    ctx.out.join("release-sign")
}

/// `ob release sign VERSION [--channel CHANNEL] [--serial N] [--preview
/// | --expect DIGEST]`.
pub fn sign(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let request = request(args)?;
    if request.version != VERSION {
        bail!(
            "this checkout builds Dukovo {VERSION}, not {}: a release is signed from the commit \
             that bumps the version to it",
            request.version
        );
    }
    release::production_root(ctx)?;
    crate::release_secure_boot::require_keys(ctx)?;
    let repo = sign_dir(ctx).join(request.version);
    if repo.exists() {
        bail!(
            "{} is there already: deploy it with `./ob release deploy {}`, or remove it to sign \
             again",
            ctx.display(&repo),
            ctx.display(&repo)
        );
    }
    unchanged(ctx)?;
    let notes =
        crate::release_notes::read_checked(ctx, &crate::release_notes::path(ctx, request.version))?;
    let commit = text(ctx, git(ctx).args(["rev-parse", "HEAD"]))?;
    gh_ready(ctx, "the gates are read from GitHub")?;
    step(&format!("Checking the gates of commit {commit} on GitHub"));
    let branch = merged(ctx, &commit)?;
    let reproducible = gates_passed(ctx, &commit, &branch)?;
    let ci = ci_builds(ctx, &commit, reproducible)?;
    let built = ctx.out.join("release-build");
    let digest = if let Mode::Expect(_) = request.mode {
        reviewed_build(ctx, &built, &commit)?
    } else {
        step("Building the release a third time, on this machine");
        release::build_release(ctx, &built)?
    };
    same_builds(&built, &ci)?;
    step(&format!("The three builds agree: the release list's SHA-256 is {digest}"));
    if request.mode == Mode::Preview {
        let preview = sign_dir(ctx).join("preview").join(request.version);
        let planned = plan(ctx, &request, &preview, &commit, &notes);
        // The preview's repository holds a copy of the release's files and
        // is never deployed: the signing fetches what the server serves
        // again.
        let _ = std::fs::remove_dir_all(&preview);
        let planned = planned?;
        // What the signing adds to the plan, which Dukovo Ops shows.
        println!("{}", crate::release_secure_boot::preview(request.serial));
        println!("Plan: {}", planned.display());
        return Ok(());
    }
    crate::release_secure_boot::sign_boot_programs(
        ctx,
        request.serial,
        &ctx.out.join(BUILD_TREE),
        &built.join(BUILD_FILES[1]),
        &built.join(SIGNED_LIST),
    )
    .map_err(|err| match request.mode {
        // The reviewed build is not built again: once its boot programs
        // are signed, a signing that stopped after them needs a new one.
        Mode::Expect(_) => {
            err.hint("review it again: `./ob release sign VERSION --preview` builds it")
        }
        _ => err,
    })?;
    if let Err(err) = offer(ctx, &request, &repo, None) {
        // Nothing of it is deployed, and signing again starts from what
        // the server serves.
        let _ = std::fs::remove_dir_all(&repo);
        return Err(err);
    }
    let shown = ctx.display(&repo);
    let (entry, answer) = entry_paths(ctx, request.version);
    let what = format!("Dukovo {}", request.version);
    record_entry(ctx, request.version, &what, &entry, &answer).map_err(|err| {
        err.hint(format!(
            "the release is signed: `./ob release record {}` records it, and `./ob release deploy \
             {shown}` deploys it",
            request.version
        ))
    })?;
    println!("Deploy it with `./ob release deploy {shown}`.");
    Ok(())
}

/// Refuses unless the checkout has nothing changed, so that the release is
/// its commit's.
pub(crate) fn unchanged(ctx: &Ctx) -> Result<()> {
    let changes = text(ctx, git(ctx).args(["status", "--porcelain"]))?;
    if !changes.is_empty() {
        bail!("the checkout has changes: a release is signed from its commit alone\n{changes}");
    }
    Ok(())
}

/// The name of the branch on GitHub that holds `commit`, main or a
/// release branch: only a commit that merged is signed.
fn merged(ctx: &Ctx, commit: &str) -> Result<String> {
    let branches = gh(ctx, &format!("repos/{GITHUB}/branches?per_page=100"), ".[].name")?;
    let candidates = std::iter::once("main")
        .chain(branches.iter().map(String::as_str).filter(|b| b.starts_with("release/")));
    for branch in candidates {
        let status = gh(ctx, &format!("repos/{GITHUB}/compare/{branch}...{commit}"), ".status")?;
        if status.first().is_some_and(|status| holds(status)) {
            return Ok(branch.to_string());
        }
    }
    bail!(
        "commit {commit} is on neither main nor a release branch on GitHub: only a commit that \
         merged is signed"
    )
}

/// Whether a branch holds a commit, by the status of GitHub's comparison
/// of the branch with the commit.
fn holds(status: &str) -> bool {
    matches!(status, "identical" | "behind")
}

/// Refuses unless the three gates passed on `commit`, which is on
/// `branch`, and gives the reproducible workflow's run that passed, whose
/// builds the release is compared with.
fn gates_passed(ctx: &Ctx, commit: &str, branch: &str) -> Result<u64> {
    let gates = release_gates::read(ctx, commit)?;
    if let Some(gate) = gates.iter().find(|gate| gate.state != State::Passed) {
        return Err(not_passed(gate, commit, branch));
    }
    gates
        .iter()
        .find(|gate| gate.workflow.name == "reproducible")
        .and_then(|gate| gate.run)
        .ok_or_else(|| Error::new("GitHub named no run of the reproducible build that passed"))
}

/// Why `gate` stops the signing of `commit`, on `branch`, and what to do.
fn not_passed(gate: &release_gates::Gate, commit: &str, branch: &str) -> Error {
    let title = gate.workflow.title;
    let (what, hint) = match (gate.state, &gate.url) {
        (State::Missing, _) => (
            format!("{title} has not run on commit {commit}"),
            format!(
                "`./ob release start {VERSION}` starts it, or while {branch} is at that commit: \
                 gh workflow run {} -R {GITHUB} --ref {branch} {}",
                gate.workflow.file,
                gate.workflow.inputs.join(" ")
            ),
        ),
        (State::Queued | State::Running, url) => (
            format!("{title} is still running on commit {commit}"),
            url.clone().unwrap_or_else(|| format!("GitHub's Actions page for commit {commit}")),
        ),
        (_, url) => (
            format!("{title} failed on commit {commit}"),
            format!(
                "{}; `./ob release rerun {VERSION}` runs its failed jobs again",
                url.as_deref().unwrap_or("GitHub's Actions page shows why")
            ),
        ),
    };
    Error::new(format!("{what}: nothing was signed")).hint(hint.trim_end().to_string())
}

/// The folders CI's two builds of `commit` were downloaded into, from the
/// reproducible workflow's `run` that passed on it: they were the same,
/// or it would not have passed.
pub(crate) fn ci_builds(ctx: &Ctx, commit: &str, run: u64) -> Result<[PathBuf; 2]> {
    let rerun = format!(
        "its builds are kept 7 days: gh workflow run reproducible.yml -R {GITHUB} --ref main \
         while main is at commit {commit}"
    );
    let dir = ci_dir(ctx, commit);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).context(|| format!("removing {}", dir.display()))?;
    }
    step(&format!("Downloading CI's two builds, from run {run}"));
    let download = |name: &str| -> Result<PathBuf> {
        let folder = dir.join(name);
        let mut cmd = Command::new("gh");
        cmd.current_dir(&ctx.root).args([
            "run",
            "download",
            &run.to_string(),
            "-R",
            GITHUB,
            "-n",
            name,
            "-D",
        ]);
        process::output(ctx, cmd.arg(&folder)).map_err(|err| err.hint(rerun.clone()))?;
        Ok(folder)
    };
    Ok([download(CI_BUILDS[0])?, download(CI_BUILDS[1])?])
}

/// Where CI's builds of `commit` are kept.
pub(crate) fn ci_dir(ctx: &Ctx, commit: &str) -> PathBuf {
    sign_dir(ctx).join(format!("ci-{}", &commit[..commit.len().min(12)]))
}

/// The release list's SHA-256 of the build the preview made in `built`,
/// which `--expect` signs: the digest it is held to covers the list, and
/// each file of the tree is checked against the list as it is copied.
fn reviewed_build(ctx: &Ctx, built: &Path, commit: &str) -> Result<String> {
    let [_, list, sum] = BUILD_FILES.map(|name| built.join(name));
    let again = "review it again: `./ob release sign VERSION --preview` builds it";
    let Ok(text) = std::fs::read_to_string(&sum) else {
        return Err(Error::new(format!("{} is not there", ctx.display(&sum))).hint(again));
    };
    let built_from = std::fs::read(&list)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|listed| listed["commit"].as_str().map(str::to_string));
    if built_from.as_deref() != Some(commit) {
        return Err(Error::new(format!(
            "the release in {} is not commit {commit}'s",
            ctx.display(built)
        ))
        .hint(again));
    }
    let digest = text.split_whitespace().next().unwrap_or_default().to_string();
    if !is_digest(&digest) {
        bail!("{} holds no SHA-256", ctx.display(&sum));
    }
    Ok(digest)
}

/// Refuses unless the build in `built` is the same as each of CI's in
/// `ci`: the release list's SHA-256 and the list of the tree, as the
/// reproducible workflow compares its two (ADR 0535). When they differ,
/// the first line of the two [`TOOLCHAIN_FILE`]s that differs says why.
pub(crate) fn same_builds(built: &Path, ci: &[PathBuf; 2]) -> Result<()> {
    let [files, _, sum] = BUILD_FILES;
    for (folder, name) in ci.iter().zip(CI_BUILDS) {
        for file in [sum, files] {
            let read = |path: PathBuf| {
                std::fs::read(&path).context(|| format!("reading {}", path.display()))
            };
            if read(built.join(file))? == read(folder.join(file))? {
                continue;
            }
            let toolchains = [built, folder.as_path()]
                .map(|dir| std::fs::read_to_string(dir.join(TOOLCHAIN_FILE)));
            if let [Ok(here), Ok(theirs)] = &toolchains
                && let Some((here, theirs)) = release::toolchain_differs(here, theirs)
            {
                return Err(Error::new(format!(
                    "the release this machine built is not CI's ({name}), and nothing was signed: \
                     this machine built it with `{here}`, CI with `{theirs}`"
                ))
                .hint("install what CI builds with (`./ob doctor` names it), then build again"));
            }
            return Err(Error::new(format!(
                "the release this machine built is not CI's ({name}): their {file} differ, \
                 and nothing was signed"
            ))
            .hint(format!(
                "diff {} {} shows what differs",
                folder.join(files).display(),
                built.join(files).display()
            )));
        }
    }
    Ok(())
}

/// system-release fetches what the update server serves into `repo`, and
/// offers the release built there on the request's channel, signed on the
/// YubiKey, with the security advisories, writing the Rekor entry beside
/// it.
fn offer(ctx: &Ctx, request: &Request, repo: &Path, preview: Option<&Path>) -> Result<()> {
    let metadata = ctx.root.join(REPO).join("metadata");
    let mut fetch = Command::new(release::tool(ctx)?);
    // A root the source tree has and the server does not serve yet goes
    // out with the release (ADR 0780).
    fetch
        .arg("fetch")
        .arg("--root")
        .arg(metadata.join("1.root.json"))
        .arg("--roots")
        .arg(&metadata)
        .arg("--out")
        .arg(repo)
        .arg(URL);
    process::run(ctx, &mut fetch)?;
    let mut offer = Command::new(release::tool(ctx)?);
    offer
        .arg("offer")
        .arg("--repo")
        .arg(repo)
        .arg("--yubikey-helper")
        .arg(ctx.root.join(crate::catalog::YUBIKEY_HELPER))
        .args(request.serial.map(|serial| ["--serial", serial]).into_iter().flatten())
        .arg("--tree")
        .arg(ctx.out.join(BUILD_TREE))
        .arg("--advisories")
        .arg(ctx.root.join(crate::security::DIR))
        .arg("--record")
        .arg(entry_paths(ctx, request.version).0);
    let built = ctx.out.join("release-build");
    let (build_list, signed_list) = (built.join(BUILD_FILES[1]), built.join(SIGNED_LIST));
    match (preview, &request.mode) {
        // The review is of the build the three agreed on, whose boot
        // programs are signed only when the release is.
        (Some(file), _) => offer.arg("--preview").arg(file).arg(build_list),
        // The release is offered with its boot programs signed, and held
        // to the review of the build (ADR 0966).
        (None, Mode::Expect(digest)) => {
            offer.args(["--expect", digest]).arg("--list").arg(build_list).arg(signed_list)
        }
        (None, _) => offer.arg(signed_list),
    };
    offer.arg(request.channel);
    // The terminal, for the version to be typed and the YubiKey's PIN.
    process::run(ctx, &mut offer)
}

/// Writes [`PLAN`]: what signing `request` from `commit` would sign, as
/// system-release previews it in the repository `preview` fetched from
/// the server, with the gates, the tag, the files the release's page
/// gets and its `notes` as the page will show them. Gives its path.
fn plan(
    ctx: &Ctx,
    request: &Request,
    preview: &Path,
    commit: &str,
    notes: &str,
) -> Result<PathBuf> {
    if preview.exists() {
        std::fs::remove_dir_all(preview).context(|| format!("removing {}", preview.display()))?;
    }
    let proposal_file = sign_dir(ctx).join("preview").join(format!("{}.json", request.version));
    offer(ctx, request, preview, Some(&proposal_file))?;
    let read =
        std::fs::read(&proposal_file).context(|| format!("reading {}", proposal_file.display()))?;
    let proposal: serde_json::Value = serde_json::from_slice(&read)
        .map_err(|err| Error::new(format!("{}: {err}", proposal_file.display())))?;
    let Some(serial) = proposal["yubikey"].as_u64() else {
        bail!("system-release named no YubiKey in {}", proposal_file.display());
    };
    let gates = release_gates::read(ctx, commit)?;
    let gate_urls: serde_json::Map<String, serde_json::Value> = gates
        .iter()
        .map(|gate| (gate.workflow.name.to_string(), gate.url.clone().into()))
        .collect();
    let version = request.version;
    let assets = crate::release_publish::asset_names(version, serial);
    let plan = serde_json::json!({
        "format": 1,
        "kind": "dukovo-release-plan",
        "made": crate::licenses::rfc3339(now_seconds()),
        "version": version,
        "commit": commit,
        "channel": proposal["channel"],
        "replaces": proposal["replaces"],
        "list_sha256": proposal["list_sha256"],
        "files": proposal["files"],
        "bytes": proposal["bytes"],
        "targets_version": proposal["targets_version"],
        "expires": proposal["expires"],
        "advisories": proposal["advisories"],
        "yubikey": serial,
        "gates": gate_urls,
        "tag": format!("v{version}"),
        "prerelease": crate::release_publish::is_prerelease(version),
        "assets": assets,
        "notes": crate::release_notes::published(notes, version, serial),
        "digest": proposal["digest"],
    });
    let path = sign_dir(ctx).join(PLAN);
    let text = serde_json::to_string_pretty(&plan)
        .map_err(|err| Error::new(format!("the plan: {err}")))?;
    std::fs::write(&path, text).context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

/// Seconds since 1970, now.
fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

/// The Rekor entry of `version`'s signature, which `sign` writes, and
/// where the log's answer is kept.
pub(crate) fn entry_paths(ctx: &Ctx, version: &str) -> (PathBuf, PathBuf) {
    let dir = sign_dir(ctx);
    (dir.join(format!("{version}.rekor-entry.json")), dir.join(format!("{version}.rekor.json")))
}

/// `ob release record VERSION`: sends the Rekor entries of `version`'s
/// signatures to the log, the release's and its install images'
/// checksums', each that is there and whose answer is not kept already,
/// and keeps each answer beside it. The log holding an entry already is
/// its answer too.
pub fn record(ctx: &Ctx, version: &str) -> Result<()> {
    let entries = [
        (format!("Dukovo {version}"), entry_paths(ctx, version)),
        (
            format!("the checksums of Dukovo {version}'s install images"),
            crate::release_images::entry_paths(ctx, version),
        ),
    ];
    let mut recorded = false;
    for (what, (entry, answer)) in entries {
        if entry.is_file() {
            record_entry(ctx, version, &what, &entry, &answer)?;
            recorded = true;
        }
    }
    if !recorded {
        bail!(
            "nothing of Dukovo {version} is signed here: `./ob release sign {version}` and \
             `./ob release images {version}` write the entries"
        );
    }
    Ok(())
}

/// Sends the Rekor entry `entry` of the signature of `what`, of release
/// `version`, to the log, unless its answer is kept in `answer` already,
/// and keeps the answer there.
pub(crate) fn record_entry(
    ctx: &Ctx,
    version: &str,
    what: &str,
    entry: &Path,
    answer: &Path,
) -> Result<()> {
    if !entry.is_file() {
        bail!("{} is not there", ctx.display(entry));
    }
    if !answer.is_file() {
        let log = std::env::var("DUKOVO_REKOR").unwrap_or_else(|_| REKOR.to_string());
        step(&format!("Recording the signature of {what} in the Rekor log at {log}"));
        send(ctx, &log, entry, answer)
            .map_err(|err| err.hint(format!("./ob release record {version} sends it again")))?;
    }
    let text = std::fs::read(answer).context(|| format!("reading {}", answer.display()))?;
    let Some(index) = log_index(&text) else {
        bail!("{} is not an answer of the Rekor log: remove it and record again", answer.display())
    };
    println!(
        "The signature of {what} is entry {index} of the Rekor log: \
         https://search.sigstore.dev/?logIndex={index}"
    );
    Ok(())
}

/// POSTs `entry` to the Rekor log at `log` and writes its answer to
/// `answer`: the entry as logged, or, when the log holds it already, that
/// entry as the log gives it at the address it names.
fn send(ctx: &Ctx, log: &str, entry: &Path, answer: &Path) -> Result<()> {
    let partial = answer.with_extension("partial");
    let headers = answer.with_extension("headers");
    let mut post = Command::new("curl");
    post.args(["--proto", "=https", "--tlsv1.2", "-sS", "--retry", "3", "-w", "%{http_code}"])
        .args(["-H", "Content-Type: application/json", "--data-binary"])
        .arg(format!("@{}", entry.display()))
        .arg("-D")
        .arg(&headers)
        .arg("-o")
        .arg(&partial)
        .arg(format!("{log}/api/v1/log/entries"));
    let status = text(ctx, &mut post)?;
    let said = std::fs::read_to_string(&partial).unwrap_or_default();
    match status.as_str() {
        "201" => {}
        "409" => {
            let heard = std::fs::read_to_string(&headers).unwrap_or_default();
            let Some(at) = location(&heard) else {
                bail!("the Rekor log holds the entry already, and did not say where: {said}")
            };
            let at = if at.starts_with('/') { format!("{log}{at}") } else { at };
            let mut get = Command::new("curl");
            get.args(["--proto", "=https", "--tlsv1.2", "-fsS", "--retry", "3", "-o"])
                .arg(&partial)
                .arg(&at);
            process::output(ctx, &mut get)?;
        }
        other => bail!("the Rekor log answered {other}, and did not record the signature: {said}"),
    }
    let _ = std::fs::remove_file(&headers);
    std::fs::rename(&partial, answer).context(|| format!("writing {}", answer.display()))
}

/// The `Location` header among `headers`, as curl writes them.
fn location(headers: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("location").then(|| value.trim().to_string())
    })
}

/// The log index of the one entry in a Rekor answer, which is an object
/// of that entry by its UUID.
fn log_index(answer: &[u8]) -> Option<u64> {
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let entries = answer.as_object()?;
    match entries.values().collect::<Vec<_>>().as_slice() {
        [entry] => entry["logIndex"].as_u64(),
        _ => None,
    }
}

/// What `gh api PATH --paginate --jq JQ` prints, line by line.
fn gh(ctx: &Ctx, path: &str, jq: &str) -> Result<Vec<String>> {
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root).args(["api", "--paginate", path, "--jq", jq]);
    Ok(text(ctx, &mut cmd)?.lines().map(str::to_string).collect())
}

pub(crate) fn git(ctx: &Ctx) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(&ctx.root);
    cmd
}

/// What `cmd` prints, trimmed.
pub(crate) fn text(ctx: &Ctx, cmd: &mut Command) -> Result<String> {
    let output = process::output(ctx, cmd)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_goes_on_beta_unless_another_channel_is_named() {
        let beta =
            Request { version: "1.0.0-alpha.1", channel: "beta", serial: None, mode: Mode::Typed };
        assert_eq!(request(&["1.0.0-alpha.1"]).unwrap(), beta);
        let named = request(&["1.0.0", "--serial", "123", "--channel", "stable"]).unwrap();
        assert_eq!(
            named,
            Request { version: "1.0.0", channel: "stable", serial: Some("123"), mode: Mode::Typed }
        );
        for wrong in [&[][..], &["--serial", "1"], &["1.0.0", "--serial"], &["1.0.0", "x"]] {
            assert!(request(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_preview_signs_nothing_and_an_expected_digest_is_64_hex_digits() {
        assert_eq!(request(&["1.0.0", "--preview"]).unwrap().mode, Mode::Preview);
        let digest = "ab".repeat(32);
        assert_eq!(request(&["1.0.0", "--expect", &digest]).unwrap().mode, Mode::Expect(&digest));
        for wrong in [
            &["1.0.0", "--expect", "AB"][..],
            &["1.0.0", "--expect"],
            &["1.0.0", "--preview", "--expect", &digest],
            &["1.0.0", "--expect", &digest, "--preview"],
        ] {
            assert!(request(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_branch_holds_a_commit_it_is_at_or_past() {
        assert!(holds("identical") && holds("behind"));
        assert!(!holds("ahead") && !holds("diverged"));
    }

    #[test]
    fn the_log_says_where_an_entry_it_holds_is_and_its_index() {
        let headers = "HTTP/2 409\r\ncontent-type: application/json\r\nLocation: \
                       /api/v1/log/entries/24296fb2\r\n\r\n";
        assert_eq!(location(headers).as_deref(), Some("/api/v1/log/entries/24296fb2"));
        assert_eq!(location("HTTP/2 201\r\n\r\n"), None);
        let answer = br#"{"24296fb2": {"logIndex": 151252, "integratedTime": 1795000000}}"#;
        assert_eq!(log_index(answer), Some(151_252));
        assert_eq!(log_index(br#"{"a": {"logIndex": 1}, "b": {"logIndex": 2}}"#), None);
        assert_eq!(log_index(b"<html>"), None);
    }

    #[test]
    fn three_builds_agree_only_on_the_same_list_and_tree() {
        let dir = std::env::temp_dir().join(format!("ob-release-sign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |folder: &str, sum: &str| {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join("files.txt"), "f\t0644\tab\t1\t0\tx\n").unwrap();
            std::fs::write(dir.join(folder).join("system.json.sha256"), sum).unwrap();
        };
        for folder in ["built", "first", "second"] {
            write(folder, "ab  system.json\n");
        }
        let ci = [dir.join("first"), dir.join("second")];
        same_builds(&dir.join("built"), &ci).unwrap();
        write("second", "cd  system.json\n");
        let error = same_builds(&dir.join("built"), &ci).unwrap_err().to_string();
        assert!(error.contains("reproducible-second") && error.contains("system.json.sha256"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
