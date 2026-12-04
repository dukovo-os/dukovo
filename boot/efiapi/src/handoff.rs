// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hand-off to the kernel (design 3.4.3): the transition GRUB's 32-bit
//! relocator makes on every UEFI machine, done by the stub.
//!
//! The firmware starts the stub in 64-bit mode with its own stack, GDT and
//! page tables, which may lie in the range the kernel's bytes go to (boot
//! services memory is free once boot services end). The kernel's entry
//! expects Multiboot2's state: 32-bit protected mode, paging off, flat
//! segments, interrupts off, the magic in EAX and the boot information's
//! address in EBX. So [`prepare`], before boot services end, takes pages
//! outside the kernel's range for a trampoline: its code, its own GDT, a
//! stack and an identity map of the first 4 GiB, with four levels of tables
//! or, where the firmware pages with five (CR4.LA57), five. [`Handoff::enter`], after
//! they ended, runs it. It switches to its own stack, GDT and tables, copies
//! each kernel segment to where it goes and zeroes the rest, leaves long
//! mode and jumps to the kernel's entry. From the switch on, nothing of the
//! firmware's is used. The copy overwrites memory in order, so [`prepare`]
//! refuses a segment list whose staged bytes lie in any destination.
//!
//! The trampoline's code is one `global_asm!` block, assembled into the
//! program as bytes that depend on no address, and copied into its page at
//! run time. Where it misbehaves the machine resets or hangs with nothing
//! on the screen, since the firmware's tables are gone. The `boot-manager-*`
//! boot tests start a kernel through the stub; to find the step that
//! failed, run one under QEMU with `-d int,cpu_reset -no-reboot`, which logs
//! the fault that precedes the reset, and compare the faulting address with
//! the trampoline's page.

use core::arch::global_asm;
use core::mem::{offset_of, size_of};
use core::ops::Range;
use core::ptr;

use crate::cpu::{five_level_paging, has_1gib_pages};
use crate::firmware::active_boot_services;
use crate::memattr::{MemoryAttributes, NO_EXECUTE, READ_ONLY};
use crate::memory::{Kept, MemoryType, PAGE_SIZE, Placement, allocate_pages};
use crate::{Firmware, Result, Runtime, Status};

/// The most segments the kernel's file may have (design 3.4, step 3).
pub const MAX_SEGMENTS: usize = 16;

/// The first byte above the 4 GiB the trampoline's map and the 32-bit
/// kernel reach.
const FOUR_GIB: u64 = 1 << 32;

/// Where the [`Block`] lies in the trampoline's page; the code before it.
const BLOCK_OFFSET: usize = 2048;

/// The page-table entry bits: present, writable, and a page larger than 4 KiB.
const PRESENT_WRITABLE: u64 = 0b11;
const LARGE: u64 = 1 << 7;

/// The GDT's selectors: the trampoline's 64-bit code, 32-bit code and data.
const CODE_64: u16 = 0x08;
const CODE_32: u16 = 0x10;
const DATA: u16 = 0x18;

/// The state the kernel's Multiboot2 entry expects in EAX.
const MULTIBOOT2_MAGIC: u32 = 0x36D7_6289;

/// The bits of CR4 the trampoline clears once paging is off: PAE (bit 5)
/// and five-level paging (LA57, bit 12). The kernel's entry adds PAE to
/// CR4 as it finds it, so a five-level bit left set would make it read its
/// four-level tables as five.
const CR4_PAGING_BITS: u32 = (1 << 5) | (1 << 12);

/// The trampoline's GDT. The accessed bit of each entry is set already:
/// the processor writes it on a load otherwise, and the page that holds the
/// GDT is read-only where the firmware allows it.
const GDT: [u64; 4] = [
    0,
    0x00AF_9B00_0000_FFFF, // 64-bit code, ring 0, flat
    0x00CF_9B00_0000_FFFF, // 32-bit code, ring 0, flat
    0x00CF_9300_0000_FFFF, // data, ring 0, flat
];

/// One piece of the kernel: bytes staged in memory, and where they go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// The address of the staged bytes.
    pub staged: u32,
    /// The address the bytes go to, which the stub has claimed.
    pub destination: u32,
    /// How many bytes to copy.
    pub copy: u32,
    /// How many bytes after them to set to zero.
    pub zero: u32,
}

impl Segment {
    /// The addresses of the staged bytes.
    fn staged_range(&self) -> Range<u64> {
        let start = u64::from(self.staged);
        start..start + u64::from(self.copy)
    }

    /// The addresses the segment takes, the zeroed bytes included.
    fn destination_range(&self) -> Range<u64> {
        let start = u64::from(self.destination);
        start..start + u64::from(self.copy) + u64::from(self.zero)
    }
}

/// The trampoline, prepared and not run.
pub struct Handoff {
    code: Kept,
    data: Kept,
    attributes: Option<MemoryAttributes<'static>>,
}

/// What the trampoline reads, at [`BLOCK_OFFSET`] of its page.
#[repr(C)]
struct Block {
    gdt: [u64; 4],
    gdt_pointer: TablePointer,
    stack_top: u64,
    root_table: u64,
    segment_count: u64,
    segments: [Record; MAX_SEGMENTS],
}

/// The operand of `lgdt`: the GDT's size less one, and its address.
#[repr(C, packed)]
struct TablePointer {
    limit: u16,
    base: u64,
}

/// A [`Segment`] as the trampoline reads it, in 64-bit words.
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Record {
    source: u64,
    destination: u64,
    copy: u64,
    zero: u64,
}

// The code is written for the System V calling convention, which the
// program calls it through: `block` in RDI, `info` in ESI and `entry` in
// EDX. It uses no address that is fixed when it is assembled, so it runs
// from whichever page it is copied to; the `.org` ends the code where the
// block begins and fails the assembly if the code grows past it.
global_asm!(
    r#"
    .text
    .p2align 4
    .global efiapi_handoff_start
    .code64
efiapi_handoff_start:
    /* Nothing may interrupt from here: the firmware's handlers are about
       to be gone. */
    cli

    /* The kernel's entry wants the boot information in EBX. The entry
       point waits in EBP; neither register is touched until the jump. */
    movl %esi, %ebx
    movl %edx, %ebp

    /* The firmware's stack may lie where the kernel goes. */
    movq {stack_top}(%rdi), %rsp

    /* The firmware's GDT may lie there too. Load the trampoline's, then
       reload CS with a far return (push the selector and the address, and
       `lretq`; 64-bit mode has no direct far jump) and the data segments
       with the flat data selector. */
    lgdt {gdt_pointer}(%rdi)
    leaq .Lreloaded(%rip), %rax
    pushq ${code_64}
    pushq %rax
    lretq
.Lreloaded:
    movl ${data}, %eax
    movl %eax, %ds
    movl %eax, %es
    movl %eax, %fs
    movl %eax, %gs
    movl %eax, %ss

    /* The trampoline's own map, so that nothing of the firmware's is
       used from here. Clearing CR4.PGE (bit 7) first makes the write to
       CR3 flush the translations the firmware marked global, which
       survive it otherwise. Clearing CR4.PCIDE (bit 17) is for the switch
       to 32-bit mode below, which leaves long mode, where PCIDE cannot
       stay set. The root table has as many levels as the firmware's
       (CR4.LA57 cannot change in long mode). */
    movq %cr4, %rax
    btrq $7, %rax
    btrq $17, %rax
    movq %rax, %cr4
    movq {root_table}(%rdi), %rax
    movq %rax, %cr3

    /* Copy each segment to where it goes, then zero what follows it. No
       page used so far (code, stack, GDT, tables) lies in a destination,
       since the stub claimed them first; `prepare` checked that no staged
       bytes do either, so a copy never overwrites what a later one reads.
       Registers: R8 counts the segments left, R9 points at the next
       record, RSI, RDI and RCX are the string operations' operands. */
    cld
    movq {segment_count}(%rdi), %r8
    leaq {segments}(%rdi), %r9
.Lsegment:
    testq %r8, %r8
    jz .Lcopied
    movq 0(%r9), %rsi
    movq 8(%r9), %rdi
    movq 16(%r9), %rcx
    rep movsb
    movq 24(%r9), %rcx
    xorl %eax, %eax
    rep stosb
    addq ${record_size}, %r9
    decq %r8
    jmp .Lsegment
.Lcopied:

    /* Into 32-bit compatibility mode, in this same page, which lies below
       4 GiB. */
    leaq .Lcompatible(%rip), %rax
    pushq ${code_32}
    pushq %rax
    lretq

    .code32
.Lcompatible:
    /* Leave long mode: paging off first, since EFER.LME cannot change
       while it is on; then LME, then PAE and LA57, which can change only
       with paging off and which the kernel sets up itself. The page is
       identity mapped, so the next instruction is where it was. */
    movl %cr0, %eax
    andl $0x7FFFFFFF, %eax
    movl %eax, %cr0
    movl $0xC0000080, %ecx
    rdmsr
    andl $0xFFFFFEFF, %eax
    wrmsr
    movl %cr4, %eax
    andl ${cr4_kept}, %eax
    movl %eax, %cr4

    /* Load the data segments again, now in 32-bit mode: what 64-bit mode
       cached in them (limits, the stack size) is not used there, and
       the kernel's entry expects flat 32-bit segments. */
    movl ${data}, %eax
    movl %eax, %ds
    movl %eax, %es
    movl %eax, %fs
    movl %eax, %gs
    movl %eax, %ss

    /* The state Multiboot2 promises: the magic in EAX, the information in
       EBX, the direction flag clear. */
    movl ${magic}, %eax
    cld
    jmp *%ebp

    /* The code ends here; the block of data begins at {block_offset}.
       The `.org` fails the assembly if the code is longer. */
    .code64
    .org efiapi_handoff_start + {block_offset}
    "#,
    stack_top = const offset_of!(Block, stack_top),
    gdt_pointer = const offset_of!(Block, gdt_pointer),
    root_table = const offset_of!(Block, root_table),
    segment_count = const offset_of!(Block, segment_count),
    segments = const offset_of!(Block, segments),
    record_size = const size_of::<Record>(),
    code_64 = const CODE_64,
    code_32 = const CODE_32,
    data = const DATA,
    magic = const MULTIBOOT2_MAGIC,
    cr4_kept = const !CR4_PAGING_BITS,
    block_offset = const BLOCK_OFFSET,
    options(att_syntax),
);

unsafe extern "C" {
    /// The trampoline's code in the program, padded to the block's offset.
    static efiapi_handoff_start: [u8; BLOCK_OFFSET];
}

/// The pointer the trampoline is called through.
type Trampoline = extern "sysv64" fn(*const Block, u32, u32) -> !;

/// Takes the pages the hand-off needs and writes the trampoline into them,
/// for `segments` to be copied by [`Handoff::enter`]. Call it after the
/// kernel's range is claimed, so that every page it takes lies outside the
/// range, and before boot services end, since nothing can be allocated
/// after.
///
/// # Errors
///
/// `EFI_INVALID_PARAMETER` for more than [`MAX_SEGMENTS`] segments, one
/// whose staged bytes or destination reach past 4 GiB, staged bytes that
/// lie in any segment's destination (the copy would overwrite them), or a
/// destination where the trampoline's own pages landed (the range was not
/// claimed first); the firmware's status when it has no pages below 4 GiB.
pub fn prepare(firmware: &Firmware, segments: &[Segment]) -> Result<Handoff> {
    check_segments(segments)?;
    let below_4_gib = Placement::Below(FOUR_GIB - 1);
    let one_gib_pages = has_1gib_pages();
    let five_levels = five_level_paging();

    let attributes = MemoryAttributes::open(firmware);
    let mut code = allocate_pages(firmware, 1, MemoryType::LOADER_CODE, below_4_gib)?;
    if let Some(attributes) = &attributes {
        // A firmware that refuses has not marked the page non-executable,
        // or has no way to; the page runs as allocated.
        let _ = attributes.clear(code.address(), PAGE_SIZE as u64, NO_EXECUTE);
    }

    // The stack, then the map: the fifth level's table where the firmware
    // pages with five, the top table of four, the one below it and, where
    // the processor has no 1 GiB pages, the four directories of 2 MiB pages.
    let table_pages = 2 + usize::from(five_levels) + if one_gib_pages { 0 } else { 4 };
    let mut data = allocate_pages(firmware, 1 + table_pages, MemoryType::LOADER_DATA, below_4_gib)?;
    let stack_top = data.address() + PAGE_SIZE as u64;
    let root_table = stack_top;
    identity_map(&mut data.bytes_mut()[PAGE_SIZE..], root_table, one_gib_pages, five_levels);

    // The trampoline's pages are read while the segments are copied, so no
    // destination may hold them; the stub claims the kernel's range before
    // it prepares, and this catches a stub that did not.
    let own = [
        code.address()..code.address() + PAGE_SIZE as u64,
        data.address()..data.address() + (data.count() * PAGE_SIZE) as u64,
    ];
    let lands_on_own = segments.iter().any(|segment| {
        let destination = segment.destination_range();
        own.iter().any(|page| page.start < destination.end && destination.start < page.end)
    });
    if lands_on_own {
        return Err(Status::INVALID_PARAMETER);
    }

    write_trampoline(&mut code, segments, stack_top, root_table);
    if let Some(attributes) = &attributes {
        // Written, so no longer writable: a firmware that insists on no page
        // being both writable and executable then lets it run. One that
        // refuses leaves it as it was.
        let _ = attributes.set(code.address(), PAGE_SIZE as u64, READ_ONLY);
    }
    Ok(Handoff {
        code: code.keep(),
        data: data.keep(),
        attributes: attributes.map(MemoryAttributes::detach),
    })
}

/// Segments the trampoline can copy: few enough, and below 4 GiB at both
/// ends, since the map it builds covers no more.
fn check_segments(segments: &[Segment]) -> Result<()> {
    if segments.len() > MAX_SEGMENTS {
        return Err(Status::INVALID_PARAMETER);
    }
    for segment in segments {
        if segment.staged_range().end > FOUR_GIB || segment.destination_range().end > FOUR_GIB {
            return Err(Status::INVALID_PARAMETER);
        }
    }
    // The copies run one after another: staged bytes that lie in any
    // destination would be overwritten by that copy, or read after it.
    for source in segments {
        for target in segments {
            let staged = source.staged_range();
            let destination = target.destination_range();
            if staged.start < destination.end && destination.start < staged.end {
                return Err(Status::INVALID_PARAMETER);
            }
        }
    }
    Ok(())
}

/// Writes the identity map of the first 4 GiB into `tables`, whose first
/// page lies at `first_table` and is the root CR3 is loaded with: with
/// `five_levels`, a table of the fifth level whose first entry leads to the
/// fourth's; then the fourth level's table, the table below it, and, unless
/// `one_gib_pages`, the four directories of 2 MiB pages.
fn identity_map(tables: &mut [u8], first_table: u64, one_gib_pages: bool, five_levels: bool) {
    let address = |index: usize| first_table + (index * PAGE_SIZE) as u64;
    let top = usize::from(five_levels);
    let (pml4, pdpt) = (top, top + 1);
    if five_levels {
        put(page(tables, 0), 0, address(pml4) | PRESENT_WRITABLE);
    }
    put(page(tables, pml4), 0, address(pdpt) | PRESENT_WRITABLE);
    for gib in 0..4usize {
        if one_gib_pages {
            put(page(tables, pdpt), gib, ((gib as u64) << 30) | PRESENT_WRITABLE | LARGE);
            continue;
        }
        let directory = pdpt + 1 + gib;
        put(page(tables, pdpt), gib, address(directory) | PRESENT_WRITABLE);
        for entry in 0..512usize {
            let first_byte = ((gib * 512 + entry) as u64) << 21;
            put(page(tables, directory), entry, first_byte | PRESENT_WRITABLE | LARGE);
        }
    }
}

/// Page `index` of `tables`.
fn page(tables: &mut [u8], index: usize) -> &mut [u8] {
    &mut tables[index * PAGE_SIZE..(index + 1) * PAGE_SIZE]
}

/// Sets the 64-bit entry `index` of a page-table page.
fn put(table: &mut [u8], index: usize, entry: u64) {
    table[index * 8..index * 8 + 8].copy_from_slice(&entry.to_le_bytes());
}

/// Copies the trampoline's code to the page, and the block it reads after
/// it.
fn write_trampoline(
    code: &mut crate::memory::Pages<'_>,
    segments: &[Segment],
    stack_top: u64,
    root_table: u64,
) {
    let block_address = code.address() + BLOCK_OFFSET as u64;
    let mut records = [Record::default(); MAX_SEGMENTS];
    for (record, segment) in records.iter_mut().zip(segments) {
        *record = Record {
            source: u64::from(segment.staged),
            destination: u64::from(segment.destination),
            copy: u64::from(segment.copy),
            zero: u64::from(segment.zero),
        };
    }
    let block = Block {
        gdt: GDT,
        gdt_pointer: TablePointer {
            limit: (size_of::<[u64; 4]>() - 1) as u16,
            base: block_address + offset_of!(Block, gdt) as u64,
        },
        stack_top,
        root_table,
        segment_count: segments.len() as u64,
        segments: records,
    };
    let page = code.bytes_mut();
    page[..BLOCK_OFFSET].copy_from_slice(template());
    let target = &mut page[BLOCK_OFFSET..BLOCK_OFFSET + size_of::<Block>()];
    // SAFETY: `target` is `size_of::<Block>()` bytes of the page, which is
    // page aligned, and BLOCK_OFFSET is a multiple of the block's alignment.
    // Clippy sees only a `u8` pointer cast to a wider type, so its alignment
    // lint is allowed for this cast.
    #[allow(clippy::cast_ptr_alignment)]
    unsafe {
        target.as_mut_ptr().cast::<Block>().write(block);
    }
}

/// The trampoline's code as the program holds it.
fn template() -> &'static [u8; BLOCK_OFFSET] {
    // SAFETY: the symbol labels the `BLOCK_OFFSET` bytes the `global_asm!`
    // block assembles, which nothing writes.
    unsafe { &efiapi_handoff_start }
}

impl Handoff {
    /// Starts the kernel at `entry` with the boot information at `info`,
    /// as Multiboot2 does, and never returns. `info` and `entry` lie below
    /// 4 GiB, as the kernel's 32-bit entry reads them.
    pub fn enter(self, _: Runtime, info: u32, entry: u32) -> ! {
        let page = ptr::with_exposed_provenance::<()>(self.code.address() as usize);
        // SAFETY: `prepare` copied the trampoline's code to the start of the
        // page, which holds nothing else there and is executable.
        let trampoline = unsafe { core::mem::transmute::<*const (), Trampoline>(page) };
        let block =
            ptr::with_exposed_provenance::<Block>(self.code.address() as usize + BLOCK_OFFSET);
        trampoline(block, info, entry)
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        // After boot services ended the pages belong to the kernel.
        if active_boot_services().is_none() {
            return;
        }
        if let Some(attributes) = &self.attributes {
            // Pages that stay read-only when freed would fault whoever
            // allocates them next; a drop has no way to say it failed.
            let _ = attributes.clear(self.code.address(), PAGE_SIZE as u64, READ_ONLY);
        }
        self.code.release_if_running();
        self.data.release_if_running();
    }
}
