// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a recording writes down what an internal command carries (section
//! 24.4 of the design).
//!
//! A command that people and clients send has a form outside the app, its
//! arguments' ([`Value`]). What an internal one carries has none: a text
//! control's edit, a task's result, a file the person chose. For those
//! `#[derive(Commands)]` writes, in a debug build, how each field is kept,
//! by the first of these its type has:
//!
//! 1. [`Own`], which the types of DukUI's own have here or beside them;
//! 2. [`Value`], as the arguments of other commands;
//! 3. serde's `Serialize` and `Deserialize`, which the app's types derive.
//!
//! The derive looks into `Option`, `Result`, `Vec`, `Box`, `Arc`,
//! [`Carried`](crate::Carried) and tuples by itself, so a
//! `Loaded(Result<Vec<Note>, FileError>)` asks something of `Note` alone,
//! and is kept when it is an error whatever `Note` is.
//!
//! What has none of them is not kept: a recording that is played in another
//! process ends there, and says which type it was. A [`Secret`] is kept as
//! an empty one.
//!
//! The choice between the three is made where the field's type is known, by
//! how many references a method's receiver takes ([`Keep`] and [`Back`]):
//! the compiler tries the one with the most first.

use std::any::Any;
use std::collections::BTreeMap;
use std::io;
use std::marker::PhantomData;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value as Json};

use crate::command::Commands;
use crate::encoding::{In, Out, Value};
use crate::image::{Image, ImageKind};
use crate::time::Date;
use crate::{Carried, DateTime, FileRef, FileToken, Secret, Url, context};

/// Why a value is not in a recording: the name of the type that has no form
/// there, or what it is in words that begin with "a".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unkept(pub &'static str);

impl Unkept {
    /// That `T` has no form.
    pub fn of<T: ?Sized>() -> Unkept {
        Unkept(std::any::type_name::<T>())
    }
}

/// Why a recording's command is none that the app has now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// It has no command of that ID.
    NoCommand,
    /// The command takes this too, which the recording does not say.
    Missing(String),
    /// What the command takes is something else now.
    Other,
}

/// A type of DukUI's own, as a recording keeps it.
pub trait Own: Sized {
    /// Its form.
    fn keep(&self) -> Result<Json, Unkept>;

    /// The value of a form, or none when `from` is no such form.
    fn back(from: &Json) -> Option<Self>;
}

/// A field to keep.
pub struct Keep<'a, T: ?Sized>(pub &'a T);

/// The type of a field to bring back.
pub struct Back<T>(PhantomData<T>);

impl<T> Back<T> {
    /// The type `T`.
    #[expect(clippy::new_without_default, reason = "the derive alone makes one")]
    pub fn new() -> Back<T> {
        Back(PhantomData)
    }
}

/// Keeps a type by its [`Own`] form.
pub trait ByOwn<T> {
    /// The field's form.
    fn kept(&self) -> Result<Json, Unkept>;
}

impl<T: Own> ByOwn<T> for &&&Keep<'_, T> {
    fn kept(&self) -> Result<Json, Unkept> {
        self.0.keep()
    }
}

/// Keeps a type as the arguments of other commands are.
pub trait ByValue<T> {
    /// The field's form.
    fn kept(&self) -> Result<Json, Unkept>;
}

impl<T: Value> ByValue<T> for &&Keep<'_, T> {
    fn kept(&self) -> Result<Json, Unkept> {
        written(self.0)
    }
}

/// Keeps a type by serde.
pub trait BySerde<T> {
    /// The field's form.
    fn kept(&self) -> Result<Json, Unkept>;
}

impl<T: Serialize + DeserializeOwned> BySerde<T> for &Keep<'_, T> {
    fn kept(&self) -> Result<Json, Unkept> {
        serde_json::to_value(self.0).map_err(|_| Unkept::of::<T>())
    }
}

/// Says that a type has no form.
pub trait ByNothing<T: ?Sized> {
    /// The type that has none.
    fn kept(&self) -> Result<Json, Unkept>;
}

impl<T: ?Sized> ByNothing<T> for Keep<'_, T> {
    fn kept(&self) -> Result<Json, Unkept> {
        Err(Unkept::of::<T>())
    }
}

/// Brings a type back from its [`Own`] form.
pub trait OwnBack<T> {
    /// The value `from` is the form of.
    fn read(&self, from: &Json) -> Option<T>;
}

impl<T: Own> OwnBack<T> for &&&Back<T> {
    fn read(&self, from: &Json) -> Option<T> {
        T::back(from)
    }
}

/// Brings a type back as the arguments of other commands are.
pub trait ValueBack<T> {
    /// The value `from` is the form of.
    fn read(&self, from: &Json) -> Option<T>;
}

impl<T: Value> ValueBack<T> for &&Back<T> {
    fn read(&self, from: &Json) -> Option<T> {
        read(from)
    }
}

/// Brings a type back by serde.
pub trait SerdeBack<T> {
    /// The value `from` is the form of.
    fn read(&self, from: &Json) -> Option<T>;
}

impl<T: Serialize + DeserializeOwned> SerdeBack<T> for &Back<T> {
    fn read(&self, from: &Json) -> Option<T> {
        T::deserialize(from).ok()
    }
}

/// Brings nothing back for a type that has no form.
pub trait NothingBack<T> {
    /// Nothing.
    fn read(&self, from: &Json) -> Option<T>;
}

impl<T> NothingBack<T> for Back<T> {
    fn read(&self, _: &Json) -> Option<T> {
        None
    }
}

/// What a `Result` by any name is of, for the derive, which sees the name
/// alone.
pub trait Fallible {
    /// What it holds when all went well.
    type Good;
    /// What it holds when something did not.
    type Bad;
}

impl<T, E> Fallible for Result<T, E> {
    type Good = T;
    type Bad = E;
}

/// `value` in the form of a command's argument.
pub(crate) fn written<T: Value>(value: &T) -> Result<Json, Unkept> {
    serde_json::to_value(Out(value)).map_err(|_| Unkept::of::<T>())
}

/// The value that [`written`] gave `from` for.
pub(crate) fn read<T: Value>(from: &Json) -> Option<T> {
    serde::Deserialize::deserialize(from).ok().map(|In(value)| value)
}

/// The form of a command that is not internal, by its arguments, and of any
/// that carries nothing.
pub fn by_arguments<C: Commands>(command: &C) -> Result<Json, Unkept> {
    if !command.has_args() {
        return Ok(Json::Null);
    }
    command.write_args(serde_json::value::Serializer).map_err(|_| Unkept::of::<C>())
}

/// The command `id` that is not internal, of the form [`by_arguments`]
/// gave.
pub fn from_arguments<C: Commands>(id: &str, form: &Json) -> Result<C, Unfit> {
    // A command with no arguments is read from a record of none.
    let none = Json::Object(Map::new());
    let form = if form.is_null() { &none } else { form };
    let read = C::read_args(id, form).ok_or(Unfit::NoCommand)?;
    read.map_err(|error| {
        // Serde names a field that is not there, and nothing else tells it
        // from a value of another type.
        let words = error.to_string();
        let missing = words.strip_prefix("missing field `").and_then(|rest| rest.split_once('`'));
        missing.map_or(Unfit::Other, |(field, _)| Unfit::Missing(field.to_owned()))
    })
}

/// The fields of an internal command, or nothing for one that has none.
pub fn record<const N: usize>(fields: [(&str, Result<Json, Unkept>); N]) -> Result<Json, Unkept> {
    if N == 0 {
        return Ok(Json::Null);
    }
    let fields = fields.into_iter().map(|(name, form)| Ok((name.to_owned(), form?)));
    fields.collect::<Result<Map<_, _>, Unkept>>().map(Json::Object)
}

/// The field `name` of what [`record`] gave.
pub fn field<T>(
    from: &Json,
    name: &str,
    read: impl FnOnce(&Json) -> Option<T>,
) -> Result<T, Unfit> {
    let form = from.get(name).ok_or_else(|| Unfit::Missing(name.to_owned()))?;
    read(form).ok_or(Unfit::Other)
}

/// The form of an `Option` that holds what `form` is of, which is a list of
/// one: a `None` inside is not taken for one outside.
pub fn alone(form: Result<Json, Unkept>) -> Result<Json, Unkept> {
    form.map(|form| Json::Array(vec![form]))
}

/// The form of a `Result`, by which of its two it is.
pub fn under(name: &str, form: Result<Json, Unkept>) -> Result<Json, Unkept> {
    form.map(|form| Json::Object(Map::from_iter([(name.to_owned(), form)])))
}

/// The form of what a `Carried` holds.
pub fn carried(form: Option<Result<Json, Unkept>>) -> Result<Json, Unkept> {
    form.unwrap_or(Err(Unkept("a value that was taken already")))
}

/// The `Option` that `from` is the form of.
pub fn maybe<T>(from: &Json, read: impl FnOnce(&Json) -> Option<T>) -> Option<Option<T>> {
    match from {
        Json::Null => Some(None),
        Json::Array(one) if one.len() == 1 => read(&one[0]).map(Some),
        _ => None,
    }
}

/// The `Result` that `from` is the form of.
pub fn answer<T, E>(
    from: &Json,
    good: impl FnOnce(&Json) -> Option<T>,
    bad: impl FnOnce(&Json) -> Option<E>,
) -> Option<Result<T, E>> {
    match from.get("Ok") {
        Some(form) => good(form).map(Ok),
        None => bad(from.get("Err")?).map(Err),
    }
}

/// The list that `from` is the form of.
pub fn list<T>(from: &Json, read: impl FnMut(&Json) -> Option<T>) -> Option<Vec<T>> {
    from.as_array()?.iter().map(read).collect()
}

/// Writes [`Own`] for a type of DukUI's with named fields, each of which
/// has a form of its own or, after `value`, that of an argument.
macro_rules! own_record {
    ($name:ident $(<$key:ident: $($bound:path),+>)? { $($field:ident),* $(; value $($plain:ident),+)? }) => {
        impl $(<$key: $($bound +)+>)? $crate::recording::kept::Own for $name $(<$key>)? {
            fn keep(&self) -> Result<serde_json::Value, $crate::recording::kept::Unkept> {
                let mut record = serde_json::Map::new();
                $(record.insert(
                    stringify!($field).to_owned(),
                    $crate::recording::kept::Own::keep(&self.$field)?,
                );)*
                $($(record.insert(
                    stringify!($plain).to_owned(),
                    $crate::recording::kept::written(&self.$plain)?,
                );)+)?
                Ok(record.into())
            }

            fn back(from: &serde_json::Value) -> Option<Self> {
                Some($name {
                    $($field: $crate::recording::kept::Own::back(from.get(stringify!($field))?)?,)*
                    $($($plain: $crate::recording::kept::read(from.get(stringify!($plain))?)?,)+)?
                })
            }
        }
    };
}

/// Writes [`Own`] for an enum of DukUI's, each variant by its name, with
/// what it holds, whose names here are those of the fields.
macro_rules! own_variants {
    ($name:ident $(<$key:ident: $($bound:path),+>)? {
        $($plain:ident),* $(,)?
        $(; $($holds:ident $(($($of:ident),+))? $({ $($field:ident),+ })?),+ $(,)?)?
    }) => {
        impl $(<$key: $($bound +)+>)? $crate::recording::kept::Own for $name $(<$key>)? {
            fn keep(&self) -> Result<serde_json::Value, $crate::recording::kept::Unkept> {
                #[allow(unreachable_patterns, reason = "an enum of this list alone has no other")]
                match self {
                    $($name::$plain => Ok(stringify!($plain).into()),)*
                    $($($name::$holds $(($($of),+))? $({ $($field),+ })? => {
                        let held = $crate::recording::kept::record([
                            $($((stringify!($of), $crate::recording::kept::Own::keep($of)),)+)?
                            $($((
                                stringify!($field),
                                $crate::recording::kept::Own::keep($field),
                            ),)+)?
                        ]);
                        $crate::recording::kept::under(stringify!($holds), held)
                    })+)?
                    _ => Err($crate::recording::kept::Unkept::of::<Self>()),
                }
            }

            fn back(from: &serde_json::Value) -> Option<Self> {
                $(if from == stringify!($plain) {
                    return Some($name::$plain);
                })*
                $($(if let Some(held) = from.get(stringify!($holds)) {
                    return Some($name::$holds $((
                        $($crate::recording::kept::Own::back(held.get(stringify!($of))?)?,)+
                    ))? $({
                        $($field: $crate::recording::kept::Own::back(
                            held.get(stringify!($field))?
                        )?,)+
                    })?);
                })+)?
                None
            }
        }
    };
}

/// Writes, in the [`Commands`] of a group of DukUI's own, the ID of each
/// command and how a recording holds what it carries: a list of the IDs with
/// the commands, whose fields have the names given here.
macro_rules! own_commands {
    ($($id:literal => $name:ident $(($($of:ident),+))? $({ $($field:ident),+ })?),+ $(,)?) => {
        fn id(&self) -> &'static str {
            match self {
                $(Self::$name { .. } => $id,)+
            }
        }

        fn write_down(&self) -> Result<serde_json::Value, $crate::recording::kept::Unkept> {
            if !$crate::recording::KEPT {
                return Err($crate::recording::kept::Unkept::of::<Self>());
            }
            match self {
                $(Self::$name $(($($of),+))? $({ $($field),+ })? => {
                    $crate::recording::kept::record([
                        $($((stringify!($of), $crate::recording::kept::Own::keep($of)),)+)?
                        $($((
                            stringify!($field),
                            $crate::recording::kept::Own::keep($field),
                        ),)+)?
                    ])
                })+
            }
        }

        fn read_down(
            id: &str,
            kept: &serde_json::Value,
        ) -> Result<Self, $crate::recording::kept::Unfit> {
            match id {
                $($id if $crate::recording::KEPT => Ok(Self::$name $(($(
                    $crate::recording::kept::field(
                        kept,
                        stringify!($of),
                        $crate::recording::kept::Own::back,
                    )?,
                )+))? $({ $(
                    $field: $crate::recording::kept::field(
                        kept,
                        stringify!($field),
                        $crate::recording::kept::Own::back,
                    )?,
                )+ })?),)+
                _ => {
                    // No command of the group may carry anything.
                    let _ = kept;
                    Err($crate::recording::kept::Unfit::NoCommand)
                }
            }
        }
    };
}

/// The types whose form is that of a command's argument.
macro_rules! own_by_value {
    ($($kind:ty),* $(,)?) => {$(
        impl Own for $kind {
            fn keep(&self) -> Result<Json, Unkept> {
                written(self)
            }

            fn back(from: &Json) -> Option<$kind> {
                read(from)
            }
        }
    )*};
}

own_by_value!(bool, i32, i64, u32, u64, f64, String, Date, DateTime, Duration, Url);

/// The types of DukUI's own whose form is serde's.
macro_rules! own_by_serde {
    ($($kind:ty),* $(,)?) => {$(
        impl $crate::recording::kept::Own for $kind {
            fn keep(&self) -> Result<serde_json::Value, $crate::recording::kept::Unkept> {
                serde_json::to_value(self)
                    .map_err(|_| $crate::recording::kept::Unkept::of::<$kind>())
            }

            fn back(from: &serde_json::Value) -> Option<$kind> {
                <$kind as serde::Deserialize>::deserialize(from).ok()
            }
        }
    )*};
}

/// The whole numbers that are no command's argument.
macro_rules! own_numbers {
    ($($kind:ty),*) => {$(
        impl Own for $kind {
            fn keep(&self) -> Result<Json, Unkept> {
                Ok((*self).into())
            }

            fn back(from: &Json) -> Option<$kind> {
                from.as_u64().and_then(|number| <$kind>::try_from(number).ok())
            }
        }
    )*};
}

own_numbers!(u8, usize);

impl Own for () {
    fn keep(&self) -> Result<Json, Unkept> {
        Ok(Json::Null)
    }

    fn back(from: &Json) -> Option<()> {
        from.is_null().then_some(())
    }
}

/// The bytes of a file or a picture, as hexadecimal text: a list of numbers
/// is four times as long as the bytes.
impl Own for Vec<u8> {
    fn keep(&self) -> Result<Json, Unkept> {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let digit = |four: u8| char::from(DIGITS[usize::from(four)]);
        let mut text = String::with_capacity(self.len() * 2);
        for byte in self {
            text.push(digit(byte >> 4));
            text.push(digit(byte & 15));
        }
        Ok(text.into())
    }

    fn back(from: &Json) -> Option<Vec<u8>> {
        let (pairs, rest) = from.as_str()?.as_bytes().as_chunks::<2>();
        let digit = |byte: u8| char::from(byte).to_digit(16);
        let byte = |[high, low]: &[u8; 2]| u8::try_from(digit(*high)? * 16 + digit(*low)?).ok();
        rest.is_empty().then(|| pairs.iter().map(byte).collect())?
    }
}

/// The most pixels of a picture that is kept: a photo of a camera has fewer,
/// and takes a fifth of a second to write.
const MOST_PIXELS: usize = 16 << 20;

/// The file of it, in the format that is quickest to write.
impl Own for Image {
    fn keep(&self) -> Result<Json, Unkept> {
        if usize::from(self.width()) * usize::from(self.height()) > MOST_PIXELS {
            return Err(Unkept("a picture of more than 16 million pixels"));
        }
        self.encode(ImageKind::WebP).map_err(|_| Unkept::of::<Image>())?.keep()
    }

    fn back(from: &Json) -> Option<Image> {
        Image::decode(&Vec::back(from)?).ok()
    }
}

impl<T: Own> Own for Option<T> {
    fn keep(&self) -> Result<Json, Unkept> {
        self.as_ref().map_or(Ok(Json::Null), |value| alone(value.keep()))
    }

    fn back(from: &Json) -> Option<Option<T>> {
        maybe(from, T::back)
    }
}

/// A list of a type of DukUI's own, but for bytes, which are text.
macro_rules! own_lists {
    ($($kind:ty),* $(,)?) => {$(
        impl $crate::recording::kept::Own for Vec<$kind> {
            fn keep(&self) -> Result<serde_json::Value, $crate::recording::kept::Unkept> {
                self.iter().map($crate::recording::kept::Own::keep).collect()
            }

            fn back(from: &serde_json::Value) -> Option<Vec<$kind>> {
                $crate::recording::kept::list(from, $crate::recording::kept::Own::back)
            }
        }
    )*};
}

pub(crate) use {own_by_serde, own_commands, own_lists, own_record, own_variants};

own_lists!(u32, FileRef, String, Url, (Range<usize>, String));

impl<T: Own, E: Own> Own for Result<T, E> {
    fn keep(&self) -> Result<Json, Unkept> {
        match self {
            Ok(value) => under("Ok", value.keep()),
            Err(error) => under("Err", error.keep()),
        }
    }

    fn back(from: &Json) -> Option<Result<T, E>> {
        answer(from, T::back, E::back)
    }
}

impl<T: Own> Own for Box<T> {
    fn keep(&self) -> Result<Json, Unkept> {
        T::keep(self)
    }

    fn back(from: &Json) -> Option<Box<T>> {
        T::back(from).map(Box::new)
    }
}

impl<T: Own + Send + 'static> Own for Carried<T> {
    fn keep(&self) -> Result<Json, Unkept> {
        carried(self.look(Own::keep))
    }

    fn back(from: &Json) -> Option<Carried<T>> {
        T::back(from).map(Carried::new)
    }
}

/// What the window of a document read, whose types the app's desk knows.
impl Own for Box<dyn Any + Send> {
    fn keep(&self) -> Result<Json, Unkept> {
        context::desk().ok_or(Unkept::of::<Self>())?.keep_read(&**self)
    }

    fn back(from: &Json) -> Option<Box<dyn Any + Send>> {
        context::desk()?.read_back(from)
    }
}

impl<A: Own, B: Own> Own for (A, B) {
    fn keep(&self) -> Result<Json, Unkept> {
        Ok(Json::Array(vec![self.0.keep()?, self.1.keep()?]))
    }

    fn back(from: &Json) -> Option<(A, B)> {
        let [a, b] = from.as_array()?.as_slice() else { return None };
        Some((A::back(a)?, B::back(b)?))
    }
}

impl Own for Range<usize> {
    fn keep(&self) -> Result<Json, Unkept> {
        (self.start, self.end).keep()
    }

    fn back(from: &Json) -> Option<Range<usize>> {
        <(usize, usize)>::back(from).map(|(start, end)| start..end)
    }
}

/// A path that is not UTF-8 has no form: a recording is text.
impl Own for PathBuf {
    fn keep(&self) -> Result<Json, Unkept> {
        self.to_str().map(Json::from).ok_or(Unkept("a path that is not UTF-8"))
    }

    fn back(from: &Json) -> Option<PathBuf> {
        from.as_str().map(PathBuf::from)
    }
}

/// An empty one: a secret is never written down.
impl Own for Secret {
    fn keep(&self) -> Result<Json, Unkept> {
        Ok(Json::Null)
    }

    fn back(_: &Json) -> Option<Secret> {
        Some(Secret::default())
    }
}

/// Its path. The one brought back is a file of that path, with the right to
/// it that the app has by itself.
impl Own for FileRef {
    fn keep(&self) -> Result<Json, Unkept> {
        self.path().keep()
    }

    fn back(from: &Json) -> Option<FileRef> {
        PathBuf::back(from).map(FileRef::handed)
    }
}

/// Its path alone: what tells the file under another name is another in
/// each run.
impl Own for FileToken {
    fn keep(&self) -> Result<Json, Unkept> {
        Own::keep(&self.as_kept())
    }

    fn back(from: &Json) -> Option<FileToken> {
        FileRef::back(from).map(|file| file.keep())
    }
}

/// The system's code of it, or else its words.
impl Own for io::Error {
    fn keep(&self) -> Result<Json, Unkept> {
        Ok(match self.raw_os_error() {
            Some(code) => code.into(),
            None => self.to_string().into(),
        })
    }

    fn back(from: &Json) -> Option<io::Error> {
        if let Some(code) = from.as_i64() {
            return i32::try_from(code).ok().map(io::Error::from_raw_os_error);
        }
        from.as_str().map(io::Error::other)
    }
}

/// The forms by name of what a window or a model restores, whose keys are
/// text.
impl<T: Own> Own for BTreeMap<String, T> {
    fn keep(&self) -> Result<Json, Unkept> {
        self.iter()
            .map(|(name, value)| Ok((name.clone(), value.keep()?)))
            .collect::<Result<Map<_, _>, Unkept>>()
            .map(Json::Object)
    }

    fn back(from: &Json) -> Option<BTreeMap<String, T>> {
        from.as_object()?
            .iter()
            .map(|(name, value)| Some((name.clone(), T::back(value)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
