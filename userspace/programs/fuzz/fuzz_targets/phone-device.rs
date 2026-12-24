// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a phone or a camera says, which can be anything with a USB plug,
//! while phone-files lists its folders and reads and changes its files.
//! Whatever it says, phone-files does not panic and does not wait for more
//! than comes; the names it gives are ones a file can have, and it gives as
//! many bytes of a file as the file's size says.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| update_fuzz::phone::run(data));
