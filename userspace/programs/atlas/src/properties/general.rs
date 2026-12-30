// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The General page of one file, folder, link or app, and what is done
//! there: its name, the checksum, where it came from and where a link leads.

use std::path::Path;

use dukui::clipboard::{ClipboardData, PasteError};
use dukui::icon;
use dukui::layout::Anchor;
use dukui::prelude::*;
use file_kit::kinds::{self, Kind};
use file_kit::list::What;
use file_kit::names;
use file_kit::naming;
use file_kit::paste::path_of;
use file_kit::places::{Place, Where};
use file_kit::work::Asked;
use file_types::marks;
use file_work::plan::{Act, Item};
use file_work::{join, split};

use super::facts::{Target, Thing};
use super::front::Front;
use super::parts::{Row, fact, facts, link, pressed};
use super::work::After;
use super::{Properties, PropertiesCommand, Sum, checksum};
use crate::look::{Sign, app_icon, sign, sized};
use crate::pane::Left;
use crate::questions::{Question, SharesEnded};
use crate::window::Atlas;
use crate::words;

/// How large the icon beside the name is, in points.
pub(super) const ICON: f64 = 48.0;

impl Properties {
    /// The General page.
    pub(super) fn general(&self) -> Element<PropertiesCommand> {
        match (&self.subject, self.one()) {
            (super::Subject::Drive(device), _) => self.drive_page(device),
            (_, Some(thing)) => self.thing_page(thing),
            _ => self.several_page(),
        }
    }

    /// The General page of one file, folder or link.
    fn thing_page(&self, thing: &Thing) -> Element<PropertiesCommand> {
        let icon = picture(thing);
        let head = row![icon, self.name_field(thing)].spacing(13.0).align(Align::Center);
        let mut rows = vec![Row::Line];
        rows.extend(self.what_it_is(thing));
        rows.push(Row::Line);
        if thing.what != What::Link {
            rows.extend(self.where_and_size(thing));
            rows.push(Row::Line);
        }
        rows.extend(self.times(thing));
        rows.extend(self.came_from(thing));
        col![head, facts(rows)].spacing(7.0)
    }

    /// The field with the name, and under it what is wrong with what is typed.
    fn name_field(&self, thing: &Thing) -> Element<PropertiesCommand> {
        let shown = self.typed.clone().unwrap_or_else(|| thing.name.clone());
        text_field(&shown, PropertiesCommand::Typed)
            .on_submit(PropertiesCommand::Named)
            .on_cancel(PropertiesCommand::Revert)
            .on_focus_change(PropertiesCommand::Focused)
            .error(self.wrong_name(thing))
            .into_element()
            .accessible_name(t!("atlas-properties-name"))
            .width(Length::Fill)
    }

    /// Why the typed name cannot be the file's.
    pub(super) fn wrong_name(&self, thing: &Thing) -> Option<Text> {
        let typed = self.typed.as_deref().filter(|typed| *typed != thing.name)?;
        let folder = thing.folder().unwrap_or("/");
        let rules = self.common.get().names_at(folder);
        if let Some(why) = naming::wrong(typed, rules) {
            return Some(why);
        }
        let beside = &self.read.as_ref()?.beside;
        let (_, is_folder) = beside.iter().find(|(name, _)| name == typed)?;
        Some(naming::is_there(*is_folder))
    }

    /// Gives the file the name that was typed, if it can have it. A name
    /// that cannot be given stays in the field, with why under it. A folder
    /// that programs look for gets another once the person agrees.
    pub(super) fn rename(&mut self, cx: &mut Cx<Properties>) {
        if matches!(self.subject, super::Subject::Drive(_)) {
            self.rename_drive(cx);
            return;
        }
        let Some(thing) = self.one() else { return };
        let Some(typed) = self.typed.as_deref() else { return };
        if typed == thing.name {
            self.typed = None;
            return;
        }
        // The field loses the keyboard to the question as well.
        if self.wrong_name(thing).is_some() || self.work.renames() || self.front.is_some() {
            return;
        }
        let item = thing.item(Some(join(thing.folder().unwrap_or("/"), typed)));
        let place = self.common.get().places().place(&item.path);
        if let Some(warning) = place.and_then(Place::before_renaming) {
            self.front = Some(Front::Asks(Question::RenamePlace { warning, items: vec![item] }));
        } else {
            self.ask_to_give_name(item, cx);
        }
    }

    /// Has `item` moved to the path that it is to have, once the person agrees
    /// if it is shared on the network.
    pub(super) fn ask_to_give_name(&mut self, item: Item, cx: &mut Cx<Properties>) {
        let items = vec![item];
        let shares = SharesEnded::by(&Act::Rename, &items, self.common.get().shares_file());
        if let Some(shares) = shares {
            let place = Where::Folder(items[0].path.clone());
            let asked = Box::new(Asked::new(&Act::Rename, &items, place));
            self.front = Some(Front::Asks(Question::SharesEnd { asked, items, shares }));
        } else {
            items.into_iter().for_each(|item| self.give_name(item, cx));
        }
    }

    /// Has `item` moved to the path that it is to have.
    pub(super) fn give_name(&mut self, item: Item, cx: &mut Cx<Properties>) {
        if let Some(to) = item.to.clone() {
            self.ask(Act::Rename, vec![item], After::Renamed(to), cx);
        }
    }

    /// The kind, and what only a link or an app has.
    fn what_it_is(&self, thing: &Thing) -> Vec<Row> {
        let mut rows = vec![fact(t!("atlas-properties-kind"), thing.kind.words())];
        if let Some(app) = &thing.app {
            rows.push(fact(t!("atlas-properties-version"), Text::data(&app.version)));
            rows.push(fact(t!("atlas-properties-publisher"), Text::data(&app.publisher)));
        }
        if let Some(target) = &thing.target {
            rows.extend(self.leads(target));
        }
        rows
    }

    /// Where a link leads, and whether anything is there.
    fn leads(&self, target: &Target) -> Vec<Row> {
        let home = self.common.get().places().home().to_owned();
        let below = target.to.strip_prefix(&home).filter(|rest| rest.starts_with('/'));
        let short = below.map_or_else(|| target.to.clone(), |rest| format!("~{rest}"));
        let to = text(Text::data(&names::shown(&short))).width(Length::Fill);
        let change = link(t!("atlas-properties-change"), PropertiesCommand::ChangeTarget);
        let leads = row![to, change].spacing(Space::Related).align(Align::Center);
        let there = match (target.there, target.items) {
            (None, _) => t!("atlas-properties-there-not"),
            (Some(What::Folder), Some(count)) => {
                t!("atlas-properties-there-folder", count = count)
            }
            _ => t!("atlas-properties-there"),
        };
        let mut rows = vec![
            Row::Fact(t!("atlas-properties-leads"), leads.into_element()),
            fact(t!("atlas-properties-there-label"), there),
        ];
        if target.there.is_some() {
            let show = button(PropertiesCommand::ShowTarget).into_element();
            rows.push(Row::Across(row![show].into_element()));
        }
        rows
    }

    /// The folder it is in and how large it is.
    fn where_and_size(&self, thing: &Thing) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(folder) = thing.folder() {
            let step = self.steps(folder, Some(&thing.name));
            rows.push(Row::Fact(t!("atlas-properties-in"), step));
        }
        let units = self.common.get().units();
        if thing.seen.folder {
            let size = self.inside.map_or_else(|| t!("atlas-dash"), |inside| self.sizes_in(inside));
            rows.push(fact(t!("atlas-properties-size"), size));
        } else {
            let size = names::size_and_bytes(thing.size(), units);
            rows.push(fact(t!("atlas-properties-size"), size));
            let on_drive = names::size(thing.on_drive, units);
            rows.push(fact(t!("atlas-properties-on-drive"), on_drive));
        }
        rows
    }

    /// The steps to `folder`, which are pressed to show it in Atlas with the
    /// row `name` chosen.
    pub(super) fn steps(&self, folder: &str, name: Option<&str>) -> Element<PropertiesCommand> {
        let common = self.common.get();
        let mut steps = common.places().steps(folder);
        // The way from the home begins with what is in it.
        if steps.len() > 1 && folder.starts_with(common.places().home()) {
            steps.remove(0);
        }
        let last = steps.last().map_or_else(crate::words::none, |step| step.words.clone());
        let parts = steps.into_iter().enumerate().flat_map(|(at, step)| {
            let arrow = (at > 0).then(|| sign(Sign::Beneath, 8.0, dukui::style::Token::Link));
            [arrow, Some(text(step.words).link().into_element().key(at))]
        });
        let shown = wrap(parts.flatten()).spacing(Space::Label).align(Align::Center);
        let command = PropertiesCommand::ShowFolder(folder.to_owned(), name.map(str::to_owned));
        pressed(last, command, shown)
    }

    /// When it was made, changed and opened, and the checksum of a file.
    fn times(&self, thing: &Thing) -> Vec<Row> {
        let made =
            thing.made.map(|made| fact(t!("atlas-properties-made"), names::when_in_full(made)));
        if thing.what == What::Link {
            let note = text(if thing.kind == Kind::LinkToFolder {
                t!("atlas-properties-trash-link-folder")
            } else {
                t!("atlas-properties-trash-link")
            });
            return made.into_iter().chain([Row::Across(note.caption().into_element())]).collect();
        }
        let recent = |at: DateTime| {
            if at.date().days_until(self.now.date()) <= 1 {
                names::when(at, self.now)
            } else {
                names::when_in_full(at)
            }
        };
        let mut rows: Vec<Row> = made.into_iter().collect();
        rows.push(fact(t!("atlas-properties-changed"), recent(thing.changed)));
        rows.push(fact(t!("atlas-properties-opened"), recent(thing.opened)));
        if thing.what == What::File {
            rows.push(Row::Fact(t!("atlas-properties-checksum"), self.checksum()));
        }
        rows
    }

    /// The row of the checksum: the way to count it, the count or the sum.
    fn checksum(&self) -> Element<PropertiesCommand> {
        match &self.sum {
            Sum::Idle => link(t!("atlas-properties-count-it"), PropertiesCommand::Count),
            Sum::Counting(share) => {
                let bar = progress(*share)
                    .into_element()
                    .accessible_name(t!("atlas-properties-counting"))
                    .width(Length::Fill);
                let stop = link(t!("atlas-stop"), PropertiesCommand::StopCounting);
                row![bar, stop].spacing(Space::Related).align(Align::Center)
            }
            Sum::Done(sum) => {
                let copy = link(t!("atlas-properties-copy"), PropertiesCommand::CopySum);
                let same = (self.copied.as_ref() == Some(sum))
                    .then(|| text(t!("atlas-properties-same")).caption());
                col![text(Text::data(sum)).mono(), copy, same].spacing(Space::Tight)
            }
            Sum::Failed(why) => text(why.clone()).into_element(),
        }
    }

    /// Counts the checksum on another thread, and reads what was copied to
    /// compare it with, which only the press allows and not the end of a
    /// long count.
    pub(super) fn count(&mut self, cx: &mut Cx<Properties>) {
        let Some(path) = self.one().map(|thing| thing.path.clone()) else { return };
        self.sum = Sum::Counting(0.0);
        self.copied = None;
        cx.paste(&[DataKind::Text], PropertiesCommand::Pasted);
        let work = move |progress: dukui::task::Progress| {
            let go_on = |share| {
                progress.report(share, Text::data(""));
                !progress.is_canceled()
            };
            checksum::sum(&path, go_on).map_err(|why| why.to_string())
        };
        cx.spawn_blocking_with_progress(work, PropertiesCommand::Summed)
            .replacing("sum")
            .on_progress(|report| {
                let share = report.fraction().unwrap_or_default();
                PropertiesCommand::SumSoFar((share * 1000.0) as u64)
            });
    }

    /// Takes the sum.
    pub(super) fn summed(&mut self, done: Result<Option<String>, String>) {
        match done {
            Ok(Some(sum)) => self.sum = Sum::Done(sum),
            // It was stopped.
            Ok(None) => {}
            Err(why) => self.sum = Sum::Failed(t!("atlas-properties-unread", why = why)),
        }
    }

    /// Keeps the sum that was copied, if it was one.
    pub(super) fn was_copied(&mut self, pasted: Result<ClipboardData, PasteError>) {
        self.copied = pasted.ok().and_then(|data| checksum::copied(data.as_text()?));
    }

    /// Where a download came from.
    fn came_from(&self, thing: &Thing) -> Vec<Row> {
        let Some(origin) = &thing.origin else { return Vec::new() };
        let date = thing.made.unwrap_or(thing.changed);
        let from = words::came_from(origin, date, self.now, &self.common.get());
        let forget = link(t!("atlas-properties-forget-this"), PropertiesCommand::Forget);
        let value = row![text(from).width(Length::Fill), forget]
            .spacing(Space::Related)
            .align(Align::Center);
        vec![Row::Line, Row::Fact(t!("atlas-properties-from"), value.into_element())]
    }

    /// Takes the marks of a download off the file.
    pub(super) fn forget(&mut self, cx: &mut Cx<Properties>) {
        let Some(path) = self.one().map(|thing| thing.path.clone()) else { return };
        let work = move || {
            for mark in [marks::URL, marks::ZONE] {
                match sysapi::fs::remove_xattr(Path::new(&path), mark) {
                    Ok(()) => {}
                    // It had only one of the two.
                    Err(error) if error.raw_os_error() == Some(libc::ENODATA) => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
            Ok(())
        };
        cx.spawn_blocking(work, PropertiesCommand::Forgot);
    }

    /// Asks which file or folder the link is to lead to: a name with an
    /// ending is a file's.
    pub(super) fn ask_target(&mut self, cx: &mut Cx<Properties>) {
        let Some(thing) = self.one() else { return };
        let Some(target) = &thing.target else { return };
        let title = t!("atlas-choose-target", name = names::shown(&thing.name).into_owned());
        let then =
            |to: Option<FileRef>| PropertiesCommand::PointedTo(to.as_ref().and_then(path_of));
        let folder = match target.there {
            Some(what) => what == What::Folder,
            None => {
                let name = split(&target.to).map_or(&*target.to, |(_, name)| name);
                file_work::names::stem_and_ending(name).1.is_empty()
            }
        };
        if folder {
            cx.choose_folder(FolderRequest::new().title(title), then);
        } else {
            cx.choose_file(FileRequest::open().title(title), then);
        }
    }

    /// Has docd lead the link to `to`.
    pub(super) fn point(&mut self, to: Option<String>, cx: &mut Cx<Properties>) {
        let Some(item) = self.one().map(|thing| thing.item(None)) else { return };
        if let Some(to) = to {
            self.ask(Act::Point(to), vec![item], After::Reread, cx);
        }
    }

    /// Shows in Atlas what the link leads to.
    pub(super) fn show_target(&mut self, cx: &mut Cx<Properties>) {
        let target = self.one().and_then(|thing| thing.target.as_ref());
        let Some((folder, name)) = target.and_then(|target| split(&target.path)) else { return };
        let (folder, name) = (folder.to_owned(), name.to_owned());
        show_folder(folder, Some(name).filter(|name| !name.is_empty()), cx);
    }
}

/// Shows the folder `folder` in a window of Atlas, with `name` chosen.
pub(super) fn show_folder(folder: String, name: Option<String>, cx: &mut Cx<Properties>) {
    let coming = name.map_or_else(Left::default, |name| Left::on(name.into()));
    cx.open_window(Atlas::at(Where::Folder(folder), coming).window());
}

/// The icon of `thing`. A link has the icon of what it leads to, as far as
/// that name tells, with the link's mark on it.
fn picture(thing: &Thing) -> Element<PropertiesCommand> {
    let large = |name| sized(icon::decorative(name), ICON);
    if let Some(app) = &thing.app {
        return app_icon(app.icon.as_ref(), ICON);
    }
    if thing.what != What::Link {
        return large(thing.kind.icon());
    }
    let to = thing.target.as_ref().and_then(|target| target.to.rsplit('/').next());
    let below = if thing.kind == Kind::LinkToFolder {
        Kind::LinkToFolder
    } else {
        kinds::of(to.unwrap_or(&thing.name), What::File, None)
    };
    let mark = sized(icon::decorative(Kind::Link.icon()), ICON / 2.0);
    large(below.icon()).overlay(mark, Anchor::BottomStart)
}
