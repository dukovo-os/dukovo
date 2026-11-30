// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob release publish VERSION [--notes-from main]` and `ob release notes
//! VERSION`: a signed release's GitHub page, the last step of a release
//! (ADR 0783), after `ob release sign`, `deploy` and `images`.
//!
//! `publish` checks the install images in `out/release-images/VERSION`
//! as a tester would, with `openssl` and `sha256sum`, sends a signature
//! the Rekor log has not answered for yet (`ob release record`), pushes the
//! annotated tag `vVERSION` on the commit the release was signed from,
//! creates the GitHub release with the notes ([`crate::release_notes`])
//! and the four files, or completes one that is there, and then checks
//! GitHub's SHA-256 of each file against `SHA256SUMS`. A version with a
//! pre-release part, such as 1.0.0-alpha.2, is a GitHub pre-release, so
//! that the repository names no release as its latest before 1.0.0. Run
//! again, it does only what is missing: it uploads a file again only when
//! GitHub's copy differs, and writes the notes only when they differ.
//! `--notes-from main` takes the notes from main's file, for a fix that
//! merged after the tag. It prints the release's address last.
//!
//! When it stops at the images' check, they are not the ones `ob release
//! images` signed; when it stops at the tag, `vVERSION` is on another
//! commit on GitHub, which is never moved.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::catalog_pr::{GITHUB, gh_ready};
use crate::process::{self, step};
use sha2::Digest as _;

use crate::{Context as _, Ctx, Error, Result, bail};

/// The names of the files a release's GitHub page has, in the order they
/// are uploaded: `image::file_name`'s stick and ISO of `version`, the
/// checksums, and their signature on YubiKey `serial`.
pub(crate) fn asset_names(version: &str, serial: u64) -> [String; 4] {
    [
        format!("dukovo-{version}-x86_64.img"),
        format!("dukovo-{version}-x86_64.iso"),
        "SHA256SUMS".into(),
        signature_name(serial),
    ]
}

/// The checksums' signature on YubiKey `serial`, as system-release sums
/// names it.
fn signature_name(serial: u64) -> String {
    format!("SHA256SUMS.yubikey-{serial}.sig")
}

/// Whether `version` has a pre-release part (`1.0.0-alpha.2`), which
/// makes its GitHub release a pre-release.
pub(crate) fn is_prerelease(version: &str) -> bool {
    version.split('+').next().is_some_and(|release| release.contains('-'))
}

/// The tag of `version`.
pub(crate) fn tag(version: &str) -> String {
    format!("v{version}")
}

/// The address of `version`'s GitHub release.
pub(crate) fn release_url(version: &str) -> String {
    format!("https://github.com/{GITHUB}/releases/tag/{}", tag(version))
}

/// `ob release publish VERSION [--notes-from main]`.
pub fn publish(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let (version, from_main) = match args {
        [version] if !version.starts_with('-') => (*version, false),
        [version, "--notes-from", "main"] if !version.starts_with('-') => (*version, true),
        _ => bail!("usage: ./ob release publish <version> [--notes-from main]"),
    };
    let commit = signed_commit(ctx, version)?;
    let images = ctx.out.join("release-images").join(version);
    let serial = images_serial(&images).ok_or_else(|| {
        Error::new(format!("{} holds no signed checksums", ctx.display(&images)))
            .hint(format!("`./ob release images {version}` makes and signs them"))
    })?;
    gh_ready(ctx, "the release is published on GitHub")?;
    let sums = check_images(ctx, &images, version, serial, &commit)?;
    let source = if from_main {
        git_text(ctx, &["fetch", "--quiet", "origin", "main"])?;
        "origin/main"
    } else {
        commit.as_str()
    };
    let notes = notes_at(ctx, source, version, serial)?;
    // A release goes out with both signatures in the public log: one whose
    // sending failed after it was signed is sent now.
    crate::release_sign::record(ctx, version)?;
    push_tag(ctx, version, &commit)?;
    let files: Vec<PathBuf> =
        asset_names(version, serial).iter().map(|name| images.join(name)).collect();
    let notes_file = images.join("notes.md");
    std::fs::write(&notes_file, &notes).context(|| format!("writing {}", notes_file.display()))?;
    match release(ctx, version)? {
        None => create_release(ctx, version, &notes_file, &files)?,
        Some(page) => complete_release(ctx, version, &page, &notes, &notes_file, &files, &sums)?,
    }
    let Some(page) = release(ctx, version)? else {
        bail!("GitHub has no release {} after it was made", tag(version));
    };
    let wrong = differing_assets(&page, &files, &sums)?;
    if !wrong.is_empty() {
        bail!("GitHub's copies of {} differ from the signed ones", wrong.join(", "));
    }
    step(&format!("GitHub's copies of the {} files are the signed ones", files.len()));
    println!("{}", release_url(version));
    Ok(())
}

/// `ob release notes VERSION`: the notes as `publish` puts them on the
/// release's page, for the YubiKey that signed the images' checksums.
pub fn notes(ctx: &Ctx, args: &[&str]) -> Result<()> {
    let [version] = args else { bail!("usage: ./ob release notes <version>") };
    let images = ctx.out.join("release-images").join(version);
    let serial = match images_serial(&images) {
        Some(serial) => serial,
        None => published_serial(ctx, version)?.ok_or_else(|| {
            Error::new(format!(
                "Dukovo {version}'s checksums are signed neither here nor on GitHub"
            ))
            .hint("the download section names the YubiKey that signed them")
        })?,
    };
    print!("{}", crate::release_notes::read_published(ctx, version, serial)?);
    Ok(())
}

/// The commit the release `version` in `out/release-sign/VERSION` was
/// built from, as its list says: the commit its tag goes on.
fn signed_commit(ctx: &Ctx, version: &str) -> Result<String> {
    let Some(list) = signed_list(ctx, version) else {
        return Err(Error::new(format!("Dukovo {version} is not signed here")).hint(format!(
            "`./ob release sign {version}` signs it into out/release-sign/{version}"
        )));
    };
    let listed: Value = serde_json::from_slice(
        &std::fs::read(&list).context(|| format!("reading {}", list.display()))?,
    )
    .map_err(|err| Error::new(format!("{}: {err}", list.display())))?;
    match listed["commit"].as_str() {
        Some(commit) if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(commit.to_string())
        }
        _ => bail!("{} names no commit", list.display()),
    }
}

/// The release list of `version` that `ob release sign` signed into
/// `out/release-sign/VERSION`, `targets/system/SHA256.VERSION.json`.
pub(crate) fn signed_list(ctx: &Ctx, version: &str) -> Option<PathBuf> {
    let folder = ctx.out.join("release-sign").join(version).join("targets/system");
    let suffix = format!(".{version}.json");
    std::fs::read_dir(folder).ok()?.filter_map(|entry| entry.ok().map(|entry| entry.path())).find(
        |path| path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(&suffix)),
    )
}

/// The serial of the YubiKey whose signature of the checksums is in
/// `images`, by the signature's name.
pub(crate) fn images_serial(images: &Path) -> Option<u64> {
    std::fs::read_dir(images).ok()?.find_map(|entry| {
        let name = entry.ok()?.file_name().into_string().ok()?;
        name.strip_prefix("SHA256SUMS.yubikey-")?.strip_suffix(".sig")?.parse().ok()
    })
}

/// The serial of the YubiKey whose signature `version`'s GitHub release
/// has, if it has one.
fn published_serial(ctx: &Ctx, version: &str) -> Result<Option<u64>> {
    Ok(release(ctx, version)?.and_then(|page| {
        page["assets"].as_array()?.iter().find_map(|asset| {
            let name = asset["name"].as_str()?;
            name.strip_prefix("SHA256SUMS.yubikey-")?.strip_suffix(".sig")?.parse().ok()
        })
    }))
}

/// Checks the images in `images` as a tester does: the checksums'
/// signature with the YubiKey's key as the release's commit holds it, and
/// each image against the checksums. Gives the checksums by file name.
pub(crate) fn check_images(
    ctx: &Ctx,
    images: &Path,
    version: &str,
    serial: u64,
    commit: &str,
) -> Result<Vec<(String, String)>> {
    let names = asset_names(version, serial);
    for name in &names {
        if !images.join(name).is_file() {
            bail!("{} is not there", ctx.display(&images.join(name)));
        }
    }
    let key = images.join(format!("yubikey-{serial}.pem"));
    let pem = git_text(ctx, &["show", &format!("{commit}:releases/keys/yubikey-{serial}.pem")])?;
    std::fs::write(&key, format!("{pem}\n")).context(|| format!("writing {}", key.display()))?;
    step("Checking the images as a tester does");
    let mut verify = Command::new("openssl");
    verify.current_dir(images).args(["dgst", "-sha256", "-verify"]).arg(&key).args([
        "-signature",
        &signature_name(serial),
        "SHA256SUMS",
    ]);
    let verified = process::output(ctx, &mut verify);
    let _ = std::fs::remove_file(&key);
    verified.map_err(|err| {
        err.hint("the checksums are not the ones the YubiKey signed: make the images again")
    })?;
    let mut check = Command::new("sha256sum");
    check.current_dir(images).args(["-c", "--ignore-missing", "SHA256SUMS"]);
    process::output(ctx, &mut check)?;
    let text = std::fs::read_to_string(images.join("SHA256SUMS"))
        .context(|| "reading SHA256SUMS".to_string())?;
    let mut sums: Vec<(String, String)> = text
        .lines()
        .filter_map(|line| {
            let (sum, name) = line.split_once("  ")?;
            Some((name.to_string(), sum.to_string()))
        })
        .collect();
    for name in &names[2..] {
        let bytes = std::fs::read(images.join(name)).context(|| format!("reading {name}"))?;
        sums.push((name.clone(), crate::identity::hex(&sha2::Sha256::digest(bytes))));
    }
    for name in &names[..2] {
        if !sums.iter().any(|(listed, _)| listed == name) {
            bail!("SHA256SUMS does not list {name}");
        }
    }
    Ok(sums)
}

/// The notes of `version` at `source`, a commit or `origin/main`, as the
/// release's page shows them.
pub(crate) fn notes_at(ctx: &Ctx, source: &str, version: &str, serial: u64) -> Result<String> {
    let path = format!("{}/{version}.md", crate::release_notes::DIR);
    let text = git_text(ctx, &["show", &format!("{source}:{path}")]).map_err(|err| {
        err.hint(format!("{path} is written in the pull request that bumps the version"))
    })?;
    if let Some(problem) = crate::release_notes::problem(&text) {
        bail!("{path} at {source}: {problem}");
    }
    Ok(crate::release_notes::published(&format!("{text}\n"), version, serial))
}

/// Pushes the annotated tag of `version` on `commit`, unless GitHub has it
/// there already. A tag GitHub has on another commit is never moved.
fn push_tag(ctx: &Ctx, version: &str, commit: &str) -> Result<()> {
    let tag = tag(version);
    let remote = git_text(ctx, &["ls-remote", "origin", &format!("refs/tags/{tag}^{{}}")])?;
    if let Some(at) = remote.split_whitespace().next() {
        if at == commit {
            return Ok(());
        }
        bail!(
            "GitHub has {tag} on commit {at}, not on {commit}, the release's: a tag is never moved"
        );
    }
    let local =
        git_text(ctx, &["rev-parse", "-q", "--verify", &format!("refs/tags/{tag}^{{commit}}")])
            .ok();
    match local.as_deref() {
        Some(at) if at == commit => {}
        Some(at) => bail!(
            "this checkout has {tag} on commit {at}, not on {commit}: remove it with `git tag -d {tag}`"
        ),
        None => {
            git_text(ctx, &["tag", "-a", &tag, "-m", &format!("Dukovo {version}"), commit])?;
        }
    }
    step(&format!("Pushing the tag {tag}"));
    git_text(ctx, &["push", "origin", &format!("refs/tags/{tag}")]).map(drop)
}

/// `version`'s GitHub release, or `None` when there is none.
pub(crate) fn release(ctx: &Ctx, version: &str) -> Result<Option<Value>> {
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root)
        .args(["api", &format!("repos/{GITHUB}/releases/tags/{}", tag(version))]);
    let output = cmd.output().map_err(|err| Error::new(format!("running gh: {err}")))?;
    if output.status.success() {
        return serde_json::from_slice(&output.stdout)
            .map(Some)
            .map_err(|err| Error::new(format!("GitHub's release {}: {err}", tag(version))));
    }
    // A release that is not found is the one failure that is an answer.
    let said = String::from_utf8_lossy(&output.stderr);
    if said.contains("HTTP 404") {
        return Ok(None);
    }
    bail!("GitHub did not say whether it has the release {}: {}", tag(version), said.trim())
}

fn create_release(ctx: &Ctx, version: &str, notes: &Path, files: &[PathBuf]) -> Result<()> {
    step(&format!("Publishing Dukovo {version} on GitHub, with its {} files", files.len()));
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root)
        .args(["release", "create", &tag(version), "-R", GITHUB, "--verify-tag"])
        .args(["--title", &format!("Dukovo {version}"), "--notes-file"])
        .arg(notes)
        .args(is_prerelease(version).then_some("--prerelease"))
        .args(files);
    process::output(ctx, &mut cmd).map(drop)
}

/// Uploads to the release `page` what it lacks or holds otherwise than
/// `sums` say, and writes `notes` when its notes are others.
fn complete_release(
    ctx: &Ctx,
    version: &str,
    page: &Value,
    notes: &str,
    notes_file: &Path,
    files: &[PathBuf],
    sums: &[(String, String)],
) -> Result<()> {
    if !same_notes(page["body"].as_str().unwrap_or_default(), notes) {
        step(&format!("Writing the notes of Dukovo {version}'s GitHub release"));
        let mut cmd = Command::new("gh");
        cmd.current_dir(&ctx.root)
            .args(["release", "edit", &tag(version), "-R", GITHUB, "--notes-file"])
            .arg(notes_file);
        process::output(ctx, &mut cmd)?;
    }
    let wrong = differing_assets(page, files, sums)?;
    let uploads: Vec<&PathBuf> =
        files.iter().filter(|file| wrong.iter().any(|name| file.ends_with(name))).collect();
    if uploads.is_empty() {
        return Ok(());
    }
    step(&format!("Uploading {} to Dukovo {version}'s GitHub release", wrong.join(", ")));
    let mut cmd = Command::new("gh");
    cmd.current_dir(&ctx.root)
        .args(["release", "upload", &tag(version), "-R", GITHUB, "--clobber"])
        .args(uploads);
    process::output(ctx, &mut cmd).map(drop)
}

/// The names of `files` the release `page` lacks, or holds with another
/// SHA-256 than `sums` give. GitHub gives each file's as `sha256:HEX`.
fn differing_assets(
    page: &Value,
    files: &[PathBuf],
    sums: &[(String, String)],
) -> Result<Vec<String>> {
    let assets = page["assets"].as_array().map_or_default(Vec::as_slice);
    let mut differing = Vec::new();
    for file in files {
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let Some((_, sum)) = sums.iter().find(|(listed, _)| listed == name) else {
            bail!("no checksum of {name}");
        };
        let held = assets
            .iter()
            .find(|asset| asset["name"] == name)
            .and_then(|asset| asset["digest"].as_str());
        if held != Some(format!("sha256:{sum}").as_str()) {
            differing.push(name.to_string());
        }
    }
    Ok(differing)
}

/// Whether GitHub's notes `held` are `notes`: GitHub keeps what it was
/// given, but may end lines with CR LF and drop the last newline.
pub(crate) fn same_notes(held: &str, notes: &str) -> bool {
    held.replace("\r\n", "\n").trim_end() == notes.trim_end()
}

/// What `git ARGS` prints in the checkout, trimmed.
fn git_text(ctx: &Ctx, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(&ctx.root).args(args);
    let output = process::output(ctx, &mut cmd)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_release_page_has_the_stick_the_iso_the_checksums_and_their_signature() {
        let names = asset_names(crate::VERSION, 38_775_539);
        assert_eq!(names[0], crate::image::file_name(crate::image::Kind::Stick));
        assert_eq!(names[1], crate::image::file_name(crate::image::Kind::Iso));
        assert_eq!(
            names[2..],
            ["SHA256SUMS".to_string(), "SHA256SUMS.yubikey-38775539.sig".to_string()]
        );
        assert_eq!(
            release_url("1.0.0-alpha.2"),
            "https://github.com/dukovo-os/dukovo/releases/tag/v1.0.0-alpha.2"
        );
    }

    #[test]
    fn a_version_with_a_pre_release_part_is_a_pre_release() {
        assert!(is_prerelease("1.0.0-alpha.2") && is_prerelease("1.0.0-rc.1+b5"));
        assert!(!is_prerelease("1.0.0") && !is_prerelease("1.0.0+build-7"));
    }

    #[test]
    fn publishing_again_uploads_only_what_github_lacks_or_holds_otherwise() {
        let files: Vec<PathBuf> =
            asset_names("1.0.0-alpha.2", 7).iter().map(|n| Path::new("/i").join(n)).collect();
        let sums: Vec<(String, String)> = asset_names("1.0.0-alpha.2", 7)
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), format!("{i}{i}")))
            .collect();
        let asset = |name: &str, digest: &str| json!({ "name": name, "digest": digest });
        let whole = json!({ "assets": [
            asset("dukovo-1.0.0-alpha.2-x86_64.img", "sha256:00"),
            asset("dukovo-1.0.0-alpha.2-x86_64.iso", "sha256:11"),
            asset("SHA256SUMS", "sha256:22"),
            asset("SHA256SUMS.yubikey-7.sig", "sha256:33"),
        ]});
        assert!(differing_assets(&whole, &files, &sums).unwrap().is_empty());
        let partial = json!({ "assets": [
            asset("dukovo-1.0.0-alpha.2-x86_64.img", "sha256:99"),
            asset("SHA256SUMS", "sha256:22"),
            asset("SHA256SUMS.yubikey-7.sig", ""),
        ]});
        assert_eq!(
            differing_assets(&partial, &files, &sums).unwrap(),
            [
                "dukovo-1.0.0-alpha.2-x86_64.img",
                "dukovo-1.0.0-alpha.2-x86_64.iso",
                "SHA256SUMS.yubikey-7.sig"
            ]
        );
    }

    #[test]
    fn notes_github_holds_with_other_line_ends_are_the_same_notes() {
        assert!(same_notes("A.\r\n\r\nB.", "A.\n\nB.\n"));
        assert!(!same_notes("A.\n\nB.", "A.\n\nC.\n"));
    }

    #[test]
    fn the_serial_is_read_from_the_signatures_name() {
        let dir = std::env::temp_dir().join(format!("ob-release-publish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(images_serial(&dir), None);
        std::fs::write(dir.join("SHA256SUMS"), "").unwrap();
        std::fs::write(dir.join("SHA256SUMS.yubikey-38775539.sig"), "").unwrap();
        assert_eq!(images_serial(&dir), Some(38_775_539));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
