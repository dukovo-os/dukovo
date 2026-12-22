// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! By which clock a record is too old.
//!
//! The wall's clock jumps: a machine whose clock is not set starts in 1970
//! until the network says better, and one that is wrong is put right. On
//! the word of such a clock a month of the log would be too old at once,
//! and with it what clients changed. So while the wall's clock is far from
//! where the steady one says it is, ages go by the steady one, until the
//! other has stood for a while.

use std::time::Duration;

use crate::now::Now;

/// How far, in seconds, the wall's clock may move against the steady one
/// from one look to the next and be believed at once: more than another
/// time zone or a clock that runs badly moves it, and little beside the
/// month that a record is kept.
const NEAR: u64 = 86_400;

/// How long a clock that jumped further has to stand.
const STANDS_FOR: Duration = Duration::from_mins(10);

/// How far the wall's clock is ahead of the steady one, in seconds.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Clock {
    /// As it was when it was last believed.
    believed: Option<i64>,
    /// As it is after a jump, and since when.
    jumped: Option<(i64, Duration)>,
}

impl Clock {
    /// Looks at both clocks, and says whether the wall's is believed. The
    /// first look is, as there is nothing to hold it against.
    pub fn look(&mut self, now: Now) -> bool {
        let ahead = ahead(now);
        if self.believed.is_some_and(|believed| !is_near(ahead, believed)) {
            let since = match self.jumped {
                Some((to, since)) if is_near(ahead, to) => since,
                _ => now.tick,
            };
            if now.tick.saturating_sub(since) < STANDS_FOR {
                self.jumped = Some((ahead, since));
                return false;
            }
        }
        *self = Clock { believed: Some(ahead), jumped: None };
        true
    }

    /// Whether what is of `at`, in seconds since 1970, is no older than
    /// `most` seconds.
    pub fn holds(&self, at: u64, most: u64, now: Now) -> bool {
        let wall = match self.believed {
            Some(believed) if !is_near(ahead(now), believed) => {
                now.tick.as_secs().saturating_add_signed(believed)
            }
            _ => now.wall,
        };
        wall.saturating_sub(at) <= most
    }
}

fn ahead(now: Now) -> i64 {
    let [wall, tick] =
        [now.wall, now.tick.as_secs()].map(|clock| i64::try_from(clock).unwrap_or(i64::MAX));
    // Neither is below 0, so this does not wrap.
    wall - tick
}

fn is_near(one: i64, other: i64) -> bool {
    one.abs_diff(other) <= NEAR
}
