// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What opens each kind of files and of links, as the page shows it: by what
//! a person does with it, by the kind, and by the app.
//!
//! bundled(8) names the kinds that some app opens. The others are the
//! system's list (types(5)), so that a person who looks for one finds that
//! nothing opens it yet.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dukui::Text;
use dukui::prelude::*;
use dukui::text::contains;
use file_kit::kinds::Kind as Words;
use file_kit::opening::PREVIEW;
use file_types::{Acts, Class, TEXT, system};
use launchers::is_developed;
use launchers::openers::{Opener, Openers, Step};

/// The most kinds that the list shows. A person who is offered more types
/// another letter sooner than they read them.
const SHOWN_MOST: usize = 40;

/// The kinds that show before anything is typed: those that people ask for
/// the most, whatever opens them.
const COMMON: [&str; 5] = [
    "text/markdown",
    "text/x-shellscript",
    "application/vnd.dukovo.bundle",
    "application/pdf",
    "application/vnd.oasis.opendocument.spreadsheet",
];

/// The scheme of web links, which stands for `http` as well, and that of
/// mail.
const WEB: &str = "https";
const MAIL: &str = "mailto";

/// The kinds of web pages.
const WEB_PAGES: [&str; 2] = ["text/html", "application/xhtml+xml"];

/// What a person does with files and links, each with a box of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Task {
    Web,
    Mail,
    Pictures,
    Music,
    Videos,
    Text,
    Archives,
}

impl Task {
    /// Every one, in the order of the page.
    pub(super) const ALL: [Task; 7] = [
        Task::Web,
        Task::Mail,
        Task::Pictures,
        Task::Music,
        Task::Videos,
        Task::Text,
        Task::Archives,
    ];

    /// What the page calls it.
    pub(super) fn words(self) -> Text {
        match self {
            Task::Web => t!("defaults-web"),
            Task::Mail => t!("defaults-mail"),
            Task::Pictures => t!("defaults-pictures"),
            Task::Music => t!("defaults-music"),
            Task::Videos => t!("defaults-videos"),
            Task::Text => t!("defaults-text"),
            Task::Archives => t!("defaults-archives"),
        }
    }

    /// Whether it shows even while no app is for it.
    pub(super) fn always_shows(self) -> bool {
        matches!(self, Task::Web | Task::Pictures | Task::Text | Task::Archives)
    }

    fn has(self, kind: &Kind) -> bool {
        let is_web = kind.name == WEB || WEB_PAGES.contains(&kind.name.as_str());
        let class = kind.class.filter(|_| !is_web);
        match self {
            Task::Web => is_web,
            Task::Mail => kind.name == MAIL,
            Task::Pictures => class == Some(Class::Picture),
            Task::Music => class == Some(Class::Song) && !kind.is_text(),
            Task::Videos => class == Some(Class::Video) && !kind.is_text(),
            Task::Text => class == Some(Class::Text),
            Task::Archives => class == Some(Class::Archive),
        }
    }

    /// Whether `app` is one for it. The system's preview shows the text of a
    /// web page, which is no way to look at the web.
    fn is_for(self, app: &Opener) -> bool {
        self != Task::Web || app.launcher != PREVIEW
    }
}

/// What opens the kinds of a [`Task`] by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Opened<'a> {
    /// Nothing does.
    Nothing,
    /// This app, most of those that anything opens.
    By(&'a Opener),
    /// More than one app, none of them most.
    BySeveral,
}

/// A kind of files or links.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kind {
    /// Its media type, or the scheme of the links.
    pub(super) name: String,
    /// What a person calls it.
    pub(super) words: Text,
    /// Its icon in the system's set.
    pub(super) icon: &'static str,
    /// The endings of its files' names, without the dot, the usual one
    /// first.
    pub(super) endings: Vec<&'static str>,
    /// What it is for, which is not known of what an app brings.
    class: Option<Class>,
    /// The apps that open it, the one that does so by itself first.
    pub(super) apps: Arc<[Opener]>,
    /// Whether opening one installs it, which no app can take over.
    pub(super) installs: bool,
}

impl Kind {
    fn listed(kind: &'static file_types::Kind, apps: Arc<[Opener]>) -> Kind {
        Kind {
            name: kind.name().to_owned(),
            words: Words::Known(kind).words(),
            icon: kind.icon(),
            endings: kind.endings().collect(),
            class: Some(kind.class()),
            apps,
            installs: kind.acts() == Some(Acts::Bundle),
        }
    }

    /// One that the system's list has not: of links, or what an app brings.
    fn brought(kind: Openers) -> Kind {
        let is_link = !kind.kind.contains('/');
        let words = match kind.kind.as_str() {
            WEB => t!("defaults-web-links"),
            MAIL => t!("defaults-mail-links"),
            scheme if is_link => t!("defaults-links", scheme = Text::data(scheme)),
            name if kind.words.is_empty() => Text::data(name),
            _ => Text::data(&kind.words),
        };
        Kind {
            name: kind.kind,
            words,
            icon: if is_link { "insert-link" } else { "application-octet-stream" },
            endings: Vec::new(),
            class: None,
            apps: kind.apps,
            installs: false,
        }
    }

    /// Whether it is written as text, as a list of songs is and the words
    /// under a film are: an app for texts opens it, and plays nothing.
    fn is_text(&self) -> bool {
        system().opened_as(&self.name).iter().any(|name| name == TEXT)
    }

    /// The app that opens it by itself.
    pub(super) fn first(&self) -> Option<&Opener> {
        self.apps.first().filter(|app| app.step.is_some())
    }

    /// Whether the person chose that app.
    pub(super) fn is_chosen(&self) -> bool {
        self.first().is_some_and(|app| app.step == Some(Step::Person))
    }

    /// The short name that a sentence has for it: the ending of its files,
    /// or else its words.
    pub(super) fn short(&self) -> Text {
        self.endings.first().map_or_else(|| self.words.clone(), |ending| dotted(ending))
    }

    /// How well it is what `asked` looks for, the best the least; none if it
    /// is not.
    fn rank(&self, asked: &str) -> Option<usize> {
        let ending = asked.trim_start_matches('*').trim_start_matches('.').to_lowercase();
        if self.endings.contains(&&*ending) {
            return Some(0);
        }
        // Who types a dot looks for an ending alone.
        if asked.starts_with(['.', '*']) {
            return self.endings.iter().any(|its| its.starts_with(&ending)).then_some(1);
        }
        // An app called Draw stands before the drawings.
        let is_asked = |app: &Opener| app.name.to_lowercase() == asked.to_lowercase();
        if self.first().is_some_and(is_asked) {
            return Some(0);
        }
        if self.apps.iter().any(is_asked) {
            return Some(1);
        }
        if contains(&self.words.in_english(), asked) {
            return Some(2);
        }
        let opens = |app: &Opener| contains(&app.name, asked);
        if self.first().is_some_and(opens) {
            return Some(3);
        }
        (self.apps.iter().any(opens) || contains(&self.name, asked)).then_some(4)
    }
}

/// `ending` as people write one: ".md".
fn dotted(ending: &str) -> Text {
    Text::data(&format!(".{ending}"))
}

/// The endings of `kind` that its row shows: the first two.
pub(super) fn endings(kind: &Kind) -> String {
    let shown: Vec<String> = kind.endings.iter().take(2).map(|its| format!(".{its}")).collect();
    shown.join(" ")
}

/// Every kind, with the apps that open it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Table {
    kinds: Vec<Kind>,
}

impl Table {
    /// The kinds of the system's list and those of `opened`, which are the
    /// ones that some app opens. An app that runs from a folder (ADR 1244)
    /// opens nothing by itself, so it is not here to be chosen.
    pub(super) fn of(opened: Vec<Openers>) -> Table {
        let mut apps: HashMap<String, Arc<[Opener]>> = HashMap::new();
        let mut kinds = Vec::new();
        for mut kind in opened {
            if kind.apps.iter().any(|app| is_developed(&app.launcher)) {
                let installed = kind.apps.iter().filter(|app| !is_developed(&app.launcher));
                kind.apps = installed.cloned().collect();
                if kind.apps.is_empty() {
                    continue;
                }
            }
            if system().by_type(&kind.kind).is_some() {
                apps.insert(kind.kind, kind.apps);
            } else {
                kinds.push(Kind::brought(kind));
            }
        }
        let shows = |kind: &&file_types::Kind| kind.has_apps() || kind.acts() == Some(Acts::Bundle);
        let listed = system().iter().filter(shows);
        kinds.extend(
            listed.map(|kind| Kind::listed(kind, apps.remove(kind.name()).unwrap_or_default())),
        );
        Table { kinds }
    }

    fn of_task(&self, task: Task) -> impl Iterator<Item = &Kind> {
        self.kinds.iter().filter(move |kind| task.has(kind))
    }

    /// The apps that open something of `task`, each once, by its name.
    pub(super) fn apps_for(&self, task: Task) -> Vec<&Opener> {
        let apps = self.of_task(task).flat_map(|kind| &*kind.apps);
        let mut apps: Vec<&Opener> = apps.filter(|app| task.is_for(app)).collect();
        apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.launcher.clone()));
        apps.dedup_by(|one, before| one.launcher == before.launcher);
        apps
    }

    /// What opens the files of `task` by itself: the app that has more than
    /// half of their kinds. Another one's few are in the list by kind.
    pub(super) fn opens(&self, task: Task) -> Opened<'_> {
        let firsts = self.of_task(task).filter_map(Kind::first);
        let firsts: Vec<&Opener> = firsts.filter(|app| task.is_for(app)).collect();
        let has_most = |app: &&&Opener| {
            let its = firsts.iter().filter(|first| first.launcher == app.launcher);
            its.count() * 2 > firsts.len()
        };
        match firsts.iter().find(has_most) {
            Some(app) => Opened::By(app),
            None if firsts.is_empty() => Opened::Nothing,
            None => Opened::BySeveral,
        }
    }

    /// The kinds of `task` that the app `launcher` opens.
    pub(super) fn opened_by(&self, task: Task, launcher: &str) -> Vec<String> {
        let opens = |kind: &&Kind| kind.apps.iter().any(|app| app.launcher == launcher);
        self.of_task(task).filter(opens).map(|kind| kind.name.clone()).collect()
    }

    /// The kinds of `task` that the person chose an app for.
    pub(super) fn chosen_of(&self, task: Task) -> Vec<String> {
        self.of_task(task).filter(|kind| kind.is_chosen()).map(|kind| kind.name.clone()).collect()
    }

    /// The kind with the name `name`.
    pub(super) fn named(&self, name: &str) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.name == name)
    }

    /// What the list shows for `asked`, and how many more there are. While
    /// nothing is asked that is what somebody chose an app for, and what is
    /// [`COMMON`].
    pub(super) fn find(&self, asked: &str) -> (Vec<&Kind>, usize) {
        let asked = asked.trim();
        let mut found: Vec<&Kind> = if asked.is_empty() {
            let is_chosen = |kind: &&Kind| {
                let step = kind.first().and_then(|app| app.step);
                matches!(step, Some(Step::Person | Step::Everyone))
            };
            let chosen = self.kinds.iter().filter(is_chosen);
            let named = |name| self.named(name);
            let common = COMMON.into_iter().filter_map(named).filter(|kind| !is_chosen(kind));
            // One choice for all text is no list to read.
            chosen.take(SHOWN_MOST / 2).chain(common).collect()
        } else {
            let ranked = self.kinds.iter().filter_map(|kind| Some((kind.rank(asked)?, kind)));
            let mut ranked: Vec<(usize, &Kind)> = ranked.collect();
            ranked.sort_by_key(|(rank, _)| *rank);
            ranked.into_iter().map(|(_, kind)| kind).collect()
        };
        let more = found.len().saturating_sub(SHOWN_MOST);
        found.truncate(SHOWN_MOST);
        (found, more)
    }

    /// The apps that open something by themselves, by their names, each with
    /// the kinds that it opens: those with an ending first. What the system
    /// has for a kind until somebody chooses is left out.
    pub(super) fn by_app(&self) -> Vec<(&Opener, Vec<&Kind>)> {
        let mut apps: BTreeMap<(String, &str), (&Opener, Vec<&Kind>)> = BTreeMap::new();
        for kind in &self.kinds {
            if let Some(app) = kind.first().filter(|app| app.step != Some(Step::System)) {
                let key = (app.name.to_lowercase(), app.launcher.as_str());
                apps.entry(key).or_insert_with(|| (app, Vec::new())).1.push(kind);
            }
        }
        for (_, kinds) in apps.values_mut() {
            // What the person chose for it is what they know it by.
            kinds.sort_by_key(|kind| Reverse((kind.is_chosen(), !kind.endings.is_empty())));
        }
        apps.into_values().collect()
    }
}

/// What the person chose, as `opened` has it: the kinds by the launcher of
/// the app.
pub(super) fn chosen(opened: Vec<Openers>) -> BTreeMap<String, Vec<String>> {
    let mut chosen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for kind in opened {
        if let Some(app) = kind.first().filter(|app| app.step == Some(Step::Person)) {
            chosen.entry(app.launcher.clone()).or_default().push(kind.kind.clone());
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(launcher: &str, name: &str, step: Option<Step>) -> Opener {
        Opener {
            launcher: launcher.into(),
            key: None,
            name: name.into(),
            change: true,
            terminal: launcher == "nano",
            step,
            related: Vec::new(),
        }
    }

    fn opened(kind: &str, apps: Vec<Opener>) -> Openers {
        Openers { kind: kind.into(), words: String::new(), apps: apps.into() }
    }

    #[test]
    fn an_app_that_runs_from_a_folder_is_not_there_to_be_chosen() {
        let developed = || app("org.example.pen.dev/main", "Pen (developing)", None);
        let table = Table::of(vec![
            opened("image/png", vec![app("look", "Look", Some(Step::System)), developed()]),
            opened("application/x-example-pen", vec![developed()]),
        ]);
        let names = |kind: &str| -> Option<Vec<String>> {
            let apps = &table.named(kind)?.apps;
            Some(apps.iter().map(|app| app.name.clone()).collect())
        };
        assert_eq!(names("image/png"), Some(vec!["Look".into()]));
        assert_eq!(names("application/x-example-pen"), None);
    }

    /// nano, which the person chose for scripts, and a viewer that is first
    /// for one picture of two.
    fn table() -> Table {
        let nano = |step| app("nano", "nano", step);
        let look = |step| app("look", "Look", step);
        let draw = |step| app("draw", "Draw", step);
        Table::of(vec![
            opened("text/plain", vec![nano(None)]),
            opened("text/x-shellscript", vec![nano(Some(Step::Person))]),
            opened("image/png", vec![look(Some(Step::System)), draw(None)]),
            opened("image/gif", vec![look(None)]),
            opened("text/html", vec![app(PREVIEW, "Preview", Some(Step::System))]),
            opened("audio/x-mpegurl", vec![app(PREVIEW, "Preview", Some(Step::System))]),
            opened("https", vec![app("web", "Web", Some(Step::First))]),
            opened("application/x-odd", vec![draw(Some(Step::First))]),
        ])
    }

    fn names(kinds: &[&Kind]) -> Vec<String> {
        kinds.iter().map(|kind| kind.name.clone()).collect()
    }

    #[test]
    fn a_task_has_the_app_that_opens_what_anything_opens_of_it() {
        let mut table = table();
        assert!(matches!(table.opens(Task::Pictures), Opened::By(app) if app.name == "Look"));
        assert!(matches!(table.opens(Task::Web), Opened::By(app) if app.name == "Web"));
        assert_eq!(table.apps_for(Task::Web).len(), 1, "a page is no text to be looked at");
        assert_eq!(table.opens(Task::Archives), Opened::Nothing);
        assert_eq!(table.opens(Task::Music), Opened::Nothing, "a list of songs is a text");
        let apps = table.apps_for(Task::Pictures);
        assert_eq!(apps.iter().map(|app| &*app.name).collect::<Vec<_>>(), ["Draw", "Look"]);
        assert_eq!(table.opened_by(Task::Pictures, "draw"), ["image/png"]);
        assert_eq!(table.opened_by(Task::Pictures, "look").len(), 2);
        assert_eq!(table.chosen_of(Task::Text), ["text/x-shellscript"]);
        let gif = table.kinds.iter_mut().find(|kind| kind.name == "image/gif").unwrap();
        gif.apps = [app("draw", "Draw", Some(Step::First))].into();
        assert_eq!(table.opens(Task::Pictures), Opened::BySeveral);
        let jpeg = table.kinds.iter_mut().find(|kind| kind.name == "image/jpeg").unwrap();
        jpeg.apps = [app("draw", "Draw", Some(Step::First))].into();
        assert!(matches!(table.opens(Task::Pictures), Opened::By(app) if app.name == "Draw"));
    }

    #[test]
    fn a_kind_is_found_by_its_ending_its_words_and_its_app() {
        let table = table();
        for asked in ["md", ".md", "*.md", " .MD "] {
            assert_eq!(table.find(asked).0[0].name, "text/markdown", "{asked:?}");
        }
        assert_eq!(table.find("Markdown document").0[0].name, "text/markdown");
        assert_eq!(names(&table.find("nano").0), ["text/x-shellscript", "text/plain"]);
        assert_eq!(table.find("application/x-odd").0[0].name, "application/x-odd");
        assert!(table.find("no such kind").0.is_empty());
        // A dot asks for an ending, and not for words that have the letters.
        assert!(table.find(".document").0.is_empty());
        let (found, more) = table.find("e");
        assert!(found.len() == SHOWN_MOST && more > 0);
    }

    #[test]
    fn the_list_begins_with_what_was_chosen_and_what_is_asked_for_most() {
        let table = table();
        let (found, more) = table.find("");
        assert_eq!((found[0].name.as_str(), more), ("text/x-shellscript", 0));
        assert_eq!(found.len(), COMMON.len(), "each is one of the system's list, and once");
        assert!(found.iter().any(|kind| kind.installs));
    }

    #[test]
    fn an_app_has_the_kinds_that_it_opens_by_itself() {
        let table = table();
        let by_app = table.by_app();
        let of = |name: &str| {
            let (_, kinds) = by_app.iter().find(|(app, _)| app.name == name).unwrap();
            names(kinds)
        };
        assert_eq!(by_app.len(), 3, "{by_app:?}");
        assert_eq!(of("nano"), ["text/x-shellscript"]);
        assert_eq!(of("Draw"), ["application/x-odd"]);
        let web = by_app.iter().find(|(app, _)| app.name == "Web").unwrap();
        assert_eq!(web.1[0].short(), t!("defaults-web-links"));
    }
}
