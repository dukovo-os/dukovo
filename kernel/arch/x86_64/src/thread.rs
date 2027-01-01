// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Thread contexts and the context switch.
//!
//! A context is a stack and a *context block*: one page holding the saved
//! stack pointer, an `on_cpu` word, and the extended-state save area
//! (`fpu.rs`). A new thread's stack and block are one area from the
//! mapping window: an unmapped guard page, the stack, and the block on top,
//! so an overflow faults on the guard instead of running into memory
//! another thread uses.
//!
//! A context may have a program's address space attached (Phase 5): the
//! switch then loads that space and the program's thread pointer (FS
//! base), and otherwise the kernel's own tables, so a space is only ever
//! loaded while a context that holds it runs. It also points this CPU's
//! system call and interrupt stack at the incoming context's kernel stack.
//! FS base is written only when it changes on the CPU: a program's thread
//! that blocks while the CPU idles comes back to the base it left.
//!
//! Only a context with extended state of its own, a program's or one that
//! fills the vector registers itself (the FPU self-test), has its state
//! kept: the kernel never uses those registers, so a switch to a kernel
//! thread leaves them as they are. Such a context's state is saved each
//! time it leaves a CPU, and loaded as it comes back only if the CPU's
//! registers no longer hold it: if another such context's state was
//! loaded there since, or it last ran on another CPU. A program's thread
//! that blocks while its CPU idles, as a futex's waiter does, comes back
//! to registers that still hold its state, as Linux's does
//! (`fpregs_state_valid`). Registers only ever hold the state of the last
//! such context loaded on the CPU, which a kernel thread never reads, so
//! no program sees another's (unlike lazy switching, `fpu.rs`). Kernel code
//! that needs the registers borrows them ([`lend_vectors`]).
//!
//! The area of a context that goes is kept, zeroed and still mapped, for
//! the next new context of its size, up to [`SPARE_MOST`] of them, as Linux
//! keeps a couple of stacks per CPU: mapping an area takes a frame a page
//! and the mapping window's lock, and unmapping one flushes its pages from
//! every CPU's TLB, which interrupts each of them.
//!
//! The switch saves the callee-saved registers on the outgoing stack,
//! stores the stack pointer in the outgoing block, clears its `on_cpu`
//! word, then waits until it can set the incoming block's `on_cpu` word
//! from 0 to 1, loads that block's stack pointer and pops the incoming
//! thread's registers. Between letting go of the outgoing context and
//! taking the incoming one it touches no stack at all, so a thread that
//! another CPU picks up while this CPU is still switching away from it is
//! never run on two CPUs, and no two CPUs switching towards each other's
//! threads can wait for each other. The scheduler therefore need not hold
//! a lock across the switch (`docs/design/scheduler.md`).

use core::ops::Range;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use radix_hal::ExtendedError;
use radix_hw::vectors::Vectors;
use radix_sync::cpu::NoSwitch;
use radix_sync::{Once, SpinLock};

use crate::cpu::{self, msr};
use crate::fpu;
use crate::memory::PAGE;
use crate::paging;
use crate::percpu;
use crate::space::{AddressSpace, UserSpace};

/// Offsets in a context block.
const RSP: usize = 0;
const ON_CPU: usize = 8;
/// How the thread last came into the kernel from user mode
/// ([`UserEntry`]), and for a system call that is to return with every
/// register restored, whether it is and its RCX and R11 (`crate::user`).
const USER_ENTRY: usize = 16;
const FULL_RETURN: usize = 24;
const FULL_RCX: usize = 32;
const FULL_R11: usize = 40;
/// The CPU whose registers were last loaded with or saved from the
/// context's extended state, as its index plus one; 0 for none.
const FPU_HERE: usize = 48;
/// Whether the context's extended state is kept (1) or not (0): see the
/// module comment.
const EXTENDED: usize = 56;
const AREA: usize = 64;

/// Most areas of gone contexts kept for new ones.
pub const SPARE_MOST: usize = 8;

/// The kept areas: where each starts and its pages, or none.
static SPARES: SpinLock<[Option<(usize, usize)>; SPARE_MOST]> = SpinLock::new([None; SPARE_MOST]);

/// A kept area of `pages` pages, if there is one.
fn take_spare(pages: usize) -> Option<usize> {
    let mut spares = SPARES.lock();
    let spare = spares.iter_mut().find(|spare| spare.is_some_and(|(_, p)| p == pages))?;
    spare.take().map(|(area, _)| area)
}

/// Keeps the area of `pages` pages at `area`, which no context uses any
/// more, zeroing it first; false if there is no room for it.
fn keep_spare(area: usize, pages: usize) -> bool {
    if SPARES.lock().iter().all(Option::is_some) {
        return false;
    }
    // SAFETY: the area is mapped and writable (`map_area`), and its
    // context, the only user, is being dropped and not on any CPU.
    unsafe { core::ptr::write_bytes(area as *mut u8, 0, pages * PAGE as usize) };
    let mut spares = SPARES.lock();
    let Some(free) = spares.iter_mut().find(|spare| spare.is_none()) else { return false };
    *free = Some((area, pages));
    true
}

/// How a thread last came into the kernel from user mode, which says
/// where on its kernel stack its user registers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum UserEntry {
    /// Not since it was made: it has not been in user mode.
    None = 0,
    /// A system call: a `SyscallFrame` at the top of its stack.
    Syscall = 1,
    /// An interrupt or an exception: a `TrapFrame` at the top.
    Trap = 2,
}

/// A word of the running context's block.
#[inline]
fn current_word(offset: usize) -> &'static AtomicU64 {
    let block = percpu::running_context();
    assert!(block != 0, "no context runs on this CPU");
    // SAFETY: the block of the context running on this CPU is a mapped
    // page for as long as it runs, `offset` is one of the 8-aligned words
    // above, and those words are only ever accessed atomically, by the
    // context itself.
    unsafe { &*((block + offset) as *const AtomicU64) }
}

/// Word `offset` of context block `block`.
#[inline]
fn block_word(block: usize, offset: usize) -> &'static AtomicU64 {
    // SAFETY: as in `current_word`: `block` is a mapped context block,
    // whose context the caller runs or holds, and `offset` one of the
    // 8-aligned words above, only ever accessed atomically.
    unsafe { &*((block + offset) as *const AtomicU64) }
}

/// The running CPU's number in a context's [`FPU_HERE`] word.
#[inline]
fn fpu_here(cpu: &percpu::PerCpu) -> u64 {
    cpu.index() as u64 + 1
}

/// Notes that this CPU's registers hold the extended state of the context
/// in block `block`, which runs here or has just been saved from here.
#[inline]
fn hold_extended(cpu: &percpu::PerCpu, block: usize) {
    cpu.fpu_holder.store(block, Ordering::Relaxed);
    block_word(block, FPU_HERE).store(fpu_here(cpu), Ordering::Relaxed);
}

/// Loads the extended state of the context in block `block`, which is
/// about to run on this CPU, unless the registers still hold it.
#[inline]
fn load_extended(block: usize) {
    let cpu = percpu::current();
    if cpu.fpu_holder.load(Ordering::Relaxed) == block
        && block_word(block, FPU_HERE).load(Ordering::Relaxed) == fpu_here(cpu)
    {
        return;
    }
    // SAFETY: `block` is the running context's, whose area holds what
    // `save` wrote or `init_area` set up.
    unsafe { fpu::restore(block + AREA) };
    hold_extended(cpu, block);
}

/// Makes the running context keep extended state of its own from now on,
/// starting from its initial state: for a kernel thread about to fill the
/// vector registers (the FPU self-test).
pub fn claim_extended() {
    let were = cpu::disable_interrupts();
    let cpu = percpu::current();
    let block = cpu.context.load(Ordering::Relaxed);
    assert!(block != 0, "no context runs on this CPU");
    if block_word(block, EXTENDED).swap(1, Ordering::Relaxed) == 0 {
        // Loading the area, rather than taking the registers as they are,
        // also tells XSAVEOPT that what the area holds is what was loaded
        // from it: the last load here from the same address may have been
        // a context that went, whose block this one has now.
        // SAFETY: the running context's area, which `init_area` set up and
        // nothing has saved into, since the context kept no state.
        unsafe { fpu::restore(block + AREA) };
        hold_extended(cpu, block);
    }
    if were {
        cpu::enable_interrupts();
    }
}

/// Lends this CPU's vector registers to `work`
/// ([`radix_hw::vectors::Lender`], ADR 0974).
///
/// What they hold is put away first and brought back afterwards: the
/// running context's state, if it keeps any. Otherwise they hold that of
/// the last context that does, saved as it left the CPU: that context
/// loads it again when it comes back, and the registers go back to their
/// initial state, so that they hold nothing of `work`'s keys.
///
/// An interrupt that comes meanwhile finds them in use, and its handler
/// must not ask for them: interrupts do no work that needs them.
pub fn lend_vectors(work: &mut dyn FnMut(&Vectors)) {
    let _here = NoSwitch::begin();
    let cpu = percpu::current();
    assert!(!cpu.vectors_lent.swap(true, Ordering::Relaxed), "the vector registers lent twice");
    let block = cpu.context.load(Ordering::Relaxed);
    let extended = block != 0 && block_word(block, EXTENDED).load(Ordering::Relaxed) != 0;
    if extended {
        // SAFETY: the running context's own save area, set up by
        // `init_area`; only a switch away from it saves there otherwise,
        // and there is none until `_here` goes.
        unsafe { fpu::save(block + AREA) };
    } else {
        cpu.fpu_holder.store(0, Ordering::Relaxed);
    }
    // SAFETY: the registers' values are put away or belong to nobody, and
    // no other thread runs here nor does this one move until `_here` goes.
    // The firmware's runtime services, which use them too, put them away
    // themselves (`efi.rs`), and run in no interrupt.
    work(&unsafe { Vectors::lent() });
    if extended {
        // SAFETY: the area holds what `save` wrote above.
        unsafe { fpu::restore(block + AREA) };
    } else {
        fpu::load_initial();
    }
    cpu.vectors_lent.store(false, Ordering::Relaxed);
}

/// Records how the running context came in from user mode.
#[inline]
pub fn set_user_entry(entry: UserEntry) {
    current_word(USER_ENTRY).store(entry as u64, Ordering::Relaxed);
}

/// How the running context last came in from user mode.
pub fn user_entry() -> UserEntry {
    match current_word(USER_ENTRY).load(Ordering::Relaxed) {
        1 => UserEntry::Syscall,
        2 => UserEntry::Trap,
        _ => UserEntry::None,
    }
}

/// Asks that the running context's system call return with every
/// register restored, RCX and R11 among them.
pub fn request_full_return(rcx: u64, r11: u64) {
    current_word(FULL_RCX).store(rcx, Ordering::Relaxed);
    current_word(FULL_R11).store(r11, Ordering::Relaxed);
    current_word(FULL_RETURN).store(1, Ordering::Relaxed);
}

/// The RCX and R11 the running context's system call is to return with,
/// if it asked for a full return.
#[inline]
pub fn full_return() -> Option<(u64, u64)> {
    if current_word(FULL_RETURN).load(Ordering::Relaxed) == 0 {
        return None;
    }
    Some((
        current_word(FULL_RCX).load(Ordering::Relaxed),
        current_word(FULL_R11).load(Ordering::Relaxed),
    ))
}

/// Takes the running context's request for a full return: its RCX and
/// R11, if it made one. Every system call asks, so the usual answer, none,
/// takes one look.
#[inline]
pub fn take_full_return() -> Option<(u64, u64)> {
    let full = full_return()?;
    current_word(FULL_RETURN).store(0, Ordering::Relaxed);
    Some(full)
}

/// The running context's extended-state save area.
pub fn current_area() -> usize {
    percpu::running_context() + AREA
}

core::arch::global_asm!(
    crate::thunks::asm_begin!(),
    r#"
    .section .text
    .global radix_context_switch
radix_context_switch:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rdi], rsp
    /* Let go of the outgoing context: from here on, no stack. */
    mov dword ptr [rdi + 8], 0
2:
    xor eax, eax
    mov ecx, 1
    lock cmpxchg dword ptr [rsi + 8], ecx
    jz 3f
    pause
    jmp 2b
3:
    mov rsp, [rsi]
"#,
    crate::speculation::site!("site_rsb_fill_switch", crate::speculation::fill_rsb!()),
    r#"
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    radix_ret

    .global radix_thread_trampoline
radix_thread_trampoline:
    mov rdi, r12
    mov rsi, r13
    mov rdx, r14
    /* A zero return address ends backtraces here. */
    push 0
    xor ebp, ebp
    jmp radix_thread_start
    "#,
    crate::thunks::asm_end!(),
    site_rsb_fill_switch = const crate::speculation::Site::RsbFillSwitch as u8,
);

unsafe extern "C" {
    /// Saves the running context in block `from` and continues the one in
    /// block `to`; see the module comment.
    fn radix_context_switch(from: usize, to: usize);
    static radix_thread_trampoline: u8;
}

/// Where a new context starts, from the trampoline: loads its initial
/// extended state and runs its entry point.
// Only our trampoline calls this, passing the Rust function pointer `new`
// stored, so its calling convention never crosses a foreign boundary.
#[allow(improper_ctypes_definitions)]
#[unsafe(no_mangle)]
extern "C" fn radix_thread_start(entry: fn(usize) -> !, arg: usize, block: usize) -> ! {
    // `block` is this context's block (the trampoline got it from the
    // frame `new` built), whose save area `new` initialised. A kernel
    // thread leaves the registers to the context whose state they hold.
    if block_word(block, EXTENDED).load(Ordering::Relaxed) != 0 {
        load_extended(block);
    }
    entry(arg)
}

/// Where a context that is not running left its user registers
/// ([`Context::parked`]).
#[derive(Clone, Copy, Debug)]
pub struct Parked {
    /// How it came into the kernel, which says what frame it saved.
    pub entry: UserEntry,
    /// The top of its kernel stack, where that frame ends.
    pub top: usize,
    /// The RCX and R11 a full return gives back, if one is asked for.
    pub full: Option<(u64, u64)>,
}

/// A thread's saved context.
pub struct Context {
    block: usize,
    stack: Range<usize>,
    /// What to unmap when the context is dropped: start and pages.
    mapping: (usize, usize),
    /// The program's address space, for a user thread.
    space: Once<UserSpace>,
    /// The program's thread pointer (FS base).
    thread_pointer: AtomicU64,
}

impl Context {
    fn on_cpu(&self) -> &AtomicU32 {
        // SAFETY: the block is a page mapped for as long as the context
        // exists (it is unmapped only in `drop`), `ON_CPU` is 4-aligned in
        // it, and the word is only ever accessed atomically (the switch
        // uses a locked compare-and-swap to take it and a plain aligned
        // store, which is atomic on x86-64, to let go of it).
        unsafe { &*((self.block + ON_CPU) as *const AtomicU32) }
    }

    /// A context of the code running now on this CPU, on its current
    /// kernel stack.
    pub fn adopt_current() -> Option<Context> {
        let block = paging::map_area(1).ok()?;
        // SAFETY: `block` is a fresh zeroed page that nothing else uses.
        unsafe { fpu::init_area(block + AREA) };
        let context = Context {
            block,
            stack: percpu::current().stacks.get().map_or(0..0, |s| s.kernel.clone()),
            mapping: (block, 1),
            space: Once::new(),
            thread_pointer: AtomicU64::new(0),
        };
        context.on_cpu().store(1, Ordering::Relaxed);
        let cpu = percpu::current();
        cpu.context.store(block, Ordering::Relaxed);
        cpu.thread_stack[0].store(context.stack.start, Ordering::Relaxed);
        cpu.thread_stack[1].store(context.stack.end, Ordering::Relaxed);
        Some(context)
    }

    /// A context that runs `entry(arg)` on a new stack of `pages` pages.
    pub fn new(entry: fn(usize) -> !, arg: usize, pages: usize) -> Option<Context> {
        let pages = pages.max(1);
        let area = match take_spare(pages + 1) {
            Some(area) => area,
            None => paging::map_area(pages + 1).ok()?,
        };
        let stack = area..area + pages * PAGE as usize;
        let block = stack.end;
        // SAFETY: the area was just mapped (or kept, zeroed, by a context
        // that went), zeroed and writable, and nothing else knows of it:
        // the block is its last page, and the initial frame is the top 72
        // bytes of the stack below it.
        unsafe {
            fpu::init_area(block + AREA);
            // The frame the switch pops: r15, r14 (block), r13 (argument),
            // r12 (entry), rbx, rbp, then the return address. After the
            // `ret` the stack pointer is 16-byte aligned, and the
            // trampoline's push makes it look like a call to `entry`.
            let frame = (block - 9 * 8) as *mut usize;
            let values = [
                0,
                block,
                arg,
                entry as usize,
                0,
                0,
                &raw const radix_thread_trampoline as usize,
                0,
                0,
            ];
            for (slot, value) in values.into_iter().enumerate() {
                frame.add(slot).write(value);
            }
            ((block + RSP) as *mut usize).write(frame as usize);
        }
        Some(Context {
            block,
            stack,
            mapping: (area, pages + 1),
            space: Once::new(),
            thread_pointer: AtomicU64::new(0),
        })
    }

    /// Makes the context run in `space` from its next switch on, with
    /// extended state of its own.
    pub fn attach_space(&self, space: &UserSpace) -> bool {
        block_word(self.block, EXTENDED).store(1, Ordering::Relaxed);
        self.space.set(space.clone()).is_ok()
    }

    /// Sets the context's thread pointer, at once if it runs here.
    pub fn set_thread_pointer(&self, base: u64) {
        if base >= crate::user::USER_TOP {
            return;
        }
        let were = cpu::disable_interrupts();
        self.thread_pointer.store(base, Ordering::Relaxed);
        let here = percpu::current();
        if here.context.load(Ordering::Relaxed) == self.block {
            // SAFETY: FS base is the program's; the kernel never uses FS,
            // and the value is a user address, so canonical.
            unsafe { cpu::wrmsr(msr::FS_BASE, base) };
            here.fs_base.store(base, Ordering::Relaxed);
        }
        if were {
            cpu::enable_interrupts();
        }
    }

    /// Switches from `from`, which must be running on this CPU, to `to`.
    pub fn switch(from: &Context, to: &Context) {
        assert!(!cpu::interrupts_enabled(), "context switch with interrupts on");
        let cpu = percpu::current();
        assert_eq!(
            cpu.context.load(Ordering::Relaxed),
            from.block,
            "switching away from a context that is not running on this CPU"
        );
        if from.block == to.block {
            return;
        }
        let extended = block_word(from.block, EXTENDED).load(Ordering::Relaxed) != 0;
        if extended {
            // SAFETY: `from` runs on this CPU (checked above), so its save
            // area is this thread's own.
            unsafe { fpu::save(from.block + AREA) };
            // The registers still hold what was just saved.
            hold_extended(cpu, from.block);
        }
        cpu.context.store(to.block, Ordering::Relaxed);
        cpu.thread_stack[0].store(to.stack.start, Ordering::Relaxed);
        cpu.thread_stack[1].store(to.stack.end, Ordering::Relaxed);
        cpu.set_kernel_stack(to.stack.end);
        cpu::ensure_kernel_ss();
        match to.space.get() {
            Some(space) => {
                space.space().switch_to();
                let base = to.thread_pointer.load(Ordering::Relaxed);
                if cpu.fs_base.load(Ordering::Relaxed) != base {
                    // SAFETY: as in `set_thread_pointer`.
                    unsafe { cpu::wrmsr(msr::FS_BASE, base) };
                    cpu.fs_base.store(base, Ordering::Relaxed);
                }
            }
            // A kernel thread keeps the tables loaded: a switch back to
            // their space, the usual next one, reloads nothing.
            None => AddressSpace::run_kernel_thread(),
        }
        // SAFETY: both blocks are mapped while their contexts exist, which
        // the references guarantee for the whole switch. `from` is the
        // context this CPU runs, so saving into its block is saving this
        // very thread. `to` holds a stack pointer saved by an earlier
        // switch or written by `new`, and the switch takes its `on_cpu`
        // word before using it, so no other CPU runs it meanwhile.
        // Interrupts are off, and NMIs and machine checks run on their own
        // stacks, so nothing uses the stack while no context owns it.
        unsafe { radix_context_switch(from.block, to.block) };
        // Back in `from`, possibly on another CPU.
        if extended {
            load_extended(from.block);
        }
    }

    /// The context's thread pointer in user mode.
    pub fn thread_pointer(&self) -> u64 {
        self.thread_pointer.load(Ordering::Relaxed)
    }

    /// Gives the context, which has not run yet, the running thread's
    /// extended state: a forked program's thread starts with its parent's.
    pub fn copy_extended_state(&self) {
        assert!(!self.is_running(), "copying extended state into a context that runs");
        let were = cpu::disable_interrupts();
        // A kernel thread's registers hold another context's state: the
        // new one keeps its initial state.
        if current_word(EXTENDED).load(Ordering::Relaxed) != 0 {
            // SAFETY: `self`'s area is a save area set up by `init_area`
            // that nothing uses until the context first runs (checked
            // above: it has not), and saving the running thread's
            // registers into it changes nothing else.
            unsafe { fpu::save(self.block + AREA) };
        }
        if were {
            cpu::enable_interrupts();
        }
    }

    /// Whether the context is on a CPU.
    /// How it last came into the kernel from user mode, if it is not
    /// running and has been there: where its frame is, at the top of its
    /// stack, and the RCX and R11 a full return gives back. What it holds
    /// is only settled while its thread is kept from running, as a held
    /// thread is (the caller's check).
    pub fn parked(&self) -> Option<Parked> {
        if self.is_running() {
            return None;
        }
        let word = |offset| block_word(self.block, offset).load(Ordering::Relaxed);
        let entry = match word(USER_ENTRY) {
            1 => UserEntry::Syscall,
            2 => UserEntry::Trap,
            _ => return None,
        };
        let full = (word(FULL_RETURN) != 0).then(|| (word(FULL_RCX), word(FULL_R11)));
        Some(Parked { entry, top: self.stack.end, full })
    }

    /// Copies its extended state into `into`, if it is not running and
    /// `into` holds an image: the state it saved as it last left a CPU.
    /// Returns the image's length, or 0.
    pub fn extended_image(&self, into: &mut [u8]) -> usize {
        let size = fpu::image_size();
        if self.is_running()
            || block_word(self.block, EXTENDED).load(Ordering::Relaxed) == 0
            || into.len() < size
            || size > fpu::AREA_MAX
        {
            return 0;
        }
        // SAFETY: the save area is AREA_MAX bytes of the block, mapped for
        // as long as the context lives, and at least `size` (checked);
        // the context is not running, so nothing saves into it meanwhile.
        let area = unsafe { core::slice::from_raw_parts((self.block + AREA) as *const u8, size) };
        into[..size].copy_from_slice(area);
        size
    }

    /// Makes `image`, which another CPU may have saved, its extended state
    /// before it first runs: checked ([`fpu::check_image`]), cut or padded
    /// to this CPU's size, and made safe to load ([`fpu::sanitize`]).
    pub fn set_extended_image(&self, image: &[u8]) -> Result<(), ExtendedError> {
        assert!(!self.is_running(), "setting extended state of a context that runs");
        fpu::check_image(image)?;
        let size = fpu::image_size().min(fpu::AREA_MAX);
        // SAFETY: as in `extended_image`; the context has not run, so
        // nothing else reads or writes the area.
        let area = unsafe { core::slice::from_raw_parts_mut((self.block + AREA) as *mut u8, size) };
        let len = image.len().min(size);
        area[..len].copy_from_slice(&image[..len]);
        area[len..].fill(0);
        fpu::sanitize(area);
        // No CPU holds this state yet: the first switch in loads it.
        block_word(self.block, FPU_HERE).store(0, Ordering::Relaxed);
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        self.on_cpu().load(Ordering::Acquire) != 0
    }

    /// The context's stack.
    pub fn stack(&self) -> Range<usize> {
        self.stack.clone()
    }

    /// See [`radix_hal::Threads::context_backtrace`].
    pub fn backtrace(&self, out: &mut [usize]) -> usize {
        if self.is_running() {
            return 0;
        }
        // The switch pushed RBP right after the address it returns to, so
        // the two are a frame record like any other, above the five
        // registers pushed after them.
        let record = block_word(self.block, RSP).load(Ordering::Relaxed) as usize + 5 * 8;
        // SAFETY: the context, which the caller holds, keeps its stack
        // mapped.
        unsafe {
            walk_frames(record, out, |at| self.stack.contains(&at).then(|| self.stack.clone()))
        }
    }
}

/// Follows the frame records from the one at `frame_pointer`, each on the
/// stack `stack_of` answers for its address, and stores the address each
/// returns to in `out`. Returns how many it stored.
///
/// # Safety
///
/// The stacks `stack_of` answers must stay mapped until this returns.
pub unsafe fn walk_frames(
    frame_pointer: usize,
    out: &mut [usize],
    stack_of: impl Fn(usize) -> Option<Range<usize>>,
) -> usize {
    let mut fp = frame_pointer;
    let mut count = 0;
    while count < out.len() {
        let Some(stack) = stack_of(fp) else { break };
        if !fp.is_multiple_of(8) || fp + 16 > stack.end {
            break;
        }
        // SAFETY: `fp` and `fp + 8` lie inside a stack that stays mapped, as
        // the caller promises; volatile reads of them have no side effects.
        let (next, return_address) = unsafe {
            (
                core::ptr::read_volatile(fp as *const usize),
                core::ptr::read_volatile((fp + 8) as *const usize),
            )
        };
        // The outermost frame returns into the boot trampoline, which is
        // not kernel code; a corrupt record points anywhere.
        if !paging::is_kernel_text(return_address) {
            break;
        }
        out[count] = return_address;
        count += 1;
        // Frames move up the stack; a frame record pointing down or
        // sideways on the same stack ends the walk.
        if next <= fp && stack_of(next) == Some(stack) {
            break;
        }
        fp = next;
    }
    count
}

impl Drop for Context {
    fn drop(&mut self) {
        if self.is_running() {
            radix_klog::warn!(
                "Threads: a context dropped while on a CPU; leaking its {} pages",
                self.mapping.1
            );
            return;
        }
        let (area, pages) = self.mapping;
        // A block alone is a CPU's first context (`adopt_current`).
        if pages > 1 && keep_spare(area, pages) {
            return;
        }
        paging::unmap_area(area, pages);
    }
}
