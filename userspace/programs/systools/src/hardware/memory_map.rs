// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hardware memory`.

use crate::args::Args;
use crate::util::{Fail, fail};

/// `hardware memory`.
pub(super) fn command(args: &mut Args) -> Result<i32, Fail> {
    super::json_only(args)?;
    Err(fail("hardware memory is not there yet".into()))
}
