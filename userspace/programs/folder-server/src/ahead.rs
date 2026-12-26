// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reads ahead of whoever reads a file from front to back.
//!
//! Each question to another computer takes its time on the way, however
//! little it asks for. A program that reads a few kilobytes at a time would
//! wait for each, so the place asks for more than the program did, and has
//! the next part when it is wanted. What is asked for doubles while the
//! reading goes on and the answers come fast.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::{Errno, Files};

/// The least and the most that is asked for ahead, in bytes.
const LEAST: usize = 128 << 10;
const MOST: usize = 1 << 20;

/// An answer within this time has more asked for the next time, and one that
/// takes longer than `SLOW` less, as whoever wants another file waits for it.
const FAST: Duration = Duration::from_millis(100);
const SLOW: Duration = Duration::from_millis(300);

/// How long what was read ahead is good for: another computer may write to
/// the file at any time, and so may a program here by another name of it.
const GOOD: Duration = Duration::from_secs(10);

/// How many open files have something read ahead at once.
const READERS_MAX: usize = 32;

/// An open file that is read.
#[derive(Default)]
struct Reader {
    /// The file it is of.
    node: u64,
    /// Where `data` begins, which is where whoever reads goes on.
    at: u64,
    data: VecDeque<u8>,
    /// Whether the file ended after `data` when it was read.
    ended: bool,
    since: Option<Instant>,
    /// How much is asked for ahead. 0 until it is read front to back.
    window: usize,
    /// Whether more is worth having before somebody asks.
    goes_on: bool,
}

impl Reader {
    fn drop_data(&mut self) {
        self.data = VecDeque::new();
        self.ended = false;
        self.goes_on = false;
    }

    /// Reads `size` bytes after `data`.
    fn fetch(&mut self, files: &mut dyn Files, handle: u64, size: usize) -> Result<Vec<u8>, Errno> {
        let from = self.at + self.data.len() as u64;
        let began = Instant::now();
        // It is at most `MOST`, or what a request asked for.
        let read = files.read(handle, from, size as u32)?;
        let took = began.elapsed();
        if self.window != 0 && took > SLOW {
            self.window = (self.window / 2).max(LEAST);
        } else if self.window != 0 && took < FAST {
            self.window = (self.window * 2).min(MOST);
        }
        self.ended = read.len() < size;
        self.since = Some(Instant::now());
        Ok(read)
    }

    /// Takes the first `size` bytes of `data`, or all there is.
    fn take(&mut self, size: usize) -> Vec<u8> {
        let size = size.min(self.data.len());
        let mut taken = Vec::with_capacity(size);
        let (front, back) = self.data.as_slices();
        let of_front = size.min(front.len());
        taken.extend_from_slice(&front[..of_front]);
        taken.extend_from_slice(&back[..size - of_front]);
        self.data.drain(..size);
        self.at += size as u64;
        if self.data.is_empty() {
            // The next look at the end asks whether the file has grown.
            self.ended = false;
        }
        taken
    }
}

/// The open files of a place that are read, by handle.
#[derive(Default)]
pub(crate) struct Ahead {
    readers: HashMap<u64, Reader>,
}

impl Ahead {
    /// Reads `size` bytes of the open file `handle`, whose node is `node`,
    /// from `offset` on: fewer only at the end of the file.
    pub(crate) fn read(
        &mut self,
        files: &mut dyn Files,
        node: u64,
        handle: u64,
        offset: u64,
        size: u32,
    ) -> Result<Vec<u8>, Errno> {
        if !files.reads_ahead() {
            return files.read(handle, offset, size);
        }
        let size = size as usize;
        let reader = self.readers.entry(handle).or_default();
        reader.node = node;
        if reader.since.is_some_and(|since| since.elapsed() >= GOOD) {
            reader.drop_data();
        }
        // How much of `data` whoever reads passes over.
        let over = offset.checked_sub(reader.at).and_then(|over| usize::try_from(over).ok());
        match over {
            Some(over) if over <= reader.data.len() => {
                reader.data.drain(..over);
                reader.at = offset;
                reader.window = reader.window.max(LEAST);
            }
            _ => {
                reader.drop_data();
                reader.at = offset;
                reader.window = 0;
            }
        }
        if reader.data.len() < size && !reader.ended {
            let lacking = (size - reader.data.len()).max(reader.window);
            let read = reader.fetch(files, handle, lacking)?;
            if reader.data.is_empty() && read.len() <= size {
                // All of it is for whoever asked.
                reader.at += read.len() as u64;
                reader.goes_on = !std::mem::take(&mut reader.ended) && reader.window == MOST;
                return Ok(read);
            }
            reader.data.extend(read);
        }
        reader.goes_on = !reader.ended && reader.window == MOST;
        let taken = reader.take(size);
        self.limit();
        Ok(taken)
    }

    /// Lets go of what was read ahead longest ago, if it is of too many
    /// files.
    fn limit(&mut self) {
        let holding = || self.readers.iter().filter(|(_, reader)| !reader.data.is_empty());
        if holding().count() > READERS_MAX
            && let Some((&oldest, _)) = holding().min_by_key(|(_, reader)| reader.since)
            && let Some(oldest) = self.readers.get_mut(&oldest)
        {
            oldest.drop_data();
        }
    }

    /// Reads the next part of a file that is read front to back, if there is
    /// one of which too little is here. Says whether there was.
    pub(crate) fn go_on(&mut self, files: &mut dyn Files) -> Result<bool, Errno> {
        let next = self.readers.iter_mut().find(|(_, reader)| reader.goes_on);
        let Some((&handle, reader)) = next else { return Ok(false) };
        reader.goes_on = false;
        if reader.data.len() < MOST {
            let size = reader.window;
            let read = reader.fetch(files, handle, size)?;
            reader.data.extend(read);
        }
        Ok(true)
    }

    /// The file `node` changed: what was read of it is not what it holds.
    pub(crate) fn changed(&mut self, node: u64) {
        for reader in self.readers.values_mut().filter(|reader| reader.node == node) {
            reader.drop_data();
        }
    }

    /// The open file `handle` is closed.
    pub(crate) fn closed(&mut self, handle: u64) {
        self.readers.remove(&handle);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use fuser::FileAttr;

    use super::*;
    use crate::{Changes, Listed, Made, Space, Who};

    /// A file of `size` bytes, each its place's last 8 bits, which notes
    /// what it is asked for.
    struct Bytes {
        size: u64,
        /// Whether it is on this computer.
        near: bool,
        asked: Vec<(u64, u32)>,
    }

    impl Bytes {
        fn new(size: u64) -> Bytes {
            Bytes { size, near: false, asked: Vec::new() }
        }

        fn asked(&mut self) -> Vec<(u64, u32)> {
            std::mem::take(&mut self.asked)
        }
    }

    impl Files for Bytes {
        fn reads_ahead(&self) -> bool {
            !self.near
        }

        fn read(&mut self, _: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
            self.asked.push((offset, size));
            Ok((offset..self.size.min(offset + u64::from(size))).map(|at| at as u8).collect())
        }

        fn look_up(&mut self, _: Who, _: u64, _: &OsStr) -> Result<FileAttr, Errno> {
            unreachable!()
        }
        fn forget(&mut self, _: u64, _: u64) {
            unreachable!()
        }
        fn attributes(&mut self, _: Who, _: u64) -> Result<FileAttr, Errno> {
            unreachable!()
        }
        fn set(&mut self, _: Who, _: u64, _: &Changes) -> Result<FileAttr, Errno> {
            unreachable!()
        }
        fn make(
            &mut self,
            _: Who,
            _: u64,
            _: &OsStr,
            _: Made<'_>,
            _: u32,
        ) -> Result<FileAttr, Errno> {
            unreachable!()
        }
        fn remove(&mut self, _: Who, _: u64, _: &OsStr, _: bool) -> Result<(), Errno> {
            unreachable!()
        }
        fn rename(
            &mut self,
            _: Who,
            _: (u64, &OsStr),
            _: (u64, &OsStr),
            _: bool,
        ) -> Result<(), Errno> {
            unreachable!()
        }
        fn open(&mut self, _: Who, _: u64, _: i32) -> Result<u64, Errno> {
            unreachable!()
        }
        fn create(
            &mut self,
            _: Who,
            _: u64,
            _: &OsStr,
            _: u32,
            _: i32,
        ) -> Result<(FileAttr, u64), Errno> {
            unreachable!()
        }
        fn write(&mut self, _: u64, _: u64, _: &[u8]) -> Result<u32, Errno> {
            unreachable!()
        }
        fn sync(&mut self, _: u64) -> Result<(), Errno> {
            unreachable!()
        }
        fn close(&mut self, _: u64) -> Result<(), Errno> {
            unreachable!()
        }
        fn list(&mut self, _: Who, _: u64) -> Result<Vec<Listed>, Errno> {
            unreachable!()
        }
        fn space(&mut self, _: Who, _: u64) -> Result<Space, Errno> {
            unreachable!()
        }
        fn end(&mut self) {
            unreachable!()
        }
    }

    const NODE: u64 = 5;
    const HANDLE: u64 = 1;

    fn read(ahead: &mut Ahead, file: &mut Bytes, offset: u64, size: u32) -> usize {
        let read = ahead.read(file, NODE, HANDLE, offset, size).unwrap();
        assert!(read.iter().enumerate().all(|(i, byte)| *byte == (offset + i as u64) as u8));
        read.len()
    }

    #[test]
    fn a_file_that_is_near_is_read_as_it_is_asked_for() {
        let (mut ahead, mut file) = (Ahead::default(), Bytes { near: true, ..Bytes::new(8192) });
        assert_eq!(read(&mut ahead, &mut file, 0, 4096), 4096);
        assert_eq!(read(&mut ahead, &mut file, 4096, 4096), 4096);
        // What another program wrote there meanwhile is what comes.
        assert_eq!(read(&mut ahead, &mut file, 4096, 4096), 4096);
        assert_eq!(file.asked(), [(0, 4096), (4096, 4096), (4096, 4096)]);
    }

    #[test]
    fn who_reads_on_is_read_ahead_of_more_and_more() {
        let (mut ahead, mut file) = (Ahead::default(), Bytes::new(5 << 20));
        let mut at = 0;
        while at < 4 << 20 {
            assert_eq!(read(&mut ahead, &mut file, at, 4096), 4096);
            at += 4096;
        }
        let asked: Vec<u32> = file.asked().iter().map(|(_, size)| size >> 10).collect();
        assert_eq!(asked[..4], [128, 256, 512, 1024]);
        assert_eq!(asked.len(), 7);
        // With nothing else to do the next part comes before it is asked for.
        assert!(ahead.go_on(&mut file).unwrap());
        assert!(!ahead.go_on(&mut file).unwrap());
        assert_eq!(file.asked().len(), 1);
    }

    #[test]
    fn who_reads_here_and_there_gets_what_they_ask_for() {
        let (mut ahead, mut file) = (Ahead::default(), Bytes::new(5 << 20));
        for at in [1 << 20, 3 << 20, 2 << 20] {
            assert_eq!(read(&mut ahead, &mut file, at, 512), 512);
        }
        assert_eq!(file.asked(), [(1 << 20, 512), (3 << 20, 512), (2 << 20, 512)]);
        assert!(!ahead.go_on(&mut file).unwrap());
    }

    #[test]
    fn the_end_is_asked_for_each_time_as_the_file_may_grow() {
        let (mut ahead, mut file) = (Ahead::default(), Bytes::new(100));
        assert_eq!(read(&mut ahead, &mut file, 0, 60), 60);
        assert_eq!(read(&mut ahead, &mut file, 60, 60), 40);
        assert_eq!(file.asked().len(), 1);
        assert_eq!(read(&mut ahead, &mut file, 100, 60), 0);
        file.size = 110;
        assert_eq!(read(&mut ahead, &mut file, 100, 60), 10);
        assert_eq!(file.asked().len(), 2);
    }

    #[test]
    fn what_changed_is_read_again() {
        let (mut ahead, mut file) = (Ahead::default(), Bytes::new(1 << 20));
        read(&mut ahead, &mut file, 0, 4096);
        ahead.changed(NODE + 1);
        read(&mut ahead, &mut file, 4096, 4096);
        assert_eq!(file.asked().len(), 1);
        ahead.changed(NODE);
        read(&mut ahead, &mut file, 8192, 4096);
        assert_eq!(file.asked().len(), 1);
        ahead.closed(HANDLE);
        assert!(ahead.readers.is_empty());
    }

    #[test]
    fn a_large_read_is_not_kept_twice() {
        let (mut ahead, mut file) = (Ahead::default(), Bytes::new(9 << 20));
        for at in 0..4 {
            assert_eq!(read(&mut ahead, &mut file, at << 20, 1 << 20), 1 << 20);
            assert!(ahead.readers[&HANDLE].data.is_empty());
        }
        assert_eq!(file.asked().len(), 4);
    }
}
