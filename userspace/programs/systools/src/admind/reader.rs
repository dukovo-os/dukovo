// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who reads what was done (ADR 1150). Every signed-in person reads the
//! tasks and the journal, whose rows are the machine's, but for those of a
//! private action ([`Registered::private`]): what a person does in their
//! own session, or an administrator to a container, whose command may hold
//! what is theirs alone, as a value of its environment. Such a task or
//! change is for the person who asked for it and for administrators.
//!
//! An action the console no longer has counts as private: it may have been
//! one.

use super::actions::Registered;
use super::journal::PUT_BACK_ID;
use super::shared::Shared;
use super::store::changes::Change;
use super::store::tasks::Task;
use super::who::{self, Account};

/// A person who reads the tasks and the journal.
#[derive(Debug)]
pub struct Reader {
    /// The account's name.
    name: String,
    /// Whether they are an administrator, as the account files said when
    /// they began to read.
    admin: bool,
}

impl Reader {
    /// The reader whose account is `name`: a session's person, or a token's
    /// owner. One whose account cannot be read is no administrator.
    pub fn of(shared: &Shared, name: &str) -> Reader {
        let admin = who::read(&shared.accounts, Account::Name(name)).is_ok_and(|who| who.admin);
        Reader { name: name.to_string(), admin }
    }

    /// Whether they are an administrator.
    pub fn is_admin(&self) -> bool {
        self.admin
    }

    /// Whether they read `task`, one of `actions`.
    pub fn task(&self, actions: &[&dyn Registered], task: &Task) -> bool {
        self.reads(actions, &task.who, &task.action)
    }

    /// Whether they read `change`: one made by hand, or by putting another
    /// back, is of no action, and is the machine's.
    pub fn change(&self, actions: &[&dyn Registered], change: &Change) -> bool {
        match change.action.as_deref() {
            None | Some(PUT_BACK_ID) => true,
            Some(action) => self.reads(actions, &change.who, action),
        }
    }

    /// Whether they read what `who` did with the action `id`.
    fn reads(&self, actions: &[&dyn Registered], who: &str, id: &str) -> bool {
        self.admin
            || self.name == who
            || actions.iter().any(|action| action.id() == id && !action.private())
    }
}
