// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a right proof is answered with: a ticket, 32 random bytes that go
//! where the password goes in the request that the proof was for. It is good
//! for one account, one purpose and the user that asked for it, once, for a
//! minute, and is kept in authd's memory alone.

use std::time::{Duration, Instant};

use accounts::security_keys::{KeyUse, TICKET};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use zeroize::Zeroizing;

use super::super::proofs::same;
use super::check::random;

/// How long a ticket is good for.
const GOOD_FOR: Duration = Duration::from_mins(1);

/// What a ticket is good for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GoodFor {
    /// The account's number.
    pub(super) account: u32,
    pub(super) purpose: KeyUse,
    /// The number of the user whose program may bring it.
    pub(super) asker: u32,
}

struct Ticket {
    secret: Zeroizing<[u8; 32]>,
    good_for: GoodFor,
    until: Instant,
}

/// The tickets that were given and not brought yet.
#[derive(Default)]
pub(super) struct Tickets(Vec<Ticket>);

/// The secret of a ticket's text, if it has the form of one.
fn secret_of(text: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
    let text = text.strip_prefix(TICKET.as_bytes())?;
    let bytes = Zeroizing::new(URL_SAFE_NO_PAD.decode(text).ok()?);
    let mut secret = Zeroizing::new([0u8; 32]);
    if bytes.len() != secret.len() {
        return None;
    }
    secret.copy_from_slice(&bytes);
    Some(secret)
}

impl Tickets {
    /// A new ticket, as its text. One of before that is good for the same is
    /// not any more, so there are never more than those who can ask.
    pub(super) fn give(
        &mut self,
        good_for: GoodFor,
        now: Instant,
    ) -> Result<Zeroizing<String>, String> {
        let secret = Zeroizing::new(random::<32>()?);
        self.0.retain(|ticket| ticket.until > now && ticket.good_for != good_for);
        let mut text = Zeroizing::new(String::with_capacity(TICKET.len() + 44));
        text.push_str(TICKET);
        URL_SAFE_NO_PAD.encode_string(&secret[..], &mut text);
        self.0.push(Ticket { secret, good_for, until: now + GOOD_FOR });
        Ok(text)
    }

    /// Whether `text` is a ticket that is good for `wanted`. It is spent,
    /// whatever it was good for: who brings it to the wrong place is not who
    /// it was given to.
    pub(super) fn take(&mut self, text: &[u8], wanted: GoodFor, now: Instant) -> bool {
        let Some(at) = self.find(text) else { return false };
        let ticket = self.0.swap_remove(at);
        ticket.good_for == wanted && ticket.until > now
    }

    /// Has the ticket `text`, which the trusted prompt of user `from` brought
    /// as the answer to a request of user `to`, be good for that request.
    /// Nothing but the prompt and authd saw it.
    pub(super) fn hand_over(&mut self, text: &[u8], from: u32, to: u32) {
        if let Some(at) = self.find(text).filter(|&at| self.0[at].good_for.asker == from) {
            self.0[at].good_for.asker = to;
        }
    }

    /// Forgets the tickets of the account numbered `account`.
    pub(super) fn forget(&mut self, account: u32) {
        self.0.retain(|ticket| ticket.good_for.account != account);
    }

    /// Where the ticket `text` is, in a time that says nothing of how much of
    /// it was right.
    fn find(&self, text: &[u8]) -> Option<usize> {
        let secret = secret_of(text)?;
        self.0
            .iter()
            .fold((None, 0), |(found, at), ticket| {
                (if same(&ticket.secret[..], &secret[..]) { Some(at) } else { found }, at + 1)
            })
            .0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: GoodFor = GoodFor { account: 1000, purpose: KeyUse::SignIn, asker: 0 };

    fn given(tickets: &mut Tickets, good_for: GoodFor, now: Instant) -> Zeroizing<String> {
        tickets.give(good_for, now).unwrap()
    }

    #[test]
    fn a_ticket_is_taken_once() {
        let (mut tickets, now) = (Tickets::default(), Instant::now());
        let ticket = given(&mut tickets, ALICE, now);
        assert!(ticket.starts_with(TICKET) && ticket.len() == TICKET.len() + 43);
        assert!(tickets.take(ticket.as_bytes(), ALICE, now));
        assert!(!tickets.take(ticket.as_bytes(), ALICE, now));
    }

    #[test]
    fn a_ticket_is_good_for_a_minute() {
        let (mut tickets, now) = (Tickets::default(), Instant::now());
        let ticket = given(&mut tickets, ALICE, now);
        assert!(!tickets.take(ticket.as_bytes(), ALICE, now + GOOD_FOR));
        let ticket = given(&mut tickets, ALICE, now);
        assert!(tickets.take(ticket.as_bytes(), ALICE, now + GOOD_FOR - Duration::from_millis(1)));
    }

    #[test]
    fn a_ticket_for_something_else_is_refused_and_spent() {
        let now = Instant::now();
        for wrong in [
            GoodFor { account: 1001, ..ALICE },
            GoodFor { purpose: KeyUse::Elevate, ..ALICE },
            GoodFor { asker: 1000, ..ALICE },
        ] {
            let mut tickets = Tickets::default();
            let ticket = given(&mut tickets, ALICE, now);
            assert!(!tickets.take(ticket.as_bytes(), wrong, now), "{wrong:?}");
            assert!(!tickets.take(ticket.as_bytes(), ALICE, now), "{wrong:?}");
        }
    }

    #[test]
    fn what_is_no_ticket_spends_none() {
        let (mut tickets, now) = (Tickets::default(), Instant::now());
        let ticket = given(&mut tickets, ALICE, now);
        let other = given(&mut Tickets::default(), ALICE, now);
        let bare = &ticket[TICKET.len()..];
        let (cut, longer) = (&ticket[..ticket.len() - 1], format!("{}A", ticket.as_str()));
        for text in ["", TICKET, bare, cut, &longer, &other, "key-ticket:!!"] {
            assert!(!tickets.take(text.as_bytes(), ALICE, now), "{text:?}");
        }
        assert!(tickets.take(ticket.as_bytes(), ALICE, now));
    }

    #[test]
    fn a_later_ticket_for_the_same_takes_the_place_of_the_one_before() {
        let (mut tickets, now) = (Tickets::default(), Instant::now());
        let first = given(&mut tickets, ALICE, now);
        let elevate = GoodFor { purpose: KeyUse::Elevate, ..ALICE };
        let other = given(&mut tickets, elevate, now);
        let second = given(&mut tickets, ALICE, now);
        assert!(!tickets.take(first.as_bytes(), ALICE, now));
        assert!(tickets.take(second.as_bytes(), ALICE, now));
        assert!(tickets.take(other.as_bytes(), elevate, now));
    }

    #[test]
    fn a_trusted_prompt_hands_over_only_its_own_ticket() {
        let (mut tickets, now) = (Tickets::default(), Instant::now());
        let prompts = GoodFor { account: 1000, purpose: KeyUse::Elevate, asker: 300 };
        let asked = GoodFor { asker: 1000, ..prompts };
        let ticket = given(&mut tickets, prompts, now);
        tickets.hand_over(ticket.as_bytes(), 300, 1000);
        assert!(tickets.take(ticket.as_bytes(), asked, now));
        // One that was given to somebody else stays theirs.
        let ticket = given(&mut tickets, prompts, now);
        tickets.hand_over(ticket.as_bytes(), 0, 1000);
        assert!(!tickets.take(ticket.as_bytes(), asked, now));
    }

    #[test]
    fn an_account_s_tickets_go_with_its_keys() {
        let (mut tickets, now) = (Tickets::default(), Instant::now());
        let (ticket, bob) = (given(&mut tickets, ALICE, now), GoodFor { account: 1001, ..ALICE });
        let theirs = given(&mut tickets, bob, now);
        tickets.forget(1000);
        assert!(!tickets.take(ticket.as_bytes(), ALICE, now));
        assert!(tickets.take(theirs.as_bytes(), bob, now));
    }
}
