// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! x86-64 support for Radix: the implementation of the hardware abstraction
//! layer on PC hardware.
//!
//! This crate owns the machine from GRUB's jump to `_start` until it calls
//! the kernel's `radix_kernel_main`: the boot trampoline ([`boot`]), which
//! seeds the random number generator ([`random`]) and moves the kernel
//! ([`kaslr`]) before jumping to [`entry`], the CPU's descriptor tables
//! ([`percpu`], [`interrupts`]), physical memory and the kernel's page
//! tables ([`memory`], [`paging`]), the consoles it knows about
//! ([`serial`], [`vga`]) and early microcode ([`microcode`]). Later,
//! through [`Platform::init`], it reads the ACPI tables ([`acpi`]), sets up
//! the interrupt controllers ([`apic`]) and timers ([`time`]), and it starts
//! and stops the other CPUs ([`smp`]). Kernel threads' contexts and the
//! context switch are in [`thread`], their FPU and vector state in [`fpu`].
//! Programs' address spaces are in [`space`], and the SYSCALL entry,
//! entering user mode and user copies in [`user`] (Phase 5). [`power`]
//! restarts the machine, and [`cpu`] and [`io`] wrap single instructions.
//! [`devices`] maps device registers, allocates DMA memory and hands out
//! interrupt vectors for message-signalled interrupts, and [`rtc`] reads
//! the real-time clock (Phase 7). [`iommu`] has each device reach only
//! the memory given to it, behind Intel VT-d (Phase 11).
//!
//! It is part of the trusted computing base, so it may use `unsafe`, and
//! every `unsafe` block states why it is sound. docs/design/boot.md and
//! docs/design/interrupts.md describe the design.

#![no_std]

mod acpi;
mod apic;
mod boot;
// The kernel's own `memcpy`: never in a host build, where it would
// replace the C library's.
#[cfg(target_os = "none")]
mod copy;
mod cpu;
mod devices;
mod ec;
mod efi;
mod entry;
mod firmware;
mod fpu;
mod generation;
mod hyperv;
mod i8042;
mod idle;
mod interrupts;
mod io;
mod iommu;
mod kaslr;
mod kvm;
mod mce;
mod memory;
mod microcode;
mod paging;
mod percpu;
mod power;
mod pstate;
mod pti;
mod random;
mod rtc;
mod sci;
mod sensors;
mod serial;
mod smbios;
mod smbus;
mod smp;
mod space;
mod speculation;
mod standstill;
mod thread;
mod thunks;
mod time;
mod tsc_sync;
mod user;
mod vga;
mod vmware;
mod watchdog;

use core::fmt;
use core::ops::Range;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use radix_hal::cmdline::CommandLine;
use radix_hal::{
    Aml, BootParams, Cpu, CpuInfo, CpuLocal, CpuPlace, Devices, Fault, FaultTest, Holding,
    InterruptController, Ipi, MapPageError, PageEdit, PageTable, PciSegment, Platform, Scanned,
    Shootdowns, SignalFrame, Smp, StackWord, SyscallRegs, Threads, Timer, UserAccess, UserFault,
    UserMode,
};

/// The x86-64 implementation of the HAL traits.
#[derive(Clone, Copy, Debug)]
pub struct Arch;

impl Cpu for Arch {
    const NAME: &'static str = "x86_64";

    fn halt() -> ! {
        cpu::halt_forever()
    }

    fn wait_for_interrupt() {
        cpu::halt();
    }

    fn idle_until(wake: &AtomicUsize, state: usize) {
        idle::until(wake, state);
    }

    fn idle_states(cpu: usize) -> &'static [radix_hal::IdleState] {
        idle::states(cpu)
    }

    fn cpu_flaws() -> &'static [&'static str] {
        &speculation::NAMES
    }

    fn cpu_flaw(name: &str, out: &mut dyn fmt::Write) -> fmt::Result {
        speculation::write_report(name, out)
    }

    fn idle_mode() -> (bool, &'static str) {
        if idle::mwait() { (true, "MWAIT") } else { (false, "HLT") }
    }

    fn virtualized() -> bool {
        cpu::feature::hypervisor()
    }

    fn interrupts_enabled() -> bool {
        cpu::interrupts_enabled()
    }

    fn enable_interrupts() {
        cpu::enable_interrupts();
    }

    fn disable_interrupts() -> bool {
        cpu::disable_interrupts()
    }

    fn frame_pointer() -> usize {
        cpu::frame_pointer()
    }

    fn backtrace(frame_pointer: usize, out: &mut [usize]) -> usize {
        let cpu = percpu::current();
        let mut fp = frame_pointer;
        let mut count = 0;
        while count < out.len() {
            let Some(stack) = cpu.stack_containing(fp) else { break };
            if !fp.is_multiple_of(8) || fp + 16 > stack.end {
                break;
            }
            // SAFETY: `fp` and `fp + 8` lie inside one of this CPU's kernel
            // stacks, which are mapped for the kernel's whole life, or the
            // running thread's, which stays mapped while it runs (checked
            // above); volatile reads of them have no side effects.
            let (next, return_address) = unsafe {
                (
                    core::ptr::read_volatile(fp as *const usize),
                    core::ptr::read_volatile((fp + 8) as *const usize),
                )
            };
            // The outermost frame returns into the boot trampoline, which
            // is not kernel code; a corrupt record points anywhere.
            if !paging::is_kernel_text(return_address) {
                break;
            }
            out[count] = return_address;
            count += 1;
            // Frames move up the stack; a frame record pointing down or
            // sideways on the same stack ends the walk.
            if next <= fp && cpu.stack_containing(next) == Some(stack.clone()) {
                break;
            }
            fp = next;
        }
        count
    }

    fn read_stack(
        index: usize,
        stack_pointer: usize,
        max: usize,
        word: &mut dyn FnMut(StackWord),
    ) -> bool {
        let Some(stack) = percpu::get(index).and_then(|cpu| cpu.stack_containing(stack_pointer))
        else {
            return false;
        };
        let start = (stack_pointer & !7).max(stack.start);
        let end = stack.end.min(start.saturating_add(max));
        for address in (start..end.saturating_sub(7)).step_by(8) {
            // SAFETY: `address` and the 7 bytes after it lie inside one of
            // that CPU's kernel stacks, which are mapped for the kernel's
            // whole life, or its running thread's, which stays mapped while
            // that thread runs, and a stopped CPU's runs for good; a
            // volatile read of it has no side effects.
            let value = unsafe { core::ptr::read_volatile(address as *const usize) };
            word(StackWord { address, value, code: paging::is_kernel_text(value) });
        }
        true
    }

    fn breakpoint() {
        cpu::breakpoint();
    }

    fn flush_to_memory(bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if cpu::feature::clflush() {
            let start = bytes.as_ptr() as usize & !63;
            let end = bytes.as_ptr() as usize + bytes.len();
            for line in (start..end).step_by(64) {
                cpu::clflush(line);
            }
            cpu::mfence();
        } else {
            cpu::wbinvd();
        }
    }

    fn copy_in_order(dst: &mut [u8], src: &[u8]) {
        assert_eq!(dst.len(), src.len(), "a copy between slices of two lengths");
        // SAFETY: both are the caller's slices, of one length, and a
        // slice borrowed to write overlaps no other.
        unsafe { copy::in_order(dst.as_mut_ptr(), src.as_ptr(), src.len()) };
    }

    fn machine_check_banks() -> usize {
        mce::banks()
    }

    fn scalable_machine_checks() -> bool {
        mce::scalable_banks()
    }

    fn poll_machine_checks(found: &mut radix_hal::MachineCheckFound<'_>) {
        mce::poll(found);
    }

    fn corrected_error_interrupt() -> Option<&'static str> {
        mce::corrected_interrupt()
    }

    fn set_corrected_error_handler(handler: fn()) {
        mce::set_corrected_handler(handler);
    }

    fn mask_corrected_errors(masked: bool) {
        mce::mask_corrected(masked);
    }

    fn leave_banks_to_firmware(banks: u32) {
        mce::leave_to_firmware(banks);
    }

    fn performance_driver() -> Option<radix_pstate::Driver> {
        pstate::driver()
    }

    fn start_performance() -> Option<(radix_pstate::Levels, radix_pstate::Request)> {
        pstate::start()
    }

    fn request_performance(request: radix_pstate::Request) {
        pstate::request(request);
    }

    fn performance_counts() -> Option<(u64, u64)> {
        pstate::counts()
    }

    fn performance_scale(levels: radix_pstate::Levels) -> Option<(radix_pstate::Scale, u8)> {
        pstate::scale(levels)
    }

    fn chipset_temperatures(found: &mut dyn FnMut(radix_sensors::k10temp::Sensor)) {
        sensors::chipset_sensors(found);
    }

    fn read_chipset_temperature(sensor: radix_sensors::k10temp::Sensor) -> Option<i32> {
        sensors::read_chipset(sensor)
    }

    fn core_temperature() -> Option<radix_sensors::coretemp::Sample> {
        sensors::core_sample()
    }

    fn package_energy() -> Option<radix_sensors::rapl::Reading> {
        sensors::package_energy()
    }

    fn microcode_revision() -> Option<u32> {
        microcode::supported().then(microcode::revision)
    }

    fn core_kind() -> radix_hal::CoreKind {
        cpu::core_kind()
    }
}

impl CpuLocal for Arch {
    fn current_cpu() -> usize {
        percpu::current_index()
    }

    fn preempt_disable() {
        percpu::preempt_disable();
    }

    fn preempt_enable() -> u32 {
        percpu::preempt_enable()
    }

    fn preempt_count() -> u32 {
        percpu::preempt_count()
    }

    fn set_preempt_count(count: u32) {
        percpu::set_preempt_count(count);
    }

    fn interrupt_depth() -> u32 {
        percpu::interrupt_depth()
    }

    fn interrupted_user() -> bool {
        percpu::interrupted_user()
    }

    fn rest(resting: bool) {
        percpu::rest(resting);
    }

    fn resting(cpu: usize) -> bool {
        percpu::resting(cpu)
    }

    fn running_word() -> usize {
        percpu::running_word()
    }

    fn set_running_word(word: usize) {
        percpu::set_running_word(word);
    }
}

impl Smp for Arch {
    fn cpu_count() -> usize {
        smp::count()
    }

    fn cpu_info(index: usize) -> Option<CpuInfo> {
        smp::info(index)
    }

    fn start_secondary_cpus(entry: fn(usize) -> !) -> usize {
        let online = smp::start_all(entry);
        let (used, span) = memory::allocated();
        radix_klog::info!(
            "Memory: {} KiB allocated at boot for page tables and stacks, in {:#x}-{:#x}",
            used / 1024,
            span.start,
            span.end.saturating_sub(1)
        );
        let updated = microcode::ap_updates();
        if updated > 0 {
            radix_klog::info!("microcode: {updated} other CPUs loaded the update too");
        }
        online
    }

    fn stop_other_cpus() -> usize {
        smp::stop_others()
    }

    fn stopped_stack_pointer(index: usize) -> Option<usize> {
        let cpu = percpu::get(index).filter(|cpu| cpu.stopped.load(Ordering::Acquire))?;
        Some(cpu.stopped_sp.load(Ordering::Relaxed))
    }

    fn stopped_trace(index: usize, out: &mut [usize]) -> usize {
        let Some(cpu) = percpu::get(index).filter(|cpu| cpu.stopped.load(Ordering::Acquire)) else {
            return 0;
        };
        let frames = cpu.stopped_at.iter().map(|slot| slot.load(Ordering::Relaxed));
        let mut len = 0;
        for (out, address) in out.iter_mut().zip(frames.take_while(|&address| address != 0)) {
            *out = address;
            len += 1;
        }
        len
    }

    fn cpu_place(index: usize) -> Option<CpuPlace> {
        smp::place(index)
    }
}

impl InterruptController for Arch {
    fn name() -> &'static str {
        apic::mode_name()
    }

    fn send_ipi(cpu: usize, ipi: Ipi) {
        let Some(target) = percpu::get(cpu) else { return };
        let vector = match ipi {
            Ipi::Ping => interrupts::VECTOR_PING,
            Ipi::Reschedule => interrupts::VECTOR_RESCHEDULE,
        };
        apic::send_fixed(target.apic_id.load(Ordering::Relaxed), vector);
    }

    fn pings_received(cpu: usize) -> u64 {
        percpu::get(cpu).map_or(0, |c| c.pings.load(Ordering::Relaxed))
    }

    fn ipis_sent(cpu: usize) -> u64 {
        percpu::get(cpu).map_or(0, |c| c.ipis_sent.load(Ordering::Relaxed))
    }
}

impl radix_hal::Standstill for Arch {
    fn can_stand_still() -> bool {
        true
    }

    fn ask_standstill(gather_ns: u64, most_ns: u64) -> u32 {
        standstill::ask(gather_ns, most_ns)
    }

    fn give_up_standstill(round: u32) {
        standstill::give_up(round);
    }

    fn standstill_gathers() -> bool {
        standstill::gathers()
    }

    fn leads_standstill() -> bool {
        standstill::leads()
    }

    fn join_standstill(anyway: bool) -> bool {
        standstill::join(anyway)
    }

    fn is_standstill_over(round: u32) -> bool {
        standstill::is_over(round)
    }
}

impl Timer for Arch {
    fn now_ns() -> u64 {
        time::now_ns()
    }

    fn tick_hz() -> u32 {
        time::tick_hz()
    }

    fn ticks(cpu: usize) -> u64 {
        percpu::get(cpu).map_or(0, |c| c.ticks.load(Ordering::Relaxed))
    }

    fn delay_us(us: u64) {
        time::delay_us(us);
    }

    fn set_timer_handler(handler: fn(bool)) {
        time::set_handler(handler);
    }

    fn set_deadline(deadline_ns: u64) {
        time::set_deadline(deadline_ns);
    }

    fn put_off_deadline(deadline_ns: u64) {
        time::put_off_deadline(deadline_ns);
    }

    fn tick_pause(until_ns: u64, at_once: bool) {
        time::tick_pause(until_ns, at_once);
    }

    fn tick_resume() -> bool {
        time::tick_resume()
    }

    fn next_interrupt_ns() -> u64 {
        time::next_interrupt_ns()
    }

    fn timer_writes(cpu: usize) -> u64 {
        time::writes(cpu)
    }

    fn timer_mode() -> &'static str {
        time::mode_name()
    }

    fn wall_clock_ns() -> Option<u64> {
        rtc::WALL_CLOCK.read(time::now_ns())
    }

    fn wall_clock_ns_without_waiting() -> Option<u64> {
        rtc::WALL_CLOCK.read_without_waiting(time::now_ns())
    }

    fn set_wall_clock_ns(ns: u64) {
        rtc::WALL_CLOCK.set(time::now_ns(), ns);
    }

    fn slew_wall_clock(delta_ns: i64) -> Option<i64> {
        rtc::WALL_CLOCK.slew(time::now_ns(), delta_ns)
    }

    fn wall_clock_slew_ns() -> i64 {
        rtc::WALL_CLOCK.slew_left(time::now_ns())
    }

    fn clock_page() -> Option<u64> {
        time::clock_page()
    }

    fn stood_ns() -> u64 {
        rtc::WALL_CLOCK.stood_ns()
    }

    fn rtc_seconds() -> Option<u64> {
        rtc::seconds()
    }

    fn write_rtc(seconds: u64) -> bool {
        rtc::write(seconds)
    }
}

impl Devices for Arch {
    fn acpi_processor_id(cpu: usize) -> Option<u32> {
        smp::acpi_uid(cpu)
    }

    fn set_idle_states(states: &[radix_hal::FirmwareState]) -> usize {
        idle::set(states)
    }

    fn set_performance_states(states: &[radix_pstate::firmware::State], limit: usize) -> usize {
        pstate::set_firmware(states, limit)
    }

    fn pci_segments(found: &mut dyn FnMut(PciSegment)) {
        let Some(mcfg) = acpi::get().and_then(|acpi| acpi.mcfg.as_ref()) else { return };
        for window in radix_acpi::mcfg_entries(mcfg) {
            found(PciSegment {
                base: window.base,
                segment: window.segment,
                first_bus: window.start_bus,
                last_bus: window.end_bus,
            });
        }
    }

    fn firmware_table(signature: &[u8; 4]) -> Option<&'static [u8]> {
        let acpi = acpi::get()?;
        let table = match signature {
            b"MCFG" => &acpi.mcfg,
            b"HEST" => &acpi.hest,
            b"BERT" => &acpi.bert,
            b"EINJ" => &acpi.einj,
            _ => return None,
        };
        table.as_ref().map(|sdt| sdt.bytes)
    }

    fn map_device(phys: u64, len: usize) -> Option<radix_hal::Mmio> {
        devices::map(phys, len)
    }

    fn pci_bus_answers(phys: u64) -> bool {
        devices::pci_bus_answers(phys)
    }

    fn numa_node_of_domain(domain: u32) -> Option<u8> {
        memory::numa_node_of_domain(domain)
    }

    fn alloc_dma(
        source: radix_hal::PciAddress,
        pages: usize,
        below_4g: bool,
    ) -> Option<radix_hal::Dma> {
        devices::alloc_dma(source, pages, below_4g)
    }

    fn isolate(source: radix_hal::PciAddress) -> bool {
        iommu::isolate(source)
    }

    fn map_dma(source: radix_hal::PciAddress, frames: &[(u64, u32)]) -> bool {
        iommu::map(source, frames)
    }

    fn unmap_dma(source: radix_hal::PciAddress, frames: &[(u64, u32)]) {
        iommu::unmap(source, frames);
    }

    fn alloc_cache_page() -> Option<radix_hal::Page> {
        devices::alloc_cache_page()
    }

    fn isa_dma_buffer() -> Option<(u64, usize)> {
        memory::isa_dma_region().map(|start| (start, memory::ISA_DMA_SIZE as usize))
    }

    fn allocate_interrupt(
        source: radix_hal::PciAddress,
        handler: fn(usize),
        arg: usize,
    ) -> Option<(u32, radix_hal::MsiMessage)> {
        devices::allocate(Some(source), 0, handler, arg)
    }

    fn allocate_interrupt_at(
        source: radix_hal::PciAddress,
        cpu: usize,
        handler: fn(usize),
        arg: usize,
    ) -> Option<(u32, radix_hal::MsiMessage)> {
        devices::allocate(Some(source), cpu, handler, arg)
    }

    fn free_interrupt(vector: u32) {
        devices::free(vector);
    }

    fn interrupt_count(vector: u32) -> u64 {
        devices::count(vector)
    }

    fn route_interrupt(
        gsi: u32,
        level: bool,
        active_low: bool,
        handler: fn(usize),
        arg: usize,
    ) -> Option<u32> {
        let (vector, _) = devices::allocate(None, 0, handler, arg)?;
        let destination = smp::info(0).map_or(0, |cpu| cpu.hardware_id);
        if apic::route_gsi(gsi, level, active_low, vector as u8, destination).is_none() {
            devices::free(vector);
            return None;
        }
        Some(vector)
    }

    fn mask_interrupt(gsi: u32, masked: bool) {
        apic::set_gsi_masked(gsi, masked);
    }

    fn route_isa_interrupt(irq: u8, handler: fn(usize), arg: usize) -> Option<(u32, u32)> {
        devices::route_isa(irq, handler, arg)
    }

    fn start_keyboard(byte: fn(u8)) -> Option<&'static str> {
        i8042::start(byte)
    }

    fn keyboard_send(byte: u8) -> bool {
        i8042::send(byte)
    }

    fn start_mouse_port(byte: fn(u8)) -> Option<&'static str> {
        i8042::start_aux(byte)
    }

    fn mouse_send(byte: u8) -> bool {
        i8042::send_to_mouse(byte)
    }

    fn start_serial_line(byte: fn(u8)) -> Option<&'static str> {
        serial::start_line(byte)
    }

    fn serial_line_open(open: bool) {
        serial::line_open(open);
    }

    fn serial_line_log_always() {
        serial::log_always();
    }

    fn serial_line_send(bytes: &[u8]) -> usize {
        serial::line_send(bytes)
    }

    fn serial_line_set(divisor: u16, control: u8) {
        serial::line_set(divisor, control);
    }

    fn firmware_console() -> Option<radix_hal::FirmwareConsole> {
        acpi::firmware_console()
    }

    fn firmware_boot_times() -> Option<radix_hal::FirmwareBootTimes> {
        acpi::firmware_boot_times()
    }

    fn start_power_button(pressed: fn()) -> Option<&'static str> {
        sci::start(pressed)
    }

    fn find_watchdog() -> Option<radix_hal::Watchdog> {
        watchdog::find()
    }

    fn watchdog_start(seconds: u32) -> u32 {
        watchdog::start(seconds)
    }

    fn watchdog_pet() {
        watchdog::pet();
    }

    fn watchdog_stop() {
        watchdog::stop();
    }

    fn find_smbus(wait: fn(u64)) -> Option<radix_hal::PciAddress> {
        smbus::find(wait)
    }

    fn smbus_transfer(
        address: u8,
        transfer: radix_hal::SmbusTransfer,
    ) -> Result<u16, radix_hal::SmbusError> {
        smbus::run(address, transfer)
    }

    fn smbus_name(out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        smbus::name(out)
    }

    fn microcode_report(out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        microcode::report(out)
    }

    fn ec_read(port: u16) -> u8 {
        ec::read(port)
    }

    fn ec_write(port: u16, value: u8) {
        ec::write(port, value);
    }

    fn device_port_read(port: u16, size: u8) -> u32 {
        // SAFETY: the caller keeps to the I/O BAR of a function it drives;
        // reading a device's register touches no memory the kernel owns.
        unsafe {
            match size {
                1 => u32::from(io::inb(port)),
                2 => u32::from(io::inw(port)),
                _ => io::inl(port),
            }
        }
    }

    fn device_port_write(port: u16, size: u8, value: u32) {
        // A device reads the memory written before it is told to look.
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: as for `device_port_read`; the memory the device may then
        // read or write by DMA is its own, which the caller gave it.
        unsafe {
            match size {
                1 => io::outb(port, value as u8),
                2 => io::outw(port, value as u16),
                _ => io::outl(port, value),
            }
        }
    }
}

impl radix_hal::Hyperv for Arch {
    fn hyperv_start(sint: u8, handler: fn(usize), arg: usize) -> Option<radix_hal::Synic> {
        hyperv::start(sint, handler, arg)
    }

    fn hyperv_post_message(input: u64) -> u16 {
        hyperv::post_message(input)
    }

    fn hyperv_signal_event(connection: u32) -> u16 {
        hyperv::signal_event(connection)
    }

    fn hyperv_end_of_message() {
        hyperv::end_of_message();
    }

    fn hyperv_alloc(pages: usize) -> Option<radix_hw::Dma> {
        hyperv::alloc(pages)
    }
}

impl radix_hal::Vmware for Arch {
    fn vmware_signature() -> bool {
        vmware::signature()
    }

    fn vmware_call(regs: &mut radix_hal::vmware::Regs) {
        vmware::call(regs);
    }

    fn vmware_send(regs: &mut radix_hal::vmware::Regs, bytes: &[u8]) {
        vmware::send(regs, bytes);
    }

    fn vmware_receive(regs: &mut radix_hal::vmware::Regs, bytes: &mut [u8]) {
        vmware::receive(regs, bytes);
    }
}

impl Aml for Arch {
    fn acpi_rsdp() -> Option<u64> {
        firmware::rsdp()
    }

    fn idles_in_s0() -> bool {
        acpi::get().and_then(|acpi| acpi.fadt).is_some_and(|fadt| fadt.idles_in_s0)
    }

    fn keeps_pcie_links() -> bool {
        acpi::get().and_then(|acpi| acpi.fadt).is_some_and(|fadt| fadt.keeps_pcie_links)
    }

    fn map_firmware(phys: u64, len: usize) -> Option<usize> {
        firmware::map(phys, len)
    }

    fn unmap_firmware(virt: usize, len: usize) {
        firmware::unmap(virt, len);
    }

    fn watch_generation_id(phys: u64) -> Result<(), &'static str> {
        generation::watch(phys)
    }

    fn read_port(port: u16, width: u8) -> u32 {
        firmware::read_port(port, width)
    }

    fn write_port(port: u16, width: u8, value: u32) {
        firmware::write_port(port, width, value);
    }

    fn start_firmware_interrupt(irq: u32, handler: fn()) -> bool {
        firmware::start_interrupt(irq, handler)
    }

    fn stop_firmware_interrupt() {
        firmware::stop_interrupt();
    }
}

impl Threads for Arch {
    type Context = thread::Context;

    fn adopt_current() -> Option<Self::Context> {
        thread::Context::adopt_current()
    }

    fn new_context(entry: fn(usize) -> !, arg: usize, stack_pages: usize) -> Option<Self::Context> {
        thread::Context::new(entry, arg, stack_pages)
    }

    fn switch(from: &Self::Context, to: &Self::Context) {
        thread::Context::switch(from, to);
    }

    fn is_running(context: &Self::Context) -> bool {
        context.is_running()
    }

    fn stack(context: &Self::Context) -> Range<usize> {
        context.stack()
    }

    fn set_preempt_handler(handler: fn()) {
        interrupts::set_preempt_handler(handler);
    }

    fn extended_state() -> &'static str {
        fpu::describe()
    }

    fn self_test_fill_vectors(seed: u64) {
        thread::claim_extended();
        fpu::fill(seed);
    }

    fn self_test_vectors_hold(seed: u64) -> bool {
        fpu::holds(seed)
    }
}

impl PageTable for Arch {
    fn translate(virt: usize) -> Option<u64> {
        paging::translate(virt)
    }

    fn read(virt: usize, buf: &mut [u8]) -> bool {
        paging::read(virt, buf)
    }

    fn kernel_slide() -> u64 {
        kaslr::slide()
    }

    fn describe(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
        let (places, moved) = kaslr::statistics();
        let (map_places, window_places) = memory::layout_places();
        if let Some(state) = entry::SECURE_BOOT.get() {
            let on = if state.read_failed {
                "not read by the startup stub"
            } else if state.on {
                "on"
            } else {
                "off"
            };
            let mode = if state.setup_mode {
                ", setup mode"
            } else if state.deployed_mode {
                ", deployed mode"
            } else {
                ""
            };
            line(format_args!("Secure Boot: {on}{mode}"));
        }
        line(format_args!("Random: {}", random::Summary));
        match kaslr::status() {
            kaslr::Status::On => line(format_args!(
                "KASLR: kernel moved by {:#x} (one of {places} places, {moved} addresses \
                 patched); direct map one of {map_places} places, mapping window one of \
                 {window_places}",
                kaslr::slide()
            )),
            kaslr::Status::Disabled => line(format_args!("KASLR: off (nokaslr)")),
            kaslr::Status::NoTable => line(format_args!(
                "KASLR: kernel not moved, the image has no relocation table; direct map one of \
                 {map_places} places, mapping window one of {window_places}"
            )),
            kaslr::Status::NoRoom => line(format_args!(
                "KASLR: kernel not moved, the image is too large; direct map one of \
                 {map_places} places, mapping window one of {window_places}"
            )),
        }
        line(format_args!(
            "Layout: kernel at {:#x}, direct map at {:#x}, mapping window at {:#x}",
            memory::kernel_base() + (1 << 20),
            memory::direct_map(),
            memory::window()
        ));
        paging::describe(line);
    }

    fn map_area(pages: usize) -> Option<usize> {
        paging::map_area(pages).ok()
    }

    fn unmap_area(virt: usize, pages: usize) {
        paging::unmap_area(virt, pages);
    }

    fn self_test_tlb(on_others: &dyn Fn(fn())) -> Result<(), &'static str> {
        space::self_test(on_others)
    }

    fn shootdowns(cpu: usize) -> Shootdowns {
        percpu::get(cpu).map_or(Shootdowns::default(), |c| Shootdowns {
            wait_ns: c.shootdown_wait_ns.load(Ordering::Relaxed),
            left: c.shootdowns_left.load(Ordering::Relaxed),
        })
    }
}

impl UserMode for Arch {
    type Space = space::UserSpace;
    type Shared = user::Shared;
    type UserRegisters = user::UserRegisters;

    const USER_TOP: u64 = user::USER_TOP;

    fn new_space() -> Option<Self::Space> {
        space::UserSpace::new()
    }

    fn map_page(
        space: &Self::Space,
        virt: u64,
        phys: u64,
        access: UserAccess,
    ) -> Result<(), MapPageError> {
        assert!(
            (user::USER_START..user::USER_TOP).contains(&virt),
            "{virt:#x} is outside the user half"
        );
        space.space().map_new(virt, phys, space::access(access))
    }

    fn map_pages(
        space: &Self::Space,
        virt: u64,
        phys: u64,
        pages: u64,
        access: UserAccess,
    ) -> Result<(), MapPageError> {
        assert!(
            virt >= user::USER_START && pages <= user::USER_TOP.saturating_sub(virt) / memory::PAGE,
            "{pages} pages at {virt:#x} go outside the user half"
        );
        space.space().map_run(virt, phys, pages, space::access(access))
    }

    fn map_device_page(space: &Self::Space, virt: u64, phys: u64) -> Result<(), MapPageError> {
        assert!(
            (user::USER_START..user::USER_TOP).contains(&virt),
            "{virt:#x} is not in the user half"
        );
        space.space().map_uncached(virt, phys)
    }

    fn split_pages(space: &Self::Space, at: u64) -> Result<(), MapPageError> {
        space.space().split(at)
    }

    fn unmap_page(space: &Self::Space, virt: u64) -> Option<u64> {
        if virt >= user::USER_TOP {
            return None;
        }
        space.space().unmap(virt)
    }

    fn query_page(space: &Self::Space, virt: u64) -> Option<(u64, UserAccess)> {
        if virt >= user::USER_TOP {
            return None;
        }
        space.space().query(virt).map(|(phys, access)| (phys, space::user_access(access)))
    }

    fn query_entry(space: &Self::Space, virt: u64) -> Option<(u64, Option<UserAccess>)> {
        if virt >= user::USER_TOP {
            return None;
        }
        space.space().entry(virt).map(|(phys, access)| (phys, access.map(space::user_access)))
    }

    fn frames(
        space: &Self::Space,
        start: u64,
        end: u64,
        write: bool,
        each: &mut impl FnMut(u64) -> bool,
    ) {
        space.space().frames(start, end.min(user::USER_TOP), write, each);
    }

    fn scan(
        space: &Self::Space,
        start: u64,
        end: u64,
        forget: bool,
        each: &mut impl FnMut(u64, Scanned) -> bool,
    ) {
        space.space().scan(start, end, forget, each);
    }

    fn swap_out(space: &Self::Space, virt: u64, phys: u64, slot: u64) -> bool {
        virt < user::USER_TOP && space.space().swap_out(virt, phys, slot, true)
    }

    fn swap_pages() -> u64 {
        speculation::swap_pages()
    }

    fn retire_page(space: &Self::Space, virt: u64, phys: u64, slot: u64) -> bool {
        virt < user::USER_TOP && space.space().swap_out(virt, phys, slot, false)
    }

    fn migrate_page(space: &Self::Space, virt: u64, from: u64, to: u64) -> bool {
        virt < user::USER_TOP && space.space().migrate(virt, from, to)
    }

    fn set_swapped(
        space: &Self::Space,
        virt: u64,
        slot: u64,
        written: bool,
    ) -> Result<(), MapPageError> {
        assert!(
            (user::USER_START..user::USER_TOP).contains(&virt),
            "{virt:#x} is outside the user half"
        );
        space.space().set_swapped(virt, slot, written)
    }

    fn swapped(space: &Self::Space, virt: u64) -> Option<u64> {
        if virt >= user::USER_TOP {
            return None;
        }
        space.space().swapped(virt)
    }

    fn clear_swapped(space: &Self::Space, start: u64, end: u64, each: &mut impl FnMut(u64)) {
        space.space().clear_swapped(start, end.min(user::USER_TOP), each);
    }

    fn holdings(
        space: &Self::Space,
        start: u64,
        end: u64,
        each: &mut impl FnMut(u64, Holding) -> bool,
    ) {
        space.space().holdings(start, end.min(user::USER_TOP), each);
    }

    fn mark_written(space: &Self::Space, virt: u64) {
        if virt < user::USER_TOP {
            space.space().mark_written(virt);
        }
    }

    fn clear_written(space: &Self::Space, start: u64, end: u64) {
        space.space().clear_written(start, end.min(user::USER_TOP));
    }

    fn set_entry(
        space: &Self::Space,
        virt: u64,
        phys: u64,
        access: Option<UserAccess>,
        upgrade: bool,
    ) -> Result<(), MapPageError> {
        assert!(
            (user::USER_START..user::USER_TOP).contains(&virt),
            "{virt:#x} is outside the user half"
        );
        space.space().set(virt, phys, access.map(space::access), upgrade)
    }

    fn empty_pages(space: &Self::Space, start: u64, count: u32) -> u64 {
        assert!(
            (user::USER_START..user::USER_TOP).contains(&start),
            "{start:#x} is outside the user half"
        );
        space.space().empty(start, count)
    }

    fn fill_pages(
        space: &Self::Space,
        start: u64,
        frames: &[u64],
        pages: u64,
        access: UserAccess,
    ) -> u64 {
        assert!(
            (user::USER_START..user::USER_TOP).contains(&start),
            "{start:#x} is outside the user half"
        );
        space.space().fill(start, frames, pages, space::access(access))
    }

    fn edit_pages(
        space: &Self::Space,
        start: u64,
        end: u64,
        decide: &mut impl FnMut(u64, u64, Option<UserAccess>) -> PageEdit,
        released: &mut impl FnMut(u64),
    ) {
        let end = end.min(user::USER_TOP);
        if start >= end {
            return;
        }
        let mut decide = |virt, phys, access: Option<paging::Access>| match decide(
            virt,
            phys,
            access.map(space::user_access),
        ) {
            PageEdit::Keep => space::Edit::Keep,
            PageEdit::Set(access) => space::Edit::Set(access.map(space::access)),
            PageEdit::Clear => space::Edit::Clear,
        };
        space.space().edit(start, end, &mut decide, released);
    }

    fn copy_pages(
        from: &Self::Space,
        to: &Self::Space,
        start: u64,
        end: u64,
        decide: &mut impl FnMut(u64, u64, Option<UserAccess>) -> (PageEdit, Option<Option<UserAccess>>),
    ) -> Result<(), u64> {
        let end = end.min(user::USER_TOP);
        if start >= end {
            return Ok(());
        }
        let mut decide = |virt, phys, access: Option<paging::Access>| {
            let (edit, copy) = decide(virt, phys, access.map(space::user_access));
            let edit = match edit {
                PageEdit::Keep => space::Edit::Keep,
                PageEdit::Set(access) => space::Edit::Set(access.map(space::access)),
                PageEdit::Clear => space::Edit::Clear,
            };
            (edit, copy.map(|access| access.map(space::access)))
        };
        from.space().copy_into(to.space(), start, end, &mut decide)
    }

    fn move_pages(space: &Self::Space, from: u64, to: u64, pages: u64) -> Result<(), MapPageError> {
        space.space().move_entries(from, to, pages.saturating_mul(memory::PAGE))
    }

    fn free_page_tables(space: &Self::Space) {
        space.space().free_empty_tables();
    }

    fn attach_space(context: &Self::Context, space: &Self::Space) -> bool {
        context.attach_space(space)
    }

    fn set_thread_pointer(context: &Self::Context, base: u64) {
        context.set_thread_pointer(base);
    }

    fn enter_user(entry: u64, stack_top: u64, arg: u64) -> ! {
        user::enter_user(entry, stack_top, arg)
    }

    fn set_user_fault_handler(handler: fn(&UserFault)) {
        user::set_fault_handler(handler);
    }

    fn set_user_page_handler(handler: fn(u64, bool) -> bool) {
        user::set_page_handler(handler);
    }

    fn user_registers() -> Option<Self::UserRegisters> {
        user::user_registers()
    }

    fn set_results(regs: &mut Self::UserRegisters, results: &SyscallRegs) {
        regs.set_results(results);
    }

    fn set_stack_pointer(regs: &mut Self::UserRegisters, sp: u64) {
        regs.rsp = sp;
    }

    fn thread_pointer(regs: &Self::UserRegisters) -> u64 {
        regs.fs_base
    }

    fn frame_registers(regs: &Self::UserRegisters) -> [u64; 3] {
        [regs.rip, regs.rsp, regs.rbp]
    }

    fn enter_user_registers(regs: &Self::UserRegisters) -> ! {
        user::enter_user_registers(regs)
    }

    fn copy_extended_state(context: &Self::Context) {
        context.copy_extended_state();
    }

    fn parked_registers(context: &Self::Context) -> Option<Self::UserRegisters> {
        user::parked_registers(context)
    }

    fn fresh_registers(entry: u64, stack_top: u64, arg: u64) -> Option<Self::UserRegisters> {
        Some(user::fresh_registers(entry, stack_top, arg))
    }

    fn registers_to_words(regs: &Self::UserRegisters, words: &mut [u64]) -> usize {
        user::registers_to_words(regs, words)
    }

    fn registers_from_words(words: &[u64]) -> Option<Self::UserRegisters> {
        user::registers_from_words(words)
    }

    fn extended_components() -> u64 {
        fpu::components()
    }

    fn extended_image_size() -> usize {
        fpu::image_size()
    }

    fn extended_image(context: &Self::Context, into: &mut [u8]) -> usize {
        context.extended_image(into)
    }

    fn set_extended_image(
        context: &Self::Context,
        image: &[u8],
    ) -> Result<(), radix_hal::ExtendedError> {
        context.set_extended_image(image)
    }

    fn enter_user_restored(regs: &Self::UserRegisters) -> ! {
        user::enter_user_restored(regs)
    }

    fn user_stack_pointer() -> u64 {
        user::user_stack_pointer()
    }

    fn user_instruction_pointer() -> u64 {
        user::user_instruction_pointer()
    }

    fn push_signal_frame(frame: &SignalFrame<'_>) -> bool {
        user::push_signal_frame(frame)
    }

    fn signal_frame_size() -> u64 {
        user::signal_frame_size()
    }

    fn hardware_capabilities() -> u64 {
        u64::from(cpu::cpuid(1, 0).edx)
    }

    fn pop_signal_frame(context: u64, regs: &mut SyscallRegs) -> Option<u64> {
        user::pop_signal_frame(context, regs)
    }

    fn restart_syscall(original: &SyscallRegs) {
        user::restart_syscall(original);
    }

    fn copy_from_user(dst: &mut [u8], src: u64) -> bool {
        user::copy_from_user(dst, src)
    }

    fn copy_to_user(dst: u64, src: &[u8]) -> bool {
        user::copy_to_user(dst, src)
    }

    fn copy_user_to_frames(phys: u64, src: u64, len: usize) -> bool {
        user::copy_user_to_frames(phys, src, len)
    }

    fn copy_frames_to_user(dst: u64, phys: u64, len: usize) -> bool {
        user::copy_frames_to_user(dst, phys, len)
    }

    fn user_compare_exchange(address: u64, expected: u32, new: u32) -> Option<u32> {
        user::compare_exchange(address, expected, new)
    }

    fn new_shared(pages: usize) -> Option<Self::Shared> {
        user::Shared::new(pages)
    }

    fn shared_phys(shared: &Self::Shared, page: usize) -> u64 {
        shared.phys(page)
    }

    fn shared_load(shared: &Self::Shared, offset: usize) -> u32 {
        shared.load(offset)
    }

    fn shared_store(shared: &Self::Shared, offset: usize, value: u32) {
        shared.store(offset, value);
    }

    fn shared_read(shared: &Self::Shared, offset: usize, dst: &mut [u8]) {
        shared.read(offset, dst);
    }

    fn shared_write(shared: &Self::Shared, offset: usize, src: &[u8]) {
        shared.write(offset, src);
    }

    fn zero_frames(phys: u64, pages: u64) {
        user::zero_frames(phys, pages);
    }

    fn write_frames(phys: u64, src: &[u8]) {
        user::write_frames(phys, src);
    }

    fn copy_frame(dst: u64, src: u64) {
        user::copy_frame(dst, src);
    }

    fn read_frames(phys: u64, dst: &mut [u8]) {
        user::read_frames(phys, dst);
    }

    fn read_frames_in_order(phys: u64, dst: &mut [u8]) {
        user::read_frames_in_order(phys, dst);
    }

    fn cycle_counter_hz() -> u64 {
        time::calibration().map_or(0, |c| c.tsc_hz)
    }

    fn describe_user_mode(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
        user::describe(line);
    }
}

/// Physical address of the crash log region, or 0.
static CRASH_LOG: AtomicU64 = AtomicU64::new(0);
static CRASH_LOG_TAKEN: AtomicBool = AtomicBool::new(false);

fn set_crash_log_region(phys: u64) {
    CRASH_LOG.store(phys, Ordering::Relaxed);
}

/// Logs what the boot CPU is.
fn log_cpu() {
    let mut brand = [0u8; 48];
    let vendor = cpu::vendor();
    let (family, model, stepping) = cpu::family_model_stepping();
    let mut revision = radix_klog::TextBuf::<40>::new();
    if microcode::supported() {
        use core::fmt::Write;
        let _ = write!(revision, ", microcode revision {:#x}", microcode::revision());
    }
    radix_klog::info!(
        "CPU: {} ({}, family {family:#x}, model {model:#x}, stepping {stepping}{revision}){}",
        cpu::brand(&mut brand),
        core::str::from_utf8(&vendor).unwrap_or("unknown vendor"),
        if cpu::feature::hypervisor() { ", under a hypervisor" } else { "" }
    );
}

unsafe extern "C" {
    static __ksyms_start: u8;
    static __ksyms_end: u8;
}

impl Platform for Arch {
    fn init(params: &BootParams) {
        let flags = CommandLine::new(params.command_line);
        log_cpu();
        mce::init_boot_cpu(flags.value("mce") == Some("off"));
        let acpi = match acpi::init(entry::RSDP_COPY.get().copied()) {
            Ok(acpi) => Some(acpi),
            Err(err) => {
                radix_klog::warn!("ACPI: {err}; using one CPU and legacy timers");
                None
            }
        };
        acpi::describe(&mut |line| radix_klog::info!("{line}"));
        // Before the frame allocator takes the memory the map calls free.
        smbios::init(entry::EFI_SYSTEM_TABLE.get().copied());
        let madt = acpi.and_then(|acpi| acpi.madt.as_ref());

        apic::disable_pics();
        apic::init(madt, !flags.has("nox2apic"));
        smp::discover_cpus();
        // Before the other CPUs start and before any program runs.
        speculation::init(&flags);
        memory::start_frame_allocator(
            acpi.and_then(|acpi| acpi.srat.as_ref()),
            acpi.and_then(|acpi| acpi.slit.as_ref()),
        );
        // The firmware's page table and stack come from the allocator.
        efi::init(entry::EFI_SYSTEM_TABLE.get().copied(), entry::EFI_MEMORY_MAP.get().copied());
        if let Some(report) = memory::handover() {
            let nodes = radix_mm::FRAMES.nodes();
            let plural = |count: usize| if count == 1 { "" } else { "s" };
            radix_klog::info!(
                "Memory: frame allocator took {} region{} on {} NUMA node{}, {} MiB free; {} KiB \
                 of frame records",
                report.regions,
                plural(report.regions),
                nodes,
                plural(nodes),
                (report.free_frames * memory::PAGE) >> 20,
                report.record_bytes / 1024
            );
            if report.skipped_bytes > 0 {
                radix_klog::warn!(
                    "Memory: {} MiB of RAM left out: too many regions",
                    report.skipped_bytes >> 20
                );
            }
        }
        apic::init_cpu(madt, smp::acpi_uid(0));
        mce::init_cpu_interrupt();
        kvm::init_cpu();
        if let Some(madt) = madt {
            apic::init_ioapics(madt);
        }
        let (version, lvts) = apic::version();
        radix_klog::info!(
            "APIC: {} mode, local APIC at {:#x} (version {version:#x}, {} LVT entries), boot CPU \
             APIC ID {}{}",
            apic::mode_name(),
            apic::phys_base(),
            lvts + 1,
            apic::id(),
            if apic::pv_eoi() { ", paravirtual EOI" } else { "" }
        );
        if kvm::pv_tlb_flush() {
            radix_klog::info!(
                "KVM: steal time and paravirtual TLB flush (shootdowns send no IPI to a virtual \
                 CPU the host has stopped)"
            );
        }
        apic::ioapics(|io| {
            radix_klog::info!(
                "APIC: I/O APIC {} at {:#x}, version {:#x}, {} inputs from GSI {} (all masked)",
                io.id,
                io.address,
                io.version,
                io.inputs,
                io.gsi_base
            );
        });

        time::calibrate(
            acpi.and_then(|acpi| acpi.hpet.as_ref()),
            acpi.and_then(|acpi| acpi.fadt.as_ref()),
        );
        if let Some(c) = time::calibration() {
            radix_klog::info!(
                "Time: TSC at {}.{:03} MHz ({}){}; APIC timer input {}.{:03} MHz; tick {} Hz",
                c.tsc_hz / 1_000_000,
                c.tsc_hz / 1_000 % 1_000,
                if c.tsc_from_cpuid {
                    "from CPUID"
                } else {
                    match c.reference {
                        "HPET" => "measured against the HPET",
                        "ACPI PM timer" => "measured against the ACPI PM timer",
                        "Hyper-V" => "from Hyper-V",
                        "Hyper-V reference counter" => {
                            "measured against Hyper-V's reference counter"
                        }
                        _ => "measured against the 8254 PIT",
                    }
                },
                if c.invariant { ", invariant" } else { "" },
                c.apic_timer_hz / 1_000_000,
                c.apic_timer_hz / 1_000 % 1_000,
                time::TICK_HZ
            );
        }
        time::start_tick();
        rtc::init(acpi.and_then(|acpi| acpi.fadt.as_ref()).map_or(0, |fadt| fadt.century));
        time::set_cpu_number(percpu::current_index());
        time::share_clock();
        idle::init(flags.value("idle"), flags.value("max_cstate"));
        // Before any driver starts a device.
        iommu::init(flags.value("iommu") == Some("off"));
    }

    fn current_fault() -> Option<Fault> {
        *percpu::current().fault.lock()
    }

    fn set_breakpoint_handler(handler: fn(&Fault)) {
        interrupts::set_breakpoint_handler(handler);
    }

    fn set_nmi_handler(handler: fn() -> bool) {
        interrupts::set_nmi_handler(handler);
    }

    fn reset() -> ! {
        power::reset()
    }

    fn power_off() {
        power::power_off();
    }

    fn console_read() -> Option<u8> {
        serial::read()
    }

    fn key_pressed() -> bool {
        power::key_pressed()
    }

    fn take_crash_log_region() -> Option<&'static mut [u8]> {
        let phys = CRASH_LOG.load(Ordering::Relaxed);
        if phys == 0 || CRASH_LOG_TAKEN.swap(true, Ordering::AcqRel) {
            return None;
        }
        let virt = memory::phys_to_virt(phys);
        // SAFETY: the region is usable RAM (so the direct map covers it),
        // it was reserved before the frame allocator started, and the swap
        // above makes this the only reference ever handed out.
        Some(unsafe {
            core::slice::from_raw_parts_mut(virt as *mut u8, memory::CRASH_LOG_SIZE as usize)
        })
    }

    fn emulator_exit(success: bool) {
        power::emulator_exit(success);
    }

    fn describe_firmware(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
        acpi::describe(line);
    }

    fn smbios() -> Option<radix_hal::Smbios> {
        smbios::get()
    }

    fn has_debug_console() -> bool {
        serial::carries_log()
    }

    fn console_write(text: &str) {
        serial::write(text);
    }

    fn kernel_symbols() -> &'static [u8] {
        // SAFETY: the linker script reserves `.ksyms` between these two
        // symbols in the read-only part of the image, which is mapped for
        // the kernel's whole life; `ob build` fills it before booting and
        // nothing writes it afterwards.
        unsafe {
            let start = &raw const __ksyms_start;
            let len = (&raw const __ksyms_end as usize) - (start as usize);
            core::slice::from_raw_parts(start, len)
        }
    }

    #[inline(never)]
    fn self_test_msr() -> Option<Result<Option<u64>, &'static str>> {
        Some(cpu::self_test_rdmsr_safe())
    }

    fn firmware_variable(
        vendor: &[u8; 16],
        name: &[u16],
        data: &mut [u8],
    ) -> Result<(u32, usize), radix_hal::VariableError> {
        efi::variable(vendor, name, data)
    }

    fn set_firmware_variable(
        vendor: &[u8; 16],
        name: &[u16],
        attributes: u32,
        data: &[u8],
    ) -> Result<(), radix_hal::VariableError> {
        efi::set_variable(vendor, name, attributes, data)
    }

    fn next_firmware_variable(
        vendor: &mut [u8; 16],
        name: &mut [u16],
    ) -> Result<usize, radix_hal::VariableError> {
        efi::next_variable(vendor, name)
    }

    fn firmware_variable_space(
        attributes: u32,
    ) -> Result<radix_hal::VariableSpace, radix_hal::VariableError> {
        efi::variable_space(attributes)
    }

    // Not inlined, so that the fault's backtrace names it.
    #[inline(never)]
    fn self_test_fault(test: FaultTest) -> &'static str {
        radix_klog::tracepoint!("selftest.fault");
        match test {
            FaultTest::Unmapped => {
                // SAFETY: deliberately writes to an address that is never
                // mapped; the page fault handler panics and never returns.
                unsafe {
                    core::arch::asm!(
                        "mov qword ptr [{}], 0x5a",
                        in(reg) 0xdead_0000usize,
                        options(nostack)
                    );
                }
                panic!("self-test fault: the write to an unmapped address did not fault")
            }
            FaultTest::UserCode => {
                if !paging::SMEP.load(Ordering::Relaxed) {
                    return "this CPU has no SMEP";
                }
                let page = paging::map_user_test_page(true);
                // SAFETY: deliberately calls a `ret` instruction in a user
                // page; SMEP makes the fetch fault, and the page fault
                // handler panics. Were SMEP off, it would just return.
                unsafe { core::arch::asm!("call {}", in(reg) page, clobber_abi("C")) };
                panic!(
                    "self-test fault: running code in a user page did not fault (CR4 {:#x}, \
                     entries {:x?})",
                    cpu::cr4(),
                    paging::walk(page)
                )
            }
            FaultTest::UserData => {
                if !paging::SMAP.load(Ordering::Relaxed) {
                    return "this CPU has no SMAP";
                }
                let page = paging::map_user_test_page(false);
                // SAFETY: deliberately reads a user page; SMAP makes the
                // read fault, and the page fault handler panics.
                let value = unsafe { core::ptr::read_volatile(page as *const u64) };
                panic!(
                    "self-test fault: reading a user page did not fault (read {value:#x}; CR4 \
                     {:#x}, entries {:x?})",
                    cpu::cr4(),
                    paging::walk(page)
                )
            }
        }
    }
}
