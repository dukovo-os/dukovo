// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use super::*;
use crate::bundled::app_data::root;

const WATER: &str = "org.example.water";

/// The folder of a person's apps on a test's disk, which goes with it, with
/// the data folder `water` of one app.
struct Apps(PathBuf);

impl Drop for Apps {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn owner() -> (u32, u32) {
    (root(), sysapi::process::egid())
}

impl Apps {
    fn new(name: &str) -> Apps {
        let top = std::env::temp_dir().join(format!("adds-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        fs::create_dir_all(top.join("water")).unwrap();
        Apps(top)
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn place(&self) -> Place {
        let path = self.0.display().to_string();
        Place { dir: Dir::open(&path).unwrap(), path, owner: root() }
    }

    fn water(&self) -> Kept {
        Kept::open(&self.place(), "water", owner(), false).unwrap().unwrap()
    }

    /// What the file of the app's model says.
    fn text(&self) -> String {
        fs::read_to_string(self.path("water/prefs.toml")).unwrap()
    }

    /// Writes `line` as the setting `key`, as Settings asks for it.
    fn set(&self, key: &str, line: &str) -> Result<(), String> {
        let pages = page();
        let (page, row) = row_of(&pages, "prefs", key)?;
        self.water().write(page, row, &row.value_of_line(line)?)
    }
}

/// A page of the second form of the model `prefs`.
fn page() -> Vec<SettingsPage> {
    serde_json::from_value(serde_json::json!([{
        "id": "general", "title": "General", "model": "prefs", "version": 2, "rows": [
            {"kind": "heading", "id": "look", "title": "Look"},
            {"kind": "number", "id": "goal", "label": "Goal", "min": 1, "max": 20, "step": 1,
             "default": 8},
            {"kind": "switch", "id": "bar", "label": "Bar", "default": true},
            {"kind": "button", "id": "sign-in", "label": "Sign in", "command": "prefs.sign-in"},
        ],
    }]))
    .unwrap()
}

#[test]
fn only_settings_reads_and_writes_what_an_app_stores() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let shared = Shared::empty();
    let why = set(&shared, &ours, root(), (WATER, "prefs", "goal", "3")).unwrap_err();
    assert!(why.starts_with("only Settings"), "{why}");
    drop(theirs);

    let process = |domain: &str, session| proc::Process {
        number: 640,
        session,
        domain_path: domain.into(),
        ..proc::Process::default()
    };
    assert!(is_apart(&process("people/=system-ana", 640)));
    for (domain, session, why) in [
        ("people/ana", 640, "beside the person's programs"),
        ("people/ana/=system-ana", 640, "in a domain that one of them made"),
        ("people/=system-ana/x", 640, "in one below"),
        ("people/=system-ana", 500, "in the POSIX session of others"),
    ] {
        assert!(!is_apart(&process(domain, session)), "{why}");
    }
}

#[test]
fn only_settings_has_an_app_run_a_command_and_only_one_that_a_button_names_now() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let shared = Shared::empty();
    let press = |page: &str, row: &str, command: &str| {
        let [id, page, row, command] = [WATER, page, row, command].map(str::to_owned);
        Pressed { id, page, row, command, serial: 31 }
    };
    let sign_in = press("general", "sign-in", "prefs.sign-in");
    let why = super::press(&shared, &ours, root(), &sign_in).unwrap_err();
    assert!(why.starts_with("only Settings"), "{why}");
    drop(theirs);

    let has = |pressed: &Pressed| has_button(&page(), pressed);
    assert_eq!(has(&sign_in), Ok(()));
    for (pressed, why) in [
        (press("general", "sign-in", "prefs.sign-out"), "an update gave it another command"),
        (press("general", "sign-out", "prefs.sign-in"), "an update took it away"),
        (press("other", "sign-in", "prefs.sign-in"), "another page"),
        (press("general", "bar", "prefs.sign-in"), "a setting is no button"),
        (press("general", "bar", "prefs.bar"), "nor its command"),
        (press("general", "look", ""), "a heading"),
    ] {
        assert!(has(&pressed).is_err(), "{why}");
    }
}

#[test]
fn a_change_is_for_a_setting_that_a_page_shows_and_a_value_that_it_takes() {
    let apps = Apps::new("rows");
    for (key, line) in [
        ("goal", "0"),
        ("goal", "21"),
        ("goal", "\"3\""),
        ("bar", "1"),
        ("look", "true"),
        ("sign-in", "true"),
        ("stored-version", "9"),
        ("dukui-marks", "true"),
        ("other", "3"),
    ] {
        assert!(apps.set(key, line).is_err(), "{key} took {line}");
    }
    assert!(row_of(&page(), "other", "goal").is_err());
    assert!(!apps.path("water/prefs.toml").exists() && !apps.path("water/.dukui").exists());
}

#[test]
fn a_value_goes_into_the_file_beside_what_the_app_keeps_there() {
    let apps = Apps::new("beside");
    // An app that never ran has no file: this is its first.
    apps.set("goal", "3").unwrap();
    assert_eq!(apps.text(), "goal = 3\nstored-version = 2\n");
    let mode = fs::metadata(apps.path("water/prefs.toml")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let kept = "stored-version = 2\ngoal = 5\nother = \"stays\"\n\n[[dukui-marks]]\nfirst = \"a\"\n\
                command = \"prefs.goal\"\nkey = \"goal\"\n\n[[dukui-marks]]\nfirst = \"b\"\n\
                command = \"prefs.bar\"\nkey = \"bar\"\n";
    fs::write(apps.path("water/prefs.toml"), kept).unwrap();
    apps.set("goal", "7").unwrap();
    let table: Table = apps.text().parse().unwrap();
    assert_eq!(table["goal"].as_integer(), Some(7));
    assert_eq!(table["other"].as_str(), Some("stays"));
    // What the person set is no AI client's any more; the rest is.
    let marks = table["dukui-marks"].as_array().unwrap();
    assert_eq!(marks.iter().map(|m| m["key"].as_str().unwrap()).collect::<Vec<_>>(), ["bar"]);
    assert_eq!(fs::read_dir(apps.path("water")).unwrap().count(), 2, "nothing is left behind");
}

#[test]
fn the_new_file_carries_its_digest_so_that_the_app_knows_it_for_its_own() {
    let apps = Apps::new("digest");
    apps.set("bar", "false").unwrap();
    let digest = apps.water().folder.xattr_at("prefs.toml", DIGEST);
    match digest {
        Ok(digest) => assert_eq!(digest, sha256(apps.text().as_bytes()).as_bytes()),
        Err(e) => assert_eq!(e.kind(), io::ErrorKind::Unsupported),
    }
}

#[test]
fn the_file_names_the_keys_that_settings_set_until_another_program_wrote_it() {
    let apps = Apps::new("set");
    let set = || match apps.water().folder.xattr_at("prefs.toml", SET) {
        Ok(set) => Some(String::from_utf8(set).unwrap()),
        Err(e) if e.kind() == io::ErrorKind::Unsupported => None,
        Err(e) => panic!("{e}"),
    };
    let is = |keys: &str| assert!(set().is_none_or(|set| set == keys), "{keys}: {:?}", set());
    apps.set("bar", "false").unwrap();
    is("bar");
    apps.set("goal", "3").unwrap();
    apps.set("goal", "4").unwrap();
    is("bar goal");
    // Written in place, as an editor may: the attribute is still there, and
    // what else changed is not the person's in Settings.
    fs::write(apps.path("water/prefs.toml"), "stored-version = 2\nbar = true\n").unwrap();
    apps.set("goal", "5").unwrap();
    is("goal");
}

#[test]
fn nothing_the_app_put_in_the_way_leads_out_of_its_folder() {
    let apps = Apps::new("ways");
    let secret = apps.path("secret.toml");
    let before = "stored-version = 2\ngoal = 9\n";
    let whole = || assert_eq!(fs::read_to_string(&secret).unwrap(), before);
    fs::write(&secret, before).unwrap();

    // A link in place of the file is neither read nor written through.
    let file = apps.path("water/prefs.toml");
    symlink("../secret.toml", &file).unwrap();
    assert!(apps.set("goal", "3").is_err());
    assert_eq!(apps.water().values(WATER, &page()), Values::new());
    fs::remove_file(&file).unwrap();
    // One in place of the file on its way is taken away, and not what it
    // leads to.
    symlink("../secret.toml", apps.path("water").join(COMING)).unwrap();
    apps.set("goal", "3").unwrap();
    assert_eq!(fs::symlink_metadata(&file).unwrap().nlink(), 1);
    whole();

    // One in place of the folder of the lock, and of the lock itself.
    fs::remove_dir_all(apps.path("water/.dukui")).unwrap();
    fs::create_dir(apps.path("elsewhere")).unwrap();
    symlink("../elsewhere", apps.path("water/.dukui")).unwrap();
    assert!(apps.set("goal", "4").is_err());
    assert_eq!(fs::read_dir(apps.path("elsewhere")).unwrap().count(), 0);
    fs::remove_file(apps.path("water/.dukui")).unwrap();
    fs::create_dir(apps.path("water/.dukui")).unwrap();
    symlink("../../secret.toml", apps.path("water/.dukui").join(LOCK)).unwrap();
    assert!(apps.set("goal", "4").is_err());
    whole();

    // A pipe is not waited for, and a folder is no file.
    fs::remove_dir_all(apps.path("water/.dukui")).unwrap();
    fs::create_dir(apps.path("water/.dukui")).unwrap();
    sysapi::fs::make_fifo(&apps.path("water/.dukui").join(LOCK), 0o600).unwrap();
    assert!(apps.set("goal", "4").is_err());
    fs::remove_dir_all(apps.path("water/.dukui")).unwrap();
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(apps.set("goal", "4").is_err());

    // And a link in place of the app's whole folder is no folder.
    fs::remove_dir_all(apps.path("water")).unwrap();
    symlink("elsewhere", apps.path("water")).unwrap();
    assert!(Kept::open(&apps.place(), "water", owner(), true).is_err());
    whole();
}

#[test]
fn a_file_of_another_form_is_the_apps_to_bring_forward() {
    let apps = Apps::new("form");
    let file = apps.path("water/prefs.toml");
    for text in ["goal = 5\n", "stored-version = 1\n", "stored-version = 3\n", "goal = \n", "\0"] {
        fs::write(&file, text).unwrap();
        assert!(apps.set("goal", "3").is_err(), "{text:?}");
        assert_eq!(apps.text(), text, "it stays as it is");
    }
    // One too large to be settings is not read.
    let large = File::create(&file).unwrap();
    large.set_len(FILE_MAX + 1).unwrap();
    assert!(apps.set("goal", "3").is_err());
}

#[test]
fn a_stored_value_that_the_version_takes_no_more_is_the_default() {
    let apps = Apps::new("old");
    fs::write(apps.path("water/prefs.toml"), "stored-version = 2\ngoal = 99\nbar = false\n")
        .unwrap();
    let values = apps.water().values(WATER, &page());
    assert_eq!(values["prefs"].len(), 1);
    assert_eq!(values["prefs"]["bar"], SettingValue::Switch(false));
}

#[test]
fn while_the_app_writes_its_file_nothing_is_written_over_it() {
    let apps = Apps::new("both");
    apps.set("goal", "3").unwrap();
    let held = apps.water().lock().unwrap();
    let begun = Instant::now();
    let why = apps.set("goal", "4").unwrap_err();
    assert!(why.contains("the app is writing it"), "{why}");
    assert!(begun.elapsed() >= LOCK_WAIT);
    assert_eq!(apps.text(), "goal = 3\nstored-version = 2\n");
    drop(held);

    // Two that change two settings at one time lose neither.
    thread::scope(|scope| {
        let other = |key: &'static str, line: fn(u32) -> String| {
            let apps = &apps;
            scope.spawn(move || {
                for n in 1..=20 {
                    apps.set(key, &line(n)).unwrap();
                }
            })
        };
        other("goal", |n| n.to_string());
        other("bar", |n| (n % 2 == 1).to_string());
    });
    let table: Table = apps.text().parse().unwrap();
    assert_eq!((table["goal"].as_integer(), table["bar"].as_bool()), (Some(20), Some(false)));
}

#[test]
fn an_app_that_never_ran_gets_its_folder_for_its_first_value() {
    let apps = Apps::new("first");
    let path = |name: &str| -> Option<fs::Metadata> { fs::metadata(apps.path(name)).ok() };
    assert!(Kept::open(&apps.place(), "mail", owner(), false).unwrap().is_none());
    assert!(path("mail").is_none(), "to look makes nothing");
    let kept = Kept::open(&apps.place(), "mail", owner(), true).unwrap().unwrap();
    assert_eq!(path("mail").unwrap().permissions().mode() & 0o777, 0o700);
    let pages = page();
    let (page, row) = row_of(&pages, "prefs", "goal").unwrap();
    kept.write(page, row, &SettingValue::Number(2)).unwrap();
    assert!(Path::new(&apps.path("mail/prefs.toml")).exists());
}
