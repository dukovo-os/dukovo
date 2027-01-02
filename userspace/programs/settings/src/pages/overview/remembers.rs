// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What this computer remembers of what the person did: the files they opened,
//! what they copied and what they looked for in Atlas. Each is a setting that
//! has its home on another page, here in one choice of how long.
//!
//! docd(8) keeps the files for 30 days, or none while the Super menu shows
//! none, and forgets them all when it is asked. What was copied is in the
//! desktop's memory, which forgets it once nothing is to be kept. Atlas's
//! searches are in a file of the person's.

use std::cell::RefCell;

use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::{Attributes, SetsValue};
use file_kit::lately::{self, Lately};
use file_kit::places::Places;
use file_kit::work::Docd;
use serde_json::json;

use super::heading;
use crate::change::Edit;
use crate::key::Key::{self, Desktop, Files};
use crate::look::{Face, press};
use crate::rows::Leaves;
use crate::store::{Store, StoreCommand};

/// Whether the files that were opened are kept.
const OPENED: Key = Desktop("super_menu.show_recent");
/// Whether what was copied is, and for how many hours.
const COPIES: Key = Desktop("clipboard.history");
const HOURS: Key = Desktop("clipboard.hours");
/// Whether Atlas keeps what was looked for.
const SEARCHES: Key = Files("search.remember");

/// The times that a copy can stay, in hours, beside not at all. The page of
/// the clipboard has every hour between.
const STAYS: [u64; 5] = [1, 8, 24, 48, 72];

/// How wide a choice of how long is.
const CHOICE: f64 = 150.0;

/// What is remembered and can be cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// The files that were opened.
    Opened,
    /// What was looked for in Atlas.
    Searches,
}

/// What is done here.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum RemembersCommand {
    /// The settings changed.
    Look,
    /// This is remembered, or not.
    Keep(What, bool),
    /// Copies stay for so many hours, or are not kept.
    Copies(Option<u64>),
    /// Forgets all of this.
    Clear(What),
    /// It is forgotten, or why not.
    Cleared(What, Result<(), Text>),
}

impl Commands for RemembersCommand {
    fn id(&self) -> &'static str {
        match self {
            RemembersCommand::Look => "remembers.look",
            RemembersCommand::Keep(..) => "remembers.keep",
            RemembersCommand::Copies(_) => "remembers.copies",
            RemembersCommand::Clear(_) => "remembers.clear",
            RemembersCommand::Cleared(..) => "remembers.cleared",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            RemembersCommand::Look | RemembersCommand::Cleared(..) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            RemembersCommand::Look | RemembersCommand::Cleared(..) => return None,
            RemembersCommand::Keep(what, _) => what.called(),
            RemembersCommand::Copies(_) => t!("remembers-copies"),
            RemembersCommand::Clear(_) => t!("remembers-clear"),
        })
    }
}

impl SetsValue<bool> for RemembersCommand {
    fn with_value(self, on: bool) -> RemembersCommand {
        match self {
            RemembersCommand::Keep(what, _) => RemembersCommand::Keep(what, on),
            other => other,
        }
    }
}

impl SetsValue<Option<u64>> for RemembersCommand {
    fn with_value(self, hours: Option<u64>) -> RemembersCommand {
        RemembersCommand::Copies(hours)
    }
}

impl What {
    fn called(self) -> Text {
        match self {
            What::Opened => t!("remembers-files"),
            What::Searches => t!("remembers-searches"),
        }
    }

    fn key(self) -> Key {
        match self {
            What::Opened => OPENED,
            What::Searches => SEARCHES,
        }
    }
}

/// The lines.
pub(super) struct Remembers {
    store: Shared<Store>,
    /// What was cleared since the page was opened, and is empty.
    cleared: Vec<What>,
    /// The connection to docd, which is kept for as long as it works.
    docd: RefCell<Option<Docd>>,
}

impl Remembers {
    pub(super) fn new(store: Shared<Store>) -> Remembers {
        Remembers { store, cleared: Vec::new(), docd: RefCell::default() }
    }

    fn places(&self) -> Places {
        Places::new(self.store.get().home().to_string_lossy())
    }

    /// One that is kept or not, for a time that is always the same.
    fn kept(
        &self,
        icon: &'static str,
        what: What,
        kept: fn() -> Text,
    ) -> BoxLine<RemembersCommand> {
        let is_kept = self.store.get().is_on(what.key());
        let choice = choice(is_kept, move |on| RemembersCommand::Keep(what, on))
            .of([true, false])
            .label(move |&on| if on { kept() } else { t!("remembers-not") })
            .combo()
            .accessible_name(what.called())
            .width(Length::Fixed(CHOICE));
        let spoken = match what {
            What::Opened => t!("remembers-clear-files"),
            What::Searches => t!("remembers-clear-searches"),
        };
        let why = self.cleared.contains(&what).then(|| t!("remembers-cleared"));
        let why = why.or_else(|| (!is_kept).then(|| t!("remembers-none")));
        let clear = press(Face::Link, t!("remembers-clear"), RemembersCommand::Clear(what));
        box_line(text(what.called()))
            .icon(decorative(icon))
            .beside(choice)
            .at_end(clear.spoken(spoken).dimmed(why))
            .key(format!("{what:?}"))
    }

    fn copies(&self) -> BoxLine<RemembersCommand> {
        let store = self.store.get();
        let hours = store.is_on(COPIES).then(|| store.value(HOURS).as_u64()).flatten();
        // A time that the clipboard's page gave stands among the others.
        let mut stays: Vec<u64> = STAYS.into_iter().chain(hours).collect();
        stays.sort_unstable();
        stays.dedup();
        let choice = choice(hours, RemembersCommand::Copies)
            .of(stays.into_iter().map(Some).chain([None]))
            .label(|hours| match hours {
                Some(hours) => t!("remembers-hours", count = *hours),
                None => t!("remembers-not"),
            })
            .combo()
            .accessible_name(t!("remembers-copies"))
            .width(Length::Fixed(CHOICE));
        let gone = text(t!("remembers-copies-gone")).caption();
        box_line(col![text(t!("remembers-copies")), gone].spacing(2.0))
            .icon(decorative("edit-paste"))
            .beside(choice)
            .at_end(Element::empty())
            .key("copies")
    }

    /// Has what keeps `what` forget it.
    fn clear(&self, what: What, cx: &mut Cx<Remembers>) {
        match what {
            What::Opened => {
                let socket = self.store.get().computer().docd.clone();
                let docd = self.docd.borrow_mut().get_or_insert_with(|| Docd::new(socket)).clone();
                cx.spawn(
                    async move { docd.forget(Vec::new()).await },
                    move |done: Result<_, _>| {
                        let done = done.map_err(|_| t!("remembers-docd-silent"));
                        RemembersCommand::Cleared(what, done)
                    },
                );
            }
            What::Searches => {
                let places = self.places();
                let forget = move || {
                    let write = Lately::read(&places).forget_searches();
                    write.map_or(Ok(()), lately::Write::write)
                };
                cx.spawn_blocking(forget, move |done: Result<(), String>| {
                    RemembersCommand::Cleared(what, done.map_err(|why| Text::data(&why)))
                });
            }
        }
    }
}

impl Leaves for Remembers {
    fn leaves(&mut self) {
        self.cleared.clear();
        self.docd.take();
    }
}

impl Component for Remembers {
    type Command = RemembersCommand;

    fn subscriptions(&self) -> Subscriptions<RemembersCommand> {
        subscriptions![changes(&self.store, RemembersCommand::Look)]
    }

    fn view(&self) -> Element<RemembersCommand> {
        let lines = [
            self.kept("text-x-generic", What::Opened, || t!("remembers-30-days")),
            self.copies(),
            self.kept("edit-find", What::Searches, || t!("remembers-last", count = lately::MOST)),
        ];
        col![heading(t!("remembers")), line_box(lines)].spacing(8.0).width(Length::Fill)
    }

    fn command_state(&self, command: &RemembersCommand) -> CommandState {
        let store = self.store.get();
        let is_fixed = match command {
            RemembersCommand::Keep(what, _) => store.is_fixed(what.key()),
            RemembersCommand::Copies(_) => store.is_fixed(COPIES) || store.is_fixed(HOURS),
            _ => false,
        };
        if is_fixed {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: RemembersCommand, cx: &mut Cx<Remembers>) {
        match command {
            RemembersCommand::Look => {}
            RemembersCommand::Keep(what, on) => {
                let edit = Edit::new(move |_| json!(on));
                cx.send(&self.store, StoreCommand::Edit(what.key(), edit));
                // Atlas forgets them then, too, but it may not run.
                if what == What::Searches && !on {
                    self.clear(what, cx);
                }
            }
            RemembersCommand::Copies(None) => {
                cx.send(&self.store, StoreCommand::Edit(COPIES, Edit::new(|_| json!(false))));
            }
            RemembersCommand::Copies(Some(hours)) => {
                let edits = vec![
                    (COPIES, Edit::new(|_| json!(true))),
                    (HOURS, Edit::new(move |_| json!(hours))),
                ];
                cx.send(&self.store, StoreCommand::EditAll(edits));
            }
            RemembersCommand::Clear(what) => self.clear(what, cx),
            RemembersCommand::Cleared(what, Ok(())) => {
                self.cleared.push(what);
                cx.show_note(match what {
                    What::Opened => t!("remembers-files-cleared"),
                    What::Searches => t!("remembers-searches-cleared"),
                });
            }
            RemembersCommand::Cleared(_, Err(why)) => {
                cx.show_note(t!("remembers-not-cleared", why = why));
            }
        }
    }
}
