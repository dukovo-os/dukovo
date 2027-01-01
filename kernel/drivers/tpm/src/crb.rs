// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command response buffer interface (CRB, TCG PC Client Platform TPM
//! Profile, section 6.5): the command is written into a buffer, a register
//! starts it, and the answer is read from a buffer.
//!
//! The control area is where the `TPM2` table says, and names the two
//! buffers ([`buffers`]). A chip on the LPC or SPI bus's fixed page also has
//! locality registers below it. A firmware TPM may have its control area
//! and buffers in memory the firmware reserved, and may need an ACPI method
//! to notice the start register (start methods 2 and 8); such a one is used
//! without localities, `cmdReady` and `goIdle`, as Linux drives it
//! (`drivers/char/tpm/tpm_crb.c`).

use crate::{
    BUFFER_SIZE, COMMAND_TIMEOUT_US, Error, HEADER_SIZE, Registers, TIMEOUT_A_US, TIMEOUT_B_US,
    TIMEOUT_C_US, Transport, answer_size, wait_for,
};

/// The bytes of the control area.
pub const CONTROL_SIZE: usize = 0x30;
/// The bytes of the locality registers that are used.
pub const LOCALITY_SIZE: usize = 0x10;

pub(crate) const LOC_STATE: usize = 0x00;
pub(crate) const LOC_CTRL: usize = 0x08;

pub(crate) const LOC_STATE_ASSIGNED: u32 = 0x02;
pub(crate) const LOC_STATE_VALID: u32 = 0x80;
pub(crate) const LOC_REQUEST: u32 = 0x01;
pub(crate) const LOC_RELINQUISH: u32 = 0x02;

pub(crate) const REQUEST: usize = 0x00;
pub(crate) const STATUS: usize = 0x04;
pub(crate) const CANCEL: usize = 0x08;
pub(crate) const START: usize = 0x0c;
pub(crate) const COMMAND_SIZE: usize = 0x18;
pub(crate) const COMMAND_ADDRESS: usize = 0x1c;
pub(crate) const RESPONSE_SIZE: usize = 0x24;
pub(crate) const RESPONSE_ADDRESS: usize = 0x28;

pub(crate) const REQUEST_COMMAND_READY: u32 = 0x01;
pub(crate) const REQUEST_GO_IDLE: u32 = 0x02;
pub(crate) const STATUS_ERROR: u32 = 0x01;

/// Where the chip's command and answer buffers are, as the control area
/// says. Each length is at least [`HEADER_SIZE`] and at most
/// [`BUFFER_SIZE`], and each address a multiple of 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffers {
    /// The command buffer's physical address.
    pub command: u64,
    /// The bytes of it that may be used.
    pub command_len: usize,
    /// The answer buffer's physical address, often the command's.
    pub response: u64,
    /// The bytes of it that may be used.
    pub response_len: usize,
}

/// Reads where the buffers are from the control area `control`.
///
/// # Errors
///
/// [`Error::NoDevice`] if the registers do not name buffers a command fits.
pub fn buffers(control: &impl Registers) -> Result<Buffers, Error> {
    let address = |at| u64::from(control.read32(at)) | u64::from(control.read32(at + 4)) << 32;
    let length = |at| (control.read32(at) as usize).min(BUFFER_SIZE);
    let buffers = Buffers {
        command: address(COMMAND_ADDRESS),
        command_len: length(COMMAND_SIZE),
        response: address(RESPONSE_ADDRESS),
        response_len: length(RESPONSE_SIZE),
    };
    let usable = |address: u64, len: usize| {
        address != 0
            && address != u64::MAX
            && address.is_multiple_of(4)
            && address.checked_add(len as u64).is_some()
            && len >= HEADER_SIZE
    };
    if usable(buffers.command, buffers.command_len)
        && usable(buffers.response, buffers.response_len)
    {
        Ok(buffers)
    } else {
        Err(Error::NoDevice)
    }
}

/// A TPM behind a command response buffer.
pub struct Crb<R> {
    control: R,
    locality: Option<R>,
    command: R,
    response: R,
    buffers: Buffers,
    acpi_start: bool,
}

/// The windows a [`Crb`] is made of.
pub struct Windows<R> {
    /// The control area, [`CONTROL_SIZE`] bytes.
    pub control: R,
    /// Locality 0's registers, where the chip has them.
    pub locality: Option<R>,
    /// The command buffer.
    pub command: R,
    /// The answer buffer.
    pub response: R,
}

impl<R: Registers> Crb<R> {
    /// The TPM behind `windows`, whose buffers are `buffers` long.
    /// `acpi_start` says that each start is followed by
    /// [`Registers::acpi_start`] of the control area.
    pub fn new(windows: Windows<R>, buffers: Buffers, acpi_start: bool) -> Crb<R> {
        let Windows { control, locality, command, response } = windows;
        Crb { control, locality, command, response, buffers, acpi_start }
    }

    fn request_locality(&self) -> Result<(), Error> {
        let Some(locality) = &self.locality else { return Ok(()) };
        locality.write32(LOC_CTRL, LOC_REQUEST);
        wait_for(locality, TIMEOUT_A_US, || {
            let held = LOC_STATE_ASSIGNED | LOC_STATE_VALID;
            let state = locality.read32(LOC_STATE);
            state != u32::MAX && state & held == held
        })
    }

    /// Gives the locality back, and waits until the chip has taken it: the
    /// next command would otherwise see it still held and go on with a
    /// locality that is then gone.
    fn give_up_locality(&self) {
        let Some(locality) = &self.locality else { return };
        locality.write32(LOC_CTRL, LOC_RELINQUISH);
        // A chip that keeps it leaves it to the next command, which asks.
        let _ = wait_for(locality, TIMEOUT_C_US, || {
            locality.read32(LOC_STATE) & LOC_STATE_ASSIGNED == 0
        });
    }

    /// Asks for `request` and waits until the chip has done it, which it
    /// shows by clearing the bit.
    fn request(&self, request: u32) -> Result<(), Error> {
        self.control.write32(REQUEST, request);
        wait_for(&self.control, TIMEOUT_C_US, || self.control.read32(REQUEST) & request == 0)
    }

    fn start(&self) -> Result<(), Error> {
        // Intel's firmware TPMs of Haswell name the ACPI method alone and
        // need the register too, so it is written for every method.
        self.control.write32(START, 1);
        if self.acpi_start && !self.control.acpi_start() {
            return Err(Error::NotStarted);
        }
        Ok(())
    }

    fn ended(&self, limit_us: u64) -> Result<(), Error> {
        wait_for(&self.control, limit_us, || self.control.read32(START) & 1 == 0)
    }

    fn cancel(&self) {
        self.control.write32(CANCEL, 1);
        if self.acpi_start {
            // A firmware TPM notices the cancel as it notices a start; one
            // it does not take leaves nothing else to try.
            let _ = self.control.acpi_start();
        }
        // A chip that does not give the command up is left as it is: the
        // next command's cmdReady fails if it is still at work.
        let _ = self.ended(TIMEOUT_B_US);
        self.control.write32(CANCEL, 0);
    }

    fn exchange(&self, buffer: &mut [u8], len: usize) -> Result<usize, Error> {
        if !self.acpi_start {
            self.request(REQUEST_COMMAND_READY)?;
        }
        self.control.write32(CANCEL, 0);
        self.command.copy_out(&buffer[..len]);
        self.start()?;
        if let Err(err) = self.ended(COMMAND_TIMEOUT_US) {
            self.cancel();
            return Err(err);
        }
        if self.control.read32(STATUS) & STATUS_ERROR != 0 {
            return Err(Error::Failed);
        }
        let room = buffer.len().min(self.buffers.response_len);
        let header = buffer.get_mut(..HEADER_SIZE).ok_or(Error::BadAnswer)?;
        self.response.copy_in(header);
        let size = answer_size(header, room)?;
        self.response.copy_in(&mut buffer[..size]);
        Ok(size)
    }
}

impl<R: Registers> Transport for Crb<R> {
    fn transmit(&mut self, buffer: &mut [u8], len: usize) -> Result<usize, Error> {
        let room = buffer.len().min(self.buffers.command_len);
        if !(HEADER_SIZE..=room).contains(&len) {
            return Err(Error::BadCommand);
        }
        self.request_locality()?;
        let answer = self.exchange(buffer, len);
        if !self.acpi_start {
            // A chip that does not go idle is asked to be ready again at the
            // next command, which fails if it cannot.
            let _ = self.request(REQUEST_GO_IDLE);
        }
        self.give_up_locality();
        answer
    }
}
