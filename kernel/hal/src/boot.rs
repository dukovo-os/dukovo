// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the architecture hands the kernel at boot.

use core::fmt;
use core::ops::Range;

/// Everything the kernel learns from the boot loader, in a form that does
/// not depend on the boot protocol.
pub struct BootParams {
    /// Kernel command line; see dukovo-boot(7) and [`crate::cmdline`].
    pub command_line: &'static str,
    /// Name the boot loader reported, such as `GRUB 2.12`.
    pub boot_loader: &'static str,
    /// The firmware the machine booted through.
    pub firmware: Firmware,
    /// Physical memory as the firmware reported it, sorted by address.
    pub memory_map: &'static [MemoryRegion],
    /// Ranges of RAM the kernel itself occupies or has set aside so far.
    pub reservations: &'static [Reservation],
    /// The linear framebuffer, mapped and ready to draw into, if the boot
    /// loader set up a graphics mode.
    pub framebuffer: Option<Framebuffer>,
    /// Whether the architecture already shows the console on a text-mode
    /// screen (the VGA text buffer on a PC booted through BIOS).
    pub text_screen: bool,
    /// The files the boot loader loaded next to the kernel, such as the
    /// user-mode test programs (Phase 5).
    pub modules: &'static [BootModule],
}

/// A file the boot loader loaded next to the kernel.
#[derive(Clone, Copy, Debug)]
pub struct BootModule {
    /// What follows the file's name on its boot loader line, such as
    /// `/boot/usertests` or `microcode`.
    pub command_line: &'static str,
    /// Its contents, which stay in memory for the kernel's whole life,
    /// unless whoever they are for gives their memory to the allocator and
    /// reads them no more.
    pub bytes: &'static [u8],
    /// The physical address they are at.
    pub start: u64,
}

impl BootModule {
    /// Whether `word` is one of the words of its command line.
    pub fn has_word(&self, word: &str) -> bool {
        self.command_line.split_ascii_whitespace().any(|w| w == word)
    }
}

/// The firmware a machine boots through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    /// UEFI.
    Uefi,
    /// Legacy PC BIOS.
    Bios,
}

impl fmt::Display for Firmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Firmware::Uefi => "UEFI",
            Firmware::Bios => "BIOS",
        })
    }
}

/// What a range of physical memory holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryKind {
    /// RAM free for the kernel to use.
    Usable,
    /// Reserved by the firmware or hardware.
    Reserved,
    /// RAM holding ACPI tables, usable once they have been read.
    AcpiReclaimable,
    /// RAM the firmware needs preserved, including across sleep.
    AcpiNvs,
    /// RAM the firmware found to be faulty.
    Defective,
}

impl fmt::Display for MemoryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MemoryKind::Usable => "usable",
            MemoryKind::Reserved => "reserved",
            MemoryKind::AcpiReclaimable => "ACPI tables",
            MemoryKind::AcpiNvs => "ACPI NVS",
            MemoryKind::Defective => "defective",
        })
    }
}

/// One range of the physical memory map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRegion {
    /// First byte.
    pub start: u64,
    /// One past the last byte.
    pub end: u64,
    /// What the range holds.
    pub kind: MemoryKind,
}

impl MemoryRegion {
    /// Length in bytes.
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// Whether the region is empty.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// Whether the firmware keeps the whole of `range` for itself: one entry
/// of `map` holds it, and that entry is no memory the kernel hands out. An
/// address that firmware gives is checked with this before the kernel
/// reads there for as long as it runs, so that a wrong one never makes it
/// read what a program or the kernel itself has put in that place.
pub fn firmware_keeps(map: &[MemoryRegion], range: Range<u64>) -> bool {
    !range.is_empty()
        && map.iter().any(|region| {
            let kept = match region.kind {
                MemoryKind::Reserved | MemoryKind::AcpiReclaimable | MemoryKind::AcpiNvs => true,
                MemoryKind::Usable | MemoryKind::Defective => false,
            };
            kept && region.start <= range.start && range.end <= region.end
        })
}

/// Whether any of `range` is RAM the kernel hands out, or RAM `map` calls
/// faulty. A device's address that firmware gives is checked with this
/// before the kernel writes there: registers are in no entry of the map or
/// in a reserved one, and a firmware TPM's buffers in memory the firmware
/// kept.
pub fn overlaps_ram(map: &[MemoryRegion], range: Range<u64>) -> bool {
    map.iter().any(|region| {
        matches!(region.kind, MemoryKind::Usable | MemoryKind::Defective)
            && region.start < range.end
            && range.start < region.end
    })
}

/// A range of physical memory the kernel has claimed, with a name for the
/// boot report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reservation {
    /// What the range is used for.
    pub name: &'static str,
    /// First byte.
    pub start: u64,
    /// One past the last byte.
    pub end: u64,
}

/// Bit layout of one pixel channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    /// Position of the lowest bit.
    pub shift: u8,
    /// Number of bits.
    pub bits: u8,
}

/// How a pixel's colour is laid out in memory (little-endian).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelFormat {
    /// Red channel.
    pub red: Channel,
    /// Green channel.
    pub green: Channel,
    /// Blue channel.
    pub blue: Channel,
    /// Bytes per pixel: 2, 3 or 4.
    pub bytes_per_pixel: u8,
}

impl PixelFormat {
    /// The usual 32-bit format: blue in the lowest byte, then green, red.
    pub const XRGB8888: PixelFormat = PixelFormat {
        red: Channel { shift: 16, bits: 8 },
        green: Channel { shift: 8, bits: 8 },
        blue: Channel { shift: 0, bits: 8 },
        bytes_per_pixel: 4,
    };

    /// Encodes an 8-bit-per-channel colour as a pixel value.
    pub fn encode(&self, r: u8, g: u8, b: u8) -> u32 {
        fn channel(value: u8, channel: Channel) -> u32 {
            if channel.bits == 0 || channel.shift >= 32 {
                return 0;
            }
            let bits = channel.bits.min(8);
            (u32::from(value) >> (8 - bits)) << channel.shift
        }
        channel(r, self.red) | channel(g, self.green) | channel(b, self.blue)
    }
}

/// A linear framebuffer.
pub struct Framebuffer {
    /// The pixels, `pitch * height` bytes, already mapped for writing.
    pub memory: &'static mut [u8],
    /// Physical address, for the boot report.
    pub phys_addr: u64,
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Bytes from the start of one row to the next.
    pub pitch: usize,
    /// Pixel layout.
    pub format: PixelFormat,
}

impl fmt::Debug for Framebuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Framebuffer")
            .field("phys_addr", &self.phys_addr)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("pitch", &self.pitch)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_pixels() {
        assert_eq!(PixelFormat::XRGB8888.encode(0x12, 0x34, 0x56), 0x0012_3456);
        let rgb565 = PixelFormat {
            red: Channel { shift: 11, bits: 5 },
            green: Channel { shift: 5, bits: 6 },
            blue: Channel { shift: 0, bits: 5 },
            bytes_per_pixel: 2,
        };
        assert_eq!(rgb565.encode(0xff, 0xff, 0xff), 0xffff);
        assert_eq!(rgb565.encode(0xff, 0, 0), 0xf800);
    }

    #[test]
    fn region_lengths() {
        let region = MemoryRegion { start: 0x1000, end: 0x3000, kind: MemoryKind::Usable };
        assert_eq!(region.len(), 0x2000);
        assert!(!region.is_empty());
        assert_eq!(MemoryKind::AcpiReclaimable.to_string(), "ACPI tables");
    }

    #[test]
    fn a_device_may_not_be_in_ram() {
        let region = |start, end, kind| MemoryRegion { start, end, kind };
        let map = [
            region(0x1000, 0x3000, MemoryKind::Usable),
            region(0x3000, 0x4000, MemoryKind::AcpiNvs),
            region(0x5000, 0x6000, MemoryKind::Defective),
        ];
        let ram = |start, end| overlaps_ram(&map, start..end);
        assert!(!ram(0x3000, 0x4000), "memory the firmware keeps");
        assert!(!ram(0xfed4_0000, 0xfed4_1000), "what no entry holds");
        assert!(!ram(0x4000, 0x5000), "a hole between entries");
        assert!(ram(0x2ff0, 0x3010), "the end of it is in RAM");
        assert!(ram(0x1000, 0x1010), "memory the kernel hands out");
        assert!(ram(0x5ff0, 0x6000), "faulty memory");
    }

    #[test]
    fn the_firmware_keeps_only_what_lies_whole_in_a_range_of_its_own() {
        let region = |start, end, kind| MemoryRegion { start, end, kind };
        let map = [
            region(0x1000, 0x3000, MemoryKind::Usable),
            region(0x3000, 0x4000, MemoryKind::AcpiNvs),
            region(0x4000, 0x5000, MemoryKind::Reserved),
            region(0x5000, 0x6000, MemoryKind::Defective),
            region(0x8000, 0x9000, MemoryKind::AcpiReclaimable),
        ];
        let keeps = |start, end| firmware_keeps(&map, start..end);
        assert!(keeps(0x3000, 0x3010), "ACPI's memory");
        assert!(keeps(0x4ff0, 0x5000), "the last bytes of a reserved range");
        assert!(keeps(0x8028, 0x8038), "ACPI's tables");
        assert!(!keeps(0x1000, 0x1010), "memory the kernel hands out");
        assert!(!keeps(0x2ff8, 0x3008), "the half of it that is the kernel's");
        assert!(!keeps(0x4ff8, 0x5008), "the half of it that is faulty");
        assert!(!keeps(0x7000, 0x7010), "what no entry of the map holds");
        assert!(!keeps(0x3010, 0x3010), "nothing at all");
    }
}
