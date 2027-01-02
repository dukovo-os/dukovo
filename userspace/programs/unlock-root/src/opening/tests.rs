// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Volumes in memory, swtpm, and people who say what they are to.

use std::collections::VecDeque;

use luks::{Hash, Kdf, KdfChoice, Memory, Options, Volume};
use root_encryption::machine;
use root_encryption::recovery::RecoveryKey;
use root_encryption::seal::{Wanted, reseal};
use root_encryption::tokens::{Root, Token};
use slots::Slot;
use tpm2::swtpm::Chip;

use super::*;
use crate::people::Answer;

const ROOT: &str = "0f9e7c52-8f0a-4a5d-9e8c-1f2e3d4c5b6a";

/// Answers in turn with what it has, and keeps what it was asked and told.
#[derive(Default)]
struct Script {
    /// What comes, of a key server and the security key and as typed, before
    /// what is typed for the question that stands.
    first: VecDeque<Reply>,
    replies: VecDeque<Option<String>>,
    asked: Vec<Question>,
    told: Vec<Tell>,
    /// What the security key's place was told, with the PINs.
    ordered: Vec<String>,
}

impl People for Script {
    fn ask(&mut self, question: &Question) -> io::Result<Answer> {
        self.asked.push(question.clone());
        self.hear()
    }

    fn hear(&mut self) -> io::Result<Answer> {
        if let Some(reply) = self.first.pop_front() {
            return Ok(Answer { place: "by the key".into(), reply });
        }
        let what = self.asked.last().unwrap().what;
        let reply = match self.replies.pop_front().ok_or(io::ErrorKind::NotFound)? {
            Some(text) => Reply::Secret(what, Zeroizing::new(text)),
            None => Reply::Other(what),
        };
        Ok(Answer { place: "here".into(), reply })
    }

    fn tell(&mut self, what: &Tell) {
        self.told.push(what.clone());
    }

    fn order(&mut self, order: Order) {
        self.ordered.push(match order {
            Order::Pin(pin) => pin.to_string(),
            Order::Finger => "a finger".into(),
            Order::Stop => "stop".into(),
        });
    }
}

fn key(secret: &[u8]) -> Reply {
    Reply::Key(Zeroizing::new(secret.to_vec()))
}

fn typed(what: What, text: &str) -> Reply {
    Reply::Secret(what, Zeroizing::new(text.into()))
}

fn wants(check: Check, words: Option<&str>) -> Reply {
    Reply::SecurityKey(News::Wants(check, words.map(str::to_owned)))
}

#[derive(Default)]
struct Count(Vec<&'static str>);

impl Tries for Count {
    fn waiting(&mut self) {
        self.0.push("waiting");
    }

    fn going_on(&mut self) {
        self.0.push("going on");
    }
}

/// Two disks with the passphrase `one`, and their recovery key.
fn disks() -> (Vec<Member<Memory>>, RecoveryKey) {
    let fast = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
    let recovery = RecoveryKey::new().unwrap();
    let disk = |name: &str| {
        let store = Memory::from(vec![0; 32 << 20]);
        let (mut volume, key) = Volume::create(&store, &Options::default()).unwrap();
        volume.add_slot(&store, &key, Secret::Passphrase(b"one"), &fast).unwrap();
        let root = Root { uuid: ROOT.into(), ..Root::default() };
        let mut member = Member::made(name.into(), store, volume, key, root).unwrap();
        member.add(recovery.text().as_bytes(), Token::Recovery).unwrap();
        member
    };
    (vec![disk("sda3"), disk("sdb3")], recovery)
}

/// A start: the disks closed again, and `replies` to what is asked.
struct Start {
    members: Vec<Member<Memory>>,
    people: Script,
    count: Count,
    also: Option<String>,
    security_key: Option<Standing>,
}

impl Start {
    fn of(members: Vec<Member<Memory>>, replies: &[Option<&str>]) -> Start {
        let read = |member: Member<Memory>| Member::read(member.name, member.store).unwrap();
        let replies = replies.iter().map(|reply| reply.map(str::to_owned)).collect();
        Start {
            members: members.into_iter().map(read).collect(),
            people: Script { replies, ..Script::default() },
            count: Count::default(),
            also: None,
            security_key: None,
        }
    }

    /// One with a security key of the disks, of which and of whoever types
    /// comes `first`.
    fn with_key<const N: usize>(members: Vec<Member<Memory>>, first: [Reply; N]) -> Start {
        let mut start = Start::of(members, &[]);
        start.security_key = Some(Standing::Absent);
        start.people.first = first.into();
        start
    }

    fn open(&mut self, tpm: Result<&mut Tpm, &tpm2::Error>) -> io::Result<By> {
        let mut opening = Opening {
            people: &mut self.people,
            tries: &mut self.count,
            memory_kib: 1 << 20,
            delays: (Duration::ZERO, Duration::ZERO),
            also: self.also.clone(),
            security_key: self.security_key.clone(),
            asked: false,
        };
        opening.open(&mut self.members, tpm)
    }

    fn is_open(&self) -> bool {
        self.members.iter().all(Member::is_open)
    }

    fn whats(&self) -> Vec<What> {
        self.people.asked.iter().map(|question| question.what).collect()
    }

    fn whys(&self) -> Vec<Option<&str>> {
        self.people.asked.iter().map(|question| question.why.as_deref()).collect()
    }

    fn wrongs(&self) -> Vec<Option<&str>> {
        self.people.asked.iter().map(|question| question.wrong.as_deref()).collect()
    }
}

fn here() -> By {
    By::Person("here".into())
}

fn by_key() -> By {
    By::Person("by the key".into())
}

const ABSENT: tpm2::Error = tpm2::Error::Absent;
const PLUG_IN: &str = "Plug in your security key, or type the passphrase or the recovery key.";

/// [`disks`] that the secret `key` opens as well.
fn disks_with_key() -> Vec<Member<Memory>> {
    let mut disks = disks().0;
    for member in &mut disks {
        member.add(b"key", Token::Recovery).unwrap();
    }
    disks
}

#[test]
fn a_security_keys_pin_takes_the_passphrases_place_until_the_key_opens_the_disks() {
    let left = "That PIN is wrong. 7 tries are left.";
    let mut start = Start::with_key(
        disks_with_key(),
        [
            wants(Check::Pin, None),
            typed(What::KeyPin, ""),
            typed(What::KeyPin, "1111"),
            wants(Check::Pin, Some(left)),
            typed(What::KeyPin, "4711"),
            Reply::SecurityKey(News::Touch(None)),
            key(b"key"),
        ],
    );
    assert_eq!(start.open(Err(&ABSENT)).unwrap(), by_key());
    assert!(start.is_open());
    let (passphrase, pin) = (What::Passphrase, What::KeyPin);
    assert_eq!(start.whats(), [passphrase, pin, pin, pin, What::Touch]);
    assert_eq!(start.wrongs(), [None, None, None, Some(left), None]);
    assert_eq!(start.whys(), [Some(PLUG_IN), None, None, None, None]);
    let others: Vec<bool> = start.people.asked.iter().map(|asked| asked.other).collect();
    assert_eq!(others, [false, true, true, true, true]);
    assert_eq!(start.people.ordered, ["1111", "4711"]);
    let open = Tell::Open(Some("by the key".into()));
    assert_eq!(start.people.told, [Tell::Trying, Tell::Trying, open]);
}

/// The key has few tries: none of them goes for what was typed for another
/// question.
#[test]
fn what_was_typed_is_tried_only_as_what_it_was_typed_for() {
    let mut start = Start::with_key(
        disks_with_key(),
        [
            wants(Check::Pin, None),
            // Somebody was typing it as the key was found.
            typed(What::Passphrase, "two"),
            // A PIN from a place that had not heard yet, and news of the key:
            // the passphrase stays what is asked for.
            typed(What::KeyPin, "4711"),
            wants(Check::Pin, Some("Only one try is left.")),
            Reply::SecurityKey(News::Touch(None)),
            Reply::Other(What::KeyPin),
            // Now the key after all, and the passphrase again.
            Reply::Other(What::Passphrase),
            Reply::Other(What::KeyPin),
            typed(What::Passphrase, "one"),
        ],
    );
    assert_eq!(start.open(Err(&ABSENT)).unwrap(), by_key());
    assert!(start.is_open());
    assert_eq!(start.people.ordered, ["stop", "stop"], "no PIN was sent");
    let (passphrase, pin) = (What::Passphrase, What::KeyPin);
    let whats = [passphrase, pin, passphrase, passphrase, passphrase, pin, passphrase];
    assert_eq!(start.whats(), whats);
    assert_eq!(start.wrongs()[2], Some("That passphrase is not right."));
    // What the person has to know was kept until it could be said.
    assert_eq!(start.wrongs()[5], Some("Only one try is left."));
    assert!(start.people.asked[2..].iter().all(|asked| asked.other));
}

#[test]
fn a_key_that_goes_gives_the_passphrase_its_place_back() {
    let blocked = "The PIN of this security key is blocked for good.";
    let mut start = Start::with_key(
        disks_with_key(),
        [
            Reply::SecurityKey(News::Stranger),
            wants(Check::Pin, None),
            Reply::SecurityKey(News::Without(None)),
            // Sent before it was heard that the key is gone.
            typed(What::KeyPin, "4711"),
            wants(Check::Pin, None),
            typed(What::KeyPin, "4711"),
            Reply::SecurityKey(News::Without(Some(blocked.into()))),
            typed(What::Passphrase, "one"),
        ],
    );
    assert_eq!(start.open(Err(&ABSENT)).unwrap(), by_key());
    let (passphrase, pin) = (What::Passphrase, What::KeyPin);
    let whats = [passphrase, passphrase, pin, passphrase, passphrase, pin, passphrase];
    assert_eq!(start.whats(), whats);
    assert!(start.whys()[1].unwrap().contains("does not open this disk. Plug in another"));
    assert_eq!(start.whys()[3], Some(PLUG_IN));
    assert_eq!((start.whys()[6], start.wrongs()[6]), (None, Some(blocked)));
    assert_eq!(start.people.ordered, ["4711"]);
}

#[test]
fn a_finger_is_waited_for_at_once_and_again_only_when_it_is_asked_for() {
    let late = "The security key was not touched in time. Retry and touch it.";
    let mut start = Start::with_key(
        disks_with_key(),
        [
            wants(Check::Finger, None),
            Reply::SecurityKey(News::Touch(None)),
            wants(Check::Finger, Some(late)),
            Reply::Other(What::Passphrase),
            key(b"key"),
        ],
    );
    assert_eq!(start.open(Err(&ABSENT)).unwrap(), by_key());
    let (passphrase, touch) = (What::Passphrase, What::Touch);
    assert_eq!(start.whats(), [passphrase, touch, touch, passphrase, touch]);
    assert_eq!(start.wrongs()[3], Some(late));
    assert!(start.people.asked[3].other);
    assert_eq!(start.people.ordered, ["a finger", "a finger"]);
}

#[test]
fn the_tpms_pin_comes_before_the_security_keys() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let mut members = disks_with_key();
    let wanted = Wanted { slot: Slot::A, values: seal::held(&mut tpm).unwrap() };
    let how = machine::Tpm::with_pin("246810").unwrap();
    reseal(&mut tpm, &mut members, &[wanted], &how).unwrap();
    let last = "Only one try is left.";
    let first = [wants(Check::Pin, Some(last)), typed(What::Pin, "246810")];
    let mut start = Start::with_key(members, first);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), by_key());
    assert_eq!(start.whats(), [What::Pin]);

    let first = [wants(Check::Pin, Some(last)), Reply::Other(What::Pin), key(b"key")];
    let mut start = Start::with_key(start.members, first);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), by_key());
    assert!(start.is_open() && start.people.ordered.is_empty());
    assert_eq!(start.whats(), [What::Pin, What::KeyPin]);
    assert_eq!(start.wrongs(), [None, Some(last)]);
}

#[test]
fn a_passphrase_is_asked_for_until_it_is_right() {
    let (disks, recovery) = disks();
    let absent = tpm2::Error::Absent;
    let mut slip = recovery.text().replace('-', " ");
    let last = if slip.ends_with('0') { "1" } else { "0" };
    slip.replace_range(54.., last);
    let other = RecoveryKey::new().unwrap().text();
    let replies = [Some("two"), Some(""), None, Some(&slip), Some(&other), Some("one")];
    let mut start = Start::of(disks, &replies);
    assert_eq!(start.open(Err(&absent)).unwrap(), here());
    assert!(start.is_open());
    // No secret of a TPM's was there to miss.
    assert!(start.whys().iter().all(Option::is_none));
    let group = "Group 8 of the recovery key is not right. Check its six digits.";
    let wrongs = [
        None,
        Some("That passphrase is not right."),
        None,
        None,
        Some(group),
        Some("That is not this computer's recovery key."),
    ];
    assert_eq!(start.wrongs(), wrongs);
    assert_eq!(start.count.0, ["waiting", "going on"]);
    assert_eq!(start.people.told.last(), Some(&Tell::Open(Some("here".into()))));

    for typed in [recovery.text().to_string(), recovery.text().replace('-', "")] {
        start = Start::of(start.members, &[Some(&typed)]);
        assert_eq!(start.open(Err(&absent)).unwrap(), here());
        assert!(start.is_open());
    }
    let mut start = Start::of(start.members, &[]);
    assert!(start.open(Err(&absent)).is_err() && !start.is_open());
}

#[test]
fn a_key_server_opens_every_disk_beside_whoever_types() {
    let mut disks = disks().0;
    let absent = tpm2::Error::Absent;
    // Recovery's token stands for any that names a keyslot.
    disks[0].add(b"first", Token::Recovery).unwrap();
    disks[1].add(b"second", Token::Recovery).unwrap();
    let mut start = Start::of(disks, &[]);
    start.also = Some("The key server is asked, too.".into());
    start.people.first = [key(b"another"), key(b"first"), key(b"second")].into();
    assert_eq!(start.open(Err(&absent)).unwrap(), by_key());
    assert!(start.is_open());
    assert_eq!(start.whys(), [Some("The key server is asked, too."); 3]);
    assert_eq!(start.wrongs(), [None; 3]);

    // One that opens half of the mirror leaves the rest to the passphrase.
    let mut start = Start::of(start.members, &[Some("one")]);
    start.people.first = [key(b"first")].into();
    assert_eq!(start.open(Err(&absent)).unwrap(), here());
    assert!(start.is_open());
}

#[test]
fn the_tpm_opens_without_a_word() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let mut members = disks().0;
    let wanted = Wanted { slot: Slot::A, values: seal::held(&mut tpm).unwrap() };
    reseal(&mut tpm, &mut members, &[wanted], &machine::Tpm::default()).unwrap();
    let mut start = Start::of(members, &[]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), By::Tpm);
    assert!(start.is_open() && start.count.0.is_empty() && start.people.told.is_empty());

    // Each way it does not: someone is asked, and told why.
    let absent = tpm2::Error::Absent;
    let mut start = Start::of(start.members, &[Some("one")]);
    assert_eq!(start.open(Err(&absent)).unwrap(), here());
    assert!(start.whys()[0].unwrap().contains("another computer's TPM"));
    tpm.extend(4, b"another image").unwrap();
    let mut start = Start::of(start.members, &[Some("one")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert!(start.whys()[0].unwrap().contains("startup files changed"));
    tpm.extend(7, b"other keys").unwrap();
    let mut start = Start::of(start.members, &[Some("one")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert!(start.whys()[0].unwrap().contains("Secure Boot"));
}

#[test]
fn a_cleared_tpm_and_half_a_mirror_ask() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let mut members = disks().0;
    let wanted = Wanted { slot: Slot::A, values: seal::held(&mut tpm).unwrap() };
    reseal(&mut tpm, &mut members, &[wanted], &machine::Tpm::default()).unwrap();
    members[1].remove(|token| matches!(token, Token::Tpm(_))).unwrap();
    let mut start = Start::of(members, &[Some("one")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert!(start.is_open() && start.whys()[0].unwrap().contains("all of its disks"));
    tpm.clear().unwrap();
    let mut start = Start::of(start.members, &[Some("one")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert!(start.whys()[0].unwrap().contains("cleared or replaced"));
}

#[test]
fn a_pin_is_asked_for_and_can_be_done_without() {
    let Some(chip) = Chip::new() else { return };
    let mut tpm = chip.open();
    let mut members = disks().0;
    let wanted = Wanted { slot: Slot::B, values: seal::held(&mut tpm).unwrap() };
    let how = machine::Tpm::with_pin("2468").unwrap();
    reseal(&mut tpm, &mut members, &[wanted], &how).unwrap();
    let mut start = Start::of(members, &[Some("1"), Some(""), Some("2468")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert!(start.is_open());
    assert_eq!(start.wrongs(), [None, Some("That PIN is not right."), None]);
    assert!(start.people.asked.iter().all(|asked| asked.what == What::Pin && asked.other));

    let mut start = Start::of(start.members, &[None, Some("one")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert_eq!(start.whats(), [What::Pin, What::Passphrase]);
    assert_eq!(start.count.0, ["waiting", "going on"]);

    // A key server answers while the PIN is asked for.
    for member in &mut start.members {
        member.add(b"key", Token::Recovery).unwrap();
    }
    let mut start = Start::of(start.members, &[]);
    start.people.first = [key(b"key")].into();
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), by_key());
    assert!(start.is_open() && start.people.asked[0].what == What::Pin);

    // Until the TPM takes no more: the passphrase still opens it.
    let mut start = Start::of(start.members, &[Some("1"), Some("1"), Some("1"), Some("one")]);
    assert_eq!(start.open(Ok(&mut tpm)).unwrap(), here());
    assert!(start.people.asked.last().unwrap().why.as_deref().unwrap().contains("too many"));
}
