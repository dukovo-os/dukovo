// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person decided: which clients may use their apps, which app
//! each may use, what it may do there with no card, and what the person
//! does not want to be asked again.
//!
//! [`Grants::before`] says of each call whether it goes, needs a card or
//! is refused. Whoever shows the card tells of it ([`Grants::asked`]) and
//! brings back the answer ([`Grants::answered`]), and tells of everything
//! an app gives a client ([`Grants::read`]).
//!
//! **What was read decides what stays relaxed.** What a client reads in
//! one app can steer it, or be sent on through another. So a relaxed
//! answer holds for a call that carries data into an app that can send
//! data out only until the client next reads from any app. Whether it did
//! is kept with each answer and stored with it: what an app that lasts
//! read before the person signed in again counts still.
//!
//! What a client that ends with its process may do is in memory, and ends
//! with it. The rest is in the store's file `grants.json`
//! ([`Grants::save`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::time::Duration;

use actions::boxes::Boxed;
use consent::Note;
use dukui_actions_protocol::Digest;
use manifest::bundle::actions::{Action, ActionKind, ActionOwner, Class, Risk, SENDING};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use window_protocols::consent::{Answer, Rule};

use crate::carried::Carries;
use crate::catalog::{App, From};
use crate::now::Now;
use crate::state::Conn;
use crate::store::{Store, Version};
use crate::told::Told;
use crate::who::{AppKey, Identity, Named};

mod access;
mod list;
mod noes;
pub mod pace;
mod page;
mod refusals;
#[cfg(test)]
mod tests;

pub use list::{Listed, Which};
pub use noes::{Against, Covers, No, Why};

pub use access::CHANGES;
use access::{Access, Always, Granted, Relaxed};
use noes::Noes;
use refusals::Refusals;

/// The store's file.
const FILE: &str = "grants.json";

/// The form of the file.
const VERSION: u32 = 1;

/// How many clients that end with their process are known. One comes in
/// with a yes of the person's; past that the one that called longest ago
/// goes, and asks again.
const RUNNING_MOST: usize = 1000;

/// How long the account's rule holds once it was told, in seconds: a
/// manager who changes it is not kept waiting, and not each call asks.
const RULE_HOLDS: u64 = 60;

/// How long it is that nobody could tell the rule, before it is asked for
/// again.
const RULE_UNKNOWN_FOR: u64 = 5;

/// The longest words a client asks for an app with, in characters: more
/// than any app's name has, and what a card has room for.
const WORDS_MOST: usize = 100;

/// How many clients a manager's yes is kept for. Past that the oldest
/// goes, and a manager is asked again.
const MANAGED_MOST: usize = 500;

/// What a client asks, and who it is.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// The client.
    pub who: &'a Named,
    /// The client's own app as the catalog has it, for one that is an app
    /// ([`Identity::App`]).
    pub own: Option<&'a App>,
    /// What it asks.
    pub asks: Asks<'a>,
    /// The number of the call, which no other has. One that is asked about
    /// again, as when its app says what it does, is still one.
    pub number: u64,
}

/// What a client asks.
#[derive(Clone, Copy, Debug)]
pub enum Asks<'a> {
    /// To be let use an app: `request_access`.
    Access {
        /// The words it asked with.
        words: &'a str,
        /// The same, folded as matching folds them.
        folded: &'a str,
        /// The apps they match.
        matches: &'a [&'a App],
    },
    /// To call an action; also to go on with a command that its chain
    /// reached, which is asked about as itself.
    Call {
        /// The app.
        app: &'a App,
        /// The action, one of the app's.
        action: &'a Action,
        /// What its arguments carry.
        carries: &'a Carries,
        /// Whether the answer is for this once.
        keeps: Keeps<'a>,
    },
}

/// How long a client reads what it asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps<'a> {
    /// Once, as every call does.
    Once,
    /// Once, and what the person chooses not to be asked again holds in this
    /// conversation of the client's alone.
    InConversation {
        /// The connection the client has it over, unless that ended, and then
        /// nothing can be relaxed.
        conversation: Option<Conn>,
    },
    /// Again each time it changes, for a subscription to the resource of
    /// this address.
    AsItChanges {
        /// The address.
        resource: &'a str,
    },
}

/// What is to happen before a request goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// Nothing: the call goes. This counts it, so it is for one call.
    Go,
    /// Nothing: the client has this app, which its words match.
    Has(AppKey),
    /// The person answers a card.
    Card(Needs),
    /// The desktop says what the account's rule is ([`Grants::ruled`]), and
    /// then this is asked again.
    Rule,
    /// It does not go on.
    Refuse(Told),
}

/// What the person is to be asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Whether the client may use apps at all.
    Use {
        /// What the account's managers allow.
        rule: consent::Rule,
    },
    /// Whether it may use one of these apps, one at least.
    Grant {
        /// The apps, in the order the card lists them.
        apps: Vec<Offered>,
    },
    /// Nothing they can say yes to: no app matches the client's words.
    NoMatch {
        /// The names of the apps that do, and that the person does not want
        /// to be asked about. They are for the card alone.
        kept: Vec<String>,
    },
    /// Whether a command, or a query, may run.
    Call(Asked),
}

/// An app a card offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    /// The app.
    pub app: AppKey,
    /// The IDs of the actions that an update added since the client was
    /// let use it.
    pub added: Vec<String>,
    /// What a yes grants: the app as it was when the card was made.
    grant: Granted,
}

/// What a card for a call says beside the app's words for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Whether it asks to read, and not to change.
    pub reads: bool,
    /// Whether the person may choose not to be asked again.
    pub relaxes: bool,
    /// What the person should know: where the client read what the call may
    /// carry, and the items it names that clients changed.
    pub notes: Vec<Note>,
    /// The IDs of the actions that an update added to the app since the
    /// person was last told what it offers.
    pub added: Vec<String>,
    /// What the action was when the card was made.
    terms: Digest,
    /// Whether it asks about one change more than go in a minute on what the
    /// person relaxed.
    pub often: bool,
    /// Whether a choice not to be asked again holds for this conversation
    /// alone.
    pub briefly: bool,
    /// Which read was the client's last when the card was made: its other
    /// calls go on while the person reads the card, which names no source
    /// that came later.
    last_read: u64,
}

/// How a request goes on after a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    /// The call runs.
    Run,
    /// [`Grants::before`] is asked again, as there may be more to ask.
    Again,
    /// The client has this app.
    Has(AppKey),
}

/// What a mark's card asks about: whether what `who` changed through
/// `action` of `app` may go out by `sends`.
#[derive(Clone, Copy, Debug)]
pub struct Left<'a> {
    /// The client that left the mark.
    pub who: &'a Identity,
    /// The app it is in.
    pub app: &'a App,
    /// The command the client called.
    pub action: &'a Action,
    /// The identifier of `uses` for what the app would do.
    pub sends: &'a str,
}

/// Everything the person decided.
#[derive(Debug, Default)]
pub struct Grants {
    /// The clients the person let use apps, now or before.
    clients: BTreeMap<Identity, Access>,
    noes: Noes,
    refusals: Refusals,
    /// Whether clients of other login sessions may ask.
    remotes: bool,
    /// Whether each change is asked about, also a relaxed one.
    asks_each: bool,
    /// The clients a manager said yes to.
    managed: Vec<Against>,
    /// The account's rule, and when it was told.
    rule: Option<(Rule, Duration)>,
    /// How many times clients read, all of them together.
    reads: u64,
    /// Whether the store does not have all of it.
    unsaved: bool,
}

/// What the store has.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: Version<VERSION>,
    remotes: bool,
    #[serde(default)]
    asks_each: bool,
    clients: Vec<StoredClient>,
    #[serde(default)]
    boxes: Vec<StoredBox>,
    noes: Vec<No>,
    managed: Vec<Against>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredClient {
    client: AppKey,
    access: Access,
}

/// What a box of the person's is allowed.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredBox {
    boxed: Boxed,
    access: Access,
}

impl Asks<'_> {
    /// What the client hears for `told`. One that asked for an app hears
    /// the same whatever became of the card, and whether there was an app.
    fn hears(&self, told: Told) -> Told {
        match (self, told) {
            (
                Asks::Access { .. },
                Told::NotAllowed
                | Told::TheSystemDoesNot
                | Told::NotAnswered
                | Told::Away
                | Told::TakenBack,
            ) => Told::Declined,
            (_, told) => told,
        }
    }
}

impl Needs {
    /// Whether it is one of the first cards, of which an owner's clients
    /// get a few an hour.
    fn is_first(&self) -> bool {
        !matches!(self, Needs::Call(_))
    }

    /// Whether the card offers a yes, to the app at `choice` if it offers
    /// apps.
    fn has_a_yes(&self, choice: u32) -> bool {
        match self {
            Needs::Use { rule } => *rule == consent::Rule::Allowed,
            Needs::Grant { apps } => usize::try_from(choice).is_ok_and(|at| at < apps.len()),
            Needs::NoMatch { .. } => false,
            Needs::Call(_) => true,
        }
    }

    /// Why `answer` to it is kept, if it is a no for good.
    fn is_kept(&self, answer: Answer) -> Option<Why> {
        match (answer, self) {
            (Answer::Never, _) => Some(Why::Person),
            (Answer::AskManager, Needs::Use { .. }) => Some(Why::Asked),
            (Answer::Closed, Needs::Use { rule: consent::Rule::Never }) => Some(Why::Rule),
            _ => None,
        }
    }
}

impl Grants {
    /// What `store` has of them; and, for the log, why it was not read.
    pub fn open(store: &Store) -> (Grants, Option<String>) {
        let (stored, lost) = store.read::<Stored>(FILE);
        let clients = stored.clients.into_iter();
        let clients =
            clients.map(|StoredClient { client, access }| (Identity::App(client), access));
        let boxes = stored.boxes.into_iter();
        let boxes = boxes.map(|StoredBox { boxed, access }| (Identity::Boxed(boxed), access));
        let clients = clients.chain(boxes).map(|(client, mut access)| {
            access.stored = access.called;
            (client, access)
        });
        let grants = Grants {
            clients: clients.collect(),
            noes: Noes(stored.noes),
            remotes: stored.remotes,
            asks_each: stored.asks_each,
            managed: stored.managed,
            ..Grants::default()
        };
        (grants, lost)
    }

    /// Writes to `store` what changed, if anything did.
    ///
    /// # Errors
    ///
    /// Why it was not written, as on a full disk. What the person took back
    /// is then back after the next start, which they are to be told; it is
    /// tried again at the next call of this.
    pub fn save(&mut self, store: &Store) -> io::Result<()> {
        if !self.unsaved {
            return Ok(());
        }
        let clients = self.clients.iter().filter_map(|(client, access)| match client {
            Identity::App(app) => {
                Some(StoredClient { client: app.clone(), access: access.lasting() })
            }
            _ => None,
        });
        let boxes = self.clients.iter().filter_map(|(client, access)| match client {
            Identity::Boxed(boxed) => {
                Some(StoredBox { boxed: boxed.clone(), access: access.lasting() })
            }
            _ => None,
        });
        let stored = Stored {
            version: Version,
            remotes: self.remotes,
            asks_each: self.asks_each,
            clients: clients.collect(),
            boxes: boxes.collect(),
            noes: self.noes.lasting(),
            // A shell's number is another process's after the next start of
            // the machine, which no manager said yes to.
            managed: self.managed.iter().filter(|against| against.lasts()).cloned().collect(),
        };
        store.write(FILE, &stored)?;
        self.unsaved = false;
        for access in self.clients.values_mut() {
            access.stored = access.called;
        }
        Ok(())
    }

    /// What `request` needs before it goes on.
    pub fn before(&mut self, request: &Request<'_>, now: Now) -> Before {
        self.decide(request, now).unwrap_or_else(|told| Before::Refuse(request.asks.hears(told)))
    }

    fn decide(&mut self, request: &Request<'_>, now: Now) -> Result<Before, Told> {
        let who = request.who;
        let against = Against::of(who);
        if !self.lets_in(who) || self.noes.cover(&against, &Covers::Everything) {
            return Err(Told::NotAllowed);
        }
        let Some(rule) = self.rule_now(now) else { return Ok(Before::Rule) };
        let rule = match rule {
            Rule::Allowed => consent::Rule::Allowed,
            Rule::Ask if self.managed.contains(&against) => consent::Rule::Allowed,
            Rule::Ask => consent::Rule::Ask,
            Rule::Never => consent::Rule::Never,
            Rule::Unknown => return Err(Told::NotNow),
        };
        let uses = self.clients.get(&who.identity).is_some_and(|access| access.uses_apps.is_some());
        if !uses || rule != consent::Rule::Allowed {
            return self.card(who, Needs::Use { rule }, now);
        }
        if matches!(who.identity, Identity::App(_)) && request.own.is_none() {
            // Whether an update lets it send more is not known.
            return Err(Told::NotNow);
        }
        if let Some(access) = self.clients.get_mut(&who.identity) {
            self.unsaved |= access.calls(who.identity.lasts(), now) && who.identity.lasts();
            if matches!(who.identity, Identity::Typed { .. }) {
                access.expire(now);
            }
        }
        match request.asks {
            Asks::Access { words, folded, matches } => {
                self.access(request, &against, (words, folded), matches, now)
            }
            Asks::Call { app, action, carries, keeps } => {
                self.call(request, &against, (app, action), carries, keeps, now)
            }
        }
    }

    /// Whether a client of its session is let ask at all.
    fn lets_in(&self, who: &Named) -> bool {
        who.local || self.remotes
    }

    fn rule_now(&self, now: Now) -> Option<Rule> {
        let (rule, told) = self.rule?;
        let holds = if rule == Rule::Unknown { RULE_UNKNOWN_FOR } else { RULE_HOLDS };
        (now.tick.saturating_sub(told).as_secs() < holds).then_some(rule)
    }

    /// The card that asks `needs`, unless the person is asked too often.
    fn card(&self, who: &Named, needs: Needs, now: Now) -> Result<Before, Told> {
        if let Some(told) = self.paused(who, now) {
            return Err(told);
        }
        if needs.is_first() && self.refusals.had_first_cards(who, now.tick) {
            return Err(Told::TooManyFirstCards);
        }
        Ok(Before::Card(needs))
    }

    /// The client asks for an app with `words`.
    fn access(
        &mut self,
        request: &Request<'_>,
        against: &Against,
        (words, folded): (&str, &str),
        matches: &[&App],
        now: Now,
    ) -> Result<Before, Told> {
        let long = [words, folded].iter().any(|text| text.chars().count() > WORDS_MOST);
        if long || folded.trim().is_empty() {
            let why = format!("Name an app, or a kind of app, in at most {WORDS_MOST} characters.");
            return Err(Told::Arguments(why));
        }
        if self.noes.cover(against, &Covers::Words { words: folded.to_owned() }) {
            return Err(Told::Declined);
        }
        let apps = self.clients.get(&request.who.identity).map_or(&[][..], |access| &access.apps);
        let has = apps.iter().find(|granted| {
            let app = matches.iter().find(|app| app.key == granted.app);
            app.is_some_and(|app| granted.holds(app, request.own))
        });
        if let Some(has) = has {
            return Ok(Before::Has(has.app.clone()));
        }
        let (kept, asked): (Vec<&App>, Vec<&App>) = matches
            .iter()
            .partition(|app| self.noes.cover(against, &Covers::App { app: app.key.clone() }));
        let needs = if asked.is_empty() {
            let kept = kept.iter().take(consent::APPS_MOST).map(|app| app.name.clone());
            Needs::NoMatch { kept: kept.collect() }
        } else {
            let asked = asked.iter().take(consent::APPS_MOST);
            Needs::Grant { apps: asked.map(|app| offer(apps, app, request.own, now)).collect() }
        };
        self.card(request.who, needs, now)
    }

    /// The client calls `action` of `app`.
    fn call(
        &mut self,
        request: &Request<'_>,
        against: &Against,
        (app, action): (&App, &Action),
        carries: &Carries,
        keeps: Keeps<'_>,
        now: Now,
    ) -> Result<Before, Told> {
        let who = request.who;
        let Some(access) = self.clients.get_mut(&who.identity) else {
            return Err(Told::NoSuchAction);
        };
        let Some(granted) = access.app(&app.key).filter(|_| action.scriptable) else {
            return Err(Told::NoSuchAction);
        };
        if !granted.holds(app, request.own) {
            // The person said it of the app to another process with the same
            // owner.
            if self.noes.cover(against, &Covers::App { app: app.key.clone() }) {
                access.apps.retain(|granted| granted.app != app.key);
                self.unsaved |= who.identity.lasts();
                return Err(Told::NotAllowed);
            }
            let apps = vec![offer(&access.apps, app, request.own, now)];
            return self.card(who, Needs::Grant { apps }, now);
        }
        let covers = Covers::Action { app: app.key.clone(), action: action.id.0.clone() };
        if self.noes.cover(against, &covers) {
            return Err(Told::NotAllowed);
        }
        let when = (now, request.number);
        let asked = match goes(access, app, action, carries, keeps, self.asks_each, when) {
            Ok(()) => {
                if let Some(granted) = access.app(&app.key) {
                    granted.used = now.wall;
                }
                return Ok(Before::Go);
            }
            Err(asked) => asked,
        };
        self.card(who, Needs::Call(asked), now)
    }

    /// The card that asks `needs` goes to the person now. A client's next
    /// request that needs one waits until it is answered, and is then asked
    /// about again.
    pub fn asked(&mut self, who: &Named, needs: &Needs, now: Now) {
        if needs.is_first() {
            self.refusals.first_card(who, now.tick);
        }
    }

    /// The person answered the card that asked `needs` for `request`, with
    /// `choice` for the place of the app they chose.
    ///
    /// # Errors
    ///
    /// What the client is told when it was no yes. [`Answer::AskManager`]
    /// has whoever asks file the ask too.
    pub fn answered(
        &mut self,
        request: &Request<'_>,
        needs: &Needs,
        answer: Answer,
        choice: u32,
        now: Now,
    ) -> Result<Then, Told> {
        let who = request.who;
        // A yes the card did not offer is none.
        let yes = matches!(answer, Answer::Allowed | Answer::Relaxed | Answer::Always);
        let answer = if yes && !needs.has_a_yes(choice) { Answer::Refused } else { answer };
        let then = match (self.counted(who, answer, now), needs.is_kept(answer)) {
            (None, _) => self.allow(request, needs, answer, choice, now),
            (Some(_), Some(why)) => {
                self.keep_no(request, needs, why, now);
                Err(Told::NotAllowed)
            }
            (Some(told), None) => Err(told),
        };
        then.map_err(|told| request.asks.hears(told))
    }

    /// The person answered `answer` to some card of `who`'s. This counts
    /// it, and says what the client is told when it was no yes. For a card
    /// that [`Grants::before`] did not call for, such as one for an address
    /// or for a command that someone else set, this is all there is to do.
    pub fn counted(&mut self, who: &Named, answer: Answer, now: Now) -> Option<Told> {
        let told = match answer {
            Answer::Allowed | Answer::Relaxed | Answer::Always => {
                self.refusals.allowed(who);
                return None;
            }
            // The person did not see these, so they refused nothing.
            Answer::Waited => return Some(Told::NotAnswered),
            Answer::Away => return Some(Told::Away),
            // The system refused, and no card showed. A client that asks on
            // tries which windows or apps there are, of which it is to hear
            // only what the person lets it.
            Answer::NotAllowed => Told::TheSystemDoesNot,
            Answer::Refused | Answer::Closed => Told::Declined,
            Answer::Unanswered => Told::NotAnswered,
            Answer::Never | Answer::AskManager => Told::NotAllowed,
        };
        self.refusals.refused(who, now.tick);
        Some(told)
    }

    /// Whether the person chose that the pages `who` never have `app` run
    /// `action` again.
    pub fn keeps_from(&self, who: &Named, app: &AppKey, action: &str) -> bool {
        let covers = Covers::Action { app: app.clone(), action: action.to_owned() };
        self.noes.cover(&Against::of(who), &covers)
    }

    /// The person chose just that.
    pub fn keep_from(&mut self, who: &Named, app: &App, action: &str, now: Now) {
        self.noes.keep(No {
            against: Against::of(who),
            covers: Covers::Action { app: app.key.clone(), action: action.to_owned() },
            why: Why::Person,
            client: who.name.clone(),
            app: app.name.clone(),
            at: now.wall,
        });
        self.unsaved = true;
    }

    /// What `who` is told in place of a card while it or its owner is
    /// paused.
    pub fn paused(&self, who: &Named, now: Now) -> Option<Told> {
        self.refusals.paused(who, now.tick)
    }

    /// Why no card may ask for `who` to reach an app's data from outside the
    /// app, if so. Each such card is a first one, as nothing the client was
    /// allowed before bears on it, but for one kept no: a client that is
    /// refused every app for good asks for none's data either.
    pub fn withholds_data(&self, who: &Named, now: Now) -> Option<Told> {
        if self.noes.cover(&Against::of(who), &Covers::Everything) {
            return Some(Told::NotAllowed);
        }
        let many = || self.refusals.had_first_cards(who, now.tick);
        self.paused(who, now).or_else(|| many().then_some(Told::TooManyFirstCards))
    }

    /// The card that asks that goes to the person now.
    pub fn asked_for_data(&mut self, who: &Named, now: Now) {
        self.refusals.first_card(who, now.tick);
    }

    /// The person said yes.
    fn allow(
        &mut self,
        request: &Request<'_>,
        needs: &Needs,
        answer: Answer,
        choice: u32,
        now: Now,
    ) -> Result<Then, Told> {
        let who = request.who;
        // The person may have taken any of it back while the card showed.
        if !self.lets_in(who) {
            return Err(Told::TakenBack);
        }
        if let Needs::Use { .. } = needs {
            self.make_room(&who.identity);
            let access = self.clients.entry(who.identity.clone()).or_default();
            access.name.clone_from(&who.name);
            access.remote = !who.local;
            access.uses_apps = Some(now.wall);
            access.called = now.wall;
            self.unsaved |= who.identity.lasts();
            return Ok(Then::Again);
        }
        let access = self.clients.get_mut(&who.identity);
        let access = access.filter(|access| access.uses_apps.is_some()).ok_or(Told::TakenBack)?;
        self.unsaved |= who.identity.lasts();
        let last_read = access.last_read;
        if matches!(needs, Needs::Call(asked) if asked.often) {
            access.changes_are_meant();
        }
        match (needs, &request.asks) {
            (Needs::Grant { apps }, asks) => {
                let offered = usize::try_from(choice).ok().and_then(|at| apps.get(at));
                let offered = offered.ok_or(Told::Declined)?;
                access.grant(offered.grant.clone());
                Ok(match asks {
                    Asks::Access { .. } => Then::Has(offered.app.clone()),
                    Asks::Call { .. } => Then::Again,
                })
            }
            (Needs::Call(asked), Asks::Call { app, action, keeps, .. }) => {
                let granted = access.app(&app.key).ok_or(Told::TakenBack)?;
                if asked.terms != terms(app, action) || !granted.holds(app, request.own) {
                    // An update came while the card showed.
                    return Ok(Then::Again);
                }
                granted.used = now.wall;
                if !asked.added.is_empty() {
                    granted.tells(app, &asked.added);
                }
                if answer == Answer::Relaxed && asked.relaxes {
                    granted.relax(Relaxed {
                        action: action.id.0.clone(),
                        resource: keeps.resource(),
                        conversation: keeps.conversation(),
                        terms: asked.terms.clone(),
                        at: now.wall,
                        tick: now.tick,
                        read_since: last_read != asked.last_read,
                    });
                }
                Ok(Then::Run)
            }
            _ => Err(Told::Declined),
        }
    }

    /// Lets the client go that called longest ago, if there are too many
    /// that end with their process.
    fn make_room(&mut self, coming: &Identity) {
        let running = || self.clients.iter().filter(|(client, _)| !client.lasts());
        if coming.lasts() || self.clients.contains_key(coming) || running().count() < RUNNING_MOST {
            return;
        }
        let oldest = running().min_by_key(|(_, access)| access.called);
        if let Some(oldest) = oldest.map(|(client, _)| client.clone()) {
            self.clients.remove(&oldest);
        }
    }

    /// Keeps the no that the person gave to `needs`.
    fn keep_no(&mut self, request: &Request<'_>, needs: &Needs, why: Why, now: Now) {
        let who = request.who;
        let against = Against::of(who);
        let no = |covers, app: &str| No {
            against: against.clone(),
            covers,
            why,
            client: who.name.clone(),
            app: app.to_owned(),
            at: now.wall,
        };
        if let (Needs::Grant { .. } | Needs::NoMatch { .. }, Asks::Access { folded, .. }) =
            (needs, &request.asks)
        {
            self.noes.keep(no(Covers::Words { words: (*folded).to_owned() }, ""));
        }
        match (needs, &request.asks) {
            (Needs::Use { .. }, _) => {
                self.noes.keep(no(Covers::Everything, ""));
                // It was let use them before the account had its rule.
                if let Some(access) = self.clients.get_mut(&who.identity) {
                    access.take_back();
                }
            }
            (Needs::Grant { apps }, _) => {
                for offered in apps {
                    let covers = Covers::App { app: offered.app.clone() };
                    self.noes.keep(no(covers, &offered.grant.name));
                    // It had the app until it lapsed, or an update let the
                    // app send more.
                    if let Some(access) = self.clients.get_mut(&who.identity) {
                        access.apps.retain(|granted| granted.app != offered.app);
                    }
                }
            }
            (Needs::Call(_), Asks::Call { app, action, .. }) => {
                let action = action.id.0.clone();
                if let Some(granted) =
                    self.clients.get_mut(&who.identity).and_then(|access| access.app(&app.key))
                {
                    granted.relaxed.retain(|relaxed| relaxed.action != action);
                }
                self.noes.keep(no(Covers::Action { app: app.key.clone(), action }, &app.name));
            }
            (Needs::NoMatch { .. } | Needs::Call(_), _) => {}
        }
        self.unsaved = true;
    }

    /// `app` gave `who` something: what a query, a resource or a command
    /// answered, a prompt, a completion, the names of its documents and
    /// windows in a list, a name in an error, or its actions as `apps`
    /// tells them. Only the service's own words are no read.
    pub fn read(&mut self, who: &Identity, app: &App, now: Now) {
        self.reads += 1;
        if let Some(access) = self.clients.get_mut(who) {
            self.unsaved |= access.read(app, self.reads, now) && who.lasts();
        }
    }

    /// How many times clients read, all of them together: a card that may
    /// be answered for good is made with it ([`Grants::allow_always`]).
    pub fn reads(&self) -> u64 {
        self.reads
    }

    /// The apps `who` may use, in the order they were granted. One whose
    /// grant is to be asked for again is among them: the next call of it
    /// asks. Until then lists tell the client what the app offers, and
    /// nothing of what is in it ([`Grants::holds`]).
    pub fn granted(&self, who: &Named) -> Vec<AppKey> {
        if !self.lets_in(who) || self.noes.cover(&Against::of(who), &Covers::Everything) {
            return Vec::new();
        }
        let access = self.clients.get(&who.identity);
        let apps = access.into_iter().flat_map(|access| &access.apps);
        apps.map(|granted| granted.app.clone()).collect()
    }

    /// Whether the grant of `app` to `who` holds, so that a call would not
    /// ask for it again. `own` is the client's own app, if it is one.
    pub fn holds(&self, who: &Named, own: Option<&App>, app: &App, now: Now) -> bool {
        self.clients.get(&who.identity).is_some_and(|access| {
            let granted = access.apps.iter().find(|granted| granted.app == app.key);
            !(who.identity.lasts() && access.is_over(now))
                && granted.is_some_and(|granted| granted.holds(app, own))
        })
    }

    /// Whether the person always says yes to the card about `left`. It
    /// ends with the client's grant, and once the client reads anything, and
    /// counts for nothing while each change is asked about.
    pub fn always(&mut self, left: &Left<'_>, now: Now) -> bool {
        if self.asks_each {
            return false;
        }
        let Some(access) = self.clients.get_mut(left.who) else { return false };
        if left.who.lasts() {
            self.unsaved |= access.lapses(now);
        } else if matches!(left.who, Identity::Typed { .. }) {
            access.expire(now);
        }
        let terms = terms(left.app, left.action);
        let granted = access.app(&left.app.key);
        let always = granted
            .is_some_and(|granted| granted.always(&left.action.id.0, left.sends, &terms, now));
        self.unsaved |= always && left.who.lasts();
        always
    }

    /// The person chose always on the card about `left`, which was made
    /// when clients had read `reads` times ([`Grants::reads`]). Returns
    /// whether that is kept: only for what sends data out, never for the
    /// camera and what else is asked about each time, and not if the client
    /// read while the card showed.
    pub fn allow_always(&mut self, left: &Left<'_>, reads: u64, now: Now) -> bool {
        let access = self.clients.get_mut(left.who).filter(|access| access.last_read <= reads);
        let granted = access.and_then(|access| access.app(&left.app.key));
        let Some(granted) = granted.filter(|_| SENDING.contains(&left.sends)) else {
            return false;
        };
        granted.allow_always(Always {
            action: left.action.id.0.clone(),
            sends: left.sends.to_owned(),
            terms: terms(left.app, left.action),
            at: now.wall,
            tick: now.tick,
            used: now.wall,
        });
        self.unsaved |= left.who.lasts();
        true
    }

    /// The desktop said what the account's managers allow.
    pub fn ruled(&mut self, rule: Rule, now: Now) {
        self.rule = Some((rule, now.tick));
    }

    /// Against whom a no is kept because the person asked a manager to let
    /// `who` in, if one is.
    pub fn asked_manager(&self, who: &Named) -> Option<Against> {
        let against = Against::of(who);
        let asked = |no: &No| no.against == against && no.why == Why::Asked;
        self.noes.0.iter().any(asked).then_some(against)
    }

    /// A manager said yes to the client that a no is kept against because
    /// the person asked them. The next call shows the usual first card, so
    /// the person still decides.
    pub fn manager_allowed(&mut self, against: &Against) {
        self.noes.0.retain(|no| no.against != *against || no.why != Why::Asked);
        self.managed.retain(|managed| managed != against);
        keep(&mut self.managed, against.clone(), MANAGED_MOST);
        self.unsaved = true;
    }

    /// Whether clients outside the desktop's login session may ask.
    pub fn remotes_allowed(&self) -> bool {
        self.remotes
    }

    /// The person turned clients outside the desktop's login session on or
    /// off. Off takes back what those that run may do.
    pub fn allow_remotes(&mut self, allowed: bool) {
        self.unsaved |= self.remotes != allowed;
        self.remotes = allowed;
        if !allowed {
            self.clients.retain(|_, access| !access.remote);
        }
    }

    /// consoled's prompt for an administrator's rights named `who` as what
    /// had `app` ask, so its next change there is asked about again.
    /// Returns whether anything was relaxed.
    pub fn elevated(&mut self, who: &Identity, app: &AppKey) -> bool {
        let granted = self.clients.get_mut(who).and_then(|access| access.app(app));
        let had = granted.is_some_and(Granted::unrelax);
        self.unsaved |= had && who.lasts();
        had
    }

    /// The session was locked, which ends what the person typing relaxed.
    pub fn locked(&mut self) {
        for (client, access) in &mut self.clients {
            if matches!(client, Identity::Typed { .. }) {
                access.unrelax();
            }
        }
    }

    /// The conversation `conversation` ended, and with it what holds in it
    /// alone. The client may have others.
    pub fn conversation_ended(&mut self, conversation: Conn) {
        self.clients.values_mut().for_each(|access| access.conversation_ended(conversation));
    }

    /// The process `process` ended, and with it each client that is it.
    pub fn ended(&mut self, process: u64) {
        self.clients.retain(|client, _| client.ends_with() != Some(process));
        self.managed.retain(|against| *against != Against::Shell { shell: process });
        self.noes.ended(process);
        self.refusals.ended(process);
    }

    /// Every app that something is kept about: what it is let do as a
    /// client, what clients are let do in it, or a no.
    pub fn apps(&self) -> BTreeSet<AppKey> {
        let clients = self.clients.iter().flat_map(|(client, access)| {
            let own = match client {
                Identity::App(app) | Identity::Plugin { app, .. } | Identity::Page { app, .. } => {
                    Some(app)
                }
                Identity::Typed { .. } | Identity::Process { .. } | Identity::Boxed(_) => None,
            };
            own.into_iter().chain(access.apps.iter().map(|granted| &granted.app))
        });
        let refused = self.managed.iter().filter_map(Against::app);
        clients.chain(self.noes.apps()).chain(refused).cloned().collect()
    }

    /// `app` was removed, or another app has its ID now, signed with
    /// another key. What it was let do goes, and what others were let do
    /// in it.
    pub fn removed(&mut self, app: &AppKey) {
        self.clients.retain(|client, _| !is_of(client, app));
        for access in self.clients.values_mut() {
            access.apps.retain(|granted| granted.app != *app);
        }
        self.noes.removed(app);
        self.managed.retain(|against| !against.is_of(app));
        self.unsaved = true;
    }
}

impl Keeps<'_> {
    fn resource(self) -> Option<String> {
        match self {
            Keeps::Once | Keeps::InConversation { .. } => None,
            Keeps::AsItChanges { resource } => Some(resource.to_owned()),
        }
    }

    fn conversation(self) -> Option<Conn> {
        match self {
            Keeps::InConversation { conversation } => conversation,
            Keeps::Once | Keeps::AsItChanges { .. } => None,
        }
    }
}

/// What a card offers of `app`, of which `apps` may have an older grant.
fn offer(apps: &[Granted], app: &App, own: Option<&App>, now: Now) -> Offered {
    let had = apps.iter().find(|granted| granted.app == app.key);
    Offered {
        app: app.key.clone(),
        added: had.map_or_default(|granted| granted.added(app)),
        grant: Granted::new(app, own, now),
    }
}

/// Whether a call of `action` of `app`, which the client may use, goes with
/// no card, and what a card would ask. With `asks_each` no change does.
fn goes(
    access: &mut Access,
    app: &App,
    action: &Action,
    carries: &Carries,
    keeps: Keeps<'_>,
    asks_each: bool,
    (now, number): (Now, u64),
) -> Result<(), Asked> {
    let sends_out = app.actions.sends_out;
    let has_read = !access.reads.is_empty();
    let class = action.class_at(risk(app, action));
    let is_over = keeps == Keeps::InConversation { conversation: None };
    let relaxes =
        class != Class::AlwaysAsked && !is_over && !(asks_each && class == Class::Changes);
    let asks = match class {
        // What reads or shows needs no card, unless the ID it names is one
        // the client made up or changed, in an app that could send it on.
        Class::Looks => {
            let vouched = action.local && app.from != From::Other;
            sends_out && carries.data && has_read && !vouched
        }
        Class::Reads | Class::Changes | Class::AlwaysAsked | Class::NeverOffered => true,
    };
    if !asks {
        return Ok(());
    }
    let terms = terms(app, action);
    let mut may_carry = carries.data;
    let mut often = false;
    if relaxes {
        let (resource, conversation) = (keeps.resource(), keeps.conversation());
        let relaxed = access.app(&app.key).and_then(|granted| {
            granted.relaxed.iter().find(|relaxed| {
                relaxed.action == action.id.0
                    && relaxed.resource == resource
                    && relaxed.conversation == conversation
                    && relaxed.terms == terms
            })
        });
        let goes = match relaxed.map(|relaxed| relaxed.read_since) {
            None => false,
            Some(_) if !sends_out => true,
            Some(read_since) if carries.data => !read_since,
            // One too many a minute is asked about as one that carries.
            Some(_) => {
                may_carry = has_read && !access.goes_quietly(now.tick, number);
                !may_carry
            }
        };
        if goes {
            // Nobody looks at each change of a client that was let go on.
            often = class == Class::Changes && !access.changes_on(now.tick, number);
            if !often {
                return Ok(());
            }
        }
    }
    let mut notes = carries.notes.clone();
    if sends_out && may_carry {
        notes.extend(access.read_from(now));
    }
    let last_read = access.last_read;
    let added = access.app(&app.key).map_or_default(|granted| granted.added(app));
    let reads = action.kind == ActionKind::Query;
    let briefly = matches!(keeps, Keeps::InConversation { .. });
    Err(Asked { reads, relaxes, notes, added, terms, often, briefly, last_read })
}

/// What a client's call of `action` can do. A document's query reads what
/// the person has open, whatever the app says of it.
fn risk(app: &App, action: &Action) -> Risk {
    let risk = app.risk(action);
    if action.owner == ActionOwner::Document && action.kind == ActionKind::Query {
        risk.at_least(Risk::Sensitive)
    } else {
        risk
    }
}

/// What `action` is, as far as the person's answer is about it: an update
/// that changes any of it asks again.
fn terms(app: &App, action: &Action) -> Digest {
    let mut uses: Vec<&str> = action.uses.iter().map(|used| used.0.as_str()).collect();
    uses.sort_unstable();
    let description = action.description.as_ref().map_or("", |description| &description.0);
    let mut hash = Sha256::new();
    for part in [
        action.id.0.as_str(),
        risk(app, action).word(),
        &uses.join(" "),
        if action.always_ask { "always" } else { "" },
        description,
        &action.input_schema.json().to_string(),
    ] {
        // Each goes in with its length, so no two run together into what
        // another action has.
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    Digest::of(hash)
}

/// Whether `client` is the app `app`, or code that it runs.
pub(crate) fn is_of(client: &Identity, app: &AppKey) -> bool {
    match client {
        Identity::App(of) | Identity::Plugin { app: of, .. } | Identity::Page { app: of, .. } => {
            of == app
        }
        Identity::Typed { .. } | Identity::Process { .. } | Identity::Boxed(_) => false,
    }
}

/// Puts `one` at the end of `list`, and lets the first go of more than
/// `most`.
fn keep<T>(list: &mut Vec<T>, one: T, most: usize) {
    if list.len() >= most {
        list.remove(0);
    }
    list.push(one);
}
