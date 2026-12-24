// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::reportd::profile::Device;
use crate::reportd::profile::tests::found;

const NOW: u64 = 1_800_000_000;
const ALICE: u32 = 1000;
const ID: &str = "0123456789abcdef0123456789abcdef";
const OTHER_ID: &str = "0123456fffffffff0123456789abcdef";

/// A machine's profiles in a folder of the test's own.
struct Machine {
    dir: PathBuf,
    profiles: Profiles,
    settings: Settings,
}

impl Machine {
    fn new(test: &str) -> Machine {
        let dir =
            std::env::temp_dir().join(format!("reportd-profiles-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let profiles = Profiles::new(&dir);
        profiles.make().unwrap();
        Machine { dir, profiles, settings: Settings::default() }
    }

    fn draft(&self) -> Drafted {
        let found = Found { first_share: self.profiles.is_first(), ..found() };
        self.profiles.draft(ALICE, found, &self.settings, NOW).unwrap()
    }

    fn send(&self, draft: &Drafted, reach: &dyn Reach) -> Result<Shared, String> {
        self.profiles.send(ALICE, (&draft.draft, &draft.sha256), &self.settings, reach, NOW)
    }

    /// A profile taken by the server as `id`.
    fn share(&self, id: &str) -> Shared {
        self.send(&self.draft(), &Desk::saying(vec![taken(id)])).unwrap()
    }

    fn delete(&self, id: &str, reach: &dyn Reach) -> Result<(), String> {
        self.profiles.delete(id, &self.settings, reach, NOW)
    }

    /// The time of the next try of the only profile that waits.
    fn due(&self) -> u64 {
        let waiting = self.profiles.waiting();
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        waiting[0].next
    }

    /// A look at the queue at `now`, with no report sent in it.
    fn look(&self, reach: &dyn Reach, now: u64) {
        self.profiles.send_due(&self.settings, reach, now, false);
    }

    fn waits(&self, id: &str) -> Entry {
        self.profiles.waits(id).unwrap()
    }

    fn list(&self, version: &str, devices: Vec<Listed>) -> profiles::Profiles {
        self.profiles.list(&self.settings, version, || devices)
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A server that says what it is told to, one answer for each request.
#[derive(Default)]
struct Desk {
    answers: RefCell<Vec<Result<Taken, Failure>>>,
    /// The bytes and the key's hash of each profile, and the ID and the key
    /// of each to delete, with the server asked.
    asked: RefCell<Vec<[String; 3]>>,
}

impl Desk {
    fn saying(answers: Vec<Result<Taken, Failure>>) -> Desk {
        Desk { answers: RefCell::new(answers), ..Desk::default() }
    }

    fn next(&self, asked: [&str; 3]) -> Result<Taken, Failure> {
        self.asked.borrow_mut().push(asked.map(str::to_string));
        self.answers.borrow_mut().remove(0)
    }
}

impl Reach for Desk {
    fn send(&self, server: &str, bytes: &[u8], key_hash: &str) -> Result<Taken, Failure> {
        self.next([server, std::str::from_utf8(bytes).unwrap(), key_hash])
    }

    fn delete(&self, server: &str, id: &str, key: &str) -> Result<(), Failure> {
        self.next([server, id, key]).map(|_| ())
    }
}

fn taken(id: &str) -> Result<Taken, Failure> {
    Ok(Taken { id: id.into(), counted_from: "2027-01-16".into() })
}

fn unreachable() -> Result<Taken, Failure> {
    Err(Failure::Unreachable("no route to host".into()))
}

fn unanswered() -> Result<Taken, Failure> {
    Err(Failure::Unanswered("the connection ended".into()))
}

fn refused(status: u16) -> Result<Taken, Failure> {
    Err(Failure::Refused(status, "no".into()))
}

/// How many files `folder` of the machine's profiles holds.
fn count(machine: &Machine, folder: &str) -> usize {
    fs::read_dir(machine.dir.join("profiles").join(folder)).unwrap().count()
}

#[test]
fn a_draft_shows_the_text_and_every_part() {
    let machine = Machine::new("draft");
    let drafted = machine.draft();
    assert_eq!(drafted.text, found().profile(&Choice::default()).unwrap().text());
    let hash = ring::digest::digest(&ring::digest::SHA256, drafted.text.as_bytes());
    assert_eq!(drafted.sha256, hex(hash.as_ref()));
    assert_eq!(drafted.server, "reports.dukovo.org");
    let parts: Vec<(u32, Group, Option<&str>)> =
        drafted.parts.iter().map(|part| (part.number, part.group, part.id.as_deref())).collect();
    assert_eq!(
        parts,
        [
            (1, Group::Device, Some("8086:15b7")),
            (2, Group::Device, Some("8086:1912")),
            (3, Group::PluggedIn, Some("046d:c52b")),
            (4, Group::Disk, None),
            (5, Group::Monitor, None),
        ]
    );
    assert!(drafted.parts.iter().all(|part| part.included && !part.problems));
    assert_eq!(drafted.parts[1].state.as_deref(), Some("basic"));
    // Drafting keeps nothing on the disk.
    assert_eq!((count(&machine, "waiting"), count(&machine, "sent")), (0, 0));
}

#[test]
fn what_is_sent_is_the_text_that_was_read_last() {
    let machine = Machine::new("bytes");
    let first = machine.draft();
    let choice = Choice { leave_out: vec![3], problems: vec![2, 3] };
    let named = (first.draft.as_str(), first.sha256.as_str());
    let changed = machine.profiles.change(ALICE, named, &choice, &machine.settings, NOW).unwrap();
    assert_eq!(changed.draft, first.draft);
    assert!(!changed.text.contains("c52b"));
    assert!(!changed.parts[2].included && !changed.parts[2].problems);
    assert!(changed.parts[1].problems);

    // The hash of the text before the change sends nothing.
    let desk = Desk::saying(vec![taken(ID)]);
    let why = machine.send(&first, &desk).unwrap_err();
    assert!(why.contains("RPT-102"), "{why}");
    assert!(desk.asked.borrow().is_empty());

    let shared = machine.send(&changed, &desk).unwrap();
    assert_eq!((shared.id.as_str(), shared.waiting), (ID, None));
    assert_eq!(shared.counted_from.as_deref(), Some("2027-01-16"));
    let asked = desk.asked.borrow();
    assert_eq!(asked[0][0], "https://reports.dukovo.org");
    assert_eq!(asked[0][1], changed.text);
    assert_eq!(machine.profiles.text(ID).unwrap(), changed.text);
    // The draft ended.
    let why = machine.send(&changed, &Desk::default()).unwrap_err();
    assert!(why.contains("RPT-101"), "{why}");
}

#[test]
fn a_draft_is_its_owners() {
    let machine = Machine::new("owner");
    let draft = machine.draft();
    let named = (draft.draft.as_str(), draft.sha256.as_str());
    let desk = Desk::default();
    let why = machine.profiles.send(1001, named, &machine.settings, &desk, NOW).unwrap_err();
    assert!(why.contains("RPT-101"), "{why}");
}

#[test]
fn the_key_is_kept_here_and_its_hash_is_sent() {
    let machine = Machine::new("key");
    let desk = Desk::saying(vec![taken(ID), taken(OTHER_ID), taken(ID)]);
    machine.send(&machine.draft(), &desk).unwrap();
    machine.send(&machine.draft(), &desk).unwrap();
    machine.delete(ID, &desk).unwrap();
    let asked = desk.asked.borrow();
    let key = &asked[2][2];
    assert_eq!((asked[2][1].as_str(), key.len()), (ID, 64));
    assert_eq!(asked[0][2], server::key_hash(&unhex(key).unwrap()));
    // Each profile has a key of its own.
    assert_ne!(asked[0][2], asked[1][2]);
    assert!(!asked[0][1].contains(key.as_str()));
}

#[test]
fn only_the_first_profile_says_that_it_is_the_first() {
    let machine = Machine::new("first");
    let two = [machine.draft(), machine.draft()];
    assert!(two[0].text.contains("\"first_share\": true"));
    machine.send(&two[0], &Desk::saying(vec![taken(ID)])).unwrap();
    // The other draft says it too, which is not so any more.
    let desk = Desk::default();
    assert!(machine.send(&two[1], &desk).unwrap_err().contains("RPT-101"));
    assert!(machine.draft().text.contains("\"first_share\": false"));
    // Deleting it does not make the next one the first.
    machine.delete(ID, &Desk::saying(vec![taken(ID)])).unwrap();
    assert!(!machine.profiles.is_first());
}

#[test]
fn one_that_waits_may_be_the_first_until_it_is_deleted() {
    let machine = Machine::new("first-waits");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    assert!(!machine.profiles.is_first());
    machine.delete(&shared.id, &Desk::default()).unwrap();
    assert!(machine.profiles.is_first());
}

#[test]
fn a_profile_that_did_not_get_there_is_tried_again() {
    let machine = Machine::new("again");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    assert_eq!(shared.waiting.as_deref(), Some("no route to host"));
    assert_eq!(shared.counted_from, None);
    let waiting = machine.list("1.0.0", vec![]).waiting;
    assert_eq!((waiting[0].id.as_str(), waiting[0].tries), (shared.id.as_str(), 1));
    let hold = machine.waits(&shared.id).hold;
    assert!((HOLD_MIN..HOLD_MAX).contains(&hold), "{hold}");
    assert_eq!(waiting[0].next, NOW + wait_after(1) + hold);

    // Not before it is due.
    let desk = Desk::saying(vec![refused(503), taken(ID)]);
    machine.look(&desk, machine.due() - 1);
    assert!(desk.asked.borrow().is_empty());
    let second = machine.due();
    machine.look(&desk, second);
    // The time of its own is chosen once.
    assert_eq!(machine.due(), second + wait_after(2) + hold);
    machine.look(&desk, machine.due());
    let asked = desk.asked.borrow();
    // The same bytes with the same key each time.
    assert_eq!((asked.len(), &asked[0]), (2, &asked[1]));
    let list = machine.list("1.0.0", vec![]);
    assert!(list.waiting.is_empty());
    assert_eq!((list.sent[0].id.as_str(), list.sent[0].devices), (ID, 3));
}

#[test]
fn a_profile_is_tried_for_30_days() {
    let machine = Machine::new("dropped");
    machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    let desk = Desk::saying(vec![unreachable()]);
    machine.look(&desk, NOW + 30 * DAY - HOLD_MAX);
    machine.look(&desk, machine.due());
    assert_eq!(count(&machine, "waiting"), 1);
    machine.look(&desk, NOW + 30 * DAY + 1);
    assert_eq!((count(&machine, "waiting"), desk.asked.borrow().len()), (0, 1));
    assert!(machine.profiles.is_first());
}

/// Its key is what deletes it there, so it is kept until that is done.
#[test]
fn one_the_server_may_have_is_kept_after_its_last_try() {
    let machine = Machine::new("dropped-there");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unanswered()])).unwrap();
    for later in [1, DAY] {
        machine.look(&Desk::default(), NOW + 30 * DAY + later);
        assert_eq!(machine.waits(&shared.id).next, 0);
    }
    assert!(!machine.profiles.is_first());
    // It waits for nothing: a changed device is a reason to ask, held
    // against what it says.
    let offer = machine.list("1.0.1", vec![device(State::Working)]).offer;
    assert!(matches!(offer, Some(Offer::Changed { .. })), "{offer:?}");
    machine.delete(&shared.id, &Desk::saying(vec![taken(ID), taken(ID)])).unwrap();
    assert_eq!((count(&machine, "waiting"), count(&machine, "sent")), (0, 0));
}

/// A server that looks at what the disk says while it is asked.
struct Looks<'a>(&'a Machine, Result<Taken, Failure>);

impl Reach for Looks<'_> {
    fn send(&self, _: &str, _: &[u8], _: &str) -> Result<Taken, Failure> {
        let waiting = self.0.profiles.waiting();
        assert!(waiting[0].may_be_there && waiting[0].next > NOW, "{waiting:?}");
        match &self.1 {
            Ok(there) => taken(&there.id),
            Err(_) => unreachable(),
        }
    }

    fn delete(&self, _: &str, _: &str, _: &str) -> Result<(), Failure> {
        panic!("nothing is deleted")
    }
}

/// reportd may end at any time: what it may have sent is on the disk
/// before it goes out.
#[test]
fn a_try_is_noted_before_it_goes_out() {
    let machine = Machine::new("noted");
    let shared = machine.send(&machine.draft(), &Looks(&machine, unreachable())).unwrap();
    assert!(!machine.waits(&shared.id).may_be_there);
    machine.look(&Looks(&machine, taken(ID)), machine.due());
    assert_eq!(count(&machine, "sent"), 1);
}

#[test]
fn a_try_that_cannot_be_noted_is_not_made() {
    let machine = Machine::new("full");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    let entry = machine.waits(&shared.id);
    // It can be read, and not written: a folder is where its next text goes.
    let new = machine.dir.join(format!("profiles/waiting/.{}.json.new", entry.id));
    fs::create_dir(&new).unwrap();
    machine.look(&Desk::default(), entry.next);
    fs::remove_dir(new).unwrap();
    assert_eq!(machine.waits(&shared.id), entry);
}

/// A clock that was years ahead when a try failed set the next one then.
#[test]
fn a_try_set_by_a_wrong_clock_is_due() {
    let machine = Machine::new("clock");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    let mut entry = machine.waits(&shared.id);
    entry.next = NOW + 3650 * DAY;
    machine.profiles.put(&entry).unwrap();
    // It is held as when reportd was not there to look.
    machine.look(&Desk::default(), NOW);
    assert!((NOW + HOLD_MIN..NOW + LATE_HOLD_MAX).contains(&machine.due()));
    machine.look(&Desk::saying(vec![taken(ID)]), machine.due());
    assert_eq!((count(&machine, "waiting"), count(&machine, "sent")), (0, 1));
}

/// Their times would tell whoever sees the connections that they are one
/// machine's, and whose report the profile goes with.
#[test]
fn profiles_that_waited_do_not_go_together_nor_with_a_report() {
    let machine = Machine::new("together");
    for _ in 0..2 {
        machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    }
    let due = |at: u64| {
        for mut entry in machine.profiles.waiting() {
            entry.next = at;
            machine.profiles.put(&entry).unwrap();
        }
    };
    let held = |from: u64| {
        let waiting = machine.profiles.waiting();
        waiting.iter().filter(|entry| entry.next == from + entry.hold).count()
    };

    due(NOW + DAY);
    let desk = Desk::saying(vec![unreachable()]);
    machine.look(&desk, NOW + DAY);
    assert_eq!((desk.asked.borrow().len(), held(NOW + DAY)), (1, 1));
    // With a report sent in the same look, neither goes.
    due(NOW + 2 * DAY);
    machine.profiles.send_due(&machine.settings, &Desk::default(), NOW + 2 * DAY, true);
    assert_eq!(held(NOW + 2 * DAY), 2);
    // Nor when the look is late, as after the machine was off.
    due(NOW + 3 * DAY);
    let late = NOW + 3 * DAY + LATE + 1;
    machine.look(&Desk::default(), late);
    let soon = late + HOLD_MIN..late + LATE_HOLD_MAX;
    assert!(machine.profiles.waiting().iter().all(|entry| soon.contains(&entry.next)));
}

/// The time a profile is held may be longer than any the machine is on.
#[test]
fn a_machine_that_is_on_for_half_an_hour_a_day_sends_what_waits() {
    let machine = Machine::new("short");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    let mut entry = machine.waits(&shared.id);
    entry.hold = HOLD_MAX - 1;
    machine.profiles.put(&entry).unwrap();
    let desk = Desk::saying(vec![taken(ID)]);
    for minute in 0..30 {
        machine.look(&desk, NOW + DAY + minute * 60);
    }
    assert_eq!((count(&machine, "waiting"), count(&machine, "sent")), (0, 1));
}

/// Two administrators at once: one profile says it is the first.
#[test]
fn two_sent_at_once_are_not_both_the_first() {
    struct Slow;
    impl Reach for Slow {
        fn send(&self, _: &str, _: &[u8], _: &str) -> Result<Taken, Failure> {
            std::thread::sleep(std::time::Duration::from_millis(20));
            unreachable()
        }
        fn delete(&self, _: &str, _: &str, _: &str) -> Result<(), Failure> {
            panic!("nothing is deleted")
        }
    }
    let machine = Machine::new("at-once");
    let drafts = [machine.draft(), machine.draft()];
    let ends: Vec<bool> = std::thread::scope(|scope| {
        let sends = drafts.each_ref().map(|draft| scope.spawn(|| machine.send(draft, &Slow)));
        sends.into_iter().map(|send| send.join().unwrap().is_ok()).collect()
    });
    assert_eq!(ends.iter().filter(|sent| **sent).count(), 1);
    assert_eq!(count(&machine, "waiting"), 1);
}

#[test]
fn a_server_without_profiles_gives_the_draft_back() {
    let machine = Machine::new("not-taken");
    let draft = machine.draft();
    let why = machine.send(&draft, &Desk::saying(vec![refused(404)])).unwrap_err();
    assert!(why.contains("RPT-106"), "{why}");
    assert_eq!(count(&machine, "waiting"), 0);
    assert!(machine.send(&draft, &Desk::saying(vec![taken(ID)])).is_ok());
}

#[test]
fn report_toml_keeps_every_profile_here() {
    let mut machine = Machine::new("off");
    let draft = machine.draft();
    machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    machine.settings.profiles = false;
    let named = (draft.draft.as_str(), draft.sha256.as_str());
    let (settings, desk) = (&machine.settings, Desk::default());
    let change = machine.profiles.change(ALICE, named, &Choice::default(), settings, NOW);
    let refusals = [
        machine.profiles.draft(ALICE, found(), settings, NOW).unwrap_err(),
        change.unwrap_err(),
        machine.send(&draft, &desk).unwrap_err(),
    ];
    assert!(refusals.iter().all(|why| why.contains("RPT-107")), "{refusals:?}");
    // One that waits is not sent either, and can still be deleted.
    machine.profiles.send_due(settings, &desk, NOW + DAY, false);
    assert!(desk.asked.borrow().is_empty());
    let list = machine.list("1.0.0", vec![]);
    assert!(!list.enabled && list.offer.is_none());
    machine.delete(&list.waiting[0].id, &desk).unwrap();
    assert_eq!(count(&machine, "waiting"), 0);
}

/// Asking the server for the ID of one it may have is sending it again.
#[test]
fn report_toml_keeps_one_from_being_sent_again_to_delete_it() {
    let mut machine = Machine::new("off-there");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unanswered()])).unwrap();
    machine.settings.profiles = false;
    let why = machine.delete(&shared.id, &Desk::default()).unwrap_err();
    assert!(why.contains("RPT-107") && why.contains("sent again"), "{why}");
    assert_eq!(count(&machine, "waiting"), 1);
}

#[test]
fn deleting_takes_the_servers_word() {
    let machine = Machine::new("delete");
    machine.share(ID);
    let why = machine.delete(ID, &Desk::saying(vec![unreachable()])).unwrap_err();
    assert!(why.contains("no route"), "{why}");
    assert_eq!(count(&machine, "sent"), 1);
    machine.delete(ID, &Desk::saying(vec![taken(ID)])).unwrap();
    assert_eq!(count(&machine, "sent"), 0);
    assert!(machine.profiles.text(ID).unwrap_err().contains("no hardware profile"));
}

/// A try whose answer was lost may have got there: the server is asked for
/// its ID with the same key, and then to delete it.
#[test]
fn deleting_one_the_server_may_have_asks_the_server() {
    let machine = Machine::new("delete-there");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unanswered()])).unwrap();
    // A later try that did not get there changes nothing of that.
    machine.look(&Desk::saying(vec![unreachable()]), machine.due());

    let desk = Desk::saying(vec![unreachable(), taken(ID), taken(ID)]);
    let why = machine.delete(&shared.id, &desk).unwrap_err();
    assert!(why.contains("later"), "{why}");
    assert_eq!(count(&machine, "waiting"), 1);
    machine.delete(&shared.id, &desk).unwrap();
    assert_eq!((count(&machine, "waiting"), count(&machine, "sent")), (0, 0));
    let asked = desk.asked.borrow();
    assert_eq!(asked[2][1], ID);
    assert_eq!(asked[1][2], server::key_hash(&unhex(&asked[2][2]).unwrap()));
}

/// Only a refusal of the text itself says that the server has none of it.
#[test]
fn deleting_one_the_server_does_not_take_forgets_it() {
    let machine = Machine::new("delete-refused");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unanswered()])).unwrap();
    for status in [400, 403, 404, 413, 429, 503] {
        let why = machine.delete(&shared.id, &Desk::saying(vec![refused(status)])).unwrap_err();
        assert!(why.contains("may have it"), "{status}: {why}");
        assert!(machine.waits(&shared.id).may_be_there, "{status}");
    }
    machine.delete(&shared.id, &Desk::saying(vec![refused(422)])).unwrap();
    assert_eq!(count(&machine, "waiting"), 0);
}

#[test]
fn a_profile_goes_by_the_start_of_its_id() {
    let machine = Machine::new("ids");
    machine.share(ID);
    machine.share(OTHER_ID);
    assert!(machine.profiles.text("01234567").is_ok());
    for (id, why) in [
        ("0123456", "at least 8"),
        ("", "at least 8"),
        ("0123456789ABCDEF", "at least 8"),
        ("../../../store", "at least 8"),
        ("fffffffff", "no hardware profile"),
    ] {
        let said = machine.profiles.text(id).unwrap_err();
        assert!(said.contains(why), "{id}: {said}");
        let said = machine.delete(id, &Desk::default()).unwrap_err();
        assert!(said.contains(why), "{id}: {said}");
    }
    let third = "01234567ffffffff0123456789abcdef";
    machine.share(third);
    assert!(machine.profiles.text("01234567").unwrap_err().contains("more than one"));
}

/// The ID is the server's word, and names a file here.
#[test]
fn an_id_that_is_none_writes_no_file() {
    let machine = Machine::new("bad-id");
    machine.share("../../../../tmp/reportd-profile");
    assert_eq!((count(&machine, "sent"), count(&machine, "waiting")), (0, 1));
    // The server has it, so it is there to be deleted, and not tried again
    // at once.
    let waiting = machine.profiles.waiting();
    assert!(waiting[0].may_be_there && waiting[0].next > NOW, "{waiting:?}");
    let desk = Desk::saying(vec![taken("../../bad"), taken(ID)]);
    machine.delete(&waiting[0].id, &desk).unwrap();
    assert_eq!(count(&machine, "waiting"), 0);
}

#[test]
fn the_files_are_roots_alone() {
    let machine = Machine::new("modes");
    machine.share(ID);
    machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let mut files = 0;
    for folder in ["waiting", "sent"] {
        let folder = machine.dir.join("profiles").join(folder);
        assert_eq!(mode(&folder), 0o700);
        for file in fs::read_dir(folder).unwrap() {
            assert_eq!(mode(&file.unwrap().path()), 0o600);
            files += 1;
        }
    }
    assert_eq!(files, 2);
}

fn device(state: State) -> Listed {
    let Part::Device(Device::Pci { id, subsystem, class, driver, marked, .. }) =
        found().parts.swap_remove(1).part
    else {
        unreachable!("the second part is a card")
    };
    Listed {
        part: Part::Device(Device::Pci { id, subsystem, class, driver, state, marked }),
        name: "Intel HD Graphics 530".into(),
        class: None,
        error: None,
        count: 1,
    }
}

#[test]
fn a_profile_is_asked_for_once_and_after_an_update_that_changed_a_device() {
    let machine = Machine::new("offer");
    assert_eq!(machine.list("1.0.0", vec![]).offer, Some(Offer::First));
    machine.share(ID);
    let was = "1.0.0-alpha.2";
    assert_eq!(machine.list(was, vec![device(State::Working)]).offer, None);
    let changed = Offer::Changed {
        changes: vec![Changed {
            name: "Intel HD Graphics 530".into(),
            from: "basic".into(),
            to: "working".into(),
        }],
    };
    assert_eq!(machine.list("1.0.1", vec![device(State::Working)]).offer, Some(changed));
    for state in [State::Basic, State::NotTold] {
        assert_eq!(machine.list("1.0.1", vec![device(state)]).offer, None);
    }
    // The worst of two of a kind counts.
    let two = vec![device(State::Working), device(State::Basic)];
    assert_eq!(machine.list("1.0.1", two).offer, None);
    // Deleted: it is not asked for again as if there never was one.
    machine.delete(ID, &Desk::saying(vec![taken(ID)])).unwrap();
    assert_eq!(machine.list("1.0.1", vec![device(State::Working)]).offer, None);
}
