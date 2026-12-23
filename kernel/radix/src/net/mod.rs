// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Networking: the network cards and the TCP/IP stack on each (ADR 0180),
//! and the loopback interface (ADR 0183).
//!
//! The PCI scan hands each virtio network card to [`bind`], which sets
//! it up (`radix-virtio`), puts a stack on it (`radix-net`) and starts
//! its thread, `net0`, `net1` and on. The thread does all of the stack's
//! work: it polls the stack when the card's interrupt wakes it and when
//! the stack's next timer is due, and otherwise sleeps. Others reach the
//! stack through its lock, and wake the thread when they gave it work.
//! The loopback interface, `lo`, is one too, on a link that hands back
//! what is sent on it, at 127.0.0.1/8, 127.0.0.53 where resolved(8)
//! answers (ADR 0193), and every card's own address: what
//! a program sends to the machine itself goes through it. Its stack is
//! polled at once by whoever gave it work, as Linux's loopback runs in
//! the sender's context: a packet a program sends to itself is received
//! before the call that sent it returns, and `lo`'s thread only wakes for
//! the stack's timers.
//!
//! A card starts with no address, or for the first card the IPv4
//! address and router of the `ip=` and `gateway=` flags; ip(8), and
//! the DHCP client to come, set them through the network capability's control right
//! ([`configure`], ADR 0190). Each interface is numbered as Linux numbers
//! them, `lo` 1 and the cards from 2 ([`Interface::index`]);
//! `/kernel/class/net` and `/processes/net` show them.
//!
//! When a poll changes what a socket can do, smoltcp wakes that socket's
//! waker, and the threads waiting on that socket alone, and its pollers,
//! look again ([`waiters`], ADR 0550). A change to an interface's
//! addresses or link wakes every socket's ([`changed`]).
//!
//! The ICMP and ICMPv6 errors each interface hears about what datagram
//! and ping sockets sent go to the sockets ([`errors`], ADR 0345).
//!
//! Bridges and VLANs are interfaces too, made by programs, whose frames go
//! through other interfaces' links ([`links`], ADR 0333); each
//! interface's frames pass through them, and through the firewall
//! ([`firewall`], ADR 0334), on their way to its stack.
//!
//! `selftest=net` pings the router from the first card (QEMU's user
//! network answers at 10.0.2.2, which is what it uses without flags).
//!
//! A stack's own buffers live as long as it does. A socket's are lent to
//! it through leases (`radix_mm::lease`), and come back when the socket
//! is taken apart (ADR 0182). A TCP socket a program closes before its
//! connection has ended is an [`Orphan`] of its interface, which the
//! thread takes apart once the connection has gone.

pub mod capture;
pub mod errors;
pub mod firewall;
pub mod jack;
mod lanes;
pub mod links;
pub mod lldp;
pub mod memory;
pub mod ports;
pub mod proc;
pub mod program;
pub mod space;
pub mod tunnel;
pub mod waiters;

use alloc::boxed::Box;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::fmt::{self, Write};
use core::mem::ManuallyDrop;
use core::ops::{Deref, DerefMut};
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use core::task::Waker;

use radix_hal::{Devices, Timer};
use radix_hw::Mmio;
use radix_hw::pci::{Bar, Function, Msi, MsiX, capability};
use radix_klog::{TextBuf, error, info, warn};
use radix_mm::lease::{self, Lease};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::ipv6::{self, Event, Kind};
use radix_net::mtu::{self, Beneath};
use radix_net::smoltcp::iface::{SocketHandle, SocketStorage};
use radix_net::smoltcp::socket::{AnySocket, icmp, tcp};
use radix_net::subnet::Prefixes;
use radix_net::{
    IpAddress, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr, LARGE, Link, Loopback, Medium, Memory,
    Note, Offloads, PingMemory, Pinger, Reporter, Stack, TAGGED_FRAME, Taken,
};
use radix_nic::{Filtered, Nic, Receive};
use radix_packet::Work;
use radix_sync::{Mutex, MutexGuard, Once, nospec};
use radix_virtio::net::Net;
use radix_virtio::{NO_VECTOR, Transport};

use self::lanes::Lanes;
use crate::Arch;
use crate::sched::{self, Options, Policy, ThreadRef, wait};
use crate::user::network::Ipv6Change;

/// The most network interfaces besides the loopback one: cards, bridges
/// and VLANs.
const MAX_CARDS: usize = 16;
/// The most interfaces: the loopback one, and the cards, bridges and
/// VLANs.
pub const MAX_INTERFACES: usize = MAX_CARDS + 1;
/// The sockets an interface has slots for at first. When every slot is
/// taken it makes twice as many, up to [`MAX_SOCKETS`] (ADR 0188).
const SOCKETS: usize = 128;
/// The most sockets on one interface: 16,384 slots of 688 bytes, 11 MiB.
const MAX_SOCKETS: usize = 16_384;
/// How much sooner than others the threads that run the stacks get a CPU.
const NICE: i8 = -5;
/// How long the thread sleeps when nothing is due: an interrupt wakes
/// it sooner, and a card without one is polled this often.
const IDLE_NS: u64 = 10_000_000;
/// How long the thread of a card without an interrupt sleeps after a
/// poll that moved frames, when more are likely on their way: a TCP
/// connection through it waits this long for each window's ACK, not
/// [`IDLE_NS`].
const BUSY_NS: u64 = 1_000_000;
/// The loopback interface's MTU, the longest packet a program's TCP sends
/// to itself at once: the most IPv4 allows, as on Linux, whose `lo` has
/// 65,536.
const LOOPBACK_MTU: usize = 65_535;
/// The bytes of packets the loopback interface holds until its stack
/// takes them back: two of the longest, two windows of a socket's
/// (`TCP_BUFFER`), or one and the ACKs that answer it.
const LOOPBACK_RING: usize = Loopback::ring_for(2, LOOPBACK_MTU);
/// The loopback interface's own address.
pub const LOOPBACK: Ipv4Address = Ipv4Address::new(127, 0, 0, 1);
/// The address of the DNS resolver every program asks, resolved(8)
/// (ADR 0193), on the loopback interface as systemd-resolved's is.
pub const RESOLVER: Ipv4Address = Ipv4Address::new(127, 0, 0, 53);
/// The loopback interface's own addresses: 127.0.0.1/8 first, which it
/// shows, and the resolver's.
const LOOPBACK_OWN: [Ipv4Cidr; 2] = [Ipv4Cidr::new(LOOPBACK, 8), Ipv4Cidr::new(RESOLVER, 32)];
/// The loopback interface's own IPv6 address, ::1.
pub const LOOPBACK_IPV6: Ipv6Address = Ipv6Address::LOCALHOST;
/// How long an orphan has to finish closing before it is reset.
pub const ORPHAN_NS: u64 = 60_000_000_000;

/// What an interface's stack sends and receives through: a virtio network
/// card, a card of one of the drivers that share `radix-nic` (ADR 0197),
/// a card a program drives (ADR 0198), a bridge's or VLAN's link through
/// other interfaces (ADR 0333), a tunnel's through its program (ADR
/// 0339), a network space's LAN port's through its parent (ADR 0944), or
/// the loopback link.
pub enum Card {
    /// On the heap, as a `radix-nic` card is: its three queues make it a
    /// few KiB, which every move of the card would copy through the boot
    /// CPU's stack.
    Virtio {
        net: Box<Net, Kmalloc>,
        vector: Option<u32>,
    },
    /// `vector` is its own interrupt's; a card `woken` by another's
    /// (Hyper-V's, by VMBus's) has none of its own, and is not polled. One
    /// with lanes receives through them, and they have its interrupts.
    Nic {
        nic: Box<dyn Nic, Kmalloc>,
        vector: Option<u32>,
        woken: bool,
        lanes: Option<Lanes>,
    },
    Program(program::Program),
    Virtual(links::Virtual),
    Tunnel(tunnel::Tunnel),
    Lan(links::Lan),
    Loopback(Loopback),
}

impl Card {
    /// Whether the card stopped with an error. One a program drives
    /// never does: its driver may come back.
    pub fn failed(&self) -> bool {
        match self {
            Card::Virtio { net, .. } => net.failed(),
            Card::Nic { nic, .. } => nic.failed(),
            Card::Program(_)
            | Card::Virtual(_)
            | Card::Tunnel(_)
            | Card::Lan(_)
            | Card::Loopback(_) => false,
        }
    }

    /// Whether the card's link is down: it stopped with an error, or no
    /// driver drives it, or its driver says its link is down; a tunnel's,
    /// while no program has it open.
    pub fn down(&self) -> bool {
        match self {
            Card::Program(card) => !card.up(),
            Card::Tunnel(link) => !link.open(),
            card => card.failed() || card.wire().is_some_and(|wire| !wire.up),
        }
    }

    /// The card's wire, as its driver says now (ADR 0341): whether its
    /// link is up, and how fast and in which duplex if the card says.
    /// `None` for a link with no wire, a bridge's, a VLAN's, a tunnel's
    /// or the loopback link's; a virtio card says only whether its link
    /// is up. A bond's is what its ports' make up.
    pub fn wire(&self) -> Option<radix_nic::Link> {
        match self {
            Card::Virtio { net, .. } => {
                Some(radix_nic::Link { up: !net.failed() && net.link_up(), ..Default::default() })
            }
            Card::Nic { nic, .. } if nic.failed() => Some(radix_nic::Link::default()),
            Card::Nic { nic, .. } => Some(nic.link()),
            Card::Program(card) => Some(card.link()),
            Card::Virtual(link) => links::bond_wire(link.number),
            Card::Tunnel(_) | Card::Lan(_) | Card::Loopback(_) => None,
        }
    }

    /// The frames that never came in, as its driver asked the card.
    pub fn errors(&mut self) -> radix_nic::Errors {
        match self {
            Card::Nic { nic, .. } => nic.errors(),
            _ => radix_nic::Errors::default(),
        }
    }

    /// The speed of its fastest link in megabits a second, if its driver
    /// knows.
    pub fn fastest(&self) -> Option<u32> {
        let Card::Nic { nic, .. } = self else { return None };
        Some(nic.fastest()).filter(|&mbps| mbps > 0)
    }

    /// The version of its firmware, if its driver knows.
    pub fn firmware(&self) -> Option<radix_nic::FirmwareVersion> {
        if let Card::Nic { nic, .. } = self { nic.firmware() } else { None }
    }

    /// Its lanes, if it has them.
    pub fn lanes(&self) -> Option<&Lanes> {
        if let Card::Nic { lanes, .. } = self { lanes.as_ref() } else { None }
    }

    /// How many received frames the card dropped, damaged, too short or
    /// with no slot to give back, if its driver counts them.
    pub fn dropped(&self) -> Option<u64> {
        match self {
            Card::Nic { nic, lanes, .. } => {
                Some(nic.dropped() + lanes.as_ref().map_or(0, Lanes::dropped))
            }
            _ => None,
        }
    }

    /// Whether the card raises an interrupt when it has something for the
    /// stack; one that does not is polled. A program's driver wakes the
    /// stack itself.
    fn interrupts(&self) -> bool {
        match self {
            Card::Virtio { vector, .. } => vector.is_some(),
            Card::Nic { vector, woken, lanes, .. } => vector.is_some() || *woken || lanes.is_some(),
            Card::Program(_) | Card::Virtual(_) | Card::Tunnel(_) | Card::Lan(_) => true,
            Card::Loopback(_) => false,
        }
    }

    /// Whether the card's lanes have more for the stack than its last poll
    /// took: it is to be polled again.
    fn waits(&self) -> bool {
        matches!(self, Card::Nic { lanes: Some(lanes), .. } if lanes.waits())
    }

    /// The longest packet its stack may find after one that others can be
    /// joined to: 0 if the packets it gives are joined already, by the
    /// card's lanes or as another interface took them.
    fn longest_ahead(&self) -> usize {
        match self {
            Card::Nic { lanes: Some(_), .. }
            | Card::Virtual(_)
            | Card::Lan(_)
            | Card::Loopback(_) => 0,
            Card::Virtio { net, .. } if net.joins() => LARGE,
            Card::Virtio { .. } | Card::Nic { .. } | Card::Program(_) | Card::Tunnel(_) => {
                TAGGED_FRAME
            }
        }
    }

    /// The most that a packet can have, by the card's longest frame, and
    /// the MTU it has until it is told another: its host's word, on a
    /// virtual machine, or Ethernet's.
    fn mtus(&self) -> Beneath {
        let (longest, usual) = match self {
            Card::Virtio { net, .. } => (net.longest(), net.info().mtu),
            Card::Nic { nic, .. } => (nic.longest(), None),
            _ => (radix_nic::MAX_FRAME, None),
        };
        let most = (longest - radix_nic::BESIDES) as u32;
        Beneath::Own { most, usual: usual.map_or(mtu::USUAL, u32::from) }
    }

    /// Has the card send and take the frames of packets of up to `mtu`
    /// bytes. A link that is no card's takes any.
    fn set_mtu(&mut self, mtu: usize) -> Result<(), radix_nic::Error> {
        let longest = mtu + radix_nic::BESIDES;
        match self {
            Card::Virtio { net, .. } => net.set_longest(longest),
            Card::Nic { nic, .. } => nic.set_longest(longest),
            _ => Ok(()),
        }
    }

    /// Has the card take the frames of `receive` besides its own address's
    /// (ADR 0944): on its stack's thread, under its lock, as every call to
    /// its driver is. Only a card the kernel drives has an address filter.
    pub fn set_receive(&mut self, receive: Receive<'_>) -> Result<Filtered, radix_nic::Error> {
        match self {
            Card::Nic { nic, .. } => nic.set_receive(receive),
            // Through its control queue's receive filter, when it has one.
            Card::Virtio { net, .. } => net.set_receive(receive),
            _ => Err(radix_nic::Error::Unsupported("an address filter")),
        }
    }
}

impl Link for Card {
    fn medium(&self) -> Medium {
        match self {
            Card::Virtio { .. }
            | Card::Nic { .. }
            | Card::Program(_)
            | Card::Virtual(_)
            | Card::Lan(_) => Medium::Ethernet,
            Card::Tunnel(_) => Medium::Ip,
            Card::Loopback(link) => link.medium(),
        }
    }

    fn pending(&self) -> bool {
        match self {
            Card::Virtio { .. }
            | Card::Nic { .. }
            | Card::Program(_)
            | Card::Virtual(_)
            | Card::Tunnel(_)
            | Card::Lan(_) => false,
            Card::Loopback(link) => link.pending(),
        }
    }

    fn mac(&self) -> [u8; 6] {
        match self {
            Card::Virtio { net, .. } => net.info().mac,
            Card::Nic { nic, .. } => nic.info().mac,
            Card::Program(card) => card.mac(),
            Card::Virtual(link) => link.mac,
            Card::Lan(link) => link.mac,
            Card::Tunnel(_) => [0; 6],
            Card::Loopback(link) => link.mac(),
        }
    }

    fn receive(&mut self, frame: &mut [u8]) -> Option<Taken> {
        match self {
            Card::Virtio { net, .. } => net.receive(frame),
            Card::Nic { nic, .. } => nic.take(frame),
            Card::Program(card) => card.receive(frame).map(Taken::frame),
            Card::Virtual(link) => link.receive(frame),
            Card::Lan(link) => link.receive(frame),
            Card::Tunnel(link) => link.receive(frame),
            Card::Loopback(link) => link.receive(frame),
        }
    }

    fn receive_into(&mut self, buffer: &mut &'static mut [u8]) -> Option<Taken> {
        match self {
            Card::Nic { lanes: Some(lanes), .. } => lanes.receive(buffer),
            card => card.receive(buffer),
        }
    }

    fn joins(&self) -> bool {
        matches!(self, Card::Nic { lanes: Some(_), .. })
    }

    fn can_send(&mut self) -> bool {
        match self {
            Card::Virtio { net, .. } => net.can_send(),
            Card::Nic { nic, .. } => nic.can_send(),
            Card::Program(card) => card.can_send(),
            Card::Virtual(_) | Card::Tunnel(_) | Card::Lan(_) => true,
            Card::Loopback(link) => link.can_send(),
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        match self {
            Card::Virtio { net, .. } => net.send(frame).is_ok(),
            Card::Nic { nic, .. } => nic.send(frame),
            Card::Program(card) => card.send(frame),
            Card::Virtual(link) => link.send(frame, Note::MADE),
            Card::Lan(link) => link.send(frame, Note::MADE),
            Card::Tunnel(link) => link.send(frame),
            Card::Loopback(link) => link.send(frame),
        }
    }

    fn offloads(&self) -> Offloads {
        match self {
            // What they hand on goes to another stack of the machine's,
            // which needs nothing done, or to a card, beside which it is.
            Card::Virtual(_) | Card::Lan(_) => Offloads { checksums: true, cut: LARGE },
            Card::Virtio { net, .. } => net.offloads(),
            Card::Nic { nic, .. } => nic.offloads(),
            Card::Program(_) | Card::Tunnel(_) | Card::Loopback(_) => Offloads::default(),
        }
    }

    fn send_with(&mut self, packet: &[u8], work: Work) -> bool {
        let note = Note { checked: true, work: Some(work) };
        match self {
            Card::Virtual(link) => link.send(packet, note),
            Card::Lan(link) => link.send(packet, note),
            Card::Virtio { net, .. } => net.send_with(packet, work).is_ok(),
            Card::Nic { nic, .. } => nic.send_with(packet, work),
            Card::Program(_) | Card::Tunnel(_) | Card::Loopback(_) => false,
        }
    }

    fn flush(&mut self) {
        match self {
            Card::Virtio { net, .. } => net.notify(),
            Card::Nic { nic, lanes, .. } => {
                nic.flush();
                if let Some(lanes) = lanes {
                    lanes.flush();
                }
            }
            Card::Program(card) => card.flush(),
            // Those it gave frames to are woken after the poll.
            Card::Virtual(_) | Card::Tunnel(_) | Card::Lan(_) => {}
            Card::Loopback(link) => link.flush(),
        }
    }

    fn needs_checksums(&self) -> bool {
        match self {
            // A tunnel's packets reach other machines, whose systems check
            // them.
            Card::Virtio { .. }
            | Card::Nic { .. }
            | Card::Program(_)
            | Card::Virtual(_)
            | Card::Tunnel(_)
            | Card::Lan(_) => true,
            Card::Loopback(link) => link.needs_checksums(),
        }
    }

    fn loopback(&mut self) -> Option<&mut Loopback> {
        match self {
            Card::Virtio { .. }
            | Card::Nic { .. }
            | Card::Program(_)
            | Card::Virtual(_)
            | Card::Tunnel(_)
            | Card::Lan(_) => None,
            Card::Loopback(link) => link.loopback(),
        }
    }

    fn carrier(&mut self) -> bool {
        // A link with no wire of its own (a bridge's, a VLAN's, a
        // tunnel's, a LAN port's, the loopback link's) is always up.
        self.wire().is_none_or(|wire| wire.up)
    }
}

/// Only a card whose setup failed is dropped, and a LAN port's link with
/// its stack: the card stops, and its interrupt is let go.
impl Drop for Card {
    fn drop(&mut self) {
        let vector = match self {
            Card::Virtio { net, vector } => {
                net.reset();
                *vector
            }
            Card::Nic { nic, vector, .. } => {
                nic.stop();
                *vector
            }
            // Its driver's device capability stops the card.
            Card::Program(_)
            | Card::Virtual(_)
            | Card::Tunnel(_)
            | Card::Lan(_)
            | Card::Loopback(_) => None,
        };
        if let Some(vector) = vector {
            <Arch as Devices>::free_interrupt(vector);
        }
    }
}

/// A TCP socket a program closed while its connection was still ending:
/// its interface takes it out of the stack, and its memory back, once the
/// connection has gone (on the loopback link, once it reached TIME_WAIT),
/// or resets it at `deadline_ns`.
pub struct Orphan {
    pub handle: SocketHandle,
    /// The leases of its memory, until it gives the memory back: on a
    /// card, at once in TIME-WAIT.
    pub leases: Option<memory::TcpLeases>,
    /// The port the kernel picked for it, held until it goes.
    #[expect(dead_code, reason = "held only to keep the port taken")]
    pub port: Option<ports::Held>,
    pub deadline_ns: u64,
}

/// An interface's stack's lock. smoltcp wakes a socket's waiters with it
/// held, each lazily ([`sched::lazily`]): a waiter on this CPU that should
/// run at once does so when the lock is let go, not while it is held,
/// where it would find it taken and sleep again (ADR 0550).
pub struct StackLock(Mutex<Box<Stack<Card>, Kmalloc>>);

impl StackLock {
    /// Takes the lock, sleeping while another thread holds it.
    pub fn lock(&self) -> StackGuard<'_> {
        StackGuard(ManuallyDrop::new(self.0.lock()))
    }

    /// Takes the lock if no thread holds it.
    pub fn try_lock(&self) -> Option<StackGuard<'_>> {
        self.0.try_lock().map(|guard| StackGuard(ManuallyDrop::new(guard)))
    }
}

/// An interface's stack, held.
pub struct StackGuard<'a>(ManuallyDrop<MutexGuard<'a, Box<Stack<Card>, Kmalloc>>>);

impl Deref for StackGuard<'_> {
    type Target = Stack<Card>;

    fn deref(&self) -> &Stack<Card> {
        &self.0
    }
}

impl DerefMut for StackGuard<'_> {
    fn deref_mut(&mut self) -> &mut Stack<Card> {
        &mut self.0
    }
}

impl Drop for StackGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: the guard is dropped once, here, and not used after.
        #[allow(unsafe_code)]
        unsafe {
            ManuallyDrop::drop(&mut self.0);
        }
        sched::pay_owed();
    }
}

/// One interface: its stack and the thread that runs it.
pub struct Interface {
    /// `lo`, `net0`, `net1` and on, or the name a program gave a bridge
    /// or VLAN: at most 15 bytes, as Linux's IFNAMSIZ allows.
    pub name: TextBuf<16>,
    /// Its place among the interfaces: 0 for `lo`, then the cards in the
    /// order they were found.
    pub number: usize,
    /// Its stack, on the heap: the stack is several KiB, which every move
    /// of the interface would otherwise copy through the frames that make
    /// it, on the boot CPU's stack (ADR 0058).
    pub stack: StackLock,
    /// Its orphans, with room for as many as it has socket slots. Taken
    /// with the stack's lock held.
    orphans: Mutex<Vec<Orphan, Kmalloc>>,
    /// The lease of its stack's socket slots, which come back when the
    /// stack moves to more. Taken with the stack's lock held.
    slots: Mutex<Slots>,
    /// The listening sockets' pools on it, which it refills after each
    /// poll that changed something (ADR 0494). Taken with the stack's lock
    /// held, or alone.
    pools: Mutex<Vec<Arc<dyn Pool, Kmalloc>, Kmalloc>>,
    thread: Once<ThreadRef>,
    /// When its thread is next to wake by itself, by the clock of
    /// `sched::now_ns` (`u64::MAX`: only when woken), set with the stack's
    /// lock held: the loopback interface's poller wakes it sooner when a
    /// timer is due before then.
    wake_at: AtomicU64,
    /// Set while a bridge, bond, VLAN or tunnel is taken away: it is in no
    /// listing, and its thread waits for it to be made again.
    gone: AtomicBool,
    /// How many times it was made: more than once for a bridge, bond, VLAN
    /// or tunnel that was taken away and made again under its name.
    pub made: AtomicU32,
    /// What its card is, set as the card is attached, for a card the
    /// kernel drives.
    pub hardware: Once<Hardware>,
    /// Its card's jack, set likewise, if its driver has one.
    pub jack: Once<jack::Jack>,
    /// Whether its card's driver takes the frames of more than one MAC
    /// address, as the macvlan ports on it need (ADR 0944): asked as the
    /// card is attached.
    filters: AtomicBool,
    /// Whether whoever gave its stack work polls it at once, as the
    /// loopback link's is: `lo` and the stacks of network spaces and
    /// segments.
    here: bool,
    /// The memory of a space's or a segment's stack that was lent to it,
    /// which comes back once the stack is dropped: it is declared after
    /// the stack, whose fields are dropped first.
    #[expect(dead_code, reason = "held so that the lent memory comes back when it is dropped")]
    lent: Option<Lent>,
}

/// A lease and the slice it lent, which [`Loan`] ends when it is dropped.
/// A raw pointer to the slice is kept: nothing reads or writes through it.
struct Loan<T: 'static> {
    lease: Option<Lease<T, Kmalloc>>,
    at: *mut [T],
}

// SAFETY: nothing reaches the memory through a loan, which is a lease and
// the address the lease lent.
#[allow(unsafe_code)]
unsafe impl<T: Send> Send for Loan<T> {}
// SAFETY: as above, and a shared loan reaches nothing.
#[allow(unsafe_code)]
unsafe impl<T: Sync> Sync for Loan<T> {}

impl<T: 'static> Loan<T> {
    /// Lends `values`: the loan, and the slice to give to a stack.
    fn of(values: Vec<T, Kmalloc>) -> (Loan<T>, &'static mut [T]) {
        let (lease, slice) = lease::lend(values);
        let at = ptr::from_mut(slice);
        (Loan { lease: Some(lease), at }, slice)
    }

    /// Takes its memory back, from where it came back to: false if it
    /// was not where it was lent, and stays lent.
    ///
    /// # Safety
    ///
    /// Every reference to the slice must be gone, as [`Lease::end`] says.
    #[allow(unsafe_code)]
    unsafe fn end(mut self, values: *mut [T]) -> bool {
        let Some(lease) = self.lease.take() else { return true };
        // SAFETY: the caller's.
        unsafe { lease.end(values) }.is_ok()
    }
}

impl<T: 'static> Drop for Loan<T> {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        let Some(lease) = self.lease.take() else { return };
        // SAFETY: a loan is dropped after the stack its slice was lent to:
        // the interface declares its stack before it, and a field is
        // dropped after those before it. No reference to the slice is
        // left, and `end` checks that it is where it was lent.
        if unsafe { lease.end(self.at) }.is_err() {
            warn!("Net: lent memory did not come back");
        }
    }
}

/// The socket slots of a stack, lent: the lease, and where it is.
type Slots = Loan<SocketStorage<'static>>;

/// What was lent to a network space's or a segment's stack besides its
/// socket slots: a frame it receives and one it sends, and its link's
/// ring.
struct Lent {
    _receive: Loan<u8>,
    _transmit: Loan<u8>,
    /// None on a loopback link, whose stack has none.
    _frame: Option<Loan<u8>>,
    /// None for a LAN port's, whose link has none.
    _ring: Option<Loan<u8>>,
}

/// A listening socket's smoltcp sockets on one interface (ADR 0494): the
/// interface has it make more listen after each poll that changed
/// something, as the connections that came took those that did.
pub trait Pool: Send + Sync {
    /// Makes more of its sockets listen on `stack`, its interface's,
    /// locked, if connections took them, and lets go of those it no
    /// longer needs, at `now_ns`.
    fn refill(&self, stack: &mut Stack<Card>, now_ns: u64);
}

/// What the kernel knows of a card it drives, which `/kernel/class/net`'s
/// `card` file shows (ADR 0341), as `ethtool -i` and `-g` show Linux's.
pub struct Hardware {
    /// Its driver: `radix-virtio`, `radix-intel-net`.
    pub driver: &'static str,
    /// Its maker and model: `virtio`, `Intel 82574L`.
    pub model: TextBuf<40>,
    /// Its PCI address: `0000:00:03.0`.
    pub bus: TextBuf<16>,
    /// How many frames the card holds for the driver at once.
    pub receive_slots: u16,
    /// How many frames the driver can have waiting to be sent.
    pub transmit_slots: u16,
    /// How it interrupts: `MSI-X vector 0x31`, `polled`.
    pub interrupt: TextBuf<24>,
}

impl Interface {
    /// Gives its stack the work a caller just queued on it: the loopback
    /// interface does it at once, in the caller's thread; a card's thread
    /// is woken to do it. Called without its stack's lock.
    pub fn kick(&self) {
        if self.here {
            self.poll_here();
        } else {
            self.wake();
        }
    }

    /// Whether whoever gives its stack work polls it at once, as the
    /// loopback link's is: what is sent on it is received, and answered,
    /// in that poll.
    pub fn polled_here(&self) -> bool {
        self.here
    }

    /// Polls its stack now, in the calling thread, as the loopback
    /// interface's work is done: for what a socket about to close has
    /// waiting, which its thread would find gone. Called without its
    /// stack's lock.
    pub fn send_now(&self) {
        self.poll_here();
        tunnel::wake_given();
    }

    /// Whether it was taken away, a bridge, bond, VLAN or tunnel, and not
    /// made again since.
    pub fn gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    /// Takes it away: nothing polls its stack from here on. A LAN port's
    /// thread ends, and one of the machine's waits for it to be made again.
    fn go(&self) {
        self.gone.store(true, Ordering::Release);
        self.wake();
    }

    /// Has it refill `pool` after each poll, until [`forget_pool`](Self::forget_pool):
    /// `pool` back, if there is no memory for that.
    pub fn add_pool(&self, pool: Arc<dyn Pool, Kmalloc>) -> Result<(), Arc<dyn Pool, Kmalloc>> {
        let mut pools = self.pools.lock();
        if pools.try_reserve(1).is_err() {
            return Err(pool);
        }
        pools.push_within_capacity(pool).map(|_| ())
    }

    /// Stops refilling `pool`: no refill of it runs once this returns.
    pub fn forget_pool<P: Pool>(&self, pool: &Arc<P, Kmalloc>) {
        self.pools.lock().retain(|other| !ptr::addr_eq(Arc::as_ptr(other), Arc::as_ptr(pool)));
    }

    /// Refills its pools on `stack`, its own, locked, at `now_ns`.
    fn refill(&self, stack: &mut Stack<Card>, now_ns: u64) {
        for pool in self.pools.lock().iter() {
            pool.refill(stack, now_ns);
        }
    }

    /// Wakes the interface's thread, to poll its stack.
    fn wake(&self) {
        if let Some(thread) = self.thread.get() {
            sched::wake(thread);
        }
    }

    /// Polls its stack in the calling thread until what was sent on it has
    /// been received, takes its orphans that have gone, and wakes its
    /// thread if the stack has a timer due before the thread would wake.
    fn poll_here(&self) {
        self.poll_held(self.stack.lock());
    }

    /// Has its stack take the packets that a lane of its card has ready: it
    /// is polled in the calling thread, the lane's, unless another thread
    /// has it. Its own thread is to do it then, since the other may be
    /// past taking packets.
    fn poll_or_wake(&self) {
        match self.stack.try_lock() {
            Some(stack) => self.poll_held(stack),
            None => self.wake(),
        }
    }

    /// As [`Interface::poll_here`], with the stack's lock taken already.
    fn poll_held(&self, mut stack: StackGuard<'_>) {
        let now = sched::now_ns();
        if stack.poll(now) {
            self.refill(&mut stack, now);
        }
        let orphans = self.reap(&mut stack, now);
        let delay = stack.poll_delay(now).map(|delay| now.saturating_add(delay));
        let due = [delay, orphans].into_iter().flatten().min();
        let wake_at = self.wake_at.load(Ordering::Relaxed);
        let waits = stack.link().waits();
        drop(stack);
        links::wake_given();
        capture::wake_seen();
        firewall::log_dropped();
        if waits || due.is_some_and(|due| due < wake_at) {
            self.wake();
        }
    }

    /// Whether its card's driver takes the frames of more than one MAC
    /// address, as macvlan ports need (ADR 0944).
    pub fn takes_addresses(&self) -> bool {
        self.filters.load(Ordering::Relaxed)
    }

    /// Whether it is the loopback interface.
    pub fn is_loopback(&self) -> bool {
        self.number == 0
    }

    /// Its number as Linux numbers interfaces, its `ifindex`: 1 for `lo`,
    /// then the cards from 2.
    pub fn index(&self) -> u32 {
        // At most MAX_INTERFACES.
        self.number as u32 + 1
    }

    /// Adds `socket` to `stack`, its own, locked, making room for it if
    /// every slot is taken; or gives it back if there is none to make.
    ///
    /// # Errors
    ///
    /// `socket`, when there is no room for it.
    pub fn add_socket<S: AnySocket<'static>>(
        &self,
        stack: &mut Stack<Card>,
        socket: S,
    ) -> Result<SocketHandle, S> {
        match stack.add_socket(socket) {
            Err(socket) if self.make_room(stack) => stack.add_socket(socket),
            added => added,
        }
    }

    /// Makes room on `stack`, its own, locked, for one more socket: twice
    /// the slots, up to [`MAX_SOCKETS`]; with that many, the slot of its
    /// oldest orphan in TIME-WAIT, which ends at once, as Linux ends one
    /// past `tcp_max_tw_buckets`. False if there is no room to make.
    fn make_room(&self, stack: &mut Stack<Card>) -> bool {
        let slots = stack.socket_slots();
        (slots < MAX_SOCKETS && self.grow(stack, (slots * 2).min(MAX_SOCKETS)))
            || self.end_oldest_time_wait(stack)
    }

    /// Moves `stack`'s sockets to `len` slots, more than it has, and takes
    /// the memory of the slots they were in back: false if there is no
    /// memory for them.
    #[allow(unsafe_code)]
    fn grow(&self, stack: &mut Stack<Card>, len: usize) -> bool {
        {
            // Room for an orphan in each slot, as `adopt` counts on.
            let mut orphans = self.orphans.lock();
            let more = len.saturating_sub(orphans.len());
            if orphans.try_reserve_exact(more).is_err() {
                return false;
            }
        }
        let Some((loan, slots)) = slots(len) else { return false };
        match stack.grow_sockets(slots) {
            Ok(old) => {
                let old = ptr::from_mut(old);
                let old_loan = core::mem::replace(&mut *self.slots.lock(), loan);
                // SAFETY: `old` is the slots the stack had, given back as the
                // return value of `grow_sockets` and turned into a raw pointer
                // at once: nothing else reaches them. `end` checks they are
                // where they were lent.
                if !unsafe { old_loan.end(old) } {
                    warn!("Net: {}: its old socket slots did not come back", self.name);
                }
                info!("Net: {} has room for {len} sockets", self.name);
                true
            }
            Err(slots) => {
                // SAFETY: as above: `slots` came back as `grow_sockets`'
                // return value.
                if !unsafe { loan.end(ptr::from_mut(slots)) } {
                    warn!("Net: {}: socket slots did not come back", self.name);
                }
                false
            }
        }
    }

    /// Ends the oldest of its orphans in TIME-WAIT on `stack`, its own,
    /// locked, which frees its slot: false if none is.
    fn end_oldest_time_wait(&self, stack: &mut Stack<Card>) -> bool {
        let mut orphans = self.orphans.lock();
        let oldest = orphans
            .iter()
            .enumerate()
            .filter(|(_, orphan)| {
                stack
                    .socket::<tcp::Socket<'static>>(orphan.handle)
                    .is_some_and(|socket| socket.state() == tcp::State::TimeWait)
            })
            .min_by_key(|(_, orphan)| orphan.deadline_ns)
            .map(|(index, _)| index);
        let Some(index) = oldest else { return false };
        let orphan = orphans.swap_remove(index);
        drop(orphans);
        end_orphan(stack, orphan, self.name.as_str());
        true
    }

    /// Takes `orphan`, on `stack`, its own, locked, to finish closing.
    pub fn adopt(&self, stack: &mut Stack<Card>, orphan: Orphan) {
        // Its socket's waiters go with the socket (ADR 0550).
        stack.set_wakers(orphan.handle, Waker::noop(), Waker::noop());
        let mut orphans = self.orphans.lock();
        // There is room for every socket slot, and the orphan has one.
        if let Err(lost) = orphans.push_within_capacity(orphan) {
            drop(orphans);
            warn!("Net: {}: no room for an orphan; its memory stays lent", self.name);
            core::mem::forget(lost);
        }
    }

    /// Takes the orphans whose connections have gone out of `stack`, and
    /// their memory back; resets those past their deadline. Returns the
    /// next deadline of those left.
    fn reap(&self, stack: &mut Stack<Card>, now_ns: u64) -> Option<u64> {
        let mut orphans = self.orphans.lock();
        let mut next: Option<u64> = None;
        let mut index = 0;
        while index < orphans.len() {
            let orphan = &mut orphans[index];
            let state = stack.socket::<tcp::Socket<'static>>(orphan.handle).map(tcp::Socket::state);
            // On the loopback link a connection in TIME_WAIT goes at once,
            // with its memory and socket slot, rather than holding them for
            // its ten seconds, which short connections to the machine itself
            // would run out of: the FIN it acknowledged had its ACK at once
            // (the smoltcp patch), and the link loses and delays nothing, so
            // there is no stray segment for TIME_WAIT to wait out.
            let gone = match state {
                Some(tcp::State::Closed) | None => true,
                Some(tcp::State::TimeWait) => self.here,
                Some(_) => false,
            };
            if gone {
                let orphan = orphans.swap_remove(index);
                end_orphan(stack, orphan, self.name.as_str());
                continue;
            }
            // On a card, it keeps only its slot through TIME-WAIT, as Linux
            // keeps a small record of its own: what it sent is acknowledged,
            // and what it received no one will read (ADR 0188).
            if state == Some(tcp::State::TimeWait)
                && let Some(leases) = orphan.leases.take()
            {
                memory::shed_tcp(stack, orphan.handle, leases, self.name.as_str());
            }
            // Bytes that came after the program closed the socket have no
            // one to read them (it closed with none unread, or it would
            // have been reset then): the connection is reset at once, as
            // Linux resets an orphan that receives data, so that the other
            // end, still writing, is not left to its deadline.
            let unread = state != Some(tcp::State::TimeWait)
                && stack
                    .socket::<tcp::Socket<'static>>(orphan.handle)
                    .is_some_and(|socket| socket.recv_queue() > 0);
            if unread || now_ns >= orphan.deadline_ns {
                // Closed now; the stack sends the reset, and the next look
                // takes it apart.
                if let Some(socket) = stack.socket_mut::<tcp::Socket<'static>>(orphan.handle) {
                    socket.abort();
                }
            } else {
                next = Some(next.map_or(orphan.deadline_ns, |at| at.min(orphan.deadline_ns)));
            }
            index += 1;
        }
        next
    }
}

/// An interface a socket's part is on: one of the machine's, which the
/// kernel keeps as long as it runs, or the stack of a network space or of
/// a segment, which the parts on it keep (ADR 0638). Reaching a machine's
/// is a comparison of the tag and no more.
#[derive(Clone)]
pub enum InterfaceRef {
    /// One of the machine's: `lo` or a card.
    Machine(&'static Interface),
    /// A stack made for a network space or a segment.
    Space(Arc<Interface, Kmalloc>),
}

impl Deref for InterfaceRef {
    type Target = Interface;

    fn deref(&self) -> &Interface {
        match self {
            InterfaceRef::Machine(interface) => interface,
            InterfaceRef::Space(interface) => interface,
        }
    }
}

impl InterfaceRef {
    /// Whether it is `interface` itself.
    pub fn is(&self, interface: &Interface) -> bool {
        ptr::eq(self.deref(), interface)
    }
}

/// Takes `orphan` out of `stack`, the interface `name`'s, and its memory
/// back, if it still has any.
fn end_orphan(stack: &mut Stack<Card>, orphan: Orphan, name: &str) {
    match orphan.leases {
        Some(leases) => memory::end_tcp(stack, orphan.handle, leases, name),
        // Its buffers are empty: nothing lent is left in it.
        None => drop(stack.remove_tcp(orphan.handle)),
    }
}

/// The loopback interface, made by [`init`].
static LO: Once<Interface> = Once::new();
/// The cards' interfaces, in the order the cards were found.
static INTERFACES: [Once<Interface>; MAX_CARDS] = [const { Once::new() }; MAX_CARDS];
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Every interface: `lo` first, then the cards, bridges and VLANs, but
/// those taken away.
pub fn interfaces() -> impl Iterator<Item = &'static Interface> {
    let cards = COUNT.load(Ordering::Acquire).min(MAX_CARDS);
    LO.get()
        .into_iter()
        .chain(INTERFACES[..cards].iter().filter_map(Once::get))
        .filter(|interface| !interface.gone())
}

/// The first IPv4 address of the first card's interface that has one:
/// the machine's address, as a hypervisor's tools show it.
pub fn first_ipv4() -> Option<[u8; 4]> {
    interfaces().filter(|interface| !interface.is_loopback()).find_map(|interface| {
        interface.stack.lock().ipv4_addresses().next().map(|cidr| cidr.address().octets())
    })
}

/// The first global IPv6 address of the first card's interface that has
/// one: where the gateway of a network space carries what is sent to it
/// over IPv6 (ADR 0638).
pub fn first_ipv6() -> Option<Ipv6Address> {
    interfaces().filter(|interface| !interface.is_loopback()).find_map(|interface| {
        let stack = interface.stack.lock();
        stack.ipv6_addresses().map(|cidr| cidr.address()).find(|address| {
            !ipv6::link_local(address)
                && !address.is_loopback()
                && !address.is_unspecified()
                && !address.is_multicast()
        })
    })
}

/// The interface numbered `index`, as Linux numbers them (`ifindex`),
/// unless it was taken away.
pub fn by_index(index: u32) -> Option<&'static Interface> {
    index
        .checked_sub(1)
        .and_then(|number| numbered(number as usize))
        .filter(|interface| !interface.gone())
}

/// Why [`configure`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigureError {
    /// No interface has that number.
    NoInterface,
    /// It is `lo`, whose addresses are its own and the cards'.
    Loopback,
    /// Its IPv6 is off, so it takes no IPv6 addresses.
    Off,
}

/// Gives the interface numbered `index` `addresses`, the first its own,
/// and `router` as its default route, or none: radix-network(2)'s
/// `configure`, through its control right. `lo` takes the addresses as
/// its own, so that a packet to them comes back to the machine; the
/// sockets that wait on networking look again.
///
/// # Errors
///
/// When there is no such interface, or it is `lo`.
pub fn configure(
    index: u32,
    addresses: &[Ipv4Cidr],
    router: Option<Ipv4Address>,
) -> Result<(), ConfigureError> {
    let interface = by_index(index).ok_or(ConfigureError::NoInterface)?;
    if interface.is_loopback() {
        return Err(ConfigureError::Loopback);
    }
    interface.stack.lock().configure(addresses, router);
    addresses_changed();
    info!(
        "Net: {} is set to {} address{}{}",
        interface.name,
        addresses.len(),
        if addresses.len() == 1 { "" } else { "es" },
        if router.is_some() { ", with a router" } else { "" },
    );
    interface.kick();
    changed();
    Ok(())
}

/// Sets how the interface numbered `index` makes its IPv6 addresses, as
/// `change` says, and gives it `addresses` besides and `router` while no
/// router advertises one: radix-network(2)'s `configure_ipv6`. `lo`'s
/// are its own.
///
/// # Errors
///
/// When there is no such interface, or it is `lo`, or its IPv6 is off
/// and only the addresses it was given change.
pub fn configure_ipv6(
    index: u32,
    change: Ipv6Change,
    addresses: &[Ipv6Cidr],
    router: Option<Ipv6Address>,
) -> Result<(), ConfigureError> {
    let interface = by_index(index).ok_or(ConfigureError::NoInterface)?;
    if interface.is_loopback() {
        return Err(ConfigureError::Loopback);
    }
    let (was, settings) = {
        let mut stack = interface.stack.lock();
        let was = stack.ipv6().settings();
        if change == Ipv6Change::GivenOnly && was.is_none() {
            return Err(ConfigureError::Off);
        }
        match change {
            Ipv6Change::Settings(settings) => stack.configure_ipv6(settings, addresses, router),
            Ipv6Change::GivenOnly => stack.set_ipv6_given(addresses, router),
        }
        (was, stack.ipv6().settings())
    };
    if was != settings {
        let how = match settings {
            None => "off",
            Some(ipv6::Settings { autoconf: false, .. }) => "on, with the addresses it is given",
            Some(ipv6::Settings { temporary: false, .. }) => "on, with stable addresses",
            Some(_) => "on, with stable and temporary addresses",
        };
        info!("Net: {}'s IPv6 is {how}", interface.name);
    }
    addresses_changed();
    interface.kick();
    changed();
    Ok(())
}

/// The interface a packet to `to` goes out through: `lo` for the
/// machine's own addresses, else the first card on `to`'s network, else
/// the first with a router. A link-local IPv6 address is on every card's
/// network that has IPv6: the one numbered `scope` is taken, if not 0.
pub fn route_scoped(to: IpAddress, scope: u32) -> Option<&'static Interface> {
    if let IpAddress::Ipv6(address) = to
        && scope != 0
        && (ipv6::link_local(&address) || address.is_multicast())
    {
        return by_index(scope).filter(|interface| interface.stack.lock().reaches(to));
    }
    route(to)
}

/// The interface a packet to `to` goes out through, as [`route_scoped`]
/// says, with no scope.
pub fn route(to: impl Into<IpAddress>) -> Option<&'static Interface> {
    let to = to.into();
    if let Some(lo) = LO.get() {
        let stack = lo.stack.lock();
        let own = match to {
            IpAddress::Ipv4(_) => stack.reaches(to),
            IpAddress::Ipv6(address) => address.is_loopback() || stack.has_address(to),
        };
        if own {
            return Some(lo);
        }
    }
    let mut cards = interfaces().filter(|interface| !interface.is_loopback());
    let mut routed = None;
    for interface in cards.by_ref() {
        let stack = interface.stack.lock();
        if stack.reaches(to) {
            return Some(interface);
        }
        if routed.is_none() && stack.routes_to(to) {
            routed = Some(interface);
        }
    }
    routed
}

/// The interface a datagram to the multicast group `group` goes out
/// through when its socket names none: the card the routes say, else the
/// first with an address of the group's version of IP, as a network with
/// no router still has its groups (ADR 0336).
pub fn route_group(group: IpAddress) -> Option<&'static Interface> {
    route(group).filter(|interface| !interface.is_loopback()).or_else(|| {
        interfaces().filter(|interface| !interface.is_loopback()).find(|interface| {
            let stack = interface.stack.lock();
            match group {
                IpAddress::Ipv4(_) => stack.ipv4().is_some(),
                IpAddress::Ipv6(_) => stack.ipv6_addresses().next().is_some(),
            }
        })
    })
}

/// How far an address is from this machine, which decides the right a
/// network capability needs to reach it (ADR 0337).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// This machine: a loopback address, or one of its own.
    Own,
    /// The networks it is on: an address on one of its cards' networks,
    /// a link-local, broadcast or multicast one.
    Local,
    /// Beyond them, through a router.
    Beyond,
}

/// How far `to` is.
pub fn reach(to: IpAddress) -> Reach {
    let local = match to {
        IpAddress::Ipv4(ip) if ip.is_loopback() || ip.is_unspecified() => return Reach::Own,
        IpAddress::Ipv6(ip) if ip.is_loopback() || ip.is_unspecified() => return Reach::Own,
        IpAddress::Ipv4(ip) => ip.is_broadcast() || ip.is_link_local() || ip.is_multicast(),
        IpAddress::Ipv6(ip) => ipv6::link_local(&ip) || ip.is_multicast(),
    };
    let mut reach = if local { Reach::Local } else { Reach::Beyond };
    for interface in interfaces() {
        let stack = interface.stack.lock();
        if stack.has_address(to) {
            return Reach::Own;
        }
        let on = match to {
            IpAddress::Ipv4(ip) => stack.reaches(to) || stack.is_broadcast(ip),
            IpAddress::Ipv6(_) => stack.reaches(to),
        };
        if on && !interface.is_loopback() {
            reach = Reach::Local;
        }
    }
    reach
}

/// A change that no socket sees, to an interface's addresses or link,
/// may have changed what any socket can do: every socket's waiters and
/// pollers look again ([`waiters`], ADR 0550). Each stack's lock is taken
/// in turn, so the caller holds none.
pub fn changed() {
    let cards = COUNT.load(Ordering::Acquire).min(MAX_CARDS);
    // Those taken away too: their sockets' calls find them gone.
    for interface in LO.get().into_iter().chain(INTERFACES[..cards].iter().filter_map(Once::get)) {
        interface.stack.lock().wake_sockets();
    }
}

/// The address and router of the `ip=` and `gateway=` flags.
static FLAGS: Once<(Option<Ipv4Cidr>, Option<Ipv4Address>)> = Once::new();
/// `e1000=program`: the e1000 and e1000e cards an IOMMU isolates are
/// left to a driver program (ADR 0198).
static E1000_PROGRAM: AtomicBool = AtomicBool::new(false);

/// Reads the `ip=`, `gateway=` and `e1000=` flags, before the PCI scan,
/// and starts the loopback interface.
pub fn init(ip: Option<&str>, gateway: Option<&str>, e1000: Option<&str>) {
    match e1000 {
        Some("program") => E1000_PROGRAM.store(true, Ordering::Relaxed),
        None | Some("kernel") => {}
        Some(other) => {
            warn!("Net: e1000={other} is neither program nor kernel; the kernel drives them");
        }
    }
    let address = ip.and_then(|text| {
        let parsed = radix_net::parse_cidr(text);
        if parsed.is_none() {
            warn!("Net: ip={text} is not an IPv4 address with a prefix, such as 10.0.2.15/24");
        }
        parsed
    });
    let router = gateway.and_then(|text| {
        let parsed = text.parse::<Ipv4Address>().ok();
        if parsed.is_none() {
            warn!("Net: gateway={text} is not an IPv4 address");
        }
        parsed
    });
    let _ = FLAGS.set((address, router));
    if let Err(why) = start_loopback() {
        error!("Net: the loopback interface could not start: {why}");
    }
}

/// Starts `lo`.
fn start_loopback() -> Result<(), &'static str> {
    let ring = forever(LOOPBACK_RING).ok_or("out of memory")?;
    let card = Card::Loopback(Loopback::new(ring, LOOPBACK_MTU));
    let (slots, sockets) = slots(SOCKETS).ok_or("out of memory")?;
    let memory = Memory {
        // Its packets are written and read in its ring.
        receive: forever(LOOPBACK_MTU).ok_or("out of memory")?,
        ahead: &mut [],
        transmit: forever(LOOPBACK_MTU).ok_or("out of memory")?,
        frame: &mut [],
        mtu: LOOPBACK_MTU,
        sockets,
    };
    let mut stack = new_stack(card, memory).ok_or("out of memory")?;
    stack.set_reporter(Some(Reporter { number: 0, hear: errors::hear }));
    stack.set_tap(Some(capture::tap(0)));
    stack.set_ipv4_addresses(&LOOPBACK_OWN);
    stack.set_ipv6_addresses(&[Ipv6Cidr::new(LOOPBACK_IPV6, 128)]);
    let mut name = TextBuf::<16>::new();
    let _ = name.write_str("lo");
    let interface = interface(name, 0, stack, slots, true, None).ok_or("out of memory")?;
    if LO.set(interface).is_err() {
        return Err("it was started already");
    }
    let lo = LO.get().ok_or("it is not there")?;
    info!(
        "Net: lo is the loopback interface, at {LOOPBACK}/8, {RESOLVER}, {LOOPBACK_IPV6} and every card's address"
    );
    run_thread(lo)
}

/// An interface named `name`, numbered `number`, of `stack`, whose socket
/// slots `slots` lent; `here` if its stack is polled by whoever gave it
/// work, and `lent` the rest of the memory lent to it, if any.
fn interface(
    name: TextBuf<16>,
    number: usize,
    stack: Box<Stack<Card>, Kmalloc>,
    slots: Slots,
    here: bool,
    lent: Option<Lent>,
) -> Option<Interface> {
    let mut orphans = Vec::new_in(kmalloc());
    orphans.try_reserve_exact(stack.socket_slots()).ok()?;
    Some(Interface {
        name,
        number,
        stack: StackLock(Mutex::new(stack)),
        orphans: Mutex::new(orphans),
        slots: Mutex::new(slots),
        pools: Mutex::new(Vec::new_in(kmalloc())),
        thread: Once::new(),
        wake_at: AtomicU64::new(u64::MAX),
        gone: AtomicBool::new(false),
        made: AtomicU32::new(1),
        hardware: Once::new(),
        jack: Once::new(),
        filters: AtomicBool::new(false),
        here,
        lent,
    })
}

/// Starts `interface`'s thread, or wakes the one it had before it was taken
/// away, for one made again.
fn run_thread(interface: &'static Interface) -> Result<(), &'static str> {
    if interface.thread.get().is_some() {
        interface.wake();
        return Ok(());
    }
    let options = Options::new().held().policy(Policy::Fair { nice: NICE });
    match sched::spawn(interface.name.as_str(), run, interface.number, options) {
        Ok(thread) => {
            let _ = interface.thread.set(thread.clone());
            sched::release(&thread);
            Ok(())
        }
        Err(_) => Err("its thread could not start"),
    }
}

/// The sockets the stack of a network space or a segment has slots for at
/// first: it grows as the machine's do.
const SPACE_SOCKETS: usize = 32;
/// The MTU of a segment's links unless it is made with another, as an
/// Ethernet's.
pub const SEGMENT_MTU: usize = 1500;
/// The smallest MTU a segment is made with: IPv6's least.
pub const SEGMENT_MTU_MIN: usize = 1280;
/// The largest: the loopback link's longest packet.
pub const SEGMENT_MTU_MAX: usize = 65_520;
/// How many of the longest packets a segment's link holds until its stack
/// takes them back.
const SEGMENT_PACKETS: usize = 32;

/// The stacks of the network spaces and segments that live, which the
/// `netspaces` thread polls for their timers (ADR 0638). A sender polls a
/// stack at once, as `lo`'s are.
struct Spaces {
    list: Mutex<Vec<Weak<Interface, Kmalloc>, Kmalloc>>,
    thread: Once<Option<ThreadRef>>,
}

static SPACES: Once<Spaces> = Once::new();

/// A stack that was built, or none if there was no memory for it.
type Built = Option<Box<Stack<Card>, Kmalloc>>;

/// What a network space's stack is built from: its link and the stack's
/// memory.
struct ToBuild {
    link: ToLink,
    memory: Memory,
}

/// The link of a stack [`build_stack`] builds.
enum ToLink {
    /// A loopback link, with its ring and its MTU.
    Loopback { ring: &'static mut [u8], mtu: usize },
    /// A LAN port's (ADR 0944).
    Lan(links::Lan),
}

/// What the thread that builds a stack is asked, and its answer.
static TO_BUILD: Mutex<Option<ToBuild>> = Mutex::new(None);
static BUILT: Mutex<Option<Built>> = Mutex::new(None);
/// Whether a stack is being built: one at a time.
static BUILDING: AtomicBool = AtomicBool::new(false);
static BUILT_COUNT: AtomicUsize = AtomicUsize::new(0);

/// The pages of the stack of the thread that builds a network space's
/// stack: the stack and its card are built on it, as a bridge's are
/// (`links::MAKER_STACK_PAGES`), and not in the frames of the system call
/// that makes the space, whose stack is 16 KiB (ADR 0058).
const BUILDER_STACK_PAGES: usize = 16;

/// The wait key of the builds.
fn build_key() -> usize {
    ptr::addr_of!(BUILDING) as usize
}

/// Builds a network space's stack on a thread of its own, which this one
/// waits for: `None` if there is no memory, or the thread cannot start.
fn build_stack(to_build: ToBuild) -> Built {
    // One at a time: the thread takes what is asked from a place there is
    // one of.
    while BUILDING.swap(true, Ordering::AcqRel) {
        wait::wait_until(build_key(), "netspace", || !BUILDING.load(Ordering::Acquire));
    }
    *TO_BUILD.lock() = Some(to_build);
    let before = BUILT_COUNT.load(Ordering::Acquire);
    let options =
        Options::new().policy(Policy::Fair { nice: NICE }).stack_pages(BUILDER_STACK_PAGES);
    let built = match sched::spawn("netspace", build_on_thread, 0, options) {
        Ok(thread) => {
            sched::release(&thread);
            wait::wait_until(build_key(), "netspace", || {
                BUILT_COUNT.load(Ordering::Acquire) != before
            });
            BUILT.lock().take().flatten()
        }
        Err(_) => None,
    };
    // What was not taken, if the thread did not start, is let go.
    *TO_BUILD.lock() = None;
    BUILDING.store(false, Ordering::Release);
    wait::wake_all(build_key());
    built
}

/// The thread that builds a stack: its frame holds the card and the
/// stack's construction, which are large.
fn build_on_thread(_: usize) {
    let asked = TO_BUILD.lock().take();
    let stack = asked.and_then(|ToBuild { link, memory }| {
        let card = match link {
            ToLink::Loopback { ring, mtu } => Card::Loopback(Loopback::new(ring, mtu)),
            ToLink::Lan(lan) => Card::Lan(lan),
        };
        new_stack(card, memory)
    });
    *BUILT.lock() = Some(stack);
    BUILT_COUNT.fetch_add(1, Ordering::AcqRel);
    wait::wake_all(build_key());
}

/// Makes the stack of a segment if `segment` gives its name and MTU, else
/// a network space's `lo`, on a loopback link, with its memory lent from the heap, and has the
/// `netspaces` thread poll it for its timers. Never inlined: the stack is
/// built in a frame of its own (ADR 0058).
#[inline(never)]
fn space_stack(segment: Option<(&str, usize)>) -> Option<Arc<Interface, Kmalloc>> {
    let (name, number, mtu, ring_len) = match segment {
        Some((name, mtu)) => (name, 1, mtu, Loopback::ring_for(SEGMENT_PACKETS, mtu)),
        None => ("lo", 0, LOOPBACK_MTU, LOOPBACK_RING),
    };
    let (ring_loan, ring) = Loan::of(radix_mm::bytes::zeroed(ring_len, kmalloc()).ok()?);
    let (receive_loan, receive) = Loan::of(radix_mm::bytes::zeroed(mtu, kmalloc()).ok()?);
    let (transmit_loan, transmit) = Loan::of(radix_mm::bytes::zeroed(mtu, kmalloc()).ok()?);
    let (slots, sockets) = slots(SPACE_SOCKETS)?;
    let memory = Memory { receive, ahead: &mut [], transmit, frame: &mut [], mtu, sockets };
    let to_build = ToBuild { link: ToLink::Loopback { ring, mtu }, memory };
    let stack = build_stack(to_build)?;
    let mut text = TextBuf::<16>::new();
    let _ = text.write_str(name);
    let lent = Lent {
        _receive: receive_loan,
        _transmit: transmit_loan,
        _frame: None,
        _ring: Some(ring_loan),
    };
    let interface = interface(text, number, stack, slots, true, Some(lent))?;
    let interface = Arc::try_new_in(interface, kmalloc()).ok()?;
    attend(&interface)?;
    Some(interface)
}

/// Has the `netspaces` thread, which the first to come starts, poll
/// `interface`: `None` without the memory. Never inlined, as
/// [`space_stack`]'s frame is large.
#[inline(never)]
fn attend(interface: &Arc<Interface, Kmalloc>) -> Option<()> {
    let spaces = SPACES
        .call_once(|| Spaces { list: Mutex::new(Vec::new_in(kmalloc())), thread: Once::new() });
    let thread = spaces.thread.call_once(|| {
        let options = Options::new().held().policy(Policy::Fair { nice: NICE });
        let thread = sched::spawn("netspaces", run_spaces, 0, options).ok()?;
        let kept = thread.clone();
        sched::release(&thread);
        Some(kept)
    });
    let Some(thread) = thread else {
        error!("Net: the thread of the network spaces could not start");
        return None;
    };
    let _ = interface.thread.set(thread.clone());
    let mut list = spaces.list.lock();
    list.try_reserve(1).ok()?;
    let _ = list.push_within_capacity(Arc::downgrade(interface));
    Some(())
}

/// The stack of a LAN port (ADR 0944) of a segment called `name`, on
/// `lan`, whose packets are of `mtu` bytes at most (1,500 at most, as the
/// queues between it and its parent hold), with its memory lent from the
/// heap. Its thread, which [`start_port`] starts, polls it. Never inlined:
/// the stack is built in a frame of its own (ADR 0058).
#[inline(never)]
pub fn lan_stack(name: &str, lan: links::Lan, mtu: usize) -> Option<Arc<Interface, Kmalloc>> {
    let (receive_loan, receive) = Loan::of(radix_mm::bytes::zeroed(LARGE, kmalloc()).ok()?);
    let (transmit_loan, transmit) = Loan::of(radix_mm::bytes::zeroed(LARGE, kmalloc()).ok()?);
    let (frame_loan, frame) = Loan::of(radix_mm::bytes::zeroed(TAGGED_FRAME, kmalloc()).ok()?);
    let (slots, sockets) = slots(SPACE_SOCKETS)?;
    let mtu = mtu.min(SEGMENT_MTU);
    // Its frames were joined as its parent took them.
    let memory = Memory { receive, ahead: &mut [], transmit, frame, mtu, sockets };
    let stack = build_stack(ToBuild { link: ToLink::Lan(lan), memory })?;
    let mut text = TextBuf::<16>::new();
    let _ = text.write_str(name);
    let lent = Lent {
        _receive: receive_loan,
        _transmit: transmit_loan,
        _frame: Some(frame_loan),
        _ring: None,
    };
    let interface = interface(text, 1, stack, slots, false, Some(lent))?;
    Arc::try_new_in(interface, kmalloc()).ok()
}

/// Starts the thread of the LAN port `id`, whose stack is `interface`,
/// which polls it until the port is taken away ([`Interface::go`]): false
/// if it could not start.
pub fn start_port(id: links::PortId, interface: &Arc<Interface, Kmalloc>) -> bool {
    let options = Options::new().held().policy(Policy::Fair { nice: NICE });
    let Ok(thread) = sched::spawn(interface.name.as_str(), run_port, id.packed(), options) else {
        return false;
    };
    let _ = interface.thread.set(thread.clone());
    links::attach_port(id, interface, thread.clone());
    sched::release(&thread);
    true
}

/// A LAN port's thread: polls its stack as a card's thread does its own.
fn run_port(packed: usize) {
    if let Some(interface) = links::port_stack(packed) {
        serve(&interface, false);
    }
}

/// The stack of a new network space's `lo`: 127.0.0.1/8 and ::1, with
/// room for its sockets.
pub fn space_loopback() -> Option<Arc<Interface, Kmalloc>> {
    let interface = space_stack(None)?;
    {
        let mut stack = interface.stack.lock();
        stack.set_ipv4_addresses(&[Ipv4Cidr::new(LOOPBACK, 8)]);
        stack.set_ipv6_addresses(&[Ipv6Cidr::new(LOOPBACK_IPV6, 128)]);
    }
    Some(interface)
}

/// The stack of a new segment called `name`, of `prefixes` (ADR 0638),
/// whose links take packets of `mtu` bytes at most: it holds the gateway's
/// addresses, the first host of each prefix, and takes the packets of
/// every address as its own, so that its members, of whom there are up to
/// a thousand, need no address of theirs on it: a member's sockets on it
/// are bound to its own addresses.
pub fn segment_stack(
    name: &str,
    prefixes: Prefixes,
    mtu: usize,
) -> Option<Arc<Interface, Kmalloc>> {
    let interface = space_stack(Some((name, mtu)))?;
    {
        let (v4, v6) = (prefixes.v4(), prefixes.v6());
        let mut stack = interface.stack.lock();
        stack.set_ipv4_addresses(&[Ipv4Cidr::new(prefixes.gateway_v4(), v4.prefix_len())]);
        stack.set_ipv6_addresses(&[Ipv6Cidr::new(prefixes.gateway_v6(), v6.prefix_len())]);
        stack.set_any_ip(true);
    }
    Some(interface)
}

/// The thread that polls the timers of the stacks of network spaces and
/// segments, as `lo`'s thread does for `lo`'s: a sender polls its stack at
/// once, and wakes this thread if a timer it set is due before the thread
/// would wake.
fn run_spaces(_: usize) {
    let Some(spaces) = SPACES.get() else { return };
    loop {
        let mut next: Option<u64> = None;
        let mut at = 0;
        loop {
            let weak = spaces.list.lock().get(at).cloned();
            let Some(weak) = weak else { break };
            let Some(interface) = weak.upgrade() else {
                let mut list = spaces.list.lock();
                if list.get(at).is_some_and(|other| other.ptr_eq(&weak)) {
                    list.swap_remove(at);
                }
                continue;
            };
            let due = interface.tick();
            next = [next, due].into_iter().flatten().min();
            at += 1;
        }
        match next {
            Some(due) if due <= sched::now_ns() => sched::yield_now(),
            Some(due) => sched::block_until(due, "netspaces"),
            None => sched::block("netspaces"),
        }
    }
}

impl Interface {
    /// Polls its stack and takes its orphans that have gone, for the
    /// `netspaces` thread: when it wants to be polled next.
    fn tick(&self) -> Option<u64> {
        let mut stack = self.stack.lock();
        let now = sched::now_ns();
        if stack.poll(now) {
            self.refill(&mut stack, now);
        }
        let orphans = self.reap(&mut stack, now);
        let after = sched::now_ns();
        let delay = stack.poll_delay(after).map(|delay| after.saturating_add(delay));
        let due = [delay, orphans].into_iter().flatten().min();
        // Under the stack's lock, as `run` does it.
        self.wake_at.store(due.unwrap_or(u64::MAX), Ordering::Relaxed);
        due
    }
}

impl Drop for Interface {
    /// The orphans of a stack that goes, a space's or a segment's, are
    /// taken out of it, and their memory with them.
    fn drop(&mut self) {
        let name = self.name.clone();
        let orphans = core::mem::replace(self.orphans.get_mut(), Vec::new_in(kmalloc()));
        let stack = self.stack.0.get_mut();
        for orphan in orphans {
            end_orphan(stack, orphan, name.as_str());
        }
    }
}

/// The most addresses `lo` has of each version of IP: its own and the
/// cards', as many as fit.
const LOOPBACK_ADDRESSES: usize = 8;

/// Gives `lo` the cards' addresses with its own, after a card's changed:
/// each card's first, then their others, while there is room; and their
/// IPv6 ones that are not link-local, likewise.
fn addresses_changed() {
    addresses_changed_ipv4();
    let Some(lo) = LO.get() else { return };
    let mut addresses = [Ipv6Cidr::new(LOOPBACK_IPV6, 128); LOOPBACK_ADDRESSES];
    let mut count = 1;
    for interface in interfaces().filter(|interface| !interface.is_loopback()) {
        let stack = interface.stack.lock();
        for cidr in stack.ipv6_addresses().filter(|cidr| !ipv6::link_local(&cidr.address())) {
            if count == LOOPBACK_ADDRESSES {
                break;
            }
            addresses[count] = Ipv6Cidr::new(cidr.address(), 128);
            count += 1;
        }
    }
    lo.stack.lock().set_ipv6_addresses(&addresses[..count]);
}

/// Gives `lo` the cards' IPv4 addresses, as [`addresses_changed`] says.
fn addresses_changed_ipv4() {
    let Some(lo) = LO.get() else { return };
    let mut addresses = [LOOPBACK_OWN[0]; LOOPBACK_ADDRESSES];
    addresses[..LOOPBACK_OWN.len()].copy_from_slice(&LOOPBACK_OWN);
    let mut count = LOOPBACK_OWN.len();
    for first in [true, false] {
        for interface in interfaces().filter(|interface| !interface.is_loopback()) {
            let stack = interface.stack.lock();
            let (skip, take) = if first { (0, 1) } else { (1, usize::MAX) };
            for cidr in stack.ipv4_addresses().skip(skip).take(take) {
                if count == LOOPBACK_ADDRESSES {
                    break;
                }
                addresses[count] = Ipv4Cidr::new(cidr.address(), 32);
                count += 1;
            }
        }
    }
    lo.stack.lock().set_ipv4_addresses(&addresses[..count]);
}

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// A stack on `card` with `memory`, on the heap, made in a frame of its
/// own so that the frames of those who make interfaces hold only a
/// pointer to it.
#[inline(never)]
fn new_stack(card: Card, memory: Memory) -> Option<Box<Stack<Card>, Kmalloc>> {
    let stack = Stack::new(card, memory, radix_random::u64(), sched::now_ns());
    Box::try_new_in(stack, kmalloc()).ok()
}

/// `len` zero bytes from the heap, for as long as the kernel runs.
fn forever(len: usize) -> Option<&'static mut [u8]> {
    radix_mm::bytes::zeroed(len, kmalloc()).ok().map(Vec::leak)
}

/// `len` values made by `make`, on the heap.
fn values<T>(make: fn() -> T, len: usize) -> Option<Vec<T, Kmalloc>> {
    let mut items = Vec::new_in(kmalloc());
    items.try_reserve_exact(len).ok()?;
    while items.len() < len && items.push_within_capacity(make()).is_ok() {}
    Some(items)
}

/// Slots for `len` sockets, lent from the heap.
fn slots(len: usize) -> Option<(Slots, &'static mut [SocketStorage<'static>])> {
    values(|| SocketStorage::EMPTY, len).map(Loan::of)
}

/// The leases of a pinger's memory, which comes back when it closes.
struct PingLeases {
    receive_meta: Lease<icmp::PacketMetadata, Kmalloc>,
    receive: Lease<u8, Kmalloc>,
    transmit_meta: Lease<icmp::PacketMetadata, Kmalloc>,
    transmit: Lease<u8, Kmalloc>,
}

/// Where a pinger's memory is once it came back, as raw pointers: what
/// it was lent as is not used again.
struct PingPlaces {
    receive_meta: *mut [icmp::PacketMetadata],
    receive: *mut [u8],
    transmit_meta: *mut [icmp::PacketMetadata],
    transmit: *mut [u8],
}

impl PingPlaces {
    /// Where `memory` is: its slices end here.
    fn of(memory: PingMemory) -> PingPlaces {
        let PingMemory { receive_meta, receive, transmit_meta, transmit } = memory;
        PingPlaces {
            receive_meta: ptr::from_mut(receive_meta),
            receive: ptr::from_mut(receive),
            transmit_meta: ptr::from_mut(transmit_meta),
            transmit: ptr::from_mut(transmit),
        }
    }
}

impl PingLeases {
    /// Memory for a pinger, lent from the heap: room for four echo
    /// messages of up to 128 bytes each way.
    fn lend() -> Option<(PingLeases, PingMemory)> {
        let receive_meta = values(|| icmp::PacketMetadata::EMPTY, 4)?;
        let receive = radix_mm::bytes::zeroed(512, kmalloc()).ok()?;
        let transmit_meta = values(|| icmp::PacketMetadata::EMPTY, 4)?;
        let transmit = radix_mm::bytes::zeroed(512, kmalloc()).ok()?;
        let (receive_meta_lease, receive_meta) = lease::lend(receive_meta);
        let (receive_lease, receive) = lease::lend(receive);
        let (transmit_meta_lease, transmit_meta) = lease::lend(transmit_meta);
        let (transmit_lease, transmit) = lease::lend(transmit);
        let leases = PingLeases {
            receive_meta: receive_meta_lease,
            receive: receive_lease,
            transmit_meta: transmit_meta_lease,
            transmit: transmit_lease,
        };
        Some((leases, PingMemory { receive_meta, receive, transmit_meta, transmit }))
    }

    /// Takes the memory back, from where it came back to: false if some of
    /// it was not where it was lent, and stays lent.
    #[allow(unsafe_code)]
    fn end(self, places: &PingPlaces) -> bool {
        // SAFETY: `places` is where the pinger's memory came back to, as
        // the return value of `Pinger::new` or `Pinger::close`, turned into
        // raw pointers by `PingPlaces::of` and not used otherwise: nothing
        // else reaches the memory, and no call still running has it as an
        // argument. `end` checks each is where it was lent.
        let ended = unsafe {
            [
                self.receive_meta.end(places.receive_meta).is_ok(),
                self.receive.end(places.receive).is_ok(),
                self.transmit_meta.end(places.transmit_meta).is_ok(),
                self.transmit.end(places.transmit).is_ok(),
            ]
        };
        ended.into_iter().all(|ended| ended)
    }
}

fn on_interrupt(index: usize) {
    if let Some(interface) = INTERFACES.get(index).and_then(Once::get) {
        interface.kick();
    }
}

/// Card `index` has something for the stack: wakes its thread. For a
/// card another's interrupt wakes, Hyper-V's; works from interrupt
/// handlers.
pub fn wake_card(index: usize) {
    on_interrupt(index);
}

/// Gives a network card that is not on PCI, `nic`, an interface and its
/// thread: Hyper-V's synthetic card (ADR 0423), which VMBus's interrupt
/// wakes through [`wake_card`]. `driver` names its driver, and `place`
/// where it is. Returns the card's number, for [`wake_card`]; `None`,
/// logged, if it could not be given an interface. It builds the card's
/// stack in its frame: VMBus's thread has the stack for it
/// (`hyperv::STACK_PAGES`).
#[inline(never)]
pub fn attach_other(nic: impl Nic + 'static, driver: &'static str, place: &str) -> Option<usize> {
    let index = COUNT.load(Ordering::Relaxed);
    if index >= MAX_CARDS {
        warn!("Net: too many network cards; the one at {place} is left alone");
        return None;
    }
    let Some(nic) = boxed(nic) else {
        warn!("Net: out of memory setting up the card at {place}");
        return None;
    };
    let info = nic.info();
    let mut about = About::new(driver, info.mac, info.receive_slots, info.transmit_slots);
    let _ = about.model.write_str(info.model);
    let _ = write!(about.what, "a {}", info.model);
    let _ = about.how.write_str("VMBus events");
    let card = Card::Nic { nic, vector: None, woken: true, lanes: None };
    match attach(&place, index, card, None, &about) {
        Ok(()) => Some(index),
        Err(why) => {
            warn!("Net: could not set up {} at {place}: {why}", about.what);
            None
        }
    }
}

/// Sets up the virtio network card `function`. Its frame holds the stack
/// before it goes in place: kept out of the PCI scan's
/// (tools/xtask/src/frames.rs allows it).
#[inline(never)]
pub fn bind(function: &Function) {
    let Some(index) = free_index(function, "radix-virtio") else { return };
    let address = function.address();
    match start(function, index) {
        Ok(()) => crate::fs::disk::set_driver(address, "radix-virtio"),
        Err(why) => {
            crate::fs::disk::set_failure(address, "radix-virtio", &why);
            warn!("Net: could not set up the virtio network card at {address}: {why}");
        }
    }
}

/// A network card one of the drivers that share `radix-nic` knows.
#[derive(Clone, Copy, Debug)]
pub enum Known {
    /// One of Intel's (`radix-intel-net`).
    Intel(radix_intel_net::Model),
    /// VMware's paravirtual card (`radix-vmxnet3`).
    Vmxnet3,
    /// Amazon's Elastic Network Adapter (`radix-ena`).
    Ena,
    /// Google's virtual network card (`radix-gve`).
    Gve,
    /// One of Realtek's (`radix-realtek-net`).
    Realtek(radix_realtek_net::Model),
    /// One of Atheros' or a Killer (`radix-atheros-net`).
    Atheros(radix_atheros_net::Model),
    /// One of Broadcom's NetXtreme chips (`radix-broadcom-net`).
    Broadcom(radix_broadcom_net::Model),
    /// One of Realtek's 2.5 and 5 gigabit chips (`radix-rge-net`).
    Rge(radix_rge_net::Model),
}

impl Known {
    /// Whether it should have an MSI, if it has one.
    fn msi(self) -> bool {
        match self {
            Known::Intel(model) => model.msi(),
            Known::Realtek(model) => model.msi(),
            Known::Atheros(model) => model.msi(),
            Known::Broadcom(model) => model.msi(),
            Known::Rge(model) => model.msi(),
            Known::Vmxnet3 | Known::Ena | Known::Gve => true,
        }
    }

    /// Whether its interrupt is MSI-X's, which it alone has.
    fn msix(self) -> bool {
        matches!(self, Known::Ena | Known::Gve)
    }

    /// Its driver's name, the crate's.
    fn driver(self) -> &'static str {
        match self {
            Known::Intel(_) => "radix-intel-net",
            Known::Vmxnet3 => "radix-vmxnet3",
            Known::Ena => "radix-ena",
            Known::Gve => "radix-gve",
            Known::Realtek(_) => "radix-realtek-net",
            Known::Atheros(_) => "radix-atheros-net",
            Known::Broadcom(_) => "radix-broadcom-net",
            Known::Rge(_) => "radix-rge-net",
        }
    }

    /// The article its name takes.
    fn article(self) -> &'static str {
        match self {
            Known::Intel(_) | Known::Ena => "an",
            Known::Vmxnet3 | Known::Gve | Known::Realtek(_) | Known::Rge(_) => "a",
            Known::Atheros(model) => model.article(),
            Known::Broadcom(model) => model.article(),
        }
    }
}

/// Its maker and model: "Intel 82574L".
impl fmt::Display for Known {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Known::Intel(model) => write!(f, "Intel {}", model.name),
            Known::Vmxnet3 => f.write_str("VMware VMXNET3"),
            Known::Ena => f.write_str("Amazon ENA"),
            Known::Gve => f.write_str("Google gVNIC"),
            Known::Realtek(model) => write!(f, "Realtek {}", model.name),
            Known::Atheros(model) => f.write_str(model.name),
            Known::Broadcom(model) => f.write_str(model.name),
            Known::Rge(model) => f.write_str(model.name.unwrap_or("Realtek RTL8125/RTL8126")),
        }
    }
}

/// The network card `function` is, if a driver that shares `radix-nic`
/// knows it.
pub fn identify(function: &Function) -> Option<Known> {
    let (vendor, device) = (function.vendor_id(), function.device_id());
    if (vendor, device) == (radix_vmxnet3::VENDOR, radix_vmxnet3::DEVICE) {
        return Some(Known::Vmxnet3);
    }
    if radix_ena::identify(vendor, device) {
        return Some(Known::Ena);
    }
    if (vendor, device) == (radix_gve::VENDOR, radix_gve::DEVICE) {
        return Some(Known::Gve);
    }
    if let Some(model) = radix_realtek_net::identify(vendor, device, function.subsystem_id()) {
        return Some(Known::Realtek(model));
    }
    if let Some(model) = radix_atheros_net::identify(vendor, device) {
        return Some(Known::Atheros(model));
    }
    if let Some(model) = radix_broadcom_net::identify(vendor, device) {
        return Some(Known::Broadcom(model));
    }
    if let Some(model) = radix_rge_net::identify(vendor, device) {
        return Some(Known::Rge(model));
    }
    radix_intel_net::identify(vendor, device).map(Known::Intel)
}

/// Sets up the network card `function`, which [`identify`] knew as
/// `card`; kept out of the PCI scan's frame, as [`bind`] is.
#[inline(never)]
pub fn bind_card(function: &Function, card: Known) {
    let Some(index) = free_index(function, card.driver()) else { return };
    if leaves(card) {
        if <Arch as Devices>::isolate(function.address()) {
            if let Err(why) = leave_card(function, card, index) {
                let address = function.address();
                crate::fs::disk::set_failure(address, "program", &why);
                warn!(
                    "Net: could not leave the {card} network card at {address} to a program: {why}"
                );
            }
            return;
        }
        warn!(
            "Net: the kernel drives the {card} network card at {} itself, though e1000=program \
             asks for a program: no IOMMU confines it, with its interrupts, to its own memory",
            function.address()
        );
    }
    let address = function.address();
    match start_card(function, card, index) {
        Ok(()) => crate::fs::disk::set_driver(address, card.driver()),
        Err(why) => {
            crate::fs::disk::set_failure(address, card.driver(), &why);
            warn!("Net: could not set up the {card} network card at {address}: {why}");
        }
    }
}

/// Whether `card` is one `e1000=program` leaves to a program: an e1000
/// or e1000e, radix-intel-net's `em` family.
fn leaves(card: Known) -> bool {
    E1000_PROGRAM.load(Ordering::Relaxed)
        && matches!(card, Known::Intel(model) if matches!(model.kind, radix_intel_net::Kind::Em(_)))
}

/// Leaves the card `function`, which an IOMMU isolates, to a driver
/// program, numbered `index` among the cards: its interface comes now,
/// down until a driver attaches it (`program`).
fn leave_card(function: &Function, card: Known, index: usize) -> Result<(), Failure> {
    let left = crate::user::device::leave(function, index).ok_or("too many cards are left")?;
    let interface =
        add_interface(index, Card::Program(program::Program::new(left, fallback_mac())))?;
    crate::fs::disk::set_driver(function.address(), "program");
    info!(
        "Net: {} is {} {card} network card at {}, left for a driver program (e1000=program)",
        interface.name,
        card.article(),
        function.address()
    );
    run_thread(interface).map_err(Failure::Other)
}

/// The number the next card found, one of `driver`'s, takes, if there is
/// room for it.
fn free_index(function: &Function, driver: &'static str) -> Option<usize> {
    let index = COUNT.load(Ordering::Relaxed);
    if index >= MAX_CARDS {
        let address = function.address();
        crate::fs::disk::set_failure(address, driver, &"too many network cards");
        warn!("Net: too many network cards; the one at {address} is left alone");
        return None;
    }
    Some(index)
}

/// Why a card could not be set up.
enum Failure {
    /// The virtio driver refused it.
    Card(radix_virtio::Error),
    /// Its driver refused it.
    Nic(radix_nic::Error),
    Other(&'static str),
}

impl From<&'static str> for Failure {
    fn from(why: &'static str) -> Failure {
        Failure::Other(why)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Card(err) => write!(f, "{err}"),
            Failure::Nic(err) => write!(f, "{err}"),
            Failure::Other(why) => f.write_str(why),
        }
    }
}

/// A random, locally administered, unicast address, for a card that has
/// none of its own.
fn fallback_mac() -> [u8; 6] {
    let mut mac = [0u8; 6];
    radix_random::fill(&mut mac);
    mac[0] = (mac[0] & !0x01) | 0x02;
    mac
}

/// Waits `us` microseconds, where a card needs time while it starts:
/// asleep, for a millisecond or more.
fn delay(us: u32) {
    let us = u64::from(us);
    if us >= 1_000 {
        sched::sleep_ns(us * 1_000);
    } else {
        Arch::delay_us(us);
    }
}

fn start(function: &Function, index: usize) -> Result<(), Failure> {
    function.enable_memory_and_dma();
    let mut map_bar = |_: usize, bar: Bar| match bar {
        Bar::Memory { address, size, .. } => {
            <Arch as Devices>::map_device(address, usize::try_from(size).ok()?)
        }
        Bar::Io { .. } => None,
    };
    let transport = Transport::find(function, &mut map_bar).map_err(Failure::Card)?;
    // One MSI-X entry, for both queues, if the card and the kernel have
    // them; otherwise the card is polled.
    let interrupt = MsiX::find(function).and_then(|msix| {
        let (bar, offset) = msix.table_location();
        let Some(Bar::Memory { address, .. }) = function.bar(bar) else { return None };
        let table = <Arch as Devices>::map_device(address + offset, msix.table_len())?;
        let (vector, message) =
            <Arch as Devices>::allocate_interrupt(function.address(), on_interrupt, index)?;
        msix.enable_masked(function);
        msix.set_entry(&table, 0, message);
        msix.unmask_all(function);
        Some(vector)
    });
    let entry = if interrupt.is_some() { 0 } else { NO_VECTOR };
    let net = new_net(function, transport, entry).inspect_err(|_| {
        if let Some(vector) = interrupt {
            <Arch as Devices>::free_interrupt(vector);
        }
    })?;
    // From here a failure drops the card, which stops it.
    let info = net.info();
    let mut about = About::new("radix-virtio", info.mac, info.receive_slots, info.transmit_slots);
    let _ = about.what.write_str("a virtio network card");
    let _ = about.model.write_str("virtio");
    let _ = match interrupt {
        Some(vector) => write!(about.how, "MSI-X vector {vector:#x}"),
        None => about.how.write_str("polled"),
    };
    attach(&function.address(), index, Card::Virtio { net, vector: interrupt }, None, &about)
}

/// Starts the virtio network card `function` through `transport`, its
/// queues' interrupts on MSI-X entry `entry`, onto the heap. Never inlined:
/// the card is built in a frame of its own, which is let go before its
/// stack is built (ADR 0058).
#[inline(never)]
fn new_net(
    function: &Function,
    transport: Transport,
    entry: u16,
) -> Result<Box<Net, Kmalloc>, Failure> {
    let mut alloc = |pages: usize| <Arch as Devices>::alloc_dma(function.address(), pages, false);
    let net = Net::new(transport, entry, fallback_mac(), &mut alloc).map_err(Failure::Card)?;
    // No room drops the card, which stops it.
    Box::try_new_in(net, kmalloc()).map_err(|_| Failure::Other("out of memory"))
}

/// The registers of `function`'s BAR `bar`, mapped.
fn map_registers(function: &Function, bar: usize) -> Result<Mmio, Failure> {
    let Some(Bar::Memory { address, size, .. }) = function.bar(bar) else {
        return Err(Failure::Other("its registers are not in memory"));
    };
    let len = usize::try_from(size).map_err(|_| "its registers are too large")?;
    let regs =
        <Arch as Devices>::map_device(address, len).ok_or("its registers could not be mapped")?;
    Ok(regs)
}

fn start_card(function: &Function, card: Known, index: usize) -> Result<(), Failure> {
    function.enable_memory_and_dma();
    // Realtek's registers are in their first memory BAR, after one of
    // I/O ports: the second on the PCI RTL8169, the third on the PCI
    // Express chips.
    let first = match card {
        Known::Realtek(_) | Known::Rge(_) => (0..6)
            .find(|&bar| matches!(function.bar(bar), Some(Bar::Memory { .. })))
            .ok_or("its registers are not in memory")?,
        _ => 0,
    };
    let regs = map_registers(function, first)?;
    // VMXNET3's commands are in a second BAR, gVNIC's doorbells in its
    // third, and the APE of Broadcom's chips that have one too; the flash
    // registers of the 82579, I217 and I218 in their second.
    let more = match card {
        Known::Vmxnet3 => Some(map_registers(function, 1)?),
        Known::Gve => Some(map_registers(function, 2)?),
        Known::Broadcom(model) if model.ape() => Some(map_registers(function, 2)?),
        Known::Intel(radix_intel_net::Model { kind: radix_intel_net::Kind::Pch(mac), .. })
            if mac.flash_bar() =>
        {
            Some(map_registers(function, 1)?)
        }
        Known::Broadcom(_) => None,
        Known::Intel(_) | Known::Ena | Known::Realtek(_) | Known::Atheros(_) | Known::Rge(_) => {
            None
        }
    };
    let source = function.address();
    let mut lanes = match card {
        Known::Intel(model) => Lanes::new(function, index, model.lanes()),
        _ => None,
    };
    // Without lanes, one interrupt for everything, if the card should have
    // one and it and the kernel have one; otherwise the card is polled.
    let interrupt = if lanes.is_some() {
        None
    } else if card.msix() {
        msix_all(function, index)
    } else {
        card.msi().then(|| Msi::find(function)).flatten().and_then(|msi| {
            let (vector, message) =
                <Arch as Devices>::allocate_interrupt(source, on_interrupt, index)?;
            msi.enable(function, message);
            Some(vector)
        })
    };
    // The older Realtek chips reach only the first 4 GiB, Atheros' rings
    // share the high half of their addresses, and Broadcom's hang on a
    // DMA across a 4 GiB line, which memory below 4 GiB cannot cross.
    let below_4g = matches!(card, Known::Realtek(_) | Known::Atheros(_) | Known::Broadcom(_));
    let mut alloc = |pages: usize| <Arch as Devices>::alloc_dma(source, pages, below_4g);
    let mut delay = delay;
    let how = match (&lanes, interrupt) {
        (Some(lanes), _) => radix_nic::Interrupt::Lanes(lanes.spread()),
        (None, Some(_)) => radix_nic::Interrupt::Msi,
        (None, None) => radix_nic::Interrupt::Polled,
    };
    let mut jack = None;
    let started = match card {
        // The jack of the X710's family has its firmware, which tells it of
        // the link.
        Known::Intel(radix_intel_net::Model { name, kind: radix_intel_net::Kind::I40e(mac) }) => {
            let resources = radix_intel_net::Resources {
                alloc: &mut alloc,
                delay: &mut delay,
                lanes: &mut |lane| lanes.as_mut().is_some_and(|lanes| lanes.give(lane)),
            };
            let mut keep = |its| {
                jack = jack::Jack::new(its);
                jack.is_some()
            };
            let mac_address = fallback_mac();
            radix_intel_net::i40e::start(name, mac, regs, how, mac_address, resources, &mut keep)
                .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory))
        }
        // The Ethernet in Intel's chipsets reads its configuration space
        // and keeps time while it runs.
        Known::Intel(model) if matches!(model.kind, radix_intel_net::Kind::Pch(_)) => {
            let platform =
                radix_intel_net::pch::Platform { function, flash: more, clock: sched::now_ns };
            radix_intel_net::pch::start(
                model,
                regs,
                platform,
                how,
                fallback_mac(),
                &mut alloc,
                &mut delay,
            )
            .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory))
        }
        Known::Intel(model) => {
            let resources = radix_intel_net::Resources {
                alloc: &mut alloc,
                delay: &mut delay,
                lanes: &mut |lane| lanes.as_mut().is_some_and(|lanes| lanes.give(lane)),
            };
            radix_intel_net::start(model, regs, how, fallback_mac(), resources).and_then(|nic| {
                jack = nic.jack().and_then(jack::Jack::new);
                boxed(nic).ok_or(radix_nic::Error::NoMemory)
            })
        }
        Known::Vmxnet3 => more
            .ok_or(radix_nic::Error::Registers)
            .and_then(|commands| {
                radix_vmxnet3::start(regs, commands, how, fallback_mac(), &mut alloc)
            })
            .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory)),
        Known::Ena => {
            radix_ena::start(regs, function.revision(), how, fallback_mac(), &mut alloc, &mut delay)
                .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory))
        }
        Known::Gve => more
            .ok_or(radix_nic::Error::Registers)
            .and_then(|doors| {
                radix_gve::start(
                    regs,
                    doors,
                    function.revision(),
                    how,
                    fallback_mac(),
                    &mut alloc,
                    &mut delay,
                )
            })
            .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory)),
        Known::Realtek(_) => radix_realtek_net::start(
            function.device_id(),
            regs,
            how,
            fallback_mac(),
            &mut alloc,
            &mut delay,
        )
        .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory)),
        Known::Atheros(model) => {
            let pci = radix_atheros_net::Pci {
                revision: function.revision(),
                subsystem: function.subsystem(),
                express: function.find_capability(capability::EXPRESS),
            };
            radix_atheros_net::start(
                model,
                pci,
                regs,
                how,
                fallback_mac(),
                &mut alloc,
                &mut delay,
                sched::now_ns,
            )
            .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory))
        }
        Known::Broadcom(model) => radix_broadcom_net::start(
            model,
            function,
            regs,
            more,
            how,
            fallback_mac(),
            &mut alloc,
            &mut delay,
            sched::now_ns,
        )
        .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory)),
        Known::Rge(model) => radix_rge_net::start(
            model,
            regs,
            function.find_capability(capability::EXPRESS),
            how,
            fallback_mac(),
            &mut alloc,
            &mut delay,
            sched::now_ns,
        )
        .and_then(|nic| boxed(nic).ok_or(radix_nic::Error::NoMemory)),
    };
    let nic = started.map_err(|err| {
        if let Some(vector) = interrupt {
            <Arch as Devices>::free_interrupt(vector);
        }
        Failure::Nic(err)
    })?;
    // From here a failure drops the card, which stops it.
    let info = nic.info();
    let mut about = About::new(card.driver(), info.mac, info.receive_slots, info.transmit_slots);
    // A Realtek card is named by its chip, which only its registers say.
    let _ = match card {
        Known::Realtek(_) => write!(about.model, "Realtek {}", info.model),
        Known::Rge(_) => about.model.write_str(info.model),
        _ => write!(about.model, "{card}"),
    };
    let article = match card {
        Known::Realtek(_) | Known::Rge(_) => "a",
        _ => card.article(),
    };
    let _ = write!(about.what, "{article} {} network card", about.model);
    let kind = if card.msix() { "MSI-X" } else { "MSI" };
    let _ = match (&lanes, interrupt) {
        (Some(lanes), _) => write!(about.how, "MSI-X, {} receive queues", lanes.count()),
        (None, Some(vector)) => write!(about.how, "{kind} vector {vector:#x}"),
        (None, None) => about.how.write_str("polled"),
    };
    let card = Card::Nic { nic, vector: interrupt, woken: false, lanes };
    attach(&function.address(), index, card, jack, &about)
}

/// An MSI-X interrupt for `function`, the card numbered `index`, with
/// every entry of its table given the same message: whichever vector the
/// card raises comes to its thread.
fn msix_all(function: &Function, index: usize) -> Option<u32> {
    let msix = MsiX::find(function)?;
    let (bar, offset) = msix.table_location();
    let Some(Bar::Memory { address, .. }) = function.bar(bar) else { return None };
    let table = <Arch as Devices>::map_device(address + offset, msix.table_len())?;
    let (vector, message) =
        <Arch as Devices>::allocate_interrupt(function.address(), on_interrupt, index)?;
    msix.enable_masked(function);
    for entry in 0..msix.entries() {
        msix.set_entry(&table, entry, message);
    }
    msix.unmask_all(function);
    Some(vector)
}

/// `nic` on the heap, as a [`Card::Nic`] holds it; dropped, which stops
/// it, if memory runs out.
fn boxed(nic: impl Nic + 'static) -> Option<Box<dyn Nic, Kmalloc>> {
    Box::try_new_in(nic, kmalloc()).ok().map(|nic| nic as Box<dyn Nic, Kmalloc>)
}

/// What the log says of a card once it is set up, and its interface's
/// [`Hardware`] keeps.
struct About {
    /// Its driver's name.
    driver: &'static str,
    /// Its maker and model: "virtio", "Intel 82574L".
    model: TextBuf<40>,
    /// What it is: "a virtio network card", "an Intel 82574L network
    /// card".
    what: TextBuf<48>,
    mac: [u8; 6],
    receive_slots: u16,
    transmit_slots: u16,
    /// How it interrupts: "MSI-X vector 0x31", "polled".
    how: TextBuf<24>,
}

impl About {
    fn new(driver: &'static str, mac: [u8; 6], receive_slots: u16, transmit_slots: u16) -> About {
        let (model, what, how) = (TextBuf::new(), TextBuf::new(), TextBuf::new());
        About { driver, model, what, mac, receive_slots, transmit_slots, how }
    }
}

/// Gives the card `card`, numbered `index`, an interface and its thread;
/// `place` says where it is: its PCI address; `jack` is its jack, if its
/// driver has one.
fn attach(
    place: &dyn fmt::Display,
    index: usize,
    card: Card,
    jack: Option<jack::Jack>,
    about: &About,
) -> Result<(), Failure> {
    let interface = add_interface(index, card)?;
    if let Some(jack) = jack {
        let _ = interface.jack.set(jack);
    }
    // Before its thread starts, which tells its card from then on.
    let filters = interface.set_receive(Receive::Own).is_ok();
    interface.filters.store(filters, Ordering::Relaxed);
    let mut bus = TextBuf::new();
    let _ = write!(bus, "{place}");
    let _ = interface.hardware.set(Hardware {
        driver: about.driver,
        model: about.model.clone(),
        bus,
        receive_slots: about.receive_slots,
        transmit_slots: about.transmit_slots,
        interrupt: about.how.clone(),
    });
    let name = &interface.name;
    let flags = FLAGS.get().copied().unwrap_or((None, None));
    let mac = about.mac;
    info!(
        "Net: {name} is {} at {}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, \
         {} receive and {} transmit slots, {}",
        about.what,
        place,
        mac[0],
        mac[1],
        mac[2],
        mac[3],
        mac[4],
        mac[5],
        about.receive_slots,
        about.transmit_slots,
        about.how,
    );
    let address = interface.stack.lock().ipv4();
    if let Some(address) = address {
        match flags.1 {
            Some(gateway) if index == 0 => {
                info!("Net: {name} has the address {address}, through the router {gateway}");
            }
            _ => info!("Net: {name} has the address {address}"),
        }
        addresses_changed();
    }
    run_thread(interface).map_err(Failure::Other)?;
    if let Card::Nic { lanes: Some(lanes), .. } = interface.stack.lock().link() {
        lanes.start(interface);
    }
    Ok(())
}

/// Gives the card `card`, numbered `index`, its interface, `netN`, with
/// the first card's address from the flags.
fn add_interface(index: usize, card: Card) -> Result<&'static Interface, Failure> {
    let mut name = TextBuf::<16>::new();
    let _ = write!(name, "net{index}");
    let flags = FLAGS.get().copied().unwrap_or((None, None));
    let first = if index == 0 { flags } else { (None, None) };
    let interface = build(name, index, card, first, SEGMENT_MTU)?;
    if INTERFACES[index].set(interface).is_err() {
        return Err(Failure::Other("its slot is taken"));
    }
    COUNT.fetch_max(index + 1, Ordering::AcqRel);
    let interface = INTERFACES[index].get().ok_or(Failure::Other("its slot is empty"))?;
    links::add_card_mtu(interface);
    lldp::add_card(interface);
    Ok(interface)
}

/// An interface named `name` in place `index` among the cards, of `card`,
/// with `address` and `gateway` if given, and the hooks its frames pass
/// through, sending packets of at most `mtu` bytes.
#[inline(always)]
fn build(
    name: TextBuf<16>,
    index: usize,
    card: Card,
    (address, gateway): (Option<Ipv4Cidr>, Option<Ipv4Address>),
    mtu: usize,
) -> Result<Interface, Failure> {
    let (slots, sockets) = slots(SOCKETS).ok_or("out of memory")?;
    let ahead = match card.longest_ahead() {
        0 => &mut [],
        len => forever(len).ok_or("out of memory")?,
    };
    let memory = Memory {
        receive: forever(LARGE).ok_or("out of memory")?,
        ahead,
        transmit: forever(LARGE).ok_or("out of memory")?,
        frame: forever(TAGGED_FRAME).ok_or("out of memory")?,
        mtu,
        sockets,
    };
    let mut stack = new_stack(card, memory).ok_or("out of memory")?;
    if let Some(address) = address {
        stack.set_ipv4(address, gateway);
    }
    stack.set_hooks(Some(links::hooks(index + 1)));
    stack.set_reporter(Some(Reporter { number: index + 1, hear: errors::hear }));
    stack.set_tap(Some(capture::tap(index + 1)));
    interface(name, index + 1, stack, slots, false, None).ok_or(Failure::Other("out of memory"))
}

/// Gives a bridge, bond or VLAN named `name`, with the MAC address `mac`, its
/// interface: the one it had if it was taken away, else one in the first
/// free place among the cards (ADR 0333).
fn add_virtual(name: &TextBuf<16>, mac: [u8; 6]) -> Result<&'static Interface, Failure> {
    add_link(name, Made::Virtual(mac))
}

/// Gives a tunnel named `name` its interface, likewise, sending packets of
/// at most its MTU (ADR 0339).
fn add_tunnel(name: &TextBuf<16>) -> Result<&'static Interface, Failure> {
    add_link(name, Made::Tunnel)
}

/// What [`add_link`] makes.
#[derive(Clone, Copy)]
enum Made {
    /// A bridge, bond or VLAN, with this MAC address.
    Virtual([u8; 6]),
    Tunnel,
}

/// The interface of a link of the kind of `made`, named `name`, that was
/// taken away, made that link again, with nothing left of what it was: so
/// that a link that comes back, as when a change to the network that was
/// tried is undone, always finds a place. The sockets that are on its stack
/// stay there, as those of an interface that loses its addresses do.
fn revive(name: &TextBuf<16>, made: Made) -> Option<&'static Interface> {
    let is_tunnel = matches!(made, Made::Tunnel);
    let interface = INTERFACES.iter().filter_map(Once::get).find(|interface| {
        interface.gone()
            && interface.name.as_str() == name.as_str()
            && matches!(interface.stack.lock().link(), Card::Tunnel(_)) == is_tunnel
    })?;
    interface.stack.lock().renew(sched::now_ns());
    if let Made::Virtual(mac) = made {
        links::readdress(interface, mac);
    }
    interface.made.fetch_add(1, Ordering::Relaxed);
    interface.gone.store(false, Ordering::Release);
    Some(interface)
}

/// Gives the link `made` an interface named `name`: the one a link of that
/// name and kind had that was taken away, or a new one in the first free
/// place among the cards. One function for each kind, not inlined, so
/// that the interface it builds is in one frame (ADR 0058).
#[inline(never)]
fn add_link(name: &TextBuf<16>, made: Made) -> Result<&'static Interface, Failure> {
    if let Some(interface) = revive(name, made) {
        return Ok(interface);
    }
    let first = COUNT.load(Ordering::Acquire);
    for (index, slot) in INTERFACES.iter().enumerate().skip(first) {
        if slot.get().is_some() {
            continue;
        }
        let number = index + 1;
        let (card, mtu) = match made {
            Made::Virtual(mac) => (Card::Virtual(links::Virtual { number, mac }), SEGMENT_MTU),
            Made::Tunnel => (Card::Tunnel(tunnel::Tunnel { number }), tunnel::MTU),
        };
        let interface = build(name.clone(), index, card, (None, None), mtu)?;
        if slot.set(interface).is_ok() {
            COUNT.fetch_max(number, Ordering::AcqRel);
            return slot.get().ok_or(Failure::Other("its slot is empty"));
        }
    }
    Err(Failure::Other("no room for another interface"))
}

/// The machine's interface named `name`, if it has one.
pub fn by_name(name: &str) -> Option<&'static Interface> {
    interfaces().find(|interface| interface.name.as_str() == name)
}

/// The machine's interface numbered `number`, if it is still there.
pub fn by_number(number: usize) -> Option<&'static Interface> {
    numbered(number).filter(|interface| !interface.gone())
}

/// The interface numbered `number`: `lo`, or a card's.
fn numbered(number: usize) -> Option<&'static Interface> {
    match number {
        0 => LO.get(),
        n if n > INTERFACES.len() => None,
        // A number a program gave (`by_index`), which the processor guesses
        // in range, while the check is still to be done, is card 0
        // meanwhile (Spectre v1, ADR 0790).
        n => INTERFACES[nospec::index(n - 1, INTERFACES.len())].get(),
    }
}

/// An interface's thread: polls its stack whenever there may be work;
/// the sockets a poll changes wake their own waiters. While the interface
/// is taken away it waits for it to be made again; it ends when the card
/// fails.
fn run(number: usize) {
    let Some(interface) = numbered(number) else { return };
    while serve(interface, true) {
        while interface.gone() {
            sched::block("net");
        }
    }
}

/// Polls `interface`'s stack whenever there may be work, until it is taken
/// away: one of the `machine`'s, or a LAN port's (ADR 0944), whose
/// addresses are no one else's to know and whose link has no card. False
/// if it ended because the card failed.
fn serve(interface: &Interface, machine: bool) -> bool {
    if interface.gone() {
        return true;
    }
    // A card is looked at this often even when nothing is due, in case
    // it has no interrupt; the loopback interface is polled by whoever
    // sends on it, and its thread only wakes for its timers, as a LAN
    // port's wakes for its timers and its frames.
    let mut idle = (machine && !interface.is_loopback()).then_some(IDLE_NS);
    // A card without an interrupt is looked at sooner while frames move
    // through it: the packets counted so far.
    let polled = idle.is_some() && !interface.stack.lock().link().interrupts();
    let mut moved = 0;
    loop {
        if machine {
            crate::sleep::devices::stay("net");
            set_filters(interface);
            links::tend(interface.number);
            lldp::say(interface);
            interface.light();
            interface.tend_cage();
        }
        let (wake_at, moved) = {
            let mut stack = interface.stack.lock();
            let now = sched::now_ns();
            if stack.poll(now) {
                interface.refill(&mut stack, now);
            }
            let counted = stack.counters();
            let packets = counted.received_packets + counted.sent_packets;
            let quiet = packets == moved;
            moved = packets;
            // A card that stopped moves nothing, so it is asked whether
            // it failed only then: asking can cost a register read, a
            // trip to the hypervisor in a virtual machine.
            if quiet && stack.link().failed() {
                error!("Net: {}: the card stopped with an error", interface.name);
                return false;
            }
            if polled {
                idle = Some(if quiet { IDLE_NS } else { BUSY_NS });
            }
            let orphans = interface.reap(&mut stack, now);
            let now = sched::now_ns();
            let delay = [stack.poll_delay(now), idle].into_iter().flatten().min();
            let more = stack.link().waits().then_some(now);
            let delay = delay.map(|delay| now.saturating_add(delay));
            let wake_at = [delay, orphans, more].into_iter().flatten().min();
            // Under the stack's lock, so that a poller that sets a sooner
            // timer after this sees when the thread means to wake.
            interface.wake_at.store(wake_at.unwrap_or(u64::MAX), Ordering::Relaxed);
            while let Some(event) = stack.take_ipv6_event() {
                log_ipv6(interface, event);
            }
            (wake_at, stack.take_moved())
        };
        links::wake_given();
        tunnel::wake_given();
        capture::wake_seen();
        firewall::log_dropped();
        if interface.gone() {
            return true;
        }
        // The addresses it made for itself are `lo`'s too, taken without
        // its stack's lock.
        if moved && machine {
            addresses_changed();
        }
        // A poll's changes to sockets woke their waiters themselves.
        if moved && machine {
            self::changed();
        }
        match wake_at {
            Some(at) if at <= sched::now_ns() => sched::yield_now(),
            Some(at) => sched::block_until(at, "net"),
            None => sched::block("net"),
        }
    }
}

/// Tells `interface`'s card which frames to take besides its own
/// address's, if that changed (ADR 0944): its LAN ports' MAC addresses, or
/// every frame as a bridge's port. With no lock of the links held.
fn set_filters(interface: &Interface) {
    let Some(wanted) = links::filters_due(interface.number) else { return };
    let result = interface.set_receive(match &wanted {
        links::Wanted::Own => Receive::Own,
        links::Wanted::Extra(macs) => Receive::Extra(macs),
        links::Wanted::All => Receive::All,
    });
    links::log_filter(interface.name.as_str(), &wanted, result);
}

/// What an IPv6 address of `kind` is called in the log.
fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::LinkLocal => "link-local",
        Kind::Stable => "stable",
        Kind::Temporary => "temporary",
        Kind::Static => "given",
    }
}

/// Logs `event`, which happened to `interface`'s IPv6.
fn log_ipv6(interface: &Interface, event: Event) {
    let name = &interface.name;
    match event {
        Event::Assigned(cidr, kind) => {
            info!("Net: {name} has the IPv6 address {cidr} ({})", kind_name(kind));
        }
        Event::Duplicate(address, kind) => warn!(
            "Net: {name} gave up the IPv6 address {address} ({}): another machine on its network has it",
            kind_name(kind)
        ),
        Event::Expired(address, kind) => {
            info!("Net: {name}'s IPv6 address {address} ({}) expired", kind_name(kind));
        }
        Event::Router(router) => info!("Net: {name} has the IPv6 router {router}"),
        Event::RouterGone(router) => info!("Net: {name}'s IPv6 router {router} went"),
    }
}

/// The first interface, if a card was found.
fn first() -> Option<&'static Interface> {
    INTERFACES[0].get()
}

/// How many echo requests `selftest=net` sends.
const PINGS: u16 = 4;
/// How long it waits for each reply.
const PING_WAIT_NS: u64 = 2_000_000_000;

/// `selftest=net`: pings the router from the first interface, giving it
/// QEMU's user-network address and router first if it has no address.
pub fn selftest() {
    match ping_router() {
        Ok(fastest) => info!(
            "selftest net: passed; the router answered {PINGS} pings, the fastest in {}.{:03} ms",
            fastest / 1_000_000,
            fastest / 1_000 % 1_000
        ),
        Err(why) => error!("selftest net: failed; {why}"),
    }
}

/// Pings the router with a pinger lent memory for the test, and takes
/// the memory back after: the test fails if it does not come back.
fn ping_router() -> Result<u64, &'static str> {
    let interface = first().ok_or("there is no network card")?;
    let (address, gateway) = match FLAGS.get().copied().unwrap_or((None, None)) {
        (Some(address), Some(gateway)) => (address, gateway),
        _ => (Ipv4Cidr::new(Ipv4Address::new(10, 0, 2, 15), 24), Ipv4Address::new(10, 0, 2, 2)),
    };
    let (leases, memory) = PingLeases::lend().ok_or("out of memory")?;
    let made = {
        let mut stack = interface.stack.lock();
        if stack.ipv4().is_none() {
            stack.set_ipv4(address, Some(gateway));
            info!(
                "Net: {} has the address {address}, through the router {gateway}",
                interface.name
            );
        }
        Pinger::new(&mut stack, memory, 0x5254)
    };
    addresses_changed();
    let (result, back) = match made {
        Ok(pinger) => {
            let result = pings(interface, &pinger, gateway);
            match pinger.close(&mut interface.stack.lock()) {
                Ok(memory) => (result, PingPlaces::of(memory)),
                Err(_) => return Err("the pinger's socket was not where it was made"),
            }
        }
        Err(memory) => (Err("no socket slot is free"), PingPlaces::of(memory)),
    };
    if !leases.end(&back) {
        return Err("the pinger's memory did not come back");
    }
    result
}

/// Sends PINGS echo requests to `gateway` with `pinger`, one at a time,
/// and returns the fastest reply's round trip, in nanoseconds.
fn pings(
    interface: &Interface,
    pinger: &Pinger,
    gateway: Ipv4Address,
) -> Result<u64, &'static str> {
    let mut fastest = u64::MAX;
    for seq in 1..=PINGS {
        let sent = sched::now_ns();
        pinger
            .send(&mut interface.stack.lock(), gateway, seq)
            .map_err(|_| "the echo request could not be queued")?;
        interface.kick();
        let deadline = sent.saturating_add(PING_WAIT_NS);
        let rtt = loop {
            if let Some((got, from)) = pinger.reply(&mut interface.stack.lock())
                && got == seq
                && from == gateway
            {
                break sched::now_ns().saturating_sub(sent);
            }
            if sched::now_ns() >= deadline {
                return Err("the router did not answer within 2 seconds");
            }
            sched::sleep_ns(1_000_000);
        };
        info!(
            "Net: {gateway} answered ping {seq} in {}.{:03} ms",
            rtt / 1_000_000,
            rtt / 1_000 % 1_000
        );
        fastest = fastest.min(rtt);
    }
    Ok(fastest)
}
