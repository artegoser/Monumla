use crate::{EntityState, GameState, Position};

/// Row-major occupancy and movement masks for boards of at most 64 cells.
#[derive(Clone, Copy)]
pub struct Grid64 {
    width: u16,
    height: u16,
}

impl Grid64 {
    pub const fn new(width: u16, height: u16) -> Option<Self> {
        if width == 0 || height == 0 || width as u32 * height as u32 > 64 {
            return None;
        }
        Some(Self { width, height })
    }

    pub const fn index(self, position: Position) -> Option<usize> {
        if position.x < self.width && position.y < self.height {
            Some(position.y as usize * self.width as usize + position.x as usize)
        } else {
            None
        }
    }

    const fn offset(self, origin: usize, dx: i32, dy: i32) -> Option<usize> {
        let x = (origin % self.width as usize) as i32 + dx;
        let y = (origin / self.width as usize) as i32 + dy;
        if x >= 0 && x < self.width as i32 && y >= 0 && y < self.height as i32 {
            Some(y as usize * self.width as usize + x as usize)
        } else {
            None
        }
    }

    pub const fn leaper_masks(self, offsets: &[(i16, i16)]) -> [u64; 64] {
        let mut masks = [0; 64];
        let mut origin = 0;
        while origin < self.width as usize * self.height as usize {
            let mut step = 0;
            while step < offsets.len() {
                let (dx, dy) = offsets[step];
                if let Some(target) = self.offset(origin, dx as i32, dy as i32) {
                    masks[origin] |= 1 << target;
                }
                step += 1;
            }
            origin += 1;
        }
        masks
    }

    pub const fn ray(self, dx: i16, dy: i16) -> Ray64 {
        let mut masks = [0; 64];
        let mut origin = 0;
        assert!(dx != 0 || dy != 0, "a ray needs a nonzero direction");
        while origin < self.width as usize * self.height as usize {
            let mut square = origin;
            while let Some(next) = self.offset(square, dx as i32, dy as i32) {
                masks[origin] |= 1 << next;
                square = next;
            }
            origin += 1;
        }
        Ray64 {
            masks,
            increasing: dy as i32 * self.width as i32 + dx as i32 > 0,
        }
    }

    pub const fn rays<const N: usize>(self, directions: &[(i16, i16); N]) -> [Ray64; N] {
        let mut rays = [const {
            Ray64 {
                masks: [0; 64],
                increasing: false,
            }
        }; N];
        let mut index = 0;
        while index < N {
            let (dx, dy) = directions[index];
            rays[index] = self.ray(dx, dy);
            index += 1;
        }
        rays
    }

    /// Projects canonical occupancy into caller-defined groups.
    pub fn occupancy<const N: usize>(
        self,
        state: &GameState,
        classify: impl Fn(&EntityState) -> Option<usize>,
    ) -> Option<(u64, [u64; N])> {
        let board = &state.board;
        let cells = board.cells();
        let canonical = state.has_canonical_placements();
        if board.width() != self.width
            || board.height() != self.height
            || (!canonical
                && (cells.len() != self.width as usize * self.height as usize
                    || board.occupied_count() != state.entities.len()))
        {
            return None;
        }
        let mut occupied = 0_u64;
        let mut groups = [0; N];
        for (&id, entity) in &state.entities {
            let index = if canonical {
                entity.position.y as usize * self.width as usize + entity.position.x as usize
            } else {
                let index = self.index(entity.position)?;
                if entity.id != id || cells[index] != Some(id) {
                    return None;
                }
                index
            };
            let bit = 1 << index;
            occupied |= bit;
            *groups.get_mut(classify(entity)?)? |= bit;
        }
        Some((occupied, groups))
    }
}

pub struct Ray64 {
    masks: [u64; 64],
    increasing: bool,
}

impl Ray64 {
    /// Returns the nearest blocker as one bit, or zero when the ray is clear.
    #[inline]
    pub fn nearest(&self, origin: usize, occupied: u64) -> u64 {
        let blockers = self.masks[origin] & occupied;
        if self.increasing {
            blockers & blockers.wrapping_neg()
        } else if blockers != 0 {
            1 << (63 - blockers.leading_zeros())
        } else {
            0
        }
    }

    /// Returns cells along the ray through the first occupied cell.
    #[inline]
    pub fn reachable(&self, origin: usize, occupied: u64) -> u64 {
        let blocker = self.nearest(origin, occupied);
        if blocker == 0 {
            self.masks[origin]
        } else {
            self.masks[origin] ^ self.masks[blocker.trailing_zeros() as usize]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_masks_respect_rectangular_boundaries() {
        let grid = Grid64::new(4, 2).unwrap();
        let offsets = [(2, 1), (-2, -1), (2, -1), (-2, 1)];
        assert_eq!(grid.leaper_masks(&offsets)[0], 1 << 6);
        assert_eq!(grid.leaper_masks(&offsets)[1], 1 << 7);
        assert_eq!(grid.ray(1, 0).nearest(0, 0b1100), 0b0100);
        assert_eq!(grid.ray(-1, 0).nearest(3, 0b0101), 0b0100);
        assert_eq!(grid.ray(1, 0).nearest(3, 0b1_0000), 0);
        assert_eq!(grid.ray(1, 0).reachable(0, 0b1100), 0b0110);
        assert_eq!(grid.ray(-1, 0).reachable(3, 0b0101), 0b0100);
        assert!(Grid64::new(9, 8).is_none());
    }
}
