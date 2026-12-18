// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which touches are fingers: palms, hands that typed, a hand's edge
//! at the side, a thumb resting at the bottom and the top strip's
//! stick buttons are none.
//!
//! The engine calls [`Palms::classify`] every frame after the touches
//! are updated, and it sets each touch's [`Role`]. A touch is judged
//! when it lands, and a few kinds are judged again for a short while
//! (a touch at a side that comes in is a finger; a finger low on a
//! clickpad that rests while another moves is a thumb). The kinds that
//! are not fingers stay what they are until the touch lifts, so that a
//! palm that wanders into the middle of the pad does not move the
//! pointer. The rules are those of Linux's libinput.
//!
//! A touch that lands just after a key is a hand that typed: windowd
//! gives [`Palms::key`] the keys of the laptop's own keyboard.

use radix_abi::input::{
    KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHTALT, KEY_RIGHTCTRL,
    KEY_RIGHTMETA, KEY_RIGHTSHIFT,
};

use crate::click::TOP_STRIP_MM;
use crate::contacts::{Role, Touch};
use crate::{MS, PalmRule, Surface};

/// How long after a key a touch that lands is a hand that typed. A
/// hand that types rests on the pad for a moment; a person who stops
/// typing and reaches for the pad takes longer.
const TYPING_NS: u64 = 300 * MS;

/// How long that is after a key that came within [`TYPING_NS`] of the
/// one before: a hand in the middle of a word is slower to leave the
/// keyboard.
const TYPING_RUN_NS: u64 = 500 * MS;

/// How wide the band at each side is, as a part of the pad's width,
/// where a landing touch is likely a palm.
const EDGE_BAND: f64 = 0.06;

/// The same with [`PalmRule::Strict`], for a pad whose palms land
/// further in.
const EDGE_BAND_STRICT: f64 = 0.10;

/// How soon after landing at a side a touch must have moved inward to
/// be a finger: a finger that starts at the side to reach the middle
/// moves at once, a palm does not.
const EDGE_ENTER_NS: u64 = 200 * MS;

/// How far inward that is, in millimeters.
const EDGE_ENTER_MM: f64 = 5.0;

/// How tall the thumb's zone at a clickpad's bottom is, as a part of
/// the pad's height: where a thumb rests on the button.
const THUMB_ZONE: f64 = 0.15;

/// How little a touch in the thumb's zone has moved, in millimeters,
/// for it to be resting.
const THUMB_STILL_MM: f64 = 2.0;

/// How far another touch outside the zone must have moved for a
/// resting touch to be a thumb, in millimeters: a finger works while
/// the thumb holds the button.
const THUMB_OTHER_MM: f64 = 2.0;

/// How long after a touch in the thumb's zone landed another finger
/// must land for it to be a thumb: a thumb rests, and a finger then
/// taps beside it, while two fingers that land together are both
/// fingers.
const THUMB_LATE_NS: u64 = 180 * MS;

/// How long after a key [`PalmRule::Strict`] allows no taps.
const NO_TAP_NS: u64 = 500 * MS;

/// The keys that never count as typing, and that make a key pressed
/// with them one that does not either: the shortcuts and clicks with
/// Ctrl, Shift, Alt or Super held come from a hand that is not
/// resting on the pad.
const MODIFIERS: [u16; 8] = [
    KEY_LEFTCTRL,
    KEY_RIGHTCTRL,
    KEY_LEFTSHIFT,
    KEY_RIGHTSHIFT,
    KEY_LEFTALT,
    KEY_RIGHTALT,
    KEY_LEFTMETA,
    KEY_RIGHTMETA,
];

/// The rule for telling palms from fingers, and the typing it knows.
#[derive(Debug)]
pub struct Palms {
    rule: PalmRule,
    /// Which of [`MODIFIERS`] are down.
    held: [bool; MODIFIERS.len()],
    /// When the last key that counted went down.
    last_key_ns: Option<u64>,
    /// Whether that key came within [`TYPING_NS`] of the one before.
    in_a_run: bool,
}

impl Palms {
    /// The rule `rule` says, with no key typed.
    #[must_use]
    pub fn new(rule: PalmRule) -> Palms {
        Palms { rule, held: [false; MODIFIERS.len()], last_key_ns: None, in_a_run: false }
    }

    /// Judges from here on as `rule` says.
    pub fn set_rule(&mut self, rule: PalmRule) {
        self.rule = rule;
    }

    /// A key of the laptop's own keyboard went down, or up, at
    /// `time_ns`. Only a press counts, and not one of a modifier or
    /// one with a modifier held.
    pub fn key(&mut self, time_ns: u64, code: u16, pressed: bool) {
        if let Some(modifier) = MODIFIERS.iter().position(|&known| known == code) {
            self.held[modifier] = pressed;
            return;
        }
        if !pressed || self.held.contains(&true) {
            return;
        }
        self.in_a_run =
            self.last_key_ns.is_some_and(|last| time_ns.saturating_sub(last) <= TYPING_NS);
        self.last_key_ns = Some(time_ns);
    }

    /// The keyboard's keys were let go without being heard to go up:
    /// events were lost, or the desktop went to the back. No modifier
    /// is held any more.
    pub fn keys_let_go(&mut self) {
        self.held = [false; MODIFIERS.len()];
    }

    /// Whether a tap may click at `time_ns`: with the strict rule not
    /// just after a key.
    #[must_use]
    pub fn taps_allowed(&self, time_ns: u64) -> bool {
        let typed = self.since_key(time_ns).is_some_and(|since| since <= NO_TAP_NS);
        !(self.rule == PalmRule::Strict && typed)
    }

    /// Sets the role of every one of `touches` in the frame at
    /// `time_ns`.
    pub fn classify(&mut self, touches: &mut [Touch], surface: &Surface, time_ns: u64) {
        for touch in touches.iter_mut() {
            touch.role = self.role(touch, surface, time_ns);
        }
        if surface.clickpad {
            Palms::find_thumbs(touches, surface);
        }
    }

    /// What `touch` is taken for by itself, without the others.
    fn role(&self, touch: &Touch, surface: &Surface, time_ns: u64) -> Role {
        if matches!(
            touch.role,
            Role::Palm | Role::Typing | Role::Top | Role::Thumb | Role::EdgeInside
        ) && !touch.fresh
        {
            return touch.role;
        }
        if touch.palm {
            return Role::Palm;
        }
        if touch.fresh {
            return self.landed(touch, surface, time_ns);
        }
        if touch.role == Role::Edge {
            return self.edge(touch, surface, time_ns);
        }
        touch.role
    }

    /// What a touch that landed in this frame is taken for.
    fn landed(&self, touch: &Touch, surface: &Surface, time_ns: u64) -> Role {
        if surface.top_buttons && touch.start.y < TOP_STRIP_MM {
            return Role::Top;
        }
        if self.typed_before(time_ns) {
            return Role::Typing;
        }
        match self.side_band(surface) {
            Some(band) if Palms::at_side(touch, surface, band) => Role::Edge,
            _ => Role::Finger,
        }
    }

    /// Whether a touch that lands at `time_ns` is just after a key.
    fn typed_before(&self, time_ns: u64) -> bool {
        let window = if self.in_a_run { TYPING_RUN_NS } else { TYPING_NS };
        self.since_key(time_ns).is_some_and(|since| since <= window)
    }

    /// How long before `time_ns` the last key that counted went down;
    /// none for a key after it, which windowd may read from another
    /// device first.
    fn since_key(&self, time_ns: u64) -> Option<u64> {
        time_ns.checked_sub(self.last_key_ns?)
    }

    /// How wide each side's band is, in millimeters, if the rule has
    /// one.
    fn side_band(&self, surface: &Surface) -> Option<f64> {
        let part = match self.rule {
            PalmRule::Off => return None,
            PalmRule::Normal => EDGE_BAND,
            PalmRule::Strict => EDGE_BAND_STRICT,
        };
        Some(surface.size().x * part)
    }

    /// Whether `touch` landed in the band of `band` millimeters at
    /// either side.
    fn at_side(touch: &Touch, surface: &Surface, band: f64) -> bool {
        let width = surface.size().x;
        touch.start.x < band || touch.start.x > width - band
    }

    /// What a touch that landed at a side and is still there is taken
    /// for now.
    fn edge(&self, touch: &Touch, surface: &Surface, time_ns: u64) -> Role {
        let Some(band) = self.side_band(surface) else { return Role::Finger };
        let width = surface.size().x;
        let at_left = touch.start.x < width / 2.0;
        let inward = if at_left { touch.at.x - touch.start.x } else { touch.start.x - touch.at.x };
        if time_ns.saturating_sub(touch.began_ns) <= EDGE_ENTER_NS {
            return if inward >= EDGE_ENTER_MM { Role::Finger } else { Role::Edge };
        }
        let outside = if at_left { touch.at.x > band } else { touch.at.x < width - band };
        if outside { Role::EdgeInside } else { Role::Edge }
    }

    /// Fingers in the thumb's zone that rest while another touch works
    /// become thumbs. It looks at every touch's own role, so it runs
    /// after them.
    fn find_thumbs(touches: &mut [Touch], surface: &Surface) {
        let height = surface.size().y;
        let zone = height * (1.0 - THUMB_ZONE);
        let thumbs: Vec<bool> = touches
            .iter()
            .map(|touch| {
                let resting = touch.role == Role::Finger
                    && !touch.fresh
                    && touch.at.y > zone
                    && touch.farthest < THUMB_STILL_MM;
                resting
                    && touches.iter().any(|other| {
                        other.slot != touch.slot
                            && other.role == Role::Finger
                            && ((other.at.y <= zone && other.farthest > THUMB_OTHER_MM)
                                || (other.fresh
                                    && other.began_ns >= touch.began_ns + THUMB_LATE_NS))
                    })
            })
            .collect();
        for (touch, thumb) in touches.iter_mut().zip(thumbs) {
            if thumb {
                touch.role = Role::Thumb;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use radix_abi::input::KEY_A;

    use super::*;
    use crate::{Axis, Place};

    const HEIGHT: f64 = 60.0;

    fn surface(clickpad: bool, top_buttons: bool) -> Surface {
        let axis = |max| Axis { min: 0, max, per_mm: 1 };
        Surface { x: axis(100), y: axis(60), slots: 5, clickpad, semi_mt: false, top_buttons }
    }

    fn place(x: f64, y: f64) -> Place {
        Place { x, y }
    }

    /// A touch that landed at `start` at `began_ns` and is at `at`
    /// now, in a frame after the one it landed in.
    fn touch(slot: usize, began_ns: u64, start: Place, at: Place) -> Touch {
        Touch {
            slot,
            id: i32::try_from(slot).unwrap(),
            began_ns,
            start,
            at,
            last: at,
            farthest: at.minus(start).length(),
            palm: false,
            role: Role::Finger,
            fresh: false,
        }
    }

    fn landed(slot: usize, began_ns: u64, at: Place) -> Touch {
        Touch { fresh: true, ..touch(slot, began_ns, at, at) }
    }

    fn role_of(palms: &mut Palms, touch: Touch, surface: &Surface, time_ns: u64) -> Role {
        let mut touches = [touch];
        palms.classify(&mut touches, surface, time_ns);
        touches[0].role
    }

    fn lands_at(palms: &mut Palms, time_ns: u64) -> Role {
        role_of(palms, landed(0, time_ns, place(50.0, 30.0)), &surface(false, false), time_ns)
    }

    #[test]
    fn touch_just_after_typing_is_typing() {
        let mut palms = Palms::new(PalmRule::Normal);
        palms.key(1_000 * MS, KEY_A, true);
        assert_eq!(lands_at(&mut palms, 1_299 * MS), Role::Typing);
        assert_eq!(lands_at(&mut palms, 1_301 * MS), Role::Finger);
    }

    #[test]
    fn keys_in_a_row_widen_the_window_to_500_ms() {
        let mut palms = Palms::new(PalmRule::Normal);
        palms.key(1_000 * MS, KEY_A, true);
        palms.key(1_200 * MS, KEY_A, true);
        assert_eq!(lands_at(&mut palms, 1_699 * MS), Role::Typing);
        assert_eq!(lands_at(&mut palms, 1_701 * MS), Role::Finger);
    }

    #[test]
    fn keys_far_apart_do_not_widen_the_window() {
        let mut palms = Palms::new(PalmRule::Normal);
        palms.key(1_000 * MS, KEY_A, true);
        palms.key(1_400 * MS, KEY_A, true);
        assert_eq!(lands_at(&mut palms, 1_701 * MS), Role::Finger);
    }

    #[test]
    fn releases_do_not_count() {
        let mut palms = Palms::new(PalmRule::Normal);
        palms.key(1_000 * MS, KEY_A, false);
        assert_eq!(lands_at(&mut palms, 1_100 * MS), Role::Finger);
    }

    #[test]
    fn modifiers_and_keys_with_a_modifier_held_do_not_count() {
        for modifier in MODIFIERS {
            let mut palms = Palms::new(PalmRule::Normal);
            palms.key(1_000 * MS, modifier, true);
            assert_eq!(lands_at(&mut palms, 1_050 * MS), Role::Finger);
            palms.key(1_100 * MS, KEY_A, true);
            assert_eq!(lands_at(&mut palms, 1_150 * MS), Role::Finger);
            palms.key(1_200 * MS, modifier, false);
            palms.key(1_300 * MS, KEY_A, true);
            assert_eq!(lands_at(&mut palms, 1_350 * MS), Role::Typing);
        }
    }

    #[test]
    fn typing_stays_until_the_touch_lifts() {
        let mut palms = Palms::new(PalmRule::Normal);
        palms.key(1_000 * MS, KEY_A, true);
        let surface = surface(false, false);
        let mut typing = landed(0, 1_100 * MS, place(50.0, 30.0));
        let mut touches = [typing];
        palms.classify(&mut touches, &surface, 1_100 * MS);
        typing = Touch { fresh: false, ..touches[0] };
        assert_eq!(role_of(&mut palms, typing, &surface, 5_000 * MS), Role::Typing);
    }

    #[test]
    fn a_key_read_after_a_touch_that_landed_before_it_is_no_typing() {
        let mut palms = Palms::new(PalmRule::Strict);
        palms.key(1_000 * MS, KEY_A, true);
        let surface = surface(false, false);
        let landed_before = landed(0, 990 * MS, place(50.0, 30.0));
        assert_eq!(role_of(&mut palms, landed_before, &surface, 990 * MS), Role::Finger);
        assert!(palms.taps_allowed(990 * MS));
        assert!(!palms.taps_allowed(1_400 * MS));
    }

    #[test]
    fn a_modifier_the_keyboard_let_go_of_unheard_holds_no_more() {
        let mut palms = Palms::new(PalmRule::Normal);
        let surface = surface(false, false);
        palms.key(0, KEY_LEFTCTRL, true);
        palms.key(1_000 * MS, KEY_A, true);
        let after = landed(0, 1_100 * MS, place(50.0, 30.0));
        assert_eq!(role_of(&mut palms, after, &surface, 1_100 * MS), Role::Finger);
        palms.keys_let_go();
        palms.key(2_000 * MS, KEY_A, true);
        let after = landed(1, 2_100 * MS, place(50.0, 30.0));
        assert_eq!(role_of(&mut palms, after, &surface, 2_100 * MS), Role::Typing);
    }

    #[test]
    fn touches_at_each_side_are_edge() {
        let mut palms = Palms::new(PalmRule::Normal);
        let surface = surface(false, false);
        for x in [3.0, 97.0] {
            assert_eq!(role_of(&mut palms, landed(0, 0, place(x, 30.0)), &surface, 0), Role::Edge);
        }
        for x in [7.0, 93.0] {
            assert_eq!(
                role_of(&mut palms, landed(0, 0, place(x, 30.0)), &surface, 0),
                Role::Finger
            );
        }
    }

    #[test]
    fn edge_touch_that_comes_in_within_200_ms_is_a_finger() {
        let mut palms = Palms::new(PalmRule::Normal);
        let surface = surface(false, false);
        let left = touch(0, 0, place(3.0, 30.0), place(8.0, 30.0));
        assert_eq!(
            role_of(&mut palms, Touch { role: Role::Edge, ..left }, &surface, 200 * MS),
            Role::Finger
        );
        let right = touch(0, 0, place(97.0, 30.0), place(92.0, 30.0));
        assert_eq!(
            role_of(&mut palms, Touch { role: Role::Edge, ..right }, &surface, 150 * MS),
            Role::Finger
        );
        let short = touch(0, 0, place(3.0, 30.0), place(7.9, 30.0));
        assert_eq!(
            role_of(&mut palms, Touch { role: Role::Edge, ..short }, &surface, 150 * MS),
            Role::Edge
        );
    }

    #[test]
    fn edge_touch_that_comes_in_after_200_ms_is_edge_inside() {
        let mut palms = Palms::new(PalmRule::Normal);
        let surface = surface(false, false);
        let left = touch(0, 0, place(3.0, 30.0), place(20.0, 30.0));
        assert_eq!(
            role_of(&mut palms, Touch { role: Role::Edge, ..left }, &surface, 201 * MS),
            Role::EdgeInside
        );
        let right = touch(0, 0, place(97.0, 30.0), place(80.0, 30.0));
        assert_eq!(
            role_of(&mut palms, Touch { role: Role::Edge, ..right }, &surface, 201 * MS),
            Role::EdgeInside
        );
        let inside = Touch { role: Role::EdgeInside, ..left };
        assert_eq!(role_of(&mut palms, inside, &surface, 900 * MS), Role::EdgeInside);
    }

    #[test]
    fn edge_touch_inside_the_band_after_200_ms_stays_edge() {
        let mut palms = Palms::new(PalmRule::Normal);
        let surface = surface(false, false);
        let left = touch(0, 0, place(1.0, 30.0), place(5.0, 30.0));
        assert_eq!(
            role_of(&mut palms, Touch { role: Role::Edge, ..left }, &surface, 300 * MS),
            Role::Edge
        );
    }

    #[test]
    fn strict_has_wider_bands_and_off_has_none() {
        let surface = surface(false, false);
        let at = landed(0, 0, place(8.0, 30.0));
        assert_eq!(role_of(&mut Palms::new(PalmRule::Normal), at, &surface, 0), Role::Finger);
        assert_eq!(role_of(&mut Palms::new(PalmRule::Strict), at, &surface, 0), Role::Edge);
        let at = landed(0, 0, place(1.0, 30.0));
        assert_eq!(role_of(&mut Palms::new(PalmRule::Off), at, &surface, 0), Role::Finger);
    }

    #[test]
    fn device_palm_is_a_palm_for_good() {
        let mut palms = Palms::new(PalmRule::Off);
        let surface = surface(false, false);
        let palm = Touch { palm: true, ..landed(0, 0, place(50.0, 30.0)) };
        assert_eq!(role_of(&mut palms, palm, &surface, 0), Role::Palm);
        let later = Touch { palm: false, fresh: false, role: Role::Palm, ..palm };
        assert_eq!(role_of(&mut palms, later, &surface, 10 * MS), Role::Palm);
        let finger = touch(0, 0, place(50.0, 30.0), place(55.0, 30.0));
        let turned = Touch { palm: true, ..finger };
        assert_eq!(role_of(&mut palms, turned, &surface, 10 * MS), Role::Palm);
    }

    #[test]
    fn top_strip_is_top_only_with_top_buttons() {
        let mut palms = Palms::new(PalmRule::Normal);
        let at = landed(0, 0, place(50.0, 4.0));
        assert_eq!(role_of(&mut palms, at, &surface(false, true), 0), Role::Top);
        assert_eq!(role_of(&mut palms, at, &surface(false, false), 0), Role::Finger);
        let below = landed(0, 0, place(50.0, TOP_STRIP_MM + 1.0));
        assert_eq!(role_of(&mut palms, below, &surface(false, true), 0), Role::Finger);
    }

    fn classify_all(touches: &mut [Touch], surface: &Surface, time_ns: u64) {
        Palms::new(PalmRule::Normal).classify(touches, surface, time_ns);
    }

    #[test]
    fn thumb_rests_while_another_finger_moves() {
        let low = place(50.0, HEIGHT - 4.0);
        let mut touches =
            [touch(0, 0, low, low), touch(1, 0, place(30.0, 20.0), place(36.0, 20.0))];
        classify_all(&mut touches, &surface(true, false), 100 * MS);
        assert_eq!(touches[0].role, Role::Thumb);
        assert_eq!(touches[1].role, Role::Finger);
    }

    #[test]
    fn thumb_rests_while_a_finger_lands_180_ms_later() {
        let low = place(50.0, HEIGHT - 4.0);
        let surface = surface(true, false);
        let mut touches = [touch(0, 0, low, low), landed(1, 180 * MS, place(30.0, 20.0))];
        classify_all(&mut touches, &surface, 180 * MS);
        assert_eq!(touches[0].role, Role::Thumb);
        let mut touches = [touch(0, 0, low, low), landed(1, 179 * MS, place(30.0, 20.0))];
        classify_all(&mut touches, &surface, 179 * MS);
        assert_eq!(touches[0].role, Role::Finger);
    }

    #[test]
    fn two_fingers_landing_together_low_are_not_thumbs() {
        let surface = surface(true, false);
        let (first, second) = (place(40.0, HEIGHT - 4.0), place(60.0, HEIGHT - 4.0));
        let mut touches = [landed(0, 0, first), landed(1, 0, second)];
        classify_all(&mut touches, &surface, 0);
        assert_eq!([touches[0].role, touches[1].role], [Role::Finger, Role::Finger]);
        let mut touches = [touch(0, 0, first, first), touch(1, 0, second, second)];
        classify_all(&mut touches, &surface, 50 * MS);
        assert_eq!([touches[0].role, touches[1].role], [Role::Finger, Role::Finger]);
    }

    #[test]
    fn low_touch_that_moved_is_not_a_thumb() {
        let low = place(50.0, HEIGHT - 4.0);
        let mut touches = [
            touch(0, 0, low, place(53.0, HEIGHT - 4.0)),
            touch(1, 0, place(30.0, 20.0), place(36.0, 20.0)),
        ];
        classify_all(&mut touches, &surface(true, false), 100 * MS);
        assert_eq!(touches[0].role, Role::Finger);
    }

    #[test]
    fn no_thumbs_on_a_pad_that_is_not_a_clickpad() {
        let low = place(50.0, HEIGHT - 4.0);
        let mut touches =
            [touch(0, 0, low, low), touch(1, 0, place(30.0, 20.0), place(36.0, 20.0))];
        classify_all(&mut touches, &surface(false, false), 100 * MS);
        assert_eq!(touches[0].role, Role::Finger);
    }

    #[test]
    fn thumb_stays_a_thumb_until_it_lifts() {
        let low = place(50.0, HEIGHT - 4.0);
        let thumb = Touch { role: Role::Thumb, ..touch(0, 0, low, place(50.0, 20.0)) };
        let mut touches = [thumb];
        classify_all(&mut touches, &surface(true, false), 100 * MS);
        assert_eq!(touches[0].role, Role::Thumb);
    }

    #[test]
    fn strict_allows_no_taps_within_500_ms_of_a_key() {
        let mut palms = Palms::new(PalmRule::Strict);
        assert!(palms.taps_allowed(0));
        palms.key(1_000 * MS, KEY_A, true);
        assert!(!palms.taps_allowed(1_499 * MS));
        assert!(palms.taps_allowed(1_501 * MS));
        palms.set_rule(PalmRule::Normal);
        assert!(palms.taps_allowed(1_100 * MS));
    }
}
