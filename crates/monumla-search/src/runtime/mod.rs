//! One search binding for every game using the Monumla interaction protocol.
//! Games supply their normal interaction rules and outcome registry. They do not
//! implement SearchDomain, move ordering, or a search adapter. Optional position
//! estimates and hidden-information constraints are ordinary ruleset knowledge.
use crate::{fingerprint, ActionList, NodeRole, Quiescence, SearchDomain};
use foldhash::fast::{FixedState, RandomState};
use monumla_core::{
    ChoiceId, ChoiceInput, ChoiceSummary, DirectMove, GameOutcome, GameState, GameTimeline,
    InteractionDriver, InteractionError, InteractionRules, PlayerId, Position, RuleContext,
    RuleRegistry, StateChange, TurnInput, TurnSession,
};
use serde::{Deserialize, Serialize};
use std::{
    any::Any,
    cell::{Cell, OnceCell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    hash::{BuildHasher, Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

mod evaluation;
mod generation;
use evaluation::{allied, entity_features, EntityFeatures};

type Factory = dyn Fn(&GameTimeline) -> Result<Rc<dyn InteractionRules>, InteractionError>;
type SearchIdentity = dyn Fn(&GameTimeline) -> Option<u128>;
type Driver = InteractionDriver<Rc<dyn InteractionRules>>;

struct PreparedInteraction {
    rules: Rc<dyn InteractionRules>,
    turn: TurnSession,
    driver: OnceCell<Driver>,
    tactical_driver: OnceCell<Option<Driver>>,
    summary: OnceCell<Option<ChoiceSummary>>,
    control_score: Cell<Option<(PlayerId, i32)>>,
}

impl PreparedInteraction {
    fn summary(&self) -> Result<Option<ChoiceSummary>, InteractionError> {
        if let Some(summary) = self.summary.get() {
            return Ok(*summary);
        }
        let summary = self.rules.summarize_choices(&self.turn)?;
        let _ = self.summary.set(summary);
        Ok(summary)
    }

    fn driver(&self) -> Result<&Driver, InteractionError> {
        if self.driver.get().is_none() {
            let driver = InteractionDriver::new(self.rules.clone(), self.turn.clone())?;
            let _ = self.driver.set(driver);
        }
        Ok(self.driver.get().expect("ordinary interaction is prepared"))
    }

    fn tactical_driver(&self) -> Result<Option<&Driver>, InteractionError> {
        if self.tactical_driver.get().is_none() {
            let driver =
                InteractionDriver::with_tactical_choices(self.rules.clone(), self.turn.clone())?;
            let _ = self.tactical_driver.set(driver);
        }
        Ok(self
            .tactical_driver
            .get()
            .expect("tactical interaction is prepared")
            .as_ref())
    }
}

#[derive(Clone, Copy)]
struct DeferredMove {
    effects: DirectMove,
    choice: ChoiceId,
    tactical_list: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RuntimeAction {
    #[serde(flatten)]
    pub input: TurnInput,
    #[serde(skip)]
    turn: Option<Arc<TurnSession>>,
    #[serde(skip)]
    direct_move: Option<DeferredMove>,
    #[serde(skip)]
    position_key: Option<u128>,
}
impl RuntimeAction {
    pub fn from_input(input: TurnInput) -> Self {
        Self {
            input,
            turn: None,
            direct_move: None,
            position_key: None,
        }
    }
}
impl PartialEq for RuntimeAction {
    fn eq(&self, other: &Self) -> bool {
        self.input == other.input
    }
}
impl std::fmt::Debug for RuntimeAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeAction")
            .field("choices", &self.input.choices)
            .finish()
    }
}

/// Rules and choices have exactly the same authority for humans and computers.
/// Caches are bounded and contain complete turns, never frontend selections.
pub struct RuntimeDomain {
    registry: RuleRegistry,
    factory: Rc<Factory>,
    search_identity: Option<Rc<SearchIdentity>>,
    interactions: RefCell<HashMap<u128, Rc<PreparedInteraction>, RandomState>>,
    outcomes: RefCell<HashMap<u128, Option<GameOutcome>, RandomState>>,
    cache: RefCell<HashMap<u128, Rc<Vec<RuntimeAction>>, RandomState>>,
    weights: RefCell<BTreeMap<EntityFeatures, i32>>,
    parent_control: RefCell<HashMap<(u128, PlayerId), i32, RandomState>>,
    pub information_memory:
        std::cell::RefCell<crate::InformationMemory<RuntimeAction, GameTimeline>>,
}
impl RuntimeDomain {
    pub fn new(
        registry: RuleRegistry,
        factory: impl Fn(&GameTimeline) -> Result<Rc<dyn InteractionRules>, InteractionError> + 'static,
    ) -> Self {
        Self {
            registry,
            factory: Rc::new(factory),
            search_identity: None,
            interactions: RefCell::default(),
            outcomes: RefCell::default(),
            cache: RefCell::default(),
            weights: RefCell::default(),
            parent_control: RefCell::default(),
            information_memory: std::cell::RefCell::new(crate::InformationMemory::new()),
        }
    }

    /// Supplies a ruleset identity for positions with equivalent future play.
    /// Returning `None` uses the ordinary state and complete history identity.
    pub fn with_search_identity(
        mut self,
        identity: impl Fn(&GameTimeline) -> Option<u128> + 'static,
    ) -> Self {
        self.search_identity = Some(Rc::new(identity));
        self
    }

    pub fn outcome(
        &self,
        position: &GameTimeline,
    ) -> Result<Option<GameOutcome>, InteractionError> {
        let key = position.semantic_digest();
        if let Some(outcome) = self.outcomes.borrow().get(&key) {
            return Ok(outcome.clone());
        }
        let outcome = self
            .registry
            .outcome(RuleContext::from_state(
                position.current(),
                Some(position.history()),
            ))
            .map_err(|e| InteractionError::RuleViolation(e.to_string()))?;
        let mut outcomes = self.outcomes.borrow_mut();
        if outcomes.len() >= 256 {
            outcomes.clear();
        }
        outcomes.insert(key, outcome.clone());
        Ok(outcome)
    }
    fn prepared(
        &self,
        position: &GameTimeline,
    ) -> Result<Rc<PreparedInteraction>, InteractionError> {
        let key = position.semantic_digest();
        if let Some(interaction) = self.interactions.borrow().get(&key) {
            return Ok(interaction.clone());
        }
        let player = active(position.current())?;
        let interaction = Rc::new(PreparedInteraction {
            rules: (self.factory)(position)?,
            turn: position.begin_turn(player)?,
            driver: OnceCell::new(),
            tactical_driver: OnceCell::new(),
            summary: OnceCell::new(),
            control_score: Cell::new(None),
        });
        let mut interactions = self.interactions.borrow_mut();
        if interactions.len() >= 32 {
            interactions.retain(|_, interaction| Rc::strong_count(interaction) > 1);
        }
        interactions.insert(key, interaction.clone());
        Ok(interaction)
    }

    fn replay(
        &self,
        position: &GameTimeline,
        action: &RuntimeAction,
    ) -> Result<TurnSession, InteractionError> {
        if let (Some(movement), [input]) = (action.direct_move, action.input.choices.as_slice()) {
            if action.position_key == Some(position.semantic_digest()) {
                let prepared = self.prepared(position)?;
                let driver = if movement.tactical_list {
                    prepared.tactical_driver()?
                } else {
                    Some(prepared.driver()?)
                };
                if let Some(driver) = driver {
                    if driver
                        .issued_choice(movement.choice)
                        .is_ok_and(|choice| choice.kind == input.kind && choice.data == input.data)
                    {
                        return driver.clone().finish_with_choice(movement.choice);
                    }
                }
            }
        }
        let mut driver = self.prepared(position)?.driver()?.clone();
        for input in &action.input.choices {
            let interaction = driver.interaction();
            let matches = |choice: &monumla_core::Choice| {
                choice.kind == input.kind && choice.data == input.data
            };
            let id = action
                .direct_move
                .filter(|_| action.position_key == Some(position.semantic_digest()))
                .and_then(|movement| driver.issued_choice(movement.choice).ok())
                .filter(|choice| matches(choice))
                .or_else(|| interaction.choices.iter().find(|choice| matches(choice)))
                .ok_or_else(|| {
                    InteractionError::RuleViolation("Action is not legal in this position".into())
                })?
                .id;
            driver.choose(id)?;
        }
        driver.into_turn()
    }
    pub fn action_turn(
        &self,
        position: &GameTimeline,
        action: &RuntimeAction,
    ) -> Result<TurnSession, InteractionError> {
        if let Some(turn) = &action.turn {
            if action.position_key == Some(position.semantic_digest()) {
                return Ok((**turn).clone());
            }
        }
        self.replay(position, action)
    }
    pub fn action_path(
        &self,
        position: &GameTimeline,
        action: &RuntimeAction,
    ) -> Result<Vec<Position>, InteractionError> {
        let turn = self.action_turn(position, action)?;
        Ok(Self::path_for_steps(&turn.steps))
    }

    pub fn path_for_steps(steps: &[monumla_core::StepRecord]) -> Vec<Position> {
        let mut path = Vec::new();
        for step in steps {
            for change in &step.delta.changes {
                match change {
                    StateChange::EntityMoved { from, to, .. } => {
                        if path.is_empty() {
                            path.push(*from);
                        }
                        path.push(*to);
                    }
                    StateChange::EntityAdded { entity } if path.is_empty() => {
                        path.push(entity.position)
                    }
                    _ => {}
                }
            }
        }
        path
    }
    fn tactical(action: &RuntimeAction) -> bool {
        if let Some(movement) = action.direct_move {
            return movement.effects.removed.is_some();
        }
        action.turn.as_ref().is_some_and(|turn| {
            turn.steps
                .iter()
                .flat_map(|step| &step.delta.changes)
                .any(|change| {
                    matches!(
                        change,
                        StateChange::EntityRemoved { .. }
                            | StateChange::EntityTypeChanged { .. }
                            | StateChange::EntityControllerChanged { .. }
                    )
                })
        })
    }
}
impl SearchDomain for RuntimeDomain {
    type Position = GameTimeline;
    type Action = RuntimeAction;
    type Perspective = PlayerId;
    type Error = InteractionError;
    fn prepare(&self, position: &GameTimeline) -> Result<(), Self::Error> {
        if self.has_hidden_information() {
            return Err(InteractionError::RuleViolation("Hidden-information rules require observation sampling, not perfect-information search".into()));
        }
        if self.registry.has_position_score() {
            Ok(())
        } else {
            self.learn(position)
        }
    }
    fn terminal_score(
        &self,
        position: &GameTimeline,
        perspective: PlayerId,
    ) -> Result<Option<i32>, Self::Error> {
        Ok(self.outcome(position)?.map(|outcome| {
            let team = position
                .current()
                .players
                .get(&perspective)
                .and_then(|p| p.team);
            if outcome.winners.contains(&perspective)
                || team.is_some_and(|t| outcome.winning_teams.contains(&t))
            {
                100_000
            } else if outcome.losers.contains(&perspective)
                || team.is_some_and(|t| outcome.losing_teams.contains(&t))
            {
                -100_000
            } else {
                0
            }
        }))
    }
    fn evaluate(&self, position: &GameTimeline, perspective: PlayerId) -> Result<i32, Self::Error> {
        self.evaluate_features(position, perspective)
    }
    fn role(
        &self,
        position: &GameTimeline,
        perspective: PlayerId,
    ) -> Result<NodeRole, Self::Error> {
        Ok(
            if allied(position.current(), active(position.current())?, perspective) {
                NodeRole::Maximize
            } else {
                NodeRole::Minimize
            },
        )
    }
    fn actions(&self, position: &GameTimeline) -> Result<Vec<RuntimeAction>, Self::Error> {
        Ok(match self.action_list(position)? {
            ActionList::Owned(actions) => actions,
            ActionList::Shared(actions) => actions.as_ref().clone(),
        })
    }

    fn action_list(
        &self,
        position: &GameTimeline,
    ) -> Result<ActionList<RuntimeAction>, Self::Error> {
        let key = position.semantic_digest();
        if let Some(actions) = self.cache.borrow().get(&key) {
            return Ok(ActionList::Shared(actions.clone()));
        }
        if self.outcome(position)?.is_some() {
            return Ok(ActionList::Owned(Vec::new()));
        }
        let mut results = Vec::new();
        self.enumerate(position, |action| {
            results.push(action);
            Ok(true)
        })?;
        self.cache_actions(position, key, results)
            .map(ActionList::Shared)
    }

    fn retain_action_context(&self, position: &GameTimeline) -> Option<Rc<dyn Any>> {
        self.interactions
            .borrow()
            .get(&position.semantic_digest())
            .map(|interaction| Rc::clone(interaction) as Rc<dyn Any>)
    }

    fn play(
        &self,
        position: &GameTimeline,
        action: &RuntimeAction,
    ) -> Result<GameTimeline, Self::Error> {
        let turn = self.action_turn(position, action)?;
        let mut child = position.clone();
        child.commit_turn(turn)?;
        Ok(child)
    }
    fn position_key(&self, position: &GameTimeline) -> Option<u128> {
        self.search_identity
            .as_ref()
            .and_then(|identity| identity(position))
            .or_else(|| Some(position.semantic_digest()))
    }
    fn first_action(&self, position: &GameTimeline) -> Result<Option<RuntimeAction>, Self::Error> {
        if let Some(actions) = self.cache.borrow().get(&position.semantic_digest()) {
            return Ok(actions.first().cloned());
        }
        let mut first = None;
        self.enumerate(position, |action| {
            let losing = self.losing_declaration(position, &action)?;
            if !losing || first.is_none() {
                first = Some(action);
            }
            Ok(losing)
        })?;
        Ok(first)
    }
    fn action_key(&self, action: &RuntimeAction) -> Option<u64> {
        const HASHER: FixedState = FixedState::with_seed(0x9e37_79b9_7f4a_7c15);
        let mut hasher = HASHER.build_hasher();
        action.input.choices.len().hash(&mut hasher);
        for choice in &action.input.choices {
            choice.kind.hash(&mut hasher);
            choice.data.semantic_digest().hash(&mut hasher);
        }
        Some(hasher.finish())
    }
    fn action_priority(&self, position: &GameTimeline, action: &RuntimeAction) -> i32 {
        if let Some(movement) = action.direct_move {
            let movement = movement.effects;
            let before = position.current();
            let Some(victim) = movement.removed.and_then(|id| before.entities.get(&id)) else {
                return 0;
            };
            let weights = self.weights.borrow();
            let utility = |entity| {
                weights
                    .get(&entity_features(entity))
                    .copied()
                    .unwrap_or(100)
            };
            let gain = utility(victim);
            let gain = if position
                .current()
                .turn
                .active_players
                .first()
                .is_some_and(|actor| allied(before, victim.controller, *actor))
            {
                -gain
            } else {
                gain
            };
            let cost = before.entities.get(&movement.entity).map_or(0, utility);
            return gain * 16 - cost;
        }
        action.turn.as_ref().map_or(0, |turn| {
            let weights = self.weights.borrow();
            let utility = |entity: &monumla_core::EntityState| {
                weights
                    .get(&entity_features(entity))
                    .copied()
                    .unwrap_or(100)
            };
            let mut gain = 0;
            let mut cost = 0;
            for change in turn.steps.iter().flat_map(|step| &step.delta.changes) {
                match change {
                    StateChange::EntityRemoved { entity } => {
                        gain += if allied(&turn.before, entity.controller, turn.actor) {
                            -utility(entity)
                        } else {
                            utility(entity)
                        };
                    }
                    StateChange::EntityMoved { entity, .. } => {
                        if let Some(entity) = turn.before.entities.get(entity) {
                            cost = cost.max(utility(entity));
                        }
                    }
                    StateChange::EntityTypeChanged { .. } => {
                        gain += 100;
                    }
                    _ => {}
                }
            }
            if gain == 0 {
                0
            } else {
                gain * 16 - cost
            }
        })
    }
    fn can_reduce(&self, _position: &GameTimeline, action: &RuntimeAction) -> bool {
        !Self::tactical(action)
            && (action.direct_move.is_some()
                || action.turn.as_ref().is_some_and(|turn| {
                    turn.steps.len() == 1
                        && !turn.working.turn.active_players.contains(&turn.actor)
                        && turn.before.entities != turn.working.entities
                }))
    }
    fn allows_stand_pat(&self, position: &GameTimeline) -> Result<Option<bool>, Self::Error> {
        let interaction = self.prepared(position)?;
        if interaction.rules.requires_response(&interaction.turn)? {
            return Ok(Some(false));
        }
        if interaction.summary.get().is_none()
            && interaction.rules.quiet_move_witness(&interaction.turn)?
        {
            return Ok(Some(true));
        }
        if interaction
            .summary()?
            .is_some_and(|summary| summary.quiet_move)
        {
            return Ok(Some(true));
        }
        let cached = self
            .cache
            .borrow()
            .get(&position.semantic_digest())
            .cloned();
        if let Some(actions) = cached {
            for action in actions.iter() {
                if !Self::tactical(action) && !self.losing_declaration(position, action)? {
                    return Ok(Some(true));
                }
            }
            return Ok(Some(false));
        }
        let mut witness = false;
        let mut complete = Vec::new();
        self.enumerate(position, |action| {
            if !Self::tactical(&action) && !self.losing_declaration(position, &action)? {
                witness = true;
                Ok(false)
            } else {
                complete.push(action);
                Ok(true)
            }
        })?;
        if !witness {
            self.cache_actions(position, position.semantic_digest(), complete)?;
        }
        Ok(Some(witness))
    }

    fn stand_pat_bound(
        &self,
        position: &GameTimeline,
        perspective: PlayerId,
        role: NodeRole,
        threshold: i32,
    ) -> Result<Option<i32>, Self::Error> {
        if self.registry.has_position_score() {
            return Ok(None);
        }
        let interaction = self.prepared(position)?;
        // Mobility adds to the active side's control score. The control score
        // by itself is a lower bound for that side and an upper bound against it.
        let control = self
            .control_score(&interaction, position, perspective)?
            .clamp(-20_000, 20_000);
        let cutoff = match role {
            NodeRole::Maximize => control >= threshold,
            NodeRole::Minimize => control <= threshold,
        };
        Ok(cutoff.then_some(control))
    }

    fn quiescence(
        &self,
        position: &GameTimeline,
    ) -> Result<Option<Quiescence<RuntimeAction>>, Self::Error> {
        let interaction = self.prepared(position)?;
        if interaction.rules.requires_response(&interaction.turn)? {
            return Ok(Some(Quiescence {
                actions: self.actions(position)?,
                stand_pat: false,
            }));
        }
        if let Some(summary) = interaction.summary()? {
            if !summary.tactical {
                return Ok(None);
            }
            if summary.quiet_move {
                if let Some(driver) = interaction.tactical_driver()? {
                    if self.outcome(position)?.is_some() {
                        return Ok(None);
                    }
                    let mut actions = Vec::new();
                    self.enumerate_from(position, driver, true, |action| {
                        if Self::tactical(&action) && !self.losing_declaration(position, &action)? {
                            actions.push(action);
                        }
                        Ok(true)
                    })?;
                    return Ok((!actions.is_empty()).then_some(Quiescence {
                        actions,
                        stand_pat: true,
                    }));
                }
            }
        }
        let all = self.actions(position)?;
        let count = all.len();
        let actions: Vec<_> = all.into_iter().filter(Self::tactical).collect();
        if actions.is_empty() {
            Ok(None)
        } else {
            let stand_pat = actions.len() != count;
            Ok(Some(Quiescence { actions, stand_pat }))
        }
    }
    fn terminal_score_at_ply(
        &self,
        position: &GameTimeline,
        perspective: PlayerId,
        ply: u16,
    ) -> Result<Option<i32>, Self::Error> {
        Ok(self.terminal_score(position, perspective)?.map(|s| {
            if s > 0 {
                s - i32::from(ply)
            } else if s < 0 {
                s + i32::from(ply)
            } else {
                0
            }
        }))
    }
    fn score_to_cache(&self, s: i32, p: u16) -> i32 {
        if s > 90_000 {
            s + i32::from(p)
        } else if s < -90_000 {
            s - i32::from(p)
        } else {
            s
        }
    }
    fn score_from_cache(&self, s: i32, p: u16) -> i32 {
        if s > 90_000 {
            s - i32::from(p)
        } else if s < -90_000 {
            s + i32::from(p)
        } else {
            s
        }
    }
}
fn active(state: &GameState) -> Result<PlayerId, InteractionError> {
    state
        .turn
        .active_players
        .first()
        .copied()
        .ok_or_else(|| InteractionError::RuleViolation("Position has no active player".into()))
}

impl From<TurnInput> for RuntimeAction {
    fn from(input: TurnInput) -> Self {
        Self::from_input(input)
    }
}

#[cfg(test)]
mod tests;

impl RuntimeDomain {
    pub fn has_hidden_information(&self) -> bool {
        self.registry.information().is_some()
    }
    pub fn observation(
        &self,
        position: &GameTimeline,
        viewer: PlayerId,
    ) -> Result<GameTimeline, InteractionError> {
        if let Some(rule) = self.registry.information() {
            let state = rule
                .observe(position.current(), viewer)
                .map_err(|e| InteractionError::RuleViolation(e.to_string()))?;
            // No historical authority or redo snapshots cross this boundary.
            Ok(GameTimeline::new(state)?)
        } else {
            Ok(position.clone())
        }
    }
}
impl crate::InformationDomain for RuntimeDomain {
    fn observe(
        &self,
        position: &GameTimeline,
        viewer: PlayerId,
    ) -> Result<GameTimeline, InteractionError> {
        self.observation(position, viewer)
    }
    fn sample(
        &self,
        position: &GameTimeline,
        viewer: PlayerId,
        seed: u64,
    ) -> Result<GameTimeline, InteractionError> {
        let rule = self
            .registry
            .information()
            .ok_or_else(|| InteractionError::RuleViolation("No information rule".into()))?;
        let state = rule
            .sample(position.current(), viewer, seed)
            .map_err(|e| InteractionError::RuleViolation(e.to_string()))?;
        Ok(GameTimeline::new(state)?)
    }
}
