// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is around when a menu opens, and what each line says and allows
//! there.

use std::sync::Arc;

use dukui::{Text, t};
use file_work::ask::Doing;
use file_work::is_in;
use file_work::network::{Computer, Place, State};
use file_work::phones::Phone;
use file_work::places::{Keeper, closed, in_the_way, is_app, names_apart};
use file_work::plan::{Act, Item as Planned, Rights};
use file_work::shared::Off;
use launchers::openers::{Opener, app_of};
use settings_file::files::Look;

use super::templates::Template;
use super::{Does, Line, Part, Ticked, groups_words, look_words, plain_words};
use crate::drives::Drive;
use crate::kinds;
use crate::list::{Item, What};
use crate::opening::is_line;
use crate::paste::Pasting;
use crate::places::{NETWORK, PHONES, Places, Where, computer_of, has_trash};
use crate::settings::{Favorite, PLACES_MOST};
use crate::views::View;
use crate::work::words;

/// Of how many files that were found is asked who looks after them.
const KEEPERS_ASKED: usize = 500;

/// A folder that files can be sent to from a menu: a drive, a favorite, one
/// of the folders used last.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    /// Its path.
    pub path: String,
    /// Its words.
    pub words: Text,
}

/// What is around when a menu opens.
#[derive(Clone, Debug)]
pub struct Around<'a> {
    /// The names of the folders.
    pub places: &'a Places,
    /// Where the window is.
    pub at: &'a Where,
    /// How the folder is shown.
    pub view: &'a View,
    /// The rows that are chosen, or the one that was pressed.
    pub chosen: &'a [Arc<Item>],
    /// The drive that is chosen in Computer, or was pressed there or in the
    /// sidebar.
    pub drive: Option<&'a Drive>,
    /// The phone or camera that is chosen in Computer, was pressed there or
    /// in the sidebar, or has the folder shown.
    pub phone: Option<&'a Phone>,
    /// Whether files are being copied from that one, or to it.
    pub phone_works: bool,
    /// The place on another computer that is chosen in Network, or was
    /// pressed there or in the sidebar.
    pub place: Option<&'a Place>,
    /// The other computer that is chosen in Network, or was pressed there.
    pub computer: Option<&'a Computer>,
    /// What the person's managers keep them from.
    pub off: &'a [Off],
    /// How many rows there are.
    pub rows: usize,
    /// The apps that open what is chosen, the one that does so by itself
    /// first, and the lines that apps add for it, as
    /// [`Table::of_menu`](crate::opening::Table::of_menu) has them.
    pub openers: &'a [Opener],
    /// What can be pasted.
    pub pasting: Pasting,
    /// What Undo undoes and Redo does again, as docd tells it.
    pub undo: Option<&'a Doing>,
    /// What Redo does again.
    pub redo: Option<&'a Doing>,
    /// Whether hidden files are shown.
    pub hidden: bool,
    /// Whether two folders are side by side.
    pub two_sides: bool,
    /// Whether the sidebar shows.
    pub sidebar: bool,
    /// Whether the pane with details shows.
    pub details: bool,
    /// Whether the pane with what is in a file shows.
    pub preview: bool,
    /// Whether the row of recent files shows above the home folder.
    pub recent_row: bool,
    /// Whether the folder shows what uses the space in it.
    pub by_size: bool,
    /// Whether the tab the menu is of is pinned.
    pub pinned: bool,
    /// Whether that tab is the only one.
    pub alone: bool,
    /// Whether a tab was closed that can be opened again.
    pub closed_tabs: bool,
    /// The favorites.
    pub favorites: &'a [Favorite],
    /// Where Copy to and Move to offer to go.
    pub goals: &'a [Goal],
    /// The templates of New.
    pub templates: &'a [Template],
}

impl<'a> Around<'a> {
    /// A window at `at` that shows its folder as `view`, with nothing else
    /// around.
    #[must_use]
    pub fn new(places: &'a Places, at: &'a Where, view: &'a View) -> Around<'a> {
        Around {
            places,
            at,
            view,
            chosen: &[],
            drive: None,
            phone: None,
            phone_works: false,
            place: None,
            computer: None,
            off: &[],
            rows: 0,
            openers: &[],
            pasting: Pasting::Nothing,
            undo: None,
            redo: None,
            hidden: false,
            two_sides: false,
            sidebar: true,
            details: true,
            preview: false,
            recent_row: false,
            by_size: false,
            pinned: false,
            alone: false,
            closed_tabs: false,
            favorites: &[],
            goals: &[],
            templates: &[],
        }
    }

    /// The path of the folder shown, if it is one the person may work in.
    #[must_use]
    pub fn folder(&self) -> Option<&'a str> {
        match self.at {
            Where::Folder(path) => Some(path),
            _ => None,
        }
    }

    /// The paths of what is chosen.
    pub(super) fn paths(&self) -> impl Iterator<Item = String> + '_ {
        // A row of what is no folder is known by its whole path.
        let folder = self.at.path().unwrap_or("/");
        self.chosen.iter().map(move |item| item.path(folder))
    }

    /// Whether what is deleted here goes to the Trash.
    fn has_trash(&self) -> bool {
        self.folder().is_none_or(has_trash)
    }

    /// Whether the one thing that is chosen is an installed app.
    #[must_use]
    pub fn is_app(&self) -> bool {
        let [item] = self.chosen else { return false };
        if !(self.at.gathers() || matches!(self.at, Where::Folder(_))) || !item.is_folder() {
            return false;
        }
        self.paths().next().is_some_and(|path| is_app(&path, self.places.home()))
    }

    /// Whether what is chosen is a favorite, for one thing.
    pub(super) fn is_favorite(&self) -> bool {
        let Some(path) = self.paths().next() else { return false };
        self.favorites.iter().any(|favorite| favorite.path == path)
    }

    /// The line that does `does`, as it stands here.
    #[must_use]
    pub fn line(&self, does: Does) -> Line {
        Line {
            words: self.words(&does),
            app: self.app(&does),
            icon: self.icon(&does),
            ticked: self.ticked(&does),
            refusal: self.refusal(&does),
            does,
        }
    }

    pub(super) fn part(&self, does: Does) -> Part {
        Part::Line(self.line(does))
    }

    /// The app that added the line that does `does`.
    fn app(&self, does: &Does) -> Option<Text> {
        let Does::OpenWith(launcher) = does else { return None };
        self.opener(launcher).and_then(app_of).map(Text::data)
    }

    fn ticked(&self, does: &Does) -> Option<Ticked> {
        let order = self.view.order;
        Some(match does {
            Does::Look(look) => Ticked::Dot(self.view.look == *look),
            Does::Sort(column) => Ticked::Dot(order.by == *column),
            Does::Down(down) => Ticked::Dot(order.down == *down),
            Does::Group(groups) => Ticked::Dot(order.groups == *groups),
            Does::ShowColumn(column) => Ticked::Tick(self.view.columns.contains(column)),
            Does::ShowHidden => Ticked::Tick(self.hidden),
            Does::TwoSides => Ticked::Tick(self.two_sides),
            Does::Sidebar => Ticked::Tick(self.sidebar),
            Does::Details => Ticked::Tick(self.details),
            Does::PreviewPane => Ticked::Tick(self.preview),
            Does::RecentRow => Ticked::Tick(self.recent_row),
            Does::OpenWith(app) if !is_line(app) => Ticked::Dot(self.opener(app)?.step.is_some()),
            _ => return None,
        })
    }

    /// Why `does` cannot be done now, in words for a tip.
    #[must_use]
    pub fn refusal(&self, does: &Does) -> Option<Text> {
        match does {
            Does::PreviewPane if self.view.look == Look::Columns => {
                Some(t!("file-kit-cannot-preview-pane"))
            }
            Does::Undo if self.undo.is_none() => Some(t!("file-kit-cannot-undo")),
            Does::Redo if self.redo.is_none() => Some(t!("file-kit-cannot-redo")),
            Does::Reopen if !self.closed_tabs => Some(t!("file-kit-cannot-reopen")),
            Does::CloseOthers
            | Does::TabToWindow
            | Does::TabBeside
            | Does::TabLeft
            | Does::TabRight
                if self.alone =>
            {
                Some(t!("file-kit-cannot-alone"))
            }
            Does::RenameDrive if self.drive.is_some_and(Drive::is_read_only) => {
                self.drive.and_then(Drive::note)
            }
            Does::Connect if self.off.contains(&Off::Connecting) => {
                Some(t!("file-kit-cannot-managers"))
            }
            Does::Disconnect if self.place.is_some_and(|place| place.state != State::Connected) => {
                Some(t!("file-kit-cannot-not-connected"))
            }
            // A phone does one thing at a time.
            Does::Disconnect | Does::Rename if self.phone_works => {
                Some(t!("file-kit-cannot-phone-works"))
            }
            Does::SelectAll | Does::SelectOthers | Does::SelectByName if self.rows == 0 => {
                Some(t!("file-kit-cannot-choose"))
            }
            Does::SelectKind if self.chosen.is_empty() => Some(t!("file-kit-cannot-with-nothing")),
            Does::EmptyTrash if *self.at == Where::Trash && self.rows == 0 => {
                Some(t!("file-kit-cannot-empty"))
            }
            Does::ClearList if self.rows == 0 => Some(t!("file-kit-cannot-clear")),
            Does::PasteLink if self.pasting != Pasting::Files => {
                Some(t!("file-kit-cannot-paste-link"))
            }
            Does::Paste | Does::PasteInto if self.pasting == Pasting::Nothing => {
                Some(t!("file-kit-cannot-paste"))
            }
            Does::Paste | Does::PasteLink | Does::NewFolder | Does::NewFrom(_) => self.shut_here(),
            Does::PasteInto => self.paths().next().and_then(|path| self.shut(&path)),
            Does::Share | Does::ShareWithPeople | Does::ShareOnNetwork => {
                self.refusal_to_share(does)
            }
            _ => self.refusal_for_chosen(does),
        }
    }

    /// Why the folder that is chosen, or the one shown, cannot be shared.
    fn refusal_to_share(&self, does: &Does) -> Option<Text> {
        let path = match (self.at, self.chosen) {
            (Where::Administrator(_), _) => return Some(t!("file-kit-cannot-looking")),
            (Where::Earlier(_), _) => return Some(t!("file-kit-cannot-in-the-past")),
            (Where::Trash, _) => return Some(t!("file-kit-cannot-here")),
            (Where::Folder(path), []) => path.clone(),
            (_, [item]) if item.is_folder() => self.paths().next()?,
            _ => return Some(t!("file-kit-cannot-share")),
        };
        if [NETWORK, PHONES].iter().any(|elsewhere| is_in(&path, elsewhere)) {
            return Some(t!("file-kit-cannot-share-elsewhere"));
        }
        if *does == Does::ShareWithPeople && self.off.contains(&Off::Sharing) {
            return Some(t!("file-kit-cannot-managers"));
        }
        let all = Act::Rights(Rights { inside: true, ..Rights::default() });
        in_the_way(&all, &Planned::new(path), self.places.home()).map(words::kept)
    }

    /// The part of [`Around::refusal`] for what is done with files.
    fn refusal_for_chosen(&self, does: &Does) -> Option<Text> {
        let act = match does {
            Does::Cut | Does::MoveTo | Does::MoveInto(_) | Does::MoveBeside | Does::Trash => {
                Act::Move
            }
            Does::NewFolderWithThese => Act::Move,
            Does::DeleteForGood => Act::Delete,
            Does::Rename => Act::Rename,
            Does::Copy | Does::CopyTo | Does::CopyInto(_) | Does::CopyBeside => Act::Copy,
            Does::Duplicate | Does::MakeLink | Does::UseAsTemplate => Act::Copy,
            Does::PutOnDesktop => Act::Copy,
            Does::ExtractHere | Does::ExtractTo | Does::Compress => Act::Copy,
            Does::PutBack | Does::PutBackTo => Act::PutBack,
            Does::CopyPath
            | Does::Open
            | Does::Preview
            | Does::OpenWith(_)
            | Does::OpenWithOther
            | Does::OpenItsFolder
            | Does::TakeOffList => Act::Look,
            _ => return None,
        };
        if self.chosen.is_empty() {
            return Some(t!("file-kit-cannot-with-nothing"));
        }
        if *does == Does::OpenItsFolder && self.chosen.len() > 1 {
            return Some(t!("file-kit-cannot-with-several"));
        }
        // An archive goes beside what is in it, and holds each name once.
        if matches!(does, Does::Rename | Does::Compress) && !self.are_in_one_folder() {
            return Some(t!("file-kit-cannot-in-several-folders"));
        }
        match self.at {
            Where::Administrator(_) if act != Act::Look => {
                return Some(t!("file-kit-cannot-looking"));
            }
            Where::Earlier(_) => return self.refusal_in_the_past(does, &act),
            _ => {}
        }
        // The question whether to uninstall it comes instead.
        if matches!(does, Does::Trash | Does::DeleteForGood) && self.is_app() {
            return None;
        }
        // What is in the Trash has a place of docd's own, which knows each
        // file by its name there.
        if *self.at == Where::Trash {
            let changes = matches!(
                does,
                Does::Rename
                    | Does::Duplicate
                    | Does::MakeLink
                    | Does::PutOnDesktop
                    | Does::ExtractHere
                    | Does::Compress
                    | Does::NewFolderWithThese
            );
            return changes.then(|| t!("file-kit-cannot-in-the-trash"));
        }
        let beside = match does {
            // Each goes beside its own file, wherever that was found.
            Does::Duplicate | Does::MakeLink | Does::ExtractHere | Does::Compress => {
                !self.at.gathers()
            }
            _ => *does == Does::NewFolderWithThese,
        };
        if beside && let Some(why) = self.shut_here() {
            return Some(why);
        }
        self.keeper_of_chosen(&act).map(words::kept)
    }

    /// Why `does`, which is `act`, cannot be done with files as they were:
    /// they can be looked at, and copied to somewhere else.
    fn refusal_in_the_past(&self, does: &Does, act: &Act) -> Option<Text> {
        // A link would lead to what the past has, so it is refused like what
        // goes beside its file.
        let is_put_beside = matches!(
            does,
            Does::Duplicate
                | Does::MakeLink
                | Does::PutOnDesktop
                | Does::ExtractHere
                | Does::Compress
        );
        let may_be = matches!(act, Act::Look | Act::Copy | Act::PutBack) && !is_put_beside;
        if may_be { None } else { self.shut_here() }
    }

    /// Whether what is chosen is in one folder: what was found may not be.
    fn are_in_one_folder(&self) -> bool {
        let mut folders =
            self.chosen.iter().map(|item| file_work::split(&item.key).map(|its| its.0));
        let first = folders.next();
        !self.at.gathers() || folders.all(|folder| Some(folder) == first)
    }

    /// Whose place stands in the way of doing `act` with what is chosen.
    ///
    /// The command bar asks this for each of its buttons, with a hundred
    /// thousand files chosen too. What is in one folder is all one keeper's
    /// or nobody's, but for a few names: so a single file tells.
    fn keeper_of_chosen(&self, act: &Act) -> Option<Keeper> {
        let home = self.places.home();
        if self.at.gathers() {
            // These lie anywhere. Of very many the first tell, and docd says
            // which of the others it left out.
            let paths = self.paths().take(KEEPERS_ASKED);
            return paths.map(Planned::new).find_map(|item| in_the_way(act, &item, home));
        }
        let folder = self.folder()?;
        let apart = names_apart(folder, home);
        let is_apart = |item: &&Arc<Item>| apart.contains(&&*item.name);
        let item = self.chosen.iter().find(is_apart).or(self.chosen.first())?;
        in_the_way(act, &Planned::new(item.path(folder)), home)
    }

    /// Why nothing can be put into the folder shown.
    fn shut_here(&self) -> Option<Text> {
        match self.at {
            Where::Folder(path) => self.shut(path),
            Where::Administrator(_) => Some(t!("file-kit-cannot-looking")),
            Where::Earlier(_) => Some(t!("file-kit-cannot-in-the-past")),
            Where::Computer
            | Where::Trash
            | Where::Recent
            | Where::Shared
            | Where::Network
            | Where::Search(_)
            | Where::Photos(_) => Some(t!("file-kit-cannot-here")),
        }
    }

    fn shut(&self, folder: &str) -> Option<Text> {
        if computer_of(folder).is_some() {
            // It holds what the computer shares, and nothing else.
            return Some(t!("file-kit-cannot-here"));
        }
        closed(folder, self.places.home()).map(words::kept)
    }

    /// The words of the line that does `does`.
    fn words(&self, does: &Does) -> Text {
        // A menu of the sidebar is of one thing, whatever is chosen.
        let count = self.chosen.len().max(1);
        match does {
            Does::Undo => self.undo.map_or_else(|| t!("file-kit-line-undo"), words::undo),
            Does::Redo => self.redo.map_or_else(|| t!("file-kit-line-redo"), words::redo),
            Does::PutBack if matches!(self.at, Where::Earlier(_)) => {
                t!("file-kit-line-put-this-back", count = count)
            }
            Does::PinTab if self.pinned => t!("file-kit-line-unpin-tab"),
            Does::PinTab => t!("file-kit-line-pin-tab"),
            Does::Rename => t!("file-kit-line-rename", count = count),
            Does::CopyPath => t!("file-kit-line-copy-path", count = count),
            Does::Trash if !self.has_trash() => t!("file-kit-line-delete"),
            Does::CopyInto(path) | Does::MoveInto(path) => self.goal(path),
            Does::Go(path) => self.places.words(path),
            Does::OpenWith(app) => {
                Text::data(self.opener(app).map_or(app.as_str(), |opener| &opener.name))
            }
            Does::NewFrom(path) => self.template(path),
            Does::Look(look) => look_words(*look),
            Does::Sort(column) | Does::ShowColumn(column) => column.words(),
            Does::Down(false) => t!("file-kit-line-first-to-last"),
            Does::Down(true) => t!("file-kit-line-last-to-first"),
            Does::Group(groups) => groups_words(*groups),
            _ => plain_words(does),
        }
    }

    /// A new file has the icon of its kind, one of the person's own templates
    /// that of templates.
    fn icon(&self, does: &Does) -> Option<&'static str> {
        if *does == Does::Trash && !self.has_trash() {
            return Does::DeleteForGood.icon();
        }
        let Does::NewFrom(path) = does else { return does.icon() };
        let template = self.templates.iter().find(|template| template.path == *path);
        template.filter(|template| template.is_systems()).map_or(does.icon(), |template| {
            Some(kinds::of(&template.name, What::File, None).icon())
        })
    }

    /// The words of the folder `path` as a goal of Copy to and Move to.
    fn goal(&self, path: &str) -> Text {
        let goal = self.goals.iter().find(|goal| goal.path == path);
        goal.map_or_else(|| self.places.words(path), |goal| goal.words.clone())
    }

    fn opener(&self, launcher: &str) -> Option<&Opener> {
        self.openers.iter().find(|opener| opener.launcher == launcher)
    }

    fn template(&self, path: &str) -> Text {
        let template = self.templates.iter().find(|template| template.path == path);
        template.map_or_else(|| t!("file-kit-line-new-file"), Template::words)
    }

    /// Whether one more favorite fits into the sidebar.
    pub(super) fn has_room_for_favorite(&self) -> bool {
        self.favorites.len() < PLACES_MOST
    }
}
