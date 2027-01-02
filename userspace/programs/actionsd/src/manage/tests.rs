// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use serde_json::Value;
use window_protocols::consent::{Answer, Rule};

use super::*;
use crate::carried::Carries;
use crate::catalog::App;
use crate::grants::{Asks, Before, Keeps, Request};
use crate::log::{InApp, Record as Logged};
use crate::samples::{NOW, key, notes, plugin, program};
use crate::who::Named;

const NAME: &str = "Terminal's client";

static NOTHING: Carries = Carries { data: false, notes: Vec::new() };

/// The person answers `answer` to each card the request needs, until it
/// needs none.
fn answers(grants: &mut Grants, who: &Named, asks: Asks<'_>, answer: Answer) {
    grants.ruled(Rule::Allowed, NOW);
    let request = Request { who, own: None, asks, number: 0 };
    while let Before::Card(needs) = grants.before(&request, NOW) {
        grants.asked(who, &needs, NOW);
        if grants.answered(&request, &needs, answer, 0, NOW).is_err() || answer != Answer::Allowed {
            break;
        }
    }
}

/// The person lets `who` use `app`.
fn lets(grants: &mut Grants, who: &Named, app: &App) {
    let asks = Asks::Access { words: "it", folded: "it", matches: &[app] };
    answers(grants, who, asks, Answer::Allowed);
}

/// The person answers the card of a call.
fn answers_call(grants: &mut Grants, who: &Named, app: &App, action: &str, answer: Answer) {
    let action = app.action(action).unwrap();
    let asks = Asks::Call { app, action, carries: &NOTHING, keeps: Keeps::Once };
    answers(grants, who, asks, answer);
}

fn notes_of(who: &Named) -> Grants {
    let (mut grants, notes) = (Grants::default(), notes());
    lets(&mut grants, who, &notes);
    answers_call(&mut grants, who, &notes, "note.set-pinned", Answer::Relaxed);
    answers_call(&mut grants, who, &notes, "note.erase", Answer::Never);
    grants
}

fn clients(replies: &[Reply]) -> Vec<&str> {
    replies.iter().filter_map(client_of).collect()
}

fn client_of(reply: &Reply) -> Option<&str> {
    match reply {
        Reply::Grant(grant) => Some(&grant.client),
        Reply::Refusal(refusal) => Some(&refusal.client),
        _ => None,
    }
}

#[test]
fn an_app_s_line_holds_what_is_relaxed_for_it_and_a_kept_no_has_its_own() {
    let replies = list(&notes_of(&program(1)), &Catalog::default());
    let [Reply::Grant(grant), Reply::Refusal(refusal)] = &replies[..] else {
        panic!("{replies:?}");
    };
    assert_eq!((grant.client.as_str(), grant.name.as_str()), (NAME, "Notes"));
    assert_eq!(grant.app.as_deref(), Some("org.example.notes"));
    assert_eq!(grant.relaxed, ["note.set-pinned"]);
    assert_eq!(refusal.what, "Notes: note.erase");
}

#[test]
fn a_client_that_has_no_app_has_a_line_of_its_own() {
    let mut grants = Grants::default();
    let asks = Asks::Access { words: "x", folded: "x", matches: &[] };
    answers(&mut grants, &program(1), asks, Answer::Allowed);
    let replies = list(&grants, &Catalog::default());
    let [Reply::Grant(grant)] = &replies[..] else { panic!("{replies:?}") };
    assert_eq!((grant.app.as_deref(), grant.name.as_str()), (None, ""));
}

#[test]
fn with_no_app_the_first_grant_and_the_kept_noes_go() {
    let grants = notes_of(&program(1));
    let found = matching(&grants, &NAME.to_uppercase(), None).unwrap();
    let [first, no] = &found[..] else { panic!("{found:?}") };
    assert!(matches!(first.which, Which::Use { .. }));
    assert!(matches!(no.which, Which::No { .. }));
    assert_eq!(lost(&first.which), Some((&program(1).identity, None)));
    assert_eq!(lost(&no.which), None);
    assert_eq!(said(first), "Terminal's client may no longer use your apps.");
}

#[test]
fn with_an_app_by_its_id_or_name_only_what_is_of_that_app_goes() {
    let grants = notes_of(&program(1));
    for app in ["notes", "ORG.EXAMPLE.NOTES"] {
        let found = matching(&grants, NAME, Some(app)).unwrap();
        let [grant, no] = &found[..] else { panic!("{found:?}") };
        assert!(matches!(grant.which, Which::Grant { .. }));
        assert!(matches!(no.which, Which::No { .. }));
        assert_eq!(lost(&grant.which), Some((&program(1).identity, Some(&key("notes")))));
        assert_eq!(said(grant), "Terminal's client may no longer use Notes.");
    }
    let said = matching(&grants, NAME, Some("Mail")).unwrap_err();
    assert!(said.contains("nothing to take back") && said.contains("in Mail"), "{said}");
    assert!(matching(&grants, "Nobody", None).is_err());
}

#[test]
fn two_clients_of_one_name_are_told_apart_and_taken_back_by_that() {
    let mut grants = notes_of(&program(1));
    lets(&mut grants, &program(2), &notes());
    let replies = list(&grants, &Catalog::default());
    let [one, two] = ["Terminal's client (process 1)", "Terminal's client (process 2)"];
    // The no is against whatever the terminal starts, so it is neither's.
    assert_eq!(clients(&replies), [one, two, "Terminal's client (refused)"]);
    let why = matching(&grants, NAME, None).unwrap_err();
    assert!(why.contains(one) && why.contains(two), "{why}");
    let found = matching(&grants, two, None).unwrap();
    let [only] = &found[..] else { panic!("{found:?}") };
    assert_eq!(lost(&only.which), Some((&program(2).identity, None)));
    let found = matching(&grants, "Terminal's client (refused)", None).unwrap();
    assert!(matches!(found[..], [Listed { which: Which::No { .. }, .. }]), "{found:?}");
}

#[test]
fn a_program_takes_back_what_every_client_of_the_name_may_do_and_no_refusal() {
    let mut grants = notes_of(&program(1));
    let namesake = Named { name: NAME.into(), ..plugin("search", 3) };
    lets(&mut grants, &namesake, &notes());
    let both = [program(1).identity, namesake.identity];
    let all = grants_of(&grants, &NAME.to_uppercase(), None);
    let uses = both.clone().map(|client| Which::Use { client });
    assert_eq!(all.into_iter().map(|one| one.which).collect::<Vec<_>>(), uses);
    let of_app = grants_of(&grants, NAME, Some("Notes"));
    let of_notes = both.map(|client| Which::Grant { client, app: key("notes") });
    assert_eq!(of_app.into_iter().map(|one| one.which).collect::<Vec<_>>(), of_notes);
    assert!(grants_of(&grants, NAME, Some("Mail")).is_empty());
    assert!(grants_of(&grants, "Terminal's client (refused)", None).is_empty());
}

#[test]
fn the_log_says_when_an_app_told_what_a_command_changed() {
    let result = |end, said| {
        let action = "note.set-pinned".into();
        let (arguments, targets) = (Vec::new(), Vec::new());
        let what = What::Call { action, arguments, targets, answer: None, end, said };
        let Reply::Record(shown) = record(&logged(what)) else { panic!() };
        shown.result
    };
    let canceled = End::Canceled { by: Canceler::Program, why: None };
    let gone =
        "canceled by a program, which took the app back; the app did not say what it changed";
    assert_eq!(result(canceled, Said::Nothing), gone);
    let done = End::Done { undo: None };
    assert_eq!(result(done.clone(), Said::AtEnd), "done");
    assert_eq!(result(done, Said::Later), "done, as the app said later");
}

fn logged(what: What) -> Logged {
    Logged {
        at: NOW.wall,
        by: By::Client { name: "a\u{1b}b".into(), owner: program(1).owner, key: String::new() },
        app: Some(InApp { key: key("notes"), name: "Notes".into() }),
        what,
    }
}

#[test]
fn a_record_s_columns_show_what_no_client_or_app_can_hide() {
    let end = End::Not { why: "no\n\u{202e}".into() };
    let what = What::Call {
        action: "note.erase".into(),
        arguments: Vec::new(),
        targets: Vec::new(),
        answer: None,
        end,
        said: Said::AtEnd,
    };
    let logged = logged(what);
    let Reply::Record(shown) = record(&logged) else { panic!() };
    assert_eq!(shown.client, "a\\u{1b}b");
    assert_eq!((shown.app.as_str(), shown.action.as_str()), ("org.example.notes", "note.erase"));
    assert_eq!(shown.result, "not done: no \\u{202e}");
    assert_eq!(shown.record, serde_json::to_value(&logged).unwrap());
}

#[test]
fn a_record_too_long_for_a_line_keeps_its_columns() {
    let long = "x".repeat(REPLY_MAX);
    let Reply::Record(mut shown) = record(&logged(What::Lost { what: "it".into() })) else {
        panic!()
    };
    shown.record = Value::String(long);
    let line = line(&Reply::Record(shown));
    assert!(line.len() < REPLY_MAX && !line.contains('\n'));
    let Reply::Record(read) = serde_json::from_str(&line).unwrap() else { panic!("{line}") };
    assert_eq!(read.result, "lost it");
    assert_eq!(read.record["cut"], "too long to print");
}
