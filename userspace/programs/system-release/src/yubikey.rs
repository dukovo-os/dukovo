// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signing with a YubiKey's PIV key, through `tools/yubikey-piv.py`
//! (ADRs 0381 and 0538): the catalog's keys are in each YubiKey's slot
//! 9c, the system releases' in slot 95, so that a signature made for one
//! repository is never one the other's keys made. Secure Boot's CA and
//! signing keys are in slots 93 and 94 ([`crate::secure_boot`]). The
//! helper asks for the PIN and the touch itself; the secret half never
//! leaves the YubiKey. Several messages are signed in one call of the
//! helper, with one PIN and a touch each (ADR 0916).
//! When signing fails, run the helper by hand: `tools/yubikey-piv.py list`
//! names the YubiKeys it sees, and `public SERIAL SLOT` the key a slot
//! holds.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tuf::keys::Key;
use tuf::repo::{self, Signer};

/// The PIV slot of the catalog's keys, Digital Signature.
pub const CATALOG_SLOT: &str = "9c";

/// The PIV slot of the system releases' keys, the last of the twenty
/// retired key management slots: age-plugin-yubikey takes the first free
/// one from 82 upward, so 95 stays clear of it.
pub const RELEASE_SLOT: &str = "95";

/// A key held by a YubiKey, in one of its PIV slots, which signs through
/// the helper.
#[derive(Clone)]
pub struct YubiKey {
    helper: PathBuf,
    serial: u64,
    slot: &'static str,
    key: Key,
}

impl YubiKey {
    /// The key `key` of YubiKey `serial`'s `slot`, signing through
    /// `helper`.
    #[must_use]
    pub fn new(helper: &Path, serial: u64, slot: &'static str, key: Key) -> YubiKey {
        YubiKey { helper: helper.to_path_buf(), serial, slot, key }
    }

    /// The YubiKey's serial number, printed on its label.
    #[must_use]
    pub fn serial(&self) -> u64 {
        self.serial
    }
}

impl Signer for YubiKey {
    fn key(&self) -> &Key {
        &self.key
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        sign_with(&self.helper, self.serial, self.slot, message)
    }

    /// Signs `messages` in one call of the helper, `sign SERIAL [SLOT]
    /// --messages N`, which asks for the PIN once; one message is signed
    /// as [`Signer::sign`] does.
    fn sign_all(&self, messages: &[&[u8]]) -> Result<Vec<Vec<u8>>, String> {
        if let [message] = messages {
            return Ok(vec![self.sign(message)?]);
        }
        let mut args = helper_args("sign", self.serial, self.slot);
        args.extend(["--messages".to_string(), messages.len().to_string()]);
        let text = run_helper(&self.helper, &args, &framed(messages))?;
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() != messages.len() {
            return Err(format!(
                "YubiKey {}'s helper printed {} lines for {} signatures",
                self.serial,
                lines.len(),
                messages.len()
            ));
        }
        lines.iter().map(|line| signature(self.serial, line.trim())).collect()
    }
}

/// `messages` as the helper's `sign --messages` reads them: each its
/// length in bytes, in decimal, on a line of its own, then its bytes.
fn framed(messages: &[&[u8]]) -> Vec<u8> {
    let mut input = Vec::new();
    for message in messages {
        input.extend_from_slice(format!("{}\n", message.len()).as_bytes());
        input.extend_from_slice(message);
    }
    input
}

/// The signature the helper printed in `hex` for YubiKey `serial`.
fn signature(serial: u64, hex: &str) -> Result<Vec<u8>, String> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(format!("YubiKey {serial}'s helper printed no signature"));
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

/// What the helper's `sign` prints for `message` on YubiKey `serial`'s
/// `slot`, as the bytes of the signature.
///
/// # Errors
///
/// If the helper fails, or prints something other than hexadecimal.
fn sign_with(helper: &Path, serial: u64, slot: &str, message: &[u8]) -> Result<Vec<u8>, String> {
    let hex = run_helper(helper, &helper_args("sign", serial, slot), message)?;
    signature(serial, hex.trim())
}

/// The helper's words for `command` on YubiKey `serial`'s `slot`. The
/// catalog's slot is the helper's default and is left out, so that a
/// helper of before slots were named still serves the catalog.
pub(crate) fn helper_args(command: &str, serial: u64, slot: &str) -> Vec<String> {
    let mut args = vec![command.to_string(), serial.to_string()];
    if slot != CATALOG_SLOT {
        args.push(slot.to_string());
    }
    args
}

/// Runs the YubiKey helper with `args`, `input` on its standard input,
/// and returns what it printed. Its prompts go to the terminal.
pub(crate) fn run_helper<S: AsRef<str>>(
    path: &Path,
    args: &[S],
    input: &[u8],
) -> Result<String, String> {
    let words: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
    let mut child = Command::new(path)
        .args(&words)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("{}: {e}", path.display()))?;
    if !out.status.success() {
        return Err(format!("{} {} failed", path.display(), words.join(" ")));
    }
    String::from_utf8(out.stdout)
        .map_err(|_| format!("{} printed what is not text", path.display()))
}

/// The serial numbers of the YubiKeys plugged in.
///
/// # Errors
///
/// If the helper fails or prints something else.
pub fn plugged(helper: &Path) -> Result<Vec<u64>, String> {
    let text = run_helper::<&str>(helper, &["list"], &[])?;
    text.lines()
        .map(|line| {
            line.trim().parse().map_err(|_| format!("{} listed {line:?}", helper.display()))
        })
        .collect()
}

/// The YubiKey `serial`, or the only one plugged in.
///
/// # Errors
///
/// If there is no YubiKey, or more than one and no serial.
pub fn one(helper: &Path, serial: Option<u64>) -> Result<u64, String> {
    if let Some(serial) = serial {
        return Ok(serial);
    }
    match plugged(helper)?.as_slice() {
        [one] => Ok(*one),
        [] => Err("no YubiKey is plugged in".into()),
        _ => Err("more than one YubiKey is plugged in: name one with --serial".into()),
    }
}

/// The public half of the P-256 key in YubiKey `serial`'s `slot`.
///
/// # Errors
///
/// If the helper fails: no such YubiKey, or the slot holds no P-256 key
/// made on the YubiKey.
pub fn public_key(helper: &Path, serial: u64, slot: &str) -> Result<Key, String> {
    let pem = run_helper(helper, &helper_args("public", serial, slot), &[])?;
    repo::p256_key(&pem).map_err(|e| format!("YubiKey {serial}, slot {slot}: {e}"))
}

/// The release key of YubiKey `serial`, or of the only one plugged in:
/// the key in its slot 95, to sign the system's releases with.
///
/// # Errors
///
/// If there is no YubiKey, more than one and no serial, or its slot 95
/// holds no P-256 key made on it.
pub fn release_key(helper: &Path, serial: Option<u64>) -> Result<YubiKey, String> {
    let serial = one(helper, serial)?;
    let key = public_key(helper, serial, RELEASE_SLOT)?;
    Ok(YubiKey::new(helper, serial, RELEASE_SLOT, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogs_slot_is_left_to_the_helpers_default() {
        assert_eq!(helper_args("sign", 7, CATALOG_SLOT), ["sign", "7"]);
        assert_eq!(helper_args("public", 7, RELEASE_SLOT), ["public", "7", "95"]);
    }

    /// A stand-in helper in a folder of its own that keeps its words and
    /// what it read, and prints `out`.
    fn stand_in(name: &str, out: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("yubikey-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("helper");
        let script = format!(
            "#!/bin/sh\necho \"$@\" > '{0}/words'\ncat > '{0}/read'\nprintf '{out}'\n",
            dir.display()
        );
        std::fs::write(&helper, script).unwrap();
        Command::new("chmod").arg("755").arg(&helper).status().unwrap();
        (dir, helper)
    }

    #[test]
    fn several_messages_are_signed_in_one_call_of_the_helper() {
        let key = repo::ed25519_key(&[7; 32]);
        let (dir, helper) = stand_in("all", "0a0b\\n0c\\n");
        let yubikey = YubiKey::new(&helper, 7, RELEASE_SLOT, key.clone());
        let signed = yubikey.sign_all(&[b"alpha".as_slice(), b""]).unwrap();
        assert_eq!(signed, [vec![0x0a, 0x0b], vec![0x0c]]);
        let read = |dir: &Path, file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
        assert_eq!(read(&dir, "words"), "sign 7 95 --messages 2\n");
        assert_eq!(read(&dir, "read"), "5\nalpha0\n");
        // A helper that prints fewer signatures than it was given is refused.
        let (one, helper) = stand_in("one", "0a0b\\n");
        let yubikey = YubiKey::new(&helper, 7, CATALOG_SLOT, key);
        let err = yubikey.sign_all(&[b"alpha".as_slice(), b"beta"]).unwrap_err();
        assert!(err.contains("printed 1 lines for 2 signatures"), "{err}");
        assert_eq!(read(&one, "words"), "sign 7 --messages 2\n");
        // One message is signed as one always was, with no count.
        assert_eq!(yubikey.sign_all(&[b"alpha".as_slice()]).unwrap(), [vec![0x0a, 0x0b]]);
        assert_eq!(read(&one, "words"), "sign 7\n");
        assert_eq!(read(&one, "read"), "alpha");
        for dir in [dir, one] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
