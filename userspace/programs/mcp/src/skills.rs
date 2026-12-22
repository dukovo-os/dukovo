// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Skills extension (`io.modelcontextprotocol/skills`): the entries
//! that `skills/list` and `skills/get` answer with. A skill's files are
//! resources, read with `resources/read`, so an entry carries each file's
//! digest and size for the client to check what it reads. The extension
//! is defined from revision 2026-07-28 on, and directory reads are not
//! offered.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};

/// The extension's identifier, in a server's capabilities.
pub const EXTENSION: &str = "io.modelcontextprotocol/skills";

/// One file of a skill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillFile {
    /// Its address, such as `skill://notes/review/SKILL.md`.
    pub uri: String,
    /// `sha256:` and 64 lowercase hexadecimal digits.
    pub digest: String,
    /// Its length in bytes.
    pub size: u64,
}

impl SkillFile {
    /// The entry of the file at `uri` that holds `bytes`.
    pub fn of(uri: impl Into<String>, bytes: &[u8]) -> SkillFile {
        let size = bytes.len() as u64;
        SkillFile { uri: uri.into(), digest: digest(bytes), size }
    }
}

/// The digest of `bytes`, as an entry writes it.
pub fn digest(bytes: &[u8]) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, bytes);
    format!("sha256:{}", hex(hash.as_ref()))
}

/// `bytes` in lowercase hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut text, byte| {
        // Writing to a string does not fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// A skill, as a list or a get shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    /// The address of its `SKILL.md`.
    pub uri: String,
    /// The frontmatter of `SKILL.md`, every field of it.
    pub frontmatter: Map<String, Value>,
    /// Every file, `SKILL.md` among them.
    pub files: Vec<SkillFile>,
}

impl Skill {
    /// The entry as JSON.
    pub(crate) fn json(&self) -> Value {
        let files: Vec<Value> = self
            .files
            .iter()
            .map(|file| json!({ "uri": file.uri, "digest": file.digest, "size": file.size }))
            .collect();
        json!({ "uri": self.uri, "frontmatter": self.frontmatter, "resources": files })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_s_entry_has_its_sha_256_and_length() {
        let file = SkillFile::of("skill://a/b/SKILL.md", b"abc");
        assert_eq!(
            file.digest,
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(file.size, 3);
    }
}
