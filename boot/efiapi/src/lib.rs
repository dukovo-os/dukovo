// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The UEFI firmware's services as safe functions (ADR 0960).
//!
//! The boot manager and the startup image's stub forbid `unsafe` code and
//! reach the firmware only through this crate, as Dukovo's programs reach
//! the system through `sysapi`. Each module wraps one group of services
//! under the names of the UEFI specification, version 2.10, and keeps the
//! `unsafe` of one call in one block with its `// SAFETY:` comment.
//!
//! A program starts with [`entry!`], which hands its `main` a [`Firmware`]:
//! the proof that boot services are running. Every call that needs them
//! takes `&Firmware`, and the objects they give back (a file, a timer, a
//! block of pages) borrow it, so [`Firmware::exit_boot_services`], which
//! takes it by value, cannot be called while any is alive. After it, the
//! program holds a [`Runtime`], which can reset the machine and start the
//! kernel ([`handoff`]), and nothing else.
//!
//! A call that fails returns the firmware's [`Status`], which `{}` prints as
//! the specification's description of it ("Not Found"). A program declares
//! [`Allocator`] as its global allocator and [`panic()`] as its panic
//! handler:
//!
//! ```ignore
//! #[global_allocator]
//! static ALLOCATOR: efiapi::Allocator = efiapi::Allocator;
//!
//! #[panic_handler]
//! fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
//!     efiapi::panic(info)
//! }
//! ```
//!
//! The crate builds for `x86_64-unknown-uefi`, where the boot tests
//! (`boot-manager-*`) run it under OVMF. A call that misbehaves on one
//! firmware shows on its console, and in the serial log when the program
//! writes there; start with the module of the service and its `Status`.

#![no_std]

extern crate alloc;

pub mod acpi;
mod allocator;
pub mod block;
pub mod console;
pub mod cpu;
pub mod devpath;
pub mod dma;
pub mod event;
pub mod file;
mod firmware;
pub mod gop;
pub mod handoff;
pub mod image;
pub mod input;
pub mod memattr;
pub mod memory;
mod panicking;
pub mod pci;
mod protocols;
pub mod reset;
pub mod speaker;
pub mod tcg2;
pub mod vars;

pub use allocator::Allocator;
pub use firmware::{ExitError, Firmware, Handle, Runtime};
pub use panicking::panic;
pub use r_efi::base::{Guid, Status};

/// The result of a call into the firmware: its [`Status`] when it fails.
pub type Result<T, E = Status> = core::result::Result<T, E>;

/// What [`entry!`] expands to; not for programs to call.
#[doc(hidden)]
pub mod entry_support {
    pub use r_efi::base::Handle as RawHandle;
    pub use r_efi::system::SystemTable;

    pub use crate::firmware::start;
}

/// Defines the program's entry point, `efi_main`, which keeps the image
/// handle and the system table and calls `main(firmware: Firmware) ->
/// Status`. What `main` returns goes back to the firmware, which shows it
/// to whoever started the image (the boot manager, for the stub).
///
/// ```ignore
/// fn main(firmware: efiapi::Firmware) -> efiapi::Status {
///     efiapi::Status::SUCCESS
/// }
/// efiapi::entry!(main);
/// ```
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        /// The image's entry point, which only the firmware calls.
        // Clippy takes the system table pointer for one a caller could get
        // wrong; the firmware is the only caller, and `start` says what it
        // relies on.
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[unsafe(no_mangle)]
        pub extern "efiapi" fn efi_main(
            image: $crate::entry_support::RawHandle,
            table: *mut $crate::entry_support::SystemTable,
        ) -> $crate::Status {
            // SAFETY: the firmware calls an image's entry point once, with
            // that image's handle and the system table.
            unsafe { $crate::entry_support::start(image, table, $main) }
        }
    };
}
