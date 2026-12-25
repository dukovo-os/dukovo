// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A value an internal command carries that cannot be cloned or compared
//! (section 9.4).

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use crate::inspector::record::short;

/// Any `Send + 'static` value in an internal command: a loaded document
/// that holds a file handle, an error that cannot be cloned. Cloning it
/// shares the value, it compares equal only to its own clones, and its
/// `Debug` prints its type's name, so the command around it can derive what every
/// command derives.
///
/// `run` takes the value with [`into_inner`](Carried::into_inner). A task's
/// output converts into it, so `cx.spawn(load(), NoteCommand::Loaded)`
/// works for a `Loaded(Carried<Document>)`.
pub struct Carried<T>(Arc<Mutex<Option<T>>>);

impl<T: Send + 'static> Carried<T> {
    /// `value`, to be carried.
    #[must_use]
    pub fn new(value: T) -> Carried<T> {
        Carried(Arc::new(Mutex::new(Some(value))))
    }

    /// The value, taken out.
    ///
    /// # Panics
    ///
    /// If a clone of it was taken already. DukUI hands `run` the only
    /// copy of a command, so this never happens there; a test that sends
    /// one command twice meets it.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_else(|| {
            panic!("a Carried<{}> was taken already", std::any::type_name::<T>())
        })
    }
}

impl<T> Carried<T> {
    /// What `look` makes of the value, or none when it was taken already:
    /// `#[derive(Commands)]` calls it to keep the value in a recording.
    #[doc(hidden)]
    pub fn look<R>(&self, look: impl FnOnce(&T) -> R) -> Option<R> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(look)
    }
}

impl<T> Clone for Carried<T> {
    fn clone(&self) -> Carried<T> {
        Carried(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Carried<T> {
    fn eq(&self, other: &Carried<T>) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> fmt::Debug for Carried<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Carried<{}>", short(std::any::type_name::<T>()))
    }
}

impl<T: Send + 'static> From<T> for Carried<T> {
    fn from(value: T) -> Carried<T> {
        Carried::new(value)
    }
}

#[cfg(test)]
mod tests {
    use super::Carried;

    struct Handle(u32);

    #[test]
    fn clones_share_one_value_and_equal_only_each_other() {
        let carried = Carried::from(Handle(3));
        let clone = carried.clone();
        assert_eq!(carried, clone);
        assert_ne!(carried, Carried::new(Handle(3)));
        assert_eq!(clone.into_inner().0, 3);
    }

    #[test]
    #[should_panic(expected = "was taken already")]
    fn a_value_is_taken_once() {
        let carried = Carried::new(Handle(1));
        let clone = carried.clone();
        let _first = carried.into_inner();
        let _second = clone.into_inner();
    }

    #[test]
    fn debug_prints_the_type() {
        assert_eq!(format!("{:?}", Carried::new(5_u8)), "Carried<u8>");
        let loaded = Carried::new(Err::<Handle, _>(String::new()));
        assert_eq!(format!("{loaded:?}"), "Carried<Result<Handle, String>>");
    }
}
