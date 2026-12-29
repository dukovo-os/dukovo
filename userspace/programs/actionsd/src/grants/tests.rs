// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Clients that ask, and a person who answers their cards. Each test holds
//! one rule of who may do what, and of what ends it.

use serde_json::json;

use manifest::bundle::actions::ALWAYS_ASKED;

use super::*;
use crate::samples::{
    NOW, Scratch, action, app, assistant, declared, key, mail, notes, plugin, program, remote,
    typing,
};

const MINUTE: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

static NOTHING: Carries = Carries { data: false, notes: Vec::new() };
static DATA: Carries = Carries { data: true, notes: Vec::new() };

/// Every answer that is no yes, with what a call hears.
const NOES: [(Answer, Told); 8] = [
    (Answer::Refused, Told::Declined),
    (Answer::Closed, Told::Declined),
    (Answer::Unanswered, Told::NotAnswered),
    (Answer::Waited, Told::NotAnswered),
    (Answer::Away, Told::Away),
    (Answer::NotAllowed, Told::TheSystemDoesNot),
    (Answer::Never, Told::NotAllowed),
    (Answer::AskManager, Told::NotAllowed),
];

/// What an update changes of an action, and how.
type Change<'a> = (&'a str, &'a dyn Fn(&mut Action));

/// What ends an answer, whose it is, and how it comes.
type End<'a> = (&'a str, Named, &'a dyn Fn(&mut Desk));

/// Something the person decides.
type Decide<'a> = &'a dyn Fn(&mut Desk);

/// The person at their desk, on an account whose rule allows clients.
struct Desk {
    grants: Grants,
    now: Now,
    /// The app that is a client, as it is installed.
    own: App,
    /// The number of the last call.
    last: u64,
}

impl Desk {
    fn new() -> Desk {
        Desk::with(Grants::default())
    }

    fn with(grants: Grants) -> Desk {
        let mut desk = Desk { grants, now: NOW, own: assistant(), last: 0 };
        desk.wait(Duration::ZERO);
        desk
    }

    /// `later` goes by, and the rule is told anew.
    fn wait(&mut self, later: Duration) {
        self.now = self.now.after(later);
        self.grants.ruled(Rule::Allowed, self.now);
    }

    fn before(&mut self, who: &Named, asks: Asks<'_>) -> Before {
        self.last += 1;
        self.again(who, asks)
    }

    /// The last call is asked about again.
    fn again(&mut self, who: &Named, asks: Asks<'_>) -> Before {
        let own = matches!(who.identity, Identity::App(_)).then_some(&self.own);
        self.grants.before(&Request { who, own, asks, number: self.last }, self.now)
    }

    /// What the card asks that the request needs.
    fn needs(&mut self, who: &Named, asks: Asks<'_>) -> Needs {
        match self.before(who, asks) {
            Before::Card(needs) => needs,
            other => panic!("no card but {other:?}"),
        }
    }

    /// The card for a call, which the client has the app for.
    fn asked(&mut self, who: &Named, asks: Asks<'_>) -> Asked {
        match self.needs(who, asks) {
            Needs::Call(asked) => asked,
            other => panic!("another card: {other:?}"),
        }
    }

    /// The person answers the card that the request needs.
    fn answer(&mut self, who: &Named, asks: Asks<'_>, answer: Answer) -> Result<Then, Told> {
        self.choose(who, asks, answer, 0)
    }

    fn choose(
        &mut self,
        who: &Named,
        asks: Asks<'_>,
        answer: Answer,
        choice: u32,
    ) -> Result<Then, Told> {
        let needs = self.needs(who, asks);
        self.grants.asked(who, &needs, self.now);
        self.answered(who, asks, &needs, answer, choice)
    }

    fn answered(
        &mut self,
        who: &Named,
        asks: Asks<'_>,
        needs: &Needs,
        answer: Answer,
        choice: u32,
    ) -> Result<Then, Told> {
        let own = matches!(who.identity, Identity::App(_)).then_some(&self.own);
        let request = Request { who, own, asks, number: self.last };
        self.grants.answered(&request, needs, answer, choice, self.now)
    }

    /// The person lets `who` use `apps`, on first cards that do not count.
    fn lets(&mut self, who: &Named, apps: &[&App]) {
        for app in apps {
            let matches = [*app];
            let asks = access("it", &matches);
            while let Before::Card(needs) = self.before(who, asks) {
                self.answered(who, asks, &needs, Answer::Allowed, 0).unwrap();
            }
        }
    }

    /// The person chooses not to be asked again.
    fn relaxes(&mut self, who: &Named, asks: Asks<'_>) {
        assert_eq!(self.answer(who, asks, Answer::Relaxed), Ok(Then::Run));
    }

    fn reads(&mut self, who: &Named, app: &App) {
        self.grants.read(&who.identity, app, self.now);
    }

    fn goes(&mut self, who: &Named, asks: Asks<'_>) -> bool {
        self.before(who, asks) == Before::Go
    }
}

fn access<'a>(words: &'a str, matches: &'a [&'a App]) -> Asks<'a> {
    Asks::Access { words, folded: words, matches }
}

/// A call that carries nothing.
fn call<'a>(app: &'a App, action: &str) -> Asks<'a> {
    let action = app.action(action).unwrap();
    Asks::Call { app, action, carries: &NOTHING, keeps: Keeps::Once }
}

/// A call that carries data.
fn carrying<'a>(app: &'a App, action: &str) -> Asks<'a> {
    let action = app.action(action).unwrap();
    Asks::Call { app, action, carries: &DATA, keeps: Keeps::Once }
}

/// A subscription to a resource.
fn watching<'a>(app: &'a App, action: &str, resource: &'a str) -> Asks<'a> {
    let action = app.action(action).unwrap();
    Asks::Call { app, action, carries: &NOTHING, keeps: Keeps::AsItChanges { resource } }
}

/// An app that offers this one action, whose fields `more` says more of.
fn offers(id: &str, risk: &str, more: &serde_json::Value) -> App {
    let mut one = action(id, "command", risk, &json!({}));
    for (name, value) in more.as_object().unwrap() {
        one[name] = value.clone();
    }
    app("other", "Other", false, &[one])
}

fn names(needs: &Needs) -> Vec<&str> {
    let Needs::Grant { apps } = needs else { panic!("another card: {needs:?}") };
    apps.iter().map(|offered| offered.app.id.as_str()).collect()
}

fn read_from(app: &str, ago: u64) -> Note {
    Note::ReadFrom { app: app.into(), ago }
}

// What needs a card.

#[test]
fn nothing_is_on_until_the_person_turns_it_on() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    for asks in [call(&notes, "note.list"), access("notes", &[&notes])] {
        assert_eq!(desk.needs(&who, asks), Needs::Use { rule: consent::Rule::Allowed });
    }
    assert_eq!(desk.answer(&who, call(&notes, "note.list"), Answer::Allowed), Ok(Then::Again));
    assert!(desk.grants.granted(&who).is_empty(), "it has no app by that");
    let next = desk.before(&who, call(&notes, "note.list"));
    assert_eq!(next, Before::Refuse(Told::NoSuchAction));
}

#[test]
fn an_app_it_was_not_let_use_and_an_action_no_client_may_call_are_told_the_same() {
    let mut own_use = notes();
    own_use.actions.list[0].scriptable = false;
    let (mut desk, who, mail) = (Desk::new(), program(1), mail());
    desk.lets(&who, &[&own_use]);
    for asks in [call(&own_use, "note.list"), call(&mail, "message.list")] {
        assert_eq!(desk.before(&who, asks), Before::Refuse(Told::NoSuchAction));
    }
}

#[test]
fn a_granted_app_s_reads_and_views_go_and_the_rest_is_asked_about() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    assert!(desk.goes(&who, call(&notes, "note.list")));
    assert!(desk.goes(&who, call(&notes, "note.show")));
    for (action, reads, relaxes) in
        [("note.text", true, true), ("note.set-pinned", false, true), ("note.erase", false, false)]
    {
        let asked = desk.asked(&who, call(&notes, action));
        assert_eq!((asked.reads, asked.relaxes), (reads, relaxes), "{action}");
        assert_eq!(desk.answer(&who, call(&notes, action), Answer::Allowed), Ok(Then::Run));
        desk.asked(&who, call(&notes, action));
    }
}

#[test]
fn what_is_always_asked_is_never_relaxed() {
    let mut apps = vec![
        offers("it.do", "change", &json!({"always_ask": true})),
        offers("it.do", "view", &json!({"always_ask": true})),
        offers("it.do", "confirm", &json!({})),
        offers("it.do", "destructive", &json!({})),
    ];
    apps.extend(ALWAYS_ASKED.map(|used| offers("it.do", "change", &json!({"uses": [used]}))));
    for app in apps {
        let (mut desk, who) = (Desk::new(), program(1));
        desk.lets(&who, &[&app]);
        assert!(!desk.asked(&who, call(&app, "it.do")).relaxes);
        // An answer that the card did not offer relaxes nothing.
        desk.relaxes(&who, call(&app, "it.do"));
        desk.asked(&who, call(&app, "it.do"));
        let listed = desk.grants.list();
        assert!(!listed.iter().any(|one| matches!(one.which, Which::Relaxed { .. })));
    }
}

#[test]
fn a_document_s_query_is_the_person_s_content_whatever_the_app_says() {
    let mut open = action("page.count", "query", "read", &json!({}));
    open["owner"] = "document".into();
    let pages = app("pages", "Pages", false, &[open]);
    let (mut desk, who) = (Desk::new(), program(1));
    desk.lets(&who, &[&pages]);
    let asked = desk.asked(&who, call(&pages, "page.count"));
    assert!(asked.reads && asked.relaxes);
}

#[test]
fn a_relaxed_answer_is_for_one_action_and_one_client() {
    let (mut desk, notes) = (Desk::new(), notes());
    let (who, other) = (program(1), program(2));
    desk.lets(&who, &[&notes]);
    desk.lets(&other, &[&notes]);
    desk.relaxes(&who, call(&notes, "note.text"));
    assert!(desk.goes(&who, call(&notes, "note.text")));
    desk.asked(&who, call(&notes, "note.set-pinned"));
    desk.asked(&other, call(&notes, "note.text"));
}

#[test]
fn a_yes_to_go_on_reading_is_for_one_resource_and_for_that_alone() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    desk.relaxes(&who, watching(&notes, "note.text", "dukui://notes/1"));
    assert!(desk.goes(&who, watching(&notes, "note.text", "dukui://notes/1")));
    desk.asked(&who, watching(&notes, "note.text", "dukui://notes/2"));
    desk.asked(&who, call(&notes, "note.text"));

    let other = program(2);
    desk.lets(&other, &[&notes]);
    desk.relaxes(&other, call(&notes, "note.text"));
    assert!(desk.goes(&other, call(&notes, "note.text")));
    desk.asked(&other, watching(&notes, "note.text", "dukui://notes/1"));
}

#[test]
fn an_update_that_changes_what_an_action_is_ends_its_relaxed_answer() {
    let schema = notes().actions.list[0].input_schema.clone();
    let changes: [Change<'_>; 5] = [
        ("risk", &|action| action.risk = Risk::Change),
        ("uses", &|action| action.uses = mail().action("draft.send").unwrap().uses.clone()),
        ("always_ask", &|action| action.always_ask = true),
        ("description", &|action| action.description.as_mut().unwrap().0.push_str(" At once.")),
        ("schema", &|action| action.input_schema = schema.clone()),
    ];
    for (what, change) in changes {
        let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
        // It sends already, so the update adds no way to.
        let sends = mail().action("draft.send").unwrap().uses.clone();
        notes.actions.list[0].uses = sends;
        desk.lets(&who, &[&notes]);
        desk.relaxes(&who, call(&notes, "note.text"));
        notes.version = "2.0".into();
        assert!(desk.goes(&who, call(&notes, "note.text")), "{what}");
        let at = notes.actions.list.iter().position(|one| one.id.0 == "note.text").unwrap();
        change(&mut notes.actions.list[at]);
        desk.asked(&who, call(&notes, "note.text"));
    }
}

#[test]
fn an_action_that_an_update_changed_while_its_card_showed_does_not_run_on_the_answer() {
    let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    let needs = desk.needs(&who, call(&notes, "note.set-pinned"));
    let at = notes.actions.list.iter().position(|one| one.id.0 == "note.set-pinned").unwrap();
    notes.actions.list[at].risk = Risk::Destructive;
    let asks = call(&notes, "note.set-pinned");
    assert_eq!(desk.answered(&who, asks, &needs, Answer::Relaxed, 0), Ok(Then::Again));
    assert!(!desk.asked(&who, asks).relaxes);
}

// What the client hears.

#[test]
fn each_answer_to_a_call_s_card_has_its_words() {
    for (answer, told) in NOES {
        let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
        desk.lets(&who, &[&notes]);
        let heard = desk.answer(&who, call(&notes, "note.text"), answer);
        assert_eq!(heard, Err(told), "{answer:?}");
    }
}

#[test]
fn whoever_asks_for_an_app_hears_the_same_whatever_became_of_the_card() {
    let (notes, who) = (notes(), program(1));
    for (answer, _) in NOES {
        for matches in [&[][..], &[&notes][..]] {
            let mut desk = Desk::new();
            let first = desk.answer(&who, access("notes", matches), answer);
            assert_eq!(first, Err(Told::Declined), "{answer:?}");

            let mut desk = Desk::new();
            desk.answer(&who, access("notes", matches), Answer::Allowed).unwrap();
            let second = desk.answer(&who, access("notes", matches), answer);
            assert_eq!(second, Err(Told::Declined), "{answer:?}");
        }
    }
}

#[test]
fn a_yes_that_the_card_did_not_offer_is_none() {
    let (notes, who) = (notes(), program(1));
    for yes in [Answer::Allowed, Answer::Relaxed, Answer::Always] {
        let mut desk = Desk::new();
        desk.grants.ruled(Rule::Never, desk.now);
        assert_eq!(desk.answer(&who, call(&notes, "note.list"), yes), Err(Told::Declined));
        desk.wait(HOUR);
        desk.answer(&who, access("chat", &[]), Answer::Allowed).unwrap();
        assert_eq!(desk.answer(&who, access("chat", &[]), yes), Err(Told::Declined));
        let one = [&notes];
        let past = desk.choose(&who, access("notes", &one), yes, 1);
        assert_eq!(past, Err(Told::Declined), "the card had one app");
        assert!(desk.grants.granted(&who).is_empty());
    }
}

// Asking for an app.

#[test]
fn the_person_picks_one_of_the_apps_that_match() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes]);
    let text = app("text", "Text", false, &[]);
    let matches = [&mail, &text];
    assert_eq!(names(&desk.needs(&who, access("write", &matches))), [&*mail.key.id, &*text.key.id]);
    let chosen = desk.choose(&who, access("write", &matches), Answer::Allowed, 1);
    assert_eq!(chosen, Ok(Then::Has(text.key.clone())));
    assert_eq!(desk.grants.granted(&who), [notes.key, text.key], "in the order it got them");
}

#[test]
fn an_app_it_has_is_told_with_no_card() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes]);
    let both = desk.before(&who, access("write", &[&mail, &notes]));
    assert_eq!(both, Before::Has(notes.key.clone()));
}

#[test]
fn words_no_app_has_are_refused_before_there_is_a_card() {
    let (mut desk, who) = (Desk::new(), program(1));
    desk.answer(&who, access("x", &[]), Answer::Allowed).unwrap();
    for words in ["", "  ", &"x".repeat(WORDS_MOST + 1)] {
        let before = desk.before(&who, access(words, &[]));
        assert!(matches!(before, Before::Refuse(Told::Arguments(_))), "{before:?}");
    }
    let most = "é".repeat(WORDS_MOST);
    assert_eq!(desk.needs(&who, access(&most, &[])), Needs::NoMatch { kept: vec![] });
}

#[test]
fn a_card_lists_no_more_apps_than_it_can_show() {
    let (mut desk, who) = (Desk::new(), program(1));
    desk.answer(&who, access("x", &[]), Answer::Allowed).unwrap();
    let many: Vec<App> = (0..40).map(|at| app(&format!("a{at}"), "A", false, &[])).collect();
    let many: Vec<&App> = many.iter().collect();
    assert_eq!(names(&desk.needs(&who, access("a", &many))).len(), consent::APPS_MOST);
}

#[test]
fn a_card_that_nothing_matched_counts_as_one_that_the_person_refused() {
    let (notes, who) = (notes(), program(1));
    let heard = |matches: &[&App], answer: Answer| {
        let mut desk = Desk::new();
        desk.lets(&who, &[&mail()]);
        let mut heard = Vec::new();
        for _ in 0..3 {
            heard.push(desk.answer(&who, access("notes", matches), answer).unwrap_err());
        }
        heard.extend([Duration::ZERO, MINUTE, HOUR].map(|later| {
            desk.wait(later);
            match desk.before(&who, access("notes", matches)) {
                Before::Refuse(told) => told,
                _ => Told::Changed,
            }
        }));
        heard
    };
    for answer in [Answer::Refused, Answer::Closed, Answer::Unanswered, Answer::Waited] {
        assert_eq!(heard(&[], answer), heard(&[&notes], answer), "{answer:?}");
    }
    let refused = heard(&[], Answer::Closed);
    assert_eq!(refused[3..], [Told::Paused(MINUTE), Told::TooManyFirstCards, Told::Changed]);
}

// The account's rule.

#[test]
fn the_rule_is_asked_for_before_anything_shows_and_again_after_a_minute() {
    let (mut desk, notes, who) = (Desk::with(Grants::default()), notes(), program(1));
    desk.grants.rule = None;
    assert_eq!(desk.before(&who, call(&notes, "note.list")), Before::Rule);
    desk.wait(Duration::ZERO);
    desk.lets(&who, &[&notes]);
    desk.now = desk.now.after(Duration::from_secs(59));
    assert!(desk.goes(&who, call(&notes, "note.list")));
    desk.now = desk.now.after(Duration::from_secs(1));
    assert_eq!(desk.before(&who, call(&notes, "note.list")), Before::Rule);
}

#[test]
fn nothing_goes_while_nobody_can_tell_the_rule() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    desk.grants.ruled(Rule::Unknown, desk.now);
    assert_eq!(desk.before(&who, call(&notes, "note.list")), Before::Refuse(Told::NotNow));
    desk.now = desk.now.after(Duration::from_secs(5));
    assert_eq!(desk.before(&who, call(&notes, "note.list")), Before::Rule);
}

#[test]
fn a_manager_who_is_asked_decides_whether_the_person_is_asked() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.grants.ruled(Rule::Ask, desk.now);
    assert_eq!(
        desk.needs(&who, call(&notes, "note.list")),
        Needs::Use { rule: consent::Rule::Ask }
    );
    let asked = desk.answer(&who, call(&notes, "note.list"), Answer::AskManager);
    assert_eq!(asked, Err(Told::NotAllowed));
    for next in [&who, &program(2)] {
        let before = desk.before(next, call(&notes, "note.list"));
        assert_eq!(before, Before::Refuse(Told::NotAllowed), "until a manager answers");
    }

    desk.grants.manager_allowed(&Against::of(&who));
    let usual = Needs::Use { rule: consent::Rule::Allowed };
    assert_eq!(desk.needs(&who, call(&notes, "note.list")), usual, "the person decides");
    assert_eq!(desk.answer(&who, call(&notes, "note.list"), Answer::Allowed), Ok(Then::Again));
    let next = desk.before(&who, call(&notes, "note.list"));
    assert_eq!(next, Before::Refuse(Told::NoSuchAction), "it may ask for apps");
    let remote = remote(3);
    desk.grants.allow_remotes(true);
    let other = desk.needs(&remote, call(&notes, "note.list"));
    assert_eq!(other, Needs::Use { rule: consent::Rule::Ask }, "a yes to one client");
}

#[test]
fn a_manager_s_yes_takes_no_answer_of_the_person_s_away() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.answer(&who, call(&notes, "note.list"), Answer::Never).unwrap_err();
    desk.grants.manager_allowed(&Against::of(&who));
    let before = desk.before(&who, call(&notes, "note.list"));
    assert_eq!(before, Before::Refuse(Told::NotAllowed));
}

#[test]
fn a_rule_of_never_shows_one_card_and_its_close_is_kept() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    desk.grants.ruled(Rule::Never, desk.now);
    let needs = desk.needs(&who, call(&notes, "note.list"));
    assert_eq!(needs, Needs::Use { rule: consent::Rule::Never }, "also after a yes");
    let left = desk.answer(&who, call(&notes, "note.list"), Answer::Unanswered);
    assert_eq!(left, Err(Told::NotAnswered));
    let closed = desk.answer(&who, call(&notes, "note.list"), Answer::Closed);
    assert_eq!(closed, Err(Told::NotAllowed));
    let next = desk.before(&who, call(&notes, "note.list"));
    assert_eq!(next, Before::Refuse(Told::NotAllowed));
    assert!(desk.grants.granted(&who).is_empty());
}

// Kept noes.

#[test]
fn a_kept_no_to_a_call_is_against_that_action_alone() {
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    desk.lets(&who, &[&notes]);
    desk.relaxes(&who, watching(&notes, "note.text", "dukui://notes/1"));
    let never = desk.answer(&who, call(&notes, "note.text"), Answer::Never);
    assert_eq!(never, Err(Told::NotAllowed));
    for asks in [call(&notes, "note.text"), watching(&notes, "note.text", "dukui://notes/1")] {
        assert_eq!(desk.before(&who, asks), Before::Refuse(Told::NotAllowed));
    }
    assert!(desk.goes(&who, call(&notes, "note.list")));
    desk.asked(&who, call(&notes, "note.set-pinned"));

    // Taken back, it leaves the person asked, and not what they relaxed.
    let noes: Vec<Which> = desk.grants.list().into_iter().map(|one| one.which).collect();
    let no = noes.iter().find(|which| matches!(which, Which::No { .. })).unwrap();
    assert!(desk.grants.take_back(no));
    desk.asked(&who, watching(&notes, "note.text", "dukui://notes/1"));
}

#[test]
fn a_kept_no_to_a_process_holds_for_the_next_one_its_owner_starts() {
    let (mut desk, notes) = (Desk::new(), notes());
    desk.grants.allow_remotes(true);
    for who in [program(1), program(2), remote(3), typing(300)] {
        desk.lets(&who, &[&notes]);
    }
    desk.answer(&program(1), call(&notes, "note.text"), Answer::Never).unwrap_err();
    desk.grants.ended(1);
    let next = desk.before(&program(2), call(&notes, "note.text"));
    assert_eq!(next, Before::Refuse(Told::NotAllowed));
    desk.asked(&remote(3), call(&notes, "note.text"));
    desk.asked(&typing(300), call(&notes, "note.text"));
}

#[test]
fn a_kept_no_to_a_plug_in_holds_for_the_one_of_its_name() {
    let (mut desk, notes) = (Desk::new(), notes());
    let clients = [plugin("search", 1), plugin("search", 2), plugin("write", 3), declared()];
    for who in &clients {
        desk.lets(who, &[&notes]);
    }
    desk.answer(&clients[0], call(&notes, "note.text"), Answer::Never).unwrap_err();
    let next = desk.before(&clients[1], call(&notes, "note.text"));
    assert_eq!(next, Before::Refuse(Told::NotAllowed));
    desk.asked(&clients[2], call(&notes, "note.text"));
    desk.asked(&clients[3], call(&notes, "note.text"));
}

#[test]
fn a_kept_no_to_what_the_person_types_ends_with_the_shell() {
    let (mut desk, notes) = (Desk::new(), notes());
    let first = |desk: &mut Desk, shell| desk.before(&typing(shell), call(&notes, "note.list"));
    desk.answer(&typing(300), call(&notes, "note.list"), Answer::Never).unwrap_err();
    assert_eq!(first(&mut desk, 300), Before::Refuse(Told::NotAllowed));
    assert!(matches!(first(&mut desk, 301), Before::Card(_)), "another window");
    assert!(desk.grants.noes.lasting().is_empty());
    desk.grants.ended(300);
    assert!(matches!(first(&mut desk, 300), Before::Card(_)));
}

#[test]
fn a_kept_no_to_the_first_card_is_against_every_app() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.answer(&who, call(&notes, "note.list"), Answer::Never).unwrap_err();
    let called = desk.before(&who, call(&mail, "message.list"));
    assert_eq!(called, Before::Refuse(Told::NotAllowed));
    let asked = desk.before(&who, access("mail", &[&mail]));
    assert_eq!(asked, Before::Refuse(Told::Declined));
}

#[test]
fn a_kept_no_to_words_is_told_at_once_whatever_matches_them() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.answer(&who, access("x", &[]), Answer::Allowed).unwrap();
    for words in ["chat", "note"] {
        let matches = if words == "note" { vec![&notes] } else { vec![] };
        desk.answer(&who, access(words, &matches), Answer::Never).unwrap_err();
        for matches in [&[][..], &[&notes][..], &[&mail][..]] {
            let next = desk.before(&who, access(words, matches));
            assert_eq!(next, Before::Refuse(Told::Declined));
        }
    }
}

#[test]
fn an_app_the_person_does_not_want_to_be_asked_about_is_offered_no_more() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.answer(&who, access("x", &[]), Answer::Allowed).unwrap();
    desk.answer(&who, access("note", &[&notes]), Answer::Never).unwrap_err();
    let alone = desk.needs(&who, access("write", &[&notes]));
    assert_eq!(alone, Needs::NoMatch { kept: vec!["Notes".into()] });
    let both = desk.needs(&who, access("write", &[&notes, &mail]));
    assert_eq!(names(&both), [&*mail.key.id]);
}

#[test]
fn an_older_grant_of_an_app_that_is_refused_for_good_asks_no_more() {
    let (mut desk, mut notes) = (Desk::new(), notes());
    let clients = [program(1), program(2)];
    for who in &clients {
        desk.lets(who, &[&notes]);
    }
    notes.actions.sends_out = true;
    desk.answer(&clients[0], call(&notes, "note.list"), Answer::Never).unwrap_err();
    let next = desk.before(&clients[1], call(&notes, "note.list"));
    assert_eq!(next, Before::Refuse(Told::NotAllowed));
    assert!(desk.grants.granted(&clients[1]).is_empty());
}

// Pauses, and how often first cards come.

#[test]
fn three_refusals_in_a_row_pause_and_each_pause_is_longer() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    let asks = call(&notes, "note.text");
    let pauses = [MINUTE, 10 * MINUTE, HOUR].map(|pause| Some((pause, Told::Paused(pause))));
    for pause in pauses.into_iter().chain([None]) {
        for answer in [Answer::Refused, Answer::Unanswered, Answer::Closed] {
            desk.answer(&who, asks, answer).unwrap_err();
        }
        let Some((pause, told)) = pause else { continue };
        assert_eq!(desk.before(&who, asks), Before::Refuse(told));
        assert!(desk.goes(&who, call(&notes, "note.list")), "what needs no card goes");
        desk.wait(pause.saturating_sub(Duration::from_secs(1)));
        let left = Told::Paused(Duration::from_secs(1));
        assert_eq!(desk.before(&who, asks), Before::Refuse(left));
        desk.wait(Duration::from_secs(1));
    }
    desk.wait(30 * DAY);
    assert_eq!(desk.before(&who, asks), Before::Refuse(Told::PausedForGood));
}

#[test]
fn a_new_process_for_each_request_gains_nothing() {
    let (mut desk, notes) = (Desk::new(), notes());
    desk.grants.allow_remotes(true);
    for process in 1..=4 {
        desk.lets(&program(process), &[&notes]);
    }
    desk.lets(&typing(300), &[&notes]);
    desk.lets(&remote(5), &[&notes]);
    let asks = call(&notes, "note.text");
    for process in 1..=3 {
        desk.answer(&program(process), asks, Answer::Refused).unwrap_err();
        desk.grants.ended(process);
    }
    assert_eq!(desk.before(&program(4), asks), Before::Refuse(Told::Paused(MINUTE)));
    desk.asked(&typing(300), asks);
    desk.asked(&remote(5), asks);
}

#[test]
fn a_client_waits_for_the_longer_of_its_pause_and_its_owner_s() {
    let (mut desk, notes) = (Desk::new(), notes());
    let clients = [program(1), program(2)];
    for who in &clients {
        desk.lets(who, &[&notes]);
    }
    let asks = call(&notes, "note.text");
    for (who, pause) in clients.iter().zip([MINUTE, 10 * MINUTE]) {
        for _ in 0..3 {
            desk.answer(who, asks, Answer::Refused).unwrap_err();
        }
        assert_eq!(desk.before(who, asks), Before::Refuse(Told::Paused(pause)));
        desk.wait(MINUTE);
    }
}

#[test]
fn a_plug_in_s_refusals_do_not_pause_the_app_that_runs_it() {
    let (mut desk, notes) = (Desk::new(), notes());
    let clients = [plugin("search", 1), plugin("write", 2), declared()];
    for who in &clients {
        desk.lets(who, &[&notes]);
    }
    let asks = call(&notes, "note.text");
    for _ in 0..3 {
        desk.answer(&clients[0], asks, Answer::Refused).unwrap_err();
    }
    for plugin in &clients[..2] {
        assert_eq!(desk.before(plugin, asks), Before::Refuse(Told::Paused(MINUTE)));
    }
    desk.asked(&clients[2], asks);
    for _ in 0..3 {
        desk.answer(&clients[2], asks, Answer::Refused).unwrap_err();
    }
    assert!(desk.grants.paused(&clients[2], desk.now).is_some(), "its own do");
}

#[test]
fn what_the_person_says_to_their_own_line_and_to_an_app_counts_for_these_alone() {
    let (mut desk, notes) = (Desk::new(), notes());
    let asks = call(&notes, "note.text");
    for (own, script) in [(typing(300), program(1)), (declared(), plugin("search", 2))] {
        for who in [&own, &script] {
            desk.lets(who, &[&notes]);
        }
        for _ in 0..3 {
            desk.answer(&own, asks, Answer::Refused).unwrap_err();
        }
        for _ in 0..3 {
            desk.answer(&script, asks, Answer::Refused).unwrap_err();
        }
        desk.wait(MINUTE - Duration::from_secs(1));
        desk.grants.counted(&own, Answer::Allowed, desk.now);
        desk.asked(&own, asks);
        let paused = Told::Paused(Duration::from_secs(1));
        assert_eq!(desk.before(&script, asks), Before::Refuse(paused), "{}", own.name);
        desk.grants.ended(2);
        let other = if own == typing(300) { program(3) } else { plugin("write", 4) };
        assert!(desk.grants.paused(&other, desk.now).is_some(), "its owner is paused still");
    }
}

#[test]
fn a_yes_ends_the_count_for_the_client_and_its_owner() {
    let (mut desk, notes) = (Desk::new(), notes());
    let clients = [program(1), program(2)];
    for who in &clients {
        desk.lets(who, &[&notes]);
    }
    let asks = call(&notes, "note.text");
    for _ in 0..3 {
        desk.answer(&clients[0], asks, Answer::Refused).unwrap_err();
        desk.answer(&clients[1], asks, Answer::Refused).unwrap_err();
        desk.answer(&clients[0], asks, Answer::Allowed).unwrap();
        desk.answer(&clients[1], asks, Answer::Allowed).unwrap();
    }
}

#[test]
fn a_card_the_person_never_saw_is_no_refusal() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    let asks = call(&notes, "note.text");
    desk.answer(&who, asks, Answer::Refused).unwrap_err();
    desk.answer(&who, asks, Answer::Refused).unwrap_err();
    for _ in 0..5 {
        desk.answer(&who, asks, Answer::Waited).unwrap_err();
        desk.answer(&who, asks, Answer::Away).unwrap_err();
    }
    desk.answer(&who, asks, Answer::Refused).unwrap_err();
    assert_eq!(desk.before(&who, asks), Before::Refuse(Told::Paused(MINUTE)));
}

#[test]
fn a_client_that_tries_what_the_system_refuses_is_paused_as_by_the_person() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    let asks = call(&notes, "note.text");
    for _ in 0..3 {
        assert_eq!(desk.answer(&who, asks, Answer::NotAllowed), Err(Told::TheSystemDoesNot));
    }
    assert_eq!(desk.before(&who, asks), Before::Refuse(Told::Paused(MINUTE)));
}

#[test]
fn an_answer_to_a_card_of_another_kind_counts_too() {
    let (mut desk, who) = (Desk::new(), program(1));
    for _ in 0..2 {
        assert_eq!(desk.grants.counted(&who, Answer::Refused, desk.now), Some(Told::Declined));
    }
    assert_eq!(desk.grants.counted(&who, Answer::Allowed, desk.now), None);
    for _ in 0..3 {
        assert_eq!(desk.grants.paused(&who, desk.now), None);
        desk.grants.counted(&who, Answer::Refused, desk.now);
    }
    assert_eq!(desk.grants.paused(&who, desk.now), Some(Told::Paused(MINUTE)));
}

#[test]
fn an_owner_s_clients_get_three_first_cards_an_hour() {
    let (mut desk, notes, mail) = (Desk::new(), notes(), mail());
    desk.grants.allow_remotes(true);
    desk.lets(&program(9), &[&notes]);
    let first = call(&notes, "note.list");
    for _ in 0..5 {
        desk.needs(&program(1), first);
    }
    desk.answer(&program(1), first, Answer::Allowed).unwrap();
    desk.answer(&program(1), access("notes", &[&notes]), Answer::Allowed).unwrap();
    desk.wait(30 * MINUTE);
    desk.answer(&program(1), access("chat", &[]), Answer::Closed).unwrap_err();
    for (who, asks) in [
        (program(1), access("mail", &[&mail])),
        (program(1), access("chat", &[])),
        (program(2), first),
    ] {
        assert_eq!(desk.before(&who, asks), Before::Refuse(Told::TooManyFirstCards));
    }
    desk.asked(&program(1), call(&notes, "note.text"));
    desk.needs(&remote(3), first);
    desk.wait(30 * MINUTE);
    for process in 2..=3 {
        desk.answer(&program(process), first, Answer::Allowed).unwrap();
    }
    let next = desk.before(&program(4), first);
    assert_eq!(next, Before::Refuse(Told::TooManyFirstCards), "the third is of this hour still");
}

#[test]
fn the_first_cards_of_the_person_typing_are_not_counted_among_their_terminal_s() {
    let (mut desk, notes, mail) = (Desk::new(), notes(), mail());
    let first = call(&notes, "note.list");
    for process in 1..=3 {
        desk.answer(&program(process), first, Answer::Allowed).unwrap();
    }
    assert_eq!(desk.before(&program(4), first), Before::Refuse(Told::TooManyFirstCards));
    desk.answer(&typing(5), first, Answer::Allowed).unwrap();
    for (words, app) in [("notes", &notes), ("mail", &mail)] {
        desk.answer(&typing(5), access(words, &[app]), Answer::Allowed).unwrap();
    }
    desk.wait(HOUR);
    for shell in 6..=8 {
        desk.answer(&typing(shell), first, Answer::Allowed).unwrap();
    }
    desk.needs(&program(4), first);
}

// Data carried out through an app.

#[test]
fn what_was_read_since_ends_a_relaxed_answer_for_a_call_that_carries_data_out() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    let asks = carrying(&mail, "draft.set-subject");
    desk.relaxes(&who, asks);
    assert!(desk.goes(&who, asks));
    desk.reads(&who, &notes);
    desk.wait(2 * MINUTE);
    desk.reads(&who, &mail);
    desk.wait(MINUTE);
    let asked = desk.asked(&who, asks);
    assert!(asked.relaxes);
    assert_eq!(asked.notes, [read_from("Mail", 60), read_from("Notes", 180)], "the last first");

    desk.relaxes(&who, asks);
    assert!(desk.goes(&who, asks), "the person knew what it had read");
    let nothing = desk.asked(&who, call(&mail, "draft.send"));
    assert!(nothing.notes.is_empty(), "nothing of it can be in a call that carries nothing");
    assert_eq!(desk.asked(&who, carrying(&mail, "draft.send")).notes.len(), 2);
    desk.reads(&who, &mail);
    desk.asked(&who, asks);
}

#[test]
fn a_relaxed_answer_for_an_app_that_sends_nothing_out_outlasts_what_is_read() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    let asks = carrying(&notes, "note.text");
    desk.relaxes(&who, asks);
    desk.reads(&who, &notes);
    for _ in 0..20 {
        assert!(desk.goes(&who, asks));
    }
    assert!(desk.asked(&who, carrying(&notes, "note.set-pinned")).notes.is_empty());
}

#[test]
fn five_calls_a_minute_that_carry_nothing_go_once_the_client_has_read() {
    let mut chat = mail();
    chat.key = key("chat");
    let (mut desk, mail, who) = (Desk::new(), mail(), program(1));
    desk.lets(&who, &[&mail, &chat]);
    let (to_mail, to_chat) = (call(&mail, "draft.set-subject"), call(&chat, "draft.set-subject"));
    desk.relaxes(&who, to_mail);
    desk.relaxes(&who, to_chat);
    for _ in 0..20 {
        assert!(desk.goes(&who, to_mail));
    }
    desk.reads(&who, &mail);
    for asks in [to_mail, to_chat, to_mail, to_chat, to_mail] {
        assert!(desk.goes(&who, asks));
    }
    for asks in [to_mail, to_chat] {
        assert_eq!(desk.asked(&who, asks).notes, [read_from("Mail", 0)]);
    }
    desk.wait(MINUTE);
    assert!(desk.goes(&who, to_mail));
}

#[test]
fn thirty_changes_a_minute_go_on_what_was_relaxed_and_the_next_asks_whether_it_is_meant() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    let (title, subject) = (call(&notes, "note.set-pinned"), call(&mail, "draft.set-subject"));
    desk.relaxes(&who, title);
    desk.relaxes(&who, subject);
    // Two apps do not make sixty of them, and one that is asked about again
    // is still one.
    for _ in 0..15 {
        assert!(desk.goes(&who, title) && desk.goes(&who, subject));
        assert_eq!(desk.again(&who, subject), Before::Go);
    }
    assert!(desk.asked(&who, title).often && desk.asked(&who, subject).often);
    assert_eq!(desk.answer(&who, title, Answer::Refused), Err(Told::Declined));
    assert!(desk.asked(&who, title).often, "a no lets nothing on");
    let other = program(2);
    desk.lets(&other, &[&notes]);
    desk.relaxes(&other, title);
    assert!(desk.goes(&other, title), "each client has its own");

    assert_eq!(desk.answer(&who, title, Answer::Allowed), Ok(Then::Run));
    for _ in 0..30 {
        assert!(desk.goes(&who, title), "they are meant");
    }
    assert!(desk.asked(&who, title).often);
    desk.wait(MINUTE);
    assert!(desk.goes(&who, title));
}

#[test]
fn what_only_reads_or_shows_is_counted_as_no_change() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    desk.relaxes(&who, call(&notes, "note.text"));
    desk.relaxes(&who, call(&notes, "note.set-pinned"));
    for _ in 0..100 {
        assert!(desk.goes(&who, call(&notes, "note.text")));
        assert!(desk.goes(&who, call(&notes, "note.show")));
    }
    assert!(desk.goes(&who, call(&notes, "note.set-pinned")));
}

#[test]
fn an_answer_relaxed_for_a_conversation_holds_in_no_other_and_is_not_stored() {
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    desk.lets(&who, &[&notes]);
    let in_it = |conversation| Keeps::InConversation { conversation };
    let said = |conversation: u64| match call(&notes, "note.text") {
        Asks::Call { app, action, carries, .. } => {
            Asks::Call { app, action, carries, keeps: in_it(Some(Conn(conversation))) }
        }
        other => other,
    };
    desk.relaxes(&who, said(4));
    assert!(desk.goes(&who, said(4)));
    desk.asked(&who, said(5));
    desk.asked(&who, call(&notes, "note.text"));
    desk.relaxes(&who, said(5));
    desk.grants.conversation_ended(Conn(4));
    desk.asked(&who, said(4));
    assert!(desk.goes(&who, said(5)), "it ends no other");

    let scratch = Scratch::new("grants-conversation");
    let store = Store::new(scratch.dir());
    desk.grants.save(&store).unwrap();
    let mut desk = Desk::with(Grants::open(&store).0);
    desk.asked(&who, said(5));
}

#[test]
fn a_conversation_that_is_over_can_be_relaxed_for_nothing() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    let Asks::Call { app, action, carries, .. } = call(&notes, "note.text") else { panic!() };
    let keeps = Keeps::InConversation { conversation: None };
    assert!(!desk.asked(&who, Asks::Call { app, action, carries, keeps }).relaxes);
}

#[test]
fn a_made_up_id_in_what_reads_or_shows_is_asked_about_after_a_read() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    let asks = carrying(&mail, "message.open");
    assert!(desk.goes(&who, asks));
    desk.reads(&who, &mail);
    assert_eq!(desk.asked(&who, asks).notes, [read_from("Mail", 0)]);
    assert!(desk.goes(&who, call(&mail, "message.open")), "one it was handed");
    assert!(desk.goes(&who, carrying(&notes, "note.show")), "an app that sends nothing out");
    desk.relaxes(&who, asks);
    assert!(desk.goes(&who, asks));
    desk.reads(&who, &mail);
    desk.asked(&who, asks);
}

#[test]
fn what_a_client_read_while_its_card_showed_counts_against_the_answer() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    let asks = carrying(&mail, "draft.set-subject");
    let needs = desk.needs(&who, asks);
    desk.reads(&who, &notes);
    desk.answered(&who, asks, &needs, Answer::Relaxed, 0).unwrap();
    assert_eq!(desk.asked(&who, asks).notes, [read_from("Notes", 0)]);

    // This card says where it read, so the answer is about that too, and
    // what another client reads meanwhile is nothing to it.
    let needs = desk.needs(&who, asks);
    desk.lets(&program(2), &[&notes]);
    desk.reads(&program(2), &notes);
    desk.answered(&who, asks, &needs, Answer::Relaxed, 0).unwrap();
    assert!(desk.goes(&who, asks));
}

#[test]
fn an_app_s_own_word_that_it_sends_nothing_counts_only_where_dukovo_checked_it() {
    let mut mail = mail();
    let at = mail.actions.list.iter().position(|one| one.id.0 == "message.open").unwrap();
    let text = json!({"text": {"type": "string"}});
    let mut open = app("a", "A", true, &[action("a.a", "command", "view", &text)]);
    mail.actions.list[at].input_schema = open.actions.list.remove(0).input_schema;
    mail.actions.list[at].local = true;
    for (from, goes) in [(From::Sealed, true), (From::Dukovo, true), (From::Other, false)] {
        mail.from = from;
        let (mut desk, who) = (Desk::new(), program(1));
        desk.lets(&who, &[&mail]);
        let asks = carrying(&mail, "message.open");
        assert_eq!(desk.goes(&who, asks), goes, "{from:?}");
        desk.reads(&who, &mail);
        assert_eq!(desk.goes(&who, asks), goes, "{from:?}");

        // One that takes no more than an ID is no change by its schema.
        let mut mail = crate::samples::mail();
        mail.from = from;
        mail.actions.list[at].local = true;
        assert_eq!(mail.risk(&mail.actions.list[at]), Risk::View);
        assert_eq!(desk.goes(&who, carrying(&mail, "message.open")), goes, "{from:?}");
    }
}

#[test]
fn a_card_says_which_items_clients_changed_beside_where_the_client_read() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    desk.reads(&who, &notes);
    let changed = Note::Changed { client: "A client".into(), item: "Bo".into(), ago: 60 };
    let carries = Carries { data: true, notes: vec![changed.clone()] };
    for (app, action, expected) in [
        (&mail, "draft.set-subject", vec![changed.clone(), read_from("Notes", 0)]),
        (&notes, "note.set-pinned", vec![changed]),
    ] {
        let action = app.action(action).unwrap();
        let asks = Asks::Call { app, action, carries: &carries, keeps: Keeps::Once };
        assert_eq!(desk.asked(&who, asks).notes, expected);
    }
}

#[test]
fn what_a_client_read_outlasts_the_app_it_read_it_from() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    desk.reads(&who, &notes);
    assert!(desk.grants.take_back(&Which::Use { client: who.identity.clone() }));
    desk.lets(&who, &[&mail]);
    let asked = desk.asked(&who, carrying(&mail, "draft.set-subject"));
    assert_eq!(asked.notes, [read_from("Notes", 0)]);
}

// What ends a grant and a relaxed answer.

#[test]
fn what_the_person_typing_relaxed_ends_when_the_session_locks_or_after_twelve_hours() {
    let ends: [&dyn Fn(&mut Desk); 2] =
        [&|desk| desk.grants.locked(), &|desk| desk.wait(12 * HOUR)];
    for end in ends {
        let (mut desk, notes) = (Desk::new(), notes());
        let asks = call(&notes, "note.text");
        for who in [typing(300), program(1)] {
            desk.lets(&who, &[&notes]);
            desk.relaxes(&who, asks);
        }
        desk.wait(12 * HOUR - MINUTE);
        assert!(desk.goes(&typing(300), asks));
        desk.wait(Duration::ZERO);
        end(&mut desk);
        desk.asked(&typing(300), asks);
        assert!(desk.goes(&program(1), asks));
    }
}

#[test]
fn the_grants_of_a_client_that_lasts_lapse_after_ninety_days_without_a_call() {
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    desk.lets(&who, &[&notes]);
    desk.lets(&program(1), &[&notes]);
    let asks = call(&notes, "note.text");
    desk.relaxes(&who, asks);
    for _ in 0..3 {
        desk.wait(89 * DAY);
        assert!(desk.goes(&who, asks));
    }
    desk.wait(90 * DAY);
    assert_eq!(names(&desk.needs(&who, asks)), [&*notes.key.id]);
    assert_eq!(names(&desk.needs(&who, call(&notes, "note.list"))), [&*notes.key.id]);
    assert_eq!(names(&desk.needs(&who, access("notes", &[&notes]))), [&*notes.key.id]);
    assert_eq!(desk.answer(&who, asks, Answer::Allowed), Ok(Then::Again));
    desk.asked(&who, asks);
    assert!(desk.goes(&program(1), call(&notes, "note.list")), "it runs still");
}

#[test]
fn a_grant_that_is_to_be_asked_for_again_does_not_hold() {
    let (mut desk, mut notes, who) = (Desk::new(), notes(), declared());
    let holds = |desk: &Desk, who: &Named, notes: &App| {
        let own = matches!(who.identity, Identity::App(_)).then_some(&desk.own);
        desk.grants.holds(who, own, notes, desk.now)
    };
    assert!(!holds(&desk, &who, &notes), "it has none");
    for who in [&who, &program(1)] {
        desk.lets(who, &[&notes]);
        assert!(holds(&desk, who, &notes));
    }
    // A list makes no call, by which the grant would be known to lapse.
    desk.wait(90 * DAY);
    assert!(!holds(&desk, &who, &notes));
    assert_eq!(desk.grants.granted(&who), std::slice::from_ref(&notes.key));
    assert!(holds(&desk, &program(1), &notes), "it runs still");
    notes.actions.sends_out = true;
    assert!(!holds(&desk, &program(1), &notes));
}

#[test]
fn the_next_card_tells_of_the_actions_an_update_added_until_the_person_says_yes() {
    let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
    let hidden = action("note.keep", "command", "change", &json!({}));
    let mut more = app("notes", "Notes", false, &[hidden]);
    more.actions.list[0].scriptable = false;
    notes.actions.list.append(&mut more.actions.list);
    desk.lets(&who, &[&notes]);
    let asks = "note.text";
    assert!(desk.asked(&who, call(&notes, asks)).added.is_empty());
    // It was there before, and no client could call it.
    let at = notes.actions.list.iter().position(|one| one.id.0 == "note.keep").unwrap();
    notes.actions.list[at].scriptable = true;
    for (answer, told_again) in [(Answer::Refused, true), (Answer::Allowed, false)] {
        assert_eq!(desk.asked(&who, call(&notes, asks)).added, ["note.keep"]);
        assert_eq!(desk.answer(&who, call(&notes, asks), answer).is_ok(), !told_again);
        let added = desk.asked(&who, call(&notes, asks)).added;
        assert_eq!(!added.is_empty(), told_again, "{answer:?}");
    }
}

#[test]
fn an_update_that_lets_the_app_send_data_out_asks_for_the_app_again() {
    let sends = |app: &mut App| {
        app.actions.list[1].uses = mail().action("draft.send").unwrap().uses.clone();
    };
    let ways: [&dyn Fn(&mut App); 2] = [&sends, &|app| app.actions.sends_out = true];
    for way in ways {
        let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
        desk.lets(&who, &[&notes]);
        desk.relaxes(&who, call(&notes, "note.set-pinned"));
        let export = action("note.export", "command", "change", &json!({}));
        let kept = action("note.keep", "command", "change", &json!({}));
        let mut more = app("notes", "Notes", false, &[export, kept]);
        more.actions.list[1].scriptable = false;
        notes.actions.list.append(&mut more.actions.list);
        assert!(desk.goes(&who, call(&notes, "note.list")), "more actions are no reason");
        way(&mut notes);
        let needs = desk.needs(&who, call(&notes, "note.list"));
        let Needs::Grant { apps } = &needs else { panic!("{needs:?}") };
        assert_eq!(apps[0].added, ["note.export"], "what a client may call of it");
        let yes = desk.answer(&who, call(&notes, "note.list"), Answer::Allowed);
        assert_eq!(yes, Ok(Then::Again));
        assert!(desk.goes(&who, call(&notes, "note.list")));
        assert!(desk.goes(&who, call(&notes, "note.set-pinned")), "that one is as it was");
    }
}

#[test]
fn an_update_that_lets_the_client_s_own_app_send_data_out_asks_for_each_app_again() {
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    desk.lets(&who, &[&notes]);
    desk.own.actions.sends_out = true;
    assert_eq!(names(&desk.needs(&who, call(&notes, "note.list"))), [&*notes.key.id]);
    desk.answer(&who, call(&notes, "note.list"), Answer::Allowed).unwrap();
    assert!(desk.goes(&who, call(&notes, "note.list")));
}

#[test]
fn an_update_that_comes_while_the_card_shows_is_not_what_the_person_said_yes_to() {
    let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
    desk.answer(&who, access("x", &[]), Answer::Allowed).unwrap();
    let needs = desk.needs(&who, access("notes", &[&notes]));
    notes.actions.sends_out = true;
    let matches = [&notes];
    desk.answered(&who, access("notes", &matches), &needs, Answer::Allowed, 0).unwrap();
    assert_eq!(names(&desk.needs(&who, call(&notes, "note.list"))), [&*notes.key.id]);
}

#[test]
fn a_kept_no_to_an_app_it_had_takes_the_app_back() {
    let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    notes.actions.sends_out = true;
    let never = desk.answer(&who, call(&notes, "note.list"), Answer::Never);
    assert_eq!(never, Err(Told::NotAllowed));
    let next = desk.before(&who, call(&notes, "note.list"));
    assert_eq!(next, Before::Refuse(Told::NoSuchAction));
    let asked = desk.needs(&who, access("notes", &[&notes]));
    assert_eq!(asked, Needs::NoMatch { kept: vec!["Notes".into()] });
}

#[test]
fn a_client_whose_own_app_is_not_known_waits() {
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    desk.lets(&who, &[&notes]);
    let request = Request { who: &who, own: None, asks: call(&notes, "note.list"), number: 1 };
    assert_eq!(desk.grants.before(&request, desk.now), Before::Refuse(Told::NotNow));
}

#[test]
fn a_prompt_for_an_administrator_ends_what_is_relaxed_in_the_app_that_asked() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    desk.lets(&who, &[&notes, &mail]);
    desk.relaxes(&who, call(&notes, "note.set-pinned"));
    desk.relaxes(&who, call(&mail, "draft.set-subject"));
    assert!(desk.grants.elevated(&who.identity, &notes.key));
    assert!(!desk.grants.elevated(&who.identity, &notes.key), "it is told once");
    desk.asked(&who, call(&notes, "note.set-pinned"));
    assert!(desk.goes(&who, call(&notes, "note.list")));
    assert!(desk.goes(&who, call(&mail, "draft.set-subject")));
}

#[test]
fn an_app_that_is_removed_takes_with_it_what_was_decided_about_it() {
    let (mut desk, notes, mail) = (Desk::new(), notes(), mail());
    let (who, plugin) = (declared(), plugin("search", 7));
    desk.lets(&who, &[&notes, &mail]);
    desk.lets(&plugin, &[&notes]);
    desk.answer(&who, call(&notes, "note.text"), Answer::Never).unwrap_err();
    desk.answer(&who, call(&mail, "draft.set-subject"), Answer::Never).unwrap_err();
    desk.grants.removed(&notes.key);
    assert_eq!(desk.grants.granted(&who), std::slice::from_ref(&mail.key));
    desk.lets(&who, &[&notes]);
    desk.asked(&who, call(&notes, "note.text"));
    let kept = desk.before(&who, call(&mail, "draft.set-subject"));
    assert_eq!(kept, Before::Refuse(Told::NotAllowed));

    let started = Named { owner: who.owner.clone(), ..program(8) };
    desk.answer(&started, call(&mail, "message.list"), Answer::Never).unwrap_err();
    desk.grants.removed(&assistant().key);
    assert!(desk.grants.list().is_empty(), "{:?}", desk.grants.list());
}

#[test]
fn a_manager_s_yes_goes_with_the_app_it_was_for() {
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    desk.grants.manager_allowed(&Against::of(&who));
    for (removed, rule) in
        [(&notes.key, consent::Rule::Allowed), (&assistant().key, consent::Rule::Ask)]
    {
        desk.grants.removed(removed);
        desk.grants.ruled(Rule::Ask, desk.now);
        assert_eq!(desk.needs(&who, call(&notes, "note.list")), Needs::Use { rule });
    }
}

#[test]
fn an_app_of_the_same_id_that_another_key_signed_has_no_grant() {
    let (mut desk, mut notes, who) = (Desk::new(), notes(), program(1));
    desk.lets(&who, &[&notes]);
    notes.key.key = "other".into();
    let before = desk.before(&who, call(&notes, "note.list"));
    assert_eq!(before, Before::Refuse(Told::NoSuchAction));
}

#[test]
fn the_grants_of_a_process_end_with_it() {
    let (mut desk, notes) = (Desk::new(), notes());
    for who in [program(1), program(2), plugin("search", 1), typing(300), declared()] {
        desk.lets(&who, &[&notes]);
    }
    desk.grants.ended(1);
    desk.grants.ended(300);
    for (who, left) in [
        (program(1), 0),
        (program(2), 1),
        (plugin("search", 1), 0),
        (typing(300), 0),
        (declared(), 1),
    ] {
        assert_eq!(desk.grants.granted(&who).len(), left, "{}", who.name);
    }
    let first = desk.needs(&program(1), call(&notes, "note.list"));
    assert!(matches!(first, Needs::Use { .. }));
}

#[test]
fn clients_of_other_sessions_ask_only_once_the_person_turned_them_on() {
    let (mut desk, notes, who) = (Desk::new(), notes(), remote(1));
    let asks = call(&notes, "note.list");
    assert_eq!(desk.before(&who, asks), Before::Refuse(Told::NotAllowed));
    desk.grants.allow_remotes(true);
    desk.lets(&who, &[&notes]);
    desk.lets(&program(2), &[&notes]);
    assert!(desk.goes(&who, asks));
    desk.grants.allow_remotes(false);
    assert_eq!(desk.before(&who, asks), Before::Refuse(Told::NotAllowed));
    assert!(desk.grants.granted(&who).is_empty());
    assert!(desk.goes(&program(2), asks));
    desk.grants.allow_remotes(true);
    assert!(matches!(desk.needs(&who, asks), Needs::Use { .. }), "it asks anew");
}

#[test]
fn a_yes_to_a_card_whose_app_was_taken_back_meanwhile_runs_nothing() {
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), program(1));
    let client = who.identity.clone();
    let grant = Which::Grant { client: client.clone(), app: notes.key.clone() };
    desk.lets(&who, &[&notes]);
    let asks = call(&notes, "note.text");
    let needs = desk.needs(&who, asks);
    assert!(desk.grants.take_back(&grant));
    let yes = desk.answered(&who, asks, &needs, Answer::Relaxed, 0);
    assert_eq!(yes, Err(Told::TakenBack));

    let matches = [&mail];
    let asks = access("mail", &matches);
    let needs = desk.needs(&who, asks);
    assert!(desk.grants.take_back(&Which::Use { client }));
    let yes = desk.answered(&who, asks, &needs, Answer::Allowed, 0);
    assert_eq!(yes, Err(Told::Declined));
    assert!(desk.grants.granted(&who).is_empty());
}

// The marks' cards.

fn left<'a>(who: &'a Named, app: &'a App, action: &str, sends: &'a str) -> Left<'a> {
    Left { who: &who.identity, app, action: app.action(action).unwrap(), sends }
}

#[test]
fn always_is_for_one_action_and_one_way_to_send_and_for_nothing_that_is_always_asked() {
    let (mut desk, mail, who) = (Desk::new(), mail(), program(1));
    let subject = left(&who, &mail, "draft.set-subject", "mail.send");
    assert!(!desk.grants.allow_always(&subject, desk.grants.reads(), desk.now), "it has no grant");
    desk.lets(&who, &[&mail]);
    for sends in ALWAYS_ASKED {
        let asked = left(&who, &mail, "draft.set-subject", sends);
        assert!(!desk.grants.allow_always(&asked, desk.grants.reads(), desk.now));
        assert!(!desk.grants.always(&asked, desk.now));
    }
    assert!(!desk.grants.always(&subject, desk.now));
    assert!(desk.grants.allow_always(&subject, desk.grants.reads(), desk.now));
    assert!(desk.grants.always(&subject, desk.now));
    for other in [
        left(&who, &mail, "draft.set-subject", "share"),
        left(&who, &mail, "message.open", "mail.send"),
    ] {
        assert!(!desk.grants.always(&other, desk.now));
    }
    let mut update = mail.clone();
    let at = update.actions.list.iter().position(|one| one.id.0 == "draft.set-subject").unwrap();
    update.actions.list[at].risk = Risk::Confirm;
    let subject = left(&who, &update, "draft.set-subject", "mail.send");
    assert!(!desk.grants.always(&subject, desk.now));
}

#[test]
fn always_is_not_kept_for_a_client_that_read_while_the_card_showed() {
    let (mut desk, mail, who) = (Desk::new(), mail(), program(1));
    desk.lets(&who, &[&mail]);
    let subject = left(&who, &mail, "draft.set-subject", "mail.send");
    let made = desk.grants.reads();
    desk.reads(&program(2), &mail);
    desk.reads(&who, &mail);
    assert!(!desk.grants.allow_always(&subject, made, desk.now));
    assert!(!desk.grants.always(&subject, desk.now));
    let made = desk.grants.reads();
    desk.reads(&program(2), &mail);
    assert!(desk.grants.allow_always(&subject, made, desk.now), "another's read");
}

#[test]
fn always_ends_when_the_client_reads_and_with_what_ends_a_relaxed_answer() {
    let (mail, notes) = (mail(), notes());
    let ends: [End<'_>; 6] = [
        ("a read", program(1), &|desk| desk.reads(&program(1), &notes)),
        ("the lock", typing(300), &|desk| desk.grants.locked()),
        ("twelve hours", typing(300), &|desk| desk.wait(12 * HOUR)),
        ("ninety days unused", program(1), &|desk| desk.wait(90 * DAY)),
        ("ninety days without a call", declared(), &|desk| desk.wait(90 * DAY)),
        ("the grant", declared(), &|desk| {
            let client = declared().identity;
            assert!(desk.grants.take_back(&Which::Grant { client, app: mail.key.clone() }));
        }),
    ];
    for (what, who, end) in ends {
        let mut desk = Desk::new();
        desk.lets(&who, &[&mail]);
        let subject = left(&who, &mail, "draft.set-subject", "mail.send");
        desk.grants.allow_always(&subject, desk.grants.reads(), desk.now);
        desk.wait(11 * HOUR);
        assert!(desk.grants.always(&subject, desk.now), "{what}");
        end(&mut desk);
        assert!(!desk.grants.always(&subject, desk.now), "{what}");
    }
}

// The store.

#[test]
fn what_a_client_that_lasts_may_do_is_there_after_a_restart_and_the_rest_is_not() {
    let scratch = Scratch::new("grants-restart");
    let store = Store::new(scratch.dir());
    let (mut desk, notes, mail, who) = (Desk::new(), notes(), mail(), declared());
    for who in [&who, &program(1), &plugin("search", 2), &typing(300)] {
        desk.lets(who, &[&notes, &mail]);
    }
    desk.relaxes(&who, call(&notes, "note.text"));
    desk.relaxes(&who, carrying(&mail, "draft.set-subject"));
    desk.reads(&who, &notes);
    desk.answer(&program(1), call(&notes, "note.text"), Answer::Never).unwrap_err();
    desk.answer(&typing(300), call(&notes, "note.text"), Answer::Never).unwrap_err();
    desk.grants.allow_remotes(true);
    desk.grants.save(&store).unwrap();

    let (grants, lost) = Grants::open(&store);
    assert_eq!(lost, None);
    assert!(grants.remotes_allowed());
    let mut desk = Desk { now: desk.now.after(HOUR), ..Desk::with(grants) };
    desk.wait(Duration::ZERO);
    assert!(desk.goes(&who, call(&notes, "note.text")));
    let asked = desk.asked(&who, carrying(&mail, "draft.set-subject"));
    assert_eq!(asked.notes, [read_from("Notes", 3600)], "what it read before counts still");
    for who in [program(1), plugin("search", 2), typing(300)] {
        assert!(desk.grants.granted(&who).is_empty(), "{}", who.name);
        desk.lets(&who, &[&notes]);
    }
    let kept = desk.before(&program(1), call(&notes, "note.text"));
    assert_eq!(kept, Before::Refuse(Told::NotAllowed));
    desk.asked(&typing(300), call(&notes, "note.text"));
}

#[test]
fn a_manager_s_yes_is_there_after_a_restart() {
    let scratch = Scratch::new("grants-manager");
    let store = Store::new(scratch.dir());
    let (mut desk, who) = (Desk::new(), declared());
    desk.grants.manager_allowed(&Against::of(&who));
    desk.grants.save(&store).unwrap();
    let mut desk = Desk::with(Grants::open(&store).0);
    desk.grants.ruled(Rule::Ask, desk.now);
    let needs = desk.needs(&who, call(&notes(), "note.list"));
    assert_eq!(needs, Needs::Use { rule: consent::Rule::Allowed });
}

#[test]
fn a_manager_s_yes_to_what_the_person_types_ends_with_the_shell() {
    let scratch = Scratch::new("grants-manager-shell");
    let store = Store::new(scratch.dir());
    let notes = notes();
    let rule = |desk: &mut Desk| {
        desk.grants.ruled(Rule::Ask, desk.now);
        match desk.needs(&typing(300), call(&notes, "note.list")) {
            Needs::Use { rule } => rule,
            other => panic!("another card: {other:?}"),
        }
    };
    let mut desk = Desk::new();
    desk.grants.manager_allowed(&Against::of(&typing(300)));
    desk.grants.save(&store).unwrap();
    assert_eq!(rule(&mut desk), consent::Rule::Allowed);
    let mut next = Desk::with(Grants::open(&store).0);
    assert_eq!(rule(&mut next), consent::Rule::Ask, "another shell of that number");
    desk.grants.ended(300);
    assert_eq!(rule(&mut desk), consent::Rule::Ask);
}

#[test]
fn a_file_that_does_not_read_is_kept_beside_and_everything_is_asked_again() {
    let empty = |version: u32| {
        let none = json!([]);
        json!({"version": version, "remotes": true, "clients": none, "noes": none, "managed": none})
    };
    for (file, reads) in [
        (empty(VERSION).to_string(), true),
        (empty(VERSION + 1).to_string(), false),
        ("{".to_owned(), false),
    ] {
        let scratch = Scratch::new("grants-unread");
        std::fs::write(scratch.path.join(FILE), &file).unwrap();
        let store = Store::new(scratch.dir());
        let (mut grants, lost) = Grants::open(&store);
        assert_eq!((grants.remotes_allowed(), lost.is_none()), (reads, reads), "{file}");
        if !reads {
            grants.allow_remotes(true);
            grants.save(&store).unwrap();
            let aside = std::fs::read_to_string(scratch.path.join("grants.json.unread"));
            assert_eq!(aside.unwrap(), file);
        }
    }
}

#[test]
fn the_file_is_written_only_when_something_changed() {
    let scratch = Scratch::new("grants-writes");
    let store = Store::new(scratch.dir());
    let (mut desk, notes, who) = (Desk::new(), notes(), declared());
    let writes = |desk: &mut Desk| {
        desk.grants.save(&store).unwrap();
        std::fs::remove_file(scratch.path.join(FILE)).is_ok()
    };
    assert!(!writes(&mut desk));
    desk.lets(&program(1), &[&notes]);
    assert!(!writes(&mut desk), "a client that ends with its process is not in it");
    desk.lets(&who, &[&notes]);
    assert!(writes(&mut desk));
    desk.reads(&who, &notes);
    assert!(writes(&mut desk), "the first read");
    for _ in 0..59 {
        desk.wait(MINUTE);
        assert!(desk.goes(&who, call(&notes, "note.list")));
        desk.reads(&who, &notes);
        assert!(!writes(&mut desk), "not at each call");
    }
    desk.wait(MINUTE);
    assert!(desk.goes(&who, call(&notes, "note.list")));
    assert!(writes(&mut desk), "when it last called, by the hour");
}

#[test]
fn each_thing_the_person_decides_is_there_after_a_restart() {
    let (notes, mail, who) = (notes(), mail(), declared());
    let subject = left(&who, &mail, "draft.set-subject", "mail.send");
    let pin = call(&notes, "note.set-pinned");
    let decide: [Decide<'_>; 8] = [
        &|desk| desk.relaxes(&who, call(&notes, "note.text")),
        &|desk| assert!(desk.grants.allow_always(&subject, desk.grants.reads(), desk.now)),
        &|desk| assert!(desk.answer(&who, pin, Answer::Never).is_err()),
        &|desk| assert!(desk.grants.elevated(&who.identity, &mail.key)),
        &|desk| desk.grants.allow_remotes(true),
        &|desk| desk.grants.manager_allowed(&Against::of(&who)),
        &|desk| assert!(desk.grants.take_back(&desk.grants.list()[1].which)),
        &|desk| desk.grants.removed(&mail.key),
    ];
    let scratch = Scratch::new("grants-each");
    let store = Store::new(scratch.dir());
    let mut desk = Desk::new();
    desk.lets(&who, &[&notes, &mail]);
    desk.grants.save(&store).unwrap();
    let all = |grants: &Grants| (grants.list(), grants.remotes_allowed(), grants.managed.clone());
    for (at, decide) in decide.iter().enumerate() {
        let before = all(&desk.grants);
        decide(&mut desk);
        assert_ne!(all(&desk.grants), before, "{at}");
        desk.grants.save(&store).unwrap();
        assert_eq!(all(&Grants::open(&store).0), all(&desk.grants), "{at}");
    }
}

#[test]
fn a_file_that_could_not_be_written_is_written_later() {
    let scratch = Scratch::new("grants-full");
    let store = Store::new(scratch.dir());
    let in_the_way = scratch.path.join("grants.json.new");
    std::fs::create_dir(&in_the_way).unwrap();
    let mut desk = Desk::new();
    desk.grants.allow_remotes(true);
    assert!(desk.grants.save(&store).is_err());
    std::fs::remove_dir(&in_the_way).unwrap();
    desk.grants.save(&store).unwrap();
    assert!(Grants::open(&store).0.remotes_allowed());
}

// What the person can take back.

#[test]
fn everything_the_person_decided_is_listed_and_can_be_taken_back() {
    let (mut desk, notes, mail) = (Desk::new(), notes(), mail());
    let (who, client) = (declared(), declared().identity);
    desk.lets(&who, &[&notes, &mail]);
    let text = watching(&notes, "note.text", "dukui://notes/1");
    desk.relaxes(&who, text);
    let subject = left(&who, &mail, "draft.set-subject", "mail.send");
    desk.grants.allow_always(&subject, desk.grants.reads(), desk.now);
    desk.answer(&who, call(&notes, "note.set-pinned"), Answer::Never).unwrap_err();
    desk.answer(&who, access("chat", &[]), Answer::Never).unwrap_err();

    let against = Against::of(&who);
    let expected = [
        (Which::Use { client: client.clone() }, ""),
        (Which::Grant { client: client.clone(), app: notes.key.clone() }, "Notes"),
        (
            Which::Relaxed {
                client: client.clone(),
                app: notes.key.clone(),
                action: "note.text".into(),
                resource: Some("dukui://notes/1".into()),
            },
            "Notes",
        ),
        (Which::Grant { client: client.clone(), app: mail.key.clone() }, "Mail"),
        (
            Which::Always {
                client,
                app: mail.key.clone(),
                action: "draft.set-subject".into(),
                sends: "mail.send".into(),
            },
            "Mail",
        ),
        (
            Which::No {
                against: against.clone(),
                covers: Covers::Action { app: notes.key.clone(), action: "note.set-pinned".into() },
            },
            "Notes",
        ),
        (Which::No { against, covers: Covers::Words { words: "chat".into() } }, ""),
    ];
    let listed = desk.grants.list();
    let shown: Vec<_> = listed.iter().map(|one| (one.which.clone(), &*one.app)).collect();
    assert_eq!(shown, expected);
    for one in &listed {
        assert_eq!((&*one.client, one.at), ("Assistant", NOW.wall));
        let sent = serde_json::to_string(one).unwrap();
        assert_eq!(serde_json::from_str::<Listed>(&sent).unwrap(), *one);
    }

    for one in listed.iter().rev() {
        assert!(desk.grants.take_back(&one.which), "{one:?}");
        assert!(!desk.grants.take_back(&one.which), "{one:?} is gone");
        match &one.which {
            Which::Relaxed { .. } => drop(desk.asked(&who, text)),
            Which::Always { .. } => assert!(!desk.grants.always(&subject, desk.now)),
            _ => {}
        }
    }
    assert!(desk.grants.list().is_empty());
    assert!(matches!(desk.needs(&who, call(&notes, "note.list")), Needs::Use { .. }));
}

#[test]
fn a_kept_no_that_is_taken_back_has_the_person_asked_again() {
    let (mut desk, notes, who) = (Desk::new(), notes(), program(1));
    desk.answer(&who, access("x", &[]), Answer::Allowed).unwrap();
    desk.answer(&who, access("note", &[&notes]), Answer::Never).unwrap_err();
    let noes: Vec<Which> = desk.grants.list().into_iter().map(|one| one.which).collect();
    let noes = noes.iter().filter(|which| matches!(which, Which::No { .. }));
    assert_eq!(noes.filter(|which| desk.grants.take_back(which)).count(), 2);
    assert_eq!(names(&desk.needs(&who, access("note", &[&notes]))), [&*notes.key.id]);
}

// Bounds.

#[test]
fn the_client_that_called_longest_ago_makes_room() {
    let (mut desk, notes) = (Desk::new(), notes());
    desk.lets(&declared(), &[&notes]);
    for process in 0..RUNNING_MOST as u64 {
        desk.lets(&program(process), &[&notes]);
    }
    desk.wait(MINUTE);
    assert!(desk.goes(&program(0), call(&notes, "note.list")));
    desk.lets(&program(5000), &[&notes]);
    assert_eq!(desk.grants.clients.len(), RUNNING_MOST + 1);
    for (who, left) in [(program(0), 1), (program(1), 0), (declared(), 1), (program(5000), 1)] {
        assert_eq!(desk.grants.granted(&who).len(), left, "{:?}", who.identity);
    }
}

#[test]
fn what_is_known_of_refusals_and_reads_has_a_bound() {
    let mut desk = Desk::new();
    for process in 0..3000 {
        desk.grants.counted(&program(process), Answer::Refused, desk.now);
    }
    assert!(desk.grants.paused(&program(9000), desk.now).is_some(), "the owner's count stays");
    let known = |desk: &Desk| format!("{:?}", desk.grants.refusals).matches("Process {").count();
    assert_eq!(known(&desk), 1000);
    for process in 0..3000 {
        desk.grants.ended(process);
    }
    assert_eq!(known(&desk), 0);
    assert!(desk.grants.paused(&program(9000), desk.now).is_some());
    let (who, mail) = (program(1), mail());
    desk.grants.counted(&who, Answer::Allowed, desk.now);
    desk.lets(&who, &[&mail]);
    for at in 0..500 {
        desk.reads(&who, &app(&format!("a{at}"), &format!("A{at}"), false, &[]));
    }
    assert!(desk.grants.clients[&who.identity].reads.len() <= 100);
    let notes = desk.asked(&who, carrying(&mail, "draft.set-subject")).notes;
    assert_eq!(notes.len(), 8);
    assert_eq!(notes[0], read_from("A499", 0));
}
