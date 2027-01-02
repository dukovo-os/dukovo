// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where in an app's program each of its calls was made, from the few
//! words of the stack that the kernel puts in a record of a trace of all
//! calls (radix-trace(2)).
//!
//! It is the way back that a report of a crash takes
//! (`crate::reportd::unwind`), but for every call an app makes, some ten
//! thousand a second. How a place in the code leads to its caller is the
//! same each time, so it is looked up in the file once ([`Way`]) and then
//! remembered: the rest is a few steps of arithmetic for each frame.
//!
//! The words are the app's own memory and can hold anything. Each step has
//! to go up the stack and lead to code, and there are [`STEPS_MOST`] at
//! most.

use std::collections::HashMap;
use std::fs::File;

use dkv::trace::STACK_MOST;
use radix_abi::crash::{MAPPINGS_MAX, Mapping as Wire};
use radix_abi::trace::{TRACE_WORDS_MAX, TraceCaller};

use crate::bundles::advice::frames::name_files;
use crate::reportd::record::{Mapping, mappings_of};
use crate::reportd::unwind::{Files, Rule, by_frame_pointer};

/// The most frames looked at for one call, those of libraries included.
const STEPS_MOST: usize = 128;

/// The most places in the code that are remembered: more than a large
/// program makes its calls through. Past it, all are looked up again.
const WAYS_MOST: usize = 1 << 16;

/// The bits of a word that hold the stack's word; those above say where in
/// the stack it is.
const WORD_BITS: u32 = 48;

/// Finds the way back from the calls of one run of a program.
pub(super) struct Stacks {
    files: Files,
    /// The program's path in the app's view.
    program: String,
    /// The end of any path it is opened by.
    tail: String,
    /// What the process has mapped to run, by its addresses.
    mappings: Vec<Mapping>,
    /// By a return address.
    ways: HashMap<u64, Way>,
}

/// What a place in the code says.
#[derive(Clone, Copy)]
struct Way {
    /// How it leads to its caller, where a file says it.
    rule: Option<Rule>,
    /// Its address in the program's file, for one in the program.
    own: Option<u64>,
}

/// What a record's last part says besides the stack.
pub(super) struct Caller {
    /// The return addresses in the program, innermost first, as addresses
    /// of its file.
    pub(super) frames: Vec<u64>,
    /// How much longer the calls so far took for being traced.
    pub(super) spent_ns: u64,
}

/// Whether `caller`, the last part of a call's record, says what the
/// process has mapped to run.
pub(super) fn says_mapped(caller: &[u8]) -> bool {
    let count = caller.get(TraceCaller::OFFSET_MAPPINGS..).and_then(<[u8]>::first_chunk::<4>);
    count.is_some_and(|count| *count != [0; 4])
}

impl Stacks {
    /// For the program open as `file`, whose path in the view is `path`, in
    /// the bundle's folder `folder`.
    pub(super) fn new(path: &str, folder: &str, file: File) -> Stacks {
        let (files, read) = Files::holding(path.into(), file);
        if let Err(why) = read {
            eprintln!("bundle: {path}: no places in the code: {why}");
        }
        let tail = path.strip_prefix(folder).unwrap_or(path).to_string();
        Stacks { files, program: path.into(), tail, mappings: Vec::new(), ways: HashMap::new() }
    }

    /// What `caller` says, the last part of a call's record; nothing for a
    /// record without one, and for one that does not read.
    pub(super) fn caller(&mut self, caller: &[u8]) -> Option<Caller> {
        let u64_at = |at: usize| caller.get(at..)?.first_chunk().map(|b| u64::from_le_bytes(*b));
        let u32_at = |at: usize| caller.get(at..)?.first_chunk().map(|b| u32::from_le_bytes(*b));
        let mapped = u32_at(TraceCaller::OFFSET_MAPPINGS)? as usize;
        let count = u32_at(TraceCaller::OFFSET_WORDS)? as usize;
        if mapped > MAPPINGS_MAX as usize || count > TRACE_WORDS_MAX as usize {
            return None;
        }
        let words_at = TraceCaller::SIZE + mapped * Wire::SIZE;
        let (words, _) = caller.get(words_at..)?.as_chunks::<8>();
        let words = words.get(..count)?;
        if mapped > 0 {
            self.maps(caller.get(TraceCaller::SIZE..words_at)?);
        }
        let [pc, sp, fp] =
            [TraceCaller::OFFSET_PC, TraceCaller::OFFSET_SP, TraceCaller::OFFSET_FP].map(u64_at);
        let frames = self.frames([pc?, sp?, fp?], &Words { sp: sp?, words });
        Some(Caller { frames, spent_ns: u64_at(TraceCaller::OFFSET_SPENT_NS)? })
    }

    /// The process has mapped what `bytes` says, and nothing else, to run.
    fn maps(&mut self, bytes: &[u8]) {
        self.mappings = mappings_of(bytes);
        self.ways.clear();
        name_files(&mut self.mappings, &self.program, &self.tail);
    }

    /// The return addresses in the program on the way back from a call with
    /// the registers `pc`, `sp` and `fp`.
    fn frames(&mut self, [mut pc, mut sp, mut fp]: [u64; 3], words: &Words<'_>) -> Vec<u64> {
        let mut own = Vec::new();
        for _ in 0..STEPS_MOST {
            // The way starts past the call as well: the instruction before
            // is the one that calls the system.
            let Some(way) = self.way(pc) else { break };
            own.extend(way.own);
            if own.len() >= STACK_MOST {
                break;
            }
            let word = |address| words.at(address);
            let step = way.rule.and_then(|rule| rule.step(sp, fp, word));
            let Some(step) = step.or_else(|| by_frame_pointer(sp, fp, word)) else { break };
            if step.sp <= sp {
                break;
            }
            (pc, sp, fp) = (step.ra, step.sp, step.fp);
        }
        own
    }

    /// What the code that returns to `pc` says; none where nothing is
    /// mapped to run.
    fn way(&mut self, pc: u64) -> Option<Way> {
        if let Some(way) = self.ways.get(&pc) {
            return Some(*way);
        }
        // The call is the byte before.
        let call = pc.checked_sub(1)?;
        let mapping = self.mappings.iter().find(|m| m.start <= call && call < m.end)?;
        let offset = mapping.offset.checked_add(call - mapping.start)?;
        let way = match &mapping.path {
            Some(path) => {
                let is_own = *path == self.program;
                let address = is_own.then(|| self.files.address_of(path, offset)).flatten();
                Way {
                    rule: self.files.rule(path, offset),
                    own: address.and_then(|address| address.checked_add(1)),
                }
            }
            None => Way { rule: None, own: None },
        };
        if self.ways.len() >= WAYS_MOST {
            self.ways.clear();
        }
        self.ways.insert(pc, way);
        Some(way)
    }
}

/// The words of a stack that a record has, lowest first.
struct Words<'a> {
    sp: u64,
    words: &'a [[u8; 8]],
}

impl Words<'_> {
    /// The word at `address`, if it is among them.
    fn at(&self, address: u64) -> Option<u64> {
        let above = address.checked_sub(self.sp).filter(|above| above.is_multiple_of(8))? / 8;
        let place = |word: &[u8; 8]| u64::from_le_bytes(*word) >> WORD_BITS;
        let at = self.words.binary_search_by_key(&above, place).ok()?;
        Some(u64::from_le_bytes(self.words[at]) & ((1 << WORD_BITS) - 1))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::reportd::record::{Record, encode_mappings};
    use crate::reportd::unwind::here;

    /// A record's last part for `record`, a stack of this program's: the
    /// words of it that a kernel keeps, with the mappings if it `maps`.
    fn kept(record: &Record, maps: bool) -> Vec<u8> {
        let mapped = encode_mappings(if maps { &record.mappings } else { &[] });
        let points = |word: u64| {
            let stack = record.sp..record.sp + record.stack.len() as u64;
            stack.contains(&word) || record.mapping_of(word).is_some()
        };
        let words = record.stack.as_chunks::<8>().0.iter().enumerate();
        let words = words.filter_map(|(at, word)| {
            let word = u64::from_le_bytes(*word);
            points(word).then_some(word | (at as u64) << WORD_BITS)
        });
        let words: Vec<u64> = words.take(TRACE_WORDS_MAX as usize).collect();
        let mut bytes = vec![0; TraceCaller::SIZE];
        let mut put = |at: usize, value: &[u8]| {
            bytes[at..at + value.len()].copy_from_slice(value);
        };
        put(TraceCaller::OFFSET_PC, &record.pc.to_le_bytes());
        put(TraceCaller::OFFSET_SP, &record.sp.to_le_bytes());
        put(TraceCaller::OFFSET_FP, &record.fp.to_le_bytes());
        put(TraceCaller::OFFSET_SPENT_NS, &777u64.to_le_bytes());
        let count = mapped.len() / Wire::SIZE;
        put(TraceCaller::OFFSET_MAPPINGS, &(count as u32).to_le_bytes());
        put(TraceCaller::OFFSET_WORDS, &(words.len() as u32).to_le_bytes());
        bytes.extend(mapped);
        bytes.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        bytes
    }

    #[inline(never)]
    fn a_call() -> Record {
        let record = here::stack();
        assert!(!record.stack.is_empty());
        record
    }

    /// This program, as an app's in a folder of its own.
    fn stacks() -> Stacks {
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        let folder = "/users/alex/applications/notes-dev";
        Stacks::new(&format!("{folder}/{name}"), folder, File::open(&exe).unwrap())
    }

    /// This program, and the last parts of two records of one call of its
    /// own: the second has no mappings.
    pub(in crate::bundles::tracing) fn said_twice() -> (Stacks, [Vec<u8>; 2]) {
        let record = a_call();
        (stacks(), [true, false].map(|maps| kept(&record, maps)))
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn the_kept_words_lead_through_the_programs_own_functions() {
        let mut stacks = stacks();
        let record = a_call();
        let first = stacks.caller(&kept(&record, true)).unwrap();
        assert_eq!(first.spent_ns, 777);
        let names: Vec<String> = first.frames.iter().take(3).map(|&at| here::named(at)).collect();
        assert!(names[0].ends_with("here::stack"), "{names:?}");
        assert!(names[1].ends_with("a_call"), "{names:?}");
        assert!(names[2].contains("the_kept_words"), "{names:?}");
        // The next record has no mappings: they are as they were.
        let next = stacks.caller(&kept(&record, false)).unwrap();
        assert_eq!(next.frames, first.frames);
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn a_stack_that_holds_anything_ends_the_way() {
        let mut stacks = stacks();
        let mut record = a_call();
        stacks.caller(&kept(&record, true)).unwrap();
        // Every word is the same return address, which goes up for ever.
        let address = record.pc.to_le_bytes();
        record.stack = address.repeat(TRACE_WORDS_MAX as usize);
        let found = stacks.caller(&kept(&record, false)).unwrap();
        assert!(found.frames.len() <= STACK_MOST, "{}", found.frames.len());
        // One that is cut off, and one that says it has more than it does.
        let whole = kept(&record, true);
        for end in [0, 7, TraceCaller::SIZE - 1, TraceCaller::SIZE, whole.len() - 1] {
            assert!(stacks.caller(&whole[..end]).is_none(), "{end}");
        }
    }

    #[test]
    #[cfg_attr(not(target_os = "linux"), ignore = "it reads what Linux says in /proc")]
    fn a_file_that_the_app_names_is_not_opened() {
        // The program is another file, so no mapping is of the program, and
        // this test's folder is none of the system's.
        let mut stacks = Stacks::new("/a/program", "/a", File::open("/dev/null").unwrap());
        let found = stacks.caller(&kept(&a_call(), true)).unwrap();
        assert!(found.frames.is_empty(), "{:?}", found.frames);
        // What has no name may be the program, which is open already.
        let named = stacks.mappings.iter().filter_map(|mapping| mapping.path.as_deref());
        assert_eq!(named.filter(|path| *path != "/a/program").count(), 0);
    }
}
