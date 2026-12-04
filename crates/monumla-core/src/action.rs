//! Reusable action data; game rules decide which paths and inputs are legal.
use crate::{ChoiceInput, EntityId, Position};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

/// A complete entity path, including landings and removed entities in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityActionPath {
    pub actor: EntityId,
    pub landings: Vec<Position>,
    pub captures: Vec<EntityId>,
}

/// Stable inputs for one complete turn, independent of transient choice IDs.
#[derive(Clone, Debug, Default, PartialEq, Hash, Serialize, Deserialize)]
pub struct TurnInput {
    pub choices: SmallVec<[ChoiceInput; 1]>,
}
