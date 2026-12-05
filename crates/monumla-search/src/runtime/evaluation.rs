//! Rule-probed entity utilities and the default feature estimate.
use super::*;
use monumla_core::{EntityState, EntityStore, TeamId};

struct WeightedControl<'a> {
    players: &'a monumla_core::PlayerStore,
    weights: &'a BTreeMap<EntityFeatures, i32>,
    perspective: PlayerId,
    team: Option<TeamId>,
    width: i32,
    height: i32,
}

impl WeightedControl<'_> {
    fn contribution(&self, entity: &EntityState, default_weight: Option<i32>) -> Option<i32> {
        let value = self
            .weights
            .get(&entity_features(entity))
            .copied()
            .or(default_weight)?;
        let x = i32::from(entity.position.x);
        let y = i32::from(entity.position.y);
        let center =
            self.width - (2 * x - self.width).abs() + self.height - (2 * y - self.height).abs();
        let value = value + center * 2;
        let allied = entity.controller == self.perspective
            || self.team.is_some_and(|team| {
                self.players.get(&entity.controller).and_then(|p| p.team) == Some(team)
            });
        Some(if allied { value } else { -value })
    }

    fn sum(&self, entities: &EntityStore, default_weight: Option<i32>) -> Option<i32> {
        entities.values().try_fold(0, |score, entity| {
            Some(score + self.contribution(entity, default_weight)?)
        })
    }
}

impl RuntimeDomain {
    /// Inferred control utility for diagnostics; no game-specific values.
    pub fn inferred_value(&self, entity: &monumla_core::EntityState) -> Option<i32> {
        self.weights.borrow().get(&entity_features(entity)).copied()
    }
    pub(super) fn learn(&self, position: &GameTimeline) -> Result<(), InteractionError> {
        let state = position.current();
        let known = {
            let weights = self.weights.borrow();
            state
                .entities
                .values()
                .all(|e| weights.contains_key(&entity_features(e)))
        };
        if known {
            return Ok(());
        }
        let mut critical = HashSet::new();
        for entity in state.entities.values() {
            let mut probe = state.clone();
            probe.remove_entity(entity.id)?;
            // Outcome rules may examine only the active controller. Query the
            // removed entity's controller so every side's essential entities
            // survive capability probes, independently of storage/ID order.
            probe.set_active_player(entity.controller)?;
            let outcome = self.registry.outcome(RuleContext::from_state(&probe, None));
            if outcome.as_ref().map_or(true, |outcome| {
                outcome.as_ref().is_some_and(|o| {
                    o.losers.contains(&entity.controller) || o.losers.contains(&entity.owner)
                })
            }) {
                critical.insert(entity.id);
            }
        }
        let mut weights = self.weights.borrow().clone();
        for entity in state.entities.values() {
            if weights.contains_key(&entity_features(entity)) {
                continue;
            }
            let mut isolated = state.clone();
            for id in state.entities.keys() {
                if *id != entity.id && !critical.contains(id) {
                    isolated.remove_entity(*id)?;
                }
            }
            isolated.set_active_player(entity.controller)?;
            // Removing other entities may itself end the game. Preserve enough
            // context for ordinary rules to expose the sample's capabilities.
            // Prefer another controller before adding supporting entities.
            let mut helpers: Vec<_> = state
                .entities
                .values()
                .filter(|e| !isolated.entities.contains_key(&e.id))
                .collect();
            helpers.sort_by_key(|e| (e.controller == entity.controller, e.id));
            let mut helpers = helpers.into_iter();
            while !matches!(
                self.registry
                    .outcome(RuleContext::from_state(&isolated, None)),
                Ok(None)
            ) {
                let Some(helper) = helpers.next() else {
                    break;
                };
                isolated.add_entity(helper.clone())?;
            }
            let mut mobility = 0;
            for point in [
                entity.position,
                Position::new(state.board.width() / 2, state.board.height() / 2),
                Position::new(
                    (state.board.width() / 2).saturating_sub(1),
                    (state.board.height() / 2).saturating_sub(1),
                ),
            ] {
                let mut probe = isolated.clone();
                if probe.entity_at(point)?.is_some_and(|e| e.id != entity.id) {
                    continue;
                }
                if probe.move_entity(entity.id, point).is_err() {
                    continue;
                }
                let timeline = GameTimeline::new(probe)?;
                if let Ok(rules) = (self.factory)(&timeline) {
                    if let Ok(turn) = timeline.begin_turn(entity.controller) {
                        if let Ok(choices) = rules.choices(&turn, &monumla_core::StateMap::new()) {
                            let count = choices
                                .iter()
                                .filter(|choice| {
                                    choice
                                        .data
                                        .get("actor")
                                        .and_then(monumla_core::StateValue::as_u64)
                                        == Some(u64::from(entity.id.get()))
                                        && matches!(
                                            choice.kind,
                                            monumla_core::ChoiceKind::SelectPosition { .. }
                                        )
                                })
                                .count();
                            mobility = mobility.max(count);
                        }
                    }
                }
            }
            weights.insert(
                entity_features(entity),
                100 + (mobility.min(32) as i32) * 35,
            );
        }
        *self.weights.borrow_mut() = weights;
        Ok(())
    }
    pub(super) fn evaluate_features(
        &self,
        position: &GameTimeline,
        perspective: PlayerId,
    ) -> Result<i32, InteractionError> {
        // The default evaluator uses only runtime features, without piece IDs,
        // state-key names, game-specific values, or board-specific movement.
        // Terminal outcomes always dominate these heuristic control estimates.
        if let Some(score) = self
            .registry
            .position_score(
                RuleContext::from_state(position.current(), Some(position.history())),
                perspective,
            )
            .map_err(|e| InteractionError::RuleViolation(e.to_string()))?
        {
            return Ok(score.clamp(-20_000, 20_000));
        }
        let interaction = self.prepared(position)?;
        let mut score = self.control_score(&interaction, position, perspective)?;
        let choices = if let Some(summary) = interaction.summary()? {
            summary.count
        } else {
            interaction.driver()?.interaction().choices.len()
        };
        let mobility = (choices.min(60) as i32).min(80);
        let state = position.current();
        score += if allied(state, active(state)?, perspective) {
            mobility
        } else {
            -mobility
        };
        Ok(score.clamp(-20_000, 20_000))
    }

    pub(super) fn control_score(
        &self,
        interaction: &PreparedInteraction,
        position: &GameTimeline,
        perspective: PlayerId,
    ) -> Result<i32, InteractionError> {
        if let Some((player, score)) = interaction.control_score.get() {
            if player == perspective {
                return Ok(score);
            }
        }
        let state = position.current();
        let weighted_control = |missing_weight: Option<i32>| {
            let weights = self.weights.borrow();
            let control = WeightedControl {
                players: &state.players,
                weights: &weights,
                perspective,
                team: state
                    .players
                    .get(&perspective)
                    .and_then(|player| player.team),
                width: i32::from(state.board.width()) - 1,
                height: i32::from(state.board.height()) - 1,
            };
            if missing_weight.is_none() {
                if let Some(score) = self.control_from_parent(position, &control) {
                    return Some(score);
                }
            }
            control.sum(&state.entities, missing_weight)
        };
        let score = match weighted_control(None) {
            Some(score) => score,
            None => {
                self.learn(position)?;
                weighted_control(Some(100)).expect("every feature has a default weight")
            }
        };
        interaction.control_score.set(Some((perspective, score)));
        Ok(score)
    }

    fn control_from_parent(
        &self,
        position: &GameTimeline,
        control: &WeightedControl<'_>,
    ) -> Option<i32> {
        let turn = position.history().previous_turn()?;
        let before = &turn.before;
        let state = position.current();
        if !state.shares_snapshot(&turn.after)
            || !std::ptr::eq(&*before.players, &*state.players)
            || before.board.width() != state.board.width()
            || before.board.height() != state.board.height()
        {
            return None;
        }
        let edits = state.entity_edits_since(before)?;
        let key = (before.semantic_digest(), control.perspective);
        let mut scores = self.parent_control.borrow_mut();
        let mut score = if let Some(&score) = scores.get(&key) {
            score
        } else {
            // Only reuse totals with known weights. Learning a missing
            // weight can change a fallback estimate made earlier.
            let score = control.sum(&before.entities, None)?;
            if scores.len() >= 128 {
                scores.clear();
            }
            scores.insert(key, score);
            score
        };
        for id in edits {
            if let Some(entity) = before.entities.get(id) {
                score = score.checked_sub(control.contribution(entity, None)?)?;
            }
            if let Some(entity) = state.entities.get(id) {
                score = score.checked_add(control.contribution(entity, None)?)?;
            }
        }
        Some(score)
    }
}
pub(super) type EntityFeatures = (monumla_core::EntityTypeId, u128);

pub(super) fn entity_features(entity: &monumla_core::EntityState) -> EntityFeatures {
    (entity.entity_type, entity.state.semantic_digest())
}
pub(super) fn allied(state: &GameState, a: PlayerId, b: PlayerId) -> bool {
    a == b
        || state
            .players
            .get(&a)
            .and_then(|p| p.team)
            .is_some_and(|team| state.players.get(&b).and_then(|p| p.team) == Some(team))
}

#[cfg(test)]
mod tests {
    use super::*;
    use monumla_core::{CoreError, EntityId, EntityTypeId, PlayerState, RecordedAction};

    #[test]
    fn parent_control_matches_full_scores_on_sibling_edits() {
        let player = PlayerId::new(1);
        let opponent = PlayerId::new(2);
        let moving = EntityId::new(1);
        let captured = EntityId::new(2);
        let common = EntityTypeId::new(1);
        let promoted = EntityTypeId::new(2);
        let mut state = GameState::new(4, 4).unwrap();
        state.add_player(PlayerState::new(player)).unwrap();
        state.add_player(PlayerState::new(opponent)).unwrap();
        state.set_active_player(player).unwrap();
        state
            .add_entity(EntityState::new(
                moving,
                common,
                player,
                Position::new(0, 0),
            ))
            .unwrap();
        state
            .add_entity(EntityState::new(
                captured,
                common,
                opponent,
                Position::new(1, 1),
            ))
            .unwrap();
        let root = GameTimeline::new(state).unwrap();
        let domain = RuntimeDomain::new(RuleRegistry::new(), |_| unreachable!());
        let weights = BTreeMap::from([
            (entity_features(root.current().entity(moving).unwrap()), 100),
            (
                (promoted, monumla_core::StateMap::new().semantic_digest()),
                300,
            ),
        ]);

        for is_capture in [false, true] {
            let mut branch = root.clone();
            let mut turn = branch.begin_turn(player).unwrap();
            turn.apply_step(
                RecordedAction::new("move"),
                |state| -> Result<_, CoreError> {
                    if is_capture {
                        state.remove_entity(captured)?;
                        state.move_entity(moving, Position::new(1, 1))?;
                        state.edit_entity(moving, |entity| entity.entity_type = promoted)?;
                    } else {
                        state.move_entity(moving, Position::new(1, 0))?;
                    }
                    state.set_active_player(opponent)
                },
            )
            .unwrap();
            branch.commit_turn(turn).unwrap();
            let control = WeightedControl {
                players: &branch.current().players,
                weights: &weights,
                perspective: player,
                team: None,
                width: 3,
                height: 3,
            };
            assert_eq!(
                domain.control_from_parent(&branch, &control).unwrap(),
                control.sum(&branch.current().entities, None).unwrap()
            );
        }
        assert_eq!(domain.parent_control.borrow().len(), 1);
    }
}
