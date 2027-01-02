// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each side leaves out for a peer of an older version (the crate's
//! "Versions").

use crate::{Client, End, FromApp, Go, Held, Shown, ToApp};

#[cfg(test)]
mod tests;

/// The first version whose messages say more of a call than the manifest does:
/// `stricter`, `acts`, `by_prompt`, `may_act`, `key`, `hold` and `declined`, and
/// what an app holds for a page.
const SAYS_MORE: u32 = 2;

impl ToApp {
    /// This message as an app that speaks `version` reads it. One that has no
    /// word for a hold ends the work: that is what the person's stop asks of
    /// it at least.
    #[must_use]
    pub fn in_version(self, version: u32) -> ToApp {
        if version >= SAYS_MORE {
            return self;
        }
        match self {
            ToApp::Call(mut call) => {
                call.client = call.client.in_version(version);
                ToApp::Call(call)
            }
            ToApp::Run { call, said_yes_to, .. } => ToApp::Run { call, said_yes_to, may_act: None },
            ToApp::Hold { call } => ToApp::Cancel { call },
            same => same,
        }
    }
}

impl FromApp {
    /// This message as a service that speaks `version` reads it.
    #[must_use]
    pub fn in_version(self, version: u32) -> FromApp {
        if version >= SAYS_MORE {
            return self;
        }
        match self {
            FromApp::Ready { call, shown } => {
                FromApp::Ready { call, shown: shown.in_version(version) }
            }
            FromApp::Ended { call, end, touched } => {
                FromApp::Ended { call, end: end.in_version(version), touched }
            }
            FromApp::Ask(mut ask) => {
                ask.held = ask.held.in_version(version);
                FromApp::Ask(ask)
            }
            same => same,
        }
    }
}

impl Shown {
    /// These words as a service that speaks `version` reads them. Its card's
    /// yes has the digest of what it read, so an app compares that with the
    /// digest of these.
    ///
    /// What is left out here made the question stricter or named what the
    /// desktop does, so an app first asks [`Shown::is_asked_whole`].
    #[must_use]
    pub fn in_version(self, version: u32) -> Shown {
        if version >= SAYS_MORE {
            return self;
        }
        Shown { stricter: None, acts: Vec::new(), by_prompt: false, ..self }
    }

    /// Whether a service that speaks `version` has the person asked all that
    /// these words want, for a call it gave with `go`: else the app refuses
    /// the call. A service of version 1 asks by the class of the action. Its
    /// card is a yes to this one call however strict it is, but it takes no
    /// words for a call that it let run, and has no leave for what the
    /// desktop does. Where the trusted prompt would ask alone, its card comes
    /// first.
    #[must_use]
    pub fn is_asked_whole(&self, version: u32, go: Go) -> bool {
        let by_class = self.stricter.is_none() && !self.by_prompt;
        version >= SAYS_MORE || (self.acts.is_empty() && (go == Go::Ask || by_class))
    }
}

impl Client {
    fn in_version(self, version: u32) -> Client {
        if version >= SAYS_MORE { self } else { Client { key: String::new(), ..self } }
    }
}

impl End {
    fn in_version(self, version: u32) -> End {
        match self {
            End::Declined if version < SAYS_MORE => {
                End::Refused { why: "The person declined.".to_owned() }
            }
            End::Managed { why, managed, shown } => {
                End::Managed { why, managed, shown: shown.in_version(version) }
            }
            same => same,
        }
    }
}

impl Held {
    /// Whether a service that speaks `version` asks the person about what a
    /// web page of the app set going ([`Held::PageCommand`] and
    /// [`Held::PageLink`]). An older one has no word for a page, so the app
    /// refuses the work.
    #[must_use]
    pub fn asks_for_pages(version: u32) -> bool {
        version >= SAYS_MORE
    }

    fn in_version(self, version: u32) -> Held {
        match self {
            Held::Command { client, call, action, shown } => Held::Command {
                client: client.in_version(version),
                call,
                action,
                shown: shown.in_version(version),
            },
            Held::Link { client, call, address } => {
                Held::Link { client: client.in_version(version), call, address }
            }
            Held::Marked { .. } | Held::PageCommand { .. } | Held::PageLink { .. } => self,
        }
    }
}
