// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who reads what was done (ADR 1150). Every signed-in person reads the
//! tasks and the journal, whose rows are the machine's, but for those of a
//! private action ([`Registered::private`]): what a person does in their
//! own session, or an administrator to a container, whose command may hold
//! what is theirs alone, as a value of its environment. Such a task or
//! change is for the account that asked for it and for administrators.
//!
//! Each task and change keeps who reads it, its [`Audience`], from when it
//! was made. [`Reader::reads`] is the rule, and the store's lists ask the
//! same of their rows in SQL.
//!
//! [`Registered::private`]: super::actions::Registered::private

use super::shared::Shared;
use super::who::{self, Account};

/// Who reads a task or a change. That of a person who asks for something is
/// [`Asker::audience`](super::caller::Asker::audience); the default is a row
/// of no person's and no private action, which everyone reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Audience {
    /// The number of the account that asked for it, where it is known. The
    /// number and not the name, which a rename or a new account can give to
    /// another person.
    pub uid: Option<u32>,
    /// Whether it is of a private action.
    pub private: bool,
}

/// A person who reads the tasks and the journal, as the account files said
/// when they began to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// An administrator, who reads everything.
    Administrator,
    /// Anyone else, by their account's number. One whose account cannot be
    /// read has none, and reads what everyone does.
    Person(Option<u32>),
}

impl Reader {
    /// The reader whose account is `name`: a session's person, or a token's
    /// owner.
    pub fn of(shared: &Shared, name: &str) -> Reader {
        match who::read(&shared.accounts, Account::Name(name)) {
            Ok(who) if who.admin => Reader::Administrator,
            Ok(who) => Reader::Person(Some(who.uid)),
            Err(_) => Reader::Person(None),
        }
    }

    /// Whether they are an administrator.
    pub fn is_admin(self) -> bool {
        self == Reader::Administrator
    }

    /// The number that makes a private row their own. An administrator's is
    /// not needed: they read every row.
    pub fn uid(self) -> Option<u32> {
        match self {
            Reader::Administrator => None,
            Reader::Person(uid) => uid,
        }
    }

    /// Whether they read a row for `audience`.
    pub fn reads(self, audience: Audience) -> bool {
        self.is_admin() || !audience.private || (self.uid().is_some() && self.uid() == audience.uid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_row_is_for_its_account_s_number_and_administrators() {
        let private = |uid| Audience { uid, private: true };
        let bob = Reader::Person(Some(1001));
        assert!(bob.reads(private(Some(1001))));
        assert!(!bob.reads(private(Some(1002))));
        assert!(!bob.reads(private(None)));
        // One who has no number is not the one of a row that has none.
        let gone = Reader::Person(None);
        assert!(!gone.reads(private(None)) && !gone.reads(private(Some(1001))));
        assert!(Reader::Administrator.reads(private(None)));
        for reader in [bob, gone, Reader::Administrator] {
            assert!(reader.reads(Audience { uid: Some(1002), private: false }));
            assert!(reader.reads(Audience::default()));
        }
    }
}
