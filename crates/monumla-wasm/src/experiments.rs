//! Native experiment host. Uses the same game construction, rules, and search as the web worker.
use super::*;
use crate::search::{AnalysisView, BestAction};
use monumla_search::{SearchDomain, SearchOptions};
use std::time::{Duration, Instant};

pub struct Session {
    game: GameHandle,
    domain: monumla_search::runtime::RuntimeDomain,
    memory: monumla_search::SearchMemory<
        monumla_search::runtime::RuntimeAction,
        monumla_core::PlayerId,
    >,
}
#[derive(Serialize)]
pub struct Probe {
    pub depth: u16,
    pub score: Option<i32>,
    pub nodes: u64,
    pub elapsed_ms: f64,
    pub stop_reason: String,
    pub principal_variation: Vec<String>,
}
#[derive(Serialize)]
pub struct Status {
    pub key: String,
    pub active: Vec<u32>,
    pub outcome: Option<GameOutcome>,
    pub plies: usize,
}
impl Session {
    pub fn new(ruleset: &str, pgn: Option<&str>) -> Result<Self, String> {
        Self::new_seeded(ruleset, pgn, 1)
    }
    pub fn new_seeded(ruleset: &str, pgn: Option<&str>, seed: usize) -> Result<Self, String> {
        let game = if let Some(pgn) = pgn {
            if ruleset != "chess" {
                return Err("PGN is a chess interchange format".into());
            }
            GameHandle {
                inner: Runtime::chess(ChessRuntime::from_pgn(pgn)?),
            }
        } else if ruleset == "battleship" {
            GameHandle {
                inner: Runtime::Rules(RulesRuntime::new(
                    Kind::Battleship,
                    monumla_games_battleship::initial_state(seed as u64),
                )?),
            }
        } else if let Some(config) = ruleset.strip_prefix("tictactoe:") {
            let (board, connect) = config
                .split_once(':')
                .ok_or("Use tictactoe:WIDTHxHEIGHT:CONNECT")?;
            let (width, height) = board.split_once('x').ok_or("Use WIDTHxHEIGHT")?;
            let config = monumla_games_tictactoe::Config::new(
                width.parse().map_err(string_error)?,
                height.parse().map_err(string_error)?,
                connect.parse().map_err(string_error)?,
            )
            .map_err(string_error)?;
            GameHandle {
                inner: Runtime::Rules(RulesRuntime::new(
                    Kind::TicTacToe,
                    monumla_games_tictactoe::initial_state(config).map_err(string_error)?,
                )?),
            }
        } else if ruleset == "go" || ruleset.starts_with("go:") {
            GameHandle {
                inner: Runtime::Go(GoRuntime::new(
                    GoConfig::aga(
                        ruleset
                            .strip_prefix("go:")
                            .map(|s| s.parse::<u16>())
                            .transpose()
                            .map_err(string_error)?
                            .unwrap_or(9),
                        GoScoring::Area,
                        0,
                    )
                    .map_err(js_error_string)?,
                )?),
            }
        } else {
            GameHandle::new_ruleset(ruleset)?
        };
        let domain = game.domain();
        Ok(Self {
            game,
            domain,
            memory: monumla_search::SearchMemory::new(16384),
        })
    }
    pub fn domain(&self) -> &monumla_search::runtime::RuntimeDomain {
        &self.domain
    }
    /// Profiling and dataset callers receive the active player's observation.
    pub fn search_observation(&self) -> Result<GameTimeline, String> {
        let actor = self
            .game
            .timeline()
            .current()
            .turn
            .active_players
            .first()
            .copied()
            .unwrap_or(monumla_core::PlayerId::new(1));
        self.domain
            .observation(self.game.timeline(), actor)
            .map_err(js_error_string)
    }
    pub fn status(&self) -> Result<Status, String> {
        Ok(Status {
            key: self.game.analysis_position_key(),
            active: self
                .game
                .timeline()
                .current()
                .turn
                .active_players
                .iter()
                .map(|p| p.get())
                .collect(),
            outcome: self
                .game
                .domain()
                .outcome(self.game.timeline())
                .map_err(js_error_string)?,
            plies: self.game.timeline().history().len(),
        })
    }
    pub fn analyze(
        &mut self,
        mut options: SearchOptions,
        time_ms: u64,
    ) -> Result<AnalysisView, String> {
        let start = Instant::now();
        options.late_move_reductions = true;
        self.game.analyze_position_cached(
            &self.domain,
            &mut self.memory,
            options,
            || time_ms > 0 && start.elapsed() >= Duration::from_millis(time_ms),
            |_| {},
            true,
        )
    }
    /// Diagnostic restricted-root search. Labels select ordinary legal actions;
    /// scoring and search are unchanged. Hidden-information games require sampling.
    pub fn probe(
        &self,
        label: &str,
        mut options: SearchOptions,
        time_ms: u64,
    ) -> Result<Probe, String> {
        if self.domain.has_hidden_information() {
            return Err(
                "Restricted-root perfect-information probes cannot inspect hidden games".into(),
            );
        }
        let root = self.search_observation()?;
        let mut selected = None;
        for action in self.domain.actions(&root).map_err(js_error_string)? {
            if self.game.action_label(&self.domain, &root, &action)? == label {
                if selected.is_some() {
                    return Err("Ambiguous action label".into());
                }
                selected = Some(action);
            }
        }
        let action = selected.ok_or("No legal action with that label")?;
        let perspective = *root.current().players.keys().next().ok_or("No players")?;
        options.late_move_reductions = true;
        let start = Instant::now();
        let result = monumla_search::analyze_action(
            &self.domain,
            &root,
            perspective,
            action,
            options,
            || time_ms > 0 && start.elapsed() >= Duration::from_millis(time_ms),
            |_| {},
        )
        .map_err(js_error_string)?;
        let mut position = root;
        let mut pv = Vec::new();
        for action in &result.principal_variation {
            let next = self
                .domain
                .play(&position, action)
                .map_err(js_error_string)?;
            let record = next
                .history()
                .previous_turn()
                .ok_or("Action did not finish a turn")?;
            pv.push(self.game.turn_label(&position, record)?);
            position = next;
        }
        Ok(Probe {
            depth: result.completed_depth,
            score: result.score,
            nodes: result.nodes,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.,
            stop_reason: format!("{:?}", result.stop_reason),
            principal_variation: pv,
        })
    }
    pub fn apply(&mut self, action: BestAction) -> Result<Status, String> {
        self.game.apply_analyzed_action(action)?;
        self.status()
    }
    /// Deterministic rule-generated opening, paired identically across versions.
    /// The runner checks keys to reject any rule/order incompatibility.
    pub fn opening(&mut self, seed: usize, plies: usize) -> Result<Status, String> {
        for ply in 0..plies {
            let domain = self.game.domain();
            if domain
                .outcome(self.game.timeline())
                .map_err(js_error_string)?
                .is_some()
            {
                break;
            }
            let actions = domain
                .actions(self.game.timeline())
                .map_err(js_error_string)?;
            if actions.is_empty() {
                break;
            }
            let index = seed
                .wrapping_mul(7919)
                .wrapping_add(ply.wrapping_mul(104729))
                % actions.len();
            let mut chosen = None;
            for offset in 0..actions.len() {
                let action = &actions[(index + offset) % actions.len()];
                let next = domain
                    .play(self.game.timeline(), action)
                    .map_err(js_error_string)?;
                if domain.outcome(&next).map_err(js_error_string)?.is_none() {
                    chosen = Some(action.clone());
                    break;
                }
            }
            let Some(action) = chosen else {
                break;
            };
            self.game.apply_analyzed_action(BestAction {
                position_key: self.game.analysis_position_key(),
                action,
            })?;
        }
        self.status()
    }
}
fn js_error_string(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use monumla_search::SearchLimits;
    #[test]
    fn native_peers_replay_shared_actions_in_every_ruleset() {
        for ruleset in ["chess", "checkers", "checkers-international", "go"] {
            let mut a = Session::new(ruleset, None).unwrap();
            let mut b = Session::new(ruleset, None).unwrap();
            assert_eq!(a.opening(1, 2).unwrap().key, b.opening(1, 2).unwrap().key);
            let result = a
                .analyze(
                    SearchOptions {
                        limits: SearchLimits {
                            max_depth: 1,
                            max_nodes: Some(10000),
                        },
                        ..Default::default()
                    },
                    0,
                )
                .unwrap();
            let action = result.best_action.unwrap();
            assert_eq!(
                a.apply(action.clone()).unwrap().key,
                b.apply(action).unwrap().key
            );
        }
    }
}
