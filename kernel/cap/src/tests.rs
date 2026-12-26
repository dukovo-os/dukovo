// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests of the store: hand-written cases, then random operation
//! sequences checked against a simple model of the derivation tree.

use std::alloc::Global;
use std::collections::HashMap;

use proptest::prelude::*;

use crate::*;

type Store = Capabilities<Global>;

fn store() -> Store {
    Capabilities::new(Global).expect("the host has memory for a store")
}

fn at(space: SpaceId, slot: u32) -> SlotRef {
    SlotRef::new(space, slot)
}

/// Collects what the store releases.
#[derive(Default)]
struct Bin(Vec<Released>);

impl Bin {
    fn sink(&mut self) -> impl FnMut(Released, Option<()>) + '_ {
        |released, _| self.0.push(released)
    }
}

#[test]
fn derived_capabilities_never_grant_more() {
    let caps = store();
    let a = caps.create_space(8).unwrap();
    let b = caps.create_space(8).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    let send = Rights::SEND | Rights::COPY | Rights::TRANSFER;
    caps.derive(at(a, 0), at(b, 0), Derivation { rights: send, badge: Some(9), range: None })
        .unwrap();
    let derived = caps.get(at(b, 0)).unwrap();
    assert_eq!((derived.rights(), derived.badge()), (send, 9));
    assert_eq!(caps.parent(at(b, 0)), Ok(Some(at(a, 0))));
    // Asking for every right gives back only those held.
    caps.derive(at(b, 0), at(b, 1), Derivation::COPY).unwrap();
    assert_eq!(caps.get(at(b, 1)).unwrap().rights(), send);
    assert_eq!(
        caps.lookup(at(b, 1), ObjectKind::Endpoint, Rights::RECEIVE),
        Err(CapError::MissingRights(Rights::RECEIVE))
    );
    assert_eq!(caps.depth(at(b, 1)), Ok(2));
    caps.audit().unwrap();
}

#[test]
fn objects_made_for_a_holder_get_only_the_rights_asked_for() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    let read = Rights::READ | Rights::COPY;
    // EXECUTE is not a file's right, so it is dropped.
    caps.create_with_rights(at(a, 0), ObjectKind::File, read | Rights::EXECUTE).unwrap();
    let cap = caps.get(at(a, 0)).unwrap();
    assert_eq!(cap.rights(), read);
    assert_eq!(caps.parent(at(a, 0)), Ok(None));
    // Nothing made from it gets more.
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    assert_eq!(caps.get(at(a, 1)).unwrap().rights(), read);
    assert_eq!(
        caps.lookup(at(a, 1), ObjectKind::File, Rights::WRITE),
        Err(CapError::MissingRights(Rights::WRITE))
    );
    caps.audit().unwrap();
    // The object lives while either capability does.
    let mut bin = Bin::default();
    caps.delete(at(a, 0), &mut bin.sink()).unwrap();
    assert!(bin.0.is_empty());
    caps.delete(at(a, 1), &mut bin.sink()).unwrap();
    assert_eq!(bin.0.len(), 1);
    caps.audit().unwrap();
}

#[test]
fn transfer_is_a_right_of_its_own() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    let b = caps.create_space(4).unwrap();
    caps.create(at(a, 0), ObjectKind::Notification).unwrap();
    let local = Rights::ALL - Rights::TRANSFER;
    caps.derive(at(a, 0), at(a, 1), Derivation::with_rights(local)).unwrap();
    assert_eq!(
        caps.derive(at(a, 1), at(b, 0), Derivation::COPY),
        Err(CapError::MissingRights(Rights::TRANSFER))
    );
    assert_eq!(caps.move_cap(at(a, 1), at(b, 0)), Err(CapError::MissingRights(Rights::TRANSFER)));
    // Within its own space it moves freely.
    caps.move_cap(at(a, 1), at(a, 3)).unwrap();
    assert_eq!(caps.parent(at(a, 3)), Ok(Some(at(a, 0))));
    caps.move_cap(at(a, 0), at(b, 2)).unwrap();
    assert_eq!(caps.parent(at(a, 3)), Ok(Some(at(b, 2))));
    // Nor does putting it away, where nobody can name it, need the right.
    caps.with_tree(&[a, b], |tree| {
        assert_eq!(tree.put_away(at(a, 3), at(b, 2)), Err(CapError::Occupied));
        assert_eq!(tree.put_away(at(a, 1), at(b, 1)), Err(CapError::Empty));
        tree.put_away(at(a, 3), at(b, 1)).unwrap();
        assert!(!tree.get(at(b, 1)).unwrap().rights().contains(Rights::TRANSFER));
    });
    assert_eq!(caps.parent(at(b, 1)), Ok(Some(at(b, 2))));
    caps.audit().unwrap();
}

#[test]
fn revoke_reaches_every_space_and_survives_deletes() {
    let caps = store();
    let spaces: Vec<_> = (0..3).map(|_| caps.create_space(8).unwrap()).collect();
    let [a, b, c] = spaces[..] else { unreachable!() };
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    caps.derive(at(a, 0), at(b, 0), Derivation::COPY).unwrap();
    caps.derive(at(b, 0), at(c, 0), Derivation::COPY).unwrap();
    caps.derive(at(c, 0), at(c, 1), Derivation::with_badge(5)).unwrap();
    caps.derive(at(b, 0), at(b, 1), Derivation::COPY).unwrap();
    // Deleting the middle of the chain moves its children up.
    let mut bin = Bin::default();
    caps.delete(at(b, 0), &mut bin.sink()).unwrap();
    assert_eq!(caps.parent(at(c, 0)), Ok(Some(at(a, 0))));
    assert_eq!(caps.parent(at(b, 1)), Ok(Some(at(a, 0))));
    caps.audit().unwrap();
    assert_eq!(caps.revoke(at(a, 0), 100, &mut bin.sink()), Ok(Progress::Done));
    for slot in [at(b, 1), at(c, 0), at(c, 1)] {
        assert_eq!(caps.get(slot), Err(CapError::Empty));
    }
    assert!(caps.get(at(a, 0)).is_ok());
    assert!(bin.0.is_empty(), "the endpoint still has its original capability");
    caps.delete(at(a, 0), &mut bin.sink()).unwrap();
    assert_eq!(bin.0.len(), 1);
    assert_eq!(caps.census().total_objects(), 0);
    caps.audit().unwrap();
}

#[test]
fn revoke_in_steps_blocks_new_derivations() {
    let caps = store();
    let a = caps.create_space(64).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    for slot in 1..40 {
        caps.derive(at(a, slot / 2), at(a, slot), Derivation::COPY).unwrap();
    }
    let mut bin = Bin::default();
    assert_eq!(caps.revoke(at(a, 0), 10, &mut bin.sink()), Ok(Progress::More));
    assert_eq!(caps.is_revoking(at(a, 0)), Ok(true));
    // Everything left below the capability is frozen.
    let left: Vec<u32> = (1..40).filter(|&s| caps.get(at(a, s)).is_ok()).collect();
    assert_eq!(left.len(), 29);
    for &slot in &left {
        assert_eq!(caps.derive(at(a, slot), at(a, 63), Derivation::COPY), Err(CapError::Revoking));
    }
    assert_eq!(caps.derive(at(a, 0), at(a, 63), Derivation::COPY), Err(CapError::Revoking));
    assert_eq!(caps.move_cap(at(a, 0), at(a, 63)), Err(CapError::Revoking));
    caps.audit().unwrap();
    let mut calls = 1;
    loop {
        calls += 1;
        match caps.revoke(at(a, 0), 10, &mut bin.sink()) {
            Ok(Progress::More) => caps.audit().map(drop).unwrap(),
            Ok(Progress::Done) => break,
            Err(err) => panic!("{err}"),
        }
    }
    assert_eq!(calls, 4);
    assert_eq!(caps.census().total_caps(), 1);
    assert_eq!(caps.is_revoking(at(a, 0)), Ok(false));
    caps.derive(at(a, 0), at(a, 63), Derivation::COPY).unwrap();
    caps.audit().unwrap();
}

/// A revoke in steps whose capability is deleted between steps, and
/// another put in its slot, stops: the newcomer keeps its descendants.
#[test]
fn a_revoke_ends_with_its_capability() {
    let caps = store();
    let a = caps.create_space(64).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    for slot in 1..20 {
        caps.derive(at(a, 0), at(a, slot), Derivation::COPY).unwrap();
    }
    let mut bin = Bin::default();
    assert_eq!(caps.revoke(at(a, 0), 5, &mut bin.sink()), Ok(Progress::More));
    // Another thread deletes it and puts a new endpoint, with copies of
    // its own, in the slot.
    caps.delete(at(a, 0), &mut bin.sink()).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    for slot in 40..44 {
        caps.derive(at(a, 0), at(a, slot), Derivation::COPY).unwrap();
    }
    let left = caps.census().total_caps();
    assert_eq!(caps.continue_revoke(at(a, 0), 5, &mut bin.sink()), Ok(Progress::Done));
    assert_eq!(caps.census().total_caps(), left);
    for slot in 40..44 {
        assert!(caps.get(at(a, slot)).is_ok());
    }
    // A revoke that a second caller finished is done for the first too.
    assert_eq!(caps.revoke(at(a, 0), 1, &mut bin.sink()), Ok(Progress::More));
    assert_eq!(caps.revoke(at(a, 0), 100, &mut bin.sink()), Ok(Progress::Done));
    assert_eq!(caps.continue_revoke(at(a, 0), 1, &mut bin.sink()), Ok(Progress::Done));
    // An empty slot, or a space that is gone, has nothing left to revoke.
    caps.delete(at(a, 0), &mut bin.sink()).unwrap();
    assert_eq!(caps.continue_revoke(at(a, 0), 1, &mut bin.sink()), Ok(Progress::Done));
    caps.audit().unwrap();
}

#[test]
fn derivation_depth_is_bounded() {
    let caps = store();
    let a = caps.create_space(MAX_DEPTH as u32 + 2).unwrap();
    caps.create(at(a, 0), ObjectKind::Thread).unwrap();
    for slot in 1..=MAX_DEPTH as u32 {
        caps.derive(at(a, slot - 1), at(a, slot), Derivation::COPY).unwrap();
    }
    let last = at(a, MAX_DEPTH as u32);
    assert_eq!(caps.depth(last), Ok(MAX_DEPTH));
    assert_eq!(
        caps.derive(last, at(a, MAX_DEPTH as u32 + 1), Derivation::COPY),
        Err(CapError::TooDeep)
    );
    caps.audit().unwrap();
}

#[test]
fn copying_and_deleting_in_turn_never_deepens() {
    // A shell saving a descriptor and putting it back: copy, delete the
    // first, copy back, delete the copy; far more rounds than MAX_DEPTH.
    let caps = store();
    let mut bin = Bin::default();
    let a = caps.create_space(3).unwrap();
    caps.create(at(a, 0), ObjectKind::Thread).unwrap();
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    for _ in 0..4 * u32::from(MAX_DEPTH) {
        caps.derive(at(a, 1), at(a, 2), Derivation::COPY).unwrap();
        caps.delete(at(a, 1), &mut bin.sink()).unwrap();
        caps.derive(at(a, 2), at(a, 1), Derivation::COPY).unwrap();
        caps.delete(at(a, 2), &mut bin.sink()).unwrap();
    }
    assert_eq!(caps.depth(at(a, 1)), Ok(2));
    caps.derive(at(a, 1), at(a, 2), Derivation::COPY).unwrap();
    assert_eq!(caps.depth(at(a, 1)), Ok(1));
    assert_eq!(caps.depth(at(a, 2)), Ok(2));
    caps.audit().unwrap();
}

#[test]
fn sealed_capabilities_round_trip_through_the_store() {
    let caps = store();
    let client = caps.create_space(4).unwrap();
    let service = caps.create_space(4).unwrap();
    caps.create(at(service, 0), ObjectKind::Endpoint).unwrap();
    caps.create(at(client, 0), ObjectKind::Process).unwrap();
    caps.seal(at(client, 0), at(service, 0), at(client, 1)).unwrap();
    assert_eq!(
        caps.lookup(at(client, 1), ObjectKind::Process, Rights::NONE),
        Err(CapError::Sealed)
    );
    caps.move_cap(at(client, 1), at(service, 1)).unwrap();
    caps.unseal(at(service, 1), at(service, 0), at(service, 2)).unwrap();
    assert_eq!(caps.get(at(service, 2)), caps.get(at(client, 0)));
    assert_eq!(caps.parent(at(service, 2)), Ok(Some(at(service, 1))));
    let mut bin = Bin::default();
    caps.revoke(at(client, 0), 8, &mut bin.sink()).unwrap();
    assert_eq!(caps.get(at(service, 2)), Err(CapError::Empty));
    caps.audit().unwrap();
}

#[test]
fn a_retype_that_fails_unmakes_what_it_made() {
    let caps = Capabilities::<Global, u32>::new(Global).unwrap();
    let a = caps.create_space(32).unwrap();
    let memory = caps.create_memory(at(a, 0), 0x400, 16).unwrap();
    let frames = caps.census().objects[ObjectKind::Frame as usize];
    // Records each object made, and fails at the `fail`th (from 0).
    let retype = |count: u32, fail: usize| {
        let mut seen = 0;
        caps.with_tree(&[a], |tree| {
            tree.retype(at(a, 0), ObjectKind::Frame, 0, at(a, 1), count, &mut |id, _, kept| {
                if seen == fail {
                    return Err(CapError::NoMemory);
                }
                seen += 1;
                *kept = Some(id.index);
                Ok(())
            })
        })
    };
    // A few (named on the stack) and many (on the heap), failing partway.
    for (count, fail) in [(4, 2), (12, 9), (12, 0)] {
        assert_eq!(retype(count, fail), Err(CapError::NoMemory));
        assert_eq!(caps.object(memory).unwrap().children, 0);
        assert_eq!(caps.census().objects[ObjectKind::Frame as usize], frames);
        for slot in 1..=count {
            assert_eq!(caps.get(at(a, slot)), Err(CapError::Empty));
        }
        caps.audit().unwrap();
    }
    // Many that all go in: each slot names a frame of its own.
    retype(12, usize::MAX).unwrap();
    let mut ids: Vec<ObjectId> =
        (1..=12).map(|slot| caps.get(at(a, slot)).unwrap().id().unwrap()).collect();
    ids.sort_by_key(|id| id.index);
    ids.dedup();
    assert_eq!(ids.len(), 12);
    assert_eq!(caps.object(memory).unwrap().children, 12);
    caps.audit().unwrap();
}

/// A test's kept value says where its object is: anywhere but null.
impl Located for u32 {
    fn address(&self) -> *const () {
        core::ptr::without_provenance(*self as usize + 1)
    }
}

#[test]
fn a_locked_space_reads_where_its_objects_are() {
    let caps = Capabilities::<Global, u32>::new(Global).unwrap();
    let a = caps.create_space(8).unwrap();
    let b = caps.create_space(8).unwrap();
    // Each object's kept value names its record and generation, so one
    // made again in the same record is told apart.
    let kept_for = |id: ObjectId| id.index << 8 | id.generation & 0xff;
    let make = |slot: u32| {
        let made = caps.in_space(a, |space| {
            space.create_recorded(at(a, slot), ObjectKind::Endpoint, Rights::ALL, |id, kept| {
                *kept = Some(kept_for(id));
                Ok(())
            })
        });
        made.unwrap().unwrap().0
    };
    let address = |space: SpaceId, slot: u32| {
        caps.in_space(space, |view| view.address(at(space, slot)).map(<*const ()>::addr)).unwrap()
    };
    let first = make(0);
    let expected = kept_for(first) as usize + 1;
    assert_eq!(address(a, 0), Ok(expected));
    assert_eq!(address(a, 1), Err(CapError::Empty));
    assert_eq!(address(a, 8), Err(CapError::NoSuchSlot));
    // A copy elsewhere reads the same address, and keeps it once the
    // original is gone; moved, a capability takes it along.
    caps.derive(at(a, 0), at(b, 0), Derivation::COPY).unwrap();
    assert_eq!(address(b, 0), Ok(expected));
    caps.delete(at(a, 0), &mut |_, _| {}).unwrap();
    assert_eq!(address(b, 0), Ok(expected));
    caps.move_cap(at(b, 0), at(b, 5)).unwrap();
    assert_eq!(address(b, 5), Ok(expected));
    caps.audit().unwrap();
    // Memory has nothing kept, so no address.
    caps.create_memory(at(a, 2), 0x400, 1).unwrap();
    assert_eq!(address(a, 2), Ok(0));
    // Gone with its last capability, the object's record holds no address
    // (the audit checks every free record), and the next object made in
    // that record has its own.
    caps.delete(at(b, 5), &mut |_, _| {}).unwrap();
    caps.audit().unwrap();
    let second = make(3);
    assert_eq!(second.index, first.index, "the record is the CPU's spare, so it comes back");
    assert_ne!(second.generation, first.generation);
    assert_eq!(address(a, 3), Ok(kept_for(second) as usize + 1));
    caps.audit().unwrap();
}

#[test]
fn object_records_fill_blocks_and_come_back() {
    let caps = Capabilities::<Global, u32>::new(Global).unwrap();
    let count = OBJECT_BLOCK as u32 * 2 + 3;
    let a = caps.create_space(count).unwrap();
    let make = |slot: u32| {
        caps.in_space(a, |space| {
            space.create_recorded(at(a, slot), ObjectKind::Endpoint, Rights::ALL, |id, kept| {
                *kept = Some(id.index);
                Ok(())
            })
        })
    };
    // More objects than two blocks hold: a third block is made.
    for slot in 0..count {
        make(slot).unwrap().unwrap();
    }
    assert_eq!(caps.object_blocks(), 3);
    assert_eq!(caps.census().total_objects(), u64::from(count));
    caps.audit().unwrap();
    // Each object's record keeps what was put there with it.
    let id = caps.get(at(a, 7)).unwrap().id().unwrap();
    assert_eq!(caps.with_kept(id, |kept| *kept), Some(id.index));
    // Deleted, their indexes go to the CPU's spares and the table's.
    let mut back = Vec::new();
    for slot in 0..count {
        caps.delete(at(a, slot), &mut |gone, kept| back.push((gone.id.index, kept))).unwrap();
    }
    assert!(back.iter().all(|&(index, kept)| kept == Some(index)));
    assert_eq!(caps.with_kept(id, |kept| *kept), None, "a name outlived its object");
    caps.audit().unwrap();
    // Made again, they reuse the same records: no block more.
    for slot in 0..count {
        make(slot).unwrap().unwrap();
    }
    assert_eq!(caps.object_blocks(), 3);
    caps.audit().unwrap();
    // Deleted with the table's lock held, as IPC holds it, the indexes go
    // to the table's own list once the CPU's spares are full, since
    // emptying them would take that lock again.
    // Sixteen: more than a CPU keeps spare.
    caps.with_all(&[a], |tree| {
        for slot in 0..16 {
            tree.delete(at(a, slot), &mut |_, _| {}).unwrap();
        }
    });
    caps.audit().unwrap();
    // A space that goes releases what is left in it.
    caps.destroy_space(a, &mut |_, _| {}).unwrap();
    let census = caps.audit().unwrap();
    assert_eq!(census.total_objects(), 0);
    // In a new store, a retype of more objects than a block holds makes
    // the blocks it needs as it goes.
    let caps = Capabilities::<Global, u32>::new(Global).unwrap();
    let b = caps.create_space(MAX_RETYPE + 1).unwrap();
    caps.create_memory(at(b, 0), 0x10000, u64::from(MAX_RETYPE)).unwrap();
    assert_eq!(caps.object_blocks(), 1);
    let mut kept = 0;
    let mut record = |id: ObjectId, _, slot: &mut Option<u32>| {
        *slot = Some(id.index);
        kept += 1;
        Ok(())
    };
    caps.with_tree(&[b], |tree| {
        tree.retype(at(b, 0), ObjectKind::Frame, 0, at(b, 1), MAX_RETYPE, &mut record)
    })
    .unwrap();
    assert_eq!(kept, MAX_RETYPE);
    assert_eq!(caps.object_blocks(), 3);
    assert_eq!(caps.census().total_objects(), u64::from(MAX_RETYPE) + 1);
    caps.audit().unwrap();
    caps.destroy_space(b, &mut |_, _| {}).unwrap();
    assert_eq!(caps.audit().unwrap().total_objects(), 0);
}

#[test]
fn retyped_memory_comes_back() {
    let caps = store();
    let a = caps.create_space(32).unwrap();
    let memory = caps.create_memory(at(a, 0), 0x400, 16).unwrap();
    caps.retype(at(a, 0), ObjectKind::Frame, 0, at(a, 1), 3).unwrap();
    caps.retype(at(a, 0), ObjectKind::Memory, 2, at(a, 4), 2).unwrap();
    let info = caps.object(memory).unwrap();
    assert_eq!((info.children, info.watermark), (5, 12));
    assert_eq!(caps.retype(at(a, 0), ObjectKind::Frame, 3, at(a, 6), 1), Err(CapError::Exhausted));
    assert_eq!(
        caps.retype(at(a, 0), ObjectKind::Endpoint, 0, at(a, 6), 1),
        Err(CapError::InvalidArgument)
    );
    assert_eq!(caps.retype(at(a, 0), ObjectKind::Frame, 0, at(a, 3), 2), Err(CapError::Occupied));
    assert_eq!(
        caps.retype(at(a, 0), ObjectKind::Frame, 0, at(a, 31), 2),
        Err(CapError::NoSuchSlot)
    );
    // The smaller memory can be retyped in turn.
    caps.retype(at(a, 4), ObjectKind::Dma, 1, at(a, 8), 2).unwrap();
    let frame = caps.get(at(a, 1)).unwrap();
    assert_eq!(
        caps.object(frame.id().unwrap()).unwrap().extent,
        Some(Extent { base: 0x400, pages: 1 })
    );
    let dma = caps.get(at(a, 9)).unwrap();
    assert_eq!(
        caps.object(dma.id().unwrap()).unwrap().extent,
        Some(Extent { base: 0x406, pages: 2 })
    );
    caps.audit().unwrap();
    // A frame copied elsewhere keeps the memory in use until it goes too.
    caps.derive(at(a, 1), at(a, 20), Derivation::COPY).unwrap();
    let mut bin = Bin::default();
    caps.delete(at(a, 1), &mut bin.sink()).unwrap();
    assert!(bin.0.is_empty());
    assert_eq!(caps.revoke(at(a, 0), 100, &mut bin.sink()), Ok(Progress::Done));
    assert_eq!(bin.0.len(), 7, "three frames, two memories and two DMA buffers: {:?}", bin.0);
    assert!(bin.0.iter().all(|released| released.memory.is_none()));
    let info = caps.object(memory).unwrap();
    assert_eq!((info.children, info.watermark), (0, 0));
    caps.retype(at(a, 0), ObjectKind::Frame, 4, at(a, 1), 1).unwrap();
    caps.audit().unwrap();
    // The last capability takes the memory with it.
    bin.0.clear();
    caps.destroy_space(a, &mut bin.sink()).unwrap();
    let given_back: Vec<_> = bin.0.iter().filter_map(|r| r.memory).collect();
    assert_eq!(given_back, [Extent { base: 0x400, pages: 16 }]);
    assert_eq!(caps.census(), Census::default());
    caps.audit().unwrap();
}

/// Deleting the capability to a memory object retyped from another moves
/// what was retyped from it up to the outer memory's capability, which
/// still covers it (a regression the property test found).
#[test]
fn nested_memory_survives_deleting_the_middle() {
    let caps = store();
    let a = caps.create_space(8).unwrap();
    caps.create_memory(at(a, 0), 0x400, 4).unwrap();
    caps.retype(at(a, 0), ObjectKind::Memory, 1, at(a, 1), 1).unwrap();
    caps.retype(at(a, 1), ObjectKind::Memory, 0, at(a, 2), 1).unwrap();
    caps.retype(at(a, 2), ObjectKind::Frame, 0, at(a, 3), 1).unwrap();
    caps.derive(at(a, 3), at(a, 4), Derivation::with_rights(Rights::READ | Rights::COPY)).unwrap();
    let mut bin = Bin::default();
    caps.delete(at(a, 1), &mut bin.sink()).unwrap();
    caps.delete(at(a, 2), &mut bin.sink()).unwrap();
    caps.delete(at(a, 3), &mut bin.sink()).unwrap();
    assert!(bin.0.is_empty(), "the frame keeps both memories alive: {:?}", bin.0);
    assert_eq!(caps.parent(at(a, 4)), Ok(Some(at(a, 0))));
    caps.audit().unwrap();
    // The outer memory still revokes it, and everything is given back.
    assert_eq!(caps.revoke(at(a, 0), 10, &mut bin.sink()), Ok(Progress::Done));
    assert_eq!(bin.0.len(), 3, "the frame and two memories: {:?}", bin.0);
    let info = caps.object(caps.get(at(a, 0)).unwrap().id().unwrap()).unwrap();
    assert_eq!((info.children, info.watermark), (0, 0));
    caps.audit().unwrap();
}

#[test]
fn stale_names_are_refused() {
    let caps = store();
    let a = caps.create_space(2).unwrap();
    let endpoint = caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    caps.destroy_space(a, &mut |_, _| {}).unwrap();
    assert_eq!(caps.get(at(a, 0)), Err(CapError::NoSuchSpace));
    let b = caps.create_space(2).unwrap();
    assert_eq!(b.index, a.index);
    assert_ne!(b, a);
    assert_eq!(caps.get(at(a, 0)), Err(CapError::NoSuchSpace));
    assert_eq!(caps.get(at(b, 2)), Err(CapError::NoSuchSlot));
    assert_eq!(caps.get(at(b, 0)), Err(CapError::Empty));
    let again = caps.create(at(b, 0), ObjectKind::Endpoint).unwrap();
    // A move between the live space and the stale name of its index is
    // refused either way, without taking the one space's lock twice.
    assert_eq!(caps.move_cap(at(b, 0), at(a, 1)), Err(CapError::NoSuchSpace));
    assert_eq!(caps.move_cap(at(a, 0), at(b, 1)), Err(CapError::NoSuchSpace));
    assert_eq!(caps.get(at(b, 0)).map(|cap| cap.id()), Ok(Some(again)));
    assert_eq!(again.index, endpoint.index);
    assert_ne!(again, endpoint);
    assert_eq!(caps.object(endpoint), None);
    assert_eq!(caps.create_space(0), Err(CapError::InvalidArgument));
    assert_eq!(caps.create_space(MAX_SLOTS + 1), Err(CapError::InvalidArgument));
}

#[test]
fn slot_flags_stay_with_the_slot() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    assert_eq!(caps.slot_flags(at(a, 1)), Err(CapError::Empty));
    assert_eq!(caps.set_slot_flags(at(a, 0), 1), Ok(0));
    assert_eq!(caps.slot_flags(at(a, 0)), Ok(1));
    assert_eq!(caps.find_flagged(a, 1, 0), Ok(Some(0)));
    assert_eq!(caps.find_flagged(a, 1, 1), Ok(None));
    // A copy starts clear, and a move leaves the flags behind.
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    assert_eq!(caps.slot_flags(at(a, 1)), Ok(0));
    caps.move_cap(at(a, 0), at(a, 2)).unwrap();
    assert_eq!(caps.slot_flags(at(a, 2)), Ok(0));
    assert_eq!(caps.find_flagged(a, 1, 0), Ok(None));
    // Deleting clears them too.
    caps.set_slot_flags(at(a, 2), 1).unwrap();
    caps.delete(at(a, 2), &mut |_, _| {}).unwrap();
    caps.derive(at(a, 1), at(a, 2), Derivation::COPY).unwrap();
    assert_eq!(caps.slot_flags(at(a, 2)), Ok(0));
    assert_eq!(caps.used_slots(a, 0), Ok(0b110));
    assert_eq!(caps.used_slots(a, 2), Ok(0b1));
    // A copy made with flags has them, and leaves its source's alone.
    caps.derive_flagged(at(a, 1), at(a, 3), Derivation::COPY, 1).unwrap();
    assert_eq!(caps.slot_flags(at(a, 3)), Ok(1));
    assert_eq!(caps.slot_flags(at(a, 1)), Ok(0));
    assert_eq!(caps.parent(at(a, 3)), Ok(Some(at(a, 1))));
    let full = caps.derive_flagged(at(a, 1), at(a, 2), Derivation::COPY, 1);
    assert_eq!(full, Err(CapError::Occupied));
    assert_eq!(caps.slot_flags(at(a, 2)), Ok(0));
    caps.audit().unwrap();
}

/// An object made before its space's lock is taken (ADR 0405) gets its
/// capability and the slot's flags in one hold of the lock, and is unmade
/// if the slot is full or the space has gone, giving back what the kernel
/// kept of it.
#[test]
fn objects_made_before_the_lock_are_placed_or_unmade() {
    let caps = Capabilities::<Global, u32>::new(Global).unwrap();
    let a = caps.create_space(4).unwrap();
    let kind = ObjectKind::File;
    let keep = |id: ObjectId, kept: &mut Option<u32>| {
        *kept = Some(id.index);
        Ok(id.index)
    };
    // EXECUTE is not a file's right, so it is dropped.
    let rights = Rights::READ | Rights::EXECUTE;
    let (id, index) = caps.create_in(at(a, 0), kind, rights, 1, keep).unwrap();
    assert_eq!(id.index, index);
    let cap = caps.get(at(a, 0)).unwrap();
    assert_eq!((cap.id(), cap.rights()), (Some(id), Rights::READ));
    assert_eq!(caps.slot_flags(at(a, 0)), Ok(1));
    assert_eq!(caps.with_kept(id, |kept| *kept), Some(id.index));
    caps.audit().unwrap();
    // Into a full slot: made, then unmade, and nothing else changed.
    let before = caps.census();
    assert_eq!(caps.create_in(at(a, 0), kind, Rights::READ, 0, keep), Err(CapError::Occupied));
    assert_eq!(caps.census().total_objects(), before.total_objects());
    assert_eq!(caps.slot_flags(at(a, 0)), Ok(1));
    caps.audit().unwrap();
    // A record that fails makes nothing.
    let fails = |_: ObjectId, _: &mut Option<u32>| Err::<(), _>(CapError::NoMemory);
    assert_eq!(caps.create_in(at(a, 1), kind, Rights::READ, 0, fails), Err(CapError::NoMemory));
    assert_eq!(caps.get(at(a, 1)), Err(CapError::Empty));
    // Kinds made from memory, and ranges, are not made this way.
    let memory = caps.create_in(at(a, 1), ObjectKind::Frame, Rights::READ, 0, keep);
    assert_eq!(memory, Err(CapError::InvalidArgument));
    caps.audit().unwrap();
    // Into a space that has gone.
    caps.destroy_space(a, &mut |_, _| {}).unwrap();
    assert_eq!(caps.create_in(at(a, 1), kind, Rights::READ, 0, keep), Err(CapError::NoSuchSpace));
    let census = caps.audit().unwrap();
    assert_eq!(census.total_objects(), 0);
}

/// A capability with no relatives is deleted with its space's lock held
/// only to take it out of the slot: its object is released once every
/// lock of the store has gone (ADR 0405).
#[test]
fn a_fast_delete_releases_with_no_lock_held() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    caps.create(at(a, 1), ObjectKind::Endpoint).unwrap();
    caps.derive(at(a, 1), at(a, 2), Derivation::COPY).unwrap();
    // A census that gives up rather than wait for a lock finds none held.
    let mut free = Vec::new();
    caps.delete(at(a, 0), &mut |_, _| free.push(caps.try_census().is_some())).unwrap();
    assert_eq!(free, [true]);
    // The slow path still holds its locks: a linked capability's object
    // goes with the tree lock held.
    caps.delete(at(a, 2), &mut |_, _| panic!("a capability's copy is left")).unwrap();
    caps.derive(at(a, 1), at(a, 2), Derivation::COPY).unwrap();
    caps.delete(at(a, 1), &mut |_, _| panic!("a capability's copy is left")).unwrap();
    let mut free = Vec::new();
    caps.with_tree(&[a], |tree| {
        tree.delete(at(a, 2), &mut |_, _| free.push(caps.try_census().is_some())).unwrap();
    });
    assert_eq!(free, [false]);
    let census = caps.audit().unwrap();
    assert_eq!(census.total_objects(), 0);
}

#[test]
fn the_linked_bit_says_which_slots_have_relatives() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    let b = caps.create_space(2).unwrap();
    // A new object's capability has no relatives: deleting or moving it
    // touches no other slot.
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    assert_eq!(caps.is_linked(at(a, 0)), Ok(false));
    caps.move_cap(at(a, 0), at(a, 3)).unwrap();
    assert_eq!(caps.is_linked(at(a, 3)), Ok(false));
    caps.move_cap(at(a, 3), at(a, 0)).unwrap();
    // A copy links both; deleting it in the same space unlinks the parent.
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    assert_eq!(caps.is_linked(at(a, 0)), Ok(true));
    assert_eq!(caps.is_linked(at(a, 1)), Ok(true));
    // A move carries the bit, and the links.
    caps.move_cap(at(a, 1), at(a, 2)).unwrap();
    assert_eq!(caps.is_linked(at(a, 2)), Ok(true));
    assert_eq!(caps.parent(at(a, 2)), Ok(Some(at(a, 0))));
    caps.delete(at(a, 2), &mut |_, _| {}).unwrap();
    assert_eq!(caps.is_linked(at(a, 0)), Ok(false));
    // A copy in another space leaves the parent marked when it goes: its
    // space's lock is not the one a delete there holds. That only sends
    // the next delete or move of the parent the slow way.
    caps.derive(at(a, 0), at(b, 0), Derivation::COPY).unwrap();
    caps.delete(at(b, 0), &mut |_, _| {}).unwrap();
    assert_eq!(caps.is_linked(at(a, 0)), Ok(true));
    assert_eq!(caps.parent(at(a, 0)), Ok(None));
    caps.audit().unwrap();
    // A revoke that leaves the capability with no relatives unlinks it.
    caps.derive(at(a, 0), at(b, 0), Derivation::COPY).unwrap();
    caps.derive(at(b, 0), at(a, 1), Derivation::COPY).unwrap();
    assert_eq!(caps.revoke(at(a, 0), usize::MAX, &mut |_, _| {}), Ok(Progress::Done));
    assert_eq!(caps.is_linked(at(a, 0)), Ok(false));
    assert_eq!(caps.is_linked(at(a, 1)), Err(CapError::Empty));
    caps.audit().unwrap();
}

/// Whether the version word of `at` moved since `seen`, which then
/// catches up.
fn moved(caps: &Store, at: SlotRef, seen: &mut u64) -> bool {
    let now = caps.slot_version(at).map_or(0, SlotVersion::get);
    core::mem::replace(seen, now) != now
}

#[test]
fn a_cached_capability_leaving_its_slot_moves_its_version() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    let mut seen = [0u64; 4];
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    // Deleting or moving a capability nobody cached changes nothing cached.
    caps.move_cap(at(a, 1), at(a, 2)).unwrap();
    caps.delete(at(a, 2), &mut |_, _| {}).unwrap();
    for slot in 0..4 {
        assert!(!moved(&caps, at(a, slot), &mut seen[slot as usize]));
    }
    assert_eq!(caps.get_to_cache(at(a, 1)), Err(CapError::Empty));
    // Once cached, moving it out of its slot or deleting it does.
    let cap = caps.get_to_cache(at(a, 0)).unwrap();
    assert_eq!(caps.get(at(a, 0)), Ok(cap));
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    assert!(!moved(&caps, at(a, 0), &mut seen[0]));
    caps.move_cap(at(a, 0), at(a, 3)).unwrap();
    assert!(moved(&caps, at(a, 0), &mut seen[0]));
    assert!(!moved(&caps, at(a, 0), &mut seen[0]));
    // Its new slot is not cached.
    caps.delete(at(a, 3), &mut |_, _| {}).unwrap();
    assert!(!moved(&caps, at(a, 3), &mut seen[3]));
    // A revoke of its parent, and destroying its space, take it out too.
    caps.get_to_cache(at(a, 1)).unwrap();
    caps.create(at(a, 0), ObjectKind::Notification).unwrap();
    caps.derive(at(a, 0), at(a, 2), Derivation::COPY).unwrap();
    caps.get_to_cache(at(a, 2)).unwrap();
    assert_eq!(caps.revoke(at(a, 0), usize::MAX, &mut |_, _| {}), Ok(Progress::Done));
    assert!(moved(&caps, at(a, 2), &mut seen[2]));
    caps.get_to_cache(at(a, 0)).unwrap();
    caps.destroy_space(a, &mut |_, _| {}).unwrap();
    assert!(moved(&caps, at(a, 0), &mut seen[0]));
    assert!(moved(&caps, at(a, 1), &mut seen[1]));
    caps.audit().unwrap();
}

#[test]
fn a_departure_leaves_other_spaces_and_most_slots_as_they_were() {
    let caps = store();
    let a = caps.create_space(SLOT_VERSIONS as u32 + 2).unwrap();
    let b = caps.create_space(2).unwrap();
    caps.create(at(a, 0), ObjectKind::Endpoint).unwrap();
    caps.derive(at(a, 0), at(a, 1), Derivation::COPY).unwrap();
    caps.derive(at(a, 0), at(b, 0), Derivation::COPY).unwrap();
    let words = [at(a, 1), at(a, SLOT_VERSIONS as u32), at(b, 0)];
    let mut seen = words.map(|at| caps.slot_version(at).unwrap().get());
    caps.get_to_cache(at(a, 0)).unwrap();
    caps.get_to_cache(at(a, 1)).unwrap();
    caps.get_to_cache(at(b, 0)).unwrap();
    // Slot 0 is cached in both spaces: taking it out of a moves only the
    // word that a's slot 0 shares with a's slot SLOT_VERSIONS.
    let cap = caps.get(at(a, 0)).unwrap();
    caps.move_cap(at(a, 0), at(a, 2)).unwrap();
    assert!(!moved(&caps, words[0], &mut seen[0]));
    assert!(moved(&caps, words[1], &mut seen[1]));
    assert!(!moved(&caps, words[2], &mut seen[2]));
    assert_eq!(caps.get(at(a, 2)), Ok(cap));
    caps.audit().unwrap();
}

#[test]
fn spaces_grow_and_keep_what_they_hold() {
    let caps = store();
    let a = caps.create_space(2).unwrap();
    let b = caps.create_space(2).unwrap();
    caps.create(at(a, 1), ObjectKind::Endpoint).unwrap();
    caps.derive(at(a, 1), at(b, 0), Derivation::COPY).unwrap();
    assert_eq!(caps.get(at(a, 5)), Err(CapError::NoSuchSlot));
    assert_eq!(caps.grow_space(a, 8), Ok(8));
    assert_eq!(caps.slots(a), Ok(8));
    // Never smaller.
    assert_eq!(caps.grow_space(a, 4), Ok(8));
    assert_eq!(caps.grow_space(a, MAX_SLOTS + 1), Err(CapError::InvalidArgument));
    caps.derive(at(b, 0), at(a, 7), Derivation::COPY).unwrap();
    assert_eq!(caps.parent(at(b, 0)), Ok(Some(at(a, 1))));
    assert_eq!(caps.revoke(at(a, 1), 100, &mut |_, _| {}), Ok(Progress::Done));
    assert_eq!(caps.get(at(a, 7)), Err(CapError::Empty));
    caps.audit().unwrap();
}

#[test]
fn device_ranges_narrow() {
    let caps = store();
    let a = caps.create_space(4).unwrap();
    caps.grant_range(at(a, 0), ObjectKind::IoPorts, 0, 1 << 16).unwrap();
    caps.derive(at(a, 0), at(a, 1), Derivation::with_range(0x60, 5)).unwrap();
    assert_eq!(caps.get(at(a, 1)).unwrap().range(), Some((0x60, 5)));
    assert_eq!(
        caps.derive(at(a, 1), at(a, 2), Derivation::with_range(0, 6)),
        Err(CapError::OutOfRange)
    );
    assert_eq!(
        caps.grant_range(at(a, 2), ObjectKind::IoPorts, 1, 1 << 16),
        Err(CapError::OutOfRange)
    );
    assert_eq!(caps.grant_range(at(a, 2), ObjectKind::Frame, 0, 1), Err(CapError::NotARange));
    assert_eq!(caps.create(at(a, 2), ObjectKind::Frame), Err(CapError::InvalidArgument));
    caps.audit().unwrap();
}

/// Makes an endpoint in `at` that keeps its own index in its record, the
/// object made before the space's lock is taken
/// ([`Capabilities::create_in`]).
fn make_first(caps: &Capabilities<Global, u32>, at: SlotRef) -> Result<ObjectId, CapError> {
    let keep = |id: ObjectId, kept: &mut Option<u32>| {
        *kept = Some(id.index);
        Ok(())
    };
    let kind = ObjectKind::Endpoint;
    caps.create_in(at, kind, kind.rights(), 0, keep).map(|(id, ())| id)
}

/// Threads at once, as on four CPUs: each opens and closes in its own
/// space (the fast path, making objects under the space's lock and before
/// it), copies into its own slots and into the next
/// thread's (the slow path, crossing spaces), moves, deletes what the
/// thread before it copied in, revokes, and copies from a capability every
/// thread shares. Whatever each operation answers, the store must stay
/// whole, every object made must be released once its capabilities are
/// gone, and what is kept of each object in its record (here its index)
/// must be handed back with it, once.
#[test]
fn threads_at_once_keep_the_store_whole() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    const THREADS: usize = 4;
    const ROUNDS: usize = 200_000;
    /// Slots each thread fills itself; the rest of its space is its inbox.
    const OWN: u32 = 8;
    const SLOTS: u32 = 16;
    let caps = Arc::new(Capabilities::<Global, u32>::new(Global).unwrap());
    let spaces: Vec<SpaceId> = (0..THREADS).map(|_| caps.create_space(SLOTS).unwrap()).collect();
    let shared = at(spaces[0], SLOTS - 1);
    // Each object made keeps its own index in its record.
    let make = |space: &mut SpaceView<'_, Global, u32>, at: SlotRef| {
        let rights = ObjectKind::Endpoint.rights();
        space.create_recorded(at, ObjectKind::Endpoint, rights, |id, kept| {
            *kept = Some(id.index);
            Ok(())
        })
    };
    // Each object released must come back with what was kept of it.
    let back = |released: &Released, kept: Option<u32>| {
        assert_eq!(kept, Some(released.id.index), "an object came back without its own record");
    };
    caps.in_space(shared.space, |space| make(space, shared)).unwrap().unwrap();
    let made = Arc::new(AtomicUsize::new(1));
    let released = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(THREADS));
    let threads: Vec<_> = (0..THREADS)
        .map(|t| {
            let (caps, made, released, barrier) =
                (caps.clone(), made.clone(), released.clone(), barrier.clone());
            let (me, next) = (spaces[t], spaces[(t + 1) % THREADS]);
            std::thread::spawn(move || {
                let mut sink = |gone: Released, kept: Option<u32>| {
                    back(&gone, kept);
                    released.fetch_add(1, Ordering::Relaxed);
                };
                // xorshift64, seeded per thread.
                let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (t as u64 + 1);
                let mut next_random = move || {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed
                };
                barrier.wait();
                for _ in 0..ROUNDS {
                    let r = next_random();
                    let own = at(me, (r >> 8) as u32 % OWN);
                    let other = at(me, (r >> 16) as u32 % OWN);
                    let inbox = at(next, OWN + (r >> 24) as u32 % (SLOTS - OWN - 1));
                    let mine = at(me, OWN + (r >> 32) as u32 % (SLOTS - OWN - 1));
                    match r % 9 {
                        0 => {
                            if let Ok(Ok(_)) = caps.in_space(me, |space| make(space, own)) {
                                made.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        1 => {
                            if make_first(&caps, own).is_ok() {
                                made.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        2 => {
                            let _ = caps.delete(own, &mut sink);
                        }
                        3 => {
                            let _ = caps.derive(own, other, Derivation::COPY);
                        }
                        4 => {
                            let _ = caps.derive(own, inbox, Derivation::COPY);
                        }
                        5 => {
                            let _ = caps.delete(mine, &mut sink);
                        }
                        6 => {
                            let _ = caps.move_cap(own, other);
                        }
                        7 => {
                            let _ = caps.revoke(own, 4, &mut sink);
                        }
                        _ => {
                            let _ = caps.derive(shared, own, Derivation::COPY);
                            let _ = caps.get_to_cache(own);
                        }
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    caps.audit().unwrap();
    // A revoke left half done keeps its mark; one more turn ends each.
    for space in &spaces {
        for slot in 0..SLOTS {
            let _ = caps.continue_revoke(at(*space, slot), usize::MAX, &mut |gone, kept| {
                back(&gone, kept);
                released.fetch_add(1, Ordering::Relaxed);
            });
        }
    }
    caps.audit().unwrap();
    for space in spaces {
        caps.destroy_space(space, &mut |gone, kept| {
            back(&gone, kept);
            released.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    }
    let census = caps.audit().unwrap();
    assert_eq!((census.total_caps(), census.total_objects()), (0, 0));
    assert_eq!(made.load(Ordering::Relaxed), released.load(Ordering::Relaxed));
    let mut left = 0;
    caps.each_kept(|_, _| left += 1);
    assert_eq!(left, 0, "a record kept something of an object that went");
}

/// Threads of one process at once: four threads share one space, as the
/// threads of a process share its capability space, and open and close in
/// it (objects made before the space's lock and released after it, ADR
/// 0405), copy and move between its slots and look capabilities up to
/// cache them. The store must stay whole, and every object made must come
/// back once, with its own record.
#[test]
fn threads_of_one_space_keep_the_store_whole() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    const THREADS: usize = 4;
    const ROUNDS: usize = 100_000;
    const SLOTS: u32 = 32;
    let caps = Arc::new(Capabilities::<Global, u32>::new(Global).unwrap());
    let space = caps.create_space(SLOTS).unwrap();
    let back = |released: &Released, kept: Option<u32>| {
        assert_eq!(kept, Some(released.id.index), "an object came back without its own record");
    };
    let made = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(THREADS));
    let threads: Vec<_> = (0..THREADS)
        .map(|t| {
            let (caps, made, released, barrier) =
                (caps.clone(), made.clone(), released.clone(), barrier.clone());
            std::thread::spawn(move || {
                let mut sink = |gone: Released, kept: Option<u32>| {
                    back(&gone, kept);
                    released.fetch_add(1, Ordering::Relaxed);
                };
                // xorshift64, seeded per thread.
                let mut seed = 0x2545_f491_4f6c_dd1du64 ^ (t as u64 + 1);
                let mut next_random = move || {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed
                };
                barrier.wait();
                for _ in 0..ROUNDS {
                    let r = next_random();
                    let one = at(space, (r >> 8) as u32 % SLOTS);
                    let other = at(space, (r >> 16) as u32 % SLOTS);
                    match r % 10 {
                        0..=2 => {
                            if make_first(&caps, one).is_ok() {
                                made.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        3 => {
                            let kind = ObjectKind::Notification;
                            let made_here = caps.in_space(space, |view| {
                                view.create_recorded(one, kind, kind.rights(), |id, kept| {
                                    *kept = Some(id.index);
                                    Ok(())
                                })
                            });
                            if let Ok(Ok(_)) = made_here {
                                made.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        4..=6 => {
                            let _ = caps.delete(one, &mut sink);
                        }
                        7 => {
                            let _ = caps.derive(one, other, Derivation::COPY);
                        }
                        8 => {
                            let _ = caps.move_cap(one, other);
                        }
                        _ => {
                            let _ = caps.get_to_cache(one);
                        }
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    caps.audit().unwrap();
    caps.destroy_space(space, &mut |gone, kept| {
        back(&gone, kept);
        released.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    let census = caps.audit().unwrap();
    assert_eq!((census.total_caps(), census.total_objects()), (0, 0));
    assert_eq!(made.load(Ordering::Relaxed), released.load(Ordering::Relaxed));
}

// ---- Random operation sequences against a model ----

const SPACES: u32 = 3;
const SLOTS: u32 = 6;

#[derive(Clone, Debug)]
enum Op {
    Create {
        at: (u32, u32),
        kind: usize,
    },
    Memory {
        at: (u32, u32),
        pages: u64,
    },
    Ports {
        at: (u32, u32),
        base: u64,
        len: u64,
    },
    Derive {
        from: (u32, u32),
        to: (u32, u32),
        rights: u16,
        badge: Option<u64>,
        range: Option<(u64, u64)>,
    },
    Seal {
        from: (u32, u32),
        key: (u32, u32),
        to: (u32, u32),
    },
    Unseal {
        from: (u32, u32),
        key: (u32, u32),
        to: (u32, u32),
    },
    Retype {
        from: (u32, u32),
        kind: usize,
        order: u32,
        to: (u32, u32),
        count: u32,
    },
    Move {
        from: (u32, u32),
        to: (u32, u32),
    },
    Delete {
        at: (u32, u32),
    },
    Revoke {
        at: (u32, u32),
        budget: usize,
    },
    Recreate {
        space: u32,
    },
}

/// A slot: (space, slot) as given, or, with a space number of `SPACES`,
/// the n-th of the slots that suit the operation (see `Run::resolve`), so
/// most operations find a capability to work on.
fn slot() -> impl Strategy<Value = (u32, u32)> {
    prop_oneof![1 => (0..SPACES, 0..SLOTS), 3 => (Just(SPACES), any::<u32>())]
}

/// What an operation wants in a slot it names.
#[derive(Clone, Copy)]
enum Want {
    Empty,
    Full(fn(&Capability) -> bool),
}

/// Mostly rights masks that keep `copy` and `transfer`, so chains grow.
fn mask() -> impl Strategy<Value = u16> {
    prop_oneof![
        3 => any::<u16>().prop_map(|bits| bits | Rights::COPY.bits() | Rights::TRANSFER.bits()),
        1 => any::<u16>(),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    // Endpoints twice as often as other kernel objects: they are the keys.
    let kind = prop_oneof![2..7usize, Just(5usize)];
    let made_from_memory = prop_oneof![Just(0usize), Just(1), Just(10), Just(1), Just(5)];
    prop_oneof![
        2 => (slot(), kind).prop_map(|(at, kind)| Op::Create { at, kind }),
        1 => (slot(), 1..17u64).prop_map(|(at, pages)| Op::Memory { at, pages }),
        1 => (slot(), 0..8u64, 0..9u64).prop_map(|(at, base, len)| Op::Ports { at, base, len }),
        8 => (slot(), slot(), mask(), proptest::option::weighted(0.2, 0..3u64),
              proptest::option::weighted(0.2, (0..5u64, 0..5u64)))
            .prop_map(|(from, to, rights, badge, range)| Op::Derive { from, to, rights, badge, range }),
        2 => (slot(), slot(), slot()).prop_map(|(from, key, to)| Op::Seal { from, key, to }),
        2 => (slot(), slot(), slot()).prop_map(|(from, key, to)| Op::Unseal { from, key, to }),
        3 => (slot(), made_from_memory, 0..3u32, slot(), prop_oneof![1 => Just(0u32), 6 => 1..3u32])
            .prop_map(|(from, kind, order, to, count)| Op::Retype { from, kind, order, to, count }),
        3 => (slot(), slot()).prop_map(|(from, to)| Op::Move { from, to }),
        3 => slot().prop_map(|at| Op::Delete { at }),
        2 => (slot(), 0..4usize).prop_map(|(at, budget)| Op::Revoke { at, budget }),
        1 => (0..SPACES).prop_map(|space| Op::Recreate { space }),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    cap: Capability,
    parent: Option<(u32, u32)>,
    depth: u8,
    /// The store's `linked` bit, which the model keeps by the same rules.
    linked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Obj {
    caps: u32,
    children: u32,
    extent: Option<Extent>,
    watermark: u64,
    origin: Option<ObjectId>,
}

/// The derivation tree as plain maps, with each operation written out
/// the simplest way: what the store must do.
#[derive(Default)]
struct Model {
    nodes: HashMap<(u32, u32), Node>,
    objects: HashMap<ObjectId, Obj>,
    released: Vec<ObjectId>,
}

impl Model {
    fn children(&self, of: (u32, u32)) -> Vec<(u32, u32)> {
        self.nodes.iter().filter(|(_, n)| n.parent == Some(of)).map(|(&k, _)| k).collect()
    }

    fn descendants(&self, of: (u32, u32)) -> Vec<(u32, u32)> {
        let mut found = self.children(of);
        let mut i = 0;
        while i < found.len() {
            let more = self.children(found[i]);
            found.extend(more);
            i += 1;
        }
        found
    }

    /// How many parents `at` has above it.
    fn distance(&self, at: (u32, u32)) -> u8 {
        let mut steps = 0;
        let mut up = self.nodes[&at].parent;
        while let Some(parent) = up {
            steps += 1;
            up = self.nodes[&parent].parent;
        }
        steps
    }

    fn may_derive(&self, from: (u32, u32), to: (u32, u32), cap: &Capability) -> bool {
        (from.0 == to.0 || cap.rights().contains(Rights::TRANSFER))
            && self.distance(from) < MAX_DEPTH
    }

    /// A capability derived from `parent`: the depths from `parent` up
    /// become their distances from the root first.
    fn add(&mut self, at: (u32, u32), cap: Capability, parent: Option<(u32, u32)>) {
        if let Some(parent) = parent {
            let mut depth = self.distance(parent);
            let mut up = Some(parent);
            while let Some(key) = up {
                let node = self.nodes.get_mut(&key).unwrap();
                node.depth = depth;
                depth = depth.saturating_sub(1);
                up = node.parent;
            }
        }
        let depth = parent.map_or(0, |p| self.nodes[&p].depth + 1);
        if let Some(parent) = parent {
            self.nodes.get_mut(&parent).unwrap().linked = true;
        }
        self.nodes.insert(at, Node { cap, parent, depth, linked: parent.is_some() });
        if let Some(id) = cap.id() {
            self.objects.entry(id).or_insert(Obj {
                caps: 0,
                children: 0,
                extent: None,
                watermark: 0,
                origin: None,
            });
            self.objects.get_mut(&id).unwrap().caps += 1;
        }
    }

    fn remove(&mut self, at: (u32, u32)) {
        let node = self.nodes.remove(&at).unwrap();
        for child in self.children(at) {
            self.nodes.get_mut(&child).unwrap().parent = node.parent;
        }
        // A parent in the same space left with no relatives is unlinked;
        // one in another space keeps its bit.
        if let Some(parent) = node.parent
            && parent.0 == at.0
        {
            self.unlink_if_alone(parent);
        }
        let Some(mut id) = node.cap.id() else { return };
        self.objects.get_mut(&id).unwrap().caps -= 1;
        loop {
            let obj = self.objects[&id];
            if obj.caps > 0 || obj.children > 0 {
                return;
            }
            self.objects.remove(&id);
            self.released.push(id);
            let Some(origin) = obj.origin else { return };
            let parent = self.objects.get_mut(&origin).unwrap();
            parent.children -= 1;
            if parent.children == 0 {
                parent.watermark = 0;
            }
            id = origin;
        }
    }

    /// A capability left with no relatives is unlinked, and a root again:
    /// its depth is 0.
    fn unlink_if_alone(&mut self, at: (u32, u32)) {
        if self.nodes[&at].parent.is_none() && self.children(at).is_empty() {
            let node = self.nodes.get_mut(&at).unwrap();
            node.linked = false;
            node.depth = 0;
        }
    }

    fn clear_space(&mut self, space: u32) {
        for slot in 0..SLOTS {
            if self.nodes.contains_key(&(space, slot)) {
                self.remove((space, slot));
            }
        }
    }
}

struct Run {
    caps: Store,
    spaces: Vec<SpaceId>,
    model: Model,
}

impl Run {
    fn new() -> Run {
        let caps = store();
        let spaces = (0..SPACES).map(|_| caps.create_space(SLOTS).unwrap()).collect();
        Run { caps, spaces, model: Model::default() }
    }

    fn at(&self, (space, slot): (u32, u32)) -> SlotRef {
        SlotRef::new(self.spaces[space as usize], slot)
    }

    /// The slot `pick` names, as `slot()` describes.
    fn pick(&self, (space, n): (u32, u32), want: Want) -> (u32, u32) {
        if space < SPACES {
            return (space, n);
        }
        let all = (0..SPACES * SLOTS).map(|k| (k / SLOTS, k % SLOTS));
        let nodes = &self.model.nodes;
        let mut candidates: Vec<_> = match want {
            Want::Empty => all.filter(|k| !nodes.contains_key(k)).collect(),
            Want::Full(suits) => {
                all.clone().filter(|k| nodes.get(k).is_some_and(|n| suits(&n.cap))).collect()
            }
        };
        if candidates.is_empty() {
            candidates = (0..SPACES * SLOTS).map(|k| (k / SLOTS, k % SLOTS)).collect();
        }
        candidates[n as usize % candidates.len()]
    }

    /// `op` with its picked slots resolved.
    fn resolve(&self, op: &Op) -> Op {
        let any: fn(&Capability) -> bool = |_| true;
        let full = |pick, suits| self.pick(pick, Want::Full(suits));
        let empty = |pick| self.pick(pick, Want::Empty);
        match *op {
            Op::Create { at, kind } => Op::Create { at: empty(at), kind },
            Op::Memory { at, pages } => Op::Memory { at: empty(at), pages },
            Op::Ports { at, base, len } => Op::Ports { at: empty(at), base, len },
            Op::Derive { from, to, rights, badge, range } => {
                Op::Derive { from: full(from, any), to: empty(to), rights, badge, range }
            }
            Op::Seal { from, key, to } => Op::Seal {
                from: full(from, |c| c.sealed_by().is_none()),
                key: full(key, |c| c.kind() == ObjectKind::Endpoint),
                to: empty(to),
            },
            Op::Unseal { from, key, to } => {
                let from = full(from, |c| c.sealed_by().is_some());
                let sealer = self.model.nodes.get(&from).and_then(|n| n.cap.sealed_by());
                let key = match sealer {
                    Some(sealer) if key.0 == SPACES => {
                        let keys: Vec<_> = (0..SPACES * SLOTS)
                            .map(|k| (k / SLOTS, k % SLOTS))
                            .filter(|k| {
                                self.model.nodes.get(k).is_some_and(|n| n.cap.id() == Some(sealer))
                            })
                            .collect();
                        if keys.is_empty() {
                            full(key, any)
                        } else {
                            keys[key.1 as usize % keys.len()]
                        }
                    }
                    _ => full(key, any),
                };
                Op::Unseal { from, key, to: empty(to) }
            }
            Op::Retype { from, kind, order, to, count } => Op::Retype {
                from: full(from, |c| c.kind() == ObjectKind::Memory),
                kind,
                order,
                to: empty(to),
                count,
            },
            Op::Move { from, to } => Op::Move { from: full(from, any), to: empty(to) },
            Op::Delete { at } => Op::Delete { at: full(at, any) },
            Op::Revoke { at, budget } => {
                Op::Revoke { at: full(at, |c| c.rights().contains(Rights::COPY)), budget }
            }
            Op::Recreate { space } => Op::Recreate { space },
        }
    }

    /// Runs `op` on the store and the model; true if the store accepted it.
    fn apply(&mut self, op: &Op) -> bool {
        let op = &self.resolve(op);
        let mut released = Vec::new();
        let mut sink = |r: Released, _: Option<()>| released.push(r.id);
        let spaces = self.spaces.clone();
        let place = |(space, slot): (u32, u32)| SlotRef::new(spaces[space as usize], slot);
        let model = &mut self.model;
        let accepted = match *op {
            Op::Create { at, kind } => {
                let kind = ObjectKind::ALL[kind];
                let result = self.caps.create(place(at), kind);
                assert_eq!(result.is_ok(), !model.nodes.contains_key(&at));
                if let Ok(id) = result {
                    model.add(at, self.caps.get(place(at)).unwrap(), None);
                    assert_eq!(model.nodes[&at].cap.id(), Some(id));
                }
                result.is_ok()
            }
            Op::Memory { at, pages } => {
                let slot = place(at);
                let result = self.caps.create_memory(slot, 0x1000 + 0x40 * u64::from(at.1), pages);
                assert_eq!(result.is_ok(), !model.nodes.contains_key(&at));
                if let Ok(id) = result {
                    model.add(at, self.caps.get(slot).unwrap(), None);
                    let obj = model.objects.get_mut(&id).unwrap();
                    obj.extent = Some(Extent { base: 0x1000 + 0x40 * u64::from(at.1), pages });
                }
                result.is_ok()
            }
            Op::Ports { at, base, len } => {
                let slot = place(at);
                let result = self.caps.grant_range(slot, ObjectKind::IoPorts, base, len);
                assert_eq!(result.is_ok(), !model.nodes.contains_key(&at) && len > 0);
                if result.is_ok() {
                    model.add(at, self.caps.get(slot).unwrap(), None);
                }
                result.is_ok()
            }
            Op::Derive { from, to, rights, badge, range } => {
                let how = Derivation { rights: Rights::from_bits_truncate(rights), badge, range };
                let (src, dst) = (place(from), place(to));
                let result = self.caps.derive(src, dst, how);
                let expected = match model.nodes.get(&from) {
                    Some(node) if !model.nodes.contains_key(&to) => {
                        node.cap.derive(how).ok().filter(|_| model.may_derive(from, to, &node.cap))
                    }
                    _ => None,
                };
                assert_eq!(result.is_ok(), expected.is_some(), "{result:?}");
                if let Some(cap) = expected {
                    model.add(to, cap, Some(from));
                }
                result.is_ok()
            }
            Op::Seal { from, key, to } | Op::Unseal { from, key, to } => {
                let seal = matches!(op, Op::Seal { .. });
                let (src, k, dst) = (place(from), place(key), place(to));
                let result =
                    if seal { self.caps.seal(src, k, dst) } else { self.caps.unseal(src, k, dst) };
                let expected = match (model.nodes.get(&from), model.nodes.get(&key)) {
                    (Some(node), Some(key)) if !model.nodes.contains_key(&to) => {
                        let made = if seal {
                            node.cap.seal_with(&key.cap)
                        } else {
                            node.cap.unseal_with(&key.cap)
                        };
                        made.ok().filter(|_| model.may_derive(from, to, &node.cap))
                    }
                    _ => None,
                };
                assert_eq!(result.is_ok(), expected.is_some(), "{op:?}: {result:?}");
                if let Some(cap) = expected {
                    model.add(to, cap, Some(from));
                }
                result.is_ok()
            }
            Op::Retype { from, kind, order, to, count } => {
                let kind = ObjectKind::ALL[kind];
                let result = self.caps.retype(place(from), kind, order, place(to), count);
                let fits = count > 0
                    && to.1 + count <= SLOTS
                    && (to.1..to.1 + count).all(|s| !model.nodes.contains_key(&(to.0, s)));
                let expected = match model.nodes.get(&from) {
                    Some(node) if fits => {
                        let cap = node.cap;
                        let ok = cap.retyped(kind, ObjectId { index: 0, generation: 0 }).is_ok()
                            && model.may_derive(from, to, &cap);
                        let carved = ok
                            .then(|| {
                                let memory = model.objects[&cap.id().unwrap()];
                                let extent = memory.extent.unwrap();
                                carve(
                                    extent.base,
                                    extent.pages,
                                    memory.watermark,
                                    order,
                                    count.into(),
                                )
                                .ok()
                            })
                            .flatten();
                        carved.map(|(offset, watermark)| {
                            (cap, extent_of(model, &cap), offset, watermark)
                        })
                    }
                    _ => None,
                };
                assert_eq!(result.is_ok(), expected.is_some(), "{op:?}: {result:?}");
                if let Some((cap, base, offset, watermark)) = expected {
                    let memory = cap.id().unwrap();
                    for i in 0..count {
                        let slot = (to.0, to.1 + i);
                        let made = self.caps.get(place(slot)).unwrap();
                        assert_eq!(made, cap.retyped(kind, made.id().unwrap()).unwrap());
                        model.add(slot, made, Some(from));
                        let obj = model.objects.get_mut(&made.id().unwrap()).unwrap();
                        obj.extent = Some(Extent {
                            base: base + offset + (u64::from(i) << order),
                            pages: 1 << order,
                        });
                        obj.origin = Some(memory);
                    }
                    let parent = model.objects.get_mut(&memory).unwrap();
                    parent.children += count;
                    parent.watermark = watermark;
                }
                result.is_ok()
            }
            Op::Move { from, to } => {
                let result = self.caps.move_cap(place(from), place(to));
                let expected = match model.nodes.get(&from) {
                    Some(node) if !model.nodes.contains_key(&to) => {
                        from.0 == to.0 || node.cap.rights().contains(Rights::TRANSFER)
                    }
                    _ => false,
                };
                assert_eq!(result.is_ok(), expected, "{op:?}: {result:?}");
                if expected {
                    let node = model.nodes.remove(&from).unwrap();
                    for child in model.children(from) {
                        model.nodes.get_mut(&child).unwrap().parent = Some(to);
                    }
                    model.nodes.insert(to, node);
                }
                result.is_ok()
            }
            Op::Delete { at } => {
                let result = self.caps.delete(place(at), &mut sink);
                assert_eq!(result.is_ok(), model.nodes.contains_key(&at));
                if result.is_ok() {
                    model.remove(at);
                }
                result.is_ok()
            }
            Op::Revoke { at, budget } => {
                let slot = place(at);
                let mut result = self.caps.revoke(slot, budget, &mut sink);
                assert_eq!(result.is_ok(), model.nodes.contains_key(&at));
                let free = (0..SPACES * SLOTS)
                    .map(|n| (n / SLOTS, n % SLOTS))
                    .find(|k| !model.nodes.contains_key(k));
                // Finish it in steps of at least one, auditing in between;
                // meanwhile nothing can be made from it.
                while result == Ok(Progress::More) {
                    self.caps.audit().unwrap();
                    if let Some(free) = free {
                        assert!(self.caps.derive(slot, place(free), Derivation::COPY).is_err());
                    }
                    result = self.caps.revoke(slot, budget.max(1), &mut sink);
                }
                if result.is_ok() {
                    // Deepest first, as the store does.
                    let mut below = model.descendants(at);
                    below.sort_by_key(|k| std::cmp::Reverse(model.nodes[k].depth));
                    for node in below {
                        model.remove(node);
                    }
                    model.unlink_if_alone(at);
                }
                result.is_ok()
            }
            Op::Recreate { space } => {
                self.caps.destroy_space(spaces[space as usize], &mut sink).unwrap();
                model.clear_space(space);
                let id = self.caps.create_space(SLOTS).unwrap();
                assert_ne!(id, self.spaces[space as usize]);
                self.spaces[space as usize] = id;
                true
            }
        };
        released.sort_by_key(|id| (id.index, id.generation));
        self.model.released.sort_by_key(|id| (id.index, id.generation));
        assert_eq!(released, std::mem::take(&mut self.model.released), "released by {op:?}");
        accepted
    }

    fn compare(&self) {
        let census = self.caps.audit().unwrap_or_else(|err| panic!("audit: {err}"));
        assert_eq!(census.total_caps(), self.model.nodes.len() as u64);
        assert_eq!(census.total_objects(), self.model.objects.len() as u64);
        for space in 0..SPACES {
            for slot in 0..SLOTS {
                let at = self.at((space, slot));
                match self.model.nodes.get(&(space, slot)) {
                    None => assert_eq!(self.caps.get(at), Err(CapError::Empty)),
                    Some(node) => {
                        assert_eq!(self.caps.get(at), Ok(node.cap));
                        assert_eq!(self.caps.parent(at), Ok(node.parent.map(|p| self.at(p))));
                        assert_eq!(self.caps.depth(at), Ok(node.depth));
                        assert_eq!(self.caps.is_linked(at), Ok(node.linked), "{at}");
                    }
                }
            }
        }
        for (&id, obj) in &self.model.objects {
            let info = self.caps.object(id).expect("the model's object exists");
            assert_eq!(
                (info.caps, info.children, info.extent, info.watermark, info.origin),
                (obj.caps, obj.children, obj.extent, obj.watermark, obj.origin),
                "object {id}"
            );
        }
    }
}

fn extent_of(model: &Model, cap: &Capability) -> u64 {
    model.objects[&cap.id().unwrap()].extent.unwrap().base
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

    /// Every operation does what the model says, and leaves the store
    /// consistent: after each one the audit passes and the store holds the
    /// model's capabilities, with the model's parents, depths and object
    /// counts.
    #[test]
    fn the_store_follows_the_model(ops in proptest::collection::vec(op(), 1..60)) {
        let mut run = Run::new();
        for op in &ops {
            run.apply(op);
            run.compare();
        }
        // Tearing everything down releases every object.
        for space in 0..SPACES {
            let mut sink = |_, _: Option<()>| {};
            run.caps.destroy_space(run.spaces[space as usize], &mut sink).unwrap();
        }
        prop_assert_eq!(run.caps.census(), Census::default());
    }

    /// A cache of capabilities looked up with `get_to_cache`, each kept
    /// while its slot's version word stays, never holds a capability its
    /// slot no longer has: what the kernel's per-CPU caches rely on.
    #[test]
    fn a_cache_the_store_keeps_fresh_is_never_wrong(
        ops in proptest::collection::vec((op(), slot()), 1..60)
    ) {
        let mut run = Run::new();
        let mut cache = HashMap::new();
        for (op, look) in &ops {
            run.apply(op);
            // An entry stands while its slot's version word is what it was
            // before the lookup, as the kernel's per-CPU caches check.
            cache.retain(|&at, &mut (_, seen)| {
                run.caps.slot_version(at).map(SlotVersion::get) == Some(seen)
            });
            for (&at, &(cap, _)) in &cache {
                prop_assert_eq!(run.caps.get(at), Ok(cap), "after {:?}", op);
            }
            let at = run.at(run.pick(*look, Want::Full(|_| true)));
            let seen = run.caps.slot_version(at).map(SlotVersion::get);
            if let (Some(seen), Ok(cap)) = (seen, run.caps.get_to_cache(at)) {
                cache.insert(at, (cap, seen));
            }
        }
    }

    /// Whatever the sequence, no capability in the store holds a right
    /// its kind lacks or grants more than its parent, and none is further
    /// from a root than its depth says.
    #[test]
    fn no_sequence_widens_rights(ops in proptest::collection::vec(op(), 1..60)) {
        let mut run = Run::new();
        for op in &ops {
            run.apply(op);
        }
        for space in 0..SPACES {
            for slot in 0..SLOTS {
                let at = run.at((space, slot));
                let Ok(cap) = run.caps.get(at) else { continue };
                prop_assert!(cap.kind().rights().contains(cap.rights()));
                let mut steps = 0u8;
                let mut below = cap;
                let mut up = run.caps.parent(at).unwrap();
                while let Some(parent) = up {
                    let above = run.caps.get(parent).unwrap();
                    prop_assert!(above.rights().contains(below.rights()));
                    steps += 1;
                    below = above;
                    up = run.caps.parent(parent).unwrap();
                }
                prop_assert!(steps <= run.caps.depth(at).unwrap());
            }
        }
    }
}
