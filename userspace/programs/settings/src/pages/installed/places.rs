// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Folders it works in": the folders that the person chose for an app to work
//! in at their own places (ADR 1471), each with what takes it back.
//!
//! docd(8) says which they are. It answers that one is taken back once the app
//! is closed, which takes seconds: meanwhile the buttons are dimmed.

use dukui::format;
use dukui::icon::decorative;
use dukui::prelude::*;
use file_kit::places;
use file_kit::work::{Docd, words};

use super::{Installed, InstalledCommand, called};
use crate::pages::power::heading;

/// The folders that the app works in, and what becomes of one of them.
#[derive(Clone, Debug, Default)]
pub(super) struct Places {
    /// Their paths.
    its: Vec<String>,
    /// Why they are not known.
    why: Option<Text>,
    /// The one that is asked about, or is being taken back.
    back: Option<Back>,
}

#[derive(Clone, Debug)]
enum Back {
    Asks(String),
    Goes(String),
}

impl Places {
    /// Asks whether the folder at `path` is taken back.
    pub(super) fn asks(&mut self, path: String) {
        if !matches!(self.back, Some(Back::Goes(_))) {
            self.back = Some(Back::Asks(path));
        }
    }

    /// The folder that is asked about stays with the app.
    pub(super) fn leaves(&mut self) {
        self.back.take_if(|back| matches!(back, Back::Asks(_)));
    }

    /// Whether "Take back…" can be pressed.
    pub(super) fn state(&self) -> CommandState {
        match self.back {
            Some(Back::Goes(_)) => CommandState::unavailable(t!("installed-takes-back")),
            _ => CommandState::available(),
        }
    }
}

/// The name of the folder at `path`.
fn name(path: &str) -> Text {
    let name = file_work::split(path).map_or(path, |(_, name)| name);
    Text::data(&format::file_name(name))
}

impl Installed {
    fn docd(&self) -> Docd {
        Docd::new(&self.store.get().computer().docd)
    }

    /// Asks docd which folders the app that shows works in.
    pub(super) fn ask_places(&self, cx: &mut Cx<Installed>) {
        let Some(id) = self.open().map(str::to_owned) else { return };
        let (docd, home) = (self.docd(), self.home_places());
        let asks = async move { (docd.held(Some(id.clone())).await, id) };
        cx.spawn(asks, move |(held, id)| {
            let its = held.map(|held| {
                let its = held.into_iter().filter(|held| held.in_place && held.app == id);
                its.map(|held| held.place).collect()
            });
            InstalledCommand::WorksIn(id, its.map_err(|why| words::refused(&why, &home)))
        })
        .replacing("installed.works-in");
    }

    fn home_places(&self) -> places::Places {
        places::Places::new(self.store.get().home().to_string_lossy())
    }

    /// docd said which folders the app `id` works in.
    pub(super) fn works_in(&mut self, id: &str, its: Result<Vec<String>, Text>) {
        if self.open() != Some(id) {
            return;
        }
        match its {
            Ok(its) => (self.places.its, self.places.why) = (its, None),
            // What was known stays, so that it can still be taken back.
            Err(why) => self.places.why = Some(t!("installed-places-unread", why = why)),
        }
    }

    /// Takes the folder back that is asked about.
    pub(super) fn take_back(&mut self, cx: &mut Cx<Installed>) {
        let Some(Back::Asks(path)) = self.places.back.take() else { return };
        let Some(id) = self.open().map(str::to_owned) else { return };
        self.places.back = Some(Back::Goes(path.clone()));
        self.why = None;
        let (docd, home) = (self.docd(), self.home_places());
        let takes = async move { (docd.take_back(id.clone(), vec![path]).await, id) };
        cx.spawn(takes, move |(done, id)| {
            let done = done.map_err(|why| words::refused(&why, &home));
            InstalledCommand::TakenBack(id, done)
        });
    }

    /// The app `id` has the folder no more, or still does.
    pub(super) fn taken_back(&mut self, id: &str, done: Result<(), Text>, cx: &mut Cx<Installed>) {
        if self.open() != Some(id) {
            return;
        }
        let Some(Back::Goes(path)) = self.places.back.take() else { return };
        let is_back = done.is_ok();
        let said = match done {
            Ok(()) => {
                self.places.its.retain(|its| *its != path);
                let app = called(&self.store.get(), id);
                t!("installed-taken-back", app = Text::data(&app), folder = name(&path))
            }
            Err(why) => t!("installed-not-taken-back", why = why),
        };
        cx.announce(said.clone());
        self.why = (!is_back).then_some(said);
        self.ask_places(cx);
    }

    /// The folders that the app works in, if there is one.
    pub(super) fn folders(&self) -> Option<Element<InstalledCommand>> {
        // Most apps work in none, and nobody has to read that of them.
        let is_asked = self.may_use.as_ref().is_some_and(|its| its.asks_for("files.in-place"));
        let why = self.places.why.as_ref().filter(|_| is_asked);
        let why = why.map(|why| text(why.clone()).caption());
        if self.places.its.is_empty() && why.is_none() {
            return None;
        }
        let home = self.home_places();
        let lines = self.places.its.iter().map(|path| {
            let around = file_work::split(path).map_or("/", |(around, _)| around);
            let goes = matches!(&self.places.back, Some(Back::Goes(its)) if its == path);
            let around = if goes { t!("installed-takes-back") } else { home.words(around) };
            let words = col![text(name(path)), text(around).caption()].spacing(2.0);
            let back = button(InstalledCommand::TakeBack(path.clone()));
            box_line(words).icon(decorative("folder")).at_end(back)
        });
        let lines = (!self.places.its.is_empty()).then(|| line_box(lines));
        Some(col![heading(t!("installed-works-in"), false), why, lines].spacing(8.0))
    }

    /// The question before a folder is taken back, while it shows.
    pub(super) fn asks_back(&self) -> Option<Dialog<InstalledCommand>> {
        let Some(Back::Asks(path)) = &self.places.back else { return None };
        let app = Text::data(&called(&self.store.get(), self.open()?));
        let asks = t!("installed-take-back-asks", folder = name(path), app = app.clone());
        let asked = task_dialog(asks)
            .content(t!("installed-take-back-says", app = app))
            .button(InstalledCommand::TakeBackSo)
            .on_cancel(InstalledCommand::NotBack)
            .cancel_words(t!("installed-take-back-not"));
        Some(asked)
    }
}
