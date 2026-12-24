// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The views of the desktop's that move the windows of a screen about
//! (`dukovo_shell_scene_v1`, ADR 1202).
//!
//! desktopd says where each window goes, how bright what lies behind them
//! is, and has all of that take effect at once with `commit`; [`crate::scenes`]
//! takes the windows there. A window that is gone is passed over, and so is
//! one of another screen.
//!
//! windowd shows the windows themselves again, each in its place at once,
//! when it has to: while the session is locked or has not the machine's
//! screens, as for a prompt that takes them, and when desktopd hangs or is
//! gone. desktopd is told `closed` then, and what it asks of that scene
//! afterwards is passed over. So it is where fingers on a touchpad took a
//! view back that they had begun: desktopd did not ask for that, and has its
//! panels go for it.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{ClientId, Handle, ObjectData, ObjectId};
use smithay::utils::{Point, Rectangle};
use window_protocols::shell::{MOVE_MOST_MS, SceneKind, WHOLE, manager, scene};

use super::{Fault, send};
use crate::scenes::{Asked, Target, Told};
use crate::shell::Shell;

/// How large a box is at the most that a window is fitted into, in points,
/// and how far from the screen's corner: much more than any screen has, and
/// little enough for no sum of them to overflow.
const FURTHEST: i32 = 1 << 20;

/// A scene that desktopd made and did not destroy.
#[derive(Debug)]
struct Scene {
    object: ObjectId,
    screen: Output,
    kind: SceneKind,
    /// What the next commit has it be.
    asked: Asked<Window>,
    /// Whether the windows left it: it is over unless desktopd commits it
    /// anew, and does not keep its screen from another.
    left: bool,
}

/// The scenes of the desktopd that is there: at most one that is not over
/// for each screen, and one that is until the next is made there.
#[derive(Debug, Default)]
pub struct Made {
    scenes: Vec<Scene>,
    /// Whether the desktopd that had the windows elsewhere is gone.
    lost: bool,
}

impl Made {
    /// The scene whose object is `object`.
    fn of(&mut self, object: &ObjectId) -> Option<&mut Scene> {
        self.scenes.iter_mut().find(|scene| scene.object == *object)
    }

    /// desktopd is gone, and with it what it had of the windows.
    pub(super) fn lost(&mut self) {
        self.scenes.clear();
        self.lost = true;
    }
}

/// `strength`, of [`WHOLE`], of 1.
fn share(strength: u32) -> f64 {
    f64::from(strength.min(WHOLE)) / f64::from(WHOLE)
}

/// `for_ms` milliseconds, as long as a scene may take at the most, in
/// nanoseconds.
fn within(for_ms: u32) -> u64 {
    u64::from(for_ms.min(MOVE_MOST_MS)) * 1_000_000
}

/// Makes the object `object` for a scene of the kind `kind` on `screen`,
/// which is `None` for one that is gone.
///
/// # Errors
///
/// What desktopd did wrong, for its manager.
pub fn get(
    shell: &mut Shell,
    object: ObjectId,
    screen: Option<Output>,
    kind: u32,
) -> Result<Arc<dyn ObjectData<Shell>>, Fault> {
    let Some(kind) = SceneKind::of(kind) else {
        return Err(Fault(manager::BAD_SCENE, c"there is no such kind of scene"));
    };
    let desktopd = &mut shell.desktopd;
    let its = desktopd.is_its(&object);
    let Some(screen) = screen.filter(|_| its) else {
        send(&desktopd.display, &object, scene::CLOSED, []);
        return Ok(Arc::new(OfScene));
    };
    let scenes = &mut desktopd.scenes.scenes;
    if scenes.iter().any(|scene| scene.screen == screen && !scene.left) {
        return Err(Fault(manager::BAD_SCENE, c"the screen has a scene already"));
    }
    scenes.retain(|scene| scene.screen != screen);
    scenes.push(Scene { object, screen, kind, asked: Asked::default(), left: false });
    Ok(Arc::new(OfScene))
}

impl Shell {
    /// Does the request `opcode` with `args` for the scene `object`.
    fn do_with_scene(
        &mut self,
        object: &ObjectId,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) {
        match (opcode, args) {
            (scene::SET_TARGET, [Argument::Object(window), rest @ ..]) => {
                self.set_target(object, window, rest);
            }
            (scene::UNSET_TARGET, [Argument::Object(window)]) => {
                let window = self.desktopd.windows.window(window);
                if let Some(scene) = self.desktopd.scenes.of(object) {
                    scene.asked.targets.retain(|target| Some(&target.window) != window.as_ref());
                }
            }
            (scene::SET_FRONT, [Argument::Object(window)]) => {
                let front = self.desktopd.windows.window(window);
                if let Some(scene) = self.desktopd.scenes.of(object) {
                    scene.asked.front = front;
                }
            }
            (scene::SET_GROUND, &[Argument::Uint(strength)]) => {
                if let Some(scene) = self.desktopd.scenes.of(object) {
                    scene.asked.ground = share(strength);
                }
            }
            (scene::COMMIT, &[Argument::Uint(for_ms)]) => self.commit_scene(object, for_ms),
            (scene::LEAVE, &[Argument::Uint(for_ms)]) => {
                if let Some(scene) = self.desktopd.scenes.of(object) {
                    self.windows.leave_scene(&scene.screen.name(), within(for_ms));
                    self.changed.windows = true;
                }
            }
            // `destroy` is told of in `destroyed`.
            _ => {}
        }
    }

    /// Has the next commit of the scene `object` put the window of desktopd's
    /// object `window` where `args` say: the corner of a box from the
    /// screen's, its size, and the strength.
    fn set_target(
        &mut self,
        object: &ObjectId,
        window: &ObjectId,
        args: &[Argument<ObjectId, OwnedFd>],
    ) {
        let &[
            Argument::Int(x),
            Argument::Int(y),
            Argument::Uint(width),
            Argument::Uint(height),
            Argument::Uint(strength),
        ] = args
        else {
            return;
        };
        let window = self.desktopd.windows.window(window);
        let Some(scene) = self.desktopd.scenes.of(object) else { return };
        let Some(area) = self.windows.space.output_geometry(&scene.screen) else { return };
        let Some(window) = window else { return };
        let from = |place: i32| place.clamp(-FURTHEST, FURTHEST);
        let long = |length: u32| i32::try_from(length).unwrap_or(FURTHEST).clamp(1, FURTHEST);
        let within = Rectangle::new(
            area.loc + Point::from((from(x), from(y))),
            (long(width), long(height)).into(),
        );
        let targets = &mut scene.asked.targets;
        targets.retain(|target| target.window != window);
        // Each window once. The commit leaves out those that are gone: they
        // are looked for here only where there would be more than windows,
        // for a scene that is never committed.
        if targets.len() >= self.windows.opened().len() {
            targets.retain(|target| self.windows.framed(&target.window).is_some());
        }
        targets.push(Target { window, within, strength: share(strength) });
    }

    /// Has the windows go where the scene `object` has them, within `for_ms`
    /// milliseconds. As it comes to show, the popups of the screen's windows
    /// are done: nothing reaches them.
    fn commit_scene(&mut self, object: &ObjectId, for_ms: u32) {
        let Some(scene) = self.desktopd.scenes.of(object) else { return };
        scene.left = false;
        scene.asked.targets.retain(|target| self.windows.framed(&target.window).is_some());
        let front = scene.asked.front.take();
        let asked = Asked { front, ..scene.asked.clone() };
        let screen = scene.screen.name();
        if !self.windows.views.scenes.lives(&screen) {
            let there = self.windows.opened().iter().filter(|framed| framed.screen() == screen);
            let there: Vec<Window> = there.map(|framed| framed.window.clone()).collect();
            self.close_popups(&there);
        }
        self.windows.commit_scene(&screen, &asked, within(for_ms));
        self.changed.windows = true;
    }

    /// Ends the scenes whose screens are gone, and every scene and look
    /// where windowd shows the windows themselves, as `shows_itself` says, or
    /// because the desktopd that had them elsewhere is gone: the windows are
    /// in their places at once. Returns whether any were not.
    pub fn settle_scenes(&mut self, shows_itself: bool) -> bool {
        let made = &mut self.desktopd.scenes;
        let all = core::mem::take(&mut made.lost) || shows_itself;
        // This is asked with every turn of a desktop that has no view.
        if made.scenes.is_empty() && !self.windows.views.any_is_the_desktops() {
            return false;
        }
        let there: Vec<&Output> = self.windows.space.outputs().collect();
        let over = made.scenes.extract_if(.., |scene| all || !there.contains(&&scene.screen));
        let mut screens: Vec<String> = Vec::new();
        for scene in over {
            send(&self.desktopd.display, &scene.object, scene::CLOSED, []);
            screens.push(scene.screen.name());
        }
        if all {
            screens.extend(there.iter().map(|screen| screen.name()));
        }
        screens.retain(|screen| self.windows.views.is_the_desktops(screen));
        screens.iter().for_each(|screen| self.windows.end_views_on(screen));
        self.changed.windows |= !screens.is_empty();
        !screens.is_empty()
    }

    /// Tells desktopd which scenes have their windows where it wanted them,
    /// or in their own places. Returns whether any has.
    pub fn tell_scenes(&mut self) -> bool {
        let told = self.windows.views.scenes.take_told();
        let scenes = &mut self.desktopd.scenes.scenes;
        for (screen, what) in &told {
            let its = |scene: &Scene| scene.screen.name() == *screen;
            let Some(at) = scenes.iter().position(its) else { continue };
            scenes[at].left = *what != Told::Arrived;
            let event = match what {
                Told::Arrived => scene::ARRIVED,
                Told::Left => scene::LEFT,
                Told::TakenBack => scene::CLOSED,
            };
            send(&self.desktopd.display, &scenes[at].object, event, []);
            if *what == Told::TakenBack {
                scenes.remove(at);
            }
        }
        !told.is_empty()
    }

    /// The kind of the view that is open, on whichever screen: its windows
    /// are where desktopd has them, or on their way there.
    pub fn open_view(&self) -> Option<SceneKind> {
        let views = &self.windows.views.scenes;
        let open = |scene: &&Scene| views.is_open(&scene.screen.name());
        self.desktopd.scenes.scenes.iter().find(open).map(|scene| scene.kind)
    }

    /// The names of the screens on which the windows of a view of `kind` are
    /// on their way: there if it `comes`, or else home.
    pub fn views_on_their_way(&self, kind: SceneKind, comes: bool) -> Vec<String> {
        let views = &self.windows.views.scenes;
        let of_kind = self.desktopd.scenes.scenes.iter().filter(|scene| scene.kind == kind);
        let mut screens: Vec<String> = of_kind.map(|scene| scene.screen.name()).collect();
        screens.retain(|screen| views.moves(screen) && views.is_open(screen) == comes);
        screens
    }

    /// The person asks for a view: one that fingers took back is over at
    /// once, so that desktopd does not take the key for one that closes it.
    pub fn end_taken_back(&mut self) {
        let views = &self.windows.views.scenes;
        let back = |scene: &mut Scene| views.is_taken_back(&scene.screen.name());
        let over: Vec<Scene> = self.desktopd.scenes.scenes.extract_if(.., back).collect();
        for Scene { object, screen, .. } in over {
            send(&self.desktopd.display, &object, scene::CLOSED, []);
            self.windows.end_views_on(&screen.name());
            self.changed.windows = true;
        }
    }
}

/// desktopd's object for a scene.
#[derive(Debug)]
struct OfScene;

impl ObjectData<Shell> for OfScene {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        shell.do_with_scene(&request.sender_id, request.opcode, &request.args);
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        let scenes = &mut shell.desktopd.scenes.scenes;
        let Some(at) = scenes.iter().position(|scene| scene.object == object) else { return };
        let screen = scenes.swap_remove(at).screen.name();
        if shell.windows.views.scenes.lives(&screen) {
            shell.windows.end_views_on(&screen);
            shell.changed.windows = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strength_is_a_share_of_the_whole_and_no_more_than_that() {
        assert_eq!([0, WHOLE / 4, WHOLE, u32::MAX].map(share), [0.0, 0.25, 1.0, 1.0]);
    }

    #[test]
    fn no_motion_takes_longer_than_the_protocol_has_it() {
        assert_eq!(within(250), 250_000_000);
        assert_eq!(within(u32::MAX), within(MOVE_MOST_MS));
    }
}
