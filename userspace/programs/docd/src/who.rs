// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who asks (ADR 1221).
//!
//! A message never says who sent it. docd knows it from the socket a program
//! came by: that for confined apps is the only one in their view, so what
//! comes by it is never more than an app, whatever else fails. Which app it
//! is comes from the kernel, which keeps the processes above the one that
//! connected as they were at that moment, and from bundled(8), which knows
//! the first process of each app that authd started.
//!
//! When an app is told that it is unknown, look at whether bundled was
//! started after it: bundled forgets the runs, and only an app that is
//! started again is known again.

use std::sync::Arc;

pub use file_work::apps::AppKey;
use file_work::apps::Refused;
use file_work::ask::Ask;

/// A confined app that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Which it is.
    pub key: AppKey,
    /// The number of its first process, which no other process has while the
    /// machine runs.
    pub run: u64,
    /// Whether it reaches the network, so that what it saves may have come
    /// from there.
    pub network: bool,
    /// Whether the person lets it read their name, email and signing key
    /// from Git's settings (`git.settings`), as they did when it was asked
    /// about.
    pub git_settings: bool,
    /// Whether it may be given a folder in place (`files.in-place`, ADR 1471).
    pub in_place: bool,
}

/// Who is at the other end of a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// A program of the person's outside a sandbox: this process. It could
    /// do with its own rights all that it asks for.
    Person(u32),
    /// This app.
    App(Arc<App>),
    /// A confined app that nobody can name. It is told so, and nothing
    /// else.
    Unknown,
}

impl Who {
    /// Whether it may ask this at all. What it names is looked at later: an
    /// app gets only at what is in its hands.
    ///
    /// # Errors
    ///
    /// What it is told.
    pub fn may(&self, ask: &Ask) -> Result<(), Refused> {
        match (self, ask) {
            (Who::Person(_), _) | (_, Ask::Close) | (Who::App(_), Ask::App(_)) => Ok(()),
            (Who::App(_), _) => Err(Refused::NotAllowed),
            (Who::Unknown, _) => Err(Refused::Unknown),
        }
    }

    /// The app it is.
    #[must_use]
    pub fn app(&self) -> Option<&Arc<App>> {
        match self {
            Who::App(app) => Some(app),
            Who::Person(_) | Who::Unknown => None,
        }
    }

    /// The number of the program that runs, whichever it is.
    #[must_use]
    pub fn run(&self) -> Option<u64> {
        match self {
            Who::Person(program) => Some(u64::from(*program)),
            Who::App(app) => Some(app.run),
            Who::Unknown => None,
        }
    }

    /// The number of the process, of a program outside a sandbox.
    #[must_use]
    pub fn program(&self) -> Option<u32> {
        match self {
            Who::Person(program) => Some(*program),
            Who::App(_) | Who::Unknown => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use file_work::apps::{self, Manage, Refused};
    use file_work::ask::{Ask, Items, Say, Saying, Work};
    use file_work::plan::Act;
    use file_work::write::Check;

    use super::{App, AppKey, Who};

    /// A request of each kind there is, and whether an app may make it.
    fn asks() -> Vec<(Ask, bool)> {
        let work = Work {
            act: Act::Trash,
            items: Items::default(),
            check: false,
            ledger: None,
            client: None,
        };
        let folder = || "/users/dana".to_owned();
        vec![
            (Ask::Do(work), false),
            (Ask::Items(Items::default()), false),
            (Ask::Say(Say { job: 1, say: Saying::Stop }), false),
            (Ask::Jobs, false),
            (Ask::Clashes { job: 1 }, false),
            (Ask::Left { job: 1 }, false),
            (Ask::Undo { act: 1 }, false),
            (Ask::Redo { act: 1 }, false),
            (Ask::Back, false),
            (Ask::Trash, false),
            (Ask::Empty { drive: None }, false),
            (Ask::Look { folder: folder() }, false),
            (Ask::EndLook { folder: folder() }, false),
            (Ask::Manage(Manage::Recent { since: None }), false),
            (Ask::Manage(Manage::Documents { process: 7, before: 0 }), false),
            (Ask::App(apps::Ask::Held), true),
            (Ask::App(apps::Ask::Write { file: folder(), hash: [0; 32] }), true),
            (Ask::App(apps::Ask::Unwrite { act: 1 }), true),
            (Ask::App(apps::Ask::SentBy { sent: String::new() }), true),
            (Ask::Manage(Manage::Pressed { sent: String::new(), to: None }), false),
            (Ask::App(apps::Ask::Check(Check::Sshd)), true),
            (Ask::Close, true),
        ]
    }

    #[test]
    fn an_app_asks_by_the_words_for_apps_and_no_others() {
        let key = AppKey { id: "org.example.draw".into(), key: "k".into() };
        let app = Who::App(Arc::new(App {
            key,
            run: 71,
            network: false,
            git_settings: false,
            in_place: false,
        }));
        for (ask, may) in asks() {
            let told = if may { Ok(()) } else { Err(Refused::NotAllowed) };
            assert_eq!(app.may(&ask), told, "{ask:?}");
            assert_eq!(Who::Person(7).may(&ask), Ok(()), "{ask:?}");
            let told = if ask == Ask::Close { Ok(()) } else { Err(Refused::Unknown) };
            assert_eq!(Who::Unknown.may(&ask), told, "{ask:?}");
        }
    }
}
