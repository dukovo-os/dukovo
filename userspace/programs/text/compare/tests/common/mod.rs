// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Made-up texts and their edits, the same ones in every run.

#![allow(dead_code, reason = "each test program uses its own part")]

pub mod git;

/// Numbers that look like chance and are the same for the same seed.
pub struct Chance(u64);

impl Chance {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// A number below `below`.
    pub fn below(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % below
    }

    pub fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    fn of<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.below(choices.len())]
    }
}

/// Lines that come again and again, which make a comparison hard.
const COMMON: &[&str] =
    &["", "", "}", "    }", "{", "    return 0;", "    } else {", "\tbreak;", "  end", "", "}"];

const WORDS: &[&str] = &["near", "find", "harbor", "ship", "list", "count", "name", "place"];

fn line(chance: &mut Chance) -> String {
    if chance.one_in(3) {
        return chance.of(COMMON).to_string();
    }
    let indent = chance.of(&["", "    ", "        ", "\t", "  "]);
    let (first, second) = (chance.of(WORDS), chance.of(WORDS));
    let number = chance.below(40);
    match chance.below(4) {
        0 => format!("{indent}fn {first}_{number}() {{"),
        1 => format!("{indent}let {first} = {second}({number});"),
        2 => format!("{indent}{first}.{second}({number}, {first});"),
        _ => format!("{indent}// {first} {second} {number}"),
    }
}

fn lines(chance: &mut Chance, most: usize) -> Vec<String> {
    (0..chance.below(most + 1)).map(|_| line(chance)).collect()
}

/// A line with one of its words changed, or its spaces.
fn changed_line(chance: &mut Chance, before: &str) -> String {
    match chance.below(4) {
        0 => {
            let (word, another) = (chance.of(WORDS), chance.of(WORDS));
            before.replacen(word, another, 1)
        }
        1 => format!("    {before}"),
        2 => format!("{before} // {}", chance.of(WORDS)),
        _ => line(chance),
    }
}

fn edited(chance: &mut Chance, lines_before: &[String], edits: usize) -> Vec<String> {
    let mut after = lines_before.to_vec();
    for _ in 0..edits {
        let at = chance.below(after.len() + 1);
        let end = (at + chance.below(4)).min(after.len());
        match chance.below(6) {
            0 => drop(after.drain(at..end)),
            1 => drop(after.splice(at..at, lines(chance, 4))),
            2 => drop(after.splice(at..end, lines(chance, 4))),
            3 => {
                let copied: Vec<String> = after[at..end].to_vec();
                let to = chance.below(after.len() + 1);
                after.splice(to..to, copied);
            }
            _ => {
                for line in &mut after[at..end] {
                    *line = changed_line(chance, line);
                }
            }
        }
    }
    after
}

/// Three versions of a text: what was before, and what two people made of it.
#[derive(Clone, Debug)]
pub struct Triple {
    pub base: Vec<u8>,
    pub one: Vec<u8>,
    pub other: Vec<u8>,
}

/// How lines end in a text, and whether the last one does.
fn joined(lines: &[String], end: &str, last_ends: bool) -> Vec<u8> {
    let mut text = lines.join(end);
    if last_ends && !lines.is_empty() {
        text.push_str(end);
    }
    text.into_bytes()
}

/// A triple by its seed: short and long texts, few and many edits, now and
/// then both people with the same one, `\r\n`, or a last line without an end.
pub fn triple(seed: u64) -> Triple {
    let mut chance = Chance::new(seed + 1);
    let most = [0, 3, 12, 40, 120][chance.below(5)];
    let base = lines(&mut chance, most);
    let shared_edits = if chance.one_in(4) { 1 + chance.below(2) } else { 0 };
    let shared = edited(&mut chance, &base, shared_edits);
    let edits = 1 + most / 10;
    let count = chance.below(edits + 2);
    let one = edited(&mut chance, &shared, count);
    let count = chance.below(edits + 2);
    let other = edited(&mut chance, &shared, count);
    let end = if chance.one_in(4) { "\r\n" } else { "\n" };
    let mut text = |lines: &[String]| {
        let last_ends = !chance.one_in(8);
        joined(lines, end, last_ends)
    };
    Triple { base: text(&base), one: text(&one), other: text(&other) }
}
