// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The handles programs have open, and the text each reader reads.
//!
//! A file of `/proc` or `/sys` is read from a text made when its reader
//! starts, at offset 0, as Linux's seq files are, so that a program that
//! reads a file in several calls reads one text. The kernel's FUSE keeps
//! one handle for each node it has open, which every `open(2)` of the node
//! shares, and says of a read only who makes it: so each text is kept for
//! the thread that started it, and a read that goes on is given the text
//! its process has read up to that offset. A read that no text of its
//! process fits is given a new one, among them the first after linuxd was
//! started again, and that of a program handed the file by another: a text
//! is never given to a process it was not made for, which may not see what
//! that one may, or has another network.
//!
//! A text goes once its reader has read past its end, or the handle is
//! released. Programs that do neither make linuxd keep at most
//! [`KEPT_MAX`], and one process at most [`PROCESS_MAX`] of it: what is
//! over it costs the process that holds the most, so that the others' texts
//! stay. A handle on a socket's file is counted, so that the last one's
//! release is the socket's.
//!
//! A handle's number holds a token that differs between one linuxd and the
//! next, so that a handle of an earlier linuxd, which the kernel still has
//! after a restart, is none of this one's.

use std::collections::HashMap;

use super::kernel::TEXT_MAX;
use super::node::Node;

/// The bits a handle's count has, below its token's.
const COUNT_BITS: u32 = 32;

/// What a text counts as beside its bytes, which bounds how many short ones
/// are kept.
const TEXT_COST: usize = 1024;
/// The most bytes of texts kept for one process: one of the longest.
const PROCESS_MAX: usize = TEXT_MAX + TEXT_COST;
/// The most kept for all: together with [`TEXT_MAX`] for the text being
/// made and what the netlink sockets keep, well below the memory a
/// container's domain sets aside for linuxd (radix-resource-domain(2)'s
/// `set_server`).
const KEPT_MAX: usize = 4 << 20;

/// Who reads: the machine numbers of a thread and its process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reader {
    /// The process.
    pub process: u64,
    /// The thread.
    pub thread: u64,
}

/// A text a reader has started.
struct Text {
    handle: u64,
    reader: Reader,
    bytes: Vec<u8>,
    /// Where the read after the last one goes on.
    next: u64,
}

impl Text {
    fn cost(&self) -> usize {
        self.bytes.len() + TEXT_COST
    }
}

/// The handles open.
pub struct Handles {
    /// The texts kept, in the order they were made.
    texts: Vec<Text>,
    /// The handles open on sockets' files, with their sockets' numbers.
    sockets: HashMap<u64, u64>,
    token: u64,
    /// The count of the next handle: the handle numbers wrap after 2^32
    /// opens, by when the first are long released.
    next: u64,
}

impl Handles {
    /// No handles yet; every one this gives has `token` in its number.
    pub fn new(token: u32) -> Handles {
        Handles {
            texts: Vec::new(),
            sockets: HashMap::new(),
            token: u64::from(token) << COUNT_BITS,
            next: 1,
        }
    }

    /// The number of a new handle on `node`.
    pub fn open(&mut self, node: Node) -> u64 {
        let number = self.token | self.next;
        self.next = (self.next + 1) & ((1 << COUNT_BITS) - 1);
        if let Node::Socket(id) = node {
            self.sockets.insert(number, id);
        }
        number
    }

    /// What a read by `reader` of at most `size` bytes at `offset` gives of
    /// the file handle `handle` is on, whose text `make` makes for that
    /// reader where it starts one.
    pub fn read(
        &mut self,
        handle: u64,
        reader: Reader,
        offset: u64,
        size: u32,
        make: impl FnOnce() -> Result<Vec<u8>, i32>,
    ) -> Result<Vec<u8>, i32> {
        let going_on = if offset == 0 { None } else { self.text_at(handle, reader, offset) };
        let mut text = match going_on {
            Some(index) => self.texts.remove(index),
            None => {
                // What this thread has read to its end is not read again.
                self.texts.retain(|text| {
                    (text.handle, text.reader) != (handle, reader)
                        || text.next < text.bytes.len() as u64
                });
                Text { handle, reader, bytes: make()?, next: 0 }
            }
        };
        let given = window(&text.bytes, offset, size).to_vec();
        if given.is_empty() {
            return Ok(given);
        }
        text.next = offset + given.len() as u64;
        match going_on {
            Some(index) => self.texts.insert(index, text),
            None => self.keep(text),
        }
        Ok(given)
    }

    /// The text of `reader`'s process that a read at `offset` goes on in:
    /// one that was read up to there, the newest of the reader's own
    /// before another thread's, as it may have left older ones there; else
    /// the one made last, in which the process has moved.
    fn text_at(&self, handle: u64, reader: Reader, offset: u64) -> Option<usize> {
        let own = |text: &Text| text.handle == handle && text.reader.process == reader.process;
        let texts = || self.texts.iter().enumerate().filter(|(_, text)| own(text));
        texts()
            .filter(|(_, text)| text.next == offset)
            .max_by_key(|(_, text)| text.reader.thread == reader.thread)
            .or_else(|| texts().max_by_key(|(_, text)| text.reader.thread == reader.thread))
            .map(|(index, _)| index)
    }

    /// Keeps `text`, and lets go of the oldest of whoever has too much.
    fn keep(&mut self, text: Text) {
        self.texts.push(text);
        loop {
            let mut held: HashMap<u64, usize> = HashMap::new();
            for text in &self.texts {
                *held.entry(text.reader.process).or_default() += text.cost();
            }
            let Some((process, most)) = held.iter().max_by_key(|&(_, held)| *held) else { return };
            if *most <= PROCESS_MAX && held.values().sum::<usize>() <= KEPT_MAX {
                return;
            }
            self.texts.remove(
                self.texts.iter().position(|text| text.reader.process == *process).unwrap_or(0),
            );
        }
    }

    /// Releases handle `number` and its texts. If it was the last on a
    /// socket's file, the socket's number: the socket is for the caller to
    /// close.
    pub fn release(&mut self, number: u64) -> Option<u64> {
        self.texts.retain(|text| text.handle != number);
        let id = self.sockets.remove(&number)?;
        if self.sockets.values().any(|&other| other == id) { None } else { Some(id) }
    }
}

/// The bytes of `bytes` that a read of `size` bytes at `offset` gives.
pub fn window(bytes: &[u8], offset: u64, size: u32) -> &[u8] {
    let start = usize::try_from(offset).map_or(bytes.len(), |start| start.min(bytes.len()));
    let end = start.saturating_add(size as usize).min(bytes.len());
    &bytes[start..end]
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::super::node::Fixed;
    use super::*;

    const FILE: Node = Node::Fixed(Fixed::ProcMeminfo);

    fn thread(process: u64, thread: u64) -> Reader {
        Reader { process, thread }
    }

    /// The only thread of process `number`.
    fn process(number: u64) -> Reader {
        thread(number, number)
    }

    /// A maker that counts its calls and gives the ten bytes of the call.
    fn making(calls: &Cell<u32>) -> impl FnOnce() -> Result<Vec<u8>, i32> + '_ {
        move || {
            calls.set(calls.get() + 1);
            Ok(format!("text {:>4}\n", calls.get()).into_bytes())
        }
    }

    /// A maker of `length` bytes.
    fn long(length: usize) -> impl FnOnce() -> Result<Vec<u8>, i32> {
        move || Ok(vec![b'x'; length])
    }

    /// One that is not to be called.
    fn kept() -> Result<Vec<u8>, i32> {
        panic!("the text was not kept")
    }

    #[test]
    fn a_program_that_reads_in_pieces_reads_one_text_and_from_the_start_a_new_one() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        let calls = Cell::new(0);
        assert_eq!(handles.read(handle, process(1), 0, 6, making(&calls)).unwrap(), b"text  ");
        assert_eq!(handles.read(handle, process(1), 6, 9, kept).unwrap(), b"  1\n");
        assert_eq!(
            handles.read(handle, process(1), 0, 99, making(&calls)).unwrap(),
            b"text    2\n"
        );
        // Moved back in it, as lseek(2) does.
        assert_eq!(handles.read(handle, process(1), 8, 99, kept).unwrap(), b"2\n");
        assert_eq!(calls.get(), 2);
    }

    /// Another program keeps the file open, so that its handle stays.
    #[test]
    fn a_program_that_left_a_text_part_way_goes_on_in_its_new_one() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        let calls = Cell::new(0);
        assert_eq!(handles.read(handle, process(1), 0, 6, making(&calls)).unwrap(), b"text  ");
        assert_eq!(handles.read(handle, process(1), 0, 6, making(&calls)).unwrap(), b"text  ");
        assert_eq!(handles.read(handle, process(1), 6, 9, kept).unwrap(), b"  2\n");
    }

    #[test]
    fn two_programs_that_read_at_once_each_read_their_own_text() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        let calls = Cell::new(0);
        let (one, two) = (process(1), process(2));
        assert_eq!(handles.read(handle, one, 0, 6, making(&calls)).unwrap(), b"text  ");
        assert_eq!(handles.read(handle, two, 0, 4, making(&calls)).unwrap(), b"text");
        assert_eq!(handles.read(handle, one, 6, 9, kept).unwrap(), b"  1\n");
        assert_eq!(handles.read(handle, two, 4, 9, kept).unwrap(), b"    2\n");
        // A third, at an offset one of them is at, has neither's.
        handles.read(handle, one, 0, 6, making(&calls)).unwrap();
        assert_eq!(handles.read(handle, process(3), 6, 9, making(&calls)).unwrap(), b"  4\n");
    }

    #[test]
    fn two_threads_that_read_at_once_each_go_on_in_their_own_text() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        let calls = Cell::new(0);
        let (one, two) = (thread(1, 1), thread(1, 9));
        for reader in [one, two] {
            handles.read(handle, reader, 0, 6, making(&calls)).unwrap();
        }
        assert_eq!(handles.read(handle, two, 6, 2, kept).unwrap(), b"  ");
        assert_eq!(handles.read(handle, one, 6, 9, kept).unwrap(), b"  1\n");
        // A thread that goes on with what another started has its text.
        assert_eq!(handles.read(handle, thread(1, 5), 8, 9, kept).unwrap(), b"2\n");
    }

    #[test]
    fn a_text_read_past_its_end_or_released_is_let_go_of() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        let calls = Cell::new(0);
        handles.read(handle, process(1), 0, 99, making(&calls)).unwrap();
        assert_eq!(handles.texts.len(), 1);
        assert_eq!(handles.read(handle, process(1), 10, 99, kept).unwrap(), b"");
        assert!(handles.texts.is_empty());
        for _ in 0..3 {
            // One that reads the file whole and no further, again and again.
            handles.read(handle, process(1), 0, 99, making(&calls)).unwrap();
        }
        assert_eq!(handles.texts.len(), 1);
        assert_eq!(handles.release(handle), None);
        assert!(handles.texts.is_empty());
    }

    #[test]
    fn a_handle_of_an_earlier_linuxd_is_read_from_a_text_made_then() {
        let mut handles = Handles::new(7);
        let earlier = (6_u64 << COUNT_BITS) | 5;
        let calls = Cell::new(0);
        assert_eq!(handles.read(earlier, process(1), 5, 2, making(&calls)).unwrap(), b"  ");
        assert_eq!(handles.read(earlier, process(1), 7, 9, making(&calls)).unwrap(), b" 1\n");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn a_text_that_cannot_be_made_is_the_error() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        let failed = handles.read(handle, process(1), 0, 9, || Err(libc::ENOENT));
        assert_eq!(failed, Err(libc::ENOENT));
    }

    #[test]
    fn what_is_kept_is_bounded_and_whoever_keeps_the_most_loses_theirs() {
        let mut handles = Handles::new(7);
        let small = handles.open(FILE);
        let calls = Cell::new(0);
        handles.read(small, process(1), 0, 6, making(&calls)).unwrap();
        // Two programs that start text after text and finish none.
        for round in 0..40_u64 {
            for reader in [process(2), process(3)] {
                let handle = handles.open(FILE);
                let length = if round % 2 == 0 { TEXT_MAX } else { 100 };
                handles.read(handle, reader, 0, 6, long(length)).unwrap();
                let held: usize = handles.texts.iter().map(Text::cost).sum();
                assert!(held <= KEPT_MAX, "{held}");
            }
        }
        for _ in 0..KEPT_MAX / TEXT_COST {
            let handle = handles.open(FILE);
            handles.read(handle, process(2), 0, 6, long(8)).unwrap();
        }
        assert!(handles.texts.len() * TEXT_COST <= KEPT_MAX);
        assert_eq!(handles.read(small, process(1), 6, 9, kept).unwrap(), b"  1\n");
    }

    #[test]
    fn the_longest_text_is_kept_for_the_one_program_that_reads_it() {
        let mut handles = Handles::new(7);
        let handle = handles.open(FILE);
        handles.read(handle, process(1), 0, 4096, long(TEXT_MAX)).unwrap();
        assert_eq!(handles.read(handle, process(1), 4096, 4096, kept).unwrap().len(), 4096);
    }

    #[test]
    fn the_numbers_hold_the_token_and_are_not_reused() {
        let mut handles = Handles::new(7);
        let first = handles.open(FILE);
        let second = handles.open(FILE);
        assert_eq!((first >> COUNT_BITS, second >> COUNT_BITS), (7, 7));
        assert_ne!(first, second);
        assert_ne!(Handles::new(8).open(FILE), first);
    }

    #[test]
    fn the_last_release_of_a_socket_is_the_sockets() {
        let mut handles = Handles::new(7);
        let socket = Node::Socket(12);
        let (first, second) = (handles.open(socket), handles.open(socket));
        let other = handles.open(Node::Socket(13));
        assert_eq!(handles.release(first), None);
        assert_eq!(handles.release(first), None);
        assert_eq!(handles.release(second), Some(12));
        assert_eq!(handles.release(other), Some(13));
        // Opened again, it is a new socket's file with one handle.
        let again = handles.open(socket);
        assert_eq!(handles.release(again), Some(12));
    }

    #[test]
    fn releasing_a_file_or_an_unknown_handle_closes_nothing() {
        let mut handles = Handles::new(7);
        let file = handles.open(FILE);
        assert_eq!(handles.release(file), None);
        assert_eq!(handles.release(99), None);
    }
}
