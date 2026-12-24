// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The interface requests of `ioctl` (ADR 0638): `SIOCGIFNAME`,
//! `SIOCGIFFLAGS`, `SIOCSIFFLAGS`, `SIOCGIFINDEX` and `SIOCGIFTXQLEN`,
//! which busybox's `ip link` and `ifconfig` and musl's `if_nametoindex`
//! and `if_indextoname` use where getifaddrs(3) and `ip` of iproute2 use
//! netlink.
//!
//! The kernel forwards the five requests (`radix_linux::flags::
//! is_interface_request`) with the program's descriptor and the address of
//! a `struct ifreq`, and linuxd answers them from the links its netlink
//! sockets list: the network space the caller is in, or the machine's
//! network for a caller in none. So `ip link` and the requests always
//! agree on the names, the numbers, the flags and the queue length, and a
//! request to set the flags brings a space's `lo` up or down as
//! `RTM_NEWLINK` with `IFF_UP` does (`answer`). The checks and their order
//! are Linux's: `sock_ioctl` reads the record, then `dev_ioctl` asks for
//! CAP_NET_ADMIN of a request to set before it looks for the interface.
//!
//! When `ip link set lo up` says "Inappropriate ioctl for device" the
//! request did not get here: the program has no linuxd, or its descriptor
//! is no socket. When it says "Operation not permitted" read the space's
//! rights (`space`): the machine's links are the kernel's to set, and a
//! space's through a capability with the control right only.

use radix_linux::flags;

use crate::call::{Answer, Process, read_value};

use super::answer::{TX_QUEUE_LEN, find};
use super::machine::{self, Link};
use super::space::Space;
use super::wire::Lookup;
use super::{Netlinks, id_of};

/// The size of a `struct ifreq` on x86-64: an interface's name and a union
/// as wide as a `struct ifmap`.
const IFREQ: usize = 40;
/// The size of the name in a `struct ifreq`, `IFNAMSIZ`.
const IFNAMSIZ: usize = 16;
/// Where the union is: `ifr_ifindex` as an `int` and `ifr_flags` as a
/// `short` are at its start.
const UNION: usize = IFNAMSIZ;
/// `IFF_UP`, the one flag a request to set the flags reads.
const IFF_UP: u16 = 0x1;

/// ioctl(fd, request, address) of one of the five interface requests, with
/// the checks of Linux's `sock_ioctl` and `dev_ioctl` in their order.
pub(super) fn ioctl(netlinks: &Netlinks, process: &mut dyn Process, args: &[u64; 6]) -> Answer {
    // The descriptor is an `int` and the request an `unsigned int`.
    let (fd, request, address) = (args[0] as i32, args[1] as u32, args[2]);
    // Any other request is the kernel's own `ioctl` to answer, but one that
    // got here is refused as Linux refuses it.
    if !is_socket(netlinks, process, fd)? || !flags::is_interface_request(request) {
        return Err(libc::ENOTTY);
    }
    let mut ifreq: [u8; IFREQ] = read_value(process, address)?;
    // `dev_ioctl` ends the name at its last byte whatever it holds, and the
    // record is copied back with that byte as it left it.
    ifreq[IFNAMSIZ - 1] = 0;
    let space = process.network_space()?;
    if request == flags::SIOCSIFFLAGS {
        return set_flags(netlinks, space, &ifreq);
    }
    let links = links_of(netlinks, space.as_deref())?;
    let link = if request == flags::SIOCGIFNAME {
        let index = u32::from_ne_bytes(word(&ifreq, UNION));
        find(&links, Lookup::Index(index))
    } else {
        find(&links, Lookup::Name(name_of(&ifreq)))
    };
    let link = link.ok_or(libc::ENODEV)?;
    match request {
        flags::SIOCGIFNAME => {
            let name = link.name.as_bytes();
            let length = name.len().min(IFNAMSIZ - 1);
            ifreq[..length].copy_from_slice(&name[..length]);
            ifreq[length] = 0;
        }
        // `(short) dev_get_flags`: IFF_LOWER_UP and the flags above the
        // low sixteen bits are not shown.
        flags::SIOCGIFFLAGS => {
            ifreq[UNION..UNION + 2].copy_from_slice(&(link.flags as u16).to_ne_bytes());
        }
        flags::SIOCGIFINDEX => ifreq[UNION..UNION + 4].copy_from_slice(&link.index.to_ne_bytes()),
        // SIOCGIFTXQLEN, the last of the five: `ifr_qlen`, an `int`, which
        // is the IFLA_TXQLEN of the link's message.
        _ => ifreq[UNION..UNION + 4].copy_from_slice(&TX_QUEUE_LEN.to_ne_bytes()),
    }
    process.write(address, &ifreq)?;
    Ok(0)
}

/// Whether `fd` is a socket the requests are made on: one of the kernel's,
/// or a netlink socket, which Linux answers them on too. EBADF if it is not
/// open.
fn is_socket(netlinks: &Netlinks, process: &mut dyn Process, fd: i32) -> Result<bool, i32> {
    if process.is_kernel_socket(fd)? {
        return Ok(true);
    }
    // A netlink socket is a file of linuxd's filesystem, whose node number
    // is the socket's (`calls::call`).
    Ok(process.node_of(fd).ok().and_then(id_of).is_some_and(|id| netlinks.exists(id)))
}

/// SIOCSIFFLAGS: brings the interface `ifreq` names up or down as `IFF_UP`
/// of its `ifr_flags` says; the other flags change nothing, as in a netlink
/// request. A caller needs the control right of its space, whether or not
/// the flags would change, and before any interface is looked for, as Linux
/// asks `ns_capable(CAP_NET_ADMIN)` first. The machine's links are the
/// kernel's, so a caller in no space has none.
fn set_flags(
    netlinks: &Netlinks,
    space: Option<std::sync::Arc<dyn Space>>,
    ifreq: &[u8; IFREQ],
) -> Answer {
    let space = space.filter(|space| space.control()).ok_or(libc::EPERM)?;
    let links = links_of(netlinks, Some(&*space))?;
    let link = find(&links, Lookup::Name(name_of(ifreq))).ok_or(libc::ENODEV)?;
    let up = u16::from_ne_bytes([ifreq[UNION], ifreq[UNION + 1]]) & IFF_UP != 0;
    space.set_link(link.index, up)?;
    Ok(0)
}

/// The links the caller sees: its network space's, or the machine's.
fn links_of(netlinks: &Netlinks, space: Option<&dyn Space>) -> Result<Vec<Link>, i32> {
    match space {
        Some(space) => {
            Ok(space.links()?.iter().map(|link| machine::link_of_space(link, None)).collect())
        }
        None => Ok(netlinks.machine.links()),
    }
}

/// The interface name in `ifreq`, up to its first NUL.
fn name_of(ifreq: &[u8; IFREQ]) -> &[u8] {
    let length = ifreq[..IFNAMSIZ].iter().take_while(|&&byte| byte != 0).count();
    &ifreq[..length]
}

/// The four bytes of `ifreq` at `at`.
fn word(ifreq: &[u8; IFREQ], at: usize) -> [u8; 4] {
    [ifreq[at], ifreq[at + 1], ifreq[at + 2], ifreq[at + 3]]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use radix_abi::capability::ObjectKind;

    use super::super::machine::Fixed;
    use super::super::socket::Origin;
    use super::super::space::{FakeSpace, SpaceLink};
    use super::super::{NoFiles, node_of};
    use super::*;
    use crate::call::{Fake, Who};

    /// Where the program keeps its `struct ifreq`, in memory of 64 bytes
    /// from there.
    const ADDRESS: u64 = 0x1000;
    /// `IFF_LOOPBACK` and `IFF_RUNNING`, which a link that is up shows with
    /// `IFF_UP`.
    const IFF_LOOPBACK: u16 = 0x8;
    const IFF_RUNNING: u16 = 0x40;
    /// The flags of `lo` that is up, and of `eth0` that is up: with
    /// `IFF_BROADCAST` and `IFF_MULTICAST`.
    const LO_UP: u16 = IFF_UP | IFF_LOOPBACK | IFF_RUNNING;
    const ETH0_UP: u16 = IFF_UP | IFF_RUNNING | 0x2 | 0x1000;
    /// The sizes of other requests: `SIOCGIFCONF` and `FIONBIO`.
    const SIOCGIFCONF: u32 = 0x8912;
    const FIONBIO: u32 = 0x5421;

    /// A program, and the linuxd that answers it, on the machine of QEMU
    /// (`lo` and `net0`).
    struct Session {
        netlinks: Netlinks,
        process: Fake,
    }

    impl Session {
        fn new() -> Session {
            let machine = Box::new(Fixed::qemu());
            let netlinks = Netlinks::with_machine(Box::new(NoFiles), machine);
            let process = Fake::new(Who::default(), ADDRESS, 64);
            Session { netlinks, process }
        }

        /// A program in `space`.
        fn in_space(space: &Arc<FakeSpace>) -> Session {
            let mut session = Session::new();
            let space: Arc<dyn Space> = space.clone();
            session.process.space = Ok(Some(space));
            session
        }

        /// `request` on descriptor `fd` with the record `ifreq` in the
        /// program's memory.
        fn ioctl(&mut self, fd: i32, request: u32, ifreq: &[u8; IFREQ]) -> Answer {
            self.process.write(ADDRESS, ifreq).unwrap();
            self.at(ADDRESS, fd, request)
        }

        /// `request` on descriptor `fd` with the record at `address`.
        fn at(&mut self, address: u64, fd: i32, request: u32) -> Answer {
            let args = [fd as u64, u64::from(request), address, 0, 0, 0];
            self.netlinks.interface_ioctl(&mut self.process, &args)
        }

        /// The record in the program's memory.
        fn record(&mut self) -> [u8; IFREQ] {
            read_value(&mut self.process, ADDRESS).unwrap()
        }

        /// `request` on a socket of the kernel's, with the record `ifreq`:
        /// the answer, and the record after.
        fn ask(&mut self, request: u32, ifreq: &[u8; IFREQ]) -> (Answer, [u8; IFREQ]) {
            let socket = self.process.open_socket().unwrap();
            let answer = self.ioctl(socket, request, ifreq);
            let record = self.record();
            self.process.descriptors.remove(&socket);
            (answer, record)
        }

        /// The flags of interface `name`.
        fn flags(&mut self, name: &str) -> Result<u16, i32> {
            let (answer, record) = self.ask(flags::SIOCGIFFLAGS, &named(name));
            answer.map(|_| u16::from_ne_bytes([record[UNION], record[UNION + 1]]))
        }

        /// The number of interface `name`.
        fn index(&mut self, name: &str) -> Result<u32, i32> {
            let (answer, record) = self.ask(flags::SIOCGIFINDEX, &named(name));
            answer.map(|_| u32::from_ne_bytes(word(&record, UNION)))
        }

        /// The transmit queue length of interface `name`.
        fn queue_length(&mut self, name: &str) -> Result<u32, i32> {
            let (answer, record) = self.ask(flags::SIOCGIFTXQLEN, &named(name));
            answer.map(|_| u32::from_ne_bytes(word(&record, UNION)))
        }

        /// The name of interface `index`.
        fn name(&mut self, index: u32) -> Result<String, i32> {
            let mut ifreq = [0u8; IFREQ];
            ifreq[UNION..UNION + 4].copy_from_slice(&index.to_ne_bytes());
            let (answer, record) = self.ask(flags::SIOCGIFNAME, &ifreq);
            answer.map(|_| String::from_utf8(name_of(&record).to_vec()).unwrap())
        }

        /// SIOCSIFFLAGS of interface `name` to `flags`.
        fn set(&mut self, name: &str, flags: u16) -> Answer {
            let mut ifreq = named(name);
            ifreq[UNION..UNION + 2].copy_from_slice(&flags.to_ne_bytes());
            self.ask(flags::SIOCSIFFLAGS, &ifreq).0
        }
    }

    /// A `struct ifreq` that names interface `name` and holds nothing else.
    fn named(name: &str) -> [u8; IFREQ] {
        let mut ifreq = [0u8; IFREQ];
        ifreq[..name.len()].copy_from_slice(name.as_bytes());
        ifreq
    }

    /// `space`'s `lo` brought down, with no call to show for it.
    fn lo_down(space: &FakeSpace) {
        space.state.lock().unwrap().links[0].up = false;
    }

    #[test]
    fn the_flags_of_lo_are_read_as_netlink_shows_them_up_and_down() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        // IFF_LOWER_UP is above the short `ifr_flags`, as in Linux's
        // `(short) dev_get_flags`.
        assert_eq!(session.flags("lo"), Ok(LO_UP));
        assert_eq!(session.flags("eth0"), Ok(ETH0_UP));
        lo_down(&space);
        assert_eq!(session.flags("lo"), Ok(IFF_LOOPBACK));
    }

    #[test]
    fn a_get_agrees_with_the_links_netlink_lists() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        let listed = super::super::space::SpaceMachine::new(&*space, "/nowhere");
        for link in machine::Machine::links(&listed) {
            assert_eq!(session.flags(&link.name), Ok(link.flags as u16), "{}", link.name);
            assert_eq!(session.index(&link.name), Ok(link.index), "{}", link.name);
            assert_eq!(session.queue_length(&link.name), Ok(1000), "{}", link.name);
            assert_eq!(session.name(link.index), Ok(link.name.clone()));
        }
    }

    #[test]
    fn the_queue_length_is_the_one_netlink_gives_and_an_unknown_link_has_none() {
        let space = Arc::new(FakeSpace::new(false));
        let mut session = Session::in_space(&space);
        // The 1000 of IFLA_TXQLEN, which `a_link_is_laid_out_as_linux_lays_out_lo`
        // pins, is Linux's for `lo` and a card alike.
        assert_eq!(session.queue_length("lo"), Ok(TX_QUEUE_LEN));
        assert_eq!(session.queue_length("eth0"), Ok(1000));
        assert_eq!(session.queue_length("eth9"), Err(libc::ENODEV));
    }

    #[test]
    fn setting_iff_up_brings_lo_up_and_leaving_it_out_brings_it_down() {
        let space = Arc::new(FakeSpace::new(true));
        lo_down(&space);
        let mut session = Session::in_space(&space);
        assert_eq!(session.set("lo", IFF_UP), Ok(0));
        assert_eq!(space.calls(), ["set_link 1 true"]);
        assert_eq!(session.flags("lo"), Ok(LO_UP));
        assert_eq!(session.set("lo", 0), Ok(0));
        assert_eq!(space.calls(), ["set_link 1 true", "set_link 1 false"]);
        assert_eq!(session.flags("lo"), Ok(IFF_LOOPBACK));
    }

    #[test]
    fn the_other_flags_of_a_set_are_ignored() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        // Every bit but IFF_UP, as `ifconfig lo -promisc` and the like
        // leave them: lo goes down.
        assert_eq!(session.set("lo", 0xfffe), Ok(0));
        assert_eq!(space.calls(), ["set_link 1 false"]);
        assert_eq!(session.set("lo", 0x8001), Ok(0));
        assert_eq!(space.calls(), ["set_link 1 false", "set_link 1 true"]);
    }

    #[test]
    fn a_set_is_refused_without_the_control_right_even_if_nothing_would_change() {
        let space = Arc::new(FakeSpace::new(false));
        let mut session = Session::in_space(&space);
        assert_eq!(session.set("lo", LO_UP), Err(libc::EPERM));
        assert_eq!(session.set("lo", IFF_UP), Err(libc::EPERM));
        // Before the interface is looked for, as `dev_ioctl` does.
        assert_eq!(session.set("nothere", IFF_UP), Err(libc::EPERM));
        assert!(space.calls().is_empty());
        // A get needs no right.
        assert_eq!(session.flags("lo"), Ok(LO_UP));
    }

    #[test]
    fn a_caller_in_no_space_may_not_set_the_machines_links() {
        let mut session = Session::new();
        assert_eq!(session.set("lo", LO_UP), Err(libc::EPERM));
        assert_eq!(session.set("net0", 0), Err(libc::EPERM));
        assert_eq!(session.set("nothere", IFF_UP), Err(libc::EPERM));
    }

    #[test]
    fn what_the_space_refuses_is_passed_on() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        // eth0's state is the segment's.
        assert_eq!(session.set("eth0", 0), Err(libc::EOPNOTSUPP));
        assert_eq!(session.set("nothere", IFF_UP), Err(libc::ENODEV));
        assert!(space.calls().is_empty());
    }

    #[test]
    fn a_name_or_number_that_is_none_of_the_callers_links_is_enodev() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        assert_eq!(session.flags("eth9"), Err(libc::ENODEV));
        assert_eq!(session.index("eth9"), Err(libc::ENODEV));
        assert_eq!(session.queue_length("eth9"), Err(libc::ENODEV));
        assert_eq!(session.flags(""), Err(libc::ENODEV));
        // net0 is the machine's, not this space's.
        assert_eq!(session.index("net0"), Err(libc::ENODEV));
        for index in [0, 3, 9, u32::MAX] {
            assert_eq!(session.name(index), Err(libc::ENODEV), "{index}");
        }
    }

    #[test]
    fn an_index_gives_the_name_and_the_name_gives_the_index_back() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        for index in [1, 2] {
            let name = session.name(index).unwrap();
            assert_eq!(session.index(&name), Ok(index));
        }
        assert_eq!(session.name(1).as_deref(), Ok("lo"));
        assert_eq!(session.name(2).as_deref(), Ok("eth0"));
    }

    #[test]
    fn a_name_of_sixteen_bytes_with_no_nul_ends_at_the_fifteenth() {
        let space = Arc::new(FakeSpace::new(true));
        space.state.lock().unwrap().links.push(SpaceLink {
            index: 3,
            up: true,
            loopback: false,
            mtu: 1500,
            name: "fifteen-letters".into(),
            addresses: Vec::new(),
        });
        let mut session = Session::in_space(&space);
        let mut ifreq = [b'x'; IFREQ];
        ifreq[..16].copy_from_slice(b"fifteen-lettersX");
        let (answer, record) = session.ask(flags::SIOCGIFINDEX, &ifreq);
        assert_eq!(answer, Ok(0));
        assert_eq!(u32::from_ne_bytes(word(&record, UNION)), 3);
        // The record comes back with the name ended, as `dev_ioctl` leaves
        // it.
        assert_eq!(&record[..16], b"fifteen-letters\0");
        // A link whose name fills the field is told to the program as far
        // as it fits.
        let name = session.name(3).unwrap();
        assert_eq!(name, "fifteen-letters");
    }

    #[test]
    fn a_get_gives_back_the_whole_record_with_only_its_answer_changed() {
        let mut session = Session::new();
        let mut ifreq = [0xa5u8; IFREQ];
        ifreq[..3].copy_from_slice(b"lo\0");
        // The name's last byte comes back as NUL, as `dev_ioctl` left it.
        let mut expected = ifreq;
        expected[IFNAMSIZ - 1] = 0;
        let (answer, record) = session.ask(flags::SIOCGIFFLAGS, &ifreq);
        assert_eq!(answer, Ok(0));
        expected[UNION..UNION + 2].copy_from_slice(&LO_UP.to_ne_bytes());
        assert_eq!(record, expected);
        // The index and the queue length fill the `int` and nothing past it.
        let (_, record) = session.ask(flags::SIOCGIFINDEX, &ifreq);
        let mut expected = ifreq;
        expected[IFNAMSIZ - 1] = 0;
        expected[UNION..UNION + 4].copy_from_slice(&1u32.to_ne_bytes());
        assert_eq!(record, expected);
        let (_, record) = session.ask(flags::SIOCGIFTXQLEN, &ifreq);
        expected[UNION..UNION + 4].copy_from_slice(&1000u32.to_ne_bytes());
        assert_eq!(record, expected);
        // The name ends where the link's does, and the bytes after it are
        // the program's, as `strscpy` leaves them.
        let mut ifreq = [0xa5u8; IFREQ];
        ifreq[UNION..UNION + 4].copy_from_slice(&2u32.to_ne_bytes());
        let (_, record) = session.ask(flags::SIOCGIFNAME, &ifreq);
        let mut expected = ifreq;
        expected[..5].copy_from_slice(b"net0\0");
        expected[IFNAMSIZ - 1] = 0;
        assert_eq!(record, expected);
    }

    #[test]
    fn a_set_writes_nothing_back() {
        let space = Arc::new(FakeSpace::new(true));
        let mut session = Session::in_space(&space);
        let mut ifreq = [0xa5u8; IFREQ];
        ifreq[..3].copy_from_slice(b"lo\0");
        let (answer, record) = session.ask(flags::SIOCSIFFLAGS, &ifreq);
        assert_eq!(answer, Ok(0));
        assert_eq!(record, ifreq);
    }

    #[test]
    fn a_caller_in_no_space_sees_the_machines_links() {
        let mut session = Session::new();
        assert_eq!(session.flags("lo"), Ok(LO_UP));
        assert_eq!(session.flags("net0"), Ok(IFF_UP | IFF_RUNNING | 0x2 | 0x1000));
        assert_eq!(session.index("net0"), Ok(2));
        assert_eq!(session.queue_length("net0"), Ok(1000));
        assert_eq!(session.name(2).as_deref(), Ok("net0"));
        assert_eq!(session.index("eth0"), Err(libc::ENODEV));
    }

    #[test]
    fn a_space_that_cannot_be_had_is_not_taken_for_the_machine() {
        let mut session = Session::new();
        session.process.space = Err(libc::EMFILE);
        assert_eq!(session.flags("lo"), Err(libc::EMFILE));
        assert_eq!(session.set("lo", IFF_UP), Err(libc::EMFILE));
    }

    #[test]
    fn a_descriptor_that_is_no_socket_is_enotty_and_one_that_is_not_open_is_ebadf() {
        let mut session = Session::new();
        let ifreq = named("lo");
        // A file with a node number that is no netlink socket's, and one of
        // another kind.
        session.process.descriptors.insert(5, (ObjectKind::File, Some(77)));
        session.process.descriptors.insert(6, (ObjectKind::Directory, None));
        for request in [
            flags::SIOCGIFNAME,
            flags::SIOCGIFFLAGS,
            flags::SIOCSIFFLAGS,
            flags::SIOCGIFINDEX,
            flags::SIOCGIFTXQLEN,
        ] {
            assert_eq!(session.ioctl(5, request, &ifreq), Err(libc::ENOTTY), "{request:#x}");
            assert_eq!(session.ioctl(6, request, &ifreq), Err(libc::ENOTTY), "{request:#x}");
            assert_eq!(session.ioctl(9, request, &ifreq), Err(libc::EBADF), "{request:#x}");
            assert_eq!(session.ioctl(-1, request, &ifreq), Err(libc::EBADF), "{request:#x}");
        }
    }

    #[test]
    fn a_netlink_socket_and_a_socket_of_the_kernel_are_answered() {
        let mut session = Session::new();
        let ifreq = named("lo");
        let kernel = session.process.open_socket().unwrap();
        let id = session.netlinks.table().create(3, Origin::default()).unwrap();
        session.process.descriptors.insert(7, (ObjectKind::File, Some(node_of(id))));
        for fd in [kernel, 7] {
            let args = [fd as u64, u64::from(flags::SIOCGIFFLAGS), ADDRESS, 0, 0, 0];
            session.process.write(ADDRESS, &ifreq).unwrap();
            assert_eq!(session.netlinks.interface_ioctl(&mut session.process, &args), Ok(0));
            let record = session.record();
            assert_eq!(u16::from_ne_bytes([record[UNION], record[UNION + 1]]), LO_UP);
        }
        // The file of a netlink socket that is closed is no socket.
        session.netlinks.release(id);
        assert_eq!(session.ioctl(7, flags::SIOCGIFFLAGS, &ifreq), Err(libc::ENOTTY));
    }

    #[test]
    fn a_request_that_is_none_of_the_four_is_enotty_on_a_socket_and_ebadf_on_nothing() {
        let mut session = Session::new();
        let socket = session.process.open_socket().unwrap();
        for request in [SIOCGIFCONF, FIONBIO, 0] {
            assert_eq!(session.ioctl(socket, request, &named("lo")), Err(libc::ENOTTY));
            assert_eq!(session.ioctl(9, request, &named("lo")), Err(libc::EBADF));
        }
    }

    #[test]
    fn a_record_that_is_not_all_in_the_programs_memory_is_efault() {
        let mut session = Session::new();
        let socket = session.process.open_socket().unwrap();
        // Forty bytes from the end of the 64 do not fit, nor do any past it.
        for address in [ADDRESS + 40, ADDRESS + 64, 0, u64::MAX - 8] {
            for request in [flags::SIOCGIFFLAGS, flags::SIOCSIFFLAGS, flags::SIOCGIFNAME] {
                assert_eq!(session.at(address, socket, request), Err(libc::EFAULT), "{address:#x}");
            }
        }
        // The record is read before the right is asked for, as in Linux's
        // `sock_do_ioctl`.
        assert_eq!(session.at(0, socket, flags::SIOCSIFFLAGS), Err(libc::EFAULT));
    }
}
