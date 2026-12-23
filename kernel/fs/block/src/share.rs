// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a disk is shared between resource domains (ADR 0476): the rates a
//! domain's requests keep to ([`Rate`]), and the order in which a disk
//! serves the domains whose requests wait for it, in proportion to their
//! weights ([`Shares`]).
//!
//! These are the arithmetic alone: the kernel's disk queue keeps them
//! under its locks and reads the clock for them, so the host tests run
//! them as they are.

use crate::mem::{self, KVec};

/// Nanoseconds in a second.
const SECOND: u64 = 1_000_000_000;

/// A rate of units each second, held as a token bucket that holds one
/// second's worth: a taker that finds too few tokens takes them all the
/// same, and waits until the bucket would have had them.
///
/// It is kept as the time the bucket's tokens are spent until (the
/// generic cell rate algorithm's theoretical arrival time): a full bucket
/// is one spent until a second ago or earlier, and a take of `units`
/// moves the time on by what they take to come back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    /// Units each second, at least 1.
    per_second: u64,
    /// Nanoseconds since boot until which the tokens are spent.
    spent_until: u64,
}

impl Rate {
    /// A rate of `per_second` units each second (at least 1), with its
    /// bucket full.
    #[must_use]
    pub const fn new(per_second: u64) -> Rate {
        Rate { per_second: if per_second == 0 { 1 } else { per_second }, spent_until: 0 }
    }

    /// Units each second.
    #[must_use]
    pub const fn per_second(&self) -> u64 {
        self.per_second
    }

    /// Changes the rate, keeping what was spent.
    pub fn set(&mut self, per_second: u64) {
        self.per_second = per_second.max(1);
    }

    /// Takes `units` at `now_ns`: returns how long the taker waits for
    /// them, in nanoseconds, 0 when the bucket held them. A take larger
    /// than the bucket waits for the rest to come back.
    pub fn take(&mut self, units: u64, now_ns: u64) -> u64 {
        let from = self.spent_until.max(now_ns.saturating_sub(SECOND));
        let cost = u128::from(units) * u128::from(SECOND) / u128::from(self.per_second);
        self.spent_until = from.saturating_add(u64::try_from(cost).unwrap_or(u64::MAX));
        self.spent_until.saturating_sub(now_ns)
    }
}

/// The most shares a disk keeps at once, one for each domain at one rank
/// of urgency; a request of a domain past them counts as one of the domain
/// above it that has one.
pub const SHARES: usize = 64;

/// How deep a service's or a person's own domain is: `services/NAME`,
/// `people/NAME`.
const OWN_LEVEL: usize = 2;

/// How many of [`SHARES`] the domains deeper than [`OWN_LEVEL`] leave
/// alone, so that whoever divides a domain into many takes no other's
/// place.
const OWN_KEPT: usize = 32;

/// The weight a domain has by default, and that of a domain's own requests
/// against those of the domains below it.
pub const WEIGHT_DEFAULT: u64 = 100;

/// The virtual time a cost of 1 takes at a weight of 1, and at any other
/// in inverse proportion to it: 65,536 at the default weight, which is
/// fine enough that integer division keeps the shares within a hundredth
/// of the weights.
const TIME_PER_COST: u64 = WEIGHT_DEFAULT << 16;

/// Virtual times past this are all moved back by the same amount, so that
/// none reaches the end of a `u64`.
const REBASE: u64 = 1 << 62;

/// One domain's share of a disk, at one rank.
#[derive(Clone, Copy, Debug, Default)]
struct Share {
    /// The domain's number.
    domain: u32,
    /// The rank of urgency of its requests: lower goes first.
    rank: u8,
    /// How deep it is below the root, 0.
    level: usize,
    /// The place of the share of the domain above it: none for the root.
    above: Option<usize>,
    /// Its weight among the domains beside it.
    weight: u64,
    /// Its virtual time: where the next request of it or of a domain below
    /// it starts, as what they have had of the disk over its weight.
    vtime: u64,
    /// The virtual time its own requests and the domains right below it
    /// share by: that of the last of them to go.
    clock: u64,
    /// The virtual time of its own requests, on its `clock`.
    own_vtime: u64,
    /// Its own requests waiting to go.
    own_waiting: u32,
    /// The requests waiting to go of it and the domains below it.
    waiting: u32,
    /// The requests gone and not yet done of it and the domains below it.
    in_flight: u32,
}

impl Share {
    /// Whether no request of it or of a domain below it waits or is on the
    /// disk.
    const fn idle(&self) -> bool {
        self.waiting == 0 && self.in_flight == 0
    }
}

/// A disk's shares between the domains whose requests wait for it or are
/// on it: start-time fair queuing over virtual time, level by level down
/// the domains' tree. While more requests wait than the disk has room for
/// (`depth`), the next to go is of the most urgent rank and, among those,
/// is found from the root down: of the domains below one parent, and the
/// parent's own requests, which together count as one child of the default
/// weight, the one whose virtual time is least. The request moves the
/// virtual time of its domain, and of each above it, on by its cost over
/// that domain's weight. So domains that keep the disk busy share it with
/// those beside them in proportion to their weights, as they share the
/// CPUs, and what the domains below one have between them is that one's
/// share, however many they are and whatever they weigh: whoever may
/// divide a domain gains nothing by it over anyone else (ADR 0630).
///
/// Each level's virtual time is that of the last request to go there. A
/// domain none of whose requests waited starts its next from there, or
/// from its own if that is later: a pause earns it no credit, and a
/// domain that has had more than its share is not let off. Shares stay
/// while the disk is busy, so that what a domain has had is remembered
/// between its requests; once the disk is idle, they are all forgotten,
/// as no domain then waits for any other.
#[derive(Debug)]
pub struct Shares {
    /// At most [`SHARES`] of them, on the heap: a disk's queue holds its
    /// shares, and kept in place they made every driver's frame that
    /// builds a queue a kilobyte larger (ADR 0058).
    shares: KVec<Share>,
    /// Requests gone and not yet done.
    in_flight: u32,
    /// The most requests on the disk at once while domains share it.
    depth: u32,
}

/// A request's place in a disk's [`Shares`], from [`Shares::arrive`]: it
/// stays its domain's while the request waits or is on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(usize);

impl Shares {
    /// Shares of a disk that holds `depth` requests at once (at least 1);
    /// `None` when memory runs out.
    #[must_use]
    pub fn new(depth: u32) -> Option<Shares> {
        let mut shares = KVec::new_in(mem::alloc());
        shares.try_reserve_exact(SHARES).ok()?;
        Some(Shares { shares, in_flight: 0, depth: depth.max(1) })
    }

    /// The cost of a request of `pages` pages: its pages, and a charge for
    /// each request, as a disk that seeks pays for it with its head's time
    /// (16 pages' worth) and one that does not with its command's (2).
    #[must_use]
    pub const fn cost(pages: u64, seeks: bool) -> u64 {
        pages + if seeks { 16 } else { 2 }
    }

    /// A request at `rank` of the domain at the end of `path`, the number
    /// and the weight of each domain from the root down to it, comes to
    /// wait: its ticket. Without a share for that domain, as [`SHARES`]
    /// are in use, it counts as a request of the last on the way that has
    /// one; `None` when not even the root has, and it goes as if no weight
    /// were set.
    pub fn arrive(
        &mut self,
        path: impl IntoIterator<Item = (u32, u64)>,
        rank: u8,
    ) -> Option<Ticket> {
        let mut at = None;
        for (level, (domain, weight)) in path.into_iter().enumerate() {
            let Some(index) = self.share_of(domain, rank, level, at) else { break };
            self.shares[index].weight = weight.max(1);
            at = Some(index);
        }
        let index = at?;
        let share = &mut self.shares[index];
        if share.own_waiting == 0 {
            share.own_vtime = share.own_vtime.max(share.clock);
        }
        share.own_waiting += 1;
        self.each_up(index, |share, clock| {
            if share.waiting == 0 {
                share.vtime = share.vtime.max(clock);
            }
            share.waiting += 1;
        });
        Some(Ticket(index))
    }

    /// The place of the share of `domain` at `rank`, made if it has none:
    /// `level` deep, below the one at `above`.
    fn share_of(
        &mut self,
        domain: u32,
        rank: u8,
        level: usize,
        above: Option<usize>,
    ) -> Option<usize> {
        if let Some(index) = self.shares.iter().position(|s| s.domain == domain && s.rank == rank) {
            return Some(index);
        }
        let vtime = above.map_or(0, |above| self.shares[above].clock);
        let share = Share { domain, rank, level, above, vtime, ..Share::default() };
        let deep = self.shares.iter().filter(|s| s.level > OWN_LEVEL).count();
        let kept_out = level > OWN_LEVEL && deep >= SHARES - OWN_KEPT;
        if !kept_out
            && self.shares.len() < SHARES
            && self.shares.push_within_capacity(share).is_ok()
        {
            return Some(self.shares.len() - 1);
        }
        let index = (0..self.shares.len()).find(|&index| {
            Some(index) != above
                && !(kept_out && self.shares[index].level <= OWN_LEVEL)
                && self.forgettable(index)
        })?;
        self.shares[index] = share;
        Some(index)
    }

    /// Whether forgetting the share at `index` changes nothing: it is
    /// idle, no share is below it, and neither it nor its own requests
    /// have had more than their part.
    fn forgettable(&self, index: usize) -> bool {
        let share = &self.shares[index];
        let clock = share.above.map_or(u64::MAX, |above| self.shares[above].clock);
        share.idle()
            && share.vtime <= clock
            && share.own_vtime <= share.clock
            && self.shares.iter().all(|other| other.above != Some(index))
    }

    /// Runs `f` on the share at `index` and each above it, nearest first,
    /// with the virtual time of the level it is on.
    fn each_up(&mut self, index: usize, mut f: impl FnMut(&mut Share, u64)) {
        let mut at = Some(index);
        while let Some(index) = at {
            at = self.shares[index].above;
            let clock = at.map_or(0, |above| self.shares[above].clock);
            f(&mut self.shares[index], clock);
        }
    }

    /// The share whose own request goes next: from the root's share at the
    /// most urgent rank that waits, down to the least virtual time at each
    /// level, a domain's own requests before those below it on a tie, and
    /// the first in the table before the others.
    fn next(&self) -> Option<usize> {
        let waits = |share: &&Share| share.waiting > 0;
        let rank = self.shares.iter().filter(waits).map(|share| share.rank).min()?;
        let mut at = self.shares.iter().position(|s| s.rank == rank && s.above.is_none())?;
        loop {
            let below = (0..self.shares.len())
                .filter(|&index| {
                    let share = &self.shares[index];
                    share.above == Some(at) && share.waiting > 0
                })
                .min_by_key(|&index| (self.shares[index].vtime, index));
            let own = &self.shares[at];
            match below {
                Some(below) if own.own_waiting == 0 || self.shares[below].vtime < own.own_vtime => {
                    at = below;
                }
                _ => return Some(at),
            }
        }
    }

    /// Whether the request of `ticket` goes now: the disk has room for it
    /// and it is the next.
    #[must_use]
    pub fn may_go(&self, ticket: Ticket) -> bool {
        self.in_flight < self.depth && self.next() == Some(ticket.0)
    }

    /// Whether the next request that waits, whichever it is, may go now.
    #[must_use]
    pub fn next_may_go(&self) -> bool {
        self.in_flight < self.depth && self.waiting()
    }

    /// The request of `ticket` goes, at `cost` ([`Shares::cost`]).
    pub fn go(&mut self, ticket: Ticket, cost: u64) {
        let time = cost.saturating_mul(TIME_PER_COST);
        let share = &mut self.shares[ticket.0];
        debug_assert!(share.own_waiting > 0);
        share.own_waiting -= 1;
        let mut started = share.own_vtime;
        share.own_vtime = share.own_vtime.saturating_add(time / WEIGHT_DEFAULT);
        let mut at = Some(ticket.0);
        while let Some(index) = at {
            let share = &mut self.shares[index];
            share.clock = share.clock.max(started);
            share.waiting -= 1;
            share.in_flight += 1;
            started = share.vtime;
            share.vtime = share.vtime.saturating_add(time / share.weight);
            at = share.above;
            if share.clock > REBASE {
                self.rebase(index);
            }
        }
        self.in_flight += 1;
    }

    /// Moves every virtual time of the level below the share at `index`
    /// back by the same amount, the least of them, which keeps their
    /// order. A share none of whose requests wait starts its next from the
    /// level's time at the earliest, so it is moved there first.
    fn rebase(&mut self, index: usize) {
        let own = &mut self.shares[index];
        let clock = own.clock;
        if own.own_waiting == 0 {
            own.own_vtime = own.own_vtime.max(clock);
        }
        let mut least = clock.min(own.own_vtime);
        for share in self.shares.iter_mut().filter(|s| s.above == Some(index)) {
            if share.waiting == 0 {
                share.vtime = share.vtime.max(clock);
            }
            least = least.min(share.vtime);
        }
        for share in self.shares.iter_mut().filter(|s| s.above == Some(index)) {
            share.vtime -= least;
        }
        let own = &mut self.shares[index];
        own.own_vtime -= least;
        own.clock -= least;
    }

    /// The request of `ticket` gave up waiting before it went.
    pub fn leave(&mut self, ticket: Ticket) {
        let share = &mut self.shares[ticket.0];
        debug_assert!(share.own_waiting > 0);
        share.own_waiting -= 1;
        self.each_up(ticket.0, |share, _| share.waiting -= 1);
        self.forget_if_idle();
    }

    /// The request of `ticket`, gone, is done.
    pub fn done(&mut self, ticket: Ticket) {
        debug_assert!(self.shares[ticket.0].in_flight > 0);
        self.each_up(ticket.0, |share, _| share.in_flight -= 1);
        self.in_flight -= 1;
        self.forget_if_idle();
    }

    /// Forgets every share once the disk is idle.
    fn forget_if_idle(&mut self) {
        if self.in_flight == 0 && !self.waiting() {
            self.shares.clear();
        }
    }

    /// Whether requests wait to go.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.shares.iter().any(|share| share.waiting > 0)
    }

    /// Requests gone and not yet done.
    #[must_use]
    pub const fn in_flight(&self) -> u32 {
        self.in_flight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_full_bucket_holds_a_second_and_then_keeps_to_the_rate() {
        let mut rate = Rate::new(1000);
        let now = 10 * SECOND;
        // A second's worth at once, then each unit waits a millisecond.
        assert_eq!(rate.take(1000, now), 0);
        assert_eq!(rate.take(1, now), MS);
        assert_eq!(rate.take(1, now), 2 * MS);
        // Time pays the debt back, and the bucket fills again, no fuller
        // than a second's worth.
        assert_eq!(rate.take(1, now + 2 * MS), MS);
        assert_eq!(rate.take(1000, now + 10 * SECOND), 0);
        assert_eq!(rate.take(1, now + 10 * SECOND), MS);
    }

    #[test]
    fn a_take_larger_than_the_bucket_waits_for_the_rest() {
        let mut rate = Rate::new(100);
        assert_eq!(rate.take(250, 5 * SECOND), 3 * SECOND / 2);
        // Over 10 seconds of takes, at most 10 seconds' worth and the
        // bucket's second go without waiting.
        let mut rate = Rate::new(1_000_000);
        let mut free = 0;
        for step in 0..10_000u64 {
            let now = SECOND + step * MS;
            if rate.take(1100, now) == 0 {
                free += 1100;
            }
        }
        assert!(free <= 11_000_000, "{free}");
        // A rate of 0 is taken as 1.
        assert_eq!(Rate::new(0).per_second(), 1);
    }

    #[test]
    fn rates_of_bytes_split_fairly_between_takers() {
        // Two takers each take 64 KiB as soon as their wait ends, against
        // a 10 MB/s rate: together they keep to it, each with half.
        let mut rate = Rate::new(10_000_000);
        let (mut next, mut taken) = ([SECOND; 2], [0u64; 2]);
        let end = 11 * SECOND;
        while next.iter().any(|&at| at < end) {
            let who = usize::from(next[1] < next[0]);
            let now = next[who];
            next[who] = now + rate.take(65_536, now).max(1);
            if now < end {
                taken[who] += 65_536;
            }
        }
        let total = taken[0] + taken[1];
        // Ten seconds at the rate, the bucket's second, and one take each.
        assert!(total <= 110_000_000 + 2 * 65_536, "{total}");
        assert!(total >= 100_000_000, "{total}");
        assert!(taken[0].abs_diff(taken[1]) <= 2 * 65_536, "{taken:?}");
    }

    /// The path of `domain` right below the root.
    fn below_root(domain: u32, weight: u64) -> [(u32, u64); 2] {
        [(0, WEIGHT_DEFAULT), (domain, weight)]
    }

    /// Runs domains, each named by its path, that each keep four requests
    /// waiting on a disk of `depth`, which finishes its oldest request
    /// whenever it is full, for `requests` requests in all: how many went
    /// for each.
    fn share_out(paths: &[&[(u32, u64)]], depth: u32, requests: usize) -> Vec<usize> {
        let mut shares = Shares::new(depth).unwrap();
        // A domain's requests share its ticket.
        let tickets: Vec<Ticket> = paths
            .iter()
            .map(|path| {
                let ticket = shares.arrive(path.iter().copied(), 4).unwrap();
                for _ in 1..4 {
                    assert_eq!(shares.arrive(path.iter().copied(), 4), Some(ticket));
                }
                ticket
            })
            .collect();
        let mut went = vec![0; paths.len()];
        let mut on_disk = std::collections::VecDeque::new();
        for _ in 0..requests {
            if on_disk.len() == depth as usize {
                let who: usize = on_disk.pop_front().unwrap();
                shares.done(tickets[who]);
                assert_eq!(shares.arrive(paths[who].iter().copied(), 4), Some(tickets[who]));
            }
            let who = (0..paths.len())
                .find(|&who| shares.may_go(tickets[who]))
                .expect("one request may always go");
            shares.go(tickets[who], Shares::cost(16, false));
            on_disk.push_back(who);
            went[who] += 1;
        }
        went
    }

    /// Whether `went`, of `requests`, is near the parts of a hundred
    /// `parts`.
    fn near(went: &[usize], requests: usize, parts: &[usize]) -> bool {
        went.iter().zip(parts).all(|(&went, &part)| (went * 100 / requests).abs_diff(part) <= 1)
    }

    #[test]
    fn busy_domains_share_the_disk_by_weight() {
        let went = share_out(&[&below_root(1, 100), &below_root(2, 400)], 4, 10_000);
        assert!(near(&went, 10_000, &[20, 80]), "{went:?}");
        let three = [&below_root(1, 100)[..], &below_root(2, 100), &below_root(3, 200)];
        let went = share_out(&three, 8, 12_000);
        assert!(near(&went, 12_000, &[25, 25, 50]), "{went:?}");
        // One domain alone has the whole disk.
        assert_eq!(share_out(&[&below_root(1, 1)], 4, 1000), vec![1000]);
    }

    /// What is below one domain has that one's share between it, whatever
    /// weights it gives itself and however deep.
    #[test]
    fn dividing_a_domain_takes_nothing_from_those_beside_it() {
        let (services, people) = ((1, 100), (2, 100));
        let web = [(0, 100), services, (10, 100)];
        let alice = [(0, 100), people, (20, 100)];
        let bob = [(0, 100), people, (21, 100)];
        let went = share_out(&[&web, &alice, &bob], 4, 10_000);
        assert!(near(&went, 10_000, &[50, 25, 25]), "{went:?}");
        // The same with alice's requests from below, at the most a weight
        // may be, two levels of it and two domains at once.
        let heavy = [(0, 100), people, (20, 100), (30, 10_000), (31, 10_000)];
        let beside = [(0, 100), people, (20, 100), (32, 10_000)];
        let went = share_out(&[&web, &heavy, &beside, &bob], 4, 10_000);
        assert!(near(&went, 10_000, &[50, 12, 12, 25]), "{went:?}");
        // Her own requests are one child of hers, of the default weight.
        let below = [(0, 100), people, (20, 100), (32, 300)];
        let went = share_out(&[&alice, &below], 4, 10_000);
        assert!(near(&went, 10_000, &[25, 75]), "{went:?}");
    }

    #[test]
    fn a_heavy_service_keeps_its_weight_against_the_others() {
        let service = |domain, weight| [(0, 100), (1, 100), (domain, weight)];
        // A container of a light one's does not lift it either.
        let within = [(0, 100), (1, 100), (11, 100), (12, 10_000)];
        let went = share_out(&[&service(10, 1000), &within], 4, 11_000);
        assert!(near(&went, 11_000, &[90, 9]), "{went:?}");
    }

    #[test]
    fn a_more_urgent_rank_goes_first_and_room_is_kept_to_the_depth() {
        let mut shares = Shares::new(2).unwrap();
        let low = shares.arrive(below_root(1, 10_000), 5).unwrap();
        let urgent = shares.arrive(below_root(2, 1), 1).unwrap();
        assert!(!shares.may_go(low) && shares.may_go(urgent));
        shares.go(urgent, Shares::cost(1, true));
        assert!(shares.may_go(low));
        shares.go(low, Shares::cost(1, true));
        let again = shares.arrive(below_root(1, 10_000), 5).unwrap();
        assert_eq!(again, low);
        assert!(!shares.may_go(again), "two on a disk of depth 2");
        assert!(!shares.next_may_go());
        assert_eq!(shares.in_flight(), 2);
        shares.done(urgent);
        assert!(shares.may_go(again) && shares.next_may_go());
    }

    #[test]
    fn a_domain_back_from_a_pause_has_no_credit() {
        let mut shares = Shares::new(1).unwrap();
        // Domains 1 and 2 take turns while both wait.
        let one = shares.arrive(below_root(1, 100), 4).unwrap();
        let two = shares.arrive(below_root(2, 100), 4).unwrap();
        let turn = |shares: &mut Shares, ticket: Ticket, domain: u32| {
            assert!(shares.may_go(ticket), "domain {domain} goes");
            shares.go(ticket, 10);
            shares.done(ticket);
            assert_eq!(shares.arrive(below_root(domain, 100), 4), Some(ticket));
        };
        for _ in 0..3 {
            turn(&mut shares, one, 1);
            turn(&mut shares, two, 2);
        }
        // Domain 2 pauses while domain 1 has the disk 100 times.
        let _ = shares.arrive(below_root(1, 100), 4);
        shares.leave(two);
        for _ in 0..100 {
            turn(&mut shares, one, 1);
        }
        // Back, it takes turns again rather than going 100 times first.
        assert_eq!(shares.arrive(below_root(2, 100), 4), Some(two));
        let mut order = Vec::new();
        for _ in 0..6 {
            let (ticket, domain) = if shares.may_go(one) { (one, 1) } else { (two, 2) };
            turn(&mut shares, ticket, domain);
            order.push(domain);
        }
        assert_eq!(order.iter().filter(|&&d| d == 2).count(), 3, "{order:?}");
        // And once the disk is idle, all is forgotten.
        shares.leave(one);
        shares.leave(one);
        shares.leave(two);
        assert!(!shares.waiting());
        assert!(shares.shares.is_empty());
    }

    #[test]
    fn a_domain_without_a_share_counts_with_the_one_above_it() {
        let mut shares = Shares::new(64).unwrap();
        let person = |domain| [(0, 100), (1, 100), (domain, 100)];
        let below = |domain| [(0, 100), (1, 100), (2, 100), (domain, 10_000)];
        let own = shares.arrive(person(2), 4).unwrap();
        let first = shares.arrive(below(100), 4).unwrap();
        for domain in 101..100 + (SHARES - OWN_KEPT) as u32 {
            assert_ne!(shares.arrive(below(domain), 4), Some(own));
        }
        // One of many below alice's waits as alice, and others find room.
        assert_eq!(shares.arrive(below(999), 4), Some(own));
        let others = (SHARES - shares.shares.len()) as u32;
        for domain in 1000..1000 + others {
            let ticket = shares.arrive(person(domain), 4).unwrap();
            assert_eq!(shares.shares[ticket.0].domain, domain);
        }
        assert_eq!(shares.shares.len(), SHARES);
        let ticket = shares.arrive(person(2000), 4).unwrap();
        assert_eq!(shares.shares[ticket.0].domain, 1);
        // One that comes free is the next domain's, a person's or one
        // below hers.
        shares.leave(first);
        let next = shares.arrive(person(2001), 4).unwrap();
        assert_eq!((next, shares.shares[next.0].domain), (first, 2001));
        assert_eq!(shares.arrive(below(998), 4).map(|t| shares.shares[t.0].domain), Some(2));
    }

    #[test]
    fn virtual_times_move_back_before_they_run_out() {
        let mut shares = Shares::new(1).unwrap();
        let one = shares.arrive(below_root(1, 100), 4).unwrap();
        let two = shares.arrive(below_root(2, 100), 4).unwrap();
        let idle = shares.arrive(below_root(3, 100), 4).unwrap();
        shares.leave(idle);
        let root = shares.shares[one.0].above.unwrap();
        shares.shares[root].clock = REBASE;
        shares.shares[one.0].vtime = REBASE + 1;
        shares.shares[two.0].vtime = REBASE + 7;
        shares.go(one, 1);
        // Moved back by the least, domain 1's start: the order and the gap
        // stay, and the idle share is where the level's time was.
        assert_eq!(shares.shares[root].clock, 0);
        assert_eq!(shares.shares[one.0].vtime, TIME_PER_COST / WEIGHT_DEFAULT);
        assert_eq!(shares.shares[two.0].vtime, 6);
        assert_eq!(shares.shares[idle.0].vtime, 0);
        assert!(!shares.may_go(two), "the disk is full");
        shares.done(one);
        assert!(shares.may_go(two));
    }
}
