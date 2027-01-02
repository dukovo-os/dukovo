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
//! reader puts each event in its object's queue. So a thread looks at its
//! queue once it has prepared to read, and only then waits (`begin_read`).
//!
//! Each buffer is a memory file and a pool of its own (ADR 1079). Where
//! windowd maps pools read-only (version 2 of the frame clock), the file
//! is mapped and sealed before its descriptor goes, and frames are drawn
//! straight into it; elsewhere a frame is drawn into the window's
//! picture and the rows it changed are written into the file. When a
//! window shows a stale or torn frame, `WAYLAND_DEBUG=1` prints each
//! attach and damage; the rules of which buffer a frame takes are the
//! ledger's (`crate::ledger`), tested there.

use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sysapi::memory::{MemoryFile, SealedMapping};
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::protocol::{wl_buffer, wl_region, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::presentation_time::client::{wp_presentation, wp_presentation_feedback};
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1;
use wayland_protocols::wp::viewporter::client::wp_viewport;
use wayland_protocols::xdg::shell::client::xdg_surface;
use window_protocols::client::SurfaceAcks;

use super::terminal_pane::Made;
use super::{begin_read, dispatching, gone};
use crate::ledger::{Choice, Ledger, MOST, Shape, pick};
use crate::present::{Canvas, Commit, Held, LARGEST, Presenter};
use crate::{Event, Interest, PlatformError, Rect, Stale, Wait, WindowId};

/// A window's objects that the render thread draws through, which the
/// UI thread made.
#[derive(Clone, Debug)]
pub(super) struct Surfaces {
    pub(super) surface: wl_surface::WlSurface,
    pub(super) role: Configures,
    pub(super) viewport: Option<wp_viewport::WpViewport>,
    pub(super) acks: Arc<Mutex<Acks>>,
    pub(super) turn: Turn,
    pub(super) panes: Made,
}

impl Surfaces {
    /// Waits for the turn to commit the surface. None once the UI thread
    /// closed the window, which it may do amid a frame: a request that
    /// makes an object, as asking when a frame shows does, ends the
    /// connection if it names a surface that is gone.
    fn turn(&self) -> Option<MutexGuard<'_, ()>> {
        let turn = self.turn.take();
        self.surface.is_alive().then_some(turn)
    }
}

/// What a window's configures are acknowledged through.
#[derive(Clone, Debug)]
pub(super) enum Configures {
    /// The surface of a toplevel, a dialog or a popup.
    Xdg(xdg_surface::XdgSurface),
    /// A panel's.
    Panel(SurfaceAcks),
}

impl Configures {
    /// Says that the next commit is drawn for the configure `serial`.
    pub(super) fn ack(&self, serial: u32) {
        match self {
            Configures::Xdg(role) => role.ack_configure(serial),
            // A connection that is gone is found when it is read.
            Configures::Panel(acks) => drop(acks.ack(serial)),
        }
    }
}

/// Whose turn it is to commit a window's surface, held from the first
/// request a commit applies to the commit itself: the UI thread commits
/// what it says of the window, such as its limits, between two frames of
/// the render thread's and never amid one, which would show half of it.
/// It closes the window in its turn too.
#[derive(Clone, Debug, Default)]
pub(super) struct Turn(Arc<Mutex<()>>);

impl Turn {
    /// Waits for the turn, which ends as what this gives is dropped.
    pub(super) fn take(&self) -> MutexGuard<'_, ()> {
        // The lock holds nothing a panic could leave half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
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
/// connection, as does one acknowledged twice, so each is sent while
/// this is held, and none at or before the newest sent.
#[derive(Debug, Default)]
pub(super) struct Acks {
    /// The newest configure.
    latest: u32,
    /// The newest configure that changed the window, while no frame
    /// drawn for it was committed.
    owed: Option<u32>,
    /// The newest configure acknowledged.
    sent: Option<u32>,
}

impl Acks {
    /// Notes the configure `serial`. Returns the configure to acknowledge
    /// now: it, unless a frame is `owed` for it or for one before it.
    pub(super) fn heard(&mut self, serial: u32, owed: bool) -> Option<u32> {
        self.latest = serial;
        if owed {
            self.owed = Some(serial);
            None
        } else if self.owed.is_none() {
            self.send(serial)
        } else {
            None
        }
    }

    /// The configure `serial`, which a frame about to be committed was
    /// drawn for. Returns the configure to acknowledge: it, or with every
    /// later one that changed nothing if it is the one owed; none if a
    /// later one is acknowledged already.
    fn taken(&mut self, serial: u32) -> Option<u32> {
        match self.owed {
            Some(owed) if owed == serial => {
                self.owed = None;
                self.send(self.latest)
            }
            Some(_) => self.send(serial),
            // Acknowledged already, as it came or with a later one.
            None => None,
        }
    }

    /// `serial` if it is newer than every configure acknowledged, which it
    /// then is.
    fn send(&mut self, serial: u32) -> Option<u32> {
        // Serials wrap: the newer is less than half the range ahead.
        let newer = |serial: u32, than: u32| serial.wrapping_sub(than).cast_signed() > 0;
        if self.sent.is_some_and(|sent| !newer(serial, sent)) {
            return None;
        }
        self.sent = Some(serial);
        Some(serial)
    }
}

/// Acknowledges what `surfaces`' commit takes, if it takes a configure.
fn acknowledge(surfaces: &Surfaces, configure: Option<u32>) {
    if let Some(serial) = configure {
        let mut acks = surfaces.acks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(serial) = acks.taken(serial) {
            surfaces.role.ack(serial);
        }
    }
}

/// The windows the UI thread opened, where the render thread finds them.
pub(super) type Doors = Arc<Mutex<BTreeMap<WindowId, Surfaces>>>;

/// What the window server offers for frames, made by the UI thread's
/// first round trip.
#[derive(Debug)]
pub(super) struct Offered {
    pub(super) shm: wl_shm::WlShm,
    /// All of any surface: what a window whose frames are opaque covers.
    pub(super) whole: wl_region::WlRegion,
    pub(super) single_pixels:
        Option<wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1>,
    /// The presentation global, where its times are of the monotonic
    /// clock: those of any other could not be told as that clock's.
    pub(super) presentation: Option<wp_presentation::WpPresentation>,
    /// windowd maps pools read-only, so buffers are sealed and drawn
    /// into; false from the first memory file the system would not seal,
    /// after which frames are drawn in a picture and written.
    pub(super) sealing: Cell<bool>,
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
/// so that the window server lets go of the memory. A buffer is dropped
/// while the window server holds it only when its window is forgotten:
/// Wayland lets a held buffer go as long as its memory is not written
/// again, and a forgotten window's never is.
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
    /// Whether a frame of one color showed since the picture's: its pixels
    /// are then none the window shows.
    picture_behind: bool,
    /// The screen's size while a resize reserves for it.
    reserve: Option<(u32, u32)>,
    /// The buffer of one color the window shows, if it does.
    single: Option<wl_buffer::WlBuffer>,
    /// Whether the window server was told that the window covers all
    /// under it.
    covers: Cell<bool>,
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
            picture_behind: false,
            reserve: None,
            single: None,
            covers: Cell::new(false),
            lent: None,
            spare: None,
            waiting: false,
        }
    }

    /// Drops the buffers the window server does not hold.
    fn drop_free(&mut self) {
        for slot in self.ledger.free() {
            self.drop_slot(slot);
        }
    }

    fn drop_slot(&mut self, slot: usize) {
        self.buffers[slot] = None;
        self.ledger.dropped(slot);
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
    let memory = signed(shape.memory)?;
    let new_file = || -> Result<MemoryFile, PlatformError> {
        let mut file = MemoryFile::new()?;
        file.set_len(shape.memory as u64)?;
        Ok(file)
    };
    if offered.sealing.get() {
        match new_file()?.seal_and_give(shape.memory) {
            Ok((mapping, descriptor)) => {
                let pool = offered.shm.create_pool(descriptor.as_fd(), memory, handle, ());
                let object = cut(&pool, shape, handle, name)?;
                return Ok(Buffer { object, pool, id: name.1, memory: Memory::Sealed(mapping) });
            }
            // A system whose memory files take no seals gets frames as a
            // window server that maps pools writable does.
            Err(why)
                if matches!(
                    why.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied
                ) =>
            {
                offered.sealing.set(false);
            }
            Err(why) => return Err(why.into()),
        }
    }
    let file = File::from(new_file()?.into_fd()?);
    let pool = offered.shm.create_pool(file.as_fd(), memory, handle, ());
    let object = cut(&pool, shape, handle, name)?;
    Ok(Buffer { object, pool, id: name.1, memory: Memory::Written(file) })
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
        let reading = begin_read(&mut self.queue, &mut self.drawn)?;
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

    fn wait(&self) -> Wait<'_> {
        Wait::For(self.connection.as_fd())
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
        if width > LARGEST || height > LARGEST {
            return Err(refused("a frame is larger than any picture a screen shows"));
        }
        let drawing = self.drawing(window)?;
        let shape = Shape::of((width, height), drawing.reserve);
        let choice = drawing.ledger.choose(&shape);
        let Some(slot) = self.shape_buffer(window, choice, shape)? else {
            self.drawing(window)?.waiting = true;
            return Ok(None);
        };
        let sealing = self.drawn.offered.sealing.get();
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
        let whole = self.drawn.offered.whole.clone();
        let drawing = self.drawing(window)?;
        let slot = drawing.lent.take().ok_or_else(|| refused("no canvas was given to commit"))?;
        let shape =
            drawing.ledger.shape(slot).ok_or_else(|| refused("the canvas's buffer is gone"))?;
        let buffer =
            drawing.buffers[slot].as_ref().ok_or_else(|| refused("the canvas's buffer is gone"))?;
        let rects = damage_rects(commit.damage, shape.size)?;
        if let (Memory::Written(file), Some((picture, _))) = (&buffer.memory, &drawing.picture) {
            let bytes = span(&drawing.ledger.to_send(slot, commit.damage), shape.stride);
            file.write_all_at(&picture[bytes.clone()], bytes.start as u64)?;
            measure!(crate::measure::copied(bytes.len()));
        }
        // Noted only once nothing can fail: a frame that did not go leaves
        // the buffers as they were.
        drawing.ledger.send(slot, commit.damage);
        let surfaces = &drawing.surfaces;
        let Some(turn) = surfaces.turn() else { return Ok(()) };
        surfaces.surface.attach(Some(&buffer.object), 0, 0);
        for [x, y, width, height] in rects {
            surfaces.surface.damage_buffer(x, y, width, height);
        }
        cover(drawing, commit.covers, &whole);
        finish(drawing, shape.size, commit, presentation.as_ref(), &handle, window);
        drop(turn);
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
        let whole = self.drawn.offered.whole.clone();
        let Some(colors) = self.drawn.offered.single_pixels.clone() else { return Ok(false) };
        let drawing = self.drawing(window)?;
        // Without a viewport a buffer of one pixel shows as one pixel.
        if drawing.surfaces.viewport.is_none() {
            return Ok(false);
        }
        drawing.lent = None;
        let Some(turn) = drawing.surfaces.turn() else { return Ok(true) };
        let [alpha, red, green, blue] =
            argb.to_be_bytes().map(|part| u32::from(part) * 0x0101_0101);
        let buffer = colors.create_u32_rgba_buffer(red, green, blue, alpha, &handle, ());
        drawing.ledger.sent_elsewhere();
        drawing.picture_behind = true;
        drawing.surfaces.surface.attach(Some(&buffer), 0, 0);
        drawing.surfaces.surface.damage_buffer(0, 0, 1, 1);
        cover(drawing, alpha == u32::MAX, &whole);
        finish(drawing, size, commit, presentation.as_ref(), &handle, window);
        drop(turn);
        if let Some(before) = drawing.single.replace(buffer) {
            before.destroy();
        }
        Ok(true)
    }

    fn configured(&mut self, window: WindowId, serial: u32) -> Result<(), PlatformError> {
        let surfaces = &self.drawing(window)?.surfaces;
        let Some(_turn) = surfaces.turn() else { return Ok(()) };
        acknowledge(surfaces, Some(serial));
        surfaces.surface.commit();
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
        let sealing = self.drawn.offered.sealing.get();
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
            measure!(crate::measure::copied(shape.bytes()));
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

    fn free_third(&mut self, window: WindowId) {
        if let Some(drawing) = self.drawn.windows.get_mut(&window)
            && let Some(slot) = drawing.ledger.third()
        {
            drawing.spare = drawing.spare.filter(|spare| *spare != slot);
            drawing.drop_slot(slot);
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
        let picture = drawing.picture.as_ref().map_or(0, |(picture, _)| picture.len() as u64);
        drawing.ledger.made(picture)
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
    let behind_all = std::mem::take(&mut drawing.picture_behind);
    let kept = !behind_all
        && drawing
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
    let behind = if kept { Stale::default() } else { Stale::all(shape.size) };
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

/// What of a frame of `size` changed, as the window server is told it
/// (x, y, width, height): all of it when `damage` names nothing.
fn damage_rects(damage: &[Rect], size: (u32, u32)) -> Result<Vec<[i32; 4]>, PlatformError> {
    let whole = [Rect { x: 0, y: 0, width: size.0, height: size.1 }];
    let damage = if damage.is_empty() { &whole[..] } else { damage };
    damage
        .iter()
        .map(|Rect { x, y, width, height }| {
            Ok([
                signed(*x as usize)?,
                signed(*y as usize)?,
                signed(*width as usize)?,
                signed(*height as usize)?,
            ])
        })
        .collect()
}

/// Tells the window server whether the frame about to be committed covers
/// all under it, if that is news. `whole` is all of any surface, so that
/// it stays true as the window changes its size.
fn cover(drawing: &Drawing, covers: bool, whole: &wl_region::WlRegion) {
    if drawing.covers.replace(covers) != covers {
        drawing.surfaces.surface.set_opaque_region(covers.then_some(whole));
    }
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
    surfaces.panes.place(commit.panes);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configure_that_changes_the_window_waits_for_its_frame_and_takes_later_ones_with_it() {
        let mut acks = Acks::default();
        assert_eq!(acks.heard(1, true), None, "owed a frame");
        assert_eq!(acks.heard(2, false), None, "changes nothing, but one before is owed");
        assert_eq!(acks.taken(1), Some(2), "the frame takes both");
        assert_eq!(acks.taken(1), None, "a frame for it again sends nothing");
        assert_eq!(acks.heard(3, false), Some(3), "nothing owed: at once");
    }

    #[test]
    fn two_owed_configures_are_taken_by_the_newer_s_frame_and_never_twice() {
        let mut acks = Acks::default();
        acks.heard(5, true);
        acks.heard(6, true);
        assert_eq!(acks.taken(5), Some(5), "a frame for the older acknowledges it alone");
        assert_eq!(acks.taken(6), Some(6));
        acks.heard(7, true);
        assert_eq!(acks.taken(6), None, "never one at or before the newest sent");
        assert_eq!(acks.taken(7), Some(7));
    }

    #[test]
    fn a_hidden_window_s_configure_answered_at_once_is_not_answered_again_by_a_late_frame() {
        let mut acks = Acks::default();
        acks.heard(1, true);
        acks.heard(2, true);
        // The render thread answers the hidden window's configure at once.
        assert_eq!(acks.taken(2), Some(2));
        acks.heard(3, true);
        assert_eq!(acks.taken(1), None, "a frame drawn for the first comes late");
        assert_eq!(acks.taken(3), Some(3));
    }

    #[test]
    fn serials_compare_across_their_wrap() {
        let mut acks = Acks::default();
        assert_eq!(acks.heard(u32::MAX, false), Some(u32::MAX));
        assert_eq!(acks.heard(0, false), Some(0), "0 comes after the wrap");
        acks.heard(u32::MAX - 1, true);
        assert_eq!(acks.taken(u32::MAX - 1), None, "older than the newest sent");
    }
}
