// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An archive given out thing by thing, for file-job(8) to make the files
//! (ADR 1229). This side only says what the archive has: whatever name it
//! says, no file here has it.

use std::io::{self, BufWriter, Write};

use file_inside::unpack::{self as out, Out, PIECE_MAX};
use file_work::archive::Unpack;
use file_work::inside::{Holds, Nothing};
use file_work::lines;

use crate::archives::names::Names;
use crate::archives::{self, Failed, Format, Opened, Sink, Thing, What};
use crate::given::Given;

/// How many bytes are gathered before they are sent.
const TOGETHER: usize = 256 << 10;

impl From<Failed> for out::Failed {
    fn from(why: Failed) -> out::Failed {
        match why {
            Failed::Damaged => out::Failed::Damaged,
            Failed::Locked => out::Failed::Locked,
            Failed::WrongPassword | Failed::Garbled => out::Failed::WrongPassword,
            Failed::TooLarge | Failed::Unknown => out::Failed::Method,
            Failed::Unread => out::Failed::Unread,
        }
    }
}

/// What the archive says it has, where it has a table that says so. Of a
/// broken one that is as far as the table goes.
fn holds(opened: &mut Opened) -> Result<Option<Holds>, Failed> {
    if !opened.format.has_table() {
        return Ok(None);
    }
    let mut holds = Holds::default();
    loop {
        let thing = match opened.reader.next() {
            Ok(Some(thing)) => thing,
            Err(why) if holds.things == 0 => return Err(why),
            Ok(None) | Err(_) => break,
        };
        holds.things += 1;
        holds.bytes = holds.bytes.saturating_add(thing.size.unwrap_or(0));
        holds.locked |= thing.locked;
    }
    Ok(Some(holds))
}

/// Writes all that is in the archive `given` to `to`, as [`Out`] lines.
///
/// # Errors
///
/// When nobody reads it.
pub fn unpack(how: &Unpack, given: Given, to: impl Write) -> io::Result<()> {
    let mut to = BufWriter::with_capacity(TOGETHER, to);
    let over = all(how, given, &mut to).err().map(out::Failed::from);
    lines::write(&mut to, &Out::Over(over))?;
    to.flush()
}

fn all(how: &Unpack, given: Given, to: &mut impl Write) -> Result<(), Failed> {
    let password = how.password.as_ref().map(|password| &*password.0);
    let again = given.again().map_err(|_: Nothing| Failed::Unread)?;
    let mut opened = archives::open(given, password)?;
    if let Some(holds) = holds(&mut opened)? {
        let is_locked = holds.locked && password.is_none();
        say(to, &Out::Holds(holds))?;
        if is_locked {
            return Err(Failed::Locked);
        }
        // The first reader goes before the second holds the table again.
        drop(opened);
        opened = archives::open(again, password)?;
    }
    let names = Names::of(how.names.as_deref(), opened.format == Format::Zip);
    let Opened { mut reader, source, .. } = opened;
    let taken = &|| source.taken.get();
    reader.unpack(&mut Sender { to, names, taken, is_locked: false, is_right: false })
}

fn say(to: &mut impl Write, out: &Out) -> Result<(), Failed> {
    // `lines::write` would send each line by itself.
    let mut line = serde_json::to_vec(out).map_err(|_| Failed::Unread)?;
    line.push(b'\n');
    to.write_all(&line).map_err(|_| Failed::Unread)
}

/// Sends what comes out of the archive.
struct Sender<'a, W> {
    to: &'a mut W,
    names: Names,
    taken: &'a dyn Fn() -> u64,
    /// Whether the file at hand is locked, and whether the password opened
    /// one before.
    is_locked: bool,
    is_right: bool,
}

impl<W: Write> Sink for Sender<'_, W> {
    fn thing(&mut self, thing: Thing) -> Result<bool, Failed> {
        let Thing { path, unicode, what, changed, mode, locked, .. } = thing;
        let what = match what {
            What::File => out::What::File,
            What::Folder => out::What::Folder,
            What::Link(to) => out::What::Link(self.names.read(to, unicode)),
            What::Same(to) => out::What::Same(self.names.read(to, unicode)),
            What::Copy(of) => out::What::Copy(self.names.read(of, unicode)),
            What::Special => out::What::Special,
        };
        let path = self.names.read(path, unicode);
        let is_file = what == out::What::File;
        self.is_locked = locked;
        say(self.to, &Out::Thing(out::Thing { path, what, changed, mode, locked }))?;
        Ok(is_file)
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Failed> {
        for piece in bytes.chunks(PIECE_MAX) {
            say(self.to, &Out::Bytes { count: piece.len(), taken: (self.taken)() })?;
            self.to.write_all(piece).map_err(|_| Failed::Unread)?;
        }
        Ok(())
    }

    fn end(&mut self, how: Result<(), Failed>) -> Result<(), Failed> {
        // The password that opened another one is right.
        let how = how.map_err(|why| match why {
            Failed::Garbled if self.is_right => Failed::Damaged,
            why => why,
        });
        say(self.to, &Out::End(how.err().map(out::Failed::from)))?;
        self.is_right |= self.is_locked && how.is_ok();
        match how {
            // It would be in vain for all the others too: whoever hears
            // this asks for another one.
            Err(Failed::WrongPassword | Failed::Garbled) if !self.is_right => how,
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_out_wrong_is_damaged_once_the_password_opened_another() {
        let mut lines = Vec::new();
        let names = Names::of(None, false);
        let mut sender =
            Sender { to: &mut lines, names, taken: &|| 0, is_locked: false, is_right: false };
        let locked = || Thing { path: b"a".to_vec(), locked: true, ..Thing::default() };
        let mut end = |how| {
            sender.thing(locked()).unwrap();
            sender.end(how)
        };
        assert_eq!(end(Err(Failed::Garbled)), Err(Failed::Garbled), "it may be the password");
        assert_eq!(end(Ok(())), Ok(()));
        assert_eq!(end(Err(Failed::Garbled)), Ok(()));
        assert_eq!(end(Err(Failed::WrongPassword)), Ok(()), "one of its own");
        let ends = String::from_utf8(lines).unwrap();
        let ends: Vec<Out> = ends.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let ends = ends.into_iter().filter_map(|out| match out {
            Out::End(why) => Some(why),
            _ => None,
        });
        let [wrong, damaged] = [out::Failed::WrongPassword, out::Failed::Damaged].map(Some);
        assert_eq!(ends.collect::<Vec<_>>(), [wrong, None, damaged, wrong]);
    }
}
