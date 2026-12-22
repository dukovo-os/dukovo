// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the sets of volumes and disks.

use std::vec::Vec;

use crate::ids::IdSet;

#[test]
fn a_set_holds_the_numbers_below_256() {
    let mut set = IdSet::new();
    for id in [255, 0, 64, 63, 256, u16::MAX] {
        set.insert(id);
    }
    assert_eq!(set.iter().collect::<Vec<_>>(), [0, 63, 64, 255]);
    assert!(!set.contains(256));
    set.remove(64);
    set.remove(300);
    let mut other = IdSet::new();
    other.insert(63);
    other.insert(64);
    assert_eq!(set.without(other).iter().collect::<Vec<_>>(), [0, 255]);
    assert_eq!(set.within(other).iter().collect::<Vec<_>>(), [63]);
}
