// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sources that no one writes and someone sends: each is read in time in
//! proportion to its length, on a small stack.

use std::time::{Duration, Instant};

use super::super::{DEEPEST, RichText};

/// How long each source is here, in bytes. A release build reads ten times
/// as much in less time.
const BYTES: usize = 1_000_000;

/// Long enough for a debug build on a busy machine, and far below what any
/// source takes that is read in time in proportion to its square.
const LONGEST: Duration = Duration::from_secs(20);

#[test]
fn a_hostile_source_is_read_in_time_and_on_a_small_stack() {
    let half = BYTES / 2;
    let sources = [
        ("quotes in quotes", ">".repeat(BYTES)),
        ("items in items", "- ".repeat(half)),
        ("items in items, then blank lines", "- ".repeat(half) + &"\n".repeat(half)),
        ("quotes, then lines", "> ".repeat(half / 2) + &"\n> a".repeat(half / 3)),
        ("lists set in ever deeper", (0..1400).map(|deep| " ".repeat(deep) + "- a\n").collect()),
        ("brackets", "[".repeat(BYTES)),
        ("brackets that end", "[".repeat(half) + &"]".repeat(half)),
        ("links in links", "[a](".repeat(BYTES / 4)),
        ("pictures in pictures", "![".repeat(half) + &"](a)".repeat(half / 4)),
        ("stars", "*a ".repeat(BYTES / 3)),
        ("stars and lines", "*a_ ".repeat(BYTES / 4)),
        ("stars in stars", "**a ".repeat(BYTES / 8) + &"b**".repeat(BYTES / 8)),
        ("ticks", (1..1400).map(|long| "`".repeat(long) + " ").collect()),
        ("tags", "<b>".repeat(BYTES / 6) + &"</b>".repeat(BYTES / 8)),
        ("tags of each kind", "<b><i><u><kbd></kbd></u></i></b>".repeat(BYTES / 33)),
        ("signs of less", "<".repeat(BYTES)),
        ("comments", "<!-- a ".repeat(BYTES / 7)),
        (
            "a wide table",
            format!("{}\n{}\n{}", "|a".repeat(9000), "|-".repeat(9000), "a\n".repeat(half)),
        ),
        ("references", "[a]: b\n".to_owned() + &"[a]".repeat(BYTES / 3)),
        ("the same heading", "# a\n".repeat(BYTES / 4)),
        ("entities", "&".repeat(BYTES)),
    ];
    for (name, source) in sources {
        let start = Instant::now();
        let page = RichText::from_markdown(&source);
        let _ = page.outline();
        let again = page.to_markdown();
        assert!(start.elapsed() < LONGEST, "{name} took {:?}", start.elapsed());
        assert!(page.blocks().iter().all(|block| block.depth() <= DEEPEST.into()), "{name}");
        assert!(again.len() < 40 * BYTES, "{name} became {} bytes long", again.len());
    }
}
