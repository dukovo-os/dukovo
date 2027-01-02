// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The last thing the person did, by which the window server knows that a
//! request is theirs ([`Told::person_serial`]).
//!
//! That is a key or a button in one of the app's surfaces, by the serial of
//! its event. A few acts reach an app as no such event: what their screen
//! reader does, a global shortcut of the app's, and, for the desktop, a key
//! that the window server kept. Where the person presses a button and what
//! it asks for does not come, look here first.

use window_protocols::client::PermissionTold;

use super::{Told, access};
use crate::permissions::{Permission, State};
use crate::{Event, PlatformError};

/// The serial of an act that has no event.
const ACT: u32 = 0;

/// What the person last did that was no key or button in one of the app's
/// surfaces: its serial, and that of the last key or button then.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Did(Option<(u32, Option<u32>)>);

impl Did {
    /// The serial of the last thing the person did, with `last` that of the
    /// last key or button in the surfaces.
    fn serial(self, last: Option<u32>) -> u32 {
        match self.0 {
            // Nothing of the surfaces' came after it.
            Some((serial, then)) if then == last => serial,
            _ => last.unwrap_or(ACT),
        }
    }
}

impl Told {
    /// The serial of the last thing the person did.
    pub(super) fn person_serial(&self) -> u32 {
        self.did.serial(self.primary.last_input())
    }

    /// The person did what has `serial`, which was no key or button in one
    /// of the app's surfaces.
    pub(super) fn person_did(&mut self, serial: u32) {
        self.did = Did(Some((serial, self.primary.last_input())));
    }

    /// The person did something in the app that no event tells of.
    pub(super) fn person_acted(&mut self) {
        self.person_did(ACT);
    }

    /// Asks the person for `permission`, for `reason`, after the last thing
    /// they did.
    pub(super) fn ask_permission(
        &self,
        permission: &str,
        reason: &str,
    ) -> Result<(), PlatformError> {
        let object = self.permissions.as_ref();
        let object = object.ok_or(PlatformError::Lacks("permissions that are asked for at use"))?;
        object.ask(permission, reason, self.person_serial()).map_err(access::not_sent)
    }

    /// Takes in where the permissions stand, and what became of the app's
    /// questions. A person who said yes to one did something in the app: what
    /// they allowed may follow at once, as the picker does after their yes to
    /// `screen.capture`. The new state comes before the word that they
    /// answered, and may be read alone, so it counts by itself.
    pub(super) fn hear_permissions(&mut self) {
        let Some(object) = &self.permissions else { return };
        let heard: Vec<_> = object.told().into_iter().map(permission_of).collect();
        let allowed = |told: &Permission| {
            matches!(told, Permission::Stands { state: State::Granted | State::GrantedOnce, .. })
        };
        if heard.iter().any(allowed) {
            self.person_acted();
        }
        self.events.extend(heard.into_iter().map(Event::Permission));
    }
}

/// What the window server told of a permission, as the app is told it.
fn permission_of(told: PermissionTold) -> Permission {
    match told {
        PermissionTold::State { permission, state } => Permission::Stands { permission, state },
        PermissionTold::Answered { permission, outcome } => {
            Permission::Answered { permission, outcome }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ACT, Did, Told};

    #[test]
    fn the_last_that_the_person_did_is_what_a_request_is_asked_for() {
        assert_eq!(Did::default().serial(None), ACT);
        assert_eq!(Did::default().serial(Some(3)), 3);
        // A key that the window server kept, after the button of 3.
        let kept = Did(Some((5, Some(3))));
        assert_eq!(kept.serial(Some(3)), 5);
        assert_eq!(kept.serial(Some(7)), 7, "a button came after it");
        // The screen reader's act before any key or button.
        let read = Did(Some((ACT, None)));
        assert_eq!((read.serial(None), read.serial(Some(9))), (ACT, 9));
    }

    #[test]
    fn an_act_with_no_event_is_the_last_in_any_app() {
        let mut told = Told::default();
        told.person_did(8);
        assert_eq!(told.person_serial(), 8);
        told.person_acted();
        assert_eq!(told.person_serial(), ACT);
    }

    #[test]
    fn with_no_window_server_that_asks_a_question_is_refused_and_not_awaited() {
        assert!(Told::default().ask_permission("fonts", "To show it").is_err());
    }
}
