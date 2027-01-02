// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Storage, with drives of the test's own and a docd and an authd
//! that the test plays.

use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex, MutexGuard};

use file_kit::index::{Does, Status};
use file_work::apps::{self, Held, Manage};
use file_work::ask::{
    Answer, Answered, Ask, Asked, Back, Doing, End, Hello, Refusal, Row, Say, Saying, State,
    Trashed,
};
use file_work::drives::{Drive, Kind, List, State as Is, Whose};
use file_work::inside;
use file_work::lines;
use file_work::plan::{Act, Moment};
use file_work::said::{Checked, Ended, Group, How, Left, Progress, Why};
use file_work::versions::{Drafted, VersionsUse};
use finding::ask::{Answer as Found, Ask as Find};
use finding::testing::{done, findd};

use super::*;

/// What a test's docd has and heard.
#[derive(Default)]
pub(super) struct Has {
    trashed: Vec<Trashed>,
    /// What the apps have in their hands.
    pub(super) held: Vec<Held>,
    /// Whether it does not say that.
    pub(super) held_is_kept_back: bool,
    /// Whether some of each app runs on, so that it has its folders still.
    pub(super) runs_on: bool,
    /// How many bytes the small pictures take.
    pictures: u64,
    /// Whether findd was asked to build its index again.
    built_again: bool,
    /// The room that versions take, and what was never saved.
    pub(super) room: VersionsUse,
    pub(super) drafts: Vec<Drafted>,
    /// How often it was to forget every file that was opened.
    pub(super) forgot: usize,
    /// What was asked, with its number and whom to answer.
    asked: Vec<(u32, Ask, UnixStream)>,
}

/// A docd that says what is in the Trash by itself, and all else when the
/// test does.
#[derive(Clone, Default)]
pub(super) struct Docd(Arc<Mutex<Has>>);

impl Docd {
    /// Listens at `socket`, with `trashed` in the Trash.
    pub(super) fn listen(socket: &Path, trashed: Vec<Trashed>) -> Docd {
        fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(socket).unwrap();
        let docd = Docd::default();
        docd.has().trashed = trashed;
        docd.has().pictures = 212_000_000;
        let its = docd.clone();
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let its = its.clone();
                std::thread::spawn(move || its.serve(stream));
            }
        });
        docd
    }

    pub(super) fn has(&self) -> MutexGuard<'_, Has> {
        self.0.lock().unwrap()
    }

    fn serve(&self, mut stream: UnixStream) {
        let mut read = BufReader::new(stream.try_clone().unwrap());
        let Ok(Some(hello)) = lines::read::<Hello>(&mut read) else { return };
        lines::write(&mut stream, &hello).unwrap();
        while let Ok(Some(Asked { id, ask })) = lines::read(&mut read) {
            let mut has = self.has();
            let answer = match &ask {
                Ask::Trash => {
                    Some(Answer::Trashed(Group { rows: has.trashed.clone(), more: false }))
                }
                Ask::Back => Some(Answer::Back(Box::default())),
                Ask::Jobs => Some(Answer::Jobs(Group { rows: Vec::new(), more: false })),
                Ask::Say(_) => Some(Answer::Ok),
                Ask::Inside(inside::Ask::Kept { clear }) => {
                    if *clear {
                        has.pictures = 0;
                    }
                    Some(Answer::Inside(inside::Answer::Kept(has.pictures)))
                }
                Ask::Manage(Manage::Held { .. }) => {
                    let held = Group { rows: has.held.clone(), more: false };
                    Some(if has.held_is_kept_back {
                        Answer::Refused(Refusal::TooMany)
                    } else {
                        Answer::App(apps::Answer::Held(held))
                    })
                }
                Ask::Manage(Manage::TakeBack { .. }) if has.runs_on => {
                    Some(Answer::App(apps::Answer::Refused(apps::Refused::StillRuns)))
                }
                Ask::Manage(Manage::TakeBack { app, files }) => {
                    let is_all = files.is_empty();
                    has.held
                        .retain(|held| held.app != *app || !(is_all || files.contains(&held.path)));
                    Some(Answer::App(apps::Answer::Ok))
                }
                Ask::Manage(Manage::VersionsUse) => {
                    Some(Answer::App(apps::Answer::VersionsUse(has.room.clone())))
                }
                Ask::Manage(Manage::ClearVersions { app }) => {
                    let mut cleared = has.room.apps.extract_if(.., |its| its.app == *app);
                    let bytes = cleared.next().map_or(0, |its| its.bytes);
                    drop(cleared);
                    has.room.bytes -= bytes;
                    Some(Answer::App(apps::Answer::Ok))
                }
                Ask::Manage(Manage::Forget { files }) if files.is_empty() => {
                    has.forgot += 1;
                    Some(Answer::App(apps::Answer::Ok))
                }
                Ask::Manage(Manage::Drafts) => {
                    let drafts = Group { rows: has.drafts.clone(), more: false };
                    Some(Answer::App(apps::Answer::Drafts(drafts)))
                }
                Ask::Manage(Manage::DropDraft { app, key, id }) => {
                    has.drafts.retain(|its| {
                        (&its.app, Some(&its.key), &its.draft.id) != (app, key.as_ref(), id)
                    });
                    Some(Answer::App(apps::Answer::Ok))
                }
                _ => None,
            };
            has.asked.push((id, ask, stream.try_clone().unwrap()));
            if let Some(answer) = answer
                && lines::write(&mut stream, &Answered { id, answer }).is_err()
            {
                return;
            }
        }
    }

    /// Answers the last request that `is` is true of.
    fn answer(&self, is: fn(&Ask) -> bool, answer: Answer) {
        let mut has = self.has();
        let (id, _, stream) = has.asked.iter_mut().rfind(|(_, ask, _)| is(ask)).unwrap();
        lines::write(stream, &Answered { id: *id, answer }).unwrap();
    }

    /// Whether something was asked that `is` is true of.
    fn heard(&self, is: impl Fn(&Ask) -> bool) -> bool {
        self.has().asked.iter().any(|(_, ask, _)| is(ask))
    }

    /// The Trash has nothing left, and docd says that its list changed.
    fn is_empty_now(&self) {
        self.has().trashed.clear();
        let undo = doing(9, Act::PutBack);
        let back = Back { undo: Some(undo), redo: None };
        self.answer(|ask| *ask == Ask::Back, Answer::Back(Box::new(back)));
    }
}

fn is_emptying(ask: &Ask) -> bool {
    matches!(ask, Ask::Empty { .. })
}

fn doing(id: u64, act: Act) -> Doing {
    Doing { id, act, count: 5, first: "a".into(), from: None, to: None, client: None }
}

/// The job with the number 7, which empties the Trash and has done `done` of
/// 5.
fn job(done: u64) -> Answer {
    let progress = Progress { done, of: 5, bytes: 0, bytes_of: 0, now: None, left_s: Some(20) };
    Answer::Row(Box::new(Row {
        doing: doing(7, Act::Empty),
        back: false,
        administrator: false,
        check: false,
        began: Moment(1_800_000_000, 0),
        state: State::Running,
        progress: Some(progress),
        left: 0,
    }))
}

/// What stops it.
const STOP: Say = Say { job: 7, say: Saying::Stop };

/// An emptying that ended and left `left` of 5.
fn ended(left: u64) -> Answer {
    let row = Left { path: "/x".into(), to: None, why: Why::Denied, entry: None };
    Answer::Ended(Box::new(End {
        act: None,
        ended: Ended {
            how: How::Done,
            done: 5 - left,
            of: 5,
            bytes: 0,
            stayed: 0,
            left,
            not_kept: Vec::new(),
            checked: Checked::No,
        },
        left: std::iter::repeat_n(row, usize::try_from(left).unwrap()).collect(),
        made: Vec::new(),
        went: Vec::new(),
    }))
}

pub(super) fn drive(name: Option<&str>, place: &str, kind: Kind, state: Is) -> Drive {
    Drive {
        name: name.map(str::to_owned),
        device: name.map_or("nvme0n1p2", |_| "sdb1").into(),
        place: matches!(state, Is::Open | Is::ReadOnly).then(|| place.to_owned()),
        kind,
        state,
        format: None,
        size: 59_600_000_000,
        maker: None,
        number: None,
        whose: Whose::Files,
    }
}

/// Five things in the Trash, one of them a folder at `folder` and two on
/// SANDISK.
fn five(folder: &Path) -> Vec<Trashed> {
    let item = |name: &str, drive: &str, size: u64| Trashed {
        at: format!("{}/files/{name}", if drive == "/" { "/x" } else { drive }),
        from: Some(format!("/users/alex/{name}")),
        when: Some("2026-12-23T17:04:09".into()),
        until: None,
        folder: false,
        size,
        drive: drive.into(),
    };
    let mut all = vec![
        item("a", "/", 40_000_000),
        item("b", "/", 60_000_000),
        item("c", "/volumes/SANDISK", 700_000_000),
        item("d", "/volumes/SANDISK", 500_000_000),
    ];
    let at = folder.to_str().unwrap().to_owned();
    all.push(Trashed { at, folder: true, size: 0, ..item("e", "/", 0) });
    all
}

/// The window on the page, with the main disk, a stick that is nearly full,
/// and `trashed` in the Trash.
fn on_storage(files: &str, trashed: impl FnOnce(&Path) -> Vec<Trashed>) -> (Stage, Docd) {
    let stick = drive(Some("SANDISK"), "/volumes/SANDISK", Kind::Usb, Is::Open);
    on_drives([drive(None, "/", Kind::System, Is::Open), stick], files, trashed)
}

/// The same, with these `drives`.
fn on_drives(
    drives: impl Into<Vec<Drive>>,
    files: &str,
    trashed: impl FnOnce(&Path) -> Vec<Trashed>,
) -> (Stage, Docd) {
    let folder = Folder::with("", "");
    let computer = folder.files().computer;
    fs::create_dir_all(computer.docd.parent().unwrap()).unwrap();
    let drives = List { drives: drives.into() };
    fs::write(&computer.drives.list, drives.write()).unwrap();
    if !files.is_empty() {
        fs::write(folder.files().files.1, files).unwrap();
    }
    let kept = folder.path().join("trash/e");
    fs::create_dir_all(&kept).unwrap();
    fs::File::create(kept.join("film")).unwrap().set_len(1_000_000).unwrap();
    let docd = Docd::listen(&computer.docd, trashed(&kept));
    // The copies of a home that is in one of its places.
    let place = std::env::temp_dir();
    fs::write(&computer.snap, format!("places = [{place:?}]\n")).unwrap();
    let its = docd.clone();
    findd(&computer.findd, move |ask| {
        if *ask != Find::Status {
            its.has().built_again = true;
            return vec![done(0)];
        }
        let status = Status { does: Does::Keeps, bytes: 214_000_000, ..Status::default() };
        vec![(0, Found::Status(Box::new(status)))]
    });
    let mut stage = Stage::opened(folder);
    stage.go("Storage");
    (stage, docd)
}

impl Stage {
    /// Settles until the row of the Trash says `words`.
    fn until_trash(&mut self, words: &str) {
        self.until(|app| app.find_id("storage.trash").text().contains(words));
    }

    /// Draws what comes until `done` holds, while the page waits for the end
    /// of something it asked for, which a window that settles does not have.
    pub(super) fn while_it_waits(&mut self, mut done: impl FnMut(&mut TestApp) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(&mut self.app) {
            assert!(Instant::now() < end, "it did not come to be");
            std::thread::sleep(Duration::from_millis(5));
            // What is said is asked of the window once it drew.
            self.app.announcements();
        }
    }
}

/// An authd that answers one request with `answer`, and gives what it was
/// asked.
pub(super) fn authd(stage: &Stage, answer: &'static str) -> std::thread::JoinHandle<String> {
    let listener = UnixListener::bind(stage.folder.files().computer.authd).unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        stream.read_to_string(&mut request).unwrap();
        stream.write_all(answer.as_bytes()).unwrap();
        request
    })
}

#[test]
fn the_free_room_is_asked_for_again_as_the_person_comes_back() {
    let stick = Folder::with("", "");
    let free = stick.path().join("free");
    fs::write(&free, "50000000000").unwrap();
    let place = stick.path().to_str().unwrap();
    let (mut stage, _docd) =
        on_drives([drive(Some("SANDISK"), place, Kind::Usb, Is::Open)], "", |_| Vec::new());
    let line = |app: &mut TestApp| app.find_containing(Role::Label, "60 GB").text();
    stage.until(|app| line(app) == "50 GB free of 60 GB");
    // What asked as the page opened can account for the first answer, and for
    // no more.
    for left in [40, 30, 20] {
        fs::write(&free, format!("{left}000000000")).unwrap();
        stage.app.go_and_come_back();
        stage.until(|app| line(app) == format!("{left} GB free of 60 GB"));
    }
}

#[test]
fn the_page_of_the_storage_as_it_is_drawn() {
    let (mut stage, _docd) = on_storage("", five);
    stage.until_trash("5 items, 1.2 GB of it on SANDISK");
    stage.until(|app| app.has(Role::Label, "214 MB") && app.has(Role::Label, "212 MB"));
    stage.until(|app| app.has(Role::Label, "Made every hour, kept for a month."));
    stage.app.snapshot("storage");
    stage.app.check_accessibility();
    let looks = Variants::one(Scheme::HighContrast, 100, Direction::LeftToRight)
        .union(Variants::one(Scheme::Light, 100, Direction::RightToLeft))
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    stage.app.snapshot_in("storage-looks", looks);
}

#[test]
fn the_trash_is_emptied_once_the_person_says_so_and_shows_how_far_it_is() {
    let (mut stage, docd) = on_storage("", five);
    stage.until_trash("5 items");
    stage.app.click(Role::Button, "Empty...");
    stage.app.settle();
    stage.app.expect(Role::Label, "5 items are deleted for good. This cannot be undone.");
    // Enter presses the button that deletes nothing.
    stage.app.press("Enter");
    stage.app.settle();
    assert!(!docd.heard(is_emptying));

    stage.app.click(Role::Button, "Empty...");
    stage.app.settle();
    stage.app.snapshot("storage-asks");
    stage.app.click(Role::Button, "Empty the Trash");
    stage.while_it_waits(|_| docd.heard(|ask| *ask == Ask::Empty { drive: None }));
    let row = |app: &mut TestApp| app.find_id("storage.trash").text();
    stage.while_it_waits(|app| row(app).contains("Being emptied"));
    assert!(!stage.app.find(Role::Button, "Empty...").is_enabled());

    // It takes a while: how far it is shows, and it can be stopped.
    docd.answer(is_emptying, Answer::Job(7));
    docd.answer(|ask| *ask == Ask::Jobs, job(2));
    stage.while_it_waits(|app| row(app).contains("20 seconds left"));
    stage.app.click(Role::Button, "Stop");
    stage.while_it_waits(|_| docd.heard(|ask| *ask == Ask::Say(STOP)));

    docd.answer(|ask| *ask == Ask::Jobs, Answer::NoRow(7));
    docd.answer(is_emptying, ended(0));
    docd.is_empty_now();
    stage.until_trash("Nothing is in it");
    let button = stage.app.find(Role::Button, "Empty...");
    assert_eq!((button.is_enabled(), button.reason()), (false, "Nothing is in it".to_owned()));
}

#[test]
fn an_emptying_that_another_program_asked_for_shows_too() {
    let (mut stage, docd) = on_storage("", five);
    stage.until_trash("5 items");
    docd.answer(|ask| *ask == Ask::Jobs, job(2));
    stage.until_trash("Being emptied. About 20 seconds left");
    stage.app.expect(Role::Button, "Stop");
    stage.app.snapshot("storage-empties");
}

#[test]
fn what_could_not_be_deleted_is_said_until_the_person_read_it() {
    let (mut stage, docd) = on_storage("", five);
    stage.until_trash("5 items");
    stage.app.click(Role::Button, "Empty...");
    stage.app.settle();
    stage.app.click(Role::Button, "Empty the Trash");
    stage.while_it_waits(|_| docd.heard(is_emptying));
    docd.answer(is_emptying, ended(2));
    stage.until_trash("5 items, ");
    let said = "3 of 5 deleted. 2 are not yours to change";
    stage.app.expect(Role::Alert, said);
    stage.app.click(Role::Button, "Close");
    stage.app.settle();
    stage.app.expect_none(Role::Alert, said);
}

#[test]
fn a_drive_is_ejected_after_the_question_about_its_trash() {
    let (mut stage, docd) = on_storage("", five);
    stage.until_trash("on SANDISK");
    let asked = authd(&stage, "ok\n");
    stage.app.click(Role::Button, "Eject SANDISK");
    stage.app.settle();
    stage.app.expect(Role::AlertDialog, "The Trash of SANDISK holds 1.2 GB");
    stage.app.click(Role::Button, "Empty it and eject");
    let its = Ask::Empty { drive: Some("/volumes/SANDISK".into()) };
    stage.while_it_waits(|_| docd.heard(|ask| *ask == its));
    assert!(!asked.is_finished(), "its Trash is not empty yet");
    docd.answer(is_emptying, ended(0));
    stage.until(|_| asked.is_finished());
    assert_eq!(asked.join().unwrap(), "drives\0{\"eject\":{\"name\":\"SANDISK\"}}\0");
}

#[test]
fn each_of_two_drives_is_ejected_after_the_emptying_of_its_own_trash() {
    let sticks = [
        drive(None, "/", Kind::System, Is::Open),
        drive(Some("SANDISK"), "/volumes/SANDISK", Kind::Usb, Is::Open),
        Drive {
            device: "sdc1".into(),
            ..drive(Some("PHOTOS"), "/volumes/PHOTOS", Kind::Usb, Is::Open)
        },
    ];
    let (mut stage, docd) = on_drives(sticks, "", |folder| {
        let mut all = five(folder);
        all[0].at = "/volumes/PHOTOS/files/a".into();
        all
    });
    stage.until_trash("on 2 other drives");
    let asked = authd(&stage, "ok\n");
    let of = |drive: &str| Ask::Empty { drive: Some(format!("/volumes/{drive}")) };
    for name in ["SANDISK", "PHOTOS"] {
        stage.app.click(Role::Button, &format!("Eject {name}"));
        stage.app.click(Role::Button, "Empty it and eject");
        stage.while_it_waits(|_| docd.heard(|ask| *ask == of(name)));
    }
    docd.answer(|ask| *ask == Ask::Empty { drive: Some("/volumes/SANDISK".into()) }, ended(0));
    stage.while_it_waits(|_| asked.is_finished());
    assert_eq!(asked.join().unwrap(), "drives\0{\"eject\":{\"name\":\"SANDISK\"}}\0");
}

#[test]
fn the_question_about_a_drive_that_was_pulled_out_does_not_come_back_with_it() {
    let (mut stage, _docd) = on_storage("", five);
    stage.until_trash("on SANDISK");
    stage.app.click(Role::Button, "Eject SANDISK");
    stage.app.settle();
    stage.app.expect(Role::AlertDialog, "The Trash of SANDISK holds 1.2 GB");
    let list = stage.folder.files().computer.drives.list;
    let with_it = fs::read(&list).unwrap();
    let main = List { drives: vec![drive(None, "/", Kind::System, Is::Open)] };
    fs::write(&list, main.write()).unwrap();
    // The window is read again once the question is gone.
    let asks = |app: &mut TestApp| app.focused().is_some_and(|its| its.text() == "Eject");
    assert!(asks(&mut stage.app));
    stage.until(|app| !asks(app));
    fs::write(&list, with_it).unwrap();
    stage.until_trash("on SANDISK");
    stage.app.expect_none(Role::AlertDialog, "The Trash of SANDISK holds 1.2 GB");
}

#[test]
fn a_drive_that_is_in_use_stays_and_the_page_says_by_what() {
    let (mut stage, _docd) = on_storage("", |_| Vec::new());
    stage.until_trash("Nothing is in it");
    let asked = authd(&stage, "no {\"in-use\":[{\"name\":\"Terminal\",\"process\":4}]}\n");
    stage.app.click(Role::Button, "Eject SANDISK");
    stage.until(|_| asked.is_finished());
    stage.until(|app| app.find(Role::Button, "Eject SANDISK").is_enabled());
    stage.app.expect(Role::Alert, "Terminal is using SANDISK");
}

#[test]
fn a_drive_that_files_are_copied_to_is_not_ejected() {
    let (mut stage, docd) = on_storage("", |_| Vec::new());
    stage.until_trash("Nothing is in it");
    let Answer::Row(mut row) = job(1) else { unreachable!() };
    row.doing.act = Act::Copy;
    row.doing.to = Some("/volumes/SANDISK/photos".into());
    docd.answer(|ask| *ask == Ask::Jobs, Answer::Row(row));
    stage.until(|app| !app.find(Role::Button, "Eject SANDISK").is_enabled());
    let sign = stage.app.find(Role::Button, "Eject SANDISK");
    assert_eq!(sign.description(), "Copying 5 items to photos");
}

#[test]
fn the_days_of_the_trash_are_chosen_and_never_is_one_of_them() {
    let days = Key::Files("trash.days");
    let (mut stage, _docd) = on_storage(r#"{"trash": {"days": 14}}"#, |_| Vec::new());
    assert_eq!(stage.app.find(Role::ComboBox, "Delete for good after").value(), "14 days");
    for (words, value) in [("Never", json!("never")), ("7 days", json!(7))] {
        stage.app.click(Role::ComboBox, "Delete for good after");
        stage.app.settle();
        stage.app.click(Role::ListItem, words);
        stage.app.settle();
        assert_eq!(stage.folder.has(days), Some(value));
    }
}

#[test]
fn what_uses_the_space_of_a_drive_is_shown_by_atlas() {
    let main = drive(None, "/", Kind::System, Is::Open);
    let (mut stage, _docd) = on_drives([main], "", |_| Vec::new());
    stage.app.click(Role::Link, "See what uses space");
    stage.app.settle();
    // The test's machine has no launcher of Atlas, which the page says.
    let said = stage.app.find_containing(Role::Alert, "Atlas did not open the folder").text();
    stage.app.click(Role::Button, "Close");
    stage.app.settle();
    stage.app.expect_none(Role::Alert, &said);
}

#[test]
fn what_is_made_again_is_cleared_at_once() {
    let (mut stage, docd) = on_storage("", five);
    stage.until(|app| app.has(Role::Label, "212 MB"));
    stage.app.click(Role::Button, "Clear the small pictures of files");
    stage.until(|app| !app.find(Role::Button, "Clear the small pictures of files").is_enabled());
    let kept = |clear| Ask::Inside(inside::Ask::Kept { clear });
    assert!(docd.heard(|ask| *ask == kept(true)));
    assert!(!stage.app.has(Role::Label, "212 MB"));

    stage.app.click(Role::Button, "Clear what search knows");
    stage.until(|_| docd.has().built_again);
}

#[test]
fn an_administrator_changes_how_long_earlier_versions_are_kept() {
    let (mut stage, _docd) = on_storage("", five);
    let computer = stage.folder.files().computer;
    let asked = stage.folder.path().join("elevated");
    let writes = format!(
        "echo \"$*\" >> '{}'; sed -i '/weekly/d' '{1}'; echo 'weekly = 13' >> '{1}'",
        asked.display(),
        computer.snap.display(),
    );
    program(&computer.elevate, &writes);
    stage.until(|app| app.has(Role::Label, "Made every hour, kept for a month."));
    stage.app.click(Role::Link, "An administrator can change this");
    stage.app.settle();
    stage.app.snapshot("storage-earlier");
    assert!(!stage.app.find(Role::Button, "For a month").is_enabled());
    stage.app.click(Role::Button, "For three months");
    stage.until(|app| app.has(Role::Label, "Made every hour, kept for three months."));
    let said = fs::read_to_string(asked).unwrap();
    assert_eq!(said, "snap set --daily 7 --weekly 13\n");
}
