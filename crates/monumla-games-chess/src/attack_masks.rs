use crate::{pieces, ChessSide, BISHOP, KING, KNIGHT, PAWN, QUEEN, ROOK};
use monumla_core::{EntityTypeId, GameState, Grid64, Position, Ray64};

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
}

impl AttackMasks {
    pub(crate) fn from_state(state: &GameState) -> Option<Self> {
        let (occupied, pieces) = GRID.occupancy(state, |entity| {
            let side = ChessSide::from_player(entity.owner)?;
            let slot = (entity.entity_type.get() as usize).checked_sub(1)?;
            (slot < 6).then_some(side_offset(side) + slot)
        })?;
        Some(Self { occupied, pieces })
    }

    pub(crate) fn attacked(&self, by: ChessSide, target: Position) -> bool {
        self.attacked_on(by, target, self.occupied, 0)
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
        let piece =
            |kind: EntityTypeId| self.pieces[side_offset(by) + kind.get() as usize - 1] & !removed;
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
    match side {
        ChessSide::White => 0,
        ChessSide::Black => 6,
    }
}

fn square_index(position: Position) -> usize {
    GRID.index(position).expect("position from an 8 by 8 board")
}

fn bit_at(position: Position) -> u64 {
    1 << square_index(position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChessMoveKind, ChessRules};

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
