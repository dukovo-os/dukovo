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
    machine.profiles.delete(ID, &desk, NOW).unwrap();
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
    machine.profiles.delete(ID, &Desk::saying(vec![taken(ID)]), NOW).unwrap();
    assert!(!machine.profiles.is_first());
}

#[test]
fn one_that_waits_may_be_the_first_until_it_is_deleted() {
    let machine = Machine::new("first-waits");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unreachable()])).unwrap();
    assert!(!machine.profiles.is_first());
    machine.profiles.delete(&shared.id, &Desk::default(), NOW).unwrap();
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
    assert_eq!(waiting[0].next, NOW + wait_after(1));

    // Not before it is due.
    let desk = Desk::saying(vec![refused(503), taken(ID)]);
    machine.profiles.send_due(&machine.settings, &desk, NOW + wait_after(1) - 1);
    assert!(desk.asked.borrow().is_empty());
    let second = NOW + wait_after(1);
    machine.profiles.send_due(&machine.settings, &desk, second);
    assert_eq!(machine.list("1.0.0", vec![]).waiting[0].next, second + wait_after(2));
    machine.profiles.send_due(&machine.settings, &desk, second + wait_after(2));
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
    machine.profiles.send_due(&machine.settings, &desk, NOW + 30 * DAY);
    assert_eq!(count(&machine, "waiting"), 1);
    machine.profiles.send_due(&machine.settings, &desk, NOW + 30 * DAY + 1);
    assert_eq!((count(&machine, "waiting"), desk.asked.borrow().len()), (0, 1));
    assert!(machine.profiles.is_first());
}

#[test]
fn a_dropped_profile_the_server_may_have_was_the_first() {
    let machine = Machine::new("dropped-there");
    machine.send(&machine.draft(), &Desk::saying(vec![unanswered()])).unwrap();
    machine.profiles.send_due(&machine.settings, &Desk::default(), NOW + 30 * DAY + 1);
    assert_eq!(count(&machine, "waiting"), 0);
    assert!(!machine.profiles.is_first());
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
    machine.profiles.send_due(settings, &desk, NOW + DAY);
    assert!(desk.asked.borrow().is_empty());
    let list = machine.list("1.0.0", vec![]);
    assert!(!list.enabled && list.offer.is_none());
    machine.profiles.delete(&list.waiting[0].id, &desk, NOW).unwrap();
    assert_eq!(count(&machine, "waiting"), 0);
}

#[test]
fn deleting_takes_the_servers_word() {
    let machine = Machine::new("delete");
    machine.share(ID);
    let why = machine.profiles.delete(ID, &Desk::saying(vec![unreachable()]), NOW).unwrap_err();
    assert!(why.contains("no route"), "{why}");
    assert_eq!(count(&machine, "sent"), 1);
    machine.profiles.delete(ID, &Desk::saying(vec![taken(ID)]), NOW).unwrap();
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
    machine.profiles.send_due(&machine.settings, &Desk::saying(vec![unreachable()]), NOW + DAY);

    let desk = Desk::saying(vec![unreachable(), taken(ID), taken(ID)]);
    let why = machine.profiles.delete(&shared.id, &desk, NOW).unwrap_err();
    assert!(why.contains("later"), "{why}");
    assert_eq!(count(&machine, "waiting"), 1);
    machine.profiles.delete(&shared.id, &desk, NOW).unwrap();
    assert_eq!((count(&machine, "waiting"), count(&machine, "sent")), (0, 0));
    let asked = desk.asked.borrow();
    assert_eq!(asked[2][1], ID);
    assert_eq!(asked[1][2], server::key_hash(&unhex(&asked[2][2]).unwrap()));
}

#[test]
fn deleting_one_the_server_does_not_take_forgets_it() {
    let machine = Machine::new("delete-refused");
    let shared = machine.send(&machine.draft(), &Desk::saying(vec![unanswered()])).unwrap();
    machine.profiles.delete(&shared.id, &Desk::saying(vec![refused(422)]), NOW).unwrap();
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
        let said = machine.profiles.delete(id, &Desk::default(), NOW).unwrap_err();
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
    machine.profiles.delete(ID, &Desk::saying(vec![taken(ID)]), NOW).unwrap();
    assert_eq!(machine.list("1.0.1", vec![device(State::Working)]).offer, None);
}
