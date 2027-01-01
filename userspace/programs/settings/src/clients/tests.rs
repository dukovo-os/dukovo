// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients can do with the settings, asked for as a client asks: through
//! the service for them, with a card for the person where one is due, over
//! files of the test's own.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use dukui::testing::{AdministratorQuestion, Answer as Says, TestApp, TestCall, json};
use settings_file::lately::{COMPUTER, Changed, Lately, Note};

use super::*;
use crate::app;
use crate::key::Key::{self, Desktop, Files, Windows};
use crate::tests::Folder;

const NONE: &str = "There is no such setting.";
const FOR_EVERYONE: &str = "settings.set-for-everyone";

/// What a client hears that takes back what it cannot.
const NO_CHANGE: &str = "There is no such change of yours that can be taken back, or somebody \
                         changed it since.";

/// Writes `text` into the file `path`, as the system does.
fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

struct Stage {
    app: TestApp,
    folder: Folder,
}

impl Stage {
    fn new() -> Stage {
        Stage::with("", "")
    }

    /// The person's desktop.json is `desktop` and the system's `system`.
    fn with(desktop: &str, system: &str) -> Stage {
        let folder = Folder::with(desktop, system);
        let mut app = TestApp::new(app(folder.files(), false));
        app.resize(1040, 690);
        app.settle();
        Stage { app, folder }
    }

    /// Asks for `action`, which needs no card, and gives the answer.
    fn told(&mut self, action: &str, arguments: Value) -> Value {
        let call = self.app.mcp_call(action, arguments);
        self.app.settle();
        assert_eq!(self.app.card(), None, "{action}");
        assert!(call.result().is_ok(), "{action}: {}", call.result().text());
        call.result().structured().unwrap().clone()
    }

    /// The words with which `action` is refused, before the person is asked.
    fn refused(&mut self, action: &str, arguments: Value) -> String {
        let call = self.app.mcp_call(action, arguments);
        self.app.settle();
        assert_eq!(self.app.card(), None, "{action}");
        assert!(!call.result().is_ok(), "{action}: {}", call.result().text());
        call.result().text().to_owned()
    }

    fn set(&mut self, settings: &[(&str, &str)]) -> TestCall {
        self.app.mcp_call("settings.set", of(settings))
    }

    fn set_for_everyone(&mut self, settings: &[(&str, &str)]) -> TestCall {
        self.app.mcp_call(FOR_EVERYONE, of(settings))
    }

    /// Sets `settings` with the person's yes, and gives the changes' numbers.
    fn sets(&mut self, settings: &[(&str, &str)]) -> Value {
        let call = self.set(settings);
        self.app.answer_card(Says::Allow);
        self.app.settle();
        assert!(call.result().is_ok(), "{}", call.result().text());
        call.result().structured().unwrap()["changes"].clone()
    }

    fn lately(&self) -> Lately {
        Lately::read(self.folder.path()).unwrap()
    }

    /// What is noted of the whole computer's settings: each with what it was
    /// and what it is, the oldest first.
    fn of_computer(&self) -> Vec<(String, String, String)> {
        let lately = self.lately();
        let notes = lately.notes().iter().filter(|note| note.file == COMPUTER);
        let word = |value: &Option<Value>| value.as_ref().unwrap().as_str().unwrap().to_owned();
        let one = |changed: &Changed| {
            let (from, to) = changed.values.as_ref().expect("what it was is known");
            (changed.key.join("."), word(from), word(to))
        };
        notes.flat_map(|note| note.keys.iter().map(one)).collect()
    }

    /// Writes `value` for `key` into the person's file, as an editor does.
    fn elsewhere(&mut self, key: Key, value: &Value) {
        let path = self.folder.files().personal(key.file()).to_owned();
        let text = fs::read_to_string(&path).ok();
        let (group, name) = key.path();
        let text = settings_file::with(text.as_deref(), group.as_slice(), name, value).unwrap();
        fs::write(path, text).unwrap();
        self.reads_again();
    }

    /// Has the files read anew, as after any change of a client's.
    fn reads_again(&mut self) {
        let endings = self.told("settings.get", json!({ "settings": ["endings"] }));
        let other = if endings[0]["now"] == "on" { "off" } else { "on" };
        self.sets(&[("endings", other)]);
    }
}

/// The arguments that set `settings`.
fn of(settings: &[(&str, &str)]) -> Value {
    let one = |(setting, value): &(&str, &str)| json!({"setting": setting, "value": value});
    json!({ "settings": settings.iter().map(one).collect::<Vec<Value>>() })
}

/// The names and the page of a setting that is never offered give what words
/// that were never a setting give: nothing by a search, and the same refusal
/// in the same words by everything else.
#[test]
fn a_setting_that_is_never_offered_is_not_there_by_any_way() {
    let mut stage = Stage::new();
    let never: Vec<String> =
        settings().into_iter().filter(|its| its.ai == Ai::Never).map(|its| its.name).collect();
    assert!(never.iter().any(|name| name == "session.lock_after"), "{never:?}");
    // One of authd's list that no page gives to a client.
    let others = ["developers.allow", "nothing.like_this", ""];
    for name in never.iter().map(String::as_str).chain(others) {
        assert_eq!(stage.refused("settings.get", json!({ "settings": [name] })), NONE, "{name}");
        assert_eq!(stage.refused("settings.show", json!({ "setting": name })), NONE, "{name}");
        for set in ["settings.set", FOR_EVERYONE] {
            assert_eq!(stage.refused(set, of(&[(name, "on")])), NONE, "{set}: {name}");
        }
    }
    for words in ["startup apps", "lock the screen", "own programs", "developers"] {
        let found = stage.told("settings.find", json!({ "words": words }));
        for its in found.as_array().unwrap() {
            let name = its["setting"].as_str().unwrap();
            assert!(!never.iter().any(|never| never == name), "{words:?} finds {name}");
        }
    }
    assert_eq!(stage.app.cards(), []);
}

/// One among others that is not there says no more than one alone, and
/// nothing of the call is done.
#[test]
fn one_setting_that_cannot_be_set_stops_all_of_them() {
    let mut stage = Stage::with("", r#"{"fixed": ["taskbar.edge"], "taskbar": {"edge": "left"}}"#);
    let good = json!({ "setting": "taskbar.size", "value": "48" });
    for (setting, value, why) in [
        ("session.lock_after", "0", NONE),
        ("nothing", "0", NONE),
        ("taskbar.edge", "top", "This cannot be changed here."),
        ("display/screens", "on", "Only the person sets"),
        ("previews.size", "huge", "previews.size takes one of these: small, medium, large."),
        ("taskbar.locked", "maybe", "taskbar.locked takes one of these: on, off."),
        ("taskbar.size", "41", "taskbar.size is there twice."),
    ] {
        let bad = json!({ "setting": setting, "value": value });
        let why_not = stage.refused("settings.set", json!({ "settings": [good.clone(), bad] }));
        assert!(why_not.starts_with(why), "{setting}: {why_not}");
    }
    let many = vec![good; 21];
    for none in [json!({ "settings": [] }), json!({ "settings": many })] {
        assert_eq!(stage.refused("settings.set", none), "Give from 1 to 20 settings in one call.");
    }
    assert_eq!(stage.folder.has(Desktop("taskbar.size")), None);
    assert_eq!(stage.lately().notes(), []);
}

/// After a no the files are as they were.
#[test]
fn a_no_changes_nothing() {
    let mut stage = Stage::new();
    let call = stage.set(&[("taskbar.size", "48"), ("look.motion", "reduced")]);
    stage.app.answer_card(Says::Deny);
    stage.app.settle();
    assert!(!call.result().is_ok());
    assert_eq!(stage.folder.has(Desktop("taskbar.size")), None);
    assert_eq!(stage.folder.has(Windows("look.motion")), None);
    assert_eq!(stage.lately().notes(), []);
}

/// Between the card and the yes somebody chose another value: that is not
/// what the person said yes to.
#[test]
fn a_setting_that_changed_while_the_card_was_open_is_not_overwritten() {
    let folder = Folder::with("", "");
    let (files, built) = (folder.files(), crate::key::Held::default());
    let who = Who::Client { key: "7f".into(), name: "Test".into(), call: None };
    let from = built.value(Windows("look.size"));
    let sets = [
        Sets {
            key: Desktop("taskbar.size"),
            from: built.value(Desktop("taskbar.size")),
            to: json!(48),
        },
        Sets { key: Windows("look.size"), from, to: json!("larger") },
    ];
    let path = files.personal(crate::key::File::Windows);
    fs::write(path, r#"{"look": {"size": "largest"}}"#).unwrap();
    assert_eq!(change::set_all(&files, &built, &sets, &who), Err(NotSet::Since));
    // The first file was written by then, and has nothing of it.
    assert_eq!(folder.has(Desktop("taskbar.size")), None);
    assert_eq!(folder.has(Windows("look.size")), Some(json!("largest")));
    assert_eq!(Lately::read(folder.path()).unwrap().notes(), []);
}

/// "Set this computer up for a talk": one card with a line for each setting,
/// in the words of the pages.
#[test]
fn six_settings_are_one_card_with_a_line_for_each() {
    let mut stage = Stage::new();
    let call = stage.set(&[
        ("look.size", "larger"),
        ("look.theme", "light"),
        ("taskbar.hide", "on"),
        ("pointer.size", "48"),
        ("keyboard.repeat_delay_ms", "500"),
        ("windows.corner", "overview"),
    ]);
    let card = stage.app.card().unwrap();
    assert!(card.relaxable, "{card:?}");
    let lines: Vec<&str> = card.text.lines().collect();
    assert_eq!(lines[0], "Change 6 settings");
    assert_eq!(
        lines[1..],
        [
            "Bars and words: Normal to Larger",
            "Theme: Dark to Light",
            "Hide it until I need it: off to on",
            "Size (Mouse and touchpad): 32 to 48",
            "Wait before repeating: 0.25 s to 0.5 s",
            "Top left corner: Does nothing to Shows every desktop",
        ],
        "{}",
        card.text
    );
    stage.app.answer_card(Says::Allow);
    stage.app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(stage.app.cards().len(), 1);
    assert_eq!(stage.folder.has(Windows("look.size")), Some(json!("larger")));
    assert_eq!(stage.folder.has(Windows("pointer.size")), Some(json!(48)));
    assert_eq!(stage.folder.has(Desktop("taskbar.hide")), Some(json!(true)));
}

/// "Make the text bigger" asks once, and smaller again asks each time.
#[test]
fn an_aid_that_goes_off_is_asked_about_each_time() {
    let mut stage = Stage::new();
    stage.sets(&[("look.size", "largest")]);
    assert!(stage.app.cards()[0].relaxable);
    stage.set(&[("look.size", "normal"), ("taskbar.size", "48")]);
    assert!(!stage.app.card().unwrap().relaxable);
}

#[test]
fn the_window_shows_what_a_client_changed() {
    let mut stage = Stage::new();
    stage.app.click(dukui::access::Role::TreeItem, "Personalize");
    stage.app.settle();
    stage.app.click(dukui::access::Role::TreeItem, "Taskbar");
    stage.app.settle();
    let hides = "Hide it until I need it";
    assert!(!stage.app.find(dukui::access::Role::CheckBox, hides).is_checked());
    stage.sets(&[("taskbar.hide", "on")]);
    assert!(stage.app.find(dukui::access::Role::CheckBox, hides).is_checked());
}

#[test]
fn a_change_is_noted_as_the_client_s_and_goes_back_by_its_number() {
    let mut stage = Stage::new();
    let changes = stage.sets(&[("taskbar.size", "48"), ("look.motion", "reduced")]);
    let notes = stage.lately().notes().to_vec();
    assert_eq!(notes.len(), 2, "one for each file: {notes:?}");
    // The notes are counted, so their numbers would tell a client how much
    // others change. It has that of its call.
    let [number] = &changes.as_array().unwrap()[..] else { panic!("{changes}") };
    let told = |note: &Note| super::call_of(&note.who).map(|call| json!(call.to_string()));
    assert!(notes.iter().all(|note| told(note).as_ref() == Some(number)), "{number}, {notes:?}");
    assert!(
        notes.iter().all(|note| json!(note.number.to_string()) != *number),
        "{number}, {notes:?}"
    );
    let call = stage.app.mcp_call("settings.undo", json!({ "changes": changes }));
    let card = stage.app.card().unwrap();
    // Motion comes back, which was an aid to have less of.
    assert!(!card.relaxable, "{card:?}");
    assert!(card.text.contains("Size (Taskbar, Place and look): 48 to 40"), "{}", card.text);
    stage.app.answer_card(Says::Allow);
    stage.app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(stage.folder.has(Desktop("taskbar.size")), None);
    assert_eq!(stage.folder.has(Windows("look.motion")), None);
    let again = stage.refused("settings.undo", json!({ "changes": changes }));
    assert_eq!(again, NO_CHANGE);
}

#[test]
fn a_client_takes_back_nothing_that_another_or_the_person_changed() {
    let mut stage = Stage::new();
    let other = Who::Client { key: "other".into(), name: "Test".into(), call: Some(77) };
    let sets = |key: Key, to: Value| {
        let from = crate::key::Held::default().value(key);
        [Sets { key, from, to }]
    };
    let (files, built) = (stage.folder.files(), crate::key::Held::default());
    let by_other = sets(Desktop("taskbar.size"), json!(48));
    let by_person = sets(Files("hidden"), json!(true));
    let notes = change::set_all(&files, &built, &by_other, &other).unwrap();
    let theirs = [77];
    let person = change::set_all(&files, &built, &by_person, &Who::Person).unwrap();
    stage.reads_again();
    for number in [person[0], notes[0], 999] {
        assert_eq!(stage.refused("settings.undo", json!({ "changes": [number] })), NO_CHANGE);
    }
    let call = stage.app.mcp_call("settings.undo", json!({ "changes": theirs }));
    stage.app.answer_card(Says::Allow);
    stage.app.settle();
    assert_eq!(call.result().text(), NO_CHANGE);
    assert_eq!(stage.folder.has(Desktop("taskbar.size")), Some(json!(48)));
    // Nor does it hear that there was one, once the person changed it too.
    stage.elsewhere(Desktop("taskbar.size"), &json!(52));
    assert_eq!(stage.refused("settings.undo", json!({ "changes": theirs })), NO_CHANGE);
}

#[test]
fn a_value_that_somebody_changed_since_is_not_taken_back() {
    let mut stage = Stage::new();
    let changes = stage.sets(&[("taskbar.size", "48")]);
    stage.elsewhere(Desktop("taskbar.size"), &json!(52));
    let why = stage.refused("settings.undo", json!({ "changes": changes }));
    assert_eq!(why, NO_CHANGE);
    assert_eq!(stage.folder.has(Desktop("taskbar.size")), Some(json!(52)));
}

/// A search tells what may be set and what it takes, and what it is where that
/// says nothing of the person. What it says of an aid needs a question.
#[test]
fn a_search_tells_all_that_a_change_needs_but_not_which_aids_are_on() {
    let mut stage = Stage::new();
    let found = stage.told("settings.find", json!({ "words": "taskbar size" }));
    let first = &found[0];
    assert_eq!(first["setting"], "taskbar.size", "{found}");
    assert_eq!((&first["may"], &first["takes"]), (&json!("change"), &json!("28 to 72")));
    assert!(first["now"].is_string(), "{found}");
    let found = stage.told("settings.find", json!({ "words": "magnifier" }));
    let on = found.as_array().unwrap();
    let on = on.iter().find(|its| its["setting"] == "magnifier.on").unwrap();
    assert_eq!(on["now"], Value::Null, "{found}");

    let seen = stage.told("settings.get", json!({ "settings": ["taskbar.size"] }));
    assert_eq!(seen[0]["setting"], "taskbar.size");
    let call =
        stage.app.mcp_call("settings.get", json!({ "settings": ["taskbar.size", "magnifier.on"] }));
    assert!(stage.app.card().is_some(), "an aid is read after a question");
    stage.app.answer_card(Says::Allow);
    stage.app.settle();
    assert_eq!(call.result().structured().unwrap()[1]["now"], "off");
}

/// As the card for a change says them: a title that two settings have, with
/// its page.
#[test]
fn the_card_for_reading_calls_a_setting_what_its_page_calls_it() {
    let mut stage = Stage::new();
    let long = "x".repeat(ASKED_MOST + 1);
    let cut = format!("{}…", "x".repeat(ASKED_MOST));
    let on = "Magnify the screen";
    let size = "Size (Taskbar, Place and look)";
    for (names, said) in [
        (["magnifier.on"].as_slice(), [on].as_slice()),
        (&["taskbar.size", "magnifier.on"], &[size, on]),
        (&["magnifier.on", "no.such"], &[on, "no.such"]),
        (&["magnifier.on", "session.lock_after"], &[on, "session.lock_after"]),
        (&["magnifier.on", &long], &[on, &cut]),
    ] {
        let call = stage.app.mcp_call("settings.get", json!({ "settings": names }));
        let text = stage.app.card().unwrap().text.replace(['\u{2068}', '\u{2069}'], "");
        let lines: Vec<&str> =
            text.lines().filter_map(|line| line.trim().strip_prefix("Setting: ")).collect();
        assert_eq!(lines, said, "{text}");
        assert!(!text.contains("magnifier.on"), "{text}");
        stage.app.answer_card(Says::Deny);
        stage.app.settle();
        assert!(!call.result().is_ok());
    }
    let many = vec!["magnifier.on"; MOST + 1];
    let why = stage.refused("settings.get", json!({ "settings": many }));
    assert_eq!(why, "Give from 1 to 20 settings in one call.");
}

/// A client asks in words of its own.
#[test]
fn a_search_finds_what_has_most_of_the_words() {
    let mut stage = Stage::new();
    for (words, name) in [
        ("make the pointer bigger size", "pointer.size"),
        ("dark theme", "look.theme"),
        ("night light", "tint.on"),
        ("hidden files", "hidden"),
    ] {
        let found = stage.told("settings.find", json!({ "words": words }));
        let names: Vec<&str> =
            found.as_array().unwrap().iter().map(|its| its["setting"].as_str().unwrap()).collect();
        assert!(names.contains(&name), "{words:?}: {names:?}");
        assert!(names.len() <= FOUND_MOST, "{words:?}: {}", names.len());
    }
}

#[test]
fn a_client_shows_the_person_a_setting_on_its_page() {
    let mut stage = Stage::new();
    let call = stage.app.mcp_call("settings.show", json!({ "setting": "trash.days" }));
    stage.app.answer_card(Says::Allow);
    stage.app.settle();
    assert!(call.result().is_ok(), "{}", call.result().text());
    let page = stage.app.find_containing(dukui::access::Role::Group, "Settings, ").text();
    assert!(page.ends_with("Storage"), "{page}");
}

/// A person says yes to a line, so no two lines read the same.
#[test]
fn no_two_settings_that_are_offered_read_the_same_on_a_card() {
    let stage = Stage::new();
    let store = Shared::new(Store::new(stage.folder.files(), false));
    let clients = Clients::new(store);
    let mut seen = BTreeSet::new();
    for its in clients.all().iter().filter(|its| its.ai < Ai::Read) {
        let title = its.called.in_english();
        assert!(seen.insert(title.clone()), "{}: {title}", its.name);
    }
}

/// A client searches several times for one thing that a person asked it, so
/// a search over every setting takes 20 ms at most. The fastest of some is
/// looked at: the others tell how busy the computer was.
#[test]
fn a_search_over_every_setting_takes_20_ms_at_most() {
    let stage = Stage::new();
    let clients = Clients::new(Shared::new(Store::new(stage.folder.files(), false)));
    // The settings are put together once, for the first.
    assert!(!clients.find("text size".into()).unwrap().is_empty());
    for words in ["text size", "make everything bigger and darker", "a", "zzzz"] {
        let one = || {
            let start = Instant::now();
            let _ = clients.find(words.into());
            start.elapsed()
        };
        let fastest = (0..20).map(|_| one()).min().unwrap();
        assert!(fastest <= Duration::from_millis(20), "{words}: {fastest:?}");
    }
}

/// Two questions for one change teach a person to press through the first.
#[test]
fn a_setting_of_the_computer_has_the_trusted_prompt_and_no_card() {
    let mut stage = Stage::new();
    let keyboard = stage.folder.files().computer.keyboard;
    let call = stage.set_for_everyone(&[("keyboard.layout", "de"), ("time.automatic", "on")]);
    let plan = AdministratorPlan::setting("keyboard.layout", "de");
    let plan = plan.and_setting("time.automatic", "true");
    let asked = AdministratorQuestion::Plan { plan, client: Some("Test".into()) };
    assert_eq!(stage.app.administrator_question(), Some(asked));
    assert!(!call.is_done());
    // authd has done the first by the time that the answer comes, and the
    // second a moment later.
    write(&keyboard, &keymap::setting_text("de"));
    stage.app.answer_plan(Ok(()));
    assert!(call.result().is_ok(), "{}", call.result().text());
    assert_eq!(stage.app.administrator_question(), None);
    assert_eq!(stage.app.cards(), []);
    let layout = stage.app.mcp_call("settings.get", json!({ "settings": ["keyboard.layout"] }));
    stage.app.answer_card(Says::Allow);
    stage.app.settle();
    assert_eq!(layout.result().structured().unwrap()[0]["now"], "de");
    assert_eq!(
        stage.of_computer(),
        [("keyboard.layout", "us", "de"), ("time.automatic", "false", "true")]
            .map(|(key, from, to)| (key.to_owned(), from.to_owned(), to.to_owned()))
    );
}

/// By the time that the command runs, the computer is as the client asked.
#[test]
fn what_an_administrator_did_for_a_client_is_no_refusal_and_is_in_the_list() {
    let mut stage = Stage::new();
    let session = stage.folder.files().computer.session_settings;
    for (from, to) in [("off", "7200"), ("7200", "900")] {
        let call = stage.set_for_everyone(&[("power.sleep", to)]);
        write(&session, &format!("sleep = {to}\n"));
        stage.app.answer_plan(Ok(()));
        stage.app.settle();
        assert!(call.result().is_ok(), "{}", call.result().text());
        let last = ("power.sleep".to_owned(), from.to_owned(), to.to_owned());
        assert_eq!(stage.of_computer().last(), Some(&last));
    }
    let who = stage.lately().notes().last().unwrap().who.clone();
    assert!(matches!(who, Who::Client { name, .. } if name == "Test"));
    let same = stage.refused(FOR_EVERYONE, of(&[("power.sleep", "900")]));
    assert_eq!(same, "That is what it is.");
}

#[test]
fn a_no_at_the_trusted_prompt_is_a_refusal_like_that_of_a_card() {
    let mut stage = Stage::new();
    for (answer, heard) in [
        (NotAdministered::Canceled, "The person declined."),
        (NotAdministered::NotAdministrator, "Only an administrator can change this."),
    ] {
        let call = stage.set_for_everyone(&[("power.sleep", "900")]);
        stage.app.answer_plan(Err(answer));
        assert_eq!(call.result().text(), heard);
    }
    assert_eq!(stage.app.cards(), []);
}

/// A client that takes the one action for the other is led to the right one,
/// and nobody is asked meanwhile.
#[test]
fn each_action_names_the_other_for_a_setting_that_is_not_its_own() {
    let mut stage = Stage::new();
    let one = stage.refused(FOR_EVERYONE, of(&[("power.sleep", "off"), ("taskbar.size", "48")]));
    assert_eq!(one, "taskbar.size is this person's alone: set it with settings.set.");
    let whole = stage.refused("settings.set", of(&[("taskbar.size", "48"), ("time.zone", "UTC")]));
    let says = "time.zone is for everyone on this computer: set it with settings.set-for-everyone.";
    assert_eq!(whole, says);
    assert_eq!(stage.app.administrator_question(), None);
    let found = stage.told("settings.find", json!({ "words": "sleep plugged in" }));
    let sleep = found.as_array().unwrap().iter().find(|its| its["setting"] == "power.sleep");
    let sleep = sleep.unwrap_or_else(|| panic!("{found}"));
    assert_eq!(sleep["may"], "change-for-everyone");
    assert_eq!(
        (&sleep["takes"], &sleep["now"]),
        (&json!("off, or 1 to 86400 seconds"), &json!("off"))
    );
}

/// A person types a password for no plan that the system then refuses.
#[test]
fn what_the_computer_does_not_have_or_take_is_refused_before_anybody_is_asked() {
    let system = r#"{"fixed": ["taskbar.edge"], "taskbar": {"edge": "left"}}"#;
    let mut stage = Stage::with("", system);
    for (settings, why) in [
        (vec![("time.zone", "Europe/Nowhere")], "time.zone takes one of these: a time zone, "),
        (vec![("time.zone", "../passwd")], "time.zone takes one of these: "),
        (vec![("keyboard.layout", "klingon")], "keyboard.layout takes one of these: us, "),
        (vec![("power.sleep", "0900")], "power.sleep takes one of these: off, or 1 to "),
        (vec![("copies.daily", "367")], "copies.daily takes one of these: 0 to 366."),
        (vec![("power.sleep", "off")], "That is what it is."),
        (vec![("power.sleep", "60"), ("power.sleep", "off")], "power.sleep is there twice."),
        // There is no lid here to close.
        (vec![("power.lid-close", "nothing")], NONE),
        // A manager's word is the same for both actions, and says no more.
        (vec![("taskbar.edge", "top")], "This cannot be changed here."),
        (vec![], "Give from 1 to 4 settings in one call."),
        (vec![("power.sleep", "60"); 5], "Give from 1 to 4 settings in one call."),
    ] {
        let why_not = stage.refused(FOR_EVERYONE, of(&settings));
        assert!(why_not.starts_with(why), "{settings:?}: {why_not}");
    }
    assert_eq!(stage.app.administrator_question(), None);
}

/// What a client has to ask for before it hears it, it cannot find out by
/// setting it and hearing that it is so.
#[test]
fn a_client_does_not_learn_what_an_aid_is_by_trying_to_set_it() {
    let mut stage = Stage::new();
    let call = stage.set(&[("magnifier.on", "off")]);
    let card = stage.app.card().expect("the person is asked");
    assert!(card.text.contains("off to off"), "{}", card.text);
    assert!(!call.is_done());
}
