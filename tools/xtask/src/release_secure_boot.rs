// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secure Boot on `ob release`: the key ceremony that makes the keys the
//! project signs boot programs with, the step of `ob release sign` that
//! signs them, and `ob release verify-build`, with which anyone checks
//! that a signed release is the build of its commit (ADRs 0965 and 0966).
//!
//! The ceremony is `ob release key secure-boot`, with both YubiKeys
//! plugged in. tools/yubikey-piv.py makes the CA in slot 93 of both and
//! each YubiKey's signing key in slot 94, each signing key is certified
//! by the other YubiKey's copy of the CA, and system-release checks what
//! was made. The certificates are kept in [`KEYS`]; no private key leaves
//! a YubiKey, and the CA's is thrown away once it is in both. The
//! ceremony ends by proposing the certificates to main in a pull request
//! with auto-merge on ([`propose`], `ob release key secure-boot pr`), as
//! `ob catalog pr` proposes a catalog signing.
//!
//! `ob release sign` signs the boot programs of its tree with
//! [`sign_boot_programs`]: system-release strips each program's test
//! signature, checks what is left against the tree CI built, and signs
//! with slot 94. `verify-build` goes the other way, from the release the
//! update server serves back to the build of this checkout.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::catalog_pr::{self, Proposal, gh_ready};
use crate::process::{self, step};
use crate::release::{self, BUILD_FILES, BUILD_TREE, REPO, URL};
use crate::release_sign::{git, text, unchanged};
use crate::{Context, Ctx, Error, Result, VERSION, bail};

/// Where the CA's and the signing keys' certificates are kept, below the
/// source tree's root.
pub const KEYS: &str = "releases/keys/secure-boot";

/// Where `verify-build` leaves what it builds, below `out/`.
const VERIFY_DIR: &str = "release-verify";

/// The branch the certificates are proposed from.
const BRANCH: &str = "secure-boot-keys";

/// The pull request's title, and its commit's subject.
const SUBJECT: &str = "Secure Boot: the release CA and the YubiKeys' signing certificates";

/// What the step of `sign` tells before it asks for a touch. `serial` is
/// the YubiKey `--serial` names, or none when the one plugged in signs.
pub(crate) fn preview(serial: Option<&str>) -> String {
    let on =
        serial.map_or_else(|| "the YubiKey plugged in".to_string(), |s| format!("YubiKey {s}"));
    format!(
        "Secure Boot: signs boot.efi, dukovo.efi, live.efi and the memory test on {on} (one PIN, \
         a touch or two)"
    )
}

/// The name on the signing certificate of the YubiKey `serial`, which
/// system-release's `check-keys` expects.
fn signing_name(serial: u64) -> String {
    format!("Dukovo Secure Boot signing (YubiKey {serial})")
}

/// The certificates in `dir`, [`KEYS`], as paths from the tree's root, in
/// order: all of them, and those that differ from the commit `base`'s.
fn certificates(ctx: &Ctx, dir: &Path, base: &str) -> Result<(Vec<String>, Vec<String>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).context(|| format!("reading {}", dir.display()))? {
        let name = entry.context(|| format!("reading {}", dir.display()))?.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".pem") || name.ends_with(".der") {
            files.push(format!("{KEYS}/{name}"));
        }
    }
    files.sort();
    let mut changed = Vec::new();
    for file in &files {
        let ours = std::fs::read(ctx.root.join(file)).context(|| format!("reading {file}"))?;
        if catalog_pr::file_at(ctx, base, file)?.as_deref() != Some(ours.as_slice()) {
            changed.push(file.clone());
        }
    }
    Ok((files, changed))
}

/// Refuses when the ceremony was held already: its CA is in both
/// YubiKeys, and another would leave one that no certificate names.
fn refuse_if_made(ctx: &Ctx, dir: &Path) -> Result<()> {
    if dir.join("ca.pem").exists() {
        return Err(Error::new(format!(
            "{} is there already: the Secure Boot CA was made",
            ctx.display(&dir.join("ca.pem"))
        ))
        .hint(
            "docs/handbook/src/keys-and-incidents.md says what to do when a signing key or the CA is \
             lost",
        ));
    }
    Ok(())
}

/// Requires the certificates of a ceremony, as `sign` and `verify-build`
/// need them: the CA and the signing keys' are checked by system-release.
pub(crate) fn require_keys(ctx: &Ctx) -> Result<PathBuf> {
    let dir = ctx.root.join(KEYS);
    if !dir.join("ca.pem").is_file() {
        return Err(Error::new(format!("{KEYS}/ca.pem is not there yet"))
            .hint("`./ob release key secure-boot` is the ceremony that makes it"));
    }
    Ok(dir)
}

/// `ob release key secure-boot [--replace]`: the key ceremony for Secure
/// Boot, which refuses when its CA is kept already. With `replace`, the
/// YubiKeys' slots 93 and 94 are written over, which the runbook's lost
/// CA needs once the old certificates are taken out of the tree.
pub fn key(ctx: &Ctx, replace: bool) -> Result<()> {
    let dir = ctx.root.join(KEYS);
    refuse_if_made(ctx, &dir)?;
    // Asked before the ceremony, so that it is not left unproposed.
    gh_ready(ctx, "the certificates are proposed")?;
    catalog_pr::identity(ctx)?;
    let helper = ctx.root.join(crate::catalog::YUBIKEY_HELPER);
    let tool = release::tool(ctx)?;
    ceremony(ctx, &helper, &tool, &dir, replace)?;
    propose(ctx).map_err(|err| {
        err.hint("the keys are made: `./ob release key secure-boot pr` proposes their certificates")
    })
}

/// `ob release key secure-boot pr`, and the ceremony's last step: proposes
/// the certificates in [`KEYS`] to main in a pull request with auto-merge
/// on, as `ob catalog pr` proposes a signing, so that the tree releases
/// are signed from holds them. The commit is built on `origin/main` with
/// an index of its own; the files are then staged in the checkout. An open
/// pull request from [`BRANCH`] is named again. Prints its URL last.
pub fn propose(ctx: &Ctx) -> Result<()> {
    let dir = require_keys(ctx)?;
    gh_ready(ctx, "the certificates are proposed")?;
    let identity = catalog_pr::identity(ctx)?;
    step("Fetching main");
    process::output(ctx, git(ctx).args(["fetch", "--quiet", "origin", "main"]))?;
    let base = text(ctx, git(ctx).args(["rev-parse", "--verify", "origin/main^{commit}"]))?;
    let (files, changed) = certificates(ctx, &dir, &base)?;
    if changed.is_empty() {
        catalog_pr::stage(ctx, &files)?;
        println!("{KEYS} is main's: nothing to propose");
        return Ok(());
    }
    if let Some(url) = catalog_pr::open_pull(ctx, BRANCH)? {
        catalog_pr::stage(ctx, &files)?;
        println!("The certificates are proposed already:");
        println!("{url}");
        return Ok(());
    }
    let ca = process::sha256(ctx, &dir.join("ca.der"))?;
    let message = format!(
        "{SUBJECT}\n\nThe certificates of the Secure Boot key ceremony (releases/README.md): \
         the CA that signs\nDukovo's boot programs, kept in slot 93 of both release YubiKeys, \
         and each YubiKey's\nsigning key in slot 94, certified by the other YubiKey's copy of \
         the CA. system-release\nsecure-boot check-keys checked them against the YubiKeys. \
         The CA certificate's SHA-256\nis {ca}.\n\nSigned-off-by: {identity}\n"
    );
    let body = format!(
        "The certificates of the Secure Boot key ceremony, which `./ob release key secure-boot` \
         made and checked against both release YubiKeys.\n\n- CA certificate SHA-256: \
         `{ca}`\n- Files: {}\n",
        changed.iter().map(|file| format!("`{file}`")).collect::<Vec<_>>().join(", ")
    );
    let out = ctx.out.join("release-key");
    process::create_dir(&out)?;
    let commit = catalog_pr::commit(ctx, &out.join("pr.index"), &base, &changed, &message)?;
    let url = catalog_pr::push_and_open(
        ctx,
        &out,
        &Proposal {
            commit: &commit,
            branch: BRANCH,
            subject: SUBJECT,
            message: &message,
            body: &body,
            again: "./ob release key secure-boot pr",
        },
    )?;
    catalog_pr::stage(ctx, &files)?;
    println!("The certificates are proposed, and merge when the checks pass:");
    println!("{url}");
    Ok(())
}

/// The ceremony's steps, each printed before it runs, with `helper` for
/// the YubiKeys and `tool`, system-release, to check the result:
///
/// 1. the CA, made and put in slot 93 of both YubiKeys;
/// 2. for each YubiKey, its signing key in slot 94, and its certificate,
///    which the other YubiKey's CA signs, so that each copy of the CA is
///    used once and proved;
/// 3. system-release's `check-keys`.
///
/// `replace` has the helper write over slots that hold keys.
fn ceremony(ctx: &Ctx, helper: &Path, tool: &Path, dir: &Path, replace: bool) -> Result<()> {
    let serials = plugged(ctx, helper)?;
    let [a, b] = serials.as_slice() else {
        bail!(
            "the ceremony needs both YubiKeys plugged in, and no others: {} found",
            serials.len()
        );
    };
    process::create_dir(dir)?;
    let helper_with = |words: &[String]| {
        let mut cmd = Command::new(helper);
        cmd.args(words);
        cmd
    };
    step(&format!("Making the Secure Boot CA in slot 93 of YubiKeys {a} and {b}"));
    let over = replace.then(|| "--replace".to_string());
    let words: Vec<String> = ["secure-boot-ca".to_string()]
        .into_iter()
        .chain(over.clone())
        .chain([a.to_string(), b.to_string()])
        .collect();
    let ca = capture(ctx, &mut helper_with(&words), b"")?;
    let ca_pem = dir.join("ca.pem");
    write(&ca_pem, &pem(&ca, "CERTIFICATE")?)?;
    let after_ca = |err: Error| {
        err.hint(format!(
            "the CA is made and in {KEYS}/ca.pem: the steps still to do are in releases/README.md"
        ))
    };
    let der = dir.join("ca.der");
    let mut convert = Command::new("openssl");
    convert.args(["x509", "-outform", "DER", "-in"]).arg(&ca_pem).arg("-out").arg(&der);
    process::output(ctx, &mut convert).map_err(after_ca)?;
    for (serial, ca_serial) in [(*a, *b), (*b, *a)] {
        step(&format!("Making the Secure Boot signing key in slot 94 of YubiKey {serial}"));
        let words: Vec<String> = ["secure-boot-key".to_string()]
            .into_iter()
            .chain(over.clone())
            .chain([serial.to_string()])
            .collect();
        let public = capture(ctx, &mut helper_with(&words), b"").map_err(after_ca)?;
        let public = pem(&public, "PUBLIC KEY").map_err(after_ca)?;
        step(&format!(
            "Certifying YubiKey {serial}'s signing key with the CA in slot 93 of YubiKey {ca_serial}"
        ));
        let words =
            ["certify".into(), ca_serial.to_string(), "--subject".into(), signing_name(serial)];
        let certificate =
            capture(ctx, &mut helper_with(&words), public.as_bytes()).map_err(after_ca)?;
        let certificate = pem(&certificate, "CERTIFICATE").map_err(after_ca)?;
        write(&dir.join(format!("yubikey-{serial}.pem")), &certificate).map_err(after_ca)?;
    }
    step("Checking the certificates against the YubiKeys");
    let mut check = Command::new(tool);
    check.args(["secure-boot", "check-keys", "--yubikey-helper"]).arg(helper).arg("--dir").arg(dir);
    process::run(ctx, &mut check).map_err(after_ca)?;
    println!("Record the CA certificate's SHA-256 above in the runbook.");
    Ok(())
}

/// The serial numbers of the YubiKeys plugged in, from the helper.
fn plugged(ctx: &Ctx, helper: &Path) -> Result<Vec<u64>> {
    let text = capture(ctx, Command::new(helper).arg("list"), b"")?;
    text.lines()
        .map(|line| {
            line.trim().parse().map_err(|_| {
                Error::new(format!("{} listed `{line}`, not a serial number", helper.display()))
            })
        })
        .collect()
}

/// What `cmd` prints, with `input` on its standard input. Its prompts, on
/// the standard error, go to the terminal for the PIN and the touch.
fn capture(ctx: &Ctx, cmd: &mut Command, input: &[u8]) -> Result<String> {
    if ctx.verbose {
        eprintln!("+ {}", process::render(cmd));
    }
    let program = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| process::spawn_error(&program, &err))?;
    let sent = match child.stdin.take() {
        Some(mut stdin) => stdin.write_all(input),
        None => Ok(()),
    };
    let output = child.wait_with_output().map_err(|err| process::spawn_error(&program, &err))?;
    if !output.status.success() {
        return Err(Error::new(format!("`{}` failed ({})", process::render(cmd), output.status))
            .hint("the output above shows why"));
    }
    sent.map_err(|err| Error::new(format!("giving {program} its input: {err}")))?;
    String::from_utf8(output.stdout)
        .map_err(|_| Error::new(format!("{program} printed what is not text")))
}

/// `text` when it is one PEM block of `label`, which is what the helper
/// prints; the checks that follow are system-release's.
fn pem(text: &str, label: &str) -> Result<String> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let text = text.trim();
    if text.starts_with(&begin) && text.ends_with(&end) {
        Ok(format!("{text}\n"))
    } else {
        Err(Error::new(format!("the YubiKey helper did not print a {label} in PEM")))
    }
}

fn write(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).context(|| format!("writing {}", path.display()))
}

/// The step of `ob release sign` that signs the boot programs of `tree`
/// for Secure Boot, once the three builds agree: system-release signs
/// them on a YubiKey, after checking that each is the file `agreed`, the
/// list the three builds agreed on, names, and the list of the tree as it
/// is now goes to `signed`, for the release to be offered from.
pub(crate) fn sign_boot_programs(
    ctx: &Ctx,
    serial: Option<&str>,
    tree: &Path,
    agreed: &Path,
    signed: &Path,
) -> Result<()> {
    step(&preview(serial));
    let tool = release::tool(ctx)?;
    // The terminal, for the YubiKey's PIN and its touch.
    process::run(ctx, &mut sign_command(ctx, &tool, serial, tree, agreed)?)?;
    step("Listing the release again, with the signed boot programs");
    release::list_tree(ctx, tree, signed)
}

/// system-release's `secure-boot sign` of `tree`, whose release list is
/// `list`, on the YubiKey `serial` or the one plugged in, with the
/// certificates of the ceremony.
fn sign_command(
    ctx: &Ctx,
    tool: &Path,
    serial: Option<&str>,
    tree: &Path,
    list: &Path,
) -> Result<Command> {
    let mut sign = Command::new(tool);
    sign.args(["secure-boot", "sign", "--yubikey-helper"])
        .arg(ctx.root.join(crate::catalog::YUBIKEY_HELPER))
        .args(serial.map(|serial| ["--serial", serial]).into_iter().flatten())
        .arg("--keys")
        .arg(require_keys(ctx)?)
        .arg("--list")
        .arg(list)
        .arg("--tree")
        .arg(tree);
    Ok(sign)
}

/// system-release's `secure-boot` command `verb`, `fetch` or
/// `verify-build`, which read Dukovo's release as the update server serves
/// it and check it against the build in `tree`, whose release list is
/// `list`, and the CA in `ca`.
pub(crate) fn served_command(
    ctx: &Ctx,
    tool: &Path,
    verb: &str,
    tree: &Path,
    list: &Path,
    ca: &Path,
) -> Command {
    let mut cmd = Command::new(tool);
    cmd.args(["secure-boot", verb, "--root"])
        .arg(ctx.root.join(REPO).join("metadata/1.root.json"))
        .arg("--tree")
        .arg(tree)
        .arg("--list")
        .arg(list)
        .arg("--secure-boot-ca")
        .arg(ca)
        .arg(URL);
    cmd
}

/// `ob release verify-build VERSION`: reads Dukovo `version` as
/// updates.dukovo.org serves it, builds this checkout, and has
/// system-release check that the two are the same in everything but the
/// signatures on the boot programs, which it checks against the CA, so
/// that "signed" never hides "different". It signs nothing and needs no
/// YubiKey, and is how anyone checks a release against its source.
pub fn verify_build(ctx: &Ctx, version: &str) -> Result<()> {
    if version != VERSION {
        bail!(
            "this checkout builds Dukovo {VERSION}, not {version}: check out the commit the \
             release was signed from"
        );
    }
    let keys = require_keys(ctx)?;
    release::production_root(ctx)?;
    unchanged(ctx)?;
    let out = ctx.out.join(VERIFY_DIR);
    release::build_release(ctx, &out)?;
    step(&format!("Comparing it with Dukovo {version} as {URL} serves it"));
    let tool = release::tool(ctx)?;
    let tree = ctx.out.join(BUILD_TREE);
    let mut verify = served_command(
        ctx,
        &tool,
        "verify-build",
        &tree,
        &out.join(BUILD_FILES[1]),
        &keys.join("ca.pem"),
    );
    process::run(ctx, &mut verify)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ob-secure-boot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ctx(root: &Path) -> Ctx {
        Ctx {
            root: root.to_path_buf(),
            out: root.join("out"),
            target: root.join("target"),
            config: crate::config::Config::default(),
            verbose: false,
        }
    }

    #[test]
    fn the_certificates_proposed_are_those_main_lacks_or_holds_otherwise() {
        let dir = scratch("propose");
        let ctx = crate::catalog_pr::tests::checkout(&dir);
        let keys = ctx.root.join(KEYS);
        std::fs::create_dir_all(&keys).unwrap();
        for (name, text) in [("ca.pem", "ca"), ("ca.der", "der"), ("yubikey-1.pem", "one")] {
            std::fs::write(keys.join(name), text).unwrap();
        }
        // Not a certificate, so not proposed.
        std::fs::write(keys.join("notes.txt"), "notes").unwrap();
        let base = text(&ctx, git(&ctx).args(["rev-parse", "origin/main"])).unwrap();
        let (files, changed) = certificates(&ctx, &keys, &base).unwrap();
        let all = [
            "releases/keys/secure-boot/ca.der",
            "releases/keys/secure-boot/ca.pem",
            "releases/keys/secure-boot/yubikey-1.pem",
        ];
        assert_eq!(files, all);
        assert_eq!(changed, all);
        // Once main holds them, only one that differs is proposed.
        let message = "Keys\n\nSigned-off-by: Ann Example <ann@example.org>\n";
        let index = ctx.out.join("pr.index");
        std::fs::create_dir_all(&ctx.out).unwrap();
        let commit = crate::catalog_pr::commit(&ctx, &index, &base, &files, message).unwrap();
        std::fs::write(keys.join("yubikey-1.pem"), "changed").unwrap();
        let (_, changed) = certificates(&ctx, &keys, &commit).unwrap();
        assert_eq!(changed, ["releases/keys/secure-boot/yubikey-1.pem"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn script(path: &Path, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Whether openssl is here: the ceremony converts the CA with it. Off CI
    /// the tests that need it pass without it; on CI it is there.
    fn openssl_here() -> bool {
        let here = process::find_program("openssl").is_some();
        assert!(here || std::env::var_os("GITHUB_ACTIONS").is_none(), "openssl is missing on CI");
        if !here {
            eprintln!("note: openssl is not installed, so this test did nothing");
        }
        here
    }

    /// A self-signed certificate in PEM, which a fake helper prints as the CA.
    fn certificate(dir: &Path) -> PathBuf {
        let pem = dir.join("fake-ca.pem");
        let made = Command::new("openssl")
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"])
            .args(["-nodes", "-subj", "/CN=test", "-days", "2", "-keyout"])
            .arg(dir.join("fake-ca.key"))
            .arg("-out")
            .arg(&pem)
            .output()
            .unwrap();
        assert!(made.status.success());
        pem
    }

    /// A helper that logs each call, with the YubiKeys `serials` plugged
    /// in, printing what the real one prints for each command. `fail` names
    /// a command that exits non-zero.
    fn fake_helper(dir: &Path, serials: &str, fail: &str) -> PathBuf {
        let path = dir.join("helper");
        let (log, ca) = (dir.join("calls"), dir.join("fake-ca.pem"));
        script(
            &path,
            &format!(
                r#"echo "$*" >> {log}
[ "$1" = "{fail}" ] && exit 1
case "$1" in
list) for serial in {serials}; do echo $serial; done ;;
secure-boot-ca) cat {ca} ;;
secure-boot-key)
    printf -- '-----BEGIN PUBLIC KEY-----\nkey %s\n-----END PUBLIC KEY-----\n' "$2" ;;
certify)
    key=$(sed -n 2p)
    printf -- '-----BEGIN CERTIFICATE-----\n%s by %s\n-----END CERTIFICATE-----\n' "$key" "$2" ;;
esac
"#,
                log = log.display(),
                ca = ca.display()
            ),
        );
        path
    }

    fn fake_tool(dir: &Path) -> PathBuf {
        let path = dir.join("system-release");
        script(&path, &format!("echo \"system-release $*\" >> {}\n", dir.join("calls").display()));
        path
    }

    fn calls(dir: &Path) -> Vec<String> {
        // No log means nothing ran.
        let text = std::fs::read_to_string(dir.join("calls")).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn the_ceremony_runs_its_steps_in_order_and_keeps_what_they_print() {
        if !openssl_here() {
            return;
        }
        let dir = scratch("ceremony");
        certificate(&dir);
        let (helper, tool) = (fake_helper(&dir, "1001 2002", ""), fake_tool(&dir));
        let keys = dir.join("keys");

        ceremony(&ctx(&dir), &helper, &tool, &keys, false).unwrap();

        let name = |serial: u32| format!("Dukovo Secure Boot signing (YubiKey {serial})");
        let wanted = [
            "list".to_string(),
            "secure-boot-ca 1001 2002".to_string(),
            "secure-boot-key 1001".to_string(),
            format!("certify 2002 --subject {}", name(1001)),
            "secure-boot-key 2002".to_string(),
            format!("certify 1001 --subject {}", name(2002)),
            format!(
                "system-release secure-boot check-keys --yubikey-helper {} --dir {}",
                helper.display(),
                keys.display()
            ),
        ];
        assert_eq!(calls(&dir), wanted);
        let ca = std::fs::read_to_string(dir.join("fake-ca.pem")).unwrap();
        assert_eq!(std::fs::read_to_string(keys.join("ca.pem")).unwrap(), ca);
        // Each certificate was made for its own key by the other YubiKey's CA.
        let kept =
            |serial: u32| std::fs::read_to_string(keys.join(format!("yubikey-{serial}.pem")));
        assert!(kept(1001).unwrap().contains("key 1001 by 2002"));
        assert!(kept(2002).unwrap().contains("key 2002 by 1001"));
        // ca.der is the DER of ca.pem.
        let der = Command::new("openssl")
            .args(["x509", "-inform", "DER", "-outform", "PEM", "-in"])
            .arg(keys.join("ca.der"))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(der.stdout).unwrap(), ca);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_replacing_ceremony_has_the_helper_write_over_both_slots_it_makes() {
        if !openssl_here() {
            return;
        }
        let dir = scratch("replace");
        certificate(&dir);
        let (helper, tool) = (fake_helper(&dir, "1001 2002", ""), fake_tool(&dir));

        ceremony(&ctx(&dir), &helper, &tool, &dir.join("keys"), true).unwrap();

        let made: Vec<String> =
            calls(&dir).into_iter().filter(|call| call.starts_with("secure-boot-")).collect();
        let wanted = [
            "secure-boot-ca --replace 1001 2002",
            "secure-boot-key --replace 1001",
            "secure-boot-key --replace 2002",
        ];
        assert_eq!(made, wanted);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_ceremony_needs_exactly_two_yubikeys_and_writes_nothing_without_them() {
        for serials in ["", "1001", "1001 2002 3003"] {
            let dir = scratch("count");
            let (helper, tool) = (fake_helper(&dir, serials, ""), fake_tool(&dir));
            let error = ceremony(&ctx(&dir), &helper, &tool, &dir.join("keys"), false).unwrap_err();
            assert!(error.to_string().contains("both YubiKeys"), "{serials}: {error}");
            assert_eq!(calls(&dir), ["list"]);
            assert!(!dir.join("keys").exists());
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_ceremony_that_stops_after_the_ca_says_where_it_is_and_never_runs_again() {
        if !openssl_here() {
            return;
        }
        let dir = scratch("stops");
        certificate(&dir);
        let (helper, tool) = (fake_helper(&dir, "1001 2002", "certify"), fake_tool(&dir));
        let ctx = ctx(&dir);
        let keys = dir.join(KEYS);

        let error = ceremony(&ctx, &helper, &tool, &keys, false).unwrap_err();

        assert!(error.to_string().contains("certify"), "{error}");
        assert!(error.hint.as_deref().unwrap_or_default().contains("releases/README.md"));
        assert!(!calls(&dir).iter().any(|call| call.contains("check-keys")));
        // The CA is kept, so another run is refused before it touches a YubiKey.
        let before = calls(&dir).len();
        let refused = key(&ctx, false).unwrap_err().to_string();
        assert!(refused.contains("ca.pem is there already"), "{refused}");
        assert_eq!(calls(&dir).len(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_the_helper_prints_must_be_the_pem_asked_for() {
        assert_eq!(
            pem("\n-----BEGIN CERTIFICATE-----\nAA\n-----END CERTIFICATE-----\n", "CERTIFICATE")
                .unwrap(),
            "-----BEGIN CERTIFICATE-----\nAA\n-----END CERTIFICATE-----\n"
        );
        assert!(
            pem("-----BEGIN PUBLIC KEY-----\nAA\n-----END PUBLIC KEY-----", "CERTIFICATE").is_err()
        );
        assert!(pem("", "CERTIFICATE").is_err());
        assert!(pem("Traceback", "PUBLIC KEY").is_err());
    }

    #[test]
    fn the_preview_names_the_yubikey_or_the_one_plugged_in() {
        assert_eq!(
            preview(Some("38775519")),
            "Secure Boot: signs boot.efi, dukovo.efi, live.efi and the memory test on YubiKey \
             38775519 (one PIN, a touch or two)"
        );
        assert!(preview(None).ends_with("on the YubiKey plugged in (one PIN, a touch or two)"));
    }

    fn args(cmd: &Command) -> Vec<String> {
        cmd.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn signing_is_asked_for_with_the_ceremonys_keys_and_the_agreed_list_and_refused_without_keys() {
        let dir = scratch("sign");
        let ctx = ctx(&dir);
        let (tree, list) =
            (dir.join("out/release-build-tree"), dir.join("out/release-build/system.json"));
        let tool = Path::new("/bin/system-release");
        let refused = sign_command(&ctx, tool, Some("1001"), &tree, &list).unwrap_err();
        assert!(refused.to_string().contains("ca.pem is not there yet"), "{refused}");

        std::fs::create_dir_all(dir.join(KEYS)).unwrap();
        std::fs::write(dir.join(KEYS).join("ca.pem"), "ca").unwrap();
        let helper = dir.join(crate::catalog::YUBIKEY_HELPER);
        let wanted = |serial: &[&str]| {
            let mut words =
                vec!["secure-boot".to_string(), "sign".into(), "--yubikey-helper".into()];
            words.push(helper.display().to_string());
            words.extend(serial.iter().map(ToString::to_string));
            words.extend(["--keys".to_string(), dir.join(KEYS).display().to_string()]);
            words.extend(["--list".to_string(), list.display().to_string()]);
            words.extend(["--tree".to_string(), tree.display().to_string()]);
            words
        };
        let named = sign_command(&ctx, tool, Some("1001"), &tree, &list).unwrap();
        assert_eq!(args(&named), wanted(&["--serial", "1001"]));
        let plugged = sign_command(&ctx, tool, None, &tree, &list).unwrap();
        assert_eq!(args(&plugged), wanted(&[]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fetch_and_verify_read_the_release_from_the_production_root_and_check_the_ca() {
        let dir = scratch("served");
        let ctx = ctx(&dir);
        let (tree, list, ca) = (dir.join("tree"), dir.join("system.json"), dir.join("ca.pem"));
        let tool = Path::new("/bin/system-release");
        for verb in ["fetch", "verify-build"] {
            let cmd = served_command(&ctx, tool, verb, &tree, &list, &ca);
            let wanted = [
                "secure-boot",
                verb,
                "--root",
                &dir.join("releases/metadata/1.root.json").display().to_string(),
                "--tree",
                &tree.display().to_string(),
                "--list",
                &list.display().to_string(),
                "--secure-boot-ca",
                &ca.display().to_string(),
                URL,
            ];
            assert_eq!(args(&cmd), wanted);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn verify_build_refuses_another_version_and_a_checkout_with_no_ceremony() {
        let dir = scratch("verify");
        let ctx = ctx(&dir);
        let other = verify_build(&ctx, "0.0.1").unwrap_err().to_string();
        assert!(other.contains(&format!("builds Dukovo {VERSION}, not 0.0.1")), "{other}");
        let none = verify_build(&ctx, VERSION).unwrap_err().to_string();
        assert!(none.contains("ca.pem is not there yet"), "{none}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
