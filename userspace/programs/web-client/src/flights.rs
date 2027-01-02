// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One request at a time for one address: who asks for what somebody is
//! already asking for waits and gets the same answer.
//!
//! The one who came first asks. If that task is canceled, the next that waits
//! asks in its place, so that nobody's answer depends on another's patience.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};

use crate::answer::Answer;
use crate::problem::Problem;

/// What is asked for. Two are the same only when all that the server sees is
/// the same, its secrets too, which stay in memory for as long as the request
/// does.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Asked {
    pub(crate) address: String,
    pub(crate) account: Option<String>,
    pub(crate) headers: Vec<(HeaderName, HeaderValue)>,
    pub(crate) most: u64,
    pub(crate) not_older_than: Duration,
}

/// A request that is on its way, and its answer once it is there.
type Flight = tokio::sync::Mutex<Option<Result<Answer, Problem>>>;

/// The requests that are on their way.
#[derive(Default)]
pub(crate) struct Flights(Mutex<HashMap<Asked, Weak<Flight>>>);

impl Flights {
    /// The answer to `asked`, which `ask` gets unless somebody else does.
    pub(crate) async fn join(
        &self,
        asked: Asked,
        ask: impl Future<Output = Result<Answer, Problem>>,
    ) -> Result<Answer, Problem> {
        let flight = self.flight(&asked);
        let mut landed = flight.lock().await;
        if let Some(answer) = &*landed {
            return answer.clone();
        }
        let answer = ask.await;
        *landed = Some(answer.clone());
        // Who asks from here on wants to know what is so then.
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&asked);
        answer
    }

    fn flight(&self, asked: &Asked) -> Arc<Flight> {
        let mut flights = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(flight) = flights.get(asked).and_then(Weak::upgrade) {
            return flight;
        }
        // Those that were canceled are still listed.
        flights.retain(|_, flight| flight.strong_count() > 0);
        let flight = Arc::new(Flight::default());
        flights.insert(asked.clone(), Arc::downgrade(&flight));
        flight
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::*;

    fn asked(address: &str) -> Asked {
        let (address, not_older_than) = (address.to_owned(), Duration::ZERO);
        Asked { address, account: None, headers: Vec::new(), most: 1, not_older_than }
    }

    #[tokio::test]
    async fn what_was_canceled_is_not_remembered_with_its_secrets() {
        let flights = Flights::default();
        for address in ["https://a.example/?token=1", "https://a.example/?token=2"] {
            let canceled = flights.join(asked(address), pending());
            assert!(tokio::time::timeout(Duration::from_millis(1), canceled).await.is_err());
        }
        let listed = flights.0.lock().unwrap();
        assert_eq!(listed.len(), 1, "the next one clears away those before it");
    }
}
