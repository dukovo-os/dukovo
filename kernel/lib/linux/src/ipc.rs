// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! System V shared memory and semaphores as a Linux program asks for them
//! (ADR 0634): the commands and flags of `shmget`, `shmat`, `shmctl`,
//! `semget` and `semctl`, and the records they read and write
//! (`struct ipc64_perm`, `struct shmid64_ds`, `struct semid64_ds`,
//! `struct shminfo64`, `struct shm_info` and `struct seminfo`), as x86-64
//! Linux lays them out. The values are those of Linux's `linux/ipc.h`,
//! `linux/shm.h` and `linux/sem.h`.

use crate::errno::EINVAL;

/// `shmget`, `semget`: make the object if the key finds none.
pub const IPC_CREAT: u32 = 0o1000;
/// `shmget`, `semget`: fail if the key finds one.
pub const IPC_EXCL: u32 = 0o2000;
/// `shmget`: a segment of huge pages, which is made of small ones here.
pub const SHM_HUGETLB: u32 = 0o4000;
/// `shmget`: reserve no swap, which there is none of.
pub const SHM_NORESERVE: u32 = 0o10000;
/// `shmget`'s huge page size, in its six bits above `SHM_HUGE_SHIFT`.
const SHM_HUGE_MASK: u32 = 0x3f << 26;

/// `shmat`: attach to read only.
pub const SHM_RDONLY: u32 = 0o10000;
/// `shmat`: round the address down to [`SHMLBA`].
pub const SHM_RND: u32 = 0o20000;
/// `shmat`: replace what is mapped at the address.
pub const SHM_REMAP: u32 = 0o40000;
/// `shmat`: attach to run code from too.
pub const SHM_EXEC: u32 = 0o100000;
/// The boundary a segment is attached at: a page on x86-64.
pub const SHMLBA: u64 = 4096;

/// The bit a C library may add to a `shmctl` or `semctl` command, asking
/// for the records' 64-bit layout, the only one x86-64 has: musl always
/// adds it, and Linux drops it ([`command`]).
pub const IPC_64: u32 = 0x100;

/// `shmctl`, `semctl`: remove the object.
pub const IPC_RMID: u32 = 0;
/// `shmctl`, `semctl`: set the owner, group and permission bits.
pub const IPC_SET: u32 = 1;
/// `shmctl`, `semctl`: the object's status.
pub const IPC_STAT: u32 = 2;
/// `shmctl`, `semctl`: the system's limits.
pub const IPC_INFO: u32 = 3;
/// `shmctl`: lock the segment in memory, which it always is.
pub const SHM_LOCK: u32 = 11;
/// `shmctl`: unlock the segment.
pub const SHM_UNLOCK: u32 = 12;
/// `shmctl`: [`IPC_STAT`] of the segment at a place in the table.
pub const SHM_STAT: u32 = 13;
/// `shmctl`: what the segments use.
pub const SHM_INFO: u32 = 14;
/// `shmctl`: [`SHM_STAT`] without the read permission.
pub const SHM_STAT_ANY: u32 = 15;
/// `semctl`: the process that last operated on a semaphore.
pub const GETPID: u32 = 11;
/// `semctl`: a semaphore's value.
pub const GETVAL: u32 = 12;
/// `semctl`: every value of the set.
pub const GETALL: u32 = 13;
/// `semctl`: how many wait for a semaphore to grow.
pub const GETNCNT: u32 = 14;
/// `semctl`: how many wait for a semaphore to be zero.
pub const GETZCNT: u32 = 15;
/// `semctl`: set a semaphore's value.
pub const SETVAL: u32 = 16;
/// `semctl`: set every value of the set.
pub const SETALL: u32 = 17;
/// `semctl`: [`IPC_STAT`] of the set at a place in the table.
pub const SEM_STAT: u32 = 18;
/// `semctl`: what the sets use.
pub const SEM_INFO: u32 = 19;
/// `semctl`: [`SEM_STAT`] without the read permission.
pub const SEM_STAT_ANY: u32 = 20;

/// `struct ipc64_perm`'s size.
pub const PERM_SIZE: usize = 48;
/// `struct shmid64_ds`'s size.
pub const SHMID_DS_SIZE: usize = 112;
/// `struct semid64_ds`'s size.
pub const SEMID_DS_SIZE: usize = 104;
/// `struct shminfo64`'s size.
pub const SHMINFO_SIZE: usize = 72;
/// `struct shm_info`'s size.
pub const SHM_INFO_SIZE: usize = 48;
/// `struct seminfo`'s size.
pub const SEMINFO_SIZE: usize = 40;
/// `struct sembuf`'s size.
pub const SEMBUF_SIZE: usize = 6;
/// Linux's `SEMUSZ`, which `IPC_INFO` gives as `semusz`.
pub const SEMUSZ: u32 = 20;

/// The `mode` bit of a segment removed while attached.
pub const SHM_DEST: u32 = 0o1000;
/// The `mode` bit of a segment `SHM_LOCK` locked.
pub const SHM_LOCKED: u32 = 0o2000;

/// The command of a `shmctl` or `semctl` call whose command argument is
/// `word`: an int, without [`IPC_64`].
pub fn command(word: u64) -> u32 {
    word as u32 & !IPC_64
}

/// What `shmget` and `semget` ask besides the key and size: whether to
/// make the object, whether only a new one will do, and its permission
/// bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Get {
    /// IPC_CREAT.
    pub create: bool,
    /// IPC_EXCL.
    pub exclusive: bool,
    /// The low nine bits.
    pub mode: u32,
}

/// What `shmget`'s or `semget`'s `flags` ask. Linux takes any other bit and
/// ignores it, as it does here, and so `SHM_HUGETLB`, `SHM_NORESERVE` and a
/// huge page size, as a segment is of small pages.
pub fn get(flags: u32) -> Get {
    let _ignored = flags & (SHM_HUGETLB | SHM_NORESERVE | SHM_HUGE_MASK);
    Get { create: flags & IPC_CREAT != 0, exclusive: flags & IPC_EXCL != 0, mode: flags & 0o777 }
}

/// How `shmat` attaches a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attach {
    /// Where, 0 for anywhere.
    pub address: u64,
    /// To read only.
    pub read_only: bool,
    /// To run code from too.
    pub execute: bool,
    /// Over what is mapped there.
    pub replace: bool,
}

/// What `shmat` at `address` with `flags` asks.
///
/// # Errors
///
/// EINVAL for an address not on a page with no `SHM_RND`, for one that
/// `SHM_RND` rounds down to 0, which Linux would map at 0 and which no
/// program may have, and for `SHM_REMAP` with no address.
pub fn attach(address: u64, flags: u32) -> Result<Attach, i32> {
    let given = address;
    let address = if flags & SHM_RND != 0 { address & !(SHMLBA - 1) } else { address };
    if !address.is_multiple_of(SHMLBA)
        || (given != 0 && address == 0)
        || (flags & SHM_REMAP != 0 && address == 0)
    {
        return Err(EINVAL);
    }
    Ok(Attach {
        address,
        read_only: flags & SHM_RDONLY != 0,
        execute: flags & SHM_EXEC != 0,
        replace: flags & SHM_REMAP != 0,
    })
}

/// An object's `struct ipc64_perm`, with the ids as the caller sees them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Perm {
    /// Its key.
    pub key: i32,
    /// Its owner.
    pub uid: u32,
    /// Its group.
    pub gid: u32,
    /// Its maker.
    pub cuid: u32,
    /// Its maker's group.
    pub cgid: u32,
    /// Its permission bits, and [`SHM_DEST`] for a segment.
    pub mode: u32,
    /// Its number's sequence part.
    pub seq: u16,
}

/// A segment's or a set's status, as the caller sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Its owners and permission bits.
    pub perm: Perm,
    /// A segment's size in bytes, or a set's count of semaphores.
    pub size: u64,
    /// When a segment was last attached, or a set last operated on, in
    /// seconds; 0 for never.
    pub used: i64,
    /// When a segment was last detached, in seconds; 0 for never.
    pub detached: i64,
    /// When it was made or its status last changed, in seconds.
    pub changed: i64,
    /// The process that made a segment.
    pub creator_pid: i32,
    /// The process that last attached or detached a segment.
    pub last_pid: i32,
    /// How many attach a segment.
    pub attached: u64,
}

fn put_u16(out: &mut [u8], at: usize, value: u16) {
    out[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut [u8], at: usize, value: u64) {
    out[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn get_u32(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(word)
}

/// Writes `perm` as `struct ipc64_perm` at the start of `out`.
fn put_perm(perm: &Perm, out: &mut [u8]) {
    put_u32(out, 0, perm.key as u32);
    put_u32(out, 4, perm.uid);
    put_u32(out, 8, perm.gid);
    put_u32(out, 12, perm.cuid);
    put_u32(out, 16, perm.cgid);
    put_u32(out, 20, perm.mode);
    put_u16(out, 24, perm.seq);
}

/// Writes a segment's status as `struct shmid64_ds`.
pub fn put_shmid_ds(status: &Status, out: &mut [u8; SHMID_DS_SIZE]) {
    out.fill(0);
    put_perm(&status.perm, out);
    put_u64(out, 48, status.size);
    put_u64(out, 56, status.used as u64);
    put_u64(out, 64, status.detached as u64);
    put_u64(out, 72, status.changed as u64);
    put_u32(out, 80, status.creator_pid as u32);
    put_u32(out, 84, status.last_pid as u32);
    put_u64(out, 88, status.attached);
}

/// Writes a set's status as `struct semid64_ds`.
pub fn put_semid_ds(status: &Status, out: &mut [u8; SEMID_DS_SIZE]) {
    out.fill(0);
    put_perm(&status.perm, out);
    put_u64(out, 48, status.used as u64);
    put_u64(out, 64, status.changed as u64);
    put_u64(out, 80, status.size);
}

/// The owner, group and permission bits `IPC_SET` gives, from the
/// `struct shmid64_ds` or `struct semid64_ds` (whose `ipc64_perm` comes
/// first alike) at the start of `bytes`.
pub fn set_of(bytes: &[u8; PERM_SIZE]) -> (u32, u32, u32) {
    (get_u32(bytes, 4), get_u32(bytes, 8), get_u32(bytes, 20) & 0o777)
}

/// The limits on segments that `IPC_INFO` gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShmLimits {
    /// The largest segment, in bytes.
    pub max: u64,
    /// The most segments.
    pub count: u64,
    /// The most pages all segments hold together.
    pub pages: u64,
}

/// Writes `limits` as `struct shminfo64`, with `shmmin` 1 and `shmseg`
/// the most segments, as Linux gives them.
pub fn put_shminfo(limits: &ShmLimits, out: &mut [u8; SHMINFO_SIZE]) {
    out.fill(0);
    put_u64(out, 0, limits.max);
    put_u64(out, 8, 1);
    put_u64(out, 16, limits.count);
    put_u64(out, 24, limits.count);
    put_u64(out, 32, limits.pages);
}

/// Writes what the segments use as `struct shm_info`: `used` of them, of
/// `pages` pages together, all resident and none swapped.
pub fn put_shm_info(used: u32, pages: u64, out: &mut [u8; SHM_INFO_SIZE]) {
    out.fill(0);
    put_u32(out, 0, used);
    put_u64(out, 8, pages);
    put_u64(out, 16, pages);
}

/// The fields of `struct seminfo`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemInfo {
    /// `semmap`.
    pub map: u32,
    /// `semmni`: the most sets.
    pub sets: u32,
    /// `semmns`: the most semaphores of all sets together.
    pub total: u32,
    /// `semmnu`.
    pub undo_records: u32,
    /// `semmsl`: the most semaphores of one set.
    pub per_set: u32,
    /// `semopm`: the most operations of one call.
    pub operations: u32,
    /// `semume`.
    pub undo_entries: u32,
    /// `semusz`: [`SEMUSZ`] for `IPC_INFO`, the sets in use for
    /// `SEM_INFO`.
    pub size: u32,
    /// `semvmx`: the largest value.
    pub value_max: u32,
    /// `semaem`: the largest undo adjustment for `IPC_INFO`, the
    /// semaphores in use for `SEM_INFO`.
    pub adjust: u32,
}

/// Writes `info` as `struct seminfo`.
pub fn put_seminfo(info: &SemInfo, out: &mut [u8; SEMINFO_SIZE]) {
    let fields = [
        info.map,
        info.sets,
        info.total,
        info.undo_records,
        info.per_set,
        info.operations,
        info.undo_entries,
        info.size,
        info.value_max,
        info.adjust,
    ];
    for (index, value) in fields.into_iter().enumerate() {
        put_u32(out, index * 4, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_are_linuxs() {
        assert_eq!([IPC_CREAT, IPC_EXCL, SHM_HUGETLB, SHM_NORESERVE], [512, 1024, 2048, 4096]);
        assert_eq!([SHM_RDONLY, SHM_RND, SHM_REMAP, SHM_EXEC], [4096, 8192, 16384, 32768]);
        assert_eq!([IPC_RMID, IPC_SET, IPC_STAT, IPC_INFO], [0, 1, 2, 3]);
        assert_eq!([SHM_LOCK, SHM_UNLOCK, SHM_STAT, SHM_INFO, SHM_STAT_ANY], [11, 12, 13, 14, 15]);
        assert_eq!([GETPID, GETVAL, GETALL, GETNCNT, GETZCNT], [11, 12, 13, 14, 15]);
        assert_eq!([SETVAL, SETALL, SEM_STAT, SEM_INFO, SEM_STAT_ANY], [16, 17, 18, 19, 20]);
        assert_eq!([SHM_DEST, SHM_LOCKED, IPC_64], [0o1000, 0o2000, 0x100]);
    }

    #[test]
    fn a_command_drops_ipc_64() {
        assert_eq!(command(u64::from(IPC_64 | IPC_STAT)), IPC_STAT);
        assert_eq!(command(u64::from(SEM_STAT_ANY)), SEM_STAT_ANY);
        // -1, which no command is, stays one that is not.
        assert_eq!(command(u64::MAX), !IPC_64);
        assert_eq!(command(0xffff_0000_0000_0002), IPC_STAT);
    }

    #[test]
    fn get_takes_the_mode_and_ignores_huge_pages() {
        let flags = IPC_CREAT | IPC_EXCL | SHM_HUGETLB | (21 << 26) | 0o1640;
        assert_eq!(get(flags), Get { create: true, exclusive: true, mode: 0o640 });
        assert_eq!(get(0o600), Get { create: false, exclusive: false, mode: 0o600 });
    }

    #[test]
    fn attach_rounds_and_refuses_as_linux() {
        assert_eq!(attach(0x1234, 0), Err(EINVAL));
        assert_eq!(attach(0, SHM_REMAP), Err(EINVAL));
        let rounded = attach(0x5234, SHM_RND | SHM_RDONLY).unwrap();
        assert_eq!(
            rounded,
            Attach { address: 0x5000, read_only: true, execute: false, replace: false }
        );
        let anywhere = attach(0, SHM_EXEC).unwrap();
        assert!(anywhere.execute && !anywhere.read_only && anywhere.address == 0);
        assert!(attach(0x7000, SHM_REMAP).unwrap().replace);
        // SHM_RND of an address below the boundary would be page 0.
        assert_eq!(attach(0x10, SHM_RND), Err(EINVAL));
    }

    fn status() -> Status {
        Status {
            perm: Perm {
                key: -2,
                uid: 33,
                gid: 34,
                cuid: 0,
                cgid: 1,
                mode: 0o640 | SHM_DEST,
                seq: 3,
            },
            size: 8192,
            used: 100,
            detached: 200,
            changed: 300,
            creator_pid: 7,
            last_pid: 8,
            attached: 2,
        }
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        get_u32(bytes, at)
    }

    fn u64_at(bytes: &[u8], at: usize) -> u64 {
        let mut word = [0; 8];
        word.copy_from_slice(&bytes[at..at + 8]);
        u64::from_le_bytes(word)
    }

    #[test]
    fn shmid_ds_is_laid_out_as_on_x86_64() {
        let mut out = [0xaa; SHMID_DS_SIZE];
        put_shmid_ds(&status(), &mut out);
        assert_eq!(u32_at(&out, 0) as i32, -2);
        assert_eq!([u32_at(&out, 4), u32_at(&out, 8), u32_at(&out, 12)], [33, 34, 0]);
        assert_eq!([u32_at(&out, 16), u32_at(&out, 20)], [1, 0o1640]);
        assert_eq!(u16::from_le_bytes([out[24], out[25]]), 3);
        assert_eq!([u64_at(&out, 48), u64_at(&out, 56), u64_at(&out, 64)], [8192, 100, 200]);
        assert_eq!(u64_at(&out, 72), 300);
        assert_eq!([u32_at(&out, 80), u32_at(&out, 84)], [7, 8]);
        assert_eq!(u64_at(&out, 88), 2);
        assert!(out[96..].iter().all(|&byte| byte == 0));
        assert!(out[26..48].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn semid_ds_is_laid_out_as_on_x86_64() {
        let mut out = [0xaa; SEMID_DS_SIZE];
        put_semid_ds(&Status { size: 4, ..status() }, &mut out);
        assert_eq!(u32_at(&out, 4), 33);
        assert_eq!([u64_at(&out, 48), u64_at(&out, 56)], [100, 0]);
        assert_eq!([u64_at(&out, 64), u64_at(&out, 72)], [300, 0]);
        assert_eq!(u64_at(&out, 80), 4);
        assert!(out[88..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn set_reads_the_owner_group_and_permission_bits() {
        let mut out = [0; SHMID_DS_SIZE];
        put_shmid_ds(&status(), &mut out);
        let perm: [u8; PERM_SIZE] = out[..PERM_SIZE].try_into().unwrap();
        assert_eq!(set_of(&perm), (33, 34, 0o640));
    }

    #[test]
    fn the_info_records_are_laid_out_as_on_x86_64() {
        let mut shminfo = [0xaa; SHMINFO_SIZE];
        put_shminfo(&ShmLimits { max: 1 << 30, count: 4096, pages: 1 << 18 }, &mut shminfo);
        assert_eq!([u64_at(&shminfo, 0), u64_at(&shminfo, 8)], [1 << 30, 1]);
        assert_eq!([u64_at(&shminfo, 16), u64_at(&shminfo, 24)], [4096, 4096]);
        assert_eq!(u64_at(&shminfo, 32), 1 << 18);
        assert!(shminfo[40..].iter().all(|&byte| byte == 0));
        let mut shm_info = [0xaa; SHM_INFO_SIZE];
        put_shm_info(3, 5, &mut shm_info);
        assert_eq!(u32_at(&shm_info, 0), 3);
        assert_eq!([u64_at(&shm_info, 8), u64_at(&shm_info, 16), u64_at(&shm_info, 24)], [5, 5, 0]);
        let mut seminfo = [0; SEMINFO_SIZE];
        let info = SemInfo {
            map: 1,
            sets: 2,
            total: 3,
            undo_records: 4,
            per_set: 5,
            operations: 6,
            undo_entries: 7,
            size: 8,
            value_max: 9,
            adjust: 10,
        };
        put_seminfo(&info, &mut seminfo);
        for index in 0..10 {
            assert_eq!(u32_at(&seminfo, index * 4), index as u32 + 1);
        }
    }
}
