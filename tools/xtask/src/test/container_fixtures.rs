// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the container tests and `ob bench`'s container rows run on: two
//! images as OCI image layouts, and runtime-tools' validation tests built
//! with Go (Phase 18, ADRs 0635 to 0637).
//!
//! The images, busybox and alpine, are pinned in `containers-fixtures.toml`
//! by the digest and size of their layer, which [`crate::ports::fetch_image`]
//! fetches as it fetches the layers of a port's image
//! (ports/linux-base/recipe.toml). [`write_layout`] makes the layout from
//! the layer: an index, a manifest and a config that name it, which is
//! what `hull image unpack` reads. They are test fixtures and nothing
//! else: busybox is under the GPL version 2 and alpine's files under many
//! licenses, so neither is put in an image or a bundle
//! (credits/oci-fixtures.md).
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
use crate::ports::{self, Source};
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

/// One image of `containers-fixtures.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fixture {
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

/// The images, by name.
///
/// # Errors
///
/// If the file does not parse, an image's layers are not pinned as a port's
/// are, or an image lacks a diff ID for a layer.
pub(super) fn fixtures() -> std::result::Result<BTreeMap<String, Fixture>, String> {
    parse_fixtures(FIXTURES)
}

fn parse_fixtures(text: &str) -> std::result::Result<BTreeMap<String, Fixture>, String> {
    let fixtures: BTreeMap<String, Fixture> =
        toml::from_str(text).map_err(|err| format!("containers-fixtures.toml: {err}"))?;
    for (name, fixture) in &fixtures {
        if !fixture.source.is_image() {
            return Err(format!("containers-fixtures.toml: {name} pins no layer"));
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
/// layer, checks it against its pin and writes `oci-layout`, `index.json`
/// and the blobs the index leads to, the manifest, the config and the
/// layer. The image carries no command or environment of its own: the
/// tests that run it give the process.
///
/// # Errors
///
/// If the layer cannot be fetched or does not match its pin, or a file
/// cannot be written.
pub(super) fn write_layout(ctx: &Ctx, name: &str, fixture: &Fixture, into: &Path) -> Result<()> {
    let fetched = ports::fetch_image(ctx, name, &fixture.source)?;
    assemble_layout(&fetched, fixture, into)
}

/// [`write_layout`] from the layers `fetched` holds, as `layer-1.blob` and
/// so on, which are already checked against their pins.
fn assemble_layout(fetched: &Path, fixture: &Fixture, into: &Path) -> Result<()> {
    let blobs = into.join("blobs/sha256");
    process::create_dir(&blobs)?;
    let mut layers = Vec::new();
    for (at, layer) in fixture.source.layers.iter().enumerate() {
        let from = fetched.join(format!("layer-{}.blob", at + 1));
        let hex = layer.sha256().unwrap_or_default();
        process::copy(&from, &blobs.join(hex))?;
        layers.push(descriptor(LAYER_TYPE, &layer.digest, layer.size));
    }
    let config = serde_json::json!({
        "architecture": "amd64",
        "os": "linux",
        "rootfs": { "type": "layers", "diff_ids": fixture.diff_ids },
    });
    let config = add_blob(&blobs, CONFIG_TYPE, &config)?;
    let manifest = serde_json::json!({
        "schemaVersion": 2,
        "mediaType": MANIFEST_TYPE,
        "config": config,
        "layers": layers,
        "annotations": {
            "org.opencontainers.image.version": fixture.version,
            "org.opencontainers.image.licenses": fixture.license,
        },
    });
    let mut manifest = add_blob(&blobs, MANIFEST_TYPE, &manifest)?;
    let tag = fixture.source.tag.clone().unwrap_or_default();
    manifest["annotations"] = serde_json::json!({ REF_NAME: tag });
    let index = serde_json::json!({ "schemaVersion": 2, "manifests": [manifest] });
    write_json(&into.join("index.json"), &index)?;
    write_file(&into.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#)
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
    fn the_images_are_pinned_by_a_layer_and_its_diff_id() {
        let fixtures = fixtures().unwrap();
        let names: Vec<&str> = fixtures.keys().map(String::as_str).collect();
        assert_eq!(names, ["alpine", "busybox"]);
        for fixture in fixtures.values() {
            assert_eq!(fixture.source.layers.len(), 1);
            assert_eq!(fixture.diff_ids.len(), 1);
            assert_eq!(fixture.source.registry, "registry-1.docker.io");
        }
    }

    #[test]
    fn an_image_without_a_diff_id_for_each_layer_is_refused() {
        let text = FIXTURES.replace(
            "diff_ids = [\"sha256:6cd030ace585499136a675899c23aeddcf4ae8065a8d35f016a132bfdc3b4aed\"]",
            "diff_ids = []",
        );
        assert!(parse_fixtures(&text).unwrap_err().contains("busybox needs a sha256 diff ID"));
        let short = FIXTURES.replace("size = 2226163", "size = 0");
        assert!(parse_fixtures(&short).unwrap_err().contains("is 0 bytes"));
    }

    #[test]
    fn twenty_seven_of_the_fifty_eight_tests_run_and_thirty_one_wait() {
        let tests = Tests::listed().unwrap();
        assert_eq!((tests.run.len(), tests.wait.len()), (27, 31));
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

    #[test]
    fn a_layout_leads_from_its_index_to_the_layer_by_digests() {
        let dir = std::env::temp_dir().join(format!("ob-oci-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (fetched, layout) = (dir.join("fetched"), dir.join("layout"));
        std::fs::create_dir_all(&fetched).unwrap();
        std::fs::write(fetched.join("layer-1.blob"), b"a layer").unwrap();
        let fixtures = fixtures().unwrap();
        let busybox = &fixtures["busybox"];
        // The layer's pin is the real one's; the layout copies the blob to
        // the name the pin gives and trusts the fetch to have checked it.
        assemble_layout(&fetched, busybox, &layout).unwrap();

        let read = |digest: &str| {
            let bytes = std::fs::read(layout.join("blobs/sha256").join(&digest[7..])).unwrap();
            assert_eq!(digest_of(&bytes), digest);
            bytes
        };
        let index: serde_json::Value =
            serde_json::from_slice(&std::fs::read(layout.join("index.json")).unwrap()).unwrap();
        let entry = &index["manifests"][0];
        assert_eq!(entry["annotations"][REF_NAME], "1.38.0");
        let said =
            |digest: &str| -> serde_json::Value { serde_json::from_slice(&read(digest)).unwrap() };
        let versioned = said(entry["digest"].as_str().unwrap());
        assert_eq!(versioned["annotations"]["org.opencontainers.image.version"], "1.38.0");
        assert_eq!(versioned["annotations"]["org.opencontainers.image.licenses"], "GPL-2.0-only");
        let manifest: serde_json::Value =
            serde_json::from_slice(&read(entry["digest"].as_str().unwrap())).unwrap();
        assert_eq!(entry["size"], serde_json::to_vec(&manifest).unwrap().len());
        let config: serde_json::Value =
            serde_json::from_slice(&read(manifest["config"]["digest"].as_str().unwrap())).unwrap();
        assert_eq!(config["rootfs"]["diff_ids"][0], busybox.diff_ids[0].as_str());
        let layer = &manifest["layers"][0];
        assert_eq!(layer["digest"], busybox.source.layers[0].digest.as_str());
        assert_eq!(layer["mediaType"], LAYER_TYPE);
        assert_eq!(
            std::fs::read(layout.join("blobs/sha256").join(&busybox.source.layers[0].digest[7..]))
                .unwrap(),
            b"a layer"
        );
        let version = std::fs::read_to_string(layout.join("oci-layout")).unwrap();
        assert_eq!(version, r#"{"imageLayoutVersion":"1.0.0"}"#);
        std::fs::remove_dir_all(&dir).unwrap();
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
    #[ignore = "fetches the images' layers from Docker Hub"]
    fn the_pinned_layers_are_the_ones_the_registry_serves() {
        let ctx = network_ctx("fixtures");
        let layouts = ctx.root.join("layouts");
        for (name, fixture) in fixtures().unwrap() {
            write_layout(&ctx, &name, &fixture, &layouts.join(&name)).unwrap();
            let layer = &fixture.source.layers[0];
            let blob = layouts.join(&name).join("blobs/sha256").join(&layer.digest[7..]);
            assert_eq!(std::fs::metadata(blob).unwrap().len(), layer.size, "{name}");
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
