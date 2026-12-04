//! Tactical horizon search with separate bound-aware caching.
use super::*;

impl<D: SearchDomain, F: FnMut() -> bool> Context<'_, D, F> {
    fn store_quiet(
        &mut self,
        key: Option<u128>,
        depth: u8,
        ply: u16,
        line: &Line<D::Action>,
        bound: Bound,
    ) {
        if let Some(key) = key {
            self.memory.quiet_table.store(Entry {
                key,
                depth: u16::from(depth),
                score: self.domain.score_to_cache(line.score, ply),
                bound,
                proven: line.proven,
                line: line.actions.clone(),
                generation: self.generation,
            });
        }
    }

    fn stand_pat_cutoff(
        &mut self,
        key: Option<u128>,
        depth: u8,
        ply: u16,
        score: i32,
        bound: Bound,
    ) -> Line<D::Action> {
        self.statistics.cutoffs += 1;
        let line = Line {
            score,
            actions: Vec::new(),
            terminal: false,
            proven: false,
        };
        self.store_quiet(key, depth, ply, &line, bound);
        line
    }

    pub(super) fn quiet(
        &mut self,
        position: &D::Position,
        depth: u8,
        ply: u16,
        mut alpha: i32,
        mut beta: i32,
    ) -> Result<Line<D::Action>, Abort<D::Error>> {
        self.tick(ply)?;
        self.statistics.quiescence_nodes += 1;
        if let Some(score) = self
            .domain
            .terminal_score_at_ply(position, self.perspective, ply)?
        {
            return Ok(Line {
                score,
                actions: Vec::new(),
                terminal: true,
                proven: true,
            });
        }
        let quiet_key = self
            .domain
            .position_key(position)
            .map(|key| fingerprint(&(key, depth)));
        if let Some(entry) = quiet_key.and_then(|key| self.memory.quiet_table.get(key)) {
            let score = self.domain.score_from_cache(entry.score, ply);
            if entry.depth == u16::from(depth)
                && match entry.bound {
                    Bound::Exact => true,
                    Bound::Lower => score >= beta,
                    Bound::Upper => score <= alpha,
                }
            {
                self.statistics.transposition_hits += 1;
                return Ok(Line {
                    score,
                    actions: entry.line.clone(),
                    terminal: false,
                    proven: entry.proven,
                });
            }
        }
        let original_alpha = alpha;
        let original_beta = beta;
        let role = if depth > 0 {
            Some(self.domain.role(position, self.perspective)?)
        } else {
            None
        };
        let evaluation = if let Some(role) = role {
            let (threshold, bound) = match role {
                NodeRole::Maximize => (beta, Bound::Lower),
                NodeRole::Minimize => (alpha, Bound::Upper),
            };
            if let Some(score) =
                self.domain
                    .stand_pat_bound(position, self.perspective, role, threshold)?
            {
                if self.domain.allows_stand_pat(position)? == Some(true) {
                    return Ok(self.stand_pat_cutoff(quiet_key, depth, ply, score, bound));
                }
            }
            let evaluation = self.domain.evaluate(position, self.perspective)?;
            let cutoff = match role {
                NodeRole::Maximize => evaluation >= threshold,
                NodeRole::Minimize => evaluation <= threshold,
            };
            if cutoff && self.domain.allows_stand_pat(position)? == Some(true) {
                return Ok(self.stand_pat_cutoff(quiet_key, depth, ply, evaluation, bound));
            }
            evaluation
        } else {
            self.domain.evaluate(position, self.perspective)?
        };
        let Some(mut tactical) = (if depth > 0 {
            self.domain.quiescence(position)?
        } else {
            None
        }) else {
            let line = Line {
                score: evaluation,
                actions: Vec::new(),
                terminal: false,
                proven: false,
            };
            self.store_quiet(quiet_key, depth, ply, &line, Bound::Exact);
            return Ok(line);
        };
        let role = role.expect("tactical continuation requires positive depth");
        let mut best = if tactical.stand_pat {
            Some(Line {
                score: evaluation,
                actions: Vec::new(),
                terminal: false,
                proven: false,
            })
        } else {
            None
        };
        if tactical.stand_pat {
            match role {
                NodeRole::Maximize => alpha = alpha.max(evaluation),
                NodeRole::Minimize => beta = beta.min(evaluation),
            }
            if alpha >= beta {
                self.statistics.cutoffs += 1;
                let line = best.unwrap();
                let bound = if line.score >= original_beta {
                    Bound::Lower
                } else {
                    Bound::Upper
                };
                self.store_quiet(quiet_key, depth, ply, &line, bound);
                return Ok(line);
            }
        } else if tactical.actions.is_empty() {
            return Err(Abort::Error(SearchError::NoActions));
        }
        self.order(position, &mut tactical.actions, None, None, ply);
        let siblings = tactical.actions.len() > 1;
        let mut action_context = if siblings {
            self.domain.retain_action_context(position)
        } else {
            None
        };
        let mut all_proven = !tactical.stand_pat;
        for action in tactical.actions {
            let child = self.domain.play(position, &action)?;
            if siblings && action_context.is_none() {
                action_context = self.domain.retain_action_context(position);
            }
            let line = self.quiet(&child, depth - 1, ply + 1, alpha, beta)?;
            all_proven &= line.proven;
            let improves = best.as_ref().map_or(true, |best| match role {
                NodeRole::Maximize => line.score > best.score,
                NodeRole::Minimize => line.score < best.score,
            });
            if improves {
                let mut actions = vec![action];
                actions.extend(line.actions);
                best = Some(Line {
                    score: line.score,
                    actions,
                    terminal: false,
                    proven: all_proven,
                });
            }
            let score = best.as_ref().unwrap().score;
            match role {
                NodeRole::Maximize => alpha = alpha.max(score),
                NodeRole::Minimize => beta = beta.min(score),
            }
            if alpha >= beta {
                self.statistics.cutoffs += 1;
                break;
            }
        }
        let mut best = best.expect("standing pat or tactical response");
        best.proven = all_proven;
        let bound = if best.score <= original_alpha {
            Bound::Upper
        } else if best.score >= original_beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        self.store_quiet(quiet_key, depth, ply, &best, bound);
        Ok(best)
    }
}
