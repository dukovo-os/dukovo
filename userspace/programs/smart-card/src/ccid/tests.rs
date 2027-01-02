// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A reader in a script, at each exchange level.

use std::collections::VecDeque;

use super::*;

const YUBIKEY: &[u8] =
    b"\x3b\xfd\x13\x00\x00\x81\x31\xfe\x15\x80\x73\xc0\x21\xc0\x57\x59\x75\x62\x69\x4b\x65\x79\x40";
// A Gemalto IDPrime PIV card, which speaks T=0.
const IDPRIME: &[u8] = b"\x3b\x7d\x96\0\0\x80\x31\x80\x65\xb0\x83\x11\x17\xe5\x83\0\x90\0";

/// A message of the computer's: its type, its three bytes and its data.
type Sent = (u8, [u8; 3], Vec<u8>);
/// An answer: its type, bStatus, bError, its last byte and its data.
type Answer = (u8, u8, u8, u8, Vec<u8>);

#[derive(Default)]
struct Script {
    steps: VecDeque<(Sent, Vec<Answer>)>,
    waiting: VecDeque<Vec<u8>>,
    // The most bytes one read gives, 0 for all.
    piece: usize,
}

impl Pipe for Script {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        let (expected, answers) = self.steps.pop_front().expect("the script is over");
        assert_eq!(message[5], 0, "slot");
        let got = (message[0], [message[7], message[8], message[9]], message[10..].to_vec());
        assert_eq!(got, expected);
        assert_eq!(usize::from(message[1]) | usize::from(message[2]) << 8, expected.2.len());
        for (kind, status, error, extra, data) in answers {
            let mut answer = vec![kind];
            answer.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            answer.extend_from_slice(&[0, message[6], status, error, extra]);
            answer.extend_from_slice(&data);
            self.waiting.push_back(answer);
        }
        Ok(())
    }

    fn read(&mut self, into: &mut [u8], _: Instant) -> io::Result<usize> {
        let mut answer = self.waiting.pop_front().ok_or(io::ErrorKind::TimedOut)?;
        if self.piece > 0 && answer.len() > self.piece {
            self.waiting.push_front(answer.split_off(self.piece));
        }
        into[..answer.len()].copy_from_slice(&answer);
        Ok(answer.len())
    }
}

fn descriptor(features: u32, message_max: u32) -> [u8; 54] {
    let mut bytes = [0; 54];
    (bytes[0], bytes[1], bytes[5], bytes[6]) = (54, 0x21, 7, 3);
    bytes[40..44].copy_from_slice(&features.to_le_bytes());
    bytes[44..48].copy_from_slice(&message_max.to_le_bytes());
    bytes
}

fn reader(features: u32, message_max: u32, steps: Vec<(Sent, Vec<Answer>)>) -> Reader<Script> {
    let script = Script { steps: steps.into(), ..Script::default() };
    Reader::new(script, &descriptor(features, message_max)).expect("a reader")
}

fn data(bytes: &[u8]) -> Answer {
    (DATA_BLOCK, 0, 0, 0, bytes.to_vec())
}

fn power_on(atr: &[u8]) -> (Sent, Vec<Answer>) {
    ((POWER_ON, [0; 3], Vec::new()), vec![data(atr)])
}

fn xfr(waiting: u8, chain: u8, sent: &[u8], answers: Vec<Answer>) -> (Sent, Vec<Answer>) {
    ((XFR_BLOCK, [waiting, chain, 0], sent.to_vec()), answers)
}

fn apdu() -> Apdu {
    Apdu::new(0, 0xa4, 4, 0).data(&[1, 2]).expect(256)
}

const APDU: &[u8] = &[0, 0xa4, 4, 0, 2, 1, 2, 0];
const AUTOMATIC: u32 = AUTOMATIC_VOLTAGE | AUTOMATIC_PARAMETERS | AUTOMATIC_NEGOTIATION;

#[test]
fn a_descriptor_names_the_level_and_the_voltages() {
    let parsed = Descriptor::parse(&descriptor(AUTOMATIC | 0x4_0000, 271)).unwrap();
    assert_eq!((parsed.level, parsed.message_max), (Level::ExtendedApdu, 271));
    assert_eq!(parsed.power(), [0, 3, 2, 1]);
    let mut none = descriptor(0x2_0000, u32::MAX);
    none[5] = 0;
    let parsed = Descriptor::parse(&none).unwrap();
    assert_eq!((parsed.power(), parsed.message_max), (vec![1], MESSAGE_MAX));
    assert!(matches!(Descriptor::parse(&descriptor(0, 271)), Err(Error::Unsupported(_))));
    assert!(Descriptor::parse(&descriptor(0x2_0000, 270)).is_err());
    assert!(Descriptor::parse(&descriptor(0x1_0000, 10)).is_err());
    assert!(Descriptor::parse(&descriptor(0x2_0000, 271)[..53]).is_err());
}

#[test]
fn short_commands_go_whole_and_time_extensions_are_waited_out() {
    let more_time: Answer = (DATA_BLOCK, 0x80, 1, 0, Vec::new());
    let answers = vec![more_time.clone(), more_time, data(&[7, 0x90, 0])];
    let mut reader =
        reader(AUTOMATIC | 0x2_0000, 271, vec![power_on(YUBIKEY), xfr(0, 0, APDU, answers)]);
    reader.pipe_mut().piece = 11;
    assert!(matches!(reader.transmit(&apdu()), Err(Error::Removed)));
    reader.power_on().unwrap();
    let response = reader.transmit(&apdu()).unwrap();
    assert_eq!((&response.data[..], response.sw), (&[7][..], 0x9000));
    assert!(reader.pipe_mut().steps.is_empty());
}

#[test]
fn a_late_answer_to_an_earlier_command_is_passed_over() {
    let status = (SLOT_STATUS, 0, 0, 0, Vec::new());
    let mut reader = reader(0x2_0000, 271, vec![((GET_SLOT_STATUS, [0; 3], vec![]), vec![status])]);
    let mut late = vec![SLOT_STATUS, 0, 0, 0, 0, 0, 200, 2, 0, 0];
    reader.pipe_mut().waiting.push_back(late.clone());
    assert!(reader.is_present().unwrap());
    // Another slot, and a length past the reader's longest message.
    late[5] = 1;
    late[6] = 1;
    reader.pipe_mut().steps.push_back(((GET_SLOT_STATUS, [0; 3], vec![]), vec![]));
    reader.pipe_mut().waiting.push_back(late.clone());
    assert!(matches!(reader.is_present(), Err(Error::Protocol(_))));
    late[1..5].copy_from_slice(&u32::MAX.to_le_bytes());
    reader.pipe_mut().steps.push_back(((GET_SLOT_STATUS, [0; 3], vec![]), vec![]));
    reader.pipe_mut().waiting.push_back(late);
    assert!(matches!(reader.is_present(), Err(Error::Protocol(_))));
    // Nothing comes at all.
    reader.pipe_mut().steps.push_back(((GET_SLOT_STATUS, [0; 3], vec![]), vec![]));
    assert!(matches!(reader.is_present(), Err(Error::Timeout)));
}

#[test]
fn each_voltage_is_tried_and_an_empty_slot_is_not() {
    let refused = (DATA_BLOCK, 0x41, 0xfe, 0, Vec::new());
    let off = ((POWER_OFF, [0; 3], vec![]), vec![(SLOT_STATUS, 1, 0, 0, Vec::new())]);
    let mut first = reader(
        0x2_0000,
        271,
        vec![
            ((POWER_ON, [3, 0, 0], vec![]), vec![refused.clone()]),
            off,
            ((POWER_ON, [2, 0, 0], vec![]), vec![data(YUBIKEY)]),
        ],
    );
    first.power_on().unwrap();
    assert!(first.pipe_mut().steps.is_empty());
    let absent = (DATA_BLOCK, 0x42, 0xfe, 0, Vec::new());
    let mut empty = reader(0x2_0000, 271, vec![((POWER_ON, [3, 0, 0], vec![]), vec![absent])]);
    assert!(matches!(empty.power_on(), Err(Error::NoCard)));
}

#[test]
fn a_card_that_left_is_told_and_gets_nothing_more() {
    let gone = (DATA_BLOCK, 0x41, 0xfe, 0, Vec::new());
    let mut reader =
        reader(AUTOMATIC | 0x2_0000, 271, vec![power_on(YUBIKEY), xfr(0, 0, APDU, vec![gone])]);
    reader.power_on().unwrap();
    // Present but without power: it was taken out and put back.
    assert!(matches!(reader.transmit(&apdu()), Err(Error::Removed)));
    assert!(matches!(reader.transmit(&apdu()), Err(Error::Removed)));
}

#[test]
fn a_long_command_and_answer_go_in_parts_to_an_extended_reader() {
    let command = Apdu::new(0, 0xdb, 0x3f, 0xff).data(&[9; 600]).expect(65536);
    let bytes = command.encode().unwrap();
    let ask = (DATA_BLOCK, 0, 0, 0x10, Vec::new());
    let part = |chain, data: &[u8]| (DATA_BLOCK, 0, 0, chain, data.to_vec());
    let mut reader = reader(
        AUTOMATIC | 0x4_0000,
        271,
        vec![
            power_on(YUBIKEY),
            xfr(0, 1, &bytes[..261], vec![ask.clone()]),
            xfr(0, 3, &bytes[261..522], vec![ask]),
            xfr(0, 2, &bytes[522..], vec![part(1, &[1; 261])]),
            xfr(0, 0x10, &[], vec![part(3, &[2; 261])]),
            xfr(0, 0x10, &[], vec![part(2, &[3, 0x90, 0])]),
        ],
    );
    reader.power_on().unwrap();
    let response = reader.transmit(&command).unwrap();
    assert_eq!((response.data.len(), response.sw), (523, 0x9000));
    assert!(reader.pipe_mut().steps.is_empty());
}

#[test]
fn an_answer_in_empty_parts_ends() {
    let empty = (DATA_BLOCK, 0, 0, 1, Vec::new());
    let mut reader =
        reader(AUTOMATIC | 0x4_0000, 271, vec![power_on(YUBIKEY), xfr(0, 0, APDU, vec![empty])]);
    reader.power_on().unwrap();
    assert!(matches!(reader.transmit(&apdu()), Err(Error::Protocol(_))));
}

fn block(bytes: &[u8]) -> Vec<u8> {
    let sum = bytes.iter().fold(0, |sum, byte| sum ^ byte);
    [bytes, &[sum]].concat()
}

#[test]
fn a_reader_of_blocks_gets_t1_with_the_cards_parameters() {
    let parameters = (PARAMETERS, 0, 0, 1, vec![0x13, 0x10, 0, 0x15, 0, 0xfe, 0]);
    let command = [&[0, 0, 8], APDU].concat();
    let mut reader = reader(
        AUTOMATIC_NEGOTIATION | 0x1_0000,
        271,
        vec![
            ((POWER_ON, [3, 0, 0], vec![]), vec![data(YUBIKEY)]),
            ((SET_PARAMETERS, [1, 0, 0], parameters.4.clone()), vec![parameters]),
            xfr(0, 0, &block(&[0, 0xc1, 1, 254]), vec![data(&block(&[0, 0xe1, 1, 254]))]),
            xfr(0, 0, &block(&command), vec![data(&block(&[0, 0xc3, 1, 2]))]),
            xfr(2, 0, &block(&[0, 0xe3, 1, 2]), vec![data(&block(&[0, 0, 2, 0x90, 0]))]),
        ],
    );
    reader.power_on().unwrap();
    assert_eq!(reader.transmit(&apdu()).unwrap().sw, 0x9000);
    assert!(reader.pipe_mut().steps.is_empty());
}

#[test]
fn a_reader_of_blocks_gets_t0_and_the_rest_is_fetched() {
    // Without a PPS exchange the card stays at the first speed.
    let parameters = vec![0x11, 0, 0, 10, 0];
    let mut reader = reader(
        0x1_0000,
        271,
        vec![
            ((POWER_ON, [3, 0, 0], vec![]), vec![data(IDPRIME)]),
            (
                (SET_PARAMETERS, [0, 0, 0], parameters.clone()),
                vec![(PARAMETERS, 0, 0, 0, parameters)],
            ),
            xfr(0, 0, &APDU[..7], vec![data(&[0x61, 2])]),
            xfr(0, 0, &[0, 0xc0, 0, 0, 2], vec![data(&[0x6c, 1])]),
            xfr(0, 0, &[0, 0xc0, 0, 0, 1], vec![data(&[5, 0x90, 0])]),
            xfr(0, 0, &[0, 0x20, 0, 0x80, 0], vec![data(&[0x63, 0xc3])]),
        ],
    );
    reader.power_on().unwrap();
    let response = reader.transmit(&apdu()).unwrap();
    assert_eq!((&response.data[..], response.sw), (&[5][..], 0x9000));
    assert_eq!(reader.transmit(&Apdu::new(0, 0x20, 0, 0x80)).unwrap().sw, 0x63c3);
}

#[test]
fn a_reader_that_sets_itself_up_is_asked_which_protocol() {
    let mut reader = reader(
        AUTOMATIC | AUTOMATIC_IFSD | 0x1_0000,
        271,
        vec![
            power_on(YUBIKEY),
            ((GET_PARAMETERS, [0; 3], vec![]), vec![(PARAMETERS, 0, 0, 1, vec![])]),
            xfr(
                0,
                0,
                &block(&[&[0, 0, 8], APDU].concat()),
                vec![data(&block(&[0, 0, 2, 0x90, 0]))],
            ),
        ],
    );
    reader.power_on().unwrap();
    assert_eq!(reader.transmit(&apdu()).unwrap().sw, 0x9000);
}

#[test]
fn the_interrupt_pipe_says_that_a_card_went_in_or_out() {
    let change = |present, changed| Some(SlotChange { present, changed });
    assert_eq!(slot_change(&[0x50, 0b11]), change(true, true));
    assert_eq!(slot_change(&[0x50, 0b10]), change(false, true));
    assert_eq!(slot_change(&[0x51, 0, 1, 2]), None);
    assert_eq!(slot_change(&[0x50]), None);
    assert!(Error::Reader(0xfe).to_string().contains("does not answer"));
    assert!(Error::Reader(5).to_string().contains("setting"));
}
