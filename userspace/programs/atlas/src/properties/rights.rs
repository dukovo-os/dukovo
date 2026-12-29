// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page Who may use it: plain sentences first, then the owner, the people
//! and groups of the access list and everyone else, each with what they may
//! do, and the detailed rights folded away. Each change goes to docd at
//! once; what shows is what the disk has.

use dukui::icon;
use dukui::prelude::*;
use file_kit::list::What;
use file_work::plan::{Act, May, Rights, Whom};

use super::facts::Thing;
use super::front::Front;
use super::parts::{framed, line, pressed};
use super::work::After;
use super::{Properties, PropertiesCommand};
use crate::look::{Sign, sign, sized};
use file_kit::access::{self, Bit, Line, Owned};

/// How large the icon of a line of the list is, in points.
const WHO_ICON: f64 = 22.0;
/// The narrowest the box of a line's choice is, in points.
const CHOICE: f64 = 150.0;

/// Whom a line of the list is about, as a command names them. The line's
/// place would not do: the list can change on the disk while its choice is
/// open, and the place is another's then.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertiesWhom {
    /// The file's own, or somebody by their number.
    who: PropertiesWho,
    /// The number of the person or the group, and else 0.
    number: u32,
}

/// What [`PropertiesWhom`] names.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertiesWho {
    /// The file's owner.
    Owner,
    /// The file's group.
    Group,
    /// Everyone else.
    Others,
    /// A person of the access list.
    Person,
    /// A group of the access list.
    People,
}

impl From<Whom> for PropertiesWhom {
    fn from(whom: Whom) -> PropertiesWhom {
        let (who, number) = match whom {
            Whom::Owner => (PropertiesWho::Owner, 0),
            Whom::Group => (PropertiesWho::Group, 0),
            Whom::Others => (PropertiesWho::Others, 0),
            Whom::Person(uid) => (PropertiesWho::Person, uid),
            Whom::People(gid) => (PropertiesWho::People, gid),
        };
        PropertiesWhom { who, number }
    }
}

/// What a line of the list may do, as its box offers it.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertiesLevel {
    /// Read and change.
    Change,
    /// Only read.
    Look,
    /// Only go through a folder.
    Pass,
    /// None of these.
    Nothing,
    /// The files differ.
    Mixed,
}

impl PropertiesLevel {
    /// The level that `may` is, or Mixed for several.
    pub(crate) fn of(may: Option<May>) -> PropertiesLevel {
        match may {
            Some(May::Change) => PropertiesLevel::Change,
            Some(May::Read) => PropertiesLevel::Look,
            Some(May::Pass) => PropertiesLevel::Pass,
            Some(May::Nothing) => PropertiesLevel::Nothing,
            None => PropertiesLevel::Mixed,
        }
    }

    /// What this level gives. Mixed gives nothing new.
    pub(crate) fn may(self) -> Option<May> {
        match self {
            PropertiesLevel::Change => Some(May::Change),
            PropertiesLevel::Look => Some(May::Read),
            PropertiesLevel::Pass => Some(May::Pass),
            PropertiesLevel::Nothing => Some(May::Nothing),
            PropertiesLevel::Mixed => None,
        }
    }

    /// The level as the list says it.
    pub(crate) fn words(self) -> Text {
        match self {
            PropertiesLevel::Change => t!("properties-level-change"),
            PropertiesLevel::Look => t!("properties-level-look"),
            PropertiesLevel::Pass => t!("properties-level-pass"),
            PropertiesLevel::Nothing => t!("properties-level-nothing"),
            PropertiesLevel::Mixed => t!("properties-level-mixed"),
        }
    }
}

impl Properties {
    /// What has rights of its own among what the window is about.
    fn things_with_rights(&self) -> impl Iterator<Item = &Thing> {
        let things = self.read.iter().flat_map(|read| &read.things);
        things.filter(|thing| !matches!(thing.what, What::Link | What::Special))
    }

    /// The files that have rights of their own, as the list reads them.
    fn owned(&self) -> Vec<Owned> {
        self.things_with_rights().map(|thing| thing.rights.clone()).collect()
    }

    /// The lines of the list.
    pub(super) fn lines(&self) -> Vec<Line> {
        let Some(read) = &self.read else { return Vec::new() };
        access::lines(&self.owned(), |gid, uid| read.people.is_private(gid, uid))
    }

    /// The groups the person who looks is in.
    pub(super) fn my_groups(&self) -> Vec<u32> {
        self.read.as_ref().map_or_default(|read| read.people.groups_of(self.me))
    }

    /// Whether the drive that the files are on keeps no rights of its own.
    fn keeps_no_rights(&self) -> bool {
        let common = self.common.get();
        self.paths()
            .first()
            .is_some_and(|path| common.names_at(path) == file_work::names::Names::Windows)
    }

    /// The page Who may use it.
    pub(super) fn rights(&self) -> Element<PropertiesCommand> {
        if self.owned().is_empty() {
            let why = text(t!("atlas-properties-link-rights"));
            let is_link = self.one().is_some_and(|thing| thing.target.is_some());
            let show = is_link.then(|| button(PropertiesCommand::ShowTarget));
            return col![why, row![show]].spacing(9.0);
        }
        if self.keeps_no_rights() {
            return text(t!("atlas-properties-no-rights")).into_element();
        }
        let sentences = col(self.sentences()).spacing(Space::Tight);
        let lines = self.lines();
        let rows = lines.iter().enumerate();
        let list = framed(rows.map(|(at, line)| self.line_of(*line).key(at)));
        let add = row![button(PropertiesCommand::AddPerson)];
        col![sentences, line(), list, add, line(), self.for_all(), self.detailed_rights()]
            .spacing(7.0)
    }

    /// "You can change this file." and what the others may.
    fn sentences(&self) -> Vec<Element<PropertiesCommand>> {
        let Some(read) = &self.read else { return Vec::new() };
        let items = self.owned();
        let what = if items.len() > 1 {
            "many"
        } else if self.things_with_rights().any(|thing| thing.seen.folder) {
            "folder"
        } else {
            "file"
        };
        let say = |subject: Text, may: Option<May>| {
            let rest = match may {
                Some(May::Change) => t!("atlas-properties-says", may = "change", what = what),
                Some(May::Read) => t!("atlas-properties-says", may = "look", what = what),
                Some(May::Pass) => t!("atlas-properties-says", may = "pass", what = what),
                Some(May::Nothing) => t!("atlas-properties-says", may = "nothing", what = what),
                None => t!("atlas-properties-says", may = "mixed", what = what),
            };
            strong_then(subject, rest)
        };
        let groups = self.my_groups();
        let mine = shared(items.iter().map(|item| item.may(self.me, &groups)));
        let mut said = vec![say(t!("atlas-properties-you"), mine).key("you")];
        for (at, line) in self.lines().iter().enumerate() {
            if line.level == Some(May::Nothing) {
                continue;
            }
            let subject = match line.whom {
                // The person who looks is "You".
                Whom::Owner => items.first().filter(|_| shared_owner(&items)).and_then(|first| {
                    (first.uid != self.me).then(|| Text::data(&read.people.person(first.uid)))
                }),
                Whom::Person(uid) => (uid != self.me).then(|| Text::data(&read.people.person(uid))),
                Whom::People(gid) => {
                    Some(t!("atlas-properties-people-in", group = read.people.group_name(gid)))
                }
                Whom::Group => items.first().map(|first| {
                    let group = read.people.group_name(first.gid);
                    t!("atlas-properties-people-in", group = group)
                }),
                Whom::Others => None,
            };
            if let Some(subject) = subject {
                said.push(say(subject, line.level).key(at));
            }
        }
        // Somebody who has no account and is in no group.
        let others = shared(items.iter().map(|item| item.may(u32::MAX, &[])));
        let rest = match others {
            Some(May::Change) => t!("atlas-properties-others-say", may = "change", what = what),
            Some(May::Read) => t!("atlas-properties-others-say", may = "look", what = what),
            Some(May::Pass) => t!("atlas-properties-others-say", may = "pass", what = what),
            Some(May::Nothing) => {
                t!("atlas-properties-others-say", may = "nothing", what = what)
            }
            None => t!("atlas-properties-others-say", may = "mixed", what = what),
        };
        said.push(text(rest).into_element().key("others"));
        said
    }

    /// One line of the list: who, what they are, and what they may do.
    fn line_of(&self, line: Line) -> Element<PropertiesCommand> {
        let Some(read) = &self.read else { return Element::empty() };
        let items = self.owned();
        let first = items.first();
        let people = &read.people;
        let group = |gid| {
            let below = t!("atlas-properties-group", count = people.count(gid));
            ("system-users", Text::data(&people.group_name(gid)), below)
        };
        let (icon, name, below) = match line.whom {
            Whom::Owner => {
                let name = first.filter(|_| shared_owner(&items)).map_or_else(
                    || t!("atlas-properties-mixed"),
                    |first| Text::data(&people.person(first.uid)),
                );
                ("avatar-default", name, t!("atlas-properties-owner"))
            }
            Whom::Person(uid) => {
                let name = Text::data(&people.person(uid));
                ("avatar-default", name, t!("atlas-properties-person"))
            }
            Whom::People(gid) => group(gid),
            Whom::Group => group(first.map_or(0, |first| first.gid)),
            Whom::Others => {
                let name = t!("atlas-properties-everyone-else");
                ("network-workgroup", name, t!("atlas-properties-on-computer"))
            }
        };
        let level = PropertiesLevel::of(line.level);
        let value = if line.whom == Whom::Owner {
            text(level.words()).caption().into_element()
        } else {
            let whom = line.whom.into();
            let mut offered =
                vec![PropertiesLevel::Change, PropertiesLevel::Look, PropertiesLevel::Nothing];
            // What nobody would look for is there where it is so.
            offered.extend(Some(level).filter(|level| !offered.contains(level)));
            choice(level, move |value| PropertiesCommand::Level { whom, value })
                .of(offered)
                .label(|level| level.words())
                .combo()
                .into_element()
                .accessible_name(name.clone())
        };
        let who = col![text(name), text(below).caption()].spacing(0.0).width(Length::Fill);
        let icon = sized(icon::decorative(icon), WHO_ICON);
        let line = row![icon, who, value.min_width(CHOICE)].spacing(9.0).align(Align::Center);
        line.padding(Inset::vertical(6.0).horizontal(9.0))
    }

    /// "May be run as a program" for files, "Use for everything inside" for
    /// a folder.
    fn for_all(&self) -> Element<PropertiesCommand> {
        if self.things_with_rights().any(|thing| thing.seen.folder) {
            toggle(self.everything_inside, PropertiesCommand::Inside).into_element()
        } else {
            let runs = access::all_run(&self.owned());
            toggle(runs, PropertiesCommand::Run).into_element()
        }
    }

    /// The grid of read, write and run, folded away. Several files have their
    /// rights changed by the list alone, since one mode would be given to all.
    fn detailed_rights(&self) -> Option<Element<PropertiesCommand>> {
        let [item] = &self.owned()[..] else { return None };
        let mode = item.mode;
        let arrow = sign(
            if self.detailed { Sign::Below } else { Sign::Beneath },
            8.0,
            dukui::style::Token::Link,
        );
        let title = row![arrow, text(t!("atlas-properties-detailed-rights")).link()]
            .spacing(Space::Label)
            .align(Align::Center);
        let fold = pressed(
            t!("atlas-properties-detailed-rights"),
            PropertiesCommand::Detailed(!self.detailed),
            title,
        );
        let grid = self.detailed.then(|| bits(mode, item.is_shared()));
        Some(col![fold, grid].spacing(7.0))
    }

    /// Has docd give `rights` to all of them, once they have the name that is
    /// being given.
    pub(super) fn change(&mut self, rights: Rights, cx: &mut Cx<Properties>) {
        if self.work.renames() {
            self.work.waits.push(rights);
            return;
        }
        let items: Vec<_> = self.things_with_rights().map(|thing| thing.item(None)).collect();
        if !items.is_empty() {
            self.ask(Act::Rights(rights), items, After::Reread, cx);
        }
    }

    /// Whom the list has under `whom` may do what `level` says. Nothing
    /// changes for one who is no longer in it.
    pub(super) fn set_level(
        &mut self,
        whom: PropertiesWhom,
        level: PropertiesLevel,
        cx: &mut Cx<Properties>,
    ) {
        let lines = self.lines();
        let line = lines.iter().find(|line| PropertiesWhom::from(line.whom) == whom);
        if let (Some(line), Some(may)) = (line, level.may()) {
            self.change(access::give(line.whom, may, self.everything_inside), cx);
        }
    }

    /// Lets the files be run as programs, or not.
    pub(super) fn set_run(&mut self, run: bool, cx: &mut Cx<Properties>) {
        self.change(Rights { run: Some(run), ..Rights::default() }, cx);
    }

    /// From now on changes go to all in the folder, and what it says now
    /// does at once.
    pub(super) fn set_inside(&mut self, inside: bool, cx: &mut Cx<Properties>) {
        self.everything_inside = inside;
        if inside {
            self.change(access::everything_inside(&self.lines()), cx);
        }
    }

    /// Gives one of the nine rights, or takes it.
    pub(super) fn set_bit(&mut self, bit: Bit, on: bool, cx: &mut Cx<Properties>) {
        let Some(mode) = self.owned().first().map(|item| item.mode) else { return };
        let rights = Rights {
            mode: Some(bit.set(mode, on)),
            inside: self.everything_inside,
            ..Rights::default()
        };
        self.change(rights, cx);
    }

    /// Who can still be added to the list.
    pub(super) fn to_add(&self) -> Vec<Whom> {
        let Some(read) = &self.read else { return Vec::new() };
        let listed: Vec<Whom> = self.lines().iter().map(|line| line.whom).collect();
        let owner = self.owned().first().map(|item| Whom::Person(item.uid));
        let mut to_add = read.people.to_add(&listed);
        to_add.retain(|whom| Some(*whom) != owner);
        to_add
    }

    /// What `whom` is called in the list to add from.
    pub(super) fn whom_words(&self, whom: Whom) -> Text {
        let Some(read) = &self.read else { return crate::words::none() };
        match whom {
            Whom::Person(uid) => Text::data(&read.people.person(uid)),
            Whom::People(gid) => {
                t!("atlas-properties-people-in", group = read.people.group_name(gid))
            }
            _ => crate::words::none(),
        }
    }

    /// Asks who is to be added, if anyone can be.
    pub(super) fn ask_whom(&mut self) {
        let to_add = self.to_add();
        if let Some(&first) = to_add.first() {
            self.front = Some(Front::Add { picked: first.into(), to_add });
        }
    }

    /// Notes who is picked in the dialog.
    pub(super) fn pick(&mut self, pick: PropertiesWhom) {
        if let Some(Front::Add { picked, .. }) = &mut self.front {
            *picked = pick;
        }
    }

    /// Adds the one who was picked, who may look. One who came into the list
    /// meanwhile keeps what they may do there.
    pub(super) fn add(&mut self, cx: &mut Cx<Properties>) {
        let Some(Front::Add { picked, .. }) = self.front.take() else { return };
        let mut to_add = self.to_add().into_iter();
        if let Some(whom) = to_add.find(|&whom| PropertiesWhom::from(whom) == picked) {
            self.change(access::give(whom, May::Read, self.everything_inside), cx);
        }
    }
}

/// What all of `values` are, if they agree.
fn shared(mut values: impl Iterator<Item = May>) -> Option<May> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/// Whether all of `items` have one owner.
fn shared_owner(items: &[Owned]) -> bool {
    items.windows(2).all(|pair| pair[0].uid == pair[1].uid)
}

/// A sentence that begins with who it is about, in heavier letters.
fn strong_then(subject: Text, rest: Text) -> Element<PropertiesCommand> {
    let subject = text(subject).style(dukui::TextStyle::body().weight(dukui::Weight::Semibold));
    wrap![subject, text(rest)].spacing(4.0).line_spacing(0.0)
}

/// The narrowest the column of the classes is, in points.
const WHO_COLUMN: f64 = 83.0;

/// The narrowest a column of one right is, in points.
const BIT_COLUMN: f64 = 52.0;

/// The grid of the nine bits, with the letters and the number beside it.
fn bits(mode: u32, is_shared: bool) -> Element<PropertiesCommand> {
    let heading = |words: Text| text(words).caption().into_element();
    let letters = access::letters(mode);
    let letters = if is_shared { format!("{letters} +") } else { letters };
    let classes = [
        (t!("atlas-properties-owner"), Some(letters)),
        (t!("atlas-properties-group-bits"), Some(access::number(mode))),
        (t!("atlas-properties-others"), None),
    ];
    let rights = [
        t!("atlas-properties-read-bit"),
        t!("atlas-properties-write-bit"),
        t!("atlas-properties-run-bit"),
    ];
    let mut head = vec![Element::empty()];
    head.extend(rights.iter().map(|right| heading(right.clone()).min_width(BIT_COLUMN)));
    head.push(Element::empty());
    let mut rows = vec![head];
    for (class, (who, beside)) in classes.into_iter().enumerate() {
        let mut row = vec![heading(who.clone()).min_width(WHO_COLUMN)];
        for (right, name) in rights.iter().enumerate() {
            let bit = Bit { class: class as u32, right: right as u32 };
            let number = bit.number();
            let box_ =
                toggle(bit.is_in(mode), move |value| PropertiesCommand::Bit { bit: number, value });
            let name = t!("atlas-properties-bit-name", who = who.clone(), right = name.clone());
            row.push(box_.into_element().accessible_name(name));
        }
        row.push(
            beside.map_or_else(Element::empty, |beside| {
                text(Text::data(&beside)).mono().into_element()
            }),
        );
        rows.push(row);
    }
    let columns = [Length::Shrink, Length::Shrink, Length::Shrink, Length::Shrink, Length::Fill];
    grid(columns).rows(rows).into_element().spacing(16.0).line_spacing(4.0)
}

#[cfg(test)]
mod tests {
    use file_work::plan::May;

    use super::PropertiesLevel;

    #[test]
    fn a_level_is_what_it_gives() {
        for may in [May::Change, May::Read, May::Pass, May::Nothing] {
            assert_eq!(PropertiesLevel::of(Some(may)).may(), Some(may));
        }
        assert_eq!(PropertiesLevel::of(None).may(), None);
    }
}
