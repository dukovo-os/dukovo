// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The conformance cases of section 27.5 of the design: the bytes each value
//! has in every language, and what a reader refuses.

use std::fmt::Debug;
use std::time::Duration;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Vector};

use super::{DecodeError, EncodeError, In, Out, Value, read_with, write_with};
use crate::layout::Transform;
use crate::rng::Rng;
use crate::time::{Date, HourCycle, Time, TimeZone, Weekday};
use crate::{CommandArg, DateTime, Decimal, Keys, QueryValue, RelativePath, Url};

#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
struct WireId(u64);

#[derive(Clone, Copy, Debug, PartialEq, QueryValue)]
enum WireOrder {
    Title,
    DateChanged,
}

#[derive(Clone, Debug, PartialEq, CommandArg)]
struct WireRange {
    first_note: WireId,
    label: Option<String>,
    wide_range: f64,
}

#[derive(Clone, Debug, PartialEq, QueryValue)]
enum WireRow {
    Nothing,
    Note { id: WireId, order: WireOrder },
    Folder { rows: Vec<WireRow> },
}

/// What a record of an older or a newer version holds.
#[derive(Clone, Debug, PartialEq, CommandArg)]
struct WireOld {
    a: u8,
}

#[derive(Clone, Debug, PartialEq, CommandArg)]
struct WireInner {
    on: bool,
    names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, QueryValue)]
struct WireNew {
    a: u8,
    count: i64,
    share: f32,
    text: String,
    choice: Option<WireOrder>,
    inner: WireInner,
    pair: (u8, bool),
}

fn write<T: Value>(value: &T) -> Result<Vec<u8>, EncodeError> {
    write_with(|to| value.write(to))
}

fn read<T: Value>(bytes: &[u8]) -> Result<T, DecodeError> {
    read_with(bytes, |from| T::read(from))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"))
}

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<char> = text.chars().filter(|digit| !digit.is_whitespace()).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(&pair.iter().collect::<String>(), 16).unwrap())
        .collect()
}

/// `value` is these bytes, and they are `value`.
#[track_caller]
fn is<T: Value + PartialEq + Debug>(value: &T, encoded: &str) {
    assert_eq!(hex(&write(value).unwrap()), encoded.replace(' ', ""), "{value:?}");
    assert_eq!(read::<T>(&unhex(encoded)).as_ref(), Ok(value));
}

#[track_caller]
fn refused<T: Value + Debug>(encoded: &str) -> DecodeError {
    read::<T>(&unhex(encoded)).unwrap_err()
}

#[test]
fn an_integer_is_as_short_as_it_can_be_whatever_its_type() {
    is(&0_u8, "00");
    is(&23_u64, "17");
    is(&24_i32, "1818");
    is(&255_u8, "18ff");
    is(&256_u128, "190100");
    is(&65_536_u32, "1a00010000");
    is(&4_294_967_296_u64, "1b0000000100000000");
    is(&u64::MAX, "1bffffffffffffffff");
    is(&-1_i8, "20");
    is(&-24_i128, "37");
    is(&-25_i64, "3818");
    is(&i64::MIN, "3b7fffffffffffffff");
}

#[test]
fn an_integer_past_64_bits_is_a_bignum() {
    is(&(u128::from(u64::MAX) + 1), "c249 010000000000000000");
    is(&u128::MAX, "c250 ffffffffffffffffffffffffffffffff");
    is(&-(i128::from(u64::MAX) + 1), "3bffffffffffffffff");
    is(&-(i128::from(u64::MAX) + 2), "c349 010000000000000000");
    is(&i128::MIN, "c350 7fffffffffffffffffffffffffffffff");
}

#[test]
fn a_float_keeps_the_width_of_its_type_and_has_one_zero() {
    is(&1.0_f64, "fb3ff0000000000000");
    is(&1.0_f32, "fa3f800000");
    is(&f64::INFINITY, "fb7ff0000000000000");
    assert_eq!(write(&-0.0_f64), write(&0.0_f64));
    assert_eq!(write(&-0.0_f32), write(&0.0_f32));
    assert_eq!(refused::<f64>("fb8000000000000000"), DecodeError::NotTheEncoding("-0.0"));
    assert_eq!(refused::<f64>("f93c00"), DecodeError::Expected("a 64-bit float"));
    assert_eq!(refused::<f64>("fa3f800000"), DecodeError::Expected("a 64-bit float"));
    assert_eq!(refused::<f32>("fb3ff0000000000000"), DecodeError::Expected("a 32-bit float"));
    assert_eq!(refused::<f64>("01"), DecodeError::Expected("a 64-bit float"));
}

#[test]
fn nan_has_no_encoding() {
    assert_eq!(write(&f64::NAN), Err(EncodeError::NotANumber));
    assert_eq!(write(&vec![Some(f32::NAN)]), Err(EncodeError::NotANumber));
    assert_eq!(refused::<f64>("fb7ff8000000000000"), DecodeError::NotTheEncoding("NaN"));
    assert_eq!(refused::<f32>("fa7fc00000"), DecodeError::NotTheEncoding("NaN"));
    assert!((1_u8, vec![Some(f64::NAN)]).holds_nan());
    let range = WireRange { first_note: WireId(1), label: None, wide_range: f64::NAN };
    assert!(range.holds_nan());
    assert!(!WireRange { wide_range: 0.5, ..range }.holds_nan());
}

#[test]
fn text_a_letter_and_what_is_written_as_text() {
    is(&String::new(), "60");
    is(&"é".to_owned(), "62c3a9");
    is(&'n', "616e");
    is(&true, "f5");
    is(&false, "f4");
    is(&Decimal::parse("12.50").unwrap(), "6531322e3530");
    is(&Url::parse("https://a.b").unwrap(), "6b 68747470733a2f2f612e62");
    is(&Weekday::Friday, "66467269646179");
    is(&RelativePath::new("a/b").unwrap(), "63612f62");
    assert!(read::<TimeZone>(&unhex("63612f62")).is_err());
    assert_eq!(refused::<String>("61ff"), DecodeError::NotTheEncoding("text that is not UTF-8"));
    assert!(matches!(refused::<char>("626e6e"), DecodeError::Other(_)));
}

#[test]
fn dates_times_and_durations_are_counts() {
    is(&Date::new(1970, 1, 1).unwrap(), "00");
    is(&Date::new(1969, 12, 31).unwrap(), "20");
    is(&Date::new(2026, 12, 9).unwrap(), "19513c");
    is(&Date::new(-9999, 1, 1).unwrap(), "3a0042b482");
    is(&Time::MIDNIGHT, "00");
    is(&Time::new(0, 0).with_second(1), "1a3b9aca00");
    is(&Duration::from_millis(1), "1a000f4240");
    let begun: DateTime = "1970-01-01T00:00:01Z".parse().unwrap();
    is(&begun, "1a3b9aca00");
    let before: DateTime = "1969-12-31T23:59:59.999999999Z".parse().unwrap();
    is(&before, "20");
    let far: DateTime = "9000-01-01T00:00:00Z".parse().unwrap();
    assert_eq!(read(&write(&far).unwrap()), Ok(far));
    assert_eq!(read(&write(&Duration::MAX).unwrap()), Ok(Duration::MAX));
}

#[test]
fn a_count_that_is_no_date_or_time_is_refused() {
    let not_a = |what: &str| DecodeError::Other(format!("not a {what}"));
    assert_eq!(refused::<Date>("1b7fffffffffffffff"), not_a("date"));
    assert_eq!(refused::<Time>("01"), not_a("time"));
    assert_eq!(refused::<Time>("20"), not_a("time"));
    assert_eq!(refused::<Time>(&hex(&write(&86_400_000_000_000_u64).unwrap())), not_a("time"));
    assert_eq!(refused::<DateTime>(&hex(&write(&i128::MAX).unwrap())), not_a("date-time"));
    assert!(read::<Duration>(&write(&u128::MAX).unwrap()).is_err());
    assert!(read::<Duration>(&unhex("20")).is_err());
}

#[test]
fn an_option_is_null_or_the_value() {
    is(&None::<u8>, "f6");
    is(&Some(7_u8), "07");
    is(&vec![Some(1_u8), None], "8201f6");
    assert_eq!(write(&Some(None::<u8>)), Err(EncodeError::OptionInOption));
    assert_eq!(refused::<u8>("f6"), DecodeError::Expected("an integer"));
}

#[test]
fn lists_keys_and_tuples_are_arrays() {
    is(&Vec::<u8>::new(), "80");
    is(&Keys::from([WireId(1), WireId(2)]), "820102");
    is(&(7_u8, "a".to_owned(), true), "830761 61f5");
    assert_eq!(refused::<(u8, u8)>("83010203"), DecodeError::Expected("a shorter list"));
    assert!(matches!(refused::<(u8, u8)>("8101"), DecodeError::Other(_)));
    assert_eq!(refused::<Vec<u8>>("8201"), DecodeError::CutShort);
    assert_eq!(refused::<Vec<u8>>("9bffffffffffffffff01"), DecodeError::CutShort);
}

#[test]
fn an_enum_is_its_variant_s_name_and_a_record_a_map_in_the_order_of_its_keys() {
    is(&WireOrder::DateChanged, "6c 646174652d6368616e676564");
    is(
        &WireRange { first_note: WireId(u64::MAX), label: None, wide_range: 1.0 },
        // `label`, `first-note`, `wide-range`: a shorter name goes first.
        "a3 656c6162656c f6 6a66697273742d6e6f7465 1bffffffffffffffff \
         6a776964652d72616e6765 fb3ff0000000000000",
    );
    is(&WireRow::Nothing, "67 6e6f7468696e67");
    is(
        &WireRow::Note { id: WireId(1), order: WireOrder::Title },
        "a1 646e6f7465 a2 626964 01 656f72646572 65 7469746c65",
    );
    is(
        &WireRow::Folder { rows: vec![WireRow::Nothing] },
        "a1 66666f6c646572 a1 64726f7773 81 67 6e6f7468696e67",
    );
    assert!(matches!(refused::<WireOrder>("6161"), DecodeError::Other(_)));
    assert!(matches!(refused::<WireRow>("646e6f7465"), DecodeError::Other(_)));
    let with_fields = "a1 67 6e6f7468696e67 a0";
    assert_eq!(refused::<WireRow>(with_fields), DecodeError::Expected("a variant without fields"));
}

#[test]
fn a_color_is_its_text_and_a_point_a_record_in_every_form() {
    is(&Color::rgb8(0x1e, 0x90, 0xff), "67 23316539306666");
    is(&Point { x: 1.0, y: 0.0 }, "a2 6178 fb3ff0000000000000 6179 fb0000000000000000");
    is_json(&Color::rgb8(0x1e, 0x90, 0xff), r##""#1e90ff""##);
    is_json(&Vector { x: 1.0, y: -0.5 }, r#"{"x":1.0,"y":-0.5}"#);
    let turned = Transform { offset: Vector { x: 1.0, y: 2.0 }, scale: 2.0, rotation: 90.0 };
    is_json(&turned, r#"{"offset":{"x":1.0,"y":2.0},"scale":2.0,"rotation":90.0}"#);
    assert_eq!(read(&write(&turned).unwrap()), Ok(turned));
    assert!(Transform { rotation: f64::NAN, ..turned }.holds_nan());
    assert!(read::<Color>(&unhex("6161")).is_err());
}

/// What a person may write for a value besides the text that DukUI writes.
fn has_one_text<T: Value + PartialEq + Debug>(one: &str, others: &[&str]) {
    let value: T = from_json(&format!("{one:?}")).unwrap();
    assert_eq!(read(&write(&one.to_owned()).unwrap()).as_ref(), Ok(&value));
    for other in others {
        assert_eq!(from_json(&format!("{other:?}")).as_ref(), Some(&value), "{other}");
        let read = read::<T>(&write(&(*other).to_owned()).unwrap());
        assert!(matches!(&read, Err(DecodeError::Other(why)) if why.contains(one)), "{read:?}");
    }
}

#[test]
fn a_value_that_is_text_has_one_text_in_the_encoding() {
    has_one_text::<Color>("#ffffff", &["#FFF", "#FFFFFF", "rgb(255 255 255)", "color(srgb 1 1 1)"]);
    has_one_text::<Decimal>("0.5", &[".5", "00.5"]);
    has_one_text::<Decimal>("0", &["-0"]);
    has_one_text::<Weekday>("Friday", &["friday"]);
    has_one_text::<HourCycle>("H23", &[]);
    has_one_text::<TimeZone>("America/Denver", &[]);
    // Equal numbers, of which the text of each keeps its places.
    let (cents, tenth) = (Decimal::new(1250, 2).unwrap(), Decimal::new(125, 1).unwrap());
    assert_eq!(cents, tenth);
    assert_ne!(write(&cents), write(&tenth));
    assert_eq!(read::<Decimal>(&write(&cents).unwrap()).unwrap().to_string(), "12.50");
}

#[test]
fn every_color_an_app_makes_reads_back() {
    let mut rng = Rng::seeded(7);
    for step in 0..2000 {
        let [red, green, blue, alpha, ..] = rng.next_u64().to_be_bytes();
        let part = |of: u8| f32::from(of) / 253.0;
        let color = match step % 3 {
            0 => Color::oklch(part(red), part(green) * 0.4, part(blue) * 360.0),
            1 => Color::srgb(part(red), part(green), part(blue)),
            _ => Color::rgb8(red, green, blue).with_alpha(part(alpha)),
        };
        assert_eq!(read(&write(&color).unwrap()), Ok(color));
    }
    // CSS has no number for these, so the nearest ones stand for them.
    let color = Color::srgb(f32::NAN, f32::INFINITY, 0.0);
    assert!(read::<Color>(&write(&color).unwrap()).is_ok());
}

#[test]
fn a_form_that_is_not_the_one_is_refused() {
    let long = DecodeError::NotTheEncoding("number in a longer form than it needs");
    for encoded in ["1817", "1900ff", "1a0000ffff", "1b00000000ffffffff", "3800", "c24101"] {
        assert_eq!(refused::<u64>(encoded), long, "{encoded}");
    }
    assert_eq!(refused::<u128>("c249000000000000000001"), long);
    assert_eq!(refused::<String>("78016e"), long);
    let open = DecodeError::NotTheEncoding("length left open");
    assert_eq!(refused::<Vec<u8>>("9f01ff"), open);
    assert_eq!(refused::<String>("7f616eff"), open);
    let order = DecodeError::NotTheEncoding("field out of order");
    assert_eq!(refused::<WireInner>("a2 656e616d6573 80 626f6e f5"), order);
    assert_eq!(refused::<WireOld>("a2 6161 01 6161 01"), order);
    assert_eq!(refused::<u8>("0101"), DecodeError::Trailing);
    assert_eq!(refused::<u8>(""), DecodeError::CutShort);
    assert_eq!(refused::<u8>("1c"), DecodeError::NotTheEncoding("such first byte"));
}

#[test]
fn a_reader_skips_a_field_it_does_not_know_and_gives_a_new_one_its_default() {
    let new = WireNew {
        a: 7,
        count: -9,
        share: 0.5,
        text: "x".to_owned(),
        choice: Some(WireOrder::Title),
        inner: WireInner { on: true, names: vec!["n".to_owned()] },
        pair: (1, true),
    };
    let encoded = write(&new).unwrap();
    assert_eq!(read::<WireNew>(&encoded), Ok(new));
    assert_eq!(read(&encoded), Ok(WireOld { a: 7 }));
    let from_old = WireNew {
        a: 7,
        count: 0,
        share: 0.0,
        text: String::new(),
        choice: None,
        inner: WireInner { on: false, names: Vec::new() },
        pair: (0, false),
    };
    assert_eq!(read(&write(&WireOld { a: 7 }).unwrap()), Ok(from_old));
}

#[test]
fn an_id_a_variant_and_a_date_have_no_default() {
    #[derive(Clone, Debug, PartialEq, CommandArg)]
    struct Due {
        on: Date,
    }

    #[derive(Clone, Debug, PartialEq, QueryValue)]
    struct Ordered {
        by: WireOrder,
    }

    assert_eq!(refused::<WireRange>("a0"), DecodeError::Missing("first-note"));
    assert_eq!(refused::<Due>("a0"), DecodeError::Missing("on"));
    assert_eq!(refused::<Ordered>("a0"), DecodeError::Missing("by"));
}

#[test]
fn a_text_that_is_parsed_and_a_transform_have_no_default() {
    /// What a record without its one field, of the type `$kind`, reads as.
    macro_rules! without {
        ($kind:ident) => {{
            #[derive(Clone, Debug, PartialEq, CommandArg)]
            struct One {
                it: $kind,
            }
            read::<One>(&unhex("a0")).map(|one| one.it)
        }};
    }

    assert_eq!(without!(Url), Err(DecodeError::Missing("it")));
    assert_eq!(without!(RelativePath), Err(DecodeError::Missing("it")));
    assert_eq!(without!(Color), Err(DecodeError::Missing("it")));
    assert_eq!(without!(Decimal), Err(DecodeError::Missing("it")));
    assert_eq!(without!(Weekday), Err(DecodeError::Missing("it")));
    // A scale of 0 would show nothing.
    assert_eq!(without!(Transform), Err(DecodeError::Missing("it")));
    assert_eq!(refused::<Transform>("a0"), DecodeError::Missing("scale"));
    assert_eq!(without!(Point), Ok(Point { x: 0.0, y: 0.0 }));
}

#[test]
fn a_tag_is_skipped_or_names_the_version_it_needs() {
    assert_eq!(read::<u8>(&unhex("da5474000107")), Ok(7));
    assert_eq!(read::<Option<u8>>(&unhex("da54740001f6")), Ok(None));
    let needs = DecodeError::Needs { major: 1, minor: 4 };
    assert_eq!(refused::<u8>("da5475010407"), needs);
    assert_eq!(needs.to_string(), "the value needs DukUI 1.4 or later");
    // In a field that this reader does not know, too.
    assert_eq!(refused::<WireOld>("a2 6161 07 6162 81da5475010407"), needs);
    assert_eq!(refused::<u8>("c107"), DecodeError::NotTheEncoding("such tag"));
}

#[test]
fn a_value_nests_only_so_deep() {
    let nest = |deep: usize| {
        (0..deep).fold(WireRow::Nothing, |row, _| WireRow::Folder { rows: vec![row] })
    };
    // Each folder is a variant, its fields and their list.
    let deepest = nest(21);
    assert_eq!(read(&write(&deepest).unwrap()), Ok(deepest));
    assert_eq!(write(&nest(22)), Err(EncodeError::TooDeep));
    let mut deep = vec![0x81; 1 << 20];
    deep.push(0x01);
    let mut unknown = unhex("a1 6162");
    unknown.extend(&deep);
    assert_eq!(read::<WireOld>(&unknown), Err(DecodeError::TooDeep));
}

#[test]
fn a_value_is_only_so_long() {
    let long = "x".repeat(super::LONGEST);
    assert_eq!(write(&long), Err(EncodeError::TooLong));
    assert_eq!(read::<String>(&vec![0; super::LONGEST + 1]), Err(DecodeError::TooLong));
}

/// `count` items, each `item`, in one list.
fn list_of(count: usize, item: u8) -> Vec<u8> {
    let head = u32::try_from(count).unwrap().to_be_bytes();
    [0x9a].into_iter().chain(head).chain(std::iter::repeat_n(item, count)).collect()
}

#[test]
fn a_value_s_lists_hold_only_so_many_items() {
    let most = super::MOST_ITEMS;
    assert_eq!(read::<Vec<bool>>(&list_of(most, 0xf5)).unwrap().len(), most);
    assert_eq!(read::<Vec<bool>>(&list_of(most + 1, 0xf5)), Err(DecodeError::TooLong));
    assert_eq!(write(&vec![true; most + 1]), Err(EncodeError::TooLong));
    assert_eq!(write(&vec![vec![true; most / 2]; 2]), Err(EncodeError::TooLong));
    // A record of no fields is one byte, and each field it is given counts:
    // here its two and the list they stand in.
    let empty = |count| read::<Vec<WireInner>>(&list_of(count, 0xa0)).map(|items| items.len());
    assert_eq!(empty(most / 3), Ok(most / 3));
    assert_eq!(empty(most / 3 + 1), Err(DecodeError::TooLong));
}

/// `value` as JSON is `json`, which is `value`.
#[track_caller]
fn is_json<T: Value + PartialEq + Debug>(value: &T, json: &str) {
    assert_eq!(serde_json::to_string(&Out(value)).unwrap(), json, "{value:?}");
    assert_eq!(from_json(json).as_ref(), Some(value));
}

fn from_json<T: Value>(json: &str) -> Option<T> {
    serde_json::from_str::<In<T>>(json).ok().map(|In(value)| value)
}

#[test]
fn json_has_64_bit_integers_as_strings_and_takes_a_number_that_fits() {
    is_json(&u64::MAX, r#""18446744073709551615""#);
    is_json(&-7_i64, r#""-7""#);
    is_json(&u128::MAX, r#""340282366920938463463374607431768211455""#);
    is_json(&7_u32, "7");
    is_json(&Keys::from([WireId(1)]), r#"["1"]"#);
    assert_eq!(from_json::<WireId>("7"), Some(WireId(7)));
    assert_eq!(from_json::<u32>("1.0"), Some(1));
    assert_eq!(from_json::<u32>(r#""7""#), Some(7));
    for refused in ["1.5", "-1", "4294967296", "1e300", r#""x""#, "null", "true"] {
        assert_eq!(from_json::<u32>(refused), None, "{refused}");
    }
}

#[test]
fn json_has_the_shortest_float_and_names_what_is_not_finite() {
    is_json(&0.1_f32, "0.1");
    is_json(&0.1_f64, "0.1");
    is_json(&f64::INFINITY, r#""Infinity""#);
    is_json(&f32::NEG_INFINITY, r#""-Infinity""#);
    assert_eq!(serde_json::to_string(&Out(&f64::NAN)).unwrap(), r#""NaN""#);
    assert!(from_json::<f64>(r#""NaN""#).unwrap().is_nan());
    assert_eq!(from_json::<f32>("1"), Some(1.0));
    assert_eq!(from_json::<f32>("1e300"), None);
}

#[test]
fn json_has_dates_times_and_durations_as_iso_8601() {
    is_json(&Date::new(2026, 12, 9).unwrap(), r#""2026-12-09""#);
    is_json(&Time::new(9, 0), r#""09:00""#);
    is_json(&Duration::from_millis(90_500), r#""PT1M30.5S""#);
    is_json(&"2026-12-08T04:58:00Z".parse::<DateTime>().unwrap(), r#""2026-12-08T04:58:00Z""#);
    assert_eq!(from_json::<Duration>(r#""-PT1S""#), None);
}

#[test]
fn json_has_a_record_a_variant_and_no_option_as_the_folder_names_them() {
    is_json(
        &WireRange { first_note: WireId(7), label: None, wide_range: 0.5 },
        r#"{"first-note":"7","label":null,"wide-range":0.5}"#,
    );
    is_json(&WireRow::Nothing, r#""nothing""#);
    is_json(
        &WireRow::Note { id: WireId(1), order: WireOrder::DateChanged },
        r#"{"note":{"id":"1","order":"date-changed"}}"#,
    );
    // A client leaves out only what may be nothing.
    let left_out = r#"{"first-note":"7","wide-range":1}"#;
    let read = WireRange { first_note: WireId(7), label: None, wide_range: 1.0 };
    assert_eq!(from_json(left_out), Some(read));
    assert_eq!(from_json::<WireOld>("{}"), None);
}

#[test]
fn a_stored_file_has_the_same_text_as_json() {
    let toml = |value: &dyn Fn() -> toml::Value| value().to_string();
    let of = |id: u64| {
        let tree = crate::stored::encode::Tree::of(&WireRange {
            first_note: WireId(id),
            label: None,
            wide_range: 0.5,
        });
        tree.unwrap().into_value()
    };
    assert_eq!(
        toml(&|| of(u64::MAX)),
        r#"{ first-note = "18446744073709551615", label = { none = true }, wide-range = 0.5 }"#
    );
}
