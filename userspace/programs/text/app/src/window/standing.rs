// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the document stands to its file: what the window does once the file
//! has it, or it has another file, and what a client that waits for a save
//! is told. DukUI does the saving itself
//! ([`Document`](dukui::prelude::Document)).

use dukui::prelude::*;

use super::Editor;
use super::clients::Saves;
use crate::sizes::Part;

impl Editor {
    /// The document is saved, is being saved, or is not.
    pub(super) fn stands(&mut self, cx: &mut Cx<Editor>) {
        let file = self.doc.file();
        let place = file.as_ref().map(FileRef::place);
        if file != self.file {
            self.file = file;
            self.for_clients = false;
            self.encoding_said = None;
            // The log is the file before.
            self.leave_log(cx);
            if self.part() == Part::Whole {
                self.doc.reads_again(true, cx);
            }
            self.tell(cx);
            self.look_anew(cx);
        } else if place != self.place {
            // The file has another name, which says another kind and may be
            // a private one.
            self.look_anew(cx);
        }
        self.place = place;
        let revision = self.doc.get().text.revision();
        if self.is_saved() && self.in_file != revision {
            self.in_file = revision;
            if !self.doc.saves_itself() {
                self.by_client = None;
            }
            // The text may name another schema by now.
            self.find_schema(cx);
        }
        self.answers_client(cx);
    }

    /// Tells the client that waits for a save what came of it, once
    /// something did.
    pub(super) fn answers_client(&mut self, cx: &mut Cx<Editor>) {
        let Some(saves) = self.saves_for_client else { return };
        let mistakes = self.doc.mistakes().len();
        let why = match self.doc.state() {
            DocState::Saving => {
                self.saves_for_client = Some(Saves::UnderWay);
                return;
            }
            DocState::Saved => None,
            DocState::Conflict => Some(t!("text-client-file-changed")),
            _ if mistakes > 0 => Some(t!("text-client-would-not-start", count = mistakes)),
            _ => match self.doc.trouble() {
                None if saves == Saves::Asked => return,
                // The person went on writing, or the file is gone.
                None => Some(t!("text-client-not-all-saved")),
                why => why,
            },
        };
        self.saves_for_client = None;
        if let Some(why) = why {
            self.refuse(why, cx);
        }
    }
}
