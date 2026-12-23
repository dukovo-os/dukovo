// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar of a screen: the Super button, the apps, the notification
//! area on the main screen, the clock, and the strip that clears the
//! desktop. The one on the screen that the person is on answers the keys
//! of the taskbar and of the Super menu, and the one on the main screen
//! shows what the person is to be told.

mod area;

use area::NAMED_FOR;

use std::iter;
use std::net::IpAddr;

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::shell::{
    self, Backdrop, Layer, Panel, PanelKeyboard, PanelPlace, ScreenId, ShellEvent, ShellKey,
    ShellKeyKind, ShellRequest, edge,
};
use dukui::{Attributes, CommandState, Commands};

use super::super_menu::{self, At};
use super::{
    BAR, Dragged, acts, app_icon, banners, center, drags, lines, lists, notice, own_picture, takes,
};
use crate::desk::{Desk, DeskCommand, Said};
use crate::icons::Side;
use crate::look::{AppFace, Face, Ground, ground, plate};
use crate::menus::{self, Line};
use crate::notes::Notes;
use crate::pictures::Own;
use crate::quick::{Beside, List, Quick, QuickCommand};
use crate::taskbar::{self, Button, From, Key, Press, SIZE, Who};
use crate::text::english;

/// How wide the Super button's place is.
const ORB: f64 = 54.0;

/// The room between two buttons of apps.
const GAP: u32 = 4;

/// The room before the first of them and after the last.
const BESIDE: f64 = 6.0;

/// How wide the strip at the end is.
const STRIP: f64 = 8.0;

/// How large an app's icon is on a button of the full size.
const ICON: f64 = Side::Bar.points();

/// What reaches a taskbar.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TaskbarCommand {
    /// The Super button was pressed.
    Orb,
    /// An app's button was pressed.
    Press(Key, Press),
    /// An app was chosen from the apps that have no room, by its name.
    Listed(Key, Text),
    /// The button of the apps that have no room was pressed.
    More,
    /// An app's button was dropped on the place of another, or past them.
    Drop(Option<Dragged>, usize),
    /// A line of a menu was chosen.
    Act(Line),
    /// The strip at the end was pressed.
    Desktop,
    /// The window server told something.
    Told(ShellEvent),
    /// The clock, the bell or a sign that opens the center was pressed.
    Center,
    /// The minute changed.
    Minute(DateTime),
    /// The desktop's state changed.
    Look,
    /// The sign of the volumes was pressed.
    Volumes,
    /// A sign or its menu changes a quick setting.
    Quick(QuickCommand),
    /// The sound on the output of this name, which is called the second.
    Output(String, String),
    /// Open the center at this list.
    OpenAt(List),
    /// Show the signs that are hidden, or hide them again.
    HiddenSigns,
    /// Copy the address of the computer.
    CopyAddress(IpAddr),
    /// Copy the date and the time.
    CopyClock,
    /// Open a terminal in the volume of this name.
    OpenVolume(String),
    /// Make the volume of this name safe to pull out.
    Eject(String),
    /// A line that only says how something is.
    Nothing(Text),
    /// The AI clients' mark was pressed.
    Clients,
    /// The newest AI client's name has shown long enough.
    Named,
}

impl Commands for TaskbarCommand {
    fn id(&self) -> &'static str {
        match self {
            TaskbarCommand::Orb => "taskbar.orb",
            TaskbarCommand::Press(..) => "taskbar.press",
            TaskbarCommand::Listed(..) => "taskbar.listed",
            TaskbarCommand::More => "taskbar.more",
            TaskbarCommand::Drop(..) => "taskbar.drop",
            TaskbarCommand::Act(_) => "taskbar.act",
            TaskbarCommand::Desktop => "taskbar.desktop",
            TaskbarCommand::Told(_) => "taskbar.told",
            TaskbarCommand::Center => "taskbar.center",
            TaskbarCommand::Minute(_) => "taskbar.minute",
            TaskbarCommand::Look => "taskbar.look",
            TaskbarCommand::Volumes => "taskbar.volumes",
            TaskbarCommand::Quick(_) => "taskbar.quick",
            TaskbarCommand::Output(..) => "taskbar.output",
            TaskbarCommand::OpenAt(_) => "taskbar.open-at",
            TaskbarCommand::HiddenSigns => "taskbar.hidden-signs",
            TaskbarCommand::CopyAddress(_) => "taskbar.copy-address",
            TaskbarCommand::CopyClock => "taskbar.copy-clock",
            TaskbarCommand::OpenVolume(_) => "taskbar.open-volume",
            TaskbarCommand::Eject(_) => "taskbar.eject",
            TaskbarCommand::Nothing(_) => "taskbar.nothing",
            TaskbarCommand::Clients => "taskbar.clients",
            TaskbarCommand::Named => "taskbar.named",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            TaskbarCommand::Act(line) => lines::attributes(line),
            TaskbarCommand::CopyAddress(_) | TaskbarCommand::CopyClock => {
                Attributes::new().icon("edit-copy")
            }
            TaskbarCommand::OpenAt(List::Network) => Attributes::new().icon("network-workgroup"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            TaskbarCommand::Listed(_, name) => Some(name.clone()),
            TaskbarCommand::Act(line) => lines::message(line),
            TaskbarCommand::Nothing(said) => Some(said.clone()),
            TaskbarCommand::Quick(command) => command.message(),
            TaskbarCommand::Output(_, label) => Some(Text::data(label)),
            TaskbarCommand::OpenAt(List::Network) => Some(t!("network-status")),
            TaskbarCommand::OpenAt(List::Power) => Some(t!("what-uses-power")),
            TaskbarCommand::OpenAt(_) => Some(t!("choose-signs")),
            TaskbarCommand::CopyAddress(_) => Some(t!("address-copy")),
            TaskbarCommand::CopyClock => Some(t!("clock-copy")),
            TaskbarCommand::OpenVolume(name) => Some(t!("open-volume", name = Text::data(name))),
            TaskbarCommand::Eject(name) => Some(t!("eject-volume", name = Text::data(name))),
            _ => None,
        }
    }
}

/// What a taskbar has that a key goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Orb,
    /// The app's button at this place.
    App(usize),
    More,
    Area,
}

/// The taskbar of one screen.
pub(super) struct Taskbar {
    desk: Shared<Desk>,
    screen: ScreenId,
    now: DateTime,
    /// What the notice over it says, while one is there.
    said: Option<Said>,
    quick: Shared<Quick>,
    /// The list of the volumes, while it is open.
    listed: Option<WindowId>,
    /// Whether the signs the person hid show for now.
    hidden_show: bool,
    acting: Acting,
    notes: Shared<Notes>,
    /// The banners' panel, if this is the main screen's and it opened one.
    banners: Option<WindowId>,
}

/// The AI clients that act for the person.
#[derive(Default)]
struct Acting {
    names: Vec<String>,
    more: u32,
    /// Whether the newest name still shows.
    named: bool,
    /// Until when it does.
    until: Option<DateTime>,
}

/// The taskbar on `screen`.
pub(super) fn on(screen: ScreenId) -> Window<Taskbar> {
    let bar = Taskbar {
        desk: Shared::of_app(),
        screen,
        now: system::now(),
        said: None,
        quick: Shared::of_app(),
        listed: None,
        hidden_show: false,
        acting: Acting::default(),
        notes: Shared::of_app(),
        banners: None,
    };
    Window::new(bar).panel(Panel {
        screen,
        layer: Layer::Panel,
        name: "taskbar",
        place: place(),
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::Glass,
        dismiss: false,
    })
}

/// Along the bottom of its screen, which it keeps from the windows: as
/// high whatever the person's text size, as [`point`] says.
fn place() -> PanelPlace {
    let height = BAR as u32;
    PanelPlace {
        size: (0, height),
        edges: edge::LEFT | edge::RIGHT | edge::BOTTOM,
        margin: [0; 4],
        reserve: height,
    }
}

/// How long a point of the screen is in the taskbar, which the person's
/// text size does not make higher.
fn point() -> f64 {
    1.0 / system::accessibility().text_size()
}

/// `length` points of the screen.
fn fixed(length: f64) -> Length {
    Length::Fixed(length * point())
}

/// `width` points of room beside what comes next.
fn gap(width: f64) -> Element<TaskbarCommand> {
    spacer().width(fixed(width))
}

/// What the button of an app is called: the app, and what there is of it.
fn name(button: &Button) -> Text {
    let mut name = if button.name.is_empty() { t!("a-program") } else { Text::data(&button.name) };
    if button.key.elevated {
        name = t!("app-elevated", app = name);
    }
    if button.open() {
        name = t!("app-windows", app = name, count = button.windows.len());
    } else if button.starting.is_some() {
        name = t!("app-starting", app = name);
    }
    if button.attention { t!("app-attention", app = name) } else { name }
}

/// What a tip says of it: its name and the keys that press it.
fn tip(button: &Button) -> Text {
    let name = name(button);
    match button.number {
        Some(number) => t!("app-tip", app = name, number = number),
        None => name,
    }
}

impl Taskbar {
    fn orb(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let open = desk.open().is_some_and(|open| open.screen == self.screen);
        let side = fixed(Own::Orb.points());
        let picture = |own: Own| own_picture(&desk, own).width(side).height(side);
        let menu = menus::orb(desk.apps(), desk.rules());
        plate(Face::Orb, t!("super-menu"), TaskbarCommand::Orb)
            .opens(open)
            .at_once()
            .in_points(point())
            .holds([picture(Own::Orb), picture(Own::OrbLit)])
            .width(fixed(ORB))
            .height(Length::Fill)
            .tooltip(t!("super-menu-tip"))
            .context_menu(lines::menu(&desk, menu, TaskbarCommand::Act))
            .id(Part::Orb)
    }

    /// The apps' buttons in `room`.
    fn apps(&self, room: Room) -> Element<TaskbarCommand> {
        let buttons = self.desk.get().buttons(self.screen);
        let width = (room.width() / point() - 2.0 * BESIDE).max(0.0) as u32;
        let row = taskbar::fit(&buttons, width, GAP);
        let size = f64::from(row.size);
        let shown = row.shown.iter().map(|&at| self.app(&buttons[at], at, size));
        let more = (!row.more.is_empty()).then(|| Self::more(&buttons, &row.more, size));
        let past = buttons.len();
        let first = gap(BESIDE - f64::from(GAP)).key("first");
        let row = dukui::row(iter::once(first).chain(shown).chain(more))
            .spacing(f64::from(GAP) * point())
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fill);
        takes(row, move |app| TaskbarCommand::Drop(app, past))
    }

    /// The button of an app, which is number `at` of them.
    fn app(&self, button: &Button, at: usize, size: f64) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let id = button.key.launcher();
        let face = Face::App(AppFace {
            edges: if button.open() { 1 + button.edges() } else { 0 },
            active: button.active.is_some(),
            attention: button.attention,
            filled: button.starting.map(|until| desk.filled(until)),
            glow: desk.icons().glow(id),
        });
        let press = |how| TaskbarCommand::Press(button.key.clone(), how);
        let mut plate = plate(face, name(button), press(Press::Plain));
        if id.is_some() {
            plate = plate.another(press(Press::Another));
        }
        if button.can_elevate {
            plate = plate.administrator(press(Press::Administrator));
        }
        let icon = app_icon(&desk, id, Side::Bar, ICON * size / f64::from(SIZE) * point());
        let menu = menus::button(button, desk.apps(), desk.settings(), desk.rules());
        let element = plate
            .in_points(point())
            .holds([icon])
            .width(fixed(size))
            .height(fixed(size))
            .tooltip(tip(button));
        // On the plate itself, not on the menu around it: a press that the
        // plate took starts no drag of an element that holds it.
        let element = match id {
            Some(id) => {
                let (launcher, elevated) = (id.to_owned(), button.key.elevated);
                let dragged = Dragged { launcher, elevated, from_bar: true };
                drags::<Taskbar>(element, dragged)
            }
            None => element,
        };
        let element = element.context_menu(lines::menu(&desk, menu, TaskbarCommand::Act));
        let element = takes(element, move |app| TaskbarCommand::Drop(app, at)).id(Part::App(at));
        // The outermost is what the row tells its buttons apart by.
        element.key(button.key.clone())
    }

    /// The button of the apps `more`, which have no room, as a menu.
    fn more(buttons: &[Button], more: &[usize], size: f64) -> Element<TaskbarCommand> {
        let rows = more.iter().map(|&at| {
            let button = &buttons[at];
            item(TaskbarCommand::Listed(button.key.clone(), name(button)))
        });
        let rows: Vec<_> = rows.collect();
        plate(Face::Tray, t!("more-apps"), TaskbarCommand::More)
            .opens(false)
            .in_points(point())
            .holds([dukui::icon::decorative("chevron-up").width(fixed(16.0)).height(fixed(16.0))])
            .width(fixed(size))
            .height(fixed(size))
            .tooltip(t!("more-apps"))
            .context_menu(context_menu![rows])
            .id(Part::More)
            .key("more")
    }

    fn told(&mut self, key: ShellKey, cx: &mut Cx<Taskbar>) {
        if key.screen != self.screen {
            return;
        }
        match key.kind {
            ShellKeyKind::Menu => self.open_or_close(cx),
            ShellKeyKind::Center => self.center(cx),
            ShellKeyKind::OrbMenu => {
                cx.take_keyboard();
                cx.show_menu(Part::Orb);
            }
            ShellKeyKind::Taskbar => {
                cx.take_keyboard();
                let apps = !self.desk.get().buttons(self.screen).is_empty();
                cx.focus(if apps { Part::App(0) } else { Part::Orb });
            }
            // A notice that shows here has the keyboard first.
            ShellKeyKind::Area if self.said.is_some() => {}
            ShellKeyKind::Area => {
                cx.take_keyboard();
                cx.focus(Part::Area);
            }
            ShellKeyKind::Leave => {
                let leave = menus::Action::Session(crate::session::Ask::ShutDown);
                acts::act(leave, self.screen, &self.desk, cx);
            }
            // The desk presses these.
            ShellKeyKind::App | ShellKeyKind::NewWindow => {}
        }
    }

    /// Opens the center on this screen, or closes it.
    fn center(&self, cx: &mut Cx<Taskbar>) {
        center::toggle(self.screen, &self.notes, &self.quick, &self.desk, cx);
    }

    /// Shows what the desk has to say, if this is the main screen's.
    fn say(&mut self, cx: &mut Cx<Taskbar>) {
        let (said, main) = {
            let desk = self.desk.get();
            (desk.said().cloned(), desk.main_screen())
        };
        if main != Some(self.screen) || said == self.said {
            return;
        }
        self.said.clone_from(&said);
        if let Some(said) = said {
            notice::open(said, self.screen, &self.desk, cx);
        }
    }

    /// Opens the banners, if this is the main screen's and some show.
    fn show_banners(&mut self, cx: &mut Cx<Taskbar>) {
        let main = self.desk.get().main_screen() == Some(self.screen);
        let shows = !self.notes.get().banners().is_empty();
        if main && shows && !self.banners.is_some_and(system::window_is_open) {
            self.banners = Some(banners::open(self.screen, &self.notes, &self.desk, cx));
        }
    }

    /// Opens the Super menu over this taskbar, or closes it.
    fn open_or_close(&mut self, cx: &mut Cx<Taskbar>) {
        let open = self.desk.get().open();
        match open {
            Some(open) if open.screen == self.screen => cx.close_window_id(open.window),
            _ => super_menu::open(&At::Top, self.screen, &self.desk, cx),
        }
    }
}

impl Component for Taskbar {
    type Command = TaskbarCommand;

    fn view(&self) -> Element<TaskbarCommand> {
        let strip = plate(Face::Clear, t!("show-desktop"), TaskbarCommand::Desktop)
            .in_points(point())
            .holds([])
            .width(fixed(STRIP))
            .height(Length::Fill)
            .tooltip(t!("show-desktop-tip"));
        let bar = row![
            self.orb(),
            responsive(Taskbar::apps).width(Length::Fill).height(Length::Fill),
            self.area(),
            strip,
        ]
        .spacing(0.0)
        .align(Align::Center)
        .scheme(self.desk.get().on_frame());
        ground(Ground::Bar, bar)
            .width(Length::Fill)
            .height(Length::Fill)
            .context_menu(lines::menu(&self.desk.get(), menus::taskbar(), TaskbarCommand::Act))
            .panel_place(place())
    }

    fn run(&mut self, command: TaskbarCommand, cx: &mut Cx<Taskbar>) {
        let screen = self.screen;
        match command {
            TaskbarCommand::Orb => {
                if !self.desk.get().just_closed(cx.now()) {
                    self.open_or_close(cx);
                }
            }
            TaskbarCommand::Press(key, how) => {
                cx.send(&self.desk, DeskCommand::Press { key, how, screen });
            }
            TaskbarCommand::Listed(key, _) => {
                cx.send(&self.desk, DeskCommand::Press { key, how: Press::Plain, screen });
            }
            TaskbarCommand::More => cx.show_menu(Part::More),
            TaskbarCommand::Drop(moved, place) => {
                if let Some(moved) = moved {
                    let key = Key { who: Who::Launcher(moved.launcher), elevated: moved.elevated };
                    let from = if moved.from_bar { From::Taskbar } else { From::SuperMenu };
                    cx.send(&self.desk, DeskCommand::Drop { key, from, place, screen });
                }
            }
            TaskbarCommand::Act(line) => {
                if let Some(action) = line.action {
                    acts::act(action, screen, &self.desk, cx);
                }
            }
            TaskbarCommand::Desktop => cx.ask_shell(ShellRequest::Clear),
            TaskbarCommand::Told(ShellEvent::Key(key)) => self.told(key, cx),
            TaskbarCommand::Told(ShellEvent::Acting { names, more }) => {
                if names.first() != self.acting.names.first() {
                    self.acting.named = !names.is_empty();
                    self.acting.until = Some(cx.now().plus(NAMED_FOR));
                }
                (self.acting.names, self.acting.more) = (names, more);
            }
            TaskbarCommand::Told(_) => {}
            TaskbarCommand::Named => (self.acting.named, self.acting.until) = (false, None),
            TaskbarCommand::Center => self.center(cx),
            TaskbarCommand::Volumes => {
                self.listed = Some(lists::volumes(screen, &self.quick, &self.desk, cx));
            }
            TaskbarCommand::Quick(command) => {
                cx.send(&self.quick, command);
            }
            TaskbarCommand::Output(name, _) => {
                cx.send(&self.quick, QuickCommand::Output(name));
            }
            TaskbarCommand::OpenAt(list) => {
                center::open_at(list, screen, &self.notes, &self.quick, &self.desk, cx);
            }
            TaskbarCommand::HiddenSigns => self.hidden_show = !self.hidden_show,
            TaskbarCommand::CopyAddress(address) => {
                cx.copy(ClipboardData::text(address.to_string()));
            }
            TaskbarCommand::CopyClock => {
                let (time, day) = (format::time(self.now.time()), self.now.date());
                let copied = t!("clock", time = time, date = format::date(day, DateStyle::Full));
                // Both are in the person's own way already.
                cx.copy(ClipboardData::text(english(&copied)));
            }
            TaskbarCommand::OpenVolume(name) => lists::open(&name, &self.quick, cx),
            TaskbarCommand::Eject(name) => {
                cx.send(&self.desk, DeskCommand::Eject(name));
            }
            TaskbarCommand::Nothing(_) => {}
            TaskbarCommand::Clients => cx.ask_shell(ShellRequest::ShowClients),
            TaskbarCommand::Minute(now) => self.now = now,
            TaskbarCommand::Look => {
                self.say(cx);
                self.show_banners(cx);
            }
        }
    }

    fn command_state(&self, command: &TaskbarCommand) -> CommandState {
        match command {
            TaskbarCommand::Nothing(_) => CommandState::unavailable(t!("only-says")),
            _ => CommandState::available(),
        }
    }

    fn start(&self, cx: &mut Cx<Taskbar>) {
        cx.run_next(TaskbarCommand::Look);
        cx.ask_shell(ShellRequest::Mark(Some("taskbar")));
    }

    fn subscriptions(&self) -> Subscriptions<TaskbarCommand> {
        let seconds = self.quick.get().clock_has(Beside::Seconds);
        let tick = Duration::from_secs(if seconds { 1 } else { 60 });
        subscriptions![
            shell::events(TaskbarCommand::Told),
            every(tick, TaskbarCommand::Minute),
            changes(&self.desk, TaskbarCommand::Look),
            self.acting.until.map(|until| at(until, |_| TaskbarCommand::Named)),
            changes(&self.notes, TaskbarCommand::Look),
        ]
    }
}
