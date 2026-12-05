//! Enumerate and deduplicate complete ordinary interaction turns.
use super::*;

struct Representatives {
    first: Arc<TurnSession>,
    alternatives: Vec<Arc<TurnSession>>,
}
fn same_outcome(a: &TurnSession, b: &TurnSession) -> bool {
    a.working == b.working
        && a.steps.len() == b.steps.len()
        && a.steps
            .iter()
            .zip(&b.steps)
            .all(|(x, y)| x.action.kind == y.action.kind && x.action.data == y.action.data)
}

fn deferred(
    choice: &monumla_core::Choice,
    key: u128,
    tactical_list: bool,
) -> Option<RuntimeAction> {
    let effects = choice.direct_move?;
    Some(RuntimeAction {
        input: TurnInput {
            choices: [ChoiceInput::from(choice)].into(),
        },
        position_key: Some(key),
        turn: None,
        direct_move: Some(DeferredMove {
            effects,
            choice: choice.id,
            tactical_list,
        }),
    })
}

impl RuntimeDomain {
    pub(super) fn enumerate(
        &self,
        position: &GameTimeline,
        finish: impl FnMut(RuntimeAction) -> Result<bool, InteractionError>,
    ) -> Result<(), InteractionError> {
        let prepared = self.prepared(position)?;
        self.enumerate_from(position, prepared.driver()?, false, finish)
    }

    pub(super) fn enumerate_from(
        &self,
        position: &GameTimeline,
        driver: &Driver,
        tactical_list: bool,
        mut finish: impl FnMut(RuntimeAction) -> Result<bool, InteractionError>,
    ) -> Result<(), InteractionError> {
        let key = position.semantic_digest();
        let is_presentation = |choice: &monumla_core::Choice| {
            choice.purpose == monumla_core::ChoicePurpose::Presentation
        };
        if driver
            .interaction()
            .choices
            .iter()
            .all(|choice| is_presentation(choice) || choice.direct_move.is_some())
        {
            for action in driver
                .interaction()
                .choices
                .iter()
                .filter(|choice| !is_presentation(choice))
                .filter_map(|choice| deferred(choice, key, tactical_list))
            {
                if !finish(action)? {
                    break;
                }
            }
            return Ok(());
        }

        let mut stack = vec![(driver.clone(), Vec::new())];
        let mut visited = HashSet::new();
        let mut outcomes: HashMap<u128, Representatives> = HashMap::new();
        while let Some((driver, path)) = stack.pop() {
            if path.len() > 128 {
                return Err(InteractionError::RuleViolation(
                    "Turn continuation exceeds the search safety limit".into(),
                ));
            }
            let steps: Vec<_> = driver
                .turn()
                .steps
                .iter()
                .map(|s| (&s.action.kind, &s.action.data))
                .collect();
            let draft_key = fingerprint(&(
                driver.turn().working.semantic_digest(),
                driver.draft(),
                steps,
            ));
            if !visited.insert(draft_key) {
                continue;
            }
            for choice in &driver.interaction().choices {
                if is_presentation(choice) {
                    continue;
                }
                if path.is_empty() {
                    if let Some(action) = deferred(choice, key, tactical_list) {
                        if !finish(action)? {
                            return Ok(());
                        }
                        continue;
                    }
                }
                let mut child = driver.clone();
                let mut choices = path.clone();
                choices.push(ChoiceInput::from(choice));
                child.choose(choice.id)?;
                if child.is_finished() {
                    let turn = child.into_turn()?;
                    let semantic: Vec<_> = turn
                        .steps
                        .iter()
                        .map(|step| (&step.action.kind, &step.action.data))
                        .collect();
                    // Most inputs have distinct recorded actions. Do not hash
                    // an entire speculative board just to discover that fact.
                    let action_key = fingerprint(&semantic);
                    if outcomes.get(&action_key).is_some_and(|seen| {
                        std::iter::once(&seen.first)
                            .chain(&seen.alternatives)
                            .any(|old| same_outcome(old, &turn))
                    }) {
                        continue;
                    }
                    let turn = Arc::new(turn);
                    match outcomes.entry(action_key) {
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            entry.insert(Representatives {
                                first: turn.clone(),
                                alternatives: Vec::new(),
                            });
                        }
                        std::collections::hash_map::Entry::Occupied(mut entry) => {
                            entry.get_mut().alternatives.push(turn.clone());
                        }
                    }
                    if !finish(RuntimeAction {
                        input: TurnInput {
                            choices: choices.into(),
                        },
                        position_key: Some(key),
                        turn: Some(turn),
                        direct_move: None,
                    })? {
                        return Ok(());
                    }
                } else {
                    stack.push((child, choices));
                }
            }
        }
        Ok(())
    }
    pub(super) fn losing_declaration(
        &self,
        position: &GameTimeline,
        action: &RuntimeAction,
    ) -> Result<bool, InteractionError> {
        if action.direct_move.is_some() {
            return Ok(false);
        }
        let turn = action
            .turn
            .as_ref()
            .expect("enumerated action has a cached turn");
        if turn.before.entities != turn.working.entities {
            return Ok(false);
        }
        let outcome = self
            .registry
            .outcome(RuleContext::from_turn(turn, Some(position.history())))
            .map_err(|e| InteractionError::RuleViolation(e.to_string()))?;
        Ok(outcome.is_some_and(|o| o.losers.contains(&turn.actor)))
    }
    pub(super) fn cache_actions(
        &self,
        position: &GameTimeline,
        key: u128,
        mut results: Vec<RuntimeAction>,
    ) -> Result<Rc<Vec<RuntimeAction>>, InteractionError> {
        // Immediate losing declarations (for example resignation) are dominated
        // when an ordinary legal continuation exists. This uses outcomes only.
        if results.iter().any(|action| action.direct_move.is_none()) {
            let mut losing = Vec::new();
            let mut live = Vec::new();
            for action in results {
                if self.losing_declaration(position, &action)? {
                    losing.push(action);
                } else {
                    live.push(action);
                }
            }
            results = if live.is_empty() { losing } else { live };
        }
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= 16
            || cache.values().map(|actions| actions.len()).sum::<usize>() + results.len() > 2048
        {
            cache.clear();
        }
        let results = Rc::new(results);
        cache.insert(key, results.clone());
        Ok(results)
    }
}
