// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Protocols the `r-efi` crate (7.2.0) does not define, written from the
//! UEFI specification, version 2.10. Each carries its section number.

/// The PCI Root Bridge I/O protocol (UEFI 2.10, 14.2): access to the I/O
/// ports and the memory a root bridge decodes, where a serial port at a
/// legacy address is reached.
pub mod pci_root_bridge_io {
    use core::ffi::c_void;

    use r_efi::base::{Guid, Handle, Status};
    use r_efi::system::{AllocateType, MemoryType};

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_GUID` (14.2).
    pub const PROTOCOL_GUID: Guid = Guid::from_fields(
        0x2f70_7ebb,
        0x4a1a,
        0x11d4,
        0x9a,
        0x38,
        &[0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
    );

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_WIDTH` (14.2.1).
    pub type Width = u32;

    /// `EfiPciWidthUint8`: one byte.
    pub const WIDTH_UINT8: Width = 0;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_OPERATION` (14.2.1).
    pub type Operation = u32;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_POLL_IO_MEM` (14.2.1).
    pub type ProtocolPollIoMem =
        unsafe extern "efiapi" fn(*mut Protocol, Width, u64, u64, u64, u64, *mut u64) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_IO_MEM` (14.2.1): read or write
    /// `count` units at an address.
    pub type ProtocolIoMem =
        unsafe extern "efiapi" fn(*mut Protocol, Width, u64, usize, *mut c_void) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_COPY_MEM` (14.2.1).
    pub type ProtocolCopyMem =
        unsafe extern "efiapi" fn(*mut Protocol, Width, u64, u64, usize) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_MAP` (14.2.1).
    pub type ProtocolMap = unsafe extern "efiapi" fn(
        *mut Protocol,
        Operation,
        *mut c_void,
        *mut usize,
        *mut u64,
        *mut *mut c_void,
    ) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_UNMAP` (14.2.1).
    pub type ProtocolUnmap = unsafe extern "efiapi" fn(*mut Protocol, *mut c_void) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_ALLOCATE_BUFFER` (14.2.1).
    pub type ProtocolAllocateBuffer = unsafe extern "efiapi" fn(
        *mut Protocol,
        AllocateType,
        MemoryType,
        usize,
        *mut *mut c_void,
        u64,
    ) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_FREE_BUFFER` (14.2.1).
    pub type ProtocolFreeBuffer =
        unsafe extern "efiapi" fn(*mut Protocol, usize, *mut c_void) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_FLUSH` (14.2.1).
    pub type ProtocolFlush = unsafe extern "efiapi" fn(*mut Protocol) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_GET_ATTRIBUTES` (14.2.1).
    pub type ProtocolGetAttributes =
        unsafe extern "efiapi" fn(*mut Protocol, *mut u64, *mut u64) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_SET_ATTRIBUTES` (14.2.1).
    pub type ProtocolSetAttributes =
        unsafe extern "efiapi" fn(*mut Protocol, u64, *mut u64, *mut u64) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_CONFIGURATION` (14.2.1).
    pub type ProtocolConfiguration =
        unsafe extern "efiapi" fn(*mut Protocol, *mut *mut c_void) -> Status;

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL_ACCESS` (14.2.1): the `Read` and
    /// `Write` of one kind of space.
    #[repr(C)]
    pub struct Access {
        /// Reads from the space.
        pub read: ProtocolIoMem,
        /// Writes to the space.
        pub write: ProtocolIoMem,
    }

    /// `EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL` (14.2.1).
    #[repr(C)]
    pub struct Protocol {
        /// The controller that is the parent of the bridge.
        pub parent_handle: Handle,
        /// Polls memory until a value shows.
        pub poll_mem: ProtocolPollIoMem,
        /// Polls I/O ports until a value shows.
        pub poll_io: ProtocolPollIoMem,
        /// Memory space.
        pub mem: Access,
        /// I/O port space.
        pub io: Access,
        /// PCI configuration space.
        pub pci: Access,
        /// Copies memory.
        pub copy_mem: ProtocolCopyMem,
        /// Maps memory for a bus master.
        pub map: ProtocolMap,
        /// Unmaps it.
        pub unmap: ProtocolUnmap,
        /// Allocates a buffer a bus master can reach.
        pub allocate_buffer: ProtocolAllocateBuffer,
        /// Frees it.
        pub free_buffer: ProtocolFreeBuffer,
        /// Flushes posted writes.
        pub flush: ProtocolFlush,
        /// What the bridge supports and has on.
        pub get_attributes: ProtocolGetAttributes,
        /// Changes what it has on.
        pub set_attributes: ProtocolSetAttributes,
        /// The bridge's resources.
        pub configuration: ProtocolConfiguration,
        /// The PCI segment the bridge serves.
        pub segment_number: u32,
    }
}
