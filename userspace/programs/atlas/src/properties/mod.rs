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

mod access;
mod checksum;
mod drive;
mod facts;
mod front;
mod general;
mod parts;
mod people;
mod rights;
mod several;
mod work;
/// The line at the foot, with Close.
fn foot() -> Element<PropertiesCommand> {
    let note = text(t!("atlas-properties-at-once")).caption().width(Length::Fill);
    let close = button(PropertiesCommand::Close).primary();
    let row = row![note, close].spacing(Space::Related).align(Align::Center);
    ground(Ground::Foot, Inset::of(9.0, 13.0).around(row)).width(Length::Fill)
}

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::clipboard::{ClipboardData, PasteError};
use dukui::prelude::*;
use file_kit::list::{Folder, Inside, Item, News};
use file_kit::names;
use file_kit::places::Where;
use file_kit::work::{Docd, Failure, Step};

use crate::common::Common;
use crate::look::{Ground, Inset, ground};
use crate::pane::PaneId;
use access::Bit;
use facts::Thing;
use front::Front;
use people::People;
use rights::PropertiesLevel;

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
    /// The folder, or the file, at this path.
    Folder(String),
}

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
}

/// The checksum of the file.
#[derive(Clone, Debug, PartialEq)]
enum Sum {
    /// Nobody asked for it.
    Idle,
    /// It is counted, this share of it so far.
    Counting(f64),
    /// It is this, and whether the clipboard holds the same.
    Done {
        /// The SHA-256.
        sum: String,
        /// Whether what was copied before is this sum.
        copied: bool,
    },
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
    /// What the Trash of the drive takes, in bytes.
    trash: u64,
}

/// The files of the accounts.
#[derive(Clone, Debug)]
struct Accounts {
    passwd: String,
    group: String,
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
    by: PaneId,
    accounts: Accounts,
    /// The folders whose own folders are apps.
    apps: Vec<String>,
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
    #[command(shortcut = "escape")]
    Close,
    /// Shows this page.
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
    ShowTarget,
    /// What a line of the list may do.
    Level {
        /// The line.
        line: u64,
        /// What it may.
        #[value]
        value: PropertiesLevel,
    },
    /// Whether the file may be run as a program.
    Run(bool),
    /// Whether changes go to everything inside the folder too.
    Inside(bool),
    /// Folds the detailed rights out, or in.
    #[command(internal)]
    Detailed(bool),
    /// One of the nine detailed rights.
    Bit {
        /// Which.
        bit: u64,
        /// Whether it is given.
        #[value]
        value: bool,
    },
    /// Asks who is to be added to the list.
    AddPerson,
    /// This one of those that can be added.
    Pick(u64),
    /// Adds the one that was picked.
    Add,
    /// Closes the dialog in front.
    Cancel,
    /// Docd told of work with this number.
    #[command(internal)]
    Work(u64, Step),
    /// Docd took what was said to a job, or did not.
    #[command(internal)]
    Told(Result<(), Failure>),
    /// Ejects the drive, after the questions there may be.
    Eject,
    /// Ejects it, whatever is in its Trash.
    EjectNow,
    /// Ejects it once the work on it is done.
    EjectWhenDone,
    /// Stops the work on it, and ejects it then.
    StopAndEject,
    /// Empties its Trash, and ejects it then.
    EmptyAndEject,
    /// Brings the program that uses the drive to the front.
    ShowProgram {
        /// Its number.
        process: u64,
        /// Its name.
        program: String,
    },
    /// Asks whether the Trash of the drive is to be emptied.
    #[command(internal)]
    AskEmpty,
    /// Empties it.
    EmptyNow,
    /// Lets everyone here use the drive, or only the person.
    Everyone(bool),
}

/// The windows made so far, by which the drives know each.
static MADE: AtomicU64 = AtomicU64::new(0);

impl Properties {
    /// The window about `of`, at `now`.
    pub fn window(common: Shared<Common>, of: Of, now: DateTime) -> Window<Properties> {
        let docd = common.get().docd().clone();
        let accounts = Accounts { passwd: accounts::PASSWD.into(), group: accounts::GROUP.into() };
        let home = common.get().places().home().to_owned();
        let apps = vec!["/applications".to_owned(), file_work::join(&home, "applications")];
        let properties =
            Properties::new(common, of, now, docd, sysapi::process::uid(), accounts, apps);
        let (width, height) = properties.size();
        Window::new(properties).size(width, height).min_size(360.0, 320.0)
    }

    fn new(
        common: Shared<Common>,
        of: Of,
        now: DateTime,
        docd: Docd,
        me: u32,
        accounts: Accounts,
        apps: Vec<String>,
    ) -> Properties {
        let subject = match of {
            Of::Drive(device) => Subject::Drive(device),
            Of::Folder(path) => Subject::Files(vec![path]),
            Of::Items { folder, items } => {
                Subject::Files(items.iter().map(|item| item.path(&folder)).collect())
            }
        };
        // From the other end than the panes, whose numbers count up.
        let by = PaneId(u64::MAX - MADE.fetch_add(1, Ordering::Relaxed));
        Properties {
            common,
            subject,
            now,
            docd,
            me,
            by,
            accounts,
            apps,
            page: PropertiesPage::General,
            read: None,
            reading: false,
            stale: false,
            watch: None,
            typed: None,
            inside: None,
            counted: Vec::new(),
            sum: Sum::Idle,
            detailed: false,
            everything_inside: false,
            work: work::Work::default(),
            trouble: None,
            front: None,
            ejecting: false,
        }
    }

    /// How large the window is at first.
    fn size(&self) -> (f64, f64) {
        match &self.subject {
            Subject::Drive(_) => (400.0, 520.0),
            Subject::Files(paths) if paths.len() > 1 => (400.0, 430.0),
            Subject::Files(_) => (460.0, 560.0),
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
        let (paths, apps, accounts) = (self.paths(), self.apps.clone(), self.accounts.clone());
        let trash = match &self.subject {
            Subject::Drive(device) => self.trash_folder(device),
            Subject::Files(_) => None,
        };
        let work = move || {
            let folder = match &paths[..] {
                [path] => file_work::split(path).map(|(folder, _)| folder),
                _ => None,
            };
            Box::new(Read {
                beside: folder.map_or_else(Vec::new, facts::beside),
                things: facts::read(&paths, &apps),
                people: People::read(&accounts.passwd, &accounts.group),
                trash: trash.map_or(0, |folder| facts::taken(&folder)),
            })
        };
        cx.spawn_blocking(work, PropertiesCommand::Read);
    }

    /// Takes in what was read, and counts what folders hold where that is new.
    fn take(&mut self, read: Read, cx: &mut Cx<Properties>) {
        self.reading = false;
        self.read = Some(read);
        self.count_folders(cx);
        if std::mem::take(&mut self.stale) {
            self.read_again(cx);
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
                Text::data(&names::shown(name))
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
        let tabs = tabs(
            &self.page,
            PropertiesCommand::Show,
            [
                tab(t!("properties-page-general"), general),
                tab(t!("properties-page-rights"), rights),
            ],
        );
        let tabs = tabs.height(Length::Fill);
        let top = Inset { top: 8.0, end: 0.0, bottom: 0.0, start: 0.0 };
        col![top.around(tabs).height(Length::Fill), foot()].spacing(0.0)
    }

    /// A page with what it has to say first, which scrolls.
    fn page_of(
        &self,
        page: impl FnOnce() -> Element<PropertiesCommand>,
    ) -> Element<PropertiesCommand> {
        let trouble =
            self.trouble.clone().map(|why| info_bar(InfoKind::Warning, why).into_element());
        let content = match &self.read {
            None => Element::empty(),
            Some(read) if read.things.is_empty() && !matches!(self.subject, Subject::Drive(_)) => {
                status_page("dialog-warning", t!("atlas-properties-gone")).into_element()
            }
            Some(_) => page(),
        };
        let inside = Inset { top: 13.0, end: 16.0, bottom: 13.0, start: 16.0 }.around(content);
        let inside = col![trouble, inside].spacing(0.0).width(Length::Fill);
        scroll(inside).into_element().height(Length::Fill)
    }

    fn run_more(&mut self, command: PropertiesCommand, cx: &mut Cx<Properties>) {
        match command {
            PropertiesCommand::Level { line, value } => self.set_level(line, value, cx),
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
            PropertiesCommand::EjectNow => self.eject_now(cx),
            PropertiesCommand::EjectWhenDone => self.eject_after_work(false, cx),
            PropertiesCommand::StopAndEject => self.eject_after_work(true, cx),
            PropertiesCommand::EmptyAndEject => self.empty_and_eject(cx),
            PropertiesCommand::ShowProgram { process, .. } => self.show_program(process, cx),
            PropertiesCommand::AskEmpty => self.front = Some(Front::Empty),
            PropertiesCommand::EmptyNow => self.empty_now(cx),
            PropertiesCommand::Everyone(everyone) => self.set_everyone(everyone, cx),
            _ => {}
        }
    }
}

impl Component for Properties {
    type Command = PropertiesCommand;

    fn view(&self) -> Element<PropertiesCommand> {
        self.content().window_title(self.title()).dialog(self.dialog())
    }

    fn run(&mut self, command: PropertiesCommand, cx: &mut Cx<Properties>) {
        match command {
            PropertiesCommand::Close => cx.close_window(),
            PropertiesCommand::Show(page) => self.page = page,
            PropertiesCommand::Read(read) => self.take(*read, cx),
            PropertiesCommand::Folder(news) => {
                if let Some(watch) = &mut self.watch {
                    watch.hear(news, cx);
                }
                self.read_again(cx);
            }
            PropertiesCommand::Shared => self.shared(cx),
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
            PropertiesCommand::Summed(done) => self.summed(done, cx),
            PropertiesCommand::CopySum => {
                if let Sum::Done { sum, .. } = &self.sum {
                    cx.copy(ClipboardData::text(sum.clone()));
                }
            }
            PropertiesCommand::Pasted(pasted) => self.compare(pasted),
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
        cx.run_next(PropertiesCommand::Shared);
    }
}
