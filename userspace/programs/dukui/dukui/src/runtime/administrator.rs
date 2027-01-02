// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app has docd(8) ask an administrator and the programs of the
//! system (ADR 1351), and authd(8) an administrator (ADR 1272), as
//! `cx/administrator.rs` records it: each on a thread of its own, since the
//! person takes their time over a question. In a test each waits for the
//! test's answer.

use std::sync::Arc;
#[cfg(feature = "testing")]
use std::sync::Weak;
use std::thread;

use file_work::administrator::Led;
use file_work::write::Hash;
use tokio::sync::oneshot;

use super::Runtime;
#[cfg(feature = "testing")]
use crate::administrator::Lives;
use crate::chain::{Chain, WorkOf};
use crate::command::uses;
use crate::file::administrator;
use crate::file::service::{Open, OpenLink};
use crate::file::{FileCheck, FileMistake, FileRef, NotChecked, NotSaved, SavedAsAdministrator};
use crate::ids::Address;
use crate::log;
use crate::task::Making;
use crate::{AdministratorPlan, AdministratorsWork, NotAdministered, Origin, UnlockedPage};

/// Who waits for an answer.
#[derive(Debug)]
pub(crate) struct Waits<V, E> {
    pub(crate) tell: oneshot::Sender<Result<V, E>>,
    pub(crate) link: OpenLink,
    /// Alive until the task has ended or is canceled. The receiver of `tell`
    /// goes later than that, on the thread that the task ran on.
    #[cfg(feature = "testing")]
    pub(crate) task: Weak<()>,
}

/// What is asked.
#[derive(Debug)]
pub(crate) enum Asks {
    /// To let the file hold the bytes, if it holds what the app read, which
    /// has the hash `was`.
    Save {
        file: FileRef,
        was: Option<Hash>,
        bytes: Vec<u8>,
        waits: Waits<SavedAsAdministrator, NotSaved>,
    },
    /// To take a save back.
    Undo { saved: SavedAsAdministrator, waits: Waits<SavedAsAdministrator, NotSaved> },
    /// What is wrong with the bytes.
    Check { check: FileCheck, bytes: Vec<u8>, waits: Waits<Vec<FileMistake>, NotChecked> },
    /// To have the plan done.
    Plan { plan: AdministratorPlan, by: By, waits: Waits<(), NotAdministered> },
    /// To let the app change what the system lists for its page.
    Unlock { page: String, by: By, waits: Waits<UnlockedPage, NotAdministered> },
    /// Which plans are done, or were in the last minutes.
    Work { waits: Waits<Vec<AdministratorsWork>, NotAdministered> },
    /// The serial of what the person did last, which the window that sends it
    /// fills in.
    Press { serial: u32, waits: Waits<u32, ()> },
}

/// What led to a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The person, who did something with this serial once the window sends
    /// the plan.
    Person(u32),
    /// The call of a client of this name.
    Client(String),
}

impl<V, E> Waits<V, E> {
    /// Whether the task still waits.
    #[cfg(feature = "testing")]
    fn is_awaited(&self) -> bool {
        self.task.strong_count() > 0 && !self.tell.is_closed()
    }

    /// Answers with what `work` gives. A task that was canceled hears it not.
    fn answer(self, work: impl FnOnce(&OpenLink) -> Result<V, E>) {
        let _ = self.tell.send(work(&self.link));
    }
}

impl Asks {
    /// Whether somebody still waits for the answer.
    #[cfg(feature = "testing")]
    pub(crate) fn is_awaited(&self) -> bool {
        match self {
            Asks::Save { waits, .. } | Asks::Undo { waits, .. } => waits.is_awaited(),
            Asks::Check { waits, .. } => waits.is_awaited(),
            Asks::Plan { waits, .. } => waits.is_awaited(),
            Asks::Unlock { waits, .. } => waits.is_awaited(),
            Asks::Work { waits } => waits.is_awaited(),
            Asks::Press { waits, .. } => waits.is_awaited(),
        }
    }

    /// Has docd do it, and waits for that.
    fn done(self) {
        match self {
            Asks::Save { file, was, bytes, waits } => {
                waits.answer(|link| file.save_as_administrator(was, &bytes, link));
            }
            Asks::Undo { saved, waits } => waits.answer(|link| saved.undo(link)),
            Asks::Check { check, bytes, waits } => {
                waits.answer(|link| administrator::check(check, &bytes, link));
            }
            Asks::Plan { plan, by, waits } => {
                let led = match by {
                    By::Person(serial) => Led::Press(serial),
                    By::Client(name) => Led::Client(name),
                };
                waits.answer(|link| crate::administrator::done(&plan, led, link));
            }
            Asks::Unlock { page, by, waits } => {
                // No page is unlocked for a client's call: `cx.unlock_page`
                // sends none.
                let By::Person(serial) = by else { return };
                match crate::administrator::unlocked(&page, serial, &waits.link) {
                    Ok((page, wait)) => {
                        // A task that was canceled drops the page, which locks
                        // it.
                        let _ = waits.tell.send(Ok(page));
                        wait();
                    }
                    Err(not) => {
                        let _ = waits.tell.send(Err(not));
                    }
                }
            }
            Asks::Work { waits } => waits.answer(crate::administrator::work),
            Asks::Press { serial, waits } => waits.answer(|_| Ok(serial)),
        }
    }
}

impl Runtime {
    /// Has the trusted prompt ask about `plan` for the client's call of
    /// `chain`, before the command that `to` is to run for it does, and hands
    /// `land` what came of it. A call that is given up takes the question
    /// away.
    pub(crate) fn asks_before(
        &mut self,
        to: Address,
        chain: &Arc<Chain>,
        plan: AdministratorPlan,
        land: impl FnOnce(Result<(), NotAdministered>) + 'static,
    ) {
        let Origin::Client(client) = chain.origin() else { return };
        let by = By::Client(client.name().to_owned());
        let (tell, told) = oneshot::channel();
        let open = Open::default();
        #[cfg(feature = "testing")]
        let task = Arc::new(());
        let waits = Waits {
            tell,
            link: open.link(),
            #[cfg(feature = "testing")]
            task: Arc::downgrade(&task),
        };
        let answer = async move {
            // It closes the question if the call is given up.
            let _open = open;
            told.await.unwrap_or(Err(NotAdministered::Gone))
        };
        let land = move |came| {
            #[cfg(feature = "testing")]
            drop(task);
            land(came);
        };
        self.answer_later(to, chain, Making::Awaits(Box::pin(answer)), land);
        chain.note_use(WorkOf::start(), uses::SYSTEM_ELEVATE);
        self.puts(vec![Asks::Plan { plan, by, waits }]);
    }

    /// How many tasks wait for a test's answer, or for it to lock the page
    /// that it unlocked.
    #[cfg(feature = "testing")]
    pub(crate) fn asks_awaited(&self) -> usize {
        let asks = self.asks_for_test.iter().flatten().filter(|ask| ask.is_awaited()).count();
        asks + self.unlocked_for_test.as_ref().map_or(0, Lives::awaited)
    }

    /// Has a test's page be locked once the app dropped it, as authd does when
    /// its connection closes.
    #[cfg(feature = "testing")]
    pub(crate) fn lock_dropped_page(&mut self) {
        self.unlocked_for_test.take_if(|lives| !lives.is_kept());
    }

    /// Puts what `work` asked in the chain `chain`, or keeps it for a test.
    /// In a recording that is played the answers are in the recording. A
    /// plan waits for its window, which knows what the person did last.
    pub(super) fn take_administrator_asks(
        &mut self,
        chain: &Chain,
        work: WorkOf,
        mut asks: Vec<Asks>,
    ) {
        if asks.iter().any(|ask| matches!(ask, Asks::Plan { .. } | Asks::Unlock { .. })) {
            chain.note_use(work, uses::SYSTEM_ELEVATE);
        }
        if self.plays() {
            return;
        }
        let is_plan = |ask: &mut Asks| {
            matches!(ask, Asks::Plan { .. } | Asks::Unlock { .. } | Asks::Press { .. })
        };
        self.plans_asked.extend(asks.extract_if(.., is_plan));
        self.puts(asks);
    }

    /// Whether a plan waits for its window.
    pub(crate) fn has_plans(&self) -> bool {
        !self.plans_asked.is_empty()
    }

    /// Has the plans asked for after what the person did with `serial`.
    pub(crate) fn send_plans(&mut self, serial: u32) {
        let mut asks = std::mem::take(&mut self.plans_asked);
        for ask in &mut asks {
            if let Asks::Plan { by: By::Person(led), .. }
            | Asks::Unlock { by: By::Person(led), .. }
            | Asks::Press { serial: led, .. } = ask
            {
                *led = serial;
            }
        }
        self.puts(asks);
    }

    /// Puts each of `asks` on a thread of its own, or keeps it for a test.
    #[cfg_attr(
        not(feature = "testing"),
        expect(clippy::unused_self, reason = "only a test keeps what is asked")
    )]
    fn puts(&mut self, asks: Vec<Asks>) {
        #[cfg(feature = "testing")]
        if let Some(waiting) = &mut self.asks_for_test {
            for ask in asks {
                match ask {
                    // It asks nobody anything.
                    Asks::Work { waits } => waits.answer(|_| Ok(self.work_for_test.clone())),
                    ask @ Asks::Press { .. } => ask.done(),
                    ask => waiting.push(ask),
                }
            }
            return;
        }
        for ask in asks {
            let asked = thread::Builder::new().name("dukui-asks".to_owned()).spawn(|| ask.done());
            if let Err(error) = asked {
                // What it had goes with it, so the task hears that it failed.
                log::info(format_args!("no thread to ask the system by: {error}"));
            }
        }
    }
}
