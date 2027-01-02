// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::{BufRead, BufReader, Read, Write};

use launchers::permitted::When;

use super::*;
use crate::bundled::runs::tests::run_that_asks;
use crate::bundled::{develop, serve};
use crate::bundles::developed::testing::{self, App as Folder, key, own_uid};
use crate::bundles::protocol::Started;

const NOTES: &str = "org.example.notes.dev";
const TEA: &str = "org.example.tea.dev";
const DAY: u64 = 24 * 60 * 60;

/// What the manifests of the tests ask for.
const ASKS: &str = r#",
  "permissions": {
    "files.folder": { "need": "required", "folders": { "documents": "read-write" },
                      "why": "To keep your notes." },
    "network.outbound": { "need": "optional", "why": "To send them." },
    "network.local": { "need": "optional", "why": "To find a printer." },
    "display": { "need": "required" },
    "input.control": { "need": "optional", "why": "To help you from afar." },
    "admin.logs": { "need": "optional", "why": "To read them." }
  }"#;

fn manifest(id: &str) -> String {
    let its = testing::manifest(ASKS).replace("\"manifest_version\": 1", "\"manifest_version\": 2");
    its.replace("org.example.notes", id.trim_end_matches(".dev"))
}

/// A computer whose person runs the app `id` from its folder, which goes with
/// what this gives.
fn with_apps(ids: &[&str]) -> (Shared, Vec<Folder>) {
    let shared = Shared::empty();
    shared.lock().set_developer_key(own_uid(), key(1).public());
    let folder = |id: &&str| {
        let folder = Folder::with("permitted", &key(1), &manifest(id));
        assert_eq!(develop::tests::runs_from(&shared, &folder).unwrap().id, *id);
        folder
    };
    let folders = ids.iter().map(folder).collect();
    (shared, folders)
}

/// The person said so of `permission` of the app `id`, two days ago.
fn says(shared: &Shared, id: &str, permission: &str, said: Said) {
    let words = words_of(permission);
    let given = if said == Said::Allow { words.clone() } else { Vec::new() };
    let since = now() - 2 * DAY;
    let grant = Grant { permission: permission.into(), said, since, given, asked: words };
    record(shared, own_uid(), id, key(1).public(), grant).unwrap();
}

fn words_of(permission: &str) -> Vec<String> {
    if permission == "files.folder" { vec!["documents=read-write".into()] } else { Vec::new() }
}

fn permission_of(shared: &Shared, id: &str, permission: &str) -> Permission {
    let all = collect(shared, own_uid(), &mut Manifests::default());
    let app = all.apps.into_iter().find(|app| app.id == id).unwrap();
    app.permissions.into_iter().find(|its| its.name == permission).unwrap()
}

fn stands(shared: &Shared, permission: &str) -> Stands {
    permission_of(shared, NOTES, permission).stands
}

/// The person gives [`NOTES`] `permission` back in Settings. The window server
/// saw them press or not.
fn give_back(shared: &Shared, permission: &str, pressed: bool) -> Result<String, String> {
    let words = words_of(permission);
    let give = Give { id: NOTES.into(), permission: permission.into(), words, serial: 31 };
    given(shared, own_uid(), &give, || pressed.then_some(()).ok_or_else(|| "no press".into()))
}

fn take_back(shared: &Shared, permission: &str, when: When, id: Option<&str>) -> String {
    let take = Take { permission: permission.into(), when, id: id.map(Into::into) };
    taken(shared, own_uid(), &take).unwrap()
}

/// What bundled said to the runner of an app since the last look.
fn heard(mut runner: &UnixStream) -> String {
    runner.set_nonblocking(true).unwrap();
    let mut said = [0; 256];
    let read = runner.read(&mut said).unwrap_or(0);
    String::from_utf8_lossy(&said[..read]).into_owned()
}

#[test]
fn only_settings_is_told_what_the_apps_may_do_and_changes_it() {
    let (shared, _folder) = with_apps(&[NOTES]);
    says(&shared, NOTES, "network.outbound", Said::Never);
    for request in [
        "app-permissions",
        "app-permissions\tfollow",
        "give-permission\torg.example.notes.dev\tnetwork.outbound\t-\t31",
        "take-permission\tfiles.folder\tnow\torg.example.notes.dev",
        "take-permission\tfiles.folder\tcloses\t-",
        "take-back-idle\toff\t31",
    ] {
        let (mut asks, ours) = UnixStream::pair().unwrap();
        asks.write_all(format!("{request}\n").as_bytes()).unwrap();
        assert!(serve(&shared, ours, own_uid()).is_none(), "{request}");
        let mut said = String::new();
        BufReader::new(asks).read_line(&mut said).unwrap();
        assert!(said.starts_with("error only Settings"), "{request}: {said}");
    }
    assert_eq!(stands(&shared, "network.outbound"), Stands::Refused);
    assert!(shared.uses.of(own_uid()).takes_back_idle());
}

#[test]
fn what_only_a_service_keeps_shows_once_the_person_said_something_of_it() {
    // Its command runs with your access, so the folder is for its service.
    let manifest = manifest::bundle::from_json(
        r#"{"manifest_version": 2, "id": "org.example.web", "name": "Web",
            "summary": "Serves pages", "version": "1.0", "publisher": {"name": "Example"},
            "license": "MIT", "requires_os": "1.0", "architectures": ["x86_64"],
            "programs": {"web": {"path": {"x86_64": "bin/web"}}},
            "commands": [{"name": "web", "program": "web", "runs_with": "your-access"}],
            "permissions": {
              "files.shared": {"need": "required", "folders": {"www": "read"}},
              "network.outbound": {"need": "optional"}}}"#,
    )
    .unwrap();
    let asks = Asks::of("", &manifest);
    let names = |said: &[Grant]| -> Vec<String> {
        let app = app("org.example.web", &asks, said, &[], None);
        app.permissions.into_iter().map(|its| its.name).collect()
    };
    assert_eq!(names(&[]), ["network.outbound", "runs-with-your-access"]);
    let (permission, words) = ("files.shared".into(), vec!["www=read".to_owned()]);
    let said =
        Grant { permission, said: Said::Allow, since: 1, given: words.clone(), asked: words };
    assert!(names(&[said]).contains(&"files.shared".to_owned()));
}

#[test]
fn each_permission_is_told_with_where_it_stands_and_since_when() {
    let (shared, _folder) = with_apps(&[NOTES]);
    let its = |name: &str| permission_of(&shared, NOTES, name);
    assert_eq!(its("files.folder").stands, Stands::NotAsked);
    assert_eq!(its("files.folder").why.as_deref(), Some("To keep your notes."));
    assert_eq!(its("files.folder").words, ["documents=read-write"]);
    assert_eq!(its("network.outbound").stands, Stands::Installed);
    says(&shared, NOTES, "files.folder", Said::Allow);
    says(&shared, NOTES, "network.outbound", Said::Never);
    let (files, internet) = (its("files.folder"), its("network.outbound"));
    assert_eq!((files.stands, internet.stands), (Stands::Allowed, Stands::Refused));
    for its in [&files, &internet] {
        assert_eq!(its.since, day(now() - 2 * DAY));
        assert!(!its.closes && !its.keeps && its.fixed.is_none(), "nothing runs");
    }
    let all = collect(&shared, own_uid(), &mut Manifests::default());
    let names: Vec<&str> = all.apps[0].permissions.iter().map(|its| &*its.name).collect();
    // In the order of the list, and without what no app has.
    assert_eq!(
        names,
        ["files.folder", "network.outbound", "network.local", "display", "input.control"]
    );
    assert_eq!((all.apps[0].runs, &all.apps[0].opened), (false, &None));
}

#[test]
fn a_use_and_an_opening_are_told_with_their_day_and_no_more() {
    let (shared, _folder) = with_apps(&[NOTES]);
    let asks = [Kind::InputControl];
    let _runner = run_that_asks(&shared, own_uid(), NOTES, Started::Launched, &asks);
    at_use::opened(&shared, own_uid(), NOTES, Started::Launched);
    at_use::used(&shared, own_uid(), NOTES, Kind::InputControl);
    let app = collect(&shared, own_uid(), &mut Manifests::default()).apps.remove(0);
    let today = day(now()).unwrap();
    assert_eq!((app.runs, app.opened.as_deref()), (true, Some(&*today)));
    let used =
        |name: &str| app.permissions.iter().find(|its| its.name == name).unwrap().used.clone();
    assert_eq!(used("input.control"), Some(today));
    // Nothing counts what the sandbox lets it do, so nothing is claimed.
    assert_eq!(used("network.outbound"), None);
}

#[test]
fn what_was_refused_is_given_back_by_the_persons_press_and_by_nothing_else() {
    let (shared, _folder) = with_apps(&[NOTES]);
    for (permission, then) in [
        ("files.folder", Stands::Allowed),
        ("network.outbound", Stands::Allowed),
        // Nobody gives this one for good: the app may ask again.
        ("input.control", Stands::NotAsked),
    ] {
        says(&shared, NOTES, permission, Said::Never);
        assert_eq!(give_back(&shared, permission, false), Err("no press".into()));
        assert_eq!(stands(&shared, permission), Stands::Refused, "{permission}");
        give_back(&shared, permission, true).unwrap();
        assert_eq!(stands(&shared, permission), then, "{permission}");
    }
    assert_eq!(permission_of(&shared, NOTES, "files.folder").words, ["documents=read-write"]);
}

#[test]
fn what_nobody_was_asked_and_what_the_person_did_not_see_is_not_given_and_spends_no_press() {
    let (shared, _folder) = with_apps(&[NOTES]);
    let give = |permission: &str, words: &[&str]| {
        let words = words.iter().map(|word| (*word).to_owned()).collect();
        let give = Give { id: NOTES.into(), permission: permission.into(), words, serial: 31 };
        given(&shared, own_uid(), &give, || panic!("the press is spent")).unwrap_err()
    };
    let why = give("network.local", &[]);
    assert!(why.contains("was not refused"), "{why}");
    assert!(give("network.outbound", &[]).contains("was not refused"), "it has it");
    says(&shared, NOTES, "files.folder", Said::Never);
    // An update asks to change the folder too, and the page still said "read".
    assert!(give("files.folder", &["documents=read"]).contains("since an update"));
    assert!(give("memory.jit", &[]).contains("does not ask for"));
    assert!(give("admin.logs", &[]).contains("administrator"));
    assert_eq!(stands(&shared, "files.folder"), Stands::Refused);
}

#[test]
fn an_app_that_runs_closes_at_once_or_keeps_what_it_has_until_it_closes() {
    let (shared, _folder) = with_apps(&[NOTES]);
    let runs = || run_that_asks(&shared, own_uid(), NOTES, Started::Launched, &[]);
    let runner = runs();
    let its = || permission_of(&shared, NOTES, "network.outbound");
    assert!(its().closes && !its().keeps);
    let said = take_back(&shared, "network.outbound", When::AsItCloses, Some(NOTES));
    assert!(said.contains("until it closes"), "{said}");
    assert_eq!(heard(&runner), "", "it goes on");
    assert_eq!((its().stands, its().keeps, its().closes), (Stands::Refused, true, false));
    // "Close now" after that ends it.
    take_back(&shared, "network.outbound", When::Now, Some(NOTES));
    assert_eq!(heard(&runner), "revoked\tnetwork.outbound\n");
    drop(runner);
    let runner = runs();
    assert!(!its().keeps, "the next run never had it");
    take_back(&shared, "network.outbound", When::AsItCloses, Some(NOTES));
    assert!(!its().keeps, "nor by taking it back again");
    drop(runner);
    // What is given back while it still has it is as if nothing had been.
    give_back(&shared, "network.outbound", true).unwrap();
    let _runner = runs();
    take_back(&shared, "network.outbound", When::AsItCloses, Some(NOTES));
    give_back(&shared, "network.outbound", true).unwrap();
    assert_eq!((its().stands, its().keeps, its().closes), (Stands::Allowed, false, true));
}

#[test]
fn what_is_asked_while_an_app_runs_ends_at_once_and_closes_nothing() {
    let (shared, _folder) = with_apps(&[NOTES]);
    let asks = [Kind::InputControl];
    let mut runner = run_that_asks(&shared, own_uid(), NOTES, Started::Launched, &asks);
    runner.write_all(crate::bundles::protocol::started_line(71).as_bytes()).unwrap();
    let its = || permission_of(&shared, NOTES, "input.control");
    let once = |given| {
        runs::running(&shared, own_uid());
        runs::say_here(&shared, own_uid(), 71, (Kind::InputControl, given));
    };
    once(true);
    assert_eq!((its().stands, its().closes), (Stands::Once, false));
    for when in [When::Now, When::AsItCloses] {
        once(true);
        take_back(&shared, "input.control", when, Some(NOTES));
        assert_eq!((its().stands, its().keeps), (Stands::Refused, false), "{when:?}");
        give_back(&shared, "input.control", true).unwrap();
    }
    // A no for this run alone is one to take back too.
    once(false);
    assert_eq!((its().stands, its().since), (Stands::Refused, None));
    give_back(&shared, "input.control", true).unwrap();
    assert_eq!(its().stands, Stands::NotAsked);
    assert_eq!(heard(&runner), "");
}

#[test]
fn a_permission_is_taken_from_each_app_that_has_it_and_from_no_other_person_s() {
    let (shared, _folders) = with_apps(&[NOTES, TEA]);
    says(&shared, NOTES, "files.folder", Said::Allow);
    let others = own_uid() + 1;
    let grant = Grant {
        permission: "files.folder".into(),
        said: Said::Allow,
        since: now(),
        given: words_of("files.folder"),
        asked: words_of("files.folder"),
    };
    record(&shared, others, NOTES, key(1).public(), grant).unwrap();
    let said = take_back(&shared, "files.folder", When::Now, None);
    assert_eq!(said, "took files.folder away from 1 apps");
    assert_eq!(permission_of(&shared, NOTES, "files.folder").stands, Stands::Refused);
    // One that was never asked is asked as before.
    assert_eq!(permission_of(&shared, TEA, "files.folder").stands, Stands::NotAsked);
    take_back(&shared, "network.outbound", When::Now, None);
    for id in [NOTES, TEA] {
        assert_eq!(permission_of(&shared, id, "network.outbound").stands, Stands::Refused);
    }
    assert_eq!(shared.grants().of(others, NOTES, &key(1).public())[0].said, Said::Allow);
}

#[test]
fn the_page_hears_of_an_answer_and_a_use_of_its_person_s_and_of_no_other_s() {
    let (shared, _folder) = with_apps(&[NOTES]);
    let follows = |uid| {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (menus::follows(&shared, uid, Follows::Permissions, &ours).unwrap(), theirs)
    };
    let (mine, _mine) = follows(own_uid());
    let (theirs, _theirs) = follows(own_uid() + 1);
    let wakes = |what: &str| {
        assert!(mine.is_woken(), "{what}");
        assert!(!theirs.is_woken(), "{what}, to another person's");
        assert!(!mine.is_woken());
    };
    says(&shared, NOTES, "files.folder", Said::Allow);
    wakes("an answer");
    let _runner = run_that_asks(&shared, own_uid(), NOTES, Started::Launched, &[]);
    take_back(&shared, "files.folder", When::AsItCloses, Some(NOTES));
    wakes("what is taken back");
    at_use::set_takes_back_idle(&shared, own_uid(), false);
    wakes("the switch");
    at_use::used(&shared, own_uid(), NOTES, Kind::InputControl);
    wakes("a use");
}

#[test]
fn a_version_s_manifest_is_read_once_and_the_next_one_s_anew() {
    let (shared, folders) = with_apps(&[NOTES]);
    let mut manifests = Manifests::default();
    let mut names = || {
        let app = collect(&shared, own_uid(), &mut manifests).apps.remove(0);
        app.permissions.len()
    };
    assert_eq!(names(), 5);
    let less = testing::manifest("").replace("\"license\"", "\"permissions\": {}, \"license\"");
    std::fs::write(folders[0].at("manifest.json"), less).unwrap();
    folders[0].sign(&key(1));
    assert_eq!(names(), 5, "nobody ran it yet");
    develop::tests::runs_from(&shared, &folders[0]).unwrap();
    assert_eq!(names(), 0);
}
