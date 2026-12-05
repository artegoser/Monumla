use crate::{CoreError, EntityId};
use serde::{Deserialize, Serialize};
use std::{fmt, hash::Hash, sync::OnceLock};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Position {
    pub x: u16,
    pub y: u16,
}

impl Position {
    pub const fn new(x: u16, y: u16) -> Self {
        Self { x, y }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Board {
    width: u16,
    height: u16,
    cells: Vec<Option<EntityId>>,
    #[serde(skip)]
    occupancy: OnceLock<u64>,
    #[serde(skip)]
    placement_digest: OnceLock<u128>,
}

impl PartialEq for Board {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.cells == other.cells
    }
}

impl Hash for Board {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.width.hash(state);
        self.height.hash(state);
        self.cells.hash(state);
    }
}

impl Board {
    pub fn new(width: u16, height: u16) -> Result<Self, CoreError> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidBoardDimensions);
        }

        let len = usize::from(width)
            .checked_mul(usize::from(height))
            .ok_or(CoreError::BoardTooLarge)?;

        Ok(Self {
            width,
            height,
            cells: vec![None; len],
            occupancy: OnceLock::from(0),
            placement_digest: OnceLock::new(),
        })
    }

    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    pub fn contains(&self, position: Position) -> bool {
        position.x < self.width && position.y < self.height
    }

    pub fn entity_at(&self, position: Position) -> Result<Option<EntityId>, CoreError> {
        Ok(self.cells[self.index(position)?])
    }

    pub fn positions(&self) -> impl Iterator<Item = Position> + '_ {
        (0..self.height).flat_map(move |y| (0..self.width).map(move |x| Position::new(x, y)))
    }

    /// Borrow every cell's occupant in row-major order, matching `positions()`.
    /// Empty cells remain `None`; no coordinates or entity states are allocated.
    pub fn cells(&self) -> &[Option<EntityId>] {
        &self.cells
    }

    pub(crate) fn occupied_count(&self) -> usize {
        if self.cells.len() <= 64 {
            self.occupancy().count_ones() as usize
        } else {
            self.occupancy() as usize
        }
    }

    pub(crate) fn occupied_mask(&self) -> Option<u64> {
        (self.cells.len() <= 64).then(|| self.occupancy())
    }

    fn occupancy(&self) -> u64 {
        // A mask replaces the count on small boards. Large boards keep a
        // count in the same slot and can still validate their placements.
        *self.occupancy.get_or_init(|| {
            if self.cells.len() <= 64 {
                self.cells
                    .iter()
                    .enumerate()
                    .fold(0, |mask, (index, cell)| {
                        mask | (u64::from(cell.is_some()) << index)
                    })
            } else {
                self.cells.iter().filter(|cell| cell.is_some()).count() as u64
            }
        })
    }

    pub(crate) fn semantic_digest(&self) -> u128 {
        let placement = self.placement_digest.get_or_init(|| {
            self.cells
                .iter()
                .enumerate()
                .fold(0, |digest, (index, entity)| {
                    digest ^ entity.map_or(0, |entity| Self::cell_digest(index, entity))
                })
        });
        crate::fingerprint::semantic_fingerprint(&(
            self.width,
            self.height,
            self.cells.len(),
            placement,
        ))
    }

    fn cell_digest(index: usize, entity: EntityId) -> u128 {
        crate::fingerprint::semantic_fingerprint(&(index, entity))
    }

    pub(crate) fn clear_cached_digest(&mut self) {
        self.placement_digest.take();
    }

    pub(crate) fn place(&mut self, position: Position, entity: EntityId) -> Result<(), CoreError> {
        let index = self.index(position)?;
        if let Some(existing) = self.cells[index] {
            return Err(CoreError::PositionOccupied {
                position,
                entity: existing,
            });
        }
        self.cells[index] = Some(entity);
        if let Some(occupancy) = self.occupancy.get_mut() {
            if self.cells.len() <= 64 {
                *occupancy |= 1 << index;
            } else {
                *occupancy += 1;
            }
        }
        if let Some(digest) = self.placement_digest.get_mut() {
            *digest ^= Self::cell_digest(index, entity);
        }
        Ok(())
    }

    pub(crate) fn clear(
        &mut self,
        position: Position,
        expected: EntityId,
    ) -> Result<(), CoreError> {
        let index = self.index(position)?;
        if self.cells[index] == Some(expected) {
            self.cells[index] = None;
            if let Some(occupancy) = self.occupancy.get_mut() {
                if self.cells.len() <= 64 {
                    *occupancy &= !(1 << index);
                } else {
                    *occupancy -= 1;
                }
            }
            if let Some(digest) = self.placement_digest.get_mut() {
                *digest ^= Self::cell_digest(index, expected);
            }
        }
        Ok(())
    }

    pub(crate) fn validate_storage(&self) -> Result<(), CoreError> {
        if self.width == 0 || self.height == 0 {
            return Err(CoreError::InvalidBoardDimensions);
        }

        let expected = usize::from(self.width)
            .checked_mul(usize::from(self.height))
            .ok_or(CoreError::BoardTooLarge)?;
        if self.cells.len() != expected {
            return Err(CoreError::InvalidBoardStorage);
        }
        Ok(())
    }

    pub(crate) fn position_for_index(&self, index: usize) -> Option<Position> {
        if self.width == 0 || index >= self.cells.len() {
            return None;
        }
        let width = usize::from(self.width);
        let x = u16::try_from(index % width).ok()?;
        let y = u16::try_from(index / width).ok()?;
        Some(Position::new(x, y))
    }

    fn index(&self, position: Position) -> Result<usize, CoreError> {
        if !self.contains(position) {
            return Err(CoreError::PositionOutOfBounds(position));
        }
        Ok(usize::from(position.y) * usize::from(self.width) + usize::from(position.x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupied_counts_and_digests_follow_board_mutations() {
        let mut board = Board::new(4, 4).unwrap();
        let position = Position::new(1, 2);
        let entity = EntityId::new(0);
        let empty = board.semantic_digest();
        board.place(position, entity).unwrap();
        assert_eq!(board.occupied_count(), 1);
        let digest = board.semantic_digest();
        assert_ne!(digest, empty);
        board.clear(position, EntityId::new(1)).unwrap();
        assert_eq!(board.semantic_digest(), digest);
        board.clear_cached_digest();
        assert_eq!(board.semantic_digest(), digest);
        board.clear(position, entity).unwrap();
        assert_eq!(board.occupied_count(), 0);
        assert_eq!(board.semantic_digest(), empty);
    }

    #[test]
    fn small_mask_and_large_count_match_cold_and_edited_boards() {
        for width in [8, 9] {
            let mut board = Board::new(width, 8).unwrap();
            let corner = Position::new(width - 1, 7);
            let entity = EntityId::new(1);
            board.place(corner, entity).unwrap();
            let expected = (width == 8).then_some(1 << 63);
            assert_eq!(board.occupied_mask(), expected);
            assert_eq!(board.occupied_count(), 1);

            let mut cold = board.clone();
            cold.occupancy.take();
            assert_eq!(cold.occupied_mask(), expected);
            assert_eq!(cold.occupied_count(), 1);
            cold.clear(corner, entity).unwrap();
            assert_eq!(cold.occupied_count(), 0);
            assert_eq!(cold.occupied_mask(), (width == 8).then_some(0));
        }
    }
}
