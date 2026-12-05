#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Clone)]
pub(crate) struct Entry<A> {
    pub key: u128,
    pub depth: u16,
    pub score: i32,
    pub bound: Bound,
    pub proven: bool,
    pub line: ActionPath<A>,
    pub generation: u16,
}

pub(crate) struct Table<A> {
    slots: Vec<Option<Entry<A>>>,
}
impl<A: Clone> Table<A> {
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: std::iter::repeat_with(|| None).take(capacity).collect(),
        }
    }
    fn index(&self, key: u128) -> usize {
        ((key as u64 ^ (key >> 64) as u64) as usize) % self.slots.len()
    }
    pub fn get(&self, key: u128) -> Option<&Entry<A>> {
        if self.slots.is_empty() {
            return None;
        }
        self.slots[self.index(key)]
            .as_ref()
            .filter(|entry| entry.key == key)
    }
    pub fn store(&mut self, entry: Entry<A>) {
        if self.slots.is_empty() {
            return;
        }
        let index = self.index(entry.key);
        let replace = self.slots[index].as_ref().map_or(true, |old| {
            if old.key == entry.key && old.proven != entry.proven {
                return entry.proven;
            }
            old.generation != entry.generation
                || entry.depth >= old.depth
                || (old.key == entry.key && entry.bound == Bound::Exact)
        });
        if replace {
            self.slots[index] = Some(entry);
        }
    }
}
use std::sync::Arc;

/// Search paths share their suffix with children and transposition entries.
/// Public reports materialize a vector once the root has a result.
#[derive(Clone)]
pub(crate) struct ActionPath<A>(Option<Arc<PathStep<A>>>);

struct PathStep<A> {
    action: A,
    next: ActionPath<A>,
}

impl<A> ActionPath<A> {
    pub fn new() -> Self {
        Self(None)
    }

    pub fn prepend(self, action: A) -> Self {
        Self(Some(Arc::new(PathStep { action, next: self })))
    }

    pub fn from_actions(actions: Vec<A>) -> Self {
        actions.into_iter().rev().fold(Self::new(), Self::prepend)
    }

    pub fn first(&self) -> Option<&A> {
        self.0.as_ref().map(|step| &step.action)
    }

    pub fn to_vec(&self) -> Vec<A>
    where
        A: Clone,
    {
        std::iter::successors(self.0.as_deref(), |step| step.next.0.as_deref())
            .map(|step| step.action.clone())
            .collect()
    }
}

impl<A> Drop for PathStep<A> {
    fn drop(&mut self) {
        let mut next = self.next.0.take();
        while let Some(step) = next {
            let Some(mut step) = Arc::into_inner(step) else {
                break;
            };
            next = step.next.0.take();
        }
    }
}
