// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host tests of the rings and the line discipline.

use proptest::prelude::*;
use radix_abi::signal::{SIGINT, SIGTSTP};
use radix_abi::terminal::{ECHO, ICANON, ISIG, VEOF, VERASE, VLNEXT, VMIN, VTIME};

use crate::line::cflag::{BOTHER, CREAD, IBSHIFT};
use crate::line::{B9600, B115200, Line};
use crate::{
    COLUMN_MAX, LINUX_TERMIOS_SIZE, LINUX_TERMIOS2_SIZE, Ldisc, Received, Ring, Settings,
    TERMIOS_SIZE, termios_size,
};

/// Types `bytes`, collecting the echo and the signals.
fn typed(ldisc: &mut Ldisc<[u8; 64]>, bytes: &[u8]) -> (Vec<u8>, Vec<u32>) {
    let mut echo = Vec::new();
    let mut signals = Vec::new();
    for &byte in bytes {
        if let Received::Signal(signal) =
            ldisc.receive(byte, &mut |out| echo.extend_from_slice(out))
        {
            signals.push(signal);
        }
    }
    (echo, signals)
}

/// The settings with ICANON off, VMIN and VTIME as given.
fn raw(ldisc: &Ldisc<[u8; 64]>, min: u8, time: u8) -> Settings {
    let mut raw = ldisc.settings;
    raw.lflag &= !(ICANON | ECHO);
    raw.cc[VMIN as usize] = min;
    raw.cc[VTIME as usize] = time;
    raw
}

fn read_all(ldisc: &mut Ldisc<[u8; 64]>) -> Vec<u8> {
    let mut out = Vec::new();
    ldisc
        .read_with::<()>(1024, &mut |run| {
            out.extend_from_slice(run);
            Ok(())
        })
        .unwrap();
    out
}

#[test]
fn rings_wrap_and_keep_order() {
    let mut ring = Ring::new([0u8; 8]);
    assert_eq!(ring.push(b"abcdef"), 6);
    let mut out = [0u8; 4];
    assert_eq!(ring.pop(&mut out), 4);
    assert_eq!(&out, b"abcd");
    assert_eq!(ring.push(b"ghijklmn"), 6, "only what fits");
    let mut rest = [0u8; 16];
    assert_eq!(ring.pop(&mut rest), 8);
    assert_eq!(&rest[..8], b"efghijkl");
    assert!(ring.is_empty());
    // A failing sink leaves its run in the ring.
    ring.push(b"xy");
    assert_eq!(ring.read_with(2, &mut |_| Err::<(), _>(7)), Err(7));
    assert_eq!(ring.len(), 2);
    assert_eq!(ring.pop_back(), Some(b'y'));
}

#[test]
fn bytes_skipped_and_unwritten_leave_the_rest_in_order() {
    let mut ring = Ring::new([0u8; 8]);
    ring.push(b"abcdef");
    assert_eq!(ring.skip(4), 4);
    // "efghij" lies in two pieces, and the last write is taken back.
    assert_eq!(ring.push(b"ghij"), 4);
    assert_eq!(ring.unwrite(3), 3);
    assert_eq!(ring.len(), 3);
    assert_eq!(ring.push(b"xyz"), 3);
    assert_eq!(ring.skip(1), 1);
    let mut out = [0u8; 8];
    assert_eq!(ring.pop(&mut out), 5);
    assert_eq!(&out[..5], b"fgxyz");
    // Neither goes past what the ring holds.
    ring.push(b"ab");
    assert_eq!(ring.skip(5), 2);
    assert!(ring.is_empty());
    assert_eq!(ring.unwrite(1), 0);
    assert_eq!(ring.push(b"12345678"), 8, "an empty ring starts over");
}

#[test]
fn a_peek_shows_both_pieces_and_takes_nothing() {
    let mut ring = Ring::new([0u8; 8]);
    ring.push(b"abcdef");
    let mut out = [0u8; 5];
    assert_eq!(ring.pop(&mut out), 5);
    // "fghij" lies in two pieces: "fgh" at the end, "ij" at the start.
    assert_eq!(ring.push(b"ghij"), 4);
    let mut seen = Vec::new();
    let mut runs = 0;
    let peeked = ring.peek_with::<()>(16, &mut |run| {
        seen.extend_from_slice(run);
        runs += 1;
        Ok(())
    });
    assert_eq!((peeked, runs), (Ok(5), 2));
    assert_eq!(seen, b"fghij");
    assert_eq!(ring.len(), 5, "nothing taken");
    seen.clear();
    let peeked = ring.peek_with::<()>(4, &mut |run| {
        seen.extend_from_slice(run);
        Ok(())
    });
    assert_eq!(peeked, Ok(4));
    assert_eq!(seen, b"fghi");
    // A sink that fails on the second piece gets the first counted.
    let mut calls = 0;
    let failing = ring.peek_with(16, &mut |_| {
        calls += 1;
        if calls == 2 { Err(1) } else { Ok(()) }
    });
    assert_eq!(failing, Ok(3));
    assert_eq!(ring.peek_with(16, &mut |_| Err::<(), _>(2)), Err(2));
    let mut rest = [0u8; 8];
    assert_eq!(ring.pop(&mut rest), 5);
    assert_eq!(&rest[..5], b"fghij");
    assert_eq!(Ring::new([0u8; 0]).peek_with::<()>(4, &mut |_| Ok(())), Ok(0));
}

#[test]
fn canonical_input_is_edited_a_line_at_a_time() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    let (echo, _) = typed(&mut ldisc, b"helo\x7flo wrold\x17world\r");
    assert_eq!(read_all(&mut ldisc), b"hello world\n");
    // Erasing echoes backspace, space, backspace; CR became NL, echoed as
    // CR NL.
    assert!(echo.ends_with(b"world\r\n"));
    assert!(echo.windows(3).any(|w| w == b"\x08 \x08"));
    // Nothing until the line is complete.
    typed(&mut ldisc, b"abc");
    assert!(!ldisc.ready());
    assert_eq!(ldisc.readable(), None);
    // Ctrl-U kills it; Ctrl-D ends a line without a NL, and on an empty
    // line reads as the end of the file.
    typed(&mut ldisc, b"\x15xyz\x04\x04");
    assert_eq!(read_all(&mut ldisc), b"xyz");
    assert!(ldisc.ready());
    assert_eq!(read_all(&mut ldisc), b"");
    assert!(!ldisc.ready());
}

#[test]
fn a_read_takes_one_line_and_a_short_read_leaves_the_rest() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    typed(&mut ldisc, b"one\ntwo\n");
    let mut out = Vec::new();
    ldisc
        .read_with::<()>(2, &mut |run| {
            out.extend_from_slice(run);
            Ok(())
        })
        .unwrap();
    assert_eq!(out, b"on");
    assert_eq!(read_all(&mut ldisc), b"e\n");
    assert_eq!(read_all(&mut ldisc), b"two\n");
    assert_eq!(ldisc.pending(), 0);
}

#[test]
fn signal_characters_send_signals_and_drop_input() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    let (echo, signals) = typed(&mut ldisc, b"partial\x03");
    assert_eq!(signals, [SIGINT]);
    assert!(echo.ends_with(b"^C"));
    typed(&mut ldisc, b"\n");
    assert_eq!(read_all(&mut ldisc), b"\n", "the partial line went");
    let (_, signals) = typed(&mut ldisc, b"\x1a");
    assert_eq!(signals, [SIGTSTP]);
    // Without ISIG they are plain bytes.
    let mut raw = ldisc.settings;
    raw.lflag &= !(ISIG | ICANON | ECHO);
    ldisc.set(raw);
    let (echo, signals) = typed(&mut ldisc, b"\x03q");
    assert!(signals.is_empty() && echo.is_empty());
    assert_eq!(read_all(&mut ldisc), b"\x03q");
}

#[test]
fn non_canonical_reads_wait_for_vmin() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    let mut raw = ldisc.settings;
    raw.lflag &= !ICANON;
    raw.cc[VMIN as usize] = 3;
    ldisc.set(raw);
    typed(&mut ldisc, b"ab");
    assert!(!ldisc.ready());
    typed(&mut ldisc, b"c");
    assert!(ldisc.ready());
    assert_eq!(read_all(&mut ldisc), b"abc");
}

#[test]
fn poll_wants_vmin_bytes_only_without_vtime() {
    // As Linux's input_available_p: with VTIME a read returns at its
    // timer, so a byte makes the terminal readable.
    let mut ldisc = Ldisc::new([0u8; 64]);
    ldisc.set(raw(&ldisc, 3, 5));
    typed(&mut ldisc, b"a");
    assert!(ldisc.ready());
    ldisc.set(raw(&ldisc, 3, 0));
    assert!(!ldisc.ready());
    ldisc.set(raw(&ldisc, 0, 0));
    assert!(ldisc.ready());
}

#[test]
fn raw_input_past_its_room_waits_for_a_reader() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    ldisc.set(raw(&ldisc, 1, 0));
    for i in 0..64u8 {
        assert_eq!(ldisc.receive(b'a' + i % 26, &mut |_| {}), Received::Taken);
    }
    assert!(!ldisc.has_room());
    assert_eq!(ldisc.receive(b'z', &mut |_| {}), Received::Full);
    assert_eq!(ldisc.pending(), 64);
    let mut first = [0u8; 4];
    let mut at = 0;
    ldisc
        .read_with::<()>(4, &mut |run| {
            first[at..at + run.len()].copy_from_slice(run);
            at += run.len();
            Ok(())
        })
        .unwrap();
    assert_eq!(&first, b"abcd");
    assert!(ldisc.has_room());
    assert_eq!(ldisc.receive(b'z', &mut |_| {}), Received::Taken);
    assert_eq!(ldisc.pending(), 61);
}

#[test]
fn canonical_input_past_its_room_waits_only_behind_a_line() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    // A line of 62 and its end fill the input: the next waits for it to
    // be read, but ^C needs no room.
    typed(&mut ldisc, &[b'x'; 62]);
    typed(&mut ldisc, b"\n");
    assert!(!ldisc.has_room());
    assert_eq!(ldisc.receive(b'y', &mut |_| {}), Received::Full);
    assert_eq!(ldisc.receive(0x03, &mut |_| {}), Received::Signal(SIGINT));
    // The interrupt flushed the input: there is room again.
    assert!(ldisc.has_room() && ldisc.pending() == 0);
    // A line being edited that fills the input, with nothing to read
    // before it, drops what is typed past it: nothing could make room.
    typed(&mut ldisc, &[b'x'; 63]);
    assert!(ldisc.has_room());
    assert_eq!(ldisc.receive(b'y', &mut |_| {}), Received::Dropped);
    assert_eq!(ldisc.receive(b'\n', &mut |_| {}), Received::Taken);
    assert_eq!(read_all(&mut ldisc).len(), 64);
}

#[test]
fn entering_canonical_mode_makes_typeahead_a_line() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    let canonical = ldisc.settings;
    ldisc.set(raw(&ldisc, 1, 0));
    typed(&mut ldisc, b"ls");
    ldisc.set(canonical);
    assert!(ldisc.ready());
    assert_eq!(read_all(&mut ldisc), b"ls");
    // A pending LNEXT is forgotten across the change.
    typed(&mut ldisc, &[canonical.cc[VLNEXT as usize]]);
    ldisc.set(raw(&ldisc, 1, 0));
    ldisc.set(canonical);
    let (_, signals) = typed(&mut ldisc, b"\x03");
    assert_eq!(signals, [SIGINT]);
}

#[test]
fn output_turns_nl_into_cr_nl_within_its_room() {
    let mut ldisc = Ldisc::new([0u8; 64]);
    let mut out = Vec::new();
    assert_eq!(ldisc.output(b"a\nb", 10, &mut |run| out.extend_from_slice(run)), 3);
    assert_eq!(out, b"a\r\nb");
    out.clear();
    // Room for "a" and not for CR NL: the NL waits.
    assert_eq!(ldisc.output(b"a\nb", 2, &mut |run| out.extend_from_slice(run)), 1);
    assert_eq!(out, b"a");
}

#[test]
fn settings_round_trip_through_struct_termios() {
    let settings = Settings::new();
    let bytes = settings.to_bytes();
    assert_eq!(bytes.len(), TERMIOS_SIZE);
    assert_eq!(TERMIOS_SIZE, 60);
    assert_eq!(Settings::from_bytes(&bytes), settings);
}

#[test]
fn a_buffer_takes_the_whole_record_or_linux_s_kernel_one() {
    assert_eq!(LINUX_TERMIOS_SIZE, 36);
    assert_eq!(termios_size(0), None);
    assert_eq!(termios_size(35), None);
    assert_eq!(termios_size(36), Some(LINUX_TERMIOS_SIZE));
    assert_eq!(termios_size(59), Some(LINUX_TERMIOS_SIZE));
    assert_eq!(termios_size(60), Some(TERMIOS_SIZE));
    assert_eq!(termios_size(u64::MAX), Some(TERMIOS_SIZE));
}

#[test]
fn linux_s_kernel_record_keeps_the_last_special_characters_and_takes_the_speed_from_cflag() {
    let mut old = Settings::new();
    old.cc[20] = 7;
    old.cc[31] = 9;
    let mut new = old;
    new.lflag &= !(ICANON | ECHO);
    new.cc[VMIN as usize] = 0;
    new.cc[20] = 1;
    new.ispeed = 0;
    // B9600, with CS8 | CREAD.
    new.cflag = 0o60 | 0o200 | 0o15;
    let short = &new.to_bytes()[..LINUX_TERMIOS_SIZE];
    let taken = old.with(short);
    assert_eq!(taken.lflag, new.lflag);
    assert_eq!(taken.cflag, new.cflag);
    assert_eq!(taken.cc[VMIN as usize], 0);
    assert_eq!(taken.cc[20], 7);
    assert_eq!(taken.cc[31], 9);
    assert_eq!((taken.ispeed, taken.ospeed), (0o15, 0o15));
    // The whole record is taken as it is.
    assert_eq!(old.with(&new.to_bytes()), new);
}

/// `CS8 | CREAD`, the control flags of a line without its speeds.
const CS8_CREAD: u32 = 0o60 | CREAD;

/// The speeds at the end of a `struct termios2`, the input's first.
fn linux_speeds(bytes: &[u8; LINUX_TERMIOS2_SIZE]) -> (u32, u32) {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    (word(36), word(40))
}

#[test]
fn linux_s_longer_record_is_its_shorter_one_and_the_speeds_in_bits_per_second() {
    assert_eq!(LINUX_TERMIOS2_SIZE, 44);
    let settings = Settings::new();
    let bytes = settings.to_linux();
    assert_eq!(bytes[..LINUX_TERMIOS_SIZE], settings.to_bytes()[..LINUX_TERMIOS_SIZE]);
    assert_eq!(linux_speeds(&bytes), (38400, 38400));
    assert_eq!(settings.with_linux(&bytes), settings);
}

#[test]
fn linux_s_longer_record_gives_the_speed_cflag_names_and_keeps_the_last_special_characters() {
    let mut old = Settings::new();
    old.cc[20] = 7;
    let mut given = old;
    given.cflag = CS8_CREAD | B115200;
    given.cc[VMIN as usize] = 5;
    given.cc[20] = 1;
    let mut bytes = given.to_linux();
    // What the record says beside a code does not count.
    bytes[36..].fill(0xff);
    let taken = old.with_linux(&bytes);
    assert_eq!(taken.cflag, given.cflag);
    assert_eq!(taken.cc[VMIN as usize], 5);
    assert_eq!(taken.cc[20], 7);
    assert_eq!((taken.ispeed, taken.ospeed), (B115200, B115200));
    assert_eq!(linux_speeds(&taken.to_linux()), (115_200, 115_200));
}

#[test]
fn a_speed_without_a_code_is_kept_through_both_of_linux_s_records() {
    let old = Settings::new();
    let mut bytes = old.to_linux();
    bytes[8..12].copy_from_slice(&(CS8_CREAD | BOTHER).to_le_bytes());
    bytes[36..40].copy_from_slice(&1u32.to_le_bytes());
    bytes[40..].copy_from_slice(&250_000u32.to_le_bytes());
    let taken = old.with_linux(&bytes);
    // No code for the input is the output's speed.
    assert_eq!((taken.ispeed, taken.ospeed), (250_000, 250_000));
    assert_eq!(Line::from_cflag(taken.cflag, taken.ospeed).rate, 250_000);
    // A program that knows the shorter record alone reads it, changes a
    // flag and sets it again.
    let mut short = taken;
    short.lflag &= !ECHO;
    let again = taken.with(&short.to_bytes()[..LINUX_TERMIOS_SIZE]);
    assert_eq!(again, short);
    // From a code, BOTHER in the shorter record is that code's speed.
    short.cflag = CS8_CREAD | B115200;
    let coded = taken.with(&short.to_bytes()[..LINUX_TERMIOS_SIZE]);
    assert_eq!(coded.ospeed, B115200);
    short.cflag = CS8_CREAD | BOTHER;
    let other = coded.with(&short.to_bytes()[..LINUX_TERMIOS_SIZE]);
    assert_eq!((other.ispeed, other.ospeed), (115_200, 115_200));
}

#[test]
fn the_input_has_a_speed_of_its_own_when_cflag_gives_it_one() {
    let old = Settings::new();
    let mut bytes = old.to_linux();
    let mut set = |cflag: u32, input: u32, output: u32| {
        bytes[8..12].copy_from_slice(&cflag.to_le_bytes());
        bytes[36..40].copy_from_slice(&input.to_le_bytes());
        bytes[40..].copy_from_slice(&output.to_le_bytes());
        old.with_linux(&bytes)
    };
    let coded = set(CS8_CREAD | B115200 | B9600 << IBSHIFT, 0, 0);
    assert_eq!((coded.ispeed, coded.ospeed), (B9600, B115200));
    assert_eq!(linux_speeds(&coded.to_linux()), (9600, 115_200));
    let other = set(CS8_CREAD | B115200 | BOTHER << IBSHIFT, 1234, 0);
    assert_eq!((other.ispeed, other.ospeed), (1234, B115200));
    assert_eq!(linux_speeds(&other.to_linux()), (1234, 115_200));
}

proptest! {
    #[test]
    fn linux_s_longer_record_comes_back_as_it_was_set(bytes in any::<[u8; LINUX_TERMIOS2_SIZE]>()) {
        let taken = Settings::new().with_linux(&bytes);
        let given = taken.to_linux();
        // The line discipline's number is always 0.
        prop_assert_eq!(&given[..16], &bytes[..16]);
        prop_assert_eq!(&given[17..36], &bytes[17..36]);
        prop_assert_eq!(taken.with_linux(&given), taken);
        prop_assert_eq!(taken.with(&given[..LINUX_TERMIOS_SIZE]), taken);
    }
}

proptest! {
    #[test]
    fn rings_are_fifos(ops in proptest::collection::vec((any::<bool>(), 0usize..20), 1..100)) {
        let mut ring = Ring::new([0u8; 16]);
        let mut model = std::collections::VecDeque::new();
        let mut next = 0u8;
        for (push, n) in ops {
            if push {
                let bytes: Vec<u8> = (0..n).map(|_| { next = next.wrapping_add(1); next }).collect();
                let done = ring.push(&bytes);
                prop_assert_eq!(done, n.min(16 - model.len()));
                model.extend(&bytes[..done]);
            } else {
                let mut out = vec![0u8; n];
                let done = ring.pop(&mut out);
                let expected: Vec<u8> = model.drain(..n.min(model.len())).collect();
                prop_assert_eq!(&out[..done], &expected[..]);
            }
            prop_assert_eq!(ring.len(), model.len());
        }
    }

    #[test]
    fn typing_never_panics_and_reads_add_up(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let mut ldisc = Ldisc::new([0u8; 64]);
        for byte in bytes {
            ldisc.receive(byte, &mut |_| {});
            prop_assert!(ldisc.pending() <= 64);
            if ldisc.ready() {
                read_all(&mut ldisc);
            }
        }
    }
}

#[test]
fn lines_are_read_from_cflag() {
    use crate::line::{B9600, Line, Parity, Stop, cflag};
    // A serial port's start: B9600 | CS8 | CREAD | HUPCL | CLOCAL.
    let start = Line::from_cflag(B9600 | cflag::CSIZE | 0o200 | cflag::HUPCL | cflag::CLOCAL, 0);
    assert_eq!(
        start,
        Line { rate: 9600, data_bits: 8, parity: Parity::None, stop: Stop::One, rts_cts: false }
    );
    // 7E2 at 115200 with RTS and CTS.
    let flags = 0o10002 | 0o40 | cflag::PARENB | cflag::CSTOPB | cflag::CRTSCTS;
    let line = Line::from_cflag(flags, 0);
    assert_eq!(
        line,
        Line { rate: 115_200, data_bits: 7, parity: Parity::Even, stop: Stop::Two, rts_cts: true }
    );
    // Mark parity, five bits and a half stop bit more, and a speed of its own.
    let line = Line::from_cflag(
        cflag::BOTHER | cflag::PARENB | cflag::PARODD | cflag::CMSPAR | cflag::CSTOPB,
        250_000,
    );
    assert_eq!(
        (line.rate, line.data_bits, line.parity, line.stop),
        (250_000, 5, Parity::Mark, Stop::OneAndHalf)
    );
    assert_eq!(Line::from_cflag(0, 0).rate, 0);
}

#[test]
fn console_options_give_the_line() {
    use crate::line::{Line, Parity};
    assert_eq!(Line::from_console_options("115200n8"), Some(Line::DEFAULT));
    assert_eq!(Line::from_console_options("115200"), Some(Line::DEFAULT));
    let nine = Line::from_console_options("9600").unwrap();
    assert_eq!((nine.rate, nine.data_bits, nine.parity), (9600, 8, Parity::None));
    let odd = Line::from_console_options("57600o").unwrap();
    assert_eq!((odd.rate, odd.data_bits, odd.parity), (57600, 8, Parity::Odd));
    let seven = Line::from_console_options("9600e7").unwrap();
    assert_eq!((seven.data_bits, seven.parity), (7, Parity::Even));
    let flow = Line::from_console_options("115200n8r").unwrap();
    assert!(flow.rts_cts && flow.rate == 115_200);
    assert!(Line::from_console_options("38400r").unwrap().rts_cts);
    // A rate above what a 16550 runs at is still a line; its driver says
    // whether it can run it.
    assert_eq!(Line::from_console_options("230400").map(|line| line.rate), Some(230_400));
    for bad in ["", "0", "n8", "12345", "115200x8", "115200n9", "115200n8rr", "fast", "9600 n8"] {
        assert_eq!(Line::from_console_options(bad), None, "{bad}");
    }
}

#[test]
fn a_line_gives_its_cflag_back() {
    use crate::line::{B115200, Line, Parity, Stop, cflag};
    assert_eq!(Line::DEFAULT.cflag(), Some(B115200 | cflag::CSIZE));
    for line in [
        Line::DEFAULT,
        Line { rate: 9600, data_bits: 7, parity: Parity::Even, stop: Stop::Two, rts_cts: true },
        Line {
            rate: 300,
            data_bits: 5,
            parity: Parity::Mark,
            stop: Stop::OneAndHalf,
            ..Line::DEFAULT
        },
        Line { rate: 57600, parity: Parity::Space, ..Line::DEFAULT },
        Line { rate: 1200, parity: Parity::Odd, ..Line::DEFAULT },
    ] {
        let flags = line.cflag().unwrap();
        assert_eq!(Line::from_cflag(flags | cflag::CREAD | cflag::CLOCAL, 0), line);
    }
    assert_eq!(Line { rate: 250_000, ..Line::DEFAULT }.cflag(), None);
}

#[test]
fn a_raw_line_carries_bytes_as_they_are() {
    // CS8, CREAD and CLOCAL, at 115200 baud.
    let cflag = 0o10002 | 0o60 | 0o200 | 0o4000;
    let settings = Settings::raw(cflag);
    assert_eq!((settings.iflag, settings.oflag, settings.lflag), (0, 0, 0));
    assert_eq!((settings.cflag, settings.ispeed, settings.ospeed), (cflag, 0o10002, 0o10002));
    let mut ldisc = Ldisc::new([0u8; 64]);
    ldisc.set(settings);
    // Nothing echoed, no signal, a carriage return kept, readable at once.
    let (echo, signals) = typed(&mut ldisc, b"{\"x\":1}\r\x03\n");
    assert!(echo.is_empty() && signals.is_empty());
    assert_eq!(read_all(&mut ldisc), b"{\"x\":1}\r\x03\n");
    // A newline written goes out as it is.
    let mut out = Vec::new();
    assert_eq!(ldisc.output(b"ok\n", 64, &mut |run| out.extend_from_slice(run)), 3);
    assert_eq!(out, b"ok\n");
}

#[test]
fn a_saved_line_discipline_comes_back_as_it_was() {
    let mut ldisc = Ldisc::new(vec![0u8; 4096]);
    for &byte in b"one\ntwo\nthr" {
        ldisc.receive(byte, &mut |_| {});
    }
    let saved = ldisc.saved();
    assert_eq!((saved.complete, saved.line_count), (8, 2));
    assert_eq!(&saved.lines[..2], [4, 4]);
    let mut input = Vec::new();
    ldisc
        .input()
        .peek_with(usize::MAX, &mut |run| -> Result<(), ()> {
            input.extend_from_slice(run);
            Ok(())
        })
        .unwrap();
    assert_eq!(input, b"one\ntwo\nthr");
    let mut again = Ldisc::new(vec![0u8; 4096]);
    assert!(again.restore(&saved, &input));
    assert_eq!(again.saved(), saved);
    assert_eq!(again.readable(), Some(4));
    let mut out = Vec::new();
    again
        .read_with(64, &mut |run| -> Result<(), ()> {
            out.extend_from_slice(run);
            Ok(())
        })
        .unwrap();
    assert_eq!(out, b"one\n");
    // Typing goes on where the line being edited was.
    again.receive(b'e', &mut |_| {});
    again.receive(b'\n', &mut |_| {});
    assert_eq!(again.saved().line_count, 2);
    assert_eq!(again.saved().lines[1], 5);
}

#[test]
fn a_saved_line_discipline_that_does_not_fit_is_refused() {
    let mut ldisc = Ldisc::new(vec![0u8; 16]);
    let mut saved = ldisc.saved();
    // More than it holds.
    assert!(!ldisc.restore(&saved, &[b'x'; 17]));
    // Lines that are not the complete bytes.
    saved.complete = 3;
    saved.lines[0] = 2;
    saved.line_count = 1;
    assert!(!ldisc.restore(&saved, b"abcd"));
    saved.lines[0] = 3;
    assert!(ldisc.restore(&saved, b"abcd"));
    // Outside canonical mode no lines are kept.
    ldisc.set(Settings { lflag: 0, ..Settings::new() });
    assert!(!ldisc.restore(&saved, b"abcd"));
    saved.line_count = 0;
    assert!(ldisc.restore(&saved, b"abcd"));
    assert_eq!(ldisc.readable(), Some(4));
}

#[test]
fn a_saved_column_past_the_most_is_refused() {
    let mut ldisc = Ldisc::new(vec![0u8; 16]);
    let mut saved = ldisc.saved();
    // A record could name a column that the next byte of output would
    // carry past usize::MAX.
    saved.column = usize::MAX;
    assert!(!ldisc.restore(&saved, b""));
    saved.column = 0;
    saved.edit_column = COLUMN_MAX + 1;
    assert!(!ldisc.restore(&saved, b""));
    // A line longer than 65535 columns is a real one.
    saved.column = COLUMN_MAX;
    saved.edit_column = 70_000;
    assert!(ldisc.restore(&saved, b"ab"));
    // Output and erasing go on from there without overflowing: a tab
    // moves to the next multiple of 8, then a letter one more.
    ldisc.output(b"\tx", usize::MAX, &mut |_| {});
    assert_eq!(ldisc.saved().column, COLUMN_MAX + 2);
    ldisc.receive(ldisc.settings.cc[VERASE as usize], &mut |_| {});
    assert_eq!(ldisc.input().len(), 1);
}

#[test]
fn a_program_s_carriage_return_leaves_the_column_left_of_the_line_being_edited() {
    let mut ldisc = Ldisc::new(vec![0u8; 64]);
    ldisc.output(b"$ ", usize::MAX, &mut |_| {});
    // An end of file ends the line where its cursor is: no newline is
    // echoed, so the next line is edited from column 3.
    ldisc.receive(b'a', &mut |_| {});
    ldisc.receive(ldisc.settings.cc[VEOF as usize], &mut |_| {});
    ldisc.output(b"\r", usize::MAX, &mut |_| {});
    let saved = ldisc.saved();
    assert_eq!((saved.column, saved.edit_column), (0, 3));
    // Such a state is one a checkpoint finds, and a restore takes it.
    let mut again = Ldisc::new(vec![0u8; 64]);
    assert!(again.restore(&saved, b"a"));
    assert_eq!(again.saved(), saved);
}

#[test]
fn pseudo_terminals_take_the_lowest_free_number() {
    use crate::numbers::{Place, exactly, lowest_free};
    let taken = [true, false, true];
    let at = |n: usize| taken[n];
    assert_eq!(lowest_free(3, 8, at), Some(Place::Free(1)));
    assert_eq!(lowest_free(3, 8, |_| true), Some(Place::Past(3)));
    assert_eq!(lowest_free(0, 8, |_| true), Some(Place::Past(0)));
    assert_eq!(lowest_free(3, 3, |_| true), None);
    // A restore takes its number, if it is free.
    assert_eq!(exactly(3, 8, 1, at), Some(Place::Free(1)));
    assert_eq!(exactly(3, 8, 2, at), None);
    assert_eq!(exactly(3, 8, 6, at), Some(Place::Past(6)));
    assert_eq!(exactly(3, 8, 8, at), None);
    assert_eq!(Place::Past(6).number(), 6);
}

#[test]
fn a_container_s_terminals_leave_the_reserve_to_the_machine() {
    use crate::numbers::{MACHINE_MAX, RESERVE, may_make};
    let shared = MACHINE_MAX - RESERVE;
    assert!(may_make(0, false));
    assert!(may_make(shared - 1, false));
    assert!(!may_make(shared, false));
    // The machine's own folder goes on into the reserve, and no further.
    assert!(may_make(shared, true));
    assert!(may_make(MACHINE_MAX - 1, true));
    assert!(!may_make(MACHINE_MAX, true));
}
