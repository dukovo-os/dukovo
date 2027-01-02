// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When an answer that is kept is given, and which answers are kept. How a
//! file of one is written and read is `store.rs`'s.

use super::Request;
use crate::answer::{Answer, Freshness};
use crate::problem::Problem;
use crate::store::{self, Key, Store};

impl Request {
    /// The answer that is kept, if that is enough or nothing better is to be
    /// had, and else the server's.
    pub(super) async fn kept_or_asked(&self) -> Result<Answer, Problem> {
        let Some((store, key)) = self.place()? else { return self.whole(&[]).await };
        let clock = &self.client.shared.clock;
        let kept = store.read(&key).await.filter(|kept| kept.body.len() as u64 <= self.most);
        let Some(kept) = kept else {
            let answer = self.whole(&[]).await?;
            self.keep(&answer, store, &key).await;
            return Ok(answer);
        };
        let given = |from, headers, freshness| {
            Ok(Answer { from, status: 200, headers, body: kept.body.clone(), freshness })
        };
        // One that was checked at a time to come was so by a clock that was
        // wrong, which says nothing of its age.
        let age = clock.now().duration_since(kept.checked);
        if age.is_ok_and(|age| age < self.not_older_than) {
            let freshness = Freshness::Kept { checked: kept.checked, because: None };
            return given(self.url.clone()?, kept.headers, freshness);
        }
        match self.whole(&store::conditions(&kept.headers)).await {
            Ok(answer) if answer.status == 304 => {
                let headers = store::brought_up_to_date(&kept.headers, &answer.headers);
                if store::is_news(&kept.headers, &headers) {
                    store.write(&key, &headers, kept.body.clone(), clock.now()).await;
                } else {
                    store.still_holds(&key, clock.now()).await;
                }
                given(answer.from, headers, Freshness::Unchanged)
            }
            Ok(answer) => {
                self.keep(&answer, store, &key).await;
                Ok(answer)
            }
            Err(problem) if problem.is_no_answer() => {
                let freshness = Freshness::Kept { checked: kept.checked, because: Some(problem) };
                given(self.url.clone()?, kept.headers, freshness)
            }
            Err(problem) => {
                // It is gone, or no longer for this account to see, so it is
                // not shown either when the network is away.
                if matches!(problem.status(), Some(403 | 404 | 410 | 451)) {
                    store.remove(&key).await;
                }
                Err(problem)
            }
        }
    }

    /// Keeps `answer`, or removes what was kept in its place. Only a 200 has
    /// something to show a second time. One that came from another address is
    /// not kept, as the links in it start there and its own address is in no
    /// file; and neither is one that repeats what the request was signed with.
    async fn keep(&self, answer: &Answer, store: &Store, key: &Key) {
        if answer.status != 200
            || self.url.as_ref() != Ok(&answer.from)
            || answer.repeats(&self.secrets)
        {
            return store.remove(key).await;
        }
        let now = self.client.shared.clock.now();
        store.write(key, &answer.headers, answer.body.clone(), now).await;
    }

    /// Where the answer is kept, or nothing if it is not: the client keeps
    /// none, or nobody said whose it is.
    fn place(&self) -> Result<Option<(&Store, Key)>, Problem> {
        let Some(store) = &self.client.shared.store else { return Ok(None) };
        let has_secret = !self.secrets.is_empty();
        if has_secret && self.account.is_none() || self.headers.contains_key("range") {
            return Ok(None);
        }
        let url = self.url.clone()?;
        Ok(Some((store, store.key(self.account.as_deref(), url.as_str(), &self.headers))))
    }
}
