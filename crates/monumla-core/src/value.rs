use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug, Default)]
pub struct StateMap(Option<Arc<StateMapSnapshot>>);

type Entries = BTreeMap<Cow<'static, str>, StateValue>;

#[derive(Clone, Debug, Default)]
struct StateMapSnapshot {
    entries: Entries,
    digest: OnceLock<u128>,
    reflexive: OnceLock<bool>,
}

static EMPTY: StateMapSnapshot = StateMapSnapshot {
    entries: BTreeMap::new(),
    digest: OnceLock::new(),
    reflexive: OnceLock::new(),
};

impl PartialEq for StateMap {
    fn eq(&self, other: &Self) -> bool {
        let left = self.snapshot();
        let right = other.snapshot();
        if std::ptr::eq(left, right) {
            return self.is_reflexive();
        }
        left.entries == right.entries
    }
}

impl std::hash::Hash for StateMap {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.snapshot().entries.hash(hasher);
    }
}

impl Serialize for StateMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.snapshot().entries.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StateMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = BTreeMap::deserialize(deserializer)?;
        Ok(if entries.is_empty() {
            Self::new()
        } else {
            Self(Some(Arc::new(StateMapSnapshot {
                entries,
                digest: OnceLock::new(),
                reflexive: OnceLock::new(),
            })))
        })
    }
}

impl StateMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &str) -> Option<&StateValue> {
        self.0.as_ref()?.entries.get(key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut StateValue> {
        self.0.as_ref()?;
        self.entries_mut().get_mut(key)
    }

    pub fn insert(
        &mut self,
        key: impl Into<String>,
        value: impl Into<StateValue>,
    ) -> Option<StateValue> {
        self.entries_mut()
            .insert(Cow::Owned(key.into()), value.into())
    }

    pub fn insert_static(
        &mut self,
        key: &'static str,
        value: impl Into<StateValue>,
    ) -> Option<StateValue> {
        self.entries_mut().insert(Cow::Borrowed(key), value.into())
    }

    pub fn remove(&mut self, key: &str) -> Option<StateValue> {
        self.0.as_ref()?;
        self.entries_mut().remove(key)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.snapshot().entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &StateValue)> {
        self.snapshot()
            .entries
            .iter()
            .map(|(key, value)| (key.as_ref(), value))
    }

    /// The content key is shared by snapshots until a branch edits this map.
    pub fn semantic_digest(&self) -> u128 {
        let snapshot = self.snapshot();
        *snapshot
            .digest
            .get_or_init(|| crate::fingerprint(&snapshot.entries))
    }

    pub(crate) fn is_reflexive(&self) -> bool {
        let snapshot = self.snapshot();
        *snapshot
            .reflexive
            .get_or_init(|| snapshot.entries.values().all(StateValue::is_reflexive))
    }

    fn snapshot(&self) -> &StateMapSnapshot {
        self.0.as_deref().unwrap_or(&EMPTY)
    }

    fn entries_mut(&mut self) -> &mut Entries {
        let snapshot = Arc::make_mut(self.0.get_or_insert_with(Arc::default));
        snapshot.digest.take();
        snapshot.reflexive.take();
        &mut snapshot.entries
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum StateValue {
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    String(String),
    List(Vec<StateValue>),
    Map(StateMap),
}

impl StateValue {
    fn is_reflexive(&self) -> bool {
        match self {
            Self::F64(number) => !number.is_nan(),
            Self::List(values) => values.iter().all(Self::is_reflexive),
            Self::Map(state) => state.is_reflexive(),
            _ => true,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::I64(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::U64(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }
}

impl From<bool> for StateValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for StateValue {
    fn from(value: i64) -> Self {
        Self::I64(value)
    }
}

impl From<u64> for StateValue {
    fn from(value: u64) -> Self {
        Self::U64(value)
    }
}

impl From<u32> for StateValue {
    fn from(value: u32) -> Self {
        Self::U64(u64::from(value))
    }
}

impl From<f64> for StateValue {
    fn from(value: f64) -> Self {
        Self::F64(value)
    }
}

impl From<String> for StateValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for StateValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<Vec<StateValue>> for StateValue {
    fn from(value: Vec<StateValue>) -> Self {
        Self::List(value)
    }
}

impl From<StateMap> for StateValue {
    fn from(value: StateMap) -> Self {
        Self::Map(value)
    }
}

// Canonicalize signed zero because f64 equality considers +0 and -0 equal.
impl std::hash::Hash for StateValue {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::Bool(v) => v.hash(hasher),
            Self::I64(v) => v.hash(hasher),
            Self::U64(v) => v.hash(hasher),
            Self::F64(v) => (if *v == 0.0 { 0 } else { v.to_bits() }).hash(hasher),
            Self::String(v) => v.hash(hasher),
            Self::List(v) => v.hash(hasher),
            Self::Map(v) => v.hash(hasher),
        }
    }
}

#[cfg(test)]
mod sharing_tests {
    use super::*;

    #[test]
    fn equality_of_shared_maps_still_observes_nested_nan() {
        let mut original = StateMap::new();
        original.insert("items", StateValue::List(vec![StateValue::F64(0.0)]));
        assert_eq!(original, original.clone());
        let mut branch = original.clone();
        let Some(StateValue::List(items)) = branch.get_mut("items") else {
            panic!("expected an item list");
        };
        items[0] = StateValue::F64(f64::NAN);
        assert_ne!(branch, branch.clone());
        assert_eq!(original, original.clone());
    }

    #[test]
    fn static_metadata_keys_have_the_same_content_as_owned_keys() {
        let mut shared = StateMap::new();
        shared.insert_static("actor", 4_u64);
        shared.insert_static("move_kind", "normal");
        let mut owned = StateMap::new();
        owned.insert("actor".to_string(), 4_u64);
        owned.insert("move_kind".to_string(), "normal");
        let raw = BTreeMap::from([
            ("actor".to_string(), StateValue::U64(4)),
            ("move_kind".to_string(), StateValue::String("normal".into())),
        ]);
        assert_eq!(shared, owned);
        assert_eq!(shared.semantic_digest(), crate::fingerprint(&raw));
    }
    #[test]
    fn branches_keep_nested_values_isolated() {
        let mut nested = StateMap::new();
        nested.insert("count", 3_u64);
        let mut original = StateMap::new();
        original.insert("nested", nested);
        original.insert("keep", true);
        let before = original.semantic_digest();
        assert_eq!(before, crate::fingerprint(&original));
        let mut branch = original.clone();
        assert_eq!(branch.semantic_digest(), before);
        let StateValue::Map(child) = branch.get_mut("nested").unwrap() else {
            panic!()
        };
        child.insert("count", 9_u64);
        branch.remove("keep");
        branch.insert("new", false);
        let StateValue::Map(child) = original.get("nested").unwrap() else {
            panic!()
        };
        assert_eq!(child.get("count").and_then(StateValue::as_u64), Some(3));
        assert!(original.contains_key("keep"));
        assert_eq!(original.semantic_digest(), before);
        assert_eq!(branch.semantic_digest(), crate::fingerprint(&branch));
        assert_ne!(branch.semantic_digest(), before);
        assert!(!original.contains_key("new"));
        assert_eq!(original, original.clone());
    }
}
