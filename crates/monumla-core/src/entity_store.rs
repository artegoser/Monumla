use crate::{EntityId, EntityState};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{btree_map, BTreeMap},
    fmt,
    hash::{Hash, Hasher},
    ops::{Deref, DerefMut},
    slice,
    sync::OnceLock,
};

type Ordered = BTreeMap<EntityId, EntityState>;
type Slot = Option<(EntityId, EntityState)>;

const DENSE_ID_LIMIT: usize = 128;

/// Ordered entity storage with direct indexing for small, densely assigned IDs.
///
/// The ordered map view remains available for callers that need its full API.
pub struct EntityStore {
    storage: Storage,
    ordered_view: OnceLock<Box<Ordered>>,
}

#[derive(Clone)]
enum Storage {
    Dense { slots: Vec<Slot>, len: usize },
    Sparse(Ordered),
}

impl EntityStore {
    pub fn new() -> Self {
        Self {
            storage: Storage::Dense {
                slots: Vec::new(),
                len: 0,
            },
            ordered_view: OnceLock::new(),
        }
    }

    pub fn len(&self) -> usize {
        match &self.storage {
            Storage::Dense { len, .. } => *len,
            Storage::Sparse(entries) => entries.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, id: &EntityId) -> Option<&EntityState> {
        match &self.storage {
            Storage::Dense { slots, .. } => slots
                .get(id.get() as usize)?
                .as_ref()
                .map(|(_, entity)| entity),
            Storage::Sparse(entries) => entries.get(id),
        }
    }

    pub fn get_mut(&mut self, id: &EntityId) -> Option<&mut EntityState> {
        self.ordered_view.take();
        match &mut self.storage {
            Storage::Dense { slots, .. } => slots
                .get_mut(id.get() as usize)?
                .as_mut()
                .map(|(_, entity)| entity),
            Storage::Sparse(entries) => entries.get_mut(id),
        }
    }

    pub fn contains_key(&self, id: &EntityId) -> bool {
        self.get(id).is_some()
    }

    pub fn insert(&mut self, id: EntityId, entity: EntityState) -> Option<EntityState> {
        self.ordered_view.take();
        let index = id.get() as usize;
        if let Storage::Dense { slots, len } = &mut self.storage {
            if index < DENSE_ID_LIMIT && index <= 4 * (*len + 1) {
                if slots.len() <= index {
                    slots.resize_with(index + 1, || None);
                }
                let old = slots[index].replace((id, entity));
                *len += usize::from(old.is_none());
                return old.map(|(_, entity)| entity);
            }
        }
        self.deref_mut().insert(id, entity)
    }

    pub fn remove(&mut self, id: &EntityId) -> Option<EntityState> {
        self.ordered_view.take();
        match &mut self.storage {
            Storage::Dense { slots, len } => {
                let (_, entity) = slots.get_mut(id.get() as usize)?.take()?;
                *len -= 1;
                Some(entity)
            }
            Storage::Sparse(entries) => entries.remove(id),
        }
    }

    pub fn iter(&self) -> EntityIter<'_> {
        let inner = match &self.storage {
            Storage::Dense { slots, .. } => Iter::Dense(slots.iter()),
            Storage::Sparse(entries) => Iter::Sparse(entries.iter()),
        };
        EntityIter {
            inner,
            remaining: self.len(),
        }
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &EntityId> + ExactSizeIterator {
        self.iter().map(|(id, _)| id)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &EntityState> + ExactSizeIterator {
        self.iter().map(|(_, entity)| entity)
    }
}

impl Default for EntityStore {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for EntityStore {
    fn clone(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            ordered_view: OnceLock::new(),
        }
    }
}

impl fmt::Debug for EntityStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl PartialEq for EntityStore {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Hash for EntityStore {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.deref().hash(state);
    }
}

impl Serialize for EntityStore {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de> Deserialize<'de> for EntityStore {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ordered::deserialize(deserializer).map(Self::from)
    }
}

impl From<Ordered> for EntityStore {
    fn from(entries: Ordered) -> Self {
        let storage = match entries.last_key_value() {
            None => Storage::Dense {
                slots: Vec::new(),
                len: 0,
            },
            Some((last, _)) => {
                let len = entries.len();
                let index = last.get() as usize;
                if index < DENSE_ID_LIMIT && index <= 4 * (len + 1) {
                    let mut slots = Vec::new();
                    slots.resize_with(index + 1, || None);
                    for (id, entity) in entries {
                        slots[id.get() as usize] = Some((id, entity));
                    }
                    Storage::Dense { slots, len }
                } else {
                    Storage::Sparse(entries)
                }
            }
        };
        Self {
            storage,
            ordered_view: OnceLock::new(),
        }
    }
}

impl FromIterator<(EntityId, EntityState)> for EntityStore {
    fn from_iter<T: IntoIterator<Item = (EntityId, EntityState)>>(iter: T) -> Self {
        Self::from(Ordered::from_iter(iter))
    }
}

impl Deref for EntityStore {
    type Target = Ordered;

    fn deref(&self) -> &Self::Target {
        match &self.storage {
            Storage::Sparse(entries) => entries,
            Storage::Dense { .. } => self.ordered_view.get_or_init(|| {
                Box::new(
                    self.iter()
                        .map(|(&id, entity)| (id, entity.clone()))
                        .collect(),
                )
            }),
        }
    }
}

impl DerefMut for EntityStore {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if let Storage::Dense { slots, .. } = &mut self.storage {
            let entries = if let Some(view) = self.ordered_view.take() {
                *view
            } else {
                std::mem::take(slots).into_iter().flatten().collect()
            };
            self.storage = Storage::Sparse(entries);
        }
        let Storage::Sparse(entries) = &mut self.storage else {
            unreachable!();
        };
        entries
    }
}

impl IntoIterator for EntityStore {
    type Item = (EntityId, EntityState);
    type IntoIter = btree_map::IntoIter<EntityId, EntityState>;

    fn into_iter(mut self) -> Self::IntoIter {
        std::mem::take(self.deref_mut()).into_iter()
    }
}

impl<'a> IntoIterator for &'a EntityStore {
    type Item = (&'a EntityId, &'a EntityState);
    type IntoIter = EntityIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut EntityStore {
    type Item = (&'a EntityId, &'a mut EntityState);
    type IntoIter = btree_map::IterMut<'a, EntityId, EntityState>;

    fn into_iter(self) -> Self::IntoIter {
        self.deref_mut().iter_mut()
    }
}

pub struct EntityIter<'a> {
    inner: Iter<'a>,
    remaining: usize,
}

enum Iter<'a> {
    Dense(slice::Iter<'a, Slot>),
    Sparse(btree_map::Iter<'a, EntityId, EntityState>),
}

impl<'a> Iterator for EntityIter<'a> {
    type Item = (&'a EntityId, &'a EntityState);

    fn next(&mut self) -> Option<Self::Item> {
        let entry = match &mut self.inner {
            Iter::Dense(iter) => iter
                .find_map(Option::as_ref)
                .map(|(id, entity)| (id, entity)),
            Iter::Sparse(iter) => iter.next(),
        }?;
        self.remaining -= 1;
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl DoubleEndedIterator for EntityIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let entry = match &mut self.inner {
            Iter::Dense(iter) => iter
                .rev()
                .find_map(Option::as_ref)
                .map(|(id, entity)| (id, entity)),
            Iter::Sparse(iter) => iter.next_back(),
        }?;
        self.remaining -= 1;
        Some(entry)
    }
}

impl ExactSizeIterator for EntityIter<'_> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntityTypeId, PlayerId, Position};

    fn entity(id: EntityId) -> EntityState {
        EntityState::new(
            id,
            EntityTypeId::new(1),
            PlayerId::new(1),
            Position::new(0, 0),
        )
    }

    #[test]
    fn dense_and_sparse_stores_preserve_order_and_content_hashes() {
        let one = EntityId::new(1);
        let two = EntityId::new(2);
        let large = EntityId::new(u32::MAX);
        let mut dense = EntityStore::new();
        dense.insert(two, entity(two));
        dense.insert(one, entity(one));
        assert!(matches!(dense.storage, Storage::Dense { .. }));
        assert_eq!(dense.keys().copied().collect::<Vec<_>>(), [one, two]);
        let raw = Ordered::from([(one, entity(one)), (two, entity(two))]);
        assert_eq!(crate::fingerprint(&dense), crate::fingerprint(&raw));
        assert_eq!(dense.remove(&one), raw.get(&one).cloned());
        assert_eq!(dense.keys().copied().collect::<Vec<_>>(), [two]);

        let mut sparse = dense.clone();
        sparse.insert(large, entity(large));
        assert!(matches!(sparse.storage, Storage::Sparse(_)));
        assert!(sparse.get(&large).is_some());
        assert_eq!(sparse.remove(&large), Some(entity(large)));
        assert_eq!(sparse, dense);
        assert_eq!(crate::fingerprint(&dense), crate::fingerprint(&sparse));
    }

    #[test]
    fn ordered_map_views_follow_mutations() {
        let id = EntityId::new(1);
        let changed = Position::new(1, 0);
        let mut store = EntityStore::new();
        store.insert(id, entity(id));
        assert_eq!(
            store.range(..).next().unwrap().1.position,
            Position::new(0, 0)
        );
        store.get_mut(&id).unwrap().position = changed;
        assert_eq!(store.range(..).next().unwrap().1.position, changed);
        store
            .entry(id)
            .and_modify(|entity| entity.position = Position::new(2, 0));
        assert_eq!(store.get(&id).unwrap().position, Position::new(2, 0));
    }
}
