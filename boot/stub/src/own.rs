// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the stub reads from itself and from its start request (design 3.2
//! and 3.3, steps 1 and 2 of 3.4).
//!
//! The firmware leaves the image in memory as it loaded it, so the added
//! sections `.about`, `.flags` and `.modules` are read from there. The
//! request comes in the load options. A section that is missing or damaged
//! means the file was changed after `ob` made it, and stops the start.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Display;

use efiapi::{Firmware, Handle, image};
use measured::parts::{self, Measurement};
use startup_image::about::{self, About};
use startup_image::modules::{self, FileRef, Modules};
use startup_image::pe::{self, Layout, Sections};
use startup_image::request::{self, Request};

use crate::message::{Failure, firmware_call};

/// The stub as the firmware started it.
pub struct Own {
    pub about: About,
    /// The image's own kernel flags, without the line ends.
    pub flags: String,
    pub modules: Modules,
    pub request: Request,
    /// What PCR 11 is extended with: the image's own parts and the odd words
    /// of the request.
    pub image_measurements: Vec<Measurement<'static>>,
    /// The device the image was loaded from, which holds the kernel too.
    pub device: Handle,
    /// The folder the image is in, `\`-separated from the device's root and
    /// with no `\` at the end; module names are relative to it.
    pub folder: String,
}

impl Own {
    /// The path of the file for `word` (`kernel` or a module's word): the
    /// request's, or else `file`'s name beside the image.
    pub fn path_of(&self, word: &str, file: &FileRef) -> String {
        match self.request.files.get(word) {
            Some(path) => path.clone(),
            None => format!("{}\\{}", self.folder, file.name.replace('/', "\\")),
        }
    }
}

/// Reads the image's sections and the request.
pub fn read(firmware: &Firmware) -> Result<Own, Failure> {
    let loaded = image::own(firmware).map_err(firmware_call("cannot read the stub's own image"))?;
    let bytes =
        image::own_bytes(firmware).map_err(firmware_call("cannot read the stub's own image"))?;
    let sections =
        pe::sections(bytes, Layout::Loaded).map_err(|error| damaged("headers", error))?;
    let about =
        about::parse(section(&sections, ".about")?).map_err(|error| damaged(".about", error))?;
    let modules = modules::parse(section(&sections, ".modules")?)
        .map_err(|error| damaged(".modules", error))?;
    let flags = core::str::from_utf8(section(&sections, ".flags")?)
        .map_err(|_| damaged(".flags", "it is not UTF-8 text"))?
        .trim_matches(|c: char| c.is_whitespace() || c == '\0')
        .into();
    let (request, _) = request_in(&loaded.load_options)?;
    let words = parts::odd_words(&format!("{} {}", request.before, request.after));
    let image_measurements = parts::image(&sections, &words).collect();
    let Some(device) = loaded.device_handle else {
        return Err(Failure::refused(
            "the startup image was not loaded from a file, so the kernel cannot be found beside it"
                .into(),
        ));
    };
    let folder = loaded.file_path.map_or_default(|path| path.file_path());
    let folder = folder.rsplit_once('\\').map_or_else(String::new, |(folder, _)| folder.into());
    Ok(Own { about, flags, modules, request, image_measurements, device, folder })
}

/// Who started the stub: the boot manager, with a request, or a person,
/// from the firmware's own menu or a shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Starter {
    /// The boot manager, which shows why a start stopped.
    Manager,
    /// A person, who reads why on the console.
    ByHand,
}

/// Who started the stub, from its load options; a stub that cannot read its
/// own image was started by hand as far as anyone can tell.
pub fn starter(firmware: &Firmware) -> Starter {
    image::own(firmware)
        .ok()
        .and_then(|loaded| request_in(&loaded.load_options).ok())
        .map_or(Starter::ByHand, |(_, starter)| starter)
}

/// The start request in the load options, and who gave it
/// ([`request::from_load_options`]).
fn request_in(options: &[u8]) -> Result<(Request, Starter), Failure> {
    match request::from_load_options(options) {
        Ok(Some(request)) => Ok((request, Starter::Manager)),
        Ok(None) => Ok((Request::default(), Starter::ByHand)),
        Err(error) => Err(Failure::refused(format!("the start request is damaged: {error}"))),
    }
}

/// The bytes of the section `name`.
fn section<'a>(sections: &Sections<'a>, name: &str) -> Result<&'a [u8], Failure> {
    sections
        .get(name)
        .map(|section| section.data)
        .ok_or_else(|| Failure::refused(format!("the startup image has no {name} section")))
}

/// The failure for a part of the startup image that cannot be read.
fn damaged(part: &str, reason: impl Display) -> Failure {
    Failure::refused(format!("the startup image's {part} is damaged: {reason}"))
}
