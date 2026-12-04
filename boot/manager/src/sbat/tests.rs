// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;

const HEADER: &str =
    "sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md\n";

/// A startup image whose `.sbat` is `text`, or one with none.
fn image(text: Option<&str>) -> Vec<u8> {
    let sections: Vec<(&str, &[u8])> =
        text.map(|text| (".sbat", text.as_bytes())).into_iter().collect();
    pe::with_sections(&pe::test_stub(), &sections).unwrap()
}

fn stub_line(generation: u32) -> String {
    format!("{HEADER}dukovo-stub,{generation},Dukovo,dukovo-stub,1.2.0,https://dukovo.org\n")
}

#[test]
fn an_image_below_the_level_is_revoked_and_one_at_it_or_above_starts() {
    for secure_boot in [false, true] {
        let revoked = image(Some(&stub_line(1)));
        assert_eq!(check(&revoked, 2, secure_boot), Err(Refusal::Revoked));
        assert_eq!(check(&revoked, 1, secure_boot), Ok(()));
        assert_eq!(check(&revoked, 0, secure_boot), Ok(()));
        assert_eq!(check(&image(Some(&stub_line(0))), 1, secure_boot), Err(Refusal::Revoked));
        assert_eq!(check(&image(Some(&stub_line(5))), 4, secure_boot), Ok(()));
    }
}

#[test]
fn an_image_with_no_readable_generation_starts_only_with_secure_boot_off() {
    let unreadable = [
        image(None),
        image(Some("not a sbat section\n")),
        image(Some(&format!("{HEADER}dukovo-stub,x,Dukovo,dukovo-stub,1,u\n"))),
        image(Some(HEADER)),
        image(Some(&format!("{HEADER}grub,3,GNU,grub,2.12,u\n"))),
        b"not a PE file".to_vec(),
    ];
    for bytes in &unreadable {
        assert_eq!(check(bytes, 1, true), Err(Refusal::Unreadable));
        assert_eq!(check(bytes, 1, false), Ok(()));
    }
}

#[test]
fn the_line_of_another_component_does_not_stand_in_for_the_stub() {
    let text = format!("{HEADER}other,9,V,p,1,u\ndukovo-stub,1,Dukovo,dukovo-stub,1.2.0,u\n");
    assert_eq!(check(&image(Some(&text)), 2, true), Err(Refusal::Revoked));
}

#[test]
fn a_refusal_says_the_words_of_its_reason() {
    assert_eq!(Refusal::Revoked.text(), "revoked: this version's startup image has a known flaw");
    assert_ne!(Refusal::Unreadable.text(), Refusal::Revoked.text());
}

#[test]
fn the_level_is_the_higher_of_the_minimum_and_the_variable() {
    assert_eq!(level(1, None), 1);
    assert_eq!(level(1, Some(&3u32.to_le_bytes())), 3);
    assert_eq!(level(4, Some(&3u32.to_le_bytes())), 4);
    assert_eq!(level(0, None), 0);
}

#[test]
fn a_variable_that_is_not_four_bytes_holds_no_level() {
    for bytes in [&[][..], &[9][..], &[9, 0, 0][..], &[9, 0, 0, 0, 0][..]] {
        assert_eq!(level(1, Some(bytes)), 1);
        assert_eq!(raised(1, Some(bytes)), Some(1u32.to_le_bytes()));
    }
}

#[test]
fn the_variable_is_raised_only_when_it_is_lower() {
    assert_eq!(raised(2, None), Some([2, 0, 0, 0]));
    assert_eq!(raised(2, Some(&1u32.to_le_bytes())), Some([2, 0, 0, 0]));
    assert_eq!(raised(2, Some(&2u32.to_le_bytes())), None);
    assert_eq!(raised(2, Some(&7u32.to_le_bytes())), None);
    assert_eq!(raised(0, None), None);
}

#[test]
fn the_built_in_minimum_is_a_number_the_check_takes() {
    let image = image(Some(&stub_line(MIN_STUB_GENERATION)));
    assert_eq!(check(&image, MIN_STUB_GENERATION, true), Ok(()));
}

#[test]
fn an_image_is_revoked_when_any_stub_line_is_below_the_level() {
    let text = format!("{HEADER}dukovo-stub,3,D,p,1,u\ndukovo-stub,1,D,p,1,u\n");
    assert_eq!(check(&image(Some(&text)), 2, false), Err(Refusal::Revoked));
}
