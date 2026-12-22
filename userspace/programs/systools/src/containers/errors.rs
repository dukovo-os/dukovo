// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The error IDs of containers(1) (ADR 1156): which ID the last line of
//! Podman's error output stands for (docs/errors/CTR-*.md).
//!
//! Podman has no error codes of its own, so the words of its errors are
//! matched, as `libpod/define/errors.go`, containers/storage,
//! containers/common and Hull write them. A message that none of these
//! words are in keeps its text and gets CTR-114.

/// Each ID with the words, in lower case, that tell it apart. The first
/// row with a word in the line wins, so a taken port ("address already in
/// use") is found before a taken name ("already in use").
const WORDS: &[(&str, &[&str])] = &[
    (
        "CTR-107",
        &[
            "address already in use",
            "cannot listen on",
            "cannot bind tcp port",
            "cannot bind udp port",
        ],
    ),
    ("CTR-108", &["source image rejected", "rejected by policy", "a signature was required"]),
    ("CTR-109", &["image is in use by a container", "image used by"]),
    ("CTR-112", &["a restore cannot make again"]),
    // Hull's refusal of a state is no refusal to checkpoint the container.
    ("CTR-113", &["cannot be checkpointed in"]),
    ("CTR-112", &["cannot be checkpointed"]),
    ("CTR-106", &["already in use", "already exists", "secret name in use"]),
    (
        "CTR-103",
        &[
            "no such container",
            "no container with name or id",
            "no such pod",
            "no pod with name",
            "no such volume",
            "no volume with name",
            "no such secret",
            "no secret with name or id",
            "network not found",
            "unable to find network",
            "no such network",
            "image not known",
            "no such image",
        ],
    ),
    (
        "CTR-113",
        &[
            "container state improper",
            "is not running",
            "is not paused",
            "is paused",
            "is stopped",
            "can only be used on running containers",
            "is being removed",
        ],
    ),
];

/// The ID for Podman's error line `line`.
pub fn id_of(line: &str) -> &'static str {
    let line = line.to_ascii_lowercase();
    // Hull's refusal of a port it cannot publish, as
    // `publishing tcp port 8080: Occupied`.
    if line.contains("publishing ") && line.contains(" port ") && line.contains("occupied") {
        return "CTR-107";
    }
    WORDS
        .iter()
        .find(|(_, words)| words.iter().any(|word| line.contains(word)))
        .map_or("CTR-114", |(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn podmans_and_hulls_words_have_their_ids() {
        for (line, id) in [
            (r#"no container with name or ID "web" found: no such container"#, "CTR-103"),
            (r#"no such container "web""#, "CTR-103"),
            ("web: image not known", "CTR-103"),
            ("unable to find network with name or ID net: network not found", "CTR-103"),
            (r#"no volume with name "v" found: no such volume"#, "CTR-103"),
            (r#"no secret with name or id "s": no such secret"#, "CTR-103"),
            (
                r#"creating container storage: the container name "web" is already in use by 0123. You have to remove that container to be able to reuse that name: that name is already in use"#,
                "CTR-106",
            ),
            ("volume with name v already exists: volume already exists", "CTR-106"),
            ("netavark: network already exists net", "CTR-106"),
            ("web-TOKEN: secret name in use", "CTR-106"),
            ("netavark: publishing tcp port 8080: Occupied", "CTR-107"),
            (
                "cannot listen on tcp port :8080: listen tcp4 :8080: bind: address already in use",
                "CTR-107",
            ),
            (
                "initializing source docker://x/y:z: Source image rejected: Running image docker://x/y:z is rejected by policy.",
                "CTR-108",
            ),
            (
                "image used by 0123: image is in use by a container: consider listing external containers and force-removing image",
                "CTR-109",
            ),
            (
                "descriptor 7 of process 2: a network socket on the person's own network, which a restore cannot make again: give the container a network namespace: OCI runtime error",
                "CTR-112",
            ),
            ("Container cannot be checkpointed in exited state", "CTR-113"),
            (r#""exited" is not running, can't pause: container state improper"#, "CTR-113"),
            (r#""0123" is not paused, can't unpause: container state improper"#, "CTR-113"),
            ("cannot start paused container 0123: container state improper", "CTR-113"),
            (
                "cannot remove container 0123 as it is running - running or paused containers cannot be removed without force: container state improper",
                "CTR-113",
            ),
            ("top can only be used on running containers", "CTR-113"),
            (
                "crun: executable file `/no-such-program` not found: OCI runtime attempted to invoke a command that was not found",
                "CTR-114",
            ),
            (
                "volume v is being used by the following container(s): 0123: volume is being used",
                "CTR-114",
            ),
            ("open /x: no such file or directory", "CTR-114"),
        ] {
            assert_eq!(id_of(line), id, "{line}");
        }
    }
}
