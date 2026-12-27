// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What clients' and pages' chains were refused, or did without, for the
//! log that actionsd(8) keeps (sections 9.1 and 42.3 of the design).
//!
//! A chain notes it where it happens, which for a task's work is another
//! thread, and the notes wait until the service takes them.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dukui_actions_protocol::{By, ITEM_MOST, Noted, What};

use super::{Chain, DialogKind, Refusal};
use crate::Origin;

/// How many notes wait at most: more than a batch or two brings, and an
/// app that no service reads keeps no more. The rest are counted.
const WAITING_MOST: usize = 256;

/// The notes that wait.
#[derive(Debug, Default)]
pub(super) struct Notes(Mutex<Waiting>);

#[derive(Debug, Default)]
struct Waiting {
    notes: Vec<Noted>,
    /// How many came past the most that wait.
    more: usize,
}

thread_local! {
    /// The notes of the chains begun on this thread, the app's own.
    static NOTES: Arc<Notes> = Arc::default();
}

impl Notes {
    /// Those of the app that runs on this thread.
    pub(super) fn of_app() -> Arc<Notes> {
        NOTES.with(Arc::clone)
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        // A list and a count are whole before and after each note.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The notes that wait, the oldest first, and how many more came than are
/// kept.
pub(crate) fn take_notes() -> (Vec<Noted>, usize) {
    let taken = std::mem::take(&mut *Notes::of_app().lock());
    (taken.notes, taken.more)
}

/// Who `origin` is to the service, if a client or a page.
pub(super) fn named(origin: &Origin) -> Option<By> {
    match origin {
        Origin::Client(name) => Some(By::Client { name: fit(name.name()) }),
        Origin::Page(site) => Some(By::Page { site: fit(site.as_str()) }),
        Origin::Person | Origin::App => None,
    }
}

/// `text`, cut to the longest name the service takes, on a character.
pub(crate) fn fit(text: &str) -> String {
    text[..text.floor_char_boundary(ITEM_MOST)].to_owned()
}

impl Chain {
    /// Notes that `what` happened in the chain, about the command `action`
    /// if it is about one. Of the person's chains and the app's own the
    /// service is told nothing.
    fn note(&self, action: Option<&str>, what: What) {
        let Some(by) = named(&self.origin) else { return };
        let mut waiting = self.notes.lock();
        if waiting.notes.len() < WAITING_MOST {
            let (first, action) = (self.first.to_owned(), action.map(str::to_owned));
            waiting.notes.push(Noted { by, first, action, what });
        } else {
            waiting.more += 1;
        }
    }

    /// Notes that the command `action`, or what its work asked for, was
    /// refused at once. What a card is asked about is in the log with its
    /// answer.
    pub(crate) fn note_refused(&self, action: &str, refusal: Refusal) {
        let what = match refusal {
            Refusal::NotScriptable => What::NotScriptable,
            // A `local` command's chain sends nothing, whatever it names.
            Refusal::Undeclared(identifier) | Refusal::Local(identifier) => {
                What::Unnamed { identifier: identifier.to_owned() }
            }
            Refusal::Stricter(_) | Refusal::Change | Refusal::Marked(_) | Refusal::Unknown(_) => {
                return;
            }
        };
        self.note(Some(action), what);
    }

    /// Notes that `dialog`, one of the person's own, did not open.
    pub(crate) fn note_canceled(&self, dialog: DialogKind) {
        self.record_canceled(dialog);
        self.note_unopened(match dialog {
            DialogKind::FileChooser => "choose file",
            DialogKind::FolderChooser => "choose folder",
            DialogKind::EmojiPicker => "pick emoji",
            DialogKind::SignIn => "sign in",
            DialogKind::Print => "print",
        });
    }

    /// Notes that a question or a dialog that the log calls `dialog` did
    /// not open.
    pub(crate) fn note_unopened(&self, dialog: &str) {
        self.note(None, What::NotOpened { dialog: dialog.to_owned() });
    }

    /// Notes that `action` left the clipboard as it was.
    pub(crate) fn note_not_copied(&self, action: &str) {
        self.note(Some(action), What::NotCopied);
    }
}

#[cfg(test)]
mod tests {
    use dukui_actions_protocol::{By, Noted, What};

    use super::{WAITING_MOST, take_notes};
    use crate::chain::{Chain, DialogKind, Refusal, Stricter};
    use crate::command::uses;
    use crate::{Attributes, Origin, Url};

    fn chain(origin: Origin) -> Chain {
        Chain::new(origin, "note.show", &Attributes::new())
    }

    fn noted(action: Option<&str>, what: What) -> Noted {
        let by = By::Client { name: "Terminal".into() };
        Noted { by, first: "note.show".into(), action: action.map(Into::into), what }
    }

    #[test]
    fn what_a_client_s_chain_is_refused_is_noted_from_any_thread() {
        let client = chain(Origin::client("Terminal"));
        client.note_refused("note.wipe", Refusal::NotScriptable);
        std::thread::scope(|scope| {
            let sends = || client.note_refused("note.send", Refusal::Undeclared(uses::MAIL_SEND));
            scope.spawn(sends);
        });
        client.note_refused("note.sync", Refusal::Local(uses::SHARE));
        client.note_canceled(DialogKind::FileChooser);
        client.note_not_copied("note.copy");
        let unnamed = |identifier: &str| What::Unnamed { identifier: identifier.into() };
        let dialog = What::NotOpened { dialog: "choose file".into() };
        let all = vec![
            noted(Some("note.wipe"), What::NotScriptable),
            noted(Some("note.send"), unnamed("mail.send")),
            noted(Some("note.sync"), unnamed("share")),
            noted(None, dialog),
            noted(Some("note.copy"), What::NotCopied),
        ];
        assert_eq!(take_notes(), (all, 0));
        assert_eq!(take_notes(), (vec![], 0), "each is told once");
    }

    #[test]
    fn a_page_is_noted_by_its_site_and_the_person_and_the_app_never() {
        let url = Url::parse("https://learn.example.org/lesson?id=4").unwrap();
        chain(Origin::page(&url)).note_not_copied("note.copy");
        chain(Origin::Person).note_not_copied("note.copy");
        chain(Origin::App).note_canceled(DialogKind::SignIn);
        let (notes, _) = take_notes();
        let by: Vec<&By> = notes.iter().map(|noted| &noted.by).collect();
        assert_eq!(by, [&By::Page { site: "https://learn.example.org".into() }]);
    }

    #[test]
    fn what_a_card_is_asked_about_is_not_noted() {
        let client = chain(Origin::client("Terminal"));
        let asked =
            [Refusal::Stricter(Stricter::Destructive), Refusal::Change, Refusal::Marked("share")];
        asked.into_iter().for_each(|refusal| client.note_refused("note.wipe", refusal));
        assert_eq!(take_notes(), (vec![], 0));
    }

    #[test]
    fn past_the_most_that_wait_notes_are_counted() {
        let client = chain(Origin::client("Terminal"));
        (0..WAITING_MOST + 3).for_each(|_| client.note_not_copied("note.copy"));
        let (notes, more) = take_notes();
        assert_eq!((notes.len(), more), (WAITING_MOST, 3));
    }
}
