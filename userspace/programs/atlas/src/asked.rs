// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop has Atlas do with files of its own, by a link
//! ([`file_kit::asked`]): the properties of files in the window they always
//! have, their folder where a window has it open or in a new one, and
//! anything else in a window at their folder with them chosen, as if the
//! person had chosen the line there.

use std::path::Path;
use std::sync::Arc;

use dukui::prelude::*;
use dukui::{Url, Window};
use file_kit::menus::Does;
use file_kit::places::Where;
use file_kit::{asked, list};
use file_work::split;

use crate::commands::About;
use crate::common::Common;
use crate::pane::Left;
use crate::preview::Preview;
use crate::properties::{Of, Properties, PropertiesPage};
use crate::window::Atlas;

/// The window with the properties that `link` asks for.
pub(crate) fn properties(link: &Url) -> Option<Window<Properties>> {
    let (does, paths) = asked::of_link(link.as_str())?;
    let page = page(&does, &paths)?;
    let common = Shared::<Common>::of_app();
    let of = match &paths[..] {
        [path] => Of::at(path.clone(), &common.get()),
        _ => Of::Files(paths),
    };
    Some(Properties::window_at(page, common, of, dukui::system::now()))
}

/// The page of the properties of what is at `paths` that does `does`, if one
/// does. A folder's earlier versions are in Atlas's window.
fn page(does: &Does, paths: &[String]) -> Option<PropertiesPage> {
    match (does, paths) {
        (Does::Properties, _) => Some(PropertiesPage::General),
        (Does::EarlierVersions, [path]) if !Path::new(path).is_dir() => {
            Some(PropertiesPage::Earlier)
        }
        _ => None,
    }
}

/// The preview that `link` asks for: of its files, one after another.
pub(crate) fn preview(link: &Url) -> Option<Window<Preview>> {
    let (_, paths) = asked::of_link(link.as_str()).filter(|(does, _)| *does == Does::Preview)?;
    preview_of(&paths)
}

/// The preview of the files at `paths`; none if none of them is there.
pub(crate) fn preview_of(paths: &[String]) -> Option<Window<Preview>> {
    let files: Vec<_> = list::at(paths).into_iter().map(Arc::new).collect();
    let common = Shared::<Common>::of_app();
    (!files.is_empty()).then(|| Preview::new(common, None, files, 0).window())
}

/// The folder that `link` asks to see, with the files in it chosen that it
/// names. A drive is no file of a folder: it is asked for in a window.
pub(crate) fn in_folder(link: &Url) -> Option<(Where, Left)> {
    let (_, paths) =
        asked::of_link(link.as_str()).filter(|(does, _)| *does == Does::OpenItsFolder)?;
    let (folder, _) = split(paths.first()?)?;
    Some((Where::Folder(folder.to_owned()), chosen(folder, &paths)))
}

/// How a pane comes to `folder` that has those of `paths` chosen that are in
/// it.
fn chosen(folder: &str, paths: &[String]) -> Left {
    let names = paths.iter().filter_map(|path| split(path));
    let names = names.filter(|(its, _)| *its == folder).map(|(_, name)| name.into());
    Left { chosen: names.collect(), sight: None }
}

impl Atlas {
    /// The window that does anything else that `link` asks for. A folder to
    /// see is left to [`in_folder`], as a window may have it open.
    pub(crate) fn asked(link: &Url) -> Option<Atlas> {
        let (does, paths) = asked::of_link(link.as_str())?;
        let has_own = does == Does::Preview || page(&does, &paths).is_some();
        let is_drive = || {
            let common = Shared::<Common>::of_app();
            common.get().top_of_drive(paths.first().map_or("", |path| path)).is_some()
        };
        let shows = does == Does::OpenItsFolder && !is_drive();
        if has_own || shows { None } else { Atlas::to_do(does, &paths) }
    }

    /// A window that does `does` with the files at `paths`, in the folder of
    /// the first of them.
    pub(crate) fn to_do(does: Does, paths: &[String]) -> Option<Atlas> {
        let (folder, _) = split(paths.first()?)?;
        let common = Shared::<Common>::of_app();
        if let Some(drive) = common.get().top_of_drive(paths.first()?) {
            let about = About::Drive(drive.said.device.clone());
            let window = Atlas::at(Where::Computer, Left::default());
            return Some(Atlas { first: Some((does, about)), ..window });
        }
        let window = Atlas::at(Where::Folder(folder.to_owned()), chosen(folder, paths));
        // The window itself is what shows the files in their folder.
        let first = (does != Does::OpenItsFolder).then_some((does, About::Chosen));
        Some(Atlas { first, ..window })
    }

    /// Does what the window was opened for, once the files are there that it
    /// is about.
    pub(crate) fn begin(&mut self, cx: &mut Cx<Atlas>) {
        if self.first.is_none() || self.used().waits_for_rows() {
            return;
        }
        let Some((does, about)) = self.first.take() else { return };
        if does == Does::Trash {
            // Whatever the settings say of it: a link can come from anywhere.
            self.ask_to_trash();
            return;
        }
        // They may be gone by now, which the rows say.
        if about != About::Chosen || !self.used().chosen().is_empty() {
            self.act(does, &about, cx);
        }
    }
}
