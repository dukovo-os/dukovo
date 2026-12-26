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

/// The words of a stack that unwinding it can need.
pub struct Words {
    /// The first address a program runs at, and the end of the last.
    pub code: (u64, u64),
    /// The first address of the stack, a multiple of 8, and the end of the
    /// part looked at.
    pub stack: (u64, u64),
}

impl Words {
    /// How far up a word's place is in what [`Words::keep`] leaves.
    const PLACE_SHIFT: u32 = 48;

    /// Keeps those of `words`, the stack from its byte `at` on, that point
    /// into the code or into the stack: return addresses, and the frame
    /// pointers functions saved, among whatever else looks like them. They
    /// come to the front in their order, each with its place on the stack in
    /// its high 16 bits. Returns how many they are; what is behind them
    /// means nothing.
    pub fn keep(&self, at: u64, words: &mut [[u8; 8]]) -> usize {
        let within = |word: u64, (start, end): (u64, u64)| {
            word.wrapping_sub(start) < end.saturating_sub(start)
        };
        let mut kept = 0;
        for (from, place) in (0..words.len()).zip(at / 8..) {
            let word = u64::from_le_bytes(words[from]);
            // Every word is written, and the next one goes over it if it is
            // not kept: a processor cannot guess which are, and this is done
            // for each call of a traced program.
            words[kept] = (place << Self::PLACE_SHIFT | word).to_le_bytes();
            kept += usize::from(within(word, self.code) | within(word, self.stack));
        }
        kept
    }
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

    #[test]
    fn of_a_stack_only_what_points_into_the_code_or_the_stack_is_kept() {
        let words = Words { code: (0x40_0000, 0x50_0000), stack: (0x7f00_0000, 0x7f00_1000) };
        let stack: [u64; 7] =
            [7, 0x40_0000, 0x50_0000, 0x7f00_0010, 0x7f00_1000, u64::MAX, 0x4f_ffff];
        let kept = |words: &Words, at: u64, stack: &[u64]| {
            let mut stack: std::vec::Vec<_> = stack.iter().map(|word| word.to_le_bytes()).collect();
            let count = words.keep(at, &mut stack);
            let parts = |word: &[u8; 8]| {
                let word = u64::from_le_bytes(*word);
                (word >> 48, word & 0xffff_ffff_ffff)
            };
            stack[..count].iter().map(parts).collect::<std::vec::Vec<_>>()
        };
        // The part starts 16 bytes up the stack.
        let found = [(3, 0x40_0000), (5, 0x7f00_0010), (8, 0x4f_ffff)];
        assert_eq!(kept(&words, 16, &stack), found);
        assert_eq!(kept(&words, 16, &stack[..4]), found[..2]);
        // All, and none: nothing is known of the code yet.
        assert_eq!(kept(&words, 0, &[0x40_0000; 3]), [0, 1, 2].map(|at| (at, 0x40_0000)));
        let unknown = Words { code: (0, 0), stack: (0x7f00_1000, 0x7f00_0000) };
        assert_eq!(kept(&unknown, 0, &stack), []);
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
