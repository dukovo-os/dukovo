// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Encryption page (ADR 0978): whether the system's disk is encrypted,
//! what opens it at the start, and encrypt(8)'s commands that change that.
//!
//! Reading and changing are an administrator's, since encrypt(8) is root's.
//! The changes are for a person at the console (`PERSON_ONLY`): an API
//! token may only read the status, and so may a client over MCP, as the
//! area decides who gets in.
//!
//! Every passphrase and PIN goes to the command on its standard input,
//! which `--passphrase-file -` and its siblings read, so that it is in no
//! command line, file or log. A new recovery key comes back once, in the
//! answer.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Action, Args, Bad, Examples, Field, Nothing, Runs, Secret, Tests};

/// The area of these actions: the page, and the scope a token needs to read
/// the status.
pub(super) const AREA: &str = "encryption";

/// The most characters of a passphrase: two of them are still within what a
/// pipe holds.
const PASSPHRASE_MAX: usize = 500;

/// The most characters of a PIN.
const PIN_MAX: usize = 128;

/// How long a key derivation or two of two seconds each may take on a slow
/// machine with two disks.
const DERIVING_TIME: Duration = Duration::from_secs(120);

/// How long encrypting may take to be prepared: every swap area is written
/// over with zeros first.
const PREPARING_TIME: Duration = Duration::from_mins(20);

/// The tests of these actions, which `lab/actions.toml` names.
const TESTS: Tests = Tests {
    checks: "admind::actions::encryption::tests",
    route: "admin-storage",
    same_as_command: "admin-storage",
    browser: "web-console/encryption",
    ansible: "web-console/ansible",
};

/// The words of `encrypt` and then `words`.
fn encrypt(words: &[&str]) -> Vec<String> {
    std::iter::once("encrypt").chain(words.iter().copied()).map(String::from).collect()
}

/// A passphrase for the tests' examples.
fn example(text: &str) -> Secret {
    Secret::from(text.to_owned())
}

/// `encrypt status system --json`: the disk's state and what opens it.
pub struct Show;

impl Action for Show {
    const ID: &'static str = "encryption.show";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/encryption";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show how this computer's disk is encrypted";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        encrypt(&["status", "system", "--json"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// What encrypting the disk is asked with.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    pub passphrase: Secret,
    /// Whether the TPM is to open the disk at each start.
    pub tpm: bool,
}

impl Args for Wanted {
    const FIELDS: &'static [Field] = &[
        Field::secret(
            "passphrase",
            "The passphrase that opens the disk at the start.",
            PASSPHRASE_MAX,
        ),
        Field::flag("tpm", "Whether this computer's TPM opens it without asking."),
    ];

    fn check(&self) -> Result<(), Bad> {
        Ok(())
    }
}

/// `encrypt system`: has the disk encrypted from the next start on, and
/// answers the new recovery key.
pub struct Encrypt;

impl Action for Encrypt {
    const ID: &'static str = "encryption.encrypt";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/encrypt";
    const RUNS: Runs = Runs::AsAdministrator;
    const SECRET_ANSWER: bool = true;
    const PERSON_ONLY: bool = true;
    const TIME: Duration = PREPARING_TIME;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Encrypt this computer's disk";
    type Args = Wanted;

    fn argv(args: &Wanted) -> Vec<String> {
        let tpm = if args.tpm { "--tpm" } else { "--no-tpm" };
        encrypt(&["system", "--yes", "--json", tpm, "--passphrase-file", "-"])
    }

    fn input(args: &Wanted) -> Option<Secret> {
        Some(Secret::lines(&[&args.passphrase]))
    }

    fn examples() -> Examples<Wanted> {
        let wanted = |tpm| Wanted { passphrase: example("a long passphrase"), tpm };
        Examples {
            good: vec![wanted(false), wanted(true)],
            bad: vec![
                json!({ "tpm": false }),
                json!({ "passphrase": "", "tpm": false }),
                json!({ "passphrase": "two\nlines", "tpm": false }),
                json!({ "passphrase": "x", "tpm": "yes" }),
                json!({ "passphrase": "x", "tpm": false, "pin": "123456" }),
            ],
            undo: None,
        }
    }
}

/// `encrypt system --cancel`: takes the encryption back before the restart
/// that begins it.
pub struct Cancel;

impl Action for Cancel {
    const ID: &'static str = "encryption.cancel";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/cancel";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Do not encrypt the disk after all";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        encrypt(&["system", "--cancel"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// The PIN to ask for with the TPM, if any.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pinned {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<Secret>,
}

impl Args for Pinned {
    const FIELDS: &'static [Field] = &[Field::secret(
        "pin",
        "A PIN of at least 6 characters to type at each start, or leave it out for none.",
        PIN_MAX,
    )
    .optional()];

    fn check(&self) -> Result<(), Bad> {
        Ok(())
    }
}

/// `encrypt tpm on`: has the TPM open the disk, with a PIN if one is given.
pub struct TpmOn;

impl Action for TpmOn {
    const ID: &'static str = "encryption.tpm-on";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/tpm/on";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TIME: Duration = DERIVING_TIME;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Have the TPM open the disk";
    type Args = Pinned;

    fn argv(args: &Pinned) -> Vec<String> {
        let mut argv = encrypt(&["tpm", "on"]);
        if args.pin.is_some() {
            argv.extend(["--pin-file".into(), "-".into()]);
        }
        argv
    }

    fn input(args: &Pinned) -> Option<Secret> {
        args.pin.as_ref().map(|pin| Secret::lines(&[pin]))
    }

    fn examples() -> Examples<Pinned> {
        Examples {
            good: vec![Pinned { pin: Some(example("135790")) }, Pinned { pin: None }],
            bad: vec![json!({ "pin": 135_790 }), json!({ "pin": "" })],
            undo: None,
        }
    }
}

/// `encrypt tpm off`: the start asks for the passphrase again.
pub struct TpmOff;

impl Action for TpmOff {
    const ID: &'static str = "encryption.tpm-off";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/tpm/off";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Have the start ask for the passphrase";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        encrypt(&["tpm", "off"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// `encrypt recovery-key`: a new recovery key, in place of any older one.
pub struct RecoveryKey;

impl Action for RecoveryKey {
    const ID: &'static str = "encryption.recovery-key";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/recovery-key";
    const RUNS: Runs = Runs::AsAdministrator;
    const SECRET_ANSWER: bool = true;
    const PERSON_ONLY: bool = true;
    const TIME: Duration = DERIVING_TIME;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Make a new recovery key";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        encrypt(&["recovery-key", "--yes", "--json"])
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// The longest address of a key server, and of a thumbprint of its key: the
/// base64url of a SHA-256 is 43 characters, of a SHA-1 27.
const URL_MAX: usize = 300;
const THUMBPRINT_MIN: usize = 27;
const THUMBPRINT_MAX: usize = 43;

/// An address of a key server, as encrypt(8) reads it, and no option.
const URL: Field = Field::text(
    "url",
    "The key server's address, as key-server status on it shows it: http://HOST:PORT.",
    1,
    URL_MAX,
    Some("^[A-Za-z0-9\\[][A-Za-z0-9.:/_\\[\\]-]*$"),
);

/// Whether `url` is what [`URL`] says.
fn check_url(url: &str) -> Result<(), Bad> {
    let first = url.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[');
    let plain = url.chars().all(|c| c.is_ascii_alphanumeric() || ".:/_[]-".contains(c));
    if first && plain && url.len() <= URL_MAX {
        Ok(())
    } else {
        Err(Bad {
            field: "url",
            why: "A key server's address is http://HOST:PORT. Nothing was done.".into(),
        })
    }
}

/// The key server to add, and the thumbprint of its key.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Offered {
    pub url: String,
    pub thumbprint: String,
}

impl Args for Offered {
    const FIELDS: &'static [Field] = &[
        URL,
        Field::text(
            "thumbprint",
            "The thumbprint that key-server status on that computer shows.",
            THUMBPRINT_MIN,
            THUMBPRINT_MAX,
            Some("^[A-Za-z0-9_][A-Za-z0-9_-]*$"),
        ),
    ];

    fn check(&self) -> Result<(), Bad> {
        check_url(&self.url)?;
        let print = &self.thumbprint;
        let plain = print.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c));
        let sized = (THUMBPRINT_MIN..=THUMBPRINT_MAX).contains(&print.len());
        if plain && sized && !print.starts_with('-') {
            Ok(())
        } else {
            Err(Bad {
                field: "thumbprint",
                why: "That is not a thumbprint as key-server status shows it. Nothing was done."
                    .into(),
            })
        }
    }
}

/// `encrypt key-server add URL`: the disk opens by itself while the server
/// answers, if its key has the thumbprint that was compared.
pub struct KeyServerAdd;

impl Action for KeyServerAdd {
    const ID: &'static str = "encryption.key-server-add";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/key-server/add";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TIME: Duration = DERIVING_TIME;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Unlock the disk from a key server";
    type Args = Offered;

    fn argv(args: &Offered) -> Vec<String> {
        encrypt(&["key-server", "add", &args.url, "--thumbprint", &args.thumbprint])
    }

    fn examples() -> Examples<Offered> {
        let good = Offered {
            url: "http://10.0.0.2:7500".into(),
            thumbprint: "NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs".into(),
        };
        Examples {
            good: vec![good],
            bad: vec![
                json!({ "url": "http://10.0.0.2" }),
                json!({ "url": "--yes", "thumbprint": "NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs" }),
                json!({ "url": "http://10.0.0.2", "thumbprint": "short" }),
            ],
            undo: None,
        }
    }
}

/// The key server to remove.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub url: String,
}

impl Args for Named {
    const FIELDS: &'static [Field] = &[URL];

    fn check(&self) -> Result<(), Bad> {
        check_url(&self.url)
    }
}

/// `encrypt key-server remove URL`.
pub struct KeyServerRemove;

impl Action for KeyServerRemove {
    const ID: &'static str = "encryption.key-server-remove";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/key-server/remove";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TIME: Duration = DERIVING_TIME;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Stop unlocking the disk from a key server";
    type Args = Named;

    fn argv(args: &Named) -> Vec<String> {
        encrypt(&["key-server", "remove", &args.url])
    }

    fn examples() -> Examples<Named> {
        Examples {
            good: vec![Named { url: "http://10.0.0.2:7500".into() }],
            bad: vec![json!({}), json!({ "url": "--yes" })],
            undo: None,
        }
    }
}

/// The most security keys that the page's list could have: a disk has 32
/// places for a passphrase or a key.
const KEYS_MAX: i64 = 32;

/// The security key to take off the disk.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Numbered {
    pub number: i64,
}

impl Args for Numbered {
    const FIELDS: &'static [Field] =
        &[Field::number("number", "The key's number, as encryption.show gives it.", 1, KEYS_MAX)];

    fn check(&self) -> Result<(), Bad> {
        if (1..=KEYS_MAX).contains(&self.number) {
            return Ok(());
        }
        Err(Bad {
            field: "number",
            why: "A security key's number is the one that encryption.show gives. Nothing was \
                  removed."
                .into(),
        })
    }
}

/// `encrypt security-key remove --number N`. None is added here: the key is
/// plugged into the computer, and touched there.
pub struct SecurityKeyRemove;

impl Action for SecurityKeyRemove {
    const ID: &'static str = "encryption.security-key-remove";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/security-key/remove";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Stop a security key from unlocking the disk";
    type Args = Numbered;

    fn argv(args: &Numbered) -> Vec<String> {
        encrypt(&["security-key", "remove", "--number", &args.number.to_string()])
    }

    fn examples() -> Examples<Numbered> {
        Examples {
            good: vec![Numbered { number: 1 }],
            bad: vec![json!({}), json!({ "number": 0 }), json!({ "number": "1" })],
            undo: None,
        }
    }
}

/// A passphrase that opens the disk now, and the one that replaces it.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Changed {
    pub old: Secret,
    pub new: Secret,
}

impl Args for Changed {
    const FIELDS: &'static [Field] = &[
        Field::secret("old", "A passphrase that opens the disk now.", PASSPHRASE_MAX),
        Field::secret("new", "The passphrase that replaces it.", PASSPHRASE_MAX),
    ];

    fn check(&self) -> Result<(), Bad> {
        Ok(())
    }
}

/// `encrypt passphrase change system`.
pub struct Passphrase;

impl Action for Passphrase {
    const ID: &'static str = "encryption.passphrase";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/passphrase";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TIME: Duration = DERIVING_TIME;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Change the disk's passphrase";
    type Args = Changed;

    fn argv(_: &Changed) -> Vec<String> {
        encrypt(&[
            "passphrase",
            "change",
            "system",
            "--passphrase-file",
            "-",
            "--new-passphrase-file",
            "-",
        ])
    }

    fn input(args: &Changed) -> Option<Secret> {
        Some(Secret::lines(&[&args.old, &args.new]))
    }

    fn examples() -> Examples<Changed> {
        Examples {
            good: vec![Changed { old: example("the old one"), new: example("the new one") }],
            bad: vec![
                json!({ "old": "x" }),
                json!({ "new": "x" }),
                json!({ "old": "x", "new": "" }),
            ],
            undo: None,
        }
    }
}

/// `tpm secrets status --json`: whether the TPM seals the secrets on this
/// disk (ADR 0985).
pub struct Secrets;

impl Action for Secrets {
    const ID: &'static str = "encryption.secrets";
    const AREA: &'static str = AREA;
    const CHANGES: bool = false;
    const PATH: &'static str = "/api/1/encryption/secrets";
    const RUNS: Runs = Runs::AsAdministrator;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Show whether the TPM seals the secrets";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["tpm", "secrets", "status", "--json"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// `tpm secrets on`: has the TPM seal them.
pub struct SecretsOn;

impl Action for SecretsOn {
    const ID: &'static str = "encryption.secrets-on";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/secrets/on";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Have the TPM seal the secrets";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["tpm", "secrets", "on", "--yes"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

/// `tpm secrets off`: has them as plain files again. It never removes what
/// the TPM does not open, which takes `--forget` at a terminal.
pub struct SecretsOff;

impl Action for SecretsOff {
    const ID: &'static str = "encryption.secrets-off";
    const AREA: &'static str = AREA;
    const CHANGES: bool = true;
    const PATH: &'static str = "/api/1/encryption/secrets/off";
    const RUNS: Runs = Runs::AsAdministrator;
    const PERSON_ONLY: bool = true;
    const TESTS: Tests = TESTS;
    const TITLE: &'static str = "Keep the secrets without the TPM";
    type Args = Nothing;

    fn argv(_: &Nothing) -> Vec<String> {
        ["tpm", "secrets", "off", "--yes"].map(String::from).to_vec()
    }

    fn examples() -> Examples<Nothing> {
        Examples { good: vec![Nothing {}], bad: vec![json!({ "all": true })], undo: None }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::{REGISTRY, Registered};
    use super::*;

    fn action(id: &str) -> &'static dyn Registered {
        *REGISTRY.iter().find(|action| action.id() == id).unwrap()
    }

    fn input(id: &str, args: Value) -> (Vec<String>, Option<Vec<u8>>) {
        let prepared = action(id).prepare(args).unwrap();
        (prepared.argv, prepared.input.map(|input| input.bytes().to_vec()))
    }

    #[test]
    fn secrets_reach_the_command_on_its_input_and_never_as_words() {
        let (argv, read) =
            input("encryption.encrypt", json!({ "passphrase": "open up", "tpm": true }));
        assert_eq!(argv[..4], ["encrypt", "system", "--yes", "--json"]);
        assert_eq!(argv[4..], ["--tpm", "--passphrase-file", "-"]);
        assert_eq!(read.as_deref(), Some(&b"open up\n"[..]));
        let (argv, read) = input("encryption.passphrase", json!({ "old": "a b", "new": "c d" }));
        assert!(!argv.iter().any(|word| word.contains("a b") || word.contains("c d")), "{argv:?}");
        assert_eq!(read.as_deref(), Some(&b"a b\nc d\n"[..]), "the old one is read first");
        let (argv, read) = input("encryption.tpm-on", json!({ "pin": "246802" }));
        assert_eq!(argv, ["encrypt", "tpm", "on", "--pin-file", "-"]);
        assert_eq!(read.as_deref(), Some(&b"246802\n"[..]));
        let (argv, read) = input("encryption.tpm-on", json!({}));
        assert_eq!(argv, ["encrypt", "tpm", "on"]);
        assert_eq!(read, None);
    }

    #[test]
    fn only_the_status_is_read_and_every_change_is_an_administrators_and_a_persons() {
        let all: Vec<_> = REGISTRY.iter().filter(|action| action.area() == AREA).collect();
        assert_eq!(all.len(), 13);
        for one in all {
            assert_eq!(one.runs(), Runs::AsAdministrator, "{}", one.id());
            assert_eq!(one.person_only(), one.changes(), "{}", one.id());
        }
        assert!(action("encryption.encrypt").secret_answer());
        assert!(action("encryption.recovery-key").secret_answer());
        assert_eq!(action("encryption.encrypt").time(), PREPARING_TIME);
        assert_eq!(action("encryption.show").time(), crate::admind::run::RUN_TIME);
    }
}
