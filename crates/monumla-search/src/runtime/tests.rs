use super::*;
use crate::{analyze, SearchLimits, SearchOptions};
use monumla_core::{
    Choice, ChoiceSpec, InteractionFlow, OutcomeRule, PlayerState, RecordedAction, RuleError,
    StateMap, StateValue,
};

// A new game provides only the ordinary rules used by a human interface.
// It has no entities, movement types, evaluator, or search implementation.
struct TakeAway;
impl InteractionRules for TakeAway {
    fn choices(
        &self,
        turn: &TurnSession,
        draft: &StateMap,
    ) -> Result<Vec<ChoiceSpec>, InteractionError> {
        if draft.contains_key("take") {
            return Ok(vec![
                ChoiceSpec::option("confirm"),
                ChoiceSpec::option("cancel"),
            ]);
        }
        let remaining = turn
            .working
            .ruleset_state
            .get("remaining")
            .and_then(StateValue::as_u64)
            .unwrap();
        Ok((1..=remaining.min(2))
            .map(|n| ChoiceSpec::option(n.to_string()))
            .collect())
    }
    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        draft: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError> {
        let monumla_core::ChoiceKind::SelectOption { key } = &choice.kind else {
            unreachable!()
        };
        if key == "cancel" {
            draft.remove("take");
            return Ok(InteractionFlow::Continue);
        }
        if key != "confirm" {
            draft.insert("take", key.parse::<u64>().unwrap());
            return Ok(InteractionFlow::Continue);
        }
        let take = draft.get("take").and_then(StateValue::as_u64).unwrap();
        let actor = turn.actor;
        turn.apply_step(RecordedAction::new("take"), |state| {
            let remaining = state
                .ruleset_state
                .get("remaining")
                .and_then(StateValue::as_u64)
                .unwrap();
            state.ruleset_state.insert("remaining", remaining - take);
            state.ruleset_state.insert("last", u64::from(actor.get()));
            state.set_active_players(vec![PlayerId::new(if actor.get() == 1 { 2 } else { 1 })])
        })?;
        Ok(InteractionFlow::FinishTurn)
    }
}
impl OutcomeRule for TakeAway {
    fn evaluate(&self, context: RuleContext<'_>) -> Result<Option<GameOutcome>, RuleError> {
        let state = context.state();
        if state
            .ruleset_state
            .get("remaining")
            .and_then(StateValue::as_u64)
            != Some(0)
        {
            return Ok(None);
        }
        let winner = state
            .ruleset_state
            .get("last")
            .and_then(StateValue::as_u64)
            .unwrap() as u32;
        Ok(Some(
            GameOutcome::new("last-take")
                .with_winner(PlayerId::new(winner))
                .with_loser(PlayerId::new(if winner == 1 { 2 } else { 1 })),
        ))
    }
}
fn game() -> (RuntimeDomain, GameTimeline) {
    let mut state = GameState::new(1, 1).unwrap();
    for id in 1..=2 {
        state
            .add_player(PlayerState::new(PlayerId::new(id)))
            .unwrap();
    }
    state.set_active_players(vec![PlayerId::new(1)]).unwrap();
    state.ruleset_state.insert("remaining", 4_u64);
    let mut registry = RuleRegistry::new();
    registry.register_outcome(TakeAway);
    (
        RuntimeDomain::new(registry, |_| Ok(Rc::new(TakeAway))),
        GameTimeline::new(state).unwrap(),
    )
}
#[test]
fn action_context_stays_cached_while_search_has_siblings() {
    let (domain, position) = game();
    let prepared = Rc::downgrade(&domain.prepared(&position).unwrap());
    let guard = domain.retain_action_context(&position).unwrap();
    let prepare_other = |value| {
        let mut state = position.current().clone();
        state
            .ruleset_state_mut()
            .insert_static("fixture_state", value);
        domain.prepared(&GameTimeline::new(state).unwrap()).unwrap();
    };
    for value in 0..96_u64 {
        prepare_other(value);
    }
    assert!(Rc::ptr_eq(
        &prepared.upgrade().unwrap(),
        &domain.prepared(&position).unwrap()
    ));
    drop(guard);
    for value in 96..192_u64 {
        prepare_other(value);
    }
    assert!(prepared.upgrade().is_none());
}

#[test]
fn searches_new_rules_without_any_game_search_code_and_resolves_drafts() {
    let (domain, position) = game();
    let before = position.clone();
    let actions = domain.actions(&position).unwrap();
    assert_eq!(actions.len(), 2); // Cancel/selection cycles do not duplicate turns.
    assert!(actions.iter().all(|a| a.input.choices.len() == 2));
    let result = analyze(
        &domain,
        &position,
        PlayerId::new(1),
        SearchOptions {
            limits: SearchLimits {
                max_depth: 4,
                max_nodes: Some(1000),
            },
            multi_pv: 2,
            ..Default::default()
        },
        || false,
        |_| {},
    )
    .unwrap();
    assert!(result.score.unwrap() > 90_000);
    assert_eq!(result.variations.len(), 2);
    assert!(result.variations[0].score > result.variations[1].score);
    let best = result.best_action.unwrap();
    let replayable = RuntimeAction::from(best.input.clone());
    let next = domain.play(&position, &replayable).unwrap();
    assert_eq!(
        next.current()
            .ruleset_state
            .get("remaining")
            .and_then(StateValue::as_u64),
        Some(3)
    );
    assert_eq!(position, before);
    assert_eq!(domain.play(&position, &best).unwrap(), next);
}
#[test]
fn same_board_with_different_history_has_different_identity() {
    let (domain, position) = game();
    let mut with_history = position.clone();
    let mut turn = position.begin_turn(PlayerId::new(1)).unwrap();
    turn.apply_step(RecordedAction::new("history-relevant-event"), |_| Ok(()))
        .unwrap();
    with_history.commit_turn(turn).unwrap();
    assert_eq!(with_history.current(), position.current());
    assert_ne!(
        domain.position_key(&with_history),
        domain.position_key(&position)
    );
}
struct WitnessRules {
    calls: Rc<std::cell::Cell<usize>>,
    quiet: bool,
}
impl InteractionRules for WitnessRules {
    fn choices(&self, _: &TurnSession, _: &StateMap) -> Result<Vec<ChoiceSpec>, InteractionError> {
        let mut choices = vec![ChoiceSpec::option(if self.quiet {
            "quiet"
        } else {
            "resign"
        })];
        choices.extend((0..40).map(|n| ChoiceSpec::option(format!("capture-{n}"))));
        Ok(choices)
    }
    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        _: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError> {
        self.calls.set(self.calls.get() + 1);
        let monumla_core::ChoiceKind::SelectOption { key } = &choice.kind else {
            unreachable!()
        };
        turn.apply_step(RecordedAction::new(key.clone()), |state| {
            if key.starts_with("capture-") {
                state.remove_entity(monumla_core::EntityId::new(2))?;
            } else if key == "resign" {
                state.ruleset_state.insert("loser", 1_u64);
            }
            state.set_active_players(vec![PlayerId::new(2)])
        })?;
        Ok(InteractionFlow::FinishTurn)
    }
}
struct WitnessOutcome;
impl OutcomeRule for WitnessOutcome {
    fn evaluate(&self, context: RuleContext<'_>) -> Result<Option<GameOutcome>, RuleError> {
        Ok(context
            .state()
            .ruleset_state
            .contains_key("loser")
            .then(|| {
                GameOutcome::new("declaration")
                    .with_loser(PlayerId::new(1))
                    .with_winner(PlayerId::new(2))
            }))
    }
}
fn witness_game(quiet: bool) -> (RuntimeDomain, GameTimeline, Rc<std::cell::Cell<usize>>) {
    let (_, position) = game();
    let mut state = position.current().clone();
    state.board = monumla_core::Board::new(2, 2).unwrap();
    for id in 1..=2 {
        state
            .add_entity(monumla_core::EntityState::new(
                monumla_core::EntityId::new(id),
                monumla_core::EntityTypeId::new(1),
                PlayerId::new(id),
                Position::new((id - 1) as u16, (id - 1) as u16),
            ))
            .unwrap();
    }
    let calls = Rc::new(std::cell::Cell::new(0));
    let count = calls.clone();
    let mut registry = RuleRegistry::new();
    registry.register_outcome(WitnessOutcome);
    (
        RuntimeDomain::new(registry, move |_| {
            Ok(Rc::new(WitnessRules {
                calls: count.clone(),
                quiet,
            }))
        }),
        GameTimeline::new(state).unwrap(),
        calls,
    )
}
#[test]
fn quiet_witness_stops_early_and_never_caches_an_incomplete_action_list() {
    let (domain, position, calls) = witness_game(true);
    let before = position.clone();
    assert_eq!(domain.allows_stand_pat(&position).unwrap(), Some(true));
    assert_eq!(calls.get(), 1);
    assert_eq!(domain.actions(&position).unwrap().len(), 41);
    assert_eq!(calls.get(), 42);
    assert_eq!(domain.allows_stand_pat(&position).unwrap(), Some(true));
    assert_eq!(calls.get(), 42);
    assert_eq!(position, before);
}
#[test]
fn a_losing_declaration_is_not_a_quiet_witness_for_forced_captures() {
    let (domain, position, _) = witness_game(false);
    assert_eq!(domain.allows_stand_pat(&position).unwrap(), Some(false));
    assert_eq!(domain.actions(&position).unwrap().len(), 40);
    assert!(!domain.quiescence(&position).unwrap().unwrap().stand_pat);
    assert_eq!(domain.allows_stand_pat(&position).unwrap(), Some(false));
}

#[test]
fn direct_moves_are_ordered_before_their_rules_execute() {
    use monumla_core::{ChoiceKind, EntityId};
    struct DeclaredDraw;
    impl OutcomeRule for DeclaredDraw {
        fn evaluate(&self, _: RuleContext<'_>) -> Result<Option<GameOutcome>, RuleError> {
            Ok(Some(GameOutcome::new("draw")))
        }
    }

    struct Moves {
        calls: Rc<std::cell::Cell<usize>>,
        lists: Rc<std::cell::Cell<usize>>,
        deferred: bool,
    }
    impl InteractionRules for Moves {
        fn summarize_choices(
            &self,
            _: &TurnSession,
        ) -> Result<Option<ChoiceSummary>, InteractionError> {
            Ok(self.deferred.then_some(ChoiceSummary {
                count: 2,
                quiet_move: true,
                tactical: true,
            }))
        }

        fn tactical_choices(
            &self,
            _: &TurnSession,
        ) -> Result<Option<Vec<ChoiceSpec>>, InteractionError> {
            Ok(self.deferred.then(|| {
                vec![ChoiceSpec::position(Position::new(1, 1))
                    .with_direct_move(EntityId::new(1), Some(EntityId::new(2)))]
            }))
        }

        fn choices(
            &self,
            _: &TurnSession,
            _: &StateMap,
        ) -> Result<Vec<ChoiceSpec>, InteractionError> {
            self.lists.set(self.lists.get() + 1);
            let mut quiet = ChoiceSpec::position(Position::new(1, 0));
            let mut capture = ChoiceSpec::position(Position::new(1, 1));
            if self.deferred {
                quiet = quiet.with_direct_move(EntityId::new(1), None);
                capture = capture.with_direct_move(EntityId::new(1), Some(EntityId::new(2)));
            }
            Ok(vec![quiet, capture])
        }

        fn apply_choice(
            &self,
            turn: &mut TurnSession,
            _: &mut StateMap,
            choice: &Choice,
        ) -> Result<InteractionFlow, InteractionError> {
            self.calls.set(self.calls.get() + 1);
            let ChoiceKind::SelectPosition { position } = choice.kind else {
                unreachable!()
            };
            turn.apply_step(RecordedAction::new("move"), |state| {
                if let Some(target) = state.entity_at(position)? {
                    state.remove_entity(target.id)?;
                }
                state.move_entity(EntityId::new(1), position)?;
                state.set_active_players(vec![PlayerId::new(2)])
            })?;
            Ok(InteractionFlow::FinishTurn)
        }
    }
    let (_, position, calls) = witness_game(true);
    let lists = Rc::new(std::cell::Cell::new(0));
    let make = |deferred, registry| {
        let calls = calls.clone();
        let lists = lists.clone();
        RuntimeDomain::new(registry, move |_| {
            Ok(Rc::new(Moves {
                calls: calls.clone(),
                lists: lists.clone(),
                deferred,
            }))
        })
    };
    let deferred = make(true, RuleRegistry::new());
    assert_eq!(deferred.allows_stand_pat(&position).unwrap(), Some(true));
    assert_eq!(lists.get(), 0);
    let actions = deferred.actions(&position).unwrap();
    assert_eq!(calls.get(), 0);
    assert_eq!(lists.get(), 1);

    let eager = make(false, RuleRegistry::new());
    let reference = eager.actions(&position).unwrap();
    assert_eq!(actions, reference);
    for (action, ordinary) in actions.iter().zip(&reference) {
        assert_eq!(
            deferred.action_priority(&position, action),
            eager.action_priority(&position, ordinary)
        );
        assert_eq!(
            deferred.can_reduce(&position, action),
            eager.can_reduce(&position, ordinary)
        );
        assert_eq!(
            deferred.play(&position, action).unwrap(),
            eager.play(&position, ordinary).unwrap()
        );
    }
    assert_eq!(calls.get(), 4);
    assert_eq!(
        deferred.quiescence(&position).unwrap().unwrap().actions,
        [actions[1].clone()]
    );

    let mut reordered = actions[1].clone();
    reordered.direct_move.as_mut().unwrap().choice = actions[0].direct_move.unwrap().choice;
    assert_eq!(
        deferred.play(&position, &reordered).unwrap(),
        eager.play(&position, &reference[1]).unwrap(),
    );

    let restricted = make(true, RuleRegistry::new());
    let full_lists = lists.get();
    let tactical = restricted.quiescence(&position).unwrap().unwrap();
    assert!(tactical.stand_pat);
    assert_eq!(tactical.actions, [reference[1].clone()]);
    let action = &tactical.actions[0];
    let resolved = restricted.play(&position, action).unwrap();
    assert_eq!(lists.get(), full_lists);
    let replayed = restricted
        .play(&position, &RuntimeAction::from(action.input.clone()))
        .unwrap();
    assert_eq!(resolved, replayed);
    assert_eq!(lists.get(), full_lists + 1);

    let mut registry = RuleRegistry::new();
    registry.register_outcome(DeclaredDraw);
    let ended = make(true, registry);
    assert!(ended.quiescence(&position).unwrap().is_none());
}

// Two routes can record identical metadata while producing different states;
// aliases can also produce the same state. Deduplicate only the latter.
struct Aliases;
impl InteractionRules for Aliases {
    fn choices(&self, _: &TurnSession, _: &StateMap) -> Result<Vec<ChoiceSpec>, InteractionError> {
        Ok(["one", "alias", "two"]
            .into_iter()
            .map(ChoiceSpec::option)
            .collect())
    }
    fn apply_choice(
        &self,
        turn: &mut TurnSession,
        _: &mut StateMap,
        choice: &Choice,
    ) -> Result<InteractionFlow, InteractionError> {
        let monumla_core::ChoiceKind::SelectOption { key } = &choice.kind else {
            unreachable!()
        };
        let value = if key == "two" { 2_u64 } else { 1 };
        turn.apply_step(RecordedAction::new("same-metadata"), |state| {
            state.ruleset_state.insert("value", value);
            Ok(())
        })?;
        Ok(InteractionFlow::FinishTurn)
    }
}
#[test]
fn duplicate_routes_preserve_distinct_states_even_with_identical_recorded_metadata() {
    let mut state = GameState::new(1, 1).unwrap();
    state
        .add_player(PlayerState::new(PlayerId::new(1)))
        .unwrap();
    state.set_active_players(vec![PlayerId::new(1)]).unwrap();
    let root = GameTimeline::new(state).unwrap();
    let domain = RuntimeDomain::new(RuleRegistry::new(), |_| Ok(Rc::new(Aliases)));
    let actions = domain.actions(&root).unwrap();
    assert_eq!(actions.len(), 2);
    let mut values = actions
        .iter()
        .map(|action| {
            domain
                .play(&root, action)
                .unwrap()
                .current()
                .ruleset_state
                .get("value")
                .unwrap()
                .as_u64()
                .unwrap()
        })
        .collect::<Vec<_>>();
    values.sort();
    assert_eq!(values, [1, 2]);
    assert!(!root.current().ruleset_state.contains_key("value"));
}

#[test]
fn ordering_keys_follow_replay_inputs_without_cached_turn_identity() {
    let (domain, position) = game();
    for cached in domain.actions(&position).unwrap() {
        let replay = RuntimeAction::from_input(cached.input.clone());
        assert!(cached.turn.is_some());
        assert!(replay.turn.is_none());
        assert_eq!(cached, replay);
        assert_eq!(domain.action_key(&cached), domain.action_key(&replay));
    }

    let input = |zero: f64, reverse: bool| {
        let mut nested = StateMap::new();
        nested.insert("zero", StateValue::F64(zero));
        let mut data = StateMap::new();
        if reverse {
            data.insert("nested", nested);
            data.insert("count", 7_u64);
        } else {
            data.insert("count", 7_u64);
            data.insert("nested", nested);
        }
        TurnInput {
            choices: [ChoiceInput {
                kind: monumla_core::ChoiceKind::SelectOption {
                    key: "a\"b\\c".to_owned(),
                },
                data,
            }]
            .into(),
        }
    };
    let left = RuntimeAction::from_input(input(0.0, false));
    let right = RuntimeAction::from_input(input(-0.0, true));
    assert_eq!(left, right);
    assert_eq!(domain.action_key(&left), domain.action_key(&right));

    let kinds = [
        monumla_core::ChoiceKind::SelectEntity {
            entity: monumla_core::EntityId::new(1),
        },
        monumla_core::ChoiceKind::SelectPosition {
            position: Position::new(1, 2),
        },
        monumla_core::ChoiceKind::SelectAbility {
            ability: monumla_core::AbilityId::new(1),
        },
        monumla_core::ChoiceKind::SelectOption {
            key: "1".to_owned(),
        },
        monumla_core::ChoiceKind::FinishTurn,
    ];
    let keys: HashSet<_> = kinds
        .into_iter()
        .map(|kind| {
            domain.action_key(&RuntimeAction::from_input(TurnInput {
                choices: [ChoiceInput {
                    kind,
                    data: StateMap::new(),
                }]
                .into(),
            }))
        })
        .collect();
    assert_eq!(keys.len(), 5);
    let mut reversed = left.clone();
    reversed.input.choices.push(ChoiceInput {
        kind: monumla_core::ChoiceKind::FinishTurn,
        data: StateMap::new(),
    });
    let forward = domain.action_key(&reversed);
    reversed.input.choices.reverse();
    assert_ne!(forward, domain.action_key(&reversed));
}
