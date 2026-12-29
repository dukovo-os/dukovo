// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files mapped shared (ADR 1420), each byte checked both ways: what a
//! store puts in the file, and what a `write` puts in the mapping.
//!
//! [`run`] is alone with its files and takes their mappings apart in each
//! way there is. [`store`] and [`write_back`] run on two CPUs: one stores
//! to every page of a file once, round after round, while the other syncs
//! the file and maps and cuts files beside it. The files are a tmpfs's,
//! which a sync leaves in memory: that stores survive a write-back to a disk
//! `userspace/posix/mapped.c` checks. [`tables`] maps more than its domain's
//! memory limit has page tables for (ADR 1422).

use libradix::SYS;
use libradix::abi::address_space::{self, MapFlags, PAGE_SIZE, RemapFlags, SyncFlags};
use libradix::abi::capability::{ObjectKind, Rights};
use libradix::abi::startup::{SLOT_FIRST_EXTRA, SLOT_SPACE};
use libradix::abi::{directory, file, memory, syscalls};

use crate::probe::raw_call;
use crate::{Argument, check, checks, fails, ok};

const DIRECTORY: u32 = SLOT_FIRST_EXTRA;
/// A memory object of 4 MiB.
const MEMORY: u32 = SLOT_FIRST_EXTRA + 1;

const FILE: u32 = 96;
const OTHER: u32 = 97;
const READER: u32 = 98;
const FRAME: u32 = 99;

const READ: Rights = Rights::READ;
const RW: Rights = Rights::READ.union(Rights::WRITE);
const NONE: Rights = Rights::NONE;

/// Where the mappings go: a large page's boundary.
const AT: u64 = 0x40_0000_0000;
const LARGE_PAGES: u64 = 512;

fn page(n: u64) -> u64 {
    AT + n * PAGE_SIZE
}

/// The byte at `address`, which the caller knows is mapped.
fn load(address: u64) -> u8 {
    // SAFETY: only this module maps what is at the addresses it uses, as
    // memory that Rust knows nothing of, and passes ones that can be read.
    unsafe { (address as *const u8).read_volatile() }
}

/// Stores `byte` at `address`, which the caller knows can be written.
fn put(address: u64, byte: u8) {
    // SAFETY: as in `load`, with ones that can be written.
    unsafe { (address as *mut u8).write_volatile(byte) }
}

/// Opens `name`, made if it is not there, into `slot`.
fn open(name: &[u8], rights: Rights, slot: u32) -> bool {
    let create = directory::OpenFlags::CREATE;
    ok!(directory::open(&SYS, DIRECTORY, name, create, rights, slot, 0o644), "open a file")
        .is_some()
}

/// Maps `pages` pages of `file` from its page `first`, shared, at
/// `address` whatever is there.
fn map(address: u64, pages: u64, rights: Rights, file: u32, first: u64) -> bool {
    let flags = MapFlags::SHARED.union(MapFlags::FIXED);
    let (size, offset) = (pages * PAGE_SIZE, first * PAGE_SIZE);
    ok!(
        address_space::map_file(&SYS, SLOT_SPACE, address, size, rights, flags, file, offset),
        "map a file"
    )
    .is_some()
}

fn unmap(address: u64, pages: u64) {
    ok!(syscalls::unmap(&SYS, SLOT_SPACE, address, pages), "unmap a file");
}

fn protect(address: u64, pages: u64, rights: Rights) {
    let size = pages * PAGE_SIZE;
    ok!(address_space::protect(&SYS, SLOT_SPACE, address, size, rights), "protect a mapping");
}

/// The byte `read` finds at `offset` of `file`; `None` past its end.
fn read(file: u32, offset: u64) -> Option<u8> {
    let mut byte = [0];
    let count = ok!(file::read(&SYS, file, offset, &mut byte), "read a file")?.count;
    (count == 1).then_some(byte[0])
}

fn write(file: u32, offset: u64, byte: u8) {
    ok!(file::write(&SYS, file, offset, &[byte]), "write a file");
}

fn set_size(file: u32, size: u64) {
    ok!(file::set_size(&SYS, file, size), "size a file");
}

/// Checks that the kernel finds nothing to read at `address`: that a fault
/// there is one the program could not go on from.
fn faults(address: u64, what: &str) {
    fails!(raw_call(OTHER, file::WRITE, &[0, address, 1]), BadAddress, "{what}");
}

/// The checks a program makes alone.
pub fn run() -> u64 {
    if open(b"file", RW, FILE) && open(b"other", RW, OTHER) && open(b"file", READ, READER) {
        both_ways();
        rights();
        ends();
        pieces();
        moves();
        syncs();
        beside_a_large_page();
    }
    checks::failures()
}

/// A store is in the file at once, and a write in the mapping.
fn both_ways() {
    set_size(FILE, 20 * PAGE_SIZE);
    if !map(page(0), 20, RW, FILE, 0) || !map(page(32), 20, READ, READER, 0) {
        return;
    }
    for n in 0..20 {
        check!(load(page(n)) == 0, "page {n} of a new file is not zero");
        put(page(n) + n, 1);
        check!(read(READER, n * PAGE_SIZE + n) == Some(1), "a store to page {n} is not in it");
        check!(load(page(32 + n) + n) == 1, "a store to page {n} is not in the other mapping");
        write(FILE, n * PAGE_SIZE + 77, 2);
        check!(load(page(n) + 77) == 2, "a write to page {n} is not in the mapping");
    }
    // The file's page goes from the mapping to itself, and to a file whose
    // page is mapped nowhere.
    for (to, n) in [(FILE, 3), (OTHER, 0)] {
        let whole = [n * PAGE_SIZE, page(9), PAGE_SIZE];
        ok!(raw_call(to, file::WRITE, &whole), "write a file from its mapping");
        check!(read(to, n * PAGE_SIZE + 77) == Some(2), "a page written from a mapping is lost");
        check!(read(to, n * PAGE_SIZE + 9) == Some(1), "a page written from a mapping is lost");
    }
    ok!(raw_call(FILE, file::READ, &[9 * PAGE_SIZE, page(5), PAGE_SIZE]), "read into a mapping");
    check!(read(READER, 5 * PAGE_SIZE + 9) == Some(1), "a read into a mapping is not in the file");
    ok!(file::sync(&SYS, FILE), "sync a mapped file");
    put(page(0), 3);
    check!(read(READER, 0) == Some(3), "a store after a sync is not in the file");
    unmap(page(0), 20);
    unmap(page(32), 20);
    faults(page(0), "a file that was unmapped");
    check!(read(READER, 77) == Some(2), "a file lost its data with its mapping");
}

/// Only a file open to write may be mapped to be written, then or later.
fn rights() {
    let shared = MapFlags::SHARED;
    let size = PAGE_SIZE;
    fails!(
        address_space::map_file(&SYS, SLOT_SPACE, 0, size, RW, shared, READER, 0),
        MissingRights,
        "a writable mapping of a file open to read"
    );
    if !map(page(0), 1, READ, READER, 0) {
        return;
    }
    fails!(
        address_space::protect(&SYS, SLOT_SPACE, page(0), size, RW),
        MissingRights,
        "write access to a mapping of a file open to read"
    );
    fails!(
        raw_call(FILE, file::READ, &[0, page(0), 1]),
        BadAddress,
        "a read into a mapping that cannot be written"
    );
    if !map(page(0), 1, READ, FILE, 0) {
        return;
    }
    let before = load(page(0) + 5);
    protect(page(0), 1, RW);
    put(page(0) + 5, before + 1);
    check!(read(READER, 5) == Some(before + 1), "a store after protect is not in the file");
    protect(page(0), 1, NONE);
    faults(page(0), "a mapping without access");
    protect(page(0), 1, READ);
    check!(load(page(0) + 5) == before + 1, "a page lost its data without access");
    protect(page(0), 1, RW);
    put(page(0) + 5, before);
    check!(read(READER, 5) == Some(before), "a store after protect again is not in the file");
    ok!(address_space::forget(&SYS, SLOT_SPACE, page(0), size), "forget a file's page");
    check!(load(page(0) + 5) == before, "a page forgotten lost its data");
    unmap(page(0), 1);
}

/// The file ends where it ends, however long the mapping is.
fn ends() {
    set_size(FILE, 2 * PAGE_SIZE + 100);
    if !map(page(0), 5, RW, FILE, 0) {
        return;
    }
    faults(page(3), "a page past the end of its file");
    // The rest of the last page belongs to nobody, and is zero again
    // once it is the file's.
    put(page(2) + 99, 7);
    put(page(2) + 100, 8);
    check!(read(FILE, 2 * PAGE_SIZE + 100).is_none(), "a store past the end made a file longer");
    ok!(file::sync(&SYS, FILE), "sync a mapped file");
    set_size(FILE, 4 * PAGE_SIZE);
    check!(load(page(2) + 99) == 7, "a file's last byte is lost as it grows");
    check!(load(page(2) + 100) == 0, "a file grew by what was past its end");
    check!(load(page(3)) == 0, "a page a file grew by is not zero");
    put(page(3), 9);
    set_size(FILE, PAGE_SIZE + 1);
    faults(page(2), "a page that was cut off");
    faults(page(3), "a page that was cut off");
    set_size(FILE, 4 * PAGE_SIZE);
    for (at, was) in [(page(2) + 99, 7), (page(3), 9)] {
        let now = load(at);
        check!(now == 0, "{now} where {was} was before the file was cut");
    }
    unmap(page(0), 5);
    // Each byte of a mapping has an offset in its file, however far on.
    let last = u64::MAX - (PAGE_SIZE - 1);
    let map_last =
        address_space::map_file(&SYS, SLOT_SPACE, 0, PAGE_SIZE, READ, MapFlags::SHARED, FILE, last);
    fails!(map_last, InvalidArgument, "a mapping past the last offset");
    if map(page(0), 1, READ, FILE, last / PAGE_SIZE - 1) {
        let none = RemapFlags::NONE;
        let two = 2 * PAGE_SIZE;
        fails!(
            address_space::remap(&SYS, SLOT_SPACE, page(0), PAGE_SIZE, two, none, 0),
            InvalidArgument,
            "a mapping that grows past the last offset"
        );
        faults(page(0), "a page far past the end of its file");
        unmap(page(0), 1);
    }
}

/// A mapping stays one with its file as its pieces go and grow.
fn pieces() {
    const PAGES: u64 = 12;
    set_size(FILE, PAGES * PAGE_SIZE);
    if !map(page(0), PAGES, RW, FILE, 0) {
        return;
    }
    let store = |pages: &[u64], byte: u8| {
        for &n in pages {
            put(page(n), byte);
            check!(read(READER, n * PAGE_SIZE) == Some(byte), "page {n} of a piece is not in it");
        }
    };
    store(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], 1);
    unmap(page(4), 4);
    store(&[0, 3, 8, 11], 2);
    // What takes the place of the middle is not the file's.
    let anonymous = PAGE_SIZE * 2;
    let fixed = MapFlags::FIXED;
    ok!(
        address_space::map_anonymous(&SYS, SLOT_SPACE, page(6), anonymous, RW, fixed),
        "map memory between two pieces"
    );
    put(page(6), 3);
    // The first piece grows up to it, over pages the window showed before.
    let grown = address_space::remap(
        &SYS,
        SLOT_SPACE,
        page(2),
        2 * PAGE_SIZE,
        4 * PAGE_SIZE,
        RemapFlags::NONE,
        0,
    );
    ok!(grown, "grow a piece where it is");
    store(&[2, 4, 5, 9], 4);
    ok!(file::sync(&SYS, FILE), "sync a file in pieces");
    store(&[1, 4, 10], 5);
    set_size(FILE, 4 * PAGE_SIZE);
    for n in [4, 5, 8, 11] {
        faults(page(n), "a page of a piece that was cut off");
    }
    check!(load(page(6)) == 3, "a cut took memory between two pieces");
    store(&[0, 3], 6);
    unmap(page(0), PAGES);
}

/// A mapping that moves, grows as it moves, or is mapped twice.
fn moves() {
    set_size(FILE, 0);
    set_size(FILE, 8 * PAGE_SIZE);
    if !map(page(0), 4, RW, FILE, 2) {
        return;
    }
    put(page(1), 1);
    let to = RemapFlags::MAY_MOVE.union(RemapFlags::FIXED);
    let remap = |from: u64, pages: u64, new: u64, at: u64| {
        let (size, new_size) = (pages * PAGE_SIZE, new * PAGE_SIZE);
        ok!(
            address_space::remap(&SYS, SLOT_SPACE, page(from), size, new_size, to, page(at)),
            "move a mapping"
        )
        .is_some()
    };
    // Its last three pages go to page 40, as five.
    if !remap(1, 3, 5, 40) {
        return;
    }
    faults(page(1), "where a mapping moved from");
    check!(load(page(40)) == 1, "a page lost its data as its mapping moved");
    for n in 0..5 {
        put(page(40 + n) + 1, 2);
        check!(read(READER, (3 + n) * PAGE_SIZE + 1) == Some(2), "a store to a moved page is lost");
    }
    // A size of 0 maps the pages a second time.
    if !remap(40, 0, 2, 50) {
        return;
    }
    put(page(50) + 2, 3);
    check!(load(page(40) + 2) == 3, "two mappings of a page differ");
    set_size(FILE, 3 * PAGE_SIZE);
    faults(page(40), "a page cut off in a moved mapping");
    faults(page(50), "a page cut off in a second mapping");
    check!(load(page(0)) == 0, "a page that did not move is lost");
    unmap(page(0), 1);
    unmap(page(40), 5);
    unmap(page(50), 2);
}

/// `sync` passes over what shows no file, and says where nothing is.
fn syncs() {
    set_size(FILE, 4 * PAGE_SIZE);
    set_size(OTHER, 4 * PAGE_SIZE);
    if !map(page(0), 4, RW, FILE, 0) || !map(page(4), 4, RW, OTHER, 0) {
        return;
    }
    put(page(1), 1);
    put(page(5), 1);
    let sync = |first: u64, pages: u64, flags| {
        address_space::sync(&SYS, SLOT_SPACE, page(first), pages * PAGE_SIZE, flags)
    };
    let wait = SyncFlags::WAIT;
    ok!(sync(0, 8, wait), "sync two mapped files");
    ok!(sync(1, 1, SyncFlags::NONE), "sync a page without waiting");
    check!(load(page(1)) == 1 && load(page(5)) == 1, "a sync took a mapped page");
    fails!(sync(0, 9, wait), NotMapped, "sync a mapping and what is after it");
    unmap(page(2), 1);
    fails!(sync(0, 8, wait), NotMapped, "sync a mapping with a hole");
    fails!(sync(2, 1, SyncFlags::NONE), NotMapped, "sync where nothing is");
    ok!(sync(3, 5, wait), "sync after the hole");
    fails!(sync(0, 0, wait), InvalidArgument, "sync nothing");
    let at = page(0) + 1;
    let unaligned = address_space::sync(&SYS, SLOT_SPACE, at, PAGE_SIZE, wait);
    fails!(unaligned, InvalidArgument, "sync from within a page");
    unmap(page(0), 2);
    unmap(page(3), 5);
}

/// A window's addresses may become a frame's, mapped with large pages,
/// which a cut of the file passes over.
fn beside_a_large_page() {
    set_size(FILE, 3 * LARGE_PAGES * PAGE_SIZE);
    let made = memory::retype(&SYS, MEMORY, ObjectKind::Frame, 9, FRAME, 1);
    if ok!(made, "retype a large frame").is_none() || !map(page(0), 3 * LARGE_PAGES, RW, FILE, 0) {
        return;
    }
    for n in [600, 700, 1100] {
        put(page(n), 1);
    }
    unmap(page(LARGE_PAGES), LARGE_PAGES);
    let at = page(LARGE_PAGES);
    ok!(syscalls::map(&SYS, SLOT_SPACE, FRAME, at, RW, 0, LARGE_PAGES), "map a large frame");
    put(page(600), 2);
    put(page(700), 2);
    set_size(FILE, 650 * PAGE_SIZE);
    check!(load(page(600)) == 2 && load(page(700)) == 2, "a cut took a frame's pages");
    faults(page(1100), "a page cut off after a frame");
    unmap(page(0), 3 * LARGE_PAGES);
}

/// The pages of the file that two programs work on, and the page of the
/// file `turn` that says how far [`store`] is: the round it is in, or
/// [`DONE`].
const SHARED_PAGES: u64 = 256;
const DONE: u8 = u8::MAX;

/// Opens and maps what the two programs share: the file at [`AT`] and the
/// turn after it.
fn share() -> bool {
    open(b"shared", RW, FILE)
        && open(b"turn", RW, OTHER)
        && ok!(file::set_size(&SYS, FILE, SHARED_PAGES * PAGE_SIZE), "size a file").is_some()
        && ok!(file::set_size(&SYS, OTHER, 1), "size a file").is_some()
        && map(page(0), SHARED_PAGES, RW, FILE, 0)
        && map(page(SHARED_PAGES), 1, RW, OTHER, 0)
}

/// Stores to every page of a file once a round, and checks that each is in
/// the file, while [`write_back`] maps and cuts beside it.
pub fn store(argument: Argument) -> u64 {
    if !share() {
        return checks::failures();
    }
    for round in 0..argument.rounds {
        let byte = 1 + (round % 200) as u8;
        put(page(SHARED_PAGES), byte);
        for n in 0..SHARED_PAGES {
            put(page(n) + n, byte);
        }
        let lost =
            (0..SHARED_PAGES).filter(|&n| read(FILE, n * PAGE_SIZE + n) != Some(byte)).count();
        check!(lost == 0, "{lost} stores of round {round} are not in the file");
    }
    put(page(SHARED_PAGES), DONE);
    checks::failures()
}

/// Syncs the file that [`store`] stores to again and again, takes its own
/// view of it apart and maps it afresh, and cuts another file it has
/// mapped, until `store` is done.
pub fn write_back() -> u64 {
    if !share() || !open(b"cut", RW, READER) {
        return checks::failures();
    }
    let turn = page(SHARED_PAGES);
    let mut round = 0;
    while load(turn) != DONE && checks::failures() == 0 {
        round += 1;
        ok!(file::sync(&SYS, FILE), "sync a file");
        let n = round % (SHARED_PAGES - 4);
        let _ = load(page(n));
        unmap(page(n), 3);
        ok!(file::sync(&SYS, FILE), "sync a file");
        map(page(n), 3, RW, FILE, n);
        set_size(READER, 8 * PAGE_SIZE);
        map(page(300), 8, RW, READER, 0);
        put(page(300 + round % 8), 1);
        ok!(file::sync(&SYS, READER), "sync a file");
        set_size(READER, 0);
        faults_in(READER, page(300 + round % 8));
    }
    checks::failures()
}

/// [`faults`] with `file` as the file that is written.
fn faults_in(file: u32, address: u64) {
    fails!(raw_call(file, file::WRITE, &[0, address, 1]), BadAddress, "a page that was cut off");
}

/// Fills its domain, whose memory limit is `argument.rounds` pages, with
/// page tables, in each way there is to ask for more of them than there is
/// room for.
pub fn tables(argument: Argument) -> u64 {
    let retyped = || {
        let made = memory::retype(&SYS, MEMORY, ObjectKind::Frame, 9, FRAME, 1);
        ok!(made, "retype a large frame").is_some()
    };
    if !open(b"sparse", RW, FILE) || !open(b"other", RW, OTHER) || !retyped() {
        return checks::failures();
    }
    set_size(FILE, SPARSE * LARGE_PAGES * PAGE_SIZE);
    // The page tables of the first mapping make room for the second's.
    let [first, second] = [0, 2 * SPARSE].map(|at| {
        let filled = fill(page(at * LARGE_PAGES));
        unmap(page(at * LARGE_PAGES), SPARSE * LARGE_PAGES);
        filled
    });
    check!(
        first > 16 && first < argument.rounds && first.abs_diff(second) < 8,
        "{first} page tables, then {second}, fit in {} pages",
        argument.rounds
    );
    cuts_with_no_room();
    moves_with_no_room();
    checks::failures()
}

/// How many large pages' worth of a file [`fill`] maps.
const SPARSE: u64 = 2048;

/// Maps a file that has only holes at `start` and reads a page in each
/// 2 MiB of it, each of which takes a page table, until the domain has no
/// room for another; how many it had room for.
fn fill(start: u64) -> u64 {
    if !map(start, SPARSE * LARGE_PAGES, READ, FILE, 0) {
        return 0;
    }
    let touch = |n: u64| {
        let from = start + n * LARGE_PAGES * PAGE_SIZE;
        raw_call(OTHER, file::WRITE, &[0, from, 1]).is_ok()
    };
    let filled = (0..SPARSE).take_while(|&n| touch(n)).count() as u64;
    // The kernel refuses it again, and the program goes on.
    check!(!touch(filled), "a page table was made past the memory limit");
    filled
}

/// A large page that a range cuts through becomes a page table: a program
/// whose domain is full gets no more of them however often it asks, and
/// each cut once there is room.
fn cuts_with_no_room() {
    const CUTS: u64 = 20;
    let large = |n: u64| page(n * LARGE_PAGES);
    for n in 0..2 * CUTS {
        let mapped = syscalls::map(&SYS, SLOT_SPACE, FRAME, large(n), RW, 0, LARGE_PAGES);
        ok!(mapped, "map a large frame");
    }
    fill(page(2 * SPARSE * LARGE_PAGES));
    // From the middle of a large page to the middle of the next.
    let cut = |n: u64| syscalls::unmap(&SYS, SLOT_SPACE, large(2 * n) + 256 * PAGE_SIZE, 512);
    let made = (0..CUTS).filter(|&n| cut(n).is_ok()).count();
    check!(made <= 1, "{made} cuts had room in a full domain");
    unmap(page(2 * SPARSE * LARGE_PAGES), SPARSE * LARGE_PAGES);
    for n in made as u64..CUTS {
        ok!(cut(n), "cut through two large pages");
        check!(load(large(2 * n + 2) - 1) == 0, "a cut took too much");
    }
    for n in 0..CUTS {
        unmap(large(2 * n), 256);
        unmap(large(2 * n + 1) + 256 * PAGE_SIZE, 256);
    }
}

/// A move takes page tables of its own where the pages go, twice as many
/// if each table's pages end up in two.
fn moves_with_no_room() {
    const MOVED: u64 = 16;
    let (from, to) = (page(0), page(4 * SPARSE * LARGE_PAGES + 1));
    let size = 2 * MOVED * LARGE_PAGES * PAGE_SIZE;
    let flags = MapFlags::FIXED;
    if ok!(address_space::map_anonymous(&SYS, SLOT_SPACE, from, size, RW, flags), "map memory")
        .is_none()
    {
        return;
    }
    // The last two pages of every other 2 MiB.
    let pages = || (0..MOVED).flat_map(|n| [2 * n * LARGE_PAGES + 510, 2 * n * LARGE_PAGES + 511]);
    for n in pages() {
        put(from + n * PAGE_SIZE, 1 + (n % 200) as u8);
    }
    let kept = |at: u64| pages().all(|n| load(at + n * PAGE_SIZE) == 1 + (n % 200) as u8);
    let how = RemapFlags::MAY_MOVE.union(RemapFlags::FIXED);
    let remap = || address_space::remap(&SYS, SLOT_SPACE, from, size, size, how, to);
    fill(page(2 * SPARSE * LARGE_PAGES));
    fails!(remap(), NoMemory, "a move with no room for its page tables");
    check!(kept(from), "a move that failed took pages");
    unmap(page(2 * SPARSE * LARGE_PAGES), SPARSE * LARGE_PAGES);
    if ok!(remap(), "move memory").is_some() {
        check!(kept(to), "a move lost pages");
        unmap(to, 2 * MOVED * LARGE_PAGES);
    }
}
