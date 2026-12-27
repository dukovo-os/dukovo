// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A phone that does what the input of the target `phone-device` says, what
//! the target has phone-files do with it, and the writer of its seeds: what
//! the phone of phone-files' own tests says while the same is done with it.
//!
//! The input is whether the phone is Apple's, then steps, each what it does
//! at the next transfer: a kind, a length in two bytes, and that many
//! bytes. The headers of its answers are made to fit what it was asked, as
//! else almost no input would get past the first question.

use std::collections::VecDeque;
use std::time::Duration;

use phone_files::fake::Fake;
use phone_files::phone::{Folder, Phone};
use phone_files::pipe::{About, Fault, Pipe};
use phone_files::ptp::{HEADER, Header, Kind, UNKNOWN, event, response};
use phone_files::session::Error;

/// The bytes of its packets.
const PACKET: usize = 512;

/// The kinds of steps, of which a step has its first byte modulo
/// [`KINDS`].
mod step {
    /// Nothing comes, or it does as it was asked.
    pub const SILENCE: u8 = 0;
    /// It halts the pipe.
    pub const HALT: u8 = 1;
    /// The transfer breaks off.
    pub const BREAK: u8 = 2;
    /// The bytes come as they are, in packets.
    pub const RAW: u8 = 3;
    /// It answers with the number and the parameters in the bytes.
    pub const ANSWER: u8 = 4;
    /// The bytes come as data of no known length.
    pub const ENDLESS: u8 = 5;
    /// The bytes come as data, and then that it is done.
    pub const DATA: u8 = 6;
    /// The bytes are a packet of the pipe of events, if it is read next.
    pub const EVENT: u8 = 7;
}
const KINDS: u8 = 8;

/// A phone that does what the steps say, and is unplugged after the last.
struct Told<'a> {
    vendor: u16,
    steps: &'a [u8],
    /// The command it was given last.
    command: Header,
    packets: VecDeque<Vec<u8>>,
}

impl<'a> Told<'a> {
    fn step(&mut self) -> Result<(u8, &'a [u8]), Fault> {
        let (&[kind, low, high], rest) = self.steps.split_first_chunk().ok_or(Fault::Unplugged)?;
        let length = usize::from(u16::from_le_bytes([low, high])).min(rest.len());
        let (bytes, rest) = rest.split_at(length);
        self.steps = rest;
        Ok((kind % KINDS, bytes))
    }

    fn put(&mut self, kind: Kind, code: u16, is_endless: bool, bytes: &[u8]) {
        let length = if is_endless { UNKNOWN } else { (HEADER + bytes.len()) as u32 };
        let mut whole = Header { length, kind, code, ..self.command }.write().to_vec();
        whole.extend(bytes);
        self.packets.extend(whole.chunks(PACKET).map(<[u8]>::to_vec));
        if whole.len().is_multiple_of(PACKET) {
            self.packets.push_back(Vec::new());
        }
    }
}

/// Gives what one transfer of the size of `into` brings of `packets`.
fn transfer(packets: &mut VecDeque<Vec<u8>>, into: &mut [u8]) -> usize {
    assert!(!into.is_empty() && into.len().is_multiple_of(PACKET), "room for whole packets");
    let mut length = 0;
    while length < into.len()
        && let Some(packet) = packets.pop_front()
    {
        into[length..length + packet.len()].copy_from_slice(&packet);
        length += packet.len();
        if packet.len() < PACKET {
            break;
        }
    }
    length
}

const fn about(vendor: u16) -> About {
    About { vendor, product: 1, packet_in: PACKET, packet_out: PACKET, packet_event: 32 }
}

impl Pipe for Told<'_> {
    fn about(&self) -> About {
        about(self.vendor)
    }

    fn receive(&mut self, into: &mut [u8]) -> Result<usize, Fault> {
        if self.packets.is_empty() {
            let (kind, bytes) = self.step()?;
            let code = self.command.code;
            match kind {
                step::SILENCE => return Err(Fault::TimedOut),
                step::HALT => return Err(Fault::Refused),
                step::BREAK => return Err(Fault::Broken),
                step::RAW => self.packets.extend(bytes.chunks(PACKET).map(<[u8]>::to_vec)),
                step::ANSWER => {
                    let (code, parameters) = bytes.split_at(bytes.len().min(2));
                    let code = code.try_into().map_or(response::OK, u16::from_le_bytes);
                    self.put(Kind::Response, code, false, parameters);
                }
                step::ENDLESS => self.put(Kind::Data, code, true, bytes),
                _ => {
                    self.put(Kind::Data, code, false, bytes);
                    self.put(Kind::Response, response::OK, false, &[]);
                }
            }
        }
        Ok(transfer(&mut self.packets, into))
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        if let Some((header, _)) = Header::read(bytes)
            && header.kind == Kind::Command
        {
            self.command = header;
        }
        if self.steps.is_empty() { Err(Fault::Unplugged) } else { Ok(()) }
    }

    fn end(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn request(&mut self, _: u8, _: &[u8]) -> Result<(), Fault> {
        self.packets.clear();
        self.step().map(|_| ())
    }

    fn answer(&mut self, _: u8, into: &mut [u8]) -> Result<usize, Fault> {
        let (kind, bytes) = self.step()?;
        if kind == step::HALT {
            return Err(Fault::Refused);
        }
        let count = bytes.len().min(into.len());
        into[..count].copy_from_slice(&bytes[..count]);
        Ok(count)
    }

    fn clear(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn limit(&mut self, _: Duration) {}

    fn rest(&mut self, _: Duration) {}

    fn event(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        if self.steps.first().is_none_or(|kind| kind % KINDS != step::EVENT) {
            return Ok(None);
        }
        let (_, bytes) = self.step()?;
        Ok(Some(bytes[..bytes.len().min(32)].to_vec()))
    }
}

/// Has phone-files use the phone that `input` tells of.
///
/// # Panics
///
/// Panics when phone-files believes what no phone may say: a name that no
/// file can have, a file that is longer or shorter than its size.
pub fn run(input: &[u8]) {
    let Some((&apples, steps)) = input.split_first() else { return };
    let vendor = if apples == 1 { 0x05ac } else { 0x18d1 };
    let command = Header { length: 0, kind: Kind::Command, code: 0, transaction: 0 };
    let Ok(mut phone) = Phone::new(Told { vendor, steps, command, packets: VecDeque::new() })
    else {
        return;
    };
    assert!(is_name(phone.name()), "the phone's own name");
    loop {
        let left = phone.pipe().steps.len();
        let done = look_through(&mut phone);
        if left == phone.pipe().steps.len() || done == Err(Error::Unplugged) {
            break;
        }
    }
    phone.close();
}

fn is_name(name: &str) -> bool {
    !matches!(name.trim(), "" | "." | "..")
        && name.len() <= 255
        && !name.contains(|c: char| c == '/' || c.is_control())
}

/// Lists the folders, and reads and changes the files in them.
fn look_through<P: Pipe>(phone: &mut Phone<P>) -> Result<(), Error> {
    phone.follow()?;
    phone.look_again()?;
    let mut folders: Vec<Folder> = Vec::new();
    for storage in phone.storages() {
        assert!(is_name(&storage.name), "a storage's name");
        folders.push(Folder { storage: storage.id, handle: 0 });
    }
    // A phone can say that there is always one more.
    for _ in 0..30 {
        let Some(folder) = folders.pop() else { break };
        let handles: Vec<u32> = match phone.names(folder) {
            Ok(names) => {
                assert!(names.keys().all(|name| is_name(name)), "the names in a folder");
                names.values().copied().take(20).collect()
            }
            Err(Error::Unplugged) => return Err(Error::Unplugged),
            Err(_) => continue,
        };
        for handle in handles {
            // An event may have taken it away since.
            let Some(object) = phone.object(handle).cloned() else { continue };
            assert_eq!(object.folder, folder, "where an object is");
            if object.is_folder {
                folders.push(Folder { storage: folder.storage, handle });
            } else {
                change(phone, handle, object.size);
            }
        }
        if let Ok(made) = phone.make(folder, "made", false) {
            // What it says of these is of no use here: it must only not
            // lead astray.
            let _ = phone.write(made, 0, b"new");
            let _ = phone.finish(made);
            let _ = phone.delete(made);
        }
        phone.follow()?;
    }
    Ok(())
}

fn change<P: Pipe>(phone: &mut Phone<P>, handle: u32, size: u64) {
    let mut bytes = [0; 700];
    for at in [0, 200, size.saturating_sub(100)] {
        if let Ok(count) = phone.read(handle, at, &mut bytes) {
            assert_eq!(count as u64, size.saturating_sub(at).min(700), "a file's bytes");
        }
    }
    let _ = phone.thumb(handle);
    let _ = phone.write(handle, 5, b"written");
    let _ = phone.finish(handle);
    let _ = phone.rename(handle, &format!("renamed {handle}"));
}

/// Writes down what the phone of the tests does, as steps.
struct Recorder {
    fake: Fake,
    steps: Vec<u8>,
    packets: VecDeque<Vec<u8>>,
}

impl Recorder {
    fn step(&mut self, kind: u8, bytes: &[u8]) {
        let length = u16::try_from(bytes.len()).expect("a seed's phone says little at once");
        self.steps.push(kind);
        self.steps.extend(length.to_le_bytes());
        self.steps.extend(bytes);
    }

    /// Takes the whole answer to the last command.
    fn hear(&mut self) -> Result<(), Fault> {
        let mut data = Vec::new();
        loop {
            let mut packet = vec![0; PACKET];
            let length = self.fake.receive(&mut packet)?;
            packet.truncate(length);
            self.packets.push_back(packet.clone());
            data.extend(&packet);
            if packet.len() == PACKET {
                continue;
            }
            let whole = std::mem::take(&mut data);
            let (header, rest) = Header::read(&whole).expect("it speaks as it should");
            match header.kind {
                Kind::Data => self.step(step::DATA, rest),
                // That it is done goes without saying after data.
                Kind::Response if self.packets.len() > 1 => return Ok(()),
                Kind::Response => {
                    let answer = [&header.code.to_le_bytes(), rest].concat();
                    self.step(step::ANSWER, &answer);
                    return Ok(());
                }
                _ => unreachable!("a phone sends no command"),
            }
        }
    }
}

impl Pipe for Recorder {
    fn about(&self) -> About {
        about(self.fake.vendor)
    }

    fn receive(&mut self, into: &mut [u8]) -> Result<usize, Fault> {
        if self.packets.is_empty()
            && let Err(fault) = self.hear()
        {
            self.step(if fault == Fault::Refused { step::HALT } else { step::SILENCE }, &[]);
            return Err(fault);
        }
        Ok(transfer(&mut self.packets, into))
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        self.fake.send(bytes)
    }

    fn end(&mut self) -> Result<(), Fault> {
        self.fake.end()
    }

    fn request(&mut self, number: u8, bytes: &[u8]) -> Result<(), Fault> {
        self.packets.clear();
        self.step(step::SILENCE, &[]);
        self.fake.request(number, bytes)
    }

    fn answer(&mut self, number: u8, into: &mut [u8]) -> Result<usize, Fault> {
        let count = self.fake.answer(number, into)?;
        self.step(step::SILENCE, &into[..count]);
        Ok(count)
    }

    fn clear(&mut self) -> Result<(), Fault> {
        self.fake.clear()
    }

    fn limit(&mut self, limit: Duration) {
        self.fake.limit(limit);
    }

    fn rest(&mut self, _: Duration) {}

    fn event(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        let event = self.fake.event()?;
        if let Some(bytes) = &event {
            self.step(step::EVENT, bytes);
        }
        Ok(event)
    }
}

/// What `fake` does when the target uses it, as the target's input.
fn recorded(fake: Fake) -> Vec<u8> {
    let apples = u8::from(fake.vendor == 0x05ac);
    let recorder = Recorder { fake, steps: vec![apples], packets: VecDeque::new() };
    let mut phone = Phone::new(recorder).expect("it answers");
    look_through(&mut phone).expect("it stays plugged in");
    std::mem::take(&mut phone.pipe().steps)
}

/// The seeds of the target, each with its name.
///
/// # Panics
///
/// Panics when the phone of the tests does not do as it should.
#[must_use]
pub fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let filled = |mut fake: Fake| {
        let camera = fake.folder(0, "DCIM");
        fake.file(camera, "one.jpg", &[7; 900]);
        fake.file(camera, "two/..\u{7}.jpg", b"");
        fake.file(0, "one.txt", b"one");
        fake
    };
    let mut full = filled(Fake::android());
    for number in 0..9 {
        full.file(1, &format!("{number}.jpg"), b"many are listed at once");
    }
    full.tell(event::OBJECT_ADDED, 3);
    full.tell(event::OBJECT_REMOVED, 2);
    let mut silent = filled(Fake::android());
    silent.is_silent = Some(phone_files::mtp::operation::GET_PARTIAL_OBJECT_64);
    vec![
        ("android", recorded(filled(Fake::android()))),
        ("android-full", recorded(full)),
        ("android-silent", recorded(silent)),
        ("camera", recorded(filled(Fake::camera()))),
        ("iphone", recorded(filled(Fake::iphone()))),
    ]
}
