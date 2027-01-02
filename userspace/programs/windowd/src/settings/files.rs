// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings files of a window server that runs: read at its start and
//! whenever one of them holds something else, whoever wrote it (ADR 1207),
//! and changed where the person chose something in a window's menu or by a
//! key.
//!
//! A change is handed to the thread that writes ([`Writer`]), and what became
//! of it is taken with [`Files::written`]. Until then the files are not read
//! again, so that nothing the person chose goes back for a moment to what the
//! file still has.
//!
//! With them goes the link that names the computer's time zone. It is no
//! setting of the desktop's, but the formats of a person who chose none
//! are those of the zone's country (ADR 1212), and the hours of the tint
//! and of the theme are of its clock.
//!
//! The files of desktop.json(5), which are desktopd's, lie beside windowd's
//! own. windowd reads which windows Alt+Tab goes through from them and
//! nothing else, so that a change of anything else in them lays nothing here.
//! desktopd says what is wrong in them.

use std::collections::BTreeSet;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use settings_file::desktop::{Desktop, Switcher, Whose};
use settings_file::files::Files as AtlasFiles;
use settings_file::hours::WallClock;
use settings_file::region::{self, Formats};
use settings_file::windows::fixes;
use settings_file::{Watched, object_of, read};

use super::screens::{ScreensSet, names};
use super::writer::{Edit, Made, Writer};
use super::{Choice, SYSTEM, Settings, SignIn};

/// How long [`Files::finish`] waits at the most: longer than one change, whose
/// writer waits a second for the lock, and not so long that a person who ends
/// the desktop sees it stand still.
const FINISH_MOST: Duration = Duration::from_secs(5);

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
        let has = self.keys().into_iter().filter_map(|(name, value)| Some((name, value.clone()?)));
        let root: Map<String, Value> = has.map(|(name, value)| (name.to_owned(), value)).collect();
        Value::from(root).to_string()
    }

    /// These with nothing said of `screens`, as [`ScreensSet::without`] has
    /// it. What is no entry or no layout stays, for the person to put right.
    #[must_use]
    pub fn without(mut self, screens: &[(&str, &str)]) -> OwnScreens {
        if let Some(Value::Object(entries)) = &mut self.screens {
            entries.retain(|key, _| !names(screens, key));
        }
        if let Some(Value::Array(layouts)) = &mut self.layouts {
            layouts.retain(|layout| {
                let places = layout.get("screens").and_then(Value::as_object);
                places.is_none_or(|places| {
                    places.is_empty() || !places.keys().all(|key| names(screens, key))
                })
            });
        }
        let empty = |value: &Value| *value == json!({}) || *value == json!([]);
        self.screens = self.screens.filter(|value| !empty(value));
        self.layouts = self.layouts.filter(|value| !empty(value));
        self
    }

    /// Each key of the file that is of the screens, with what it holds.
    pub fn keys(&self) -> [(&'static str, &Option<Value>); 2] {
        [("screens", &self.screens), ("layouts", &self.layouts)]
    }
}

/// What became of an [`Edit`] of the person's file: that the file has it, or
/// why it has not, for the person to read.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// What the file was to hold.
    pub edit: Edit,
    /// Whether it does.
    pub made: Result<(), String>,
}

/// The name of the files of desktop.json(5), beside windowd's own.
const DESKTOP: &str = "desktop.json";
/// The name of the files of files.json(5), Atlas's, beside them.
const FILES: &str = "files.json";

/// The settings files, and what they were last found to hold.
#[derive(Debug)]
pub struct Files {
    system: PathBuf,
    /// The person's own, if their home folder is known, and what writes it.
    personal: Option<Writer>,
    localtime: PathBuf,
    /// The time zone database.
    zones: PathBuf,
    /// The system's file of desktop.json(5) and the person's, and which
    /// windows Alt+Tab goes through as they were last read.
    desktop: (PathBuf, Option<PathBuf>),
    switcher: Switcher,
    /// The system's file of files.json(5) and the person's, and whether sizes
    /// count in steps of 1,024 as they were last read.
    atlas: (PathBuf, Option<PathBuf>),
    in_1024s: bool,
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
    /// What became of the edits so far, until it is taken.
    written: Vec<Written>,
    /// Whether the files are to be read again whatever they hold.
    again: bool,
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
        let beside = |name: &str| {
            let beside = |file: &Path| file.with_file_name(name);
            (beside(&system), personal.as_deref().map(beside))
        };
        let (desktop, atlas) = (beside(DESKTOP), beside(FILES));
        let files = [&*system, &*desktop.0, &*atlas.0].into_iter();
        let own = [personal.as_deref(), desktop.1.as_deref(), atlas.1.as_deref()];
        let files = files.chain(own.into_iter().flatten());
        let watched = Watched::new(files, [&*localtime]);
        let (wrong, fixed) = (BTreeSet::new(), BTreeSet::new());
        Files {
            system,
            personal: personal.map(Writer::new),
            localtime,
            zones,
            desktop,
            switcher: Switcher::default(),
            atlas,
            in_1024s: false,
            watched,
            wrong,
            fixed,
            own_screens: OwnScreens::default(),
            written: Vec::new(),
            again: false,
        }
    }

    /// The person's own file, if their home folder is known.
    fn own(&self) -> Option<&Path> {
        self.personal.as_ref().map(Writer::file)
    }

    /// The descriptor to wait on until it can be read, for a change of the
    /// files. None while windowd changes one itself.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.watched.waited_on().filter(|_| !self.is_writing())
    }

    /// The descriptor to wait on until it can be read, for a change of
    /// windowd's own that was made.
    pub fn writer_waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.personal.as_ref()?.waited_on()
    }

    /// When the files are to be looked at, on the monotonic clock, if one
    /// was written.
    pub fn due(&self) -> Option<u64> {
        if self.is_writing() {
            return None;
        }
        if self.again { Some(0) } else { self.watched.due() }
    }

    /// The files are to be read again, whether or not they hold something
    /// else: the next [`Files::changed`] says so.
    pub fn read_again(&mut self) {
        self.again = true;
    }

    /// Whether the files hold something else at `now_ns`, and the settings
    /// are to be laid again. `heard` says that [`Files::waited_on`] can be
    /// read. While windowd changes a file itself they are not: what the person
    /// chose is not in it yet.
    pub fn changed(&mut self, heard: bool, now_ns: u64) -> bool {
        if self.is_writing() {
            return false;
        }
        let again = std::mem::take(&mut self.again);
        if !again && !heard && !self.watched.is_due(now_ns) {
            return false;
        }
        let changed = self.watched.changed(now_ns);
        if changed.contains(&self.localtime) {
            match region::zone_of(&self.localtime) {
                Some(zone) => eprintln!("desktop: the time zone is {zone}"),
                None => eprintln!("desktop: the time zone is none of the database's"),
            }
        }
        let is_of = |(system, own): &(PathBuf, Option<PathBuf>), file: &PathBuf| {
            file == system || Some(file) == own.as_ref()
        };
        let others = |file: &PathBuf| is_of(&self.desktop, file) || is_of(&self.atlas, file);
        again
            || !changed.iter().all(others)
            || (!changed.is_empty()
                && (self.read_switcher(), self.read_units()) != (self.switcher, self.in_1024s))
    }

    /// Whether sizes count in steps of 1,024, as files.json(5) has it.
    fn read_units(&self) -> bool {
        AtlasFiles::read(&self.atlas.0, self.atlas.1.as_deref()).0.in_1024s
    }

    /// Which windows Alt+Tab goes through, as desktop.json(5) has it.
    fn read_switcher(&self) -> Switcher {
        Desktop::read(&self.desktop.0, self.desktop.1.as_deref()).0.switcher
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
        let (mut settings, mut wrong) = Settings::read(&self.system, self.own());
        self.fixed.clone_from(&settings.fixed);
        self.own_screens = OwnScreens::of(self.own());
        wrong.extend(self.watched.trouble().map(|why| format!("not watched for changes: {why}")));
        if let Some(sign_in) = sign_in {
            let own = self.own().and_then(|file| read(file).ok().flatten());
            sign_in.lay(&mut settings, own.as_deref());
        }
        let mut locale = settings.locale.following(session);
        let mut region = settings.region.clone();
        region.formats = region.formats.or(locale.formats);
        let zone = region::zone_of(&self.localtime);
        let country = zone.and_then(|zone| region::country_of(&self.zones, &zone));
        self.in_1024s = self.read_units();
        let formats = Formats {
            in_1024s: self.in_1024s,
            ..Formats::of(&region, &locale.languages[0], country.as_deref())
        };
        locale.formats = Some(formats.tag());
        settings.locale = locale;
        settings.wall_clock = WallClock::of(&self.localtime);
        self.switcher = self.read_switcher();
        settings.switcher = self.switcher;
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

    /// Has the person's file give the application `app` an entry of its own,
    /// as [`with_app`](super::with_app) does.
    pub fn keep_app(&mut self, app: String, lets: bool) {
        let lists = ["title_bars.full", "title_bars.shared"];
        let theirs = lists.into_iter().try_for_each(|list| self.is_the_persons(list));
        self.write(Edit::App { app, lets }, theirs);
    }

    /// Has the person's file hold `choice`, as
    /// [`with_choice`](super::with_choice) has it.
    pub fn keep_choice(&mut self, mut choice: Choice) {
        let theirs = self.is_the_persons(&choice.name());
        // The scale is theirs all the same.
        choice.layout = choice.layout.filter(|_| self.is_the_persons("layouts").is_ok());
        self.write(Edit::Choice(choice), theirs);
    }

    /// What the person's file held of the screens when it was last read,
    /// with what windowd wrote since.
    pub fn own_screens(&self) -> OwnScreens {
        self.own_screens.clone()
    }

    /// Has `screens` and `layouts` of the person's file be as `own` has
    /// them, and everything else of the file stay as it is.
    pub fn put_screens_back(&mut self, own: OwnScreens) {
        self.write(Edit::Screens(own), Ok(()));
    }

    /// Hands `edit` to the thread that writes the person's file, unless
    /// `theirs` says why the file is not to have it.
    fn write(&mut self, edit: Edit, theirs: Result<(), String>) {
        let handed = theirs.and_then(|()| match &mut self.personal {
            Some(writer) => writer.write(edit.clone()),
            None => Err("HOME is not set".to_owned()),
        });
        if let Err(why) = handed {
            self.written.push(Written { edit, made: Err(why) });
        }
    }

    /// Whether a change of windowd's own is under way.
    pub fn is_writing(&self) -> bool {
        self.personal.as_ref().is_some_and(Writer::is_under_way)
    }

    /// What became of the changes, each once: of all of them together when
    /// none is under way any more, so that the file has what it is to have as
    /// they are answered.
    pub fn written(&mut self) -> Vec<Written> {
        self.take(None);
        if self.is_writing() { Vec::new() } else { std::mem::take(&mut self.written) }
    }

    /// Waits for the changes that are under way, five seconds at the most,
    /// and says what became of those that are made.
    pub fn finish(&mut self) -> Vec<Written> {
        self.take(Some(Instant::now() + FINISH_MOST));
        std::mem::take(&mut self.written)
    }

    /// Takes what the thread has made, or makes until `until`.
    fn take(&mut self, until: Option<Instant>) {
        let taken = self.personal.as_mut().map(|writer| writer.take(until));
        for (edit, made) in taken.unwrap_or_default() {
            self.is_made(edit, made);
        }
    }

    /// `edit` was made, or was not. The desktop is as the person chose
    /// already, so what windowd wrote itself is no change to be laid.
    fn is_made(&mut self, edit: Edit, made: Made) {
        let made = made.map(|change| {
            if let (Some(change), Some(writer)) = (change, &self.personal) {
                self.watched.wrote(writer.file(), &change);
            }
            if let Ok(own) = edit.of(Some(&self.own_screens.text())) {
                self.own_screens = OwnScreens::from_text("", &own).unwrap_or_default();
            }
        });
        self.written.push(Written { edit, made });
    }

    /// The screens as the files have them, both together.
    pub fn screens(&self) -> ScreensSet {
        Settings::read(&self.system, self.own()).0.screens
    }

    /// The screens as the files would have them if the person's held `own`.
    pub fn screens_with(&self, own: &OwnScreens) -> ScreensSet {
        let mut settings = Settings::read(&self.system, None).0;
        // What is wrong in it was said when the person's file had it.
        let _ = settings.lay("", &own.text(), Whose::Person);
        settings.screens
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
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use settings_file::desktop::Reach;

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

    /// The one change that `files` were just asked for, once it is made.
    fn made(files: &mut Files) -> Result<(), String> {
        let mut written = files.finish();
        assert_eq!(written.len(), 1);
        written.remove(0).made
    }

    /// Has the file hold `choice`, and waits for it.
    fn chooses(files: &mut Files, choice: Choice) -> Result<(), String> {
        files.keep_choice(choice);
        made(files)
    }

    /// Has the file hold what the person chose for `app`, and waits for it.
    fn chooses_app(files: &mut Files, app: &str, lets: bool) -> Result<(), String> {
        files.keep_app(app.to_owned(), lets);
        made(files)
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
    fn of_the_files_of_the_desktop_only_what_alt_tab_goes_through_is_laid() {
        let place = Place::new("switcher");
        let beside = |file: &str| Path::new(file).with_file_name(DESKTOP);
        assert_eq!(beside(SYSTEM), Path::new(settings_file::desktop::SYSTEM));
        assert_eq!(beside(crate::settings::PERSONAL), Path::new(settings_file::desktop::PERSONAL));
        let mut files = place.files();
        assert_eq!(files.read(None, &plain).0.switcher, Switcher::default());
        let own = place.own().with_file_name(DESKTOP);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, r#"{"switcher": {"screens": "this", "minimized": false}}"#).unwrap();
        assert!(changes(&mut files, 1 << 41));
        let switcher = files.read(None, &plain).0.switcher;
        assert_eq!((switcher.screens, switcher.minimized), (Reach::This, false));
        // An icon that was put elsewhere is nothing to windowd.
        let text = r#"{"switcher": {"screens": "this", "minimized": false},
            "icons": {"size": 64}}"#;
        fs::write(&own, text).unwrap();
        assert!(!changes(&mut files, 1 << 42));
        fs::write(&own, "{}").unwrap();
        assert!(changes(&mut files, 1 << 43));
        assert_eq!(files.read(None, &plain).0.switcher, Switcher::default());
    }

    #[test]
    fn what_the_desktop_keeps_itself_is_in_the_file_and_lays_nothing() {
        let place = Place::new("kept");
        let mut files = place.files();
        files.read(None, &plain);
        chooses(&mut files, Choice::of("colors", "on", true)).unwrap();
        chooses_app(&mut files, "org.example.notes", false).unwrap();
        assert!(!changes(&mut files, 0));
        let settings = files.read(None, &plain).0;
        assert!(settings.colors.on && !settings.title_bars.lets("org.example.notes"));
        // What stands in the way of the next is said, and stays.
        fs::write(place.own(), "[]").unwrap();
        let refused = chooses(&mut files, Choice::of("colors", "on", false)).unwrap_err();
        assert_eq!(refused, format!("{}: not a JSON object", place.own().display()));
        let nobody = chooses_app(&mut Files::new(None), "a.b", true);
        assert_eq!(nobody, Err("HOME is not set".to_owned()));
    }

    #[test]
    fn while_a_change_waits_for_another_writer_the_desktop_goes_on_and_nothing_is_laid() {
        let place = Place::new("waits");
        let folder = place.0.join("home/.config");
        fs::create_dir(&folder).unwrap();
        let mut files = place.files();
        files.read(None, &plain);
        let lock = fs::File::create(folder.join(settings_file::locked_by("windowd.json"))).unwrap();
        lock.lock().unwrap();
        files.keep_choice(Choice::of("colors", "on", true));
        // It is back, with the change under way and nothing said of it yet.
        assert!(files.is_writing() && !place.own().exists());
        assert_eq!(files.written(), []);
        // What another program writes, and a signal, wait as well: the file
        // has not what the person chose.
        fs::write(place.own(), r#"{"pointer": {"speed": 0.5}}"#).unwrap();
        files.read_again();
        assert!(!changes(&mut files, 1 << 40));
        assert!(files.due().is_none() && files.waited_on().is_none());
        drop(lock);
        made(&mut files).unwrap();
        assert_eq!(files.due(), Some(0));
        assert!(files.changed(false, 1 << 41));
        let settings = files.read(None, &plain).0;
        assert_eq!((settings.colors.on, settings.pointer_speed), (true, 0.5));
        assert!(!changes(&mut files, 1 << 42), "once");
    }

    #[test]
    fn a_scale_is_kept_with_the_layout_that_goes_with_it_unless_the_system_fixes_that() {
        let layout = || Some([("a".to_owned(), (800, 0)), ("b".to_owned(), (0, 0))].into());
        let scale = || {
            let scale = Choice::of("screens", "scale", 2);
            Choice { entry: Some("b".into()), layout: layout(), ..scale }
        };
        let place = Place::new("layout");
        fs::create_dir(place.0.join("home/.config")).unwrap();
        // The layout for two other screens stays, with the person's spacing
        // of the rest of the file.
        let before = r#"{"look":  {}, "layouts": [{"screens": {"a": [0, 0], "c": [0, 9]}},
            {"screens": {"b": [0, 0], "a": [1600, 0]}}]}"#;
        fs::write(place.own(), before).unwrap();
        let mut files = place.files();
        files.read(None, &plain);
        chooses(&mut files, scale()).unwrap();
        let text = fs::read_to_string(place.own()).unwrap();
        assert!(text.starts_with(r#"{"look":  {}, "#), "{text}");
        let has: Value = serde_json::from_str(&text).unwrap();
        let of_them = serde_json::json!({"screens": {"a": [800, 0], "b": [0, 0]}});
        let other = serde_json::json!({"screens": {"a": [0, 0], "c": [0, 9]}});
        assert_eq!(has["layouts"], serde_json::json!([other, of_them]));
        assert_eq!(has["screens"], serde_json::json!({"b": {"scale": 2}}));
        // It is windowd's own change, and laid already.
        assert!(!changes(&mut files, 1 << 40));

        let system = r#"{"fixed": ["layouts"]}"#;
        fs::write(place.0.join("system/windowd.json"), system).unwrap();
        fs::write(place.own(), "{}").unwrap();
        files.read(None, &plain);
        chooses(&mut files, scale()).unwrap();
        let has: Value = serde_json::from_str(&fs::read_to_string(place.own()).unwrap()).unwrap();
        assert_eq!(has, serde_json::json!({"screens": {"b": {"scale": 2}}}));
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
        files.put_screens_back(own.clone());
        made(&mut files).unwrap();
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
        chooses(&mut files, scale).unwrap();
        chooses_app(&mut files, "org.example.notes", true).unwrap();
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
        let refused = chooses(&mut files, Choice::of("colors", "on", true)).unwrap_err();
        assert_eq!(refused, format!("{} fixes `colors.on`", named.display()));
        let scale = Choice { entry: Some("DP-1".into()), ..Choice::of("screens", "scale", 2) };
        let refused = chooses(&mut files, scale).unwrap_err();
        assert!(refused.contains("fixes `screens.DP-1.scale`"), "{refused}");
        assert!(chooses_app(&mut files, "a.b", true).is_err());
        assert!(!place.own().exists());
        // A key beside a fixed one is the person's.
        chooses(&mut files, Choice::of("colors", "strength", 50)).unwrap();
        let settings = files.read(None, &plain).0;
        assert_eq!((settings.colors.on, settings.colors.strength), (false, 50));
    }

    #[test]
    fn the_formats_say_in_what_steps_atlas_counts_sizes() {
        let place = Place::new("sizes");
        let mut files = place.files();
        assert!(!formats(&mut files).ends_with("-kib"));
        let atlas = place.own().with_file_name(FILES);
        fs::create_dir_all(atlas.parent().unwrap()).unwrap();
        fs::write(&atlas, r#"{"hidden": true}"#).unwrap();
        assert!(!changes(&mut files, 0), "windowd has no use for the rest");
        fs::write(&atlas, r#"{"units": 1024}"#).unwrap();
        assert!(changes(&mut files, 1 << 40));
        assert_eq!(formats(&mut files), "en-US-u-hc-h23-fw-mon-x-ymd-kib");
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
