// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The firmware's variables, as the kernel reads them for an
//! administrator's programs (radix-platform(2)).

use radix_abi::Status;
use radix_abi::errors::File as FileError;
use radix_abi::platform;
use radix_abi::startup::SLOT_PLATFORM;

use crate::kernel::SYS;

/// The variable `name` of the vendor `low`/`high` (its GUID as the kernel
/// takes it), `None` where there is none.
///
/// # Errors
///
/// What the kernel refuses with.
pub fn variable(low: u64, high: u64, name: &str) -> Result<Option<Vec<u8>>, Status> {
    let name = ucs2(name);
    let mut data = vec![0; 1024];
    loop {
        let read = platform::efi_variable(&SYS, SLOT_PLATFORM, low, high, &name, &mut data);
        match read {
            Ok(read) if read.length as usize <= data.len() => {
                data.truncate(read.length as usize);
                return Ok(Some(data));
            }
            // Longer than the buffer: nothing was copied; again with
            // room enough, which the kernel caps.
            Ok(read) if read.length <= u64::from(platform::EFI_VARIABLE_MAX) => {
                data.resize(read.length as usize, 0);
            }
            Ok(_) => return Err(FileError::TooBig.status(0)),
            Err(status) if FileError::from_status(status) == Some(FileError::NotFound) => {
                return Ok(None);
            }
            Err(status) => return Err(status),
        }
    }
}

/// `text` as UCS-2, little-endian, without a NUL: as the kernel takes
/// names. Characters past UCS-2 become U+FFFD.
#[must_use]
pub fn ucs2(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u16::try_from(u32::from(c)).unwrap_or(0xfffd))
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_ucs2_and_the_build_machine_has_no_variables() {
        assert_eq!(ucs2("PK\u{1f600}"), b"P\0K\0\xfd\xff");
        assert!(variable(0, 0, "PK").is_err());
    }
}
