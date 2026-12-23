// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What keeps the drafts of reports ([`super::drafts`], ADR 0568) and of
//! hardware profiles ([`super::profiles`], ADR 0750) in memory between the
//! moment a person reads one and the moment they send it.
//!
//! A draft is kept by a random 128-bit ID, for its owner's user ID alone,
//! with the SHA-256 of its text as it stands. Sending, reading and changing
//! one name both: an ID that is not the asker's, or has ended, is RPT-101;
//! a hash that is not the text's now is RPT-102, the text having changed
//! since the person read it. At most [`EACH`] drafts are kept for a person
//! and [`ALL`] in all, each for [`MINUTES`] minutes from its last change; a
//! newer draft past either limit pushes out the oldest, and a restart
//! forgets them all.

use std::sync::{Mutex, PoisonError};

use ring::rand::{SecureRandom, SystemRandom};

use super::server::hex;

/// How long a draft is kept after it was made or last changed.
pub const MINUTES: u64 = 60;
/// The most drafts kept for one person.
pub const EACH: usize = 8;
/// The most drafts kept in all.
pub const ALL: usize = 64;

/// The refusal for a draft that is not kept for the asker.
pub const ENDED: &str = "That draft has ended: draft it again (RPT-101)";

/// What a person is answered about a draft: the text they read, with its
/// hash and the draft's ID.
pub trait Answer: Clone {
    /// The refusal for a hash that is not the text's now, RPT-102.
    const NOT_READ: &'static str;

    /// Gives the draft its ID.
    fn name(&mut self, id: &str);
    /// The SHA-256 of [`Answer::text`], in hex.
    fn sha256(&self) -> &str;
    /// The exact text that would be sent.
    fn text(&self) -> &str;
}

/// A draft kept.
#[derive(Debug)]
struct Kept<B, A> {
    id: String,
    user: u32,
    /// The order it was made in, to push out the oldest.
    made: u64,
    /// When it ends, in seconds since 1970.
    until: u64,
    /// What its text is made from, whatever was changed.
    base: B,
    /// The answer for the text as it stands.
    answer: A,
}

/// Drafts made from a `B` and answered as an `A`.
#[derive(Debug)]
pub struct Keeper<B, A> {
    kept: Mutex<Vec<Kept<B, A>>>,
    /// How many drafts were made, for their order.
    made: Mutex<u64>,
}

impl<B, A> Default for Keeper<B, A> {
    fn default() -> Keeper<B, A> {
        Keeper { kept: Mutex::default(), made: Mutex::default() }
    }
}

/// A draft taken out to be sent, which is put back if it cannot be.
#[derive(Debug)]
pub struct Taken<B, A>(Kept<B, A>);

impl<B, A: Answer> Taken<B, A> {
    /// The text it holds.
    pub fn text(&self) -> &str {
        self.0.answer.text()
    }

    /// What it was drafted from.
    pub fn base(&self) -> &B {
        &self.0.base
    }
}

impl<B: Clone, A: Answer> Keeper<B, A> {
    /// Keeps a new draft of `base` for `user`, whose text `answer` has, and
    /// gives the answer with its ID.
    ///
    /// # Errors
    ///
    /// When no random ID can be made.
    pub fn add(&self, user: u32, base: B, mut answer: A, now: u64) -> Result<A, String> {
        let mut bytes = [0u8; 16];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| String::from("reportd cannot make a draft's ID: no random bytes"))?;
        let id = hex(&bytes);
        answer.name(&id);
        let made = {
            let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
            *made += 1;
            *made
        };
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|draft| draft.until > now);
        while kept.iter().filter(|draft| draft.user == user).count() >= EACH {
            drop_oldest(&mut kept, Some(user));
        }
        while kept.len() >= ALL {
            drop_oldest(&mut kept, None);
        }
        kept.push(Kept { id, user, made, until: now + MINUTES * 60, base, answer: answer.clone() });
        Ok(answer)
    }

    /// Makes the text of `user`'s draft anew with `make`, from what it was
    /// drafted from, keeps the result and gives it. `named` is the draft's
    /// ID and the hash its text must have now. The draft's minutes start
    /// again.
    ///
    /// # Errors
    ///
    /// RPT-101, RPT-102, and what `make` refuses.
    pub fn change(
        &self,
        user: u32,
        named: (&str, &str),
        now: u64,
        make: impl FnOnce(&B) -> Result<A, String>,
    ) -> Result<A, String> {
        // Made with the lock let go, since it reads up to a report's whole
        // text; a change made meanwhile is a hash that no longer matches,
        // as a page that read an older text gets.
        let base = self.with(user, named, now, |kept| kept.base.clone())?;
        let mut answer = make(&base)?;
        answer.name(named.0);
        self.with(user, named, now, |kept| {
            kept.answer = answer.clone();
            kept.until = now + MINUTES * 60;
        })?;
        Ok(answer)
    }

    /// The text of `user`'s draft `id`, whose hash must be `sha256`.
    ///
    /// # Errors
    ///
    /// RPT-101 and RPT-102.
    pub fn text(&self, user: u32, id: &str, sha256: &str, now: u64) -> Result<String, String> {
        self.with(user, (id, sha256), now, |kept| kept.answer.text().to_string())
    }

    /// Takes `user`'s draft `id`, whose hash must be `sha256`, out of those
    /// kept, to send it: it is put back with [`Keeper::put_back`] if it
    /// cannot be queued, so that a second send of it is RPT-101 only once
    /// it is.
    ///
    /// # Errors
    ///
    /// RPT-101 and RPT-102.
    pub fn take(&self, user: u32, id: &str, sha256: &str, now: u64) -> Result<Taken<B, A>, String> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|draft| draft.until > now);
        let at = find(&kept, user, (id, sha256))?;
        Ok(Taken(kept.remove(at)))
    }

    /// Puts back a draft that was taken and could not be queued.
    pub fn put_back(&self, taken: Taken<B, A>) {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).push(taken.0);
    }

    /// Does `then` with the draft of `user` that `named` names.
    fn with<T>(
        &self,
        user: u32,
        named: (&str, &str),
        now: u64,
        then: impl FnOnce(&mut Kept<B, A>) -> T,
    ) -> Result<T, String> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|draft| draft.until > now);
        let at = find(&kept, user, named)?;
        Ok(then(&mut kept[at]))
    }

    /// How many drafts are kept, ended or not.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

/// Where the draft of `user` with the ID and the hash named is in `kept`. A
/// draft of another person is not told from one that is not kept.
fn find<B, A: Answer>(
    kept: &[Kept<B, A>],
    user: u32,
    (id, sha256): (&str, &str),
) -> Result<usize, String> {
    let at = kept
        .iter()
        .position(|draft| draft.user == user && draft.id == id)
        .ok_or_else(|| ENDED.to_string())?;
    if !sha256.is_empty() && kept[at].answer.sha256() == sha256 {
        Ok(at)
    } else {
        Err(A::NOT_READ.to_string())
    }
}

/// Drops the oldest draft of `user`, or of anyone.
fn drop_oldest<B, A>(kept: &mut Vec<Kept<B, A>>, user: Option<u32>) {
    let oldest = kept
        .iter()
        .enumerate()
        .filter(|(_, draft)| user.is_none_or(|user| draft.user == user))
        .min_by_key(|(_, draft)| draft.made)
        .map(|(at, _)| at);
    if let Some(at) = oldest {
        kept.remove(at);
    }
}
