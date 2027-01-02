// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the page looks: the kinds in a box from the title to the page's foot
//! with the apps of one beside it, or in a narrow window the kinds first and
//! the apps of the one that was opened on a page of their own; and "May use"
//! of one app. What an app is called and why it asks are a stranger's words:
//! each stands by itself, and the app's reason in quotation marks.

use dukui::format::{self, DateStyle};
use dukui::icon::{decorative, icon};
use dukui::prelude::*;
use dukui::system::today;
use dukui::{Dialog, Weight};
use launchers::adds::Adds;
use launchers::permitted::{App, Permission, Permitted, Stands, When};

use super::kinds::{KEYS, KINDS, Kind, kind_of, named, what, which};
use super::{Asks, ID, Of, Permissions, PermissionsCommand, asking, holders};
use crate::look::title;
use crate::pages::installed::{self, keys_asked};
use crate::window::AROUND;

/// The widest page that shows the kinds and the apps one after the other.
const NARROW: f64 = 600.0;

/// How wide the box of the kinds is, and the room between it and the apps.
const LIST: f64 = 252.0;
const BETWEEN: f64 = 14.0;

/// How large an app's picture is in a line, and in a question about it.
const PICTURE: f64 = 20.0;
const LARGE: f64 = 32.0;

/// How far apart the parts of the page are.
const APART: f64 = 10.0;

/// The kinds beside the apps of one, both as high as the room.
struct Beside;

impl Layout for Beside {
    fn size(&self, room: Constraints, _children: &mut Children<'_>) -> Size {
        room.fit(Size::new(room.max_width(), room.max_height()))
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let rest = (bounds.width() - LIST - BETWEEN).max(0.0);
        let sizes = [LIST, rest].map(|wide| Size::new(wide, bounds.height()));
        for (child, size) in sizes.into_iter().enumerate() {
            children.measure(child, Constraints::tight(size));
        }
        children.place(0, bounds.origin, sizes[0]);
        children.place(1, Point::new(bounds.left() + LIST + BETWEEN, bounds.top()), sizes[1]);
    }
}

/// A day as a line says it: "today", or the month and the day, with the year
/// where it is another. `is_long` has the month's whole name.
fn day(day: &str, is_long: bool) -> Option<Text> {
    let (day, today) = (day.parse::<Date>().ok()?, today());
    Some(if day == today {
        t!("permissions-today")
    } else if day.year() != today.year() {
        format::date(day, if is_long { DateStyle::Long } else { DateStyle::Medium })
    } else if is_long {
        format::long_month_day(day)
    } else {
        format::month_day(day)
    })
}

/// Where `app` stands with `permission`: when it used it last, or what the
/// person said. What bundled does not count the use of says when the app was
/// opened last.
fn stands(app: &App, permission: &Permission, is_long: bool) -> Option<Text> {
    let on = |its: &Option<String>| day(its.as_deref()?, is_long);
    if permission.keeps {
        return Some(t!("permissions-keeps"));
    }
    if permission.fixed.is_some() {
        return None;
    }
    match permission.stands {
        Stands::Once => Some(t!("permissions-once")),
        Stands::NotAsked => Some(t!("permissions-not-asked")),
        Stands::Refused => Some(match on(&permission.since).filter(|_| !is_long) {
            Some(day) => t!("permissions-asked", day = day),
            None => t!("permissions-said-no"),
        }),
        Stands::Installed | Stands::Allowed => {
            // The very names whose use bundled counts.
            let is_counted = matches!(&*permission.name, "screen.capture" | "input.control");
            let used = on(&permission.used).map(|day| t!("permissions-used", day = day));
            used.or_else(|| {
                if is_counted {
                    return Some(t!("permissions-not-used"));
                }
                on(&app.opened).map(|day| t!("permissions-opened", day = day))
            })
        }
    }
}

/// What the reader calls the box of `permission` in a list of apps.
fn spoken(app: &App, permission: &Permission) -> Text {
    let name = Text::data(&app.name);
    match which(permission) {
        Some(which) => t!("permissions-allowed-what", app = name, what = which),
        None => t!("permissions-allowed-to", app = name),
    }
}

/// The picture of `kind`, or of the folder that `permission` is about.
fn picture_of(permission: &Permission) -> &'static str {
    let folder = permission.words.first().and_then(|word| word.split_once('='));
    match (&*permission.name, folder.map(|(name, _)| name)) {
        ("files.folder", Some("documents")) => "folder-documents",
        ("files.folder", Some("downloads")) => "folder-download",
        ("files.folder", Some("music")) => "folder-music",
        ("files.folder", Some("pictures")) => "folder-pictures",
        ("files.folder", Some("videos")) => "folder-videos",
        ("files.volumes", _) => "drive-removable-media-usb",
        ("files.shared", _) => "folder-publicshare",
        ("files.home", _) => "user-home",
        (name, _) => kind_of(name).map_or("preferences-system", |kind| kind.icon),
    }
}

impl Permissions {
    pub(super) fn drawn(&self) -> Element<PermissionsCommand> {
        let shows = match &self.of {
            Of::App(id) => self.may_use(id),
            Of::Kinds(_) => responsive(Permissions::page).height(Length::Fill),
        };
        shows.dialog(self.question())
    }

    /// The app's own picture, or the plain one until it is there.
    fn picture(&self, id: &str, size: f64) -> Element<PermissionsCommand> {
        installed::picture(self.pictures.get(id).and_then(Option::as_ref), id, size)
    }

    /// The box of `permission` of `app`, which `name` tells the reader what it
    /// is for, or the lock where nobody can give it.
    fn tick(
        app: &App,
        permission: &Permission,
        name: Text,
        is_bare: bool,
    ) -> Element<PermissionsCommand> {
        if permission.fixed.is_some() {
            return icon("lock", t!("permissions-locked"));
        }
        let (id, its) = (app.id.clone(), permission.name.clone());
        let allow = move |on| PermissionsCommand::Allow(id.clone(), its.clone(), on);
        let tick = toggle(permission.stands.gives(), allow);
        if is_bare { tick.bare() } else { tick }.accessible_name(name)
    }

    /// The page in `room`, of the kind that the window is at, or of all of
    /// them.
    fn page(&self, room: Room) -> Element<PermissionsCommand> {
        let opened = match &self.of {
            Of::Kinds(place) => place.get().on(ID).flatten().and_then(named),
            Of::App(_) => None,
        };
        let is_narrow = room.width() <= NARROW;
        let opened = opened.filter(|_| is_narrow);
        let name = opened.map_or_else(|| t!("permissions"), |its| (its.called)());
        let heading = title(name, TextStyle::heading().size(18.0), 1).into_element();
        let about = text(t!("permissions-what")).caption();
        let body = match &self.heard {
            None => text(t!("permissions-asking")).into_element(),
            Some(Err(why)) => status_page("dialog-warning", t!("permissions-silent"))
                .description(Text::data(why))
                .command(PermissionsCommand::Again)
                .into_element(),
            Some(Ok(permitted)) if is_narrow => {
                let page = match opened {
                    Some(kind) => {
                        let all = title(t!("permissions-all-apps"), subtitle(), 2);
                        let its = self.apps_of(kind, permitted, true);
                        col![heading, its, all, Self::idle(permitted)]
                    }
                    None => col![heading, about, self.list(permitted)],
                };
                return scroll(page.spacing(APART).padding(AROUND))
                    .height(Length::Fill)
                    .key(opened.map(|kind| kind.id));
            }
            Some(Ok(permitted)) => self.beside(permitted),
        };
        let page = col![heading, about, body.height(Length::Fill)];
        page.spacing(APART).padding(AROUND).height(Length::Fill)
    }

    /// The kinds as lines that lead each to its own page.
    fn list(&self, permitted: &Permitted) -> Element<PermissionsCommand> {
        let lines = KINDS.iter().map(|kind| {
            box_line(text((kind.called)()))
                .icon(decorative(kind.icon))
                .at_end(text(self.counted(kind, permitted)).caption())
                .on_choose(PermissionsCommand::Open(kind.id))
                .key(kind.id)
        });
        line_box(lines).into_element()
    }

    /// The kinds with the apps of the chosen one beside them.
    fn beside(&self, permitted: &Permitted) -> Element<PermissionsCommand> {
        let name = title((self.kind.called)(), subtitle(), 2);
        let apps = col![name, self.apps_of(self.kind, permitted, false)].spacing(APART);
        let apps = scroll(apps).height(Length::Fill).key(self.kind.id);
        let about = col![apps, Self::idle(permitted)].spacing(APART).height(Length::Fill);
        let list = responsive(Permissions::list_beside);
        layout(Beside, [list.key("kinds"), about.key("apps")]).height(Length::Fill)
    }

    /// The kinds to choose one of, in a box that is at least as high as its
    /// `room`.
    fn list_beside(&self, room: Room) -> Element<PermissionsCommand> {
        let Some(Ok(permitted)) = &self.heard else { return Element::empty() };
        let its = |id: &String| named(id).unwrap_or(self.kind);
        let list = choice(self.kind.id.to_owned(), PermissionsCommand::Kind)
            .of(KINDS.iter().map(|kind| kind.id.to_owned()))
            .label(move |id| (its(id).called)())
            .listed()
            .icon(move |id| its(id).icon)
            .trailing(move |id| self.counted(its(id), permitted))
            .accessible_name(t!("permissions-kind"))
            .min_height(room.height());
        scroll(list).height(Length::Fill).into_element()
    }

    /// Whether what an app was allowed is taken back when nobody opens it.
    fn idle(permitted: &Permitted) -> Element<PermissionsCommand> {
        toggle(permitted.takes_back_idle, PermissionsCommand::Idle).into_element()
    }

    /// What `kind` lets an app do, and the apps that ask for it. In a narrow
    /// window each line has its parts one under the other.
    fn apps_of(
        &self,
        kind: &Kind,
        permitted: &Permitted,
        is_narrow: bool,
    ) -> Element<PermissionsCommand> {
        let says = text((kind.says)()).filled_in_strong();
        if kind.id == KEYS {
            return col![says, self.keys(is_narrow), text((kind.after)()).caption()].spacing(APART);
        }
        let asking = asking(&permitted.apps, kind);
        if asking.is_empty() {
            let none = if kind.is_system_only {
                t!("permissions-system-only-says")
            } else {
                t!("permissions-nobody-asks")
            };
            return col![says, text(none).caption()].spacing(APART);
        }
        let lines = asking.into_iter().map(|(app, permission)| {
            let caption = |words: Text| text(words).caption();
            let name = text(Text::data(&app.name)).max_lines(2);
            let which = which(permission).map(caption);
            let fixed = permission.fixed.as_ref().map(|why| caption(Text::data(why)));
            let used = stands(app, permission, is_narrow).map(caption);
            let key = (app.id.clone(), permission.name.clone());
            let tick = Self::tick(app, permission, spoken(app, permission), !is_narrow);
            let line = if is_narrow {
                box_line(col![name, which, fixed, used, tick].spacing(Space::Tight))
            } else {
                let used = used.map_or_else(Element::empty, IntoElement::into_element);
                box_line(col![name, which, fixed].spacing(2.0)).beside(used).at_end(tick)
            };
            line.icon(self.picture(&app.id, PICTURE)).key(key)
        });
        let all = button(PermissionsCommand::TakeAll);
        let after = text((kind.after)()).caption();
        col![says, line_box(lines), row![all], after].spacing(APART)
    }

    /// The keys that the apps ask to have everywhere, a line each.
    fn keys(&self, is_narrow: bool) -> Element<PermissionsCommand> {
        let store = self.store.get();
        let mut apps: Vec<_> = store.adds().iter().collect();
        apps.sort_by(|a, b| collate::compare(&a.name, &b.name));
        let lines = apps.into_iter().flat_map(|adds| {
            let its = keys_asked(&store, adds).into_iter();
            its.map(move |(key, is_given)| (adds, key, is_given))
        });
        let lines: Vec<_> = lines
            .map(|(adds, key, is_given)| {
                let (app, id) = (Text::data(&adds.name), adds.said_id());
                let (shows, does) = (Text::data(&key.shows), Text::data(&key.does));
                let what = t!("installed-key", keys = shows, does = does);
                let name = t!("permissions-allowed-what", app = app.clone(), what = what.clone());
                let row = (adds.id.clone(), key.command.clone());
                let allow = move |on| PermissionsCommand::Key(id.clone(), key.clone(), on);
                let tick = toggle(is_given, allow);
                let (app, what) = (text(app).max_lines(2), text(what).caption());
                let line = if is_narrow {
                    let tick = tick.accessible_name(name);
                    box_line(col![app, what, tick].spacing(Space::Tight))
                } else {
                    let tick = tick.bare().accessible_name(name);
                    box_line(col![app, what].spacing(2.0)).at_end(tick)
                };
                line.icon(self.picture(&adds.id, PICTURE)).key(row)
            })
            .collect();
        if lines.is_empty() {
            return text(t!("permissions-nobody-asks")).caption().into_element();
        }
        line_box(lines).into_element()
    }

    /// What the app `id` asks for, under the heading "May use".
    fn may_use(&self, id: &str) -> Element<PermissionsCommand> {
        let heading = title(t!("installed-may-use"), subtitle(), 2);
        let app = match &self.heard {
            None => return Element::empty(),
            Some(Err(why)) => {
                let why = t!("permissions-silent-why", why = Text::data(why));
                let bar = info_bar(InfoKind::Warning, why).command(PermissionsCommand::Again);
                return col![heading, bar].spacing(8.0);
            }
            Some(Ok(permitted)) => permitted.apps.iter().find(|app| app.id == id),
        };
        let Some(app) = app.filter(|app| !app.permissions.is_empty()) else {
            return col![heading, text(t!("installed-asks-nothing")).caption()].spacing(8.0);
        };
        let place = |its: &&Permission| {
            let of_kind = |kind: &Kind| kind.names.contains(&&*its.name);
            KINDS.iter().position(of_kind).unwrap_or(KINDS.len())
        };
        let mut all: Vec<&Permission> = app.permissions.iter().collect();
        all.sort_by_key(place);
        let lines = all.into_iter().map(|permission| {
            let what = what(permission);
            let quoted = |why: &String| text(t!("installed-why", why = Text::data(why))).caption();
            let why = permission.why.as_ref().map(quoted);
            let fixed = permission.fixed.as_ref().map(|why| text(Text::data(why)).caption());
            let used = stands(app, permission, true);
            let used = used.map_or_else(Element::empty, |used| text(used).caption().into_element());
            box_line(col![text(what.clone()), why, fixed].spacing(2.0))
                .icon(decorative(picture_of(permission)))
                .beside(used)
                .at_end(Self::tick(app, permission, what, true))
                .key(permission.name.clone())
        });
        let ends = text(t!("installed-ends")).caption();
        col![heading, line_box(lines), ends].spacing(8.0)
    }

    /// Asks when to take back what an app has to close for.
    fn question(&self) -> Option<Dialog<PermissionsCommand>> {
        let asks: &Asks = self.asks.as_ref()?;
        let closing = self.closing(asks);
        let &(app, permission) = closing.first()?;
        let mut ids: Vec<&str> = closing.iter().map(|(app, _)| &*app.id).collect();
        ids.dedup();
        let name = Text::data(&app.name);
        let asked = if ids.len() > 1 {
            let kind = kind_of(&permission.name).unwrap_or(self.kind);
            task_dialog(t!("permissions-apps-close", count = ids.len()))
                .icon(kind.icon)
                .content(t!("permissions-apps-close-says", what = (kind.called)()))
        } else {
            let what = which(permission).unwrap_or_else(|| what(permission));
            task_dialog(t!("permissions-app-closes", app = name))
                .picture(self.picture(&app.id, LARGE))
                .content(t!("permissions-app-closes-says", what = what))
        };
        let asked =
            asked.filled_in_strong().button(PermissionsCommand::Answer(When::Now)).primary();
        let asked = asked.button(PermissionsCommand::Answer(When::AsItCloses));
        Some(asked.on_cancel(PermissionsCommand::Keep))
    }

    /// How many of the apps have `kind`, as the list says it.
    fn counted(&self, kind: &Kind, permitted: &Permitted) -> Text {
        let count = if kind.id == KEYS {
            let store = self.store.get();
            let has = |adds: &&Adds| keys_asked(&store, adds).iter().any(|(_, is_given)| *is_given);
            store.adds().iter().filter(has).count()
        } else {
            holders(&permitted.apps, kind)
        };
        match count {
            0 if kind.is_system_only => t!("permissions-system-only"),
            count => t!("permissions-counted", count = count),
        }
    }

    /// Whether the app, on its own page, asks for the permission `name`.
    pub(in crate::pages) fn asks_for(&self, name: &str) -> bool {
        matches!(&self.of, Of::App(id) if super::asked_by(self.apps(), id, name).is_some())
    }

    /// The day the app was opened last, as its own page says it.
    pub(in crate::pages) fn opened(&self) -> Option<Text> {
        let Of::App(id) = &self.of else { return None };
        let app = self.apps().iter().find(|app| app.id == *id)?;
        day(app.opened.as_deref()?, true).map(|day| t!("permissions-opened", day = day))
    }
}

/// How the words over the apps of a kind look.
fn subtitle() -> TextStyle {
    TextStyle::body().weight(Weight::Semibold)
}
