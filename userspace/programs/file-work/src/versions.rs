// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Earlier versions of documents, and what was never saved (ADR 1250).
//!
//! docd(8) copies a document when its app asks for that, onto the drive the
//! document is on, into a folder that no app is shown ([`is_store`]). An
//! app says when ([`Ask::Keep`](crate::apps::Ask::Keep)), and docd which
//! copies stay. What was never saved is in the app's own folder; docd has a
//! list of it, so that the person finds it in Settings.

use serde::{Deserialize, Serialize};

use crate::plan::Moment;
use crate::said::{Group, Why};

/// The folder of the versions of what is on the drive of a person's home,
/// in their home.
pub const IN_HOME: &str = ".local/share/versions";

/// What the name of the folder at the top of another drive starts with.
const ON_DRIVE: &str = ".Versions-";

/// The most drafts of one app that docd has a list of: those that were
/// changed last.
pub const DRAFTS_MAX: usize = 500;

/// The name of the folder with the versions of the person `uid` at the top
/// of a drive.
#[must_use]
pub fn on_drive(uid: u32) -> String {
    format!("{ON_DRIVE}{uid}")
}

/// Whether `path` is a folder of versions, whoever's it is, or in one.
/// `home` is the home of the person who asks.
#[must_use]
pub fn is_store(path: &str, home: &str) -> bool {
    let is_one = |name: &str| {
        let number = name.strip_prefix(ON_DRIVE);
        number.is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    crate::is_in(path, &crate::join(home, IN_HOME)) || path.split('/').any(is_one)
}

/// When a version was kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kept {
    /// Before the first change since the document was opened: it is as it
    /// was then.
    Opened,
    /// When the person pressed Save.
    Saved,
    /// When the person went on after a pause.
    Resumed,
    /// When the person chose something else over it: their own changes as
    /// they took another program's, or closed the document without saving
    /// it, or the other's as they kept their own.
    LeftOut,
}

/// Who made a version.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Keeper {
    /// The app with this ID.
    App(String),
    /// The computer, which copies the person's files from time to time.
    Computer,
}

/// An earlier version of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// What [`Ask::Version`](crate::apps::Ask::Version) names it by. It says
    /// nothing else, and is good for this file alone.
    pub id: String,
    /// When it was kept, by the clock on the wall then.
    pub moment: Moment,
    /// Its size.
    pub size: u64,
    /// At what moment of the person's work; none for the computer's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Kept>,
    /// Who made it.
    pub by: Keeper,
}

/// The earlier versions of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// The last one first.
    #[serde(flatten)]
    pub rows: Group<Version>,
    /// Why no more are kept of this file, if none are: those that there are
    /// stay. Each group says the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub none: Option<NoVersions>,
}

/// Why no version is kept of a file. The program that shows it has the
/// words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoVersions {
    /// The person has none kept (`versions.keep` of documents.json(5)).
    Off,
    /// The file is larger than all the versions of an app may be together.
    TooLarge,
    /// What stands in the way on the drive: that it can only be read
    /// ([`Why::ReadOnly`]), that the person can make no folder there
    /// ([`Why::Denied`]), that it is full, that it is gone, or that the file
    /// was changed again and again while it was copied ([`Why::Changed`]).
    Drive(Why),
}

/// Something that was never saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// The app's own name for it.
    pub id: String,
    /// What the person knows it by: "Untitled 3".
    pub title: String,
    /// What tells it from others: its first words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// When it was changed last.
    pub changed: Moment,
}

/// A draft in the list of all apps' drafts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drafted {
    /// The app's ID.
    pub app: String,
    /// The draft.
    #[serde(flatten)]
    pub draft: Draft,
}

/// The room that versions take on the drives that are here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionsUse {
    /// Those of each app that has some, the most first.
    pub apps: Vec<AppUse>,
    /// All of them, in bytes.
    pub bytes: u64,
    /// The most that the versions of one app may be on the drive of the
    /// person's home, in bytes.
    pub most: u64,
}

/// The room that the versions of one app take.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUse {
    /// Its ID.
    pub app: String,
    /// The bytes.
    pub bytes: u64,
    /// How many versions these are.
    pub count: u64,
}

#[cfg(test)]
mod tests {
    use super::{Keeper, Kept, NoVersions, Version, Versions, is_store, on_drive};
    use crate::plan::Moment;
    use crate::said::{Group, Why};

    #[test]
    fn a_folder_of_versions_is_known_wherever_it_is() {
        let home = "/users/dana";
        assert_eq!(on_drive(1000), ".Versions-1000");
        for path in [
            "/users/dana/.local/share/versions",
            "/users/dana/.local/share/versions/0a/1",
            "/volumes/STICK/.Versions-1000",
            "/volumes/STICK/.Versions-1001/0a/index.json",
        ] {
            assert!(is_store(path, home), "{path}");
        }
        for path in [
            "/users/dana/.local/share",
            "/users/dana/.local/share/versions2",
            "/users/dana/versions",
            "/volumes/STICK/.Versions-",
            "/volumes/STICK/.Versions-mine/a",
            "/volumes/STICK/a.Versions-1000",
        ] {
            assert!(!is_store(path, home), "{path}");
        }
    }

    #[test]
    fn the_words_are_these() {
        let version = |why, by| Version { id: "7".into(), moment: Moment(5, 0), size: 12, why, by };
        let rows = vec![
            version(Some(Kept::Saved), Keeper::App("org.one".into())),
            version(None, Keeper::Computer),
        ];
        let versions = Versions {
            rows: Group { rows, more: true },
            none: Some(NoVersions::Drive(Why::ReadOnly)),
        };
        let said = concat!(
            r#"{"rows":[{"id":"7","moment":[5,0],"size":12,"why":"saved","by":{"app":"org.one"}},"#,
            r#"{"id":"7","moment":[5,0],"size":12,"by":"computer"}],"more":true,"#,
            r#""none":{"drive":"read-only"}}"#
        );
        assert_eq!(serde_json::to_string(&versions).unwrap(), said);
        assert_eq!(serde_json::from_str::<Versions>(said).unwrap(), versions);
        let bare: Versions = serde_json::from_str(r#"{"rows":[]}"#).unwrap();
        assert_eq!(bare, Versions { rows: Group { rows: vec![], more: false }, none: None });
    }
}
