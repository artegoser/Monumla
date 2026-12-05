use crate::{pieces, ChessError, ChessSide, BISHOP, KING, KNIGHT, PAWN, QUEEN, ROOK};
use monumla_core::{ChoiceSummary, EntityState, EntityTypeId, GameState, Grid64, Position, Ray64};

const GRID: Grid64 = match Grid64::new(8, 8) {
    Some(grid) => grid,
    None => panic!("invalid chess grid"),
};
const KNIGHT_ATTACKERS: [u64; 64] = GRID.leaper_masks(&pieces::knight::OFFSETS);
const KING_ATTACKERS: [u64; 64] = GRID.leaper_masks(&pieces::king::OFFSETS);
const WHITE_PAWN_ATTACKERS: [u64; 64] = pawn_attackers(ChessSide::White);
const BLACK_PAWN_ATTACKERS: [u64; 64] = pawn_attackers(ChessSide::Black);
static ORTHOGONAL: [Ray64; 4] = GRID.rays(&pieces::rook::DIRECTIONS);
static DIAGONAL: [Ray64; 4] = GRID.rays(&pieces::bishop::DIRECTIONS);

const fn pawn_attackers(side: ChessSide) -> [u64; 64] {
    let dy = -side.forward();
    GRID.leaper_masks(&[(-1, dy), (1, dy)])
}

#[derive(Clone, Copy)]
pub(crate) struct AttackMasks {
    occupied: u64,
    pieces: [u64; 12],
    sides: [u64; 2],
}

impl AttackMasks {
    pub(crate) fn from_state(state: &GameState) -> Option<Self> {
        let (occupied, pieces) = GRID.occupancy(state, |entity| {
            let side = ChessSide::from_player(entity.owner)?;
            let slot = (entity.entity_type.get() as usize).checked_sub(1)?;
            (slot < 6).then_some(side_offset(side) + slot)
        })?;
        let side_mask = |start: usize| {
            pieces[start..start + 6]
                .iter()
                .copied()
                .fold(0, |all, mask| all | mask)
        };
        Some(Self {
            occupied,
            pieces,
            sides: [side_mask(0), side_mask(6)],
        })
    }

    pub(crate) fn attacked(&self, by: ChessSide, target: Position) -> bool {
        self.attacked_on(by, target, self.occupied, 0)
    }

    pub(crate) fn king_square(&self, side: ChessSide) -> Result<Position, ChessError> {
        let kings = self.piece(side, KING);
        if kings == 0 {
            return Err(ChessError::MissingKing(side.player()));
        }
        if !kings.is_power_of_two() {
            return Err(ChessError::MultipleKings(side.player()));
        }
        let index = kings.trailing_zeros() as u16;
        Ok(Position::new(index % 8, index / 8))
    }

    pub(crate) fn has_king_step(&self, side: ChessSide, from: Position, quiet_only: bool) -> bool {
        let blocked = if quiet_only {
            self.occupied
        } else {
            self.sides[side_index(side)] | self.piece(side.opponent(), KING)
        };
        let mut targets = KING_ATTACKERS[square_index(from)] & !blocked;
        while targets != 0 {
            let index = targets.trailing_zeros() as u16;
            let to = Position::new(index % 8, index / 8);
            let captured = (self.occupied & bit_at(to) != 0).then_some(to);
            if !self.attacked_after_move(side.opponent(), to, from, to, captured) {
                return true;
            }
            targets &= targets - 1;
        }
        false
    }

    #[inline]
    fn piece(&self, side: ChessSide, kind: EntityTypeId) -> u64 {
        self.pieces[side_offset(side) + kind.get() as usize - 1]
    }

    pub(crate) fn pinned(&self, side: ChessSide, king: Position) -> u64 {
        let square = square_index(king);
        let allied = self.sides[side_index(side)];
        let enemy = side.opponent();
        let queens = self.piece(enemy, QUEEN);
        let along = |rays: &[Ray64; 4], sliders: u64| -> u64 {
            if sliders == 0 {
                return 0;
            }
            rays.iter().fold(0, |pinned, ray| {
                let blocker = ray.nearest(square, self.occupied) & allied;
                if blocker != 0 && ray.nearest(square, self.occupied & !blocker) & sliders != 0 {
                    pinned | blocker
                } else {
                    pinned
                }
            })
        };
        along(&ORTHOGONAL, queens | self.piece(enemy, ROOK))
            | along(&DIAGONAL, queens | self.piece(enemy, BISHOP))
    }

    /// Summarizes an unpinned piece when ordinary moves cannot expose check.
    pub(crate) fn move_summary(
        &self,
        side: ChessSide,
        entity: &EntityState,
    ) -> Option<ChoiceSummary> {
        let square = square_index(entity.position);
        let allied = self.sides[side_index(side)];
        let visible = |rays: &[Ray64; 4]| {
            rays.iter().fold(0, |targets, ray| {
                targets | ray.reachable(square, self.occupied)
            })
        };
        let targets = match entity.entity_type {
            PAWN if entity.position.y != pieces::pawn::en_passant_rank(side) => {
                self.pawn_targets(side, square, entity.position.y, allied)
            }
            KNIGHT => KNIGHT_ATTACKERS[square],
            BISHOP => visible(&DIAGONAL),
            ROOK => visible(&ORTHOGONAL),
            QUEEN => visible(&ORTHOGONAL) | visible(&DIAGONAL),
            _ => return None,
        };
        let targets = targets & !(allied | self.piece(side.opponent(), KING));
        let promotion = if entity.entity_type == PAWN {
            0xff_u64 << (8 * side.opponent().home_rank())
        } else {
            0
        };
        let tactical = self.occupied | promotion;
        let moves = targets.count_ones() as usize;
        Some(ChoiceSummary {
            count: moves + usize::from(moves != 0),
            quiet_move: targets & !tactical != 0,
            tactical: targets & tactical != 0,
        })
    }

    fn pawn_targets(&self, side: ChessSide, square: usize, rank: u16, allied: u64) -> u64 {
        let shift = |cells: u64| match side {
            ChessSide::White => cells << 8,
            ChessSide::Black => cells >> 8,
        };
        let one = shift(1 << square) & !self.occupied;
        let two = if rank == side.pawn_start_rank() {
            shift(one) & !self.occupied
        } else {
            0
        };
        let diagonals = match side {
            ChessSide::White => BLACK_PAWN_ATTACKERS[square],
            ChessSide::Black => WHITE_PAWN_ATTACKERS[square],
        };
        one | two | (diagonals & self.occupied & !allied)
    }

    pub(crate) fn attacked_after_move(
        &self,
        by: ChessSide,
        target: Position,
        from: Position,
        to: Position,
        captured: Option<Position>,
    ) -> bool {
        let removed = captured.map_or(0, bit_at);
        let occupied = (self.occupied & !(bit_at(from) | removed)) | bit_at(to);
        self.attacked_on(by, target, occupied, removed)
    }

    fn attacked_on(&self, by: ChessSide, target: Position, occupied: u64, removed: u64) -> bool {
        let square = square_index(target);
        let piece = |kind: EntityTypeId| self.piece(by, kind) & !removed;
        let pawn_origins = match by {
            ChessSide::White => WHITE_PAWN_ATTACKERS[square],
            ChessSide::Black => BLACK_PAWN_ATTACKERS[square],
        };
        if pawn_origins & piece(PAWN) != 0
            || KNIGHT_ATTACKERS[square] & piece(KNIGHT) != 0
            || KING_ATTACKERS[square] & piece(KING) != 0
        {
            return true;
        }
        let queens = piece(QUEEN);
        let sliders = |rays: &[Ray64; 4], candidates: u64| {
            candidates != 0
                && rays
                    .iter()
                    .any(|ray| ray.nearest(square, occupied) & candidates != 0)
        };
        sliders(&ORTHOGONAL, queens | piece(ROOK)) || sliders(&DIAGONAL, queens | piece(BISHOP))
    }
}

const fn side_offset(side: ChessSide) -> usize {
    side_index(side) * 6
}

const fn side_index(side: ChessSide) -> usize {
    match side {
        ChessSide::White => 0,
        ChessSide::Black => 1,
    }
}

fn square_index(position: Position) -> usize {
    GRID.index(position).expect("position from an 8 by 8 board")
}

pub(crate) fn bit_at(position: Position) -> u64 {
    1 << square_index(position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{interaction::is_tactical, ChessInteractionRules, ChessMoveKind, ChessRules};
    use monumla_core::{ChoiceKind, EntityId, InteractionRules, StateMap};

    #[test]
    fn king_square_requires_exactly_one_king_for_the_side() {
        let mut state = crate::empty_chess_state().unwrap();
        let side = ChessSide::White;
        let square = Position::new(4, 0);
        let find = |state: &GameState| AttackMasks::from_state(state).unwrap().king_square(side);
        assert_eq!(find(&state), Err(ChessError::MissingKing(side.player())));
        state
            .add_entity(EntityState::new(
                EntityId::new(1),
                KING,
                side.player(),
                square,
            ))
            .unwrap();
        assert_eq!(find(&state), Ok(square));
        state
            .add_entity(EntityState::new(
                EntityId::new(2),
                KING,
                side.player(),
                Position::new(4, 1),
            ))
            .unwrap();
        assert_eq!(find(&state), Err(ChessError::MultipleKings(side.player())));
    }

    #[test]
    fn masked_king_step_witness_agrees_with_ordinary_steps() {
        let rules = ChessRules::standard();
        for fen in [
            crate::STANDARD_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "4k3/P7/8/8/8/8/4r3/4K3 w - - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 11",
            "k7/2Q5/2K5/8/8/8/8/8 b - - 0 1",
        ] {
            let game = rules.from_fen(fen).unwrap();
            let state = game.timeline.current();
            let side = rules.side_to_move(state).unwrap();
            let king = rules.king(state, side).unwrap();
            let from = state.entity(king).unwrap().position;
            let ordinary = rules
                .legal_moves_with_history(state, Some(game.timeline.history()), king)
                .unwrap();
            let masks = AttackMasks::from_state(state).unwrap();
            for quiet_only in [false, true] {
                let expected = ordinary.iter().any(|movement| {
                    movement.kind == ChessMoveKind::Normal
                        && (!quiet_only || movement.capture.is_none())
                });
                assert_eq!(
                    masks.has_king_step(side, from, quiet_only),
                    expected,
                    "{fen}"
                );
            }
        }
    }

    #[test]
    fn masked_choice_summaries_match_starting_choices() {
        let rules = ChessRules::standard();
        for fen in [
            crate::STANDARD_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "4k3/8/8/r4pPK/8/8/8/8 w - f6 0 2",
            "4k3/P7/8/8/8/8/4r3/4K3 w - - 0 1",
            "4k2r/6P1/8/8/8/8/8/4K3 w - - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 11",
        ] {
            let game = rules.from_fen(fen).unwrap();
            let timeline = &game.timeline;
            let state = timeline.current();
            let side = rules.side_to_move(state).unwrap();
            let turn = timeline.begin_turn(side.player()).unwrap();
            let interaction = ChessInteractionRules::with_history(&rules, timeline.history());
            let summary = interaction.summarize_choices(&turn).unwrap().unwrap();
            let choices = interaction.choices(&turn, &StateMap::new()).unwrap();
            let mut expected = Vec::new();
            let mut count = 0;
            let mut quiet_move = false;
            let mut tactical = false;
            for actor in state
                .entities
                .values()
                .filter(|entity| entity.controller == side.player())
            {
                let moves = rules
                    .legal_moves_with_history(state, Some(timeline.history()), actor.id)
                    .unwrap();
                count += moves.len() + usize::from(!moves.is_empty());
                for movement in moves {
                    expected.push((actor.id, movement.to));
                    let captures_or_promotes = is_tactical(actor.entity_type, side, &movement);
                    quiet_move |= !captures_or_promotes;
                    tactical |= captures_or_promotes;
                }
            }
            let actual: Vec<_> = choices
                .iter()
                .filter_map(|choice| {
                    if let ChoiceKind::SelectPosition { position } = choice.kind {
                        let id = choice
                            .data
                            .get("actor")
                            .and_then(|value| value.as_u64())
                            .unwrap();
                        Some((EntityId::new(id as u32), position))
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(actual, expected, "{fen}");
            count += choices
                .iter()
                .filter(|choice| {
                    !matches!(
                        choice.kind,
                        ChoiceKind::SelectEntity { .. } | ChoiceKind::SelectPosition { .. }
                    )
                })
                .count();
            assert_eq!(
                summary,
                ChoiceSummary {
                    count,
                    quiet_move,
                    tactical
                },
                "{fen}"
            );
        }
    }

    #[test]
    fn masks_match_ordinary_attacks_with_blocked_rays_and_both_pawn_directions() {
        let rules = ChessRules::standard();
        let game = rules
            .from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1")
            .unwrap();
        let state = game.timeline.current();
        let masks = AttackMasks::from_state(state).unwrap();
        for side in [ChessSide::White, ChessSide::Black] {
            for square in state.board.positions() {
                assert_eq!(
                    masks.attacked(side, square),
                    rules.is_square_attacked(state, side, square).unwrap(),
                    "{side:?} {square}"
                );
            }
        }
    }

    #[test]
    fn virtual_move_geometry_matches_real_ordinary_check_detection() {
        let rules = ChessRules::standard();
        for fen in [
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "4k3/8/8/r4pPK/8/8/8/8 w - f6 0 2",
            "4k3/8/8/4b3/4K3/8/8/8 w - - 0 1",
        ] {
            let game = rules.from_fen(fen).unwrap();
            let timeline = &game.timeline;
            let state = timeline.current();
            let side = rules.side_to_move(state).unwrap();
            let king = rules.king(state, side).unwrap();
            let masks = AttackMasks::from_state(state).unwrap();
            for entity in state.entities.values().filter(|e| e.owner == side.player()) {
                for movement in rules
                    .pseudo_moves_with_history(state, Some(timeline.history()), entity.id)
                    .unwrap()
                {
                    if matches!(movement.kind, ChessMoveKind::Castle { .. }) {
                        continue;
                    }
                    let captured = movement.capture.map(|id| state.entity(id).unwrap());
                    if captured.is_some_and(|entity| entity.entity_type == KING) {
                        continue;
                    }
                    let mut moved = state.clone();
                    rules.apply_move_unchecked(&mut moved, &movement).unwrap();
                    assert_eq!(
                        masks.attacked_after_move(
                            side.opponent(),
                            moved.entity(king).unwrap().position,
                            movement.from,
                            movement.to,
                            captured.map(|entity| entity.position),
                        ),
                        rules
                            .is_square_attacked(
                                &moved,
                                side.opponent(),
                                moved.entity(king).unwrap().position,
                            )
                            .unwrap(),
                        "{fen} {movement:?}"
                    );
                }
            }
        }
    }
}
