// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of what a chain's first command lets the chain reach.

use super::{Refusal, Stricter, Terms, stricter};
use crate::chain::{Chain, WorkOf};
use crate::command::{Commands, uses};
use crate::{Attributes, DateTime, Origin, Text};

const PLAIN: Attributes = Attributes::new();

/// A command that asks to remove the item of a name.
#[derive(Clone, Debug, PartialEq)]
struct Remove(&'static str, Attributes);

impl Commands for Remove {
    fn id(&self) -> &'static str {
        "drafts.remove"
    }

    fn attributes(&self) -> Attributes {
        self.1
    }

    fn message(&self) -> Option<Text> {
        const ENGLISH: &str = "drafts-remove = Remove\n    .confirm = Remove { $name }?";
        Some(Text::message_in("drafts-remove", ENGLISH).arg("name", self.0))
    }
}

/// Another command that asks the same question as [`Remove`].
#[derive(Clone, Debug, PartialEq)]
struct Discard(&'static str);

impl Commands for Discard {
    fn id(&self) -> &'static str {
        "outbox.discard"
    }

    fn attributes(&self) -> Attributes {
        PLAIN.confirm()
    }

    fn message(&self) -> Option<Text> {
        const ENGLISH: &str = "outbox-discard = Discard\n    .confirm = Remove { $name }?";
        Some(Text::message_in("outbox-discard", ENGLISH).arg("name", self.0))
    }
}

fn terms(attributes: Attributes) -> Terms {
    Terms::of_attributes(&attributes)
}

fn client(attributes: Attributes) -> Chain {
    Chain::new(Origin::client("Terminal"), "mail.send", &attributes)
}

#[test]
fn a_mark_the_first_command_lacks_is_stricter() {
    let camera = PLAIN.uses(&[uses::DEVICE_CAMERA]);
    for (then, mark) in [
        (PLAIN.always_ask(), Stricter::AlwaysAsk),
        (PLAIN.destructive(), Stricter::Destructive),
        (camera, Stricter::Uses(uses::DEVICE_CAMERA)),
    ] {
        assert_eq!(stricter(&terms(PLAIN), &terms(then)), Some(mark));
        assert_eq!(stricter(&terms(then), &terms(then)), None);
        assert_eq!(stricter(&terms(then), &terms(PLAIN)), None);
    }
    // One mark says nothing of another.
    let destructive = terms(PLAIN.destructive());
    assert_eq!(stricter(&destructive, &terms(PLAIN.always_ask())), Some(Stricter::AlwaysAsk));
    // An identifier that sends is held to the first command's `uses`, and
    // is asked about there.
    assert_eq!(stricter(&terms(PLAIN), &terms(PLAIN.uses(&[uses::MAIL_SEND]))), None);
}

#[test]
fn a_question_the_person_was_not_asked_is_stricter() {
    let asks = |name| Terms::of(&Remove(name, PLAIN.confirm()));
    let first = asks("Draft 3");
    assert_eq!(stricter(&terms(PLAIN), &first), Some(Stricter::Confirm));
    assert_eq!(stricter(&first, &asks("Draft 3")), None);
    assert_eq!(stricter(&first, &asks("Draft 4")), Some(Stricter::Confirm));
    let same = Terms::of(&Discard("Draft 3"));
    assert_eq!(first.question(), same.question());
    assert_eq!(stricter(&first, &same), None);
    // A question no one can tell is not the one that was answered.
    assert_eq!(stricter(&terms(PLAIN.confirm()), &first), Some(Stricter::Confirm));
}

#[test]
fn a_client_s_chain_is_refused_a_stricter_command() {
    let marks = PLAIN.always_ask().destructive();
    let person = Chain::new(Origin::Person, "mail.send", &PLAIN);
    assert_eq!(person.refusal(&terms(marks)), None);
    assert_eq!(client(PLAIN).refusal(&terms(marks)), Some(Refusal::Stricter(Stricter::AlwaysAsk)));
    assert_eq!(client(marks).refusal(&terms(marks)), None);
    let begun = |name| Chain::begun(Origin::client("Terminal"), &Remove(name, PLAIN.confirm()));
    let then = Terms::of(&Remove("Draft 3", PLAIN.confirm()));
    assert_eq!(begun("Draft 3").refusal(&then), None);
    assert_eq!(begun("Draft 4").refusal(&then), Some(Refusal::Stricter(Stricter::Confirm)));
}

#[test]
fn a_view_command_s_chain_reaches_no_change_it_was_not_asked_about() {
    let view = client(PLAIN.view());
    assert_eq!(view.refusal(&terms(PLAIN)), Some(Refusal::Change));
    assert_eq!(view.refusal(&terms(PLAIN.view())), None);
    assert_eq!(view.refusal(&terms(PLAIN.internal())), None, "a part of its own work");
    // One that sends is asked about as a change already.
    let opens = client(PLAIN.view().uses(&[uses::LINK_OPEN]));
    assert_eq!(opens.refusal(&terms(PLAIN)), None);
    // So is one whose card shows at every call.
    for asked in [PLAIN.view().always_ask(), PLAIN.view().uses(&[uses::DEVICE_CAMERA])] {
        assert_eq!(client(asked).refusal(&terms(PLAIN)), None, "{asked:?}");
    }
}

#[test]
fn a_local_command_s_chain_for_a_client_sends_nothing() {
    const SENDS: Attributes = PLAIN.uses(&[uses::NETWORK_OUTBOUND, uses::DEVICE_CAMERA]);
    let refused = Some(Refusal::Local(uses::NETWORK_OUTBOUND));
    let work = |attributes| WorkOf::command("mail.send", &attributes);
    // Whatever it declares, by its own work and by that of what it reaches.
    let local = client(SENDS.local());
    assert_eq!(local.refusal(&terms(SENDS)), None);
    for work in [work(SENDS.local()), work(SENDS)] {
        assert_eq!(local.use_refusal(work, uses::NETWORK_OUTBOUND), refused);
    }
    assert_eq!(local.use_refusal(work(SENDS.local()), uses::DEVICE_CAMERA), None);
    // And what a `local` command does in the chain of one that sends.
    let sends = client(SENDS);
    assert_eq!(sends.use_refusal(work(SENDS), uses::NETWORK_OUTBOUND), None);
    assert_eq!(sends.use_refusal(work(SENDS.local()), uses::NETWORK_OUTBOUND), refused);
    let person = Chain::new(Origin::Person, "mail.send", &SENDS.local());
    assert_eq!(person.use_refusal(work(SENDS.local()), uses::NETWORK_OUTBOUND), None);
}

#[test]
fn a_local_command_s_mark_holds_back_what_it_may_not_send() {
    const SENDS: Attributes = PLAIN.uses(&[uses::MAIL_SEND]);
    let later = Chain::of_app("tick");
    for (first, holds) in [(SENDS, false), (SENDS.local(), true)] {
        let mark = client(first).leaves("mail.send", DateTime::UNIX_EPOCH).remove(0);
        assert_eq!(mark.holds(uses::MAIL_SEND, &later), holds);
    }
}

#[test]
fn a_client_s_chain_uses_only_what_its_first_command_declared() {
    let work = WorkOf::command("mail.send", &PLAIN);
    for used in uses::SENDING.into_iter().chain(uses::ALWAYS_ASKED) {
        assert_eq!(client(PLAIN).use_refusal(work, used), Some(Refusal::Undeclared(used)));
        let app = Chain::new(Origin::App, "mail.send", &PLAIN);
        assert_eq!(app.use_refusal(work, used), None, "it is held to the marks it met");
    }
}

#[test]
fn work_is_charged_to_another_chain_only_when_both_are_held_alike() {
    const SENDS: Attributes = PLAIN.uses(&[uses::MAIL_SEND]);
    let alike = |one, other| client(one).declares_as(&client(other));
    assert!(alike(SENDS, SENDS));
    assert!(!alike(SENDS, PLAIN));
    assert!(!alike(SENDS, SENDS.local()));
    assert!(!alike(PLAIN, PLAIN.view()));
    assert!(!alike(PLAIN, PLAIN.destructive()) && !alike(PLAIN.destructive(), PLAIN));
}

#[test]
fn every_refusal_says_why_in_english() {
    for refusal in [
        Refusal::NotScriptable,
        Refusal::Undeclared(uses::SHARE),
        Refusal::Local(uses::SHARE),
        Refusal::Stricter(Stricter::AlwaysAsk),
        Refusal::Stricter(Stricter::Uses(uses::LOCATION)),
        Refusal::Change,
        Refusal::Marked(uses::SHARE),
        Refusal::Unknown(uses::SHARE),
    ] {
        let reason = refusal.reason().in_english();
        assert!(reason.ends_with('.') && !reason.starts_with("dukui-"), "{reason}");
        assert!(!refusal.to_string().is_empty());
    }
}

#[cfg(feature = "testing")]
#[test]
fn a_test_reads_which_commands_are_stricter_than_a_first_one_a_client_can_send() {
    let person = Chain::new(Origin::Person, "mail.send", &PLAIN);
    person.note_reached("mail.send", &terms(PLAIN));
    person.note_reached("draft.send", &terms(PLAIN.always_ask()));
    person.note_reached("draft.send", &terms(PLAIN.always_ask()));
    assert_eq!(person.seen().stricter, ["draft.send"]);
    let timer = Chain::of_app("tick");
    timer.note_reached("draft.send", &terms(PLAIN.always_ask()));
    assert!(timer.seen().stricter.is_empty(), "no one is asked about a timer's command");
}
