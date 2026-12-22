// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What names a notification.

use super::NotificationKey;

#[test]
fn a_key_is_the_text_of_what_made_it() {
    let text = |key: NotificationKey| key.0.to_string();
    assert_eq!(text("backup".into()), "backup");
    assert_eq!(text(7_u32.into()), "7");
    assert_eq!(text(u64::MAX.into()), u64::MAX.to_string());
    assert_ne!(NotificationKey::from(("a/b", "c")), NotificationKey::from(("a", "b/c")));
    assert_eq!(NotificationKey::from(("message", 4_u32)), ("message", "4").into());
}
