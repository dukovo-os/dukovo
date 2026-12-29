// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`GameKeys`]: the keys a person chose for a game's actions, each with
//! two places, kept with the app's preferences.
//!
//! The app gives the first set, and only what the person changed is held
//! beside it and written, so a later version's better first set reaches
//! everyone who kept it. An action the person did not change has its first
//! keys, but for those they gave to another action.
//!
//! The file knows no first set, so a `GameKeys` reads back into a field of
//! a stored type, over the value the type's `Default` gives it, and reads
//! back nowhere else. When a choice does not come back, check that `Default`
//! makes the field with [`GameKeys::new`].

use std::fmt;
use std::marker::PhantomData;

use serde::de::value::StrDeserializer;
use serde::de::{DeserializeOwned, Deserializer, Error, MapAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, Serializer};

use crate::Text;
use crate::widget::{KeyCode, KeySet};

/// The two keys an action may have.
type Places = [Option<KeyCode>; 2];

/// A person's keys for the actions `A` of a game, a small `Copy` enum of
/// the app's with serde. A key belongs to one action at most.
///
/// ```ignore
/// #[derive(Stored, Clone)]
/// #[stored(name = "prefs")]
/// struct Prefs { keys: GameKeys<Action> }
///
/// impl Default for Prefs {
///     fn default() -> Prefs {
///         let keys = GameKeys::new([(Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA])]);
///         Prefs { keys }
///     }
/// }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct GameKeys<A> {
    /// Each action with its first keys, in the order the app gave them.
    first: Vec<(A, Places)>,
    /// The actions whose keys differ from their first ones.
    changed: Vec<(A, Places)>,
}

impl<A: Copy + PartialEq> GameKeys<A> {
    /// The first set: each action of the game with its two keys, which
    /// [`GameKeys::is_first`] and [`GameKeys::reset`] compare with. The
    /// actions that have one key come after them with [`GameKeys::and`]:
    ///
    /// ```
    /// use dukui::GameKeys;
    /// use dukui::widget::KeyCode;
    ///
    /// #[derive(Clone, Copy, PartialEq)]
    /// enum Action {
    ///     Left,
    ///     Right,
    ///     Pause,
    /// }
    ///
    /// let keys = GameKeys::new([
    ///     (Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
    ///     (Action::Right, [KeyCode::ArrowRight, KeyCode::KeyD]),
    /// ])
    /// .and([(Action::Pause, [KeyCode::KeyP])]);
    /// assert_eq!(keys.places(Action::Pause), [Some(KeyCode::KeyP), None]);
    /// ```
    ///
    /// No key is given twice, and none is one [`GameKeys::refusal`] refuses.
    ///
    /// # Panics
    ///
    /// In a debug build, when an action or a key is given twice or a key is
    /// one that is refused.
    #[must_use]
    pub fn new<const KEYS: usize>(
        first: impl IntoIterator<Item = (A, [KeyCode; KEYS])>,
    ) -> GameKeys<A> {
        GameKeys { first: Vec::new(), changed: Vec::new() }.and(first)
    }

    /// The first set with `more` actions after those it has, as those that
    /// have one key after those that have two.
    ///
    /// # Panics
    ///
    /// As [`GameKeys::new`].
    #[must_use]
    pub fn and<const KEYS: usize>(
        mut self,
        more: impl IntoIterator<Item = (A, [KeyCode; KEYS])>,
    ) -> GameKeys<A> {
        const { assert!(KEYS == 1 || KEYS == 2, "an action has one key or two") };
        for (action, keys) in more {
            debug_assert!(
                find(&self.first, action).is_none(),
                "an action is in the first set twice"
            );
            let mut places = Places::default();
            for (place, key) in places.iter_mut().zip(keys) {
                debug_assert!(
                    self.action(key).is_none() && Self::refusal(key).is_none(),
                    "a first set gives each key to one action, and none that is the system's"
                );
                *place = Some(key);
            }
            self.first.push((action, places));
        }
        self
    }

    /// Why `code` can never be a game's key, as a sentence for the person,
    /// or none when it can.
    #[must_use]
    pub fn refusal(code: KeyCode) -> Option<Text> {
        refusal(code)
    }

    /// The action `code` belongs to.
    #[must_use]
    pub fn action(&self, code: KeyCode) -> Option<A> {
        let mut actions = self.first.iter().map(|&(action, _)| action);
        actions.find(|&action| self.places(action).contains(&Some(code)))
    }

    /// The keys of `action`: its first place and its second.
    #[must_use]
    pub fn places(&self, action: A) -> [Option<KeyCode>; 2] {
        if let Some(places) = find(&self.changed, action) {
            return places;
        }
        let taken = |key| self.changed.iter().any(|(_, places)| places.contains(&Some(key)));
        let first = find(&self.first, action).unwrap_or_default();
        first.map(|key| key.filter(|&key| !taken(key)))
    }

    /// The key `action` has at `place`, 0 or 1, in the first set.
    #[must_use]
    pub fn first_key(&self, action: A, place: usize) -> Option<KeyCode> {
        find(&self.first, action).and_then(|keys| keys.get(place).copied().flatten())
    }

    /// Whether a key of `action`'s is among the keys held, `down`.
    #[must_use]
    pub fn is_down(&self, action: A, down: &KeySet) -> bool {
        self.places(action).iter().flatten().any(|&key| down.contains(key))
    }

    /// Gives `key` to `action` at `place`, 0 or 1, or empties the place with
    /// none. A key another action had is taken from it, and that action is
    /// returned, so the app can say so. Nothing happens for a key
    /// [`GameKeys::refusal`] refuses, an action the first set lacks or a
    /// place past the second.
    pub fn set(&mut self, action: A, place: usize, key: Option<KeyCode>) -> Option<A> {
        let refused = key.is_some_and(|key| refusal(key).is_some());
        if refused || place >= 2 || find(&self.first, action).is_none() {
            return None;
        }
        let holder = key.and_then(|key| self.action(key)).filter(|&holder| holder != action);
        // Both are read before either changes, as the one's keys decide what
        // the other's first ones are.
        let mut own = self.places(action);
        let lost = holder.map(|holder| (holder, self.places(holder).map(|had| without(had, key))));
        if key.is_some() {
            own = own.map(|had| without(had, key));
        }
        own[place] = key;
        if let Some((holder, places)) = lost {
            put(&mut self.changed, holder, places);
        }
        put(&mut self.changed, action, own);
        self.forget_what_is_first();
        holder
    }

    /// The actions no key is left for, in the first set's order.
    #[must_use]
    pub fn missing(&self) -> Vec<A> {
        let actions = self.first.iter().map(|&(action, _)| action);
        actions.filter(|&action| self.places(action) == [None, None]).collect()
    }

    /// Whether every action has its first keys.
    #[must_use]
    pub fn is_first(&self) -> bool {
        self.changed.is_empty()
    }

    /// Gives every action its first keys again.
    pub fn reset(&mut self) {
        self.changed.clear();
    }

    /// Drops each change that says what the first set says.
    fn forget_what_is_first(&mut self) {
        let first = &self.first;
        self.changed.retain(|&(action, places)| find(first, action) != Some(places));
    }
}

/// The keys `entries` give `action`, if they name it.
fn find<A: PartialEq + Copy>(entries: &[(A, Places)], action: A) -> Option<Places> {
    entries.iter().find(|(named, _)| *named == action).map(|&(_, places)| places)
}

/// Has `entries` give `action` the keys `places`.
fn put<A: PartialEq>(entries: &mut Vec<(A, Places)>, action: A, places: Places) {
    match entries.iter_mut().find(|(named, _)| *named == action) {
        Some((_, held)) => *held = places,
        None => entries.push((action, places)),
    }
}

/// Has `entries` give `action`, which they name, `key` at the place `at`,
/// unless they give the key to an action already.
fn fill<A: Copy + PartialEq>(entries: &mut [(A, Places)], action: A, at: usize, key: KeyCode) {
    let held = entries.iter().any(|(_, places)| places.contains(&Some(key)));
    let entry = entries.iter_mut().find(|(named, _)| *named == action);
    if let Some((_, places)) = entry.filter(|_| !held) {
        places[at] = Some(key);
    }
}

/// `had`, unless it is `key`.
fn without(had: Option<KeyCode>, key: Option<KeyCode>) -> Option<KeyCode> {
    had.filter(|&had| Some(had) != key)
}

/// [`GameKeys::refusal`], whatever the game's actions.
pub(crate) fn refusal(code: KeyCode) -> Option<Text> {
    let id = match code {
        KeyCode::MetaLeft | KeyCode::MetaRight => "dukui-key-refused-super",
        KeyCode::Escape => "dukui-key-refused-escape",
        KeyCode::F11 => "dukui-key-refused-full-screen",
        KeyCode::PrintScreen => "dukui-key-refused-screenshot",
        KeyCode::AudioVolumeMute
        | KeyCode::AudioVolumeDown
        | KeyCode::AudioVolumeUp
        | KeyCode::MediaPlayPause
        | KeyCode::MediaStop
        | KeyCode::MediaTrackNext
        | KeyCode::MediaTrackPrevious
        | KeyCode::Power => "dukui-key-refused-media",
        _ => return None,
    };
    Some(Text::message(id))
}

impl<A: Serialize> Serialize for GameKeys<A> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.changed.len()))?;
        for (action, places) in &self.changed {
            map.serialize_entry(action, places)?;
        }
        map.end()
    }
}

impl<'de, A: Copy + PartialEq + DeserializeOwned> serde::Deserialize<'de> for GameKeys<A> {
    /// Refuses: with no first set to hold the changes against, every action
    /// the person left as it was would have no key.
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(D::Error::custom(
            "a GameKeys reads back only as a field of a type that derives Stored, over the first \
             set its Default gives, and in no list or option",
        ))
    }

    fn deserialize_in_place<D: Deserializer<'de>>(
        deserializer: D,
        place: &mut Self,
    ) -> Result<(), D::Error> {
        deserializer.deserialize_map(Read(place, PhantomData))
    }
}

/// Reads a file's changes over the first set of `.0`. A name that a later
/// version wrote and this one does not know is no error: an unknown action
/// is left out, and an unknown key is the action's first one there, unless
/// the file gives that to another.
struct Read<'a, 'de, A>(&'a mut GameKeys<A>, PhantomData<&'de ()>);

impl<'de, A: Copy + PartialEq + DeserializeOwned> Visitor<'de> for Read<'_, 'de, A> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a table of actions and their keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let keys = self.0;
        keys.changed.clear();
        // The places whose key this version does not know.
        let mut unknown = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            let written: [Option<String>; 2] = map.next_value()?;
            let named = StrDeserializer::<serde::de::value::Error>::new(&name);
            let Ok(action) = A::deserialize(named) else { continue };
            let Some(first) = find(&keys.first, action) else { continue };
            put(&mut keys.changed, action, [None, None]);
            for (at, written) in written.into_iter().enumerate() {
                let Some(written) = written else { continue };
                match KeyCode::of_web_name(&written).filter(|&key| refusal(key).is_none()) {
                    Some(key) => fill(&mut keys.changed, action, at, key),
                    None => unknown.extend(first[at].map(|key| (action, at, key))),
                }
            }
        }
        // After every key the file gives, so that none loses its action to a
        // first key.
        for (action, at, key) in unknown {
            fill(&mut keys.changed, action, at, key);
        }
        keys.forget_what_is_first();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
