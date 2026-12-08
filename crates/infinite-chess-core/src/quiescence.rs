//! Capture-only quiescence search.
//!
//! Extends the search at leaf nodes by resolving immediate captures (and
//! evasions when in check). This reduces horizon effects where the engine
//! stops immediately before an obvious recapture. The search is bounded by a
//! hard `q_depth` cap to prevent explosion.

use crate::coord::is_boundary_square;
use crate::eval_cache::EvalCache;
use crate::exchange::static_exchange_evaluation;
use crate::piece::{Color, opposite};
use crate::position::{CandidateMove, MoveKey, Position};
use crate::pseudo_legal::{MoveGenOptions, is_check, legal_moves_with_stats};
use crate::search::{
    SearchConfig, SearchStats, TRAPPED_KING_BONUS, apply_move, consume_node, leaf_eval,
};
use crate::symbolic_moves::symbolic_event_candidates;
use std::collections::HashSet;

/// Capture-only quiescence search from the perspective of `side`.
#[allow(clippy::too_many_arguments)]
pub fn quiescence(
    position: &Position,
    side: Color,
    alpha: i32,
    beta: i32,
    q_depth: u32,
    config: &SearchConfig,
    eval_cache: Option<&mut EvalCache>,
    stats: &mut SearchStats,
) -> i32 {
    quiescence_with_status(
        position, side, alpha, beta, q_depth, config, eval_cache, stats,
    )
    .0
}

/// Internal quiescence entry point that preserves whether the node was fully
/// searched. The public wrapper retains the historical score-only API.
#[allow(clippy::too_many_arguments)]
pub(crate) fn quiescence_with_status(
    position: &Position,
    side: Color,
    alpha: i32,
    beta: i32,
    q_depth: u32,
    config: &SearchConfig,
    mut eval_cache: Option<&mut EvalCache>,
    stats: &mut SearchStats,
) -> (i32, bool) {
    if !consume_node(config, stats, true) {
        return (0, false);
    }

    let mut alpha = alpha;
    let in_check = is_check(position, side);
    let stand_pat = if in_check {
        None
    } else {
        let score = leaf_eval(
            position,
            side,
            q_depth,
            config,
            eval_cache.as_deref_mut(),
            stats,
        );
        if score >= beta {
            return (beta, true);
        }
        if score > alpha {
            alpha = score;
        }
        Some(score)
    };

    if q_depth == 0 && !in_check {
        return (alpha, true);
    }

    let (mut moves, legality_stats) =
        legal_moves_with_stats(position, side, MoveGenOptions::new(config.analysis_window));

    stats.q_pseudo_moves_generated += legality_stats.total_pseudo();
    stats.q_illegal_filtered_count += legality_stats.total_illegal();

    if !in_check {
        moves.retain(|move_| position.get(move_.to).is_some());
    }

    let mut symbolic_keys = HashSet::new();
    if config.enable_symbolic_events {
        let (events, _) = symbolic_event_candidates(position, side, config.analysis_window, &[]);
        stats.symbolic_events_proposed += events.proposed;
        stats.symbolic_events_legal += events.legal;
        stats.symbolic_beyond_window_legal += events.beyond_window_legal;

        let existing: HashSet<MoveKey> = moves.iter().map(CandidateMove::canonical_key).collect();
        for move_ in events.legal_event_moves {
            // Quiescence remains capture-only outside check. In check, event
            // representatives are valid evasions even when they are quiet.
            let is_capture = position.get(move_.to).is_some();
            if (in_check || is_capture) && !existing.contains(&move_.canonical_key()) {
                symbolic_keys.insert(move_.canonical_key());
                moves.push(move_);
            }
        }
        stats.q_pseudo_moves_generated += symbolic_keys.len();
    }

    if moves.is_empty() {
        return if in_check {
            (-TRAPPED_KING_BONUS, true)
        } else {
            (stand_pat.unwrap_or(alpha), true)
        };
    }

    // A checked side cannot legally stand pat. At q-depth zero, search one
    // bounded layer of legal evasions and evaluate the resulting positions;
    // this avoids both an illegal static score and unbounded check extension.
    if in_check && q_depth == 0 {
        let mut best = i32::MIN + 1;
        for move_ in moves {
            if !consume_node(config, stats, true) {
                return (0, false);
            }
            stats.q_legal_moves_searched += 1;
            let child = apply_move(position, &move_, side);
            let child_score = leaf_eval(
                &child,
                opposite(side),
                0,
                config,
                eval_cache.as_deref_mut(),
                stats,
            );
            best = best.max(-child_score);
            if best >= beta {
                return (beta, true);
            }
        }
        return (best, true);
    }

    // Edge coverage is counted over the candidate set quiescence can actually
    // search: when not in check, quiet moves were generated but are discarded
    // above, and their edge-touching destinations would inflate the counter
    // without representing searched candidates.
    stats.q_window_edge_coverage_count += moves
        .iter()
        .filter(|move_| is_boundary_square(move_.to, config.analysis_window))
        .count();

    // Sort captures by SEE, descending.
    let mut scored: Vec<_> = moves
        .into_iter()
        .map(|move_| {
            let see = static_exchange_evaluation(position, move_.to, side);
            let symbolic = symbolic_keys.contains(&move_.canonical_key());
            (see, symbolic, move_)
        })
        .collect();
    scored.sort_by_key(|b| std::cmp::Reverse(b.0));

    for (_see, _symbolic, move_) in scored {
        stats.q_legal_moves_searched += 1;
        let child = apply_move(position, &move_, side);
        let (child_score, child_completed) = quiescence_with_status(
            &child,
            opposite(side),
            -beta,
            -alpha,
            q_depth - 1,
            config,
            eval_cache.as_deref_mut(),
            stats,
        );
        if !child_completed {
            return (0, false);
        }
        let score = -child_score;
        if score >= beta {
            return (beta, true);
        }
        if score > alpha {
            alpha = score;
        }
    }

    (alpha, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::evaluation::EvaluationMode;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;
    use crate::search::{SearchConfig, SearchStats};

    #[test]
    fn quiescence_sees_recapture() {
        // White queen can capture a pawn, but a black knight defends it and can recapture.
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
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let config = SearchConfig {
            analysis_window: window,
            depth: 0,
            move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(100),
            evaluation_mode: EvaluationMode::MaterialOnly,
            iterative_deepening: false,
            max_depth: 0,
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
        let mut stats = SearchStats::default();
        let stand_pat = leaf_eval(&position, Color::White, 0, &config, None, &mut stats);
        let score = quiescence(
            &position,
            Color::White,
            i32::MIN + 1,
            i32::MAX - 1,
            4,
            &config,
            None,
            &mut stats,
        );
        // Without quiescence the leaf after Qxp is much better than stand_pat.
        // With quiescence the recapture is resolved and the score does not rise
        // above the initial stand_pat.
        assert!(
            score <= stand_pat,
            "score={score} should not exceed stand_pat={stand_pat}"
        );
    }

    #[test]
    fn quiescence_filters_illegal_self_check_captures() {
        // A pinned knight shields the white king from a black queen on the same diagonal.
        // Capturing an enemy pawn off the diagonal removes the shield and leaves the king in check.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::Knight,
                    color: Color::White,
                },
            ),
            (
                coord(4, 3),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
            (
                coord(5, 5),
                Piece {
                    piece_type: PieceType::Queen,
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
        let window = window_around(coord(0, 0), 5).unwrap();
        let config = SearchConfig {
            analysis_window: window,
            depth: 0,
            move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(100),
            evaluation_mode: EvaluationMode::MaterialOnly,
            iterative_deepening: false,
            max_depth: 0,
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
        let mut stats = SearchStats::default();
        quiescence(
            &position,
            Color::White,
            i32::MIN + 1,
            i32::MAX - 1,
            4,
            &config,
            None,
            &mut stats,
        );
        assert!(
            stats.q_illegal_filtered_count > 0,
            "pinned knight capture exposing king should be filtered in quiescence"
        );
        assert!(
            stats.q_pseudo_moves_generated > 0,
            "quiescence should generate at least one pseudo-legal capture"
        );
    }

    #[test]
    fn quiescence_searches_evasions_instead_of_standing_pat_in_check() {
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 1),
                Piece {
                    piece_type: PieceType::Rook,
                    color: Color::White,
                },
            ),
            (
                coord(0, 2),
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
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut config = SearchConfig::new(window);
        config.evaluation_mode = EvaluationMode::MaterialOnly;
        config.q_depth = 0;
        config.set_move_cap(100);
        let mut stats = SearchStats::default();

        let score = quiescence(
            &position,
            Color::White,
            i32::MIN + 1,
            i32::MAX - 1,
            0,
            &config,
            None,
            &mut stats,
        );

        assert!(is_check(&position, Color::White));
        assert!(stats.q_legal_moves_searched > 0);
        assert_eq!(score, 0, "a legal evasion should preserve material balance");
    }

    #[test]
    fn quiescence_reports_window_edge_coverage_captures() {
        // A knight capture lands on the analysis-window boundary: the move is
        // legal, but the candidate set around it is coverage-incomplete.
        let position = Position::new([
            (
                coord(0, 0),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::White,
                },
            ),
            (
                coord(1, 2),
                Piece {
                    piece_type: PieceType::Knight,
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
                coord(10, 10),
                Piece {
                    piece_type: PieceType::King,
                    color: Color::Black,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 2).unwrap();
        let config = SearchConfig {
            analysis_window: window,
            depth: 0,
            move_cap_policy: crate::move_cap::MoveCapPolicy::Fixed(100),
            evaluation_mode: EvaluationMode::MaterialOnly,
            iterative_deepening: false,
            max_depth: 0,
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
        let mut stats = SearchStats::default();
        quiescence(
            &position,
            Color::White,
            i32::MIN + 1,
            i32::MAX - 1,
            4,
            &config,
            None,
            &mut stats,
        );
        assert!(
            stats.q_window_edge_coverage_count > 0,
            "boundary knight capture should be counted as edge-coverage candidates"
        );
        assert!(
            stats.q_legal_moves_searched >= stats.q_window_edge_coverage_count,
            "edge-touching captures are legal and searched"
        );
    }

    #[test]
    fn symbolic_events_extend_quiescence_beyond_window_captures() {
        let position = Position::new([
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
        ]);
        let window = window_around(coord(9, 9), 6).unwrap();
        let mut base = SearchConfig::new(window);
        base.evaluation_mode = EvaluationMode::MaterialOnly;
        base.q_depth = 1;

        let run = |enable_symbolic_events| {
            let mut config = base.clone();
            config.enable_symbolic_events = enable_symbolic_events;
            let mut stats = SearchStats::default();
            let score = quiescence(
                &position,
                Color::White,
                i32::MIN + 1,
                i32::MAX - 1,
                1,
                &config,
                None,
                &mut stats,
            );
            (score, stats)
        };

        let (plain_score, plain_stats) = run(false);
        let (symbolic_score, symbolic_stats) = run(true);

        assert_eq!(plain_stats.q_legal_moves_searched, 0);
        assert!(symbolic_stats.q_legal_moves_searched > 0);
        assert!(symbolic_stats.symbolic_beyond_window_legal > 0);
        assert!(
            symbolic_score > plain_score,
            "the beyond-window capture should affect quiescence: plain={plain_score}, symbolic={symbolic_score}"
        );
    }
}
