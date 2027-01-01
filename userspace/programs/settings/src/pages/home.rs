// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Home, the first page: the computer in a line, what needs the person, what
//! was changed lately and the pages used last.
//!
//! It has no settings of its own, so it has no rows: the window draws it with
//! [`view`]. [`Facts`] are what it says of the computer, read as the page is
//! gone to. A line of "Needs you" that is missing means that its file said
//! nothing: see [`Facts::read`].

use std::fs::{self, File};
use std::io::Read as _;
use std::path::Path;
use std::time::{Duration, SystemTime};

use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::{BadgeTone, Text, Weight, t};
use file_kit::drives::Room;

use crate::changed::{Line, lines};
use crate::computer::{Computer, has_battery};
use crate::last::Last;
use crate::look::{Face, press, title};
use crate::pages::power::has_lid;
use crate::pages::{Group, Page, services};
use crate::store::Store;
use crate::window::WindowCommand;

/// The page's ID.
pub(crate) const ID: &str = "home";

/// What the address of the page of every change is, after [`ID`].
pub(crate) const ALL: &str = "all";

/// How many changes the page itself shows.
const NEWEST: usize = 4;

/// How many lines "Needs you" has at the most.
const NEEDS_MOST: usize = 3;

/// The computer's picture across, and the room to its name.
const PICTURE: f64 = 48.0;
const BETWEEN: f64 = 12.0;

/// The most bytes read of one of the computer's files.
const READ_MOST: u64 = 64 * 1024;

/// The most disks looked at.
const DISKS_MOST: usize = 64;

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Home,
    title: || t!("page-home"),
    words: || t!("words-home"),
    spot: |its| (its == ALL).then(|| ALL.to_owned()),
    steps: |_, _| vec![t!("home-all")],
    footed: false,
    ..Page::PLAIN
};

/// Something that needs the person.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    /// The system's update waits for a restart, for which the person may ask
    /// if they are an administrator.
    Update {
        /// Whether they are one.
        may_restart: bool,
    },
    /// The disk of this name says that it is failing.
    Failing(String),
    /// The system's disk is nearly full.
    Full,
}

/// What Home says of the computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// When they were read, which "Today" and "Yesterday" count from.
    pub(crate) now: DateTime,
    /// The computer's name.
    name: Option<String>,
    /// The system's name and version.
    version: Option<String>,
    /// The computer's model.
    model: Option<String>,
    /// The room of the system's disk.
    room: Option<Room>,
    /// Whether it has a battery or a lid.
    portable: bool,
    /// What needs the person, the most pressing first.
    needs: Vec<Need>,
    /// The last changes that services keep themselves.
    by_services: Vec<Line>,
}

fn text_of(path: &Path) -> Option<String> {
    let mut said = String::new();
    File::open(path).ok()?.take(READ_MOST).read_to_string(&mut said).ok()?;
    Some(said)
}

/// The value of `key` in the os-release `said`.
fn released(said: &str, key: &str) -> Option<String> {
    let value = said.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
    value.map(|value| value.trim_matches('"').to_owned()).filter(|value| !value.is_empty())
}

/// The disks of which diskhealth(8) says that they are failing, by their
/// models or their names.
fn failing(folder: &Path) -> Vec<String> {
    let Ok(files) = fs::read_dir(folder) else { return Vec::new() };
    let said = |path: &Path| {
        let disk: serde_json::Value = serde_json::from_str(&text_of(path)?).ok()?;
        if disk.get("verdict")?.as_str()? != "failing" {
            return None;
        }
        let word = |key: &str| disk.get(key)?.as_str().map(str::to_owned);
        word("model").or_else(|| word("disk"))
    };
    let mut all: Vec<String> =
        files.flatten().take(DISKS_MOST).filter_map(|file| said(&file.path())).collect();
    all.sort();
    all
}

impl Facts {
    /// What is known before the computer's files are read.
    pub(crate) fn unread(computer: &Computer) -> Facts {
        Facts {
            now: DateTime::from(SystemTime::now()),
            name: computer.host.clone().filter(|name| !name.is_empty()),
            version: None,
            model: None,
            room: None,
            portable: false,
            needs: Vec::new(),
            by_services: Vec::new(),
        }
    }

    /// Reads them. An update's line comes from updated(8)'s list, a failing
    /// disk's from diskhealth(8) and a full one's from statvfs(3). It reads
    /// files and asks services, so it is for a thread that does not draw.
    pub(crate) fn read(computer: &Computer) -> Facts {
        let room = (computer.drives.room)(Path::new("/"));
        let release = text_of(&computer.release).unwrap_or_default();
        let version = released(&release, "PRETTY_NAME");
        let model = text_of(&computer.model).map(|model| model.trim().to_owned());
        let update = settings_file::updates::waits(&computer.updates);
        let needs = failing(&computer.disk_health)
            .into_iter()
            .map(Need::Failing)
            .chain(room.is_some_and(Room::is_nearly_full).then_some(Need::Full))
            .chain(update.then(|| Need::Update {
                may_restart: computer.is_administrator(sysapi::process::uid()),
            }));
        Facts {
            version,
            model: model.filter(|model| !model.is_empty()),
            room,
            portable: has_battery(&computer.power_supply) || has_lid(&computer.inputs),
            needs: needs.take(NEEDS_MOST).collect(),
            by_services: services::lines(computer),
            ..Facts::unread(computer)
        }
    }

    fn head(&self) -> Element<WindowCommand> {
        let room = self.room.map(|room| {
            let (free, total) = (format::file_size(room.free), format::file_size(room.total));
            t!("home-room", free = free, total = total)
        });
        let parts = [self.version.as_deref(), self.model.as_deref()];
        let parts = parts.into_iter().flatten().map(Text::data).chain(room);
        let parts = parts.enumerate().map(|(at, part)| {
            let part = if at == 0 { part } else { t!("home-then", part = part) };
            text(part).caption().into_element().key(at)
        });
        let name = self.name.as_deref().map_or_else(|| t!("home-computer"), Text::data);
        let strong = TextStyle::body().weight(Weight::Semibold);
        let words = col![
            text(name).style(strong).key("name"),
            wrap(parts.collect::<Vec<_>>()).key("facts")
        ]
        .spacing(2.0)
        .read_as_one();
        let kind = if self.portable { "computer-laptop" } else { "computer" };
        let square = Length::Fixed(PICTURE);
        let picture = decorative(kind).width(square).height(square);
        row![picture, words.width(Length::Fill)].spacing(BETWEEN).align(Align::Center)
    }

    fn needs(&self) -> Option<Element<WindowCommand>> {
        if self.needs.is_empty() {
            return None;
        }
        let line = |need: &Need| {
            let storage = || {
                button(WindowCommand::ShowStorage)
                    .accessible_name(t!("home-show-storage"))
                    .into_element()
            };
            let (icon, what, more, act) = match need {
                Need::Update { may_restart } => {
                    let restart = || button(WindowCommand::AskRestart).into_element();
                    let (what, more) = (t!("home-update"), t!("home-update-more"));
                    ("view-refresh", what, more, may_restart.then(restart))
                }
                Need::Failing(disk) => (
                    "drive-harddisk",
                    t!("home-failing", disk = Text::data(disk)),
                    t!("home-failing-more"),
                    Some(storage()),
                ),
                Need::Full => {
                    ("drive-harddisk", t!("home-full"), t!("home-full-more"), Some(storage()))
                }
            };
            let words = col![text(what), text(more).caption()].spacing(2.0).read_as_one();
            let line = box_line(words).icon(decorative(icon));
            if let Some(act) = act { line.at_end(act) } else { line }
        };
        let heading = heading(t!("home-needs")).key("heading");
        let lines = line_box(self.needs.iter().map(line)).key("lines");
        Some(col![heading, lines].spacing(8.0))
    }
}

/// A heading of a part of the page.
fn heading(words: Text) -> Element<WindowCommand> {
    title(words, TextStyle::body().weight(Weight::Semibold), 2).into_element()
}

/// When something was, as the person says it.
fn when(at: u64, now: DateTime) -> Text {
    let at = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(at));
    format::when(DateTime::from(at.unwrap_or(SystemTime::UNIX_EPOCH)), now)
}

/// What a line says of the setting `at`: its page, its name and its values.
fn said(line: &Line, at: usize) -> Text {
    let what = &line.what[at];
    let (title, words) = (what.title.clone(), what.words.clone());
    let page = what.page.and_then(Page::named).map(|page| (page.title)());
    // Without its values it is a sentence of its own, which colons part.
    let something = words == t!("lately-something");
    match page {
        Some(page) if page != title && something => {
            t!("home-something-in", page = page, what = title)
        }
        _ if something => t!("home-something", what = title),
        Some(page) if page != title => {
            t!("home-change-in", page = page, what = title, words = words)
        }
        _ => t!("home-change", what = title, words = words),
    }
}

/// All that a line changed in one sentence, for a list with a line for each go.
pub(super) fn said_whole(line: &Line) -> Text {
    match line.what.len() {
        0 => t!("lately-something"),
        1 => said(line, 0),
        all => t!("home-and-more", change = said(line, 0), count = all - 1),
    }
}

/// One change as a line of a box.
fn change(line: &Line, now: DateTime) -> BoxLine<WindowCommand> {
    let first = text(said(line, 0)).into_element().key("first");
    let more = (line.what.len() > 1).then(|| {
        let others = u32::try_from(line.what.len() - 2).unwrap_or(u32::MAX);
        let words = if others == 0 {
            said(line, 1)
        } else {
            t!("home-and-more", change = said(line, 1), count = others)
        };
        text(words).caption().into_element().key("more")
    });
    let words = col(std::iter::once(first).chain(more)).spacing(2.0).read_as_one();
    let who = if line.client.is_some() {
        badge(line.who.clone()).tone(BadgeTone::Highlighted).into_element()
    } else {
        text(line.who.clone()).caption().into_element()
    };
    let name = t!("home-put-back-of", what = line.what[0].title.clone());
    let back = match line.service {
        _ if !line.can_go_back => WindowCommand::Stays { of_computer: line.of_computer },
        Some(service) => WindowCommand::TurnBack(service),
        None => WindowCommand::Store(line.put_back()),
    };
    let back = button(back).accessible_name(name).into_element();
    let when = text(when(line.at, now)).caption();
    box_line(words).icon(decorative(line.icon)).beside(who).beside(when).at_end(back)
}

/// The page of every change, or the page itself.
pub(crate) fn view(
    store: &Store,
    last: &Last,
    facts: &Facts,
    all: bool,
) -> Vec<Element<WindowCommand>> {
    let changes = services::among(lines(store), &facts.by_services);
    let shown = if all { changes.len() } else { NEWEST };
    let listed = (!changes.is_empty())
        .then(|| line_box(changes.iter().take(shown).map(|line| change(line, facts.now))));
    if all {
        let none =
            changes.is_empty().then(|| text(t!("home-no-changes")).into_element().key("none"));
        return listed.map(|listed| listed.key("changes")).into_iter().chain(none).collect();
    }
    let mut page = vec![facts.head().key("computer")];
    page.extend(facts.needs().map(|needs| needs.key("needs")));
    if let Some(listed) = listed {
        let every = press(Face::Link, t!("home-all"), WindowCommand::Changes);
        let part = col![
            heading(t!("home-changed")).key("changed"),
            listed.key("changes"),
            row![every].key("all")
        ];
        page.push(part.spacing(8.0).key("lately"));
    }
    let recent: Vec<&Page> = last.recent.iter().filter_map(|id| Page::named(id)).collect();
    if !recent.is_empty() {
        let pills = recent.iter().map(|page| {
            button(WindowCommand::Go(page.id))
                .pill(page.group.icon())
                .content(text((page.title)()).style(TextStyle::caption()))
                .accessible_name((page.title)())
                .key(page.id)
        });
        let forget = press(Face::Link, t!("home-forget"), WindowCommand::Forget);
        let part = col![
            heading(t!("home-recent")).key("recent"),
            wrap(pills.collect::<Vec<_>>()).spacing(Space::Tight).key("pills"),
            row![forget].key("forget")
        ];
        page.push(part.spacing(8.0).key("last"));
    }
    page
}
