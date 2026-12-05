//! Alpha-beta/PVS traversal and move ordering.
use super::*;
use crate::ActionList;
use std::{cmp::Reverse, rc::Rc};

type OrderKey = Reverse<(bool, bool, i32, u8, u32)>;

enum OrderedActions<A> {
    Local(Vec<A>),
    Root(std::sync::Arc<Vec<A>>),
    Shared {
        actions: Rc<Vec<A>>,
        order: Vec<(OrderKey, usize)>,
    },
}
impl<A> OrderedActions<A> {
    fn len(&self) -> usize {
        match self {
            Self::Local(actions) => actions.len(),
            Self::Root(actions) => actions.len(),
            Self::Shared { order, .. } => order.len(),
        }
    }

    fn at(&self, index: usize) -> &A {
        match self {
            Self::Local(actions) => &actions[index],
            Self::Root(actions) => &actions[index],
            Self::Shared { actions, order } => &actions[order[index].1],
        }
    }
}

impl<D: SearchDomain, F: FnMut() -> bool> Context<'_, D, F> {
    pub(super) fn tick(&mut self, ply: u16) -> Result<(), Abort<D::Error>> {
        if (self.cancel)() {
            return Err(Abort::Stopped(StopReason::Cancelled));
        }
        if self
            .options
            .limits
            .max_nodes
            .is_some_and(|n| self.nodes >= n)
        {
            return Err(Abort::Stopped(StopReason::NodeLimit));
        }
        self.nodes += 1;
        self.statistics.selective_depth = self.statistics.selective_depth.max(ply);
        if self.options.report_partial && self.nodes & 255 == 0 && self.live.is_some() {
            self.notify();
        }
        Ok(())
    }
    pub(super) fn order(
        &self,
        position: &D::Position,
        actions: &mut [D::Action],
        preferred: Option<&D::Action>,
        cached: Option<&D::Action>,
        ply: u16,
    ) {
        actions
            .sort_by_cached_key(|action| self.order_key(position, action, preferred, cached, ply));
    }

    fn order_key(
        &self,
        position: &D::Position,
        action: &D::Action,
        preferred: Option<&D::Action>,
        cached: Option<&D::Action>,
        ply: u16,
    ) -> OrderKey {
        let priority = self.domain.action_priority(position, action);
        let killer = self.memory.killers[usize::from(ply)]
            .iter()
            .position(|a| a == action)
            .map_or(0, |i| 2 - i as u8);
        let history = self
            .domain
            .action_key(action)
            .and_then(|key| self.memory.history.get(&key))
            .copied()
            .unwrap_or(0);
        Reverse((
            preferred == Some(action),
            cached == Some(action),
            priority,
            killer,
            history,
        ))
    }
    fn record_cutoff(&mut self, action: &D::Action, ply: u16, depth: u16) {
        self.statistics.cutoffs += 1;
        let killers = &mut self.memory.killers[usize::from(ply)];
        if !killers.contains(action) {
            killers.insert(0, action.clone());
            killers.truncate(2);
        }
        if let Some(key) = self.domain.action_key(action) {
            if self.memory.history.len() >= 8192 && !self.memory.history.contains_key(&key) {
                self.memory.history.clear();
            }
            let count = self.memory.history.entry(key).or_default();
            *count = count.saturating_add(u32::from(depth).pow(2));
        }
    }
    pub(super) fn visit(
        &mut self,
        position: &D::Position,
        depth: u16,
        ply: u16,
        mut alpha: i32,
        mut beta: i32,
        preferred: &[D::Action],
    ) -> Result<Line<D::Action>, Abort<D::Error>> {
        if depth == 0 {
            return self.quiet(position, self.options.quiescence_depth, ply, alpha, beta);
        }
        self.tick(ply)?;
        let key = if ply == 0 && (!self.excluded_root.is_empty() || self.allowed_root.is_some()) {
            None
        } else {
            self.domain.position_key(position)
        };
        let cached = key.and_then(|key| self.memory.table.get(key));
        if let Some(entry) = cached {
            self.statistics.transposition_hits += 1;
            if entry.proven || entry.depth >= depth {
                let score = self.domain.score_from_cache(entry.score, ply);
                let usable = match entry.bound {
                    Bound::Exact => true,
                    Bound::Lower => score >= beta,
                    Bound::Upper => score <= alpha,
                };
                if usable {
                    let line = Line {
                        score,
                        actions: entry.line.clone(),
                        terminal: false,
                        proven: entry.proven,
                    };
                    if ply == 0 {
                        let bound = match entry.bound {
                            Bound::Exact => ScoreBound::Exact,
                            Bound::Lower => ScoreBound::Lower,
                            Bound::Upper => ScoreBound::Upper,
                        };
                        self.root_result(depth, 0, 0, &line, bound);
                    }
                    return Ok(line);
                }
            }
        }
        if let Some(score) = self
            .domain
            .terminal_score_at_ply(position, self.perspective, ply)?
        {
            return Ok(Line {
                score,
                actions: ActionPath::new(),
                terminal: true,
                proven: true,
            });
        }
        let role = self.domain.role(position, self.perspective)?;
        let original_alpha = alpha;
        let original_beta = beta;
        let root_key = if ply == 0 {
            self.domain.position_key(position)
        } else {
            None
        };
        let resumed = self
            .memory
            .frontier
            .as_ref()
            .filter(|f| {
                Some(f.key) == root_key
                    && f.depth == depth
                    && f.window == (alpha, beta)
                    && f.excluded == self.excluded_root
                    && f.allowed == self.allowed_root
            })
            .cloned();
        let (actions, next, mut best) = if let Some(frontier) = resumed {
            alpha = frontier.alpha;
            beta = frontier.beta;
            let best = frontier.best;
            if let Some(line) = &best {
                self.root_result(
                    depth,
                    frontier.next,
                    frontier.actions.len(),
                    line,
                    ScoreBound::Estimate,
                );
            }
            (OrderedActions::Root(frontier.actions), frontier.next, best)
        } else if ply != 0 {
            let preferred = preferred.first();
            let cached = cached.and_then(|e| e.line.first());
            let actions = match self.domain.action_list(position)? {
                ActionList::Owned(mut actions) => {
                    self.order(position, &mut actions, preferred, cached, ply);
                    OrderedActions::Local(actions)
                }
                ActionList::Shared(actions) => {
                    let mut order: Vec<_> = actions
                        .iter()
                        .enumerate()
                        .map(|(index, action)| {
                            (
                                self.order_key(position, action, preferred, cached, ply),
                                index,
                            )
                        })
                        .collect();
                    // The original index preserves rule order within equal keys.
                    order.sort_unstable();
                    OrderedActions::Shared { actions, order }
                }
            };
            (actions, 0, None)
        } else {
            let mut actions = self.domain.actions(position)?;
            actions.retain(|a| {
                !self.excluded_root.contains(a)
                    && self
                        .allowed_root
                        .as_ref()
                        .map_or(true, |allowed| allowed.contains(a))
            });
            self.order(
                position,
                &mut actions,
                preferred.first(),
                cached.and_then(|e| e.line.first()),
                ply,
            );
            (
                if root_key.is_some() {
                    OrderedActions::Root(std::sync::Arc::new(actions))
                } else {
                    OrderedActions::Local(actions)
                },
                0,
                None,
            )
        };
        if actions.len() == 0 {
            return Err(Abort::Error(SearchError::NoActions));
        }
        let forced = actions.len() == 1;
        let mut action_context = if forced {
            None
        } else {
            self.domain.retain_action_context(position)
        };
        if ply == 0
            && self.excluded_root.is_empty()
            && self.options.decision_policy == DecisionPolicy::BestAvailable
        {
            self.emergency = best
                .as_ref()
                .and_then(|line| line.actions.first())
                .or_else(|| Some(actions.at(0)))
                .cloned();
        }
        let root_total = actions.len();
        let mut root_done = next;
        let mut all_proven = best.as_ref().map_or(true, |line| line.proven);
        for index in next..root_total {
            let action = actions.at(index);
            if ply == 0 {
                self.root_started(depth, root_total, index, action);
            }
            let child = self.domain.play(position, action)?;
            if !forced && action_context.is_none() {
                action_context = self.domain.retain_action_context(position);
            }
            let follow = if preferred.first() == Some(action) {
                &preferred[1..]
            } else {
                &[]
            };
            let probe = self.options.principal_variation_search
                && best.is_some()
                && i64::from(beta) - i64::from(alpha) > 1;
            let (a, b) = if probe {
                match role {
                    NodeRole::Maximize => (alpha, alpha.saturating_add(1)),
                    NodeRole::Minimize => (beta.saturating_sub(1), beta),
                }
            } else {
                (alpha, beta)
            };
            let reduced = self.options.late_move_reductions
                && ply > 0
                && depth >= 3
                && index >= 4
                && !forced
                && follow.is_empty()
                && i64::from(b) - i64::from(a) == 1
                && self.domain.can_reduce(position, action);
            let mut line = self.visit(
                &child,
                depth - 1 - u16::from(reduced),
                ply + 1,
                a,
                b,
                follow,
            )?;
            let improves_bound = match role {
                NodeRole::Maximize => line.score > alpha,
                NodeRole::Minimize => line.score < beta,
            };
            // A completed full-depth probe can prove that this root choice is
            // better even if its subsequent exact-window re-search is stopped.
            // Retain the action for play, without publishing its bound as an
            // exact evaluation or replacing a completed analysis iteration.
            if ply == 0
                && self.excluded_root.is_empty()
                && improves_bound
                && self.options.decision_policy == DecisionPolicy::BestAvailable
            {
                self.emergency = Some(action.clone());
            }
            if reduced && improves_bound {
                self.statistics.researches += 1;
                line = self.visit(&child, depth - 1, ply + 1, a, b, follow)?;
            }
            if probe && line.score > alpha && line.score < beta {
                self.statistics.researches += 1;
                line = self.visit(&child, depth - 1, ply + 1, alpha, beta, follow)?;
            }
            all_proven &= line.proven;
            let improves = best.as_ref().map_or(true, |best| match role {
                NodeRole::Maximize => line.score > best.score,
                NodeRole::Minimize => line.score < best.score,
            });
            if improves {
                if ply == 0
                    && self.excluded_root.is_empty()
                    && self.options.decision_policy == DecisionPolicy::BestAvailable
                {
                    self.emergency = Some(action.clone());
                }
                best = Some(Line {
                    score: line.score,
                    actions: line.actions.prepend(action.clone()),
                    terminal: false,
                    proven: all_proven,
                });
            }
            // Keep the proof for the whole explored prefix when resuming a root,
            // including siblings that did not replace the principal variation.
            best.as_mut().unwrap().proven = all_proven;
            if ply == 0 {
                root_done = index + 1;
                if improves && self.options.report_partial {
                    let line = best.as_ref().unwrap();
                    let bound = match role {
                        NodeRole::Maximize if line.score > original_alpha => ScoreBound::Lower,
                        NodeRole::Minimize if line.score < original_beta => ScoreBound::Upper,
                        _ => ScoreBound::Estimate,
                    };
                    let line = Line {
                        score: line.score,
                        actions: line.actions.clone(),
                        terminal: false,
                        proven: all_proven,
                    };
                    self.root_result(depth, root_done, root_total, &line, bound);
                }
            }
            let score = best.as_ref().expect("one action evaluated").score;
            match role {
                NodeRole::Maximize => alpha = alpha.max(score),
                NodeRole::Minimize => beta = beta.min(score),
            }
            if let Some(key) = root_key {
                self.memory.frontier = Some(crate::memory::RootFrontier {
                    key,
                    depth,
                    window: (original_alpha, original_beta),
                    excluded: self.excluded_root.clone(),
                    allowed: self.allowed_root.clone(),
                    actions: match &actions {
                        OrderedActions::Root(v) => v.clone(),
                        _ => unreachable!(),
                    },
                    next: index + 1,
                    best: best.clone(),
                    alpha,
                    beta,
                });
            }
            if alpha >= beta {
                self.record_cutoff(action, ply, depth);
                break;
            }
        }
        let best = best.expect("nonempty actions");
        if root_key.is_some() {
            self.memory.frontier = None;
        }
        if ply == 0 {
            let bound = if best.score <= original_alpha {
                ScoreBound::Upper
            } else if best.score >= original_beta {
                ScoreBound::Lower
            } else {
                ScoreBound::Exact
            };
            self.root_result(depth, root_done, root_total, &best, bound);
        }

        if let Some(key) = key {
            let bound = if best.score <= original_alpha {
                Bound::Upper
            } else if best.score >= original_beta {
                Bound::Lower
            } else {
                Bound::Exact
            };
            self.memory.table.store(Entry {
                key,
                depth,
                score: self.domain.score_to_cache(best.score, ply),
                bound,
                proven: best.proven,
                line: best.actions.clone(),
                generation: self.generation,
            });
        }
        Ok(best)
    }
}
