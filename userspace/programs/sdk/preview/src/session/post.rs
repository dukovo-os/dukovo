// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row in which what the session's threads hear waits for the window.
//!
//! It has an end: a thread that has one more waits, and with it the program
//! that says so much. Once the window is gone nobody waits any more, so that
//! each thread can end.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use futures_core::Stream;

/// How much waits at the most.
const MOST: usize = 256;
/// How many bytes that has, and no more than one more message.
const BYTES_MOST: usize = 64 * 1024 * 1024;

/// What waits in a row.
pub trait Weighs {
    /// About how many bytes it has beside its own few, where that is much.
    fn bytes(&self) -> usize;
}

struct Row<T> {
    /// Each with its bytes.
    waits: VecDeque<(usize, T)>,
    /// The sum of them.
    bytes: usize,
    closed: bool,
    /// Who reads, while there is nothing.
    reader: Option<Waker>,
}

struct Shared<T> {
    row: Mutex<Row<T>>,
    room: Condvar,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, Row<T>> {
        // It is whole at every step.
        self.row.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the threads put what they hear. Every clone is of the same row.
pub struct Post<T>(Arc<Shared<T>>);

impl<T> Clone for Post<T> {
    fn clone(&self) -> Post<T> {
        Post(Arc::clone(&self.0))
    }
}

/// Where the window takes it.
pub struct Taken<T>(Arc<Shared<T>>);

/// A new row.
pub fn row<T>() -> (Post<T>, Taken<T>) {
    let row = Row { waits: VecDeque::new(), bytes: 0, closed: false, reader: None };
    let shared = Arc::new(Shared { row: Mutex::new(row), room: Condvar::new() });
    (Post(Arc::clone(&shared)), Taken(shared))
}

/// Lets go of `row`, and wakes who reads.
fn wake<T>(mut row: MutexGuard<'_, Row<T>>) {
    let reader = row.reader.take();
    drop(row);
    if let Some(reader) = reader {
        reader.wake();
    }
}

impl<T: Weighs> Post<T> {
    /// Puts `one` at the end, once there is room. Nobody has it any more
    /// once the row is closed.
    pub fn put(&self, one: T) {
        let bytes = one.bytes();
        let full =
            |row: &mut Row<T>| (row.waits.len() >= MOST || row.bytes >= BYTES_MOST) && !row.closed;
        let mut row =
            self.0.room.wait_while(self.0.lock(), full).unwrap_or_else(PoisonError::into_inner);
        if row.closed {
            return;
        }
        row.waits.push_back((bytes, one));
        row.bytes += bytes;
        wake(row);
    }
}

impl<T> Post<T> {
    /// Puts `one` before all that waits, whether there is room or not.
    pub fn put_first(&self, one: T) {
        let mut row = self.0.lock();
        if row.closed {
            return;
        }
        row.waits.push_front((0, one));
        wake(row);
    }

    /// Closes the row: what waits is gone, and nobody waits for room.
    pub fn close(&self) {
        let mut row = self.0.lock();
        row.closed = true;
        let (waited, reader) = (std::mem::take(&mut row.waits), row.reader.take());
        drop(row);
        self.0.room.notify_all();
        // What it holds may end programs.
        drop(waited);
        if let Some(reader) = reader {
            reader.wake();
        }
    }
}

impl<T> Taken<T> {
    /// A row that is closed.
    pub fn over() -> Taken<T> {
        let (post, taken) = row();
        post.close();
        taken
    }
}

impl<T> Drop for Taken<T> {
    fn drop(&mut self) {
        Post(Arc::clone(&self.0)).close();
    }
}

impl<T> Stream for Taken<T> {
    type Item = T;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut row = self.0.lock();
        if let Some((bytes, one)) = row.waits.pop_front() {
            row.bytes -= bytes;
            drop(row);
            self.0.room.notify_one();
            return Poll::Ready(Some(one));
        }
        if row.closed {
            return Poll::Ready(None);
        }
        row.reader = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[cfg(test)]
impl<T> Post<T> {
    /// Ends the row: nothing more comes after what waits.
    pub fn end(&self) {
        self.0.lock().closed = true;
    }
}

#[cfg(test)]
impl<T> Taken<T> {
    /// The next, which is waited for on this thread. None once the row is
    /// closed.
    pub fn wait(&mut self) -> Option<T> {
        struct Unparks(std::thread::Thread);
        impl std::task::Wake for Unparks {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unparks(std::thread::current())));
        loop {
            match Pin::new(&mut *self).poll_next(&mut Context::from_waker(&waker)) {
                Poll::Ready(one) => return one,
                Poll::Pending => std::thread::park(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    impl Weighs for usize {
        fn bytes(&self) -> usize {
            0
        }
    }

    /// Something of so many bytes.
    struct Heavy(usize);

    impl Weighs for Heavy {
        fn bytes(&self) -> usize {
            self.0
        }
    }

    #[test]
    fn what_has_many_bytes_waits_for_those_before_it() {
        let (post, mut taken) = row();
        post.put(Heavy(BYTES_MOST));
        let puts = thread::spawn(move || {
            for _ in 0..3 {
                post.put(Heavy(BYTES_MOST - 1));
            }
            post.0.lock().waits.len()
        });
        for _ in 0..2 {
            taken.wait().unwrap();
            assert!(taken.0.lock().bytes < 2 * BYTES_MOST);
        }
        assert_eq!(puts.join().unwrap(), 2, "less than the most waits, and one more");
        taken.wait().unwrap();
        taken.wait().unwrap();
        assert_eq!(taken.0.lock().bytes, 0);
    }

    #[test]
    fn everything_comes_in_its_order_though_there_is_room_for_less() {
        let (post, mut taken) = row();
        let puts = thread::spawn(move || {
            for one in 0..4 * MOST {
                post.put(one);
            }
            post.close();
        });
        let mut all = Vec::new();
        while all.len() < 3 * MOST {
            all.push(taken.wait().unwrap());
        }
        assert!(all.iter().copied().eq(0..3 * MOST));
        while taken.wait().is_some() {}
        puts.join().unwrap();
    }

    #[test]
    fn nobody_waits_for_room_once_the_row_is_closed() {
        let (post, taken) = row();
        for one in 0..MOST {
            post.put(one);
        }
        let waits = thread::spawn({
            let post = post.clone();
            move || post.put(0)
        });
        drop(taken);
        waits.join().unwrap();
        post.put(1);
        post.put_first(1);
    }

    #[test]
    fn what_is_put_first_comes_before_all_that_waits_in_a_full_row() {
        let (post, mut taken) = row();
        for one in 0..MOST {
            post.put(one);
        }
        post.put_first(MOST);
        assert_eq!([taken.wait(), taken.wait()], [Some(MOST), Some(0)]);
    }
}
