// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of the names that are taken: in each row the file that comes,
//! the one that is there, with which is newer and which larger, and what is
//! to happen.

use dukui::prelude::*;
use dukui::{Room, Truncate, Weight, icon};
use file_kit::kinds;
use file_kit::list::What;
use file_kit::names;
use file_work::ask::Row;
use file_work::plan::Act;
use file_work::said::{Choice, Clash, Side};
use file_work::{is_in, split};

use super::{ClashCommand, Clashes, RowChoice};

/// The name of the list, for the focus.
pub(super) const LIST: &str = "atlas.clashes";
/// How wide the three choices are, about, in points.
const CHOICES: f64 = 300.0;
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
        let top = col![
            col![self.heading(row), self.for_all()]
                .spacing(Space::Unrelated)
                .padding(Space::Margin),
            columns(row, &common, narrow),
        ]
        .spacing(0.0);
        let list = list(Clashes::ids, move |window: &Clashes, &id| window.clash_row(id, narrow))
            .row_name(|window: &Clashes, &id| window.clash_name(id))
            .accessible_name(t!("atlas-clash-list"))
            .id(LIST);
        let foot = col![
            crate::work_window::separator_line(),
            self.foot(row.map(|row| &row.doing.act), narrow),
        ]
        .spacing(0.0);
        if room.height() < LOW {
            let list = list.height(Length::Fixed(room.height()));
            return scroll(col![top, list, foot].spacing(0.0)).into_element();
        }
        col![top, list.height(Length::Fill), foot].spacing(0.0)
    }

    fn heading(&self, row: Option<&Row>) -> Element<ClashCommand> {
        let count = self.all().len() as u64;
        col![
            text(t!("atlas-clash-heading", count = count)).heading(),
            row.and_then(others).map(|others| text(others).caption()),
        ]
        .spacing(Space::Tight)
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
        foot.spacing(Space::Related).padding(Space::Margin)
    }

    /// The name of the row `id`, as the screen reader says it.
    fn clash_name(&self, id: u32) -> Text {
        let Some(clash) = self.get(id) else { return Text::verbatim("") };
        let chosen = words_of(RowChoice::from(self.choices.of(clash)), clash.trash);
        t!("atlas-clash-row", name = self.shown(clash), answer = chosen)
    }

    /// What the file is called under the folder the work goes to, so that
    /// one deeper down says where: "Letters / to Dana.txt".
    fn shown(&self, clash: &Clash) -> String {
        let common = self.common.get();
        let to = common.jobs().get(self.job).and_then(|row| row.doing.to.as_deref());
        let path = clash.to.path.as_str();
        let under = to.filter(|to| is_in(path, to)).map(|to| &path[to.len()..]);
        let under = under.map(|under| under.trim_start_matches('/'));
        let name = under.filter(|under| !under.is_empty());
        let name = name.unwrap_or_else(|| split(path).map_or(path, |(_, name)| name));
        name.split('/').map(names::shown).collect::<Vec<_>>().join(" / ")
    }

    /// The row of the name `id`; in a narrow window the choices stand under
    /// the two files.
    fn clash_row(&self, id: u32, narrow: bool) -> Element<ClashCommand> {
        let Some(clash) = self.get(id) else { return Element::empty() };
        let name = self.shown(clash);
        let coming = self.side(&clash.from, &clash.to, &name, true);
        let there = self.side(&clash.to, &clash.from, &name, false);
        let id = clash.id;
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
        .spacing(Space::Unrelated);
        let both = if narrow {
            col![row![coming, there].spacing(Space::Unrelated), choose].spacing(Space::Related)
        } else {
            row![coming, there, choose].spacing(Space::Unrelated).align(Align::Center)
        };
        col![both.padding(Space::Related), crate::work_window::separator_line()].spacing(0.0)
    }

    /// One of the two files: its icon, name, date and size, with what it has
    /// over `other`.
    fn side(&self, side: &Side, other: &Side, name: &str, coming: bool) -> Element<ClashCommand> {
        let units = self.common.get().units();
        let what = if side.folder { What::Folder } else { What::File };
        let file = split(&side.path).map_or(&*side.path, |(_, name)| name);
        let picture = icon::decorative(kinds::of(file, what, None).icon())
            .into_element()
            .width(Length::Fixed(ICON))
            .height(Length::Fixed(ICON));
        let when = names::when(names::instant(side.modified), self.now);
        let newer = side.modified > other.modified;
        let dated = row![
            text(when).caption(),
            newer.then(|| text(t!("atlas-clash-newer")).caption().link()),
        ]
        .spacing(Space::Label);
        let sized = (!side.folder).then(|| {
            let larger = !other.folder && side.size > other.size;
            row![
                text(names::size(side.size, units)).caption(),
                larger.then(|| text(t!("atlas-clash-larger")).caption().link()),
            ]
            .spacing(Space::Label)
        });
        let shown = text(Text::data(name));
        // The one that comes is the one the question is about.
        let shown =
            if coming { shown.style(TextStyle::body().weight(Weight::Semibold)) } else { shown };
        let name = shown.truncate(Truncate::Middle).single_line();
        let words = col![name, dated, sized].spacing(0.0).width(Length::Fill);
        row![picture, words].spacing(Space::Related).align(Align::Center).width(Length::Fill)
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
    col![
        crate::work_window::separator_line(),
        row![
            text(from).caption().width(Length::Fill),
            text(to).caption().width(Length::Fill),
            // As wide as the choices beside them, about.
            (!narrow).then(|| spacer().width(Length::Fixed(CHOICES))),
        ]
        .spacing(Space::Unrelated)
        .padding(Space::Related),
        crate::work_window::separator_line(),
    ]
    .spacing(0.0)
}
