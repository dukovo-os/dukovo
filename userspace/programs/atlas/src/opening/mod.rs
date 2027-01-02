// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening files with apps (ADRs 0760 and 1225).
//!
//! docd knows what a file is and hands it to the app that opens it, which
//! is started here. What does something itself is opened by nothing: the
//! person is told what it is first (ADR 1228), and an app's file shows what
//! would be installed ([`install`]). [`with`] is the sheet with every app.

mod first;
pub mod install;
#[cfg(test)]
mod tests;
pub mod with;

use std::sync::Arc;

use dukui::format;
use dukui::prelude::*;
use file_kit::kinds::{self, Kind};
use file_kit::list::{self, Item, What};
use file_kit::names::Name;
use file_kit::opening::previewed;
use file_kit::work::{Failure, words};
use file_types::{Opening, system};
use file_work::apps::{NotOpened, NotOpenedWhy, Open, Opens, Refused, Start, With};
use file_work::split;
use launchers::openers::Opener;

pub use self::first::First;
use self::install::OnInstall;
use self::with::OnWith;
use crate::commands::AtlasCommand;
use crate::programs;
use crate::questions::Question;
use crate::window::Atlas;

/// What becomes of opening files.
#[derive(Clone, Debug, PartialEq)]
pub enum OnOpening {
    /// docd handed the files at these paths to their apps, or did not.
    Handed(Vec<String>, Result<Opens, Failure>),
    /// The files that the preview shows, which are not what is chosen here.
    Previewed(Vec<Arc<Item>>),
    /// What a file is that does something itself, or the name of one that
    /// cannot be read and why.
    Looked(Result<Box<First>, (Name, String)>),
    /// Something in the sheet "Open with".
    With(OnWith),
    /// Something in the sheet that installs an app.
    Install(OnInstall),
}

impl OnOpening {
    /// The words of the button, the field or the box that says it.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        match self {
            OnOpening::With(said) => said.words(),
            OnOpening::Install(said) => said.words(),
            OnOpening::Handed(..) | OnOpening::Previewed(_) | OnOpening::Looked(_) => None,
        }
    }
}

impl Atlas {
    /// Opens `files` with the apps that open them, or all with the app
    /// `with`.
    pub(crate) fn hand_over(&mut self, files: Vec<String>, with: Option<With>, cx: &mut Cx<Atlas>) {
        self.hand(Open { files, with, read_only: false, by: None }, cx);
    }

    fn hand(&mut self, open: Open, cx: &mut Cx<Atlas>) {
        if open.files.is_empty() {
            return;
        }
        let docd = self.common.get().docd().clone();
        let files = open.files.clone();
        cx.spawn(async move { docd.open(open).await }, |done| {
            AtlasCommand::Opening(OnOpening::Handed(files, done))
        });
    }

    /// Something came of opening files.
    pub(crate) fn opened(&mut self, said: OnOpening, cx: &mut Cx<Atlas>) {
        match said {
            OnOpening::Handed(files, Ok(opens)) => self.handed(files, &opens, cx),
            OnOpening::Handed(_, Err(why)) => self.not_handed(&why),
            OnOpening::Previewed(files) => self.show_preview(None, files, 0, cx),
            OnOpening::Looked(Ok(first)) => self.looked(first, cx),
            OnOpening::Looked(Err((name, why))) => {
                let name = format::file_name(&name).into_owned();
                self.trouble = Some(t!("atlas-not-read", name = name, why = why));
            }
            OnOpening::With(said) => self.in_open_with(said, cx),
            OnOpening::Install(said) => self.installing(said, cx),
        }
    }

    fn not_handed(&mut self, why: &Failure) {
        self.trouble = Some(words::refused(why, self.common.get().places()));
    }

    /// Starts the apps that have some of `files` now, shows what no app opens
    /// and the preview does, and says of the others why they did not open.
    fn handed(&mut self, files: Vec<String>, opens: &Opens, cx: &mut Cx<Atlas>) {
        // Each has its files by now, whatever becomes of the others.
        let start = |start| match previewed(start) {
            Some(_) => None,
            None => programs::open(start).err(),
        };
        let failed: Vec<Text> = opens.starts.iter().filter_map(start).collect();
        self.trouble = failed.into_iter().next();
        if let Some(shown) = opens.starts.iter().find_map(previewed) {
            // docd has the files where links lead to.
            let is_all = opens.starts.len() == 1 && opens.left.is_empty();
            self.preview_of(if is_all { files } else { shown.to_vec() }, cx);
        }
        match &opens.left[..] {
            [] => {}
            [left] if opens.starts.is_empty() => self.not_opened(left, cx),
            left => self.trouble = Some(t!("atlas-not-opened", count = left.len())),
        }
    }

    /// Opens the preview of the files at `paths`: as Space does, if they are
    /// what is chosen here.
    fn preview_of(&mut self, paths: Vec<String>, cx: &mut Cx<Atlas>) {
        if self.chosen_paths() == paths {
            self.preview(cx);
            return;
        }
        let look = move || list::at(&paths).into_iter().map(Arc::new).collect::<Vec<_>>();
        cx.spawn_blocking(look, |files| AtlasCommand::Opening(OnOpening::Previewed(files)));
    }

    fn not_opened(&mut self, NotOpened { file, why }: &NotOpened, cx: &mut Cx<Atlas>) {
        match why {
            NotOpenedWhy::Acts(_) => Atlas::look_first(file.clone(), cx),
            NotOpenedWhy::NoApp(kind) => {
                let name = split(file).map_or(file.as_str(), |(_, name)| name);
                let kind = system()
                    .by_type(kind)
                    .map_or_else(|| kinds::of(name, What::File, None), Kind::Known);
                let app = self.common.get().openers().of_kind(kind).first().cloned();
                let (path, name) = (file.clone(), name.into());
                self.asks(Question::NothingOpens { path, name, kind, app });
            }
            NotOpenedWhy::Asks => self.not_handed(&Failure::App(Refused::NotYours)),
            NotOpenedWhy::Failed(why) => {
                self.not_handed(&Failure::App(Refused::Failed(why.clone())));
            }
        }
    }

    /// Looks at the file at `path`, which does something itself.
    pub(crate) fn look_first(path: String, cx: &mut Cx<Atlas>) {
        let look = move || {
            let name = split(&path).map_or(path.as_str(), |(_, name)| name).into();
            First::read(path).map(Box::new).map_err(|why| (name, why.to_string()))
        };
        cx.spawn_blocking(look, |first| AtlasCommand::Opening(OnOpening::Looked(first)))
            .replacing("look-first");
    }

    fn looked(&mut self, first: Box<First>, cx: &mut Cx<Atlas>) {
        let question = match first.opening {
            Opening::Install => {
                self.offer_to_install(first.path, cx);
                return;
            }
            Opening::Run => Question::Program(first),
            Opening::Link => {
                let scheme = first.link.as_deref().and_then(|link| link.split_once(':'));
                let app = scheme.and_then(|(scheme, _)| {
                    let scheme = scheme.to_ascii_lowercase();
                    self.common.get().openers().of_links(&scheme).first().cloned()
                });
                Question::Link(first, app)
            }
            // It is another file by now than docd saw.
            Opening::Said | Opening::App => Question::RunsNowhere(first),
        };
        self.asks(question);
    }

    /// Opens the text at `path` to be read, whatever else it is.
    pub(crate) fn read_text(&mut self, path: String, cx: &mut Cx<Atlas>) {
        let app = system().by_type(file_types::TEXT).and_then(|text| {
            self.common.get().openers().of_kind(Kind::Known(text)).first().cloned()
        });
        match app {
            Some(app) => {
                let with = Some(With::of(&app.launcher));
                self.hand(Open { files: vec![path], with, read_only: true, by: None }, cx);
            }
            None => self.trouble = Some(t!("atlas-no-text-app")),
        }
    }

    /// Opens the link `link` with `app`.
    pub(crate) fn follow_link(&mut self, link: String, app: Opener) {
        let Opener { launcher, name, terminal, .. } = app;
        let start =
            Start { with: With::of(&launcher), name, terminal, files: vec![link], asked: None };
        self.trouble = programs::open(&start).err();
    }
}
