// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a card reader and a card say, which can be anything with a USB plug
//! or a chip, while the card is powered, its keys are read and it is asked to
//! sign. Whatever they say, nothing panics and nothing waits for more than
//! comes.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| update_fuzz::card::run(data));
