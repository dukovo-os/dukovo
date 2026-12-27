// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A phone that is not there, for tests: it answers at the level of
//! packets, and has the oddities that real devices have. What a real one
//! would fall silent at, it falls silent at too.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use crate::mtp::{self, property};
use crate::pipe::{About, Fault, Pipe, TRANSFER};
use crate::ptp::{
    DeviceInfo, HEADER, Header, Kind, ObjectInfo, TOP, UNKNOWN, event, format, operation, response,
};
use crate::wire::{Reader, Writer};

/// The bytes of its packets.
pub const PACKET: usize = 512;
/// The one storage it has.
pub const STORAGE: u32 = 0x0001_0001;

/// What is odd about it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Oddities {
    /// It does not end full packets with an empty one.
    pub no_empty_packets: bool,
    /// The header of its data is a packet of its own.
    pub header_alone: bool,
    /// It does not say how long its data is.
    pub no_length: bool,
    /// It halts its pipe rather than say that it does not know an operation.
    pub halts: bool,
    /// It lists a storage's objects all together or not at all.
    pub no_folders: bool,
    /// Its list of a folder leaves an object out.
    pub short_lists: bool,
    /// It numbers its answers 0.
    pub no_numbers: bool,
    /// It has a session that somebody left open.
    pub left_open: bool,
}

/// An object it has.
#[derive(Clone, Debug)]
pub struct Item {
    /// The folder it is in, or 0.
    pub parent: u32,
    /// Its name, as the phone says it.
    pub name: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// What is in it.
    pub bytes: Vec<u8>,
    /// How long it says that is, if not as long as it is.
    pub size: Option<u64>,
    /// When it was taken and changed, as the phone says it.
    pub date: &'static str,
}

impl Item {
    fn size(&self) -> u64 {
        self.size.unwrap_or(self.bytes.len() as u64)
    }
}

/// The phone.
#[derive(Debug)]
pub struct Fake {
    /// Its maker's number.
    pub vendor: u16,
    /// What is odd about it.
    pub odd: Oddities,
    /// The operations it knows.
    pub operations: Vec<u16>,
    /// The properties of its own that it knows.
    pub properties: Vec<u16>,
    /// The name its owner gave it.
    pub name: &'static str,
    /// Its model.
    pub model: &'static str,
    /// Its maker.
    pub maker: &'static str,
    /// The objects on it, by their numbers.
    pub items: BTreeMap<u32, Item>,
    /// It shows no storage, as it is locked.
    pub is_locked: bool,
    /// The bytes free on its storage.
    pub free: u64,
    /// How it answers the operation next asked of this number, once.
    pub fails: Option<(u16, u16)>,
    /// It never answers the operation of this number, once.
    pub is_silent: Option<u16>,
    /// It answers the operation of this number, once, only when it is asked
    /// the next, though it was taken back.
    pub is_late: Option<u16>,
    /// It sends nonsense from the operation of this number on, until it is
    /// reset.
    pub babbles: Option<u16>,
    /// It says that each folder holds so many objects, which it has not.
    pub lists: Option<u32>,
    /// The operations it was asked, in order.
    pub asked: Vec<u16>,
    /// The packets of events that wait.
    pub events: VecDeque<Vec<u8>>,
    /// How often it was reset.
    pub resets: usize,
    session: bool,
    /// What it answers late.
    late: Option<Header>,
    is_babbling: bool,
    /// The packets that wait for the computer, and whether it halts then.
    out: VecDeque<Vec<u8>>,
    halt: bool,
    /// What it was sent of a phase so far.
    into: Vec<u8>,
    /// The command whose data it waits for.
    command: Option<(Header, Vec<u32>)>,
    /// The object that was described and whose bytes come next.
    made: u32,
    edited: Vec<u32>,
    next: u32,
}

/// What Android knows.
const ANDROID: &[u16] = &[
    operation::GET_DEVICE_INFO,
    operation::OPEN_SESSION,
    operation::CLOSE_SESSION,
    operation::GET_STORAGE_IDS,
    operation::GET_STORAGE_INFO,
    operation::GET_OBJECT_HANDLES,
    operation::GET_OBJECT_INFO,
    operation::GET_OBJECT,
    operation::GET_THUMB,
    operation::DELETE_OBJECT,
    operation::SEND_OBJECT_INFO,
    operation::SEND_OBJECT,
    operation::GET_DEVICE_PROP_VALUE,
    operation::MOVE_OBJECT,
    operation::GET_PARTIAL_OBJECT,
    mtp::operation::GET_OBJECT_PROP_VALUE,
    mtp::operation::SET_OBJECT_PROP_VALUE,
    mtp::operation::GET_OBJECT_PROP_LIST,
    mtp::operation::GET_PARTIAL_OBJECT_64,
    mtp::operation::SEND_PARTIAL_OBJECT,
    mtp::operation::TRUNCATE_OBJECT,
    mtp::operation::BEGIN_EDIT_OBJECT,
    mtp::operation::END_EDIT_OBJECT,
];

impl Fake {
    /// An Android phone with nothing on it.
    pub fn android() -> Fake {
        Fake {
            vendor: 0x18d1,
            odd: Oddities::default(),
            operations: ANDROID.to_vec(),
            properties: vec![mtp::device::NAME, mtp::device::SORT],
            name: "Pixel 9",
            model: "Pixel 9",
            maker: "Google",
            items: BTreeMap::new(),
            is_locked: false,
            free: 20 << 30,
            fails: None,
            is_silent: None,
            is_late: None,
            babbles: None,
            lists: None,
            asked: Vec::new(),
            events: VecDeque::new(),
            resets: 0,
            session: false,
            late: None,
            is_babbling: false,
            out: VecDeque::new(),
            halt: false,
            into: Vec::new(),
            command: None,
            made: 0,
            edited: Vec::new(),
            next: 1,
        }
    }

    /// A camera, which is read and deleted from.
    pub fn camera() -> Fake {
        Fake {
            vendor: 0x04cb,
            operations: ANDROID[..10].to_vec(),
            properties: Vec::new(),
            maker: "FUJIFILM",
            model: "X100",
            ..Fake::android()
        }
    }

    /// An iPhone.
    pub fn iphone() -> Fake {
        Fake { vendor: 0x05ac, maker: "Apple Inc.", model: "Apple iPhone", ..Fake::camera() }
    }

    /// Puts a file on it; its number.
    pub fn file(&mut self, parent: u32, name: &str, bytes: &[u8]) -> u32 {
        self.put(parent, name, false, bytes)
    }

    /// Puts a folder on it; its number.
    pub fn folder(&mut self, parent: u32, name: &str) -> u32 {
        self.put(parent, name, true, &[])
    }

    fn put(&mut self, parent: u32, name: &str, is_folder: bool, bytes: &[u8]) -> u32 {
        let handle = self.next;
        self.next += 1;
        let (name, bytes) = (name.to_owned(), bytes.to_vec());
        let date = "20261220T101112Z";
        self.items.insert(handle, Item { parent, name, is_folder, bytes, size: None, date });
        handle
    }

    /// Tells of `code` about `handle`, in packets of 16 bytes.
    pub fn tell(&mut self, code: u16, handle: u32) {
        let mut bytes =
            Header { length: 24, kind: Kind::Event, code, transaction: 0 }.write().to_vec();
        bytes.extend(handle.to_le_bytes());
        bytes.extend([0; 8]);
        self.events.extend(bytes.chunks(16).map(<[u8]>::to_vec));
    }

    /// Whether nothing is left over of what it was asked.
    pub fn is_quiet(&self) -> bool {
        self.out.is_empty() && self.into.is_empty() && self.command.is_none()
    }

    fn info(&self, handle: u32) -> Option<ObjectInfo> {
        let item = self.items.get(&handle)?;
        Some(ObjectInfo {
            storage: STORAGE,
            format: if item.is_folder { format::ASSOCIATION } else { 0x3801 },
            size: item.size(),
            parent: item.parent,
            name: item.name.clone(),
            taken: item.date.to_owned(),
            changed: item.date.to_owned(),
            ..ObjectInfo::default()
        })
    }

    fn answer(&mut self, header: Header, code: u16, parameters: &[u32]) {
        let transaction = if self.odd.no_numbers { 0 } else { header.transaction };
        let length = (HEADER + 4 * parameters.len()) as u32;
        let mut bytes = Header { length, kind: Kind::Response, code, transaction }.write().to_vec();
        bytes.extend(parameters.iter().flat_map(|parameter| parameter.to_le_bytes()));
        self.out.push_back(bytes);
    }

    fn data(&mut self, header: Header, data: &[u8]) {
        let length = if self.odd.no_length { UNKNOWN } else { (HEADER + data.len()) as u32 };
        let mut bytes = Header { length, kind: Kind::Data, ..header }.write().to_vec();
        if self.odd.header_alone {
            self.out.push_back(std::mem::take(&mut bytes));
        }
        bytes.extend(data);
        let ends_full = bytes.len().is_multiple_of(PACKET);
        self.out.extend(bytes.chunks(PACKET).map(<[u8]>::to_vec));
        if ends_full && (self.odd.no_length || !self.odd.no_empty_packets) {
            self.out.push_back(Vec::new());
        }
        self.answer(header, response::OK, &[]);
    }

    /// Does what the phase `bytes` asks.
    fn take(&mut self, bytes: &[u8]) {
        let (header, rest) = Header::read(bytes).expect("a container");
        assert_eq!(header.length as usize, bytes.len(), "as long as it says");
        match header.kind {
            Kind::Command => {
                let mut reader = Reader::new(rest);
                let asked: Vec<u32> = std::iter::from_fn(|| reader.u32()).collect();
                self.asked.push(header.code);
                if let Some(late) = self.late.take() {
                    self.answer(late, response::OK, &[]);
                }
                if self.is_silent == Some(header.code) {
                    self.is_silent = None;
                } else if self.is_late == Some(header.code) {
                    self.is_late = None;
                    self.late = Some(header);
                } else if self.babbles == Some(header.code) {
                    self.babbles = None;
                    self.is_babbling = true;
                } else {
                    self.operation(header, &asked);
                }
            }
            Kind::Data => {
                let (command, asked) = self.command.take().expect("data that was asked for");
                assert_eq!((command.code, command.transaction), (header.code, header.transaction));
                self.taken(command, &asked, rest);
            }
            _ => panic!("no phase of a computer's"),
        }
    }

    fn operation(&mut self, header: Header, asked: &[u32]) {
        let of = |at: usize| asked.get(at).copied().unwrap_or(0);
        let code = header.code;
        let takes_data = [
            operation::SEND_OBJECT_INFO,
            operation::SEND_OBJECT,
            mtp::operation::SET_OBJECT_PROP_VALUE,
            mtp::operation::SEND_PARTIAL_OBJECT,
        ];
        if takes_data.contains(&code) {
            // It says so once it has the data.
            self.command = Some((header, asked.to_vec()));
            return;
        }
        if let Some((_, answer)) = self.fails.take_if(|(failing, _)| *failing == code) {
            return self.answer(header, answer, &[]);
        }
        if !self.operations.contains(&code) {
            if self.odd.halts {
                self.halt = true;
                return;
            }
            return self.answer(header, response::OPERATION_NOT_SUPPORTED, &[]);
        }
        if self.odd.left_open && code == operation::OPEN_SESSION {
            self.odd.left_open = false;
            self.session = true;
            return self.answer(header, response::SESSION_ALREADY_OPEN, &[]);
        }
        let needs_none =
            [operation::GET_DEVICE_INFO, operation::OPEN_SESSION, operation::CLOSE_SESSION];
        if !needs_none.contains(&code) {
            if !self.session {
                return self.answer(header, response::SESSION_NOT_OPEN, &[]);
            }
            assert_ne!(header.transaction, 0, "a session's are numbered from 1");
        }
        let gone = response::INVALID_OBJECT_HANDLE;
        match code {
            operation::GET_DEVICE_INFO => {
                let numbers = |writer: Writer, numbers: &[u16]| {
                    let writer = writer.u32(numbers.len() as u32);
                    numbers.iter().fold(writer, |writer, &number| writer.u16(number))
                };
                let is_mtp = !self.properties.is_empty();
                let writer = Writer::default().u16(100).u32(if is_mtp { 6 } else { 0 }).u16(100);
                let writer = writer.string(if is_mtp { "android.com: 1.0;" } else { "" }).u16(0);
                let writer = numbers(numbers(writer, &self.operations), &[]);
                let writer = numbers(numbers(numbers(writer, &self.properties), &[]), &[]);
                let writer = writer.string(self.maker).string(self.model);
                let bytes = writer.string("1.0").string("0A1B").done();
                assert!(DeviceInfo::read(&bytes).is_some());
                self.data(header, &bytes);
            }
            operation::OPEN_SESSION => {
                assert_eq!(of(0), 1);
                self.session = true;
                self.answer(header, response::OK, &[]);
            }
            operation::CLOSE_SESSION => {
                self.session = false;
                self.answer(header, response::OK, &[]);
            }
            operation::GET_STORAGE_IDS => {
                let ids: &[u32] = if self.is_locked { &[] } else { &[STORAGE] };
                let writer = Writer::default().u32(ids.len() as u32);
                let bytes = ids.iter().fold(writer, |writer, &id| writer.u32(id)).done();
                self.data(header, &bytes);
            }
            operation::GET_STORAGE_INFO => {
                let writer = Writer::default().u16(3).u16(2).u16(0).u64(64 << 30).u64(self.free);
                let bytes = writer.u32(0).string("Internal shared storage").string("").done();
                self.data(header, &bytes);
            }
            operation::GET_OBJECT_HANDLES => {
                if self.odd.no_folders && of(2) != 0 {
                    return self.answer(header, response::PARAMETER_NOT_SUPPORTED, &[]);
                }
                let is_wanted = |parent: u32| match of(2) {
                    0 => true,
                    TOP => parent == 0,
                    folder => parent == folder,
                };
                let there = self.items.iter().filter(|(_, item)| is_wanted(item.parent));
                let handles: Vec<u32> = match self.lists {
                    Some(count) => (1..=count).collect(),
                    None => there.map(|(&handle, _)| handle).collect(),
                };
                let writer = Writer::default().u32(handles.len() as u32);
                let bytes = handles.into_iter().fold(writer, Writer::u32).done();
                self.data(header, &bytes);
            }
            operation::GET_OBJECT_INFO => match self.info(of(0)) {
                Some(info) => self.data(header, &info.write()),
                None => self.answer(header, gone, &[]),
            },
            mtp::operation::GET_OBJECT_PROP_LIST => {
                assert_eq!(asked[1..], [0, mtp::EVERY_PROPERTY, 0, 1]);
                let there = self.items.iter().filter(|(_, item)| item.parent == asked[0]);
                let mut handles: Vec<u32> = there.map(|(&handle, _)| handle).collect();
                if self.odd.short_lists {
                    handles.pop();
                }
                let mut writer = Writer::default().u32(6 * handles.len() as u32);
                for handle in handles {
                    let info = self.info(handle).expect("one of its own");
                    let next = |writer: Writer, property: u16, kind: u16| {
                        writer.u32(handle).u16(property).u16(kind)
                    };
                    writer = next(writer, property::STORAGE, mtp::UINT32).u32(info.storage);
                    writer = next(writer, property::FORMAT, 4).u16(info.format);
                    writer = next(writer, property::SIZE, 8).u64(info.size);
                    writer = next(writer, property::NAME, mtp::STRING).string(&info.name);
                    writer = next(writer, property::CHANGED, mtp::STRING).string(&info.changed);
                    writer = next(writer, property::PARENT, mtp::UINT32).u32(info.parent);
                }
                self.data(header, &writer.done());
            }
            operation::GET_DEVICE_PROP_VALUE => {
                let bytes = if asked[0] == u32::from(mtp::device::NAME) {
                    Writer::default().string(self.name).done()
                } else {
                    3_u32.to_le_bytes().to_vec()
                };
                self.data(header, &bytes);
            }
            mtp::operation::GET_OBJECT_PROP_VALUE => {
                let size = self.items.get(&of(0)).map_or(0, Item::size);
                self.data(header, &size.to_le_bytes());
            }
            operation::GET_OBJECT
            | operation::GET_THUMB
            | operation::GET_PARTIAL_OBJECT
            | mtp::operation::GET_PARTIAL_OBJECT_64 => {
                let Some(item) = self.items.get(&of(0)) else {
                    return self.answer(header, gone, &[]);
                };
                let (from, count) = match code {
                    operation::GET_PARTIAL_OBJECT => (of(1) as usize, of(2) as usize),
                    mtp::operation::GET_PARTIAL_OBJECT_64 => (of(1) as usize, of(3) as usize),
                    _ => (0, usize::MAX),
                };
                let from = from.min(item.bytes.len());
                let to = from.saturating_add(count).min(item.bytes.len());
                let bytes = item.bytes[from..to].to_vec();
                self.data(header, &bytes);
            }
            operation::DELETE_OBJECT => {
                if self.items.remove(&of(0)).is_none() {
                    return self.answer(header, gone, &[]);
                }
                while let Some(&inside) = self
                    .items
                    .iter()
                    .find(|(_, item)| item.parent != 0 && !self.items.contains_key(&item.parent))
                    .map(|(handle, _)| handle)
                {
                    self.items.remove(&inside);
                }
                self.answer(header, response::OK, &[]);
            }
            operation::MOVE_OBJECT => {
                let (parent, handle) = (of(2), of(0));
                self.items.get_mut(&handle).expect("one it has").parent = parent;
                self.answer(header, response::OK, &[]);
            }
            mtp::operation::BEGIN_EDIT_OBJECT => {
                self.edited.push(of(0));
                self.answer(header, response::OK, &[]);
            }
            mtp::operation::TRUNCATE_OBJECT => {
                assert!(self.edited.contains(&of(0)));
                let (handle, size) = (of(0), of(1) as usize);
                self.items.get_mut(&handle).expect("one it has").bytes.resize(size, 0);
                self.answer(header, response::OK, &[]);
            }
            mtp::operation::END_EDIT_OBJECT => {
                let handle = of(0);
                self.edited.retain(|&edited| edited != handle);
                self.answer(header, response::OK, &[]);
            }
            _ => panic!("no operation it is asked: {code:#x}"),
        }
    }

    fn taken(&mut self, header: Header, asked: &[u32], bytes: &[u8]) {
        if let Some((_, answer)) = self.fails.take_if(|(failing, _)| *failing == header.code) {
            return self.answer(header, answer, &[]);
        }
        match header.code {
            operation::SEND_OBJECT_INFO => {
                let info = ObjectInfo::read(bytes).expect("a dataset");
                let is_folder = info.format == format::ASSOCIATION;
                let parent = if asked[1] == TOP { 0 } else { asked[1] };
                let handle = self.put(parent, &info.name, is_folder, &[]);
                self.made = handle;
                self.answer(header, response::OK, &[asked[0], parent, handle]);
            }
            operation::SEND_OBJECT => {
                self.items.get_mut(&self.made).expect("one it made").bytes = bytes.to_vec();
                self.answer(header, response::OK, &[]);
            }
            mtp::operation::SET_OBJECT_PROP_VALUE => {
                assert_eq!(asked[1], u32::from(property::NAME));
                let name = Reader::new(bytes).string().expect("a name");
                self.items.get_mut(&asked[0]).expect("one it has").name = name;
                self.answer(header, response::OK, &[]);
            }
            mtp::operation::SEND_PARTIAL_OBJECT => {
                assert!(self.edited.contains(&asked[0]), "written without being opened");
                assert_eq!(asked[3] as usize, bytes.len());
                let (from, to) = (asked[1] as usize, asked[1] as usize + bytes.len());
                let of = &mut self.items.get_mut(&asked[0]).expect("one it has").bytes;
                of.resize(of.len().max(to), 0);
                of[from..to].copy_from_slice(bytes);
                self.answer(header, response::OK, &[asked[3]]);
            }
            code => panic!("no operation with data: {code:#x}"),
        }
    }
}

impl Pipe for Fake {
    fn about(&self) -> About {
        About {
            vendor: self.vendor,
            product: 1,
            packet_in: PACKET,
            packet_out: PACKET,
            packet_event: 16,
        }
    }

    fn receive(&mut self, into: &mut [u8]) -> Result<usize, Fault> {
        assert!(!into.is_empty() && into.len().is_multiple_of(PACKET), "whole packets alone");
        assert!(into.len() <= TRANSFER);
        if std::mem::take(&mut self.halt) {
            return Err(Fault::Refused);
        }
        if self.is_babbling {
            into.fill(0xff);
            return Ok(into.len());
        }
        let mut length = 0;
        while length < into.len() {
            let Some(packet) = self.out.pop_front() else { return Err(Fault::TimedOut) };
            into[length..length + packet.len()].copy_from_slice(&packet);
            length += packet.len();
            if packet.len() < PACKET {
                break;
            }
        }
        Ok(length)
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        assert!(!bytes.is_empty() && bytes.len() <= TRANSFER);
        assert!(self.out.is_empty(), "nothing is asked before all was received");
        self.into.extend(bytes);
        if !bytes.len().is_multiple_of(PACKET) {
            self.end()?;
        }
        Ok(())
    }

    fn end(&mut self) -> Result<(), Fault> {
        let bytes = std::mem::take(&mut self.into);
        self.take(&bytes);
        Ok(())
    }

    fn request(&mut self, number: u8, bytes: &[u8]) -> Result<(), Fault> {
        match number {
            0x64 => assert_eq!(bytes[..2], event::CANCEL_TRANSACTION.to_le_bytes()),
            0x66 => {
                self.resets += 1;
                self.session = false;
                self.late = None;
                self.is_babbling = false;
            }
            _ => panic!("no request that sends: {number:#x}"),
        }
        self.out.clear();
        self.into.clear();
        self.command = None;
        self.halt = false;
        Ok(())
    }

    fn answer(&mut self, number: u8, into: &mut [u8]) -> Result<usize, Fault> {
        assert_eq!(number, 0x67);
        into[..2].copy_from_slice(&4_u16.to_le_bytes());
        into[2..4].copy_from_slice(&response::OK.to_le_bytes());
        Ok(4)
    }

    fn clear(&mut self) -> Result<(), Fault> {
        self.halt = false;
        Ok(())
    }

    fn limit(&mut self, _: Duration) {}

    fn rest(&mut self, _: Duration) {}

    fn event(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        Ok(self.events.pop_front())
    }
}
