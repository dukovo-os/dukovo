// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of a document's earlier versions, `index.json` in a folder of
//! docd(8)'s, which on a drive that the person carries about anyone may
//! have written: a text either reads as a list, which writes and reads
//! back as the same one, or is refused, and none panics. Which versions go
//! for their age and for the room they take is worked out from what the
//! list says, and the newest one stays.

#![forbid(unsafe_code)]
#![no_main]

use docd::versions::index::{Index, Row};
use docd::versions::thin;
use file_work::versions::Keeper;
use libfuzzer_sys::fuzz_target;

/// The time that ages count to, in seconds from 1970.
const NOW: i64 = 1_800_000_000;

/// The bytes that the versions may take.
const ROOM: u64 = 1 << 20;

fuzz_target!(|data: &[u8]| {
    let Ok(index) = Index::read(data) else { return };
    let written = serde_json::to_vec(&index).expect("a list writes");
    assert_eq!(Index::read(&written).expect("a written list reads"), index);
    index.weight();

    let rows = &index.rows;
    let Some(newest) = rows.last() else { return };
    assert_eq!(index.row(newest.number), Some(newest));
    let by = Keeper::App("org.example.notes".into());
    let most = thin::most(rows, ROOM);
    thin::has_room(rows, newest);
    for goes in [thin::by_age(rows, NOW), thin::by_room(rows, ROOM, &by)] {
        assert!(!goes.contains(&newest.number), "the newest stays");
        assert!(goes.iter().all(|number| index.row(*number).is_some()));
    }
    let goes = thin::by_room(rows, most, &by);
    let stays = |row: &&Row| !goes.contains(&row.number);
    let bytes: u128 = rows.iter().filter(stays).map(|row| u128::from(row.size)).sum();
    assert!(bytes <= u128::from(most), "no more than there is room for");
});
