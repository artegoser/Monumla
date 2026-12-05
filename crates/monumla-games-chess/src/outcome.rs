use crate::{
    attack_masks::bit_at,
    game::KingSafety,
    piece::has_moved,
    pieces::pawn::{en_passant_moves_from_previous, en_passant_rank},
    ChessError, ChessMoveKind, ChessPieceContext, ChessRules, ChessSide, BISHOP, KING, KNIGHT,
    PAWN, ROOK,
};
use monumla_core::{
    EntityTypeId, GameOutcome, GameState, GameTimeline, History, OutcomeRule, PlayerId, Position,
    RuleContext, RuleError, StateValue, TurnMemo, TurnRecord,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

const HALF_MOVE_CLOCK: &str = "chess.halfmove_clock";
pub(crate) const FULL_MOVE_NUMBER: &str = "chess.fullmove_number";
const EXPLICIT_OUTCOME: &str = "chess.outcome";
const EXPLICIT_WINNER: &str = "chess.outcome_winner";
const EXPLICIT_LOSER: &str = "chess.outcome_loser";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChessDrawClaim {
    ThreefoldRepetition,
    FiftyMoveRule,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChessOutcome {
    Checkmate { winner: PlayerId, loser: PlayerId },
    Stalemate,
    Resignation { winner: PlayerId, loser: PlayerId },
    DrawAgreement,
    ThreefoldRepetition,
    FivefoldRepetition,
    FiftyMoveRule,
    SeventyFiveMoveRule,
    DeadPosition,
    RecordedWin { winner: PlayerId, loser: PlayerId },
    RecordedDraw,
}

#[derive(Clone)]
pub struct ChessOutcomeRule {
    rules: ChessRules,
}

impl ChessOutcomeRule {
    pub fn new(rules: ChessRules) -> Self {
        Self { rules }
    }
}

impl OutcomeRule for ChessOutcomeRule {
    fn evaluate(&self, context: RuleContext<'_>) -> Result<Option<GameOutcome>, RuleError> {
        let history = context.history().unwrap_or(History::empty());
        let status = self
            .rules
            .status(context.state(), history)
            .map_err(|error| RuleError::Rejected(error.to_string()))?;
        Ok(status.outcome.as_ref().map(ChessOutcome::as_game_outcome))
    }
}

impl ChessOutcome {
    pub fn as_game_outcome(&self) -> GameOutcome {
        match self {
            ChessOutcome::Checkmate { winner, loser } => GameOutcome::new("chess.checkmate")
                .with_winner(*winner)
                .with_loser(*loser),
            ChessOutcome::Stalemate => GameOutcome::new("chess.stalemate"),
            ChessOutcome::Resignation { winner, loser } => GameOutcome::new("chess.resignation")
                .with_winner(*winner)
                .with_loser(*loser),
            ChessOutcome::DrawAgreement => GameOutcome::new("chess.draw_agreement"),
            ChessOutcome::ThreefoldRepetition => GameOutcome::new("chess.threefold_repetition"),
            ChessOutcome::FivefoldRepetition => GameOutcome::new("chess.fivefold_repetition"),
            ChessOutcome::FiftyMoveRule => GameOutcome::new("chess.fifty_move_rule"),
            ChessOutcome::SeventyFiveMoveRule => GameOutcome::new("chess.seventy_five_move_rule"),
            ChessOutcome::DeadPosition => GameOutcome::new("chess.dead_position"),
            ChessOutcome::RecordedWin { winner, loser } => GameOutcome::new("chess.recorded_win")
                .with_winner(*winner)
                .with_loser(*loser),
            ChessOutcome::RecordedDraw => GameOutcome::new("chess.recorded_draw"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChessStatus {
    pub side_to_move: ChessSide,
    pub in_check: bool,
    pub outcome: Option<ChessOutcome>,
    pub repetition_count: usize,
    pub halfmove_clock: u16,
    pub can_agree_draw: bool,
    pub can_claim_threefold_repetition: bool,
    pub can_claim_fifty_move_rule: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct PositionPieceKey {
    position: Position,
    entity_type: EntityTypeId,
    owner: PlayerId,
}

#[derive(Clone, Debug, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PositionKey {
    pieces: Vec<PositionPieceKey>,
    side_to_move: PlayerId,
    castling_rights: u8,
    en_passant_targets: Vec<Position>,
}

impl PartialEq for PositionKey {
    fn eq(&self, other: &Self) -> bool {
        self.side_to_move == other.side_to_move
            && self.castling_rights == other.castling_rights
            && self.en_passant_targets == other.en_passant_targets
            && self.pieces == other.pieces
    }
}

#[derive(Default)]
pub(crate) struct PositionMemo {
    initial: TurnMemo<PositionKey>,
    recorded: TurnMemo<PositionKey>,
    status: Mutex<Option<CachedStatus>>,
}

struct CachedStatus {
    state: GameState,
    history: History,
    status: ChessStatus,
    safety: Option<KingSafety>,
}

impl ChessRules {
    pub fn side_to_move(&self, state: &GameState) -> Result<ChessSide, ChessError> {
        let [player] = state.turn.active_players.as_slice() else {
            return Err(ChessError::InvalidTurnState);
        };
        ChessSide::from_player(*player).ok_or(ChessError::UnknownSide(*player))
    }

    pub fn halfmove_clock(&self, state: &GameState) -> u16 {
        state
            .ruleset_state
            .get(HALF_MOVE_CLOCK)
            .and_then(StateValue::as_u64)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0)
    }

    pub fn set_halfmove_clock(&self, state: &mut GameState, value: u16) {
        state
            .ruleset_state_mut()
            .insert_static(HALF_MOVE_CLOCK, u64::from(value));
    }

    pub fn fullmove_number(&self, state: &GameState) -> u32 {
        state
            .ruleset_state
            .get(FULL_MOVE_NUMBER)
            .and_then(StateValue::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
            .unwrap_or(1)
    }

    pub fn set_fullmove_number(&self, state: &mut GameState, value: u32) {
        state
            .ruleset_state_mut()
            .insert_static(FULL_MOVE_NUMBER, u64::from(value.max(1)));
    }

    pub fn status(&self, state: &GameState, history: &History) -> Result<ChessStatus, ChessError> {
        self.status_with_safety(state, history, &mut None)
    }

    pub(crate) fn status_with_safety(
        &self,
        state: &GameState,
        history: &History,
        safety: &mut Option<KingSafety>,
    ) -> Result<ChessStatus, ChessError> {
        if !self.has_standard_pieces() || self.game_rule_count() != 0 {
            return self.calculate_status(state, history, safety);
        }
        if let Some(cached) = self.position_memo.status.lock().unwrap().as_ref() {
            if cached.state.shares_snapshot(state) && cached.history.shares_records(history) {
                *safety = cached.safety;
                return Ok(cached.status.clone());
            }
        }
        let status = self.calculate_status(state, history, safety)?;
        *self.position_memo.status.lock().unwrap() = Some(CachedStatus {
            state: state.clone(),
            history: history.clone(),
            status: status.clone(),
            safety: *safety,
        });
        Ok(status)
    }

    fn calculate_status(
        &self,
        state: &GameState,
        history: &History,
        safety: &mut Option<KingSafety>,
    ) -> Result<ChessStatus, ChessError> {
        let side = self.side_to_move(state)?;
        let assessment = self.king_safety(state, side)?;
        *safety = Some(assessment);
        let in_check = assessment.in_check;
        let halfmove_clock = self.halfmove_clock(state);
        let repetition_count = self.repetition_count(state, history)?;

        if let Some(outcome) = self.explicit_outcome(state)? {
            return Ok(ChessStatus {
                side_to_move: side,
                in_check,
                outcome: Some(outcome),
                repetition_count,
                halfmove_clock,
                can_agree_draw: false,
                can_claim_threefold_repetition: false,
                can_claim_fifty_move_rule: false,
            });
        }

        let legal = self.has_legal_move(state, Some(history), side, safety)?;
        let outcome = if !legal {
            if in_check {
                Some(ChessOutcome::Checkmate {
                    winner: side.opponent().player(),
                    loser: side.player(),
                })
            } else {
                Some(ChessOutcome::Stalemate)
            }
        } else if self.is_dead_position(state) {
            Some(ChessOutcome::DeadPosition)
        } else if repetition_count >= 5 {
            Some(ChessOutcome::FivefoldRepetition)
        } else if halfmove_clock >= 150 {
            Some(ChessOutcome::SeventyFiveMoveRule)
        } else {
            None
        };

        Ok(ChessStatus {
            side_to_move: side,
            in_check,
            can_agree_draw: outcome.is_none() && self.fullmove_number(state) > 1,
            can_claim_threefold_repetition: outcome.is_none() && repetition_count >= 3,
            can_claim_fifty_move_rule: outcome.is_none() && halfmove_clock >= 100,
            outcome,
            repetition_count,
            halfmove_clock,
        })
    }

    pub fn resign(
        &self,
        state: &mut GameState,
        history: &History,
        player: PlayerId,
    ) -> Result<ChessOutcome, ChessError> {
        self.ensure_ongoing(state, history)?;
        let side = ChessSide::from_player(player).ok_or(ChessError::UnknownSide(player))?;
        let outcome = ChessOutcome::Resignation {
            winner: side.opponent().player(),
            loser: player,
        };
        self.write_explicit_outcome(state, &outcome);
        Ok(outcome)
    }

    pub fn agree_draw(
        &self,
        state: &mut GameState,
        history: &History,
    ) -> Result<ChessOutcome, ChessError> {
        self.ensure_ongoing(state, history)?;
        if self.fullmove_number(state) <= 1 {
            return Err(ChessError::DrawAgreementUnavailable);
        }
        let outcome = ChessOutcome::DrawAgreement;
        self.write_explicit_outcome(state, &outcome);
        Ok(outcome)
    }

    pub fn claim_draw(
        &self,
        state: &mut GameState,
        history: &History,
        claim: ChessDrawClaim,
    ) -> Result<ChessOutcome, ChessError> {
        let status = self.status(state, history)?;
        let outcome = match claim {
            ChessDrawClaim::ThreefoldRepetition if status.can_claim_threefold_repetition => {
                ChessOutcome::ThreefoldRepetition
            }
            ChessDrawClaim::FiftyMoveRule if status.can_claim_fifty_move_rule => {
                ChessOutcome::FiftyMoveRule
            }
            _ => return Err(ChessError::InvalidDrawClaim),
        };
        self.write_explicit_outcome(state, &outcome);
        Ok(outcome)
    }

    /// Returns legal moves that make a FIDE draw claim valid before the move is played.
    ///
    /// Article 9.2.1 allows a threefold claim when the indicated next move would
    /// create the third occurrence. Article 9.3.1 does the same for the fifty-move
    /// rule. The projected move is never committed to the authoritative state.
    pub fn claimable_draw_moves(
        &self,
        state: &GameState,
        history: &History,
        claim: ChessDrawClaim,
    ) -> Result<Vec<(crate::PseudoMove, Option<EntityTypeId>)>, ChessError> {
        if self.status(state, history)?.outcome.is_some() {
            return Ok(Vec::new());
        }
        let side = self.side_to_move(state)?;
        let repetition_targets = if claim == ChessDrawClaim::ThreefoldRepetition {
            self.repetition_move_targets(state, history, side.opponent())
        } else {
            None
        };
        let mut claimable = Vec::new();
        for movement in self.legal_moves_for_side_with_history(state, Some(history), side)? {
            if let Some((occupied, targets)) = &repetition_targets {
                if movement.kind == ChessMoveKind::Normal
                    && movement.capture.is_none()
                    && !targets
                        .contains(&((occupied & !bit_at(movement.from)) | bit_at(movement.to)))
                    && state.entity(movement.actor)?.entity_type != PAWN
                {
                    continue;
                }
            }
            let choices = self.move_choices(
                state,
                Some(history),
                movement,
                &monumla_core::StateMap::new(),
            )?;
            if choices.is_empty() {
                if self.projected_move_satisfies_claim(state, history, claim, movement, None)? {
                    claimable.push((movement, None));
                }
                continue;
            }
            for choice in choices {
                let promotion = choice
                    .data
                    .get("entity_type")
                    .and_then(StateValue::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .map(EntityTypeId::new);
                if self
                    .projected_move_satisfies_claim(state, history, claim, movement, promotion)?
                {
                    claimable.push((movement, promotion));
                }
            }
        }
        Ok(claimable)
    }

    /// Two earlier positions must agree with the resulting occupancy before
    /// an ordinary quiet move can claim a third occurrence. Full keys still
    /// decide every claim that survives this check.
    fn repetition_move_targets(
        &self,
        state: &GameState,
        history: &History,
        next_side: ChessSide,
    ) -> Option<(u64, HashSet<u64>)> {
        if !self.has_standard_pieces()
            || self.game_rule_count() != 0
            || history
                .previous_turn()
                .is_some_and(|last| last.after != *state)
        {
            return None;
        }
        let occupied = repetition_occupancy(state)?;
        self.king(state, next_side).ok()?;
        let initial = history.first_turn().map(|turn| &turn.before);
        let recorded = history
            .turns_newest_first()
            .filter(|turn| turn_records_chess_move(turn))
            .map(|turn| &turn.after);
        let mut seen = HashSet::new();
        let mut repeated = HashSet::new();
        for earlier in initial.into_iter().chain(recorded) {
            if self.side_to_move(earlier).ok()? != next_side {
                continue;
            }
            let mask = repetition_occupancy(earlier)?;
            if !seen.insert(mask) {
                repeated.insert(mask);
            }
        }
        Some((occupied, repeated))
    }

    pub fn claim_draw_after_move(
        &self,
        state: &mut GameState,
        history: &History,
        claim: ChessDrawClaim,
        movement: crate::PseudoMove,
        promotion: Option<EntityTypeId>,
    ) -> Result<ChessOutcome, ChessError> {
        self.ensure_ongoing(state, history)?;
        if !self.projected_move_satisfies_claim(state, history, claim, movement, promotion)? {
            return Err(ChessError::InvalidDrawClaim);
        }
        let outcome = match claim {
            ChessDrawClaim::ThreefoldRepetition => ChessOutcome::ThreefoldRepetition,
            ChessDrawClaim::FiftyMoveRule => ChessOutcome::FiftyMoveRule,
        };
        self.write_explicit_outcome(state, &outcome);
        Ok(outcome)
    }

    pub(crate) fn record_result(
        &self,
        state: &mut GameState,
        winner: Option<PlayerId>,
    ) -> Result<ChessOutcome, ChessError> {
        let outcome = if let Some(winner) = winner {
            let side = ChessSide::from_player(winner).ok_or(ChessError::UnknownSide(winner))?;
            ChessOutcome::RecordedWin {
                winner,
                loser: side.opponent().player(),
            }
        } else {
            ChessOutcome::RecordedDraw
        };
        self.write_explicit_outcome(state, &outcome);
        Ok(outcome)
    }

    fn ensure_ongoing(&self, state: &GameState, history: &History) -> Result<(), ChessError> {
        if self.status(state, history)?.outcome.is_some() {
            return Err(ChessError::GameFinished);
        }
        Ok(())
    }

    fn projected_move_satisfies_claim(
        &self,
        state: &GameState,
        history: &History,
        claim: ChessDrawClaim,
        movement: crate::PseudoMove,
        promotion: Option<EntityTypeId>,
    ) -> Result<bool, ChessError> {
        let (projected, projected_history) =
            self.simulate_notated_turn(state, history, movement, promotion)?;
        Ok(match claim {
            ChessDrawClaim::ThreefoldRepetition => {
                self.repetition_count(&projected, &projected_history)? >= 3
            }
            ChessDrawClaim::FiftyMoveRule => self.halfmove_clock(&projected) >= 100,
        })
    }

    pub fn position_key(
        &self,
        state: &GameState,
        history: &History,
    ) -> Result<PositionKey, ChessError> {
        self.position_key_after(state, previous_chess_move(history))
    }

    /// Provides a position identity immediately after a capture that establishes
    /// a new minimum piece count. Future standard play can only remove pieces,
    /// so all earlier positions are unreachable and cannot affect repetition.
    pub fn capture_search_identity(&self, timeline: &GameTimeline) -> Option<u128> {
        if !self.has_standard_pieces() || self.game_rule_count() != 0 {
            return None;
        }
        let state = timeline.current();
        let count = state.entities.len();
        let mut records = timeline.history().turns_newest_first();
        let latest = records.next()?;
        if latest.before.entities.len() <= count
            || !state.shares_snapshot(&latest.after)
            || !turn_records_chess_move(latest)
            || records.any(|turn| {
                turn.before.entities.len() <= count || turn.after.entities.len() <= count
            })
        {
            return None;
        }
        let side = self.side_to_move(state).ok()?;
        let en_passant = self
            .effective_en_passant_targets(state, Some(latest), side)
            .ok()?;
        Some(monumla_core::fingerprint(&(
            "chess.minimum_piece_count",
            state.semantic_digest(),
            &en_passant,
        )))
    }

    pub fn repetition_count(
        &self,
        state: &GameState,
        history: &History,
    ) -> Result<usize, ChessError> {
        if history.is_empty() {
            self.side_to_move(state)?;
            return Ok(1);
        }
        let mut records = history
            .turns_newest_first()
            .filter(|turn| turn_records_chess_move(turn));
        let last = records.next();
        let recorded = last.filter(|record| state.shares_snapshot(&record.after));
        let side = self.side_to_move(state)?;
        let occupied = repetition_occupancy(state);
        let mut target = match recorded {
            // With en passant ruled out the canonical key cannot encounter a
            // rules error. Delay computing it until a position could match.
            Some(record)
                if occupied
                    .is_some_and(|mask| !can_have_recorded_en_passant(mask, record, side)) =>
            {
                None
            }
            Some(record) => Some(self.recorded_key(record)?),
            None => Some(Arc::new(
                self.position_key_after(state, last.map(AsRef::as_ref))?,
            )),
        };
        let mut matches_target = |candidate: Arc<PositionKey>| -> Result<bool, ChessError> {
            if candidate.side_to_move != side.player() {
                return Ok(false);
            }
            if target.is_none() {
                target = Some(self.recorded_key(recorded.expect("target was deferred"))?);
            }
            Ok(target.as_deref() == Some(candidate.as_ref()))
        };

        let first_matches = if let Some(first) = history.first_turn() {
            if occupied
                .zip(repetition_occupancy(&first.before))
                .is_some_and(|(a, b)| a != b)
            {
                self.side_to_move(&first.before)?;
                false
            } else {
                matches_target(self.initial_key(first)?)?
            }
        } else {
            false
        };
        let mut count = usize::from(first_matches);
        if let Some(last) = last {
            if recorded.is_none() {
                self.recorded_key(last)?;
            }
            // Count either the matching last move or the unrecorded current board.
            count += 1;
        } else if !first_matches {
            // Terminal metadata turns alone do not repeat the initial board.
            count += 1;
        }
        for turn in records {
            if let Some((a, b)) = occupied.zip(repetition_occupancy(&turn.after)) {
                let old_side = self.side_to_move(&turn.after)?;
                if a != b || old_side != side {
                    // Key construction can report an error when en passant
                    // might require validating a candidate move.
                    if can_have_recorded_en_passant(b, turn, old_side) {
                        self.recorded_key(turn)?;
                    }
                    continue;
                }
            }
            if matches_target(self.recorded_key(turn)?)? {
                count += 1;
            }
        }
        Ok(count)
    }

    /// A prospective third occurrence must target a position already seen twice.
    /// This avoids simulating every intended move in ordinary non-repeating play.
    pub(crate) fn has_repetition_claim_target(
        &self,
        state: &GameState,
        history: &History,
    ) -> Result<bool, ChessError> {
        if history.len() < 7 {
            return Ok(false);
        }
        let side = self.side_to_move(state)?.opponent().player();
        let mut seen = std::collections::BTreeSet::new();
        if let Some(first) = history.first_turn() {
            let key = self.initial_key(first)?;
            if key.side_to_move == side {
                seen.insert(key);
            }
        }
        for turn in history
            .turns_newest_first()
            .filter(|t| turn_records_chess_move(t))
        {
            if self.side_to_move(&turn.after)?.player() != side {
                continue;
            }
            if !seen.insert(self.recorded_key(turn)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn initial_key(&self, turn: &Arc<TurnRecord>) -> Result<Arc<PositionKey>, ChessError> {
        self.position_memo
            .initial
            .get_or_compute(turn, |turn| self.position_key_after(&turn.before, None))
    }

    fn recorded_key(&self, turn: &Arc<TurnRecord>) -> Result<Arc<PositionKey>, ChessError> {
        self.position_memo.recorded.get_or_compute(turn, |turn| {
            self.position_key_after(&turn.after, Some(turn))
        })
    }

    /// Sound hot-path recognition of standard material-dead positions.
    ///
    /// This deliberately returns `false` for exotic blocked-material positions that
    /// would require arbitrary legal-reachability search to prove FIDE deadness.
    /// False negatives are preferable here to declaring a playable position drawn.
    pub fn is_dead_position(&self, state: &GameState) -> bool {
        let mut non_kings = state
            .entities
            .values()
            .filter(|entity| entity.entity_type != KING);
        let Some(first) = non_kings.next() else {
            return true;
        };
        match first.entity_type {
            KNIGHT => non_kings.next().is_none(),
            BISHOP => {
                let color = square_color(first.position);
                non_kings.all(|bishop| {
                    bishop.entity_type == BISHOP && square_color(bishop.position) == color
                })
            }
            _ => false,
        }
    }

    pub(crate) fn update_halfmove_clock_for_move(
        &self,
        state: &mut GameState,
        actor_type: EntityTypeId,
        is_capture: bool,
    ) {
        let next = if actor_type == PAWN || is_capture {
            0
        } else {
            self.halfmove_clock(state).saturating_add(1)
        };
        self.set_halfmove_clock(state, next);
    }

    fn position_key_after(
        &self,
        state: &GameState,
        previous_turn: Option<&TurnRecord>,
    ) -> Result<PositionKey, ChessError> {
        let side = self.side_to_move(state)?;
        let mut pieces = state
            .entities
            .values()
            .map(|entity| PositionPieceKey {
                position: entity.position,
                entity_type: entity.entity_type,
                owner: entity.owner,
            })
            .collect::<Vec<_>>();
        pieces.sort();

        Ok(PositionKey {
            pieces,
            side_to_move: side.player(),
            castling_rights: self.effective_castling_rights(state),
            en_passant_targets: self.effective_en_passant_targets(state, previous_turn, side)?,
        })
    }

    pub(crate) fn effective_castling_rights(&self, state: &GameState) -> u8 {
        let mut rights = 0_u8;
        for (side, king_side_bit, queen_side_bit) in [
            (ChessSide::White, 0b0001, 0b0010),
            (ChessSide::Black, 0b0100, 0b1000),
        ] {
            let rank = side.home_rank();
            let Some(king) = state.entity_at(Position::new(4, rank)).ok().flatten() else {
                continue;
            };
            if king.entity_type != KING || king.owner != side.player() || has_moved(king) {
                continue;
            }
            for (rook_x, bit) in [(7_u16, king_side_bit), (0_u16, queen_side_bit)] {
                let Some(rook) = state.entity_at(Position::new(rook_x, rank)).ok().flatten() else {
                    continue;
                };
                if rook.entity_type == ROOK && rook.owner == side.player() && !has_moved(rook) {
                    rights |= bit;
                }
            }
        }
        rights
    }

    fn effective_en_passant_targets(
        &self,
        state: &GameState,
        previous_turn: Option<&TurnRecord>,
        side: ChessSide,
    ) -> Result<Vec<Position>, ChessError> {
        let Some(previous_turn) = previous_turn else {
            return Ok(Vec::new());
        };
        if repetition_occupancy(state)
            .is_some_and(|occupied| !can_have_recorded_en_passant(occupied, previous_turn, side))
        {
            return Ok(Vec::new());
        }
        let mut targets = Vec::new();
        let rank = en_passant_rank(side);
        for pawn in state.entities.values().filter(|entity| {
            entity.position.y == rank && entity.owner == side.player() && entity.entity_type == PAWN
        }) {
            let context = ChessPieceContext::for_entity(state, None, pawn);
            for movement in en_passant_moves_from_previous(context, previous_turn)? {
                let mut candidate = state.clone();
                self.apply_move_unchecked(&mut candidate, &movement)?;
                if !self.in_check(&candidate, side)? {
                    targets.push(movement.to);
                }
            }
        }
        targets.sort();
        targets.dedup();
        Ok(targets)
    }

    fn write_explicit_outcome(&self, state: &mut GameState, outcome: &ChessOutcome) {
        state.ruleset_state.remove(EXPLICIT_WINNER);
        state.ruleset_state.remove(EXPLICIT_LOSER);
        match outcome {
            ChessOutcome::Resignation { winner, loser } => {
                state.ruleset_state.insert(EXPLICIT_OUTCOME, "resignation");
                state
                    .ruleset_state
                    .insert(EXPLICIT_WINNER, u64::from(winner.get()));
                state
                    .ruleset_state
                    .insert(EXPLICIT_LOSER, u64::from(loser.get()));
            }
            ChessOutcome::DrawAgreement => {
                state
                    .ruleset_state
                    .insert(EXPLICIT_OUTCOME, "draw_agreement");
            }
            ChessOutcome::ThreefoldRepetition => {
                state
                    .ruleset_state
                    .insert(EXPLICIT_OUTCOME, "threefold_repetition");
            }
            ChessOutcome::FiftyMoveRule => {
                state
                    .ruleset_state
                    .insert(EXPLICIT_OUTCOME, "fifty_move_rule");
            }
            ChessOutcome::RecordedWin { winner, loser } => {
                state.ruleset_state.insert(EXPLICIT_OUTCOME, "recorded_win");
                state
                    .ruleset_state
                    .insert(EXPLICIT_WINNER, u64::from(winner.get()));
                state
                    .ruleset_state
                    .insert(EXPLICIT_LOSER, u64::from(loser.get()));
            }
            ChessOutcome::RecordedDraw => {
                state
                    .ruleset_state
                    .insert(EXPLICIT_OUTCOME, "recorded_draw");
            }
            _ => {}
        }
    }

    pub(crate) fn explicit_outcome(
        &self,
        state: &GameState,
    ) -> Result<Option<ChessOutcome>, ChessError> {
        let Some(kind) = state
            .ruleset_state
            .get(EXPLICIT_OUTCOME)
            .and_then(StateValue::as_str)
        else {
            return Ok(None);
        };
        let outcome = match kind {
            "resignation" => {
                let winner = state
                    .ruleset_state
                    .get(EXPLICIT_WINNER)
                    .and_then(StateValue::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .map(PlayerId::new)
                    .ok_or(ChessError::InvalidOutcomeState)?;
                let loser = state
                    .ruleset_state
                    .get(EXPLICIT_LOSER)
                    .and_then(StateValue::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .map(PlayerId::new)
                    .ok_or(ChessError::InvalidOutcomeState)?;
                ChessOutcome::Resignation { winner, loser }
            }
            "draw_agreement" => ChessOutcome::DrawAgreement,
            "threefold_repetition" => ChessOutcome::ThreefoldRepetition,
            "fifty_move_rule" => ChessOutcome::FiftyMoveRule,
            "recorded_win" => {
                let winner = state
                    .ruleset_state
                    .get(EXPLICIT_WINNER)
                    .and_then(StateValue::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .map(PlayerId::new)
                    .ok_or(ChessError::InvalidOutcomeState)?;
                let loser = state
                    .ruleset_state
                    .get(EXPLICIT_LOSER)
                    .and_then(StateValue::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .map(PlayerId::new)
                    .ok_or(ChessError::InvalidOutcomeState)?;
                ChessOutcome::RecordedWin { winner, loser }
            }
            "recorded_draw" => ChessOutcome::RecordedDraw,
            _ => return Err(ChessError::InvalidOutcomeState),
        };
        Ok(Some(outcome))
    }
}

fn turn_records_chess_move(turn: &TurnRecord) -> bool {
    turn.steps
        .iter()
        .any(|step| step.action.kind == "chess_move")
}

fn repetition_occupancy(state: &GameState) -> Option<u64> {
    if state.board.width() == 8 && state.board.height() == 8 {
        state.canonical_occupancy_mask()
    } else {
        None
    }
}

fn can_have_recorded_en_passant(occupied: u64, previous: &TurnRecord, side: ChessSide) -> bool {
    let rank = (occupied >> (8 * en_passant_rank(side))) as u8;
    let adjacent = rank & ((rank << 1) | (rank >> 1));
    adjacent != 0
        && repetition_occupancy(&previous.before).map_or(true, |before| {
            let starts = (before >> (8 * side.opponent().pawn_start_rank())) as u8;
            adjacent & starts != 0
        })
}

fn previous_chess_move(history: &History) -> Option<&TurnRecord> {
    previous_chess_record(history).map(AsRef::as_ref)
}

fn previous_chess_record(history: &History) -> Option<&Arc<TurnRecord>> {
    history
        .turns_newest_first()
        .find(|turn| turn_records_chess_move(turn))
}

fn square_color(position: Position) -> bool {
    (position.x + position.y) % 2 == 0
}

#[cfg(test)]
mod search_identity_tests {
    use super::*;
    use monumla_core::{EntityId, EntityState, RecordedAction};

    #[test]
    fn intended_repetition_results_match_full_move_projection() {
        let rules = ChessRules::standard();
        for pgn in [
            "1. Nf3 Nf6 2. Ng1 Ng8 3. Nf3 Nf6 4. Ng1 *",
            "1. Nf3 Nf6 2. Ng1 Ng8 3. Nc3 Nc6 *",
            "[SetUp \"1\"]\n[FEN \"r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1\"]\n\n1. Ra2 Ra7 2. Ra1 Ra8 3. Ra2 Ra7 4. Ra1 *",
        ] {
            let timeline = rules.from_pgn(pgn).unwrap().timeline;
            let state = timeline.current();
            let history = timeline.history();
            let side = rules.side_to_move(state).unwrap();
            let claim = ChessDrawClaim::ThreefoldRepetition;
            assert!(rules.repetition_move_targets(state, history, side.opponent()).is_some());
            let expected: Vec<_> = rules
                .legal_moves_for_side_with_history(state, Some(history), side)
                .unwrap()
                .into_iter()
                .filter(|&movement| rules.projected_move_satisfies_claim(state, history, claim, movement, None).unwrap())
                .map(|movement| (movement, None))
                .collect();
            assert_eq!(rules.claimable_draw_moves(state, history, claim).unwrap(), expected, "{pgn}");
        }
    }

    #[test]
    fn repetition_filter_preserves_history_mismatch_errors() {
        let rules = ChessRules::standard();
        let timeline = rules.from_pgn("1. Nf3 Nf6 *").unwrap().timeline;
        let mut state = timeline.current().clone();
        rules.set_halfmove_clock(&mut state, 7);
        assert_eq!(
            rules.claimable_draw_moves(
                &state,
                timeline.history(),
                ChessDrawClaim::ThreefoldRepetition
            ),
            Err(monumla_core::CoreError::TurnStateMismatch.into()),
        );
    }

    #[test]
    fn repetition_with_the_same_occupied_squares_still_checks_en_passant() {
        let rules = ChessRules::standard();
        let load = |moves: &str| {
            let pgn =
                format!("[SetUp \"1\"]\n[FEN \"4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1\"]\n\n{moves} *");
            rules.from_pgn(&pgn).unwrap().timeline
        };
        let double = load("1... d5");
        let returned = load("1... d5 2. Kf2 Kf7 3. Ke1 Ke8");
        let repeated = load("1... d5 2. Kf2 Kf7 3. Ke1 Ke8 4. Kf2 Kf7 5. Ke1 Ke8");
        assert_eq!(
            repetition_occupancy(double.current()),
            repetition_occupancy(returned.current())
        );
        let key = rules
            .position_key(double.current(), double.history())
            .unwrap();
        assert_eq!(key.en_passant_targets, vec![Position::new(3, 5)]);
        assert_eq!(
            rules
                .repetition_count(returned.current(), returned.history())
                .unwrap(),
            1
        );
        assert_eq!(
            rules
                .repetition_count(repeated.current(), repeated.history())
                .unwrap(),
            2
        );
    }

    #[test]
    fn differing_occupancy_still_validates_possible_en_passant_in_history() {
        let rules = ChessRules::standard();
        let white = ChessSide::White.player();
        let black = ChessSide::Black.player();
        let white_pawn = EntityId::new(1);
        let black_pawn = EntityId::new(2);
        let mut state = crate::empty_chess_state().unwrap();
        for entity in [
            EntityState::new(white_pawn, PAWN, white, Position::new(4, 4)),
            EntityState::new(black_pawn, PAWN, black, Position::new(3, 6)),
            EntityState::new(EntityId::new(3), KING, black, Position::new(4, 7)),
        ] {
            state.add_entity(entity).unwrap();
        }
        state.set_active_player(black).unwrap();
        let mut timeline = GameTimeline::new(state).unwrap();
        let mut turn = timeline.begin_turn(black).unwrap();
        let mut action = RecordedAction::new("chess_move");
        action.data.insert_static("actor", black_pawn.get());
        turn.apply_step(action, |state| {
            state.move_entity(black_pawn, Position::new(3, 4))?;
            state.set_active_player(white)
        })
        .unwrap();
        timeline.commit_turn(turn).unwrap();

        let mut turn = timeline.begin_turn(white).unwrap();
        turn.apply_step(RecordedAction::new("chess_move"), |state| {
            state.move_entity(white_pawn, Position::new(4, 5))?;
            state.add_entity(EntityState::new(
                EntityId::new(4),
                KING,
                white,
                Position::new(4, 0),
            ))?;
            state.set_active_player(black)
        })
        .unwrap();
        timeline.commit_turn(turn).unwrap();
        assert!(matches!(
            rules.repetition_count(timeline.current(), timeline.history()),
            Err(ChessError::MissingKing(player)) if player == white
        ));
    }

    #[test]
    fn a_new_minimum_piece_count_makes_earlier_repetitions_unreachable() {
        let rules = ChessRules::standard();
        let load = |moves: &str| {
            let pgn = format!(
                "[SetUp \"1\"]\n[FEN \"1n2k1n1/p7/8/8/8/8/8/RN2K1N1 w - - 0 1\"]\n\n{moves} *"
            );
            rules.from_pgn(&pgn).unwrap().timeline
        };
        let first = "1. Nf3 Nf6 2. Nc3 Nc6";
        let second = "1. Nc3 Nc6 2. Nf3 Nf6";
        assert!(rules.capture_search_identity(&load(first)).is_none());
        assert!(rules.capture_search_identity(&load(second)).is_none());
        let a = load(&format!("{first} 3. Rxa7"));
        let b = load(&format!("{second} 3. Rxa7"));
        assert_eq!(a.current(), b.current());
        assert_ne!(a.semantic_digest(), b.semantic_digest());
        let key = rules.capture_search_identity(&a).unwrap();
        assert_eq!(rules.capture_search_identity(&b), Some(key));
    }
}
