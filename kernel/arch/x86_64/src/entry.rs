// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot CPU's path from the trampoline to the kernel's main function.
//!
//! The order matters. GS base comes first, because the kernel log asks
//! which CPU it runs on; then the serial console and exception handling, so
//! anything that goes wrong later is reported; then the memory map, early
//! microcode, the kernel's page tables and the screen. Only then does
//! `radix_kernel_main` run, with everything described in [`BootParams`].

use core::sync::atomic::Ordering;

use radix_bootinfo::{BootInfo, EfiMemoryMap, MULTIBOOT2_MAGIC, SecureBoot, framebuffer_type};
use radix_hal::cmdline::{CommandLine, parse_memreserve};
use radix_hal::lockdown::{self, Reason};
use radix_hal::{BootModule, BootParams, Channel, Firmware, Framebuffer, PixelFormat};
use radix_sync::{Once, TakeOnce};

use crate::memory::{self, PAGE};
use crate::paging::{self, Access, Cache};
use crate::percpu::{self, IST_STACKS, Stacks};
use crate::serial::SerialSink;
use crate::vga::VgaSink;
use crate::{interrupts, kaslr, microcode, smp, time};

unsafe extern "Rust" {
    /// The kernel's main function, defined by the `radix` crate.
    fn radix_kernel_main(params: BootParams) -> !;
}

unsafe extern "C" {
    static __kernel_phys_start: u8;
    static __kernel_phys_end: u8;
    static bsp_stack_bottom: u8;
    static bsp_stack_top: u8;
}

/// Size of each of the boot CPU's interrupt stacks.
const BSP_IST_SIZE: usize = 16 * 1024;

/// Page-aligned, so that the top page of each holds nothing else: under
/// page-table isolation programs' page tables map it (`crate::pti`).
#[repr(C, align(4096))]
struct IstStacks([[u8; BSP_IST_SIZE]; IST_STACKS]);

static BSP_IST: TakeOnce<IstStacks> = TakeOnce::new(IstStacks([[0; BSP_IST_SIZE]; IST_STACKS]));

/// The RSDP copy from the boot information.
pub static RSDP_COPY: Once<&'static [u8]> = Once::new();

/// The UEFI system table's physical address, from the boot information.
pub static EFI_SYSTEM_TABLE: Once<u64> = Once::new();

/// The UEFI memory map from the boot information, which stays reserved.
pub static EFI_MEMORY_MAP: Once<EfiMemoryMap<'static>> = Once::new();

/// What Dukovo's startup stub found of Secure Boot, from its tag in the boot
/// information; not set under GRUB, which gives no such tag.
pub static SECURE_BOOT: Once<SecureBoot> = Once::new();

/// Most boot modules the kernel hands on.
const MAX_MODULES: usize = 16;

static MODULES: TakeOnce<[BootModule; MAX_MODULES]> =
    TakeOnce::new([BootModule { command_line: "", bytes: &[], start: 0 }; MAX_MODULES]);

/// The kernel log's view of the machine.
struct KlogPlatform;

impl radix_klog::Platform for KlogPlatform {
    fn now_ns(&self) -> u64 {
        time::now_ns()
    }

    fn cpu(&self) -> usize {
        percpu::current_index()
    }

    fn disable_interrupts(&self) -> bool {
        crate::cpu::disable_interrupts()
    }

    fn restore_interrupts(&self, were_enabled: bool) {
        if were_enabled {
            crate::cpu::enable_interrupts();
        }
    }
}

static KLOG_PLATFORM: KlogPlatform = KlogPlatform;
static SERIAL_SINK: SerialSink = SerialSink;
static VGA_SINK: VgaSink = VgaSink;

/// Sets up the boot CPU's descriptor tables and stacks.
fn init_boot_cpu() {
    let ist = BSP_IST.take().expect("the boot CPU starts once");
    let ranges = ist.0.each_ref().map(|stack| {
        let start = stack.as_ptr() as usize;
        start..start + stack.len()
    });
    let (bottom, top) = (&raw const bsp_stack_bottom as usize, &raw const bsp_stack_top as usize);
    let _ = percpu::current().stacks.set(Stacks {
        kernel: bottom..top,
        ist: ranges.clone(),
        guards: [paging::bsp_stack_guard(), 0..0, 0..0, 0..0],
    });
    percpu::load_descriptors(ranges.map(|range| range.end));
    interrupts::init();
    interrupts::load();
    crate::fpu::init_boot_cpu();
    radix_hw::vectors::set_lender(crate::thread::lend_vectors);
}

/// Turns the boot information address into a byte slice, through the
/// mapping of the first 4 GiB at `base`: 0 (the boot tables' identity map,
/// before the direct map has its place) or the direct map.
fn boot_info_bytes(info_phys: u32, base: u64) -> &'static [u8] {
    if info_phys == 0 || !info_phys.is_multiple_of(8) {
        panic!("boot information address {info_phys:#x} is invalid");
    }
    let virt = (base + u64::from(info_phys)) as usize;
    // SAFETY: GRUB passed this address in EBX, so it is below 4 GiB, where
    // the boot tables map it at 0 and in the direct map; the first field is
    // the structure's total size. The structure is reserved before the
    // frame allocator starts, so nothing overwrites it, and the direct map
    // keeps mapping it at the same address afterwards (the identity view
    // is used only before that, and not kept).
    let total = unsafe { (virt as *const u32).read() } as usize;
    // SAFETY: as above, for the whole structure.
    unsafe { core::slice::from_raw_parts(virt as *const u8, total) }
}

/// Maps the boot loader's framebuffer, if it is one this kernel can draw
/// on and a card's: one that lies in memory the map names is not mapped,
/// and nothing is ever drawn there.
fn framebuffer(info: &BootInfo<'_>) -> (Option<Framebuffer>, bool) {
    let Some(fb) = info.framebuffer() else { return (None, false) };
    if info.memory_map().is_some_and(|map| map.names_memory_in(&fb.range())) {
        radix_klog::info!(
            "Framebuffer: none: the boot loader names {}x{} at {:#x}, which is memory and no \
             card's (the firmware draws its screen itself)",
            fb.width,
            fb.height,
            fb.address
        );
        return (None, false);
    }
    match (fb.kind, fb.rgb) {
        (framebuffer_type::RGB, Some([red, green, blue])) if matches!(fb.bpp, 16 | 24 | 32) => {
            let len = u64::from(fb.pitch) * u64::from(fb.height);
            let virt =
                paging::map_physical(fb.address, len, Access::ReadWrite, Cache::WriteCombining);
            // SAFETY: `virt` maps the whole framebuffer (`pitch * height`
            // bytes) write-combining, the mapping is never removed, and this
            // is the only reference ever made to it.
            let memory = unsafe { core::slice::from_raw_parts_mut(virt as *mut u8, len as usize) };
            let channel = |(shift, bits): (u8, u8)| Channel { shift, bits };
            let framebuffer = Framebuffer {
                memory,
                phys_addr: fb.address,
                width: fb.width as usize,
                height: fb.height as usize,
                pitch: fb.pitch as usize,
                format: PixelFormat {
                    red: channel(red),
                    green: channel(green),
                    blue: channel(blue),
                    bytes_per_pixel: fb.bpp / 8,
                },
            };
            (Some(framebuffer), false)
        }
        (framebuffer_type::EGA_TEXT, _) => {
            let virt = paging::map_physical(fb.address, PAGE, Access::ReadWrite, Cache::Uncached);
            crate::vga::init(virt);
            radix_klog::add_sink(&VGA_SINK, true);
            (None, true)
        }
        _ => {
            radix_klog::warn!(
                "Framebuffer: {}x{} with {} bits per pixel of type {} is not supported",
                fb.width,
                fb.height,
                fb.bpp,
                fb.kind
            );
            (None, false)
        }
    }
}

/// Locks the kernel down if the startup stub's tag in `info` says Secure
/// Boot is on, or that the stub could not read it (ADR 0968). Called before
/// the command line is first read, so that no flag lockdown refuses is
/// taken: by [`kaslr`] before the image moves, and again here.
pub(crate) fn lock_down(info: &BootInfo<'_>) {
    let Some(state) = info.secure_boot() else { return };
    if state.read_failed {
        lockdown::raise(Reason::Unread);
    } else if state.on {
        lockdown::raise(Reason::SecureBoot);
    }
}

/// Most ranges `memreserve=` keeps out of use.
const MAX_MEMRESERVE: usize = 8;
/// The reservations kept free for the ones made after `memreserve=`'s:
/// the crash log's, and room to spare.
const RESERVATIONS_AFTER: usize = 4;

/// Keeps the ranges `memreserve=` names out of the frame allocator: up to
/// [`MAX_MEMRESERVE`], and fewer when boot modules have filled the
/// reservation table.
fn reserve_from_flags(flags: &CommandLine<'_>) {
    let mut kept = 0;
    for value in flags.memreserve_values() {
        let ranges = match parse_memreserve(value) {
            Ok(ranges) => ranges,
            Err(err) => {
                radix_klog::warn!("Memory: memreserve={value} is refused: {err}");
                continue;
            }
        };
        for range in ranges {
            if kept == MAX_MEMRESERVE || memory::reservations_free() <= RESERVATIONS_AFTER {
                radix_klog::warn!(
                    "Memory: no room for more memreserve ranges; {:#x}-{:#x} and the rest \
                     are not kept out of use",
                    range.start,
                    range.end
                );
                return;
            }
            memory::reserve("memreserve", range.start, range.end);
            radix_klog::info!(
                "Memory: {:#x}-{:#x} kept out of use (memreserve)",
                range.start,
                range.end
            );
            kept += 1;
        }
    }
}

/// Called by the boot trampoline in long mode with the Multiboot2 magic,
/// the physical address of the boot information and the KASLR slide.
#[unsafe(no_mangle)]
extern "C" fn radix_arch_entry(magic: u32, info_phys: u32, slide: u64) -> ! {
    kaslr::set_slide(slide);
    percpu::set_current(0);
    time::record_start();
    radix_klog::set_platform(&KLOG_PLATFORM);
    if crate::serial::init() {
        radix_klog::add_sink(&SERIAL_SINK, true);
    }
    init_boot_cpu();

    if magic != MULTIBOOT2_MAGIC {
        panic!("not started by a Multiboot2 boot loader (magic {magic:#x})");
    }
    // A first look at the boot information, through the identity map:
    // the memory map decides where the direct map goes, and the command
    // line how COM1 runs, before the kernel logs a line on it (ADR 0480).
    let early = BootInfo::parse(boot_info_bytes(info_phys, 0))
        .unwrap_or_else(|err| panic!("bad boot information: {err}"));
    lock_down(&early);
    let early_flags = CommandLine::new(early.command_line().unwrap_or(""));
    crate::serial::configure(&early_flags);
    // Trace points record from here when asked to, before anything else.
    if early_flags.has("trace") {
        radix_klog::trace::set_enabled(true);
    }
    radix_klog::tracepoint!("boot.entry", magic, info_phys);
    let Some(map) = early.memory_map() else { panic!("the boot loader passed no memory map") };
    memory::set_memory_map(map.regions());
    memory::choose_layout(kaslr::status() != kaslr::Status::Disabled);

    // From here on the boot information is read through the direct map.
    let bytes = boot_info_bytes(info_phys, memory::direct_map());
    let info = BootInfo::parse(bytes).unwrap_or_else(|err| panic!("bad boot information: {err}"));
    let command_line = info.command_line().unwrap_or("");
    let flags = CommandLine::new(command_line);

    // Physical memory.
    let (image_start, image_end) =
        (&raw const __kernel_phys_start as u64, &raw const __kernel_phys_end as u64);
    memory::reserve("first MiB (firmware, AP start-up, ISA DMA)", 0, memory::FIRST_MIB);
    memory::reserve("kernel image", image_start, image_end);
    memory::reserve(
        "boot information",
        u64::from(info_phys),
        u64::from(info_phys) + bytes.len() as u64,
    );
    for module in info.modules() {
        let name = if module.command_line.split_ascii_whitespace().any(|w| w == "microcode") {
            "module: microcode"
        } else {
            "module"
        };
        memory::reserve(name, u64::from(module.start), u64::from(module.end));
    }
    reserve_from_flags(&flags);
    if flags.value("crashlog") != Some("off")
        && let Some(start) = memory::choose_crash_log_region()
    {
        memory::reserve("crash log", start, start + memory::CRASH_LOG_SIZE);
        crate::set_crash_log_region(start);
    }
    let trampoline = memory::choose_trampoline_page();
    if let Some(page) = trampoline {
        smp::set_trampoline_page(page);
    }
    memory::keep_isa_dma_region(trampoline);
    memory::init_allocator();
    radix_klog::tracepoint!("boot.memory", memory::memory_map().len());

    // Early microcode, as soon as the module can be found.
    if let Some(module) =
        info.modules().find(|m| m.command_line.split_ascii_whitespace().any(|w| w == "microcode"))
    {
        let virt = memory::phys_to_virt(u64::from(module.start));
        let len = module.end.saturating_sub(module.start) as usize;
        // SAFETY: GRUB loaded the module at these physical addresses, below
        // 4 GiB and in RAM, so the direct map (and its boot alias) reaches
        // it; it was reserved above, so nothing overwrites it.
        microcode::set_file(unsafe { core::slice::from_raw_parts(virt as *const u8, len) });
        microcode::load(true);
    }

    paging::build_and_switch(!flags.has("nopcid"));
    crate::pti::set_invpcid_allowed(!flags.has("noinvpcid"));
    radix_klog::tracepoint!("boot.paging");

    if let Some(rsdp) = info.acpi_rsdp() {
        let _ = RSDP_COPY.set(rsdp);
    }
    if let Some(address) = info.efi64_system_table() {
        let _ = EFI_SYSTEM_TABLE.set(address);
    }
    if let Some(map) = info.efi_memory_map() {
        let _ = EFI_MEMORY_MAP.set(map);
    }
    if let Some(state) = info.secure_boot() {
        let _ = SECURE_BOOT.set(state);
    }
    let (framebuffer, text_screen) = framebuffer(&info);
    let modules = MODULES.take().expect("the boot CPU starts once");
    let mut count = 0;
    for module in info.modules() {
        if count == MAX_MODULES {
            radix_klog::warn!("Boot: more than {MAX_MODULES} modules; the rest are ignored");
            break;
        }
        let virt = memory::phys_to_virt(u64::from(module.start));
        let len = module.end.saturating_sub(module.start) as usize;
        // SAFETY: as for the microcode module above: GRUB loaded it below
        // 4 GiB in RAM, which the direct map reaches, and it was reserved,
        // so it stays as it is for the kernel's whole life, or until the
        // one who reads it gives its memory away (`BootModule::bytes`).
        let bytes = unsafe { core::slice::from_raw_parts(virt as *const u8, len) };
        let start = u64::from(module.start);
        modules[count] = BootModule { command_line: module.command_line, bytes, start };
        count += 1;
    }
    let params = BootParams {
        command_line,
        boot_loader: info.boot_loader_name().unwrap_or("unknown"),
        firmware: match info.firmware() {
            radix_bootinfo::Firmware::Uefi => Firmware::Uefi,
            radix_bootinfo::Firmware::Bios => Firmware::Bios,
        },
        memory_map: memory::memory_map(),
        reservations: memory::reservations(),
        framebuffer,
        text_screen,
        modules: &modules[..count],
    };
    percpu::current().online.store(true, Ordering::Relaxed);
    radix_klog::tracepoint!("boot.kernel-main");
    // SAFETY: the `radix` crate defines `radix_kernel_main` with exactly
    // this signature (see `radix_hal::KernelMain`); it never returns.
    unsafe { radix_kernel_main(params) }
}
