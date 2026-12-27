// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command's shortcut as `#[command(shortcut = ..)]` writes it
//! (`Ctrl+Up`, `Ctrl+Shift+Z`, `Ctrl++`, `F5`). The derive reads it, and
//! refuses one that does not read when the app is compiled; the window
//! host reads it again to match it against the key the person pressed.
//! `dukui-macros` and `dukui` both compile this one file (`#[path]`), so
//! a shortcut reads the same in each.
//!
//! The modifiers are Ctrl (or Control), Alt, Shift and Super (or Meta),
//! each once, in any order and either case; the key is a named key, by
//! its name, or the one character it types, in either case. Spaces count
//! for nothing. A character that has no case, such as `+` or `1`, is
//! typed with Shift or without as the person's layout has it, so Shift is
//! no part of its shortcut: `Ctrl++` is Ctrl and the key that types `+`,
//! whether the layout needs Shift for it or not.

/// The modifiers a shortcut holds down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Ctrl.
    pub control: bool,
    /// Alt.
    pub alt: bool,
    /// Shift, which a shortcut of a character with no case never holds.
    pub shift: bool,
    /// Super, the key with the system's logo.
    pub logo: bool,
}

/// A key that types no character, as a shortcut names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// `Enter`, or `Return`.
    Enter,
    /// `Tab`.
    Tab,
    /// `Space`.
    Space,
    /// `Backspace`.
    Backspace,
    /// `Delete`, or `Del`.
    Delete,
    /// `Escape`, or `Esc`.
    Escape,
    /// `Left`.
    Left,
    /// `Right`.
    Right,
    /// `Up`.
    Up,
    /// `Down`.
    Down,
    /// `Home`.
    Home,
    /// `End`.
    End,
    /// `PageUp`.
    PageUp,
    /// `PageDown`.
    PageDown,
    /// `Insert`.
    Insert,
    /// A function key, `F1` to `F24`.
    F(u8),
}

/// The key of a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A named key.
    Named(Named),
    /// The key that types the character, in lower case where it has one.
    Character(char),
}

impl Key {
    /// Whether Shift is a part of a shortcut of the key: of a named key's
    /// and a letter's, but not of a character with no case, which says by
    /// itself whether Shift typed it.
    pub fn takes_shift(self) -> bool {
        match self {
            Key::Named(_) => true,
            Key::Character(character) => character.to_lowercase().ne(character.to_uppercase()),
        }
    }
}

/// A shortcut, read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// What it holds down.
    pub modifiers: Modifiers,
    /// The key it presses.
    pub key: Key,
}

impl Shortcut {
    /// Reads `written`.
    ///
    /// # Errors
    ///
    /// Why `written` is no shortcut, in words for the app's author.
    pub fn parse(written: &str) -> Result<Shortcut, String> {
        let keys: String = written.chars().filter(|character| *character != ' ').collect();
        // `Ctrl++` presses the `+` key, and so does `+` alone.
        let (held, key) = match keys.strip_suffix("++") {
            Some(held) => (held, "+"),
            None if keys == "+" => ("", "+"),
            None => keys.rsplit_once('+').unwrap_or(("", keys.as_str())),
        };
        let key = key_of(key).ok_or_else(|| {
            format!(
                "Shortcut `{written}` names no key: `{key}` is neither a key's name, such as \
                 `Up` or `F5`, nor one character."
            )
        })?;
        let mut modifiers = Modifiers::default();
        for modifier in held.split('+').filter(|_| !held.is_empty()) {
            let holds = match modifier.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut modifiers.control,
                "alt" => &mut modifiers.alt,
                "shift" => &mut modifiers.shift,
                "super" | "meta" => &mut modifiers.logo,
                "" => return Err(format!("Shortcut `{written}` has nothing between two `+`.")),
                _ => {
                    return Err(format!(
                        "Shortcut `{written}` holds `{modifier}`, which is no modifier: Ctrl, \
                         Alt, Shift or Super."
                    ));
                }
            };
            if std::mem::replace(holds, true) {
                return Err(format!("Shortcut `{written}` holds `{modifier}` twice."));
            }
        }
        // `+` is what `=` types with Shift, on the US layout and others.
        let key = match key {
            Key::Character('=') if modifiers.shift => Key::Character('+'),
            key => key,
        };
        modifiers.shift &= key.takes_shift();
        Ok(Shortcut { modifiers, key })
    }
}

/// Reads `written` as the chords pressed one after another: one chord
/// (`Ctrl+S`), or a sequence of two whose chords are separated by a space
/// (`Ctrl+K Ctrl+C`). Spaces beside a `+` belong to its chord.
///
/// # Errors
///
/// Why `written` is no shortcut, in words for the app's author.
pub fn parse_sequence(written: &str) -> Result<Vec<Shortcut>, String> {
    let mut chords: Vec<String> = Vec::new();
    for word in written.split_whitespace() {
        match chords.last_mut() {
            // A `+` alone, first or after a whole chord, is a chord of its own.
            Some(last)
                if last.ends_with('+') && last != "+" && !last.ends_with("++")
                    || word.starts_with('+') && (word != "+" || !whole(last)) =>
            {
                last.push_str(word);
            }
            _ => chords.push(word.to_owned()),
        }
    }
    if chords.len() > 2 {
        return Err(format!(
            "Shortcut `{written}` presses {} chords one after another; a sequence has two.",
            chords.len()
        ));
    }
    let read = chords.iter().map(|chord| Shortcut::parse(chord)).collect::<Result<Vec<_>, _>>()?;
    if read.is_empty() {
        return Err("A shortcut names no key: it is empty.".to_owned());
    }
    Ok(read)
}

/// Whether `chord` has its key, so that a `+` after it does not join a
/// modifier to one.
fn whole(chord: &str) -> bool {
    let key = chord.rsplit_once('+').map_or(chord, |(_, key)| key);
    !["ctrl", "control", "alt", "shift", "super", "meta"].contains(&&*key.to_ascii_lowercase())
}

/// The named key `name` stands for, in either case.
pub fn named(name: &str) -> Option<Named> {
    let lower = name.to_ascii_lowercase();
    if let Some(number) = lower.strip_prefix('f').and_then(|number| number.parse::<u8>().ok()) {
        return (1..=24).contains(&number).then_some(Named::F(number));
    }
    Some(match lower.as_str() {
        "enter" | "return" => Named::Enter,
        "tab" => Named::Tab,
        "space" => Named::Space,
        "backspace" => Named::Backspace,
        "delete" | "del" => Named::Delete,
        "escape" | "esc" => Named::Escape,
        "left" => Named::Left,
        "right" => Named::Right,
        "up" => Named::Up,
        "down" => Named::Down,
        "home" => Named::Home,
        "end" => Named::End,
        "pageup" => Named::PageUp,
        "pagedown" => Named::PageDown,
        "insert" => Named::Insert,
        _ => return None,
    })
}

/// The key `name` names: a named key, or the one character, in lower
/// case where its lower case is one character too.
fn key_of(name: &str) -> Option<Key> {
    if let Some(named) = named(name) {
        return Some(Key::Named(named));
    }
    let mut characters = name.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else { return None };
    let mut lower = character.to_lowercase();
    let character = match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => character,
    };
    Some(Key::Character(character))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(written: &str) -> Shortcut {
        Shortcut::parse(written).unwrap_or_else(|why| panic!("{why}"))
    }

    const CTRL: Modifiers = Modifiers { control: true, alt: false, shift: false, logo: false };

    #[test]
    fn modifiers_read_in_any_order_and_case_and_spaces_count_for_nothing() {
        let both = Modifiers { shift: true, ..CTRL };
        let z = Shortcut { modifiers: both, key: Key::Character('z') };
        assert_eq!(read("Ctrl+Shift+Z"), z);
        assert_eq!(read("shift + control + z"), z);
        assert!(read("Meta+Tab").modifiers.logo);
        let f5 = Shortcut { modifiers: Modifiers::default(), key: Key::Named(Named::F(5)) };
        assert_eq!(read("F5"), f5);
        assert_eq!(read("Alt+PageDown").key, Key::Named(Named::PageDown));
    }

    #[test]
    fn plus_is_a_key_and_shift_is_no_part_of_a_character_with_no_case() {
        let plus = Shortcut { modifiers: CTRL, key: Key::Character('+') };
        assert_eq!(read("Ctrl++"), plus);
        assert_eq!(read("Ctrl+Shift++"), plus);
        assert_eq!(read("Ctrl+Shift+1").modifiers, CTRL);
        assert!(read("Ctrl+Shift+Up").modifiers.shift);
    }

    #[test]
    fn a_shortcut_that_does_not_read_says_why() {
        let refused = |written: &str| Shortcut::parse(written).unwrap_err();
        assert!(refused("Hyper+A").contains("`Hyper`, which is no modifier"));
        assert!(refused("Ctrl+Foo").contains("names no key: `Foo`"));
        assert!(refused("F25").contains("names no key"));
        assert!(refused("Ctrl+").contains("names no key"));
        assert!(refused("Ctrl++A").contains("nothing between two `+`"));
        assert!(refused("Ctrl+Control+A").contains("`Control` twice"));
    }
}
