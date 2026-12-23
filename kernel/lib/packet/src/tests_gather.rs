// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::boxed::Box;
use std::collections::VecDeque;
use std::vec::Vec;

use super::tests::{Shape, TCP4, TCP6, UDP4, cut, noise};
use super::*;

/// The longest frame of the tests.
const LONGEST: usize = 1518;
/// The payload of a full frame.
const FULL: usize = 1448;

const CAME: Note = Note { checked: true, work: None };

fn buffer() -> &'static mut [u8] {
    Box::leak(std::vec![0; LARGE].into_boxed_slice())
}

fn gather(batches: usize) -> Gather<Box<Batch>> {
    let mut gather = Gather::new();
    for _ in 0..batches {
        assert!(gather.give(Box::new(Batch::new(buffer()))).is_ok());
    }
    gather
}

/// Puts `frame` as a card does: false if there is no room for it.
fn put(gather: &mut Gather<Box<Batch>>, frame: &[u8], note: Note) -> bool {
    let Some(room) = gather.room(LONGEST) else { return false };
    room[..frame.len()].copy_from_slice(frame);
    gather.put(Taken { len: frame.len(), note });
    true
}

/// The packets of the batches that are ready, each batch given back.
fn read(gather: &mut Gather<Box<Batch>>) -> Vec<(Vec<u8>, Note)> {
    let mut into = buffer();
    let mut packets = Vec::new();
    while let Some(mut batch) = gather.next_ready() {
        while let Some(taken) = batch.take(&mut into) {
            packets.push((into[..taken.len].to_vec(), taken.note));
        }
        assert!(gather.give(batch).is_ok());
    }
    packets
}

/// The frames `packet` was made of, IPv4's identification and checksum
/// taken out: a packet that is cut has its own.
fn frames(packet: &[u8], note: Note) -> Vec<Vec<u8>> {
    let mut frames = match note.work {
        Some(work) => cut(packet, work, true),
        None => std::vec![packet.to_vec()],
    };
    for frame in &mut frames {
        let ip = ip_at(frame).unwrap();
        if frame[ip] >> 4 == 4 {
            frame[ip + 4..ip + 6].fill(0);
            frame[ip + 10..ip + 12].fill(0);
        }
    }
    frames
}

#[test]
fn a_fifo_gives_back_in_order() {
    let mut fifo: Fifo<u32, 3> = Fifo::new();
    assert_eq!(fifo.pop(), None);
    for round in 0..5 {
        for number in 0..3 {
            assert_eq!(fifo.push(round * 10 + number), Ok(()));
        }
        assert_eq!(fifo.push(99), Err(99));
        assert_eq!(fifo.len(), 3);
        assert_eq!(fifo.pop(), Some(round * 10));
        assert_eq!(fifo.push(round * 10 + 3), Ok(()));
        for number in 1..4 {
            assert_eq!(fifo.pop(), Some(round * 10 + number));
        }
        assert!(fifo.is_empty());
    }
}

#[test]
fn a_connections_frames_become_one_packet() {
    let mut gather = gather(4);
    let mut shape = TCP4;
    for _ in 0..40 {
        assert!(put(&mut gather, &shape.packet(&noise(FULL, 4)), CAME));
        shape.sequence += FULL as u32;
    }
    gather.finish();
    let mut batch = gather.next_ready().unwrap();
    assert!(gather.next_ready().is_none(), "nothing is handed over for the first frame");
    let mut into = buffer();
    let was = into.as_ptr();
    let taken = batch.take(&mut into).unwrap();
    assert_ne!(into.as_ptr(), was, "it is not copied");
    assert_eq!(taken.len, 14 + 20 + 32 + 40 * FULL);
    assert!(taken.note.checked && taken.note.work.is_some());
    assert!(batch.take(&mut into).is_none());
}

#[test]
fn connections_that_come_mixed_are_joined_side_by_side() {
    let mut gather = gather(BATCHES);
    let mut shapes: Vec<Shape> = (0..8).map(|port| Shape { port, ..TCP6 }).collect();
    for _ in 0..8 {
        for shape in &mut shapes {
            assert!(put(&mut gather, &shape.packet(&noise(FULL, 4)), CAME));
            shape.sequence += FULL as u32;
        }
    }
    gather.finish();
    assert_eq!(read(&mut gather).len(), 8);
}

#[test]
fn small_packets_share_a_batch() {
    let mut gather = gather(3);
    let data: Vec<Vec<u8>> = (1..=48).map(|len| UDP4.packet(&noise(len, 3))).collect();
    for frame in &data {
        assert!(put(&mut gather, frame, CAME));
    }
    gather.finish();
    let mut batch = gather.next_ready().unwrap();
    assert!(gather.next_ready().is_none());
    let mut into = buffer();
    for packet in &data {
        assert_eq!(batch.take(&mut into), Some(Taken { len: packet.len(), note: CAME }));
        assert_eq!(into[..packet.len()], *packet);
    }
    assert_eq!(batch.take(&mut into), None);
}

#[test]
fn what_a_card_did_not_check_is_checked() {
    let mut gather = gather(3);
    let unchecked = Note { checked: false, work: None };
    let good = TCP4.packet(&noise(FULL, 4));
    let next = Shape { sequence: TCP4.sequence + FULL as u32, ..TCP4 };
    let mut damaged = next.packet(&noise(FULL, 5));
    damaged[200] ^= 1;
    assert!(put(&mut gather, &good, unchecked));
    assert!(put(&mut gather, &damaged, unchecked));
    assert!(put(&mut gather, &next.packet(&noise(FULL, 5)), unchecked));
    gather.finish();
    let packets = read(&mut gather);
    let checked: Vec<(bool, bool)> =
        packets.iter().map(|(_, note)| (note.checked, note.work.is_some())).collect();
    assert_eq!(checked, [(false, false), (true, true)]);
    assert_eq!(packets[0].0, damaged);
}

#[test]
fn a_packet_that_came_whole_is_handed_on_as_it_is() {
    let mut gather = gather(3);
    let packet = TCP4.packet(&noise(20_000, 4));
    let note = Note { checked: true, work: Work::of(&packet, 14, FULL as u16) };
    assert!(note.work.is_some());
    let room = gather.room(LARGE).unwrap();
    room[..packet.len()].copy_from_slice(&packet);
    gather.put(Taken { len: packet.len(), note });
    gather.finish();
    assert_eq!(read(&mut gather), [(packet, note)]);
}

#[test]
fn it_waits_when_it_has_no_batches() {
    let mut gather = gather(3);
    let mut shape = TCP4;
    let mut held = Vec::new();
    let mut count = 0;
    while put(&mut gather, &shape.packet(&noise(FULL, 4)), CAME) {
        shape.sequence += FULL as u32;
        count += 1;
        gather.finish();
        held.extend(gather.next_ready());
    }
    assert_eq!((count, held.len()), (2, 2), "one is kept for what a frame may need");
    assert!(gather.give(held.pop().unwrap()).is_ok());
    assert!(put(&mut gather, &shape.packet(&noise(FULL, 4)), CAME));
}

/// Frames of any kind from many connections, in rounds of any length, with
/// batches that come back late: each connection's come out as they came in,
/// in the same order, and none is lost.
#[test]
fn what_comes_out_is_what_came_in() {
    for seed in 1..60 {
        let mut state = seed;
        let mut random = |below: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % below
        };
        let connections = 1 + random(14);
        let mut shapes: Vec<Shape> = (0..connections)
            .map(|port| {
                let kinds = [TCP4, TCP6, UDP4, TCP4, Shape { ip: 18, ..TCP6 }];
                let shape = kinds[random(5) as usize];
                Shape { port: port as u16, sequence: random(u32::MAX), ..shape }
            })
            .collect();
        let mut gather = gather(3 + random(14) as usize);
        let mut sent: Vec<Vec<Vec<u8>>> = std::vec![Vec::new(); shapes.len()];
        let mut came = sent.clone();
        let mut held = VecDeque::new();
        let mut into = buffer();
        let (mut packets, mut count) = (0, 0);
        for _ in 0..40 {
            for _ in 0..random(100) {
                let which = random(connections) as usize;
                let shape = &mut shapes[which];
                let len = if random(6) == 0 { random(FULL as u32) } else { FULL as u32 };
                if random(30) == 0 {
                    shape.sequence = shape.sequence.wrapping_sub(random(5000));
                }
                shape.flags = [0x10, 0x10, 0x10, 0x10, 0x10, 0x18, 0x11, 0x50][random(8) as usize];
                let mut frame = shape.packet(&noise(len as usize, random(u32::MAX)));
                if shape.ip == 18 {
                    frame[12..14].copy_from_slice(&[0x81, 0x00]);
                }
                if !put(&mut gather, &frame, Note { checked: random(2) == 0, work: None }) {
                    break;
                }
                shape.sequence = shape.sequence.wrapping_add(len);
                sent[which].extend(frames(&frame, CAME));
                count += 1;
            }
            gather.finish();
            while let Some(batch) = gather.next_ready() {
                held.push_back(batch);
            }
            for _ in 0..random(20) {
                let Some(mut batch) = held.pop_front() else { break };
                while let Some(taken) = batch.take(&mut into) {
                    let packet = &into[..taken.len];
                    let ip = ip_at(packet).unwrap();
                    let (headers, _) = Headers::find(packet, ip).unwrap();
                    let port = usize::from(packet[usize::from(headers.transport) + 1]);
                    assert!(taken.note.checked);
                    came[port].extend(frames(packet, taken.note));
                    packets += 1;
                }
                assert!(gather.give(batch).is_ok());
            }
        }
        for mut batch in held {
            while let Some(taken) = batch.take(&mut into) {
                let packet = &into[..taken.len];
                let (headers, _) = Headers::find(packet, ip_at(packet).unwrap()).unwrap();
                let port = usize::from(packet[usize::from(headers.transport) + 1]);
                came[port].extend(frames(packet, taken.note));
                packets += 1;
            }
        }
        assert!(sent == came, "seed {seed}");
        assert!(packets <= count);
    }
}
