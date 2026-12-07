/* SPDX-FileCopyrightText: 2026 The Dukovo contributors */
/* SPDX-License-Identifier: Apache-2.0 OR MIT */

/*
 * Radix kernel linker script (x86-64).
 *
 * The boot loader (GRUB under a BIOS, the startup image's stub under UEFI)
 * loads the kernel through Multiboot2 at the physical addresses in the
 * program headers (the LMAs below) and jumps to _start in 32-bit protected
 * mode with paging off. The boot code and its page tables therefore sit at
 * 16 MiB with equal virtual and physical addresses. Not lower: firmware
 * keeps memory of its own below it (OVMF's ACPI NVS at 8 MiB, old BIOSes'
 * ISA hole at 15 MiB), which the stub refuses to load over, and 16 MiB is
 * where Linux loads on x86-64 for the same reason. Everything else is
 * linked in the top 2 GiB of the address space (the higher half, at
 * KERNEL_OFFSET + physical address), where the boot trampoline maps it
 * before calling into Rust. With KASLR the trampoline then moves it up by
 * a random multiple of 2 MiB (src/kaslr.rs), patching the addresses that
 * `ob build` lists in .krelocs (the kernel is linked with --emit-relocs).
 *
 * The section boundaries below are read by the kernel to map the image with
 * the right permissions: text executable, rodata and the symbol table
 * read-only, data and bss writable, nothing writable and executable. The
 * entry text comes first, in pages of its own.
 * docs/design/boot.md describes the layout.
 */

ENTRY(_start)

KERNEL_OFFSET = 0xFFFFFFFF80000000;

SECTIONS
{
    . = 16M;
    __kernel_phys_start = .;

    .boot : ALIGN(8)
    {
        KEEP(*(.multiboot2))
        *(.boot.text)
        *(.boot.rodata)
    }

    /* Boot page tables, which the trampoline zeroes itself. The section is
     * @nobits, so it takes no space in the file but GRUB still reserves it. */
    .boot.bss : ALIGN(4K)
    {
        *(.boot.bss)
    }
    __boot_end = .;

    . = ALIGN(4K) + KERNEL_OFFSET;

    __kernel_text_start = .;
    .text : AT(ADDR(.text) - KERNEL_OFFSET)
    {
        /* The entry text: the interrupt stubs and the system call entry
         * and exits, in pages of their own, which programs' page tables
         * map under page-table isolation (src/pti.rs). */
        __entry_text_start = .;
        KEEP(*(.text.entry))
        . = ALIGN(4K);
        __entry_text_end = .;
        *(.text .text.*)
    }
    . = ALIGN(4K);
    __kernel_text_end = .;

    __kernel_rodata_start = .;
    .rodata : AT(ADDR(.rodata) - KERNEL_OFFSET)
    {
        *(.rodata .rodata.*)
    }
    /* Where the entry and exit paths' speculation sites are, which the
     * boot CPU turns on as the processor needs (src/speculation.rs). */
    .spec_sites : AT(ADDR(.spec_sites) - KERNEL_OFFSET) ALIGN(8)
    {
        __spec_sites_start = .;
        KEEP(*(.spec_sites))
        __spec_sites_end = .;
    }
    .data.rel.ro : AT(ADDR(.data.rel.ro) - KERNEL_OFFSET)
    {
        *(.data.rel.ro .data.rel.ro.*)
    }
    .got : AT(ADDR(.got) - KERNEL_OFFSET)
    {
        *(.got .got.*)
    }
    /* The kernel symbol table, which `ob build` writes into this section
     * of the linked file (src/boot.rs reserves the space). */
    .ksyms : AT(ADDR(.ksyms) - KERNEL_OFFSET) ALIGN(16)
    {
        KEEP(*(.ksyms))
    }
    /* The KASLR relocation table, filled the same way. */
    .krelocs : AT(ADDR(.krelocs) - KERNEL_OFFSET) ALIGN(16)
    {
        KEEP(*(.krelocs))
    }
    /* Where the indirect branches and returns are that go through the
     * thunks, filled the same way; the boot CPU rewrites each
     * (src/thunks.rs). */
    .kthunks : AT(ADDR(.kthunks) - KERNEL_OFFSET) ALIGN(16)
    {
        KEEP(*(.kthunks))
    }
    . = ALIGN(4K);
    __kernel_rodata_end = .;

    __kernel_data_start = .;
    .data : AT(ADDR(.data) - KERNEL_OFFSET)
    {
        *(.data .data.*)
    }
    .bss : AT(ADDR(.bss) - KERNEL_OFFSET) ALIGN(4K)
    {
        *(.bss.stack)
        *(.bss .bss.*)
        *(COMMON)
    }
    . = ALIGN(4K);
    __kernel_data_end = .;

    __kernel_phys_end = . - KERNEL_OFFSET;

    /DISCARD/ :
    {
        *(.eh_frame .eh_frame_hdr)
        *(.comment)
        *(.note .note.*)
    }
}
