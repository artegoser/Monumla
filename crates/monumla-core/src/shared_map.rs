use crate::fingerprint::semantic_fingerprint;
use serde::{Deserialize, Serialize};
use std::{
    collections::{btree_map, BTreeMap},
    hash::{Hash, Hasher},
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

/// An ordered map shared between immutable state snapshots until the first edit.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SharedMap<K: Ord, V>(Arc<MapSnapshot<K, V>>);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct MapSnapshot<K: Ord, V> {
    entries: BTreeMap<K, V>,
    #[serde(skip)]
    digest: OnceLock<u128>,
}

impl<K: Ord, V> SharedMap<K, V> {
    pub fn new() -> Self {
        BTreeMap::new().into()
    }

    pub(crate) fn semantic_digest(&self) -> u128
    where
        K: Hash,
        V: Hash,
    {
        *self
            .0
            .digest
            .get_or_init(|| semantic_fingerprint(&self.0.entries))
    }
}

impl<K: Ord, V> Default for SharedMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Ord, V> From<BTreeMap<K, V>> for SharedMap<K, V> {
    fn from(entries: BTreeMap<K, V>) -> Self {
        Self(Arc::new(MapSnapshot {
            entries,
            digest: OnceLock::new(),
        }))
    }
}

impl<K: Ord, V> FromIterator<(K, V)> for SharedMap<K, V> {
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> Self {
        BTreeMap::from_iter(iter).into()
    }
}

impl<K: Ord, V> Deref for SharedMap<K, V> {
    type Target = BTreeMap<K, V>;

    fn deref(&self) -> &Self::Target {
        &self.0.entries
    }
}

impl<K: Ord + Clone, V: Clone> DerefMut for SharedMap<K, V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        let snapshot = Arc::make_mut(&mut self.0);
        snapshot.digest.take();
        &mut snapshot.entries
    }
}

impl<K: Ord, V: PartialEq> PartialEq for SharedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.0.entries == other.0.entries
    }
}

impl<K: Ord + Hash, V: Hash> Hash for SharedMap<K, V> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.entries.hash(state);
    }
}

impl<'a, K: Ord, V> IntoIterator for &'a SharedMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = btree_map::Iter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, K: Ord + Clone, V: Clone> IntoIterator for &'a mut SharedMap<K, V> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = btree_map::IterMut<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<K: Ord + Clone, V: Clone> IntoIterator for SharedMap<K, V> {
    type Item = (K, V);
    type IntoIter = btree_map::IntoIter<K, V>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.0).entries.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_maps_preserve_the_ordered_map_hash_and_isolate_branches() {
        let raw = BTreeMap::from([(1, "one"), (2, "two")]);
        let original: SharedMap<_, _> = raw.clone().into();
        assert_eq!(crate::fingerprint(&original), crate::fingerprint(&raw));
        let mut branch = original.clone();
        assert!(Arc::ptr_eq(&original.0, &branch.0));
        let before = original.semantic_digest();
        branch.insert(3, "three");
        assert!(!Arc::ptr_eq(&original.0, &branch.0));
        assert_ne!(before, branch.semantic_digest());
        assert_eq!(before, original.semantic_digest());
    }
}
