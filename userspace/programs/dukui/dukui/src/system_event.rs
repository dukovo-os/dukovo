// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `system::events` tells a component or a model of (section 18.2 of
//! the design): a change of the system that no command of the app's made.
//!
//! A view that reads the value that changed is built again without this.
//! The events are for what an app does because of a change, and for a
//! model, which has no view.

use crate::permission::PermissionKind;
use crate::time::Date;

/// A change of the system, as `system::events` gives it. Later versions
/// add more, so match those the app needs and leave the rest to `_`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SystemEvent {
    /// The person's local day changed, at midnight or because the clock or
    /// the time zone did, to this one. A machine that slept past midnight
    /// sends it once, with the day it wakes on.
    DayChanged(Date),
    /// The clock was set or the time zone changed, whether or not the day
    /// did, for an app that shows times it worked out itself.
    ClockChanged,
    /// The machine's power changed (`system::power`): what powers it, the
    /// battery's charge, whether it saves power or how hot it runs.
    Power,
    /// The machine's network changed (`system::network`): how far it
    /// reaches, or whether the person pays for what it carries.
    Network,
    /// A screen was plugged in or pulled out, for an app that shows the
    /// screens there are.
    ScreensChanged,
    /// The machine is about to sleep, or the person's session to be held
    /// still. The app goes on afterwards where it stopped.
    Sleep,
    /// It woke: a while passed in which the app did not run, so what it
    /// shows from elsewhere may be old.
    Wake,
    /// The person left the window of the app's that had the keyboard, for
    /// another program or for another window of the app's own. What goes on
    /// only while somebody looks at it, such as the clock of a game, stops
    /// here.
    Left,
    /// The person came back: one of the app's windows has the keyboard
    /// after another program's had it. What the app shows that nothing
    /// tells it of may have changed meanwhile.
    Returned,
    /// The person allowed the app this or took it back
    /// (`system::permission`).
    Permission(PermissionKind),
    /// This version of the app was installed while it runs. DukUI offers
    /// the person to restart; an app may do so at a better moment, with
    /// `Standard::Restart`.
    Updated(String),
}

crate::recording::kept::own_variants!(SystemEvent {
    ClockChanged, Power, Network, Sleep, Wake;
    DayChanged(day), Permission(kind), Updated(version)
});
