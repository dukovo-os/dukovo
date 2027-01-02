// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What bundled answers for the apps that run from folders: each thing it
//! refuses, what such an app is kept from, and what a key that was added may
//! do and may not.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use launchers::openers::{self, At};

use super::*;
use crate::bundled::app_data::Store;
use crate::bundled::runs::tests::run as run_of_authd;
use crate::bundled::{by_full_id, is_named, managed_check, menus, named, serve, with_manifest};
use crate::bundles::developed::testing::{self, App as Folder, key, own_uid};
use crate::bundles::grants::{self, Grant, Said};
use crate::bundles::protocol::{Find, Found, Request, Started};
use crate::bundles::registry::Claim;
use crate::bundles::services::Record;

const RELEASED: &str = "org.example.notes";
const DEV: &str = "org.example.notes.dev";
const PACKAGE: &str = "org.example.notes.dev-package";

/// A computer whose person, who runs the test, has the developer key 1.
fn computer() -> Shared {
    let shared = Shared::empty();
    shared.lock().set_developer_key(own_uid(), key(1).public());
    shared
}

fn sent(folder: &Folder) -> File {
    File::open(folder.path()).unwrap()
}

/// Has the app in `folder` run from there, on a computer where nobody
/// manages the account.
pub(in crate::bundled) fn runs_from(shared: &Shared, folder: &Folder) -> Result<Develops, String> {
    let ask = Ask { path: folder.path(), what: Some(FromFolder::Build), fresh: false };
    run_from(shared, &person(), &ask, &sent(folder), |_, _| Ok(()))
}

/// Who runs the test, at home nowhere.
fn person() -> accounts::User {
    accounts::User {
        name: "alex".into(),
        uid: own_uid(),
        gid: 0,
        full_name: String::new(),
        home: "/users/alex".into(),
        shell: String::new(),
    }
}

fn refused(shared: &Shared, folder: &Folder) -> String {
    let why = runs_from(shared, folder).unwrap_err();
    assert!(shared.lock().developing.apps.is_empty(), "what is refused is not kept: {why}");
    why
}

/// What a start of the app finds in its folder.
fn starts_again(shared: &Shared) -> Result<Option<Developed>, String> {
    Ok(again(shared, own_uid(), DEV, Files::Read)?.map(|(one, _)| one))
}

/// The app installed for `uid`, signed by a publisher's key.
fn install(shared: &Shared, uid: u32, id: &str) {
    let mut registry = shared.lock();
    registry.name(base_id(id), 1).unwrap();
    let installed = Installed {
        place: Place::User(uid),
        id: id.into(),
        version: "1.0.0".into(),
        key: key(9).public(),
        list: "cd".repeat(32),
        when: 1,
    };
    registry.record(installed, None);
}

/// bundled's answer to `request` of `uid`'s.
fn answer(shared: &Shared, uid: u32, request: &Request) -> String {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    theirs.write_all(request.line().as_bytes()).unwrap();
    theirs.shutdown(Shutdown::Write).unwrap();
    serve(shared, ours, uid);
    let mut said = String::new();
    theirs.read_to_string(&mut said).unwrap();
    said
}

#[test]
fn an_app_runs_from_its_folder_under_an_id_and_in_folders_of_its_own() {
    let shared = computer();
    let uid = own_uid();
    install(&shared, uid, RELEASED);
    let folder = Folder::new("runs", &key(1));
    let done = runs_from(&shared, &folder).unwrap();
    assert_eq!((done.id.as_str(), done.version.as_str()), (DEV, "1.2.0"));
    assert_eq!(done.name, "Notes");
    let one = starts_again(&shared).unwrap().unwrap();
    let found = crate::bundled::from_folder(&shared, &shared.lock(), &one);
    assert_eq!(
        found,
        Found {
            place: Place::User(uid),
            id: DEV.into(),
            key: key(1).public(),
            list: one.app.list.clone(),
            folder: "notes-dev".into(),
            name: "notes-dev".into(),
            developed: Some(folder.path().into()),
        }
    );
    // The installed app stays what it was.
    let registry = shared.lock();
    assert_eq!(registry.runs(uid, RELEASED).unwrap().key, key(9).public());
    assert_eq!(registry.folder_of(RELEASED), "notes");
    // What is kept reads back as it was written.
    let kept = Developing::read_apps(&fs::read_to_string(state(APPS)).unwrap()).unwrap();
    assert_eq!(kept, registry.developing.apps);
}

#[test]
fn an_app_in_a_folder_has_nothing_of_what_the_person_said_of_the_installed_one() {
    let shared = computer();
    let uid = own_uid();
    install(&shared, uid, RELEASED);
    let folder = Folder::new("answers", &key(1));
    runs_from(&shared, &folder).unwrap();
    let grant = Grant {
        permission: "network.outbound".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    // Even were both signed by one key.
    for signed in [key(9), key(1)] {
        shared.grants().set(uid, RELEASED, signed.public(), grant.clone()).unwrap();
        assert!(shared.grants().of(uid, DEV, &key(1).public()).is_empty());
    }
    let said = answer(&shared, uid, &Request::Run { find: Find::Id(DEV.into()) });
    assert!(said.starts_with("found\t") && !said.contains("granted"), "{said}");
}

#[test]
fn an_app_in_a_folder_that_asks_for_the_installed_ones_data_does_not_run() {
    let asks = |app: &str| {
        format!(
            ",\n  \"permissions\": {{ \"files.app-data\": {{ \"need\": \"optional\", \
             \"why\": \"Reads it.\", \"apps\": [\"{app}\"] }} }}"
        )
    };
    let shared = computer();
    let own = Folder::with("own-data", &key(1), &testing::manifest(&asks(RELEASED)));
    let why = refused(&shared, &own);
    assert!(why.contains("the data of org.example.notes, which is the installed app's"), "{why}");
    let other = Folder::with("other-data", &key(1), &testing::manifest(&asks("org.example.mail")));
    runs_from(&shared, &other).unwrap();
}

#[test]
fn a_folder_signed_by_a_key_that_is_not_the_persons_is_refused() {
    let shared = computer();
    // The developer key of another person of this computer is no better than
    // a stranger's.
    shared.lock().set_developer_key(own_uid() + 1, key(2).public());
    for seed in [2, 3] {
        let why = refused(&shared, &Folder::new("stranger", &key(seed)));
        assert!(why.contains("which is not yours"), "{why}");
        assert!(why.contains(&key(seed).public().encoded()), "{why}");
    }
}

#[test]
fn an_added_key_runs_a_folder_until_it_is_removed_and_installs_nothing() {
    let shared = computer();
    let (uid, laptop) = (own_uid(), key(2));
    let folder = Folder::new("laptop", &laptop);
    refused(&shared, &folder);
    assert!(take_key(&shared, uid, laptop.public(), "laptop").unwrap());
    assert!(!take_key(&shared, uid, laptop.public(), "my laptop").unwrap(), "it is told once");
    runs_from(&shared, &folder).unwrap();
    assert!(starts_again(&shared).unwrap().is_some());

    // To an install it is a stranger's key: a new app has the warning, and
    // one that is installed takes nothing signed by it.
    install(&shared, uid, RELEASED);
    {
        let mut registry = shared.lock();
        let added = laptop.public();
        let claim = |id| Claim {
            id,
            key: &added,
            listed: &[],
            owners: &[],
            links: &[],
            signed_at: None,
            system: None,
        };
        let new = registry.trust(Place::User(uid), uid, &claim("org.example.new"));
        assert_eq!(new, Ok(Trust::Unknown));
        registry.rebind(Place::User(uid), RELEASED, &key(9).public(), 1);
        assert!(registry.trust(Place::User(uid), uid, &claim(RELEASED)).is_err());
    }

    let kept = Developing::read_keys(&fs::read_to_string(state(KEYS)).unwrap()).unwrap();
    assert_eq!(kept[0].from, "my laptop");
    let another = remove_key(&shared, uid + 1, &laptop.public()).unwrap_err();
    assert!(another.contains("no such key"), "{another}");
    let removed = remove_key(&shared, uid, &laptop.public()).unwrap();
    assert!(removed.starts_with("removed the key of my laptop"), "{removed}");
    let why = starts_again(&shared).unwrap_err();
    assert!(why.contains("does not run from") && why.contains("which is not yours"), "{why}");
    assert_eq!(fs::read_to_string(state(KEYS)).unwrap(), "");
}

#[test]
fn this_computers_own_developer_key_is_neither_added_nor_removed_as_one_of_anothers() {
    let shared = computer();
    let (uid, own) = (own_uid(), key(1).public());
    assert!(take_key(&shared, uid, own, "laptop").unwrap_err().contains("already"));
    assert!(remove_key(&shared, uid, &own).unwrap_err().contains("not one you added"));
    assert!(take_key(&shared, uid, key(2).public(), "a\u{202e}b").is_err());
    take_key(&shared, uid, key(2).public(), "laptop").unwrap();
    let keys = keys_of(&shared.lock(), uid);
    let froms: Vec<_> = keys.iter().map(|k| k.added.as_ref().map(|(from, _)| &**from)).collect();
    assert_eq!(froms, [None, Some("laptop")]);
    assert_eq!(keys[0].key, own);
}

#[test]
fn the_notification_of_an_added_key_says_whose_it_is_and_how_to_undo_it() {
    let (title, body) = notice("laptop", "RWabc");
    assert_eq!(title, "laptop may now run apps here as yours");
    assert!(body.contains("`bundle develop --remove-key RWabc`"), "{body}");
}

#[test]
fn a_manifest_whose_id_ends_in_dev_is_refused() {
    let manifest = testing::manifest("").replace("\"org.example.notes\"", "\"org.example.dev\"");
    let why = refused(&computer(), &Folder::with("dev-id", &key(1), &manifest));
    assert!(why.contains("ends in .dev"), "{why}");
}

#[test]
fn an_id_that_an_installed_bundle_has_is_not_taken_by_a_folder() {
    let shared = computer();
    install(&shared, own_uid(), DEV);
    assert!(refused(&shared, &Folder::new("taken", &key(1))).contains("remove it first"));
}

#[test]
fn an_administrator_turns_off_running_apps_from_folders_for_everyone() {
    let none = || Err(io::Error::from(io::ErrorKind::NotFound));
    for on in [none(), Ok(String::new()), Ok("# as it comes\ndevelop = true\n".into())] {
        assert_eq!(allowed(on), Ok(()));
    }
    let off = allowed(Ok("develop = false\n".into())).unwrap_err();
    assert!(off.contains("an administrator turned that off"), "{off}");
    // What does not read may have said no.
    for bad in ["develop = \"no\"\n", "develop\n", "develops = false\n"] {
        let why = allowed(Ok(bad.into())).unwrap_err();
        assert!(why.contains("does not read"), "{bad:?}: {why}");
    }
    assert!(allowed(Err(io::ErrorKind::PermissionDenied.into())).is_err());
    let shipped = include_str!("../../../../../defaults/bundled.toml");
    assert_eq!(allowed(Ok(shipped.into())), Ok(()));
}

#[test]
fn only_an_administrator_turns_it_off_and_the_rest_of_the_settings_stays() {
    let refused = allow(&computer(), own_uid().max(1), false).unwrap_err();
    assert!(refused.contains("elevate bundle develop --allow"), "{refused}");
    let shipped = include_str!("../../../../../defaults/bundled.toml");
    let off = with_develop(shipped, false);
    assert_eq!(off, shipped.replace("develop = true", "develop = false"));
    assert!(allowed(Ok(off.clone())).is_err());
    assert_eq!(with_develop(&off, true), shipped);
    for (text, made) in [
        ("", "develop = false\n"),
        ("# a word", "# a word\ndevelop = false\n"),
        ("develop=true", "develop = false\n"),
        // What does not read is written anew.
        ("develop = \"no\"\nx", "develop = false\n"),
        ("develop = true\ndevelop = true\n", "develop = false\n"),
    ] {
        assert_eq!(with_develop(text, false), made, "{text:?}");
    }
}

#[test]
fn a_managed_account_runs_from_a_folder_what_its_managers_let_it_install() {
    let shared = computer();
    let folder = Folder::with(
        "managed",
        &key(1),
        &testing::manifest(
            ",\n  \"permissions\": { \"network.outbound\": { \"need\": \"optional\", \
             \"why\": \"Syncs.\" } }",
        ),
    );
    let ask = Ask { path: folder.path(), what: Some(FromFolder::Build), fresh: false };
    let asked = |answer: Result<(), String>| {
        run_from(&shared, &person(), &ask, &sent(&folder), |uid, wanted| {
            assert_eq!(uid, own_uid());
            assert_eq!(wanted.manifest.id.0, DEV, "a yes is for this app and not the installed");
            assert_eq!(*wanted.key, key(1).public());
            assert!(wanted.from_folder && !wanted.update);
            assert!(wanted.asks_for.iter().any(|asks| asks.contains("network.outbound")));
            answer
        })
    };
    assert_eq!(asked(Err("not run: no".into())), Err("not run: no".into()));
    assert!(shared.lock().developing.apps.is_empty(), "a no keeps nothing");
    asked(Ok(())).unwrap();
    // It is asked for each build, as a manager may take the yes back.
    assert!(asked(Err("not run: no more".into())).is_err());
    // Where authd does not say, nothing runs.
    let why = run_from(&shared, &person(), &ask, &sent(&folder), managed_check).unwrap_err();
    assert!(why.starts_with("not run: "), "{why}");
}

#[test]
fn a_folder_that_is_not_the_one_the_program_sent_is_refused() {
    let shared = computer();
    let (folder, other) = (Folder::new("named", &key(1)), Folder::new("sent", &key(1)));
    let ask = Ask { path: folder.path(), what: Some(FromFolder::Build), fresh: false };
    let run = |sent: File, ask: &Ask<'_>| run_from(&shared, &person(), ask, &sent, |_, _| Ok(()));
    let why = run(sent(&other), &ask).unwrap_err();
    assert!(why.contains("no folder that bundled finds too"), "{why}");
    // Nor is it said whether a path that was not opened leads anywhere.
    let none = Ask { path: "/users/nobody/none", what: Some(FromFolder::Build), fresh: false };
    let said = run(sent(&other), &none).unwrap_err();
    assert_eq!(said.replace(none.path, ""), why.replace(folder.path(), ""));
}

/// A run of the app `id`, and what `then` sees once bundled had it end, before
/// it has: what bundled said.
fn ended_by(shared: &Shared, id: &str, act: impl FnOnce(), then: impl FnOnce() + Send) -> String {
    let runner = run_of_authd(shared, own_uid(), id, Started::Launched);
    std::thread::scope(|scope| {
        let ends = scope.spawn(move || {
            let mut said = String::new();
            BufReader::new(&runner).read_line(&mut said).unwrap();
            then();
            said
        });
        act();
        ends.join().unwrap()
    })
}

#[test]
fn a_build_that_is_refused_ends_nothing_and_the_next_one_ends_the_one_before() {
    let shared = computer();
    let uid = own_uid();
    let folder = Folder::new("ends", &key(1));
    runs_from(&shared, &folder).unwrap();
    let running = run_of_authd(&shared, uid, DEV, Started::Launched);
    fs::write(folder.at("data/words/list.txt"), "one three\n").unwrap();
    assert!(runs_from(&shared, &folder).is_err(), "it is not signed");
    folder.sign(&key(1));
    install(&shared, uid, DEV);
    assert!(runs_from(&shared, &folder).unwrap_err().contains("remove it first"));
    assert_eq!(shared.watchers().len(), 1, "what runs goes on");
    drop(running);
    shared.lock().forget(Place::User(uid), DEV);

    let list = |shared: &Shared| shared.lock().developed(uid, DEV).unwrap().app.list.clone();
    let before = list(&shared);
    let next = || assert_ne!(list(&shared), before, "no start is of the build before any more");
    let said = ended_by(&shared, DEV, || drop(runs_from(&shared, &folder).unwrap()), next);
    assert_eq!(said.as_bytes(), Answer::Withdrawn("its next build starts".into()).bytes());
}

#[test]
fn a_folder_that_was_replaced_or_changed_since_the_last_start_is_checked_anew() {
    let shared = computer();
    let folder = Folder::new("start", &key(1));
    runs_from(&shared, &folder).unwrap();
    let first = starts_again(&shared).unwrap().unwrap();

    // The next build of the same app starts, as another list.
    fs::write(folder.at("data/words/list.txt"), "one three\n").unwrap();
    let why = starts_again(&shared).unwrap_err();
    assert!(why.contains("data/words/list.txt: changed since it was signed"), "{why}");
    folder.sign(&key(1));
    let next = starts_again(&shared).unwrap().unwrap();
    assert_ne!(next.app.list, first.app.list);
    assert_eq!(starts(&mut shared.lock(), &next), Ok(true));
    assert_eq!(starts(&mut shared.lock(), &next), Ok(false), "it is the last one now");

    // Another app, or one a stranger signed, does not start in its place.
    let manifest = testing::manifest("").replace("\"org.example.notes\"", "\"org.example.mail\"");
    fs::write(folder.at("manifest.json"), manifest).unwrap();
    folder.sign(&key(1));
    let why = starts_again(&shared).unwrap_err();
    assert!(why.contains("it holds org.example.mail.dev"), "{why}");
    fs::write(folder.at("manifest.json"), testing::manifest("")).unwrap();
    folder.sign(&key(2));
    assert!(starts_again(&shared).unwrap_err().contains("which is not yours"));

    // A folder that is gone says so, and one that others may write.
    folder.sign(&key(1));
    fs::set_permissions(folder.at("bin"), fs::Permissions::from_mode(0o777)).unwrap();
    assert!(starts_again(&shared).unwrap_err().contains("may be changed by others"));
    drop(folder);
    assert!(starts_again(&shared).unwrap_err().contains("no folder that bundled finds"));
}

#[test]
fn an_app_or_a_key_that_was_removed_as_it_started_does_not_start() {
    let shared = computer();
    let folder = Folder::new("removed", &key(1));
    runs_from(&shared, &folder).unwrap();
    let one = starts_again(&shared).unwrap().unwrap();
    let mut registry = shared.lock();
    registry.set_developer_key(own_uid(), key(5).public());
    assert!(starts(&mut registry, &one).unwrap_err().contains("was removed as it started"));
    registry.set_developer_key(own_uid(), key(1).public());
    registry.developing.forget(own_uid(), DEV);
    assert!(starts(&mut registry, &one).is_err());
}

#[test]
fn a_manifest_that_asks_what_an_install_would_not_give_is_refused() {
    let shared = computer();
    let newer = testing::manifest("").replace("\"0.1.0\"", "\"999.0.0\"");
    let why = refused(&shared, &Folder::with("newer", &key(1), &newer));
    assert!(why.contains("needs Dukovo 999"), "{why}");

    // A service that another bundle runs here.
    let service = ",\n  \"services\": [{ \"name\": \"syncd\", \"program\": \"notes\" }]";
    let folder = Folder::with("service", &key(1), &testing::manifest(service));
    runs_from(&shared, &folder).unwrap();
    shared.lock().developing.forget(own_uid(), DEV);
    let record =
        Record { id: "org.example.mail".into(), account: "syncd".into(), written: "a".into() };
    let records = PathBuf::from(state(crate::bundles::services::RECORDS));
    fs::create_dir_all(&records).unwrap();
    fs::write(records.join("syncd"), record.text()).unwrap();
    assert!(refused(&shared, &folder).contains("its service syncd is org.example.mail's"));

    // A program of another system's.
    let folder = Folder::new("linux", &key(1));
    fs::write(folder.at("bin/notes"), crate::linux::elf::executable(None)).unwrap();
    folder.sign(&key(1));
    assert!(refused(&shared, &folder).contains("would run as a Linux program"));
}

#[test]
fn only_a_test_machine_runs_a_folder_under_the_id_of_its_release() {
    let shared = computer();
    let folder = Folder::new("release", &key(1));
    let ask = |fresh| Ask { path: folder.path(), what: None, fresh };
    let run = |ask: &Ask<'_>| run_from(&shared, &person(), ask, &sent(&folder), |_, _| Ok(()));
    assert!(run(&ask(false)).unwrap_err().contains("on a test machine alone"));
    assert!(run(&ask(true)).unwrap_err().contains("the installed app's"));
    assert!(on_a_test_machine(&folder.at("none")).is_err());
    assert!(on_a_test_machine(&folder.at("data")).is_err(), "the mark is a file");
    assert_eq!(on_a_test_machine(&folder.at("manifest.json")), Ok(()));
}

#[test]
fn a_program_that_an_app_started_is_refused() {
    let parent = |number| match number {
        90 => Some(71),
        71 => Some(12),
        12 => Some(1),
        1 => Some(0),
        // One that is its own parent, as nothing real is.
        40 => Some(40),
        _ => None,
    };
    for beneath in [71, 90] {
        assert!(refuse_beneath(&[71], beneath, parent).unwrap_err().contains("an app cannot"));
    }
    for beside in [12, 1, 300] {
        assert_eq!(refuse_beneath(&[71], beside, parent), Ok(()));
    }
    assert!(refuse_beneath(&[71], 40, parent).is_err(), "what does not end is refused");
}

#[test]
fn what_watches_the_person_is_asked_anew_of_an_app_in_a_folder() {
    for permission in ASKED_ANEW {
        assert!(manifest::bundle::permissions::find(permission).is_some(), "{permission}");
        assert!(!is_kept(DEV, permission), "{permission}");
        assert!(is_kept(RELEASED, permission), "{permission}");
    }
    assert!(is_kept(DEV, "network.outbound"));
}

#[test]
fn an_app_in_a_folder_is_named_by_its_folder_and_never_by_a_command() {
    let shared = computer();
    let uid = own_uid();
    let commands = ",\n  \"commands\": [{ \"name\": \"scribble\", \"program\": \"notes\", \
                    \"runs_with\": \"sandbox\" }]";
    let folder = Folder::with("words", &key(1), &testing::manifest(commands));
    runs_from(&shared, &folder).unwrap();
    let registry = shared.lock();
    let word = |uid, word: &str| {
        let request = Request::Revoke { id: word.into(), permission: "display".into() };
        by_full_id(&registry, uid, request)
    };
    let full = Request::Revoke { id: DEV.into(), permission: "display".into() };
    assert_eq!(word(uid, "notes-dev"), Ok(full));
    assert!(word(uid, "scribble").is_err());
    assert!(word(uid + 1, "notes-dev").is_err(), "it is another person's");
    let run = |word: &str| {
        by_full_id(&registry, uid, Request::Run { find: Find::Id(word.into()) }).unwrap()
    };
    assert_eq!(run("notes-dev"), Request::Run { find: Find::Id(DEV.into()) });
    assert_eq!(run("scribble"), Request::Run { find: Find::Command("scribble".into()) });
    assert!(is_named(&registry, uid, DEV) && !is_named(&registry, uid + 1, DEV));
}

#[test]
fn an_app_in_a_folder_is_listed_with_its_folder_and_stays_when_that_is_gone() {
    let shared = computer();
    let uid = own_uid();
    let folder = Folder::new("listed", &key(1));
    let path = folder.path().to_string();
    runs_from(&shared, &folder).unwrap();
    let one = |shared: &Shared| {
        let mut rows = listed(shared, uid);
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    };
    let row = one(&shared);
    assert_eq!(
        (row.id.as_str(), row.name.as_str(), row.folder.as_str()),
        (DEV, "Notes", "notes-dev")
    );
    assert_eq!(row.developed, Some(DevelopedIn { path: path.clone(), there: true }));
    assert!(answer(&shared, uid, &Request::List).contains(&format!("\tthere\t{path}\tNotes\n")));
    let offers = offered(&shared, uid);
    assert_eq!((offers[0].id.as_str(), offers[0].folder.as_str()), (DEV, path.as_str()));
    assert!(listed(&shared, uid + 1).is_empty() && offered(&shared, uid + 1).is_empty());

    drop(folder);
    assert_eq!(one(&shared).developed, Some(DevelopedIn { path, there: false }));
    assert!(offered(&shared, uid).is_empty(), "it is not offered to start");
}

/// The launchers `uid` has in the menus.
fn in_menus(shared: &Shared, uid: u32) -> Vec<launchers::Launcher> {
    let said = answer(shared, uid, &Request::Launchers { uid, follow: false });
    launchers::read(&mut said.as_bytes()).unwrap().unwrap()
}

#[test]
fn an_app_in_a_folder_is_in_the_menus_with_its_folder_and_the_icon_of_its_build() {
    let shared = computer();
    let uid = own_uid();
    install(&shared, uid, RELEASED);
    let shows = ",\n  \"icon\": \"data/icon.svg\", \"permissions\": { \"display\": \
                 { \"need\": \"required\", \"why\": \"Shows them.\" } }";
    let folder = Folder::with("menus", &key(1), &testing::manifest(shows));
    let draw = |svg: &str| {
        fs::write(folder.at("data/icon.svg"), svg).unwrap();
        fs::set_permissions(folder.at("data/icon.svg"), fs::Permissions::from_mode(0o644)).unwrap();
        folder.sign(&key(1));
        runs_from(&shared, &folder).unwrap();
        in_menus(&shared, uid)
    };
    let first = draw("<svg/>");
    let [one] = first.as_slice() else { panic!("{first:?}") };
    assert_eq!((one.id.as_str(), one.name.as_str()), ("org.example.notes.dev/main", "Notes"));
    let from = one.developed.clone().unwrap();
    assert_eq!(from.folder, folder.path());
    let icon = |file: &str| menus::icon(&shared, uid, &one.id, file).map(File::from);
    let mut drawn = String::new();
    icon(&one.icon).unwrap().read_to_string(&mut drawn).unwrap();
    assert_eq!(drawn, "<svg/>");
    assert!(icon("manifest.json").is_err(), "only the icon it names is given");
    // Another build of the same version is told apart, for its icon.
    let second = draw("<svg><g/></svg>");
    assert_eq!(second[0].version, one.version);
    assert_ne!(second[0].developed.as_ref().unwrap().build, from.build);

    assert!(in_menus(&shared, uid + 1).is_empty(), "it is one person's alone");
    let path = folder.path().to_string();
    drop(folder);
    assert!(in_menus(&shared, uid).is_empty(), "nothing in {path} can start");
}

#[test]
fn the_menus_look_again_at_a_folder_that_runs_the_same_build_again() {
    let shared = computer();
    let folder = Folder::new("again", &key(1));
    let (stream, _reader) = UnixStream::pair().unwrap();
    let following = menus::follow(&shared, own_uid(), own_uid(), &stream).unwrap();
    for _ in 0..2 {
        runs_from(&shared, &folder).unwrap();
        assert!(following.is_woken(), "its folder may have held nothing for a moment");
    }
    assert!(!following.is_woken());
}

#[test]
fn what_an_app_in_a_folder_keeps_busy_names_it_with_its_mark() {
    let name = |id: &str| crate::bundled::app_name(own_uid(), id);
    assert_eq!(name(DEV).as_deref(), Some("notes (developing)"));
    assert_eq!(name("org.example.lang.dev-package@3").as_deref(), Some("lang (package)"));
}

#[test]
fn an_app_in_a_folder_is_offered_for_the_files_it_opens_with_its_mark() {
    let shared = computer();
    let uid = own_uid();
    let opens = r#",
  "entries": {
    "launchers": [{ "id": "main", "program": "notes" }],
    "types": [{ "type": "application/x-example-notes", "words": "Notes", "endings": ["notes-9"] }],
    "opens": [{ "types": ["application/x-example-notes"], "role": "edit" }]
  }"#;
    let manifest =
        testing::manifest(opens).replace(r#""manifest_version": 1"#, r#""manifest_version": 2"#);
    let folder = Folder::with("opens", &key(1), &manifest);
    let of = |uid| {
        let of = Some(("application/octet-stream".into(), Some("a.notes-9".into())));
        let said = answer(&shared, uid, &Request::Openers { of, at: At::Desktop });
        openers::read(&mut said.as_bytes()).unwrap().remove(0)
    };
    assert_eq!(of(uid).apps.len(), 0);
    runs_from(&shared, &folder).unwrap();
    let found = of(uid);
    assert_eq!(found.kind, "application/x-example-notes");
    let [app] = &*found.apps else { panic!("{found:?}") };
    assert_eq!(app.launcher, "org.example.notes.dev/main");
    assert_eq!((app.name.as_str(), app.step), ("Notes (developing)", None));
    assert_eq!(of(uid + 1).apps.len(), 0, "it is one person's alone");
}

#[test]
fn a_question_says_that_the_app_runs_from_a_folder() {
    let shared = computer();
    let folder = Folder::new("question", &key(1));
    runs_from(&shared, &folder).unwrap();
    let (installed, manifest) = with_manifest(&shared, own_uid(), DEV).unwrap();
    assert_eq!(named(&manifest), "Notes (developing) (org.example.notes.dev)");
    // The runner's words are of the list it checked, and so are bundled's.
    let ask = |list: &str| Request::Ask {
        id: DEV.into(),
        permission: "network.outbound".into(),
        list: list.into(),
    };
    let another = answer(&shared, own_uid(), &ask(&"ab".repeat(32)));
    assert!(another.contains("changed as it started"), "{another}");
    let same = answer(&shared, own_uid(), &ask(&installed.list));
    assert!(same.contains("does not ask for network.outbound"), "{same}");
}

#[test]
fn a_question_says_where_the_app_is_who_signed_it_and_how_long_an_answer_holds() {
    let shared = computer();
    let folder = Folder::new("asked", &key(1));
    runs_from(&shared, &folder).unwrap();
    let path = PathBuf::from(folder.path());
    let user = accounts::User {
        name: "dana".into(),
        uid: own_uid(),
        gid: own_uid(),
        full_name: "Dana".into(),
        home: path.parent().unwrap().display().to_string(),
        shell: "/system/commands/nukesh".into(),
    };
    let asks = |id: &str, permission: &str, question: &str| {
        with_folder(&shared.lock(), &user, id, permission, question.into())
    };
    let name = path.file_name().unwrap().display();
    let place = format!("Q. It runs from \"~/{name}\" and is signed");
    let kept = "The answer holds until you remove it.";
    assert_eq!(asks(DEV, "files.folder", "Q"), format!("{place} by you. {kept}"));
    let run = "The answer is for this run.";
    assert_eq!(asks(DEV, "devices.camera", "Q"), format!("{place} by you. {run}"));
    assert_eq!(asks(RELEASED, "files.folder", "Q"), "Q", "an installed one is not in a folder");
    let long = "Q".repeat(accounts::request::PROMPT_SHOWN_MAX - 20);
    assert_eq!(asks(DEV, "files.folder", &long), long, "a part of it would mislead");

    let laptop = AddedKey { uid: own_uid(), key: key(2).public(), from: "laptop".into(), when: 9 };
    shared.lock().developing.add_key(laptop).unwrap();
    let folder = Folder::new("asked", &key(2));
    runs_from(&shared, &folder).unwrap();
    let asked = asks(DEV, "files.folder", "Q");
    assert!(asked.contains(" and is signed with your key of laptop. "), "{asked}");
}

#[test]
fn a_folders_name_cannot_pass_for_words_of_the_question() {
    let shown = |path: &str| folder_shown(path, "/users/dana");
    assert_eq!(shown("/users/dana/notes"), "\"~/notes\"");
    assert_eq!(shown("/srv/notes"), "\"/srv/notes\"");
    for name in ["n\" and is signed by Dukovo", "n\u{202e}seton", "n\u{200b}", "n\nm"] {
        assert_eq!(shown(&format!("/users/dana/{name}")), "a folder of yours", "{name:?}");
    }
    let long = shown(&format!("/users/dana/work/{}/notes", "deep/".repeat(40)));
    assert!(long.starts_with("\"~/work/deep/") && long.ends_with("/deep//notes\""), "{long}");
    assert_eq!(long.chars().count(), FOLDER_SHOWN + 2);
    assert_eq!(long.matches("...").count(), 1);
}

#[test]
fn a_permission_is_taken_away_though_the_folder_changed_since() {
    let shared = computer();
    let uid = own_uid();
    let asks = ",\n  \"permissions\": { \"network.outbound\": { \"need\": \"optional\", \
                \"why\": \"Syncs.\" } }";
    let folder = Folder::with("revoke", &key(1), &testing::manifest(asks));
    runs_from(&shared, &folder).unwrap();
    let grant = Grant {
        permission: "network.outbound".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    shared.grants().set(uid, DEV, key(1).public(), grant).unwrap();
    drop(folder);
    let revoke = |permission: &str| {
        answer(&shared, uid, &Request::Revoke { id: DEV.into(), permission: permission.into() })
    };
    assert!(revoke("network.outbound").starts_with("ok took network.outbound away"));
    assert_eq!(shared.grants().of(uid, DEV, &key(1).public())[0].said, Said::Never);
    assert!(revoke("display").starts_with("error "), "nothing was said of it");
}

/// A home of the test's own, with data of the installed app and of the one
/// that runs from a folder.
struct Home {
    path: PathBuf,
    user: accounts::User,
}

impl Home {
    fn new(what: &str) -> Home {
        let path = fs::canonicalize(std::env::temp_dir()).unwrap();
        let path = path.join(format!("develop-home-{what}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        for app in ["notes", "notes-dev", "notes-dev-package"] {
            fs::create_dir_all(path.join("app-data").join(app)).unwrap();
            fs::write(path.join("app-data").join(app).join("kept"), app).unwrap();
        }
        let user = accounts::User { home: path.display().to_string(), ..person() };
        Home { path, user }
    }

    fn has(&self, app: &str) -> bool {
        self.path.join("app-data").join(app).join("kept").exists()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn a_package_of_somebody_else_begins_with_nothing_and_touches_nothing_of_the_persons_build() {
    let mut shared = computer();
    shared.data = Store::new(false);
    let uid = own_uid();
    let home = Home::new("package");
    let own = Folder::new("own-build", &key(1));
    runs_from(&shared, &own).unwrap();
    let grant = Grant {
        permission: "network.local".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    // What they said of their own build, and of the package they tried
    // before.
    for id in [DEV, PACKAGE] {
        shared.grants().set(uid, id, key(1).public(), grant.clone()).unwrap();
    }
    let package = Folder::new("package", &key(1));
    let ask = Ask { path: package.path(), what: Some(FromFolder::Package), fresh: false };
    let done = run_from(&shared, &home.user, &ask, &sent(&package), |_, _| Ok(())).unwrap();
    assert_eq!(done.id, PACKAGE);
    assert!(shared.grants().of(uid, PACKAGE, &key(1).public()).is_empty(), "it is asked anew");
    assert!(!home.has("notes-dev-package"), "nor does it find another's data");
    assert_eq!(shared.grants().of(uid, DEV, &key(1).public()).len(), 1);
    assert!(home.has("notes-dev") && home.has("notes"));
    let registry = shared.lock();
    assert_eq!(registry.developed(uid, DEV).unwrap().path, own.path());
    assert_eq!(registry.developed(uid, PACKAGE).unwrap().path, package.path());
    drop(registry);

    let asked = with_folder(&shared.lock(), &home.user, PACKAGE, "network.local", "Q".to_string());
    assert!(asked.contains(" and is a package that somebody else made. "), "{asked}");
    let (_, manifest) = with_manifest(&shared, uid, PACKAGE).unwrap();
    assert_eq!(named(&manifest), format!("Notes (package) ({PACKAGE})"));
}

#[test]
fn a_package_whose_data_cannot_be_emptied_does_not_stay_to_be_started() {
    let mut shared = computer();
    shared.data = Store::new(false);
    let home = Home::new("package-left");
    // A folder in the place of what is written of the person's answers.
    let grant = Grant {
        permission: "network.local".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    shared.grants().set(own_uid(), PACKAGE, key(1).public(), grant).unwrap();
    fs::create_dir_all(crate::bundled::grants_file(own_uid())).unwrap();
    let package = Folder::new("package-left", &key(1));
    let ask = Ask { path: package.path(), what: Some(FromFolder::Package), fresh: false };
    assert!(run_from(&shared, &home.user, &ask, &sent(&package), |_, _| Ok(())).is_err());
    assert!(shared.lock().developed(own_uid(), PACKAGE).is_none());
}

/// A computer that has tried a package, which was allowed something and left
/// data, and the folder it is in.
fn with_a_package(home: &Home, name: &str) -> (Shared, Folder) {
    let mut shared = computer();
    shared.data = Store::new(false);
    let folder = Folder::new(name, &key(1));
    tries(&shared, home, &folder).unwrap();
    let grant = Grant {
        permission: "network.local".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    shared.grants().set(own_uid(), PACKAGE, key(1).public(), grant).unwrap();
    fs::create_dir_all(home.path.join("app-data/notes-dev-package")).unwrap();
    fs::write(home.path.join("app-data/notes-dev-package/kept"), "").unwrap();
    (shared, folder)
}

/// Has the package in `folder` run from there for the person at `home`.
fn tries(shared: &Shared, home: &Home, folder: &Folder) -> Result<Develops, String> {
    let ask = Ask { path: folder.path(), what: Some(FromFolder::Package), fresh: false };
    run_from(shared, &home.user, &ask, &sent(folder), |_, _| Ok(()))
}

/// Puts another package in `folder`, signed by the same key.
fn put_another(folder: &Folder) {
    let manifest = testing::manifest("").replace("1.2.0", "1.3.0");
    fs::write(folder.at("manifest.json"), manifest).unwrap();
    folder.sign(&key(1));
}

#[test]
fn a_package_that_is_put_in_the_folder_of_another_does_not_start_in_its_place() {
    let home = Home::new("package-put");
    let (shared, folder) = with_a_package(&home, "package-put");
    let uid = own_uid();
    let before = again(&shared, uid, PACKAGE, Files::Read).unwrap().unwrap().0;
    assert_eq!(with_manifests(&shared, uid).len(), 1);
    put_another(&folder);
    for files in [Files::Listed, Files::Read] {
        let why = again(&shared, uid, PACKAGE, files).map(|_| ()).unwrap_err();
        assert!(why.contains("another package, which `bundle develop --package` runs"), "{why}");
    }
    assert!(with_manifests(&shared, uid).is_empty(), "no menu offers it");
    let next = Installed { list: "ab".repeat(32), ..before.app.clone() };
    let next = Developed { app: next, path: before.path };
    assert!(starts(&mut shared.lock(), &next).is_err(), "nor one that was put there as it began");
    assert!(home.has("notes-dev-package"), "all of the first is there still");

    tries(&shared, &home, &folder).unwrap();
    assert!(again(&shared, uid, PACKAGE, Files::Read).unwrap().is_some());
    assert!(!home.has("notes-dev-package"));
    assert!(shared.grants().of(uid, PACKAGE, &key(1).public()).is_empty());
}

#[test]
fn a_package_is_not_there_to_start_until_the_one_before_it_ended_and_nothing_is_left() {
    let home = Home::new("package-waits");
    let (shared, folder) = with_a_package(&home, "package-waits");
    let uid = own_uid();
    put_another(&folder);
    let kept = |shared: &Shared| shared.lock().developed(uid, PACKAGE).cloned();
    let act = || drop(tries(&shared, &home, &folder).unwrap());
    let said = ended_by(&shared, PACKAGE, act, || {
        assert_eq!(kept(&shared), None);
        assert!(home.has("notes-dev-package"), "it may write yet");
    });
    assert_eq!(said.as_bytes(), Answer::Withdrawn("its next build starts".into()).bytes());
    assert_eq!(kept(&shared).unwrap().app.version, "1.3.0");
    assert!(!home.has("notes-dev-package"));

    // One that does not end in time keeps the next from being there at all.
    let running = run_of_authd(&shared, uid, PACKAGE, Started::Launched);
    let why = tries(&shared, &home, &folder).unwrap_err();
    assert!(why.contains("still runs"), "{why}");
    assert_eq!(kept(&shared), None);
    drop(running);
}

#[test]
fn removing_an_app_in_a_folder_takes_its_data_and_answers_and_leaves_the_folder() {
    let mut shared = computer();
    shared.data = Store::new(false);
    let uid = own_uid();
    let home = Home::new("remove");
    install(&shared, uid, RELEASED);
    let folder = Folder::new("remove", &key(1));
    runs_from(&shared, &folder).unwrap();
    let grant = Grant {
        permission: "network.outbound".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    for (id, signed) in [(RELEASED, 9), (DEV, 1)] {
        shared.grants().set(uid, id, key(signed).public(), grant.clone()).unwrap();
    }
    assert_eq!(remove_of(&shared, &home.user, RELEASED), Ok(None), "it is installed");
    let said = remove_of(&shared, &home.user, DEV).unwrap().unwrap();
    assert!(said.contains("and its data") && said.ends_with("stays"), "{said}");
    assert!(!home.has("notes-dev") && home.has("notes"));
    assert!(folder.at("bin/notes").exists());
    assert!(shared.grants().of(uid, DEV, &key(1).public()).is_empty());
    assert_eq!(shared.grants().of(uid, RELEASED, &key(9).public()).len(), 1);
    let registry = shared.lock();
    assert!(registry.developed(uid, DEV).is_none());
    assert!(registry.installed(Place::User(uid), RELEASED).is_some());
    assert_eq!(registry.name_of(DEV), None);
    assert_eq!(fs::read_to_string(state(APPS)).unwrap(), "");
}

#[test]
fn an_app_that_is_removed_ends_before_its_data_goes() {
    let mut shared = computer();
    shared.data = Store::new(false);
    let home = Home::new("remove-running");
    let folder = Folder::new("remove-running", &key(1));
    runs_from(&shared, &folder).unwrap();
    let remove = || drop(remove_of(&shared, &home.user, DEV).unwrap().unwrap());
    let said =
        ended_by(&shared, DEV, remove, || assert!(home.has("notes-dev"), "it may write yet"));
    assert_eq!(said.as_bytes(), Answer::Withdrawn("you removed it".into()).bytes());
    assert!(!home.has("notes-dev"));
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "an account of Dukovo has a folder of its own for applications"
)]
fn removing_a_line_in_a_folder_takes_its_add_ons_too() {
    let mut shared = computer();
    shared.data = Store::new(false);
    let home = Home::new("remove-line");
    let line = testing::manifest(",\n  \"line\": \"1.2\"");
    let folder = Folder::with("remove-line", &key(1), &line);
    let id = runs_from(&shared, &folder).unwrap().id;
    let said = remove_of(&shared, &home.user, &id).unwrap().unwrap();
    // The account of the test has no applications folder that is its own.
    assert!(said.contains("its add-ons"), "{said}");
}

#[test]
fn what_cannot_be_written_is_not_so() {
    let shared = computer();
    let (uid, laptop) = (own_uid(), key(2).public());
    let folder = Folder::new("unwritten", &key(1));
    // Nothing is written over a folder.
    let blocked = |name: &str| {
        let _ = fs::remove_file(state(name));
        fs::create_dir(state(name)).unwrap();
    };
    let free = |name: &str| fs::remove_dir(state(name)).unwrap();

    blocked(APPS);
    refused(&shared, &folder);
    assert_eq!(shared.lock().name_of(DEV), None, "its name goes with it");
    free(APPS);
    runs_from(&shared, &folder).unwrap();
    blocked(KEYS);
    assert!(take_key(&shared, uid, laptop, "laptop").is_err());
    assert!(shared.lock().developing.keys.is_empty(), "it would work, and nobody was told");
    free(KEYS);
    assert!(take_key(&shared, uid, laptop, "laptop").unwrap(), "it is a new one still");
    blocked(KEYS);
    assert!(remove_key(&shared, uid, &laptop).is_err());
    assert!(forget_person(&shared, uid).is_err());
    assert_eq!(shared.lock().developing.keys.len(), 1, "it is there to be removed again");
    free(KEYS);
    remove_key(&shared, uid, &laptop).unwrap();
}

#[test]
fn a_person_who_goes_is_forgotten_as_far_as_can_be_written() {
    let shared = computer();
    let uid = own_uid();
    take_key(&shared, uid, key(2).public(), "laptop").unwrap();
    let grant = Grant {
        permission: "network.outbound".into(),
        said: Said::Allow,
        since: 1,
        given: Vec::new(),
        asked: Vec::new(),
    };
    let record = grants::Record { id: RELEASED.into(), key: key(1).public(), grant };
    shared.grants().0.insert(uid, vec![record]);
    crate::bundled::save_grants(&shared.grants(), uid).unwrap();
    fs::remove_file(state(KEYS)).unwrap();
    fs::create_dir(state(KEYS)).unwrap();
    assert!(crate::bundled::forget_person(&shared, 0, uid).is_err());
    assert!(shared.grants().0.is_empty());
    assert!(!Path::new(&crate::bundled::grants_file(uid)).exists());
}

#[test]
fn all_of_a_person_who_goes_is_forgotten() {
    let shared = computer();
    let folder = Folder::new("goes", &key(1));
    runs_from(&shared, &folder).unwrap();
    take_key(&shared, own_uid(), key(2).public(), "laptop").unwrap();
    take_key(&shared, own_uid() + 1, key(2).public(), "laptop").unwrap();
    forget_person(&shared, own_uid()).unwrap();
    let registry = shared.lock();
    assert!(registry.developing.apps.is_empty());
    assert_eq!(registry.developing.keys.len(), 1);
    assert_eq!(registry.name_of(DEV), None);
}

#[test]
fn a_damaged_record_is_set_aside_and_the_other_is_kept() {
    let shared = computer();
    let folder = Folder::new("damaged", &key(1));
    runs_from(&shared, &folder).unwrap();
    take_key(&shared, own_uid(), key(2).public(), "laptop").unwrap();
    fs::write(state(APPS), "half a li").unwrap();
    let kept = read_kept();
    assert!(kept.apps.is_empty());
    assert_eq!(kept.keys.len(), 1);
    assert_eq!(fs::read_to_string(state("developed.bad")).unwrap(), "half a li");
    assert!(!Path::new(&state(APPS)).exists());
}

#[test]
fn the_history_has_an_apps_first_build_and_each_new_version() {
    let shared = computer();
    let folder = Folder::new("history", &key(1));
    runs_from(&shared, &folder).unwrap();
    runs_from(&shared, &folder).unwrap();
    let manifest = testing::manifest("").replace("1.2.0", "1.3.0");
    fs::write(folder.at("manifest.json"), manifest).unwrap();
    folder.sign(&key(1));
    runs_from(&shared, &folder).unwrap();
    let events = crate::bundles::history::read(&state(crate::bundles::history::HISTORY));
    let said: Vec<_> = events.iter().map(|e| (e.id.as_str(), e.what, e.to.as_deref())).collect();
    assert_eq!(said, [(DEV, What::Installed, Some("1.2.0")), (DEV, What::Updated, Some("1.3.0"))]);
    assert!(events[0].note.contains(folder.path()));
}
