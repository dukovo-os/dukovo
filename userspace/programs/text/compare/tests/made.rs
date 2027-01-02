// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Places that the person makes of what was settled without them.

#![forbid(unsafe_code)]

mod common;

use common::{Chance, Triple, triple};
use text_compare::{
    Answer, Kind, Merge, Rule, Rules, Side, State, Structure, Structures, TextSoFar, carry,
};

const SEEDS: std::ops::Range<u64> = 20_000..22_000;

fn merged(base: &str, one: &str, other: &str) -> Merge {
    Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL)
}

/// The one side moved a function below the others and the other changed a line
/// of it, which a rule brings together.
fn moved() -> Merge {
    let near = "fn near(a: Place) {\n    let all = list(a);\n    sort(all);\n    first(all)\n}\n";
    let rest = "\nfn main() {\n    run();\n}\n\nfn ship() {\n    sail();\n}\n";
    let one = format!("{}\n{near}", &rest[1..]);
    let other = format!("{}{rest}", near.replace("sort(all)", "sort(all, a)"));
    let mut merge = merged(&format!("{near}{rest}"), &one, &other);
    let none = || Structure { lists: Vec::new(), errors: 0 };
    let structures = Structures { base: none(), one: none(), other: none() };
    merge.use_structure(&structures, &Rules::ALL, |_| 0);
    assert_eq!(merge.state(0), &State::Filled { by: Rule::Moved, look_over: true });
    merge
}

#[test]
fn a_region_that_one_side_changed_becomes_a_place_with_that_side_as_its_answer() {
    let mut merge = merged("a\nb\nc\nd\ne\n", "a\nB\nc\nd\ne\n", "a\nb\nc\nd\nE\n");
    assert_eq!(merge.places(), 0);
    assert_eq!((merge.make_place(3), merge.make_place(1)), (0, 0), "the one above comes first");
    assert_eq!(
        (merge.state(0), merge.state(1)),
        (&State::Answered(Answer::One), &State::Answered(Answer::Other))
    );
    assert_eq!((merge.region_of(0), merge.region_of(1)), (1, 3));
    assert_eq!(merge.regions()[3].kind, Kind::Place(1));
    assert_eq!((merge.made_of(0), merge.made_of(1)), (Some(Kind::One), Some(Kind::Other)));
    assert_eq!(merge.result().unwrap(), b"a\nB\nc\nd\nE\n");

    merge.answer(1, Answer::One);
    assert_eq!(merge.result().unwrap(), b"a\nB\nc\nd\ne\n");
    merge.unmake_place(0);
    assert_eq!((merge.places(), merge.region_of(0)), (1, 3));
    assert_eq!((merge.regions()[1].kind, merge.regions()[3].kind), (Kind::One, Kind::Place(0)));
}

#[test]
fn a_place_that_a_rule_filled_in_keeps_its_text_as_the_persons_answer() {
    let mut merge = merged("moon 1\nship 1\n", "moon 2\nship 1\n", "moon 1\nship 2\n");
    let mut words = merged("near(1, 2)\n", "near(3, 2)\n", "near(1, 4)\n");
    for merge in [&mut merge, &mut words] {
        let before = merge.text_so_far();
        let filled = merge.state(0).clone();
        assert!(matches!(filled, State::Filled { .. }), "{filled:?}");
        assert_eq!(merge.make_place(merge.region_of(0)), 0);
        assert!(matches!(merge.state(0), State::Answered(_)));
        assert_eq!(merge.text_so_far(), before);
        merge.unmake_place(0);
        assert!(matches!(merge.state(0), State::Answered(_)), "it was a place before");
        merge.put_back(0, filled.clone());
        assert_eq!((merge.state(0), merge.text_so_far()), (&filled, before));
    }
    assert_eq!(words.make_place(0), 0);
    assert_eq!(words.state(0), &State::Answered(Answer::Both { one_first: true }));
}

#[test]
fn lines_that_a_rule_carried_away_stay_there_when_the_person_takes_over() {
    let merge = moved();
    let before = merge.text_so_far();
    assert!(String::from_utf8_lossy(&before.text).contains("sort(all, a)"));
    let (from, to) = (merge.region_of(0), merge.moved_to(0).unwrap());
    for region in [from, to] {
        let mut merge = merge.clone();
        let place = merge.make_place(region);
        assert_eq!(merge.text_so_far(), before);
        assert!(matches!(merge.state(place), State::Answered(_)));
        for region in 0..merge.regions().len() {
            let text = &before.text[before.regions[region].clone()];
            assert_eq!(&*merge.text_of_region(region), text);
        }
    }
}

#[test]
fn a_state_is_put_back_only_where_its_rule_filled_the_place_in() {
    let mut merge = merged("a\n", "b\n", "c\n");
    assert_eq!(merge.state(0), &State::Open);
    merge.put_back(0, State::Answered(Answer::Other));
    assert_eq!(merge.result().unwrap(), b"c\n");
    merge.put_back(0, State::Filled { by: Rule::Words, look_over: false });
    assert_eq!(merge.state(0), &State::Open);
}

#[test]
fn a_place_that_the_person_made_goes_along_to_another_merge() {
    let (base, one, other) = ("a\nb\nc\nd\ne\n", "a\nB\nc\nd\ne\n", "a\nb\nc\nd\nE\n");
    let mut merge = merged(base, one, other);
    let place = merge.make_place(3);
    merge.answer(place, Answer::Typed(b"mine\n".to_vec()));
    let mut again =
        merged(&format!("new\n{base}"), &format!("new\n{one}"), &format!("new\n{other}"));
    assert_eq!(carry(&merge, &mut again), 0);
    assert_eq!(again.result().unwrap(), b"new\na\nB\nc\nd\nmine\n");
    assert_eq!(again.made_of(0), Some(Kind::Other));
}

#[test]
fn making_and_unmaking_places_changes_no_text() {
    for (seed, Triple { base, one, other }) in SEEDS.zip(SEEDS.map(triple)) {
        let mut chance = Chance::new(seed);
        let merge = Merge::new(&base, &one, &other, &Rules::ALL);
        let TextSoFar { text, regions } = merge.text_so_far();
        let mut changed = merge.clone();
        let mut made = Vec::new();
        for _ in 0..4.min(merge.regions().len()) {
            let region = chance.below(merge.regions().len());
            let was = matches!(changed.regions()[region].kind, Kind::Place(_));
            let place = changed.make_place(region);
            assert_eq!(changed.region_of(place), region);
            made.extend((!was).then_some(region));
        }
        // A place without an answer shows what was before, which stays so.
        assert_eq!(
            changed.text_so_far(),
            TextSoFar { text: text.clone(), regions: regions.clone() }
        );
        for (number, region) in changed.regions().iter().enumerate() {
            assert_eq!(&*changed.text_of_region(number), &text[regions[number].clone()]);
            if let Kind::Place(place) = region.kind {
                assert_eq!(changed.region_of(place), number);
            }
        }
        while let Some(region) = made.pop() {
            let Kind::Place(place) = changed.regions()[region].kind else { panic!("a place") };
            changed.unmake_place(place);
        }
        assert_eq!(changed.regions(), merge.regions());
        assert_eq!(changed.lines(Side::Base, 0..0), b"");
    }
}
