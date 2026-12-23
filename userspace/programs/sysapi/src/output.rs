// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Standard output as a pipe of the program's own, on each system an app is
//! previewed on (ADR 1246): what the program prints goes to standard error
//! from then on, so that no line of it is read as a message.

use std::fs::File;
use std::io;

/// Takes what standard output is open on, and leaves it open on what
/// standard error is.
///
/// # Errors
///
/// When either is closed, or no descriptor is free.
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub fn take() -> io::Result<File> {
    use crate::fd::{Standard, redirect, take_standard};

    let taken = take_standard(Standard::Output)?;
    redirect(Standard::Output, io::stderr())?;
    Ok(File::from(taken))
}

/// Takes what standard output is open on, and leaves it open on what
/// standard error is.
///
/// # Errors
///
/// When either is closed, or no descriptor is free.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "radix"))))]
pub fn take() -> io::Result<File> {
    use std::os::fd::AsFd;

    let taken = io::stdout().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdout(io::stderr())?;
    Ok(File::from(taken))
}

/// Takes what standard output is open on, and leaves it open on what
/// standard error is.
///
/// # Errors
///
/// When either is closed, or no handle is free.
#[cfg(windows)]
pub fn take() -> io::Result<File> {
    use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle};

    use windows_sys::Win32::System::Console::{STD_OUTPUT_HANDLE, SetStdHandle};

    let taken = io::stdout().as_handle().try_clone_to_owned()?;
    // The process keeps it for as long as it runs, as it does its others.
    let printed = io::stderr().as_handle().try_clone_to_owned()?;
    // SAFETY: the call keeps the number of a handle this process owns, which
    // is given up below only once the call took it.
    if unsafe { SetStdHandle(STD_OUTPUT_HANDLE, printed.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let _kept = printed.into_raw_handle();
    Ok(File::from(taken))
}
