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
use dukui::layout::{Children, Layout, Point, Rect, Size};
use dukui::prelude::*;
use dukui::widget::Constraints;
use dukui::{BadgeTone, Text, Weight, t};
use file_kit::drives::Room;

use crate::changed::{Line, lines};
use crate::computer::{Computer, has_battery};
use crate::last::Last;
use crate::look::{Face, Ground, press, title};
use crate::pages::power::has_lid;
use crate::pages::{Group, Page};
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

/// The computer's picture across, a line's icon, and the room between them.
const PICTURE: f64 = 48.0;
const ICON: f64 = 24.0;
const BETWEEN: f64 = 12.0;

/// The least room of a line's words beside who and when: under it, those
/// two stand under the words.
const WORDS_LEAST: f64 = 220.0;

/// The most bytes read of one of the computer's files.
const READ_MOST: u64 = 64 * 1024;

/// The most disks looked at.
const DISKS_MOST: usize = 64;

pub(super) const PAGE: Page = Page {
    id: ID,
    group: Group::Home,
    title: || t!("page-home"),
    words: || t!("words-home"),
    ..Page::PLAIN
};

/// Something that needs the person.
#[derive(Clone, Debug, PartialEq)]
pub enum Need {
    /// The system's update waits for a restart.
    Update,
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
        }
    }

    /// Reads them. An update's line comes from updated(8)'s list, a failing
    /// disk's from diskhealth(8) and a full one's from statvfs(3). It reads
    /// files, so it is for a thread that does not draw.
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
            .chain(update.then_some(Need::Update));
        Facts {
            version,
            model: model.filter(|model| !model.is_empty()),
            room,
            portable: has_battery(&computer.power_supply) || has_lid(&computer.inputs),
            needs: needs.take(NEEDS_MOST).collect(),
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
        row![picture(kind, PICTURE), words.width(Length::Fill)]
            .spacing(BETWEEN)
            .align(Align::Center)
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
                Need::Update => ("view-refresh", t!("home-update"), t!("home-update-more"), None),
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
            Boxed {
                icon,
                words,
                who: Element::empty(),
                when: Element::empty(),
                act: act.unwrap_or_else(Element::empty),
            }
        };
        let heading = heading(t!("home-needs")).key("heading");
        let lines = boxed(self.needs.iter().map(line)).key("lines");
        Some(col![heading, lines].spacing(8.0))
    }
}

/// `name`, an icon of the system's, as large as `points`.
fn picture(name: &str, points: f64) -> Element<WindowCommand> {
    decorative(name).width(Length::Fixed(points)).height(Length::Fixed(points))
}

/// A heading of a part of the page.
fn heading(words: Text) -> Element<WindowCommand> {
    title(words, TextStyle::body().weight(Weight::Semibold), 2).into_element()
}

/// One line of a box.
struct Boxed {
    icon: &'static str,
    words: Element<WindowCommand>,
    who: Element<WindowCommand>,
    when: Element<WindowCommand>,
    act: Element<WindowCommand>,
}

/// How many children of [`Columns`] a line is made of.
const CELLS: usize = 5;

/// The lines in one card, with a hairline between two, and their parts in
/// columns that line up.
fn boxed(lines: impl Iterator<Item = Boxed>) -> Element<WindowCommand> {
    let mut cells = Vec::new();
    let mut count = 0;
    for (at, line) in lines.enumerate() {
        let parts =
            [picture(line.icon, ICON), line.words, line.who, line.when, line.act].into_iter();
        cells.extend(parts.enumerate().map(|(cell, part)| part.key((at, cell))));
        count = at + 1;
    }
    let rules = (1..count).map(|at| {
        let line = Element::empty().height(Length::Fixed(1.0)).width(Length::Fill);
        Ground::Line.under(line).key((at, CELLS))
    });
    cells.extend(rules);
    Ground::Card.under(layout(Columns { lines: count }, cells))
}

/// Lines of icon, words, who, when and button, each part as wide in every
/// line. In too little room who and when stand under the words.
struct Columns {
    lines: usize,
}

/// Where the parts of the lines go: each cell, and the whole height.
struct Plan {
    cells: Vec<(usize, Point, Size)>,
    high: f64,
}

impl Columns {
    fn plan(&self, width: f64, children: &mut Children<'_>) -> Plan {
        let any = Constraints::loose(Size::new(f64::INFINITY, f64::INFINITY));
        let capped = Constraints::loose(Size::new(width * 0.28, f64::INFINITY));
        let mut natural = Vec::new();
        for line in 0..self.lines {
            let first = line * CELLS;
            natural.push([
                children.measure(first + 2, capped),
                children.measure(first + 3, any),
                children.measure(first + 4, any),
            ]);
        }
        let widest = |at: usize| natural.iter().map(|sizes| sizes[at].width).fold(0.0, f64::max);
        let (who, when, act) = (widest(0), widest(1), widest(2));
        let after = |wide: f64| if wide > 0.0 { wide + BETWEEN } else { 0.0 };
        let start = BETWEEN + ICON + BETWEEN;
        let end = width - BETWEEN;
        let beside = end - start - after(who) - after(when) - after(act);
        let wide = beside >= WORDS_LEAST.max(2.0 * when);
        let room = if wide { beside } else { (end - start - after(act)).max(0.0) };
        let mut cells = Vec::new();
        let mut top = 0.0;
        for (line, [its_who, its_when, its_act]) in natural.into_iter().enumerate() {
            let first = line * CELLS;
            if line > 0 {
                let rule = Size::new(width, 1.0);
                let index = self.lines * CELLS + line - 1;
                children.measure(index, Constraints::tight(rule));
                cells.push((index, Point::new(0.0, top), rule));
                top += 1.0;
            }
            let words =
                children.measure(first + 1, Constraints::loose(Size::new(room, f64::INFINITY)));
            let both = its_who.width > 0.0 && its_when.width > 0.0;
            let one_row = its_who.width + if both { BETWEEN } else { 0.0 } + its_when.width <= room;
            let under = match (wide, one_row) {
                (true, _) => 0.0,
                (false, true) => its_who.height.max(its_when.height),
                (false, false) => its_who.height + its_when.height,
            };
            let text = words.height + under + if under > 0.0 { 4.0 } else { 0.0 };
            let high = text.max(its_act.height).max(ICON) + 2.0 * 8.0;
            let middle = |size: Size| top + (high - size.height) / 2.0;
            let icon = Size::new(ICON, ICON);
            children.measure(first, Constraints::tight(icon));
            cells.push((first, Point::new(BETWEEN, middle(icon)), icon));
            let above = top + (high - text) / 2.0;
            cells.push((first + 1, Point::new(start, above), words));
            if wide {
                let left = start + room + BETWEEN;
                cells.push((first + 2, Point::new(left, middle(its_who)), its_who));
                let left = left + after(who);
                cells.push((first + 3, Point::new(left, middle(its_when)), its_when));
            } else {
                let below = above + words.height + 4.0;
                cells.push((first + 2, Point::new(start, below), its_who));
                let at = if one_row {
                    Point::new(start + after(its_who.width), below)
                } else {
                    Point::new(start, below + its_who.height)
                };
                cells.push((first + 3, at, its_when));
            }
            cells.push((first + 4, Point::new(end - its_act.width, middle(its_act)), its_act));
            top += high;
        }
        Plan { cells, high: top }
    }
}

impl Layout for Columns {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let width = room.max_width();
        let high = self.plan(width, children).high;
        room.fit(Size::new(width, high))
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        for (child, at, size) in self.plan(bounds.width(), children).cells {
            let at = Point::new(bounds.left() + at.x, bounds.top() + at.y);
            children.place(child, at, size);
        }
    }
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
    match page {
        Some(page) if page != title => {
            t!("home-change-in", page = page, what = title, words = words)
        }
        _ => t!("home-change", what = title, words = words),
    }
}

/// One change as a line of a box.
fn change(line: &Line, now: DateTime) -> Boxed {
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
    let who = if line.by_client {
        badge(line.who.clone()).tone(BadgeTone::Highlighted).into_element()
    } else {
        text(line.who.clone()).caption().into_element()
    };
    let name = t!("home-put-back-of", what = line.what[0].title.clone());
    let back = if line.can_go_back {
        button(WindowCommand::Store(line.put_back())).accessible_name(name).into_element()
    } else {
        button(WindowCommand::Stays).accessible_name(name).into_element()
    };
    let when = text(when(line.at, now)).caption().into_element();
    Boxed { icon: line.icon, words, who, when, act: back }
}

/// The page of every change, or the page itself.
pub(crate) fn view(
    store: &Store,
    last: &Last,
    facts: &Facts,
    all: bool,
) -> Vec<Element<WindowCommand>> {
    let changes = lines(store);
    let shown = if all { changes.len() } else { NEWEST };
    let listed = (!changes.is_empty())
        .then(|| boxed(changes.iter().take(shown).map(|line| change(line, facts.now))));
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
            press(Face::Pill, (page.title)(), WindowCommand::Go(page.id))
                .icon(page.group.icon())
                .into_element()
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
