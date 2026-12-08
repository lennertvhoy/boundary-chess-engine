//! Move-cap policy for window-bounded search.
//!
//! A move cap limits how many moves are searched at each node. The default
//! [`MoveCapPolicy::Fixed`] truncates the ordered move list to a single size.
//! [`MoveCapPolicy::Adaptive`] lets the root keep more moves than interior
//! nodes and protects tactical moves (captures, checks, PV) from truncation.

use crate::piece::Color;
use crate::piece::opposite;
use crate::position::{CandidateMove, Position};
use crate::rays::{AttackOptions, is_square_attacked_by};
use serde::{Deserialize, Serialize};

/// How the search should truncate move lists per node.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq, Hash)]
pub enum MoveCapPolicy {
    /// Traditional fixed cap applied at every node.
    Fixed(usize),
    /// Elastic cap with separate root/interior limits and quiet-move pressure.
    Adaptive {
        root_cap: usize,
        interior_cap: usize,
        quiet_cap: Option<usize>,
        protect_captures: bool,
        protect_checks: bool,
        protect_pv: bool,
    },
}

impl MoveCapPolicy {
    /// Fixed cap applied at every node.
    pub fn fixed(cap: usize) -> Self {
        MoveCapPolicy::Fixed(cap)
    }

    /// Adaptive cap with captures/checks/PV protected and a shared interior cap.
    pub fn adaptive(root_cap: usize, interior_cap: usize) -> Self {
        MoveCapPolicy::Adaptive {
            root_cap,
            interior_cap,
            quiet_cap: None,
            protect_captures: true,
            protect_checks: true,
            protect_pv: true,
        }
    }

    /// Human-readable policy description.
    pub fn describe(&self) -> String {
        match self {
            MoveCapPolicy::Fixed(c) => format!("Fixed({})", c),
            MoveCapPolicy::Adaptive {
                root_cap,
                interior_cap,
                quiet_cap,
                protect_captures,
                protect_checks,
                protect_pv,
            } => {
                let quiet = quiet_cap
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "none".to_string());
                format!(
                    "Adaptive(root={}, interior={}, quiet={}, protect_captures={}, protect_checks={}, protect_pv={})",
                    root_cap, interior_cap, quiet, protect_captures, protect_checks, protect_pv
                )
            }
        }
    }

    /// Cap to apply at the given ply (0 = root).
    pub fn cap_at_ply(&self, ply: u32) -> usize {
        match self {
            MoveCapPolicy::Fixed(c) => *c,
            MoveCapPolicy::Adaptive {
                root_cap,
                interior_cap,
                ..
            } => {
                if ply == 0 {
                    *root_cap
                } else {
                    *interior_cap
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoveCategory {
    Capture,
    Check,
    Quiet,
}

/// Classify a legal move for cap protection.
pub fn classify_move(position: &Position, side: Color, move_: &CandidateMove) -> MoveCategory {
    if position.get(move_.to).is_some() {
        return MoveCategory::Capture;
    }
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
        return MoveCategory::Check;
    }
    MoveCategory::Quiet
}

/// Result of applying a cap policy to a move list.
#[derive(Clone, Debug, Default)]
pub struct CapApplication {
    pub before_count: usize,
    pub after_count: usize,
    pub cap_hit: bool,
    pub protected_count: usize,
    pub quiet_count: usize,
}

/// Apply the policy to an already-ordered move list.
///
/// Captures, checks, and the PV move (when enabled) are kept first. Quiet moves
/// fill the remaining budget up to the smaller of the node cap and any quiet cap.
pub fn apply_cap_policy(
    position: &Position,
    side: Color,
    moves: &mut Vec<CandidateMove>,
    policy: MoveCapPolicy,
    ply: u32,
    pv_move: Option<&CandidateMove>,
) -> CapApplication {
    let before = moves.len();
    let node_cap = policy.cap_at_ply(ply);
    if before <= node_cap {
        return CapApplication {
            before_count: before,
            after_count: before,
            cap_hit: false,
            protected_count: 0,
            quiet_count: before,
        };
    }

    match policy {
        MoveCapPolicy::Fixed(_) => {
            moves.truncate(node_cap);
            CapApplication {
                before_count: before,
                after_count: moves.len(),
                cap_hit: true,
                protected_count: 0,
                quiet_count: moves.len(),
            }
        }
        MoveCapPolicy::Adaptive {
            quiet_cap,
            protect_captures,
            protect_checks,
            protect_pv,
            ..
        } => {
            let mut protected = Vec::with_capacity(moves.len());
            let mut quiet = Vec::with_capacity(moves.len());

            for mv in moves.drain(..) {
                let is_pv =
                    protect_pv && pv_move.is_some_and(|pv| pv.from == mv.from && pv.to == mv.to);
                let category = classify_move(position, side, &mv);
                let keep = is_pv
                    || match category {
                        MoveCategory::Capture if protect_captures => true,
                        MoveCategory::Check if protect_checks => true,
                        _ => false,
                    };
                if keep {
                    protected.push(mv);
                } else {
                    quiet.push(mv);
                }
            }

            let protected_keep = protected.len().min(node_cap);
            protected.truncate(protected_keep);

            let remaining = node_cap.saturating_sub(protected.len());
            let quiet_limit = quiet_cap.map(|qc| qc.min(remaining)).unwrap_or(remaining);
            quiet.truncate(quiet_limit);

            let cap_hit = before > protected.len() + quiet.len();
            let protected_count = protected.len();
            let quiet_count = quiet.len();
            moves.extend(protected);
            moves.extend(quiet);

            CapApplication {
                before_count: before,
                after_count: moves.len(),
                cap_hit,
                protected_count,
                quiet_count,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coord::coord;
    use crate::piece::{Color, Piece, PieceType};
    use crate::position::Position;

    #[test]
    fn fixed_policy_truncates_to_cap() {
        let mut moves = vec![
            CandidateMove {
                id: Some("a".into()),
                from: coord(0, 0),
                to: coord(1, 0),
                promotion: None,
                note: None,
            },
            CandidateMove {
                id: Some("b".into()),
                from: coord(0, 0),
                to: coord(2, 0),
                promotion: None,
                note: None,
            },
            CandidateMove {
                id: Some("c".into()),
                from: coord(0, 0),
                to: coord(3, 0),
                promotion: None,
                note: None,
            },
        ];
        let result = apply_cap_policy(
            &Position::new([]),
            Color::White,
            &mut moves,
            MoveCapPolicy::Fixed(2),
            0,
            None,
        );
        assert_eq!(result.before_count, 3);
        assert_eq!(result.after_count, 2);
        assert!(result.cap_hit);
    }

    #[test]
    fn adaptive_policy_keeps_capture_ahead_of_quiet() {
        // White rook on (0,0) can capture black pawn on (1,0) or move quietly.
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
        let mut moves = vec![
            CandidateMove {
                id: Some("quiet-far".into()),
                from: coord(2, 0),
                to: coord(5, 0),
                promotion: None,
                note: None,
            },
            CandidateMove {
                id: Some("capture".into()),
                from: coord(2, 0),
                to: coord(1, 0),
                promotion: None,
                note: None,
            },
        ];
        let result = apply_cap_policy(
            &position,
            Color::White,
            &mut moves,
            MoveCapPolicy::adaptive(1, 1),
            0,
            None,
        );
        assert!(result.cap_hit);
        assert_eq!(result.after_count, 1);
        assert_eq!(moves[0].id.as_deref(), Some("capture"));
    }
}
