// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window Properties: of one file, folder or link, of several, or of a
//! drive, with two pages, General and Who may use it.
//!
//! What it shows is read from the disk on another thread ([`facts`]) and
//! read again when the folder changes, so it never says what is not so.
//! What a person changes goes at once to docd (`work`), or to authd for a
//! drive (`drive`); the window shows the change once it is on the disk.
//! `general`, `several`, `drive` and `rights` put the pages together, `front`
//! the dialogs before them.

mod checksum;
mod drive;
mod earlier;
pub(crate) mod facts;
mod front;
mod general;
pub(crate) mod parts;
mod rights;
mod several;
mod work;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use dukui::clipboard::{ClipboardData, PasteError};
use dukui::format;
use dukui::prelude::*;
use file_kit::earlier::{Back, Past, Version, Was};
use file_kit::list::{Folder, Inside, Item, News};
use file_kit::names;
use file_kit::people::People;
use file_kit::places::Where;
use file_kit::work::{Docd, Failure, Step};

use crate::asking::Asker;
use crate::common::Common;
use crate::paths;
use crate::programs;
use crate::questions::Reply;
use earlier::Versions;
use facts::Thing;
use file_kit::access::Bit;
use front::Front;
pub use rights::{PropertiesLevel, PropertiesWhom};

/// What the window is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// The drive with this device.
    Drive(String),
    /// What is chosen in a folder.
    Items {
        /// The folder's path.
        folder: String,
        /// The rows chosen there.
        items: Vec<Arc<Item>>,
    },
    /// The folders and files at these paths.
    Files(Vec<String>),
}

impl Of {
    /// What is at `path`, which can be a drive's own folder.
    #[must_use]
    pub fn at(path: String, common: &Common) -> Of {
        match common.top_of_drive(&path) {
            Some(drive) => Of::Drive(drive.said.device.clone()),
            None => Of::Files(vec![path]),
        }
    }
}

/// How large the window opens, in points: the same for whatever it is about,
/// as a window opens where and as large as the last of its kind was left.
const SIZE: (f64, f64) = (460.0, 560.0);
/// How small it can be made.
const LEAST: (f64, f64) = (360.0, 320.0);

/// What the window is about, as it follows it.
#[derive(Clone, Debug, PartialEq)]
enum Subject {
    /// The drive with this device.
    Drive(String),
    /// These files and folders, one at least.
    Files(Vec<String>),
}

/// A page of the window.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertiesPage {
    /// What it is.
    General,
    /// Its owner and its access list.
    Rights,
    /// What it was before.
    Earlier,
}

/// The checksum of the file.
#[derive(Clone, Debug, PartialEq)]
enum Sum {
    /// Nobody asked for it.
    Idle,
    /// It is counted, this share of it so far.
    Counting(f64),
    /// The SHA-256 is this.
    Done(String),
    /// The file could not be read.
    Failed(Text),
}

/// What a thread found on the disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    things: Vec<Thing>,
    people: People,
    /// The names in the folder of the one file that is shown.
    beside: Vec<(String, bool)>,
    /// What the Trash of the drive takes, in bytes, if that was soon known.
    trash: Option<u64>,
}

/// The files of the accounts.
#[derive(Clone, Debug)]
struct Accounts {
    passwd: PathBuf,
    group: PathBuf,
}

/// The window.
pub struct Properties {
    common: Shared<Common>,
    subject: Subject,
    now: DateTime,
    docd: Docd,
    /// The person who looks.
    me: u32,
    /// By what the drives tell this window from the others.
    asker: Asker,
    accounts: Accounts,
    page: PropertiesPage,
    /// What was read, none before the first reading ended.
    read: Option<Read>,
    /// Whether a thread reads now, and whether it is to read again after.
    reading: bool,
    stale: bool,
    /// Follows the folder that what is shown is in.
    watch: Option<Folder>,
    /// The name as it is typed, while it differs from the one on the disk.
    typed: Option<String>,
    /// What the folders hold, as far as it is counted.
    inside: Option<Inside>,
    /// The folders that [`Properties::inside`] was counted for.
    counted: Vec<file_work::plan::Seen>,
    sum: Sum,
    versions: Versions,
    /// The sum that was on the clipboard as this one was asked for.
    copied: Option<String>,
    detailed: bool,
    /// Whether changes to a folder's rights go to all in it too.
    everything_inside: bool,
    work: work::Work,
    /// Why something was not done.
    trouble: Option<Text>,
    front: Option<Front>,
    /// Whether this window asked for the drive to be ejected.
    ejecting: bool,
}

/// What a person can do in the window.
#[derive(Commands)]
#[commands(prefix = "atlas-properties")]
pub enum PropertiesCommand {
    /// Closes the window.
    #[command(not_scriptable, shortcut = "escape")]
    Close,
    /// Shows this page.
    #[command(not_scriptable)]
    Show(PropertiesPage),
    /// The disk was read.
    #[command(internal)]
    Read(Box<Read>),
    /// The folder changed.
    #[command(internal)]
    Folder(News),
    /// The drives, the work or the settings changed.
    #[command(internal)]
    Shared,
    /// The program with this number, which uses the drive, has a window, or
    /// has none.
    #[command(internal)]
    HasWindow(u32, bool),
    /// A new day began.
    #[command(internal)]
    Day(DateTime),
    /// The name was typed.
    #[command(internal)]
    Typed(String),
    /// The typed name is to be the file's.
    #[command(internal)]
    Named,
    /// The field of the name got the focus, or lost it.
    #[command(internal)]
    Focused(bool),
    /// The name stays as it is.
    #[command(internal)]
    Revert,
    /// Shows this folder in Atlas, with the row of this name chosen.
    #[command(internal)]
    ShowFolder(String, Option<String>),
    /// Counts the checksum.
    #[command(internal)]
    Count,
    /// Ends the count.
    #[command(internal)]
    StopCounting,
    /// So many thousandths of the file are counted.
    #[command(internal)]
    SumSoFar(u64),
    /// The count ended.
    #[command(internal)]
    Summed(Result<Option<String>, String>),
    /// Puts the checksum on the clipboard.
    #[command(internal)]
    CopySum,
    /// What the clipboard held when the count ended.
    #[command(internal)]
    Pasted(Result<ClipboardData, PasteError>),
    /// The folders hold so much, so far.
    #[command(internal)]
    Counted(Inside),
    /// Forgets where the file came from.
    #[command(internal)]
    Forget,
    /// It was forgotten, or not.
    #[command(internal)]
    Forgot(Result<(), String>),
    /// Asks what the link is to lead to.
    #[command(internal)]
    ChangeTarget,
    /// The link is to lead here.
    #[command(internal)]
    PointedTo(Option<String>),
    /// Shows in Atlas what the link leads to.
    #[command(not_scriptable)]
    ShowTarget,
    /// What a line of the list may do.
    #[command(not_scriptable)]
    Level {
        /// Whom the line is about.
        whom: PropertiesWhom,
        /// What it may.
        #[value]
        value: PropertiesLevel,
    },
    /// Whether the file may be run as a program.
    #[command(not_scriptable)]
    Run(bool),
    /// Whether changes go to everything inside the folder too.
    #[command(not_scriptable)]
    Inside(bool),
    /// Folds the detailed rights out, or in.
    #[command(internal)]
    Detailed(bool),
    /// One of the nine detailed rights.
    #[command(not_scriptable)]
    Bit {
        /// Which.
        bit: u64,
        /// Whether it is given.
        #[value]
        value: bool,
    },
    /// Asks who is to be added to the list.
    #[command(not_scriptable)]
    AddPerson,
    /// This one of those that can be added.
    #[command(not_scriptable)]
    Pick(PropertiesWhom),
    /// Adds the one that was picked.
    #[command(not_scriptable)]
    Add,
    /// Closes the dialog in front.
    #[command(not_scriptable)]
    Cancel,
    /// Docd told of work with this number.
    #[command(internal)]
    Work(u64, Step),
    /// Docd took what was said to a job, or did not.
    #[command(internal)]
    Told(Result<(), Failure>),
    /// Ejects the drive, after the questions there may be.
    #[command(not_scriptable)]
    Eject,
    /// An answer to the question in front.
    #[command(internal)]
    Reply(Reply),
    /// Asks whether the Trash of the drive is to be emptied.
    #[command(internal)]
    AskEmpty,
    /// Lets everyone here use the drive, or only the person.
    #[command(not_scriptable)]
    Everyone(bool),
    /// The versions of the file from before, or why they cannot be read.
    #[command(internal)]
    Versions(Result<Past<Version>, Text>),
    /// Another version was chosen.
    #[command(internal)]
    PickVersion(SelectionChange<String>),
    /// Puts the version that is chosen in the place of the file.
    #[command(not_scriptable)]
    PutVersionBack,
    /// It goes back by this work.
    #[command(internal)]
    Return(Result<Back, Text>),
    /// Shows what is in the version that is chosen.
    #[command(not_scriptable)]
    PreviewVersion,
    /// That is this file, which is from before if it says when.
    #[command(internal)]
    ShowVersion(Option<Arc<Item>>, Option<Was>),
    /// Asks for a folder to copy the version to that is chosen.
    #[command(not_scriptable)]
    CopyVersion,
    /// The version at the path goes into this folder, if one was chosen.
    #[command(internal)]
    CopyVersionTo(String, Option<String>),
    /// docd asked for this many names that the work with the number in its
    /// list needs and that are taken.
    #[command(internal)]
    AskNames {
        /// The number of the work.
        job: u64,
        /// How many names.
        count: u64,
        /// Whether docd has its answer.
        is_answered: bool,
    },
    /// Undoes the act with this number.
    #[command(not_scriptable)]
    TakeBack(u64),
    /// Opens the settings that say what is copied, and how often.
    #[command(not_scriptable)]
    StorageSettings,
}

impl Properties {
    /// The window about `of`, at `now`.
    pub fn window(common: Shared<Common>, of: Of, now: DateTime) -> Window<Properties> {
        Properties::window_at(PropertiesPage::General, common, of, now)
    }

    /// The same, which opens with the page `page`.
    pub fn window_at(
        page: PropertiesPage,
        common: Shared<Common>,
        of: Of,
        now: DateTime,
    ) -> Window<Properties> {
        let docd = common.get().docd().clone();
        let accounts = Accounts { passwd: accounts::PASSWD.into(), group: accounts::GROUP.into() };
        let properties = Properties::new(common, of, now, docd, sysapi::process::uid(), accounts);
        let properties = Properties { page, ..properties };
        Window::new(properties).size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1)
    }

    fn new(
        common: Shared<Common>,
        of: Of,
        now: DateTime,
        docd: Docd,
        me: u32,
        accounts: Accounts,
    ) -> Properties {
        let subject = match of {
            Of::Drive(device) => Subject::Drive(device),
            Of::Files(paths) => Subject::Files(paths),
            Of::Items { folder, items } => {
                Subject::Files(items.iter().map(|item| item.path(&folder)).collect())
            }
        };
        Properties {
            common,
            subject,
            now,
            docd,
            me,
            asker: Asker::default(),
            accounts,
            page: PropertiesPage::General,
            read: None,
            reading: false,
            stale: false,
            watch: None,
            typed: None,
            inside: None,
            counted: Vec::new(),
            sum: Sum::Idle,
            versions: Versions::default(),
            copied: None,
            detailed: false,
            everything_inside: false,
            work: work::Work::default(),
            trouble: None,
            front: None,
            ejecting: false,
        }
    }

    /// The paths that the window reads.
    fn paths(&self) -> Vec<String> {
        match &self.subject {
            Subject::Files(paths) => paths.clone(),
            Subject::Drive(device) => {
                let common = self.common.get();
                let path = common.drive(device).and_then(|drive| drive.path());
                path.map(str::to_owned).into_iter().collect()
            }
        }
    }

    /// The one file or folder that the window is about.
    fn one(&self) -> Option<&Thing> {
        match (&self.subject, &self.read) {
            (Subject::Files(paths), Some(read)) if paths.len() == 1 => read.things.first(),
            _ => None,
        }
    }

    /// Reads the disk again, after the reading that runs if one does.
    fn read_again(&mut self, cx: &mut Cx<Properties>) {
        if self.reading {
            self.stale = true;
            return;
        }
        self.reading = true;
        let (paths, accounts) = (self.paths(), self.accounts.clone());
        let home = self.common.get().places().home().to_owned();
        let trash = match &self.subject {
            Subject::Drive(device) => self.trash_folders(device),
            Subject::Files(_) => Vec::new(),
        };
        let work = move || {
            let folder = match &paths[..] {
                [path] => file_work::split(path).map(|(folder, _)| folder),
                _ => None,
            };
            Box::new(Read {
                beside: folder.map_or_else(Vec::new, facts::beside),
                things: facts::read(&paths, &home),
                people: People::read(&accounts.passwd, &accounts.group),
                trash: paths::taken(trash, paths::SOON),
            })
        };
        cx.spawn_blocking(work, PropertiesCommand::Read);
    }

    /// Takes in what was read, and counts what folders hold where that is new.
    fn take(&mut self, read: Read, cx: &mut Cx<Properties>) {
        self.reading = false;
        let before = self.one().map(|thing| thing.seen);
        self.read = Some(read);
        if self.one().map(|thing| thing.seen) != before {
            // The sum was that of the file as it was.
            cx.cancel("sum");
            self.sum = Sum::Idle;
        }
        self.count_folders(cx);
        self.read_versions(cx);
        if std::mem::take(&mut self.stale) {
            self.read_again(cx);
        } else if !self.work.renames() {
            for rights in std::mem::take(&mut self.work.waits) {
                self.change(rights, cx);
            }
        }
    }

    fn count_folders(&mut self, cx: &mut Cx<Properties>) {
        let Subject::Files(paths) = &self.subject else { return };
        let Some(read) = &self.read else { return };
        let folders: Vec<_> =
            read.things.iter().filter(|thing| thing.seen.folder).map(|thing| thing.seen).collect();
        if folders == self.counted {
            return;
        }
        self.counted = folders;
        self.inside = None;
        if self.counted.is_empty() {
            cx.cancel("inside");
        } else {
            let paths = paths.clone();
            cx.stream(file_kit::list::inside(paths), PropertiesCommand::Counted)
                .replacing("inside");
        }
    }

    /// Follows the folder that the paths are in, or the drive's own.
    fn follow(&mut self) {
        let folder = match &self.subject {
            Subject::Files(paths) => {
                let folder = paths.first().and_then(|path| file_work::split(path));
                folder.map(|(folder, _)| folder.to_owned())
            }
            Subject::Drive(_) => self.paths().into_iter().next(),
        };
        if folder.as_deref() == self.watch.as_ref().and_then(Folder::path) {
            return;
        }
        let common = self.common.get();
        self.watch = folder.map(|folder| {
            let view = common.view(&Where::Folder(folder.clone()));
            Folder::new(folder, common.setup(&view, true, self.now))
        });
    }

    /// The name of what the window is about.
    fn name(&self) -> Text {
        match &self.subject {
            Subject::Drive(device) => {
                let common = self.common.get();
                common
                    .drive(device)
                    .map_or_else(|| Text::data(device), file_kit::drives::Drive::words)
            }
            Subject::Files(paths) if paths.len() == 1 => {
                let path = paths.first().map_or("/", String::as_str);
                let name = file_work::split(path).map_or(path, |(_, name)| name);
                Text::data(&format::file_name(name))
            }
            Subject::Files(paths) => t!("atlas-properties-items", count = paths.len()),
        }
    }

    fn title(&self) -> Text {
        match &self.subject {
            Subject::Files(paths) if paths.len() > 1 => {
                t!("atlas-properties-title-items", count = paths.len())
            }
            _ => t!("atlas-properties-title", name = self.name()),
        }
    }

    fn content(&self) -> Element<PropertiesCommand> {
        let general = || self.page_of(|| self.general());
        let rights = || self.page_of(|| self.rights());
        let earlier = || self.framed(self.shown(|| self.earlier_page()).height(Length::Fill));
        let pages = [
            tab(t!("properties-page-general"), general),
            tab(t!("properties-page-rights"), rights),
            tab(t!("properties-page-earlier"), earlier).only_if(self.has_versions()),
        ];
        let tabs = tabs(&self.page, PropertiesCommand::Show, pages);
        let tabs = tabs.height(Length::Fill);
        let top = Inset::default().top(8.0);
        col![tabs.padding(top).height(Length::Fill), foot()].spacing(0.0)
    }

    /// A page with what it has to say first, which scrolls.
    fn page_of(
        &self,
        page: impl FnOnce() -> Element<PropertiesCommand>,
    ) -> Element<PropertiesCommand> {
        scroll(self.framed(self.shown(page))).into_element().height(Length::Fill)
    }

    /// `content` with room around it, and over it what was not done.
    fn framed(&self, content: Element<PropertiesCommand>) -> Element<PropertiesCommand> {
        let trouble =
            self.trouble.clone().map(|why| info_bar(InfoKind::Warning, why).into_element());
        let inside = content.padding(Inset::vertical(13.0).horizontal(16.0));
        col![trouble, inside].spacing(0.0).width(Length::Fill)
    }

    /// What `page` says of the files, once they are read and if they are
    /// there.
    fn shown(
        &self,
        page: impl FnOnce() -> Element<PropertiesCommand>,
    ) -> Element<PropertiesCommand> {
        match &self.read {
            None => Element::empty(),
            Some(read) if read.things.is_empty() && !matches!(self.subject, Subject::Drive(_)) => {
                status_page("dialog-warning", t!("atlas-properties-gone")).into_element()
            }
            Some(_) => page(),
        }
    }

    fn run_more(&mut self, command: PropertiesCommand, cx: &mut Cx<Properties>) {
        match command {
            PropertiesCommand::Level { whom, value } => self.set_level(whom, value, cx),
            PropertiesCommand::Run(run) => self.set_run(run, cx),
            PropertiesCommand::Inside(inside) => self.set_inside(inside, cx),
            PropertiesCommand::Detailed(detailed) => self.detailed = detailed,
            PropertiesCommand::Bit { bit, value } => {
                if let Some(bit) = Bit::numbered(bit) {
                    self.set_bit(bit, value, cx);
                }
            }
            PropertiesCommand::AddPerson => self.ask_whom(),
            PropertiesCommand::Pick(pick) => self.pick(pick),
            PropertiesCommand::Add => self.add(cx),
            PropertiesCommand::Cancel => self.front = None,
            PropertiesCommand::Work(number, step) => self.worked(number, step, cx),
            PropertiesCommand::Told(Ok(())) => {}
            PropertiesCommand::Told(Err(failure)) => self.refused(&failure),
            PropertiesCommand::Eject => self.eject(cx),
            PropertiesCommand::Reply(reply) => self.replied(&reply, cx),
            PropertiesCommand::AskEmpty => self.ask_empty(),
            PropertiesCommand::Everyone(everyone) => self.set_everyone(everyone, cx),
            PropertiesCommand::Versions(found) => self.take_versions(found),
            PropertiesCommand::PickVersion(change) => self.pick_version(change),
            PropertiesCommand::PutVersionBack => self.put_version_back(cx),
            PropertiesCommand::Return(back) => self.return_version(back, cx),
            PropertiesCommand::PreviewVersion => self.preview_version(cx),
            PropertiesCommand::ShowVersion(item, was) => self.show_version(item, was, cx),
            PropertiesCommand::CopyVersion => self.ask_version_goal(cx),
            PropertiesCommand::CopyVersionTo(path, to) => self.copy_version(path, to, cx),
            PropertiesCommand::AskNames { job, count, is_answered } => {
                if !is_answered {
                    self.ask_names(job, count, cx);
                }
            }
            PropertiesCommand::TakeBack(act) => self.take_back(act, cx),
            PropertiesCommand::StorageSettings => cx.open_settings(programs::STORAGE_PAGE),
            _ => {}
        }
    }
}

/// The line at the foot, with Close.
fn foot() -> Element<PropertiesCommand> {
    let note = text(t!("atlas-properties-at-once")).caption().width(Length::Fill);
    let close = button(PropertiesCommand::Close).primary();
    crate::look::foot(row![note, close].spacing(Space::Related).align(Align::Center))
}

impl Component for Properties {
    type Command = PropertiesCommand;

    fn view(&self) -> Element<PropertiesCommand> {
        self.content().window_title(self.title()).dialog(self.dialog())
    }

    fn run(&mut self, command: PropertiesCommand, cx: &mut Cx<Properties>) {
        match command {
            PropertiesCommand::Close => cx.close_window(),
            PropertiesCommand::Show(page) => {
                self.page = page;
                self.read_versions(cx);
            }
            PropertiesCommand::Read(read) => self.take(*read, cx),
            PropertiesCommand::Folder(news) => {
                if let Some(watch) = &mut self.watch {
                    watch.hear(news, cx);
                }
                self.read_again(cx);
            }
            PropertiesCommand::Shared => self.shared(cx),
            PropertiesCommand::HasWindow(process, has) => {
                if let Some(Front::Asks(question)) = self.front.as_mut().filter(|_| has) {
                    question.can_show(process);
                }
            }
            PropertiesCommand::Day(now) => self.now = now,
            PropertiesCommand::Typed(name) => self.typed = Some(name),
            PropertiesCommand::Named => self.rename(cx),
            PropertiesCommand::Focused(false) => self.rename(cx),
            PropertiesCommand::Focused(true) => {}
            PropertiesCommand::Revert => self.typed = None,
            PropertiesCommand::ShowFolder(folder, name) => general::show_folder(folder, name, cx),
            PropertiesCommand::Count => self.count(cx),
            PropertiesCommand::StopCounting => {
                cx.cancel("sum");
                self.sum = Sum::Idle;
            }
            PropertiesCommand::SumSoFar(share) => {
                if matches!(self.sum, Sum::Counting(_)) {
                    self.sum = Sum::Counting(share as f64 / 1000.0);
                }
            }
            PropertiesCommand::Summed(done) => self.summed(done),
            PropertiesCommand::CopySum => {
                if let Sum::Done(sum) = &self.sum {
                    cx.copy(ClipboardData::text(sum.clone()));
                }
            }
            PropertiesCommand::Pasted(pasted) => self.was_copied(pasted),
            PropertiesCommand::Counted(inside) => self.inside = Some(inside),
            PropertiesCommand::Forget => self.forget(cx),
            PropertiesCommand::Forgot(done) => {
                self.trouble = done.err().map(|why| t!("atlas-properties-not-forgot", why = why));
                self.read_again(cx);
            }
            PropertiesCommand::ChangeTarget => self.ask_target(cx),
            PropertiesCommand::PointedTo(to) => self.point(to, cx),
            PropertiesCommand::ShowTarget => self.show_target(cx),
            command => self.run_more(command, cx),
        }
    }

    fn command_state(&self, command: &PropertiesCommand) -> CommandState {
        let why = match command {
            PropertiesCommand::AddPerson if self.to_add().is_empty() => {
                Some(t!("atlas-properties-nobody-to-add"))
            }
            PropertiesCommand::PutVersionBack => self.cannot_put_version_back(),
            _ => None,
        };
        why.map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn subscriptions(&self) -> Subscriptions<PropertiesCommand> {
        let all = subscriptions![
            subscription::changes(&self.common, PropertiesCommand::Shared),
            subscription::at(names::next_day(self.now), PropertiesCommand::Day),
        ];
        match &self.watch {
            Some(watch) => all.add(watch.news(PropertiesCommand::Folder)),
            None => all,
        }
    }

    fn start(&self, cx: &mut Cx<Properties>) {
        if let Subject::Drive(_) = self.subject {
            self.common.get().drives().ask_room();
        }
        cx.run_next(PropertiesCommand::Shared);
    }
}
