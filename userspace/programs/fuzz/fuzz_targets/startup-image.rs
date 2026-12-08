// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the stub and the boot manager read of a startup image, which is a
//! file on a disk that anything may have written: the PE file's sections
//! (as a file and as the firmware loads it), what `.about`, `.modules`, `.sbat`
//! and `.flags` hold, and the boot manager's start request as the stub reads it
//! from its load options. The input is each of them in turn. What a
//! reader returns is dropped where nothing is checked of it: the target
//! asks only that no input panics, and that what is written back reads
//! the same.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;
use startup_image::pe::{self, Layout};
use startup_image::request::{self, Request};
use startup_image::{about, cmdline, modules, sbat};

/// The sections of an image the stub reads, and the line it makes of them.
fn read_sections(sections: &pe::Sections<'_>) {
    let about = sections.get(".about").and_then(|section| about::parse(section.data).ok());
    let _ = sections.get(".modules").map(|section| modules::parse(section.data));
    let _ = sections
        .get(".sbat")
        .and_then(|section| sbat::parse(section.data).ok())
        .map(|entries| sbat::generation(&entries, sbat::STUB_COMPONENT));
    let flags = sections.get(".flags").and_then(|section| core::str::from_utf8(section.data).ok());
    let version = about.as_ref().and_then(|about| about.version.as_deref());
    let _ = cmdline::kernel_line(&Request::default(), flags.unwrap_or(""), version);
}

fuzz_target!(|data: &[u8]| {
    for layout in [Layout::File, Layout::Loaded] {
        if let Ok(sections) = pe::sections(data, layout) {
            read_sections(&sections);
        }
    }
    let _ = pe::dll_characteristics(data);
    if let Ok(about) = about::parse(data)
        && let Ok(text) = about::write(&about)
    {
        assert_eq!(about::parse(text.as_bytes()), Ok(about));
    }
    if let Ok(modules) = modules::parse(data)
        && let Ok(text) = modules::write(&modules)
    {
        assert_eq!(modules::parse(text.as_bytes()), Ok(modules));
    }
    let _ = sbat::parse(data);
    let _ = request::from_load_options(data);
    if let Ok(request) = request::decode(data) {
        let _ = cmdline::kernel_line(&request, "quiet", Some("1.2.0"));
        // Only readable, not equal: `decode` drops the NULs a request
        // ends in, which a firmware shell counts into the load options, so
        // a value that ends in NULs comes back shorter.
        if let Ok(bytes) = request::encode(&request) {
            assert!(request::decode(&bytes).is_ok());
        }
    }
});
