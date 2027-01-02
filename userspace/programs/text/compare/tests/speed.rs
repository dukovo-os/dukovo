// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long large and odd texts take. The times are of an optimized build on
//! a computer that does nothing else, so these run only when asked for, one
//! after another:
//!
//! `cargo test --release -p text-compare --test speed -- --ignored --nocapture --test-threads=1`

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use text_compare::{
    Answer, Lines, Merge, Options, Rules, State, Structures, carry, changed_words, compare, moved,
};

fn numbered_lines(count: usize) -> String {
    (0..count).map(|line| format!("  a{line} b")).collect::<Vec<_>>().join("\n") + "\n"
}

fn timed<T>(what: &str, most: Duration, work: impl Fn() -> T) -> T {
    let (mut best, mut made) = (Duration::MAX, None);
    for _ in 0..3 {
        let start = Instant::now();
        made = Some(work());
        best = best.min(start.elapsed());
    }
    println!("{what}: {best:?}");
    assert!(best < most, "{what} took {best:?}, more than {most:?}");
    made.expect("the work was done")
}

/// Lines of code, each of `every` of which another one is in the sides.
fn code(lines: usize, every: usize, side: usize) -> Vec<u8> {
    let mut text = String::new();
    for line in 0..lines {
        let base = match line % 7 {
            0 => String::from("}"),
            1 => String::new(),
            2 => format!("fn harbor_{line}(near: &Place, far: usize) {{"),
            _ => format!("    let ship_{} = near.find({line}, far);", line % 50),
        };
        text += &match (side, line % every == 3, line / every % 4) {
            (0, ..) | (_, false, _) => base,
            (1, _, 0) => base.replace("find", "search"),
            (_, _, 0) => base.replace("far)", "far, 20)"),
            (_, _, 1) => format!("    log(ship_{side}_{line});"),
            (1, _, 2) => format!("    {base}"),
            _ => base.replace("let", "let mut"),
        };
        text.push('\n');
    }
    text.into_bytes()
}

#[test]
#[ignore = "measures time"]
fn a_merge_of_five_thousand_lines_with_two_hundred_places() {
    let [base, one, other] = [0, 1, 2].map(|side| code(5_000, 12, side));
    let merge = timed("5,000 lines, 200 places, every rule", Duration::from_millis(200), || {
        Merge::new(&base, &one, &other, &Rules::ALL)
    });
    println!("  {} places, {} open", merge.places(), merge.open());
    assert!(merge.places() >= 200);
    timed("  its text", Duration::from_millis(20), || merge.text_so_far());
    timed("  a clone of it", Duration::from_millis(1), || merge.clone());
}

#[test]
#[ignore = "measures time"]
fn a_hundred_thousand_lines_with_a_thousand_changes() {
    let (old, new) = (code(100_000, 100, 0), code(100_000, 100, 1));
    let changes = timed("100,000 lines, 1,000 changes", Duration::from_millis(50), || {
        compare(&old, &new, &Options::default())
    });
    assert!(changes.len() > 700, "{}", changes.len());
    timed("  the blocks that moved", Duration::from_millis(50), || {
        moved(&changes, &Lines::new(&old), &Lines::new(&new))
    });
}

#[test]
#[ignore = "measures time"]
fn odd_texts_take_no_time_that_grows_with_the_square() {
    let most = Duration::from_secs(20);
    let numbered = |lines: usize, every: usize, sign: &str| -> Vec<u8> {
        let line = |line: usize| {
            if line.is_multiple_of(every) { format!("{sign}{line}") } else { line.to_string() }
        };
        (0..lines).map(line).collect::<Vec<_>>().join("\n").into_bytes()
    };
    let options = Options::default();

    let (old, new) = (numbered(10_000_000, 1000, "a"), numbered(10_000_000, 1000, "b"));
    timed("10 million lines, each thousandth changed", most, || compare(&old, &new, &options));

    let (old, new) = (numbered(1_000_000, 2, "a"), numbered(1_000_000, 2, "b"));
    timed("a million lines, every second changed", most, || compare(&old, &new, &options));

    let mut merge = timed("  merged with every rule", most, || {
        Merge::new(&old, &new, &numbered(1_000_000, 2, "c"), &Rules::ALL)
    });
    assert_eq!(merge.places(), 500_000);
    let fresh = merge.clone();
    for place in 0..merge.places() {
        merge.answer(place, Answer::One);
    }
    timed("  half a million answers carried over", most, || {
        assert_eq!(carry(&merge, &mut fresh.clone()), 0);
    });

    let changed_at = |rest: usize, sign: &str| -> Vec<u8> {
        let line =
            |line: usize| if line % 4 == rest { format!("{sign}{line}") } else { line.to_string() };
        (0..1_000_000).map(line).collect::<Vec<_>>().join("\n").into_bytes()
    };
    let texts = [changed_at(4, ""), changed_at(0, "a"), changed_at(1, "b")];
    let neighbors = Merge::new(&texts[0], &texts[1], &texts[2], &Rules::ALL);
    assert_eq!((neighbors.places(), neighbors.open()), (250_000, 0));
    let broken = |text: &[u8]| text.windows(8).filter(|bytes| bytes == b"\nb500001").count();
    let read = timed("  one of a quarter million places breaks the text", most, || {
        let mut merge = neighbors.clone();
        merge.use_structure(&Structures::default(), &Rules::ALL, broken);
        merge
    });
    assert_eq!((read.open(), read.state(125_000)), (1, &State::Open));

    let mut backward: Vec<&[u8]> = old.split(|byte| *byte == b'\n').collect();
    backward.reverse();
    let backward = backward.join(&b'\n');
    timed("a million lines backward", most, || compare(&old, &backward, &options));

    let (old, new) = ("x\n".repeat(5_000_000), "x\n".repeat(5_000_100));
    let (old, new) = (old.as_bytes(), new.as_bytes());
    timed("five million equal lines", most, || compare(old, new, &options));

    let (old, new) = ("a\nb\nc\n".repeat(300_000), "c\na\nb\nb\n".repeat(300_000));
    let (old, new) = (old.as_bytes(), new.as_bytes());
    timed("a million lines of three kinds", most, || compare(old, new, &options));
    timed("  merged with every rule", most, || {
        Merge::new(old, new, &new[..new.len() / 2], &Rules::ALL)
    });

    // Of two kinds of signs, half of each line is another one in each side.
    let signs = |line: usize, half: usize| -> String {
        let mut number = (line * 2 + half) as u32 | 1;
        let sign = |_| {
            number ^= number << 13;
            number ^= number >> 17;
            number ^= number << 5;
            if number.is_multiple_of(2) { '+' } else { '-' }
        };
        (0..1000).map(sign).collect()
    };
    let lines = |of: &dyn Fn(usize) -> String| (0..2_500).map(|n| of(n) + "\n").collect::<String>();
    let old = lines(&|line| signs(line, 0) + &signs(line, 1));
    let spaced = old.replace("+-", "+ -");
    let other = lines(&|line| signs(line, 0) + &signs(line + 10_000, 1));
    timed("5 MB of signs, set apart against changed", most, || {
        Merge::new(old.as_bytes(), spaced.as_bytes(), other.as_bytes(), &Rules::ALL)
    });

    let turned: String = numbered_lines(200_000);
    let spaced = turned.replace("  ", "\t");
    let longer = turned.replace(" b\n", " c\nmore\n");
    timed("a place of 200,000 lines", most, || {
        Merge::new(turned.as_bytes(), spaced.as_bytes(), longer.as_bytes(), &Rules::ALL)
    });

    let (old, new) = ("one two ".repeat(6_000_000), "one two ".repeat(6_000_000) + "three");
    timed("the words of a line of 50 MB", most, || changed_words(&old, &new));
    timed("  merged with every rule", most, || {
        Merge::new(old.as_bytes(), new.as_bytes(), &old.as_bytes()[8..], &Rules::ALL)
    });
}
