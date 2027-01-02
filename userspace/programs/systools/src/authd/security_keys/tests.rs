// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Registering keys and proving with them, against a whole security key and
//! card in software behind a keysd of the tests' own, which also lies.

use std::fs;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::thread;

use keysd::protocol::{Line, Request};
use security_key::ctap;
use security_key::hid::{REPORT, Reports};
use smart_card::ccid::{Pipe, Reader};
use smart_card::piv::Piv;
use sysapi::poll::{PollFd, poll};
use virtual_key::{Options, VirtualKey};

use super::requests::is_here;
use super::tickets::GoodFor;
use super::*;
use crate::authd::{Authd, Checked, Files, Peer, Session, console, lifecycle};

const ALICE: u32 = 1000;
const NOW: i64 = 1_767_225_600;
const PIN: &[u8] = b"4711";
const CARD_PIN: &[u8] = b"123456";

/// What is plugged in.
struct Plugged(VirtualKey);

impl Reports for &mut Plugged {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.0.report_from_host(report);
        Ok(())
    }

    /// A key that has nothing to say lets time pass, and is touched as soon
    /// as it blinks.
    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>> {
        loop {
            if let Some(report) = self.0.report_to_host() {
                return Ok(Some(report));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            let blinks = self.0.wants_touch();
            self.0.tick(100);
            if blinks {
                self.0.touch();
            }
        }
    }
}

impl Pipe for &mut Plugged {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        self.0.card_from_host(message);
        Ok(())
    }

    fn read(&mut self, into: &mut [u8], _until: Instant) -> io::Result<usize> {
        let message = self.0.card_to_host().ok_or(io::ErrorKind::TimedOut)?;
        into[..message.len()].copy_from_slice(&message);
        Ok(message.len())
    }
}

fn no(err: &security_key::Error) -> No {
    let why = match err {
        security_key::Error::WrongPin(_) => Why::PinWrong,
        security_key::Error::AlreadyRegistered => Why::Registered,
        _ => Why::Failed,
    };
    No::new(why, err)
}

fn pin_of(person: &Person) -> Option<&str> {
    match person {
        Person::Pin(pin) => Some(pin),
        Person::Finger => None,
    }
}

impl Plugged {
    fn new() -> Plugged {
        Plugged(VirtualKey::new(Options { pin: Some("4711"), ..Options::default() }))
    }

    fn card(&mut self) -> Piv<Reader<&mut Plugged>> {
        let whole = self.0.configuration_descriptor();
        let at = whole.windows(2).position(|pair| pair == [54, 0x21]).unwrap();
        let mut reader = Reader::new(self, &whole[at..at + 54]).unwrap();
        reader.power_on().unwrap();
        Piv::open(reader).unwrap()
    }

    fn card_key(&mut self) -> Vec<u8> {
        self.card().keys().unwrap().remove(0).public
    }

    /// As keysd does it.
    fn answer(&mut self, request: &Request) -> Answered {
        let nothing = &mut |_| {};
        let absent = || No::new(Why::Absent, "Plug it in.");
        match request {
            Request::Make { rp, user, hash, person, exclude } => {
                let make = ctap::Make {
                    rp,
                    client_hash: hash,
                    user_id: &user.0,
                    user_name: &user.1,
                    exclude,
                    uv: false,
                };
                let mut key = ctap::Key::open(self).map_err(|err| no(&err))?;
                let made = key.make(&make, pin_of(person), nothing).map_err(|err| no(&err))?;
                let (auth_data, credential) = (made.auth_data, made.credential);
                Ok((Vec::new(), Done::Made { auth_data, credential, secrets: made.hmac_secret }))
            }
            Request::Assert { rp, hash, person, allow, .. } => {
                let ask = ctap::Ask { rp, client_hash: hash, allow, salt: None, uv: false };
                let mut key = ctap::Key::open(self).map_err(|err| no(&err))?;
                key.knows(rp, allow).map_err(|err| no(&err))?.ok_or_else(absent)?;
                let proof = key.assert(&ask, pin_of(person), nothing).map_err(|err| no(&err))?;
                Ok((
                    vec![],
                    Done::Asserted {
                        credential: proof.credential,
                        auth_data: proof.auth_data,
                        signature: proof.signature,
                        secret: None,
                    },
                ))
            }
            Request::CardKeys => {
                let lines = self.card().keys().unwrap().into_iter().map(|key| Line::Key {
                    reader: "card0".into(),
                    slot: format!("{:02x}", key.slot.number()),
                    algorithm: "p256".into(),
                    public: key.public,
                    certificate: None,
                });
                Ok((lines.collect(), Done::Nothing))
            }
            Request::Prove { key, message, pin } => {
                let mut card = self.card();
                let keys = card.keys().unwrap();
                let ours = keys.iter().find(|k| check::sha256(&k.public) == *key);
                let ours = ours.ok_or_else(absent)?;
                card.verify(pin.as_bytes(), false)
                    .map_err(|err| No::new(Why::PinWrong, format_args!("{err}")))?;
                let digest = check::sha256(message);
                Ok((vec![], Done::Signed(card.sign(ours.slot, ours.algorithm, &digest).unwrap())))
            }
            _ => Err(No::new(Why::Refused, "not here")),
        }
    }
}

/// What the tests' keysd makes of a request, in place of what the key says.
type Lies = Box<dyn FnMut(&Request, &mut Plugged) -> Answered + Send>;

/// authd's keys in a folder of their own, and a keysd.
struct Bench {
    folder: PathBuf,
    keys: SecurityKeys,
    plugged: Arc<Mutex<Plugged>>,
    lies: Arc<Mutex<Option<Lies>>>,
}

fn serve(
    stream: &UnixStream,
    plugged: &Mutex<Plugged>,
    lies: &Mutex<Option<Lies>>,
) -> io::Result<()> {
    for line in BufReader::new(stream).lines() {
        let request = Request::parse(&line?).unwrap();
        let mut plugged = plugged.lock().unwrap();
        let answered = match &mut *lies.lock().unwrap() {
            Some(lies) => lies(&request, &mut plugged),
            None => plugged.answer(&request),
        };
        let mut out = stream;
        out.write_all(Line::Touch.line().as_bytes())?;
        match answered {
            Ok((lines, done)) => {
                for line in lines {
                    out.write_all(line.line().as_bytes())?;
                }
                out.write_all(done.line().as_bytes())?;
            }
            Err(no) => out.write_all(no.line().as_bytes())?,
        }
    }
    Ok(())
}

impl Bench {
    fn new(name: &str) -> Bench {
        let folder = std::env::temp_dir().join(format!("authd-keys-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let plugged = Arc::new(Mutex::new(Plugged::new()));
        let lies = Arc::new(Mutex::new(None));
        let (theirs, told) = (Arc::clone(&plugged), Arc::clone(&lies));
        thread::spawn(move || {
            for stream in listener.incoming() {
                // authd hangs up as it likes.
                let _ = serve(&stream.unwrap(), &theirs, &told);
            }
        });
        let keys = SecurityKeys::new(&folder, &socket).unwrap();
        Bench { folder, keys, plugged, lies }
    }

    fn lie(&self, lies: impl FnMut(&Request, &mut Plugged) -> Answered + Send + 'static) {
        *self.lies.lock().unwrap() = Some(Box::new(lies));
    }

    /// What comes of `proving`, as authd's loop goes on with it.
    fn finish(&self, proving: Result<Proving, String>) -> Outcome {
        let mut proving = match proving {
            Ok(proving) => proving,
            Err(why) => return Outcome::Refused(Refused::plain(why)),
        };
        loop {
            let (fd, events, _) = proving.waits();
            let mut fds = [PollFd::new(fd, events)];
            assert_ne!(poll(&mut fds, Some(Duration::from_secs(20))).unwrap(), 0, "no answer");
            let Some(answered) = proving.asking.go_on() else { continue };
            match self.keys.answered(&mut proving, answered, NOW) {
                Outcome::Asks => {}
                outcome => return outcome,
            }
        }
    }

    fn add(&self, who: &Account, kind: KeyKind, uses: &[KeyUse]) -> Outcome {
        let card = kind == KeyKind::Card;
        let card_key = if card { self.plugged.lock().unwrap().card_key() } else { Vec::new() };
        let handle = check::random().unwrap();
        let new = New { kind, label: "Blue".into(), uses: uses.to_vec(), card_key, handle };
        let pin = if card { CARD_PIN } else { PIN };
        self.finish(self.keys.add(who.clone(), new, pin, Instant::now()))
    }

    fn added(&self, who: &Account, kind: KeyKind) -> u32 {
        match self.add(who, kind, &KeyUse::ALL) {
            Outcome::Added { key, .. } => key.number,
            other => panic!("{other:?}"),
        }
    }

    fn prove(&self, who: &Account, purpose: KeyUse, pin: &[u8]) -> Outcome {
        let account = Some(who.clone());
        self.finish(self.keys.prove(&who.name, account, false, purpose, pin, Instant::now()))
    }

    fn kept(&self, who: &Account) -> Kept {
        Kept::read(&self.folder, who.number).unwrap().unwrap()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn alice() -> Account {
    Account { name: "alice".into(), number: ALICE }
}

fn bob() -> Account {
    Account { name: "bob".into(), number: 1001 }
}

fn refused(outcome: Outcome) -> Refused {
    match outcome {
        Outcome::Refused(refused) => refused,
        other => panic!("not refused: {other:?}"),
    }
}

/// The number of the key that proved it.
fn proved(outcome: Outcome) -> u32 {
    match outcome {
        Outcome::Proved { key, .. } => key.number,
        other => panic!("not proved: {other:?}"),
    }
}

#[test]
fn a_security_key_is_registered_once_and_proves_who_its_person_is() {
    let bench = Bench::new("fido");
    assert_eq!(bench.added(&alice(), KeyKind::SecurityKey), 1);
    let first = bench.kept(&alice());
    assert_eq!(first.keys[0].shown().used, None);
    let again = refused(bench.add(&alice(), KeyKind::SecurityKey, &KeyUse::ALL));
    assert_eq!(again.words, "This security key is registered already");
    for purpose in KeyUse::ALL {
        assert_eq!(proved(bench.prove(&alice(), purpose, PIN)), 1);
    }
    let kept = bench.kept(&alice());
    assert!(kept.keys[0].count > first.keys[0].count);
    assert_eq!(kept.keys[0].used, Some(NOW));
    // The account's name and number are not told to the key.
    assert_eq!((kept.handle.len(), &kept.handle), (HANDLE, &first.handle));
}

#[test]
fn a_card_proves_who_its_person_is() {
    let bench = Bench::new("card");
    assert_eq!(bench.added(&alice(), KeyKind::Card), 1);
    assert_eq!(proved(bench.prove(&alice(), KeyUse::SignIn, CARD_PIN)), 1);
    let again = refused(bench.add(&alice(), KeyKind::Card, &KeyUse::ALL));
    assert_eq!(again.words, "This card is registered already");
    let fingerless = refused(bench.prove(&alice(), KeyUse::SignIn, b""));
    assert_eq!(fingerless.words, "A smart card checks you by its PIN. Type it");
}

#[test]
fn with_both_kinds_the_card_that_is_in_gets_the_pin_and_else_the_security_key() {
    let bench = Bench::new("both");
    let (fido, card) =
        (bench.added(&alice(), KeyKind::SecurityKey), bench.added(&alice(), KeyKind::Card));
    assert_eq!(proved(bench.prove(&alice(), KeyUse::SignIn, CARD_PIN)), card);
    bench.lie(|request, plugged| match request {
        Request::CardKeys => Ok((Vec::new(), Done::Nothing)),
        Request::Prove { .. } => panic!("the card is not in"),
        request => plugged.answer(request),
    });
    assert_eq!(proved(bench.prove(&alice(), KeyUse::SignIn, PIN)), fido);
}

#[test]
fn a_key_serves_only_its_person_and_its_uses() {
    let bench = Bench::new("whose");
    bench.add(&alice(), KeyKind::SecurityKey, &[KeyUse::Elevate]);
    let none = refused(bench.prove(&alice(), KeyUse::SignIn, PIN));
    assert_eq!((none.words.as_str(), none.counts), (NO_KEY, false));
    assert_eq!(refused(bench.prove(&bob(), KeyUse::Elevate, PIN)).words, NO_KEY);
    // Bob's key answers for alice's, as a keysd that lies would have it.
    let credential = bench.kept(&alice()).keys[0].credential.clone();
    bench.plugged.lock().unwrap().0 = Plugged::new().0;
    bench.added(&bob(), KeyKind::SecurityKey);
    let theirs = bench.kept(&bob()).keys[0].credential.clone();
    for (shown, why) in [
        (theirs.clone(), "what signed is no key of its for this"),
        (credential, "the passkey's signature is not its key's"),
    ] {
        let theirs = theirs.clone();
        bench.lie(move |request, plugged| {
            let Request::Assert { rp, hash, person, .. } = request.clone() else { panic!() };
            let allow = vec![theirs.clone()];
            let request = Request::Assert { rp, hash, person, salt: None, allow };
            let (lines, done) = plugged.answer(&request)?;
            let Done::Asserted { auth_data, signature, .. } = done else { panic!() };
            let credential = shown.clone();
            Ok((lines, Done::Asserted { credential, auth_data, signature, secret: None }))
        });
        let wrong = refused(bench.prove(&alice(), KeyUse::Elevate, PIN));
        assert_eq!((wrong.words.as_str(), wrong.counts), (NOT_TAKEN, true));
        assert_eq!(wrong.why.as_deref(), Some(why));
    }
}

#[test]
fn an_answer_is_good_for_one_challenge() {
    for kind in [KeyKind::SecurityKey, KeyKind::Card] {
        let bench = Bench::new(&format!("replay-{}", kind.word()));
        bench.added(&alice(), kind);
        let pin = if kind == KeyKind::Card { CARD_PIN } else { PIN };
        let mut first: Option<Done> = None;
        bench.lie(move |request, plugged| match &first {
            Some(first) => Ok((Vec::new(), first.clone())),
            None => {
                let answered = plugged.answer(request)?;
                first = Some(answered.1.clone());
                Ok(answered)
            }
        });
        assert_eq!(proved(bench.prove(&alice(), KeyUse::SignIn, pin)), 1);
        assert_eq!(refused(bench.prove(&alice(), KeyUse::SignIn, pin)).words, NOT_TAKEN);
    }
}

#[test]
fn what_is_signed_names_the_purpose_and_the_account() {
    let purposes = [Purpose::Add, Purpose::Use(KeyUse::SignIn), Purpose::Use(KeyUse::Elevate)];
    let mut seen = Vec::new();
    for purpose in purposes {
        for account in [ALICE, 1001] {
            let mut challenge = Challenge::new(purpose, account).unwrap();
            challenge.random = [7; 32];
            seen.push(challenge.message());
        }
    }
    let all = seen.len();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), all);
    let twice = [(); 2].map(|()| Challenge::new(Purpose::Add, ALICE).unwrap().hash());
    assert_ne!(twice[0], twice[1]);
}

#[test]
fn a_key_that_did_not_check_its_person_proves_nothing() {
    let bench = Bench::new("unchecked");
    bench.added(&alice(), KeyKind::SecurityKey);
    for (flag, why) in [(0x04, "did not check that it is you"), (0x01, "no one touched it")] {
        bench.lie(move |request, plugged| {
            let (lines, mut done) = plugged.answer(request)?;
            if let Done::Asserted { auth_data, .. } = &mut done {
                auth_data[32] &= !flag;
            }
            Ok((lines, done))
        });
        let wrong = refused(bench.prove(&alice(), KeyUse::SignIn, PIN));
        assert!(wrong.why.unwrap().contains(why));
    }
}

#[test]
fn a_key_whose_count_did_not_grow_may_have_been_copied() {
    let bench = Bench::new("copied");
    bench.added(&alice(), KeyKind::SecurityKey);
    let mut kept = bench.kept(&alice());
    kept.keys[0].count = 1_000_000;
    kept.write(&bench.folder, ALICE).unwrap();
    let wrong = refused(bench.prove(&alice(), KeyUse::SignIn, PIN));
    assert_eq!(wrong.words, COPIED);
    assert_eq!(bench.kept(&alice()), kept);
}

#[test]
fn a_wrong_pin_counts_and_a_key_that_is_not_there_does_not() {
    let bench = Bench::new("pins");
    bench.added(&alice(), KeyKind::SecurityKey);
    let wrong = refused(bench.prove(&alice(), KeyUse::SignIn, b"0000"));
    assert!(wrong.counts && wrong.why.is_none() && !wrong.words.ends_with('.'), "{wrong:?}");
    for (why, counts) in [
        (Why::PinWrong, true),
        (Why::PinBlocked, false),
        (Why::PinUnset, false),
        (Why::Absent, false),
        (Why::Timeout, false),
        (Why::Busy, false),
        (Why::Failed, false),
    ] {
        bench.lie(move |_, _| Err(No::new(why, "It is so.")));
        let told = refused(bench.prove(&alice(), KeyUse::SignIn, PIN));
        assert_eq!(told.counts, counts, "{why:?}");
        assert!(!told.words.is_empty() && !told.words.ends_with('.'), "{told:?}");
    }
    let long = refused(bench.prove(&alice(), KeyUse::SignIn, &[b'1'; PIN_MAX + 1]));
    assert!(long.words.starts_with("A PIN is a text"));
}

#[test]
fn where_keysd_is_not_or_goes_the_password_is_left() {
    let mut bench = Bench::new("gone");
    bench.added(&alice(), KeyKind::SecurityKey);
    // It stops in the middle of an answer, never ends a line, or never ends.
    let socket = bench.folder.join("other");
    let listener = UnixListener::bind(&socket).unwrap();
    bench.keys.socket = socket;
    let answers: [Vec<u8>; 4] = [
        b"touch\nok AA".to_vec(),
        vec![b'x'; 200 * 1024],
        b"card card0 mine\n".repeat(300),
        b"hello\n".to_vec(),
    ];
    let other = thread::spawn(move || {
        for answer in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = BufReader::new(&stream).read_line(&mut String::new());
            // authd hangs up on the long ones.
            let _ = stream.write_all(&answer);
        }
    });
    for _ in 0..4 {
        let told = refused(bench.prove(&alice(), KeyUse::SignIn, PIN));
        assert!(told.words.starts_with("The service for security keys"), "{told:?}");
        assert!(!told.counts);
    }
    other.join().unwrap();
    fs::remove_file(&bench.keys.socket).unwrap();
    assert_eq!(refused(bench.prove(&alice(), KeyUse::SignIn, PIN)).words, NOT_READY);
}

#[test]
fn a_name_without_a_key_is_asked_for_one_as_any_other_and_never_proves_it() {
    let bench = Bench::new("nobody");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    bench.lie(move |request, _| {
        let Request::Assert { allow, .. } = request else { panic!() };
        let credential = allow[0].clone();
        seen.lock().unwrap().push(credential.clone());
        let done = Done::Asserted {
            credential,
            auth_data: vec![5; 37],
            signature: vec![6; 70],
            secret: None,
        };
        Ok((Vec::new(), done))
    });
    for (account, name) in [(None, "zoe"), (None, "zoe"), (Some(bob()), "bob")] {
        let started = bench.keys.prove(name, account, true, KeyUse::SignIn, PIN, Instant::now());
        let wrong = refused(bench.finish(started));
        assert_eq!((wrong.words.as_str(), wrong.counts), (NOT_TAKEN, true));
    }
    let asked = asked.lock().unwrap();
    assert!(asked[0] == asked[1] && asked[0] != asked[2] && asked[0].len() == 64);
}

#[test]
fn a_key_that_is_removed_while_it_is_asked_proves_nothing() {
    let mut bench = Bench::new("removed");
    let number = bench.added(&alice(), KeyKind::SecurityKey);
    let (account, now) = (Some(alice()), Instant::now());
    let started = bench.keys.prove("alice", account, false, KeyUse::SignIn, PIN, now);
    let good_for = GoodFor { account: ALICE, purpose: KeyUse::SignIn, asker: 0 };
    let ticket = bench.keys.tickets.give(good_for, Instant::now()).unwrap();
    assert_eq!(bench.keys.remove(&alice(), number).unwrap().label, "Blue");
    assert!(refused(bench.finish(started)).counts);
    assert!(!bench.keys.tickets.take(ticket.as_bytes(), good_for, Instant::now()));
    // The next key gets another number.
    assert!(bench.keys.remove(&alice(), number).unwrap_err().contains("user key list"));
    assert_eq!(bench.added(&alice(), KeyKind::Card), number + 1);
}

#[test]
fn an_account_has_so_many_keys_and_no_more() {
    let bench = Bench::new("many");
    bench.added(&alice(), KeyKind::SecurityKey);
    let mut kept = bench.kept(&alice());
    while kept.keys.len() < KEYS_MAX {
        let mut key = kept.keys[0].clone();
        key.public.push(0);
        kept.add(key);
    }
    kept.write(&bench.folder, ALICE).unwrap();
    let full = refused(bench.add(&alice(), KeyKind::Card, &KeyUse::ALL));
    assert!(full.words.contains("Remove one first"), "{full:?}");
}

#[test]
fn a_card_whose_key_is_another_is_not_registered() {
    let bench = Bench::new("other-card");
    bench.lie(|request, _| {
        Plugged::new().answer(request).or_else(|_| Ok((vec![], Done::Signed(vec![1; 70]))))
    });
    let told = refused(bench.add(&alice(), KeyKind::Card, &KeyUse::ALL));
    assert!(told.words.contains("is not registered"), "{told:?}");
    assert_eq!(Kept::read(&bench.folder, ALICE).unwrap(), None);
    for public in [&b""[..], b"\x30\x03\x02\x01\x01", &[0x30; 91]] {
        assert!(!check::is_card_key(public));
    }
}

#[test]
fn a_state_folder_without_keys_or_with_a_broken_file_asks_no_key() {
    let bench = Bench::new("files");
    // As authd before security keys left it.
    assert_eq!(Kept::read(&bench.folder, ALICE).unwrap(), None);
    assert!(!bench.keys.anyone_signs_in([ALICE, 1001].into_iter()));
    assert_eq!(refused(bench.prove(&alice(), KeyUse::Elevate, PIN)).words, NO_KEY);
    bench.added(&alice(), KeyKind::SecurityKey);
    let file = bench.folder.join(ALICE.to_string());
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o7777, 0o600);
    assert!(bench.keys.anyone_signs_in([1001, ALICE].into_iter()));
    let text = fs::read_to_string(&file).unwrap();
    for broken in [
        String::new(),
        text.replace("\"format\": 1", "\"format\": 2"),
        text.replace("\"next\": 2", "\"next\": 1"),
        text.replace("sign-in,elevate", "sign-in,ssh"),
        text.replace("\"count\"", "\"counted\""),
    ] {
        assert_ne!(broken, text);
        fs::write(&file, broken).unwrap();
        assert!(Kept::read(&bench.folder, ALICE).is_err());
        assert!(matches!(bench.prove(&alice(), KeyUse::SignIn, PIN), Outcome::Refused(_)));
        assert!(!bench.keys.anyone_signs_in([ALICE].into_iter()));
    }
}

#[test]
fn the_keyring_s_line_is_said_once() {
    let bench = Bench::new("once");
    assert!(!bench.keys.tells_of_keyring(ALICE));
    bench.added(&alice(), KeyKind::SecurityKey);
    assert!(bench.keys.tells_of_keyring(ALICE));
    assert!(!bench.keys.tells_of_keyring(ALICE));
}

fn session(terminal: &str, from: &str, remote: bool, elevated: bool) -> Session {
    Session {
        name: "alice".into(),
        terminal: terminal.into(),
        from: from.into(),
        number: ALICE,
        group: ALICE,
        elevated,
        remote,
        recorded: !elevated,
        job: None,
    }
}

#[test]
fn a_session_is_at_the_computer_where_it_began() {
    let console = session("pts/1", "", false, false);
    let ssh = session("pts/2", "192.0.2.7", true, false);
    let web = session("pts/3", "192.0.2.8", false, false);
    let page = session(console::TERMINAL, "", false, false);
    let sessions = [console, ssh, web, page];
    let here = |one: &Session, on_screen| is_here(sessions.iter(), one, on_screen);
    assert!(here(&sessions[0], false));
    for away in &sessions[1..] {
        assert!(!here(away, true), "{}", away.terminal);
    }
    // An elevated command is where it was elevated.
    assert!(here(&session("pts/1", "", false, true), false));
    for terminal in ["pts/2", "pts/3", "pts/9", console::TERMINAL] {
        assert!(!here(&session(terminal, "", false, true), false), "{terminal}");
    }
    assert!(here(&session("pts/9", "", false, true), true));
}

/// authd with the accounts of `files`, whose password is `secret`.
fn authd(bench: &Bench) -> (Authd, Files) {
    let hash = accounts::hash::hash(
        b"secret",
        &[3; accounts::hash::SALT],
        accounts::hash::Cost { memory_kib: 8, passes: 1, lanes: 1 },
    );
    let hash = hash.unwrap();
    let files = Files {
        users: accounts::users(
            "alice:x:1000:1000::/users/alice:/bin/sh\nbob:x:1001:1001::/users/bob:/bin/sh\n\
             carol:x:1002:1002::/users/carol:/bin/sh\n",
        ),
        groups: accounts::groups(""),
        passwords: accounts::passwords(&format!("alice:{hash}:\nbob:{hash}:\ncarol:!{hash}:\n")),
        sharing: accounts::passwords(""),
        lifecycle: lifecycle::Lifecycle::default(),
    };
    let listener = UnixListener::bind(bench.folder.join("authd")).unwrap();
    let keys = SecurityKeys::new(&bench.folder, &bench.keys.socket).unwrap();
    let children = fs::File::open("/dev/null").unwrap();
    (Authd::new(listener, None, children, keys), files)
}

const SESSIOND: Peer = Peer { process: 400, user: 300, login: 0 };
const PROGRAM: Peer = Peer { process: 500, user: ALICE, login: 7 };

#[test]
fn a_ticket_goes_where_a_password_may_be_left_out_and_nowhere_else() {
    let bench = Bench::new("tickets");
    let (mut authd, files) = authd(&bench);
    let now = Instant::now();
    let give = |authd: &mut Authd, account, purpose| {
        let good_for = GoodFor { account, purpose, asker: SESSIOND.user };
        authd.security_keys.tickets.give(good_for, now).unwrap()
    };
    let sign_in = KeyUse::SignIn;
    let ticket = give(&mut authd, ALICE, sign_in);
    let bytes = ticket.as_bytes();
    // Changing a password, the keyring and adding a key ask by this.
    let wrong = authd.check_password_why(&files, "alice", bytes, "x".into(), SESSIOND, now);
    assert!(matches!(wrong, Err((_, _, Checked::Wrong))));
    let proof = authd.check_proof_why(&files, "alice", bytes, sign_in, SESSIOND, now);
    assert!(matches!(proof, Ok(Proof::Key)));
    assert_eq!(Proof::Key.opens_keyring(bytes), b"");
    let again = authd.check_proof_why(&files, "alice", bytes, sign_in, SESSIOND, now);
    assert!(matches!(again, Err((_, next, Checked::Wrong)) if next > now));
    // The password goes on working, and a right proof forgets the wrong tries.
    let password = authd.check_proof_why(&files, "alice", b"secret", sign_in, SESSIOND, now);
    assert!(matches!(password, Ok(Proof::Password)));
    assert!(!authd.wrong.contains_key(&("alice".to_string(), SESSIOND.source())));
    // Another's, and one for something else.
    let ticket = give(&mut authd, ALICE, sign_in);
    assert!(authd.check_proof(&files, "bob", ticket.as_bytes(), sign_in, SESSIOND, now).is_err());
    let ticket = give(&mut authd, ALICE, sign_in);
    let elevate = KeyUse::Elevate;
    assert!(authd.check_proof(&files, "alice", ticket.as_bytes(), elevate, SESSIOND, now).is_err());
}

#[test]
fn a_disabled_account_is_told_so_after_a_right_proof_as_after_its_password() {
    let bench = Bench::new("disabled");
    let (mut authd, files) = authd(&bench);
    let now = Instant::now();
    let good_for = GoodFor { account: 1002, purpose: KeyUse::SignIn, asker: SESSIOND.user };
    let ticket = authd.security_keys.tickets.give(good_for, now).unwrap();
    let told =
        authd.check_proof_why(&files, "carol", ticket.as_bytes(), KeyUse::SignIn, SESSIOND, now);
    assert!(matches!(told, Err((_, _, Checked::Closed))));
}

#[test]
fn a_ticket_from_the_trusted_prompt_is_for_the_program_that_asked() {
    let bench = Bench::new("prompt");
    let (mut authd, files) = authd(&bench);
    let (now, elevate) = (Instant::now(), KeyUse::Elevate);
    let good_for = GoodFor { account: ALICE, purpose: elevate, asker: SESSIOND.user };
    let ticket = authd.security_keys.tickets.give(good_for, now).unwrap();
    let bytes = ticket.as_bytes();
    authd.hand_over_ticket(bytes, SESSIOND, PROGRAM);
    assert!(authd.check_proof(&files, "alice", bytes, elevate, SESSIOND, now).is_err());
    let ticket = authd.security_keys.tickets.give(good_for, now).unwrap();
    authd.hand_over_ticket(ticket.as_bytes(), SESSIOND, PROGRAM);
    let proof = authd.check_proof(&files, "alice", ticket.as_bytes(), elevate, PROGRAM, now);
    assert!(matches!(proof, Ok(Proof::Key)));
}

#[test]
fn a_prompt_says_first_that_a_key_answers_it() {
    let asked = |by_key| super::super::Asked {
        id: 7,
        request: accounts::request::Request::NeedsOwner,
        until: Instant::now(),
        prompt: accounts::request::Prompt::Ask {
            id: 7,
            terminal: "pts/0".into(),
            name: "alice".into(),
            shown: "ls".into(),
        },
        by_key,
        told: false,
    };
    assert_eq!(asked(false).lines(), "ask 7 pts/0 alice ls\n");
    assert_eq!(asked(true).lines(), "key 7\nask 7 pts/0 alice ls\n");
}
