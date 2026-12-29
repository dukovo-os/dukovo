// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The taskbar of a screen: the Super button, the apps ([`apps`]), the
//! button of the desktops ([`desktops`]), the notification area on the main
//! screen and the clock ([`area`]), and the strip that clears the desktop. The one on the screen that the person is
//! on answers the keys of the taskbar and of the Super menu, and the one on
//! the main screen shows what the person is to be told.
//!
//! It lies at any edge of the screen, where [`Measures`] says how large
//! everything on it is, and is dragged to another by an empty part of it
//! unless it is locked ([`grip`]).

mod apps;
mod area;
mod desktops;
mod grip;
mod outline;

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{Arc, MutexGuard, PoisonError};

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::shell::{
    self, Backdrop, Layer, Panel, PanelKeyboard, PanelManner, ScreenId, ShellCapturing, ShellEvent,
    ShellKey, ShellKeyKind, ShellRequest,
};
use dukui::{Attributes, CommandState, Commands, WindowId};
use file_work::apps::Which;
use settings_file::desktop::{self, Edge};

use self::area::NAMED_FOR;
use self::grip::{Grip, Pull, grip};
use super::previews::{self, Buttons};
use super::super_menu::{self, At};
use super::{
    Dragged, FILES, acts, banners, captures, center, copies, dropped_on_app, edit, lay, lines,
    lists, notice, own_picture, shot_bar, shot_taken, views, which,
};
use crate::desk::{Desk, DeskCommand, PreviewCommand, Said};
use crate::desktop_files::DesktopFiles;
use crate::look::{Asked, Face, Ground, Under, asked, ground, plate};
use crate::menus::{self, Action, Entry, Line};
use crate::notes::Notes;
use crate::pictures::Own;
use crate::preferences::Bar;
use crate::quick::{List, Quick, QuickCommand};
use crate::taskbar::ink::Cover;
use crate::taskbar::measure::{Measures, nearest, resized};
use crate::taskbar::titles::Laid;
use crate::taskbar::{From, Key, Press, Who};
use crate::wallpaper::behind::Behind;

/// How wide the strip at the end is.
const STRIP: f64 = 8.0;

/// How long the bar keeps its size before the windows make room for it, so
/// that they do not follow each step of a drag.
const RESTS: Duration = Duration::from_millis(300);

/// How far past the bar the picture behind it counts for its words, in
/// points: the blur brings it there.
const BLUR_REACH: u32 = 24;

/// What reaches a taskbar.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TaskbarCommand {
    /// The Super button was pressed.
    Orb,
    /// An app's button was pressed.
    Press(Key, Press),
    /// The button of this window was pressed.
    Window(u64),
    /// An app was chosen from the apps that have no room, by its name.
    Listed(Key, Text),
    /// A window was, by its title.
    ListedWindow(u64, Text),
    /// The button of the apps that have no room was pressed.
    More,
    /// A button was dragged away from the edge of the screen, at this place.
    Lift(usize),
    /// Something of the previews or of the strip.
    Preview(PreviewCommand),
    /// An app's button was dropped on the place of another, or past them.
    Drop(Option<Dragged>, usize),
    /// These files were dropped on the button of this app.
    Files(String, Vec<String>),
    /// The bar itself is dragged.
    Pull(Pull),
    /// The bar kept its size for long enough.
    Rested,
    /// A line of a menu was chosen.
    Act(Line),
    /// The strip at the end was pressed.
    Desktop,
    /// The desktops button was pressed.
    Overview,
    /// The wheel on it: to the desktop so many places on.
    Step(i32),
    /// The window server told something.
    Told(ShellEvent),
    /// The clock, the bell or a sign that opens the center was pressed.
    Center,
    /// The minute changed, or the second where the clock shows it.
    Tick(DateTime),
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
    /// Open the volume of this name in Atlas.
    OpenVolume(String),
    /// Make the volume of this name safe to pull out.
    Eject(String),
    /// A line that only says how something is.
    Nothing(Text),
    /// The AI clients' mark was pressed.
    Clients,
    /// The mark of the apps that see the screen was pressed.
    Captures,
    /// The newest AI client's name has shown long enough.
    Named,
    /// The system told of a change.
    System(SystemEvent),
}

impl Commands for TaskbarCommand {
    fn id(&self) -> &'static str {
        match self {
            TaskbarCommand::Orb => "taskbar.orb",
            TaskbarCommand::Press(..) => "taskbar.press",
            TaskbarCommand::Window(_) => "taskbar.window",
            TaskbarCommand::Listed(..) => "taskbar.listed",
            TaskbarCommand::ListedWindow(..) => "taskbar.listed-window",
            TaskbarCommand::More => "taskbar.more",
            TaskbarCommand::Lift(_) => "taskbar.lift",
            TaskbarCommand::Preview(_) => "taskbar.preview",
            TaskbarCommand::Drop(..) => "taskbar.drop",
            TaskbarCommand::Files(..) => "taskbar.files",
            TaskbarCommand::Pull(_) => "taskbar.pull",
            TaskbarCommand::Rested => "taskbar.rested",
            TaskbarCommand::Act(_) => "taskbar.act",
            TaskbarCommand::Desktop => "taskbar.desktop",
            TaskbarCommand::Overview => "taskbar.overview",
            TaskbarCommand::Step(_) => "taskbar.step",
            TaskbarCommand::Told(_) => "taskbar.told",
            TaskbarCommand::Center => "taskbar.center",
            TaskbarCommand::Tick(_) => "taskbar.tick",
            TaskbarCommand::Look => "taskbar.look",
            TaskbarCommand::Volumes => "taskbar.volumes",
            TaskbarCommand::Quick(_) => "taskbar.quick",
            TaskbarCommand::Output(..) => "taskbar.output",
            TaskbarCommand::OpenAt(_) => "taskbar.open-at",
            TaskbarCommand::HiddenSigns => "taskbar.hidden-signs",
            TaskbarCommand::CopyAddress(_) => "taskbar.copy-address",
            TaskbarCommand::OpenVolume(_) => "taskbar.open-volume",
            TaskbarCommand::Eject(_) => "taskbar.eject",
            TaskbarCommand::Nothing(_) => "taskbar.nothing",
            TaskbarCommand::Clients => "taskbar.clients",
            TaskbarCommand::Captures => "taskbar.captures",
            TaskbarCommand::Named => "taskbar.named",
            TaskbarCommand::System(_) => "taskbar.system",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            TaskbarCommand::Act(line) => lines::attributes(line),
            TaskbarCommand::CopyAddress(_) => Attributes::new().icon("edit-copy"),
            TaskbarCommand::OpenAt(List::Network) => Attributes::new().icon("network-workgroup"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            TaskbarCommand::Listed(_, name) | TaskbarCommand::ListedWindow(_, name) => {
                Some(name.clone())
            }
            TaskbarCommand::Act(line) => lines::message(line),
            TaskbarCommand::Nothing(said) => Some(said.clone()),
            TaskbarCommand::Quick(command) => command.message(),
            TaskbarCommand::Output(_, label) => Some(Text::data(label)),
            TaskbarCommand::OpenAt(List::Network) => Some(t!("network-status")),
            TaskbarCommand::OpenAt(List::Power) => Some(t!("what-uses-power")),
            TaskbarCommand::CopyAddress(_) => Some(t!("address-copy")),
            TaskbarCommand::OpenVolume(name) => {
                Some(t!("open-volume", name = format::file_name(name).into_owned()))
            }
            TaskbarCommand::Eject(name) => {
                Some(t!("eject-volume", name = format::file_name(name).into_owned()))
            }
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
    Desktops,
    Area,
}

/// What the person drags of the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// Its inner edge, which gives it this size.
    Size(u32),
    /// All of it, to this edge of the screen, where a window shows its
    /// outline: none where it is already.
    Edge(Edge, Option<WindowId>),
}

/// The taskbar of one screen.
pub(super) struct Taskbar {
    desk: Shared<Desk>,
    files: Shared<DesktopFiles>,
    screen: ScreenId,
    now: DateTime,
    /// What the notice over it says, while one is there.
    said: Option<Said>,
    /// The link whose app the card asks for that it opened.
    which: Option<Arc<Which>>,
    held: Option<Held>,
    /// Where it lies, and how much of the screen it takes there, as it was
    /// looked at last.
    lies: (Edge, u32),
    /// How much of the screen the windows leave free for it, which follows
    /// that at the time `rests`.
    reserve: u32,
    rests: Option<DateTime>,
    /// Where on the bar a menu was asked for last.
    asked: Asked,
    /// The apps whose icons were asked for as large as a large bar shows
    /// them.
    enlarged: HashSet<String>,
    /// Its buttons, for the previews over them.
    buttons: Buttons,
    /// How often previews had opened and Escape had left them when it last
    /// looked.
    seen: (u64, u64),
    quick: Shared<Quick>,
    /// Whether the signs the person hid show for now.
    hidden_show: bool,
    acting: Acting,
    /// The apps that see the screen, or something of it.
    captures: Vec<ShellCapturing>,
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
    let desk: Shared<Desk> = Shared::of_app();
    let measures = lay::measures(&desk.get());
    let bar = Taskbar {
        desk,
        files: Shared::of_app(),
        screen,
        now: system::now(),
        said: None,
        which: None,
        held: None,
        lies: (measures.edge, measures.thick()),
        reserve: 0,
        rests: None,
        asked: Asked::default(),
        enlarged: HashSet::new(),
        buttons: Buttons::default(),
        seen: (0, 0),
        quick: Shared::of_app(),
        hidden_show: false,
        acting: Acting::default(),
        captures: Vec::new(),
        notes: Shared::of_app(),
        banners: None,
    };
    let bar = Taskbar { reserve: bar.wants(), ..bar };
    let place = bar_place(&bar);
    Window::new(bar).panel(Panel {
        screen,
        layer: Layer::Panel,
        name: "taskbar",
        place,
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::Glass,
        dismiss: false,
        lent: true,
        unshared: false,
    })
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
fn gap<C>(width: f64) -> Element<C> {
    spacer().width(fixed(width))
}

/// `name` with the `keys` that do what it names, if there are any.
fn with_keys(name: Text, keys: Option<String>) -> Text {
    match keys {
        Some(keys) => t!("with-keys", name = name, keys = keys),
        None => name,
    }
}

/// `height` points of room over what comes next.
fn space(height: f64) -> Element<TaskbarCommand> {
    spacer().height(fixed(height))
}

impl Taskbar {
    /// The taskbar's settings, of which the person may be dragging one.
    fn settings(&self) -> desktop::Taskbar {
        let mut bar = self.desk.get().settings().taskbar.clone();
        if let Some(Held::Size(size)) = self.held {
            bar.size = size;
        }
        bar
    }

    fn measures(&self) -> Measures {
        Measures::of(&self.settings(), system::accessibility().text_size())
    }

    /// Whether there is a bar on this screen.
    fn is_there(&self) -> bool {
        self.desk.get().has_bar(self.screen)
    }

    /// How much of the screen the windows are to leave free for it: nothing
    /// for one that hides.
    fn wants(&self) -> u32 {
        if self.is_there() && !self.settings().hide { self.measures().thick() } else { 0 }
    }

    /// What shows under the words on it.
    fn under(&self) -> Under {
        let desk = self.desk.get();
        let measures = self.measures();
        let transparency = desk.settings().taskbar.transparency;
        let reach = if Cover::of(transparency).blur > 0 { BLUR_REACH } else { 0 };
        // A bar that hides lies over the windows while it shows, and is
        // blurred over them as it is over the wallpaper.
        let behind = if desk.settings().taskbar.hide {
            Behind::ANYTHING
        } else {
            desk.behind(self.screen, measures.edge, measures.thick() + reach)
        };
        Under { behind, transparency, light: desk.light(), plate: [0.0; 4] }
    }

    /// How the window server shows it.
    fn manner(&self) -> PanelManner {
        let desk = self.desk.get();
        let bar = &desk.settings().taskbar;
        // An app that wants the person brings a hidden bar back.
        let calls = || desk.buttons(self.screen).iter().any(|button| button.attention);
        PanelManner { blur: Cover::of(bar.transparency).blur, hides: bar.hide && !calls() }
    }

    fn orb(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let measures = self.measures();
        let open = desk.open().is_some_and(|open| open.screen == self.screen);
        let across = f64::from(measures.orb());
        let pictures = if across > Own::Orb.points() {
            [Own::OrbLarge, Own::OrbLitLarge]
        } else {
            [Own::Orb, Own::OrbLit]
        };
        let side = fixed(across);
        let pictures = pictures.map(|own| own_picture(&desk, own).width(side).height(side));
        let place = fixed(f64::from(measures.orb_place()));
        let (width, height) =
            if measures.is_side() { (Length::Fill, place) } else { (place, Length::Fill) };
        let orb = plate(Face::Orb { across }, t!("super-menu"), TaskbarCommand::Orb)
            .opens(open)
            .at_once()
            .in_points(point())
            .holds(pictures)
            .width(width)
            .height(height)
            .tooltip(with_keys(t!("super-menu"), desk.keys().shown("super_menu")));
        let orb = asked(orb, &self.asked);
        // Its apps take files too.
        let orb =
            if open { orb } else { orb.spring_loaded(|| TaskbarCommand::Orb).springs_for(&FILES) };
        orb.context_menu(menu_of(|_, desk| menus::orb(desk.apps(), desk.settings(), desk.rules())))
            .id(Part::Orb)
    }

    /// What clears the desktop, at the end, and looks through the windows
    /// while the pointer rests on it.
    fn strip(&self) -> Element<TaskbarCommand> {
        let desk = self.desk.get();
        let deep = fixed(STRIP);
        let side = self.measures().is_side();
        let (width, height) = if side { (Length::Fill, deep) } else { (deep, Length::Fill) };
        plate(Face::Clear, t!("show-desktop"), TaskbarCommand::Desktop)
            .rests(
                TaskbarCommand::Preview(PreviewCommand::StripEnter(self.screen)),
                TaskbarCommand::Preview(PreviewCommand::StripLeave),
            )
            .in_points(point())
            .holds([])
            .width(width)
            .height(height)
            .tooltip(with_keys(t!("show-desktop"), desk.keys().shown("clear")))
            .spring_loaded(|| TaskbarCommand::Desktop)
            .springs_for(&FILES)
            .context_menu(menu_of(|_, desk| menus::strip(desk.settings(), desk.rules())))
    }

    /// Whether `key` is for this one: it was pressed on its screen, or goes
    /// to a part of the bar where that screen has none.
    fn answers(&self, key: ShellKey) -> bool {
        let desk = self.desk.get();
        let part =
            matches!(key.kind, ShellKeyKind::OrbMenu | ShellKeyKind::Taskbar | ShellKeyKind::Area);
        if part && !desk.has_bar(key.screen) {
            return desk.main_screen() == Some(self.screen);
        }
        key.screen == self.screen
    }

    fn told(&mut self, key: ShellKey, cx: &mut Cx<Taskbar>) {
        if !self.answers(key) {
            return;
        }
        match key.kind {
            ShellKeyKind::Menu => self.open_or_close(cx),
            ShellKeyKind::Center => self.center(cx),
            ShellKeyKind::OrbMenu => {
                cx.take_keyboard();
                // The menu of the key is the Super button's, not where a
                // menu was asked for before.
                let _ = self.asked.take();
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
            ShellKeyKind::Run => acts::act(menus::Action::Run, self.screen, &self.desk, cx),
            ShellKeyKind::Settings => {
                acts::act(menus::Action::settings(), self.screen, &self.desk, cx);
            }
            ShellKeyKind::Clipboard => copies::open(self.screen, &self.desk, cx),
            // The desk presses these.
            ShellKeyKind::App
            | ShellKeyKind::NewWindow
            | ShellKeyKind::Files
            | ShellKeyKind::Own => {}
            ShellKeyKind::Switch
            | ShellKeyKind::SwitchApp
            | ShellKeyKind::Spread
            | ShellKeyKind::SpreadApp
            | ShellKeyKind::Overview => views::open(key, &self.desk, cx),
            // The icons on the desktop have this.
            ShellKeyKind::Desk => {}
        }
    }

    /// The buttons as they were laid out last, if they were.
    fn laid(&self) -> MutexGuard<'_, Option<Laid>> {
        self.buttons.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// Asks which app opens a link, if this is the main screen's and the desk
    /// has one to ask about.
    fn ask_which(&mut self, cx: &mut Cx<Taskbar>) {
        let which = {
            let desk = self.desk.get();
            desk.which().filter(|_| desk.main_screen() == Some(self.screen)).cloned()
        };
        let is_asked =
            |asks: &Arc<Which>| self.which.as_ref().is_some_and(|asked| Arc::ptr_eq(asked, asks));
        if let Some(which) = which.as_ref().filter(|which| !is_asked(which)) {
            which::open(Arc::clone(which), self.screen, &self.desk, cx);
        }
        self.which = which;
    }

    /// Opens the panel of previews that opened over this taskbar, and goes
    /// back to the button that Escape left.
    fn follow_previews(&mut self, cx: &mut Cx<Taskbar>) {
        let (opened, here, escapes, back) = {
            let desk = self.desk.get();
            let here = desk.previews().is_some_and(|open| open.screen == self.screen);
            let (escapes, escaped) = desk.escaped();
            let back = escaped.filter(|(screen, _)| *screen == self.screen);
            let back = back.and_then(|(_, which)| self.laid().as_ref()?.at(which));
            (desk.previews_opened(), here, escapes, back)
        };
        if here && opened != self.seen.0 {
            let panel = previews::on(self.screen, self.buttons.clone(), &self.desk);
            // One of each screen, or the panel of the screen that the pointer
            // left would stand for this one while it closes.
            cx.open_window(panel.unique(self.screen.0));
        }
        if let Some(at) = back.filter(|_| escapes != self.seen.1) {
            cx.take_keyboard();
            cx.focus(Part::App(at));
        }
        self.seen = (opened, escapes);
    }

    /// Opens the banners, if this is the main screen's and some show.
    fn show_banners(&mut self, cx: &mut Cx<Taskbar>) {
        let main = self.desk.get().main_screen() == Some(self.screen);
        let shows = !self.notes.get().banners().is_empty();
        if main && shows && !self.banners.is_some_and(system::window_is_open) {
            self.banners =
                Some(banners::open(self.screen, &self.notes, &self.quick, &self.desk, cx));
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

    /// Follows the settings and the apps: the room that the windows leave
    /// for it, and the icons that a large bar needs.
    fn follow(&mut self, cx: &mut Cx<Taskbar>) {
        let measures = self.measures();
        let (lies, wants) = ((measures.edge, measures.thick()), self.wants());
        let grows = lies.0 == self.lies.0 && wants != 0 && self.reserve != 0;
        if !grows || wants == self.reserve {
            (self.reserve, self.rests) = (wants, None);
        } else if lies != self.lies {
            self.rests = Some(cx.now() + RESTS);
        }
        self.lies = lies;
        self.enlarge(cx);
    }

    /// The person drags the bar, as `pull` says.
    fn pulled(&mut self, pull: Pull, cx: &mut Cx<Taskbar>) {
        match pull {
            Pull::Size(by) => {
                let size = self.desk.get().settings().taskbar.size;
                self.held = Some(Held::Size(resized(size, by)));
                self.follow(cx);
            }
            Pull::To(at) => self.pulled_to(at, cx),
            Pull::Drop | Pull::Cancel => {
                let bar = match self.held.take() {
                    Some(Held::Size(size)) => Some(Bar::Size(size)),
                    Some(Held::Edge(edge, outline)) => {
                        outline.into_iter().for_each(|window| cx.close_window_id(window));
                        Some(Bar::Edge(edge))
                    }
                    None => None,
                };
                let is = {
                    let bar = self.settings();
                    [Bar::Size(bar.size), Bar::Edge(bar.edge)]
                };
                if let Some(bar) = bar.filter(|bar| pull == Pull::Drop && !is.contains(bar)) {
                    cx.send(&self.desk, DeskCommand::Do(Action::Bar(bar)));
                }
                self.follow(cx);
            }
        }
    }

    /// The person drags the bar by the place `at` of it, counted from its
    /// corner: its outline shows at the edge that it would go to.
    fn pulled_to(&mut self, at: Point, cx: &mut Cx<Taskbar>) {
        let measures = self.measures();
        let Some(size) = self.desk.get().screen(self.screen).map(|screen| screen.size) else {
            return;
        };
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let thick = f64::from(measures.thick());
        let corner = match measures.edge {
            Edge::Bottom => (0.0, height - thick),
            Edge::Right => (width - thick, 0.0),
            Edge::Left | Edge::Top => (0.0, 0.0),
        };
        let edge = nearest((width, height), (corner.0 + at.x, corner.1 + at.y));
        if let Some(Held::Edge(shown, outline)) = self.held {
            if shown == edge {
                return;
            }
            outline.into_iter().for_each(|window| cx.close_window_id(window));
        }
        let outline = (edge != measures.edge).then(|| {
            let bar = desktop::Taskbar { edge, ..self.settings() };
            outline::open(self.screen, Measures::of(&bar, system::accessibility().text_size()), cx)
        });
        self.held = Some(Held::Edge(edge, outline));
    }

    /// What of the bar the person can drag.
    fn grip(&self) -> Grip {
        let desk = self.desk.get();
        let (settings, measures) = (desk.settings(), self.measures());
        let loose = |key| !settings.taskbar.locked && !settings.is_fixed(key);
        Grip {
            edge: measures.edge,
            // A column with titles is as wide whatever the size is, so that
            // its edge has nothing to set.
            sizes: loose("taskbar.size") && !measures.is_wide(),
            moves: loose("taskbar.edge"),
            point: point(),
        }
    }

    /// Does what the line of a menu asks.
    fn act(&mut self, action: Action, cx: &mut Cx<Taskbar>) {
        if action == Action::CopyTime {
            let (time, date) = (self.now.time(), self.now.date());
            let date = format::date(date, DateStyle::Full);
            let now = t!("clock", time = area::time(time, self.settings().seconds), date = date);
            return cx.copy(ClipboardData::text(format::in_words(&now)));
        }
        let at = self.asked.take();
        if let Action::Edit(menu, lines) = action {
            let side = self.measures().is_side();
            let middle = at.map(|at| if side { at.y } else { at.x } / point());
            return edit::open(menu, lines, self.screen, middle, &self.desk, cx);
        }
        acts::act(action, self.screen, &self.desk, cx);
    }
}

/// The menu of `entries`, made when it opens: a taskbar is drawn for every
/// title and every minute, and Atlas alone has a line for each folder.
fn menu_of(
    entries: impl Fn(&Taskbar, &Desk) -> Vec<Entry> + 'static,
) -> impl Fn(&Taskbar) -> Menu<TaskbarCommand> + 'static {
    move |bar| {
        let desk = bar.desk.get();
        lines::menu(&desk, entries(bar, &desk), TaskbarCommand::Act)
    }
}

/// Where `bar` lies.
fn bar_place(bar: &Taskbar) -> shell::PanelPlace {
    if !bar.is_there() {
        return lay::nowhere();
    }
    let measures = bar.measures();
    lay::along(measures.edge, measures.thick(), bar.reserve)
}

impl Component for Taskbar {
    type Command = TaskbarCommand;

    fn view(&self) -> Element<TaskbarCommand> {
        if !self.is_there() {
            let manner = PanelManner { blur: 0, hides: false };
            return spacer().panel_place(lay::nowhere()).panel_manner(manner);
        }
        let desk = self.desk.get();
        let measures = self.measures();
        let apps = responsive(Taskbar::apps).width(Length::Fill).height(Length::Fill);
        let (orb, desktops) = (self.orb(), self.desktops());
        let strip = desk.settings().taskbar.show_desktop.then(|| self.strip());
        let area = self.area();
        let bar = if measures.is_side() {
            col![orb, apps, desktops, area, strip]
        } else {
            row![orb, apps, desktops, area, strip]
        };
        let bar = bar.spacing(0.0).align(Align::Center).scheme(desk.on_frame());
        let bar = asked(grip(self.grip(), bar, TaskbarCommand::Pull), &self.asked);
        let transparency = desk.settings().taskbar.transparency;
        ground(Ground::Bar { edge: measures.edge, transparency }, bar)
            .width(Length::Fill)
            .height(Length::Fill)
            .context_menu(menu_of(Taskbar::bar_menu))
            .panel_place(bar_place(self))
            .panel_manner(self.manner())
            .window_title(t!("taskbar"))
    }

    fn command_state(&self, command: &TaskbarCommand) -> CommandState {
        match command {
            TaskbarCommand::Act(line) if line.dimmed => CommandState::unavailable(t!("no-windows")),
            TaskbarCommand::Nothing(_) => CommandState::unavailable(t!("only-says")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: TaskbarCommand, cx: &mut Cx<Taskbar>) {
        let screen = self.screen;
        match command {
            TaskbarCommand::Orb => {
                if !self.desk.get().just_closed() {
                    self.open_or_close(cx);
                }
            }
            TaskbarCommand::Press(key, how) => {
                cx.send(&self.desk, DeskCommand::Press { key, how, screen });
            }
            TaskbarCommand::Listed(key, _) => {
                cx.send(&self.desk, DeskCommand::Press { key, how: Press::Plain, screen });
            }
            TaskbarCommand::Window(window) | TaskbarCommand::ListedWindow(window, _) => {
                self.press_window(window, cx);
            }
            TaskbarCommand::More => cx.show_menu(Part::More),
            TaskbarCommand::Lift(at) => cx.show_menu(Part::App(at)),
            TaskbarCommand::Preview(command) => {
                cx.send(&self.desk, DeskCommand::Preview(command));
            }
            TaskbarCommand::Drop(moved, place) => {
                if let Some(moved) = moved {
                    let key = Key { who: Who::Launcher(moved.launcher), elevated: moved.elevated };
                    let from = if moved.from_bar { From::Taskbar } else { From::SuperMenu };
                    cx.send(&self.desk, DeskCommand::Drop { key, from, place, screen });
                }
            }
            TaskbarCommand::Files(app, paths) => dropped_on_app(&app, paths, cx),
            TaskbarCommand::Pull(pull) => self.pulled(pull, cx),
            TaskbarCommand::Rested => (self.reserve, self.rests) = (self.wants(), None),
            TaskbarCommand::Act(line) => {
                if let Some(action) = line.action {
                    self.act(action, cx);
                }
            }
            TaskbarCommand::Desktop => {
                cx.send(&self.desk, DeskCommand::Preview(PreviewCommand::StripLeave));
                cx.ask_shell(ShellRequest::Clear);
            }
            TaskbarCommand::Overview => views::overview(screen, None, &self.desk, cx),
            TaskbarCommand::Step(by) => self.step(by, cx),
            TaskbarCommand::Told(ShellEvent::Key(key)) => self.told(key, cx),
            TaskbarCommand::Told(ShellEvent::Acting { names, more }) => {
                if names.first() != self.acting.names.first() {
                    self.acting.named = !names.is_empty();
                    self.acting.until = Some(cx.now().plus(NAMED_FOR));
                }
                (self.acting.names, self.acting.more) = (names, more);
            }
            TaskbarCommand::Told(ShellEvent::Captures(apps)) => self.captures = apps,
            TaskbarCommand::Told(ShellEvent::ShotBar(Some((on, choices)))) if on == screen => {
                shot_bar::open(choices, screen, &self.desk, cx);
            }
            TaskbarCommand::Told(ShellEvent::ShotTaken(taken)) if taken.screen == screen => {
                shot_taken::open(taken, &self.desk, &self.files, cx);
            }
            TaskbarCommand::Told(_) => {}
            TaskbarCommand::Named => (self.acting.named, self.acting.until) = (false, None),
            // A span that runs as the clock is set begins again, as its
            // timer is one of the wall clock.
            TaskbarCommand::System(SystemEvent::ClockChanged) => {
                self.rests = self.rests.map(|_| cx.now() + RESTS);
                self.acting.until = self.acting.until.map(|_| cx.now() + NAMED_FOR);
            }
            TaskbarCommand::System(_) => {}
            TaskbarCommand::Center => self.center(cx),
            TaskbarCommand::Volumes => {
                lists::volumes(screen, &self.quick, &self.desk, cx);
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
            TaskbarCommand::OpenVolume(name) => {
                lists::open(&name, &self.quick, &self.desk, cx);
            }
            TaskbarCommand::Eject(name) => {
                cx.send(&self.desk, DeskCommand::Eject(name));
            }
            TaskbarCommand::Nothing(_) => {}
            TaskbarCommand::Clients => cx.ask_shell(ShellRequest::ShowClients),
            TaskbarCommand::Captures => captures::open(&self.captures, screen, &self.desk, cx),
            TaskbarCommand::Tick(now) => self.now = now,
            TaskbarCommand::Look => {
                self.say(cx);
                self.ask_which(cx);
                self.follow(cx);
                self.follow_previews(cx);
                self.show_banners(cx);
            }
        }
    }

    fn start(&self, cx: &mut Cx<Taskbar>) {
        cx.run_next(TaskbarCommand::Look);
        cx.ask_shell(ShellRequest::Mark(Some("taskbar")));
    }

    fn subscriptions(&self) -> Subscriptions<TaskbarCommand> {
        let ticks = if self.settings().seconds { 1 } else { 60 };
        subscriptions![
            shell::events(TaskbarCommand::Told),
            system::events(TaskbarCommand::System),
            self.is_there().then(|| every(Duration::from_secs(ticks), TaskbarCommand::Tick)),
            self.rests.map(|due| at(due, |_| TaskbarCommand::Rested)),
            changes(&self.desk, TaskbarCommand::Look),
            self.acting.until.map(|until| at(until, |_| TaskbarCommand::Named)),
            changes(&self.notes, TaskbarCommand::Look),
        ]
    }
}
