// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person, a script or a client can give a command (section 9.4
//! of the design): every argument of a command that is not internal is a
//! [`CommandArg`], and each names its type in the commands folder, which
//! every language reads (section 27.3). The built-in types are here;
//! `#[derive(CommandArg)]` makes an app's enums, records and newtype IDs
//! one.

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Vector};

use crate::encoding::Value;
use crate::folder::{FolderType, TypeRef, Types};
use crate::layout::{Rect, Size, Transform};
use crate::task::{Report, TaskEnd};
use crate::time::{Date, HourCycle, Time, TimeZone, Weekday};
use crate::widget::KeyCode;
use crate::{Changed, DateTime, Decimal, Keys, Text, Url};

/// A value a person, a script or a client can give a command: a field of
/// a command that is not internal. Its type in the commands folder comes
/// from [`FolderType`], which `#[derive(CommandArg)]` writes with it.
///
/// A file the person chose, a password and an edit are never a record's
/// field, since only the person gives one:
///
/// ```compile_fail,E0277
/// #[derive(Clone, Debug, PartialEq, dukui::CommandArg)]
/// struct Attachment {
///     file: dukui::FileRef,
/// }
/// ```
///
/// Each field of a `#[derive(Settings)]` model is a command's value, so a
/// stored value that no person can give is not a setting:
///
/// ```compile_fail,E0277
/// #[derive(dukui::Stored, dukui::Settings, Clone, Default)]
/// #[settings(prefix = "write-prefs")]
/// struct Prefs {
///     preview: Option<dukui::FileToken>,
/// }
/// ```
///
/// The derive writes serde's traits, so a type that derives them as well
/// implements each twice:
///
/// ```compile_fail,E0119
/// #[derive(Clone, Debug, PartialEq, dukui::CommandArg, dukui::serde::Serialize)]
/// #[serde(crate = "dukui::serde")]
/// struct Name(String);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a value a person, a script or a client can give a command",
    note = "a command that carries it must be `#[command(internal)]`, or the type must derive \
            `CommandArg`"
)]
pub trait CommandArg: FolderType + Value + Clone + fmt::Debug + PartialEq + Send + 'static {}

/// A command argument that is an enum of plain variants, which a person
/// picks from (section 9.4): `#[derive(CommandArg)]` writes this for every
/// such enum, and a `choice` control lists its variants.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no choices to list",
    note = "`#[derive(CommandArg)]` on an enum of plain variants gives it its choices; a value \
            of another type takes `.of(..)` and `.label(..)` for the choices known when the app \
            runs"
)]
pub trait Choices: CommandArg {
    /// Every variant, in the order the enum declares them.
    fn all() -> &'static [Self];

    /// What the variant reads as: the message named by the enum's name
    /// and the variant's, in kebab case (`note-order-title`).
    fn label(&self) -> Text;
}

macro_rules! builtin {
    ($($kind:ty => $name:literal),* $(,)?) => {$(
        impl FolderType for $kind {
            fn folder_type(_types: &mut Types) -> TypeRef {
                TypeRef::Builtin($name)
            }
        }

        impl CommandArg for $kind {}
    )*};
}

builtin! {
    bool => "bool",
    i8 => "i8", i16 => "i16", i32 => "i32", i64 => "i64", i128 => "i128",
    u8 => "u8", u16 => "u16", u32 => "u32", u64 => "u64", u128 => "u128",
    f32 => "f32", f64 => "f64",
    String => "string",
    char => "char",
    Duration => "duration",
    DateTime => "date-time",
    Date => "date",
    Time => "time",
    TimeZone => "time-zone",
    Weekday => "weekday",
    HourCycle => "hour-cycle",
    KeyCode => "key-code",
    Decimal => "decimal",
    Url => "url",
    Color => "color",
    Point => "point",
    Vector => "vector",
    Size => "size",
    Rect => "rect",
    Transform => "transform",
}

impl<K: FolderType> FolderType for Keys<K> {
    fn folder_type(types: &mut Types) -> TypeRef {
        TypeRef::of("keys", K::folder_type(types))
    }
}

impl<K: CommandArg + Eq + Sync> CommandArg for Keys<K> {}

impl<T: FolderType> FolderType for Option<T> {
    fn folder_type(types: &mut Types) -> TypeRef {
        TypeRef::of("option", T::folder_type(types))
    }
}

impl<T: CommandArg> CommandArg for Option<T> {}

impl<T: FolderType> FolderType for Vec<T> {
    fn folder_type(types: &mut Types) -> TypeRef {
        TypeRef::of("list", T::folder_type(types))
    }
}

impl<T: CommandArg> CommandArg for Vec<T> {}

/// A range is what a control with two ends sends: the days of a date range
/// field, the low and the high of a range slider, a part of a chart. A
/// script gives its two ends, the first no later than the last.
impl<T: FolderType> FolderType for RangeInclusive<T> {
    fn folder_type(types: &mut Types) -> TypeRef {
        let end = T::folder_type(types);
        TypeRef::Tuple(vec![end.clone(), end])
    }
}

impl<T: CommandArg + PartialOrd> CommandArg for RangeInclusive<T> {}

macro_rules! tuple {
    ($($part:ident),+) => {
        impl<$($part: FolderType),+> FolderType for ($($part,)+) {
            fn folder_type(types: &mut Types) -> TypeRef {
                TypeRef::Tuple(vec![$($part::folder_type(types)),+])
            }
        }

        impl<$($part: CommandArg),+> CommandArg for ($($part,)+) {}
    };
}

tuple!(A, B);
tuple!(A, B, C);
tuple!(A, B, C, D);

/// What a sender's `.then` hands a command: the reply, or why the command
/// was refused or failed. A command that does not return replies `()`,
/// and its `result` holds nothing.
impl<R: FolderType> FolderType for Result<R, Text> {
    fn folder_type(types: &mut Types) -> TypeRef {
        match R::folder_type(types) {
            TypeRef::Tuple(parts) if parts.is_empty() => TypeRef::Of { kind: "result", of: None },
            reply => TypeRef::of("result", reply),
        }
    }
}

impl FolderType for () {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Tuple(Vec::new())
    }
}

impl<K: FolderType> FolderType for Changed<K> {
    fn folder_type(types: &mut Types) -> TypeRef {
        TypeRef::of("changed", K::folder_type(types))
    }
}

impl FolderType for Report {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("report")
    }
}

impl FolderType for TaskEnd {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("task-end")
    }
}

#[cfg(test)]
mod tests {
    use std::ops::RangeInclusive;

    use crate::encoding::{In, Out, Value};
    use crate::folder::{Entry, FolderType, Probe, TypeRef, Typed as _, Types, Untyped as _};
    use crate::time::Date;
    use crate::{Changed, Keys, Text};

    #[test]
    fn wrappers_name_what_they_hold() {
        let mut types = Types::default();
        assert_eq!(
            <Keys<u64>>::folder_type(&mut types),
            TypeRef::of("keys", TypeRef::Builtin("u64"))
        );
        assert_eq!(
            <Option<Vec<String>>>::folder_type(&mut types),
            TypeRef::of("option", TypeRef::of("list", TypeRef::Builtin("string")))
        );
        assert_eq!(
            <(bool, char)>::folder_type(&mut types),
            TypeRef::Tuple(vec![TypeRef::Builtin("bool"), TypeRef::Builtin("char")])
        );
        assert_eq!(
            <Changed<u64>>::folder_type(&mut types),
            TypeRef::of("changed", TypeRef::Builtin("u64"))
        );
        assert_eq!(types, Types::default(), "built-in types declare nothing");
    }

    #[test]
    fn a_range_is_its_two_ends_and_none_that_ends_before_it_starts() {
        let type_of_days = <RangeInclusive<Date>>::folder_type(&mut Types::default());
        let day = TypeRef::Builtin("date");
        assert_eq!(type_of_days, TypeRef::Tuple(vec![day.clone(), day]));

        let text = serde_json::to_string(&Out(&(3_u32..=9))).unwrap();
        assert_eq!(text, "[3,9]");
        let read =
            |text| serde_json::from_str::<In<RangeInclusive<u32>>>(text).map(|In(range)| range);
        assert_eq!(read("[3,9]").unwrap(), 3..=9);
        assert_eq!(read("[4,4]").unwrap(), 4..=4);
        assert!(read("[9,3]").is_err());
        assert!((0.0..=f64::NAN).holds_nan());
    }

    #[test]
    fn a_result_holds_the_reply_or_nothing() {
        let mut types = Types::default();
        assert_eq!(
            <Result<u64, Text>>::folder_type(&mut types),
            TypeRef::of("result", TypeRef::Builtin("u64"))
        );
        assert_eq!(
            <Result<(), Text>>::folder_type(&mut types),
            TypeRef::Of { kind: "result", of: None }
        );
    }

    #[test]
    fn a_type_the_folder_cannot_name_is_native() {
        struct Note;
        let mut types = Types::default();
        assert_eq!(Probe::<u32>::new().folder_type(&mut types), TypeRef::Builtin("u32"));
        assert_eq!((&Probe::<Vec<Note>>::new()).folder_type(&mut types), TypeRef::Native);
    }
}

#[cfg(test)]
mod derive_tests {
    use crate::folder::{Entry, Field, FolderType, Shape, TypeRef, Types, Variant};
    use crate::{Choices, CommandArg, DocumentId, Keys, NewId, QueryValue, Reason, Text, Url};
    use std::error::Error as _;

    fn is_command_arg<T: CommandArg>() {}

    #[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
    enum ArgOrder {
        Title,
        DateChanged,
    }

    #[derive(Clone, Debug, PartialEq, CommandArg)]
    struct ArgRange {
        first_note: ArgId,
        label: Option<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, CommandArg)]
    struct ArgId(u64);

    #[derive(Clone, Debug, PartialEq, CommandArg)]
    struct ArgName(String);

    #[derive(QueryValue)]
    struct ArgSummary {
        id: ArgId,
        order: ArgOrder,
    }

    #[derive(QueryValue)]
    enum ArgFound {
        Nothing,
        Note { id: ArgId },
    }

    #[test]
    fn an_enum_is_declared_with_its_variants_in_kebab_case() {
        is_command_arg::<ArgOrder>();
        let mut types = Types::default();
        assert_eq!(ArgOrder::folder_type(&mut types), TypeRef::Declared("arg-order".into()));
        let declared: Vec<_> = types.iter().collect();
        const TITLE: &str = "arg-order-title = Title\n";
        const CHANGED: &str = "arg-order-date-changed = Date changed\n";
        let plain = |name: &str, english: &'static str| {
            let label = Entry { id: format!("arg-order-{name}"), english: Some(english) };
            Variant { name: name.into(), fields: Vec::new(), label: Some(label) }
        };
        assert_eq!(
            declared,
            [(
                "arg-order",
                &Shape::Variants(vec![plain("title", TITLE), plain("date-changed", CHANGED)])
            )]
        );
    }

    #[test]
    fn an_enum_lists_its_variants_in_order_and_labels_each_by_its_message() {
        assert_eq!(ArgOrder::all(), [ArgOrder::Title, ArgOrder::DateChanged]);
        assert_eq!(ArgOrder::Title.label(), Text::message("arg-order-title"));
        assert_eq!(ArgOrder::DateChanged.label(), Text::message("arg-order-date-changed"));
    }

    #[test]
    fn a_record_declares_its_fields_and_the_types_they_use() {
        is_command_arg::<ArgRange>();
        let mut types = Types::default();
        ArgRange::folder_type(&mut types);
        let range = types.iter().find(|(id, _)| *id == "arg-range").unwrap().1;
        assert_eq!(
            range,
            &Shape::Fields(vec![
                Field { name: "first-note".into(), ty: TypeRef::Declared("arg-id".into()) },
                Field {
                    name: "label".into(),
                    ty: TypeRef::of("option", TypeRef::Builtin("string")),
                },
            ])
        );
        assert!(types.iter().any(|(id, _)| id == "arg-id"));
    }

    #[test]
    fn a_newtype_names_its_inner_type() {
        let mut types = Types::default();
        ArgName::folder_type(&mut types);
        let name = types.iter().find(|(id, _)| *id == "arg-name").unwrap().1;
        assert_eq!(name, &Shape::Newtype(TypeRef::Builtin("string")));
    }

    #[test]
    fn a_newtype_of_u64_makes_new_ids_from_random_bits() {
        let id = ArgId::from_random(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        assert_eq!(id, ArgId(0xfedc_ba98_7654_3210));
    }

    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    #[serde(crate = "crate::serde")]
    struct Saved {
        range: ArgRange,
        order: ArgOrder,
        keys: Keys<ArgId>,
        url: Url,
        document: DocumentId,
    }

    #[test]
    fn an_argument_is_written_under_the_folder_s_names_and_reads_back() {
        let saved = Saved {
            range: ArgRange { first_note: ArgId(7), label: None },
            order: ArgOrder::DateChanged,
            keys: [ArgId(1), ArgId(2)].into(),
            url: Url::parse("https://example.org/a").unwrap(),
            document: serde_json::from_str("3").unwrap(),
        };
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(
            text,
            r#"{"range":{"first-note":"7","label":null},"order":"date-changed","keys":["1","2"],"url":"https://example.org/a","document":"3"}"#
        );
        assert_eq!(serde_json::from_str::<Saved>(&text).unwrap(), saved);
        assert!(serde_json::from_str::<ArgOrder>(r#""DateChanged""#).is_err());
        assert!(serde_json::from_str::<Url>(r#""no scheme""#).is_err());
    }

    #[test]
    fn every_built_in_argument_can_be_stored() {
        fn stored<T: CommandArg + serde::Serialize + serde::de::DeserializeOwned>() {}
        stored::<(bool, i128, u128, f64)>();
        stored::<(String, char, std::time::Duration, crate::DateTime)>();
        stored::<(crate::time::Date, crate::time::Time, crate::time::TimeZone)>();
        stored::<(crate::time::Weekday, crate::time::HourCycle, crate::Decimal, Url)>();
        stored::<(Keys<u8>, Option<Vec<u8>>, DocumentId, crate::RelativePath)>();
    }

    #[test]
    fn a_query_value_names_a_record_and_an_enum_with_fields() {
        let mut types = Types::default();
        ArgSummary::folder_type(&mut types);
        ArgFound::folder_type(&mut types);
        let found = types.iter().find(|(id, _)| *id == "arg-found").unwrap().1;
        assert_eq!(
            found,
            &Shape::Variants(vec![
                Variant { name: "nothing".into(), fields: Vec::new(), label: None },
                Variant {
                    name: "note".into(),
                    fields: vec![Field {
                        name: "id".into(),
                        ty: TypeRef::Declared("arg-id".into()),
                    }],
                    label: None,
                },
            ])
        );
        assert!(types.iter().any(|(id, _)| id == "arg-summary"));
    }

    /// An app's own type of the name `Shape`, beside which the derive's
    /// serde code stands.
    mod drawing {
        use crate::CommandArg;

        #[derive(Clone, Debug, PartialEq, CommandArg)]
        pub(super) struct Shape(pub(super) u32);

        #[derive(Clone, Debug, PartialEq, CommandArg)]
        pub(super) struct ShapeItem {
            pub(super) shape: Shape,
        }
    }

    #[test]
    fn a_type_named_shape_is_the_app_s_own() {
        let item = drawing::ShapeItem { shape: drawing::Shape(4) };
        let text = serde_json::to_string(&item).unwrap();
        assert_eq!(text, r#"{"shape":4}"#);
        assert_eq!(serde_json::from_str::<drawing::ShapeItem>(&text).unwrap(), item);
    }

    #[derive(Debug, crate::Reason)]
    enum TestError {
        #[reason("test-error-disk-full")]
        DiskFull,
        #[reason("test-error-no-access")]
        NoAccess { folder: String },
        #[reason("test-error-unreadable")]
        Unreadable(#[source] std::io::Error),
        #[reason("test-error-too-big")]
        TooBig {
            lines: u64,
            limit: u32,
            #[source]
            cause: std::fmt::Error,
        },
    }

    #[derive(Debug, crate::Reason)]
    #[reason("test-failure")]
    struct TestFailure {
        why: TestError,
    }

    #[test]
    fn a_reason_is_its_message_with_the_fields_as_arguments() {
        assert_eq!(TestError::DiskFull.reason(), Text::message("test-error-disk-full"));
        let no_access = TestError::NoAccess { folder: "/notes".into() };
        assert_eq!(
            no_access.reason(),
            Text::message("test-error-no-access").arg("folder", "/notes")
        );
        let too_big = TestError::TooBig { lines: 9, limit: 3, cause: std::fmt::Error };
        assert_eq!(
            too_big.reason(),
            Text::message("test-error-too-big").arg("lines", 9_u64).arg("limit", 3_u32)
        );
    }

    #[test]
    fn a_struct_reason_holds_another_reason_whole() {
        let failure = TestFailure { why: TestError::DiskFull };
        assert_eq!(
            failure.reason(),
            Text::message("test-failure").arg("why", TestError::DiskFull.reason())
        );
    }

    #[test]
    fn display_is_for_developers_and_the_source_is_the_marked_field() {
        let no_access = TestError::NoAccess { folder: "/notes".into() };
        assert_eq!(no_access.to_string(), r#"test-error-no-access (folder: "/notes")"#);
        assert!(no_access.source().is_none());
        let unreadable = TestError::Unreadable(std::io::Error::other("bad block"));
        assert_eq!(unreadable.to_string(), "test-error-unreadable: bad block");
        assert_eq!(unreadable.source().unwrap().to_string(), "bad block");
        let too_big = TestError::TooBig { lines: 9, limit: 3, cause: std::fmt::Error };
        assert_eq!(
            too_big.to_string(),
            format!("test-error-too-big (lines: 9, limit: 3): {}", std::fmt::Error)
        );
    }
}
