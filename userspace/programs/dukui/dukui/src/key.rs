// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys of any type, held without their type: an element's key and name,
//! and the keys a model's command touched.

use std::any::{Any, TypeId};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

/// A value compared and hashed as itself, whatever its type; two values of
/// different types are never equal.
pub(crate) trait AnyKey: Any + fmt::Debug {
    fn eq_key(&self, other: &dyn AnyKey) -> bool;
    fn hash_key(&self, state: &mut dyn Hasher);
}

impl<K: Hash + Eq + fmt::Debug + 'static> AnyKey for K {
    fn eq_key(&self, other: &dyn AnyKey) -> bool {
        (other as &dyn Any).downcast_ref::<K>() == Some(self)
    }

    fn hash_key(&self, mut state: &mut dyn Hasher) {
        TypeId::of::<K>().hash(&mut state);
        self.hash(&mut state);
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
    #[cfg(feature = "testing")]
    pub(crate) fn downcast<K: 'static>(&self) -> Option<&K> {
        (&*self.0 as &dyn Any).downcast_ref()
    }
}

/// A key a model's command touched, which travels with commands and chains
/// to other threads.
#[derive(Clone)]
pub(crate) struct ModelKey(Arc<dyn AnyKey + Send + Sync>);

impl ModelKey {
    pub(crate) fn new<K: Hash + Eq + fmt::Debug + Send + Sync + 'static>(key: K) -> ModelKey {
        ModelKey(Arc::new(key))
    }

    /// The key as a `K`, when it is one.
    pub(crate) fn downcast<K: 'static>(&self) -> Option<&K> {
        (&*self.0 as &dyn Any).downcast_ref()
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

    use super::{ElementKey, ModelKey};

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
}
