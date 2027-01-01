// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The vector registers, lent to kernel code for a moment (ADR 0974).
//!
//! The kernel is compiled to use none of them, and between its threads'
//! switches they hold some program's values. Code that needs them, so far
//! [`crate::aes`], runs inside [`lend`]: the architecture first puts away
//! what they hold, keeps the thread on its CPU, and gives the registers
//! back afterwards. [`Vectors`] is the proof of being inside, which every
//! function that writes the registers asks for, so that a driver or a
//! filesystem, which cannot make one, cannot forget.

use core::marker::PhantomData;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Proof that the vector registers are lent to the code that holds it.
/// It is neither sent to another thread nor kept after [`lend`].
#[derive(Debug)]
pub struct Vectors(PhantomData<*mut ()>);

impl Vectors {
    /// The proof, for an architecture's [`Lender`].
    ///
    /// # Safety
    ///
    /// Until the value is gone, the vector registers of the CPU that runs
    /// the caller must be free to be written: their values put away or
    /// worth nothing, and the thread kept from moving to another CPU and
    /// from being switched away from.
    #[allow(unsafe_code)]
    pub unsafe fn lent() -> Vectors {
        Vectors(PhantomData)
    }
}

/// Lends the registers to the work it is given: runs it once, then gives
/// them back.
pub type Lender = fn(work: &mut dyn FnMut(&Vectors));

/// The architecture's [`Lender`], or null while there is none.
static LENDER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Sets the architecture's way to lend the registers: once, as it starts.
pub fn set_lender(lender: Lender) {
    LENDER.store(lender as *mut (), Ordering::Release);
}

/// Runs `work` with the vector registers lent to it, and returns whether
/// it ran: it does not on an architecture that lends none.
///
/// The thread stays on its CPU and no other thread runs there until `work`
/// returns, so it does no more at a time than takes some twenty
/// microseconds, it does not sleep, and it does not lend them again.
pub fn lend(work: &mut dyn FnMut(&Vectors)) -> bool {
    match lender() {
        Some(lender) => {
            lender(work);
            true
        }
        None => false,
    }
}

#[allow(unsafe_code)]
fn lender() -> Option<Lender> {
    let lender = LENDER.load(Ordering::Acquire);
    if lender.is_null() {
        return host();
    }
    // SAFETY: only `set_lender` stores here, and only a `Lender`, which is
    // a function pointer, as wide as this one.
    Some(unsafe { core::mem::transmute::<*mut (), Lender>(lender) })
}

/// On the host, whose threads' registers its own kernel looks after, they
/// are always lent: the compiler takes them as overwritten where the
/// assembly says so.
#[cfg(any(test, feature = "fake"))]
fn host() -> Option<Lender> {
    #[allow(unsafe_code)]
    // SAFETY: each host thread has vector registers of its own, and the
    // assembly of this crate names those it writes.
    Some(|work| work(&unsafe { Vectors::lent() }))
}

#[cfg(not(any(test, feature = "fake")))]
fn host() -> Option<Lender> {
    None
}
