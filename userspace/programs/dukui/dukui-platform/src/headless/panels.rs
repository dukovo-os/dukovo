// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's half of the platform with no screen: a test plays the
//! window server to desktopd(8).
//!
//! The platform of [`Headless::desktop`] has the screens a test gives it
//! and tells the app of them first. A panel lies on its screen as on
//! windowd, by its size, its edges and its margins, and is told its size at
//! once. What windowd would tell of the session, the windows and the keys, a
//! test pushes ([`Headless::tell_desktop`]); what the app asks for is kept
//! ([`Headless::take_asked`]) and nothing comes of it, so a test answers as
//! it likes. Only what it reads of a copy comes to it, from what the test
//! gave ([`Headless::set_copied`]). What only the person may ask for is refused as on windowd when
//! the app does not say that it is asked for them, and when what they last
//! did was asked something for already.

use std::collections::BTreeMap;
use std::io::PipeWriter;
use std::sync::Arc;

use super::{Headless, refused};
use crate::clipboard::{Bytes, serve};
use crate::shell::{
    Acted, PICTURES_MOST, Panel, PanelKeyboard, PanelManner, PanelPlace, PictureOf, Pictured,
    Screen, ScreenId, ShellEvent, ShellRequest, check_place, edge,
};
use crate::{
    Area, DragEvent, Event, PlatformError, PointerEvent, PointerKind, Role, Size, WindowId,
    WindowState,
};

/// The most panels that windowd has on the screens.
const PANELS_MOST: usize = 64;

/// What one act of the person's was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bought {
    /// To close windows, which it can be asked for again.
    Closing,
    /// To leave the marking of a picture, after which it can start one program.
    Leaving,
    /// Anything else.
    Another,
}

/// What the platform has of the desktop's.
#[derive(Debug, Default)]
pub(super) struct Desk {
    pub(super) screens: Vec<Screen>,
    /// What the app asked for, and whether it was for the person.
    asked: Vec<(ShellRequest, bool)>,
    /// What the last that the person did was asked for.
    bought: Option<Bought>,
    /// What the last copy is written as, by the bits of
    /// [`copied`](crate::shell::copied).
    copied: Vec<(u32, Arc<[u8]>)>,
    /// The serials of what the person let AI clients have done, with what
    /// comes of each.
    let_act: BTreeMap<u32, Acted>,
    /// The windows there are, as the test last told them.
    windows: Vec<u64>,
    /// The pictures of windows and desktops on each panel.
    pictures: BTreeMap<WindowId, Vec<Pictured>>,
}

impl Desk {
    /// Writes what the last copy is as `kind` into `pipe`, or nothing, and
    /// closes it.
    fn write_copy(&self, kind: u32, pipe: &PipeWriter) -> Result<(), PlatformError> {
        let bytes = self.copied.iter().find(|(of, _)| *of == kind);
        let bytes = bytes.map_or_else(Arc::default, |(_, bytes)| Arc::clone(bytes));
        serve(pipe.try_clone()?, Bytes::Held(bytes))?;
        Ok(())
    }

    /// Refuses a second request of one act of the person's, as windowd
    /// does.
    fn buy(&mut self, request: &ShellRequest) -> Result<(), PlatformError> {
        if request.only_theirs().is_none() {
            return Ok(());
        }
        let buys = match request {
            ShellRequest::Close(_) => Bought::Closing,
            ShellRequest::LeaveShot => Bought::Leaving,
            _ => Bought::Another,
        };
        match self.bought.replace(buys) {
            None => Ok(()),
            Some(Bought::Closing) if buys == Bought::Closing => Ok(()),
            Some(Bought::Leaving) if matches!(request, ShellRequest::Launch { .. }) => Ok(()),
            before => {
                self.bought = before;
                Err(refused("what the person did was asked something for already"))
            }
        }
    }
}

/// Whether `event` is something the person did, which the app can ask the
/// window server something for: a drag that they carry over it lets it bring
/// a window up.
fn is_an_act(event: &Event) -> bool {
    match event {
        Event::Key(_) | Event::Act { .. } | Event::Shell(ShellEvent::Key(_)) => true,
        Event::Drag { event, .. } => {
            matches!(event, DragEvent::Enter { .. } | DragEvent::Motion { .. })
        }
        Event::Pointer(PointerEvent { kind, .. }) => matches!(kind, PointerKind::Button { .. }),
        _ => false,
    }
}

impl Headless {
    /// The platform of the desktop, with `screens`, which the app is told
    /// of first.
    pub fn desktop(screens: Vec<Screen>) -> Headless {
        let mut platform = Headless { desk: Some(Desk::default()), ..Headless::with_scale(1.0) };
        platform.set_screens(screens);
        platform
    }

    /// Plugs in `screens` in place of those there are, and tells the app. A
    /// panel whose screen is gone is told to close, and one whose screen
    /// changed lies on it anew.
    pub fn set_screens(&mut self, screens: Vec<Screen>) {
        let Some(desk) = &mut self.desk else { return };
        desk.screens.clone_from(&screens);
        self.events.push_back(Event::Shell(ShellEvent::Screens(screens)));
        let panels: Vec<(WindowId, Panel)> = self
            .windows
            .iter()
            .filter_map(|(window, screenless)| match screenless.role {
                Role::Panel(panel) => Some((*window, panel)),
                _ => None,
            })
            .collect();
        for (window, panel) in panels {
            if self.screen_of(panel.screen).is_some() {
                self.lay(window, &panel);
            } else {
                self.events.push_back(Event::Close(window));
            }
        }
    }

    /// Tells the app `event`, as the window server tells the desktop.
    pub fn tell_desktop(&mut self, event: ShellEvent) {
        self.push(Event::Shell(event));
    }

    /// Has the last copy be written as each of `parts` when the app reads
    /// it, by the bits of [`copied`](crate::shell::copied).
    pub fn set_copied(&mut self, parts: Vec<(u32, Arc<[u8]>)>) {
        if let Some(desk) = &mut self.desk {
            desk.copied = parts;
        }
    }

    /// Has the acts that go by `serial` come to `outcome` when the app names
    /// it, once. One that was not let is refused, as windowd does.
    pub fn let_act(&mut self, serial: u32, outcome: Acted) {
        if let Some(desk) = &mut self.desk {
            desk.let_act.insert(serial, outcome);
        }
    }

    /// Notes that the app is told `event`.
    pub(super) fn note_act(&mut self, event: &Event) {
        let Some(desk) = &mut self.desk else { return };
        if is_an_act(event) {
            desk.bought = None;
        }
        if let Event::Shell(ShellEvent::Windows(list)) = event {
            desk.windows = list.windows.iter().map(|window| window.id).collect();
        }
    }

    /// Has the panel `window` show `pictures`: as on windowd, no more than
    /// a surface has, and none of a window that is gone.
    pub(super) fn put_pictures(
        &mut self,
        window: WindowId,
        pictures: &[Pictured],
    ) -> Result<(), PlatformError> {
        if !matches!(self.window_mut(window)?.role, Role::Panel(_)) {
            return Err(PlatformError::Lacks("pictures on a window"));
        }
        let desk = self.desk.as_mut().ok_or(PlatformError::Lacks("dukovo_shell_manager_v1"))?;
        let there = |pictured: &&Pictured| match pictured.of {
            PictureOf::Window(id) => desk.windows.contains(&id),
            PictureOf::Desktop(_) => true,
        };
        let kept = pictures.iter().take(PICTURES_MOST).filter(there).copied().collect();
        desk.pictures.insert(window, kept);
        Ok(())
    }

    /// The pictures of windows and desktops that the panel `window` shows.
    pub fn pictures(&self, window: WindowId) -> &[Pictured] {
        let of = self.desk.as_ref().and_then(|desk| desk.pictures.get(&window));
        of.map_or(&[], Vec::as_slice)
    }

    /// What the app asked for since this was last taken, in order, and
    /// whether each was for the person.
    pub fn take_asked(&mut self) -> Vec<(ShellRequest, bool)> {
        self.desk.as_mut().map_or_else(Vec::new, |desk| std::mem::take(&mut desk.asked))
    }

    /// The person is done with the panel `window`, as when they press
    /// elsewhere. Returns whether the panel asked to be told, and was.
    pub fn dismiss_panel(&mut self, window: WindowId) -> bool {
        let told = matches!(self.role(window), Some(Role::Panel(Panel { dismiss: true, .. })));
        if told {
            self.events.push_back(Event::Dismissed { window });
        }
        told
    }

    /// The screen `id`, while it is plugged in.
    pub(super) fn screen_of(&self, id: ScreenId) -> Option<&Screen> {
        self.desk.as_ref()?.screens.iter().find(|screen| screen.id == id)
    }

    /// Refuses what windowd refuses of a panel: one of an app that is not
    /// the desktop, on a screen that is gone, from one edge to another that
    /// it does not lie at, longer than a surface, or one too many.
    pub(super) fn check_panel(&self, panel: &Panel) -> Result<(), PlatformError> {
        self.desk.as_ref().ok_or(PlatformError::Lacks("dukovo_shell_manager_v1"))?;
        self.screen_of(panel.screen).ok_or_else(|| refused("the screen is gone"))?;
        let open = self.windows.values().filter(|w| matches!(w.role, Role::Panel(_))).count();
        if open >= PANELS_MOST {
            return Err(refused("there are as many panels as the window server has"));
        }
        check_place(&panel.place)
    }

    /// What the panels that reserve room leave of `area`, the screen of
    /// `panel`: all of it for one that reserves room itself.
    fn left_for(&self, panel: &Panel, area: Area) -> Area {
        if panel.place.reserve != 0 {
            return area;
        }
        let reserving = self.windows.values().filter_map(|window| match &window.role {
            Role::Panel(other) if other.screen == panel.screen => Some(&other.place),
            _ => None,
        });
        reserving.fold(area, less)
    }

    /// Lays the panel `window` on its screen as `panel` says, in what the
    /// panels before it left there, and tells the app its size and its
    /// screen's scale when either is new.
    pub(super) fn lay(&mut self, window: WindowId, panel: &Panel) {
        let Some((area, scale)) =
            self.screen_of(panel.screen).map(|screen| (area_of(screen), screen.scale()))
        else {
            return;
        };
        let place = lie(&panel.place, self.left_for(panel, area));
        let size = Size { width: place.width, height: place.height };
        let Some(screenless) = self.windows.get_mut(&window) else { return };
        let had = (screenless.size, screenless.scale);
        (screenless.size, screenless.scale) = (size, scale);
        if screenless.place.replace(place).is_some() && had == (size, scale) {
            return;
        }
        self.events.push_back(Event::Configure {
            window,
            size: Some(size),
            state: WindowState { active: true, ..WindowState::default() },
            scale,
            serial: None,
        });
    }

    /// Has the panel `window` lie at `place`.
    pub(super) fn move_panel(
        &mut self,
        window: WindowId,
        place: PanelPlace,
    ) -> Result<(), PlatformError> {
        let screenless = self.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))?;
        let Role::Panel(panel) = &mut screenless.role else {
            return Err(PlatformError::Lacks("a panel's place for a window"));
        };
        check_place(&place)?;
        panel.place = place;
        let panel = *panel;
        self.lay(window, &panel);
        Ok(())
    }

    /// Has the panel `window` be as `manner` says.
    pub(super) fn manner_is(
        &mut self,
        window: WindowId,
        manner: PanelManner,
    ) -> Result<(), PlatformError> {
        let screenless = self.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))?;
        if !matches!(screenless.role, Role::Panel(_)) {
            return Err(PlatformError::Lacks("a panel's manner for a window"));
        }
        screenless.manner = manner;
        Ok(())
    }

    /// Where the panel `window` was last told to lie, and how it is.
    #[must_use]
    pub fn panel(&self, window: WindowId) -> Option<(PanelPlace, PanelManner)> {
        let screenless = self.windows.get(&window)?;
        match &screenless.role {
            Role::Panel(panel) => Some((panel.place, screenless.manner)),
            _ => None,
        }
    }

    /// Keeps `request`, which is for the person if `by_person`. The read of a
    /// copy is answered instead: a pipe that was kept would never end.
    pub(super) fn asked(
        &mut self,
        request: &ShellRequest,
        by_person: bool,
    ) -> Result<(), PlatformError> {
        let desk = self.desk.as_mut().ok_or(PlatformError::Lacks("dukovo_shell_manager_v1"))?;
        request.check(by_person)?;
        desk.buy(request)?;
        if let ShellRequest::ReadCopy { kind, into, .. } = request {
            return desk.write_copy(*kind, into);
        }
        desk.asked.push((request.clone(), by_person));
        if let ShellRequest::Act(serial) = *request {
            let outcome = desk.let_act.remove(&serial).unwrap_or(Acted::Refused);
            self.events.push_back(Event::Shell(ShellEvent::Acted { serial, outcome }));
        }
        Ok(())
    }

    /// Has the panel `window` have the keyboard no more, if it has it.
    pub(super) fn take_keyboard_from(&mut self, window: WindowId) -> Result<(), PlatformError> {
        let Some(Role::Panel(_)) = self.role(window) else {
            return Err(PlatformError::Lacks("a panel's keyboard for a window"));
        };
        if self.active.take_if(|active| *active == window).is_some() {
            self.events.push_back(Event::Focus { window, focused: false });
        }
        Ok(())
    }

    /// The window with the keyboard.
    #[must_use]
    pub fn keyboard_on(&self) -> Option<WindowId> {
        self.active
    }

    /// Whether the window `window` can have the keyboard given to it.
    pub(super) fn takes_keyboard(&self, window: WindowId) -> bool {
        match self.role(window) {
            Some(Role::Panel(panel)) => panel.keyboard != PanelKeyboard::None,
            Some(Role::Toplevel | Role::Dialog { .. }) => true,
            Some(Role::Popup { .. }) | None => false,
        }
    }
}

/// The area of `screen` among the screens.
pub(super) fn area_of(screen: &Screen) -> Area {
    let ((x, y), Size { width, height }) = (screen.place, screen.size);
    Area { x, y, width, height }
}

/// `area` less what a panel of `place` reserves at the edge it lies along.
fn less(area: Area, place: &PanelPlace) -> Area {
    const ACROSS: u32 = edge::LEFT | edge::RIGHT;
    const UPRIGHT: u32 = edge::TOP | edge::BOTTOM;
    let Area { x, y, width, height } = area;
    let (wide, high) = (place.reserve.min(width), place.reserve.min(height));
    let (width_left, height_left) = (width - wide, height - high);
    let past = |from: i32, length: u32| from.saturating_add_unsigned(length);
    match (place.edges & UPRIGHT, place.edges & ACROSS) {
        (edge::BOTTOM, 0 | ACROSS) => Area { height: height_left, ..area },
        (edge::TOP, 0 | ACROSS) => Area { y: past(y, high), height: height_left, ..area },
        (0 | UPRIGHT, edge::RIGHT) => Area { width: width_left, ..area },
        (0 | UPRIGHT, edge::LEFT) => Area { x: past(x, wide), width: width_left, ..area },
        _ => area,
    }
}

/// Where a panel of `place` lies on a screen of the area `on`.
fn lie(place: &PanelPlace, on: Area) -> Area {
    let at = |edge: u32| place.edges & edge != 0;
    let [above, after, below, before] = place.margin;
    let (x, width) =
        along((on.x, on.width), place.size.0, (at(edge::LEFT), at(edge::RIGHT)), (before, after));
    let (y, height) =
        along((on.y, on.height), place.size.1, (at(edge::TOP), at(edge::BOTTOM)), (above, below));
    Area { x, y, width, height }
}

/// One way across a screen that begins at `from` and is `room` long: where
/// a panel of `length`, 0 for all there is, lies that is at the `near` edge,
/// the `far` one, both or none and keeps `margins` from them, and how long
/// it is there.
fn along(
    (from, room): (i32, u32),
    length: u32,
    (near, far): (bool, bool),
    margins: (i32, i32),
) -> (i32, u32) {
    let kept = |at: bool, margin: i32| match u32::try_from(margin) {
        Ok(margin) if at => margin.min(room),
        _ => 0,
    };
    let (before, after) = (kept(near, margins.0), kept(far, margins.1));
    let free = room.saturating_sub(before).saturating_sub(after).max(1);
    let length = if length == 0 { free } else { length.min(free) };
    let start = match (near, far) {
        (true, false) => before,
        (false, true) => room.saturating_sub(after).saturating_sub(length),
        _ => before + (free - length) / 2,
    };
    (from.saturating_add(i32::try_from(start).unwrap_or(i32::MAX)), length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Backdrop, How, LENGTH_MOST, Layer, ShellKey, ShellKeyKind, ShellKeyPhase};
    use crate::{Claim, Edge, Placement, Platform, WindowOptions};

    fn screen(number: u32, x: i32, scale: u32) -> Screen {
        let size = Size { width: 1000, height: 600 };
        Screen {
            id: ScreenId(number),
            name: format!("DP-{number}"),
            place: (x, 0),
            size,
            pixels: Size { width: size.width * scale, height: size.height * scale },
        }
    }

    fn bar(screen: u32, height: u32) -> Panel {
        Panel {
            screen: ScreenId(screen),
            layer: Layer::Top,
            name: "taskbar",
            place: PanelPlace {
                size: (0, height),
                edges: edge::BOTTOM | edge::LEFT | edge::RIGHT,
                margin: [0; 4],
                reserve: height,
            },
            keyboard: PanelKeyboard::OnDemand,
            backdrop: Backdrop::None,
            dismiss: true,
            lent: false,
            unshared: false,
        }
    }

    fn open(platform: &mut Headless, panel: Panel) -> Result<WindowId, PlatformError> {
        platform.open(&WindowOptions { role: Role::Panel(panel), ..WindowOptions::default() })
    }

    #[test]
    fn a_panel_lies_along_its_edge_at_its_screens_scale() {
        let screens = vec![screen(3, 0, 1), screen(4, 1000, 2)];
        let mut platform = Headless::desktop(screens.clone());
        assert!(platform.is_desktop());
        assert_eq!(platform.events(), [Event::Shell(ShellEvent::Screens(screens))]);
        let window = open(&mut platform, bar(4, 48)).unwrap();
        let state = WindowState { active: true, ..WindowState::default() };
        let size = Some(Size { width: 1000, height: 48 });
        let told = Event::Configure { window, size, state, scale: 2.0, serial: None };
        assert_eq!(platform.events(), [told]);
        let area = Area { x: 1000, y: 552, width: 1000, height: 48 };
        assert_eq!(platform.place(window), Some(area));
        // The same size again is nothing to tell of.
        platform.place_panel(window, PanelPlace { reserve: 0, ..bar(4, 48).place }).unwrap();
        assert_eq!(platform.events(), []);
        platform.place_panel(window, bar(4, 60).place).unwrap();
        assert!(matches!(
            platform.events()[..],
            [Event::Configure { size: Some(Size { width: 1000, height: 60 }), .. }]
        ));
    }

    /// As windowd has it: the margins of what opens over a taskbar count
    /// from the taskbar and not from the screen's edge.
    #[test]
    fn a_panel_lies_in_what_the_taskbar_leaves() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1), screen(4, 1000, 1)]);
        open(&mut platform, bar(4, 48)).unwrap();
        let menu = |number| Panel {
            place: PanelPlace {
                size: (400, 300),
                edges: edge::BOTTOM | edge::LEFT,
                margin: [0, 0, 2, 2],
                reserve: 0,
            },
            ..bar(number, 0)
        };
        let window = open(&mut platform, menu(4)).unwrap();
        let over = Area { x: 1002, y: 250, width: 400, height: 300 };
        assert_eq!(platform.place(window), Some(over));
        // The other screen has no taskbar.
        let window = open(&mut platform, menu(3)).unwrap();
        assert_eq!(platform.place(window), Some(Area { x: 2, y: 298, ..over }));
        let area = Area { x: 100, y: 50, width: 1000, height: 600 };
        let kept = |edges| {
            let Area { x, y, width, height } =
                less(area, &PanelPlace { size: (0, 0), edges, margin: [0; 4], reserve: 40 });
            (x, y, width, height)
        };
        assert_eq!(kept(edge::TOP), (100, 90, 1000, 560));
        assert_eq!(kept(edge::LEFT | edge::TOP | edge::BOTTOM), (140, 50, 960, 600));
        assert_eq!(kept(edge::RIGHT), (100, 50, 960, 600));
        assert_eq!(kept(edge::TOP | edge::LEFT), (100, 50, 1000, 600), "along no one edge");
    }

    #[test]
    fn a_panel_keeps_its_margins_and_is_in_the_middle_between_two_edges() {
        let area = Area { x: 100, y: 0, width: 1000, height: 600 };
        let place =
            |size, edges, margin| lie(&PanelPlace { size, edges, margin, reserve: 0 }, area);
        let menu = place((400, 300), edge::BOTTOM | edge::LEFT, [0, 0, 60, 12]);
        assert_eq!(menu, Area { x: 112, y: 240, width: 400, height: 300 });
        let middle = place((400, 300), 0, [9; 4]);
        assert_eq!(middle, Area { x: 400, y: 150, width: 400, height: 300 });
        let tall = place((400, 0), edge::TOP | edge::BOTTOM | edge::RIGHT, [10, 20, 30, 40]);
        assert_eq!(tall, Area { x: 680, y: 10, width: 400, height: 560 });
        let large = place((4000, 4000), edge::TOP, [10, 0, 0, 0]);
        assert_eq!(large, Area { x: 100, y: 10, width: 1000, height: 590 });
    }

    #[test]
    fn a_screen_that_goes_takes_its_panels_and_one_that_grows_moves_them() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1), screen(4, 1000, 1)]);
        let stays = open(&mut platform, bar(3, 48)).unwrap();
        let goes = open(&mut platform, bar(4, 48)).unwrap();
        platform.events();
        let mut wider = screen(3, 0, 1);
        wider.size.width = 1600;
        platform.set_screens(vec![wider]);
        let told = platform.events();
        assert!(matches!(told[0], Event::Shell(ShellEvent::Screens(_))));
        assert!(matches!(
            told[1],
            Event::Configure { window, size: Some(Size { width: 1600, height: 48 }), .. }
                if window == stays
        ));
        assert_eq!(told[2..], [Event::Close(goes)]);
    }

    #[test]
    fn a_popup_of_a_panel_is_placed_from_it_and_kept_on_its_screen() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1), screen(4, 1000, 1)]);
        let parent = open(&mut platform, bar(4, 48)).unwrap();
        let placement = Placement {
            anchor: Area { x: 980, y: 0, width: 20, height: 48 },
            size: Size { width: 120, height: 200 },
            anchor_edge: Edge::TopLeft,
            gravity: Edge::TopRight,
            flip: true,
            slide: true,
            ..Placement::default()
        };
        let role = Role::Popup { parent, placement, grab: true, pointer: true };
        let menu = platform.open(&WindowOptions { role, ..WindowOptions::default() }).unwrap();
        let place = platform.place(menu).unwrap();
        assert!(place.x + 120 <= 1000, "it ends at the screen's edge: {place:?}");
        assert_eq!(place.y, -200, "it is above the panel");
    }

    #[test]
    fn what_windowd_refuses_is_refused() {
        let mut app = Headless::default();
        assert!(!app.is_desktop());
        assert!(open(&mut app, bar(3, 48)).is_err());
        assert!(app.ask_shell(&ShellRequest::Clear, true).is_err());

        let mut platform = Headless::desktop(vec![screen(3, 0, 1)]);
        assert!(open(&mut platform, bar(9, 48)).is_err(), "a screen that is gone");
        let mut small = bar(3, 48);
        small.place.edges = edge::BOTTOM;
        assert!(open(&mut platform, small).is_err(), "no width, at neither side");
        assert!(open(&mut platform, bar(3, LENGTH_MOST + 1)).is_err(), "longer than a surface");
        let window = open(&mut platform, bar(3, 48)).unwrap();
        assert!(platform.place_panel(window, small.place).is_err());
        assert!(platform.set_name(window, "bar").is_err());
        assert!(platform.ask_shell(&ShellRequest::Activate(1), false).is_err());
        assert!(platform.take_asked().is_empty());
        platform.ask_shell(&ShellRequest::Activate(1), true).unwrap();
        platform.ask_shell(&ShellRequest::Minimize(1), false).unwrap();
        let asked = platform.take_asked();
        assert!(matches!(
            asked[..],
            [(ShellRequest::Activate(1), true), (ShellRequest::Minimize(1), false)]
        ));
    }

    #[test]
    fn no_more_panels_open_than_windowd_has() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1)]);
        let open = |platform: &mut Headless| open(platform, bar(3, 48));
        let last = (0..PANELS_MOST).map(|_| open(&mut platform).unwrap()).last().unwrap();
        assert!(open(&mut platform).is_err());
        platform.close(last);
        assert!(open(&mut platform).is_ok());
    }

    #[test]
    fn a_panel_is_told_a_new_scale_of_its_screen_at_the_same_size() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1)]);
        let window = open(&mut platform, bar(3, 48)).unwrap();
        platform.events();
        platform.set_screens(vec![screen(3, 0, 2)]);
        let told = platform.events();
        assert!(
            matches!(told[1], Event::Configure { window: its, scale, .. } if its == window && scale == 2.0),
            "{told:?}"
        );
    }

    #[test]
    fn one_act_of_the_persons_is_asked_one_thing_or_to_close_windows() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1)]);
        let key = ShellKey {
            kind: ShellKeyKind::App,
            phase: ShellKeyPhase::Pressed,
            number: 1,
            screen: ScreenId(3),
        };
        let asks = |platform: &mut Headless, request| platform.ask_shell(&request, true).is_ok();
        for (first, then) in [
            (ShellRequest::Activate(1), [false, false, true]),
            (ShellRequest::Close(1), [false, true, true]),
        ] {
            platform.tell_desktop(ShellEvent::Key(key));
            assert!(asks(&mut platform, first));
            let after = [ShellRequest::Clear, ShellRequest::Close(2), ShellRequest::Minimize(3)];
            assert_eq!(after.map(|request| asks(&mut platform, request)), then);
        }
        platform.tell_desktop(ShellEvent::Key(key));
        assert!(asks(&mut platform, ShellRequest::Clear), "another act");
        // The gear of a picture's bar leaves the marking and starts Settings.
        platform.tell_desktop(ShellEvent::Key(key));
        let starts = || ShellRequest::Launch {
            token: 1,
            launcher: "settings".to_owned(),
            task: None,
            folder: None,
            how: How::Person,
        };
        let asked = [ShellRequest::LeaveShot, ShellRequest::Clear, starts(), starts()];
        let let_in = asked.map(|request| asks(&mut platform, request));
        assert_eq!(let_in, [true, false, true, false]);
    }

    #[test]
    fn a_serial_for_a_client_s_acts_is_good_once_and_only_where_it_was_given() {
        let mut platform = Headless::desktop(Vec::new());
        platform.events();
        platform.let_act(7, Acted::Yours);
        for (serial, outcome) in [(8, Acted::Refused), (7, Acted::Yours), (7, Acted::Refused)] {
            platform.ask_shell(&ShellRequest::Act(serial), false).unwrap();
            let acted = Event::Shell(ShellEvent::Acted { serial, outcome });
            assert_eq!(platform.events(), [acted]);
        }
    }

    #[test]
    fn a_panel_has_the_keyboard_where_it_can_and_is_told_that_it_is_done_with() {
        let mut platform = Headless::desktop(vec![screen(3, 0, 1)]);
        let window = open(&mut platform, bar(3, 48)).unwrap();
        let mut still = bar(3, 20);
        (still.keyboard, still.dismiss) = (PanelKeyboard::None, false);
        let deaf = open(&mut platform, still).unwrap();
        platform.events();
        platform.activate(window, Claim::Person).unwrap();
        assert!(platform.activate(deaf, Claim::Person).is_err());
        assert_eq!(platform.events(), [Event::Focus { window, focused: true }]);
        assert!(platform.dismiss_panel(window));
        assert!(!platform.dismiss_panel(deaf));
        assert_eq!(platform.events(), [Event::Dismissed { window }]);
    }
}
