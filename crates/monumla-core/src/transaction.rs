use crate::{
    CoreError, EntityData, EntityId, EntityState, EntityTypeId, GameState, PlayerData, PlayerId,
    PlayerState, Position, RulesetState, StateMap, TeamData, TeamId, TeamState, TurnState,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    fmt,
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

/// Non-authoritative semantic information intended for presentation layers.
/// Gameplay correctness must never depend on these cues.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresentationCue {
    pub kind: String,
    pub data: StateMap,
}

impl PresentationCue {
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            data: StateMap::new(),
        }
    }

    pub fn with_data(mut self, data: StateMap) -> Self {
        self.data = data;
        self
    }
}

/// Structural description of what differs between two valid game states.
/// This is derived infrastructure, not a language rules are required to use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StateChange {
    EntityAdded {
        entity: EntityState,
    },
    EntityRemoved {
        entity: EntityState,
    },
    EntityMoved {
        entity: EntityId,
        from: Position,
        to: Position,
    },
    EntityTypeChanged {
        entity: EntityId,
        from: EntityTypeId,
        to: EntityTypeId,
    },
    EntityOwnerChanged {
        entity: EntityId,
        from: PlayerId,
        to: PlayerId,
    },
    EntityControllerChanged {
        entity: EntityId,
        from: PlayerId,
        to: PlayerId,
    },
    EntityStateChanged {
        entity: EntityId,
        before: EntityData,
        after: EntityData,
    },
    PlayerAdded {
        player: PlayerState,
    },
    PlayerRemoved {
        player: PlayerState,
    },
    PlayerChanged {
        player: PlayerId,
        before: PlayerData,
        after: PlayerData,
        before_team: Option<TeamId>,
        after_team: Option<TeamId>,
    },
    TeamAdded {
        team: TeamState,
    },
    TeamRemoved {
        team: TeamState,
    },
    TeamChanged {
        team: TeamId,
        before: TeamData,
        after: TeamData,
    },
    TurnChanged {
        before: TurnState,
        after: TurnState,
    },
    RulesetStateChanged {
        before: RulesetState,
        after: RulesetState,
    },
}

#[derive(Clone)]
pub struct StateDelta(DeltaStorage);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "StateDelta")]
pub struct StateChanges {
    pub changes: Vec<StateChange>,
}

#[derive(Clone)]
enum DeltaStorage {
    Ready(StateChanges),
    Deferred(Arc<DeferredDelta>),
}

struct DeferredDelta {
    before: GameState,
    after: GameState,
    changes: OnceLock<StateChanges>,
}

impl DeferredDelta {
    fn changes(&self) -> &StateChanges {
        self.changes
            .get_or_init(|| StateChanges::between(&self.before, &self.after))
    }
}

impl StateDelta {
    pub fn between(before: &GameState, after: &GameState) -> Self {
        Self(DeltaStorage::Ready(StateChanges::between(before, after)))
    }

    fn deferred(before: GameState, after: GameState) -> Self {
        Self(DeltaStorage::Deferred(Arc::new(DeferredDelta {
            before,
            after,
            changes: OnceLock::new(),
        })))
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

impl Default for StateDelta {
    fn default() -> Self {
        Self(DeltaStorage::Ready(StateChanges::default()))
    }
}

impl Deref for StateDelta {
    type Target = StateChanges;

    fn deref(&self) -> &Self::Target {
        match &self.0 {
            DeltaStorage::Ready(changes) => changes,
            DeltaStorage::Deferred(delta) => delta.changes(),
        }
    }
}

impl DerefMut for StateDelta {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if let DeltaStorage::Deferred(delta) = &self.0 {
            self.0 = DeltaStorage::Ready(delta.changes().clone());
        }
        let DeltaStorage::Ready(changes) = &mut self.0 else {
            unreachable!();
        };
        changes
    }
}

impl PartialEq for StateDelta {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl fmt::Debug for StateDelta {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StateDelta")
            .field("changes", &self.changes)
            .finish()
    }
}

impl Serialize for StateDelta {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StateDelta {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        StateChanges::deserialize(deserializer).map(|changes| Self(DeltaStorage::Ready(changes)))
    }
}

impl StateChanges {
    fn between(before: &GameState, after: &GameState) -> Self {
        let mut changes = Vec::new();

        if let Some(ids) = after.entity_edits_since(before) {
            for &id in ids {
                if let Some(old) = before.entities.get(&id) {
                    compare_entity(&mut changes, id, old, after.entities.get(&id));
                }
            }
            for &id in ids {
                if !before.entities.contains_key(&id) {
                    if let Some(entity) = after.entities.get(&id) {
                        changes.push(StateChange::EntityAdded {
                            entity: entity.clone(),
                        });
                    }
                }
            }
        } else {
            for (&id, old) in &before.entities {
                compare_entity(&mut changes, id, old, after.entities.get(&id));
            }
            for (id, entity) in &after.entities {
                if !before.entities.contains_key(id) {
                    changes.push(StateChange::EntityAdded {
                        entity: entity.clone(),
                    });
                }
            }
        }

        for (id, old) in &before.players {
            let Some(new) = after.players.get(id) else {
                changes.push(StateChange::PlayerRemoved {
                    player: old.clone(),
                });
                continue;
            };
            if old.team != new.team || old.state != new.state {
                changes.push(StateChange::PlayerChanged {
                    player: *id,
                    before: old.state.clone(),
                    after: new.state.clone(),
                    before_team: old.team,
                    after_team: new.team,
                });
            }
        }
        for (id, player) in &after.players {
            if !before.players.contains_key(id) {
                changes.push(StateChange::PlayerAdded {
                    player: player.clone(),
                });
            }
        }

        for (id, old) in &before.teams {
            let Some(new) = after.teams.get(id) else {
                changes.push(StateChange::TeamRemoved { team: old.clone() });
                continue;
            };
            if old.state != new.state {
                changes.push(StateChange::TeamChanged {
                    team: *id,
                    before: old.state.clone(),
                    after: new.state.clone(),
                });
            }
        }
        for (id, team) in &after.teams {
            if !before.teams.contains_key(id) {
                changes.push(StateChange::TeamAdded { team: team.clone() });
            }
        }

        if before.turn != after.turn {
            changes.push(StateChange::TurnChanged {
                before: before.turn.clone(),
                after: after.turn.clone(),
            });
        }
        if before.ruleset_state != after.ruleset_state {
            changes.push(StateChange::RulesetStateChanged {
                before: before.ruleset_state.clone(),
                after: after.ruleset_state.clone(),
            });
        }

        Self { changes }
    }
}

fn compare_entity(
    changes: &mut Vec<StateChange>,
    id: EntityId,
    old: &EntityState,
    new: Option<&EntityState>,
) {
    let Some(new) = new else {
        changes.push(StateChange::EntityRemoved {
            entity: old.clone(),
        });
        return;
    };

    if old.position != new.position {
        changes.push(StateChange::EntityMoved {
            entity: id,
            from: old.position,
            to: new.position,
        });
    }
    if old.entity_type != new.entity_type {
        changes.push(StateChange::EntityTypeChanged {
            entity: id,
            from: old.entity_type,
            to: new.entity_type,
        });
    }
    if old.owner != new.owner {
        changes.push(StateChange::EntityOwnerChanged {
            entity: id,
            from: old.owner,
            to: new.owner,
        });
    }
    if old.controller != new.controller {
        changes.push(StateChange::EntityControllerChanged {
            entity: id,
            from: old.controller,
            to: new.controller,
        });
    }
    if old.state != new.state {
        changes.push(StateChange::EntityStateChanged {
            entity: id,
            before: old.state.clone(),
            after: new.state.clone(),
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransactionOutcome {
    pub state: GameState,
    pub delta: StateDelta,
    pub presentation: Vec<PresentationCue>,
}

/// A disposable working copy used to apply one game step atomically.
/// Nothing here touches committed state until the caller accepts `finish()`.
pub struct Transaction {
    before: GameState,
    working: GameState,
    presentation: Vec<PresentationCue>,
}

impl Transaction {
    pub fn new(state: &GameState) -> Self {
        Self {
            before: state.clone(),
            working: state.clone(),
            presentation: Vec::new(),
        }
    }

    pub fn state(&self) -> &GameState {
        &self.working
    }

    /// Controlled escape hatch for mechanics that cannot be expressed through
    /// convenience helpers. The resulting state is still validated at finish.
    pub fn raw_state_mut(&mut self) -> &mut GameState {
        &mut self.working
    }

    pub fn entity(&self, entity: EntityId) -> Result<&EntityState, CoreError> {
        self.working.entity(entity)
    }

    pub fn entity_mut(&mut self, entity: EntityId) -> Result<&mut EntityState, CoreError> {
        self.working.entity_mut(entity)
    }

    pub fn move_entity(&mut self, entity: EntityId, to: Position) -> Result<(), CoreError> {
        self.working.move_entity(entity, to)
    }

    pub fn spawn_entity(&mut self, entity: EntityState) -> Result<(), CoreError> {
        self.working.add_entity(entity)
    }

    pub fn remove_entity(&mut self, entity: EntityId) -> Result<EntityState, CoreError> {
        self.working.remove_entity(entity)
    }

    pub fn player_mut(&mut self, player: PlayerId) -> Result<&mut PlayerState, CoreError> {
        self.working
            .players
            .get_mut(&player)
            .ok_or(CoreError::PlayerNotFound(player))
    }

    pub fn team_mut(&mut self, team: TeamId) -> Result<&mut TeamState, CoreError> {
        self.working
            .teams
            .get_mut(&team)
            .ok_or(CoreError::TeamNotFound(team))
    }

    pub fn ruleset_state_mut(&mut self) -> &mut RulesetState {
        self.working.ruleset_state_mut()
    }

    pub fn turn_state_mut(&mut self) -> &mut TurnState {
        &mut self.working.turn
    }

    pub fn present(&mut self, cue: PresentationCue) {
        self.presentation.push(cue);
    }

    pub fn finish(self) -> Result<TransactionOutcome, CoreError> {
        self.working.validate()?;
        let delta = StateDelta::deferred(self.before, self.working.clone());
        Ok(TransactionOutcome {
            state: self.working,
            delta,
            presentation: self.presentation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_clones_share_pending_deltas_until_a_writer_changes_them() {
        let player = PlayerId::new(1);
        let id = EntityId::new(1);
        let from = Position::new(0, 0);
        let to = Position::new(1, 0);
        let mut state = GameState::new(2, 1).unwrap();
        state.add_player(PlayerState::new(player)).unwrap();
        state
            .add_entity(EntityState::new(id, EntityTypeId::new(1), player, from))
            .unwrap();
        state.validate().unwrap();

        let mut transaction = Transaction::new(&state);
        transaction.move_entity(id, to).unwrap();
        let outcome = transaction.finish().unwrap();
        let mut copy = outcome.delta.clone();
        let DeltaStorage::Deferred(delta) = &outcome.delta.0 else {
            panic!("transaction should record a pending delta");
        };
        assert!(delta.changes.get().is_none());
        assert!(std::ptr::eq(&*copy, &*outcome.delta));
        assert_eq!(outcome.delta, StateDelta::between(&state, &outcome.state));

        copy.changes.clear();
        assert!(copy.is_empty());
        assert_eq!(
            outcome.delta.changes,
            [StateChange::EntityMoved {
                entity: id,
                from,
                to
            }]
        );
    }
}
