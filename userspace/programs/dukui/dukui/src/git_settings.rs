// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's name, email and signing key from Git's settings, for an app
//! that they allowed it (`git.settings`).
//!
//! The app asks with [`PermissionRequest::git_settings`](crate::PermissionRequest::git_settings),
//! and then [`read`] gives what docd(8) reads of the person's files. The app
//! never sees the files, and nothing here writes them: it writes what it
//! needs into a repository's own settings.
//!
//! An app can keep what it has read, also after the person takes the
//! permission back. From then on [`read`] is refused.
//!
//! ```
//! use dukui::git_settings::{self, Identity};
//!
//! # async fn offer(profile: impl Fn(&str, &Identity)) -> Result<(), git_settings::ReadError> {
//! let settings = git_settings::read().await?;
//! let Identity { name, email, signing } = &settings.usual;
//! for rule in &settings.rules {
//!     // Such as the condition "gitdir:~/Work/".
//!     profile(rule.condition(), &rule.identity);
//! }
//! # let _ = (name, email, signing);
//! # Ok(())
//! # }
//! ```
//!
//! When [`read`] fails with [`ReadError::Unreadable`], `git config --list
//! --includes` in a terminal shows most often why. A test gives the settings
//! with `TestApp::set_git_settings`.

use std::fmt;

pub use file_work::git_settings::{Identity, Rule, Settings, Signing, SigningFormat};

use crate::Text;
use crate::file::on_pool;
use crate::file::service::{NotDone, Service};

/// Why [`read`] gave no settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadError {
    /// The person does not let the app read them.
    Denied,
    /// A file of theirs cannot be read, or is not as Git writes it.
    Unreadable,
    /// Nothing on this system reads them for the app.
    Unavailable,
}

impl ReadError {
    /// Why, as the person reads it.
    #[must_use]
    pub fn reason(self) -> Text {
        Text::message(match self {
            ReadError::Denied => "dukui-git-settings-denied",
            ReadError::Unreadable => "dukui-git-settings-unreadable",
            ReadError::Unavailable => "dukui-git-settings-unavailable",
        })
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ReadError::Denied => "the app may not read Git's settings",
            ReadError::Unreadable => "Git's settings cannot be read",
            ReadError::Unavailable => "nothing reads Git's settings for apps here",
        })
    }
}

impl std::error::Error for ReadError {}

/// The person's Git settings as they are now. The permission is looked at
/// for each reading.
///
/// # Errors
///
/// A [`ReadError`] without the permission `git.settings`, when a file of the
/// person's cannot be read, and on a system that has no docd(8).
pub async fn read() -> Result<Settings, ReadError> {
    #[cfg(feature = "testing")]
    if let Some(answer) = crate::task::current_inbox().and_then(|inbox| inbox.git.answer()) {
        return answer;
    }
    on_pool(|| {
        let service = Service::of_the_person().ok_or(ReadError::Unavailable)?;
        service.git_settings().map_err(|error| refused(&error))
    })
    .await
}

fn refused(error: &NotDone) -> ReadError {
    use file_work::apps::Refused;
    match error {
        NotDone::Refused(Refused::NotAllowed) => ReadError::Denied,
        NotDone::Refused(Refused::Failed(_)) => ReadError::Unreadable,
        _ => {
            crate::log::info(format_args!("Git's settings are not read: {error}"));
            ReadError::Unavailable
        }
    }
}
