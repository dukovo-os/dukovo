// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's ports (ADR 0183): which TCP and UDP ports its sockets
//! hold. The tables and the rules for taking a port are `radix_net::ports`,
//! which the host tests run; the machine's own tables are [`MACHINE`], and a
//! network space's are its own (ADR 0638).

use core::ops::Deref;

use alloc::sync::Arc;
use radix_abi::network::EPHEMERAL_FIRST;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::ports::SharedPorts;
pub use radix_net::ports::{Protocol, Reuse, Tables, Versions};

/// The machine's tables, in which the sockets of programs that are in no
/// network space take their ports.
pub static MACHINE: Tables = Tables::empty();

/// Whose tables a port is taken in: the machine's, or a network space's,
/// which a held port keeps alive. A space's are kept apart from the space:
/// a connection left to end on a stack (`net::Orphan`) holds its port, and
/// were that to keep the space, the space could go when the stack's thread
/// lets the connection go with the stack's lock held, a lock the space's
/// going takes when the stack is the space's own `lo`.
#[derive(Clone)]
pub enum TablesRef {
    /// [`MACHINE`].
    Machine(&'static Tables),
    /// A network space's own.
    Space(Arc<Tables, Kmalloc>),
}

impl TablesRef {
    /// The machine's.
    pub fn machine() -> TablesRef {
        TablesRef::Machine(&MACHINE)
    }
}

impl Deref for TablesRef {
    type Target = Tables;

    fn deref(&self) -> &Tables {
        match self {
            TablesRef::Machine(tables) => tables,
            TablesRef::Space(tables) => tables,
        }
    }
}

/// A port a socket holds, in the machine's tables or a network space's,
/// until it is dropped.
pub type Held = radix_net::ports::Held<TablesRef>;

/// Tables in which no port is held, made on the heap: they are 48 KiB,
/// which no frame holds (ADR 0058). `None` if there is no memory.
#[allow(unsafe_code)]
pub fn new_tables() -> Option<Arc<Tables, Kmalloc>> {
    let mut zeroed = Arc::<Tables, Kmalloc>::try_new_zeroed_in(HEAP.with(Flags::MAY_SLEEP)).ok()?;
    let place = Arc::get_mut(&mut zeroed)?.as_mut_ptr();
    // SAFETY: `place` is the zeroed memory of the tables, which nothing
    // else reaches yet; the field is written in place and none is read.
    unsafe { (&raw mut (*place).shared).write(SharedPorts::new()) };
    // SAFETY: the holders of shared ports are written above, and the rest
    // are atomic numbers and no more, for which every bit set to zero is a
    // value: no port held, no cursor placed, and a range that the next
    // call sets.
    let tables = unsafe { zeroed.assume_init() };
    let set = tables.set_range(EPHEMERAL_FIRST as u16, u16::MAX);
    debug_assert!(set);
    Some(tables)
}
