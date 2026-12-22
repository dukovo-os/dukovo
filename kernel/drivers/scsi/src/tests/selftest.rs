// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests a disk runs of itself (ADR 0671), on a SCSI disk and a SATA
//! one that are simulated.

use std::vec::Vec;

use crate::health::{Failed, Query, SELF_TEST_RESULTS, SMART_READ_DATA};
use crate::selftest::*;
use crate::{Cdb, op};

/// A SCSI disk that answers as SPC says.
struct Sas {
    /// Its results, the newest first: the code and how it ended.
    results: Vec<(u8, u8)>,
    /// How far the test that runs is, of 65,536.
    progress: Option<u16>,
    /// What bytes 10 and 11 of its control mode page say.
    seconds: u16,
    /// The same of its extended INQUIRY data page, if it has one.
    minutes: Option<u16>,
    /// Every self-test code it was sent.
    codes: Vec<u8>,
}

impl Sas {
    fn new() -> Sas {
        let results = std::vec![(SHORT, 0), (EXTENDED, 7)];
        Sas { results, progress: None, seconds: 6660, minutes: None, codes: Vec::new() }
    }

    fn answer(&mut self, query: Query) -> Result<Vec<u8>, Failed> {
        Ok(match query {
            Query::LogSense(SELF_TEST_RESULTS) => {
                let mut page = std::vec![SELF_TEST_RESULTS, 0, 0x01, 0x90];
                page.resize(4 + 400, 0);
                for (n, (code, result)) in self.results.iter().enumerate() {
                    page[4 + n * 20 + 4] = code << 5 | result;
                }
                page
            }
            Query::RequestSense => {
                let mut sense = std::vec![0u8; 18];
                (sense[0], sense[7]) = (0x70, 10);
                if let Some(progress) = self.progress {
                    (sense[2], sense[12], sense[13], sense[15]) = (2, 0x04, 0x09, 0x80);
                    sense[16..18].copy_from_slice(&progress.to_be_bytes());
                }
                sense
            }
            Query::ModeSense(0x0a) => {
                // A block descriptor, and a page before the one asked for.
                let mut page = std::vec![0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 2, 0, 0x08, 2, 4, 0];
                page.extend([0x0a, 10, 0, 0, 0, 0, 0, 0, 0, 0]);
                page.extend(self.seconds.to_be_bytes());
                page[0] = page.len() as u8 - 1;
                page
            }
            Query::ProductData(0x86) => {
                let mut page = std::vec![0, 0x86, 0, 0x3c];
                page.resize(64, 0);
                page[10..12].copy_from_slice(&self.minutes.ok_or(Failed)?.to_be_bytes());
                page
            }
            Query::Diagnose(code) => {
                self.codes.push(code);
                match (code, self.progress) {
                    (ABORT, Some(_)) => {
                        self.progress = None;
                        self.results[0].1 = 1;
                    }
                    (SHORT | EXTENDED, None) => {
                        self.progress = Some(0);
                        self.results.insert(0, (code, 0xf));
                    }
                    _ => return Err(Failed),
                }
                Vec::new()
            }
            query => panic!("a self-test does not ask {query:?}"),
        })
    }

    fn run(&mut self, test: Test) -> Result<State, Error> {
        let mut log = [0xa5u8; LOG];
        let mut fetch = |query, buffer: &mut [u8]| {
            let answer = self.answer(query)?;
            let n = answer.len().min(buffer.len());
            buffer[..n].copy_from_slice(&answer[..n]);
            // As a lane does, which does not hear how many bytes came.
            Ok(buffer.len())
        };
        let state = scsi(&mut fetch, test, &mut log)?;
        assert_eq!(log[..4], [SELF_TEST_RESULTS, 0, 1, 0x90]);
        assert_eq!(log[404..], [0; 108], "what the disk did not say is zero");
        Ok(state)
    }
}

#[test]
fn a_scsi_test_starts_is_followed_and_ends() {
    let mut disk = Sas::new();
    let idle = State { running: false, percent_left: 0, minutes: (2, 111) };
    assert_eq!(disk.run(Test::Status), Ok(idle));
    assert_eq!(disk.run(Test::Abort), Ok(idle));
    assert_eq!(disk.codes, [], "there was nothing to abort");

    let begun = State { running: true, percent_left: 100, ..idle };
    assert_eq!(disk.run(Test::Extended), Ok(begun));
    disk.progress = Some(0x4000);
    assert_eq!(disk.run(Test::Status), Ok(State { percent_left: 75, ..begun }));
    disk.progress = Some(u16::MAX);
    assert_eq!(disk.run(Test::Status), Ok(State { percent_left: 1, ..begun }));
    // The disk takes no second one meanwhile.
    assert_eq!(disk.run(Test::Short), Err(Error::Busy));
    assert_eq!(disk.run(Test::Abort), Ok(idle));
    assert_eq!(disk.codes, [EXTENDED, ABORT]);
}

#[test]
fn a_scsi_test_runs_when_the_log_or_the_sense_data_say_so() {
    let mut disk = Sas::new();
    disk.progress = Some(0x8000);
    let state = disk.run(Test::Status).unwrap();
    assert_eq!((state.running, state.percent_left), (true, 50));
    let mut disk = Sas::new();
    disk.results[0].1 = 0xf;
    let state = disk.run(Test::Status).unwrap();
    assert_eq!((state.running, state.percent_left), (true, 100));
}

#[test]
fn a_scsi_disk_says_how_long_its_extended_test_takes() {
    let mut disk = Sas::new();
    for (seconds, minutes, says) in [
        (61, None, 2),
        (0, None, 0),
        (u16::MAX, None, 1093),
        (u16::MAX, Some(0), 1093),
        (u16::MAX, Some(1560), 1560),
    ] {
        (disk.seconds, disk.minutes) = (seconds, minutes);
        assert_eq!(disk.run(Test::Status).unwrap().minutes, (2, says));
    }
}

#[test]
fn a_scsi_disk_with_no_log_starts_nothing() {
    let mut asked = Vec::new();
    let mut fetch = |query, _: &mut [u8]| {
        asked.push(query);
        Err(Failed)
    };
    assert_eq!(scsi(&mut fetch, Test::Short, &mut [0; LOG]), Err(Error::None));
    assert_eq!(asked, [Query::LogSense(SELF_TEST_RESULTS)]);
    // An answer of zeros is no log either.
    let mut fetch = |_, buffer: &mut [u8]| Ok(buffer.len());
    assert_eq!(scsi(&mut fetch, Test::Short, &mut [0; LOG]), Err(Error::None));
}

#[test]
fn a_disk_that_refuses_a_test_is_not_taken_to_run_none() {
    let mut disk = Sas::new();
    let mut fetch = |query, buffer: &mut [u8]| match query {
        Query::Diagnose(_) => Err(Failed),
        query => {
            let answer = disk.answer(query)?;
            let n = answer.len().min(buffer.len());
            buffer[..n].copy_from_slice(&answer[..n]);
            Ok(n)
        }
    };
    assert_eq!(scsi(&mut fetch, Test::Short, &mut [0; LOG]), Err(Error::Failed));
    let mut smart = |feature, _, _: &mut [u8]| {
        if feature == SMART_EXECUTE_OFFLINE { Err(Failed) } else { Ok(()) }
    };
    assert_eq!(ata(&mut smart, true, Test::Short, &mut [0; LOG]), Err(Error::Failed));
}

/// Runs `test` on a SATA disk whose SMART data has `status` and
/// `capability`, and gives the commands it was sent.
fn on_sata(
    test: Test,
    known: bool,
    capability: u8,
    extended: [u8; 4],
    status: u8,
) -> (Result<State, Error>, Vec<(u8, u8)>) {
    let mut sent = Vec::new();
    let mut log = [0u8; LOG];
    let mut smart = |feature, low, buffer: &mut [u8]| {
        sent.push((feature, low));
        assert_eq!(buffer.is_empty(), feature == SMART_EXECUTE_OFFLINE);
        match feature {
            SMART_READ_DATA => {
                (buffer[363], buffer[367], buffer[372]) = (status, capability, 2);
                buffer[373..377].copy_from_slice(&extended);
            }
            SMART_READ_LOG => buffer[508] = 1,
            _ => {}
        }
        Ok(())
    };
    let state = ata(&mut smart, known, test, &mut log);
    assert_eq!(log[508] == 1, state.is_ok());
    (state, sent)
}

#[test]
fn a_sata_test_starts_is_followed_and_ends() {
    let (state, sent) = on_sata(Test::Status, true, 0, [85, 0, 0, 0], 0);
    assert_eq!(state, Ok(State { running: false, percent_left: 0, minutes: (2, 85) }));
    assert_eq!(sent, [(0xd0, 0), (0xd5, 6)]);
    for (test, routine) in [(Test::Short, 1), (Test::Extended, 2), (Test::Abort, 0x7f)] {
        // A length that does not fit its byte.
        let (state, sent) = on_sata(test, false, 0x11, [0xff, 0, 0x2c, 0x01], 0xf9);
        assert_eq!(state, Ok(State { running: true, percent_left: 90, minutes: (2, 300) }));
        assert_eq!(sent, [(0xd0, 0), (0xd4, routine), (0xd0, 0), (0xd5, 6)]);
    }
    // A disk that has off-line routines, and no self-test among them.
    let (state, sent) = on_sata(Test::Short, false, 0x01, [0; 4], 0);
    assert_eq!((state, sent), (Err(Error::None), std::vec![(0xd0, 0)]));
}

#[test]
fn the_commands_of_a_self_test() {
    assert_eq!(Query::Diagnose(EXTENDED).cdb(0).bytes(), [0x1d, 0x40, 0, 0, 0, 0]);
    assert_eq!(Query::Diagnose(ABORT).cdb(0).bytes(), [0x1d, 0x80, 0, 0, 0, 0]);
    assert_eq!(Query::RequestSense.cdb(18).bytes(), [0x03, 0, 0, 0, 18, 0]);
    assert_eq!(Query::ModeSense(0x0a).cdb(64).bytes(), Cdb::mode_sense_6(0x0a, 64).bytes());
    assert_eq!(Query::ProductData(0x86).cdb(512).bytes(), [0x12, 1, 0x86, 0, 255, 0]);
    assert_eq!(
        Cdb::smart(SMART_EXECUTE_OFFLINE, 0x02).bytes(),
        [op::ATA_PASS_THROUGH_16, 6, 0, 0, 0xd4, 0, 0, 0, 2, 0, 0x4f, 0, 0xc2, 0, 0xb0, 0]
    );
    assert_eq!(
        Cdb::smart(SMART_READ_LOG, SMART_SELF_TEST_LOG).bytes(),
        [op::ATA_PASS_THROUGH_16, 8, 0x0e, 0, 0xd5, 0, 1, 0, 6, 0, 0x4f, 0, 0xc2, 0, 0xb0, 0]
    );
}
