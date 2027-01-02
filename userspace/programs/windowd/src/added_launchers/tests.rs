// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests of [`AddedLaunchers`]: whom the person is asked for and what
//! they see, what bundled is asked to keep, and what the app is told.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use input::abi::BTN_LEFT;
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::DisconnectReason;
use smithay::utils::Rectangle;
use sysapi::memory::MemoryFile;
use sysapi::poll::{PollFd, poll};
use window_frame::Zoom;
use window_frame::consent::Spot;

use super::*;
use crate::picture::On;

const BROWSER: &str = "org.example.browser";
const SECOND: u64 = 1_000_000_000;

/// The data of a program the tests make up.
#[derive(Debug)]
struct Made;

impl ClientData for Made {
    fn initialized(&self, _client: ClientId) {}

    fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {}
}

/// A program the tests made up: its object, and the end of its connection
/// that it reads.
struct Program {
    object: ObjectId,
    wire: UnixStream,
}

/// The objects on a display of their own, a screen to show the cards on, and
/// a bundled that says `answer` to everything.
struct Rig {
    display: Display<Shell>,
    launchers: AddedLaunchers,
    cards: Cards,
    dress: Dress,
    on: On,
    now: u64,
    /// What bundled was asked.
    asked: Receiver<String>,
}

impl Rig {
    fn new(name: &str, answer: &'static [u8]) -> Rig {
        let display = Display::<Shell>::new().unwrap();
        let socket = std::env::temp_dir().join(format!("added-{}-{name}", std::process::id()));
        // One that a test of before left is in the way.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let (tell, asked) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut line = String::new();
                let mut stream = BufReader::new(stream.unwrap());
                stream.read_line(&mut line).unwrap();
                stream.get_mut().write_all(answer).unwrap();
                if tell.send(line).is_err() {
                    return;
                }
            }
        });
        let launchers = AddedLaunchers { socket, ..AddedLaunchers::new(&display.handle()) };
        let screen = Rectangle::new((0, 0).into(), (1280, 800).into());
        let (cards, on) = (Cards::new(SECOND / 2), (screen, Zoom::ONE));
        let dress = Dress::default();
        Rig { display, launchers, cards, dress, on, now: SECOND, asked }
    }

    /// A program of the app `bundle`, or of none.
    fn program(&mut self, bundle: Option<&str>) -> Program {
        let (ours, wire) = UnixStream::pair().unwrap();
        let client = self.display.handle().insert_client(ours, Arc::new(Made)).unwrap();
        let handle = self.display.handle().backend_handle();
        let object = handle.create_object::<Shell>(client.id(), &LAUNCHERS, 1, Arc::new(Offer));
        let object = object.unwrap();
        self.launchers.bound(object.clone(), bundle.map(str::to_owned));
        Program { object, wire }
    }

    /// What `program` has been sent since this was last asked, in words.
    fn heard(&mut self, program: &mut Program) -> Vec<String> {
        self.display.flush_clients().unwrap();
        program.wire.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        // It ends with there being no more for now.
        let _ = program.wire.read_to_end(&mut bytes);
        let (mut heard, mut rest) = (Vec::new(), &bytes[..]);
        let number = |bytes: &[u8]| u32::from_ne_bytes(bytes[..4].try_into().unwrap());
        while !rest.is_empty() {
            let head = number(&rest[4..]);
            let (body, after) = rest[8..].split_at((head >> 16) as usize - 8);
            let opcode = (head & 0xffff) as u16;
            rest = after;
            let mut said = LAUNCHERS.events[usize::from(opcode)].name.to_owned();
            if opcode != object::READY {
                // A string is its length with the zero byte, then the bytes,
                // padded to four.
                let length = number(body) as usize;
                said += &format!(" {}", std::str::from_utf8(&body[4..3 + length]).unwrap());
                if opcode == object::REFUSED {
                    let reason = Reason::of(number(&body[4 + length.next_multiple_of(4)..]));
                    said += &format!(" {reason:?}");
                }
            }
            heard.push(said);
        }
        heard
    }

    /// `program` adds `word`, called `name`.
    fn add(&mut self, program: &Program, word: &str, name: &str) {
        self.add_with(program, [word, name, "maps.example.org"], 1).unwrap();
        self.pictured();
    }

    fn add_with(&mut self, program: &Program, texts: [&str; 3], of: u8) -> Result<(), Fault> {
        let file = MemoryFile::sealed_with([&vec![of; 32 * 32 * 4][..]]).unwrap();
        self.launchers.add(self.now, &program.object, texts, (file, 32))
    }

    /// Hears the next that the thread did, if it does anything.
    fn made(&mut self) {
        let Some(fd) = self.launchers.waited_on() else { return };
        let mut fds = [PollFd::new(fd, libc::POLLIN)];
        let second = Some(Duration::from_secs(1));
        if poll(&mut fds, second).unwrap() > 0 {
            self.launchers.hear(self.now);
        }
    }

    /// Hears what the thread did until every picture is made that it was
    /// asked for. What it was asked before, as to keep another, is done then.
    fn pictured(&mut self) {
        while !self.launchers.pictures.is_empty() {
            self.made();
        }
    }

    /// Shows the card, if one waits and none shows, and hands out the
    /// answers, as the desktop does.
    fn settle(&mut self) {
        loop {
            let told = self.cards.take_told();
            let done = told.is_empty();
            for (id, told) in told {
                assert!(self.launchers.told(self.now, id, told));
            }
            let launchers = Launchers::default();
            self.launchers.settle(self.now, &launchers, &self.dress, &mut self.cards);
            let none = std::iter::empty();
            if !self.cards.settle(self.now, &self.dress, || self.on, none) && done {
                break;
            }
        }
        self.cards.drawn(self.now);
    }

    /// The person clicks the card's button at place `at`, once it counts.
    fn click(&mut self, at: usize) {
        self.settle();
        self.now += 2 * SECOND;
        self.settle();
        let at = self.cards.middle_of(Spot::Button(at));
        // The pointer comes from beside the card.
        self.cards.point(&self.dress, (0.0, 0.0).into());
        self.cards.point(&self.dress, at);
        assert!(self.cards.press(&self.dress, self.now, BTN_LEFT, true));
        assert!(self.cards.release(&self.dress, self.now, BTN_LEFT));
        self.settle();
    }

    /// Whether a card shows.
    fn asks(&mut self) -> bool {
        self.settle();
        self.cards.over().is_some()
    }

    /// The time passes for which a card that was taken back says so.
    fn withdrawn(&mut self) {
        self.settle();
        self.now += 10 * SECOND;
        self.settle();
    }

    /// What bundled was asked next.
    fn bundled_was_asked(&self) -> String {
        self.asked.recv_timeout(Duration::from_secs(5)).expect("bundled is asked")
    }
}

/// The browser's own launcher, which says that it may add some.
fn main(removed: &[&str]) -> Launcher {
    Launcher {
        id: format!("{BROWSER}/main"),
        adds: true,
        removed: removed.iter().map(|id| (*id).to_owned()).collect(),
        ..Launcher::default()
    }
}

/// The launcher `word` that the browser added, called `name`, with the
/// picture of [`Rig::add`].
fn added(word: &str, name: &str) -> Launcher {
    let bytes = vec![1; 32 * 32 * 4];
    let png = crate::screen_picture::saving::encoded(&Pixels { size: (32, 32), bytes }).unwrap();
    use sha2::Digest as _;
    Launcher {
        id: format!("{BROWSER}/{word}"),
        name: name.into(),
        summary: "maps.example.org".into(),
        icon: format!("{:x}.png", sha2::Sha256::digest(png)),
        added: true,
        ..Launcher::default()
    }
}

#[test]
fn what_an_app_adds_is_kept_once_the_person_allows_it_and_then_it_is_told() {
    let mut rig = Rig::new("kept", b"ok\n");
    rig.launchers.set_list(&[main(&[])]);
    let mut browser = rig.program(Some(BROWSER));
    assert_eq!(rig.heard(&mut browser), ["ready"]);
    rig.add(&browser, "maps", "Maps");
    assert!(rig.asks());
    assert!(rig.asked.try_recv().is_err() && rig.heard(&mut browser).is_empty());
    rig.click(YES);
    let asked = "launcher-add\torg.example.browser/maps\tMaps\tmaps.example.org\n";
    assert_eq!(rig.bundled_was_asked(), asked);
    rig.made();
    assert!(rig.heard(&mut browser).is_empty(), "no menu has it yet");
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    assert_eq!(rig.heard(&mut browser), ["added maps"]);

    // As it is, it is there, and nobody is asked. Changed, the card says so.
    rig.add(&browser, "maps", "Maps");
    assert_eq!(rig.heard(&mut browser), ["added maps"]);
    assert!(!rig.asks());
    rig.add(&browser, "maps", "Other maps");
    assert!(rig.asks());
}

#[test]
fn the_card_says_what_the_app_says_of_it_and_what_it_is_called_now() {
    let picture = Picture {
        png: Arc::default(),
        file: String::new(),
        side: 32,
        pixels: Arc::new(vec![0; 32 * 32 * 4]),
    };
    let wanted = Wanted {
        number: 1,
        object: ObjectId::null(),
        bundle: BROWSER.into(),
        word: "maps".into(),
        name: "Maps".into(),
        summary: "maps.example.org".into(),
        step: Step::Pictured,
    };
    let said = |sheet: &Sheet| -> Vec<String> {
        let words = sheet.parts.iter().map(|part| match part {
            Part::Sentence(words) | Part::Pictured { words, .. } => words.plain(),
            Part::Line { label, value } => format!("{label}: {value}"),
            part => panic!("{part:?}"),
        });
        words.chain(sheet.buttons.iter().map(|button| button.words.to_owned())).collect()
    };
    let new = wanted.sheet("Browser", &picture, None);
    let asks = "Browser wants to add an app to the Super menu.";
    assert_eq!(
        said(&new),
        [asks, "Maps", "What it says it is: maps.example.org", "Add", "Don't add"]
    );
    assert!(!new.buttons[new.default].gives, "no is what a key in passing says");
    let change = wanted.sheet("Browser", &picture, Some("Old maps"));
    let asks = "Browser wants to change an app it added to the Super menu.";
    let says = "What it says it is: maps.example.org";
    assert_eq!(
        said(&change),
        [asks, "Maps", says, "Its name now: Old maps", "Change", "Don't change"]
    );
}

#[test]
fn a_no_is_told_and_the_app_has_to_wait_before_it_asks_for_that_one_again() {
    let mut rig = Rig::new("no", b"ok\n");
    rig.launchers.set_list(&[main(&[]), added("mail", "Mail")]);
    let mut browser = rig.program(Some(BROWSER));
    rig.add(&browser, "maps", "Maps");
    rig.add(&browser, "news", "News");
    rig.click(1);
    assert_eq!(rig.heard(&mut browser), ["listed mail", "ready", "refused maps Declined"]);
    assert!(rig.asks(), "another one is another question");
    rig.click(YES);
    assert!(rig.bundled_was_asked().contains("/news"));
    rig.made();
    rig.add(&browser, "maps", "Maps");
    assert_eq!(rig.heard(&mut browser), ["refused maps Declined"]);
    assert!(!rig.asks());
    // What is there stays so.
    rig.add(&browser, "mail", "Mail");
    assert_eq!(rig.heard(&mut browser), ["added mail"]);
    rig.now += 61 * SECOND;
    rig.add(&browser, "maps", "Maps");
    assert!(rig.asks());
}

#[test]
fn after_the_third_no_in_a_row_the_app_has_to_wait_with_any() {
    let mut rig = Rig::new("noes", b"ok\n");
    rig.launchers.set_list(&[main(&[])]);
    let mut browser = rig.program(Some(BROWSER));
    for word in ["a", "b", "c", "d", "e"] {
        rig.add(&browser, word, "A");
    }
    for _ in 0..3 {
        rig.click(1);
    }
    let all = ["a", "b", "c", "d", "e"].map(|word| format!("refused {word} Declined"));
    assert_eq!(rig.heard(&mut browser)[1..], all, "what waits is refused with the third");
    assert!(!rig.asks());
    rig.add(&browser, "f", "A");
    assert_eq!(rig.heard(&mut browser), ["refused f Declined"]);
    rig.now += 61 * SECOND;
    rig.add(&browser, "f", "A");
    rig.click(YES);
    // A yes forgets them.
    rig.add(&browser, "g", "A");
    rig.click(1);
    rig.add(&browser, "h", "A");
    assert!(rig.asks());
}

#[test]
fn only_an_app_that_declares_it_adds_launchers_and_none_in_place_of_its_own() {
    let mut rig = Rig::new("only", b"ok\n");
    let mut browser = rig.program(Some(BROWSER));
    rig.add(&browser, "maps", "Maps");
    assert_eq!(rig.heard(&mut browser), ["refused maps Failed"], "the list is not there yet");
    let notes = Launcher { id: "org.example.notes/main".into(), ..Launcher::default() };
    rig.launchers.set_list(&[main(&[]), notes]);
    assert_eq!(rig.heard(&mut browser), ["ready"]);
    rig.add(&browser, "main", "Browser");
    assert_eq!(rig.heard(&mut browser), ["refused main Failed"]);
    let mut new = rig.program(Some("org.example.new"));
    rig.add(&new, "maps", "Maps");
    assert_eq!(rig.heard(&mut new), ["refused maps Failed"], "the list has not the app yet");
    for bundle in [None, Some("org.example.notes")] {
        let mut other = rig.program(bundle);
        rig.add(&other, "maps", "Maps");
        assert_eq!(rig.heard(&mut other), ["refused maps NotDeclared"], "{bundle:?}");
    }
    assert!(!rig.asks());
}

#[test]
fn an_app_has_so_many_launchers_and_so_many_that_wait() {
    let mut rig = Rig::new("many", b"ok\n");
    let mut browser = rig.program(Some(BROWSER));
    let of = |bundle: &str, count: usize| -> Vec<Launcher> {
        let id = |n| format!("{bundle}/a{n}");
        (0..count).map(|n| Launcher { id: id(n), ..added("a", "A") }).collect()
    };
    let others = OF_PERSON_MAX - OF_APP_MAX;
    for (its, of_others) in [(OF_APP_MAX, 0), (others, OF_APP_MAX)] {
        let all = [of(BROWSER, its), of("org.example.games", of_others), vec![main(&[])]];
        rig.launchers.set_list(&all.concat());
        rig.heard(&mut browser);
        rig.add(&browser, "maps", "Maps");
        assert_eq!(rig.heard(&mut browser), ["refused maps Full"], "before anyone is asked");
    }
    rig.launchers.set_list(&[main(&[])]);
    for n in 0..=ASKED_MOST {
        rig.add(&browser, &format!("b{n}"), "B");
    }
    assert_eq!(rig.heard(&mut browser), [format!("refused b{ASKED_MOST} Full")]);
}

#[test]
fn what_an_app_sends_faster_than_it_is_done_is_refused() {
    let mut rig = Rig::new("flood", b"ok\n");
    rig.launchers.set_list(&[main(&[]), added("mail", "Mail")]);
    let mut browser = rig.program(Some(BROWSER));
    rig.heard(&mut browser);
    // Each replaces the one before, and its picture is still to be made.
    for _ in 0..=OF_APP_MAX {
        rig.add_with(&browser, ["maps", "Maps", ""], 1).unwrap();
    }
    assert_eq!(rig.heard(&mut browser), ["refused maps Full"]);
    assert_eq!((rig.launchers.wanted.len(), rig.launchers.pictures.len()), (1, OF_APP_MAX));
    rig.pictured();
    assert!(rig.asks() && rig.heard(&mut browser).is_empty(), "the last one is asked for");
    for _ in 0..1000 {
        rig.launchers.remove(rig.now, &browser.object, "mail").unwrap();
    }
    assert_eq!(rig.launchers.removing.len(), 1);
    assert_eq!(rig.launchers.removing[0].objects, [browser.object.clone()]);
    assert!(rig.bundled_was_asked().contains("/mail"));
    rig.made();
    rig.launchers.set_list(&[main(&["mail"])]);
    assert_eq!(rig.heard(&mut browser), ["removed mail"]);
    assert!(rig.launchers.removing.is_empty() && rig.asked.try_recv().is_err());
}

#[test]
fn each_object_of_an_app_is_told_for_itself_and_there_are_so_many() {
    let mut rig = Rig::new("objects", b"ok\n");
    rig.launchers.set_list(&[main(&[]), added("mail", "Mail")]);
    let mut all: Vec<Program> = (0..OBJECTS_MOST).map(|_| rig.program(Some(BROWSER))).collect();
    for program in &mut all {
        assert_eq!(rig.heard(program), ["listed mail", "ready"]);
    }
    let mut more = rig.program(Some(BROWSER));
    rig.add(&more, "maps", "Maps");
    rig.launchers.remove(rig.now, &more.object, "mail").unwrap();
    assert_eq!(rig.heard(&mut more), ["refused maps Full", "refused mail Full"]);
    let mut games = rig.program(Some("org.example.games"));
    let of_games = Launcher { id: "org.example.games/main".into(), ..main(&[]) };
    rig.launchers.set_list(&[main(&[]), added("mail", "Mail"), of_games]);
    assert_eq!(rig.heard(&mut games), ["ready"], "another app has its own");

    // Two ask for the same: it is one launcher, and each has its answer.
    let [first, second] = &mut all[..2] else { unreachable!() };
    rig.add(first, "maps", "Maps");
    rig.add(second, "maps", "Maps");
    rig.click(YES);
    rig.bundled_was_asked();
    rig.made();
    rig.launchers.set_list(&[main(&[]), added("mail", "Mail"), added("maps", "Maps")]);
    assert_eq!(rig.heard(first), ["added maps"]);
    assert!(rig.heard(second).is_empty() && rig.asks());
    rig.launchers.unbound(rig.now, &first.object);
    assert!(rig.asks(), "the other's stays");
}

#[test]
fn what_is_gone_is_told_to_each_object_until_the_app_let_go_of_it() {
    let mut rig = Rig::new("removed", b"ok\n");
    rig.launchers.set_list(&[main(&["maps"]), added("mail", "Mail")]);
    let mut browser = rig.program(Some(BROWSER));
    assert_eq!(rig.heard(&mut browser), ["listed mail", "removed maps", "ready"]);
    rig.launchers.set_list(&[main(&["maps", "mail"])]);
    assert_eq!(rig.heard(&mut browser), ["removed mail"]);
    // The app ended before it was done.
    rig.launchers.unbound(rig.now, &browser.object);
    let mut browser = rig.program(Some(BROWSER));
    assert_eq!(rig.heard(&mut browser), ["removed mail", "removed maps", "ready"]);
    for word in ["news", "maps", "maps"] {
        rig.launchers.let_go(&browser.object, word).unwrap();
    }
    assert_eq!(rig.bundled_was_asked(), "launcher-told\torg.example.browser/maps\n");
    let mut second = rig.program(Some(BROWSER));
    assert_eq!(rig.heard(&mut second), ["removed mail", "ready"], "the list has both still");
    rig.launchers.set_list(&[main(&["mail"])]);
    rig.launchers.let_go(&browser.object, "mail").unwrap();
    assert_eq!(rig.bundled_was_asked(), "launcher-told\torg.example.browser/mail\n");
    // Added and removed once more, it is told again, and let go of again.
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    rig.launchers.set_list(&[main(&["maps"])]);
    assert_eq!(rig.heard(&mut browser), ["removed maps"]);
    rig.launchers.let_go(&browser.object, "maps").unwrap();
    assert_eq!(rig.bundled_was_asked(), "launcher-told\torg.example.browser/maps\n");
}

#[test]
fn a_change_of_what_the_person_removes_meanwhile_is_asked_no_more() {
    let mut rig = Rig::new("meanwhile", b"ok\n");
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    let mut browser = rig.program(Some(BROWSER));
    rig.add(&browser, "maps", "Other maps");
    rig.add(&browser, "mail", "Mail");
    assert!(rig.asks());
    rig.launchers.set_list(&[main(&["maps"])]);
    let heard = rig.heard(&mut browser);
    assert_eq!(heard, ["listed maps", "ready", "removed maps", "refused maps Declined"]);
    rig.withdrawn();
    rig.click(YES);
    assert!(rig.bundled_was_asked().contains("/mail"), "the next card is of the other");
}

#[test]
fn one_that_is_removed_and_added_again_at_once_is_asked_for_anew() {
    let mut rig = Rig::new("again", b"ok\n");
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    let mut browser = rig.program(Some(BROWSER));
    rig.launchers.remove(rig.now, &browser.object, "maps").unwrap();
    rig.add(&browser, "maps", "Maps");
    rig.launchers.set_list(&[main(&["maps"])]);
    assert_eq!(rig.heard(&mut browser), ["listed maps", "ready", "removed maps"]);
    assert!(rig.asks(), "the list of before had it still");
}

#[test]
fn an_app_that_the_list_has_not_is_told_nothing_of_its_launchers() {
    let mut rig = Rig::new("away", b"ok\n");
    rig.launchers.set_list(&[]);
    let mut browser = rig.program(Some(BROWSER));
    assert!(rig.heard(&mut browser).is_empty());
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    assert_eq!(rig.heard(&mut browser), ["listed maps", "ready"]);
    rig.launchers.set_list(&[]);
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    assert!(rig.heard(&mut browser).is_empty(), "nothing changed for it");
}

#[test]
fn an_app_removes_its_own_and_hears_that_it_is_gone_or_that_it_is_not() {
    let mut rig = Rig::new("gone", b"error the disk is full\n");
    rig.launchers.set_list(&[main(&[]), added("maps", "Maps")]);
    let mut browser = rig.program(Some(BROWSER));
    rig.heard(&mut browser);
    rig.launchers.remove(rig.now, &browser.object, "news").unwrap();
    assert_eq!(rig.heard(&mut browser), ["removed news"], "it was never there");
    rig.launchers.remove(rig.now, &browser.object, "maps").unwrap();
    assert_eq!(rig.bundled_was_asked(), "launcher-remove\torg.example.browser/maps\n");
    rig.made();
    assert_eq!(rig.heard(&mut browser), ["refused maps Failed"]);
    // What waits for the person is taken back with it.
    rig.add(&browser, "mail", "Mail");
    assert!(rig.asks());
    rig.launchers.remove(rig.now, &browser.object, "mail").unwrap();
    assert_eq!(rig.heard(&mut browser), ["refused mail Failed", "removed mail"]);
    rig.withdrawn();
    assert!(rig.launchers.wanted.is_empty() && !rig.asks());
}

#[test]
fn an_app_that_ends_takes_its_card_with_it_and_bundled_s_no_is_told() {
    let mut rig = Rig::new("ends", b"error the disk is full\n");
    rig.launchers.set_list(&[main(&[])]);
    let browser = rig.program(Some(BROWSER));
    rig.add(&browser, "maps", "Maps");
    assert!(rig.asks());
    rig.launchers.unbound(rig.now, &browser.object);
    assert!(rig.launchers.wanted.is_empty() && rig.launchers.gone.len() == 1);
    rig.settle();

    let mut browser = rig.program(Some(BROWSER));
    rig.now += 10 * SECOND;
    rig.add(&browser, "maps", "Maps");
    rig.click(YES);
    rig.bundled_was_asked();
    rig.made();
    assert_eq!(rig.heard(&mut browser), ["ready", "refused maps Failed"]);
}

#[test]
fn what_no_program_may_send_ends_its_connection() {
    let mut rig = Rig::new("wrong", b"ok\n");
    rig.launchers.set_list(&[main(&[])]);
    let mut browser = rig.program(Some(BROWSER));
    let long = "m".repeat(TEXT_MOST + 1);
    for texts in [["Maps", "M", ""], ["", "M", ""], ["maps", &long, ""], ["maps", "M", &long]] {
        assert_eq!(rig.add_with(&browser, texts, 1), Err(Fault::BadText));
    }
    let now = rig.now;
    let mut picture = |file: OwnedFd, side: u32| {
        rig.launchers.add(now, &browser.object, ["maps", "Maps", ""], (file, side))
    };
    let sealed = |bytes: usize| MemoryFile::sealed_with([&vec![0; bytes][..]]).unwrap();
    for (file, side) in [
        (sealed(32 * 32 * 4 - 1), 32),
        (sealed(31 * 31 * 4), 31),
        (sealed(257 * 257 * 4), 257),
        (std::fs::File::open("/dev/zero").unwrap().into(), 32),
    ] {
        assert_eq!(picture(file, side), Err(Fault::BadPicture), "{side}");
    }
    assert_eq!(rig.launchers.remove(now, &browser.object, "a b"), Err(Fault::BadText));
    assert_eq!(rig.launchers.let_go(&browser.object, "a b"), Err(Fault::BadText));
    // A name of nothing that shows is the web site's fault, not the app's.
    assert_eq!(rig.add_with(&browser, ["maps", "\u{200b} ", ""], 1), Ok(()));
    assert_eq!(rig.heard(&mut browser), ["ready", "refused maps Failed"]);
}

#[test]
fn a_text_is_one_line_that_shows_and_is_cut_where_it_is_too_long() {
    assert_eq!(fitted("  Maps\n and\tmore ", 40), "Maps and more");
    assert_eq!(fitted("Ma\u{200b}ps\u{202e}", 40), "Maps");
    assert_eq!(fitted(&"m".repeat(40), 40), "m".repeat(40));
    assert_eq!(fitted(&"m".repeat(41), 40), format!("{}…", "m".repeat(39)));
    // A family of one picture is cut to those that are whole.
    let family = "👨\u{200d}👩\u{200d}👧";
    assert_eq!(fitted(family, 40), family);
    assert_eq!(fitted(family, 3), "👨…");
    for text in ["Maps", family, &"m ".repeat(60)] {
        assert_eq!(check_name(&fitted(text, NAME_MAX)), Ok(()), "{text}");
    }
}
