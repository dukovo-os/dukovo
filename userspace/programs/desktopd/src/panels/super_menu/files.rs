// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that the Super menu shows: those that a search found, and in
//! "Recent" those that were used last. Each has its own menu, and can be
//! opened, worked with and taken to the Trash from here. What needs a sheet or
//! a question is Atlas's.

use file_kit::folder_lines::keep_offered;
use std::sync::Arc;

use dukui::format;
use dukui::menu;
use file_kit::kinds::{self, Kind};
use file_kit::list::{self, Inside, Item as File};
use file_kit::menus::{Around, Does};
use file_kit::names;
use file_kit::paste::on_clipboard;
use file_kit::pictures::Wanted;
use file_kit::places::Where;
use file_kit::search::Search;
use file_kit::views;
use file_kit::work::{Step, UNDO_FOR, words};
use file_work::apps::With;
use file_work::ask::Doing;
use file_work::plan::Act;
use file_work::split;

use super::*;
use crate::desk::WorkCommand;
use crate::desktop_files::{DesktopFilesCommand, Shower};
use crate::files::{Opens, found};

/// What can be done with a file that shows large, in this order: the first
/// is what Enter does.
const LARGE: [Does; 7] = [
    Does::Run,
    Does::Install,
    Does::Open,
    Does::OpenItsFolder,
    Does::AddFavorite,
    Does::ShowTarget,
    Does::Properties,
];

impl SuperMenu {
    /// The file at `path`, and whether it is one of those used last.
    pub(super) fn file(&self, path: &str) -> Option<(Arc<File>, bool)> {
        if let Some(item) = self.found.get(path) {
            return Some((Arc::clone(item), false));
        }
        self.desk.get().recent_file(path).map(|item| (Arc::clone(item), true))
    }

    /// Looks for the files that `typed` finds, unless nothing is typed. What
    /// was looked for before is of no use then.
    pub(super) fn look_for_files(&mut self, typed: &str, cx: &mut Cx<SuperMenu>) {
        let Some(finder) = self.files.get().finder() else { return };
        if !self.found.typed(typed) {
            cx.cancel("files");
            return;
        }
        let typed = typed.to_owned();
        let look = move |progress: dukui::Progress| {
            let files = found::look(&finder, &typed, || !progress.is_canceled());
            (typed, files)
        };
        cx.spawn_blocking_with_progress(look, |(typed, files): (String, _)| {
            SuperCommand::Found(typed, files)
        })
        .replacing("files");
    }

    /// The files that `typed` finds are there, or nobody can say which.
    pub(super) fn files_came(
        &mut self,
        typed: &str,
        files: Option<Firsts>,
        cx: &mut Cx<SuperMenu>,
    ) {
        if typed != self.menu.query() {
            return;
        }
        let before = self.chosen_target();
        let is_new = self.found.came(typed, files);
        // That nothing was found is said only once the files are there.
        if !is_new && self.menu.finds_anything() {
            return cx.keep_view();
        }
        let results = self.search(typed);
        self.menu.files_came(&results);
        if let Some(large) = self.settle() {
            self.look_up(large, cx);
        }
        let now = self.chosen_target();
        if now.is_none() || now != before {
            self.announce(cx);
        }
    }

    /// What the result that is chosen opens.
    fn chosen_target(&self) -> Option<crate::search::Target> {
        let at = self.menu.result()?;
        Some(self.menu.results().get(at)?.hit.target.clone())
    }

    /// What `make` makes of what is around `item`.
    fn around<T>(
        &self,
        item: &Arc<File>,
        is_recent: bool,
        make: impl FnOnce(&Around<'_>) -> T,
    ) -> T {
        let files = self.files.get();
        let at = if is_recent {
            Where::Recent
        } else {
            Where::Search(Arc::new(Search::from(files.places().home())))
        };
        let view = views::first(&at, files.settings().get(), files.places());
        let mut openers = files.openers().of_menu([item.kind]);
        // A folder's path is its own key; what has none gets no such line.
        let path = || [(item.key.to_string(), item.is_folder())];
        keep_offered(&mut openers, path, files.places().home());
        let chosen = [Arc::clone(item)];
        make(&Around {
            chosen: &chosen,
            openers: &openers,
            favorites: &files.settings().get().sidebar.favorites,
            ..Around::new(files.places(), &at, &view)
        })
    }

    /// The menu of the file at `path`.
    pub(super) fn file_menu(&self, path: &str) -> dukui::menu::Menu<SuperCommand> {
        let Some((item, is_recent)) = self.file(path) else {
            return dukui::menu::Menu::untitled(|_| {});
        };
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "the method alone is not for an Around of any lifetime"
        )]
        let made = self.around(&item, is_recent, |around| around.in_super_menu());
        let made = self.files.get().settings().edited(made);
        let (row, below) = menus::desktop::of_files(&made, &|does| found_act(does, &item));
        let desk = self.desk.get();
        dukui::menu::Menu::untitled(|menu| {
            if !row.is_empty() {
                menu.push(menu::icon_row(row.into_iter().map(SuperCommand::Act)));
            }
            lines::fill(menu, &desk, below, SuperCommand::Act);
        })
    }

    /// What can be done with `item` where it shows large.
    pub(super) fn large_acts(&self, item: &Arc<File>) -> Vec<Line> {
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "the method alone is not for an Around of any lifetime"
        )]
        let menu = self.around(item, false, |around| around.in_super_menu());
        let line = |does: &Does| menu.lines().find(|line| line.does == *does);
        let act = |line| menus::desktop::of_file(line, &|does| found_act(does, item));
        LARGE.iter().filter_map(line).map(act).filter(|line| !line.dimmed).collect()
    }

    /// Has the small picture made of `item`, which shows large.
    pub(super) fn show_picture(&self, item: &File, cx: &mut Cx<SuperMenu>) {
        let folder = split(&item.key).map_or("/", |(folder, _)| folder);
        let wanted = Wanted::of(item, folder, Side::Large.points(), false);
        // A folder that each home has shows by its icon which one it is.
        let is_place = self.files.get().places().place_in(folder, &item.name).is_some();
        let wanted = wanted.filter(|_| !(item.is_folder() && is_place));
        let shows = DesktopFilesCommand::Shows(Shower::SuperMenu, Vec::from_iter(wanted));
        cx.send(&self.files, shows);
    }

    /// Counts what the folder `item` holds, for as long as it shows large.
    pub(super) fn count(&self, item: &File, cx: &mut Cx<SuperMenu>) {
        if !item.is_folder() || self.inside.as_ref().is_some_and(|(path, _)| *path == *item.key) {
            return;
        }
        let path = item.key.to_string();
        cx.stream(list::inside(vec![path.clone()]), move |inside: Inside| {
            SuperCommand::Counted(path.clone(), inside)
        })
        .replacing("inside");
    }

    /// Opens the file or folder at `path` as Atlas does.
    pub(super) fn open_file(&self, path: &str, cx: &mut Cx<SuperMenu>) {
        let Some((item, _)) = self.file(path) else { return };
        let paths = vec![path.to_owned()];
        if item.is_folder() {
            acts::act(Opens::Folder(path.into()).into(), self.screen, &self.desk, cx);
        } else if item.kind == Kind::BrokenLink {
            self.have_atlas(&Does::Open, &paths, cx);
        } else {
            self.work(WorkCommand::Open(paths, None), cx);
        }
    }

    pub(super) fn work(&self, work: WorkCommand, cx: &mut Cx<SuperMenu>) {
        cx.send(&self.desk, DeskCommand::Work(work));
    }

    /// Has Atlas do `does` with what is at `paths`.
    fn have_atlas(&self, does: &Does, paths: &[String], cx: &mut Cx<SuperMenu>) {
        if let Some(atlas) = WorkCommand::atlas(does, paths) {
            self.work(atlas, cx);
        }
    }

    /// Does `does` with the file at `path`. The menu stays for what changes
    /// only what it shows.
    pub(super) fn do_with_file(&mut self, does: Does, path: String, cx: &mut Cx<SuperMenu>) {
        let paths = vec![path.clone()];
        match does {
            Does::Open => self.open_file(&path, cx),
            Does::OpenWith(app) => self.work(WorkCommand::Open(paths, Some(With::of(&app))), cx),
            Does::OpenInTerminal => {
                let is_folder = self.file(&path).is_some_and(|(item, _)| item.is_folder());
                let above = split(&path).map_or("/", |(above, _)| above);
                let folder = if is_folder { &path } else { above };
                acts::act(Action::Terminal(folder.into()), self.screen, &self.desk, cx);
            }
            Does::Cut | Does::Copy => {
                let cut = does == Does::Cut;
                cx.copy(on_clipboard(&paths, cut));
                let cut = if cut { paths } else { Vec::new() };
                cx.send(&self.files, DesktopFilesCommand::Cut(cut));
                cx.announce(t!("copied"));
            }
            Does::CopyPath => {
                cx.copy(ClipboardData::text(path));
                cx.announce(t!("copied"));
            }
            Does::Wallpaper => self.work(WorkCommand::Wallpaper(path), cx),
            Does::AddFavorite => {
                cx.send(&self.files, DesktopFilesCommand::Pin(paths));
                return;
            }
            Does::TakeOffList => return self.work(WorkCommand::Forget(Some(path)), cx),
            Does::Trash if !self.files.get().settings().get().ask_trash => {
                return self.trash(&path, cx);
            }
            Does::EditMenu => {
                acts::act(Action::Settings("atlas".into()), self.screen, &self.desk, cx);
            }
            does => self.have_atlas(&does, &paths, cx),
        }
        self.close(cx);
    }

    /// Takes the file at `path` to the Trash. It stays in the list until it
    /// is there.
    fn trash(&mut self, path: &str, cx: &mut Cx<SuperMenu>) {
        let Some((item, _)) = self.file(path) else { return };
        let items = vec![item.planned("/", None)];
        let doing = Doing::of(&Act::Trash, &items);
        let told = self.files.get().docd().act(Act::Trash, items);
        let path = path.to_owned();
        cx.stream(told, move |step| SuperCommand::Trashed(path.clone(), doing.clone(), step));
    }

    /// docd told something of the way of the file at `path` to the Trash.
    pub(super) fn trashed(
        &mut self,
        path: &str,
        doing: &Doing,
        step: Step,
        cx: &mut Cx<SuperMenu>,
    ) {
        let files = self.files.get();
        let places = files.places();
        match step {
            Step::Ended(end) => {
                let said = words::ended(doing, &end, places);
                drop(files);
                if end.left.is_empty() {
                    self.found.take_out(path);
                    self.look(cx);
                }
                let note = cx.show_note(said).stays(UNDO_FOR);
                if let Some(act) = end.act {
                    note.command(SuperCommand::TakeBack(act));
                }
            }
            // Somebody who closed the prompt needs no word of it.
            Step::Refused(failure) if failure.is_canceled() => {}
            Step::Refused(failure) => self.refuse(words::refused(&failure, places), cx),
            Step::Lost => self.refuse(words::lost(), cx),
            // The Trash asks nothing, and a long way there shows in the
            // desktop's own notice.
            Step::Job(_) | Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => {}
        }
    }

    /// Undoes the act with the number `act`.
    pub(super) fn take_back(&mut self, act: u64, cx: &mut Cx<SuperMenu>) {
        cx.stream(self.files.get().docd().undo(act), SuperCommand::TookBack);
    }

    /// docd told something of what is undone. What came back is found again.
    pub(super) fn took_back(&mut self, step: Step, cx: &mut Cx<SuperMenu>) {
        match step {
            Step::Ended(_) => {
                let typed = self.menu.query().to_owned();
                self.look_for_files(&typed, cx);
            }
            Step::Refused(failure) if !failure.is_canceled() => {
                let why = words::refused(&failure, self.files.get().places());
                self.refuse(why, cx);
            }
            Step::Lost => self.refuse(words::lost(), cx),
            _ => {}
        }
    }

    fn refuse(&self, why: Text, cx: &mut Cx<SuperMenu>) {
        cx.send(&self.desk, DeskCommand::Done(Err(why)));
    }

    /// The name of `item` as the settings have names shown.
    pub(super) fn file_name(&self, item: &File) -> Text {
        Text::data(&self.files.get().name_of(item))
    }

    /// The icon of `item`, by its name in the system's set.
    pub(super) fn file_icon(&self, item: &File) -> &'static str {
        if item.is_folder() { self.files.get().places().icon(&item.key) } else { kinds::icon(item) }
    }

    /// Where `item` is, from the home folder down.
    fn way(&self, item: &File) -> Text {
        let files = self.files.get();
        let places = files.places();
        let Some((folder, _)) = split(&item.key) else { return Text::data("") };
        // Whose home it is goes without saying.
        let is_beside = |step: &file_kit::places::Step| !matches!(&step.to, Where::Folder(path) if path == places.home());
        let steps = places.steps(folder).into_iter().filter(is_beside).map(|step| step.words);
        let way = steps.reduce(|above, below| t!("way", above = above, below = below));
        way.unwrap_or_else(|| places.words_in_list(folder))
    }

    /// What stands under the name of `item` in the list: why it was found
    /// if its name does not say so, and else where it is. The best match says
    /// what it is too.
    pub(super) fn file_line(&self, item: &File, is_best: bool) -> Text {
        if let Some(words) = self.found.words_inside(item) {
            return t!("has-inside", words = Text::data(&words));
        }
        if is_best {
            let folder = split(&item.key).map_or("/", |(folder, _)| folder);
            let folder = self.files.get().places().words_in_list(folder);
            return t!("kind-in", kind = item.kind.words(), folder = folder);
        }
        self.way(item)
    }

    /// What is said of `item` where it shows large: what it is with how
    /// large it is, and when it was changed.
    pub(super) fn file_facts(&self, item: &File) -> Vec<Text> {
        let counted = self.inside.as_ref().filter(|(path, inside)| {
            // A count that goes on would say what is not so.
            *path == *item.key && inside.whole
        });
        let kind = item.kind.words();
        let first = match (item.size(), counted) {
            (_, Some((_, inside))) => {
                let count = inside.files + inside.folders;
                let size = format::file_size(inside.bytes);
                t!("folder-holds", kind = kind, count = count, size = size)
            }
            (Some(size), None) if !item.is_folder() => {
                t!("file-of-size", kind = kind, size = format::file_size(size))
            }
            _ => kind,
        };
        let changed = item.facts.as_ref().map(|facts| {
            let when = format::when(names::instant(facts.modified), self.now);
            t!("changed-when", when = when)
        });
        [first].into_iter().chain(changed).collect()
    }
}

/// What a line of the menu of `item` asks.
fn found_act(does: Does, item: &File) -> Action {
    Action::Found(does, item.key.to_string())
}
