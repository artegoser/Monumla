use crate::{
    AbilityId, ChoiceId, CoreError, EntityId, Position, RecordedAction, StateMap, TurnSession,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChoiceKind {
    SelectEntity { entity: EntityId },
    SelectPosition { position: Position },
    SelectAbility { ability: AbilityId },
    SelectOption { key: String },
    FinishTurn,
}

#[derive(Clone, Debug, PartialEq, Hash, Serialize, Deserialize)]
pub struct ChoiceInput {
    pub kind: ChoiceKind,
    pub data: StateMap,
}

/// Presentation choices only adjust a frontend draft. Every legal complete turn
/// must remain reachable without them; rules must not change game state here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoicePurpose {
    #[default]
    Action,
    Presentation,
}

/// Effects of an ordinary one-step move that ends the turn and transfers
/// control. This lets a caller order legal choices before executing them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectMove {
    pub entity: EntityId,
    pub removed: Option<EntityId>,
}

/// Facts about the choices at the start of a turn, for consumers that do not
/// need their labels or input payloads yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChoiceSummary {
    /// Number of choices the ordinary interaction would issue.
    pub count: usize,
    /// A complete quiet move is available and does not declare a loss.
    pub quiet_move: bool,
    /// An action might remove an entity or change its type or controller.
    pub tactical: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChoiceSpec {
    #[serde(skip)]
    pub direct_move: Option<DirectMove>,
    #[serde(default)]
    pub purpose: ChoicePurpose,
    #[serde(default)]
    pub preview: Vec<Position>,
    pub kind: ChoiceKind,
    pub label: Option<String>,
    pub asset_key: Option<String>,
    pub data: StateMap,
}

impl ChoiceSpec {
    pub fn new(kind: ChoiceKind) -> Self {
        Self {
            direct_move: None,
            kind,
            purpose: ChoicePurpose::Action,
            preview: Vec::new(),
            label: None,
            asset_key: None,
            data: StateMap::new(),
        }
    }

    pub fn for_presentation(mut self) -> Self {
        self.purpose = ChoicePurpose::Presentation;
        self
    }

    /// Marks a move with a unique recorded outcome. The ordinary choice must
    /// complete one state-changing step with only the declared entity move and
    /// optional removal, and advance play to a different actor. Resolution
    /// still runs through `apply_choice` when the action is selected.
    pub fn with_direct_move(mut self, entity: EntityId, removed: Option<EntityId>) -> Self {
        self.direct_move = Some(DirectMove { entity, removed });
        self
    }

    /// Geometry supplied by the rules for a legal action preview. It is not
    /// part of the replay input and cannot alter legality or search identity.
    pub fn with_preview(mut self, positions: impl IntoIterator<Item = Position>) -> Self {
        self.preview = positions.into_iter().collect();
        self
    }

    pub fn entity(entity: EntityId) -> Self {
        Self::new(ChoiceKind::SelectEntity { entity })
    }

    pub fn position(position: Position) -> Self {
        Self::new(ChoiceKind::SelectPosition { position })
    }

    pub fn ability(ability: AbilityId) -> Self {
        Self::new(ChoiceKind::SelectAbility { ability })
    }

    pub fn option(key: impl Into<String>) -> Self {
        Self::new(ChoiceKind::SelectOption { key: key.into() })
    }

    pub fn finish_turn() -> Self {
        Self::new(ChoiceKind::FinishTurn)
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_asset_key(mut self, asset_key: impl Into<String>) -> Self {
        self.asset_key = Some(asset_key.into());
        self
    }
}

impl From<&ChoiceSpec> for ChoiceInput {
    fn from(choice: &ChoiceSpec) -> Self {
        Self {
            kind: choice.kind.clone(),
            data: choice.data.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    #[serde(skip)]
    pub direct_move: Option<DirectMove>,
    #[serde(default)]
    pub purpose: ChoicePurpose,
    #[serde(default)]
    pub preview: Vec<Position>,
    pub id: ChoiceId,
    pub kind: ChoiceKind,
    pub label: Option<String>,
    pub asset_key: Option<String>,
    pub data: StateMap,
}

/// A choice issued for the driver's current working state and draft.
#[derive(Clone, Copy)]
pub struct IssuedChoice<'a>(&'a Choice);

impl<'a> IssuedChoice<'a> {
    pub fn choice(self) -> &'a Choice {
        self.0
    }
}

impl From<&Choice> for ChoiceInput {
    fn from(choice: &Choice) -> Self {
        Self {
            kind: choice.kind.clone(),
            data: choice.data.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Interaction {
    pub generation: u64,
    pub choices: Vec<Choice>,
}

impl Interaction {
    pub fn choice(&self, id: ChoiceId) -> Result<&Choice, InteractionError> {
        self.choices
            .iter()
            .find(|choice| choice.id == id)
            .ok_or(InteractionError::StaleOrInvalidChoice(id))
    }

    pub fn is_empty(&self) -> bool {
        self.choices.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChoiceIssuer {
    generation: u64,
    next_choice_id: u64,
}

impl ChoiceIssuer {
    pub fn issue(&mut self, specs: Vec<ChoiceSpec>) -> Interaction {
        self.generation = self.generation.wrapping_add(1).max(1);
        let generation = self.generation;

        let choices = specs
            .into_iter()
            .map(|spec| {
                self.next_choice_id = self.next_choice_id.wrapping_add(1).max(1);
                Choice {
                    direct_move: spec.direct_move,
                    id: ChoiceId::new(self.next_choice_id),
                    kind: spec.kind,
                    purpose: spec.purpose,
                    preview: spec.preview,
                    label: spec.label,
                    asset_key: spec.asset_key,
                    data: spec.data,
                }
            })
            .collect();

        Interaction {
            generation,
            choices,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionFlow {
    Continue,
    FinishTurn,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InteractionUpdate {
    Continued(Interaction),
    Finished,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum InteractionError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error("choice {0} is stale or invalid for the current interaction")]
    StaleOrInvalidChoice(ChoiceId),
    #[error("interaction has already finished")]
    AlreadyFinished,
    #[error("turn is not finished yet")]
    TurnNotFinished,
    #[error("rule rejected the interaction: {0}")]
    RuleViolation(String),
}

/// Rules generate frontend-facing choices from the current working state and
/// resolve a selected choice. A rule may mutate `turn.working` by recording a
/// step, or it may only update `draft` while collecting a multi-part input.
pub trait InteractionRules {
    /// Certifies a complete, quiet move through the ordinary rules.
    /// False leaves the caller free to look for other legal witnesses.
    fn quiet_move_witness(&self, _turn: &TurnSession) -> Result<bool, InteractionError> {
        Ok(false)
    }

    fn summarize_choices(
        &self,
        _turn: &TurnSession,
    ) -> Result<Option<ChoiceSummary>, InteractionError> {
        Ok(None)
    }

    /// Optional subset of ordinary starting choices that reaches every
    /// tactical turn. Continuations still use the full ordinary choices.
    fn tactical_choices(
        &self,
        _turn: &TurnSession,
    ) -> Result<Option<Vec<ChoiceSpec>>, InteractionError> {
        Ok(None)
    }

    /// An immediate threat that must be answered with a legal response, even
    /// when the response has no material effects (for example a chess check).
    fn requires_response(&self, _turn: &TurnSession) -> Result<bool, InteractionError> {
        Ok(false)
    }

    fn choices(
        &self,
        turn: &TurnSession,
        draft: &StateMap,
    ) -> Result<Vec<ChoiceSpec>, InteractionError>;

    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError>;

    fn apply_issued_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: IssuedChoice<'_>,
    ) -> Result<InteractionFlow, InteractionError> {
        self.apply_choice(turn, draft, choice.choice())
    }
}

#[derive(Clone)]
pub struct InteractionDriver<R> {
    rules: R,
    turn: TurnSession,
    draft: StateMap,
    issuer: ChoiceIssuer,
    current: std::sync::Arc<Interaction>,
    fresh_choices: bool,
    finished: bool,
}

impl<R: InteractionRules> InteractionDriver<R> {
    pub fn new(rules: R, turn: TurnSession) -> Result<Self, InteractionError> {
        let draft = StateMap::new();
        let choices = rules.choices(&turn, &draft)?;
        Ok(Self::with_choices(rules, turn, draft, choices))
    }

    pub fn with_tactical_choices(
        rules: R,
        turn: TurnSession,
    ) -> Result<Option<Self>, InteractionError> {
        Ok(rules
            .tactical_choices(&turn)?
            .map(|choices| Self::with_choices(rules, turn, StateMap::new(), choices)))
    }

    fn with_choices(
        rules: R,
        turn: TurnSession,
        draft: StateMap,
        choices: Vec<ChoiceSpec>,
    ) -> Self {
        let mut issuer = ChoiceIssuer::default();
        let current = std::sync::Arc::new(issuer.issue(choices));
        Self {
            rules,
            turn,
            draft,
            issuer,
            current,
            fresh_choices: true,
            finished: false,
        }
    }

    pub fn interaction(&self) -> &Interaction {
        &self.current
    }

    pub fn issued_choice(&self, id: ChoiceId) -> Result<&Choice, InteractionError> {
        Self::find_issued_choice(&self.current, id)
    }

    fn find_issued_choice(
        current: &Interaction,
        id: ChoiceId,
    ) -> Result<&Choice, InteractionError> {
        // The issuer assigns consecutive IDs. Verify the candidate and fall back to a scan
        // when IDs wrap.
        if let Some(first) = current.choices.first() {
            if let Some(offset) = id
                .get()
                .checked_sub(first.id.get())
                .and_then(|offset| usize::try_from(offset).ok())
            {
                if let Some(choice) = current.choices.get(offset).filter(|choice| choice.id == id) {
                    return Ok(choice);
                }
            }
        }
        current.choice(id)
    }

    pub fn turn(&self) -> &TurnSession {
        &self.turn
    }

    pub fn requires_response(&self) -> Result<bool, InteractionError> {
        self.rules.requires_response(&self.turn)
    }

    pub fn draft(&self) -> &StateMap {
        &self.draft
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Clears transient interaction input without mutating the working game state.
    ///
    /// Frontends use this for UI-only cancellation such as deselecting a piece or
    /// abandoning an unfinished multi-part action. Choices are regenerated from
    /// the same authoritative working state with a fresh generation.
    pub fn reset_draft(&mut self) -> Result<Interaction, InteractionError> {
        if self.finished {
            return Err(InteractionError::AlreadyFinished);
        }
        self.draft = StateMap::new();
        if self.turn.steps.is_empty() {
            self.turn.input = crate::TurnInput::default();
        }
        self.refresh()?;
        Ok((*self.current).clone())
    }

    pub fn choose(&mut self, id: ChoiceId) -> Result<InteractionUpdate, InteractionError> {
        match self.apply_issued_choice(id)? {
            InteractionFlow::Continue => {
                self.refresh()?;
                Ok(InteractionUpdate::Continued((*self.current).clone()))
            }
            InteractionFlow::FinishTurn => {
                self.finished = true;
                self.current = std::sync::Arc::new(self.issuer.issue(Vec::new()));
                Ok(InteractionUpdate::Finished)
            }
        }
    }

    /// Applies a final choice when the caller only needs the completed turn.
    pub fn finish_with_choice(mut self, id: ChoiceId) -> Result<TurnSession, InteractionError> {
        if self.apply_issued_choice(id)? == InteractionFlow::FinishTurn {
            return Ok(self.turn);
        }
        self.refresh()?;
        Err(InteractionError::TurnNotFinished)
    }

    fn apply_issued_choice(&mut self, id: ChoiceId) -> Result<InteractionFlow, InteractionError> {
        if self.finished {
            return Err(InteractionError::AlreadyFinished);
        }

        let choice = Self::find_issued_choice(&self.current, id)?;
        let mut guard = (choice.purpose == ChoicePurpose::Presentation)
            .then(|| (self.turn.clone(), self.draft.clone()));
        let fresh = std::mem::take(&mut self.fresh_choices);
        let applied = if fresh {
            self.rules
                .apply_issued_choice(&mut self.turn, &mut self.draft, IssuedChoice(choice))
        } else {
            self.rules
                .apply_choice(&mut self.turn, &mut self.draft, choice)
        };
        let flow = match applied {
            Ok(flow) => flow,
            Err(error) => {
                if let Some((before, draft)) = guard.take() {
                    self.turn = before;
                    self.draft = draft;
                }
                return Err(error);
            }
        };
        if let Some((before, draft)) = guard {
            if flow != InteractionFlow::Continue
                || self.turn.working != before.working
                || self.turn.steps != before.steps
            {
                self.turn = before;
                self.draft = draft;
                return Err(InteractionError::RuleViolation(
                    "Presentation choices cannot change game state or finish a turn".into(),
                ));
            }
        }
        self.turn.input.choices.push(ChoiceInput::from(choice));
        Ok(flow)
    }

    pub fn into_turn(self) -> Result<TurnSession, InteractionError> {
        if self.finished {
            Ok(self.turn)
        } else {
            Err(InteractionError::TurnNotFinished)
        }
    }

    fn refresh(&mut self) -> Result<(), InteractionError> {
        self.fresh_choices = false;
        let choices = self.rules.choices(&self.turn, &self.draft)?;
        self.current = std::sync::Arc::new(self.issuer.issue(choices));
        self.fresh_choices = true;
        Ok(())
    }
}

/// Small helper for rules that want to record a named step without defining a
/// richer action record yet.
pub fn recorded_step(kind: impl Into<String>) -> RecordedAction {
    RecordedAction::new(kind)
}

impl<R: InteractionRules + ?Sized> InteractionRules for std::sync::Arc<R> {
    fn quiet_move_witness(&self, turn: &TurnSession) -> Result<bool, InteractionError> {
        (**self).quiet_move_witness(turn)
    }

    fn summarize_choices(
        &self,
        turn: &TurnSession,
    ) -> Result<Option<ChoiceSummary>, InteractionError> {
        (**self).summarize_choices(turn)
    }

    fn tactical_choices(
        &self,
        turn: &TurnSession,
    ) -> Result<Option<Vec<ChoiceSpec>>, InteractionError> {
        (**self).tactical_choices(turn)
    }

    fn requires_response(&self, turn: &TurnSession) -> Result<bool, InteractionError> {
        (**self).requires_response(turn)
    }
    fn choices(
        &self,
        turn: &TurnSession,
        draft: &StateMap,
    ) -> Result<Vec<ChoiceSpec>, InteractionError> {
        (**self).choices(turn, draft)
    }
    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError> {
        (**self).apply_choice(turn, draft, choice)
    }
    fn apply_issued_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: IssuedChoice<'_>,
    ) -> Result<InteractionFlow, InteractionError> {
        (**self).apply_issued_choice(turn, draft, choice)
    }
}

impl<R: InteractionRules + ?Sized> InteractionRules for std::rc::Rc<R> {
    fn quiet_move_witness(&self, turn: &TurnSession) -> Result<bool, InteractionError> {
        (**self).quiet_move_witness(turn)
    }

    fn summarize_choices(
        &self,
        turn: &TurnSession,
    ) -> Result<Option<ChoiceSummary>, InteractionError> {
        (**self).summarize_choices(turn)
    }

    fn tactical_choices(
        &self,
        turn: &TurnSession,
    ) -> Result<Option<Vec<ChoiceSpec>>, InteractionError> {
        (**self).tactical_choices(turn)
    }

    fn requires_response(&self, turn: &TurnSession) -> Result<bool, InteractionError> {
        (**self).requires_response(turn)
    }
    fn choices(
        &self,
        turn: &TurnSession,
        draft: &StateMap,
    ) -> Result<Vec<ChoiceSpec>, InteractionError> {
        (**self).choices(turn, draft)
    }
    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError> {
        (**self).apply_choice(turn, draft, choice)
    }
    fn apply_issued_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: IssuedChoice<'_>,
    ) -> Result<InteractionFlow, InteractionError> {
        (**self).apply_issued_choice(turn, draft, choice)
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    use crate::{GameState, PlayerId, PlayerState};
    struct Focus {
        mutates: bool,
    }
    impl InteractionRules for Focus {
        fn choices(
            &self,
            _: &TurnSession,
            _: &StateMap,
        ) -> Result<Vec<ChoiceSpec>, InteractionError> {
            Ok(vec![ChoiceSpec::option("focus").for_presentation()])
        }
        fn apply_choice(
            &self,
            t: &mut TurnSession,
            draft: &mut StateMap,
            _: &Choice,
        ) -> Result<InteractionFlow, InteractionError> {
            draft.insert("focus", true);
            if self.mutates {
                t.working.ruleset_state.insert("illegal", true);
            }
            Ok(InteractionFlow::Continue)
        }
    }
    fn state() -> GameState {
        let mut s = GameState::new(1, 1).unwrap();
        s.add_player(PlayerState::new(PlayerId::new(1))).unwrap();
        s
    }
    #[test]
    fn presentation_only_updates_draft() {
        let s = state();
        let mut d = InteractionDriver::new(
            Focus { mutates: false },
            TurnSession::new(&s, PlayerId::new(1)).unwrap(),
        )
        .unwrap();
        let id = d.interaction().choices[0].id;
        d.choose(id).unwrap();
        assert_eq!(d.turn().working, s);
        assert!(d.draft().contains_key("focus"));
    }
    #[test]
    fn presentation_mutation_is_rejected_and_rolled_back() {
        let s = state();
        let mut d = InteractionDriver::new(
            Focus { mutates: true },
            TurnSession::new(&s, PlayerId::new(1)).unwrap(),
        )
        .unwrap();
        let id = d.interaction().choices[0].id;
        assert!(d.choose(id).is_err());
        assert_eq!(d.turn().working, s);
        assert!(!d.draft().contains_key("focus"));
    }

    #[test]
    fn a_failed_apply_invalidates_the_issued_choice_context() {
        struct Retry;
        impl InteractionRules for Retry {
            fn choices(
                &self,
                _: &TurnSession,
                _: &StateMap,
            ) -> Result<Vec<ChoiceSpec>, InteractionError> {
                Ok(vec![ChoiceSpec::option("retry")])
            }

            fn apply_choice(
                &self,
                _: &mut TurnSession,
                draft: &mut StateMap,
                _: &Choice,
            ) -> Result<InteractionFlow, InteractionError> {
                assert!(draft.contains_key("attempted"));
                Ok(InteractionFlow::FinishTurn)
            }

            fn apply_issued_choice(
                &self,
                _: &mut TurnSession,
                draft: &mut StateMap,
                _: IssuedChoice<'_>,
            ) -> Result<InteractionFlow, InteractionError> {
                draft.insert_static("attempted", true);
                Err(InteractionError::RuleViolation("retry required".into()))
            }
        }

        let mut driver =
            InteractionDriver::new(Retry, TurnSession::new(&state(), PlayerId::new(1)).unwrap())
                .unwrap();
        let id = driver.interaction().choices[0].id;
        assert!(driver.choose(id).is_err());
        assert_eq!(driver.choose(id).unwrap(), InteractionUpdate::Finished);
    }
}
