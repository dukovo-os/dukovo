// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sentence on recorded minutes. A recording is a line for each second,
//! as `minute` reads it.

use super::*;
use crate::read::{Heat, Memory, Volume};
use crate::second::{DiskUse, NetworkUse, Waited};

const GB: u64 = 1_000_000_000;
const IMPORT: ProgramId = ProgramId(1);
const BROWSER: ProgramId = ProgramId(2);

/// A second of a laptop with four cores and 8 GB in which little happens.
fn quiet(at: u64) -> Second {
    Second {
        at: Duration::from_secs(at),
        cores: 4,
        processor: Some(0.06),
        hertz: Some(2.9e9),
        memory: Some(Memory { total: 8 * GB, available: 5 * GB, swap_used: 0 }),
        swapping: Some(0.0),
        disk: Some(DiskUse { busy: 0.02, rate: 200_000.0 }),
        network: Some(NetworkUse { down: 3000.0, up: 900.0, speed: Some(125e6) }),
        heat: Some(Heat { celsius: 46.0, limit: Some(100.0) }),
        fan: Some(0),
        watts: Some(4.0),
        volumes: vec![Volume { place: "/".into(), size: 500 * GB, free: 200 * GB }],
        waited: Waited::default(),
        used: vec![used(IMPORT, 0.01, 300_000_000, 0.0), used(BROWSER, 0.03, 2 * GB, 200_000.0)],
    }
}

fn used(program: ProgramId, processor: f64, memory: u64, disk: f64) -> Used {
    Used { program, processor, memory, disk }
}

/// The seconds `from..to`, each a quiet one that `change` changes.
fn seconds(from: u64, to: u64, change: impl Fn(&mut Second)) -> Vec<Second> {
    let second = |at| {
        let mut second = quiet(at);
        change(&mut second);
        second
    };
    (from..to).map(second).collect()
}

/// Photo import copies pictures from a card at 212 MB a second.
fn imports(second: &mut Second) {
    second.disk = Some(DiskUse { busy: 0.98, rate: 212e6 });
    second.used = vec![used(IMPORT, 0.06, 312_000_000, 212e6), used(BROWSER, 0.03, 2 * GB, 4e6)];
}

fn because(why: Why) -> Cause {
    let Why::Because(cause) = why else { panic!("{why:?}") };
    cause
}

#[test]
fn a_quiet_minute_has_nothing_to_say() {
    assert_eq!(why(&seconds(0, 60, |_| {}), &Why::Looking), Why::Fine);
}

#[test]
fn nothing_is_said_before_three_seconds() {
    assert_eq!(why(&[], &Why::Looking), Why::Looking);
    assert_eq!(why(&seconds(0, 2, imports), &Why::Looking), Why::Looking);
    because(why(&seconds(0, 3, imports), &Why::Looking));
}

#[test]
fn a_disk_kept_busy_names_the_program_and_since_when() {
    let hour = [seconds(0, 60, |_| {}), seconds(60, 301, imports)].concat();
    let cause = because(why(&hour, &Why::Fine));
    assert_eq!((cause.part(), cause.by), (Part::Disk, Some(IMPORT)));
    assert_eq!(cause.lasts, Duration::from_secs(240));
    let What::Disk { rate, waits } = cause.what else { panic!("{cause:?}") };
    assert!((rate - 212e6).abs() < 1.0 && !waits);
}

#[test]
fn a_busy_disk_that_no_program_has_a_third_of_is_named_alone() {
    let many = |second: &mut Second| {
        second.disk = Some(DiskUse { busy: 1.0, rate: 100e6 });
        second.used = (0..5).map(|n| used(ProgramId(n), 0.0, 0, 20e6)).collect();
    };
    assert_eq!(because(why(&seconds(0, 40, many), &Why::Fine)).by, None);
    // Nor is what the kernel writes back later any program's.
    let later = |second: &mut Second| {
        second.disk = Some(DiskUse { busy: 1.0, rate: 100e6 });
        second.used = vec![used(IMPORT, 0.0, 0, 5e6)];
    };
    assert_eq!(because(why(&seconds(0, 40, later), &Why::Fine)).by, None);
}

#[test]
fn ten_busy_seconds_are_no_cause() {
    let minute = [seconds(0, 50, |_| {}), seconds(50, 60, imports)].concat();
    assert_eq!(why(&minute, &Why::Fine), Why::Fine);
}

#[test]
fn a_cause_stays_over_a_short_pause_and_goes_with_a_long_one() {
    let busy = seconds(0, 60, imports);
    let before = why(&busy, &Why::Fine);
    let pause = [busy.clone(), seconds(60, 63, |_| {})].concat();
    let cause = because(why(&pause, &before));
    assert_eq!(cause.lasts, Duration::from_secs(62));
    // What was not the cause does not become it by so much.
    assert_eq!(why(&pause, &Why::Fine), Why::Fine);
    let over = [busy, seconds(60, 80, |_| {})].concat();
    assert_eq!(why(&over, &before), Why::Fine);
}

#[test]
fn short_memory_names_who_has_most_of_it_and_comes_before_the_disk() {
    let short = |second: &mut Second| {
        imports(second);
        second.memory = Some(Memory { total: 8 * GB, available: GB / 4, swap_used: 3 * GB });
        second.swapping = Some(40e6);
        second.used[1].memory = 5 * GB;
    };
    let cause = because(why(&seconds(0, 60, short), &Why::Fine));
    assert_eq!(cause.what, What::Memory { left: GB / 4 });
    assert_eq!(cause.by, Some(BROWSER));
}

#[test]
fn a_full_swap_that_nobody_uses_is_no_cause() {
    let swapped = |second: &mut Second| {
        second.memory = Some(Memory { total: 8 * GB, available: 4 * GB, swap_used: 6 * GB });
    };
    assert_eq!(why(&seconds(0, 60, swapped), &Why::Fine), Why::Fine);
}

#[test]
fn a_processor_at_its_end_names_the_program() {
    let builds = |second: &mut Second| {
        second.processor = Some(0.97);
        second.used[0].processor = 0.9;
    };
    let cause = because(why(&seconds(0, 40, builds), &Why::Fine));
    let What::Processor { share } = cause.what else { panic!("{cause:?}") };
    assert!((share - 0.97).abs() < 1e-9);
    assert_eq!(cause.by, Some(IMPORT));
}

#[test]
fn one_program_at_100_percent_of_one_core_is_named_though_three_are_free() {
    let spins = |second: &mut Second| {
        second.processor = Some(0.28);
        second.used[1].processor = 0.25;
    };
    let cause = because(why(&seconds(0, 40, spins), &Why::Fine));
    assert_eq!(cause.what, What::Core { cores: 1.0 });
    assert_eq!((cause.part(), cause.by), (Part::Processor, Some(BROWSER)));
    assert_eq!(cause.lasts, Duration::from_secs(39));
}

#[test]
fn heat_near_its_limit_is_a_cause_and_a_sensor_without_a_limit_none() {
    let hot = |limit| move |second: &mut Second| second.heat = Some(Heat { celsius: 97.0, limit });
    let cause = because(why(&seconds(0, 40, hot(Some(100.0))), &Why::Fine));
    assert_eq!(cause.what, What::Heat { celsius: 97.0, limit: 100.0 });
    assert_eq!(why(&seconds(0, 40, hot(None)), &Why::Fine), Why::Fine);
}

#[test]
fn a_full_drive_is_a_cause_and_a_busy_disk_comes_before_it() {
    let full = |second: &mut Second| {
        second.volumes.push(Volume { place: "/data".into(), size: 100 * GB, free: 2 * GB });
    };
    let cause = because(why(&seconds(0, 40, full), &Why::Fine));
    assert_eq!(cause.what, What::Full { place: "/data".into(), left: 2 * GB });
    let both = |second: &mut Second| {
        full(second);
        imports(second);
    };
    let cause = because(why(&seconds(0, 40, both), &Why::Fine));
    assert!(matches!(cause.what, What::Disk { .. }), "{cause:?}");
}

#[test]
fn a_network_is_only_busy_where_its_speed_is_known() {
    let loads = |speed| {
        move |second: &mut Second| {
            second.network = Some(NetworkUse { down: 120e6, up: 1e6, speed });
        }
    };
    let cause = because(why(&seconds(0, 40, loads(Some(125e6))), &Why::Fine));
    assert_eq!((cause.part(), cause.by), (Part::Network, None));
    assert_eq!(why(&seconds(0, 40, loads(None)), &Why::Fine), Why::Fine);
}

#[test]
fn waiting_that_was_measured_counts_in_place_of_how_busy_a_part_is() {
    let waits = |share| {
        move |second: &mut Second| {
            imports(second);
            second.waited.disk = Some(share);
        }
    };
    // A fast disk may be busy all the time and hold nobody up.
    assert_eq!(why(&seconds(0, 40, waits(0.05)), &Why::Fine), Why::Fine);
    let cause = because(why(&seconds(0, 40, waits(0.61)), &Why::Fine));
    assert!(matches!(cause.what, What::Disk { waits: true, .. }), "{cause:?}");
}

#[test]
fn numbers_that_are_missing_are_no_cause_and_all_of_them_are_said() {
    let none = |second: &mut Second| *second = Second { at: second.at, ..Second::default() };
    assert_eq!(why(&seconds(0, 40, none), &Why::Fine), Why::Unknown);
    let no_disk = |second: &mut Second| {
        second.disk = None;
        second.heat = None;
        second.swapping = None;
    };
    assert_eq!(why(&seconds(0, 40, no_disk), &Why::Fine), Why::Fine);
    // A disk that stops telling is judged by the seconds that it told.
    let minute = [seconds(0, 35, imports), seconds(35, 40, no_disk)].concat();
    assert_eq!(because(why(&minute, &Why::Fine)).part(), Part::Disk);
}

#[test]
fn a_gap_of_an_hour_leaves_the_minute_after_it_to_be_judged_alone() {
    let hour = [seconds(0, 60, imports), seconds(3700, 3703, |_| {})].concat();
    assert_eq!(why(&hour, &Why::Fine), Why::Fine);
    let again = [seconds(0, 60, imports), seconds(3700, 3740, imports)].concat();
    assert_eq!(because(why(&again, &Why::Fine)).lasts, Duration::from_secs(39));
}
