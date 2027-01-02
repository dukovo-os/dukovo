// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app's pages keep.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use super::engine::{self, Engine};
use super::source::origin;
use crate::Text;

/// The cookies, the storage and the cache of all of the app's pages but the
/// [private](super::WebSource::private) ones, in the app's own folder. No
/// other app and no browser shares it.
///
/// An app that signs a person out of a site empties it, so that the cookies
/// go with the account:
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::web::WebStore;
///
/// #[derive(Commands)]
/// enum AccountCommand {
///     #[command(internal)]
///     SignOut,
///     #[command(internal)]
///     Cleared(Result<(), Text>),
/// }
///
/// # struct Account;
/// # impl Component for Account {
/// #     type Command = AccountCommand;
/// #     fn view(&self) -> Element<AccountCommand> { button(AccountCommand::SignOut).into_element() }
/// fn run(&mut self, command: AccountCommand, cx: &mut Cx<Self>) {
///     match command {
///         AccountCommand::SignOut => {
///             cx.spawn(WebStore::clear(), AccountCommand::Cleared);
///         }
///         AccountCommand::Cleared(_) => {}
///     }
/// }
/// # }
/// ```
///
/// A page that is open keeps what it has in memory until it goes.
#[derive(Debug)]
pub struct WebStore(());

impl WebStore {
    /// Empties it.
    pub fn clear() -> Clearing {
        Clearing::of(None)
    }

    /// Empties what the pages of the origin `address`, such as
    /// `https://learn.example.org`, keep there.
    pub fn clear_origin(address: impl Into<String>) -> Clearing {
        match origin(&address.into()) {
            Some(origin) => Clearing::of(Some(origin)),
            // No page is of it, so nothing is kept for it.
            None => Clearing { asks: None, answer: Arc::new(Mutex::new(Answer::nothing_kept())) },
        }
    }
}

/// A store on its way to be empty, for `cx.spawn`.
#[must_use = "it does nothing until a task runs it: `cx.spawn(WebStore::clear(), ..)`"]
pub struct Clearing {
    /// Which engine is to do it, until it is asked.
    asks: Option<(Arc<dyn Engine>, Option<String>)>,
    answer: Arc<Mutex<Answer>>,
}

#[derive(Default)]
struct Answer {
    came: Option<Result<(), Text>>,
    waker: Option<Waker>,
}

impl Answer {
    fn nothing_kept() -> Answer {
        Answer { came: Some(Ok(())), waker: None }
    }
}

fn lock(answer: &Mutex<Answer>) -> MutexGuard<'_, Answer> {
    answer.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Clearing {
    fn of(origin: Option<String>) -> Clearing {
        Clearing { asks: Some((engine::of_app(), origin)), answer: Arc::default() }
    }
}

impl Future for Clearing {
    type Output = Result<(), Text>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some((engine, origin)) = self.asks.take() {
            let answer = Arc::clone(&self.answer);
            let done = move |came| {
                let mut answer = lock(&answer);
                answer.came = Some(came);
                if let Some(waker) = answer.waker.take() {
                    waker.wake();
                }
            };
            engine.clear(origin, Box::new(done));
        }
        let mut answer = lock(&self.answer);
        if let Some(came) = answer.came.take() {
            return Poll::Ready(came);
        }
        answer.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

impl fmt::Debug for Clearing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Clearing").finish_non_exhaustive()
    }
}
