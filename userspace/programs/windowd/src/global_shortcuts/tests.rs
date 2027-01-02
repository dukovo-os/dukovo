// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests of [`Shortcuts`]: the answers, the clash between two apps,
//! what is kept by bundle ID, the card's answers, and when a shortcut
//! fires.

use std::io::Read;
use std::os::unix::net::UnixStream;

use input::abi::{
    BTN_LEFT, KEY_A, KEY_DELETE, KEY_ESC, KEY_F13, KEY_L, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT,
    KEY_M, KEY_N, KEY_SPACE, KEY_T,
};
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::{DisconnectReason, ObjectId};
use smithay::utils::Rectangle;
use window_frame::Zoom;
use window_frame::consent::Spot;

use super::*;
use crate::cards::{ASK_WITHIN_NS, WITHDRAWN_NS};
use crate::picture::On;

/// The data of a program the tests make up.
#[derive(Debug)]
struct Made;

impl ClientData for Made {
    fn initialized(&self, _client: ClientId) {}

    fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {}
}

/// What a program heard of its object.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Accepted(String, String),
    Changed(String, String),
    Refused(String, Reason),
    Pressed(String),
    Released(String),
}

fn accepted(command: &str, key: &str) -> Heard {
    Heard::Accepted(command.to_owned(), key.to_owned())
}

fn changed(command: &str, key: &str) -> Heard {
    Heard::Changed(command.to_owned(), key.to_owned())
}

fn refused(command: &str, reason: Reason) -> Heard {
    Heard::Refused(command.to_owned(), reason)
}

fn pressed(command: &str) -> Heard {
    Heard::Pressed(command.to_owned())
}

fn released(command: &str) -> Heard {
    Heard::Released(command.to_owned())
}

/// A program the tests made up: the end of its connection it reads.
struct Program {
    client: ClientId,
    wire: UnixStream,
}

impl Program {
    /// What the program has been sent since this was last asked.
    fn heard(&mut self) -> Vec<Heard> {
        self.wire.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        let _ = self.wire.read_to_end(&mut bytes);
        let mut heard = Vec::new();
        let mut at = 0;
        while at + 8 <= bytes.len() {
            let head = u32::from_ne_bytes(bytes[at + 4..at + 8].try_into().unwrap());
            let (size, opcode) = ((head >> 16) as usize, (head & 0xffff) as u16);
            let body = &bytes[at + 8..at + size];
            at += size;
            let number =
                |place: usize| u32::from_ne_bytes(body[place..place + 4].try_into().unwrap());
            // A string is its length with the zero byte, then the bytes,
            // padded to four.
            let string = |place: usize| {
                let length = number(place) as usize;
                let text = &body[place + 4..place + 4 + length.saturating_sub(1)];
                (String::from_utf8(text.to_vec()).unwrap(), place + 4 + length.next_multiple_of(4))
            };
            let (command, next) = string(0);
            heard.push(match opcode {
                object::ACCEPTED => Heard::Accepted(command, string(next).0),
                object::CHANGED => Heard::Changed(command, string(next).0),
                object::REFUSED => Heard::Refused(command, Reason::of(number(next))),
                object::PRESSED => Heard::Pressed(command),
                object::RELEASED => Heard::Released(command),
                other => panic!("an event of number {other} that the protocol has not"),
            });
        }
        heard
    }
}

/// Shortcuts on a display of their own, the programs the tests make
/// up, and a screen to show the card on.
struct Rig {
    display: Display<Shell>,
    shortcuts: Shortcuts,
    cards: Cards,
    dress: Dress,
    on: On,
    now: u64,
}

const SECOND: u64 = 1_000_000_000;

impl Rig {
    fn new() -> Rig {
        let display = Display::<Shell>::new().unwrap();
        let shortcuts = Shortcuts::new(&display.handle(), keys::typing("us"));
        let screen = Rectangle::new((0, 0).into(), (1280, 800).into());
        let (cards, on) = (Cards::new(SECOND / 2), (screen, Zoom::ONE));
        Rig { display, shortcuts, cards, dress: Dress::default(), on, now: SECOND }
    }

    fn program(&mut self) -> Program {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let client = self.display.handle().insert_client(ours, Arc::new(Made)).unwrap();
        Program { client: client.id(), wire: theirs }
    }

    /// The object of `program` that is the app `bundle`, or no app's.
    fn object(&mut self, program: &Program, bundle: Option<&str>) -> ObjectId {
        let id = self
            .display
            .handle()
            .backend_handle()
            .create_object::<Shell>(program.client.clone(), &GLOBAL_SHORTCUTS, 1, Arc::new(Offer))
            .unwrap();
        let app =
            bundle.map_or(String::new(), |bundle| bundle.rsplit('.').next().unwrap().to_owned());
        self.shortcuts.bound(id.clone(), bundle.map(str::to_owned), &app);
        id
    }

    /// An app of the bundle `bundle` with an object.
    fn app(&mut self, bundle: &str) -> (Program, ObjectId) {
        let program = self.program();
        let id = self.object(&program, Some(bundle));
        (program, id)
    }

    fn propose(&mut self, id: &ObjectId, command: &str, key: &str) {
        let label = format!("Label of {command}");
        self.shortcuts.propose(self.now, id, [command, &label, key]).unwrap();
    }

    fn flush(&mut self) {
        self.display.flush_clients().unwrap();
    }

    /// Shows the card, if one waits and none shows, and hands out the
    /// answers, as the desktop does.
    fn settle(&mut self) {
        loop {
            let told = self.cards.take_told();
            let done = told.is_empty();
            for (id, told) in told {
                assert!(self.shortcuts.told(self.now, &self.dress, &mut self.cards, id, told));
            }
            self.shortcuts.settle(self.now, &self.dress, &mut self.cards);
            let none = std::iter::empty();
            if !self.cards.settle(self.now, &self.dress, || self.on, none) && done {
                break;
            }
        }
        self.cards.drawn(self.now);
    }

    /// The proposal whose card shows.
    fn front(&self) -> &Asked {
        self.shortcuts.asking.iter().find(|asked| asked.card.is_some()).expect("a card")
    }

    /// The person clicks the card's button `choice`, once it counts.
    fn click(&mut self, choice: Choice) {
        self.settle();
        self.now += 2 * SECOND;
        self.settle();
        let at = self.front().step.choices().iter().position(|each| *each == choice);
        let at = self.cards.middle_of(Spot::Button(at.expect("a button")));
        // The pointer comes from beside the card.
        self.cards.point(&self.dress, (0.0, 0.0).into());
        self.cards.point(&self.dress, at);
        assert!(self.cards.press(&self.dress, self.now, BTN_LEFT, true));
        assert!(self.cards.release(&self.dress, self.now, BTN_LEFT));
        self.settle();
    }

    fn key(&mut self, held: &ModifiersState, code: u16) -> bool {
        self.shortcuts.key(&self.dress, &mut self.cards, held, code)
    }

    /// Whether the next key is the card's.
    fn takes_key(&self) -> bool {
        self.cards.waits_for_key().is_some()
    }
}

fn held(ctrl: bool, alt: bool, shift: bool, logo: bool) -> ModifiersState {
    ModifiersState { ctrl, alt, shift, logo, ..ModifiersState::default() }
}

fn ctrl_alt() -> ModifiersState {
    held(true, true, false, false)
}

/// A rig with the app `bundle` whose proposal for `key` was allowed.
fn allowed(bundle: &str, command: &str, key: &str) -> (Rig, Program, ObjectId) {
    let mut rig = Rig::new();
    rig.shortcuts.set_session(false, true);
    let (mut program, id) = rig.app(bundle);
    rig.propose(&id, command, key);
    rig.settle();
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(program.heard(), vec![accepted(command, key)]);
    (rig, program, id)
}

#[test]
fn a_key_that_windowd_keeps_is_never_had_and_the_card_asks_for_another() {
    let keys = ["Ctrl+Alt+Delete", "Ctrl+Alt+T", "Super+L", "Alt+Tab", "Super+D", "Ctrl+Insert"];
    for key in keys {
        let mut rig = Rig::new();
        rig.shortcuts.set_session(false, true);
        let (mut program, id) = rig.app("org.example.notes");
        rig.propose(&id, "quick", key);
        rig.settle();
        rig.flush();
        // The app hears nothing of why, and has no key.
        assert_eq!(program.heard(), vec![], "{key}");
        assert!(rig.takes_key(), "{key}");
        assert_eq!(rig.front().step.choices(), [Choice::Refuse], "{key}");
        assert!(rig.front().note.as_ref().is_some_and(|note| note.contains("kept")), "{key}");
        // Escape has no first question to go back to, and a key that
        // cannot be had is not taken.
        assert!(rig.key(&held(false, false, false, false), KEY_ESC));
        assert!(rig.key(&held(false, false, false, true), KEY_L));
        assert_eq!(rig.front().step, Step::Instead, "{key}");
        assert!(rig.key(&ctrl_alt(), KEY_N));
        rig.click(Choice::Allow);
        rig.flush();
        assert_eq!(program.heard(), vec![changed("quick", "Ctrl+Alt+N")], "{key}");
    }
}

#[test]
fn a_key_that_is_typed_with_or_is_no_key_is_refused_with_its_reason() {
    let mut rig = Rig::new();
    let (mut program, id) = rig.app("org.example.notes");
    rig.propose(&id, "bare", "N");
    rig.propose(&id, "shifted", "Shift+F1");
    rig.propose(&id, "nothing", "Hyper+N");
    rig.propose(&id, "two", "Ctrl+K Ctrl+C");
    rig.flush();
    assert_eq!(
        program.heard(),
        vec![
            refused("bare", Reason::Types),
            refused("shifted", Reason::Types),
            refused("nothing", Reason::InvalidKey),
            refused("two", Reason::InvalidKey),
        ]
    );
}

#[test]
fn a_program_that_is_no_app_has_no_shortcut_and_nothing_is_asked() {
    let mut rig = Rig::new();
    let program = rig.program();
    let id = rig.object(&program, None);
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    assert!(rig.cards.over().is_none());
    let mut program = program;
    rig.flush();
    assert_eq!(program.heard(), vec![refused("quick", Reason::NoApp)]);
}

#[test]
fn a_key_that_is_held_by_another_app_is_refused() {
    let (mut rig, _notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let (mut mail, mail_id) = rig.app("org.example.mail");
    rig.propose(&mail_id, "compose", "ctrl + alt + n");
    rig.propose(&mail_id, "inbox", "Ctrl+Alt+M");
    rig.settle();
    rig.flush();
    assert_eq!(mail.heard(), vec![]);
    assert!(rig.front().note.as_ref().is_some_and(|note| note.contains("another program")));
}

#[test]
fn two_apps_that_ask_for_one_key_are_asked_in_turn_and_the_second_to_be_allowed_loses() {
    let mut rig = Rig::new();
    let ((mut notes, notes_id), (mut mail, mail_id)) =
        (rig.app("org.example.notes"), rig.app("org.example.mail"));
    rig.propose(&notes_id, "quick", "Ctrl+Alt+N");
    rig.propose(&mail_id, "compose", "Ctrl+Alt+N");
    rig.settle();
    // One card shows at a time: the first proposal's.
    assert_eq!(rig.shortcuts.asking.len(), 2);
    rig.click(Choice::Allow);
    rig.settle();
    // The second app's card is asked of the key the first now holds.
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(notes.heard(), vec![accepted("quick", "Ctrl+Alt+N")]);
    assert_eq!(mail.heard(), vec![]);
    assert!(rig.takes_key());
    let note = rig.front().note.clone();
    assert_eq!(note.as_deref(), Some("Ctrl+Alt+N is held by another program. Press another key."));
}

#[test]
fn an_app_cannot_claim_the_choice_kept_for_another() {
    let (mut rig, _notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let kept = rig.shortcuts.kept.clone();
    // A second app that proposes the same command ID for another key
    // is asked, not answered from the first app's choice.
    let (mut other, other_id) = rig.app("org.example.other");
    rig.propose(&other_id, "quick", "Ctrl+Alt+M");
    rig.flush();
    assert_eq!(other.heard(), vec![]);
    rig.settle();
    assert!(rig.cards.over().is_some());
    assert_eq!(rig.shortcuts.kept, kept);
}

#[test]
fn a_key_the_person_chose_for_an_app_not_running_is_taken_for_another() {
    let (rig, _notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    // Notes has quit; another app proposes its key.
    let kept = rig.shortcuts.kept.clone();
    let mut again = Rig::new();
    again.shortcuts.set_kept(&kept);
    let (mut other, other_id) = again.app("org.example.other");
    again.propose(&other_id, "jot", "Ctrl+Alt+N");
    again.settle();
    again.flush();
    assert_eq!(other.heard(), vec![]);
    again.click(Choice::Refuse);
    again.flush();
    assert_eq!(other.heard(), vec![refused("jot", Reason::Declined)]);
}

#[test]
fn the_choice_is_kept_for_the_bundle_and_the_app_is_not_asked_again() {
    let (mut rig, _notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let chose = rig.shortcuts.take_chose();
    let expected = settings::Choice {
        group: GROUP,
        entry: Some("org.example.notes".to_owned()),
        key: "quick".to_owned(),
        value: "Ctrl+Alt+N".into(),
        layout: None,
    };
    assert_eq!(chose, vec![expected]);
    // The app starts again: a new connection of the same bundle.
    let kept = rig.shortcuts.kept.clone();
    let mut again = Rig::new();
    again.shortcuts.set_kept(&kept);
    let (mut notes, id) = again.app("org.example.notes");
    again.propose(&id, "quick", "Ctrl+Alt+N");
    again.settle();
    again.flush();
    assert_eq!(notes.heard(), vec![accepted("quick", "Ctrl+Alt+N")]);
    assert!(again.cards.over().is_none());
    assert!(again.shortcuts.take_chose().is_empty());
}

/// A person who gave the Notes that they have now removed the keys Ctrl+Alt+N,
/// with an app of another maker in its place, before bundled said so.
fn taken_over() -> Rig {
    let mut rig = Rig::new();
    let quick = [("quick".to_owned(), "Ctrl+Alt+N".to_owned())].into();
    rig.shortcuts.await_makers();
    rig.shortcuts.set_kept(&[("org.example.notes".to_owned(), quick)].into());
    rig.shortcuts.set_session(false, true);
    rig
}

fn of_another() -> BTreeMap<String, u32> {
    [("org.example.notes".to_owned(), 1)].into()
}

#[test]
fn the_app_of_another_maker_with_a_removed_apps_id_has_none_of_its_keys() {
    let mut rig = taken_over();
    rig.shortcuts.set_makers(rig.now, of_another());
    // The key starts nothing.
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+M");
    rig.settle();
    rig.flush();
    assert_eq!(notes.heard(), vec![]);
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(notes.heard(), vec![accepted("quick", "Ctrl+Alt+M")]);
    // What is said of it is kept beside what was said of the first.
    let chose = rig.shortcuts.take_chose();
    assert_eq!(chose[0].entry.as_deref(), Some("org.example.notes~2"));
    assert_eq!(rig.shortcuts.kept["org.example.notes"]["quick"], "Ctrl+Alt+N");
}

#[test]
fn the_first_makers_app_that_comes_back_has_its_keys_again() {
    let mut rig = taken_over();
    rig.shortcuts.set_makers(rig.now, of_another());
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
    rig.shortcuts.set_makers(rig.now, BTreeMap::new());
    let fired = rig.shortcuts.fired(&ctrl_alt(), KEY_N).unwrap();
    assert_eq!((&*fired.bundle, &*fired.command), ("org.example.notes", "quick"));
}

#[test]
fn an_app_is_given_no_key_before_it_is_known_of_whom_it_is_and_is_answered_then() {
    for (makers, told) in
        [(of_another(), vec![]), (BTreeMap::new(), vec![accepted("quick", "Ctrl+Alt+N")])]
    {
        let mut rig = taken_over();
        let (mut notes, id) = rig.app("org.example.notes");
        // It proposes again and again, and takes one back.
        for _ in 0..1000 {
            rig.propose(&id, "quick", "Ctrl+Alt+N");
        }
        rig.propose(&id, "jot", "Ctrl+Alt+M");
        rig.shortcuts.withdraw(rig.now, &id, "jot");
        assert_eq!(rig.shortcuts.early.len(), 1);
        rig.settle();
        rig.flush();
        assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
        assert_eq!((notes.heard(), rig.cards.over().is_none()), (vec![], true));
        rig.shortcuts.set_makers(rig.now, makers);
        rig.settle();
        rig.flush();
        assert_eq!(notes.heard(), told);
        assert_eq!(rig.cards.over().is_some(), told.is_empty(), "the person is asked");
    }
    let mut rig = taken_over();
    let (_notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.shortcuts.unbound(rig.now, &id);
    assert!(rig.shortcuts.early.is_empty());
}

#[test]
fn what_the_person_chose_in_place_of_the_proposal_is_told_as_changed() {
    let mut rig = Rig::new();
    let kept: Kept =
        [("org.example.notes".to_owned(), [("quick".to_owned(), "Ctrl+Alt+M".to_owned())].into())]
            .into();
    rig.shortcuts.set_kept(&kept);
    rig.shortcuts.set_session(false, true);
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.flush();
    assert_eq!(notes.heard(), vec![changed("quick", "Ctrl+Alt+M")]);
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_M).is_some());
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
}

#[test]
fn an_app_that_runs_is_told_of_the_key_that_the_person_gives_it_in_settings_or_takes_away() {
    let (mut rig, mut notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let (mut clips, id) = rig.app("org.example.clips");
    rig.propose(&id, "paste", "Ctrl+Alt+M");
    rig.settle();
    rig.click(Choice::Allow);
    rig.flush();
    notes.heard();
    clips.heard();
    let kept = |quick: &str, paste: &str| -> Kept {
        let one = |command: &str, key: &str| [(command.to_owned(), key.to_owned())].into();
        [
            ("org.example.notes".to_owned(), one("quick", quick)),
            ("org.example.clips".to_owned(), one("paste", paste)),
        ]
        .into()
    };
    // The same again, as the file is read after an answer, tells nothing.
    rig.shortcuts.set_kept(&kept("Ctrl+Alt+N", "Ctrl+Alt+M"));
    rig.flush();
    assert_eq!((notes.heard(), clips.heard()), (vec![], vec![]));
    // The key of the one goes to the other while it is down.
    rig.shortcuts.fired(&ctrl_alt(), KEY_M).unwrap();
    rig.shortcuts.set_kept(&kept("Ctrl+Alt+M", ""));
    rig.flush();
    let gone = [pressed("paste"), released("paste"), refused("paste", Reason::Declined)];
    assert_eq!(clips.heard(), gone);
    assert_eq!(notes.heard(), vec![changed("quick", "Ctrl+Alt+M")]);
    assert_eq!(rig.shortcuts.fired(&ctrl_alt(), KEY_M).unwrap().command, "quick");
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
    // One without a key can be given one, and never one of the desktop's.
    rig.shortcuts.set_kept(&kept("Ctrl+Alt+Delete", "Ctrl+Alt+N"));
    rig.flush();
    assert_eq!(clips.heard(), vec![changed("paste", "Ctrl+Alt+N")]);
    let heard = notes.heard();
    assert_eq!(heard.last(), Some(&refused("quick", Reason::Kept)));
    // Only the answers on the two cards are for the file.
    assert_eq!(rig.shortcuts.take_chose().len(), 2);
}

#[test]
fn a_shortcut_the_person_did_not_allow_is_refused_at_once_from_then_on() {
    let mut rig = Rig::new();
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    rig.click(Choice::Refuse);
    rig.flush();
    assert_eq!(notes.heard(), vec![refused("quick", Reason::Declined)]);
    assert!(rig.cards.over().is_none());
    let chose = rig.shortcuts.take_chose();
    assert_eq!(chose.len(), 1);
    assert_eq!(chose[0].value, serde_json::json!(""));
    // Asked again, the answer is the same and no card shows.
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    rig.flush();
    assert_eq!(notes.heard(), vec![refused("quick", Reason::Declined)]);
    assert!(rig.cards.over().is_none());
}

#[test]
fn change_key_takes_the_next_chord_the_person_presses_and_allow_then_tells_changed() {
    let mut rig = Rig::new();
    rig.shortcuts.set_session(false, true);
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    assert!(!rig.takes_key());
    rig.click(Choice::ChangeKey);
    assert!(rig.takes_key());
    // A modifier alone is not the chord yet.
    assert!(!rig.key(&held(true, false, false, false), KEY_LEFTCTRL));
    assert!(rig.key(&ctrl_alt(), KEY_M));
    assert!(!rig.takes_key());
    let key = Some(rig.front().key.written.clone());
    assert_eq!(key.as_deref(), Some("Ctrl+Alt+M"));
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(notes.heard(), vec![changed("quick", "Ctrl+Alt+M")]);
    let chose = rig.shortcuts.take_chose();
    assert_eq!(chose[0].value, serde_json::json!("Ctrl+Alt+M"));
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_M).is_some());
}

#[test]
fn a_key_that_cannot_be_had_is_said_on_the_card_and_another_is_waited_for() {
    let (mut rig, _notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let (_mail, mail_id) = rig.app("org.example.mail");
    rig.propose(&mail_id, "compose", "Ctrl+Alt+M");
    rig.settle();
    rig.click(Choice::ChangeKey);
    let says = |rig: &Rig| rig.front().note.clone();
    // What windowd keeps, what another app holds, what types, and a
    // key that is no character.
    assert!(rig.key(&ctrl_alt(), KEY_T));
    assert_eq!(
        says(&rig).as_deref(),
        Some("Ctrl+Alt+T is kept by the desktop. Press another key.")
    );
    assert!(rig.key(&ctrl_alt(), KEY_N));
    assert_eq!(
        says(&rig).as_deref(),
        Some("Ctrl+Alt+N is held by another program. Press another key.")
    );
    assert!(rig.key(&held(false, false, false, false), KEY_A));
    assert_eq!(says(&rig).as_deref(), Some("A types. Hold Ctrl, Alt or Super with it."));
    assert!(rig.takes_key());
    // Escape goes back to the first question, which keeps the proposal.
    assert!(rig.key(&held(false, false, false, false), KEY_ESC));
    assert!(!rig.takes_key());
    let key = Some(rig.front().key.written.clone());
    assert_eq!(key.as_deref(), Some("Ctrl+Alt+M"));
}

#[test]
fn a_key_is_the_cards_only_while_it_waits_for_one() {
    let mut rig = Rig::new();
    let (_notes, id) = rig.app("org.example.notes");
    assert!(!rig.key(&ctrl_alt(), KEY_M));
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    assert!(!rig.key(&ctrl_alt(), KEY_M));
}

#[test]
fn a_card_not_answered_in_a_minute_goes_and_the_app_is_told_without_anything_kept() {
    let mut rig = Rig::new();
    let (mut notes, id) = rig.app("org.example.notes");
    let (mut mail, mail_id) = rig.app("org.example.mail");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.propose(&mail_id, "compose", "Ctrl+Alt+M");
    rig.settle();
    rig.now += ASK_WITHIN_NS - 1;
    rig.settle();
    rig.flush();
    assert_eq!(notes.heard(), vec![]);
    rig.now += 1;
    rig.settle();
    rig.flush();
    assert_eq!(notes.heard(), vec![refused("quick", Reason::Declined)]);
    assert!(rig.shortcuts.take_chose().is_empty());
    // The next card shows, with its own minute.
    assert_eq!(mail.heard(), vec![]);
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(mail.heard(), vec![accepted("compose", "Ctrl+Alt+M")]);
}

#[test]
fn a_proposal_for_a_command_that_waits_replaces_the_first() {
    let mut rig = Rig::new();
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    rig.propose(&id, "quick", "Ctrl+Alt+M");
    assert_eq!(rig.shortcuts.asking.len(), 1);
    // The first says that it was withdrawn before the other shows.
    rig.settle();
    rig.now += WITHDRAWN_NS;
    rig.settle();
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(notes.heard(), vec![accepted("quick", "Ctrl+Alt+M")]);
}

#[test]
fn a_program_that_goes_takes_its_shortcuts_and_its_card_with_it() {
    let (mut rig, _notes, id) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let (_mail, mail_id) = rig.app("org.example.mail");
    rig.propose(&mail_id, "compose", "Ctrl+Alt+M");
    rig.settle();
    assert!(rig.cards.over().is_some());
    rig.shortcuts.unbound(rig.now, &mail_id);
    rig.settle();
    rig.now += WITHDRAWN_NS;
    rig.settle();
    assert!(rig.cards.over().is_none());
    assert!(rig.shortcuts.asking.is_empty());
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_some());
    rig.shortcuts.unbound(rig.now, &id);
    assert!(rig.shortcuts.entries.is_empty() && rig.shortcuts.held.is_empty());
}

/// A rig in which the person allowed a key of an app that ended since.
fn ended() -> Rig {
    let (mut rig, _notes, id) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    rig.shortcuts.unbound(rig.now, &id);
    rig
}

#[test]
fn a_key_of_an_app_that_does_not_run_starts_it_and_reaches_it_then() {
    let mut rig = ended();
    let mut starts = Vec::new();
    for _ in 0..2 {
        let fired = rig.shortcuts.fired(&ctrl_alt(), KEY_N).unwrap();
        assert_eq!((&fired.bundle[..], &fired.command[..]), ("org.example.notes", "quick"));
        rig.shortcuts.released(KEY_N);
        rig.shortcuts.start_apps(|app| {
            starts.push(app.to_owned());
            Some(7)
        });
    }
    assert_eq!(starts, ["org.example.notes"]);
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "other", "Ctrl+Alt+O");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.flush();
    let heard = [accepted("quick", "Ctrl+Alt+N"), pressed("quick"), released("quick")];
    assert_eq!(notes.heard(), heard);
    // The next start is not for this press.
    rig.shortcuts.unbound(rig.now, &id);
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.flush();
    assert_eq!(notes.heard(), [accepted("quick", "Ctrl+Alt+N")]);
}

#[test]
fn a_key_starts_no_app_that_runs_or_that_the_person_refused_one_and_none_while_locked() {
    let nothing = |rig: &mut Rig| {
        rig.shortcuts.start_apps(|app| panic!("{app} is started"));
    };
    let mut rig = ended();
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_M).is_none());
    assert!(rig.shortcuts.fired(&held(false, false, false, false), KEY_N).is_none());
    rig.shortcuts.set_session(true, true);
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
    rig.shortcuts.set_session(false, true);
    // It runs, and has yet to propose the command.
    let (_notes, id) = rig.app("org.example.notes");
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
    rig.shortcuts.unbound(rig.now, &id);
    let refused = [("quick".to_owned(), String::new())].into();
    rig.shortcuts.set_kept(&[("org.example.notes".to_owned(), refused)].into());
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
    nothing(&mut rig);
}

#[test]
fn a_press_that_started_no_app_is_forgotten() {
    let mut rig = ended();
    let mut starts = 0;
    for answer in [Some(7), None, Some(8)] {
        assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_some());
        rig.shortcuts.start_apps(|_| {
            starts += 1;
            answer
        });
        rig.shortcuts.not_started(7);
    }
    assert_eq!(starts, 3);
    // The last one still starts, and is not waited for forever.
    let mut waking = Waking::default();
    waking.wake("org.example.notes", "quick", 0);
    assert!(!waking.take("org.example.notes", "other", SECOND));
    waking.wake("org.example.notes", "other", 30 * SECOND - 1);
    assert!(!waking.take("org.example.notes", "quick", 30 * SECOND));
}

#[test]
fn an_app_that_proposes_for_too_many_commands_or_with_bad_text_is_at_fault() {
    let mut rig = Rig::new();
    let (_notes, id) = rig.app("org.example.notes");
    for number in 0..COMMANDS_MOST {
        let command = format!("command-{number}");
        assert_eq!(rig.shortcuts.propose(rig.now, &id, [&command, "Label", "Ctrl+Alt+Q"]), Ok(()));
    }
    let more = rig.shortcuts.propose(rig.now, &id, ["one-more", "Label", "Ctrl+Alt+Q"]);
    assert_eq!(more, Err(Fault::TooMany));
    // A command that is proposed again is no more.
    assert_eq!(rig.shortcuts.propose(rig.now, &id, ["command-0", "Label", "Ctrl+Alt+Q"]), Ok(()));
    let long = "x".repeat(COMMAND_MOST + 1);
    // A label is judged by what shows of it.
    let bad = [
        ["", "Label", "Ctrl+Alt+Q"],
        ["a", "", "Ctrl+Alt+Q"],
        ["a", " \n\t", "Ctrl+Alt+Q"],
        ["a", "\u{a0}\u{3000}", "Ctrl+Alt+Q"],
        [&long, "Label", "x"],
    ];
    for texts in bad {
        assert_eq!(rig.shortcuts.propose(rig.now, &id, texts), Err(Fault::BadText), "{texts:?}");
    }
    let long = "x".repeat(KEY_MOST + 1);
    assert_eq!(rig.shortcuts.propose(rig.now, &id, ["a", "Label", &long]), Err(Fault::BadText));
}

#[test]
fn the_texts_of_a_request_are_read_or_found_wrong() {
    let word = |text: &[u8]| Argument::Str(Some(Box::new(CString::new(text).unwrap())));
    let args = [word(b"quick"), word(b"Quick note"), word(b"Ctrl+Alt+N")];
    assert_eq!(texts(&args), Some(Ok(["quick", "Quick note", "Ctrl+Alt+N"])));
    let args = [word(b"quick"), word(b"Quick \xff"), word(b"Ctrl+Alt+N")];
    assert_eq!(texts(&args), Some(Err(Fault::BadText)));
    assert_eq!(texts(&[Argument::Uint(1)]), None);
}

#[test]
fn an_accepted_shortcut_is_pressed_and_released_for_its_app_alone() {
    let (mut rig, mut notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    let (mut mail, mail_id) = rig.app("org.example.mail");
    rig.propose(&mail_id, "compose", "Ctrl+Alt+M");
    rig.settle();
    rig.click(Choice::Allow);
    rig.flush();
    mail.heard();
    let fired = rig.shortcuts.fired(&ctrl_alt(), KEY_N);
    let fired = fired.unwrap();
    assert_eq!((&*fired.bundle, &*fired.command), ("org.example.notes", "quick"));
    assert!(fired.program.is_some());
    // A press that comes again while it is down is no second press.
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_some());
    rig.shortcuts.released(KEY_N);
    rig.flush();
    assert_eq!(notes.heard(), vec![pressed("quick"), released("quick")]);
    // Nobody else hears of the key.
    assert_eq!(mail.heard(), vec![]);
}

#[test]
fn a_key_that_is_no_accepted_shortcut_is_not_fired() {
    let (mut rig, _notes, _) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_M).is_none());
    assert!(rig.shortcuts.fired(&held(true, false, false, false), KEY_N).is_none());
    assert!(rig.shortcuts.fired(&held(true, true, true, false), KEY_N).is_none());
    assert!(rig.shortcuts.fired(&held(true, true, false, false), KEY_SPACE).is_none());
}

#[test]
fn a_shortcut_that_waits_for_the_person_is_not_fired() {
    let mut rig = Rig::new();
    rig.shortcuts.set_session(false, true);
    let (_notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_N).is_none());
}

#[test]
fn a_held_shortcut_ends_when_the_key_or_a_modifier_of_it_is_let_go() {
    let (mut rig, mut notes, _) = allowed("org.example.notes", "talk", "Ctrl+Alt+Space");
    for (up, name) in [(KEY_SPACE, "the key"), (KEY_LEFTCTRL, "ctrl"), (KEY_LEFTALT, "alt")] {
        assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_SPACE).is_some(), "{name}");
        rig.shortcuts.released(up);
        rig.flush();
        assert_eq!(notes.heard(), vec![pressed("talk"), released("talk")], "{name}");
    }
    // A key the shortcut does not hold ends nothing.
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_SPACE).is_some());
    rig.shortcuts.released(KEY_LEFTSHIFT);
    rig.shortcuts.released(KEY_A);
    rig.flush();
    assert_eq!(notes.heard(), vec![pressed("talk")]);
}

#[test]
fn nothing_fires_while_the_session_is_locked_or_the_desktop_is_not_in_front() {
    let (mut rig, mut notes, _) = allowed("org.example.notes", "talk", "Ctrl+Alt+Space");
    rig.shortcuts.set_session(true, true);
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_SPACE).is_none());
    rig.shortcuts.set_session(false, false);
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_SPACE).is_none());
    rig.flush();
    assert_eq!(notes.heard(), vec![]);
    rig.shortcuts.set_session(false, true);
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_SPACE).is_some());
}

#[test]
fn a_key_that_is_down_is_let_go_when_the_session_locks() {
    let (mut rig, mut notes, _) = allowed("org.example.notes", "talk", "Ctrl+Alt+Space");
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_SPACE).is_some());
    rig.shortcuts.set_session(true, true);
    rig.flush();
    assert_eq!(notes.heard(), vec![pressed("talk"), released("talk")]);
    // It is let go once: the release that follows is nobody's.
    rig.shortcuts.released(KEY_SPACE);
    rig.flush();
    assert_eq!(notes.heard(), vec![]);
}

#[test]
fn the_secure_key_and_keys_windowd_keeps_are_never_a_shortcut_whatever_was_kept() {
    // A file written by hand may name a kept key: it is refused when
    // the app proposes.
    let mut rig = Rig::new();
    let kept: Kept = [(
        "org.example.notes".to_owned(),
        [("quick".to_owned(), "Ctrl+Alt+Delete".to_owned())].into(),
    )]
    .into();
    rig.shortcuts.set_kept(&kept);
    rig.shortcuts.set_session(false, true);
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.flush();
    assert_eq!(notes.heard(), vec![refused("quick", Reason::Kept)]);
    assert!(rig.shortcuts.fired(&ctrl_alt(), KEY_DELETE).is_none());
}

#[test]
fn a_key_with_no_modifier_is_refused_even_beyond_f12_and_with_one_it_is_kept() {
    let mut rig = Rig::new();
    rig.shortcuts.set_session(false, true);
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "bare", "F13");
    rig.flush();
    assert_eq!(notes.heard(), vec![refused("bare", Reason::Types)]);
    rig.propose(&id, "talk", "Alt+F13");
    rig.settle();
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(notes.heard(), vec![accepted("talk", "Alt+F13")]);
    assert!(rig.shortcuts.fired(&held(false, true, false, false), KEY_F13).is_some());
}

#[test]
fn an_app_s_words_with_no_picture_of_their_own_show_as_what_they_are() {
    let mut rig = Rig::new();
    let program = rig.program();
    let id = rig.object(&program, Some("org.example.Jot\u{202E}evil"));
    let texts = ["quick", " New\u{200B}\nnote ", "Ctrl+Alt+N"];
    rig.shortcuts.propose(rig.now, &id, texts).unwrap();
    let asked = &rig.shortcuts.asking[0];
    let shows = ("Jot\\u{202e}evil", "New\\u{200b} note");
    assert_eq!((&asked.app[..], &asked.label[..]), shows);
}

#[test]
fn no_text_of_an_app_s_reads_as_the_card_s_own_words() {
    let mut rig = Rig::new();
    let (_app, id) = rig.app("org.example.APPNAME");
    rig.shortcuts.propose(rig.now, &id, ["quick", "LABEL", "Ctrl+Alt+N"]).unwrap();
    for step in [Step::Ask, Step::Press] {
        rig.shortcuts.asking[0].step = step;
        rig.shortcuts.asking[0].note = Some(note(Reason::Kept, "Ctrl+Alt+T"));
        for part in rig.shortcuts.asking[0].sheet().parts {
            let own = match part {
                Part::Sentence(words) | Part::Quiet(words) | Part::Flag { words, .. } => {
                    words.own()
                }
                Part::Line { label, .. } => label,
                other => panic!("{other:?} is looked through here first"),
            };
            assert!(!own.contains("APPNAME") && !own.contains("LABEL"), "{own}");
        }
    }
}

/// Lets a minute pass in which nobody answers the card that shows.
fn ignored(rig: &mut Rig) {
    rig.settle();
    assert!(rig.cards.over().is_some());
    rig.now += ASK_WITHIN_NS;
    rig.settle();
}

#[test]
fn an_app_whose_card_nobody_answered_waits_longer_each_time_for_its_next() {
    let mut rig = Rig::new();
    let (mut mail, mail_id) = rig.app("org.example.mail");
    for minutes in [1, 2, 4] {
        // Another connection of the app's is the same app's.
        let (mut notes, id) = rig.app("org.example.notes");
        rig.propose(&id, "quick", "Ctrl+Alt+N");
        ignored(&mut rig);
        rig.now += minutes * 60 * SECOND - 1;
        rig.propose(&id, "other", "Ctrl+Alt+O");
        rig.settle();
        rig.flush();
        let no = |command| refused(command, Reason::Declined);
        assert_eq!(notes.heard(), [no("quick"), no("other")], "{minutes}");
        assert!(rig.cards.over().is_none());
        rig.now += 1;
    }
    // Nothing is kept of it, and no other app waits for it.
    assert!(rig.shortcuts.take_chose().is_empty());
    let (_notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    ignored(&mut rig);
    rig.propose(&mail_id, "compose", "Ctrl+Alt+M");
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(mail.heard(), [accepted("compose", "Ctrl+Alt+M")]);
    // Once the person allows one, the next pause is the first again.
    rig.now += 8 * 60 * SECOND;
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.click(Choice::Allow);
    rig.propose(&id, "other", "Ctrl+Alt+O");
    ignored(&mut rig);
    rig.now += 60 * SECOND;
    rig.propose(&id, "third", "Ctrl+Alt+U");
    rig.settle();
    assert!(rig.cards.over().is_some());
}

#[test]
fn after_a_refusal_what_else_the_app_proposed_is_refused_and_nothing_is_kept_of_it() {
    let (mut rig, mut notes, id) = allowed("org.example.notes", "quick", "Ctrl+Alt+N");
    rig.shortcuts.take_chose();
    let (mut mail, mail_id) = rig.app("org.example.mail");
    rig.propose(&id, "other", "Ctrl+Alt+O");
    rig.propose(&id, "third", "Ctrl+Alt+U");
    rig.propose(&mail_id, "compose", "Ctrl+Alt+M");
    rig.click(Choice::Refuse);
    rig.flush();
    let no = |command| refused(command, Reason::Declined);
    assert_eq!(notes.heard(), [no("other"), no("third")]);
    let chose: Vec<String> =
        rig.shortcuts.take_chose().into_iter().map(|choice| choice.key).collect();
    assert_eq!(chose, ["other"]);
    // What the person allowed before is answered without a card.
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.flush();
    assert_eq!(notes.heard(), [accepted("quick", "Ctrl+Alt+N")]);
    rig.click(Choice::Allow);
    rig.flush();
    assert_eq!(mail.heard(), [accepted("compose", "Ctrl+Alt+M")]);
}

#[test]
fn an_app_does_not_keep_a_card_up_by_taking_it_back() {
    let mut rig = Rig::new();
    let (_notes, id) = rig.app("org.example.notes");
    // One that did not show yet was nothing to the person.
    for key in ["Ctrl+Alt+N", "Ctrl+Alt+O", "Ctrl+Alt+U"] {
        rig.propose(&id, "quick", key);
    }
    rig.settle();
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    rig.now += WITHDRAWN_NS;
    rig.settle();
    assert!(rig.cards.takes_answers());
    // It ends as its second shows.
    rig.shortcuts.unbound(rig.now, &id);
    rig.settle();
    let (mut notes, id) = rig.app("org.example.notes");
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.now += 60 * SECOND - 1;
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    rig.flush();
    let no = || refused("quick", Reason::Declined);
    assert_eq!(notes.heard(), [no(), no()]);
    assert!(rig.cards.over().is_none());
    rig.now += 1;
    rig.propose(&id, "quick", "Ctrl+Alt+N");
    rig.settle();
    assert!(rig.cards.over().is_some());
}
