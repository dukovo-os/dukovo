// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `frames` mode: a window drawn through DukUI's render thread, and
//! the lines it says of what the thread does with it.
//!
//! The window is a base of one color with a square layer that a spring
//! moves along X, back and forth, each time the render thread says the
//! motion arrived. The render thread draws every frame of that motion
//! by itself, so a window that is shown moves all the time, and a hidden
//! one draws nothing. The thread of the program only hands over the base
//! when the window server configures the window, and passes on what the
//! platform tells it (suspension, hints of a show).
//!
//! A line that tells a frame was presented is said once the frame's
//! record in the window's timeline has a time it showed at: the timeline
//! is read on each wake of the event loop, and on a timer while such a
//! line waits, as the platform's presentation events go to the render
//! thread and not to this one. The lines are listed in the program's
//! documentation.

use std::time::{Duration, Instant};

use dukui::render::Record;
use dukui::testing::frames::{Frames, Heard};
use dukui_platform::{
    Event, EventLoop, Platform, PlatformError, Size, Wayland, WindowId, WindowOptions, WindowState,
};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size as Area};
use dukui_render::layer::{Change, LayerId, Property, Spec};
use dukui_render::motion::Motion;
use dukui_render::painter::Painter;
use dukui_render::scene::Scene;

use crate::socket::Listening;
use crate::told::Told;
use crate::window::APP_ID;

/// The size of the window before the window server says one.
const SIZE: Size = Size { width: 160, height: 100 };

/// The moving layer, and the side of its square in pixels.
const LAYER: LayerId = LayerId(1);
const SIDE: u16 = 16;

/// How far from the left edge the layer rests at the left, in pixels.
const LEFT: f64 = 8.0;

/// How far from the right edge the layer's left side rests at the right,
/// in pixels: its own side and the same margin as at the left.
const RIGHT_MARGIN: f64 = LEFT + SIDE as f64;

/// How often the timeline is read while a line waits for a frame to
/// show.
const POLL: Duration = Duration::from_millis(20);

/// How many frames a timeline must hold to be said to be kept: a window
/// that moves for half a second draws 30 frames at 60 hertz.
const KEPT: usize = 30;

/// The color of the layer, as 0xRRGGBB.
const LAYER_COLOR: u32 = 0xff_ffff;

/// What a line waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    /// The window's first frame showed.
    Shown,
    /// The frame in this color showed, as 0xRRGGBB.
    Color(u32),
    /// The first frame after the window was visible again showed.
    Reshown,
}

/// A line that waits for the first frame to show that the render thread
/// drew after the frame of the number `after`, or any frame if none.
#[derive(Clone, Copy, Debug)]
struct Watch {
    after: Option<u64>,
    says: Says,
}

/// The window `name` and what it knows of itself.
#[derive(Debug)]
pub struct FramesWindow {
    name: String,
    id: WindowId,
    frames: Frames,
    /// The base's color, as 0xRRGGBB.
    color: u32,
    /// The size the window server last asked for, or the window's own.
    size: Size,
    scale: f64,
    /// The size and scale of the last frame handed over with its layer,
    /// none before the first: a window resized while it was hidden sets
    /// its layer again when it next draws.
    drawn: Option<(Size, f64)>,
    suspended: bool,
    /// Whether the layer moves to the right, or to the left.
    to_right: bool,
    watching: Vec<Watch>,
    over: bool,
}

/// The color a window of the name has until a test tells it another: the
/// name's hash, so that windows of different names differ.
fn color_of(name: &str) -> u32 {
    let hash = name
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    hash & 0xff_ffff
}

/// A scene of `size` pixels filled with `rgb`.
fn filled(rgb: u32, size: (u16, u16)) -> Scene {
    let mut scene = Scene::new(1.0);
    let all = Rect::new(Point::new(0.0, 0.0), Area::new(f64::from(size.0), f64::from(size.1)));
    let [_, red, green, blue] = rgb.to_be_bytes();
    Painter::new(&mut scene, all).fill(&all, Color::rgb8(red, green, blue));
    scene
}

/// Where the layer rests when it has moved to the right (`to_right`) or
/// to the left, in a window `width` pixels wide.
fn rest(to_right: bool, width: u16) -> f64 {
    if to_right { (f64::from(width) - RIGHT_MARGIN).max(LEFT) } else { LEFT }
}

/// The lines that say a window's timeline: how many frames it holds and
/// how many of them showed after the refresh they were drawn for, and
/// whether it holds enough.
pub(crate) fn timeline_lines(name: &str, records: &[Record]) -> Vec<String> {
    let missed = records.iter().filter(|record| record.missed()).count();
    let kept = if records.len() >= KEPT { "kept" } else { "short" };
    vec![
        format!("timeline {name} frames {} missed {missed}", records.len()),
        format!("timeline {name} {kept}"),
    ]
}

impl FramesWindow {
    /// Opens the window called `name` on `platform`, which is drawn when
    /// the window server first configures it. The render thread calls
    /// `wake` when it has something to tell.
    ///
    /// # Errors
    ///
    /// When the platform cannot open a window or give its presenter, or
    /// the render thread cannot start.
    pub fn open(
        platform: &mut impl Platform,
        name: &str,
        wake: impl Fn() + Send + 'static,
    ) -> Result<FramesWindow, String> {
        let options = WindowOptions {
            title: format!("DukUI test {name}"),
            app_id: APP_ID.to_owned(),
            size: SIZE,
            ..WindowOptions::default()
        };
        let id = platform.open(&options).map_err(|why| why.to_string())?;
        let presenter = platform.presenter().map_err(|why| why.to_string())?;
        let frames = Frames::start(presenter, wake)
            .map_err(|why| format!("the render thread did not start: {why}"))?;
        Ok(FramesWindow {
            name: name.to_owned(),
            id,
            frames,
            color: color_of(name),
            size: SIZE,
            scale: 1.0,
            drawn: None,
            suspended: false,
            to_right: false,
            watching: vec![Watch { after: None, says: Says::Shown }],
            over: false,
        })
    }

    /// Whether the window is closed and the program ends.
    pub fn over(&self) -> bool {
        self.over
    }

    /// Whether a line waits for a frame to show, so that the timeline is
    /// to be read before long.
    pub fn waiting(&self) -> bool {
        !self.watching.is_empty()
    }

    /// The window's size in pixels.
    fn pixels(&self) -> (u16, u16) {
        let Size { width, height } = self.size.pixels(self.scale);
        // A window wider than a frame can be is as wide as one can.
        (u16::try_from(width).unwrap_or(u16::MAX), u16::try_from(height).unwrap_or(u16::MAX))
    }

    /// The number of the newest frame in the timeline, if it holds one.
    fn newest(&self) -> Option<u64> {
        self.frames.timeline(self.id).iter().map(|record| record.number).max()
    }

    /// Hands the render thread the base, with `changes` to the layer and
    /// the configure the frame answers.
    fn hand_over(&self, changes: Vec<Change>, configure: Option<u32>) {
        let size = self.pixels();
        let base = std::sync::Arc::new(filled(self.color, size));
        self.frames.frame(self.id, (size, self.scale), Some(base), changes, configure);
    }

    /// The changes that make the layer and start it moving to where it
    /// goes next.
    fn layer(&self, first: bool) -> Vec<Change> {
        let size = (SIDE, SIDE);
        let spec = Spec {
            size,
            scene: std::sync::Arc::new(filled(LAYER_COLOR, size)),
            parent: None,
            anchor: (0.0, 0.0),
            scrolling: None,
            constraint: None,
        };
        let mut changes = vec![Change::Set { layer: LAYER, spec, changed: None }];
        if first {
            changes.push(Change::Jump { layer: LAYER, property: Property::X, value: LEFT });
        }
        changes.push(self.move_layer());
        changes
    }

    /// The change that has the layer move to the side it goes to next.
    fn move_layer(&self) -> Change {
        Change::Animate {
            layer: LAYER,
            property: Property::X,
            motion: Motion::spring(0.6, 0.85),
            target: rest(self.to_right, self.pixels().0),
            velocity: None,
            delay: 0,
        }
    }

    /// What the window server said, as this window hears it. Returns the
    /// lines to say.
    pub fn heard(&mut self, platform: &mut impl Platform, event: &Event) -> Vec<String> {
        self.frames.told(event);
        let mut said = Vec::new();
        match event {
            Event::Configure { window, size, state, scale, serial } if *window == self.id => {
                said.extend(self.configure(*size, *state, *scale, *serial));
            }
            Event::AboutToShow(window) if *window == self.id => {
                said.push(format!("hinted {}", self.name));
            }
            Event::ShowCanceled(window) if *window == self.id => {
                said.push(format!("canceled {}", self.name));
            }
            Event::Close(window) if *window == self.id => said.extend(self.close(platform)),
            _ => {}
        }
        said
    }

    /// The window server configured the window: hands over a frame that
    /// answers `serial` unless the window is suspended, which draws
    /// nothing and which the render thread answers itself. Returns the
    /// line to say, if the window hid or became visible.
    fn configure(
        &mut self,
        size: Option<Size>,
        state: WindowState,
        scale: f64,
        serial: Option<u32>,
    ) -> Option<String> {
        (self.size, self.scale) = (size.unwrap_or(self.size), scale);
        let was_suspended = core::mem::replace(&mut self.suspended, state.suspended);
        if state.suspended {
            return (!was_suspended).then(|| format!("hidden {}", self.name));
        }
        let mut said = None;
        if was_suspended {
            let after = self.newest();
            self.watching.push(Watch { after, says: Says::Reshown });
            said = Some(format!("visible {}", self.name));
        }
        let now = (self.size, self.scale);
        let changes = match self.drawn.replace(now) {
            None => self.layer(true),
            Some(drawn) if drawn != now => self.layer(false),
            Some(_) => Vec::new(),
        };
        self.hand_over(changes, serial);
        said
    }

    /// What the render thread did, as this window hears it. Returns the
    /// lines to say.
    ///
    /// # Errors
    ///
    /// When the window server is gone, which ends the render thread.
    pub fn render_heard(&mut self) -> Result<Vec<String>, String> {
        let mut said = Vec::new();
        for heard in self.frames.heard() {
            match heard {
                Heard::Settled(window, arrived)
                    if window == self.id && arrived.contains(&(LAYER, Property::X)) =>
                {
                    self.to_right = !self.to_right;
                    self.frames.frame(
                        self.id,
                        (self.pixels(), self.scale),
                        None,
                        vec![self.move_layer()],
                        None,
                    );
                }
                Heard::Spare(window, made) if window == self.id => {
                    let word = if made { "made" } else { "freed" };
                    said.push(format!("spare {} {word}", self.name));
                }
                Heard::Failed(Some(window), why) if window == self.id => {
                    said.push(format!("failed {} {why}", self.name));
                }
                Heard::Failed(None, why) => {
                    return Err(format!("the render thread ended: {why}"));
                }
                Heard::Gone => return Err("the window server is gone".to_owned()),
                _ => {}
            }
        }
        Ok(said)
    }

    /// Reads the timeline for the frames that lines wait for. Returns the
    /// lines to say.
    pub fn presented(&mut self) -> Vec<String> {
        if self.watching.is_empty() {
            return Vec::new();
        }
        let records = self.frames.timeline(self.id);
        let name = &self.name;
        let (width, height) = self.pixels();
        let mut said = Vec::new();
        self.watching.retain(|watch| {
            let shows = |record: &&Record| {
                record.presented.is_some() && watch.after.is_none_or(|after| record.number > after)
            };
            let Some(record) = records.iter().find(shows) else { return true };
            said.push(match watch.says {
                Says::Shown => format!("shown {name} {width}x{height}"),
                Says::Color(rgb) => format!("color {name} {rgb:06x}"),
                Says::Reshown => format!("reshown {name} made {}", record.made),
            });
            false
        });
        said
    }

    /// What a test told the window on its socket. Returns the lines to
    /// say.
    pub fn told(&mut self, platform: &mut impl Platform, told: Told) -> Vec<String> {
        match told {
            Told::Color(rgb) => {
                self.color = rgb;
                // A color that never showed is not said.
                self.watching.retain(|watch| !matches!(watch.says, Says::Color(_)));
                let after = self.newest();
                self.watching.push(Watch { after, says: Says::Color(rgb) });
                if self.drawn.is_some() && !self.suspended {
                    self.hand_over(Vec::new(), None);
                }
                Vec::new()
            }
            // The window of this mode copies nothing.
            Told::Secret => Vec::new(),
            Told::Timeline => self.timeline(),
            Told::Quit => {
                let mut said = self.timeline();
                said.extend(self.close(platform));
                said
            }
        }
    }

    /// The lines that say the window's timeline.
    fn timeline(&self) -> Vec<String> {
        timeline_lines(&self.name, &self.frames.timeline(self.id))
    }

    /// Closes the window. Returns the line that says so.
    fn close(&mut self, platform: &mut impl Platform) -> Vec<String> {
        self.frames.closed(self.id);
        platform.close(self.id);
        self.over = true;
        vec![format!("closed {}", self.name)]
    }
}

/// Opens the window `name` and runs until it closes.
///
/// # Errors
///
/// What kept the window from opening or from going on, in words for the
/// test's author.
pub fn run(name: &str) -> Result<(), String> {
    let mut listening = Listening::start(name)?;
    let mut platform = Wayland::connect().map_err(|why| format!("no window: {why}"))?;
    let mut waits = EventLoop::new().map_err(|why| format!("the event loop: {why}"))?;
    let waker = waits.waker();
    let mut window = FramesWindow::open(&mut platform, name, move || waker.wake())?;
    while !window.over() {
        let timer = window.waiting().then(|| waits.at(Instant::now() + POLL));
        let waited = listening.wait(&mut waits, &mut platform);
        if let Some(timer) = timer {
            waits.cancel(timer);
        }
        waited.map_err(|why| why.to_string())?;
        let mut said = Vec::new();
        for event in platform.events() {
            said.extend(window.heard(&mut platform, &event));
        }
        said.extend(window.render_heard()?);
        said.extend(window.presented());
        for told in listening.told() {
            said.extend(window.told(&mut platform, told));
        }
        for line in said {
            println!("{line}");
        }
    }
    // The render thread ends first. A thread reads the connection only
    // once every other thread that prepared to read has read too, and the
    // prepare below holds its read until the program ends: a render
    // thread still reading would wait for it, and the join for that.
    drop(window);
    // The requests that close the window, and the render thread's last,
    // are sent before the program ends. Nothing is read: the window
    // server is told, and that is all.
    match platform.prepare() {
        Ok(_) | Err(PlatformError::Gone) => Ok(()),
        Err(why) => Err(why.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use dukui_platform::Headless;

    use super::*;

    #[test]
    fn a_name_has_a_color_of_its_own_and_always_the_same() {
        let colors: Vec<u32> = (0..10).map(|number| color_of(&format!("f{number}"))).collect();
        for (at, color) in colors.iter().enumerate() {
            assert!(*color <= 0xff_ffff);
            assert_eq!(*color, color_of(&format!("f{at}")));
            assert!(!colors[..at].contains(color), "f{at}");
        }
    }

    #[test]
    fn the_layer_rests_a_margin_from_each_side() {
        assert_eq!(rest(false, 160), 8.0);
        assert_eq!(rest(true, 160), 136.0);
        assert_eq!(rest(true, 160 * 2), 296.0);
    }

    #[test]
    fn a_window_too_narrow_for_the_margins_rests_at_the_left() {
        assert_eq!(rest(true, 20), 8.0);
    }

    #[test]
    fn a_timeline_is_kept_from_30_frames_and_counts_those_that_showed_late() {
        let late = Record { predicted: 10, presented: Some(10 + 16_666_667), ..Record::default() };
        let on_time = Record { predicted: 10, presented: Some(10), ..Record::default() };
        let mut records = vec![on_time; 28];
        records.push(late);
        assert_eq!(
            timeline_lines("f0", &records),
            ["timeline f0 frames 29 missed 1", "timeline f0 short"]
        );
        records.push(late);
        assert_eq!(
            timeline_lines("f0", &records),
            ["timeline f0 frames 30 missed 2", "timeline f0 kept"]
        );
    }

    /// A window `one` on a platform with no screen.
    fn opened() -> (Headless, FramesWindow) {
        let mut platform = Headless::with_scale(1.0);
        let window = FramesWindow::open(&mut platform, "one", || {}).unwrap();
        (platform, window)
    }

    /// Has the window hear what the platform told it.
    fn hear(platform: &mut Headless, window: &mut FramesWindow) -> Vec<String> {
        let mut said = Vec::new();
        for event in platform.events() {
            said.extend(window.heard(platform, &event));
        }
        said
    }

    /// Lets the screen refresh, and has the window read its timeline,
    /// until it has said a line that starts with `start` or five seconds have passed.
    fn until_said(platform: &mut Headless, window: &mut FramesWindow, start: &str) -> Vec<String> {
        let mut said = Vec::new();
        for _ in 0..5_000 {
            platform.tick(Duration::from_nanos(sysapi::time::monotonic_ns()));
            // The screen with no connection cannot wake the render thread
            // to tell it a frame showed, as a window server's does; a frame
            // handed over does.
            if window.drawn.is_some() && !window.suspended {
                window.hand_over(Vec::new(), None);
            }
            said.extend(hear(platform, window));
            said.extend(window.render_heard().unwrap());
            said.extend(window.presented());
            if said.iter().any(|line| line.starts_with(start)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        said
    }

    #[test]
    fn the_first_frame_is_said_once_it_showed_with_its_size_in_pixels() {
        let (mut platform, mut window) = opened();
        let said = until_said(&mut platform, &mut window, "shown");
        assert_eq!(said, ["shown one 160x100"]);
        assert!(!window.waiting());
    }

    /// A configure of the window `id` that keeps its size and says whether
    /// it is `suspended`.
    fn configure(id: WindowId, suspended: bool) -> Event {
        Event::Configure {
            window: id,
            size: None,
            state: WindowState { suspended, ..WindowState::default() },
            scale: 1.0,
            serial: None,
        }
    }

    #[test]
    fn a_window_that_is_hidden_hinted_and_shown_again_says_so_and_what_its_first_frame_made() {
        let (mut platform, mut window) = opened();
        until_said(&mut platform, &mut window, "shown");
        let id = window.id;
        let hidden = window.heard(&mut platform, &configure(id, true));
        assert_eq!(hidden, ["hidden one"]);
        let again = window.heard(&mut platform, &configure(id, true));
        assert!(again.is_empty(), "a window already hidden is not said hidden again");
        let hinted = window.heard(&mut platform, &Event::AboutToShow(id));
        assert_eq!(hinted, ["hinted one"]);
        let visible = window.heard(&mut platform, &configure(id, false));
        assert_eq!(visible, ["visible one"]);
        let said = until_said(&mut platform, &mut window, "reshown");
        let reshown: Vec<&String> =
            said.iter().filter(|line| line.starts_with("reshown")).collect();
        assert_eq!(reshown.len(), 1, "{said:?}");
        assert!(reshown[0].starts_with("reshown one made "), "{said:?}");
    }

    #[test]
    fn a_window_first_configured_hidden_sets_its_layer_when_it_shows() {
        let mut platform = Headless::with_scale(1.0);
        let mut window = FramesWindow::open(&mut platform, "one", || {}).unwrap();
        let id = window.id;
        assert_eq!(window.heard(&mut platform, &configure(id, true)), ["hidden one"]);
        assert_eq!(window.drawn, None, "a hidden window draws nothing");
        assert_eq!(window.heard(&mut platform, &configure(id, false)), ["visible one"]);
        assert_eq!(window.drawn, Some((SIZE, 1.0)));
        let said = until_said(&mut platform, &mut window, "shown");
        assert!(said.iter().any(|line| line == "shown one 160x100"), "{said:?}");
    }

    #[test]
    fn a_show_that_is_canceled_is_said_by_name() {
        let (mut platform, mut window) = opened();
        let id = window.id;
        let canceled = window.heard(&mut platform, &Event::ShowCanceled(id));
        assert_eq!(canceled, ["canceled one"]);
        let other = WindowId(id.0 + 7);
        assert!(window.heard(&mut platform, &Event::ShowCanceled(other)).is_empty());
    }

    #[test]
    fn quit_says_the_timeline_and_closes_the_window() {
        let (mut platform, mut window) = opened();
        until_said(&mut platform, &mut window, "shown");
        let said = window.told(&mut platform, Told::Quit);
        assert!(said[0].starts_with("timeline one frames "), "{said:?}");
        assert!(said[1] == "timeline one kept" || said[1] == "timeline one short");
        assert_eq!(said[2], "closed one");
        assert!(window.over());
    }
}
