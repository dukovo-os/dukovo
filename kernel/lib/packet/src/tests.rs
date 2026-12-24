// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::vec::Vec;

use super::*;

/// The sum as RFC 1071 has it, a word at a time.
fn plain_sum(bytes: &[u8]) -> u16 {
    let mut sum = 0u32;
    for pair in bytes.chunks(2) {
        sum += u32::from(u16::from_be_bytes([pair[0], pair.get(1).copied().unwrap_or(0)]));
    }
    while sum > 0xffff {
        sum = (sum >> 16) + (sum & 0xffff);
    }
    sum as u16
}

/// Bytes that look random, the same each time.
pub(crate) fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    let next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    core::iter::repeat_with(next).take(len).collect()
}

/// What a test packet is, but for its payload.
#[derive(Clone, Copy)]
pub(crate) struct Shape {
    pub(crate) ip: usize,
    pub(crate) v6: bool,
    pub(crate) protocol: Transport,
    /// Bytes of TCP options.
    pub(crate) options: usize,
    pub(crate) sequence: u32,
    pub(crate) flags: u8,
    /// The sender's.
    pub(crate) port: u16,
}

pub(crate) const TCP4: Shape = Shape {
    ip: 14,
    v6: false,
    protocol: Transport::Tcp,
    options: 12,
    sequence: 7,
    flags: 0x10,
    port: 0xc001,
};
pub(crate) const TCP6: Shape = Shape { v6: true, ..TCP4 };
pub(crate) const UDP4: Shape = Shape { protocol: Transport::Udp, options: 0, ..TCP4 };
const UDP6: Shape = Shape { v6: true, ..UDP4 };

impl Shape {
    /// A packet of this shape with `payload`, its checksums right.
    pub(crate) fn packet(self, payload: &[u8]) -> Vec<u8> {
        let transport = match self.protocol {
            Transport::Tcp => 20 + self.options,
            Transport::Udp => 8,
        };
        let segment = transport + payload.len();
        let mut packet = noise(self.ip, 5);
        if self.ip >= 14 {
            let kind: [u8; 2] = if self.v6 { [0x86, 0xdd] } else { [0x08, 0x00] };
            packet[self.ip - 2..].copy_from_slice(&kind);
        }
        if self.v6 {
            packet.extend([0x60, 0, 0, 0]);
            packet.extend((segment as u16).to_be_bytes());
            packet.extend([self.protocol.number(), 64]);
            packet.extend(noise(32, 9));
        } else {
            packet.extend([0x45, 0]);
            packet.extend((20 + segment as u16).to_be_bytes());
            packet.extend([0x12, 0xff, 0x40, 0, 64, self.protocol.number(), 0, 0]);
            packet.extend([192, 0, 2, 1, 198, 51, 100, 7]);
            let sum = !plain_sum(&packet[self.ip..]);
            packet[self.ip + 10..self.ip + 12].copy_from_slice(&sum.to_be_bytes());
        }
        let at = packet.len();
        packet.extend(self.port.to_be_bytes());
        packet.extend([0x01, 0xbb]);
        match self.protocol {
            Transport::Tcp => {
                packet.extend(self.sequence.to_be_bytes());
                packet.extend([1, 2, 3, 4, ((transport / 4) as u8) << 4, self.flags]);
                packet.extend([0x20, 0, 0, 0, 0, 0]);
                packet.extend(noise(self.options, 3));
            }
            Transport::Udp => {
                packet.extend((segment as u16).to_be_bytes());
                packet.extend([0, 0]);
            }
        }
        packet.extend(payload);
        let addresses =
            if self.v6 { self.ip + 8..self.ip + 40 } else { self.ip + 12..self.ip + 20 };
        let mut summed = packet[addresses].to_vec();
        summed.extend([0, 0, 0, self.protocol.number()]);
        summed.extend((segment as u32).to_be_bytes());
        summed.extend(&packet[at..]);
        let mut sum = !plain_sum(&summed);
        if self.protocol == Transport::Udp && sum == 0 {
            sum = 0xffff;
        }
        let field = at + self.protocol.sum_at();
        packet[field..field + 2].copy_from_slice(&sum.to_be_bytes());
        packet
    }
}

#[test]
fn the_sum_is_rfc_1071s() {
    // The example of RFC 1071, section 3.
    assert_eq!(sum::of(&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]), 0xddf2);
    for len in (0..200).chain([1447, 1448, 9000, 65_535]) {
        let bytes = noise(len, len as u32 + 1);
        assert_eq!(sum::of(&bytes), plain_sum(&bytes), "{len}");
    }
    let ones = std::vec![0xff; 65_536];
    assert_eq!(sum::of(&ones), 0xffff);
    let bytes = noise(3000, 77);
    let (a, b) = bytes.split_at(1448);
    assert_eq!(sum::join(sum::of(a), sum::of(b)), plain_sum(&bytes));
}

#[test]
fn sums_are_checked() {
    for shape in [TCP4, TCP6, UDP4, UDP6, Shape { ip: 0, ..TCP4 }, Shape { ip: 18, ..TCP6 }] {
        for len in [0, 1, 7, 1400] {
            let mut packet = shape.packet(&noise(len, 11));
            assert!(is_sound(&packet, shape.ip));
            // A short frame's padding is no part of it.
            packet.extend([0xaa; 9]);
            assert!(is_sound(&packet, shape.ip));
            packet.truncate(packet.len() - 9);
            let last = packet.len() - 1;
            packet[last] ^= 0x10;
            assert!(!is_sound(&packet, shape.ip), "{len}");
        }
    }
    // A UDP datagram may have none over IPv4, and must have one over IPv6.
    for (shape, sound) in [(UDP4, true), (UDP6, false)] {
        let mut packet = shape.packet(b"hello");
        let (headers, _) = Headers::find(&packet, shape.ip).unwrap();
        packet[headers.sum_at()..headers.sum_at() + 2].fill(0);
        assert_eq!(is_sound(&packet, shape.ip), sound);
    }
    // One ends where its own length says, whatever follows it in the packet,
    // and one longer than its packet was cut short.
    for shape in [UDP4, UDP6] {
        let mut packet = shape.packet(b"hello");
        packet.extend([0xaa; 9]);
        let field = shape.ip + if shape.v6 { 4 } else { 2 };
        let len = u16::from_be_bytes([packet[field], packet[field + 1]]) + 9;
        packet[field..field + 2].copy_from_slice(&len.to_be_bytes());
        assert!(is_sound(&packet, shape.ip));
        let (headers, _) = Headers::find(&packet, shape.ip).unwrap();
        packet[usize::from(headers.transport) + 5] = 200;
        assert!(!is_sound(&packet, shape.ip));
    }
    // A fragment has none that can be checked: the first, and a later one.
    for at in [(6, 0x20), (7, 0x01)] {
        let mut packet = TCP4.packet(b"part");
        packet[14 + at.0] |= at.1;
        assert!(!is_sound(&packet, 14));
    }
}

#[test]
fn headers_are_found_behind_ipv6s_extensions() {
    let packet = TCP6.packet(b"abc");
    let mut longer = packet[..14 + 40].to_vec();
    longer.extend([6, 1]);
    longer.extend([0; 14]);
    longer.extend(&packet[14 + 40..]);
    let len = (longer.len() - 14 - 40) as u16;
    longer[14 + 4..14 + 6].copy_from_slice(&len.to_be_bytes());
    longer[14 + 6] = 60;
    let (headers, end) = Headers::find(&longer, 14).unwrap();
    assert_eq!((headers.transport, headers.payload, end), (70, 102, longer.len()));
    assert!(is_sound(&longer, 14));
    // One that says it is longer than the packet leads nowhere.
    longer[14 + 41] = 200;
    assert_eq!(Headers::find(&longer, 14), None);
}

#[test]
fn a_packet_that_lies_about_its_length_has_no_headers() {
    for shape in [TCP4, TCP6, UDP4, UDP6] {
        let packet = shape.packet(b"payload");
        for len in 0..packet.len() {
            assert_eq!(Headers::find(&packet[..len], 14), None, "{len}");
            assert!(is_sound(&packet[..len], 14));
        }
    }
    let mut packet = TCP4.packet(b"payload");
    // An IPv4 header, then a TCP one, shorter than any is.
    packet[14] = 0x44;
    assert_eq!(Headers::find(&packet, 14), None);
    packet[14] = 0x45;
    packet[14 + 32] = 0x40;
    assert_eq!(Headers::find(&packet, 14), None);
    assert_eq!(Headers::find(&packet, packet.len()), None);
    assert_eq!(Headers::find(&packet, usize::MAX), None);
}

/// Every frame `packet` is cut into.
pub(crate) fn cut(packet: &[u8], work: Work, finish: bool) -> Vec<Vec<u8>> {
    let mut cutter = Cutter::new(packet, work).unwrap();
    let mut out = [0; 2048];
    let mut frames = Vec::new();
    while let Some(len) = cutter.next(packet, &mut out, finish) {
        frames.push(out[..len].to_vec());
    }
    assert_eq!(frames.len(), work.frames(packet));
    if !finish {
        for frame in &mut frames {
            cutter.frame_work().finish(frame);
        }
    }
    frames
}

#[test]
fn a_packet_is_cut_into_frames_and_merged_again() {
    for shape in [TCP4, TCP6, Shape { ip: 18, options: 0, ..TCP6 }, Shape { ip: 0, ..TCP4 }] {
        for len in [1449, 2896, 2897, 60_000] {
            let shape = Shape { sequence: u32::MAX - 2000, flags: 0x18, ..shape };
            let data = noise(len, 21);
            let whole = shape.packet(&data);
            let mut packet = whole.clone();
            let work = Work::of(&packet, shape.ip, 1448).unwrap();
            let field = work.headers.sum_at();
            packet[field..field + 2].fill(0);
            let frames = cut(&packet, work, true);
            assert_eq!(frames, cut(&packet, work, false), "the card's sums are the same");
            let mut sent: Vec<u8> = Vec::new();
            for (number, frame) in frames.iter().enumerate() {
                assert!(is_sound(frame, shape.ip));
                if !shape.v6 {
                    assert_eq!(plain_sum(&frame[shape.ip..shape.ip + 20]), 0xffff);
                }
                let (headers, end) = Headers::find(frame, shape.ip).unwrap();
                assert_eq!(end, frame.len());
                let push = frame[usize::from(headers.transport) + 13] & 0x08 != 0;
                assert_eq!(push, number + 1 == frames.len());
                sent.extend(&frame[usize::from(headers.payload)..]);
            }
            assert_eq!(sent, data);

            let mut buffer = std::vec![0u8; 65_535 + 18];
            buffer[..frames[0].len()].copy_from_slice(&frames[0]);
            let mut merge = Merge::new(&frames[0], shape.ip).unwrap();
            for frame in &frames[1..] {
                let next = Merge::new(frame, shape.ip).unwrap();
                assert!(merge.is_of(&buffer, next.headers(), frame));
                assert!(merge.join(&mut buffer, &next, frame));
            }
            assert!(merge.is_full(), "the last frame says the data ends");
            let (len, again) = merge.end(&mut buffer);
            assert_eq!(again, Some(work));
            assert_eq!(work.frames(&buffer[..len]), frames.len());
            work.finish(&mut buffer[..len]);
            assert_eq!(buffer[..len], whole);
        }
    }
}

#[test]
fn flags_that_belong_to_one_frame_stay_with_it() {
    let shape = Shape { flags: 0x80 | 0x10 | 0x08 | 0x01, ..TCP4 };
    let packet = shape.packet(&noise(3000, 2));
    let work = Work::of(&packet, 14, 1000).unwrap();
    let flags: Vec<u8> = cut(&packet, work, true).iter().map(|f| f[14 + 20 + 13]).collect();
    assert_eq!(flags, [0x90, 0x10, 0x19]);
}

#[test]
fn only_what_follows_is_merged() {
    let data = noise(4000, 31);
    let frame = |at: usize, len: usize, shape: Shape| {
        Shape { sequence: 100 + at as u32, ..shape }.packet(&data[at..at + len])
    };
    let first = frame(0, 1000, TCP4);
    let joins = |next: &[u8]| {
        let mut buffer = [0; 4096];
        buffer[..first.len()].copy_from_slice(&first);
        let mut merge = Merge::new(&first, 14).unwrap();
        let other = Merge::new(next, 14).unwrap();
        let before = buffer;
        let joined = merge.join(&mut buffer, &other, next);
        assert!(joined || buffer == before);
        (joined, merge.is_full())
    };
    assert_eq!(joins(&frame(1000, 1000, TCP4)), (true, false));
    // A shorter one is the last, and so is one that ends the data.
    assert_eq!(joins(&frame(1000, 900, TCP4)), (true, true));
    assert_eq!(joins(&frame(1000, 1000, Shape { flags: 0x18, ..TCP4 })), (true, true));
    // A longer one, one of before or after, or from another connection.
    assert_eq!(joins(&frame(1000, 1001, TCP4)), (false, false));
    assert_eq!(joins(&frame(0, 1000, TCP4)), (false, false));
    assert_eq!(joins(&frame(2000, 1000, TCP4)), (false, false));
    assert_eq!(joins(&frame(1000, 1000, TCP6)), (false, false));
    // One that differs in the byte at `at`, its IPv4 checksum right.
    let differs = |at: usize| {
        let mut next = frame(1000, 1000, TCP4);
        next[at] ^= 1;
        next[14 + 10..14 + 12].fill(0);
        let sum = !plain_sum(&next[14..14 + 20]);
        next[14 + 10..14 + 12].copy_from_slice(&sum.to_be_bytes());
        next
    };
    // Another window, acknowledgment, option, time to live or service.
    for at in [14 + 1, 14 + 8, 14 + 15, 14 + 20 + 1, 14 + 20 + 11, 14 + 20 + 15, 14 + 20 + 25] {
        assert!(!joins(&differs(at)).0, "{at}");
    }
    // Its own identification and TCP checksum are its own.
    for at in [14 + 5, 14 + 20 + 17] {
        assert!(joins(&differs(at)).0, "{at}");
    }
    // A joined packet would hide that a frame's IPv4 checksum was wrong.
    let mut wrong = frame(1000, 1000, TCP4);
    wrong[14 + 11] ^= 1;
    assert!(Merge::new(&wrong, 14).is_none());
}

#[test]
fn a_frame_that_says_something_of_itself_is_left_alone() {
    let data = noise(500, 1);
    for flags in [0x02, 0x12, 0x11, 0x14, 0x30, 0x50, 0x90, 0x00] {
        assert!(Merge::new(&Shape { flags, ..TCP4 }.packet(&data), 14).is_none(), "{flags:x}");
    }
    assert!(Merge::new(&TCP4.packet(&[]), 14).is_none(), "an acknowledgment");
    assert!(Merge::new(&UDP4.packet(&data), 14).is_none());
}

#[test]
fn a_merge_stops_at_the_longest_packet_and_at_the_buffers_end() {
    let data = noise(1448, 4);
    let mut buffer = std::vec![0u8; 80_000];
    let first = TCP4.packet(&data);
    for room in [70_000, 9000] {
        buffer[..first.len()].copy_from_slice(&first);
        let mut merge = Merge::new(&first, 14).unwrap();
        let mut sequence = TCP4.sequence;
        loop {
            sequence += 1448;
            let frame = Shape { sequence, ..TCP4 }.packet(&data);
            let next = Merge::new(&frame, 14).unwrap();
            if !merge.join(&mut buffer[..room], &next, &frame) {
                break;
            }
        }
        let most = room.min(14 + IP_MOST);
        assert!(merge.len() <= most && merge.len() + 1448 > most);
        let (len, _) = merge.end(&mut buffer);
        let (_, end) = Headers::find(&buffer, 14).unwrap();
        assert_eq!(end, len);
    }
}

#[test]
fn work_moves_with_a_vlans_tag() {
    let packet = TCP4.packet(&noise(3000, 8));
    let work = Work::of(&packet, 14, 1448).unwrap();
    let tagged = work.moved(4).unwrap();
    assert_eq!((tagged.headers.ip, tagged.headers.payload, tagged.cut), (18, 70, 1448));
    assert_eq!(tagged.moved(-4), Some(work));
    assert_eq!(work.moved(-15), None);
    assert_eq!(work.moved(120), None);
}

#[test]
fn a_datagrams_sum_is_finished() {
    // A sum of zero is sent as all ones: look for a payload with one.
    let mut zero = 0;
    for number in 0..70_000u32 {
        let whole = UDP4.packet(&number.to_be_bytes());
        let mut packet = whole.clone();
        let work = Work::of(&packet, 14, 0).unwrap();
        let at = work.headers.sum_at();
        zero += usize::from(whole[at..at + 2] == [0xff, 0xff]);
        packet[at..at + 2].fill(0x55);
        work.finish(&mut packet);
        assert_eq!(packet, whole);
    }
    assert!(zero > 0);
}

#[test]
fn whatever_comes_from_a_wire_is_taken_or_refused() {
    let mut state = 0x2545_f491u32;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % below
    };
    let shapes = [TCP4, TCP6, UDP4, UDP6, Shape { ip: 0, ..TCP4 }, Shape { ip: 18, ..TCP6 }];
    let mut buffer = std::vec![0; 4096];
    let mut out = [0; 2048];
    for round in 0..60_000 {
        let shape = shapes[round % shapes.len()];
        let mut frame = shape.packet(&noise(random(300), round as u32));
        // A few bytes of the headers changed, and sometimes the end cut off.
        for _ in 0..random(4) {
            let at = random(frame.len().min(shape.ip + 80));
            frame[at] = random(256) as u8;
        }
        if random(4) == 0 {
            frame.truncate(random(frame.len()));
        }
        is_sound(&frame, shape.ip);
        if let Some(work) = Work::of(&frame, shape.ip, random(400) as u16) {
            work.finish(&mut frame);
            if let Some(mut cutter) = Cutter::new(&frame, work) {
                let mut frames = 0;
                while cutter.next(&frame, &mut out, round % 2 == 0).is_some() {
                    frames += 1;
                }
                assert!(cutter.is_done(&frame));
                assert_eq!(frames, work.frames(&frame));
            }
        }
        let Some(mut merge) = Merge::new(&frame, shape.ip) else { continue };
        buffer[..frame.len()].copy_from_slice(&frame);
        if let Some(other) = Merge::new(&frame, shape.ip) {
            merge.join(&mut buffer, &other, &frame);
        }
        let (len, _) = merge.end(&mut buffer);
        assert!(len <= buffer.len());
    }
}
