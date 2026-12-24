// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page with what a file was before: each version that differs from the
//! next, to look at, to copy elsewhere or to put back.

use std::sync::Arc;

use dukui::prelude::*;
use dukui::style::Token;
use dukui::{FileRef, FolderRequest, SelectionChange, icon};
use file_kit::earlier::{self, Back, Past, Version, Was};
use file_kit::kinds::Kind;
use file_kit::list::{self, Item};
use file_kit::names;
use file_kit::paste::path_of;
use file_kit::work::words;
use file_work::ask::Doing;
use file_work::plan::{Act, Item as Planned};
use file_work::{join, split};

use super::parts::boxed;
use super::work::After;
use super::{Properties, PropertiesCommand, PropertiesPage};
use crate::look::{Inset, sized, toned};
use crate::preview::Preview;
use crate::programs;

/// How high a row is, how large its icon and how far it is from both ends,
/// in points.
const ROW: f64 = 35.0;
const ICON: f64 = 20.0;
const SIDE: f64 = 13.0;

/// What is known of the versions of the file.
#[derive(Debug, Default)]
pub(super) struct Versions {
    /// What was read, or why nothing could be; none before that.
    found: Option<Result<Past<Version>, Text>>,
    /// The row that is chosen, by its path.
    chosen: Selection<String>,
}

impl Versions {
    fn rows(&self) -> &[Version] {
        match &self.found {
            Some(Ok(past)) => &past.rows,
            _ => &[],
        }
    }

    /// The version that is chosen; none while that is the file as it is.
    fn chosen(&self) -> Option<&Version> {
        let path = self.chosen.first()?;
        self.rows().iter().find(|version| version.was.path() == *path)
    }
}

impl Properties {
    /// Whether the file can have earlier versions: a folder is looked at as
    /// a whole, in its window.
    pub(super) fn has_versions(&self) -> bool {
        self.page == PropertiesPage::Earlier
            || self
                .one()
                .is_some_and(|thing| !thing.seen.folder && thing.kind != Kind::LinkToFolder)
    }

    /// Reads the versions while they show.
    pub(super) fn read_versions(&self, cx: &mut Cx<Properties>) {
        let Some(path) = self.one().map(|thing| thing.path.clone()) else { return };
        if self.page == PropertiesPage::Earlier {
            let read = move || earlier::versions(&path).map_err(|error| words::error(&error));
            cx.spawn_blocking(read, PropertiesCommand::Versions).latest("versions");
        }
    }

    /// `found` are the versions. The one that was chosen stays so while it
    /// is there; at first it is the latest.
    pub(super) fn take_versions(&mut self, found: Result<Past<Version>, Text>) {
        let is_first = self.versions.found.is_none();
        self.versions.found = Some(found);
        if self.versions.chosen().is_none() {
            let latest = self.versions.rows().first().filter(|_| is_first);
            let path = latest.map(|version| version.was.path().to_owned());
            let path = path.or_else(|| self.one().map(|thing| thing.path.clone()));
            self.versions.chosen.select_keys(path);
        }
    }

    pub(super) fn pick_version(&mut self, change: SelectionChange<String>) {
        self.versions.chosen.apply(change);
    }

    /// The page.
    pub(super) fn earlier_page(&self) -> Element<PropertiesCommand> {
        let past = match &self.versions.found {
            None => return Element::empty(),
            Some(Err(why)) => {
                let why = why.clone();
                return status_page("dialog-warning", t!("atlas-properties-no-versions"))
                    .description(why)
                    .into_element();
            }
            Some(Ok(past)) => past,
        };
        if past.rows.is_empty() {
            let page = status_page("clock", past.copies.words(false));
            return if past.copies.may_be_set() {
                page.command(PropertiesCommand::StorageSettings).into_element()
            } else {
                page.into_element()
            };
        }
        let quiet = |words| toned(words, TextStyle::body(), Token::Muted);
        let rows = past.rows.len() + 1;
        let row = |window: &Properties, path: &String| window.version_line(path);
        let name = |window: &Properties, path: &String| {
            window.version_at(path).map_or_else(crate::words::none, |(when, _)| when)
        };
        let list = list(Properties::version_paths, row)
            .row_name(name)
            .selection(&self.versions.chosen, PropertiesCommand::PickVersion)
            .single()
            .on_activate(|_: String| PropertiesCommand::PreviewVersion)
            .ruled()
            .into_element()
            .accessible_name(t!("properties-page-earlier"))
            .width(Length::Fill);
        let buttons = wrap![
            button(PropertiesCommand::PutVersionBack).primary(),
            button(PropertiesCommand::PreviewVersion),
            button(PropertiesCommand::CopyVersion),
        ];
        col![
            quiet(past.copies.words(true)),
            // As high as its rows, and it gives way before the buttons do.
            boxed(list).max_height(rows as f64 * ROW + 2.0).shrink_priority(-1),
            buttons.spacing(Space::Related),
            quiet(t!("atlas-properties-versions-undo")),
        ]
        .spacing(Space::Related)
        .width(Length::Fill)
        .height(Length::Fill)
    }

    /// The paths of the rows: of the file as it is, and of each version.
    fn version_paths(&self) -> Vec<String> {
        let now = self.one().map(|thing| thing.path.clone());
        let before = self.versions.rows().iter().map(|version| version.was.path().to_owned());
        now.into_iter().chain(before).collect()
    }

    /// When the row `path` was so, and its size.
    fn version_at(&self, path: &str) -> Option<(Text, u64)> {
        let version = self.versions.rows().iter().find(|version| version.was.path() == path);
        match version {
            Some(version) => Some((version.was.words(self.now), version.size)),
            None => {
                self.one().map(|thing| (earlier::now_words(thing.changed, self.now), thing.size()))
            }
        }
    }

    fn version_line(&self, path: &str) -> Element<PropertiesCommand> {
        let Some((when, size)) = self.version_at(path) else { return Element::empty() };
        let kind = self.one().map_or("text-x-generic", |thing| thing.kind.icon());
        let size = names::size(size, self.common.get().units());
        let line = row![
            sized(icon::decorative(kind), ICON),
            text(when).single_line().width(Length::Fill),
            toned(size, TextStyle::body(), Token::Muted),
        ];
        let line = line.spacing(SIDE).align(Align::Center).min_height(ROW);
        Inset::of(0.0, SIDE).around(line)
    }

    /// Why nothing can be put back: the file is so already.
    pub(super) fn cannot_put_version_back(&self) -> Option<Text> {
        self.versions.chosen().is_none().then(|| t!("atlas-properties-is-that-version"))
    }

    /// Puts the version that is chosen in the place of the file.
    pub(super) fn put_version_back(&self, cx: &mut Cx<Properties>) {
        let Some(was) = self.versions.chosen().map(|version| version.was.clone()) else { return };
        cx.spawn_blocking(
            move || earlier::put_back(&[was]).map_err(|error| words::error(&error)),
            PropertiesCommand::Return,
        );
    }

    /// Does `back`, which puts a version back: first the folder that it was
    /// in, should that be gone.
    pub(super) fn return_version(&mut self, back: Result<Back, Text>, cx: &mut Cx<Properties>) {
        match back {
            Err(why) => self.trouble = Some(t!("atlas-properties-not-done", why = why)),
            Ok(Back { folders, copies }) if folders.is_empty() => self.copy_back(copies, cx),
            Ok(Back { folders, copies }) => {
                self.ask(Act::MakeFolder, folders, After::Return(copies), cx);
            }
        }
    }

    /// Asks docd for `copies` of versions in the places where they were.
    pub(super) fn copy_back(&mut self, copies: Vec<Planned>, cx: &mut Cx<Properties>) {
        let after = After::Said(Doing::of(&Act::PutBack, &copies));
        self.ask(Act::Copy, copies, after, cx);
    }

    /// The path of what is chosen, and where it is from if that is a
    /// version.
    fn chosen_version(&self) -> Option<(String, Option<Was>)> {
        let path = self.versions.chosen.first()?.clone();
        Some((path, self.versions.chosen().map(|version| version.was.clone())))
    }

    /// Reads what the preview shows of the version that is chosen.
    pub(super) fn preview_version(&self, cx: &mut Cx<Properties>) {
        let Some((path, was)) = self.chosen_version() else { return };
        cx.spawn_blocking(
            move || list::at(&[path]).pop().map(Arc::new),
            move |item| PropertiesCommand::ShowVersion(item, was),
        )
        .latest("preview");
    }

    /// Opens the preview of `item`, which is as it `was`, or as it is.
    pub(super) fn show_version(
        &self,
        item: Option<Arc<Item>>,
        was: Option<Was>,
        cx: &mut Cx<Properties>,
    ) {
        let Some(item) = item else { return self.read_versions(cx) };
        let preview = match was.and_then(|was| was.parent()) {
            Some(folder) => Preview::of_version(self.common.clone(), item, folder),
            None => Preview::new(self.common.clone(), None, vec![item], 0),
        };
        cx.open_window(preview.window());
    }

    /// Asks where the version that is chosen is to be copied.
    pub(super) fn ask_version_goal(&self, cx: &mut Cx<Properties>) {
        let Some((path, _)) = self.chosen_version() else { return };
        cx.choose_folder(
            FolderRequest::new().title(t!("atlas-choose-copy")),
            move |folder: Option<FileRef>| {
                PropertiesCommand::CopyVersionTo(path, folder.as_ref().and_then(path_of))
            },
        );
    }

    /// Copies the version at `path` into `folder`, if one was chosen.
    pub(super) fn copy_version(
        &mut self,
        path: String,
        folder: Option<String>,
        cx: &mut Cx<Properties>,
    ) {
        let Some(folder) = folder else { return };
        let Some(to) = split(&path).map(|(_, name)| join(&folder, name)) else { return };
        let items = vec![Planned::going(path, to)];
        let after = After::Said(Doing::of(&Act::Copy, &items));
        self.ask(Act::Copy, items, after, cx);
    }

    /// Opens the settings that say what is copied, and how often.
    pub(super) fn storage_settings(&mut self) {
        self.trouble = programs::settings(programs::STORAGE_PAGE).err();
    }
}
