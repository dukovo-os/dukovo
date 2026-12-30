// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window of Atlas: its tabs, the panes in them, and what is asked in
//! front of them.
//!
//! The window holds what it shows and nothing of the files themselves: the
//! rows of a folder are file-kit's, work is docd's, and what all windows
//! share is in [`Common`] and [`Kept`]. What the person does goes from
//! [`Atlas::run`] to the files in `acts`, one for each kind of thing; what
//! they see is put together by the files in `parts` and `views`.

#[cfg(test)]
pub(crate) mod tests;

use std::collections::VecDeque;
use std::sync::Arc;

use dukui::prelude::*;
use dukui::subscription;
use file_kit::asking::Asking;
use file_kit::list::Item;
use file_kit::menus::{Around, Does, Goal};
use file_kit::names;
use file_kit::paste::Pasting;
use file_kit::pictures::Wanted;
use file_kit::places::Where;
use file_kit::work::words;

use crate::app::came;
use crate::asking::Asker;
use crate::choosing::{self, Chooser, OnChoosing};
use crate::commands::{About, AtlasCommand, Notice, OnList, OnSheet, Said};
use crate::common::{Common, CommonCommand};
use crate::connecting::Connecting;
use crate::halves::Halves;
use crate::kept::{Kept, KeptCommand};
use crate::listed::Listed;
use crate::name_sheet::NameSheet;
use crate::opening::OnOpening;
use crate::opening::install::Installing;
use crate::opening::with::OpenWith;
use crate::packing::Packing;
use crate::pane::{Front, Left, Pane, PaneId, With};
use crate::parts;
use crate::pictured::Pictured;
use crate::preview::{self, Peek};
use crate::programs;
use crate::questions::Question;
use crate::recent_row::OnLately;
use crate::rename_many::{OnNames, RenameMany};
use crate::saved;
use crate::sharing::Sharing;
use crate::sidebar::Sidebar;
use crate::tabs::{Beside, TabId, Tabs};
use crate::uninstalling::Uninstalling;
use file_kit::work::Working;

/// How large a window opens, in points.
const SIZE: (f64, f64) = (980.0, 620.0);
/// How small it can be made: every command can still be reached.
const LEAST: (f64, f64) = (360.0, 240.0);

/// How long the work that a sheet waits for goes on before the sheet shows
/// it: most of it is quick, and a sheet that comes and goes at once is only
/// a flash to the person.
pub const QUIET: Duration = Duration::from_millis(400);

/// A sheet of the window, with more in it than a question and its answers.
#[derive(Clone, Debug)]
pub enum Sheet {
    /// One name.
    Name(NameSheet),
    /// The names of several files.
    Rename(RenameMany),
    /// Whether an app is to be uninstalled.
    Uninstall(Uninstalling),
    /// How files are packed into an archive.
    Pack(Packing),
    /// Which app is to open some files.
    With(OpenWith),
    /// Whether the app in a file is to be installed.
    Install(Installing),
    /// How a folder of another computer is connected to.
    Connect(Connecting),
    /// With whom a folder is shared.
    Share(Sharing),
}

/// One window.
pub struct Atlas {
    /// Which window it is among those of this run.
    pub(crate) number: u64,
    /// The tab that was dragged to another place in this window's own row,
    /// which the end of the drag leaves alone.
    pub(crate) kept_tab: Option<TabId>,
    pub(crate) common: Shared<Common>,
    pub(crate) kept: Shared<Kept>,
    pub(crate) pictured: Shared<Pictured>,
    pub(crate) tabs: Tabs<Halves>,
    pub(crate) sidebar: Sidebar,
    /// The files opened lately, once a home folder showed them above it.
    pub(crate) lately: Option<Listed>,
    /// Whether hidden files show, if somebody chose that in this window.
    pub(crate) hidden: Option<bool>,
    /// The work that was asked for from here and goes on.
    pub(crate) working: Working,
    /// By what the drives and the pictures tell this window from the others.
    pub(crate) asker: Asker,
    /// Whose pictures it asked for last.
    pub(crate) pictures: Vec<Wanted>,
    /// What is asked before anything else.
    pub(crate) question: Option<Question>,
    /// What came to be asked while that is open, for when it is answered.
    pub(crate) questions: VecDeque<Question>,
    /// The names that are being typed for files, a favorite or a drive.
    pub(crate) sheet: Option<Sheet>,
    /// The files of which the person is asked what becomes of them, in a
    /// menu where they were dropped.
    pub(crate) asking: Option<Asking>,
    /// Whether a menu or a dialog is open in front of the window.
    pub(crate) is_covered: bool,
    /// Whether a chooser is open for a file or a folder that something is to
    /// be done with.
    pub(crate) asks_for_file: bool,
    /// What went wrong, until it is read.
    pub(crate) trouble: Option<Text>,
    /// The instant that dates are said beside: this day's.
    pub(crate) now: DateTime,
    pub(crate) full_screen: bool,
    /// The look into the file that is chosen, for the preview in this window.
    pub(crate) peek: Peek,
    /// The window of the preview that was opened last from here.
    pub(crate) shown_preview: Option<WindowId>,
    /// What it is to choose, if a program waits for that.
    pub(crate) chooser: Option<Box<Chooser>>,
    /// What the window was opened to do, until that is begun.
    pub(crate) first: Option<(Does, About)>,
    /// Its place among the few windows that AI clients may have opened.
    pub(crate) _place: Option<Arc<()>>,
}

impl Atlas {
    /// A window with a tab at `place`, which is to be as `coming` says.
    #[must_use]
    pub fn at(place: Where, coming: Left) -> Atlas {
        let common: Shared<Common> = Shared::of_app();
        let pane = Pane::at(place, coming, &common.get());
        Atlas::with(common, Shared::of_app(), Halves::of(pane))
    }

    /// A window on `common` and `kept` with a tab that holds `halves`.
    #[must_use]
    pub fn with(common: Shared<Common>, kept: Shared<Kept>, halves: Halves) -> Atlas {
        Atlas::made(common, kept, halves, None)
    }

    /// The same, which is `chooser` if there is one.
    pub(crate) fn made(
        common: Shared<Common>,
        kept: Shared<Kept>,
        halves: Halves,
        chooser: Option<Box<Chooser>>,
    ) -> Atlas {
        Atlas::of_tabs(common, kept, Tabs::of(halves), chooser)
    }

    /// The same with the tabs `tabs`.
    pub(crate) fn of_tabs(
        common: Shared<Common>,
        kept: Shared<Kept>,
        tabs: Tabs<Halves>,
        chooser: Option<Box<Chooser>>,
    ) -> Atlas {
        let mut atlas = Atlas {
            number: saved::number(),
            kept_tab: None,
            common,
            kept,
            pictured: Shared::of_app(),
            tabs,
            sidebar: Sidebar::new(),
            lately: None,
            hidden: None,
            working: Working::default(),
            asker: Asker::default(),
            pictures: Vec::new(),
            question: None,
            questions: VecDeque::new(),
            sheet: None,
            asking: None,
            is_covered: false,
            asks_for_file: false,
            trouble: None,
            now: dukui::system::now(),
            full_screen: false,
            peek: Peek::new(preview::SIDE),
            shown_preview: None,
            chooser,
            first: None,
            _place: None,
        };
        // The folder is read before the window is there, which shows it in
        // its first frame when it is quick.
        atlas.with_sidebar(Sidebar::wake);
        atlas.wake_panes();
        atlas.follow_lately();
        let common = atlas.common.clone();
        for pane in atlas.halves_mut().iter_mut() {
            pane.lay_photos(&common.get());
        }
        atlas
    }

    /// The window around it.
    #[must_use]
    pub fn window(self) -> Window<Atlas> {
        // Its tabs are of folders and are its own: a bar of windows over them
        // would be a second row of tabs.
        let window = Window::new(self).tabbing(Tabbing::Never);
        window.size(SIZE.0, SIZE.1).min_size(LEAST.0, LEAST.1)
    }

    /// The same, which holds `place` for as long as it is open.
    #[must_use]
    pub(crate) fn holding(self, place: Arc<()>) -> Atlas {
        Atlas { _place: Some(place), ..self }
    }

    /// Another window with a tab that holds `halves`.
    pub(crate) fn beside(&self, halves: Halves) -> Window<Atlas> {
        Atlas::with(self.common.clone(), self.kept.clone(), halves).window()
    }

    /// The panes on the screen.
    pub(crate) fn halves(&self) -> &Halves {
        &self.tabs.shown().holds
    }

    pub(crate) fn halves_mut(&mut self) -> &mut Halves {
        &mut self.tabs.shown_mut().holds
    }

    /// The pane in use.
    pub(crate) fn used(&self) -> &Pane {
        self.halves().used()
    }

    /// The pane `id`, if it is on the screen.
    pub(crate) fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.halves().iter().find(|pane| pane.id() == id)
    }

    pub(crate) fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.halves_mut().iter_mut().find(|pane| pane.id() == id)
    }

    /// Whether hidden files show in this window.
    pub(crate) fn shows_hidden(&self) -> bool {
        self.hidden.unwrap_or_else(|| self.common.get().files().hidden)
    }

    /// Does `act` with the pane `id`, if it is on the screen, and how its
    /// rows are to be.
    pub(crate) fn on_pane(&mut self, id: PaneId, act: impl FnOnce(&mut Pane, With<'_>)) {
        let (hidden, now) = (self.shows_hidden(), self.now);
        let common = self.common.get();
        let chooser = self.chooser.as_deref();
        let halves = &mut self.tabs.shown_mut().holds;
        if let Some(pane) = halves.iter_mut().find(|pane| pane.id() == id) {
            act(pane, With { common: &common, hidden, now, chooser });
        }
    }

    /// Does `act` with the sidebar, and how its rows are to be.
    pub(crate) fn with_sidebar(&mut self, act: impl FnOnce(&mut Sidebar, With<'_>)) {
        let (hidden, now) = (self.shows_hidden(), self.now);
        let common = self.common.get();
        act(&mut self.sidebar, With { common: &common, hidden, now, chooser: None });
    }

    /// Wakes the panes on the screen, has the others rest, and puts the
    /// keyboard in the files.
    pub(crate) fn wake(&mut self, cx: &mut Cx<Atlas>) {
        self.wake_panes();
        cx.focus(self.used().list());
    }

    fn wake_panes(&mut self) {
        let (hidden, now) = (self.shows_hidden(), self.now);
        let common = self.common.get();
        let chooser = self.chooser.as_deref();
        let shown = self.tabs.shown().id;
        for tab in self.tabs.iter_mut().filter(|tab| tab.id != shown) {
            tab.holds.rest();
        }
        for pane in self.tabs.shown_mut().holds.iter_mut() {
            pane.wake(With { common: &common, hidden, now, chooser });
        }
    }

    /// The pane `id` goes to `to`, which is to be as `coming` says: at once,
    /// or when the place on another computer that it is on is connected.
    pub(crate) fn go(&mut self, id: PaneId, to: Where, coming: Left, cx: &mut Cx<Atlas>) {
        if !self.connects_first(id, &to, &coming, cx) {
            self.arrive(id, to, coming, cx);
        }
    }

    /// The pane `id` is at `to` from now on, which is to be as `coming` says.
    pub(crate) fn arrive(&mut self, id: PaneId, to: Where, coming: Left, cx: &mut Cx<Atlas>) {
        cx.send(&self.common, CommonCommand::Opened(to.clone()));
        self.on_pane(id, |pane, with| pane.go(to, coming, with, cx));
    }

    /// What is around in `pane` where a menu opens or a key is pressed, for
    /// `chosen` rows of it. `goals` are where files can be sent.
    pub(crate) fn around<'a>(
        &self,
        common: &'a Common,
        pane: &'a Pane,
        chosen: &'a [Arc<Item>],
        goals: &'a [Goal],
    ) -> Around<'a> {
        let kept = self.kept.get();
        let phone = common.phone_at(pane);
        Around {
            chosen,
            // The page with photos has photos in place of files.
            rows: pane
                .photos
                .as_ref()
                .map_or_else(|| pane.keys().len(), |page| page.photos().keys().len()),
            pasting: Pasting::now(),
            undo: common.back().undo.as_ref(),
            redo: common.back().redo.as_ref(),
            hidden: self.shows_hidden(),
            two_sides: self.halves().are_two(),
            sidebar: kept.sidebar,
            details: kept.details,
            preview: self.has_preview(),
            recent_row: kept.home_row,
            by_size: pane.is_by_size(),
            closed_tabs: self.tabs.can_reopen(),
            favorites: &common.files().sidebar.favorites,
            goals,
            templates: common.templates(),
            drive: common.drive_chosen(pane),
            phone,
            phone_works: phone.is_some_and(|phone| common.is_worked_on(&phone.path)),
            place: common.place_chosen(pane),
            computer: common.computer_chosen(pane),
            off: &common.household().shares.off,
            alone: self.tabs.count() == 1,
            ..Around::new(common.places(), pane.place(), pane.view())
        }
    }

    /// Something that all windows share changed.
    fn follow(&mut self, cx: &mut Cx<Atlas>) {
        for id in self.halves().iter().map(Pane::id).collect::<Vec<_>>() {
            self.on_pane(id, |pane, with| pane.follow(with, cx));
        }
        self.follow_phones();
        self.follow_drives(cx);
    }

    fn said(&mut self, id: PaneId, said: Said, cx: &mut Cx<Atlas>) {
        // Whatever a person does in a pane is done in the one they use from
        // then on. What was read for it no person did.
        if !matches!(said, Said::LookedUntil(_) | Said::Thrown(_) | Said::Moments(_)) {
            self.halves_mut().turn_to(id);
        }
        match said {
            Said::Turned => {}
            Said::Sized(points) => self.sized(id, points, cx),
            Said::Go(to) => self.go(id, to, Left::default(), cx),
            Said::Walk(along, steps) => {
                self.on_pane(id, |pane, with| pane.walk(along, steps, with, cx));
            }
            Said::Stop => self.on_pane(id, |pane, _| {
                if let Some(rows) = pane.rows_mut() {
                    rows.stop();
                }
            }),
            Said::LookedUntil(now) => {
                self.on_pane(id, |pane, with| pane.looked_until(now, with, cx));
            }
            Said::StopLooking => self.on_pane(id, |pane, with| pane.stop_looking(with, cx)),
            Said::Thrown(found) => self.on_pane(id, |pane, _| {
                if let Some((path, thrown)) = found {
                    pane.found_thrown(&path, thrown);
                }
            }),
            Said::PutBack => self.put_folder_back(cx),
            Said::Address(said) => self.addressed(id, said, cx),
            Said::Search(said) => self.searched(id, said, cx),
            Said::LookBack(path) => Atlas::look_back(id, path, cx),
            Said::Past(found) => self.go_back_in_time(id, found, cx),
            Said::TurnTime(to) => self.on_pane(id, |pane, with| pane.turn_time(to, with, cx)),
            Said::Moments(found) => {
                if let Some((pane, moments)) = self.pane_mut(id).zip(found) {
                    pane.take_moments(moments);
                }
            }
        }
    }

    fn read(&mut self, notice: Notice, cx: &mut Cx<Atlas>) {
        match notice {
            Notice::Greeting => {
                cx.send(&self.kept, KeptCommand::Greeted);
                cx.focus(self.used().list());
            }
            Notice::Unwritten => {
                cx.send(&self.common, CommonCommand::Read);
            }
            Notice::Trouble => self.trouble = None,
        }
    }

    /// Why `does` cannot be done now with what is chosen.
    fn refusal(&self, does: &Does) -> Option<Text> {
        let common = self.common.get();
        let pane = self.used();
        let chosen = pane.chosen_items();
        self.around(&common, pane, &chosen, &[]).refusal(does).or_else(|| match does {
            Does::Back => self.cannot_walk(crate::history::Along::Back),
            Does::Forward => self.cannot_walk(crate::history::Along::Forward),
            Does::Up if self.above().is_none() => Some(t!("atlas-cannot-up")),
            Does::OtherSide if !self.halves().are_two() => Some(t!("atlas-cannot-cross")),
            _ => None,
        })
    }

    pub(crate) fn cannot_walk(&self, along: crate::history::Along) -> Option<Text> {
        let has_one = self.used().history().list(along).next().is_some();
        (!has_one).then(|| match along {
            crate::history::Along::Back => t!("atlas-cannot-back"),
            crate::history::Along::Forward => t!("atlas-cannot-forward"),
        })
    }

    fn obey(&mut self, command: AtlasCommand, cx: &mut Cx<Atlas>) {
        match command {
            AtlasCommand::Key(does) if does.is_for_files() && self.is_in_sidebar() => {
                self.act_in_sidebar(&does, cx);
            }
            AtlasCommand::Key(does) => self.act(does, &About::Chosen, cx),
            AtlasCommand::Line(line, about) => self.act(line.does, &about, cx),
            AtlasCommand::Came(opened) => came(opened, cx),
            AtlasCommand::Show(asked) => self.show_asked(asked, cx),
            AtlasCommand::Pane(pane, said) => self.said(pane, said, cx),
            AtlasCommand::Photos(pane, said) => self.on_photos(pane, said, cx),
            AtlasCommand::List(list, said) => self.on_list(list, said, cx),
            AtlasCommand::Lately(said) => self.on_lately(said, cx),
            AtlasCommand::Tab(tab, said) => self.on_tab(tab, said, cx),
            AtlasCommand::Work(number, step) => self.worked(number, step, cx),
            AtlasCommand::HasWindow(process, has) => {
                let questions = self.question.iter_mut().chain(&mut self.questions);
                questions.filter(|_| has).for_each(|question| question.can_show(process));
            }
            AtlasCommand::Ask(question) => self.asks(question),
            AtlasCommand::TakeBack(act) => self.take_back(act, cx),
            AtlasCommand::AskNames { job, count, is_answered } => {
                if !is_answered {
                    self.ask_names(job, count, cx);
                }
            }
            AtlasCommand::Return(back) => self.return_versions(back, cx),
            AtlasCommand::Pasted(came) => self.pasted(came, cx),
            AtlasCommand::Reply(reply) => self.replied(&reply, cx),
            AtlasCommand::Choice(choice) => self.obey(choice.then, cx),
            AtlasCommand::Sidebar(said) => self.in_sidebar(said, cx),
            AtlasCommand::ToFavorite { place, from, is_gone } => {
                if self.used().list() == from {
                    self.go_to_favorite(place, is_gone, cx);
                }
            }
            AtlasCommand::Dropped(place, data) => self.drop_on(&place, &data, cx),
            AtlasCommand::OpenTab(place) => {
                self.open_tab(place, Left::default(), Beside::Behind, cx);
            }
            AtlasCommand::StopWork(job) => self.stop_work(job, cx),
            AtlasCommand::Told(Ok(())) => {}
            AtlasCommand::Told(Err(failure)) => {
                let why = words::refused(&failure, self.common.get().places());
                self.trouble = Some(why);
            }
            AtlasCommand::Opens(menu) => cx.show_menu(menu),
            AtlasCommand::Nothing => {}
            AtlasCommand::Covered(is_covered) => {
                self.is_covered = is_covered;
                let front = self.front();
                if front != Front::Menu {
                    self.halves_mut().iter_mut().for_each(|pane| pane.uncovered(front, cx));
                }
                cx.keep_view();
            }
            AtlasCommand::SendTo(act, held, folder) => {
                self.asks_for_file = false;
                if let Some(folder) = folder {
                    self.send_to(&act, &held, &folder, cx);
                }
            }
            AtlasCommand::PointLink(link, to) => {
                self.asks_for_file = false;
                self.point_link(link, to, cx);
            }
            AtlasCommand::Sheet(said) => self.in_sheet(said, cx),
            AtlasCommand::Names(said) => self.in_names(said, cx),
            AtlasCommand::Packing(said) => self.in_packing(said, cx),
            AtlasCommand::Unpack(paths, into) => {
                if let Some(into) = into {
                    self.unpack(&paths, Some(&into), cx);
                }
            }
            AtlasCommand::Uninstalling(said) => self.uninstalling(said, cx),
            AtlasCommand::Network(said) => self.on_network(said, cx),
            AtlasCommand::Connecting(said) => self.connecting(said, cx),
            AtlasCommand::Sharing(said) => self.sharing(said, cx),
            AtlasCommand::Opening(said) => self.opened(said, cx),
            AtlasCommand::Previewed(said) => self.previewed(said, cx),
            AtlasCommand::Peek(said) => self.peek.hear(said),
            AtlasCommand::Papered(Ok(())) => {
                cx.show_note(t!("atlas-papered"));
            }
            AtlasCommand::Papered(Err(why)) => self.trouble = Some(why),
            AtlasCommand::Forgot(done) => {
                let common = self.common.get();
                self.trouble = done.err().map(|why| words::refused(&why, common.places()));
            }
            AtlasCommand::OpenSettings(page) => self.open_settings_at(page),
            AtlasCommand::Choosing(said) => self.chooses(said, cx),
            AtlasCommand::Shared => self.follow(cx),
            AtlasCommand::Disconnected(phone, done) => self.disconnected(phone, done, cx),
            AtlasCommand::Day(now) => {
                self.now = now;
                self.halves_mut().iter_mut().for_each(|pane| pane.new_day(now, cx));
                if let Some(rows) = self.lately.as_mut().and_then(Listed::rows_mut) {
                    rows.new_day(now, cx);
                }
            }
            AtlasCommand::Read(notice) => self.read(notice, cx),
        }
    }
}

impl Component for Atlas {
    type Command = AtlasCommand;

    fn view(&self) -> Element<AtlasCommand> {
        match &self.chooser {
            Some(chooser) => choosing::window(self, chooser),
            None => parts::window(self),
        }
    }

    fn run(&mut self, command: AtlasCommand, cx: &mut Cx<Atlas>) {
        self.obey(command, cx);
        self.begin(cx);
        // Whatever it was, the columns go by where each pane is now and by
        // what is chosen there.
        for id in self.halves().iter().map(Pane::id).collect::<Vec<_>>() {
            self.on_pane(id, Pane::lay_columns);
        }
        self.read_moments(cx);
        self.follow_lately();
        self.show_pictures(cx);
        self.follow_chosen(cx);
        self.lay_photos(cx);
        self.follow_choice(cx);
        self.note_known(cx);
    }

    fn start(&self, cx: &mut Cx<Atlas>) {
        self.note_opened(self.halves(), cx);
        if self.first.is_some() {
            cx.run_next(AtlasCommand::Shared);
        }
        for pane in self.halves().iter().filter(|pane| pane.photos.is_some()) {
            self.read_ledger(pane.id(), cx);
        }
    }

    fn command_state(&self, command: &AtlasCommand) -> CommandState {
        match (command, &self.sheet) {
            (AtlasCommand::Uninstalling(_), Some(Sheet::Uninstall(sheet))) => return sheet.state(),
            (AtlasCommand::Packing(said), Some(Sheet::Pack(sheet))) => return sheet.state(said),
            (AtlasCommand::Connecting(said), Some(Sheet::Connect(sheet))) => {
                return sheet.state(said);
            }
            (AtlasCommand::Sharing(said), Some(Sheet::Share(sheet))) => return sheet.state(said),
            (AtlasCommand::Opening(OnOpening::With(said)), Some(Sheet::With(sheet))) => {
                return sheet.state(said);
            }
            (AtlasCommand::Opening(OnOpening::Install(said)), Some(Sheet::Install(sheet))) => {
                return sheet.state(said);
            }
            _ => {}
        }
        let refusal = match command {
            // What cannot be done with the files is said of no row there.
            AtlasCommand::Key(does) if does.is_for_files() && self.is_in_sidebar() => None,
            AtlasCommand::Key(does) => self.refusal(does),
            AtlasCommand::Line(line, _) => line.refusal.clone(),
            AtlasCommand::Choosing(OnChoosing::Accept(_)) => self.cannot_accept(),
            AtlasCommand::Photos(pane, said) => {
                let common = self.common.get();
                self.photos(*pane).and_then(|page| page.refusal(said, &common))
            }
            AtlasCommand::Sheet(OnSheet::Done) if !self.sheet_is_ready() => {
                Some(t!("atlas-sheet-not-ready"))
            }
            AtlasCommand::Names(OnNames::Done(_)) if !self.sheet_is_ready() => {
                Some(t!("atlas-names-not-ready"))
            }
            _ => None,
        };
        refusal.map_or_else(CommandState::available, CommandState::unavailable)
    }

    fn subscriptions(&self) -> Subscriptions<AtlasCommand> {
        let news = self.halves().iter().flat_map(Pane::columns).filter_map(|list| {
            let id = list.id();
            Some(list.rows()?.news(move |news| AtlasCommand::List(id, OnList::News(news))))
        });
        let all = subscriptions![
            subscription::changes(&self.common, AtlasCommand::Shared),
            subscription::changes(&self.kept, AtlasCommand::Shared),
            subscription::at(names::next_day(self.now), AtlasCommand::Day),
            match &self.sheet {
                Some(Sheet::Uninstall(sheet)) => sheet.looks(),
                Some(Sheet::Install(sheet)) => sheet.looks(),
                Some(Sheet::Connect(sheet)) => sheet.waits(),
                _ => None,
            },
            self.chooser_waits(),
            self.peek.waits::<Atlas>(),
        ];
        let looks = self.halves().iter().filter_map(|pane| Some(pane.looking()?.passes(pane.id())));
        let lately = self
            .lately
            .as_ref()
            .and_then(Listed::rows)
            .map(|rows| rows.news(|news| AtlasCommand::Lately(OnLately::News(news))));
        news.chain(self.sidebar.news())
            .chain(looks)
            .chain(lately)
            .chain(self.photo_looks())
            .chain(self.network_news())
            .fold(all, Subscriptions::add)
    }
}

impl Atlas {
    /// Opens the page `page` of the settings.
    pub(crate) fn open_settings_at(&mut self, page: &str) {
        self.trouble = programs::settings(page).err();
    }

    /// What stands in front of the window: a question, or a sheet.
    pub(crate) fn dialog(&self) -> Option<Dialog<AtlasCommand>> {
        let common = self.common.get();
        let question =
            self.question.as_ref().map(|question| question.dialog(&common, AtlasCommand::Reply));
        question.or_else(|| {
            self.sheet.as_ref().and_then(|sheet| match sheet {
                Sheet::Name(sheet) => Some(sheet.dialog()),
                Sheet::Rename(sheet) => Some(sheet.dialog()),
                Sheet::Pack(sheet) => Some(sheet.dialog()),
                Sheet::Uninstall(sheet) => Some(sheet.dialog()),
                Sheet::With(sheet) => Some(sheet.dialog()),
                Sheet::Install(sheet) => sheet.dialog(&common),
                Sheet::Connect(sheet) => sheet.dialog(),
                Sheet::Share(sheet) => Some(sheet.dialog()),
            })
        })
    }

    fn in_sheet(&mut self, said: OnSheet, cx: &mut Cx<Atlas>) {
        if let Some(Sheet::Name(sheet)) = self.sheet.take() {
            self.named(said, sheet, cx);
        }
    }
}
