// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page AI assistants, with an actions(1) that the test plays: what it
//! shows of the clients, what each press has actionsd do, and that nothing but
//! a press lets a client do more.

use actions::page::Act;
use settings_file::lately::{Who, note};

use super::*;
use crate::ai::{Ai, settings};

/// Noon of the test's day, in seconds since 1970.
pub(super) const NOON: u64 = 1_797_076_800;

/// actions(1) as the page runs it: it tells the page in the file `page`, and
/// again when that is another, prints the file `log`, and notes what it is to
/// do in the file `done`.
pub(super) struct Service(PathBuf);

impl Service {
    pub(super) fn on(folder: &Folder, page: &Value) -> Service {
        let service = Service(folder.path().join("service"));
        fs::create_dir_all(&service.0).unwrap();
        service.tells(page);
        let script = r#"cd SERVICE
case "$1 $2" in
"page ") last=; while :; do
  now=$(cat page); [ "$now" = "$last" ] || printf '%s\n' "$now"; last=$now; sleep 0.05
done ;;
"page log") cat log ;;
*) [ -e refuses ] && { cat refuses >&2; exit 1; }; printf '%s\n' "$2" >> done ;;
esac"#;
        let script = script.replace("SERVICE", service.0.to_str().unwrap());
        program(&folder.files().computer.actions, &script);
        service
    }

    /// The page is this from now on: what is said of all, and the clients.
    fn tells(&self, page: &Value) {
        let clients = page["clients"].as_array().unwrap();
        let mut lines = vec![json!({
            "say": "page", "stopped": page["stopped"] == true,
            "asks_each": page["asks_each"] == true, "clients": clients.len(),
        })];
        if let Some(not_kept) = page.get("not_kept") {
            lines[0]["not_kept"] = not_kept.clone();
        }
        for client in clients {
            let mut line = client.clone();
            line["say"] = "client".into();
            lines.push(line);
        }
        let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
        fs::write(self.0.join("new"), lines.join("\n")).unwrap();
        fs::rename(self.0.join("new"), self.0.join("page")).unwrap();
    }

    /// What it was to do so far.
    fn done(&self) -> Vec<Act> {
        let done = fs::read_to_string(self.0.join("done")).unwrap_or_default();
        done.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

fn app_of(id: &str, name: &str, classes: &Value) -> Value {
    json!({"id": id, "name": name, "since": NOON - 90_000, "used": NOON - 60, "classes": classes})
}

fn did(at: u64, app: (&str, &str), title: &str, answer: &str) -> Value {
    json!({
        "at": at, "app": app.0, "name": app.1, "action": "a.b", "title": title,
        "answer": answer, "ran": answer != "not-allowed",
    })
}

const SETTINGS: (&str, &str) = ("org.dukovo.settings", "Settings");
const DESKTOP: (&str, &str) = ("org.dukovo.desktop", "The desktop");
const ATLAS: (&str, &str) = ("org.dukovo.atlas", "Atlas");

/// The client of the drawing, with its four apps, and an app's plug-in.
pub(super) fn as_drawn() -> Value {
    let of_settings = json!([
        {"class": "looks", "titles": ["Look a setting up"], "count": 3},
        {"class": "changes", "titles": ["Change a setting"], "count": 1,
         "loosened": {"count": 1, "since": NOON - 3600,
                      "until": {"is": "locks", "at": NOON + 39_600}}},
        {"class": "always-asked", "titles": ["Change the computer"], "count": 1},
    ]);
    let of_atlas = json!([
        {"class": "looks", "titles": ["Show a file"], "count": 1},
        {"class": "reads", "titles": ["Find files", "Tell about files"], "count": 2},
        {"class": "changes", "titles": ["Copy", "Move", "Rename", "Pack", "Make a folder"],
         "count": 7, "loosened": {"count": 2, "since": NOON - 200_000,
                                  "until": {"is": "client-ends"}}},
    ]);
    let first = json!({
        "key": "0f", "name": "Terminal’s client", "kind": {"is": "program"}, "works": "Settings",
        "today": 31, "used": NOON - 60,
        "apps": [
            app_of(DESKTOP.0, DESKTOP.1, &json!([{"class": "looks", "titles": [], "count": 1}])),
            app_of(SETTINGS.0, SETTINGS.1, &of_settings),
            app_of(ATLAS.0, ATLAS.1, &of_atlas),
            app_of("org.dukovo.backups", "Backups", &json!([])),
        ],
        "done": [
            did(NOON - 540, SETTINGS, "Change a setting", "yes"),
            did(NOON - 600, DESKTOP, "The windows’ titles", "yes"),
            did(NOON - 660, SETTINGS, "Turn the firewall off", "not-allowed"),
        ],
    });
    let plugin = json!({
        "key": "1e", "name": "Editor’s assistant",
        "kind": {"is": "plugin", "id": "org.example.editor", "app": "Editor"},
        "today": 0, "used": NOON - 10 * 86_400,
        "apps": [app_of(ATLAS.0, ATLAS.1, &of_atlas)],
        "done": [did(NOON - 10 * 86_400, ATLAS, "Find files", "no")],
    });
    json!({"clients": [first, plugin]})
}

/// The window on the page as `page` has it, with a change that the first client
/// made to the taskbar.
fn on_assistants(page: &Value) -> (Stage, Service) {
    let folder = Folder::with(r#"{"taskbar": {"size": 48}}"#, "");
    let client = Who::Client { key: "0f".into(), name: "Terminal’s client".into(), call: None };
    let after = fs::read_to_string(&folder.files().desktop.1).unwrap();
    note(folder.path(), "desktop.json", &client, NOON - 542, Some("{}"), &after).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../launchers");
    let to = folder.files().launchers.1;
    fs::create_dir_all(to.join("icons")).unwrap();
    for name in ["settings", "desktop", "atlas"] {
        for file in [format!("{name}.toml"), format!("icons/{name}.svg")] {
            fs::copy(from.join(&file), to.join(&file)).unwrap();
        }
    }
    let service = Service::on(&folder, page);
    let mut stage = Stage::opened(folder);
    stage.go("AI assistants");
    stage.until(|app| !app.has(Role::Label, "Asking what AI clients may do…"));
    (stage, service)
}

/// Every look that the page is drawn in, but for the first.
fn looks() -> Variants {
    Variants::one(Scheme::Light, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft))
        .as_checksums()
}

#[test]
fn the_page_is_as_the_drawing_has_it() {
    let (mut stage, _service) = on_assistants(&as_drawn());
    stage.app.resize(1040, 860);
    stage.app.settle();
    stage.app.snapshot("ai-assistants");
    stage.app.check_accessibility();
    let said = stage.app.names(Role::Label);
    for words in ["31 actions today", "last used Dec 2", "cannot be loosened", "you said yes"] {
        assert!(said.iter().any(|label| label == words), "{words}: {said:?}");
    }
    stage.app.snapshot_in("ai-assistants-looks", looks());
    stage.app.resize(600, 860);
    stage.app.settle();
    stage.app.snapshot_in("ai-assistants-narrow", FURTHER);
    stage.app.resize(1120, 2200);
    stage.app.settle();
    let large = Variants::one(Scheme::Dark, 200, Direction::LeftToRight).as_checksums();
    stage.app.snapshot_in("ai-assistants-large", large);
}

#[test]
fn a_press_stops_takes_back_and_has_a_client_ask_again() {
    let (mut stage, service) = on_assistants(&as_drawn());
    stage.app.resize(1040, 860);
    stage.app.settle();
    let client = || "0f".to_owned();
    let mut wanted = Vec::new();
    let mut does = |stage: &mut Stage, act: Act| {
        wanted.push(act);
        stage.until(|_| service.done().len() == wanted.len());
        assert_eq!(service.done(), wanted);
    };
    stage.app.click(Role::Button, "Stop Terminal’s client");
    does(&mut stage, Act::Stop { client: client() });
    stage.app.click(Role::Button, "Stop all AI clients");
    does(&mut stage, Act::StopAll);
    // Taking back asks first, and Escape does nothing.
    stage.app.click(Role::Button, "Take back what Terminal’s client may do");
    stage.app.settle();
    stage.app.snapshot("ai-assistants-take-back");
    stage.app.check_accessibility();
    stage.app.press("Escape");
    stage.app.settle();
    stage.app.click(Role::Button, "Take back what Terminal’s client may do");
    stage.app.settle();
    stage.app.click(Role::Button, "Only in Settings");
    does(&mut stage, Act::TakeBack { client: client(), app: Some(SETTINGS.0.into()) });
    stage.app.click(Role::Button, "Take back what Terminal’s client may do");
    stage.app.settle();
    stage.app.click(Role::Button, "Take it all back");
    does(&mut stage, Act::TakeBack { client: client(), app: None });
    let choice = "Change how things look and move, for Terminal’s client";
    stage.app.click(Role::ComboBox, choice);
    stage.app.settle();
    stage.app.click(Role::ListItem, "Asks each time");
    let (app, class) = (SETTINGS.0.to_owned(), actions::page::Class::Changes);
    does(&mut stage, Act::AskAgain { client: client(), app, class });
    stage.app.click(Role::CheckBox, "Ask about every change, also those I loosened");
    does(&mut stage, Act::AskEach);
}

#[test]
fn what_lets_a_client_do_more_goes_with_the_press_and_says_why_it_was_refused() {
    let mut page = as_drawn();
    page["asks_each"] = true.into();
    let (mut stage, service) = on_assistants(&page);
    stage.app.resize(1040, 860);
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Label, "You have AI clients ask about every change");
    stage.app.click(Role::CheckBox, "Ask about every change, also those I loosened");
    stage.until(|_| service.done().len() == 1);
    // A test's window has 0 for the number of the press.
    assert_eq!(service.done(), [Act::AskAsLoosened { press: 0 }]);
    fs::write(service.0.join("refuses"), "the desktop saw no press of yours for it\n").unwrap();
    stage.app.click(Role::CheckBox, "Ask about every change, also those I loosened");
    stage.until(|app| app.names(Role::Status).iter().any(|said| said.contains("saw no press")));
    let each = stage.app.find(Role::CheckBox, "Ask about every change, also those I loosened");
    assert!(each.is_checked(), "it shows what holds, and not what was pressed");
}

#[test]
fn the_page_has_what_the_chosen_client_may_do_and_did() {
    let (mut stage, service) = on_assistants(&as_drawn());
    stage.app.resize(1040, 860);
    stage.app.settle();
    // It begins at the app that the client works in.
    stage.app.expect(Role::Heading, "Terminal’s client in Settings");
    // The arrows go through the list, and Enter chooses.
    stage.app.find(Role::Button, "What Terminal’s client may do").perform(Action::Focus);
    stage.app.press("Down");
    stage.app.press("Enter");
    stage.app.settle();
    stage.app.expect(Role::Heading, "Editor’s assistant in Atlas");
    let _ = stage.app.find_containing(Role::Group, "Copy, Move, Rename, Pack, and 3 more");
    stage.app.expect_none(Role::Button, "Start it in a box...");
    stage.app.press("Up");
    stage.app.press("Enter");
    stage.app.settle();
    stage.app.click(Role::ComboBox, "The app");
    stage.app.settle();
    stage.app.click(Role::ListItem, "Atlas");
    stage.app.settle();
    stage.app.expect(Role::Heading, "Terminal’s client in Atlas");
    let _ = stage.app.find_containing(Role::Label, "2 of 7, since Dec 10, until it ends");
    // One that is gone has a sentence and no empty box.
    stage.app.click(Role::ComboBox, "The app");
    stage.app.settle();
    stage.app.click(Role::ListItem, "Backups");
    stage.app.settle();
    stage.app.expect(Role::Label, "Backups offers AI clients nothing now.");
    // What it changed goes back from here, by the notes of Changed lately.
    stage.app.click(Role::Link, "Put back Size");
    stage.app.settle();
    assert_eq!(stage.folder.has(Key::Desktop("taskbar.size")), None);
    // The page follows what the service says.
    let mut page = as_drawn();
    page["clients"].as_array_mut().unwrap().remove(0);
    service.tells(&page);
    stage.until(|app| app.has(Role::Heading, "Editor’s assistant in Atlas"));
}

/// Else a press on "Not again" would be for whoever did something as the person
/// pressed.
#[test]
fn what_shows_stays_as_clients_go_on_doing_things() {
    let (mut stage, service) = on_assistants(&as_drawn());
    stage.app.expect(Role::Heading, "Terminal’s client in Settings");
    let mut page = as_drawn();
    page["clients"][0]["works"] = "Atlas".into();
    page["clients"][1]["today"] = 7.into();
    page["clients"].as_array_mut().unwrap().reverse();
    service.tells(&page);
    stage.until(|app| app.has(Role::Label, "7 actions today"));
    stage.app.expect(Role::Heading, "Terminal’s client in Settings");
}

#[test]
fn the_page_asks_anew_when_the_person_comes_back_to_it() {
    let (mut stage, service) = on_assistants(&as_drawn());
    stage.go("Permissions");
    let mut page = as_drawn();
    page["clients"].as_array_mut().unwrap().remove(0);
    service.tells(&page);
    stage.go("AI assistants");
    stage.until(|app| app.has(Role::Heading, "Editor’s assistant in Atlas"));
}

#[test]
fn the_whole_log_shows_the_last_first_and_goes_away_again() {
    let (mut stage, service) = on_assistants(&as_drawn());
    let lines = (0..5).map(|at| {
        let mut line = did(NOON - 1000 + at, ATLAS, &format!("Command {at}"), "yes");
        line["say"] = "did".into();
        line.to_string()
    });
    fs::write(service.0.join("log"), lines.collect::<Vec<_>>().join("\n") + "\n").unwrap();
    stage.app.resize(1040, 860);
    stage.app.settle();
    stage.app.click(Role::Link, "The whole log");
    stage.until(|app| app.has(Role::Label, "Command 4"));
    stage.app.settle();
    stage.app.click(Role::Link, "Only the last");
    stage.app.settle();
    stage.app.expect_none(Role::Label, "Command 4");
}

#[test]
fn calls_that_the_log_only_counted_are_one_line_with_their_number() {
    let (mut stage, service) = on_assistants(&as_drawn());
    let mut counted = did(NOON - 900, ATLAS, "", "yes");
    (counted["say"], counted["more"]) = ("did".into(), 150.into());
    let mut named = did(NOON - 1000, ATLAS, "Find files", "yes");
    named["say"] = "did".into();
    fs::write(service.0.join("log"), format!("{named}\n{counted}\n")).unwrap();
    stage.app.resize(1040, 860);
    stage.app.settle();
    stage.app.click(Role::Link, "The whole log");
    stage.until(|app| app.has(Role::Label, "150 more things that changed nothing"));
    stage.app.expect(Role::Label, "Find files");
}

#[test]
fn what_was_taken_back_and_is_not_on_the_disk_is_said_until_it_is() {
    let mut page = as_drawn();
    page["not_kept"] = json!(["Terminal’s client", "Editor’s assistant"]);
    let (mut stage, service) = on_assistants(&page);
    let says = "If the desktop starts again before it does, it may be done again";
    let bars = |app: &mut TestApp| {
        let bars = app.names(Role::Status).into_iter();
        bars.filter(|bar| bar.contains(says)).collect::<Vec<_>>()
    };
    let bar = bars(&mut stage.app).pop().unwrap();
    assert!(bar.contains("Terminal’s client") && bar.contains("Editor’s assistant"), "{bar}");
    service.tells(&as_drawn());
    stage.until(|app| bars(app).is_empty());
}

#[test]
fn a_client_outside_a_box_has_the_command_for_one_to_copy_and_no_promise() {
    let (mut stage, _service) = on_assistants(&as_drawn());
    stage.app.resize(1040, 860);
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Label, "runs outside a box: it can reach all");
    stage.app.click(Role::Button, "Start it in a box...");
    stage.app.settle();
    stage.app.snapshot_in("ai-assistants-box", FURTHER);
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "Copy the command");
    stage.app.settle();
    let copied = stage.app.clipboard().unwrap();
    assert_eq!(copied, ClipboardData::text("actions box --folder ~/Code agent"));
    stage.app.click(Role::Button, "More about boxes");
    let opened = stage.app.opened_links().last().unwrap().url().as_str().to_owned();
    assert_eq!(opened, "manual://help/run-an-ai-assistant-in-a-box");
}

#[test]
fn why_says_what_no_client_may_ever_do() {
    let (mut stage, _service) = on_assistants(&as_drawn());
    stage.app.resize(1040, 860);
    stage.app.settle();
    stage.app.click(Role::Link, "Why");
    stage.app.settle();
    stage.app.expect(Role::Heading, "What no AI client may ever do");
    stage.app.snapshot("ai-assistants-why");
    stage.app.check_accessibility();
}

#[test]
fn without_a_client_the_page_says_how_to_connect_one_and_shows_no_empty_box() {
    let (mut stage, service) = on_assistants(&json!({"clients": []}));
    stage.app.expect(Role::Heading, "No AI assistant uses your apps");
    stage.app.expect_none(Role::Heading, "Clients");
    stage.app.expect_none(Role::Button, "Stop all AI clients");
    stage.app.snapshot_in("ai-assistants-none", FURTHER);
    stage.app.check_accessibility();
    stage.app.click(Role::Button, "How to connect one");
    let opened = stage.app.opened_links().last().unwrap().url().as_str().to_owned();
    assert_eq!(opened, "manual://help/connect-an-ai-assistant");
    let mut page = as_drawn();
    page["stopped"] = true.into();
    // actionsd ended what it did.
    page["clients"][0].as_object_mut().unwrap().remove("works");
    service.tells(&page);
    stage.until(|app| app.has(Role::Heading, "Clients"));
    stage.app.resize(1040, 860);
    stage.app.settle();
    // One that is stopped needs no Stop.
    stage.app.expect_none(Role::Button, "Stop all AI clients");
    stage.app.snapshot_in("ai-assistants-stopped", FURTHER);
}

#[test]
fn a_client_with_a_long_name_and_twelve_apps_keeps_its_buttons_in_the_window() {
    let mut page = as_drawn();
    let client = &mut page["clients"][0];
    client["name"] = "The assistant that runs in the terminal of the study upstairs".into();
    let apps = client["apps"].as_array_mut().unwrap();
    for at in 0..8 {
        let name = format!("An app with a rather long name {at}");
        apps.push(app_of(&format!("org.example.app{at}"), &name, &json!([])));
    }
    let (mut stage, _service) = on_assistants(&page);
    stage.app.resize(1040, 860);
    stage.app.settle();
    let _ = stage.app.find_containing(Role::Label, "and 8 more");
    stage.app.snapshot_in("ai-assistants-long", FURTHER);
    stage.app.resize(600, 860);
    stage.app.settle();
    let name =
        "Take back what The assistant that runs in the terminal of the study upstairs may do";
    let [x, _, width, _] = stage.app.find(Role::Button, name).place().unwrap();
    assert!(x + width <= 600, "{x} + {width}");
}

#[test]
fn a_service_that_does_not_answer_says_why_until_it_does() {
    let folder = Folder::with("", "");
    let actions = folder.files().computer.actions;
    program(&actions, "echo 'actions: there is no service for AI clients' >&2; exit 1");
    let mut stage = Stage::opened(folder);
    stage.go("AI assistants");
    stage.until(|app| {
        app.names(Role::Alert).iter().any(|said| said.contains("there is no service"))
    });
    let _service = Service::on(&stage.folder, &as_drawn());
    let since = Instant::now();
    while !stage.app.has(Role::Heading, "Clients") {
        assert!(since.elapsed() < Duration::from_secs(20), "it is not asked again");
        stage.app.advance(Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(5));
        stage.app.settle();
    }
}

#[test]
fn no_ai_client_is_offered_anything_of_the_page() {
    let page = PAGES.iter().find(|page| page.id == "ai-assistants").expect("the page");
    let its = (page.rows)().iter().flat_map(|row| row.settings(page.id)).collect::<Vec<_>>();
    assert!(its.iter().all(|its| its.ai == Ai::Never), "{its:?}");
    assert!(settings().iter().all(|its| its.page != "ai-assistants" || its.ai == Ai::Never));
}
