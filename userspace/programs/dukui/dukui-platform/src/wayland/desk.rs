// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's side of the window server (`dukovo_shell_v1`, ADR 1202),
//! on the one connection that is offered it: its panels, the screens, the
//! windows, the keys that are its own, the notification area, and what it
//! asks for.
//!
//! What the screens are is told of only here: any other app binds none, and
//! hears no more than that one came or went ([`Event::ScreensChanged`]).
//! Every length is in points.
//!
//! What works a window or starts an app is done for the person alone, so
//! such a request names the last thing they did, by the serial of its
//! event (`person.rs`): a key or a button in one of the
//! desktop's surfaces, a key of the desktop's own, or what their screen
//! reader did, whose serial is 0. Where the person presses a button and
//! nothing happens, look there first.
//!
//! The window server asks now and then whether the desktop runs, and is
//! answered from the app's own wait, so that an app that hangs is found.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::os::fd::AsFd;
use std::path::Path;
use std::sync::Arc;

use wayland_client::backend::Backend;
use wayland_client::protocol::{wl_output, wl_registry, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::xdg_output::zv1::client::{zxdg_output_manager_v1, zxdg_output_v1};
use window_protocols::client::{
    Global, IconWanted, NotSent, SceneTold, Shell, ShellArea, ShellAreaTold, ShellKeys,
    ShellPressed, ShellRun, ShellScene, ShellShots, ShellSurface, ShellTold, ShellWindows,
    ShotsTold, SurfaceTold, Wallpaper,
};
use window_protocols::shell::{How, LENGTH_MOST, When};

use super::Told;
use super::access::not_sent;
use super::window::refused;
use crate::shell::{
    Handed, Panel, PanelManner, PanelPlace, Pictured, SceneKind, SceneStep, Screen, ScreenId,
    ShellEvent, ShellKey, ShellRequest, check_place,
};
use crate::{Claim, Event, PlatformError, PointerEvent, PointerKind, Size, WindowId, WindowState};

/// The version of `wl_output` that names the screen.
const OUTPUT: u32 = 4;

/// More screens than any machine drives, which bounds what the window
/// server's offers are kept of.
const SCREENS_MOST: usize = 16;

/// The most characters of a screen's name that are kept: a socket's name,
/// such as `HDMI-A-1`, is far shorter.
const SCREEN_NAME_MOST: usize = 32;

/// The desktop's objects, on a connection that has them.
#[derive(Debug)]
pub(super) struct Desk {
    shell: Shell,
    windows: ShellWindows,
    keys: ShellKeys,
    area: ShellArea,
    /// The bar of the pictures of the screen.
    shots: ShellShots,
    /// How many batches of the windows were taken as events.
    listed: u64,
    /// The scene of each screen that has one.
    scenes: BTreeMap<ScreenId, Scene>,
}

/// The scene of a screen.
#[derive(Debug)]
struct Scene {
    kind: SceneKind,
    object: ShellScene,
    /// The windows that have a target in it.
    windows: BTreeSet<u64>,
}

impl Scene {
    /// Has the windows go where `step` says. One that closed meanwhile goes
    /// nowhere.
    fn go(&mut self, step: &SceneStep, windows: &ShellWindows) -> Result<(), NotSent> {
        let shown = step.targets.iter().map(|target| target.window).collect();
        for id in std::mem::replace(&mut self.windows, shown) {
            if !self.windows.contains(&id) {
                let _ = self.object.unset_target(id, windows);
            }
        }
        for target in &step.targets {
            let _ = self.object.set_target(*target, windows);
        }
        if let Some(front) = step.front {
            let _ = self.object.set_front(front, windows);
        }
        self.object.set_ground(step.ground)?;
        self.object.commit(step.duration_ms)
    }
}

/// The screens, and what is asked of them.
#[derive(Debug, Default)]
pub(super) struct Screens {
    /// Their globals, until they are bound.
    offered: Vec<Global>,
    /// What tells a screen's size in points.
    manager: Option<zxdg_output_manager_v1::ZxdgOutputManagerV1>,
    outputs: BTreeMap<u32, Output>,
    /// Something of them changed that was not told yet.
    changed: bool,
    /// The screens that were there as the link came up were offered: one
    /// that comes or goes from here on is a change.
    pub(super) listed: bool,
}

/// A screen, as the window server tells it.
#[derive(Debug)]
struct Output {
    object: wl_output::WlOutput,
    logical: zxdg_output_v1::ZxdgOutputV1,
    /// What it said so far, and what it had said at its last `done`.
    says: Says,
    said: Option<Says>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Says {
    name: String,
    place: (i32, i32),
    size: Size,
    mode: Size,
    /// It stands on its side.
    turned: bool,
}

impl Output {
    fn screen(&self) -> Option<Screen> {
        let Says { name, place, size, mode, turned } = self.said.clone()?;
        let pixels = if turned { Size { width: mode.height, height: mode.width } } else { mode };
        let id = ScreenId::from(&self.object.id());
        (size.width > 0 && size.height > 0).then_some(Screen { id, name, place, size, pixels })
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.logical.destroy();
        self.object.release();
    }
}

impl Desk {
    /// Binds the desktop's object from `global`, and asks for its windows,
    /// its keys, the notification area and the bar of the pictures of the
    /// screen: from then on these are the app's to answer and to show.
    pub(super) fn bind(
        backend: &Backend,
        registry: &wl_registry::WlRegistry,
        global: Global,
    ) -> Result<Desk, NotSent> {
        let shell = Shell::bind(backend, &registry.id(), global)?;
        let (windows, keys, area) = (shell.windows()?, shell.keys()?, shell.area()?);
        let shots = shell.shots()?;
        let (listed, scenes) = (0, BTreeMap::new());
        Ok(Desk { shell, windows, keys, area, shots, listed, scenes })
    }

    /// Moves the windows of `screen`, whose `wl_output` is `output`, as
    /// `step` of a scene of `kind` says.
    fn scene(
        &mut self,
        (screen, output): (ScreenId, &wl_output::WlOutput),
        kind: SceneKind,
        step: &SceneStep,
    ) -> Result<(), NotSent> {
        if self.scenes.get(&screen).is_some_and(|scene| scene.kind != kind) {
            self.scenes.remove(&screen);
        }
        let scene = match self.scenes.entry(screen) {
            Entry::Occupied(there) => there.into_mut(),
            Entry::Vacant(none) => {
                let object = self.shell.scene(&output.id(), kind)?;
                none.insert(Scene { kind, object, windows: BTreeSet::new() })
            }
        };
        scene.go(step, &self.windows)
    }

    /// What the window server said of the scenes, without those it ended.
    fn scenes_told(&mut self) -> Vec<(ScreenId, SceneTold)> {
        let told: Vec<(ScreenId, SceneTold)> = self
            .scenes
            .iter()
            .flat_map(|(screen, scene)| scene.object.told().into_iter().map(|told| (*screen, told)))
            .collect();
        for (screen, _) in told.iter().filter(|(_, told)| *told != SceneTold::Arrived) {
            self.scenes.remove(screen);
        }
        told
    }
}

impl Told {
    /// The window server offers the screen `global`.
    pub(super) fn screen_offered(&mut self, global: Global) {
        if self.screens.offered.len() + self.screens.outputs.len() < SCREENS_MOST {
            self.screens.offered.push(global);
            self.screens_changed();
        }
    }

    /// What tells the screens' sizes in points is `manager`.
    pub(super) fn screens_told_by(&mut self, manager: zxdg_output_manager_v1::ZxdgOutputManagerV1) {
        self.screens.manager = Some(manager);
    }

    /// The window server no longer offers the global `name`, which may be a
    /// screen's.
    pub(super) fn screen_gone(&mut self, name: u32) {
        let offered = self.screens.offered.len();
        self.screens.offered.retain(|(offered, _)| *offered != name);
        let bound = self.screens.outputs.remove(&name).is_some();
        self.screens.changed |= bound;
        if bound || offered != self.screens.offered.len() {
            self.screens_changed();
        }
    }

    /// Tells the app that the screens are other ones than before.
    fn screens_changed(&mut self) {
        if self.screens.listed {
            self.events.push_back(Event::ScreensChanged);
        }
    }

    /// Binds the screens that were offered, once this is known to be the
    /// desktop's connection.
    pub(super) fn bind_screens(&mut self, handle: &QueueHandle<Told>) {
        let Some((registry, _)) = self.registry.as_ref().zip(self.desk.as_ref()) else { return };
        let Some(manager) = &self.screens.manager else { return };
        for (name, version) in std::mem::take(&mut self.screens.offered) {
            if version < OUTPUT {
                continue;
            }
            let object: wl_output::WlOutput = registry.bind(name, OUTPUT, handle, name);
            let logical = manager.get_xdg_output(&object, handle, name);
            let output = Output { object, logical, says: Says::default(), said: None };
            self.screens.outputs.insert(name, output);
        }
    }

    /// The `wl_output` of the screen `id`.
    fn output(&self, id: ScreenId) -> Result<&wl_output::WlOutput, PlatformError> {
        let outputs = self.screens.outputs.values().map(|output| &output.object);
        let mut named = outputs.filter(|object| ScreenId::from(&object.id()) == id);
        named.next().ok_or_else(|| refused("the screen is gone"))
    }

    /// The desktop's objects.
    fn desk(&self) -> Result<&Desk, PlatformError> {
        self.desk.as_ref().ok_or(PlatformError::Lacks("dukovo_shell_manager_v1"))
    }

    /// Makes `surface` the panel `panel`, which its first commit places.
    pub(super) fn panel_of(
        &self,
        surface: &wl_surface::WlSurface,
        panel: &Panel,
    ) -> Result<ShellSurface, PlatformError> {
        check_place(&panel.place)?;
        let output = self.output(panel.screen)?.id();
        let shell = &self.desk()?.shell;
        let made = shell.surface(&surface.id(), &output, panel.layer, panel.name);
        let made = made.map_err(not_sent)?;
        made.lie(panel.place).map_err(not_sent)?;
        made.behave(panel.keyboard, panel.backdrop, panel.dismiss).map_err(not_sent)?;
        if panel.unshared {
            // As large as a panel can be, so that it holds at any size.
            let all = (0, 0, LENGTH_MOST, LENGTH_MOST);
            made.leave_out(&[(all, When::Shared)]).map_err(not_sent)?;
        }
        Ok(made)
    }

    /// Has the panel `id` lie at `place`.
    pub(super) fn place_panel(&self, id: WindowId, place: PanelPlace) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let panel = window.panel().ok_or(PlatformError::Lacks("a panel's place for a window"))?;
        check_place(&place)?;
        let _turn = window.take_turn();
        panel.lie(place).map_err(not_sent)?;
        window.surface.commit();
        Ok(())
    }

    /// Has the panel `id` be as `manner` says.
    pub(super) fn set_manner(
        &self,
        id: WindowId,
        manner: PanelManner,
    ) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let panel = window.panel().ok_or(PlatformError::Lacks("a panel's manner for a window"))?;
        let _turn = window.take_turn();
        panel.manner(manner.blur, manner.hides).map_err(not_sent)?;
        window.surface.commit();
        Ok(())
    }

    /// Has the panel `id` show `pictures`, over what is drawn there.
    pub(super) fn set_pictures(
        &self,
        id: WindowId,
        pictures: &[Pictured],
    ) -> Result<(), PlatformError> {
        let windows = &self.desk()?.windows;
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let panel = window.panel().ok_or(PlatformError::Lacks("pictures on a window"))?;
        let _turn = window.take_turn();
        panel.show(pictures, windows).map_err(not_sent)?;
        window.surface.commit();
        Ok(())
    }

    /// Has `panel` have the keyboard on behalf of whom `claim` says. It is
    /// the person's to give, so on behalf of any other nothing is asked.
    pub(super) fn give_keyboard(
        &self,
        panel: &ShellSurface,
        claim: &Claim,
    ) -> Result<(), PlatformError> {
        match claim {
            Claim::Person => panel.take_keyboard(self.person_serial()).map_err(not_sent),
            Claim::Nobody | Claim::Token(_) => Ok(()),
        }
    }

    /// Has the panel `id` give the keyboard back.
    pub(super) fn leave_keyboard(&self, id: WindowId) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        let panel =
            window.panel().ok_or(PlatformError::Lacks("a panel's keyboard for a window"))?;
        panel.leave_keyboard().map_err(not_sent)
    }

    /// Asks the window server for `request`, for the person if `by_person`.
    pub(super) fn ask_shell(
        &mut self,
        request: &ShellRequest,
        by_person: bool,
    ) -> Result<(), PlatformError> {
        self.desk()?;
        request.check(by_person)?;
        let asked = match self.ask_scene(request)? {
            Some(asked) => asked,
            None => match self.ask_copies(request)? {
                Some(asked) => asked,
                None => self.ask_windows(request)?,
            },
        };
        match asked {
            Ok(()) => Ok(()),
            // A window that closed meanwhile, or a connection that ended,
            // which the next wait finds.
            Err(NotSent::Gone) => Ok(()),
            Err(NotSent::TooLong | NotSent::ZeroByte | NotSent::Older) => {
                Err(refused("the ID of an app or of its task is none that there is"))
            }
        }
    }

    /// Sends `request` if it is of what was copied, which the app's own
    /// data takes part in.
    fn ask_copies(
        &mut self,
        request: &ShellRequest,
    ) -> Result<Option<Result<(), NotSent>>, PlatformError> {
        let serial = self.person_serial();
        let Some(Desk { shell, .. }) = &self.desk else { return Ok(None) };
        Ok(Some(match request {
            ShellRequest::ReadCopy { number, kind, into } => {
                shell.read_copy(*number, *kind, into.as_fd())
            }
            ShellRequest::OfferCopy { offer, instead } => {
                let mut sent = Ok(());
                self.data.offer(Arc::clone(offer), |source| {
                    sent = shell.offer_copy(&source.id(), *instead, serial);
                })?;
                sent
            }
            ShellRequest::Paste(offer) => {
                let mut sent = Ok(());
                self.data.offer(Arc::clone(offer), |source| {
                    sent = shell.paste(&source.id(), serial);
                })?;
                sent
            }
            ShellRequest::DropCopy => {
                self.data.let_go();
                Ok(())
            }
            _ => return Ok(None),
        }))
    }

    /// Sends `request` if it is of a scene.
    fn ask_scene(
        &mut self,
        request: &ShellRequest,
    ) -> Result<Option<Result<(), NotSent>>, PlatformError> {
        let of = match request {
            ShellRequest::Scene(screen, ..) => Some(self.output(*screen)?.clone()),
            _ => None,
        };
        let Some(desk) = &mut self.desk else { return Ok(None) };
        Ok(match (request, of) {
            (ShellRequest::Scene(screen, kind, step), Some(output)) => {
                Some(desk.scene((*screen, &output), *kind, step))
            }
            (ShellRequest::LeaveScene(screen, duration_ms), _) => {
                let scene = desk.scenes.get(screen);
                Some(scene.map_or(Ok(()), |scene| scene.object.leave(*duration_ms)))
            }
            (ShellRequest::EndScene(screen), _) => {
                desk.scenes.remove(screen);
                Some(Ok(()))
            }
            _ => None,
        })
    }

    /// Sends `request`, which is of the windows, the desktops or an app.
    fn ask_windows(&self, request: &ShellRequest) -> Result<Result<(), NotSent>, PlatformError> {
        let Desk { shell, windows, area, shots, .. } = self.desk()?;
        let serial = self.person_serial();
        let output = |screen: &ScreenId| Ok::<_, PlatformError>(self.output(*screen)?.id());
        Ok(match request {
            ShellRequest::Activate(id) => windows.activate(*id, serial),
            ShellRequest::Minimize(id) => windows.minimize(*id),
            ShellRequest::Maximize(id, maximized) => windows.maximize(*id, *maximized),
            ShellRequest::Close(id) => windows.close(*id, serial),
            ShellRequest::MoveTo(id, screen, desktop) => {
                windows.move_to(*id, &output(screen)?, *desktop)
            }
            ShellRequest::ShowEverywhere(id, on) => windows.show_everywhere(*id, *on),
            ShellRequest::Peek(id, on) => windows.peek(*id, *on),
            ShellRequest::OpenMenu(id, screen, at) => {
                windows.open_menu(*id, &output(screen)?, *at, serial)
            }
            ShellRequest::Clear => windows.clear(serial),
            ShellRequest::LookThrough(screen, on) => windows.look_through(&output(screen)?, *on),
            ShellRequest::ShowGroup(group) => windows.show_group(*group, serial),
            ShellRequest::Arrange(screen, layout) => windows.arrange(&output(screen)?, *layout),
            ShellRequest::ShowDesktop(screen, desktop) => {
                windows.show_desktop(&output(screen)?, *desktop, serial)
            }
            ShellRequest::AddDesktop(screen) => windows.add_desktop(&output(screen)?),
            ShellRequest::CloseDesktop(screen, desktop) => {
                windows.close_desktop(&output(screen)?, *desktop)
            }
            ShellRequest::MoveDesktop(screen, desktop, to) => {
                windows.move_desktop(&output(screen)?, *desktop, *to)
            }
            ShellRequest::NameDesktop(screen, desktop, name) => {
                windows.name_desktop(&output(screen)?, *desktop, name)
            }
            ShellRequest::Act(serial) => shell.act(*serial),
            ShellRequest::Launch { token, launcher, task, folder, how } => {
                let task = task.as_deref().unwrap_or_default();
                let folder = folder.as_deref().and_then(Path::to_str).unwrap_or_default();
                let serial = if *how == How::Quiet { 0 } else { serial };
                shell.launch(*token, launcher, task, folder, *how, serial)
            }
            ShellRequest::Run { token, command, launcher, terminal, how } => {
                let command = command.as_fd();
                let run = ShellRun { command, launcher, terminal: *terminal, how: *how };
                let serial = if *how == How::Quiet { 0 } else { serial };
                shell.run(*token, run, serial)
            }
            ShellRequest::OpenFor { token, launcher, app, press } => {
                let [app, press] = [app, press].map(|text| text.as_deref().unwrap_or_default());
                shell.open_for(*token, launcher, app, press)
            }
            ShellRequest::OpenHere { token, launcher } => shell.open_here(*token, launcher, serial),
            ShellRequest::Say(words) => shell.say(words, false),
            ShellRequest::SayNow(words) => shell.say(words, true),
            ShellRequest::Notifications => area.get_notifications(),
            ShellRequest::Mark(name) => area.set_mark(name.unwrap_or_default()),
            ShellRequest::ShowClients => area.show_clients(serial),
            ShellRequest::StopCapture(app) => area.stop_capture(app, serial),
            ShellRequest::TakePicture(of) => shell.take_picture(*of, serial),
            ShellRequest::ChooseShot(choice) => shots.choose(*choice, serial),
            ShellRequest::TakeShot => shots.take(serial),
            ShellRequest::LeaveShot => shots.leave(serial),
            ShellRequest::SaveShot(number) => shots.save(*number, serial),
            ShellRequest::Wallpaper { screen, desktop, picture, fade_ms } => {
                let wallpaper = Wallpaper {
                    file: picture.file.as_fd(),
                    size: (picture.size.width, picture.size.height),
                    stride: picture.stride,
                };
                shell.set_wallpaper(&output(screen)?, *desktop, wallpaper, *fade_ms)
            }
            ShellRequest::Icon { app, picture: Some(picture) } => {
                windows.set_icon(app, picture.size.width, picture.file.as_fd())
            }
            ShellRequest::Icon { app, picture: None } => windows.no_icon(app),
            // `ask_scene` and `ask_copies` sent them.
            ShellRequest::Scene(..)
            | ShellRequest::LeaveScene(..)
            | ShellRequest::EndScene(_)
            | ShellRequest::ReadCopy { .. }
            | ShellRequest::OfferCopy { .. }
            | ShellRequest::Paste(_)
            | ShellRequest::DropCopy => Ok(()),
        })
    }

    /// Tells the app what the window server said to the desktop, and says
    /// that the app runs where it asks.
    pub(super) fn hear_desk(&mut self) {
        let Some(desk) = &mut self.desk else { return };
        for told in desk.shell.told() {
            let event = match told {
                ShellTold::Ping(serial) => {
                    // A connection that is gone is found when it is read.
                    let _ = desk.shell.pong(serial);
                    continue;
                }
                ShellTold::Session(session) => ShellEvent::Session(session),
                ShellTold::Launched(token) => ShellEvent::Launched { token, refused: None },
                ShellTold::NotLaunched { token, why } => {
                    ShellEvent::Launched { token, refused: Some(why) }
                }
                ShellTold::OpensFor { token, pressed, activation } => {
                    ShellEvent::OpensFor { token, pressed, activation }
                }
                ShellTold::Copy(copy) => ShellEvent::Copy(copy),
                ShellTold::Pasted(outcome) => ShellEvent::Pasted(outcome),
                ShellTold::Caret(caret) => ShellEvent::Caret(caret),
                ShellTold::Acted { serial, outcome } => ShellEvent::Acted { serial, outcome },
                ShellTold::Calls(connection) => {
                    // Another connection comes when actionsd starts anew.
                    let Some(connection) = connection.take() else { continue };
                    ShellEvent::Calls(Handed::new(connection))
                }
            };
            self.events.push_back(Event::Shell(event));
        }
        for told in desk.area.told() {
            let event = match told {
                ShellAreaTold::Notifications(connection) => {
                    ShellEvent::Notifications(Some(Handed::new(connection)))
                }
                ShellAreaTold::NoNotifications => ShellEvent::Notifications(None),
                ShellAreaTold::Acting { names, more } => ShellEvent::Acting { names, more },
                ShellAreaTold::Captures(apps) => ShellEvent::Captures(apps),
            };
            self.events.push_back(Event::Shell(event));
        }
        for told in desk.shots.told() {
            let event = match told {
                ShotsTold::Bar(screen, choices) => ShellEvent::ShotBar(Some((screen, choices))),
                ShotsTold::NoBar => ShellEvent::ShotBar(None),
                ShotsTold::Taken(taken) => ShellEvent::ShotTaken(taken),
                ShotsTold::Saved(number, path) => ShellEvent::ShotSaved(number, path),
                ShotsTold::PutAway(number) => ShellEvent::ShotPutAway(number),
            };
            self.events.push_back(Event::Shell(event));
        }
        if std::mem::take(&mut self.screens.changed) {
            let screens = self.screens.outputs.values().filter_map(Output::screen).collect();
            self.events.push_back(Event::Shell(ShellEvent::Screens(screens)));
        }
        let batches = desk.windows.batches();
        if std::mem::replace(&mut desk.listed, batches) != batches {
            let list = desk.windows.list();
            self.events.push_back(Event::Shell(ShellEvent::Windows(list)));
        }
        for IconWanted { app, side } in desk.windows.icons_wanted() {
            self.events.push_back(Event::Shell(ShellEvent::IconWanted { app, side }));
        }
        let scenes = desk.scenes_told();
        let scenes = scenes.into_iter().map(|(screen, told)| ShellEvent::Scene(screen, told));
        self.events.extend(scenes.map(Event::Shell));
        let pressed = desk.keys.pressed();
        self.hear_panels();
        for key in pressed {
            self.person_did(key.serial);
            // A menu the key opens has its grab by the key's serial.
            self.pressed = Some(key.serial);
            let ShellPressed { key: kind, phase, number, screen, .. } = key;
            let key = ShellKey { kind, phase, number, screen };
            self.events.push_back(Event::Shell(ShellEvent::Key(key)));
        }
    }

    /// Takes in what the panels were told.
    fn hear_panels(&mut self) {
        let panels = self.windows.iter().filter_map(|(id, window)| Some((*id, window.panel()?)));
        let told: Vec<(WindowId, SurfaceTold)> = panels
            .flat_map(|(id, panel)| panel.told().into_iter().map(move |told| (id, told)))
            .collect();
        for (id, told) in told {
            let Some(window) = self.windows.get_mut(&id) else { continue };
            match told {
                SurfaceTold::Configure { serial, size: (width, height) } => {
                    window.wish.0 = Some(Size { width, height });
                    window.wish.1.active = true;
                    self.configured(id, Some(serial), None);
                }
                SurfaceTold::Suspended(suspended) => {
                    window.wish.1 = WindowState { suspended, ..window.wish.1 };
                    // One that has no size yet is told with its first.
                    if window.wish.0.is_some() {
                        self.configured(id, None, None);
                    }
                }
                SurfaceTold::Dismissed => put_dismissed(&mut self.events, id),
                SurfaceTold::Closed => self.events.push_back(Event::Close(id)),
            }
        }
    }
}

/// Puts that the person is done with the panel `window` in turn among the
/// events not yet taken. The panels' events are gathered after those of the
/// pointer that came in the same read, and the press elsewhere that the panel
/// closes for came after it was told to: a button that opens the panel finds
/// it closing, not open.
fn put_dismissed(events: &mut VecDeque<Event>, window: WindowId) {
    let elsewhere = |event: &Event| {
        matches!(event, Event::Pointer(PointerEvent {
            window: its,
            kind: PointerKind::Button { pressed: true, .. },
            ..
        }) if *its != window)
    };
    let at = events.iter().position(elsewhere).unwrap_or(events.len());
    events.insert(at, Event::Dismissed { window });
}

impl Dispatch<wl_output::WlOutput, u32> for Told {
    fn event(
        told: &mut Told,
        _output: &wl_output::WlOutput,
        event: wl_output::Event,
        name: &u32,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        use wl_output::Transform;
        let Some(output) = told.screens.outputs.get_mut(name) else { return };
        match event {
            wl_output::Event::Geometry { transform, .. } => {
                output.says.turned = matches!(
                    transform,
                    WEnum::Value(
                        Transform::_90
                            | Transform::_270
                            | Transform::Flipped90
                            | Transform::Flipped270
                    )
                );
            }
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. }
                if flags.contains(wl_output::Mode::Current) =>
            {
                output.says.mode = size_of(width, height);
            }
            wl_output::Event::Name { name } => output.says.name = screen_name(&name),
            wl_output::Event::Done => {
                let says = Some(output.says.clone());
                told.screens.changed |= output.said != says;
                output.said = says;
            }
            _ => {}
        }
    }
}

/// The name of a screen as it is kept: cut, with no control character.
fn screen_name(said: &str) -> String {
    said.chars().filter(|sign| !sign.is_control()).take(SCREEN_NAME_MOST).collect()
}

/// A size as an event gives it.
fn size_of(width: i32, height: i32) -> Size {
    let side = |length: i32| u32::try_from(length).unwrap_or(0);
    Size { width: side(width), height: side(height) }
}

impl Dispatch<zxdg_output_v1::ZxdgOutputV1, u32> for Told {
    fn event(
        told: &mut Told,
        _logical: &zxdg_output_v1::ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        name: &u32,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let Some(output) = told.screens.outputs.get_mut(name) else { return };
        // The screen's `done` says when these are whole.
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => output.says.place = (x, y),
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                output.says.size = size_of(width, height);
            }
            _ => {}
        }
    }
}

delegate_noop!(Told: zxdg_output_manager_v1::ZxdgOutputManagerV1);

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{Button, Modifiers};

    #[test]
    fn a_screen_s_name_is_cut_and_holds_no_control_character() {
        assert_eq!(screen_name("HDMI-A-1"), "HDMI-A-1");
        assert_eq!(screen_name("DP\n-\u{1b}1"), "DP-1");
        assert_eq!(screen_name(&"é".repeat(4000)), "é".repeat(SCREEN_NAME_MOST));
    }

    #[test]
    fn a_screen_that_comes_or_goes_after_the_link_is_up_is_told_of() {
        let mut told = Told::default();
        told.screen_offered((1, OUTPUT));
        assert!(told.events.is_empty(), "a screen that was there is no change");
        told.screens.listed = true;
        told.screen_offered((2, OUTPUT));
        told.screen_gone(1);
        // A global that is no screen's.
        told.screen_gone(9);
        let changes = told.events.iter().filter(|event| **event == Event::ScreensChanged);
        assert_eq!((changes.count(), told.events.len()), (2, 2));
    }

    #[test]
    fn no_more_screens_are_kept_than_a_machine_drives() {
        let mut told = Told::default();
        for name in 0..100 {
            told.screen_offered((name, OUTPUT));
        }
        assert_eq!(told.screens.offered.len(), SCREENS_MOST);
        told.screen_gone(0);
        told.screen_offered((100, OUTPUT));
        assert_eq!(told.screens.offered.len(), SCREENS_MOST);
    }

    #[test]
    fn a_size_below_nothing_is_none() {
        assert_eq!(size_of(1920, 1080), Size { width: 1920, height: 1080 });
        assert_eq!(size_of(-1, i32::MIN), Size::default());
    }

    #[test]
    fn a_panel_is_done_with_before_the_press_elsewhere_that_said_so() {
        let (panel, bar) = (WindowId(1), WindowId(2));
        let button = |window, pressed| {
            Event::Pointer(PointerEvent {
                window,
                kind: PointerKind::Button { button: Button::Primary, pressed },
                x: 0.0,
                y: 0.0,
                modifiers: Modifiers::default(),
                time: Duration::ZERO,
            })
        };
        let mut events =
            VecDeque::from([button(panel, true), button(panel, false), button(bar, true)]);
        put_dismissed(&mut events, panel);
        assert_eq!(events[2], Event::Dismissed { window: panel });
        assert_eq!(events[3], button(bar, true));
        // The press was in another program's window.
        let mut events = VecDeque::from([button(panel, false)]);
        put_dismissed(&mut events, panel);
        assert_eq!(events[1], Event::Dismissed { window: panel });
    }

    #[test]
    fn what_is_asked_without_the_desktop_s_objects_is_refused() {
        let mut told = Told::default();
        let asked = told.ask_shell(&ShellRequest::Clear, true);
        assert!(matches!(asked, Err(PlatformError::Lacks(_))), "{asked:?}");
        assert_eq!(told.person_serial(), 0, "the person has done nothing yet");
    }
}
