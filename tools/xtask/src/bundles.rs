// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's bundles of ports (ADR 0370): a port whose recipe has a
//! `[bundle]` table installs into `$PORT_BUNDLE` instead of the sysroot,
//! and nothing of it reaches the image. ob gives that folder its
//! manifest, its SBOM and its licenses, signs it and packs it into
//! `out/bundles/<id>-<version>.dkv`, with the same code bundle(1) packs
//! with on Dukovo (the dkv crate, ADR 0222).
//!
//! The key that signs them is the build's: `out/bundles/build.key`, made
//! once, or the minisign secret key the file in `OB_BUNDLE_KEY` holds.
//! Dukovo trusts neither until someone says so; the catalog signs what it
//! publishes with its own keys (13e). `ob clean` keeps the build's key
//! (ADR 0925): a computer binds an app's ID to the key of its first
//! install, so a new key would leave every app installed from this
//! checkout unable to update.
//!
//! Before it packs one, ob checks that ld.so will find every library its
//! programs and libraries need ([`libraries`], ADR 0900), and holds what
//! an app offers AI clients to its rules ([`actions`], ADR 1044). The
//! bundle of an app that is a project of its own is made from the project
//! ([`project`], ADR 1320).

pub(crate) mod actions;
mod libraries;
pub(crate) mod project;
pub(crate) mod system;

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use dkv::minisign::SecretKey;

use crate::ports::{BundleRecipe, Port, Ports};
use crate::process::{self, step};
use crate::{Context, Ctx, Error, Result};

/// Where ob packs bundles, beneath `out/`.
const DIR: &str = "bundles";

/// The environment variable that names the file of the key to sign with.
pub const KEY_VARIABLE: &str = "OB_BUNDLE_KEY";

/// The lowest Dukovo release the bundles run on: the one they were built
/// for.
const REQUIRES_OS: &str = "0.12";

/// The lowest release that reads what a service needs and when it is
/// ready (ADR 0470), what an app offers AI clients (ADR 1044), and the
/// fonts a bundle brings (ADR 1313): a bundle that says so requires it.
const REQUIRES_OS_GRAPH: &str = "1.0";

/// The keys of a bundle's service that only [`REQUIRES_OS_GRAPH`] reads.
const GRAPH_KEYS: [&str; 8] =
    ["requires", "wants", "after", "give_up_after", "ready", "sockets", "stop", "backup"];

/// The folder a bundle's port installs into, `$PORT_BUNDLE`: beside the
/// port's stamp, in `out/ports/<name>/bundle`, so that a cache keeps or
/// loses both together. Under target/, CI's Cargo cache brought back
/// part of it, and a bundle was packed without its program.
pub fn staging(ctx: &Ctx, name: &str) -> PathBuf {
    crate::ports::info_dir(ctx, name).join("bundle")
}

/// Where the `.dkv` files are.
pub fn dir(ctx: &Ctx) -> PathBuf {
    ctx.out.join(DIR)
}

/// The `.dkv` file of the bundle `id` at `version`.
fn file(ctx: &Ctx, id: &str, version: &str) -> PathBuf {
    dir(ctx).join(format!("{id}-{version}.{}", dkv::EXTENSION))
}

/// The extension of the file beside a bundle packed as a version's next
/// build that says why it was built again: catalog-repo's
/// `REASON_EXTENSION`, which signs its line into the target (ADR 0595).
const REASON_EXTENSION: &str = "reason";

/// Packs the bundle of every port that is one, and returns their files.
pub fn pack_all(ctx: &Ctx, ports: &Ports) -> Result<Vec<PathBuf>> {
    let bundles: Vec<&Port> = ports.ports.iter().filter(|p| p.recipe.bundle.is_some()).collect();
    if bundles.is_empty() {
        return Ok(Vec::new());
    }
    let key = signing_key(ctx)?;
    // Each bundle is packed from a folder of its own into a file of its
    // own, so as many are packed at once as there are CPUs: one after
    // another, they took three and a half minutes on CI, most of it Go's,
    // PHP's and PostgreSQL's. The first failure, in the ports' order, is
    // the one reported.
    process::at_once(&bundles, |port| pack(ctx, ports, port, &key, &port.recipe.version))
        .into_iter()
        .collect()
}

/// Packs each of `builds` as the next build of a version the catalog
/// lists (ADR 0595), from what its port installed, with `reason`, why it
/// was built again, in the file beside it that catalog-repo reads.
pub fn pack_next_builds(
    ctx: &Ctx,
    ports: &Ports,
    builds: &[crate::catalog::NextBuild],
    reason: &str,
) -> Result<()> {
    if builds.is_empty() {
        return Ok(());
    }
    let key = signing_key(ctx)?;
    for build in builds {
        let Some(port) = ports
            .ports
            .iter()
            .find(|p| p.recipe.bundle.as_ref().is_some_and(|b| b.key() == build.id))
        else {
            return Err(Error::new(format!("no port packs {}", build.id)));
        };
        let packed = pack(ctx, ports, port, &key, &build.version)?;
        let note = packed.with_extension(REASON_EXTENSION);
        std::fs::write(&note, format!("{reason}\n"))
            .context(|| format!("writing {}", note.display()))?;
    }
    Ok(())
}

/// The Linux base's bundle (ADR 0625): the libraries of Linux programs,
/// which a Linux view shows as /usr.
const LINUX_BASE: &str = "org.dukovo.linux-base";

/// Packs `port`'s bundle as `version`: a copy of what its build.sh
/// installed, with its manifest, SBOM and licenses, signed by `key`. The
/// files of its other versions in `out/bundles` go, with their reasons,
/// so that only the one packed last is signed.
fn pack(ctx: &Ctx, ports: &Ports, port: &Port, key: &SecretKey, version: &str) -> Result<PathBuf> {
    let recipe = &port.recipe;
    let spec = recipe.bundle.as_ref().expect("a bundle's port");
    let built = staging(ctx, &recipe.name);
    for command in spec.commands.iter().chain(&spec.programs) {
        if !built.join("bin").join(command).is_file() {
            return Err(Error::new(format!(
                "port {}: {} has no bin/{command} to pack",
                recipe.name,
                ctx.display(&built)
            ))
            .hint(format!("build it again with `./ob ports --rebuild {}`", recipe.name)));
        }
    }
    for (alias, program) in &spec.aliases {
        if !spec.commands.iter().chain(&spec.programs).any(|p| p == program) {
            return Err(Error::new(format!(
                "port {}: its command {alias} runs {program:?}, which is none of its commands \
                 or programs",
                recipe.name
            )));
        }
    }
    let folder = ctx.target.join("ports/packing").join(&recipe.name);
    if folder.exists() {
        std::fs::remove_dir_all(&folder).context(|| format!("removing {}", folder.display()))?;
    }
    process::create_dir(folder.parent().expect("the folder has a parent"))?;
    // What an app that is a project of its own says of itself.
    let own = match &spec.app {
        Some(app) => Some(project::make(ctx, port, app, (&built, &folder), version)?),
        None => {
            crate::ports::copy_tree(ctx, &built, &folder)?;
            None
        }
    };
    // A bundle's programs run as Linux programs unless they say they are
    // Dukovo's (ADR 0610), and a Linux bundle's must be Linux's (ADR 0625).
    // A Linux bundle's libraries are found by Linux's ld.so, in its view's
    // /usr, so only a Dukovo bundle's are checked against Dukovo's
    // (ADR 0900). The Linux base has no programs, so no runtime, but its
    // files are that /usr: Linux's, as a Linux bundle's are.
    let what = format!("the bundle of port {}", recipe.name);
    if spec.is_linux() || spec.id == LINUX_BASE {
        crate::personality::check_linux_folder(&what, &folder)?;
    } else {
        crate::personality::check_folder(&what, &folder)?;
        check_libraries(ports, port, &folder)?;
    }
    let manifest = match own {
        Some(manifest) => manifest,
        None => with_actions(spec, &folder, manifest(port, version))?,
    };
    // The reader bundle(1) installs with must take it.
    dkv::signed::parse_manifest(manifest.as_bytes())
        .map_err(|why| Error::new(format!("port {}: its bundle's {why}", recipe.name)))?;
    std::fs::write(folder.join(dkv::MANIFEST), &manifest)
        .context(|| format!("writing {}", folder.join(dkv::MANIFEST).display()))?;
    let time = crate::image::source_date_epoch(ctx).and_then(|t| t.parse().ok()).unwrap_or(0);
    crate::licenses::bundle(ctx, ports, port, &folder, time)?;
    let created = crate::licenses::rfc3339(time);
    dkv::signed::sign_folder(&folder, key, time, &created)
        .map_err(|why| Error::new(format!("signing the bundle of port {}: {why}", recipe.name)))?;
    let out = file(ctx, &spec.id, version);
    process::create_dir(&dir(ctx))?;
    let partial = out.with_extension("dkv.partial");
    let mut writer = std::io::BufWriter::new(
        std::fs::File::create(&partial).context(|| format!("writing {}", partial.display()))?,
    );
    let checked = dkv::signed::pack(&folder, &mut writer)
        .map_err(|why| Error::new(format!("packing the bundle of port {}: {why}", recipe.name)))?;
    std::io::Write::flush(&mut writer).context(|| format!("writing {}", partial.display()))?;
    drop(writer);
    std::fs::rename(&partial, &out).context(|| format!("writing {}", out.display()))?;
    remove_other_versions(&dir(ctx), &spec.id, spec.line.as_deref(), &out)?;
    step(&format!(
        "Packed {} {version} into {}: {} files, signed by {}",
        spec.id,
        ctx.display(&out),
        checked.files,
        checked.key.encoded()
    ));
    Ok(out)
}

/// The bundle's `manifest` with what its app offers AI clients, when its
/// recipe says what the app is to them: made from the folder `commands` the
/// port installed into `folder`, which the bundle does not hold.
fn with_actions(spec: &BundleRecipe, folder: &Path, manifest: String) -> Result<String> {
    let Some(declared) = &spec.actions else { return Ok(manifest) };
    let programs = spec.commands.iter().chain(&spec.programs);
    let programs: Vec<PathBuf> = programs.map(|name| folder.join("bin").join(name)).collect();
    let manifest = actions::add(folder, &manifest, declared, &programs)?;
    let commands = folder.join(dkv::actions::COMMANDS);
    if commands.exists() {
        remove(&commands)?;
    }
    Ok(manifest)
}

/// Refuses `port`'s bundle, copied into `folder`, if ld.so would not
/// find a library one of its files needs (ADR 0900), or if a folder its
/// recipe names as test data is not one of the bundle's.
fn check_libraries(ports: &Ports, port: &Port, folder: &Path) -> Result<()> {
    let spec = port.recipe.bundle.as_ref().expect("a bundle's port");
    if let Some(data) = libraries::stray_test_data(folder, &spec.test_data) {
        return Err(Error::new(format!(
            "port {}: its test-data names {data:?}, which is no folder of its bundle",
            port.recipe.name
        )));
    }
    let system = libraries::system_libraries(ports);
    let missing = libraries::missing_in(folder, &spec.test_data, &system)?;
    if missing.is_empty() {
        return Ok(());
    }
    let mut message =
        format!("port {}: ld.so would not find what its bundle's files need:", port.recipe.name);
    for item in &missing {
        let _ = write!(message, "\n  {item}");
    }
    Err(Error::new(message).hint(
        "copy each library into the bundle, and link the file that needs it with a run path of \
         $ORIGIN or $ORIGIN/<folder> (ADR 0900)",
    ))
}

/// Removes from `dir` the files of bundle `id` but `kept`: `ID-V.dkv` for
/// any version `V`, of `line` when it has one, and each one's reason. A
/// name whose rest is no version, such as `org.nginx.nginx-extra-1.0.0.dkv`
/// beside `org.nginx.nginx`, is another bundle's and stays, as is another
/// line's version. A version packed before, left there, would be signed
/// with this one, and an earlier build's reason would be read as this
/// one's.
fn remove_other_versions(dir: &Path, id: &str, line: Option<&str>, kept: &Path) -> Result<()> {
    let entries = std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let entry = entry.context(|| format!("reading {}", dir.display()))?;
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        let Some(version) = name
            .strip_prefix(&format!("{id}-"))
            .and_then(|rest| {
                rest.strip_suffix(&format!(".{}", dkv::EXTENSION))
                    .or_else(|| rest.strip_suffix(&format!(".{REASON_EXTENSION}")))
            })
            .filter(|version| manifest::bundle::check_version(version).is_ok())
            .filter(|version| line.is_none_or(|line| in_line(version, line)))
        else {
            continue;
        };
        if path != kept {
            std::fs::remove_file(&path).context(|| format!("removing {}", path.display()))?;
            step(&format!("Removed {name}, {id} {version}, which this pack replaces"));
        }
    }
    Ok(())
}

/// Whether `version` is of `line`: it is the line's numbers, or starts
/// with them and a `.`, as manifest.json(5) has it.
fn in_line(version: &str, line: &str) -> bool {
    version.strip_prefix(line).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '_']))
}

/// A small bundle the boot tests make (ADR 0384): one program, a shell
/// script, and the permissions its manifest asks for, as JSON.
pub struct TestBundle {
    pub id: &'static str,
    pub version: &'static str,
    pub script: &'static str,
    pub permissions: &'static str,
    /// Its manifest's `services`, a JSON array's insides; empty for none.
    pub services: &'static str,
    /// Its manifest's `provides`, a JSON array's insides; empty for none.
    pub provides: &'static str,
    /// Its manifest's `line`, with `.NAME-version` as the file a project
    /// chooses it with (ADR 0387); empty for none.
    pub line: &'static str,
    /// The script of `NAMEpm`, a second command, which runs with your
    /// access and adds add-ons to the folder `NAME_HOME` names (ADR
    /// 0388); empty for none.
    pub add_ons: &'static str,
    /// Its manifest's `update.feed`, the address of its own feed, which
    /// the build key signs, `update.key` (ADR 0390); empty for none.
    pub feed: &'static str,
    /// Its manifest's `uses`, a JSON array's insides; empty for none.
    pub uses: &'static str,
    /// The name of a C test program of userspace/posix, built into the
    /// image's test programs, which is copied to `bin` beside the script
    /// (the script runs it); empty for none.
    pub posix: &'static str,
}

impl TestBundle {
    /// One with nothing in it, for the fields that a test leaves empty.
    pub const EMPTY: TestBundle = TestBundle {
        id: "",
        version: "",
        script: "",
        permissions: "{}",
        services: "",
        provides: "",
        line: "",
        add_ons: "",
        feed: "",
        uses: "",
        posix: "",
    };
}

/// The build key's public half, as `bundle key` prints one.
pub fn build_key(ctx: &Ctx) -> Result<String> {
    Ok(signing_key(ctx)?.public().encoded())
}

/// Packs `bundle` into out/test/bundles, signed by the build key, and
/// gives its file.
pub fn pack_test(ctx: &Ctx, bundle: &TestBundle) -> Result<PathBuf> {
    pack_test_signed(ctx, bundle, &signing_key(ctx)?, 0, None)
}

/// [`pack_test`] signed by `key` at the time `signed_at` (seconds since
/// 1970), with a `rollover` file of the given text beside the manifest
/// when there is one (ADR 0592): a bundle of another publisher's key, or
/// one that moved to a new key.
pub fn pack_test_signed(
    ctx: &Ctx,
    bundle: &TestBundle,
    key: &SecretKey,
    signed_at: i64,
    rollover: Option<&str>,
) -> Result<PathBuf> {
    let name = bundle.id.rsplit('.').next().unwrap_or(bundle.id);
    let folder = ctx.target.join("test-bundles").join(format!("{}-{}", bundle.id, bundle.version));
    if folder.exists() {
        std::fs::remove_dir_all(&folder).context(|| format!("removing {}", folder.display()))?;
    }
    process::create_dir(&folder.join("bin"))?;
    let manifest = manifest::bundle::template(bundle.id, name, "Dukovo tests", "MIT")
        .replace("\"version\": \"0.1.0\"", &format!("\"version\": \"{}\"", bundle.version))
        .replace("\"permissions\": {}", &format!("\"permissions\": {}", bundle.permissions));
    let manifest = if bundle.line.is_empty() {
        manifest
    } else {
        manifest.replace(
            "  \"permissions\":",
            &format!(
                "  \"line\": \"{}\",\n  \"line_files\": [\".{name}-version\"],\n  \"permissions\":",
                bundle.line
            ),
        )
    };
    let manifest = if bundle.add_ons.is_empty() {
        manifest
    } else {
        let quote = |text: &str| format!("\"{text}\"");
        let path = |program: &str| format!("{{ \"path\": {{ \"x86_64\": \"bin/{program}\" }} }}");
        let pm = format!("{name}pm");
        manifest
            .replace(
                &format!("    {}: {}\n  }},", quote(name), path(name)),
                &format!(
                    "    {}: {},\n    {}: {}\n  }},",
                    quote(name),
                    path(name),
                    quote(&pm),
                    path(&pm)
                ),
            )
            .replace(
                "\"runs_with\": \"sandbox\" }\n  ],",
                &format!(
                    "\"runs_with\": \"sandbox\" }},\n    {{ \"name\": {pm}, \"program\": {pm}, \
                     \"runs_with\": \"your-access\" }}\n  ],",
                    pm = quote(&pm)
                ),
            )
            .replace(
                "  \"permissions\":",
                &format!(
                    "  \"add_ons\": {{ \"variables\": [\"{}_HOME\"], \"commands\": \"bin\" }},\n  \
                     \"permissions\":",
                    name.to_uppercase()
                ),
            )
    };
    let manifest = if bundle.services.is_empty() {
        manifest
    } else {
        manifest.replace(
            "  \"permissions\":",
            &format!("  \"services\": [{}],\n  \"permissions\":", bundle.services),
        )
    };
    let manifest = if bundle.provides.is_empty() {
        manifest
    } else {
        manifest.replace(
            "  \"permissions\":",
            &format!("  \"provides\": [{}],\n  \"permissions\":", bundle.provides),
        )
    };
    let manifest = if bundle.uses.is_empty() {
        manifest
    } else {
        manifest.replace(
            "  \"permissions\":",
            &format!("  \"uses\": [{}],\n  \"permissions\":", bundle.uses),
        )
    };
    let manifest = if bundle.feed.is_empty() {
        manifest
    } else {
        manifest.replace(
            "  \"permissions\":",
            &format!(
                "  \"update\": {{ \"feed\": \"{}\", \"key\": \"{}\" }},\n  \"permissions\":",
                bundle.feed,
                key.public().encoded()
            ),
        )
    };
    dkv::signed::parse_manifest(manifest.as_bytes())
        .map_err(|why| Error::new(format!("test bundle {}: {why}", bundle.id)))?;
    std::fs::write(folder.join(dkv::MANIFEST), &manifest)
        .context(|| format!("writing {}", folder.join(dkv::MANIFEST).display()))?;
    let pm = format!("{name}pm");
    let programs = [(name, bundle.script), (pm.as_str(), bundle.add_ons)];
    for (program, script) in programs.into_iter().filter(|(_, script)| !script.is_empty()) {
        let program = folder.join("bin").join(program);
        std::fs::write(&program, script).context(|| format!("writing {}", program.display()))?;
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .context(|| format!("writing {}", program.display()))?;
    }
    if !bundle.posix.is_empty() {
        let built = ctx.out.join("sysroot").join(crate::userspace::POSIX_DIR).join(bundle.posix);
        let program = folder.join("bin").join(bundle.posix);
        std::fs::copy(&built, &program)
            .map_err(|why| Error::new(format!("copying {}: {why}", built.display())))?;
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .context(|| format!("writing {}", program.display()))?;
    }
    if let Some(text) = rollover {
        let file = folder.join(dkv::rollover::FILE);
        std::fs::write(&file, text).context(|| format!("writing {}", file.display()))?;
    }
    dkv::signed::sign_folder(&folder, key, signed_at, &crate::licenses::rfc3339(signed_at))
        .map_err(|why| Error::new(format!("signing test bundle {}: {why}", bundle.id)))?;
    let dir = ctx.out.join("test/bundles");
    process::create_dir(&dir)?;
    let out = dir.join(format!("{}-{}.{}", bundle.id, bundle.version, dkv::EXTENSION));
    let mut writer = std::io::BufWriter::new(
        std::fs::File::create(&out).context(|| format!("writing {}", out.display()))?,
    );
    dkv::signed::pack(&folder, &mut writer)
        .map_err(|why| Error::new(format!("packing test bundle {}: {why}", bundle.id)))?;
    std::io::Write::flush(&mut writer).context(|| format!("writing {}", out.display()))?;
    Ok(out)
}

/// Signs the folder `folder` of an app's bundle with the build key, as the
/// bundle `id` at `version`, and packs it into `out/apps`, which `ob app`
/// puts on a disk. The key is the build's, so that an app built again
/// stays the one the computer bound to its ID.
pub fn pack_app(ctx: &Ctx, folder: &Path, id: &str, version: &str) -> Result<PathBuf> {
    let key = signing_key(ctx)?;
    let signed_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .unwrap_or_default();
    dkv::signed::sign_folder(folder, &key, signed_at, &crate::licenses::rfc3339(signed_at))
        .map_err(|why| Error::new(format!("signing {id}: {why}")))?;
    let dir = ctx.out.join("apps");
    process::create_dir(&dir)?;
    let out = dir.join(format!("{id}-{version}.{}", dkv::EXTENSION));
    let mut writer = std::io::BufWriter::new(
        std::fs::File::create(&out).context(|| format!("writing {}", out.display()))?,
    );
    dkv::signed::pack(folder, &mut writer)
        .map_err(|why| Error::new(format!("packing {id}: {why}")))?;
    std::io::Write::flush(&mut writer).context(|| format!("writing {}", out.display()))?;
    Ok(out)
}

/// Signs the update feed in `folder` with the build key, adding `files`,
/// with `bundle feed` of this machine's build of systools (ADR 0390).
pub fn sign_test_feed(ctx: &Ctx, folder: &Path, files: &[PathBuf]) -> Result<()> {
    signing_key(ctx)?;
    let key =
        std::env::var_os(KEY_VARIABLE).map_or_else(|| dir(ctx).join("build.key"), PathBuf::from);
    let mut build = crate::userspace::host_cargo_of(ctx, "build", &["systools"])?;
    build.args(["--bin", "systools"]);
    process::run(ctx, &mut build)?;
    let program = ctx.target.join("programs-host/debug/systools");
    let mut cmd = std::process::Command::new(program);
    cmd.args(["bundle", "feed"]).arg(folder).args(files).arg("--key").arg(key);
    process::output(ctx, &mut cmd).map(drop)
}

/// The manifest of `port`'s bundle at `version` (manifest.json(5)): its
/// identity from the recipe, a program for each command, run with the access of
/// whoever runs it, as command-line tools are, and each alias a command
/// that runs another program by its own name.
pub fn manifest(port: &Port, version: &str) -> String {
    let recipe = &port.recipe;
    let spec = recipe.bundle.as_ref().expect("a bundle's port");
    let mut o = String::new();
    let _ = writeln!(o, "{{");
    // Version 2 whether or not the bundle uses what version 2 adds: these
    // programs need the system they were built with, and 1.0.0-alpha.1,
    // which reads version 1 only, then keeps the version it has and says
    // to update Dukovo (ADR 1349).
    let _ = writeln!(o, "  \"manifest_version\": 2,");
    let _ = writeln!(o, "  \"id\": {},", json(&spec.id));
    if let Some(short) = &spec.short_name {
        let _ = writeln!(o, "  \"short_name\": {},", json(short));
    }
    let _ = writeln!(o, "  \"name\": {},", json(&spec.name));
    let _ = writeln!(o, "  \"version\": {},", json(version));
    if let Some(line) = &spec.line {
        let _ = writeln!(o, "  \"line\": {},", json(line));
    }
    if !spec.line_files.is_empty() {
        let files: Vec<String> = spec.line_files.iter().map(|file| json(file)).collect();
        let _ = writeln!(o, "  \"line_files\": [{}],", files.join(", "));
    }
    if let Some(add_ons) = &spec.add_ons {
        let _ = writeln!(o, "  \"add_ons\": {},", table_json(add_ons));
    }
    let _ = writeln!(o, "  \"summary\": {},", json(&sentence(&recipe.summary)));
    if let Some(description) = &spec.description {
        let _ = writeln!(o, "  \"description\": {},", json(description));
    }
    let _ = writeln!(o, "  \"publisher\": {{ \"name\": \"Dukovo catalog\" }},");
    let _ = writeln!(o, "  \"license\": {},", json(&recipe.license));
    let _ = writeln!(o, "  \"homepage\": {},", json(&recipe.homepage));
    let _ = writeln!(o, "  \"source\": {},", json(&source_url(port)));
    let graph = spec.services.iter().any(|service| {
        GRAPH_KEYS.iter().any(|key| service.contains_key(*key))
            || service.get("health").and_then(|health| health.get("command")).is_some()
    });
    let newest = graph
        || spec.actions.is_some()
        || spec.arguments_reach_data
        || spec.fonts.is_some()
        || !spec.launchers.is_empty();
    let requires_os = if newest { REQUIRES_OS_GRAPH } else { REQUIRES_OS };
    if let Some(icon) = &spec.icon {
        let _ = writeln!(o, "  \"icon\": {},", json(icon));
    }
    let _ = writeln!(o, "  \"requires_os\": {},", json(requires_os));
    let _ = writeln!(o, "  \"architectures\": [\"x86_64\"],");
    if let Some(runtime) = &spec.runtime {
        let _ = writeln!(o, "  \"runtime\": {},", json(runtime));
    }
    let programs: Vec<String> = spec
        .commands
        .iter()
        .chain(&spec.programs)
        .map(|c| {
            format!(
                "    {}: {{ \"path\": {{ \"x86_64\": {} }} }}",
                json(c),
                json(&format!("bin/{c}"))
            )
        })
        .collect();
    let _ = writeln!(o, "  \"programs\": {{\n{}\n  }},", programs.join(",\n"));
    let commands: Vec<String> = spec
        .commands
        .iter()
        .map(|c| (c, c))
        .chain(&spec.aliases)
        .map(|(name, program)| {
            format!(
                "    {{ \"name\": {}, \"program\": {}, \"runs_with\": {} }}",
                json(name),
                json(program),
                json(spec.runs_with.word())
            )
        })
        .collect();
    let _ = write!(o, "  \"commands\": [\n{}\n  ]", commands.join(",\n"));
    if !spec.services.is_empty() {
        let services: Vec<String> =
            spec.services.iter().map(|service| format!("    {}", table_json(service))).collect();
        let _ = write!(o, ",\n  \"services\": [\n{}\n  ]", services.join(",\n"));
    }
    if !spec.permissions.is_empty() {
        let permissions: Vec<String> = spec
            .permissions
            .iter()
            .map(|(name, request)| format!("    {}: {}", json(name), toml_json(request)))
            .collect();
        let _ = write!(o, ",\n  \"permissions\": {{\n{}\n  }}", permissions.join(",\n"));
    }
    if let Some(data) = &spec.data {
        let _ = write!(o, ",\n  \"data\": {}", table_json(data));
    }
    if spec.arguments_reach_data {
        let _ = write!(o, ",\n  \"arguments_reach_data\": true");
    }
    if !spec.launchers.is_empty() {
        let launchers: Vec<String> =
            spec.launchers.iter().map(|launcher| format!("    {}", table_json(launcher))).collect();
        let _ =
            write!(o, ",\n  \"entries\": {{ \"launchers\": [\n{}\n  ] }}", launchers.join(",\n"));
    }
    if let Some(folder) = &spec.fonts {
        let _ = write!(o, ",\n  \"entries\": {{ \"fonts\": {{ \"folder\": {} }} }}", json(folder));
    }
    let _ = writeln!(o, "\n}}");
    o
}

/// A TOML value of a recipe as JSON, on one line: a recipe gives a
/// bundle's services and permissions in TOML, as manifest.json(5) has
/// them in JSON.
fn toml_json(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => json(text),
        toml::Value::Integer(number) => number.to_string(),
        toml::Value::Float(number) => number.to_string(),
        toml::Value::Boolean(yes) => yes.to_string(),
        toml::Value::Datetime(time) => json(&time.to_string()),
        toml::Value::Array(items) => {
            let items: Vec<String> = items.iter().map(toml_json).collect();
            format!("[{}]", items.join(", "))
        }
        toml::Value::Table(table) => table_json(table),
    }
}

/// A TOML table as a JSON object, on one line.
fn table_json(table: &toml::Table) -> String {
    let fields: Vec<String> =
        table.iter().map(|(key, value)| format!("{}: {}", json(key), toml_json(value))).collect();
    format!("{{ {} }}", fields.join(", "))
}

/// Where the bundle's source is: its upstream repository, pinned in the
/// port, whose `https://` address a manifest takes, or for a port of a
/// release archive the tree of the release's tag.
fn source_url(port: &Port) -> String {
    let git = &port.recipe.source.git;
    if git.starts_with("https://") {
        return git.strip_suffix(".git").unwrap_or(git).to_string();
    }
    // A release archive's: the tag of its upstream, where GitHub shows the
    // tree at that tag.
    match port.recipe.upstream.as_ref().and_then(|upstream| upstream.tagged()) {
        Some((git, tag)) if git.starts_with("https://github.com/") => {
            format!("{}/tree/{tag}", git.strip_suffix(".git").unwrap_or(git))
        }
        _ => port.recipe.homepage.clone(),
    }
}

/// A recipe's summary, which starts in lowercase, as a manifest's, which
/// starts with a capital.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// `text` as a JSON string.
fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The files of the build's key, which `ob clean` keeps.
const KEY_FILES: [&str; 2] = ["build.key", "build.pub"];

/// Removes `out/`, all but the build's key in `out/bundles/` (ADR 0925).
///
/// # Errors
///
/// A file or folder that cannot be removed.
pub fn clean_out(ctx: &Ctx) -> Result<()> {
    remove_all_but(&ctx.out, DIR, &KEY_FILES)
}

/// Removes everything in `out` but the files `keep` of its folder `dir`;
/// `out` itself goes when nothing is kept.
fn remove_all_but(out: &Path, dir: &str, keep: &[&str]) -> Result<()> {
    let kept = |name: &str| out.join(dir).join(name).is_file();
    if !keep.iter().any(|name| kept(name)) {
        return std::fs::remove_dir_all(out).context(|| format!("removing {}", out.display()));
    }
    for entry in std::fs::read_dir(out).context(|| format!("reading {}", out.display()))? {
        let path = entry.context(|| format!("reading {}", out.display()))?.path();
        if path.file_name().is_some_and(|name| name == dir) && path.is_dir() {
            let inside =
                std::fs::read_dir(&path).context(|| format!("reading {}", path.display()))?;
            for inner in inside {
                let inner = inner.context(|| format!("reading {}", path.display()))?.path();
                let name = inner.file_name().and_then(|name| name.to_str()).unwrap_or_default();
                if !keep.contains(&name) {
                    remove(&inner)?;
                }
            }
        } else {
            remove(&path)?;
        }
    }
    Ok(())
}

/// Removes a file, a link or a folder with all it holds.
fn remove(path: &Path) -> Result<()> {
    let folder = path.symlink_metadata().is_ok_and(|meta| meta.is_dir());
    let removed = if folder { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    removed.context(|| format!("removing {}", path.display()))
}

/// The key that signs the bundles: `OB_BUNDLE_KEY`'s, or the build's,
/// made the first time.
fn signing_key(ctx: &Ctx) -> Result<SecretKey> {
    if let Some(path) = std::env::var_os(KEY_VARIABLE) {
        let path = PathBuf::from(path);
        let text =
            std::fs::read_to_string(&path).context(|| format!("reading {}", path.display()))?;
        return SecretKey::read(&text)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())));
    }
    let path = dir(ctx).join("build.key");
    if let Ok(text) = std::fs::read_to_string(&path) {
        return SecretKey::read(&text)
            .map_err(|why| Error::new(format!("{}: {why}", path.display())));
    }
    let key = SecretKey::generate(&random::<40>()?).map_err(Error::new)?;
    process::create_dir(&dir(ctx))?;
    let text = key.file(
        "Dukovo build key: it signs the bundles of ports of this build; Dukovo trusts it for \
         nothing",
        &random::<32>()?,
    );
    write_private(&path, &text)?;
    std::fs::write(dir(ctx).join("build.pub"), key.public().file())
        .context(|| format!("writing {}", dir(ctx).join("build.pub").display()))?;
    step(&format!("Made the build's bundle key {}", ctx.display(&path)));
    Ok(key)
}

/// Writes a file only its owner may read.
pub(crate) fn write_private(path: &Path, text: &str) -> Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .context(|| format!("writing {}", path.display()))?;
    file.write_all(text.as_bytes()).context(|| format!("writing {}", path.display()))
}

/// `N` bytes from the system's random numbers.
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .context(|| "reading /dev/urandom".to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::Recipe;
    use manifest::bundle::ReadyWord;

    fn port() -> Port {
        let text = r#"
            name = "ripgrep"
            version = "15.2.0"
            summary = "searches files for lines that match a pattern"
            license = "Unlicense OR MIT"
            homepage = "https://github.com/BurntSushi/ripgrep"
            [source]
            git = "https://github.com/BurntSushi/ripgrep.git"
            commit = "0000000000000000000000000000000000000000"
            [bundle]
            id = "io.github.burntsushi.ripgrep"
            name = "ripgrep"
            commands = ["rg"]
        "#;
        let recipe: Recipe = toml::from_str(text).unwrap();
        Port {
            recipe,
            dir: PathBuf::new(),
            source: None,
            extras: Vec::new(),
            crates: Vec::new(),
            modules: Vec::new(),
        }
    }

    #[test]
    fn a_next_build_is_packed_with_its_build_in_the_manifest() {
        let port = port();
        let text = manifest(&port, "15.2.0_2");
        assert_eq!(dkv::signed::parse_manifest(text.as_bytes()).unwrap().version.0, "15.2.0_2");
    }

    #[test]
    fn a_clean_removes_all_of_out_but_the_build_key() {
        let out = std::env::temp_dir().join(format!("ob-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let bundles = out.join(DIR);
        std::fs::create_dir_all(bundles.join("org.example.notes")).unwrap();
        std::fs::create_dir_all(out.join("ports")).unwrap();
        for file in ["build.key", "build.pub", "org.example.notes-1.0.0.dkv"] {
            std::fs::write(bundles.join(file), file).unwrap();
        }
        std::fs::write(out.join("ports/python.files"), "").unwrap();
        std::fs::write(out.join("image.img"), "").unwrap();
        remove_all_but(&out, DIR, &KEY_FILES).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&bundles)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["build.key", "build.pub"]);
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "only out/bundles is left");
        assert_eq!(std::fs::read_to_string(bundles.join("build.key")).unwrap(), "build.key");
        // With no key to keep, out/ goes.
        std::fs::remove_file(bundles.join("build.key")).unwrap();
        std::fs::remove_file(bundles.join("build.pub")).unwrap();
        remove_all_but(&out, DIR, &KEY_FILES).unwrap();
        assert!(!out.exists());
    }

    #[test]
    fn a_pack_removes_its_bundles_other_versions_and_no_other_bundle() {
        let dir = std::env::temp_dir().join(format!("ob-bundles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let id = "org.nginx.nginx";
        let names = [
            "org.nginx.nginx-1.29.0.dkv",
            "org.nginx.nginx-1.29.0_2.dkv",
            "org.nginx.nginx-1.29.0_2.reason",
            "org.nginx.nginx-1.29.1-rc.2.dkv",
            "org.nginx.nginx-1.29.1.reason",
            "org.nginx.nginx-extra-1.0.0.dkv",
            "org.nginx.nginx-1.29.1.dkv.partial",
            "org.php.php-8.5.0.dkv",
        ];
        for name in names {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let kept = dir.join("org.nginx.nginx-1.29.1.dkv");
        std::fs::write(&kept, "packed").unwrap();
        remove_other_versions(&dir, id, None, &kept).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "org.nginx.nginx-1.29.1.dkv",
                "org.nginx.nginx-1.29.1.dkv.partial",
                "org.nginx.nginx-extra-1.0.0.dkv",
                "org.php.php-8.5.0.dkv",
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A line's pack leaves the other lines' bundles: each is a bundle of
    /// its own, `ID@line` (ADR 0387).
    #[test]
    fn a_lines_pack_removes_only_that_lines_other_versions() {
        let dir = std::env::temp_dir().join(format!("ob-bundles-lines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let names = [
            "org.nodejs.node-24.22.3.dkv",
            "org.nodejs.node-26.12.0.dkv",
            "org.nodejs.node-26.13.1_2.reason",
            "org.nodejs.node-260.1.0.dkv",
        ];
        for name in names {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let kept = dir.join("org.nodejs.node-26.13.1.dkv");
        std::fs::write(&kept, "packed").unwrap();
        remove_other_versions(&dir, "org.nodejs.node", Some("26"), &kept).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "org.nodejs.node-24.22.3.dkv",
                "org.nodejs.node-26.13.1.dkv",
                "org.nodejs.node-260.1.0.dkv"
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(in_line("26", "26") && in_line("26.13.1_2", "26") && !in_line("260.1.0", "26"));
    }

    /// Node.js's recipes (ADR 0627): a version 2 manifest of a Linux
    /// bundle, of its line, with add-ons, whose commands run with your
    /// access and which asks for memory.jit; its source is the release's
    /// tag.
    #[test]
    fn nodes_manifests_are_linux_lines_with_add_ons() {
        for line in ["24", "26"] {
            let dir =
                Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../ports/node-{line}"));
            let text = std::fs::read_to_string(dir.join("recipe.toml")).unwrap();
            let recipe: Recipe = toml::from_str(&text).unwrap();
            assert_eq!(recipe.bundle.as_ref().unwrap().key(), format!("org.nodejs.node@{line}"));
            assert!(in_line(&recipe.version, line), "{} is of line {line}", recipe.version);
            let port = Port {
                recipe,
                dir: dir.clone(),
                source: None,
                extras: Vec::new(),
                crates: Vec::new(),
                modules: Vec::new(),
            };
            let text = manifest(&port, &port.recipe.version);
            let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
            assert!(text.contains("\"manifest_version\": 2,"));
            assert_eq!(manifest.runtime, manifest::bundle::Runtime::Linux);
            assert_eq!(manifest.line.as_ref().unwrap().0, line);
            let files: Vec<&str> = manifest.line_files.iter().map(|f| f.0.as_str()).collect();
            assert_eq!(files, [".nvmrc", ".node-version"]);
            let add_ons = manifest.add_ons.as_ref().unwrap();
            assert_eq!(add_ons.commands.0, "bin");
            let commands: Vec<&str> = manifest.commands.iter().map(|c| c.name.0.as_str()).collect();
            assert_eq!(commands, ["node", "npm", "npx"]);
            assert!(manifest.permissions.get("memory.jit").is_some());
            let tag = format!("https://github.com/nodejs/node/tree/v{}", port.recipe.version);
            assert!(text.contains(&format!("\"source\": \"{tag}\"")));
            // Every line's build.sh is the same.
            let script = std::fs::read(dir.join("build.sh")).unwrap();
            let first = std::fs::read(dir.join("../node-26/build.sh")).unwrap();
            assert_eq!(script, first, "ports/node-{line}/build.sh is ports/node-26/build.sh");
        }
    }

    #[test]
    fn the_manifest_reads() {
        let port = port();
        let text = manifest(&port, &port.recipe.version);
        let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        assert_eq!(manifest.id.0, "io.github.burntsushi.ripgrep");
        // It uses nothing that version 2 adds, and is version 2 (ADR 1349).
        assert_eq!(manifest.manifest_version, 2);
        assert!(text.contains("\"summary\": \"Searches files for lines that match a pattern\""));
        assert!(text.contains("\"source\": \"https://github.com/BurntSushi/ripgrep\""));
        assert!(text.contains("\"runs_with\": \"your-access\""));
        let _: Option<&BundleRecipe> = port.recipe.bundle.as_ref();
    }

    /// A recipe that says what its app is to AI clients gets the section
    /// from the commands folder the port installed, which is not shipped.
    #[test]
    fn a_ports_app_offers_its_commands() {
        let mut port = port();
        let spec = port.recipe.bundle.as_mut().unwrap();
        spec.short_name = Some("rip".into());
        spec.arguments_reach_data = true;
        let folder = std::env::temp_dir().join(format!("ob-port-offers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for dir in ["bin", "commands"] {
            std::fs::create_dir_all(folder.join(dir)).unwrap();
        }
        std::fs::write(folder.join("bin/rg"), "#!/bin/sh\n").unwrap();
        let commands = "prefix = \"search\"\n\n[commands.start]\ndescription = \"Searches.\"\n";
        std::fs::write(folder.join("commands/search.toml"), commands).unwrap();
        let made = |port: &Port| {
            let spec = port.recipe.bundle.as_ref().unwrap();
            let text = with_actions(spec, &folder, manifest(port, &port.recipe.version)).unwrap();
            dkv::signed::parse_manifest(text.as_bytes()).unwrap()
        };
        let plain = made(&port);
        assert!(plain.actions.is_none() && plain.arguments_reach_data);
        assert_eq!(plain.short_name(), Some("rip"));
        assert!(folder.join("commands").exists(), "a folder of the port's own is left alone");
        let declared: dkv::actions::Declared = toml::from_str("client = [\"rg\"]").unwrap();
        port.recipe.bundle.as_mut().unwrap().actions = Some(declared);
        let manifest = made(&port);
        let actions = manifest.actions.unwrap();
        assert_eq!(actions.client[0], *"rg");
        assert_eq!(actions.list[0].id, *"search.start");
        assert!(actions.sends_out, "it runs with the access of whoever runs it");
        assert!(!folder.join("commands").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A bundle whose command runs in its sandbox with the one permission it
    /// asks for: the manifest says so, and reads.
    #[test]
    fn a_sandboxed_bundles_command_runs_in_its_sandbox() {
        let mut port = port();
        let spec = port.recipe.bundle.as_mut().unwrap();
        spec.runs_with = crate::ports::RunsWith::Sandbox;
        let display = "[display]\nneed = \"required\"\nwhy = \"Opens its own window.\"\n";
        spec.permissions = display.parse().unwrap();
        let text = manifest(&port, &port.recipe.version);
        let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        let command = &manifest.commands[0];
        assert_eq!(command.runs_with, ::manifest::bundle::RunsWith::Sandbox, "{text}");
        assert!(manifest.permissions.get("display").is_some());
    }

    /// A bundle's own paragraph reaches the manifest as its description,
    /// and a bundle without one has none.
    #[test]
    fn the_description_reaches_the_manifest() {
        let mut port = port();
        assert!(
            dkv::signed::parse_manifest(manifest(&port, &port.recipe.version).as_bytes())
                .unwrap()
                .description
                .is_none()
        );
        port.recipe.bundle.as_mut().unwrap().description = Some("It says \"hello\".".into());
        let text = manifest(&port, &port.recipe.version);
        assert!(text.contains("\"description\": \"It says \\\"hello\\\".\""));
        let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        assert_eq!(manifest.description.unwrap().0, "It says \"hello\".");
    }

    /// nginx's recipe, a service bundle's: its services, permissions and
    /// data folder reach the manifest, which reads.
    #[test]
    fn a_service_bundles_manifest_reads() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports/nginx");
        let text = std::fs::read_to_string(dir.join("recipe.toml")).unwrap();
        let recipe: Recipe = toml::from_str(&text).unwrap();
        let port = Port {
            recipe,
            dir,
            source: None,
            extras: Vec::new(),
            crates: Vec::new(),
            modules: Vec::new(),
        };
        let text = manifest(&port, &port.recipe.version);
        let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        assert_eq!(manifest.id.0, "org.nginx.nginx");
        assert_eq!(manifest.programs.len(), 2, "nginx and nginx-service");
        let service = &manifest.services[0];
        assert_eq!(service.name.0, "nginx");
        assert_eq!(service.program.0, "nginx-service");
        assert_eq!(service.limits.memory, Some(512 << 20));
        assert_eq!(service.limits.open_files, Some(65536));
        assert!(manifest.permissions.get("network.listen").is_some());
        assert!(manifest.permissions.get("files.shared").is_some());
        assert!(manifest.data.settings && manifest.data.data && !manifest.data.cache);
        // It starts after the network and the resolver, and is ready once
        // it listens, which only 1.0 and later read.
        let after: Vec<&str> = service.after.iter().map(|name| name.0.as_str()).collect();
        assert_eq!(after, ["netd", "resolved"]);
        let ready = service.ready.as_ref().unwrap();
        assert_eq!((ready.when, ready.timeout), (ReadyWord::Listening, Some(30)));
        // It holds port 80 for IPv4 and IPv6 alike across its restarts, and
        // stops with QUIT, which lets the requests in flight finish
        // (ADR 0477).
        let sockets: Vec<(Option<u16>, Option<String>, Option<String>)> = service
            .sockets
            .iter()
            .map(|socket| {
                let address = socket.address.and_then(manifest::service::SocketAddress::text);
                (socket.port, address, socket.name.clone())
            })
            .collect();
        assert_eq!(
            sockets,
            [
                (Some(80), Some("0.0.0.0".to_string()), Some("http".to_string())),
                (Some(80), Some("::".to_string()), Some("http6".to_string())),
            ]
        );
        let stop = service.stop.as_ref().unwrap();
        assert_eq!((stop.signal, stop.timeout), (Some(manifest::service::Signal::Quit), Some(30)));
        // Its access_log in the data folder's logs is turned over (ADR 0478),
        // and so is each website's, of which two turned files are kept
        // (ADR 0570).
        let logs = service.logs.as_ref().unwrap();
        assert_eq!(logs.files, ["logs/*.log", "logs/sites/*.log"]);
        assert_eq!(logs.keep, 2);
        assert_eq!(logs.reopen, manifest::service::Reopen::Signal(manifest::service::Signal::Usr1));
        assert_eq!(manifest.requires_os.to_string(), "1.0");
    }

    /// The Linux base's recipe, a bundle of libraries: it gives no command,
    /// and its manifest still names its one program, which the bundle's
    /// version, a release of the SDK it comes from, reads as a version.
    #[test]
    fn a_bundle_of_libraries_names_a_program_and_gives_no_command() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports/linux-base");
        let text = std::fs::read_to_string(dir.join("recipe.toml")).unwrap();
        let recipe: Recipe = toml::from_str(&text).unwrap();
        let port = Port {
            recipe,
            dir,
            source: None,
            extras: Vec::new(),
            crates: Vec::new(),
            modules: Vec::new(),
        };
        let text = manifest(&port, &port.recipe.version);
        let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        assert_eq!(manifest.id.0, LINUX_BASE);
        assert_eq!(manifest.version.0, "25.8.0");
        assert!(manifest.commands.is_empty());
        assert_eq!(manifest.programs.len(), 1);
        assert!(manifest.programs.get("linux-base").is_some());
    }

    /// The fonts' recipes: their manifests name the folder of the fonts, and
    /// no program or command.
    #[test]
    fn a_bundle_of_fonts_names_its_folder_and_no_program() {
        for name in ["fonts", "fonts-cjk"] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports").join(name);
            let text = std::fs::read_to_string(dir.join("recipe.toml")).unwrap();
            let recipe: Recipe = toml::from_str(&text).unwrap();
            let port = Port {
                recipe,
                dir,
                source: None,
                extras: Vec::new(),
                crates: Vec::new(),
                modules: Vec::new(),
            };
            let text = manifest(&port, &port.recipe.version);
            let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
            assert_eq!(manifest.id.0, format!("org.dukovo.{name}"));
            assert_eq!(manifest.fonts(), Some("fonts"));
            assert!(manifest.commands.is_empty() && manifest.programs.0.is_empty());
        }
    }

    /// Valkey's recipe: its aliases are commands that run valkey-server
    /// by their own names, and only its programs are files.
    #[test]
    fn aliases_run_another_program() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports/valkey");
        let text = std::fs::read_to_string(dir.join("recipe.toml")).unwrap();
        let recipe: Recipe = toml::from_str(&text).unwrap();
        let port = Port {
            recipe,
            dir,
            source: None,
            extras: Vec::new(),
            crates: Vec::new(),
            modules: Vec::new(),
        };
        let text = manifest(&port, &port.recipe.version);
        let manifest = dkv::signed::parse_manifest(text.as_bytes()).unwrap();
        let program = |name: &str| {
            let command = manifest.commands.iter().find(|c| c.name.0 == name).unwrap();
            command.program.0.clone()
        };
        assert_eq!(program("valkey-cli"), "valkey-cli");
        assert_eq!(program("valkey-check-aof"), "valkey-server");
        assert_eq!(program("valkey-check-rdb"), "valkey-server");
        assert_eq!(manifest.commands.len(), 4);
        assert_eq!(manifest.programs.len(), 4, "the cli, benchmark, server and service");
        assert!(manifest.programs.get("valkey-check-aof").is_none());
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
