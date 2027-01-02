// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Comparing and merging held to Git itself, on three thousand made-up
//! triples of texts.

#![forbid(unsafe_code)]

mod common;

use common::git::{Piece, Repository, pieces};
use common::{Triple, triple};
use text_compare::{Kind, Merge, Options, Rule, Rules, Side, Spaces, State, compare};

const TRIPLES: usize = 3000;

fn triples() -> Vec<Triple> {
    (0..TRIPLES as u64).map(triple).collect()
}

#[test]
fn the_changes_are_those_git_shows() {
    let triples = triples();
    let Some(git) = Repository::of("changes", &triples) else { return };
    let spaces = |spaces| Options { spaces, ..Options::default() };
    let line_ends = Options { line_ends_ignored: true, ..Options::default() };
    for (options, of_git) in [
        (Options::default(), ""),
        (spaces(Spaces::EndIgnored), "--ignore-space-at-eol"),
        (spaces(Spaces::AmountIgnored), "-b"),
        (spaces(Spaces::Ignored), "-w"),
        (line_ends, "--ignore-cr-at-eol"),
    ] {
        let extra: &[&str] = if of_git.is_empty() { &[] } else { &[of_git] };
        let expected = git.changes("one", TRIPLES, extra);
        let mut different = 0;
        for (number, (triple, expected)) in triples.iter().zip(&expected).enumerate() {
            let found: Vec<[u32; 4]> = compare(&triple.base, &triple.one, &options)
                .into_iter()
                .map(|change| [change.old.start, change.old.end, change.new.start, change.new.end])
                .collect();
            if found != *expected {
                different += 1;
                if different < 3 {
                    eprintln!("triple {number} {of_git}\n ours {found:?}\n git  {expected:?}");
                }
            }
        }
        assert_eq!(different, 0, "of {TRIPLES} with {of_git:?}");
    }
}

/// The lines of a side between Git's marks, where the last one always ends.
fn ended(lines: &[u8]) -> Vec<u8> {
    let mut lines = lines.to_vec();
    if !lines.is_empty() && !lines.ends_with(b"\n") {
        lines.push(b'\n');
    }
    lines
}

/// The regions of a merge as Git writes them in its `diff3` style.
fn as_git_writes(merge: &Merge) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = Vec::new();
    for region in merge.regions() {
        let lines = |side: Side| merge.lines(side, region.lines.of(side));
        match region.kind {
            Kind::Same | Kind::One | Kind::Alike => text.extend_from_slice(lines(Side::One)),
            Kind::Other => text.extend_from_slice(lines(Side::Other)),
            Kind::Place(_) => {
                pieces.push(Piece::Text(std::mem::take(&mut text)));
                pieces.push(Piece::Conflict {
                    one: ended(lines(Side::One)),
                    base: Some(ended(lines(Side::Base))),
                    other: ended(lines(Side::Other)),
                });
            }
        }
    }
    pieces.push(Piece::Text(text));
    pieces
}

/// Git ends a last line before a mark in the style of the file, and the marks
/// too. What it adds there is no part of the texts.
fn without_returns(pieces: Vec<Piece>) -> Vec<Piece> {
    let plain = |text: Vec<u8>| String::from_utf8_lossy(&text).replace("\r\n", "\n").into_bytes();
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => Piece::Text(text),
            Piece::Conflict { one, base, other } => {
                Piece::Conflict { one: plain(one), base: base.map(plain), other: plain(other) }
            }
        })
        .collect()
}

#[test]
fn without_a_rule_the_regions_and_the_text_are_those_of_git() {
    let triples = triples();
    let Some(git) = Repository::of("regions", &triples) else { return };
    let (mut different, mut clean, mut places) = (0, 0, 0);
    for (number, (triple, merged)) in triples.iter().zip(git.merged(TRIPLES, "diff3")).enumerate() {
        let merge = Merge::new(&triple.base, &triple.one, &triple.other, &Rules::NONE);
        let (ours, of_git) =
            (without_returns(as_git_writes(&merge)), without_returns(pieces(&merged)));
        places += merge.places();
        if merge.places() == 0 {
            clean += 1;
            assert_eq!(merge.result().as_ref(), Ok(&merged), "triple {number}");
        }
        if ours != of_git {
            different += 1;
            if different < 3 {
                eprintln!("triple {number}\n ours {ours:?}\n git  {of_git:?}");
            }
        }
    }
    eprintln!("{clean} without a place, {places} places in the others");
    assert!(clean > TRIPLES / 4 && places > TRIPLES / 4, "the triples are of both kinds");
    assert_eq!(different, 0, "of {TRIPLES}");
}

/// Those of Git's conflicts that have an open place in them. Its `merge` style
/// shows places with no more than three lines between them as one.
fn conflicts_left(merge: &Merge) -> usize {
    let mut conflicts = Vec::new();
    let mut since = u32::MAX;
    for region in merge.regions() {
        let state = match region.kind {
            Kind::Place(place) => merge.state(place),
            _ => &State::Filled { by: Rule::SameChange, look_over: false },
        };
        if matches!(state, State::Filled { by: Rule::SameChange, .. }) {
            since = since.saturating_add(region.lines.one.len() as u32);
            continue;
        }
        if since > 3 {
            conflicts.push(false);
        }
        since = 0;
        if let Some(open) = conflicts.last_mut() {
            *open |= *state == State::Open;
        }
    }
    conflicts.into_iter().filter(|open| *open).count()
}

#[test]
fn with_every_rule_fewer_places_are_open_and_none_is_taken_without_a_name() {
    let triples = triples();
    let Some(git) = Repository::of("rules", &triples) else { return };
    let (mut of_git, mut open, mut filled) = (0, 0, std::collections::BTreeMap::new());
    for (number, (triple, merged)) in triples.iter().zip(git.merged(TRIPLES, "merge")).enumerate() {
        let merge = Merge::new(&triple.base, &triple.one, &triple.other, &Rules::ALL);
        let found = pieces(&merged);
        let conflicts =
            found.iter().filter(|piece| matches!(piece, Piece::Conflict { .. })).count();
        let open_here = conflicts_left(&merge);
        assert!(open_here <= conflicts, "triple {number}: {open_here} of {conflicts}");
        let by_rule = |rule: Rule| {
            (0..merge.places())
                .filter(
                    |place| matches!(merge.state(*place), State::Filled { by, .. } if *by == rule),
                )
                .count()
        };
        let named = [Rule::OnlySpaces, Rule::Neighbors, Rule::Words].map(by_rule);
        if conflicts == 0 {
            assert_eq!(merge.result().as_ref(), Ok(&merged), "triple {number}");
            assert_eq!(named, [0, 0, 0], "triple {number}: Git needed no rule");
        } else {
            let named = named.iter().sum::<usize>() + by_rule(Rule::SameChange);
            assert!(
                merge.open() + named > 0,
                "triple {number}: a conflict of Git's is gone without a rule's name"
            );
        }
        of_git += conflicts;
        open += open_here;
        for (rule, count) in ["spaces", "neighbors", "words"].into_iter().zip(named) {
            *filled.entry(rule).or_insert(0) += count;
        }
        *filled.entry("same change").or_insert(0) += by_rule(Rule::SameChange);
    }
    eprintln!("Git leaves {of_git} places, the rules {open}: {filled:?}");
    assert!(open * 10 < of_git * 9, "the rules settle some");
}
