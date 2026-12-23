// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Receive-side scaling: how a card picks the receive queue of a frame.
//!
//! The card hashes a frame's addresses and ports with a secret key
//! (Toeplitz's hash, as Microsoft's RSS specification has it), and the low
//! bits of the hash are the number of an entry in a table that names a
//! queue. All frames of a connection so come to one queue, in their order.
//! The key is random, so that no one outside can pick addresses that all
//! come to the same queue.

/// The bytes of the hash's key.
const KEY: usize = 40;

/// Over how many lanes a card is to spread what it receives, and the key it
/// is to hash with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Spread {
    lanes: u8,
    key: [u8; KEY],
}

impl core::fmt::Debug for Spread {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The key is no one's to know.
        write!(f, "{} lanes", self.lanes)
    }
}

impl Spread {
    /// The most lanes a card is driven with: more would wait for the one
    /// stack that they feed.
    pub const MOST: usize = 8;

    /// Over `lanes` lanes, 1 to [`Spread::MOST`], by a hash with the random
    /// `key`.
    pub fn new(lanes: usize, key: [u8; KEY]) -> Spread {
        Spread { lanes: lanes.clamp(1, Spread::MOST) as u8, key }
    }

    /// How many lanes.
    pub fn lanes(&self) -> usize {
        usize::from(self.lanes)
    }

    /// The key, as registers of four bytes hold it, the first byte lowest.
    pub fn key(&self) -> impl Iterator<Item = u32> {
        self.key.as_chunks().0.iter().map(|&bytes| u32::from_le_bytes(bytes))
    }

    /// The table of `entries` entries, each a byte with its lane's number,
    /// as registers of four hold them: each lane has as many as any other,
    /// or one more or fewer.
    pub fn table(&self, entries: usize) -> impl Iterator<Item = u32> {
        let lanes = self.lanes;
        let lane = move |entry: usize| (entry % usize::from(lanes)) as u8;
        (0..entries / 4).map(move |register| {
            u32::from_le_bytes(core::array::from_fn(|byte| lane(register * 4 + byte)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_lane_has_its_share_of_the_table() {
        for lanes in 1..=Spread::MOST {
            let spread = Spread::new(lanes, [0; KEY]);
            let mut counts = [0; Spread::MOST];
            for register in spread.table(128) {
                for lane in register.to_le_bytes() {
                    counts[usize::from(lane)] += 1;
                }
            }
            assert_eq!(counts.iter().sum::<usize>(), 128);
            let (used, unused) = counts.split_at(lanes);
            assert!(used.iter().all(|&count| count == 128 / lanes || count == 128 / lanes + 1));
            assert!(unused.iter().all(|&count| count == 0));
        }
    }

    #[test]
    fn the_key_is_all_used_and_never_shown() {
        let key = core::array::from_fn(|byte| byte as u8 + 1);
        let spread = Spread::new(99, key);
        assert_eq!(spread.lanes(), Spread::MOST);
        let registers: std::vec::Vec<u32> = spread.key().collect();
        assert_eq!(registers.len(), 10);
        assert_eq!((registers[0], registers[9]), (0x0403_0201, 0x2827_2625));
        assert_eq!(std::format!("{spread:?}"), "8 lanes");
    }
}
