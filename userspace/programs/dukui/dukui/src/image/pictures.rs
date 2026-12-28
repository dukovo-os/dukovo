// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app's pictures: reading and decoding them on the CPU pool, and the
//! one cache they are kept in (section 22.5).
//!
//! A widget asks for a source's header to lay itself out, then for the
//! picture at the box it paints, in device pixels. What is not yet
//! decoded is queued on the CPU pool, in view before a screen away, and
//! the widget's serial waits on it; the host lays out again the widgets
//! whose pictures arrived, and takes back the queued work of widgets that
//! are gone, before it starts. Meanwhile a widget is lent the same picture
//! at another size where the cache has one.
//!
//! The cache is kept to a budget in bytes, which counts the animations
//! that play and the frames waiting for their widget as well as the
//! stills. Each picture it hands out comes with a lease that marks it on
//! screen while the widget holds it; past the budget, the pictures shown
//! longest ago without a lease are dropped first, then the frames decoded
//! ahead of animations out of sight, and a picture on screen never is.
//! Headers are kept for the most recent [`HEADERS`] sources.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use dukui_platform::Waker;

use super::animation::Redraw;
use super::{
    Animation, Drawer, Frames, Header, Image, ImageError, ImageSource, Limits, Source, probe,
};
use crate::Priority;
use crate::log;
use crate::pool::{self, JobId};
use crate::system;

/// The cache's budget unless the app gives another
/// (`App::image_cache`).
pub(crate) const DEFAULT_BUDGET: usize = 64 << 20;

/// How long after a frame was due a picture that was not drawn again is
/// taken to be out of sight.
const UNSEEN: Duration = Duration::from_millis(250);

/// How many sources' headers are kept; past it, those used longest ago
/// with nothing cached or pending are forgotten, and read again if asked.
const HEADERS: usize = 4096;

/// The extensions a bundle picture named without one is looked for with,
/// in order.
const EXTENSIONS: [&str; 6] = ["svg", "png", "webp", "jpg", "jpeg", "gif"];

/// Why a picture is not shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Failure {
    /// No file has the source's name.
    Missing,
    /// The file is there but could not be read.
    Unreadable,
    /// The file does not decode.
    Image(ImageError),
}

impl Failure {
    /// Every failure a picture can come to, for the elements `.failed(..)`
    /// describes ahead; any other error reads as a damaged file.
    pub(crate) const ALL: [Failure; 6] = [
        Failure::Missing,
        Failure::Unreadable,
        Failure::Image(ImageError::Unknown),
        Failure::Image(ImageError::ExtraCodecs),
        Failure::Image(ImageError::Damaged),
        Failure::Image(ImageError::TooLarge),
    ];

    /// Where this failure is among [`Failure::ALL`].
    pub(crate) fn place(self) -> usize {
        Failure::ALL.iter().position(|known| *known == self).unwrap_or(4)
    }
}

/// How near the screen the widget asking for a picture is, which orders
/// the decoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Nearness {
    /// On screen now.
    InView,
    /// Laid out within a screen of the view, so soon on it.
    Near,
}

impl Nearness {
    fn priority(self) -> Priority {
        match self {
            Nearness::InView => Priority::UserInitiated,
            Nearness::Near => Priority::Utility,
        }
    }
}

/// A picture lent to a widget, with the lease that keeps it in the cache
/// while the widget holds it.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    image: Image,
    _lease: Rc<()>,
}

impl Shown {
    pub(crate) fn image(&self) -> &Image {
        &self.image
    }
}

/// What the cache has for a widget's box.
#[derive(Clone, Debug)]
pub(crate) enum Lookup {
    /// The picture at the size asked for.
    Ready(Shown),
    /// Being decoded; meanwhile the picture at another size, if the cache
    /// has one.
    Waiting(Option<Shown>),
    /// The picture cannot be shown.
    Failed(Failure),
}

/// The name a source is cached by. Held pictures are not cached.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Key {
    Asset(Arc<str>),
    Loaded(String),
    Drawn(String),
}

/// A piece of work: the header alone, the picture within a box, or the
/// frames of an animation within a box.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Want {
    key: Key,
    within: Option<(u16, u16)>,
    frames: bool,
}

/// Queued or running work, and the widgets waiting on it.
#[derive(Debug)]
struct Pending {
    job: JobId,
    priority: Priority,
    serials: Vec<u64>,
    /// Whether the job is queued, running or taken back, which the job and
    /// the UI thread settle between them.
    stage: Arc<AtomicU8>,
}

/// A job not yet started, which the UI thread may take back.
const QUEUED: u8 = 0;
/// A job that started, which answers whatever happens.
const RUNNING: u8 = 1;
/// A job taken back, which does nothing if it starts.
const WITHDRAWN: u8 = 2;

/// A decoded picture in the cache.
#[derive(Debug)]
struct Entry {
    /// The box it was decoded for.
    within: (u16, u16),
    image: Image,
    /// Held also by each widget showing it.
    lease: Rc<()>,
    /// When it was last shown, by the cache's clock.
    shown: u64,
}

/// What a job sends back.
type Answer = Result<Reply, Failure>;

/// What a job that read a picture found.
struct Reply {
    header: Header,
    image: Option<Result<Image, Failure>>,
    frames: Option<Frames>,
}

/// What a job does to answer.
type Work = Box<dyn FnOnce() -> Answer + Send>;

/// A picture's file read on a pool thread.
pub(crate) type Reader = Box<dyn FnOnce() -> Result<Vec<u8>, Failure> + Send>;

#[derive(Debug, Default)]
struct State {
    /// The first picture that was missing from what [`Pictures::at_once`]
    /// is for, by its name.
    missing: Option<String>,
    budget: usize,
    used: usize,
    /// Counts lookups, to order the entries by when they were shown.
    clock: u64,
    /// Each source's header, and when it was last asked for.
    headers: HashMap<Key, (Result<Header, Failure>, u64)>,
    entries: HashMap<Key, Vec<Entry>>,
    pending: HashMap<Want, Pending>,
    /// Frames that arrived and wait for their widget to take them, with
    /// the serials that asked.
    frames: HashMap<Want, (Frames, Vec<u64>)>,
    /// The animations widgets play, whose frames the budget counts.
    animations: Vec<Weak<Animation>>,
    /// The widgets whose picture failed, by what failed, which a retry
    /// lays out again.
    failed: HashMap<Key, Vec<u64>>,
    /// Widgets to lay out again at the next `arrived`.
    retried: Vec<u64>,
    /// The app's clock, as the window's turn last set it.
    now: Duration,
    watched: HashMap<u64, Watch>,
    /// When frames were last due.
    framed: Option<Duration>,
}

impl State {
    /// The next moment at which pictures may show another frame, while what
    /// moves by itself is to show fewer of them to spare power.
    fn beat(&self) -> Option<Duration> {
        let rate = system::power().frame_rate()?;
        Some(self.framed? + Duration::from_secs(1) / rate)
    }
}

/// An animated picture that is drawn, and when it next wants a frame.
struct Watch {
    animation: Rc<Animation>,
    /// When the next frame is due; `None` while the frame it needs is
    /// decoded, which wakes it.
    due: Option<Duration>,
    /// Whether it was drawn since it was last due.
    drawn: bool,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch").field("due", &self.due).finish_non_exhaustive()
    }
}

/// The app's pictures: their decoding and their cache.
pub(crate) struct Pictures {
    /// The app's bundle, whose `images` folder holds its pictures.
    bundle: Option<PathBuf>,
    state: RefCell<State>,
    answers: mpsc::Receiver<(Want, Answer)>,
    sender: mpsc::Sender<(Want, Answer)>,
    /// Wakes the window's loop when a picture arrives.
    waker: RefCell<Option<Waker>>,
    /// For a view that no window shows, which is drawn once: until when a
    /// picture is read and decoded by the lookup that asks for it.
    at_once: Option<AtOnce>,
}

/// Pictures that are read by the thread that asks for them.
#[derive(Clone, Copy, Debug)]
struct AtOnce {
    /// When it stops reading, or none where every picture is waited for.
    until: Option<Instant>,
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pictures").field("bundle", &self.bundle).finish_non_exhaustive()
    }
}

impl Pictures {
    /// The pictures of the app in `bundle`, kept to `budget` bytes.
    pub(crate) fn new(bundle: Option<PathBuf>, budget: usize) -> Pictures {
        let (sender, answers) = mpsc::channel();
        let state = State { budget, ..State::default() };
        Pictures {
            bundle,
            state: RefCell::new(state),
            answers,
            sender,
            waker: RefCell::new(None),
            at_once: None,
        }
    }

    /// The same for a view that is drawn once, on a thread that may wait:
    /// every picture is there at the lookup that asks for it. Where `until`
    /// is given, none is read from then on, and a placeholder stands for
    /// each.
    pub(crate) fn at_once(self, until: Option<Instant>) -> Pictures {
        Pictures { at_once: Some(AtOnce { until }), ..self }
    }

    /// Takes that what was drawn has nothing, or a placeholder, where the
    /// picture of `source` should be. Only [`Pictures::at_once`] keeps it:
    /// elsewhere the picture may come yet.
    pub(crate) fn is_missing(&self, source: &ImageSource) {
        if self.at_once.is_some() {
            self.state.borrow_mut().missing.get_or_insert_with(|| name(source));
        }
    }

    /// The first picture that was missing, by its name.
    pub(crate) fn missing(&self) -> Option<String> {
        self.state.borrow().missing.clone()
    }

    /// The same pictures with nothing read yet, whose files are others now.
    pub(crate) fn anew(&self) -> Pictures {
        let anew = Pictures::new(self.bundle.clone(), self.state.borrow().budget);
        *anew.waker.borrow_mut() = self.waker();
        anew
    }

    /// The folder of the app's bundle, if it runs from one.
    pub(crate) fn bundle(&self) -> Option<PathBuf> {
        self.bundle.clone()
    }

    /// Wakes `waker`'s loop when a picture arrives.
    pub(crate) fn attach(&self, waker: Waker) {
        *self.waker.borrow_mut() = Some(waker);
    }

    /// The waker of the window's loop, for an animation's frames.
    pub(crate) fn waker(&self) -> Option<Waker> {
        self.waker.borrow().clone()
    }

    /// Whether the picture of `source` for a box of `within` device pixels
    /// is in the cache, or held. Asks for nothing.
    pub(crate) fn ready(&self, source: &ImageSource, within: (u16, u16)) -> bool {
        let Some(key) = key(source) else { return source.held_image().is_some() };
        let within = (within.0.max(1), within.1.max(1));
        let state = self.state.borrow();
        let size = match state.headers.get(&key) {
            Some((Ok(header), _)) => Some(header.size_within(within.0, within.1)),
            _ => None,
        };
        state.entries.get(&key).is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry.within == within || Some((entry.image.width(), entry.image.height())) == size
            })
        })
    }

    /// The header of `source`, or `None` while it is read for the widget
    /// numbered `serial`.
    pub(crate) fn header(
        &self,
        source: &ImageSource,
        serial: u64,
    ) -> Option<Result<Header, Failure>> {
        let key = key(source)?;
        if let Source::Drawn(picture) = source.source() {
            let (width, height) = picture.size();
            return Some(Ok(Header::still(width, height)));
        }
        if let Some(header) = self.state.borrow_mut().remember(&key, serial) {
            return Some(header);
        }
        let want = Want { key: key.clone(), within: None, frames: false };
        if self.request(source, want, serial, Nearness::Near) {
            return self.state.borrow_mut().remember(&key, serial);
        }
        None
    }

    /// The picture of `source` decoded for a box of `within` device pixels,
    /// for the widget numbered `serial`, `nearness` from the screen.
    pub(crate) fn image(
        &self,
        source: &ImageSource,
        within: (u16, u16),
        serial: u64,
        nearness: Nearness,
    ) -> Lookup {
        let Some(key) = key(source) else {
            return match source.held_image() {
                Some(image) => Lookup::Ready(Shown { image: image.clone(), _lease: Rc::default() }),
                None => Lookup::Failed(Failure::Missing),
            };
        };
        let within = (within.0.max(1), within.1.max(1));
        let found = {
            let mut state = self.state.borrow_mut();
            state.clock += 1;
            let clock = state.clock;
            let header = state.headers.get_mut(&key).map(|(header, used)| {
                *used = clock;
                *header
            });
            if let Some(Err(failure)) = header {
                state.note_failed(&key, serial);
                return Lookup::Failed(failure);
            }
            let size = match header {
                Some(Ok(header)) => Some(header.size_within(within.0, within.1)),
                _ => None,
            };
            let entries = state.entries.get_mut(&key);
            let exact = entries.as_ref().and_then(|entries| {
                entries.iter().position(|entry| {
                    entry.within == within
                        || Some((entry.image.width(), entry.image.height())) == size
                })
            });
            match (entries, exact) {
                (Some(entries), Some(place)) => {
                    let entry = &mut entries[place];
                    entry.shown = clock;
                    return Lookup::Ready(shown(entry));
                }
                // The largest at another size stands in meanwhile.
                (Some(entries), None) => entries
                    .iter_mut()
                    .max_by_key(|entry| {
                        u32::from(entry.image.width()) * u32::from(entry.image.height())
                    })
                    .map(|entry| {
                        entry.shown = clock;
                        shown(entry)
                    }),
                (None, _) => None,
            }
        };
        let want = Want { key, within: Some(within), frames: false };
        if self.request(source, want, serial, nearness) {
            return self.image(source, within, serial, nearness);
        }
        Lookup::Waiting(found)
    }

    /// The frames of the animated `source` decoded for a box of `within`
    /// device pixels, once, when they have arrived; until then they are
    /// read and `None` comes. Ask again only while no animation is held
    /// for that box: a second call after one that gave them reads again.
    pub(crate) fn animation(
        &self,
        source: &ImageSource,
        within: (u16, u16),
        serial: u64,
        nearness: Nearness,
    ) -> Option<Frames> {
        let key = key(source)?;
        let within = (within.0.max(1), within.1.max(1));
        let want = Want { key, within: Some(within), frames: true };
        if let Some((frames, _)) = self.state.borrow_mut().frames.remove(&want) {
            return Some(frames);
        }
        if self.request(source, want.clone(), serial, nearness) {
            return self.state.borrow_mut().frames.remove(&want).map(|(frames, _)| frames);
        }
        None
    }

    /// Asks again for the picture of `source` if it failed, and lays out
    /// again the widgets that showed the failure.
    pub(crate) fn retry(&self, source: &ImageSource) {
        let Some(key) = key(source) else { return };
        let mut state = self.state.borrow_mut();
        if matches!(state.headers.get(&key), Some((Err(_), _))) {
            state.headers.remove(&key);
        }
        let serials = state.failed.remove(&key).unwrap_or_default();
        state.retried.extend(serials);
    }

    /// Sets the app's clock, from which animations' frames are due.
    pub(crate) fn set_time(&self, now: Duration) {
        self.state.borrow_mut().now = now;
    }

    /// The app's clock as last set.
    pub(crate) fn time(&self) -> Duration {
        self.state.borrow().now
    }

    /// Keeps `animation`, which a widget plays, in the budget's count for
    /// as long as the widget holds it.
    pub(crate) fn adopt(&self, animation: Animation) -> Rc<Animation> {
        let animation = Rc::new(animation);
        let mut state = self.state.borrow_mut();
        state.animations.retain(|kept| kept.strong_count() > 0);
        state.animations.push(Rc::downgrade(&animation));
        animation
    }

    /// Notes that the widget `serial` drew `animation` and wants to be
    /// drawn again as `redraw` says.
    pub(crate) fn watch(&self, serial: u64, animation: &Rc<Animation>, redraw: Redraw) {
        let mut state = self.state.borrow_mut();
        animation.set_visible(true);
        let due = match redraw {
            Redraw::At(due) => Some(due),
            Redraw::Decoded => None,
            Redraw::Never => {
                state.watched.remove(&serial);
                return;
            }
        };
        state.watched.insert(serial, Watch { animation: Rc::clone(animation), due, drawn: true });
    }

    /// The widgets whose frames are due at `now`, or whose frames being
    /// decoded came back, to be drawn again. An animation that was not
    /// drawn since it was last due is off screen, in a window nobody sees,
    /// or gone: it stops asking for frames.
    pub(crate) fn frames_due(&self, now: Duration) -> Vec<u64> {
        let mut state = self.state.borrow_mut();
        let early = state.beat().filter(|beat| *beat > now);
        let mut due = Vec::new();
        state.watched.retain(|&serial, watch| {
            let ready = match watch.due {
                Some(at) => at <= now,
                None => watch.animation.take_fresh(),
            };
            if !ready {
                return true;
            }
            if early.is_some() {
                watch.due = early;
                return true;
            }
            if !watch.drawn {
                watch.animation.set_visible(false);
                return false;
            }
            watch.drawn = false;
            // Not drawn again within a few frames: it is out of sight.
            watch.due = Some(now + UNSEEN);
            due.push(serial);
            true
        });
        if !due.is_empty() {
            state.framed = Some(now);
        }
        due.sort_unstable();
        due
    }

    /// How long until an animation next wants a frame; one that waits for
    /// a frame being decoded is woken when it comes.
    pub(crate) fn next_frame_in(&self) -> Option<Duration> {
        let state = self.state.borrow();
        let soonest = state.watched.values().filter_map(|watch| watch.due).min()?;
        Some(soonest.saturating_sub(state.now))
    }

    /// Has the next frame of every animation be due at `due`.
    #[cfg(test)]
    pub(crate) fn hurry(&self, due: Duration) {
        self.state.borrow_mut().watched.values_mut().for_each(|watch| watch.due = Some(due));
    }

    /// Whether an animation that is drawn waits for a frame being decoded.
    #[cfg(test)]
    pub(crate) fn awaiting_frames(&self) -> bool {
        self.state.borrow().watched.values().any(|watch| watch.due.is_none())
    }

    /// Takes in the pictures that arrived, and answers the serials of the
    /// widgets that waited for them.
    pub(crate) fn arrived(&self) -> Vec<u64> {
        let mut state = self.state.borrow_mut();
        let mut serials = std::mem::take(&mut state.retried);
        // What arrives now waits to be shown before it may be dropped.
        let arriving = state.clock + 1;
        state.clock = arriving;
        while let Ok((want, answer)) = self.answers.try_recv() {
            let mut want_serials = None;
            if let Some(pending) = state.pending.remove(&want) {
                #[cfg(feature = "measure")]
                if pending.priority == Priority::UserInitiated
                    && matches!(&answer, Ok(Reply { image: Some(Ok(_)), .. }))
                {
                    crate::measure::pictured();
                }
                serials.extend(pending.serials.iter().copied());
                want_serials = Some(pending.serials);
            }
            match answer {
                Ok(Reply { header, image, frames }) => {
                    state.headers.insert(want.key.clone(), (Ok(header), arriving));
                    if let Some(frames) = frames {
                        let asked = want_serials.unwrap_or_default();
                        // A widget that asked again at another size wants
                        // only these.
                        state.frames.retain(|kept, (_, serials)| {
                            kept.key != want.key
                                || !serials.iter().any(|serial| asked.contains(serial))
                        });
                        state.frames.insert(want, (frames, asked));
                        continue;
                    }
                    match (image, want.within) {
                        (Some(Ok(image)), Some(within)) => state.insert(want.key, within, image),
                        (Some(Err(failure)), _) => {
                            state.headers.insert(want.key, (Err(failure), arriving));
                        }
                        _ => {}
                    }
                }
                Err(failure) => {
                    if failure == Failure::Missing
                        && let Key::Asset(name) = &want.key
                    {
                        let folder = self.bundle.as_deref().map(|bundle| bundle.join("images"));
                        log::info(format_args!("no picture {name} in {folder:?}"));
                    }
                    state.headers.insert(want.key, (Err(failure), arriving));
                }
            }
        }
        state.evict(arriving);
        state.forget_headers();
        serials.sort_unstable();
        serials.dedup();
        serials
    }

    /// Takes back the queued work of widgets for which `alive` is false,
    /// before it starts: rows scrolled out of reach. Work that started is
    /// kept until it answers, so a widget that comes back waits on it
    /// rather than starting it again.
    pub(crate) fn withdraw_unless(&self, alive: impl Fn(u64) -> bool) {
        let mut state = self.state.borrow_mut();
        let mut gone = Vec::new();
        state.pending.retain(|_, pending| {
            pending.serials.retain(|&serial| alive(serial));
            if !pending.serials.is_empty() {
                return true;
            }
            let taken = pending
                .stage
                .compare_exchange(QUEUED, WITHDRAWN, Ordering::AcqRel, Ordering::Acquire)
                .is_ok();
            if taken {
                gone.push(pending.job);
            }
            !taken
        });
        if !gone.is_empty() {
            pool::pools().cpu.withdraw(&gone);
        }
        state.frames.retain(|_, (_, serials)| serials.iter().any(|&serial| alive(serial)));
        state.watched.retain(|&serial, _| alive(serial));
        state.failed.retain(|_, serials| {
            serials.retain(|&serial| alive(serial));
            !serials.is_empty()
        });
    }

    /// The work still queued or running.
    pub(crate) fn pending(&self) -> usize {
        self.state.borrow().pending.len()
    }

    /// Drops every picture not on screen, or every picture where
    /// `everything`, as a trim of the app's memory asks (section 5b's
    /// `TrimLevel`).
    pub(crate) fn trim(&self, everything: bool) {
        let mut state = self.state.borrow_mut();
        let mut freed = 0;
        for entries in state.entries.values_mut() {
            entries.retain(|entry| {
                let keep = !everything && Rc::strong_count(&entry.lease) > 1;
                if !keep {
                    freed += entry.image.bytes();
                }
                keep
            });
        }
        state.entries.retain(|_, entries| !entries.is_empty());
        state.used -= freed;
        state.frames.clear();
        for animation in state.animations.iter().filter_map(Weak::upgrade) {
            if everything || !animation.visible() {
                animation.shed();
            }
        }
    }

    /// The bytes that dropping every picture not on screen gives back.
    pub(crate) fn unseen(&self) -> usize {
        let state = self.state.borrow();
        let entries = state.entries.values().flatten();
        let stills = entries.filter(|entry| Rc::strong_count(&entry.lease) == 1);
        let animations = state.animations.iter().filter_map(Weak::upgrade);
        let hidden = animations.filter(|animation| !animation.visible());
        let waiting = state.frames.values().map(|(frames, _)| frames.bytes());
        stills.map(|entry| entry.image.bytes()).sum::<usize>()
            + hidden.map(|animation| animation.bytes()).sum::<usize>()
            + waiting.sum::<usize>()
    }

    /// The bytes the cache holds, with the animations that play and the
    /// frames waiting for their widget.
    pub(crate) fn used(&self) -> usize {
        self.state.borrow().total()
    }

    /// Queues `want` for `serial`, or adds `serial` to it, raising it to
    /// `nearness`. Returns whether the answer is there already, as it is
    /// where pictures are read at once.
    fn request(&self, source: &ImageSource, want: Want, serial: u64, nearness: Nearness) -> bool {
        let priority = nearness.priority();
        let mut state = self.state.borrow_mut();
        // A header read before need not be probed again.
        let known = match state.headers.get(&want.key) {
            Some((Ok(header), _)) => Some(*header),
            _ => None,
        };
        if let Some(pending) = state.pending.get_mut(&want) {
            if !pending.serials.contains(&serial) {
                pending.serials.push(serial);
            }
            if priority < pending.priority && pool::pools().cpu.raise(pending.job, priority, false)
            {
                pending.priority = priority;
            }
            return false;
        }
        let (within, animated) = (want.within, want.frames);
        let read =
            |read: Reader| -> Work { Box::new(move || decode(read, within, animated, known)) };
        let work = match source.source() {
            Source::Held(_) => return false,
            Source::Asset(name) => read(asset_reader(self.bundle.clone(), Arc::clone(name))),
            Source::Loaded(load) => read(load.reader()),
            Source::Drawn(picture) => {
                let ((width, height), draw) = (picture.size(), picture.drawer());
                Box::new(move || drawn(Header::still(width, height), within, draw))
            }
        };
        if let Some(AtOnce { until }) = self.at_once {
            if until.is_some_and(|until| Instant::now() >= until) {
                return false;
            }
            // The channel lives as long as these pictures, so it takes it.
            let _ = self.sender.send((want, work()));
            drop(state);
            self.arrived();
            return true;
        }
        let (sender, waker) = (self.sender.clone(), self.waker.borrow().clone());
        let answer_for = want.clone();
        let stage = Arc::new(AtomicU8::new(QUEUED));
        let started = Arc::clone(&stage);
        let job = move || {
            let start =
                started.compare_exchange(QUEUED, RUNNING, Ordering::AcqRel, Ordering::Acquire);
            if start.is_err() {
                return;
            }
            let answer = work();
            // An app that ended meanwhile has no one to hear it.
            let _ = sender.send((answer_for, answer));
            if let Some(waker) = waker {
                waker.wake();
            }
        };
        let job = pool::pools().cpu.push(priority, (), false, Box::new(job));
        state.pending.insert(want, Pending { job, priority, serials: vec![serial], stage });
        false
    }
}

impl State {
    /// The header of `key` if it is known, noting `serial` where it is a
    /// failure.
    fn remember(&mut self, key: &Key, serial: u64) -> Option<Result<Header, Failure>> {
        self.clock += 1;
        let clock = self.clock;
        let header = self.headers.get_mut(key).map(|(header, used)| {
            *used = clock;
            *header
        })?;
        if header.is_err() {
            self.note_failed(key, serial);
        }
        Some(header)
    }

    fn note_failed(&mut self, key: &Key, serial: u64) {
        let serials = self.failed.entry(key.clone()).or_default();
        if !serials.contains(&serial) {
            serials.push(serial);
        }
    }

    fn insert(&mut self, key: Key, within: (u16, u16), image: Image) {
        let entries = self.entries.entry(key).or_default();
        if entries.iter().any(|entry| entry.within == within) {
            return;
        }
        self.used += image.bytes();
        let shown = self.clock;
        entries.push(Entry { within, image, lease: Rc::default(), shown });
    }

    /// The bytes held: the stills, the frames waiting for their widget,
    /// and the animations that play.
    fn total(&self) -> usize {
        let waiting: usize = self.frames.values().map(|(frames, _)| frames.bytes()).sum();
        let playing: usize = self
            .animations
            .iter()
            .filter_map(Weak::upgrade)
            .map(|animation| animation.bytes())
            .sum();
        self.used + waiting + playing
    }

    /// Drops the pictures shown longest ago, none on screen and none shown
    /// since `spared`, then the frames ahead of animations out of sight,
    /// until the cache is within its budget.
    fn evict(&mut self, spared: u64) {
        self.animations.retain(|animation| animation.strong_count() > 0);
        let mut total = self.total();
        if total > self.budget {
            for animation in self.animations.iter().filter_map(Weak::upgrade) {
                if total <= self.budget {
                    break;
                }
                if !animation.visible() {
                    total -= animation.shed();
                }
            }
        }
        while total > self.budget {
            let oldest = self
                .entries
                .iter()
                .flat_map(|(key, entries)| {
                    entries.iter().enumerate().map(move |(place, entry)| (key, place, entry))
                })
                .filter(|(.., entry)| Rc::strong_count(&entry.lease) == 1 && entry.shown < spared)
                .min_by_key(|(.., entry)| entry.shown)
                .map(|(key, place, _)| (key.clone(), place));
            let Some((key, place)) = oldest else { return };
            let Some(entries) = self.entries.get_mut(&key) else { return };
            let entry = entries.swap_remove(place);
            self.used -= entry.image.bytes();
            total -= entry.image.bytes();
            if entries.is_empty() {
                self.entries.remove(&key);
            }
        }
    }

    /// Forgets the headers used longest ago past [`HEADERS`], keeping those
    /// of sources with pictures cached or work pending.
    fn forget_headers(&mut self) {
        if self.headers.len() <= HEADERS {
            return;
        }
        let busy: Vec<&Key> = self.pending.keys().map(|want| &want.key).collect();
        let mut idle: Vec<(u64, Key)> = self
            .headers
            .iter()
            .filter(|(key, _)| !self.entries.contains_key(*key) && !busy.contains(key))
            .map(|(key, (_, used))| (*used, key.clone()))
            .collect();
        idle.sort_unstable_by_key(|(used, _)| *used);
        let excess = self.headers.len() - HEADERS;
        for (_, key) in idle.into_iter().take(excess) {
            self.headers.remove(&key);
            self.failed.remove(&key);
        }
    }
}

/// The name `source` is cached by; none for a held picture.
fn key(source: &ImageSource) -> Option<Key> {
    match source.source() {
        Source::Held(_) => None,
        Source::Asset(name) => Some(Key::Asset(Arc::clone(name))),
        Source::Loaded(load) => Some(Key::Loaded(load.key().to_owned())),
        Source::Drawn(draw) => Some(Key::Drawn(draw.key().to_owned())),
    }
}

/// What the person knows the picture of `source` as.
fn name(source: &ImageSource) -> String {
    match source.source() {
        Source::Held(_) => String::new(),
        Source::Asset(name) => name.to_string(),
        Source::Loaded(load) => load.name(),
        Source::Drawn(draw) => draw.key().to_owned(),
    }
}

fn shown(entry: &Entry) -> Shown {
    Shown { image: entry.image.clone(), _lease: Rc::clone(&entry.lease) }
}

/// Draws a picture that no file holds, for a job.
fn drawn(header: Header, within: Option<(u16, u16)>, draw: Drawer) -> Answer {
    let image = within.map(|(width, height)| {
        let (width, height) = header.size_within(width, height);
        let image = draw(width, height);
        image.prepare();
        Ok(image)
    });
    Ok(Reply { header, image, frames: None })
}

/// Reads and decodes a picture on a pool thread: its header, unless it is
/// `known`, and the picture within `within` where given, converted for
/// drawing.
fn decode(
    read: Reader,
    within: Option<(u16, u16)>,
    animated: bool,
    known: Option<Header>,
) -> Answer {
    let bytes = read()?;
    let header = match known {
        Some(header) => header,
        None => probe(&bytes).map_err(Failure::Image)?,
    };
    if animated {
        let frames = Frames::new(Arc::from(bytes), within).map_err(Failure::Image)?;
        return Ok(Reply { header, image: None, frames: Some(frames) });
    }
    let image = within.map(|(width, height)| {
        let image = Image::decode_within(&bytes, width, height).map_err(Failure::Image)?;
        image.prepare();
        Ok(image)
    });
    Ok(Reply { header, image, frames: None })
}

/// Reads the bundle picture `name` from `bundle`'s `images` folder.
pub(crate) fn asset_reader(bundle: Option<PathBuf>, name: Arc<str>) -> Reader {
    Box::new(move || {
        let folder = bundle.ok_or(Failure::Missing)?.join("images");
        // A name is a file's, never a path out of the folder.
        if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
            return Err(Failure::Missing);
        }
        if Path::new(&*name).extension().is_some() {
            return read_capped(&folder.join(&*name))?.ok_or(Failure::Missing);
        }
        for extension in EXTENSIONS {
            if let Some(bytes) = read_capped(&folder.join(format!("{name}.{extension}")))? {
                return Ok(bytes);
            }
        }
        Err(Failure::Missing)
    })
}

/// The bytes of the file at `path`, `None` where there is none, checked
/// against [`Limits::FILE_BYTES`] before they are read.
fn read_capped(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failure::Unreadable),
    };
    let length = file.metadata().map_err(|_| Failure::Unreadable)?.len();
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    if length > Limits::FILE_BYTES {
        return Err(Failure::Image(ImageError::TooLarge));
    }
    let mut bytes = Vec::with_capacity(length);
    // A file that grew since is cut at the limit, and fails as damaged.
    let cap = u64::try_from(Limits::FILE_BYTES).unwrap_or(u64::MAX) + 1;
    file.by_ref().take(cap).read_to_end(&mut bytes).map_err(|_| Failure::Unreadable)?;
    if bytes.len() > Limits::FILE_BYTES {
        return Err(Failure::Image(ImageError::TooLarge));
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests;
