// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The presenter on windowd: a window's buffers, its commits, and what
//! windowd says of them, on an event queue of the render thread's own
//! (section 35.3 of the design).
//!
//! The UI thread makes a window's surface and its xdg-shell objects and
//! leaves them at the [`Doors`]; the render thread finds them there at
//! the window's first frame, and from then on attaches, damages,
//! acknowledges configures and commits itself. A buffer's release and a
//! frame's presentation are objects of the render thread's queue, so
//! they are heard while the UI thread runs a long command. Both threads
//! wait on the one connection: the backend lets one of them read only
//! once every thread that prepared to read has read or let go, and the
//! reader puts each event in its object's queue.
//!
//! Each buffer is a memory file and a pool of its own (ADR 1079). Where
//! windowd maps pools read-only (version 2 of the frame clock), the file
//! is mapped and sealed before its descriptor goes, and frames are drawn
//! straight into it; elsewhere a frame is drawn into the window's
//! picture and the rows it changed are written into the file. When a
//! window shows a stale or torn frame, `WAYLAND_DEBUG=1` prints each
//! attach and damage; the rules of which buffer a frame takes are the
//! ledger's (`crate::ledger`), tested there.

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex, PoisonError};

use sysapi::memory::{MemoryFile, SealedMapping};
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::protocol::{wl_buffer, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::presentation_time::client::{wp_presentation, wp_presentation_feedback};
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1;
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::shell::client::xdg_surface;

use super::{dispatching, gone};
use crate::ledger::{Choice, Ledger, MOST, Shape, pick};
use crate::present::{Canvas, Commit, Held, Presenter};
use crate::{Event, Interest, PlatformError, Rect, WindowId};

/// A window's objects that the render thread draws through, which the
/// UI thread made.
#[derive(Clone, Debug)]
pub(super) struct Surfaces {
    pub(super) surface: wl_surface::WlSurface,
    pub(super) role: xdg_surface::XdgSurface,
    pub(super) viewport: Option<wp_viewport::WpViewport>,
    pub(super) acks: Arc<Mutex<Acks>>,
}

/// Which of a window's configures are acknowledged, shared by the thread
/// that hears them and the one that commits the frames drawn for them.
///
/// A configure that changes the window is acknowledged by the commit of
/// the first frame drawn for it, so that the window server never takes
/// an old frame as drawn for it; one that changes nothing is
/// acknowledged at once, unless a frame is owed for one before it, which
/// then acknowledges both. Acknowledging a configure acknowledges every
/// one before it, and one older than a configure acknowledged ends the
/// connection, so each is sent while this is held.
#[derive(Debug, Default)]
pub(super) struct Acks {
    /// The newest configure.
    latest: u32,
    /// The newest configure that changed the window, while no frame
    /// drawn for it was committed.
    owed: Option<u32>,
}

impl Acks {
    /// Notes the configure `serial`, and acknowledges it now unless a
    /// frame is `owed` for it or for one before it.
    pub(super) fn heard(&mut self, role: &xdg_surface::XdgSurface, serial: u32, owed: bool) {
        self.latest = serial;
        if owed {
            self.owed = Some(serial);
        } else if self.owed.is_none() {
            role.ack_configure(serial);
        }
    }

    /// Acknowledges the configure `serial`, which a frame about to be
    /// committed was drawn for: with every later one that changed
    /// nothing, if no later one changed the window.
    fn taken(&mut self, role: &xdg_surface::XdgSurface, serial: u32) {
        match self.owed {
            Some(owed) if owed == serial => {
                role.ack_configure(self.latest);
                self.owed = None;
            }
            Some(_) => role.ack_configure(serial),
            // Acknowledged already, with a later one.
            None => {}
        }
    }
}

/// Acknowledges what `surfaces`' commit takes, if it takes a configure.
fn acknowledge(surfaces: &Surfaces, configure: Option<u32>) {
    if let Some(serial) = configure {
        let mut acks = surfaces.acks.lock().unwrap_or_else(PoisonError::into_inner);
        acks.taken(&surfaces.role, serial);
    }
}

/// The windows the UI thread opened, where the render thread finds them.
pub(super) type Doors = Arc<Mutex<BTreeMap<WindowId, Surfaces>>>;

/// What the window server offers for frames, made by the UI thread's
/// first round trip.
#[derive(Debug)]
pub(super) struct Offered {
    pub(super) shm: wl_shm::WlShm,
    pub(super) single_pixels:
        Option<wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1>,
    /// The presentation global, where its times are of the monotonic
    /// clock: those of any other could not be told as that clock's.
    pub(super) presentation: Option<wp_presentation::WpPresentation>,
    /// windowd maps pools read-only, so buffers are sealed and drawn
    /// into.
    pub(super) sealing: bool,
}

/// The memory of a buffer.
#[derive(Debug)]
enum Memory {
    /// Sealed and mapped: frames are drawn into it.
    Sealed(SealedMapping),
    /// Never mapped: the picture's rows are written into it.
    Written(File),
}

/// A buffer and the pool it is cut from, which it keeps so that a resize
/// cuts the next size from the same memory. Dropping it destroys both,
/// so that the window server lets go of the memory: a buffer is dropped
/// only while the window server does not hold it.
#[derive(Debug)]
struct Buffer {
    object: wl_buffer::WlBuffer,
    pool: wl_shm_pool::WlShmPool,
    /// What its object's events name it by: never given again.
    id: u64,
    memory: Memory,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.object.destroy();
        self.pool.destroy();
    }
}

/// A window, as the render thread draws it.
#[derive(Debug)]
struct Drawing {
    surfaces: Surfaces,
    ledger: Ledger,
    buffers: [Option<Buffer>; MOST],
    /// Where frames are drawn when buffers are not drawn into, with the
    /// shape it was last drawn at.
    picture: Option<(Vec<u8>, Shape)>,
    /// The screen's size while a resize reserves for it.
    reserve: Option<(u32, u32)>,
    /// The buffer of one color the window shows, if it does.
    single: Option<wl_buffer::WlBuffer>,
    /// The slot of the last canvas, until its commit.
    lent: Option<usize>,
    /// The slot of the last spare, until it caught up.
    spare: Option<usize>,
    /// A canvas was refused for want of a buffer, so a release is told.
    waiting: bool,
}

impl Drawing {
    fn new(surfaces: Surfaces) -> Drawing {
        Drawing {
            surfaces,
            ledger: Ledger::default(),
            buffers: [None, None, None],
            picture: None,
            reserve: None,
            single: None,
            lent: None,
            spare: None,
            waiting: false,
        }
    }

    /// Drops the buffers the window server does not hold.
    fn drop_free(&mut self) {
        for slot in self.ledger.free() {
            self.buffers[slot] = None;
            self.ledger.dropped(slot);
        }
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        if let Some(single) = self.single.take() {
            single.destroy();
        }
    }
}

/// The render thread's state, which its queue's events change.
#[derive(Debug)]
pub(super) struct Drawn {
    doors: Doors,
    offered: Offered,
    windows: BTreeMap<WindowId, Drawing>,
    events: VecDeque<Event>,
    /// The number the next buffer is given.
    next_buffer: u64,
}

/// The presenter of an app on windowd.
#[derive(Debug)]
pub struct WaylandPresenter {
    connection: Connection,
    queue: EventQueue<Drawn>,
    drawn: Drawn,
    /// The right to read the connection, taken by `prepare` for `ready`
    /// to read with or let go.
    reading: Option<ReadEventsGuard>,
}

fn refused(why: &str) -> PlatformError {
    PlatformError::Io(io::Error::new(io::ErrorKind::InvalidInput, why.to_owned()))
}

/// A number the protocol takes as a signed integer: one beyond it is
/// refused, as no window that large can be drawn.
fn signed(number: usize) -> Result<i32, PlatformError> {
    i32::try_from(number).map_err(|_| refused("the window is too large"))
}

impl WaylandPresenter {
    /// The presenter of the windows the UI thread leaves at `doors`, on
    /// `connection`, with what the window server `offered`.
    pub(super) fn new(connection: &Connection, doors: Doors, offered: Offered) -> WaylandPresenter {
        let drawn = Drawn {
            doors,
            offered,
            windows: BTreeMap::new(),
            events: VecDeque::new(),
            next_buffer: 1,
        };
        WaylandPresenter {
            connection: connection.clone(),
            queue: connection.new_event_queue(),
            drawn,
            reading: None,
        }
    }

    /// Handles what the UI thread read for the render thread's objects,
    /// while the UI thread presents.
    pub(super) fn dispatch(&mut self) -> Result<(), PlatformError> {
        self.queue.dispatch_pending(&mut self.drawn).map_err(dispatching)?;
        Ok(())
    }

    /// The window `window` as the render thread draws it, found at the
    /// doors at its first frame.
    fn drawing(&mut self, window: WindowId) -> Result<&mut Drawing, PlatformError> {
        let drawn = &mut self.drawn;
        if !drawn.windows.contains_key(&window) {
            let doors = drawn.doors.lock().unwrap_or_else(PoisonError::into_inner);
            let surfaces = doors.get(&window).cloned().ok_or(PlatformError::NoWindow(window))?;
            drop(doors);
            drawn.windows.insert(window, Drawing::new(surfaces));
        }
        drawn.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))
    }

    /// Takes the buffer of `slot` for a frame of `shape`, as `choice`
    /// says: cut again from its memory, or made anew.
    fn shape_buffer(
        &mut self,
        window: WindowId,
        choice: Choice,
        shape: Shape,
    ) -> Result<Option<usize>, PlatformError> {
        let handle = self.queue.handle();
        let drawn = &mut self.drawn;
        let id = drawn.next_buffer;
        let offered = &drawn.offered;
        let drawing = drawn.windows.get_mut(&window).ok_or(PlatformError::NoWindow(window))?;
        let slot = match choice {
            Choice::Use(slot) => return Ok(Some(slot)),
            Choice::Wait => return Ok(None),
            Choice::Recut(slot) => {
                let buffer =
                    drawing.buffers[slot].as_mut().ok_or(PlatformError::NoWindow(window))?;
                let object = cut(&buffer.pool, &shape, &handle, (window, id))?;
                std::mem::replace(&mut buffer.object, object).destroy();
                buffer.id = id;
                slot
            }
            Choice::Make(slot) => {
                drawing.buffers[slot] = None;
                drawing.ledger.dropped(slot);
                drawing.buffers[slot] = Some(make_buffer(offered, &shape, &handle, (window, id))?);
                slot
            }
        };
        drawing.ledger.shaped(slot, shape);
        drawn.next_buffer += 1;
        Ok(Some(slot))
    }
}

/// A buffer of `shape` in memory of its own, which the window server
/// reads, named `name` in its events.
fn make_buffer(
    offered: &Offered,
    shape: &Shape,
    handle: &QueueHandle<Drawn>,
    name: (WindowId, u64),
) -> Result<Buffer, PlatformError> {
    let mut file = MemoryFile::new()?;
    file.set_len(shape.memory as u64)?;
    let memory = signed(shape.memory)?;
    let (memory_kind, pool) = if offered.sealing {
        let (mapping, descriptor) = file.seal_and_give(shape.memory)?;
        let pool = offered.shm.create_pool(descriptor.as_fd(), memory, handle, ());
        (Memory::Sealed(mapping), pool)
    } else {
        let file = File::from(file.into_fd()?);
        let pool = offered.shm.create_pool(file.as_fd(), memory, handle, ());
        (Memory::Written(file), pool)
    };
    let object = cut(&pool, shape, handle, name)?;
    Ok(Buffer { object, pool, id: name.1, memory: memory_kind })
}

/// A buffer of `shape` cut from the start of `pool`.
fn cut(
    pool: &wl_shm_pool::WlShmPool,
    shape: &Shape,
    handle: &QueueHandle<Drawn>,
    name: (WindowId, u64),
) -> Result<wl_buffer::WlBuffer, PlatformError> {
    let (width, height) = (signed(shape.size.0 as usize)?, signed(shape.size.1 as usize)?);
    let stride = signed(shape.stride)?;
    Ok(pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, handle, name))
}

/// The bytes of `rows` in rows of `stride` bytes.
fn span(rows: &std::ops::Range<u32>, stride: usize) -> std::ops::Range<usize> {
    rows.start as usize * stride..rows.end as usize * stride
}

impl Presenter for WaylandPresenter {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        self.reading = None;
        let reading = loop {
            self.queue.dispatch_pending(&mut self.drawn).map_err(dispatching)?;
            // A queue that holds events cannot be read until they are
            // dispatched.
            if let Some(reading) = self.queue.prepare_read() {
                break reading;
            }
        };
        let sent = match self.connection.flush() {
            Ok(()) => true,
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => false,
            Err(error) => return Err(gone(error)),
        };
        if !self.drawn.events.is_empty() {
            return Ok(Interest::Nothing);
        }
        self.reading = Some(reading);
        Ok(if sent { Interest::Read } else { Interest::ReadWrite })
    }

    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(self.connection.as_fd())
    }

    fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
        if writable {
            match self.connection.flush() {
                Ok(()) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(gone(error)),
            }
        }
        let reading = self.reading.take();
        if readable && let Some(reading) = reading {
            match reading.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(gone(error)),
            }
        }
        self.dispatch()
    }

    fn events(&mut self) -> Vec<Event> {
        self.drawn.events.drain(..).collect()
    }

    fn canvas(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
    ) -> Result<Option<Canvas<'_>>, PlatformError> {
        if width == 0 || height == 0 {
            return Err(refused("a frame has no pixels"));
        }
        let drawing = self.drawing(window)?;
        let shape = Shape::of((width, height), drawing.reserve);
        let choice = drawing.ledger.choose(&shape);
        let Some(slot) = self.shape_buffer(window, choice, shape)? else {
            self.drawing(window)?.waiting = true;
            return Ok(None);
        };
        let sealing = self.drawn.offered.sealing;
        let drawing = self.drawing(window)?;
        drawing.lent = Some(slot);
        if sealing {
            Ok(Some(lend(drawing, slot, &shape)))
        } else {
            Ok(Some(picture(drawing, &shape)))
        }
    }

    fn commit(&mut self, window: WindowId, commit: &Commit<'_>) -> Result<(), PlatformError> {
        let handle = self.queue.handle();
        let presentation = self.drawn.offered.presentation.clone();
        let drawing = self.drawing(window)?;
        let slot = drawing.lent.take().ok_or_else(|| refused("no canvas was given to commit"))?;
        let shape =
            drawing.ledger.shape(slot).ok_or_else(|| refused("the canvas's buffer is gone"))?;
        let rows = drawing.ledger.send(slot, commit.damage);
        let buffer =
            drawing.buffers[slot].as_ref().ok_or_else(|| refused("the canvas's buffer is gone"))?;
        if let (Memory::Written(file), Some((picture, _))) = (&buffer.memory, &drawing.picture) {
            let bytes = span(&rows, shape.stride);
            file.write_all_at(&picture[bytes.clone()], bytes.start as u64)?;
        }
        let surfaces = &drawing.surfaces;
        surfaces.surface.attach(Some(&buffer.object), 0, 0);
        damage(&surfaces.surface, commit.damage, shape.size)?;
        finish(drawing, shape.size, commit, presentation.as_ref(), &handle, window);
        if let Some(single) = drawing.single.take() {
            single.destroy();
        }
        Ok(())
    }

    fn commit_color(
        &mut self,
        window: WindowId,
        argb: u32,
        size: (u32, u32),
        commit: &Commit<'_>,
    ) -> Result<bool, PlatformError> {
        let handle = self.queue.handle();
        let presentation = self.drawn.offered.presentation.clone();
        let Some(colors) = self.drawn.offered.single_pixels.clone() else { return Ok(false) };
        let drawing = self.drawing(window)?;
        // Without a viewport a buffer of one pixel shows as one pixel.
        if drawing.surfaces.viewport.is_none() {
            return Ok(false);
        }
        drawing.lent = None;
        let [alpha, red, green, blue] =
            argb.to_be_bytes().map(|part| u32::from(part) * 0x0101_0101);
        let buffer = colors.create_u32_rgba_buffer(red, green, blue, alpha, &handle, ());
        drawing.ledger.sent_elsewhere();
        drawing.surfaces.surface.attach(Some(&buffer), 0, 0);
        drawing.surfaces.surface.damage_buffer(0, 0, 1, 1);
        finish(drawing, size, commit, presentation.as_ref(), &handle, window);
        if let Some(before) = drawing.single.replace(buffer) {
            before.destroy();
        }
        Ok(true)
    }

    fn configured(&mut self, window: WindowId, serial: u32) -> Result<(), PlatformError> {
        let drawing = self.drawing(window)?;
        acknowledge(&drawing.surfaces, Some(serial));
        drawing.surfaces.surface.commit();
        Ok(())
    }

    fn spare(&mut self, window: WindowId) -> Result<Option<Canvas<'_>>, PlatformError> {
        let drawing = self.drawing(window)?;
        let Some(shape) = drawing.ledger.newest().and_then(|slot| drawing.ledger.shape(slot))
        else {
            return Ok(None);
        };
        let ledger = &drawing.ledger;
        if ledger.free().iter().any(|slot| ledger.shape(*slot) == Some(shape)) {
            return Ok(None);
        }
        let choice = drawing.ledger.choose(&shape);
        let Some(slot) = self.shape_buffer(window, choice, shape)? else { return Ok(None) };
        let sealing = self.drawn.offered.sealing;
        let drawing = self.drawing(window)?;
        drawing.spare = Some(slot);
        if sealing {
            Ok(Some(lend(drawing, slot, &shape)))
        } else {
            Ok(Some(picture(drawing, &shape)))
        }
    }

    fn caught_up(&mut self, window: WindowId) -> Result<(), PlatformError> {
        let drawing = self.drawing(window)?;
        let Some(slot) = drawing.spare.take() else { return Ok(()) };
        let shape = drawing.ledger.shape(slot).ok_or_else(|| refused("the spare is gone"))?;
        let buffer = drawing.buffers[slot].as_ref().ok_or_else(|| refused("the spare is gone"))?;
        if let (Memory::Written(file), Some((picture, _))) = (&buffer.memory, &drawing.picture) {
            file.write_all_at(&picture[..shape.bytes()], 0)?;
        }
        drawing.ledger.caught_up(slot);
        Ok(())
    }

    fn free_spare(&mut self, window: WindowId) {
        if let Some(drawing) = self.drawn.windows.get_mut(&window) {
            drawing.spare = None;
            drawing.drop_free();
        }
    }

    fn trim(&mut self, window: WindowId) {
        if let Some(drawing) = self.drawn.windows.get_mut(&window) {
            drawing.spare = None;
            drawing.drop_free();
            drawing.picture = None;
        }
    }

    fn reserve(&mut self, window: WindowId, screen: Option<(u32, u32)>) {
        if let Ok(drawing) = self.drawing(window) {
            drawing.reserve = screen;
        }
    }

    fn held(&self, window: WindowId) -> Held {
        let Some(drawing) = self.drawn.windows.get(&window) else { return Held::default() };
        let (buffers, bytes) = drawing.ledger.made();
        let picture = drawing.picture.as_ref().map_or(0, |(picture, _)| picture.len() as u64);
        Held { buffers, bytes: bytes + picture, picture: drawing.picture.is_some() }
    }

    fn forget(&mut self, window: WindowId) {
        self.drawn.windows.remove(&window);
    }
}

/// A canvas of the buffer of `slot` itself, with the newest frame's
/// buffer to catch up from.
fn lend<'a>(drawing: &'a mut Drawing, slot: usize, shape: &Shape) -> Canvas<'a> {
    let behind = drawing.ledger.behind(slot);
    let last = drawing.ledger.last_for(slot, shape);
    let (buffer, from) = pick(&mut drawing.buffers, slot, last);
    let from = match from {
        Some(Some(Buffer { memory: Memory::Sealed(mapping), .. })) => {
            Some(&mapping.bytes()[..shape.bytes()])
        }
        _ => None,
    };
    let pixels = match buffer {
        Some(Buffer { memory: Memory::Sealed(mapping), .. }) => {
            &mut mapping.bytes_mut()[..shape.bytes()]
        }
        _ => &mut [],
    };
    Canvas {
        width: shape.size.0,
        height: shape.size.1,
        stride: shape.stride,
        pixels,
        behind,
        last: from,
        direct: true,
    }
}

/// A canvas of the window's picture, made at `shape` if it has none of
/// it: then all of it is behind.
fn picture<'a>(drawing: &'a mut Drawing, shape: &Shape) -> Canvas<'a> {
    let kept = drawing
        .picture
        .as_ref()
        .is_some_and(|(_, had)| had.size == shape.size && had.stride == shape.stride);
    if !kept {
        // A resize's reserve keeps the picture's memory as it keeps the
        // buffers', so that a configure takes none.
        let memory = drawing
            .picture
            .take()
            .map(|(picture, _)| picture)
            .filter(|picture| picture.len() >= shape.memory);
        drawing.picture = Some((memory.unwrap_or_else(|| vec![0; shape.memory]), *shape));
    }
    let behind = if kept { 0..0 } else { 0..shape.size.1 };
    let pixels =
        drawing.picture.as_mut().map_or(&mut [][..], |(picture, _)| &mut picture[..shape.bytes()]);
    Canvas {
        width: shape.size.0,
        height: shape.size.1,
        stride: shape.stride,
        pixels,
        behind,
        last: None,
        direct: false,
    }
}

/// Tells the window server what of a frame of `size` changed: all of it
/// when `damage` names nothing.
fn damage(
    surface: &wl_surface::WlSurface,
    damage: &[Rect],
    size: (u32, u32),
) -> Result<(), PlatformError> {
    if damage.is_empty() {
        surface.damage_buffer(0, 0, signed(size.0 as usize)?, signed(size.1 as usize)?);
    }
    for Rect { x, y, width, height } in damage {
        let [x, y, width, height] = [*x, *y, *width, *height].map(|side| side as usize);
        surface.damage_buffer(signed(x)?, signed(y)?, signed(width)?, signed(height)?);
    }
    Ok(())
}

/// Ends a commit of a frame of `size`: the size it shows at, the
/// configure it takes, the presentation asked for, and the commit.
fn finish(
    drawing: &Drawing,
    size: (u32, u32),
    commit: &Commit<'_>,
    presentation: Option<&wp_presentation::WpPresentation>,
    handle: &QueueHandle<Drawn>,
    window: WindowId,
) {
    let surfaces = &drawing.surfaces;
    if let Some(viewport) = &surfaces.viewport {
        let side = |pixels: u32| super::window::destination_side(pixels, commit.scale);
        viewport.set_destination(side(size.0), side(size.1));
    }
    acknowledge(surfaces, commit.configure);
    if let Some(presentation) = presentation {
        presentation.feedback(&surfaces.surface, handle, (window, commit.number));
    }
    surfaces.surface.commit();
}

impl Dispatch<wl_buffer::WlBuffer, (WindowId, u64)> for Drawn {
    fn event(
        drawn: &mut Drawn,
        _buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        (window, id): &(WindowId, u64),
        _connection: &Connection,
        _handle: &QueueHandle<Drawn>,
    ) {
        let wl_buffer::Event::Release = event else { return };
        let Some(drawing) = drawn.windows.get_mut(window) else { return };
        let mine = |buffer: &Option<Buffer>| buffer.as_ref().is_some_and(|buffer| buffer.id == *id);
        if let Some(slot) = drawing.buffers.iter().position(mine) {
            drawing.ledger.released(slot);
        }
        if std::mem::take(&mut drawing.waiting) {
            drawn.events.push_back(Event::Free(*window));
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, (WindowId, u64)> for Drawn {
    fn event(
        drawn: &mut Drawn,
        _feedback: &wp_presentation_feedback::WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        (window, frame): &(WindowId, u64),
        _connection: &Connection,
        _handle: &QueueHandle<Drawn>,
    ) {
        let (window, frame) = (*window, *frame);
        if !drawn.windows.contains_key(&window) {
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
                drawn.events.push_back(Event::Presented { window, frame, time, refresh });
            }
            wp_presentation_feedback::Event::Discarded => {
                drawn.events.push_back(Event::Discarded { window, frame });
            }
            _ => {}
        }
    }
}

delegate_noop!(Drawn: wl_shm_pool::WlShmPool);
delegate_noop!(Drawn: ignore wl_buffer::WlBuffer);
