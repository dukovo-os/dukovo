// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Installed apps, with a bundled that the test plays: it answers
//! each request by its words, and keeps what is written.

use std::collections::BTreeMap;

use launchers::adds::{Values, document};
use manifest::bundle::settings::value::SettingValue;

use super::*;

const WATER: &str = "org.example.water";
const NOTES: &str = "org.example.notes";

/// An app with a page of every kind of row, and one that is called as a page
/// of the system.
fn water() -> Value {
    json!({
        "id": WATER, "name": "Water", "version": "1.2",
        "entries": {"settings": [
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
        "translations": {},
    })
}

/// What the bundled of a test holds.
#[derive(Default)]
struct Holds {
    values: Values,
    /// The settings that were written, as they were asked for.
    written: Vec<String>,
    /// Why nothing is written, if nothing is.
    refuses: Option<&'static str>,
    /// Why the settings cannot be changed.
    fixed: Option<&'static str>,
}

/// bundled with the app of [`water`] and one that adds nothing.
fn plays(folder: &Folder, holds: Holds) -> Arc<Mutex<Holds>> {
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
            let _ = stream.write_all(answer(&asked, &mut its.lock().unwrap()).as_bytes());
        }
    });
    holds
}

fn answer(asked: &str, holds: &mut Holds) -> String {
    let words: Vec<&str> = asked.trim_end_matches('\n').split('\t').collect();
    let says = |values: &Values, fixed| {
        let text = document(water().to_string().as_bytes(), WATER, values, fixed).unwrap();
        format!("document {}\n{text}ok 1 apps\n", text.len())
    };
    match words.as_slice() {
        ["launchers", ..] => {
            let app = |id: &str, name: &str| {
                format!(
                    "launcher\t{id}/main\tme\tlisted\twindow\tcurrent\t1.2\tExample\t\t{name}\tIt\n"
                )
            };
            app(WATER, "Water") + &app(NOTES, "Notes") + "end\n"
        }
        ["settings"] => says(&Values::new(), None),
        ["settings", WATER] => says(&holds.values, holds.fixed),
        ["settings", NOTES] => {
            let plain = json!({"id": NOTES, "name": "Notes", "version": "1.2"}).to_string();
            let text = document(plain.as_bytes(), NOTES, &Values::new(), None).unwrap();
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
    Variants::one(Scheme::Dark, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight))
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
    let large = Variants::one(Scheme::Dark, 200, Direction::LeftToRight);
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
    stage.app.expect(Role::ListItem, "Remind me - Water");
    stage.app.press("Enter");
    stage.app.settle();
    assert!(stage.is_on("Installed apps"));
    assert_eq!(stage.focused(), "Remind me");
}

#[test]
fn settings_opens_on_the_app_it_is_started_with() {
    let folder = Folder::with("", "");
    let _holds = plays(&folder, Holds::default());
    let mut stage = Stage::opened(folder);
    let files = stage.app.test_folder();
    let (page, its) = (files.file("installed-apps", ""), files.file(WATER, ""));
    stage.app.open_files([&page, &its]);
    stage.app.settle();
    stage.app.expect(Role::Button, "General");
}
