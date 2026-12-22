// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The queues of packets between interfaces.

use std::collections::VecDeque;
use std::vec::Vec;

use radix_packet::{Headers, Transport, Work};

use crate::layer2::{tag, vlan_of};
use crate::queue::{Packet, Place, Queue};
use crate::{Note, Taken};

fn queue(bytes: usize, places: usize) -> Queue<Vec<u8>, Vec<Place>> {
    Queue::new(std::vec![0; bytes], std::vec![Place::default(); places])
}

#[test]
fn a_queue_gives_back_what_went_in_in_order() {
    // Against a list of what it should hold, with packets of every length
    // that fits, some that do not, and the ring going round many times.
    let mut queue = queue(1000, 24);
    let mut list: VecDeque<Vec<u8>> = VecDeque::new();
    let mut state = 0x9e37_79b9u32;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % below
    };
    let (mut refused, mut out) = (0, [0; 1200]);
    for round in 0..50_000 {
        if random(5) < 3 {
            let long = round > 25_000 && random(4) == 0;
            let most = if long { 1100 } else { 120 };
            let packet: Vec<u8> = (0..random(most)).map(|at| (at + round) as u8).collect();
            let went = if random(2) == 0 {
                queue.push(&Packet::new(&packet, Note::default()))
            } else {
                let write = |room: &mut [u8]| {
                    room.copy_from_slice(&packet);
                    true
                };
                queue.push_with(packet.len(), write) == Some(true)
            };
            if went {
                list.push_back(packet);
            } else {
                refused += 1;
                let held: usize = list.iter().map(Vec::len).sum();
                // Short ones are refused only for want of a place, or of room
                // in one piece, of which at most two are lost.
                let good = packet.is_empty() || list.len() == 24 || held > 1000 - 2 * 120;
                assert!(good || round > 25_000, "{} bytes, {held} held", packet.len());
            }
        } else {
            let expected = list.pop_front();
            assert_eq!(queue.oldest(), expected.as_deref());
            let taken = queue.pop(&mut out).map(|taken| &out[..taken.len]);
            assert_eq!(taken, expected.as_deref());
        }
    }
    assert!(refused > 1000);
    queue.clear();
    assert_eq!(queue.oldest(), None);
    assert!(!queue.is_full(1000) && queue.is_full(1001));
}

#[test]
fn what_is_not_written_is_not_in_the_queue() {
    let mut queue = queue(100, 2);
    assert_eq!(queue.push_with(10, |_| false), Some(false));
    assert_eq!(queue.oldest(), None);
    assert_eq!(queue.push_with(101, |_| true), None);
    assert_eq!(queue.push_with(0, |_| true), None);
    assert!(queue.push(&Packet::new(b"one", Note::MADE)));
    assert!(queue.push(&Packet::new(b"two", Note::MADE)));
    assert!(!queue.push(&Packet::new(b"three", Note::MADE)), "no place for a third");
    let mut short = [0; 2];
    assert_eq!(queue.pop(&mut short), Some(Taken { len: 2, note: Note::MADE }));
    assert_eq!(&short, b"on");
}

#[test]
fn tags_go_on_and_come_off_with_the_note() {
    let mut plain = [2, 0, 0, 0, 0, 0xb, 2, 0, 0, 0, 0, 0xa, 0x08, 0x00].to_vec();
    plain.extend(b"payload");
    let headers =
        Headers { ip: 14, transport: 34, payload: 54, v6: false, protocol: Transport::Tcp };
    let work = Work { headers, cut: 1448 };
    let note = Note { checked: true, work: Some(work) };
    let mut queue = queue(200, 4);
    let bytes = tag(7);
    assert!(queue.push(&Packet::tagged(&plain, note, &bytes).unwrap()));
    let mut tagged = [0; 64];
    let taken = queue.pop(&mut tagged).unwrap();
    let tagged = &mut tagged[..taken.len];
    assert_eq!(tagged.len(), plain.len() + 4);
    assert_eq!(&tagged[12..18], [0x81, 0x00, 0x00, 0x07, 0x08, 0x00]);
    assert_eq!(vlan_of(tagged), Some(7));
    assert_eq!(taken.note.work.unwrap().headers.payload, 58);
    assert!(queue.push(&Packet::untagged(tagged, taken.note).unwrap()));
    let mut back = [0; 64];
    let taken = queue.pop(&mut back).unwrap();
    assert_eq!((&back[..taken.len], taken.note), (plain.as_slice(), note));
    // Too short to tag, or not tagged.
    assert!(Packet::tagged(&plain[..13], Note::MADE, &bytes).is_none());
    assert!(Packet::untagged(&plain, Note::MADE).is_none());
}
