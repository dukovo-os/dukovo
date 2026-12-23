// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A card's jack, where its cable goes in: its lights, and the module in a
//! cage for one, SFP+ or QSFP (ADR 0678).
//!
//! A driver's [`Jack`] is apart from its [`Nic`](crate::Nic), and works
//! while the card sends and receives: a module is read over two wires at 100
//! kHz, which takes tens of milliseconds, and nobody's frames wait for it.

use core::fmt::{self, Write};

use crate::{Error, Filtered, Link, Receive};

/// What the lights of a jack show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// All of them are on.
    On,
    /// All of them are off.
    Off,
    /// What they always show: the link, and frames.
    Usual,
}

/// A module a driver found in its cage, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Module {
    /// What kind it is, as in "10GBASE-SR".
    pub kind: &'static str,
    /// Its maker, as its memory has it: ASCII, padded with spaces.
    pub vendor: [u8; 16],
    /// Its maker's part number, likewise.
    pub part: [u8; 16],
    /// What the driver could not do for it, if anything.
    pub trouble: Option<&'static str>,
}

impl fmt::Display for Module {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let article = if self.kind.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
        write!(f, "{article} {} module from ", self.kind)?;
        print(f, &self.vendor)?;
        f.write_str(", part ")?;
        print(f, &self.part)?;
        f.write_str(" in its cage")?;
        match self.trouble {
            Some(trouble) => write!(f, "; {trouble}"),
            None => Ok(()),
        }
    }
}

/// Writes a module's `text`, whatever bytes a broken one holds.
fn print(f: &mut fmt::Formatter<'_>, text: &[u8]) -> fmt::Result {
    let end = text.iter().rposition(|&b| b != b' ' && b != 0).map_or(0, |last| last + 1);
    if end == 0 {
        return f.write_str("(not said)");
    }
    text[..end].iter().try_for_each(|&b| {
        f.write_char(if b.is_ascii_graphic() || b == b' ' { char::from(b) } else { '?' })
    })
}

/// Waits the given number of microseconds.
pub type Delay<'a> = dyn FnMut(u32) + 'a;

/// A card's jack.
pub trait Jack: Send {
    /// Has the lights show `light`.
    fn light(&mut self, light: Light) -> Result<(), Error> {
        let _ = light;
        Err(Error::Unsupported("its lights"))
    }

    /// Whether it is a cage for modules, which [`Jack::read`] reads.
    fn is_cage(&self) -> bool {
        false
    }

    /// Reads the module's memory from `offset` on into `out`, which does not
    /// go past its 256 bytes, at the address `device` on its two wires
    /// (seven bits, as 0x50): false if nothing answers there, as with no
    /// module in the cage.
    fn read(
        &mut self,
        device: u8,
        offset: u8,
        out: &mut [u8],
        delay: &mut Delay<'_>,
    ) -> Result<bool, Error> {
        let _ = (device, offset, out, delay);
        Err(Error::Unsupported("modules"))
    }

    /// Whether [`Jack::tend`] has anything to see to: a cage, or a PHY the
    /// driver has to follow.
    fn tends(&self) -> bool {
        self.is_cage()
    }

    /// Sees to a module put in or taken out, and to a link that a module
    /// needs help with: a cage's is to be called about once a second, by
    /// one that may sleep. The link, if the card cannot say it itself, which
    /// is then told so ([`Nic::set_link`](crate::Nic::set_link)); and the
    /// module it newly found, once.
    fn tend(&mut self, delay: &mut Delay<'_>) -> (Option<Link>, Option<Module>) {
        let _ = delay;
        (None, None)
    }

    /// Whether there is something new for [`Jack::tend`] to see to, which is
    /// then not to wait: asked often, and answered from memory.
    fn has_news(&self) -> bool {
        false
    }

    /// As [`Nic::set_receive`](crate::Nic::set_receive), for a card whose
    /// firmware is to be asked, which takes a while.
    fn set_receive(
        &mut self,
        receive: Receive<'_>,
        delay: &mut Delay<'_>,
    ) -> Result<Filtered, Error> {
        let _ = (receive, delay);
        Err(Error::Unsupported("extra addresses"))
    }

    /// Has the upper half of a QSFP module's memory be page `page`.
    fn turn(&mut self, page: u8, delay: &mut Delay<'_>) -> Result<(), Error> {
        let _ = (page, delay);
        Err(Error::Unsupported("a module's pages"))
    }
}

/// The addresses of a module's memory: what it is, and on an SFP+ one what
/// it measures.
const ABOUT: u8 = 0x50;
const MEASURED: u8 = 0x51;

/// The most bytes [`read_module`] gives.
pub const MODULE: usize = 384;

/// Reads what the module in `jack` says of itself into `out`: how many bytes
/// that is, 0 if there is none.
///
/// The first byte says which kind it is. An SFP or SFP+ module's 256 bytes
/// of SFF-8079 come first, and then, if it measures itself, the first 128 of
/// SFF-8472's second memory. A QSFP module's 256 are those of SFF-8636 with
/// page 0, and then, if it has it, page 3 with its limits.
pub fn read_module(
    jack: &mut dyn Jack,
    out: &mut [u8; MODULE],
    delay: &mut Delay<'_>,
) -> Result<usize, Error> {
    let (about, more) = out.split_at_mut(256);
    if !jack.read(ABOUT, 0, &mut about[..1], delay)? {
        return Ok(0);
    }
    // QSFP, QSFP+ and QSFP28.
    let is_quad = matches!(about[0], 0x0c | 0x0d | 0x11);
    if is_quad {
        jack.turn(0, delay)?;
    }
    if !jack.read(ABOUT, 0, about, delay)? {
        return Ok(0);
    }
    let has_more = if is_quad {
        // Its memory is not flat.
        let has_pages = about[2] & 0x04 == 0;
        if has_pages {
            jack.turn(3, delay)?;
            let read = jack.read(ABOUT, 128, more, delay);
            // As it was found.
            jack.turn(0, delay)?;
            read?
        } else {
            false
        }
    } else {
        // It measures itself, and answers at the second address without
        // being told to first.
        let kind = about[92];
        kind & 0x40 != 0 && kind & 0x04 == 0 && jack.read(MEASURED, 0, more, delay)?
    };
    Ok(if has_more { MODULE } else { 256 })
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use super::*;

    /// A cage with a module of these memories, or none.
    struct Cage {
        about: Option<[u8; 256]>,
        measured: Option<[u8; 256]>,
        /// The upper halves of a QSFP module, by page.
        pages: [u8; 4],
        page: usize,
        turned: Vec<u8>,
    }

    impl Jack for Cage {
        fn read(
            &mut self,
            device: u8,
            offset: u8,
            out: &mut [u8],
            _: &mut Delay<'_>,
        ) -> Result<bool, Error> {
            let memory = match device {
                0x50 => &self.about,
                0x51 => &self.measured,
                _ => panic!("{device:#x}"),
            };
            let Some(mut memory) = *memory else { return Ok(false) };
            if !self.turned.is_empty() {
                memory[128..].fill(self.pages[self.page]);
            }
            let at = usize::from(offset);
            out.copy_from_slice(&memory[at..at + out.len()]);
            Ok(true)
        }

        fn turn(&mut self, page: u8, _: &mut Delay<'_>) -> Result<(), Error> {
            self.page = page.into();
            self.turned.push(page);
            Ok(())
        }
    }

    fn cage(kind: u8, measures: u8) -> Cage {
        let mut about = [0xa0; 256];
        (about[0], about[2], about[92]) = (kind, 0, measures);
        let measured = Some([0xa2; 256]);
        Cage { about: Some(about), measured, pages: [0, 1, 2, 3], page: 9, turned: Vec::new() }
    }

    fn read(cage: &mut Cage) -> (usize, [u8; MODULE]) {
        let mut out = [0; MODULE];
        (read_module(cage, &mut out, &mut |_| ()).unwrap(), out)
    }

    #[test]
    fn an_sfp_module_is_read_with_what_it_measures() {
        let (len, out) = read(&mut cage(3, 0x68));
        assert_eq!((len, out[0], out[255], out[256], out[383]), (384, 3, 0xa0, 0xa2, 0xa2));
        // One that measures nothing, or only at an address it is told to
        // take first, or does not answer after all.
        assert_eq!(read(&mut cage(3, 0)).0, 256);
        assert_eq!(read(&mut cage(3, 0x6c)).0, 256);
        assert_eq!(read(&mut Cage { measured: None, ..cage(3, 0x68) }).0, 256);
        assert_eq!(read(&mut Cage { about: None, ..cage(3, 0x68) }).0, 0);
    }

    #[test]
    fn a_qsfp_module_is_read_with_its_limits() {
        let mut quad = cage(0x11, 0);
        let (len, out) = read(&mut quad);
        assert_eq!((len, out[0], out[127], out[128], out[255]), (384, 0x11, 0xa0, 0, 0));
        assert_eq!((out[256], out[383]), (3, 3));
        assert_eq!(quad.turned, [0, 3, 0]);
        // One that has the one page.
        let mut flat = cage(0x0d, 0);
        flat.about.as_mut().unwrap()[2] = 4;
        assert_eq!(read(&mut flat).0, 256);
        assert_eq!(flat.turned, [0]);
    }

    #[test]
    fn a_module_is_named_for_the_log() {
        let mut module = Module {
            kind: "10GBASE-SR",
            vendor: *b"Some Maker      ",
            part: *b"SR-\x0110G\0\0\0\0\0\0\0\0\0",
            trouble: None,
        };
        assert_eq!(
            std::format!("{module}"),
            "a 10GBASE-SR module from Some Maker, part SR-?10G in its cage"
        );
        (module.vendor, module.trouble) = ([b' '; 16], Some("it has no sequence"));
        assert_eq!(
            std::format!("{module}"),
            "a 10GBASE-SR module from (not said), part SR-?10G in its cage; it has no sequence"
        );
    }

    #[test]
    fn a_jack_without_a_cage_says_so() {
        struct Copper;
        impl Jack for Copper {}
        assert!(!Copper.is_cage());
        assert!(Copper.light(Light::On).is_err());
        assert!(Copper.turn(0, &mut |_| ()).is_err());
        assert!(read_module(&mut Copper, &mut [0; MODULE], &mut |_| ()).is_err());
    }
}
