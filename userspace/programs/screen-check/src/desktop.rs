// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program in the desktop: a window that fills one screen, shows
//! the steps of that screen's walk and takes its keys, for each screen
//! in turn.
//!
//! A picture is one pixel of the program's for each pixel of the
//! screen, whatever scale the screen has: the picture is as large as
//! the screen's mode, and a viewport (`wp_viewporter`) says it covers
//! the window. A window server without viewports gets a picture of the
//! window's size at the screen's whole scale.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use keymap::Keymap;
use sysapi::memory::MemoryFile;
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use window_protocols::client::{Accessible, Global};

use crate::page::{self, Screen, TITLE};
use crate::pictures::PIXEL;
use crate::walk::{Answer, Walk, Went};
use crate::{Named, Outcome, keys};

/// The name the window server knows the program's windows by.
const APP: &str = "screen-check";

/// A screen, as the window server tells of it.
#[derive(Debug)]
struct Output {
    /// The number of its global.
    global: u32,
    output: wl_output::WlOutput,
    name: String,
    /// The pixels of its mode across and down, before it is turned.
    mode: (u32, u32),
    /// Whether it stands turned on its side.
    on_its_side: bool,
    /// Its scale, as a whole number.
    scale: i32,
}

impl Output {
    /// The screen's pixels across and down, as a person looks at it.
    fn pixels(&self) -> (u32, u32) {
        as_seen(self.mode, self.on_its_side)
    }
}

/// The pixels across and down of a screen of the mode `mode`, as a
/// person looks at it: a screen on its side is as high as its mode is
/// wide.
fn as_seen((width, height): (u32, u32), on_its_side: bool) -> (u32, u32) {
    if on_its_side { (height, width) } else { (width, height) }
}

/// What the window server said that the walk acts on.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    /// The window is to be this large, in the desktop's points.
    Size(i32, i32),
    /// The window may show, once this is acknowledged.
    Configure(u32),
    /// A key went down.
    Key(u32),
    /// The pointer came over the window.
    Pointer(u32),
    /// The window is to close.
    Close,
}

/// What the window server told the program.
#[derive(Debug, Default)]
struct Told {
    registry: Option<wl_registry::WlRegistry>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    viewporter: Option<wp_viewporter::WpViewporter>,
    /// The global through which a program describes its windows.
    describes: Option<Global>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    outputs: Vec<Output>,
    heard: VecDeque<Heard>,
}

/// The size of a screen's picture, and how it is fitted to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fit {
    /// The picture's pixels across and down.
    pixels: (u32, u32),
    /// The size in points a viewport says the picture covers.
    covers: Option<(i32, i32)>,
    /// The scale the picture is said to be drawn at.
    scale: i32,
}

/// How the picture of a screen of `device` pixels and of whole scale
/// `scale` is fitted to a window of `points`, with a viewport or
/// without. `None` while neither size is known.
fn fit(device: (u32, u32), scale: i32, points: Option<(i32, i32)>, viewport: bool) -> Option<Fit> {
    let points = points.filter(|(width, height)| *width > 0 && *height > 0);
    let known = device.0 > 0 && device.1 > 0;
    match points {
        _ if known && viewport => Some(Fit { pixels: device, covers: points, scale: 1 }),
        Some((width, height)) => {
            let scale = scale.max(1);
            let pixels = (
                width.unsigned_abs() * scale.unsigned_abs(),
                height.unsigned_abs() * scale.unsigned_abs(),
            );
            Some(Fit { pixels, covers: None, scale })
        }
        None if known => Some(Fit { pixels: device, covers: None, scale: 1 }),
        None => None,
    }
}

/// A window that fills a screen.
#[derive(Debug)]
struct Window {
    surface: wl_surface::WlSurface,
    shell: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    viewport: Option<wp_viewport::WpViewport>,
    /// Through which the program says what the window shows.
    accessible: Option<Accessible>,
    /// The picture that shows, and the file its pixels are in.
    shown: Option<(wl_buffer::WlBuffer, File)>,
}

impl Window {
    /// Takes the window away.
    fn close(self) {
        if let Some(accessible) = self.accessible {
            // A window server that is gone has nothing to be told.
            let _ = accessible.stop();
        }
        if let Some(viewport) = self.viewport {
            viewport.destroy();
        }
        self.toplevel.destroy();
        self.shell.destroy();
        self.surface.destroy();
        if let Some((buffer, _)) = self.shown {
            buffer.destroy();
        }
    }
}

/// The program's connection to the window server.
#[derive(Debug)]
pub struct Desktop {
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
    layout: Keymap,
}

impl Desktop {
    /// Connects to the window server the environment names
    /// (WAYLAND_DISPLAY).
    ///
    /// # Errors
    ///
    /// When there is none, or it does not offer what a window takes.
    pub fn connect() -> Outcome<Desktop> {
        let connection = Connection::connect_to_env();
        Desktop::start(connection.map_err(|err| format!("no desktop: {err}"))?)
    }

    /// The program on the connection `stream` to a window server.
    ///
    /// # Errors
    ///
    /// When the window server does not offer what a window takes.
    pub fn on(stream: UnixStream) -> Outcome<Desktop> {
        Desktop::start(Connection::from_socket(stream).map_err(|err| err.to_string())?)
    }

    fn start(connection: Connection) -> Outcome<Desktop> {
        let mut queue = connection.new_event_queue();
        let registry = connection.display().get_registry(&queue.handle(), ());
        let mut told = Told { registry: Some(registry), ..Told::default() };
        // What is offered, and then what each thing offered says of
        // itself: a screen's mode and name, the seat's keyboard.
        for _ in 0..3 {
            queue.roundtrip(&mut told).map_err(|err| format!("the window server: {err}"))?;
        }
        let missing = [
            ("wl_compositor", told.compositor.is_none()),
            ("wl_shm", told.shm.is_none()),
            ("xdg_wm_base", told.shell.is_none()),
            ("wl_seat", told.seat.is_none()),
        ];
        if let Some((name, _)) = missing.iter().find(|(_, missing)| *missing) {
            return Err(format!("the window server offers no {name}"));
        }
        Ok(Desktop { connection, queue, told, layout: keys::layout() })
    }

    /// The screens' names and their pixels across and down, in the
    /// window server's order.
    pub fn screens(&self) -> Vec<Named> {
        self.told.outputs.iter().map(|output| (output.name.clone(), output.pixels())).collect()
    }

    /// Walks the person through the check of the screen `name`, which
    /// is the `place`th of `count`, and gives the screen as it was
    /// drawn on and how its check ended.
    ///
    /// # Errors
    ///
    /// When the screen is gone, its window cannot be shown, or the
    /// window server is gone.
    pub fn check(&mut self, name: &str, place: (usize, usize)) -> Outcome<(Screen, Answer)> {
        let Some(at) = self.told.outputs.iter().position(|output| output.name == name) else {
            return Err(format!("the screen {name} is gone"));
        };
        let mut window = self.open(at)?;
        // The screen as it is now: it may be unplugged while its
        // pictures show.
        let output = &self.told.outputs[at];
        let looked_at = (output.name.clone(), output.pixels(), output.scale);
        let checked = self.walk(&mut window, looked_at, place);
        window.close();
        // The window is gone before the next screen's is asked for.
        self.queue.roundtrip(&mut self.told).map_err(|err| format!("the window server: {err}"))?;
        self.told.heard.clear();
        checked
    }

    /// Asks for a window that fills the screen at `at` of the outputs.
    fn open(&mut self, at: usize) -> Outcome<Window> {
        let handle = self.queue.handle();
        let (Some(compositor), Some(shell)) = (&self.told.compositor, &self.told.shell) else {
            return Err("the window server offers no windows".into());
        };
        let surface = compositor.create_surface(&handle, ());
        let shell = shell.get_xdg_surface(&surface, &handle, ());
        let toplevel = shell.get_toplevel(&handle, ());
        toplevel.set_title(TITLE.to_owned());
        toplevel.set_app_id(APP.to_owned());
        toplevel.set_fullscreen(Some(&self.told.outputs[at].output));
        let viewport =
            self.told.viewporter.as_ref().map(|all| all.get_viewport(&surface, &handle, ()));
        let accessible = match (&self.told.registry, self.told.describes) {
            (Some(registry), Some(global)) => {
                let backend = self.connection.backend();
                Some(Accessible::of(&backend, &registry.id(), global, &toplevel.id())?)
            }
            _ => None,
        };
        // The window shows nothing until the window server says how
        // large it is.
        surface.commit();
        Ok(Window { surface, shell, toplevel, viewport, accessible, shown: None })
    }

    /// The walk in `window` through the check of the screen of the
    /// name, the pixels and the whole scale given, until it ends.
    fn walk(
        &mut self,
        window: &mut Window,
        (name, device, scale): (String, (u32, u32), i32),
        place: (usize, usize),
    ) -> Outcome<(Screen, Answer)> {
        let mut walk = Walk::new();
        let mut points = None;
        let mut screen: Option<Screen> = None;
        // What the last key did that the page shows under its words.
        let mut notice: Option<String> = None;
        // Whether the reader has the window's tree.
        let mut reader_has = false;
        loop {
            self.queue
                .blocking_dispatch(&mut self.told)
                .map_err(|err| format!("the window server: {err}"))?;
            let mut shows = false;
            let mut ended = None;
            // What a key did, which the reader says once.
            let mut also = None;
            while let Some(heard) = self.told.heard.pop_front() {
                match heard {
                    Heard::Size(width, height) => points = Some((width, height)),
                    Heard::Configure(serial) => {
                        window.shell.ack_configure(serial);
                        let has_viewport = window.viewport.is_some();
                        let fit = fit(device, scale, points, has_viewport)
                            .ok_or_else(|| format!("the screen {name} has no size"))?;
                        screen = Some(Screen { name: name.clone(), size: fit.pixels, place });
                        if let Some(viewport) = &window.viewport
                            && let Some((width, height)) = fit.covers
                        {
                            viewport.set_destination(width, height);
                        }
                        window.surface.set_buffer_scale(fit.scale);
                        shows = true;
                    }
                    Heard::Pointer(serial) => {
                        // No pointer lies over a picture.
                        if let Some(pointer) = &self.told.pointer {
                            pointer.set_cursor(serial, None, 0, 0);
                        }
                    }
                    Heard::Close => ended = Some(Answer::Left),
                    Heard::Key(code) => {
                        let Some(key) = keys::key(&self.layout, code) else { continue };
                        match walk.key(key) {
                            Went::Nowhere => {}
                            Went::Moved(said) => {
                                notice.clone_from(&said);
                                also = said;
                                shows = true;
                            }
                            Went::Ended(answer) => ended = Some(answer),
                        }
                    }
                }
                if ended.is_some() {
                    break;
                }
            }
            let Some(screen) = &screen else { continue };
            if let Some(answer) = ended {
                return Ok((screen.clone(), answer));
            }
            if shows {
                self.show(
                    window,
                    &page::pixels(walk.step(), screen, notice.as_deref()),
                    screen.size,
                )?;
            }
            let wanted = window.accessible.as_ref().is_some_and(Accessible::wants_tree);
            if wanted && (shows || !reader_has) {
                tell(window, &page::told(walk.step(), screen, also.as_deref()))?;
            }
            reader_has = wanted;
            self.connection.flush().map_err(|err| format!("the window server: {err}"))?;
        }
    }

    /// Shows `pixels`, a picture of `size` pixels, in `window`.
    fn show(&mut self, window: &mut Window, pixels: &[u8], (width, height): (u32, u32)) -> Outcome {
        let failed = |err: std::io::Error| format!("the picture: {err}");
        let too_large = || "the screen is larger than a picture can be".to_owned();
        let (wide, high) = (
            i32::try_from(width).map_err(|_| too_large())?,
            i32::try_from(height).map_err(|_| too_large())?,
        );
        let stride = wide.checked_mul(PIXEL as i32).ok_or_else(too_large)?;
        let bytes = i32::try_from(pixels.len()).map_err(|_| too_large())?;
        // The pixels are written, not mapped: the window server maps
        // the file, and this program needs them no more.
        let memory: OwnedFd = MemoryFile::new().and_then(MemoryFile::into_fd).map_err(failed)?;
        let mut file = File::from(memory);
        file.write_all(pixels).map_err(failed)?;
        let handle = self.queue.handle();
        let Some(shm) = &self.told.shm else {
            return Err("the window server offers no wl_shm".into());
        };
        let pool = shm.create_pool(file.as_fd(), bytes, &handle, ());
        let buffer =
            pool.create_buffer(0, wide, high, stride, wl_shm::Format::Xrgb8888, &handle, ());
        pool.destroy();
        window.surface.attach(Some(&buffer), 0, 0);
        window.surface.damage_buffer(0, 0, wide, high);
        window.surface.commit();
        // The picture before is let go once this one is asked for.
        if let Some((before, _)) = window.shown.replace((buffer, file)) {
            before.destroy();
        }
        Ok(())
    }
}

/// Sends `update` of the tree of `window` to the screen reader.
fn tell(window: &Window, update: &reading::tree::Update) -> Outcome {
    let Some(accessible) = &window.accessible else { return Ok(()) };
    let failed = |err: std::io::Error| format!("what the window shows, for the reader: {err}");
    let written = update.written();
    let memory: OwnedFd = MemoryFile::new().and_then(MemoryFile::into_fd).map_err(failed)?;
    let mut file = File::from(memory);
    file.write_all(&written).map_err(failed)?;
    let size =
        u32::try_from(written.len()).map_err(|_| "an update too large to send".to_owned())?;
    accessible.update(file.as_fd(), size)?;
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, ()> for Told {
    fn event(
        told: &mut Told,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        match event {
            wl_registry::Event::Global { name, interface, version } => match interface.as_str() {
                "wl_compositor" => {
                    told.compositor = Some(registry.bind(name, version.min(4), handle, ()));
                }
                "wl_shm" => told.shm = Some(registry.bind(name, 1, handle, ())),
                "xdg_wm_base" => told.shell = Some(registry.bind(name, version.min(2), handle, ())),
                "wl_seat" => told.seat = Some(registry.bind(name, version.min(5), handle, ())),
                "wp_viewporter" => told.viewporter = Some(registry.bind(name, 1, handle, ())),
                "dukovo_accessibility_manager_v1" => told.describes = Some((name, version)),
                "wl_output" => {
                    let output = registry.bind(name, version.min(4), handle, name);
                    // A screen whose name the window server does not
                    // tell is known by its number.
                    let unnamed = format!("screen-{}", told.outputs.len() + 1);
                    told.outputs.push(Output {
                        global: name,
                        output,
                        name: unnamed,
                        mode: (0, 0),
                        on_its_side: false,
                        scale: 1,
                    });
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                told.outputs.retain(|output| output.global != name);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for Told {
    fn event(
        told: &mut Told,
        _output: &wl_output::WlOutput,
        event: wl_output::Event,
        global: &u32,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let Some(output) = told.outputs.iter_mut().find(|output| output.global == *global) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { transform: WEnum::Value(transform), .. } => {
                use wl_output::Transform;
                output.on_its_side = matches!(
                    transform,
                    Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
                );
            }
            wl_output::Event::Scale { factor } => output.scale = factor,
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. }
                if flags.contains(wl_output::Mode::Current) =>
            {
                output.mode = (width.unsigned_abs(), height.unsigned_abs());
            }
            // A result's line is words with blanks between them.
            wl_output::Event::Name { name } => {
                output.name = name.split_whitespace().collect::<Vec<&str>>().join("-");
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Told {
    fn event(
        told: &mut Told,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        (): &(),
        _connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else {
            return;
        };
        if has.contains(wl_seat::Capability::Keyboard) && told.keyboard.is_none() {
            told.keyboard = Some(seat.get_keyboard(handle, ()));
        }
        if has.contains(wl_seat::Capability::Pointer) && told.pointer.is_none() {
            told.pointer = Some(seat.get_pointer(handle, ()));
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Told {
    fn event(
        told: &mut Told,
        _keyboard: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // The layout's file is closed as the event is let go: the
        // letters are read from the system's setting (`keys::layout`).
        if let wl_keyboard::Event::Key { key, state: WEnum::Value(state), .. } = event
            && state == wl_keyboard::KeyState::Pressed
        {
            told.heard.push_back(Heard::Key(key));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Told {
    fn event(
        told: &mut Told,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let wl_pointer::Event::Enter { serial, .. } = event {
            told.heard.push_back(Heard::Pointer(serial));
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Told {
    fn event(
        _told: &mut Told,
        shell: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Told {
    fn event(
        told: &mut Told,
        _shell: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            told.heard.push_back(Heard::Configure(serial));
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Told {
    fn event(
        told: &mut Told,
        _toplevel: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                told.heard.push_back(Heard::Size(width, height));
            }
            xdg_toplevel::Event::Close => told.heard.push_back(Heard::Close),
            _ => {}
        }
    }
}

delegate_noop!(Told: wl_compositor::WlCompositor);
delegate_noop!(Told: ignore wl_shm::WlShm);
delegate_noop!(Told: wl_shm_pool::WlShmPool);
delegate_noop!(Told: ignore wl_buffer::WlBuffer);
delegate_noop!(Told: ignore wl_surface::WlSurface);
delegate_noop!(Told: wp_viewporter::WpViewporter);
delegate_noop!(Told: wp_viewport::WpViewport);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_the_screen_s_pixels_under_a_viewport() {
        // A screen at one and a half: 1920 by 1080 pixels are 1280 by
        // 720 points.
        let fitted = fit((1920, 1080), 2, Some((1280, 720)), true);
        assert_eq!(fitted, Some(Fit { pixels: (1920, 1080), covers: Some((1280, 720)), scale: 1 }));
        // Before the window server says the window's size, the picture
        // covers what it is given.
        let unsized_yet = fit((1920, 1080), 1, Some((0, 0)), true);
        assert_eq!(unsized_yet, Some(Fit { pixels: (1920, 1080), covers: None, scale: 1 }));
    }

    #[test]
    fn without_a_viewport_a_picture_is_the_window_at_the_whole_scale() {
        let fitted = fit((3840, 2160), 2, Some((1920, 1080)), false);
        assert_eq!(fitted, Some(Fit { pixels: (3840, 2160), covers: None, scale: 2 }));
        let plain = fit((0, 0), 0, Some((800, 600)), false);
        assert_eq!(plain, Some(Fit { pixels: (800, 600), covers: None, scale: 1 }));
        assert_eq!(fit((1024, 768), 1, None, false).map(|fit| fit.pixels), Some((1024, 768)));
    }

    #[test]
    fn a_screen_of_no_known_size_has_no_picture() {
        assert_eq!(fit((0, 0), 1, None, true), None);
        assert_eq!(fit((0, 1080), 1, Some((0, 0)), false), None);
    }

    #[test]
    fn a_screen_on_its_side_is_as_a_person_looks_at_it() {
        assert_eq!(as_seen((1920, 1080), false), (1920, 1080));
        assert_eq!(as_seen((1920, 1080), true), (1080, 1920));
    }
}
