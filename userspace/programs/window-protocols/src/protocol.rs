// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a table of a Wayland interface is made of, where
//! `wayland-backend`, whose names these are, does not build.

/// Whether an argument may be null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllowNull {
    /// It may.
    Yes,
    /// It may not.
    No,
}

/// What an argument of a message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgumentType {
    /// A signed number.
    Int,
    /// An unsigned number.
    Uint,
    /// A number in 256ths.
    Fixed,
    /// A text.
    Str(AllowNull),
    /// An object.
    Object(AllowNull),
    /// The number of a new object.
    NewId,
    /// Bytes.
    Array,
    /// A descriptor.
    Fd,
}

/// An interface: what its objects are asked, and what they tell.
#[derive(Debug)]
pub struct Interface {
    /// Its name.
    pub name: &'static str,
    /// Its newest version.
    pub version: u32,
    /// Its requests, by their numbers.
    pub requests: &'static [MessageDesc],
    /// Its events, by their numbers.
    pub events: &'static [MessageDesc],
    /// The C library's table for it, which nothing here has.
    pub c_ptr: Option<&'static core::convert::Infallible>,
}

/// A request or an event of an interface.
#[derive(Clone, Copy, Debug)]
pub struct MessageDesc {
    /// Its name.
    pub name: &'static str,
    /// Its arguments.
    pub signature: &'static [ArgumentType],
    /// The version of the interface that brought it.
    pub since: u32,
    /// Whether the object is gone after it.
    pub is_destructor: bool,
    /// The interface of the object it makes.
    pub child_interface: Option<&'static Interface>,
    /// The interfaces of the objects it names.
    pub arg_interfaces: &'static [&'static Interface],
}
