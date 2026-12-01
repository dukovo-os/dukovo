// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The BMC's interface, `/devices/ipmi0` (radix-abi `ipmi`, ADR 0661),
//! with Linux's IPMI records and requests: the `ipmi_req` and `ipmi_recv`
//! records and the `IPMICTL_*` ioctls of `linux/ipmi.h`, in their x86-64
//! layouts. The kernel serves them as Linux does: a send does the exchange
//! and keeps the answer for the open file, poll(2) finds the file
//! readable while one is kept, and a receive takes it. bmc(8),
//! hardware(8) and metricsd(8) reach the BMC through this module, by
//! systools' `ipmi`; radix-ipmi(4) describes the device.

use std::io;
use std::os::fd::{AsFd, AsRawFd};

use radix_abi::ipmi::{
    BMC_CHANNEL, DATA_MAX, RECEIVE_MESSAGE_TRUNCATED, SEND_COMMAND, SYSTEM_INTERFACE_ADDRESS,
};

use crate::checked;

/// The most bytes of a message in either direction that the kernel takes
/// (`IPMI_MAX_MSG_LENGTH`).
pub const MESSAGE_MAX: usize = DATA_MAX as usize;

/// `struct ipmi_system_interface_addr`.
#[repr(C)]
struct SystemAddress {
    addr_type: i32,
    channel: i16,
    lun: u8,
}

/// `struct ipmi_msg`.
#[repr(C)]
struct Message {
    netfn: u8,
    cmd: u8,
    data_len: u16,
    data: *mut u8,
}

/// `struct ipmi_req`.
#[repr(C)]
struct Request {
    addr: *mut SystemAddress,
    addr_len: u32,
    msgid: i64,
    msg: Message,
}

/// `struct ipmi_recv`.
#[repr(C)]
struct Received {
    recv_type: i32,
    addr: *mut SystemAddress,
    addr_len: u32,
    msgid: i64,
    msg: Message,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Request>() == 40);
    assert!(size_of::<Received>() == 48);
    assert!(size_of::<SystemAddress>() == 8);
    assert!(MESSAGE_MAX <= u16::MAX as usize);
};

/// The size of the system interface's address, which both records give.
const ADDRESS_LEN: u32 = size_of::<SystemAddress>() as u32;

/// The address type of the system interface, the BMC itself
/// (`IPMI_SYSTEM_INTERFACE_ADDR_TYPE`, 0x0C, which fits the field).
const ADDR_TYPE: i32 = SYSTEM_INTERFACE_ADDRESS as i32;

/// The system interface's channel (`IPMI_BMC_CHANNEL`, 0x0F, which fits
/// the field).
const CHANNEL: i16 = BMC_CHANNEL as i16;

/// An answer of the BMC's, as [`receive`] takes it.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    /// The number of the request it answers, as [`send`] gave it.
    pub id: i64,
    /// Its bytes, the completion code first: at most [`MESSAGE_MAX`].
    pub data: Vec<u8>,
}

/// Sends the BMC itself command `cmd` of network function `netfn`, with
/// `data`, numbered `id`. The kernel keeps the answer for `device` until
/// [`receive`] takes it.
///
/// # Errors
///
/// EMSGSIZE for data longer than the kernel takes, EBUSY while the kernel
/// keeps QUEUE_MAX answers for `device` not yet received, ENOTTY for a
/// file that is no BMC's interface.
pub fn send(device: impl AsFd, id: i64, netfn: u8, cmd: u8, data: &[u8]) -> io::Result<()> {
    let data_len =
        u16::try_from(data.len()).map_err(|_| io::Error::from_raw_os_error(libc::EMSGSIZE))?;
    let mut address = SystemAddress { addr_type: ADDR_TYPE, channel: CHANNEL, lun: 0 };
    let mut request = Request {
        addr: &raw mut address,
        addr_len: ADDRESS_LEN,
        msgid: id,
        // The kernel only reads the data, though the record's pointer is
        // not const.
        msg: Message { netfn, cmd, data_len, data: data.as_ptr().cast_mut() },
    };
    // SAFETY: the request points at an address and at `data_len` bytes of
    // data, which live through the call; the kernel reads no more than
    // the lengths the request gives, and writes neither.
    checked(unsafe {
        libc::ioctl(device.as_fd().as_raw_fd(), libc::Ioctl::from(SEND_COMMAND), &raw mut request)
    })?;
    Ok(())
}

/// Takes the oldest answer the kernel keeps for `device`. An answer longer
/// than [`MESSAGE_MAX`] is cut to it and taken, as Linux's
/// `IPMICTL_RECEIVE_MSG_TRUNC` does.
///
/// # Errors
///
/// EAGAIN when no answer is kept: [`crate::poll::wait_readable`] waits for
/// one. ENOTTY for a file that is no BMC's interface.
pub fn receive(device: impl AsFd) -> io::Result<Answer> {
    let mut address = SystemAddress { addr_type: 0, channel: 0, lun: 0 };
    let mut data = vec![0u8; MESSAGE_MAX];
    let mut received = Received {
        recv_type: 0,
        addr: &raw mut address,
        addr_len: ADDRESS_LEN,
        msgid: 0,
        msg: Message {
            netfn: 0,
            cmd: 0,
            // MESSAGE_MAX fits a u16 (checked above).
            data_len: MESSAGE_MAX as u16,
            data: data.as_mut_ptr(),
        },
    };
    // SAFETY: the record points at an address and a buffer of the sizes it
    // gives, which live through the call, and the kernel writes no more
    // than those sizes into them.
    let done = checked(unsafe {
        libc::ioctl(
            device.as_fd().as_raw_fd(),
            libc::Ioctl::from(RECEIVE_MESSAGE_TRUNCATED),
            &raw mut received,
        )
    });
    // An answer that was cut is still taken, and comes with EMSGSIZE.
    if let Err(error) = done
        && error.raw_os_error() != Some(libc::EMSGSIZE)
    {
        return Err(error);
    }
    data.truncate(usize::from(received.msg.data_len).min(MESSAGE_MAX));
    Ok(Answer { id: received.msgid, data })
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;

    #[test]
    fn the_requests_are_linuxs() {
        // _IOR('i', 13, struct ipmi_req) and _IOWR('i', 11, struct ipmi_recv).
        assert_eq!(SEND_COMMAND, 0x8028_690D);
        assert_eq!(RECEIVE_MESSAGE_TRUNCATED, 0xC030_690B);
        assert_eq!((ADDR_TYPE, CHANNEL, MESSAGE_MAX), (0x0C, 0x0F, 272));
    }

    #[test]
    fn the_records_have_linuxs_x86_64_layout() {
        assert_eq!(size_of::<Request>(), 40);
        assert_eq!(offset_of!(Request, msgid), 16);
        assert_eq!(offset_of!(Request, msg), 24);
        assert_eq!(offset_of!(Message, data), 8);
        assert_eq!(size_of::<Received>(), 48);
        assert_eq!(offset_of!(Received, addr_len), 16);
        assert_eq!(offset_of!(Received, msgid), 24);
        assert_eq!(offset_of!(Received, msg), 32);
    }

    #[test]
    fn a_file_that_is_no_bmcs_interface_refuses_both() {
        let null = std::fs::OpenOptions::new().read(true).write(true).open("/dev/null").unwrap();
        let sent = send(&null, 1, 0x06, 0x01, &[]).unwrap_err();
        assert_eq!(sent.raw_os_error(), Some(libc::ENOTTY));
        assert_eq!(receive(&null).unwrap_err().raw_os_error(), Some(libc::ENOTTY));
    }

    #[test]
    fn data_longer_than_a_record_says_is_refused_before_it_is_sent() {
        let null = std::fs::File::open("/dev/null").unwrap();
        let long = vec![0u8; usize::from(u16::MAX) + 1];
        let refused = send(&null, 1, 0x06, 0x01, &long).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(libc::EMSGSIZE));
    }
}
