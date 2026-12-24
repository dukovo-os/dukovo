// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was copied before, over the windows: the one that is picked is
//! pasted where the person types.
//!
//! The search field has the keyboard as the panel opens. The arrows go
//! through the copies under it all the same. Ctrl+P pins the chosen copy;
//! so does P once an arrow chose it, and Delete is for it then and while
//! nothing is typed. A letter that begins a search is the field's.

use dukui::menu::Menu;
use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, Pasted, ScreenId, ShellCaret, edge};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands, Weight, icon, image};
use settings_file::desktop::Edge;

use super::{EDGE, app_icon, beside, lay, over, points};
use crate::copies::{Entry, Shown};
use crate::desk::{CopiesCommand, Desk, DeskCommand};
use crate::icons::Side;
use crate::look::{Face, Ground, Stroke, ground, link, plate, strokes, words};

/// How wide the panel is where the screen has the room.
const WIDE: f64 = 380.0;

/// How high the copies show at most, and at least: one with two lines.
const LIST_MOST: f64 = 330.0;
const LIST_LEAST: f64 = 72.0;

/// How high all is that stands around the copies: the frame, the field, the
/// foot and the line of the keys.
const AROUND: f64 = 122.0;

/// The room between the line that the person types in and the panel.
const FROM_LINE: u32 = 6;

/// How wide the row's icon is, the picture of the pin, and a small picture.
const ICON: f64 = 20.0;
const PIN: f64 = 16.0;
const SMALL: (f64, f64) = (150.0, 62.0);

/// How large the letters of the line of the keys are, which is one line.
const HINT: f32 = 11.0;

/// How high a row is: what is around its words, a line of them, and the line
/// that says where it is from.
const ROW: f64 = 14.0;
const LINE: f64 = 20.0;
const FROM: f64 = 16.0;

/// About how many letters a line of a row has room for.
const LETTERS: usize = 42;

/// How long the search field's text can be.
const SOUGHT_MOST: usize = 200;

/// The app whose copies are commands, which are read letter by letter.
const TERMINAL: &str = "terminal";

/// What is done with a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    Paste,
    PastePlain,
    Copy,
    Pin,
    Unpin,
    Remove,
    Clear,
}

/// What reaches the panel.
#[derive(Clone, Debug, PartialEq)]
enum ShowCommand {
    /// The field holds this.
    Typed(String),
    /// An arrow was pressed, down or up.
    Step(bool),
    /// Do something with the copy that is chosen.
    Chosen(Deed),
    /// Do something with this copy.
    Do(Deed, u64),
    /// Open the menu of the copy that is chosen.
    MenuKey,
    /// Turn the history on.
    TurnOn,
    /// The desktop's state changed.
    Look,
    /// It is to close.
    Close,
}

impl Commands for ShowCommand {
    fn id(&self) -> &'static str {
        match self {
            ShowCommand::Typed(_) => "copies.typed",
            ShowCommand::Step(_) => "copies.step",
            ShowCommand::Chosen(_) => "copies.chosen",
            ShowCommand::Do(deed, _) => match deed {
                Deed::Paste => "copies.paste",
                Deed::PastePlain => "copies.paste-plain",
                Deed::Copy => "copies.copy",
                Deed::Pin => "copies.pin",
                Deed::Unpin => "copies.unpin",
                Deed::Remove => "copies.remove",
                Deed::Clear => "copies.clear",
            },
            ShowCommand::MenuKey => "copies.menu-key",
            ShowCommand::TurnOn => "copies.turn-on",
            ShowCommand::Look => "copies.look",
            ShowCommand::Close => "copies.close",
        }
    }

    fn attributes(&self) -> Attributes {
        let ShowCommand::Do(deed, _) = self else { return Attributes::new() };
        match deed {
            Deed::Paste => Attributes::new().icon("edit-paste").shortcuts(&["Enter"]),
            Deed::PastePlain => Attributes::new().shortcuts(&["Ctrl+Enter"]),
            Deed::Copy => Attributes::new().icon("edit-copy"),
            Deed::Pin | Deed::Unpin => Attributes::new().icon("pin").shortcuts(&["Ctrl+P"]),
            Deed::Remove => Attributes::new().icon("list-remove").shortcuts(&["Delete"]),
            Deed::Clear => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            ShowCommand::Typed(_) => t!("copies-field"),
            ShowCommand::TurnOn => t!("copies-turn-on"),
            ShowCommand::Do(deed, _) => match deed {
                Deed::Paste => t!("copies-paste"),
                Deed::PastePlain => t!("copies-paste-plain"),
                Deed::Copy => t!("copies-copy"),
                Deed::Pin => t!("copies-pin"),
                Deed::Unpin => t!("copies-unpin"),
                Deed::Remove => t!("copies-remove"),
                Deed::Clear => t!("copies-clear"),
            },
            _ => return None,
        })
    }
}

impl SetsValue<String> for ShowCommand {
    fn with_value(self, value: String) -> ShowCommand {
        ShowCommand::Typed(value)
    }
}

/// What in the panel has a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// The field.
    Field,
    /// The row of the copy with this ID.
    Row(u64),
}

/// The panel while it is open.
struct Show {
    desk: Shared<Desk>,
    screen: ScreenId,
    /// Where the person typed as it opened.
    caret: Option<ShellCaret>,
    /// What is typed in the field.
    sought: String,
    /// The copies that show, the latest first, and the one that is chosen.
    found: Vec<u64>,
    chosen: Option<u64>,
    /// An arrow chose it: P and Delete are then not for what is typed.
    stepped: bool,
    /// How many pastes were answered when one was asked for.
    waits: Option<u64>,
    /// How high the copies show: as high as they ever did, so that the field
    /// stays where it is while the person types.
    high: f64,
    now: DateTime,
}

/// Opens the panel on `screen`. One that is open comes forward.
pub(super) fn open<T: Component>(screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    let mut show = Show {
        desk: desk.clone(),
        screen,
        caret: desk.get().copies().caret,
        sought: String::new(),
        found: Vec::new(),
        chosen: None,
        stepped: false,
        waits: None,
        high: 0.0,
        now: cx.now(),
    };
    show.refresh();
    let panel = Panel { dismiss: true, ..over(screen, "copies", show.place().0) };
    cx.open_window(Window::new(show).panel(panel).unique(()));
}

/// What a screen leaves free, in its points, from its corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Free {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Free {
    /// What the taskbar at `at`, `thick` deep, leaves of a screen of `size`.
    fn of(size: (u32, u32), at: Edge, thick: u32) -> Free {
        let length = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
        let (thick, right, bottom) = (length(thick), length(size.0), length(size.1));
        let whole = Free { left: 0, top: 0, right, bottom };
        match at {
            Edge::Left => Free { left: thick, ..whole },
            Edge::Top => Free { top: thick, ..whole },
            Edge::Right => Free { right: right - thick, ..whole },
            Edge::Bottom => Free { bottom: bottom - thick, ..whole },
        }
    }

    /// The place of a panel that is `width` wide and wants to be `tall`: by
    /// the text cursor `caret`, under its line if there is room, or in the
    /// middle. Its margins count from what is free. Returns how high it can
    /// be there too.
    fn place(self, caret: Option<ShellCaret>, width: u32, tall: i32) -> (PanelPlace, i32) {
        let size = (width, 0);
        let inside = |caret: &ShellCaret| {
            let (x, y) = caret.at;
            (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
        };
        let Some(caret) = caret.filter(inside) else {
            let place = PanelPlace { size, edges: 0, margin: [0; 4], reserve: 0 };
            return (place, self.bottom - self.top);
        };
        let gap = FROM_LINE as i32;
        let height = i32::try_from(caret.size.1).unwrap_or(0);
        let under = caret.at.1.saturating_add(height).saturating_add(gap).min(self.bottom);
        let above = caret.at.1 - gap;
        let most = (self.right - self.left - i32::try_from(width).unwrap_or(i32::MAX)).max(0);
        let left = (caret.at.0 - self.left).clamp(0, most);
        let (below, over) = (self.bottom - under, (above - self.top).max(0));
        let (edges, margin, room) = if below >= tall || below >= over {
            (edge::LEFT | edge::TOP, [under - self.top, 0, 0, left], below)
        } else {
            (edge::LEFT | edge::BOTTOM, [0, 0, self.bottom - above, left], over)
        };
        (PanelPlace { size, edges, margin, reserve: 0 }, room)
    }
}

/// Whether `text` is read letter by letter: a command, or one word such as
/// an address or a number.
fn by_letter(entry: &Entry, text: &str) -> bool {
    entry.app == TERMINAL || !text.contains(char::is_whitespace)
}

/// About how many lines the row of `entry` has besides the one that says
/// where it is from, and how high they are.
fn height(entry: &Entry) -> f64 {
    let lines = match &entry.taken.shown {
        Shown::Text(text) if text.contains('\n') || text.chars().count() > LETTERS => 2.0 * LINE,
        Shown::Text(_) | Shown::Rich => LINE,
        Shown::Files(names, count) => {
            LINE * (names.len() + usize::from(*count > names.len())) as f64
        }
        Shown::Picture(Some(_), _) => SMALL.1 + 4.0,
        Shown::Picture(None, _) => LINE,
    };
    ROW + lines + FROM
}

impl Show {
    /// The name of the app that `entry` was copied in, while it is there.
    fn app(desk: &Desk, entry: &Entry) -> Option<String> {
        desk.apps().get(&entry.app).map(|app| app.launcher.name.clone())
    }

    /// Looks for what is typed among the copies.
    fn refresh(&mut self) {
        let desk = self.desk.get();
        let sought = self.sought.trim().to_lowercase();
        let finds = |entry: &&Entry| {
            let app =
                || Show::app(&desk, entry).is_some_and(|app| app.to_lowercase().contains(&sought));
            sought.is_empty() || entry.taken.sought.contains(&sought) || app()
        };
        let entries = desk.copies().entries();
        self.found = entries.iter().filter(finds).map(|entry| entry.id).collect();
        // One that went leaves the choice to the one that took its place.
        let first = self.found.first().copied();
        self.chosen = self.chosen.filter(|chosen| self.found.contains(chosen)).or(first);
        let high: f64 = entries.iter().map(height).sum();
        self.high = self.high.max(high.clamp(LIST_LEAST, LIST_MOST));
    }

    /// Where it lies, and how high the copies can show there.
    fn place(&self) -> (PanelPlace, f64) {
        let desk = self.desk.get();
        let size = desk
            .screen(self.screen)
            .map_or((u32::MAX, u32::MAX), |screen| (screen.size.width, screen.size.height));
        let bar = &desk.settings().taskbar;
        let thick = if bar.hide { 0 } else { lay::covered(&desk, self.screen) };
        let free = Free::of(size, bar.edge, thick);
        let width = points(WIDE).min(size.0).max(1);
        let tall = i32::try_from(points(AROUND + self.high)).unwrap_or(i32::MAX);
        let (place, room) = free.place(self.caret, width, tall);
        let room = f64::from(room) / system::accessibility().text_size() - AROUND;
        (place, room.clamp(LIST_LEAST, LIST_MOST).min(self.high))
    }

    fn ask(&self, command: CopiesCommand, cx: &mut Cx<Show>) {
        cx.send(&self.desk, DeskCommand::Copies(command));
    }

    /// Does `deed` with the copy `id`.
    fn deed(&mut self, deed: Deed, id: u64, cx: &mut Cx<Show>) {
        match deed {
            Deed::Paste | Deed::PastePlain => {
                // One request is good for one press, and one paste is
                // answered at once.
                if self.waits.is_none() {
                    self.waits = Some(self.desk.get().copies().pasted().0);
                    self.ask(CopiesCommand::Paste { id, plain: deed == Deed::PastePlain }, cx);
                }
            }
            Deed::Copy => {
                self.ask(CopiesCommand::Copy(id), cx);
                cx.close_window();
            }
            Deed::Pin | Deed::Unpin => {
                let pinned = self.desk.get().copies().entry(id).is_some_and(|entry| entry.pinned);
                self.ask(CopiesCommand::Pin(id), cx);
                cx.announce(if pinned { t!("copies-is-unpinned") } else { t!("copies-is-pinned") });
            }
            Deed::Remove => {
                // The next one is chosen, as in any list, or the one before.
                let at = self.found.iter().position(|found| *found == id);
                let next = at.and_then(|at| {
                    let before = || self.found.get(at.checked_sub(1)?);
                    self.found.get(at + 1).or_else(before)
                });
                if self.chosen == Some(id) {
                    self.chosen = next.copied();
                }
                self.ask(CopiesCommand::Remove(id), cx);
                cx.announce(t!("copies-is-removed"));
                self.say_chosen(Some(id), cx);
            }
            Deed::Clear => {
                self.ask(CopiesCommand::Clear, cx);
                cx.focus(Part::Field);
            }
        }
    }

    /// Goes to the next copy, or to the one before.
    fn step(&mut self, down: bool, cx: &mut Cx<Show>) {
        let at = self.chosen.and_then(|id| self.found.iter().position(|found| *found == id));
        let Some(at) = at else { return };
        let at = if down { (at + 1).min(self.found.len() - 1) } else { at.saturating_sub(1) };
        (self.chosen, self.stepped) = (Some(self.found[at]), true);
        cx.scroll_into_sight(Part::Row(self.found[at]));
        self.say_chosen(None, cx);
    }

    /// Has the reader say which copy Enter would paste, or that there is
    /// none. The keyboard stays in the field, so the row is never read by
    /// itself. The copy `gone` is on its way out of the list.
    fn say_chosen(&self, gone: Option<u64>, cx: &mut Cx<Show>) {
        let said = {
            let desk = self.desk.get();
            let chosen = self.chosen.filter(|chosen| Some(*chosen) != gone);
            let entry = chosen.and_then(|id| desk.copies().entry(id));
            entry.map_or_else(|| self.none(), |entry| self.name(&desk, entry))
        };
        cx.announce(said);
    }

    /// Why no copy shows.
    fn none(&self) -> Text {
        if self.sought.is_empty() { t!("copies-none") } else { t!("copies-not-found") }
    }

    /// The field holds `sought`. A small P typed into the empty field after
    /// an arrow chose a copy pins it.
    fn typed(&mut self, sought: String, cx: &mut Cx<Show>) {
        if self.stepped && self.sought.is_empty() && sought == "p" {
            if let Some(id) = self.chosen {
                self.deed(Deed::Pin, id, cx);
            }
            return;
        }
        (self.sought, self.stepped, self.chosen) = (sought, false, None);
        self.now = cx.now();
        self.refresh();
        self.say_chosen(None, cx);
    }

    /// Looks at how the last paste went: it closes unless it was refused.
    fn follow(&mut self, cx: &mut Cx<Show>) {
        let (count, how) = self.desk.get().copies().pasted();
        if self.waits.is_none_or(|waits| waits == count) {
            return;
        }
        self.waits = None;
        if how != Some(Pasted::Refused) {
            cx.close_window();
        }
    }

    /// The keys that the panel has wherever in it the keyboard is.
    fn keys(&self) -> Vec<(Stroke, ShowCommand)> {
        let key = |code, control, shift| Stroke { code, control, shift };
        let mut keys = vec![(key(KeyCode::Escape, false, false), ShowCommand::Close)];
        if self.chosen.is_none() {
            return keys;
        }
        keys.extend([
            (key(KeyCode::ArrowDown, false, false), ShowCommand::Step(true)),
            (key(KeyCode::ArrowUp, false, false), ShowCommand::Step(false)),
            (key(KeyCode::KeyP, true, false), ShowCommand::Chosen(Deed::Pin)),
            (key(KeyCode::ContextMenu, false, false), ShowCommand::MenuKey),
            (key(KeyCode::F10, false, true), ShowCommand::MenuKey),
        ]);
        if self.sought.is_empty() || self.stepped {
            keys.push((key(KeyCode::Delete, false, false), ShowCommand::Chosen(Deed::Remove)));
        }
        keys
    }

    /// The keys that the panel has only while the field has the keyboard:
    /// on a button, Enter presses that button.
    fn field_keys(&self) -> Vec<(Stroke, ShowCommand)> {
        let enter = |control| Stroke { code: KeyCode::Enter, control, shift: false };
        if self.chosen.is_none() {
            return Vec::new();
        }
        vec![
            (enter(false), ShowCommand::Chosen(Deed::Paste)),
            (enter(true), ShowCommand::Chosen(Deed::PastePlain)),
        ]
    }

    /// The menu of `entry`.
    fn menu(entry: &Entry) -> Menu<ShowCommand> {
        let pin = if entry.pinned { Deed::Unpin } else { Deed::Pin };
        let groups = [
            vec![Deed::Paste, Deed::PastePlain, Deed::Copy],
            vec![pin, Deed::Remove],
            vec![Deed::Clear],
        ];
        // Of a picture there is no plain text.
        let there = |deed: &Deed| *deed != Deed::PastePlain || entry.taken.contents.has_text();
        let id = entry.id;
        Menu::untitled(|menu| {
            for (at, group) in groups.into_iter().enumerate() {
                if at > 0 {
                    menu.push(separator());
                }
                for deed in group.into_iter().filter(there) {
                    menu.push(item(ShowCommand::Do(deed, id)));
                }
            }
        })
    }

    /// What `entry` is in words, for a row that has none of its own.
    fn is(entry: &Entry) -> Text {
        match &entry.taken.shown {
            Shown::Text(text) => Text::data(text),
            Shown::Rich => t!("copies-rich"),
            Shown::Picture(_, (width, height)) => {
                t!("copies-picture", width = *width, height = *height)
            }
            Shown::Files(names, count) => {
                let named = names.join(", ");
                t!("copies-files", names = Text::data(&named), more = count - names.len())
            }
        }
    }

    /// When `entry` was copied.
    fn when(&self, entry: &Entry) -> Text {
        format::relative(entry.at.wall, self.now)
    }

    /// The row of `entry` for the reader: "text, from App, 5 minutes ago".
    fn name(&self, desk: &Desk, entry: &Entry) -> Text {
        let (is, when) = (Show::is(entry), self.when(entry));
        let name = match Show::app(desk, entry) {
            Some(app) => t!("copies-row", what = is, app = Text::data(&app), when = when),
            None => t!("copies-row-plain", what = is, when = when),
        };
        if entry.pinned { t!("copies-row-pinned", row = name) } else { name }
    }

    /// What was copied, as the row shows it.
    fn content(entry: &Entry) -> Element<ShowCommand> {
        match &entry.taken.shown {
            Shown::Text(shown) => {
                // A command reads from left to right in every language.
                let letters = by_letter(entry, shown);
                let shown =
                    if letters { format!("\u{2066}{shown}\u{2069}") } else { shown.clone() };
                let shown = text(Text::data(&shown));
                let shown = if letters { shown.mono() } else { shown };
                shown.max_lines(2).into_element().width(Length::Fill)
            }
            Shown::Rich => text(t!("copies-rich")).single_line().into_element(),
            Shown::Picture(Some(small), _) => {
                let (width, height) = (f64::from(small.0.width()), f64::from(small.0.height()));
                let fits = (SMALL.0 / width).min(SMALL.1 / height).min(1.0);
                let size = [width * fits, height * fits].map(Length::Fixed);
                let picture = image::decorative(small.0.clone()).width(size[0]).height(size[1]);
                col![picture, spacer().height(Length::Fixed(4.0))].spacing(0.0)
            }
            Shown::Picture(None, _) => text(t!("copies-unseen")).single_line().into_element(),
            Shown::Files(names, count) => {
                let named = names.iter().map(|name| {
                    text(Text::data(name)).single_line().into_element().width(Length::Fill)
                });
                let more = count - names.len();
                let more = (more > 0).then(|| text(t!("copies-more", count = more)).into_element());
                dukui::col(named.chain(more)).spacing(0.0).width(Length::Fill)
            }
        }
    }

    /// The line under it: where it is from, and when, or that it stays.
    fn from(&self, desk: &Desk, entry: &Entry) -> Text {
        if entry.pinned {
            return t!("copies-pinned");
        }
        let when = self.when(entry);
        match (&entry.taken.shown, Show::app(desk, entry)) {
            (Shown::Picture(..), _) => t!("copies-from", app = Show::is(entry), when = when),
            (_, Some(app)) => t!("copies-from", app = Text::data(&app), when = when),
            (_, None) => when,
        }
    }

    /// The row of `entry`, number `at` from 1 of those that show.
    fn row(&self, desk: &Desk, entry: &Entry, at: usize) -> Element<ShowCommand> {
        let side = |side| Length::Fixed(side);
        let icon = match (&entry.taken.shown, desk.apps().get(&entry.app)) {
            (_, Some(_)) => app_icon(desk, Some(&entry.app), Side::Bar, ICON),
            (shown, None) => icon::decorative(match shown {
                Shown::Text(_) | Shown::Rich => "text-x-generic",
                Shown::Picture(..) => "image-x-generic",
                Shown::Files(..) => "folder",
            })
            .width(side(ICON))
            .height(side(ICON)),
        };
        let from = text(self.from(desk, entry)).caption().single_line();
        let from = from.into_element().width(Length::Fill);
        let content = col![Show::content(entry), from].spacing(0.0).width(Length::Fill);
        let pin = entry.pinned.then(|| {
            row![beside(8.0), icon::decorative("pin").width(side(PIN)).height(side(PIN))]
                .spacing(0.0)
        });
        let across = row![beside(9.0), icon, beside(10.0), content, pin, beside(9.0)];
        let across = across.spacing(0.0).align(Align::Start).width(Length::Fill);
        let room = || spacer().height(side(ROW / 2.0));
        let inside = col![room(), across, room()].spacing(0.0).width(Length::Fill);
        plate(Face::Item, self.name(desk, entry), ShowCommand::Do(Deed::Paste, entry.id))
            .item(self.chosen == Some(entry.id), (at, self.found.len()))
            .holds([inside])
            .width(Length::Fill)
            .context_menu(Show::menu(entry))
            .id(Part::Row(entry.id))
    }

    /// The copies that show, or why there are none.
    fn list(&self, desk: &Desk, high: f64) -> Element<ShowCommand> {
        let entries = self.found.iter().filter_map(|id| desk.copies().entry(*id));
        let rows = entries.zip(1..).map(|(entry, at)| self.row(desk, entry, at).key(entry.id));
        let rows = dukui::col(rows).spacing(0.0).width(Length::Fill);
        let inside = if self.found.is_empty() {
            text(self.none()).caption().into_element().width(Length::Fill)
        } else {
            scroll(rows).into_element().width(Length::Fill).height(Length::Fill)
        };
        inside.padding(6.0).height(Length::Fixed(high + 12.0)).width(Length::Fill)
    }

    /// The field, the copies, and what is under them.
    fn sheet(&self, desk: &Desk, high: f64) -> Element<ShowCommand> {
        let field = search_field(&self.sought, ShowCommand::Typed)
            .placeholder(t!("copies-field"))
            .max_length(SOUGHT_MOST)
            .initial_focus()
            .own_focus_ring()
            .id(Part::Field)
            .width(Length::Fill);
        let field = strokes(self.field_keys(), field).width(Length::Fill);
        let head = ground(Ground::Head, row![field].padding(9.0).width(Length::Fill));
        let left_out = desk.copies().left_out().then(|| {
            text(t!("copies-left-out")).caption().into_element().tooltip(t!("copies-left-out-why"))
        });
        let clears =
            left_out.is_some() || desk.copies().entries().iter().any(|entry| !entry.pinned);
        let clear = clears.then(|| {
            let clear = ShowCommand::Do(Deed::Clear, 0);
            let words = row![beside(3.0), link(t!("copies-clear")), beside(3.0)].spacing(0.0);
            plate(Face::Item, t!("copies-clear"), clear).holds([words])
        });
        let foot = clears.then(|| {
            let foot = row![left_out, spacer().width(Length::Fill), clear];
            let foot = foot.spacing(8.0).align(Align::Center).padding(8.0).width(Length::Fill);
            ground(Ground::Foot, foot).width(Length::Fill)
        });
        col![head.width(Length::Fill), self.list(desk, high), foot].spacing(0.0).width(Length::Fill)
    }

    /// What the history is, for who has it off, and the way to turn it on.
    fn first(desk: &Desk) -> Element<ShowCommand> {
        let title = text(t!("copies-first")).style(TextStyle::body().weight(Weight::Semibold));
        let fixed = desk.settings().is_fixed("clipboard.history");
        let on = if fixed {
            text(t!("copies-fixed")).caption().into_element()
        } else {
            let turn_on = button(ShowCommand::TurnOn).primary().initial_focus();
            row![spacer().width(Length::Fill), turn_on].width(Length::Fill)
        };
        let says = |words: Text| text(words).into_element().width(Length::Fill);
        col![title, says(t!("copies-first-says")), says(t!("copies-first-stays")), on]
            .spacing(10.0)
            .padding(14.0)
            .width(Length::Fill)
    }
}

impl Component for Show {
    type Command = ShowCommand;

    fn view(&self) -> Element<ShowCommand> {
        let desk = self.desk.get();
        let (place, high) = self.place();
        let on = desk.copies().on();
        let sheet = if on { self.sheet(&desk, high) } else { Show::first(&desk) };
        let sheet = ground(Ground::Sheet, sheet).width(Length::Fill);
        let keys = on.then(|| {
            let keys =
                words(t!("copies-keys")).style(TextStyle::caption().size(HINT)).into_element();
            row![beside(4.0), keys.width(Length::Fill)].spacing(0.0).scheme(desk.on_frame())
        });
        let inside = col![sheet, keys].spacing(6.0).padding(EDGE).width(Length::Fill);
        let frame = ground(Ground::Frame, inside).width(Length::Fill).height(Length::Fill);
        strokes(self.keys(), frame).width(Length::Fill).height(Length::Fill).panel_place(place)
    }

    fn run(&mut self, command: ShowCommand, cx: &mut Cx<Show>) {
        match command {
            ShowCommand::Typed(sought) => self.typed(sought, cx),
            ShowCommand::Step(down) => self.step(down, cx),
            ShowCommand::Chosen(deed) => {
                if let Some(id) = self.chosen {
                    self.deed(deed, id, cx);
                }
            }
            ShowCommand::Do(deed, id) => self.deed(deed, id, cx),
            ShowCommand::MenuKey => {
                if let Some(id) = self.chosen {
                    cx.show_menu(Part::Row(id));
                }
            }
            ShowCommand::TurnOn => {
                self.ask(CopiesCommand::TurnOn, cx);
                cx.focus(Part::Field);
            }
            ShowCommand::Look => {
                self.refresh();
                self.follow(cx);
            }
            ShowCommand::Close => cx.close_window(),
        }
    }

    fn start(&self, cx: &mut Cx<Show>) {
        if self.desk.get().copies().on() {
            self.say_chosen(None, cx);
        }
    }

    fn subscriptions(&self) -> Subscriptions<ShowCommand> {
        subscriptions![changes(&self.desk, ShowCommand::Look)]
    }
}
