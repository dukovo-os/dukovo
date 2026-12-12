// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The backlight logic's tests.

use crate::choice::{Because, Named, Pick, Video, choose};
use crate::levels::{Answer, LEVELS_MAX, Levels};
use crate::pwm::{CTL1_ENABLE, Pch, Pwm, pch_family};

fn levels(entries: &[u64]) -> Levels {
    Levels::from_list(entries.iter().map(|&entry| Some(entry))).unwrap()
}

/// The `_BCL` of the boot test's SSDT.
const SSDT_BCL: [u64; 10] = [80, 40, 30, 10, 20, 20, 40, 60, 80, 100];

#[test]
fn levels_are_the_entries_after_the_first_two_sorted_without_repeats() {
    assert_eq!(levels(&SSDT_BCL).as_slice(), [10, 20, 30, 40, 60, 80, 100]);
}

#[test]
fn the_first_two_entries_are_not_levels_even_when_the_list_has_them_again() {
    assert_eq!(levels(&[100, 50, 100, 50, 0]).as_slice(), [0, 50, 100]);
    assert_eq!(levels(&[100, 50, 0, 100]).as_slice(), [0, 100]);
}

#[test]
fn a_list_of_two_entries_has_no_levels() {
    let two = levels(&[100, 50]);
    assert!(two.is_empty());
    assert!(!two.is_usable());
}

#[test]
fn a_list_of_fewer_than_two_entries_has_no_levels() {
    assert!(levels(&[100]).is_empty());
    assert!(levels(&[]).is_empty());
}

#[test]
fn a_list_of_three_entries_has_one_level_which_is_not_enough_to_dim_by() {
    let one = levels(&[100, 50, 70]);
    assert_eq!(one.as_slice(), [70]);
    assert!(!one.is_usable());
}

#[test]
fn a_list_in_descending_order_is_sorted() {
    assert_eq!(levels(&[90, 20, 100, 80, 60, 40, 20, 0]).as_slice(), [0, 20, 40, 60, 80, 100]);
}

#[test]
fn an_entry_that_is_not_an_integer_or_too_large_to_be_a_level_is_left_out() {
    let entries = [Some(50), Some(50), None, Some(10), Some(70_000), Some(30)];
    let found = Levels::from_list(entries.into_iter()).unwrap();
    assert_eq!(found.as_slice(), [10, 30]);
}

#[test]
fn a_list_of_more_distinct_levels_than_are_kept_has_none_to_use() {
    let many = (0..=LEVELS_MAX as u64 + 2).map(Some);
    assert_eq!(Levels::from_list(many), None);
    let exactly = (0..LEVELS_MAX as u64 + 2).map(Some);
    assert_eq!(Levels::from_list(exactly).unwrap().len(), LEVELS_MAX);
}

#[test]
fn repeats_do_not_count_toward_the_most_levels_kept() {
    let repeated = (0..1000).map(|n| Some(n % 5 + 1));
    assert_eq!(Levels::from_list(repeated).unwrap().len(), 5);
}

#[test]
fn a_level_is_found_by_its_index_and_an_index_by_its_level() {
    let found = levels(&SSDT_BCL);
    assert_eq!(found.index_of(60), Some(4));
    assert_eq!(found.index_of(50), None);
    assert_eq!(found.level_at(4), Some(60));
    assert_eq!(found.level_at(7), None);
}

#[test]
fn a_level_the_list_does_not_hold_is_taken_for_the_nearest() {
    let found = levels(&SSDT_BCL);
    assert_eq!(found.nearest_index(62), Some(4));
    assert_eq!(found.nearest_index(70), Some(4));
    assert_eq!(found.nearest_index(71), Some(5));
    assert_eq!(found.nearest_index(0), Some(0));
    assert_eq!(found.nearest_index(255), Some(6));
    assert_eq!(found.nearest_index(1_000_000), Some(6));
}

#[test]
fn the_check_of_bqc_sets_the_brightest_level_unless_bqc_already_said_it() {
    let found = levels(&SSDT_BCL);
    assert_eq!(found.test_level(60), Some(100));
    assert_eq!(found.test_level(100), Some(10));
}

#[test]
fn the_check_of_bqc_does_not_set_the_level_its_place_could_be_taken_for() {
    let found = levels(&SSDT_BCL);
    // 100 is the eighth of 30, 10, 20, 20, 40, 60, 80, 100: place 7.
    assert_eq!(found.test_level(7), Some(10));
    assert_eq!(found.test_level(6), Some(100));
}

#[test]
fn there_is_no_check_of_bqc_for_fewer_than_two_levels() {
    assert_eq!(levels(&[100, 50, 70]).test_level(70), None);
}

#[test]
fn a_bqc_that_answers_the_level_set_answers_levels() {
    assert_eq!(levels(&SSDT_BCL).answer_for(100, 100), Some(Answer::Level));
}

#[test]
fn a_bqc_that_answers_an_index_answers_places_in_bcl() {
    // In the firmware's order after the first two, 100 is at place 7 and
    // 10 at place 1, as Linux counts them.
    assert_eq!(levels(&SSDT_BCL).answer_for(100, 7), Some(Answer::Index));
    assert_eq!(levels(&SSDT_BCL).answer_for(10, 1), Some(Answer::Index));
}

#[test]
fn a_bqc_that_says_neither_does_not_follow_bcm() {
    // It still says what it said before: the level of the panel at start.
    assert_eq!(levels(&SSDT_BCL).answer_for(100, 60), None);
    assert_eq!(levels(&SSDT_BCL).answer_for(100, 5), None);
    // 100's index among the sorted levels is no place in `_BCL` of it.
    assert_eq!(levels(&SSDT_BCL).answer_for(100, 6), None);
}

#[test]
fn a_value_that_is_a_level_and_an_index_is_taken_for_the_level() {
    let identity = levels(&[100, 50, 0, 1, 2, 3, 4]);
    assert_eq!(identity.answer_for(3, 3), Some(Answer::Level));
}

#[test]
fn what_a_level_bqc_says_is_read_as_the_nearest_level() {
    let found = levels(&SSDT_BCL);
    assert_eq!(found.index_from_answer(Answer::Level, 60), Some(4));
    assert_eq!(found.index_from_answer(Answer::Level, 58), Some(4));
}

#[test]
fn what_an_index_bqc_says_is_the_level_at_that_place_in_bcl() {
    let found = levels(&SSDT_BCL);
    // Place 4 is 40, the fourth level; place 0 is 30; place 7 is 100.
    assert_eq!(found.index_from_answer(Answer::Index, 4), Some(3));
    assert_eq!(found.index_from_answer(Answer::Index, 0), Some(2));
    assert_eq!(found.index_from_answer(Answer::Index, 7), Some(6));
    assert_eq!(found.index_from_answer(Answer::Index, 8), None);
}

#[test]
fn a_pwm_the_firmware_left_on_has_its_period_as_the_most_and_its_duty_as_the_level() {
    let pwm = Pwm::decode(CTL1_ENABLE, 0x1234_0456).unwrap();
    assert_eq!(pwm.max_brightness(), 0x1234);
    assert_eq!(pwm.brightness(), 0x0456);
}

#[test]
fn a_pwm_that_is_off_is_not_used_whatever_the_registers_hold() {
    assert_eq!(Pwm::decode(0, 0x1234_0456), None);
    assert_eq!(Pwm::decode(CTL1_ENABLE - 1, 0x1234_0456), None);
}

#[test]
fn a_pwm_with_no_period_is_not_used_though_it_is_on() {
    assert_eq!(Pwm::decode(CTL1_ENABLE, 0x0000_0456), None);
    assert_eq!(Pwm::decode(CTL1_ENABLE, 0), None);
}

#[test]
fn other_bits_of_the_first_register_do_not_change_what_the_pwm_says() {
    // Bit 29 is the polarity, which the kernel leaves alone.
    let pwm = Pwm::decode(CTL1_ENABLE | 1 << 29 | 0x1F, 0x0100_0010).unwrap();
    assert_eq!((pwm.max_brightness(), pwm.brightness()), (0x100, 0x10));
}

#[test]
fn a_pwm_at_its_full_period_decodes() {
    let pwm = Pwm::decode(CTL1_ENABLE, 0xFFFF_FFFF).unwrap();
    assert_eq!((pwm.max_brightness(), pwm.brightness()), (0xFFFF, 0xFFFF));
}

#[test]
fn a_new_duty_changes_only_the_low_half_of_the_second_register() {
    let ctl2 = 0x1234_0456;
    let pwm = Pwm::decode(CTL1_ENABLE, ctl2).unwrap();
    assert_eq!(pwm.ctl2_for(ctl2, 0x0100), Some(0x1234_0100));
    assert_eq!(pwm.ctl2_for(ctl2, 0), Some(0x1234_0000));
    assert_eq!(pwm.ctl2_for(ctl2, 0x1234), Some(0x1234_1234));
}

#[test]
fn a_duty_above_the_period_is_refused() {
    let ctl2 = 0x1234_0456;
    let pwm = Pwm::decode(CTL1_ENABLE, ctl2).unwrap();
    assert_eq!(pwm.ctl2_for(ctl2, 0x1235), None);
    assert_eq!(pwm.ctl2_for(ctl2, 0x1_0000), None);
}

#[test]
fn the_pch_families_are_told_by_the_isa_bridges_device_id() {
    assert_eq!(pch_family(0x9D48), Some(Pch::SunrisePoint));
    assert_eq!(pch_family(0xA143), Some(Pch::SunrisePoint));
    assert_eq!(pch_family(0xA282), Some(Pch::KabyPoint));
    assert_eq!(pch_family(0x9D84), Some(Pch::CannonPoint));
    assert_eq!(pch_family(0xA304), Some(Pch::CannonPoint));
}

#[test]
fn each_range_of_pch_ids_holds_its_first_and_last_id() {
    for (first, last, family) in [
        (0x9D00, 0x9D7F, Pch::SunrisePoint),
        (0xA100, 0xA17F, Pch::SunrisePoint),
        (0xA280, 0xA2FF, Pch::KabyPoint),
        (0x9D80, 0x9DFF, Pch::CannonPoint),
        (0xA300, 0xA37F, Pch::CannonPoint),
    ] {
        assert_eq!(pch_family(first), Some(family), "{first:#x}");
        assert_eq!(pch_family(last), Some(family), "{last:#x}");
        assert_ne!(pch_family(first - 1), Some(family), "{:#x}", first - 1);
        assert_ne!(pch_family(last + 1), Some(family), "{:#x}", last + 1);
    }
}

#[test]
fn an_older_or_other_pch_has_no_such_controller() {
    // Earlier generations' bridges, IDs just past the ranges and one that is no PCH's.
    for id in [0x8C4F, 0x9CC3, 0x3B00, 0x1C4F, 0x3482, 0xA082, 0x0601, 0xA380, 0xA400] {
        assert_eq!(pch_family(id), None, "{id:#x}");
    }
}

#[test]
fn native_is_chosen_whenever_the_panel_pwm_is_found() {
    for video in [Video::Absent, Video::FewLevels, Video::Stuck, Video::Works] {
        let decision = choose(true, video, None);
        assert_eq!((decision.pick, decision.because), (Pick::Native, Because::PwmFound));
    }
}

#[test]
fn acpi_video_is_chosen_without_a_panel_pwm_when_its_levels_and_bqc_work() {
    let decision = choose(false, Video::Works, None);
    assert_eq!((decision.pick, decision.because), (Pick::Video, Because::VideoWorks));
}

#[test]
fn no_backlight_is_chosen_when_bqc_does_not_move_after_the_first_bcm() {
    let decision = choose(false, Video::Stuck, None);
    assert_eq!((decision.pick, decision.because), (Pick::Nothing, Because::Stuck));
}

#[test]
fn no_backlight_is_chosen_when_bcl_has_fewer_than_two_levels() {
    let decision = choose(false, Video::FewLevels, None);
    assert_eq!((decision.pick, decision.because), (Pick::Nothing, Because::FewLevels));
}

#[test]
fn no_backlight_is_chosen_without_a_video_bus() {
    let decision = choose(false, Video::Absent, None);
    assert_eq!((decision.pick, decision.because), (Pick::Nothing, Because::NothingFound));
}

#[test]
fn the_command_line_can_name_acpi_video_where_the_panel_pwm_is_found() {
    let decision = choose(true, Video::Works, Some(Named::Video));
    assert_eq!(decision.pick, Pick::Video);
}

#[test]
fn the_command_line_can_name_acpi_video_though_bqc_does_not_move() {
    let decision = choose(false, Video::Stuck, Some(Named::Video));
    assert_eq!((decision.pick, decision.because), (Pick::Video, Because::Named(Named::Video)));
}

#[test]
fn the_command_line_cannot_name_acpi_video_without_levels() {
    for video in [Video::Absent, Video::FewLevels] {
        let decision = choose(false, video, Some(Named::Video));
        assert_eq!(decision.pick, Pick::Nothing);
        assert_eq!(decision.because, Because::NamedAbsent(Named::Video));
    }
}

#[test]
fn the_command_line_can_name_the_panel_pwm_where_acpi_video_works_too() {
    let decision = choose(true, Video::Works, Some(Named::Native));
    assert_eq!((decision.pick, decision.because), (Pick::Native, Because::Named(Named::Native)));
}

#[test]
fn the_command_line_cannot_name_a_panel_pwm_that_is_not_there() {
    let decision = choose(false, Video::Works, Some(Named::Native));
    assert_eq!(decision.pick, Pick::Nothing);
    assert_eq!(decision.because, Because::NamedAbsent(Named::Native));
}

#[test]
fn every_reason_reads_as_one_line() {
    use core::fmt::Write;
    let all = [
        Because::PwmFound,
        Because::VideoWorks,
        Because::Named(Named::Video),
        Because::Named(Named::Native),
        Because::NamedAbsent(Named::Video),
        Because::NamedAbsent(Named::Native),
        Because::NothingFound,
        Because::FewLevels,
        Because::Stuck,
    ];
    for because in all {
        let mut line = std::string::String::new();
        write!(line, "{because}").unwrap();
        assert!(!line.is_empty() && !line.contains('\n'), "{because:?}");
    }
}
