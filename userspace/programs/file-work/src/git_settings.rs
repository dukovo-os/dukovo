// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd(8) tells an app of the person's Git settings, once they allowed
//! it (`git.settings`, [`Ask::GitSettings`](crate::apps::Ask::GitSettings)):
//! the values that name them on a commit, and nothing else of the files.
//!
//! There is no field for anything that Git would run, send or sign in with,
//! and no message that writes. docd's `git_settings` says which keys are
//! read and which values are left out.

use serde::{Deserialize, Serialize};

/// The most bytes of one value, and of one rule's condition.
pub const VALUE_MAX: usize = 1024;

/// The most rules in an answer.
pub const RULES_MAX: usize = 64;

/// The most bytes of an answer, as JSON.
pub const ANSWER_MAX: usize = 64 << 10;

/// The person's Git settings, as far as an app is told them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Who the person is where no rule says otherwise.
    pub usual: Identity,
    /// `commit.gpgSign`: whether commits are signed.
    pub signs_commits: Option<bool>,
    /// `init.defaultBranch`.
    pub default_branch: Option<String>,
    /// What differs under a condition, from `includeIf`.
    pub rules: Vec<Rule>,
    /// How many values and rules were left out: a value that is too long, has
    /// a character that a person would not see or is not what its key takes,
    /// and a rule whose condition an app cannot judge, holds a password or
    /// stands within another's.
    pub left_out: u32,
}

/// Who commits are by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// `user.name`.
    pub name: Option<String>,
    /// `user.email`.
    pub email: Option<String>,
    /// What commits are signed with, from `user.signingKey` and `gpg.format`.
    pub signing: Option<Signing>,
}

/// A key that signs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signing {
    /// What kind of key it is.
    pub format: SigningFormat,
    /// The path of a key's file as it is written, a key's ID, or the public
    /// half of an SSH key. What is in the file is not read, and a private key
    /// that stands here is left out.
    pub key: String,
}

/// What `gpg.format` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SigningFormat {
    /// OpenPGP, as where nothing is said.
    #[default]
    Openpgp,
    /// An SSH key.
    Ssh,
    /// An X.509 certificate.
    X509,
}

/// What differs where a condition of `includeIf` holds. A value that is not
/// here is as the usual one. Where more than one holds, the last of them that
/// says a value has the say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    condition: String,
    /// Who the person is there.
    pub identity: Identity,
    /// `commit.gpgSign` there.
    pub signs_commits: Option<bool>,
    /// `init.defaultBranch` there.
    pub default_branch: Option<String>,
}

impl Rule {
    /// The rule for `condition`, which says nothing yet.
    #[must_use]
    pub fn new(condition: impl Into<String>) -> Rule {
        let condition = condition.into();
        Rule { condition, identity: Identity::default(), signs_commits: None, default_branch: None }
    }

    /// The condition as the file has it: `gitdir:~/Work/`, `gitdir/i:...` or
    /// `hasconfig:remote.*.url:...`.
    #[must_use]
    pub fn condition(&self) -> &str {
        &self.condition
    }
}
