// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a notice, a row and a window say of a phone or a camera.

use dukui::format;
use dukui::{Text, t};
use file_work::phones::{Kind, Phone};

/// What a person can do with a phone from its notice, its row and its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// See its photos by day and bring some in.
    BringIn,
    /// Open its folder.
    Open,
    /// Let go of it, so that it can be unplugged.
    Disconnect,
}

impl Action {
    /// Its words.
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Action::BringIn => t!("file-kit-phone-bring-in"),
            Action::Open => t!("file-kit-phone-open"),
            Action::Disconnect => t!("file-kit-phone-disconnect"),
        }
    }
}

/// How many photos and videos are on a phone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    /// Those that did not come in yet.
    pub new: usize,
    /// Those that came in before.
    pub before: usize,
}

/// What a notice says of a phone that was plugged in.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Its first line.
    pub title: Text,
    /// The line beneath.
    pub body: Option<Text>,
    /// Its buttons.
    pub actions: &'static [Action],
}

/// What `phone` is: "Camera".
#[must_use]
pub fn kind(phone: &Phone) -> Text {
    match phone.kind {
        Kind::Phone | Kind::Iphone => t!("file-kit-phone-kind"),
        Kind::Camera => t!("file-kit-phone-kind-camera"),
        Kind::Player => t!("file-kit-phone-kind-player"),
    }
}

/// The icon of such a device, by its name in the system's set.
#[must_use]
pub fn icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Phone | Kind::Iphone => "phone",
        Kind::Camera => "camera-photo",
        Kind::Player => "music",
    }
}

/// The name of `phone`, as it may be shown.
#[must_use]
pub fn name(phone: &Phone) -> String {
    format::file_name(&phone.name).into_owned()
}

/// The notice for `phone`, whose photos were `counted` or are not yet.
#[must_use]
pub fn notice(phone: &Phone, counted: Option<Counted>) -> Notice {
    let title = t!("file-kit-phone-connected", name = name(phone));
    if !phone.is_open {
        let (title, body) = closed(phone).unwrap_or((title, t!("file-kit-phone-no-files")));
        return Notice { title, body: Some(body), actions: &[] };
    }
    if phone.kind == Kind::Player {
        return Notice { title, body: None, actions: &[Action::Open] };
    }
    let all = &[Action::BringIn, Action::Open];
    match counted {
        None => Notice { title, body: None, actions: all },
        Some(Counted { new: 0, before: 0 }) => {
            Notice { title, body: Some(no_photos(phone)), actions: &[Action::Open] }
        }
        Some(Counted { new: 0, before }) => Notice {
            title: match phone.kind {
                Kind::Camera => t!("file-kit-phone-all-here-camera", name = name(phone)),
                _ => t!("file-kit-phone-all-here", name = name(phone)),
            },
            body: Some(t!("file-kit-phone-came-before", count = before)),
            actions: &[Action::Open],
        },
        Some(Counted { new, .. }) => {
            Notice { title, body: Some(t!("file-kit-phone-new", count = new)), actions: all }
        }
    }
}

/// What the person has to do on `phone` before it shows its files, and what
/// comes of it. None for a device that nothing can be done on.
#[must_use]
pub fn closed(phone: &Phone) -> Option<(Text, Text)> {
    match phone.kind {
        Kind::Phone => {
            Some((t!("file-kit-phone-unlock", name = name(phone)), t!("file-kit-phone-choose")))
        }
        Kind::Iphone => {
            Some((t!("file-kit-phone-unlock-iphone"), t!("file-kit-phone-allow-iphone")))
        }
        Kind::Camera | Kind::Player => None,
    }
}

/// What stands where the photos of `phone` would be when it has none.
#[must_use]
pub fn no_photos(phone: &Phone) -> Text {
    match phone.kind {
        Kind::Camera => t!("file-kit-phone-no-photos-camera"),
        Kind::Player => t!("file-kit-phone-no-photos-player"),
        Kind::Phone | Kind::Iphone => t!("file-kit-phone-no-photos"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::said;

    #[test]
    fn a_notice_says_what_is_new_or_what_to_do() {
        let phone = |kind, is_open| Phone {
            path: "/phones/Pixel 9".into(),
            name: "Pixel 9".into(),
            kind,
            known_by: "1".into(),
            is_open,
        };
        let words = |phone: &Phone, counted: Option<(usize, usize)>| {
            let counted = counted.map(|(new, before)| Counted { new, before });
            let Notice { title, body, actions } = notice(phone, counted);
            (said(&title), body.map_or_default(|body| said(&body)), actions.len())
        };
        let open = phone(Kind::Phone, true);
        let connected = "Pixel 9 is connected";
        for (counted, title, body, actions) in [
            (None, connected, "", 2),
            (Some((38, 1204)), connected, "38 new photos.", 2),
            (Some((1, 0)), connected, "1 new photo.", 2),
            (Some((0, 412)), "All photos of Pixel 9 are here already", "412 came in before.", 1),
            (Some((0, 0)), connected, "No photos on this phone", 1),
        ] {
            assert_eq!(words(&open, counted), (title.into(), body.into(), actions));
        }
        let locked = words(&phone(Kind::Phone, false), None);
        let choose = "Then choose File transfer on the phone.";
        assert_eq!(locked, ("Unlock Pixel 9".into(), choose.into(), 0));
        let locked = words(&phone(Kind::Iphone, false), None);
        assert_eq!(locked.0, "Unlock the iPhone and tap Allow or Trust");
        let empty = words(&phone(Kind::Camera, false), None);
        assert_eq!((&*empty.0, empty.2), (connected, 0));
        let here = words(&phone(Kind::Camera, true), Some((0, 412)));
        assert_eq!(here.0, "All photos of the Pixel 9 are here already");
        let player = words(&phone(Kind::Player, true), Some((0, 0)));
        assert_eq!(player, (connected.into(), String::new(), 1));
        assert_eq!(said(&Action::BringIn.words()), "Bring in photos");
    }
}
