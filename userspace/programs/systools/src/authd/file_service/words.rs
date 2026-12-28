// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of the prompt that asks an administrator to allow a job with
//! files (ADR 1222): how many of what kind, from where, to where, and what
//! else it means. They are made of the plan and of what is on the disk
//! alone, so that no program asks for one thing and does another.
//!
//! What a name may try is taken from it: a character that shows as nothing
//! or turns the text stands as its escape, and a quotation mark as a plain
//! one, so that no name ends its quotation. What the person should not miss
//! is listed first: what belongs to the system, what is closed to them, and
//! what gets another name.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::mem::discriminant;
use std::rc::Rc;

use accounts::request::{PLAN_WHAT_MOST, PLAN_WORDS_MAX, PlanWords};
use file_job::files::Kind;
use file_work::places::{self, HOME_FOLDERS};
use file_work::plan::{Act, May, Plan, Rights, Whom};
use file_work::{is_in, split};
use manifest::unseen::shown_as_is;

/// The part of the system that an administrator changes by hand.
const SETTINGS: &str = "/system/settings";

/// The warning about a change to the system.
pub(in super::super) const FOR_EVERYONE: &str = "This changes how Dukovo works for everyone here.";

/// The most characters of a name, and of a path, in the words.
pub(in super::super) const NAME_MAX: usize = 40;
const PATH_MAX: usize = 60;

/// One thing that a job is about.
#[derive(Clone, Debug)]
pub(super) struct Thing {
    /// What is done with it: for an undo, what undoes the step.
    pub act: Rc<Act>,
    /// Its path; empty for what is made of nothing.
    pub path: String,
    /// Where it goes, or what is made.
    pub to: Option<String>,
    /// What it is; none when nothing is there.
    pub kind: Option<Kind>,
    /// Its size.
    pub size: u64,
    /// Whether the person cannot open it, or cannot come to it.
    pub closed: bool,
    /// Whether something has the name `to` already.
    pub taken: bool,
}

impl Thing {
    fn is_made(&self) -> bool {
        matches!(*self.act, Act::MakeFolder | Act::MakeFile)
    }

    /// Its name: of what is made, the new one.
    fn name(&self) -> &str {
        let path = if self.is_made() { self.to.as_deref() } else { Some(&*self.path) };
        path.and_then(split).map_or("/", |(_, name)| name)
    }

    /// The folder it is in; none for what is made of nothing.
    fn folder(&self) -> Option<&str> {
        split(&self.path).map(|(folder, _)| folder)
    }

    /// The folder it goes to.
    fn target(&self) -> Option<&str> {
        split(self.to.as_deref()?).map(|(folder, _)| folder)
    }

    /// The name it gets, if that is another one.
    fn new_name(&self) -> Option<&str> {
        let (_, new) = split(self.to.as_deref()?)?;
        (new != self.name()).then_some(new)
    }

    /// Whether something of the system's changes with it.
    fn changes_the_system(&self) -> bool {
        let stays = matches!(*self.act, Act::Copy | Act::Link | Act::MakeFile | Act::Look);
        let system = |path: &str| is_in(path, "/system");
        self.to.as_deref().is_some_and(system) || !stays && system(&self.path)
    }

    /// Whether it, or a copy of it, leaves a place that is closed to the
    /// person.
    fn gets_out(&self) -> bool {
        let goes =
            matches!(*self.act, Act::Copy | Act::Move | Act::MakeFile | Act::Trash | Act::PutBack);
        self.closed && goes
    }

    /// Whether it is a folder that goes elsewhere: what is in it is not
    /// looked at before the person says yes.
    fn takes_more_out(&self) -> bool {
        self.kind == Some(Kind::Folder)
            && matches!(*self.act, Act::Copy | Act::Move | Act::Trash | Act::PutBack)
    }

    /// Whether it is a link in the system's settings, or becomes one.
    fn leads_away(&self) -> bool {
        let comes = !places::is_of_settings(&self.path)
            && self.to.as_deref().is_some_and(places::is_of_settings);
        comes && (self.kind == Some(Kind::Link) || *self.act == Act::Link)
    }

    /// Whether everyone may change it afterwards.
    fn is_opened_to_all(&self) -> bool {
        let Act::Rights(rights) = &*self.act else { return false };
        rights.mode.is_some_and(|mode| mode & 0o002 != 0)
            || rights.may.contains(&(Whom::Others, May::Change))
    }
}

/// Whose names the words use.
#[derive(Clone, Debug, Default)]
pub(super) struct Names {
    /// The home of the person who is asked.
    pub home: String,
    /// The homes of the other people, each with its person's name.
    pub homes: Vec<(String, String)>,
    /// The names of the accounts, by their numbers.
    pub people: HashMap<u32, String>,
    /// The names of the groups, by theirs.
    pub groups: HashMap<u32, String>,
}

/// The words for the job `plan`, which is about `things`.
pub(super) fn words(things: &[Thing], plan: &Plan, names: &Names) -> PlanWords {
    // Of a job that goes on, what is no longer there went the first time.
    let left = |thing: &&Thing| !plan.going_on || thing.kind.is_some() || thing.is_made();
    let mut left: Vec<&Thing> = things.iter().filter(left).collect();
    if left.is_empty() {
        left = things.iter().collect();
    }
    let mut things = left;
    things.sort_by_key(|thing| {
        (!thing.changes_the_system(), !thing.gets_out(), thing.new_name().is_none())
    });
    let act = things.first().map(|thing| &*thing.act).filter(|act| {
        // An undo may do several things.
        things.iter().all(|thing| discriminant(&*thing.act) == discriminant(*act))
    });
    PlanWords {
        heading: match act {
            Some(act) => heading(act, &things, names),
            None => format!("Undo what was done with {}?", counted(&things)),
        },
        what: files(&things, act.is_none()),
        places: places(act, &things, plan, names),
        warnings: warnings(&things, plan),
    }
}

/// What is asked when `act` is all that is done.
fn heading(act: &Act, things: &[&Thing], names: &Names) -> String {
    let what = match things {
        [one] => quoted(one.name()),
        many => counted(many),
    };
    let going = |how: &str| match only(things.iter().map(|thing| thing.target())) {
        Some(folder) => format!(" {how} {}", folder_words(folder, names)),
        None => String::new(),
    };
    let one = things.len() == 1;
    match act {
        Act::Copy => format!("Copy {what}{}?", going("into")),
        Act::Move => format!("Move {what}{}?", going("into")),
        Act::Rename => match things {
            [thing] => {
                let new = thing.new_name().unwrap_or(thing.name());
                format!("Rename {what} to {}?", quoted(new))
            }
            _ => format!("Rename {what}?"),
        },
        Act::Link if one => format!("Make a link to {what}{}?", going("in")),
        Act::Link => format!("Make links to {what}{}?", going("in")),
        Act::Point(to) if one => format!("Have the link {what} lead to {}?", quoted(to)),
        Act::Point(to) => format!("Have {what} lead to {}?", quoted(to)),
        Act::Trash => format!("Move {what} to the Trash?"),
        Act::PutBack => format!("Take {what} out of the Trash?"),
        Act::Delete => format!("Delete {what} for good?"),
        Act::MakeFolder if one => format!("Make the folder {what}{}?", going("in")),
        Act::MakeFolder => format!("Make {} folders{}?", things.len(), going("in")),
        Act::MakeFile if one => format!("Make the file {what}{}?", going("in")),
        Act::MakeFile => format!("Make {} files{}?", things.len(), going("in")),
        Act::Rights(_) => format!("Change who may use {what}?"),
        Act::Look => format!("Look into {what} as administrator?"),
        // No thing has one of these: they are the plan's own, or refused.
        Act::Empty | Act::Undo | Act::Pack(_) | Act::Unpack(_) | Act::Share(_) => {
            format!("Undo what was done with {what}?")
        }
    }
}

/// The lines that name the things, or the first of them; with what is done
/// with each when that is `mixed`.
fn files(things: &[&Thing], mixed: bool) -> Vec<String> {
    let listed = if things.len() > PLAN_WHAT_MOST { PLAN_WHAT_MOST - 1 } else { things.len() };
    let line = |thing: &&Thing| {
        let mut line = listed_name(thing.name());
        if let Some(new) = thing.new_name() {
            let to = if matches!(*thing.act, Act::Rename) { "to" } else { "as" };
            line = format!("{line} {to} {}", listed_name(new));
        }
        // A new file that has what is in another one.
        if thing.is_made()
            && let Some((_, of)) = split(&thing.path)
        {
            line = format!("{line}, a copy of {}", listed_name(of));
        }
        let kind = match thing.kind {
            Some(Kind::File) => Some(size(thing.size)),
            Some(Kind::Folder) => Some("folder".into()),
            Some(Kind::Link) => Some("link".into()),
            Some(Kind::Special) => Some("device or socket".into()),
            None if thing.is_made() => None,
            None => Some("not there".into()),
        };
        let done = mixed.then(|| undone(&thing.act).to_owned());
        [Some(line), kind, done].into_iter().flatten().collect::<Vec<_>>().join(", ")
    };
    let mut lines: Vec<String> = things[..listed].iter().map(line).collect();
    if listed < things.len() {
        lines.push(format!("and {} more", things.len() - listed));
    }
    lines
}

/// `name` in a line of the list, in quotation marks if it holds what could be
/// taken for a word of the line's own.
pub(super) fn listed_name(name: &str) -> String {
    if [",", " as ", " to "].iter().any(|word| name.contains(word)) || name.trim() != name {
        return quoted(name);
    }
    clean(name, NAME_MAX)
}

/// What an undo does that also does others things: with one file, by the
/// act that undoes the step.
fn undone(act: &Act) -> &'static str {
    match act {
        Act::Trash => "goes to the Trash",
        Act::Delete => "is taken away if it is empty",
        Act::MakeFolder | Act::MakeFile => "is made again, empty",
        Act::Copy => "is copied back",
        Act::PutBack => "comes out of the Trash",
        Act::Rights(_) => "gets the rights back that it had",
        Act::Point(_) => "leads back to where it led",
        _ => "goes back to where it was",
    }
}

/// The lines that say from where to where, how the job came about, and what
/// the rights become.
fn places(act: Option<&Act>, things: &[&Thing], plan: &Plan, names: &Names) -> Vec<String> {
    let from = several(things.iter().filter_map(|thing| thing.folder()), names);
    let into = several(things.iter().filter_map(|thing| thing.target()), names);
    let whole = |line: Option<String>| line.into_iter();
    let place = match act {
        Some(Act::Rename | Act::MakeFolder) => into.map(|into| format!("in {into}")),
        Some(Act::PutBack) => into.map(|into| format!("to {into}")),
        _ => match (from, into) {
            (Some(from), Some(into)) => Some(format!("from {from} to {into}")),
            (Some(place), None) | (None, Some(place)) => Some(format!("in {place}")),
            (None, None) => None,
        },
    };
    let why = match (plan.act == Act::Undo, plan.going_on) {
        (false, false) => None,
        (true, false) => Some("to undo what was done before"),
        (false, true) => Some("to finish what was cut off before"),
        (true, true) => Some("to finish an undo that was cut off"),
    };
    let look = matches!(act, Some(Act::Look))
        .then(|| "for 5 minutes, and only names, sizes and dates".to_owned());
    let rights = things.iter().filter_map(|thing| match &*thing.act {
        Act::Rights(rights) => Some(rights),
        _ => None,
    });
    let rights = match (only(rights.clone().map(Some)), rights.count()) {
        (Some(all), _) => {
            let folders = things.iter().all(|thing| thing.kind == Some(Kind::Folder));
            rights_words(all, folders, names)
        }
        (None, 0) => None,
        (None, _) => Some("Each gets the rights back that it had.".to_owned()),
    };
    whole(place).chain(why.map(Into::into)).chain(look).chain(rights).collect()
}

/// What else it means.
fn warnings(things: &[&Thing], plan: &Plan) -> Vec<String> {
    let mut lines = Vec::new();
    let count = |is: fn(&Thing) -> bool| things.iter().filter(|thing| is(thing)).count();
    let one = things.len() == 1;
    if count(Thing::changes_the_system) > 0 {
        lines.push(FOR_EVERYONE.to_owned());
    }
    match count(Thing::is_opened_to_all) {
        0 => {}
        _ if one => lines.push("Everyone here may change it from then on.".to_owned()),
        n if n == things.len() => {
            lines.push("Everyone here may change them from then on.".to_owned());
        }
        n => lines.push(format!("Everyone here may change {n} of them from then on.")),
    }
    let out = count(Thing::gets_out);
    if out > 0 {
        let which = if out == things.len() { "This is" } else { "Some of this is" };
        lines.push(format!("{which} closed to you, and may be open to others where it goes."));
    } else {
        let folders = match count(Thing::takes_more_out) {
            0 => None,
            1 if one => Some("it"),
            1 => Some("the folder"),
            _ => Some("the folders"),
        };
        if let Some(folders) = folders {
            lines.push(format!(
                "What is in {folders} may be closed to you, and open to others where it goes."
            ));
        }
    }
    if count(Thing::leads_away) > 0 {
        let (is, leads) = if one {
            ("It is a link", "it leads")
        } else {
            ("Some of these are links", "they lead")
        };
        lines.push(format!("{is}: whoever can change what {leads} to changes the settings."));
    }
    let undo = plan.act == Act::Undo;
    let same = if plan.going_on { " stays if it is the same, and otherwise" } else { "" };
    match count(|thing| thing.taken) {
        // An undo leaves alone what has a name by now.
        _ if undo => {}
        0 => {}
        1 => lines.push(format!("One name is in use there. What has it{same} may be replaced.")),
        n => {
            lines.push(format!("{n} names are in use there. What has them{same} may be replaced."));
        }
    }
    if !undo && things.iter().any(|thing| matches!(*thing.act, Act::Delete)) {
        lines.push(format!("Nobody can bring {} back.", if one { "it" } else { "them" }));
    }
    lines
}

/// What `rights` give, the most to the most people first. `folders` says
/// that they are for nothing but folders, which nobody can run.
fn rights_words(rights: &Rights, folders: bool, names: &Names) -> Option<String> {
    let named = |who: &HashMap<u32, String>, number: u32| {
        who.get(&number).map_or_else(|| format!("number {number}"), |name| clean(name, NAME_MAX))
    };
    let mut may = rights.may.clone();
    if let Some(mode) = rights.mode {
        for (whom, shift) in [(Whom::Others, 0), (Whom::Group, 3), (Whom::Owner, 6)] {
            let given = match mode >> shift & 0o7 {
                bits if bits & 0o2 != 0 => May::Change,
                bits if bits & 0o4 != 0 => May::Read,
                0 => May::Nothing,
                _ => May::Pass,
            };
            if !may.iter().any(|(of, _)| *of == whom) {
                may.push((whom, given));
            }
        }
    }
    may.sort_by_key(|(whom, may)| {
        let whom = match whom {
            Whom::Others => 0,
            Whom::People(_) => 1,
            Whom::Person(_) => 2,
            Whom::Group => 3,
            Whom::Owner => 4,
        };
        (Reverse(*may), whom)
    });
    let who = |whom: Whom| match whom {
        Whom::Owner => "Its owner".to_owned(),
        Whom::Group => "Its group".to_owned(),
        Whom::Others => "Everyone else".to_owned(),
        Whom::Person(number) => named(&names.people, number),
        Whom::People(number) => format!("The group {}", named(&names.groups, number)),
    };
    let owner =
        rights.owner.map(|number| format!("It belongs to {}", named(&names.people, number)));
    let group = rights.group.map(|number| format!("Its group is {}", named(&names.groups, number)));
    let given = may.iter().map(|&(whom, may)| {
        let may = match may {
            May::Change => "may change it",
            May::Read => "may open it",
            May::Pass if folders => "may go through it, and not see what is there",
            May::Pass => "may run it",
            May::Nothing => "may not open it",
        };
        format!("{} {may}", who(whom))
    });
    let out = rights.out.iter().map(|&whom| format!("{} is no longer named", who(whom)));
    let run = rights.run.map(|run| {
        if run { "It may be run as a program" } else { "It is not run as a program" }.to_owned()
    });
    let inside = rights.inside.then(|| "All that is in it gets the same".to_owned());
    let said: Vec<String> =
        inside.into_iter().chain(owner).chain(group).chain(given).chain(out).chain(run).collect();
    let mut line = String::new();
    for (i, words) in said.iter().enumerate() {
        let more = format!("And {} more changes.", said.len() - i);
        // Room for that is kept until the last fits.
        let room = if i + 1 == said.len() { 0 } else { more.chars().count() + 1 };
        if line.chars().count() + words.chars().count() + 2 + room > PLAN_WORDS_MAX {
            line = format!("{line} {more}");
            break;
        }
        let gap = if line.is_empty() { "" } else { " " };
        line = format!("{line}{gap}{words}.");
    }
    (!line.is_empty()).then_some(line)
}

/// How many `things` there are, by their kind if they have one.
fn counted(things: &[&Thing]) -> String {
    let kind = match only(things.iter().map(|thing| thing.kind.as_ref())) {
        Some(Kind::File) => "file",
        Some(Kind::Folder) => "folder",
        Some(Kind::Link) => "link",
        _ => "item",
    };
    let more = if things.len() == 1 { "" } else { "s" };
    format!("{} {kind}{more}", things.len())
}

/// What all of `each` are, if they are the same.
fn only<T: PartialEq>(mut each: impl Iterator<Item = Option<T>>) -> Option<T> {
    let first = each.next()??;
    each.all(|other| other.as_ref() == Some(&first)).then_some(first)
}

/// The first of `folders` and how many more there are; none for none.
fn several<'a>(folders: impl Iterator<Item = &'a str>, names: &Names) -> Option<String> {
    let mut folders = folders.peekable();
    let first = *folders.peek()?;
    let more = folders.collect::<BTreeSet<_>>().len() - 1;
    let first = path_words(first, names);
    Some(match more {
        0 => first,
        1 => format!("{first} and 1 more folder"),
        more => format!("{first} and {more} more folders"),
    })
}

/// The folder at `path` in a sentence.
pub(super) fn folder_words(path: &str, names: &Names) -> String {
    if is_in(path, SETTINGS) {
        return "the system's settings".into();
    }
    let name = quoted(split(path).map_or("/", |(_, name)| name));
    if path == names.home {
        return "your home".into();
    }
    if is_in(path, &names.home) {
        return format!("your folder {name}");
    }
    let of = |(home, _): &&(String, String)| is_in(path, home);
    match names.homes.iter().find(of) {
        Some((home, whose)) if home == path => format!("{}'s home", clean(whose, NAME_MAX)),
        Some((_, whose)) => format!("{}'s folder {name}", clean(whose, NAME_MAX)),
        None => format!("the folder {name}"),
    }
}

/// The folder at `path` by where it is. In the person's own home, the
/// folders each home has are called what the file manager calls them.
pub(super) fn path_words(path: &str, names: &Names) -> String {
    if path == names.home {
        return "your home".into();
    }
    let below = path.strip_prefix(names.home.as_str()).and_then(|rest| rest.strip_prefix('/'));
    if let Some(below) = below {
        let (first, rest) =
            below.split_once('/').map_or((below, ""), |(first, _)| (first, &below[first.len()..]));
        if HOME_FOLDERS.contains(&first) {
            let called = first[..1].to_uppercase() + &first[1..];
            return path_shown(&format!("{called}{rest}"));
        }
        return format!("{} in your home", path_shown(below));
    }
    path_shown(path)
}

/// `path` as it is shown: in quotation marks when a part of it could be
/// taken for the words around it.
fn path_shown(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    let shown = clean(path, PATH_MAX);
    if path.chars().all(plain) { shown } else { format!("“{shown}”") }
}

/// A name among other words.
pub(in super::super) fn quoted(name: &str) -> String {
    format!("“{}”", clean(name, NAME_MAX))
}

/// `text` with nothing in it that hides, and at most `max` characters: of a
/// longer one its beginning and its end.
pub(in super::super) fn clean(text: &str, max: usize) -> String {
    let mut shown: Vec<char> = Vec::new();
    for c in text.chars() {
        match c {
            '“' | '”' | '„' | '‟' => shown.push('"'),
            c if shown_as_is(c) => shown.push(c),
            c => shown.extend(c.escape_unicode()),
        }
    }
    if shown.len() > max {
        let end = max * 2 / 5;
        let from = shown.len() - end;
        shown.splice(max - end - 1..from, ['…']);
    }
    shown.into_iter().collect()
}

/// A size as the file manager says it.
pub(in super::super) fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes == 1 {
        return "1 byte".into();
    }
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let (mut whole, mut unit) = (bytes, 0);
    while whole >= 1_000_000 && unit + 1 < UNITS.len() {
        whole /= 1000;
        unit += 1;
    }
    // In tenths while there are few.
    let tenths = whole / 100;
    if tenths < 100 && tenths % 10 != 0 {
        return format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit]);
    }
    format!("{} {}", whole / 1000, UNITS[unit])
}
