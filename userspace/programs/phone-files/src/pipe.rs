// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The packets of a phone or camera, as its file `/devices/image0` passes
//! them (radix-image(4)).

use std::fs::File;
use std::io::{self, Read, Write};
use std::time::Duration;

use radix_abi::still_image::{
    ABOUT, CLEAR_PIPES, END_TRANSFER, PACKET_MAX, RECEIVE_REQUEST, SEND_REQUEST, StillImageAbout,
    TAKE_EVENT, TIME_LIMIT, TRANSFER_MAX,
};
use sysapi::kernel;

/// The most bytes of one transfer, a multiple of every packet's size.
pub const TRANSFER: usize = TRANSFER_MAX as usize;

/// Why a transfer or a request brought nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device refused it, and says why in its status.
    Refused,
    /// Its time was up, and it was stopped.
    TimedOut,
    /// It was not answered as USB has it.
    Broken,
    /// The device was unplugged.
    Unplugged,
}

/// What a device says of itself before it is asked anything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// Its maker's USB number.
    pub vendor: u16,
    /// Its own.
    pub product: u16,
    /// The bytes of a full packet from it.
    pub packet_in: usize,
    /// The bytes of a full packet to it.
    pub packet_out: usize,
    /// Those of a full packet of its events, 0 if it tells of none.
    pub packet_event: usize,
}

/// A way to pass packets to a device and back.
pub trait Pipe {
    /// What the device is.
    fn about(&self) -> About;
    /// Receives up to `into.len()` bytes, a multiple of the packet size and
    /// at most [`TRANSFER`]: less when the device ended a phase.
    ///
    /// # Errors
    ///
    /// Why nothing came.
    fn receive(&mut self, into: &mut [u8]) -> Result<usize, Fault>;
    /// Sends `bytes`, at most [`TRANSFER`]. Unless they are a multiple of the
    /// packet size, they end a phase.
    ///
    /// # Errors
    ///
    /// Why they were not sent, or not all.
    fn send(&mut self, bytes: &[u8]) -> Result<(), Fault>;
    /// Sends an empty packet, which ends a phase of full ones.
    ///
    /// # Errors
    ///
    /// Why it was not sent.
    fn end(&mut self) -> Result<(), Fault>;
    /// Makes the class's request `number` with `bytes`.
    ///
    /// # Errors
    ///
    /// Why the device did not take it.
    fn request(&mut self, number: u8, bytes: &[u8]) -> Result<(), Fault>;
    /// Makes the class's request `number`, whose answer goes `into`; says how
    /// long it is.
    ///
    /// # Errors
    ///
    /// Why there was none.
    fn answer(&mut self, number: u8, into: &mut [u8]) -> Result<usize, Fault>;
    /// Clears both pipes' halts.
    ///
    /// # Errors
    ///
    /// Why they are not clear.
    fn clear(&mut self) -> Result<(), Fault>;
    /// Has each transfer from now on fail once it took `time`.
    fn limit(&mut self, time: Duration);
    /// Waits for `time`, for the device to come round.
    fn rest(&mut self, time: Duration);
    /// The next packet of the device's events, if one waits.
    ///
    /// # Errors
    ///
    /// [`Fault::Unplugged`] once the device is.
    fn event(&mut self) -> Result<Option<Vec<u8>>, Fault>;
}

/// What the kernel's `error` says of a transfer.
fn fault(error: &io::Error) -> Fault {
    match error.raw_os_error() {
        Some(libc::EPIPE) => Fault::Refused,
        // A signal stops a transfer as its time does.
        Some(libc::ETIMEDOUT | libc::EINTR) => Fault::TimedOut,
        Some(libc::ENXIO) => Fault::Unplugged,
        _ => Fault::Broken,
    }
}

/// A phone or camera, as the program that has its file open holds it.
#[derive(Debug)]
pub struct Device {
    file: File,
    about: About,
}

impl Device {
    /// The device whose file is open as `file`, to read and to write.
    ///
    /// # Errors
    ///
    /// What asking what it is fails with: ENOTTY for another file than a
    /// phone's or camera's, ENXIO once it is unplugged; and
    /// `ErrorKind::InvalidData` for one whose packets hold nothing.
    pub fn new(file: File) -> io::Result<Device> {
        let mut bytes = [0; StillImageAbout::SIZE];
        kernel::control(&file, ABOUT, 0, &mut bytes).map_err(kernel::io_error)?;
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let about = About {
            vendor: word(StillImageAbout::OFFSET_VENDOR),
            product: word(StillImageAbout::OFFSET_PRODUCT),
            packet_in: word(StillImageAbout::OFFSET_PACKET_IN).into(),
            packet_out: word(StillImageAbout::OFFSET_PACKET_OUT).into(),
            packet_event: word(StillImageAbout::OFFSET_PACKET_EVENT).into(),
        };
        let fits = |packet: usize| packet > 0 && TRANSFER.is_multiple_of(packet);
        if !fits(about.packet_in) || !fits(about.packet_out) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "packets of no size there is"));
        }
        Ok(Device { file, about })
    }

    /// The device's file, which can be read once an event waits or the
    /// device is unplugged.
    #[must_use]
    pub fn file(&self) -> &File {
        &self.file
    }

    fn ask(&self, request: u32, argument: u64, bytes: &mut [u8]) -> Result<usize, Fault> {
        kernel::control(&self.file, request, argument, bytes)
            .map(|count| usize::try_from(count).unwrap_or(usize::MAX))
            .map_err(|status| fault(&kernel::io_error(status)))
    }
}

impl Pipe for Device {
    fn about(&self) -> About {
        self.about
    }

    fn receive(&mut self, into: &mut [u8]) -> Result<usize, Fault> {
        self.file.read(into).map_err(|e| fault(&e))
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        let sent = self.file.write(bytes).map_err(|e| fault(&e))?;
        if sent == bytes.len() { Ok(()) } else { Err(Fault::Broken) }
    }

    fn end(&mut self) -> Result<(), Fault> {
        self.ask(END_TRANSFER, 0, &mut []).map(|_| ())
    }

    fn request(&mut self, number: u8, bytes: &[u8]) -> Result<(), Fault> {
        // The kernel takes the bytes from memory that could be changed.
        let mut bytes = bytes.to_vec();
        self.ask(SEND_REQUEST, number.into(), &mut bytes).map(|_| ())
    }

    fn answer(&mut self, number: u8, into: &mut [u8]) -> Result<usize, Fault> {
        self.ask(RECEIVE_REQUEST, number.into(), into).map(|count| count.min(into.len()))
    }

    fn clear(&mut self) -> Result<(), Fault> {
        self.ask(CLEAR_PIPES, 0, &mut []).map(|_| ())
    }

    fn limit(&mut self, time: Duration) {
        let time = u64::try_from(time.as_millis()).unwrap_or(0);
        // It takes any number of milliseconds that fits it.
        let _ = self.ask(TIME_LIMIT, time.min(u32::MAX.into()), &mut []);
    }

    fn rest(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn event(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        let mut packet = vec![0; PACKET_MAX as usize];
        match kernel::control(&self.file, TAKE_EVENT, 0, &mut packet).map_err(kernel::io_error) {
            Ok(count) => {
                packet.truncate(usize::try_from(count).unwrap_or(usize::MAX));
                Ok(Some(packet))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(fault(&e)),
        }
    }
}
