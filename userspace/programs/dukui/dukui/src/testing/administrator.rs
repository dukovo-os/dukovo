// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The administrator of a test (ADR 1351): the system's question about a file
//! that the app saves with `cx.save_as_administrator`, the person's answer,
//! and what the program that reads a file says of a text.
//!
//! Which files need one, the test says by [`TestFile::is_saved_by`].

use std::fs;

use super::{TestApp, TestFile};
use crate::file::administrator::said;
use crate::file::{
    FileCheck, FileMistake, FileRef, FileSaving, NotChecked, NotSaved, SavedAsAdministrator,
};
use crate::runtime::administrator::Asks;

/// What the person is asked to say yes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdministratorQuestion {
    /// That the file holds these bytes.
    Save(FileRef, Vec<u8>),
    /// That the file holds again what it did before it was saved so.
    Undo(SavedAsAdministrator),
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
            Asks::Check { .. } => None,
        })
        .map(|(_, question)| question)
    }

    /// Answers the question that is open: with a yes, by which the file is
    /// written, or with why it is not.
    ///
    /// # Panics
    ///
    /// When no question is open, or the file cannot be written.
    pub fn answer_administrator(&mut self, answer: Result<(), NotSaved>) {
        let is_question = |ask: &Asks| (!matches!(ask, Asks::Check { .. })).then_some(());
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
            Asks::Check { .. } => unreachable!("it was passed over"),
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
