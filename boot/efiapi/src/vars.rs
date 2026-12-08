// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The firmware's variables: `GetVariable`, `SetVariable` and the globals
//! that name what starts (UEFI 2.10, 8.2 and 3.1).
//!
//! The boot manager keeps two volatile variables under [`DUKOVO`], its own
//! time and the menu's wait, for `startup(8)` (design 3.6.9); reads
//! `SecureBoot`, `SetupMode`, `DeployedMode` and `OsIndicationsSupported`;
//! and sets `OsIndications` for
//! "Firmware settings". The helpers below read the boot options the move
//! from GRUB needs to find ([`boot_option`]).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

use r_efi::base::Guid;
use r_efi::system::{VARIABLE_BOOTSERVICE_ACCESS, VARIABLE_NON_VOLATILE, VARIABLE_RUNTIME_ACCESS};

use crate::devpath::DevicePath;
use crate::firmware::{check, runtime, utf16z};
use crate::{Firmware, Result, Status};

/// The vendor of the variables the specification defines (`BootOrder`,
/// `OsIndications`, `SecureBoot`, `ConOut`).
pub use r_efi::system::GLOBAL_VARIABLE;

/// Dukovo's vendor GUID, the one the variables the boot manager keeps and
/// the system reads (`StartMenuWaitUSec`, `StartLoaderUSec`) are under.
pub const DUKOVO: Guid = Guid::from_fields(
    0x96c9_6c7b,
    0xf041,
    0x4575,
    0x9b,
    0x13,
    &[0x5a, 0xb2, 0xe0, 0xf5, 0x28, 0xae],
);

/// The variable lives across resets, in the firmware's store.
pub const NON_VOLATILE: u32 = VARIABLE_NON_VOLATILE;

/// The variable can be read and written while boot services run.
pub const BOOT_SERVICE_ACCESS: u32 = VARIABLE_BOOTSERVICE_ACCESS;

/// The variable can be read and written after boot services end, by the
/// system.
pub const RUNTIME_ACCESS: u32 = VARIABLE_RUNTIME_ACCESS;

/// The attributes of the global variables that persist: `BootOrder`,
/// `BootNext`, `Boot####` and `OsIndications`.
const PERSISTENT: u32 = NON_VOLATILE | BOOT_SERVICE_ACCESS | RUNTIME_ACCESS;

/// A variable's attributes and contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    /// The `EFI_VARIABLE_*` attribute bits it has.
    pub attributes: u32,
    /// Its bytes.
    pub data: Vec<u8>,
}

/// A boot option, `Boot####` (UEFI 2.10, 3.1.3): what the firmware's menu
/// shows and what it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootOption {
    /// The option's `LOAD_OPTION_*` bits: active, hidden, category.
    pub attributes: u32,
    /// The name the firmware's menu shows.
    pub description: String,
    /// The first device path of its list: the image to start.
    pub device_path: DevicePath,
    /// What follows the paths, which the image gets as its load options.
    pub optional_data: Vec<u8>,
}

/// The variable `name` of `vendor`; none when there is none.
///
/// # Errors
///
/// The firmware's status for a variable that cannot be read, such as
/// `EFI_DEVICE_ERROR` or `EFI_SECURITY_VIOLATION`.
pub fn get_variable(firmware: &Firmware, name: &str, vendor: &Guid) -> Result<Option<Variable>> {
    let name = utf16z(name);
    let mut attributes = 0;
    let mut size = 0;
    // SAFETY: with a size of 0 and no buffer GetVariable says only how big
    // the variable is, and which attributes it has.
    let status = unsafe {
        (runtime(firmware).get_variable)(
            name.as_ptr().cast_mut(),
            ptr::from_ref(vendor).cast_mut(),
            &raw mut attributes,
            &raw mut size,
            ptr::null_mut(),
        )
    };
    if status == Status::NOT_FOUND {
        return Ok(None);
    }
    if status != Status::BUFFER_TOO_SMALL {
        check(status)?;
    }
    let mut data = Vec::new();
    data.try_reserve_exact(size).map_err(|_| Status::OUT_OF_RESOURCES)?;
    data.resize(size, 0);
    // SAFETY: GetVariable writes at most `size` bytes into `data`, which
    // holds that many.
    let status = unsafe {
        (runtime(firmware).get_variable)(
            name.as_ptr().cast_mut(),
            ptr::from_ref(vendor).cast_mut(),
            &raw mut attributes,
            &raw mut size,
            data.as_mut_ptr().cast(),
        )
    };
    check(status)?;
    data.truncate(size);
    Ok(Some(Variable { attributes, data }))
}

/// Sets the variable `name` of `vendor` to `data`, with `attributes`.
///
/// # Errors
///
/// The firmware's status: `EFI_WRITE_PROTECTED` when the variable store is
/// read-only, `EFI_OUT_OF_RESOURCES` when it is full,
/// `EFI_SECURITY_VIOLATION` for a variable that needs authentication.
pub fn set_variable(
    firmware: &Firmware,
    name: &str,
    vendor: &Guid,
    attributes: u32,
    data: &[u8],
) -> Result<()> {
    let name = utf16z(name);
    // SAFETY: SetVariable reads `data.len()` bytes from the data and does
    // not write to it.
    let status = unsafe {
        (runtime(firmware).set_variable)(
            name.as_ptr().cast_mut(),
            ptr::from_ref(vendor).cast_mut(),
            attributes,
            data.len(),
            data.as_ptr().cast_mut().cast(),
        )
    };
    check(status)
}

/// Deletes the variable `name` of `vendor`; one that is not there stays
/// not there, which is no error.
///
/// # Errors
///
/// As [`set_variable`].
pub fn delete_variable(firmware: &Firmware, name: &str, vendor: &Guid) -> Result<()> {
    // An empty value with no access bits is how the specification deletes.
    match set_variable(firmware, name, vendor, 0, &[]) {
        Err(Status::NOT_FOUND) => Ok(()),
        result => result,
    }
}

/// `BootOrder`: the numbers of the boot options in the order the firmware
/// tries them; empty when the variable is not set.
///
/// # Errors
///
/// As [`get_variable`], and `EFI_BAD_BUFFER_SIZE` for a variable that does
/// not hold whole 16-bit numbers.
pub fn boot_order(firmware: &Firmware) -> Result<Vec<u16>> {
    let Some(variable) = get_variable(firmware, "BootOrder", &GLOBAL_VARIABLE)? else {
        return Ok(Vec::new());
    };
    if variable.data.len() % 2 != 0 {
        return Err(Status::BAD_BUFFER_SIZE);
    }
    Ok(variable.data.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect())
}

/// Sets `BootOrder`.
///
/// # Errors
///
/// As [`set_variable`].
pub fn set_boot_order(firmware: &Firmware, order: &[u16]) -> Result<()> {
    let data: Vec<u8> = order.iter().flat_map(|number| number.to_le_bytes()).collect();
    set_variable(firmware, "BootOrder", &GLOBAL_VARIABLE, PERSISTENT, &data)
}

/// `BootNext`: the boot option to try once, at the next start; none when
/// the variable is not set.
///
/// # Errors
///
/// As [`get_variable`], and `EFI_BAD_BUFFER_SIZE` for a variable that is
/// not a 16-bit number.
pub fn boot_next(firmware: &Firmware) -> Result<Option<u16>> {
    let Some(variable) = get_variable(firmware, "BootNext", &GLOBAL_VARIABLE)? else {
        return Ok(None);
    };
    let [low, high] = variable.data[..] else {
        return Err(Status::BAD_BUFFER_SIZE);
    };
    Ok(Some(u16::from_le_bytes([low, high])))
}

/// Sets `BootNext` to the boot option `number`.
///
/// # Errors
///
/// As [`set_variable`].
pub fn set_boot_next(firmware: &Firmware, number: u16) -> Result<()> {
    set_variable(firmware, "BootNext", &GLOBAL_VARIABLE, PERSISTENT, &number.to_le_bytes())
}

/// The boot option `Boot####` of that number; none when there is none.
///
/// # Errors
///
/// As [`get_variable`], and `EFI_INVALID_PARAMETER` for a variable that is
/// not an `EFI_LOAD_OPTION` (UEFI 2.10, 3.1.3).
pub fn boot_option(firmware: &Firmware, number: u16) -> Result<Option<BootOption>> {
    let name = format!("Boot{number:04X}");
    let Some(variable) = get_variable(firmware, &name, &GLOBAL_VARIABLE)? else {
        return Ok(None);
    };
    parse_boot_option(&variable.data).map(Some)
}

/// The fields of an `EFI_LOAD_OPTION`: attributes, the length of the file
/// path list, the NUL-terminated description, the list, then the optional
/// data.
fn parse_boot_option(bytes: &[u8]) -> Result<BootOption> {
    let invalid = Status::INVALID_PARAMETER;
    let header = bytes.get(..6).ok_or(invalid)?;
    let attributes = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let list_length = usize::from(u16::from_le_bytes([header[4], header[5]]));
    let rest = &bytes[6..];
    let units: Vec<u16> = rest
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&unit| unit != 0)
        .collect();
    // The description's NUL is one more unit than `units` holds.
    let list_start = (units.len() + 1) * 2;
    let list = rest.get(list_start..list_start + list_length).ok_or(invalid)?;
    Ok(BootOption {
        attributes,
        description: String::from_utf16_lossy(&units),
        device_path: DevicePath::from_bytes(list)?,
        optional_data: rest[list_start + list_length..].to_vec(),
    })
}

/// `OsIndications`: what the system asks the firmware to do at the next
/// start, as `EFI_OS_INDICATIONS_*` bits; 0 when the variable is not set.
///
/// # Errors
///
/// As [`get_variable`], and `EFI_BAD_BUFFER_SIZE` for a variable that is
/// not 64 bits.
pub fn os_indications(firmware: &Firmware) -> Result<u64> {
    read_bits(firmware, "OsIndications")
}

/// Sets `OsIndications`; bit 0 asks the firmware to start in its settings.
///
/// # Errors
///
/// As [`set_variable`].
pub fn set_os_indications(firmware: &Firmware, indications: u64) -> Result<()> {
    set_variable(
        firmware,
        "OsIndications",
        &GLOBAL_VARIABLE,
        PERSISTENT,
        &indications.to_le_bytes(),
    )
}

/// `OsIndicationsSupported`: which of the `OsIndications` bits the firmware
/// acts on; 0 when the variable is not set.
///
/// # Errors
///
/// As [`os_indications`].
pub fn os_indications_supported(firmware: &Firmware) -> Result<u64> {
    read_bits(firmware, "OsIndicationsSupported")
}

/// Whether Secure Boot is on, from `SecureBoot`: no variable is off.
///
/// # Errors
///
/// As [`get_variable`].
pub fn secure_boot(firmware: &Firmware) -> Result<bool> {
    read_flag(firmware, "SecureBoot")
}

/// Whether the firmware is in setup mode, from `SetupMode`: no platform key
/// is enrolled, so its key variables take writes with no signature. No
/// variable is user mode.
///
/// # Errors
///
/// As [`get_variable`].
pub fn setup_mode(firmware: &Firmware) -> Result<bool> {
    read_flag(firmware, "SetupMode")
}

/// Whether the firmware is in deployed mode, from `DeployedMode` (UEFI
/// 2.5): its own menus cannot clear the platform key. No variable, as on
/// older firmware, is not.
///
/// # Errors
///
/// As [`get_variable`].
pub fn deployed_mode(firmware: &Firmware) -> Result<bool> {
    read_flag(firmware, "DeployedMode")
}

/// A global variable of one byte that is 1 for yes; no variable is no.
fn read_flag(firmware: &Firmware, name: &str) -> Result<bool> {
    let variable = get_variable(firmware, name, &GLOBAL_VARIABLE)?;
    Ok(variable.is_some_and(|variable| variable.data.first() == Some(&1)))
}

/// A global variable that holds 64 bits; 0 when it is not set.
fn read_bits(firmware: &Firmware, name: &str) -> Result<u64> {
    let Some(variable) = get_variable(firmware, name, &GLOBAL_VARIABLE)? else {
        return Ok(0);
    };
    let bytes: [u8; 8] = variable.data[..].try_into().map_err(|_| Status::BAD_BUFFER_SIZE)?;
    Ok(u64::from_le_bytes(bytes))
}
