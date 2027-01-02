// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work held until the person answers a card (sections 8.4, 9.1 and 43.4 of
//! the design): a command that a client's chain reached and that is
//! stricter than the one the client called, an address its chain would
//! open, and work of the app's own that would send out what a client left.
//! actionsd(8) shows the card; what it is to be told waits here until the
//! connection takes it (`telling.rs`).
//!
//! Work is held where it would run, once nothing else refuses it, so the
//! person is asked only about what can run. A yes sends it through the same
//! checks again, in the batch that then runs it: it counts for what the card
//! said, and when that is no longer what would happen, a card with the new
//! words takes the place of the first. A no fails the chain. Whoever in the
//! app sent the command hears the words of any refusal of the kind, and the
//! client whose call it was why.
//!
//! What a client's call holds ends with the connection that the call came
//! over, for on another its number and its client's are others'. The app's
//! own work waits for the next one, and is asked about again.
//!
//! What a chain does stays in its order: the commands it sends while one of
//! its commands or addresses is held wait behind it, but for reports of what
//! happened already, and the undo step they are part of stays open for them.
//! A task whose use of an identifier is held waits itself, and the rest of
//! its chain goes on, as it does while the task works.

mod telling;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use dukui_actions_protocol::{ASKS_MOST, Answer, AskNumber, CallNumber, Client, Digest, VERSION};

use super::marks::Found;
use super::{Queued, Runtime, drop_unrun};
#[cfg(any(test, feature = "testing"))]
use crate::chain::ConsentRequest;
use crate::chain::{self, Chain, ChainAge, ClientCall, Mark, Refusal, WorkOf};
#[cfg(any(test, feature = "testing"))]
use crate::command::Attributes;
use crate::command::uses;
use crate::ids::{Address, StepId};
use crate::task::tasks;
use crate::{Origin, Text, Url, log};

/// How many commands of one chain wait behind what it holds: more than a
/// client's call or a timer sets going, so past it the chain sends without
/// end, and fails.
const WAITING_MOST: usize = 1000;

/// How many pieces of work wait for one card about marks: a timer that asks
/// each second for as long as a card may wait in the queue has fewer. Past
/// it the next is refused.
const SHARING_MOST: usize = 1000;

/// How many cards the work of one client's call waits for: more than a
/// person answers for one call, and few enough that a call whose stream
/// asks without end leaves room for the others.
const CALL_CARDS_MOST: usize = 4;

/// How many of the [`ASKS_MOST`] cards the calls of clients never take, so
/// that the app's own work can be asked about however much they hold.
const OWN_CARDS: usize = 8;

/// How many marks the person ended are kept until the service hears that
/// they are gone: as many as it knows of one app.
const ENDED_MOST: usize = 10_000;

/// How many of a card's marks a line of the log names.
const LOGGED_MOST: usize = 4;

/// What is held for the person, and what the service was told.
#[derive(Default)]
pub(super) struct Asking {
    /// The cards that are not answered, the oldest first: at most
    /// [`ASKS_MOST`].
    cards: Vec<Card>,
    /// Those the person answered, for the next batch: as many as were
    /// asked for at most.
    answered: Vec<(Card, Answer)>,
    /// What waits behind the held work of each chain that has some.
    behind: BTreeMap<ChainAge, Behind>,
    /// The number of the last card that was asked for.
    last: AskNumber,
    /// The cards that were asked for and whose work was given up since: as
    /// many as were asked for at most.
    withdrawn: Vec<AskNumber>,
    /// The marks the service was told of, each with the name of its item as
    /// it was told.
    told: BTreeMap<u64, String>,
    /// The marks the person ended, which the service is to hear are gone:
    /// at most [`ENDED_MOST`].
    ended: BTreeSet<u64>,
    /// The marks on the app's state may be others than the service was told
    /// of.
    marks_changed: bool,
    /// The marks of a window changed with no command, and the window is to
    /// be saved.
    unsaved: bool,
    /// The app quits: nothing is asked any more.
    over: bool,
    /// The app's name, as the person knows it.
    app_name: String,
    /// The version of the protocol that the service said it speaks. Nothing
    /// that an older one does not have is said before that: it is all about
    /// the calls of clients, which the service begins.
    version: Option<u32>,
    /// How many connections to the service are over, which numbers the one
    /// there is, or the next.
    connection: u64,
    /// The marks on windows of the last run that are not open, as an app
    /// that was started for a client opens none. They stand in a file, so
    /// one that the person ends stays until the window is open.
    saved: Vec<Mark>,
    #[cfg(any(test, feature = "testing"))]
    at_once: AtOnce,
    #[cfg(test)]
    words: Option<Words>,
}

/// Work that waits for one answer, and what the person is asked.
struct Card {
    /// Its number, once the service was asked for it.
    number: Option<AskNumber>,
    /// The card it takes the place of, which got a yes to other words.
    follows: Option<AskNumber>,
    about: About,
    /// More than one only for a card about marks.
    works: Vec<Work>,
}

/// Whose chain a card is asked for that is not the app's own.
#[derive(Clone, Debug)]
enum Whose {
    /// That of a client's call.
    Call(ClientCall),
    /// That of a page of `site`, which began with the command `began`.
    Page { site: String, began: &'static str },
}

impl Whose {
    fn call(&self) -> Option<&ClientCall> {
        match self {
            Whose::Call(call) => Some(call),
            Whose::Page { .. } => None,
        }
    }

    /// Whether both are of the one call or the one site, whose cards count
    /// together.
    fn is_same(&self, other: &Whose) -> bool {
        match (self, other) {
            (Whose::Call(call), Whose::Call(other)) => call == other,
            (Whose::Page { site, .. }, Whose::Page { site: other, .. }) => site == other,
            (Whose::Call(_), Whose::Page { .. }) | (Whose::Page { .. }, Whose::Call(_)) => false,
        }
    }
}

/// For the log.
impl std::fmt::Display for Whose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Whose::Call(call) => write!(f, "a call of {:?}", call.client.name),
            Whose::Page { site, .. } => write!(f, "a page of {site}"),
        }
    }
}

/// What a card asks about.
enum About {
    /// A command that a client's or a page's chain reached, or that a page
    /// sent itself.
    Command { whose: Whose, action: &'static str, refusal: Refusal },
    /// An address that such a chain would open.
    Link { whose: Whose, address: String },
    /// The use of `identifier` by `command` or its work, in a chain of the
    /// app's own that these marks hold back: to open `address`, if it is
    /// that.
    Marked {
        identifier: &'static str,
        command: &'static str,
        address: Option<String>,
        met: Vec<Found>,
    },
}

/// What waits for the answer to a card.
enum Work {
    Command(Box<Queued>),
    Link(Link),
    /// What a task's work asks for, which waits for the word.
    Use(tasks::Ask),
}

/// An address that `to` asked to open, by the work of a command of `chain`.
pub(super) struct Link {
    pub(super) to: Address,
    pub(super) chain: Arc<Chain>,
    pub(super) work: WorkOf,
    pub(super) url: Url,
    /// Whether the person followed it in a web page, so that no card asks
    /// them whether the page may open it.
    pub(super) followed: bool,
    /// The marks the person allowed for it, on the cards before, by their
    /// numbers.
    pub(super) allowed: Vec<u64>,
}

/// What became of an address that a command asked to open.
pub(super) enum Opening {
    Goes,
    /// It does not open, and why.
    Refused(Text),
    /// The person is asked first.
    Waits,
}

/// What waits behind the work that a chain holds, in the order it came.
struct Behind {
    /// How many of its commands and addresses wait for an answer.
    held: usize,
    /// At most [`WAITING_MOST`], and the answers of commands that ran.
    waiting: Vec<Waiting>,
}

enum Waiting {
    Command(Box<Queued>),
    /// Tells who sent a command that opens an address how it ended.
    Answer(StepId, Tell),
}

/// Makes the command that tells whoever sent a command how it ended, or why
/// the address it was to open did not.
pub(super) type Tell = Box<dyn FnOnce(Option<Text>) -> Queued>;

/// The person's yes to a card, as the work it was asked for has it.
#[derive(Clone)]
pub(super) struct Yes {
    ask: AskNumber,
    /// What the card said.
    to: Digest,
    /// The identifier a card about marks was for.
    identifier: Option<&'static str>,
}

/// What becomes of a command that is about to run.
pub(super) enum Cleared {
    Runs(Queued),
    Refused(Queued, Refusal),
    /// The person is asked first.
    Waits,
}

/// Whether work may go on.
enum Pass {
    Go,
    No(Refusal),
    /// The person is to be asked, on a card in place of one that got a yes
    /// to other words, if any.
    Ask(About, Option<AskNumber>),
}

impl Asking {
    /// What the service was told of marks is out of date.
    pub(super) fn marks_changed(&mut self) {
        self.marks_changed = true;
    }

    /// Nobody waits for `card` any more. The marks it named that are on
    /// nothing else are over with it.
    fn names_no_more(&mut self, card: &Card) {
        self.marks_changed |= !card.about.met().is_empty();
    }

    /// The most commands that wait behind a chain's held work.
    #[cfg(test)]
    pub(super) const WAITING_MOST: usize = WAITING_MOST;

    #[cfg(test)]
    pub(super) const SHARING_MOST: usize = SHARING_MOST;

    #[cfg(test)]
    pub(super) const CALL_CARDS_MOST: usize = CALL_CARDS_MOST;

    #[cfg(test)]
    pub(super) const OWN_CARDS: usize = OWN_CARDS;

    /// Whether a card can be asked for at all: not in a test that answers at
    /// once.
    #[cfg_attr(
        not(any(test, feature = "testing")),
        expect(clippy::unused_self, reason = "a test alone answers at once")
    )]
    fn asks(&self) -> bool {
        #[cfg(any(test, feature = "testing"))]
        let at_once = self.at_once.0.is_some();
        #[cfg(not(any(test, feature = "testing")))]
        let at_once = false;
        !at_once
    }

    /// Whether another piece of work may wait for a card about `about`.
    fn has_room(&self, about: &About) -> bool {
        if self.over {
            return false;
        }
        if let Some(card) = self.cards.iter().find(|card| card.about.is_same(about)) {
            return card.works.len() < SHARING_MOST;
        }
        let others = || self.cards.iter().filter_map(|card| card.about.whose());
        self.cards.len() < ASKS_MOST
            && about.whose().is_none_or(|whose| {
                others().count() < ASKS_MOST - OWN_CARDS
                    && others().filter(|other| other.is_same(whose)).count() < CALL_CARDS_MOST
            })
    }

    /// Every piece of work that waits for an answer, or for the batch that
    /// goes on from one.
    fn works(&self) -> impl Iterator<Item = &Work> {
        let answered = self.answered.iter().map(|(card, _)| card);
        self.cards.iter().chain(answered).flat_map(|card| &card.works)
    }
}

impl About {
    /// Whether one answer is the answer to both: the app's own work that
    /// wants the same through the same command, held by the same marks.
    fn is_same(&self, other: &About) -> bool {
        let wants = |about: &About| match about {
            About::Marked { identifier, command, address, met } => {
                let marks: BTreeSet<_> = met.iter().map(|found| found.mark.known_by()).collect();
                Some((*identifier, *command, address.clone(), marks))
            }
            About::Command { .. } | About::Link { .. } => None,
        };
        wants(self).is_some_and(|wanted| wants(other) == Some(wanted))
    }

    /// Whose chain it is about, for one that is not the app's own.
    fn whose(&self) -> Option<&Whose> {
        match self {
            About::Command { whose, .. } | About::Link { whose, .. } => Some(whose),
            About::Marked { .. } => None,
        }
    }

    /// The refusal that whoever waits hears when the answer is no.
    fn refusal(&self) -> Refusal {
        match self {
            About::Command { refusal, .. } => *refusal,
            About::Link { .. } => Refusal::Marked(uses::LINK_OPEN),
            About::Marked { identifier, .. } => Refusal::Marked(identifier),
        }
    }

    /// The marks it names.
    fn met(&self) -> &[Found] {
        match self {
            About::Marked { met, .. } => met,
            About::Command { .. } | About::Link { .. } => &[],
        }
    }
}

/// For the log.
impl std::fmt::Display for About {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            About::Command { whose, action, .. } => write!(f, "{action}, which {whose} reached"),
            About::Link { whose, .. } => write!(f, "a link that {whose} would open"),
            About::Marked { identifier, command, met, .. } => {
                write!(f, "{identifier} for {command} after {} mark(s)", met.len())?;
                let mut before = " of";
                for Found { mark, .. } in met.iter().take(LOGGED_MOST) {
                    let Mark { origin, first, command, at, .. } = mark;
                    write!(f, "{before} {origin:?} by {first} through {command} at {at:?}")?;
                    before = ",";
                }
                Ok(())
            }
        }
    }
}

impl Work {
    /// The chain whose commands wait behind it.
    fn holds(&self) -> Option<&Arc<Chain>> {
        match self {
            Work::Command(item) => Some(&item.chain),
            Work::Link(link) => Some(&link.chain),
            Work::Use(_) => None,
        }
    }
}

impl Runtime {
    /// Whether something waits that only the service can bring on, so the
    /// app asks for a connection when it has none.
    pub(crate) fn needs_service(&self) -> bool {
        !self.asking.cards.is_empty()
    }

    /// The person answered the card `ask`, or the service for them. The next
    /// batch goes on from it. An answer to a card that was withdrawn, or
    /// that was never asked for, is passed over.
    pub(crate) fn card_answered(&mut self, ask: AskNumber, answer: Answer) {
        let asking = &mut self.asking;
        match asking.cards.iter().position(|card| card.number == Some(ask)) {
            Some(at) => {
                let card = asking.cards.remove(at);
                self.note_card(at, &answer);
                self.asking.answered.push((card, answer));
            }
            None => log::debug(format_args!("the answer to the card {ask} comes too late")),
        }
    }

    /// The person answered the `at`th of the cards that wait, in a recording
    /// that is played.
    pub(super) fn play_card(&mut self, at: usize, answer: &Answer) {
        let asking = &mut self.asking;
        if at < asking.cards.len() {
            asking.answered.push((asking.cards.remove(at), answer.clone()));
        }
    }

    /// The call `call` of `client`, which came over the connection there is.
    pub(crate) fn client_call(&self, client: Client, call: CallNumber) -> ClientCall {
        let connection = self.asking.connection;
        ClientCall { client, call, connection, may_act: None, administered: None }
    }

    /// Whether work of the client's call or of the page's that began `chain`
    /// waits for a card's answer.
    pub(crate) fn holds_work_of(&self, chain: &Chain) -> bool {
        self.asking.works().filter_map(Work::holds).any(|held| match chain.call() {
            Some(call) => held.call() == Some(call),
            None => held.age() == chain.age(),
        })
    }

    /// The person took the app back from the client that left `marks`: they
    /// end, and with them whatever waits for a card that names one. A card
    /// about what that client left is no longer one to answer with a yes.
    pub(crate) fn end_marks(&mut self, marks: &[u64]) {
        if marks.is_empty() {
            return;
        }
        self.drop_marks(marks);
        let asking = &mut self.asking;
        let room = ENDED_MOST.saturating_sub(asking.ended.len());
        // One on a window that is not open is in its file still.
        let is_saved =
            |number: &&u64| asking.saved.iter().any(|mark| mark.known_by() == Some(**number));
        asking.ended.extend(marks.iter().filter(|number| !is_saved(number)).take(room));
        asking.marks_changed = true;
        asking.unsaved = true;
        let names_ended =
            |card: &mut Card| card.about.met().iter().any(|found| found.mark.has_ended());
        for card in asking.cards.extract_if(.., names_ended) {
            asking.withdrawn.extend(card.number);
            asking.answered.push((card, no("the client that left the marks lost the app")));
        }
    }

    /// The service there is speaks `version` of the protocol.
    pub(crate) fn service_speaks(&mut self, version: u32) {
        self.asking.version = Some(version);
    }

    /// The version of the protocol that what the service is told is in.
    pub(crate) fn version_spoken(&self) -> u32 {
        self.asking.version.unwrap_or(VERSION)
    }

    /// The connection ended, or none came. What the calls of clients hold is
    /// refused: a later connection knows none of them. With `hope` that one
    /// is asked again for the app's own work, which is refused too without.
    pub(crate) fn service_gone(&mut self, hope: bool) {
        self.forget_service();
        let asking = &mut self.asking;
        asking.connection += 1;
        let is_call = |whose: &Whose| whose.call().is_some();
        let over = |card: &mut Card| !hope || card.about.whose().is_some_and(is_call);
        let refused =
            asking.cards.extract_if(.., over).map(|card| (card, no("no service shows it")));
        asking.answered.extend(refused);
    }

    /// Takes the marks on the windows of the last run, which stay closed for
    /// now: the service is told of them as of any.
    pub(crate) fn keep_saved_marks(&mut self, marks: Vec<Mark>) {
        self.asking.saved = marks;
        self.asking.marks_changed = true;
    }

    /// The windows of the last run open, with their marks. Returns the
    /// numbers of those that the person ended before, for
    /// [`Runtime::end_marks`].
    pub(crate) fn let_saved_marks_go(&mut self) -> Vec<u64> {
        let saved = std::mem::take(&mut self.asking.saved);
        let ended = saved.iter().filter(|mark| mark.has_ended());
        ended.filter_map(Mark::known_by).collect()
    }

    /// Whether the next batch goes on from an answer, or has marks to save.
    pub(super) fn has_answers(&self) -> bool {
        !self.asking.answered.is_empty() || self.asking.unsaved
    }

    /// Whether marks of a window changed with no command since this was last
    /// asked, so the window is to be saved.
    pub(super) fn take_unsaved_marks(&mut self) -> bool {
        std::mem::take(&mut self.asking.unsaved)
    }

    /// The app's name is `name`: the item of a mark that is on no single
    /// thing of the app's.
    pub(crate) fn set_app_name(&mut self, name: String) {
        self.asking.app_name = name;
    }

    // Whether work may go on.

    /// Whether the command `item` runs, which uses `used` and which its chain
    /// may not run without a yes when there is a `refusal`.
    pub(super) fn cleared(
        &mut self,
        mut item: Queued,
        refusal: Option<Refusal>,
        used: &'static [&'static str],
    ) -> Cleared {
        let yes = item.yes.take();
        let pass = match refusal {
            Some(refusal) => self.command_pass(&item, refusal, yes),
            // The address of `link.open` is asked about as it opens, when the
            // person can see it.
            None => {
                let asked = used.iter().copied().filter(|used| *used != uses::LINK_OPEN);
                let used: Vec<&'static str> = asked.collect();
                self.marks_pass(&item.chain, item.command.id(), &used, None, yes)
            }
        };
        match pass {
            Pass::Go => Cleared::Runs(item),
            Pass::No(refusal) => Cleared::Refused(item, refusal),
            Pass::Ask(about, follows) if self.asking.has_room(&about) => {
                // One that waits tells a test of the marks it met, as one
                // that is refused does.
                #[cfg(feature = "testing")]
                self.list_chain(&item.chain);
                let item = self.set_aside(item);
                self.hold_for(Work::Command(Box::new(item)), about, follows);
                Cleared::Waits
            }
            Pass::Ask(about, _) => Cleared::Refused(item, too_many(&about)),
        }
    }

    /// Whether a command that `refusal` holds back is one to ask about.
    pub(super) fn is_asked_about(&self, chain: &Chain, refusal: Refusal) -> bool {
        matches!(refusal, Refusal::Stricter(_) | Refusal::Change)
            && self.to_ask_of_command(chain).is_some()
    }

    /// Whom a card for `chain` names. The protocol has nobody for one that a
    /// client's or a page's set going apart, and the service knows no call
    /// that came over another connection.
    fn to_ask_for(&self, chain: &Chain) -> Option<Whose> {
        if !self.asking.asks() {
            return None;
        }
        match chain.origin() {
            Origin::Page(site) => {
                Some(Whose::Page { site: site.as_str().to_owned(), began: chain.first() })
            }
            _ => {
                let call = chain.call().filter(|call| call.connection == self.asking.connection);
                call.cloned().map(Whose::Call)
            }
        }
    }

    /// Whom a card for a command of `chain` names. Of a page's chains only
    /// those that began over the bridge have one, as the service looks up
    /// what the manifest lets the page send.
    fn to_ask_of_command(&self, chain: &Chain) -> Option<Whose> {
        self.to_ask_for(chain).filter(|_| chain.is_waited_for())
    }

    fn command_pass(&mut self, item: &Queued, refusal: Refusal, yes: Option<Yes>) -> Pass {
        let Some(whose) = self.to_ask_of_command(&item.chain) else { return Pass::No(refusal) };
        let version = self.version_spoken();
        let follows = match yes {
            Some(yes)
                if self
                    .shown(item.to, &*item.command)
                    .is_ok_and(|shown| shown.in_version(version).digest() == yes.to) =>
            {
                // It is the chain's first command, or comes after that one.
                item.chain.was_asked();
                return Pass::Go;
            }
            yes => yes.map(|yes| yes.ask),
        };
        Pass::Ask(About::Command { whose, action: item.command.id(), refusal }, follows)
    }

    /// Whether `chain` may go on to `used`, the identifiers that `command`
    /// declares or its work uses: a chain of the app's own that met a mark
    /// whose first command did not declare one of them is held for the
    /// marks' card. A client's or a page's meets none, as it is held to its
    /// first command's `uses` (section 8.4). What is for a `link` is asked
    /// about by its address, and a yes is to that one alone.
    fn marks_pass(
        &mut self,
        chain: &Arc<Chain>,
        command: &'static str,
        used: &[&'static str],
        mut link: Option<&mut Link>,
        mut yes: Option<Yes>,
    ) -> Pass {
        if *chain.origin() != Origin::App {
            return Pass::Go;
        }
        for &identifier in used.iter().filter(|identifier| chain::guarded(identifier)) {
            loop {
                let allowed = link.as_ref().map(|link| &link.allowed[..]);
                let met = self.holding(chain, command, identifier, allowed);
                if met.is_empty() {
                    break;
                }
                let address = link.as_ref().map(|link| link.url.as_str().to_owned());
                let about = About::Marked { identifier, command, address, met };
                let (at_once, follows) = match self.answered_at_once(&about) {
                    Some(true) => (true, None),
                    Some(false) => {
                        log::info(format_args!("{about}: not allowed"));
                        return Pass::No(Refusal::Marked(identifier));
                    }
                    // A yes to one identifier says nothing of another.
                    None => match yes.take_if(|yes| yes.identifier == Some(identifier)) {
                        Some(yes) if self.digest_of(&about) == yes.to => (true, None),
                        yes => (false, yes.map(|yes| yes.ask)),
                    },
                };
                if !at_once {
                    return Pass::Ask(about, follows);
                }
                // Those past what one card names are asked about next.
                match &mut link {
                    Some(link) => {
                        let numbers = about.met().iter().filter_map(|found| found.mark.known_by());
                        link.allowed.extend(numbers);
                    }
                    None => self.allow(chain, identifier, about.met()),
                }
            }
        }
        Pass::Go
    }

    fn link_pass(&mut self, link: &mut Link, yes: Option<Yes>) -> Pass {
        let used = uses::LINK_OPEN;
        let (chain, work) = (Arc::clone(&link.chain), link.work);
        if let Some(refusal) = chain.use_refusal(work, used) {
            chain.note_refused(work.id, refusal);
            return Pass::No(refusal);
        }
        if !chain.is_outside() {
            return self.marks_pass(&chain, work.id, &[used], Some(link), yes);
        }
        if link.followed {
            return Pass::Go;
        }
        let Some(whose) = self.to_ask_for(&chain) else {
            return Pass::No(Refusal::Marked(used));
        };
        let address = link.url.as_str().to_owned();
        let follows = match yes {
            Some(yes) if Digest::of_link(&address) == yes.to => return Pass::Go,
            yes => yes.map(|yes| yes.ask),
        };
        Pass::Ask(About::Link { whose, address }, follows)
    }

    /// Opens `link`, asks the person first, or fails its chain when it may
    /// not send anything there.
    pub(super) fn open_or_ask(&mut self, link: Link) -> Opening {
        self.go_on_with_link(link, None)
    }

    fn go_on_with_link(&mut self, mut link: Link, yes: Option<Yes>) -> Opening {
        let refusal = match self.link_pass(&mut link, yes) {
            Pass::Go => {
                self.opens(link);
                return Opening::Goes;
            }
            Pass::Ask(about, follows) if self.asking.has_room(&about) => {
                self.hold_for(Work::Link(link), about, follows);
                return Opening::Waits;
            }
            Pass::Ask(about, _) => too_many(&about),
            Pass::No(refusal) => refusal,
        };
        link_refused(&link, refusal);
        Opening::Refused(refusal.reason())
    }

    /// Answers a task that asks whether its chain may use an identifier, or
    /// has it wait for the person.
    pub(super) fn use_asked(&mut self, ask: tasks::Ask) {
        self.go_on_with_use(ask, None);
    }

    fn go_on_with_use(&mut self, ask: tasks::Ask, yes: Option<Yes>) {
        let pass = self.marks_pass(&ask.chain, ask.work.id, &[ask.identifier], None, yes);
        let refusal = match pass {
            Pass::Go => None,
            Pass::Ask(about, follows) if self.asking.has_room(&about) => {
                return self.hold_for(Work::Use(ask), about, follows);
            }
            Pass::Ask(about, _) => Some(too_many(&about)),
            Pass::No(refusal) => Some(refusal),
        };
        tell_task(ask, refusal);
    }

    // Holding, and going on.

    /// Has `work` wait for the answer to a card about `about`: one that is
    /// there for the same, or a card of its own.
    fn hold_for(&mut self, work: Work, about: About, follows: Option<AskNumber>) {
        let asking = &mut self.asking;
        about.met().iter().for_each(|found| found.mark.ask_about());
        if let Some(chain) = work.holds() {
            let nothing = || Behind { held: 0, waiting: Vec::new() };
            asking.behind.entry(chain.age()).or_insert_with(nothing).held += 1;
        }
        if let Some(card) = asking.cards.iter_mut().find(|card| card.about.is_same(&about)) {
            card.works.push(work);
        } else {
            log::info(format_args!("the person is asked about {about}"));
            asking.cards.push(Card { number: None, follows, about, works: vec![work] });
        }
    }

    /// `item` as it waits: the undo step it records into stays open for it,
    /// and the cancel of the task that handed it back stops it still.
    fn set_aside(&mut self, mut item: Queued) -> Queued {
        self.hold_step(self.step);
        if let Some(task) = item.task {
            self.tasks.hold_back(task, item.landing.take());
        }
        Queued { joins: Some(self.step), releases: 1, ..item }
    }

    /// Has `item` wait if its chain holds something that comes before it,
    /// or gives it back.
    pub(super) fn wait_behind(
        &mut self,
        item: Queued,
        queue: &mut VecDeque<Queued>,
    ) -> Option<Queued> {
        let age = item.chain.age();
        // The held one itself comes with the person's yes.
        let waits = !item.reports && item.yes.is_none();
        let Some(behind) = self.asking.behind.get(&age).filter(|_| waits) else {
            return Some(item);
        };
        if behind.waiting.len() >= WAITING_MOST {
            log::info(format_args!(
                "the chain that {:?} began with {} fails: {WAITING_MOST} of its commands wait \
                 for the person's answer already",
                item.chain.origin(),
                item.chain.first()
            ));
            item.chain.fail();
            drop_unrun(item, queue);
            return None;
        }
        let item = self.set_aside(item);
        if let Some(behind) = self.asking.behind.get_mut(&age) {
            behind.waiting.push(Waiting::Command(Box::new(item)));
        }
        None
    }

    /// Has whoever sent a command of `chain` hear by `tell` how it ended
    /// once the addresses it asked for opened, or did not.
    pub(super) fn tell_once_opened(&mut self, chain: &Chain, tell: Tell) {
        let step = self.step;
        self.hold_step(step);
        if let Some(behind) = self.asking.behind.get_mut(&chain.age()) {
            behind.waiting.push(Waiting::Answer(step, tell));
        }
    }

    /// A piece of work of `chain` waits no more. When it was the last, what
    /// waited behind it goes on into `freed`, and whoever waits to hear of
    /// an address hears `why` it did not open.
    fn no_longer_held(&mut self, chain: &Chain, why: Option<&Text>, freed: &mut Vec<Queued>) {
        let Some(behind) = self.asking.behind.get_mut(&chain.age()) else { return };
        behind.held -= 1;
        if behind.held > 0 {
            return;
        }
        let waiting = self.asking.behind.remove(&chain.age()).map(|behind| behind.waiting);
        freed.extend(waiting.into_iter().flatten().map(|waiting| match waiting {
            Waiting::Command(item) => *item,
            Waiting::Answer(step, tell) => {
                Queued { joins: Some(step), releases: 1, ..tell(why.cloned()) }
            }
        }));
    }

    /// Goes on from the cards the person answered.
    pub(super) fn take_answers(&mut self) {
        let mut freed = Vec::new();
        for (card, answer) in std::mem::take(&mut self.asking.answered) {
            self.asking.names_no_more(&card);
            let Card { number, about, works, .. } = card;
            match answer {
                Answer::Yes { to } => {
                    let identifier = match &about {
                        About::Marked { identifier, .. } => Some(*identifier),
                        About::Command { .. } | About::Link { .. } => None,
                    };
                    let yes = number.map(|ask| Yes { ask, to, identifier });
                    for work in works {
                        if self.stands(&work) {
                            self.go_on(work, yes.clone(), &mut freed);
                        } else {
                            self.give_up(work, &mut freed);
                        }
                    }
                }
                Answer::No { why } => {
                    log::info(format_args!("not allowed: {about}: {why}"));
                    let refusal = about.refusal();
                    let why = Text::data(&why);
                    for work in works {
                        self.refuse_held(work, refusal, &why, &mut freed);
                    }
                }
            }
        }
        self.queue_freed(freed);
    }

    /// The person said `yes` to `work`.
    fn go_on(&mut self, work: Work, yes: Option<Yes>, freed: &mut Vec<Queued>) {
        match work {
            Work::Command(item) => {
                let chain = Arc::clone(&item.chain);
                freed.push(Queued { yes, ..*item });
                self.no_longer_held(&chain, None, freed);
            }
            Work::Link(link) => {
                let chain = Arc::clone(&link.chain);
                let opening = self.go_on_with_link(link, yes);
                let why = if let Opening::Refused(why) = opening { Some(why) } else { None };
                if let Some(why) = &why {
                    self.called.not_done(&chain, why);
                }
                self.no_longer_held(&chain, why.as_ref(), freed);
            }
            Work::Use(ask) => self.go_on_with_use(ask, yes),
        }
    }

    /// The person did not allow `work`, or nobody asked them, which `why`
    /// says to a client: its chain fails.
    fn refuse_held(&mut self, work: Work, refusal: Refusal, why: &Text, freed: &mut Vec<Queued>) {
        match work {
            Work::Command(item) => {
                item.chain.fail();
                self.end_held(*item, freed, |runtime, item, queue| {
                    // The first reason a call has is the one its client hears.
                    runtime.called.refused(&item, why);
                    runtime.refuse(item, refusal.reason(), false, queue);
                });
            }
            Work::Link(link) => {
                link_refused(&link, refusal);
                self.called.not_done(&link.chain, why);
                self.no_longer_held(&link.chain, Some(&refusal.reason()), freed);
            }
            Work::Use(ask) => tell_task(ask, Some(refusal)),
        }
    }

    /// Ends `item`, which was held and does not run, by `end`, which queues
    /// what its sender hears. That takes its place in the undo step.
    fn end_held(
        &mut self,
        mut item: Queued,
        freed: &mut Vec<Queued>,
        end: impl FnOnce(&mut Runtime, Queued, &mut VecDeque<Queued>),
    ) {
        if let Some(task) = item.task {
            // The command ends here whether or not the task was canceled.
            self.tasks.landed(task, &mut item.landing);
        }
        let (chain, joins, releases) = (Arc::clone(&item.chain), item.joins, item.releases);
        let mut answers = VecDeque::new();
        end(self, item, &mut answers);
        if let Some(first) = answers.front_mut() {
            first.releases = releases;
        } else if let Some(step) = joins {
            (0..releases).for_each(|_| self.release_step(step));
        }
        freed.extend(answers.into_iter().map(|answer| Queued { joins, ..answer }));
        self.no_longer_held(&chain, None, freed);
    }

    /// Queues what was held, in the order it came and before what waits in
    /// the input: the commands of one undo step after another in a group,
    /// which lets go of the step once all of them ran.
    fn queue_freed(&mut self, freed: Vec<Queued>) {
        let mut groups: Vec<Vec<Queued>> = Vec::new();
        for mut item in freed {
            match groups.last_mut().and_then(|group| Some((group.first()?.joins, group))) {
                Some((joins, group)) if joins == item.joins => {
                    let releases = std::mem::take(&mut item.releases);
                    group.push(item);
                    group[0].releases += releases;
                }
                _ => groups.push(vec![item]),
            }
        }
        groups.into_iter().rev().for_each(|group| self.input.push_front(group));
    }

    /// Gives up the held work that can no longer run, and withdraws the
    /// cards that nothing waits for any more.
    pub(super) fn give_up_held(&mut self) {
        let mut freed = Vec::new();
        for mut card in std::mem::take(&mut self.asking.cards) {
            for work in std::mem::take(&mut card.works) {
                if self.stands(&work) {
                    card.works.push(work);
                } else {
                    self.give_up(work, &mut freed);
                }
            }
            if card.works.is_empty() {
                log::debug(format_args!("the person is not asked about {} any more", card.about));
                self.asking.withdrawn.extend(card.number);
                self.asking.names_no_more(&card);
            } else {
                self.asking.cards.push(card);
            }
        }
        self.queue_freed(freed);
    }

    /// Ends `work`, which can no longer run.
    fn give_up(&mut self, work: Work, freed: &mut Vec<Queued>) {
        match work {
            Work::Command(item) => {
                self.end_held(*item, freed, |_, item, queue| drop_unrun(item, queue));
            }
            Work::Link(link) => {
                self.no_longer_held(&link.chain, Some(&crate::text::no_answer()), freed);
            }
            // Nobody waits for the word.
            Work::Use(_) => {}
        }
    }

    /// Whether `work` may still run: its chain did not fail, what a command
    /// was sent to is there, and the task it is of was not canceled.
    fn stands(&self, work: &Work) -> bool {
        match work {
            Work::Command(item) => {
                let owner = match item.to {
                    Address::Instance(instance) => self.instances.contains_key(&instance),
                    Address::Model(model) => self.model(model).is_some(),
                };
                owner
                    && (item.reports || !item.chain.has_failed())
                    && item.task.is_none_or(|task| self.tasks.is_coming(task))
            }
            Work::Link(link) => !link.chain.has_failed(),
            Work::Use(ask) => !ask.answer.is_closed(),
        }
    }

    /// The app quits: the cards are withdrawn, and nothing more is held. A
    /// task that waits for the word hears that nobody can give it.
    pub(super) fn end_asking(&mut self) {
        let asking = &mut self.asking;
        asking.over = true;
        asking.withdrawn.extend(asking.cards.drain(..).filter_map(|card| card.number));
        asking.answered.clear();
        asking.behind.clear();
    }

    // Tests' answers.

    /// What the command is that waits for the card `ask`, for the test that
    /// plays the service: the card cannot be relaxed for every command.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn held_attributes(&self, ask: AskNumber) -> Option<Attributes> {
        let card = self.asking.cards.iter().find(|card| card.number == Some(ask))?;
        match card.works.first()? {
            Work::Command(item) => Some(item.command.attributes()),
            Work::Link(_) | Work::Use(_) => None,
        }
    }

    /// What a test answers at once, if it does.
    #[cfg_attr(
        not(any(test, feature = "testing")),
        expect(clippy::unused_self, reason = "a test alone answers at once")
    )]
    fn answered_at_once(&mut self, about: &About) -> Option<bool> {
        #[cfg(any(test, feature = "testing"))]
        if let (Some(answer), About::Marked { identifier, met, .. }) =
            (&mut self.asking.at_once.0, about)
        {
            let marks: Vec<Mark> = met.iter().map(|found| found.mark.clone()).collect();
            return Some(answer(&ConsentRequest { identifier, marks: &marks }));
        }
        let _ = about;
        None
    }
}

/// The answer that nobody gave, for `why`.
fn no(why: &str) -> Answer {
    Answer::No { why: why.to_owned() }
}

/// The refusal of work that finds as many cards as may wait.
fn too_many(about: &About) -> Refusal {
    log::info(format_args!("the person is not asked about {about}: too much waits for them"));
    about.refusal()
}

/// Fails the chain of an address that does not open.
fn link_refused(Link { chain, work, url, .. }: &Link, refusal: Refusal) {
    log::info(format_args!(
        "{} does not open a link to {} ({}) in the chain that {:?} began with {}: {refusal}",
        work.id,
        url.origin().as_str(),
        uses::LINK_OPEN,
        chain.origin(),
        chain.first()
    ));
    chain.fail();
}

/// Tells the task that waits by `ask` whether it may go on. A task that
/// stopped waiting has nothing to hear.
fn tell_task(ask: tasks::Ask, refusal: Option<Refusal>) {
    if refusal.is_some() {
        ask.chain.fail();
    }
    let _ = ask.answer.send(refusal);
}

/// How a test answers the marks' card at once: with a no, until it says
/// otherwise, or until something plays the service, which is then asked. An
/// app that runs has no such answer ([`Runtime::ask_the_person`]).
#[cfg(any(test, feature = "testing"))]
struct AtOnce(Option<Box<Consent>>);

#[cfg(any(test, feature = "testing"))]
type Consent = dyn FnMut(&ConsentRequest<'_>) -> bool;

#[cfg(any(test, feature = "testing"))]
impl Default for AtOnce {
    fn default() -> AtOnce {
        AtOnce(Some(Box::new(|_| false)))
    }
}

/// The words of cards and the names of items in a test of what is held,
/// which is about neither.
#[cfg(test)]
pub(super) struct Words {
    pub(super) shown: Box<ShownOf>,
    pub(super) name: Box<NameOf>,
}

#[cfg(test)]
type ShownOf = dyn Fn(&dyn crate::command::AnyCommand) -> dukui_actions_protocol::Shown;

#[cfg(test)]
type NameOf = dyn Fn(&str) -> Option<String>;

#[cfg(test)]
impl Runtime {
    /// Answers the marks' card at once with what `consent` says.
    pub(crate) fn set_consent(
        &mut self,
        consent: impl FnMut(&ConsentRequest<'_>) -> bool + 'static,
    ) {
        self.asking.at_once = AtOnce(Some(Box::new(consent)));
    }

    /// Asks the service for each card, as in an app that runs, with these
    /// words.
    pub(super) fn ask_the_service(&mut self, words: Words) {
        self.asking.at_once = AtOnce(None);
        self.asking.words = Some(words);
    }
}
