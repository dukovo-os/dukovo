// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the container tests and `ob bench`'s container rows run on: whole
//! images as OCI image layouts and as `oci-archive` tars, the OSV exports the
//! flaws checks read, and runtime-tools' validation tests built with Go
//! (Phase 18, ADRs 0635 to 0637, 0641 and 0647).
//!
//! The images are pinned in `containers-fixtures.toml` by the digest and size
//! of each layer and of the config blob, which [`crate::ports::fetch_image`]
//! fetches as it fetches the layers of a port's image
//! (ports/linux-base/recipe.toml). [`write_layout`] makes the layout from
//! them: an index, a manifest that names the layers and the image's own
//! config, which is what `hull image unpack` reads. [`write_archive`] makes
//! the same layout as one tar that names the image by its full reference,
//! which is what `podman load` reads. They are test fixtures and nothing
//! else: busybox is under the GPL version 2 and the others' files under many
//! licenses, so none is put in an image or a bundle (credits/oci-fixtures.md).
//!
//! [`osv_exports`] makes the two tiny OSV exports of the `containers-images`
//! test, one advisory of each that the packages of the alpine and debian
//! fixtures have, so that `hull image flaws --osv` finds it with no network.
//!
//! runtime-tools is fetched at the commit of its v0.9.0 and built on the
//! build machine with the Go toolchain the go port installs, which builds
//! for Linux as well as for Radix: [`build_runtime_tools`] makes
//! `runtimetest` and a static Linux program for each test that
//! `tools/xtask/src/test/containers-validation.txt` runs ([`Tests`]). A
//! release of runtime-tools that adds or drops a test fails the build
//! until the list says what to do with it. They are Apache-2.0 code, run
//! on a test disk and never put in an image.
//!
//! When the disk will not build, the message names the step; the fetched
//! sources are in `target/ports/sources` and the build's folder is
//! `target/containers-validation`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::golang;
use crate::ports::{self, Layer, Source};
use crate::process::{self, step};
use crate::{Context as _, Ctx, Error, Result};

/// runtime-tools' repository and the commit of its v0.9.0, which pins the
/// tree: a tag may move, a commit does not.
const RUNTIME_TOOLS_GIT: &str = "https://github.com/opencontainers/runtime-tools.git";
const RUNTIME_TOOLS_COMMIT: &str = "ee63cfa6f66491e78f8e63c37806d7a905eb836e";
const RUNTIME_TOOLS_VERSION: &str = "v0.9.0";

/// Where runtime-tools' tests find its packages: its code names them as
/// `github.com/opencontainers/runtime-tools/...` and keeps its
/// dependencies in `vendor/`, with no `go.mod`, so Go builds it from a
/// GOPATH tree, where it needs no network.
const GOPATH_PACKAGE: &str = "src/github.com/opencontainers/runtime-tools";

/// The images, pinned.
const FIXTURES: &str = include_str!("containers-fixtures.toml");

/// The tests that run and those that wait.
const TESTS: &str = include_str!("containers-validation.txt");

/// The media types of the layout's files, as the OCI image specification
/// names them.
const MANIFEST_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";
const CONFIG_TYPE: &str = "application/vnd.oci.image.config.v1+json";
const LAYER_TYPE: &str = "application/vnd.oci.image.layer.v1.tar+gzip";

/// The annotation that names an image in a layout's index.
const REF_NAME: &str = "org.opencontainers.image.ref.name";

/// The tests' tarball of a root file system, which they unpack for each
/// bundle they make, and the program they run inside the container.
const ROOTFS_TARBALL: &str = "rootfs-amd64.tar.gz";
const RUNTIMETEST: &str = "runtimetest";

/// The images Hull's own tests run, from layouts on the disk of
/// `containers-runtime`: the others are for Podman's, which loads them from
/// archives, and would not fit that disk.
pub(super) const HULL_IMAGES: [&str; 2] = ["busybox", "alpine"];

/// The registry's name for Docker Hub that images are pulled from, and the
/// name a reference to it carries.
const DOCKER_HUB_REGISTRY: &str = "registry-1.docker.io";
const DOCKER_HUB_NAME: &str = "docker.io";

/// One image of `containers-fixtures.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fixture {
    /// The image's release.
    pub version: String,
    /// What the image's files are under, for people.
    pub license: String,
    /// The digest of each layer once unpacked, in the order of the
    /// layers: what the image's config says, and what `hull image unpack`
    /// checks the layer against.
    pub diff_ids: Vec<String>,
    /// The registry, the repository, the tag and the layers' pins.
    pub source: Source,
}

impl Fixture {
    /// The image's full reference, such as `docker.io/library/alpine:3.24.4`,
    /// which names it in an archive: Podman takes the name of a loaded image
    /// from it.
    pub(crate) fn reference(&self) -> String {
        let registry = match self.source.registry.as_str() {
            DOCKER_HUB_REGISTRY => DOCKER_HUB_NAME,
            other => other,
        };
        let tag = self.source.tag.as_deref().unwrap_or_default();
        format!("{registry}/{}:{tag}", self.source.repository)
    }

    /// The pin of the image's config blob.
    fn config(&self) -> &Layer {
        // parse_fixtures refuses an image without one.
        self.source.config.as_ref().expect("a fixture has its config blob pinned")
    }
}

/// The images, by name.
///
/// # Errors
///
/// If the file does not parse, an image's layers or config are not pinned as
/// a port's are, or an image lacks a diff ID for a layer.
pub(crate) fn fixtures() -> std::result::Result<BTreeMap<String, Fixture>, String> {
    parse_fixtures(FIXTURES)
}

/// The images of [`HULL_IMAGES`], by name.
///
/// # Errors
///
/// As [`fixtures`].
pub(super) fn hull_fixtures() -> std::result::Result<Vec<(String, Fixture)>, String> {
    Ok(fixtures()?.into_iter().filter(|(name, _)| HULL_IMAGES.contains(&name.as_str())).collect())
}

fn parse_fixtures(text: &str) -> std::result::Result<BTreeMap<String, Fixture>, String> {
    let fixtures: BTreeMap<String, Fixture> =
        toml::from_str(text).map_err(|err| format!("containers-fixtures.toml: {err}"))?;
    for (name, fixture) in &fixtures {
        if !fixture.source.is_image() {
            return Err(format!("containers-fixtures.toml: {name} pins no layer"));
        }
        if fixture.source.config.is_none() {
            return Err(format!("containers-fixtures.toml: {name} pins no config blob"));
        }
        if let Some(problem) = ports::image_problem(&fixture.source) {
            return Err(format!("containers-fixtures.toml: {name}: {problem}"));
        }
        let ids_ok = fixture.diff_ids.iter().all(|id| is_digest(id));
        if fixture.diff_ids.len() != fixture.source.layers.len() || !ids_ok {
            return Err(format!(
                "containers-fixtures.toml: {name} needs a sha256 diff ID for each of its {} layers",
                fixture.source.layers.len()
            ));
        }
    }
    Ok(fixtures)
}

/// Whether `text` is `sha256:` and 64 lower-case hexadecimal digits.
fn is_digest(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The `sha256:` digest of `bytes`.
fn digest_of(bytes: &[u8]) -> String {
    format!("sha256:{}", hex(&Sha256::digest(bytes)))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Writes the OCI image layout of fixture `name` into `into`: fetches the
/// layers and the config blob, checks them against their pins and writes
/// `oci-layout`, `index.json` and the blobs the index leads to, the
/// manifest, the config and the layers. The image keeps its own config, so
/// its entrypoint and environment are the release's. The index names it by
/// its tag.
///
/// # Errors
///
/// If a blob cannot be fetched or does not match its pin, the config names
/// other layers than the file pins, or a file cannot be written.
pub(super) fn write_layout(ctx: &Ctx, name: &str, fixture: &Fixture, into: &Path) -> Result<()> {
    let fetched = ports::fetch_image(ctx, name, &fixture.source)?;
    let tag = fixture.source.tag.clone().unwrap_or_default();
    assemble_layout(&fetched, fixture, into, &tag)
}

/// Writes the OCI archive of fixture `name` to `file`: the layout of
/// [`write_layout`], with the image named by its full reference
/// ([`Fixture::reference`]), as one tar that `podman load -i` reads.
///
/// # Errors
///
/// As [`write_layout`], and if `tar` fails.
pub(super) fn write_archive(ctx: &Ctx, name: &str, fixture: &Fixture, file: &Path) -> Result<()> {
    let fetched = ports::fetch_image(ctx, name, &fixture.source)?;
    assemble_archive(ctx, &fetched, fixture, file)
}

/// The version of the format [`write_archive`] writes, in the name of every
/// cached archive: change it when the writer changes, so that a cache from
/// before is not reused as it is.
const ARCHIVE_FORMAT: u32 = 1;

/// The file of fixture `name`'s archive in `folder`: named for the first 12
/// digits of its config's digest and the writer's format.
fn archive_file(folder: &Path, name: &str, fixture: &Fixture) -> PathBuf {
    let key = fixture.config().sha256().unwrap_or_default();
    folder.join(format!("{name}-{}-v{ARCHIVE_FORMAT}.tar", &key[..12]))
}

/// The folder where the archives of the fixtures are kept, once made: the
/// boot cases' disks and `ob bench`'s rows take them from it.
pub(crate) fn archive_cache(ctx: &Ctx) -> PathBuf {
    ctx.target.join("containers-podman").join("archives")
}

/// The archive of fixture `name` in `folder`, made if it is not there: the
/// file is named for the image's config, which names its layers too, so a
/// newer release of the same tag is another file, and the cases that put
/// archives on their disks build each once.
///
/// # Errors
///
/// As [`write_archive`].
pub(crate) fn cached_archive(
    ctx: &Ctx,
    name: &str,
    fixture: &Fixture,
    folder: &Path,
) -> Result<PathBuf> {
    process::create_dir(folder)?;
    let file = archive_file(folder, name, fixture);
    if file.is_file() {
        return Ok(file);
    }
    // A file is renamed to its name only whole, so one that is there is.
    let partial = file.with_extension("partial");
    write_archive(ctx, name, fixture, &partial)?;
    std::fs::rename(&partial, &file).context(|| format!("moving it to {}", file.display()))?;
    Ok(file)
}

/// [`write_archive`] from the blobs `fetched` holds.
fn assemble_archive(ctx: &Ctx, fetched: &Path, fixture: &Fixture, file: &Path) -> Result<()> {
    let layout = file.with_extension("layout");
    if layout.exists() {
        std::fs::remove_dir_all(&layout).context(|| format!("clearing {}", layout.display()))?;
    }
    assemble_layout(fetched, fixture, &layout, &fixture.reference())?;
    // A fixed order and owner and time make the same archive each run.
    let mut tar = std::process::Command::new("tar");
    tar.args(["--sort=name", "--owner=0", "--group=0", "--numeric-owner", "--mtime=@0", "-cf"])
        .arg(file)
        .arg("-C")
        .arg(&layout)
        .arg(".");
    let made = process::run(ctx, &mut tar);
    std::fs::remove_dir_all(&layout).context(|| format!("removing {}", layout.display()))?;
    made
}

/// [`write_layout`] from the blobs `fetched` holds, as `layer-1.blob` and
/// so on and `config.blob`, which are already checked against their pins,
/// with `ref_name` as the name the index gives the image.
fn assemble_layout(fetched: &Path, fixture: &Fixture, into: &Path, ref_name: &str) -> Result<()> {
    let blobs = into.join("blobs/sha256");
    process::create_dir(&blobs)?;
    let mut layers = Vec::new();
    for (at, layer) in fixture.source.layers.iter().enumerate() {
        let from = fetched.join(format!("layer-{}.blob", at + 1));
        let hex = layer.sha256().unwrap_or_default();
        process::copy(&from, &blobs.join(hex))?;
        layers.push(descriptor(LAYER_TYPE, &layer.digest, layer.size));
    }
    let config = fixture.config();
    let config_file = fetched.join("config.blob");
    let named = config_diff_ids(&config_file)?;
    if named != fixture.diff_ids {
        return Err(Error::new(format!(
            "the config {} names the layers {named:?}, not the diff IDs {:?} that \
             containers-fixtures.toml pins",
            config.digest, fixture.diff_ids
        )));
    }
    process::copy(&config_file, &blobs.join(config.sha256().unwrap_or_default()))?;
    let manifest = serde_json::json!({
        "schemaVersion": 2,
        "mediaType": MANIFEST_TYPE,
        "config": descriptor(CONFIG_TYPE, &config.digest, config.size),
        "layers": layers,
        "annotations": {
            "org.opencontainers.image.version": fixture.version,
            "org.opencontainers.image.licenses": fixture.license,
        },
    });
    let mut manifest = add_blob(&blobs, MANIFEST_TYPE, &manifest)?;
    manifest["annotations"] = serde_json::json!({ REF_NAME: ref_name });
    let index = serde_json::json!({ "schemaVersion": 2, "manifests": [manifest] });
    write_json(&into.join("index.json"), &index)?;
    write_file(&into.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#)
}

/// The diff IDs of the layers that the config blob `file` names, in order.
fn config_diff_ids(file: &Path) -> Result<Vec<String>> {
    let bytes = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
    let config: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|err| Error::new(format!("{} is not JSON: {err}", file.display())))?;
    let ids = config["rootfs"]["diff_ids"].as_array().ok_or_else(|| {
        Error::new(format!("the config {} has no rootfs.diff_ids", file.display()))
    })?;
    Ok(ids.iter().filter_map(|id| id.as_str().map(String::from)).collect())
}

/// A descriptor of the OCI image specification: what a blob is, by its
/// digest and size.
fn descriptor(media_type: &str, digest: &str, size: u64) -> serde_json::Value {
    serde_json::json!({ "mediaType": media_type, "digest": digest, "size": size })
}

/// Writes `value` as a blob of `blobs`, named by its digest, and returns
/// its descriptor.
fn add_blob(
    blobs: &Path,
    media_type: &str,
    value: &serde_json::Value,
) -> Result<serde_json::Value> {
    let bytes = serde_json::to_vec(value).map_err(|err| Error::new(err.to_string()))?;
    let digest = digest_of(&bytes);
    write_file(&blobs.join(&digest["sha256:".len()..]), &bytes)?;
    Ok(descriptor(media_type, &digest, bytes.len() as u64))
}

fn write_json(path: &Path, value: &serde_json::Value) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|err| Error::new(err.to_string()))?;
    write_file(path, &bytes)
}

fn write_file(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    std::fs::write(path, bytes).context(|| format!("writing {}", path.display()))
}

/// The validation tests of runtime-tools, those that run and those that
/// wait with the reason.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Tests {
    /// The tests that must pass, in the list's order.
    pub run: Vec<String>,
    /// The tests that are not run, each with what Hull or Dukovo lacks.
    pub wait: Vec<(String, String)>,
    /// The messages of runtimetest's skips that a test may say and pass,
    /// each with why.
    pub skips: Vec<(String, String)>,
}

impl Tests {
    /// The list of `containers-validation.txt`.
    ///
    /// # Errors
    ///
    /// If it does not read ([`Tests::parse`]).
    pub(super) fn listed() -> std::result::Result<Self, String> {
        Self::parse(TESTS)
    }

    /// Reads `run NAME`, `wait NAME REASON` and `skip "MESSAGE" REASON`
    /// lines, with `#` comments and empty lines between them.
    ///
    /// # Errors
    ///
    /// If a line is none of them, a name is not a test's, a test is listed
    /// twice, a waiting test or a skip has no reason, or a skip's message
    /// is empty or has a quote, which the script's shell would read.
    pub(super) fn parse(text: &str) -> std::result::Result<Self, String> {
        let mut tests = Self { run: Vec::new(), wait: Vec::new(), skips: Vec::new() };
        let mut seen = BTreeSet::new();
        for (index, line) in text.lines().enumerate() {
            let (at, line) = (index + 1, line.trim());
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("skip ") {
                let skip = rest
                    .trim_start()
                    .strip_prefix('"')
                    .and_then(|rest| rest.split_once('"'))
                    .map(|(message, reason)| (message, reason.trim()))
                    .filter(|(message, reason)| {
                        !message.is_empty() && !message.contains('\'') && !reason.is_empty()
                    });
                let Some((message, reason)) = skip else {
                    return Err(format!(
                        "line {at}: a skip is `skip \"MESSAGE\" REASON`, with no quote in the \
                         message"
                    ));
                };
                tests.skips.push((message.to_string(), reason.to_string()));
                continue;
            }
            let mut words = line.splitn(3, char::is_whitespace);
            let (kind, name, reason) = (
                words.next().unwrap_or_default(),
                words.next().unwrap_or_default(),
                words.next().unwrap_or_default().trim(),
            );
            let plain = !name.is_empty()
                && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !plain {
                return Err(format!("line {at}: `{name}` is not the name of a test"));
            }
            if !seen.insert(name.to_string()) {
                return Err(format!("line {at}: {name} is listed twice"));
            }
            match kind {
                "run" if reason.is_empty() => tests.run.push(name.to_string()),
                "wait" if !reason.is_empty() => {
                    tests.wait.push((name.to_string(), reason.to_string()));
                }
                "wait" => return Err(format!("line {at}: {name} waits with no reason")),
                _ => return Err(format!("line {at}: a line is `run NAME` or `wait NAME REASON`")),
            }
        }
        Ok(tests)
    }

    /// Checks that the list names each of `folders`, the folders of
    /// runtime-tools' `validation/` other than `util`, and nothing else.
    ///
    /// # Errors
    ///
    /// If a test is in neither list, or a listed test is not there.
    pub(super) fn check_against(&self, folders: &BTreeSet<String>) -> Result<()> {
        let listed: BTreeSet<&String> =
            self.run.iter().chain(self.wait.iter().map(|(name, _)| name)).collect();
        let left_out: Vec<&String> = folders.iter().filter(|name| !listed.contains(name)).collect();
        let missing: Vec<&&String> =
            listed.iter().filter(|name| !folders.contains(**name)).collect();
        if left_out.is_empty() && missing.is_empty() {
            return Ok(());
        }
        let said = |names: &[String]| names.join(", ");
        let strings = |names: Vec<&String>| names.into_iter().cloned().collect::<Vec<_>>();
        Err(Error::new(format!(
            "runtime-tools {RUNTIME_TOOLS_VERSION}'s tests are not the list's: {}{}",
            if left_out.is_empty() {
                String::new()
            } else {
                format!("{} are in no list", said(&strings(left_out)))
            },
            if missing.is_empty() {
                String::new()
            } else {
                let names: Vec<String> = missing.into_iter().map(|name| (*name).clone()).collect();
                format!("; {} are not there", said(&names))
            }
        ))
        .hint("put each test in tools/xtask/src/test/containers-validation.txt as run or wait"))
    }
}

/// Fetches runtime-tools at its pinned commit, checks that its tests are
/// the ones [`Tests`] lists, and builds `runtimetest` and the tests that
/// run into `into`: `runtimetest` and `rootfs-amd64.tar.gz` where the tests
/// look for them, in the folder they run from, and `validation/NAME.t` for
/// each test, as runtime-tools' Makefile names them. Each is a static
/// program for Linux on x86-64, whatever the build machine is.
///
/// # Errors
///
/// If runtime-tools cannot be fetched, its tests are not the list's, the go
/// port's toolchain is not built or a build fails.
pub(super) fn build_runtime_tools(ctx: &Ctx, tests: &Tests, into: &Path) -> Result<()> {
    let toolchain = ports::find_toolchain(ctx)?;
    let root = golang::go_root(&toolchain);
    let program = root.join("bin/go");
    if !program.is_file() {
        return Err(Error::new(format!("the Go toolchain is not in {}", ctx.display(&root)))
            .hint("run `./ob ports`, which builds it"));
    }
    let source = ports::fetch(ctx, "runtime-tools", RUNTIME_TOOLS_GIT, RUNTIME_TOOLS_COMMIT, &[])?;
    tests.check_against(&test_folders(&source.join("validation"))?)?;
    let work = ctx.target.join("containers-validation");
    let gopath = work.join("gopath");
    let package = gopath.join(GOPATH_PACKAGE);
    link_package(&source, &package)?;
    let go = |args: &[&str], from: &Path| {
        let mut cmd = std::process::Command::new(&program);
        // GOROOT, GOFLAGS, GOTOOLCHAIN and GOENV are set so that the
        // person's settings and Go trees do not change what is built, as in
        // ob's other Go builds (src/golang.rs); a program with no cgo links no
        // library, which is what runs on any Linux and on Dukovo's view.
        // Go finds the package's import path from the working folder as
        // the shell names it, with the link in it, which PWD says.
        cmd.current_dir(from)
            .env("PWD", from)
            .args(args)
            .env("GOROOT", &root)
            .env("GOENV", "off")
            .env("GOTELEMETRY", "off")
            .env("GOPATH", &gopath)
            .env("GOCACHE", work.join("gocache"))
            .env("GO111MODULE", "off")
            .env("GOFLAGS", "")
            .env("GOTOOLCHAIN", "local")
            .env("GOPROXY", "off")
            .env("GOOS", "linux")
            .env("GOARCH", "amd64")
            .env("CGO_ENABLED", "0");
        cmd
    };
    step(&format!(
        "Building runtime-tools {RUNTIME_TOOLS_VERSION}'s runtimetest and tests with Go"
    ));
    let built = work.join("built");
    if built.exists() {
        std::fs::remove_dir_all(&built).context(|| format!("clearing {}", built.display()))?;
    }
    process::create_dir(&built)?;
    // One command builds every test, and `-o` on a folder names each program
    // by its package's folder.
    let mut build = go(&["build", "-trimpath", "-ldflags", "-s -w", "-p", "2", "-o"], &package);
    build.arg(&built);
    build.arg("./cmd/runtimetest");
    build.args(tests.run.iter().map(|name| format!("./validation/{name}")));
    process::run(ctx, &mut build).map_err(|err| {
        err.hint("the go port's toolchain builds runtime-tools' tests; `./ob ports` rebuilds it")
    })?;
    let programs = into.join("validation");
    process::create_dir(&programs)?;
    process::copy(&built.join(RUNTIMETEST), &into.join(RUNTIMETEST))?;
    process::copy(&source.join(ROOTFS_TARBALL), &into.join(ROOTFS_TARBALL))?;
    for name in &tests.run {
        process::copy(&built.join(name), &programs.join(format!("{name}.t")))?;
    }
    Ok(())
}

/// The folders of runtime-tools' `validation/`: each test is one, but
/// `util`, the code they share.
fn test_folders(validation: &Path) -> Result<BTreeSet<String>> {
    let mut folders = BTreeSet::new();
    for entry in std::fs::read_dir(validation)
        .context(|| format!("reading {}", validation.display()))?
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() && name != "util" {
            folders.insert(name);
        }
    }
    Ok(folders)
}

/// Makes `package` a link to `source`, as Go's GOPATH expects it.
fn link_package(source: &Path, package: &Path) -> Result<()> {
    if let Some(parent) = package.parent() {
        process::create_dir(parent)?;
    }
    let _ = std::fs::remove_file(package);
    std::os::unix::fs::symlink(source, package)
        .context(|| format!("linking {} to {}", package.display(), source.display()))
}

/// Where the layer of busybox's image is once fetched: the blob `ob bench`
/// unpacks for its container rows.
///
/// # Errors
///
/// If the fixtures do not read or the layer cannot be fetched.
pub(crate) fn busybox_layer(ctx: &Ctx) -> Result<PathBuf> {
    let fixtures = fixtures().map_err(Error::new)?;
    let busybox =
        fixtures.get("busybox").ok_or_else(|| Error::new("the fixtures have no busybox"))?;
    Ok(ports::fetch_image(ctx, "busybox", &busybox.source)?.join("layer-1.blob"))
}

/// The advisory that an OSV export of [`osv_exports`] holds for a package of
/// a fixture: what `hull image flaws` says of it.
pub(super) struct Hit {
    /// The advisory's ID.
    pub id: &'static str,
    /// The package OSV names, the source package of the image's own.
    pub package: &'static str,
    /// The version the fixture has, which the pin of its layer fixes.
    pub installed: &'static str,
    /// The version the advisory says fixes it.
    pub fixed: &'static str,
    /// The severity word `hull image flaws` gives for the advisory's score.
    pub severity: &'static str,
}

/// The advisory for alpine 3.24.4's `musl`, which `lib/apk/db/installed`
/// there lists at 1.2.6-r3 with origin `musl`.
pub(super) const ALPINE_HIT: Hit = Hit {
    id: "ALPINE-CVE-2026-0001",
    package: "musl",
    installed: "1.2.6-r3",
    fixed: "1.2.6-r9",
    severity: "critical",
};

/// The advisory for debian 13.8's `glibc`, the source of `libc6`, which
/// `var/lib/dpkg/status` there lists at 2.41-12+deb13u5.
pub(super) const DEBIAN_HIT: Hit = Hit {
    id: "DEBIAN-CVE-2026-0001",
    package: "glibc",
    installed: "2.41-12+deb13u5",
    fixed: "2.41-12+deb13u9",
    severity: "medium",
};

const CRITICAL_SCORE: &str = "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H";
const MEDIUM_SCORE: &str = "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:L";

/// A CVSS 3 vector that `hull image flaws` rates as `severity`.
fn score_of(severity: &str) -> &'static str {
    if severity == "critical" { CRITICAL_SCORE } else { MEDIUM_SCORE }
}

/// One advisory in the shape of OSV's own, for `package` of `ecosystem`:
/// affected from the first version up to `fixed`, or with no fix, and rated
/// `score` (a CVSS 3 vector).
fn advisory(id: &str, ecosystem: &str, package: &str, fixed: Option<&str>, score: &str) -> String {
    let fixed = fixed.map_or(String::new(), |version| format!(r#", {{"fixed": "{version}"}}"#));
    let upstream = id.trim_start_matches("ALPINE-").trim_start_matches("DEBIAN-");
    format!(
        r#"{{"id": "{id}", "upstream": ["{upstream}"], "summary": "A flaw in {package}.",
           "severity": [{{"type": "CVSS_V3", "score": "{score}"}}],
           "affected": [{{"package": {{"name": "{package}", "ecosystem": "{ecosystem}"}},
             "ranges": [{{"type": "ECOSYSTEM", "events": [{{"introduced": "0"}}{fixed}]}}]}}]}}"#
    )
}

/// The two OSV exports of the `containers-images` test, each a name and a
/// zip as OSV's `all.zip` is, hand-made: for each, the advisory of
/// [`ALPINE_HIT`] or [`DEBIAN_HIT`], one that the installed version already
/// has the fix of, and one for another release of the distribution, which
/// `hull image flaws` must leave out.
///
/// # Errors
///
/// If a zip cannot be written.
pub(super) fn osv_exports() -> Result<[(&'static str, Vec<u8>); 2]> {
    let export = |advisories: &[(&str, String)]| -> Result<Vec<u8>> {
        let mut writer = dkv::zip::Writer::new(Vec::new());
        for (id, text) in advisories {
            let path = format!("{id}.json");
            let input = dkv::zip::Input { path: &path, executable: false, data: text.as_bytes() };
            writer.add(&input).map_err(|err| Error::new(format!("writing {path}: {err}")))?;
        }
        writer.finish().map_err(|err| Error::new(format!("finishing a zip: {err}")))
    };
    let alpine = &ALPINE_HIT;
    let alpine = export(&[
        (
            alpine.id,
            advisory(
                alpine.id,
                "Alpine:v3.24",
                alpine.package,
                Some(alpine.fixed),
                score_of(alpine.severity),
            ),
        ),
        (
            "ALPINE-CVE-2026-0002",
            advisory(
                "ALPINE-CVE-2026-0002",
                "Alpine:v3.24",
                alpine.package,
                Some(alpine.installed),
                MEDIUM_SCORE,
            ),
        ),
        (
            "ALPINE-CVE-2026-0003",
            advisory("ALPINE-CVE-2026-0003", "Alpine:v3.23", alpine.package, None, MEDIUM_SCORE),
        ),
    ])?;
    let debian = &DEBIAN_HIT;
    let debian = export(&[
        (
            debian.id,
            advisory(
                debian.id,
                "Debian:13",
                debian.package,
                Some(debian.fixed),
                score_of(debian.severity),
            ),
        ),
        (
            "DEBIAN-CVE-2026-0002",
            advisory(
                "DEBIAN-CVE-2026-0002",
                "Debian:13",
                debian.package,
                Some(debian.installed),
                MEDIUM_SCORE,
            ),
        ),
        (
            "DEBIAN-CVE-2026-0003",
            advisory("DEBIAN-CVE-2026-0003", "Debian:12", debian.package, None, MEDIUM_SCORE),
        ),
    ])?;
    Ok([("Alpine.zip", alpine), ("Debian.zip", debian)])
}

/// The folder of `work` where a disk's files are staged, made anew.
pub(super) fn staging(ctx: &Ctx) -> Result<PathBuf> {
    let folder = ctx.target.join("containers-validation").join("disk");
    if folder.exists() {
        std::fs::remove_dir_all(&folder).context(|| format!("clearing {}", folder.display()))?;
    }
    process::create_dir(&folder)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_images_are_pinned_whole_by_their_layers_config_and_diff_ids() {
        let fixtures = fixtures().unwrap();
        let names: Vec<&str> = fixtures.keys().map(String::as_str).collect();
        assert_eq!(names, ["alpine", "busybox", "debian", "nginx", "postgres", "redis", "ubuntu"]);
        for (name, fixture) in &fixtures {
            assert_eq!(fixture.source.registry, "registry-1.docker.io");
            assert_eq!(fixture.diff_ids.len(), fixture.source.layers.len(), "{name}");
            assert!(fixture.config().size > 0, "{name}");
        }
        for name in HULL_IMAGES {
            assert_eq!(fixtures[name].source.layers.len(), 1, "{name}");
        }
        // The image's own layers: nginx's is Alpine's base and seven more.
        assert_eq!(fixtures["nginx"].source.layers.len(), 8);
        assert_eq!(
            fixtures["nginx"].source.layers[0].digest,
            fixtures["alpine"].source.layers[0].digest
        );
        assert_eq!(fixtures["ubuntu"].source.layers.len(), 2);
    }

    #[test]
    fn an_image_is_named_by_its_registry_repository_and_tag() {
        let fixtures = fixtures().unwrap();
        assert_eq!(fixtures["alpine"].reference(), "docker.io/library/alpine:3.24.4");
        assert_eq!(fixtures["nginx"].reference(), "docker.io/library/nginx:1.30.8-alpine");
        let elsewhere = Fixture {
            source: Source {
                registry: "registry.example.org".into(),
                repository: "team/app".into(),
                tag: Some("2".into()),
                ..Source::default()
            },
            ..fake_image(Path::new("/nowhere"), false)
        };
        assert_eq!(elsewhere.reference(), "registry.example.org/team/app:2");
    }

    #[test]
    fn an_image_without_a_diff_id_for_each_layer_or_a_config_is_refused() {
        let bare =
            "    \"sha256:6cd030ace585499136a675899c23aeddcf4ae8065a8d35f016a132bfdc3b4aed\",\n";
        assert!(FIXTURES.contains(bare));
        let text = FIXTURES.replace(bare, "");
        assert!(parse_fixtures(&text).unwrap_err().contains("busybox needs a sha256 diff ID"));
        let short = FIXTURES.replace("size = 2226163", "size = 0");
        assert!(parse_fixtures(&short).unwrap_err().contains("is 0 bytes"));
        let config = "config = { digest = \"sha256:aaef90e065235eb0b2d9938be85d1b81add2902cf89affe2cdfa19be33476ac0\", size = 459 }\n";
        assert!(FIXTURES.contains(config));
        let none = FIXTURES.replace(config, "");
        assert!(parse_fixtures(&none).unwrap_err().contains("busybox pins no config blob"));
        let upper = FIXTURES.replace("sha256:aaef90e0", "sha256:AAEF90E0");
        assert!(parse_fixtures(&upper).unwrap_err().contains("lower-case"));
    }

    #[test]
    fn each_of_the_fifty_eight_tests_runs_or_waits() {
        let tests = Tests::listed().unwrap();
        assert_eq!((tests.run.len(), tests.wait.len()), (26, 32));
        assert_eq!(tests.skips.len(), 4);
        for name in [
            "linux_ns_nopath",
            "linux_ns_path_type",
            "linux_sysctl",
            "config_updates_without_affect",
        ] {
            assert!(tests.run.iter().any(|run| run == name), "{name} waits");
        }
        // linux_ns_path needs root, and linux_ns_itype takes out the
        // namespaces that Hull always gives a container.
        for name in ["linux_ns_path", "linux_ns_itype"] {
            assert!(tests.wait.iter().any(|(waiting, _)| waiting == name), "{name} runs");
        }
    }

    #[test]
    fn a_test_is_listed_once_and_a_waiting_test_has_its_reason() {
        let twice = "run create\nwait create no\n";
        assert_eq!(Tests::parse(twice).unwrap_err(), "line 2: create is listed twice");
        let bare = "wait kill\n";
        assert_eq!(Tests::parse(bare).unwrap_err(), "line 1: kill waits with no reason");
        let odd = "run Kill\n";
        assert!(Tests::parse(odd).unwrap_err().contains("not the name of a test"));
        assert!(Tests::parse("pass kill\n").unwrap_err().contains("`run NAME`"));
    }

    #[test]
    fn a_skip_names_its_message_and_why() {
        let tests = Tests::parse("skip \"hostname not set\" none is set on purpose\n").unwrap();
        let skip = ("hostname not set".to_string(), "none is set on purpose".to_string());
        assert_eq!(tests.skips, [skip]);
        for wrong in ["skip kill\n", "skip \"x\"\n", "skip \"\" why\n", "skip \"it's\" why\n"] {
            assert!(
                Tests::parse(wrong).unwrap_err().contains("skip \"MESSAGE\" REASON"),
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_test_the_list_does_not_name_fails_the_build() {
        let tests = Tests::parse("run create\nwait kill no reason yet\n").unwrap();
        let folders: BTreeSet<String> = ["create", "kill"].into_iter().map(String::from).collect();
        assert!(tests.check_against(&folders).is_ok());
        let more: BTreeSet<String> =
            ["create", "kill", "state"].into_iter().map(String::from).collect();
        let message = tests.check_against(&more).unwrap_err().to_string();
        assert!(message.contains("state are in no list"), "{message}");
        let fewer: BTreeSet<String> = ["create"].into_iter().map(String::from).collect();
        let message = tests.check_against(&fewer).unwrap_err().to_string();
        assert!(message.contains("kill are not there"), "{message}");
    }

    #[test]
    fn the_pinned_commit_is_a_whole_commit() {
        assert_eq!(RUNTIME_TOOLS_COMMIT.len(), 40);
        assert!(RUNTIME_TOOLS_COMMIT.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    /// A fixture of two fake layers and a config of its own that names them,
    /// with the blobs as `fetch_image` leaves them in `fetched` when
    /// `write` says so.
    fn fake_image(fetched: &Path, write: bool) -> Fixture {
        let layers: [&[u8]; 2] = [b"a layer", b"another layer"];
        let diff_ids: Vec<String> =
            [&b"unpacked 1"[..], b"unpacked 2"].iter().map(|bytes| digest_of(bytes)).collect();
        let config = serde_json::json!({
            "architecture": "amd64",
            "os": "linux",
            "config": { "Entrypoint": ["/entry"], "Env": ["PATH=/bin", "NAME=fake"] },
            "rootfs": { "type": "layers", "diff_ids": diff_ids },
        });
        let config = serde_json::to_vec(&config).unwrap();
        if write {
            std::fs::create_dir_all(fetched).unwrap();
            std::fs::write(fetched.join("config.blob"), &config).unwrap();
            for (at, bytes) in layers.iter().enumerate() {
                std::fs::write(fetched.join(format!("layer-{}.blob", at + 1)), bytes).unwrap();
            }
        }
        let pin = |bytes: &[u8]| Layer { digest: digest_of(bytes), size: bytes.len() as u64 };
        Fixture {
            version: "1.0".into(),
            license: "MIT".into(),
            diff_ids,
            source: Source {
                registry: "registry-1.docker.io".into(),
                repository: "library/fake".into(),
                tag: Some("1.0".into()),
                layers: layers.iter().map(|bytes| pin(bytes)).collect(),
                config: Some(pin(&config)),
                ..Source::default()
            },
        }
    }

    /// A folder of the system's temporary files for a test, made anew.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-oci-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_layout_leads_from_its_index_to_the_layers_and_the_images_own_config() {
        let dir = scratch("layout");
        let (fetched, layout) = (dir.join("fetched"), dir.join("layout"));
        let image = fake_image(&fetched, true);
        assemble_layout(&fetched, &image, &layout, "1.0").unwrap();

        let read = |digest: &str| {
            let bytes = std::fs::read(layout.join("blobs/sha256").join(&digest[7..])).unwrap();
            assert_eq!(digest_of(&bytes), digest);
            bytes
        };
        let said =
            |digest: &str| -> serde_json::Value { serde_json::from_slice(&read(digest)).unwrap() };
        let index: serde_json::Value =
            serde_json::from_slice(&std::fs::read(layout.join("index.json")).unwrap()).unwrap();
        let entry = &index["manifests"][0];
        assert_eq!(entry["annotations"][REF_NAME], "1.0");
        assert_eq!(entry["mediaType"], MANIFEST_TYPE);
        let manifest = said(entry["digest"].as_str().unwrap());
        assert_eq!(entry["size"], serde_json::to_vec(&manifest).unwrap().len());
        assert_eq!(manifest["annotations"]["org.opencontainers.image.version"], "1.0");
        assert_eq!(manifest["annotations"]["org.opencontainers.image.licenses"], "MIT");
        // The config is the image's own, byte for byte, with its entrypoint.
        let config_pin = image.config();
        assert_eq!(manifest["config"]["digest"], config_pin.digest.as_str());
        assert_eq!(manifest["config"]["size"], config_pin.size);
        assert_eq!(manifest["config"]["mediaType"], CONFIG_TYPE);
        let config = said(&config_pin.digest);
        assert_eq!(config["config"]["Entrypoint"][0], "/entry");
        assert_eq!(config["rootfs"]["diff_ids"][1], image.diff_ids[1].as_str());
        let layers = manifest["layers"].as_array().unwrap();
        assert_eq!(layers.len(), 2);
        for (at, layer) in layers.iter().enumerate() {
            let pin = &image.source.layers[at];
            assert_eq!(layer["digest"], pin.digest.as_str());
            assert_eq!(layer["size"], pin.size);
            assert_eq!(layer["mediaType"], LAYER_TYPE);
            assert_eq!(read(&pin.digest).len() as u64, pin.size);
        }
        assert_eq!(read(&image.source.layers[1].digest), b"another layer");
        let version = std::fs::read_to_string(layout.join("oci-layout")).unwrap();
        assert_eq!(version, r#"{"imageLayoutVersion":"1.0.0"}"#);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_config_that_names_other_layers_than_the_pins_is_refused() {
        let dir = scratch("other-layers");
        let (fetched, layout) = (dir.join("fetched"), dir.join("layout"));
        let mut image = fake_image(&fetched, true);
        image.diff_ids.swap(0, 1);
        let message = assemble_layout(&fetched, &image, &layout, "1.0").unwrap_err().to_string();
        assert!(message.contains("names the layers"), "{message}");
        assert!(message.contains("containers-fixtures.toml pins"), "{message}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it needs GNU's tar")]
    fn an_archive_is_the_layout_in_one_tar_that_names_the_image_in_full() {
        let dir = scratch("archive");
        let ctx = network_ctx("archive");
        let (fetched, file) = (dir.join("fetched"), dir.join("fake.tar"));
        let image = fake_image(&fetched, true);
        assemble_archive(&ctx, &fetched, &image, &file).unwrap();
        // Neither the layout nor anything else is left beside the tar.
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left.iter().filter(|name| name.contains("layout")).count(), 0, "{left:?}");

        let tar = |args: &[&str]| {
            let output = std::process::Command::new("tar").args(args).arg(&file).output().unwrap();
            assert!(output.status.success(), "tar {args:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let names = tar(&["-tf"]);
        assert!(names.lines().any(|name| name == "./index.json"), "{names}");
        assert!(names.lines().any(|name| name == "./oci-layout"), "{names}");
        let config = &image.config().digest[7..];
        assert!(names.lines().any(|name| name == format!("./blobs/sha256/{config}")), "{names}");
        let entry = std::process::Command::new("tar")
            .args(["-xOf"])
            .arg(&file)
            .arg("./index.json")
            .output()
            .unwrap();
        let index: serde_json::Value = serde_json::from_slice(&entry.stdout).unwrap();
        assert_eq!(index["manifests"][0]["annotations"][REF_NAME], "docker.io/library/fake:1.0");
        // The same bytes each time.
        let again = dir.join("again.tar");
        assemble_archive(&ctx, &fetched, &image, &again).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), std::fs::read(&again).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_archive_that_is_there_is_not_made_again() {
        let dir = scratch("cached");
        let fixtures = fixtures().unwrap();
        let alpine = &fixtures["alpine"];
        let key = &alpine.config().digest[7..19];
        std::fs::write(dir.join(format!("alpine-{key}-v{ARCHIVE_FORMAT}.tar")), b"made before")
            .unwrap();
        // No network: fetching would fail, so this passes only if it is not.
        let ctx = network_ctx("cached");
        let file = cached_archive(&ctx, "alpine", alpine, &dir).unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"made before");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_archive_of_another_format_is_another_file() {
        let fixtures = fixtures().unwrap();
        let alpine = &fixtures["alpine"];
        let key = &alpine.config().digest[7..19];
        let file = archive_file(Path::new("cache"), "alpine", alpine);
        assert_eq!(file, Path::new("cache").join(format!("alpine-{key}-v{ARCHIVE_FORMAT}.tar")));
        // A file an older writer named without its format is not this one.
        assert_ne!(file, Path::new("cache").join(format!("alpine-{key}.tar")));
    }

    #[test]
    fn each_export_holds_the_advisory_for_the_package_its_image_has() {
        use dkv::flaws::{Component, findings, fixed_in, read_osv_for};
        use dkv::packages::{apk_installed, dpkg_status, release};
        use std::collections::BTreeSet;

        let [(alpine_name, alpine), (debian_name, debian)] = osv_exports().unwrap();
        assert_eq!((alpine_name, debian_name), ("Alpine.zip", "Debian.zip"));
        // The packages as the fixtures' own databases list them.
        let alpine_release =
            release("NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.24.4\n").unwrap();
        let alpine_packages = apk_installed(
            "P:musl\nV:1.2.6-r3\nA:x86_64\no:musl\n\nP:musl-utils\nV:1.2.6-r3\no:musl\n\n\
             P:busybox\nV:1.37.0-r30\no:busybox\n\n",
        );
        let debian_release = release("ID=debian\nVERSION_ID=\"13\"\n").unwrap();
        let debian_packages = dpkg_status(
            "Package: libc6\nStatus: install ok installed\nSource: glibc\n\
             Version: 2.41-12+deb13u5\n\nPackage: bash\nStatus: install ok installed\n\
             Version: 5.2.37-2+b10\n\n",
        );
        for (zip, release, packages, hit) in [
            (&alpine, &alpine_release, &alpine_packages, &ALPINE_HIT),
            (&debian, &debian_release, &debian_packages, &DEBIAN_HIT),
        ] {
            let names: BTreeSet<String> = packages.iter().map(|p| p.source.clone()).collect();
            let osv = read_osv_for(zip.as_slice(), &release.ecosystem, &names).unwrap();
            assert!(osv.unreadable.is_empty(), "{:?}", osv.unreadable);
            assert_eq!(osv.read, 3);
            let found: Vec<(String, Vec<String>, Option<String>)> = packages
                .iter()
                .filter(|p| p.source == hit.package)
                .map(|package| {
                    let component = Component {
                        ecosystem: release.ecosystem.clone(),
                        name: package.source.clone(),
                        version: package.source_version.clone(),
                    };
                    let said = findings(&component, &osv.advisories);
                    let fixed = fixed_in(&release.ecosystem, &said);
                    (package.version.clone(), said.into_iter().map(|f| f.id).collect(), fixed)
                })
                .collect();
            assert!(!found.is_empty(), "{}", hit.package);
            for (version, ids, fixed) in found {
                assert_eq!(version, hit.installed);
                // The advisory the installed version already has the fix of, and
                // the one of another release, are not found.
                assert_eq!(ids, [hit.id]);
                assert_eq!(fixed.as_deref(), Some(hit.fixed));
            }
        }
    }

    /// A context whose build folders are in a folder of the system's own
    /// temporary files, for the tests that fetch.
    fn network_ctx(name: &str) -> Ctx {
        let root = std::env::temp_dir().join(format!("ob-{name}-{}", std::process::id()));
        Ctx {
            out: root.join("out"),
            target: root.join("target"),
            root,
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    #[test]
    #[ignore = "fetches the images' blobs from Docker Hub"]
    fn the_pinned_blobs_are_the_ones_the_registry_serves() {
        let ctx = network_ctx("fixtures");
        let layouts = ctx.root.join("layouts");
        for (name, fixture) in fixtures().unwrap() {
            write_layout(&ctx, &name, &fixture, &layouts.join(&name)).unwrap();
            let blobs = layouts.join(&name).join("blobs/sha256");
            for layer in fixture.source.layers.iter().chain(&fixture.source.config) {
                let blob = blobs.join(&layer.digest[7..]);
                assert_eq!(std::fs::metadata(blob).unwrap().len(), layer.size, "{name}");
            }
            let archive = ctx.root.join(format!("{name}.tar"));
            write_archive(&ctx, &name, &fixture, &archive).unwrap();
            assert!(std::fs::metadata(&archive).unwrap().len() > fixture.config().size, "{name}");
        }
        std::fs::remove_dir_all(&ctx.root).unwrap();
    }

    #[test]
    #[ignore = "fetches runtime-tools and builds its tests with Go"]
    fn runtime_tools_builds_and_its_tests_are_the_lists() {
        let ctx = network_ctx("runtime-tools");
        let into = ctx.root.join("disk");
        build_runtime_tools(&ctx, &Tests::listed().unwrap(), &into).unwrap();
        for file in ["runtimetest", "rootfs-amd64.tar.gz", "validation/create.t"] {
            assert!(into.join(file).is_file(), "{file}");
        }
        assert_eq!(std::fs::read_dir(into.join("validation")).unwrap().count(), 42);
        std::fs::remove_dir_all(&ctx.root).unwrap();
    }
}
