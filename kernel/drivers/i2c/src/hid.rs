// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! HID over I2C (Microsoft's *HID over I2C Protocol Specification*,
//! 1.00): a touchpad's, a touchscreen's or a keyboard's reports, read
//! over its I2C bus.
//!
//! The firmware names the device (`PNP0C50`) and, through its `_DSM`
//! ([`DSM_UUID`], function 1), the register its HID descriptor is at; a
//! register is two bytes, low first, written before what is read from it
//! or written to it. The descriptor ([`Descriptor`]) says where the rest
//! are: the report descriptor's, the input register, and the command
//! register, which takes the requests RESET and SET_POWER as two bytes
//! after it, and GET_REPORT and SET_REPORT ([`Descriptor::get_feature`],
//! [`Descriptor::set_feature`]), which carry a Feature report through the
//! data register: the host writes the request, the register's address and,
//! for SET_REPORT, the report behind a two-byte length that counts itself;
//! a GET_REPORT's answer is read in the same transfer, in the same form.
//! The device says it has a report by its interrupt, a GPIO
//! pin or an interrupt line, held low until the report is read: the host
//! then reads the input register, as many bytes as the descriptor allows,
//! with no register written first, and the report's length is its first
//! two bytes, those counted. A length of 0 is not a report: the device
//! says so once it has reset.

use crate::{Error, Message};

/// The UUID of the `_DSM` function that gives the HID descriptor's
/// register, as the 16 bytes of a buffer: 3CDFF6F7-4267-4555-AD05-
/// B30A3D8938DE, its first three fields little-endian.
pub const DSM_UUID: [u8; 16] = [
    0xf7, 0xf6, 0xdf, 0x3c, 0x67, 0x42, 0x55, 0x45, 0xad, 0x05, 0xb3, 0x0a, 0x3d, 0x89, 0x38, 0xde,
];
/// The `_DSM`'s revision.
pub const DSM_REVISION: u64 = 1;
/// Its function that gives the register.
pub const DSM_FUNCTION: u64 = 1;

/// The HID descriptor's length.
pub const DESCRIPTOR_LENGTH: usize = 30;
/// The longest report descriptor read.
pub const MAX_REPORT_DESCRIPTOR: usize = 4096;
/// The longest input report read.
pub const MAX_INPUT: usize = 512;
/// The longest Feature report sent, its ID counted.
pub const MAX_SET_FEATURE: usize = 64;

const OPCODE_RESET: u8 = 0x1;
const OPCODE_GET_REPORT: u8 = 0x2;
const OPCODE_SET_REPORT: u8 = 0x3;
const OPCODE_SET_POWER: u8 = 0x8;
/// A Feature report's type, in bits 5:4 of a request's first byte.
const TYPE_FEATURE: u8 = 3;
/// What bits 3:0 of a request's first byte hold for a report whose ID is
/// that or more; the report's own ID is the byte after the opcode.
const ID_IN_THIRD_BYTE: u8 = 0xf;
/// The most bytes of a GET_REPORT's or SET_REPORT's request: the command
/// register's address, its two bytes, and an ID of its own.
const REQUEST_MAX: usize = 5;
/// What a SET_REPORT puts between its request and the report: the data
/// register's address and the two bytes of length.
const SET_REPORT_FRAME: usize = 4;
const POWER_ON: u8 = 0;
const POWER_SLEEP: u8 = 1;

/// A device's HID descriptor: its registers, and how long what is read
/// from them is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    /// The report descriptor's length.
    pub report_length: u16,
    /// Its register.
    pub report_register: u16,
    /// The input register.
    pub input_register: u16,
    /// The longest input report, its two bytes of length counted.
    pub max_input: u16,
    /// The output register.
    pub output_register: u16,
    /// The longest output report.
    pub max_output: u16,
    /// The command register.
    pub command_register: u16,
    /// The data register, where a command's data goes.
    pub data_register: u16,
    /// Its vendor ID.
    pub vendor: u16,
    /// Its product ID.
    pub product: u16,
    /// Its version.
    pub version: u16,
}

/// Why a device could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// A transfer failed.
    Bus(Error),
    /// The HID descriptor's length or version is not 1.00's: as read.
    Descriptor(u16, u16),
    /// The report descriptor is empty or longer than is read.
    ReportLength(u16),
    /// The longest input report is shorter than its length or longer than
    /// is read.
    InputLength(u16),
}

impl From<Error> for Failed {
    fn from(error: Error) -> Failed {
        Failed::Bus(error)
    }
}

impl core::fmt::Display for Failed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Failed::Bus(error) => write!(f, "{error}"),
            Failed::Descriptor(length, version) => write!(
                f,
                "its HID descriptor is not HID over I2C 1.00's (length {length}, version \
                 {version:#06x})"
            ),
            Failed::ReportLength(length) => {
                write!(f, "its report descriptor's length ({length}) is not one that is read")
            }
            Failed::InputLength(length) => {
                write!(f, "its longest input report ({length} bytes) is not one that is read")
            }
        }
    }
}

/// One device's transfers: at its address, on its bus.
pub trait Device {
    /// Runs `messages`, joined by repeated starts and ended by a stop.
    fn transfer(&mut self, messages: &mut [Message<'_>]) -> Result<(), Error>;
}

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

impl Descriptor {
    /// Reads the HID descriptor at `register`, and checks it.
    pub fn read(device: &mut dyn Device, register: u16) -> Result<Descriptor, Failed> {
        let mut bytes = [0; DESCRIPTOR_LENGTH];
        device
            .transfer(&mut [Message::Write(&register.to_le_bytes()), Message::Read(&mut bytes)])?;
        Descriptor::parse(&bytes)
    }

    /// The descriptor in `bytes`, if it is one that is used.
    pub fn parse(bytes: &[u8; DESCRIPTOR_LENGTH]) -> Result<Descriptor, Failed> {
        let (length, version) = (word(bytes, 0), word(bytes, 2));
        if usize::from(length) != DESCRIPTOR_LENGTH || version != 0x0100 {
            return Err(Failed::Descriptor(length, version));
        }
        let descriptor = Descriptor {
            report_length: word(bytes, 4),
            report_register: word(bytes, 6),
            input_register: word(bytes, 8),
            max_input: word(bytes, 10),
            output_register: word(bytes, 12),
            max_output: word(bytes, 14),
            command_register: word(bytes, 16),
            data_register: word(bytes, 18),
            vendor: word(bytes, 20),
            product: word(bytes, 22),
            version: word(bytes, 24),
        };
        let report = usize::from(descriptor.report_length);
        if report == 0 || report > MAX_REPORT_DESCRIPTOR {
            return Err(Failed::ReportLength(descriptor.report_length));
        }
        let input = usize::from(descriptor.max_input);
        if !(3..=MAX_INPUT).contains(&input) {
            return Err(Failed::InputLength(descriptor.max_input));
        }
        Ok(descriptor)
    }

    /// Sends a request to the command register.
    fn command(&self, device: &mut dyn Device, low: u8, opcode: u8) -> Result<(), Error> {
        let [a, b] = self.command_register.to_le_bytes();
        device.transfer(&mut [Message::Write(&[a, b, low, opcode])])
    }

    /// Wakes the device, or puts it to sleep (SET_POWER).
    pub fn set_power(&self, device: &mut dyn Device, on: bool) -> Result<(), Error> {
        self.command(device, if on { POWER_ON } else { POWER_SLEEP }, OPCODE_SET_POWER)
    }

    /// Resets the device (RESET): it interrupts once it has, and its input
    /// register then reads a length of 0.
    pub fn reset(&self, device: &mut dyn Device) -> Result<(), Error> {
        self.command(device, 0, OPCODE_RESET)
    }

    /// The first bytes of the request `opcode` for the Feature report `id`:
    /// the command register's address, the report's type and the low
    /// four bits of its ID, the opcode, and an ID of 15 or more as a byte
    /// of its own. Returns them and how many are used.
    fn feature_request(&self, id: u8, opcode: u8) -> ([u8; REQUEST_MAX], usize) {
        let [a, b] = self.command_register.to_le_bytes();
        let low = id.min(ID_IN_THIRD_BYTE) | (TYPE_FEATURE << 4);
        let used = if id >= ID_IN_THIRD_BYTE { REQUEST_MAX } else { REQUEST_MAX - 1 };
        ([a, b, low, opcode, id], used)
    }

    /// Reads the Feature report `id` (GET_REPORT), 0 for a device whose
    /// reports have no IDs. `buffer` has room for the report, its ID
    /// counted, and the two bytes of length that come before it. A report
    /// longer than that is cut to it, as Linux cuts one: devices pad what
    /// they answer.
    ///
    /// # Errors
    ///
    /// The transfer's, if it failed, as it does at a device that has no
    /// such report; [`Error::Invalid`] if `buffer` cannot hold a length.
    pub fn get_feature<'a>(
        &self,
        device: &mut dyn Device,
        id: u8,
        buffer: &'a mut [u8],
    ) -> Result<Reply<'a>, Error> {
        if buffer.len() < 2 {
            return Err(Error::Invalid);
        }
        let (head, used) = self.feature_request(id, OPCODE_GET_REPORT);
        let mut request = [0; REQUEST_MAX + 2];
        request[..used].copy_from_slice(&head[..used]);
        request[used..used + 2].copy_from_slice(&self.data_register.to_le_bytes());
        device.transfer(&mut [Message::Write(&request[..used + 2]), Message::Read(buffer)])?;
        let length = usize::from(word(buffer, 0));
        Ok(match length {
            0..=2 => Reply::Empty,
            _ => Reply::Report(&buffer[2..length.min(buffer.len())]),
        })
    }

    /// Sends `report`, a Feature report with its ID first if the device
    /// numbers its reports (`id`, else 0), to the device (SET_REPORT).
    ///
    /// # Errors
    ///
    /// The transfer's, if it failed, as it does at a device that has no
    /// such report or takes one of another length; [`Error::Invalid`] if
    /// `report` is empty or longer than [`MAX_SET_FEATURE`].
    pub fn set_feature(&self, device: &mut dyn Device, id: u8, report: &[u8]) -> Result<(), Error> {
        if report.is_empty() || report.len() > MAX_SET_FEATURE {
            return Err(Error::Invalid);
        }
        let (head, used) = self.feature_request(id, OPCODE_SET_REPORT);
        let mut bytes = [0; REQUEST_MAX + SET_REPORT_FRAME + MAX_SET_FEATURE];
        bytes[..used].copy_from_slice(&head[..used]);
        bytes[used..used + 2].copy_from_slice(&self.data_register.to_le_bytes());
        // The length counts its own two bytes; the report is at most
        // MAX_SET_FEATURE long, so it fits.
        let length = report.len() as u16 + 2;
        bytes[used + 2..used + SET_REPORT_FRAME].copy_from_slice(&length.to_le_bytes());
        let end = used + SET_REPORT_FRAME + report.len();
        bytes[used + SET_REPORT_FRAME..end].copy_from_slice(report);
        device.transfer(&mut [Message::Write(&bytes[..end])])
    }

    /// Reads the report descriptor into `out`, which holds at least
    /// [`report_length`](Self::report_length) bytes; returns them.
    pub fn read_report_descriptor<'a>(
        &self,
        device: &mut dyn Device,
        out: &'a mut [u8],
    ) -> Result<&'a [u8], Failed> {
        let length = usize::from(self.report_length);
        let out = out.get_mut(..length).ok_or(Failed::ReportLength(self.report_length))?;
        device.transfer(&mut [
            Message::Write(&self.report_register.to_le_bytes()),
            Message::Read(out),
        ])?;
        Ok(out)
    }

    /// Reads the input register into `buffer`, which holds at least
    /// [`max_input`](Self::max_input) bytes.
    pub fn read_input<'a>(
        &self,
        device: &mut dyn Device,
        buffer: &'a mut [u8],
    ) -> Result<Input<'a>, Error> {
        let max = usize::from(self.max_input);
        let buffer = buffer.get_mut(..max).ok_or(Error::Invalid)?;
        device.transfer(&mut [Message::Read(buffer)])?;
        let length = usize::from(word(buffer, 0));
        Ok(match length {
            0 => Input::Reset,
            3.. if length <= max => Input::Report(&buffer[2..length]),
            _ => Input::Bad(length),
        })
    }
}

/// What a GET_REPORT's data register held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply<'a> {
    /// The report: its ID first, if the device numbers them, then its data.
    Report(&'a [u8]),
    /// A length of 2 or less, as the length counts itself: the device has
    /// nothing to say for the report.
    Empty,
}

/// What the input register read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input<'a> {
    /// A report: its ID, if the device numbers them, then its data.
    Report(&'a [u8]),
    /// A length of 0: the device has reset, or has nothing.
    Reset,
    /// A length too short or too long: as read.
    Bad(usize),
}
