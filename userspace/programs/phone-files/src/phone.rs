// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A phone or a camera: what it is, its storages, and the files and folders
//! on them.
//!
//! A folder is asked for once and then kept, since a phone takes seconds to
//! name a few thousand pictures. What changes by the phone's own doing it
//! tells in events, and what changes by this computer's is kept in step
//! here.
//!
//! What the device says is not trusted: names are made fit to be names, no
//! number it gives makes room for more than arrives, and an object it cannot
//! describe is left out rather than keep the rest of its folder away. Such an
//! object is remembered and asked about again at each look at its folder
//! ([`Phone::look_at`]), since a device that is busy or was just locked
//! describes it a moment later. A folder is deleted only if the device says
//! right before that nothing is in it.

mod reading;
mod writing;

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::dates;
use crate::mtp::{self, Value};
use crate::names;
use crate::pipe::{Fault, Pipe};
use crate::ptp::{
    DeviceInfo, Header, Kind as Container, ObjectInfo, StorageInfo, TOP, UNKNOWN, event, format,
    operation, parameters, response,
};
use crate::session::{Error, Session};
use crate::wire::Reader;
use reading::Window;
pub use writing::Access;

/// Apple's USB number.
const APPLE: u16 = 0x05ac;
/// The most bytes of a list, and of a description of one thing.
const LIST: usize = 64 << 20;
const DATASET: usize = 1 << 20;
/// The most objects of a folder, the most that are known of a device, and
/// the most storages. One that names more is not believed: they would only
/// fill the memory.
const FOLDER_MAX: usize = 1 << 18;
const OBJECTS_MAX: usize = 1 << 20;
const STORAGES_MAX: usize = 64;
/// The most bytes of a small picture.
const THUMB: usize = 8 << 20;
/// From how many objects on a folder's are asked for all at once.
const AT_ONCE: usize = 8;
/// How many events are followed one by one. More, and the folders are asked
/// for again when they are wanted.
const NEWS: usize = 256;

/// The most bytes of an event: its header and five parameters, and what
/// fills the last packet.
const EVENT: usize = 1024;

/// What kind of device it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A phone or a tablet.
    #[default]
    Phone,
    /// A camera.
    Camera,
    /// Something that plays music.
    Player,
}

/// A folder: the top of a storage, or an object on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Folder {
    /// The storage's number.
    pub storage: u32,
    /// The folder's own, 0 for the storage's top.
    pub handle: u32,
}

/// A file or folder on the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    /// The folder it is in.
    pub folder: Folder,
    /// Its name there, unlike any other's.
    pub name: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// Its bytes.
    pub size: u64,
    /// Whether that is so. PTP has no words for a file of 4 GiB or more, and
    /// not every device has others for it.
    pub has_size: bool,
    /// When it was taken or made, in seconds from 1970, if it says.
    pub taken: Option<i64>,
    /// When it was changed last, likewise.
    pub changed: Option<i64>,
}

/// A storage: a phone's own, or a card in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storage {
    /// Its number.
    pub id: u32,
    /// Its name, unlike any other's of the device.
    pub name: String,
    /// What it says of itself.
    pub info: StorageInfo,
}

/// A phone or camera behind `P`.
#[derive(Debug)]
pub struct Phone<P> {
    session: Session<P>,
    info: DeviceInfo,
    name: String,
    kind: Kind,
    storages: Vec<Storage>,
    objects: HashMap<u32, Object>,
    folders: HashMap<Folder, BTreeMap<String, u32>>,
    /// The objects that the device named and has not described, each with its
    /// folder if that is known.
    undescribed: BTreeMap<u32, Option<Folder>>,
    /// Whether the device lists a folder whole as it should.
    lists_at_once: bool,
    /// The start of an event whose end has not come.
    event: Vec<u8>,
    /// The objects that came, went or changed, and whether they went.
    news: Vec<(u32, bool)>,
    /// Whether the storages may not be what they were.
    is_stale: bool,
    window: Window,
    edits: HashSet<u32>,
    era: u16,
}

impl<P: Pipe> Phone<P> {
    /// Opens a session with the device behind `pipe` and asks it what it is.
    /// Its storages it may not say yet ([`Phone::look_again`]).
    ///
    /// # Errors
    ///
    /// Why it did not say.
    pub fn new(pipe: P) -> Result<Phone<P>, Error> {
        let mut session = Session::new(pipe);
        let said = session.fetch(operation::GET_DEVICE_INFO, &[], DATASET)?;
        let info = DeviceInfo::read(&said).ok_or(Error::Broken)?;
        session.open()?;
        let mut phone = Phone {
            session,
            info,
            name: String::new(),
            kind: Kind::Phone,
            storages: Vec::new(),
            objects: HashMap::new(),
            folders: HashMap::new(),
            undescribed: BTreeMap::new(),
            lists_at_once: true,
            event: Vec::new(),
            news: Vec::new(),
            is_stale: true,
            window: Window::default(),
            edits: HashSet::new(),
            era: 0,
        };
        phone.kind = phone.asked_kind()?;
        phone.name = phone.asked_name()?;
        Ok(phone)
    }

    /// What it is called: as its owner named it, or its model.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What kind of device it is.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Whether it is Apple's, which asks its owner whether this computer may
    /// see the pictures.
    #[must_use]
    pub fn is_apples(&self) -> bool {
        self.session.about().vendor == APPLE
    }

    /// The device's own number, to know it by when it is plugged in again.
    #[must_use]
    pub fn serial(&self) -> &str {
        &self.info.serial
    }

    /// Which of its sessions it is in: the objects' numbers are good for one
    /// alone.
    #[must_use]
    pub fn era(&self) -> u16 {
        self.era
    }

    /// The way to the device.
    pub fn pipe(&mut self) -> &mut P {
        self.session.pipe()
    }

    /// Ends the session, so that the device shows that it can be unplugged.
    pub fn close(&mut self) {
        for handle in self.edits.clone() {
            let _ = self.finish(handle);
        }
        self.session.close();
    }

    /// The storages it shows: none while a phone is locked, or its owner
    /// has not let this computer see its files.
    #[must_use]
    pub fn storages(&self) -> &[Storage] {
        &self.storages
    }

    /// The storage `id`.
    #[must_use]
    pub fn storage(&self, id: u32) -> Option<&Storage> {
        self.storages.iter().find(|storage| storage.id == id)
    }

    /// The object `handle`, if a folder with it was listed.
    #[must_use]
    pub fn object(&self, handle: u32) -> Option<&Object> {
        self.objects.get(&handle)
    }

    /// Asks for the storages again if they may have changed or there are
    /// none; whether they did.
    ///
    /// # Errors
    ///
    /// Why the device does not say, other than that it does not let this
    /// computer see them.
    pub fn look_again(&mut self) -> Result<bool, Error> {
        if !self.is_stale && !self.storages.is_empty() {
            return Ok(false);
        }
        // An iPhone shows a session that was opened while it was locked
        // nothing, not even later.
        if self.storages.is_empty() && self.is_apples() {
            self.session.close();
        }
        let mut storages = match self.asked_storages() {
            Err(Error::Said(_)) => Vec::new(),
            asked => asked?,
        };
        self.is_stale = false;
        // One that is locked may name its storage and nothing on it.
        if self.is_apples() && !self.shows_anything(&storages)? {
            storages.clear();
        }
        let is_there = |id: u32| storages.iter().any(|storage| storage.id == id);
        self.folders.retain(|folder, _| is_there(folder.storage));
        self.objects.retain(|_, object| is_there(object.folder.storage));
        let may_be_there = |folder: &Option<Folder>| folder.is_none_or(|of| is_there(of.storage));
        self.undescribed.retain(|_, folder| may_be_there(folder));
        let same = |(a, b): (&Storage, &Storage)| a.id == b.id && a.name == b.name;
        let has_changed =
            self.storages.len() != storages.len() || !self.storages.iter().zip(&storages).all(same);
        self.storages = storages;
        Ok(has_changed)
    }

    /// Whether there is anything on `storages` that the device shows.
    fn shows_anything(&mut self, storages: &[Storage]) -> Result<bool, Error> {
        for storage in storages {
            match self.names(Folder { storage: storage.id, handle: 0 }) {
                Ok(names) if names.is_empty() => {}
                Ok(_) => return Ok(true),
                Err(Error::Said(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }

    /// Hears what the device tells of, and asks for its storages again if
    /// those have changed.
    ///
    /// # Errors
    ///
    /// As [`Phone::hear`] and [`Phone::look_again`].
    pub fn follow(&mut self) -> Result<(), Error> {
        self.hear()?;
        if self.is_stale {
            self.look_again()?;
        }
        Ok(())
    }

    /// Takes the events that wait. What they tell of is asked for when it is
    /// wanted next; whether they told of anything.
    ///
    /// # Errors
    ///
    /// [`Error::Unplugged`] once it is.
    pub fn hear(&mut self) -> Result<bool, Error> {
        let mut heard = false;
        let full = self.session.pipe().about().packet_event;
        loop {
            // An event longer than a packet comes in several.
            let is_last = match self.session.pipe().event() {
                Ok(Some(packet)) => {
                    self.event.extend(&packet);
                    packet.len() < full
                }
                Ok(None) => return Ok(heard),
                Err(Fault::Unplugged) => return Err(Error::Unplugged),
                Err(_) => {
                    self.event.clear();
                    return Ok(heard);
                }
            };
            if let Some((header, rest)) = Header::read(&self.event)
                && (is_last || self.event.len() >= header.length as usize)
            {
                let about = parameters(rest)[0];
                self.event.clear();
                if header.kind == Container::Event {
                    self.note(header.code, about);
                    heard = true;
                }
            } else if is_last || self.event.len() >= EVENT {
                self.event.clear();
            }
        }
    }

    /// Notes the event `code` about `handle`.
    fn note(&mut self, code: u16, handle: u32) {
        match code {
            event::OBJECT_ADDED | event::OBJECT_INFO_CHANGED => self.news.push((handle, false)),
            event::OBJECT_REMOVED => self.news.push((handle, true)),
            event::STORE_ADDED
            | event::STORE_REMOVED
            | event::STORAGE_INFO_CHANGED
            | event::DEVICE_INFO_CHANGED => self.is_stale = true,
            event::DEVICE_RESET => {
                self.session.lost();
                self.is_stale = true;
            }
            _ => {}
        }
        if self.news.len() > NEWS {
            self.forget_all();
        }
    }

    /// Looks at `folder`: it is asked for if it is not known, and otherwise
    /// what the device did not describe before is asked about again. Gives
    /// the objects that are in it, or may be, and that the device does not
    /// describe now either: [`Phone::names`] leaves them out.
    ///
    /// # Errors
    ///
    /// Why the device does not say.
    pub fn look_at(&mut self, folder: Folder) -> Result<Vec<u32>, Error> {
        self.ready()?;
        let is_known = self.folders.contains_key(&folder);
        self.names(folder)?;
        if is_known {
            for handle in self.undescribed_in(folder) {
                self.ask_about(handle)?;
            }
        }
        Ok(self.undescribed_in(folder))
    }

    /// The names of what is in `folder`, each with its object's number.
    ///
    /// # Errors
    ///
    /// Why the device does not say.
    pub fn names(&mut self, folder: Folder) -> Result<&BTreeMap<String, u32>, Error> {
        self.ready()?;
        self.follow_news()?;
        if !self.folders.contains_key(&folder) {
            let mut said = self.asked_folder(folder)?;
            if self.objects.len() + self.undescribed.len() + said.len() > OBJECTS_MAX {
                return Err(Error::Broken);
            }
            // Two of one name keep theirs from one time to the next.
            said.sort_by_key(|&(handle, _)| handle);
            self.folders.insert(folder, BTreeMap::new());
            for (handle, info) in said {
                self.keep(folder, handle, &info);
            }
        }
        // It is there: it was, or was put there.
        Ok(self.folders.entry(folder).or_default())
    }

    /// The small picture that the device has of `handle`, in a format that
    /// it says itself, most often JPEG.
    ///
    /// # Errors
    ///
    /// Why it gives none.
    pub fn thumb(&mut self, handle: u32) -> Result<Vec<u8>, Error> {
        self.ready()?;
        self.session.fetch(operation::GET_THUMB, &[handle], THUMB)
    }

    /// The bytes free on the storage `id` now.
    ///
    /// # Errors
    ///
    /// Why the device does not say.
    pub fn free(&mut self, id: u32) -> Result<u64, Error> {
        self.ready()?;
        let info = self.asked_storage(id)?;
        let free = info.free;
        if let Some(storage) = self.storages.iter_mut().find(|storage| storage.id == id) {
            storage.info = info;
        }
        Ok(free)
    }

    /// Has an open session. A new one may number the objects anew, so those
    /// that are known are forgotten, and it is another [`Phone::era`].
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn ready(&mut self) -> Result<(), Error> {
        if !self.session.is_open() {
            if !self.objects.is_empty() {
                self.era = self.era.wrapping_add(1);
            }
            self.forget_all();
            self.edits.clear();
            self.session.open()?;
        }
        Ok(())
    }

    /// That `handle` is an object of the session that is open: one of an
    /// earlier session may be another file by now.
    fn known(&mut self, handle: u32) -> Result<(), Error> {
        self.ready()?;
        let is_known = self.objects.contains_key(&handle);
        is_known.then_some(()).ok_or(Error::Said(response::INVALID_OBJECT_HANDLE))
    }

    fn forget_all(&mut self) {
        self.news.clear();
        self.objects.clear();
        self.folders.clear();
        self.undescribed.clear();
        self.window = Window::default();
    }

    /// Forgets the object `handle` and, of a folder, what is in it.
    fn forget(&mut self, handle: u32) {
        self.window.forget(handle);
        let Some(object) = self.objects.remove(&handle) else { return };
        if let Some(names) = self.folders.get_mut(&object.folder) {
            names.remove(&object.name);
        }
        let itself = Folder { storage: object.folder.storage, handle };
        let Some(names) = self.folders.remove(&itself) else { return };
        self.undescribed.retain(|_, folder| *folder != Some(itself));
        for inside in names.into_values() {
            self.forget(inside);
        }
    }

    /// Keeps the object `handle` as one in `folder`, if that is known. It is
    /// nowhere else then, whatever the device said before: a folder that is
    /// in itself would never end.
    fn keep(&mut self, folder: Folder, handle: u32, info: &ObjectInfo) {
        self.forget(handle);
        let Some(names) = self.folders.get_mut(&folder) else { return };
        let name = names::free(names::safe(&info.name, "unnamed"), |name| names.contains_key(name));
        let object = Object {
            folder,
            name: name.clone(),
            is_folder: info.format == format::ASSOCIATION,
            size: info.size,
            has_size: info.size != u64::from(UNKNOWN) && i64::try_from(info.size).is_ok(),
            taken: dates::seconds(&info.taken),
            changed: dates::seconds(&info.changed),
        };
        names.insert(name, handle);
        self.objects.insert(handle, object);
    }

    /// Asks about the objects that events told of, in the folders that are
    /// known. One that the device does not describe now stays among those it
    /// did not.
    fn follow_news(&mut self) -> Result<(), Error> {
        while let Some((handle, is_gone)) = self.news.pop() {
            // The last word on each counts.
            self.news.retain(|&(other, _)| other != handle);
            // One that is being written here is known better here.
            if self.edits.contains(&handle) {
                continue;
            }
            let folder = self.objects.get(&handle).map(|object| object.folder);
            self.forget(handle);
            if is_gone {
                self.undescribed.remove(&handle);
            } else {
                self.undescribed.insert(handle, folder);
                self.ask_about(handle)?;
            }
        }
        // Whatever goes on naming objects that it does not describe has its
        // folders asked for again, which name those that are there.
        if self.undescribed.values().filter(|folder| folder.is_none()).count() > NEWS {
            self.forget_all();
        }
        Ok(())
    }

    /// The objects in `folder`, or in one that is not known, that the device
    /// has not described.
    fn undescribed_in(&self, folder: Folder) -> Vec<u32> {
        let may_be_there = |of: &Option<Folder>| of.is_none_or(|of| of == folder);
        let there = self.undescribed.iter().filter(|(_, of)| may_be_there(of));
        there.map(|(&handle, _)| handle).collect()
    }

    /// Asks about `handle`, which was not described, and keeps it in its
    /// folder if that is known.
    fn ask_about(&mut self, handle: u32) -> Result<(), Error> {
        let info = match self.asked_object(handle)? {
            Said::Info(info) => Some(info),
            Said::Gone => None,
            Said::Nothing => return Ok(()),
        };
        let folder = self.undescribed.remove(&handle).flatten();
        let Some(info) = info else { return Ok(()) };
        let parent = if info.parent == TOP || info.parent == handle { 0 } else { info.parent };
        let storage = folder.map_or(info.storage, |folder| folder.storage);
        // Some devices list what is deeper with a folder, and some name no
        // folder that there is.
        let folder = folder.filter(|_| !self.objects.contains_key(&parent));
        self.keep(folder.unwrap_or(Folder { storage, handle: parent }), handle, &info);
        Ok(())
    }

    fn asked_kind(&mut self) -> Result<Kind, Error> {
        if self.is_apples() {
            return Ok(Kind::Phone);
        }
        let speaks_mtp = matches!(self.info.extension, mtp::EXTENSION | mtp::EXTENSION_WINDOWS)
            || self.info.extensions.contains("microsoft.com");
        Ok(match self.property(mtp::device::SORT)?.and_then(|value| value.number()) {
            Some(1 | 4) => Kind::Camera,
            Some(2 | 6) => Kind::Player,
            Some(3 | 5) => Kind::Phone,
            _ if speaks_mtp => Kind::Phone,
            _ => Kind::Camera,
        })
    }

    fn asked_name(&mut self) -> Result<String, Error> {
        let given = self.property(mtp::device::NAME)?.and_then(Value::into_text);
        let model = model(&self.info.maker, &self.info.model);
        let none = if self.kind == Kind::Camera { "Camera" } else { "Phone" };
        Ok(names::safe(&given.unwrap_or_default(), &names::safe(model, none)))
    }

    /// What the device's own property `number` is set to, if it has it.
    fn property(&mut self, number: u16) -> Result<Option<Value>, Error> {
        if !self.info.properties.contains(&number)
            || !self.info.knows(operation::GET_DEVICE_PROP_VALUE)
        {
            return Ok(None);
        }
        // The value alone, whose kind the property's number gives.
        let kind = if number == mtp::device::NAME { mtp::STRING } else { mtp::UINT32 };
        match self.session.fetch(operation::GET_DEVICE_PROP_VALUE, &[number.into()], DATASET) {
            Ok(bytes) => Ok(Value::read(kind, &mut Reader::new(&bytes))),
            Err(Error::Unplugged) => Err(Error::Unplugged),
            Err(_) => Ok(None),
        }
    }

    fn asked_storages(&mut self) -> Result<Vec<Storage>, Error> {
        self.ready()?;
        let ids = self.asked_numbers(operation::GET_STORAGE_IDS, &[])?;
        let mut storages: Vec<Storage> = Vec::new();
        for id in ids.into_iter().take(STORAGES_MAX) {
            // One with no card in it has no number below.
            if id & 0xffff == 0 || storages.iter().any(|storage| storage.id == id) {
                continue;
            }
            let info = match self.asked_storage(id) {
                Err(Error::Said(_)) => continue,
                info => info?,
            };
            let name = names::safe(&info.description, &names::safe(&info.label, "Storage"));
            let is_taken = |name: &str| storages.iter().any(|storage| storage.name == name);
            storages.push(Storage { id, name: names::free(name, is_taken), info });
        }
        Ok(storages)
    }

    fn asked_storage(&mut self, id: u32) -> Result<StorageInfo, Error> {
        let bytes = self.session.fetch(operation::GET_STORAGE_INFO, &[id], DATASET)?;
        StorageInfo::read(&bytes).ok_or(Error::Broken)
    }

    /// Whether the device says now that nothing is in `folder`.
    ///
    /// # Errors
    ///
    /// Why it does not say.
    pub fn is_empty(&mut self, folder: Folder) -> Result<bool, Error> {
        self.ready()?;
        let (handles, lists_all) = self.asked_handles_in(folder)?;
        for handle in handles {
            if handle == 0 || handle == folder.handle {
                continue;
            }
            // Of those of a whole storage, one that is not described may be
            // in the folder.
            let is_elsewhere = lists_all
                && match self.objects.get(&handle) {
                    Some(object) => object.folder != folder,
                    None => match self.asked_object(handle)? {
                        Said::Info(info) => info.parent != folder.handle,
                        Said::Gone => true,
                        Said::Nothing => false,
                    },
                };
            if !is_elsewhere {
                // What is known of it is not all.
                self.folders.remove(&folder);
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The numbers of what is in `folder`, and whether they are those of all
    /// that is on its storage.
    fn asked_handles_in(&mut self, folder: Folder) -> Result<(Vec<u32>, bool), Error> {
        let parent = if folder.handle == 0 { TOP } else { folder.handle };
        let mut handles = self.asked_handles(folder.storage, parent);
        // Some cameras do not list folder by folder.
        let lists_all = matches!(
            handles,
            Err(Error::Said(
                response::PARAMETER_NOT_SUPPORTED
                    | response::INVALID_PARENT_OBJECT
                    | response::OPERATION_NOT_SUPPORTED
            ))
        );
        if lists_all {
            handles = self.asked_handles(folder.storage, 0);
        }
        let handles = handles?;
        // Some say so and list everything all the same.
        let lists_all = lists_all || handles.contains(&folder.handle);
        Ok((handles, lists_all))
    }

    /// What the device says is in `folder`.
    fn asked_folder(&mut self, folder: Folder) -> Result<Vec<(u32, ObjectInfo)>, Error> {
        let (handles, lists_all) = self.asked_handles_in(folder)?;
        let here: HashSet<u32> = handles.iter().copied().collect();
        let mut said = match self.asked_at_once(folder, &handles)? {
            Some(said) => said,
            None => self.asked_one_by_one(&handles, (!lists_all).then_some(folder))?,
        };
        said.retain(|(handle, info)| {
            let parent = if info.parent == TOP || info.parent == *handle { 0 } else { info.parent };
            *handle != 0
                && *handle != folder.handle
                && if lists_all { parent == folder.handle } else { !here.contains(&parent) }
        });
        Ok(said)
    }

    /// Asks for each of `handles`, which are in `folder` if that is known, by
    /// itself. Those the device does not describe are left out, and noted.
    fn asked_one_by_one(
        &mut self,
        handles: &[u32],
        folder: Option<Folder>,
    ) -> Result<Vec<(u32, ObjectInfo)>, Error> {
        let mut said = Vec::with_capacity(handles.len());
        let mut left_out = 0_usize;
        for &handle in handles {
            self.undescribed.remove(&handle);
            match self.asked_object(handle)? {
                Said::Info(info) => said.push((handle, info)),
                Said::Nothing => {
                    self.undescribed.insert(handle, folder);
                    left_out += 1;
                }
                Said::Gone => {}
            }
        }
        // A folder nothing can be said of is not the same as an empty one.
        if said.is_empty() && left_out > 0 { Err(Error::Broken) } else { Ok(said) }
    }

    /// Asks for all of `handles`, which are in `folder`, at once, if there
    /// are enough of them and the device can. One that leaves out any of
    /// what is needed is not asked so again.
    fn asked_at_once(
        &mut self,
        folder: Folder,
        handles: &[u32],
    ) -> Result<Option<Vec<(u32, ObjectInfo)>>, Error> {
        if !self.lists_at_once
            || handles.len() < AT_ONCE
            || folder.handle == 0
            || !self.info.knows(mtp::operation::GET_OBJECT_PROP_LIST)
        {
            return Ok(None);
        }
        let asked = [folder.handle, 0, mtp::EVERY_PROPERTY, 0, 1];
        let bytes = match self.session.fetch(mtp::operation::GET_OBJECT_PROP_LIST, &asked, LIST) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.lists_at_once = false;
                // In a new session the folder may have another number.
                return if self.session.is_open() { Ok(None) } else { Err(error) };
            }
        };
        let said = read_list(&bytes, folder, handles);
        self.lists_at_once = said.is_some();
        Ok(said)
    }

    fn asked_object(&mut self, handle: u32) -> Result<Said, Error> {
        let bytes = match self.session.fetch(operation::GET_OBJECT_INFO, &[handle], DATASET) {
            Err(Error::Said(response::INVALID_OBJECT_HANDLE)) => return Ok(Said::Gone),
            Err(Error::Said(_)) => return Ok(Said::Nothing),
            bytes => bytes?,
        };
        let Some(mut info) = ObjectInfo::read(&bytes) else { return Ok(Said::Nothing) };
        if info.size == u64::from(UNKNOWN) && self.info.knows(mtp::operation::GET_OBJECT_PROP_VALUE)
        {
            let asked = [handle, mtp::property::SIZE.into()];
            match self.session.fetch(mtp::operation::GET_OBJECT_PROP_VALUE, &asked, DATASET) {
                Ok(bytes) => info.size = Reader::new(&bytes).u64().unwrap_or(info.size),
                Err(Error::Said(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Said::Info(info))
    }

    fn asked_handles(&mut self, storage: u32, parent: u32) -> Result<Vec<u32>, Error> {
        let asked = [storage, 0, parent];
        let mut handles = self.asked_numbers(operation::GET_OBJECT_HANDLES, &asked)?;
        handles.sort_unstable();
        handles.dedup();
        if handles.len() > FOLDER_MAX { Err(Error::Broken) } else { Ok(handles) }
    }

    fn asked_numbers(&mut self, operation: u16, parameters: &[u32]) -> Result<Vec<u32>, Error> {
        let bytes = self.session.fetch(operation, parameters, LIST)?;
        Reader::new(&bytes).u32s().ok_or(Error::Broken)
    }
}

/// What the device says of an object it was asked about.
enum Said {
    /// What it is.
    Info(ObjectInfo),
    /// That it has none such.
    Gone,
    /// Nothing that can be read.
    Nothing,
}

/// Reads the list of the properties of `handles`, all in `folder`; none if
/// it does not say of each what is needed.
fn read_list(bytes: &[u8], folder: Folder, handles: &[u32]) -> Option<Vec<(u32, ObjectInfo)>> {
    let mut said: HashMap<u32, (ObjectInfo, u8)> = HashMap::with_capacity(handles.len());
    for &handle in handles {
        let info =
            ObjectInfo { storage: folder.storage, parent: folder.handle, ..ObjectInfo::default() };
        said.insert(handle, (info, 0));
    }
    let is_whole = mtp::read_list(bytes, |handle, property, value| {
        let Some((info, needed)) = said.get_mut(&handle) else { return };
        match (property, value) {
            (mtp::property::NAME, Value::Text(name)) => {
                info.name = name;
                *needed |= 1;
            }
            (mtp::property::SIZE, Value::Number(size)) => {
                info.size = size;
                *needed |= 2;
            }
            (mtp::property::FORMAT, Value::Number(format)) => {
                info.format = u16::try_from(format).unwrap_or(format::UNDEFINED);
                *needed |= 4;
            }
            (mtp::property::PARENT, Value::Number(parent)) => {
                info.parent = u32::try_from(parent).unwrap_or(folder.handle);
            }
            (mtp::property::CREATED, Value::Text(date)) => info.taken = date,
            (mtp::property::CHANGED, Value::Text(date)) => info.changed = date,
            _ => {}
        }
    });
    let has_all = said.values().all(|(info, needed)| *needed == 7 && !info.name.is_empty());
    (is_whole && has_all)
        .then(|| said.into_iter().map(|(handle, (info, _))| (handle, info)).collect())
}

/// The `model` without its `maker`'s name, which many start with.
fn model<'a>(maker: &str, model: &'a str) -> &'a str {
    let first = maker.split_whitespace().next().unwrap_or_default();
    match model.trim().split_once(' ') {
        Some((start, rest)) if start.eq_ignore_ascii_case(first) => rest,
        _ => model.trim(),
    }
}

#[cfg(test)]
mod tests;
