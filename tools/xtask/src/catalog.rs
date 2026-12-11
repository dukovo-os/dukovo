// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob catalog`: makes and signs the catalog's TUF repository (ADR 0381)
//! with catalog-repo, which ob builds for this machine and runs with the
//! source tree's paths: the repository in `catalog/`, the YubiKeys through
//! `tools/yubikey-piv.py`, the bundles `ob ports` packs in `out/bundles/`,
//! their bytes waiting to be published in `out/catalog/store/`, and what
//! a server serves laid out in `out/catalog/site/`. The wheels `ob
//! wheels` builds in `out/wheels/` are signed with the bundles, into the
//! targets role `python` (ADR 0916), with the sdists it fetched in
//! `target/wheels/sources/` that their licenses ask to be published.
//!
//! It also sets up the update server, an Ubuntu one or a Dukovo one, and
//! deploys to it (ADR 0382), over the signer's own SSH login: the signed
//! bundles exist only on the machine that signed them, so they go from
//! there, with the copying `deploy.rs` does. `rollout` pauses or frees
//! the waves a bundle's new version goes out in (ADR 0544), on the server
//! itself.
//!
//! A batch is signed from a plan that was read (ADR 0594): `sign
//! --preview` lists it in `out/catalog/plan.json` with its digest, and
//! `sign --expect DIGEST` signs only that. `pr` then records what was
//! published in a pull request (`catalog_pr.rs`).
//!
//! A version the targets list, packed again with other files, is
//! published as its next build (ADR 0595): `sign --next-build ID
//! --rebuild-reason TEXT` packs it as `VERSION_N`, one past the newest
//! build `catalog/metadata/targets.json` lists, with the reason in a file
//! beside it that catalog-repo signs into its target.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::deploy::{self, Server};
use crate::process::{self, step};
use crate::{Context, Ctx, Result, bail};

/// The repository's place in the source tree.
pub const REPO: &str = "catalog";

/// The YubiKey helper.
pub const YUBIKEY_HELPER: &str = "tools/yubikey-piv.py";

/// The update server's name, which its certificate is for and clients
/// fetch from.
pub const HOST: &str = "updates.dukovo.org";

/// Where the server serves the catalog.
pub const URL: &str = "https://updates.dukovo.org/catalog/";

/// Where `sign --preview` and `withdraw --preview` write the plan, under
/// `out/`.
pub const PLAN: &str = "catalog/plan.json";

/// The server's folder a deploy copies into (tools/update-server/): the
/// same on an Ubuntu server and a Dukovo one, where `/var` is the
/// system's state.
const INCOMING: &str = "/var/lib/dukovo-catalog-incoming";

/// The folder of the bundles the server's store holds, whose names a
/// deploy skips; only an Ubuntu server's login may not read it, and then
/// the incoming folder's own copies are what is skipped.
const SERVED_BUNDLES: &str = "/var/lib/dukovo-catalog/store/bundles";

/// The folders of the Python packages the server's store holds, likewise:
/// the wheels, and the sdists beside them (ADR 0916).
const SERVED_WHEELS: &str = "/var/lib/dukovo-catalog/store/python";
const SERVED_SOURCES: &str = "/var/lib/dukovo-catalog/store/python/sources";

/// The online key's public half, as the server's setup leaves it: an
/// Ubuntu server's and a Dukovo server's.
const SERVER_ONLINE_KEYS: [&str; 2] =
    ["/usr/local/share/dukovo-catalog/online.json", "/var/lib/dukovo-catalog/online.json"];

/// How long a deploy waits for the server to publish: a Dukovo server
/// starts its publish job once a minute, and the job reads every bundle
/// back.
const PUBLISH_WAIT_SECONDS: u32 = 300;

/// Runs catalog-repo with `args`, after the source tree's paths, or sets
/// up the server or deploys to it.
pub fn command(ctx: &Ctx, args: Vec<String>) -> Result<()> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["server", "setup"] => return server_setup(ctx, false),
        ["server", "setup", "--dukovo"] => return server_setup(ctx, true),
        ["deploy"] => return deploy(ctx),
        ["check"] => return check(ctx, URL),
        ["check", url] => return check(ctx, url),
        ["verify"] => return verify(ctx).map(|line| println!("{line}")),
        ["pr"] => return crate::catalog_pr::propose(ctx),
        ["withdraw", rest @ ..] => return withdraw(ctx, rest),
        ["rollout", "canary", ..] => bail!("{}", crate::release::CANARY_MOVED),
        ["rollout", rest @ ..] if !rest.is_empty() => return rollout(ctx, rest),
        ["server" | "deploy" | "check" | "verify" | "pr" | "rollout", ..] => bail!(
            "usage: ./ob catalog server setup [--dukovo] | deploy | check [<url>] | verify | pr \
             | rollout (pause <id> <version> <reason> | resume <id> <version>) | withdraw <id> \
             <version> --kind broken|malicious --reason <text>"
        ),
        _ => {}
    }
    let first = args.first().cloned().unwrap_or_default();
    let signing = first == "sign";
    let (args, next) = if signing { next_builds(args)? } else { (args, None) };
    let args = if signing { with_plan_path(ctx, args) } else { args };
    if signing {
        not_behind_server(ctx)?;
    }
    // Checked before the ports are built, which can take half an hour.
    let planned = match &next {
        Some(next) => planned_builds(ctx, &next.ids)?,
        None => Vec::new(),
    };
    if signing && packs_first(&args) {
        use crate::ports::PythonApps;
        crate::userspace::install_headers(ctx)?;
        // The wheels signed are this tree's too, each built again only
        // when what it is built from changed. They are built on the other
        // ports, and the ports of Python applications on them (ADR 0936):
        // those ports, then the wheels, then these, and everything packed.
        crate::ports::build_and_pack(ctx, &[], PythonApps::LeftOut)?;
        crate::wheels::build_all(ctx, &[])?;
        let ports = crate::ports::build_and_pack(ctx, &[], PythonApps::Built)?;
        if let Some(next) = &next {
            crate::bundles::pack_next_builds(ctx, &ports, &planned, &next.reason)?;
        }
    }
    let mut cmd = catalog_repo(ctx)?;
    cmd.args(args);
    if signing || first == "status" {
        for id in verified_ids(ctx)? {
            cmd.args(["--verified", &id]);
        }
    }
    process::run(ctx, &mut cmd)
}

/// Whether `sign ARGS` packs the ports first: it signs the bundles `ob
/// ports` packs in `out/bundles/`, so they are packed from this tree,
/// unless it is named bundles of its own, renews the targets alone, or
/// is held to a plan, whose bundles must be the bytes that were read.
fn packs_first(args: &[String]) -> bool {
    let named = args.iter().any(|arg| arg.ends_with(&format!(".{}", dkv::EXTENSION)));
    !named && !args.iter().any(|arg| arg == "--renew" || arg == "--expect")
}

/// What `sign --next-build ID ... --rebuild-reason TEXT` packs as the
/// next build of versions the catalog lists (ADR 0595).
#[derive(Debug)]
struct NextBuilds {
    /// The bundles' IDs, as their ports' `[bundle]` tables have them, each
    /// with `@line` for a line's.
    ids: Vec<String>,
    /// Why they were built again, one line.
    reason: String,
}

/// A bundle to pack as a version's next build.
pub(crate) struct NextBuild {
    /// Its ID, with `@line` for a line's.
    pub id: String,
    /// The version it is packed as, such as `15.2.0_2`.
    pub version: String,
}

/// The most bytes a rebuild's reason may have: catalog-repo's
/// `REASON_MAX`, which it checks again when it signs. ob checks it first
/// so that a reason catalog-repo would refuse stops the batch before the
/// ports are built.
const REASON_MAX: usize = 200;

/// `args` without ob's `--next-build ID` and `--rebuild-reason TEXT`,
/// and what they ask for: none when no `--next-build` is given.
fn next_builds(args: Vec<String>) -> Result<(Vec<String>, Option<NextBuilds>)> {
    let mut rest = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    let mut reason = None;
    let mut words = args.into_iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--next-build" => {
                let Some(id) = words.next().filter(|id| !id.starts_with('-')) else {
                    bail!("--next-build needs the ID of a bundle a port packs");
                };
                if ids.contains(&id) {
                    bail!("--next-build {id} is given twice");
                }
                ids.push(id);
            }
            "--rebuild-reason" => {
                let Some(text) = words.next() else {
                    bail!("--rebuild-reason needs the reason, one line of text");
                };
                reason = Some(text);
            }
            _ => rest.push(word),
        }
    }
    let reason = match (ids.is_empty(), reason) {
        (true, None) => return Ok((rest, None)),
        (true, Some(_)) => {
            bail!("--rebuild-reason goes with --next-build, which names what was built again")
        }
        (false, None) => bail!("say why the bundles were built again: --rebuild-reason TEXT"),
        (false, Some(reason)) => reason,
    };
    if !packs_first(&rest) {
        bail!("--next-build packs its bundles, so it goes with a plain sign or --preview");
    }
    let reason = reason.trim().to_string();
    if reason.is_empty() {
        bail!("the reason is empty: say why the bundles were built again");
    }
    if reason.chars().any(char::is_control) || reason.len() > REASON_MAX {
        bail!("the reason is one line of text, at most {REASON_MAX} bytes");
    }
    Ok((rest, Some(NextBuilds { ids, reason })))
}

/// The version each of `ids` is packed as: its port's version, as the
/// next build of the newest the catalog's targets list.
fn planned_builds(ctx: &Ctx, ids: &[String]) -> Result<Vec<NextBuild>> {
    let file = ctx.root.join(REPO).join("metadata/targets.json");
    let text = std::fs::read(&file).context(|| format!("reading {}", file.display()))?;
    let targets: Value = serde_json::from_slice(&text)
        .map_err(|err| crate::Error::new(format!("{}: {err}", file.display())))?;
    let recipes = crate::ports::recipes(ctx)?;
    let mut planned = Vec::new();
    for id in ids {
        let Some((recipe, bundle)) = recipes.iter().find_map(|(recipe, _)| {
            recipe.bundle.as_ref().filter(|b| b.key() == *id).map(|b| (recipe, b))
        }) else {
            bail!(
                "no port packs {id}: --next-build takes the ID of a port's bundle, with @LINE \
                 for a line's"
            );
        };
        let version = &recipe.version;
        let Some(newest) = newest_build(&targets, &bundle.id, version) else {
            bail!(
                "{id} {version} is not in the catalog: it publishes as a new version, without \
                 --next-build"
            );
        };
        if newest >= manifest::bundle::BUILD_MAX {
            bail!("{id} {version} has had its last build, {newest}");
        }
        let version = manifest::bundle::with_build(version, newest + 1);
        planned.push(NextBuild { id: id.clone(), version });
    }
    Ok(planned)
}

/// The newest build the targets list of `version` of the bundle `id`,
/// withdrawn builds among them, so that a withdrawn build's number is
/// never given again; none when they list no build of it. Its lines'
/// builds count too, as catalog-repo counts them: a bundle's file is
/// named by its ID without the line, so the lines' builds of one version
/// share their file names.
fn newest_build(targets: &Value, id: &str, version: &str) -> Option<u32> {
    targets["signed"]["targets"]
        .as_object()?
        .values()
        .filter(|target| {
            target["custom"]["id"]
                .as_str()
                .is_some_and(|full| full.split_once('@').map_or(full, |(of, _)| of) == id)
        })
        .filter_map(|target| {
            let (of, build) = manifest::bundle::split_build(target["custom"]["version"].as_str()?);
            (of == version).then_some(build)
        })
        .max()
}

/// `args` with ob's `--preview`, which takes no path, given the plan's:
/// `out/catalog/plan.json`, as an absolute path, which catalog-repo
/// prints last for Dukovo Ops to read.
fn with_plan_path(ctx: &Ctx, args: Vec<String>) -> Vec<String> {
    let plan = ctx.out.join(PLAN).display().to_string();
    args.into_iter()
        .flat_map(|arg| if arg == "--preview" { vec![arg, plan.clone()] } else { vec![arg] })
        .collect()
}

/// The versions of the root and the targets a catalog has: 0 for a role
/// not signed yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Versions {
    /// The newest root's version.
    pub root: u64,
    /// The targets' version.
    pub targets: u64,
}

impl Versions {
    /// The versions of the root and the targets in `root` and `targets`,
    /// the metadata files' bytes, if there are any.
    pub fn of(root: Option<&[u8]>, targets: Option<&[u8]>) -> Result<Versions> {
        let version = |bytes: Option<&[u8]>, name: &str| -> Result<u64> {
            let Some(bytes) = bytes else { return Ok(0) };
            let file: Value = serde_json::from_slice(bytes)
                .map_err(|err| crate::Error::new(format!("{name}: {err}")))?;
            file["signed"]["version"]
                .as_u64()
                .ok_or_else(|| crate::Error::new(format!("{name} has no version")))
        };
        Ok(Versions {
            root: version(root, "root.json")?,
            targets: version(targets, "targets.json")?,
        })
    }

    /// The versions in this tree's `catalog/metadata/`.
    pub fn of_tree(ctx: &Ctx) -> Result<Versions> {
        let read = |name: &str| -> Result<Option<Vec<u8>>> {
            let path = ctx.root.join(REPO).join("metadata").join(name);
            match std::fs::read(&path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(crate::Error::new(format!("{}: {err}", path.display()))),
            }
        };
        Versions::of(read("root.json")?.as_deref(), read("targets.json")?.as_deref())
    }
}

/// The versions of the root and the targets updates.dukovo.org serves,
/// read as a computer reads them, from catalog/'s first root.
pub(crate) fn served_versions(ctx: &Ctx) -> Result<Versions> {
    let mut cmd = catalog_repo(ctx)?;
    cmd.args(["served", "--json", URL]);
    let output = process::output(ctx, &mut cmd)?;
    let served: Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| crate::Error::new(format!("catalog-repo served: {err}")))?;
    let version = |name: &str| {
        served["roles"]
            .as_array()
            .and_then(|roles| roles.iter().find(|role| role["role"] == name))
            .and_then(|role| role["version"].as_u64())
            .unwrap_or_default()
    };
    Ok(Versions { root: version("root"), targets: version("targets") })
}

/// Refuses to sign in a tree whose catalog is older than what
/// updates.dukovo.org serves: the targets signed here would follow a
/// version that is not the newest, and the server would refuse them. A
/// server that cannot be read is only warned of, as signing needs no
/// network.
fn not_behind_server(ctx: &Ctx) -> Result<()> {
    match served_versions(ctx) {
        Ok(served) => behind(Versions::of_tree(ctx)?, served),
        Err(err) => {
            eprintln!("ob: cannot read what {HOST} serves, so signing goes on offline: {err}");
            Ok(())
        }
    }
}

/// [`not_behind_server`]'s rule: an error when `served` is newer than
/// `tree` in either role.
fn behind(tree: Versions, served: Versions) -> Result<()> {
    for (role, here, there) in
        [("targets version", tree.targets, served.targets), ("root", tree.root, served.root)]
    {
        if there > here {
            bail!(
                "{HOST} serves {role} {there} and catalog/ has {here}: this checkout is behind; \
                 pull main first"
            );
        }
    }
    Ok(())
}

/// `ob catalog verify`: checks catalog/ offline as a computer checks
/// what it is served, and gives catalog-repo's line on it.
pub(crate) fn verify(ctx: &Ctx) -> Result<String> {
    let mut cmd = catalog_repo(ctx)?;
    cmd.arg("verify");
    let output = process::output(ctx, &mut cmd)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The IDs of the bundles the ports build. The catalog vouches for their
/// publisher itself, so a bundle of one of these IDs is signed as
/// verified (ADR 0592) and catalog-repo lists it as such; a bundle of any
/// other ID is not. Each bundle signed as verified is named in the
/// changes catalog-repo prints before it asks to sign.
fn verified_ids(ctx: &Ctx) -> Result<Vec<String>> {
    let recipes = crate::ports::recipes(ctx)?;
    Ok(recipes.into_iter().filter_map(|(recipe, _)| recipe.bundle.map(|b| b.id)).collect())
}

/// `ob catalog withdraw ID VERSION --kind K --reason TEXT`: signs the
/// next targets with that version, as the catalog lists it, withdrawn
/// (ADR 0593). Like `sign`, it needs the targets key and asks first, or
/// writes the plan with `--preview` and is held to it with `--expect`;
/// the operator then deploys as after `sign`. The other words are
/// catalog-repo's: `--yes`, `--key`, `--days`.
fn withdraw(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let [id, version, flags @ ..] = args else {
        bail!("{WITHDRAW_USAGE}");
    };
    if id.starts_with('-') || version.starts_with('-') {
        bail!("{WITHDRAW_USAGE}");
    }
    not_behind_server(ctx)?;
    let flags = with_plan_path(ctx, flags.iter().map(|flag| (*flag).to_string()).collect());
    let mut cmd = catalog_repo(ctx)?;
    cmd.args(["withdraw", "--id", id, "--version", version]).args(flags);
    process::run(ctx, &mut cmd)
}

const WITHDRAW_USAGE: &str = "usage: ./ob catalog withdraw <id> <version> --kind \
                              broken|malicious --reason <text> [--yes | --preview | --expect \
                              <digest>]";

/// `ob catalog rollout ...`: on the update server, through sudo as its
/// catalog user, pauses or resumes the waves of a bundle's newest
/// version and signs the rollouts again (ADR 0544); needs no key of the
/// signer's. The canaries are changed with `ob release canary`.
fn rollout(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let words: Vec<String> = args.iter().map(|word| deploy::quote(word)).collect();
    let [ubuntu, dukovo] = ROLLOUT_SCRIPTS;
    let words = words.join(" ");
    let script = format!(
        "if [ -x {ubuntu} ]; then sudo -u dukovo-catalog {ubuntu} {words}; \
         else elevate sh {dukovo} {words}; fi"
    );
    // A terminal, for sudo or elevate to ask for the password.
    process::run(ctx, &mut Server::from_environment().ssh_terminal(&script))
}

/// Where `rollout` finds the catalog's rollout script: on an Ubuntu
/// server, and on a Dukovo one, where a wrapper gives it the jobs' places.
const ROLLOUT_SCRIPTS: [&str; 2] = [
    "/usr/local/lib/dukovo-catalog/catalog-rollout.sh",
    "/var/lib/dukovo-update-server/catalog-rollout",
];

/// Builds catalog-repo for this machine and gives the command that runs
/// it with the source tree's paths.
pub(crate) fn catalog_repo(ctx: &Ctx) -> Result<Command> {
    let program = build(ctx, false)?;
    let mut cmd = Command::new(program);
    cmd.arg("--repo")
        .arg(ctx.root.join(REPO))
        .arg("--yubikey-helper")
        .arg(ctx.root.join(YUBIKEY_HELPER))
        .arg("--bundles")
        .arg(crate::bundles::dir(ctx))
        .arg("--wheels")
        .arg(crate::wheels::dir(ctx))
        .arg("--sources")
        .arg(crate::wheels::sources_dir(ctx))
        .arg("--store")
        .arg(ctx.out.join("catalog/store"))
        .arg("--out")
        .arg(ctx.out.join("catalog/site"));
    Ok(cmd)
}

/// Builds catalog-repo for this machine, optimised for the server's when
/// `release`, and gives its path.
pub(crate) fn build(ctx: &Ctx, release: bool) -> Result<PathBuf> {
    step("Building catalog-repo for this machine");
    let mut cmd = crate::userspace::host_cargo_of(ctx, "build", &["catalog-repo"]);
    cmd.args(["--bin", "catalog-repo"]);
    if release {
        cmd.arg("--release");
    }
    process::run(ctx, &mut cmd)?;
    let profile = if release { "release" } else { "debug" };
    Ok(ctx.target.join("programs-host").join(profile).join("catalog-repo"))
}

/// `ob catalog server setup` and `ob release server setup`: copies
/// tools/update-server/ and the programs it runs to the server and runs
/// its setup there as root, which asks for the password: setup.sh through
/// sudo on an Ubuntu server, and with `dukovo` the files of
/// tools/update-server/dukovo/ through elevate on a Dukovo one. Then it
/// keeps the public halves of the online keys it made, the catalog's in
/// catalog/keys/online.json and the system releases' in
/// releases/keys/online.json, for the next roots.
pub fn server_setup(ctx: &Ctx, dukovo: bool) -> Result<()> {
    let server = Server::from_environment();
    let staging = if dukovo { stage_dukovo(ctx)? } else { stage_ubuntu(ctx)? };

    copy_staging(ctx, &server, &staging)?;

    let setup = if dukovo {
        // A full path, as elevate runs the file from a folder of its own.
        format!("elevate sh \"$PWD/dukovo-update-server/dukovo/setup\" {}", deploy::quote(HOST))
    } else {
        format!("sudo sh dukovo-update-server/setup.sh {}", deploy::quote(HOST))
    };
    let asker = if dukovo { "elevate" } else { "sudo" };
    step(&format!("Setting up {HOST} on {}: {asker} asks for your password there", server.dest()));
    process::run(ctx, &mut server.ssh_terminal(&setup))?;

    keep_online_key(
        ctx,
        &server,
        &SERVER_ONLINE_KEYS,
        REPO,
        "sign a root that lists it with `./ob catalog root`",
    )?;
    keep_online_key(
        ctx,
        &server,
        &crate::release::SERVER_ONLINE_KEYS,
        crate::release::REPO,
        "the release keys' next root names it, as releases/README.md says",
    )
}

/// Copies the folder `staging` to `dukovo-update-server` in the login's
/// home on the server, with scp, which every server with ssh has: no
/// rsync is needed.
///
/// # Errors
///
/// If the server cannot be reached or does not take the files.
pub fn copy_staging(ctx: &Ctx, server: &Server, staging: &Path) -> Result<()> {
    step(&format!("Copying the server's files to {}", server.dest()));
    process::run(ctx, &mut server.ssh("rm -rf dukovo-update-server"))?;
    process::run(ctx, &mut server.scp(staging, "dukovo-update-server"))
}

/// Makes the folder an Ubuntu server's setup runs from, `out/update-server`:
/// the files of tools/update-server/, and catalog-repo and system-release
/// built for this machine, as the server is a Linux of its own.
fn stage_ubuntu(ctx: &Ctx) -> Result<PathBuf> {
    let program = build(ctx, true)?;
    let system_release = crate::release::tool_for(ctx, true)?;
    let staging = fresh_staging(ctx)?;
    copy_files(&ctx.root.join("tools/update-server"), &staging)?;
    let copied = staging.join("catalog-repo");
    std::fs::copy(&program, &copied).context(|| format!("copying {}", program.display()))?;
    let copied = staging.join("system-release");
    std::fs::copy(&system_release, &copied)
        .context(|| format!("copying {}", system_release.display()))?;
    Ok(staging)
}

/// Makes the folder a Dukovo server's setup runs from, `out/update-server`:
/// the files of tools/update-server/ and of its `dukovo/`, and catalog-repo
/// built for Radix. Dukovo's image has system-release already, as one of
/// systools' commands, but not catalog-repo, which is a program of the
/// build machine's: building it here keeps the server from needing a
/// compiler.
///
/// # Errors
///
/// If catalog-repo cannot be built for Radix or the files cannot be copied.
pub fn stage_dukovo(ctx: &Ctx) -> Result<PathBuf> {
    let program = crate::userspace::std_program(ctx, "catalog-repo")?;
    let staging = fresh_staging(ctx)?;
    let source = ctx.root.join("tools/update-server");
    copy_files(&source, &staging)?;
    let own = staging.join("dukovo");
    std::fs::create_dir_all(&own).context(|| format!("making {}", own.display()))?;
    copy_files(&source.join("dukovo"), &own)?;
    let copied = staging.join("catalog-repo");
    std::fs::copy(&program, &copied).context(|| format!("copying {}", program.display()))?;
    Ok(staging)
}

/// An empty `out/update-server`.
fn fresh_staging(ctx: &Ctx) -> Result<PathBuf> {
    let staging = ctx.out.join("update-server");
    if staging.exists() {
        std::fs::remove_dir_all(&staging).context(|| format!("removing {}", staging.display()))?;
    }
    std::fs::create_dir_all(&staging).context(|| format!("making {}", staging.display()))?;
    Ok(staging)
}

/// Copies the files of `from`, not its folders, into `to`, with their
/// modes.
fn copy_files(from: &Path, to: &Path) -> Result<()> {
    for entry in std::fs::read_dir(from).context(|| format!("reading {}", from.display()))? {
        let entry = entry.context(|| format!("reading {}", from.display()))?;
        if entry.file_type().context(|| format!("reading {}", entry.path().display()))?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))
                .context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Keeps the public half of an online key the server made, at the first
/// of `server_paths` that is there, in `repo`/keys/online.json, or fails
/// if another is there; `then` says what the next root does with it.
fn keep_online_key(
    ctx: &Ctx,
    server: &Server,
    server_paths: &[&str; 2],
    repo: &str,
    then: &str,
) -> Result<()> {
    let [ubuntu, dukovo] = server_paths;
    let output = process::output(
        ctx,
        &mut server.ssh(&format!("cat {ubuntu} 2>/dev/null || cat {dukovo}")),
    )?;
    let path = ctx.root.join(repo).join("keys/online.json");
    match std::fs::read(&path) {
        Ok(kept) if kept == output.stdout => {
            println!("{repo}/keys/online.json is the server's online key.");
        }
        Ok(_) => bail!(
            "the server's online key is not {repo}/keys/online.json: the server was set up anew, \
             or the file was changed. A new root must list the server's key ({repo}/README.md \
             says how); it is {ubuntu} on an Ubuntu server and {dukovo} on a Dukovo one"
        ),
        Err(_) => {
            let keys = ctx.root.join(repo).join("keys");
            std::fs::create_dir_all(&keys).context(|| format!("making {}", keys.display()))?;
            std::fs::write(&path, &output.stdout)
                .context(|| format!("writing {}", path.display()))?;
            println!(
                "Wrote the server's online key to {repo}/keys/online.json: commit it; {then}."
            );
        }
    }
    Ok(())
}

/// `ob catalog deploy`: copies the catalog's keys and metadata and the
/// signed bundles to the server, which publishes them with its online key
/// and says whether that worked; then reads them back over https.
fn deploy(ctx: &Ctx) -> Result<()> {
    let repo = ctx.root.join(REPO);
    if !repo.join("metadata/root.json").is_file() {
        bail!("catalog/ has no root yet: sign one with `./ob catalog root` first");
    }
    publish_to(ctx, &Server::from_environment(), &repo, &ctx.out.join("catalog/store"))?;
    check(ctx, URL)
}

/// Copies the catalog repository `repo` and the bundles and Python
/// packages of `store` to `server` and has it publish them: [`deploy`] copies this tree's, and
/// the boot tests those of a catalog of their own.
///
/// # Errors
///
/// If the server does not take them or could not publish them.
pub fn publish_to(ctx: &Ctx, server: &Server, repo: &Path, store: &Path) -> Result<()> {
    step(&format!("Copying the catalog to {}", server.dest()));
    deploy::replace(
        ctx,
        server,
        repo,
        &["keys", "metadata"],
        INCOMING,
        &format!("{INCOMING}/catalog"),
    )?;
    let bundles = store.join("bundles");
    if bundles.is_dir() {
        // Bundles are never taken away from the server's store: a target
        // a client was told of stays there to be fetched.
        deploy::add_missing(
            ctx,
            server,
            &bundles,
            deploy::is_bundle_name,
            INCOMING,
            &format!("{INCOMING}/store/bundles"),
            &[SERVED_BUNDLES],
        )?;
    }
    // The Python packages, on the same terms (ADR 0916).
    let python = store.join("python");
    for (from, is_name, into, served) in [
        (python.clone(), deploy::is_wheel_name as fn(&str) -> bool, "store/python", SERVED_WHEELS),
        (python.join("sources"), deploy::is_source_name, "store/python/sources", SERVED_SOURCES),
    ] {
        if from.is_dir() {
            let into = format!("{INCOMING}/{into}");
            deploy::add_missing(ctx, server, &from, is_name, INCOMING, &into, &[served])?;
        }
    }
    deploy::publish(
        ctx,
        server,
        INCOMING,
        PUBLISH_WAIT_SECONDS,
        "catalog",
        "dukovo-catalog-publish",
    )
}

/// Makes a catalog signed with throwaway keys, for a boot test, in
/// `out/test/catalog`: `site/`, laid out as the update server serves it,
/// listing `bundles`, and `root.json`, its first root (ADR 0383). With
/// `advisories`, OSV advisories as JSON, it also lists the bundles' known
/// flaws, as the update server does each day (ADR 0389). With `paused`,
/// a bundle's ID, a version of it and a reason, it also signs the
/// rollouts of the releases `begun`, each `ID/VERSION`, with the waves
/// just begun, and the waves of that one held, as the server's plan would
/// be after `ob catalog rollout pause` (ADR 0544). A release the first
/// rollouts list without a plan has every wave open, so those are planned
/// before the first are signed. A bundle whose ID is one of `verified` is
/// listed as one whose publisher the catalog vouches for (ADR 0592).
pub fn test_site(
    ctx: &Ctx,
    bundles: &[PathBuf],
    advisories: Option<&str>,
    paused: Option<(&str, &str, &str)>,
    begun: &[String],
    verified: &[&str],
) -> Result<PathBuf> {
    let dir = ctx.out.join("test/catalog");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).context(|| format!("removing {}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).context(|| format!("making {}", dir.display()))?;
    let program = build(ctx, false)?;
    step("Signing a test catalog with throwaway keys");
    let (repo, store, site) = (dir.join("repo"), dir.join("store"), dir.join("site"));
    let (test_key, online_key) = (dir.join("test.key"), dir.join("online.key"));
    let run = |args: &[&std::ffi::OsStr]| {
        let mut cmd = Command::new(&program);
        cmd.arg("--repo").arg(&repo).args(args);
        process::output(ctx, &mut cmd).map(drop)
    };
    let os = |text: &'static str| std::ffi::OsStr::new(text);
    run(&[os("key"), os("new"), test_key.as_os_str(), os("test"), os("root"), os("targets")])?;
    run(&[os("key"), os("new"), online_key.as_os_str(), os("online")])?;
    run(&[os("root"), os("--key"), test_key.as_os_str()])?;
    let mut sign = vec![os("sign"), os("--yes"), os("--key"), test_key.as_os_str()];
    sign.extend([os("--store"), store.as_os_str()]);
    for id in verified {
        sign.extend([os("--verified"), std::ffi::OsStr::new(id)]);
    }
    sign.extend(bundles.iter().map(|b| b.as_os_str()));
    run(&sign)?;
    let plan = dir.join("rollout.json");
    if paused.is_some() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let releases: serde_json::Map<String, serde_json::Value> = begun
            .iter()
            .map(|release| (release.clone(), serde_json::json!({ "released": now, "open": 0 })))
            .collect();
        let text = serde_json::json!({ "releases": releases }).to_string();
        std::fs::write(&plan, text).context(|| format!("writing {}", plan.display()))?;
    }
    let mut publish = vec![
        os("publish"),
        os("--key"),
        online_key.as_os_str(),
        os("--store"),
        store.as_os_str(),
        os("--out"),
        site.as_os_str(),
    ];
    if paused.is_some() {
        publish.extend([os("--plan"), plan.as_os_str()]);
    }
    run(&publish)?;
    if let Some((id, version, reason)) = paused {
        let word = std::ffi::OsStr::new;
        run(&[
            os("rollout"),
            os("--key"),
            online_key.as_os_str(),
            os("--store"),
            store.as_os_str(),
            os("--out"),
            site.as_os_str(),
            os("--plan"),
            plan.as_os_str(),
            os("pause"),
            word(id),
            word(version),
            word(reason),
        ])?;
    }
    if let Some(advisories) = advisories {
        let file = dir.join("advisories.json");
        std::fs::write(&file, advisories).context(|| format!("writing {}", file.display()))?;
        run(&[
            os("flaws"),
            os("--key"),
            online_key.as_os_str(),
            os("--store"),
            store.as_os_str(),
            os("--out"),
            site.as_os_str(),
            file.as_os_str(),
        ])?;
    }
    let root = dir.join("root.json");
    std::fs::copy(repo.join("metadata/1.root.json"), &root)
        .context(|| format!("writing {}", root.display()))?;
    Ok(dir)
}

/// Withdraws a version in the test catalog `test_site` made, as
/// `ob catalog withdraw` does for the real one (ADR 0593): the targets
/// are signed again with the test key, with `version` of `id`, the
/// target's full ID, withdrawn as `kind`, `broken` or `malicious`, for
/// `reason`; then the site is published again, so that a machine that
/// reads it sees the new targets. The rollout plan `test_site` kept, if
/// it made one, is signed again as it was.
pub fn test_withdraw(ctx: &Ctx, id: &str, version: &str, kind: &str, reason: &str) -> Result<()> {
    let dir = ctx.out.join("test/catalog");
    let program = build(ctx, false)?;
    step(&format!("Withdrawing {id} {version} in the test catalog"));
    let (repo, store, site) = (dir.join("repo"), dir.join("store"), dir.join("site"));
    let (test_key, online_key, plan) =
        (dir.join("test.key"), dir.join("online.key"), dir.join("rollout.json"));
    let run = |args: &[&std::ffi::OsStr]| {
        let mut cmd = Command::new(&program);
        cmd.arg("--repo").arg(&repo).args(args);
        process::output(ctx, &mut cmd).map(drop)
    };
    let word = std::ffi::OsStr::new;
    run(&[
        word("withdraw"),
        word("--yes"),
        word("--key"),
        test_key.as_os_str(),
        word("--store"),
        store.as_os_str(),
        word("--id"),
        word(id),
        word("--version"),
        word(version),
        word("--kind"),
        word(kind),
        word("--reason"),
        word(reason),
    ])?;
    let mut publish = vec![
        word("publish"),
        word("--key"),
        online_key.as_os_str(),
        word("--store"),
        store.as_os_str(),
        word("--out"),
        site.as_os_str(),
    ];
    if plan.exists() {
        publish.extend([word("--plan"), plan.as_os_str()]);
    }
    run(&publish)
}

/// Makes an online key as the update server's setup does, for a boot
/// test that brings keys to a server as a move does: `catalog.key`, the
/// secret half, and `catalog.json`, the public half, in `dir`, which is
/// made new.
///
/// # Errors
///
/// If catalog-repo cannot be built or run, or the files cannot be written.
pub fn test_online_key(ctx: &Ctx, dir: &Path) -> Result<(PathBuf, PathBuf)> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).context(|| format!("removing {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).context(|| format!("making {}", dir.display()))?;
    let program = build(ctx, false)?;
    let (secret, public) = (dir.join("catalog.key"), dir.join("catalog.json"));
    let mut cmd = Command::new(program);
    cmd.arg("--repo").arg(dir.join("new")).args(["key", "new"]).arg(&secret);
    cmd.args(["online", "snapshot", "timestamp"]);
    process::output(ctx, &mut cmd)?;
    std::fs::copy(dir.join("new/keys/online.json"), &public)
        .context(|| format!("writing {}", public.display()))?;
    Ok((secret, public))
}

/// Makes a catalog repository for a boot test that deploys it to an
/// update server of its own, in `dir`: `repo/`, whose keys and metadata
/// throwaway keys signed and whose root names the server's online key,
/// the public half of which is the file `online`, and `store/`, which
/// holds `bundles` as signed. Nothing is published: the server does that
/// with its own key, as it does for [`deploy`]. The repository and the
/// store.
///
/// # Errors
///
/// If catalog-repo cannot be built or run, or the files cannot be written.
pub fn test_repo(
    ctx: &Ctx,
    dir: &Path,
    bundles: &[PathBuf],
    online: &Path,
) -> Result<(PathBuf, PathBuf)> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).context(|| format!("removing {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).context(|| format!("making {}", dir.display()))?;
    let program = build(ctx, false)?;
    step("Signing a test catalog for the update server");
    let (repo, store, test_key) = (dir.join("repo"), dir.join("store"), dir.join("test.key"));
    let run = |args: &[&std::ffi::OsStr]| {
        let mut cmd = Command::new(&program);
        cmd.arg("--repo").arg(&repo).args(args);
        process::output(ctx, &mut cmd).map(drop)
    };
    let os = |text: &'static str| std::ffi::OsStr::new(text);
    run(&[os("key"), os("new"), test_key.as_os_str(), os("test"), os("root"), os("targets")])?;
    // The root lists the server's key where `key new online` would have
    // put one.
    let keys = repo.join("keys/online.json");
    std::fs::copy(online, &keys).context(|| format!("copying {}", online.display()))?;
    run(&[os("root"), os("--key"), test_key.as_os_str()])?;
    let mut sign = vec![os("sign"), os("--yes"), os("--key"), test_key.as_os_str()];
    sign.extend([os("--store"), store.as_os_str()]);
    sign.extend(bundles.iter().map(|b| b.as_os_str()));
    run(&sign)?;
    Ok((repo, store))
}

/// Runs `catalog-repo check` for the catalog in `repo`, built for this
/// machine, against `url`, as a client reads it from the repository's first
/// root, and gives what it said.
///
/// # Errors
///
/// If catalog-repo cannot be built, or the client refuses what `url`
/// serves.
pub fn check_test_repo(ctx: &Ctx, repo: &Path, url: &str) -> Result<String> {
    let program = build(ctx, false)?;
    let mut cmd = Command::new(program);
    cmd.arg("--repo").arg(repo).args(["check", url]);
    let output = process::output(ctx, &mut cmd)?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `ob catalog check`: reads the catalog `url` serves as a client would,
/// from catalog/'s first root, and fetches every bundle.
fn check(ctx: &Ctx, url: &str) -> Result<()> {
    let mut cmd = catalog_repo(ctx)?;
    cmd.args(["check", url]);
    process::run(ctx, &mut cmd)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn sign_packs_the_ports_unless_its_bundles_are_given_or_pinned() {
        assert!(packs_first(&words("sign")));
        assert!(packs_first(&words("sign --preview /x/out/catalog/plan.json")));
        assert!(!packs_first(&words("sign out/a-1.dkv")));
        assert!(!packs_first(&words("sign --renew --preview /p")));
        assert!(!packs_first(&words("sign --expect 0123")));
    }

    #[test]
    fn obs_preview_writes_the_plan_in_out() {
        let ctx = Ctx {
            root: "/src".into(),
            out: "/src/out".into(),
            target: "/src/target".into(),
            config: crate::config::Config::default(),
            verbose: false,
        };
        assert_eq!(
            with_plan_path(&ctx, words("sign --renew --preview")),
            words("sign --renew --preview /src/out/catalog/plan.json")
        );
        assert_eq!(with_plan_path(&ctx, words("sign --yes")), words("sign --yes"));
    }

    #[test]
    fn next_builds_are_taken_out_of_the_words_and_checked() {
        let (rest, next) = next_builds(
            words("sign --preview --next-build a.b --next-build c.d --rebuild-reason")
                .into_iter()
                .chain(["  Linked with the C library fix ".to_string()])
                .collect(),
        )
        .unwrap();
        assert_eq!(rest, words("sign --preview"));
        let next = next.unwrap();
        assert_eq!(next.ids, ["a.b", "c.d"]);
        assert_eq!(next.reason, "Linked with the C library fix");
        let (rest, next) = next_builds(words("sign --yes")).unwrap();
        assert_eq!((rest, next.is_none()), (words("sign --yes"), true));
        let refused = |text: &str| next_builds(words(text)).err().unwrap().to_string();
        assert!(refused("sign --next-build a.b").contains("--rebuild-reason TEXT"));
        assert!(refused("sign --rebuild-reason why").contains("goes with --next-build"));
        assert!(refused("sign --next-build --yes").contains("needs the ID"));
        assert!(
            refused("sign --next-build a.b --next-build a.b --rebuild-reason why")
                .contains("given twice")
        );
        for pinned in ["sign --expect 0123", "sign --renew", "sign out/a-1.dkv"] {
            let text = format!("{pinned} --next-build a.b --rebuild-reason why");
            assert!(refused(&text).contains("goes with a plain sign or --preview"), "{pinned}");
        }
        let long = format!("sign --next-build a.b --rebuild-reason {}", "x".repeat(201));
        assert!(refused(&long).contains("at most 200 bytes"));
        let empty = words("sign --next-build a.b --rebuild-reason").into_iter().chain([" ".into()]);
        assert!(next_builds(empty.collect()).unwrap_err().to_string().contains("is empty"));
    }

    #[test]
    fn the_newest_build_counts_withdrawn_ones_and_no_other_version() {
        let targets = serde_json::json!({"signed": {"targets": {
            "bundles/rg-15.2.0.dkv": {"custom": {"id": "rg", "version": "15.2.0"}},
            "bundles/rg-15.2.0_2.dkv": {"custom": {"id": "rg", "version": "15.2.0_2",
                "withdrawn": {"kind": "broken", "reason": "it crashes", "since": 1}}},
            "bundles/rg-15.2.1_5.dkv": {"custom": {"id": "rg", "version": "15.2.1_5"}},
            "bundles/bat-15.2.0_7.dkv": {"custom": {"id": "bat", "version": "15.2.0_7"}},
        }}});
        assert_eq!(newest_build(&targets, "rg", "15.2.0"), Some(2));
        assert_eq!(newest_build(&targets, "rg", "15.2.1"), Some(5));
        assert_eq!(newest_build(&targets, "rg", "15.3.0"), None);
        assert_eq!(newest_build(&targets, "bat", "15.2.0"), Some(7));
    }

    #[test]
    fn the_newest_build_counts_the_lines_of_the_id_whose_files_share_names() {
        let targets = serde_json::json!({"signed": {"targets": {
            "bundles/py-3.15.2.dkv": {"custom": {"id": "py", "version": "3.15.2"}},
            "bundles/py-3.15.2_3.dkv": {"custom": {"id": "py", "version": "3.15.2_3"}},
            "bundles/py-3.12.16_2.dkv": {"custom": {"id": "py@3.12", "version": "3.12.16_2"}},
            "bundles/pyx-3.15.2_9.dkv": {"custom": {"id": "pyx", "version": "3.15.2_9"}},
        }}});
        // The line 3.15's first build of a version the ID was listed with
        // follows the ID's builds, whose file names it would take.
        assert_eq!(newest_build(&targets, "py", "3.15.2"), Some(3));
        assert_eq!(newest_build(&targets, "py", "3.12.16"), Some(2));
        assert_eq!(newest_build(&targets, "pyx", "3.12.16"), None);
    }

    /// Runs the server's publish.sh on a server laid out in `dir`, with a
    /// catalog-repo that succeeds when `publishes`, and gives whether the
    /// run published and the `result` it wrote.
    fn publish_on(dir: &Path, publishes: bool) -> (bool, String) {
        let (home, incoming, site) = (dir.join("home"), dir.join("incoming"), dir.join("site"));
        let program = dir.join("catalog-repo");
        std::fs::write(incoming.join("ready"), "").unwrap();
        let script = if publishes { "exit 0" } else { "echo refused; exit 1" };
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let publish =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/update-server/publish.sh");
        let status = Command::new("sh")
            .arg(publish)
            .env("DUKOVO_CATALOG_HOME", &home)
            .env("DUKOVO_CATALOG_INCOMING", &incoming)
            .env("DUKOVO_CATALOG_SITE", &site)
            .env("DUKOVO_CATALOG_PROGRAM", &program)
            .env("DUKOVO_LOCK", dir.join("lock"))
            .output()
            .unwrap()
            .status;
        (status.success(), std::fs::read_to_string(incoming.join("result")).unwrap())
    }

    #[test]
    fn a_publish_the_server_refuses_takes_back_the_files_it_added() {
        let dir = std::env::temp_dir().join(format!("ob-publish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (home, incoming, site) = (dir.join("home"), dir.join("incoming"), dir.join("site"));
        for folder in [
            home.join("store/bundles"),
            home.join("repo/metadata"),
            incoming.join("catalog/metadata"),
            incoming.join("store/bundles"),
            site.join("catalog.served"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for (path, text) in [
            (home.join("online.key"), "key"),
            (home.join("online.json"), "{}"),
            (home.join("store/bundles/a-1.0.0.dkv"), "published"),
            (incoming.join("catalog/metadata/targets.json"), "{}"),
            (incoming.join("store/bundles/a-1.0.0.dkv"), "other bytes"),
            (incoming.join("store/bundles/b-1.0.0.dkv"), "new"),
        ] {
            std::fs::write(path, text).unwrap();
        }
        std::os::unix::fs::symlink("catalog.served", site.join("catalog")).unwrap();
        let read = |path: &Path| std::fs::read_to_string(path).ok();

        let (published, result) = publish_on(&dir, false);
        assert!(!published, "{result}");
        assert!(result.starts_with("failed\nrefused\n"), "{result}");
        assert!(result.contains("out of the store again (1)"), "{result}");
        assert_eq!(read(&home.join("store/bundles/b-1.0.0.dkv")), None);
        // The deploy's copy goes too, or the next deploy would count the
        // file as the server's and not send the bytes it signed.
        assert_eq!(read(&incoming.join("store/bundles/b-1.0.0.dkv")), None);
        assert_eq!(read(&home.join("store/bundles/a-1.0.0.dkv")).as_deref(), Some("published"));
        assert!(!home.join("store.added").exists());

        std::fs::write(incoming.join("store/bundles/b-1.0.0.dkv"), "new").unwrap();
        let (published, result) = publish_on(&dir, true);
        assert!(published, "{result}");
        assert_eq!(read(&home.join("store/bundles/b-1.0.0.dkv")).as_deref(), Some("new"));
        assert_eq!(read(&home.join("store/bundles/a-1.0.0.dkv")).as_deref(), Some("published"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_checkout_behind_the_server_signs_nothing() {
        let v = |root, targets| Versions { root, targets };
        assert!(behind(v(1, 3), v(1, 3)).is_ok());
        assert!(behind(v(1, 4), v(1, 3)).is_ok(), "signed here, not deployed yet");
        let err = behind(v(1, 3), v(1, 5)).unwrap_err().to_string();
        assert!(err.contains("serves targets version 5 and catalog/ has 3"), "{err}");
        assert!(err.contains("pull main first"), "{err}");
        assert!(behind(v(1, 3), v(2, 3)).is_err());
    }

    #[test]
    fn versions_are_read_from_the_metadata_files() {
        let root = br#"{"signed":{"version":2}}"#;
        let targets = br#"{"signed":{"version":7}}"#;
        assert_eq!(
            Versions::of(Some(root), Some(targets)).unwrap(),
            Versions { root: 2, targets: 7 }
        );
        assert_eq!(Versions::of(None, None).unwrap(), Versions { root: 0, targets: 0 });
        assert!(Versions::of(Some(b"{}"), None).is_err());
    }
}
