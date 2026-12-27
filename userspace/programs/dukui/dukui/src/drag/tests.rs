// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a drag carries and what a drop is served.

use super::{DataKind, DragData, DropOperation, Landed, PlaceAny};
use crate::clipboard::ClipboardData;
use crate::collection::Place;
use crate::layout::Point;

fn landed() -> Landed {
    Landed {
        asks: false,
        place: PlaceAny::default(),
        operation: DropOperation::Copy,
        point: Point::new(1.0, 2.0),
        in_window: Point::new(11.0, 12.0),
    }
}

#[test]
fn a_target_is_served_only_the_kinds_it_takes() {
    let data = DragData::rich("<b>sun</b>", "sun").and(DragData::own(7_u64));
    let served = data.serve(&[DataKind::Text], None, landed());
    assert_eq!(served.kinds(), [DataKind::Text]);
    assert_eq!(served.text(), Some("sun"));
    assert_eq!(served.own::<u64>(), None, "the own value was not asked for");
    assert_eq!(served.rich(), None, "the marked-up text was not asked for");
    assert_eq!((served.operation(), served.point()), (DropOperation::Copy, Point::new(1.0, 2.0)));
}

#[test]
fn data_offered_together_allows_what_both_allow_and_counts_files() {
    let files = DragData::files(["/home/a.png", "/home/b.png"].map(crate::FileRef::at));
    assert_eq!(files.how_many(), 2);
    let both = files
        .operations(&[DropOperation::Copy, DropOperation::Move])
        .and(DragData::text("two").operations(&[DropOperation::Move]));
    assert_eq!(both.allowed(), [DropOperation::Move]);
    assert_eq!(both.kinds(), [DataKind::Files, DataKind::Text]);
}

#[test]
fn later_data_is_needed_only_for_a_kind_held_nowhere_else() {
    let made = || Ok(ClipboardData::text("made"));
    let data = DragData::later(&[DataKind::Text], made).and(DragData::own(7_u64));
    assert!(!data.needs_later(&[DataKind::own::<u64>()]));
    assert!(data.needs_later(&[DataKind::Text, DataKind::own::<u64>()]));
    let served = data.serve(&[DataKind::Text], Some(ClipboardData::text("made")), landed());
    assert_eq!(served.text(), Some("made"));
}

#[test]
fn a_place_in_a_list_without_sections_reads_as_one_of_a_list_with_them() {
    let read = |place: Place<u32>| PlaceAny::of(place).get::<u32, &str>();
    assert_eq!(read(Place::Before(3)), Place::Before(3));
    assert_eq!(read(Place::On(3)), Place::On(3));
    assert_eq!(read(Place::End), Place::End);
}

#[test]
#[should_panic(expected = "but it was read as a")]
fn a_place_read_as_another_type_is_a_bug() {
    let place = PlaceAny::of(Place::<u32, ()>::Before(3));
    let _ = place.get::<u64, ()>();
}

#[test]
#[should_panic(expected = "two `later` tasks")]
fn a_drag_that_joins_two_later_tasks_is_a_bug() {
    let made = || Ok(ClipboardData::text("made"));
    let _ = DragData::later(&[DataKind::Text], made).and(DragData::later(&[DataKind::Image], made));
}
