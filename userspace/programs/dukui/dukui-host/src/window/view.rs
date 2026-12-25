// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as the system has it: its size, whether it is seen, and its
//! picture.

use std::rc::Rc;
use std::time::Instant;

use dukui_platform::{Limits, Size};
use softbuffer::SoftBufferError;
use window_frame::Zoom;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::window::{Icon, Window};

use super::canvas::Canvas;
use super::error::{ShowError, said};
use super::pace::{Pace, refresh_of};
use super::pointer::icon_of;
use super::sight::Sight;
use super::size::Asked;
use super::typing::Wanted;
use super::{Show, System, size};
use crate::desk::{Cursor, Desk, Dress, Input, Room};
use crate::icon::Kit;
use crate::paint::Painter;

/// The window, and what it shows.
pub(super) struct View {
    pub window: Rc<Window>,
    desk: Desk,
    canvas: Canvas,
    painter: Painter,
    dress: Dress,
    zoom: Zoom,
    asked: Asked,
    /// The largest room the app was told of.
    most: Option<Size>,
    sight: Sight,
    focused: bool,
    /// The system says when to paint ([`super::pace`]), and was asked to.
    paced: bool,
    asked_to_paint: bool,
    /// The system shows what is new of a window that grew before it is
    /// painted.
    bare: bool,
    pace: Pace,
    /// The window lost what it showed.
    lost: bool,
}

/// Makes the window. It shows once it is told to: AccessKit wants to hear
/// of it before.
pub(super) fn window(event_loop: &ActiveEventLoop, show: &Show) -> Result<Window, ShowError> {
    let size = size::window(show.dress, show.size, Zoom::ONE, None);
    let attributes = Window::default_attributes()
        .with_title(show.id.as_str())
        .with_visible(false)
        .with_window_icon(show.kit.icon.as_ref().and_then(icon))
        .with_inner_size(LogicalSize::new(size.width, size.height));
    #[cfg(target_os = "linux")]
    let attributes = {
        // Wayland's ID and X11's class are one attribute.
        use winit::platform::wayland::WindowAttributesExtWayland;
        attributes.with_name(show.id.as_str(), show.id.as_str())
    };
    #[cfg(windows)]
    let attributes = {
        // The window's icon is its title bar's alone there.
        use winit::platform::windows::WindowAttributesExtWindows;
        let icon = attributes.window_icon.clone();
        attributes.with_taskbar_icon(icon)
    };
    event_loop.create_window(attributes).map_err(|error| ShowError::Window(said(&error)))
}

/// The app's icon as a system's task bar and its list of windows show it.
fn icon(icon: &crate::Icon) -> Option<Icon> {
    /// Its side in pixels, from which the system makes others.
    const SIDE: u32 = 64;
    Icon::from_rgba(icon.drawn(SIDE)?, SIDE, SIDE).ok()
}

impl View {
    pub fn new(
        event_loop: &ActiveEventLoop,
        window: Window,
        desk: Desk,
        dress: Dress,
        kit: &Kit,
    ) -> Result<View, ShowError> {
        let window = Rc::new(window);
        let canvas =
            canvas(event_loop, &window).map_err(|error| ShowError::Window(said(&error)))?;
        let painter = Painter::new(&desk, kit);
        let mut view = View {
            window,
            desk,
            canvas,
            painter,
            dress,
            zoom: Zoom::ONE,
            asked: Asked::default(),
            most: None,
            sight: Sight::new(),
            focused: false,
            paced: wayland(event_loop) || System::HERE == System::Windows,
            asked_to_paint: false,
            bare: !wayland(event_loop),
            pace: Pace::new(),
            lost: true,
        };
        // It has the keyboard once the system says so.
        view.desk.input(Input::Focus(false));
        view.limit();
        view.sized();
        view.screen();
        Ok(view)
    }

    /// The window's size in pixels, and how many are a point.
    pub fn picture(&self) -> ((u32, u32), f64) {
        (self.window.inner_size().into(), self.zoom.number())
    }

    /// The window is another size, or its pixels are.
    pub fn sized(&mut self) {
        let size = self.window.inner_size();
        // Windows gives a minimized window no size.
        self.sight.minimized = size.width == 0 || size.height == 0;
        self.tell_seen();
        if self.sight.minimized {
            return;
        }
        self.cover();
        let scale = self.window.scale_factor();
        let zoom = Zoom::nearest(scale);
        if zoom != self.zoom {
            self.zoom = zoom;
            self.limit();
        }
        self.desk.input(Input::Room(Room { width: size.width, height: size.height, scale }));
        self.expose();
    }

    /// The screen the window is on, or will be: Wayland says so only once it
    /// shows.
    fn monitor(&self) -> Option<MonitorHandle> {
        self.window.current_monitor().or_else(|| self.window.available_monitors().next())
    }

    /// It may be on another screen now, which has place for more or less, and
    /// shows more or fewer pictures a second.
    pub fn screen(&mut self) {
        let monitor = self.monitor();
        let most = size::most(self.dress, self.zoom, monitor.as_ref().map(MonitorHandle::size));
        if self.most.replace(most) != Some(most) {
            self.desk.input(Input::Most(most));
        }
        let rate = monitor.and_then(|monitor| monitor.refresh_rate_millihertz());
        if let Some(refresh) = refresh_of(rate).filter(|refresh| *refresh != self.pace.refresh) {
            self.pace.refresh = refresh;
            self.desk.input(Input::Refresh(refresh));
        }
    }

    /// The app's first window asks for `size` within `limits`, and all of its
    /// windows for `room`.
    pub fn adopt(&mut self, size: Size, room: Size, limits: Limits) {
        let (now, scale) = (self.window.inner_size(), self.window.scale_factor());
        let (room, limited) = self.asked.ask((size, room), limits, now.to_logical(scale));
        if limited {
            self.limit();
        }
        let Some(room) = room else { return };
        if self.window.is_maximized() || self.window.fullscreen().is_some() {
            return;
        }
        let monitor = self.monitor();
        let screen = monitor.as_ref().map(MonitorHandle::size);
        let wanted = size::window(self.dress, room, self.zoom, screen);
        self.asked.give(wanted.to_logical(scale), now.to_logical(scale));
        // Before it shows, the system says where it goes.
        if self.sight.open
            && let (Some(monitor), Ok(at)) = (monitor, self.window.outer_position())
        {
            let outer = self.window.outer_size();
            let frame = |outer: u32, inner: u32| outer.saturating_sub(inner);
            let whole = PhysicalSize::new(
                wanted.width + frame(outer.width, now.width),
                wanted.height + frame(outer.height, now.height),
            );
            if let Some(to) = size::moved(at, whole, (monitor.position(), monitor.size())) {
                self.window.set_outer_position(to);
            }
        }
        // A size that is there at once is told by no event.
        if self.window.request_inner_size(wanted).is_some() {
            self.sized();
        }
    }

    fn limit(&self) {
        let (least, most) = size::limits(self.dress, self.asked.limits, self.zoom);
        self.window.set_min_inner_size(Some(least));
        self.window.set_max_inner_size(most);
    }

    /// Shows the window, or hides it while the app has none.
    pub fn open(&mut self, open: bool) {
        if open != self.sight.open {
            self.sight.open = open;
            if open {
                // The first wallpaper takes a moment, in which the window
                // would show nothing.
                self.painter.paint();
            }
            self.window.set_visible(open);
            self.tell_seen();
            if open {
                self.expose();
            }
        }
    }

    /// Takes the window off the screen: Windows leaves one there whose loop
    /// ended for as long as the program runs.
    pub fn close(self) {
        self.window.set_visible(false);
    }

    /// The window has the title, and marks changes not saved as the
    /// system's windows do.
    pub fn name(&self, title: &str, edited: bool) {
        let mac = System::HERE == System::Mac;
        self.window.set_title(&size::title(title, edited && !mac));
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::WindowExtMacOS;
            self.window.set_document_edited(edited);
        }
    }

    pub fn point(&self, cursor: Cursor) {
        let icon = icon_of(cursor);
        self.window.set_cursor_visible(icon.is_some());
        if let Some(icon) = icon {
            self.window.set_cursor(icon);
        }
    }

    /// Tells the system's input method what is wanted of it.
    pub fn type_as(&self, wanted: Wanted) {
        if let Some(purpose) = wanted.purpose {
            self.window.set_ime_purpose(purpose);
        }
        if let Some(on) = wanted.on {
            self.window.set_ime_allowed(on);
        }
        if let Some(caret) = wanted.caret {
            self.window.set_ime_cursor_area(
                PhysicalPosition::new(caret.x, caret.y),
                PhysicalSize::new(caret.width, caret.height),
            );
        }
    }

    // Whether the app is seen.

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        self.look_whether_minimized();
    }

    pub fn set_covered(&mut self, covered: bool) {
        self.sight.covered = covered;
        self.look_whether_minimized();
    }

    /// X11 says nothing of a window that is minimized or back, so it is
    /// asked at each event that goes with that.
    fn look_whether_minimized(&mut self) {
        if let Some(minimized) = self.window.is_minimized() {
            self.sight.minimized = minimized;
        }
        self.tell_seen();
    }

    fn tell_seen(&mut self) {
        if let Some(seen) = self.sight.news() {
            self.desk.input(Input::Seen(seen));
        }
    }

    // The picture.

    /// The picture is another: it is painted when the screen can show it.
    pub fn changed(&mut self) {
        if !self.sight.open {
            return;
        }
        if self.paced {
            self.asked_to_paint = true;
            self.window.request_redraw();
        } else {
            self.pace.ask();
        }
    }

    /// Lays the last picture over a window that grew: a wallpaper of the new
    /// size takes a moment, in which the system would show white.
    fn cover(&mut self) {
        let last = self.painter.again();
        if self.bare && self.sight.open && last.width > 0 {
            // The new picture follows, and says it if the canvas is gone.
            let _ = self.canvas.show(&last);
        }
    }

    /// The window shows nothing of its last picture.
    fn expose(&mut self) {
        self.lost = true;
        self.changed();
    }

    /// The system has the window painted. One that did not ask lost what it
    /// showed.
    pub fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<(), ShowError> {
        if !std::mem::take(&mut self.asked_to_paint) {
            self.lost = true;
        }
        if self.sight.minimized {
            self.look_whether_minimized();
        }
        self.paint(event_loop)
    }

    /// When the window is to be painted next, where the system does not
    /// say: a time that has passed is now.
    pub fn next(&self) -> Option<Option<Instant>> {
        self.pace.next()
    }

    pub fn paint(&mut self, event_loop: &ActiveEventLoop) -> Result<(), ShowError> {
        if !self.sight.open {
            return Ok(());
        }
        self.pace.painted(Instant::now());
        if !self.focused && !self.sight.minimized {
            self.look_whether_minimized();
        }
        let changed = self.painter.paint().map(|picture| picture.changed);
        if changed.is_none() && !self.lost {
            return Ok(());
        }
        let mut picture = self.painter.again();
        if let Some(changed) = changed.filter(|_| !self.lost) {
            picture.changed = changed;
        }
        if self.canvas.show(&picture).is_err() {
            // What the system showed the window from may be gone, as after
            // a change of its graphics card.
            let again = canvas(event_loop, &self.window).and_then(|canvas| {
                self.canvas = canvas;
                self.canvas.show(&self.painter.again())
            });
            again.map_err(|error| ShowError::Lost(said(&error)))?;
        }
        self.lost = false;
        Ok(())
    }
}

fn canvas(event_loop: &ActiveEventLoop, window: &Rc<Window>) -> Result<Canvas, SoftBufferError> {
    Canvas::new(event_loop.owned_display_handle(), Rc::clone(window))
}

/// Whether the window is one of Wayland's.
fn wayland(event_loop: &ActiveEventLoop) -> bool {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        event_loop.is_wayland()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = event_loop;
        false
    }
}
