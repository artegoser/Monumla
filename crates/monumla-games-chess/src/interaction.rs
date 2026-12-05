use crate::{
    piece::is_standard_piece, ChessError, ChessMoveKind, ChessRules, ChessSide, Pawn, PseudoMove,
    PAWN,
};
use monumla_core::{
    Choice, ChoiceInput, ChoiceKind, ChoiceSpec, ChoiceSummary, EntityId, EntityState,
    EntityTypeId, History, InteractionError, InteractionFlow, InteractionRules, IssuedChoice,
    RuleContext, StateMap, TurnSession,
};

use std::{
    cell::{Ref, RefCell},
    collections::BTreeMap,
    sync::OnceLock,
};

#[derive(Default)]
struct InteractionCache {
    state: Option<monumla_core::GameState>,
    status: Option<crate::ChessStatus>,
    safety: Option<crate::game::KingSafety>,
    moves: BTreeMap<EntityId, Vec<PseudoMove>>,
}

const SELECTED_ENTITY: &str = "chess.selected_entity";
const PENDING_X: &str = "chess.pending_x";
const PENDING_Y: &str = "chess.pending_y";

pub struct ChessInteractionRules {
    rules: ChessRules,
    history: Option<History>,
    cache: RefCell<InteractionCache>,
}

impl ChessInteractionRules {
    pub fn new(rules: &ChessRules) -> Self {
        Self {
            rules: rules.clone(),
            history: None,
            cache: RefCell::default(),
        }
    }

    pub fn with_history(rules: &ChessRules, history: &History) -> Self {
        Self {
            rules: rules.clone(),
            history: Some(history.clone()),
            cache: RefCell::default(),
        }
    }

    fn side_to_move(&self, turn: &TurnSession) -> Result<ChessSide, InteractionError> {
        let [player] = turn.working.turn.active_players.as_slice() else {
            return Err(InteractionError::RuleViolation(
                "standard chess requires exactly one active player".into(),
            ));
        };
        ChessSide::from_player(*player).ok_or_else(|| {
            InteractionError::RuleViolation(format!("active player {player} is not a chess side"))
        })
    }

    pub fn selected_entity(draft: &StateMap) -> Option<EntityId> {
        let raw = draft.get(SELECTED_ENTITY)?.as_u64()?;
        let raw = u32::try_from(raw).ok()?;
        Some(EntityId::new(raw))
    }

    fn set_selected(draft: &mut StateMap, entity: EntityId) {
        draft.insert_static(SELECTED_ENTITY, u64::from(entity.get()));
        draft.remove(PENDING_X);
        draft.remove(PENDING_Y);
    }

    pub fn pending_target(draft: &StateMap) -> Option<monumla_core::Position> {
        let x = u16::try_from(draft.get(PENDING_X)?.as_u64()?).ok()?;
        let y = u16::try_from(draft.get(PENDING_Y)?.as_u64()?).ok()?;
        Some(monumla_core::Position::new(x, y))
    }

    fn set_pending_target(draft: &mut StateMap, target: monumla_core::Position) {
        draft.insert_static(PENDING_X, u64::from(target.x));
        draft.insert_static(PENDING_Y, u64::from(target.y));
    }

    fn clear_selection(draft: &mut StateMap) {
        draft.remove(SELECTED_ENTITY);
        draft.remove(PENDING_X);
        draft.remove(PENDING_Y);
    }

    fn rule_error(error: ChessError) -> InteractionError {
        InteractionError::RuleViolation(error.to_string())
    }

    fn move_summary(&self, entity: &EntityState) -> Option<ChoiceSummary> {
        self.cache
            .borrow()
            .safety
            .as_ref()
            .and_then(|safety| safety.move_summary(entity))
    }

    fn legal_moves(
        &self,
        turn: &TurnSession,
        entity: EntityId,
    ) -> Result<Ref<'_, [PseudoMove]>, InteractionError> {
        self.refresh_cache(&turn.working);
        if let Ok(moves) = Ref::filter_map(self.cache.borrow(), |cache| {
            cache.moves.get(&entity).map(Vec::as_slice)
        }) {
            return Ok(moves);
        }
        let moves = self
            .rules
            .legal_moves_with_safety(
                &turn.working,
                self.history.as_ref(),
                entity,
                &mut self.cache.borrow_mut().safety,
            )
            .map_err(Self::rule_error)?;
        self.cache.borrow_mut().moves.insert(entity, moves);
        Ok(Ref::map(self.cache.borrow(), |cache| {
            cache.moves[&entity].as_slice()
        }))
    }

    fn refresh_cache(&self, state: &monumla_core::GameState) {
        if !self
            .cache
            .borrow()
            .state
            .as_ref()
            .is_some_and(|cached| cached.shares_snapshot(state) || cached == state)
        {
            *self.cache.borrow_mut() = InteractionCache {
                state: Some(state.clone()),
                ..Default::default()
            };
        }
    }

    fn status(
        &self,
        turn: &TurnSession,
        history: &History,
    ) -> Result<crate::ChessStatus, InteractionError> {
        self.refresh_cache(&turn.working);
        if let Some(status) = &self.cache.borrow().status {
            return Ok(status.clone());
        }
        let status = self
            .rules
            .status_with_safety(&turn.working, history, &mut self.cache.borrow_mut().safety)
            .map_err(Self::rule_error)?;
        self.cache.borrow_mut().status = Some(status.clone());
        Ok(status)
    }

    fn movement_to(
        &self,
        turn: &TurnSession,
        actor: EntityId,
        target: monumla_core::Position,
    ) -> Result<PseudoMove, InteractionError> {
        self.legal_moves(turn, actor)?
            .iter()
            .copied()
            .find(|movement| movement.to == target)
            .ok_or_else(|| {
                InteractionError::RuleViolation("selected destination is not legal".into())
            })
    }

    fn execute(
        &self,
        turn: &mut TurnSession,
        movement: PseudoMove,
        input: Option<&ChoiceInput>,
    ) -> Result<InteractionFlow, InteractionError> {
        self.rules
            .execute_validated_move(turn, self.history.as_ref(), movement, input)
            .map_err(Self::rule_error)?;
        Ok(InteractionFlow::FinishTurn)
    }

    fn choices_matching(
        &self,
        turn: &TurnSession,
        draft: &StateMap,
        tactical_only: bool,
    ) -> Result<Vec<ChoiceSpec>, InteractionError> {
        let side = self.side_to_move(turn)?;
        let history = self.history.as_ref().unwrap_or(History::empty());
        let status = self.status(turn, history)?;
        if status.outcome.is_some() {
            return Ok(Vec::new());
        }

        if let Some(target) = Self::pending_target(draft) {
            let actor = Self::selected_entity(draft).ok_or_else(|| {
                InteractionError::RuleViolation(
                    "pending continuation has no selected entity".into(),
                )
            })?;
            let movement = self.movement_to(turn, actor, target)?;
            let choices = self
                .rules
                .move_choices(&turn.working, self.history.as_ref(), movement, draft)
                .map_err(Self::rule_error)?;
            if choices.is_empty() {
                return Err(InteractionError::RuleViolation(
                    "pending move continuation no longer has legal choices".into(),
                ));
            }
            return Ok(choices);
        }

        let mut choices = Vec::new();
        let selected = Self::selected_entity(draft);
        for entity in turn
            .working
            .entities
            .values()
            .filter(|entity| entity.controller == side.player())
        {
            if self
                .move_summary(entity)
                .is_some_and(|summary| summary.count == 0 || (tactical_only && !summary.tactical))
            {
                continue;
            }
            let legal_moves = self.legal_moves(turn, entity.id)?;
            let mut found = false;
            let mut quiet_metadata = None;
            for &movement in legal_moves.iter() {
                if tactical_only && !is_tactical(entity.entity_type, side, &movement) {
                    continue;
                }
                let needs_check = entity.owner != side.player()
                    || self
                        .rules
                        .needs_piece_input_check(entity.entity_type, side, movement.to);
                let has_continuation = needs_check
                    && !self
                        .rules
                        .piece_move_choices(&turn.working, self.history.as_ref(), movement)
                        .map_err(Self::rule_error)?
                        .is_empty();
                if has_continuation
                    && self
                        .rules
                        .move_choices(&turn.working, self.history.as_ref(), movement, draft)
                        .map_err(Self::rule_error)?
                        .is_empty()
                {
                    // A game rule filtered every required piece-local continuation,
                    // therefore this move cannot currently be completed.
                    continue;
                }

                if !found && !tactical_only {
                    choices.push(ChoiceSpec::entity(entity.id).for_presentation());
                }
                found = true;
                if selected.is_some_and(|selected| selected != entity.id) {
                    continue;
                }

                let mut choice = ChoiceSpec::position(movement.to);
                if self.rules.game_rule_count() == 0
                    && !has_continuation
                    && entity.owner == entity.controller
                    && entity.controller == turn.actor
                    && is_standard_piece(entity.entity_type)
                    && !matches!(movement.kind, crate::ChessMoveKind::Castle { .. })
                {
                    choice = choice.with_direct_move(entity.id, movement.capture);
                }
                choice.data = if movement.kind == crate::ChessMoveKind::Normal
                    && movement.capture.is_none()
                {
                    quiet_metadata
                        .get_or_insert_with(|| movement_data(entity.id, &movement))
                        .clone()
                } else {
                    movement_data(entity.id, &movement)
                };
                choices.push(choice);
            }
        }

        if tactical_only {
            return Ok(choices);
        }

        choices.extend(
            crate::interaction_draw::choices(&self.rules, &turn.working, history, &status)
                .map_err(Self::rule_error)?,
        );

        self.rules
            .resolve_game_choices(
                RuleContext::from_turn(turn, self.history.as_ref()),
                side.player(),
                draft,
                choices,
            )
            .map_err(Self::rule_error)
    }
}

impl InteractionRules for ChessInteractionRules {
    fn quiet_move_witness(&self, turn: &TurnSession) -> Result<bool, InteractionError> {
        if self.rules.game_rule_count() != 0 || !self.rules.has_standard_pieces() {
            return Ok(false);
        }
        let history = self.history.as_ref().unwrap_or(History::empty());
        let status = self.status(turn, history)?;
        if status.outcome.is_some() || status.in_check || status.side_to_move.player() != turn.actor
        {
            return Ok(false);
        }
        self.rules
            .has_quiet_move(
                &turn.working,
                self.history.as_ref(),
                status.side_to_move,
                &mut self.cache.borrow_mut().safety,
            )
            .map_err(Self::rule_error)
    }

    fn summarize_choices(
        &self,
        turn: &TurnSession,
    ) -> Result<Option<ChoiceSummary>, InteractionError> {
        if self.rules.game_rule_count() != 0 {
            return Ok(None);
        }
        let side = self.side_to_move(turn)?;
        let history = self.history.as_ref().unwrap_or(History::empty());
        let status = self.status(turn, history)?;
        let mut summary = ChoiceSummary {
            count: 0,
            quiet_move: false,
            tactical: false,
        };
        if status.outcome.is_some() {
            return Ok(Some(summary));
        }
        for entity in turn
            .working
            .entities
            .values()
            .filter(|entity| entity.controller == side.player())
        {
            if entity.owner != entity.controller || !is_standard_piece(entity.entity_type) {
                return Ok(None);
            }
            if let Some(quick) = self.move_summary(entity) {
                summary.count += quick.count;
                summary.quiet_move |= quick.quiet_move;
                summary.tactical |= quick.tactical;
                continue;
            }
            let moves = self.legal_moves(turn, entity.id)?;
            if !moves.is_empty() {
                // The ordinary choice list includes one piece selection and
                // one destination per legal move before any promotion input.
                summary.count += 1 + moves.len();
            }
            for movement in moves.iter() {
                let tactical = is_tactical(entity.entity_type, side, movement);
                summary.tactical |= tactical;
                summary.quiet_move |= !tactical;
            }
        }
        summary.count +=
            crate::interaction_draw::choices(&self.rules, &turn.working, history, &status)
                .map_err(Self::rule_error)?
                .len();
        Ok(Some(summary))
    }

    fn requires_response(&self, turn: &TurnSession) -> Result<bool, InteractionError> {
        let status = self.status(turn, self.history.as_ref().unwrap_or(History::empty()))?;
        Ok(status.in_check && status.outcome.is_none())
    }

    fn tactical_choices(
        &self,
        turn: &TurnSession,
    ) -> Result<Option<Vec<ChoiceSpec>>, InteractionError> {
        if self.rules.game_rule_count() != 0 || !self.rules.has_standard_pieces() {
            return Ok(None);
        }
        self.choices_matching(turn, &StateMap::new(), true)
            .map(Some)
    }

    fn choices(
        &self,
        turn: &TurnSession,
        draft: &StateMap,
    ) -> Result<Vec<ChoiceSpec>, InteractionError> {
        self.choices_matching(turn, draft, false)
    }

    fn apply_issued_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        issued: IssuedChoice<'_>,
    ) -> Result<InteractionFlow, InteractionError> {
        let choice = issued.choice();
        let (ChoiceKind::SelectPosition { position }, Some(direct)) =
            (&choice.kind, choice.direct_move)
        else {
            return self.apply_choice(turn, draft, choice);
        };
        if self.rules.game_rule_count() != 0 || !self.rules.has_standard_pieces() {
            return self.apply_choice(turn, draft, choice);
        }
        let actor = direct.entity;
        if Self::selected_entity(draft).is_some_and(|selected| selected != actor) {
            return Err(InteractionError::RuleViolation(
                "destination belongs to a different selected entity".into(),
            ));
        }
        let from = turn.working.entity(actor)?.position;
        let movement = match (
            choice
                .data
                .get("move_kind")
                .and_then(monumla_core::StateValue::as_str),
            direct.removed,
        ) {
            (Some("normal"), capture) => PseudoMove::new(actor, from, *position, capture),
            (Some("en_passant"), Some(victim)) => {
                PseudoMove::en_passant(actor, from, *position, victim)
            }
            _ => return self.apply_choice(turn, draft, choice),
        };
        let result = self.execute(turn, movement, None)?;
        Self::clear_selection(draft);
        Ok(result)
    }

    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError> {
        if let Some(flow) = self
            .rules
            .apply_game_choice(self.history.as_ref(), turn, draft, choice)
            .map_err(Self::rule_error)?
        {
            return Ok(flow);
        }

        if crate::interaction_draw::apply(
            &self.rules,
            self.history.as_ref().unwrap_or(History::empty()),
            turn,
            choice,
        )
        .map_err(Self::rule_error)?
        {
            Self::clear_selection(draft);
            return Ok(InteractionFlow::FinishTurn);
        }

        if let Some(target) = Self::pending_target(draft) {
            let actor = Self::selected_entity(draft).ok_or_else(|| {
                InteractionError::RuleViolation(
                    "pending continuation has no selected entity".into(),
                )
            })?;
            let movement = self.movement_to(turn, actor, target)?;
            let input = ChoiceInput::from(choice);
            let result = self.execute(turn, movement, Some(&input))?;
            Self::clear_selection(draft);
            return Ok(result);
        }

        match &choice.kind {
            ChoiceKind::SelectEntity { entity } => {
                if Self::selected_entity(draft) == Some(*entity) {
                    Self::clear_selection(draft);
                    return Ok(InteractionFlow::Continue);
                }
                let side = self.side_to_move(turn)?;
                let piece = turn.working.entity(*entity)?;
                if piece.controller != side.player() {
                    return Err(InteractionError::RuleViolation(
                        "selected entity is not controlled by the active player".into(),
                    ));
                }
                if self.legal_moves(turn, *entity)?.is_empty() {
                    return Err(InteractionError::RuleViolation(
                        "selected entity has no legal moves".into(),
                    ));
                }
                Self::set_selected(draft, *entity);
                Ok(InteractionFlow::Continue)
            }
            ChoiceKind::SelectPosition { position } => {
                let actor_from_choice = choice
                    .data
                    .get("actor")
                    .and_then(monumla_core::StateValue::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .map(EntityId::new)
                    .ok_or_else(|| {
                        InteractionError::RuleViolation("destination choice has no actor".into())
                    })?;
                let selected = Self::selected_entity(draft);
                let direct = choice
                    .direct_move
                    .is_some_and(|movement| movement.entity == actor_from_choice)
                    && self.rules.game_rule_count() == 0
                    && self.rules.has_standard_pieces();
                let actor = match selected {
                    Some(selected) if selected != actor_from_choice => {
                        return Err(InteractionError::RuleViolation(
                            "destination belongs to a different selected entity".into(),
                        ));
                    }
                    Some(selected) => selected,
                    None => {
                        if !direct {
                            Self::set_selected(draft, actor_from_choice);
                        }
                        actor_from_choice
                    }
                };
                let movement = self.movement_to(turn, actor, *position)?;
                let local_continuations = self
                    .rules
                    .piece_move_choices(&turn.working, self.history.as_ref(), movement)
                    .map_err(Self::rule_error)?;
                if !local_continuations.is_empty() {
                    if direct && selected.is_none() {
                        Self::set_selected(draft, actor);
                    }
                    let choices = self
                        .rules
                        .move_choices(&turn.working, self.history.as_ref(), movement, draft)
                        .map_err(Self::rule_error)?;
                    if choices.is_empty() {
                        return Err(InteractionError::RuleViolation(
                            "move has no legal continuation after game-rule filtering".into(),
                        ));
                    }
                    Self::set_pending_target(draft, *position);
                    return Ok(InteractionFlow::Continue);
                }

                let result = self.execute(turn, movement, None)?;
                Self::clear_selection(draft);
                Ok(result)
            }
            _ => Err(InteractionError::RuleViolation(
                "choice is not valid for the current chess interaction".into(),
            )),
        }
    }
}

pub(crate) fn is_tactical(kind: EntityTypeId, side: ChessSide, movement: &PseudoMove) -> bool {
    movement.capture.is_some()
        || (kind == PAWN && Pawn::is_promotion_destination(side, movement.to))
}

fn movement_data(actor: EntityId, movement: &PseudoMove) -> StateMap {
    // Ordinary move data contains just the two IDs and move kind. The
    // destination is in the choice itself, so these maps can be reused.
    const COMMON_IDS: usize = 64;
    static NORMAL_DATA: [[OnceLock<StateMap>; COMMON_IDS + 1]; COMMON_IDS] =
        [const { [const { OnceLock::new() }; COMMON_IDS + 1] }; COMMON_IDS];

    let kind = match movement.kind {
        ChessMoveKind::Normal => {
            let capture = movement.capture.map_or(0, |id| id.get().saturating_add(1));
            if let Some(data) = NORMAL_DATA
                .get(actor.get() as usize)
                .and_then(|row| row.get(capture as usize))
            {
                return data
                    .get_or_init(|| build_movement_data(actor, movement.capture, "normal"))
                    .clone();
            }
            "normal"
        }
        ChessMoveKind::EnPassant { .. } => "en_passant",
        ChessMoveKind::Castle { .. } => "castle",
    };
    build_movement_data(actor, movement.capture, kind)
}

fn build_movement_data(actor: EntityId, capture: Option<EntityId>, kind: &str) -> StateMap {
    let actor = ("actor", u64::from(actor.get()).into());
    let kind = ("move_kind", kind.into());
    match capture {
        Some(capture) => StateMap::from_static_entries([
            actor,
            ("capture", u64::from(capture.get()).into()),
            kind,
        ]),
        None => StateMap::from_static_entries([actor, kind]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monumla_core::{InteractionDriver, Position};
    use std::rc::Rc;

    #[test]
    fn normal_move_data_preserves_ids_and_uses_copy_on_write() {
        let origin = Position::new(1, 1);
        let destination = Position::new(2, 2);
        for (actor, capture) in [
            (1, None),
            (1, Some(2)),
            (1, Some(u32::MAX)),
            (u32::MAX, None),
        ] {
            let actor = EntityId::new(actor);
            let capture = capture.map(EntityId::new);
            let movement = PseudoMove::new(actor, origin, destination, capture);
            let expected = build_movement_data(actor, capture, "normal");
            let mut data = movement_data(actor, &movement);
            assert_eq!(data, expected);
            data.insert_static("move_kind", "castle");
            assert_eq!(movement_data(actor, &movement), expected);
        }
    }

    #[test]
    fn issued_moves_match_ordinary_validation() {
        let rules = ChessRules::standard();
        for fen in [
            crate::STANDARD_FEN,
            "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 2",
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        ] {
            let game = rules.from_fen(fen).unwrap();
            let timeline = &game.timeline;
            let actor = rules.side_to_move(timeline.current()).unwrap().player();
            let turn = timeline.begin_turn(actor).unwrap();
            let ruleset = Rc::new(ChessInteractionRules::with_history(
                &rules,
                timeline.history(),
            ));
            let driver = InteractionDriver::new(ruleset.clone(), turn.clone()).unwrap();

            for choice in driver
                .interaction()
                .choices
                .iter()
                .filter(|choice| choice.direct_move.is_some())
            {
                let mut ordinary = turn.clone();
                let mut draft = StateMap::new();
                assert_eq!(
                    ruleset
                        .apply_choice(&mut ordinary, &mut draft, choice)
                        .unwrap(),
                    InteractionFlow::FinishTurn
                );
                let issued = driver.clone().finish_with_choice(choice.id).unwrap();
                assert_eq!(ordinary.working, issued.working, "{fen}");
                assert_eq!(ordinary.steps, issued.steps, "{fen}");
            }
        }
    }
}
