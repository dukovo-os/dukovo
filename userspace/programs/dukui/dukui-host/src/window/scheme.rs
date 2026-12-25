// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the developer's own desktop is light or dark.
//!
//! macOS and Windows tell their windows. A desktop on Linux tells it over
//! D-Bus, by the portal every one of them has for sandboxed apps
//! (`org.freedesktop.portal.Settings`), which also says when the person
//! wants more contrast.

use dukui_platform::{Look, Scheme};
use winit::window::Theme;

/// The scheme of a system that knows two.
pub(super) fn scheme_of(theme: Theme) -> Scheme {
    match theme {
        Theme::Light => Scheme::Light,
        Theme::Dark => Scheme::Dark,
    }
}

/// `look` in `scheme`. The tokens a look brings are those of its own scheme;
/// with none, the built-in theme's of the scheme count.
pub(super) fn look_in(look: &Look, scheme: Scheme) -> Look {
    let mut look = look.clone();
    if look.scheme != scheme {
        look.scheme = scheme;
        look.tokens.clear();
    }
    look
}

#[cfg(target_os = "linux")]
pub(super) use portal::follow;

#[cfg(target_os = "linux")]
mod portal {
    use std::sync::mpsc::{self, SyncSender};
    use std::thread;
    use std::time::Duration;

    use dukui_platform::Scheme;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedValue, Value};

    /// How long the first window waits for the desktop to say: a portal that
    /// is not running yet is started by the first question.
    const FIRST_WAIT: Duration = Duration::from_millis(500);

    /// Where the desktop's appearance is among the portal's settings.
    const APPEARANCE: &str = "org.freedesktop.appearance";
    const COLOR_SCHEME: &str = "color-scheme";
    const CONTRAST: &str = "contrast";

    /// What the desktop says of its appearance.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Appearance {
        /// 1 prefers dark, 2 light, and 0 has no preference.
        pub color_scheme: u32,
        /// 1 prefers more contrast.
        pub contrast: u32,
    }

    impl Appearance {
        pub(super) fn scheme(self) -> Scheme {
            match self {
                Appearance { contrast: 1, .. } => Scheme::HighContrast,
                Appearance { color_scheme: 1, .. } => Scheme::Dark,
                Appearance { .. } => Scheme::Light,
            }
        }

        /// Takes in a setting that changed, and says whether it is one of
        /// these.
        pub(super) fn set(&mut self, space: &str, key: &str, value: &Value<'_>) -> bool {
            let Some(number) = number_of(value).filter(|_| space == APPEARANCE) else {
                return false;
            };
            match key {
                COLOR_SCHEME => self.color_scheme = number,
                CONTRAST => self.contrast = number,
                _ => return false,
            }
            true
        }
    }

    /// The number a value holds, which an older portal wraps twice.
    fn number_of(value: &Value<'_>) -> Option<u32> {
        match value {
            Value::U32(number) => Some(*number),
            Value::Value(inner) => match &**inner {
                Value::U32(number) => Some(*number),
                _ => None,
            },
            _ => None,
        }
    }

    /// The desktop's scheme now, if it says one in time. `tell` hears of
    /// each after it, on another thread, until it gives false.
    pub fn follow(tell: impl Fn(Scheme) -> bool + Send + 'static) -> Option<Scheme> {
        let (first, said) = mpsc::sync_channel(1);
        let thread = thread::Builder::new().name("desktop scheme".into());
        // A desktop without the portal, or without D-Bus, says nothing.
        thread.spawn(move || drop(listen(&first, tell))).ok()?;
        said.recv_timeout(FIRST_WAIT).ok()
    }

    fn listen(first: &SyncSender<Scheme>, tell: impl Fn(Scheme) -> bool) -> zbus::Result<()> {
        let bus = Connection::session()?;
        let portal = Proxy::new(
            &bus,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )?;
        // A change between the question and the answer is heard of.
        let changes = portal.receive_signal("SettingChanged")?;
        let read = |key: &str| -> zbus::Result<OwnedValue> {
            let asked = (APPEARANCE, key);
            portal.call("ReadOne", &asked).or_else(|_| portal.call("Read", &asked))
        };
        let mut appearance = Appearance::default();
        appearance.set(APPEARANCE, COLOR_SCHEME, &*read(COLOR_SCHEME)?);
        if let Ok(contrast) = read(CONTRAST) {
            appearance.set(APPEARANCE, CONTRAST, &contrast);
        }
        let mut said = appearance.scheme();
        if first.try_send(said).is_err() {
            // Nobody waited for so long.
            tell(said);
        }
        for change in changes {
            let body = change.body();
            let Ok((space, key, value)) = body.deserialize::<(&str, &str, Value<'_>)>() else {
                continue;
            };
            if appearance.set(space, key, &value) && appearance.scheme() != said {
                said = appearance.scheme();
                if !tell(said) {
                    break;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_desktop_that_prefers_nothing_is_light_and_contrast_counts_first() {
            let scheme = |color_scheme, contrast| Appearance { color_scheme, contrast }.scheme();
            assert_eq!(scheme(0, 0), Scheme::Light);
            assert_eq!(scheme(1, 0), Scheme::Dark);
            assert_eq!(scheme(2, 0), Scheme::Light);
            assert_eq!(scheme(1, 1), Scheme::HighContrast);
        }

        #[test]
        fn a_setting_is_read_from_either_portal_and_others_are_passed_over() {
            let mut appearance = Appearance::default();
            assert!(appearance.set(APPEARANCE, COLOR_SCHEME, &Value::U32(1)));
            let wrapped = Value::Value(Box::new(Value::U32(1)));
            assert!(appearance.set(APPEARANCE, CONTRAST, &wrapped));
            assert_eq!(appearance, Appearance { color_scheme: 1, contrast: 1 });
            assert!(!appearance.set(APPEARANCE, "accent-color", &Value::U32(2)));
            assert!(!appearance.set("org.gnome.desktop.interface", COLOR_SCHEME, &Value::U32(2)));
            assert!(!appearance.set(APPEARANCE, COLOR_SCHEME, &Value::from("dark")));
            assert_eq!(appearance, Appearance { color_scheme: 1, contrast: 1 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_in_another_scheme_leaves_the_tokens_of_its_own_behind() {
        let look = Look { tokens: vec![1], scheme: Scheme::Dark, ..Look::default() };
        assert_eq!(look_in(&look, scheme_of(Theme::Dark)), look);
        let light = look_in(&look, scheme_of(Theme::Light));
        assert_eq!((light.scheme, light.tokens), (Scheme::Light, Vec::new()));
    }
}
