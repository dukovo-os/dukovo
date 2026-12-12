// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window on the window server: its xdg-shell objects, the scale it
//! is drawn at, and the frames it sends.
//!
//! A frame is drawn in pixels at the window's scale and shown at the
//! window's size in points: the viewport's destination says how large,
//! and the buffer has `round(points * scale)` pixels on each side, as
//! `wp_fractional_scale_v1` has it. A window server with no viewport
//! shows a buffer as large as it is, so the scale stays 1.

use std::io;

use wayland_client::backend::Backend;
use wayland_client::protocol::{wl_buffer, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1;
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback;
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};
use window_protocols::client::FrameClock;

use super::Told;
use super::buffers::Buffers;
use crate::{
    CursorShape, Event, Frame, PlatformError, Rect, Size, WindowId, WindowOptions, WindowState,
};

/// The scale of a window that was told none, as a number of 120ths:
/// `wp_fractional_scale_v1` tells the scale in them.
const UNSCALED: u32 = 120;

/// What `CLOCK_MONOTONIC` is called in `wp_presentation.clock_id`.
const MONOTONIC: u32 = 1;

/// What the toplevel says of the window beside what its surface does.
type Wish = (Option<Size>, WindowState);

/// A window.
#[derive(Debug)]
pub(super) struct Window {
    surface: wl_surface::WlSurface,
    role: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    viewport: Option<wp_viewport::WpViewport>,
    fraction: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    /// What the window server said of the frames' timing, and how many
    /// of its batches were taken as events.
    pub(super) clock: Option<FrameClock>,
    pub(super) timed: u32,
    buffers: Buffers,
    /// The buffer of one color the window shows, if it does.
    single: Option<wl_buffer::WlBuffer>,
    /// What the toplevel said since the surface last configured.
    wish: Wish,
    /// What the last event configured, once there was one.
    configured: Option<Wish>,
    /// The scale the window server prefers, in 120ths.
    scale_120: u32,
    /// What the pointer is while it is over the window.
    pub(super) cursor: CursorShape,
    /// A frame was refused for want of a buffer, so a release is told.
    waiting: bool,
}

impl Window {
    /// Pixels to a point.
    fn scale(&self) -> f64 {
        f64::from(self.scale_120) / f64::from(UNSCALED)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // A connection that is gone ends every object with it, so a
        // request that finds it gone says nothing more.
        if let Some(clock) = self.clock.take() {
            let _ = clock.stop();
        }
        if let Some(fraction) = self.fraction.take() {
            fraction.destroy();
        }
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        if let Some(single) = self.single.take() {
            single.destroy();
        }
        self.toplevel.destroy();
        self.role.destroy();
        self.surface.destroy();
    }
}

/// The number of points a side of `pixels` has at `scale`: the one
/// [`Size::pixels`] makes `pixels` of.
pub(super) fn points_of(pixels: u32, scale: f64) -> u32 {
    (f64::from(pixels) / scale).round() as u32
}

/// A side of a viewport's destination for a side of `pixels` at `scale`.
/// The protocol takes no destination below 1, which a 1-pixel frame at a
/// scale of 3 or more would round to.
fn destination_side(pixels: u32, scale: f64) -> i32 {
    signed(points_of(pixels, scale)).max(1)
}

/// The color a frame is all of, as its pixel, if it is of one.
fn one_color(pixels: &[u32]) -> Option<u32> {
    let (first, rest) = pixels.split_first()?;
    rest.iter().all(|pixel| pixel == first).then_some(*first)
}

/// What the states of an `xdg_toplevel.configure` say.
fn state_of(states: &[u8]) -> WindowState {
    let mut state = WindowState::default();
    for chunk in states.as_chunks::<4>().0 {
        match xdg_toplevel::State::try_from(u32::from_ne_bytes(*chunk)) {
            Ok(xdg_toplevel::State::Activated) => state.active = true,
            Ok(xdg_toplevel::State::Maximized) => state.maximized = true,
            Ok(xdg_toplevel::State::Fullscreen) => state.fullscreen = true,
            Ok(xdg_toplevel::State::Suspended) => state.suspended = true,
            Ok(
                xdg_toplevel::State::TiledLeft
                | xdg_toplevel::State::TiledRight
                | xdg_toplevel::State::TiledTop
                | xdg_toplevel::State::TiledBottom,
            ) => state.tiled = true,
            _ => {}
        }
    }
    state
}

/// A length as the protocol's signed integer: one beyond it is the
/// largest.
fn signed(length: u32) -> i32 {
    i32::try_from(length).unwrap_or(i32::MAX)
}

fn refused(why: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why.to_owned()))
}

impl Told {
    /// Makes the window `id` as `options` ask, and asks for its first
    /// configure.
    pub(super) fn open_window(
        &mut self,
        id: WindowId,
        options: &WindowOptions,
        handle: &QueueHandle<Told>,
        backend: &Backend,
    ) -> Result<(), PlatformError> {
        let (compositor, shell, _) = self.windowing()?;
        let surface = compositor.create_surface(handle, id);
        let role = shell.get_xdg_surface(&surface, handle, id);
        let toplevel = role.get_toplevel(handle, id);
        toplevel.set_app_id(options.app_id.clone());
        toplevel.set_title(options.title.clone());
        if let Some(least) = options.min_size {
            toplevel.set_min_size(signed(least.width), signed(least.height));
        }
        // Without a viewport a buffer shows as large as it is, so the
        // window is drawn at scale 1 and asks for no other.
        let viewport = self.viewporter.as_ref().map(|all| all.get_viewport(&surface, handle, ()));
        let fraction = self.fractions.as_ref().filter(|_| viewport.is_some());
        let fraction = fraction.map(|all| all.get_fractional_scale(&surface, handle, id));
        // A connection that is gone is found when it is read: a clock
        // that could not be asked for is not a failure of its own.
        let clock = self.registry.as_ref().zip(self.frame_clocks).and_then(|(registry, global)| {
            FrameClock::of(backend, &registry.id(), global, &surface.id()).ok()
        });
        // A commit with no buffer asks for the first configure.
        surface.commit();
        let window = Window {
            surface,
            role,
            toplevel,
            viewport,
            fraction,
            clock,
            timed: 0,
            buffers: Buffers::default(),
            single: None,
            wish: (None, WindowState::default()),
            configured: None,
            scale_120: UNSCALED,
            cursor: CursorShape::default(),
            waiting: false,
        };
        self.windows.insert(id, window);
        Ok(())
    }

    /// Gives the window `id` the title `title`.
    pub(super) fn retitle(&self, id: WindowId, title: &str) -> Result<(), PlatformError> {
        let window = self.windows.get(&id).ok_or(PlatformError::NoWindow(id))?;
        window.toplevel.set_title(title.to_owned());
        Ok(())
    }

    /// Has the pointer show `shape` while it is over the window `id`.
    pub(super) fn reshape(
        &mut self,
        id: WindowId,
        shape: CursorShape,
    ) -> Result<(), PlatformError> {
        let window = self.windows.get_mut(&id).ok_or(PlatformError::NoWindow(id))?;
        window.cursor = shape;
        if self.pointer.over == Some(id) {
            self.show_cursor();
        }
        Ok(())
    }

    /// Sends `frame` as the next of the window `id`. Returns whether it
    /// went: not while the window server reads both buffers.
    pub(super) fn present_frame(
        &mut self,
        id: WindowId,
        frame: &Frame<'_>,
        handle: &QueueHandle<Told>,
    ) -> Result<bool, PlatformError> {
        let shm = self.shm.as_ref().ok_or(PlatformError::Lacks("wl_shm"))?;
        let window = self.windows.get_mut(&id).ok_or(PlatformError::NoWindow(id))?;
        let (width, height) = (frame.width, frame.height);
        let whole = (width as usize).checked_mul(height as usize);
        if width == 0 || height == 0 || whole != Some(frame.pixels.len()) {
            return Err(refused("the frame's pixels are not as many as its size says"));
        }
        if window.configured.is_none() {
            return Err(refused("the window has no size yet: it was not configured"));
        }
        let color = one_color(frame.pixels);
        let single = self.single_pixels.as_ref().zip(window.viewport.as_ref()).zip(color);
        let attached = if let Some(((colors, _), pixel)) = single {
            let [alpha, red, green, blue] =
                pixel.to_be_bytes().map(|part| u32::from(part) * 0x0101_0101);
            let buffer = colors.create_u32_rgba_buffer(red, green, blue, alpha, handle, ());
            window.buffers.sent_elsewhere();
            Some((buffer, true))
        } else {
            let filled =
                window.buffers.fill(shm, id, handle, (width, height), frame.pixels, frame.damage);
            filled.map_err(PlatformError::Io)?.cloned().map(|buffer| (buffer, false))
        };
        let Some((buffer, one_pixel)) = attached else {
            window.waiting = true;
            return Ok(false);
        };
        if let Some(viewport) = &window.viewport {
            let scale = window.scale();
            viewport
                .set_destination(destination_side(width, scale), destination_side(height, scale));
        }
        window.surface.attach(Some(&buffer), 0, 0);
        if one_pixel {
            window.surface.damage_buffer(0, 0, 1, 1);
        } else {
            damage_surface(&window.surface, frame);
        }
        self.feedback_for(id, frame.number, handle);
        let window = self.windows.get_mut(&id).ok_or(PlatformError::NoWindow(id))?;
        window.surface.commit();
        if let Some(before) = window.single.take() {
            before.destroy();
        }
        if one_pixel {
            window.single = Some(buffer);
        }
        Ok(true)
    }

    /// Asks to be told when the frame `number` of the window `id` shows,
    /// for the commit that comes next. A window server whose times are
    /// not of the monotonic clock is not asked: they could not be told
    /// as that clock's.
    fn feedback_for(&self, id: WindowId, number: u64, handle: &QueueHandle<Told>) {
        let Some(presentation) = &self.presentation else { return };
        if self.presentation_clock.is_some_and(|clock| clock != MONOTONIC) {
            return;
        }
        if let Some(window) = self.windows.get(&id) {
            presentation.feedback(&window.surface, handle, (id, number));
        }
    }

    /// Makes the window `id` as the window server last said of it, and
    /// at a scale of `scale_120` 120ths, if that is a change.
    fn configured(&mut self, id: WindowId, scale_120: Option<u32>) {
        let Some(window) = self.windows.get_mut(&id) else { return };
        let scale_120 = scale_120.unwrap_or(window.scale_120);
        let (size, state) = window.wish;
        if window.configured == Some((size, state)) && window.scale_120 == scale_120 {
            return;
        }
        window.scale_120 = scale_120;
        window.configured = Some((size, state));
        let scale = window.scale();
        self.events.push_back(Event::Configure { window: id, size, state, scale });
    }
}

/// Tells the window server what of `frame` changed.
fn damage_surface(surface: &wl_surface::WlSurface, frame: &Frame<'_>) {
    if frame.damage.is_empty() {
        surface.damage_buffer(0, 0, signed(frame.width), signed(frame.height));
    }
    for Rect { x, y, width, height } in frame.damage {
        surface.damage_buffer(signed(*x), signed(*y), signed(*width), signed(*height));
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, WindowId> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let Some(shown) = told.windows.get_mut(window) else { return };
                let size = u32::try_from(width).ok().zip(u32::try_from(height).ok());
                let size = size.filter(|(width, height)| *width > 0 && *height > 0);
                shown.wish =
                    (size.map(|(width, height)| Size { width, height }), state_of(&states));
            }
            xdg_toplevel::Event::Close => told.events.push_back(Event::Close(*window)),
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, WindowId> for Told {
    fn event(
        told: &mut Told,
        surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            // The next commit carries the state the window is
            // configured to, so the app's next frame is drawn for it.
            surface.ack_configure(serial);
            told.configured(*window, None);
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, WindowId> for Told {
    fn event(
        told: &mut Told,
        _fraction: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        window: &WindowId,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let wp_fractional_scale_v1::Event::PreferredScale { scale } = event else { return };
        let Some(shown) = told.windows.get_mut(window) else { return };
        // The scale comes with the first configure, which the window
        // is not told of before it is whole; a later one is a
        // configure of its own.
        if shown.configured.is_none() {
            shown.scale_120 = scale.max(1);
        } else {
            told.configured(*window, Some(scale.max(1)));
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, (WindowId, usize)> for Told {
    fn event(
        told: &mut Told,
        _buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        (window, at): &(WindowId, usize),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_buffer::Event::Release = event
            && let Some(shown) = told.windows.get_mut(window)
        {
            shown.buffers.released(*at);
            if std::mem::take(&mut shown.waiting) {
                told.events.push_back(Event::Free(*window));
            }
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, (WindowId, u64)> for Told {
    fn event(
        told: &mut Told,
        _feedback: &wp_presentation_feedback::WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        (window, frame): &(WindowId, u64),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let (window, frame) = (*window, *frame);
        if !told.windows.contains_key(&window) {
            return;
        }
        match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                ..
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                let time = std::time::Duration::new(seconds, tv_nsec.min(999_999_999));
                let refresh =
                    (refresh != 0).then(|| std::time::Duration::from_nanos(refresh.into()));
                told.events.push_back(Event::Presented { window, frame, time, refresh });
            }
            wp_presentation_feedback::Event::Discarded => {
                told.events.push_back(Event::Discarded { window, frame });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_of_points_has_as_many_pixels_as_the_scale_rounds_to() {
        let pixels = |points, scale| Size { width: points, height: points }.pixels(scale).width;
        assert_eq!(pixels(800, 1.0), 800);
        assert_eq!(pixels(800, 1.25), 1000);
        assert_eq!(pixels(333, 1.25), 416);
        assert_eq!(pixels(333, 1.5), 500);
        assert_eq!(pixels(101, 2.5), 253);
        let window = Size { width: 640, height: 480 }.pixels(1.5);
        assert_eq!((window.width, window.height), (960, 720));
    }

    #[test]
    fn the_points_of_a_window_s_pixels_are_the_points_they_were_made_of() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            for points in 1..=2000 {
                let pixels = Size { width: points, height: 1 }.pixels(scale).width;
                assert_eq!(points_of(pixels, scale), points, "{points} at {scale}");
            }
        }
    }

    #[test]
    fn a_viewport_destination_is_never_below_one() {
        assert_eq!(destination_side(1, 3.0), 1);
        assert_eq!(destination_side(1, 2.5), 1);
        assert_eq!(destination_side(0, 1.0), 1);
        assert_eq!(destination_side(960, 1.5), 640);
        assert_eq!(destination_side(u32::MAX, 1.0), i32::MAX);
    }

    #[test]
    fn the_scale_is_told_in_120ths() {
        let scales = [(120, 1.0), (150, 1.25), (180, 1.5), (300, 2.5), (121, 121.0 / 120.0)];
        for (told, scale) in scales {
            assert_eq!(f64::from(told) / f64::from(UNSCALED), scale);
        }
    }

    #[test]
    fn a_frame_of_one_color_is_found_and_one_of_two_is_not() {
        assert_eq!(one_color(&[0xff10_2030; 64]), Some(0xff10_2030));
        assert_eq!(one_color(&[7]), Some(7));
        assert_eq!(one_color(&[]), None);
        let mut pixels = vec![0xff10_2030; 64];
        pixels[63] = 0xff10_2031;
        assert_eq!(one_color(&pixels), None);
    }

    #[test]
    fn the_states_of_a_configure_are_the_windows() {
        use xdg_toplevel::State;
        let states = |all: &[State]| -> Vec<u8> {
            all.iter().flat_map(|state| (*state as u32).to_ne_bytes()).collect()
        };
        assert_eq!(state_of(&[]), WindowState::default());
        let said = state_of(&states(&[State::Activated, State::Maximized, State::Resizing]));
        assert_eq!(said, WindowState { active: true, maximized: true, ..WindowState::default() });
        for edge in [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom] {
            assert!(state_of(&states(&[edge])).tiled);
        }
        let said = state_of(&states(&[State::Fullscreen, State::Suspended]));
        assert_eq!(
            said,
            WindowState { fullscreen: true, suspended: true, ..WindowState::default() }
        );
        // A state of a later version is left alone.
        assert_eq!(state_of(&99_u32.to_ne_bytes()), WindowState::default());
    }
}
