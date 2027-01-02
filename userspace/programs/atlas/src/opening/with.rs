// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet "Open with": every app that opens files, those made for the
//! chosen files' kind first, a field that finds one, and whether it opens
//! that kind from then on (ADR 0760).
//!
//! An app that does not name the kind can be tried with a file, and never
//! opens the kind by itself. Nor does one that runs from a folder (ADR
//! 1244), whatever it names.

use std::sync::Arc;

use dukui::format;
use dukui::prelude::*;
use file_kit::kinds::Kind;
use file_kit::names::Name;
use file_types::system;
use file_work::apps::With;
use launchers::is_developed;
use launchers::openers::{Opener, ask};

use super::OnOpening;
use crate::commands::AtlasCommand;
use crate::common::{Common, CommonCommand};
use crate::look::app_icon;
use crate::window::{Atlas, Sheet};

/// How wide the sheet is, and how high its list, in points.
const SIZE: (f64, f64) = (404.0, 236.0);
/// How large an app's icon is, in points.
const ICON: f64 = 24.0;

/// The sheet while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenWith {
    /// The files, by their paths.
    files: Vec<String>,
    /// The first one's name.
    name: Name,
    /// Their kind, if they are all of one that apps can open by itself.
    kind: Option<&'static str>,
    /// The apps made for the kind, and how many those are.
    made: usize,
    /// All apps, those first.
    apps: Vec<Opener>,
    /// What is typed to find one.
    find: String,
    /// The apps found, those made for the kind first.
    found: Vec<Opener>,
    /// The launcher of the one that is chosen.
    chosen: Selection<String>,
    /// Whether it opens the kind from then on.
    always: bool,
}

/// A group of the apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Those that say that they open the kind.
    Made,
    /// The others.
    Others,
}

/// What is said in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum OnWith {
    /// This is typed in the field.
    Find(String),
    /// Another app is chosen.
    Pick(SelectionChange<String>),
    /// The app of this launcher is to open the files.
    Open(String),
    /// Whether the app opens the kind from then on. These are the words beside the box.
    Always(bool, Text),
    /// The app that is chosen is to open the files.
    Go,
    /// Nothing opens them.
    Leave,
    /// bundled keeps what opens a kind, or why it does not.
    Kept(Result<(), String>),
}

fn says(said: OnWith) -> AtlasCommand {
    AtlasCommand::Opening(OnOpening::With(said))
}

impl OnWith {
    /// The words of its button, or of the box.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        match self {
            OnWith::Go => Some(t!("atlas-with-open")),
            OnWith::Leave => Some(t!("atlas-reply-cancel")),
            OnWith::Always(_, words) => Some(words.clone()),
            _ => None,
        }
    }
}

impl OpenWith {
    /// The name of the field, for the focus.
    pub const FIELD: &'static str = "atlas.open-with";

    /// The sheet for `files`, each its path and its kind, of which there is
    /// one at least.
    #[must_use]
    pub fn new(files: Vec<(String, Name, Kind)>, common: &Common) -> OpenWith {
        let kinds = || files.iter().map(|(_, _, kind)| *kind);
        let first = files.first();
        let kind = first.map(|(_, _, kind)| *kind).filter(|first| kinds().all(|its| its == *first));
        let kind = match kind {
            Some(Kind::Known(kind)) => {
                system().opened_as(kind.name()).first().and_then(|name| system().by_type(name))
            }
            _ => None,
        };
        let mut apps = common.openers().of_all(kinds());
        let made = apps.len();
        let others = common.openers().every().into_iter();
        let others = others.filter(|app| !apps.iter().any(|made| made.launcher == app.launcher));
        let others: Vec<Opener> = others.collect();
        apps.extend(others);
        let mut sheet = OpenWith {
            name: first.map_or_else(|| "".into(), |(_, name, _)| name.clone()),
            files: files.into_iter().map(|(path, _, _)| path).collect(),
            kind: kind.map(file_types::Kind::name),
            made,
            apps,
            find: String::new(),
            found: Vec::new(),
            chosen: Selection::default(),
            always: false,
        };
        sheet.look_up();
        sheet
    }

    /// Finds the apps whose names have what is typed, and chooses the first
    /// if the one that was chosen is not among them.
    fn look_up(&mut self) {
        let find = self.find.trim().to_lowercase();
        let has = |app: &&Opener| app.name.to_lowercase().contains(&find);
        self.found = self.apps.iter().filter(has).cloned().collect();
        if self.app().is_none() {
            self.chosen.select_keys(self.found.first().map(|app| app.launcher.clone()));
        }
    }

    /// The app that is chosen.
    fn app(&self) -> Option<&Opener> {
        let chosen = self.chosen.only()?;
        self.found.iter().find(|app| app.launcher == *chosen)
    }

    fn is_made(&self, app: &Opener) -> bool {
        self.apps[..self.made].iter().any(|made| made.launcher == app.launcher)
    }

    /// Whether `app` can open the kind by itself from then on.
    fn can_always(&self, app: &Opener) -> bool {
        self.is_made(app) && !is_developed(&app.launcher)
    }

    /// Whether the app that is chosen can open the kind by itself from then
    /// on, and why not.
    fn always_state(&self) -> CommandState {
        match self.app() {
            Some(app) if self.can_always(app) => CommandState::available(),
            Some(app) if is_developed(&app.launcher) => {
                CommandState::unavailable(t!("atlas-with-developed"))
            }
            _ => CommandState::unavailable(t!("atlas-with-not-made")),
        }
    }

    /// Whether `said` can be said now, and why not.
    #[must_use]
    pub fn state(&self, said: &OnWith) -> CommandState {
        match said {
            OnWith::Go if self.app().is_none() => {
                CommandState::unavailable(t!("atlas-with-choose"))
            }
            OnWith::Always(..) => self.always_state(),
            _ => CommandState::available(),
        }
    }

    /// How the files of the kind are called: by the ending of the first.
    fn kind_words(&self) -> Text {
        match self.name.rsplit_once('.') {
            Some((stem, ending)) if !stem.is_empty() && !ending.is_empty() => {
                t!("atlas-with-always", ending = format::file_name(ending).into_owned())
            }
            _ => t!("atlas-with-always-kind"),
        }
    }

    /// The sheet's window.
    #[must_use]
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        let name = format::file_name(&self.name).into_owned();
        let title = t!("atlas-with-title", count = self.files.len(), name = name);
        let field = search_field(&self.find, |find| says(OnWith::Find(find)))
            .placeholder(t!("atlas-with-find"))
            .on_submit(says(OnWith::Go))
            .into_element()
            .id(OpenWith::FIELD)
            .accessible_name(t!("atlas-with-find"))
            .width(Length::Fill);
        let apps = list(Atlas::apps_found, Atlas::app_found)
            .key_by(|app: &Opener| app.launcher.clone())
            .row_name(|_, app: &Opener| Text::data(&app.name))
            .sections(Atlas::groups_found, |_: &Atlas, group: &Group| group.header())
            .selection(&self.chosen, |change| says(OnWith::Pick(change)))
            .single()
            .on_activate(|app: String| says(OnWith::Open(app)))
            .empty(text(t!("atlas-with-none")))
            .into_element()
            .accessible_name(t!("atlas-with-apps"))
            .width(Length::Fill)
            .height(Length::Fixed(SIZE.1));
        let always = self.kind.map(|_| {
            let on = self.always && self.always_state().is_available();
            toggle(on, |on| says(OnWith::Always(on, self.kind_words())))
        });
        let content = col![text(title).heading(), field, apps, always].spacing(Space::Related);
        dialog(content).width(SIZE.0).button(says(OnWith::Go)).on_cancel(says(OnWith::Leave))
    }
}

impl Group {
    fn header(self) -> Element<AtlasCommand> {
        let words = match self {
            Group::Made => t!("atlas-with-made"),
            Group::Others => t!("atlas-with-others"),
        };
        text(words).caption().into_element()
    }
}

/// What is said below the app `app`, which `is_made` for the kind.
fn about(app: &Opener, is_made: bool, common: &Common) -> Text {
    if !is_made {
        return t!("atlas-with-may-not");
    }
    let own = common.openers().own(app);
    match (own, app.step.is_some()) {
        (Some(_), true) => t!("atlas-with-own-now"),
        (None, true) => t!("atlas-with-now"),
        (Some(own), false) if !own.summary.is_empty() => Text::data(&own.summary),
        _ if app.change => t!("atlas-with-changes"),
        _ => t!("atlas-with-shows"),
    }
}

impl Atlas {
    fn open_with_sheet(&self) -> Option<&OpenWith> {
        match &self.sheet {
            Some(Sheet::With(sheet)) => Some(sheet),
            _ => None,
        }
    }

    fn apps_found(&self) -> &[Opener] {
        self.open_with_sheet().map_or(&[], |sheet| &sheet.found)
    }

    fn groups_found(&self) -> Vec<(Group, usize)> {
        let Some(sheet) = self.open_with_sheet() else { return Vec::new() };
        let made = sheet.found.iter().filter(|app| sheet.is_made(app)).count();
        let groups = [(Group::Made, made), (Group::Others, sheet.found.len() - made)];
        groups.into_iter().filter(|(_, apps)| *apps > 0).collect()
    }

    /// The row of `app` in the list of apps.
    fn app_found(&self, app: &Opener) -> Element<AtlasCommand> {
        let common = self.common.get();
        let is_made = self.open_with_sheet().is_some_and(|sheet| sheet.is_made(app));
        let icon = common.icon_of(app);
        let words = col![
            text(Text::data(&app.name)).single_line(),
            text(about(app, is_made, &common)).caption().single_line(),
        ];
        row![app_icon(icon.as_ref(), ICON), words.width(Length::Fill)]
            .spacing(Space::Related)
            .align(Align::Center)
            .padding(Space::Tight)
            .into_element()
    }

    /// Opens the sheet for `files`, each its path and its kind.
    pub(crate) fn ask_open_with(&mut self, files: Vec<(String, Name, Kind)>, cx: &mut Cx<Atlas>) {
        if files.is_empty() {
            return;
        }
        // What was installed since it was read last is in the list too.
        cx.send(&self.common, CommonCommand::AppsChanged);
        self.sheet = Some(Sheet::With(OpenWith::new(files, &self.common.get())));
        cx.focus(OpenWith::FIELD);
    }

    /// Something was said in the sheet.
    pub(super) fn in_open_with(&mut self, said: OnWith, cx: &mut Cx<Atlas>) {
        if let OnWith::Kept(done) = said {
            if let Err(why) = done {
                self.trouble = Some(t!("atlas-with-not-kept", why = why));
            }
            // The menus have it first from now on.
            cx.send(&self.common, CommonCommand::AppsChanged);
            return;
        }
        let Some(Sheet::With(sheet)) = &mut self.sheet else { return };
        match said {
            OnWith::Find(find) => {
                sheet.find = find;
                sheet.look_up();
            }
            OnWith::Pick(change) => sheet.chosen.apply(change),
            OnWith::Always(always, _) => sheet.always = always,
            OnWith::Open(launcher) => {
                sheet.chosen.select(launcher);
                self.open_with_chosen(cx);
            }
            OnWith::Go => self.open_with_chosen(cx),
            OnWith::Leave => self.sheet = None,
            OnWith::Kept(_) => {}
        }
    }

    /// Opens the files of the sheet with the app that is chosen there.
    fn open_with_chosen(&mut self, cx: &mut Cx<Atlas>) {
        let Some(sheet) = self.open_with_sheet() else { return };
        let Some(app) = sheet.app() else { return };
        let launcher = app.launcher.clone();
        let always = sheet.always && sheet.can_always(app);
        if let Some(kind) = sheet.kind.filter(|_| always) {
            let launcher = launcher.clone();
            let socket = Arc::clone(self.common.get().bundled());
            let keep = move || {
                let kept = ask::choose(&socket, &[kind], Some(&launcher));
                kept.map_err(|why| why.to_string())
            };
            cx.spawn_blocking(keep, |kept| says(OnWith::Kept(kept)));
        }
        let files = sheet.files.clone();
        self.sheet = None;
        self.hand_over(files, Some(With::of(&launcher)), cx);
    }
}
