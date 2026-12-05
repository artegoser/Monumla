use crate::{
    attack_masks::{bit_at, AttackMasks},
    piece::{has_moved, is_standard_piece, set_has_moved, set_moved_metadata},
    pieces::king::castling_moves,
    Bishop, ChessError, ChessMoveKind, ChessPieceContext, ChessPieceRule, ChessSide, King, Knight,
    Pawn, PseudoMove, Queen, Rook, BISHOP, KING, KNIGHT, PAWN, QUEEN, ROOK,
};
use monumla_core::{
    Choice, ChoiceInput, ChoiceSpec, ChoiceSummary, EntityId, EntityPresentation, EntityState,
    EntityTypeId, GameRule, GameRuleSet, GameState, History, InteractionFlow, PlayerId,
    PlayerState, Position, RecordedAction, RuleContext, StateMap, TeamId, TeamState, TurnSession,
};
use std::{collections::BTreeMap, sync::Arc};

pub const WHITE_PLAYER: PlayerId = PlayerId::new(1);
pub const BLACK_PLAYER: PlayerId = PlayerId::new(2);
pub const WHITE_TEAM: TeamId = TeamId::new(1);
pub const BLACK_TEAM: TeamId = TeamId::new(2);

impl ChessSide {
    pub const fn player(self) -> PlayerId {
        match self {
            Self::White => WHITE_PLAYER,
            Self::Black => BLACK_PLAYER,
        }
    }

    pub const fn team(self) -> TeamId {
        match self {
            Self::White => WHITE_TEAM,
            Self::Black => BLACK_TEAM,
        }
    }

    pub const fn from_player(player: PlayerId) -> Option<Self> {
        if player.get() == WHITE_PLAYER.get() {
            Some(Self::White)
        } else if player.get() == BLACK_PLAYER.get() {
            Some(Self::Black)
        } else {
            None
        }
    }

    pub const fn forward(self) -> i16 {
        match self {
            Self::White => 1,
            Self::Black => -1,
        }
    }

    pub const fn pawn_start_rank(self) -> u16 {
        match self {
            Self::White => 1,
            Self::Black => 6,
        }
    }

    pub const fn opponent(self) -> Self {
        match self {
            Self::White => Self::Black,
            Self::Black => Self::White,
        }
    }

    pub const fn home_rank(self) -> u16 {
        match self {
            Self::White => 0,
            Self::Black => 7,
        }
    }
}

pub fn empty_chess_state() -> Result<GameState, ChessError> {
    let mut state = GameState::new(8, 8)?;
    state.add_team(TeamState::new(WHITE_TEAM))?;
    state.add_team(TeamState::new(BLACK_TEAM))?;
    state.add_player(PlayerState::new(WHITE_PLAYER).with_team(WHITE_TEAM))?;
    state.add_player(PlayerState::new(BLACK_PLAYER).with_team(BLACK_TEAM))?;
    state.set_active_player(WHITE_PLAYER)?;
    Ok(state)
}

pub fn standard_chess_state() -> Result<GameState, ChessError> {
    let mut state = empty_chess_state()?;
    let back_rank = [ROOK, KNIGHT, BISHOP, QUEEN, KING, BISHOP, KNIGHT, ROOK];
    let mut next_id = 1_u32;

    for (x, entity_type) in back_rank.iter().copied().enumerate() {
        add_piece(
            &mut state,
            &mut next_id,
            entity_type,
            ChessSide::White,
            Position::new(x as u16, 0),
        )?;
    }
    for x in 0..8_u16 {
        add_piece(
            &mut state,
            &mut next_id,
            PAWN,
            ChessSide::White,
            Position::new(x, 1),
        )?;
    }
    for x in 0..8_u16 {
        add_piece(
            &mut state,
            &mut next_id,
            PAWN,
            ChessSide::Black,
            Position::new(x, 6),
        )?;
    }
    for (x, entity_type) in back_rank.iter().copied().enumerate() {
        add_piece(
            &mut state,
            &mut next_id,
            entity_type,
            ChessSide::Black,
            Position::new(x as u16, 7),
        )?;
    }

    state.validate()?;
    Ok(state)
}

fn add_piece(
    state: &mut GameState,
    next_id: &mut u32,
    entity_type: EntityTypeId,
    side: ChessSide,
    position: Position,
) -> Result<EntityId, ChessError> {
    let id = EntityId::new(*next_id);
    *next_id = (*next_id).saturating_add(1);
    let mut entity = EntityState::new(id, entity_type, side.player(), position);
    set_has_moved(&mut entity, false);
    state.add_entity(entity)?;
    Ok(id)
}

#[derive(Clone)]
pub struct ChessRules {
    pieces: Arc<BTreeMap<EntityTypeId, Arc<dyn ChessPieceRule>>>,
    game_rules: GameRuleSet,
    pub(crate) position_memo: Arc<crate::outcome::PositionMemo>,
}

#[derive(Clone, Copy)]
pub(crate) struct KingSafety {
    pub(crate) side: ChessSide,
    pub(crate) square: Position,
    pub(crate) in_check: bool,
    masks: Option<AttackMasks>,
    pins: u64,
}

impl KingSafety {
    pub(crate) fn attacked_by_opponent(&self, square: Position) -> Option<bool> {
        Some(self.masks.as_ref()?.attacked(self.side.opponent(), square))
    }

    pub(crate) fn move_summary(&self, entity: &EntityState) -> Option<ChoiceSummary> {
        let masks = self.masks.as_ref()?;
        if self.in_check
            || entity.owner != self.side.player()
            || self.pins & bit_at(entity.position) != 0
        {
            return None;
        }
        masks.move_summary(self.side, entity)
    }

    fn move_witness(&self, entity: &EntityState, quiet_only: bool) -> Option<bool> {
        if entity.entity_type == KING && entity.owner == self.side.player() {
            // A king step is sufficient. Leave castling and other moves to the
            // ordinary generator if the masks cannot prove a legal step.
            return self
                .masks
                .as_ref()?
                .has_king_step(self.side, entity.position, quiet_only)
                .then_some(true);
        }
        self.move_summary(entity).map(|summary| {
            if quiet_only {
                summary.quiet_move
            } else {
                summary.count != 0
            }
        })
    }
}

impl ChessRules {
    pub fn standard() -> Self {
        let mut rules = Self {
            pieces: Arc::default(),
            game_rules: GameRuleSet::new(),
            position_memo: Arc::default(),
        };
        rules.register(Pawn).expect("pawn type is unique");
        rules.register(Knight).expect("knight type is unique");
        rules.register(Bishop).expect("bishop type is unique");
        rules.register(Rook).expect("rook type is unique");
        rules.register(Queen).expect("queen type is unique");
        rules.register(King).expect("king type is unique");
        rules
    }

    pub fn outcome_rule(&self) -> crate::ChessOutcomeRule {
        crate::ChessOutcomeRule::new(self.clone())
    }

    pub fn register_game_rule<R>(&mut self, rule: R)
    where
        R: GameRule + 'static,
    {
        self.game_rules.register(rule);
        self.position_memo = Arc::default();
    }

    pub fn game_rule_count(&self) -> usize {
        self.game_rules.len()
    }

    pub(crate) fn has_standard_pieces(&self) -> bool {
        self.pieces.len() == 6
    }

    pub fn register<R>(&mut self, rule: R) -> Result<(), ChessError>
    where
        R: ChessPieceRule + 'static,
    {
        let entity_type = rule.entity_type();
        if self.pieces.contains_key(&entity_type) {
            return Err(ChessError::DuplicatePieceRule(entity_type));
        }
        Arc::make_mut(&mut self.pieces).insert(entity_type, Arc::new(rule));
        self.position_memo = Arc::default();
        Ok(())
    }

    pub fn piece_rule(&self, entity_type: EntityTypeId) -> Result<&dyn ChessPieceRule, ChessError> {
        self.pieces
            .get(&entity_type)
            .map(Arc::as_ref)
            .ok_or(ChessError::PieceRuleNotFound(entity_type))
    }

    pub fn presentation(
        &self,
        state: &GameState,
        history: Option<&History>,
        entity: EntityId,
    ) -> Result<EntityPresentation, ChessError> {
        let context = RuleContext::from_state(state, history).entity_context(entity)?;
        Ok(self
            .piece_rule(context.entity().entity_type)?
            .presentation(context)?)
    }

    pub(crate) fn piece_move_choices(
        &self,
        state: &GameState,
        history: Option<&History>,
        movement: PseudoMove,
    ) -> Result<Vec<ChoiceSpec>, ChessError> {
        let context = ChessPieceContext::with_history(state, history, movement.actor)?;
        self.piece_rule(context.entity().entity_type)?
            .move_choices(context, &movement)
    }

    pub(crate) fn needs_piece_input_check(
        &self,
        piece: EntityTypeId,
        side: ChessSide,
        to: Position,
    ) -> bool {
        !self.has_standard_pieces()
            || !is_standard_piece(piece)
            || (piece == PAWN && Pawn::is_promotion_destination(side, to))
    }

    pub fn move_choices(
        &self,
        state: &GameState,
        history: Option<&History>,
        movement: PseudoMove,
        draft: &StateMap,
    ) -> Result<Vec<ChoiceSpec>, ChessError> {
        let actor = state.entity(movement.actor)?.controller;
        let choices = self.piece_move_choices(state, history, movement)?;
        Ok(self.game_rules.transform_choices(
            RuleContext::from_state(state, history),
            actor,
            draft,
            choices,
        )?)
    }

    pub fn resolve_game_choices(
        &self,
        context: RuleContext<'_>,
        actor: PlayerId,
        draft: &StateMap,
        choices: Vec<ChoiceSpec>,
    ) -> Result<Vec<ChoiceSpec>, ChessError> {
        Ok(self
            .game_rules
            .resolve_choices(context, actor, draft, choices)?)
    }

    pub fn apply_game_choice(
        &self,
        history: Option<&History>,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: &Choice,
    ) -> Result<Option<InteractionFlow>, ChessError> {
        Ok(self.game_rules.apply_choice(history, turn, draft, choice)?)
    }

    pub fn pseudo_moves(
        &self,
        state: &GameState,
        entity: EntityId,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        self.pseudo_moves_with_history(state, None, entity)
    }

    pub fn pseudo_moves_with_history(
        &self,
        state: &GameState,
        history: Option<&History>,
        entity: EntityId,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        let context = ChessPieceContext::with_history(state, history, entity)?;
        self.pseudo_moves_for(context, None)
    }

    fn pseudo_moves_for(
        &self,
        context: ChessPieceContext<'_>,
        safety: Option<&KingSafety>,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        let mut moves = self
            .piece_rule(context.entity().entity_type)?
            .pseudo_moves(context)?;
        if context.entity().entity_type == KING {
            moves.extend(castling_moves(self, context, safety)?);
        }
        Ok(moves)
    }

    pub fn attacks(
        &self,
        state: &GameState,
        entity: EntityId,
    ) -> Result<Vec<Position>, ChessError> {
        let context = ChessPieceContext::new(state, entity)?;
        self.piece_rule(context.entity().entity_type)?
            .attacks(context)
    }

    pub fn king(&self, state: &GameState, side: ChessSide) -> Result<EntityId, ChessError> {
        let mut kings = state
            .entities
            .values()
            .filter(|entity| entity.owner == side.player() && entity.entity_type == KING)
            .map(|entity| entity.id);
        let king = kings.next().ok_or(ChessError::MissingKing(side.player()))?;
        if kings.next().is_some() {
            return Err(ChessError::MultipleKings(side.player()));
        }
        Ok(king)
    }

    pub fn is_square_attacked(
        &self,
        state: &GameState,
        by_side: ChessSide,
        square: Position,
    ) -> Result<bool, ChessError> {
        for entity in state
            .entities
            .values()
            .filter(|entity| entity.owner == by_side.player())
        {
            let context = ChessPieceContext::for_entity(state, None, entity);
            if self
                .piece_rule(context.entity().entity_type)?
                .attacks_square(context, square)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn in_check(&self, state: &GameState, side: ChessSide) -> Result<bool, ChessError> {
        Ok(self.king_safety(state, side)?.in_check)
    }

    pub(crate) fn king_safety(
        &self,
        state: &GameState,
        side: ChessSide,
    ) -> Result<KingSafety, ChessError> {
        let masks = self
            .has_standard_pieces()
            .then(|| AttackMasks::from_state(state))
            .flatten();
        let (square, in_check, pins) = match &masks {
            Some(masks) => {
                let square = masks.king_square(side)?;
                (
                    square,
                    masks.attacked(side.opponent(), square),
                    masks.pinned(side, square),
                )
            }
            None => {
                let square = state.entity(self.king(state, side)?)?.position;
                (
                    square,
                    self.is_square_attacked(state, side.opponent(), square)?,
                    0,
                )
            }
        };
        Ok(KingSafety {
            side,
            square,
            in_check,
            masks,
            pins,
        })
    }

    pub fn legal_moves(
        &self,
        state: &GameState,
        entity: EntityId,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        self.legal_moves_with_history(state, None, entity)
    }

    pub fn legal_moves_with_history(
        &self,
        state: &GameState,
        history: Option<&History>,
        entity: EntityId,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        self.legal_moves_with_safety(state, history, entity, &mut None)
    }

    pub(crate) fn legal_moves_with_safety(
        &self,
        state: &GameState,
        history: Option<&History>,
        entity: EntityId,
        safety: &mut Option<KingSafety>,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        self.legal_moves_up_to(state, history, entity, safety, usize::MAX, false)
    }

    /// Reuse the pseudo-move buffer and stop early for a legal-move witness.
    fn legal_moves_up_to(
        &self,
        state: &GameState,
        history: Option<&History>,
        entity: EntityId,
        safety: &mut Option<KingSafety>,
        limit: usize,
        quiet_only: bool,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        let actor = state.entity(entity)?;
        let side =
            ChessSide::from_player(actor.owner).ok_or(ChessError::UnknownSide(actor.owner))?;
        let context = ChessPieceContext::for_entity(state, history, actor);
        let mut moves = self.pseudo_moves_for(context, safety.as_ref())?;
        let standard = self.has_standard_pieces();
        let (fixed_king, normal_moves_safe) =
            if standard && actor.entity_type != KING && !moves.is_empty() {
                let cached = safety.as_ref().filter(|assessment| assessment.side == side);
                let square = match cached {
                    Some(assessment) => assessment.square,
                    None => state.entity(self.king(state, side)?)?.position,
                };
                let could_uncover = if cached.is_some_and(|assessment| assessment.in_check) {
                    true
                } else if let Some(known) = cached.filter(|assessment| assessment.masks.is_some()) {
                    known.pins & bit_at(actor.position) != 0
                } else {
                    self.could_uncover_check(state, side, square, actor.position)?
                };
                let safe = if could_uncover {
                    false
                } else if cached.is_some() {
                    true
                } else {
                    let in_check = self.is_square_attacked(state, side.opponent(), square)?;
                    *safety = Some(KingSafety {
                        side,
                        square,
                        in_check,
                        masks: None,
                        pins: 0,
                    });
                    !in_check
                };
                (Some(square), safe)
            } else {
                (None, false)
            };
        let mut legal = 0;
        let mut scratch = None;
        let assessment = safety.as_ref().filter(|assessment| assessment.side == side);
        let masks = assessment.and_then(|assessment| assessment.masks.as_ref());
        for index in 0..moves.len() {
            let movement = moves[index];
            if quiet_only && crate::interaction::is_tactical(actor.entity_type, side, &movement) {
                continue;
            }
            let captured = movement.capture.map(|id| state.entity(id)).transpose()?;
            if captured.is_some_and(|entity| entity.entity_type == KING) {
                continue;
            }
            // Built-in attack rules read placement and ownership during this
            // probe. The ordinary move still records metadata and reactions.
            let checked = if normal_moves_safe && movement.kind == ChessMoveKind::Normal {
                false
            } else if standard && !matches!(movement.kind, ChessMoveKind::Castle { .. }) {
                match (masks, assessment) {
                    (Some(masks), Some(assessment)) => masks.attacked_after_move(
                        side.opponent(),
                        if actor.entity_type == KING {
                            movement.to
                        } else {
                            assessment.square
                        },
                        movement.from,
                        movement.to,
                        captured.map(|entity| entity.position),
                    ),
                    _ => scratch.get_or_insert_with(|| state.clone()).inspect_move(
                        entity,
                        movement.to,
                        movement.capture,
                        |after| {
                            if let Some(square) = fixed_king {
                                self.is_square_attacked(after, side.opponent(), square)
                            } else {
                                self.in_check(after, side)
                            }
                        },
                    )?,
                }
            } else {
                let mut candidate = state.clone();
                self.apply_move_unchecked(&mut candidate, &movement)?;
                self.in_check(&candidate, side)?
            };
            if !checked {
                moves[legal] = movement;
                legal += 1;
                if legal == limit {
                    break;
                }
            }
        }
        moves.truncate(legal);
        Ok(moves)
    }

    fn could_uncover_check(
        &self,
        state: &GameState,
        side: ChessSide,
        king: Position,
        origin: Position,
    ) -> Result<bool, ChessError> {
        let dx = i32::from(origin.x) - i32::from(king.x);
        let dy = i32::from(origin.y) - i32::from(king.y);
        let diagonal = dx != 0 && dy != 0;
        if diagonal && dx.abs() != dy.abs() {
            return Ok(false);
        }
        let slider = if diagonal { BISHOP } else { ROOK };
        let mut at = origin;
        // In a normal move the destination stays occupied. Only the vacated
        // origin can expose an attack from behind the moving piece.
        while let Some(next) =
            crate::piece::offset(state, at, dx.signum() as i16, dy.signum() as i16)
        {
            if let Some(piece) = state.entity_at(next)? {
                return Ok(piece.owner == side.opponent().player()
                    && (piece.entity_type == slider || piece.entity_type == QUEEN));
            }
            at = next;
        }
        Ok(false)
    }
    pub(crate) fn has_legal_move(
        &self,
        state: &GameState,
        history: Option<&History>,
        side: ChessSide,
        safety: &mut Option<KingSafety>,
    ) -> Result<bool, ChessError> {
        for entity in state.entities.values().filter(|e| e.owner == side.player()) {
            let known = safety
                .as_ref()
                .and_then(|assessment| assessment.move_witness(entity, false));
            let legal = match known {
                Some(legal) => legal,
                None => !self
                    .legal_moves_up_to(state, history, entity.id, safety, 1, false)?
                    .is_empty(),
            };
            if legal {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn has_quiet_move(
        &self,
        state: &GameState,
        history: Option<&History>,
        side: ChessSide,
        safety: &mut Option<KingSafety>,
    ) -> Result<bool, ChessError> {
        for entity in state
            .entities
            .values()
            .filter(|entity| entity.owner == side.player() && entity.controller == entity.owner)
        {
            let known = safety
                .as_ref()
                .and_then(|assessment| assessment.move_witness(entity, true));
            let quiet = match known {
                Some(quiet) => quiet,
                None => !self
                    .legal_moves_up_to(state, history, entity.id, safety, 1, true)?
                    .is_empty(),
            };
            if quiet {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn legal_moves_for_side(
        &self,
        state: &GameState,
        side: ChessSide,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        self.legal_moves_for_side_with_history(state, None, side)
    }

    pub fn legal_moves_for_side_with_history(
        &self,
        state: &GameState,
        history: Option<&History>,
        side: ChessSide,
    ) -> Result<Vec<PseudoMove>, ChessError> {
        let mut legal = Vec::new();
        let mut safety = None;
        for entity in state
            .entities
            .values()
            .filter(|entity| entity.owner == side.player())
        {
            legal.extend(self.legal_moves_with_safety(state, history, entity.id, &mut safety)?);
        }
        Ok(legal)
    }

    pub fn execute_move(
        &self,
        turn: &mut TurnSession,
        history: Option<&History>,
        movement: PseudoMove,
        input: Option<&ChoiceInput>,
    ) -> Result<(), ChessError> {
        if self
            .status(&turn.working, history.unwrap_or(History::empty()))?
            .outcome
            .is_some()
        {
            return Err(ChessError::GameFinished);
        }
        if !self
            .legal_moves_with_history(&turn.working, history, movement.actor)?
            .contains(&movement)
        {
            return Err(ChessError::IllegalMove(movement.actor, movement.to));
        }
        self.execute_validated_move(turn, history, movement, input)
    }

    /// Interaction choices already proved legality for this exact working state.
    /// Keep reactions and input validation; avoid generating the same legal set again.
    pub(crate) fn execute_validated_move(
        &self,
        turn: &mut TurnSession,
        history: Option<&History>,
        movement: PseudoMove,
        input: Option<&ChoiceInput>,
    ) -> Result<(), ChessError> {
        self.game_rules
            .validate(RuleContext::from_turn(turn, history))?;
        let actor = turn.working.entity(movement.actor)?;
        let side =
            ChessSide::from_player(actor.owner).ok_or(ChessError::UnknownSide(actor.owner))?;
        let actor_type = actor.entity_type;
        let is_capture = movement.capture.is_some();
        let piece_rule = if input.is_some()
            || !self.game_rules.is_empty()
            || self.needs_piece_input_check(actor_type, side, movement.to)
        {
            let piece_context =
                ChessPieceContext::with_history(&turn.working, history, movement.actor)?;
            let piece_rule = self.piece_rule(actor_type)?;
            let local_choices = piece_rule.move_choices(piece_context, &movement)?;
            let had_local_choices = !local_choices.is_empty();
            let allowed_inputs = self.game_rules.transform_choices(
                RuleContext::from_turn(turn, history),
                actor.controller,
                &StateMap::new(),
                local_choices,
            )?;
            if had_local_choices && allowed_inputs.is_empty() {
                return Err(ChessError::MoveInputRejected(movement.actor));
            }
            piece_rule.validate_move_input(piece_context, &movement, input)?;
            if let Some(input) = input {
                if !allowed_inputs
                    .iter()
                    .any(|choice| choice.kind == input.kind && choice.data == input.data)
                {
                    return Err(ChessError::MoveInputRejected(movement.actor));
                }
            }
            Some(piece_rule)
        } else {
            None
        };

        let action_data = StateMap::from_static_entries([
            ("actor", u64::from(movement.actor.get()).into()),
            ("from_x", u64::from(movement.from.x).into()),
            ("from_y", u64::from(movement.from.y).into()),
            ("to_x", u64::from(movement.to.x).into()),
            ("to_y", u64::from(movement.to.y).into()),
        ]);

        let action = RecordedAction {
            kind: "chess_move".into(),
            data: action_data,
        };
        let reaction =
            (!self.game_rules.is_empty()).then(|| (turn.working.clone(), action.clone()));
        turn.apply_transaction(action, |transaction| -> Result<(), ChessError> {
            {
                let state = transaction.raw_state_mut();
                self.apply_move_unchecked(state, &movement)?;
                if let Some(piece_rule) = piece_rule {
                    piece_rule.apply_move_input(state, &movement, input)?;
                }
                self.update_halfmove_clock_for_move(state, actor_type, is_capture);
                if side == ChessSide::Black {
                    let next_fullmove = self.fullmove_number(state).saturating_add(1);
                    self.set_fullmove_number(state, next_fullmove);
                }
                state.set_active_player(side.opponent().player())?;
            }
            if let Some((before, action)) = reaction {
                self.game_rules.react(&before, &action, transaction)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(crate) fn apply_move_unchecked(
        &self,
        state: &mut GameState,
        movement: &PseudoMove,
    ) -> Result<(), ChessError> {
        let actor = state.entity(movement.actor)?;
        let actor_type = actor.entity_type;
        if actor.position != movement.from {
            return Err(ChessError::StaleMove(movement.actor));
        }

        match movement.kind {
            ChessMoveKind::Normal => {
                if let Some(captured) = movement.capture {
                    state.remove_entity(captured)?;
                }
                state.move_entity(movement.actor, movement.to)?;
            }
            ChessMoveKind::EnPassant { victim } => {
                state.remove_entity(victim)?;
                state.move_entity(movement.actor, movement.to)?;
            }
            ChessMoveKind::Castle { rook, rook_to } => {
                state.move_entity(movement.actor, movement.to)?;
                state.move_entity(rook, rook_to)?;
                state.edit_entity_state(rook, |kind, data| set_moved_metadata(kind, data, true))?;
            }
        }

        if (actor_type == KING || actor_type == ROOK) && !has_moved(state.entity(movement.actor)?) {
            state.edit_entity_state(movement.actor, |kind, data| {
                set_moved_metadata(kind, data, true)
            })?;
        }
        Ok(())
    }
}

impl Default for ChessRules {
    fn default() -> Self {
        Self::standard()
    }
}
