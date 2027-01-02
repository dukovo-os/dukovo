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

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::mem::discriminant;
use std::rc::Rc;

use accounts::EVERYONE_GROUP;
use accounts::request::{PLAN_WHAT_MOST, PlanWords};
use file_job::files::Kind;
use file_work::allow::Refused;
use file_work::places::{self, HOME_FOLDERS};
use file_work::plan::{Act, May, Plan, Rights, Whom};
use file_work::{is_in, split, trash};
use manifest::unseen::shown_as_is;

/// The part of the system that an administrator changes by hand.
const SETTINGS: &str = "/system/settings";

/// The warning about a change to the system.
pub(in super::super) const FOR_EVERYONE: &str = "This changes how Dukovo works for everyone here.";

/// The most characters of a name, and of a path, in the words.
pub(in super::super) const NAME_MAX: usize = 40;
const PATH_MAX: usize = 60;

/// The most lines that say who gets which rights, and their length: as many
/// as have room, with all else that a prompt says, on a screen of 800 by 600.
/// What does not fit in them is refused: nobody can say yes to what they are
/// not told.
const RIGHTS_LINES: usize = 2;
const RIGHTS_MAX: usize = 150;

/// More kinds of rights than any two lines have words for.
const GIFTS_MAX: usize = 64;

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
    /// The number of its group, if it is there.
    pub group: Option<u32>,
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

    /// The rights that it gets.
    fn rights(&self) -> Option<&Rights> {
        if let Act::Rights(rights) = &*self.act { Some(rights) } else { None }
    }

    /// Whether everyone may change it afterwards, all by themselves or as the
    /// group that each person here is in.
    fn is_opened_to_all(&self) -> bool {
        let Some(rights) = self.rights() else { return false };
        let may = |whom| rights.may.contains(&(whom, May::Change));
        let has = |bit| rights.mode.is_some_and(|mode| mode & bit != 0);
        let is_theirs = rights.group.or(self.group) == Some(EVERYONE_GROUP);
        // A file that goes to that group keeps what its group may do with it,
        // which nobody said.
        let is_given = rights.group.is_some() && rights.mode.is_none();
        may(Whom::Others)
            || may(Whom::People(EVERYONE_GROUP))
            || has(0o002)
            || is_theirs && (may(Whom::Group) || has(0o020) || is_given)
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
///
/// # Errors
///
/// [`Refused::Unclear`] for one that gives more kinds of rights than the
/// prompt has room for. That goes by the plan alone, whatever is on the disk.
pub(super) fn words(things: &[Thing], plan: &Plan, names: &Names) -> Result<PlanWords, Refused> {
    let undo = plan.act == Act::Undo;
    let first = things.first().and_then(Thing::rights);
    let alike = things.iter().all(|thing| thing.rights() == first);
    // Of a job that goes on, what is no longer there went the first time. All
    // rights that an undo gives are said, though, so that a refusal does not
    // tell what is there.
    let left = |thing: &&Thing| {
        let gives = undo && thing.rights().is_some();
        !plan.going_on || thing.kind.is_some() || thing.is_made() || gives
    };
    let mut left: Vec<&Thing> = things.iter().filter(left).collect();
    if left.is_empty() {
        left = things.iter().collect();
    }
    let mut things = left;
    things.sort_by_key(|thing| {
        (!thing.changes_the_system(), !thing.closed, thing.new_name().is_none())
    });
    let act = things.first().map(|thing| &*thing.act).filter(|act| {
        // An undo may do several things, and have each link lead elsewhere.
        things.iter().all(|thing| match (&*thing.act, act) {
            (Act::Point(to), Act::Point(first)) => to == first,
            (one, first) => discriminant(one) == discriminant(*first),
        })
    });
    let rights = match first.filter(|_| alike) {
        Some(all) => {
            // Whether these are folders is on the disk, so either way it has
            // to fit.
            let said = [true, false].map(|folders| fitted(&rights_words(all, folders, names)));
            let [of_folders, of_files] = said;
            let folders = things.iter().all(|thing| thing.kind == Some(Kind::Folder));
            let (of_folders, of_files) = (of_folders?, of_files?);
            if folders { of_folders } else { of_files }
        }
        None => fitted(&gifts(&things, names)?)?,
    };
    let mut places = places(act, &things, plan, names);
    places.extend(rights);
    Ok(PlanWords {
        heading: match act {
            Some(act) => heading(act, &things, names),
            None => format!("Undo what was done with {}?", counted(&things)),
        },
        what: files(&things, act.is_none()),
        places,
        warnings: warnings(&things, plan),
    })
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
        let done = mixed.then(|| undone(&thing.act).into_owned());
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
/// act that undoes the step. That it was so before is only what the plan
/// says, and is not told as true.
fn undone(act: &Act) -> Cow<'static, str> {
    Cow::Borrowed(match act {
        Act::Trash => "goes to the Trash",
        Act::Delete => "is taken away if it is empty",
        Act::MakeFolder | Act::MakeFile => "is made again, empty",
        Act::Copy => "is copied",
        Act::PutBack => "comes out of the Trash",
        Act::Rights(_) => "gets other rights",
        Act::Point(to) => return Cow::Owned(format!("leads to {}", quoted(to))),
        _ => "is moved",
    })
}

/// The lines that say from where to where, and how the job came about.
fn places(act: Option<&Act>, things: &[&Thing], plan: &Plan, names: &Names) -> Vec<String> {
    let from = several(things.iter().filter_map(|thing| thing.folder()), names);
    let into = several(things.iter().filter_map(|thing| thing.target()), names);
    let whole = |line: Option<String>| line.into_iter();
    let place = match act {
        Some(Act::Rename | Act::MakeFolder) => into.map(|into| format!("in {into}")),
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
        .then(|| "for 5 minutes, and only names, sizes and dates, in it and the folders inside");
    whole(place).chain(why.into_iter().chain(look).map(Into::into)).collect()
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
    // An administrator is asked for a look since the folder is closed.
    let closed = count(|thing| thing.closed && *thing.act != Act::Look);
    if closed > 0 {
        let which = if closed == things.len() { "This is" } else { "Some of this is" };
        let goes = if count(Thing::gets_out) > 0 {
            ", and may be open to others where it goes"
        } else {
            ""
        };
        lines.push(format!("{which} closed to you{goes}."));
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

/// Whom rights are given to, in a sentence: at its beginning if `first`.
fn whom_words(whom: Whom, first: bool, names: &Names) -> String {
    let words = match whom {
        Whom::Owner => "its owner".to_owned(),
        Whom::Group => "its group".to_owned(),
        Whom::Others => "everyone else".to_owned(),
        // A name is written as it is.
        Whom::Person(number) => return named(&names.people, number),
        Whom::People(number) => format!("the group {}", named(&names.groups, number)),
    };
    if first { words[..1].to_uppercase() + &words[1..] } else { words }
}

/// The name of the person or group with this number, or the number.
fn named(who: &HashMap<u32, String>, number: u32) -> String {
    who.get(&number).map_or_else(|| format!("number {number}"), |name| clean(name, NAME_MAX))
}

/// That each of `whom` `may`, in one sentence, or in more when one is longer
/// than a line.
fn sentences(whom: &[Whom], may: &str, names: &Names) -> Vec<String> {
    let mut said = Vec::new();
    let mut rest = whom;
    while !rest.is_empty() {
        let sentence = |count: usize| {
            let words = |(i, &whom)| whom_words(whom, i == 0, names);
            let mut each: Vec<String> = rest[..count].iter().enumerate().map(words).collect();
            let last = each.pop().unwrap_or_default();
            let all =
                if each.is_empty() { last } else { format!("{} and {last}", each.join(", ")) };
            format!("{all} {may}")
        };
        let fits = |&count: &usize| sentence(count).chars().count() < RIGHTS_MAX;
        let count = (1..=rest.len()).take_while(fits).last().unwrap_or(1);
        said.push(sentence(count));
        rest = &rest[count..];
    }
    said
}

/// The most people first.
fn order(whom: Whom) -> (u8, u32) {
    match whom {
        Whom::Others => (0, 0),
        Whom::People(number) => (1, number),
        Whom::Person(number) => (2, number),
        Whom::Group => (3, 0),
        Whom::Owner => (4, 0),
    }
}

/// Who may do what by `rights`, by its lists and its mode.
fn each_may(rights: &Rights) -> Vec<(Whom, May)> {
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
    may
}

/// The bits of a mode that have a file run as its owner and as its group,
/// and that leave what is in a folder to its owners.
const AS_OWNER: u32 = 0o4000;
const AS_GROUP: u32 = 0o2000;
const STICKY: u32 = 0o1000;

/// What `rights` give, a sentence each, the most to the most people first.
/// `folders` says that they are for nothing but folders, which nobody can
/// run.
fn rights_words(rights: &Rights, folders: bool, names: &Names) -> Vec<String> {
    let mut may = each_may(rights);
    may.sort_by_key(|&(whom, may)| (Reverse(may), order(whom)));
    let owner = rights.owner.map(|n| format!("It belongs to {}", named(&names.people, n)));
    let group = rights.group.map(|n| format!("Its group is {}", named(&names.groups, n)));
    let has = |bit| rights.mode.is_some_and(|mode| mode & bit != 0);
    let makes = folders && !rights.inside;
    let bits = [
        (AS_OWNER, "It runs as its owner"),
        (
            AS_GROUP,
            if makes { "What is made in it gets its group" } else { "It runs as its group" },
        ),
        (STICKY, "In it each takes away only their own"),
    ];
    let bits = bits.into_iter().filter(|&(bit, _)| has(bit)).map(|(_, words)| words.to_owned());
    let given = may.chunk_by(|(_, one), (_, other)| one == other).flat_map(|alike| {
        let may = match alike[0].1 {
            May::Change => "may change it",
            May::Read => "may open it",
            May::Pass if folders => "may go through it, and not see what is there",
            May::Pass => "may run it",
            May::Nothing => "may not open it",
        };
        let whom: Vec<Whom> = alike.iter().map(|&(whom, _)| whom).collect();
        sentences(&whom, may, names)
    });
    let are = if rights.out.len() == 1 { "is no longer named" } else { "are no longer named" };
    let out = sentences(&rights.out, are, names);
    let run = rights.run.map(|run| {
        if run { "It may be run as a program" } else { "It is not run as a program" }.to_owned()
    });
    let inside = rights.inside.then(|| "All that is in it gets the same".to_owned());
    let closes = rights.closes.then(|| "What is in it is closed to all others".to_owned());
    let who = owner.into_iter().chain(group).chain(bits).chain(given).chain(out);
    inside.into_iter().chain(who).chain(run).chain(closes).collect()
}

/// Something that the rights of some files give.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gift {
    /// They belong to this person.
    To(u32),
    /// They run as their owner or as their group, or are sticky.
    Bit(u32),
    /// Whoever has this [`order`] may do that with them.
    May(Reverse<May>, (u8, u32)),
}

impl Gift {
    /// Whether it lets somebody change the files, or do what their owner may.
    fn is_most(self) -> bool {
        matches!(
            self,
            Gift::To(_) | Gift::Bit(AS_OWNER | AS_GROUP) | Gift::May(Reverse(May::Change), _)
        )
    }
}

/// What the steps of an undo that give rights give to whom, a sentence each,
/// when they do not all give the same: who owns something and who may change
/// it first, and of these what is the system's first.
///
/// # Errors
///
/// [`Refused::Unclear`] for more than anybody would read.
fn gifts(things: &[&Thing], names: &Names) -> Result<Vec<String>, Refused> {
    let mut gifts: BTreeMap<Gift, (Vec<usize>, bool)> = BTreeMap::new();
    let giving = things.iter().enumerate();
    for (i, thing, rights) in giving.filter_map(|(i, thing)| Some((i, thing, thing.rights()?))) {
        let mode = rights.mode.unwrap_or_default();
        let bits = [AS_OWNER, AS_GROUP, STICKY].into_iter().filter(|bit| mode & bit != 0);
        let may = each_may(rights);
        let others = may.iter().find(|(whom, _)| *whom == Whom::Others).map(|&(_, may)| may);
        // Its owner is named, and can give themselves the rest. Whoever may
        // do no more than everyone does is one of them.
        let may = may.iter().filter(|&&(whom, may)| {
            let is_one = whom != Whom::Others && Some(may) <= others;
            whom != Whom::Owner && may != May::Nothing && !is_one
        });
        let may = may.map(|&(whom, may)| {
            let whom = match (whom, rights.group) {
                (Whom::Group, Some(group)) => Whom::People(group),
                (whom, _) => whom,
            };
            Gift::May(Reverse(may), order(whom))
        });
        for gift in rights.owner.map(Gift::To).into_iter().chain(bits.map(Gift::Bit)).chain(may) {
            let (of, is_system) = gifts.entry(gift).or_default();
            if of.last() != Some(&i) {
                of.push(i);
            }
            *is_system |= thing.changes_the_system();
        }
        if gifts.len() > GIFTS_MAX {
            return Err(too_many());
        }
    }
    let mut gifts: Vec<_> = gifts.into_iter().collect();
    gifts.sort_by_key(|(gift, (_, is_system))| (!gift.is_most(), !is_system));
    let mut said: Vec<String> = Vec::new();
    while !gifts.is_empty() {
        let (gift, (of, _)) = gifts.remove(0);
        let all = of.len() == things.len();
        let some = format!("{} of them", of.len());
        let (are, them) = if all { ("They", "them") } else { (&*some, &*some) };
        let one = !all && of.len() == 1;
        match gift {
            Gift::To(owner) => {
                let belong = if one { "belongs" } else { "belong" };
                said.push(format!("{are} {belong} to {}", named(&names.people, owner)));
            }
            Gift::Bit(STICKY) => said.push(format!("In {them} each takes away only their own")),
            Gift::Bit(bit) => {
                let (run, its) = if one { ("runs", "its") } else { ("run", "their") };
                let whom = if bit == AS_OWNER { "owner" } else { "group" };
                said.push(format!("{are} {run} as {its} {whom}"));
            }
            Gift::May(may, whom) => {
                let mut whom = vec![whom_of(whom)];
                // Those who may do the same with the same files go into one
                // sentence.
                gifts.retain(|(gift, (files, _))| match gift {
                    Gift::May(other, more) if *other == may && *files == of => {
                        whom.push(whom_of(*more));
                        false
                    }
                    _ => true,
                });
                let may = match may.0 {
                    May::Change => "may change",
                    May::Read => "may open",
                    May::Pass | May::Nothing => "may go through or run",
                };
                said.extend(sentences(&whom, &format!("{may} {them}"), names));
            }
        }
    }
    Ok(said)
}

/// Whoever has this [`order`].
fn whom_of((kind, number): (u8, u32)) -> Whom {
    match kind {
        0 => Whom::Others,
        1 => Whom::People(number),
        2 => Whom::Person(number),
        3 => Whom::Group,
        _ => Whom::Owner,
    }
}

fn too_many() -> Refused {
    Refused::Unclear("it gives more kinds of rights than a prompt can say".into())
}

/// The sentences `said` in as few lines as they take.
///
/// # Errors
///
/// [`Refused::Unclear`] when they are more than [`RIGHTS_LINES`].
fn fitted(said: &[String]) -> Result<Vec<String>, Refused> {
    let mut lines: Vec<String> = Vec::new();
    for words in said {
        let fits =
            |line: &&mut String| line.chars().count() + words.chars().count() + 2 <= RIGHTS_MAX;
        match lines.last_mut().filter(fits) {
            Some(line) => *line = format!("{line} {words}."),
            None if words.chars().count() < RIGHTS_MAX => lines.push(format!("{words}.")),
            None => return Err(too_many()),
        }
    }
    if lines.len() > RIGHTS_LINES { Err(too_many()) } else { Ok(lines) }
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
    let thrown = |home: &str| path == format!("{home}/{}/{}", trash::IN_HOME, trash::FILES);
    if thrown(&names.home) {
        return "your Trash".into();
    }
    if let Some((_, whose)) = names.homes.iter().find(|(home, _)| thrown(home)) {
        return format!("{}'s Trash", clean(whose, NAME_MAX));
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
