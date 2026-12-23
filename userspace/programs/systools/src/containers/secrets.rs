// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secret values for a container's environment (ADR 1156): read from
//! standard input, never from the command line, where `ps` and the audit
//! log would show them, kept by Podman as secrets of its own, and given to
//! the container as environment variables.
//!
//! The input is pairs `NAME\0VALUE\0`, byte for byte, so a value may hold
//! newlines and anything else but a NUL. Each becomes the Podman secret
//! `CONTAINER-NAME`, labelled with [`LABEL`] for the container, and the
//! run gets `--secret CONTAINER-NAME,type=env,target=NAME`. A run that
//! fails takes away the secrets it made ([`Made`]); removing the container
//! takes away its own ([`remove`]).

use std::io::Read;

use serde::Deserialize;

use super::podman::Podman;
use super::stop;
use crate::util::{Fail, fail, usage};

/// The label that names the container a secret was made for.
pub const LABEL: &str = "io.dukovo.containers.for";

/// The most secrets one run takes.
pub const SECRETS_MAX: usize = 32;

/// The longest secret value: Podman's limit for a secret's data.
pub const VALUE_MAX: usize = 512_000;

/// The most bytes read from standard input.
pub const INPUT_MAX: usize = 1 << 20;

/// The longest Podman secret name, as Podman's names go.
const SECRET_NAME_MAX: usize = 253;

/// One secret value, for the environment variable `name`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    /// The variable's name.
    pub name: String,
    /// Its value, as given.
    pub value: Vec<u8>,
}

impl std::fmt::Debug for Secret {
    // A value is never printed, in a test's failure or anywhere else.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret").field("name", &self.name).finish_non_exhaustive()
    }
}

/// Whether `name` is an environment variable's name:
/// `[A-Za-z_][A-Za-z0-9_]*`.
pub fn variable_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The secrets in `input`, pairs `NAME\0VALUE\0`.
///
/// # Errors
///
/// A usage failure for input that does not end a pair with a NUL, a name
/// that is no variable's or comes twice, an empty name, more than
/// [`SECRETS_MAX`] pairs, or a value longer than [`VALUE_MAX`].
pub fn read_pairs(input: &[u8]) -> Result<Vec<Secret>, Fail> {
    let refused = |why: String| usage(format!("the secrets on standard input: {why}"));
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let Some(body) = input.strip_suffix(&[0]) else {
        return Err(refused("each name and value ends with a NUL byte".into()));
    };
    let fields: Vec<&[u8]> = body.split(|byte| *byte == 0).collect();
    if !fields.len().is_multiple_of(2) {
        return Err(refused("a name has no value".into()));
    }
    if fields.len() / 2 > SECRETS_MAX {
        return Err(refused(format!("at most {SECRETS_MAX} are taken")));
    }
    let mut secrets: Vec<Secret> = Vec::new();
    for pair in fields.chunks(2) {
        let name = std::str::from_utf8(pair[0]).ok().filter(|name| variable_ok(name));
        let Some(name) = name else {
            return Err(refused("a name is not an environment variable's".into()));
        };
        if secrets.iter().any(|secret| secret.name == name) {
            return Err(refused(format!("{name} comes twice")));
        }
        if pair[1].len() > VALUE_MAX {
            return Err(refused(format!("the value of {name} is longer than {VALUE_MAX} bytes")));
        }
        secrets.push(Secret { name: name.to_string(), value: pair[1].to_vec() });
    }
    Ok(secrets)
}

/// The secrets on standard input ([`read_pairs`]).
///
/// # Errors
///
/// As [`read_pairs`], and for more than [`INPUT_MAX`] bytes.
pub fn read_input() -> Result<Vec<Secret>, Fail> {
    let mut input = Vec::new();
    let limit = u64::try_from(INPUT_MAX + 1).unwrap_or(u64::MAX);
    std::io::stdin()
        .take(limit)
        .read_to_end(&mut input)
        .map_err(|error| fail(format!("cannot read the secrets on standard input: {error}")))?;
    if input.len() > INPUT_MAX {
        return Err(usage(format!(
            "the secrets on standard input are more than {INPUT_MAX} bytes"
        )));
    }
    read_pairs(&input)
}

/// The Podman secret that holds the variable `variable` of `container`.
pub fn podman_name(container: &str, variable: &str) -> String {
    format!("{container}-{variable}")
}

/// The secrets one run made, which go again unless the run went through
/// ([`Made::keep`]).
pub struct Made<'a> {
    podman: &'a Podman,
    container: String,
    names: Vec<String>,
    kept: bool,
}

impl Made<'_> {
    /// Podman's `create` arguments that give the container its secrets.
    pub fn arguments(&self) -> Vec<String> {
        self.names
            .iter()
            .flat_map(|name| {
                let variable = &name[self.container.len() + 1..];
                ["--secret".to_string(), format!("{name},type=env,target={variable}")]
            })
            .collect()
    }

    /// Keeps the secrets: the run that uses them went through.
    pub fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for Made<'_> {
    fn drop(&mut self) {
        if !self.kept && !self.names.is_empty() {
            // The run already failed; its own failure is what is told.
            let mut args = vec!["secret".to_string(), "rm".to_string()];
            args.extend(self.names.iter().cloned());
            let _ = self.podman.output(&args);
        }
    }
}

/// Makes `secrets` as Podman's for `container`, each value on Podman's
/// standard input.
///
/// # Errors
///
/// CTR-105 for secrets with no container name, or names too long
/// together; Podman's failure for one it does not make, with those made
/// before it taken away again, as when a signal asks for the end.
pub fn make<'a>(
    podman: &'a Podman,
    container: Option<&str>,
    secrets: &[Secret],
) -> Result<Made<'a>, Fail> {
    let container = match (container, secrets.is_empty()) {
        (Some(container), _) => container,
        (None, true) => "",
        (None, false) => {
            return Err(fail(
                "a container given secrets needs a name, which its secrets are named by (CTR-105)"
                    .into(),
            ));
        }
    };
    let mut made =
        Made { podman, container: container.to_string(), names: Vec::new(), kept: false };
    for secret in secrets {
        let name = podman_name(container, &secret.name);
        if name.len() > SECRET_NAME_MAX {
            return Err(fail(format!(
                "the secret {name} would be longer than {SECRET_NAME_MAX} bytes: give the \
                 container a shorter name (CTR-105)"
            )));
        }
        let label = format!("{LABEL}={container}");
        let args = ["secret", "create", "--label", &label, &name, "-"];
        podman.output_with(&args, &secret.value)?;
        made.names.push(name);
        stop::check()?;
    }
    Ok(made)
}

/// What `podman secret inspect` says of a secret that this reads.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Inspected {
    spec: Spec,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Spec {
    name: String,
    #[serde(default)]
    labels: Option<std::collections::BTreeMap<String, String>>,
}

/// Those of the secrets `names` that `inspected`, Podman's `secret
/// inspect` output, says were made for the container they are named by.
fn made_among(inspected: &[u8], names: &[String]) -> Result<Vec<String>, Fail> {
    let read: Vec<Inspected> = serde_json::from_slice(inspected).map_err(|error| {
        fail(format!("Podman's secret inspect does not read: {error} (CTR-114)"))
    })?;
    let made = |spec: &Spec| {
        let container = spec.labels.as_ref().and_then(|labels| labels.get(LABEL));
        names.contains(&spec.name)
            && container.map(String::as_str) == spec.name.rsplit_once('-').map(|(name, _)| name)
    };
    Ok(read.into_iter().map(|secret| secret.spec).filter(made).map(|spec| spec.name).collect())
}

/// Takes away those of the secrets `names`, a removed container's
/// ([`super::record::Inspected::unshared_secrets`]), that [`make`] made. One
/// that is gone already is left out: `podman secret ls` prints no JSON
/// and no labels, so it gives the IDs, and `secret inspect` the rest.
///
/// # Errors
///
/// Podman's failure.
pub fn remove(podman: &Podman, names: &[String]) -> Result<(), Fail> {
    if names.is_empty() {
        return Ok(());
    }
    let listed = podman.output(&["secret", "ls", "--quiet"])?;
    let listed = String::from_utf8_lossy(&listed);
    let ids: Vec<&str> = listed.split_whitespace().collect();
    if ids.is_empty() {
        return Ok(());
    }
    let inspected = podman.output(&[&["secret", "inspect"][..], &ids].concat())?;
    let made = made_among(&inspected, names)?;
    if made.is_empty() {
        return Ok(());
    }
    let made: Vec<&str> = made.iter().map(String::as_str).collect();
    podman.output(&[&["secret", "rm"][..], &made].concat()).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_read_byte_for_byte() {
        let input = b"TOKEN\0line one\nline two\n\0EMPTY\0\0";
        let secrets = read_pairs(input).unwrap();
        assert_eq!(secrets.len(), 2);
        assert_eq!(
            (secrets[0].name.as_str(), &secrets[0].value[..]),
            ("TOKEN", &b"line one\nline two\n"[..])
        );
        assert_eq!((secrets[1].name.as_str(), &secrets[1].value[..]), ("EMPTY", &b""[..]));
        assert!(read_pairs(b"").unwrap().is_empty());
    }

    #[test]
    fn broken_pairs_are_refused_without_their_values() {
        for (input, why) in [
            (&b"TOKEN\0secret"[..], "ends with a NUL"),
            (&b"TOKEN\0"[..], "has no value"),
            (&b"1X\0v\0"[..], "not an environment variable's"),
            (&b"A B\0v\0"[..], "not an environment variable's"),
            (&b"\0v\0"[..], "not an environment variable's"),
            (&b"A\0v\0A\0w\0"[..], "A comes twice"),
        ] {
            let refused = read_pairs(input).unwrap_err();
            assert!(refused.usage);
            assert!(refused.message.contains(why), "{refused:?}");
            assert!(!refused.message.contains("secret\"") && !refused.message.contains("=v"));
        }
        let many: Vec<u8> =
            (0..=SECRETS_MAX).flat_map(|n| format!("V{n}\0x\0").into_bytes()).collect();
        assert!(read_pairs(&many).unwrap_err().message.contains("at most"));
        let mut long = b"BIG\0".to_vec();
        long.extend(std::iter::repeat_n(b'x', VALUE_MAX + 1));
        long.push(0);
        assert!(read_pairs(&long).unwrap_err().message.contains("longer than"));
    }

    #[test]
    fn a_value_never_shows_in_debug_output() {
        let secret = Secret { name: "TOKEN".into(), value: b"hunter2".to_vec() };
        assert!(!format!("{secret:?}").contains("hunter2"));
    }

    #[test]
    fn only_the_secrets_made_for_the_container_are_taken_away() {
        let inspected = br#"[
            {"ID": "1", "Spec": {"Name": "web-TOKEN", "Labels": {"io.dukovo.containers.for": "web"}}},
            {"ID": "2", "Spec": {"Name": "web-OTHER", "Labels": {}}},
            {"ID": "3", "Spec": {"Name": "web-db-KEY", "Labels": {"io.dukovo.containers.for": "web-db"}}},
            {"ID": "4", "Spec": {"Name": "web-NULL", "Labels": null}},
            {"ID": "5", "Spec": {"Name": "web-LATER", "Labels": {"io.dukovo.containers.for": "web"}}}
        ]"#;
        let names = ["web-TOKEN", "web-OTHER", "web-NULL", "web-GONE"].map(String::from);
        assert_eq!(made_among(inspected, &names).unwrap(), ["web-TOKEN"]);
        assert_eq!(made_among(inspected, &["web-db-KEY".into()]).unwrap(), ["web-db-KEY"]);
    }
}
