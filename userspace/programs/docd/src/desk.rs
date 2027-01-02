// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one program that asks has open, and which of its requests make
//! sense.

use std::collections::BTreeMap;

use file_work::ask::{Client, ITEMS_MAX, OPEN_MAX, Refusal, Work};
use file_work::plan::{Act, Item, can_lead};
use file_work::{is_plain, ledger, split, trash};

use crate::who::Who;

/// The number of a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Conn(pub u64);

/// How many folders one connection has looked into at once: a drive that
/// does not answer keeps a thread each.
const LOOKS_MAX: usize = 8;

/// How many lines in a row that make no sense end a connection.
const MISTAKES_MAX: u8 = 3;

/// A request that is not answered to its end.
#[derive(Debug, PartialEq, Eq)]
pub enum Open {
    /// Work whose items are not all there yet.
    Gathers(Box<Work>),
    /// Work that became this job, whether or not that shows yet.
    Job(u64),
    /// The list of jobs.
    Jobs,
    /// What undo and redo would do.
    Back,
    /// A folder is looked into, the Trash is listed, or something else that
    /// a thread does.
    Looks,
    /// The list of recent files is followed.
    Recents,
    /// It is the desktop, and waits for what to start.
    Desktop,
    /// The person chooses files for it in this chooser.
    Chooser(u64),
    /// It is the window of this chooser.
    Choosing(u64),
    /// The person signs in for it in the window of this sign-in.
    SignIn(u64),
    /// It is that window.
    Signing(u64),
    /// What is in a file is read.
    Inside,
    /// It follows a file in its hands.
    Watches,
}

/// One connection.
#[derive(Debug)]
pub struct Desk {
    /// Who is at the other end.
    pub who: Who,
    /// Whether it said which words it speaks.
    pub greeted: bool,
    mistakes: u8,
    open: BTreeMap<u32, Open>,
}

impl Desk {
    /// The desk of `who`.
    pub fn new(who: Who) -> Desk {
        Desk { who, greeted: false, mistakes: 0, open: BTreeMap::new() }
    }

    /// The process that a prompt opens for: none for an app, which has no
    /// work that needs one.
    pub fn program(&self) -> u32 {
        self.who.program().unwrap_or_default()
    }

    /// Takes that a line made sense, or none. Whether the connection stays.
    pub fn made_sense(&mut self, sense: bool) -> bool {
        self.mistakes = if sense { 0 } else { self.mistakes + 1 };
        self.mistakes < MISTAKES_MAX
    }

    /// Opens the request `id`.
    ///
    /// # Errors
    ///
    /// Why it cannot be.
    pub fn open(&mut self, id: u32, open: Open) -> Result<(), Refusal> {
        if self.open.contains_key(&id) {
            return Err(Refusal::Words);
        }
        let looks = open == Open::Looks && self.all(&open).len() >= LOOKS_MAX;
        if looks || self.open.len() >= OPEN_MAX {
            return Err(Refusal::TooMany);
        }
        self.open.insert(id, open);
        Ok(())
    }

    /// Takes that the request `id` is over, and gives what it was.
    pub fn close(&mut self, id: u32) -> Option<Open> {
        self.open.remove(&id)
    }

    /// What is open under `id`.
    pub fn opened(&mut self, id: u32) -> Option<&mut Open> {
        self.open.get_mut(&id)
    }

    /// The requests that are open as `open`.
    pub fn all(&self, open: &Open) -> Vec<u32> {
        self.open.iter().filter(|(_, one)| *one == open).map(|(id, _)| *id).collect()
    }
}

/// Whether docd does this work when it is asked for.
///
/// # Errors
///
/// Why not.
pub fn check(work: &Work) -> Result<(), Refusal> {
    let items = &work.items.items;
    if items.len() > ITEMS_MAX {
        return Err(Refusal::TooLong);
    }
    let is_act = match &work.act {
        Act::Undo | Act::Empty | Act::Look => false,
        Act::Point(to) => can_lead(to),
        Act::Share(_) => items.iter().all(|item| work.act.rights(&item.path).is_some()),
        Act::Pack(pack) => {
            // All of them go into one archive, which takes nobody's name: a
            // job that goes on after a power cut knows by an item that is
            // not free that the archive is whole.
            let to = items.first().map(|item| &item.to);
            let goes_there = |item: &Item| item.free && Some(&item.to) == to;
            (!pack.locked || pack.format.locks()) && items.iter().all(goes_there)
        }
        _ => true,
    };
    let has_ledger = work.ledger.is_some();
    let sound = is_act
        && work.client.as_ref().is_none_or(is_client)
        && items.iter().all(|item| is_sound(&work.act, item))
        && items.iter().filter_map(|item| item.entry.as_ref()).all(|entry| {
            // One that nobody would write down is a mistake.
            has_ledger && ledger::is_entry(entry)
        })
        && work
            .ledger
            .as_ref()
            .is_none_or(|name| matches!(work.act, Act::Copy | Act::Move) && ledger::is_name(name))
        && (!items.is_empty() || work.items.more);
    if sound { Ok(()) } else { Err(Refusal::Words) }
}

/// Whether an AI client can go by its name, which stands in a line of a menu,
/// and its app is one.
fn is_client(Client { name, app }: &Client) -> bool {
    let is_name =
        !name.is_empty() && name.len() <= Client::NAME_MAX && !name.contains(char::is_control);
    is_name && app.as_ref().is_none_or(|app| !app.id.is_empty())
}

fn is_sound(act: &Act, item: &Item) -> bool {
    let is_file = |path: &str| is_plain(path) && path != "/";
    let from = match act {
        Act::MakeFolder => item.path.is_empty(),
        Act::MakeFile => item.path.is_empty() || is_file(&item.path),
        _ => is_file(&item.path),
    };
    let to = item.to.as_deref();
    from && match act {
        Act::Rename => {
            let folder = |path| split(path).map(|(folder, _)| folder);
            to.is_some_and(|to| is_file(to) && folder(to) == folder(&item.path))
        }
        Act::Copy
        | Act::Move
        | Act::Link
        | Act::MakeFolder
        | Act::MakeFile
        | Act::Pack(_)
        | Act::Unpack(_) => to.is_some_and(is_file),
        Act::PutBack => trash::holds(&item.path) && to.is_none_or(is_file),
        _ => to.is_none(),
    }
}

#[cfg(test)]
mod tests {
    use file_work::archive::{Format, Pack, Unpack};
    use file_work::ask::{Client, ITEMS_MAX, Items, OPEN_MAX, Refusal, Work};
    use file_work::ledger;
    use file_work::plan::{Act, Item, Rights};

    use super::{Desk, Open, check};
    use crate::who::{AppKey, Who};

    fn work(act: Act, items: &[Item]) -> Work {
        let items = Items { items: items.to_vec(), more: false };
        Work { act, items, check: false, ledger: None, client: None }
    }

    #[test]
    fn only_a_copy_or_a_move_has_a_ledger_and_lines_for_it() {
        let item = |entry: &str| Item { entry: Some(entry.into()), ..Item::going("/a/b", "/c/d") };
        let work = |act: Act, name: Option<&str>, item: Item| {
            let ledger = name.map(str::to_owned);
            check(&Work { ledger, ..work(act, &[item]) })
        };
        let photos = Some("photos");
        assert_eq!(work(Act::Copy, photos, item("one")), Ok(()));
        assert_eq!(work(Act::Move, photos, Item::going("/a/b", "/c/d")), Ok(()));
        for refused in [
            work(Act::Link, photos, item("one")),
            work(Act::Copy, None, item("one")),
            work(Act::Copy, Some("../photos"), item("one")),
            work(Act::Copy, Some(".profile"), item("one")),
            work(Act::Copy, photos, item("one\ntwo")),
            work(Act::Copy, photos, item(&"a".repeat(ledger::ENTRY_MAX + 1))),
        ] {
            assert_eq!(refused, Err(Refusal::Words));
        }
    }

    #[test]
    fn a_client_goes_by_a_name_that_stands_in_a_line() {
        let work = |name: &str, id: Option<&str>| {
            let work = work(Act::Copy, &[Item::going("/a/b", "/c/d")]);
            let app = id.map(|id| AppKey { id: id.into(), key: String::new() });
            check(&Work { client: Some(Client { name: name.into(), app }), ..work })
        };
        assert_eq!(work("Helper of Dana", None), Ok(()));
        assert_eq!(work("Helper", Some("org.example.draw")), Ok(()));
        assert_eq!(work("Helper", Some("")), Err(Refusal::Words));
        for refused in ["", "one\ntwo", &"a".repeat(Client::NAME_MAX + 1)] {
            assert_eq!(work(refused, None), Err(Refusal::Words));
        }
    }

    fn pack(format: Format, locked: bool) -> Act {
        Act::Pack(Pack { format, locked, password: None, throw: false })
    }

    #[test]
    fn work_that_makes_no_sense_is_refused() {
        let (path, to) = (Item::new("/a/b"), Item::going("/a/b", "/c/d"));
        let thrown = "/users/dana/.local/share/Trash/files/b";
        let free = Item { free: true, ..to.clone() };
        for (act, item) in [
            (Act::Copy, &to),
            (Act::Move, &to),
            (Act::Link, &to),
            (Act::Rename, &Item::going("/a/b", "/a/d")),
            (Act::PutBack, &Item::new(thrown)),
            (Act::PutBack, &Item::going(thrown, "/c/d")),
            (Act::PutBack, &Item::new("/volumes/STICK/.Trash-1000/files/b/c")),
            (Act::Trash, &path),
            (Act::Delete, &path),
            (Act::Rights(Rights::default()), &path),
            (Act::Share([("/a/b".into(), Rights::default())].into()), &path),
            (Act::Point("../e".into()), &path),
            (Act::MakeFolder, &Item::going("", "/a/new")),
            (Act::MakeFile, &Item::going("", "/a/new")),
            (Act::MakeFile, &to),
            (Act::Unpack(Unpack::default()), &to),
            (pack(Format::Zip, true), &free),
            (pack(Format::TarZst, false), &free),
        ] {
            assert_eq!(check(&work(act.clone(), std::slice::from_ref(item))), Ok(()), "{act:?}");
        }
        for (act, item) in [
            (Act::Point(String::new()), &path),
            (Act::Share([("/a".into(), Rights::default())].into()), &path),
            (Act::Point("/e".into()), &to),
            (Act::Undo, &path),
            (Act::Empty, &path),
            (Act::Look, &path),
            (Act::Copy, &path),
            // What is in no Trash does not come out of one.
            (Act::PutBack, &path),
            (Act::PutBack, &to),
            (Act::Unpack(Unpack::default()), &path),
            (pack(Format::Zip, false), &path),
            (pack(Format::Zip, false), &to),
            (pack(Format::TarZst, true), &free),
            (Act::Rename, &to),
            (Act::Trash, &to),
            (Act::MakeFolder, &to),
            (Act::Trash, &Item::new("/")),
            (Act::Trash, &Item::new("a/b")),
            (Act::Trash, &Item::new("/a/../b")),
            (Act::Copy, &Item::going("/a", "/b/")),
        ] {
            let work = work(act.clone(), std::slice::from_ref(item));
            assert_eq!(check(&work), Err(Refusal::Words), "{act:?} {item:?}");
        }
        assert_eq!(check(&work(Act::Trash, &[])), Err(Refusal::Words));
        let apart = [free.clone(), Item { free: true, ..Item::going("/a/e", "/c/e") }];
        assert_eq!(check(&work(pack(Format::Zip, false), &apart)), Err(Refusal::Words));
        let many = vec![path; ITEMS_MAX + 1];
        assert_eq!(check(&work(Act::Trash, &many)), Err(Refusal::TooLong));
    }

    #[test]
    fn a_program_has_so_many_requests_and_mistakes() {
        let mut desk = Desk::new(Who::Person(1));
        for id in 0..OPEN_MAX as u32 {
            assert_eq!(desk.open(id, Open::Jobs), Ok(()));
        }
        assert_eq!(desk.open(0, Open::Back), Err(Refusal::Words));
        assert_eq!(desk.open(1000, Open::Back), Err(Refusal::TooMany));
        assert_eq!(desk.close(5), Some(Open::Jobs));
        assert_eq!(desk.open(1000, Open::Back), Ok(()));
        assert_eq!(desk.all(&Open::Back), [1000]);
        assert!(desk.made_sense(false) && desk.made_sense(false) && desk.made_sense(true));
        assert!(desk.made_sense(false) && desk.made_sense(false) && !desk.made_sense(false));
    }
}
