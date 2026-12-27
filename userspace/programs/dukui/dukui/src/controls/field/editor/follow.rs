// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The document an editor shows beside the app's: the editor's own edits
//! as they are made and sent, and the app's document as it comes back, with
//! those edits, with others, or without them. When the text or a cursor is
//! wrong after a command, start at `EditorWidget::follow`.

use dukui_text::edit::{Change, ChangeKind, Changes};

use super::super::input::Rules;
use super::marks::Marks;
use super::widget::EditorWidget;
use crate::document::{Edit, EditKind, TextDocument};
use crate::element::RunMark;
use crate::log;
use crate::runtime::MOST_IN_A_RUN;
use crate::widget::EventCx;

/// How many of its own edits the editor remembers, both those the app has
/// not yet given back and those an undo takes back: as many as the longest
/// run of typing that is one step of the history.
const REMEMBERED: usize = MOST_IN_A_RUN;

/// An edit the editor made, with the edit that undoes it.
#[derive(Clone, Debug)]
pub(super) struct Made {
    /// The edit that made it.
    pub(super) forward: Vec<Change>,
    /// What undoes it.
    pub(super) inverse: Vec<Change>,
}

impl EditorWidget {
    /// Makes the editor's own edit `changes`, which the input made, to its
    /// document and sends it, as an edit of the kind `named` where that is
    /// not the one the input gave it.
    pub(super) fn commit(
        &mut self,
        cx: &mut EventCx<'_>,
        changes: &Changes,
        named: Option<EditKind>,
    ) {
        let mut mark = RunMark::of(changes);
        mark.kind = named.unwrap_or(mark.kind);
        let edit = edit_of(changes, mark.kind);
        match self.work.apply(edit.clone()) {
            Ok(inverse) => {
                self.own.push_back(changes.changes.clone());
                if self.own.len() > REMEMBERED {
                    self.own.pop_front();
                }
                self.undoable.push(Made {
                    forward: changes.changes.clone(),
                    inverse: changes_of(&inverse).changes,
                });
                if self.undoable.len() > REMEMBERED {
                    self.undoable.remove(0);
                }
                self.redoable.clear();
                cx.send_text_edit((self.kind.send)(edit), mark);
                self.marks_moved(changes);
                self.folds_moved(changes);
                self.input.made(&self.work, changes);
                self.input.offer(cx, &self.work, Rules::default());
            }
            Err(error) => {
                log::bug(format_args!("the editor made an edit its document refused: {error:?}"));
                self.input.relay(&self.work);
            }
        }
    }

    /// Moves the folds through `changes`, which the document holds, and
    /// tells the layouts of them.
    fn folds_moved(&mut self, changes: &Changes) {
        if !self.folded.is_empty() {
            self.folded.moved(&changes.changes, &self.work);
            self.hide_folds();
        }
    }

    /// Moves what was found back through the edits the editor sent that have
    /// not come back and never will, and forgets them.
    fn drop_own(&mut self) {
        let sent = self.own.iter().rev();
        let mut made = self.undoable.iter().rev();
        let inverses: Option<Vec<Vec<Change>>> = sent
            .map(|sent| {
                made.next().filter(|made| made.forward == *sent).map(|made| made.inverse.clone())
            })
            .collect();
        match inverses {
            Some(inverses) => inverses.iter().for_each(|inverse| self.finds_moved(inverse)),
            None => self.finds_forgotten(),
        }
        self.own.clear();
    }

    /// Takes in the edits the app's document has made since the one the
    /// editor showed, and lays it out. Returns whether an edit the editor
    /// sent is not among them, after which the marks are not where their text
    /// is and are to be taken anew.
    pub(super) fn follow<'a>(
        &mut self,
        edits: impl IntoIterator<Item = &'a Edit>,
        document: &TextDocument,
    ) -> bool {
        let mut lost = false;
        // The text the layouts follow: the editor's own, made of the
        // document the editor showed and its own edits. Once those have all
        // come back, any other edit is made to it in turn; one that comes
        // before them leaves the layouts nothing to follow.
        let mut followed = Some(self.work.clone());
        // Code stays where the person scrolled it when the app changes it,
        // but for an undo, which shows what it brought back.
        let mut still = self.kind.code.is_some();
        for edit in edits {
            let changes = changes_of(edit);
            if self.own.front() == Some(&changes.changes) {
                self.own.pop_front();
                self.input.editing.rebased(std::slice::from_ref(&changes));
                continue;
            }
            if self.undoable.last().is_some_and(|made| made.inverse == changes.changes) {
                still = false;
                self.redoable.extend(self.undoable.pop());
                self.select_first_of(&changes);
            } else if self.redoable.last().is_some_and(|made| made.forward == changes.changes) {
                still = false;
                self.undoable.extend(self.redoable.pop());
                self.select_first_of(&changes);
            } else {
                // The edits the editor sent that have not come back never
                // will, as their text is gone; the undo and redo it knows
                // stay, as an undo of this edit puts their text back. The
                // layouts follow a text that holds them.
                if !self.own.is_empty() {
                    followed = None;
                    lost = true;
                    self.drop_own();
                }
                self.input.editing.rebased(std::slice::from_ref(&changes));
            }
            self.marks_moved(&changes);
            followed = followed.filter(|_| self.own.is_empty()).and_then(|mut text| {
                text.apply(edit.clone()).ok()?;
                self.folded.moved(&changes.changes, &text);
                self.input.changed(&text, &changes);
                Some(text)
            });
        }
        self.work = document.clone();
        self.input.editing.snap(&self.work);
        if followed.is_none() {
            self.folded.clear();
        }
        self.hide_folds();
        match followed {
            Some(_) if still => self.input.relay_still(&self.work),
            Some(_) => self.input.relay(&self.work),
            None => self.input.replaced(&self.work),
        }
        lost
    }

    /// Selects the first text `changes` brought, which an undo or a redo
    /// made. The keys of the editor are for one cursor: were one left at each
    /// of the places a replacement of all or an indentation changed, the next
    /// letter would go to every one of them.
    fn select_first_of(&mut self, changes: &Changes) {
        let first = changes.changes.first().cloned().into_iter().collect();
        self.input.editing.select_changed(&Changes { changes: first, ..*changes });
    }

    /// Shows `document`, which holds none of the edits the editor sent
    /// since it showed this revision: the app refused them. Each cursor
    /// keeps its line and column.
    pub(super) fn refused(&mut self, document: &TextDocument) {
        let sent: Vec<Vec<Change>> = self.own.iter().rev().cloned().collect();
        self.drop_own();
        for sent in sent {
            if self.undoable.last().is_some_and(|made| made.forward == sent) {
                self.undoable.pop();
            }
        }
        self.input.editing.reset(&self.work, document);
        self.work = document.clone();
        self.folded.clear();
        self.hide_folds();
        self.input.replaced(&self.work);
    }

    /// Forgets the edits the editor made, once the document is made afresh
    /// and has no history with the one shown.
    pub(super) fn forget(&mut self) {
        self.own.clear();
        self.undoable.clear();
        self.redoable.clear();
        self.finds_forgotten();
    }
}

/// `marks` of the document at `revision`, as they are in `document` with the
/// edits `own` made to it: none where the document no longer knows how it
/// came from there.
pub(super) fn marks_now<'a, L: Clone>(
    marks: &Marks<L>,
    revision: u64,
    document: &TextDocument,
    own: impl IntoIterator<Item = &'a Vec<Change>>,
) -> Marks<L> {
    let Some(edits) = document.edits_since(revision) else { return Marks::default() };
    let mut marks = marks.clone();
    for edit in edits {
        marks.moved(&changes_of(edit).changes);
    }
    for sent in own {
        marks.moved(sent);
    }
    marks
}

/// `changes` as the edit of the kind `kind` that makes them, which the app
/// applies.
pub(super) fn edit_of(changes: &Changes, kind: EditKind) -> Edit {
    let ranges = changes.changes.iter().map(|change| (change.range.clone(), change.text.clone()));
    Edit::new(ranges.collect(), kind, changes.starts_new_step)
}

/// The changes of `edit`, which the editing core reads the ranges and the
/// text of; the kind it gives is not the edit's.
pub(super) fn changes_of(edit: &Edit) -> Changes {
    let changes = edit
        .ranges()
        .iter()
        .map(|(range, text)| Change { range: range.clone(), text: text.clone() })
        .collect();
    Changes { changes, kind: ChangeKind::Replace, starts_new_step: edit.starts_new_step() }
}
