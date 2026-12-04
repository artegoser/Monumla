use crate::{
    Board, CoreError, EntityId, EntityTypeId, PlayerId, Position, SharedMap, StateMap, TeamId,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

pub type EntityData = StateMap;
pub type PlayerData = StateMap;
pub type TeamData = StateMap;
pub type RulesetState = StateMap;
pub type TurnData = StateMap;
pub type EntityStore = BTreeMap<EntityId, EntityState>;
pub type PlayerStore = SharedMap<PlayerId, PlayerState>;
pub type TeamStore = SharedMap<TeamId, TeamState>;

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct EntityState {
    pub id: EntityId,
    pub entity_type: EntityTypeId,
    pub owner: PlayerId,
    pub controller: PlayerId,
    pub position: Position,
    pub state: EntityData,
}

impl EntityState {
    pub fn new(
        id: EntityId,
        entity_type: EntityTypeId,
        owner: PlayerId,
        position: Position,
    ) -> Self {
        Self {
            id,
            entity_type,
            owner,
            controller: owner,
            position,
            state: EntityData::new(),
        }
    }

    pub fn with_controller(mut self, controller: PlayerId) -> Self {
        self.controller = controller;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub team: Option<TeamId>,
    pub state: PlayerData,
}

impl PlayerState {
    pub fn new(id: PlayerId) -> Self {
        Self {
            id,
            team: None,
            state: PlayerData::new(),
        }
    }

    pub fn with_team(mut self, team: TeamId) -> Self {
        self.team = Some(team);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct TeamState {
    pub id: TeamId,
    pub state: TeamData,
}

impl TeamState {
    pub fn new(id: TeamId) -> Self {
        Self {
            id,
            state: TeamData::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Hash, Serialize, Deserialize)]
pub struct TurnState {
    pub active_players: Vec<PlayerId>,
    pub state: TurnData,
}

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct GameStateData {
    pub board: Board,
    pub entities: EntityStore,
    pub players: PlayerStore,
    pub teams: TeamStore,
    pub turn: TurnState,
    pub ruleset_state: RulesetState,
}

/// Immutable snapshots share storage. The first write isolates the branch.
#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GameState(Arc<StateSnapshot>);
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct StateSnapshot {
    data: GameStateData,
    #[serde(skip)]
    digest: OnceLock<u128>,
    #[serde(skip)]
    entity_digest: OnceLock<u128>,
}

impl StateSnapshot {
    fn entity_entry_digest(id: EntityId, entity: &EntityState) -> u128 {
        crate::fingerprint::semantic_fingerprint(&(
            id,
            entity.id,
            entity.entity_type,
            entity.owner,
            entity.controller,
            entity.position,
            entity.state.semantic_digest(),
        ))
    }

    fn entity_digest(&self) -> u128 {
        *self.entity_digest.get_or_init(|| {
            self.data.entities.iter().fold(0, |digest, (&id, entity)| {
                digest ^ Self::entity_entry_digest(id, entity)
            })
        })
    }

    fn update_entity<T>(
        &mut self,
        id: EntityId,
        update: impl FnOnce(&mut GameStateData) -> T,
    ) -> T {
        let entry_digest = |data: &GameStateData| {
            data.entities
                .get(&id)
                .map_or(0, |entity| Self::entity_entry_digest(id, entity))
        };
        let before = self
            .entity_digest
            .take()
            .map(|digest| digest ^ entry_digest(&self.data));
        let result = update(&mut self.data);
        if let Some(before) = before {
            self.entity_digest = OnceLock::from(before ^ entry_digest(&self.data));
        }
        result
    }

    fn update_existing_entity<T>(
        &mut self,
        id: EntityId,
        update: impl FnOnce(&mut Board, &mut EntityState) -> T,
    ) -> Result<T, CoreError> {
        let entity = self
            .data
            .entities
            .get_mut(&id)
            .ok_or(CoreError::EntityNotFound(id))?;
        let before = self
            .entity_digest
            .take()
            .map(|digest| digest ^ Self::entity_entry_digest(id, entity));
        let result = update(&mut self.data.board, entity);
        if let Some(before) = before {
            self.entity_digest = OnceLock::from(before ^ Self::entity_entry_digest(id, entity));
        }
        Ok(result)
    }
}
impl PartialEq for StateSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
    }
}
impl std::hash::Hash for StateSnapshot {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.data.hash(state);
    }
}
impl Deref for GameState {
    type Target = GameStateData;
    fn deref(&self) -> &GameStateData {
        &self.0.data
    }
}
impl DerefMut for GameState {
    fn deref_mut(&mut self) -> &mut GameStateData {
        let snapshot = self.snapshot_mut();
        snapshot.entity_digest.take();
        &mut snapshot.data
    }
}

impl GameState {
    /// True when two handles point to the same immutable snapshot.
    #[inline]
    pub fn shares_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Memoized content identity. Every mutable projection invalidates the cache.
    pub fn semantic_digest(&self) -> u128 {
        *self.0.digest.get_or_init(|| {
            let data = &self.0.data;
            crate::fingerprint::semantic_fingerprint(&(
                data.board.semantic_digest(),
                data.entities.len(),
                self.0.entity_digest(),
                data.players.semantic_digest(),
                data.teams.semantic_digest(),
                &data.turn,
                data.ruleset_state.semantic_digest(),
            ))
        })
    }

    fn snapshot_mut(&mut self) -> &mut StateSnapshot {
        let snapshot = Arc::make_mut(&mut self.0);
        snapshot.digest.take();
        snapshot
    }

    pub fn ruleset_state_mut(&mut self) -> &mut RulesetState {
        &mut self.snapshot_mut().data.ruleset_state
    }
    pub fn new(width: u16, height: u16) -> Result<Self, CoreError> {
        Ok(Self::from_board(Board::new(width, height)?))
    }

    pub fn from_board(board: Board) -> Self {
        Self(Arc::new(StateSnapshot {
            data: GameStateData {
                board,
                entities: EntityStore::new(),
                players: PlayerStore::new(),
                teams: TeamStore::new(),
                turn: TurnState::default(),
                ruleset_state: RulesetState::new(),
            },
            digest: OnceLock::new(),
            entity_digest: OnceLock::new(),
        }))
    }

    pub fn add_team(&mut self, team: TeamState) -> Result<(), CoreError> {
        if self.teams.contains_key(&team.id) {
            return Err(CoreError::DuplicateTeam(team.id));
        }
        self.snapshot_mut().data.teams.insert(team.id, team);
        Ok(())
    }

    pub fn add_player(&mut self, player: PlayerState) -> Result<(), CoreError> {
        if self.players.contains_key(&player.id) {
            return Err(CoreError::DuplicatePlayer(player.id));
        }
        if let Some(team) = player.team {
            if !self.teams.contains_key(&team) {
                return Err(CoreError::TeamNotFound(team));
            }
        }
        self.snapshot_mut().data.players.insert(player.id, player);
        Ok(())
    }

    pub fn add_entity(&mut self, entity: EntityState) -> Result<(), CoreError> {
        if self.entities.contains_key(&entity.id) {
            return Err(CoreError::DuplicateEntity(entity.id));
        }
        self.ensure_player(entity.owner)?;
        self.ensure_player(entity.controller)?;
        self.snapshot_mut().update_entity(entity.id, |data| {
            data.board.place(entity.position, entity.id)?;
            data.entities.insert(entity.id, entity);
            Ok(())
        })
    }

    pub fn entity_at(&self, position: Position) -> Result<Option<&EntityState>, CoreError> {
        let Some(id) = self.board.entity_at(position)? else {
            return Ok(None);
        };
        Ok(self.entities.get(&id))
    }

    pub fn entity(&self, id: EntityId) -> Result<&EntityState, CoreError> {
        self.entities.get(&id).ok_or(CoreError::EntityNotFound(id))
    }

    pub fn entity_mut(&mut self, id: EntityId) -> Result<&mut EntityState, CoreError> {
        self.entities
            .get_mut(&id)
            .ok_or(CoreError::EntityNotFound(id))
    }

    /// Edits one entity and retains the cached identities of the remaining entries.
    pub fn edit_entity<T>(
        &mut self,
        id: EntityId,
        edit: impl FnOnce(&mut EntityState) -> T,
    ) -> Result<T, CoreError> {
        self.snapshot_mut()
            .update_existing_entity(id, |_, entity| edit(entity))
    }

    pub fn move_entity(&mut self, id: EntityId, to: Position) -> Result<(), CoreError> {
        let from = self.entity(id)?.position;
        if from == to {
            return Ok(());
        }
        if let Some(occupant) = self.board.entity_at(to)? {
            return Err(CoreError::PositionOccupied {
                position: to,
                entity: occupant,
            });
        }

        self.snapshot_mut()
            .update_existing_entity(id, |board, entity| {
                board.clear(from, id)?;
                board.place(to, id)?;
                entity.position = to;
                Ok(())
            })?
    }

    pub fn remove_entity(&mut self, id: EntityId) -> Result<EntityState, CoreError> {
        let position = self.entity(id)?.position;
        self.snapshot_mut().update_entity(id, |data| {
            data.board.clear(position, id)?;
            data.entities
                .remove(&id)
                .ok_or(CoreError::EntityNotFound(id))
        })
    }

    /// Inspects the geometry of a move on a reusable working snapshot. The
    /// visitor sees the new placement and optional removal. Both are undone
    /// when the visitor returns, including when it returns an error.
    pub fn inspect_move<T, E>(
        &mut self,
        id: EntityId,
        to: Position,
        removed: Option<EntityId>,
        inspect: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<CoreError>,
    {
        let from = self.entity(id)?.position;
        let snapshot = self.snapshot_mut();
        snapshot.entity_digest.take();
        snapshot.data.board.clear_cached_digest();
        let removed = removed
            .map(|entity| self.remove_entity(entity))
            .transpose()?;
        let result = match self.move_entity(id, to) {
            Ok(()) => {
                let result = inspect(self);
                self.move_entity(id, from)?;
                result
            }
            Err(error) => Err(error.into()),
        };
        if let Some(entity) = removed {
            self.add_entity(entity)?;
        }
        result
    }

    pub fn set_owner(&mut self, entity: EntityId, owner: PlayerId) -> Result<(), CoreError> {
        self.ensure_player(owner)?;
        self.edit_entity(entity, |state| state.owner = owner)
    }

    pub fn set_controller(
        &mut self,
        entity: EntityId,
        controller: PlayerId,
    ) -> Result<(), CoreError> {
        self.ensure_player(controller)?;
        self.edit_entity(entity, |state| state.controller = controller)
    }

    pub fn set_active_players(&mut self, players: Vec<PlayerId>) -> Result<(), CoreError> {
        let mut seen = BTreeSet::new();
        for player in &players {
            self.ensure_player(*player)?;
            if !seen.insert(*player) {
                return Err(CoreError::DuplicateActivePlayer(*player));
            }
        }
        self.snapshot_mut().data.turn.active_players = players;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        self.board.validate_storage()?;

        for player in self.players.values() {
            if let Some(team) = player.team {
                if !self.teams.contains_key(&team) {
                    return Err(CoreError::TeamNotFound(team));
                }
            }
        }

        let mut active = BTreeSet::new();
        for player in &self.turn.active_players {
            self.ensure_player(*player)?;
            if !active.insert(*player) {
                return Err(CoreError::DuplicateActivePlayer(*player));
            }
        }

        let mut ids_match = true;
        for (id, entity) in &self.entities {
            ids_match &= *id == entity.id;
            self.ensure_player(entity.owner)?;
            if entity.controller != entity.owner {
                self.ensure_player(entity.controller)?;
            }
            match self.board.entity_at(entity.position)? {
                Some(board_id) if board_id == entity.id => {}
                _ => {
                    return Err(CoreError::EntityPlacementMismatch {
                        entity: entity.id,
                        position: entity.position,
                    });
                }
            }
        }

        // Every stored ID already occupies its declared square. When the
        // counts agree, those distinct squares exhaust the occupied cells.
        if ids_match && self.board.occupied_count() == self.entities.len() {
            return Ok(());
        }

        for (index, entity) in self.board.cells().iter().copied().enumerate() {
            let Some(entity_id) = entity else {
                continue;
            };
            let position = self
                .board
                .position_for_index(index)
                .ok_or(CoreError::InvalidBoardStorage)?;
            let Some(entity_state) = self.entities.get(&entity_id) else {
                return Err(CoreError::DanglingBoardEntity {
                    entity: entity_id,
                    position,
                });
            };
            if entity_state.position != position {
                return Err(CoreError::BoardEntityPositionMismatch {
                    entity: entity_id,
                    actual: position,
                    declared: entity_state.position,
                });
            }
        }

        Ok(())
    }

    pub fn speculate<T>(
        &self,
        operation: impl FnOnce(&mut GameState) -> Result<T, CoreError>,
    ) -> Result<(GameState, T), CoreError> {
        let mut candidate = self.clone();
        let value = operation(&mut candidate)?;
        candidate.validate()?;
        Ok((candidate, value))
    }

    fn ensure_player(&self, player: PlayerId) -> Result<(), CoreError> {
        if self.players.contains_key(&player) {
            Ok(())
        } else {
            Err(CoreError::PlayerNotFound(player))
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn move_inspection_restores_geometry_after_visitor_error() {
        let player = PlayerId::new(1);
        let mover = EntityId::new(1);
        let captured = EntityId::new(2);
        let from = Position::new(0, 0);
        let to = Position::new(1, 0);
        let mut state = GameState::new(2, 1).unwrap();
        state.add_player(PlayerState::new(player)).unwrap();
        for (id, position) in [(mover, from), (captured, to)] {
            state
                .add_entity(EntityState::new(id, EntityTypeId::new(1), player, position))
                .unwrap();
        }
        let original = state.clone();
        let result = state.inspect_move::<(), _>(mover, to, Some(captured), |position| {
            assert_eq!(position.entity_at(to).unwrap().unwrap().id, mover);
            assert!(position.entity_at(from).unwrap().is_none());
            assert!(position.entity(captured).is_err());
            Err(CoreError::EntityNotFound(captured))
        });
        assert_eq!(result, Err(CoreError::EntityNotFound(captured)));
        assert_eq!(state, original);
        assert_eq!(state.semantic_digest(), original.semantic_digest());
    }

    #[test]
    fn validation_reports_extra_board_cells_after_checking_entities() {
        let player = PlayerId::new(1);
        let id = EntityId::new(1);
        let start = Position::new(0, 0);
        let extra = Position::new(1, 0);
        let mut state = GameState::new(2, 1).unwrap();
        state.add_player(PlayerState::new(player)).unwrap();
        state
            .add_entity(EntityState::new(id, EntityTypeId::new(1), player, start))
            .unwrap();
        assert_eq!(state.validate(), Ok(()));

        state.board.place(extra, id).unwrap();
        assert_eq!(
            state.validate(),
            Err(CoreError::BoardEntityPositionMismatch {
                entity: id,
                actual: extra,
                declared: start,
            })
        );
        state.board.clear(extra, id).unwrap();
        let missing = EntityId::new(2);
        state.board.place(extra, missing).unwrap();
        assert_eq!(
            state.validate(),
            Err(CoreError::DanglingBoardEntity {
                entity: missing,
                position: extra,
            })
        );
    }
    #[test]
    fn branches_isolate_board_entities_and_direct_field_edits() {
        let mut original = GameState::new(4, 4).unwrap();
        original
            .add_player(PlayerState::new(PlayerId::new(1)))
            .unwrap();
        original
            .add_entity(EntityState::new(
                EntityId::new(1),
                EntityTypeId::new(1),
                PlayerId::new(1),
                Position::new(0, 0),
            ))
            .unwrap();
        let before = original.semantic_digest();
        let mut branch = original.clone();
        assert_eq!(branch.semantic_digest(), before);
        branch
            .move_entity(EntityId::new(1), Position::new(2, 2))
            .unwrap();
        branch
            .entities
            .get_mut(&EntityId::new(1))
            .unwrap()
            .state
            .insert("changed", true);
        assert_ne!(branch.semantic_digest(), before);
        assert_eq!(original.semantic_digest(), before);
        assert_eq!(
            original.entity(EntityId::new(1)).unwrap().position,
            Position::new(0, 0)
        );
        assert!(!original
            .entity(EntityId::new(1))
            .unwrap()
            .state
            .contains_key("changed"));
        original.validate().unwrap();
        branch.validate().unwrap();
        let digest = branch.semantic_digest();
        branch.ruleset_state.insert("phase", "next");
        assert_ne!(
            branch.semantic_digest(),
            digest,
            "direct public-field mutation must invalidate identity"
        );
    }

    #[test]
    fn entity_digest_matches_a_cold_snapshot_after_each_edit() {
        fn assert_cold_digest(state: &GameState) {
            let cold = GameState(Arc::new(StateSnapshot {
                data: GameStateData::clone(state),
                digest: OnceLock::new(),
                entity_digest: OnceLock::new(),
            }));
            assert_eq!(state.semantic_digest(), cold.semantic_digest());
        }

        let mut state = GameState::new(4, 4).unwrap();
        let player = PlayerId::new(1);
        let actor = EntityId::new(1);
        let victim = EntityId::new(2);
        let destination = Position::new(1, 0);
        state.add_player(PlayerState::new(player)).unwrap();
        state
            .add_entity(EntityState::new(
                actor,
                EntityTypeId::new(1),
                player,
                Position::new(0, 0),
            ))
            .unwrap();
        let original = state.clone();
        let original_digest = original.semantic_digest();
        state
            .add_entity(EntityState::new(
                victim,
                EntityTypeId::new(1),
                player,
                destination,
            ))
            .unwrap();
        assert_cold_digest(&state);
        state
            .inspect_move(actor, destination, Some(victim), |probe| {
                assert_cold_digest(probe);
                Ok::<_, CoreError>(())
            })
            .unwrap();
        assert_cold_digest(&state);
        state.remove_entity(victim).unwrap();
        assert_cold_digest(&state);
        state.move_entity(actor, destination).unwrap();
        assert_cold_digest(&state);
        state
            .edit_entity(actor, |entity| {
                entity.entity_type = EntityTypeId::new(2);
                entity.state.insert("promoted", true);
            })
            .unwrap();
        assert_cold_digest(&state);
        state.ruleset_state_mut().insert("phase", "next");
        state.set_active_players(vec![player]).unwrap();
        assert_cold_digest(&state);
        state.entity_mut(actor).unwrap().state.insert("raw", true);
        assert_cold_digest(&state);
        assert_eq!(original.semantic_digest(), original_digest);
    }
}
