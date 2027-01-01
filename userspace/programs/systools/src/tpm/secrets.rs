// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `tpm secrets on|off|status|open` (ADR 0985): has the TPM seal the
//! secrets of services and the keys of backups, as [`crate::secret_files`]
//! keeps them. `open` is the service `secrets`, as the system starts; when a
//! service says its secret is sealed and not opened, `status` says why and
//! the log of that service has what the TPM answered.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde_json::{Value, json};
use tpm2::Tpm;
use tpm2::policy::Policy;
use tpm2::seal::Sealed;
use zeroize::Zeroizing;

use crate::args::{Arg, Args};
use crate::secret_files::{Key, SEALED_KEY, SecretFiles};
use crate::sysupdate::place;
use crate::util::{Fail, fail, failed, usage};

const NO_TPM: &str = "this computer has no TPM 2.0 that Dukovo uses, so nothing can seal them";

const ENCRYPTED: &str = "the system's disk is encrypted, so the secrets are already encrypted \
                         with the disk";

const WARNING: &str = "The TPM will seal them: a disk taken out, sold or thrown away then does \
                       not hold them. Somebody who starts another system on this computer can \
                       still open them: only an encrypted disk keeps that out. If the TPM is \
                       cleared or changed, or the disk is moved to another computer, they are \
                       lost and have to be set again. The recovery sheets of backups still open \
                       the backups. Plain copies from before stay on the disk, in its snapshots \
                       and its free space: change afterwards the secrets that matter most.";

const OLDER: &str = "The previous version of the system cannot read sealed secrets: going back to \
                     it leaves the services above without them, and backups do not run.";

/// The service file of a system that reads sealed secrets, in its slot.
const READS_SEALED: &str = "resources/default-settings/spark/services/secrets.toml";

/// The machine's secrets' files, as paths from `/`, in order: every
/// service's secrets, and the private keys and passwords of backups.
pub(crate) fn paths(root: &Path) -> io::Result<Vec<String>> {
    let services = "/system/state/spark/secrets";
    let mut paths = Vec::new();
    for service in names(&root.join(&services[1..]))? {
        let folder = format!("{services}/{service}");
        let secrets = names(&root.join(&folder[1..]))?;
        paths.extend(secrets.into_iter().map(|secret| format!("{folder}/{secret}")));
    }
    let backup = crate::backup::SETTINGS;
    for name in names(&root.join(&backup[1..]))? {
        let secret = Path::new(&name).extension().is_some_and(|e| e == "key" || e == "s3");
        if secret || name == crate::backup::SSH_KEY {
            paths.push(format!("{backup}/{name}"));
        }
    }
    paths.sort();
    Ok(paths)
}

/// The names in `folder`, but for those of files half written; none if the
/// folder is not there.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut names = Vec::new();
    for entry in entries {
        if let Ok(name) = entry?.file_name().into_string()
            && !name.starts_with('.')
        {
            names.push(name);
        }
    }
    Ok(names)
}

/// `tpm secrets …`: `has_tpm` is whether the kernel found a TPM.
pub(super) fn main(args: &mut Args, has_tpm: bool, out: &mut dyn Write) -> Result<i32, Fail> {
    let command = args.subcommand().map(|name| name.to_string_lossy().into_owned());
    let (mut json, mut yes, mut forget) = (false, false, false);
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(name) if name == "json" => json = true,
            Arg::Long(name) if name == "yes" => yes = true,
            Arg::Long(name) if name == "forget" => forget = true,
            other => return Err(args.unknown(&other)),
        }
    }
    let command = command.unwrap_or_else(|| "status".into());
    if !["on", "off", "status", "open"].contains(&command.as_str()) {
        return Err(usage(format!("there is no command '{command}': on, off, status or open")));
    }
    if sysapi::process::euid() != 0 {
        return Err(fail("only root may: run tpm with elevate".into()));
    }
    let files = SecretFiles::of_this_machine();
    let paths = paths(Path::new("/")).map_err(|err| failed(&"cannot list the secrets", err))?;
    match command.as_str() {
        "on" => on(&files, &paths, why_not(has_tpm), yes, out),
        "off" => off(&files, &paths, yes, forget, out),
        "open" => open(&files, &paths),
        _ => status(&files, &paths, why_not(has_tpm), json, out),
    }
}

/// Why the TPM cannot seal them on this computer, if it cannot.
fn why_not(has_tpm: bool) -> Option<&'static str> {
    if place::runs_encrypted() {
        Some(ENCRYPTED)
    } else if has_tpm {
        None
    } else {
        Some(NO_TPM)
    }
}

/// Whether the version to go back to reads sealed secrets; also when there
/// is no such version.
fn previous_reads_them() -> bool {
    let Ok(root) = place::root() else { return true };
    let other = root.slot(root.running.other());
    !other.join(slots::about::PATH).exists() || other.join(READS_SEALED).exists()
}

/// What is sealed, in words.
fn listed(paths: &[String]) -> String {
    if paths.is_empty() {
        return "  (none yet: those set later are sealed as they are set)\n".into();
    }
    format!("  {}\n", paths.join("\n  "))
}

/// The services that have secrets, each of which reads its own only as it
/// starts.
fn services(paths: &[String]) -> Vec<&str> {
    let mut services: Vec<&str> = paths
        .iter()
        .filter_map(|path| path.strip_prefix("/system/state/spark/secrets/")?.split('/').next())
        .collect();
    services.dedup();
    services
}

fn restart_hint(paths: &[String], out: &mut dyn Write) {
    for service in services(paths) {
        let _ = writeln!(out, "Restart it to have it read its secrets: service {service} restart");
    }
}

/// Whether the person says yes to `question`; `yes` was said already.
fn agreed(question: &str, yes: bool) -> Result<bool, Fail> {
    if yes {
        return Ok(true);
    }
    let answer = super::typed(&format!("{question} [y/N] "))
        .map_err(|err| failed(&"cannot ask, so say --yes", err))?;
    Ok(answer.trim().eq_ignore_ascii_case("y"))
}

fn on(
    files: &SecretFiles,
    paths: &[String],
    why_not: Option<&str>,
    yes: bool,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    if let Some(why) = why_not {
        return Err(fail(why.into()));
    }
    if !files.are_sealed() {
        let _ = write!(out, "To be sealed:\n{}\n{WARNING}\n", listed(paths));
        if !previous_reads_them() {
            let _ = writeln!(out, "\n{OLDER}");
        }
        if !agreed("Seal them?", yes)? {
            let _ = writeln!(out, "Nothing was changed.");
            return Ok(1);
        }
    }
    files.turn_on(paths, seal).map_err(|err| failed(&"cannot seal the secrets", err))?;
    let _ = writeln!(out, "The TPM seals the secrets of this computer.");
    restart_hint(paths, out);
    Ok(0)
}

fn off(
    files: &SecretFiles,
    paths: &[String],
    yes: bool,
    forget: bool,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    if !files.are_sealed() {
        let _ = writeln!(out, "The secrets are not sealed.");
        return Ok(0);
    }
    if files.are_locked()
        && let Err(err) = files.open(paths, unseal)
    {
        // A TPM that was cleared, or another computer's: only setting them
        // again gets a working machine back.
        let _ = writeln!(out, "This computer's TPM does not open the secrets: {err}\n");
        let _ = write!(out, "These are lost and have to be set again:\n{}", listed(paths));
        // Not on --yes, which was said to turning sealing off, not to this.
        if !forget && (yes || !agreed("Remove them and stop sealing?", false)?) {
            let _ = writeln!(out, "Nothing was changed. `tpm secrets off --forget` removes them.");
            return Ok(1);
        }
        files.forget(paths).map_err(|err| failed(&"cannot remove the sealed files", err))?;
        let _ = writeln!(out, "Removed. Set each secret again.");
        return Ok(0);
    }
    files.turn_off(paths).map_err(|err| failed(&"cannot open the secrets", err))?;
    let _ = writeln!(out, "The secrets are kept as plain files that only root reads.");
    restart_hint(paths, out);
    Ok(0)
}

/// What the service does as the system starts: nothing while they are not
/// sealed.
fn open(files: &SecretFiles, paths: &[String]) -> Result<i32, Fail> {
    if !files.are_sealed() {
        return Ok(0);
    }
    let damaged = files.open(paths, unseal).map_err(|err| {
        fail(format!("the secrets stay sealed, and their services do not start: {err}"))
    })?;
    for line in &damaged {
        eprintln!("tpm: {line}: set it again, or remove it");
    }
    Ok(i32::from(!damaged.is_empty()))
}

fn status(
    files: &SecretFiles,
    paths: &[String],
    why_not: Option<&str>,
    json: bool,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    let (sealed, locked) = (files.are_sealed(), files.are_locked());
    let shown = if json {
        described(sealed, locked, why_not, paths).to_string()
    } else {
        let state = match (sealed, locked) {
            (false, _) => "not sealed".to_string(),
            (true, false) => "sealed by the TPM, and open".to_string(),
            (true, true) => "sealed by the TPM, which has not opened them: `tpm secrets open` \
                             says why, and `tpm secrets off` removes what is lost"
                .to_string(),
        };
        let mut text = format!("Secrets: {state}\n");
        if let Some(why) = why_not.filter(|_| !sealed) {
            text.push_str(&format!("Cannot be sealed: {why}\n"));
        }
        text.push_str(&listed(paths));
        text.trim_end().to_string()
    };
    writeln!(out, "{shown}").map_err(|err| failed(&"standard output", err))?;
    Ok(0)
}

/// `status --json`, which the web console reads.
fn described(sealed: bool, locked: bool, why_not: Option<&str>, paths: &[String]) -> Value {
    json!({ "sealed": sealed, "locked": locked, "why_not": why_not, "files": paths })
}

/// Has the TPM seal `key`, asking for no state of the start, and gives the
/// text kept in [`SEALED_KEY`].
fn seal(key: &Key) -> io::Result<String> {
    let mut tpm = Tpm::open().map_err(io::Error::other)?;
    let policy = Policy { registers: Vec::new(), pin: false };
    let sealed = tpm2::seal::seal(&mut tpm, &key[..], &policy, &[]).map_err(io::Error::other)?;
    Ok(kept(&sealed))
}

fn unseal(text: &str) -> io::Result<Key> {
    let sealed =
        parsed(text).ok_or_else(|| io::Error::other(format!("{SEALED_KEY} is damaged")))?;
    let mut tpm = Tpm::open().map_err(io::Error::other)?;
    let secret = tpm2::seal::unseal(&mut tpm, &sealed, &[], None).map_err(io::Error::other)?;
    let mut key = Zeroizing::new([0; 32]);
    if secret.len() != key.len() {
        return Err(io::Error::other(format!("{SEALED_KEY} is damaged")));
    }
    key.copy_from_slice(&secret);
    Ok(key)
}

fn kept(sealed: &Sealed) -> String {
    json!({ "public": sealed.public, "private": sealed.private, "storage": sealed.storage })
        .to_string()
}

fn parsed(text: &str) -> Option<Sealed> {
    let value: Value = serde_json::from_str(text).ok()?;
    let bytes = |name: &str| {
        let numbers = value.get(name)?.as_array()?;
        numbers.iter().map(|n| u8::try_from(n.as_u64()?).ok()).collect::<Option<Vec<u8>>>()
    };
    Some(Sealed {
        public: bytes("public")?,
        private: bytes("private")?,
        storage: bytes("storage")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_private_halves_are_sealed_and_nothing_else() {
        let root = std::env::temp_dir().join(format!("tpm-secrets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let files = [
            "system/state/spark/secrets/web/password",
            "system/state/spark/secrets/web/.password.new",
            "system/settings/backup/nas.key",
            "system/settings/backup/nas.s3",
            "system/settings/backup/nas.toml",
            "system/settings/backup/ssh_ed25519",
            "system/settings/backup/ssh_ed25519.pub",
            "system/settings/backup/known_hosts",
        ];
        for file in files {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), "x").unwrap();
        }
        let found = paths(&root).unwrap();
        assert_eq!(
            found,
            [
                "/system/settings/backup/nas.key",
                "/system/settings/backup/nas.s3",
                "/system/settings/backup/ssh_ed25519",
                "/system/state/spark/secrets/web/password",
            ]
        );
        assert_eq!(services(&found), ["web"]);
        assert!(paths(&root.join("none")).unwrap().is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_the_tpm_gave_is_read_back_and_a_damaged_one_is_not() {
        let sealed = Sealed { public: vec![1, 255], private: vec![2], storage: vec![3] };
        assert_eq!(parsed(&kept(&sealed)), Some(sealed));
        for damaged in ["", "{}", r#"{"public":[256],"private":[],"storage":[]}"#] {
            assert_eq!(parsed(damaged), None, "{damaged}");
        }
    }
}
