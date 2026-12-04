// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a startup image says of itself (design 1.2 step 1a, ADR 0961): its
//! `.about` and `.modules` sections, read from the file as the boot
//! manager reads them. Rescue's check of its own archive ([`crate::rescue`])
//! and `boot-setup status` use it; `startup-image` does the reading.

use startup_image::about::{self, About};
use startup_image::modules::{self, Modules};
use startup_image::pe::{self, Layout};

/// A startup image's two readable sections.
#[derive(Debug)]
pub struct Image {
    /// `.about`: the name, version and kind.
    pub about: About,
    /// `.modules`: the kernel and the modules, each by SHA-256.
    pub modules: Modules,
}

/// The sections of the startup image whose file is `bytes`.
///
/// # Errors
///
/// What is wrong with the file, in words: not a PE file, a section
/// missing, or one that breaks its format.
pub fn read(bytes: &[u8]) -> Result<Image, String> {
    let sections = pe::sections(bytes, Layout::File).map_err(|why| format!("{why:?}"))?;
    let section = |name: &str| {
        sections.get(name).map(|section| section.data).ok_or_else(|| format!("it has no {name}"))
    };
    let about = about::parse(section(".about")?).map_err(|why| why.to_string())?;
    let modules = modules::parse(section(".modules")?).map_err(|why| why.to_string())?;
    Ok(Image { about, modules })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_no_image_is_refused_in_words() {
        assert!(read(b"not an image").is_err());
        assert!(read(&[]).is_err());
    }
}
