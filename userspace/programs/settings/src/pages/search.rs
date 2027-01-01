// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Search: whether files are found as well as apps, how far findd(8) is
//! with its index of them, and which folders are in it.
//!
//! All but how far it is are settings of files.json(5), which findd reads.
//! What the page says of the index is findd's own word, so a folder that was
//! added shows at once, and the numbers follow once findd took it in. A
//! number that does not move is findd's to explain: `log findd`.
//!
//! [`shown`] draws the numbers and the two lists.

mod shown;

use std::path::Path;

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::index::{self, Status};
use file_kit::lately::Lately;
use file_kit::places::Places;
use file_work::is_in;
use finding::folders;
use serde_json::{Value, json};
use settings_file::files::PLACES_MOST;

use super::added::in_list;
use super::wallpaper::path_of;
use super::{Group, Page};
use crate::ai::Ai;
use crate::change::Edit;
use crate::key::Key::{self, Files};
use crate::rows::{Row, heading, own, ticks};
use crate::store::{Store, StoreCommand};

/// Whether files are in search at all.
const FILES: Key = Files("search.files");
/// Whether what is inside them is.
const INSIDE: Key = Files("search.inside");
/// Whether they are read while a battery runs down.
const BATTERY: Key = Files("search.battery");
/// Whether Atlas keeps what the person looked for.
const REMEMBER: Key = Files("search.remember");
/// The folders beside the home.
const ADD: Key = Files("search.add");
/// The folders that are left out.
const SKIP: Key = Files("search.skip");
/// Whether the folders that programs fill are in it.
const BUILT: Key = Files("search.built");

pub(super) const PAGE: Page = Page {
    id: "search",
    group: Group::Search,
    title: || t!("group-search"),
    words: || t!("index-words"),
    rows,
    stays,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    let off = |store: &Store| (!store.is_on(FILES)).then(|| t!("index-off"));
    vec![
        heading(t!("index-files-heading")),
        ticks([(FILES, t!("index-files"))]).words(t!("index-files-words")).ai(Ai::Change),
        ticks([
            (INSIDE, t!("index-inside")),
            (REMEMBER, t!("index-remember")),
            (BATTERY, t!("index-battery")),
        ])
        .dimmed_some(&[INSIDE, BATTERY], off)
        .words(t!("index-remember-words"))
        .ai(Ai::Change),
        own("index", [ADD, SKIP, BUILT], Index::new)
            .words(t!("index-in"))
            .words(t!("index-out"))
            .words(t!("index-again"))
            .words(t!("index-lists-words"))
            .ai(Ai::Read),
    ]
}

/// The person chose these folders, which putting the page back leaves.
fn stays(key: Key, _built: &Value, value: &Value, _plugged: Option<&[String]>) -> Option<Value> {
    (key == ADD || key == SKIP).then(|| value.clone())
}

/// What is told and done here.
#[derive(Clone, Debug, PartialEq)]
enum IndexCommand {
    /// How the index is, or none when nobody says it.
    Heard(Option<Status>),
    /// The settings changed.
    Look,
    /// Asks for a folder that is to be in it.
    Add,
    Added(Option<FileRef>),
    /// Asks for a folder that is to be left out.
    LeaveOut,
    LeftOut(Option<FileRef>),
    /// This folder, which was added, is no longer in it.
    TakeOut(String),
    /// This folder, which was left out, is in it again.
    PutIn(String),
    /// Whether the folders that programs fill are in it.
    Built(bool),
    /// The index is to be built again.
    Again,
    /// It will be, or why not.
    Noted(Result<(), String>),
}

impl Commands for IndexCommand {
    fn id(&self) -> &'static str {
        match self {
            IndexCommand::Heard(_) => "index.heard",
            IndexCommand::Look => "index.look",
            IndexCommand::Add => "index.add",
            IndexCommand::Added(_) => "index.added",
            IndexCommand::LeaveOut => "index.leave-out",
            IndexCommand::LeftOut(_) => "index.left-out",
            IndexCommand::TakeOut(_) => "index.take-out",
            IndexCommand::PutIn(_) => "index.put-in",
            IndexCommand::Built(_) => "index.built",
            IndexCommand::Again => "index.again",
            IndexCommand::Noted(_) => "index.noted",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            IndexCommand::Heard(_)
            | IndexCommand::Look
            | IndexCommand::Added(_)
            | IndexCommand::LeftOut(_)
            | IndexCommand::Noted(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            IndexCommand::Add => t!("index-add"),
            IndexCommand::LeaveOut => t!("index-leave-out"),
            IndexCommand::TakeOut(_) | IndexCommand::PutIn(_) | IndexCommand::Built(false) => {
                t!("startup-remove")
            }
            IndexCommand::Built(true) => t!("index-put-in"),
            IndexCommand::Again => t!("index-again"),
            _ => return None,
        })
    }
}

/// How far it is, and the folders.
struct Index {
    store: Shared<Store>,
    /// What findd said last; none while nobody says it.
    status: Option<Status>,
    /// Whether the person's searches are kept, as it was known last.
    remembers: bool,
}

/// The folders in the list of `key`.
fn list(store: &Store, key: Key) -> Vec<String> {
    serde_json::from_value(store.value(key)).unwrap_or_default()
}

/// What is to be done about a folder that the person chose.
#[derive(Debug, PartialEq)]
enum Choice {
    /// It is put into the list of this key, or taken out of it.
    Set(Key, bool),
    /// Nothing, for this reason.
    Nothing(Text),
}

/// What it takes to have the folder `path` in the index of the person whose
/// home is `home`, who added the folders `add` and left out `skip`.
fn putting_in(path: &str, home: &str, add: &[String], skip: &[String]) -> Choice {
    if skip.iter().any(|one| one == path) {
        return Choice::Set(SKIP, false);
    }
    if let Some(out) = skip.iter().find(|out| is_in(path, out)) {
        let places = Places::new(home);
        return Choice::Nothing(t!("index-in-left-out", folder = places.words(out)));
    }
    if is_in(path, home) || add.iter().any(|one| is_in(path, one)) {
        return Choice::Nothing(t!("index-is-in"));
    }
    if folders::is_away(path) {
        return Choice::Nothing(t!("index-is-away"));
    }
    if !folders::can_be_added(path, home) {
        return Choice::Nothing(t!("index-not-this"));
    }
    Choice::Set(ADD, true)
}

/// The same for leaving the folder `path` out.
fn leaving_out(path: &str, home: &str, add: &[String], skip: &[String]) -> Choice {
    if add.iter().any(|one| one == path) {
        return Choice::Set(ADD, false);
    }
    if path == home {
        return Choice::Nothing(t!("index-not-home"));
    }
    let is_there = is_in(path, home) || add.iter().any(|one| is_in(path, one));
    if !is_there || skip.iter().any(|one| is_in(path, one)) {
        return Choice::Nothing(t!("index-is-out"));
    }
    Choice::Set(SKIP, true)
}

impl Index {
    fn new(store: Shared<Store>) -> Index {
        let remembers = store.get().is_on(REMEMBER);
        Index { store, status: None, remembers }
    }

    fn places(&self) -> Places {
        Places::new(self.store.get().home().to_string_lossy())
    }

    /// Does what `choose` says about the folder that was asked for.
    fn chosen(
        &self,
        folder: Option<FileRef>,
        choose: fn(&str, &str, &[String], &[String]) -> Choice,
        cx: &mut Cx<Index>,
    ) {
        let Some(folder) = folder else { return };
        let Some(path) = path_of(&folder) else {
            cx.show_note(t!("slide-unnamed"));
            return;
        };
        let choice = {
            let store = self.store.get();
            let home = store.home().to_string_lossy();
            choose(&path, &home, &list(&store, ADD), &list(&store, SKIP))
        };
        match choice {
            Choice::Set(key, there) => {
                cx.send(&self.store, in_list(key, path, there, PLACES_MOST));
            }
            Choice::Nothing(why) => {
                cx.show_note(why);
            }
        }
    }

    /// Forgets what the person looked for, once that is not to be kept.
    /// Atlas does so, too, but it may not run.
    fn look(&mut self, cx: &mut Cx<Index>) {
        let remembers = self.store.get().is_on(REMEMBER);
        if self.remembers && !remembers {
            let places = self.places();
            let forget = move || {
                let write = Lately::read(&places).forget_searches();
                write.map_or(Ok(()), file_kit::lately::Write::write)
            };
            cx.spawn_blocking(forget, IndexCommand::Noted);
        }
        self.remembers = remembers;
    }
}

impl Component for Index {
    type Command = IndexCommand;

    fn view(&self) -> Element<IndexCommand> {
        shown::page(self)
    }

    fn subscriptions(&self) -> Subscriptions<IndexCommand> {
        let findd = self.store.get().computer().findd.clone();
        subscriptions![
            changes(&self.store, IndexCommand::Look),
            index::news(&findd, IndexCommand::Heard),
        ]
    }

    fn command_state(&self, command: &IndexCommand) -> CommandState {
        let store = self.store.get();
        let key = match command {
            IndexCommand::Add | IndexCommand::TakeOut(_) => ADD,
            IndexCommand::LeaveOut | IndexCommand::PutIn(_) => SKIP,
            IndexCommand::Built(_) => BUILT,
            _ => FILES,
        };
        if key != FILES && store.is_fixed(key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        let is_full = || list(&store, key).len() >= PLACES_MOST;
        match command {
            IndexCommand::Add | IndexCommand::LeaveOut | IndexCommand::Again
                if !store.is_on(FILES) =>
            {
                CommandState::unavailable(t!("index-off"))
            }
            IndexCommand::Add | IndexCommand::LeaveOut if is_full() => {
                CommandState::unavailable(t!("index-list-full", most = PLACES_MOST))
            }
            IndexCommand::Again if self.status.is_none() => {
                CommandState::unavailable(t!("index-unknown"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: IndexCommand, cx: &mut Cx<Index>) {
        match command {
            IndexCommand::Heard(status) => self.status = status,
            IndexCommand::Look => self.look(cx),
            IndexCommand::Add => {
                let request = FolderRequest::new().title(t!("index-add-title"));
                cx.choose_folder(request, IndexCommand::Added);
            }
            IndexCommand::Added(folder) => self.chosen(folder, putting_in, cx),
            IndexCommand::LeaveOut => {
                let request = FolderRequest::new().title(t!("index-leave-out-title"));
                cx.choose_folder(request, IndexCommand::LeftOut);
            }
            IndexCommand::LeftOut(folder) => self.chosen(folder, leaving_out, cx),
            IndexCommand::TakeOut(path) => {
                cx.send(&self.store, in_list(ADD, path, false, PLACES_MOST));
            }
            IndexCommand::PutIn(path) => {
                cx.send(&self.store, in_list(SKIP, path, false, PLACES_MOST));
            }
            IndexCommand::Built(there) => {
                let edit = Edit::new(move |_| json!(there));
                cx.send(&self.store, StoreCommand::Edit(BUILT, edit));
            }
            IndexCommand::Again => {
                let findd = self.store.get().computer().findd.clone();
                let ask = move || again(&findd);
                cx.spawn_blocking(ask, IndexCommand::Noted);
            }
            IndexCommand::Noted(Ok(())) => {}
            IndexCommand::Noted(Err(why)) => {
                cx.show_note(t!("index-not-done", why = why));
            }
        }
    }
}

/// Has the index of the findd at `socket` built again.
pub(super) fn again(socket: &Path) -> Result<(), String> {
    index::build_again(socket).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/users/dana";

    fn nothing(why: Text) -> Choice {
        Choice::Nothing(why)
    }

    #[test]
    fn a_folder_is_added_only_where_it_is_not_in_search_yet() {
        let (add, skip) = (["/shared/plans".to_owned()], [format!("{HOME}/diary")]);
        let choice = |path: &str| putting_in(path, HOME, &add, &skip);
        assert_eq!(choice("/shared/family"), Choice::Set(ADD, true));
        // It is there again once it is not left out.
        assert_eq!(choice("/users/dana/diary"), Choice::Set(SKIP, false));
        let out = t!("index-in-left-out", folder = Places::new(HOME).words("/users/dana/diary"));
        assert_eq!(choice("/users/dana/diary/2025"), nothing(out));
        for path in [HOME, "/users/dana/documents", "/shared/plans", "/shared/plans/a"] {
            assert_eq!(choice(path), nothing(t!("index-is-in")), "{path}");
        }
        assert_eq!(choice("/volumes/STICK/a"), nothing(t!("index-is-away")));
        assert_eq!(choice("/"), nothing(t!("index-not-this")));
    }

    #[test]
    fn a_folder_is_left_out_only_where_it_is_in_search() {
        let (add, skip) = (["/shared/plans".to_owned()], [format!("{HOME}/diary")]);
        let choice = |path: &str| leaving_out(path, HOME, &add, &skip);
        assert_eq!(choice("/users/dana/letters"), Choice::Set(SKIP, true));
        assert_eq!(choice("/shared/plans/old"), Choice::Set(SKIP, true));
        assert_eq!(choice("/shared/plans"), Choice::Set(ADD, false));
        assert_eq!(choice(HOME), nothing(t!("index-not-home")));
        for path in ["/users/dana/diary", "/users/dana/diary/2025", "/shared/family", "/users"] {
            assert_eq!(choice(path), nothing(t!("index-is-out")), "{path}");
        }
    }
}
