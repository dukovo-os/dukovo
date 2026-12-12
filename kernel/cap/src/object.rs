// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a capability designates: kernel objects and hardware resources.
//!
//! Nineteen kinds are kernel objects with an entry in the store's object
//! table, named by an [`ObjectId`]: memory, frames, DMA buffers, address
//! spaces, threads, processes, endpoints, notifications, resource domains
//! (Phase 4: a CPU weight and a memory limit that threads and their memory
//! are charged to, after Linux's cgroups), and from Phase 5 the kernel's
//! random number generator, rings and the kernel log, files and
//! directories, from Phase 9 the machine's power, from Phase 11 its
//! platform controls (ADR 0208), from Phase 13 the authority to give
//! names (ADR 0214), and from Phase 12 the clock, the time of day and the
//! real-time clock (ADR 0194), and the cards the kernel leaves for driver
//! programs (ADR 0198). Four kinds are
//! ranges, named by the range itself: three of hardware resources,
//! interrupt lines, I/O ports and device registers (MMIO), and from
//! Phase 12 the network's ports, which programs connect and listen
//! through (ADR 0183). The kernel creates the first capability to each;
//! every other capability is derived from one.

use core::fmt;

use crate::rights::Rights;

/// The kind of object a capability designates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ObjectKind {
    /// Physical memory not yet given a use, from which frames, DMA buffers
    /// and smaller memory objects are made (retyped).
    Memory = 0,
    /// A block of 2^order pages of RAM that can be mapped.
    Frame = 1,
    /// A virtual address space (page tables).
    AddressSpace = 2,
    /// A thread.
    Thread = 3,
    /// A process: an address space, a capability space and its threads.
    Process = 4,
    /// An IPC endpoint.
    Endpoint = 5,
    /// An asynchronous notification word.
    Notification = 6,
    /// A range of interrupt lines.
    Irq = 7,
    /// A range of x86 I/O ports.
    IoPorts = 8,
    /// A range of device registers, in pages of physical address space.
    Mmio = 9,
    /// Memory a device reads or writes directly.
    Dma = 10,
    /// A resource domain: the CPU weight and memory limit its threads
    /// share, and its class for the out-of-memory policy.
    ResourceDomain = 11,
    /// The kernel's random number generator, which every program gets.
    Random = 12,
    /// A submission and completion ring shared with a program.
    Ring = 13,
    /// The kernel log, for debugging output.
    KernelLog = 14,
    /// A file of the VFS.
    File = 15,
    /// A directory of the VFS: what paths are resolved beneath.
    Directory = 16,
    /// The machine's power: turning it off, restarting it or halting it.
    Power = 17,
    /// A range of the network's ports: connecting out through them, and
    /// listening on those in the range.
    Network = 18,
    /// The machine's platform controls, which its embedded controller
    /// keeps: its fans, their curves, its LEDs and its ARGB header.
    Platform = 19,
    /// The authority to give processes and directories names (ADR 0214).
    Names = 20,
    /// The time of day, to set and slew, and the real-time clock (ADR
    /// 0194).
    Clock = 21,
    /// A PCI card the kernel left for a driver program, or the root of
    /// all of them (ADR 0198).
    Device = 22,
    /// The firewall's rules (ADR 0334).
    Firewall = 23,
    /// The kernel's settings (ADR 0476).
    KernelSettings = 24,
    /// An event queue, which watches many descriptors at once (ADR 0353).
    EventQueue = 25,
    /// A Linux call forwarded to the program that answers it, which
    /// reaches the calling process until the call has its answer (ADR
    /// 0618).
    LinuxCall = 26,
    /// What lets a launcher give a process memory.jit (ADR 0624).
    Jit = 27,
    /// A number space: the numbers of the processes in it, as Linux's PID
    /// namespaces give them (ADR 0631).
    NumberSpace = 28,
    /// A user map: the ids a container shows, every one of them its
    /// maker's user (ADR 0632).
    UserMap = 29,
    /// A host name: the name and domain a container's programs see, as
    /// Linux's UTS namespaces give them (ADR 0634).
    HostName = 30,
    /// A network space: the loopback, the ports, the place on a segment
    /// and the published ports of a container's network, as Linux's
    /// network namespaces give them (ADR 0638).
    NetworkSpace = 31,
}

/// One more than the highest kind's number: the size of a table with an
/// entry for each kind, at its [`ObjectKind::index`].
pub const KINDS: usize = 32;

impl ObjectKind {
    /// Every kind, in the order of their numbers.
    pub const ALL: [ObjectKind; KINDS] = [
        ObjectKind::Memory,
        ObjectKind::Frame,
        ObjectKind::AddressSpace,
        ObjectKind::Thread,
        ObjectKind::Process,
        ObjectKind::Endpoint,
        ObjectKind::Notification,
        ObjectKind::Irq,
        ObjectKind::IoPorts,
        ObjectKind::Mmio,
        ObjectKind::Dma,
        ObjectKind::ResourceDomain,
        ObjectKind::Random,
        ObjectKind::Ring,
        ObjectKind::KernelLog,
        ObjectKind::File,
        ObjectKind::Directory,
        ObjectKind::Power,
        ObjectKind::Network,
        ObjectKind::Platform,
        ObjectKind::Names,
        ObjectKind::Clock,
        ObjectKind::Device,
        ObjectKind::Firewall,
        ObjectKind::KernelSettings,
        ObjectKind::EventQueue,
        ObjectKind::LinuxCall,
        ObjectKind::Jit,
        ObjectKind::NumberSpace,
        ObjectKind::UserMap,
        ObjectKind::HostName,
        ObjectKind::NetworkSpace,
    ];

    /// The kind numbered `n`, if one is.
    pub const fn from_index(n: usize) -> Option<ObjectKind> {
        let mut at = 0;
        while at < ObjectKind::ALL.len() {
            if ObjectKind::ALL[at].index() == n {
                return Some(ObjectKind::ALL[at]);
            }
            at += 1;
        }
        None
    }

    /// The kind's number.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The rights that mean something for this kind. The capability the
    /// kernel creates for a new object holds all of them; no capability
    /// holds any other.
    pub const fn rights(self) -> Rights {
        let own = match self {
            ObjectKind::Memory => {
                Rights::READ.union(Rights::WRITE).union(Rights::EXECUTE).union(Rights::CONTROL)
            }
            ObjectKind::Frame => Rights::READ.union(Rights::WRITE).union(Rights::EXECUTE),
            ObjectKind::AddressSpace | ObjectKind::Thread => Rights::READ.union(Rights::CONTROL),
            // Writing divides a domain: makes domains and processes below
            // it, which a person may do in their own (ADR 0630); control
            // also changes its limits and stops it.
            ObjectKind::ResourceDomain => Rights::READ.union(Rights::WRITE).union(Rights::CONTROL),
            ObjectKind::Process => Rights::READ.union(Rights::CONTROL).union(Rights::SIGNAL),
            ObjectKind::Endpoint => Rights::SEND
                .union(Rights::RECEIVE)
                .union(Rights::GRANT)
                .union(Rights::SEAL)
                .union(Rights::UNSEAL),
            ObjectKind::Notification => Rights::SEND.union(Rights::RECEIVE),
            ObjectKind::Irq => Rights::RECEIVE.union(Rights::CONTROL),
            ObjectKind::IoPorts | ObjectKind::Mmio | ObjectKind::Dma => {
                Rights::READ.union(Rights::WRITE)
            }
            ObjectKind::Random => Rights::READ,
            ObjectKind::Ring => Rights::CONTROL.union(Rights::SEND),
            ObjectKind::KernelLog => Rights::WRITE,
            ObjectKind::File => Rights::READ.union(Rights::WRITE).union(Rights::BYPASS),
            ObjectKind::Directory => {
                Rights::READ.union(Rights::WRITE).union(Rights::CONTROL).union(Rights::BYPASS)
            }
            ObjectKind::Power | ObjectKind::Names => Rights::CONTROL,
            // Sending is connecting out, to any port; receiving is taking
            // what comes to the ports in the range; control sets the
            // interfaces up.
            // Inbound lets what other machines start reach the sockets
            // that listen on them (ADR 0334); local reaches the networks
            // the machine is on, which sending alone does not (ADR 0337).
            ObjectKind::Network => Rights::SEND
                .union(Rights::RECEIVE)
                .union(Rights::CONTROL)
                .union(Rights::INBOUND)
                .union(Rights::LOCAL),
            // Reading asks what the controls are set to; control changes
            // them.
            ObjectKind::Platform => Rights::READ.union(Rights::CONTROL),
            // Reading asks the time and the real-time clock's; control
            // sets, slews and writes them.
            ObjectKind::Clock => Rights::READ.union(Rights::CONTROL),
            // Reading asks what the cards are; control opens one, maps its
            // registers and memory and attaches it.
            ObjectKind::Device => Rights::READ.union(Rights::CONTROL),
            // Reading asks what the rules are and what listens; control
            // gives the rules.
            ObjectKind::Firewall => Rights::READ.union(Rights::CONTROL),
            // Reading lists the settings; control changes them.
            ObjectKind::KernelSettings => Rights::READ.union(Rights::CONTROL),
            // Reading waits for events; writing changes the watches.
            ObjectKind::EventQueue => Rights::READ.union(Rights::WRITE),
            // Reading and writing reach the calling process's memory;
            // control its descriptors. Its one capability is made without
            // the copy and transfer rights, so it never leaves its holder.
            ObjectKind::LinuxCall => Rights::READ.union(Rights::WRITE).union(Rights::CONTROL),
            // Control gives a process memory.jit.
            ObjectKind::Jit => Rights::CONTROL,
            // Read gives a space's numbers; write puts a process in it
            // (radix-process(2)'s `join`); control restores processes and
            // files into it at the numbers their records name. Only the
            // capability `make_number_space` gives its maker holds
            // control: `namespace_of` gives read and write alone.
            ObjectKind::NumberSpace => Rights::READ.union(Rights::WRITE).union(Rights::CONTROL),
            // Reading asks its ranges; writing gives it to a directory or
            // a process.
            ObjectKind::UserMap => Rights::READ.union(Rights::WRITE),
            // Reading gives the names; writing changes them.
            ObjectKind::HostName => Rights::READ.union(Rights::WRITE),
            // Sending and receiving make its sockets; reading asks what it
            // is; control joins it to a segment, publishes its ports and
            // sets its links, addresses and settings.
            ObjectKind::NetworkSpace => {
                Rights::SEND.union(Rights::RECEIVE).union(Rights::CONTROL).union(Rights::READ)
            }
        };
        own.union(Rights::COPY).union(Rights::TRANSFER)
    }

    /// Whether capabilities to this kind can carry a badge: endpoints, whose
    /// receiver sees the sender's badge, and notifications, which add the
    /// signaller's badge to their word.
    pub const fn badged(self) -> bool {
        matches!(self, ObjectKind::Endpoint | ObjectKind::Notification)
    }

    /// Whether this kind is a range, of hardware resources or of ports,
    /// rather than a kernel object.
    pub const fn is_range(self) -> bool {
        matches!(
            self,
            ObjectKind::Irq | ObjectKind::IoPorts | ObjectKind::Mmio | ObjectKind::Network
        )
    }

    /// Whether memory can be retyped into this kind.
    pub const fn from_memory(self) -> bool {
        matches!(self, ObjectKind::Memory | ObjectKind::Frame | ObjectKind::Dma)
    }

    /// The largest range of this kind, if it is a range kind: 256
    /// interrupt lines, 65,536 I/O ports, 2^40 pages (the 52-bit physical
    /// address space), and 65,536 network ports.
    pub const fn range_limit(self) -> Option<u64> {
        match self {
            ObjectKind::Irq => Some(256),
            ObjectKind::IoPorts | ObjectKind::Network => Some(1 << 16),
            ObjectKind::Mmio => Some(1 << 40),
            _ => None,
        }
    }

    /// Lower-case name for reports.
    pub const fn name(self) -> &'static str {
        match self {
            ObjectKind::Memory => "memory",
            ObjectKind::Frame => "frame",
            ObjectKind::AddressSpace => "address space",
            ObjectKind::Thread => "thread",
            ObjectKind::Process => "process",
            ObjectKind::Endpoint => "endpoint",
            ObjectKind::Notification => "notification",
            ObjectKind::Irq => "IRQ",
            ObjectKind::IoPorts => "I/O ports",
            ObjectKind::Mmio => "MMIO",
            ObjectKind::Dma => "DMA",
            ObjectKind::ResourceDomain => "domain",
            ObjectKind::Random => "random",
            ObjectKind::Ring => "ring",
            ObjectKind::KernelLog => "kernel log",
            ObjectKind::File => "file",
            ObjectKind::Directory => "directory",
            ObjectKind::Power => "power",
            ObjectKind::Network => "network",
            ObjectKind::Platform => "platform",
            ObjectKind::Names => "names",
            ObjectKind::Clock => "clock",
            ObjectKind::Device => "device",
            ObjectKind::Firewall => "firewall",
            ObjectKind::KernelSettings => "kernel settings",
            ObjectKind::EventQueue => "event queue",
            ObjectKind::LinuxCall => "Linux call",
            ObjectKind::Jit => "jit",
            ObjectKind::NumberSpace => "number space",
            ObjectKind::UserMap => "user map",
            ObjectKind::HostName => "host name",
            ObjectKind::NetworkSpace => "network space",
        }
    }
}

impl fmt::Display for ObjectKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The name of a kernel object: its entry in the object table and that
/// entry's generation, so a name stays wrong once the object is gone and
/// the entry is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjectId {
    /// Index in the object table.
    pub index: u32,
    /// Generation of the entry when the object was made.
    pub generation: u32,
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}.{}", self.index, self.generation)
    }
}

/// What a capability designates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// A kernel object.
    Object(ObjectId),
    /// `len` resources from `base`: interrupt lines, I/O ports or pages of
    /// device registers.
    Range {
        /// First line, port or page frame number.
        base: u64,
        /// How many, at least one.
        len: u64,
    },
}

/// An object kind and what of that kind a capability designates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Object {
    /// The kind.
    pub kind: ObjectKind,
    /// The kernel object or range.
    pub target: Target,
}

impl Object {
    /// Whether `self` designates `other` or part of it: the same kernel
    /// object, or a range of the same kind inside the other's.
    pub const fn within(&self, other: &Object) -> bool {
        if self.kind as u8 != other.kind as u8 {
            return false;
        }
        match (self.target, other.target) {
            (Target::Object(a), Target::Object(b)) => {
                a.index == b.index && a.generation == b.generation
            }
            (Target::Range { base, len }, Target::Range { base: outer, len: outer_len }) => {
                match (base.checked_add(len), outer.checked_add(outer_len)) {
                    (Some(end), Some(outer_end)) => base >= outer && end <= outer_end,
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

impl fmt::Display for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.target {
            Target::Object(id) => write!(f, "{} {id}", self.kind),
            Target::Range { base, len } => match self.kind {
                ObjectKind::IoPorts => write!(f, "I/O ports {base:#06x}-{:#06x}", base + len - 1),
                ObjectKind::Mmio => {
                    write!(f, "MMIO {:#x}-{:#x}", base << 12, ((base + len) << 12) - 1)
                }
                ObjectKind::Network => write!(f, "network ports {base}-{}", base + len - 1),
                _ => write!(f, "{} {base}-{}", self.kind, base + len - 1),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_numbered_in_order() {
        for pair in ObjectKind::ALL.windows(2) {
            assert!(pair[0].index() < pair[1].index(), "{} before {}", pair[0], pair[1]);
        }
        for kind in ObjectKind::ALL {
            assert!(kind.index() < KINDS);
            assert_eq!(ObjectKind::from_index(kind.index()), Some(kind));
        }
        let numbered = |n: usize| ObjectKind::ALL.iter().any(|kind| kind.index() == n);
        for n in (0..=KINDS).filter(|&n| !numbered(n)) {
            assert_eq!(ObjectKind::from_index(n), None);
        }
        assert_eq!(ObjectKind::from_index(KINDS), None);
    }

    #[test]
    fn every_kind_can_be_copied_and_transferred() {
        for kind in ObjectKind::ALL {
            assert!(kind.rights().contains(Rights::COPY | Rights::TRANSFER), "{kind}");
            assert_eq!(kind.is_range(), kind.range_limit().is_some());
        }
        assert!(!ObjectKind::Frame.rights().contains(Rights::CONTROL));
        assert!(ObjectKind::Process.rights().contains(Rights::SIGNAL));
        let network = Rights::SEND | Rights::RECEIVE | Rights::CONTROL;
        assert!(ObjectKind::Network.rights().contains(network));
        assert!(!ObjectKind::Network.rights().contains(Rights::WRITE));
        assert!(ObjectKind::Platform.rights().contains(Rights::READ | Rights::CONTROL));
        assert!(!ObjectKind::Platform.rights().contains(Rights::WRITE));
    }

    #[test]
    fn ranges_nest() {
        let ports =
            |base, len| Object { kind: ObjectKind::IoPorts, target: Target::Range { base, len } };
        assert!(ports(0x60, 5).within(&ports(0, 0x100)));
        assert!(ports(0, 0x100).within(&ports(0, 0x100)));
        assert!(!ports(0xff, 2).within(&ports(0, 0x100)));
        assert!(!ports(u64::MAX, 2).within(&ports(0, u64::MAX)));
        let irq = Object { kind: ObjectKind::Irq, target: Target::Range { base: 0x60, len: 5 } };
        assert!(!irq.within(&ports(0, 0x100)));
        assert_eq!(ports(0x60, 5).to_string(), "I/O ports 0x0060-0x0064");
        let network =
            Object { kind: ObjectKind::Network, target: Target::Range { base: 80, len: 1 } };
        assert!(!network.within(&ports(0, 0x100)));
        assert_eq!(network.to_string(), "network ports 80-80");
        assert_eq!(ObjectKind::Network.range_limit(), Some(65_536));
    }
}
