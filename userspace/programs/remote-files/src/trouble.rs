// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why a computer was not connected to: what it wants to know first, or
//! what went wrong.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use file_work::network::{Say, State, Why};
use folder_server::Errno;

/// Why there is no connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The computer wants a name and a password.
    SignIn {
        /// Whether it did not take those it was given.
        is_wrong: bool,
    },
    /// It takes a key of the person's that is sealed.
    Passphrase {
        /// The key's file.
        key: String,
        /// Whether what was tried did not open it.
        is_wrong: bool,
    },
    /// The person has not met it before.
    HostKey {
        /// The fingerprint of its key.
        fingerprint: String,
        /// The key's kind.
        kind: String,
        /// Whether it had a key of a kind that nothing here can check.
        has_another: bool,
    },
    /// It failed.
    Failed(Why),
}

impl Trouble {
    /// One that nothing but the log has words for.
    #[must_use]
    // By value, as `map_err` gives it.
    #[allow(clippy::needless_pass_by_value)]
    pub fn other(why: impl ToString) -> Trouble {
        Trouble::Failed(Why::Other(why.to_string()))
    }

    /// The trouble of a call that failed with `error`, once the computer had
    /// been reached.
    #[must_use]
    pub fn of(error: Errno) -> Trouble {
        Trouble::Failed(match error {
            libc::EACCES | libc::EPERM => Why::Refused,
            libc::ENOENT | libc::ENOTDIR => Why::NoFolder,
            error if folder_server::is_lost(error) => Why::NoAnswer,
            error => Why::Other(io::Error::from_raw_os_error(error).to_string()),
        })
    }

    /// The error that a program sees which looks into the place.
    #[must_use]
    pub fn errno(&self) -> Errno {
        match self {
            Trouble::SignIn { .. }
            | Trouble::Passphrase { .. }
            | Trouble::HostKey { .. }
            | Trouble::Failed(
                Why::Refused | Why::OnlyAdministrators | Why::OtherHostKey { .. } | Why::TurnedOff,
            ) => libc::EACCES,
            Trouble::Failed(Why::NoComputer | Why::NoAnswer | Why::NotOffered) => {
                libc::EHOSTUNREACH
            }
            Trouble::Failed(Why::NoFolder | Why::NoPlace) => libc::ENOENT,
            Trouble::Failed(Why::TooOld) => libc::EPROTONOSUPPORT,
            Trouble::Failed(Why::Other(_)) => libc::EIO,
        }
    }

    /// Whether the computer asks who the person is.
    #[must_use]
    pub fn asks_who(&self) -> bool {
        !matches!(self, Trouble::Failed(_))
    }

    /// How a place stands that this keeps from being reached. Another key
    /// than the computer had is told to who asks to connect again.
    #[must_use]
    pub fn state(&self) -> State {
        if self.asks_who() { State::AsksWho } else { State::Unreachable }
    }

    /// What is answered to who asked to connect: `name` is the one to sign in
    /// with, and `guests` whether the computer lets guests in.
    #[must_use]
    pub fn said(self, name: &str, guests: bool) -> Say {
        match self {
            Trouble::SignIn { is_wrong } => Say::SignIn { name: name.into(), is_wrong, guests },
            Trouble::Passphrase { key, is_wrong } => Say::Passphrase { key, is_wrong },
            Trouble::HostKey { fingerprint, kind, has_another } => {
                Say::HostKey { fingerprint, kind, has_another }
            }
            Trouble::Failed(why) => Say::Failed(why),
        }
    }
}

/// The trouble that a place's files had when they connected again by
/// themselves, which the error of their call does not tell. A clone is the
/// same.
#[derive(Clone, Default)]
pub struct Again(Arc<Mutex<Option<Trouble>>>);

impl Again {
    /// Notes how the last try ended.
    pub fn note(&self, trouble: Option<Trouble>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = trouble;
    }

    /// The trouble of the last try, once.
    #[must_use]
    pub fn take(&self) -> Option<Trouble> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}
