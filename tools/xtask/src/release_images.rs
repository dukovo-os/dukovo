// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob release images VERSION`: the project's install stick and ISO of a
//! release that `ob release sign` signed and `ob release deploy` sent to
//! updates.dukovo.org (ADR 0779). They trust the release root,
//! `releases/metadata/1.root.json`, so that a system installed from one
//! takes its updates from the server, and they carry the release as the
//! server serves it, so that nothing on them is signed by this machine.
//!
//! It refuses unless the checkout has nothing changed and builds this
//! version. It builds the release, as `ob release build` does, and
//! system-release lays out what the server serves for it, read from the
//! first root, which must be the release built here, byte for byte: a
//! fourth build of the release three builds agreed on, but for the
//! signatures of the boot programs, which it takes from the server and
//! checks against the Secure Boot CA. Then it builds the
//! stick and the ISO around that, writes their `SHA256SUMS`, shows them,
//! asks for the version to be typed, and signs the checksums on a YubiKey
//! with its PIN and a touch, and sends the signature to Sigstore's Rekor
//! log. Everything is left in `out/release-images/VERSION`. With `--expect
//! LIST`, the release built must be the one whose list has that SHA-256,
//! the one reviewed and signed, and the checksums are signed without the
//! version typed (Dukovo Ops' Sign and publish, ADR 0783). With
//! `--unsigned`, it stops before the checksums: where the release is built
//! in the pinned container, that run of it is, and this machine, which has
//! the YubiKey, signs what it made.
//!
//! When it stops at the server's release, the release is not deployed
//! yet, or this checkout is not its commit; when it stops at the YubiKey,
//! the root does not name the YubiKey's key, as for `ob release sign`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Profile;
use crate::image::{self, Kind, Overrides};
use crate::process::{self, step};
use crate::release::{self, BUILD_FILES, BUILD_TREE, REPO, SIGNED_LIST, URL};
use crate::release_secure_boot;
use crate::release_sign::{record_entry, unchanged};
use crate::{Context, Ctx, Result, VERSION, bail};

/// The images a release is installed from, in the order they are made.
const KINDS: [Kind; 2] = [Kind::Stick, Kind::Iso];

/// What `images` is asked for: the version, the YubiKey that signs, and
/// with `--expect`, the release list's SHA-256 of the release reviewed
/// and signed, which the images must carry; and with `--unsigned`, the
/// images alone.
#[derive(Debug, PartialEq, Eq)]
struct Request<'a> {
    version: &'a str,
    serial: Option<&'a str>,
    expect: Option<&'a str>,
    unsigned: bool,
}

fn request<'a>(args: &[&'a str]) -> Result<Request<'a>> {
    let usage = "usage: ./ob release images <version> [--serial <number>] [--expect <list SHA-256>] \
         [--unsigned]";
    let [version, rest @ ..] = args else { bail!("{usage}") };
    if version.starts_with('-') {
        bail!("{usage}");
    }
    let mut request = Request { version, serial: None, expect: None, unsigned: false };
    let mut rest = rest.iter();
    while let Some(option) = rest.next() {
        if *option == "--unsigned" {
            request.unsigned = true;
            continue;
        }
        match (*option, rest.next()) {
            ("--serial", Some(serial)) => request.serial = Some(serial),
            ("--expect", Some(list)) if crate::release_sign::is_digest(list) => {
                request.expect = Some(list);
            }
            ("--expect", _) => {
                bail!("--expect takes the release list's SHA-256, 64 hexadecimal digits")
            }
            _ => bail!("{usage}"),
        }
    }
    Ok(request)
}

/// Where `images` leaves the images of each version.
fn images_dir(ctx: &Ctx) -> PathBuf {
    ctx.out.join("release-images")
}

/// The Rekor entry of the signature of `version`'s images' checksums,
/// and where the log's answer is kept.
pub(crate) fn entry_paths(ctx: &Ctx, version: &str) -> (PathBuf, PathBuf) {
    let dir = images_dir(ctx).join(version);
    (dir.join("SHA256SUMS.rekor-entry.json"), dir.join("SHA256SUMS.rekor.json"))
}

/// `ob release images VERSION [--serial N]`.
pub fn images(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let request = request(args)?;
    let version = request.version;
    if version != VERSION {
        bail!(
            "this checkout builds Dukovo {VERSION}, not {version}: a release's images are built \
             from the commit it was signed from"
        );
    }
    release::production_root(ctx)?;
    let out = images_dir(ctx).join(version);
    if out.exists() {
        bail!("{} is there already: remove it to make the images again", ctx.display(&out));
    }
    unchanged(ctx)?;
    let work = images_dir(ctx).join(format!("{version}.work"));
    if work.exists() {
        std::fs::remove_dir_all(&work).context(|| format!("removing {}", work.display()))?;
    }
    let made = make(ctx, &request, &work, &out);
    // What the images carry names the root that their checksums are signed by.
    let signed = made
        .and_then(|()| if request.unsigned { Ok(()) } else { sign(ctx, &request, &work, &out) });
    if !request.unsigned || signed.is_err() {
        let _ = std::fs::remove_dir_all(&work);
    }
    if let Err(err) = signed {
        // Nothing half made is left to be taken for the images.
        let _ = std::fs::remove_dir_all(&out);
        return Err(err);
    }
    if request.unsigned {
        return Ok(());
    }
    let (entry, answer) = entry_paths(ctx, version);
    let what = format!("the checksums of Dukovo {version}'s install images");
    record_entry(ctx, version, &what, &entry, &answer).map_err(|err| {
        err.hint(format!(
            "the images are made and their checksums signed: `./ob release record {version}` \
             records the signature"
        ))
    })?;
    println!("Dukovo {version}'s install images are in {}.", ctx.display(&out));
    Ok(())
}

/// system-release's `medium`: lays out in `medium` what the update server
/// serves for the release `list` names, whose boot programs in `tree` are
/// signed by the CA in `ca`.
fn medium_command(
    ctx: &Ctx,
    tool: &Path,
    tree: &Path,
    list: &Path,
    ca: &Path,
    medium: &Path,
) -> Command {
    let mut cmd = Command::new(tool);
    cmd.arg("medium")
        .arg("--root")
        .arg(ctx.root.join(REPO).join("metadata/1.root.json"))
        .arg("--tree")
        .arg(tree)
        .arg("--secure-boot-ca")
        .arg(ca)
        .arg("--out")
        .arg(medium)
        .arg(URL)
        .arg(list);
    cmd
}

/// Builds the images into `out`, working in `work`, which holds what they
/// carry after it: here, or in the container.
fn make(ctx: &Ctx, request: &Request, work: &Path, out: &Path) -> Result<()> {
    if release::needs_container() {
        let mut args = vec!["images", request.version, "--unsigned"];
        args.extend(request.expect.map(|list| ["--expect", list]).into_iter().flatten());
        return release::in_container(ctx, &args);
    }
    let built = work.join("build");
    let list = release::build_release(ctx, &built)?;
    if let Some(signed) = request.expect
        && list != signed
    {
        bail!(
            "this commit builds the release whose list's SHA-256 is {list}, not {signed}, the one \
             reviewed and signed: no image was made"
        );
    }
    // The build pinned the release root for every build of this run: the
    // live system trusts it, as the release does.
    let root = release::production_root(ctx)?;
    let (_, trusted) = release::trusted_root(ctx)?;
    if std::fs::read(&trusted).context(|| format!("reading {}", trusted.display()))? != root {
        bail!("the images would not trust {REPO}/metadata/1.root.json");
    }
    let medium = medium_in(work);
    let tree = ctx.out.join(BUILD_TREE);
    let ca = release_secure_boot::require_keys(ctx)?.join("ca.pem");
    step(&format!("Reading Dukovo {} as {URL} serves it", request.version));
    // The build's boot programs carry the test signature; the release's
    // carry the YubiKey's, which are the server's to give.
    let tool = release::tool(ctx)?;
    let list = built.join(BUILD_FILES[1]);
    let mut fetch = release_secure_boot::served_command(ctx, &tool, "fetch", &tree, &list, &ca);
    process::run(ctx, &mut fetch)?;
    let signed = built.join(SIGNED_LIST);
    release::list_tree(ctx, &tree, &signed)?;
    process::run(ctx, &mut medium_command(ctx, &tool, &tree, &signed, &ca, &medium))?;
    process::create_dir(out)?;
    let overrides = Overrides { release: Some(medium), ..Overrides::default() };
    for kind in KINDS {
        let image = image::build_release(ctx, Profile::Release, kind, &overrides)?;
        let to = out.join(image::file_name(kind));
        std::fs::rename(&image, &to)
            .context(|| format!("moving {} to {}", image.display(), to.display()))?;
    }
    Ok(())
}

/// What the images made in `work` carry of the update server's.
fn medium_in(work: &Path) -> PathBuf {
    work.join("release")
}

/// Signs the checksums of the images in `out` on the YubiKey, by the root of
/// what they carry, which [`make`] left in `work`.
fn sign(ctx: &Ctx, request: &Request, work: &Path, out: &Path) -> Result<()> {
    let mut sums = Command::new(release::tool(ctx)?);
    sums.arg("sums")
        .arg("--root")
        .arg(medium_in(work).join("metadata/root.json"))
        .arg("--yubikey-helper")
        .arg(ctx.root.join(crate::catalog::YUBIKEY_HELPER))
        .args(request.serial.map(|serial| ["--serial", serial]).into_iter().flatten())
        .args(["--version", request.version])
        .arg("--out")
        .arg(out)
        .arg("--record")
        .arg(entry_paths(ctx, request.version).0)
        // The release was reviewed whole before it was signed, and the
        // images carry it as the server serves it.
        .args(request.expect.map(|_| "--yes"))
        .args(KINDS.map(|kind| out.join(image::file_name(kind))));
    // The terminal, for the version to be typed and the YubiKey's PIN.
    process::run(ctx, &mut sums)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_images_are_asked_for_by_version_and_signed_on_a_yubikey_named_or_plugged_in() {
        let plugged =
            Request { version: "1.0.0-alpha.1", serial: None, expect: None, unsigned: false };
        assert_eq!(request(&["1.0.0-alpha.1"]).unwrap(), plugged);
        let named = Request { serial: Some("38775519"), ..request(&["1.0.0-alpha.1"]).unwrap() };
        assert_eq!(request(&["1.0.0-alpha.1", "--serial", "38775519"]).unwrap(), named);
        let list = "7c".repeat(32);
        let expected = Request { expect: Some(list.as_str()), ..plugged };
        assert_eq!(request(&["1.0.0-alpha.1", "--expect", &list]).unwrap(), expected);
        // As the run in the container is asked.
        let unsigned = Request { unsigned: true, ..expected };
        assert_eq!(request(&["1.0.0-alpha.1", "--unsigned", "--expect", &list]).unwrap(), unsigned);
        for wrong in [
            &[][..],
            &["--serial", "1"],
            &["1.0.0", "--serial"],
            &["1.0.0", "x"],
            &["1.0.0", "--expect", "7c"],
            &["1.0.0", "--expect", &"7C".repeat(32)],
        ] {
            assert!(request(wrong).is_err(), "{wrong:?}");
        }
    }

    /// The release keys' PEM files, which a download's checksums are
    /// checked with, are the keys the key ceremony kept.
    #[test]
    fn each_release_keys_pem_is_the_key_its_file_holds() {
        let keys = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(REPO).join("keys");
        let mut checked = 0;
        for entry in std::fs::read_dir(&keys).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            if !name.starts_with("yubikey-") || path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let held: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let pem = std::fs::read_to_string(path.with_extension("pem")).unwrap();
            assert_eq!(held["key"]["keyval"]["public"].as_str(), Some(pem.as_str()), "{name}");
            checked += 1;
        }
        // Two, or one between a YubiKey's loss and its replacement.
        assert!((1..=2).contains(&checked), "{checked} YubiKeys' keys");
    }

    #[test]
    fn the_medium_is_laid_out_from_the_production_root_and_refuses_what_the_ca_did_not_sign() {
        let ctx = Ctx {
            root: PathBuf::from("/src"),
            out: PathBuf::from("/src/out"),
            target: PathBuf::from("/src/target"),
            config: crate::config::Config::default(),
            verbose: false,
        };
        let cmd = medium_command(
            &ctx,
            Path::new("/bin/system-release"),
            Path::new("/tree"),
            Path::new("/build/system-signed.json"),
            Path::new("/src/releases/keys/secure-boot/ca.pem"),
            Path::new("/work/release"),
        );
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
        assert_eq!(
            args,
            [
                "medium",
                "--root",
                "/src/releases/metadata/1.root.json",
                "--tree",
                "/tree",
                "--secure-boot-ca",
                "/src/releases/keys/secure-boot/ca.pem",
                "--out",
                "/work/release",
                URL,
                "/build/system-signed.json",
            ]
        );
    }
}
