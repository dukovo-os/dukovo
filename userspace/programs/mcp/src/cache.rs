// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The caching hints of revision 2026-07-28: every cacheable result says
//! for how long it may be kept, and by whom. A result is always private,
//! since what a client sees depends on what it may reach. The older
//! revisions have no hints.

use serde_json::Value;

/// Puts the hints into `result`: it may be kept for `ttl_ms`
/// milliseconds.
pub(crate) fn hint(result: &mut Value, ttl_ms: u64) {
    result["ttlMs"] = ttl_ms.into();
    result["cacheScope"] = "private".into();
}
