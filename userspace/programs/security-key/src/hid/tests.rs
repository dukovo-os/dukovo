// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The framing against a scripted key: what it sends at each command is
//! written down beforehand.

use std::collections::VecDeque;

use super::*;

const ID: [u8; 4] = [1, 2, 3, 4];

/// What the script does next.
enum Step {
    /// A report comes.
    Report([u8; REPORT]),
    /// Nothing comes in time.
    Silence,
    /// Whoever asked goes away.
    Gone,
}

/// A key that answers each command with the next part of its script.
#[derive(Default)]
struct Script {
    /// What comes after each report that starts a message.
    answers: VecDeque<Vec<Step>>,
    waiting: VecDeque<Step>,
    sent: Vec<[u8; REPORT]>,
}

impl Reports for &mut Script {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        self.sent.push(*report);
        if report[4] & STARTS != 0 {
            self.waiting.extend(self.answers.pop_front().unwrap_or_default());
        }
        Ok(())
    }

    fn receive(&mut self, _: Instant) -> io::Result<Option<[u8; REPORT]>> {
        match self.waiting.pop_front() {
            Some(Step::Report(report)) => Ok(Some(report)),
            Some(Step::Silence) | None => Ok(None),
            Some(Step::Gone) => Err(io::ErrorKind::Interrupted.into()),
        }
    }
}

/// A message's reports on the channel `id`.
fn message(id: [u8; 4], command: u8, data: &[u8]) -> Vec<Step> {
    let mut first = [0; REPORT];
    first[..4].copy_from_slice(&id);
    first[4] = STARTS | command;
    first[5..7].copy_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
    let head = data.len().min(FIRST);
    first[7..7 + head].copy_from_slice(&data[..head]);
    let mut steps = vec![Step::Report(first)];
    for (sequence, part) in data[head..].chunks(NEXT).enumerate() {
        let mut report = [0; REPORT];
        report[..4].copy_from_slice(&id);
        report[4] = u8::try_from(sequence).unwrap();
        report[5..5 + part.len()].copy_from_slice(part);
        steps.push(Step::Report(report));
    }
    steps
}

fn answer(data: &[u8]) -> Vec<Step> {
    message(ID, CBOR, data)
}

fn run(script: &mut Script, data: &[u8]) -> (Result<Vec<u8>, Error>, Vec<Waiting>) {
    let mut told = Vec::new();
    let mut channel = Channel { reports: script, id: ID };
    let until = Instant::now() + Duration::from_secs(10);
    let answer = channel.command(CBOR, data, until, &mut |waiting| told.push(waiting));
    (answer, told)
}

fn script(answer: Vec<Step>) -> Script {
    Script { answers: VecDeque::from([answer]), ..Script::default() }
}

#[test]
fn the_longest_message_goes_and_comes_in_129_reports() {
    let long: Vec<u8> = (0..MESSAGE_MAX).map(|i| (i % 251) as u8).collect();
    assert_eq!(MESSAGE_MAX, 7609);
    let mut key = script(answer(&long));
    let (got, _) = run(&mut key, &long);
    assert_eq!(got.unwrap(), long);
    assert_eq!(key.sent.len(), 129);
    assert_eq!(key.sent[0][..7], [1, 2, 3, 4, 0x90, 0x1d, 0xb9]);
    assert_eq!((key.sent[1][4], key.sent[128][4]), (0, 127));

    let (refused, _) = run(&mut Script::default(), &[0; MESSAGE_MAX + 1]);
    assert!(matches!(refused, Err(Error::TooLarge)));
}

#[test]
fn reports_of_other_channels_and_stale_ones_are_passed_over() {
    let mut steps = message([9; 4], CBOR, b"not ours");
    // The rest of a message given up on: no start before it.
    steps.extend(answer(&[0; 100]).into_iter().skip(1));
    let mut whole = answer(&[7; 100]);
    whole.insert(1, message([9; 4], CBOR, b"between").remove(0));
    steps.extend(whole);
    let (got, _) = run(&mut script(steps), b"ask");
    assert_eq!(got.unwrap(), [7; 100]);
}

#[test]
fn a_message_out_of_order_or_too_long_is_no_keys() {
    let mut swapped = answer(&[7; 200]);
    swapped.swap(1, 2);
    let mut again = answer(&[7; 100]);
    // A second start in the middle.
    again.insert(1, answer(b"x").remove(0));
    let mut long = answer(b"x");
    let Step::Report(first) = &mut long[0] else { unreachable!() };
    first[5..7].copy_from_slice(&7610u16.to_be_bytes());
    let wrong = message(ID, 0x03, b"another command");
    for steps in [swapped, again, long, wrong] {
        let (got, _) = run(&mut script(steps), b"ask");
        assert!(matches!(got, Err(Error::Answer)), "{got:?}");
    }
}

#[test]
fn what_the_key_waits_for_is_told_once_for_each_change() {
    let mut steps = Vec::new();
    for status in [1, 1, 2, 2, 2, 9, 1] {
        steps.extend(message(ID, KEEPALIVE, &[status]));
    }
    steps.extend(answer(b"done"));
    let (got, told) = run(&mut script(steps), b"ask");
    assert_eq!(got.unwrap(), b"done");
    assert_eq!(told, [Waiting::Busy, Waiting::Touch, Waiting::Busy]);
}

#[test]
fn a_busy_channel_is_asked_again_and_other_errors_are_given() {
    let busy = || message(ID, ERROR, &[CHANNEL_BUSY]);
    let mut key = Script { answers: [busy(), answer(b"ok")].into(), ..Script::default() };
    assert_eq!(run(&mut key, b"ask").0.unwrap(), b"ok");
    assert_eq!(key.sent.len(), 2);

    let (got, _) = run(&mut script(message(ID, ERROR, &[0x0b])), b"ask");
    assert!(matches!(got, Err(Error::Transport(0x0b))));

    // Busy for good: given up on after two seconds.
    let mut key = Script { answers: (0..40).map(|_| busy()).collect(), ..Script::default() };
    let start = Instant::now();
    assert!(matches!(run(&mut key, b"ask").0, Err(Error::Busy)));
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn a_command_whose_time_is_up_is_cancelled_and_its_end_is_read() {
    let mut steps = message(ID, KEEPALIVE, &[2]);
    steps.push(Step::Silence);
    let end = [message(ID, KEEPALIVE, &[2]), answer(&[CANCELLED])].into_iter().flatten().collect();
    let mut key = Script { answers: [steps, end].into(), ..Script::default() };
    assert!(matches!(run(&mut key, b"ask").0, Err(Error::Timeout)));
    assert_eq!(key.sent[1][4], STARTS | CANCEL);
    assert!(key.waiting.is_empty());

    // Done before the key heard of it: the answer counts.
    let answers = [vec![Step::Silence], answer(&[0, 1])].into();
    let mut key = Script { answers, ..Script::default() };
    assert_eq!(run(&mut key, b"ask").0.unwrap(), [0, 1]);
}

#[test]
fn whoever_goes_away_has_the_key_told_to_stop() {
    for end in [&[CANCELLED][..], &[0, 1]] {
        let answers = [vec![Step::Gone], answer(end)].into();
        let mut key = Script { answers, ..Script::default() };
        assert!(matches!(run(&mut key, b"ask").0, Err(Error::Cancelled)));
        assert_eq!(key.sent[1][4], STARTS | CANCEL);
    }
}

/// A key that answers the request for a channel, after another program's
/// answer.
struct Opening {
    can: u8,
    waiting: VecDeque<Step>,
}

impl Reports for Opening {
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()> {
        assert_eq!(report[..7], [0xff, 0xff, 0xff, 0xff, 0x86, 0, 8]);
        let mut answer = report[7..15].to_vec();
        answer.extend([5, 6, 7, 8, 2, 1, 0, 0, self.can]);
        let mut others = answer.clone();
        others[0] ^= 1;
        others[8] = 9;
        self.waiting.extend(message(BROADCAST, INIT, &others));
        self.waiting.extend(message(BROADCAST, INIT, &answer));
        Ok(())
    }

    fn receive(&mut self, _: Instant) -> io::Result<Option<[u8; REPORT]>> {
        match self.waiting.pop_front() {
            Some(Step::Report(report)) => Ok(Some(report)),
            _ => Ok(None),
        }
    }
}

#[test]
fn a_channel_is_the_one_answered_under_our_nonce() {
    let open = |can| Channel::open(Opening { can, waiting: VecDeque::new() });
    assert_eq!(open(HAS_CBOR).unwrap().id, [5, 6, 7, 8]);
    assert!(matches!(open(0x01), Err(Error::TooOld)));
    assert!(matches!(Channel::open(&mut Script::default()), Err(Error::Timeout)));
}
