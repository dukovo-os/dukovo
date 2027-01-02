// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tasks with real files, and a bundled(8) that is played.

mod in_place;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use file_work::apps::{Along, NotOpened, NotOpenedWhy, Recent};
use file_work::said::Why;
use file_work::wire::{BESIDE_MAX, Reader};
use launchers::openers::{self, Opener, Openers, Step};

use super::*;
use crate::authd::Authd;
use crate::bundled::Bundled;
use crate::checks::Checks;
use crate::documents::{Common, tidy};
use crate::drafts::Drafts;
use crate::hands::{Entry, Hands};
use crate::kept::Changed;
use crate::kept::tests::Folder;
use crate::recent::Recents;
use crate::saving::Saves;
use crate::versions;
use crate::who::App;

const NOW: Moment = Moment(1_800_000_000, 0);

struct World {
    folder: Folder,
    handing: Handing,
    _changed: Mutex<Receiver<Changed>>,
}

fn opener(launcher: &str, change: bool, step: Option<Step>) -> Opener {
    Opener {
        launcher: launcher.into(),
        key: launcher.contains('/').then(|| "0a".into()),
        name: launcher.to_uppercase(),
        change,
        terminal: launcher == "nano",
        step,
        related: Vec::new(),
    }
}

/// What the played bundled knows: a player that takes subtitles along, a
/// cutter that takes the folder, a viewer, and an editor of text for the one
/// who asks for it. Links by `recipe` are the viewer's alone, and those by
/// `film` the player's and the cutter's.
fn known(kind: &str) -> Openers {
    let first = Some(Step::First);
    let apps = match kind {
        "video/mp4" => {
            let related = vec!["NAME.srt".into(), "NAME.vtt".into()];
            let player = Opener { related, ..opener("org.play/main", false, first) };
            let related = vec![".".into()];
            vec![player, Opener { related, ..opener("org.cut/main", true, None) }]
        }
        "image/png" => vec![opener("org.view/main", true, first)],
        "recipe" => vec![opener("org.view/main", false, first)],
        "film" => vec![opener("org.play/main", false, first), opener("org.cut/main", false, None)],
        "text/plain" | "text/x-shellscript" => vec![opener("nano", true, None)],
        _ => Vec::new(),
    };
    Openers { kind: kind.into(), words: format!("a {kind}"), apps: apps.into() }
}

fn play_bundled(stream: UnixStream) {
    let mut to = stream.try_clone().unwrap();
    let mut had = 0;
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        if let Some(run) = line.strip_prefix("run-of\t") {
            // 71 may read Git's settings, 72 may not, and 73 may once.
            had += u32::from(run == "73");
            let may = run == "71" || run == "73" && had == 1;
            let word = if may { "\tgit-settings" } else { "" };
            writeln!(to, "run\torg.view\t0a\tlaunched\t1{word}").unwrap();
            continue;
        }
        let kinds = match line.split('\t').collect::<Vec<_>>()[..] {
            ["openers", "desktop", kind, ..] => vec![known(kind)],
            ["openers", "desktop"] => ["video/mp4", "image/png", "text/plain"].map(known).into(),
            [openers::LINES] => {
                let history = Opener {
                    related: vec![format!("{}.git", openers::HOLDS)],
                    ..opener("org.view/main@file-history", false, None)
                };
                vec![
                    Openers {
                        apps: [opener("org.view/main@file-count", false, None)].into(),
                        ..known("text/plain")
                    },
                    Openers { apps: [history].into(), ..known("inode/directory") },
                ]
            }
            _ => panic!("{line:?}"),
        };
        to.write_all(&openers::write(&kinds)).unwrap();
    }
}

impl World {
    fn new(name: &str) -> World {
        let folder = Folder::new(&format!("tasks-{name}"));
        let root = folder.0.canonicalize().unwrap();
        for made in ["home/.local/state/files", "home/downloads", "home/film"] {
            fs::create_dir_all(root.join(made)).unwrap();
        }
        let path = |name: &str| root.join(name).to_str().unwrap().to_owned();
        let (changed, hears) = channel();
        let none = root.join("none");
        let common = Common {
            hands: Hands::new([].into(), changed.clone()),
            drafts: Drafts::new(<_>::default(), changed.clone()),
            recents: Recents::new(Vec::new(), (none.clone(), none), changed),
            home: path("home"),
            state: path("home/.local/state/files"),
            now: || NOW,
            runners: <_>::default(),
        };
        let bundled = Bundled::by(|| {
            let (ours, theirs) = UnixStream::pair()?;
            thread::spawn(move || play_bundled(theirs));
            Ok(ours)
        });
        let versions = versions::Versions::new(versions::tests::given(&root));
        let authd = Authd::at(&folder.0.join("authd"));
        let saves = Saves::new(authd, &common.home);
        let checks = Checks::default();
        let handing = Handing { common, bundled: Arc::new(bundled), saves, checks, versions };
        World { folder, handing, _changed: Mutex::new(hears) }
    }

    fn path(&self, name: &str) -> String {
        self.folder.0.canonicalize().unwrap().join("home").join(name).to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) -> String {
        fs::write(self.path(name), text).unwrap();
        self.path(name)
    }

    fn file(&self, name: &str) -> tickets::File {
        tickets::File { place: self.path(name), change: true, copy: false }
    }

    /// Hands the folder or file `name` to the app `who`, and gives how it has
    /// it.
    fn hand(&self, who: &Who, name: &str, folder: bool) -> Entry {
        let place = self.path(name);
        let entry = Entry {
            place,
            folder,
            change: true,
            along: Vec::new(),
            used: NOW,
            copy: false,
            in_place: false,
            goes: false,
        };
        let key = &who.app().unwrap().key;
        self.handing.common.hands.hand(key, None, vec![entry.clone()]).unwrap();
        entry
    }

    /// The person's settings and launchers in a folder of their own, to which
    /// links lead from where they are looked for.
    fn dotfiles(&self) {
        for folder in ["dotfiles/config", "dotfiles/launchers", ".local/share"] {
            fs::create_dir_all(self.path(folder)).unwrap();
        }
        symlink("dotfiles/config", self.path(".config")).unwrap();
        symlink("../../dotfiles/launchers", self.path(".local/share/launchers")).unwrap();
        for file in ["config/desktop.json", "config/app.json", "mine.json", "launchers/run.json"] {
            self.write(&format!("dotfiles/{file}"), "{}");
        }
    }

    /// Does `task` for `who`, and gives what the service goes on with, and
    /// the answers, with what can be read of each descriptor beside them.
    fn does(
        &self,
        who: &Who,
        task: Task,
        beside: Vec<OwnedFd>,
    ) -> (Option<Came>, Vec<Answer>, Vec<String>) {
        let outbox = Arc::new(Outbox::default());
        let (ours, theirs) = UnixStream::pair().unwrap();
        let writes = thread::spawn({
            let outbox = outbox.clone();
            move || outbox.write_to(&theirs)
        });
        let request = Request { who: who.clone(), id: 7, beside, outbox: outbox.clone() };
        let came = self.handing.does(task, request);
        outbox.finish();
        let (mut answers, mut texts) = (Vec::new(), Vec::new());
        let mut reader = Reader::default();
        loop {
            while let Some(line) = reader.line().unwrap() {
                let answered: Answered = serde_json::from_slice(line).unwrap();
                assert_eq!(answered.id, 7);
                let ask::Answer::App(answer) = answered.answer else { panic!("{answered:?}") };
                for descriptor in reader.beside(answer.beside()).unwrap() {
                    let mut file = File::from(descriptor);
                    assert!(file.write_all(b"x").is_err(), "it is to be read alone");
                    let mut text = String::new();
                    file.read_to_string(&mut text).unwrap();
                    texts.push(text);
                }
                answers.push(answer);
            }
            if !reader.receive(ours.as_fd()).unwrap() {
                break;
            }
        }
        writes.join().unwrap();
        (came, answers, texts)
    }

    fn rows(&self, who: &Who, task: Task) -> (Vec<file_work::apps::Handed>, Vec<String>) {
        let (came, answers, texts) = self.does(who, task, Vec::new());
        assert!(came.is_none());
        let rows = answers.into_iter().flat_map(|answer| match answer {
            Answer::Handed(group) => group.rows,
            other => panic!("{other:?}"),
        });
        (rows.collect(), texts)
    }

    fn opens(&self, who: &Who, files: &[&str], with: Option<&str>) -> Opens {
        let files = files.iter().map(|file| Named { named: (*file).into(), file: self.file(file) });
        let with = with.map(With::of);
        let files = files.collect();
        let task = Task::Open { files, with, read_only: false, desktop: None, by: None };
        let (_, mut answers, _) = self.does(who, task, Vec::new());
        match answers.remove(0) {
            Answer::Opens(opens) => opens,
            other => panic!("{other:?}"),
        }
    }
}

fn app(id: &str) -> Who {
    let app = App {
        key: AppKey { id: id.into(), key: "0a".into() },
        run: 71,
        network: true,
        git_settings: false,
        in_place: false,
    };
    Who::App(Arc::new(app))
}

const PERSON: Who = Who::Person(9);

fn failed(why: Why) -> [Answer; 1] {
    [Answer::Refused(Refused::Failed(why))]
}

#[test]
fn what_the_person_chose_comes_with_descriptors_to_read_it_by() {
    let world = World::new("chosen");
    let files: Vec<String> = (0..=BESIDE_MAX)
        .map(|i| world.write(&format!("downloads/{i}.txt"), i.to_string()))
        .collect();
    symlink(world.path("downloads/0.txt"), world.path("link")).unwrap();
    let chosen = [files.clone(), vec![world.path("link")]].concat();
    let task = |files| Task::Chosen { how: How::Many, files };
    let (rows, texts) = world.rows(&app("org.view"), task(chosen));
    assert_eq!(rows.len(), BESIDE_MAX + 2);
    assert_eq!((texts[0].as_str(), texts[BESIDE_MAX].as_str()), ("0", "64"));
    assert_eq!(
        (rows[1].path.as_str(), rows[1].place.as_ref()),
        ("/documents/2/1.txt", Some(&files[1]))
    );
    assert!(rows.iter().all(|row| row.descriptor && row.change && !row.folder && !row.copy));
    // The link leads to what it led to when it was chosen.
    assert_eq!(rows[BESIDE_MAX + 1], rows[0]);
    let key = &app("org.view").app().unwrap().key.clone();
    assert_eq!(world.handing.common.hands.chose_in(key), Some(world.path("downloads")));
    assert_eq!(world.handing.common.recents.since(None, NOW).len(), BESIDE_MAX + 1);

    // A program outside a sandbox opens them itself.
    let (rows, texts) = world.rows(&PERSON, task(files[..1].to_vec()));
    assert_eq!((rows[0].path.as_str(), rows[0].place.as_ref()), (files[0].as_str(), None));
    assert!(texts.is_empty());
}

#[test]
fn a_place_to_save_to_need_not_be_there_and_a_folder_is_one() {
    let world = World::new("places");
    let view = app("org.view");
    let save =
        |name: &str| Task::Chosen { how: How::Save("a".into()), files: vec![world.path(name)] };
    let (rows, _) = world.rows(&view, save("downloads/new.png"));
    assert_eq!((rows[0].path.as_str(), rows[0].descriptor), ("/documents/1/new.png", false));
    assert!(world.handing.common.recents.since(None, NOW).is_empty(), "nothing was saved yet");
    let (_, answers, _) = world.does(&view, save("nowhere/new.png"), Vec::new());
    assert_eq!(answers, failed(Why::Missing));

    let folder = |name: &str| Task::Chosen { how: How::Folder, files: vec![world.path(name)] };
    let (rows, _) = world.rows(&view, folder("film"));
    assert!(rows[0].folder && rows[0].change && !rows[0].descriptor);
    let file = world.write("film/a.txt", "");
    let (_, answers, _) = world.does(&view, folder("film/a.txt"), Vec::new());
    assert_eq!(answers, failed(Why::Missing), "it is a file");
    let task = Task::Chosen { how: How::One, files: vec![world.path("film")] };
    assert_eq!(world.does(&view, task, Vec::new()).1, failed(Why::Missing), "{file} is not it");

    let reads = Task::Chosen { how: How::FolderToRead, files: vec![world.path("film")] };
    let (rows, _) = world.rows(&app("org.reader"), reads);
    assert!(rows[0].folder && !rows[0].change);
}

#[test]
fn what_is_chosen_is_looked_at_before_the_chooser_closes() {
    let world = World::new("check");
    let check = |how: How, name: &str, over: Option<Seen>| {
        let task = Task::Check { chooser: 3, how, files: vec![world.path(name)], over };
        let (came, answers, _) = world.does(&PERSON, task, Vec::new());
        assert!(answers.is_empty());
        let Some(Came::Checked { chooser: 3, files }) = came else { panic!("{came:?}") };
        files.map(|files| assert_eq!(files, [world.path(name)])).err()
    };
    let failed = |why| Some(Refused::Failed(why));
    world.write("film/a.txt", "a");
    assert_eq!(check(How::One, "film/a.txt", None), None);
    assert_eq!(check(How::One, "film/gone.txt", None), failed(Why::Missing));
    assert_eq!(check(How::Folder, "film/a.txt", None), failed(Why::Missing));
    assert_eq!(check(How::Folder, "film", None), None);

    let save = || How::Save("a".into());
    let seen = || Some(Seen::from(&fs::metadata(world.path("film/a.txt")).unwrap()));
    assert_eq!(check(save(), "film/new.txt", None), None);
    // One that came while the person looked is not replaced unasked, nor one
    // that has something else in it by now.
    assert_eq!(check(save(), "film/a.txt", None), failed(Why::Taken));
    let was = seen();
    assert_eq!(check(save(), "film/a.txt", was), None);
    world.write("film/a.txt", "longer");
    assert_eq!(check(save(), "film/a.txt", was), failed(Why::Changed));
    assert_eq!(check(save(), "film/a.txt", seen()), None);
    fs::remove_file(world.path("film/a.txt")).unwrap();
    assert_eq!(check(save(), "film/a.txt", was), None);
    assert!(world.handing.common.hands.held(|_| true).is_empty(), "nothing is handed over");
}

#[test]
fn some_things_are_in_nobodys_hands() {
    let world = World::new("never");
    let state = world.write(".local/state/files/recent.json", "[]");
    let socket = world.path("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    for (place, why) in [
        ("/".to_owned(), Why::Denied),
        (state, Why::Denied),
        (world.path(".local/state/files"), Why::Denied),
        (socket, Why::Special),
        (world.path("none"), Why::Missing),
    ] {
        let file = tickets::File { place: place.clone(), change: false, copy: false };
        let (_, answers, _) = world.does(&app("org.view"), Task::Give(vec![file]), Vec::new());
        assert_eq!(answers, failed(why), "{place}");
    }
    // A link that an app has put where a file was is not followed.
    symlink(world.write("secret", "s"), world.path("film/a.png")).unwrap();
    let give = Task::Give(vec![world.file("film/a.png")]);
    assert_eq!(world.does(&PERSON, give, Vec::new()).1, failed(Why::Missing));
    symlink(world.path("downloads"), world.path("film/in")).unwrap();
    world.write("downloads/b.png", "b");
    let give = Task::Give(vec![world.file("film/in/b.png")]);
    let (_, answers, _) = world.does(&app("org.view"), give, Vec::new());
    assert!(matches!(answers[..], [Answer::Refused(Refused::Failed(_))]), "{answers:?}");
    assert!(world.handing.common.hands.held(|_| true).is_empty());
}

#[test]
fn a_file_that_an_app_makes_for_a_drag_is_a_copy_of_its_own() {
    let world = World::new("made");
    let view = app("org.view");
    let from = File::open(world.write("mine", "drawn")).unwrap();
    let make =
        |names: &[&str]| Task::Make(names.iter().map(|n| Source::Made((*n).into())).collect());
    let (came, answers, _) = world.does(&view, make(&["a.png"]), vec![from.into()]);
    let Some(Came::Made(Ok(files))) = came else { panic!("{came:?}") };
    assert!(answers.is_empty() && files[0].copy && files[0].change);
    assert_eq!(fs::read_to_string(&files[0].place).unwrap(), "drawn");
    let rights = fs::metadata(&files[0].place).unwrap().permissions().mode();
    assert_eq!(rights & 0o777, 0o600);
    // It is given to one who does not hear where docd keeps it, and is gone
    // when that one ends.
    let two = app("org.two");
    let tree_app = two.app().unwrap();
    world.handing.common.hands.begins(tree_app);
    let (rows, texts) = world.rows(&two, Task::Give(files.clone()));
    assert_eq!((rows[0].place.as_ref(), rows[0].copy, texts[0].as_str()), (None, true, "drawn"));
    assert!(world.handing.common.recents.since(None, NOW).is_empty());
    assert_eq!(world.handing.common.hands.ended(71), [files[0].place.clone()]);

    let folder = world.path(".local/state/files/copies");
    fs::remove_dir_all(&folder).unwrap();
    for name in ["", ".", "..", "a/b", "/etc/x", "a\nb"] {
        let from = File::open(world.path("mine")).unwrap();
        let other = File::open(world.path("mine")).unwrap();
        let beside = vec![other.into(), from.into()];
        let (came, ..) = world.does(&view, make(&["good", name]), beside);
        assert!(matches!(came, Some(Came::Made(Err(Refused::Failed(Why::Name))))), "{name:?}");
    }
    let (pipe, _to) = std::io::pipe().unwrap();
    let (came, ..) = world.does(&view, make(&["pipe"]), vec![pipe.into()]);
    assert!(matches!(came, Some(Came::Made(Err(Refused::Failed(Why::Special))))));
    let (came, ..) = world.does(&view, make(&["none"]), Vec::new());
    assert!(matches!(came, Some(Came::Made(Err(Refused::NotYours)))));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "nothing is left of these");
    tidy(std::path::Path::new(&folder))();
}

#[test]
fn a_copy_that_cannot_be_made_leaves_none_of_the_others() {
    let world = World::new("anew");
    world.write("mine", "drawn");
    let copy = |name: &str| {
        let file = tickets::File { copy: true, ..world.file(name) };
        Named { named: world.path(name), file }
    };
    let left = || fs::read_dir(world.path(".local/state/files/copies")).unwrap().count();
    assert_eq!(world.handing.anew(vec![copy("mine")]).unwrap().len(), 1);
    assert_eq!(left(), 1);
    let refused = world.handing.anew(vec![copy("mine"), copy("gone")]).unwrap_err();
    assert!(matches!(refused, Refused::Failed(_)), "{refused:?}");
    assert_eq!(left(), 1);
}

#[test]
fn each_file_goes_to_the_app_that_opens_it() {
    let world = World::new("opens");
    world.write("a.png", b"\x89PNG\r\n\x1a\n");
    world.write("b.png", b"\x89PNG\r\n\x1a\n");
    world.write("c.txt", "text");
    world.write("d.sh", "#!/bin/sh\n");
    fs::set_permissions(world.path("d.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    let opens =
        world.opens(&PERSON, &["a.png", "c.txt", "b.png", "d.sh", "gone.png", "film"], None);
    let [start] = &opens.starts[..] else { panic!("{opens:?}") };
    assert_eq!(start.with, With::of("org.view/main"));
    assert_eq!(start.files, ["/documents/1/a.png", "/documents/2/b.png"]);
    let left = |file: &str, why| NotOpened { file: file.into(), why };
    let known = [
        left("c.txt", NotOpenedWhy::NoApp("text/plain".into())),
        left("d.sh", NotOpenedWhy::Acts("text/x-shellscript".into())),
        left("gone.png", NotOpenedWhy::Failed(Why::Missing)),
        left("film", NotOpenedWhy::NoApp("inode/directory".into())),
    ];
    assert_eq!(opens.left, known);
    let used: Vec<Recent> = world.handing.common.recents.since(None, NOW);
    assert!(used.iter().all(|recent| recent.app.as_deref() == Some("org.view")));

    // With an app of the person's choice: what it does not name as well.
    let opens = world.opens(&PERSON, &["c.txt", "d.sh"], Some("nano"));
    assert_eq!(opens.starts[0].files, [world.path("c.txt"), world.path("d.sh")]);
    assert!(opens.starts[0].terminal && opens.left.is_empty());
    let opens = world.opens(&PERSON, &["c.txt", "film"], Some("org.view"));
    assert_eq!(opens.starts[0].files, ["/documents/3/c.txt", "/documents/4/film"]);
    let task = Task::Open {
        files: vec![Named { named: "c".into(), file: world.file("c.txt") }],
        with: Some(With::of("org.none")),
        read_only: false,
        desktop: None,
        by: None,
    };
    assert_eq!(world.does(&PERSON, task, Vec::new()).1, [Answer::Refused(Refused::NoApp)]);
}

#[test]
fn a_line_of_the_menu_of_files_gets_the_files_that_it_is_for_and_no_others() {
    let world = World::new("lines");
    world.write("a.txt", "one two");
    world.write("a.png", b"\x89PNG\r\n\x1a\n");
    let count = "org.view/main@file-count";
    let opens = world.opens(&PERSON, &["a.txt", "a.png", "film"], Some(count));
    let [start] = &opens.starts[..] else { panic!("{opens:?}") };
    assert_eq!(start.with, With::of(count));
    assert_eq!(start.files, ["/documents/1/a.txt"]);
    let left = |file: &str, kind: &str| NotOpened {
        file: file.into(),
        why: NotOpenedWhy::NoApp(kind.into()),
    };
    assert_eq!(opens.left, [left("a.png", "image/png"), left("film", "inode/directory")]);
    // Only what the app's manifest has is a line of it, and only the person
    // chooses one.
    let draw = app("org.draw");
    for (who, asked) in [
        (&PERSON, "org.view/main@file-other"),
        (&PERSON, "org.none/main@file-count"),
        (&PERSON, "org.view/main@sign-in"),
        (&draw, count),
    ] {
        let task = Task::Open {
            files: vec![Named { named: "a".into(), file: world.file("a.txt") }],
            with: Some(With::of(asked)),
            read_only: false,
            desktop: None,
            by: None,
        };
        let answers = world.does(who, task, Vec::new()).1;
        assert_eq!(answers, [Answer::Refused(Refused::NoApp)], "{asked}");
    }
}

#[test]
fn a_line_for_folders_that_hold_an_entry_gets_such_a_folder_and_no_other() {
    let world = World::new("folder-lines");
    let history = "org.view/main@file-history";
    // What is above the home is nobody's folder, as the menu has it.
    world.write("../.git", "gitdir: elsewhere");
    let opens = world.opens(&PERSON, &["film"], Some(history));
    assert_eq!(opens.starts, []);
    assert_eq!(opens.left.len(), 1);
    // The entry of a folder above it counts too.
    world.write(".git", "gitdir: elsewhere");
    let opens = world.opens(&PERSON, &["film"], Some(history));
    assert_eq!(opens.left, []);
    let [start] = &opens.starts[..] else { panic!("{opens:?}") };
    assert_eq!(start.with, With::of(history));
}

#[test]
fn an_app_may_change_a_file_it_opens_if_it_edits_it_and_the_person_lets_it() {
    let world = World::new("rights");
    world.write("a.png", b"\x89PNG\r\n\x1a\n");
    world.write("film/a.mp4", "film");
    let changes = |read_only: bool, change: bool, name: &str| {
        let file = tickets::File { change, ..world.file(name) };
        let files = vec![Named { named: "x".into(), file }];
        let task = Task::Open { files, with: None, read_only, desktop: None, by: None };
        let (_, answers, _) = world.does(&PERSON, task, Vec::new());
        let [Answer::Opens(opens)] = &answers[..] else { panic!("{answers:?}") };
        let path = &opens.starts[0].files[0];
        let held = world.handing.common.hands.held(|_| true);
        held.iter().find(|held| held.path == *path).unwrap().change
    };
    assert!(changes(false, true, "a.png"));
    assert!(!changes(true, true, "a.png"), "to be read only");
    assert!(!changes(false, false, "a.png"), "the app that asks may not");
    assert!(!changes(false, true, "film/a.mp4"), "a player");
}

#[test]
fn a_film_brings_its_subtitles_and_a_project_its_folder() {
    let world = World::new("along");
    for name in ["film/a.mp4", "film/a.srt", "film/b.vtt", "downloads/a.mp4", "a.mp4"] {
        world.write(name, "x");
    }
    fs::create_dir(world.path("film/a.vtt")).unwrap();
    let opens = world.opens(&PERSON, &["film/a.mp4"], Some("org.play"));
    assert_eq!(opens.starts[0].files, ["/documents/1/a.mp4"]);
    let play = AppKey { id: "org.play".into(), key: "0a".into() };
    let entry = world.handing.common.hands.entry(&play, 1).unwrap();
    assert_eq!((entry.along, entry.folder), (vec!["a.srt".to_owned()], false));

    let opens = world.opens(&PERSON, &["film/a.mp4"], Some("org.cut"));
    assert_eq!(opens.starts[0].files, ["/documents/1/film/a.mp4"]);
    // In a folder of everything the project comes alone.
    for name in ["downloads/a.mp4", "a.mp4"] {
        let opens = world.opens(&PERSON, &[name], Some("org.cut"));
        assert_eq!(opens.starts[0].files[0].matches('/').count(), 3, "{name}");
    }
    // The chooser says so before, and the choice does so.
    let along = |id: &str| {
        let key = AppKey { id: id.into(), key: "0a".into() };
        let task = Task::Along(key, vec![world.path("film/a.mp4")]);
        world.does(&PERSON, task, Vec::new()).1
    };
    let one = |name: &str, folder| [Answer::Along(vec![Along { path: world.path(name), folder }])];
    assert_eq!(along("org.play"), one("film/a.srt", false));
    assert_eq!(along("org.cut"), one("film", true));
    assert_eq!(along("org.view"), [Answer::Along(Vec::new())]);
    let task = Task::Chosen { how: How::One, files: vec![world.path("film/a.mp4")] };
    let (rows, texts) = world.rows(&app("org.cut"), task);
    assert_eq!((rows[0].path.as_str(), rows[0].folder), ("/documents/1/film/a.mp4", false));
    assert_eq!(
        (rows[0].place.as_ref(), &texts[..]),
        (Some(&world.path("film/a.mp4")), &["x".to_owned()][..])
    );
}

#[test]
fn an_app_gets_no_folder_and_nothing_else_by_opening_its_own_file() {
    let world = World::new("own");
    for name in ["film/a.mp4", "film/a.srt"] {
        world.write(name, "x");
    }
    let opens = |with: &str| world.opens(&app("org.draw"), &["film/a.mp4"], Some(with)).starts;
    let alone = |with: &str| {
        let path = opens(with)[0].files[0].clone();
        let key = AppKey { id: with.into(), key: "0a".into() };
        let found = world.handing.common.hands.find(&key, &path).unwrap();
        assert!(!found.entry.folder && found.entry.along.is_empty(), "{found:?}");
    };
    alone("org.cut");
    alone("org.play");
    // What it has itself it can hand on.
    let folder = tickets::File { place: world.path("film"), change: true, copy: false };
    world.does(&app("org.draw"), Task::Give(vec![folder]), Vec::new());
    assert_eq!(opens("org.cut")[0].files[0].matches('/').count(), 4, "the folder came along");
}

#[test]
fn what_a_program_opens_for_an_app_is_held_to_what_the_app_has() {
    let world = World::new("opens-for");
    for name in ["film/a.mp4", "film/a.srt", "film/b.mp4"] {
        world.write(name, "x");
    }
    world.write("a.png", b"\x89PNG\r\n\x1a\n");
    let key = |id: &str| AppKey { id: id.into(), key: "0a".into() };
    let opens = |by: &str, name: &str, with: Option<&str>| {
        let files = vec![Named { named: name.into(), file: world.file(name) }];
        let with = with.map(|app| With { app: app.into(), launcher: None, way: None });
        let by = Some(key(by));
        let task = Task::Open { files, with, read_only: false, desktop: None, by };
        let (_, mut answers, _) = world.does(&PERSON, task, Vec::new());
        let Answer::Opens(opens) = answers.remove(0) else { panic!() };
        opens
    };
    // It gets nothing that it does not have.
    for (by, name, with) in [
        ("org.play", "film/a.mp4", None),
        ("org.cut", "film/a.mp4", Some("org.cut")),
        ("org.view", "a.png", None),
    ] {
        let opens = opens(by, name, with);
        assert_eq!(opens.left, [NotOpened { file: name.into(), why: NotOpenedWhy::Asks }]);
        assert!(opens.starts.is_empty());
        assert!(world.handing.common.hands.held(|app| *app == key(by)).is_empty(), "{by}");
    }
    // Another app gets the file, and nothing with it.
    let path = opens("org.draw", "film/a.mp4", Some("org.cut")).starts[0].files[0].clone();
    let found = world.handing.common.hands.find(&key("org.cut"), &path).unwrap();
    assert!(!found.entry.folder && found.entry.change, "{found:?}");
    // What it may only read it does not get to change.
    let entry = Entry {
        place: world.path("a.png"),
        folder: false,
        change: false,
        along: Vec::new(),
        used: NOW,
        copy: false,
        in_place: false,
        goes: false,
    };
    assert!(world.handing.common.hands.hand(&key("org.view"), None, vec![entry]).is_some());
    assert_eq!(opens("org.view", "a.png", None).starts[0].files, ["/documents/1/a.png"]);
    assert!(!world.handing.common.hands.has(&key("org.view"), &world.path("a.png"), true));
    // No link leads further than the program that asks said.
    symlink(world.path("film/b.mp4"), world.path("film/c.mp4")).unwrap();
    let left = &opens("org.draw", "film/c.mp4", None).left[0].why;
    assert_eq!(*left, NotOpenedWhy::Failed(Why::Missing));
}

#[test]
fn an_app_moves_to_the_trash_only_what_it_reaches_without_a_link() {
    let world = World::new("trash");
    for folder in ["work", "secret"] {
        fs::create_dir(world.path(folder)).unwrap();
    }
    world.write("work/a", "x");
    world.write("secret/key", "x");
    symlink(world.path("secret"), world.path("work/link")).unwrap();
    let entry = Entry {
        place: world.path("work"),
        folder: true,
        change: true,
        along: Vec::new(),
        used: NOW,
        copy: false,
        in_place: false,
        goes: false,
    };
    let found = |beneath: &str| {
        let called = format!("/documents/1/work/{beneath}");
        (Found { number: 1, entry: entry.clone(), beneath: beneath.into() }, called)
    };
    let task = Task::Trash {
        found: vec![found("a"), found("link/key"), found("link")],
        left: vec![("/documents/2/x".into(), Refused::NotYours)],
    };
    let (came, ..) = world.does(&app("org.draw"), task, Vec::new());
    let Some(Came::Trash { named, left }) = came else { panic!("{came:?}") };
    let of = |name: &str| (world.path(name), format!("/documents/1/{name}"));
    assert_eq!(named, [of("work/a"), of("work/link")]);
    let left: Vec<_> = left.iter().map(|(path, _)| &**path).collect();
    assert_eq!(left, ["/documents/2/x", "/documents/1/work/link/key"]);
}

#[test]
fn a_link_in_a_folder_of_an_app_leads_no_app_out_of_it() {
    let world = World::new("links");
    symlink(world.write("secret.png", b"\x89PNG\r\n\x1a\n"), world.path("film/a.png")).unwrap();
    let opens = world.opens(&app("org.draw"), &["film/a.png"], None);
    assert!(opens.starts.is_empty());
    assert_eq!(opens.left[0].why, NotOpenedWhy::Failed(Why::Missing));
    // The person's own link opens what it leads to.
    let opens = world.opens(&PERSON, &["film/a.png"], None);
    assert_eq!(opens.starts[0].files, ["/documents/1/secret.png"]);
}

#[test]
fn a_program_is_told_what_opens_a_file() {
    let world = World::new("openers");
    let ask = |name: &str| {
        let (_, answers, _) = world.does(&PERSON, Task::Openers(world.path(name)), Vec::new());
        match answers.into_iter().next() {
            Some(Answer::Openers(openers)) => openers,
            other => panic!("{other:?}"),
        }
    };
    world.write("a.mp4", "x");
    let film = ask("a.mp4");
    assert_eq!((film.kind.as_str(), film.words.as_str()), ("video/mp4", "a video/mp4"));
    let apps: Vec<_> =
        film.apps.iter().map(|app| (&*app.with.app, app.first, app.confined)).collect();
    assert_eq!(apps, [("org.play", true, true), ("org.cut", false, true)]);
    // Nothing opens a program by itself, though an editor of text can.
    world.write("a.sh", "#!/bin/sh\n");
    fs::set_permissions(world.path("a.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    let script = ask("a.sh");
    assert_eq!(script.kind, "text/x-shellscript");
    assert_eq!(script.words, "a text/x-shellscript");
    assert_eq!((&*script.apps[0].with.app, script.apps[0].first), ("nano", false));
}

/// Has a version of `file` kept, of what comes `beside` if something does.
fn keep(file: &str, why: Kept, beside: bool) -> Task {
    Task::Keep { file: file.into(), app: "org.draw".into(), why, beside }
}

#[test]
fn versions_are_kept_told_in_groups_and_read_by_a_descriptor() {
    let world = World::new("versions");
    let draw = app("org.draw");
    let file = world.path("film/a.txt");
    for number in 0..700 {
        world.write("film/a.txt", format!("text {number}"));
        assert_eq!(world.does(&draw, keep(&file, Kept::Saved, false), Vec::new()).1, [Answer::Ok]);
    }
    let versions = |who, file: &str| {
        let (_, answers, _) = world.does(who, Task::Versions(file.into()), Vec::new());
        let last = answers.len() - 1;
        let mut all = Vec::new();
        for (at, answer) in answers.into_iter().enumerate() {
            let Answer::Versions(Versions { rows, none: None }) = answer else {
                panic!("{answer:?}")
            };
            assert_eq!(rows.more, at < last);
            all.extend(rows.rows);
        }
        (all, last)
    };
    let (rows, groups) = versions(&draw, &file);
    assert_eq!(rows.len(), 700);
    assert!(groups > 0);
    let read = |id: &str| {
        let task = Task::Version { file: file.clone(), id: id.into() };
        let (_, answers, texts) = world.does(&draw, task, Vec::new());
        (answers, texts)
    };
    assert_eq!(
        read(&rows[0].id),
        (vec![Answer::Version(rows[0].clone())], vec!["text 699".into()])
    );
    assert_eq!(read(&rows[699].id).1, ["text 0"]);
    assert_eq!(read("7777").0, failed(Why::Missing));
    // What the person left out comes with the request, and is a file.
    let left_out = |beside: Option<OwnedFd>| {
        world.does(&draw, keep(&file, Kept::LeftOut, true), beside.into_iter().collect()).1
    };
    world.write("mine", "mine");
    assert_eq!(left_out(Some(File::open(world.path("mine")).unwrap().into())), [Answer::Ok]);
    assert_eq!(read(&versions(&draw, &file).0[0].id).1, ["mine"]);
    assert_eq!(left_out(Some(File::open("/dev/null").unwrap().into())), failed(Why::Special));
    assert_eq!(left_out(None), [Answer::Refused(Refused::NotYours)]);
    // Or it is what the file has, which the person is about to write over.
    let over = world.does(&draw, keep(&file, Kept::LeftOut, false), Vec::new()).1;
    assert_eq!(over, [Answer::Ok]);
    let newest = &versions(&draw, &file).0[0];
    assert_eq!((newest.why, &*read(&newest.id).1), (Some(Kept::LeftOut), &["text 699".into()][..]));
    // A program outside a sandbox may come by a link.
    symlink(world.path("film"), world.path("films")).unwrap();
    assert_eq!(versions(&PERSON, &world.path("films/a.txt")).0.len(), 702);
    // An app has no link in its hands: one was put there since.
    symlink("a.txt", world.path("film/link")).unwrap();
    let (_, answers, _) =
        world.does(&draw, keep(&world.path("film/link"), Kept::Saved, false), Vec::new());
    assert!(matches!(answers[..], [Answer::Refused(Refused::Failed(_))]), "{answers:?}");

    let chosen = || world.does(&draw, Task::Settings, Vec::new()).1;
    assert_eq!(chosen(), [Answer::Settings(apps::Settings::default())]);

    let (_, answers, _) = world.does(&PERSON, Task::VersionsUse, Vec::new());
    let [Answer::VersionsUse(used)] = &answers[..] else { panic!("{answers:?}") };
    assert_eq!((used.apps[0].app.as_str(), used.apps[0].count), ("org.draw", 702));
    assert!(used.most > used.bytes);
    let clear = Task::ClearVersions("org.draw".into());
    assert_eq!(world.does(&PERSON, clear, Vec::new()).1, [Answer::Ok]);
    // One group says that there is none.
    assert_eq!(versions(&draw, &file), (Vec::new(), 0));
}

#[test]
fn a_file_can_be_moved_where_nothing_is() {
    let world = World::new("moves");
    let draw = app("org.draw");
    world.write("film/a.txt", "a");
    world.write("film/b.txt", "b");
    symlink("a.txt", world.path("film/link")).unwrap();
    world.hand(&draw, "film", true);
    world.hand(&draw, "none", true);
    let moves = |from: &str, to: &str| {
        let moves = Moves { from: world.path(from), to: world.path(to), back: false };
        let (came, answers, _) = world.does(&draw, Task::Move(moves), Vec::new());
        assert!(answers.is_empty());
        let Some(Came::Moves(moves)) = came else { panic!("{came:?}") };
        if let Ok(Moves { from, .. }) = &moves {
            assert!(!world.handing.common.hands.begin_move(from), "it is on its way");
            world.handing.common.hands.is_moved(from, None);
        }
        moves.map(|moves| moves.to)
    };
    let failed = |why| Err(Refused::Failed(why));
    assert_eq!(moves("film/a.txt", "film/c.txt"), Ok(world.path("film/c.txt")));
    // The same name in other letters is the file's own, if it is that file.
    assert_eq!(moves("film/a.txt", "film/A.txt"), Ok(world.path("film/A.txt")));
    assert_eq!(moves("film/a.txt", "film/b.txt"), failed(Why::Taken));
    fs::hard_link(world.path("film/a.txt"), world.path("film/d.txt")).unwrap();
    assert_eq!(moves("film/a.txt", "film/d.txt"), failed(Why::Taken));
    assert_eq!(moves("film/a.txt", "none/a.txt"), failed(Why::Missing));
    assert_eq!(moves("film/none.txt", "film/c.txt"), failed(Why::Missing));
    for other in ["film/link", "film"] {
        assert_eq!(moves(other, "film/c"), Err(Refused::NotAllowed), "{other}");
    }
    // Two at once.
    assert!(world.handing.common.hands.begin_move(&world.path("film/a.txt")));
    assert_eq!(moves("film/a.txt", "film/c.txt"), Err(Refused::Busy));
}

#[test]
fn what_the_desktop_goes_by_stays_where_it_is_when_an_app_asks_for_a_move() {
    let world = World::new("moves-guarded");
    let draw = app("org.draw");
    world.dotfiles();
    let all = world.hand(&draw, "dotfiles", true);
    let does = |task: Task| match world.does(&draw, task, Vec::new()).0 {
        Some(Came::Moves(moves)) => {
            if let Ok(Moves { from, .. }) = &moves {
                world.handing.common.hands.is_moved(from, None);
            }
            moves.map(|_| ())
        }
        came => panic!("{came:?}"),
    };
    let moves = |from: &str, to: &str| {
        let path = |name: &str| world.path(&format!("dotfiles/{name}"));
        does(Task::Move(Moves { from: path(from), to: path(to), back: false }))
    };
    let not_yours = || Err(Refused::NotYours);
    for (from, to) in [
        ("mine.json", "launchers/mine.json"),
        ("launchers/run.json", "launchers/other.json"),
        ("launchers/run.json", "run.json"),
        ("config/desktop.json", "config/old.json"),
        ("mine.json", "config/windowd.json"),
        // To a drive with FAT that is the same name.
        ("mine.json", "config/Windowd.json"),
        ("config/app.json", "config/.desktop.json.new"),
    ] {
        assert_eq!(moves(from, to), not_yours(), "{from} to {to}");
    }
    assert_eq!(moves("mine.json", "config/mine.json"), Ok(()), "all else is the app's to move");

    // What it threw away does not come back there either.
    let bin = world.path(".local/share/Trash");
    for made in ["files", "info"] {
        fs::create_dir_all(format!("{bin}/{made}")).unwrap();
    }
    for name in ["launchers/old.json", "config/windowd.json", "config/old.json"] {
        let (was, file) = (world.path(&format!("dotfiles/{name}")), name.replace('/', "-"));
        fs::write(format!("{bin}/files/{file}"), "{}").unwrap();
        let info = format!("[Trash Info]\nPath={was}\nDeletionDate=2026-12-20T10:00:00\n");
        fs::write(format!("{bin}/info/{file}.trashinfo"), info).unwrap();
        let back = does(Task::PutBack(was));
        assert_eq!(back, if name == "config/old.json" { Ok(()) } else { not_yours() }, "{name}");
    }

    // One file of the folder that it was handed by itself gets no such name
    // either.
    world.handing.common.hands.take_back("org.draw", &[all.place]);
    assert_eq!(moves("config/app.json", "config/old.json"), not_yours(), "it has it no more");
    world.hand(&draw, "dotfiles/config/app.json", false);
    assert_eq!(moves("config/app.json", "config/old.json"), Ok(()));
    assert_eq!(moves("config/app.json", "config/windowd.json"), not_yours());
    // A person may do as they like, with any program that is not confined.
    let (from, to) = (world.path("dotfiles/mine.json"), world.path(".config/windowd.json"));
    let task = Task::Move(Moves { from, to, back: false });
    let (came, ..) = world.does(&PERSON, task, Vec::new());
    assert!(matches!(came, Some(Came::Moves(Ok(_)))), "{came:?}");
}

#[test]
fn no_other_name_of_what_the_desktop_goes_by_can_be_moved_or_offered() {
    let world = World::new("names-guarded");
    let draw = app("org.draw");
    let volume = world.folder.0.canonicalize().unwrap().join("volume");
    fs::create_dir_all(volume.join("config")).unwrap();
    symlink(volume.join("config"), world.path(".config")).unwrap();
    fs::write(volume.join("config/windowd.json"), "{}").unwrap();
    // As on a drive that finds one file by two names.
    fs::hard_link(volume.join("config/windowd.json"), volume.join("config/WINDOW~1.JSO")).unwrap();
    let at = |name: &str| volume.join(name).to_str().unwrap().to_owned();
    let entry = Entry {
        place: volume.to_str().unwrap().to_owned(),
        folder: true,
        change: true,
        along: Vec::new(),
        used: NOW,
        copy: false,
        in_place: false,
        goes: false,
    };
    let key = &draw.app().unwrap().key;
    world.handing.common.hands.hand(key, None, vec![entry]).unwrap();
    let (from, to) = (at("config/WINDOW~1.JSO"), at("mine.json"));
    assert!(!world.handing.may_change(key, &from) && world.handing.may_change(key, &to));
    assert!(world.handing.is_guarded(&from) && !world.handing.is_guarded(&to));
    let task = Task::Move(Moves { from, to, back: false });
    let (came, ..) = world.does(&draw, task, Vec::new());
    assert!(matches!(came, Some(Came::Moves(Err(Refused::NotYours)))), "{came:?}");
}

#[test]
fn an_app_gives_nobody_the_right_to_change_what_the_desktop_goes_by() {
    let world = World::new("offers-guarded");
    let view = app("org.view");
    world.dotfiles();
    world.write("dotfiles/config/a.png", b"\x89PNG\r\n\x1a\n");
    world.write("dotfiles/launchers/a.png", b"\x89PNG\r\n\x1a\n");
    world.hand(&view, "dotfiles", true);
    let offers = |name: &str| {
        let make = Task::Make(vec![Source::At(world.file(&format!("dotfiles/{name}")))]);
        let (came, ..) = world.does(&view, make, Vec::new());
        let Some(Came::Made(Ok(files))) = came else { panic!("{came:?}") };
        files[0].change
    };
    let opens = |name: &str, with: &str| {
        let opens = world.opens(&view, &[&format!("dotfiles/{name}")], Some(with));
        assert!(opens.left.is_empty(), "{opens:?}");
        let key = AppKey { id: with.into(), key: "0a".into() };
        let hands = &world.handing.common.hands;
        hands.find(&key, &opens.starts[0].files[0]).unwrap().entry.change
    };
    assert!(offers("config/a.png") && !offers("launchers/a.png"));
    assert!(!offers("config/desktop.json"));
    // Whoever it is opened with does not change it either.
    for with in ["org.view", "org.cut"] {
        assert!(opens("config/a.png", with) && !opens("launchers/a.png", with), "{with}");
    }
    // Whoever may do all may offer all.
    let make = Task::Make(vec![Source::At(world.file("dotfiles/config/desktop.json"))]);
    let (came, ..) = world.does(&PERSON, make, Vec::new());
    assert!(matches!(&came, Some(Came::Made(Ok(files))) if files[0].change), "{came:?}");
}

#[test]
fn a_file_is_looked_at_again_once_nobody_changes_it() {
    let world = World::new("moves-again");
    let draw = app("org.draw");
    let key = &draw.app().unwrap().key;
    fs::create_dir_all(world.path("film/sub")).unwrap();
    fs::create_dir_all(world.path("else")).unwrap();
    for name in ["film/sub/a.txt", "else/a.txt"] {
        world.write(name, "a");
    }
    world.hand(&draw, "film", true);
    let hands = &world.handing.common.hands;
    // What the app changes still as it asks for the move.
    let changing = hands.change(key, 1).unwrap();
    let (from, to) = (world.path("film/sub/a.txt"), world.path("film/b.txt"));
    let came = thread::scope(|scope| {
        let task = Task::Move(Moves { from: from.clone(), to, back: false });
        let asks = scope.spawn(|| world.does(&draw, task, Vec::new()).0);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !hands.is_on_its_way(&from) {
            assert!(std::time::Instant::now() < until, "nobody moves it");
        }
        fs::rename(world.path("film/sub"), world.path("film/other")).unwrap();
        symlink(world.path("else"), world.path("film/sub")).unwrap();
        drop(changing);
        asks.join().unwrap()
    });
    assert!(matches!(came, Some(Came::Moves(Err(Refused::Failed(_))))), "{came:?}");
    assert!(hands.begin_move(&from), "it is not on its way");
}

#[test]
fn a_confined_app_gets_no_versions_by_their_content() {
    let mut world = World::new("found-again");
    let draw = app("org.draw");
    let count = |world: &World, who: &Who, name: &str| {
        let (_, answers, _) = world.does(who, Task::Versions(world.path(name)), Vec::new());
        let [Answer::Versions(versions)] = &answers[..] else { panic!("{answers:?}") };
        versions.rows.rows.len()
    };
    for text in ["one", "two"] {
        let file = world.write("letter", text);
        let kept = world.does(&draw, keep(&file, Kept::Opened, false), Vec::new()).1;
        assert_eq!(kept, [Answer::Ok]);
    }
    assert_eq!(count(&world, &draw, "letter"), 2);
    // The list is lost, and docd starts again.
    let store = fs::read_dir(world.path(".local/share/versions")).unwrap().next();
    fs::remove_file(store.unwrap().unwrap().path().join("index.json")).unwrap();
    let root = world.folder.0.canonicalize().unwrap();
    world.handing.versions = versions::Versions::new(versions::tests::given(&root));
    world.write("copy", "two");
    for (who, versions) in [(&draw, 0), (&PERSON, 2)] {
        assert_eq!(count(&world, who, "copy"), versions);
        assert_eq!(count(&world, who, "letter"), versions);
    }
}

#[test]
fn the_versions_have_followed_once_the_program_hears_of_its_new_place() {
    let world = World::new("moved");
    let draw = app("org.draw");
    let file = world.write("film/a.txt", "a");
    let versions = &world.handing.versions;
    versions.keep(&file, "org.draw", Kept::Saved, None, false).unwrap();
    let entry = Entry {
        place: world.path("film/b.txt"),
        folder: false,
        change: true,
        along: Vec::new(),
        used: NOW,
        copy: false,
        in_place: false,
        goes: false,
    };
    fs::rename(&file, &entry.place).unwrap();
    // Another file with the old name has none of them.
    world.write("film/a.txt", "another");
    let moved = Moved { from: file.clone(), to: entry.place.clone(), joins: false };
    let given = Given::of(Some(4), entry, String::new(), true);
    let (rows, texts) = world.rows(&draw, Task::Moved(vec![moved], Some(given)));
    assert_eq!((rows[0].path.as_str(), texts), ("/documents/4/b.txt", vec!["a".into()]));
    assert_eq!(versions.list(&world.path("film/b.txt"), false).unwrap().0.len(), 1);
    assert_eq!(versions.list(&file, false).unwrap().0.len(), 0);
    assert_eq!(world.does(&draw, Task::Moved(Vec::new(), None), Vec::new()).1, [Answer::Ok]);
}

#[test]
fn what_went_to_the_trash_last_is_put_back() {
    let world = World::new("back");
    let draw = app("org.draw");
    let place = world.path("film/a.txt");
    world.hand(&draw, "film", true);
    let bin = world.path(".local/share/Trash");
    for made in ["files", "info"] {
        fs::create_dir_all(format!("{bin}/{made}")).unwrap();
        fs::set_permissions(format!("{bin}/{made}"), fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let throws = |name: &str, from: &str, day: u8| {
        fs::write(format!("{bin}/files/{name}"), name).unwrap();
        let info = format!("[Trash Info]\nPath={from}\nDeletionDate=2026-12-{day}T10:00:00\n");
        fs::write(format!("{bin}/info/{name}.trashinfo"), info).unwrap();
    };
    let back = || {
        let (came, ..) = world.does(&draw, Task::PutBack(place.clone()), Vec::new());
        let Some(Came::Moves(moves)) = came else { panic!("{came:?}") };
        moves
    };
    let is_there = || world.does(&draw, Task::InTrash(place.clone()), Vec::new()).1;
    throws("other.txt", &world.path("film/other.txt"), 24);
    assert_eq!(back(), Err(Refused::Failed(Why::Missing)));
    assert_eq!(is_there(), [Answer::Refused(Refused::Failed(Why::Missing))]);
    throws("a.txt", &place, 12);
    throws("a.2.txt", &place, 23);
    throws("a.3.txt", &place, 14);
    let from = format!("{bin}/files/a.2.txt");
    // To ask is to move nothing.
    assert_eq!(is_there(), [Answer::Ok]);
    assert_eq!(back(), Ok(Moves { from, to: place.clone(), back: true }));
    world.write("film/a.txt", "new");
    assert_eq!(back(), Err(Refused::Failed(Why::Taken)));
}

#[test]
fn a_program_hears_whose_the_file_is_that_it_may_not_change() {
    let world = World::new("owner");
    let of = |place: String| {
        let file = tickets::File { place, change: true, copy: false };
        let (rows, _) = world.rows(&app("org.view"), Task::Give(vec![file]));
        (rows[0].owner.clone(), rows[0].change)
    };
    let mine = world.write("mine", "x");
    assert_eq!(of(mine.clone()), (None, true));
    // Root may write what is protected.
    let is_root = sysapi::process::uid() == 0;
    fs::set_permissions(&mine, fs::Permissions::from_mode(0o444)).unwrap();
    assert_eq!(of(mine), (None, is_root));
    // By the folder it is in: Dukovo's /etc is a link.
    let accounts = fs::canonicalize("/etc/passwd").unwrap();
    let theirs = of(accounts.to_str().unwrap().into());
    assert_eq!(theirs, if is_root { (None, true) } else { (Some("root".into()), false) });
}

#[test]
fn an_app_signs_in_with_links_that_are_its_own_alone() {
    let world = World::new("sign-in");
    let page = SignIn {
        address: "https://id.example.org/authorize".into(),
        callback: "org.view:/signed-in".into(),
        private: false,
        window: "w".into(),
    };
    let signs = |who: &Who, scheme: &str| {
        let task = Task::SignIn { sign_in: page.clone(), scheme: scheme.into() };
        let (came, answers, _) = world.does(who, task, Vec::new());
        assert_eq!(answers, []);
        let Some(Came::SignIn(may)) = came else { panic!("the service goes on with it") };
        may.map(|sign_in| assert_eq!(sign_in, page))
    };
    // By its ID, and as its manifest says.
    assert_eq!(signs(&app("org.view"), "org.view"), Ok(()));
    assert_eq!(signs(&app("org.view"), "recipe"), Ok(()));
    // By what is another app's, what two of them open, and what none does.
    for scheme in ["org.play", "film", "nothing"] {
        assert_eq!(signs(&app("org.view"), scheme), Err(Refused::NotYours), "{scheme}");
    }
    assert_eq!(signs(&app("org.play"), "film"), Err(Refused::NotYours));
    // Another publisher's app of the same ID is another app.
    let key = AppKey { id: "org.view".into(), key: "0b".into() };
    let other = Who::App(Arc::new(App {
        key,
        run: 72,
        network: true,
        git_settings: false,
        in_place: false,
    }));
    assert_eq!(signs(&other, "recipe"), Err(Refused::NotYours));
    // A program of the person's own can wait for any.
    assert_eq!(signs(&PERSON, "nothing"), Ok(()));
}

/// bundled says it anew for each reading.
#[test]
fn git_settings_are_told_while_bundled_says_that_the_app_may() {
    let world = World::new("git-settings");
    world.write(
        ".gitconfig",
        "[user]\nname = Ada\n[credential]\nhelper = SECRET\n[url \"https://SECRET@h/\"]\n\
         insteadOf = h:\n[include]\npath = broken-SECRET\n",
    );
    let told = |run| {
        let (came, answers, _) = world.does(&app("org.view"), Task::GitSettings(run), Vec::new());
        assert!(came.is_none());
        assert!(!format!("{answers:?}").contains("SECRET"), "{answers:?}");
        let [answer] = &answers[..] else { panic!("{answers:?}") };
        answer.clone()
    };
    let name = |answer| match answer {
        Answer::GitSettings(settings) => Ok(settings.usual.name),
        Answer::Refused(why) => Err(why),
        other => panic!("{other:?}"),
    };
    let ada = Ok(Some("Ada".to_owned()));
    assert_eq!(name(told(71)), ada);
    assert_eq!(name(told(72)), Err(Refused::NotAllowed));
    // Taking it back holds for the next reading.
    assert_eq!(name(told(73)), ada);
    assert_eq!(name(told(73)), Err(Refused::NotAllowed));
    // Settings that cannot be read are refused with no word of theirs.
    world.write("broken-SECRET", "machine SECRET\n");
    assert_eq!(name(told(71)), Err(Refused::Failed(Why::Unreadable)));
}
