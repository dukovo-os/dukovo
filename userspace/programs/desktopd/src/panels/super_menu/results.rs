// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the Super menu shows of a search: the results in their groups,
//! the chosen one large beside them with what can be done with it, or what
//! a sum comes to. "App details" shows one app in the same way, with what
//! is known of it.

use file_kit::pictures;

use super::*;
use crate::look::{link, small_heading};
use crate::pictures::Own;
use crate::run::Wanted;
use crate::search::Hit;
use crate::settings_pages::page_and_row;
use crate::super_menu::{Heading, Row};

/// How wide the list is beside the result that shows large.
const LIST: f64 = 250.0;

/// How high a result is, and the best match.
pub(super) const RESULT: f64 = 40.0;
const BEST: f64 = 52.0;

/// What is between them.
pub(super) const UNDER: f64 = 1.0;

/// How large their icons are.
const ICON: f64 = 22.0;

/// How high a line is of what can be done with an app.
const ACTION: f64 = 27.0;

/// The app that `hit` opens or is a task of.
pub(super) fn app_of(hit: &Hit) -> Option<&str> {
    match &hit.target {
        Target::App(app) | Target::Task { app, .. } => Some(app),
        Target::Window(_)
        | Target::Action(_)
        | Target::Sum(_)
        | Target::Setting(_)
        | Target::File(_)
        | Target::AllFiles(_)
        | Target::Run(_) => None,
    }
}

/// Whether `hit` has a menu: only what is somewhere has one.
pub(super) fn has_menu(hit: &Hit) -> bool {
    match hit.target {
        Target::App(_)
        | Target::Task { .. }
        | Target::Window(_)
        | Target::File(_)
        | Target::Run(_) => true,
        Target::Action(_) | Target::Sum(_) | Target::Setting(_) | Target::AllFiles(_) => false,
    }
}

/// The icon of what the session does, or the desktop.
fn icon_of_action(action: crate::search::Action) -> &'static str {
    use crate::search::Action::{
        DarkTheme, DoNotDisturb, Lock, Restart, Run, ShutDown, SignOut, Sleep, SwitchUser,
    };
    match action {
        Lock => "lock",
        SwitchUser => "system-users",
        SignOut => "go-next",
        Restart => "view-refresh",
        DarkTheme => "paint",
        // The tile's own picture stands for it where one shows.
        DoNotDisturb => "notifications",
        Run => "terminal",
        Sleep | ShutDown => "computer",
    }
}

/// How the name is written of the result that shows large.
fn large_style() -> TextStyle {
    TextStyle::body().size(15.0).weight(dukui::Weight::Semibold)
}

fn picture<C: Commands>(name: &'static str, size: f64) -> Element<C> {
    icon::decorative(name).width(Length::Fixed(size)).height(Length::Fixed(size))
}

/// The folder that the app `id` runs from, if its developer runs it from
/// one: what tells it from the installed app of its name.
fn folder_of(desk: &Desk, id: &str) -> Option<Text> {
    let developed = desk.apps().get(id)?.launcher.developed.as_ref()?;
    let folder = launchers::from_home(&developed.folder, &desk.places().home);
    (!folder.is_empty()).then(|| Text::data(&folder))
}

/// The heading over a group, in small capitals.
fn heading(over: Heading) -> Element<SuperCommand> {
    let words = small_heading(over.capitals()).into_element().accessible_name(over.name());
    row![beside(6.0), words].spacing(0.0).align(Align::End).height(Length::Fixed(22.0))
}

/// Everything in the middle, one under the other.
fn centered(parts: impl IntoIterator<Item = Element<SuperCommand>>) -> Element<SuperCommand> {
    dukui::col(parts.into_iter().enumerate().map(|(at, part)| part.key(at)))
        .spacing(4.0)
        .align(Align::Center)
        .width(Length::Fill)
}

/// What `hit` is called.
fn words_of(hit: &Hit) -> Text {
    match &hit.target {
        Target::AllFiles(typed) => t!("all-files-with", words = Text::data(typed.trim())),
        Target::Run(_) => t!("run-as-command"),
        _ => Text::data(&hit.name),
    }
}

impl SuperMenu {
    /// What stands under the name of `hit`, the best match if `is_best`.
    fn kind(&self, hit: &Hit, is_best: bool) -> Option<Text> {
        let desk = self.desk.get();
        let name = |id: &str| desk.apps().get(id).map(|app| Text::data(&app.launcher.name));
        match &hit.target {
            Target::App(id) => Some(folder_of(&desk, id).unwrap_or_else(|| t!("an-app"))),
            Target::Task { app, .. } => name(app),
            Target::Window(id) => {
                let window = desk.windows().iter().find(|window| window.id == *id)?;
                window.launcher.as_deref().and_then(name).or_else(|| Some(t!("a-window")))
            }
            Target::Action(crate::search::Action::DarkTheme) => {
                Some(if desk.dark() { t!("dark-on") } else { t!("dark-off") })
            }
            Target::Action(crate::search::Action::DoNotDisturb) => {
                Some(if self.notes.get().quiet() { t!("dark-on") } else { t!("dark-off") })
            }
            Target::Action(_) => None,
            // The line is typed into a terminal, unless its program is
            // known to open a window.
            Target::Run(line) => {
                let window = matches!(desk.wanted(line), Wanted::Command(_, false));
                (!window).then(|| t!("in-a-terminal"))
            }
            Target::Setting(id) => desk.place_in_settings(id).map(Text::data),
            Target::File(path) => self.file(path).map(|(item, _)| self.file_line(&item, is_best)),
            Target::AllFiles(_) if self.found.is_partial() => Some(t!("in-atlas-not-all")),
            Target::AllFiles(_) => Some(t!("in-atlas")),
            Target::Sum(_) => Some(t!("sum-hint")),
        }
    }

    /// What the reader calls `row`.
    pub(super) fn result_name(&self, row: &Row) -> Text {
        let name = words_of(&row.hit);
        let kind = self.kind(&row.hit, row.best);
        match (&row.hit.target, kind) {
            // The group of a page alone does not say that it is one.
            (Target::Setting(id), Some(page)) if page_and_row(id).1.is_some() => {
                t!("result-setting-on", name = name, page = page)
            }
            (Target::Setting(_), _) => t!("result-setting", name = name),
            (_, Some(kind)) => t!("result", name = name, kind = kind),
            (_, None) => name,
        }
    }

    /// The icon of `hit`, `size` across.
    fn icon_for(&self, hit: &Hit, side: Side, size: f64) -> Element<SuperCommand> {
        let desk = self.desk.get();
        match &hit.target {
            Target::Action(crate::search::Action::DoNotDisturb) => {
                super::super::own_picture(&desk, Own::Quiet)
                    .width(Length::Fixed(size))
                    .height(Length::Fixed(size))
            }
            Target::Action(action) => picture(icon_of_action(*action), size),
            Target::Run(_) => picture("utilities-terminal", size),
            Target::Sum(_) => picture("accessories-calculator", size),
            Target::AllFiles(_) => picture("edit-find", size),
            Target::File(path) => {
                let file = self.file(path);
                picture(
                    file.map_or("application-octet-stream", |(item, _)| self.file_icon(&item)),
                    size,
                )
            }
            Target::Setting(_) => super::super::app_icon(&desk, Some(menus::SETTINGS), side, size),
            Target::Window(id) => {
                let window = desk.windows().iter().find(|window| window.id == *id);
                let app = window.and_then(|window| window.launcher.as_deref());
                super::super::app_icon(&desk, app, side, size)
            }
            Target::App(app) | Target::Task { app, .. } => {
                super::super::app_icon(&desk, Some(app), side, size)
            }
        }
    }

    /// The results of the search, or that there are none.
    pub(super) fn found(&self) -> Element<SuperCommand> {
        let results = self.menu.results();
        let of = results.len();
        let mut parts: Vec<Element<SuperCommand>> = Vec::new();
        for (at, row) in results.iter().enumerate() {
            if let Some(over) = row.heading {
                parts.push(heading(over).key((at, true)));
            }
            parts.push(self.result(at, row, of).key((at, false)));
        }
        // A command is offered only where nothing is found.
        if !self.menu.finds_anything() && !self.found.are_coming() {
            let words =
                text(t!("nothing-found")).style(TextStyle::body().weight(dukui::Weight::Semibold));
            let words = row![beside(6.0), words].spacing(0.0).align(Align::Center);
            parts.insert(0, words.height(Length::Fixed(28.0)).key((results.len(), true)));
        }
        let list = dukui::col(parts).spacing(UNDER).padding(6.0).width(Length::Fill);
        let list = scroll(list).into_element().height(Length::Fill);
        let large = self.menu.result().map(|at| &results[at].hit);
        let large =
            large.filter(|hit| self.menu.size().large && !matches!(hit.target, Target::Sum(_)));
        let body = match large {
            Some(hit) => row![
                list.width(Length::Fixed(LIST)),
                ground(Ground::Divide, spacer()).width(Length::Fixed(1.0)).height(Length::Fill),
                scroll(self.large_hit(hit)).into_element().width(Length::Fill).height(Length::Fill),
            ]
            .spacing(0.0),
            None => list.width(Length::Fill),
        };
        let groups = self.menu.groups();
        let chips = (!groups.is_empty()).then(|| self.chips(&groups));
        col![chips, body.width(Length::Fill).height(Length::Fill)].spacing(0.0)
    }

    /// The groups to look at alone, and all of them.
    fn chips(&self, groups: &[Group]) -> Element<SuperCommand> {
        let groups = std::iter::once(None).chain(groups.iter().copied().map(Some));
        let chips = groups.map(|group| {
            let item = Item::Group(group);
            let shown = self.menu.only() == group;
            let reached = self.has_chosen(&item);
            let name = self.name_of(&item);
            let face = if reached { Face::Button } else { Face::Item };
            plate(face, name.clone(), SuperCommand::Pick(item.clone(), Key::Enter))
                .reached(shown)
                .holds([row![beside(10.0), text(name), beside(10.0)].spacing(0.0)])
                .height(Length::Fixed(24.0))
                .id(item)
                .key(group)
        });
        ground(Ground::Head, dukui::row(chips).spacing(4.0).padding(6.0)).width(Length::Fill)
    }

    /// The result `row`, which is number `at` of all `of`.
    fn result(&self, at: usize, row: &Row, of: usize) -> Element<SuperCommand> {
        let hit = &row.hit;
        let item = Item::Result(at);
        let opener = self.opener(Face::Item, &item, self.result_name(row), (at + 1, of));
        // The one that shows large stays marked while the keyboard is on
        // what can be done with it.
        let plate = opener.item(self.menu.result() == Some(at), (at + 1, of));
        if let Target::Sum(sum) = &hit.target {
            let sum = text(Text::data(sum)).display().single_line();
            let lines = col![sum, text(t!("sum-hint")).caption()].spacing(0.0);
            return plate
                .holds([row![beside(8.0), lines].spacing(0.0).width(Length::Fill)])
                .width(Length::Fill)
                .height(Length::Fixed(72.0))
                .id(item);
        }
        let style = if row.best {
            TextStyle::body().size(14.0).weight(dukui::Weight::Semibold)
        } else {
            TextStyle::body()
        };
        let name = if let Target::AllFiles(_) = hit.target {
            link(words_of(hit)).into_element()
        } else {
            text(words_of(hit))
                .style(style)
                .marked(hit.matched.iter().cloned(), dukui::Mark::Strong)
                .marked(hit.matched.iter().cloned(), dukui::Mark::Underline)
                .single_line()
                .into_element()
        };
        let kind = self.kind(hit, row.best).map(|kind| text(kind).caption().single_line());
        let words = col![name, kind].spacing(0.0).width(Length::Fill);
        let size = if row.best { Side::Tile.points() } else { ICON };
        let side = if row.best { Side::Tile } else { Side::Bar };
        let inside =
            row![beside(8.0), self.icon_for(hit, side, size), beside(10.0), words, beside(6.0)];
        let target = hit.target.clone();
        let menu = move |menu: &SuperMenu| menu.result_menu(&target);
        let element = plate
            .holds([inside.spacing(0.0).align(Align::Center).width(Length::Fill)])
            .height(Length::Fixed(if row.best { BEST } else { RESULT }));
        let element = match &hit.target {
            Target::App(app) => home::carried(element, app),
            _ => element,
        };
        element.context_menu(menu).id(item).width(Length::Fill)
    }

    /// The menu of a result that opens `target`.
    fn result_menu(&self, target: &Target) -> dukui::menu::Menu<SuperCommand> {
        let desk = self.desk.get();
        let entries = match target {
            Target::File(path) => return self.file_menu(path),
            Target::Window(id) => menus::window(*id),
            Target::App(app) | Target::Task { app, .. } => {
                menus::app(app, desk.apps(), desk.settings(), desk.rules())
            }
            Target::Run(line) => menus::run_line(line),
            Target::Action(_) | Target::Sum(_) | Target::Setting(_) | Target::AllFiles(_) => {
                Vec::new()
            }
        };
        lines::menu(&desk, entries, SuperCommand::Act)
    }

    /// `hit`, large: an app with what can be done with it, or its picture
    /// and its name.
    fn large_hit(&self, hit: &Hit) -> Element<SuperCommand> {
        if let Some(app) = app_of(hit) {
            return self.large_app(app);
        }
        if let Target::File(path) = &hit.target
            && let Some((item, _)) = self.file(path)
        {
            return self.large_file(&item);
        }
        let size = Side::Large.points();
        let name = text(words_of(hit)).style(large_style());
        let name = name.text_align(dukui::TextAlign::Center);
        let kind = self.kind(hit, false).map(|kind| text(kind).caption().into_element());
        let parts = [
            Some(spacer().height(Length::Fixed(18.0))),
            Some(self.icon_for(hit, Side::Large, size)),
            Some(name.max_lines(2).into_element()),
            kind,
        ];
        let actions = matches!(hit.target, Target::Run(_)).then(|| {
            let actions = self.actions.iter().enumerate().map(|(at, line)| self.action(at, line));
            dukui::col(actions).spacing(1.0).width(Length::Fill).into_element()
        });
        let parts = parts.into_iter().chain([actions]).flatten();
        centered(parts).padding(14.0)
    }

    /// The app `id`, large, with what can be done with it.
    fn large_app(&self, id: &str) -> Element<SuperCommand> {
        let desk = self.desk.get();
        let Some(app) = desk.apps().get(id) else { return centered([]) };
        let of = &app.launcher;
        let kind = folder_of(&desk, id).unwrap_or_else(|| {
            if of.version.is_empty() {
                t!("an-app")
            } else {
                t!("an-app-of-version", version = Text::data(&of.version))
            }
        });
        let summary = text(Text::data(&of.summary)).caption().max_lines(2);
        let icon = super::super::app_icon(&desk, Some(id), Side::Large, Side::Large.points());
        let summary = summary.text_align(dukui::TextAlign::Center).into_element();
        self.large_with_acts(
            icon,
            Text::data(&of.name),
            [text(kind).caption().into_element(), summary],
        )
    }

    /// The file `item`, large, with what can be done with it.
    fn large_file(&self, item: &File) -> Element<SuperCommand> {
        let points = Side::Large.points();
        let files = self.files.get();
        let icon = picture(self.file_icon(item), points);
        let icon = pictures::icon_of(item, icon, files.picture(&item.key), points);
        let facts = self
            .file_facts(item)
            .into_iter()
            .map(|fact| text(fact).caption().text_align(dukui::TextAlign::Center).into_element());
        self.large_with_acts(icon, self.file_name(item), facts)
    }

    /// `icon` over `name` and `facts`, with what can be done with what they
    /// are of below.
    fn large_with_acts(
        &self,
        icon: Element<SuperCommand>,
        name: Text,
        facts: impl IntoIterator<Item = Element<SuperCommand>>,
    ) -> Element<SuperCommand> {
        let actions = self.actions.iter().enumerate().map(|(at, line)| self.action(at, line));
        let actions = dukui::col(actions).spacing(1.0).width(Length::Fill);
        let name = text(name).style(large_style()).text_align(dukui::TextAlign::Center);
        let top = [spacer().height(Length::Fixed(4.0)), icon, name.max_lines(2).into_element()];
        let rule = ground(Ground::Rule, spacer()).width(Length::Fill).height(Length::Fixed(13.0));
        centered(top.into_iter().chain(facts).chain([rule, actions])).padding(14.0)
    }

    /// `line`, which is number `at` of what can be done with what shows
    /// large.
    fn action(&self, at: usize, line: &Line) -> Element<SuperCommand> {
        let item = Item::Act(at);
        let name = link(line.words.clone());
        let first = TextStyle::body().weight(dukui::Weight::Semibold);
        let name = if at == 0 { name.style(first) } else { name };
        // The app is large above, so a task of it says that it is more.
        let icon = match line.icon {
            Some(Icon::Set(icon)) => icon,
            Some(Icon::App(_) | Icon::Own(_)) | None => "list-add",
        };
        let inside = row![beside(8.0), picture(icon, 18.0), beside(9.0), name, beside(8.0)];
        self.plate(Face::Item, &item, line.words.clone())
            .holds([inside.spacing(0.0).align(Align::Center).width(Length::Fill)])
            .width(Length::Fill)
            .height(Length::Fixed(ACTION))
            .id(item)
            .key(at)
    }

    /// "App details": the app `id` as a search shows it, with what is known
    /// of it.
    pub(super) fn details(&self, id: &str) -> Element<SuperCommand> {
        let large = self.large_app(id);
        let facts = self.facts_of(id);
        let body = if self.menu.size().large {
            row![large.width(Length::Share(5)), facts.width(Length::Share(4))].spacing(0.0)
        } else {
            col![large, facts.width(Length::Fill)].spacing(0.0)
        };
        let back = row![beside(8.0), self.back()].spacing(0.0).height(Length::Fixed(30.0));
        let body = scroll(body.width(Length::Fill)).into_element().height(Length::Fill);
        col![back.align(Align::End), body].spacing(0.0)
    }

    /// What is known of the app `id`, line under line.
    fn facts_of(&self, id: &str) -> Element<SuperCommand> {
        let desk = self.desk.get();
        let Some(app) = desk.apps().get(id) else { return centered([]) };
        let of = &app.launcher;
        let from = match desk.apps().adder(app) {
            Some(by) => (t!("added-by"), Text::data(&by)),
            None if of.publisher.is_empty() => (t!("publisher"), t!("the-system")),
            None => (t!("publisher"), Text::data(&of.publisher)),
        };
        let whose = if of.everyones { t!("for-everyone") } else { t!("for-you") };
        let mut facts = vec![from, (t!("installed-for"), whose)];
        // What an app added has no version, size or permissions of its own.
        if !of.version.is_empty() {
            facts.insert(1, (t!("version"), Text::data(&of.version)));
        }
        if let Some((of, Facts { size, permissions, .. })) = &self.facts
            && of == id
        {
            facts.push((t!("size"), format::bytes(*size)));
            let lets = permissions.join("\n");
            let lets = if lets.is_empty() { t!("no-permissions") } else { Text::data(&lets) };
            facts.push((t!("permissions"), lets));
        }
        let facts = facts.into_iter().enumerate().map(|(at, (name, fact))| {
            col![text(name).caption(), text(fact)].spacing(0.0).width(Length::Fill).key(at)
        });
        dukui::col(facts).spacing(10.0).padding(14.0)
    }
}
