// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd knows of apps and the files in their hands (ADR 1225): which
//! apps open a file, handing files to one, the chooser that an app asked for
//! (ADR 1226), and the files that were opened lately.
//!
//! What docd says of these comes whole: a list that it sends in parts is put
//! together before who asked hears of it.

use file_work::apps::{
    Along, Answer, Asker, Choosing, Held, Manage, Open, Openers, Opens, Recent, Refused, Start,
    Which, With,
};
use file_work::plan::Seen;
use file_work::said::Group;
use file_work::sign_in::Signing;
use file_work::versions::{Drafted, VersionsUse};

use super::{Docd, Failure, Told};

/// What docd tells the desktop: what to start for it, as it has no screen,
/// and what the menus of the desktop show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Starts {
    /// An app, with files that are in its hands.
    App(Start),
    /// The app that the person says opens this link.
    Which(Which),
    /// The chooser with this number.
    Chooser(u64),
    /// Atlas, with a file or a folder chosen in the folder around it.
    Show {
        /// Its real path.
        path: String,
        /// Who asks.
        by: Asker,
    },
    /// The window of the sign-in with this number.
    SignIn(u64),
    /// Nothing: the list of [`Docd::recent`] is another than before.
    Recents,
}

impl Docd {
    /// Hands files to the apps that open them. Who asks starts those.
    ///
    /// # Errors
    ///
    /// Why docd did not.
    pub async fn open(&self, open: Open) -> Result<Opens, Failure> {
        match self.0.manage(Manage::Open(open)).await? {
            Answer::Opens(opens) => Ok(opens),
            _ => Err(odd()),
        }
    }

    /// Which apps open the file at `path`, by what is in it too.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn openers(&self, path: String) -> Result<Openers, Failure> {
        match self.0.manage(Manage::Openers { file: path }).await? {
            Answer::Openers(openers) => Ok(openers),
            _ => Err(odd()),
        }
    }

    /// The files that were opened or saved lately, the last first.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn recent(&self) -> Result<Vec<Recent>, Failure> {
        match self.0.manage(Manage::Recent { since: None }).await? {
            Answer::Recent(recent) => Ok(recent.rows),
            _ => Err(odd()),
        }
    }

    /// Says once, and then each time that the list of [`Docd::recent`] is
    /// another. It goes on when docd ended and is there again.
    pub(crate) fn recents(&self) -> Told<()> {
        self.0.recents()
    }

    /// Takes `paths` off the list of recent files, or all there are if none
    /// is named.
    ///
    /// # Errors
    ///
    /// Why docd did not.
    pub async fn forget(&self, paths: Vec<String>) -> Result<(), Failure> {
        self.0.manage(Manage::Forget { files: paths }).await.and_then(|answer| done(&answer))
    }

    /// What the apps have in their hands, or the one with the ID `app`.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn held(&self, app: Option<String>) -> Result<Vec<Held>, Failure> {
        match self.0.manage(Manage::Held { app }).await? {
            Answer::Held(held) => Ok(held.rows),
            _ => Err(odd()),
        }
    }

    /// A press of the person's led to the link of the number `sent`
    /// ([`Asker::sent`]).
    ///
    /// # Errors
    ///
    /// Why docd did not take it.
    pub async fn pressed(&self, sent: String, to: Option<With>) -> Result<(), Failure> {
        self.0.manage(Manage::Pressed { sent, to }).await.and_then(|answer| done(&answer))
    }

    /// Takes the files at `paths` back from the app with the ID `app`, or
    /// all it has if none is named.
    ///
    /// # Errors
    ///
    /// Why docd did not.
    pub async fn take_back(&self, app: String, paths: Vec<String>) -> Result<(), Failure> {
        self.0.manage(Manage::TakeBack { app, files: paths }).await.and_then(|answer| done(&answer))
    }

    /// The room that earlier versions of documents take, by the app.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn versions_use(&self) -> Result<VersionsUse, Failure> {
        match self.0.manage(Manage::VersionsUse).await? {
            Answer::VersionsUse(used) => Ok(used),
            _ => Err(odd()),
        }
    }

    /// Removes the earlier versions that the app with the ID `app` kept. The
    /// documents themselves stay.
    ///
    /// # Errors
    ///
    /// Why docd did not.
    pub async fn clear_versions(&self, app: String) -> Result<(), Failure> {
        self.0.manage(Manage::ClearVersions { app }).await.and_then(|answer| done(&answer))
    }

    /// What was written in the apps and never saved.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn drafts(&self) -> Result<Vec<Drafted>, Failure> {
        match self.0.manage(Manage::Drafts).await? {
            Answer::Drafts(drafts) => Ok(drafts.rows),
            _ => Err(odd()),
        }
    }

    /// Has the app whose draft `drafted` is delete it.
    ///
    /// # Errors
    ///
    /// Why docd did not take it.
    pub async fn drop_draft(&self, drafted: Drafted) -> Result<(), Failure> {
        let Drafted { app, key, draft } = drafted;
        let drop = Manage::DropDraft { app, key: Some(key), id: draft.id };
        self.0.manage(drop).await.and_then(|answer| done(&answer))
    }

    /// What goes along with the files at `paths` if they are chosen in the
    /// chooser with the number `chooser`.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn along(&self, chooser: u64, paths: Vec<String>) -> Result<Vec<Along>, Failure> {
        match self.0.manage(Manage::Along { chooser, files: paths }).await? {
            Answer::Along(along) => Ok(along),
            _ => Err(odd()),
        }
    }

    /// Whether the app that waits for the chooser with the number `chooser` may
    /// work in the folder at `folder`, as far as a glance tells.
    ///
    /// # Errors
    ///
    /// Why it may not.
    pub async fn may_choose(&self, chooser: u64, folder: String) -> Result<(), Failure> {
        let asked = self.0.manage(Manage::MayChoose { chooser, folder }).await;
        asked.and_then(|answer| done(&answer))
    }

    /// The person chose the files at `paths` in the chooser with the number
    /// `chooser`, one to save to in place of the file `over`.
    ///
    /// # Errors
    ///
    /// Why docd did not take them.
    pub async fn chosen(
        &self,
        chooser: u64,
        paths: Vec<String>,
        over: Option<Seen>,
    ) -> Result<(), Failure> {
        self.0
            .manage(Manage::Chosen { chooser, files: paths, over })
            .await
            .and_then(|answer| done(&answer))
    }

    /// What the person is to choose in the chooser with the number
    /// `chooser`. It ends when the app no longer waits for it, or when docd
    /// ends: then the chooser closes. Letting go of it is choosing nothing.
    pub fn choosing(&self, chooser: u64) -> Told<Choosing> {
        self.0.choosing(chooser)
    }

    /// Where the person is to sign in, in the window of the sign-in with the
    /// number `sign_in`. It ends as [`Docd::choosing`] does; letting go of it
    /// says that they did not.
    pub fn signing(&self, sign_in: u64) -> Told<Signing> {
        self.0.signing(sign_in)
    }

    /// The person came back to the app at `address`, in the window of the
    /// sign-in with the number `sign_in`.
    ///
    /// # Errors
    ///
    /// Why docd did not take it.
    pub async fn signed_in(&self, sign_in: u64, address: String) -> Result<(), Failure> {
        self.0.manage(Manage::SignedIn { sign_in, address }).await.and_then(|answer| done(&answer))
    }

    /// What this program, which is the desktop then, is to start for docd.
    /// It goes on when docd ended and is there again.
    pub fn starts(&self) -> Told<Starts> {
        self.0.starts()
    }
}

fn done(answer: &Answer) -> Result<(), Failure> {
    match answer {
        Answer::Ok => Ok(()),
        _ => Err(odd()),
    }
}

/// docd said something that answers another question.
fn odd() -> Failure {
    Failure::App(Refused::NotAllowed)
}

/// One of docd's answers that come in parts.
#[derive(Default)]
pub(super) struct Parts(Option<Answer>);

impl Parts {
    /// Adds `answer`, and gives all there is once nothing more comes.
    pub(super) fn add(&mut self, answer: Answer) -> Option<Answer> {
        let whole = match (self.0.take(), answer) {
            (Some(Answer::Held(before)), Answer::Held(more)) => Answer::Held(joined(before, more)),
            (Some(Answer::Recent(before)), Answer::Recent(more)) => {
                Answer::Recent(joined(before, more))
            }
            (Some(Answer::Drafts(before)), Answer::Drafts(more)) => {
                Answer::Drafts(joined(before, more))
            }
            (_, answer) => answer,
        };
        let goes_on = match &whole {
            Answer::Held(group) => group.more,
            Answer::Recent(group) => group.more,
            Answer::Drafts(group) => group.more,
            _ => false,
        };
        if goes_on {
            self.0 = Some(whole);
            return None;
        }
        Some(whole)
    }
}

fn joined<T>(mut before: Group<T>, more: Group<T>) -> Group<T> {
    before.rows.extend(more.rows);
    Group { more: more.more, ..before }
}
