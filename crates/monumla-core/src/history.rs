use crate::{
    CoreError, EntityId, EntityState, GameState, PlayerId, PresentationCue, StateDelta, StateMap,
    Transaction,
};
use foldhash::fast::RandomState;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Arc, Mutex, OnceLock, Weak},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecordedAction {
    pub kind: String,
    pub data: StateMap,
}

impl RecordedAction {
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            data: StateMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepRecord {
    pub before: GameState,
    pub after: GameState,
    pub action: RecordedAction,
    pub delta: StateDelta,
    pub presentation: Vec<PresentationCue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnRecord {
    /// Accepted interaction inputs, excluding cancelled unplayed drafts.
    #[serde(default)]
    pub input: crate::TurnInput,
    pub actor: PlayerId,
    pub before: GameState,
    pub steps: Vec<StepRecord>,
    pub after: GameState,
    #[serde(default)]
    pub synthetic: bool,
}

/// A bounded cache of facts derived solely from an immutable committed turn.
/// Branches share `Arc<TurnRecord>` values, so they can reuse the same facts.
pub struct TurnMemo<T> {
    entries: Mutex<HashMap<usize, TurnMemoEntry<T>, RandomState>>,
}

struct TurnMemoEntry<T> {
    turn: Weak<TurnRecord>,
    value: Arc<T>,
}

impl<T> Default for TurnMemo<T> {
    fn default() -> Self {
        Self {
            entries: Mutex::default(),
        }
    }
}

impl<T> TurnMemo<T> {
    pub fn get_or_compute<E>(
        &self,
        turn: &Arc<TurnRecord>,
        compute: impl FnOnce(&TurnRecord) -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        let key = Arc::as_ptr(turn) as usize;
        if let Some(entry) = self.entries.lock().unwrap().get(&key) {
            return Ok(entry.value.clone());
        }
        let value = Arc::new(compute(turn)?);
        let mut entries = self.entries.lock().unwrap();
        if entries.len() >= 1024 {
            entries.retain(|_, entry| entry.turn.strong_count() > 0);
        }
        if entries.len() < 1024 {
            // The weak reference holds the allocation address until eviction.
            entries.insert(
                key,
                TurnMemoEntry {
                    turn: Arc::downgrade(turn),
                    value: value.clone(),
                },
            );
        }
        Ok(value)
    }
}

#[derive(Clone, Default)]
pub struct History {
    last: Option<Arc<HistoryEntry>>,
    first: Option<Arc<TurnRecord>>,
    len: usize,
    // Keep materialized views on live handles, so a long log does not retain
    // a separate chronological vector for each of its historical prefixes.
    turns: OnceLock<Arc<Vec<Arc<TurnRecord>>>>,
}

struct HistoryEntry {
    turn: Arc<TurnRecord>,
    previous: Option<Arc<HistoryEntry>>,
    digest: OnceLock<u128>,
}

impl Drop for HistoryEntry {
    fn drop(&mut self) {
        // Release a uniquely owned prefix iteratively, even for long imported logs.
        let mut previous = self.previous.take();
        while let Some(entry) = previous {
            let Some(mut entry) = Arc::into_inner(entry) else {
                break;
            };
            previous = entry.previous.take();
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "History")]
struct HistoryWire<T> {
    turns: T,
}

impl Serialize for History {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        HistoryWire {
            turns: self.turns(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for History {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = HistoryWire::<Vec<Arc<TurnRecord>>>::deserialize(deserializer)?;
        let mut history = Self::default();
        for turn in wire.turns {
            history.push(turn);
        }
        Ok(history)
    }
}

impl std::fmt::Debug for History {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("History")
            .field("turns", &self.turns())
            .finish()
    }
}

impl PartialEq for History {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.turns_newest_first().eq(other.turns_newest_first())
    }
}

impl History {
    pub fn empty() -> &'static Self {
        static EMPTY: OnceLock<History> = OnceLock::new();
        EMPTY.get_or_init(Self::default)
    }

    /// True when both histories share the same immutable log.
    pub fn shares_records(&self, other: &Self) -> bool {
        match (&self.last, &other.last) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    /// Borrows a chronological view of the log, gathering it on first use.
    pub fn turns(&self) -> &[Arc<TurnRecord>] {
        if self.is_empty() {
            return &[];
        }
        self.turns.get_or_init(|| {
            let mut turns = Vec::with_capacity(self.len);
            turns.extend(self.turns_newest_first().cloned());
            turns.reverse();
            Arc::new(turns)
        })
    }

    pub fn first_turn(&self) -> Option<&Arc<TurnRecord>> {
        self.first.as_ref()
    }

    /// Visits the most recent records first without gathering a slice.
    pub fn turns_newest_first(&self) -> impl Iterator<Item = &Arc<TurnRecord>> {
        std::iter::successors(self.last.as_deref(), |entry| entry.previous.as_deref())
            .map(|entry| &entry.turn)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.last.is_none()
    }

    pub fn previous_turn(&self) -> Option<&TurnRecord> {
        self.last.as_ref().map(|entry| entry.turn.as_ref())
    }

    pub fn last_step(&self) -> Option<&StepRecord> {
        self.previous_turn()?.steps.last()
    }

    /// Returns a state at a committed turn boundary.
    /// Boundary `0` is the state before the first recorded turn. Boundary `n`
    /// is the state after turn `n - 1`.
    pub fn state_at_turn_boundary(&self, boundary: usize) -> Option<&GameState> {
        if boundary == 0 {
            return self.first_turn().map(|turn| &turn.before);
        }
        if boundary == self.len {
            return self.previous_turn().map(|turn| &turn.after);
        }
        self.turns().get(boundary - 1).map(|turn| &turn.after)
    }

    pub fn entity_at_turn_boundary(
        &self,
        entity: EntityId,
        boundary: usize,
    ) -> Option<&EntityState> {
        self.state_at_turn_boundary(boundary)
            .and_then(|state| state.entities.get(&entity))
    }

    /// Returns a cloned history with one contiguous committed turn appended.
    /// Useful for rules that need to evaluate the immediate consequences of a
    /// candidate completed turn without mutating the real game timeline.
    pub fn with_appended(&self, turn: impl Into<Arc<TurnRecord>>) -> Result<Self, CoreError> {
        let turn = turn.into();
        if let Some(previous) = self.previous_turn() {
            if previous.after != turn.before {
                return Err(CoreError::TurnStateMismatch);
            }
        }
        Ok(self.fork_with_record(turn))
    }

    fn fork_with_record(&self, turn: impl Into<Arc<TurnRecord>>) -> Self {
        let mut next = Self {
            last: self.last.clone(),
            first: self.first.clone(),
            len: self.len,
            turns: OnceLock::new(),
        };
        next.push(turn);
        next
    }

    fn digest(&self) -> u128 {
        let Some(last) = &self.last else {
            return 0;
        };
        *last.digest.get_or_init(|| {
            let mut previous = last.previous.as_deref();
            let prefix = match previous {
                None => 0,
                Some(entry) if entry.digest.get().is_some() => *entry.digest.get().unwrap(),
                Some(_) => {
                    let mut pending = Vec::new();
                    let mut prefix = 0;
                    while let Some(entry) = previous {
                        if let Some(digest) = entry.digest.get() {
                            prefix = *digest;
                            break;
                        }
                        pending.push(entry);
                        previous = entry.previous.as_deref();
                    }
                    for entry in pending.into_iter().rev() {
                        prefix = *entry
                            .digest
                            .get_or_init(|| append_digest(prefix, &entry.turn));
                    }
                    prefix
                }
            };
            append_digest(prefix, &last.turn)
        })
    }

    fn push(&mut self, turn: impl Into<Arc<TurnRecord>>) {
        let turn = turn.into();
        self.turns.take();
        if self.last.is_none() {
            self.first = Some(turn.clone());
        }
        self.last = Some(Arc::new(HistoryEntry {
            turn,
            previous: self.last.take(),
            digest: OnceLock::new(),
        }));
        self.len += 1;
    }

    fn pop(&mut self) -> Option<Arc<TurnRecord>> {
        let entry = self.last.take()?;
        self.turns.take();
        self.last = entry.previous.clone();
        self.len -= 1;
        if self.last.is_none() {
            self.first = None;
        }
        Some(entry.turn.clone())
    }
}

fn append_digest(prefix: u128, turn: &TurnRecord) -> u128 {
    struct Identity<'a>(&'a TurnRecord);
    impl Hash for Identity<'_> {
        fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
            let turn = self.0;
            turn.actor.hash(hasher);
            turn.synthetic.hash(hasher);
            turn.before.semantic_digest().hash(hasher);
            turn.after.semantic_digest().hash(hasher);
            turn.steps.len().hash(hasher);
            for step in &turn.steps {
                step.before.semantic_digest().hash(hasher);
                step.after.semantic_digest().hash(hasher);
                step.action.kind.hash(hasher);
                step.action.data.hash(hasher);
            }
        }
    }
    crate::fingerprint::semantic_fingerprint(&(prefix, Identity(turn)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransactionResult<T> {
    pub value: T,
    pub delta: StateDelta,
    pub presentation: Vec<PresentationCue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TurnSession {
    pub input: crate::TurnInput,
    pub actor: PlayerId,
    pub before: GameState,
    pub working: GameState,
    pub steps: Vec<StepRecord>,
    synthetic: bool,
}

impl TurnSession {
    pub fn new(state: &GameState, actor: PlayerId) -> Result<Self, CoreError> {
        if !state.players.contains_key(&actor) {
            return Err(CoreError::TurnActorNotFound(actor));
        }
        Ok(Self {
            input: crate::TurnInput::default(),
            actor,
            before: state.clone(),
            working: state.clone(),
            steps: Vec::new(),
            synthetic: false,
        })
    }

    pub fn mark_synthetic(&mut self) {
        self.synthetic = true;
    }

    pub fn is_synthetic(&self) -> bool {
        self.synthetic
    }

    pub fn apply_step<T>(
        &mut self,
        action: RecordedAction,
        operation: impl FnOnce(&mut GameState) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let result =
            self.apply_transaction(action, |transaction| operation(transaction.raw_state_mut()))?;
        Ok(result.value)
    }

    pub fn apply_transaction<T, E>(
        &mut self,
        action: RecordedAction,
        operation: impl FnOnce(&mut Transaction) -> Result<T, E>,
    ) -> Result<TransactionResult<T>, E>
    where
        E: From<CoreError>,
    {
        let before = self.working.clone();
        let mut transaction = Transaction::new(&before);
        let value = operation(&mut transaction)?;
        let outcome = transaction.finish().map_err(E::from)?;

        self.working = outcome.state.clone();
        self.steps.push(StepRecord {
            before,
            after: outcome.state,
            action,
            delta: outcome.delta.clone(),
            presentation: outcome.presentation.clone(),
        });

        Ok(TransactionResult {
            value,
            delta: outcome.delta,
            presentation: outcome.presentation,
        })
    }

    /// Creates a validated candidate state without recording it as a real step.
    pub fn speculate<T>(
        &self,
        operation: impl FnOnce(&mut GameState) -> Result<T, CoreError>,
    ) -> Result<(GameState, T), CoreError> {
        self.working.speculate(operation)
    }

    pub fn rollback(self) -> GameState {
        self.before
    }

    fn into_record(self) -> TurnRecord {
        TurnRecord {
            input: self.input,
            actor: self.actor,
            before: self.before,
            steps: self.steps,
            after: self.working,
            synthetic: self.synthetic,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameTimeline {
    current: GameState,
    history: History,
    redo: Vec<Arc<TurnRecord>>,
    #[serde(skip)]
    digest: OnceLock<u128>,
}

impl PartialEq for GameTimeline {
    fn eq(&self, other: &Self) -> bool {
        self.current == other.current && self.history == other.history && self.redo == other.redo
    }
}

impl GameTimeline {
    pub fn new(current: GameState) -> Result<Self, CoreError> {
        current.validate()?;
        Ok(Self {
            current,
            history: History::default(),
            redo: Vec::new(),
            digest: OnceLock::new(),
        })
    }

    /// Content identity with shared state digests; all committed history remains significant.
    pub fn semantic_digest(&self) -> u128 {
        *self.digest.get_or_init(|| {
            crate::fingerprint::semantic_fingerprint(&(
                self.current.semantic_digest(),
                self.history.len(),
                self.history.digest(),
            ))
        })
    }

    pub fn current(&self) -> &GameState {
        &self.current
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn begin_turn(&self, actor: PlayerId) -> Result<TurnSession, CoreError> {
        TurnSession::new(&self.current, actor)
    }

    pub fn commit_turn(&mut self, session: TurnSession) -> Result<&TurnRecord, CoreError> {
        let record = self.checked_record(session)?;
        self.digest.take();
        self.current = record.after.clone();
        self.redo.clear();
        self.history.push(record);
        Ok(self.history.previous_turn().expect("turn was just pushed"))
    }

    /// Commits a completed turn on a branch sharing this timeline's prefix.
    pub fn fork_with_turn(&self, session: TurnSession) -> Result<Self, CoreError> {
        let record = self.checked_record(session)?;
        Ok(Self {
            current: record.after.clone(),
            history: self.history.fork_with_record(record),
            redo: Vec::new(),
            digest: OnceLock::new(),
        })
    }

    fn checked_record(&self, session: TurnSession) -> Result<TurnRecord, CoreError> {
        if session.before != self.current {
            return Err(CoreError::TurnStateMismatch);
        }
        session.working.validate()?;
        Ok(session.into_record())
    }

    pub fn undo(&mut self) -> Option<&GameState> {
        let record = self.history.pop()?;
        self.digest.take();
        self.current = record.before.clone();
        self.redo.push(record);
        Some(&self.current)
    }

    pub fn redo(&mut self) -> Option<&GameState> {
        let record = self.redo.pop()?;
        if record.before != self.current {
            self.redo.push(record);
            return None;
        }
        self.digest.take();
        self.current = record.after.clone();
        self.history.push(record);
        Some(&self.current)
    }

    pub fn state_turns_ago(&self, turns_ago: usize) -> Option<&GameState> {
        if turns_ago == 0 {
            return Some(&self.current);
        }
        if turns_ago > self.history.len() {
            return None;
        }
        let boundary = self.history.len() - turns_ago;
        self.history.state_at_turn_boundary(boundary)
    }

    pub fn entity_turns_ago(&self, entity: EntityId, turns_ago: usize) -> Option<&EntityState> {
        self.state_turns_ago(turns_ago)
            .and_then(|state| state.entities.get(&entity))
    }
}

// History is part of position identity. Redo branches never affect legal play.
impl std::hash::Hash for GameTimeline {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.current.hash(hasher);
        self.history.len().hash(hasher);
        for turn in self.history.turns() {
            turn.actor.hash(hasher);
            turn.synthetic.hash(hasher);
            turn.before.hash(hasher);
            turn.after.hash(hasher);
            for step in &turn.steps {
                step.before.hash(hasher);
                step.after.hash(hasher);
                step.action.kind.hash(hasher);
                step.action.data.hash(hasher);
            }
        }
    }
}

#[cfg(test)]
mod digest_tests {
    use super::*;

    #[test]
    fn forked_turn_matches_commit_without_inheriting_redo() {
        let player = PlayerId::new(1);
        let mut state = GameState::new(1, 1).unwrap();
        state.add_player(crate::PlayerState::new(player)).unwrap();
        let mut timeline = GameTimeline::new(state).unwrap();
        let begin = |timeline: &GameTimeline, name| {
            let mut turn = timeline.begin_turn(player).unwrap();
            turn.apply_step(RecordedAction::new(name), |_| Ok(()))
                .unwrap();
            turn
        };
        timeline.commit_turn(begin(&timeline, "first")).unwrap();
        timeline.commit_turn(begin(&timeline, "undone")).unwrap();
        timeline.undo().unwrap();
        let _ = timeline.history().turns();
        let _ = timeline.semantic_digest();

        let turn = begin(&timeline, "branch");
        let fork = timeline.fork_with_turn(turn.clone()).unwrap();
        let mut expected = timeline.clone();
        expected.commit_turn(turn).unwrap();
        assert_eq!(fork, expected);
        assert_eq!(fork.semantic_digest(), expected.semantic_digest());
        assert!(Arc::ptr_eq(
            fork.history().first_turn().unwrap(),
            timeline.history().first_turn().unwrap()
        ));
        assert!(timeline.can_redo());
        assert!(!fork.can_redo());
    }

    #[test]
    fn turn_memo_reuses_shared_records_across_branches() {
        let player = PlayerId::new(1);
        let mut state = GameState::new(1, 1).unwrap();
        state.add_player(crate::PlayerState::new(player)).unwrap();
        let mut timeline = GameTimeline::new(state).unwrap();
        let mut turn = timeline.begin_turn(player).unwrap();
        turn.apply_step(RecordedAction::new("advance"), |_| Ok(()))
            .unwrap();
        timeline.commit_turn(turn).unwrap();

        let memo = TurnMemo::default();
        let branch = timeline.clone();
        let record = &timeline.history().turns()[0];
        let value = memo
            .get_or_compute(record, |turn| Ok::<_, CoreError>(turn.steps.len()))
            .unwrap();
        let cached = memo
            .get_or_compute(&branch.history().turns()[0], |_| {
                Err(CoreError::TurnStateMismatch)
            })
            .unwrap();
        assert!(Arc::ptr_eq(&value, &cached));
        assert_eq!(*cached, 1);

        let copy = Arc::new((**record).clone());
        let independent = memo
            .get_or_compute(&copy, |_| Ok::<_, CoreError>(2))
            .unwrap();
        assert_eq!(*independent, 2);
    }
    #[test]
    fn identical_boards_with_different_history_have_distinct_identity() {
        let mut state = GameState::new(1, 1).unwrap();
        let player = PlayerId::new(1);
        state.add_player(crate::PlayerState::new(player)).unwrap();
        state.set_active_players(vec![player]).unwrap();
        let mut timeline = GameTimeline::new(state).unwrap();
        let initial = timeline.semantic_digest();
        let mut turn = timeline.begin_turn(player).unwrap();
        turn.apply_step(RecordedAction::new("pass"), |_| Ok(()))
            .unwrap();
        timeline.commit_turn(turn).unwrap();
        let after = timeline.semantic_digest();
        assert_ne!(after, initial);
        timeline.undo().unwrap();
        assert_eq!(
            timeline.semantic_digest(),
            initial,
            "redo must not affect legal position identity"
        );
        timeline.redo().unwrap();
        assert_eq!(timeline.semantic_digest(), after);
    }

    #[test]
    fn digest_reads_and_branch_changes_preserve_logical_equality() {
        let mut state = GameState::new(1, 1).unwrap();
        let player = PlayerId::new(1);
        state.add_player(crate::PlayerState::new(player)).unwrap();
        state.set_active_players(vec![player]).unwrap();
        let mut original = GameTimeline::new(state).unwrap();
        let mut branch = original.clone();
        assert!(original.history().shares_records(branch.history()));
        let before = original.semantic_digest();
        assert_eq!(
            original, branch,
            "Reading a digest must not change equality"
        );
        let mut turn = branch.begin_turn(player).unwrap();
        turn.apply_step(RecordedAction::new("branch"), |_| Ok(()))
            .unwrap();
        branch.commit_turn(turn).unwrap();
        assert!(!original.history().shares_records(branch.history()));
        let branched = branch.semantic_digest();
        assert_ne!(branched, before);
        assert_eq!(original.semantic_digest(), before);
        assert_ne!(original, branch);
        branch.undo().unwrap();
        assert_eq!(branch.semantic_digest(), before);
        branch.redo().unwrap();
        assert_eq!(branch.semantic_digest(), branched);
        let mut turn = original.begin_turn(player).unwrap();
        turn.apply_step(RecordedAction::new("different action"), |_| Ok(()))
            .unwrap();
        original.commit_turn(turn).unwrap();
        assert_eq!(original.current(), branch.current());
        assert_ne!(
            original.semantic_digest(),
            branched,
            "History remains part of identity"
        );
    }

    #[test]
    fn incremental_history_digest_matches_lazy_reconstruction() {
        let player = PlayerId::new(1);
        let mut state = GameState::new(1, 1).unwrap();
        state.add_player(crate::PlayerState::new(player)).unwrap();
        state.set_active_players(vec![player]).unwrap();
        let mut cached = GameTimeline::new(state).unwrap();

        for ply in 0..64_u64 {
            let _ = cached.semantic_digest();
            let mut turn = cached.begin_turn(player).unwrap();
            let mut action = RecordedAction::new("advance");
            action.data.insert("ply", ply);
            turn.apply_step(action, |state| {
                state.ruleset_state.insert("ply", ply);
                Ok(())
            })
            .unwrap();
            cached.commit_turn(turn).unwrap();

            assert_cold_history(&cached);
        }

        for _ in 0..4 {
            cached.undo().unwrap();
        }
        assert_cold_history(&cached);
    }

    fn assert_cold_history(timeline: &GameTimeline) {
        let mut uncached = timeline.clone();
        uncached.history = History::default();
        uncached.digest.take();
        for turn in timeline.history.turns() {
            uncached.history.push(turn.clone());
        }
        assert_eq!(timeline.semantic_digest(), uncached.semantic_digest());
        assert_eq!(timeline.history, uncached.history);
    }

    #[test]
    fn branches_share_their_prefix_and_preserve_turn_order() {
        let player = PlayerId::new(1);
        let mut state = GameState::new(1, 1).unwrap();
        state.add_player(crate::PlayerState::new(player)).unwrap();
        let mut branch = GameTimeline::new(state).unwrap();
        let append = |timeline: &mut GameTimeline, name| {
            let mut session = timeline.begin_turn(player).unwrap();
            session
                .apply_step(RecordedAction::new(name), |_| Ok(()))
                .unwrap();
            timeline.commit_turn(session).unwrap();
        };
        append(&mut branch, "first");
        append(&mut branch, "second");
        let original = branch.clone();
        append(&mut branch, "third");

        assert_eq!(branch.history.turns().len(), 3);
        assert!(Arc::ptr_eq(
            original.history.first_turn().unwrap(),
            branch.history.first_turn().unwrap()
        ));
        {
            let mut newest = branch.history.turns_newest_first();
            assert_eq!(newest.next().unwrap().steps[0].action.kind, "third");
            assert!(Arc::ptr_eq(
                newest.next().unwrap(),
                &original.history.turns()[1]
            ));
            assert!(Arc::ptr_eq(
                newest.next().unwrap(),
                &original.history.turns()[0]
            ));
        }
        branch.undo().unwrap();
        assert!(original.history.shares_records(&branch.history));
        branch.redo().unwrap();
        assert_eq!(branch.history.turns().len(), 3);
    }
}
