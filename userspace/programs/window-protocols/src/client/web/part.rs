// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the parts of a request and of an event are written and read.

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::vec::IntoIter;

use wayland_backend::client::ObjectId;
use wayland_backend::protocol::{Argument, Message};

pub(crate) use crate::client::NotSent;
pub(crate) use crate::web::page;
use crate::web::{STRING_MOST, STRINGS_MOST};

/// A request's argument.
pub(crate) type Given = Argument<ObjectId, RawFd>;

/// An event as it came.
pub(crate) type Received = Message<ObjectId, OwnedFd>;

/// Something that a request carries.
pub(crate) trait Give {
    /// Adds it to `args`.
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent>;
}

/// Something that an event carries.
pub(crate) trait Take: Sized {
    /// Takes it off `args`, if it is what comes next.
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<Self>;
}

/// The arguments of a request, in order. Their files must outlive the
/// sending.
macro_rules! args {
    ($($part:expr),* $(,)?) => {{
        #[allow(unused_mut, reason = "a request may have no arguments")]
        let mut args = Vec::new();
        [$($crate::client::web::part::Give::give(&$part, &mut args)),*]
            .into_iter()
            .collect::<Result<(), NotSent>>()
            .and_then(|()| $crate::client::web::part::checked(args))
    }};
}
pub(crate) use args;

/// `args`, unless a string in it is longer than the protocol allows.
pub(crate) fn checked(args: Vec<Given>) -> Result<Vec<Given>, NotSent> {
    let strings = || {
        args.iter().filter_map(|arg| match arg {
            Argument::Str(Some(string)) => Some(string.as_bytes().len()),
            _ => None,
        })
    };
    let most = if strings().count() > 1 { STRINGS_MOST } else { STRING_MOST };
    if strings().any(|length| length > most) { Err(NotSent::TooLong) } else { Ok(args) }
}

/// `bytes` in a memory file that nobody changes any more, and how many they
/// are.
///
/// # Errors
///
/// When they are more than `most`, or there is no memory for them.
pub fn sealed(bytes: &[u8], most: u32) -> io::Result<(File, u32)> {
    let size = u32::try_from(bytes.len()).ok().filter(|size| *size <= most);
    let size = size.ok_or_else(|| io::Error::other(NotSent::TooLong))?;
    Ok((sysapi::memory::MemoryFile::sealed_with([bytes])?.into(), size))
}

impl Give for u32 {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        args.push(Argument::Uint(*self));
        Ok(())
    }
}

impl Take for u32 {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<u32> {
        match args.next()? {
            Argument::Uint(number) => Some(number),
            _ => None,
        }
    }
}

impl Give for i32 {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        args.push(Argument::Int(*self));
        Ok(())
    }
}

impl Take for i32 {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<i32> {
        match args.next()? {
            Argument::Int(number) => Some(number),
            _ => None,
        }
    }
}

/// A `fixed`: a number in 256ths.
impl Give for f64 {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        #[expect(clippy::cast_possible_truncation, reason = "a cast ends at i32's own ends")]
        let parts = (self * 256.0).round() as i32;
        args.push(Argument::Fixed(parts));
        Ok(())
    }
}

/// Yes or no, as 1 or 0.
impl Give for bool {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        u32::from(*self).give(args)
    }
}

impl Take for bool {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<bool> {
        u32::take(args).map(|number| number != 0)
    }
}

/// A number whose high half comes first.
impl Give for u64 {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        args.extend(super::super::halves(*self));
        Ok(())
    }
}

impl Take for u64 {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<u64> {
        let high = u32::take(args)?;
        Some(super::super::long(high, u32::take(args)?))
    }
}

impl Give for &str {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        let string = CString::new(*self).map_err(|_| NotSent::ZeroByte)?;
        args.push(Argument::Str(Some(Box::new(string))));
        Ok(())
    }
}

impl Give for String {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        self.as_str().give(args)
    }
}

impl Take for String {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<String> {
        match args.next()? {
            Argument::Str(Some(string)) => Some(string.to_string_lossy().into_owned()),
            _ => None,
        }
    }
}

impl Give for File {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        args.push(Argument::Fd(self.as_raw_fd()));
        Ok(())
    }
}

impl<T: Give> Give for &T {
    fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
        (**self).give(args)
    }
}

impl Take for File {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<File> {
        match args.next()? {
            Argument::Fd(file) => Some(file.into()),
            _ => None,
        }
    }
}

impl Take for Vec<u8> {
    fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<Vec<u8>> {
        match args.next()? {
            Argument::Array(bytes) => Some(*bytes),
            _ => None,
        }
    }
}

/// Has the enumerations of the protocol be carried by their numbers.
macro_rules! numbers {
    ($($name:ident)*) => {
        $(
            impl Give for crate::web::$name {
                fn give(&self, args: &mut Vec<Given>) -> Result<(), NotSent> {
                    (*self as u32).give(args)
                }
            }

            impl Take for crate::web::$name {
                fn take(args: &mut IntoIter<Argument<ObjectId, OwnedFd>>) -> Option<Self> {
                    Self::of(u32::take(args)?)
                }
            }
        )*
    };
}

numbers! {
    Step State Reason Security Focus ScrollSource Phase Edit Pick Field Dialog HowMany Permission
    Way Transfer Reply
}
