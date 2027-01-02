// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The documents that are open, which all windows share: each window is one
//! document, and tells this model what it shows.
//!
//! It is how a file that is open already is found, so that it is shown and
//! not opened twice, how an empty tab gives its place away to the file that
//! is opened, and what is remembered as open for the next start. When a
//! file opens twice, look at [`Papers::window_key`].

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use dukui::Sender;
use dukui::prelude::*;

use crate::clients::changes::Edits;
use crate::clients::{Desk, DeskCommand};
use crate::kept::{Kept, KeptCommand};
use crate::prefs::Prefs;
use crate::system::System;

/// The number of an open document, which no other has, now or after the
/// next start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, CommandArg)]
pub struct PaperId(pub u64);

/// How long after another document closed one is closed with it, for what is
/// remembered as open: a window's tabs close one after the other.
const TOGETHER: Duration = Duration::from_secs(2);

/// That a document is open. Papers hears of its end when this is dropped,
/// which its window does as it closes.
pub struct IsOpen {
    id: PaperId,
    sender: Rc<OnceCell<Sender<PaperCommand>>>,
}

impl Drop for IsOpen {
    fn drop(&mut self) {
        if let Some(sender) = self.sender.get() {
            sender.send(PaperCommand::Closed(self.id));
        }
    }
}

/// What a client has the window of a document do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// To edit the text, if it is still of the version that the client read.
    Change {
        /// The version.
        version: u64,
        /// The edits.
        edits: Edits,
    },
    /// To show the line with this number, from 1.
    ToLine(u32),
    /// To save the text over its file.
    Save,
}

/// What changes among the open documents.
#[derive(Commands)]
#[commands(prefix = "text-papers", model = Papers, uses(KeptCommand, DeskCommand))]
pub enum PaperCommand {
    /// A window shows the document, which has this file if it has one.
    #[command(internal)]
    Shows(PaperId, Option<FileRef>),
    /// A window was closed.
    #[command(internal)]
    Closed(PaperId),
    /// An AI client has this done to a document.
    #[command(internal)]
    Order(PaperId, Order),
}

/// Every open document.
pub struct Papers {
    /// Their files, of those that have one.
    open: BTreeMap<PaperId, Option<FileRef>>,
    /// The next number.
    next: Cell<u64>,
    /// The files closed last, and when.
    closed: Vec<(FileRef, Duration)>,
    /// Whether what was open last may still come back.
    comes_back: Cell<bool>,
    /// What clients had done, until the window of the document takes it.
    orders: RefCell<Vec<(PaperId, Order)>>,
    /// What reaches this model from where no command runs.
    sender: Rc<OnceCell<Sender<PaperCommand>>>,
    kept: Shared<Kept>,
    /// The system this runs on.
    pub system: System,
}

impl Papers {
    /// No open documents.
    #[must_use]
    pub fn new(kept: Shared<Kept>, system: System) -> Papers {
        // The numbers of an earlier start lie below, since nobody opens a
        // million documents in a second.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let next = Cell::new(u64::try_from(now.as_micros()).unwrap_or(0));
        Papers {
            open: BTreeMap::new(),
            next,
            closed: Vec::new(),
            comes_back: Cell::new(true),
            orders: RefCell::default(),
            sender: Rc::default(),
            kept,
            system,
        }
    }

    /// A number for a document that is about to open.
    #[must_use]
    pub fn number(&self) -> PaperId {
        PaperId(self.next.replace(self.next.get() + 1))
    }

    /// What the window of the document `id` holds while it is open.
    #[must_use]
    pub fn is_open(&self, id: PaperId) -> IsOpen {
        IsOpen { id, sender: Rc::clone(&self.sender) }
    }

    /// The files that were open when the editor was closed, for the first
    /// window of a start without a file. Every other one gets none.
    #[must_use]
    pub fn open_last(&self) -> Vec<FileToken> {
        if self.comes_back.replace(false) { self.kept.get().open.clone() } else { Vec::new() }
    }

    /// What a client had the window of `id` do first, which takes it.
    #[must_use]
    pub fn order_for(&self, id: PaperId) -> Option<Order> {
        let mut orders = self.orders.borrow_mut();
        let at = orders.iter().position(|(of, _)| *of == id)?;
        Some(orders.remove(at).1)
    }

    fn remember(&self, files: &[FileRef], cx: &mut ModelCx<Papers>) {
        let files = files.iter().map(FileRef::keep).collect();
        cx.send(&self.kept, KeptCommand::Open(files));
    }

    fn open_files(&self) -> Vec<FileRef> {
        self.open.values().flatten().cloned().collect()
    }
}

impl Model for Papers {
    type Command = PaperCommand;

    fn run(&mut self, command: PaperCommand, cx: &mut ModelCx<Papers>) {
        match command {
            PaperCommand::Shows(id, file) => {
                self.comes_back.set(false);
                self.sender.get_or_init(|| cx.sender());
                self.open.insert(id, file);
                self.remember(&self.open_files(), cx);
                cx.touched(id);
            }
            PaperCommand::Order(id, order) => {
                self.orders.borrow_mut().push((id, order));
                cx.touched(id);
            }
            PaperCommand::Closed(id) => {
                self.orders.borrow_mut().retain(|(of, _)| *of != id);
                let now = cx.steady();
                self.closed.retain(|(_, at)| now.saturating_sub(*at) < TOGETHER);
                let gone = self.open.remove(&id).flatten();
                self.closed.extend(gone.map(|file| (file, now)));
                // What closes with the last window is what was open.
                let files = if self.open.values().all(Option::is_none) {
                    self.closed.iter().map(|(file, _)| file.clone()).collect()
                } else {
                    self.open_files()
                };
                self.remember(&files, cx);
                cx.send(&Shared::<Desk>::of_app(), DeskCommand::Gone(id));
                cx.touched(id);
            }
        }
    }
}

/// How a window opens for the preference `prefs`.
#[must_use]
pub fn tabbing(prefs: &Prefs) -> Tabbing {
    match prefs.opens_in {
        crate::prefs::OpensIn::Tab => Tabbing::Preferred,
        crate::prefs::OpensIn::Window => Tabbing::Automatic,
    }
}
