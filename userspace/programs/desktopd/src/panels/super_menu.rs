// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Super menu: the person and their places on the frame at the left,
//! and at the right a sheet with the search field over what is pinned,
//! every app, what the search found, or what is known of one app.
//!
//! The field keeps the keyboard, so that typing searches from anywhere in
//! the menu. The keys that move go to the [`Menu`] instead, which says
//! what is chosen, and the screen reader is told what that is.

mod files;
mod home;
mod results;

use std::sync::Arc;

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::shell::{Panel, PanelPlace, ScreenId};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands, icon};
use file_kit::list::{Firsts, Inside, Item as File};
use file_kit::work::Step;
use file_work::ask::Doing;
use notifications::{Change, Request, Switch};
use uninstall::Facts;

use super::lay::Over;
use super::{
    Dragged, EDGE, Landed, acts, beside, center, drags, dropped_on_app, lay, lines, over,
    own_picture, points, portrait, takes, takes_files,
};
use crate::desk::{Desk, DeskCommand, Open, WorkCommand, from_seconds};
use crate::desktop_files::{DesktopFiles, DesktopFilesCommand, Shower};
use crate::files::found::FoundFiles;
use crate::icons::Side;
use crate::look::{Face, Ground, Plate, Stroke, Way, arrow, ground, plate, strokes, words};
use crate::menus::{self, Action, Entry, Icon, Line};
use crate::notes::{Notes, NotesCommand};
use crate::pictures::Own;
use crate::preferences::Pins;
use crate::search::{Results, Target};
use crate::super_menu::{
    Area, Group, Item, Key, MARGIN, Menu, Outcome, PLACES, Place, Size as Sizes, Tile, View, size,
};
use crate::taskbar::put;

/// How high the search field's strip is, and the one under the panel.
const HEAD: f64 = 41.0;
const FOOT: f64 = 29.0;

/// How high the person's name is, and Lock with the power button, and what
/// is between them and the panel in a narrow menu.
const NAME: f64 = 42.0;
const LEAVE: f64 = 25.0;
const BETWEEN: f64 = 6.0;

/// What parts two kinds of places in the column.
const GAP: f64 = 6.0;

/// What the menu opens at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum At {
    /// The top, ready to search.
    Top,
    /// "All apps".
    All,
    /// What is known of the app with this ID.
    Details(String),
}

/// What reaches the menu.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum SuperCommand {
    /// The search field holds this.
    Typed(String),
    /// A key that the menu acts on.
    Key(Key),
    /// The key that opens the menu of what is chosen.
    MenuKey,
    /// Something in it was pressed, as Enter does with what is held.
    Pick(Item, Key),
    /// A letter of "All apps" was pressed.
    Jump(char),
    /// A place was dropped on another.
    Place(Option<String>, String),
    /// An app was dropped among the pins, at this place of them; nothing
    /// is left of it when another panel took it meanwhile.
    Drop(Option<Dragged>, usize),
    /// These files were dropped on this app.
    Files(String, Vec<String>),
    /// A line of a menu was chosen, or of what can be done with an app.
    Act(Line),
    /// The desktop's state changed.
    Look,
    /// bundled told what it knows of an app, by the app's ID.
    Facts(String, Result<Facts, Text>),
    /// These files were found for what was typed, or nobody could say which.
    Found(String, Option<Firsts>),
    /// The folder at this path holds this, as far as it was counted.
    Counted(String, Inside),
    /// docd told something of the way of the file at this path to the Trash.
    Trashed(String, Doing, Step),
    /// The person wants the act of this number undone.
    TakeBack(u64),
    /// docd told something of that.
    TookBack(Step),
    /// It is to close.
    Close,
}

impl Commands for SuperCommand {
    fn id(&self) -> &'static str {
        match self {
            SuperCommand::Typed(_) => "super-menu.typed",
            SuperCommand::Key(_) => "super-menu.key",
            SuperCommand::MenuKey => "super-menu.menu-key",
            SuperCommand::Pick(..) => "super-menu.pick",
            SuperCommand::Jump(_) => "super-menu.jump",
            SuperCommand::Place(..) => "super-menu.place",
            SuperCommand::Drop(..) => "super-menu.drop",
            SuperCommand::Files(..) => "super-menu.files",
            SuperCommand::Act(_) => "super-menu.act",
            SuperCommand::Look => "super-menu.look",
            SuperCommand::Facts(..) => "super-menu.facts",
            SuperCommand::Found(..) => "super-menu.found",
            SuperCommand::Counted(..) => "super-menu.counted",
            SuperCommand::Trashed(..) => "super-menu.trashed",
            SuperCommand::TakeBack(_) => "super-menu.take-back",
            SuperCommand::TookBack(_) => "super-menu.took-back",
            SuperCommand::Close => "super-menu.close",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SuperCommand::Act(line) => lines::attributes(line),
            SuperCommand::Close => Attributes::new().standard("app.close"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            SuperCommand::Typed(_) => Some(t!("search")),
            SuperCommand::Act(line) => lines::message(line),
            SuperCommand::TakeBack(_) => Some(t!("undo")),
            _ => None,
        }
    }
}

impl SetsValue<String> for SuperCommand {
    fn with_value(self, value: String) -> SuperCommand {
        SuperCommand::Typed(value)
    }
}

/// What in the menu has a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// The search field.
    Field,
    /// Where nothing of the panel is.
    Empty,
}

/// A place on its way to where another is, by its word.
#[derive(Clone, Debug, PartialEq, CommandArg)]
struct DraggedPlace {
    place: String,
}

/// The Super menu while it is open.
pub(super) struct SuperMenu {
    desk: Shared<Desk>,
    files: Shared<DesktopFiles>,
    notes: Shared<Notes>,
    screen: ScreenId,
    /// Which opening of the menu this is.
    number: u64,
    menu: Menu,
    /// What of it is chosen, which every plate asks for.
    chosen: Option<Item>,
    /// What can be done with the app or the file that shows large.
    actions: Vec<Line>,
    /// The files that were found for what is typed.
    found: FoundFiles,
    /// What the folder at this path holds, which shows large or did last.
    inside: Option<(String, Inside)>,
    /// What bundled knows of the app that "App details" shows, by its ID.
    facts: Option<(String, Facts)>,
    now: DateTime,
}

/// The menu on `screen`, opened at `at`.
fn on(
    screen: ScreenId,
    at: &At,
    desk: &Shared<Desk>,
    now: DateTime,
    number: u64,
) -> Window<SuperMenu> {
    let held = desk.get();
    let mut menu = Menu::open(held.super_menu(now), size_on(&held, screen));
    match at {
        At::Top => {}
        At::All => menu.show_all(),
        At::Details(id) => menu.details(id),
    }
    let place = place(&held, screen, menu.size());
    let mut shown = SuperMenu {
        desk: desk.clone(),
        files: Shared::of_app(),
        notes: Shared::of_app(),
        screen,
        number,
        menu,
        chosen: None,
        actions: Vec::new(),
        found: FoundFiles::default(),
        inside: None,
        facts: None,
        now,
    };
    shown.settle();
    Window::new(shown).panel(Panel { dismiss: true, ..over(screen, "super-menu", place) })
}

/// Closes the menu, if it is open.
pub(super) fn close<T: Component>(desk: &Shared<Desk>, cx: &mut Cx<T>) {
    if let Some(open) = desk.get().open() {
        cx.close_window_id(open.window);
    }
}

/// Opens the menu on `screen`, at `at`, from a panel. One that is open on
/// another screen, or at something else, closes first, and so does the center.
pub(super) fn open<T: Component>(at: &At, screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    close(desk, cx);
    center::close(&Shared::of_app(), cx);
    let number = desk.get().next_opening();
    let window = cx.open_window(on(screen, at, desk, cx.now(), number));
    cx.send(desk, DeskCommand::Opened(Open { window, screen, number }));
}

/// The menu's size on `screen`, in the lengths that the person's text size
/// makes larger.
fn size_on(desk: &Desk, screen: ScreenId) -> Sizes {
    let text = system::accessibility().text_size();
    let within = |length: f64| (length / text).max(0.0) as u32;
    let (width, height) = lay::beside_bar(desk, screen).size();
    size(within(f64::from(width)), within(f64::from(height)))
}

/// Beside the Super button.
fn place(desk: &Desk, screen: ScreenId, size: Sizes) -> PanelPlace {
    let size = (points(f64::from(size.width)), points(f64::from(size.height)));
    lay::place(desk, screen, Over::Orb, size, MARGIN)
}

/// The icon of `place` in a narrow menu.
fn place_icon(desk: &Desk, place: &Place) -> Element<SuperCommand> {
    let named = match place {
        Place::Folder { path, .. } => desk.home_folders().icon(path),
        Place::Computer => "computer",
        Place::Run => "utilities-terminal",
        Place::Settings | Place::Help => {
            return super::app_icon(desk, place.launcher(), Side::Bar, 22.0);
        }
    };
    icon::decorative(named).width(Length::Fixed(22.0)).height(Length::Fixed(22.0))
}

/// The menu of `entries`, made when it opens: every row has one, and most are
/// never opened. Its lines come back as [`SuperCommand::Act`].
fn menu_of(
    entries: impl Fn(&Desk) -> Vec<Entry> + 'static,
) -> impl Fn(&SuperMenu) -> dukui::menu::Menu<SuperCommand> + 'static {
    move |menu| {
        let desk = menu.desk.get();
        lines::menu(&desk, entries(&desk), SuperCommand::Act)
    }
}

/// The menu of the app `app`.
fn app_menu(app: &str) -> impl Fn(&SuperMenu) -> dukui::menu::Menu<SuperCommand> + 'static + use<> {
    let app = app.to_owned();
    menu_of(move |desk| menus::app(&app, desk.apps(), desk.settings(), desk.rules()))
}

/// The lines of `entries` one after the other, without those in submenus.
fn flat(entries: Vec<Entry>) -> Vec<Line> {
    let lines = entries.into_iter().filter_map(|entry| match entry {
        Entry::Line(line) | Entry::Choice(_, line) => Some(line),
        Entry::Heading(_) | Entry::Separator => None,
    });
    lines.filter(|line| line.action.is_some()).collect()
}

/// What shows large, with what can be done with it.
enum Large {
    /// The app with this launcher's ID.
    App(String),
    /// A file that was found.
    File(Arc<File>),
}

impl SuperMenu {
    /// What shows large and has something that can be done with it.
    fn large(&self) -> Option<Large> {
        match self.menu.view() {
            View::Details(id) => Some(Large::App(id.clone())),
            View::Search if self.menu.size().large => {
                let row = &self.menu.results()[self.menu.result()?];
                if let Target::File(path) = &row.hit.target {
                    return self.file(path).map(|(item, _)| Large::File(item));
                }
                results::app_of(&row.hit).map(|app| Large::App(app.to_owned()))
            }
            _ => None,
        }
    }

    /// The lines of what can be done with the app `id`.
    fn app_acts(&self, id: &str) -> Vec<Line> {
        let desk = self.desk.get();
        let mut lines = flat(menus::app_lines(id, desk.apps(), desk.settings(), desk.rules()));
        // The pane has no ticks, so a line that is ticked stays in the
        // app's menu alone.
        lines.retain(|line| line.ticked.is_none());
        if matches!(self.menu.view(), View::Details(_)) {
            lines.retain(|line| !matches!(line.action, Some(Action::Details(_))));
        }
        lines
    }

    /// The command that shows large, where one is offered.
    fn large_line(&self) -> Option<String> {
        if !self.menu.size().large {
            return None;
        }
        match &self.menu.results().get(self.menu.result()?)?.hit.target {
            Target::Run(line) => Some(line.clone()),
            _ => None,
        }
    }

    /// Finds what is chosen, how many rows show, and what can be done with
    /// what shows large, which it returns.
    fn settle(&mut self) -> Option<Large> {
        let large = self.large();
        self.actions = match &large {
            Some(Large::App(id)) => self.app_acts(id),
            Some(Large::File(item)) => self.large_acts(item),
            None => Vec::new(),
        };
        if let Some(line) = self.large_line() {
            self.actions = flat(menus::run_line(&line));
        }
        self.menu.set_actions(self.actions.len());
        self.menu.set_page(self.page());
        self.chosen = self.menu.chosen();
        large
    }

    /// How many rows of the panel show at once.
    fn page(&self) -> usize {
        let size = self.menu.size();
        let beside = if size.narrow { NAME + LEAVE + 2.0 * BETWEEN } else { 0.0 };
        let room = f64::from(size.height) - 2.0 * EDGE - beside - HEAD - FOOT;
        (room / self.row_height()) as usize
    }

    /// How high a row of what the panel shows is, with what is under it.
    fn row_height(&self) -> f64 {
        match self.menu.view() {
            View::Home if !self.menu.model().list_only => home::TILE + home::UNDER,
            View::Home | View::All => home::LISTED + home::UNDER,
            View::Search | View::Details(_) => results::RESULT + results::UNDER,
        }
    }

    /// What the reader calls the app `id`: with that it is new, or in
    /// "Recent" with when it was `last` open.
    fn app_name(&self, id: &str, last: bool) -> Text {
        let Some(tile) = self.menu.model().tile(id) else { return Text::data(id) };
        self.tile_name(tile, last)
    }

    /// As [`SuperMenu::app_name`], for the app of `tile`.
    fn tile_name(&self, tile: &Tile, last: bool) -> Text {
        let app = Text::data(&tile.name);
        match tile.last.filter(|_| last) {
            Some(last) => {
                let when = format::relative(from_seconds(last), self.now);
                t!("app-recent", app = app, when = when)
            }
            None if tile.new => t!("app-new", app = app),
            None => app,
        }
    }

    /// What `item` is called.
    fn name_of(&self, item: &Item) -> Text {
        let model = self.menu.model();
        match item {
            Item::AllApps => t!("all-apps"),
            Item::Back => t!("back"),
            Item::App(id) => self.app_name(id, false),
            Item::Recent(id) => self.app_name(id, true),
            Item::RecentFile(path) => self.recent_file_name(path),
            Item::MoreRecent => t!("more-recent"),
            Item::Result(at) => {
                self.menu.results().get(*at).map_or(Text::data(""), |row| self.result_name(row))
            }
            Item::Act(at) => self.actions.get(*at).map_or(Text::data(""), |l| l.words.clone()),
            Item::Group(group) => group.map_or(t!("all-groups"), Group::name),
            Item::Name => {
                let name = model.person.as_ref().map_or("", |person| &person.name);
                t!("account", name = Text::data(name))
            }
            Item::Place(place) => place.name(&self.desk.get().home_folders()),
            Item::Lock => t!("lock"),
            Item::Power => model.power.map_or(Text::data(""), crate::session::Ask::name),
            Item::PowerMenu => t!("power-menu"),
        }
    }

    /// Whether `item` is the chosen one.
    fn has_chosen(&self, item: &Item) -> bool {
        self.chosen.as_ref() == Some(item)
    }

    /// The plate of `item`, which is called `name`, which a press picks and
    /// which the keyboard reaches as the menu says.
    fn plate(&self, face: Face, item: &Item, name: Text) -> Plate<SuperCommand> {
        plate(face, name, SuperCommand::Pick(item.clone(), Key::Enter))
            .reached(self.has_chosen(item))
    }

    /// The plate of `item`, which opens an app: with Shift another window
    /// of it, and with Ctrl and Shift as the administrator.
    fn opener(
        &self,
        face: Face,
        item: &Item,
        name: Text,
        place: (usize, usize),
    ) -> Plate<SuperCommand> {
        let chosen = self.has_chosen(item);
        let pick = |key| SuperCommand::Pick(item.clone(), key);
        self.plate(face, item, name)
            .another(pick(Key::CtrlEnter))
            .administrator(pick(Key::CtrlShiftEnter))
            .item(chosen, place)
    }

    /// The person's picture and name, which open the account's menu, unless
    /// they are hidden.
    fn name(&self) -> Option<Element<SuperCommand>> {
        let person = self.menu.model().person.as_ref()?;
        let desk = self.desk.get();
        let narrow = self.menu.size().narrow;
        let style = TextStyle::body().weight(dukui::Weight::Semibold);
        let name = words(Text::data(&person.name)).style(style).halo();
        let name =
            if narrow { name.into_element() } else { name.into_element().width(Length::Fill) };
        let inside = row![
            beside(if narrow { 0.0 } else { 4.0 }),
            portrait(&desk),
            beside(9.0),
            name,
            beside(8.0),
            arrow(Way::Down, Token::Text),
            beside(8.0),
        ];
        let plate = self
            .plate(Face::Place, &Item::Name, self.name_of(&Item::Name))
            .opens(false)
            .holds([inside.spacing(0.0).align(Align::Center)])
            .height(Length::Fixed(NAME))
            .context_menu(menu_of(|_| menus::account()))
            .id(Item::Name);
        Some(if narrow { plate } else { plate.width(Length::Fill) })
    }

    /// The places: words under the name, with a gap between two kinds, or
    /// in a narrow menu icons beside it. They scroll when they do not fit.
    fn places(&self) -> Element<SuperCommand> {
        let narrow = self.menu.size().narrow;
        let places = &self.menu.model().places;
        let folders = self.desk.get().home_folders();
        let mut shown = Vec::new();
        for (at, place) in places.iter().enumerate() {
            let before = at.checked_sub(1).map(|before| &places[before]);
            if !narrow && before.is_some_and(|before| !before.is_akin(place)) {
                shown.push(spacer().height(Length::Fixed(GAP)));
            }
            shown.push(self.place(place, place.name(&folders), (at + 1, places.len())));
        }
        if narrow {
            let row = dukui::row(shown).spacing(4.0).align(Align::Center);
            return scroll(row).horizontal().into_element();
        }
        let column = dukui::col(shown).spacing(0.0).width(Length::Fill);
        scroll(column).into_element().width(Length::Fill).height(Length::Fill)
    }

    /// The place `place`, called `name`, the so many of so many that `at`
    /// says.
    fn place(&self, place: &Place, name: Text, at: (usize, usize)) -> Element<SuperCommand> {
        let desk = self.desk.get();
        let item = Item::Place(place.clone());
        let plate = self.opener(Face::Place, &item, name.clone(), at);
        let element = if self.menu.size().narrow {
            plate.holds([place_icon(&desk, place)]).width(Length::Fixed(34.0)).tooltip(name)
        } else {
            let line = words(name).halo().into_element().width(Length::Fill);
            let inside = row![beside(10.0), line, beside(6.0)].spacing(0.0);
            plate.holds([inside.align(Align::Center)]).width(Length::Fill)
        };
        // The order of a fixed list is not the person's to change.
        let element = if desk.settings().is_fixed("super_menu.places") {
            element
        } else {
            let dragged = DraggedPlace { place: place.word().to_owned() };
            let onto = dragged.place.clone();
            let element = element.drag(move |_: &SuperMenu| DragData::own(dragged.clone()));
            element.drop(&[DataKind::own::<DraggedPlace>()], move |data: DropData| {
                let moved = data.own::<DraggedPlace>().map(|moved| moved.place);
                SuperCommand::Place(moved, onto.clone())
            })
        };
        let place = place.clone();
        let menu =
            menu_of(move |desk| menus::place(&place, desk.apps(), desk.settings(), desk.rules()));
        element.height(Length::Fixed(29.0)).context_menu(menu).id(item)
    }

    /// Lock and the power button with its arrow.
    fn leave(&self) -> Element<SuperCommand> {
        let button = |item: Item, content: Element<SuperCommand>, width: Option<f64>| {
            let name = self.name_of(&item);
            let mut plate = self.plate(Face::Button, &item, name.clone());
            if item == Item::PowerMenu {
                plate = plate.opens(false);
            }
            let element =
                plate.holds([content]).height(Length::Fixed(LEAVE)).tooltip(name).id(item);
            match width {
                Some(width) => element.width(Length::Fixed(width)),
                None => element,
            }
        };
        let lock = own_picture(&self.desk.get(), Own::Lock);
        let power = self.menu.model().power.map(|ask| {
            let inside = row![beside(10.0), words(ask.name()), beside(10.0)];
            let power = button(Item::Power, inside.spacing(0.0).align(Align::Center), None);
            let more = button(Item::PowerMenu, arrow(Way::On, Token::Text), Some(24.0))
                .context_menu(menu_of(|desk| menus::power(desk.update_waits())));
            row![power, more].spacing(0.0)
        });
        row![button(Item::Lock, lock, Some(28.0)), power].spacing(8.0).align(Align::Center)
    }

    /// The search field, the panel, and what a search looks at.
    fn sheet(&self) -> Element<SuperCommand> {
        let field = search_field(self.menu.query(), SuperCommand::Typed)
            .placeholder(t!("search-hint"))
            .initial_focus()
            .own_focus_ring()
            .id(Part::Field)
            .width(Length::Fill)
            .height(Length::Fixed(30.0));
        let head = ground(Ground::Head, row![field].padding(9.0));
        let panel = match self.menu.view() {
            View::Home if self.menu.model().list_only => self.all(),
            View::Home => self.home(),
            View::All => self.all(),
            View::Search => self.found(),
            View::Details(id) => self.details(id),
        };
        let shield =
            icon::decorative("shield").width(Length::Fixed(14.0)).height(Length::Fixed(14.0));
        let foot = row![
            beside(12.0),
            shield,
            beside(8.0),
            text(t!("search-stays")).caption().single_line()
        ]
        .spacing(0.0)
        .align(Align::Center)
        .width(Length::Fill)
        .height(Length::Fill);
        let all_apps = match self.menu.view() {
            View::Home => self.menu.model().list_only,
            View::All => true,
            View::Search | View::Details(_) => false,
        };
        let empty = menu_of(move |desk| menus::empty_part(desk.settings(), desk.rules(), all_apps));
        let panel =
            panel.width(Length::Fill).height(Length::Fill).context_menu(empty).id(Part::Empty);
        let sheet = col![
            head.width(Length::Fill),
            panel,
            ground(Ground::Foot, foot).width(Length::Fill).height(Length::Fixed(FOOT)),
        ];
        ground(Ground::Sheet, sheet.spacing(0.0)).width(Length::Fill).height(Length::Fill)
    }

    /// What `came` of a key or a press asks for.
    fn follow(&mut self, came: Outcome, cx: &mut Cx<SuperMenu>) {
        let desk = self.desk.clone();
        match came {
            Outcome::Pass => return,
            Outcome::Moved => return self.moved(cx),
            Outcome::AccountMenu => return cx.show_menu(Item::Name),
            Outcome::PowerMenu => return cx.show_menu(Item::PowerMenu),
            Outcome::Act(at) => {
                if let Some(line) = self.actions.get(at).cloned() {
                    self.act(line, cx);
                }
                return;
            }
            Outcome::Close => {}
            Outcome::Open { app, task, how } => {
                let typed = self.menu.query().to_owned();
                cx.send(&desk, DeskCommand::Open { app, task, folder: None, how, typed });
            }
            Outcome::Files(opens) => acts::act(opens.into(), self.screen, &desk, cx),
            Outcome::File(path) => self.open_file(&path, cx),
            Outcome::AllFiles(typed) => {
                self.work(WorkCommand::Atlas(file_kit::asked::search(&typed)), cx);
            }
            Outcome::Show(window) => {
                cx.send(&desk, DeskCommand::Show(window));
            }
            Outcome::DarkTheme => {
                cx.send(&desk, DeskCommand::DarkTheme);
            }
            // What the tile of quick settings asks.
            Outcome::DoNotDisturb => {
                let on = self.notes.get().quiet();
                let switch = if on { Switch::Off } else { Switch::On };
                let change = Change::DoNotDisturb(switch);
                cx.send(&self.notes, NotesCommand::Ask(Request::Set { change }));
            }
            Outcome::RunLine(line) => {
                let run = Action::RunLine { line, terminal: false };
                acts::act(run, self.screen, &desk, cx);
            }
            Outcome::Run => acts::act(Action::Run, self.screen, &desk, cx),
            Outcome::Settings(page) => {
                acts::act(Action::Settings(page), self.screen, &desk, cx);
            }
            Outcome::Copy(sum) => {
                cx.copy(ClipboardData::text(sum));
                cx.announce(t!("copied"));
            }
            Outcome::Session(ask) => acts::act(Action::Session(ask), self.screen, &desk, cx),
        }
        self.close(cx);
    }

    /// Does what `line` asks. The menu stays for what changes only what it
    /// shows.
    fn act(&mut self, line: Line, cx: &mut Cx<SuperMenu>) {
        let Some(action) = line.action else { return };
        let stays = matches!(
            action,
            Action::Pin(..)
                | Action::Unpin(..)
                | Action::Forget(_)
                | Action::RemovePlace(_)
                | Action::ClearRecent
                | Action::Show(..)
                | Action::Close(_)
        );
        match action {
            Action::Details(id) => {
                self.menu.details(&id);
                self.moved(cx);
            }
            Action::AllApps => {
                self.menu.show_all();
                self.moved(cx);
            }
            Action::Found(does, path) => self.do_with_file(does, path, cx),
            // With what was typed, which the next search learns from.
            Action::Start { app, task, how } => {
                let typed = self.menu.query().to_owned();
                cx.send(&self.desk, DeskCommand::Open { app, task, folder: None, how, typed });
                self.close(cx);
            }
            action => {
                acts::act(action, self.screen, &self.desk, cx);
                if !stays {
                    self.close(cx);
                }
            }
        }
    }

    /// Pins `app` at `place` among the pins that show.
    fn pin(&self, app: &str, place: usize, cx: &mut Cx<SuperMenu>) {
        let shown = self.menu.model().pinned.iter().flatten();
        let shown: Vec<&str> = shown.map(|tile| tile.app.as_str()).collect();
        let desk = self.desk.get();
        let pins = put(Pins::SuperMenu.of(desk.settings()), &shown, app, place);
        drop(desk);
        if let Some(pins) = pins {
            cx.send(&self.desk, DeskCommand::Pins(Pins::SuperMenu, pins));
        }
    }

    /// After something was chosen: it scrolls into sight, the reader says
    /// it, and what shows large has what is known of it.
    fn moved(&mut self, cx: &mut Cx<SuperMenu>) {
        if let Some(large) = self.settle() {
            self.look_up(large, cx);
        }
        self.announce(cx);
        if let Some(item) = self.chosen.clone() {
            cx.scroll_into_sight(item);
        }
    }

    /// Has the reader say what is chosen, or what came to show when nothing
    /// is.
    fn announce(&self, cx: &mut Cx<SuperMenu>) {
        let said = match (&self.chosen, self.menu.view()) {
            (Some(item), _) => self.name_of(item),
            (None, View::Home) => return,
            (None, View::All) => t!("all-apps"),
            (None, View::Search) if self.found.are_coming() => return,
            (None, View::Search) => t!("nothing-found"),
            (None, View::Details(app)) => {
                t!("details-of", app = self.app_name(app, false))
            }
        };
        cx.announce(said);
        // Where a command alone is offered, that nothing was found is heard
        // after it.
        let rows = self.menu.results();
        if !rows.is_empty() && rows.iter().all(|row| matches!(row.hit.target, Target::Run(_))) {
            cx.announce(t!("nothing-found"));
        }
    }

    /// Asks for what is not known yet of what shows large: what a folder
    /// holds, the large icon of an app and, for "App details", what bundled
    /// knows of it.
    fn look_up(&self, large: Large, cx: &mut Cx<SuperMenu>) {
        let app = match large {
            Large::App(app) => app,
            Large::File(item) => {
                self.show_picture(&item, cx);
                return self.count(&item, cx);
            }
        };
        let desk = self.desk.get();
        // What bundled knows is of the app that added one, not of that one.
        let added = desk.apps().get(&app).is_some_and(|its| its.launcher.added);
        if let View::Details(_) = self.menu.view()
            && let Some(bundle) = uninstall::bundle_of(&app).filter(|_| !added).map(str::to_owned)
            && self.facts.as_ref().is_none_or(|(of, _)| *of != app)
        {
            let (socket, id) = (desk.places().bundled.clone(), app.clone());
            cx.spawn_blocking(
                move || uninstall::facts(&socket, &bundle),
                move |facts| SuperCommand::Facts(id, facts),
            );
        }
        if desk.icons().get(&app, Side::Large).is_none() {
            cx.send(&self.desk, DeskCommand::Enlarge(app));
        }
    }

    /// Whether `item` has a menu of its own.
    fn has_menu(&self, item: &Item) -> bool {
        match item {
            Item::App(_)
            | Item::Recent(_)
            | Item::RecentFile(_)
            | Item::Name
            | Item::Place(_)
            | Item::PowerMenu => true,
            Item::Result(at) => {
                self.menu.results().get(*at).is_some_and(|row| results::has_menu(&row.hit))
            }
            Item::AllApps
            | Item::MoreRecent
            | Item::Back
            | Item::Act(_)
            | Item::Group(_)
            | Item::Lock
            | Item::Power => false,
        }
    }

    /// What `typed` finds, with the files that are there by now.
    fn search(&self, typed: &str) -> Results {
        if typed.is_empty() {
            return Results::default();
        }
        let found = self.desk.get().search(typed, self.now, format::decimal_point());
        self.found.among(found, typed, self.files.get().settings().get().endings)
    }

    /// Goes by how the desktop and the files are now.
    fn look(&mut self, cx: &mut Cx<SuperMenu>) {
        self.now = cx.now();
        let (model, size) = {
            let desk = self.desk.get();
            (desk.super_menu(self.now), size_on(&desk, self.screen))
        };
        let results = self.search(self.menu.query());
        self.menu.refresh(model, size, &results);
        // "App details" of an app that went would stay empty.
        if let View::Details(id) = self.menu.view()
            && self.desk.get().apps().get(id).is_none()
        {
            self.menu.leave_details();
        }
        self.settle();
    }

    fn close(&self, cx: &mut Cx<SuperMenu>) {
        cx.send(&self.files, DesktopFilesCommand::Shows(Shower::SuperMenu, Vec::new()));
        cx.send(&self.desk, DeskCommand::Closed(self.number));
        cx.close_window();
    }

    /// The keys that the menu takes before the field does.
    fn keys(&self) -> Vec<(Stroke, SuperCommand)> {
        let plain = |code| Stroke { code, control: false, shift: false };
        let shifted = |code| Stroke { code, control: false, shift: true };
        let mut keys = vec![
            (plain(KeyCode::ArrowUp), Key::Up),
            (plain(KeyCode::ArrowDown), Key::Down),
            (plain(KeyCode::PageUp), Key::PageUp),
            (plain(KeyCode::PageDown), Key::PageDown),
            (plain(KeyCode::Enter), Key::Enter),
            (Stroke { code: KeyCode::Enter, control: true, shift: false }, Key::CtrlEnter),
            (Stroke { code: KeyCode::Enter, control: true, shift: true }, Key::CtrlShiftEnter),
            (plain(KeyCode::Tab), Key::Tab),
            (shifted(KeyCode::Tab), Key::ShiftTab),
            (plain(KeyCode::Escape), Key::Escape),
        ];
        // In the field these move the caret.
        if self.menu.area() != Area::Field {
            keys.extend([
                (plain(KeyCode::ArrowLeft), Key::Left),
                (plain(KeyCode::ArrowRight), Key::Right),
                (plain(KeyCode::Home), Key::Home),
                (plain(KeyCode::End), Key::End),
            ]);
        }
        let menu = [plain(KeyCode::ContextMenu), shifted(KeyCode::F10)];
        keys.into_iter()
            .map(|(stroke, key)| (stroke, SuperCommand::Key(key)))
            .chain(menu.map(|stroke| (stroke, SuperCommand::MenuKey)))
            .collect()
    }
}

impl Component for SuperMenu {
    type Command = SuperCommand;

    fn view(&self) -> Element<SuperCommand> {
        let frame = self.desk.get().on_frame();
        let size = self.menu.size();
        let inside = if size.narrow {
            // The places stand at the end, in what the name leaves.
            let places = col![self.places().height(Length::Fixed(NAME))];
            let places = places.align(Align::End).width(Length::Fill);
            let top = row![self.name(), places].spacing(0.0).align(Align::Center);
            col![top.scheme(frame), self.sheet(), self.leave().scheme(frame)].spacing(BETWEEN)
        } else {
            let name = self.name();
            let rule = name.is_some().then(|| {
                ground(Ground::Rule, spacer()).width(Length::Fill).height(Length::Fixed(11.0))
            });
            // The first place keeps off the frame's edge without a name over it.
            let gap = rule.is_none().then(|| spacer().height(Length::Fixed(EDGE)));
            let left = col![
                gap,
                name,
                rule,
                self.places(),
                spacer().height(Length::Fixed(GAP)),
                row![spacer().width(Length::Fill), self.leave()].width(Length::Fill),
            ];
            let left = left.spacing(0.0).width(Length::Fixed(f64::from(PLACES) - EDGE));
            row![left.height(Length::Fill).scheme(frame), self.sheet()].spacing(EDGE)
        };
        let frame = inside.padding(EDGE).width(Length::Fill).height(Length::Fill);
        let frame = ground(Ground::Frame, frame).width(Length::Fill).height(Length::Fill);
        strokes(self.keys(), frame)
            .width(Length::Fill)
            .height(Length::Fill)
            .offer(SuperCommand::Close)
            .panel_place(place(&self.desk.get(), self.screen, size))
            .window_title(t!("super-menu"))
    }

    fn run(&mut self, command: SuperCommand, cx: &mut Cx<SuperMenu>) {
        match command {
            SuperCommand::Typed(query) => {
                self.now = cx.now();
                self.look_for_files(&query, cx);
                let results = self.search(&query);
                self.menu.typed(&query, &results);
                self.moved(cx);
            }
            SuperCommand::Key(key) => {
                let came = self.menu.key(key);
                self.follow(came, cx);
            }
            SuperCommand::MenuKey => match self.chosen.clone().filter(|item| self.has_menu(item)) {
                Some(item) => cx.show_menu(item),
                None => cx.show_menu(Part::Empty),
            },
            SuperCommand::Pick(item, key) => {
                let came = self.menu.press(&item, key);
                self.follow(came, cx);
            }
            SuperCommand::Jump(letter) => {
                self.menu.jump(letter);
                self.moved(cx);
            }
            SuperCommand::Place(moved, onto) => {
                if let Some(moved) = moved {
                    cx.send(&self.desk, DeskCommand::Places(moved, onto));
                }
            }
            SuperCommand::Drop(app, place) => {
                if let Some(app) = app {
                    self.pin(&app.launcher, place, cx);
                }
            }
            SuperCommand::Files(app, paths) => {
                dropped_on_app(&app, paths, cx);
                self.close(cx);
            }
            SuperCommand::Act(line) => self.act(line, cx),
            SuperCommand::Look => self.look(cx),
            SuperCommand::Found(typed, files) => self.files_came(&typed, files, cx),
            SuperCommand::Counted(path, inside) => self.inside = Some((path, inside)),
            SuperCommand::Trashed(path, doing, step) => self.trashed(&path, &doing, step, cx),
            SuperCommand::TakeBack(act) => self.take_back(act, cx),
            SuperCommand::TookBack(step) => self.took_back(step, cx),
            // What is not known is not shown.
            SuperCommand::Facts(id, facts) => self.facts = facts.ok().map(|facts| (id, facts)),
            SuperCommand::Close => self.close(cx),
        }
    }

    fn start(&self, cx: &mut Cx<SuperMenu>) {
        if let Some(large) = self.large() {
            self.look_up(large, cx);
        }
        self.announce(cx);
    }

    fn subscriptions(&self) -> Subscriptions<SuperCommand> {
        subscriptions![changes(&self.desk, SuperCommand::Look)]
    }
}
