// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Installed apps, with a bundled that the test plays: it answers
//! each request by its words, and keeps what is written.

use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;

use accounts::request::Request;
use launchers::adds::{Values, document};
use launchers::clear::Clear;
use launchers::permitted::{App, Give, Permission, Permitted, Stands, Take, When};
use manifest::bundle::settings::value::SettingValue;

use super::*;

pub(super) const WATER: &str = "org.example.water";
pub(super) const NOTES: &str = "org.example.notes";

/// An app with a page of every kind of row, and one that is called as a page
/// of the system.
fn water() -> Value {
    json!({
        "id": WATER, "name": "Water", "version": "1.2",
        "entries": {"start": {}, "notices": [
            {"id": "drink", "name": "Time to drink"}, {"id": "goal", "name": "Goal reached"}],
         "shortcuts": [
            {"command": "glass.drink", "name": "Drink a glass", "keys": "Ctrl+Alt+D"},
            {"command": "glass.undo", "name": "Take it back", "keys": "Super+E"}],
         "settings": [
            {"id": "general", "title": "General", "model": "prefs",
             "search": ["hydration"], "rows": [
                {"kind": "heading", "id": "day", "title": "Each day"},
                {"kind": "number", "id": "goal", "label": "Goal", "detail": "In glasses.",
                 "min": 1, "max": 20, "step": 1, "default": 8},
                {"kind": "switch", "id": "remind", "label": "Remind me", "default": false,
                 "detail": "When you did not drink for two hours."},
                {"kind": "heading", "id": "looks", "title": "Looks"},
                {"kind": "choice", "id": "unit", "label": "Unit", "default": "glasses",
                 "choices": [{"id": "glasses", "label": "Glasses"},
                             {"id": "liters", "label": "Liters"}]},
                {"kind": "number", "id": "size", "label": "Size of a glass", "min": 10,
                 "max": 100, "step": 5, "default": 25, "decimals": 2},
                {"kind": "text", "id": "name", "label": "Your name", "max": 20,
                 "default": ""},
                {"kind": "button", "id": "log", "label": "Open the log",
                 "command": "log.open"},
            ]},
            {"id": "ours", "title": "Colors  and Theme", "model": "other", "rows": [
                {"kind": "switch", "id": "all", "label": "Tell all", "default": true},
            ]},
        ]},
        "translations": {"en-US": {"entries": {"shortcuts.glass.undo": "Undo a glass"}}},
    })
}

/// What the bundled of a test holds.
#[derive(Default)]
pub(super) struct Holds {
    pub(super) values: Values,
    /// The settings that were written, as they were asked for.
    pub(super) written: Vec<String>,
    /// The buttons that were pressed.
    pub(super) pressed: Vec<String>,
    /// Why nothing is written, if nothing is.
    pub(super) refuses: Option<&'static str>,
    /// Why the settings cannot be changed.
    pub(super) fixed: Option<&'static str>,
    /// The number of Water's maker among those that its ID had.
    pub(super) maker: u32,
    /// Whether it tells of each change, and whom.
    pub(super) tells: bool,
    pub(super) told: Vec<UnixStream>,
    /// What the apps may do, and whether what idle ones have stays.
    pub(super) apps: Vec<App>,
    pub(super) keeps_idle: bool,
    /// What was asked of that, without the words that say who asks.
    pub(super) asked: Vec<String>,
    /// Whether it answers nothing about it, and whom it tells.
    pub(super) is_silent: bool,
    pub(super) follow: Vec<UnixStream>,
    /// The file with what bundle(1) says of how an app came here.
    pub(super) facts: PathBuf,
}

impl Holds {
    /// What it says of Water, with `end` after it.
    fn says(&self, values: &Values, fixed: Option<&str>, end: &str) -> String {
        let water = water().to_string();
        let text = document(water.as_bytes(), (WATER, self.maker), values, fixed).unwrap();
        format!("document {}\n{text}{end}", text.len())
    }

    /// What it says of what the apps may do.
    fn permitted(&self) -> String {
        let apps = Permitted { apps: self.apps.clone(), takes_back_idle: !self.keeps_idle };
        let (document, _) = apps.document();
        format!("document {}\n{document}", document.len())
    }

    /// Tells whoever follows what the apps may do now.
    pub(super) fn tells_all(&mut self) {
        let says = self.permitted();
        self.follow.retain_mut(|stream| stream.write_all(says.as_bytes()).is_ok());
    }

    /// The permission `name` of the app `id`.
    fn its(&mut self, id: &str, name: &str) -> Option<&mut Permission> {
        let app = self.apps.iter_mut().find(|app| app.id == id)?;
        app.permissions.iter_mut().find(|its| its.name == name)
    }

    /// Takes `take` from the apps that have it.
    fn takes(&mut self, take: &Take) {
        let of = |id: &str| take.id.as_ref().is_none_or(|its| its == id);
        for app in self.apps.iter_mut().filter(|app| of(&app.id)) {
            let its = app.permissions.iter_mut().filter(|its| its.name == take.permission);
            for its in its.filter(|its| its.stands.gives()) {
                its.stands = Stands::Refused;
                its.keeps = its.closes && take.when == When::AsItCloses;
                its.closes = false;
            }
        }
    }

    /// Tells whoever follows Water what it is.
    fn tells(&mut self) {
        let says = self.says(&self.values, self.fixed, "");
        self.told.retain_mut(|stream| stream.write_all(says.as_bytes()).is_ok());
    }
}

/// Has bundle(1) say, by the file `facts`, that an app keeps `files` files of
/// `bytes` bytes.
fn keeps(facts: &Path, bytes: u64, files: u64) {
    let says = json!({
        "publisher": "Example Works", "installed": "2026-01-03T09:00:00Z",
        "data_size": {"bytes": bytes, "files": files, "complete": true},
    });
    fs::write(facts, says.to_string()).unwrap();
}

/// bundled with the app of [`water`] and one that adds nothing, and what
/// bundle(1) says of how an app came here.
pub(super) fn plays(folder: &Folder, mut holds: Holds) -> Arc<Mutex<Holds>> {
    holds.facts = folder.path().join("facts.json");
    keeps(&holds.facts, 1_400_000_000, 1204);
    program(&folder.files().computer.bundle, &format!("cat '{}'", holds.facts.display()));
    let holds = Arc::new(Mutex::new(holds));
    let socket = UnixListener::bind(folder.files().bundled).unwrap();
    let its = Arc::clone(&holds);
    thread::spawn(move || {
        for stream in socket.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut asked = String::new();
            if BufReader::new(&stream).read_line(&mut asked).is_err() {
                continue;
            }
            let holds = &mut its.lock().unwrap();
            if holds.tells && asked.trim_end().ends_with("\tfollow") {
                holds.told.push(stream);
                holds.tells();
                continue;
            }
            if !holds.is_silent && asked == "app-permissions\tfollow\n" {
                if stream.write_all(holds.permitted().as_bytes()).is_ok() {
                    holds.follow.push(stream);
                }
                continue;
            }
            let _ = stream.write_all(answer(&asked, holds).as_bytes());
            holds.tells_all();
        }
    });
    holds
}

fn answer(asked: &str, holds: &mut Holds) -> String {
    let words: Vec<&str> = asked.trim_end_matches('\n').split('\t').collect();
    let maker = holds.maker;
    match words.as_slice() {
        ["launchers", ..] => {
            let app = |id: &str, name: &str| {
                format!(
                    "launcher\t{id}/main\tme\tlisted\twindow\tcurrent\t1.2\tExample\t\t{name}\tIt\n"
                )
            };
            let later = if maker == 0 { String::new() } else { format!("maker\t{maker}\n") };
            app(WATER, "Water") + &later + &app(NOTES, "Notes") + "end\n"
        }
        ["settings"] => holds.says(&Values::new(), None, "ok 1 apps\n"),
        ["settings", WATER] => holds.says(&holds.values, holds.fixed, "ok 1 apps\n"),
        ["settings", NOTES] => {
            let plain = json!({"id": NOTES, "name": "Notes", "version": "1.2"}).to_string();
            let text = document(plain.as_bytes(), (NOTES, 0), &Values::new(), None).unwrap();
            format!("document {}\n{text}ok 1 apps\n", text.len())
        }
        ["set-setting", WATER, model, key, value] => {
            if let Some(why) = holds.refuses {
                return format!("error {why}\n");
            }
            holds.written.push(format!("{model}.{key}={value}"));
            let value = match *key {
                "goal" | "size" => SettingValue::Number(value.parse().unwrap()),
                "remind" | "all" => SettingValue::Switch(*value == "true"),
                "unit" => SettingValue::Choice((*value).into()),
                _ => SettingValue::Text(serde_json::from_str(value).unwrap()),
            };
            holds.values.entry((*model).into()).or_default().insert((*key).into(), value);
            "ok\n".into()
        }
        ["press-button", WATER, words @ ..] => {
            holds.pressed.push(words.join(" "));
            holds.refuses.map_or("ok\n".into(), |why| format!("error {why}\n"))
        }
        ["clear-app-data", its @ ..] => {
            holds.asked.push(words.join(" "));
            if let Some(why) = holds.refuses {
                return format!("error {why}\n");
            }
            assert_eq!(Clear::read(its).unwrap().id, WATER);
            keeps(&holds.facts, 0, 0);
            "ok\n".into()
        }
        ["app-permissions", ..] if holds.is_silent => String::new(),
        ["app-permissions"] => holds.permitted() + "ok\n",
        ["give-permission" | "take-permission" | "take-back-idle", ..]
            if holds.refuses.is_some() =>
        {
            format!("error {}\n", holds.refuses.unwrap_or_default())
        }
        ["give-permission", its @ ..] => {
            holds.asked.push(words.join(" "));
            let Give { id, permission, .. } = Give::read(its).unwrap();
            holds.its(&id, &permission).unwrap().stands = Stands::Allowed;
            "ok\n".into()
        }
        ["take-permission", its @ ..] => {
            holds.asked.push(words.join(" "));
            let take = Take::read(its).unwrap();
            holds.takes(&take);
            "ok\n".into()
        }
        ["take-back-idle", word, _] => {
            holds.asked.push(words.join(" "));
            holds.keeps_idle = *word == "off";
            "ok\n".into()
        }
        _ => "error no such request\n".into(),
    }
}

/// The window on the page, with a bundled that `holds`.
fn on_installed(holds: Holds) -> (Stage, Arc<Mutex<Holds>>) {
    let folder = Folder::with("", "");
    let holds = plays(&folder, holds);
    let mut stage = Stage::opened(folder);
    stage.go("Installed apps");
    (stage, holds)
}

/// The window on the settings of Water.
fn on_water(holds: Holds) -> (Stage, Arc<Mutex<Holds>>) {
    let (mut stage, holds) = on_installed(holds);
    stage.app.click(Role::Link, "Water");
    stage.app.settle();
    (stage, holds)
}

/// The window on the page General of Water.
fn on_general(holds: Holds) -> (Stage, Arc<Mutex<Holds>>) {
    let (mut stage, holds) = on_water(holds);
    stage.app.click(Role::Button, "General");
    stage.app.settle();
    (stage, holds)
}

fn looks() -> Variants {
    let more = Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    Variants::DEFAULT.union(more.as_checksums())
}

#[test]
fn an_app_s_settings_are_drawn_as_the_system_s_under_its_own_name() {
    let (mut stage, _) = on_installed(Holds::default());
    stage.app.expect(Role::Link, "Notes");
    stage.app.snapshot("installed-apps");
    stage.app.check_accessibility();
    stage.app.click(Role::Link, "Water");
    stage.app.settle();
    stage.app.snapshot("installed-app");
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "General");
    stage.app.settle();
    stage.app.snapshot_in("installed-settings", looks());
    stage.app.check_accessibility();
    // What a large text pushes below the edge has room there too.
    stage.app.resize(560, 2400);
    stage.app.settle();
    let large = Variants::one(Scheme::Dark, 200, Direction::LeftToRight).as_checksums();
    stage.app.snapshot_in("installed-settings-narrow", large);
}

/// "Colors and theme" is a page of Settings' own.
#[test]
fn a_page_called_as_one_of_the_system_s_has_the_app_s_name() {
    let (mut stage, _) = on_water(Holds::default());
    let ways = ["General", "Colors  and Theme", "Colors and theme"];
    stage.app.expect(Role::Button, ways[0]);
    stage.app.expect_none(Role::Button, ways[1]);
    stage.app.expect_none(Role::Button, ways[2]);
    // The way there is called as the app.
    stage.app.expect(Role::Button, "Water");
}

#[test]
fn back_and_forward_and_the_path_go_through_the_apps_and_their_pages() {
    let (mut stage, _) = on_general(Holds::default());
    assert!(stage.is_on("Installed apps, Water, General"));
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Water"));
    stage.app.expect(Role::Button, "General");
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert!(stage.is_on("Installed apps"));
    stage.app.expect(Role::Link, "Notes");
    stage.app.press("Alt+Right");
    stage.app.press("Alt+Right");
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Water, General"));
    // From another page Back leads to the very page of the app.
    stage.go("Taskbar");
    stage.app.press("Alt+Left");
    stage.app.settle();
    stage.app.expect(Role::Switch, "Remind me");
    // The tree leads to all of the apps.
    stage.go("Installed apps");
    assert!(stage.is_on("Apps, Installed apps"));
    stage.app.expect(Role::Link, "Notes");
}

#[test]
fn an_app_s_page_has_its_version_its_maker_and_the_day_it_came() {
    let (mut stage, _) = on_water(Holds::default());
    stage.app.expect(Role::Label, "Water 1.2");
    let _ = stage.app.find_containing(Role::Label, "Example Works · installed January 3");
}

const STARTUP: Key = Key::Desktop("session.startup");
const STARTUP_OFF: Key = Key::Desktop("session.startup_off");

#[test]
fn an_app_that_can_start_by_itself_does_once_the_person_says_so_on_its_page() {
    let (mut stage, _) = on_water(Holds::default());
    assert!(!stage.app.find(Role::CheckBox, "When I sign in").is_checked());
    assert_eq!(stage.folder.has(STARTUP), None);
    stage.app.click(Role::CheckBox, "When I sign in");
    stage.app.settle();
    let water = json!(["org.example.water/main"]);
    assert_eq!(stage.folder.has(STARTUP), Some(water.clone()));
    assert!(stage.app.find(Role::CheckBox, "When I sign in").is_checked());
    stage.app.click(Role::CheckBox, "When I sign in");
    stage.app.settle();
    // It stays in the list, with its switch off.
    assert_eq!(stage.folder.has(STARTUP_OFF), Some(water));
    assert!(!stage.app.find(Role::CheckBox, "When I sign in").is_checked());
    // One that says nothing of it and is not in the list has no such row.
    stage.go("Installed apps");
    stage.app.click(Role::Link, "Notes");
    stage.app.settle();
    stage.app.expect_none(Role::CheckBox, "When I sign in");
}

#[test]
fn an_app_that_can_start_by_itself_is_in_the_list_of_startup_apps_with_its_switch_off() {
    let folder = Folder::with("", "");
    let _holds = plays(&folder, Holds::default());
    let mut stage = Stage::opened(folder);
    stage.go("Startup apps");
    assert!(!stage.app.find(Role::Switch, "Water").is_checked());
    stage.app.expect_none(Role::Button, "Remove Water");
    stage.app.expect_none(Role::Switch, "Notes");
    stage.app.snapshot("startup-can-start");
    stage.app.click(Role::Switch, "Water");
    stage.app.settle();
    assert_eq!(stage.folder.has(STARTUP), Some(json!(["org.example.water/main"])));
    stage.app.expect(Role::Button, "Remove Water");
}

#[test]
fn keys_of_an_app_work_everywhere_once_the_person_allows_them_and_take_none_from_others() {
    let (mut stage, _) = on_water(Holds::default());
    const DRINK: &str = "Ctrl+Alt+D: Drink a glass";
    const APPS: Key = Key::Windows("global_shortcuts");
    assert!(!stage.app.find(Role::CheckBox, DRINK).is_checked());
    stage.app.click(Role::CheckBox, DRINK);
    stage.app.settle();
    let given = |keys: &str| Some(json!({"org.example.water": {"glass.drink": keys}}));
    assert_eq!(stage.folder.has(APPS), given("Ctrl+Alt+D"));
    assert!(stage.app.find(Role::CheckBox, DRINK).is_checked());
    stage.app.click(Role::CheckBox, DRINK);
    stage.app.settle();
    // An app that was refused asks no more.
    assert_eq!(stage.folder.has(APPS), given(""));
    // Super+E is the desktop's, which keeps it.
    stage.app.click(Role::CheckBox, "Super+E: Undo a glass");
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Alert, "Super+E is ");
    assert_eq!(stage.folder.has(APPS), given(""));
    // The page of all shortcuts has them too, by the names that the app gives.
    stage.go("Shortcuts");
    stage.app.click(Role::SearchField, "Find a shortcut");
    stage.app.type_text("glass");
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Label, "Drink a glass");
    let _ = stage.app.find_containing(Role::Label, "Undo a glass");
}

#[test]
fn an_app_of_another_maker_has_nothing_of_what_was_said_of_the_one_before() {
    const APPS: Key = Key::Windows("global_shortcuts");
    const DRINK: &str = "Ctrl+Alt+D: Drink a glass";
    let desktop = r#"{"session": {"startup": ["org.example.water/main"]}}"#;
    let windows = r#"{"global_shortcuts": {"org.example.water": {"glass.drink": "Ctrl+Alt+W"}}}"#;
    let folder = Folder::with(desktop, "");
    fs::write(folder.files().windows.1, windows).unwrap();
    let _holds = plays(&folder, Holds { maker: 1, ..Holds::default() });
    let mut said = Settings::default();
    let its = said.apps.entry(Sender::App(WATER.into())).or_default();
    its.kinds_off.insert("drink".into());
    let held = notifyd(&folder, said);
    let mut stage = Stage::opened(folder);
    stage.go("Installed apps");
    stage.app.click(Role::Link, "Water");
    stage.app.settle();
    // It is asked for anew, and what is said now stands beside that.
    assert!(!stage.app.find(Role::CheckBox, DRINK).is_checked());
    stage.app.click(Role::CheckBox, DRINK);
    assert!(stage.app.find(Role::CheckBox, "Time to drink").is_checked());
    stage.app.click(Role::CheckBox, "Time to drink");
    let starts = "When I sign in";
    assert!(!stage.app.find(Role::CheckBox, starts).is_checked());
    stage.app.click(Role::CheckBox, starts);
    stage.app.settle();
    let first = json!({"glass.drink": "Ctrl+Alt+W"});
    let of_both = json!({"org.example.water": first,
        "org.example.water~2": {"glass.drink": "Ctrl+Alt+D"}});
    assert_eq!(stage.folder.has(APPS), Some(of_both));
    let both = json!(["org.example.water/main", "org.example.water~2/main"]);
    assert_eq!(stage.folder.has(STARTUP), Some(both));
    let app = Sender::App("org.example.water~2".into());
    let off = Change::Kind { app, kind: "drink".into(), on: false };
    assert_eq!(held.lock().unwrap().1, [off]);
}

#[test]
fn the_app_of_the_maker_before_is_a_name_without_an_app_in_the_list_of_those_that_start() {
    let startup = r#"["org.example.water/main", "org.example.water~2/main"]"#;
    let folder = Folder::with(&format!(r#"{{"session": {{"startup": {startup}}}}}"#), "");
    let _holds = plays(&folder, Holds { maker: 1, ..Holds::default() });
    let mut stage = Stage::opened(folder);
    stage.go("Startup apps");
    assert!(stage.app.find(Role::Switch, "Water").is_checked());
    stage.app.expect(Role::Button, "Remove org.example.water/main");
}

#[test]
fn how_an_app_s_notices_show_and_which_kinds_come_is_chosen_on_its_page() {
    let folder = Folder::with("", "");
    let _holds = plays(&folder, Holds::default());
    let held = notifyd(&folder, Settings::default());
    let mut stage = Stage::opened(folder);
    stage.go("Installed apps");
    stage.app.click(Role::Link, "Water");
    stage.app.settle();
    assert!(stage.app.find(Role::CheckBox, "Time to drink").is_checked());
    stage.app.click(Role::CheckBox, "Time to drink");
    stage.app.settle();
    let app = || Sender::App(WATER.into());
    let off = Change::Kind { app: app(), kind: "drink".into(), on: false };
    assert_eq!(held.lock().unwrap().1, [off]);
    assert!(!stage.app.find(Role::CheckBox, "Time to drink").is_checked());
    assert!(stage.app.find(Role::CheckBox, "Goal reached").is_checked());
    stage.app.snapshot_in("installed-app-notices", FURTHER);
    // The page of all notifications has the same.
    stage.go("Notifications");
    stage.app.settle();
    assert!(!stage.app.find(Role::CheckBox, "Time to drink").is_checked());
    stage.app.click(Role::CheckBox, "Time to drink");
    stage.app.settle();
    stage.app.expect(Role::CheckBox, "Goal reached");
    assert!(held.lock().unwrap().0.apps[&app()].kinds_off.is_empty());
    // One that is off altogether has no kinds to choose.
    stage.go("Installed apps");
    stage.app.click(Role::Link, "Water");
    stage.app.settle();
    stage.app.click(Role::ComboBox, "Notifications");
    stage.app.click(Role::ListItem, "Not at all");
    stage.app.settle();
    assert_eq!(held.lock().unwrap().0.apps[&app()].show, Some(Show::Off));
    stage.app.expect_none(Role::CheckBox, "Goal reached");
}

#[test]
fn an_app_without_settings_says_so() {
    let (mut stage, _) = on_installed(Holds::default());
    stage.app.click(Role::Link, "Notes");
    stage.app.settle();
    stage
        .app
        .expect(Role::Label, "This app has no settings here. It may have some in its own window.");
}

#[test]
fn a_change_is_written_by_bundled_and_what_the_app_changes_shows() {
    let (mut stage, holds) = on_general(Holds::default());
    stage.app.click(Role::Switch, "Remind me");
    stage.app.settle();
    assert_eq!(holds.lock().unwrap().written, ["prefs.remind=true"]);
    assert!(stage.app.find(Role::Switch, "Remind me").is_checked());

    // The app changes it back, which shows as bundled is asked again.
    holds.lock().unwrap().values = BTreeMap::new();
    stage.app.advance(Duration::from_secs(4));
    stage.app.settle();
    assert!(!stage.app.find(Role::Switch, "Remind me").is_checked());
}

#[test]
fn what_an_app_changes_shows_as_bundled_tells_it_and_nobody_asks() {
    let (mut stage, holds) = on_general(Holds { tells: true, ..Holds::default() });
    let is_on = |app: &mut TestApp| app.find(Role::Switch, "Remind me").is_checked();
    stage.until(|_| !holds.lock().unwrap().told.is_empty());
    assert!(!is_on(&mut stage.app));
    let on = [("remind".to_owned(), SettingValue::Switch(true))];
    {
        let mut holds = holds.lock().unwrap();
        holds.values.insert("prefs".into(), on.into());
        holds.tells();
    }
    // No time goes by for the window.
    stage.until(|app| is_on(app));
    // Once bundled is started again it is asked again, and then tells again.
    {
        let mut holds = holds.lock().unwrap();
        for stream in holds.told.drain(..) {
            stream.shutdown(std::net::Shutdown::Both).unwrap();
        }
        holds.values.clear();
    }
    stage.app.settle();
    stage.until(|app| {
        app.advance(Duration::from_secs(1));
        !is_on(app) && !holds.lock().unwrap().told.is_empty()
    });
    // The page of another app follows this one no more.
    stage.go("Installed apps");
    stage.until(|_| {
        let holds = &mut holds.lock().unwrap();
        holds.tells();
        holds.told.is_empty()
    });
}

#[test]
fn a_button_has_the_app_run_the_command_that_it_names() {
    let (mut stage, holds) = on_general(Holds::default());
    stage.app.click(Role::Button, "Open the log");
    stage.app.settle();
    // The last word is the number of the press, which a test's window has not.
    assert_eq!(holds.lock().unwrap().pressed, ["general log log.open 0"]);
    holds.lock().unwrap().refuses = Some("press it again");
    stage.app.click(Role::Button, "Open the log");
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Alert, "press it again");
}

#[test]
fn a_text_is_written_once_the_person_stops_typing() {
    let (mut stage, holds) = on_general(Holds::default());
    stage.app.click(Role::TextField, "Your name");
    stage.app.type_text("Sam");
    stage.app.settle();
    stage.app.advance(Duration::from_secs(1));
    stage.app.settle();
    assert_eq!(holds.lock().unwrap().written, [r#"prefs.name="Sam""#]);
}

#[test]
fn a_text_that_was_being_typed_is_written_as_the_page_is_left() {
    let (mut stage, holds) = on_general(Holds::default());
    stage.app.click(Role::TextField, "Your name");
    stage.app.type_text("Sam");
    stage.go("Taskbar");
    assert!(stage.is_on("Taskbar"));
    let end = Instant::now() + Duration::from_secs(20);
    while holds.lock().unwrap().written.is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(holds.lock().unwrap().written, [r#"prefs.name="Sam""#]);
}

#[test]
fn what_is_not_written_says_why_and_shows_as_it_is() {
    let holds = Holds { refuses: Some("the app is removed"), ..Holds::default() };
    let (mut stage, _) = on_general(holds);
    stage.app.click(Role::Switch, "Remind me");
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Alert, "the app is removed");
    assert!(!stage.app.find(Role::Switch, "Remind me").is_checked());
}

#[test]
fn settings_that_cannot_be_changed_are_dimmed_and_say_so() {
    let holds = Holds { fixed: Some("not from here"), ..Holds::default() };
    let (mut stage, _) = on_general(holds);
    let _ = stage.app.find_containing(Role::Label, "Its settings cannot be changed here now.");
    assert!(!stage.app.find(Role::Switch, "Remind me").is_enabled());
}

#[test]
fn a_search_finds_an_app_s_setting_with_the_app_s_name_and_goes_to_it() {
    let (mut stage, _) = on_installed(Holds::default());
    stage.go("Taskbar");
    stage.app.click(Role::SearchField, "Search settings");
    stage.app.type_text("remind");
    stage.app.settle();
    stage.app.expect(Role::Link, "Open Remind me - Water");
    stage.app.press("Enter");
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Water, General"));
    assert_eq!(stage.focused(), "Remind me");
}

#[test]
fn settings_opens_on_the_app_or_the_page_of_it_that_it_is_started_with() {
    let folder = Folder::with("", "");
    let _holds = plays(&folder, Holds::default());
    let mut stage = Stage::opened(folder);
    let files = stage.app.test_folder();
    let [page, app, its] = ["installed-apps", WATER, "general"].map(|name| files.file(name, ""));
    stage.app.open_files([&page, &app]);
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Water"));
    stage.app.expect(Role::Button, "General");
    stage.app.open_files([&page, &app, &its]);
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Water, General"));
    stage.app.expect(Role::Switch, "Remind me");
}

/// Water, with something of each way to stand.
fn water_may() -> App {
    let of = |name: &str, stands| Permission {
        name: name.into(),
        stands,
        words: Vec::new(),
        why: None,
        since: None,
        used: None,
        closes: false,
        keeps: false,
        fixed: None,
    };
    let pictures = Permission {
        words: vec!["pictures=read-write".into()],
        why: Some("To put your photos in order by day.".into()),
        closes: true,
        ..of("files.folder", Stands::Allowed)
    };
    let screen =
        Permission { since: Some("2026-12-03".into()), ..of("screen.capture", Stands::Refused) };
    let debug = Permission {
        fixed: Some("This version of Dukovo cannot allow this yet.".into()),
        ..of("processes.debug", Stands::NotAsked)
    };
    App {
        id: WATER.into(),
        name: "Water".into(),
        runs: true,
        opened: Some("2026-12-12".into()),
        permissions: vec![
            pictures,
            of("network.outbound", Stands::Installed),
            of("network.local", Stands::NotAsked),
            screen,
            debug,
        ],
    }
}

/// The window on the page of Water, which may do some things.
fn on_what_water_may() -> (Stage, Arc<Mutex<Holds>>) {
    let (mut stage, holds) = on_water(Holds { apps: vec![water_may()], ..Holds::default() });
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "The internet"));
    (stage, holds)
}

#[test]
fn an_app_s_page_has_what_it_may_use_and_what_it_keeps() {
    let (mut stage, _) = on_what_water_may();
    stage.app.resize(1040, 1000);
    stage.app.settle();
    let heading = "Example Works · installed January 3 · opened today";
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == heading));
    stage.app.expect(Role::Label, "“To put your photos in order by day.”");
    stage.app.expect(Role::Label, "you said no");
    assert!(stage.app.find(Role::CheckBox, "Pictures and what is in it").is_checked());
    let screen = stage.app.find(Role::CheckBox, "Your screen, what you pick each time");
    assert!(!screen.is_checked() && screen.is_enabled());
    // What it was not asked for yet is the app's to ask.
    assert!(!stage.app.find(Role::CheckBox, "Your home network").is_enabled());
    // What nobody can give has no box.
    stage.app.expect_none(Role::CheckBox, "Looking into your other programs");
    let _ = stage.app.find_containing(Role::Label, "cannot allow this yet");
    stage.app.expect(Role::Label, "1,204 files");
    stage.app.expect(Role::Label, "1.4 GB");
    stage.app.check_accessibility();
    stage.app.snapshot_in("installed-may-use", looks());
    stage.app.resize(400, 1100);
    stage.app.settle();
    stage.app.snapshot_in("installed-may-use-narrow", FURTHER);
}

/// The window on the page of Water, with the question before what it keeps is
/// deleted.
fn on_clear(holds: Holds) -> (Stage, Arc<Mutex<Holds>>) {
    let (mut stage, holds) = on_water(holds);
    stage.until(|app| app.names(Role::Button).iter().any(|name| name == "Clear…"));
    stage.app.click(Role::Button, "Clear…");
    stage.app.settle();
    (stage, holds)
}

#[test]
fn what_an_app_keeps_is_deleted_once_the_person_knows_how_much_it_is() {
    let (mut stage, holds) = on_clear(Holds::default());
    stage.app.expect(Role::Heading, "Delete what Water keeps?");
    let _ = stage.app.find_containing(Role::Label, "1,204 files, 1.4 GB, are deleted");
    assert!(
        !stage.app.find(Role::CheckBox, "Delete its passwords in your keyring too").is_checked()
    );
    stage.app.check_accessibility();
    stage.app.snapshot("installed-clear");
    stage.app.click(Role::Button, "Cancel");
    stage.app.settle();
    stage.app.expect_none(Role::Heading, "Delete what Water keeps?");
    assert!(holds.lock().unwrap().asked.is_empty());

    stage.app.click(Role::Button, "Clear…");
    stage.app.settle();
    // bundled does not answer before this lock is let go.
    let goes_on = holds.lock().unwrap();
    stage.app.click(Role::Button, "Delete");
    let has =
        |app: &mut TestApp, words: &str| app.names(Role::Label).iter().any(|name| name == words);
    stage.while_it_waits(|app| has(app, "They are being deleted"));
    stage.app.expect(Role::Label, "1.4 GB");
    assert!(!stage.app.find(Role::Button, "Clear…").is_enabled());
    drop(goes_on);
    stage.until(|app| has(app, "0 files"));
    assert!(!stage.app.find(Role::Button, "Clear…").is_enabled());
    // The last word is the number of the press. No authd was asked: the folder
    // of the test has none, and that would be said.
    assert_eq!(holds.lock().unwrap().asked, ["clear-app-data org.example.water 0"]);
    assert!(stage.app.names(Role::Alert).is_empty());
}

#[test]
fn what_an_app_keeps_in_the_keyring_goes_only_with_the_box_ticked_and_only_its_own() {
    let (mut stage, holds) = on_clear(Holds::default());
    let authd = UnixListener::bind(stage.folder.files().computer.authd).unwrap();
    let asked = thread::spawn(move || {
        let mut asked = Vec::new();
        for answer in ["ok app org.example.water key\tmine\tapp org.example.notes key\n", "ok\n"] {
            let (mut stream, _) = authd.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            asked.push(request);
        }
        asked
    });
    stage.app.click(Role::CheckBox, "Delete its passwords in your keyring too");
    stage.app.settle();
    stage.app.click(Role::Button, "Delete");
    stage.until(|_| asked.is_finished());
    let removes = Request::KeyringRemove { name: "app org.example.water key".into() };
    assert_eq!(asked.join().unwrap(), [Request::KeyringList.encode(), removes.encode()]);
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == "0 files"));
    assert_eq!(holds.lock().unwrap().asked.len(), 1);
}

#[test]
fn passwords_that_stay_in_the_keyring_can_be_deleted_though_the_files_are_gone() {
    let (mut stage, holds) = on_clear(Holds::default());
    let authd = UnixListener::bind(stage.folder.files().computer.authd).unwrap();
    let answers = thread::spawn(move || {
        for answer in ["no the keyring is locked\n", "ok app org.example.water key\n", "ok\n"] {
            let (mut stream, _) = authd.accept().unwrap();
            stream.read_to_end(&mut Vec::new()).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    let deletes = |stage: &mut Stage| {
        stage.app.click(Role::CheckBox, "Delete its passwords in your keyring too");
        stage.app.settle();
        stage.app.click(Role::Button, "Delete");
    };
    deletes(&mut stage);
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == "0 files"));
    let stays = "Its passwords stay in your keyring: the keyring is locked";
    let _ = stage.app.find_containing(Role::Alert, stays);
    stage.app.click(Role::Button, "Clear…");
    stage.app.settle();
    deletes(&mut stage);
    stage.until(|app| app.names(Role::Alert).is_empty());
    answers.join().unwrap();
    stage.until(|app| !app.find(Role::Button, "Clear…").is_enabled());
    assert_eq!(holds.lock().unwrap().asked.len(), 2);
}

#[test]
fn what_stays_of_what_an_app_keeps_is_said_and_nothing_shows_as_deleted() {
    let refuses = Some("org.example.water still runs");
    let (mut stage, _) = on_clear(Holds { refuses, ..Holds::default() });
    stage.app.click(Role::CheckBox, "Delete its passwords in your keyring too");
    stage.app.settle();
    stage.app.click(Role::Button, "Delete");
    stage.app.settle();
    // Of the keyring, whose authd is not there, nothing is said: it was not
    // come to.
    let said = "Not all that it keeps is deleted: org.example.water still runs";
    let _ = stage.app.find_containing(Role::Alert, said);
    stage.app.expect(Role::Label, "1,204 files");
    assert!(stage.app.find(Role::Button, "Clear…").is_enabled());
}

#[test]
fn what_the_services_of_an_app_keep_for_everyone_is_not_for_one_person_to_delete() {
    let (mut stage, holds) = on_installed(Holds::default());
    let facts = holds.lock().unwrap().facts.clone();
    let says = json!({
        "for_everyone": true, "service_list": [{"name": "main"}],
        "data_size": {"bytes": 5000, "files": 7, "complete": true},
    });
    fs::write(facts, says.to_string()).unwrap();
    stage.app.click(Role::Link, "Water");
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == "7 files"));
    stage.app.expect_none(Role::Button, "Clear…");
}

#[test]
fn a_box_on_an_app_s_page_gives_and_takes_as_on_the_page_of_permissions() {
    let (mut stage, holds) = on_what_water_may();
    stage.app.click(Role::CheckBox, "Your screen, what you pick each time");
    stage.until(|_| !holds.lock().unwrap().asked.is_empty());
    stage.app.click(Role::CheckBox, "The internet");
    stage.until(|_| holds.lock().unwrap().asked.len() == 2);
    let asked = [
        "give-permission org.example.water screen.capture - 0",
        "take-permission network.outbound now org.example.water",
    ];
    assert_eq!(holds.lock().unwrap().asked, asked);
    stage.until(|app| !app.find(Role::CheckBox, "The internet").is_checked());
    // For its folders it has to close, which is asked.
    stage.app.click(Role::CheckBox, "Pictures and what is in it");
    stage.app.settle();
    stage.app.expect(Role::Button, "Close it now");
    stage.app.click(Role::Button, "When it closes");
    stage.until(|app| app.names(Role::Label).iter().any(|name| name == "has it until it closes"));
    let holds = holds.lock().unwrap();
    assert_eq!(holds.asked[2], "take-permission files.folder closes org.example.water");
}

/// What an app may do is followed for as long as its page shows, and no
/// longer: bundled takes only so many who follow.
#[test]
fn an_app_is_followed_only_while_its_page_shows() {
    let (mut stage, holds) = on_what_water_may();
    let is_alone = |_: &mut TestApp| {
        let holds = &mut holds.lock().unwrap();
        holds.tells_all();
        holds.follow.is_empty()
    };
    assert!(!is_alone(&mut stage.app));
    stage.go("Taskbar");
    stage.until(is_alone);
    stage.app.press("Alt+Left");
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == "The internet"));
}

#[test]
fn two_windows_on_installed_apps_show_each_its_own_app() {
    let (mut stage, _) = on_water(Holds::default());
    stage.app.run(WindowCommand::Another("installed-apps"));
    stage.app.settle();
    assert_eq!(stage.app.windows(), 2);
    let _ = stage.app.window(1);
    assert!(stage.is_on("Apps, Installed apps"));
    stage.app.click(Role::Link, "Notes");
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Notes"));
    let _ = stage.app.window(0);
    stage.app.settle();
    assert!(stage.is_on("Installed apps, Water"));
    stage.app.expect(Role::Button, "General");
    // Back leads each through its own way.
    stage.app.press("Alt+Left");
    stage.app.settle();
    assert!(stage.is_on("Apps, Installed apps"));
    let _ = stage.app.window(1);
    assert!(stage.is_on("Installed apps, Notes"));
}

#[test]
fn no_client_has_an_app_s_page_or_a_box_of_it() {
    let (mut stage, holds) = on_what_water_may();
    let of_page = crate::ai::settings().into_iter().filter(|its| its.page == "installed-apps");
    assert!(of_page.map(|its| its.ai).all(|ai| ai == crate::ai::Ai::Never));
    let own = ["installed.press", "installed.clear", "installed.clear-so"];
    for command in ["permissions.allow", "permissions.answer"].into_iter().chain(own) {
        let call = stage.app.mcp_call(command, json!({"id": WATER, "on": false}));
        stage.app.settle();
        assert!(!call.result().is_ok(), "{command}");
    }
    let found = stage.app.mcp_call("settings.find", json!({ "words": "installed apps" }));
    stage.app.settle();
    assert!(!found.result().text().contains("installed-apps"), "{}", found.result().text());
    assert!(holds.lock().unwrap().asked.is_empty());
}
