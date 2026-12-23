// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys of any type, held without their type: an element's key and name,
//! and the keys a model's command touched.

use std::any::{Any, TypeId};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use serde::Serialize;
use toml::Value;

use crate::stored::encode::Tree;

/// A value compared and hashed as itself, whatever its type; two values of
/// different types are never equal.
pub(crate) trait AnyKey: Any + fmt::Debug {
    fn eq_key(&self, other: &dyn AnyKey) -> bool;
    fn hash_key(&self, state: &mut dyn Hasher);
    fn type_name(&self) -> &'static str;
}

impl<K: Hash + Eq + fmt::Debug + 'static> AnyKey for K {
    fn eq_key(&self, other: &dyn AnyKey) -> bool {
        (other as &dyn Any).downcast_ref::<K>() == Some(self)
    }

    fn hash_key(&self, mut state: &mut dyn Hasher) {
        TypeId::of::<K>().hash(&mut state);
        self.hash(&mut state);
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<K>()
    }
}

/// An element's key or name, held on the UI thread.
#[derive(Clone)]
pub(crate) struct ElementKey(Rc<dyn AnyKey>);

impl ElementKey {
    pub(crate) fn new<K: Hash + Eq + fmt::Debug + 'static>(key: K) -> ElementKey {
        ElementKey(Rc::new(key))
    }

    /// The key as a `K`, when it is one.
    pub(crate) fn downcast<K: 'static>(&self) -> Option<&K> {
        (&*self.0 as &dyn Any).downcast_ref()
    }
}

/// A key a model's command touched, which travels with commands and chains
/// to other threads.
/// The key of an item in a model, or of a table's column.
#[derive(Clone)]
pub(crate) struct ModelKey(Arc<dyn AnyKey + Send + Sync>, Encode);

/// The text of a key in its encoding, or none for one that has none.
type Encode = fn(&dyn Any) -> Option<String>;

/// The text of `key` in the encoding a stored value has.
pub(crate) fn encoded<K: Serialize>(key: &K) -> Option<String> {
    match Tree::of(key).ok()?.into_value() {
        Value::String(text) => Some(text),
        value => Some(value.to_string()),
    }
}

impl ModelKey {
    pub(crate) fn new<K: Hash + Eq + fmt::Debug + Send + Sync + 'static>(key: K) -> ModelKey {
        ModelKey(Arc::new(key), |_| None)
    }

    /// The key of an item, which its text names in a file too.
    pub(crate) fn of_item<K>(key: K) -> ModelKey
    where
        K: Hash + Eq + fmt::Debug + Serialize + Send + Sync + 'static,
    {
        ModelKey(Arc::new(key), |key| encoded(key.downcast_ref::<K>()?))
    }

    /// The text that names the item, in the encoding a stored value has:
    /// `3` for an ID made of a number.
    pub(crate) fn text(&self) -> Option<String> {
        (self.1)(&*self.0)
    }

    /// The key's type as the commands folder names it, `note-id` for a
    /// `NoteId`, or none for a type that has no name of its own there, as a
    /// tuple.
    pub(crate) fn kind(&self) -> Option<String> {
        let name = self.0.type_name();
        let name = &name[name.rfind(':').map_or(0, |colon| colon + 1)..];
        name.bytes().all(|byte| byte.is_ascii_alphanumeric()).then(|| kebab(name))
    }

    /// The name of the item among a model's marks, or none for a key that
    /// has no text.
    pub(crate) fn name(&self) -> Option<KeyName> {
        let of = Some((&*self.0 as &dyn Any).type_id());
        Some(KeyName { text: self.text()?, of })
    }

    /// The key as a `K`, when it is one.
    pub(crate) fn downcast<K: 'static>(&self) -> Option<&K> {
        (&*self.0 as &dyn Any).downcast_ref()
    }
}

/// `name`, a type's, in kebab case, as the derives of `dukui-macros` write
/// it in the commands folder: `NoteId` and `NoteID` are both `note-id`.
fn kebab(name: &str) -> String {
    let mut kebab = String::new();
    // Whether the last letter was a small one, over the digits since.
    let mut small = false;
    let mut letters = name.chars().peekable();
    while let Some(letter) = letters.next() {
        let begins = small || letters.peek().is_some_and(|next| next.is_lowercase());
        if letter.is_uppercase() && begins && !kebab.is_empty() {
            kebab.push('-');
        }
        if letter.is_alphabetic() {
            small = letter.is_lowercase();
        }
        kebab.extend(letter.to_lowercase());
    }
    kebab
}

/// What names an item among a model's marks: the text of its key and, while
/// the app runs, the key's type, for a note 3 is not the folder 3. A file
/// keeps the text alone, so a name read from one is of any type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct KeyName {
    text: String,
    of: Option<TypeId>,
}

impl KeyName {
    /// The name `text` as a file holds it.
    pub(crate) fn of_any_type(text: String) -> KeyName {
        KeyName { text, of: None }
    }

    /// The text of the key.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// This name and the one a file holds of it: every name that marks of
    /// the item may be under.
    pub(crate) fn both(self) -> [KeyName; 2] {
        let in_file = KeyName { text: self.text.clone(), of: None };
        [self, in_file]
    }
}

macro_rules! keyed {
    ($name:ident) => {
        impl PartialEq for $name {
            fn eq(&self, other: &$name) -> bool {
                self.0.eq_key(&*other.0)
            }
        }

        impl Eq for $name {}

        impl Hash for $name {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.0.hash_key(state);
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&*self.0, f)
            }
        }
    };
}

keyed!(ElementKey);
keyed!(ModelKey);

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{ElementKey, KeyName, ModelKey};

    #[test]
    fn keys_of_one_type_compare_by_value_and_of_two_never() {
        assert_eq!(ElementKey::new("title"), ElementKey::new("title"));
        assert_ne!(ElementKey::new(1_u64), ElementKey::new(1_u32));
        let set: HashSet<ModelKey> =
            [ModelKey::new(4_u64), ModelKey::new(4_u64), ModelKey::new(4_i64)].into();
        assert_eq!(set.len(), 2);
        assert_eq!(ModelKey::new(9_u64).downcast::<u64>(), Some(&9));
        assert_eq!(format!("{:?}", ElementKey::new("title")), "\"title\"");
    }

    #[test]
    fn an_item_s_key_has_the_text_a_file_holds() {
        #[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize)]
        struct DraftId(u64);

        let text = |key: ModelKey| key.text();
        assert_eq!(text(ModelKey::of_item(DraftId(3))).as_deref(), Some("3"));
        assert_eq!(text(ModelKey::of_item(3_u32)).as_deref(), Some("3"));
        assert_eq!(text(ModelKey::of_item("inbox".to_owned())).as_deref(), Some("inbox"));
        assert_ne!(
            text(ModelKey::of_item((1_u32, "a".to_owned()))),
            text(ModelKey::of_item((1_u32, "b".to_owned())))
        );
        assert_eq!(text(ModelKey::new(3_u32)), None);
    }

    #[test]
    fn a_key_s_kind_is_its_type_as_the_commands_folder_names_it() {
        #[derive(Debug, PartialEq, Eq, Hash)]
        struct NoteId(u64);
        #[derive(Debug, PartialEq, Eq, Hash)]
        struct MIDIPortID(u64);

        assert_eq!(ModelKey::new(NoteId(3)).kind().as_deref(), Some("note-id"));
        assert_eq!(ModelKey::new(MIDIPortID(3)).kind().as_deref(), Some("midi-port-id"));
        #[derive(Debug, PartialEq, Eq, Hash)]
        struct SHA256Sum(u64);
        assert_eq!(ModelKey::new(SHA256Sum(3)).kind().as_deref(), Some("sha256-sum"));
        assert_eq!(ModelKey::new((3_u32, "a")).kind(), None);
    }

    #[test]
    fn a_key_s_name_tells_types_apart_but_for_one_of_a_file() {
        let name = |key: ModelKey| key.name().unwrap();
        assert_eq!(name(ModelKey::of_item(3_u32)), name(ModelKey::of_item(3_u32)));
        assert_ne!(name(ModelKey::of_item(3_u32)), name(ModelKey::of_item(3_u64)));
        let [typed, in_file] = name(ModelKey::of_item(3_u32)).both();
        assert_eq!(typed, name(ModelKey::of_item(3_u32)));
        assert_eq!(in_file, KeyName::of_any_type("3".to_owned()));
        assert_eq!(ModelKey::new(3_u32).name(), None);
    }
}
