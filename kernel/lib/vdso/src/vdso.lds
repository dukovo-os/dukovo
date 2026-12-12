/*
 * SPDX-FileCopyrightText: 2026 The Dukovo contributors
 * SPDX-License-Identifier: Apache-2.0 OR MIT
 *
 * The vDSO's layout (ADR 0616): one loadable segment, read and execute,
 * from the ELF header on, so that the image is mapped as it is, the clock
 * page in the page below it, and the clock offsets page (ADR 0956) below
 * that. Nothing is writable: build.rs refuses
 * an image with a writable segment or a relocation.
 *
 * The entry table (ADR 0955) is at offset 0x800 of every build, radix_vdso's
 * TABLE_OFFSET, after the tables a lookup of a name reads and the notes,
 * which grow with each name exported: the link fails if they no longer
 * fit below it. The code and what it reads come after the table.
 */

SECTIONS
{
	PROVIDE_HIDDEN(dukovo_clock_page = . - 4096);
	PROVIDE_HIDDEN(dukovo_clock_offsets = . - 8192);
	. = SIZEOF_HEADERS;

	.hash : { *(.hash) } :image
	.gnu.hash : { *(.gnu.hash) } :image
	.dynsym : { *(.dynsym) } :image
	.dynstr : { *(.dynstr) } :image
	.gnu.version : { *(.gnu.version) } :image
	.gnu.version_d : { *(.gnu.version_d) } :image
	.gnu.version_r : { *(.gnu.version_r) } :image
	.dynamic : { *(.dynamic) } :image :dynamic
	.note : { *(.note.gnu.build-id) *(.note.dukovo) } :image :note
	ASSERT(. <= 0x800, "the vDSO's lookup tables and notes reach its entry table")
	. = 0x800;
	.dukovo_entries : { KEEP(*(.dukovo_entries)) } :image
	.rodata : { *(.rodata .rodata.*) } :image
	.eh_frame_hdr : { *(.eh_frame_hdr) } :image :unwind
	.eh_frame : { KEEP(*(.eh_frame)) } :image
	.text : { *(.text .text.*) } :image

	/DISCARD/ : { *(.comment) *(.note.GNU-stack) }
}

PHDRS
{
	image PT_LOAD FILEHDR PHDRS FLAGS(5);
	dynamic PT_DYNAMIC FLAGS(4);
	note PT_NOTE FLAGS(4);
	unwind PT_GNU_EH_FRAME FLAGS(4);
}
