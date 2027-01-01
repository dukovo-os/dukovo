// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `poll` (Phase 8, radix-process(2)): waits until one of many
//! capabilities is ready, as POSIX's `poll` and `ppoll`.
//!
//! The entries are copied in (onto the kernel stack, for up to
//! [`ON_STACK`] of them), then each slot is looked at: a pipe's end
//! or a terminal's side says what it is ready for
//! ([`crate::fs::pipe::Pipe::events`], [`crate::fs::tty::Handle::events`]),
//! a notification is readable while bits are set, other files and
//! directories are always ready, and an empty slot is invalid. Up to as
//! many slots as a CPU's capability cache holds are found through it
//! ([`objects::find_object`]); more would miss it and take their space's
//! lock one by one, so they are looked at with that lock taken once for
//! them all, and each object borrowed from it ([`look_space`], ADR 0354).
//! An object whose look may wait for a lock of its own, as a network
//! socket's does, is held and looked at with the space's lock let go. If none is
//! ready, and the poll may wait, the thread holds the objects its entries
//! designate, as Linux's `poll` holds its files (a slot closed meanwhile
//! does not change what it waits for), adds itself to the pollers of each
//! ([`Polled`]), and sleeps until one of them changes: whatever a poll
//! looks at calls [`Polled::changed`] after it changes, which tells each
//! thread polling it to look again and wakes it. A woken poller does not
//! know which of its objects changed, so it looks at them all again, as
//! Linux's does. A change wakes only the threads that poll what changed,
//! and a change to what nobody polls, such as a pipe that is only read and
//! written, wakes nobody (ADR 0558). A change that only made room to
//! write, as a read from a pipe does, wakes only the threads whose entry
//! asks whether the object can be written ([`Polled::made_room_by_rmw`],
//! ADR 0830): nothing else a poll waits for can have come of it.
//!
//! No wake-up is lost between a poller's look and its sleep: a poller
//! adds itself to each object's [`Polled`], then clears its flag
//! ([`crate::user::UserThread`]'s `poll_changed`), before it looks, and
//! [`Polled::changed`] reads the object's count of pollers after the
//! change, each with a full barrier between, so either the poller sees the
//! change or the change sees the poller, sets its flag and wakes it; a
//! wake that comes before the sleep makes the sleep return at once. A
//! notification, whose word changes by a read-modify-write that is already
//! such a barrier, skips the extra one ([`Polled::changed_by_rmw`]), as do
//! a pipe and an event queue, which have just taken one to wake their own
//! waiters. The TLA+ model `kernel/radix/tla/Poll.tla` checks this. A
//! change that only made room reads the count of the pollers that ask for
//! writing, which is stored with the other, and the argument holds for
//! those pollers as it does for all.
//!
//! A [`Polled`] also holds the event queues' watches of its object
//! (radix-event-queue(2), `crate::user::queue`): a change queues each of
//! them for a look by its queue, with the same barrier, so that a queue
//! looks only at what changed, and nothing else wakes.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use radix_abi::errors::Kernel;
use radix_abi::process::{PollArgs, PollEntry, PollEvents, PollFlags};
use radix_cap::{SlotRef, SpaceId};
use radix_hal::UserMode;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{SpinLock, barrier};

use super::kmalloc;
use super::signal::{self, Restart, interrupted};
use crate::fs::FileObject;
use crate::sched::{self, ThreadRef};
use crate::user::notify::Notification;
use crate::user::objects::{self, Object, Peeked};
use crate::user::queue::EventQueue;
use crate::user::queue::{self, WatchRef};
use crate::user::{Result, UserRef, error};
use crate::{Arch, caps};

/// There is data to read, or the end of a stream.
pub const READABLE: u16 = PollEvents::READABLE.0 as u16;
/// A write would not wait.
pub const WRITABLE: u16 = PollEvents::WRITABLE.0 as u16;
/// An error: a pipe no end reads, a terminal that hung up.
pub const ERROR: u16 = PollEvents::ERROR.0 as u16;
/// The other end has gone.
pub const HANG_UP: u16 = PollEvents::HANG_UP.0 as u16;
/// The slot holds no capability.
pub const INVALID: u16 = PollEvents::INVALID.0 as u16;
/// A stream socket reads no more: Linux's POLLRDHUP (ADR 0612).
pub const READ_HANG_UP: u16 = PollEvents::READ_HANG_UP.0 as u16;

/// The events reported whether asked for or not.
const ALWAYS: u16 = ERROR | HANG_UP | INVALID;

/// The most entries one call takes: as many as Linux's default limit of
/// open files allows.
pub const ENTRIES_MAX: u32 = 4096;

/// What a poll may look at keeps one of these: the threads polling it,
/// which its changes wake, and the event queues' watches of it, which its
/// changes queue.
pub struct Polled {
    /// How many threads `lists` holds, so that a change to what nobody
    /// polls takes no lock.
    pollers: AtomicUsize,
    /// How many of those ask whether the object can be written, which a
    /// change that only made room may make ready, likewise.
    polled_writes: AtomicUsize,
    /// How many watches `lists` holds, likewise.
    watched: AtomicUsize,
    /// How many of those watch for writing, which a change that only
    /// empties the object may make ready (ADR 0777), likewise.
    watched_writes: AtomicUsize,
    /// Taken with interrupts masked: the keyboard's and the mouse's
    /// change in their interrupt handlers.
    lists: SpinLock<Lists>,
}

/// Whom a change to a [`Polled`]'s object reaches.
struct Lists {
    /// The threads waiting in `poll` for it to change, once for each time
    /// a poll names it.
    pollers: Vec<Poller, Kmalloc>,
    /// The watches, with those whose queue has deleted them until the
    /// next one is added.
    watches: Vec<WatchRef, Kmalloc>,
}

/// A thread waiting in `poll` for a [`Polled`]'s object to change.
struct Poller {
    thread: ThreadRef,
    /// Whether its entry asks whether the object can be written.
    writes: bool,
}

impl Polled {
    /// Nobody polls or watches it yet.
    pub const fn new() -> Polled {
        Polled {
            pollers: AtomicUsize::new(0),
            polled_writes: AtomicUsize::new(0),
            watched: AtomicUsize::new(0),
            watched_writes: AtomicUsize::new(0),
            lists: SpinLock::new(Lists {
                pollers: Vec::new_in(HEAP.with(Flags::MAY_SLEEP)),
                watches: Vec::new_in(HEAP.with(Flags::MAY_SLEEP)),
            }),
        }
    }

    /// It has changed: the threads polling it look again, and the queues
    /// watching it look at it. Costs a barrier and two loads while nobody
    /// polls or watches it.
    pub fn changed(&self) {
        barrier::full();
        self.changed_by_rmw();
    }

    /// As [`Polled::changed`], for a change already ordered before what
    /// it reads as the barrier would order it: one made by a sequentially
    /// consistent read-modify-write that pollers read with sequentially
    /// consistent loads (a notification's word), or one its caller took a
    /// full barrier after (`WaitCount::wake_all`'s, for a pipe and an
    /// event queue). Only two loads while nobody polls or watches it.
    pub fn changed_by_rmw(&self) {
        self.changed_over(0);
    }

    /// As [`Polled::changed_by_rmw`], for an event queue, over as many
    /// others as `depth` says at the most, whose own change may be what
    /// changed it: their `Polled`s' locks are then held (ADR 1402).
    pub fn changed_over(&self, depth: u8) {
        if self.pollers.load(Ordering::SeqCst) == 0 && self.watched.load(Ordering::SeqCst) == 0 {
            return;
        }
        let lists = self.lists.lock_irq_nested(depth);
        for poller in &lists.pollers {
            wake_poller(&poller.thread);
        }
        // An exclusive watch (epoll's EPOLLEXCLUSIVE, ADR 0612) is queued
        // only until one of them is queued where a thread waits to take
        // it: the change wakes one of their waiters, not all.
        let mut taken = false;
        for watch in &lists.watches {
            if !watch.is_exclusive() {
                queue::changed(watch);
            } else if !taken {
                taken = queue::changed(watch);
            }
        }
    }

    /// As [`Polled::changed_by_rmw`], for a change that only took away
    /// some of what the object held, as a read from a pipe does: of what
    /// a poll waits for, only room to write can have come of it, so of
    /// the pollers only those that ask for writing look again (ADR 0830).
    /// A thread that waits for the other end of a socket to write is not
    /// woken each time that end reads. The watches all look: one for
    /// reading reports a read that leaves bytes (ADR 0777). Two loads
    /// while no poller asks for writing and nothing watches.
    pub fn made_room_by_rmw(&self) {
        if self.polled_writes.load(Ordering::SeqCst) == 0
            && self.watched.load(Ordering::SeqCst) == 0
        {
            return;
        }
        let lists = self.lists.lock_irq();
        wake_writers(&lists);
        for watch in &lists.watches {
            queue::changed(watch);
        }
    }

    /// As [`Polled::made_room_by_rmw`], for a change that took away what
    /// made the object readable, leaving it unreadable: a read that took
    /// a pipe's last byte while some end still writes it (ADR 0777).
    /// Only for an object whose watches for reading nothing else makes
    /// ready: such a watch would look and find nothing to report, and the
    /// change that next makes the object readable reaches it, so of the
    /// watches too only those for writing look again. Two loads while
    /// there are none.
    pub fn emptied_by_rmw(&self) {
        if self.polled_writes.load(Ordering::SeqCst) == 0
            && self.watched_writes.load(Ordering::SeqCst) == 0
        {
            return;
        }
        let lists = self.lists.lock_irq();
        wake_writers(&lists);
        for watch in lists.watches.iter().filter(|watch| !watch.watches_reads()) {
            queue::changed(watch);
        }
    }

    /// Calls `each` with each of its watches, with their lock held, over
    /// `depth` others' as in [`Polled::changed_over`].
    pub fn each_watch(&self, depth: u8, each: &mut dyn FnMut(&WatchRef)) {
        self.lists.lock_irq_nested(depth).watches.iter().for_each(each);
    }

    /// Adds `watch` to its watches, which its changes queue from then on,
    /// and lets go of those whose queue deleted them: a watch's last
    /// reference frees memory and gives back its charge, nothing more, so
    /// it may go with the lock held.
    ///
    /// # Errors
    ///
    /// no_memory when there is no room for one more.
    pub fn watch(&self, watch: &WatchRef) -> Result<()> {
        let tidy = |watches: &mut Vec<WatchRef, Kmalloc>| watches.retain(|held| !held.is_deleted());
        self.push(|lists| &mut lists.watches, Polled::count_watches, watch.clone(), tidy)?;
        self.give_room_back();
        Ok(())
    }

    /// Lets go of its watches, for good: what they watch has gone.
    pub fn let_go(&self) {
        let watches = {
            let mut lists = self.lists.lock_irq();
            let none = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
            let watches = core::mem::replace(&mut lists.watches, none);
            self.count_watches(&lists);
            watches
        };
        drop(watches);
    }

    /// Takes `watch` out of its watches, if it is there: its queue has
    /// deleted it.
    pub fn unwatch(&self, watch: &WatchRef) {
        let taken = {
            let mut lists = self.lists.lock_irq();
            let at = lists.watches.iter().position(|held| WatchRef::ptr_eq(held, watch));
            let taken = at.map(|at| lists.watches.swap_remove(at));
            self.count_watches(&lists);
            taken
        };
        drop(taken);
        self.give_room_back();
    }

    /// Gives back most of the room for its watches, if they were many and
    /// few are left: nobody is charged for room that no watch is in.
    fn give_room_back(&self) {
        let is_wide = |held: &Vec<WatchRef, Kmalloc>| {
            held.capacity() > 64 && held.len() < held.capacity() / 4
        };
        let want = {
            let lists = self.lists.lock_irq();
            if !is_wide(&lists.watches) {
                return;
            }
            lists.watches.len() * 2
        };
        let mut room = Vec::new_in(kmalloc());
        if room.try_reserve_exact(want).is_err() {
            return;
        }
        {
            let mut lists = self.lists.lock_irq();
            if !is_wide(&lists.watches) || lists.watches.len() > room.capacity() {
                return;
            }
            while let Some(kept) = lists.watches.pop() {
                // There is room for all, as was just looked at.
                let _ = room.push_within_capacity(kept);
            }
            core::mem::swap(&mut lists.watches, &mut room);
        }
        drop(room);
    }

    /// Adds `thread`, about to wait in `poll`, to its pollers, which its
    /// changes wake from then on: all of them, or with `writes`, for an
    /// entry that asks whether the object can be written, those that
    /// only made room too.
    ///
    /// # Errors
    ///
    /// no_memory when there is no room for one more.
    fn add_poller(&self, thread: &ThreadRef, writes: bool) -> Result<()> {
        let poller = Poller { thread: thread.clone(), writes };
        self.push(|lists| &mut lists.pollers, Polled::count_pollers, poller, |_| {})
    }

    /// Takes `thread` off its pollers, once: its poll has looked for the
    /// last time. A poll that names the object in several entries takes
    /// itself off once for each, so which of them goes first is all the
    /// same.
    fn remove_poller(&self, thread: &ThreadRef) {
        let taken = {
            let mut lists = self.lists.lock_irq();
            let at = lists.pollers.iter().position(|held| ThreadRef::ptr_eq(&held.thread, thread));
            let taken = at.map(|at| lists.pollers.swap_remove(at));
            // No change needs to reach the poll any more: a count read
            // high a moment longer costs a look at the list.
            let writes = lists.pollers.iter().filter(|poller| poller.writes).count();
            self.polled_writes.store(writes, Ordering::Relaxed);
            self.pollers.store(lists.pollers.len(), Ordering::Relaxed);
            taken
        };
        drop(taken);
    }

    /// Stores how many pollers `lists` holds, and how many of them ask
    /// for writing.
    fn count_pollers(&self, lists: &Lists) {
        let writes = lists.pollers.iter().filter(|poller| poller.writes).count();
        self.polled_writes.store(writes, Ordering::SeqCst);
        self.pollers.store(lists.pollers.len(), Ordering::SeqCst);
    }

    /// Stores how many watches `lists` holds, and how many of them watch
    /// for writing.
    fn count_watches(&self, lists: &Lists) {
        let writes = lists.watches.iter().filter(|watch| !watch.watches_reads()).count();
        self.watched_writes.store(writes, Ordering::SeqCst);
        self.watched.store(lists.watches.len(), Ordering::SeqCst);
    }

    /// Pushes `item` onto the list that `list` picks, once `tidy` has let
    /// go of what that list no longer needs, and has `count` store the
    /// lists' new counts, all with the lock held. Room is made with the
    /// lock let go, as memory is never allocated under a spin lock, and
    /// kept: a list that has grown for its object's pollers or watches
    /// does not allocate again for as many.
    ///
    /// # Errors
    ///
    /// no_memory when there is no room for one more.
    fn push<T>(
        &self,
        list: fn(&mut Lists) -> &mut Vec<T, Kmalloc>,
        count: fn(&Polled, &Lists),
        item: T,
        tidy: fn(&mut Vec<T, Kmalloc>),
    ) -> Result<()> {
        let mut room: Vec<T, Kmalloc> = Vec::new_in(kmalloc());
        loop {
            let mut lists = self.lists.lock_irq();
            let held = list(&mut lists);
            tidy(held);
            if held.len() == held.capacity() && room.capacity() > held.len() {
                while let Some(kept) = held.pop() {
                    // `room` holds more than `held` did.
                    let _ = room.push_within_capacity(kept);
                }
                core::mem::swap(held, &mut room);
            }
            if held.len() < held.capacity() {
                // Checked just above.
                let _ = held.push_within_capacity(item);
                count(self, &lists);
                return Ok(());
            }
            let want = held.len().saturating_mul(2).max(2);
            drop(lists);
            room = Vec::new_in(kmalloc());
            room.try_reserve_exact(want).map_err(|_| error(Kernel::NoMemory))?;
        }
    }
}

/// Tells the pollers of `lists` that ask for writing to look again, with
/// the lists' lock held: their object has room it had not.
fn wake_writers(lists: &Lists) {
    for poller in lists.pollers.iter().filter(|poller| poller.writes) {
        wake_poller(&poller.thread);
    }
}

/// Tells `thread`, which polls an object that has changed, to look again,
/// and wakes it, unless a change has told it already since its last look.
fn wake_poller(thread: &ThreadRef) {
    if let Some(user) = thread.user()
        && !user.poll_changed.swap(true, Ordering::SeqCst)
    {
        sched::wake(thread);
    }
}

/// Calls `each` with what `object` keeps for its pollers: a pipe end's
/// pipe, a Unix socket's own and both pipes of its connection or its
/// listener, its own for a network socket, a terminal, the kernel log or
/// an input file's reader, a notification, or an event queue.
pub(crate) fn polled_by(object: &Object, each: &mut dyn FnMut(&Polled)) {
    match object {
        Object::File(file) => {
            if let Some(end) = file.pipe_end() {
                each(end.pipe().polled());
            } else if let Some(socket) = file.socket() {
                socket.polled(each);
            } else if let Some(socket) = file.inet() {
                socket.polled(each);
            } else if let Some(handle) = file.tty_handle() {
                each(handle.polled());
            } else if let Some(watches) = file.watch_file() {
                each(watches.polled());
            } else if file.is_kmsg() {
                each(&crate::fs::kmsg::POLLED);
            } else if file.is_input() {
                crate::input::polled(file, each);
            } else if file.fuse_channel().is_some() {
                each(&crate::fs::fuse::POLLED);
            } else if file.is_tunnel() {
                each(&crate::fs::tunnel::POLLED);
            } else if file.is_capture() {
                each(&crate::fs::capture::POLLED);
            } else if file.is_audio() {
                each(&crate::audio::POLLED);
            } else if file.is_crashes() {
                each(&crate::fs::crashes::POLLED);
            } else if file.is_display() {
                each(crate::display::polled(file));
            } else if file.is_device_changes() {
                each(crate::fs::device_changes::DEVICES.polled());
            } else if file.is_supply_changes() {
                each(crate::fs::device_changes::SUPPLIES.polled());
            } else if file.is_ipmi() {
                each(&crate::fs::ipmi::POLLED);
            } else if file.is_tpm() {
                each(&crate::fs::tpm::POLLED);
            } else if file.usb_packets().is_some() {
                each(&crate::fs::usb_packets::POLLED);
            // The kernel's own files (ADR 0613).
            } else if let Some(counter) = file.counter() {
                each(counter.polled());
            } else if let Some(timer) = file.timer_file() {
                each(timer.polled());
            } else if file.signal_file().is_some() {
                crate::fs::signal_file::SignalFile::polled(each);
            } else if let Some(process) = file.process_file() {
                process.polled(each);
            }
        }
        Object::Notification(notification) => each(notification.polled()),
        Object::EventQueue(queue) => each(queue.polled()),
        // Always ready, or never.
        _ => {}
    }
}

/// Keeps a thread among the pollers of `objects` while it lives: in each
/// [`Polled`] that [`polled_by`] names for them.
struct Polling<'a> {
    objects: &'a [Option<Object>],
    thread: ThreadRef,
    /// How many of those [`Polled`]s, in [`polled_by`]'s order, hold it.
    added: usize,
}

impl<'a> Polling<'a> {
    /// Adds `thread` to the pollers of each of `objects`, which the
    /// poll's `entries` name in the same order.
    ///
    /// # Errors
    ///
    /// no_memory when the pollers of one have no room for one more; the
    /// thread is then taken off those it was added to.
    fn new(
        objects: &'a [Option<Object>],
        entries: &[u8],
        thread: ThreadRef,
    ) -> Result<Polling<'a>> {
        let mut polling = Polling { objects, thread, added: 0 };
        let mut failed = None;
        for (object, entry) in objects.iter().zip(entries_of(entries)) {
            let Some(object) = object else { continue };
            let writes = entry_of(*entry).1 & WRITABLE != 0;
            polled_by(object, &mut |polled| {
                if failed.is_none() {
                    match polled.add_poller(&polling.thread, writes) {
                        Ok(()) => polling.added += 1,
                        Err(status) => failed = Some(status),
                    }
                }
            });
            if let Some(status) = failed {
                return Err(status);
            }
        }
        Ok(polling)
    }
}

impl Drop for Polling<'_> {
    fn drop(&mut self) {
        let mut left = self.added;
        for object in self.objects.iter().flatten() {
            if left == 0 {
                break;
            }
            polled_by(object, &mut |polled| {
                if left > 0 {
                    left -= 1;
                    polled.remove_poller(&self.thread);
                }
            });
        }
    }
}

/// An entry's descriptor, and the events it asks for.
fn entry_of(entry: [u8; PollEntry::SIZE]) -> (i32, u16) {
    let fd = i32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
    let events =
        u16::from_le_bytes([entry[PollEntry::OFFSET_EVENTS], entry[PollEntry::OFFSET_EVENTS + 1]]);
    (fd, events)
}

/// The events an entry held found when it was copied in.
fn found_of(entry: [u8; PollEntry::SIZE]) -> u16 {
    u16::from_le_bytes([entry[PollEntry::OFFSET_FOUND], entry[PollEntry::OFFSET_FOUND + 1]])
}

fn entries_of(entries: &[u8]) -> core::slice::Iter<'_, [u8; PollEntry::SIZE]> {
    entries.as_chunks::<{ PollEntry::SIZE }>().0.iter()
}

/// The slot of descriptor `fd`, which is not negative, past `base`; `None`
/// past the last slot there can be.
fn slot_of(base: u32, fd: i32) -> Option<u32> {
    base.checked_add(fd as u32)
}

/// What slot `slot` of `cspace` is ready for, among `events` and those
/// always reported.
fn slot_events(cspace: SpaceId, slot: u32, events: u16) -> u16 {
    let found = match objects::find_object(cspace, slot) {
        Some(object) => events_of(&object),
        // An empty slot, no kernel object (a memory capability), or
        // released since the capability was found.
        None => INVALID,
    };
    found & (events | ALWAYS)
}

/// What `object` is ready for.
pub(crate) fn events_of(object: &Object) -> u16 {
    match object {
        Object::File(file) => file_events(file),
        Object::Directory(_) => READABLE | WRITABLE,
        Object::Notification(notification) => notification_events(notification),
        Object::EventQueue(queue) => queue_events(queue),
        _ => 0,
    }
}

/// What `file` is ready for.
fn file_events(file: &FileObject) -> u16 {
    if let Some(events) = file_events_now(file) {
        events
    } else if let Some(socket) = file.inet() {
        socket.events()
    } else if file.is_kmsg() {
        crate::fs::kmsg::events(file) | WRITABLE
    } else if file.is_input() {
        crate::input::events(file)
    } else if file.fuse_channel().is_some() {
        crate::fs::fuse::events(file)
    } else if file.is_tunnel() {
        crate::fs::tunnel::events(file)
    } else if file.is_capture() {
        crate::fs::capture::events(file)
    } else if file.is_audio() {
        crate::audio::events(file)
    } else if file.is_crashes() {
        crate::fs::crashes::events(file)
    } else if file.is_display() {
        crate::display::events(file)
    } else if file.is_device_changes() {
        crate::fs::device_changes::DEVICES.events(file)
    } else if file.is_supply_changes() {
        crate::fs::device_changes::SUPPLIES.events(file)
    } else if file.is_ipmi() {
        crate::fs::ipmi::events(file)
    } else if file.is_tpm() {
        crate::fs::tpm::events(file)
    } else if let Some(opened) = file.usb_packets() {
        crate::fs::usb_packets::events(opened)
    // The kernel's own files (ADR 0613).
    } else if let Some(counter) = file.counter() {
        counter.events()
    } else if let Some(timer) = file.timer_file() {
        timer.events()
    } else if let Some(signals) = file.signal_file() {
        signals.events()
    } else if let Some(process) = file.process_file() {
        process.events()
    } else {
        READABLE | WRITABLE
    }
}

/// What `file` is ready for, if a look finds it without waiting for a
/// lock: a pipe's end, a Unix socket and a terminal's side keep it in
/// atomics and behind spin locks ([`FileObject::polls_now`]), and a file
/// or directory of a filesystem is always ready. `None` for every other
/// kind, whose look may wait for a lock (a network socket's, an audio
/// output's) and so must not be done with a capability space locked
/// ([`look_space`]).
fn file_events_now(file: &FileObject) -> Option<u16> {
    if file.is_special() { file.at.node.poll_events() } else { Some(READABLE | WRITABLE) }
}

/// What `notification` is ready for: readable while bits are set.
fn notification_events(notification: &Notification) -> u16 {
    let (set, closed) = notification.peek();
    (if set { READABLE } else { 0 }) | (if closed { HANG_UP } else { 0 })
}

/// What `queue` is ready for: readable while a wait on it would report
/// something. The look may wait for the queue's lock.
fn queue_events(queue: &EventQueue) -> u16 {
    if queue.is_ready() { READABLE } else { 0 }
}

/// What an object borrowed from a locked space is ready for, if a look
/// finds it without waiting for a lock ([`file_events_now`]).
fn peeked_events(peeked: Peeked<'_>) -> Option<u16> {
    Some(match peeked {
        Peeked::Empty => INVALID,
        Peeked::Ready => READABLE | WRITABLE,
        Peeked::File(file) => return file.at.node.poll_events(),
        Peeked::Notification(notification) => notification_events(notification),
        Peeked::Later => return None,
        Peeked::Other => 0,
    })
}

/// Looks at every entry's slot, writing the events found in `found`;
/// returns how many found any.
fn look(cspace: SpaceId, base: u32, entries: &[u8], found: &mut [u16]) -> u32 {
    if found.len() > objects::CACHED {
        return look_space(cspace, base, entries, found);
    }
    let mut ready = 0;
    for (entry, found) in entries_of(entries).zip(found.iter_mut()) {
        let (fd, events) = entry_of(*entry);
        *found = if fd < 0 {
            0
        } else {
            match slot_of(base, fd) {
                Some(slot) => slot_events(cspace, slot, events),
                None => INVALID,
            }
        };
        ready += u32::from(*found != 0);
    }
    ready
}

/// How many objects whose look waits for a lock [`look_space`] holds at a
/// time, to look at once the space's lock is let go.
const LATER: usize = 8;

/// [`look`], for more entries than a CPU's capability cache holds, which
/// would miss on most of them and take the space's lock for each (ADR
/// 0354). The lock is taken once, and each entry's object borrowed from
/// it ([`objects::peek`]), with neither a lock nor a reference of its own.
/// An object whose look may wait for a lock ([`file_events_now`]) is held
/// instead, up to [`LATER`] of them; then the space's lock goes while they
/// are looked at, and is taken again for the entries after them.
fn look_space(cspace: SpaceId, base: u32, entries: &[u8], found: &mut [u16]) -> u32 {
    let entries = entries_of(entries).as_slice();
    let mut next = 0;
    while next < found.len() {
        let mut later: [Option<(usize, Object)>; LATER] = [const { None }; LATER];
        let looked = caps::in_space(cspace, |space| {
            let mut held = 0;
            while next < found.len() && held < LATER {
                let (fd, events) = entry_of(entries[next]);
                found[next] = if fd < 0 {
                    0
                } else if let Some(slot) = slot_of(base, fd) {
                    let at = SlotRef::new(cspace, slot);
                    match peeked_events(objects::peek(space, at)) {
                        Some(found) => found & (events | ALWAYS),
                        None => match objects::find_locked(space, at) {
                            Some(object) => {
                                later[held] = Some((next, object));
                                held += 1;
                                0
                            }
                            None => INVALID,
                        },
                    }
                } else {
                    INVALID
                };
                next += 1;
            }
        });
        if looked.is_err() {
            // The space has gone with its process: no slot holds anything.
            for (entry, found) in entries[next..].iter().zip(&mut found[next..]) {
                *found = if entry_of(*entry).0 < 0 { 0 } else { INVALID };
            }
            break;
        }
        for (at, object) in later.iter().flatten() {
            let (_, events) = entry_of(entries[*at]);
            found[*at] = events_of(object) & (events | ALWAYS);
        }
    }
    found.iter().map(|&found| u32::from(found != 0)).sum()
}

/// Holds in `held` the object each entry's slot names, for a poll that
/// waits, writing INVALID in `found` for each slot emptied since the first
/// look; returns how many were. More entries than a CPU's capability cache
/// holds are found with their space's lock taken once ([`look_space`]).
fn hold(
    cspace: SpaceId,
    base: u32,
    entries: &[u8],
    held: &mut [Option<Object>],
    found: &mut [u16],
) -> u32 {
    let many = found.len() > objects::CACHED;
    let mut each = |find: &mut dyn FnMut(u32) -> Option<Object>| {
        let mut emptied = 0;
        for ((entry, held), found) in entries_of(entries).zip(held.iter_mut()).zip(found.iter_mut())
        {
            let (fd, _) = entry_of(*entry);
            if fd < 0 {
                continue;
            }
            *held = slot_of(base, fd).and_then(&mut *find);
            if held.is_none() {
                *found = INVALID;
                emptied += 1;
            }
        }
        emptied
    };
    if !many {
        return each(&mut |slot| objects::find_object(cspace, slot));
    }
    caps::in_space(cspace, |space| {
        each(&mut |slot| objects::find_locked(space, SlotRef::new(cspace, slot)))
    })
    // The space has gone with its process: no slot holds anything.
    .unwrap_or_else(|_| each(&mut |_| None))
}

/// As [`look`], at the objects `held` for the entries (none for one left
/// out).
fn look_held(held: &[Option<Object>], entries: &[u8], found: &mut [u16]) -> u32 {
    let mut ready = 0;
    for ((entry, object), found) in entries_of(entries).zip(held).zip(found.iter_mut()) {
        let (_, events) = entry_of(*entry);
        *found = object.as_ref().map_or(0, |object| events_of(object) & (events | ALWAYS));
        ready += u32::from(*found != 0);
    }
    ready
}

/// The most entries a call keeps on its kernel stack; a call with more
/// copies them into the heap.
pub(crate) const ON_STACK: usize = 8;

/// `poll`, for `user`'s thread.
#[inline(never)]
pub fn poll(user: &UserRef, a: PollArgs) -> Result<u32> {
    if a.count > ENTRIES_MAX {
        return Err(Kernel::InvalidArgument.status(1));
    }
    let count = a.count as usize;
    let len = count * PollEntry::SIZE;
    if !radix_ipc::range::user_bytes(a.entries, len as u64) {
        return Err(error(Kernel::BadAddress));
    }
    let mut entries_here = [0u8; ON_STACK * PollEntry::SIZE];
    let mut found_here = [0u16; ON_STACK];
    let mut entries_heap: Vec<u8, Kmalloc>;
    let mut found_heap: Vec<u16, Kmalloc> = Vec::new_in(kmalloc());
    let (entries, found): (&mut [u8], &mut [u16]) = if count <= ON_STACK {
        (&mut entries_here[..len], &mut found_here[..count])
    } else {
        let no_memory = |_| error(Kernel::NoMemory);
        entries_heap = radix_mm::bytes::zeroed(len, kmalloc()).map_err(no_memory)?;
        found_heap.try_reserve_exact(count).map_err(no_memory)?;
        while found_heap.len() < count {
            // Room was reserved above.
            let _ = found_heap.push_within_capacity(0);
        }
        (&mut entries_heap, &mut found_heap)
    };
    if !Arch::copy_from_user(entries, a.entries) {
        return Err(error(Kernel::BadAddress));
    }
    let ready = poll_entries(user, &a, entries, found)?;
    // An array polled again mostly holds what it found last time, as an
    // entry left as ready or as idle as it was: only events that differ
    // from what an entry held are written, and nothing at all, not even
    // to a page shared until written, when none do.
    for (i, (entry, found)) in entries_of(entries).zip(found.iter()).enumerate() {
        if found_of(*entry) == *found {
            continue;
        }
        let at = a.entries + (i * PollEntry::SIZE + PollEntry::OFFSET_FOUND) as u64;
        if !Arch::copy_to_user(at, &found.to_le_bytes()) {
            return Err(error(Kernel::BadAddress));
        }
    }
    Ok(ready)
}

/// `poll` of `entries`, in the kernel's memory, as `a` says (its
/// `entries` and `count` aside): writes what each is ready for in `found`
/// (all 0 to begin with) and returns how many are. The Linux table
/// (ADR 0610) calls it with entries it made from a program's.
pub(crate) fn poll_entries(
    user: &UserRef,
    a: &PollArgs,
    entries: &[u8],
    found: &mut [u16],
) -> Result<u32> {
    debug_assert_eq!(entries.len(), found.len() * PollEntry::SIZE);
    let cspace = user.process.cspace();
    // A wait with a timeout takes the end that its call kept, if it runs
    // again, before anything can end it (`signal::relative_deadline`).
    let deadline = (!a.flags.contains(PollFlags::FOREVER)).then(|| {
        if a.timeout_ns == 0 {
            sched::now_ns()
        } else {
            signal::relative_deadline(user, a.timeout_ns)
        }
    });
    // The signal mask is in place from the first look, as on Linux, so
    // that no signal the mask blocks runs a handler between the call's
    // entry and its wait.
    let masked = a.flags.contains(PollFlags::MASK);
    if masked {
        signal::begin_masked_wait(user, a.mask);
    }
    // A first look, without counting as a poller: what is ready, or a
    // poll that does not wait, returns at once. One with a signal mask
    // goes on to take it, so that a signal the mask lets through
    // interrupts it, as on Linux.
    let ready = look(cspace, a.base, entries, found);
    let waits = a.flags.contains(PollFlags::FOREVER) || a.timeout_ns > 0;
    let done = if ready == 0 && (waits || masked) {
        wait_ready(user, a, deadline, cspace, entries, found)
    } else {
        Ok(ready)
    };
    // The mask stays after an interrupt until the handler has run.
    let interrupted = done
        .as_ref()
        .is_err_and(|status| matches!(Kernel::from_status(*status), Some(Kernel::Interrupted)));
    if masked && !interrupted {
        signal::end_masked_wait(user);
    }
    done
}

/// Waits, as `a` says, until one of `entries` is ready or `deadline`,
/// writing what each one is ready for in `found` (all 0, from a first
/// look); returns how many are, 0 if the time ran out. Interrupted, it
/// keeps `deadline` for the call that runs again, as Linux's `poll` keeps
/// its end.
fn wait_ready(
    user: &UserRef,
    a: &PollArgs,
    deadline: Option<u64>,
    cspace: SpaceId,
    entries: &[u8],
    found: &mut [u16],
) -> Result<u32> {
    let mut held_here: [Option<Object>; ON_STACK] = [const { None }; ON_STACK];
    let mut held_heap: Vec<Option<Object>, Kmalloc> = Vec::new_in(kmalloc());
    let held: &mut [Option<Object>] = if found.len() <= ON_STACK {
        &mut held_here[..found.len()]
    } else {
        held_heap.try_reserve_exact(found.len()).map_err(|_| error(Kernel::NoMemory))?;
        while held_heap.len() < found.len() {
            // Room was reserved above.
            let _ = held_heap.push_within_capacity(None);
        }
        &mut held_heap
    };
    let emptied = hold(cspace, a.base, entries, held, found);
    if emptied > 0 {
        return Ok(emptied);
    }
    let me = sched::current().ok_or(error(Kernel::Gone))?;
    let polling = Polling::new(held, entries, me)?;
    let ready = loop {
        // Cleared, and the barrier taken, before the look: a change the
        // look misses sets it again (the module's doc says why).
        user.poll_changed.store(false, Ordering::SeqCst);
        barrier::full();
        let ready = look_held(held, entries, found);
        if ready > 0 {
            break ready;
        }
        if sched::interrupted() {
            // The mask stays until the handler has run.
            let status = interrupted(Restart::NoHandler);
            if let Some(deadline) = deadline.filter(|_| a.timeout_ns > 0) {
                signal::keep_deadline(user, a.timeout_ns, deadline, status);
            }
            return Err(status);
        }
        if !sleep_until_changed(user, deadline) {
            break look_held(held, entries, found);
        }
    };
    drop(polling);
    Ok(ready)
}

/// Sleeps until something the running thread polls has changed, it has a
/// signal to take or a stop to make, or the kernel's clock reaches
/// `deadline`; returns false only for the deadline. A poller sleeps
/// outside the scheduler's wait table: nothing but a change
/// ([`wake_poller`]), a signal or a stop ([`sched::interrupt`]) and its
/// deadline wakes it, and a wake that comes before the sleep makes the
/// sleep return at once.
fn sleep_until_changed(user: &UserRef, deadline: Option<u64>) -> bool {
    loop {
        if user.poll_changed.load(Ordering::Acquire) || sched::interrupted() {
            return true;
        }
        match deadline {
            None => sched::block("poll"),
            Some(deadline) => {
                if sched::now_ns() >= deadline {
                    return false;
                }
                sched::block_until(deadline, "poll");
            }
        }
    }
}
