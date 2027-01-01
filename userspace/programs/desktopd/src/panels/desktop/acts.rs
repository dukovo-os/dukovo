// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does with the icons: with a key, a press or a line of a
//! menu.
//!
//! What needs a sheet or a question about files is Atlas's: it is started with
//! a link that says what to do ([`file_kit::asked`]).

use std::path::PathBuf;
use std::sync::Arc;

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use file_kit::archives;
use file_kit::drives::Drive;
use file_kit::kinds::Kind;
use file_kit::list::Item;
use file_kit::menus::{Does, Template, made_templates_folder};
use file_kit::names::{self, Name};
use file_kit::paste::{self, Came, Paste, on_clipboard};
use file_kit::places::Where;
use file_kit::work::{Asked, Then};
use file_work::apps::With;
use file_work::join;
use file_work::plan::{Act, Item as Planned};

use super::{Desktop, DesktopCommand, add};
use crate::desk::{DeskCommand, DesktopCommand as Desked, WorkCommand};
use crate::desktop_files::DesktopFilesCommand;
use crate::desktop_icons::edit::Change;
use crate::desktop_icons::{Deed, Icon, Id, Renaming, grid};
use crate::files::Opens;
use crate::menus::{self, Action, IconsAct, Line};
use crate::panels::acts;
use crate::panels::super_menu::{self, At as MenuAt};

/// How many files and folders open at once without a question, which Atlas
/// asks.
const AT_ONCE: usize = 15;

impl Desktop {
    /// Whether an administrator's list of the apps takes no change.
    pub(super) fn has_fixed_apps(&self) -> bool {
        menus::desktop::fixed(self.desk.get().settings(), "items")
    }

    /// Writes `change`: the desk has the list of the apps and the switches,
    /// and the places of everything else are with the files.
    pub(super) fn change(&self, change: Change, cx: &mut Cx<Desktop>) {
        if !change.places().is_empty() || matches!(change, Change::Order(_)) {
            cx.send(&self.files, DesktopFilesCommand::Changed(change.clone()));
        }
        if change.is_of_settings() && !self.has_fixed_apps() {
            self.send(Desked::Change(change), cx);
        }
    }

    pub(super) fn deed(&mut self, deed: Deed, cx: &mut Cx<Desktop>) {
        match deed {
            Deed::Open(ids) => self.open_icons(ids, cx),
            Deed::Rename(id) => match &id {
                // An administrator's list takes no change, so none is offered.
                Id::App(_) if self.has_fixed_apps() => {}
                Id::App(_) | Id::File(_) => self.start_name(&id, cx),
                _ => {}
            },
            Deed::Remove(ids) => self.remove(&ids, cx),
            Deed::Details(ids) => self.details(&ids, cx),
            Deed::Move(way, ids) => self.step(way, ids, cx),
            Deed::Undo if self.surface.removed().is_some() => self.bring_back(cx),
            Deed::Undo => self.undo_work(cx),
            Deed::Files(does) => self.does(does, cx),
        }
    }

    /// Opens the field for the name of `id`.
    pub(super) fn start_name(&mut self, id: &Id, cx: &mut Cx<Desktop>) {
        let name = match id {
            // Its own, with an ending that may not show under the icon.
            Id::File(name) => Some(name.to_string()),
            _ => {
                let icons = self.icons(&self.desk.get());
                icons.iter().find(|icon| icon.id() == id).map(|icon| cx.words(&icon.name))
            }
        };
        if let Some(name) = name {
            self.surface.rename(id, name);
            cx.focus(super::Part::Name);
        }
    }

    /// Keeps the name that was typed, unless something is wrong with it.
    /// Whether the field is done with.
    pub(super) fn keep_name(&mut self, cx: &mut Cx<Desktop>) -> bool {
        if self.wrong_name().is_some() {
            return false;
        }
        let Some(Renaming { id, text }) = self.surface.keep_name() else { return true };
        self.forget_made(false, cx);
        match id {
            Id::File(ref own) if *text != **own => {
                let Some(item) = self.item(own).cloned() else { return true };
                let to = join(&self.files.get().folder(), &text);
                let items = self.planned(&[item], |_| Some(to.clone()));
                self.stay(&id, cx);
                self.named = Some((Arc::clone(own), Name::from(text)));
                self.ask(&Act::Rename, items, Then::Rest, cx);
            }
            Id::App(launcher) => {
                let desk = self.desk.get();
                let own = desk.apps().get(&launcher).map(|app| app.launcher.name.clone());
                drop(desk);
                // An empty name gives the app's own back.
                let text = text.trim();
                let is_own = text.is_empty() || own.is_some_and(|own| own == text);
                self.change(Change::Rename(launcher, (!is_own).then(|| text.to_owned())), cx);
            }
            _ => {}
        }
        true
    }

    /// Has the icon of `id` keep the place where it shows, if it has none of
    /// its own yet.
    fn stay(&self, id: &Id, cx: &mut Cx<Desktop>) {
        let desk = self.desk.get();
        if self.files.get().at(id).is_none() && !Desktop::rules(&desk).arrange {
            let placed = self.placed(&desk);
            let place = placed.into_iter().find(|icon| icon.id == *id);
            drop(desk);
            self.change(
                Change::Place(place.map(|icon| (icon.id, icon.at)).into_iter().collect()),
                cx,
            );
        }
    }

    pub(super) fn bring_back(&mut self, cx: &mut Cx<Desktop>) {
        if let Some(change) = self.surface.undo() {
            self.change(change, cx);
        }
    }

    /// Opens what `ids` are.
    fn open_icons(&mut self, ids: Vec<Id>, cx: &mut Cx<Desktop>) {
        let (mut apps, mut items) = (Vec::new(), Vec::new());
        let files = self.files.get();
        let folder = files.folder();
        let mut windows = Vec::new();
        let mut window = |path: &str| windows.push(Opens::Folder(PathBuf::from(path)));
        for id in ids {
            match id {
                Id::App(launcher) => apps.push(launcher),
                Id::Home => window(files.places().home()),
                Id::Drive(device) => {
                    if let Some(path) = files.drive(&device).and_then(Drive::path) {
                        window(path);
                    }
                }
                Id::More => window(&folder),
                Id::Computer => self.open(Opens::Computer, cx),
                Id::Trash => self.open(Opens::Trash, cx),
                Id::File(name) => {
                    items.extend(self.item(&name).cloned());
                }
            }
        }
        if items.len() <= AT_ONCE {
            let is_folder = |item: &Arc<Item>| item.is_folder();
            let (folders, documents): (Vec<_>, Vec<_>) = items.into_iter().partition(is_folder);
            folders.iter().for_each(|item| window(&item.path(&folder)));
            items = documents;
        }
        drop(files);
        let paths: Vec<String> = items.iter().map(|item| item.path(&folder)).collect();
        let is_broken = |item: &Arc<Item>| item.kind == Kind::BrokenLink;
        if items.len() > AT_ONCE || items.iter().any(is_broken) {
            // Of a link that leads nowhere it says so, and of many it asks.
            self.have_atlas(&Does::Open, &paths, cx);
        } else {
            self.open_files(paths, None, cx);
        }
        for window in windows {
            self.open(window, cx);
        }
        if !apps.is_empty() {
            self.send(Desked::Open(apps), cx);
        }
    }

    /// Opens `files` with the apps that open them, or all with the app
    /// `with`.
    pub(super) fn open_files(&self, files: Vec<String>, with: Option<With>, cx: &mut Cx<Desktop>) {
        if !files.is_empty() {
            self.work(WorkCommand::Open(files, with), cx);
        }
    }

    fn work(&self, work: WorkCommand, cx: &mut Cx<Desktop>) {
        cx.send(&self.desk, DeskCommand::Work(work));
    }

    /// Has Atlas do `does` with what is at `paths`.
    pub(super) fn have_atlas(&self, does: &Does, paths: &[String], cx: &mut Cx<Desktop>) {
        if let Some(atlas) = WorkCommand::atlas(does, paths) {
            self.work(atlas, cx);
        }
    }

    /// Takes the files of `ids` to the Trash and the other icons off the
    /// desktop, which it offers to undo.
    fn remove(&mut self, ids: &[Id], cx: &mut Cx<Desktop>) {
        let files: Vec<Arc<Item>> =
            ids.iter().filter_map(|id| self.item(id.file()?).cloned()).collect();
        if !files.is_empty() {
            self.trash(&files, cx);
        }
        let (icons, taken, others, arrange) = {
            let desk = self.desk.get();
            let set = desk.icon_settings();
            let go = |id: &&Id| menus::desktop::may_go(id, desk.settings());
            let (apps, others): (Vec<Id>, Vec<Id>) =
                ids.iter().filter(go).cloned().partition(|id| id.app().is_some());
            (self.icons(&desk), Change::taken(&set.items, &apps), others, set.arrange)
        };
        let apps = taken.iter().map(|(_, item)| Id::App(item.launcher.clone()));
        let ids: Vec<Id> = apps.chain(others.iter().cloned()).collect();
        let Some(first) = icons.iter().find(|icon| ids.contains(icon.id())) else { return };
        let mut taken = taken;
        let mut kept = Vec::new();
        if !arrange {
            for (_, item) in &mut taken {
                let is_its = |icon: &&Icon| icon.id().app() == Some(&item.launcher);
                item.at = item.at.or(icons.iter().find(is_its).map(|icon| icon.placed.at));
            }
            let placed: Vec<_> = icons.iter().map(|icon| icon.placed.clone()).collect();
            kept = grid::kept(&placed, &ids);
        }
        self.surface.took(taken, others, first.rect, cx.now());
        self.change(Change::Remove(ids, kept), cx);
        cx.announce(t!("removed-said"));
    }

    fn trash(&mut self, files: &[Arc<Item>], cx: &mut Cx<Desktop>) {
        let shared = self.files.get();
        if shared.settings().get().ask_trash {
            let folder = shared.folder();
            let paths: Vec<String> = files.iter().map(|item| item.path(&folder)).collect();
            self.have_atlas(&Does::Trash, &paths, cx);
        } else {
            drop(shared);
            self.ask_about(&Act::Trash, files, cx);
        }
    }

    /// Shows what is known of what `ids` are.
    fn details(&self, ids: &[Id], cx: &mut Cx<Desktop>) {
        if let [Id::App(launcher)] = ids {
            let at = MenuAt::Details(launcher.clone());
            super_menu::open(&at, self.screen, &self.desk, cx);
            return;
        }
        let files = self.files.get();
        let path = |id: &Id| match id {
            Id::File(name) => Some(join(&files.folder(), name)),
            Id::Home => Some(files.places().home().to_owned()),
            Id::Drive(device) => files.drive(device).and_then(Drive::path).map(str::to_owned),
            Id::App(_) | Id::Computer | Id::Trash | Id::More => None,
        };
        self.have_atlas(&Does::Properties, &ids.iter().filter_map(path).collect::<Vec<_>>(), cx);
    }

    /// Does what the line `line` of the menu of the icons `ids` says, which
    /// are chosen again if others are by now. With none of them left there
    /// is nothing to do.
    pub(super) fn act_on(&mut self, ids: Vec<Id>, line: Line, cx: &mut Cx<Desktop>) {
        let icons = self.icons(&self.desk.get());
        if self.surface.chosen(&icons) != ids {
            let is_there = |id: &Id| icons.iter().any(|icon| icon.id() == id);
            let left: Vec<Id> = ids.into_iter().filter(is_there).collect();
            if left.is_empty() {
                return;
            }
            self.surface.choose(left);
        }
        self.act(line, cx);
    }

    /// Does what the line `line` of a menu says.
    pub(super) fn act(&mut self, line: Line, cx: &mut Cx<Desktop>) {
        let Some(action) = line.action else { return };
        let Action::Icons(act) = action else {
            acts::act(action, self.screen, &self.desk, cx);
            return;
        };
        match act {
            IconsAct::Open(ids) => self.deed(Deed::Open(ids), cx),
            IconsAct::Rename(id) => self.deed(Deed::Rename(id), cx),
            IconsAct::Remove(ids) => self.remove(&ids, cx),
            IconsAct::Details(ids) => self.details(&ids, cx),
            IconsAct::Files(does) => self.does(does, cx),
            IconsAct::Atlas(does, path) => self.have_atlas(&does, &[path], cx),
            IconsAct::Eject(name) => {
                cx.send(&self.desk, DeskCommand::Eject(name));
            }
            IconsAct::AddDialog => add::open(self.screen, &self.desk, cx),
            act => self.arrange(act, cx),
        }
    }

    /// Does what a line of "View" or "Sort by" says.
    fn arrange(&self, act: IconsAct, cx: &mut Cx<Desktop>) {
        // Each of these keeps the icons where they are now.
        let change = {
            let desk = self.desk.get();
            let placed = self.placed(&desk);
            match act {
                IconsAct::Arrange(true) => {
                    let apps = placed.iter().filter_map(|icon| icon.id.app());
                    Some(Change::Order(apps.map(str::to_owned).collect()))
                }
                IconsAct::Grid(true) => Some(grid::lined_up(&self.grid(&desk), &placed)),
                _ => None,
            }
        };
        if let Some(change) = change {
            self.change(change, cx);
        }
        let sorts = matches!(act, IconsAct::Sort(_));
        if let Some(command) = Desked::of(act) {
            self.send(command, cx);
        }
        if sorts {
            // The desk has the order by the time that the places are gone.
            cx.send(&self.files, DesktopFilesCommand::Changed(Change::Order(Vec::new())));
        }
    }

    /// Does what the line or the key `does` says with the files that are
    /// chosen, or in the Desktop folder.
    fn does(&mut self, does: Does, cx: &mut Cx<Desktop>) {
        let shared = self.files.get();
        let folder = shared.folder();
        let shows_files = self.folder.is_some();
        drop(shared);
        let chosen = self.chosen_files();
        let paths: Vec<String> = chosen.iter().map(|item| item.path(&folder)).collect();
        let into = |into: &str| {
            let into = into.to_owned();
            move |item: &Item| Some(join(&into, &item.name))
        };
        match does {
            Does::Undo => self.undo_work(cx),
            Does::Redo => self.redo_work(cx),
            Does::DropCopy | Does::DropMove | Does::DropLink | Does::NeverMind => {
                self.answered(&does, cx);
            }
            // With the switch off nothing here is about files.
            _ if !shows_files => {}
            Does::NewFolder => {
                self.make(&Act::MakeFolder, "", &names::new_folder(), Then::Name, cx);
            }
            Does::NewFrom(template) => {
                let shared = self.files.get();
                let found = shared.templates().iter().find(|own| own.path == template);
                let Some(name) = found.map(Template::new_name) else { return };
                drop(shared);
                self.make(&Act::MakeFile, &template, &name, Then::Name, cx);
            }
            Does::OpenTemplates => self.with_templates(DesktopCommand::OpenFolder, cx),
            Does::Paste => Paste::read(folder, false, cx, DesktopCommand::Pasted),
            Does::PasteLink => Paste::read(folder, true, cx, DesktopCommand::Pasted),
            Does::EditMenu => {
                acts::act(Action::Settings("atlas".into()), self.screen, &self.desk, cx);
            }
            _ if chosen.is_empty() => {}
            Does::Open => {
                let files = chosen.iter().map(|item| Id::File(Arc::clone(&item.key)));
                self.open_icons(files.collect(), cx);
            }
            Does::OpenWith(launcher) => self.open_files(paths, Some(With::of(&launcher)), cx),
            Does::Wallpaper => self.work(WorkCommand::Wallpaper(paths[0].clone()), cx),
            Does::OpenInTerminal => {
                let of = chosen.first().filter(|item| item.is_folder());
                let of = of.map_or(folder.clone(), |item| item.path(&folder));
                acts::act(Action::Terminal(of.into()), self.screen, &self.desk, cx);
            }
            Does::Cut | Does::Copy => {
                let cut = does == Does::Cut;
                cx.copy(on_clipboard(&paths, cut));
                self.working.clipboard_changed();
                let cut = if cut { paths } else { Vec::new() };
                cx.send(&self.files, DesktopFilesCommand::Cut(cut));
            }
            Does::PasteInto => {
                Paste::read(paths[0].clone(), false, cx, DesktopCommand::Pasted);
            }
            Does::CopyPath => {
                cx.copy(ClipboardData::text(paths.join("\n")));
                cx.show_note(paste::path_copied(paths.len()));
            }
            Does::CopyInto(goal) => {
                let items = self.planned(&chosen, into(&goal));
                self.ask(&Act::Copy, items, Then::Rest, cx);
            }
            Does::MoveInto(goal) => {
                let items = self.planned(&chosen, into(&goal));
                self.ask(&Act::Move, items, Then::Rest, cx);
            }
            Does::ExtractHere => {
                let (act, items) = archives::unpacking(&paths, None);
                self.ask(&act, items, Then::Rest, cx);
            }
            Does::Duplicate => {
                let items = self.planned(&chosen, into(&folder));
                self.ask(&Act::Copy, free(items), Then::Rest, cx);
            }
            Does::MakeLink => {
                let name = |item: &Item| cx.words(&names::link_to(&item.name));
                let items = self.planned(&chosen, |item| Some(join(&folder, &name(item))));
                self.ask(&Act::Link, free(items), Then::Rest, cx);
            }
            Does::NewFolderWithThese => {
                let these = Then::Fill(self.planned(&chosen, |_| None));
                self.make(&Act::MakeFolder, "", &names::new_folder(), these, cx);
            }
            Does::UseAsTemplate => {
                self.with_templates(|folder| DesktopCommand::CopyTo(paths, folder), cx);
            }
            Does::Rename if chosen.len() == 1 => {
                self.start_name(&Id::File(Arc::clone(&chosen[0].key)), cx);
            }
            Does::Trash => self.trash(&chosen, cx),
            // What needs a sheet or a question, which Atlas has.
            does => self.have_atlas(&does, &paths, cx),
        }
    }

    /// Makes something in the Desktop folder, as what is at `from` is, with
    /// the first free name after `name`.
    fn make(&mut self, act: &Act, from: &str, name: &Text, then: Then, cx: &mut Cx<Desktop>) {
        let to = join(&self.files.get().folder(), &cx.words(name));
        self.ask(act, free(vec![Planned::going(from, to)]), then, cx);
    }

    /// Makes the folder with the person's templates, unless they have one,
    /// and goes on with what `then` makes of its path.
    fn with_templates(
        &self,
        then: impl FnOnce(String) -> DesktopCommand + 'static,
        cx: &mut Cx<Desktop>,
    ) {
        let places = self.files.get().places().clone();
        cx.spawn_blocking(move || made_templates_folder(&places), then);
    }

    /// What the clipboard holds is here.
    pub(super) fn pasted(&mut self, came: Came, cx: &mut Cx<Desktop>) {
        let paste = match came {
            // It is on its way already.
            Came::Files(paste) if paste.cut && self.working.moves_cut() => return,
            Came::Files(paste) => paste.taken(),
            Came::Content(content) => {
                content.draft(cx, DesktopCommand::Pasted);
                return;
            }
            Came::Draft { into, name, draft } => {
                self.make_of(&into, &name, draft, cx);
                return;
            }
            Came::Nothing => {
                cx.show_note(paste::nothing());
                return;
            }
            Came::NotKept(why) => {
                cx.show_note(paste::not_kept(why));
                return;
            }
        };
        self.bring(&paste, cx);
    }

    /// Copies, moves or links files into a folder. Gives the number of the
    /// work.
    pub(super) fn bring(&mut self, paste: &Paste, cx: &mut Cx<Desktop>) -> Option<u64> {
        let items = paste.items();
        if items.is_empty() {
            return None;
        }
        let place = Where::Folder(self.files.get().folder());
        let asked = Asked::new(&paste.act, &items, place).of_cut(paste.cut);
        Some(self.ask_for(&paste.act, asked, items, cx))
    }

    /// Copies the files at `paths` into `folder`.
    pub(super) fn copy_to(&mut self, paths: Vec<String>, folder: String, cx: &mut Cx<Desktop>) {
        self.bring(&Paste { into: folder, act: Act::Copy, paths, cut: false, own: false }, cx);
    }
}

/// `items`, each to have a name of its own where it goes, with nothing asked.
fn free(items: Vec<Planned>) -> Vec<Planned> {
    items.into_iter().map(|item| Planned { free: true, ..item }).collect()
}
