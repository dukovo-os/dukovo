// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who keeps the earlier versions of documents: docd(8), which has them
//! beside the documents on their own drive (ADR 1250), or, in a test, the
//! test's own memory. Each call waits for it, so it is made in a task.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use file_work::apps::{Refused, Settings};
use file_work::plan::Moment;
use file_work::said::Why;
use file_work::versions::{self, Keeper as By, Kept, NoVersions};

use crate::file::service::{NotDone, Service};
use crate::recording::kept::{own_by_serde, own_lists, own_record, own_variants};
use crate::stored::store::OWN;
use crate::{DateTime, FileRef, Text, log};

/// An earlier version of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) id: String,
    pub(crate) moment: DateTime,
    pub(crate) size: u64,
    pub(crate) by: MadeBy,
}

own_record!(Version { id, moment, size, by });
own_lists!(Version);

/// Who made a version, and when in the person's work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MadeBy {
    /// This app, or the one with this ID.
    App(String, Kept),
    /// The computer's hourly copies.
    Computer,
    /// Nobody knows who.
    Found,
}

own_variants!(MadeBy { Computer, Found; App(app, why) });
own_by_serde!(Kept);

/// The versions there are, the last one first, and why no more are kept, if
/// none are.
pub(crate) type Versions = (Vec<Version>, Option<Text>);

pub(crate) trait Keep: Send + Sync {
    /// Keeps a version of `file` as it is on the disk now, or says why there
    /// is none.
    fn keep(&self, file: &FileRef, why: Kept) -> Result<(), Text>;

    /// Keeps `left_out`, which the person left out of `file`, as a version,
    /// or says why there is none.
    fn keep_left_out(&self, file: &FileRef, left_out: &[u8]) -> Result<(), Text>;

    /// The versions of `file`.
    fn versions(&self, file: &FileRef) -> Versions;

    /// The version `id` of `file`, to be read.
    fn open(&self, file: &FileRef, id: &str) -> io::Result<File>;

    /// Tells the person's list of what was never saved that the app has
    /// `drafts` and no others, and gives the IDs of those that the person
    /// deleted there.
    fn drafts(&self, drafts: Vec<versions::Draft>) -> Vec<String>;

    /// What the person chose for documents, if it is known.
    fn settings(&self) -> Option<Settings>;
}

/// docd, asked for the app with this ID.
pub(crate) struct Docd {
    pub(crate) service: Arc<Service>,
    pub(crate) app: String,
    /// A folder of the app's own.
    pub(crate) data: PathBuf,
}

impl Keep for Docd {
    fn keep(&self, file: &FileRef, why: Kept) -> Result<(), Text> {
        self.service.keep_version(&file.path(), why, &self.app).map_err(|error| {
            log::info(format_args!("no version was kept of {file:?}: {error}"));
            not_done(&error)
        })
    }

    fn keep_left_out(&self, file: &FileRef, left_out: &[u8]) -> Result<(), Text> {
        let kept = nameless(&self.data, left_out)
            .map_err(NotDone::Gone)
            .and_then(|held| self.service.keep_left_out(&file.path(), &held, &self.app));
        kept.map_err(|error| {
            log::info(format_args!("what was left out of {file:?} is no version: {error}"));
            not_done(&error)
        })
    }

    fn versions(&self, file: &FileRef) -> Versions {
        match self.service.versions(&file.path()) {
            Ok((versions, none)) => {
                let versions = versions.into_iter().map(|version| Version {
                    id: version.id,
                    moment: at(version.moment),
                    size: version.size,
                    by: match (version.by, version.why) {
                        (By::App(app), why) => MadeBy::App(app, why.unwrap_or(Kept::Saved)),
                        (By::Computer, _) => MadeBy::Computer,
                        (By::Found, _) => MadeBy::Found,
                    },
                });
                (versions.collect(), none.as_ref().map(no_versions))
            }
            Err(error) => (Vec::new(), Some(not_done(&error))),
        }
    }

    fn open(&self, file: &FileRef, id: &str) -> io::Result<File> {
        self.service.version(&file.path(), id.to_owned()).map_err(|error| match error {
            NotDone::Gone(error) => error,
            NotDone::Refused(why) => io::Error::other(format!("{why:?}")),
        })
    }

    fn drafts(&self, drafts: Vec<versions::Draft>) -> Vec<String> {
        self.service.drafts(drafts, &self.app).unwrap_or_else(|error| {
            log::info(format_args!("Settings does not list what was never saved: {error}"));
            Vec::new()
        })
    }

    fn settings(&self) -> Option<Settings> {
        let said = self.service.settings();
        said.inspect_err(|error| {
            log::info(format_args!("it is not known how documents are to be saved: {error}"));
        })
        .ok()
    }
}

/// A file in `folder` that holds `bytes` and has no name any more, so that
/// nothing is left of it.
fn nameless(folder: &Path, bytes: &[u8]) -> io::Result<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = folder.join(OWN);
    fs::create_dir_all(&folder)?;
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("left-out-{}-{number}", std::process::id()));
    // One that a crash left, of a process that had this one's number.
    let _ = fs::remove_file(&path);
    let mut file = File::options().read(true).write(true).create_new(true).open(&path)?;
    fs::remove_file(&path)?;
    file.write_all(bytes)?;
    Ok(file)
}

fn at(Moment(seconds, nanoseconds): Moment) -> DateTime {
    let since = Duration::new(u64::try_from(seconds).unwrap_or(0), nanoseconds);
    DateTime::of_system(UNIX_EPOCH + since)
}

fn message(name: &str) -> Text {
    Text::message(format!("dukui-versions-{name}"))
}

/// Why there are none where nobody keeps any.
pub(super) fn none() -> Text {
    message("none")
}

/// Why a document that is a folder, or that must leave no copies, has no
/// versions.
pub(super) fn never() -> Text {
    message("never")
}

/// Why docd keeps no version, as the person reads it.
fn no_versions(why: &NoVersions) -> Text {
    message(match why {
        NoVersions::Off => "off",
        NoVersions::TooLarge => "too-large",
        NoVersions::Drive(Why::ReadOnly | Why::Denied) => "drive-read-only",
        NoVersions::Drive(Why::Full) => "drive-full",
        NoVersions::Drive(_) => "drive",
    })
}

fn not_done(error: &NotDone) -> Text {
    match error {
        NotDone::Refused(Refused::NotKept(why)) => no_versions(why),
        NotDone::Refused(Refused::NotYours) => message("not-yours"),
        _ => message("none"),
    }
}
