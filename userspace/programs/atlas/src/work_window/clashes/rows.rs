// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of the names that are taken: in each row the file that comes,
//! the one that is there, with which is newer and which larger, and what is
//! to happen.

use std::collections::BTreeSet;

use dukui::prelude::*;
use dukui::style::Token;
use dukui::{Room, Truncate, Weight, Words, icon};
use file_kit::kinds;
use file_kit::list::What;
use file_kit::names;
use file_work::ask::Row;
use file_work::plan::Act;
use file_work::said::{Choice, Clash, Side};
use file_work::{is_in, split};

use super::{ClashCommand, Clashes, RowChoice};
use crate::look::{self, Ground};

/// The name of the list, for the focus.
pub(super) const LIST: &str = "atlas.clashes";
/// How wide the three choices are, in points.
const CHOICES: f64 = 300.0;
/// The room at both sides of the window, in points.
const SIDE: f64 = 14.0;
/// The room between the two files and the choices.
const APART: f64 = 10.0;
/// How narrow a window is, in points, whose choices stand under the files.
const NARROW: f64 = 640.0;
/// How low a window is, in points, that scrolls as a whole.
const LOW: f64 = 360.0;
/// How large a file's icon is, in points.
const ICON: f64 = 34.0;

impl Clashes {
    /// The whole window for many names: all of it scrolls where the window
    /// is too low for the list under what stands above it.
    pub(super) fn many() -> Element<ClashCommand> {
        responsive(Clashes::within).into_element()
    }

    fn within(&self, room: Room) -> Element<ClashCommand> {
        let narrow = room.width() < NARROW;
        let common = self.common.get();
        let row = common.jobs().get(self.job);
        let above = col![self.heading(row), self.for_all()].spacing(9.0);
        let top = col![
            above.padding(Inset::vertical(9.0).horizontal(SIDE).top(12.0)),
            columns(row, &common, narrow),
        ]
        .spacing(0.0);
        let list = list(Clashes::ids, move |window: &Clashes, &id| window.clash_row(id, narrow))
            .row_name(|window: &Clashes, &id| window.clash_name(id))
            .accessible_name(t!("atlas-clash-list"))
            .id(LIST);
        let foot = self.foot(row.map(|row| &row.doing.act), narrow);
        if room.height() < LOW {
            let list = list.height(Length::Fixed(room.height()));
            return scroll(col![top, list, foot].spacing(0.0)).into_element();
        }
        col![top, list.height(Length::Fill), foot].spacing(0.0)
    }

    fn heading(&self, row: Option<&Row>) -> Element<ClashCommand> {
        let count = self.all().len() as u64;
        let below = [row.and_then(others), self.joined()].into_iter().flatten();
        let below = below.map(muted);
        let below = wrap(below).spacing(4.0);
        col![text(t!("atlas-clash-heading", count = count)).heading(), below].spacing(Space::Tight)
    }

    /// That folders of one name became one: where a name is taken inside a
    /// folder, that folder was there too.
    fn joined(&self) -> Option<Text> {
        let folders: BTreeSet<String> = self
            .all()
            .iter()
            .filter_map(|clash| Some(self.under(clash)?.split_once('/')?.0.to_owned()))
            .collect();
        let first = folders.first()?;
        let (count, name) = (folders.len(), names::shown(first).into_owned());
        Some(t!("atlas-clash-joined", count = count, name = name))
    }

    /// The buttons that choose for every row at once.
    fn for_all(&self) -> Element<ClashCommand> {
        let replace = button(ClashCommand::All(Choice::Replace));
        let replace = if self.all().iter().all(|clash| clash.trash) {
            replace.into_element()
        } else {
            let for_good = t!("atlas-clash-replace-for-good");
            replace.content(text(for_good.clone())).into_element().accessible_name(for_good)
        };
        wrap![
            text(t!("atlas-clash-for-all")),
            replace,
            button(ClashCommand::All(Choice::KeepBoth)),
            button(ClashCommand::All(Choice::LeaveOut)),
            button(ClashCommand::All(Choice::ReplaceOlder)),
        ]
        .spacing(Space::Related)
        .align(Align::Center)
        .into_element()
    }

    /// The box for files that hold the same, and the two ways on.
    fn foot(&self, act: Option<&Act>, narrow: bool) -> Element<ClashCommand> {
        let stop = match act {
            Some(Act::Copy) => t!("atlas-clash-stop-copy"),
            Some(Act::Move) => t!("atlas-clash-stop-move"),
            _ => t!("atlas-work-stop"),
        };
        let same = toggle(self.choices.leave_same, ClashCommand::LeaveSame);
        let buttons =
            wrap![button(ClashCommand::Stop(stop)), button(ClashCommand::GoOn).primary(),]
                .spacing(Space::Related);
        let foot = if narrow {
            col![same, buttons]
        } else {
            row![same, spacer(), buttons].align(Align::Center)
        };
        look::foot(foot.spacing(Space::Related))
    }

    /// The name of the row `id`, as the screen reader says it.
    fn clash_name(&self, id: u32) -> Text {
        let Some(clash) = self.get(id) else { return Text::verbatim("") };
        let chosen = words_of(RowChoice::from(self.choices.of(clash)), clash.trash);
        t!("atlas-clash-row", name = self.shown(clash), answer = chosen)
    }

    /// What the file is called under the folder the work goes to, so that
    /// one deeper down says where: "Letters › to Dana.txt".
    fn shown(&self, clash: &Clash) -> String {
        let path = clash.to.path.as_str();
        let name = self.under(clash);
        let name = name.unwrap_or_else(|| split(path).map_or(path, |(_, name)| name));
        name.split('/').map(names::shown).collect::<Vec<_>>().join(" › ")
    }

    /// The path of the file that is there from the folder the work goes to.
    fn under<'c>(&self, clash: &'c Clash) -> Option<&'c str> {
        let common = self.common.get();
        let to = common.jobs().get(self.job)?.doing.to.as_deref()?;
        let path = clash.to.path.as_str();
        let under = is_in(path, to).then(|| path[to.len()..].trim_start_matches('/'))?;
        (!under.is_empty()).then_some(under)
    }

    /// The row of the name `id`; in a narrow window the choices stand under
    /// the two files.
    fn clash_row(&self, id: u32, narrow: bool) -> Element<ClashCommand> {
        let Some(clash) = self.get(id) else { return Element::empty() };
        let name = self.shown(clash);
        let id = clash.id;
        let same = self.choices.same.contains(&id);
        let shown = |words: Words| words.truncate(Truncate::Middle).single_line().into_element();
        // The one that comes is the one the question is about.
        let coming = text(Text::data(&name)).style(TextStyle::body().weight(Weight::Semibold));
        let coming = self.side(&clash.from, (!same).then_some(&clash.to), shown(coming));
        let there = text(Text::data(&name));
        let there = self.side(&clash.to, (!same).then_some(&clash.from), shown(there));
        let trash = clash.trash;
        let chosen = RowChoice::from(self.choices.of(clash));
        // A radio button each, side by side: DukUI's group of them stands
        // one under the other, which makes every row twice as high.
        let radio = move |one: RowChoice| {
            choice(chosen, move |choice| ClashCommand::Set(id, choice))
                .of([one])
                .label(move |choice| words_of(*choice, trash))
                .radio()
                .into_element()
                .accessible_name(words_of(one, trash))
        };
        let choose = wrap![
            radio(RowChoice::Replace),
            radio(RowChoice::KeepBoth),
            radio(RowChoice::LeaveOut),
        ]
        .spacing(12.0);
        let both = if narrow {
            col![row![coming, there].spacing(APART), choose].spacing(Space::Related)
        } else {
            let choose = choose.width(Length::Fixed(CHOICES));
            row![coming, there, choose].spacing(APART).align(Align::Center)
        };
        let row = both.padding(Inset::vertical(7.0).horizontal(SIDE));
        col![row, crate::work_window::separator_line()].spacing(0.0)
    }

    /// One of the two files: its icon, its `name`, and its date and size with
    /// what it has over the `other`, or that it holds the same without one.
    fn side(
        &self,
        side: &Side,
        other: Option<&Side>,
        name: Element<ClashCommand>,
    ) -> Element<ClashCommand> {
        let what = if side.folder { What::Folder } else { What::File };
        let file = split(&side.path).map_or(&*side.path, |(_, name)| name);
        let picture = icon::decorative(kinds::of(file, what, None).icon())
            .into_element()
            .width(Length::Fixed(ICON))
            .height(Length::Fixed(ICON));
        let below = match other {
            Some(other) => self.compared_with(side, other),
            None => text(t!("atlas-clash-same-inside")).caption().into_element(),
        };
        let words = col![name, below].spacing(1.0).width(Length::Fill);
        row![picture, words].spacing(9.0).align(Align::Center).width(Length::Fill)
    }

    /// The date and the size of `side`: what it has over `other` stands out,
    /// with a word that says so.
    fn compared_with(&self, side: &Side, other: &Side) -> Element<ClashCommand> {
        let line = |fact: Text, more: Option<(Text, Token)>| match more {
            None => text(fact).caption().into_element(),
            Some((word, tone)) => {
                let fact = text(fact).style(TextStyle::caption());
                // The word goes under the fact where both have no room.
                wrap![fact, text(word).caption().color(tone)].spacing(4.0).into_element()
            }
        };
        let newer = side.modified > other.modified;
        let newer = newer.then(|| (t!("atlas-clash-newer"), Token::Ok));
        let when = names::when(names::instant(side.modified), self.now);
        let sized = (!side.folder).then(|| {
            let larger = !other.folder && side.size > other.size;
            let larger = larger.then(|| (t!("atlas-clash-larger"), Token::Link));
            line(names::size(side.size, self.common.get().units()), larger)
        });
        col![line(when, newer), sized].spacing(1.0)
    }
}

/// The words of `choice` in a row, for a file that goes to the Trash or,
/// without `trash`, is gone.
fn words_of(choice: RowChoice, trash: bool) -> Text {
    match choice {
        RowChoice::Replace if trash => t!("atlas-clash-replace"),
        RowChoice::Replace => t!("atlas-clash-replace-for-good"),
        RowChoice::KeepBoth => t!("atlas-clash-keep-both"),
        RowChoice::LeaveOut => t!("atlas-clash-leave-out"),
    }
}

/// Words of the usual size in the color of what is less important.
pub(super) fn muted(words: Text) -> Element<ClashCommand> {
    text(words).color(Token::Muted).into_element()
}

/// What became of the files that had a free name.
fn others(row: &Row) -> Option<Text> {
    let progress = row.progress.as_ref()?;
    // What is done so far is all but the names that wait.
    let count = progress.done;
    (count > 0).then(|| match row.doing.act {
        Act::Copy => t!("atlas-clash-others-copied", count = count),
        Act::Move => t!("atlas-clash-others-moved", count = count),
        _ => t!("atlas-clash-others-done", count = count),
    })
}

/// The heads of the two columns: from where, and where to.
fn columns(
    row: Option<&Row>,
    common: &crate::common::Common,
    narrow: bool,
) -> Element<ClashCommand> {
    let folder = |path: Option<&String>| path.map(|path| common.places().words(path));
    let from = folder(row.and_then(|row| row.doing.from.as_ref()));
    let to = folder(row.and_then(|row| row.doing.to.as_ref()));
    let from = match from {
        Some(folder) => t!("atlas-clash-from", folder = folder),
        None => t!("atlas-clash-coming"),
    };
    let to = match to {
        Some(folder) => t!("atlas-clash-there", folder = folder),
        None => t!("atlas-clash-there-unknown"),
    };
    let heads = row![
        text(from).caption().width(Length::Fill),
        text(to).caption().width(Length::Fill),
        (!narrow).then(|| spacer().width(Length::Fixed(CHOICES))),
    ];
    look::ground(Ground::Heads, heads.spacing(APART).padding(Inset::vertical(4.0).horizontal(SIDE)))
}
