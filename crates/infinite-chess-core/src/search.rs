//! Window-bounded, depth-limited negamax search over legal moves.
//!
//! This search is **not** a full chess engine. It is deliberately bounded:
//! * every generated move is constrained to the configured [`AnalysisWindow`],
//! * special rules (castling, en passant, promotion) are deferred,
//! * evaluation is heuristic and approximate,
//! * a move cap prevents combinatorial explosion.
//!
//! The purpose is to test whether king-escape topology recommendations survive
//! a single reply and material punishment.

use crate::coord::AnalysisWindow;
use crate::eval_cache::EvalCache;
use crate::evaluation::{EvaluationMode, effective_evaluation_mode, evaluate_position};
use crate::learned_eval::LearnedEvaluator;
use crate::move_cap::{MoveCapPolicy, apply_cap_policy};
use crate::ordering::{OrderingOptions, order_moves};
use crate::piece::{Color, opposite};
use crate::position::{CandidateMove, MoveKey, Position};
use crate::pseudo_legal::{MoveGenOptions, is_check, legal_moves_with_stats};
use crate::symbolic_moves::symbolic_event_candidates;
use crate::transposition_table::{Bound, TranspositionTable, position_key, tt_config_fingerprint};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Bonus for leaving the side to move with no legal moves in check.
///
/// This is **not** a mate score. Because the search is window-bounded, a king
/// with no legal destinations inside the window may still have escape squares
/// outside the window on the infinite board. The bonus is therefore labelled as
/// a finite-window trap, not checkmate.
pub(crate) const TRAPPED_KING_BONUS: i32 = 1_000;

/// Search configuration.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchConfig {
    pub analysis_window: AnalysisWindow,
    pub depth: u32,
    pub move_cap_policy: MoveCapPolicy,
    pub evaluation_mode: EvaluationMode,
    pub iterative_deepening: bool,
    pub max_depth: u32,
    pub node_budget: Option<u64>,
    pub enable_move_ordering: bool,
    pub enable_tt: bool,
    pub enable_quiescence: bool,
    pub q_depth: u32,
    pub enable_eval_cache: bool,
    /// When Some(N), use MaterialOnly for nodes where remaining_depth <= N.
    pub fast_eval_ply_threshold: Option<u32>,
    /// Optional learned evaluator. When present, leaf nodes use it instead of
    /// the hand-crafted evaluator (unless fast-eval fallback applies).
    #[serde(skip)]
    pub learned_evaluator: Option<Arc<LearnedEvaluator>>,
    /// ICE-030: when enabled, slider rays truncated by the analysis window or
    /// move cap are reported as symbolic families and typed critical-event
    /// representatives (captures, checks, line intersections, king-contact,
    /// prior-PV points) are materialized and searched even when they lie
    /// outside the window. Coverage is reported in
    /// [`SearchResult::symbolic_coverage`]; nothing is silently dropped.
    #[serde(default)]
    pub enable_symbolic_events: bool,
}

impl SearchConfig {
    pub fn new(analysis_window: AnalysisWindow) -> Self {
        Self {
            analysis_window,
            depth: 2,
            move_cap_policy: MoveCapPolicy::Fixed(50),
            evaluation_mode: EvaluationMode::Combined,
            iterative_deepening: false,
            max_depth: 2,
            node_budget: None,
            enable_move_ordering: true,
            enable_tt: true,
            enable_quiescence: true,
            q_depth: 2,
            enable_eval_cache: false,
            fast_eval_ply_threshold: None,
            learned_evaluator: None,
            enable_symbolic_events: false,
        }
    }

    /// Backwards-compatible accessor returning the root/fixed cap.
    pub fn move_cap(&self) -> usize {
        self.move_cap_policy.cap_at_ply(0)
    }

    /// Backwards-compatible setter that installs a fixed cap.
    pub fn set_move_cap(&mut self, cap: usize) {
        self.move_cap_policy = MoveCapPolicy::Fixed(cap);
    }
}

/// Result of a bounded search.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResult {
    pub best_move: Option<CandidateMove>,
    pub score: i32,
    pub principal_variation: Vec<CandidateMove>,
    pub nodes_searched: u64,
    /// Whether the configured fixed depth or iterative-deepening target was
    /// fully searched. A false value means the result is partial.
    pub completed: bool,
    /// Whether the shared main-search plus quiescence node budget stopped the
    /// search before the requested target was complete.
    pub budget_exhausted: bool,
    pub cutoffs: u64,
    pub move_cap_hit: bool,
    pub bounded: bool,
    pub warnings: Vec<String>,
    pub tt_hits: u64,
    pub tt_stores: u64,
    pub tt_overwrites: u64,
    pub q_nodes: u64,
    pub root_move_count: usize,
    pub root_moves_searched: usize,
    pub root_move_count_pseudo: usize,
    pub root_move_count_legal: usize,
    /// Sorted canonical root candidate domain before ordering and move caps.
    /// This permits ablations to prove when candidate domains are equal and
    /// makes symbolic domain expansion explicit.
    #[serde(skip)]
    pub root_candidate_keys: Vec<MoveKey>,
    pub illegal_filtered_count: usize,
    /// Candidate-coverage counter: kept root candidates whose destination
    /// touches the analysis-window edge. Not a legality statement.
    pub root_window_edge_coverage_count: usize,
    pub q_pseudo_moves_generated: usize,
    pub q_legal_moves_searched: usize,
    pub q_illegal_filtered_count: usize,
    pub q_window_edge_coverage_count: usize,
    pub cap_policy: String,
    pub selected_move_rank: Option<usize>,
    pub eval_cache_hits: u64,
    pub eval_cache_misses: u64,
    pub eval_calls: u64,
    /// Number of leaf-evaluation failures that were converted to the
    /// historical neutral score. Consumers that require authoritative scores
    /// must treat a non-zero value as incomplete.
    pub evaluation_errors: u64,
    /// ICE-030 coverage census. `Some` only when symbolic events are
    /// enabled; `None` keeps the JSON shape of plain searches unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbolic_coverage: Option<crate::symbolic_moves::SymbolicCoverageReport>,
}

/// Search `position` from the perspective of `side_to_move`.
///
/// The returned score is positive when `side_to_move` is ahead. The search is
/// window-bounded, depth-limited, and may cap the move list per node.
pub fn search(
    position: &Position,
    side_to_move: Color,
    config: SearchConfig,
) -> anyhow::Result<SearchResult> {
    if config.iterative_deepening {
        search_iterative_deepening(position, side_to_move, &config)
    } else {
        search_fixed_depth(position, side_to_move, &config)
    }
}

fn search_fixed_depth(
    position: &Position,
    side_to_move: Color,
    config: &SearchConfig,
) -> anyhow::Result<SearchResult> {
    let mut tt = if config.enable_tt {
        Some(TranspositionTable::new(16))
    } else {
        None
    };
    let mut eval_cache = if config.enable_eval_cache {
        Some(EvalCache::new())
    } else {
        None
    };
    let mut stats = SearchStats::default();
    let (score, principal_variation, completed) = negamax(
        position,
        side_to_move,
        config.depth,
        config.depth,
        i32::MIN + 1,
        i32::MAX - 1,
        config,
        tt.as_mut(),
        None,
        eval_cache.as_mut(),
        &mut stats,
    );
    merge_tt_stats(&mut stats, tt.as_ref());
    merge_eval_cache_stats(&mut stats, eval_cache.as_ref());
    build_result(score, principal_variation, completed, config, stats)
}

fn search_iterative_deepening(
    position: &Position,
    side_to_move: Color,
    config: &SearchConfig,
) -> anyhow::Result<SearchResult> {
    let mut tt = if config.enable_tt {
        Some(TranspositionTable::new(16))
    } else {
        None
    };
    let mut eval_cache = if config.enable_eval_cache {
        Some(EvalCache::new())
    } else {
        None
    };
    let mut stats = SearchStats::default();
    let mut last_score = 0;
    let mut last_pv = Vec::new();
    let mut completed = config.max_depth == 0;

    for depth in 1..=config.max_depth {
        if config
            .node_budget
            .is_some_and(|budget| stats.nodes.saturating_add(stats.q_nodes) >= budget)
        {
            stats.budget_exhausted = true;
            break;
        }
        let pv_move = last_pv.first();
        let (score, pv, depth_completed) = negamax(
            position,
            side_to_move,
            depth,
            depth,
            i32::MIN + 1,
            i32::MAX - 1,
            config,
            tt.as_mut(),
            pv_move,
            eval_cache.as_mut(),
            &mut stats,
        );
        if !depth_completed {
            break;
        }
        last_score = score;
        last_pv = pv;
        completed = depth == config.max_depth;
    }

    merge_tt_stats(&mut stats, tt.as_ref());
    merge_eval_cache_stats(&mut stats, eval_cache.as_ref());
    build_result(last_score, last_pv, completed, config, stats)
}

fn merge_tt_stats(stats: &mut SearchStats, tt: Option<&TranspositionTable>) {
    if let Some(tt) = tt {
        let tt_stats = tt.stats();
        stats.tt_hits += tt_stats.hits;
        stats.tt_stores += tt_stats.stores;
        stats.tt_overwrites += tt_stats.overwrites;
    }
}

fn merge_eval_cache_stats(stats: &mut SearchStats, cache: Option<&EvalCache>) {
    if let Some(cache) = cache {
        let cache_stats = cache.stats();
        stats.eval_calls += cache_stats.calls;
        stats.eval_cache_hits += cache_stats.hits;
        stats.eval_cache_misses += cache_stats.misses;
    }
}

fn build_result(
    score: i32,
    principal_variation: Vec<CandidateMove>,
    completed: bool,
    config: &SearchConfig,
    stats: SearchStats,
) -> anyhow::Result<SearchResult> {
    let best_move = completed
        .then(|| principal_variation.first().cloned())
        .flatten();

    let mut warnings = vec![
        "Search is window-bounded: replies beyond the analysis window are not generated."
            .to_string(),
        format!("Search depth is limited to {} plies.", config.depth),
        "Evaluation is heuristic: material + finite-window topology + approximate exchange."
            .to_string(),
    ];
    if stats.illegal_filtered_count > 0 || stats.root_window_edge_coverage_count > 0 {
        warnings.push(format!(
            "Move legality filtering removed {} illegal pseudo-legal move(s); {} kept candidate(s) touch the analysis-window edge (candidate coverage is incomplete there).",
            stats.illegal_filtered_count,
            stats.root_window_edge_coverage_count,
        ));
    }
    if stats.q_illegal_filtered_count > 0 || stats.q_window_edge_coverage_count > 0 {
        warnings.push(format!(
            "Quiescence legality filtering removed {} illegal pseudo-legal capture(s); {} kept capture(s) touch the analysis-window edge (candidate coverage is incomplete there).",
            stats.q_illegal_filtered_count,
            stats.q_window_edge_coverage_count,
        ));
    }
    if stats.move_cap_hit {
        warnings.push(format!(
            "Move cap policy '{}' was hit at one or more nodes; search is not exhaustive. Root moves: {} generated, {} searched.",
            config.move_cap_policy.describe(),
            stats.root_move_count,
            stats.root_moves_searched,
        ));
    }
    if stats.budget_exhausted {
        let work_units = stats.nodes.saturating_add(stats.q_nodes);
        warnings.push(format!(
            "Shared node budget exhausted at {} work unit(s) (main nodes={}, quiescence nodes={}); result is partial.",
            work_units, stats.nodes, stats.q_nodes
        ));
    }
    if let Some(coverage) = stats.root_symbolic_coverage {
        warnings.push(format!(
            "Symbolic slider coverage: {} certified, {} bounded-with-reported-tail, {} unbounded; {} event representative(s) proposed, {} legal, {} searched from beyond the window.",
            coverage.certified_families,
            coverage.bounded_with_reported_tail,
            coverage.unresolved_unbounded,
            coverage.event_representatives_proposed,
            coverage.event_representatives_legal,
            coverage.beyond_window_event_moves_searched,
        ));
    }
    if config.iterative_deepening {
        warnings.push(format!(
            "Iterative deepening used with max depth {}.",
            config.max_depth
        ));
    }

    Ok(SearchResult {
        best_move,
        score,
        principal_variation,
        nodes_searched: stats.nodes,
        completed,
        budget_exhausted: stats.budget_exhausted,
        cutoffs: stats.cutoffs,
        move_cap_hit: stats.move_cap_hit,
        bounded: true,
        warnings,
        tt_hits: stats.tt_hits,
        tt_stores: stats.tt_stores,
        tt_overwrites: stats.tt_overwrites,
        q_nodes: stats.q_nodes,
        root_move_count: stats.root_move_count,
        root_moves_searched: stats.root_moves_searched,
        root_move_count_pseudo: stats.root_move_count_pseudo,
        root_move_count_legal: stats.root_move_count_legal,
        root_candidate_keys: stats.root_candidate_keys,
        illegal_filtered_count: stats.illegal_filtered_count,
        root_window_edge_coverage_count: stats.root_window_edge_coverage_count,
        q_pseudo_moves_generated: stats.q_pseudo_moves_generated,
        q_legal_moves_searched: stats.q_legal_moves_searched,
        q_illegal_filtered_count: stats.q_illegal_filtered_count,
        q_window_edge_coverage_count: stats.q_window_edge_coverage_count,
        cap_policy: config.move_cap_policy.describe(),
        selected_move_rank: if completed {
            stats.selected_move_rank
        } else {
            None
        },
        eval_cache_hits: stats.eval_cache_hits,
        eval_cache_misses: stats.eval_cache_misses,
        eval_calls: stats.eval_calls,
        evaluation_errors: stats.evaluation_errors,
        symbolic_coverage: stats.root_symbolic_coverage,
    })
}

#[derive(Default)]
pub struct SearchStats {
    pub nodes: u64,
    pub budget_exhausted: bool,
    pub cutoffs: u64,
    pub move_cap_hit: bool,
    pub tt_hits: u64,
    pub tt_stores: u64,
    pub tt_overwrites: u64,
    pub q_nodes: u64,
    pub root_move_count: usize,
    pub root_moves_searched: usize,
    pub root_move_count_pseudo: usize,
    pub root_move_count_legal: usize,
    pub root_candidate_keys: Vec<MoveKey>,
    pub illegal_filtered_count: usize,
    pub root_window_edge_coverage_count: usize,
    pub q_pseudo_moves_generated: usize,
    pub q_legal_moves_searched: usize,
    pub q_illegal_filtered_count: usize,
    pub q_window_edge_coverage_count: usize,
    /// ICE-030: event representatives proposed/legal across all nodes when
    /// symbolic events are enabled.
    pub symbolic_events_proposed: usize,
    pub symbolic_events_legal: usize,
    pub symbolic_beyond_window_legal: usize,
    /// Root-node coverage census (families tiering plus root event outcome).
    pub root_symbolic_coverage: Option<crate::symbolic_moves::SymbolicCoverageReport>,
    pub selected_move_rank: Option<usize>,
    pub eval_cache_hits: u64,
    pub eval_cache_misses: u64,
    pub eval_calls: u64,
    pub evaluation_errors: u64,
}

#[allow(clippy::too_many_arguments, clippy::needless_option_as_deref)]
pub(crate) fn consume_node(
    config: &SearchConfig,
    stats: &mut SearchStats,
    quiescence: bool,
) -> bool {
    let work_units = stats.nodes.saturating_add(stats.q_nodes);
    if config
        .node_budget
        .is_some_and(|budget| work_units >= budget)
    {
        stats.budget_exhausted = true;
        return false;
    }

    if quiescence {
        stats.q_nodes += 1;
    } else {
        stats.nodes += 1;
    }
    true
}

#[allow(clippy::too_many_arguments, clippy::needless_option_as_deref)]
fn negamax(
    position: &Position,
    side_to_move: Color,
    depth: u32,
    root_depth: u32,
    alpha: i32,
    beta: i32,
    config: &SearchConfig,
    mut tt: Option<&mut TranspositionTable>,
    pv_move: Option<&CandidateMove>,
    mut eval_cache: Option<&mut EvalCache>,
    stats: &mut SearchStats,
) -> (i32, Vec<CandidateMove>, bool) {
    if !consume_node(config, stats, false) {
        return (0, Vec::new(), false);
    }
    let ply = root_depth.saturating_sub(depth);

    let learned_fingerprint = config
        .learned_evaluator
        .as_ref()
        .map(|e| e.model_fingerprint());
    let config_hash = tt_config_fingerprint(
        config.analysis_window,
        config.evaluation_mode,
        config.fast_eval_ply_threshold,
        learned_fingerprint,
    );
    let key = position_key(position, side_to_move, config_hash);

    if let Some(tt) = tt.as_deref_mut()
        && let Some(entry) = tt.probe(key, depth)
    {
        match entry.bound {
            Bound::Exact => {
                let pv = entry.best_move.clone().into_iter().collect();
                return (entry.score, pv, true);
            }
            Bound::Lower if entry.score >= beta => return (entry.score, Vec::new(), true),
            Bound::Upper if entry.score <= alpha => return (entry.score, Vec::new(), true),
            _ => {}
        }
    }

    let (mut moves, legality_stats) = legal_moves_with_stats(
        position,
        side_to_move,
        MoveGenOptions::new(config.analysis_window),
    );
    if ply == 0 {
        stats.root_move_count_pseudo = legality_stats.total_pseudo();
        stats.root_move_count_legal = legality_stats.total_kept();
        stats.illegal_filtered_count = legality_stats.total_illegal();
        stats.root_window_edge_coverage_count = legality_stats.window_edge_coverage;
    }

    // ICE-030: materialize critical-event representatives from symbolic
    // slider families and merge the legal ones into the candidate list, so
    // rays truncated by the analysis window are reported and searched instead
    // of silently dropped.
    if config.enable_symbolic_events {
        let pv_points: Vec<crate::coord::Coord> = pv_move.map(|m| m.to).into_iter().collect();
        let (events, families) =
            symbolic_event_candidates(position, side_to_move, config.analysis_window, &pv_points);
        stats.symbolic_events_proposed += events.proposed;
        stats.symbolic_events_legal += events.legal;
        stats.symbolic_beyond_window_legal += events.beyond_window_legal;
        if ply == 0 {
            let mut report =
                crate::symbolic_moves::SymbolicCoverageReport::from_families(&families);
            report.event_representatives_proposed = events.proposed;
            report.event_representatives_legal = events.legal;
            report.beyond_window_event_moves_searched = events.beyond_window_legal;
            stats.root_symbolic_coverage = Some(report);
        }
        let existing: std::collections::HashSet<MoveKey> =
            moves.iter().map(|m| m.canonical_key()).collect();
        moves.extend(
            events
                .legal_event_moves
                .into_iter()
                .filter(|m| !existing.contains(&m.canonical_key())),
        );
    }

    if ply == 0 {
        stats.root_candidate_keys = moves.iter().map(CandidateMove::canonical_key).collect();
        stats.root_candidate_keys.sort_unstable();
        stats.root_candidate_keys.dedup();
    }

    if moves.is_empty() {
        let score = if is_check(position, side_to_move) {
            // Window-bounded trap, not mate. The defender king may still have
            // escape squares outside the finite analysis window.
            -(TRAPPED_KING_BONUS - depth as i32)
        } else {
            0
        };
        return (score, Vec::new(), true);
    }

    if depth == 0 {
        let (score, completed) = if config.enable_quiescence {
            crate::quiescence::quiescence_with_status(
                position,
                side_to_move,
                alpha,
                beta,
                config.q_depth,
                config,
                eval_cache.as_deref_mut(),
                stats,
            )
        } else {
            (
                leaf_eval(
                    position,
                    side_to_move,
                    depth,
                    config,
                    eval_cache.as_deref_mut(),
                    stats,
                ),
                true,
            )
        };
        return (score, Vec::new(), completed);
    }

    let ordering_options = OrderingOptions {
        enabled: config.enable_move_ordering,
        use_see: true,
        use_topology: false,
        window: config.analysis_window,
        mode: config.evaluation_mode,
    };
    order_moves(
        position,
        side_to_move,
        &mut moves,
        pv_move,
        &ordering_options,
    );

    // Remember the full ordered list at the root so we can report the original
    // rank of the selected move. Deeper nodes never read it, so they skip the
    // clone entirely.
    let ordered_moves = if ply == 0 { moves.clone() } else { Vec::new() };
    let cap_result = apply_cap_policy(
        position,
        side_to_move,
        &mut moves,
        config.move_cap_policy,
        ply,
        pv_move,
    );
    if cap_result.cap_hit {
        stats.move_cap_hit = true;
    }
    if ply == 0 {
        stats.root_move_count = cap_result.before_count;
        stats.root_moves_searched = 0;
    }

    let original_alpha = alpha;
    let mut alpha = alpha;
    let mut best_score = i32::MIN + 1;
    let mut best_pv = Vec::new();
    let mut best_move_at_node: Option<CandidateMove> = None;

    for move_ in moves {
        let child = apply_move(position, &move_, side_to_move);
        let (child_score, child_pv, child_completed) = negamax(
            &child,
            opposite(side_to_move),
            depth - 1,
            root_depth,
            -beta,
            -alpha,
            config,
            tt.as_deref_mut(),
            None,
            eval_cache.as_deref_mut(),
            stats,
        );
        if !child_completed {
            return (0, Vec::new(), false);
        }
        if ply == 0 {
            stats.root_moves_searched += 1;
        }
        let score = -child_score;

        if score > best_score {
            best_score = score;
            best_move_at_node = Some(move_.clone());
            best_pv.clear();
            best_pv.push(move_.clone());
            best_pv.extend(child_pv);
            if ply == 0 {
                stats.selected_move_rank = ordered_moves
                    .iter()
                    .position(|m| {
                        m.from == move_.from && m.to == move_.to && m.promotion == move_.promotion
                    })
                    .map(|i| i + 1);
            }
        }

        if score > alpha {
            alpha = score;
        }

        if alpha >= beta {
            stats.cutoffs += 1;
            break;
        }
    }

    if let Some(tt) = tt.as_deref_mut() {
        let bound = if best_score <= original_alpha {
            Bound::Upper
        } else if best_score >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        tt.store(key, depth, best_score, bound, best_move_at_node);
    }

    (best_score, best_pv, true)
}

/// Shared leaf evaluation used by both the main search and quiescence so the
/// two can never drift apart (cache handling, fast-eval thresholds, learned
/// models).
pub(crate) fn leaf_eval(
    position: &Position,
    side_to_move: Color,
    remaining_depth: u32,
    config: &SearchConfig,
    eval_cache: Option<&mut EvalCache>,
    stats: &mut SearchStats,
) -> i32 {
    if config.learned_evaluator.is_some() {
        return crate::evaluation::evaluate_leaf(
            position,
            side_to_move,
            config.analysis_window,
            config.evaluation_mode,
            config.learned_evaluator.as_deref(),
            config.fast_eval_ply_threshold,
            remaining_depth,
        );
    }

    let mode = effective_evaluation_mode(
        config.evaluation_mode,
        config.fast_eval_ply_threshold,
        remaining_depth,
    );
    if let Some(cache) = eval_cache {
        match cache.evaluate(
            position,
            side_to_move,
            config.analysis_window,
            mode,
            config.fast_eval_ply_threshold,
        ) {
            Some(score) => score.total,
            None => {
                stats.evaluation_errors += 1;
                0
            }
        }
    } else {
        match evaluate_position(position, side_to_move, config.analysis_window, mode) {
            Ok(score) => score.total,
            Err(_) => {
                stats.evaluation_errors += 1;
                0
            }
        }
    }
}

/// Shared semilegal application used by both the main search and quiescence.
pub(crate) fn apply_move(position: &Position, move_: &CandidateMove, side: Color) -> Position {
    let applied = position.apply_candidate_move(move_, side);
    applied.position
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::fixture::load_fixture;
    use crate::learned_eval::test_helpers::write_tiny_model;
    use crate::piece::{Piece, PieceType};
    use crate::position::Position;
    use std::sync::Arc;

    #[test]
    fn search_config_stack_options_default_to_enabled() {
        let window = window_around(coord(0, 0), 3).unwrap();
        let config = SearchConfig::new(window);
        assert!(config.enable_move_ordering);
        assert!(config.enable_tt);
        assert!(config.enable_quiescence);
        assert_eq!(config.q_depth, 2);
        assert!(config.node_budget.is_none());
        assert!(!config.iterative_deepening);
    }

    #[test]
    fn depth_1_finds_material_capture() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let config = SearchConfig {
            analysis_window: window_around(coord(0, 0), 4).unwrap(),
            depth: 1,
            move_cap_policy: MoveCapPolicy::Fixed(100),
            evaluation_mode: EvaluationMode::MaterialOnly,
            iterative_deepening: false,
            max_depth: 1,
            node_budget: None,
            enable_move_ordering: true,
            enable_tt: true,
            enable_quiescence: true,
            q_depth: 4,
            enable_eval_cache: false,
            fast_eval_ply_threshold: None,
            learned_evaluator: None,
            enable_symbolic_events: false,
        };
        let result = search(&position, Color::White, config).unwrap();
        assert!(result.best_move.is_some());
        assert_eq!(result.best_move.unwrap().to, coord(2, 0));
        assert!(result.score > 0);
    }

    #[test]
    fn depth_2_avoids_hanging_piece_reply() {
        // White queen captures a pawn, but a black pawn defends it and can recapture.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(3, 1),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let config = SearchConfig {
            analysis_window: window_around(coord(0, 0), 4).unwrap(),
            depth: 2,
            move_cap_policy: MoveCapPolicy::Fixed(100),
            evaluation_mode: EvaluationMode::MaterialOnly,
            iterative_deepening: false,
            max_depth: 2,
            node_budget: None,
            enable_move_ordering: true,
            enable_tt: true,
            enable_quiescence: true,
            q_depth: 4,
            enable_eval_cache: false,
            fast_eval_ply_threshold: None,
            learned_evaluator: None,
            enable_symbolic_events: false,
        };
        let result = search(&position, Color::White, config).unwrap();
        // With a 2-ply search white should not play Qxp because the pawn recapture loses the queen.
        assert_ne!(result.best_move.unwrap().to, coord(2, 0));
    }

    #[test]
    fn search_reports_bounded_and_nodes() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let config = SearchConfig::new(window_around(coord(0, 0), 3).unwrap());
        let result = search(&position, Color::White, config).unwrap();
        assert!(result.bounded);
        assert!(result.nodes_searched > 0);
        assert!(!result.principal_variation.is_empty() || result.best_move.is_none());
    }

    #[test]
    fn node_budget_is_shared_with_quiescence_and_marks_partial_results() {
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
        let mut config = SearchConfig::new(window_around(coord(0, 0), 3).unwrap());
        config.depth = 1;
        config.set_move_cap(100);
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        config.node_budget = Some(3);

        let result = search(&position, Color::White, config).unwrap();

        assert!(result.budget_exhausted);
        assert!(!result.completed);
        assert_eq!(result.nodes_searched, 2, "root plus one child main node");
        assert_eq!(
            result.q_nodes, 1,
            "quiescence must consume the shared budget"
        );
        assert_eq!(result.nodes_searched + result.q_nodes, 3);
        assert_eq!(result.root_moves_searched, 1);
        assert!(
            result.best_move.is_none(),
            "partial fixed-depth results must not select a move"
        );
    }

    #[test]
    fn iterative_budget_does_not_label_previous_depth_as_complete() {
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
        let mut config = SearchConfig::new(window_around(coord(0, 0), 3).unwrap());
        config.depth = 2;
        config.max_depth = 2;
        config.iterative_deepening = true;
        config.enable_quiescence = false;
        config.node_budget = Some(1);

        let result = search(&position, Color::White, config).unwrap();

        assert!(result.budget_exhausted);
        assert!(!result.completed);
        assert!(result.best_move.is_none());
        assert!(result.nodes_searched + result.q_nodes <= 1);
    }

    #[test]
    fn search_reports_legality_counts_for_boundary_moves() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ]);
        let config = SearchConfig::new(window_around(coord(0, 0), 1).unwrap());
        let result = search(&position, Color::White, config).unwrap();
        assert_eq!(result.root_move_count_pseudo, 8);
        assert_eq!(result.root_move_count_legal, 8);
        assert_eq!(result.illegal_filtered_count, 0);
        // Every king destination in a radius-1 window touches the edge:
        // legal, but flagged as candidate-coverage-incomplete.
        assert_eq!(result.root_window_edge_coverage_count, 8);
        assert!(
            result
                .warnings
                .iter()
                .any(|w| w.contains("candidate coverage is incomplete")),
            "search should warn about window-edge candidate coverage"
        );
    }

    #[test]
    fn search_filters_illegal_self_check_moves() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(0, 2),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(0, 5),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ]);
        let mut config = SearchConfig::new(window_around(coord(0, 0), 3).unwrap());
        config.move_cap_policy = MoveCapPolicy::Fixed(50);
        let result = search(&position, Color::White, config).unwrap();
        assert!(
            result.illegal_filtered_count > 0,
            "pinned rook moving off the file should be filtered"
        );
        assert!(
            result.root_move_count_pseudo > result.root_move_count_legal,
            "pseudo count should exceed the legal/unknown count after filtering"
        );
        assert!(
            result
                .warnings
                .iter()
                .any(|w| w.contains("Move legality filtering")),
            "search should emit a legality-filtering warning"
        );
    }

    #[test]
    fn falsifier_knight_cage_search_avoids_losing_move() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/search-falsifier-knight-cage-loses-piece.json"
        ))
        .unwrap();
        let (config, _) = search_config_for_fixture(&fixture, 2, 5, 200, EvaluationMode::Combined);
        let result = search(&fixture.position, fixture.side_to_analyze, config).unwrap();
        assert!(
            result.best_move.map(|m| m.to) != Some(coord(1, 1)),
            "search should not step the knight onto the king's square"
        );
    }

    #[test]
    fn falsifier_material_first_search_prefers_capture() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/search-falsifier-material-first.json"
        ))
        .unwrap();
        let (config, _) = search_config_for_fixture(&fixture, 2, 5, 200, EvaluationMode::Combined);
        let result = search(&fixture.position, fixture.side_to_analyze, config).unwrap();
        let best = result.best_move.expect("search should find a move");
        assert_eq!(best.to, coord(2, 2), "search should win the bishop");
    }

    #[test]
    fn falsifier_port_close_search_does_not_lose_the_initiative() {
        let fixture = load_fixture(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/fixtures/search-falsifier-port-close-allows-escape.json"
        ))
        .unwrap();
        let (config, _) = search_config_for_fixture(&fixture, 2, 6, 200, EvaluationMode::Combined);
        let result = search(&fixture.position, fixture.side_to_analyze, config).unwrap();
        // The port-clamp should not be the search choice because the king runs east.
        assert!(
            result.best_move.map(|m| m.to) != Some(coord(0, 3)),
            "search should avoid the port-clamp that allows king escape"
        );
    }

    #[test]
    fn iterative_deepening_returns_result_per_depth() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let mut config = SearchConfig::new(window_around(coord(0, 0), 4).unwrap());
        config.iterative_deepening = true;
        config.max_depth = 3;
        config.depth = 3;
        config.set_move_cap(100);
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        let result = search(&position, Color::White, config).unwrap();
        assert!(result.best_move.is_some());
        assert!(result.nodes_searched > 0);
    }

    #[test]
    fn tt_reports_usage_during_search() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let mut config = SearchConfig::new(window_around(coord(0, 0), 4).unwrap());
        config.iterative_deepening = true;
        config.max_depth = 3;
        config.depth = 3;
        config.set_move_cap(100);
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        let result = search(&position, Color::White, config).unwrap();
        assert!(
            result.tt_stores > 0 || result.tt_hits > 0,
            "TT should store or hit positions during search"
        );
    }

    #[test]
    fn quiescence_avoids_simple_horizon_blunder() {
        // White queen can capture a pawn, but a black knight defends it and can
        // recapture. A bishop also defends the knight so the alternative
        // capture is not a false positive for the regression.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(4, 1),
                Piece {
                    piece_type: PieceType::Knight,
                    color: Color::Black,
                },
            ),
            (
                coord(3, 0),
                Piece {
                    piece_type: PieceType::Bishop,
                    color: Color::Black,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let stand_pat_config = SearchConfig {
            analysis_window: window,
            depth: 0,
            move_cap_policy: MoveCapPolicy::Fixed(100),
            evaluation_mode: EvaluationMode::MaterialOnly,
            iterative_deepening: false,
            max_depth: 0,
            node_budget: None,
            enable_move_ordering: true,
            enable_tt: true,
            enable_quiescence: false,
            q_depth: 4,
            enable_eval_cache: false,
            fast_eval_ply_threshold: None,
            learned_evaluator: None,
            enable_symbolic_events: false,
        };
        let mut stats = SearchStats::default();
        let stand_pat = leaf_eval(
            &position,
            Color::White,
            0,
            &stand_pat_config,
            None,
            &mut stats,
        );

        let mut with_q = SearchConfig::new(window);
        with_q.depth = 1;
        with_q.set_move_cap(100);
        with_q.evaluation_mode = EvaluationMode::MaterialOnly;
        with_q.enable_quiescence = true;
        let with_result = search(&position, Color::White, with_q).unwrap();

        let mut without_q = SearchConfig::new(window);
        without_q.depth = 1;
        without_q.set_move_cap(100);
        without_q.evaluation_mode = EvaluationMode::MaterialOnly;
        without_q.enable_quiescence = false;
        let without_result = search(&position, Color::White, without_q).unwrap();

        // Without quiescence the engine thinks the capture is much better than stand_pat.
        assert!(
            without_result.score > stand_pat,
            "without quiescence score={} should exceed stand_pat={}",
            without_result.score,
            stand_pat
        );
        // With quiescence the capture's value collapses to at most stand_pat.
        assert!(
            with_result.score <= stand_pat,
            "with quiescence score={} should not exceed stand_pat={}",
            with_result.score,
            stand_pat
        );
    }

    #[test]
    fn adaptive_cap_preserves_capture_ahead_of_quiet_truncation() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut config = SearchConfig::new(window);
        config.depth = 1;
        config.move_cap_policy = MoveCapPolicy::Adaptive {
            root_cap: 1,
            interior_cap: 1,
            quiet_cap: None,
            protect_captures: true,
            protect_checks: true,
            protect_pv: true,
        };
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        config.enable_quiescence = false;
        let result = search(&position, Color::White, config).unwrap();
        assert_eq!(result.best_move.map(|m| m.to), Some(coord(1, 0)));
        assert!(result.move_cap_hit);
    }

    #[test]
    fn root_cap_differs_from_interior_cap() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut config = SearchConfig::new(window);
        config.depth = 2;
        config.move_cap_policy = MoveCapPolicy::Adaptive {
            root_cap: 100,
            interior_cap: 1,
            quiet_cap: None,
            protect_captures: true,
            protect_checks: true,
            protect_pv: true,
        };
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        config.enable_quiescence = false;
        let result = search(&position, Color::White, config).unwrap();
        assert!(
            result.root_moves_searched > 1,
            "root should search more than one move, got {}",
            result.root_moves_searched
        );
        assert!(result.move_cap_hit, "interior nodes should hit the cap");
    }

    #[test]
    fn cap_hit_is_reported() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut config = SearchConfig::new(window);
        config.depth = 1;
        config.set_move_cap(1);
        let result = search(&position, Color::White, config).unwrap();
        assert!(result.move_cap_hit);
        assert!(
            result
                .warnings
                .iter()
                .any(|w| w.contains("Move cap") && w.contains("Root moves"))
        );
    }

    #[test]
    fn eval_cache_returns_same_score_as_uncached() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut uncached = SearchConfig::new(window);
        uncached.depth = 2;
        uncached.set_move_cap(100);
        uncached.evaluation_mode = EvaluationMode::Combined;
        uncached.enable_eval_cache = false;

        let mut cached = uncached.clone();
        cached.enable_eval_cache = true;

        let uncached_result = search(&position, Color::White, uncached).unwrap();
        let cached_result = search(&position, Color::White, cached).unwrap();
        assert_eq!(uncached_result.score, cached_result.score);
        assert_eq!(
            uncached_result.best_move.map(|m| m.to),
            cached_result.best_move.map(|m| m.to)
        );
        assert!(cached_result.eval_calls > 0);
    }

    #[test]
    fn eval_cache_stats_increment() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 3).unwrap();
        let mut config = SearchConfig::new(window);
        config.depth = 2;
        config.set_move_cap(100);
        config.enable_eval_cache = true;
        let result = search(&position, Color::White, config).unwrap();
        assert_eq!(
            result.eval_calls,
            result.eval_cache_hits + result.eval_cache_misses
        );
    }

    #[test]
    fn fast_eval_threshold_none_preserves_combined_mode() {
        // Topology-only position: no material difference, but the black king has
        // more reachable safe squares in one configuration than the other.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut config = SearchConfig::new(window);
        config.depth = 0;
        config.enable_quiescence = false;
        config.evaluation_mode = EvaluationMode::Combined;
        config.fast_eval_ply_threshold = None;

        let combined_score = search(&position, Color::White, config.clone())
            .unwrap()
            .score;

        config.evaluation_mode = EvaluationMode::MaterialOnly;
        let material_score = search(&position, Color::White, config).unwrap().score;

        assert_ne!(
            combined_score, material_score,
            "Combined should differ from MaterialOnly when topology contributes"
        );
    }

    #[test]
    fn fast_eval_threshold_zero_falls_back_to_material_at_leaf() {
        // Topology-only position: no material difference, but the black king has
        // more reachable safe squares in one configuration than the other.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut config = SearchConfig::new(window);
        config.depth = 0;
        config.enable_quiescence = false;
        config.evaluation_mode = EvaluationMode::Combined;
        config.fast_eval_ply_threshold = Some(0);

        let score = search(&position, Color::White, config.clone())
            .unwrap()
            .score;

        config.evaluation_mode = EvaluationMode::MaterialOnly;
        config.fast_eval_ply_threshold = None;
        let material_score = search(&position, Color::White, config).unwrap().score;

        assert_eq!(
            score, material_score,
            "fast_eval threshold 0 at a leaf should behave like MaterialOnly"
        );
    }

    #[test]
    fn search_with_learned_evaluator_runs() {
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
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let mut config = SearchConfig::new(window_around(coord(0, 0), 4).unwrap());
        config.depth = 1;
        config.set_move_cap(100);
        config.enable_quiescence = false;
        config.learned_evaluator = Some(Arc::new(evaluator));

        let result = search(&position, Color::White, config).unwrap();
        assert!(result.nodes_searched > 0);
        // At depth 1 the score is the negation of the child's learned score from
        // Black's perspective (-900.5 rounded to -900), so White's score is 900.
        assert_eq!(result.score, 900);
    }

    #[test]
    fn learned_evaluator_fast_eval_fallback_uses_material_only() {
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
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let mut config = SearchConfig::new(window_around(coord(0, 0), 4).unwrap());
        config.depth = 1;
        config.set_move_cap(100);
        config.enable_quiescence = false;
        config.fast_eval_ply_threshold = Some(1);
        config.learned_evaluator = Some(Arc::new(evaluator));

        let result = search(&position, Color::White, config).unwrap();
        assert_eq!(
            result.score, 900,
            "fast-eval fallback should use material-only score"
        );
    }

    #[test]
    fn fast_eval_threshold_one_at_depth_two_changes_score() {
        // Position where Combined and MaterialOnly produce different leaf scores.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Queen,
                    color: Color::White,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();

        let mut combined_config = SearchConfig::new(window);
        combined_config.depth = 2;
        combined_config.set_move_cap(100);
        combined_config.enable_quiescence = false;
        combined_config.evaluation_mode = EvaluationMode::Combined;
        combined_config.fast_eval_ply_threshold = None;
        let combined_result = search(&position, Color::White, combined_config.clone()).unwrap();

        let mut threshold_config = combined_config.clone();
        threshold_config.fast_eval_ply_threshold = Some(1);
        let threshold_result = search(&position, Color::White, threshold_config).unwrap();

        let mut material_config = combined_config;
        material_config.evaluation_mode = EvaluationMode::MaterialOnly;
        material_config.fast_eval_ply_threshold = None;
        let material_result = search(&position, Color::White, material_config).unwrap();

        assert!(threshold_result.best_move.is_some());
        // Threshold 1 makes all leaf evaluations (remaining depth 0 and 1) use
        // MaterialOnly, so the result should match a pure MaterialOnly search.
        assert_eq!(
            threshold_result.score, material_result.score,
            "threshold 1 should fall back to material-only scores at depth 2"
        );
        // The fallback must actually change the score away from Combined.
        assert_ne!(
            threshold_result.score, combined_result.score,
            "threshold 1 should produce a different score than full Combined"
        );
    }

    fn search_config_for_fixture(
        fixture: &crate::fixture::BenchmarkFixture,
        depth: u32,
        window_radius: i64,
        move_cap: usize,
        mode: EvaluationMode,
    ) -> (SearchConfig, crate::coord::AnalysisWindow) {
        let defender = opposite(fixture.side_to_analyze);
        let king = fixture.position.find_king(defender).unwrap();
        let window = window_around(king.coord, window_radius).unwrap();
        (
            SearchConfig {
                analysis_window: window,
                depth,
                move_cap_policy: MoveCapPolicy::Fixed(move_cap),
                evaluation_mode: mode,
                iterative_deepening: false,
                max_depth: depth,
                node_budget: None,
                enable_move_ordering: true,
                enable_tt: true,
                enable_quiescence: true,
                q_depth: 4,
                enable_eval_cache: false,
                fast_eval_ply_threshold: None,
                learned_evaluator: None,
                enable_symbolic_events: false,
            },
            window,
        )
    }

    #[test]
    fn search_result_includes_quiescence_legality_fields() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
            (
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 0),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(2, 0),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let mut config = SearchConfig::new(window_around(coord(0, 0), 4).unwrap());
        config.depth = 1;
        config.set_move_cap(100);
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        let result = search(&position, Color::White, config).unwrap();
        assert!(
            result.q_pseudo_moves_generated >= result.q_legal_moves_searched,
            "quiescence cannot search more moves than it generates"
        );
    }

    fn symbolic_probe_position() -> Position {
        // White rook far north of the defending black king; a black pawn sits
        // deep behind the window. The plain window-bounded generator never
        // sees the capture; the symbolic layer must.
        Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(0, 50),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(0, 12),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(9, 9),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ])
    }

    #[test]
    fn symbolic_events_disabled_by_default_and_coverage_absent() {
        let config = SearchConfig::new(window_around(coord(9, 9), 6).unwrap());
        assert!(!config.enable_symbolic_events);
        let result = search(&symbolic_probe_position(), Color::White, config).unwrap();
        assert!(result.symbolic_coverage.is_none());
    }

    #[test]
    fn symbolic_events_surface_deep_capture_in_best_move() {
        let position = symbolic_probe_position();

        // Under MaterialOnly the deep capture is strictly best: nothing else
        // changes material. The plain window-bounded generator cannot even
        // propose it; the symbolic layer must.
        let base = SearchConfig::new(window_around(coord(9, 9), 6).unwrap());
        let mut without = base.clone();
        without.depth = 1;
        without.enable_quiescence = false;
        without.evaluation_mode = crate::evaluation::EvaluationMode::MaterialOnly;
        let plain = search(&position, Color::White, without).unwrap();
        assert!(plain.root_candidate_keys.is_sorted());
        assert!(
            !plain
                .root_candidate_keys
                .contains(&MoveKey::new(coord(0, 50), coord(0, 12), None)),
            "plain root domain must not contain the beyond-window capture"
        );
        assert!(
            !plain
                .best_move
                .as_ref()
                .is_some_and(|m| m.to == coord(0, 12)),
            "plain window-bounded search must not see the deep capture"
        );

        let mut with = base.clone();
        with.depth = 1;
        with.enable_quiescence = false;
        with.evaluation_mode = crate::evaluation::EvaluationMode::MaterialOnly;
        with.enable_symbolic_events = true;
        let symbolic = search(&position, Color::White, with).unwrap();
        assert!(symbolic.root_candidate_keys.is_sorted());
        assert!(
            symbolic
                .root_candidate_keys
                .contains(&MoveKey::new(coord(0, 50), coord(0, 12), None)),
            "symbolic root domain must explicitly contain the beyond-window capture"
        );
        assert!(
            symbolic
                .best_move
                .as_ref()
                .is_some_and(|m| m.to == coord(0, 12)),
            "the beyond-window pawn capture must become searchable and best; \
             best={:?} score={} coverage={:?}",
            symbolic.best_move,
            symbolic.score,
            symbolic.symbolic_coverage
        );
        assert!(
            symbolic.score > plain.score,
            "winning a pawn beyond the horizon must outscore every windowed alternative"
        );

        let coverage = symbolic.symbolic_coverage.expect("coverage reported");
        assert!(
            coverage.beyond_window_event_moves_searched > 0,
            "beyond-window event moves must be reported as searched: {coverage:?}"
        );
        assert!(
            coverage.bounded_with_reported_tail + coverage.unresolved_unbounded > 0,
            "truncated families must be reported: {coverage:?}"
        );
    }

    #[test]
    fn symbolic_search_is_deterministic_across_runs() {
        let position = symbolic_probe_position();
        let make = || {
            let mut config = SearchConfig::new(window_around(coord(9, 9), 6).unwrap());
            config.depth = 2;
            config.enable_symbolic_events = true;
            config
        };
        let a = serde_json::to_string(&search(&position, Color::White, make()).unwrap()).unwrap();
        let b = serde_json::to_string(&search(&position, Color::White, make()).unwrap()).unwrap();
        assert_eq!(a, b, "two identical runs must produce identical JSON");
    }
}
