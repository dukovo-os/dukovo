// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a trace records (radix-trace(2)). In one of refusals (ADR 1245):
//! which errors say that a program was not allowed something, which calls
//! reach a place outside the program, and which of them the trace told of
//! before. In one of all calls (ADR 1249): which words of a stack lead to
//! where in the program a call was made.

use radix_abi::capability::Rights;
use radix_abi::errors::{File, Kernel};
use radix_abi::network::Address;
use radix_abi::{Status, address_space, directory, file};

/// Whether a call of the method `label` with the words `args` that
/// returned `status` was refused: for want of a right, for a name the
/// program is not shown, or for want of memory.jit. A closed descriptor's
/// empty_slot is among these errors, as a program without the network has
/// an empty slot where its network would be.
pub fn is_refusal(status: Status, label: u32, args: &[u64]) -> bool {
    const KERNEL: [Kernel; 4] =
        [Kernel::EmptySlot, Kernel::MissingRights, Kernel::NotPermitted, Kernel::OutOfRange];
    const FILE: [File; 3] = [File::NotFound, File::Denied, File::ReadOnly];
    match status.domain() {
        Kernel::DOMAIN if status.code() == Kernel::InvalidArgument as u16 => {
            asks_for_jit(label, args)
        }
        Kernel::DOMAIN => KERNEL.iter().any(|&err| err as u16 == status.code()),
        File::DOMAIN => FILE.iter().any(|&err| err as u16 == status.code()),
        _ => false,
    }
}

/// Whether the method `label` with the words `args` asks for memory that
/// is writable and executable at once. All three that can take the rights
/// as their third word.
fn asks_for_jit(label: u32, args: &[u64]) -> bool {
    let both = Rights::WRITE.union(Rights::EXECUTE).bits();
    let maps = matches!(
        label,
        address_space::MAP_ANONYMOUS | address_space::MAP_FILE | address_space::PROTECT
    );
    maps && args.get(2).is_some_and(|rights| rights & both == both)
}

/// Whether a call with `status` went through: it succeeded, or it makes a
/// connection that is still on its way.
pub fn went_through(status: Status) -> bool {
    status.0 == 0
        || (status.domain() == Kernel::DOMAIN && status.code() == Kernel::InProgress as u16)
}

/// Whether the method `label` reaches a place outside the program: an
/// address, a port or a socket's name.
pub fn reaches(label: u32) -> bool {
    matches!(
        label,
        file::CONNECT_ADDRESS
            | file::BIND_ADDRESS
            | file::SEND_TO
            | file::LISTEN
            | directory::CONNECT_SOCKET
    )
}

/// The port the domain name system's servers answer at.
const NAMES_PORT: u16 = 53;

/// Whether the method `label` with the address `place` asks a server for
/// a name's addresses: each such datagram has a name of its own, so all of
/// them are recorded.
pub fn asks_for_a_name(label: u32, place: &[u8]) -> bool {
    let at = Address::OFFSET_PORT;
    label == file::SEND_TO
        && place.get(at..at + 2).is_some_and(|port| port == NAMES_PORT.to_le_bytes())
}

/// Whether a call of the method `label` with the words `args` that went
/// through mapped a file to run, or made what is mapped so: the program
/// can run from another place after it. Both that can take the rights as
/// their third word.
pub fn maps_to_run(label: u32, args: &[u64]) -> bool {
    matches!(label, address_space::MAP_FILE | address_space::PROTECT)
        && args.get(2).is_some_and(|rights| rights & Rights::EXECUTE.bits() != 0)
}

/// How many words of a stack are looked at together, a bit for each.
pub const GROUP: usize = 64;

/// How many of them are compared with those of the call before at once.
const LINE: usize = 8;

/// Words of a stack that lie at a multiple of their length.
pub type Group = [[u8; 8]; GROUP];

/// The words of a stack that unwinding it can need.
pub struct Words {
    /// The first address a program runs at, and the end of the last.
    pub code: (u64, u64),
    /// The stack pointer, a multiple of 8, and the end of the stack.
    pub stack: (u64, u64),
}

impl Words {
    /// How far up a word's place is in what [`Words::keep`] leaves.
    const PLACE_SHIFT: u32 = 48;

    /// Keeps those of `words`, the memory from address `at` on, that are on
    /// the stack and point into the code or up the stack: return addresses,
    /// and the frame pointers functions saved, among whatever else looks
    /// like them. They come to the front in their order, each with its place
    /// on the stack in its high 16 bits. Returns how many they are; what is
    /// behind them means nothing.
    ///
    /// `at` is a multiple of a [`Group`]'s length, and so is that of
    /// `words`: more is not looked at. `seen` is what the thread's stack
    /// held at its calls before.
    pub fn keep<S: AsMut<[Looked]>>(
        &self,
        seen: &mut Seen<S>,
        at: u64,
        words: &mut [[u8; 8]],
    ) -> usize {
        let (sp, _) = self.stack;
        seen.lead_to(self.code, self.whole_stack());
        let mut count = 0;
        for from in (0..words.len()).step_by(GROUP) {
            let Some(group) = words[from..].first_chunk() else { break };
            let group_at = at + size_of_val(&words[..from]) as u64;
            // What is below the stack pointer is of calls that returned.
            let below = (sp.saturating_sub(group_at) / 8) as u32;
            let mut leads = seen.look(group_at, group) & u64::MAX.checked_shl(below).unwrap_or(0);
            while leads != 0 {
                let bit = leads.trailing_zeros();
                leads &= leads - 1;
                let word = u64::from_le_bytes(words[from + bit as usize]);
                let place = (group_at + 8 * u64::from(bit) - sp) / 8;
                // The next one goes over it if it points down the stack.
                words[count] = (place << Self::PLACE_SHIFT | word).to_le_bytes();
                count += usize::from(within(word, self.code) | within(word, self.stack));
            }
        }
        count
    }

    /// A part of the stack that `stack` is in, and that stays the same while
    /// the thread calls and returns.
    fn whole_stack(&self) -> (u64, u64) {
        const STEP: u64 = 1 << 20;
        let (sp, end) = self.stack;
        (end.saturating_sub(end.saturating_sub(sp).next_multiple_of(STEP)), end)
    }
}

/// Whether `word` is an address from `start` up to `end`.
fn within(word: u64, (start, end): (u64, u64)) -> bool {
    word.wrapping_sub(start) < end.saturating_sub(start)
}

/// What the stack of a thread held as its calls were looked at, and which
/// words of it lead somewhere. From one call of a program to the next most of
/// its stack stays as it is, and telling that is several times quicker than
/// looking at every word, which is done for each call of a traced program.
pub struct Seen<S> {
    /// The groups of words, each at the place its address gives it. One
    /// without a place is looked at anew each time.
    groups: S,
    /// Where they lead to.
    code: (u64, u64),
    stack: (u64, u64),
}

/// A group of words of a stack that was looked at.
#[derive(Clone, Copy)]
pub struct Looked {
    words: Group,
    /// Which of them lead into the code or the stack: a bit for each, the
    /// lowest for the first.
    leads: u64,
}

impl Looked {
    /// One to begin with.
    pub const NONE: Looked = Looked { words: [[0; 8]; GROUP], leads: 0 };
    /// How many of them [`Seen`] uses: what 16 KiB of memory hold, and
    /// nearly as much of a stack.
    pub const MOST: usize = 16384 / size_of::<Looked>();
}

impl<S: AsMut<[Looked]>> Seen<S> {
    /// Nothing seen yet: `groups` are [`Looked::MOST`], or none to remember
    /// nothing.
    pub fn new(groups: S) -> Seen<S> {
        Seen { groups, code: (0, 0), stack: (0, 0) }
    }

    /// The code and the stack are at `code` and `stack` from now on.
    fn lead_to(&mut self, code: (u64, u64), stack: (u64, u64)) {
        if (self.code, self.stack) == (code, stack) {
            return;
        }
        (self.code, self.stack) = (code, stack);
        for group in self.groups.as_mut() {
            group.leads = leading(&group.words, code, stack);
        }
    }

    /// Which words of `group`, which is at the address `at`, lead into the
    /// code or the stack: a bit for each, the lowest for the first.
    fn look(&mut self, at: u64, group: &Group) -> u64 {
        let (code, stack) = (self.code, self.stack);
        let place = (at / size_of::<Group>() as u64) as usize % Looked::MOST;
        let Some(seen) = self.groups.as_mut().get_mut(place) else {
            return leading(group, code, stack);
        };
        let lines = group.as_chunks::<LINE>().0.iter();
        let lines = lines.zip(seen.words.as_chunks_mut::<LINE>().0);
        for (n, (line, before)) in lines.enumerate() {
            // Compared as numbers, which needs no call.
            let same = line
                .iter()
                .zip(&*before)
                .all(|(word, before)| u64::from_le_bytes(*word) == u64::from_le_bytes(*before));
            if !same {
                *before = *line;
                let of_line = u64::from(u8::MAX) << (LINE * n);
                let leads = leading(line, code, stack) << (LINE * n);
                seen.leads = seen.leads & !of_line | leads;
            }
        }
        seen.leads
    }
}

/// Which of `words`, 64 at most, point into `code` or `stack`: a bit for
/// each, the lowest for the first. A processor cannot guess which do, so
/// nothing depends on it.
fn leading(words: &[[u8; 8]], code: (u64, u64), stack: (u64, u64)) -> u64 {
    words.iter().rev().fold(0, |leads, word| {
        let word = u64::from_le_bytes(*word);
        leads << 1 | u64::from(within(word, code) | within(word, stack))
    })
}

/// One number for the parts of what a trace tells of once: FNV-1a over
/// `words` and `bytes`. Two different ones may give the same number, so a
/// program can hide a refusal of its own from its developer, and nothing
/// else.
pub fn key(words: &[u64], bytes: &[u8]) -> u64 {
    const START: u64 = 0xcbf2_9ce4_8422_2325;
    const STEP: u64 = 0x0000_0100_0000_01b3;
    let words = words.iter().flat_map(|word| word.to_le_bytes());
    let mix = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(STEP);
    words.chain(bytes.iter().copied()).fold(START, mix)
}

/// The keys a trace told of, at most half as many as it has places for.
pub struct Told<S> {
    /// The keys, each at the first free place from its own on; 0 is a free
    /// place.
    places: S,
    count: usize,
}

impl<S: AsMut<[u64]>> Told<S> {
    /// None told of yet. `places`, all zero, holds up to half its length
    /// of keys, which keeps the way to a key short.
    pub fn new(places: S) -> Told<S> {
        Told { places, count: 0 }
    }

    /// Whether `key` is told of for the first time, and there is room to
    /// remember it: it is told of from then on.
    pub fn first(&mut self, key: u64) -> bool {
        let places = self.places.as_mut();
        // 0 stands for a free place.
        let key = key.max(1);
        let length = places.len();
        if length == 0 {
            return false;
        }
        let mut at = (key % length as u64) as usize;
        while places[at] != 0 {
            if places[at] == key {
                return false;
            }
            at = (at + 1) % length;
        }
        if self.count >= length / 2 {
            return false;
        }
        places[at] = key;
        self.count += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::vec;
    use std::vec::Vec;

    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn only_the_errors_of_a_missing_right_or_name_are_refusals() {
        for status in [
            Kernel::EmptySlot.status(24),
            Kernel::MissingRights.status(1),
            Kernel::NotPermitted.status(0),
            Kernel::OutOfRange.status(0),
            File::NotFound.status(0),
            File::Denied.status(0),
            File::ReadOnly.status(0),
        ] {
            assert!(is_refusal(status, 0, &[]) && !went_through(status), "{status:?}");
        }
        for status in [
            Status(0),
            Kernel::WouldBlock.status(0),
            Kernel::Interrupted.status(0),
            Kernel::Refused.status(0),
            Kernel::InProgress.status(0),
            Kernel::InvalidArgument.status(2),
            File::Exists.status(0),
        ] {
            assert!(!is_refusal(status, 0, &[]), "{status:?}");
        }
        // The same code in another domain is another error.
        let elsewhere = Status(u64::from(File::NotFound as u16) | (0xfff << 16));
        assert!(!is_refusal(elsewhere, 0, &[]));
    }

    #[test]
    fn memory_to_write_and_run_is_refused_with_invalid_argument() {
        let refused = Kernel::InvalidArgument.status(2);
        let both = Rights::WRITE.union(Rights::EXECUTE).union(Rights::READ).bits();
        let write = Rights::WRITE.bits();
        for label in [address_space::MAP_ANONYMOUS, address_space::MAP_FILE, address_space::PROTECT]
        {
            assert!(is_refusal(refused, label, &[0, 4096, both]));
            // Any other invalid argument is the program's mistake.
            assert!(!is_refusal(refused, label, &[0, 4096, write]));
            assert!(!is_refusal(refused, label, &[0, 4096]));
        }
        assert!(!is_refusal(refused, address_space::REMAP, &[0, 4096, both]));
    }

    #[test]
    fn a_connection_on_its_way_went_through() {
        assert!(went_through(Status(0)) && went_through(Kernel::InProgress.status(0)));
        assert!(!went_through(Kernel::Refused.status(0)));
    }

    #[test]
    fn a_file_mapped_to_run_moves_the_code_and_other_memory_does_not() {
        let run = Rights::READ.union(Rights::EXECUTE).bits();
        assert!(maps_to_run(address_space::MAP_FILE, &[0, 4096, run]));
        assert!(maps_to_run(address_space::PROTECT, &[0, 4096, run]));
        assert!(!maps_to_run(address_space::MAP_FILE, &[0, 4096, Rights::READ.bits()]));
        assert!(!maps_to_run(address_space::MAP_ANONYMOUS, &[0, 4096, run]));
        assert!(!maps_to_run(address_space::MAP_FILE, &[0, 4096]));
    }

    /// The memory from address `at` on.
    type Memory = (u64, Vec<u64>);

    /// What of `memory` is kept, as places on the stack and words.
    fn kept(words: &Words, seen: &mut Seen<&mut [Looked]>, memory: &Memory) -> Vec<(u64, u64)> {
        let (at, memory) = memory;
        let mut memory: Vec<_> = memory.iter().map(|word| word.to_le_bytes()).collect();
        let count = words.keep(seen, *at, &mut memory);
        let parts = |word: &[u8; 8]| {
            let word = u64::from_le_bytes(*word);
            (word >> 48, word & 0xffff_ffff_ffff)
        };
        memory[..count].iter().map(parts).collect()
    }

    /// The same by the rule alone.
    fn by_the_rule(words: &Words, (at, memory): &Memory) -> Vec<(u64, u64)> {
        let (sp, end) = words.stack;
        let points =
            |word: &u64| (words.code.0..words.code.1).contains(word) || (sp..end).contains(word);
        let placed = (*at..).step_by(8).zip(memory);
        let kept = placed.filter(|(address, word)| *address >= sp && points(word));
        kept.map(|(address, word)| ((address - sp) / 8, *word)).collect()
    }

    #[test]
    fn of_a_stack_only_what_points_into_the_code_or_up_the_stack_is_kept() {
        let words = Words { code: (0x40_0000, 0x50_0000), stack: (0x7f00_0010, 0x7f00_1000) };
        let mut memory = [0; GROUP];
        // The first two are below the stack pointer.
        memory[..9].copy_from_slice(&[
            0x40_0000,
            0x40_0000,
            7,
            0x40_0000,
            0x50_0000,
            0x7f00_0010,
            0x7f00_0008,
            0x7f00_1000,
            0x4f_ffff,
        ]);
        let memory = (0x7f00_0000, memory.to_vec());
        let found = [(1, 0x40_0000), (3, 0x7f00_0010), (6, 0x4f_ffff)];
        let mut groups = [Looked::NONE; Looked::MOST];
        let mut seen = Seen::new(&mut groups[..]);
        for _ in 0..2 {
            assert_eq!(kept(&words, &mut seen, &memory), found);
        }
        assert_eq!(kept(&words, &mut Seen::new(&mut []), &memory), found);
        // Nothing is known of the code yet, and the stack is none.
        let unknown = Words { code: (0, 0), stack: (0x7f00_1000, 0x7f00_0000) };
        assert_eq!(kept(&unknown, &mut seen, &memory), []);
        // Of less than a group nothing is looked at.
        assert_eq!(kept(&words, &mut seen, &(memory.0, memory.1[..63].to_vec())), []);
    }

    proptest! {
        #[test]
        fn what_was_seen_before_changes_nothing_of_what_is_kept(
            calls in vec(
                (
                    // How deep the stack is, where the code ends, and what of
                    // the memory changes: words at their places.
                    0u64..0x5000,
                    prop_oneof![9 => Just(0x50_0000u64), 1 => 0x40_0000u64..0x60_0000],
                    vec((0usize..2560, prop_oneof![
                        Just(0u64),
                        0x3f_fff0..0x50_0010u64,
                        0x7f00_0000..0x7f00_5100u64,
                    ]), 0..40),
                ),
                1..30,
            ),
        ) {
            const TOP: u64 = 0x7f00_5000;
            let mut memory = vec![0u64; 2560];
            let mut groups = [Looked::NONE; Looked::MOST];
            let mut seen = Seen::new(&mut groups[..]);
            for (deep, code_end, changes) in calls {
                for (place, word) in changes {
                    memory[place] = word;
                }
                let sp = TOP - deep / 8 * 8;
                let words = Words { code: (0x40_0000, code_end), stack: (sp, TOP) };
                let at = sp / 512 * 512;
                let from = ((at - (TOP - 0x5000)) / 8) as usize;
                let part = (at, memory[from..].to_vec());
                let found = kept(&words, &mut seen, &part);
                prop_assert_eq!(&found, &by_the_rule(&words, &part));
                prop_assert_eq!(&found, &kept(&words, &mut Seen::new(&mut []), &part));
            }
        }
    }

    #[test]
    fn a_question_for_a_name_is_a_datagram_to_port_53() {
        let to = |port: u16| {
            let mut address = [0u8; Address::SIZE];
            address[Address::OFFSET_PORT..Address::OFFSET_PORT + 2]
                .copy_from_slice(&port.to_le_bytes());
            address
        };
        assert!(asks_for_a_name(file::SEND_TO, &to(53)));
        assert!(!asks_for_a_name(file::SEND_TO, &to(443)));
        assert!(!asks_for_a_name(file::CONNECT_ADDRESS, &to(53)));
        assert!(!asks_for_a_name(file::SEND_TO, &[]));
        assert!(reaches(file::SEND_TO) && reaches(directory::CONNECT_SOCKET));
        assert!(!reaches(file::SOCKET_OPTION) && !reaches(0));
    }

    #[test]
    fn a_key_differs_with_each_of_its_parts() {
        let keys = [
            key(&[1, 2], b"/a"),
            key(&[2, 1], b"/a"),
            key(&[1, 2], b"/b"),
            key(&[1], b"/a"),
            key(&[], b""),
        ];
        for (n, one) in keys.iter().enumerate() {
            assert!(!keys[n + 1..].contains(one));
        }
        assert_eq!(key(&[1, 2], b"/a"), keys[0]);
    }

    #[test]
    fn each_key_is_told_of_once_and_half_the_places_are_the_most() {
        let mut told = Told::new([0; 8]);
        // 0 is a key like any other, and 8 falls on the same place.
        for key in [0, 8, 16, 7] {
            assert!(told.first(key), "{key}");
            assert!(!told.first(key), "{key}");
        }
        // Full: what is there is known, and nothing else goes in.
        assert!(!told.first(3) && !told.first(3) && !told.first(16));
        assert!(!Told::new([]).first(1));
    }
}
