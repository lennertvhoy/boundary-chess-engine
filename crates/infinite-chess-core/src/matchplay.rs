//! Bounded match harness for comparing engine profiles.
//!
//! This module plays two engine configurations against each other inside a
//! finite analysis window. It is explicitly **not** a full chess engine:
//! * moves are window-bounded,
//! * special rules (castling, en passant, promotion) are deferred,
//! * terminal states are labelled as bounded conditions, not checkmate.

use crate::coord::AnalysisWindow;
use crate::evaluation::EvaluationMode;
use crate::learned_eval::LearnedEvaluator;
use crate::piece::{Color, opposite};
use crate::position::{CandidateMove, Position};
use crate::pseudo_legal::{MoveGenOptions, is_check, legal_moves_for_side};
use crate::search::{SearchConfig, search};
use crate::transposition_table::position_key;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

/// Named engine profile for match play.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EngineProfile {
    MaterialOnlyDepth1,
    TopologyDepth1,
    CombinedDepth2,
    CombinedDepth2Q,
    CombinedDepth2NoTt,
    CombinedDepth2NoOrdering,
    IterativeDepth3Budgeted,
    LearnedDepth1,
    LearnedDepth2,
    LearnedDepth2Q,
    LearnedIterativeDepth3Budgeted,
}

impl EngineProfile {
    /// Human-readable profile identifier.
    pub fn name(&self) -> &'static str {
        match self {
            EngineProfile::MaterialOnlyDepth1 => "material_only_depth1",
            EngineProfile::TopologyDepth1 => "topology_depth1",
            EngineProfile::CombinedDepth2 => "combined_depth2",
            EngineProfile::CombinedDepth2Q => "combined_depth2_q",
            EngineProfile::CombinedDepth2NoTt => "combined_depth2_no_tt",
            EngineProfile::CombinedDepth2NoOrdering => "combined_depth2_no_ordering",
            EngineProfile::IterativeDepth3Budgeted => "iterative_depth3_budgeted",
            EngineProfile::LearnedDepth1 => "learned_depth1",
            EngineProfile::LearnedDepth2 => "learned_depth2",
            EngineProfile::LearnedDepth2Q => "learned_depth2_q",
            EngineProfile::LearnedIterativeDepth3Budgeted => "learned_iterative_depth3_budgeted",
        }
    }

    /// Build a `SearchConfig` that reflects this profile's architecture.
    ///
    /// `node_budget` is left to the match harness; profiles do not silently
    /// override the global budget unless explicitly requested by the caller.
    pub fn to_search_config(
        &self,
        window: AnalysisWindow,
        move_cap: usize,
        node_budget: Option<u64>,
        learned_evaluator: Option<Arc<LearnedEvaluator>>,
    ) -> anyhow::Result<SearchConfig> {
        match self {
            EngineProfile::MaterialOnlyDepth1 => Ok(SearchConfig {
                analysis_window: window,
                depth: 1,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::MaterialOnly,
                iterative_deepening: false,
                max_depth: 1,
                node_budget,
                enable_move_ordering: false,
                enable_tt: false,
                enable_quiescence: false,
                q_depth: 0,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),
            EngineProfile::TopologyDepth1 => Ok(SearchConfig {
                analysis_window: window,
                depth: 1,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::TopologyOnly,
                iterative_deepening: false,
                max_depth: 1,
                node_budget,
                enable_move_ordering: false,
                enable_tt: false,
                enable_quiescence: false,
                q_depth: 0,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),
            EngineProfile::CombinedDepth2 => Ok(SearchConfig {
                analysis_window: window,
                depth: 2,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 2,
                node_budget,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: false,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),
            EngineProfile::CombinedDepth2Q => Ok(SearchConfig {
                analysis_window: window,
                depth: 2,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 2,
                node_budget,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: true,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),
            EngineProfile::CombinedDepth2NoTt => Ok(SearchConfig {
                analysis_window: window,
                depth: 2,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 2,
                node_budget,
                enable_move_ordering: true,
                enable_tt: false,
                enable_quiescence: false,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),
            EngineProfile::CombinedDepth2NoOrdering => Ok(SearchConfig {
                analysis_window: window,
                depth: 2,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 2,
                node_budget,
                enable_move_ordering: false,
                enable_tt: true,
                enable_quiescence: false,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),
            EngineProfile::IterativeDepth3Budgeted => Ok(SearchConfig {
                analysis_window: window,
                depth: 3,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: true,
                max_depth: 3,
                node_budget,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: true,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            }),

            EngineProfile::LearnedDepth1 => Ok(SearchConfig {
                analysis_window: window,
                depth: 1,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 1,
                node_budget,
                enable_move_ordering: false,
                enable_tt: false,
                enable_quiescence: false,
                q_depth: 0,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: Some(learned_evaluator.clone().ok_or_else(|| {
                    anyhow::anyhow!(
                        "Profile '{}' requires a learned evaluator model",
                        self.name()
                    )
                })?),
                enable_symbolic_events: false,
            }),

            EngineProfile::LearnedDepth2 => Ok(SearchConfig {
                analysis_window: window,
                depth: 2,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 2,
                node_budget,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: false,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: Some(learned_evaluator.clone().ok_or_else(|| {
                    anyhow::anyhow!(
                        "Profile '{}' requires a learned evaluator model",
                        self.name()
                    )
                })?),
                enable_symbolic_events: false,
            }),

            EngineProfile::LearnedDepth2Q => Ok(SearchConfig {
                analysis_window: window,
                depth: 2,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: false,
                max_depth: 2,
                node_budget,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: true,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: Some(learned_evaluator.clone().ok_or_else(|| {
                    anyhow::anyhow!(
                        "Profile '{}' requires a learned evaluator model",
                        self.name()
                    )
                })?),
                enable_symbolic_events: false,
            }),

            EngineProfile::LearnedIterativeDepth3Budgeted => Ok(SearchConfig {
                analysis_window: window,
                depth: 3,
                move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: EvaluationMode::Combined,
                iterative_deepening: true,
                max_depth: 3,
                node_budget,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: true,
                q_depth: 2,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: Some(learned_evaluator.clone().ok_or_else(|| {
                    anyhow::anyhow!(
                        "Profile '{}' requires a learned evaluator model",
                        self.name()
                    )
                })?),
                enable_symbolic_events: false,
            }),
        }
    }
}

/// Configuration for a single bounded match.
#[derive(Clone, Debug)]
pub struct MatchConfig {
    pub white: EngineProfile,
    pub black: EngineProfile,
    pub side_to_move: Color,
    pub max_plies: u32,
    pub window: AnalysisWindow,
    pub move_cap: usize,
    /// Global hard cap over main-search and quiescence work across all plies.
    pub node_budget: u64,
    pub learned_evaluator: Option<Arc<LearnedEvaluator>>,
}

/// Conservative result category. No win/loss/checkmate language.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MatchResultCategory {
    WhiteBoundedAdvantage,
    BlackBoundedAdvantage,
    BoundedDraw,
    MaxPliesReached,
    InvalidFixture,
    BudgetExceeded,
    BoundedUnknown,
}

/// Record of one ply in a match.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchTurnRecord {
    pub ply: u32,
    pub side: Color,
    pub best_move: Option<CandidateMove>,
    pub score: i32,
    /// Main-search nodes; quiescence work is reported separately below.
    pub nodes_searched: u64,
    pub q_nodes: u64,
    pub elapsed_ms: u128,
    pub warnings: Vec<String>,
}

/// Outcome of a bounded match.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchResult {
    pub fixture_id: String,
    pub fixture_name: String,
    pub white_profile: String,
    pub black_profile: String,
    pub category: MatchResultCategory,
    pub moves: Vec<MatchTurnRecord>,
    /// Main-search nodes accumulated across turns.
    pub total_nodes: u64,
    /// Quiescence nodes accumulated across turns.
    pub total_q_nodes: u64,
    /// `total_nodes + total_q_nodes`, bounded by [`MatchConfig::node_budget`].
    pub total_work_units: u64,
    pub total_time_ms: u128,
    pub stop_reason: String,
    pub warnings: Vec<String>,
    pub budget_hit: bool,
    pub move_cap_hit: bool,
}

/// Play a bounded match between two engine profiles.
///
/// The match advances the position by applying each side's selected move until
/// a terminal condition is reached or `max_plies` is exhausted. All terminal
/// states use bounded language; no checkmate or true win/loss is claimed.
pub fn play_match(
    fixture_id: &str,
    fixture_name: &str,
    position: &Position,
    config: &MatchConfig,
) -> anyhow::Result<MatchResult> {
    // Validate fixture: both sides must have a king.
    if position.find_king(Color::White).is_err() || position.find_king(Color::Black).is_err() {
        return Ok(MatchResult {
            fixture_id: fixture_id.to_string(),
            fixture_name: fixture_name.to_string(),
            white_profile: config.white.name().to_string(),
            black_profile: config.black.name().to_string(),
            category: MatchResultCategory::InvalidFixture,
            moves: vec![],
            total_nodes: 0,
            total_q_nodes: 0,
            total_work_units: 0,
            total_time_ms: 0,
            stop_reason: "missing_king".to_string(),
            warnings: vec!["Fixture is missing a king.".to_string()],
            budget_hit: false,
            move_cap_hit: false,
        });
    }

    let mut state = position.clone();
    let mut side = config.side_to_move;
    let mut moves = Vec::new();
    let mut total_nodes = 0u64;
    let mut total_q_nodes = 0u64;
    let mut total_time = std::time::Duration::ZERO;
    let mut budget_hit = false;
    let mut move_cap_hit = false;
    let mut warnings = Vec::new();
    let mut seen_hashes = HashSet::new();
    // Match repetition detection does not depend on search settings.
    let config_hash = 0u64;

    for ply in 1..=config.max_plies {
        let legal = legal_moves_for_side(&state, side, MoveGenOptions::new(config.window));

        if legal.is_empty() {
            let category = if is_check(&state, side) {
                match side {
                    Color::White => MatchResultCategory::BlackBoundedAdvantage,
                    Color::Black => MatchResultCategory::WhiteBoundedAdvantage,
                }
            } else {
                MatchResultCategory::BoundedDraw
            };
            let stop_reason = if category == MatchResultCategory::BoundedDraw {
                "bounded_no_legal_moves"
            } else {
                "bounded_trapped_king"
            };
            return Ok(MatchResult {
                fixture_id: fixture_id.to_string(),
                fixture_name: fixture_name.to_string(),
                white_profile: config.white.name().to_string(),
                black_profile: config.black.name().to_string(),
                category,
                moves,
                total_nodes,
                total_q_nodes,
                total_work_units: total_nodes.saturating_add(total_q_nodes),
                total_time_ms: total_time.as_millis(),
                stop_reason: stop_reason.to_string(),
                warnings,
                budget_hit,
                move_cap_hit,
            });
        }

        let profile = match side {
            Color::White => config.white,
            Color::Black => config.black,
        };
        let total_work_units = total_nodes.saturating_add(total_q_nodes);
        if total_work_units >= config.node_budget {
            budget_hit = true;
            warnings.push(format!(
                "Global search-work budget {} exhausted before ply {} (main nodes={}, quiescence nodes={}).",
                config.node_budget, ply, total_nodes, total_q_nodes
            ));
            return Ok(MatchResult {
                fixture_id: fixture_id.to_string(),
                fixture_name: fixture_name.to_string(),
                white_profile: config.white.name().to_string(),
                black_profile: config.black.name().to_string(),
                category: MatchResultCategory::BudgetExceeded,
                moves,
                total_nodes,
                total_q_nodes,
                total_work_units,
                total_time_ms: total_time.as_millis(),
                stop_reason: "node_budget_exceeded".to_string(),
                warnings,
                budget_hit,
                move_cap_hit,
            });
        }
        let remaining_budget = config.node_budget.saturating_sub(total_work_units);
        let search_config = profile.to_search_config(
            config.window,
            config.move_cap,
            Some(remaining_budget),
            config.learned_evaluator.clone(),
        )?;

        let started = Instant::now();
        let search_result = search(&state, side, search_config)
            .map_err(|error| anyhow::anyhow!("search failed at ply {}: {}", ply, error))?;
        let elapsed = started.elapsed();

        total_nodes += search_result.nodes_searched;
        total_q_nodes += search_result.q_nodes;
        total_time += elapsed;
        if search_result.move_cap_hit {
            move_cap_hit = true;
        }

        let total_work_units = total_nodes.saturating_add(total_q_nodes);
        if search_result.budget_exhausted {
            budget_hit = true;
            warnings.push(format!(
                "Global search-work budget {} exhausted at ply {} (main nodes={}, quiescence nodes={}).",
                config.node_budget, ply, total_nodes, total_q_nodes
            ));
            return Ok(MatchResult {
                fixture_id: fixture_id.to_string(),
                fixture_name: fixture_name.to_string(),
                white_profile: config.white.name().to_string(),
                black_profile: config.black.name().to_string(),
                category: MatchResultCategory::BudgetExceeded,
                moves,
                total_nodes,
                total_q_nodes,
                total_work_units,
                total_time_ms: total_time.as_millis(),
                stop_reason: "node_budget_exceeded".to_string(),
                warnings,
                budget_hit,
                move_cap_hit,
            });
        }

        let best = search_result.best_move.clone();
        if best.is_none() {
            warnings.push(format!("Search returned no move at ply {}.", ply));
            return Ok(MatchResult {
                fixture_id: fixture_id.to_string(),
                fixture_name: fixture_name.to_string(),
                white_profile: config.white.name().to_string(),
                black_profile: config.black.name().to_string(),
                category: MatchResultCategory::BoundedUnknown,
                moves,
                total_nodes,
                total_q_nodes,
                total_work_units,
                total_time_ms: total_time.as_millis(),
                stop_reason: "search_returned_no_move".to_string(),
                warnings,
                budget_hit,
                move_cap_hit,
            });
        }

        let chosen = best.unwrap();
        let applied = state.apply_candidate_move(&chosen, side);
        if !applied.semilegal {
            warnings.push(format!(
                "Search-selected move {} is not semilegal: {}",
                chosen.label(),
                applied.warnings.join("; ")
            ));
            return Ok(MatchResult {
                fixture_id: fixture_id.to_string(),
                fixture_name: fixture_name.to_string(),
                white_profile: config.white.name().to_string(),
                black_profile: config.black.name().to_string(),
                category: MatchResultCategory::BoundedUnknown,
                moves,
                total_nodes,
                total_q_nodes,
                total_work_units,
                total_time_ms: total_time.as_millis(),
                stop_reason: "illegal_search_move".to_string(),
                warnings,
                budget_hit,
                move_cap_hit,
            });
        }

        // Repetition detection: hash the resulting position with the side to move.
        let hash = position_key(&applied.position, opposite(side), config_hash);
        if !seen_hashes.insert(hash) {
            return Ok(MatchResult {
                fixture_id: fixture_id.to_string(),
                fixture_name: fixture_name.to_string(),
                white_profile: config.white.name().to_string(),
                black_profile: config.black.name().to_string(),
                category: MatchResultCategory::BoundedDraw,
                moves,
                total_nodes,
                total_q_nodes,
                total_work_units,
                total_time_ms: total_time.as_millis(),
                stop_reason: "repeated_position".to_string(),
                warnings,
                budget_hit,
                move_cap_hit,
            });
        }

        moves.push(MatchTurnRecord {
            ply,
            side,
            best_move: Some(chosen.clone()),
            score: search_result.score,
            nodes_searched: search_result.nodes_searched,
            q_nodes: search_result.q_nodes,
            elapsed_ms: elapsed.as_millis(),
            warnings: search_result.warnings,
        });

        state = applied.position;
        side = opposite(side);
    }

    Ok(MatchResult {
        fixture_id: fixture_id.to_string(),
        fixture_name: fixture_name.to_string(),
        white_profile: config.white.name().to_string(),
        black_profile: config.black.name().to_string(),
        category: MatchResultCategory::MaxPliesReached,
        moves,
        total_nodes,
        total_q_nodes,
        total_work_units: total_nodes.saturating_add(total_q_nodes),
        total_time_ms: total_time.as_millis(),
        stop_reason: "max_plies_reached".to_string(),
        warnings,
        budget_hit,
        move_cap_hit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learned_eval::test_helpers::write_tiny_model;

    #[test]
    fn profile_names_are_unique() {
        let names = [
            EngineProfile::MaterialOnlyDepth1.name(),
            EngineProfile::TopologyDepth1.name(),
            EngineProfile::CombinedDepth2.name(),
            EngineProfile::CombinedDepth2Q.name(),
            EngineProfile::CombinedDepth2NoTt.name(),
            EngineProfile::CombinedDepth2NoOrdering.name(),
            EngineProfile::IterativeDepth3Budgeted.name(),
            EngineProfile::LearnedDepth1.name(),
            EngineProfile::LearnedDepth2.name(),
            EngineProfile::LearnedDepth2Q.name(),
            EngineProfile::LearnedIterativeDepth3Budgeted.name(),
        ];
        let unique: std::collections::HashSet<_> = names.iter().cloned().collect();
        assert_eq!(names.len(), unique.len());
    }

    #[test]
    fn material_profile_uses_depth_one() {
        use crate::coord::{coord, window_around};
        let window = window_around(coord(0, 0), 4).unwrap();
        let config = EngineProfile::MaterialOnlyDepth1
            .to_search_config(window, 50, None, None)
            .unwrap();
        assert_eq!(config.depth, 1);
        assert_eq!(config.evaluation_mode, EvaluationMode::MaterialOnly);
        assert!(!config.enable_tt);
        assert!(!config.enable_move_ordering);
    }

    #[test]
    fn iterative_profile_uses_iterative_deepening() {
        use crate::coord::{coord, window_around};
        let window = window_around(coord(0, 0), 4).unwrap();
        let config = EngineProfile::IterativeDepth3Budgeted
            .to_search_config(window, 50, None, None)
            .unwrap();
        assert!(config.iterative_deepening);
        assert_eq!(config.max_depth, 3);
    }

    #[test]
    fn match_stops_at_max_plies() {
        use crate::coord::{coord, window_around};
        use crate::piece::{Piece, PieceType};
        use crate::position::Position;
        // Kings are close enough that both have legal moves inside the window.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let config = MatchConfig {
            white: EngineProfile::MaterialOnlyDepth1,
            black: EngineProfile::MaterialOnlyDepth1,
            side_to_move: Color::White,
            max_plies: 3,
            window,
            move_cap: 50,
            node_budget: 1_000_000,
            learned_evaluator: None,
        };
        let result = play_match("test", "kings close", &position, &config).unwrap();
        assert_eq!(result.category, MatchResultCategory::MaxPliesReached);
        assert_eq!(result.moves.len(), 3);
    }

    #[test]
    fn deterministic_match_from_simple_fixture() {
        use crate::coord::{coord, window_around};
        use crate::piece::{Piece, PieceType};
        use crate::position::Position;
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 2).unwrap();
        let config = MatchConfig {
            white: EngineProfile::MaterialOnlyDepth1,
            black: EngineProfile::MaterialOnlyDepth1,
            side_to_move: Color::White,
            max_plies: 5,
            window,
            move_cap: 50,
            node_budget: 1_000_000,
            learned_evaluator: None,
        };
        let result1 = play_match("test", "deterministic", &position, &config).unwrap();
        let result2 = play_match("test", "deterministic", &position, &config).unwrap();
        assert_eq!(result1.moves.len(), result2.moves.len());
        for (a, b) in result1.moves.iter().zip(result2.moves.iter()) {
            assert_eq!(
                a.best_move.as_ref().map(|m| m.to),
                b.best_move.as_ref().map(|m| m.to)
            );
        }
    }

    #[test]
    fn missing_king_returns_invalid_fixture() {
        use crate::coord::{coord, window_around};
        use crate::piece::{Piece, PieceType};
        use crate::position::Position;
        let position = Position::new([(
            coord(0, 0),
            Piece {
                piece_type: PieceType::King,
                color: Color::Black,
            },
        )]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let config = MatchConfig {
            white: EngineProfile::MaterialOnlyDepth1,
            black: EngineProfile::MaterialOnlyDepth1,
            side_to_move: Color::White,
            max_plies: 5,
            window,
            move_cap: 50,
            node_budget: 1_000_000,
            learned_evaluator: None,
        };
        let result = play_match("test", "missing king", &position, &config).unwrap();
        assert_eq!(result.category, MatchResultCategory::InvalidFixture);
    }

    #[test]
    fn repetition_detection_completes_without_panic() {
        use crate::coord::{coord, window_around};
        use crate::piece::{Piece, PieceType};
        use crate::position::Position;
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 3).unwrap();
        let config = MatchConfig {
            white: EngineProfile::TopologyDepth1,
            black: EngineProfile::TopologyDepth1,
            side_to_move: Color::White,
            max_plies: 10,
            window,
            move_cap: 50,
            node_budget: 1_000_000,
            learned_evaluator: None,
        };
        let result = play_match("test", "repetition", &position, &config).unwrap();
        assert!(
            result.category == MatchResultCategory::MaxPliesReached
                || result.category == MatchResultCategory::BoundedDraw,
            "unexpected category {:?}",
            result.category
        );
    }

    #[test]
    fn learned_profile_requires_model() {
        use crate::coord::{coord, window_around};
        let window = window_around(coord(0, 0), 4).unwrap();
        let result = EngineProfile::LearnedDepth2.to_search_config(window, 50, None, None);
        assert!(result.is_err());

        let temp_dir = tempfile::tempdir().unwrap();
        let model_path = temp_dir.path().join("model.json");
        write_tiny_model(&model_path);
        let evaluator = crate::learned_eval::LearnedEvaluator::from_file(&model_path).unwrap();

        let config = EngineProfile::LearnedDepth2
            .to_search_config(window, 50, None, Some(Arc::new(evaluator)))
            .unwrap();
        assert!(config.learned_evaluator.is_some());
    }

    #[test]
    fn learned_profile_match_runs() {
        use crate::coord::{coord, window_around};
        use crate::piece::{Piece, PieceType};
        use crate::position::Position;
        let temp_dir = tempfile::tempdir().unwrap();
        let model_path = temp_dir.path().join("model.json");
        write_tiny_model(&model_path);
        let evaluator = crate::learned_eval::LearnedEvaluator::from_file(&model_path).unwrap();

        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(3, 3),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let config = MatchConfig {
            white: EngineProfile::LearnedDepth1,
            black: EngineProfile::MaterialOnlyDepth1,
            side_to_move: Color::White,
            max_plies: 5,
            window,
            move_cap: 50,
            node_budget: 1_000_000,
            learned_evaluator: Some(Arc::new(evaluator)),
        };
        let result = play_match("test", "learned profile", &position, &config).unwrap();
        assert!(
            !result.moves.is_empty(),
            "match should play at least one move"
        );
    }

    #[test]
    fn node_budget_is_enforced() {
        use crate::coord::{coord, window_around};
        use crate::piece::{Piece, PieceType};
        use crate::position::Position;
        // Close kings so the search actually visits nodes.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 3).unwrap();
        let config = MatchConfig {
            white: EngineProfile::CombinedDepth2Q,
            black: EngineProfile::CombinedDepth2Q,
            side_to_move: Color::White,
            max_plies: 20,
            window,
            move_cap: 50,
            node_budget: 5,
            learned_evaluator: None,
        };
        let result = play_match("test", "budget", &position, &config).unwrap();
        assert_eq!(result.category, MatchResultCategory::BudgetExceeded);
        assert!(result.budget_hit);
        assert!(result.total_work_units <= config.node_budget);
        assert_eq!(
            result.total_work_units,
            result.total_nodes + result.total_q_nodes
        );
    }
}
