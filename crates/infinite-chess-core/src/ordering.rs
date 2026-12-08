//! Move ordering for window-bounded search.
//!
//! Orders moves so that the most promising candidates are searched first,
//! improving alpha-beta pruning. The ordering is deliberately simple and
//! does not claim optimality.

use crate::coord::AnalysisWindow;
use crate::evaluation::EvaluationMode;
use crate::exchange::static_exchange_evaluation;
use crate::piece::{Color, opposite, piece_value};
use crate::position::{CandidateMove, Position};
use crate::rays::{AttackOptions, is_square_attacked_by};

/// Options controlling move ordering.
#[derive(Clone, Copy, Debug)]
pub struct OrderingOptions {
    pub enabled: bool,
    pub use_see: bool,
    pub use_topology: bool,
    pub window: AnalysisWindow,
    pub mode: EvaluationMode,
}

impl OrderingOptions {
    pub fn new(window: AnalysisWindow, mode: EvaluationMode) -> Self {
        Self {
            enabled: true,
            use_see: true,
            use_topology: false,
            window,
            mode,
        }
    }
}

/// Reorder `moves` in place so that promising moves come first.
pub fn order_moves(
    position: &Position,
    side: Color,
    moves: &mut [CandidateMove],
    pv_move: Option<&CandidateMove>,
    options: &OrderingOptions,
) {
    if !options.enabled {
        return;
    }
    moves.sort_by(|a, b| {
        let a_score = move_score(position, side, a, pv_move, options);
        let b_score = move_score(position, side, b, pv_move, options);
        b_score.cmp(&a_score)
    });
}

fn move_score(
    position: &Position,
    side: Color,
    move_: &CandidateMove,
    pv_move: Option<&CandidateMove>,
    options: &OrderingOptions,
) -> i32 {
    if pv_move.is_some_and(|pv| pv.from == move_.from && pv.to == move_.to) {
        return 10_000_000;
    }

    let attacker_value = position
        .get(move_.from)
        .map(|piece| piece_value(piece.piece_type))
        .unwrap_or(0);
    let victim_value = position
        .get(move_.to)
        .map(|piece| piece_value(piece.piece_type))
        .unwrap_or(0);

    let mut score = 0i32;

    if victim_value > 0 {
        if options.use_see {
            let see = static_exchange_evaluation(position, move_.to, side);
            score += see * 1_000 + victim_value * 10 - attacker_value;
        } else {
            score += victim_value * 10 - attacker_value;
        }
    }

    // Cheap check bonus.
    let applied = position.apply_candidate_move(move_, side);
    if applied.semilegal
        && let Ok(defender_king) = applied.position.find_king(opposite(side))
        && is_square_attacked_by(
            &applied.position,
            defender_king.coord,
            side,
            AttackOptions::default(),
        )
    {
        score += 500;
    }

    if options.use_topology && victim_value == 0 {
        score += quiet_topology_hint(position, side, move_, options);
    }

    score
}

fn quiet_topology_hint(
    position: &Position,
    side: Color,
    move_: &CandidateMove,
    options: &OrderingOptions,
) -> i32 {
    use crate::escape_topology::compute_escape_topology;
    let opponent = opposite(side);
    let before = compute_escape_topology(position, opponent, options.window).ok();
    let after = position.apply_candidate_move(move_, side).position;
    let after_topology = compute_escape_topology(&after, opponent, options.window).ok();
    match (before, after_topology) {
        (Some(b), Some(a)) => {
            let before_penalty = b.king_reachable_safe_count as i32 * 2
                + b.king_escape_port_count as i32 * 20
                + b.king_reachable_boundary_count as i32 * 5;
            let after_penalty = a.king_reachable_safe_count as i32 * 2
                + a.king_escape_port_count as i32 * 20
                + a.king_reachable_boundary_count as i32 * 5;
            // Restricting the opponent is good for side -> higher score.
            before_penalty - after_penalty
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::{coord, window_around};
    use crate::evaluation::EvaluationMode;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::{CandidateMove, Position};

    #[test]
    fn winning_capture_ordered_before_quiet_move() {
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
            (
                coord(2, 2),
                Piece {
                    piece_type: PieceType::Pawn,
                    color: Color::Black,
                },
            ),
        ]);
        let window = window_around(coord(0, 0), 4).unwrap();
        let mut moves = vec![
            CandidateMove {
                id: Some("quiet".into()),
                from: coord(1, 1),
                to: coord(1, 2),
                promotion: None,
                note: None,
            },
            CandidateMove {
                id: Some("capture".into()),
                from: coord(1, 1),
                to: coord(2, 2),
                promotion: None,
                note: None,
            },
        ];
        order_moves(
            &position,
            Color::White,
            &mut moves,
            None,
            &OrderingOptions::new(window, EvaluationMode::MaterialOnly),
        );
        assert_eq!(moves[0].id, Some("capture".into()));
    }
}
