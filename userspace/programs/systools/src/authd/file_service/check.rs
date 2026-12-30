// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plan of a job as root, before an administrator is asked (ADR 1222):
//! what is refused whatever anyone types, and what each file is now, so
//! that nothing put in its place later is taken for it.
//!
//! A refusal comes of the plan's own words alone. What is on the disk
//! changes only what the prompt says and what the job leaves out: root sees
//! into folders that are closed to the person, and docd(8) and every
//! program that asks it would learn from a refusal what is in them.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead};
use std::iter::successors;
use std::rc::Rc;

use acl::{Acl, Tag};
use file_job::files::{Facts, Files, Held, Kind};
use file_job::start::Asked;
use file_work::allow::{ITEMS_MAX, PLAN_MAX, Refused};
use file_work::plan::{
    self, Act, Item, May, Moment, Plan, Rights, Seen, Step, VERSION, Whom, Word, can_lead,
};
use file_work::{is_in, is_plain, lines, places, split, trash};

use super::words::Thing;

/// The most bytes of a path, and of a name in it, as the kernel takes them.
const PATH_MAX: usize = 4096;
const NAME_MAX: usize = 255;

/// The most people and groups that a change of rights may name.
const WHOM_MAX: usize = 32;

/// The most bytes of an access list that a step gives back.
const LIST_MAX: usize = 4096;

/// What a file is that no file ever is: a job as root leaves out what does
/// not match.
const NEVER: Seen =
    Seen { dev: 0, ino: 0, folder: false, size: 0, modified: Moment(0, 0), changed: Moment(0, 0) };

/// Whom a job is for.
#[derive(Clone, Debug)]
pub(super) struct Person {
    /// Their number.
    pub uid: u32,
    /// The groups they are in, their own among them.
    pub groups: Vec<u32>,
    /// Their home.
    pub home: String,
    /// The homes of the other people.
    pub homes: Vec<String>,
}

/// Reads a plan, to its [`Word::Begin`].
///
/// # Errors
///
/// [`Refused::TooLong`] past the limits, and [`Refused::Unclear`] for what
/// is no plan.
pub(super) fn read(from: impl BufRead) -> Result<Asked, Refused> {
    let mut from = from.take(PLAN_MAX as u64);
    match read_lines(&mut from) {
        // The line that the limit cut is no plan's fault.
        Err(Refused::Unclear(_)) if from.limit() == 0 => Err(Refused::TooLong),
        read => read,
    }
}

fn read_lines(from: &mut impl BufRead) -> Result<Asked, Refused> {
    let wrong = |e: io::Error| unclear(e.to_string());
    let plan: Plan = lines::read(from).map_err(wrong)?.ok_or_else(|| unclear("it is empty"))?;
    let mut asked = Asked { plan, items: Vec::new(), steps: Vec::new() };
    loop {
        let word = lines::read(from).map_err(wrong)?.ok_or_else(|| unclear("it has no end"))?;
        match word {
            Word::Items(more) => asked.items.extend(more),
            Word::Steps(more) => asked.steps.extend(more),
            Word::Begin => return Ok(asked),
            _ => return Err(unclear("it has a word that belongs in none")),
        }
        if asked.items.len() + asked.steps.len() > ITEMS_MAX {
            return Err(Refused::TooLong);
        }
    }
}

fn unclear(why: impl Into<String>) -> Refused {
    Refused::Unclear(why.into())
}

/// Why nobody gets `asked` done, if so, an administrator neither.
///
/// # Errors
///
/// [`Refused::Unclear`] for a plan that says too little or too much, and
/// [`Refused::Kept`] for a path that nobody changes by hand.
pub(super) fn is_fit(asked: &Asked, person: &Person) -> Result<(), Refused> {
    let Asked { plan, items, steps } = asked;
    if plan.version != VERSION {
        return Err(unclear(format!("it is of version {}, not {VERSION}", plan.version)));
    }
    // What a job left half copied is cleared as its person, since a prompt
    // could not say what it is for. A job that goes on clears its own.
    if plan.clearing {
        return Err(unclear("it only clears what another job left"));
    }
    if plan.ledger.is_some() {
        return Err(unclear("only what a person does themselves goes into a ledger"));
    }
    match plan.act {
        Act::Empty => return Err(unclear("the Trash is emptied as its person")),
        // Nothing as root reads what somebody sent.
        Act::Pack(_) | Act::Unpack(_) => {
            return Err(unclear("archives are the person's own work"));
        }
        Act::Undo if !items.is_empty() => return Err(unclear("an undo has no items")),
        Act::Undo if steps.is_empty() => return Err(unclear("it undoes nothing")),
        Act::Undo => {}
        _ if !steps.is_empty() => return Err(unclear("only an undo has steps")),
        _ if items.is_empty() => return Err(unclear("it is about nothing")),
        Act::Look if items.len() > 1 => return Err(unclear("it looks into more than a folder")),
        _ => {}
    }
    match &plan.act {
        Act::Rights(rights) => are_rights(rights)?,
        // It is what somebody else owns in a shared folder that an
        // administrator is asked about, and all of that gets the same.
        Act::Share(_) => {
            let rights = |item: &Item| plan.act.rights(&item.path);
            let first = items.first().and_then(rights);
            let first = first.ok_or_else(|| unclear("it shares a folder with nobody"))?;
            if items.iter().any(|item| rights(item) != Some(first)) {
                return Err(unclear("it gives each item other rights"));
            }
            are_rights(first)?;
        }
        Act::Point(to) => leads(to)?,
        _ => {}
    }
    for item in items {
        is_item(&plan.act, item)?;
        is_free(&plan.act, item, person)?;
    }
    for step in steps {
        is_step(step)?;
        let (act, item) = undoing(step);
        is_item(&act, &item)?;
        is_free(&act, &item, person)?;
    }
    Ok(())
}

/// Whether `path` is one that the kernel could have.
fn is_whole(path: &str) -> Result<(), Refused> {
    let fits = path.len() <= PATH_MAX && path.split('/').all(|name| name.len() <= NAME_MAX);
    if fits && is_plain(path) {
        return Ok(());
    }
    let shown: String = path.chars().take(NAME_MAX).collect();
    Err(unclear(format!("{shown:?} is no whole path")))
}

/// Whether `item` has what `act` needs, and nothing more.
fn is_item(act: &Act, item: &Item) -> Result<(), Refused> {
    let made = matches!(act, Act::MakeFolder | Act::MakeFile);
    if !(made && item.path.is_empty()) {
        is_whole(&item.path)?;
    }
    let goes = match act {
        Act::Copy
        | Act::Move
        | Act::Rename
        | Act::Link
        | Act::PutBack
        | Act::Pack(_)
        | Act::Unpack(_) => true,
        Act::Trash
        | Act::Delete
        | Act::Rights(_)
        | Act::Share(_)
        | Act::Point(_)
        | Act::Look
        | Act::Empty
        | Act::Undo => false,
        Act::MakeFile => true,
        Act::MakeFolder if item.path.is_empty() => true,
        Act::MakeFolder => return Err(unclear("a folder is made of nothing")),
    };
    // The top has no name: it can only be looked into.
    if *act != Act::Look && !item.path.is_empty() && split(&item.path).is_none() {
        return Err(unclear("it is about the top folder"));
    }
    // What is said to come out of the Trash is in one.
    if *act == Act::PutBack && !trash::holds(&item.path) {
        return Err(unclear("it takes out of the Trash what is in none"));
    }
    match &item.to {
        // For the Trash too: the note there that says where a file was is
        // the person's own to write, and no prompt shows it.
        None if goes => Err(unclear("it does not say where an item goes")),
        Some(_) if !goes => Err(unclear("it says where an item goes that stays")),
        None => Ok(()),
        Some(to) => {
            is_whole(to)?;
            let (folder, _) = split(to).ok_or_else(|| unclear("an item goes to no name"))?;
            let stays = split(&item.path).is_some_and(|(from, _)| from == folder);
            if *act == Act::Rename && !stays {
                return Err(unclear("a new name is in another folder"));
            }
            Ok(())
        }
    }
}

/// Whether a change of rights is one, and short enough to be told.
fn are_rights(rights: &Rights) -> Result<(), Refused> {
    if rights.may.len() + rights.out.len() > WHOM_MAX {
        return Err(unclear(format!("it names more than {WHOM_MAX} people")));
    }
    if rights.mode.is_some_and(|mode| mode & !0o7777 != 0) {
        return Err(unclear("it has a mode that is none"));
    }
    Ok(())
}

fn leads(to: &str) -> Result<(), Refused> {
    if can_lead(to) { Ok(()) } else { Err(unclear("no link can lead there")) }
}

/// Whether what `step` brings back is short enough to be told.
fn is_step(step: &Step) -> Result<(), Refused> {
    match step {
        Step::Rights { access, inherited, .. } => {
            let list = |list: &Option<Vec<u8>>| match list {
                None => true,
                Some(value) => value.len() <= LIST_MAX && Acl::from_value(value).is_some(),
            };
            if !(list(access) && list(inherited)) {
                return Err(unclear("it has an access list that is none"));
            }
            are_rights(&rights_of(step))
        }
        Step::Pointed { to, .. } => leads(to),
        _ => Ok(()),
    }
}

/// Whether no place of the system's or of an app's is in the way, in
/// anyone's home.
fn is_free(act: &Act, item: &Item, person: &Person) -> Result<(), Refused> {
    let near = |home: &&String| {
        let is_near = |path: &str| is_in(path, home) || is_in(home, path);
        is_near(&item.path) || item.to.as_deref().is_some_and(is_near)
    };
    let homes = person.homes.iter().filter(near);
    for home in std::iter::once(&person.home).chain(homes) {
        if let Some(keeper) = places::in_the_way(act, item, home) {
            let stays = Item { to: None, ..item.clone() };
            let path = match &item.to {
                Some(to) if places::in_the_way(act, &stays, home).is_none() => to,
                _ => &item.path,
            };
            return Err(Refused::Kept { path: path.clone(), keeper });
        }
    }
    Ok(())
}

/// Why nobody writes a text into the file at `path`, if so, an administrator
/// neither.
///
/// # Errors
///
/// As [`is_fit`]'s.
pub(super) fn is_writable(path: &str, person: &Person) -> Result<(), Refused> {
    is_whole(path)?;
    if split(path).is_none() {
        return Err(unclear("it is about the top folder"));
    }
    let mut homes = std::iter::once(&person.home).chain(&person.homes);
    match homes.find_map(|home| places::unwritable(path, home)) {
        Some(keeper) => Err(Refused::Kept { path: path.to_owned(), keeper }),
        None => Ok(()),
    }
}

/// A file that is held open, with the folder it is in.
pub(super) struct Opened<F: Files> {
    pub folder: F::Folder,
    pub file: F::File,
    pub facts: Facts,
}

/// Opens the regular file at `path` as root, but only if `person` can read it
/// too; none otherwise.
pub(super) fn opened<F: Files>(files: &F, path: &str, person: &Person) -> Option<Opened<F>> {
    let (above, name) = split(path)?;
    let look = Look { files, person, from: None, into: None };
    let Place { folder, open: true, .. } = look.place(above).ok()? else { return None };
    let facts = files.facts(&folder, name).ok()??;
    if facts.kind != Kind::File || !look.is_open(&folder, name, &facts, 0o4) {
        return None;
    }
    let file = files.open(&folder, name).ok()?;
    // Another one may have taken the name since.
    let is_it = files.facts_of(Held::File(&file)).is_ok_and(|held| {
        (held.seen, held.mode, held.owner) == (facts.seen, facts.mode, facts.owner)
    });
    is_it.then_some(Opened { folder, file, facts })
}

/// What undoes `step`, as an act of its own with one item.
fn undoing(step: &Step) -> (Act, Item) {
    match step {
        Step::Made { path, .. } | Step::Back { path, .. } => (Act::Trash, Item::new(path.as_str())),
        Step::New { path, .. } => (Act::Delete, Item::new(path.as_str())),
        Step::Gone { path, folder: true, .. } => (Act::MakeFolder, Item::going("", path.as_str())),
        Step::Gone { path, .. } => (Act::MakeFile, Item::going("", path.as_str())),
        Step::Moved { from, to, .. } => (Act::Move, Item::going(to.as_str(), from.as_str())),
        Step::Found { from, to, .. } => (Act::Copy, Item::going(to.as_str(), from.as_str())),
        Step::Trashed { from, at, .. } => (Act::PutBack, Item::going(at.as_str(), from.as_str())),
        Step::Pointed { path, to, .. } => (Act::Point(to.clone()), Item::new(path.as_str())),
        Step::Rights { path, .. } => (Act::Rights(rights_of(step)), Item::new(path.as_str())),
    }
}

/// The rights that undoing `step` gives back; none for another step. Whom
/// the list for what is made in a folder names has them too, as it is made.
fn rights_of(step: &Step) -> Rights {
    let Step::Rights { owner, group, mode, access, inherited, .. } = step else {
        return Rights::default();
    };
    let given = |bits: u8| match bits {
        0 => May::Nothing,
        bits if bits & 0o2 != 0 => May::Change,
        bits if bits & 0o4 != 0 => May::Read,
        _ => May::Pass,
    };
    let mut may: Vec<(Whom, May)> = Vec::new();
    for list in [access, inherited].into_iter().flatten().filter_map(|list| Acl::from_value(list)) {
        let mask = list.mask().unwrap_or(0o7);
        for entry in &list.entries {
            let (whom, bits) = match entry.tag {
                Tag::User => (Whom::Person(entry.id), entry.perm & mask),
                Tag::Group => (Whom::People(entry.id), entry.perm & mask),
                Tag::Other => (Whom::Others, entry.perm | (*mode & 0o7) as u8),
                Tag::UserObj | Tag::GroupObj | Tag::Mask => continue,
            };
            match may.iter_mut().find(|(of, _)| *of == whom) {
                Some((_, had)) => *had = (*had).max(given(bits)),
                None => may.push((whom, given(bits))),
            }
        }
    }
    let (owner, group, mode) = (Some(*owner), Some(*group), Some(*mode));
    Rights { owner, group, mode, may, ..Rights::default() }
}

/// Fills in what authd alone says in a plan: whom it is for, that nothing
/// changed after `as_of` counts, and which file each item and step means.
/// Returns what each is, for the prompt.
pub(super) fn fill<F: Files>(
    files: &F,
    asked: &mut Asked,
    person: &Person,
    as_of: Moment,
) -> Vec<Thing> {
    asked.plan.person = plan::Person { uid: person.uid, home: person.home.clone() };
    asked.plan.as_of = Some(as_of);
    let act = asked.plan.act.clone();
    // The prompt says what of a share an administrator is asked about.
    let first = asked.items.first().and_then(|item| act.rights(&item.path));
    let act = Rc::new(first.map_or(act.clone(), |rights| Act::Rights(rights.clone())));
    let mut look = Look { files, person, from: None, into: None };
    let mut things = Vec::with_capacity(asked.items.len() + asked.steps.len());
    for item in &mut asked.items {
        let there = look.item(&item.path);
        if !item.path.is_empty() {
            let now = there.as_ref().map_or(NEVER, |(facts, _)| facts.seen);
            let same = item.seen.is_none_or(|seen| seen.same_content(&now));
            item.seen = Some(if same { now } else { NEVER });
        }
        let to = item.to.as_deref().map(|to| look.target(to));
        // The folder may be missing: only what comes out of the Trash gets
        // it made again.
        item.into = to.as_ref().and_then(|to| to.folder).or_else(|| {
            let made = matches!(*act, Act::PutBack);
            (item.to.is_some() && !made).then_some((0, 0))
        });
        // One that takes the next free name replaces nothing.
        let taken = !item.free && to.is_some_and(|to| to.taken);
        things.push(thing(&act, item, there, taken));
    }
    if *act == Act::Rename {
        // A new name that is the old one of another item is free by then.
        let old: HashSet<String> = things.iter().map(|thing| thing.path.clone()).collect();
        for thing in &mut things {
            thing.taken &= !thing.to.as_ref().is_some_and(|to| old.contains(to));
        }
    }
    let moved = moved_after(&asked.steps);
    for (step, moved) in asked.steps.iter_mut().zip(moved) {
        let (act, item) = undoing(step);
        let mut there = look.item(&item.path);
        let is_it = |(facts, _): &(Facts, bool), seen: &Seen| facts.seen.same_file(seen);
        if there.is_none()
            && let Some(moved) = moved
        {
            // It is back at its path by the time that its turn comes, and
            // perhaps with another number. The job looks whether it is the
            // one that it took back there itself.
            there = look.item(&moved);
        } else if let Some(seen) = step.seen_mut()
            && !there.as_ref().is_some_and(|there| is_it(there, seen))
        {
            *seen = NEVER;
        }
        // No bit but those of the prompt's words comes back unseen.
        if let Step::Gone { mode, .. } = step {
            *mode &= 0o755;
        }
        let taken = item.to.as_deref().is_some_and(|to| look.target(to).taken);
        things.push(thing(&Rc::new(act), &item, there, taken));
    }
    things
}

/// For each of the `steps` that says which rights a file had, the path that
/// a later one took it to. A move to a shared folder has both.
fn moved_after(steps: &[Step]) -> Vec<Option<String>> {
    let mut later: HashMap<&str, &str> = HashMap::new();
    let mut moved = vec![None; steps.len()];
    for (step, moved) in steps.iter().zip(&mut moved).rev() {
        match step {
            Step::Moved { from, to, .. } | Step::Found { from, to, .. } => {
                later.insert(from, to);
            }
            Step::Rights { path, .. } => {
                let mut above = successors(Some(&**path), |path| split(path).map(|(at, _)| at));
                *moved =
                    above.find_map(|at| Some(format!("{}{}", later.get(at)?, &path[at.len()..])));
            }
            _ => {}
        }
    }
    moved
}

fn thing(act: &Rc<Act>, item: &Item, there: Option<(Facts, bool)>, taken: bool) -> Thing {
    Thing {
        act: act.clone(),
        path: item.path.clone(),
        to: item.to.clone(),
        kind: there.map(|(facts, _)| facts.kind),
        size: there.map_or(0, |(facts, _)| facts.seen.size),
        closed: there.is_some_and(|(_, open)| !open),
        taken,
        group: there.map(|(facts, _)| facts.owner.1),
    }
}

/// A folder that is held open.
struct Place<F: Files> {
    path: String,
    folder: F::Folder,
    id: (u64, u64),
    /// Whether the person comes to what is in it.
    open: bool,
}

/// What is known of a place that an item goes to.
struct Target {
    /// Its folder, if there is one.
    folder: Option<(u64, u64)>,
    /// Whether its name is in use.
    taken: bool,
}

/// Looks at files as root, one part of a path at a time and through no
/// link. Most items of a plan are in one folder and go to one: each last
/// one stays open.
struct Look<'a, F: Files> {
    files: &'a F,
    person: &'a Person,
    from: Option<Place<F>>,
    into: Option<Place<F>>,
}

impl<F: Files> Look<'_, F> {
    /// What the file at `path` is, and whether the person can open it; none
    /// when it is not there or cannot be looked at.
    fn item(&mut self, path: &str) -> Option<(Facts, bool)> {
        if path == "/" {
            let top = self.files.top().ok()?;
            return Some((self.files.facts_of(Held::Folder(&top)).ok()?, true));
        }
        let (folder, name) = split(path)?;
        if self.from.as_ref().is_none_or(|place| place.path != folder) {
            self.from = self.place(folder).ok();
        }
        let place = self.from.as_ref()?;
        let facts = self.files.facts(&place.folder, name).ok()??;
        let need = if facts.kind == Kind::Folder { 0o5 } else { 0o4 };
        let open = place.open
            && (facts.kind == Kind::Link || self.is_open(&place.folder, name, &facts, need));
        Some((facts, open))
    }

    fn target(&mut self, path: &str) -> Target {
        let nowhere = Target { folder: None, taken: false };
        let Some((folder, name)) = split(path) else { return nowhere };
        if self.into.as_ref().is_none_or(|place| place.path != folder) {
            self.into = self.place(folder).ok();
        }
        let Some(place) = &self.into else { return nowhere };
        let taken = !matches!(self.files.facts(&place.folder, name), Ok(None));
        Target { folder: Some(place.id), taken }
    }

    /// The folder at `path`.
    fn place(&self, path: &str) -> io::Result<Place<F>> {
        let mut folder = self.files.top()?;
        let mut id = self.files.facts_of(Held::Folder(&folder))?.id();
        let mut open = true;
        let mut names = path.split('/').filter(|name| !name.is_empty()).peekable();
        while let Some(name) = names.next() {
            let next = self.files.enter(&folder, name)?;
            let facts = self.files.facts_of(Held::Folder(&next))?;
            // To pass a folder is one thing, to see what is in it another.
            let need = if names.peek().is_some() { 0o1 } else { 0o5 };
            open = open && self.is_open(&folder, name, &facts, need);
            (folder, id) = (next, facts.id());
        }
        Ok(Place { path: path.to_owned(), folder, id, open })
    }

    /// Whether the person has the rights `need` to `name` in `folder`. Not
    /// when nothing says so.
    fn is_open(&self, folder: &F::Folder, name: &str, facts: &Facts, need: u8) -> bool {
        self.files.lists(folder, name).is_ok_and(|lists| {
            let list = lists.access.as_deref().and_then(Acl::from_value);
            let list = list.unwrap_or_else(|| Acl::from_mode(facts.mode));
            may(&list, facts.owner, self.person, need)
        })
    }
}

/// Whether `person` has the rights `need` by `list`, that of a file of
/// `owner`, a person and a group: the one entry that fits them best decides,
/// or for groups any that fits.
fn may(list: &Acl, owner: (u32, u32), person: &Person, need: u8) -> bool {
    let mask = list.mask().unwrap_or(0o7);
    let gives = |perm: u8| perm & need == need;
    if person.uid == owner.0 {
        return list.entries.iter().any(|e| e.tag == Tag::UserObj && gives(e.perm));
    }
    if let Some(named) = list.get(Tag::User, person.uid) {
        return gives(named.perm & mask);
    }
    let mut groups = list
        .entries
        .iter()
        .filter(|e| match e.tag {
            Tag::GroupObj => person.groups.contains(&owner.1),
            Tag::Group => person.groups.contains(&e.id),
            _ => false,
        })
        .peekable();
    if groups.peek().is_some() {
        return groups.any(|e| gives(e.perm & mask));
    }
    list.entries.iter().any(|e| e.tag == Tag::Other && gives(e.perm))
}
