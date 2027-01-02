// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Everything the hand-off needs, taken while boot services still run
//! (step 7 of design 3.4): nothing can be allocated after they end.
//!
//! The boot information is written after boot services end, from the final
//! memory map, into pages taken here; so is the map itself. No [`Pages`]
//! value can be held across the end of boot services, so the buffers are
//! [`Kept`] and are written through [`Kept::bytes_mut`].
//!
//! [`Pages`]: efiapi::memory::Pages

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use efiapi::gop::{self, Gop};
use efiapi::handoff::{self, Handoff};
use efiapi::memory::{Kept, MemoryType, PAGE_SIZE, Placement, allocate_pages};
use efiapi::tcg2::{FinalEvents, LogCopy};
use efiapi::{Firmware, acpi, vars};
use startup_image::framebuffer::{self, Framebuffer};
use startup_image::mb2::{self, EfiMap, Module, Parts, SecureBoot};

use crate::load::Loaded;
use crate::map;
use crate::message::{Failure, firmware_call, say};
use crate::own::Own;

/// Descriptors the final map may have more than the map read for its size,
/// for the allocations made in between (design 3.4 step 7).
const EXTRA_DESCRIPTORS: usize = 32;

/// The ACPI 1.0 root pointer's size.
const RSDP_V1_SIZE: usize = 20;

/// What the kernel is told of, apart from the memory map.
pub struct Information {
    command_line: String,
    loader_name: String,
    modules: Vec<(u32, u32, String)>,
    framebuffer: Option<Framebuffer>,
    rsdp_v1: Option<[u8; RSDP_V1_SIZE]>,
    rsdp_v2: Option<Vec<u8>>,
    system_table: u64,
    secure_boot: SecureBoot,
}

impl Information {
    /// The modules as the boot information lists them; built before boot
    /// services end, since a vector cannot be allocated after.
    pub fn modules(&self) -> Vec<Module<'_>> {
        self.modules
            .iter()
            .map(|(start, end, word)| Module { start: *start, end: *end, word })
            .collect()
    }

    /// The parts of the boot information, with the memory map `efi_map`.
    pub fn parts<'a>(&'a self, modules: &'a [Module<'a>], efi_map: EfiMap<'a>) -> Parts<'a> {
        Parts {
            command_line: &self.command_line,
            loader_name: &self.loader_name,
            modules,
            framebuffer: self.framebuffer,
            rsdp_v1: self.rsdp_v1,
            rsdp_v2: self.rsdp_v2.as_deref(),
            system_table: self.system_table,
            efi_map,
            secure_boot: self.secure_boot,
        }
    }
}

/// The word of the module that holds the TPM's event log.
const LOG_MODULE: &str = "tpm-log";

/// The event log's pages, kept, and what appends to them once boot services
/// have ended.
pub struct EventLog {
    pub pages: Kept,
    pub len: usize,
    pub final_events: FinalEvents,
}

/// What is ready for the end of boot services.
pub struct Prepared {
    /// The kernel, its range and the modules, kept allocated.
    pub held: Vec<Kept>,
    /// The event log, whose module is the last of the information's.
    pub log: Option<EventLog>,
    pub handoff: Handoff,
    /// The pages the boot information is written to.
    pub info: Kept,
    /// The pages the final memory map is read into.
    pub map: Kept,
    pub information: Information,
    /// The address of the boot information, for the kernel's EBX.
    pub info_address: u32,
    /// The kernel's entry.
    pub entry: u32,
}

/// Takes the pages and gathers what the kernel is told of.
pub fn prepare(
    firmware: &Firmware,
    own: &Own,
    loaded: Loaded<'_>,
    command_line: String,
    log: Option<LogCopy<'_>>,
) -> Result<Prepared, Failure> {
    let mut information = information(firmware, own, &loaded, command_line);
    if let Some(log) = &log {
        information.modules.push(log_module(log)?);
    }
    let handoff = handoff::prepare(firmware, &segments(&loaded)?)
        .map_err(firmware_call("cannot prepare the hand-off to the kernel"))?;

    let shape = map::snapshot(firmware)?;
    let map_bytes = shape.bytes + EXTRA_DESCRIPTORS * shape.descriptor_size;
    let descriptor_size = u32::try_from(shape.descriptor_size).unwrap_or(u32::MAX);
    let modules = information.modules();
    let sizing = information.parts(&modules, EfiMap { descriptor_size, version: 0, bytes: &[] });
    let taking = firmware_call("cannot take memory for the boot information");
    let info = allocate_pages(
        firmware,
        mb2::size(&sizing, map_bytes).div_ceil(PAGE_SIZE),
        MemoryType::LOADER_DATA,
        Placement::Below(0xFFFF_FFFF),
    )
    .map_err(&taking)?;
    let map = allocate_pages(
        firmware,
        map_bytes.div_ceil(PAGE_SIZE),
        MemoryType::LOADER_DATA,
        Placement::Below(0xFFFF_FFFF),
    )
    .map_err(&taking)?;
    let info_address = u32::try_from(info.address())
        .map_err(|_| Failure::refused("the boot information does not fit below 4 GiB".into()))?;
    let entry = loaded.plan.entry;
    Ok(Prepared {
        held: loaded.keep(),
        log: log.map(|log| EventLog {
            pages: log.pages.keep(),
            len: log.len,
            final_events: log.final_events,
        }),
        handoff,
        info: info.keep(),
        map: map.keep(),
        information,
        info_address,
        entry,
    })
}

/// Where the kernel finds the event log.
fn log_module(log: &LogCopy<'_>) -> Result<(u32, u32, String), Failure> {
    let span = u32::try_from(log.pages.address())
        .ok()
        .and_then(|start| Some((start, start.checked_add(u32::try_from(log.len).ok()?)?)));
    let (start, end) =
        span.ok_or_else(|| Failure::refused("the event log does not fit below 4 GiB".into()))?;
    Ok((start, end, LOG_MODULE.into()))
}

/// The kernel's command line, loader name, modules, screen, ACPI and what
/// the firmware says of Secure Boot.
fn information(
    firmware: &Firmware,
    own: &Own,
    loaded: &Loaded<'_>,
    command_line: String,
) -> Information {
    let version = own.about.version.as_deref();
    let loader_name = match (&own.request.manager, version) {
        (Some(manager), _) => format!("Dukovo boot manager {manager}"),
        (None, Some(version)) => format!("Dukovo stub {version}"),
        (None, None) => "Dukovo stub".into(),
    };
    let modules = loaded
        .modules
        .iter()
        .map(|module| (module.start, module.end, module.word.clone()))
        .collect();
    let rsdp_v1 = acpi::rsdp_v1(firmware).and_then(|rsdp| rsdp.bytes.try_into().ok());
    let rsdp_v2 = acpi::rsdp_v2(firmware).map(|rsdp| rsdp.bytes);
    Information {
        command_line,
        loader_name,
        modules,
        framebuffer: screen(firmware),
        rsdp_v1,
        rsdp_v2,
        system_table: acpi::system_table_address(firmware),
        secure_boot: secure_boot(firmware),
    }
}

/// What the firmware's variables say of Secure Boot, for the kernel's
/// lockdown (ADR 0968). A `SecureBoot` the stub cannot read counts as on,
/// so that a firmware fault cannot leave the kernel open; the modes are for
/// the log, and one that cannot be read is left unset.
fn secure_boot(firmware: &Firmware) -> SecureBoot {
    let Ok(on) = vars::secure_boot(firmware) else {
        say(firmware, "Cannot read SecureBoot; the kernel locks down as if Secure Boot is on.");
        return SecureBoot { read_failed: true, ..SecureBoot::default() };
    };
    SecureBoot {
        on,
        setup_mode: vars::setup_mode(firmware).unwrap_or(false),
        deployed_mode: vars::deployed_mode(firmware).unwrap_or(false),
        read_failed: false,
    }
}

/// The kernel's segments as the hand-off copies them.
fn segments(loaded: &Loaded<'_>) -> Result<Vec<handoff::Segment>, Failure> {
    let too_large = || Failure::refused("the kernel does not fit below 4 GiB".into());
    loaded
        .plan
        .segments
        .iter()
        .map(|segment| {
            let staged = loaded.kernel.address() + segment.file.start as u64;
            let copy = u32::try_from(segment.file.len()).map_err(|_| too_large())?;
            Ok(handoff::Segment {
                staged: u32::try_from(staged).map_err(|_| too_large())?,
                destination: segment.paddr,
                copy,
                zero: segment.memsz - copy,
            })
        })
        .collect()
}

/// The framebuffer of the firmware's current graphics mode, on the screen
/// the console writes to ([`Gop::open_framebuffer`]). No graphics output
/// with a frame buffer gives the kernel no tag, as GRUB does; a mode the
/// kernel cannot draw in says why on the serial log.
fn screen(firmware: &Firmware) -> Option<Framebuffer> {
    let gop = Gop::open_framebuffer(firmware).ok()?;
    let base = gop.framebuffer()?.base;
    let mode = gop.mode();
    let format = match mode.format {
        gop::PixelFormat::RedGreenBlue => {
            framebuffer::PixelFormat::RedGreenBlueReserved8BitPerColor
        }
        gop::PixelFormat::BlueGreenRed => {
            framebuffer::PixelFormat::BlueGreenRedReserved8BitPerColor
        }
        gop::PixelFormat::Bitmask(masks) => framebuffer::PixelFormat::BitMask {
            red: masks.red,
            green: masks.green,
            blue: masks.blue,
            reserved: masks.reserved,
        },
        gop::PixelFormat::BltOnly => framebuffer::PixelFormat::BltOnly,
    };
    match framebuffer::from_gop(base, mode.pixels_per_scan_line, mode.width, mode.height, format) {
        Ok(framebuffer) => framebuffer,
        Err(error) => {
            say(firmware, &format!("The kernel gets no framebuffer: {error}."));
            None
        }
    }
}
