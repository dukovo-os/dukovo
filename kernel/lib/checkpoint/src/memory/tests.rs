// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Region records and page runs: round trips, the ways bytes fail to be
//! one, and how pages join into runs.

extern crate std;

use std::vec::Vec;

use radix_abi::checkpoint::{PageRun, PageRunKind, RegionKind, RegionRecord};

use super::{
    FREE, Noted, NotedFrames, PAGE, Page, Runs, read_region, read_run, region_size, write_region,
    write_run,
};
use crate::RecordError;

fn heap() -> RegionRecord {
    RegionRecord {
        start: 0x7000_0000,
        end: 0x7000_4000,
        rights: 3,
        offset: 0,
        token: 0,
        kind: RegionKind::PrivateAnonymous.raw(),
        flags: 0,
        path_length: 0,
        name_length: 0,
    }
}

#[test]
fn a_region_reads_back_with_its_path_and_name() {
    let record = RegionRecord { kind: RegionKind::PrivateFile.raw(), offset: 0x2000, ..heap() };
    let mut buf = [0xaau8; 128];
    let size = write_region(&mut buf, &record, b"/usr/lib/libc.so.6", b"data").unwrap();
    // 56, 18 and 4 bytes, padded from 78 to 80.
    assert_eq!(size, 80);
    assert_eq!(size, region_size(18, 4));
    assert!(buf[78..80].iter().all(|&byte| byte == 0));
    let (region, read) = read_region(&buf).unwrap();
    assert_eq!(read, size);
    assert_eq!(region.path, b"/usr/lib/libc.so.6");
    assert_eq!(region.name, b"data");
    assert_eq!(region.record, RegionRecord { path_length: 18, name_length: 4, ..record });
}

#[test]
fn regions_follow_one_another() {
    let mut buf = Vec::new();
    for (path, name) in [(&b""[..], &b""[..]), (b"/bin/sh", b""), (b"", b"[anon:heap]")] {
        let mut record = [0u8; 128];
        let size = write_region(&mut record, &heap(), path, name).unwrap();
        assert!(size.is_multiple_of(8));
        buf.extend_from_slice(&record[..size]);
    }
    let mut rest = &buf[..];
    let mut names = Vec::new();
    while !rest.is_empty() {
        let (region, size) = read_region(rest).unwrap();
        names.push((region.path.len(), region.name.len()));
        rest = &rest[size..];
    }
    assert_eq!(names, [(0, 0), (7, 0), (0, 11)]);
}

#[test]
fn a_region_that_does_not_fit_writes_nothing() {
    let mut buf = [0xaau8; 60];
    assert_eq!(write_region(&mut buf, &heap(), b"/bin/sh", b""), None);
    assert!(buf.iter().all(|&byte| byte == 0xaa));
}

#[test]
fn a_short_or_badly_padded_region_is_refused() {
    let mut buf = [0u8; 72];
    let size = write_region(&mut buf, &heap(), b"/bin/sh", b"").unwrap();
    assert_eq!(size, 64);
    assert_eq!(read_region(&buf[..40]), Err(RecordError::Truncated));
    assert_eq!(read_region(&buf[..60]), Err(RecordError::Truncated));
    buf[63] = 1;
    assert_eq!(read_region(&buf), Err(RecordError::Padding));
    // A path that says it runs past the end.
    let mut long = [0u8; 64];
    write_region(&mut long, &heap(), b"", b"").unwrap();
    long[RegionRecord::OFFSET_PATH_LENGTH..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(read_region(&long), Err(RecordError::Truncated));
}

#[test]
fn a_run_reads_back_and_a_bad_one_is_refused() {
    let run = PageRun {
        address: 0x40_0000,
        pages: 3,
        from_process: 7,
        from_address: 0x50_0000,
        kind: PageRunKind::Shared.raw(),
        reserved: 0,
    };
    let mut buf = [0xaau8; PageRun::SIZE];
    assert!(write_run(&mut buf, &run));
    assert_eq!(read_run(&buf), Ok(run));
    assert!(!write_run(&mut [0u8; PageRun::SIZE - 1], &run));
    assert_eq!(read_run(&buf[..PageRun::SIZE - 1]), Err(RecordError::Truncated));
    buf[PageRun::OFFSET_RESERVED] = 1;
    assert_eq!(read_run(&buf), Err(RecordError::Padding));
    buf[PageRun::OFFSET_RESERVED] = 0;
    buf[PageRun::OFFSET_KIND..][..4].copy_from_slice(&9u32.to_le_bytes());
    assert_eq!(read_run(&buf), Err(RecordError::Kind));
}

/// The runs `pages` make, in order.
fn runs_of(pages: &[(u64, Page)]) -> Vec<(u64, u64, PageRunKind)> {
    let mut runs = Runs::new();
    let mut closed: Vec<PageRun> =
        pages.iter().filter_map(|&(at, page)| runs.add(at, page)).collect();
    closed.extend(runs.finish());
    closed
        .iter()
        .map(|run| (run.address, run.pages, PageRunKind::from_raw(run.kind).unwrap()))
        .collect()
}

#[test]
fn pages_in_a_row_of_one_kind_make_one_run() {
    let base = 0x1000_0000;
    let pages: Vec<_> = (0..5).map(|n| (base + n * PAGE, Page::Written)).collect();
    assert_eq!(runs_of(&pages), [(base, 5, PageRunKind::Written)]);
}

#[test]
fn a_gap_or_another_kind_starts_a_run() {
    let base = 0x1000_0000;
    let pages = [
        (base, Page::Written),
        (base + PAGE, Page::Written),
        // A page left out: a page of zeros, say.
        (base + 3 * PAGE, Page::Written),
        (base + 4 * PAGE, Page::Unchanged),
        (base + 5 * PAGE, Page::Unchanged),
        (base + 6 * PAGE, Page::Written),
    ];
    assert_eq!(
        runs_of(&pages),
        [
            (base, 2, PageRunKind::Written),
            (base + 3 * PAGE, 1, PageRunKind::Written),
            (base + 4 * PAGE, 2, PageRunKind::Unchanged),
            (base + 6 * PAGE, 1, PageRunKind::Written),
        ]
    );
}

#[test]
fn shared_pages_join_only_where_the_other_space_goes_on() {
    let base = 0x2000_0000;
    let shared = |process, address| Page::Shared { process, address };
    let pages = [
        (base, shared(4, 0x9000)),
        (base + PAGE, shared(4, 0xa000)),
        // Not the next page of process 4.
        (base + 2 * PAGE, shared(4, 0xc000)),
        // Another process.
        (base + 3 * PAGE, shared(5, 0xd000)),
    ];
    let mut runs = Runs::new();
    let mut closed: Vec<PageRun> =
        pages.iter().filter_map(|&(at, page)| runs.add(at, page)).collect();
    closed.extend(runs.finish());
    let found: Vec<_> = closed
        .iter()
        .map(|run| (run.address, run.pages, run.from_process, run.from_address))
        .collect();
    assert_eq!(
        found,
        [(base, 2, 4, 0x9000), (base + 2 * PAGE, 1, 4, 0xc000), (base + 3 * PAGE, 1, 5, 0xd000)]
    );
    assert!(closed.iter().all(|run| run.kind == PageRunKind::Shared.raw()));
}

#[test]
fn joins_tells_whether_a_page_would_close_the_run() {
    let mut runs = Runs::new();
    assert!(!runs.joins(0, Page::Written));
    assert_eq!(runs.add(0, Page::Written), None);
    assert!(runs.joins(PAGE, Page::Written));
    assert!(!runs.joins(PAGE, Page::Unchanged));
    assert!(!runs.joins(2 * PAGE, Page::Written));
    assert_eq!(runs.finish().map(|run| run.pages), Some(1));
    assert_eq!(runs.finish(), None);
}

/// A frame noted at `phys` by the process numbered as its page.
fn frame(phys: u64) -> Noted {
    Noted { phys, process: phys / PAGE, address: 0x1000_0000 + phys }
}

#[test]
fn a_frame_is_named_by_the_first_save_that_noted_it() {
    let mut frames = NotedFrames::new_in(std::alloc::Global);
    assert_eq!(frames.get(0x1000), None);
    frames.note(&[frame(0x1000), frame(0x5000)]).unwrap();
    // A second save maps the same frame at another address.
    frames.note(&[Noted { phys: 0x1000, process: 9, address: 0x2000 }]).unwrap();
    assert_eq!(frames.get(0x1000), Some((1, 0x1000_1000)));
    assert_eq!(frames.get(0x5000), Some((5, 0x1000_5000)));
    assert_eq!(frames.get(0x3000), None);
    assert_eq!(frames.len, 2);
}

#[test]
fn a_gibibyte_of_shared_frames_stays_findable_as_the_table_grows() {
    let mut frames = NotedFrames::new_in(std::alloc::Global);
    let pages = (1u64 << 30) / PAGE;
    // In batches as a save notes them, from frames spread over 4 GiB.
    let all: Vec<Noted> = (0..pages).map(|page| frame((page * 4 + page % 3) * PAGE)).collect();
    for batch in all.chunks(64) {
        frames.note(batch).unwrap();
    }
    assert_eq!(frames.len as u64, pages);
    assert!(frames.len * 4 <= frames.slots.len() * 3, "at most three quarters full");
    assert!(frames.slots.len().is_power_of_two());
    assert!(all.iter().all(|noted| frames.get(noted.phys) == Some((noted.process, noted.address))));
    assert_eq!(frames.get(PAGE), None);
    assert_eq!(frames.slots.iter().filter(|slot| slot.phys != FREE).count(), frames.len);
}
