// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a developer asks of an app's past through its environment (section
//! 24.4 of the design), as `dukovo run --watch` and `dukovo replay` do:
//!
//! - `DUKUI_RECORD=1`: what enters the app is written down. When the app is
//!   told to end for its next version (SIGTERM), it leaves its recording in
//!   its data folder ([`LEFT`]).
//! - `DUKUI_RECORD=next`: the same, and the app is that next version: it
//!   plays what the last one left and goes on from there. Without the word it
//!   is not played, since the data may be another's by now. What was left goes
//!   once the app hears that it is to end, and can leave its own: one that is
//!   ended before leaves it for the version after. What the last version left
//!   has all that the person typed, and any other start removes it.
//! - `DUKUI_REPLAY=FILE`: the app begins with what `FILE` recorded, up to
//!   the command of the number `DUKUI_REPLAY_TO`, if that is set. It goes on
//!   from there without writing its stored files, whose content the recording
//!   knows nothing of; in a window of the developer's own system it reaches
//!   no file but those made for the run (`file/within.rs`).
//! - `DUKUI_PAST=1`: it plays `DUKUI_REPLAY` and stands still there. The app
//!   starts itself again so for the inspector's line of time (`beside.rs`).
//!
//! How far it was played is said on standard error, in a line for `dukovo`
//! to read ([`SAYS`]); an app that stands still says it on its standard
//! output, to the app that started it.
//!
//! What enters an app is written down where the inspector may be opened on
//! it, so that its line of time is there when it opens, unless
//! `DUKUI_RECORD=0` says otherwise. A release build, which people have,
//! writes nothing down and plays nothing ([`KEPT`]).

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use dukui_platform::{Platform, PlatformError};
use serde_json::json;

use super::{App, Begin, OwnWindows};
use crate::error::{Error, Result};
use crate::host::AppHost;
use crate::inspector;
use crate::launch::Request;
use crate::recording::play::GoesOn;
use crate::recording::{COMPONENT_ID, KEPT, Played, Recording};
use crate::stored::store::OWN;

/// Where an app that ends for its next version leaves its recording, in
/// DukUI's own folder of its data.
const LEFT: &str = "recording.jsonl";

/// What has the app leave its recording for its next version.
const RECORD: &str = "DUKUI_RECORD";

/// What has the app stand still at the end of what it plays.
pub(super) const PAST: &str = "DUKUI_PAST";

/// The start of the line that says how far a recording was played. JSON
/// follows: `steps`, `of`, and where there are any `why` and `differs`; or
/// `error`, when nothing was played. As the app ends, `unkept` says why its
/// next version will find nothing to play.
pub(super) const SAYS: &str = "dukovo-played: ";

/// Which version of an app that `dukovo` follows this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Version {
    /// It begins afresh.
    First,
    /// It goes on where the last one stood.
    Next,
}

impl Version {
    /// What the value of [`RECORD`] says.
    fn from(value: Option<&OsStr>) -> Option<Version> {
        match value?.to_str()? {
            "1" => Some(Version::First),
            "next" => Some(Version::Next),
            _ => None,
        }
    }
}

/// Whether `dukovo` follows this app, and reads what it says.
pub(super) fn is_followed() -> bool {
    Version::from(std::env::var_os(RECORD).as_deref()).is_some()
}

/// What a developer asks of the app's past.
pub(crate) struct Asked {
    /// The recording it begins with, up to this command.
    plays: Option<(Recording, Option<usize>)>,
    /// Whether what enters it is written down.
    records: bool,
    /// The file it leaves its recording in when it ends for its next
    /// version, if it does.
    leaves: Option<PathBuf>,
    /// Whether it shows what it played and nothing more.
    stands: bool,
}

impl Asked {
    /// What the environment asks of `app`, whose own files are in `data`.
    ///
    /// # Errors
    ///
    /// When it asks for a recording that cannot be played.
    pub(crate) fn of(app: &App, data: &Path) -> Result<Asked> {
        let given = |name: &str| std::env::var_os(name);
        Asked::from(&app.id, data, inspector::allowed(), given)
    }

    /// What `given` asks of the app `id`, with its files in `data`, on which
    /// the inspector may be opened if it is `inspected`.
    fn from(
        id: &str,
        data: &Path,
        inspected: bool,
        given: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Asked> {
        let for_next = Version::from(given(RECORD).as_deref()).filter(|_| KEPT);
        let left = data.join(OWN).join(LEFT);
        if KEPT && for_next != Some(Version::Next) {
            // There may be none.
            let _ = fs::remove_file(&left);
        }
        let records = KEPT && given(RECORD).map_or(inspected, |_| for_next.is_some());
        let plain = Asked { plays: None, records, leaves: None, stands: false };
        if let Some(file) = given("DUKUI_REPLAY") {
            let to = given("DUKUI_REPLAY_TO").map(|to| to.to_str().and_then(|to| to.parse().ok()));
            let recording = match to {
                _ if !KEPT => Err("a release build plays none".to_owned()),
                Some(None) => Err("DUKUI_REPLAY_TO is no number".to_owned()),
                _ => Recording::of_app(id, Path::new(&file)),
            };
            let recording = recording.map_err(|why| {
                eprintln!("{SAYS}{}", json!({ "error": why }));
                let file = file.display();
                Error::new(format!("{id} could not start from the recording {file}"), why)
            })?;
            let stands = given(PAST).is_some_and(|value| value == "1");
            if recording.is_of_component() && id != COMPONENT_ID && !stands {
                eprintln!(
                    "{id}: a test or a preview recorded one component of it, whose steps the \
                     app plays from its own beginning"
                );
            }
            return Ok(Asked { plays: Some((recording, to.flatten())), stands, ..plain });
        }
        let Some(version) = for_next else { return Ok(plain) };
        let recording = match version {
            Version::First => None,
            Version::Next if left.exists() => {
                let read = Recording::of_app(id, &left);
                read.inspect_err(|why| eprintln!("{SAYS}{}", json!({ "error": why }))).ok()
            }
            Version::Next => {
                let why = "the last version left nothing to go on with";
                eprintln!("{SAYS}{}", json!({ "error": why }));
                None
            }
        };
        let plays = recording.map(|recording| (recording, None));
        Ok(Asked { plays, leaves: Some(left), ..plain })
    }

    /// Whether this process is to show the app as it was, beside the app
    /// itself.
    pub(crate) fn is_past() -> bool {
        KEPT && std::env::var_os(PAST).is_some_and(|value| value == "1")
    }

    /// The recording it begins with, up to which command.
    fn plays(&self) -> Option<&(Recording, Option<usize>)> {
        self.plays.as_ref().filter(|_| KEPT)
    }

    /// Has `app` begin so.
    pub(crate) fn begins(&self, app: &mut App) {
        app.begin = match self.plays() {
            Some((recording, to)) => Begin::Played(recording.clone(), *to),
            None if self.records() => Begin::Recorded,
            None => Begin::Plain,
        };
    }

    /// Opens the windows of the app of `host`, which began so: those the
    /// recording leaves open, or else its first, as `request` says.
    ///
    /// # Errors
    ///
    /// When the window server lacks what a window needs.
    pub(crate) fn opens<P: Platform>(
        &self,
        host: &mut AppHost<P>,
        windows: OwnWindows,
        request: Request,
    ) -> Result<(), PlatformError> {
        let Some((recording, _)) = self.plays() else {
            if request.quiet {
                host.open_quietly(windows);
                return Ok(());
            }
            return host.open_first(windows, request).map(drop);
        };
        let rehearsed = host.play(windows, recording);
        if self.stands {
            // It says how far it came once it shows.
            return host.show_past(rehearsed);
        }
        let goes_on = if self.is_of_a_file() { GoesOn::Apart } else { GoesOn::AsNext };
        let played = host.take_over(rehearsed, goes_on)?;
        eprintln!("{SAYS}{}", line(&played));
        Ok(())
    }

    /// Whether what enters the app is written down.
    pub(crate) fn records(&self) -> bool {
        KEPT && self.records
    }

    /// Whether the app goes on by itself from a recording that anyone may
    /// have made.
    pub(crate) fn is_of_a_file(&self) -> bool {
        self.plays().is_some() && !self.stands && !self.leaves()
    }

    /// Whether the app leaves its recording for its next version.
    pub(super) fn leaves(&self) -> bool {
        KEPT && self.leaves.is_some()
    }

    /// Removes what the last version left, once the app can leave its own.
    pub(super) fn forget_left(&self) {
        if let Some(left) = &self.leaves {
            let _ = fs::remove_file(left);
        }
    }

    /// Leaves the recording of the app of `host` for its next version.
    #[cfg_attr(
        not(any(target_os = "radix", feature = "wayland", test)),
        expect(dead_code, reason = "only an app on Dukovo is told that its next version comes")
    )]
    pub(super) fn leave<P: Platform>(&self, host: &mut AppHost<P>) {
        let (Some(left), Some(recording)) = (&self.leaves, host.recording()) else { return };
        let folder = left.parent().map_or(Ok(()), fs::create_dir_all);
        if let Err(error) = folder.and_then(|()| recording.save(left)) {
            eprintln!("{SAYS}{}", json!({ "unkept": error.to_string() }));
        }
    }
}

/// How far a recording was played, for `dukovo`.
pub(super) fn line(played: &Played) -> serde_json::Value {
    let mut line = json!({ "steps": played.steps(), "of": played.of });
    if let Some(why) = played.misfit() {
        line["why"] = why.into();
    }
    if let Some(differs) = played.differs_from() {
        line["differs"] = differs.into();
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::IntoElement as _;
    use crate::testing::TestApp;
    use crate::{Component, Cx, Element, Standard, Text, text};

    const ID: &str = "org.example.past";

    /// A data folder of a test's own.
    struct Data(PathBuf);

    impl Data {
        fn new(name: &str) -> Data {
            let folder = format!("dukui-past-{name}-{}", std::process::id());
            let data = Data(std::env::temp_dir().join(folder));
            fs::create_dir_all(data.0.join(OWN)).unwrap();
            data
        }

        fn left(&self) -> PathBuf {
            self.0.join(OWN).join(LEFT)
        }

        /// What `given` asks of the app with these files.
        fn asks(&self, given: &[(&str, &str)]) -> Result<Asked> {
            let value = |name: &str| given.iter().find(|(its, _)| *its == name);
            Asked::from(ID, &self.0, false, |name| value(name).map(|(_, value)| value.into()))
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    /// A window with nothing to do.
    struct Page;

    impl Component for Page {
        type Command = Standard;

        fn view(&self) -> Element<Standard> {
            text(Text::data("a page")).into_element()
        }

        fn run(&mut self, _: Standard, _: &mut Cx<Page>) {}
    }

    fn recording(id: &'static str) -> Recording {
        TestApp::new(App::new(id).window(|| Page)).recording()
    }

    #[test]
    fn an_app_has_a_past_only_where_a_developer_asks() {
        let data = Data::new("none");
        for given in [&[][..], &[("DUKUI_RECORD", "0")]] {
            recording(ID).save(data.left()).unwrap();
            let asked = data.asks(given).unwrap();
            assert!(asked.plays.is_none() && !asked.records && !asked.leaves(), "{given:?}");
            assert!(!data.left().exists(), "what was typed stays no longer than it is of use");
        }
        // One the inspector may be opened on is written down, and leaves
        // nothing.
        let nothing = |_: &str| None;
        let inspected = Asked::from(ID, &data.0, true, nothing).unwrap();
        assert!(inspected.records && inspected.plays.is_none() && !inspected.leaves());
        let not = |name: &str| (name == "DUKUI_RECORD").then(|| "0".into());
        assert!(!Asked::from(ID, &data.0, true, not).unwrap().records);
    }

    #[test]
    fn what_the_last_version_left_is_played_until_the_app_can_leave_its_own() {
        let data = Data::new("left");
        let next = [("DUKUI_RECORD", "next")];
        assert!(data.asks(&next).unwrap().plays.is_none(), "nothing was left");
        recording(ID).save(data.left()).unwrap();
        let ended_too_soon = data.asks(&next).unwrap();
        assert!(ended_too_soon.plays.is_some());
        let asked = data.asks(&next).unwrap();
        assert!(asked.plays.is_some() && asked.records && asked.leaves());
        assert!(!asked.is_of_a_file());
        asked.forget_left();
        assert!(data.asks(&next).unwrap().plays.is_none());
        // One that does not read does not stand in the way of the app.
        fs::write(data.left(), "{}").unwrap();
        let asked = data.asks(&next).unwrap();
        assert!(asked.plays.is_none() && asked.leaves());
    }

    #[test]
    fn a_first_version_begins_without_what_was_left_before_it() {
        let data = Data::new("first");
        recording(ID).save(data.left()).unwrap();
        let asked = data.asks(&[("DUKUI_RECORD", "1")]).unwrap();
        assert!(asked.plays.is_none() && asked.records && asked.leaves());
        assert!(!data.left().exists());
    }

    #[test]
    fn a_recording_that_is_asked_for_is_this_apps_or_the_app_does_not_start() {
        let data = Data::new("asked");
        let file = data.0.join("one.jsonl");
        let name = file.to_str().unwrap();
        recording(ID).save(&file).unwrap();
        let (whole, to) = data.asks(&[("DUKUI_REPLAY", name)]).unwrap().plays.unwrap();
        assert_eq!((whole.app(), to), (ID, None));
        let part = [("DUKUI_REPLAY", name), ("DUKUI_REPLAY_TO", "12")];
        let asked = data.asks(&part).unwrap();
        assert!(asked.is_of_a_file() && !asked.stands);
        assert_eq!(asked.plays.unwrap().1, Some(12));
        let past = [("DUKUI_REPLAY", name), ("DUKUI_PAST", "1")];
        let asked = data.asks(&past).unwrap();
        assert!(asked.stands && !asked.is_of_a_file());
        let bad = [("DUKUI_REPLAY", name), ("DUKUI_REPLAY_TO", "all")];
        assert!(data.asks(&bad).is_err());
        recording("org.example.other").save(&file).unwrap();
        let error = data.asks(&[("DUKUI_REPLAY", name)]).err().unwrap();
        assert!(format!("{error:?}").contains("a recording of org.example.other"), "{error:?}");
    }

    #[test]
    fn what_a_component_recorded_by_itself_is_played_by_its_app() {
        let data = Data::new("component");
        let file = data.0.join("one.jsonl");
        TestApp::showing(Page).recording().save(&file).unwrap();
        let (recording, _) =
            data.asks(&[("DUKUI_REPLAY", file.to_str().unwrap())]).unwrap().plays.unwrap();
        assert!(recording.is_of_component());
    }

    #[test]
    fn the_line_for_dukovo_has_only_what_there_is_to_say() {
        let played = Played { steps: 3, of: 3, misfit: None, differs: None };
        assert_eq!(line(&played), json!({ "steps": 3, "of": 3 }));
        let misfit = Some(crate::recording::play::Misfit::NoWindow);
        let played = Played { steps: 3, of: 230, misfit, differs: Some(200) };
        let why = "there is no such window any more";
        assert_eq!(line(&played), json!({ "steps": 3, "of": 230, "why": why, "differs": 200 }));
    }
}
