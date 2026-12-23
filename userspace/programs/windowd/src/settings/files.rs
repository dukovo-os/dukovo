// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings files of a window server that runs: read at its start and
//! whenever one of them holds something else, whoever wrote it (ADR 1207),
//! and changed where the person chose something in a window's menu or by a
//! key.
//!
//! With them goes the link that names the computer's time zone. It is no
//! setting of the desktop's, but the formats of a person who chose none
//! are those of the zone's country (ADR 1212), and the hours of the tint
//! and of the theme are of its clock.

use std::collections::BTreeSet;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use settings_file::hours::WallClock;
use settings_file::region::{self, Formats};
use settings_file::windows::fixes;
use settings_file::{Change, Watched, change, object_of, read, with, without};

use super::screens::ScreensSet;
use super::{Choice, SYSTEM, Settings, SignIn, with_app, with_choice};

/// What the person's own file holds of the screens: `screens` and
/// `layouts`, each if it has it. What a trial of a change puts back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnScreens {
    screens: Option<Value>,
    layouts: Option<Value>,
}

impl OwnScreens {
    fn of(file: Option<&Path>) -> OwnScreens {
        let text = file.and_then(|file| read(file).ok().flatten());
        text.and_then(|text| OwnScreens::from_text("", &text).ok()).unwrap_or_default()
    }

    /// Those of `text`, a settings file's or [`OwnScreens::text`], which is
    /// that of the file `name`.
    ///
    /// # Errors
    ///
    /// That it is no JSON object, for the person to read.
    pub fn from_text(name: &str, text: &str) -> Result<OwnScreens, String> {
        let mut root = object_of(name, text)?;
        Ok(OwnScreens { screens: root.remove("screens"), layouts: root.remove("layouts") })
    }

    /// A settings file that holds them and nothing else.
    pub fn text(&self) -> String {
        let has = [("screens", &self.screens), ("layouts", &self.layouts)];
        let has = has.into_iter().filter_map(|(name, value)| Some((name, value.clone()?)));
        let root: Map<String, Value> = has.map(|(name, value)| (name.to_owned(), value)).collect();
        Value::from(root).to_string()
    }
}

/// The settings files, and what they were last found to hold.
#[derive(Debug)]
pub struct Files {
    system: PathBuf,
    /// The person's own, if their home folder is known.
    personal: Option<PathBuf>,
    localtime: PathBuf,
    /// The time zone database.
    zones: PathBuf,
    watched: Watched,
    /// What was wrong when the settings were last laid, which is said
    /// once and not at every change of another key.
    wrong: BTreeSet<String>,
    /// The keys and the groups that the system's file alone sets.
    fixed: BTreeSet<String>,
    /// The screens of the person's file as it was last read, with what
    /// windowd wrote since. What another program wrote is not of them until
    /// it is read, so that it is tried.
    own_screens: OwnScreens,
}

impl Files {
    /// The system's file and the person's own, `personal`, if their home
    /// folder is known.
    pub fn new(personal: Option<PathBuf>) -> Files {
        let [system, localtime, zones] = [SYSTEM, region::LOCALTIME, region::DATABASE];
        Files::at(system.into(), personal, localtime.into(), zones.into())
    }

    /// As [`Files::new`], with the system's file at `system`, the link of
    /// the time zone at `localtime` and the time zone database at `zones`.
    pub fn at(
        system: PathBuf,
        personal: Option<PathBuf>,
        localtime: PathBuf,
        zones: PathBuf,
    ) -> Files {
        let watched =
            Watched::new([&*system].into_iter().chain(personal.as_deref()), [&*localtime]);
        let (wrong, fixed) = (BTreeSet::new(), BTreeSet::new());
        let own_screens = OwnScreens::default();
        Files { system, personal, localtime, zones, watched, wrong, fixed, own_screens }
    }

    /// The descriptor to wait on until it can be read, for a change of the
    /// files.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.watched.waited_on()
    }

    /// When the files are to be looked at, on the monotonic clock, if one
    /// was written.
    pub fn due(&self) -> Option<u64> {
        self.watched.due()
    }

    /// Whether the files hold something else at `now_ns`, and the settings
    /// are to be laid again. `heard` says that [`Files::waited_on`] can be
    /// read.
    pub fn changed(&mut self, heard: bool, now_ns: u64) -> bool {
        if !heard && !self.watched.is_due(now_ns) {
            return false;
        }
        let changed = self.watched.changed(now_ns);
        if changed.contains(&self.localtime) {
            match region::zone_of(&self.localtime) {
                Some(zone) => eprintln!("desktop: the time zone is {zone}"),
                None => eprintln!("desktop: the time zone is none of the database's"),
            }
        }
        !changed.is_empty()
    }

    /// The settings as the files have them, with what was on at the
    /// sign-in, `sign_in`, where the person's own file says nothing of it,
    /// and what the files leave out of the person's locale as `session`,
    /// which reads the environment, and the country of the time zone have
    /// it, and with the clock of that zone. With them comes what is wrong in
    /// the files.
    pub fn read(
        &mut self,
        sign_in: Option<SignIn>,
        session: &dyn Fn(&str) -> Option<String>,
    ) -> (Settings, Vec<String>) {
        // What is written from here on is a change again.
        self.watched.look();
        let (mut settings, mut wrong) = Settings::read(&self.system, self.personal.as_deref());
        self.fixed.clone_from(&settings.fixed);
        self.own_screens = OwnScreens::of(self.personal.as_deref());
        wrong.extend(self.watched.trouble().map(|why| format!("not watched for changes: {why}")));
        if let Some(sign_in) = sign_in {
            let own = self.personal.as_deref().and_then(|file| read(file).ok().flatten());
            sign_in.lay(&mut settings, own.as_deref());
        }
        let mut locale = settings.locale.following(session);
        let mut region = settings.region.clone();
        region.formats = region.formats.or(locale.formats);
        let zone = region::zone_of(&self.localtime);
        let country = zone.and_then(|zone| region::country_of(&self.zones, &zone));
        let formats = Formats::of(&region, &locale.languages[0], country.as_deref());
        locale.formats = Some(formats.tag());
        settings.locale = locale;
        settings.wall_clock = WallClock::of(&self.localtime);
        (settings, wrong)
    }

    /// Of `wrong`, what is wrong with the settings as they are laid, the
    /// lines that were not so when they were last laid, and are to be said.
    pub fn news(&mut self, wrong: Vec<String>) -> Vec<String> {
        let before = std::mem::replace(&mut self.wrong, wrong.iter().cloned().collect());
        wrong.into_iter().filter(|line| !before.contains(line)).collect()
    }

    /// Of `wrong`, what came to be wrong beside that while the settings
    /// stay as they are laid, the lines that are not said yet.
    pub fn news_beside(&mut self, wrong: Vec<String>) -> Vec<String> {
        wrong.into_iter().filter(|line| self.wrong.insert(line.clone())).collect()
    }

    /// Gives the application `app` an entry of its own in the person's
    /// file, as [`with_app`] does.
    ///
    /// # Errors
    ///
    /// Why the file was not written, for the person to read.
    pub fn keep_app(&mut self, app: &str, lets: bool) -> Result<(), String> {
        for list in ["title_bars.full", "title_bars.shared"] {
            self.is_the_persons(list)?;
        }
        self.keep(|before| with_app(before, app, lets))
    }

    /// Keeps `choice` in the person's file, as [`with_choice`] has it.
    ///
    /// # Errors
    ///
    /// As [`Files::keep_app`].
    pub fn keep_choice(&mut self, choice: &Choice) -> Result<(), String> {
        self.is_the_persons(&choice.name())?;
        self.keep(|before| with_choice(before, choice))
    }

    /// What the person's file held of the screens when it was last read,
    /// with what windowd wrote since.
    pub fn own_screens(&self) -> OwnScreens {
        self.own_screens.clone()
    }

    /// Has `screens` and `layouts` of the person's file be as `own` has
    /// them, and everything else of the file stay as it is.
    ///
    /// # Errors
    ///
    /// Why the file was not written, for the person to read.
    pub fn put_screens_back(&mut self, own: &OwnScreens) -> Result<(), String> {
        self.keep(|before| {
            let mut text = before.map(str::to_owned);
            for (name, value) in [("screens", &own.screens), ("layouts", &own.layouts)] {
                text = match (value, text) {
                    (Some(value), text) => Some(with(text.as_deref(), &[], name, value)?),
                    (None, Some(text)) => Some(without(&text, &[], name)?),
                    (None, None) => None,
                };
            }
            Ok(text.unwrap_or_else(|| "{}".to_owned()))
        })?;
        // What another program wrote of them meanwhile goes with the rest.
        self.own_screens.clone_from(own);
        Ok(())
    }

    /// The screens as the files have them, both together.
    pub fn screens(&self) -> ScreensSet {
        Settings::read(&self.system, self.personal.as_deref()).0.screens
    }

    /// The system's file.
    pub fn system(&self) -> &Path {
        &self.system
    }

    /// Whether the person's file may set `key`: one that the system's
    /// fixes would be passed over there.
    fn is_the_persons(&self, key: &str) -> Result<(), String> {
        if fixes(&self.fixed, key) {
            return Err(format!("{} fixes `{key}`", self.system.display()));
        }
        Ok(())
    }

    /// Has the person's file be what `edit` makes of its text. The desktop
    /// is as they chose already, so it lays nothing for it.
    fn keep(
        &mut self,
        edit: impl Fn(Option<&str>) -> Result<String, String>,
    ) -> Result<(), String> {
        let file = self.personal.as_deref().ok_or("HOME is not set")?;
        let made: Option<Change> = change(file, |before| edit(before).map(Some))?;
        if let Some(made) = made {
            self.watched.wrote(file, &made);
        }
        if let Some(own) = edit(Some(&self.own_screens.text())).ok().as_deref() {
            self.own_screens = OwnScreens::from_text("", own).unwrap_or_default();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    /// The files of a test's own computer, gone with the test: the
    /// system's folder, a home folder, and a time zone database of two
    /// zones.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Place {
            let path = std::env::temp_dir().join(format!("windowd-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            for folder in ["system", "home", "zones"] {
                fs::create_dir_all(path.join(folder)).unwrap();
            }
            let table = "US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n\
                         DE,DK,NO,SE,SJ\t+5230+01322\tEurope/Berlin\tmost of Germany\n";
            fs::write(path.join("zones/zone1970.tab"), table).unwrap();
            Place(path)
        }

        fn own(&self) -> PathBuf {
            self.0.join("home/.config/windowd.json")
        }

        /// Has the computer be in the time zone `zone`.
        fn go_to(&self, zone: &str) {
            let link = self.0.join("system/localtime");
            let _ = fs::remove_file(&link);
            symlink(format!("{}/{zone}", region::DATABASE), link).unwrap();
        }

        fn files(&self) -> Files {
            let system = self.0.join("system");
            let localtime = system.join("localtime");
            let zones = self.0.join("zones");
            Files::at(system.join("windowd.json"), Some(self.own()), localtime, zones)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Whether `files` say within a second from `now_ns` on that they hold
    /// something else.
    fn changes(files: &mut Files, now_ns: u64) -> bool {
        files.changed(true, now_ns) || files.changed(false, now_ns + 1_000_000_000)
    }

    /// The environment of a sign-in at a computer with no language set.
    fn plain(name: &str) -> Option<String> {
        (name == "LANG").then(|| "C.UTF-8".to_owned())
    }

    /// The formats programs are told.
    fn formats(files: &mut Files) -> String {
        files.read(None, &plain).0.locale.formats.unwrap()
    }

    #[test]
    fn a_file_another_program_wrote_is_laid_once_and_one_that_is_as_it_was_is_not() {
        let place = Place::new("watched");
        let mut files = place.files();
        files.read(None, &plain);
        assert!(!changes(&mut files, 0));
        fs::create_dir(place.0.join("home/.config")).unwrap();
        fs::write(place.own(), r#"{"pointer": {"speed": 0.5}}"#).unwrap();
        assert!(!files.changed(true, 1 << 40), "the writing may go on");
        assert!(files.due().is_some_and(|due| due > 1 << 40));
        assert!(files.changed(false, 1 << 41));
        assert_eq!(files.read(None, &plain).0.pointer_speed, 0.5);
        assert!(!changes(&mut files, 1 << 42));
        fs::write(place.own(), r#"{"pointer": {"speed": 0.5}}"#).unwrap();
        assert!(!changes(&mut files, 1 << 43));
        assert_eq!(files.due(), None);
    }

    #[test]
    fn what_the_desktop_keeps_itself_is_in_the_file_and_lays_nothing() {
        let place = Place::new("kept");
        let mut files = place.files();
        files.read(None, &plain);
        files.keep_choice(&Choice::of("colors", "on", true)).unwrap();
        files.keep_app("org.example.notes", false).unwrap();
        assert!(!changes(&mut files, 0));
        let settings = files.read(None, &plain).0;
        assert!(settings.colors.on && !settings.title_bars.lets("org.example.notes"));
        // What stands in the way of the next is said, and stays.
        fs::write(place.own(), "[]").unwrap();
        let refused = files.keep_choice(&Choice::of("colors", "on", false)).unwrap_err();
        assert_eq!(refused, format!("{}: not a JSON object", place.own().display()));
        let nobody = Files::new(None).keep_app("a.b", true);
        assert_eq!(nobody, Err("HOME is not set".to_owned()));
    }

    #[test]
    fn putting_the_screens_back_writes_the_two_sections_of_them_and_no_other() {
        let place = Place::new("back");
        let mut files = place.files();
        fs::create_dir(place.0.join("home/.config")).unwrap();
        let before = r#"{"pointer": {"speed": 0.5}, "screens": {"a": {"turn": 90}}}"#;
        fs::write(place.own(), before).unwrap();
        files.read(None, &plain);
        let own = files.own_screens();
        let after = r#"{"pointer": {"speed": 1}, "screens": {"a": {"turn": 180}},
            "layouts": [{"screens": {"a": [0, 0]}}]}"#;
        fs::write(place.own(), after).unwrap();
        files.put_screens_back(&own).unwrap();
        let written: Value =
            serde_json::from_str(&fs::read_to_string(place.own()).unwrap()).unwrap();
        let want = serde_json::json!({"pointer": {"speed": 1}, "screens": {"a": {"turn": 90}}});
        assert_eq!(written, want);
        assert_eq!(files.own_screens(), own);
    }

    #[test]
    fn what_another_program_wrote_of_the_screens_is_new_after_a_choice_is_kept_too() {
        let place = Place::new("meanwhile");
        let mut files = place.files();
        fs::create_dir(place.0.join("home/.config")).unwrap();
        fs::write(place.own(), r#"{"screens": {"a": {"turn": 90}}}"#).unwrap();
        files.read(None, &plain);
        // Another program turns the screen, and before the file is read
        // again the person makes the desktop larger and lets an app have
        // its title bar.
        fs::write(place.own(), r#"{"screens": {"a": {"turn": 180}}}"#).unwrap();
        let scale = Choice { entry: Some("a".into()), ..Choice::of("screens", "scale", 2) };
        files.keep_choice(&scale).unwrap();
        files.keep_app("org.example.notes", true).unwrap();
        let before = files.own_screens();
        assert_eq!(before.screens, Some(serde_json::json!({"a": {"turn": 90, "scale": 2}})));
        assert!(changes(&mut files, 0));
        files.read(None, &plain);
        let after = files.own_screens();
        assert_eq!(after.screens, Some(serde_json::json!({"a": {"turn": 180, "scale": 2}})));
    }

    #[test]
    fn what_a_key_or_a_menu_turns_on_is_not_kept_where_the_system_fixes_it() {
        let place = Place::new("fixed");
        let system = r#"{"fixed": ["colors.on", "screens", "title_bars.full"],
            "colors": {"on": false}}"#;
        fs::write(place.0.join("system/windowd.json"), system).unwrap();
        let mut files = place.files();
        assert!(!files.read(None, &plain).0.colors.on);
        let named = place.0.join("system/windowd.json");
        let refused = files.keep_choice(&Choice::of("colors", "on", true)).unwrap_err();
        assert_eq!(refused, format!("{} fixes `colors.on`", named.display()));
        let scale = Choice { entry: Some("DP-1".into()), ..Choice::of("screens", "scale", 2) };
        assert!(files.keep_choice(&scale).unwrap_err().contains("fixes `screens.DP-1.scale`"));
        assert!(files.keep_app("a.b", true).is_err());
        assert!(!place.own().exists());
        // A key beside a fixed one is the person's.
        files.keep_choice(&Choice::of("colors", "strength", 50)).unwrap();
        let settings = files.read(None, &plain).0;
        assert_eq!((settings.colors.on, settings.colors.strength), (false, 50));
    }

    #[test]
    fn the_formats_are_the_time_zones_countrys_and_change_with_its_link() {
        let place = Place::new("zone");
        let mut files = place.files();
        assert_eq!(formats(&mut files), "en-US-u-hc-h23-fw-mon-x-ymd", "without a zone");
        place.go_to("America/New_York");
        assert!(changes(&mut files, 0));
        assert_eq!(formats(&mut files), "en-US-u-hc-h12-fw-sun-x-mdy");
        place.go_to("Europe/Berlin");
        assert!(changes(&mut files, 1 << 40));
        assert_eq!(formats(&mut files), "en-DE-u-hc-h23-fw-mon-x-dmy");
        place.go_to("Europe/Berlin");
        assert!(!changes(&mut files, 1 << 41), "the zone is the one it was");
    }

    #[test]
    fn the_hours_go_by_the_clock_of_the_zone_and_by_another_when_its_link_changes() {
        let place = Place::new("clock");
        let mut files = place.files();
        assert_eq!(files.read(None, &plain).0.wall_clock, WallClock::default());
        // Two versions of one kind of time and no change (RFC 9636).
        let part = |kind: &[u8]| {
            let counts = [0, 0, 0, 0, 1, 4].map(u32::to_be_bytes).concat();
            [b"TZif2", &[0; 15][..], &counts, kind, &[0, 0], b"EST\0"].concat()
        };
        let hour = part(&3600i32.to_be_bytes());
        let rules = [&hour[..], &hour[..], b"\n<+01>-1\n"].concat();
        fs::write(place.0.join("zones/east"), rules).unwrap();
        symlink(place.0.join("zones/east"), place.0.join("system/localtime")).unwrap();
        assert!(changes(&mut files, 0));
        assert_ne!(files.read(None, &plain).0.wall_clock, WallClock::default());
    }

    #[test]
    fn the_formats_the_person_chose_go_before_the_sessions_and_the_countrys() {
        let place = Place::new("formats");
        place.go_to("Europe/Berlin");
        let mut files = place.files();
        let told = |files: &mut Files, session: &dyn Fn(&str) -> Option<String>| {
            files.read(None, session).0.locale.formats.unwrap()
        };
        let british = |name: &str| (name == "LC_TIME").then(|| "en_GB.UTF-8".to_owned());
        assert_eq!(told(&mut files, &british), "en-GB-u-hc-h23-fw-mon");
        fs::create_dir(place.0.join("home/.config")).unwrap();
        fs::write(place.own(), r#"{"locale": {"formats": "en-US"}}"#).unwrap();
        assert_eq!(told(&mut files, &british), "en-US-u-hc-h12-fw-sun");
        let both = r#"{"locale": {"formats": "en-US"},
            "region": {"formats": "sv-SE", "hours": "12", "date": "day-first"}}"#;
        fs::write(place.own(), both).unwrap();
        assert_eq!(told(&mut files, &british), "sv-SE-u-hc-h12-fw-mon-x-dmy");
    }

    #[test]
    fn a_mistake_is_said_once_until_it_is_another() {
        let mut files = Place::new("said").files();
        let lines = |lines: &[&str]| lines.iter().map(|&line| line.to_owned()).collect::<Vec<_>>();
        assert_eq!(files.news(lines(&["a", "b"])), ["a", "b"]);
        assert_eq!(files.news(lines(&["a", "c"])), ["c"]);
        assert_eq!(files.news_beside(lines(&["a", "d"])), ["d"]);
        assert_eq!(files.news_beside(lines(&["d"])), [""; 0]);
        assert_eq!(files.news(lines(&[])), [""; 0]);
        assert_eq!(files.news(lines(&["a"])), ["a"], "it was put right in between");
    }
}
