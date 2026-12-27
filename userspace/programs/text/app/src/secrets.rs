// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which files hold secrets, by their names and their first lines (design
//! section 11). No AI client reads one, whatever the person allows, and the
//! window says so.

use std::path::Path;

/// Names of files that hold keys or passwords, in small letters.
const NAMES: [&str; 14] = [
    ".netrc",
    ".pgpass",
    ".git-credentials",
    ".npmrc",
    ".pypirc",
    "credentials",
    "credentials.json",
    "secrets",
    "shadow",
    "gshadow",
    "wallet.dat",
    "id_rsa",
    "id_ecdsa",
    "id_ed25519",
];

/// What follows the last period of such a file, in small letters.
const ENDINGS: [&str; 9] =
    ["key", "keytab", "pem", "p12", "pfx", "jks", "kdbx", "keystore", "wallet"];

/// Folders in which every file is one, but for the names after them.
const FOLDERS: [(&str, &[&str]); 3] = [
    (".ssh", &["config", "known_hosts", "authorized_keys"]),
    (".gnupg", &["gpg.conf", "gpg-agent.conf"]),
    (".password-store", &[]),
];

/// How much of a text is looked at for the first line of a key.
pub const LOOKED_AT: usize = 1024;

/// Whether the file at `path` has the name of one that holds secrets.
#[must_use]
pub fn is_named(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    let of_folder = path.parent().and_then(Path::file_name).is_some_and(|folder| {
        FOLDERS.iter().any(|(secret, others)| folder == *secret && !others.contains(&&*name))
    });
    let is_environment = name == ".env" || name.starts_with(".env.") || ending == Some("env");
    ending != Some("pub")
        && (NAMES.contains(&&*name)
            || is_environment
            || of_folder
            || ending.is_some_and(|ending| ENDINGS.contains(&ending)))
}

/// Whether one of the first lines says that a private key follows, as PEM,
/// OpenSSH and PGP write them, or an age(1) key.
#[must_use]
pub fn begins_as_key(start: &str) -> bool {
    start.lines().take(10).any(|line| {
        let line = line.trim();
        line.starts_with("-----BEGIN ") && line.contains("PRIVATE KEY")
            || line.starts_with("AGE-SECRET-KEY-")
            || line.starts_with("PuTTY-User-Key-File-")
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{begins_as_key, is_named};

    #[test]
    fn a_file_of_secrets_is_known_by_its_name_its_folder_or_its_first_lines() {
        let named = |path: &str| is_named(Path::new(path));
        for path in [
            "/home/alex/shop/.env",
            "/home/alex/shop/.env.local",
            "/home/alex/shop/live.env",
            "/home/alex/.netrc",
            "/home/alex/.aws/credentials",
            "/home/alex/.ssh/id_work",
            "/home/alex/Server.PEM",
            "/home/alex/passwords.kdbx",
        ] {
            assert!(named(path), "{path}");
        }
        for path in [
            "/home/alex/.ssh/config",
            "/home/alex/.ssh/id_ed25519.pub",
            "/home/alex/environment.md",
            "/home/alex/key.txt",
        ] {
            assert!(!named(path), "{path}");
        }
        assert!(begins_as_key("\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3Blb"));
        assert!(!begins_as_key("-----BEGIN CERTIFICATE-----\n"));
    }
}
