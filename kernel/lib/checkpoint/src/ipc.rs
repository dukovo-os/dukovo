// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A System V object's record (ADR 0957): radix-directory(2)'s
//! `ipc_records` writes one for each shared memory segment and semaphore
//! set of a memory filesystem, and `ipc_restore` makes the object again
//! from one, at the same number and with the same key.
//!
//! Processes are named by machine number, as the kernel keeps them: Hull
//! knows which old number each new process has, and gives a record the
//! new ones before it hands it back. A segment's bytes are not in its
//! record but in a data file beside it, as a memory file's are.

use radix_abi::checkpoint::RecordKind;
use radix_posix::ipc::{IPCMNI, Perm, SEMAEM, SEMMSL, SEMVMX};
use radix_posix::numbers::NUMBER_LIMIT;

use crate::tags::ipc as tag;
use crate::{Field, RecordError, Writer, each_field, read};

/// What a System V object is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcKind {
    /// A shared memory segment.
    Segment,
    /// A semaphore set.
    Set,
}

/// The times an object keeps, in seconds since 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    /// A segment's last attach, or a set's last operation: 0 for never.
    pub used: u64,
    /// A segment's last detach: 0 for never, and for a set.
    pub detached: u64,
    /// When it was made or its status last changed.
    pub changed: u64,
}

/// What a segment keeps besides its pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SegmentState {
    /// The machine number of the process that made it.
    pub creator_pid: u64,
    /// The machine number of the last process to attach or detach it.
    pub last_pid: u64,
    /// Whether it is locked (SHM_LOCK).
    pub locked: bool,
    /// Whether it was removed while attached: it goes with its last
    /// attachment, and has no key.
    pub removed: bool,
}

/// What every record of an object starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcHead {
    /// What it is.
    pub kind: IpcKind,
    /// Its number.
    pub id: u32,
    /// Its key, owners and permission bits.
    pub perm: Perm,
    /// A segment's size in bytes, or a set's count of semaphores.
    pub size: u64,
    /// Its times.
    pub times: Times,
}

impl IpcHead {
    /// Writes its fields.
    pub fn write(&self, writer: &mut Writer<'_>) {
        let kind = match self.kind {
            IpcKind::Segment => 0,
            IpcKind::Set => 1,
        };
        let perm = &self.perm;
        writer.words(tag::OBJECT, &[kind, u64::from(self.id)]);
        writer.words(
            tag::PERM,
            &[
                // The key's bits, as an unsigned number.
                u64::from(perm.key as u32),
                u64::from(perm.owner),
                u64::from(perm.group),
                u64::from(perm.creator),
                u64::from(perm.creator_group),
                u64::from(perm.mode),
            ],
        );
        writer.u64(tag::SIZE, self.size);
        let times = &self.times;
        writer.words(tag::TIMES, &[times.used, times.detached, times.changed]);
    }
}

impl SegmentState {
    /// Writes it as a [`tag::SEGMENT`] entry.
    pub fn write(&self, writer: &mut Writer<'_>) {
        writer.words(
            tag::SEGMENT,
            &[self.creator_pid, self.last_pid, u64::from(self.locked), u64::from(self.removed)],
        );
    }
}

/// Writes the token of a segment's pages.
pub fn write_pages(writer: &mut Writer<'_>, token: u64) {
    writer.u64(tag::PAGES, token);
}

/// Writes a set's values.
pub fn write_values(writer: &mut Writer<'_>, values: &[u16]) {
    writer.parts(tag::VALUES, values.len() * 2, values.iter().map(|value| value.to_le_bytes()));
}

/// Writes the machine number of the process that last changed each of a
/// set's `count` semaphores.
pub fn write_pids(writer: &mut Writer<'_>, count: usize, pids: impl Iterator<Item = u64>) {
    // Machine numbers are below NUMBER_LIMIT, which fits.
    let pids = pids.map(|pid| u32::try_from(pid).unwrap_or(u32::MAX).to_le_bytes());
    writer.parts(tag::PIDS, count * 4, pids);
}

/// Writes process `pid`'s undo adjustments, one for each of a set's
/// semaphores.
pub fn write_undo(writer: &mut Writer<'_>, pid: u64, adjust: &[i32]) {
    // The number in four parts of two bytes, as each adjustment is.
    let pid = pid.to_le_bytes();
    let pid = pid.as_chunks::<2>().0.iter().copied();
    // An adjustment stays within SEMAEM, which fits.
    let adjust = adjust.iter().map(|&a| i16::try_from(a).unwrap_or(i16::MAX).to_le_bytes());
    writer.parts(tag::UNDO, 8 + 2 * adjust.len(), pid.chain(adjust));
}

/// A process's undo adjustments in a set: a [`tag::UNDO`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undo<'a> {
    /// The process's machine number.
    pub pid: u64,
    /// Its adjustments, as 16-bit numbers.
    adjust: &'a [u8],
}

impl<'a> Undo<'a> {
    /// The adjustment for each semaphore, in order.
    pub fn adjustments(&self) -> impl Iterator<Item = i32> + 'a {
        self.adjust.as_chunks::<2>().0.iter().map(|bytes| i32::from(i16::from_le_bytes(*bytes)))
    }

    fn read(field: &Field<'a>, count: u64) -> Result<Undo<'a>, RecordError> {
        let len = usize::try_from(count).ok().and_then(|count| count.checked_mul(2));
        if len.and_then(|len| len.checked_add(8)) != Some(field.value.len()) {
            return Err(RecordError::Size(field.tag));
        }
        let (pid, adjust) = field.value.split_at(8);
        let mut word = [0u8; 8];
        word.copy_from_slice(pid);
        let undo = Undo { pid: u64::from_le_bytes(word), adjust };
        if !valid_pid(undo.pid) || undo.adjustments().any(|a| !(-SEMAEM..=SEMAEM).contains(&a)) {
            return Err(RecordError::Invalid(field.tag));
        }
        Ok(undo)
    }
}

/// Whether `pid` may be a process's machine number.
fn valid_pid(pid: u64) -> bool {
    pid != 0 && pid < u64::from(NUMBER_LIMIT)
}

/// A System V object's record, read and checked.
#[derive(Clone, Copy, Debug)]
pub struct IpcRecord<'a> {
    /// The record, for its undo entries.
    bytes: &'a [u8],
    /// What every record holds.
    pub head: IpcHead,
    /// What a segment keeps; all zero for a set.
    pub segment: SegmentState,
    /// The token of a segment's pages, if it was written.
    pub pages: Option<u64>,
    /// A set's values, as 16-bit numbers.
    values: &'a [u8],
    /// A set's last changers, as 32-bit numbers.
    pids: &'a [u8],
}

impl<'a> IpcRecord<'a> {
    /// Reads the ipc record at the start of `bytes`, checking each value
    /// as `shmget`, `semget` and `semctl` would.
    ///
    /// # Errors
    ///
    /// What makes the bytes no ipc record, a field of the wrong size or
    /// twice, [`RecordError::Missing`] without what its kind needs, and
    /// [`RecordError::Invalid`] for a value no object has.
    pub fn read(bytes: &'a [u8]) -> Result<IpcRecord<'a>, RecordError> {
        let (mut object, mut perm, mut size, mut times) = (None, None, None, Times::default());
        let (mut segment, mut pages, mut values, mut pids) = (None, None, None, None);
        let mut undos = false;
        each_field(bytes, RecordKind::Ipc, |field| {
            let invalid = RecordError::Invalid(field.tag);
            match field.tag {
                tag::OBJECT => {
                    let [kind, id] = field.words::<2>()?;
                    let kind = match kind {
                        0 => IpcKind::Segment,
                        1 => IpcKind::Set,
                        _ => return Err(invalid),
                    };
                    // A number is a sequence number times IPCMNI and a
                    // place, and an `int`.
                    let id = u32::try_from(id).ok().filter(|&id| i32::try_from(id).is_ok());
                    object = Some((kind, id.ok_or(invalid)?));
                }
                tag::PERM => perm = Some(read_perm(&field)?),
                tag::SIZE => size = Some(field.u64()?),
                tag::TIMES => {
                    let [used, detached, changed] = field.words::<3>()?;
                    times = Times { used, detached, changed };
                }
                tag::SEGMENT => {
                    let [creator_pid, last_pid, locked, removed] = field.words::<4>()?;
                    let yes = |word: u64| if word <= 1 { Ok(word == 1) } else { Err(invalid) };
                    let state = SegmentState {
                        creator_pid,
                        last_pid,
                        locked: yes(locked)?,
                        removed: yes(removed)?,
                    };
                    if !valid_pid(creator_pid) || (last_pid != 0 && !valid_pid(last_pid)) {
                        return Err(invalid);
                    }
                    segment = Some(state);
                }
                tag::PAGES => pages = Some(field.u64()?),
                tag::VALUES => {
                    let (values_of, rest) = field.value.as_chunks::<2>();
                    if !rest.is_empty() {
                        return Err(RecordError::Size(field.tag));
                    }
                    if values_of.iter().any(|v| i32::from(u16::from_le_bytes(*v)) > SEMVMX) {
                        return Err(invalid);
                    }
                    values = Some(field.value);
                }
                tag::PIDS => {
                    let (pids_of, rest) = field.value.as_chunks::<4>();
                    if !rest.is_empty() {
                        return Err(RecordError::Size(field.tag));
                    }
                    // 0 for a semaphore no process changed yet.
                    let bad = |pid: &[u8; 4]| {
                        let pid = u64::from(u32::from_le_bytes(*pid));
                        pid != 0 && !valid_pid(pid)
                    };
                    if pids_of.iter().any(bad) {
                        return Err(invalid);
                    }
                    pids = Some(field.value);
                }
                tag::UNDO => undos = true,
                other => return Err(RecordError::Tag(other)),
            }
            Ok(())
        })?;
        let (kind, id) = object.ok_or(RecordError::Missing(tag::OBJECT))?;
        let perm = perm.ok_or(RecordError::Missing(tag::PERM))?;
        let size = size.ok_or(RecordError::Missing(tag::SIZE))?;
        let head = IpcHead { kind, id, perm, size, times };
        let record = match kind {
            IpcKind::Segment => {
                if values.is_some() || pids.is_some() || undos || size == 0 {
                    return Err(RecordError::Invalid(if size == 0 {
                        tag::SIZE
                    } else {
                        tag::OBJECT
                    }));
                }
                let segment = segment.ok_or(RecordError::Missing(tag::SEGMENT))?;
                // A removed segment has no key.
                if segment.removed && perm.key != radix_posix::ipc::PRIVATE {
                    return Err(RecordError::Invalid(tag::PERM));
                }
                IpcRecord { bytes, head, segment, pages, values: &[], pids: &[] }
            }
            IpcKind::Set => {
                if segment.is_some() || pages.is_some() || times.detached != 0 {
                    return Err(RecordError::Invalid(tag::OBJECT));
                }
                if size == 0 || size > u64::from(SEMMSL) {
                    return Err(RecordError::Invalid(tag::SIZE));
                }
                let values = values.ok_or(RecordError::Missing(tag::VALUES))?;
                let pids = pids.ok_or(RecordError::Missing(tag::PIDS))?;
                if values.len() as u64 != size * 2 {
                    return Err(RecordError::Size(tag::VALUES));
                }
                if pids.len() as u64 != size * 4 {
                    return Err(RecordError::Size(tag::PIDS));
                }
                let segment = SegmentState::default();
                IpcRecord { bytes, head, segment, pages: None, values, pids }
            }
        };
        // Each undo entry has an adjustment for each semaphore. A process
        // named twice the kernel refuses as it takes them.
        for undo in record.undo_fields() {
            Undo::read(&undo, size)?;
        }
        Ok(record)
    }

    /// The undo entries, as fields.
    fn undo_fields(&self) -> impl Iterator<Item = Field<'a>> + 'a {
        read(self.bytes, RecordKind::Ipc)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|field| field.tag == tag::UNDO)
    }

    /// The place in its table the object's number gives.
    #[must_use]
    pub fn place(&self) -> u32 {
        self.head.id % IPCMNI
    }

    /// A set's values, one for each semaphore.
    pub fn values(&self) -> impl Iterator<Item = u16> + 'a {
        self.values.as_chunks::<2>().0.iter().map(|bytes| u16::from_le_bytes(*bytes))
    }

    /// For each of a set's semaphores, the machine number of the process
    /// that last changed it, 0 for none.
    pub fn pids(&self) -> impl Iterator<Item = u64> + 'a {
        self.pids.as_chunks::<4>().0.iter().map(|bytes| u64::from(u32::from_le_bytes(*bytes)))
    }

    /// A set's undo entries, in order.
    pub fn undos(&self) -> impl Iterator<Item = Undo<'a>> + 'a {
        let count = self.head.size;
        self.undo_fields().filter_map(move |field| Undo::read(&field, count).ok())
    }
}

/// An object's key, owners and mode, from a [`tag::PERM`] entry.
fn read_perm(field: &Field<'_>) -> Result<Perm, RecordError> {
    let [key, owner, group, creator, creator_group, mode] = field.words::<6>()?;
    let invalid = RecordError::Invalid(field.tag);
    let fit = |word: u64| u32::try_from(word).map_err(|_| invalid);
    if mode > 0o777 {
        return Err(invalid);
    }
    Ok(Perm {
        // The key's bits.
        key: fit(key)? as i32,
        owner: fit(owner)?,
        group: fit(group)?,
        creator: fit(creator)?,
        creator_group: fit(creator_group)?,
        mode: mode as u16,
    })
}

#[cfg(test)]
mod tests;
