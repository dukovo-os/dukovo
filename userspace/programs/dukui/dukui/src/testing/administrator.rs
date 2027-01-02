// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The administrator of a test (ADR 1351): the system's question about a file
//! that the app saves with `cx.save_as_administrator` or about a plan of
//! `cx.as_administrator` (ADR 1272), the person's answer, and what the
//! program that reads a file says of a text.
//!
//! Which files need one, the test says by [`TestFile::is_saved_by`].

use std::fs;

use super::{TestApp, TestFile};
use crate::administrator::Lives;
use crate::file::administrator::said;
use crate::file::{
    FileCheck, FileMistake, FileRef, FileSaving, NotChecked, NotSaved, SavedAsAdministrator,
};
use crate::runtime::administrator::{Asks, By};
use crate::{AdministratorPlan, AdministratorsWork, NotAdministered, UnlockedPage};

/// What the person is asked to say yes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdministratorQuestion {
    /// That the file holds these bytes.
    Save(FileRef, Vec<u8>),
    /// That the file holds again what it did before it was saved so.
    Undo(SavedAsAdministrator),
    /// That this is done, which `cx.as_administrator` asked for.
    Plan {
        /// The plan.
        plan: AdministratorPlan,
        /// The AI client whose call led to it, which the question names.
        client: Option<String>,
    },
    /// That the app may change what the system lists for this page, which
    /// `cx.unlock_page` asked for.
    Page(String),
}

/// What the files that were saved held before, by the numbers of the saves.
pub(crate) type Before = Vec<Vec<u8>>;

impl TestFile {
    /// Has the file be one that is saved as `saving` says, as
    /// [`FileRef::saving`] tells the app.
    #[must_use]
    pub fn is_saved_by(self, saving: FileSaving) -> TestFile {
        said::is_saved_by(self.path(), saving);
        self
    }
}

impl TestApp {
    /// The question that is open before the person, if one is.
    pub fn administrator_question(&mut self) -> Option<AdministratorQuestion> {
        self.waiting_ask(|ask| match ask {
            Asks::Save { file, bytes, .. } => {
                Some(AdministratorQuestion::Save(file.clone(), bytes.clone()))
            }
            Asks::Undo { saved, .. } => Some(AdministratorQuestion::Undo(saved.clone())),
            Asks::Plan { plan, by, .. } => {
                let client = match by {
                    By::Person(_) => None,
                    By::Client(name) => Some(name.clone()),
                };
                Some(AdministratorQuestion::Plan { plan: plan.clone(), client })
            }
            Asks::Unlock { page, .. } => Some(AdministratorQuestion::Page(page.clone())),
            Asks::Check { .. } | Asks::Work { .. } | Asks::Press { .. } => None,
        })
        .map(|(_, question)| question)
    }

    /// Answers the question that is open: with a yes, by which the file is
    /// written, or with why it is not.
    ///
    /// # Panics
    ///
    /// When no question about a file is open, or the file cannot be written.
    pub fn answer_administrator(&mut self, answer: Result<(), NotSaved>) {
        let is_question =
            |ask: &Asks| matches!(ask, Asks::Save { .. } | Asks::Undo { .. }).then_some(());
        let Some((at, ())) = self.waiting_ask(is_question) else {
            panic!("no administrator is asked: `cx.save_as_administrator` asks one");
        };
        let runtime = self.engine_mut().host.runtime_mut();
        let ask = runtime.asks_for_test.as_mut().expect("a test's app").remove(at);
        let (file, bytes, waits) = match ask {
            Asks::Save { file, bytes, waits, .. } => (file, bytes, waits),
            Asks::Undo { saved, waits } => {
                let act = usize::try_from(saved.act()).expect("a number of the test's");
                (saved.file().clone(), runtime.saved_for_test[act].clone(), waits)
            }
            _ => unreachable!("it was passed over"),
        };
        let saved = answer.map(|()| {
            let path = file.path();
            let before = fs::read(&path).expect("the file that was saved");
            fs::write(&path, bytes).expect("a file that the test can write");
            runtime.saved_for_test.push(before);
            SavedAsAdministrator::new(file, runtime.saved_for_test.len() as u64 - 1)
        });
        // A task that was canceled hears no answer.
        let _ = waits.tell.send(saved);
        self.settle_work();
    }

    /// Answers the question about a plan that is open, as what came of it: a
    /// yes by which it was done, `NotAdministered::Canceled` for a no,
    /// `NotNow` where nobody could be asked, `Gone` where the system went.
    ///
    /// ```no_run
    /// # use dukui::NotAdministered;
    /// # fn test(app: &mut dukui::testing::TestApp) {
    /// app.answer_plan(Ok(()));
    /// app.answer_plan(Err(NotAdministered::Canceled));
    /// app.answer_plan(Err(NotAdministered::NotNow));
    /// app.answer_plan(Err(NotAdministered::Gone));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// When no question about a plan is open.
    pub fn answer_plan(&mut self, answer: Result<(), NotAdministered>) {
        let is_plan = |ask: &Asks| matches!(ask, Asks::Plan { .. }).then_some(());
        let Some((at, ())) = self.waiting_ask(is_plan) else {
            panic!("no plan is asked about: `cx.as_administrator` asks about one");
        };
        let runtime = self.engine_mut().host.runtime_mut();
        let ask = runtime.asks_for_test.as_mut().expect("a test's app").remove(at);
        if let Asks::Plan { waits, .. } = ask {
            let _ = waits.tell.send(answer);
        }
        self.settle_work();
    }

    /// Answers the question about a page that is open. A yes unlocks it until
    /// the app or [`TestApp::lock_page`] locks it. Each plan is a question of
    /// the test's still, which says what came of it.
    ///
    /// # Panics
    ///
    /// When no question about a page is open.
    pub fn answer_page(&mut self, answer: Result<(), NotAdministered>) {
        let is_page = |ask: &Asks| matches!(ask, Asks::Unlock { .. }).then_some(());
        let Some((at, ())) = self.waiting_ask(is_page) else {
            panic!("no page is asked about: `cx.unlock_page` asks about one");
        };
        let runtime = self.engine_mut().host.runtime_mut();
        let ask = runtime.asks_for_test.as_mut().expect("a test's app").remove(at);
        if let Asks::Unlock { waits, .. } = ask {
            let page = answer.map(|()| {
                let (page, lives) = UnlockedPage::new(None);
                runtime.unlocked_for_test = Some(lives);
                page
            });
            let _ = waits.tell.send(page);
        }
        self.settle_work();
    }

    /// Has the system lock the page that [`TestApp::answer_page`] unlocked, as
    /// it does five minutes after the last change.
    pub fn lock_page(&mut self) {
        self.engine_mut().host.runtime_mut().unlocked_for_test = None;
        self.settle_work();
    }

    /// Whether the app keeps the page unlocked that [`TestApp::answer_page`]
    /// unlocked.
    pub fn is_page_unlocked(&mut self) -> bool {
        let unlocked = &self.engine_mut().host.runtime_mut().unlocked_for_test;
        unlocked.as_ref().is_some_and(Lives::is_kept)
    }

    /// Has `work` be what `cx.administrators_work` finds from now on: before
    /// the app starts, what its first window finds.
    pub fn set_administrators_work(&mut self, work: Vec<AdministratorsWork>) {
        match &mut self.engine {
            Some(engine) => engine.host.runtime_mut().work_for_test = work,
            None => self.work = work,
        }
    }

    /// The check that waits, and the text it is of.
    pub fn check_question(&mut self) -> Option<(FileCheck, Vec<u8>)> {
        self.waiting_ask(|ask| match ask {
            Asks::Check { check, bytes, .. } => Some((check.clone(), bytes.clone())),
            _ => None,
        })
        .map(|(_, question)| question)
    }

    /// Answers the check that waits as the program that reads the file does.
    ///
    /// # Panics
    ///
    /// When none waits.
    pub fn answer_check(&mut self, answer: Result<Vec<FileMistake>, NotChecked>) {
        let is_check = |ask: &Asks| matches!(ask, Asks::Check { .. }).then_some(());
        let Some((at, ())) = self.waiting_ask(is_check) else {
            panic!("no check waits: `cx.check_file` asks for one");
        };
        let runtime = self.engine_mut().host.runtime_mut();
        let ask = runtime.asks_for_test.as_mut().expect("a test's app").remove(at);
        if let Asks::Check { waits, .. } = ask {
            let _ = waits.tell.send(answer);
        }
        self.settle_work();
    }

    /// The first question somebody still waits for that `is` gives something
    /// of, and its place.
    fn waiting_ask<Q>(&mut self, is: impl Fn(&Asks) -> Option<Q>) -> Option<(usize, Q)> {
        self.settle_work();
        let asks = self.engine_mut().host.runtime_mut().asks_for_test.as_mut()?;
        asks.retain(Asks::is_awaited);
        asks.iter().enumerate().find_map(|(at, ask)| Some((at, is(ask)?)))
    }
}
